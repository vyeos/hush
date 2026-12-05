//! Linux: the source's volume in PulseAudio, or in PipeWire through its
//! PulseAudio server, which is what desktops' sound settings change. Hush
//! records through cpal's PulseAudio host there, so a device's id is the
//! source name `pactl` takes. Without `pactl` (or on bare ALSA) there is no
//! control and Hush uses its software gain.
//!
//! `pactl` reports and takes a percentage, where 100% is the source's
//! normal level; Hush's slider covers 0 to 150%.

use std::process::Command;

use anyhow::{Context, Result, bail};

use super::Level;

/// The slider's top, as a share of the source's normal level.
const MAX: f32 = 1.5;

fn pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The first channel's percentage from `pactl get-source-volume`:
/// "Volume: front-left: 65536 / 100% / 0.00 dB, ..."
fn parse(text: &str) -> Option<(f32, Option<f32>)> {
    let line = text.lines().find(|l| l.trim_start().starts_with("Volume:"))?;
    let mut parts = line.split('/');
    parts.next()?;
    let percent: f32 = parts.next()?.trim().trim_end_matches('%').parse().ok()?;
    let db = parts.next().and_then(|p| p.split(',').next()).and_then(|p| p.trim().trim_end_matches("dB").trim().parse().ok());
    Some((percent / 100.0, db))
}

pub fn get(device_id: &str) -> Option<Level> {
    let (share, db) = parse(&pactl(&["get-source-volume", device_id])?)?;
    Some(Level { scalar: (share / MAX).clamp(0.0, 1.0), db, range_db: None })
}

pub fn set(device_id: &str, scalar: f32) -> Result<()> {
    let percent = format!("{}%", (scalar * MAX * 100.0).round() as u32);
    let status = Command::new("pactl")
        .args(["set-source-volume", device_id, &percent])
        .status()
        .context("pactl isn't installed")?;
    if !status.success() {
        bail!("Couldn't set the input level");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_pactl_output() {
        let text = "Volume: front-left: 42597 /  65% / -11.23 dB,   front-right: 42597 /  65% / -11.23 dB\n        balance 0.00\n";
        let (share, db) = super::parse(text).unwrap();
        assert!((share - 0.65).abs() < 1e-6);
        assert_eq!(db, Some(-11.23));
    }
}
