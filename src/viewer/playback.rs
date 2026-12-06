//! Playing and seeking, the waveform's zoom and scroll, and pointing at it:
//! click (or drag) to move the playhead, the wheel to scroll and zoom.

use std::sync::Arc;

use gpui::*;

use super::Studio;
use crate::audio::analysis::{BLOCK, Overview};
use crate::audio::source::Source;

/// The closest zoom: a few frames per pixel.
const MIN_FRAMES_PER_PX: f64 = 4.0;
const ZOOM_STEP: f64 = 1.5;
/// Left / Right and Shift Left / Right, in seconds.
pub const SEEK_BIG: f64 = 5.0;
pub const SEEK_SMALL: f64 = 1.0;

#[derive(Clone, Copy)]
pub enum Drag {
    /// Moving the playhead along the waveform; `resume` plays again on release.
    Scrub { resume: bool },
}

/// The waveform as drawn: the lowest and highest sample under each column,
/// worked out again only when the recording, the view or the width changes
/// (not as the playhead moves).
#[derive(Default)]
pub struct WaveCache {
    pub key: Option<(usize, u64, u64, u32)>,
    pub columns: Arc<Vec<(f32, f32)>>,
}

impl WaveCache {
    /// Columns for `width` pixels starting at frame `start`, `per_px` frames each.
    pub fn columns(
        &mut self,
        key: usize,
        overview: &Overview,
        source: &Source,
        start: f64,
        per_px: f64,
        width: u32,
    ) -> Arc<Vec<(f32, f32)>> {
        let full = (key, start.to_bits(), per_px.to_bits(), width);
        if self.key != Some(full) {
            self.columns = Arc::new(if per_px < BLOCK as f64 {
                sample_columns(source, start, per_px, width)
            } else {
                columns(overview, start, per_px, width)
            });
            self.key = Some(full);
        }
        self.columns.clone()
    }
}

/// Zoomed in past the overview's blocks, which would show as flat steps:
/// the samples themselves, joined by straight lines, so the wave is drawn as
/// the curve it is. Reads only what is on screen.
fn sample_columns(source: &Source, start: f64, per_px: f64, width: u32) -> Vec<(f32, f32)> {
    let len = source.frames();
    let first = start.floor().max(0.0) as u64;
    let last = ((start + per_px * width as f64).ceil() as u64 + 2).min(len);
    if first >= last {
        return vec![(0., 0.); width as usize];
    }
    // Frames `first..last`: the lowest and highest channel of each.
    let channels = source.channels().max(1);
    let mut buf = Vec::new();
    source.read(first, (last - first) as usize, &mut buf);
    let frames: Vec<(f32, f32)> = buf
        .chunks_exact(channels)
        .map(|frame| frame.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &s| (lo.min(s), hi.max(s))))
        .collect();
    let Some(end) = frames.len().checked_sub(1) else { return vec![(0., 0.); width as usize] };
    // The line between samples at a fractional frame.
    let line = |t: f64| {
        let x = (t - first as f64).clamp(0.0, end as f64);
        let i = x as usize;
        let (a, b) = (frames[i], frames[(i + 1).min(end)]);
        let f = (x - i as f64) as f32;
        (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
    };
    (0..width)
        .map(|x| {
            let t0 = start + x as f64 * per_px;
            if t0 >= len as f64 {
                return (0., 0.);
            }
            let t1 = t0 + per_px;
            let (a, b) = (line(t0), line(t1));
            let (mut lo, mut hi) = (a.0.min(b.0), a.1.max(b.1));
            let inside = (t0.ceil().max(first as f64) as u64)..(t1.ceil() as u64).min(first + frames.len() as u64);
            for i in inside {
                let v = frames[(i - first) as usize];
                lo = lo.min(v.0);
                hi = hi.max(v.1);
            }
            (lo, hi)
        })
        .collect()
}

/// A column per pixel from the overview.
fn columns(overview: &Overview, start: f64, per_px: f64, width: u32) -> Vec<(f32, f32)> {
    (0..width)
        .map(|x| {
            let a = start + x as f64 * per_px;
            overview.range(a, (a + per_px).max(a + 1.0)).unwrap_or((0., 0.))
        })
        .collect()
}

