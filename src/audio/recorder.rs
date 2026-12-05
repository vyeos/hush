//! The open input: metering, monitoring and recording takes.
//!
//! Threads, following docs/ARCHITECTURE.md:
//!
//! - **The audio callback** (cpal's thread) converts the device's samples to
//!   `f32`, applies the software gain, and pushes them into a lock-free ring
//!   (`rtrb`) for the worker, and into a second one for monitoring when that
//!   is on. It never allocates, locks or waits.
//! - **The worker** (one named thread per open input) owns the stream and
//!   drains the ring every 10 ms: it folds the device's channels into the
//!   one or two recorded, updates the meters, keeps the live waveform and
//!   writes the take ([`WavWriter`], crash-safe). Commands arrive on a
//!   channel.
//! - **The UI** reads the meters and live peaks from [`Shared`] on its own
//!   timer and sends [`Command`]s.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};

use super::devices;
use super::wav::{Marker, SampleKind, WavWriter};

/// How the next take is recorded.
#[derive(Clone, Debug, PartialEq)]
pub struct InputSettings {
    /// The chosen input, or the system's default.
    pub device_id: Option<String>,
    /// A rate the device offers, or its own default.
    pub rate: Option<u32>,
    /// 1 (mono) or 2 (stereo).
    pub channels: u16,
    pub kind: SampleKind,
}

/// The ring between the callback and the worker: two seconds, so a stalled
/// disk or a busy machine doesn't drop audio.
const RING_SECONDS: f32 = 2.0;
/// The monitor ring, and how much may build up in it before the oldest is
/// dropped to keep monitoring close to live.
const MONITOR_SECONDS: f32 = 0.5;
const MONITOR_MAX_LATENCY: f32 = 0.06;
/// The live waveform's resolution while recording.
pub const LIVE_MS: u32 = 10;

#[derive(Default)]
pub struct Shared {
    /// Highest |sample| per channel since the UI last read it (`f32` bits).
    peak: [AtomicU32; 2],
    /// RMS of the last 10 ms per channel (`f32` bits).
    rms: [AtomicU32; 2],
    /// A sample reached full scale since the clip light was cleared.
    pub clipped: AtomicBool,
    /// Frames written to the take so far.
    pub recorded: AtomicU64,
    pub paused: AtomicBool,
    pub recording: AtomicBool,
    /// The software gain, as a linear factor (`f32` bits). 1 unless the
    /// device has no level control of its own.
    soft_gain: AtomicU32,
    /// Peak per `LIVE_MS` while recording, for the live waveform; the UI
    /// drains it.
    pub live: Mutex<Vec<f32>>,
    /// Samples the worker couldn't keep up with (the ring was full).
    pub overruns: AtomicU64,
    pub monitor_on: AtomicBool,
    pub error: Mutex<Option<String>>,
}

impl Shared {
    /// Takes the peak since the last call, per recorded channel.
    pub fn take_peaks(&self) -> [f32; 2] {
        [0, 1].map(|c| f32::from_bits(self.peak[c].swap(0, Ordering::Relaxed)))
    }

    pub fn rms(&self) -> [f32; 2] {
        [0, 1].map(|c| f32::from_bits(self.rms[c].load(Ordering::Relaxed)))
    }

    pub fn soft_gain(&self) -> f32 {
        f32::from_bits(self.soft_gain.load(Ordering::Relaxed))
    }

    pub fn set_soft_gain(&self, gain: f32) {
        self.soft_gain.store(gain.clamp(0.0, 16.0).to_bits(), Ordering::Relaxed);
    }

    fn fail(&self, message: String) {
        let mut slot = self.error.lock().unwrap();
        if slot.is_none() {
            *slot = Some(message);
        }
    }
}

/// A finished take.
#[derive(Clone, Debug)]
pub struct Take {
    pub path: PathBuf,
    pub frames: u64,
    pub markers: Vec<Marker>,
}

pub enum Command {
    Start(PathBuf, flume::Sender<Result<()>>),
    Pause(bool),
    Marker,
    Stop(flume::Sender<Result<Take>>),
    Monitor(bool),
    Close,
}

