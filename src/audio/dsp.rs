//! The effects: a high-pass filter for rumble, RNNoise noise reduction, and
//! loudness measurement for evening out the level.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nnnoiseless::DenoiseState;

use super::edit::Edits;
use super::render::Renderer;
use super::resample::Resampler;
use super::source::Source;

/// Where the high-pass filter turns over.
pub const HIGH_PASS_HZ: f32 = 80.0;

/// A second-order Butterworth high-pass, one state per channel.
pub struct HighPass {
    b: [f32; 3],
    a: [f32; 2],
    state: Vec<[f32; 4]>,
}

impl HighPass {
    pub fn new(rate: u32, channels: usize) -> Self {
        let w = 2.0 * std::f32::consts::PI * HIGH_PASS_HZ / rate as f32;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        let b = [(1.0 + cos) / 2.0 / a0, -(1.0 + cos) / a0, (1.0 + cos) / 2.0 / a0];
        let a = [-2.0 * cos / a0, (1.0 - alpha) / a0];
        Self { b, a, state: vec![[0.0; 4]; channels] }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        let ch = self.state.len();
        for frame in buf.chunks_exact_mut(ch) {
            for (s, st) in frame.iter_mut().zip(&mut self.state) {
                let [x1, x2, y1, y2] = *st;
                let x = *s;
                let y = self.b[0] * x + self.b[1] * x1 + self.b[2] * x2 - self.a[0] * y1 - self.a[1] * y2;
                *st = [x, x1, y, y1];
                *s = y;
            }
        }
    }
}

/// RNNoise works on 480-frame blocks at 48 kHz, in 16-bit scale. Audio at
/// another rate goes through a resampler each way. The output trails the
/// input by one block, which [`Denoiser`] takes back off so the timing holds.
pub struct Denoiser {
    channels: usize,
    states: Vec<Box<DenoiseState<'static>>>,
    to48: Option<Resampler>,
    back: Option<Resampler>,
    /// Interleaved 48 kHz input waiting for a whole block.
    pending: Vec<f32>,
    /// 48 kHz output frames still to drop (the block of delay).
    skip: usize,
    scratch_in: Vec<f32>,
    scratch_out: Vec<f32>,
    block: Vec<f32>,
    /// Frames in and out at the caller's rate: the output is cut or padded to
    /// exactly the input's length.
    in_frames: u64,
    out_frames: u64,
}

const FRAME: usize = DenoiseState::FRAME_SIZE;

impl Denoiser {
    pub fn new(rate: u32, channels: usize) -> Self {
        let resample = rate != 48_000;
        Self {
            channels,
            states: (0..channels).map(|_| DenoiseState::new()).collect(),
            to48: resample.then(|| Resampler::new(rate, 48_000, channels)),
            back: resample.then(|| Resampler::new(48_000, rate, channels)),
            pending: Vec::new(),
            skip: FRAME,
            scratch_in: Vec::new(),
            scratch_out: Vec::new(),
            block: Vec::new(),
            in_frames: 0,
            out_frames: 0,
        }
    }

