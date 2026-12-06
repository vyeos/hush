//! Everything that draws. Each file renders one region of the window:
//!
//! ```text
//! ┌───────────────────────────── titlebar ─────────────────────────────┐
//! │ library │  stage: waveform, ruler, playhead; the take as            │
//! │ (list,  │         it records; empty / loading / error states;      │
//! │ search) │         message; help, settings and input panels         │
//! │         ├───────── bars: the play bar or the recording bar ────────┤
//! └────────────────────────────────────────────────────────────────────┘
//! full screen: the title and bar float over the stage (bars)
//! ```
//!
//! [`widgets`] holds the small shared pieces (buttons, labels, keys,
//! tooltips), [`meter`] the level meter. Colors and fonts are in
//! [`crate::theme`]; the rules behind them in docs/DESIGN.md.

mod bars;
mod help;
pub mod input;
mod input_panel;
mod library;
pub mod menu;
mod meter;
mod stage;
mod titlebar;
mod wave;
pub mod widgets;

use gpui::{prelude::*, *};

use crate::theme::{self, UI_FONT};
use crate::viewer::keys::*;
use crate::viewer::{Status, Studio};

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_frame(window, cx);

        let fullscreen = self.fullscreen;
        let hide_cursor = fullscreen && !self.chrome_visible;
        let this = cx.entity().downgrade();
        let prefs = self.prefs(cx);
        let library = prefs.library_open && !fullscreen;

        div()
            .id("studio")
            .key_context("Studio")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::stage())
            .font_family(UI_FONT)
            .text_size(px(theme::UI_SIZE))
            .text_color(theme::text())
            .when(hide_cursor, |d| d.cursor(CursorStyle::None))
            .on_action(cx.listener(|this, _: &Record, _, cx| this.toggle_record(cx)))
            .on_action(cx.listener(|this, _: &PlayPause, _, cx| this.play_pause(cx)))
            .on_action(cx.listener(|this, _: &SeekBack, _, cx| this.seek_by(-crate::viewer::playback::SEEK_BIG, cx)))
            .on_action(cx.listener(|this, _: &SeekForward, _, cx| this.seek_by(crate::viewer::playback::SEEK_BIG, cx)))
            .on_action(
                cx.listener(|this, _: &SeekBackSmall, _, cx| this.seek_by(-crate::viewer::playback::SEEK_SMALL, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SeekForwardSmall, _, cx| this.seek_by(crate::viewer::playback::SEEK_SMALL, cx)),
            )
            .on_action(cx.listener(|this, _: &GoStart, _, cx| this.seek(0, cx)))
            .on_action(cx.listener(|this, _: &GoEnd, _, cx| this.seek(u64::MAX, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(1, None, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(-1, None, cx)))
            .on_action(cx.listener(|this, _: &ZoomFit, _, cx| this.zoom_fit(cx)))
            .on_action(cx.listener(|this, _: &ToggleLibrary, _, cx| this.toggle_library(cx)))
            .on_action(cx.listener(|this, _: &ToggleInput, _, cx| this.toggle_input_panel(cx)))
            .on_action(cx.listener(|_, _: &ToggleMaximize, window, _| crate::platform::toggle_maximize(window)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleHelp, _, cx| this.toggle_help(cx)))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| this.toggle_settings(cx)))
            // Handled here rather than app-wide so a take is finished first.
            .on_action(cx.listener(|this, _: &Quit, _, cx| {
                if this.should_close(cx) {
                    cx.quit();
                }
            }))
            .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| this.reveal_chrome(cx)))
            // Window-wide pointer tracking: drags keep working outside the waveform.
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let on_move = this.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                on_move.update(cx, |studio, cx| studio.pointer_moved(event, cx)).ok();
                            }
                        });
                        let on_up = this.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                                on_up.update(cx, |studio, cx| studio.mouse_up(cx)).ok();
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
            .when(!fullscreen, |d| d.child(self.render_titlebar(window, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(library, |d| d.child(self.render_library(cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(self.render_stage(window, cx))
                            .when(!fullscreen, |d| d.child(self.render_bottom_bar(cx))),
                    ),
            )
            // An open menu closes on a press anywhere else: a transparent layer
            // over the window catches it (the menu itself is drawn above, deferred).
            .when(self.menu.is_some(), |d| {
                d.child(
                    div()
                        .id("menu-dismiss")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_any_mouse_down(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.menu = None;
                            cx.notify();
                        }))
                        .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                            this.menu = None;
                            cx.notify();
                        })),
                )
            })
    }
}

impl Studio {
    /// Per-frame bookkeeping before drawing: noticing full screen, and
    /// keeping the window title in step.
    fn prepare_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fullscreen = window.is_fullscreen();
        if fullscreen != self.fullscreen {
            self.fullscreen = fullscreen;
            self.chrome_visible = true;
            self.chrome_gen += 1;
            if fullscreen {
                self.reveal_chrome(cx);
            }
        }
        let title = match (&self.recording, self.title.is_empty()) {
            (Some(_), _) => SharedString::from("Recording · Hush"),
            (None, true) => SharedString::from("Hush"),
            (None, false) => SharedString::from(format!("{} · Hush", self.title)),
        };
        if title != self.window_title {
            window.set_window_title(&title);
            self.window_title = title;
        }
    }

    /// "4:12 · 48 kHz · Mono · 36.2 MB"
    pub(crate) fn details(&self) -> Option<String> {
        if let Some(take) = &self.recording {
            let input = self.open_input()?;
            return Some(format!(
                "{}  ·  {}  ·  {}",
                crate::audio::format_rate(take.rate),
                if input.channels == 1 { "Mono" } else { "Stereo" },
                input.kind.name()
            ));
        }
        let doc = self.doc.as_ref().filter(|_| matches!(self.status, Status::Ready))?;
        let mut parts = vec![
            crate::audio::format_duration(doc.len(), doc.rate()),
            crate::audio::format_rate(doc.rate()),
            if doc.source.channels() == 1 { "Mono".into() } else { "Stereo".into() },
        ];
        if doc.bytes > 0 {
            parts.push(crate::audio::format_bytes(doc.bytes));
        }
        Some(parts.join("  ·  "))
    }
}
