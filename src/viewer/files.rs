//! Opening recordings, the recordings list (search, rename, show in folder,
//! move to the trash), and recovering takes cut short.
//!
//! Opening reads the file once in the background: the WAV is mapped
//! ([`Source`]) and its overview worked out ([`analysis::analyze`]). Nothing
//! but the overview, about 5 MB an hour, is held in memory.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::*;

use super::{Doc, Renaming, Status, Studio, file_stem};
use crate::audio::source::Source;
use crate::audio::{analysis, library};
use crate::ui::input::{InputEvent, TextInput};

impl Studio {
    /// Opens `path` in the background. The current recording stays on screen
    /// until the new one is ready.
    pub fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.stop_playback(cx);
        self.load_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.load_cancel = cancel.clone();
        self.load_gen += 1;
        let generation = self.load_gen;
        self.status = Status::Loading;
        self.title = file_stem(&path).into();
        self.help = false;
        self.menu = None;
        let work = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                let source = Source::open(&path)?;
                let overview = analysis::analyze(&source, &cancel).ok_or_else(|| anyhow::anyhow!("Cancelled"))?;
                let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                anyhow::Ok((source, overview, bytes))
            }
        });
        self._load = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |studio, cx| {
                if studio.load_gen != generation {
                    return;
                }
                match result {
                    Ok((source, overview, bytes)) => {
                        studio.doc = Some(Doc { path, source, overview: Arc::new(overview), bytes });
                        studio.status = Status::Ready;
                        studio.playhead = 0;
                        studio.zoom = None;
                        studio.scroll = 0.0;
                    }
                    Err(err) => {
                        studio.doc = None;
                        studio.status = Status::Error(err.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Opens a recording from the list (not while recording, and not again).
    pub fn open_checked(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            self.show_osd("Stop recording first", cx);
            return;
        }
        if self.doc.as_ref().is_some_and(|d| d.path == path) {
            return;
        }
        self.open(path, cx);
    }

    /// Closes the recording on screen (before it is moved or deleted).
    fn close_doc(&mut self, cx: &mut Context<Self>) {
        self.stop_playback(cx);
        self.load_gen += 1;
        self.doc = None;
        self.status = Status::Idle;
        self.title = SharedString::default();
        cx.notify();
    }

    // The recordings list

    pub(crate) fn scan_library(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.library_folder = folder.clone();
        self.scan_gen += 1;
        let generation = self.scan_gen;
        let Some(folder) = folder else {
            self.entries.clear();
            return;
        };
        let work = cx.background_executor().spawn(async move { library::scan(&folder) });
        self._scan = Some(cx.spawn(async move |this, cx| {
            let (entries, repaired) = work.await;
            this.update(cx, |studio, cx| {
                if studio.scan_gen != generation {
                    return;
                }
                studio.entries = entries;
                match repaired.len() {
                    0 => {}
                    1 => studio.show_osd(format!("Recovered {}, cut short last time", repaired[0]), cx),
                    n => studio.show_osd(format!("Recovered {n} recordings cut short last time"), cx),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub(crate) fn refresh_library(&mut self, cx: &mut Context<Self>) {
        self.scan_library(self.library_folder.clone(), cx);
    }

    /// Indexes of the entries the search matches.
    pub(crate) fn shown_entries(&self) -> Vec<usize> {
        let query = self.query.trim();
        (0..self.entries.len()).filter(|&i| query.is_empty() || self.entries[i].matches(query)).collect()
    }

    pub(crate) fn on_search_event(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Changed => {
                self.query = input.read(cx).text().to_string();
                cx.notify();
            }
            InputEvent::Submit => {
                if let Some(&first) = self.shown_entries().first() {
                    let path = self.entries[first].path.clone();
                    self.open_checked(path, cx);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn toggle_library(&mut self, cx: &mut Context<Self>) {
        self.prefs.update(cx, |p, cx| p.change(|p| p.library_open = !p.library_open, cx));
    }

    // Rename, show, trash

    pub(crate) fn start_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        let input = cx.new(|cx| {
            let mut input = TextInput::new("Name", window, cx);
            input.set_text(file_stem(&path), cx);
            input.select_all_text(cx);
            input
        });
        let subscription = cx.subscribe_in(&input, window, |studio, _, event: &InputEvent, window, cx| match event {
            InputEvent::Submit => studio.commit_rename(window, cx),
            InputEvent::Blur => studio.commit_rename(window, cx),
            _ => {}
        });
        window.focus(&input.focus_handle(cx));
        self.renaming = Some(Renaming { path, input, _subscription: subscription });
        cx.notify();
    }

    pub(crate) fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.take().is_some() {
            window.focus(&self.focus_handle);
            cx.notify();
        }
    }

    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Renaming { path, input, .. }) = self.renaming.take() else { return };
        window.focus(&self.focus_handle);
        let name = input.read(cx).text().trim().to_string();
        cx.notify();
        if name.is_empty() || name == file_stem(&path) {
            return;
        }
        let work = cx.background_executor().spawn({
            let path = path.clone();
            async move { library::rename(&path, &name) }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |studio, cx| {
                match result {
                    Ok(to) => {
                        if let Some(doc) = studio.doc.as_mut().filter(|d| d.path == path) {
                            doc.path = to.clone();
                            studio.title = file_stem(&to).into();
                        }
                        studio.refresh_library(cx);
                    }
                    Err(err) => studio.show_osd(format!("{err:#}"), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn show_in_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.menu = None;
        cx.reveal_path(path);
    }

    /// Moves a recording to the Recycle Bin / Trash (it can be put back from there).
    pub(crate) fn trash_entry(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.menu = None;
        if self.doc.as_ref().is_some_and(|d| d.path == path) {
            // Unmap it first: a mapped file can't be moved on Windows.
            self.close_doc(cx);
        }
        // A thread of its own, not the background executor's: the trash crate
        // sets COM up single-threaded and panics on a thread where something
        // else (the input level, listing devices) already set it up otherwise.
        let (tx, rx) = flume::bounded(1);
        std::thread::spawn(move || {
            // The player may still hold the file for a moment after pausing.
            let mut result = library::trash(&path);
            for _ in 0..10 {
                if result.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                result = library::trash(&path);
            }
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            let result = rx.recv_async().await.unwrap_or_else(|_| Err(anyhow::anyhow!("Couldn't move it to the trash")));
            this.update(cx, |studio, cx| {
                if let Err(err) = result {
                    studio.show_osd(format!("{err:#}"), cx);
                }
                studio.refresh_library(cx);
            })
            .ok();
        })
        .detach();
    }
}
