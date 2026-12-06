//! What differs between Windows, macOS and Linux outside the app itself:
//! the app id, the macOS menu bar and Dock icon, and "Open with" events.
//!
//! Windows takes its icon from the executable (see `build.rs`). Linux desktops
//! match the window's app id, `hush`, to the installed `hush.desktop` file.

use gpui::{App, KeyBinding, Menu, MenuItem, SystemMenuType};

use crate::viewer::Quit;

/// The window's app id on Linux. It must match the name of the `.desktop` file.
pub const APP_ID: &str = "hush";

/// Sets up the macOS menu bar and Dock icon; nothing to do elsewhere.
pub fn init(cx: &mut App) {
    if cfg!(target_os = "macos") {
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus(vec![Menu {
            name: "Hush".into(),
            items: vec![
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Quit Hush", Quit),
            ],
        }]);
    }

    #[cfg(target_os = "macos")]
    set_dock_icon();
}

/// Turns a `file://` URL from the system's "open file" event into a path,
/// decoding `%20`-style escapes. Other kinds of URL give `None`.
pub fn file_url_to_path(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // Skip an optional host ("file://localhost/...").
    let path = &rest[rest.find('/')?..];
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                decoded.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    let path = String::from_utf8(decoded).ok()?;
    // Windows-style "file:///C:/..." keeps the drive letter, not a leading slash.
    let path = match path.as_bytes() {
        [b'/', _, b':', ..] if cfg!(windows) => path[1..].to_string(),
        _ => path,
    };
    Some(path.into())
}

/// A binary started from a terminal has no bundle icon, so the Dock would
/// show a generic one; set it from the PNG `build.rs` renders.
#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    const ICON_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon-512.png"));

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(ICON_PNG);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        // SAFETY: on the main thread, with a valid, non-nil image.
        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}

#[cfg(test)]
mod tests {
    use super::file_url_to_path;

    #[test]
    fn decodes_file_urls() {
        let path = file_url_to_path("file:///Users/me/My%20Photos/a%2Bb.png").unwrap();
        assert_eq!(path, std::path::PathBuf::from("/Users/me/My Photos/a+b.png"));
        assert!(file_url_to_path("https://example.com/a.png").is_none());
    }
}

/// F: maximizes the window, or puts a maximized window back to the size it
/// had. (Hush has no full screen of its own; the waveform wants the bars.)
pub fn toggle_maximize(window: &mut gpui::Window) {
    if window.is_fullscreen() {
        window.toggle_fullscreen();
        return;
    }
    #[cfg(windows)]
    if window.is_maximized() {
        // GPUI's zoom only maximizes on Windows; restoring is the system's own call.
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SW_RESTORE, ShowWindowAsync};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(h) = handle.as_raw()
        {
            unsafe {
                let _ = ShowWindowAsync(HWND(h.hwnd.get() as *mut _), SW_RESTORE);
            }
            return;
        }
    }
    // macOS and Wayland toggle; elsewhere this maximizes.
    window.zoom_window();
}
