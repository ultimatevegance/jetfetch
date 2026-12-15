<div align="center">
  <img src="assets/mark.svg" width="84" alt="">
  <h1>JetFetch</h1>
  <p>Native downloads for macOS, Windows and Linux.</p>
  <p><a href="https://ultimatevegance.github.io/jetfetch/">Product tour</a> · <a href="#run-from-source">Build</a> · <a href="#video">Video setup</a> · <a href="#chrome">Chrome extension</a></p>
  <a href="https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml/badge.svg"></a>
</div>

[![Live transfers in the JetFetch desktop dashboard](site/public/screens/dashboard.webp)](https://ultimatevegance.github.io/jetfetch/#tour)

JetFetch manages direct links, video and BitTorrent from one local queue. The native Rust interface uses [Zed GPUI](https://github.com/zed-industries/gpui), GPUI Kit controls and Lucide icons. Its design follows [HeroUI](https://heroui.com/). The [product site](https://ultimatevegance.github.io/jetfetch/) uses HeroUI styles directly.

The screenshots show a controlled test session. A new profile starts with an empty queue. English, Simplified Chinese and Traditional Chinese are available across the app, site and extension. Each follows the system or browser by default and falls back to English.

## Try a development build

1. Install **aria2** for file downloads and BitTorrent. For [video](#video), install yt-dlp and FFmpeg as well.
2. Sign into GitHub and open a successful [CI run](https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml?query=branch%3Amain+is%3Asuccess). Under **Artifacts**, choose your platform. Extract the outer ZIP, then unpack the application inside if needed.
3. Start JetFetch and press **⌘ N** or **Ctrl N** to add a download.

These are development artifacts with a 14-day retention period. macOS builds are ad hoc signed and have not been notarized. Windows executables are unsigned. The app uses external download engines. Build locally if you prefer.

## Transfers

- Queue up to 100 HTTP, HTTPS, FTP or magnet links at a time. For several direct URLs serving identical bytes, turn on **Use links as mirrors of the same file**.
- Run up to 12 tasks and request up to 16 connections per file. A server must support byte ranges for parallel range transfers. Small files may use fewer connections. The aria2 rate cap applies across its jobs. A video process receives the configured rate at launch.
- Pause, resume, retry, prioritize queued work and restore the queue on restart. Resume depends on the source. Specify a filename and SHA-256 for a single direct download. A failed checksum prevents publication.
- Review live speed over 60 or 300 seconds, completed bytes over 7 or 30 days and the file type breakdown. Search by name or host. Reveal completed files in the OS file manager.
- Choose light or dark mode. Set transparency to zero for a solid window. GPUI requests native blur on translucent windows. Actual blur depends on the platform and compositor.

## BitTorrent

Open a local **.torrent** in the new download dialog to review sizes and choose files. JetFetch checks v1 piece metadata and relative paths before sending the job to [aria2](https://aria2.github.io/manual/en/html/aria2c.html). For v1 magnets, it resolves the metadata first, validates the info hash, then starts the payload. Magnets select the full torrent.

| Input or feature | Behavior |
| --- | --- |
| BitTorrent v1 | Single and multi-file torrents, up to 4 MiB of metadata |
| Magnet | `urn:btih` in 40-character hexadecimal or 32-character base32 |
| Discovery | HTTP(S) and UDP trackers, IPv4 DHT and peer exchange where allowed by the torrent |
| Distribution | Peer transfers and HTTP web seeds provided in the torrent |
| Seeding | Peers can see your IP. Uploads may occur during the download. Seeding stops at completion. |
| Limits | No v2-only / `btmh`-only support. No ongoing seeding or local peer discovery. |

Click the details button in a torrent row to see transfer speed, file progress, peers, seeds, transferred bytes and the info hash. Each tile in the map covers one piece or a contiguous group. Hover for the piece range and counts. Green means the entire group is present locally. Blue shades show the minimum known copies of missing pieces among connected peers. Gray means no copies have been observed. This is a local view of the swarm.

![BitTorrent download from a local seeder](site/public/screens/bt-map.webp)

**Subscriptions** loads DistroWatch or FOSS Torrents when opened. Add your own UTF-8 RSS or Atom feeds. It shows up to 500 items per feed, including compatible enclosures and Torznab attributes. Remote requests are limited to 4 MiB. Refresh manually, review a resource, then confirm a download. There is no automatic feed download.

## Video

Install current [yt-dlp](https://github.com/yt-dlp/yt-dlp#installation) and [FFmpeg](https://ffmpeg.org/download.html) with ffprobe. For JavaScript-heavy sites, install Deno and the yt-dlp default dependencies per the [yt-dlp runtime guide](https://github.com/yt-dlp/yt-dlp/wiki/EJS). On macOS, Homebrew users can run `brew install yt-dlp ffmpeg deno`. Set `JETFETCH_YTDLP` to an absolute executable path for a custom installation.

Open **Video grabber**, paste a page URL, direct media URL, HLS playlist or DASH manifest, and choose **Analyze**. Pick the best stream, a resolution ceiling offered by the source or MP3/M4A audio. JetFetch uses up to eight concurrent fragments, merges separate tracks into MP4 with FFmpeg and stages output before publishing it. The progress meter follows the current stream. A remux can change the final size.

[yt-dlp's extractor list](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md) includes popular video, audio and social platforms. It also has generic embedded-media extraction. Extractor counts do not measure working websites. Individual pages can change, require login or restrict access by region. JetFetch does not import browser cookies, bypass DRM or record live streams. Use content you have permission to save.

## Chrome

[Download JetFetch for Chrome](https://ultimatevegance.github.io/jetfetch/JetFetch-Chrome.zip) or use this checkout. The extension is a Manifest V3 companion loaded in developer mode.

1. Keep JetFetch at a stable path. Extract the ZIP if using it, then open a terminal at the folder containing `scripts` and `extension`.
2. Use Python 3.9+ to register the local Chrome native host for your account. Adjust the executable path to match your installation.

   | Platform | Example |
   | --- | --- |
   | macOS | `python3 scripts/register_chrome.py --binary /Applications/JetFetch.app` |
   | Windows | `py scripts/register_chrome.py --binary "C:\Apps\JetFetch.exe"` |
   | Linux | `python3 scripts/register_chrome.py --binary ~/.local/bin/jetfetch` |

3. Open `chrome://extensions`, enable **Developer mode**, choose **Load unpacked** and select **extension**. The unpacked ID should be `niahaeammkelemlpjaebbjiimpidhkno`.
4. Send a link from its context menu, paste a batch or open the toolbar popup to send the active page. **Find media on this tab** looks for video and audio elements, media metadata and recognizable HTTP(S) media resources. Choose an item and confirm it in the desktop app. Play the media first if the source is loaded dynamically.

The extension requests access to the active tab on a user gesture. It does not collect cookies or browse history. Browser pages, cross-origin embedded frames and blob-only sources may not expose a link. The host accepts only the matching extension origin and opens an editor before downloading. Re-register after moving JetFetch. To disconnect, remove the extension and run `python3 scripts/register_chrome.py --uninstall` or its Windows equivalent.

## Run from source

Install stable Rust, the [GPUI platform prerequisites](https://gpui.rs/docs/installation/) and aria2. Set `ARIA2C` to its absolute executable path if needed.

| OS | Dependencies |
| --- | --- |
| macOS | Xcode and `brew install aria2` |
| Windows | MSVC C++ build tools, Windows SDK, CMake and `choco install aria2` |
| Ubuntu | `sudo apt install aria2 build-essential cmake pkg-config libfontconfig-dev libwayland-dev libxkbcommon-dev libxcb1-dev libxkbcommon-x11-dev libvulkan1 libssl-dev libasound2-dev` |

Use a graphical desktop with GPU support. Linux needs a supported display server and a desktop portal for the file picker.

```sh
git clone https://github.com/ultimatevegance/jetfetch.git
cd jetfetch
cargo run --locked --release
```

On macOS, run `bash scripts/package-macos.sh` after building. The result is `dist/JetFetch.app`. The desktop executable accepts URLs, a local torrent path or `--video URL`. Use **⌘** on macOS or **Ctrl** on Windows and Linux with **N** to add, **F** to search, **,** for settings or **Enter** to confirm a form. **Esc** dismisses a dialog.

## Storage

A local JSON library stores URLs including query parameters, paths, feed subscriptions and settings. Treat the application data directory as private. Use `JETFETCH_HOME` to isolate a test profile. Only one app may open a profile. The app starts its own aria2 process with a random RPC secret on loopback.

Removing completed history keeps files. Removing unfinished work discards partial files. Daily byte totals and counts stay for up to 30 days. Publication uses no-clobber hard links on the destination volume. Choose a file system that supports hard links.

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release -- --include-ignored --skip local_video_fixture
python3 scripts/test_video.py
python3 scripts/check_locales.py
node scripts/test_extension.mjs
cd site && npm ci && npm run build
```

The loopback tests cover queueing, a 404, a restart with Range resume, payload comparisons, torrent metadata, file selection and a local HTTP web seed. The video test generates its own source and validates output tracks and duration with ffprobe. No public content is needed.
