//! Edits, kept apart from the audio: which stretches of the source are kept
//! and in what order, fades, and effects. The file is never touched until
//! the edits are saved, and undo is a copy of this small list.
//!
//! Two clocks: **source** frames count through the file as recorded, and
//! **timeline** frames through what is kept, as it plays. Markers, fades and
//! silences are in source frames, so a later cut doesn't move them.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadeKind {
    In,
    Out,
}

/// A fade over a stretch of the source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    pub start: u64,
    pub end: u64,
    pub kind: FadeKind,
}

/// Loudness targets for "Even out the level" (integrated, in LUFS).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Loudness {
    /// −16 LUFS: the usual podcast and spoken-word level.
    Podcast,
    /// −14 LUFS: what streaming services play at.
    Streaming,
}

impl Loudness {
    pub fn target(self) -> f32 {
        match self {
            Self::Podcast => -16.0,
            Self::Streaming => -14.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Podcast => "-16 LUFS",
            Self::Streaming => "-14 LUFS",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Effects {
    /// Cut rumble and handling noise below 80 Hz.
    pub high_pass: bool,
    /// RNNoise noise reduction.
    pub denoise: bool,
    pub loudness: Option<Loudness>,
    /// The gain that brings the edit to the loudness target, worked out in
    /// the background ([`crate::audio::dsp::measure`]); 0 without a target.
    pub gain_db: f32,
}

impl Effects {
    pub fn any(&self) -> bool {
        self.high_pass || self.denoise || self.loudness.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edits {
    /// The kept stretches of the source, in playing order. Never empty
    /// ranges.
    pub segments: Vec<Range<u64>>,
    pub fades: Vec<Fade>,
    pub effects: Effects,
}

impl Edits {
    /// Everything kept, nothing changed.
    pub fn new(frames: u64) -> Self {
        let segments = if frames > 0 { vec![0..frames] } else { Vec::new() };
        Self { segments, fades: Vec::new(), effects: Effects::default() }
    }

    /// Whether the edits change nothing about a source of `frames` frames.
    pub fn is_identity(&self, frames: u64) -> bool {
        self.fades.is_empty()
            && !self.effects.any()
            && (self.segments == [0..frames] || (frames == 0 && self.segments.is_empty()))
    }

    /// The timeline's length.
    pub fn len(&self) -> u64 {
        self.segments.iter().map(|r| r.end - r.start).sum()
    }

    /// The source frame playing at timeline frame `t` (the end of the last
    /// segment at or past the end).
    pub fn to_source(&self, t: u64) -> u64 {
        let mut left = t;
        for r in &self.segments {
            let len = r.end - r.start;
            if left < len {
                return r.start + left;
            }
            left -= len;
        }
        self.segments.last().map_or(0, |r| r.end)
    }

    /// Where source frame `s` plays on the timeline, or `None` if it was cut.
    pub fn to_timeline(&self, s: u64) -> Option<u64> {
        let mut t = 0;
        for r in &self.segments {
            if r.contains(&s) {
                return Some(t + s - r.start);
            }
            t += r.end - r.start;
        }
        None
    }

    /// The source stretches that make up timeline frames `t0..t1`, in order.
    pub fn pieces(&self, t0: u64, t1: u64) -> Vec<Range<u64>> {
        let mut out = Vec::new();
        let mut t = 0;
        for r in &self.segments {
            let len = r.end - r.start;
            let (a, b) = (t0.max(t), t1.min(t + len));
            if a < b {
                out.push(r.start + (a - t)..r.start + (b - t));
            }
            t += len;
            if t >= t1 {
                break;
            }
        }
        out
    }

    #[cfg(test)]
    /// Index of the segment playing at timeline frame `t`, and where that
    /// segment starts on the timeline.
    pub fn segment_at(&self, t: u64) -> Option<(usize, u64)> {
        let mut start = 0;
        for (i, r) in self.segments.iter().enumerate() {
            let len = r.end - r.start;
            if t < start + len {
                return Some((i, start));
            }
            start += len;
        }
        None
    }

    /// Removes timeline frames `t0..t1`.
    pub fn cut(&mut self, t0: u64, t1: u64) {
        let gone = self.pieces(t0, t1);
        self.remove_source(&gone);
    }

    /// Keeps only timeline frames `t0..t1`.
    pub fn keep(&mut self, t0: u64, t1: u64) {
        let kept = self.pieces(t0, t1);
        self.segments = kept;
    }

    /// Removes source stretches wherever they are kept.
    pub fn remove_source(&mut self, gone: &[Range<u64>]) {
        let mut segments = Vec::with_capacity(self.segments.len() + gone.len());
        for r in &self.segments {
            let mut pieces = vec![r.clone()];
            for g in gone {
                pieces = pieces
                    .into_iter()
                    .flat_map(|p| {
                        if g.end <= p.start || g.start >= p.end {
                            vec![p]
                        } else {
                            [p.start..g.start.max(p.start), g.end.min(p.end)..p.end]
                                .into_iter()
                                .filter(|q| q.start < q.end)
                                .collect()
                        }
                    })
                    .collect();
            }
            segments.extend(pieces);
        }
        // Neighbours that meet again in the source become one segment.
        let mut merged: Vec<Range<u64>> = Vec::with_capacity(segments.len());
        for r in segments {
            match merged.last_mut() {
                Some(last) if last.end == r.start => last.end = r.end,
                _ => merged.push(r),
            }
        }
        self.segments = merged;
    }

    /// Fades timeline frames `t0..t1` in or out.
    pub fn add_fade(&mut self, t0: u64, t1: u64, kind: FadeKind) {
        if t1 <= t0 {
            return;
        }
        let start = self.to_source(t0);
        let end = self.to_source(t1 - 1) + 1;
        if end > start {
            self.fades.push(Fade { start, end, kind });
        }
    }

    /// The fades' gain at source frame `s`: an equal-power curve, so a fade
    /// sounds even rather than dropping away at the end.
    pub fn fade_gain(&self, s: u64) -> f32 {
        let mut gain = 1.0;
        for f in &self.fades {
            if s >= f.start && s < f.end {
                let x = (s - f.start) as f32 / (f.end - f.start) as f32;
                let x = match f.kind {
                    FadeKind::In => x,
                    FadeKind::Out => 1.0 - x,
                };
                gain *= (x * std::f32::consts::FRAC_PI_2).sin();
            }
        }
        gain
    }

    /// The timeline frames where one kept stretch meets the next: each gets
    /// a few milliseconds' crossfade when rendered, so a cut never clicks.
    pub fn joins(&self) -> Vec<u64> {
        let mut t = 0;
        let mut out = Vec::new();
        for r in self.segments.iter().take(self.segments.len().saturating_sub(1)) {
            t += r.end - r.start;
            out.push(t);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_and_maps() {
        let mut e = Edits::new(1000);
        e.cut(100, 200);
        assert_eq!(e.segments, vec![0..100, 200..1000]);
        assert_eq!(e.len(), 900);
        assert_eq!(e.to_source(100), 200);
        assert_eq!(e.to_timeline(250), Some(150));
        assert_eq!(e.to_timeline(150), None);
        assert_eq!(e.pieces(50, 150), vec![50..100, 200..250]);
        e.cut(50, 150);
        assert_eq!(e.segments, vec![0..50, 250..1000]);
        assert_eq!(e.joins(), vec![50]);
        e.keep(10, 60);
        assert_eq!(e.segments, vec![10..50, 250..260]);
        assert_eq!(e.len(), 50);
    }

    #[test]
    fn removes_source_stretches_and_merges() {
        let mut e = Edits::new(1000);
        e.remove_source(&[0..10, 300..400, 990..1200]);
        assert_eq!(e.segments, vec![10..300, 400..990]);
        let mut e = Edits::new(100);
        e.remove_source(&[40..60]);
        e.remove_source(&[]);
        assert_eq!(e.segments, vec![0..40, 60..100]);
    }

    #[test]
    fn fades_curve_and_identity() {
        let mut e = Edits::new(1000);
        assert!(e.is_identity(1000));
        e.add_fade(0, 100, FadeKind::In);
        assert!(!e.is_identity(1000));
        assert_eq!(e.fade_gain(0), 0.0);
        assert!((e.fade_gain(50) - (0.5f32 * std::f32::consts::FRAC_PI_2).sin()).abs() < 1e-6);
        assert_eq!(e.fade_gain(500), 1.0);
        e.add_fade(900, 1000, FadeKind::Out);
        assert!(e.fade_gain(999) < 0.02);
    }

    #[test]
    fn segment_lookup() {
        let mut e = Edits::new(1000);
        e.cut(100, 200);
        assert_eq!(e.segment_at(99), Some((0, 0)));
        assert_eq!(e.segment_at(100), Some((1, 100)));
        assert_eq!(e.segment_at(900), None);
    }
}
