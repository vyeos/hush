<p align="center"><img src="assets/brand/logo.svg" width="96" alt="Hush logo"></p>

# Hush

A minimal, fast voice recorder for the desktop, written in Rust with
[GPUI](https://gpui.rs). Record from the microphone you choose, take the
silences out, and keep what was said. Runs on Windows, macOS and Linux.

## Features

| Feature | Details |
| --- | --- |
| Record | `R` starts and stops a take, `Space` pauses it, `M` drops a marker. The take is drawn as it comes in, with its length and the disk time left. Takes are written to disk as they record, so a crash or power cut loses only the last moments; Hush repairs the file the next time it starts |
| Input | Choose the microphone, sample rate (16–96 kHz), mono or stereo, and 16-bit, 24-bit or 32-bit float. A stop timer ends a take after 15, 30, 60 or 120 minutes |
| Test the input | The Input panel (`Ctrl I`) shows a live meter (peak, average and a held peak, in dBFS) and a clip light, with monitoring through headphones |
| Input level | The slider moves the device's own level, the one in the system's sound settings, so a loud voice is turned down before it clips. Devices without one get Hush's software gain, and the panel says so. **Auto-set** listens for five seconds of speech and sets the level for you |
| Remove silences | `S` shades every silence quieter than −50 to −35 dB and longer than 0.5 to 3 s, and shows how much it would cut. Keep 0.1 to 0.5 s each side so speech doesn't run together. `Enter` removes them |
| Edit | Drag to select; `Del` cuts, `K` keeps only the selection, `I` / `O` fade in and out. Cuts are joined with a short crossfade so they never click. Undo and redo everything |
| Clean up | Cut low rumble (80 Hz high-pass), reduce background noise (RNNoise), and even out loudness for podcasts (−16 LUFS) or streaming (−14 LUFS) |
| Markers | Saved as standard WAV cue points, so other audio apps see them. Click one to jump to it, right-click to remove it |
| Transcript | Speech to text on your computer with whisper.cpp; nothing leaves it. The model (English fast, English accurate, or any language) downloads once, when you first ask. Click a word to play from it; the word playing is highlighted; words you've cut are struck through. `Ctrl F` searches it |
| Recordings | A list of everything in your recordings folder (`Ctrl L`), newest first, searchable by name and by what was said. Rename, show in the folder, or move to the trash. New takes are named by date ("2026-12-05 14.32" or "Dec 5 14.32") or numbered |
| Open | WAV, MP3, FLAC, Ogg Vorbis, M4A and AAC: drop one on the window, `Ctrl O`, `hush memo.wav`, or Open with |
| Save and export | Edits never touch the file until you save: **Save** (`Ctrl S`) writes them over it, **Save a copy** (`Ctrl Shift S`) beside it. **Export** (`Ctrl E`) writes WAV (16 or 24-bit), FLAC, MP3 or Opus, at any rate, mono or stereo |
| Themes | Charcoal, Midnight, Graphite or the light Paper, in any accent, for every app or just this one (`Ctrl ,`). A saved theme shows up in Still, Reel, Leaf and Hush |
| Updates | Looks for a new release when it starts and every six hours, downloads it in the background, and installs it when you click **Update** in the title bar. Can be turned off in Settings |

## Shortcuts

On macOS, Ctrl is ⌘. Full screen, zoom and the shortcuts panel use the same
keys as Still, Reel and Leaf.

| Key | Action |
| --- | --- |
| `R` | Record / stop |
| `Space` | Play / pause, or pause / resume a take |
| `M` | Add a marker |
| `Ctrl I` | Input: device, level, meter, format |
| `←` `→` / `Shift ←` `Shift →` | Back / forward 5 s / 1 s |
| `Home` / `End` | Start / end |
| `Ctrl A` | Select all |
| `Del` | Cut the selection |
| `K` | Keep only the selection |
| `I` / `O` | Fade in / out (the selection, or from the playhead) |
| `S`, then `Enter` | Remove silences |
| `Ctrl Z` / `Ctrl Shift Z` | Undo / redo |
| `Ctrl O` | Open a recording |
| `Ctrl S` / `Ctrl Shift S` | Save the edits / save a copy |
| `Ctrl E` | Export |
| `Ctrl L` / `Ctrl T` | Recordings list / transcript |
| `Ctrl F` | Search the transcript |
| `Ctrl =` `Ctrl -` / `Ctrl` wheel | Zoom in / out |
| `Ctrl 0` | Fit the whole recording |
| `F` / `F11` | Full screen (`Esc` leaves it) |
| `?` | All shortcuts |

## Light and quick

Hush never holds a recording in memory. The file is mapped and the system
pages in only what playing, drawing or exporting touches; what Hush keeps is
an overview of about 7 MB per hour of audio. Edits are a short list of what
to keep, so cutting an hour-long recording is instant and undo is free.
Exports and transcription stream in blocks. The input is opened only while
you record, test it or set its level, and the screen redraws only while
something moves.

## Install

Download the installer for your system from the
[latest release](https://github.com/vyeos/hush/releases/latest):

| System | Download | |
| --- | --- | --- |
| Windows (x64) | [hush-windows-x64-setup.exe](https://github.com/vyeos/hush/releases/latest/download/hush-windows-x64-setup.exe) | Run it. No admin rights needed. |
| macOS (Apple Silicon and Intel) | [hush-macos.dmg](https://github.com/vyeos/hush/releases/latest/download/hush-macos.dmg) | Open it and drag Hush to Applications. |
| Ubuntu, Debian | [hush-linux-x64.deb](https://github.com/vyeos/hush/releases/latest/download/hush-linux-x64.deb) | `sudo apt install ./hush-linux-x64.deb` |
| Fedora, openSUSE | [hush-linux-x64.rpm](https://github.com/vyeos/hush/releases/latest/download/hush-linux-x64.rpm) | `sudo dnf install ./hush-linux-x64.rpm` |

Or from a terminal (run again to update):

```powershell
irm https://raw.githubusercontent.com/vyeos/hush/main/scripts/install.ps1 | iex
```

```sh
curl -fsSL https://raw.githubusercontent.com/vyeos/hush/main/scripts/install.sh | sh
```

The macOS app isn't notarized, so the first time, open **System Settings →
Privacy & Security** and click **Open Anyway** next to Hush (the terminal
install skips this). macOS then asks once whether Hush may use the
microphone.

## Build

```sh
cargo run --release -- path/to/memo.wav
```

Hush builds whisper.cpp, LAME and Opus from source, so it needs CMake and
libclang as well as Rust; [BUILDING.md](BUILDING.md) has the steps for each
system.

## Later

Kept out of the first version on purpose, and planned:

- **Pre-roll buffer:** keep the last few seconds before `R` is pressed, so
  the first word is never lost.
- **System audio:** record what the computer plays (a call, a video) as
  well as, or instead of, the microphone.
- **Voice-activated start:** begin a take when someone starts speaking, and
  pause it in long silences.
- **Global hotkey:** start and stop recording while Hush is in the
  background.
- **Dragging a recording out** of the list into another app. GPUI 0.2 can
  take files dropped in but not drag them out, so for now **Show in folder**
  opens the file's folder with it selected.

## Status

Windows is the platform Hush is developed and tested on. The macOS and Linux
builds run in CI but haven't had much real-world use yet; issues welcome.

[DESIGN.md](docs/DESIGN.md) has the design rules,
[ARCHITECTURE.md](docs/ARCHITECTURE.md) how the code is laid out and what
keeps it light, and [RELEASE.md](docs/RELEASE.md) how releases are built.
Hush shares its design with [Still](https://github.com/vyeos/still),
[Reel](https://github.com/vyeos/reel) and [Leaf](https://github.com/vyeos/leaf).

Hush is MIT licensed, and its icons are its own. It bundles
[Barlow Semi Condensed](https://github.com/jpt/barlow) and
[Azeret Mono](https://github.com/displaay/azeret), both under the SIL Open Font
License (see `assets/fonts`). It builds in [whisper.cpp](https://github.com/ggml-org/whisper.cpp)
(MIT), [LAME](https://lame.sourceforge.io) (LGPL) and
[Opus](https://opus-codec.org) (BSD); speech models are downloaded from the
whisper.cpp project on request.
