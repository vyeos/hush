//! Windows: the capture endpoint's master volume (`IAudioEndpointVolume`),
//! the same slider as Sound settings > Input > Volume. cpal's device id is
//! the endpoint id, so `IMMDeviceEnumerator::GetDevice` finds it directly.

use anyhow::{Context, Result};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::HSTRING;

use super::Level;

/// COM for the length of one call, on whatever thread runs it.
struct Com(bool);

impl Com {
    fn init() -> Self {
        // S_OK or S_FALSE: ours to undo. RPC_E_CHANGED_MODE: the thread is
        // already in another apartment, which works as it is.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn endpoint(device_id: &str) -> Result<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).context("No audio device enumerator")?;
        let device = enumerator.GetDevice(&HSTRING::from(device_id)).context("The input is gone")?;
        device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).context("The input has no level control")
    }
}

pub fn get(device_id: &str) -> Option<Level> {
    let _com = Com::init();
    let volume = endpoint(device_id).ok()?;
    unsafe {
        let scalar = volume.GetMasterVolumeLevelScalar().ok()?;
        let db = volume.GetMasterVolumeLevel().ok();
        let (mut lo, mut hi, mut step) = (0f32, 0f32, 0f32);
        let range = volume.GetVolumeRange(&mut lo, &mut hi, &mut step).ok().map(|_| (lo, hi));
        Some(Level { scalar, db, range_db: range })
    }
}

pub fn set(device_id: &str, scalar: f32) -> Result<()> {
    let _com = Com::init();
    let volume = endpoint(device_id)?;
    unsafe { volume.SetMasterVolumeLevelScalar(scalar, std::ptr::null()) }.context("Couldn't set the input level")
}
