//! The transcript: downloading the speech model the first time, transcribing
//! on this machine (nothing leaves it), searching, and clicking a word to
//! play from it.
//!
//! The transcript belongs to the recording as recorded (source frames), so
//! edits don't invalidate it: words in stretches that were cut show faded,
//! and saving re-times it to the saved file.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use gpui::*;

use super::{Job, Studio};
use crate::audio::transcribe::{self, Model};
use crate::ui::input::{InputEvent, TextInput};

impl Studio {
    pub(crate) fn transcript_open(&self, cx: &App) -> bool {
        self.prefs.read(cx).transcript_open
    }

    pub(crate) fn toggle_transcript(&mut self, cx: &mut Context<Self>) {
        self.prefs.update(cx, |p, cx| p.change(|p| p.transcript_open = !p.transcript_open, cx));
    }

    /// Ctrl F: opens the transcript and puts the caret in its search box.
    pub(crate) fn find_in_transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.transcript_open(cx) {
            self.toggle_transcript(cx);
        }
        let input = self.transcript_search.clone();
        input.update(cx, |i, cx| i.select_all_text(cx));
        window.focus(&input.focus_handle(cx));
    }

    pub(crate) fn on_transcript_search_event(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Changed => {
                self.transcript_query = input.read(cx).text().to_lowercase();
                cx.notify();
            }
            InputEvent::Submit { back } => self.step_transcript_match(if *back { -1 } else { 1 }, cx),
            _ => {}
        }
    }

    /// Enter in the search box: plays from the next word that matches.
    fn step_transcript_match(&mut self, direction: i32, cx: &mut Context<Self>) {
        let query = self.transcript_query.trim().to_string();
        let Some(doc) = self.doc.as_ref() else { return };
        let Some(t) = doc.transcript.clone() else { return };
        if query.is_empty() {
            return;
        }
        let here = doc.edits.to_source(self.position());
        let hits: Vec<u64> = t
            .segments
            .iter()
            .flat_map(|s| s.words.iter())
            .filter(|w| w.text.to_lowercase().contains(&query))
            .filter(|w| doc.edits.to_timeline(w.start).is_some())
            .map(|w| w.start)
            .collect();
        let next = if direction > 0 {
            hits.iter().find(|&&s| s > here).or(hits.first())
        } else {
            hits.iter().rev().find(|&&s| s < here).or(hits.last())
        };
        match next {
            Some(&s) => self.jump_to_source(s, cx),
            None => self.show_osd("No matches", cx),
        }
    }

    /// Plays from source frame `s` (a word that was clicked).
    pub(crate) fn jump_to_source(&mut self, s: u64, cx: &mut Context<Self>) {
        let Some(t) = self.doc.as_ref().and_then(|d| d.edits.to_timeline(s)) else {
            self.show_osd("That part was cut", cx);
            return;
        };
        self.selection = None;
        self.seek(t, cx);
        if !self.playing() {
            self.play_from(Some(t), cx);
        }
    }

    /// Transcribes the open recording, downloading the model first if needed.
    pub(crate) fn transcribe_now(&mut self, cx: &mut Context<Self>) {
        if self.transcribing.is_some() || !self.ready() {
            return;
        }
        let model = self.prefs.read(cx).model;
        if model.installed() {
            self.run_transcription(model, cx);
        } else {
            self.download_model(model, cx);
        }
    }

    fn download_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let work = cx.background_executor().spawn({
            let (progress, cancel) = (progress.clone(), cancel.clone());
            async move { transcribe::download(model, &progress, &cancel) }
        });
        let task = cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |studio, cx| {
                studio.transcribing = None;
                match result {
                    Ok(()) => studio.run_transcription(model, cx),
                    Err(err) if err.to_string().contains("Cancelled") => {}
                    Err(err) => studio.show_osd(format!("Couldn't download the speech model: {err:#}"), cx),
                }
                cx.notify();
            })
            .ok();
        });
        let what = format!("Downloading the speech model ({})", crate::audio::format_bytes(model.bytes()));
        self.transcribing = Some(Job { what: what.into(), progress, cancel, _task: task });
        self.ensure_tick(cx);
        cx.notify();
    }

    fn run_transcription(&mut self, model: Model, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref() else { return };
        let (source, overview, path) = (doc.source.clone(), doc.overview.clone(), doc.path.clone());
        let generation = self.load_gen;
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let work = cx.background_executor().spawn({
            let (progress, cancel) = (progress.clone(), cancel.clone());
            async move {
                let t = transcribe::transcribe(&source, &overview, model, &progress, &cancel)?;
                let _ = transcribe::save(&path, source.rate(), &t);
                anyhow::Ok(t)
            }
        });
        let task = cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |studio, cx| {
                studio.transcribing = None;
                match result {
                    Ok(t) => {
                        if studio.load_gen == generation {
                            if let Some(doc) = studio.doc.as_mut() {
                                doc.transcript = Some(Arc::new(t));
                            }
                        }
                        studio.refresh_library(cx);
                    }
                    Err(err) if err.to_string().contains("Cancelled") => {}
                    Err(err) => studio.show_osd(format!("Couldn't transcribe: {err:#}"), cx),
                }
                cx.notify();
            })
            .ok();
        });
        self.transcribing = Some(Job { what: "Transcribing".into(), progress, cancel, _task: task });
        self.ensure_tick(cx);
        cx.notify();
    }

    pub(crate) fn cancel_transcription(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.transcribing.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }
}
