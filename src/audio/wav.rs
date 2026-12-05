//! WAV: reading the header (format, where the samples are, markers) and
//! writing recordings in a way that survives a crash.
//!
//! A recording is written as it comes in. Its header is brought up to date
//! once a second and the file synced to disk every few seconds, and a small
//! `.<name>.recording` file sits beside it until it is finished. If Hush
//! stops before that, the next start finds the marker and repairs the header
//! from the file's length ([`repair`]), losing at most the last moments.
//!
//! Markers are stored as standard cue points (`cue ` plus `LIST`/`adtl`
//! labels), so other audio apps see them too.

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    I16,
    I24,
    I32,
    F32,
}

impl SampleKind {
    pub fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::I16 => "16-bit",
            Self::I24 => "24-bit",
            Self::I32 => "32-bit",
            Self::F32 => "32-bit float",
        }
    }
}

/// A marker: a point in the recording, in frames from its start.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub frame: u64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WavInfo {
    pub rate: u32,
    pub channels: u16,
    pub kind: SampleKind,
    /// Where the samples start in the file, and how many bytes of them there are.
    pub data_offset: u64,
    pub data_len: u64,
    pub markers: Vec<Marker>,
}

impl WavInfo {
    pub fn frame_bytes(&self) -> usize {
        self.kind.bytes() * self.channels as usize
    }

    pub fn frames(&self) -> u64 {
        self.data_len / self.frame_bytes().max(1) as u64
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Reads the header of a whole WAV file held in `bytes` (a mapped file). A
/// data chunk that claims more than the file holds, or nothing at all (a
/// recording cut short), is taken to run to the end of the file.
pub fn parse(bytes: &[u8]) -> Result<WavInfo> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        bail!("This isn't a WAV file");
    }
    let mut format = None;
    let mut data = None;
    let mut cues: Vec<(u32, u64)> = Vec::new();
    let mut labels: Vec<(u32, String)> = Vec::new();

    let mut at = 12usize;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32_at(bytes, at + 4) as usize;
        let body = at + 8;
        let end = body.saturating_add(size).min(bytes.len());
        match id {
            b"fmt " if end - body >= 16 => {
                let tag = u16_at(bytes, body);
                let channels = u16_at(bytes, body + 2);
                let rate = u32_at(bytes, body + 4);
                let bits = u16_at(bytes, body + 14);
                // WAVE_FORMAT_EXTENSIBLE keeps the real tag in its sub-format GUID.
                let tag = if tag == 0xFFFE && end - body >= 26 { u16_at(bytes, body + 24) } else { tag };
                let kind = match (tag, bits) {
                    (1, 16) => SampleKind::I16,
                    (1, 24) => SampleKind::I24,
                    (1, 32) => SampleKind::I32,
                    (3, 32) => SampleKind::F32,
                    _ => bail!("This WAV file uses a sample format Hush can't read ({bits}-bit, format {tag})"),
                };
                if channels == 0 || rate == 0 {
                    bail!("The WAV header is damaged");
                }
                format = Some((rate, channels, kind));
            }
            b"data" => {
                let rest = (bytes.len() - body) as u64;
                let len = if size == 0 || size as u64 > rest { rest } else { size as u64 };
                data = Some((body as u64, len));
                if size == 0 || size as u64 > rest {
                    break;
                }
            }
            b"cue " if end - body >= 4 => {
                let count = u32_at(bytes, body) as usize;
                for i in 0..count {
                    let p = body + 4 + i * 24;
                    if p + 24 > end {
                        break;
                    }
                    cues.push((u32_at(bytes, p), u32_at(bytes, p + 20) as u64));
                }
            }
            b"LIST" if end - body >= 4 && &bytes[body..body + 4] == b"adtl" => {
                let mut p = body + 4;
                while p + 8 <= end {
                    let sub = &bytes[p..p + 4];
                    let sub_size = u32_at(bytes, p + 4) as usize;
                    let sub_end = (p + 8 + sub_size).min(end);
                    if sub == b"labl" && sub_end >= p + 12 {
                        let id = u32_at(bytes, p + 8);
                        let text = &bytes[p + 12..sub_end];
                        let text = text.split(|&b| b == 0).next().unwrap_or_default();
                        labels.push((id, String::from_utf8_lossy(text).into_owned()));
                    }
                    p = p + 8 + sub_size + (sub_size & 1);
                }
            }
            _ => {}
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }

    let (rate, channels, kind) = format.context("The WAV file has no format chunk")?;
    let (data_offset, data_len) = data.context("The WAV file has no audio")?;
    let frame = kind.bytes() as u64 * channels as u64;
    let data_len = data_len - data_len % frame;
    let frames = data_len / frame;
    let mut markers: Vec<Marker> = cues
        .into_iter()
        .filter(|&(_, frame)| frame <= frames)
        .enumerate()
        .map(|(n, (id, frame))| {
            let label = labels
                .iter()
                .find(|(l, _)| *l == id)
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| format!("Marker {}", n + 1));
            Marker { frame, label }
        })
        .collect();
    markers.sort_by_key(|m| m.frame);
    Ok(WavInfo { rate, channels, kind, data_offset, data_len, markers })
}

