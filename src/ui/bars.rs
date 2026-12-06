//! The bar under the stage, in one of two forms: the play bar (record, play,
//! the time, zoom) or the recording bar (stop, pause, marker, meter); and the
//! full-screen overlay where the title and bar float over the stage.

use std::time::Duration;

use gpui::{prelude::*, *};

use super::widgets::{brand_mark, divider, icon_button, tip};
use crate::audio;
use crate::theme::{self, MONO_FONT};
use crate::viewer::Studio;
use crate::viewer::keys::{ZOOM_IN_KEYS, ZOOM_OUT_KEYS};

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
                    .child(self.render_name(cx))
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
        } else {
            self.render_play_bar(cx).into_any_element()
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
    }

    fn render_play_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.ready();
        let playing = self.playing();
        let (time, total) = match self.doc.as_ref() {
            Some(doc) => (audio::format_time(self.position(), doc.rate()), audio::format_time(doc.len(), doc.rate())),
            None => ("0:00.0".into(), "0:00.0".into()),
        };
        let zoomed = self.zoom.is_some();

        bar(self.fullscreen)
            .child(
                icon_button("record", "mic", false, true)
                    .tooltip(tip("Record", Some("R")))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_record(cx))),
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
            .child(div().flex_1())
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
    }
}
