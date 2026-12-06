# Building Hush

Hush is one Rust binary with no C or C++ libraries of its own to build.
Beyond Rust (stable, 2024 edition) a build needs the platform's compiler and
linker, and on Linux the audio and windowing headers.

Nothing else is needed at run time: no DLLs or shared libraries ship beside
the binary.

## Windows

1. Install [Rust](https://rustup.rs) with the MSVC toolchain, and Visual
   Studio 2022 (or its Build Tools) with **Desktop development with C++**.
2. Build and run:

   ```powershell
   cargo run --release
   ```

## macOS

```sh
xcode-select --install
cargo run --release
```

A plain `cargo run` binary isn't a bundle, so macOS attributes microphone
access to the terminal that started it; allow it there when asked. For an
app of your own, `scripts/macos-bundle.sh target/release/hush Hush.app`
builds one with the microphone prompt's text in its `Info.plist`.

## Linux

Debian and Ubuntu:

```sh
sudo apt install build-essential pkg-config \
  libasound2-dev libpulse-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev \
  libxcb1-dev libfontconfig-dev libfreetype-dev
cargo run --release
```

Fedora:

```sh
sudo dnf install gcc gcc-c++ alsa-lib-devel pulseaudio-libs-devel \
  libxkbcommon-devel libxkbcommon-x11-devel wayland-devel libxcb-devel \
  fontconfig-devel freetype-devel
```

Hush records through PulseAudio (or PipeWire's PulseAudio server). To move
the device's own input level it runs `pactl` (in `pulseaudio-utils`);
without it the level slider uses Hush's software gain.

## Tests

```sh
cargo test --bins
```

The tests cover the engine without a window or a device: WAV writing and
crash repair, the overview, resampling, and playback's channel
mapping. They also cover the recordings list, the theme format and the
updater.

## The first build

Expect a few minutes the first time while Rust compiles GPUI and the rest,
and seconds after that. Dependencies build at `-O2` even in debug builds
(`Cargo.toml`), so playback and the meter run smoothly.
