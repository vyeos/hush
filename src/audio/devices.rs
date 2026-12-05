//! Input and output devices, through cpal. Listing can take a moment on some
//! systems, so it runs in the background.

use cpal::traits::{DeviceTrait, HostTrait};

/// An input as the picker shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct InputDevice {
    /// cpal's id: the WASAPI endpoint id, the CoreAudio UID, or the
    /// PulseAudio source name. The input level ([`super::gain`]) finds the
    /// device by it too.
    pub id: String,
    pub name: String,
    pub is_default: bool,
    /// Sample rates it offers among the usual ones, lowest first.
    pub rates: Vec<u32>,
    /// The most channels it offers (Hush records one or two).
    pub channels: u16,
}

/// The rates the settings offer, when the device has them.
pub const RATES: [u32; 4] = [16_000, 44_100, 48_000, 96_000];

pub fn host() -> cpal::Host {
    cpal::default_host()
}

fn id_of(device: &cpal::Device) -> Option<String> {
    device.id().ok().map(|id| id.id().to_string())
}

fn name_of(device: &cpal::Device) -> String {
    device.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "Unknown input".into())
}

pub fn inputs() -> Vec<InputDevice> {
    let host = host();
    let default = host.default_input_device().and_then(|d| id_of(&d));
    let Ok(devices) = host.input_devices() else { return Vec::new() };
    let mut out: Vec<InputDevice> = devices
        .filter_map(|device| {
            let id = id_of(&device)?;
            let configs: Vec<_> = device.supported_input_configs().ok()?.collect();
            if configs.is_empty() {
                return None;
            }
            let rates = RATES.iter().copied().filter(|&r| configs.iter().any(|c| c.contains_rate(r))).collect();
            let channels = configs.iter().map(|c| c.channels()).max().unwrap_or(1);
            Some(InputDevice {
                is_default: default.as_deref() == Some(id.as_str()),
                name: name_of(&device),
                id,
                rates,
                channels,
            })
        })
        .collect();
    out.sort_by_key(|d| !d.is_default);
    out
}

/// The input with this id, or the system's default for `None` (or an id
/// that is gone, such as a USB microphone unplugged since last time).
pub fn find_input(id: Option<&str>) -> Option<cpal::Device> {
    let host = host();
    if let Some(id) = id {
        if let Ok(mut devices) = host.input_devices() {
            if let Some(d) = devices.find(|d| id_of(d).as_deref() == Some(id)) {
                return Some(d);
            }
        }
    }
    host.default_input_device()
}

pub fn input_id(device: &cpal::Device) -> Option<String> {
    id_of(device)
}

pub fn input_name(device: &cpal::Device) -> String {
    name_of(device)
}

pub fn default_output() -> Option<cpal::Device> {
    host().default_output_device()
}

/// Whether a stream error ends the stream. Glitches (a buffer that came too
/// late or too early, which Windows reports for the first packet of many
/// inputs), a rerouted default device and a refused real-time priority
/// leave it running; the caller counts or ignores them.
pub fn fatal(e: &cpal::Error) -> bool {
    !matches!(e.kind(), cpal::ErrorKind::Xrun | cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied)
}
