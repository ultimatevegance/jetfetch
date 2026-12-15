<div align="center">
  <img src="assets/mark.svg" width="84" alt="">
  <h1>JetFetch</h1>
  <p>A free native download manager for macOS, Windows and Linux.</p>
  <p><a href="#download">Download v1.0.0</a> · <a href="https://ultimatevegance.github.io/jetfetch/">Product tour</a> · <a href="#run-from-source">Build</a> · <a href="#video">Video setup</a> · <a href="#chrome">Chrome extension</a></p>
  <a href="https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml/badge.svg"></a>
</div>

[![Live transfers in the JetFetch desktop dashboard](site/public/screens/dashboard.webp)](https://ultimatevegance.github.io/jetfetch/#tour)

JetFetch manages direct links, video and BitTorrent in one local queue. Search your history, resume interrupted transfers and inspect live torrent pieces. No JetFetch account is required. The native Rust interface uses [Zed GPUI](https://github.com/zed-industries/gpui), GPUI Kit controls and Lucide icons. Its design follows [HeroUI](https://heroui.com/). The [product site](https://ultimatevegance.github.io/jetfetch/) uses HeroUI styles directly.

The screenshots show a controlled test session. A new profile starts with an empty queue. English, Simplified Chinese and Traditional Chinese are available across the app, site and extension. Each follows the system or browser by default and falls back to English.

## Download

[JetFetch v1.0.0](https://github.com/ultimatevegance/jetfetch/releases/tag/v1.0.0) includes **aria2, FFmpeg and ffprobe**. Choose one package for your computer. You can use file downloads and BitTorrent immediately.

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 12+ · Apple silicon and Intel | [DMG](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/JetFetch-macOS-universal.dmg) | [Universal ZIP](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/JetFetch-macOS-universal.zip) |
| Windows · x64 | [Setup](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/JetFetch-Windows-x64-Setup.exe) | [Portable ZIP](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/JetFetch-Windows-x64-Portable.zip) |
| Linux · x86-64 | [DEB](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/JetFetch-Linux-amd64.deb) | [TAR.GZ](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/JetFetch-Linux-x86_64.tar.gz) |

- **macOS** — Open the DMG and drag JetFetch to Applications. The app is ad hoc signed and has not been notarized by Apple.
- **Windows** — Run the per-user installer or extract the entire archive and open `JetFetch.exe`. The Windows build is unsigned.
- **Linux** — On Ubuntu 24.04, use `sudo apt install ./JetFetch-Linux-amd64.deb`. The archive also requires glibc 2.39 or newer, compatible desktop libraries, X11 or XWayland, and Vulkan. Keep the `engines` directory beside the executable.

Compare the package digest with [SHA256SUMS.txt](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/SHA256SUMS.txt). Use `shasum -a 256 FILE` on macOS, `Get-FileHash FILE -Algorithm SHA256` in PowerShell or `sha256sum FILE` on Linux.

Open **New download** with **⌘ N** or **Ctrl N**, paste links one per line, choose the destination and select **Download**. For video pages use [Video grabber](#video). See [Chrome](#chrome) for the companion extension.

## Transfers

- Queue up to 100 HTTP, HTTPS, FTP or magnet links at a time. For several direct URLs serving identical bytes, turn on **Use links as mirrors of the same file**.
- Run up to 12 tasks and request up to 16 connections per file. A server must support byte ranges for parallel range transfers. Small files may use fewer connections. The aria2 rate cap applies across its jobs. A video process receives the configured rate at launch.
- Pause, resume, retry, prioritize queued work and restore the queue on restart. Resume depends on the source. Specify a filename and SHA-256 for a single direct download. A failed checksum prevents publication.
- Review live speed over 60 or 300 seconds, completed bytes over 7 or 30 days and the file type breakdown. Search by name or host. Reveal completed files in the OS file manager.
- Choose light or dark mode. Set transparency to zero for a solid window. GPUI requests native blur on translucent windows. Actual blur depends on the platform and compositor.

## Download history

Open **History** with **⌘ Shift H** on macOS or **Ctrl H** on Windows and Linux. Search by filename or site and filter by result or local date. Choose **Today**, **7 days**, **30 days** or **All time**. Older libraries without a completion time display the date added.

- Reveal a finished file in your file manager. Open its details to review the save location, copy the original link or set up another direct or video download.
- Retry a failed task in place. Its status updates as the transfer progresses. Each row represents one job.
- **Export CSV** exports the matching rows with filename, source host or BitTorrent, status, byte count and timestamps. It omits full URLs and local directories. Choose a new filename.
- **Clear completed** asks for confirmation and removes only completed records matching the current filters. Files, ongoing jobs, failed jobs and dashboard statistics are preserved. Removing an unfinished task individually discards its partial files.

Task records stay on your device until removed. The dashboard keeps daily totals for 30 days. See [Storage](#storage) for the location of the library.

[![Local download history with date and result filters](site/public/screens/history.webp)](https://ultimatevegance.github.io/jetfetch/?view=history#tour)

## BitTorrent

Open a local **.torrent** in the new download dialog to review sizes and choose files. For a single web link ending in `.torrent`, choose **Review files** to inspect its contents. The regular download button saves the metadata file itself. JetFetch checks v1 piece metadata and relative paths before sending the job to [aria2](https://aria2.github.io/manual/en/html/aria2c.html). For v1 magnets, it resolves the metadata first, validates the info hash, then starts the payload. Magnets select the full torrent.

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

1. Open **Video grabber**. Select **Install video tools** if prompted. JetFetch downloads pinned [yt-dlp](https://github.com/yt-dlp/yt-dlp) and [Deno](https://deno.com/) releases from their official GitHub repositories, verifies SHA-256 digests and installs missing tools in the current profile. When only Deno is missing, **Enable more sites** offers JavaScript support.
2. Paste a public video page, media URL, HLS playlist or DASH manifest and choose **Analyze**. Choose the best stream, a resolution ceiling or MP3/M4A audio. Where available, select one subtitle language to embed in a single MP4.
3. For a playlist, switch to **Playlist** before analyzing. Review up to 50 entries, select the ones you want and choose a format. Each selected video becomes a separate task.
4. Choose a folder and select **Download**. JetFetch uses up to eight concurrent fragments. FFmpeg merges separate tracks and remuxes video to MP4. Progress is per stream and the output size can change after merging.

A current system installation of yt-dlp also works. Set `JETFETCH_YTDLP` to an absolute executable path to override the managed copy. See the [runtime guide](https://github.com/yt-dlp/yt-dlp/wiki/EJS) if an extractor needs JavaScript. Source builds need FFmpeg and ffprobe for video.

[![Video format, audio and subtitle selection](site/public/screens/site-video.webp)](https://ultimatevegance.github.io/jetfetch/?view=video#tour)

[yt-dlp's extractor list](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md) includes popular video, audio and social platforms. It also has generic embedded-media extraction. Extractor counts do not measure working websites. Individual pages can change, require login or restrict access by region. JetFetch does not import browser cookies, bypass DRM or record live streams. Use content you have permission to save.

## Chrome

1. Install JetFetch at a stable location. Open **Settings → Connect Chrome** to register its native messaging host for your account.
2. Download [JetFetch for Chrome](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/JetFetch-Chrome.zip) and extract it. This is a Manifest V3 extension distributed for manual installation.
3. Open `chrome://extensions`, turn on **Developer mode**, choose **Load unpacked** and select the extracted **extension** folder. The ID should be `niahaeammkelemlpjaebbjiimpidhkno`.
4. Send a link from its context menu, paste a batch or send the active page from the popup. **Find media on this tab** looks for video and audio elements, media metadata and recognizable HTTP(S) media resources. Choose an item and confirm in JetFetch. Play the media first if it loads dynamically.

The extension requests access to the active tab on a user gesture. It does not collect cookies or browse history. Browser pages, cross-origin embedded frames and blob-only sources may not expose a link. The host accepts only the matching extension origin and opens an editor before downloading. Choose **Connect Chrome** again after moving JetFetch. The ZIP also includes an alternative Python registration helper, `scripts/register_chrome.py --binary PATH`. To disconnect, remove the extension and run `python3 scripts/register_chrome.py --uninstall` or its Windows equivalent.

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

The local library includes complete source URLs, which can contain private query parameters, along with save paths, feeds and preferences. Keep this file private. When reporting a bug, remove credentials and private links from logs or screenshots.

| Platform | Default library |
| --- | --- |
| macOS | `~/Library/Application Support/app.jetfetch.JetFetch/library.json` |
| Windows | `%LOCALAPPDATA%\jetfetch\JetFetch\data\library.json` |
| Linux | `$XDG_DATA_HOME/jetfetch/library.json`, normally `~/.local/share/jetfetch/library.json` |

Set `JETFETCH_HOME` to an absolute path for an isolated profile. Only one instance may write a profile at a time. JetFetch writes and syncs a temporary file before replacing the library. It requeues interrupted downloads at startup. Paused downloads stay paused. Keep the hidden staging files alongside the destination until the download finishes.

JetFetch starts a private aria2 process using authenticated loopback RPC. It stages output on the destination drive and chooses a new name on conflicts. On volumes without hard links, publishing a selection from a multi-file torrent may require extra free space for that selection.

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

The local integration suite covers queue restoration, 404s, HTTP Range resume, payload verification, a BitTorrent web seed, file selection and recovery from write failures. The video test requires yt-dlp and a full system FFmpeg with test sources and libx264 for fixture generation. It checks the generated output tracks and duration with ffprobe.

The release tests include a 10,000-task history benchmark and a 32 MiB loopback comparison of one and eight connections. Run `cargo test --locked --release range_benchmark -- --ignored --nocapture` to see per-run measurements. This fixture intentionally limits throughput per connection. Actual results depend on the network, server and drive.

### Restart test for installed builds

On a Mac with the app in `dist`, run the following command. On Linux, use `/opt/jetfetch/jetfetch` in place of the path below.

```sh
python3 scripts/test_restart.py dist/JetFetch.app/Contents/MacOS/JetFetch
```

The test starts the desktop app four times with a temporary profile and a local HTTP server. It interrupts two transfers, checks that the third launch resumes the file and verifies the SHA-256, then confirms that the last launch makes no further requests. It checks 10,000 records older than 180 days, a paused task and a 404 response across all four launches. Linux CI runs this test on the installed DEB under Xvfb.

## Building the packages

[GitHub Actions](https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml) builds the native packages and Chrome ZIP. The [engine workflow](.github/workflows/engines.yml) builds separate executables from pinned upstream sources verified before unpacking. See [build-engines.sh](scripts/build-engines.sh) and [the engine notices](scripts/engines-notice.txt). The desktop binary uses the packaged tools when present.

Each desktop package carries dependency notices. [Source archives and build scripts for the bundled engines](https://github.com/ultimatevegance/jetfetch/releases/download/v1.0.0/JetFetch-engine-sources.tar.gz) accompany the release. The upstream projects retain their own license terms.

### Staging a release

Create a GitHub release draft targeting the full commit SHA from a successful main-branch CI run. Download and verify the eight `JetFetch-*` files from that run, including the engine sources, in an otherwise empty directory. Generate a manifest with filenames sorted by byte value.

```sh
export LC_ALL=C
shasum -a 256 JetFetch-* > SHA256SUMS.txt
shasum -a 256 SHA256SUMS.txt
```

Run [Stage release files](.github/workflows/stage-release.yml) on main with the CI run ID, draft release ID and the digest of the manifest. It downloads the original artifacts, verifies the manifest and fills gaps in the draft. It preserves matching uploads and stops on any completed file with a different hash. Only incomplete uploads can be replaced. Review the notes and verify the packages before publishing the draft.
