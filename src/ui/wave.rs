//! The waveform: a time ruler, the recording a column per pixel, and the
//! playhead.
//!
//! Painted straight into a canvas with `paint_quad`, a quad per column: no
//! elements per sample, and the columns are worked out only when the
//! recording, zoom or width changes ([`WaveCache`]), not as the playhead moves.

use gpui::{prelude::*, *};

use crate::theme::{self, MONO_FONT};
use crate::viewer::Studio;
use crate::viewer::playback::view_of;

/// The ruler's height.
const RULER_H: f32 = 22.0;
/// Seconds between ruler labels, the first that leaves room for one.
const STEPS: [f64; 16] = [0.1, 0.25, 0.5, 1., 2., 5., 10., 15., 30., 60., 120., 300., 600., 900., 1800., 3600.];
const LABEL_GAP_PX: f64 = 84.0;

impl Studio {
    pub(crate) fn render_wave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(doc) = self.doc.as_ref() else { return div().into_any_element() };
        let bounds_cell = self.wave_bounds.clone();
        let width = f32::from(bounds_cell.get().size.width);
        if width < 1.0 {
            // Laid out for the first time: draw again once the width is known.
            window.request_animation_frame();
        }
        let len = doc.len();
        let rate = doc.rate();
        let (zoom, scroll) = (self.zoom, self.scroll);
        let (per_px, start) = view_of(len, zoom, scroll, width);

        // Ruler labels.
        let seconds_per_px = per_px / rate as f64;
        let step = STEPS.iter().copied().find(|s| s / seconds_per_px >= LABEL_GAP_PX).unwrap_or(7200.0);
        let first = (start / rate as f64 / step).ceil() as i64;
        let last = ((start + per_px * width as f64) / rate as f64 / step).floor() as i64;
        let labels: Vec<(f32, String)> = (first..=last.max(first))
            .take(200)
            .map(|i| {
                let secs = i as f64 * step;
                (((secs * rate as f64 - start) / per_px) as f32, ruler_text(secs, step))
            })
            .filter(|(x, _)| *x >= 0.0 && *x < width - 30.0)
            .collect();

        // What the canvas needs.
        let overview = doc.overview.clone();
        let source = doc.source.clone();
        let cache = self.wave_cache.clone();
        let key = self.load_gen;
        let playhead = self.position();
        let tick_step = step * rate as f64;

        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .child(
                // The ruler.
                div()
                    .flex_none()
                    .h(px(RULER_H))
                    .relative()
                    .border_b_1()
                    .border_color(theme::border())
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let (per_px, start) = view_of(len, zoom, scroll, f32::from(bounds.size.width));
                                let (x0, y1) =
                                    (f32::from(bounds.origin.x), f32::from(bounds.origin.y + bounds.size.height));
                                let w = f32::from(bounds.size.width);
                                if tick_step <= 0.0 {
                                    return;
                                }
                                let minor = tick_step / 5.0;
                                let mut t = (start / minor).ceil() * minor;
                                while t < start + per_px * w as f64 {
                                    let x = x0 + ((t - start) / per_px) as f32;
                                    let major = ((t / tick_step).round() * tick_step - t).abs() < minor * 0.01;
                                    let h = if major { 8.0 } else { 4.0 };
                                    let color = if major { theme::text_faint() } else { theme::border_strong() };
                                    window.paint_quad(fill(bound(x, y1 - h, 1.0, h), color));
                                    t += minor;
                                }
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .children(labels.into_iter().map(|(x, text)| {
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(px(x + 4.))
                            .font_family(MONO_FONT)
                            .text_size(px(10.5))
                            .text_color(theme::text_faint())
                            .child(text)
                    })),
            )
            .child(
                div()
                    .id("wave")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .cursor(CursorStyle::PointingHand)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.wave_down(event, window, cx);
                        }),
                    )
                    .on_scroll_wheel(
                        cx.listener(|this, event: &ScrollWheelEvent, window, cx| this.wave_wheel(event, window, cx)),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| bounds_cell.set(bounds),
                            move |bounds, _, window, _| {
                                let (per_px, start) = view_of(len, zoom, scroll, f32::from(bounds.size.width));
                                let columns = cache.borrow_mut().columns(
                                    key,
                                    &overview,
                                    &source,
                                    start,
                                    per_px,
                                    f32::from(bounds.size.width).max(0.0) as u32,
                                );
                                paint_wave(
                                    window,
                                    bounds,
                                    Paint {
                                        columns: &columns,
                                        start,
                                        per_px,
                                        playhead,
                                    },
                                );
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
            )
            .into_any_element()
    }
}

fn bound(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w.max(0.)), px(h.max(0.))))
}

/// "1:30", "0:05", "0:02.5"
fn ruler_text(secs: f64, step: f64) -> String {
    let whole = secs.floor() as u64;
    let (h, m, s) = (whole / 3600, whole / 60 % 60, whole % 60);
    let base = if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") };
    if step < 1.0 { format!("{base}.{}", ((secs.fract() * 10.0).round() as u64).min(9)) } else { base }
}

struct Paint<'a> {
    columns: &'a [(f32, f32)],
    start: f64,
    per_px: f64,
    playhead: u64,
}

fn paint_wave(window: &mut Window, bounds: Bounds<Pixels>, p: Paint) {
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let mid = y0 + h / 2.0;
    let half = h / 2.0 * 0.9;
    let x_of = |t: u64| x0 + ((t as f64 - p.start) / p.per_px) as f32;
    window.paint_quad(fill(bound(x0, mid, w, 1.0), theme::border()));

    // The waveform, a column per pixel.
    let muted = theme::text_muted();
    for (i, &(lo, hi)) in p.columns.iter().enumerate() {
        let x = x0 + i as f32;
        let top = mid - hi.clamp(-1.0, 1.0) * half;
        let bottom = mid - lo.clamp(-1.0, 1.0) * half;
        window.paint_quad(fill(bound(x, top, 1.0, (bottom - top).max(1.0)), muted));
    }

    // The playhead.
    let x = x_of(p.playhead);
    if x >= x0 - 1.0 && x <= x0 + w + 1.0 {
        window.paint_quad(fill(bound(x - 0.5, y0, 1.5, h), theme::accent()));
        window.paint_quad(fill(bound(x - 4.0, y0, 9.0, 3.0), theme::accent()));
    }
}
