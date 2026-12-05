//! Playing and seeking, the waveform's zoom and scroll, and pointing at it:
//! click to play from there, drag to select, the wheel to scroll and zoom.
//!
//! Frames here are timeline frames (the edit as it plays) unless named
//! source frames.

use std::sync::Arc;

use gpui::*;

use super::Studio;
use crate::audio::analysis::Overview;
use crate::audio::edit::Edits;

/// The closest zoom: a few frames per pixel.
const MIN_FRAMES_PER_PX: f64 = 4.0;
const ZOOM_STEP: f64 = 1.5;
/// Left / Right and Shift Left / Right, in seconds.
pub const SEEK_BIG: f64 = 5.0;
pub const SEEK_SMALL: f64 = 1.0;
/// A press that moves less than this is a click, not a selection.
const DRAG_SLOP: f32 = 3.0;

#[derive(Clone, Copy)]
pub enum Drag {
    /// Selecting from `anchor` (a timeline frame).
    Select { anchor: u64, from_x: f32, moved: bool },
}

/// The waveform as drawn: the lowest and highest sample under each column,
/// worked out again only when the edit, the view or the width changes (not
/// as the playhead moves).
#[derive(Default)]
pub struct WaveCache {
    pub key: Option<(usize, usize, u64, u64, u32)>,
    pub columns: Arc<Vec<(f32, f32)>>,
}

impl WaveCache {
    /// Columns for `width` pixels starting at timeline frame `start`, `per_px`
    /// frames each.
    pub fn columns(
        &mut self,
        key: (usize, usize),
        overview: &Overview,
        edits: &Edits,
        start: f64,
        per_px: f64,
        width: u32,
    ) -> Arc<Vec<(f32, f32)>> {
        let full = (key.0, key.1, start.to_bits(), per_px.to_bits(), width);
        if self.key != Some(full) {
            self.columns = Arc::new(columns(overview, edits, start, per_px, width));
            self.key = Some(full);
        }
        self.columns.clone()
    }
}

/// Walks the kept stretches once, column by column.
fn columns(overview: &Overview, edits: &Edits, start: f64, per_px: f64, width: u32) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(width as usize);
    let mut seg = 0usize;
    let mut seg_start = 0f64; // timeline frame where `seg` starts
    for x in 0..width {
        let t0 = start + x as f64 * per_px;
        let t1 = t0 + per_px;
        while seg < edits.segments.len() {
            let len = (edits.segments[seg].end - edits.segments[seg].start) as f64;
            if t0 >= seg_start + len {
                seg_start += len;
                seg += 1;
            } else {
                break;
            }
        }
        let (mut lo, mut hi) = (0f32, 0f32);
        let mut any = false;
        let (mut s, mut s_start) = (seg, seg_start);
        while s < edits.segments.len() && s_start < t1 {
            let r = &edits.segments[s];
            let len = (r.end - r.start) as f64;
            let a = (t0.max(s_start) - s_start) + r.start as f64;
            let b = (t1.min(s_start + len) - s_start) + r.start as f64;
            if let Some((l, h)) = overview.range(a, b.max(a + 1.0)) {
                let gain = edits.fade_gain(((a + b) / 2.0) as u64);
                lo = if any { lo.min(l * gain) } else { l * gain };
                hi = if any { hi.max(h * gain) } else { h * gain };
                any = true;
            }
            s_start += len;
            s += 1;
        }
        out.push(if any { (lo, hi) } else { (0., 0.) });
    }
    out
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

    /// Plays from `at`, or from the playhead (from the start if it is at the end,
    /// or the selection's start if there is one).
    pub(crate) fn play_from(&mut self, at: Option<u64>, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref() else { return };
        let len = doc.len();
        if len == 0 {
            return;
        }
        let mut from = at.unwrap_or(self.playhead);
        if at.is_none() && from >= len.saturating_sub(1) {
            from = self.selection.map_or(0, |s| s.0);
        }
        self.playhead = from.min(len);
        self.player.play(doc.source.clone(), doc.edits.clone(), self.playhead);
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

    /// The edit changed while playing: carry on from the same place in it.
    pub(crate) fn replay_if_playing(&mut self, cx: &mut Context<Self>) {
        if self.player.playing() {
            let at = self.player.position().min(self.doc.as_ref().map_or(0, |d| d.len()));
            self.play_from(Some(at), cx);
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

    /// Zooms in (`steps` > 0) or out around timeline frame `around`.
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

    /// The timeline frame under window x.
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
        if !self.ready() || self.silence.is_some() {
            return;
        }
        let at = self.frame_at(event.position.x);
        if event.modifiers.shift {
            let anchor = match self.selection {
                Some((a, b)) => {
                    if at.abs_diff(a) > at.abs_diff(b) {
                        a
                    } else {
                        b
                    }
                }
                None => self.position(),
            };
            self.selection = Some((anchor.min(at), anchor.max(at)));
            self.drag = Some(Drag::Select { anchor, from_x: f32::from(event.position.x), moved: true });
        } else {
            self.drag = Some(Drag::Select { anchor: at, from_x: f32::from(event.position.x), moved: false });
        }
        cx.notify();
    }

    pub(crate) fn pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.level_drag {
            let b = self.level_bounds.get();
            let w = f32::from(b.size.width).max(1.0);
            let position = f32::from(event.position.x - b.origin.x) / w;
            self.set_level_position(position, cx);
            return;
        }
        let Some(Drag::Select { anchor, from_x, moved }) = self.drag else { return };
        if !event.dragging() {
            return;
        }
        let x = f32::from(event.position.x);
        if !moved && (x - from_x).abs() < DRAG_SLOP {
            return;
        }
        let at = self.frame_at(event.position.x);
        self.selection = Some((anchor.min(at), anchor.max(at))).filter(|(a, b)| b > a);
        self.drag = Some(Drag::Select { anchor, from_x, moved: true });
        cx.notify();
    }

    pub(crate) fn mouse_up(&mut self, cx: &mut Context<Self>) {
        if self.level_drag {
            self.level_drag = false;
            cx.notify();
            return;
        }
        let Some(Drag::Select { anchor, moved, .. }) = self.drag.take() else { return };
        if !moved {
            // A click: drop the selection and play from there (or move the
            // playhead there when paused).
            self.selection = None;
            self.seek(anchor, cx);
        } else if let Some((a, _)) = self.selection {
            if !self.player.playing() {
                self.playhead = a;
            }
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

/// Frames per pixel and the timeline frame at the left edge, for an edit
/// `len` frames long shown `width` pixels wide.
pub fn view_of(len: u64, zoom: Option<f64>, scroll: f64, width: f32) -> (f64, f64) {
    let len = len as f64;
    let width = width.max(1.0) as f64;
    let fit = (len / width).max(1e-6);
    match zoom {
        Some(per_px) if per_px < fit => (per_px, scroll.clamp(0.0, (len - per_px * width).max(0.0))),
        _ => (fit, 0.0),
    }
}
