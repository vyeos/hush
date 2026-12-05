//! Drop-down menus (clean-up, what counts as silence, the input device, a
//! recording's actions): an elevated panel of rows that opens beside the
//! control that opened it. Only one is open at a time; it closes
//! on a choice, Escape, or a click anywhere else (the viewer draws a
//! transparent layer under it to catch that click).

use gpui::{prelude::*, *};

use super::widgets::{label, mono_beside_text};
use crate::theme;

/// Places `menu` at the corner of its parent given by `at`, growing away
/// from it towards `grow` (for example `at` = top-right, `grow` = bottom-right
/// opens upwards, right-aligned). Flips to the other side if it doesn't fit.
pub fn popover(at: Corner, grow: Corner, menu: impl IntoElement) -> impl IntoElement {
    let gap = px(4.);
    let offset = match grow {
        Corner::TopLeft | Corner::TopRight => point(px(0.), gap),
        Corner::BottomLeft | Corner::BottomRight => point(px(0.), -gap),
    };
    let corner = div().absolute().map(|d| match at {
        Corner::TopLeft => d.top_0().left_0(),
        Corner::TopRight => d.top_0().right_0(),
        Corner::BottomLeft => d.bottom_0().left_0(),
        Corner::BottomRight => d.bottom_0().right_0(),
    });
    corner.child(deferred(anchored().anchor(grow).offset(offset).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(1))
}

/// The menu surface.
pub fn panel(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .min_w(px(220.))
        .py(px(4.))
        .flex()
        .flex_col()
        .bg(theme::elevated())
        .border_1()
        .border_color(theme::border_strong())
        .rounded(px(4.))
        .shadow(theme::float_shadow())
        .text_size(px(theme::UI_SIZE))
        .text_color(theme::text())
}

/// One choice: a check column (the accent tick marks the current choice),
/// the label, and its shortcut in faint mono on the right.
pub fn row(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
    key: Option<String>,
) -> Stateful<Div> {
    div()
        .id(id)
        .mx(px(4.))
        .h(px(28.))
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(2.))
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(theme::hover())).active(|s| s.bg(theme::active())))
        .when(!enabled, |d| d.opacity(0.35))
        .child(
            div()
                .flex_none()
                .size(px(16.))
                .when(checked, |d| d.child(svg().path("icons/check.svg").size(px(16.)).text_color(theme::accent()))),
        )
        .child(div().flex_1().min_w_0().truncate().text_color(if checked { theme::text() } else { theme::text_muted() }).child(text.into()))
        .when_some(key, |d, key| {
            d.child(mono_beside_text(11.).flex_none().pl(px(16.)).text_color(theme::text_faint()).child(key))
        })
}

/// A small tracked-capital heading over a group of rows.
pub fn heading(text: &str) -> impl IntoElement {
    div().px(px(10.)).pt(px(8.)).pb(px(4.)).child(label(text).text_color(theme::text_faint()))
}

pub fn separator() -> impl IntoElement {
    div().my(px(4.)).h(px(1.)).bg(theme::border())
}
