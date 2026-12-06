//! Actions, their key bindings, and the shortcut list the help panel shows.
//!
//! Bindings live in two key contexts (as in Leaf):
//!
//! - `Studio`, on the window root: shortcuts with Ctrl / Cmd and function
//!   keys. They work while typing in a text box (the box's own bindings,
//!   such as Ctrl C, sit deeper and win).
//! - `Stage`, on the focused stage: plain keys such as R, Space and M. The
//!   text boxes (search, rename) are not inside it, so typing an "r" there
//!   types an "r".
//!
//! Keep [`SHORTCUTS`] in step with [`bind_keys`].

use gpui::{App, KeyBinding, actions};

actions!(
    studio,
    [
        Record,
        PlayPause,
        SeekBack,
        SeekForward,
        SeekBackSmall,
        SeekForwardSmall,
        GoStart,
        GoEnd,
        ZoomIn,
        ZoomOut,
        ZoomFit,
        ToggleLibrary,
        ToggleInput,
        ToggleMaximize,
        Escape,
        ToggleHelp,
        ToggleSettings,
        Quit,
    ]
);

macro_rules! mod_keys {
    ($name:ident, $mac:literal, $other:literal) => {
        pub const $name: &str = if cfg!(target_os = "macos") { $mac } else { $other };
    };
}

mod_keys!(SETTINGS_KEYS, "Cmd ,", "Ctrl ,");
mod_keys!(INPUT_KEYS, "Cmd I", "Ctrl I");
mod_keys!(LIBRARY_KEYS, "Cmd B", "Ctrl B");
mod_keys!(ZOOM_IN_KEYS, "Cmd =", "Ctrl =");
mod_keys!(ZOOM_OUT_KEYS, "Cmd -", "Ctrl -");
mod_keys!(ZOOM_KEYS, "Cmd = / Cmd -", "Ctrl = / Ctrl -");
mod_keys!(FIT_KEYS, "Cmd 0", "Ctrl 0");

/// (key, description) pairs shown in the shortcuts panel, grouped.
pub const SHORTCUTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Record",
        &[
            ("R", "Record / stop"),
            ("Space", "Pause / resume a take"),
            (INPUT_KEYS, "Input and level"),
        ],
    ),
    (
        "Play",
        &[
            ("Space", "Play / pause"),
            ("Left / Right", "Back / forward 5 s"),
            ("Shift Left / Right", "Back / forward 1 s"),
            ("Home / End", "Start / end"),
            ("Click", "Move the playhead there"),
        ],
    ),
    (
        "View",
        &[
            (LIBRARY_KEYS, "Recordings list"),
            (ZOOM_KEYS, "Zoom in / out"),
            ("Ctrl wheel", "Zoom at the pointer"),
            ("Wheel", "Scroll a zoomed waveform"),
            (FIT_KEYS, "Fit to window"),
            ("F", "Maximize / restore the window"),
            ("?", "This panel"),
            (SETTINGS_KEYS, "Settings"),
        ],
    ),
];

pub fn bind_keys(cx: &mut App) {
    let studio = Some("Studio");
    let stage = Some("Stage");
    cx.bind_keys([
        KeyBinding::new("secondary-=", ZoomIn, studio),
        KeyBinding::new("secondary--", ZoomOut, studio),
        KeyBinding::new("secondary-0", ZoomFit, studio),
        KeyBinding::new("secondary-b", ToggleLibrary, studio),
        KeyBinding::new("secondary-i", ToggleInput, studio),
        KeyBinding::new("secondary-,", ToggleSettings, studio),
        KeyBinding::new("f11", ToggleMaximize, studio),
        KeyBinding::new("escape", Escape, studio),
        KeyBinding::new("secondary-q", Quit, None),
        KeyBinding::new("secondary-w", Quit, None),
        KeyBinding::new("r", Record, stage),
        KeyBinding::new("space", PlayPause, stage),
        KeyBinding::new("left", SeekBack, stage),
        KeyBinding::new("right", SeekForward, stage),
        KeyBinding::new("shift-left", SeekBackSmall, stage),
        KeyBinding::new("shift-right", SeekForwardSmall, stage),
        KeyBinding::new("home", GoStart, stage),
        KeyBinding::new("end", GoEnd, stage),
        KeyBinding::new("f", ToggleMaximize, stage),
        KeyBinding::new("shift-/", ToggleHelp, stage),
        KeyBinding::new("?", ToggleHelp, stage),
    ]);
}
