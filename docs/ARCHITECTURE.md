# Architecture

How Hush is put together, and what keeps it light and quick. Hush follows the
house architecture shared with [Still](https://github.com/vyeos/still),
[Reel](https://github.com/vyeos/reel) and [Leaf](https://github.com/vyeos/leaf):
plain GPUI, an engine with no UI behind a small API, the UI split by region,
nothing slow on the UI thread. This copy describes what is Hush's own.

Hush is a recorder, not an editor: it records, plays back and keeps the
recordings in order. Cutting and polishing belong in an audio or video
editor.

## Hush at a glance

| | |
| --- | --- |
| Engine | `src/audio`: cpal for devices, the rest pure Rust |
| Engine runs on | cpal's audio callbacks (never blocking), one worker thread per open input, one per playback, and GPUI's background executor for everything else |
| Work per file | Map the WAV; summarise it once into a peak overview |
| What reaches the GPU | Quads: a column per pixel of waveform, worked out only when the zoom, scroll or width changes |
| UI library | Plain GPUI 0.2.2 |
| Code layout | `audio/` engine, `viewer/` by concern, `ui/` by region (as Still) |

## Code layout

```text
src/
  main.rs           window, fonts, keys, "Open with" paths
  audio/            the engine: no UI, all of it testable without a window
    wav.rs          WAV read and write, crash-safe takes
    source.rs       a WAV mapped into memory, read as f32
    analysis.rs     the waveform overview, one pass
    resample.rs     windowed-sinc rate conversion, streaming
    player.rs       playback of the open recording
    devices.rs      inputs and outputs
    recorder.rs     the open input: meter, monitoring, takes
    gain/           the device's own input level, per system
    library.rs      the recordings folder: list, search, names, rename, trash
  viewer/           Studio, the window's state, one file per concern
    record.rs       input, meter, level, monitoring, takes
    files.rs        opening, the recordings list, recovery
    playback.rs     playing, seeking, zoom and scroll, pointing at the waveform
    chrome.rs       messages, panels, menus, Escape, closing
    keys.rs         actions, bindings, the shortcut list
  ui/               drawing, one file per region, plus widgets
  prefs.rs          Hush's settings, and their section in the Settings panel
  family/           shared with the other apps: themes, updates, Settings panel
```

## Recording

```text
device ──callback──▶ ring (2 s) ──▶ worker ──▶ WAV on disk (header each 1 s, sync each 5 s)
          │                           ├──▶ meters, live peaks (Shared, atomics)
          └──▶ monitor ring (0.5 s) ──▶ output callback (headphones)
UI timer (33 ms, only while something is live) ◀── reads Shared
```

- **The audio callback** converts the device's samples to `f32`, applies the
  software gain if that's in use, and pushes into a lock-free ring (`rtrb`).
  It never allocates, locks or waits.
- **The worker** drains the ring every 10 ms: it folds the channels into the
  one or two recorded, updates the meters, keeps the live peaks and writes
  the take. Commands (start, pause, stop) arrive on a channel.
- **The take is safe on disk as it records.** The WAV header is brought up
  to date every second and the file synced every five. A small
  `.<name>.recording` file sits beside it until the take ends; if Hush stops
  before that, the next start repairs the header from the file's length.
- **The input opens only when needed:** for a take or the Input panel.
  Closing the panel with nothing recording closes the device, so the
  system's microphone indicator goes off and no thread runs.
- The free space on the drive is checked every five seconds, not per frame,
  for the time-left counter.

## The input level

`audio/gain/` sets the device's own gain, the slider in the system's sound
settings, so a loud voice is turned down *before* the converter clips it:

- **Windows:** the capture endpoint's `IAudioEndpointVolume`.
- **macOS:** the device's input volume in CoreAudio (a main control, or one
  per channel).
- **Linux:** the PulseAudio or PipeWire source's volume, through `pactl`.

A device with no control (many USB interfaces have a knob instead) falls
back to a software gain of ±24 dB, applied in the callback, and the panel
says which is in use. Gain calls can block for a moment, so they run in the
background; dragging the slider coalesces (one call in flight, the latest
value queued), so the system is never flooded.

## Opening and drawing

- **WAV only.** Hush lists and opens the WAV files it records (and any other
  WAV handed to it through "Open with").
- **Mapped, never read.** A WAV is mapped (`memmap2`) and read as `f32` on
  demand; the system pages in what playback or drawing touches and lets it
  go again.
- **One pass on open** builds the overview: lowest and highest sample per
  256 frames, then halving levels, as Still's textures.
- **The waveform is painted,** not laid out: a canvas with a quad per pixel
  column. The columns come from the coarsest overview level that still has a
  block per pixel or, zoomed in past the overview's 256-frame blocks, from
  the samples on screen joined by straight lines (so the wave never shows as
  steps). They are cached (`WaveCache`) by the zoom, scroll and width; the
  playhead moving costs one quad.
- **Playback** reads the mapped file straight through, resampled to the
  output device's rate when the two differ, into a short ring ahead of the
  output callback.

## Memory bounds

What Hush holds, by design, whatever the recording's length:

| What | Bound |
| --- | --- |
| The open recording's samples | None held: mapped, paged in by the system |
| Overview | About 4 bytes per 256 frames, twice over for the levels: ~5.4 MB an hour at 48 kHz |
| Recording ring / monitor ring | 2 s / 0.5 s of audio |
| Live waveform while recording | The last minute, a peak per 10 ms: 6,000 values |
| Playback | A 0.25 s ring ahead of the output |

And for speed:

- **Nothing slow on the UI thread:** analysis, listing the folder, device
  listing and gain calls all run in the background, each in a task kept in a
  field, with a generation number so a result that arrives late for something
  no longer shown is dropped.
- **One timer, only while needed.** A 33 ms tick drives the meter, the live
  waveform and the playhead, and stops as soon as none of them is running.
  An idle Hush draws nothing.
- **Release builds** use thin LTO, one codegen unit, `panic = "abort"` and a
  stripped binary; dependencies build at `-O2` even in debug, so playback and
  the meter run smoothly.

## Keys

Bindings live in two contexts (as in Leaf): `Studio` on the window root for
Ctrl and function keys, `Stage` on the focused stage for single letters.
Text boxes sit outside `Stage`, so typing an "r" in the search never starts
a recording.

## Shared code: `src/family`

Themes, updates and the Settings panel are the same in Still, Reel, Leaf and
Hush, in a folder copied (not linked) between the repositories. Change it in
one app and copy it to the others. Hush's own settings (recordings folder,
naming) are a section it hands the panel (`Settings::set_app_section`),
stored in `hush-settings.txt` in the shared folder.

## Testing

`cargo test --bins` runs without a window or a device: WAV writing and crash
repair, the overview against the samples, reading the mapped
file, playback reading, resampling, the recordings list and naming, and the
shared theme and update code. What tests can't cover (devices, gain on each
system, the feel of dragging) gets tried in the app before a release.

## Later

Left out on purpose (see the README): editing of any kind, a pre-roll
buffer, recording system audio, voice-activated start, a global hotkey, and
dragging recordings out of the list (GPUI 0.2 can't start a drag to other
apps). The recorder's worker already keeps the incoming audio flowing while
nothing is written, which is where a pre-roll ring and voice-activated start
would sit.