/// An open input.
pub struct Input {
    pub device_id: Option<String>,
    pub device_name: String,
    pub rate: u32,
    /// Channels recorded (1 or 2), whatever the device has.
    pub channels: u16,
    pub kind: SampleKind,
    pub shared: Arc<Shared>,
    tx: flume::Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Input {
    /// Opens the input and starts metering. Blocks while the stream starts
    /// (tens of milliseconds), so call it off the UI thread.
    pub fn open(settings: &InputSettings, soft_gain: f32) -> Result<Self> {
        let shared = Arc::new(Shared::default());
        shared.set_soft_gain(soft_gain);
        let (tx, rx) = flume::unbounded();
        let (ready_tx, ready_rx) = flume::bounded(1);
        let worker_shared = shared.clone();
        let settings_copy = settings.clone();
        let thread = std::thread::Builder::new()
            .name("hush-input".into())
            .spawn(move || worker(settings_copy, worker_shared, rx, ready_tx))?;
        let (device_id, device_name, rate, channels) =
            ready_rx.recv().map_err(|_| anyhow!("The input stopped while starting"))??;
        Ok(Self {
            device_id,
            device_name,
            rate,
            channels,
            kind: settings.kind,
            shared,
            tx,
            thread: Some(thread),
        })
    }

    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }

    /// Bytes a second of this input takes on disk.
    pub fn bytes_per_second(&self) -> u64 {
        self.rate as u64 * self.channels as u64 * self.kind.bytes() as u64
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Close);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

type Ready = Result<(Option<String>, String, u32, u16)>;

/// Picks a stream config: the wanted rate if the device has it, in a sample
/// format the callback converts, with enough channels if it can.
fn choose_config(device: &cpal::Device, settings: &InputSettings) -> Result<(StreamConfig, SampleFormat)> {
    let default = device.default_input_config().context("The input has no usable format")?;
    let rate = settings.rate.unwrap_or(default.sample_rate());
    let usable = |f: SampleFormat| matches!(f, SampleFormat::F32 | SampleFormat::I16 | SampleFormat::I32 | SampleFormat::U16);
    let mut best = None;
    if let Ok(ranges) = device.supported_input_configs() {
        for range in ranges {
            if !usable(range.sample_format()) || !range.contains_rate(rate) {
                continue;
            }
            // Prefer the default's format, then enough channels, then fewer.
            let score = (range.sample_format() == default.sample_format()) as u32 * 4
                + (range.channels() >= settings.channels) as u32 * 2
                + (range.channels() <= 2) as u32;
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, range.with_sample_rate(rate)));
            }
        }
    }
    let chosen = match best {
        Some((_, c)) => c,
        None if usable(default.sample_format()) => default,
        None => bail!("The input's sample format isn't supported"),
    };
    let format = chosen.sample_format();
    let mut config = chosen.config();
    config.buffer_size = cpal::BufferSize::Default;
    Ok((config, format))
}

