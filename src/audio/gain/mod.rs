//! The input level: the device's own gain, set through the system, not a
//! multiplier in Hush. Turning up samples in software after the converter
//! can't undo clipping that already happened in it, and turning them down
//! can't stop it; only the device's gain can. Each system has its own way:
//!
//! - Windows: the capture endpoint's `IAudioEndpointVolume` ([`windows`])
//! - macOS: the device's input volume properties in CoreAudio ([`macos`])
//! - Linux: the PulseAudio (or PipeWire) source's volume, through `pactl` ([`linux`])
//!
//! A device with no gain control (many USB interfaces have a knob instead)
//! gives `None`, and Hush falls back to a software gain, saying so.
//!
//! Calls may block for a moment, so they run in the background.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod imp {
    pub fn get(_: &str) -> Option<super::Level> {
        None
    }
    pub fn set(_: &str, _: f32) -> anyhow::Result<()> {
        anyhow::bail!("This system has no input level control")
    }
}

/// A device's input level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// The slider's position, 0 to 1, as the system's own settings show it.
    pub scalar: f32,
    /// The gain in dB and the range it moves over, where the system says.
    pub db: Option<f32>,
    pub range_db: Option<(f32, f32)>,
}

/// The input level of the device with cpal id `device_id`, or `None` if it
/// has no control Hush can reach.
pub fn get(device_id: &str) -> Option<Level> {
    imp::get(device_id)
}

/// Sets the slider position (0 to 1).
pub fn set(device_id: &str, scalar: f32) -> anyhow::Result<()> {
    imp::set(device_id, scalar.clamp(0.0, 1.0))
}

/// Moves the level by `change_db`, as closely as the device allows: through
/// its dB range where the system gives one, otherwise by scaling the slider
/// (a guess, since slider curves differ; auto-level measures again after).
pub fn adjust_db(device_id: &str, change_db: f32) -> anyhow::Result<Level> {
    let level = get(device_id).ok_or_else(|| anyhow::anyhow!("This input has no level control"))?;
    let scalar = match (level.db, level.range_db) {
        (Some(db), Some((lo, hi))) if hi > lo => {
            // Endpoint sliders are close to linear in dB over their range.
            let target = (db + change_db).clamp(lo, hi);
            (target - lo) / (hi - lo)
        }
        _ => level.scalar * super::amplitude(change_db),
    };
    set(device_id, scalar)?;
    get(device_id).ok_or_else(|| anyhow::anyhow!("The input went away"))
}
