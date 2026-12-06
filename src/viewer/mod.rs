//! The studio: what is open, recording or playing, and how it is shown.
//! Drawing lives in [`crate::ui`]; the audio itself in [`crate::audio`].
//!
//! Each file adds methods to [`Studio`] for one concern:
//!
//! - [`keys`]: actions, key bindings and the shortcut list
//! - [`record`]: the input, its meter and level, and recording takes
//! - [`files`]: opening recordings, the recordings list, rename and delete
//! - [`playback`]: playing, seeking, and where the waveform is scrolled to
//! - [`chrome`]: the on-screen message, panels, menus, full screen and Escape

mod chrome;
mod files;
pub mod keys;
pub mod playback;
pub mod record;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use gpui::*;

use crate::audio::analysis::Overview;
use crate::audio::devices::InputDevice;
use crate::audio::gain::Level;
use crate::audio::library::Entry;
use crate::audio::player::Player;
use crate::audio::recorder::Input;
use crate::audio::source::Source;
use crate::family::panel::{Closed, Settings};
use crate::prefs::Prefs;
use crate::ui::input::TextInput;

pub use keys::{Quit, bind_keys};
pub use playback::Drag;
pub use record::Meter;

pub enum Status {
    Idle,
    Loading,
    Error(String),
    Ready,
}

/// The recording on screen.
pub struct Doc {
    pub path: PathBuf,
    pub source: Arc<Source>,
    pub overview: Arc<Overview>,
    pub bytes: u64,
}

impl Doc {
    pub fn rate(&self) -> u32 {
        self.source.rate()
    }

    /// The recording's length in frames.
    pub fn len(&self) -> u64 {
        self.source.frames()
    }
}

/// A recording being renamed in the list.
pub struct Renaming {
    pub path: PathBuf,
    pub input: Entity<TextInput>,
    pub _subscription: Subscription,
}

/// A drop-down menu that is open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// The open file's path and details, from its name in the title bar.
    Info,
    Device,
    Entry(usize),
}

pub enum InputState {
    Closed,
    Opening,
    Open(Input),
    Failed(String),
}

pub struct Studio {
    pub focus_handle: FocusHandle,
    pub(crate) window_title: SharedString,
    pub(crate) prefs: Entity<Prefs>,
    pub(crate) status: Status,
    /// The name in the title bar.
    pub(crate) title: SharedString,
    pub(crate) doc: Option<Doc>,
    pub(crate) load_gen: usize,
    pub(crate) load_cancel: Arc<AtomicBool>,
    pub(crate) _load: Option<Task<()>>,

    // The recordings list.
    /// The folder listed.
    pub(crate) library_folder: Option<PathBuf>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) search: Entity<TextInput>,
    pub(crate) query: String,
    pub(crate) renaming: Option<Renaming>,
    pub(crate) scan_gen: usize,
    pub(crate) _scan: Option<Task<()>>,
    pub(crate) list_scroll: ScrollHandle,

    // The input and recording.
    pub(crate) input: InputState,
    pub(crate) input_gen: usize,
    pub(crate) devices: Vec<InputDevice>,
    pub(crate) level: Option<Level>,
    /// A level being set on the device, and the next one waiting for it.
    pub(crate) level_busy: bool,
    pub(crate) level_next: Option<f32>,
    pub(crate) meter: Meter,
    pub(crate) recording: Option<record::TakeState>,
    /// Peaks of the take being recorded, newest last, bounded by
    /// [`record::LIVE_KEEP`].
    pub(crate) live: VecDeque<f32>,
    pub(crate) free_bytes: Option<u64>,
    pub(crate) free_checked: Option<Instant>,
    pub(crate) level_drag: bool,
    pub(crate) level_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) _tick: Option<Task<()>>,

    // Playback and the waveform.
    pub(crate) player: Player,
    /// The playhead when not playing, in frames.
    pub(crate) playhead: u64,
    /// Frames per logical pixel; `None` fits the whole recording to the window.
    pub(crate) zoom: Option<f64>,
    /// The frame at the waveform's left edge when zoomed in.
    pub(crate) scroll: f64,
    pub(crate) wave_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub(crate) drag: Option<Drag>,
    pub(crate) wave_cache: Rc<RefCell<playback::WaveCache>>,

    // Panels and chrome.
    pub(crate) help: bool,
    pub(crate) settings: Entity<Settings>,
    pub(crate) settings_open: bool,
    pub(crate) input_open: bool,
    /// Turn monitoring back on once the input opens (it was on before a
    /// restart for new settings).
    pub(crate) monitor_after_open: bool,
    pub(crate) menu: Option<Menu>,
    _subscriptions: Vec<Subscription>,
    pub(crate) osd: Option<SharedString>,
    pub(crate) osd_gen: usize,
    pub(crate) osd_task: Option<Task<()>>,
    pub(crate) fullscreen: bool,
    pub(crate) chrome_visible: bool,
    pub(crate) chrome_gen: usize,
    pub(crate) controls_hovered: bool,
    pub(crate) hide_task: Option<Task<()>>,
}

