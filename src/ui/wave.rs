//! The waveform: a time ruler, the edit's waveform a column per pixel, the
//! selection, what silence removal would cut (shaded), fades, joins where
//! something was cut, markers and the playhead.
//!
//! Painted straight into a canvas with `paint_quad`, a quad per column: no
//! elements per sample, and the columns are worked out only when the edit,
//! zoom or width changes ([`WaveCache`]), not as the playhead moves.

use std::ops::Range;

use gpui::{prelude::*, *};

use crate::audio::edit::Edits;
use crate::audio::{self};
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
        let x_of = move |t: u64| ((t as f64 - start) / per_px) as f32;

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

        let markers: Vec<(f32, String, u64)> = doc
            .markers
            .iter()
            .filter_map(|m| Some((x_of(doc.edits.to_timeline(m.frame)?), m.label.clone(), m.frame)))
            .filter(|(x, _, _)| *x >= 0.0 && *x <= width)
            .collect();

        // What the canvas needs.
        let overview = doc.overview.clone();
        let edits = doc.edits.clone();
        let cache = self.wave_cache.clone();
        let key = (self.load_gen, doc.edit_gen);
        let selection = self.selection;
        let playhead = self.position();
        let silence: Vec<Range<u64>> = self
            .silence
            .as_ref()
            .map(|s| {
                s.ranges
                    .iter()
                    .filter_map(|r| {
                        let a = edits.to_timeline(r.start)?;
                        let b = edits.to_timeline(r.end.saturating_sub(1)).map_or(a, |b| b + 1);
                        Some(a..b)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let marker_xs: Vec<f32> = markers.iter().map(|m| m.0).collect();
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
                    .cursor(if self.silence.is_some() { CursorStyle::Arrow } else { CursorStyle::IBeam })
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
                                    &edits,
                                    start,
                                    per_px,
                                    f32::from(bounds.size.width).max(0.0) as u32,
                                );
                                paint_wave(
                                    window,
                                    bounds,
                                    Paint {
                                        columns: &columns,
                                        edits: &edits,
                                        start,
                                        per_px,
                                        selection,
                                        silence: &silence,
                                        markers: &marker_xs,
                                        playhead,
                                    },
                                );
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .children(markers.into_iter().enumerate().map(|(i, (x, text, frame))| {
                        div()
                            .id(("marker", i))
                            .absolute()
                            .top(px(4.))
                            .left(px(x + 3.))
                            .px(px(4.))
                            .rounded(px(2.))
                            .bg(theme::scrim())
                            .font_family(MONO_FONT)
                            .text_size(px(10.5))
                            .text_color(theme::text_muted())
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme::text()))
                            .tooltip(super::widgets::tip("Click to play from here, right-click to remove", None))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.doc.as_ref().and_then(|d| d.edits.to_timeline(frame)) {
                                    this.seek(t, cx);
                                }
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.remove_marker(frame, cx);
                                }),
                            )
                            .child(text)
                    }))
                    .child(
                        div()
                            .absolute()
                            .bottom(px(8.))
                            .right(px(12.))
                            .font_family(MONO_FONT)
                            .text_size(px(11.))
                            .text_color(theme::text_faint())
                            .when_some(selection, |d, (a, b)| {
                                d.child(format!(
                                    "{} – {}  ·  {}",
                                    audio::format_time(a, rate),
                                    audio::format_time(b, rate),
                                    audio::format_time(b - a, rate)
                                ))
                            }),
                    ),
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
    edits: &'a Edits,
    start: f64,
    per_px: f64,
    selection: Option<(u64, u64)>,
    silence: &'a [Range<u64>],
    markers: &'a [f32],
    playhead: u64,
}

fn paint_wave(window: &mut Window, bounds: Bounds<Pixels>, p: Paint) {
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let mid = y0 + h / 2.0;
    let half = h / 2.0 * 0.9;
    let x_of = |t: u64| x0 + ((t as f64 - p.start) / p.per_px) as f32;
    let clip = |a: f32, b: f32| (a.max(x0), b.min(x0 + w));

    // The selection behind the waveform.
    let sel = p.selection.map(|(a, b)| clip(x_of(a), x_of(b)));
    if let Some((a, b)) = sel {
        window.paint_quad(fill(bound(a, y0, b - a, h), theme::accent_subtle()));
    }
    window.paint_quad(fill(bound(x0, mid, w, 1.0), theme::border()));

    // The waveform, a column per pixel.
    let muted = theme::text_muted();
    let accent = theme::accent();
    for (i, &(lo, hi)) in p.columns.iter().enumerate() {
        let x = x0 + i as f32;
        let top = mid - hi.clamp(-1.0, 1.0) * half;
        let bottom = mid - lo.clamp(-1.0, 1.0) * half;
        let selected = sel.is_some_and(|(a, b)| x >= a && x < b);
        window.paint_quad(fill(bound(x, top, 1.0, (bottom - top).max(1.0)), if selected { accent } else { muted }));
    }

    // Fades: the gain curve over the stretch faded.
    for f in &p.edits.fades {
        let Some(a) = p.edits.to_timeline(f.start) else { continue };
        let b = p.edits.to_timeline(f.end.saturating_sub(1)).map_or(a, |b| b + 1);
        let (xa, xb) = clip(x_of(a), x_of(b));
        let mut x = xa;
        while x < xb {
            let t = (p.start + (x - x0) as f64 * p.per_px) as u64;
            let gain = p.edits.fade_gain(p.edits.to_source(t));
            let y = y0 + 4.0 + (1.0 - gain) * (h - 8.0);
            window.paint_quad(fill(bound(x, y, 1.5, 1.5), theme::accent()));
            x += 1.0;
        }
    }

    // Where something was cut: a short tick at the top and bottom.
    for t in p.edits.joins() {
        let x = x_of(t);
        if x >= x0 && x <= x0 + w {
            window.paint_quad(fill(bound(x, y0, 1.0, 6.0), theme::border_strong()));
            window.paint_quad(fill(bound(x, y0 + h - 6.0, 1.0, 6.0), theme::border_strong()));
        }
    }

    // What silence removal would cut, shaded over the top.
    for r in p.silence {
        let (a, b) = clip(x_of(r.start), x_of(r.end));
        if b > a {
            window.paint_quad(fill(bound(a, y0, b - a, h), theme::removal_shade()));
            window.paint_quad(fill(bound(a, y0 + h - 2.0, b - a, 2.0), theme::accent()));
        }
    }

    for &mx in p.markers {
        window.paint_quad(fill(bound(x0 + mx, y0, 1.0, h), theme::text_faint().opacity(0.6)));
    }

    // The playhead.
    let x = x_of(p.playhead);
    if x >= x0 - 1.0 && x <= x0 + w + 1.0 {
        window.paint_quad(fill(bound(x - 0.5, y0, 1.5, h), theme::accent()));
        window.paint_quad(fill(bound(x - 4.0, y0, 9.0, 3.0), theme::accent()));
    }
}