fn worker(settings: InputSettings, shared: Arc<Shared>, rx: flume::Receiver<Command>, ready: flume::Sender<Ready>) {
    let Some(device) = devices::find_input(settings.device_id.as_deref()) else {
        let _ = ready.send(Err(anyhow!("No microphone or other input was found")));
        return;
    };
    let (config, format) = match choose_config(&device, &settings) {
        Ok(c) => c,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let rate = config.sample_rate;
    let dev_ch = config.channels as usize;
    let rec_ch = settings.channels.clamp(1, 2) as usize;

    let (mut producer, mut consumer) = rtrb::RingBuffer::<f32>::new((rate as f32 * RING_SECONDS) as usize * dev_ch);
    // The monitor's producer, swapped in when monitoring starts.
    let monitor_in: Arc<Mutex<Option<rtrb::Producer<f32>>>> = Arc::new(Mutex::new(None));

    let cb_shared = shared.clone();
    let cb_monitor = monitor_in.clone();
    let mut scratch: Vec<f32> = Vec::with_capacity(16_384);
    let callback = move |data: &cpal::Data, _: &cpal::InputCallbackInfo| {
        scratch.clear();
        match data.sample_format() {
            SampleFormat::F32 => scratch.extend_from_slice(data.as_slice::<f32>().unwrap_or_default()),
            SampleFormat::I16 => {
                scratch.extend(data.as_slice::<i16>().unwrap_or_default().iter().map(|&s| s as f32 / 32768.0))
            }
            SampleFormat::I32 => scratch
                .extend(data.as_slice::<i32>().unwrap_or_default().iter().map(|&s| (s as f64 / 2_147_483_648.0) as f32)),
            SampleFormat::U16 => scratch
                .extend(data.as_slice::<u16>().unwrap_or_default().iter().map(|&s| (s as f32 - 32768.0) / 32768.0)),
            _ => return,
        }
        let gain = cb_shared.soft_gain();
        if gain != 1.0 {
            scratch.iter_mut().for_each(|s| *s *= gain);
        }
        let n = scratch.len().min(producer.slots());
        if let Ok(chunk) = producer.write_chunk_uninit(n) {
            chunk.fill_from_iter(scratch[..n].iter().copied());
        }
        if n < scratch.len() {
            cb_shared.overruns.fetch_add((scratch.len() - n) as u64, Ordering::Relaxed);
        }
        if cb_shared.monitor_on.load(Ordering::Relaxed) {
            if let Ok(mut slot) = cb_monitor.try_lock() {
                if let Some(p) = slot.as_mut() {
                    let n = scratch.len().min(p.slots());
                    if let Ok(chunk) = p.write_chunk_uninit(n) {
                        chunk.fill_from_iter(scratch[..n].iter().copied());
                    }
                }
            }
        }
    };
    let err_shared = shared.clone();
    let on_error = move |e: cpal::Error| {
        // A glitch the device reports (see devices::fatal) doesn't end a take.
        if devices::fatal(&e) {
            err_shared.fail(format!("The input stopped: {e}"));
        }
    };
    let stream = match device.build_input_stream_raw(config.clone(), format, callback, on_error, None) {
        Ok(s) => s,
        Err(e) => {
            let _ = ready.send(Err(anyhow!("Couldn't open the input: {e}")));
            return;
        }
    };
    if let Err(e) = stream.play() {
        let _ = ready.send(Err(anyhow!("Couldn't start the input: {e}")));
        return;
    }
    let _ = ready.send(Ok((devices::input_id(&device), devices::input_name(&device), rate, rec_ch as u16)));

    let mut monitor: Option<cpal::Stream> = None;
    let mut writer: Option<WavWriter> = None;
    let mut markers: Vec<Marker> = Vec::new();
    let mut raw: Vec<f32> = Vec::new();
    let mut folded: Vec<f32> = Vec::new();
    let live_frames = (rate * LIVE_MS / 1000).max(1) as usize;
    let mut live_acc = (0usize, 0f32);
    let mut rms_acc = ([0f32; 2], 0usize);

    loop {
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(Command::Close) | Err(flume::RecvTimeoutError::Disconnected) => break,
            Ok(Command::Start(path, reply)) => {
                let result = WavWriter::create(&path, rate, rec_ch as u16, settings.kind, true);
                match result {
                    Ok(w) => {
                        writer = Some(w);
                        markers.clear();
                        shared.recorded.store(0, Ordering::Relaxed);
                        shared.paused.store(false, Ordering::Relaxed);
                        shared.recording.store(true, Ordering::Relaxed);
                        shared.live.lock().unwrap().clear();
                        let _ = reply.send(Ok(()));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e.context("Couldn't create the recording")));
                    }
                }
            }
            Ok(Command::Pause(pause)) => {
                let was = shared.paused.swap(pause, Ordering::Relaxed);
                // Mark where a pause joined the take, so it can be found later.
                if was && !pause {
                    if let Some(w) = &writer {
                        if w.frames() > 0 {
                            markers.push(Marker { frame: w.frames(), label: "Resumed".into() });
                        }
                    }
                }
            }
            Ok(Command::Marker) => {
                if let Some(w) = &writer {
                    let n = markers.iter().filter(|m| m.label.starts_with("Marker")).count() + 1;
                    markers.push(Marker { frame: w.frames(), label: format!("Marker {n}") });
                }
            }
            Ok(Command::Stop(reply)) => {
                // Write what is still in the ring first.
                drain(&mut consumer, &mut raw);
                fold(&raw, dev_ch, rec_ch, &mut folded);
                if let Some(mut w) = writer.take() {
                    if !shared.paused.load(Ordering::Relaxed) && !folded.is_empty() {
                        let _ = w.write(&folded);
                    }
                    let frames = w.frames();
                    let result = w.finish(&markers).map(|path| Take { path, frames, markers: markers.clone() });
                    let _ = reply.send(result);
                }
                shared.recording.store(false, Ordering::Relaxed);
                shared.paused.store(false, Ordering::Relaxed);
                continue;
            }
            Ok(Command::Monitor(on)) => {
                if on && monitor.is_none() {
                    match open_monitor(rate, dev_ch) {
                        Ok((stream, p)) => {
                            *monitor_in.lock().unwrap() = Some(p);
                            monitor = Some(stream);
                            shared.monitor_on.store(true, Ordering::Relaxed);
                        }
                        Err(e) => shared.fail(e.to_string()),
                    }
                } else if !on {
                    shared.monitor_on.store(false, Ordering::Relaxed);
                    monitor = None;
                    *monitor_in.lock().unwrap() = None;
                }
            }
            Err(flume::RecvTimeoutError::Timeout) => {}
        }

        drain(&mut consumer, &mut raw);
        if raw.is_empty() {
            continue;
        }
        fold(&raw, dev_ch, rec_ch, &mut folded);

        // Meters.
        let mut peaks = [0f32; 2];
        for frame in folded.chunks_exact(rec_ch) {
            for (c, &s) in frame.iter().enumerate() {
                let a = s.abs();
                peaks[c] = peaks[c].max(a);
                rms_acc.0[c] += s * s;
            }
            rms_acc.1 += 1;
            if rms_acc.1 == live_frames {
                for c in 0..rec_ch {
                    shared.rms[c].store((rms_acc.0[c] / live_frames as f32).sqrt().to_bits(), Ordering::Relaxed);
                }
                rms_acc = ([0.0; 2], 0);
            }
        }
        for c in 0..rec_ch {
            let _ = shared.peak[c].try_update(Ordering::Relaxed, Ordering::Relaxed, |old| {
                Some(f32::from_bits(old).max(peaks[c]).to_bits())
            });
            if peaks[c] >= 0.999 {
                shared.clipped.store(true, Ordering::Relaxed);
            }
        }
        if rec_ch == 1 {
            shared.peak[1].store(shared.peak[0].load(Ordering::Relaxed), Ordering::Relaxed);
            shared.rms[1].store(shared.rms[0].load(Ordering::Relaxed), Ordering::Relaxed);
        }

        // The take.
        if let Some(w) = &mut writer {
            if !shared.paused.load(Ordering::Relaxed) {
                if let Err(e) = w.write(&folded) {
                    shared.fail(format!("Couldn't write the recording: {e}"));
                }
                shared.recorded.store(w.frames(), Ordering::Relaxed);
                let mut live = shared.live.lock().unwrap();
                for frame in folded.chunks_exact(rec_ch) {
                    live_acc.1 = frame.iter().fold(live_acc.1, |m, s| m.max(s.abs()));
                    live_acc.0 += 1;
                    if live_acc.0 == live_frames {
                        live.push(live_acc.1);
                        live_acc = (0, 0.0);
                    }
                }
            }
        }
    }

    // Closing mid-take (the window closed): keep what was recorded.
    if let Some(w) = writer.take() {
        let _ = w.finish(&markers);
    }
    drop(monitor);
    drop(stream);
}

