//! What Hush keeps in memory about a recording, worked out in one pass over
//! the file when it opens: the waveform overview (lowest and highest sample
//! per block, in halving levels like Still's textures) and the loudness
//! envelope (RMS per 10 ms) that silence detection reads.
//!
//! Bound: the overview is 4 bytes per 256 frames plus about the same again
//! for the coarser levels, and the envelope 4 bytes per 10 ms. An hour at
//! 48 kHz is about 5.4 MB and 1.4 MB.

use std::sync::atomic::{AtomicBool, Ordering};

use super::source::Source;

/// Frames per block in the finest level of the overview.
pub const BLOCK: usize = 256;
/// The envelope's window.
pub const ENV_MS: u32 = 10;

pub struct Overview {
    pub rate: u32,
    pub frames: u64,
    /// `levels[k]` holds (min, max) per `BLOCK << k` frames, across channels,
    /// as `i16`.
    pub levels: Vec<Vec<(i16, i16)>>,
    /// RMS per `env_frames` frames, in dBFS (the channels' mean power).
    pub env: Vec<f32>,
    pub env_frames: usize,
}

fn to_i16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Reads the whole source once. Returns `None` if `cancel` is set on the way.
pub fn analyze(source: &Source, cancel: &AtomicBool) -> Option<Overview> {
    let channels = source.channels();
    let frames = source.frames();
    let rate = source.rate();
    let env_frames = (rate * ENV_MS / 1000).max(1) as usize;
    let mut level0 = Vec::with_capacity((frames as usize).div_ceil(BLOCK));
    let mut env = Vec::with_capacity((frames as usize).div_ceil(env_frames));

    // Read in chunks that are whole blocks and whole envelope windows.
    let chunk = BLOCK * env_frames * 4 / gcd(BLOCK, env_frames);
    let mut buf = Vec::with_capacity(chunk * channels);
    let mut at = 0u64;
    while at < frames {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        buf.clear();
        let n = source.read(at, chunk, &mut buf);
        if n == 0 {
            break;
        }
        for block in buf.chunks(BLOCK * channels) {
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for &s in block {
                lo = lo.min(s);
                hi = hi.max(s);
            }
            level0.push((to_i16(lo), to_i16(hi)));
        }
        for window in buf.chunks(env_frames * channels) {
            let power = window.iter().map(|&s| s * s).sum::<f32>() / window.len() as f32;
            env.push(10.0 * power.max(1e-12).log10());
        }
        at += n as u64;
    }

    let mut levels = vec![level0];
    while levels.last().is_some_and(|l| l.len() > 1) {
        let prev = levels.last().unwrap();
        let next = prev
            .chunks(2)
            .map(|p| p.iter().fold((i16::MAX, i16::MIN), |(lo, hi), &(a, b)| (lo.min(a), hi.max(b))))
            .collect();
        levels.push(next);
    }
    Some(Overview { rate, frames, levels, env, env_frames })
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Overview {
    /// The lowest and highest sample between two source frames, as -1..1,
    /// from the coarsest level that still resolves the range (rounded out to
    /// that level's blocks, at most a quarter of the range on each side).
    pub fn range(&self, start: f64, end: f64) -> Option<(f32, f32)> {
        let start = start.max(0.0);
        let end = end.min(self.frames as f64);
        if end <= start {
            return None;
        }
        let span = (end - start) / BLOCK as f64;
        let mut k = 0;
        while k + 1 < self.levels.len() && (1usize << (k + 1)) as f64 <= span * 0.5 {
            k += 1;
        }
        let size = (BLOCK << k) as f64;
        let level = &self.levels[k];
        let first = (start / size) as usize;
        let last = ((end / size).ceil() as usize).min(level.len());
        if first >= last {
            return None;
        }
        let (lo, hi) =
            level[first..last].iter().fold((i16::MAX, i16::MIN), |(lo, hi), &(a, b)| (lo.min(a), hi.max(b)));
        Some((lo as f32 / 32767.0, hi as f32 / 32767.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::source::Source;
    use crate::audio::wav::{SampleKind, WavWriter};

    #[test]
    fn overview_and_envelope() {
        let dir = std::env::temp_dir().join("hush-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("overview.wav");
        let rate = 48_000;
        // One second of silence, then one second of a 0.5 tone.
        let mut samples = vec![0f32; rate as usize];
        samples.extend((0..rate).map(|i| 0.5 * (i as f32 * 0.05).sin()));
        let mut w = WavWriter::create(&path, rate, 1, SampleKind::F32, false).unwrap();
        w.write(&samples).unwrap();
        w.finish(&[]).unwrap();
        let source = Source::open(&path).unwrap();
        let o = analyze(&source, &AtomicBool::new(false)).unwrap();
        assert_eq!(o.env.len(), 200);
        assert!(o.env[50] < -100.0);
        assert!((o.env[150] - crate::audio::db(0.5 / 2f32.sqrt())).abs() < 0.5);
        // Ranges round out to whole blocks of the level used, so stay clear of the edge.
        let (lo, hi) = o.range(0.0, 32_000.0).unwrap();
        assert!(lo.abs() < 1e-3 && hi.abs() < 1e-3);
        let (lo, hi) = o.range(48_000.0, 96_000.0).unwrap();
        assert!((hi - 0.5).abs() < 0.01 && (lo + 0.5).abs() < 0.01);
        // A coarse range agrees with the fine one.
        let (lo, hi) = o.range(48_000.0, 96_000.0).unwrap();
        let (lo2, hi2) = o.range(0.0, 96_000.0).unwrap();
        assert_eq!((lo2, hi2), (lo, hi));
    }
}