    /// Feeds interleaved input; appends the output it has ready.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.in_frames += (input.len() / self.channels) as u64;
        self.scratch_in.clear();
        match &mut self.to48 {
            Some(r) => r.process(input, &mut self.scratch_in),
            None => self.scratch_in.extend_from_slice(input),
        }
        self.pending.extend_from_slice(&self.scratch_in);
        self.run_blocks(false);
        self.emit(out, false);
    }

    /// Ends the input: pushes the last block and the delay through.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        self.scratch_in.clear();
        if let Some(r) = &mut self.to48 {
            r.finish(&mut self.scratch_in);
        }
        self.pending.extend_from_slice(&self.scratch_in);
        self.run_blocks(true);
        self.emit(out, true);
    }

    fn run_blocks(&mut self, flush: bool) {
        let ch = self.channels;
        self.scratch_out.clear();
        if flush {
            // Pad to whole blocks, plus one more to push the delay out.
            let have = self.pending.len() / ch;
            let pad = (FRAME - have % FRAME) % FRAME + FRAME;
            self.pending.extend(std::iter::repeat_n(0.0, pad * ch));
        }
        let blocks = self.pending.len() / ch / FRAME;
        let mut input = vec![0f32; FRAME];
        let mut output = vec![0f32; FRAME];
        self.block.resize(FRAME * ch, 0.0);
        for b in 0..blocks {
            let frames = &self.pending[b * FRAME * ch..(b + 1) * FRAME * ch];
            for c in 0..ch {
                for i in 0..FRAME {
                    input[i] = frames[i * ch + c] * 32768.0;
                }
                self.states[c].process_frame(&mut output, &input);
                for i in 0..FRAME {
                    self.block[i * ch + c] = output[i] / 32768.0;
                }
            }
            let skip = self.skip.min(FRAME);
            self.skip -= skip;
            self.scratch_out.extend_from_slice(&self.block[skip * ch..]);
        }
        self.pending.drain(..blocks * FRAME * ch);
    }

    fn emit(&mut self, out: &mut Vec<f32>, flush: bool) {
        let ch = self.channels;
        let before = out.len();
        match &mut self.back {
            Some(r) => {
                r.process(&self.scratch_out, out);
                if flush {
                    r.finish(out);
                }
            }
            None => out.extend_from_slice(&self.scratch_out),
        }
        let allowed = (self.in_frames - self.out_frames) as usize * ch;
        out.truncate(before + allowed.min(out.len() - before));
        if flush {
            out.resize(before + allowed, 0.0);
        }
        self.out_frames += ((out.len() - before) / ch) as u64;
    }
}

/// Integrated loudness (LUFS) and sample peak (dBFS) of the edits as they
/// sound before any loudness gain. `None` if cancelled or the edit is too
/// short or quiet to measure.
pub fn measure(source: &Arc<Source>, edits: &Edits, cancel: &AtomicBool) -> Option<(f32, f32)> {
    let mut edits = edits.clone();
    edits.effects.loudness = None;
    edits.effects.gain_db = 0.0;
    let channels = source.channels();
    let mut meter =
        ebur128::EbuR128::new(channels as u32, source.rate(), ebur128::Mode::I | ebur128::Mode::SAMPLE_PEAK).ok()?;
    let mut render = Renderer::new(source.clone(), edits, 0);
    let mut buf = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        buf.clear();
        if render.read(65_536, &mut buf) == 0 {
            break;
        }
        meter.add_frames_f32(&buf).ok()?;
    }
    let lufs = meter.loudness_global().ok()? as f32;
    let peak = (0..channels as u32).filter_map(|c| meter.sample_peak(c).ok()).fold(0f64, f64::max) as f32;
    lufs.is_finite().then_some((lufs, super::db(peak)))
}

/// The gain that brings `lufs` to `target`, held back so peaks stay under
/// -1 dBFS (no limiter: a quiet recording with loud peaks lands a little
/// under the target rather than clipping).
pub fn loudness_gain(target: f32, lufs: f32, peak_db: f32) -> f32 {
    (target - lufs).min(-1.0 - peak_db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_pass_removes_rumble_and_keeps_voice() {
        let rate = 48_000;
        let level = |hz: f32| {
            let mut f = HighPass::new(rate, 1);
            let mut buf: Vec<f32> =
                (0..rate).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin()).collect();
            f.process(&mut buf);
            buf[rate as usize / 2..].iter().fold(0f32, |m, s| m.max(s.abs()))
        };
        assert!(level(20.0) < 0.1);
        assert!(level(1000.0) > 0.98);
    }

    #[test]
    fn denoiser_keeps_length_at_any_rate() {
        for rate in [48_000, 44_100] {
            let mut d = Denoiser::new(rate, 2);
            let input = vec![0.01f32; rate as usize * 2];
            let mut out = Vec::new();
            for chunk in input.chunks(2 * 1000) {
                d.process(chunk, &mut out);
            }
            d.finish(&mut out);
            // Within a frame of resampling rounding.
            assert_eq!(out.len(), input.len(), "{rate}");
        }
    }

    #[test]
    fn gain_respects_peaks() {
        assert_eq!(loudness_gain(-16.0, -26.0, -20.0), 10.0);
        assert_eq!(loudness_gain(-16.0, -26.0, -6.0), 5.0);
    }
}
