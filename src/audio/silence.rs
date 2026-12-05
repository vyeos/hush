//! Finding silences to remove, from the loudness envelope.
//!
//! A silence is a run of envelope windows under the threshold that lasts at
//! least the minimum length. Removing it leaves `keep` of quiet at each side,
//! so speech doesn't run together or start abruptly.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SilenceParams {
    /// Quieter than this (dBFS, RMS over 10 ms) counts as silence.
    pub threshold_db: f32,
    /// Shorter pauses stay.
    pub min_ms: u32,
    /// Quiet kept at each side of a removed silence.
    pub keep_ms: u32,
}

impl Default for SilenceParams {
    fn default() -> Self {
        Self { threshold_db: -45.0, min_ms: 1000, keep_ms: 250 }
    }
}

/// The source stretches to remove, within the `kept` segments. `env` is
/// dBFS per `env_frames` frames over `frames` frames.
pub fn detect(env: &[f32], env_frames: usize, frames: u64, kept: &[Range<u64>], p: SilenceParams, rate: u32) -> Vec<Range<u64>> {
    let min = rate as u64 * p.min_ms as u64 / 1000;
    let keep = rate as u64 * p.keep_ms as u64 / 1000;
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    for (i, &level) in env.iter().chain(std::iter::once(&f32::MAX)).enumerate() {
        match (level < p.threshold_db, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                let a = (s * env_frames) as u64;
                let b = ((i * env_frames) as u64).min(frames);
                runs.push(a..b);
                start = None;
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for seg in kept {
        for run in &runs {
            // The silence as it falls inside this kept stretch: the edges of
            // a segment count as speech-side, so keep applies there too.
            let (a, b) = (run.start.max(seg.start), run.end.min(seg.end));
            if b <= a || b - a < min {
                continue;
            }
            let (a, b) = (a + keep, b.saturating_sub(keep));
            if b > a {
                out.push(a..b);
            }
        }
    }
    out
}

/// Frames the removals would save.
pub fn total(ranges: &[Range<u64>]) -> u64 {
    ranges.iter().map(|r| r.end - r.start).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_long_silences_and_keeps_padding() {
        // 10 ms windows at 1000 Hz: 10 frames each. Speech, 2 s silence, speech, 0.5 s pause, speech.
        let mut env = vec![-20.0; 100];
        env.extend(vec![-60.0; 200]);
        env.extend(vec![-20.0; 100]);
        env.extend(vec![-60.0; 50]);
        env.extend(vec![-20.0; 100]);
        let frames = env.len() as u64 * 10;
        let p = SilenceParams { threshold_db: -45.0, min_ms: 1000, keep_ms: 250 };
        let cuts = detect(&env, 10, frames, &[0..frames], p, 1000);
        assert_eq!(cuts, vec![1250..2750]);
        assert_eq!(total(&cuts), 1500);
        // Only within what is kept.
        let cuts = detect(&env, 10, frames, &[0..1500], p, 1000);
        assert!(cuts.is_empty(), "half a second of it is too short");
        let cuts = detect(&env, 10, frames, &[0..2600], p, 1000);
        assert_eq!(cuts, vec![1250..2350]);
    }

    #[test]
    fn silence_at_the_ends() {
        let env = vec![-70.0; 300];
        let cuts = detect(&env, 10, 3000, &[0..3000], SilenceParams { threshold_db: -45.0, min_ms: 500, keep_ms: 100 }, 1000);
        assert_eq!(cuts, vec![100..2900]);
    }
}
