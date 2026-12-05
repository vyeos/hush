//! Speech to text on this machine, with whisper.cpp. Nothing leaves it.
//!
//! The model is downloaded once, on request, from the whisper.cpp project's
//! page on Hugging Face (through the system's `curl`, as updates are), into
//! Hush's data folder. A transcript is of the recording as recorded (source
//! frames), so it stays right whatever is cut later, and it is kept beside
//! Hush's other data, keyed by the recording's path, for search.
//!
//! Memory: the audio goes to whisper five minutes at a time (19 MB at 16 kHz),
//! cut at the quietest moment near each boundary so no word is split.

use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use anyhow::{Context, Result, anyhow, bail};

use super::analysis::Overview;
use super::resample::Resampler;
use super::source::Source;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    BaseEn,
    SmallEn,
    Base,
}

impl Model {
    pub const ALL: [Model; 3] = [Model::BaseEn, Model::SmallEn, Model::Base];

    fn file(self) -> &'static str {
        match self {
            Self::BaseEn => "ggml-base.en.bin",
            Self::SmallEn => "ggml-small.en.bin",
            Self::Base => "ggml-base.bin",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::BaseEn => "English, fast",
            Self::SmallEn => "English, accurate",
            Self::Base => "Any language",
        }
    }

    /// The download's size, to show before it starts and to measure progress.
    pub fn bytes(self) -> u64 {
        match self {
            Self::BaseEn | Self::Base => 147_964_211,
            Self::SmallEn => 487_614_201,
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::BaseEn => "base.en",
            Self::SmallEn => "small.en",
            Self::Base => "base",
        }
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.slug() == s)
    }

    fn url(self) -> String {
        format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}", self.file())
    }

    pub fn path(self) -> Option<PathBuf> {
        Some(data_dir()?.join("models").join(self.file()))
    }

    pub fn installed(self) -> bool {
        self.path().is_some_and(|p| p.is_file())
    }
}

/// Hush's data folder:
/// - Windows: `%LOCALAPPDATA%\vyeos\hush`
/// - macOS: `~/Library/Application Support/vyeos/hush`
/// - Linux: `$XDG_DATA_HOME/vyeos/hush`, or `~/.local/share/vyeos/hush`
pub fn data_dir() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("vyeos").join("hush"))
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support/vyeos/hush"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
            .or_else(|| home().map(|h| h.join(".local/share")))
            .map(|d| d.join("vyeos").join("hush"))
    }
}

/// Downloads a model. `progress` goes from 0 to 1000; `cancel` stops it.
pub fn download(model: Model, progress: &AtomicU32, cancel: &AtomicBool) -> Result<()> {
    let dest = model.path().ok_or_else(|| anyhow!("There's no data folder"))?;
    std::fs::create_dir_all(dest.parent().unwrap())?;
    let part = dest.with_extension("part");
    let tool = if cfg!(windows) {
        // The copy Windows ships, not whatever else is on PATH.
        std::env::var_os("SystemRoot")
            .map(|r| PathBuf::from(r).join("System32").join("curl.exe"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("curl"))
    } else {
        PathBuf::from("curl")
    };
    let mut command = Command::new(tool);
    command.args(["--location", "--fail", "--silent", "--retry", "2", "--output"]).arg(&part).arg(model.url());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().context("Couldn't start curl to download the model")?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&part);
            bail!("Cancelled");
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                let _ = std::fs::remove_file(&part);
                bail!("The download failed. Check the connection and try again.");
            }
            break;
        }
        let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        progress.store((have * 1000 / model.bytes()).min(999) as u32, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    // A model is hundreds of megabytes; anything far short is an error page.
    if have < model.bytes() / 2 {
        let _ = std::fs::remove_file(&part);
        bail!("The download was incomplete. Try again.");
    }
    std::fs::rename(&part, &dest)?;
    progress.store(1000, Ordering::Relaxed);
    Ok(())
}

/// A word, in source frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

/// A line of speech.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: u64,
    pub end: u64,
    pub words: Vec<Word>,
}