/// Reads just enough of a file to know its length in frames and its format:
/// the header, without the markers at the end. For the recordings list.
pub fn peek(path: &Path) -> Result<WavInfo> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut head = vec![0u8; len.min(64 * 1024) as usize];
    file.read_exact(&mut head)?;
    // Without the rest of the file, a data chunk "runs to the end" of `head`:
    // take its length from the file instead.
    let mut info = parse(&head)?;
    let declared = {
        let at = info.data_offset as usize - 4;
        u32_at(&head, at) as u64
    };
    let rest = len - info.data_offset;
    info.data_len = if declared == 0 || declared > rest { rest } else { declared };
    info.data_len -= info.data_len % info.frame_bytes() as u64;
    info.markers.clear();
    Ok(info)
}

// Writing.

const HEADER_LEN: u64 = 44;
/// How often a recording's header is brought up to date, and how often its
/// file is synced to disk (the first survives Hush crashing, the second the
/// machine losing power).
const HEADER_EVERY: Duration = Duration::from_secs(1);
const SYNC_EVERY: Duration = Duration::from_secs(5);

fn header(rate: u32, channels: u16, kind: SampleKind, data_len: u64, riff_extra: u64) -> [u8; 44] {
    let bytes = kind.bytes() as u16;
    let block = bytes * channels;
    let tag: u16 = if kind == SampleKind::F32 { 3 } else { 1 };
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    let riff = (36 + data_len + (data_len & 1) + riff_extra).min(u32::MAX as u64) as u32;
    h[4..8].copy_from_slice(&riff.to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&tag.to_le_bytes());
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * block as u32).to_le_bytes());
    h[32..34].copy_from_slice(&block.to_le_bytes());
    h[34..36].copy_from_slice(&(bytes * 8).to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&(data_len.min(u32::MAX as u64) as u32).to_le_bytes());
    h
}

/// Converts `f32` samples to the file's format, appending to `out`.
pub fn encode_samples(samples: &[f32], kind: SampleKind, out: &mut Vec<u8>) {
    out.reserve(samples.len() * kind.bytes());
    for &s in samples {
        let s = s.clamp(-1.0, 1.0);
        match kind {
            SampleKind::I16 => out.extend_from_slice(&((s * 32767.0).round() as i16).to_le_bytes()),
            SampleKind::I24 => {
                let v = (s * 8_388_607.0).round() as i32;
                out.extend_from_slice(&v.to_le_bytes()[0..3]);
            }
            SampleKind::I32 => out.extend_from_slice(&((s as f64 * 2_147_483_647.0).round() as i32).to_le_bytes()),
            SampleKind::F32 => out.extend_from_slice(&s.to_le_bytes()),
        }
    }
}

/// The marker file that sits beside a recording until it is finished.
pub fn recording_marker(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!(".{name}.recording"))
}

pub struct WavWriter {
    file: BufWriter<File>,
    path: PathBuf,
    rate: u32,
    channels: u16,
    kind: SampleKind,
    data_len: u64,
    scratch: Vec<u8>,
    header_at: Instant,
    sync_at: Instant,
}

impl WavWriter {
    /// Starts a WAV file. With `crash_safe`, the `.recording` marker goes
    /// beside it and the header is kept up to date while it is written.
    pub fn create(path: &Path, rate: u32, channels: u16, kind: SampleKind, crash_safe: bool) -> Result<Self> {
        if crash_safe {
            std::fs::write(recording_marker(path), b"")?;
        }
        let mut file = BufWriter::with_capacity(256 * 1024, File::create(path)?);
        file.write_all(&header(rate, channels, kind, 0, 0))?;
        let now = Instant::now();
        Ok(Self {
            file,
            path: path.to_owned(),
            rate,
            channels,
            kind,
            data_len: 0,
            scratch: Vec::new(),
            header_at: if crash_safe { now } else { now + Duration::from_secs(u32::MAX as u64) },
            sync_at: now,
        })
    }

    pub fn frames(&self) -> u64 {
        self.data_len / (self.kind.bytes() as u64 * self.channels as u64)
    }

    /// Appends interleaved samples.
    pub fn write(&mut self, samples: &[f32]) -> Result<()> {
        self.scratch.clear();
        encode_samples(samples, self.kind, &mut self.scratch);
        self.file.write_all(&self.scratch)?;
        self.data_len += self.scratch.len() as u64;
        let now = Instant::now();
        if now >= self.header_at + HEADER_EVERY {
            self.header_at = now;
            self.update_header(0)?;
            if now >= self.sync_at + SYNC_EVERY {
                self.sync_at = now;
                self.file.get_ref().sync_data()?;
            }
        }
        Ok(())
    }

