//! The stage: the waveform, the take as it records, or what shows instead
//! (nothing open, loading, an error), plus the message and the panels that
//! slide over it.

use gpui::{prelude::*, *};

use super::widgets::{self, ghost_button, label, primary_button};
use crate::audio::{self, decode};
use crate::theme::{self, MONO_FONT};
use crate::viewer::keys::{INPUT_KEYS, OPEN_KEYS};
use crate::viewer::{InputState, Status, Studio};

impl Studio {
    pub(crate) fn render_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let modal = self.leaving.is_some() || self.export_dialog.is_some();
        let context = if modal {
            "Modal"
        } else if self.silence.is_some() {
            "Stage Silence"
        } else {
            "Stage"
        };
        let has_doc = self.doc.is_some();
        let fullscreen = self.fullscreen;
        let progress = self
            .export
            .as_ref()
            .or(self.transcribing.as_ref())
            .map(|job| job.progress.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0);
        let working = self.saving || self.measuring() || matches!(self.input, InputState::Opening);

        div()
            .id("stage")
            .key_context(context)
            // Focus lives on the stage, not the window root: GPUI marks mouse-downs inside a
            // focusable element as handled, which on Windows would swallow the title bar's
            // non-client press and stop the OS from dragging the window.
            .track_focus(&self.focus_handle)
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(theme::stage())
            .border_2()
            .border_color(gpui::transparent_black())
            .drag_over::<ExternalPaths>(|style, _, _, _| style.border_color(theme::accent()).bg(theme::accent_subtle()))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.menu = None;
                window.focus(&this.focus_handle);
                cx.notify();
            }))
            .map(|d| {
                if self.recording.is_some() {
                    d.child(self.render_recording(cx))
                } else if has_doc {
                    d.child(self.render_wave(window, cx))
                } else {
                    match &self.status {
                        Status::Idle | Status::Ready => d.child(self.render_empty(cx)),
                        Status::Loading => d.child(self.render_loading()),
                        Status::Error(message) => d.child(self.render_error(message.clone(), cx)),
                    }
                }
            })
            .when(has_doc && matches!(self.status, Status::Loading), |d| d.child(widgets::loading_line()))
            .when(working, |d| d.child(widgets::loading_line()))
            .when_some(progress, |d, p| d.child(widgets::progress_line(p)))
            .when_some(self.osd.clone(), |d, text| d.child(widgets::osd(text, self.osd_gen)))
            .when(fullscreen, |d| d.child(self.render_overlay(cx)))
            .when(self.input_open, |d| d.child(self.render_input_panel(cx)))
            .when(self.help, |d| d.child(self.render_help(cx)))
            .when(self.settings_open, |d| d.child(self.settings.clone()))
    }

    /// The name of the input a take would come from.
    pub(crate) fn input_name(&self, cx: &App) -> String {
        if let Some(input) = self.open_input() {
            return input.device_name.clone();
        }
        let chosen = self.prefs.read(cx).device.clone();
        self.devices
            .iter()
            .find(|d| match &chosen {
                Some(id) => &d.id == id,
                None => d.is_default,
            })
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "the default microphone".into())
    }

    fn render_empty(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let device = self.input_name(cx);
        let formats: Vec<String> = decode::EXTENSIONS.iter().filter(|e| **e != "oga").map(|e| e.to_uppercase()).collect();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .child(
                // The oversized Hush mark as quiet texture, pushed off to the right.
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(relative(0.08))
                    .flex()
                    .items_center()
                    .child(svg().path("icons/hush.svg").size(px(240.)).text_color(theme::hover())),
            )
            .child(
                div()
                    .pl(relative(0.09))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .max_w(px(480.))
                    .child(label("Ready to record").text_color(theme::accent()))
                    .child(
                        div()
                            .text_size(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child("Press R to record"),
                    )
                    .child(
                        div()
                            .text_color(theme::text_muted())
                            .line_height(px(20.))
                            .child(format!(
                                "Hush records from {device}. Test the input and set its level first, or open a \
                                 recording to edit it. Press ? to see every shortcut."
                            )),
                    )
                    .child(
                        div()
                            .mt(px(8.))
                            .flex()
                            .gap(px(8.))
                            .child(
                                primary_button("record", "mic", "Record", Some("R"))
                                    .on_click(cx.listener(|this, _, window, cx| this.toggle_record(window, cx))),
                            )
                            .child(
                                ghost_button("test-input", "Test input", Some(INPUT_KEYS))
                                    .on_click(cx.listener(|this, _, _, cx| this.toggle_input_panel(cx))),
                            )
                            .child(
                                ghost_button("open-file", "Open", Some(OPEN_KEYS))
                                    .on_click(cx.listener(|this, _, window, cx| this.prompt_open(window, cx))),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(18.))
                            .font_family(MONO_FONT)
                            .text_size(px(11.))
                            .text_color(theme::text_faint())
                            .child(formats.join("  ")),
                    ),
            )
    }

    fn render_loading(&self) -> impl IntoElement {
        div().absolute().inset_0().child(widgets::loading_line()).child(
            div()
                .absolute()
                .left(relative(0.09))
                .bottom(px(28.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(label("Opening").text_color(theme::text_faint()))
                .child(div().text_color(theme::text_muted()).child(self.title.clone())),
        )
    }

    fn render_error(&self, message: String, cx: &mut Context<Self>) -> impl IntoElement {
        div().absolute().inset_0().flex().items_center().child(
            div()
                .pl(relative(0.09))
                .flex()
                .flex_col()
                .gap(px(10.))
                .max_w(px(520.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(svg().path("icons/alert.svg").size(px(16.)).text_color(theme::accent()))
                        .child(label("Can't open this file").text_color(theme::accent())),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(22.))
                        .line_height(px(30.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(if self.title.is_empty() { SharedString::from("Open error") } else { self.title.clone() }),
                )
                .child(div().text_color(theme::text_muted()).line_height(px(20.)).child(message))
                .child(
                    div().mt(px(8.)).flex().gap(px(8.)).child(
                        primary_button("open-other", "folder", "Open another", Some(OPEN_KEYS))
                            .on_click(cx.listener(|this, _, window, cx| this.prompt_open(window, cx))),
                    ),
                ),
        )
    }

    /// The take as it records: the time, what's left, and the last minute of
    /// its waveform scrolling in from the right.
    fn render_recording(&mut self, _cx: &mut Context<Self>) -> impl IntoElement {
        let Some(take) = self.recording.as_ref() else { return div().into_any_element() };
        let paused = take.paused;
        let time = audio::format_time(take.frames, take.rate);
        let mut facts = Vec::new();
        if let Some(left) = self.time_left() {
            facts.push(format_left(left));
        }
        if let Some(at) = take.stop_at {
            facts.push(format!("Stops at {}", audio::format_duration(at, take.rate)));
        }
        if take.markers > 0 {
            facts.push(format!("{} marker{}", take.markers, if take.markers == 1 { "" } else { "s" }));
        }
        if self.monitoring() {
            facts.push("Monitoring".into());
        }
        let peaks: Vec<f32> = self.live.iter().copied().collect();
        let color = if paused { theme::text_faint() } else { theme::accent() };

        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .pt(px(48.))
                    .px(relative(0.09))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().size(px(8.)).rounded_full().bg(color))
                            .child(label(if paused { "Paused" } else { "Recording" }).text_color(color)),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(52.))
                            .line_height(px(64.))
                            .text_color(if paused { theme::text_muted() } else { theme::text() })
                            .child(time),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(12.))
                            .text_color(theme::text_faint())
                            .child(facts.join("  ·  ")),
                    ),
            )
            .child(
                div().flex_1().min_h_0().mx(px(24.)).mb(px(24.)).mt(px(16.)).child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| paint_live(window, bounds, &peaks, color),
                    )
                    .size_full(),
                ),
            )
            .into_any_element()
    }
}

