//! Writing the edit out: WAV (16 or 24-bit, with markers), FLAC, MP3 and
//! Opus. Everything streams in blocks from [`Renderer`] through an optional
//! channel and rate change to the encoder, so an hour-long export holds a
//! few hundred kilobytes, not the hour.
//!
//! Output goes to `<name>.part` beside the destination and is renamed over
//! it at the end ([`commit`]), so a failed or cancelled export never leaves
//! half a file, and saving over the open recording waits until it is closed.

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use anyhow::{Context, Result, anyhow, bail};

use super::edit::Edits;
use super::render::Renderer;
use super::resample::Resampler;
use super::source::Source;
use super::wav::{Marker, SampleKind, WavWriter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Wav16,
    Wav24,
    Flac,
    Mp3,
    Opus,
}

impl Format {
    pub const ALL: [Format; 5] = [Format::Wav24, Format::Wav16, Format::Flac, Format::Mp3, Format::Opus];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav16 | Self::Wav24 => "wav",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Opus => "opus",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Wav16 => "WAV 16",
            Self::Wav24 => "WAV 24",
            Self::Flac => "FLAC",
            Self::Mp3 => "MP3",
            Self::Opus => "Opus",
        }
    }

    /// One line on what it is for.
    pub fn about(self) -> &'static str {
        match self {
            Self::Wav16 => "Uncompressed, CD depth. Opens anywhere.",
            Self::Wav24 => "Uncompressed, studio depth. Keeps markers.",
            Self::Flac => "Lossless, about half the size of WAV.",
            Self::Mp3 => "Small, plays anywhere. 96 kbps mono, 160 stereo.",
            Self::Opus => "Smallest for speech. 32 kbps mono, 64 stereo.",
        }
    }

    /// Rates the encoder takes, if it is fussy: MP3 tops out at 48 kHz,
    /// Opus always runs at 48 kHz.
    fn rate(self, rate: u32) -> u32 {
        match self {
            Self::Mp3 => rate.min(48_000),
            Self::Opus => 48_000,
            _ => rate,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportOptions {
    pub format: Format,
    /// `None` keeps the recording's.
    pub rate: Option<u32>,
    pub channels: Option<u16>,
}

/// Where an export is written before it is renamed into place.
pub fn part_path(dest: &Path) -> PathBuf {
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dest.with_file_name(format!("{name}.part"))
}

/// Renames a finished export over its destination.
pub fn commit(dest: &Path) -> Result<()> {
    std::fs::rename(part_path(dest), dest).with_context(|| format!("Couldn't write {}", dest.display()))
}

/// Writes the edit to `part_path(dest)`. `markers` are in timeline frames.
/// `progress` goes from 0 to 1000.
pub fn export(
    source: &Arc<Source>,
    edits: &Edits,
    markers: &[Marker],
    dest: &Path,
    options: ExportOptions,
    progress: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<()> {
    let part = part_path(dest);
    let result = write(source, edits, markers, &part, options, progress, cancel);
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn write(
    source: &Arc<Source>,
    edits: &Edits,
    markers: &[Marker],
    part: &Path,
    options: ExportOptions,
    progress: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<()> {
    let src_rate = source.rate();
    let src_ch = source.channels();
    let out_ch = options.channels.map_or(src_ch.min(2), |c| c as usize).clamp(1, 2);
    let out_rate = options.format.rate(options.rate.unwrap_or(src_rate));
    let mut render = Renderer::new(source.clone(), edits.clone(), 0);
    let total = render.len().max(1);
    let mut resampler = (out_rate != src_rate).then(|| Resampler::new(src_rate, out_rate, out_ch));
    let scale = out_rate as f64 / src_rate as f64;
    let markers: Vec<Marker> =
        markers.iter().map(|m| Marker { frame: (m.frame as f64 * scale) as u64, label: m.label.clone() }).collect();

    let mut sink: Box<dyn Encoder> = match options.format {
        Format::Wav16 | Format::Wav24 => {
            let kind = if options.format == Format::Wav16 { SampleKind::I16 } else { SampleKind::I24 };
            Box::new(WavSink { writer: Some(WavWriter::create(part, out_rate, out_ch as u16, kind, false)?), markers })
        }
        Format::Flac => Box::new(FlacSink::new(part, out_rate, out_ch, if source.info.kind == SampleKind::I16 { 16 } else { 24 })?),
        Format::Mp3 => Box::new(Mp3Sink::new(part, out_rate, out_ch)?),
        Format::Opus => Box::new(OpusSink::new(part, src_rate, out_ch)?),
    };

    let mut buf = Vec::new();
    let mut mixed = Vec::new();
    let mut converted = Vec::new();
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            bail!("Cancelled");
        }
        buf.clear();
        let n = render.read(16_384, &mut buf);
        mixed.clear();
        mix(&buf, src_ch, out_ch, &mut mixed);
        converted.clear();
        let block: &[f32] = match &mut resampler {
            Some(r) if n == 0 => {
                r.finish(&mut converted);
                &converted
            }
            Some(r) => {
                r.process(&mixed, &mut converted);
                &converted
            }
            None => &mixed,
        };
        if !block.is_empty() {
            sink.write(block)?;
        }
        if n == 0 {
            break;
        }
        done += n as u64;
        progress.store((done * 1000 / total) as u32, Ordering::Relaxed);
    }
    sink.finish()?;
    progress.store(1000, Ordering::Relaxed);
    Ok(())
}

/// Folds or spreads channels for the export: mono averages, stereo from
/// mono doubles.
fn mix(input: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    if from == to {
        out.extend_from_slice(input);
        return;
    }
    for frame in input.chunks_exact(from) {
        if to == 1 {
            out.push(frame.iter().sum::<f32>() / from as f32);
        } else {
            out.push(frame[0]);
            out.push(if from > 1 { frame[1] } else { frame[0] });
        }
    }
}

trait Encoder {
    fn write(&mut self, interleaved: &[f32]) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

struct WavSink {
    writer: Option<WavWriter>,
    markers: Vec<Marker>,
}

impl Encoder for WavSink {
    fn write(&mut self, interleaved: &[f32]) -> Result<()> {
        self.writer.as_mut().unwrap().write(interleaved)
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        let w = self.writer.take().unwrap();
        let frames = w.frames();
        let markers: Vec<Marker> = self.markers.iter().filter(|m| m.frame <= frames).cloned().collect();
        w.finish(&markers)?;
        Ok(())
    }
}

/// FLAC through flacenc, a frame at a time: the stream header is written
/// first and filled in at the end, so nothing but the current block is kept.
struct FlacSink {
    file: BufWriter<File>,
    config: flacenc::error::Verified<flacenc::config::Encoder>,
    info: flacenc::component::StreamInfo,
    channels: usize,
    bits: usize,
    block: usize,
    pending: Vec<i32>,
    frame_no: usize,
}

impl FlacSink {
    fn new(path: &Path, rate: u32, channels: usize, bits: usize) -> Result<Self> {
        use flacenc::error::Verify;
        let config = flacenc::config::Encoder::default().into_verified().map_err(|e| anyhow!("{e:?}"))?;
        let info = flacenc::component::StreamInfo::new(rate as usize, channels, bits).map_err(|e| anyhow!("{e:?}"))?;
        let block = config.block_size;
        let mut file = BufWriter::new(File::create(path)?);
        file.write_all(b"fLaC")?;
        let header = Self::info_bytes(&info)?;
        file.write_all(&header)?;
        Ok(Self { file, config, info, channels, bits, block, pending: Vec::new(), frame_no: 0 })
    }

    /// The STREAMINFO metadata block, marked as the last one.
    fn info_bytes(info: &flacenc::component::StreamInfo) -> Result<Vec<u8>> {
        use flacenc::component::BitRepr;
        let mut sink = flacenc::bitsink::ByteSink::new();
        info.write(&mut sink).map_err(|e| anyhow!("{e:?}"))?;
        let body = sink.as_slice();
        let mut out = vec![0x80, 0, 0, body.len() as u8];
        out.extend_from_slice(body);
        Ok(out)
    }

    fn encode_block(&mut self, frames: usize) -> Result<()> {
        use flacenc::component::BitRepr;
        use flacenc::source::Fill;
        let mut fb = flacenc::source::FrameBuf::with_size(self.channels, frames).map_err(|e| anyhow!("{e:?}"))?;
        fb.fill_interleaved(&self.pending[..frames * self.channels]).map_err(|e| anyhow!("{e:?}"))?;
        let frame = flacenc::encode_fixed_size_frame(&self.config, &fb, self.frame_no, &self.info)
            .map_err(|e| anyhow!("FLAC encoding failed: {e:?}"))?;
        self.info.update_frame_info(&frame);
        let mut sink = flacenc::bitsink::ByteSink::new();
        frame.write(&mut sink).map_err(|e| anyhow!("{e:?}"))?;
        self.file.write_all(sink.as_slice())?;
        self.pending.drain(..frames * self.channels);
        self.frame_no += 1;
        Ok(())
    }
}

impl Encoder for FlacSink {
    fn write(&mut self, interleaved: &[f32]) -> Result<()> {
        let scale = ((1i64 << (self.bits - 1)) - 1) as f32;
        self.pending.extend(interleaved.iter().map(|s| (s.clamp(-1.0, 1.0) * scale).round() as i32));
        while self.pending.len() >= self.block * self.channels {
            self.encode_block(self.block)?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        let rest = self.pending.len() / self.channels;
        if rest > 0 {
            self.encode_block(rest)?;
        }
        let mut header = Self::info_bytes(&self.info)?;
        // flacenc counts the short last block in the minimum block size; the
        // spec leaves it out, and readers (symphonia among them) take
        // min != max to mean a variable block size and reject the frames.
        if self.frame_no > 1 {
            let (min, max) = header[4..8].split_at_mut(2);
            min.copy_from_slice(max);
        }
        self.file.flush()?;
        let file = self.file.get_mut();
        file.seek(SeekFrom::Start(4))?;
        file.write_all(&header)?;
        file.sync_all()?;
        Ok(())
    }
}

struct Mp3Sink {
    file: BufWriter<File>,
    encoder: mp3lame_encoder::Encoder,
    channels: usize,
    out: Vec<u8>,
}

impl Mp3Sink {
    fn new(path: &Path, rate: u32, channels: usize) -> Result<Self> {
        use mp3lame_encoder::{Bitrate, Builder, Mode, Quality};
        let err = |e: mp3lame_encoder::BuildError| anyhow!("Couldn't start the MP3 encoder: {e:?}");
        let mut b = Builder::new().ok_or_else(|| anyhow!("Couldn't start the MP3 encoder"))?;
        b.set_num_channels(channels as u8).map_err(err)?;
        b.set_sample_rate(rate).map_err(err)?;
        b.set_brate(if channels == 1 { Bitrate::Kbps96 } else { Bitrate::Kbps160 }).map_err(err)?;
        b.set_mode(if channels == 1 { Mode::Mono } else { Mode::JointStereo }).map_err(err)?;
        b.set_quality(Quality::NearBest).map_err(err)?;
        let encoder = b.build().map_err(err)?;
        Ok(Self { file: BufWriter::new(File::create(path)?), encoder, channels, out: Vec::new() })
    }
}

impl Encoder for Mp3Sink {
    fn write(&mut self, interleaved: &[f32]) -> Result<()> {
        use mp3lame_encoder::{InterleavedPcm, MonoPcm};
        let frames = interleaved.len() / self.channels;
        self.out.clear();
        self.out.reserve(frames * 5 / 4 + 7200);
        let r = if self.channels == 1 {
            self.encoder.encode_to_vec(MonoPcm(interleaved), &mut self.out)
        } else {
            self.encoder.encode_to_vec(InterleavedPcm(interleaved), &mut self.out)
        };
        r.map_err(|e| anyhow!("MP3 encoding failed: {e:?}"))?;
        self.file.write_all(&self.out)?;
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.out.clear();
        self.out.reserve(7200);
        self.encoder
            .flush_to_vec::<mp3lame_encoder::FlushNoGap>(&mut self.out)
            .map_err(|e| anyhow!("MP3 encoding failed: {e:?}"))?;
        self.file.write_all(&self.out)?;
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        Ok(())
    }
}

/// Opus in Ogg (RFC 7845): 20 ms packets at 48 kHz, the encoder's lookahead
/// as pre-skip, and granule positions so players trim it and the padding.
struct OpusSink {
    writer: ogg::PacketWriter<'static, BufWriter<File>>,
    encoder: opus::Encoder,
    channels: usize,
    pending: Vec<f32>,
    packet: Vec<u8>,
    pre_skip: u64,
    /// 48 kHz samples of input taken so far, and encoded into packets.
    samples: u64,
    encoded: u64,
    serial: u32,
    /// The last encoded packet, held so the final one can end the stream.
    held: Option<(Vec<u8>, u64)>,
}

const OPUS_FRAME: usize = 960;

impl OpusSink {
    fn new(path: &Path, input_rate: u32, channels: usize) -> Result<Self> {
        let ch = if channels == 1 { opus::Channels::Mono } else { opus::Channels::Stereo };
        let mut encoder = opus::Encoder::new(48_000, ch, opus::Application::Audio)
            .map_err(|e| anyhow!("Couldn't start the Opus encoder: {e}"))?;
        encoder
            .set_bitrate(opus::Bitrate::Bits(if channels == 1 { 32_000 } else { 64_000 }))
            .map_err(|e| anyhow!("{e}"))?;
        let pre_skip = encoder.get_lookahead().map_err(|e| anyhow!("{e}"))? as u64;
        let mut writer = ogg::PacketWriter::new(BufWriter::new(File::create(path)?));
        let serial = 0x4855_5348; // "HUSH"
        let mut head = Vec::with_capacity(19);
        head.extend_from_slice(b"OpusHead");
        head.push(1);
        head.push(channels as u8);
        head.extend_from_slice(&(pre_skip as u16).to_le_bytes());
        head.extend_from_slice(&input_rate.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes());
        head.push(0);
        writer.write_packet(head, serial, ogg::PacketWriteEndInfo::EndPage, 0)?;
        let vendor = b"Hush";
        let mut tags = Vec::new();
        tags.extend_from_slice(b"OpusTags");
        tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        tags.extend_from_slice(vendor);
        tags.extend_from_slice(&0u32.to_le_bytes());
        writer.write_packet(tags, serial, ogg::PacketWriteEndInfo::EndPage, 0)?;
        Ok(Self {
            writer,
            encoder,
            channels,
            pending: Vec::new(),
            packet: vec![0; 4000],
            pre_skip,
            samples: 0,
            encoded: 0,
            serial,
            held: None,
        })
    }

    fn encode_frame(&mut self) -> Result<()> {
        let n = OPUS_FRAME * self.channels;
        let len = self
            .encoder
            .encode_float(&self.pending[..n], &mut self.packet)
            .map_err(|e| anyhow!("Opus encoding failed: {e}"))?;
        self.pending.drain(..n);
        if let Some((data, granule)) = self.held.take() {
            self.writer.write_packet(data, self.serial, ogg::PacketWriteEndInfo::NormalPacket, granule)?;
        }
        self.encoded += OPUS_FRAME as u64;
        // Never past the real end, so positions only grow up to the last packet.
        let granule = self.pre_skip + self.encoded.min(self.samples);
        self.held = Some((self.packet[..len].to_vec(), granule));
        Ok(())
    }
}

impl Encoder for OpusSink {
    fn write(&mut self, interleaved: &[f32]) -> Result<()> {
        self.pending.extend_from_slice(interleaved);
        self.samples += (interleaved.len() / self.channels) as u64;
        while self.pending.len() >= OPUS_FRAME * self.channels {
            self.encode_frame()?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        // Pad the last frame, and push the lookahead out with one more.
        let total = self.samples;
        let pad = (OPUS_FRAME - (self.pending.len() / self.channels) % OPUS_FRAME) % OPUS_FRAME;
        self.pending.extend(std::iter::repeat_n(0.0, (pad + OPUS_FRAME) * self.channels));
        while self.pending.len() >= OPUS_FRAME * self.channels {
            self.encode_frame()?;
        }
        if let Some((data, _)) = self.held.take() {
            // The end granule says where the real audio stops.
            self.writer.write_packet(data, self.serial, ogg::PacketWriteEndInfo::EndStream, self.pre_skip + total)?;
        }
        let mut inner = self.writer.into_inner();
        inner.flush()?;
        inner.get_ref().sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav;

    fn source() -> Arc<Source> {
        let dir = std::env::temp_dir().join("hush-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("export-src.wav");
        let samples: Vec<f32> = (0..44_100 * 2).map(|i| (i as f32 * 0.03).sin() * 0.4).collect();
        let mut w = WavWriter::create(&path, 44_100, 1, SampleKind::I16, false).unwrap();
        w.write(&samples).unwrap();
        w.finish(&[]).unwrap();
        Source::open(&path).unwrap()
    }

    fn run(format: Format, name: &str) -> PathBuf {
        let src = source();
        let dir = std::env::temp_dir().join("hush-tests");
        let dest = dir.join(name);
        let mut edits = Edits::new(src.frames());
        edits.cut(0, 22_050);
        let markers = vec![Marker { frame: 1000, label: "Here".into() }];
        let opts = ExportOptions { format, rate: None, channels: None };
        export(&src, &edits, &markers, &dest, opts, &AtomicU32::new(0), &AtomicBool::new(false)).unwrap();
        commit(&dest).unwrap();
        dest
    }

    #[test]
    fn wav_export_keeps_markers_and_length() {
        let dest = run(Format::Wav24, "export.wav");
        let info = wav::parse(&std::fs::read(&dest).unwrap()).unwrap();
        assert_eq!(info.frames(), 44_100 + 22_050);
        assert_eq!(info.kind, SampleKind::I24);
        assert_eq!(info.markers, vec![Marker { frame: 1000, label: "Here".into() }]);
    }

    #[test]
    fn compressed_exports_decode() {
        for (format, name) in [(Format::Flac, "export.flac"), (Format::Mp3, "export.mp3"), (Format::Opus, "export.opus")] {
            let dest = run(format, name);
            let bytes = std::fs::read(&dest).unwrap();
            assert!(bytes.len() > 1000, "{name} is too small");
            if format != Format::Opus {
                // Decodes back to about the same length (MP3 adds a little padding).
                let cached = crate::audio::decode::wav_for(&dest, &AtomicBool::new(false)).unwrap_or_else(|e| panic!("{name}: {e}"));
                let info = wav::parse(&std::fs::read(&cached).unwrap()).unwrap();
                let expect = if format == Format::Mp3 { 66_150 } else { 66_150 };
                assert!((info.frames() as i64 - expect).abs() < 3000, "{name}: {}", info.frames());
            } else {
                assert_eq!(&bytes[0..4], b"OggS");
            }
        }
    }
}