impl Studio {
    pub fn new(initial: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = cx.new(|cx| Settings::new(&crate::APP, cx));
        let prefs = cx.new(|_| Prefs::load());
        settings.update(cx, |s, cx| s.set_app_section(prefs.clone().into(), cx));
        let search = cx.new(|cx| TextInput::new("Search recordings", window, cx));

        let subscriptions = vec![
            cx.subscribe(&settings, |this, _, _: &Closed, cx| this.close_settings(cx)),
            // The title bar shows the update button.
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe(&prefs, |this, _, cx| this.prefs_changed(cx)),
            cx.subscribe_in(&search, window, Self::on_search_event),
        ];
        let folder = prefs.read(cx).folder.clone();

        let mut studio = Self {
            focus_handle: cx.focus_handle(),
            window_title: SharedString::default(),
            prefs,
            status: Status::Idle,
            title: SharedString::default(),
            doc: None,
            load_gen: 0,
            load_cancel: Arc::default(),
            _load: None,
            library_folder: None,
            entries: Vec::new(),
            search,
            query: String::new(),
            renaming: None,
            scan_gen: 0,
            _scan: None,
            list_scroll: ScrollHandle::new(),
            input: InputState::Closed,
            input_gen: 0,
            devices: Vec::new(),
            level: None,
            level_busy: false,
            level_next: None,
            meter: Meter::default(),
            recording: None,
            live: VecDeque::new(),
            free_bytes: None,
            free_checked: None,
            level_drag: false,
            level_bounds: Rc::default(),
            _tick: None,
            player: Player::new(),
            playhead: 0,
            zoom: None,
            scroll: 0.,
            wave_bounds: Rc::default(),
            drag: None,
            wave_cache: Rc::default(),
            help: false,
            settings,
            settings_open: false,
            input_open: false,
            monitor_after_open: false,
            menu: None,
            _subscriptions: subscriptions,
            osd: None,
            osd_gen: 0,
            osd_task: None,
            fullscreen: false,
            chrome_visible: true,
            chrome_gen: 0,
            controls_hovered: false,
            hide_task: None,
        };
        studio.scan_library(folder, cx);
        studio.list_devices(cx);
        if let Some(path) = initial {
            studio.open(path, cx);
        }
        studio
    }

    pub(crate) fn prefs(&self, cx: &App) -> Prefs {
        self.prefs.read(cx).clone()
    }

    /// A recording is shown and nothing is loading.
    pub(crate) fn ready(&self) -> bool {
        self.doc.is_some() && matches!(self.status, Status::Ready)
    }

    /// The settings changed (here or in the Settings panel).
    fn prefs_changed(&mut self, cx: &mut Context<Self>) {
        let folder = self.prefs.read(cx).folder.clone();
        if self.library_folder != folder {
            self.scan_library(folder, cx);
        }
        cx.notify();
    }
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned())
}

pub(crate) fn file_stem(path: &Path) -> String {
    path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| file_name(path))
}
