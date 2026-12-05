//! Actions, their key bindings, and the shortcut list the help panel shows.
//!
//! Bindings live in three key contexts (as in Leaf):
//!
//! - `Studio`, on the window root: shortcuts with Ctrl / Cmd and function
//!   keys. They work while typing in a text box (the box's own bindings,
//!   such as Ctrl C, sit deeper and win).
//! - `Stage`, on the focused stage: plain keys such as R, Space and M. The
//!   text boxes (search, rename) are not inside it, so typing an "r" there
//!   types an "r".
//! - `Dialog`, on the root in place of `Studio` while a dialog is up.
//!
//! Keep [`SHORTCUTS`] in step with [`bind_keys`].

use gpui::{App, KeyBinding, actions};

actions!(
    studio,
    [
        Record,
        PlayPause,
        AddMarker,
        CutSelection,
        KeepSelection,
        FadeIn,
        FadeOut,
        SilenceMode,
        ApplySilence,
        SelectAll,
        SeekBack,
        SeekForward,
        SeekBackSmall,
        SeekForwardSmall,
        GoStart,
        GoEnd,
        Undo,
        Redo,
        Save,
        SaveCopy,
        Export,
        Open,
        ZoomIn,
        ZoomOut,
        ZoomFit,
        ToggleLibrary,
        ToggleTranscript,
        ToggleInput,
        FindInTranscript,
        ToggleFullscreen,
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

mod_keys!(OPEN_KEYS, "Cmd O", "Ctrl O");
mod_keys!(SAVE_KEYS, "Cmd S", "Ctrl S");
mod_keys!(SAVE_COPY_KEYS, "Cmd Shift S", "Ctrl Shift S");
mod_keys!(EXPORT_KEYS, "Cmd E", "Ctrl E");
mod_keys!(UNDO_KEYS, "Cmd Z", "Ctrl Z");
mod_keys!(REDO_KEYS, "Cmd Shift Z", "Ctrl Y");
mod_keys!(SELECT_ALL_KEYS, "Cmd A", "Ctrl A");
mod_keys!(SETTINGS_KEYS, "Cmd ,", "Ctrl ,");
mod_keys!(INPUT_KEYS, "Cmd I", "Ctrl I");
mod_keys!(LIBRARY_KEYS, "Cmd L", "Ctrl L");
mod_keys!(TRANSCRIPT_KEYS, "Cmd T", "Ctrl T");
mod_keys!(FIND_KEYS, "Cmd F", "Ctrl F");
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
            ("M", "Add a marker"),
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
            ("Click", "Play from there"),
        ],
    ),
    (
        "Edit",
        &[
            ("Drag", "Select"),
            (SELECT_ALL_KEYS, "Select all"),
            ("Del", "Cut the selection"),
            ("K", "Keep only the selection"),
            ("I / O", "Fade in / out"),
            ("S", "Remove silences"),
            ("Enter", "Apply"),
            (UNDO_KEYS, "Undo"),
            (REDO_KEYS, "Redo"),
        ],
    ),
    (
        "File",
        &[
            (OPEN_KEYS, "Open a recording"),
            (SAVE_KEYS, "Save the edits"),
            (SAVE_COPY_KEYS, "Save a copy"),
            (EXPORT_KEYS, "Export"),
            (LIBRARY_KEYS, "Recordings list"),
            (TRANSCRIPT_KEYS, "Transcript"),
            (FIND_KEYS, "Search the transcript"),
        ],
    ),
    (
        "View",
        &[
            (ZOOM_KEYS, "Zoom in / out"),
            ("Ctrl wheel", "Zoom at the pointer"),
            ("Wheel", "Scroll a zoomed waveform"),
            (FIT_KEYS, "Fit to window"),
            ("F / F11", "Full screen"),
            ("?", "This panel"),
            (SETTINGS_KEYS, "Settings"),
        ],
    ),
];

pub fn bind_keys(cx: &mut App) {
    let studio = Some("Studio");
    let stage = Some("Stage");
    cx.bind_keys([
        KeyBinding::new("secondary-o", Open, studio),
        KeyBinding::new("secondary-s", Save, studio),
        KeyBinding::new("secondary-shift-s", SaveCopy, studio),
        KeyBinding::new("secondary-e", Export, studio),
        KeyBinding::new("secondary-z", Undo, studio),
        KeyBinding::new("secondary-shift-z", Redo, studio),
        KeyBinding::new("ctrl-y", Redo, studio),
        KeyBinding::new("secondary-=", ZoomIn, studio),
        KeyBinding::new("secondary--", ZoomOut, studio),
        KeyBinding::new("secondary-0", ZoomFit, studio),
        KeyBinding::new("secondary-l", ToggleLibrary, studio),
        KeyBinding::new("secondary-t", ToggleTranscript, studio),
        KeyBinding::new("secondary-i", ToggleInput, studio),
        KeyBinding::new("secondary-f", FindInTranscript, studio),
        KeyBinding::new("secondary-,", ToggleSettings, studio),
        KeyBinding::new("f11", ToggleFullscreen, studio),
        KeyBinding::new("escape", Escape, studio),
        KeyBinding::new("escape", Escape, Some("Dialog")),
        KeyBinding::new("secondary-q", Quit, None),
        KeyBinding::new("secondary-w", Quit, None),
        KeyBinding::new("secondary-a", SelectAll, stage),
        KeyBinding::new("r", Record, stage),
        KeyBinding::new("space", PlayPause, stage),
        KeyBinding::new("m", AddMarker, stage),
        KeyBinding::new("delete", CutSelection, stage),
        KeyBinding::new("backspace", CutSelection, stage),
        KeyBinding::new("k", KeepSelection, stage),
        KeyBinding::new("i", FadeIn, stage),
        KeyBinding::new("o", FadeOut, stage),
        KeyBinding::new("s", SilenceMode, stage),
        KeyBinding::new("enter", ApplySilence, Some("Silence")),
        KeyBinding::new("left", SeekBack, stage),
        KeyBinding::new("right", SeekForward, stage),
        KeyBinding::new("shift-left", SeekBackSmall, stage),
        KeyBinding::new("shift-right", SeekForwardSmall, stage),
        KeyBinding::new("home", GoStart, stage),
        KeyBinding::new("end", GoEnd, stage),
        KeyBinding::new("f", ToggleFullscreen, stage),
        KeyBinding::new("shift-/", ToggleHelp, stage),
        KeyBinding::new("?", ToggleHelp, stage),
    ]);
}
