//! The input: opening it, its meter and level, auto-setting the level,
//! monitoring, and recording takes.
//!
//! The input is open only while something needs it (a take, the Input panel,
//! auto-level), so the system's microphone light means Hush is listening.
//! One timer ([`Studio::ensure_tick`]) drives everything live, the meter,
//! the take's waveform and the playhead, about 30 times a second, and stops
//! when nothing is live.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

use gpui::*;

use super::{InputState, Status, Studio};
use crate::audio::recorder::{Command, Input, InputSettings};
use crate::audio::{self, devices, gain, library};

/// The live waveform of a take keeps the last minute (a peak per 10 ms).
pub const LIVE_KEEP: usize = 6_000;
/// How often the meter, the take and the playhead are looked at.
const TICK: Duration = Duration::from_millis(33);
/// The meter's peak hold, and how fast the bar falls back.
const HOLD_FOR: Duration = Duration::from_millis(1500);
const FALL_DB_PER_SECOND: f32 = 26.0;
/// The meter's floor.
pub const FLOOR_DB: f32 = -60.0;
/// How often the free space is looked at while recording or testing.
const FREE_EVERY: Duration = Duration::from_secs(5);
/// The software level's range, for inputs without one of their own.
pub const SOFT_GAIN_RANGE: (f32, f32) = (-24.0, 24.0);

/// What the meter shows, per recorded channel, in dBFS.
#[derive(Clone, Copy)]
pub struct Meter {
    /// Peak, falling back slowly.
    pub level: [f32; 2],
    /// Loudness over the last 10 ms (RMS).
    pub rms: [f32; 2],
    pub hold: [f32; 2],
    hold_at: [Instant; 2],
    pub clipped: bool,
    pub channels: usize,
    last: Instant,
}

impl Default for Meter {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            level: [FLOOR_DB; 2],
            rms: [FLOOR_DB; 2],
            hold: [FLOOR_DB; 2],
            hold_at: [now; 2],
            clipped: false,
            channels: 1,
            last: now,
        }
    }
}

impl Meter {
    fn feed(&mut self, peaks: [f32; 2], rms: [f32; 2], channels: usize) {
        let now = Instant::now();
        let fall = FALL_DB_PER_SECOND * now.duration_since(self.last).as_secs_f32();
        self.last = now;
        self.channels = channels.clamp(1, 2);
        for c in 0..2 {
            let db = audio::db(peaks[c]).max(FLOOR_DB);
            self.rms[c] = audio::db(rms[c]).max(FLOOR_DB).min(db.max(self.level[c] - fall));
            self.level[c] = db.max(self.level[c] - fall);
            if db >= self.hold[c] || now.duration_since(self.hold_at[c]) > HOLD_FOR {
                self.hold[c] = db.max(self.level[c]);
                self.hold_at[c] = now;
            }
        }
    }
}

/// The take being recorded.
pub struct TakeState {
    pub path: PathBuf,
    pub paused: bool,
    pub frames: u64,
    pub rate: u32,
}

