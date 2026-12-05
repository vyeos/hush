//! Editing: the selection, cut and keep, fades, markers, silence removal,
//! clean-up effects, undo and redo; saving and exporting; and asking before
//! unsaved edits are left behind.
//!
//! Edits never touch the file until it is saved: the recording stays
//! mapped and [`Edits`] lists what plays (kept stretches, fades, effects),
//! a few hundred bytes however long the recording. Saving renders the edit
//! to a new file beside the old one and swaps it in.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};

use gpui::*;

use super::{Doc, ExportChoice, Job, SilencePreview, Snapshot, Studio, file_name, file_stem};
use crate::audio::edit::{Edits, FadeKind, Loudness};
use crate::audio::export::{self, ExportOptions, Format};
use crate::audio::silence::{self, SilenceParams};
use crate::audio::transcribe::{self, Segment, Transcript, Word};
use crate::audio::wav::{Marker, SampleKind};
use crate::audio::{decode, dsp, format_duration, format_time};

/// Undo keeps this many steps (each is the edit list, a few hundred bytes).
const UNDO_KEEP: usize = 200;

/// What to do once a save goes through (see [`Studio::leave_then`]).
type AfterSave = Box<dyn FnOnce(&mut Studio, &mut Window, &mut Context<Studio>)>;

/// The "save your edits?" dialog is up.
pub struct Leaving {
    pub name: SharedString,
    then: AfterSave,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LeaveAnswer {
    Save,
    SaveAs,
    Discard,
    Cancel,
}

/// Where a render goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// Over the open recording, which is then opened again.
    SaveOver,
    /// A new WAV beside it.
    Copy,
    Export,
}

impl Studio {
    fn doc_mut(&mut self) -> Option<&mut Doc> {
        self.doc.as_mut().filter(|_| self.recording.is_none())
    }

    /// Records the state before an edit, for undo.
    fn checkpoint(&mut self, what: &'static str) {
        let Some(doc) = self.doc.as_mut() else { return };
        doc.undo.push(Snapshot { edits: doc.edits.clone(), markers: doc.markers.clone(), what });
        if doc.undo.len() > UNDO_KEEP {
            doc.undo.remove(0);
        }
        doc.redo.clear();
    }

    /// After any change to the edit: redraw, keep playing from the same
    /// place, and measure loudness again if it is being evened out.
    fn edited(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_mut() else { return };
        doc.edit_gen += 1;
        let len = doc.len();
        self.playhead = self.playhead.min(len);
        self.selection = self.selection.map(|(a, b)| (a.min(len), b.min(len))).filter(|(a, b)| b > a);
        if doc.edits.effects.loudness.is_some() {
            self.measure_loudness(cx);
        }
        self.replay_if_playing(cx);
        cx.notify();
    }

    pub(crate) fn select_all(&mut self, cx: &mut Context<Self>) {
        let Some(len) = self.doc.as_ref().map(|d| d.len()) else { return };
        self.selection = (len > 0).then_some((0, len));
        cx.notify();
    }

    fn need_selection(&mut self, cx: &mut Context<Self>) -> Option<(u64, u64)> {
        if !self.ready() || self.silence.is_some() {
            return None;
        }
        let selection = self.selection.filter(|(a, b)| b > a);
        if selection.is_none() {
            self.show_osd("Drag across the waveform to select first", cx);
        }
        selection
    }

    /// Del: cuts the selection.
    pub(crate) fn cut_selection(&mut self, cx: &mut Context<Self>) {
        let Some((a, b)) = self.need_selection(cx) else { return };
        let rate = self.doc.as_ref().map_or(1, |d| d.rate());
        if self.doc.as_ref().is_some_and(|d| b - a >= d.len()) {
            self.show_osd("That would cut everything", cx);
            return;
        }
        self.checkpoint("Cut");
        if let Some(doc) = self.doc_mut() {
            doc.edits.cut(a, b);
        }
        self.selection = None;
        self.playhead = a;
        self.show_osd(format!("Cut {}", format_time(b - a, rate)), cx);
        self.edited(cx);
    }

    /// K: keeps only the selection.
    pub(crate) fn keep_selection(&mut self, cx: &mut Context<Self>) {
        let Some((a, b)) = self.need_selection(cx) else { return };
        let rate = self.doc.as_ref().map_or(1, |d| d.rate());
        self.checkpoint("Trim");
        if let Some(doc) = self.doc_mut() {
            doc.edits.keep(a, b);
        }
        self.selection = None;
        self.playhead = 0;
        self.zoom = None;
        self.show_osd(format!("Trimmed to {}", format_time(b - a, rate)), cx);
        self.edited(cx);
    }

