//! The Input panel (Ctrl I), docked at the right of the stage: which input,
//! its level and meter (the input test), auto-level, monitoring, the format
//! takes are recorded in, and a stop timer.

use gpui::{prelude::*, *};

use super::menu;
use super::widgets::{chip, chips, field, ghost_button, icon_button};
use crate::audio::devices::RATES;
use crate::audio::wav::SampleKind;
use crate::audio::{self};
use crate::prefs::STOP_AFTER;
use crate::theme::{self};
use crate::viewer::{InputState, Menu, Studio};

impl Studio {
    pub(crate) fn render_input_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = self.prefs(cx);
        let device_name = self.input_name(cx);
        let status: Option<(String, bool)> = match &self.input {
            InputState::Opening => Some(("Opening the input…".into(), false)),
            InputState::Failed(err) => Some((err.clone(), true)),
            _ => None,
        };
        let rates: Vec<u32> = self
            .devices
            .iter()
            .find(|d| match &prefs.device {
                Some(id) => &d.id == id,
                None => d.is_default,
            })
            .map(|d| d.rates.clone())
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| RATES.to_vec());
        let auto_left = self.auto_level_left();
        let monitoring = self.monitoring();
        let hardware = self.hardware_level();
        let recording = self.recording.is_some();

        div()
            .id("input-scrim")
            .absolute()
            .inset_0()
            .bg(theme::scrim())
            .occlude()
            .on_click(cx.listener(|this, _, _, cx| this.close_input_panel(cx)))
            .child(
                div()
                    .id("input-panel")
                    .absolute()
                    .top(px(16.))
                    .bottom(px(16.))
                    .right(px(16.))
                    .w(px(380.))
                    .flex()
                    .flex_col()
                    .bg(theme::elevated())
                    .border_1()
                    .border_color(theme::border_strong())
                    .rounded(px(4.))
                    .overflow_y_scroll()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_between()
                            .px(px(16.))
                            .h(px(44.))
                            .border_b_1()
                            .border_color(theme::border())
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Input"))
                            .child(
                                icon_button("input-close", "close", false, true)
                                    .on_click(cx.listener(|this, _, _, cx| this.close_input_panel(cx))),
                            ),
                    )
                    .child(
                        section()
                            .child(
                                field("Microphone").child(
                                    div()
                                        .relative()
                                        .child(
                                            div()
                                                .id("device-button")
                                                .h(px(32.))
                                                .px(px(10.))
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .rounded(px(3.))
                                                .border_1()
                                                .border_color(theme::border_strong())
                                                .cursor_pointer()
                                                .hover(|s| s.bg(theme::hover()))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.list_devices(cx);
                                                    this.toggle_menu(Menu::Device, cx);
                                                }))
                                                .child(svg().path("icons/mic.svg").size(px(16.)).text_color(theme::text_muted()))
                                                .child(div().flex_1().min_w_0().truncate().child(device_name))
                                                .child(svg().path("icons/down.svg").size(px(16.)).text_color(theme::text_faint())),
                                        )
                                        .when(self.menu == Some(Menu::Device), |d| {
                                            d.child(menu::popover(Corner::BottomLeft, Corner::TopLeft, self.render_device_menu(cx)))
                                        }),
                                ),
                            )
                            .when_some(status, |d, (text, error)| {
                                d.child(
                                    div()
                                        .text_size(px(12.5))
                                        .line_height(px(18.))
                                        .text_color(if error { theme::accent() } else { theme::text_faint() })
                                        .child(text),
                                )
                            }),
                    )
                    .child(
                        section()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(super::widgets::label("Level").text_color(theme::text_faint()))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(theme::text_faint())
                                            .child(if hardware { "The device's own level" } else { "Hush's gain" }),
                                    ),
                            )
                            .child(self.render_level_slider(cx))
                            .child(self.render_meter(true, cx))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        ghost_button(
                                            "auto-level",
                                            if auto_left.is_some() { "Stop" } else { "Auto-set level" },
                                            None,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| this.start_auto_level(cx))),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(12.5))
                                            .line_height(px(17.))
                                            .text_color(if auto_left.is_some() { theme::accent() } else { theme::text_faint() })
                                            .child(match auto_left {
                                                Some(s) => format!("Listening… speak normally ({s} s)"),
                                                None => "Speak for 5 seconds; peaks land near -12 dBFS.".into(),
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        section().child(
                            div()
                                .id("monitor-row")
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_monitor(cx)))
                                .child(
                                    svg()
                                        .path("icons/headphones.svg")
                                        .size(px(16.))
                                        .text_color(if monitoring { theme::accent() } else { theme::text_muted() }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .child("Monitor")
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(theme::text_faint())
                                                .child("Hear the input as it records. Use headphones."),
                                        ),
                                )
                                .child(toggle(monitoring)),
                        ),
                    )
                    .child(
                        section()
                            .when(recording, |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(theme::text_faint())
                                        .child("The format can change between takes."),
                                )
                            })
                            .child(
                                field("Sample rate").child(
                                    chips()
                                        .child(
                                            chip("rate-default", "Device", prefs.rate.is_none())
                                                .on_click(cx.listener(|this, _, _, cx| this.pick_format(|p| p.rate = None, cx))),
                                        )
                                        .children(rates.iter().map(|&r| {
                                            chip(("rate", r as usize), audio::format_rate(r), prefs.rate == Some(r))
                                                .on_click(cx.listener(move |this, _, _, cx| this.pick_format(|p| p.rate = Some(r), cx)))
                                        })),
                                ),
                            )
                            .child(
                                field("Channels").child(chips().children([(1u16, "Mono"), (2, "Stereo")].map(|(c, name)| {
                                    chip(("channels", c as usize), name, prefs.channels == c)
                                        .on_click(cx.listener(move |this, _, _, cx| this.pick_format(|p| p.channels = c, cx)))
                                }))),
                            )
                            .child(
                                field("Bit depth").child(chips().children(
                                    [(SampleKind::I16, "16-bit"), (SampleKind::I24, "24-bit"), (SampleKind::F32, "32-bit float")]
                                        .map(|(k, name)| {
                                            chip(SharedString::from(format!("bits-{name}")), name, prefs.kind == k)
                                                .on_click(cx.listener(move |this, _, _, cx| this.pick_format(|p| p.kind = k, cx)))
                                        }),
                                )),
                            )
                            .child(
                                field("Stop a take after").child(chips().children(STOP_AFTER.iter().map(|&m| {
                                    let text = match m {
                                        0 => "Never".to_string(),
                                        m if m >= 60 => format!("{} h", m / 60),
                                        m => format!("{m} min"),
                                    };
                                    chip(("stop-after", m as usize), text, prefs.stop_after_min == m)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.prefs.update(cx, |p, cx| p.change(|p| p.stop_after_min = m, cx))
                                        }))
                                }))),
                            ),
                    ),
            )
    }

    fn render_device_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = self.prefs.read(cx).device.clone();
        let default_name = self.devices.iter().find(|d| d.is_default).map(|d| d.name.clone());
        menu::panel("device-menu")
            .max_w(px(340.))
            .child(
                menu::row(
                    "device-default",
                    match default_name {
                        Some(name) => format!("System default ({name})"),
                        None => "System default".into(),
                    },
                    chosen.is_none(),
                    true,
                    None,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.pick_device(None, cx);
                })),
            )
            .child(menu::separator())
            .children(self.devices.iter().enumerate().map(|(i, d)| {
                let id = d.id.clone();
                menu::row(("device", i), d.name.clone(), chosen.as_deref() == Some(d.id.as_str()), true, None).on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pick_device(Some(id.clone()), cx);
                    }),
                )
            }))
            .when(self.devices.is_empty(), |d| {
                d.child(div().px(px(10.)).py(px(6.)).text_color(theme::text_faint()).child("No inputs found"))
            })
    }
}

fn section() -> Div {
    div()
        .flex_none()
        .px(px(16.))
        .py(px(14.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .border_b_1()
        .border_color(theme::border())
}

/// An on / off switch.
pub(crate) fn toggle(on: bool) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(30.))
        .h(px(16.))
        .rounded(px(8.))
        .p(px(2.))
        .flex()
        .when(on, |d| d.justify_end())
        .bg(if on { theme::accent() } else { theme::track() })
        .child(div().size(px(12.)).rounded_full().bg(if on { theme::on_accent() } else { theme::text_muted() }))
}