impl Studio {
    /// Where the playhead is: the player's position while playing.
    pub(crate) fn position(&self) -> u64 {
        if self.player.playing() { self.player.position() } else { self.playhead }
    }

    pub(crate) fn playing(&self) -> bool {
        self.player.playing()
    }

    /// Space: play or pause; while recording, pause or resume the take.
    pub(crate) fn play_pause(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.toggle_pause_take(cx);
            return;
        }
        if self.player.playing() {
            self.stop_playback(cx);
        } else {
            self.play_from(None, cx);
        }
    }

    /// Plays from `at`, or from the playhead (from the start if it is at the end).
    pub(crate) fn play_from(&mut self, at: Option<u64>, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref() else { return };
        let len = doc.len();
        if len == 0 {
            return;
        }
        let mut from = at.unwrap_or(self.playhead);
        if at.is_none() && from >= len.saturating_sub(1) {
            from = 0;
        }
        self.playhead = from.min(len);
        self.player.play(doc.source.clone(), self.playhead);
        self.ensure_tick(cx);
        cx.notify();
    }

    pub(crate) fn stop_playback(&mut self, cx: &mut Context<Self>) {
        if self.player.playing() {
            self.playhead = self.player.position();
            self.player.pause();
            cx.notify();
        }
    }

    pub(crate) fn seek(&mut self, to: u64, cx: &mut Context<Self>) {
        let Some(len) = self.doc.as_ref().map(|d| d.len()) else { return };
        let to = to.min(len);
        if self.player.playing() {
            self.play_from(Some(to), cx);
        } else {
            self.playhead = to;
        }
        self.keep_in_view(to);
        cx.notify();
    }

    pub(crate) fn seek_by(&mut self, seconds: f64, cx: &mut Context<Self>) {
        let Some(rate) = self.doc.as_ref().map(|d| d.rate()) else { return };
        let to = self.position() as f64 + seconds * rate as f64;
        self.seek(to.max(0.0) as u64, cx);
    }

    /// The timer's playback half: follows the player. Returns whether playing.
    pub(crate) fn tick_playback(&mut self, cx: &mut Context<Self>) -> bool {
        let shared = self.player.shared.clone();
        if let Some(err) = shared.error.lock().unwrap().take() {
            self.show_osd(err, cx);
        }
        if shared.ended.swap(false, std::sync::atomic::Ordering::Relaxed) {
            self.playhead = self.doc.as_ref().map_or(0, |d| d.len());
            self.player.pause();
            return false;
        }
        if !self.player.playing() {
            return false;
        }
        let at = self.player.position();
        self.keep_in_view(at);
        true
    }

    // The view

    /// Frames per pixel and the frame at the left edge, for a waveform
    /// `width` pixels wide.
    pub(crate) fn view(&self, width: f32) -> (f64, f64) {
        view_of(self.doc.as_ref().map_or(0, |d| d.len()), self.zoom, self.scroll, width)
    }

    fn wave_width(&self) -> f32 {
        f32::from(self.wave_bounds.get().size.width).max(1.0)
    }

    /// Scrolls so `frame` is on screen when zoomed in (pages along, like
    /// a turned page, rather than dragging the waveform under the playhead).
    fn keep_in_view(&mut self, frame: u64) {
        let width = self.wave_width();
        let (per_px, start) = self.view(width);
        if self.zoom.is_none() {
            return;
        }
        let span = per_px * width as f64;
        let f = frame as f64;
        if f < start || f > start + span * 0.95 {
            self.scroll = (f - span * 0.1).max(0.0);
        } else {
            self.scroll = start;
        }
    }

    /// Zooms in (`steps` > 0) or out around frame `around`.
    pub(crate) fn zoom_by(&mut self, steps: i32, around: Option<u64>, cx: &mut Context<Self>) {
        let Some(len) = self.doc.as_ref().map(|d| d.len()) else { return };
        let width = self.wave_width();
        let (per_px, start) = self.view(width);
        let around = around.unwrap_or_else(|| self.position()) as f64;
        let at_px = ((around - start) / per_px).clamp(0.0, width as f64);
        let fit = len as f64 / width as f64;
        let next = (per_px / ZOOM_STEP.powi(steps)).clamp(MIN_FRAMES_PER_PX, fit.max(MIN_FRAMES_PER_PX));
        if next >= fit {
            self.zoom = None;
            self.scroll = 0.0;
        } else {
            self.zoom = Some(next);
            self.scroll = (around - at_px * next).max(0.0);
        }
        cx.notify();
    }

    pub(crate) fn zoom_fit(&mut self, cx: &mut Context<Self>) {
        self.zoom = None;
        self.scroll = 0.0;
        cx.notify();
    }

    /// The frame under window x.
    pub(crate) fn frame_at(&self, x: Pixels) -> u64 {
        let bounds = self.wave_bounds.get();
        let width = f32::from(bounds.size.width);
        let (per_px, start) = self.view(width);
        let dx = f32::from(x - bounds.origin.x).clamp(0.0, width) as f64;
        let len = self.doc.as_ref().map_or(0, |d| d.len());
        ((start + dx * per_px).max(0.0) as u64).min(len)
    }

    // Pointing

    pub(crate) fn wave_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        self.menu = None;
        if !self.ready() {
            return;
        }
        // A click moves the playhead there (and plays from there while playing);
        // dragging keeps moving it.
        let at = self.frame_at(event.position.x);
        self.drag = Some(Drag::Scrub { resume: false });
        self.seek(at, cx);
    }

    pub(crate) fn pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.level_drag {
            let b = self.level_bounds.get();
            let w = f32::from(b.size.width).max(1.0);
            let position = f32::from(event.position.x - b.origin.x) / w;
            self.set_level_position(position, cx);
            return;
        }
        if self.drag.is_none() {
            return;
        }
        if !event.dragging() {
            return;
        }
        let at = self.frame_at(event.position.x);
        if self.player.playing() {
            // Restarting playback on every move would stutter: move the
            // playhead, and play from there on release.
            self.player.pause();
            self.drag = Some(Drag::Scrub { resume: true });
        }
        self.playhead = at;
        cx.notify();
    }

    pub(crate) fn mouse_up(&mut self, cx: &mut Context<Self>) {
        if self.level_drag {
            self.level_drag = false;
            cx.notify();
            return;
        }
        if let Some(Drag::Scrub { resume: true }) = self.drag.take() {
            self.play_from(Some(self.playhead), cx);
        }
        cx.notify();
    }

    pub(crate) fn wave_wheel(&mut self, event: &ScrollWheelEvent, window: &Window, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        let delta = event.delta.pixel_delta(window.line_height());
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if event.modifiers.secondary() || event.modifiers.control {
            // Zoom at the pointer.
            let at = self.frame_at(event.position.x);
            if dy.abs() > 0.5 {
                self.zoom_by(if dy > 0.0 { 1 } else { -1 }, Some(at), cx);
            }
            return;
        }
        if self.zoom.is_none() {
            return;
        }
        let width = self.wave_width();
        let (per_px, start) = self.view(width);
        // Vertical wheels scroll sideways too; a touchpad's sideways swipe as is.
        let px = if dx.abs() > dy.abs() { -dx } else { -dy };
        self.scroll = (start + px as f64 * per_px).max(0.0);
        cx.notify();
    }
}

/// Frames per pixel and the frame at the left edge, for a recording `len`
/// frames long shown `width` pixels wide.
pub fn view_of(len: u64, zoom: Option<f64>, scroll: f64, width: f32) -> (f64, f64) {
    let len = len as f64;
    let width = width.max(1.0) as f64;
    let fit = (len / width).max(1e-6);
    match zoom {
        Some(per_px) if per_px < fit => (per_px, scroll.clamp(0.0, (len - per_px * width).max(0.0))),
        _ => (fit, 0.0),
    }
}