/// "2 h 41 m left"
pub(crate) fn format_left(seconds: u64) -> String {
    let (h, m) = (seconds / 3600, seconds / 60 % 60);
    if h >= 100 {
        "Over 100 h left".into()
    } else if h > 0 {
        format!("{h} h {m} m left")
    } else {
        format!("{m} m left")
    }
}

/// The take's last minute: a column per 10 ms peak, newest at the right edge,
/// each 2 px with a 1 px gap.
fn paint_live(window: &mut Window, bounds: Bounds<Pixels>, peaks: &[f32], color: Hsla) {
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let mid = y0 + h / 2.0;
    window.paint_quad(fill(Bounds::new(point(px(x0), px(mid)), size(px(w), px(1.))), theme::border()));
    const STEP: f32 = 3.0;
    let columns = (w / STEP) as usize;
    let shown = &peaks[peaks.len().saturating_sub(columns)..];
    let start = x0 + w - shown.len() as f32 * STEP;
    for (i, &p) in shown.iter().enumerate() {
        // A gentle curve so quiet speech still shows.
        let v = p.clamp(0.0, 1.0).sqrt();
        let half = (v * h / 2.0).max(0.5);
        let x = start + i as f32 * STEP;
        window.paint_quad(fill(Bounds::new(point(px(x), px(mid - half)), size(px(2.), px(half * 2.0))), color));
    }
}
