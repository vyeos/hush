//! The bar under the stage, in one of three forms: the edit bar (play,
//! tools, save, export, view), the recording bar (stop, pause, marker, meter)
//! or the silence bar (what counts as silence, Apply); and the full-screen
//! overlay where the title and bar float over the stage.

use std::time::Duration;

use gpui::{prelude::*, *};

use super::menu;
use super::titlebar::render_details;
use super::widgets::{bar_button, brand_mark, divider, ghost_button, icon_button, label, primary_button, tip};
use crate::audio::edit::Loudness;
use crate::audio::{self, dsp};
use crate::theme::{self, MONO_FONT};
use crate::viewer::keys::{EXPORT_KEYS, SAVE_KEYS, TRANSCRIPT_KEYS, UNDO_KEYS, ZOOM_IN_KEYS, ZOOM_OUT_KEYS};
use crate::viewer::{Menu, Studio};

const THRESHOLDS: [f32; 4] = [-50.0, -45.0, -40.0, -35.0];
const MIN_LENGTHS: [u32; 4] = [500, 1000, 2000, 3000];
const PADDINGS: [u32; 3] = [100, 250, 500];

fn bar(fullscreen: bool) -> Div {
    div()
        .flex_none()
        .h(px(44.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(2.))
        .overflow_hidden()
        .bg(if fullscreen { theme::scrim() } else { theme::chrome() })
        .border_t_1()
        .border_color(theme::border())
}

fn mono(size: f32) -> Div {
    div().flex_none().font_family(MONO_FONT).text_size(px(size))
}

impl Studio {
    /// Full screen: the bars float over the stage and fade out when the pointer rests.
    pub(crate) fn render_overlay(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = self.chrome_visible;
        let animation = || Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint());

        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(16.))
                    .h(px(40.))
                    .bg(theme::scrim())
                    .border_b_1()
                    .border_color(theme::border())
                    .child(brand_mark())
                    .child(self.render_name())
                    .when_some(self.details(), |d, details| d.child(render_details(details)))
                    .with_animation(("top-chrome", self.chrome_gen), animation(), move |el, t| {
                        el.opacity(if visible { t } else { 1. - t })
                    }),
            )
            .child(
                div()
                    .id("bottom-chrome")
                    .occlude()
                    .on_hover(cx.listener(|this, hovered: &bool, _, _| this.controls_hovered = *hovered))
                    .child(self.render_bottom_bar(cx))
                    .with_animation(("bottom-chrome", self.chrome_gen), animation(), move |el, t| {
                        el.opacity(if visible { t } else { 1. - t })
                    }),
            )
    }

    pub(crate) fn render_bottom_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.recording.is_some() {
            self.render_recording_bar(cx).into_any_element()
        } else if self.silence.is_some() {
            self.render_silence_bar(cx).into_any_element()
        } else {
            self.render_edit_bar(cx).into_any_element()
        }
    }

    fn render_recording_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(take) = self.recording.as_ref() else { return div() };
        let paused = take.paused;
        let time = audio::format_time(take.frames, take.rate);
        let left = self.time_left().map(super::stage::format_left);
        let monitoring = self.monitoring();

        bar(self.fullscreen)
            .child(
                icon_button("stop", "stop", true, true)
                    .tooltip(tip("Stop", Some("R")))
                    .on_click(cx.listener(|this, _, _, cx| this.stop_take(cx))),
            )
            .child(
                icon_button("pause-take", if paused { "mic" } else { "pause" }, paused, true)
                    .tooltip(tip(if paused { "Resume" } else { "Pause" }, Some("Space")))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_pause_take(cx))),
            )
            .child(
                icon_button("mark-take", "marker", false, true)
                    .tooltip(tip("Add a marker", Some("M")))
                    .on_click(cx.listener(|this, _, _, cx| this.mark_take(cx))),
            )
            .child(mono(13.).ml(px(8.)).w(px(84.)).text_color(theme::text()).child(time))
            .child(divider())
            .child(div().mx(px(8.)).child(self.render_meter(false, cx)))
            .child(
                icon_button("monitor", "headphones", monitoring, true)
                    .tooltip(tip(if monitoring { "Stop monitoring" } else { "Monitor (headphones)" }, None))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_monitor(cx))),
            )
            .child(div().flex_1())
            .when_some(left, |d, left| d.child(mono(11.5).mr(px(8.)).text_color(theme::text_faint()).child(left)))
            .child(self.fullscreen_button(cx))
    }

    fn render_silence_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(preview) = self.silence.as_ref() else { return div() };
        let p = preview.params;
        let rate = self.doc.as_ref().map_or(1, |d| d.rate());
        let summary = match preview.ranges.len() {
            0 => "Nothing that long".to_string(),
            n => format!("−{} · {n} {}", audio::format_duration(preview.removed, rate), if n == 1 { "cut" } else { "cuts" }),
        };
        let open = self.menu == Some(Menu::Silence);
        let seconds = |ms: u32| ms as f32 / 1000.0;
        // The three settings fold into one control so the bar fits beside both side panels.
        let settings = format!("Below {:.0} dB · over {} s · keep {} s", p.threshold_db, seconds(p.min_ms), seconds(p.keep_ms));

        bar(self.fullscreen)
            .px(px(12.))
            .child(label("Silence").text_color(theme::accent()).mr(px(10.)))
            .child(
                div()
                    .relative()
                    .flex_shrink()
                    .min_w_0()
                    .child(
                        div()
                            .id("silence-settings")
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(if open { theme::accent() } else { theme::border_strong() })
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::hover()))
                            .tooltip(tip("What counts as silence", None))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_menu(Menu::Silence, cx);
                            }))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.))
                                    .text_color(theme::text())
                                    .child(settings),
                            )
                            .child(svg().flex_none().path("icons/down.svg").size(px(14.)).text_color(theme::text_muted())),
                    )
                    .when(open, |d| d.child(menu::popover(Corner::TopLeft, Corner::BottomLeft, self.render_silence_menu(cx)))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(px(14.))
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .truncate()
                    .child(summary),
            )
            .child(
                div()
                    .flex_none()
                    .ml(px(8.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        ghost_button("silence-cancel", "Cancel", Some("Esc"))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_silence(cx))),
                    )
                    .child(
                        primary_button("silence-apply", "check", "Remove", Some("Enter"))
                            .on_click(cx.listener(|this, _, _, cx| this.apply_silence(cx))),
                    ),
            )
    }

    /// What counts as silence: it stays open while choices change, so the
    /// shading on the waveform answers each one.
    fn render_silence_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = self.silence.as_ref().map(|s| s.params) else { return menu::panel("silence-menu") };
        let seconds = |ms: u32| format!("{} s", ms as f32 / 1000.0);
        menu::panel("silence-menu")
            .min_w(px(240.))
            .child(menu::heading("Quieter than"))
            .children(THRESHOLDS.iter().map(|&t| {
                menu::row(("threshold", (-t) as usize), format!("{t:.0} dB"), p.threshold_db == t, true, None).on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_silence(|p| p.threshold_db = t, cx);
                    }),
                )
            }))
            .child(menu::separator())
            .child(menu::heading("For at least"))
            .children(MIN_LENGTHS.iter().map(|&ms| {
                menu::row(("min-length", ms as usize), seconds(ms), p.min_ms == ms, true, None).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_silence(|p| p.min_ms = ms, cx);
                    },
                ))
            }))
            .child(menu::separator())
            .child(menu::heading("Keep each side"))
            .children(PADDINGS.iter().map(|&ms| {
                menu::row(("padding", ms as usize), seconds(ms), p.keep_ms == ms, true, None).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_silence(|p| p.keep_ms = ms, cx);
                    },
                ))
            }))
    }

    fn render_edit_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.ready();
        let playing = self.playing();
        let selected = ready && self.selection.is_some();
        let (time, total) = match self.doc.as_ref() {
            Some(doc) => (audio::format_time(self.position(), doc.rate()), audio::format_time(doc.len(), doc.rate())),
            None => ("0:00.0".into(), "0:00.0".into()),
        };
        let edited = self.unsaved();
        let can_undo = self.doc.as_ref().is_some_and(|d| !d.undo.is_empty());
        let effects = self.doc.as_ref().is_some_and(|d| d.edits.effects.any());
        let transcript_open = self.transcript_open(cx);
        let zoomed = self.zoom.is_some();
        let writing = self.busy_writing();

        bar(self.fullscreen)
            .child(
                icon_button("record", "mic", false, true)
                    .tooltip(tip("Record", Some("R")))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_record(window, cx))),
            )
            .child(
                icon_button("play", if playing { "pause" } else { "play" }, playing, ready)
                    .tooltip(tip(if playing { "Pause" } else { "Play" }, Some("Space")))
                    .on_click(cx.listener(|this, _, _, cx| this.play_pause(cx))),
            )
            .child(
                div()
                    .flex_none()
                    .ml(px(6.))
                    .flex()
                    .items_baseline()
                    .gap(px(4.))
                    .child(mono(13.).text_color(if ready { theme::text() } else { theme::text_faint() }).child(time))
                    .child(mono(11.).text_color(theme::text_faint()).child(format!("/ {total}"))),
            )
            .child(divider().ml(px(10.)))
            .child(
                icon_button("keep", "trim", false, selected)
                    .tooltip(tip("Keep only the selection", Some("K")))
                    .on_click(cx.listener(|this, _, _, cx| this.keep_selection(cx))),
            )
            .child(
                icon_button("cut", "scissors", false, selected)
                    .tooltip(tip("Cut the selection", Some("Del")))
                    .on_click(cx.listener(|this, _, _, cx| this.cut_selection(cx))),
            )
            .child(
                icon_button("fade-in", "fade-in", false, ready)
                    .tooltip(tip("Fade in", Some("I")))
                    .on_click(cx.listener(|this, _, _, cx| this.fade(crate::audio::edit::FadeKind::In, cx))),
            )
            .child(
                icon_button("fade-out", "fade-out", false, ready)
                    .tooltip(tip("Fade out", Some("O")))
                    .on_click(cx.listener(|this, _, _, cx| this.fade(crate::audio::edit::FadeKind::Out, cx))),
            )
            .child(
                icon_button("marker", "marker", false, ready)
                    .tooltip(tip("Add a marker", Some("M")))
                    .on_click(cx.listener(|this, _, _, cx| this.add_marker(cx))),
            )
            .child(
                icon_button("silence", "silence", false, ready)
                    .tooltip(tip("Remove silences", Some("S")))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_silence(cx))),
            )
            .child(
                div()
                    .relative()
                    .child(
                        icon_button("clean", "clean", effects || self.menu == Some(Menu::Effects), ready)
                            .tooltip(tip("Clean up: rumble, noise, loudness", None))
                            .when(ready, |d| {
                                d.on_click(cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_menu(Menu::Effects, cx);
                                }))
                            }),
                    )
                    .when(self.menu == Some(Menu::Effects), |d| {
                        d.child(menu::popover(Corner::TopLeft, Corner::BottomLeft, self.render_effects_menu(cx)))
                    }),
            )
            .child(
                icon_button("undo", "undo", false, can_undo)
                    .tooltip(tip("Undo", Some(UNDO_KEYS)))
                    .on_click(cx.listener(|this, _, _, cx| this.undo(cx))),
            )
            .child(divider())
            .child(
                bar_button("save", "Save", true, edited && !writing)
                    .ml(px(4.))
                    .when(edited, |d| {
                        d.tooltip(tip("Save the edits", Some(SAVE_KEYS)))
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))
                    }),
            )
            .child(
                bar_button("export", "Export…", false, ready && !writing)
                    .ml(px(4.))
                    .when(ready, |d| {
                        d.tooltip(tip("Export as WAV, FLAC, MP3 or Opus", Some(EXPORT_KEYS)))
                            .on_click(cx.listener(|this, _, _, cx| this.open_export(cx)))
                    }),
            )
            .when_some(self.export.as_ref().map(|j| j.what.clone()), |d, what| {
                d.child(mono(11.).ml(px(8.)).text_color(theme::text_faint()).child(what)).child(
                    icon_button("cancel-export", "close", false, true)
                        .tooltip(tip("Cancel", None))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_export(cx))),
                )
            })
            .child(div().flex_1())
            .child(
                icon_button("transcript", "transcript", transcript_open, true)
                    .tooltip(tip("Transcript", Some(TRANSCRIPT_KEYS)))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_transcript(cx))),
            )
            .child(divider())
            .child(
                icon_button("zoom-out", "zoom-out", false, ready && zoomed)
                    .tooltip(tip("Zoom out", Some(ZOOM_OUT_KEYS)))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(-1, None, cx))),
            )
            .child(
                icon_button("zoom-in", "zoom-in", false, ready)
                    .tooltip(tip("Zoom in", Some(ZOOM_IN_KEYS)))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1, None, cx))),
            )
            .child(self.fullscreen_button(cx))
    }

    fn fullscreen_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        icon_button("fullscreen", if self.fullscreen { "fullscreen-exit" } else { "fullscreen" }, false, true)
            .ml(px(4.))
            .tooltip(tip(if self.fullscreen { "Exit full screen" } else { "Full screen" }, Some("F")))
            .on_click(cx.listener(|_, _, window, _| window.toggle_fullscreen()))
    }

    fn render_effects_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let effects = self.doc.as_ref().map(|d| d.edits.effects).unwrap_or_default();
        menu::panel("effects-menu")
            .min_w(px(260.))
            .child(menu::heading("Clean up"))
            .child(
                menu::row("high-pass", format!("Cut low rumble ({} Hz)", dsp::HIGH_PASS_HZ as u32), effects.high_pass, true, None)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_high_pass(cx);
                    })),
            )
            .child(
                menu::row("denoise", "Reduce background noise", effects.denoise, true, None).on_click(cx.listener(
                    |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_denoise(cx);
                    },
                )),
            )
            .child(menu::separator())
            .child(menu::heading("Even out loudness"))
            .children(
                [(None, "Off".to_string()), (Some(Loudness::Podcast), String::new()), (Some(Loudness::Streaming), String::new())]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (choice, text))| {
                        let text = match choice {
                            Some(l) => format!("{}  {:.0} LUFS", l.name(), l.target()),
                            None => text,
                        };
                        menu::row(("loudness", i), text, effects.loudness == choice, true, None).on_click(cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.set_loudness(choice, cx);
                            },
                        ))
                    }),
            )
    }
}
