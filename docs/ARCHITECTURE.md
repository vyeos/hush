# Architecture

How Hush is put together, and what keeps it light and quick. Hush follows the
house architecture shared with [Still](https://github.com/vyeos/still),
[Reel](https://github.com/vyeos/reel) and [Leaf](https://github.com/vyeos/leaf):
plain GPUI, an engine with no UI behind a small API, the UI split by region,
nothing slow on the UI thread. This copy describes what is Hush's own.

## Hush at a glance

| | |
| --- | --- |
| Engine | `src/audio`: cpal for devices, symphonia to decode, whisper.cpp to transcribe, the rest pure Rust |
| Engine runs on | cpal's audio callbacks (never blocking), one worker thread per open input, one per playback, and GPUI's background executor for everything else |
| Work per file | Map the WAV; summarise it once into a peak overview and a loudness envelope |
| What reaches the GPU | Quads: a column per pixel of waveform, worked out only when the edit, zoom or width changes |
| UI library | Plain GPUI 0.2.2 |
| Code layout | `audio/` engine, `viewer/` by concern, `ui/` by region (as Still) |

## Code layout

```text
src/
  main.rs           window, fonts, keys, "Open with" paths
  audio/            the engine: no UI, all of it testable without a window
    wav.rs          WAV read and write, crash-safe takes, markers as cue points
    source.rs       a WAV mapped into memory, read as f32
    decode.rs       other formats, decoded once into a cached WAV
    analysis.rs     the waveform overview and loudness envelope, one pass
    edit.rs         the edit list: kept stretches, fades, effects; two clocks
    silence.rs      finding silences in the envelope
    render.rs       the source through the edits and effects
    dsp.rs          high-pass, RNNoise, loudness (EBU R128)
    resample.rs     windowed-sinc rate conversion, streaming
    export.rs       WAV, FLAC, MP3, Opus, streamed, written to .part then renamed
    player.rs       playback through the edits
    devices.rs      inputs and outputs
    recorder.rs     the open input: meter, monitoring, takes
    gain/           the device's own input level, per system
    transcribe.rs   whisper.cpp, the model download, transcripts on disk
    library.rs      the recordings folder: list, search, names, rename, trash
  viewer/           Studio, the window's state, one file per concern
    record.rs       input, meter, level, auto-level, takes
    files.rs        opening, the recordings list, recovery
    edits.rs        selection, cuts, fades, silences, effects, undo, save, export
    playback.rs     playing, seeking, zoom and scroll, pointing at the waveform
    transcript.rs   transcribing, jumping to a word
    chrome.rs       messages, panels, menus, full screen, Escape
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
  the take. Commands (start, pause, marker, stop) arrive on a channel.
- **The take is safe on disk as it records.** The WAV header is brought up
  to date every second and the file synced every five. A small
  `.<name>.recording` file sits beside it until the take ends; if Hush stops
  before that, the next start repairs the header from the file's length.
- **The input opens only when needed:** for a take, the Input panel, or
  auto-level. Closing the panel with nothing recording closes the device, so
  the system's microphone indicator goes off and no thread runs.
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
value queued), so the system is never flooded. **Auto-set** listens for five
seconds and moves the level so speech peaks near −12 dBFS.

## Opening and drawing

- **Mapped, never read.** A WAV is mapped (`memmap2`) and read as `f32` on
  demand; the system pages in what playback, drawing or export touches and
  lets it go again. Other formats are decoded once, in the background, into
  a float WAV in the cache (at most 2 GB, least recently opened dropped
  first), then opened the same way.
- **One pass on open** builds the overview (lowest and highest sample per
  256 frames, then halving levels, as Still's textures) and the loudness
  envelope (RMS per 10 ms) that silence detection reads.
- **The waveform is painted,** not laid out: a canvas with a quad per pixel
  column. The columns come from the coarsest overview level that still has a
  block per pixel, walked through the edit list with fade gains, and are
  cached (`WaveCache`) by the edit, zoom, scroll and width; the playhead
  moving costs one quad.
- **The transcript list is virtual** (`gpui::list`): only the paragraphs on
  screen are laid out, so an hour's transcript costs what a minute's does.

## Edits

- **The file is never touched until it's saved.** `Edits` lists the kept
  stretches of the source in order, the fades and the effects: a few
  hundred bytes for any length. Undo and redo are copies of that list (the
  last 200 kept).
- **Two clocks.** Source frames count through the file as recorded; timeline
  frames through what's kept. Markers, fades, silences and transcripts are
  in source frames, so cutting something earlier never moves them.
- **Silence removal** reads the envelope, not the samples, so changing a
  setting re-shades the waveform at once, even for an hour.
- **One renderer.** Playback, export, loudness measurement and transcription
  all read through `Renderer`, so they hear the same thing: kept stretches,
  fades, a 5 ms dip at each join so cuts never click, then the effects.
- **Saving** renders to `<name>.part` beside the file, closes the mapping
  (Windows can't replace a mapped file), renames it over the original with
  retries, and reopens. A failed or cancelled save leaves the original as it
  was.

## Memory bounds

What Hush holds, by design, whatever the recording's length:

| What | Bound |
| --- | --- |
| The open recording's samples | None held: mapped, paged in by the system |
| Overview | About 4 bytes per 256 frames, twice over for the levels: ~5.4 MB an hour at 48 kHz |
| Loudness envelope | 4 bytes per 10 ms: 1.4 MB an hour |
| Edit list, undo history | A few hundred bytes each, 200 steps |
| Recording ring / monitor ring | 2 s / 0.5 s of audio |
| Live waveform while recording | The last minute, a peak per 10 ms: 6,000 values |
| Playback | A 0.25 s ring ahead of the output |
| Export | Blocks of 4,096 frames through the effects and encoder |
| Transcription | Five minutes of 16 kHz audio at a time (19 MB), split at a quiet moment; the model is loaded for the run and freed after |
| Decoded-file cache | On disk, at most 2 GB |

And for speed:

- **Nothing slow on the UI thread:** decoding, analysis, listing the folder,
  device listing, gain calls, saving, export, loudness and transcription all
  run in the background, each in a task kept in a field, with a generation
  number so a result that arrives late for something no longer shown is
  dropped.
- **One timer, only while needed.** A 33 ms tick drives the meter, the live
  waveform, the playhead and progress lines, and stops as soon as none of
  them is running. An idle Hush draws nothing.
- **Release builds** use thin LTO, one codegen unit, `panic = "abort"` and a
  stripped binary; dependencies build at `-O2` even in debug, since decoders
  and DSP are painfully slow unoptimized.

## Keys

Bindings live in three contexts (as in Leaf): `Studio` on the window root
for Ctrl and function keys, `Stage` on the focused stage for single letters,
and `Dialog` in place of `Studio` while a dialog is up. Text boxes sit
outside `Stage`, so typing an "r" in the search never starts a recording.
`Silence` adds `Enter` to apply while silences are shown.

## Shared code: `src/family`

Themes, updates and the Settings panel are the same in Still, Reel, Leaf and
Hush, in a folder copied (not linked) between the repositories. Change it in
one app and copy it to the others. Hush's own settings (recordings folder,
naming, speech model) are a section it hands the panel
(`Settings::set_app_section`), stored in `hush-settings.txt` in the shared
folder.

## Testing

`cargo test --bins` runs without a window or a device: WAV writing and crash
repair, cue points, the overview against the samples, the edit list and its
two clocks, silence detection, rendering across joins and fades, resampling,
the effects, every export format read back through the decoder, the
recordings list and naming, and the shared theme and update code. What tests
can't cover (devices, gain on each system, the feel of dragging) gets tried
in the app before a release.

## Later

Left out of the first version on purpose (see the README): a pre-roll
buffer, recording system audio, voice-activated start, a global hotkey, and
dragging recordings out of the list (GPUI 0.2 can't start a drag to other
apps). The recorder's worker already keeps the incoming audio flowing while
nothing is written, which is where a pre-roll ring and voice-activated start
would sit.
