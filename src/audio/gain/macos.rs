//! macOS: the device's input volume in CoreAudio, the slider in System
//! Settings > Sound > Input. cpal's device id is the device UID; the device
//! is found by comparing UIDs. Some devices expose one main control, others
//! one per channel (elements 1 and 2); both are handled.

use std::ffi::c_void;
use std::ptr::{NonNull, null};

use anyhow::{Result, bail};
use objc2_core_audio::{
    AudioDeviceID, AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectHasProperty,
    AudioObjectID, AudioObjectPropertyAddress, AudioObjectSetPropertyData, kAudioDevicePropertyDeviceUID,
    kAudioDevicePropertyVolumeDecibels, kAudioDevicePropertyVolumeRangeDecibels, kAudioDevicePropertyVolumeScalar,
    kAudioHardwarePropertyDevices, kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyScopeInput, kAudioObjectSystemObject,
};
use objc2_core_foundation::{CFRetained, CFString};

use super::Level;

fn address(selector: u32, scope: u32, element: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: selector, mScope: scope, mElement: element }
}

fn devices() -> Vec<AudioDeviceID> {
    let addr = address(kAudioHardwarePropertyDevices, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain);
    let mut size = 0u32;
    unsafe {
        if AudioObjectGetPropertyDataSize(
            kAudioObjectSystemObject as AudioObjectID,
            NonNull::from(&addr),
            0,
            null(),
            NonNull::from(&mut size),
        ) != 0
        {
            return Vec::new();
        }
        let mut ids = vec![0 as AudioDeviceID; size as usize / std::mem::size_of::<AudioDeviceID>()];
        if AudioObjectGetPropertyData(
            kAudioObjectSystemObject as AudioObjectID,
            NonNull::from(&addr),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::new(ids.as_mut_ptr() as *mut c_void).unwrap(),
        ) != 0
        {
            return Vec::new();
        }
        ids.truncate(size as usize / std::mem::size_of::<AudioDeviceID>());
        ids
    }
}

fn uid(device: AudioDeviceID) -> Option<String> {
    let addr = address(kAudioDevicePropertyDeviceUID, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain);
    let mut uid: *mut CFString = std::ptr::null_mut();
    let mut size = std::mem::size_of::<*mut CFString>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            NonNull::from(&addr),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut uid).cast(),
        )
    };
    if status != 0 {
        return None;
    }
    // The UID comes back under the create rule: take ownership of it.
    NonNull::new(uid).map(|p| unsafe { CFRetained::from_raw(p) }.to_string())
}

fn find(device_id: &str) -> Option<AudioDeviceID> {
    devices().into_iter().find(|&d| uid(d).as_deref() == Some(device_id))
}

/// The elements carrying an input volume: the main one, or channels 1 and 2.
fn elements(device: AudioDeviceID) -> Vec<u32> {
    let has = |element: u32| unsafe {
        AudioObjectHasProperty(
            device,
            NonNull::from(&address(kAudioDevicePropertyVolumeScalar, kAudioObjectPropertyScopeInput, element)),
        )
    };
    if has(kAudioObjectPropertyElementMain) {
        vec![kAudioObjectPropertyElementMain]
    } else {
        [1, 2].into_iter().filter(|&e| has(e)).collect()
    }
}

fn get_f32(device: AudioDeviceID, selector: u32, element: u32) -> Option<f32> {
    let addr = address(selector, kAudioObjectPropertyScopeInput, element);
    let mut value = 0f32;
    let mut size = std::mem::size_of::<f32>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            NonNull::from(&addr),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    (status == 0).then_some(value)
}

pub fn get(device_id: &str) -> Option<Level> {
    let device = find(device_id)?;
    let element = *elements(device).first()?;
    let scalar = get_f32(device, kAudioDevicePropertyVolumeScalar, element)?;
    let db = get_f32(device, kAudioDevicePropertyVolumeDecibels, element);
    let range = {
        let addr = address(kAudioDevicePropertyVolumeRangeDecibels, kAudioObjectPropertyScopeInput, element);
        let mut range = [0f64; 2];
        let mut size = std::mem::size_of::<[f64; 2]>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                device,
                NonNull::from(&addr),
                0,
                null(),
                NonNull::from(&mut size),
                NonNull::from(&mut range).cast(),
            )
        };
        (status == 0).then_some((range[0] as f32, range[1] as f32))
    };
    Some(Level { scalar, db, range_db: range })
}

pub fn set(device_id: &str, scalar: f32) -> Result<()> {
    let Some(device) = find(device_id) else { bail!("The input is gone") };
    let elements = elements(device);
    if elements.is_empty() {
        bail!("This input has no level control");
    }
    for element in elements {
        let addr = address(kAudioDevicePropertyVolumeScalar, kAudioObjectPropertyScopeInput, element);
        let status = unsafe {
            AudioObjectSetPropertyData(
                device,
                NonNull::from(&addr),
                0,
                null(),
                std::mem::size_of::<f32>() as u32,
                NonNull::from(&scalar).cast(),
            )
        };
        if status != 0 {
            bail!("Couldn't set the input level (CoreAudio error {status})");
        }
    }
    Ok(())
}
