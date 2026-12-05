//! The source played through the edits: kept stretches in order, fades,
//! a few milliseconds' dip at each join so cuts never click, then the
//! effects. Playback, export, loudness measurement and transcription all
//! read audio through this, so they hear the same thing.

use std::sync::Arc;

use super::dsp::{Denoiser, HighPass};
use super::edit::Edits;
use super::source::Source;

/// How long the dip at a join lasts either side of it.
const JOIN_MS: u32 = 5;
/// Frames read from the file per step.
const STEP: u64 = 4096;

pub struct Renderer {
    source: Arc<Source>,
    edits: Edits,
    /// The next timeline frame to read from the file, and the end.
    pos: u64,
    len: u64,
    joins: Vec<u64>,
    join_frames: u64,
    high_pass: Option<HighPass>,
    denoise: Option<Denoiser>,
    gain: f32,
    raw: Vec<f32>,
    /// Finished output not yet handed out.
    ready: Vec<f32>,
    done: bool,
}

impl Renderer {
    /// Starts reading at timeline frame `start`.
    pub fn new(source: Arc<Source>, edits: Edits, start: u64) -> Self {
        let (rate, channels) = (source.rate(), source.channels());
        let fx = edits.effects;
        Self {
            len: edits.len(),
            pos: start.min(edits.len()),
            joins: edits.joins(),
            join_frames: (rate * JOIN_MS / 1000).max(1) as u64,
            high_pass: fx.high_pass.then(|| HighPass::new(rate, channels)),
            denoise: fx.denoise.then(|| Denoiser::new(rate, channels)),
            gain: if fx.loudness.is_some() { super::amplitude(fx.gain_db) } else { 1.0 },
            source,
            edits,
            raw: Vec::new(),
            ready: Vec::new(),
            done: false,
        }
    }

    pub fn channels(&self) -> usize {
        self.source.channels()
    }

    /// The timeline's length.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Appends up to `max` interleaved frames to `out`; 0 at the end.
    pub fn read(&mut self, max: usize, out: &mut Vec<f32>) -> usize {
        let ch = self.channels();
        while self.ready.len() / ch < max && !self.done {
            self.step();
        }
        let n = max.min(self.ready.len() / ch);
        let gain = self.gain;
        if gain == 1.0 {
            out.extend(self.ready.drain(..n * ch));
        } else {
            out.extend(self.ready.drain(..n * ch).map(|s| s * gain));
        }
        n
    }

    fn step(&mut self) {
        let ch = self.channels();
        let count = STEP.min(self.len - self.pos);
        if count == 0 {
            if let Some(d) = &mut self.denoise {
                d.finish(&mut self.ready);
            }
            self.done = true;
            return;
        }
        let (t0, t1) = (self.pos, self.pos + count);
        self.raw.clear();
        let pieces = self.edits.pieces(t0, t1);
        for p in &pieces {
            self.source.read(p.start, (p.end - p.start) as usize, &mut self.raw);
        }
        // A file shorter than its edits (it shouldn't be) reads as silence.
        self.raw.resize(count as usize * ch, 0.0);

        if !self.edits.fades.is_empty() {
            let mut i = 0;
            for p in &pieces {
                for s in p.clone() {
                    let g = self.edits.fade_gain(s);
                    if g != 1.0 {
                        self.raw[i * ch..(i + 1) * ch].iter_mut().for_each(|v| *v *= g);
                    }
                    i += 1;
                }
            }
        }

        let j = self.join_frames;
        let first = self.joins.partition_point(|&x| x + j <= t0);
        for &join in self.joins[first..].iter().take_while(|&&x| x < t1 + j) {
            let from = join.saturating_sub(j).max(t0);
            let to = (join + j).min(t1);
            for t in from..to {
                let g = (t.abs_diff(join) as f32 + 0.5) / j as f32;
                let i = (t - t0) as usize;
                self.raw[i * ch..(i + 1) * ch].iter_mut().for_each(|v| *v *= g.min(1.0));
            }
        }

        if let Some(f) = &mut self.high_pass {
            f.process(&mut self.raw);
        }
        match &mut self.denoise {
            Some(d) => d.process(&self.raw, &mut self.ready),
            None => self.ready.extend_from_slice(&self.raw),
        }
        self.pos = t1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::edit::FadeKind;
    use crate::audio::wav::{SampleKind, WavWriter};

    fn source(name: &str, samples: &[f32], channels: u16) -> Arc<Source> {
        let dir = std::env::temp_dir().join("hush-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let mut w = WavWriter::create(&path, 48_000, channels, SampleKind::F32, false).unwrap();
        w.write(samples).unwrap();
        w.finish(&[]).unwrap();
        Source::open(&path).unwrap()
    }

    fn render_all(r: &mut Renderer) -> Vec<f32> {
        let mut out = Vec::new();
        while r.read(1000, &mut out) > 0 {}
        out
    }

    #[test]
    fn plays_the_kept_stretches_in_order() {
        let samples: Vec<f32> = (0..20_000).map(|i| i as f32 / 20_000.0).collect();
        let src = source("render-order.wav", &samples, 1);
        let mut edits = Edits::new(20_000);
        edits.cut(5_000, 15_000);
        let out = render_all(&mut Renderer::new(src.clone(), edits.clone(), 0));
        assert_eq!(out.len(), 10_000);
        // Away from the join, samples come straight from the file.
        assert_eq!(out[1000], samples[1000]);
        assert_eq!(out[9000], samples[19_000]);
        // At the join, the level dips.
        assert!(out[5000] < samples[15_000] * 0.2);
        // Starting part-way gives the same samples.
        let tail = render_all(&mut Renderer::new(src, edits, 8000));
        assert_eq!(tail, out[8000..]);
    }

    #[test]
    fn fades_and_effects_keep_length() {
        let samples = vec![0.5f32; 2 * 30_000];
        let src = source("render-fx.wav", &samples, 2);
        let mut edits = Edits::new(30_000);
        edits.add_fade(0, 10_000, FadeKind::In);
        edits.effects.high_pass = true;
        edits.effects.denoise = true;
        let out = render_all(&mut Renderer::new(src, edits, 0));
        assert_eq!(out.len(), samples.len());
        assert!(out[0].abs() < 0.01);
    }
}
