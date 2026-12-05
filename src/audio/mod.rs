//! The engine: recording, reading, editing, rendering and writing audio. It
//! knows nothing about the UI, takes paths and parameters, and returns plain
//! data, so all of it can run off the UI thread and be tested without a window.
//!
//! - [`wav`]: reading and writing WAV, crash-safe while recording, markers as cue points
//! - [`source`]: a WAV file mapped into memory, read as `f32` frames
//! - [`decode`]: other formats, decoded once into a cached WAV
//! - [`analysis`]: the waveform overview and the loudness envelope, in one pass
//! - [`edit`]: the edit list (what is kept, fades, effects) and timeline math
//! - [`silence`]: finding the silences to remove
//! - [`render`]: the source through the edits and effects, as played and exported
//! - [`dsp`]: high-pass filter, noise reduction, loudness
//! - [`resample`]: sample-rate conversion
//! - [`devices`], [`recorder`], [`gain`]: inputs, recording, the input level
//! - [`player`]: playback
//! - [`export`]: WAV, FLAC, MP3 and Opus
//! - [`transcribe`]: local speech to text with whisper.cpp
//! - [`library`]: the recordings folder

pub mod analysis;
pub mod decode;
pub mod devices;
pub mod dsp;
pub mod edit;
pub mod export;
pub mod gain;
pub mod library;
pub mod player;
pub mod recorder;
pub mod render;
pub mod resample;
pub mod silence;
pub mod source;
pub mod transcribe;
pub mod wav;

/// Decibels relative to full scale for a linear amplitude.
pub fn db(amplitude: f32) -> f32 {
    20.0 * amplitude.max(1e-9).log10()
}

/// The linear amplitude for decibels.
pub fn amplitude(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// "4:12.6", or "1:04:12.6" past an hour.
pub fn format_time(frames: u64, rate: u32) -> String {
    let tenths = frames * 10 / rate.max(1) as u64;
    let (h, m, s, t) = (tenths / 36_000, tenths / 600 % 60, tenths / 10 % 60, tenths % 10);
    if h > 0 { format!("{h}:{m:02}:{s:02}.{t}") } else { format!("{m}:{s:02}.{t}") }
}

/// "4:12", without tenths, for lists.
pub fn format_duration(frames: u64, rate: u32) -> String {
    let secs = frames / rate.max(1) as u64;
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "2.4 MB"
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.0} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / KB / KB)
    } else {
        format!("{:.2} GB", b / KB / KB / KB)
    }
}

/// "48 kHz", "44.1 kHz"
pub fn format_rate(rate: u32) -> String {
    if rate % 1000 == 0 { format!("{} kHz", rate / 1000) } else { format!("{:.1} kHz", rate as f32 / 1000.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_times() {
        assert_eq!(format_time(0, 48_000), "0:00.0");
        assert_eq!(format_time(48_000 * 252 + 28_800, 48_000), "4:12.6");
        assert_eq!(format_time(48_000 * 3852, 48_000), "1:04:12.0");
        assert_eq!(format_duration(48_000 * 61, 48_000), "1:01");
    }

    #[test]
    fn decibels_round_trip() {
        assert!((db(amplitude(-12.0)) + 12.0).abs() < 1e-4);
        assert!((db(1.0)).abs() < 1e-6);
    }
}
