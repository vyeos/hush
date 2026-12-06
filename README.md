<p align="center"><img src="assets/brand/logo.svg" width="96" alt="Hush logo"></p>

# Hush

A plain, fast voice recorder for the desktop, written in Rust with
[GPUI](https://gpui.rs). Pick a microphone, check its level, press `R`. Hush
writes a WAV file and keeps it safe; edit it afterwards in the app you already
use (a video editor, Audacity). Runs on Windows, macOS and Linux.

## Features

| Feature | Details |
| --- | --- |
| Record | `R` starts and stops a take, `Space` pauses it. The take is drawn as it comes in, with its length and the disk time left. Takes are written to disk as they record, so a crash or power cut loses only the last moments; Hush repairs the file the next time it starts |
| Input | Choose the microphone, sample rate (16–96 kHz), mono or stereo, and 16-bit, 24-bit or 32-bit float. Changing the bit depth doesn't restart the input, and monitoring stays on when the rate, channels or microphone change |
| Test the input | The Input panel (`Ctrl I`) shows a live meter (peak, average and a held peak, in dBFS) and a clip light, with monitoring through headphones |
| Input level | The slider moves the device's own level, the one in the system's sound settings, so a loud voice is turned down before it clips. Devices without one get Hush's software gain, and the panel says so |
| Play | Click or drag on the waveform to move the playhead, `Space` to play. Zoom in close enough to see the wave itself |
| Recordings | A list of everything in your recordings folder (`Ctrl B`), newest first, searchable by name. Rename, show in the folder, or move to the trash. New takes are named by date ("2026-12-05 14.32" or "Dec 5 14.32") or numbered |
| Themes | Charcoal, Midnight, Graphite or the light Paper, in any accent, for every app or just this one (`Ctrl ,`). A saved theme shows up in Still, Reel, Leaf and Hush |
| Updates | Looks for a new release when it starts and every six hours, downloads it in the background, and installs it when you click **Update** in the title bar. Can be turned off in Settings |

## Shortcuts

On macOS, Ctrl is ⌘. Zoom, the sidebar and the shortcuts panel use the same
keys as Still, Reel and Leaf.

| Key | Action |
| --- | --- |
| `R` | Record / stop |
| `Space` | Play / pause, or pause / resume a take |
| `Ctrl I` | Input: device, level, meter, format |
| `←` `→` / `Shift ←` `Shift →` | Back / forward 5 s / 1 s |
| `Home` / `End` | Start / end |
| `Ctrl B` | Recordings list |
| `Ctrl =` `Ctrl -` / `Ctrl` wheel | Zoom in / out |
| `Ctrl 0` | Fit the whole recording |
| `F` / `F11` | Maximize the window / put it back |
| `?` | All shortcuts |

## Light and quick

Hush never holds a recording in memory. The file is mapped and the system
pages in only what playing or drawing touches; what Hush keeps is an
overview of about 5 MB per hour of audio. The input is opened only while you
record or test it, and the screen redraws only while something moves.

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
cargo run --release
```

[BUILDING.md](BUILDING.md) has what each system needs.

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
License (see `assets/fonts`).