impl Studio {
    pub(crate) fn list_devices(&mut self, cx: &mut Context<Self>) {
        let work = cx.background_executor().spawn(async move { devices::inputs() });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            this.update(cx, |studio, cx| {
                studio.devices = found;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn input_settings(&self, cx: &App) -> InputSettings {
        let p = self.prefs.read(cx);
        InputSettings { device_id: p.device.clone(), rate: p.rate, channels: p.channels, kind: p.kind }
    }

    pub(crate) fn open_input(&self) -> Option<&Input> {
        match &self.input {
            InputState::Open(input) => Some(input),
            _ => None,
        }
    }

    /// Opens the input in the background (unless it is open or opening), and
    /// starts a take once it is if `then_record`.
    pub(crate) fn ensure_input(&mut self, then_record: bool, cx: &mut Context<Self>) {
        match &self.input {
            InputState::Open(_) => {
                if then_record {
                    self.send_start(cx);
                }
                return;
            }
            InputState::Opening if !then_record => return,
            _ => {}
        }
        self.input = InputState::Opening;
        self.input_gen += 1;
        let generation = self.input_gen;
        let settings = self.input_settings(cx);
        let soft = audio::amplitude(self.prefs.read(cx).soft_gain_db);
        let work = cx.background_executor().spawn(async move {
            let input = Input::open(&settings, soft)?;
            let level = input.device_id.as_deref().and_then(gain::get);
            anyhow::Ok((input, level))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |studio, cx| {
                if studio.input_gen != generation {
                    return;
                }
                match result {
                    Ok((input, level)) => {
                        // Monitoring stays on across a restart for new settings.
                        if std::mem::take(&mut studio.monitor_after_open) {
                            input.shared.monitor_on.store(true, Ordering::Relaxed);
                            input.send(Command::Monitor(true));
                        }
                        studio.meter = super::Meter::default();
                        studio.level = level;
                        studio.input = InputState::Open(input);
                        studio.free_checked = None;
                        studio.ensure_tick(cx);
                        if then_record {
                            studio.send_start(cx);
                        }
                    }
                    Err(err) => {
                        studio.input = InputState::Failed(err.to_string());
                        studio.monitor_after_open = false;
                        if then_record {
                            studio.show_osd(format!("Can't record: {err}"), cx);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Closes the input once nothing needs it. Closing joins its thread, so
    /// it happens in the background.
    pub(crate) fn release_input(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() || self.input_open {
            return;
        }
        self.drop_input(cx);
    }

    fn drop_input(&mut self, cx: &mut Context<Self>) {
        self.input_gen += 1;
        self.monitor_after_open = false;
        let old = std::mem::replace(&mut self.input, InputState::Closed);
        if let InputState::Open(input) = old {
            cx.background_executor().spawn(async move { drop(input) }).detach();
        }
        self.level = None;
        cx.notify();
    }

    /// The device, rate or channels changed: open the input again with them,
    /// if it was open (never in the middle of a take), monitoring if it was.
    pub(crate) fn reopen_input(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            return;
        }
        let was_open = !matches!(self.input, InputState::Closed);
        let monitoring = self.monitoring();
        self.drop_input(cx);
        if was_open && self.input_open {
            self.monitor_after_open = monitoring;
            self.ensure_input(false, cx);
        }
    }

    /// Runs the live timer while anything is live.
    pub(crate) fn ensure_tick(&mut self, cx: &mut Context<Self>) {
        if self._tick.is_some() {
            return;
        }
        self._tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let go_on = this.update(cx, |studio, cx| studio.tick(cx)).unwrap_or(false);
                if !go_on {
                    break;
                }
            }
            this.update(cx, |studio, _| studio._tick = None).ok();
        }));
    }

    /// One look at everything live. Returns whether to keep ticking.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let mut live = false;
        if let InputState::Open(input) = &self.input {
            live = true;
            let shared = input.shared.clone();
            let channels = input.channels as usize;
            let peaks = shared.take_peaks();
            self.meter.feed(peaks, shared.rms(), channels);
            if shared.clipped.swap(false, Ordering::Relaxed) {
                self.meter.clipped = true;
            }
            let error = shared.error.lock().unwrap().take();
            if let Some(take) = self.recording.as_mut() {
                take.frames = shared.recorded.load(Ordering::Relaxed);
                let drained: Vec<f32> = std::mem::take(&mut *shared.live.lock().unwrap());
                self.live.extend(drained);
                let over = self.live.len().saturating_sub(LIVE_KEEP);
                self.live.drain(..over);
            }
            if self.free_checked.is_none_or(|t| t.elapsed() > FREE_EVERY) {
                self.check_free_space(cx);
            }
            if let Some(error) = error {
                self.show_osd(error, cx);
                if self.recording.is_some() {
                    self.stop_take(cx);
                } else {
                    self.drop_input(cx);
                }
            }
        }
        if self.tick_playback(cx) {
            live = true;
        }
        cx.notify();
        live
    }

    fn check_free_space(&mut self, cx: &mut Context<Self>) {
        self.free_checked = Some(Instant::now());
        let Some(folder) = self.prefs.read(cx).folder.clone() else { return };
        let work = cx.background_executor().spawn(async move {
            let at = if folder.exists() { folder } else { folder.parent().map(PathBuf::from).unwrap_or(folder) };
            fs4::available_space(&at).ok()
        });
        cx.spawn(async move |this, cx| {
            let free = work.await;
            this.update(cx, |studio, _| studio.free_bytes = free).ok();
        })
        .detach();
    }

    /// Seconds of recording the free space holds, at the input's format.
    pub(crate) fn time_left(&self) -> Option<u64> {
        let input = self.open_input()?;
        Some(self.free_bytes? / input.bytes_per_second().max(1))
    }

    // Takes

    /// R: starts a take, or stops the one recording.
    pub(crate) fn toggle_record(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.stop_take(cx);
            return;
        }
        if matches!(self.input, InputState::Opening) {
            return;
        }
        self.start_take(cx);
    }

    fn start_take(&mut self, cx: &mut Context<Self>) {
        self.stop_playback(cx);
        self.menu = None;
        self.ensure_input(true, cx);
    }

    /// Asks the open input to start writing a new take.
    fn send_start(&mut self, cx: &mut Context<Self>) {
        let prefs = self.prefs(cx);
        let Some(folder) = prefs.folder.clone().or_else(library::default_folder) else {
            self.show_osd("Choose a folder for recordings in Settings", cx);
            return;
        };
        if let Err(err) = std::fs::create_dir_all(&folder) {
            self.show_osd(format!("Can't use the recordings folder: {err}"), cx);
            return;
        }
        let path = library::new_take_path(&folder, prefs.naming, SystemTime::now());
        let Some(input) = self.open_input() else { return };
        let rate = input.rate;
        let (tx, rx) = flume::bounded(1);
        input.send(Command::Start(path.clone(), prefs.kind, tx));
        cx.spawn(async move |this, cx| {
            let result = rx.recv_async().await.unwrap_or_else(|_| Err(anyhow::anyhow!("The input closed")));
            this.update(cx, |studio, cx| {
                match result {
                    Ok(()) => {
                        studio.live.clear();
                        studio.recording =
                            Some(TakeState { path: path.clone(), paused: false, frames: 0, rate });
                        studio.doc = None;
                        studio.status = Status::Idle;
                        studio.title = super::file_stem(&path).into();
                        studio.ensure_tick(cx);
                    }
                    Err(err) => {
                        studio.show_osd(format!("Can't record: {err:#}"), cx);
                        studio.release_input(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Stops the take, then opens it.
    pub(crate) fn stop_take(&mut self, cx: &mut Context<Self>) {
        if self.recording.take().is_none() {
            return;
        }
        let Some(input) = self.open_input() else {
            self.show_osd("The input closed before the take was finished", cx);
            return;
        };
        let (tx, rx) = flume::bounded(1);
        input.send(Command::Stop(tx));
        self.status = Status::Loading;
        cx.spawn(async move |this, cx| {
            let result = rx.recv_async().await.unwrap_or_else(|_| Err(anyhow::anyhow!("The input closed")));
            this.update(cx, |studio, cx| {
                studio.live.clear();
                match result {
                    Ok(done) => {
                        studio.release_input(cx);
                        studio.open(done.path, cx);
                        studio.refresh_library(cx);
                    }
                    Err(err) => {
                        studio.status = Status::Idle;
                        studio.show_osd(format!("The take couldn't be finished: {err:#}"), cx);
                        // What was written is still there, and repaired on the next scan.
                        studio.refresh_library(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Space while recording: pause or resume the take.
    pub(crate) fn toggle_pause_take(&mut self, cx: &mut Context<Self>) {
        let Some(take) = self.recording.as_mut() else { return };
        take.paused = !take.paused;
        let paused = take.paused;
        if let Some(input) = self.open_input() {
            input.send(Command::Pause(paused));
        }
        cx.notify();
    }

    // Monitoring and level

    pub(crate) fn monitoring(&self) -> bool {
        self.monitor_after_open || self.open_input().is_some_and(|i| i.shared.monitor_on.load(Ordering::Relaxed))
    }

    pub(crate) fn toggle_monitor(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.open_input() else {
            // Not open yet: monitor (or not) as soon as it is.
            self.monitor_after_open = !self.monitor_after_open;
            let on = self.monitor_after_open;
            self.ensure_input(false, cx);
            self.monitor_after_open = on;
            cx.notify();
            return;
        };
        let on = !input.shared.monitor_on.load(Ordering::Relaxed);
        input.shared.monitor_on.store(on, Ordering::Relaxed);
        input.send(Command::Monitor(on));
        if on {
            // The one thing the button can't say: monitoring through speakers feeds back.
            self.show_osd("Monitoring: use headphones", cx);
        }
        cx.notify();
    }

    /// Whether the level slider moves the device's own level (the technical
    /// note: real input gain where the system has it), or Hush's software gain.
    pub(crate) fn hardware_level(&self) -> bool {
        self.level.is_some()
    }

    /// The level slider's position, 0 to 1.
    pub(crate) fn level_position(&self, cx: &App) -> f32 {
        match self.level {
            Some(level) => level.scalar,
            None => {
                let (lo, hi) = SOFT_GAIN_RANGE;
                (self.prefs.read(cx).soft_gain_db - lo) / (hi - lo)
            }
        }
    }

    /// The level as text: the device's dB where it says, else a percentage;
    /// the software gain in dB.
    pub(crate) fn level_text(&self, cx: &App) -> String {
        match self.level {
            Some(level) => match level.db {
                Some(db) => format!("{db:+.1} dB"),
                None => format!("{:.0}%", level.scalar * 100.0),
            },
            None => format!("{:+.1} dB", self.prefs.read(cx).soft_gain_db),
        }
    }

    /// Moves the level slider to `position` (0 to 1).
    pub(crate) fn set_level_position(&mut self, position: f32, cx: &mut Context<Self>) {
        let position = position.clamp(0.0, 1.0);
        if let Some(level) = self.level.as_mut() {
            level.scalar = position;
            level.db = level.range_db.map(|(lo, hi)| lo + (hi - lo) * position);
            self.level_next = Some(position);
            self.pump_level(cx);
        } else {
            let (lo, hi) = SOFT_GAIN_RANGE;
            let db = ((lo + (hi - lo) * position) * 2.0).round() / 2.0;
            self.set_soft_gain(db, cx);
        }
        cx.notify();
    }

    fn set_soft_gain(&mut self, db: f32, cx: &mut Context<Self>) {
        let (lo, hi) = SOFT_GAIN_RANGE;
        let db = db.clamp(lo, hi);
        if let Some(input) = self.open_input() {
            input.shared.set_soft_gain(audio::amplitude(db));
        }
        self.prefs.update(cx, |p, cx| p.change(|p| p.soft_gain_db = db, cx));
    }

    /// Sets the device's level to the latest slider position, one call at a
    /// time (a drag sends many; only the newest waiting one is kept).
    fn pump_level(&mut self, cx: &mut Context<Self>) {
        if self.level_busy {
            return;
        }
        let Some(scalar) = self.level_next.take() else { return };
        let Some(id) = self.open_input().and_then(|i| i.device_id.clone()) else { return };
        self.level_busy = true;
        let work = cx.background_executor().spawn(async move { gain::set(&id, scalar) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |studio, cx| {
                studio.level_busy = false;
                if let Err(err) = result {
                    studio.show_osd(format!("Couldn't change the level: {err}"), cx);
                }
                studio.pump_level(cx);
            })
            .ok();
        })
        .detach();
    }

    // The Input panel's choices

    pub(crate) fn pick_device(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.menu = None;
        self.prefs.update(cx, |p, cx| p.change(|p| p.device = id, cx));
        self.reopen_input(cx);
    }

    pub(crate) fn pick_format(
        &mut self,
        edit: impl FnOnce(&mut crate::prefs::Prefs),
        cx: &mut Context<Self>,
    ) {
        if self.recording.is_some() {
            self.show_osd("Stop the take to change the format", cx);
            return;
        }
        let before = self.input_settings(cx);
        self.prefs.update(cx, |p, cx| p.change(edit, cx));
        let after = self.input_settings(cx);
        // The bit depth is only how a take is written: the input stays open.
        if let InputState::Open(input) = &mut self.input {
            input.kind = after.kind;
        }
        if (InputSettings { kind: before.kind, ..after }) != before {
            self.reopen_input(cx);
        }
        cx.notify();
    }

    pub(crate) fn clear_clip(&mut self, cx: &mut Context<Self>) {
        self.meter.clipped = false;
        cx.notify();
    }
}