    /// I / O: fades the selection in or out; with none, from the start to
    /// the playhead (in) or from the playhead to the end (out).
    pub(crate) fn fade(&mut self, kind: FadeKind, cx: &mut Context<Self>) {
        if !self.ready() || self.silence.is_some() {
            return;
        }
        let Some(len) = self.doc.as_ref().map(|d| d.len()) else { return };
        let at = self.position();
        let (a, b) = match (self.selection, kind) {
            (Some(s), _) => s,
            (None, FadeKind::In) => (0, at),
            (None, FadeKind::Out) => (at, len),
        };
        if b <= a {
            self.show_osd("Select where to fade, or move the playhead", cx);
            return;
        }
        self.checkpoint(if kind == FadeKind::In { "Fade in" } else { "Fade out" });
        if let Some(doc) = self.doc_mut() {
            doc.edits.add_fade(a, b, kind);
        }
        self.show_osd(if kind == FadeKind::In { "Faded in" } else { "Faded out" }, cx);
        self.edited(cx);
    }

    /// M: a marker at the playhead (or in the take, while recording).
    pub(crate) fn add_marker(&mut self, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.mark_take(cx);
            return;
        }
        if !self.ready() {
            return;
        }
        let at = self.position();
        self.checkpoint("Marker");
        let Some(doc) = self.doc_mut() else { return };
        let frame = doc.edits.to_source(at);
        let n = doc.markers.iter().filter(|m| m.label.starts_with("Marker")).count() + 1;
        let label = format!("Marker {n}");
        let index = doc.markers.partition_point(|m| m.frame <= frame);
        doc.markers.insert(index, Marker { frame, label: label.clone() });
        self.show_osd(label, cx);
        self.edited(cx);
    }

    pub(crate) fn remove_marker(&mut self, frame: u64, cx: &mut Context<Self>) {
        self.checkpoint("Remove marker");
        if let Some(doc) = self.doc_mut() {
            doc.markers.retain(|m| m.frame != frame);
        }
        self.edited(cx);
    }

    // Silence removal

    /// S: shows what silence removal would cut, shaded on the waveform, with
    /// its settings in the bar; Enter applies, Esc leaves it.
    pub(crate) fn toggle_silence(&mut self, cx: &mut Context<Self>) {
        if self.silence.is_some() {
            self.silence = None;
            cx.notify();
            return;
        }
        if !self.ready() {
            return;
        }
        self.stop_playback(cx);
        self.selection = None;
        let params = self.prefs.read(cx).silence;
        self.preview_silence(params, cx);
    }

    fn preview_silence(&mut self, params: SilenceParams, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref() else { return };
        let o = &doc.overview;
        let ranges = silence::detect(&o.env, o.env_frames, o.frames, &doc.edits.segments, params, o.rate);
        let removed = silence::total(&ranges);
        self.silence = Some(SilencePreview { params, ranges, removed });
        cx.notify();
    }

    pub(crate) fn set_silence(&mut self, edit: impl FnOnce(&mut SilenceParams), cx: &mut Context<Self>) {
        let Some(mut params) = self.silence.as_ref().map(|s| s.params) else { return };
        edit(&mut params);
        self.prefs.update(cx, |p, cx| p.change(|p| p.silence = params, cx));
        self.preview_silence(params, cx);
    }

    pub(crate) fn apply_silence(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.silence.take() else { return };
        if preview.ranges.is_empty() {
            self.show_osd("No silences that long", cx);
            cx.notify();
            return;
        }
        let rate = self.doc.as_ref().map_or(1, |d| d.rate());
        self.checkpoint("Remove silences");
        if let Some(doc) = self.doc_mut() {
            doc.edits.remove_source(&preview.ranges);
        }
        self.show_osd(
            format!("Removed {} of silence in {} places", format_duration(preview.removed, rate), preview.ranges.len()),
            cx,
        );
        self.edited(cx);
    }

    // Effects

    pub(crate) fn toggle_high_pass(&mut self, cx: &mut Context<Self>) {
        self.checkpoint("High-pass");
        let Some(doc) = self.doc_mut() else { return };
        doc.edits.effects.high_pass = !doc.edits.effects.high_pass;
        self.edited(cx);
    }

    pub(crate) fn toggle_denoise(&mut self, cx: &mut Context<Self>) {
        self.checkpoint("Noise reduction");
        let Some(doc) = self.doc_mut() else { return };
        doc.edits.effects.denoise = !doc.edits.effects.denoise;
        self.edited(cx);
    }

    pub(crate) fn set_loudness(&mut self, loudness: Option<Loudness>, cx: &mut Context<Self>) {
        self.menu = None;
        if self.doc.as_ref().is_some_and(|d| d.edits.effects.loudness == loudness) {
            cx.notify();
            return;
        }
        self.checkpoint("Loudness");
        let Some(doc) = self.doc_mut() else { return };
        doc.edits.effects.loudness = loudness;
        if loudness.is_none() {
            doc.edits.effects.gain_db = 0.0;
        }
        self.edited(cx);
    }

    /// Measures the edit's loudness in the background and sets the gain that
    /// brings it to the target. The latest measurement wins.
    fn measure_loudness(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref() else { return };
        let Some(loudness) = doc.edits.effects.loudness else { return };
        self.measure_gen += 1;
        let generation = self.measure_gen;
        let (source, edits) = (doc.source.clone(), doc.edits.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let work = cx.background_executor().spawn({
            let cancel = cancel.clone();
            async move { dsp::measure(&source, &edits, &cancel) }
        });
        self._measure = Some(cx.spawn(async move |this, cx| {
            let measured = work.await;
            this.update(cx, |studio, cx| {
                if studio.measure_gen != generation {
                    return;
                }
                studio._measure = None;
                let Some(doc) = studio.doc.as_mut() else { return };
                match measured {
                    Some((lufs, peak)) if doc.edits.effects.loudness == Some(loudness) => {
                        doc.edits.effects.gain_db = dsp::loudness_gain(loudness.target(), lufs, peak);
                        doc.edit_gen += 1;
                        let gain = doc.edits.effects.gain_db;
                        studio.replay_if_playing(cx);
                        studio.show_osd(format!("{} loudness: {gain:+.1} dB", loudness.name()), cx);
                    }
                    Some(_) => {}
                    None => studio.show_osd("Too short or quiet to measure", cx),
                }
                cx.notify();
            })
            .ok();
            drop(cancel);
        }));
    }

    pub(crate) fn measuring(&self) -> bool {
        self._measure.is_some()
    }

    // Undo

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        if self.silence.is_some() {
            self.silence = None;
            cx.notify();
            return;
        }
        let Some(doc) = self.doc_mut() else { return };
        let Some(step) = doc.undo.pop() else {
            self.show_osd("Nothing to undo", cx);
            return;
        };
        let now = Snapshot { edits: doc.edits.clone(), markers: doc.markers.clone(), what: step.what };
        doc.redo.push(now);
        doc.edits = step.edits;
        doc.markers = step.markers;
        self.show_osd(format!("Undid {}", step.what.to_lowercase()), cx);
        self.edited(cx);
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.doc_mut() else { return };
        let Some(step) = doc.redo.pop() else {
            self.show_osd("Nothing to redo", cx);
            return;
        };
        let now = Snapshot { edits: doc.edits.clone(), markers: doc.markers.clone(), what: step.what };
        doc.undo.push(now);
        doc.edits = step.edits;
        doc.markers = step.markers;
        self.show_osd(format!("Redid {}", step.what.to_lowercase()), cx);
        self.edited(cx);
    }

    // Leaving unsaved edits

    pub(crate) fn unsaved(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.edited())
    }

    /// Runs `then` once the open recording's edits are saved or let go,
    /// asking first in Hush's own dialog if there are any.
    pub(crate) fn leave_then(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if !self.unsaved() {
            return then(self, window, cx);
        }
        if self.leaving.is_some() {
            return;
        }
        let name = self.doc.as_ref().map(|d| file_stem(&d.path)).unwrap_or_default();
        self.leaving = Some(Leaving { name: name.into(), then: Box::new(then) });
        self.drag = None;
        self.menu = None;
        window.focus(&self.focus_handle);
        cx.notify();
    }

    pub(crate) fn answer_leave(&mut self, answer: LeaveAnswer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Leaving { then, .. }) = self.leaving.take() else { return };
        cx.notify();
        match answer {
            LeaveAnswer::Save => self.save_then(window, cx, Some(then)),
            LeaveAnswer::SaveAs => self.save_copy_then(window, cx, Some(then)),
            LeaveAnswer::Discard => then(self, window, cx),
            LeaveAnswer::Cancel => {}
        }
    }

    /// The close button (or Alt F4): a take in progress is finished first,
    /// and unsaved edits are asked about.
    pub(crate) fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.recording.is_some() {
            self.stop_take(cx);
            self.show_osd("Finishing the take. Close again to quit.", cx);
            return false;
        }
        if !self.unsaved() {
            return true;
        }
        self.leave_then(window, cx, |_, window, _| window.remove_window());
        false
    }

    // Saving and exporting

    pub(crate) fn busy_writing(&self) -> bool {
        self.saving || self.export.is_some()
    }

    /// Ctrl S: writes the edits over the recording (a WAV); anything else is
    /// saved as a new WAV beside it.
    pub(crate) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.unsaved() {
            if self.ready() {
                self.show_osd("No edits to save", cx);
            }
            return;
        }
        self.save_then(window, cx, None);
    }

    fn save_then(&mut self, window: &mut Window, cx: &mut Context<Self>, after: Option<AfterSave>) {
        let Some(doc) = self.doc.as_ref() else { return };
        if !decode::is_wav(&doc.path) {
            return self.save_copy_then(window, cx, after);
        }
        let options = self.wav_options();
        let dest = doc.path.clone();
        self.write_out(dest, options, Purpose::SaveOver, after, window, cx);
    }

    /// Ctrl Shift S: the edit as a new WAV; the open recording stays as it is.
    pub(crate) fn save_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_copy_then(window, cx, None);
    }

    fn save_copy_then(&mut self, window: &mut Window, cx: &mut Context<Self>, after: Option<AfterSave>) {
        let Some(doc) = self.doc.as_ref() else { return };
        if self.busy_writing() {
            return;
        }
        let dir = doc.path.parent().map(PathBuf::from).unwrap_or_default();
        let suggested = format!("{} edited.wav", file_stem(&doc.path));
        let options = self.wav_options();
        let target = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = target.await else { return };
            let path = if path.extension().is_none() { path.with_extension("wav") } else { path };
            this.update_in(cx, |studio, window, cx| studio.write_out(path, options, Purpose::Copy, after, window, cx))
                .ok();
        })
        .detach();
    }

    /// The recording's own format, for saving: 16-bit stays 16-bit, the rest is 24-bit.
    fn wav_options(&self) -> ExportOptions {
        let source = self.doc.as_ref().map(|d| d.source.clone());
        let sixteen = source.as_ref().is_some_and(|s| s.info.kind == SampleKind::I16);
        ExportOptions {
            format: if sixteen { Format::Wav16 } else { Format::Wav24 },
            rate: None,
            channels: source.map(|s| s.channels().min(2) as u16),
        }
    }

    /// Ctrl E: the export dialog, with the last choices.
    pub(crate) fn open_export(&mut self, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        let p = self.prefs.read(cx);
        self.export_dialog = Some(ExportChoice { format: p.export, rate: p.export_rate, channels: p.export_channels });
        self.menu = None;
        cx.notify();
    }

    pub(crate) fn set_export_choice(&mut self, edit: impl FnOnce(&mut ExportChoice), cx: &mut Context<Self>) {
        if let Some(choice) = self.export_dialog.as_mut() {
            edit(choice);
            if choice.format == Format::Opus {
                choice.rate = None;
            }
            cx.notify();
        }
    }

    pub(crate) fn confirm_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.export_dialog.take() else { return };
        let Some(doc) = self.doc.as_ref() else { return };
        self.prefs.update(cx, |p, cx| {
            p.change(
                |p| {
                    p.export = choice.format;
                    p.export_rate = choice.rate;
                    p.export_channels = choice.channels;
                },
                cx,
            )
        });
        let dir = doc.path.parent().map(PathBuf::from).unwrap_or_default();
        let ext = choice.format.extension();
        let suggested = format!("{}.{ext}", file_stem(&doc.path));
        let options = ExportOptions { format: choice.format, rate: choice.rate, channels: choice.channels };
        let target = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = target.await else { return };
            let path = if path.extension().is_none() { path.with_extension(ext) } else { path };
            this.update_in(cx, |studio, window, cx| studio.write_out(path, options, Purpose::Export, None, window, cx))
                .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn cancel_export(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.export.take() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            self.saving = false;
            self.show_osd("Export cancelled", cx);
        }
        cx.notify();
    }

    /// Renders the edit to `dest` in the background, with a progress bar.
    fn write_out(
        &mut self,
        dest: PathBuf,
        options: ExportOptions,
        purpose: Purpose,
        after: Option<AfterSave>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy_writing() {
            return;
        }
        let Some(doc) = self.doc.as_ref() else { return };
        if purpose != Purpose::SaveOver && dest == doc.path {
            self.show_osd("Use Save to write over the recording", cx);
            return;
        }
        let source = doc.source.clone();
        let edits = doc.edits.clone();
        let markers = doc.timeline_markers();
        let transcript = doc.transcript.clone();
        self.stop_playback(cx);
        let generation = self.load_gen;
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let work = cx.background_executor().spawn({
            let (dest, progress, cancel) = (dest.clone(), progress.clone(), cancel.clone());
            async move {
                export::export(&source, &edits, &markers, &dest, options, &progress, &cancel)?;
                if purpose != Purpose::SaveOver {
                    export::commit(&dest)?;
                }
                // The transcript follows a WAV save or copy, re-timed to the edit.
                if purpose != Purpose::Export {
                    if let Some(t) = transcript {
                        let _ = transcribe::save(&dest, source.rate(), &retime(&t, &edits));
                    }
                }
                anyhow::Ok(())
            }
        });
        let name = file_name(&dest);
        self.saving = purpose == Purpose::SaveOver;
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |studio, window, cx| {
                studio.export = None;
                match (result, purpose) {
                    (Ok(()), Purpose::SaveOver) if studio.load_gen == generation => {
                        studio.swap_in_save(dest, after, window, cx);
                    }
                    (Ok(()), Purpose::SaveOver) => {
                        studio.saving = false;
                        let _ = std::fs::remove_file(export::part_path(&dest));
                    }
                    (Ok(()), Purpose::Copy) => {
                        studio.show_osd(format!("Saved a copy: {name}"), cx);
                        studio.refresh_library(cx);
                        if let Some(after) = after {
                            after(studio, window, cx);
                        }
                    }
                    (Ok(()), Purpose::Export) => {
                        studio.show_osd(format!("Exported {name}"), cx);
                        studio.refresh_library(cx);
                    }
                    (Err(err), _) => {
                        studio.saving = false;
                        if !err.to_string().contains("Cancelled") {
                            studio.show_osd(format!("Couldn't write {name}: {err:#}"), cx);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        });
        let what = match purpose {
            Purpose::SaveOver => "Saving",
            Purpose::Copy => "Saving a copy",
            Purpose::Export => "Exporting",
        };
        self.export = Some(Job { what: what.into(), progress, cancel, _task: task });
        self.ensure_tick(cx);
        cx.notify();
    }

    /// The edit is written beside the recording: let go of the recording
    /// (a mapped file can't be replaced on Windows), move the new one over
    /// it, and open it.
    fn swap_in_save(&mut self, dest: PathBuf, after: Option<AfterSave>, window: &mut Window, cx: &mut Context<Self>) {
        self.player.pause();
        let doc = self.doc.take();
        let view = (self.zoom, self.scroll, self.playhead);
        drop(doc);
        let work = cx.background_executor().spawn({
            let dest = dest.clone();
            async move {
                // The player lets go of its copy a moment after pausing.
                let mut result = export::commit(&dest);
                for _ in 0..20 {
                    if result.is_ok() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    result = export::commit(&dest);
                }
                result
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |studio, window, cx| {
                studio.saving = false;
                match result {
                    Ok(()) => studio.show_osd(format!("Saved {}", file_name(&dest)), cx),
                    Err(err) => {
                        studio.show_osd(format!("Couldn't replace the recording: {err:#}. The edit is in a .part file beside it."), cx)
                    }
                }
                studio.open(dest, cx);
                studio.zoom = view.0;
                studio.scroll = view.1;
                studio.refresh_library(cx);
                if let Some(after) = after {
                    after(studio, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// A transcript re-timed to an edit: words that were cut are dropped, the
/// rest moved to where they now play.
fn retime(t: &Transcript, edits: &Edits) -> Transcript {
    let segments = t
        .segments
        .iter()
        .filter_map(|s| {
            let words: Vec<Word> = s
                .words
                .iter()
                .filter_map(|w| {
                    let start = edits.to_timeline(w.start)?;
                    let end = edits.to_timeline(w.end.saturating_sub(1)).map_or(start + 1, |e| e + 1);
                    Some(Word { start, end: end.max(start + 1), text: w.text.clone() })
                })
                .collect();
            let (first, last) = (words.first()?.start, words.last()?.end);
            Some(Segment { start: first, end: last, words })
        })
        .collect();
    Transcript { segments }
}

