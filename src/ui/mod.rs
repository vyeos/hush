//! Everything that draws. Each file renders one region of the window:
//!
//! ```text
//! ┌───────────────────────────── titlebar ─────────────────────────────┐
//! │ library │  stage: waveform, ruler, markers, selection, playhead;   │ transcript │
//! │ (list,  │         the take as it records; empty / loading / error  │ (words,    │
//! │ search) │         states; message; help, settings and input panels │  search)   │
//! │         ├───────── bars: edit bar, recording bar or silence bar ───┤            │
//! └────────────────────────────────────────────────────────────────────┘
//! full screen: the title and bar float over the stage (bars)
//! ```
//!
//! [`widgets`] holds the small shared pieces (buttons, labels, keys,
//! tooltips), [`meter`] the level meter. Colors and fonts are in
//! [`crate::theme`]; the rules behind them in docs/DESIGN.md.

mod bars;
mod dialog;
mod export;
mod help;
pub mod input;
mod input_panel;
mod library;
pub mod menu;
mod meter;
mod stage;
mod titlebar;
mod transcript;
mod wave;
pub mod widgets;

use gpui::{prelude::*, *};

use crate::audio::edit::FadeKind;
use crate::theme::{self, UI_FONT};
use crate::viewer::keys::*;
use crate::viewer::{LeaveAnswer, Status, Studio};

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_frame(window, cx);

        let fullscreen = self.fullscreen;
        let leaving = self.leaving.as_ref().map(|l| l.name.clone());
        let dialog = leaving.is_some() || self.export_dialog.is_some();
        let hide_cursor = fullscreen && !self.chrome_visible && !dialog;
        let this = cx.entity().downgrade();
        let prefs = self.prefs(cx);
        let library = prefs.library_open && !fullscreen;
        let transcript = prefs.transcript_open && !fullscreen && self.recording.is_none();

        div()
            .id("studio")
            // While a dialog is up only its own keys work (GPUI matches bindings
            // before key listeners see the key).
            .key_context(if dialog { "Dialog" } else { "Studio" })
            .when(leaving.is_some(), |d| {
                d.on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    let answer = match stroke.key.as_str() {
                        "enter" => LeaveAnswer::Save,
                        "escape" => LeaveAnswer::Cancel,
                        "s" if stroke.modifiers.secondary() && stroke.modifiers.shift => LeaveAnswer::SaveAs,
                        "s" if stroke.modifiers.secondary() => LeaveAnswer::Save,
                        _ => return,
                    };
                    cx.stop_propagation();
                    this.answer_leave(answer, window, cx);
                }))
            })
            .when(self.export_dialog.is_some() && leaving.is_none(), |d| {
                d.on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| match event.keystroke.key.as_str() {
                    "enter" => {
                        cx.stop_propagation();
                        this.confirm_export(window, cx);
                    }
                    "escape" => {
                        cx.stop_propagation();
                        this.export_dialog = None;
                        cx.notify();
                    }
                    _ => {}
                }))
            })
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::stage())
            .font_family(UI_FONT)
            .text_size(px(theme::UI_SIZE))
            .text_color(theme::text())
            .when(hide_cursor, |d| d.cursor(CursorStyle::None))
            .on_action(cx.listener(|this, _: &Record, window, cx| this.toggle_record(window, cx)))
            .on_action(cx.listener(|this, _: &PlayPause, _, cx| this.play_pause(cx)))
            .on_action(cx.listener(|this, _: &AddMarker, _, cx| this.add_marker(cx)))
            .on_action(cx.listener(|this, _: &CutSelection, _, cx| this.cut_selection(cx)))
            .on_action(cx.listener(|this, _: &KeepSelection, _, cx| this.keep_selection(cx)))
            .on_action(cx.listener(|this, _: &FadeIn, _, cx| this.fade(FadeKind::In, cx)))
            .on_action(cx.listener(|this, _: &FadeOut, _, cx| this.fade(FadeKind::Out, cx)))
            .on_action(cx.listener(|this, _: &SilenceMode, _, cx| this.toggle_silence(cx)))
            .on_action(cx.listener(|this, _: &ApplySilence, _, cx| this.apply_silence(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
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
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.redo(cx)))
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save(window, cx)))
            .on_action(cx.listener(|this, _: &SaveCopy, window, cx| this.save_copy(window, cx)))
            .on_action(cx.listener(|this, _: &Export, _, cx| this.open_export(cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| this.prompt_open(window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(1, None, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(-1, None, cx)))
            .on_action(cx.listener(|this, _: &ZoomFit, _, cx| this.zoom_fit(cx)))
            .on_action(cx.listener(|this, _: &ToggleLibrary, _, cx| this.toggle_library(cx)))
            .on_action(cx.listener(|this, _: &ToggleTranscript, _, cx| this.toggle_transcript(cx)))
            .on_action(cx.listener(|this, _: &ToggleInput, _, cx| this.toggle_input_panel(cx)))
            .on_action(cx.listener(|this, _: &FindInTranscript, window, cx| this.find_in_transcript(window, cx)))
            .on_action(cx.listener(|_, _: &ToggleFullscreen, window, _| window.toggle_fullscreen()))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleHelp, _, cx| this.toggle_help(cx)))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| this.toggle_settings(cx)))
            // Handled here rather than app-wide so a take is finished and unsaved
            // edits are asked about first.
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                if this.should_close(window, cx) {
                    cx.quit();
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths.paths().first() {
                    this.open_checked(path.clone(), window, cx);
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
                    )
                    .when(transcript, |d| d.child(self.render_transcript(cx))),
            )
            .when_some(self.export_dialog, |d, choice| d.child(self.render_export_dialog(choice, cx)))
            .when_some(leaving, |d, name| d.child(self.render_leave_dialog(name, cx)))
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

    /// "4:12.6 · 48 kHz · Mono · 24-bit · 36.2 MB · Edited"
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
        if doc.edited() {
            parts.push("Edited".into());
        }
        Some(parts.join("  ·  "))
    }
}
