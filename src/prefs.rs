//! Hush's own settings: where recordings go and how they're named, how the
//! input records, silence removal and export choices, and the speech model.
//!
//! They live in `hush-settings.txt` in the folder the apps share
//! ([`family::dir`]), as `key = value` lines, and are written in the
//! background whenever one changes. [`Prefs`] is also the view drawn in the
//! shared Settings panel between Theme and Updates
//! ([`crate::family::panel::Settings::set_app_section`]).

use std::path::PathBuf;

use gpui::{prelude::*, *};

use crate::audio::export::Format;
use crate::audio::library::{self, Naming};
use crate::audio::silence::SilenceParams;
use crate::audio::transcribe::Model;
use crate::audio::wav::SampleKind;
use crate::family::{self, panel};
use crate::theme::{self, MONO_FONT};

/// Choices for stopping a take on its own, in minutes (0 is never).
pub const STOP_AFTER: [u32; 5] = [0, 15, 30, 60, 120];

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    /// Where takes are written and listed.
    pub folder: Option<PathBuf>,
    pub naming: Naming,
    /// The chosen input's id; `None` follows the system default.
    pub device: Option<String>,
    pub rate: Option<u32>,
    pub channels: u16,
    pub kind: SampleKind,
    /// The software level for inputs without a level control, in dB.
    pub soft_gain_db: f32,
    pub stop_after_min: u32,
    pub silence: SilenceParams,
    pub export: Format,
    pub export_rate: Option<u32>,
    pub export_channels: Option<u16>,
    pub model: Model,
    pub library_open: bool,
    pub transcript_open: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            folder: library::default_folder(),
            naming: Naming::DateTime,
            device: None,
            rate: None,
            channels: 1,
            kind: SampleKind::I24,
            soft_gain_db: 0.0,
            stop_after_min: 0,
            silence: SilenceParams::default(),
            export: Format::Mp3,
            export_rate: None,
            export_channels: None,
            model: Model::BaseEn,
            library_open: true,
            transcript_open: false,
        }
    }
}

/// `hush-settings.txt` in the folder the apps share.
fn file() -> Option<PathBuf> {
    Some(family::dir()?.join(format!("{}-settings.txt", crate::APP.slug)))
}

fn kind_slug(kind: SampleKind) -> &'static str {
    match kind {
        SampleKind::I16 => "16",
        SampleKind::I24 => "24",
        SampleKind::I32 => "32",
        SampleKind::F32 => "32f",
    }
}

fn format_slug(format: Format) -> &'static str {
    match format {
        Format::Wav16 => "wav16",
        Format::Wav24 => "wav24",
        Format::Flac => "flac",
        Format::Mp3 => "mp3",
        Format::Opus => "opus",
    }
}

impl Prefs {
    pub fn load() -> Self {
        let mut p = Self::default();
        let Some(text) = file().and_then(|f| std::fs::read_to_string(f).ok()) else { return p };
        for (key, value) in family::pairs(&text) {
            let num = || value.parse::<f32>().ok();
            match key {
                "folder" if !value.is_empty() => p.folder = Some(PathBuf::from(value)),
                "naming" => p.naming = Naming::from_slug(value).unwrap_or(p.naming),
                "device" => p.device = (!value.is_empty()).then(|| value.to_string()),
                "rate" => p.rate = value.parse().ok().filter(|r| *r >= 8000),
                "channels" => p.channels = if value == "2" { 2 } else { 1 },
                "bits" => {
                    p.kind = match value {
                        "16" => SampleKind::I16,
                        "32" => SampleKind::I32,
                        "32f" => SampleKind::F32,
                        _ => SampleKind::I24,
                    }
                }
                "soft_gain_db" => p.soft_gain_db = num().unwrap_or(0.0).clamp(-24.0, 24.0),
                "stop_after" => {
                    p.stop_after_min = value.parse().ok().filter(|m| STOP_AFTER.contains(m)).unwrap_or(0)
                }
                "silence_threshold" => p.silence.threshold_db = num().unwrap_or(-45.0).clamp(-70.0, -20.0),
                "silence_min_ms" => p.silence.min_ms = value.parse().unwrap_or(1000u32).clamp(200, 10_000),
                "silence_keep_ms" => p.silence.keep_ms = value.parse().unwrap_or(250u32).clamp(0, 1000),
                "export" => {
                    p.export = Format::ALL.into_iter().find(|f| format_slug(*f) == value).unwrap_or(p.export)
                }
                "export_rate" => p.export_rate = value.parse().ok(),
                "export_channels" => p.export_channels = value.parse().ok().filter(|c| *c == 1 || *c == 2),
                "model" => p.model = Model::from_slug(value).unwrap_or(p.model),
                "library" => p.library_open = value != "off",
                "transcript" => p.transcript_open = value == "on",
                _ => {}
            }
        }
        p
    }

