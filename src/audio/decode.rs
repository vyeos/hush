//! Files that aren't WAV (MP3, FLAC, Ogg Vorbis, M4A/AAC) are decoded once,
//! in the background, into a 32-bit float WAV in Hush's cache, which is then
//! opened like any recording. That keeps one way of reading audio (mapped,
//! paged in on demand) for everything, at the cost of disk, not memory.
//!
//! Bound: the cache keeps at most [`CACHE_BYTES`], dropping the files least
//! recently opened first.

use std::fs::File;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use super::wav::{SampleKind, WavWriter};

/// The decoded-audio cache's limit: 2 GB, about 3 hours of stereo at 48 kHz.
pub const CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Extensions Hush opens.
pub const EXTENSIONS: [&str; 7] = ["wav", "mp3", "flac", "ogg", "oga", "m4a", "aac"];

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

pub fn is_wav(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("wav"))
}

/// The cache folder:
/// - Windows: `%LOCALAPPDATA%\vyeos\hush\cache`
/// - macOS: `~/Library/Caches/vyeos/hush`
/// - Linux: `$XDG_CACHE_HOME/vyeos/hush`, or `~/.cache/vyeos/hush`
pub fn cache_dir() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("vyeos").join("hush").join("cache"))
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Caches/vyeos/hush"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
            .or_else(|| home().map(|h| h.join(".cache")))
            .map(|d| d.join("vyeos").join("hush"))
    }
}

/// The cache file for `path` as it is now (its size and time are part of
/// the name, so an edited file is decoded again).
fn cache_file(path: &Path) -> Result<PathBuf> {
    let meta = std::fs::metadata(path)?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok().hash(&mut h);
    let dir = cache_dir().ok_or_else(|| anyhow!("There's no cache folder"))?;
    Ok(dir.join(format!("{:016x}.wav", h.finish())))
}

/// The WAV to read for `path`: the file itself for a WAV, otherwise its
/// decode in the cache, made now if it isn't there.
pub fn wav_for(path: &Path, cancel: &AtomicBool) -> Result<PathBuf> {
    if is_wav(path) {
        return Ok(path.to_owned());
    }
    let cached = cache_file(path)?;
    if cached.exists() {
        // Touch it, so trimming keeps the files in use.
        let _ = File::options().append(true).open(&cached).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return Ok(cached);
    }
    std::fs::create_dir_all(cached.parent().unwrap())?;
    let partial = cached.with_extension("part");
    let result = decode_to(path, &partial, cancel);
    match result {
        Ok(()) => {
            std::fs::rename(&partial, &cached)?;
            trim_cache(&cached);
            Ok(cached)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Err(e)
        }
    }
}

fn decode_to(path: &Path, out: &Path, cancel: &AtomicBool) -> Result<()> {
    let file = File::open(path).with_context(|| format!("Couldn't open {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|_| anyhow!("Hush can't read this kind of file"))?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| anyhow!("The file has no audio"))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| anyhow!("The file has no audio"))?
        .clone();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|_| anyhow!("Hush can't decode this file's audio"))?;

    let mut writer: Option<WavWriter> = None;
    let mut samples: Vec<f32> = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => bail!("The file looks damaged: {e}"),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                if writer.is_none() {
                    let spec = buf.spec();
                    let channels = spec.channels().count().clamp(1, 8) as u16;
                    writer = Some(WavWriter::create(out, spec.rate(), channels, SampleKind::F32, false)?);
                }
                samples.resize(buf.samples_interleaved(), 0.0);
                buf.copy_to_slice_interleaved(&mut samples);
                writer.as_mut().unwrap().write(&samples)?;
            }
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => bail!("The file looks damaged: {e}"),
        }
    }
    let writer = writer.ok_or_else(|| anyhow!("The file has no audio"))?;
    writer.finish(&[])?;
    Ok(())
}

/// Keeps the cache under its limit, removing the least recently used files
/// (never `keep`, the one just made).
fn trim_cache(keep: &Path) {
    let Some(dir) = keep.parent() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= CACHE_BYTES {
            break;
        }
        if path != keep && std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}
