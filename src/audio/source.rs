//! An open recording: its WAV file mapped into memory and read as `f32`.
//!
//! Mapping, not reading: the samples stay in the file and the system pages
//! in what playback, drawing or export touches, then lets it go again. An
//! hour of 48 kHz audio costs the app a few megabytes of overview, not the
//! 690 MB the samples would take as `f32` (docs/ARCHITECTURE.md).

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use memmap2::Mmap;

use super::wav::{self, SampleKind, WavInfo};

pub struct Source {
    map: Mmap,
    pub info: WavInfo,
}

impl Source {
    pub fn open(wav_path: &Path) -> Result<Arc<Self>> {
        let file = File::open(wav_path).with_context(|| format!("Couldn't open {}", wav_path.display()))?;
        // SAFETY: the file is opened read-only. If another program truncates
        // it while it is mapped, reads past the new end would fault; Hush
        // itself never writes to a file it has open (saving goes through a
        // new file and a rename after the source is dropped).
        let map = unsafe { Mmap::map(&file)? };
        let info = wav::parse(&map)?;
        Ok(Arc::new(Self { map, info }))
    }

    pub fn rate(&self) -> u32 {
        self.info.rate
    }

    pub fn channels(&self) -> usize {
        self.info.channels as usize
    }

    pub fn frames(&self) -> u64 {
        self.info.frames()
    }

    /// Appends up to `frames` interleaved frames from `start` to `out`,
    /// stopping at the end of the file. Returns how many were read.
    pub fn read(&self, start: u64, frames: usize, out: &mut Vec<f32>) -> usize {
        let total = self.frames();
        if start >= total {
            return 0;
        }
        let frames = frames.min((total - start) as usize);
        let fb = self.info.frame_bytes();
        let from = self.info.data_offset as usize + start as usize * fb;
        let bytes = &self.map[from..from + frames * fb];
        out.reserve(frames * self.channels());
        match self.info.kind {
            SampleKind::I16 => {
                out.extend(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0))
            }
            SampleKind::I24 => out.extend(
                bytes.chunks_exact(3).map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0),
            ),
            SampleKind::I32 => out.extend(
                bytes
                    .chunks_exact(4)
                    .map(|b| (i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64 / 2_147_483_648.0) as f32),
            ),
            SampleKind::F32 => {
                out.extend(bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])))
            }
        }
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav::WavWriter;

    #[test]
    fn reads_what_was_written() {
        let dir = std::env::temp_dir().join("hush-tests");
        std::fs::create_dir_all(&dir).unwrap();
        for kind in [SampleKind::I16, SampleKind::I24, SampleKind::I32, SampleKind::F32] {
            let path = dir.join(format!("src-{}.wav", kind.bytes()));
            let samples: Vec<f32> = (0..2000).map(|i| ((i as f32) * 0.01).sin() * 0.8).collect();
            let mut w = WavWriter::create(&path, 16_000, 2, kind, false).unwrap();
            w.write(&samples).unwrap();
            w.finish(&[]).unwrap();
            let source = Source::open(&path).unwrap();
            assert_eq!(source.frames(), 1000);
            let mut out = Vec::new();
            assert_eq!(source.read(990, 50, &mut out), 10);
            assert_eq!(out.len(), 20);
            let step = if kind == SampleKind::I16 { 1.0 / 16000.0 } else { 1e-6 };
            for (a, b) in out.iter().zip(&samples[1980..]) {
                assert!((a - b).abs() <= step, "{kind:?}: {a} vs {b}");
            }
        }
    }
}