    fn text(&self) -> String {
        let opt = |v: Option<String>| v.unwrap_or_default();
        let on = |b: bool| if b { "on" } else { "off" };
        format!(
            "# Hush's settings. Edited by Hush; safe to delete.\n\
             folder = {}\nnaming = {}\ndevice = {}\nrate = {}\nchannels = {}\nbits = {}\n\
             soft_gain_db = {}\nstop_after = {}\n\
             silence_threshold = {}\nsilence_min_ms = {}\nsilence_keep_ms = {}\n\
             export = {}\nexport_rate = {}\nexport_channels = {}\nmodel = {}\nlibrary = {}\ntranscript = {}\n",
            opt(self.folder.as_ref().map(|f| f.to_string_lossy().into_owned())),
            self.naming.slug(),
            opt(self.device.clone()),
            opt(self.rate.map(|r| r.to_string())),
            self.channels,
            kind_slug(self.kind),
            self.soft_gain_db,
            self.stop_after_min,
            self.silence.threshold_db,
            self.silence.min_ms,
            self.silence.keep_ms,
            format_slug(self.export),
            opt(self.export_rate.map(|r| r.to_string())),
            opt(self.export_channels.map(|c| c.to_string())),
            self.model.slug(),
            on(self.library_open),
            on(self.transcript_open),
        )
    }

    /// Changes the settings and writes them out in the background.
    pub fn change(&mut self, edit: impl FnOnce(&mut Self), cx: &mut Context<Self>) {
        let before = self.clone();
        edit(self);
        if *self == before {
            return;
        }
        let text = self.text();
        cx.background_executor()
            .spawn(async move {
                if let Some(path) = file() {
                    let _ = family::write_file(&path, &text);
                }
            })
            .detach();
        cx.notify();
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use this folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = pick.await else { return };
            let Some(folder) = paths.into_iter().next() else { return };
            this.update(cx, |p, cx| p.change(|p| p.folder = Some(folder), cx)).ok();
        })
        .detach();
    }
}

impl Render for Prefs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let naming = self.naming;
        let model = self.model;
        let folder = self
            .folder
            .as_ref()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| "No folder chosen".into());
        let segments = |d: Div| d.flex().gap(px(2.)).p(px(2.)).rounded(px(3.)).border_1().border_color(theme::border());

        panel::section("Recordings")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(panel::label("Folder"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.5))
                                    .text_color(theme::text_muted())
                                    .child(folder),
                            )
                            .child(
                                div()
                                    .id("pick-folder")
                                    .flex_none()
                                    .h(px(28.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(theme::border_strong())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme::hover()))
                                    .active(|s| s.bg(theme::active()))
                                    .child("Change…")
                                    .on_click(cx.listener(|this, _, _, cx| this.pick_folder(cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(panel::label("New takes are named"))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.5))
                                    .text_color(theme::text_faint())
                                    .child(naming.example()),
                            ),
                    )
                    .child(segments(div()).children(Naming::ALL.iter().map(|&n| {
                        let text = match n {
                            Naming::DateTime => "Date",
                            Naming::Words => "Month day",
                            Naming::Numbered => "Numbered",
                        };
                        panel::segment(SharedString::from(format!("naming-{}", n.slug())), text.into(), n == naming)
                            .on_click(cx.listener(move |this, _, _, cx| this.change(|p| p.naming = n, cx)))
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(panel::label("Speech model"))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme::text_faint())
                                    .child(if model.installed() { "Downloaded" } else { "Downloads when first used" }),
                            ),
                    )
                    .child(segments(div()).children(Model::ALL.iter().map(|&m| {
                        panel::segment(SharedString::from(format!("model-{}", m.slug())), m.name().into(), m == model)
                            .on_click(cx.listener(move |this, _, _, cx| this.change(|p| p.model = m, cx)))
                    }))),
            )
    }
}