impl Segment {
    pub fn text(&self) -> String {
        self.words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Transcript {
    pub segments: Vec<Segment>,
}

impl Transcript {
    pub fn text(&self) -> String {
        self.segments.iter().map(|s| s.text()).collect::<Vec<_>>().join("\n")
    }
}

/// whisper's rate.
const WHISPER_RATE: u32 = 16_000;
/// Audio per whisper call, and how far back from it to look for a quiet cut.
const CHUNK_SECONDS: u64 = 300;
const SEEK_QUIET_SECONDS: u64 = 10;

/// Transcribes the source. `progress` goes from 0 to 1000.
pub fn transcribe(
    source: &Arc<Source>,
    overview: &Overview,
    model: Model,
    progress: &AtomicU32,
    cancel: &Arc<AtomicBool>,
) -> Result<Transcript> {
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    whisper_rs::install_logging_hooks();
    let path = model.path().filter(|p| p.is_file()).ok_or_else(|| anyhow!("The speech model isn't downloaded"))?;
    let ctx = WhisperContext::new_with_params(&path, WhisperContextParameters::default())
        .map_err(|e| anyhow!("Couldn't load the speech model: {e}"))?;
    let eot = ctx.token_eot();
    let rate = source.rate();
    let frames = source.frames();
    let channels = source.channels();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) as i32;

    let mut transcript = Transcript::default();
    let mut start = 0u64;
    let mut buf = Vec::new();
    let mut mono = Vec::new();
    let mut pcm = Vec::new();
    while start < frames {
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }
        let end = chunk_end(overview, start, frames, rate);
        // Read, fold to mono, and convert to 16 kHz.
        let mut resampler = Resampler::new(rate, WHISPER_RATE, 1);
        pcm.clear();
        let mut at = start;
        while at < end {
            buf.clear();
            let n = source.read(at, (end - at).min(65_536) as usize, &mut buf);
            if n == 0 {
                break;
            }
            mono.clear();
            mono.extend(buf.chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
            if rate == WHISPER_RATE {
                pcm.extend_from_slice(&mono);
            } else {
                resampler.process(&mono, &mut pcm);
            }
            at += n as u64;
        }
        if rate != WHISPER_RATE {
            resampler.finish(&mut pcm);
        }

        let mut state = ctx.create_state().map_err(|e| anyhow!("{e}"))?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_n_threads(threads);
        params.set_language(Some(if model == Model::Base { "auto" } else { "en" }));
        params.set_token_timestamps(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        let (done_before, span) = (start, end - start);
        let chunk_progress = Arc::new(AtomicU32::new(0));
        let p = chunk_progress.clone();
        params.set_progress_callback_safe(move |percent: i32| p.store(percent.clamp(0, 100) as u32, Ordering::Relaxed));
        let abort = cancel.clone();
        params.set_abort_callback_safe(move || abort.load(Ordering::Relaxed));
        progress.store((done_before * 1000 / frames.max(1)) as u32, Ordering::Relaxed);
        state.full(params, &pcm).map_err(|e| anyhow!("Transcription failed: {e}"))?;
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }

        // whisper's timestamps are in hundredths of a second from the chunk's start.
        let to_frame = |cs: i64| start + (cs.max(0) as u64 * rate as u64 / 100).min(span);
        for segment in state.as_iter() {
            let mut words: Vec<Word> = Vec::new();
            for i in 0..segment.n_tokens() {
                let Some(token) = segment.get_token(i) else { continue };
                if token.token_id() >= eot {
                    continue;
                }
                let Ok(text) = token.to_str_lossy() else { continue };
                let data = token.token_data();
                let (s, e) = (to_frame(data.t0), to_frame(data.t1));
                // Tokens are often pieces of words: a piece without a leading
                // space joins the word before it.
                match words.last_mut() {
                    Some(w) if !text.starts_with(' ') && !text.trim().is_empty() => {
                        w.text.push_str(&text);
                        w.end = e.max(w.end);
                    }
                    _ if text.trim().is_empty() => {}
                    _ => words.push(Word { start: s, end: e.max(s), text: text.into_owned() }),
                }
            }
            if words.is_empty() {
                continue;
            }
            transcript.segments.push(Segment {
                start: to_frame(segment.start_timestamp()),
                end: to_frame(segment.end_timestamp()),
                words,
            });
        }
        start = end;
        progress.store((start * 1000 / frames.max(1)) as u32, Ordering::Relaxed);
        let _ = done_before;
    }
    progress.store(1000, Ordering::Relaxed);
    Ok(transcript)
}

/// Where the chunk from `start` ends: `CHUNK_SECONDS` on, moved back to the
/// quietest 10 ms in the seconds before that.
fn chunk_end(overview: &Overview, start: u64, frames: u64, rate: u32) -> u64 {
    let target = start + CHUNK_SECONDS * rate as u64;
    if target >= frames {
        return frames;
    }
    let w = overview.env_frames as u64;
    let from = (target.saturating_sub(SEEK_QUIET_SECONDS * rate as u64) / w) as usize;
    let to = ((target / w) as usize).min(overview.env.len());
    let quietest = (from..to).min_by(|&a, &b| overview.env[a].total_cmp(&overview.env[b]));
    quietest.map_or(target, |i| i as u64 * w).max(start + rate as u64)
}

// Storage: one small text file per recording.

fn store_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("transcripts"))
}

