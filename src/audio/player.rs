//! Playback of a recording on the default output.
//!
//! A worker thread renders ahead into a short ring (converted to the
//! device's rate and channels); the output callback takes from it and
//! publishes where it is. Seeking swaps in a fresh ring, so nothing stale
//! plays after a jump.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, StreamTrait};

use super::devices;
use super::resample::Resampler;
use super::source::Source;

/// How far ahead playback reads: short, so a seek is heard at once, long
/// enough to ride out a busy moment.
const AHEAD_SECONDS: f32 = 0.25;

struct Feed {
    consumer: rtrb::Consumer<f32>,
    /// The frame the feed started at, and device frames played since.
    base: u64,
    played: u64,
}

#[derive(Default)]
pub struct Shared {
    /// The frame being heard.
    pub position: AtomicU64,
    pub playing: AtomicBool,
    /// Set when playback reached the end; the UI clears it.
    pub ended: AtomicBool,
    pub error: Mutex<Option<String>>,
    feed: Mutex<Option<Feed>>,
}

enum Command {
    Play { source: Arc<Source>, from: u64 },
    Pause,
    Close,
}

pub struct Player {
    pub shared: Arc<Shared>,
    tx: flume::Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    pub fn new() -> Self {
        let shared = Arc::new(Shared::default());
        let (tx, rx) = flume::unbounded();
        let worker_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("hush-playback".into())
            .spawn(move || worker(worker_shared, rx))
            .ok();
        Self { shared, tx, thread }
    }

    /// Plays from frame `from` (also how to seek while playing).
    pub fn play(&self, source: Arc<Source>, from: u64) {
        self.shared.position.store(from, Ordering::Relaxed);
        self.shared.playing.store(true, Ordering::Relaxed);
        self.shared.ended.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Command::Play { source, from });
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Command::Pause);
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn position(&self) -> u64 {
        self.shared.position.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Close);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Output {
    stream: cpal::Stream,
    rate: u32,
    channels: usize,
}

fn open_output(shared: &Arc<Shared>) -> Result<Output> {
    let device = devices::default_output().ok_or_else(|| anyhow!("There's no output to play on"))?;
    let default = device.default_output_config().map_err(|e| anyhow!("The output has no usable format: {e}"))?;
    // Ask for f32 at the device's own rate; most devices offer it.
    let rate = default.sample_rate();
    let range = device
        .supported_output_configs()
        .map_err(|e| anyhow!("{e}"))?
        .filter(|r| r.sample_format() == cpal::SampleFormat::F32 && r.contains_rate(rate))
        .max_by_key(|r| (r.channels() == default.channels(), std::cmp::Reverse(r.channels())))
        .ok_or_else(|| anyhow!("The output doesn't take 32-bit float audio"))?;
    let channels = range.channels() as usize;
    let mut config = range.with_sample_rate(rate).config();
    config.buffer_size = cpal::BufferSize::Default;

    let cb = shared.clone();
    let callback = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
        let Ok(mut slot) = cb.feed.try_lock() else {
            out.fill(0.0);
            return;
        };
        let Some(feed) = slot.as_mut() else {
            out.fill(0.0);
            return;
        };
        let n = out.len().min(feed.consumer.slots());
        let n = n - n % channels;
        if let Ok(chunk) = feed.consumer.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            out[..a.len()].copy_from_slice(a);
            out[a.len()..a.len() + b.len()].copy_from_slice(b);
            chunk.commit_all();
        }
        out[n..].fill(0.0);
        feed.played += (n / channels) as u64;
    };
    let err = shared.clone();
    let stream = device
        .build_output_stream::<f32, _, _>(
            config,
            callback,
            move |e| {
                if super::devices::fatal(&e) {
                    *err.error.lock().unwrap() = Some(format!("Playback stopped: {e}"));
                }
            },
            None,
        )
        .map_err(|e| anyhow!("Couldn't open the output: {e}"))?;
    Ok(Output { stream, rate, channels })
}

