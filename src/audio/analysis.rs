//! What Hush keeps in memory about a recording, worked out in one pass over
//! the file when it opens: the waveform overview, the lowest and highest
//! sample per block, in halving levels like Still's textures.
//!
//! Bound: 4 bytes per 256 frames plus about the same again for the coarser
//! levels, about 5.4 MB for an hour at 48 kHz.

use std::sync::atomic::{AtomicBool, Ordering};

use super::source::Source;

/// Frames per block in the finest level of the overview.
pub const BLOCK: usize = 256;

pub struct Overview {
    pub frames: u64,
    /// `levels[k]` holds (min, max) per `BLOCK << k` frames, across channels,
    /// as `i16`.
    pub levels: Vec<Vec<(i16, i16)>>,
}

fn to_i16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Reads the whole source once. Returns `None` if `cancel` is set on the way.
pub fn analyze(source: &Source, cancel: &AtomicBool) -> Option<Overview> {
    let channels = source.channels();
    let frames = source.frames();
    let mut level0 = Vec::with_capacity((frames as usize).div_ceil(BLOCK));

    // Read in chunks of whole blocks.
    let chunk = BLOCK * 64;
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
    Some(Overview { frames, levels })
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
    fn overview() {
        let dir = std::env::temp_dir().join("hush-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("overview.wav");
        let rate = 48_000;
        // One second of silence, then one second of a 0.5 tone.
        let mut samples = vec![0f32; rate as usize];
        samples.extend((0..rate).map(|i| 0.5 * (i as f32 * 0.05).sin()));
        let mut w = WavWriter::create(&path, rate, 1, SampleKind::F32, false).unwrap();
        w.write(&samples).unwrap();
        w.finish().unwrap();
        let source = Source::open(&path).unwrap();
        let o = analyze(&source, &AtomicBool::new(false)).unwrap();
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
