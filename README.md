<div align="center">
  <img src="assets/mark.svg" width="80" alt="">
  <h1>JetFetch</h1>
  <p>A native desktop download manager for macOS, Windows and Linux.</p>
  <a href="https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml/badge.svg"></a>
</div>

JetFetch uses Rust and [Zed GPUI](https://github.com/zed-industries/gpui) to render the interface. An isolated [aria2](https://aria2.github.io/) process handles transfers. The interface takes visual cues from [HeroUI](https://heroui.com/), with native GPUI elements, GPUI Kit text input, and Lucide icons.

## What works

- Queue up to 100 HTTP, HTTPS or FTP links per batch. Set concurrency, a global speed limit and up to 16 connections per file.
- Pause, resume, retry, prioritize queued work and restore the queue on restart. Resume depends on server support.
- Choose a destination, optionally rename a single download and supply its expected SHA-256. Existing files keep their names and contents.
- Inspect live speed over 1 or 5 minutes, completed bytes over 7 or 30 days and file type distribution. The dashboard starts empty.
- Filter by state or file type, search filenames and hosts, and reveal finished files in the system file manager.
- Choose a light or dark appearance with a solid or translucent backdrop. Native blur depends on the OS and desktop compositor.
- Follow the system language or choose English, Simplified Chinese or Traditional Chinese. Unrecognized languages fall back to English.

## Run from source

Install stable Rust, the [GPUI platform prerequisites](https://gpui.rs/docs/installation/) and aria2. JetFetch runs aria2c separately. Set the ARIA2C environment variable to its absolute path if it is outside PATH.

| OS | Dependencies |
| --- | --- |
| macOS | Xcode and `brew install aria2` |
| Windows | MSVC C++ build tools, Windows SDK and `choco install aria2` |
| Ubuntu | `sudo apt install aria2 build-essential pkg-config libfontconfig-dev libwayland-dev libxkbcommon-dev libxcb1-dev libxkbcommon-x11-dev libvulkan1 libssl-dev libasound2-dev` |

On Linux, use a graphical session with a supported GPU driver and a desktop portal for the folder picker.

```sh
git clone https://github.com/ultimatevegance/jetfetch.git
cd jetfetch
cargo run --locked --release
```

To build an ad hoc signed macOS bundle, run `cargo build --locked --release` and then `scripts/package-macos.sh`. The result is `dist/JetFetch.app`. CI artifacts are development builds and do not bundle aria2. They are not notarized or publisher-signed installers.

## Shortcuts

| Action | macOS | Windows / Linux |
| --- | --- | --- |
| New download | ⌘ N | Ctrl N |
| Search | ⌘ F | Ctrl F |
| Settings | ⌘ , | Ctrl , |
| Confirm form | ⌘ Enter | Ctrl Enter |
| Dismiss or clear search | Esc | Esc |

## Storage and boundaries

- A local JSON library stores URLs including query parameters, paths and settings in the OS application data directory. Treat that file as private. Set `JETFETCH_HOME` to isolate a profile. Only one process may open a profile at a time.
- Removing a completed record keeps the file. Removing unfinished work discards its partial files. Anonymous daily byte totals and counts stay for up to 30 days, independently of the visible history.
- Completed files are published from hidden staging files with a no-clobber hard link. Use a volume that supports hard links. Only open downloads you trust.
- This is a standalone app. It does not read existing Electron profiles, capture browser traffic, handle torrents or schedule recurring downloads.

## Verification

```sh
python3 scripts/check_locales.py
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --include-ignored
```

The integration test starts an HTTP fixture on loopback, checks queuing and a 404, pauses a transfer, restarts the engine, verifies that the server receives a Range request and compares the final bytes. No external download URL is needed.