    fn update_header(&mut self, riff_extra: u64) -> Result<()> {
        self.file.flush()?;
        let file = self.file.get_mut();
        let end = file.stream_position()?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header(self.rate, self.channels, self.kind, self.data_len, riff_extra))?;
        file.seek(SeekFrom::Start(end))?;
        Ok(())
    }

    /// Ends the file: the pad byte if the samples are an odd length, the
    /// markers as cue points, the final header, a sync, and the `.recording`
    /// marker gone.
    pub fn finish(mut self, markers: &[Marker]) -> Result<PathBuf> {
        let mut tail = Vec::new();
        if self.data_len & 1 == 1 {
            tail.push(0);
        }
        let chunks = cue_chunks(markers);
        tail.extend_from_slice(&chunks);
        self.file.write_all(&tail)?;
        self.update_header(chunks.len() as u64)?;
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        let _ = std::fs::remove_file(recording_marker(&self.path));
        Ok(self.path)
    }
}

/// `cue ` and `LIST`/`adtl` chunks for the markers (nothing when there are none).
fn cue_chunks(markers: &[Marker]) -> Vec<u8> {
    if markers.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"cue ");
    out.extend_from_slice(&((4 + 24 * markers.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(markers.len() as u32).to_le_bytes());
    for (i, m) in markers.iter().enumerate() {
        let frame = m.frame.min(u32::MAX as u64) as u32;
        out.extend_from_slice(&(i as u32 + 1).to_le_bytes());
        out.extend_from_slice(&frame.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&frame.to_le_bytes());
    }
    let mut list = Vec::new();
    list.extend_from_slice(b"adtl");
    for (i, m) in markers.iter().enumerate() {
        let text = m.label.as_bytes();
        let size = 4 + text.len() + 1;
        list.extend_from_slice(b"labl");
        list.extend_from_slice(&(size as u32).to_le_bytes());
        list.extend_from_slice(&(i as u32 + 1).to_le_bytes());
        list.extend_from_slice(text);
        list.push(0);
        if size & 1 == 1 {
            list.push(0);
        }
    }
    out.extend_from_slice(b"LIST");
    out.extend_from_slice(&(list.len() as u32).to_le_bytes());
    out.extend_from_slice(&list);
    out
}

/// Fixes the header of a recording that was cut short (Hush or the machine
/// stopped mid-take), from how much of it reached the disk, and removes its
/// `.recording` marker. Returns how many frames it holds.
pub fn repair(path: &Path) -> Result<u64> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let len = file.metadata()?.len();
    let mut head = [0u8; 44];
    file.read_exact(&mut head)?;
    // Our own recordings have the fixed 44-byte header.
    if &head[0..4] != b"RIFF" || &head[12..16] != b"fmt " || &head[36..40] != b"data" {
        bail!("The recording's header is damaged");
    }
    let channels = u16_at(&head, 22);
    let rate = u32_at(&head, 24);
    let block = u16_at(&head, 32) as u64;
    let bits = u16_at(&head, 34);
    let kind = match (u16_at(&head, 20), bits) {
        (3, 32) => SampleKind::F32,
        (1, 16) => SampleKind::I16,
        (1, 24) => SampleKind::I24,
        (1, 32) => SampleKind::I32,
        _ => bail!("The recording's header is damaged"),
    };
    let data_len = (len - HEADER_LEN) / block.max(1) * block.max(1);
    file.set_len(HEADER_LEN + data_len)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&header(rate, channels, kind, data_len, 0))?;
    if data_len & 1 == 1 {
        file.seek(SeekFrom::End(0))?;
        file.write_all(&[0])?;
    }
    file.sync_all()?;
    let _ = std::fs::remove_file(recording_marker(path));
    Ok(data_len / block.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("hush-tests");
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn writes_and_reads_back_with_markers() {
        for kind in [SampleKind::I16, SampleKind::I24, SampleKind::I32, SampleKind::F32] {
            let path = temp(&format!("rt-{}.wav", kind.bytes()));
            let mut w = WavWriter::create(&path, 48_000, 1, kind, true).unwrap();
            let samples: Vec<f32> = (0..1001).map(|i| (i as f32 / 1001.0) * 2.0 - 1.0).collect();
            w.write(&samples).unwrap();
            let markers = vec![
                Marker { frame: 10, label: "Intro".into() },
                Marker { frame: 500, label: "Odd".into() },
            ];
            w.finish(&markers).unwrap();
            assert!(!recording_marker(&path).exists());
            let bytes = std::fs::read(&path).unwrap();
            let info = parse(&bytes).unwrap();
            assert_eq!((info.rate, info.channels, info.kind), (48_000, 1, kind));
            assert_eq!(info.frames(), 1001);
            assert_eq!(info.markers, markers);
            assert_eq!(peek(&path).unwrap().frames(), 1001);
        }
    }

    #[test]
    fn repairs_a_recording_cut_short() {
        let path = temp("cut.wav");
        let mut w = WavWriter::create(&path, 44_100, 2, SampleKind::I16, true).unwrap();
        w.write(&vec![0.25; 2 * 3000]).unwrap();
        // Simulate a crash: flush the samples but never finish the header.
        w.file.flush().unwrap();
        drop(w);
        assert!(recording_marker(&path).exists());
        assert_eq!(parse(&std::fs::read(&path).unwrap()).unwrap().frames(), 3000, "reads past a stale header");
        assert_eq!(repair(&path).unwrap(), 3000);
        assert!(!recording_marker(&path).exists());
        let info = parse(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(info.frames(), 3000);
    }
}
