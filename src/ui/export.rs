//! The export dialog: format, sample rate and channels, then a name.

use gpui::{prelude::*, *};

use super::widgets::{chip, chips, field, ghost_button, label, primary_button};
use crate::audio::export::Format;
use crate::audio::{self};
use crate::theme;
use crate::viewer::{ExportChoice, Studio, file_stem};

const RATES: [u32; 3] = [16_000, 44_100, 48_000];

impl Studio {
    pub(crate) fn render_export_dialog(&self, choice: ExportChoice, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.doc.as_ref().map(|d| file_stem(&d.path)).unwrap_or_default();
        let opus = choice.format == Format::Opus;

        div()
            .id("export-scrim")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::scrim())
            .occlude()
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("export-dialog")
                    .w(px(480.))
                    .max_w(relative(0.92))
                    .flex()
                    .flex_col()
                    .bg(theme::elevated())
                    .border_1()
                    .border_color(theme::border_strong())
                    .rounded(px(4.))
                    .shadow(theme::float_shadow())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(16.))
                            .px(px(20.))
                            .pt(px(18.))
                            .pb(px(18.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(svg().path("icons/download.svg").size(px(14.)).text_color(theme::accent()))
                                            .child(label("Export").text_color(theme::accent())),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(format!("Export {name}")),
                                    ),
                            )
                            .child(
                                field("Format")
                                    .child(chips().children(Format::ALL.iter().map(|&f| {
                                        chip(SharedString::from(format!("format-{}", f.name())), f.name(), choice.format == f)
                                            .on_click(cx.listener(move |this, _, _, cx| this.set_export_choice(|c| c.format = f, cx)))
                                    })))
                                    .child(div().text_size(px(12.5)).text_color(theme::text_faint()).child(choice.format.about())),
                            )
                            .child(
                                field("Sample rate").child(if opus {
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(theme::text_faint())
                                        .child("Opus is always 48 kHz.")
                                        .into_any_element()
                                } else {
                                    chips()
                                        .child(
                                            chip("export-rate-same", "Same", choice.rate.is_none())
                                                .on_click(cx.listener(|this, _, _, cx| this.set_export_choice(|c| c.rate = None, cx))),
                                        )
                                        .children(RATES.iter().map(|&r| {
                                            chip(("export-rate", r as usize), audio::format_rate(r), choice.rate == Some(r))
                                                .on_click(cx.listener(move |this, _, _, cx| this.set_export_choice(|c| c.rate = Some(r), cx)))
                                        }))
                                        .into_any_element()
                                }),
                            )
                            .child(
                                field("Channels").child(
                                    chips().children([(None, "Same"), (Some(1u16), "Mono"), (Some(2), "Stereo")].map(|(c, text)| {
                                        chip(SharedString::from(format!("export-ch-{text}")), text, choice.channels == c)
                                            .on_click(cx.listener(move |this, _, _, cx| this.set_export_choice(|x| x.channels = c, cx)))
                                    })),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(20.))
                            .py(px(14.))
                            .border_t_1()
                            .border_color(theme::border())
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(12.5))
                                    .text_color(theme::text_faint())
                                    .child("Markers go along in WAV."),
                            )
                            .child(
                                ghost_button("export-cancel", "Cancel", Some("Esc")).on_click(cx.listener(|this, _, _, cx| {
                                    this.export_dialog = None;
                                    cx.notify();
                                })),
                            )
                            .child(
                                primary_button("export-go", "download", "Export…", Some("Enter"))
                                    .on_click(cx.listener(|this, _, window, cx| this.confirm_export(window, cx))),
                            ),
                    ),
            )
    }
}