fn drain(consumer: &mut rtrb::Consumer<f32>, raw: &mut Vec<f32>) {
    raw.clear();
    let n = consumer.slots();
    if let Ok(chunk) = consumer.read_chunk(n) {
        let (a, b) = chunk.as_slices();
        raw.extend_from_slice(a);
        raw.extend_from_slice(b);
        chunk.commit_all();
    }
}

/// Folds the device's channels into the recorded ones: mono averages them
/// all; stereo takes the first two (or doubles a mono device).
fn fold(raw: &[f32], dev_ch: usize, rec_ch: usize, out: &mut Vec<f32>) {
    out.clear();
    if dev_ch == rec_ch {
        out.extend_from_slice(raw);
        return;
    }
    for frame in raw.chunks_exact(dev_ch) {
        if rec_ch == 1 {
            out.push(frame.iter().sum::<f32>() / dev_ch as f32);
        } else {
            out.push(frame[0]);
            out.push(if dev_ch > 1 { frame[1] } else { frame[0] });
        }
    }
}

/// Monitoring: the input played back on the default output, at the input's
/// rate (no resampling, so no extra delay). Returns the stream and the
/// producer the input callback feeds.
fn open_monitor(rate: u32, in_ch: usize) -> Result<(cpal::Stream, rtrb::Producer<f32>)> {
    let device = devices::default_output().ok_or_else(|| anyhow!("There's no output to monitor on"))?;
    let ranges: Vec<_> = device.supported_output_configs().map(|r| r.collect()).unwrap_or_default();
    let range = ranges
        .into_iter()
        .filter(|r| r.contains_rate(rate) && r.sample_format() == SampleFormat::F32)
        .min_by_key(|r| r.channels())
        .ok_or_else(|| anyhow!("Monitoring needs the output to run at the input's rate"))?;
    let out_ch = range.channels() as usize;
    let mut config = range.with_sample_rate(rate).config();
    config.buffer_size = cpal::BufferSize::Default;

    let (producer, mut consumer) = rtrb::RingBuffer::<f32>::new((rate as f32 * MONITOR_SECONDS) as usize * in_ch);
    let max_buffered = (rate as f32 * MONITOR_MAX_LATENCY) as usize * in_ch;
    let callback = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
        // Drop what has built up past the latency limit.
        let extra = consumer.slots().saturating_sub(max_buffered);
        let extra = extra - extra % in_ch;
        if extra > 0 {
            if let Ok(c) = consumer.read_chunk(extra) {
                c.commit_all();
            }
        }
        for frame in out.chunks_exact_mut(out_ch) {
            if consumer.slots() < in_ch {
                frame.fill(0.0);
                continue;
            }
            let mut input = [0f32; 8];
            for s in input.iter_mut().take(in_ch.min(8)) {
                *s = consumer.pop().unwrap_or(0.0);
            }
            for _ in 8..in_ch {
                let _ = consumer.pop();
            }
            for (c, o) in frame.iter_mut().enumerate() {
                *o = if in_ch == 1 { input[0] } else { input[c.min(in_ch - 1).min(7)] };
            }
        }
    };
    let stream = device
        .build_output_stream::<f32, _, _>(config, callback, |_| {}, None)
        .map_err(|e| anyhow!("Couldn't open the output for monitoring: {e}"))?;
    stream.play().map_err(|e| anyhow!("Couldn't start monitoring: {e}"))?;
    Ok((stream, producer))
}

#[cfg(test)]
mod tests {
    #[test]
    fn folds_channels() {
        let mut out = Vec::new();
        super::fold(&[0.2, 0.4, 0.6, 0.8], 2, 1, &mut out);
        assert!((out[0] - 0.3).abs() < 1e-6 && (out[1] - 0.7).abs() < 1e-6);
        super::fold(&[0.5, 0.25], 1, 2, &mut out);
        assert_eq!(out, vec![0.5, 0.5, 0.25, 0.25]);
        super::fold(&[0.1, 0.2, 0.3, 0.4, 0.5, 0.6], 3, 2, &mut out);
        assert_eq!(out, vec![0.1, 0.2, 0.4, 0.5]);
    }
}