fn store_file(recording: &Path) -> Option<PathBuf> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    recording.hash(&mut h);
    Some(store_dir()?.join(format!("{:016x}.txt", h.finish())))
}

/// Saves a transcript for a recording (its path first, then a line per
/// word: `start end text`, a blank line between segments).
pub fn save(recording: &Path, rate: u32, transcript: &Transcript) -> Result<()> {
    let file = store_file(recording).ok_or_else(|| anyhow!("There's no data folder"))?;
    let mut out = String::new();
    let _ = writeln!(out, "{}", recording.display());
    let _ = writeln!(out, "rate {rate}");
    for seg in &transcript.segments {
        let _ = writeln!(out);
        let _ = writeln!(out, "segment {} {}", seg.start, seg.end);
        for w in &seg.words {
            let _ = writeln!(out, "{} {} {}", w.start, w.end, w.text.replace('\n', " "));
        }
    }
    std::fs::create_dir_all(file.parent().unwrap())?;
    crate::family::write_file(&file, &out)?;
    Ok(())
}

pub fn load(recording: &Path) -> Option<Transcript> {
    let text = std::fs::read_to_string(store_file(recording)?).ok()?;
    parse(&text, recording)
}

fn parse(text: &str, recording: &Path) -> Option<Transcript> {
    let mut lines = text.lines();
    if Path::new(lines.next()?) != recording {
        return None;
    }
    lines.next()?;
    let mut t = Transcript::default();
    for line in lines {
        if let Some(rest) = line.strip_prefix("segment ") {
            let mut p = rest.split(' ');
            let (s, e) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?);
            t.segments.push(Segment { start: s, end: e, words: Vec::new() });
        } else if !line.is_empty() {
            let mut p = line.splitn(3, ' ');
            let (s, e) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?);
            let text = p.next().unwrap_or_default().to_string();
            t.segments.last_mut()?.words.push(Word { start: s, end: e, text });
        }
    }
    Some(t)
}

/// The text of a recording's transcript, for search.
pub fn text_of(recording: &Path) -> Option<String> {
    load(recording).map(|t| t.text())
}

/// Moves a transcript along with its recording.
pub fn rename(from: &Path, to: &Path) {
    let (Some(old), Some(new)) = (store_file(from), store_file(to)) else { return };
    if let Ok(text) = std::fs::read_to_string(&old) {
        let mut lines = text.lines();
        lines.next();
        let rest: Vec<&str> = lines.collect();
        let body = format!("{}\n{}\n", to.display(), rest.join("\n"));
        if crate::family::write_file(&new, &body).is_ok() {
            let _ = std::fs::remove_file(&old);
        }
    }
}

pub fn forget(recording: &Path) {
    if let Some(f) = store_file(recording) {
        let _ = std::fs::remove_file(f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_round_trip() {
        let rec = Path::new("/tmp/a b.wav");
        let t = Transcript {
            segments: vec![Segment {
                start: 0,
                end: 48_000,
                words: vec![Word { start: 0, end: 10, text: " Hello".into() }, Word { start: 20, end: 40, text: " there.".into() }],
            }],
        };
        let mut out = String::new();
        let _ = writeln!(out, "{}", rec.display());
        let _ = writeln!(out, "rate 48000");
        for seg in &t.segments {
            let _ = writeln!(out);
            let _ = writeln!(out, "segment {} {}", seg.start, seg.end);
            for w in &seg.words {
                let _ = writeln!(out, "{} {} {}", w.start, w.end, w.text);
            }
        }
        assert_eq!(parse(&out, rec), Some(t.clone()));
        assert_eq!(t.text(), "Hello there.");
        assert_eq!(parse(&out, Path::new("/tmp/other.wav")), None);
    }
}
