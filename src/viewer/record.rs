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
/// Auto-level listens this long, and aims the loudest peak here.
pub const AUTO_LEVEL_FOR: Duration = Duration::from_secs(5);
pub const AUTO_TARGET_DB: f32 = -12.0;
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
    pub markers: usize,
    /// Stop on its own after this many frames.
    pub stop_at: Option<u64>,
}

/// Auto-level is listening.
pub struct AutoLevel {
    pub started: Instant,
    pub peak: f32,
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
        if self.recording.is_some() || self.input_open || self.auto_level.is_some() {
            return;
        }
        self.drop_input(cx);
    }

    fn drop_input(&mut self, cx: &mut Context<Self>) {
        self.input_gen += 1;
        let old = std::mem::replace(&mut self.input, InputState::Closed);
        if let InputState::Open(input) = old {
            cx.background_executor().spawn(async move { drop(input) }).detach();
        }
        self.level = None;
        cx.notify();
    }

    /// The device or format changed: open the input again with them, if it
    /// was open (never in the middle of a take).
    pub(crate) fn reopen_input(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            return;
        }
        let was_open = !matches!(self.input, InputState::Closed);
        self.drop_input(cx);
        if was_open && (self.input_open || self.auto_level.is_some()) {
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
            if let Some(auto) = self.auto_level.as_mut() {
                auto.peak = auto.peak.max(peaks[0]).max(peaks[1]);
                if auto.started.elapsed() >= AUTO_LEVEL_FOR {
                    self.finish_auto_level(cx);
                }
            }
            let error = shared.error.lock().unwrap().take();
            if let Some(take) = self.recording.as_mut() {
                take.frames = shared.recorded.load(Ordering::Relaxed);
                let drained: Vec<f32> = std::mem::take(&mut *shared.live.lock().unwrap());
                self.live.extend(drained);
                let over = self.live.len().saturating_sub(LIVE_KEEP);
                self.live.drain(..over);
                if take.stop_at.is_some_and(|at| take.frames >= at) {
                    self.show_osd("Stopped at the time set", cx);
                    self.stop_take(cx);
                }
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
        // Progress bars.
        if self.export.is_some() || self.transcribing.is_some() {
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
    pub(crate) fn toggle_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.stop_take(cx);
            return;
        }
        if matches!(self.input, InputState::Opening) {
            return;
        }
        self.leave_then(window, cx, |studio, _, cx| studio.start_take(cx));
    }

    fn start_take(&mut self, cx: &mut Context<Self>) {
        self.stop_playback(cx);
        self.silence = None;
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
        input.send(Command::Start(path.clone(), tx));
        let stop_at = (prefs.stop_after_min > 0).then(|| prefs.stop_after_min as u64 * 60 * rate as u64);
        cx.spawn(async move |this, cx| {
            let result = rx.recv_async().await.unwrap_or_else(|_| Err(anyhow::anyhow!("The input closed")));
            this.update(cx, |studio, cx| {
                match result {
                    Ok(()) => {
                        studio.live.clear();
                        studio.recording =
                            Some(TakeState { path: path.clone(), paused: false, frames: 0, rate, markers: 0, stop_at });
                        studio.doc = None;
                        studio.status = Status::Idle;
                        studio.selection = None;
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
        let Some(take) = self.recording.take() else { return };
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
                        let markers = match done.markers.len() {
                            0 => String::new(),
                            1 => " and a marker".into(),
                            n => format!(" and {n} markers"),
                        };
                        studio.show_osd(format!("Recorded {}{markers}", audio::format_time(done.frames, take.rate)), cx);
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
        self.show_osd(if paused { "Paused" } else { "Recording" }, cx);
        cx.notify();
    }

    /// M while recording.
    pub(crate) fn mark_take(&mut self, cx: &mut Context<Self>) {
        let Some(take) = self.recording.as_mut() else { return };
        take.markers += 1;
        let n = take.markers;
        if let Some(input) = self.open_input() {
            input.send(Command::Marker);
        }
        self.show_osd(format!("Marker {n}"), cx);
    }

    // Monitoring and level

    pub(crate) fn monitoring(&self) -> bool {
        self.open_input().is_some_and(|i| i.shared.monitor_on.load(Ordering::Relaxed))
    }

    pub(crate) fn toggle_monitor(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.open_input() else {
            self.ensure_input(false, cx);
            return;
        };
        let on = !input.shared.monitor_on.load(Ordering::Relaxed);
        input.shared.monitor_on.store(on, Ordering::Relaxed);
        input.send(Command::Monitor(on));
        self.show_osd(if on { "Monitoring: use headphones" } else { "Monitoring off" }, cx);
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

    /// Nudges the level by `change_db`.
    pub(crate) fn nudge_level(&mut self, change_db: f32, cx: &mut Context<Self>) {
        match (self.level, self.open_input().and_then(|i| i.device_id.clone())) {
            (Some(_), Some(id)) => {
                let work = cx.background_executor().spawn(async move { gain::adjust_db(&id, change_db) });
                cx.spawn(async move |this, cx| {
                    let result = work.await;
                    this.update(cx, |studio, cx| match result {
                        Ok(level) => {
                            studio.level = Some(level);
                            cx.notify();
                        }
                        Err(err) => studio.show_osd(format!("Couldn't change the level: {err}"), cx),
                    })
                    .ok();
                })
                .detach();
            }
            _ => {
                let db = self.prefs.read(cx).soft_gain_db + change_db;
                self.set_soft_gain(db, cx);
            }
        }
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

    // Auto-level

    pub(crate) fn start_auto_level(&mut self, cx: &mut Context<Self>) {
        if self.auto_level.is_some() {
            self.auto_level = None;
            self.show_osd("Auto-level stopped", cx);
            self.release_input(cx);
            return;
        }
        self.auto_level = Some(AutoLevel { started: Instant::now(), peak: 0.0 });
        self.ensure_input(false, cx);
        self.ensure_tick(cx);
        cx.notify();
    }

    fn finish_auto_level(&mut self, cx: &mut Context<Self>) {
        let Some(auto) = self.auto_level.take() else { return };
        let peak_db = audio::db(auto.peak);
        if peak_db < -60.0 {
            self.show_osd("Didn't hear anything. Speak while it listens.", cx);
            self.release_input(cx);
            return;
        }
        let change = AUTO_TARGET_DB - peak_db;
        if change.abs() < 1.0 {
            self.show_osd("The level is right: peaks near -12 dBFS", cx);
        } else {
            self.nudge_level(change, cx);
            self.show_osd(format!("Level {} by {:.0} dB: peaks near -12 dBFS", if change > 0.0 { "raised" } else { "lowered" }, change.abs()), cx);
        }
        self.meter.clipped = false;
        self.release_input(cx);
    }

    pub(crate) fn auto_level_left(&self) -> Option<u64> {
        let auto = self.auto_level.as_ref()?;
        Some(AUTO_LEVEL_FOR.saturating_sub(auto.started.elapsed()).as_secs() + 1)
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
        self.prefs.update(cx, |p, cx| p.change(edit, cx));
        self.reopen_input(cx);
    }

    pub(crate) fn clear_clip(&mut self, cx: &mut Context<Self>) {
        self.meter.clipped = false;
        cx.notify();
    }
}
