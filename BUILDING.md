# Building Hush

Hush is one Rust binary, but three of its pieces are C and C++ built from
source by their crates and linked in: whisper.cpp (transcription), LAME (MP3)
and Opus. So beyond Rust (stable, 2024 edition) a build needs:

- **CMake** 3.15 or later, for whisper.cpp and Opus.
- **libclang**, which `whisper-rs-sys` uses to generate its bindings.
- A C and C++ compiler: MSVC on Windows, Xcode's on macOS, GCC or Clang on
  Linux.

Nothing else is needed at run time: no DLLs or shared libraries ship beside
the binary.

## Windows

1. Install [Rust](https://rustup.rs) with the MSVC toolchain, and Visual
   Studio 2022 (or its Build Tools) with **Desktop development with C++**.
   That brings MSVC and CMake.
2. Install [LLVM](https://github.com/llvm/llvm-project/releases) (the
   official Windows installer, `LLVM-*-win64.exe`). bindgen finds it in
   `C:\Program Files\LLVM` by itself.
3. Build from a **Developer PowerShell for VS 2022**, so CMake and the MSVC
   headers are on the path:

   ```powershell
   cargo run --release -- path\to\memo.wav
   ```

If you have MSYS2's clang rather than LLVM's installer, point bindgen at it
and tell it to target MSVC, with MSVC's headers (adjust the versions to
yours):

```powershell
$env:LIBCLANG_PATH = "C:\msys64\ucrt64\bin"
$env:BINDGEN_EXTRA_CLANG_ARGS = "--target=x86_64-pc-windows-msvc -fms-compatibility -fms-extensions"
$vc = "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.44.35207\include"
$sdk = "C:\Program Files (x86)\Windows Kits\10\Include\10.0.26100.0"
$env:INCLUDE = "$vc;$sdk\ucrt;$sdk\um;$sdk\shared"
```

## macOS

```sh
xcode-select --install     # compilers and libclang
brew install cmake
cargo run --release -- path/to/memo.wav
```

A plain `cargo run` binary isn't a bundle, so macOS attributes microphone
access to the terminal that started it; allow it there when asked. For an
app of your own, `scripts/macos-bundle.sh target/release/hush Hush.app`
builds one with the microphone prompt's text in its `Info.plist`.

## Linux

Debian and Ubuntu:

```sh
sudo apt install build-essential pkg-config cmake libclang-dev \
  libasound2-dev libpulse-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev \
  libxcb1-dev libfontconfig-dev libfreetype-dev
cargo run --release -- path/to/memo.wav
```

Fedora:

```sh
sudo dnf install gcc gcc-c++ cmake clang-devel alsa-lib-devel pulseaudio-libs-devel \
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
crash repair, the overview, edits and the timeline, silence detection,
rendering, resampling, the effects, and every export format read back
through the decoder that opens files. They also cover the recordings list,
the theme format and the updater.

## The first build

whisper.cpp is the slow part: expect several minutes the first time, and
seconds after that. Dependencies build at `-O2` even in debug builds
(`Cargo.toml`), because decoding and the effects are painfully slow
unoptimized.
