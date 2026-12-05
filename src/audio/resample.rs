//! Sample-rate conversion: a windowed-sinc filter read from a table of
//! phases, streaming, with the output lined up with the input (no delay to
//! compensate for). Used where rates differ: playback on a device at another
//! rate, noise reduction (48 kHz only), transcription (16 kHz) and export.

use std::f64::consts::PI;

/// Taps either side of the centre.
const HALF: usize = 16;
/// Steps between two input samples in the table.
const PHASES: usize = 256;

pub struct Resampler {
    channels: usize,
    /// Input frames per output frame.
    step: f64,
    /// `PHASES + 1` rows of `2 * HALF` taps.
    table: Vec<f32>,
    /// Interleaved input not yet fully used, starting at input frame `base`.
    history: Vec<f32>,
    base: u64,
    /// Input frames seen, and output frames made.
    seen: u64,
    made: u64,
    finished: bool,
}

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        let step = from as f64 / to as f64;
        // Below the lower Nyquist, with a little room for the filter to roll off.
        let cutoff = (to as f64 / from as f64).min(1.0) * 0.92;
        let mut table = Vec::with_capacity((PHASES + 1) * 2 * HALF);
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let row: Vec<f64> = (0..2 * HALF)
                .map(|k| {
                    // Tap k sits at input offset (k - HALF + 1) from floor(position).
                    let x = (k as f64 - HALF as f64 + 1.0) - frac;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { (PI * x * cutoff).sin() / (PI * x * cutoff) };
                    // Blackman window over the filter's span.
                    let w = (x / HALF as f64 + 1.0) * 0.5;
                    let window = if (0.0..=1.0).contains(&w) {
                        0.42 - 0.5 * (2.0 * PI * w).cos() + 0.08 * (4.0 * PI * w).cos()
                    } else {
                        0.0
                    };
                    sinc * window
                })
                .collect();
            // Normalise each phase so a steady signal keeps its level.
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|v| (v / sum) as f32));
        }
        Self { channels, step, table, history: Vec::new(), base: 0, seen: 0, made: 0, finished: false }
    }

    /// Feeds interleaved input, appending whatever output it allows to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.history.extend_from_slice(input);
        self.seen += (input.len() / self.channels) as u64;
        self.produce(out);
    }

    /// Ends the input, appending the rest of the output.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        self.finished = true;
        self.produce(out);
    }

    /// The output length that `frames` input frames make.
    pub fn output_len(&self, frames: u64) -> u64 {
        (frames as f64 / self.step).ceil() as u64
    }

    fn produce(&mut self, out: &mut Vec<f32>) {
        let ch = self.channels;
        let total = self.output_len(self.seen);
        loop {
            if self.finished && self.made >= total {
                break;
            }
            let pos = self.made as f64 * self.step;
            let whole = pos.floor() as u64;
            // Needs input up to whole + HALF, unless the input has ended.
            if !self.finished && whole + HALF as u64 >= self.seen {
                break;
            }
            let frac = pos - whole as f64;
            let p = frac * PHASES as f64;
            let (p0, t) = (p.floor() as usize, (p - p.floor()) as f32);
            let row0 = &self.table[p0 * 2 * HALF..(p0 + 1) * 2 * HALF];
            let row1 = &self.table[(p0 + 1) * 2 * HALF..(p0 + 2) * 2 * HALF];
            let first = whole as i64 - HALF as i64 + 1;
            for c in 0..ch {
                let mut acc = 0f32;
                for k in 0..2 * HALF {
                    let i = first + k as i64;
                    if i < self.base as i64 || i as u64 >= self.seen {
                        continue;
                    }
                    let s = self.history[(i as u64 - self.base) as usize * ch + c];
                    acc += s * (row0[k] + (row1[k] - row0[k]) * t);
                }
                out.push(acc);
            }
            self.made += 1;
        }
        // Drop input that no later output reaches.
        let next = (self.made as f64 * self.step).floor() as i64 - HALF as i64 + 1;
        if next > self.base as i64 {
            let drop = ((next as u64 - self.base) as usize).min(self.history.len() / ch);
            self.history.drain(..drop * ch);
            self.base += drop as u64;
        }
    }
}

/// Converts a whole buffer at once (short clips, tests).
#[cfg(test)]
pub fn convert(input: &[f32], from: u32, to: u32, channels: usize) -> Vec<f32> {
    if from == to {
        return input.to_vec();
    }
    let mut r = Resampler::new(from, to, channels);
    let mut out = Vec::new();
    r.process(input, &mut out);
    r.finish(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f32, frames: usize) -> Vec<f32> {
        (0..frames).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin() * 0.5).collect()
    }

    #[test]
    fn keeps_length_level_and_phase() {
        for (from, to) in [(44_100, 48_000), (48_000, 16_000), (16_000, 48_000), (48_000, 44_100)] {
            let input = tone(from, 440.0, from as usize);
            let out = convert(&input, from, to, 1);
            assert_eq!(out.len(), to as usize, "{from} to {to}");
            let expect = tone(to, 440.0, to as usize);
            // Away from the edges, the tone comes through in place.
            let mid = &out[to as usize / 4..to as usize * 3 / 4];
            let err = mid.iter().zip(&expect[to as usize / 4..]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            assert!(err < 0.01, "{from} to {to}: error {err}");
        }
    }

    #[test]
    fn streaming_matches_one_shot() {
        let input: Vec<f32> = tone(44_100, 1000.0, 20_000).into_iter().flat_map(|s| [s, -s]).collect();
        let whole = convert(&input, 44_100, 48_000, 2);
        let mut r = Resampler::new(44_100, 48_000, 2);
        let mut out = Vec::new();
        for chunk in input.chunks(2 * 333) {
            r.process(chunk, &mut out);
        }
        r.finish(&mut out);
        assert_eq!(out.len(), whole.len());
        assert!(out.iter().zip(&whole).all(|(a, b)| (a - b).abs() < 1e-6));
    }
}