fn worker(shared: Arc<Shared>, rx: flume::Receiver<Command>) {
    let mut output: Option<Output> = None;
    let mut render: Option<(Reader, Option<Resampler>, rtrb::Producer<f32>)> = None;
    let mut src_buf = Vec::new();
    let mut dev_buf = Vec::new();
    let mut pending: Vec<f32> = Vec::new();
    let mut ratio = 1.0f64;
    let mut src_ch = 1usize;

    loop {
        let wait = if render.is_some() { Duration::from_millis(5) } else { Duration::from_millis(200) };
        match rx.recv_timeout(wait) {
            Ok(Command::Close) | Err(flume::RecvTimeoutError::Disconnected) => break,
            Ok(Command::Play { source, from }) => {
                if output.is_none() {
                    match open_output(&shared) {
                        Ok(o) => output = Some(o),
                        Err(e) => {
                            *shared.error.lock().unwrap() = Some(e.to_string());
                            shared.playing.store(false, Ordering::Relaxed);
                            continue;
                        }
                    }
                }
                let out = output.as_ref().unwrap();
                src_ch = source.channels();
                ratio = source.rate() as f64 / out.rate as f64;
                let resampler = (source.rate() != out.rate).then(|| Resampler::new(source.rate(), out.rate, src_ch));
                let (producer, consumer) =
                    rtrb::RingBuffer::<f32>::new((out.rate as f32 * AHEAD_SECONDS) as usize * out.channels);
                *shared.feed.lock().unwrap() = Some(Feed { consumer, base: from, played: 0 });
                pending.clear();
                render = Some((Reader { pos: from.min(source.frames()), source }, resampler, producer));
                let _ = out.stream.play();
            }
            Ok(Command::Pause) => {
                if let Some(o) = &output {
                    let _ = o.stream.pause();
                }
                // Keep the place; the next Play starts from it with a fresh feed.
                render = None;
                *shared.feed.lock().unwrap() = None;
            }
            Err(flume::RecvTimeoutError::Timeout) => {}
        }

        let (Some(out), Some((reader, resampler, producer))) = (&output, &mut render) else { continue };
        // Publish the position from what the callback has played.
        if let Ok(slot) = shared.feed.lock() {
            if let Some(feed) = slot.as_ref() {
                let at = feed.base + (feed.played as f64 * ratio) as u64;
                shared.position.store(at.min(reader.len()), Ordering::Relaxed);
            }
        }
        // Top up the ring.
        let mut finished = false;
        while producer.slots() > 0 {
            if pending.is_empty() {
                src_buf.clear();
                let n = reader.read(2048, &mut src_buf);
                dev_buf.clear();
                if n == 0 {
                    if let Some(r) = resampler {
                        r.finish(&mut dev_buf);
                    }
                    finished = true;
                } else {
                    match resampler {
                        Some(r) => r.process(&src_buf, &mut dev_buf),
                        None => std::mem::swap(&mut dev_buf, &mut src_buf),
                    }
                }
                map_channels(&dev_buf, src_ch, out.channels, &mut pending);
                if pending.is_empty() {
                    break;
                }
            }
            let n = pending.len().min(producer.slots());
            if let Ok(chunk) = producer.write_chunk_uninit(n) {
                chunk.fill_from_iter(pending.drain(..n));
            }
        }
        // At the end, once the ring has played out.
        if finished && pending.is_empty() && producer.slots() == producer.buffer().capacity() {
            shared.position.store(reader.len(), Ordering::Relaxed);
            shared.playing.store(false, Ordering::Relaxed);
            shared.ended.store(true, Ordering::Relaxed);
            let _ = out.stream.pause();
            render = None;
            *shared.feed.lock().unwrap() = None;
        } else if finished {
            // Wait for the ring to empty without rendering more.
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Reads the recording onward from where playback is.
struct Reader {
    source: Arc<Source>,
    pos: u64,
}

impl Reader {
    fn len(&self) -> u64 {
        self.source.frames()
    }

    /// Appends up to `max` interleaved frames to `out`; 0 at the end.
    fn read(&mut self, max: usize, out: &mut Vec<f32>) -> usize {
        let n = self.source.read(self.pos, max, out);
        self.pos += n as u64;
        n
    }
}

/// Spreads `ch_in` channels over `ch_out`: mono to every output, stereo to
/// the first two (and silence on any others), more down to the outputs.
fn map_channels(input: &[f32], ch_in: usize, ch_out: usize, out: &mut Vec<f32>) {
    if ch_in == ch_out {
        out.extend_from_slice(input);
        return;
    }
    for frame in input.chunks_exact(ch_in) {
        for c in 0..ch_out {
            out.push(if ch_in == 1 {
                frame[0]
            } else if ch_out == 1 {
                frame.iter().sum::<f32>() / ch_in as f32
            } else if c < ch_in {
                frame[c]
            } else {
                0.0
            });
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn maps_channels() {
        let mut out = Vec::new();
        super::map_channels(&[0.5, 0.25], 1, 2, &mut out);
        assert_eq!(out, vec![0.5, 0.5, 0.25, 0.25]);
        out.clear();
        super::map_channels(&[0.5, 0.25], 2, 4, &mut out);
        assert_eq!(out, vec![0.5, 0.25, 0.0, 0.0]);
    }
}
