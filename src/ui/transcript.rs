//! The transcript panel, docked at the right: search, then what was said,
//! a paragraph per segment with its time. Click a word to play from it; the
//! word playing is marked in the accent, matches for the search are tinted,
//! and words in stretches that were cut are faded and struck through.
//!
//! Only the segments on screen are drawn ([`list`]), so an hour's
//! transcript costs no more per frame than a minute's.

use std::sync::Arc;

use gpui::{prelude::*, *};

use super::widgets::{ghost_button, label, primary_button};
use crate::audio::edit::Edits;
use crate::audio::transcribe::Transcript;
use crate::audio::{self};
use crate::theme::{self, MONO_FONT};
use crate::viewer::Studio;

const WIDTH: f32 = 320.0;

impl Studio {
    pub(crate) fn render_transcript(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let doc = self.doc.as_ref().filter(|_| self.ready());
        let transcript = doc.and_then(|d| d.transcript.clone());
        let model = self.prefs.read(cx).model;

        let body: AnyElement = match (doc, transcript) {
            (None, _) => note("Open a recording to see what was said.").into_any_element(),
            (Some(doc), Some(t)) => {
                let rate = doc.rate();
                let shown = (self.load_gen, t.segments.len());
                if self.transcript_shown != Some(shown) {
                    self.transcript_list.reset(t.segments.len());
                    self.transcript_shown = Some(shown);
                    self.transcript_follow = None;
                }
                let at = doc.edits.to_source(self.position());
                // Keep the segment playing in view.
                if self.playing() {
                    let current = t.segments.partition_point(|s| s.end <= at);
                    if current < t.segments.len() && self.transcript_follow != Some(current) {
                        self.transcript_follow = Some(current);
                        self.transcript_list.scroll_to_reveal_item(current);
                    }
                }
                let edits = doc.edits.clone();
                let query = self.transcript_query.trim().to_string();
                let this = cx.entity().downgrade();
                if t.segments.is_empty() {
                    note("No speech was found in this recording.").into_any_element()
                } else {
                    list(self.transcript_list.clone(), move |i, _, _| {
                        segment(&t, i, &edits, at, &query, rate, this.clone())
                    })
                    .flex_1()
                    .min_h_0()
                    .into_any_element()
                }
            }
            (Some(_), None) => match &self.transcribing {
                Some(job) => {
                    let p = job.progress.load(std::sync::atomic::Ordering::Relaxed) as f32 / 10.0;
                    div()
                        .p(px(14.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(label(&job.what).text_color(theme::accent()))
                        .child(
                            div()
                                .h(px(4.))
                                .rounded(px(2.))
                                .bg(theme::track())
                                .child(div().h_full().rounded(px(2.)).w(relative(p / 100.0)).bg(theme::accent())),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().font_family(MONO_FONT).text_size(px(12.)).text_color(theme::text_muted()).child(format!("{p:.0}%")))
                                .child(
                                    ghost_button("cancel-transcribe", "Cancel", None)
                                        .on_click(cx.listener(|this, _, _, cx| this.cancel_transcription(cx))),
                                ),
                        )
                        .into_any_element()
                }
                None => div()
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_color(theme::text_muted())
                            .line_height(px(20.))
                            .child("Transcribe the recording to read along, search what was said, and jump to any word."),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(18.))
                            .text_color(theme::text_faint())
                            .child(if model.installed() {
                                format!("Runs on this computer with the {} model. Nothing is sent anywhere.", model.name().to_lowercase())
                            } else {
                                format!(
                                    "Runs on this computer. The first time, Hush downloads its speech model ({}, {}). Nothing else is sent anywhere.",
                                    model.name().to_lowercase(),
                                    audio::format_bytes(model.bytes())
                                )
                            }),
                    )
                    .child(
                        div().flex().child(
                            primary_button("transcribe", "transcript", "Transcribe", None)
                                .on_click(cx.listener(|this, _, _, cx| this.transcribe_now(cx))),
                        ),
                    )
                    .into_any_element(),
            },
        };

        div()
            .w(px(WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(theme::chrome())
            .border_l_1()
            .border_color(theme::border())
            .child(
                div()
                    .flex_none()
                    .px(px(12.))
                    .pt(px(12.))
                    .pb(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(theme::border())
                    .child(label("Transcript").text_color(theme::text_faint()))
                    .child(
                        div()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(svg().flex_none().path("icons/search.svg").size(px(15.)).text_color(theme::text_faint()))
                            .child(div().flex_1().h_full().child(self.transcript_search.clone())),
                    ),
            )
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
    }
}

fn note(text: &'static str) -> Div {
    div().p(px(14.)).text_color(theme::text_faint()).line_height(px(20.)).child(text)
}

/// One segment: its time, then its words.
fn segment(
    t: &Arc<Transcript>,
    i: usize,
    edits: &Edits,
    at: u64,
    query: &str,
    rate: u32,
    studio: WeakEntity<Studio>,
) -> AnyElement {
    let Some(seg) = t.segments.get(i) else { return div().into_any_element() };
    let start = seg.start;
    let time_target = studio.clone();
    div()
        .px(px(12.))
        .py(px(8.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .id(("seg-time", i))
                .font_family(MONO_FONT)
                .text_size(px(10.5))
                .text_color(theme::text_faint())
                .cursor_pointer()
                .hover(|s| s.text_color(theme::accent()))
                .on_click(move |_, _, cx| {
                    time_target.update(cx, |s, cx| s.jump_to_source(start, cx)).ok();
                })
                .child(audio::format_duration(start, rate)),
        )
        .child(div().flex().flex_wrap().line_height(px(21.)).children(seg.words.iter().enumerate().map(|(j, w)| {
            let cut = edits.to_timeline(w.start).is_none();
            let now = at >= w.start && at < w.end;
            let hit = !query.is_empty() && w.text.to_lowercase().contains(query);
            let target = studio.clone();
            let ws = w.start;
            div()
                .id(("word", i * 10_000 + j))
                .px(px(1.5))
                .mr(px(2.))
                .rounded(px(2.))
                .cursor_pointer()
                .text_color(if now {
                    theme::on_accent()
                } else if cut {
                    theme::text_faint()
                } else {
                    theme::text()
                })
                .when(now, |d| d.bg(theme::accent()))
                .when(hit && !now, |d| d.bg(theme::accent_subtle()).text_color(theme::accent()))
                .when(cut, |d| d.line_through())
                .when(!now, |d| d.hover(|s| s.bg(theme::hover())))
                .on_click(move |_, _, cx| {
                    target.update(cx, |s, cx| s.jump_to_source(ws, cx)).ok();
                })
                .child(w.text.trim().to_string())
        })))
        .into_any_element()
}
