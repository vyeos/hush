//! The level meter and the level slider.
//!
//! The meter reads in dBFS from -60 to 0: a bar per recorded channel in the
//! accent, the peak held for a moment as a tick, and the clip light (the one
//! red) that stays on until clicked. The slider moves the device's own level
//! where the system has one, otherwise Hush's software gain.

use gpui::{prelude::*, *};

use crate::theme::{self, MONO_FONT};
use crate::viewer::Studio;
use crate::viewer::record::FLOOR_DB;

/// Where the meter turns from "good" to "loud": peaks for speech belong below it.
const LOUD_DB: f32 = -12.0;
/// The scale under the meter.
const SCALE: [f32; 7] = [-60.0, -48.0, -36.0, -24.0, -12.0, -6.0, 0.0];
/// The dB readouts beside the meter and the slider: room for "+28.0 dB".
const READOUT_W: f32 = 76.0;

fn fraction(db: f32) -> f32 {
    ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

impl Studio {
    /// The meter, `wide` with its scale and readout (the Input panel), or
    /// compact for the recording bar.
    pub(crate) fn render_meter(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let meter = self.meter;
        let live = self.open_input().is_some();
        let channels = if live { meter.channels } else { 1 };
        let bar_h = if wide { 8.0 } else { 5.0 };
        let loudest = meter.hold[0].max(if channels > 1 { meter.hold[1] } else { FLOOR_DB });

        let bars = div().flex_1().min_w_0().flex().flex_col().gap(px(3.)).children((0..channels).map(|c| {
            let level = if live { fraction(meter.level[c]) } else { 0.0 };
            let rms = if live { fraction(meter.rms[c]) } else { 0.0 };
            let hold = if live { fraction(meter.hold[c]) } else { 0.0 };
            div()
                .relative()
                .h(px(bar_h))
                .rounded(px(1.))
                .bg(theme::track())
                .overflow_hidden()
                // The loud zone, marked faintly on the track.
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(relative(fraction(LOUD_DB)))
                        .right_0()
                        .bg(theme::hover()),
                )
                // Peaks, lighter, over the steadier RMS.
                .child(div().absolute().top_0().bottom_0().left_0().w(relative(level)).bg(theme::accent().opacity(0.45)))
                .child(div().absolute().top_0().bottom_0().left_0().w(relative(rms)).bg(theme::accent()))
                .when(hold > 0.0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(relative(hold))
                            .ml(px(-1.))
                            .w(px(2.))
                            .bg(if meter.hold[c] > -1.0 { theme::danger() } else { theme::text() }),
                    )
                })
        }));

        let clip = div()
            .id("clip-light")
            .flex_none()
            .size(px(if wide { 10. } else { 8. }))
            .rounded_full()
            .bg(if meter.clipped { theme::danger() } else { theme::track() })
            .when(meter.clipped, |d| {
                d.cursor_pointer()
                    .tooltip(super::widgets::tip("Clipped: lower the level. Click to clear.", None))
                    .on_click(cx.listener(|this, _, _, cx| this.clear_clip(cx)))
            });

        if !wide {
            return div()
                .w(px(160.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(bars)
                .child(clip)
                .into_any_element();
        }

        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(bars)
                    .child(clip)
                    .child(
                        div()
                            .w(px(READOUT_W))
                            .flex_none()
                            .whitespace_nowrap()
                            .font_family(MONO_FONT)
                            .text_size(px(12.))
                            .text_color(if meter.clipped { theme::danger() } else { theme::text() })
                            .child(if live && loudest > FLOOR_DB {
                                format!("{loudest:.1} dB")
                            } else {
                                "– dB".into()
                            }),
                    ),
            )
            .child(
                div().mr(px(READOUT_W + 30.)).relative().h(px(12.)).children(SCALE.iter().map(|&db| {
                    div()
                        .absolute()
                        .left(relative(fraction(db)))
                        .ml(px(if db == 0.0 { -8. } else { -2. }))
                        .font_family(MONO_FONT)
                        .text_size(px(9.5))
                        .text_color(theme::text_faint())
                        .child(format!("{}", db as i32))
                })),
            )
            .into_any_element()
    }

    /// The level slider: drag or click on the track; the arrows nudge a dB.
    pub(crate) fn render_level_slider(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let position = self.level_position(cx);
        let cell = self.level_bounds.clone();
        let dragging = self.level_drag;
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("level-track")
                    .flex_1()
                    .h(px(20.))
                    .relative()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.level_drag = true;
                            let b = this.level_bounds.get();
                            let w = f32::from(b.size.width).max(1.0);
                            this.set_level_position(f32::from(event.position.x - b.origin.x) / w, cx);
                        }),
                    )
                    .child(canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {}).absolute().size_full())
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(8.))
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(theme::track())
                            .child(div().h_full().w(relative(position)).rounded(px(2.)).bg(theme::accent())),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(relative(position))
                            .ml(px(-7.))
                            .size(px(14.))
                            .rounded_full()
                            .bg(theme::text())
                            .border_2()
                            .border_color(if dragging { theme::accent() } else { theme::stage() }),
                    ),
            )
            .child(
                div()
                    .w(px(READOUT_W))
                    .flex_none()
                    .whitespace_nowrap()
                    .font_family(MONO_FONT)
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child(self.level_text(cx)),
            )
    }
}
