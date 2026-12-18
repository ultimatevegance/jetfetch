<div align="center">
  <img src="assets/mark.svg" width="84" alt="">
  <h1>JetFetch</h1>
  <p>Search torrents, pick a video format and schedule downloads on macOS, Windows and Linux.</p>
  <p><a href="#download">Download v1.1.0</a> · <a href="#new-in-110">What’s new</a> · <a href="https://ultimatevegance.github.io/jetfetch/#tour">Product tour</a> · <a href="#video">Video setup</a> · <a href="#chrome">Chrome extension</a> · <a href="#run-from-source">Build</a></p>
  <a href="https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/ultimatevegance/jetfetch/actions/workflows/ci.yml/badge.svg"></a>
</div>

<a href="https://ultimatevegance.github.io/jetfetch/?view=collections#tour">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/public/screens/collections.webp">
    <img src="site/public/screens/light/collections.webp" alt="JetFetch 1.1.0 showing Blender Studio shorts, with the 4K edition of Charge selected">
  </picture>
</a>

JetFetch is a free native download manager for direct links, video and BitTorrent. Search for a file, review the results and start a transfer without leaving the app. Your queue and history stay on your device. No JetFetch account is required.

## New in 1.1.0

| Feature | What you can do |
| --- | --- |
| [Torrent search](#find-a-download) | Search six sources by default, compare seeders and sizes, or add your own Torznab servers. |
| [Charts and subscriptions](#charts-and-subscriptions) | Browse movie and TV charts, switch between 4K, 1080p and 720p editions where available, and search recent RSS items locally. |
| [Batch actions](#batch-actions-and-scheduling) | Select several tasks, schedule a start time, or pause, resume and retry them together. |
| [Network settings](#transfers) | Adjust automatic retries and concurrent downloads, or set an [HTTP proxy](#http-proxy). |
| [BitTorrent](#bittorrent-settings) | Add trackers for verified public torrents and set a seeding time or share ratio. Large transfers finish saving on a separate thread. |
| [Background downloads](#macos-menu-bar-and-windows-system-tray) | Close the window and manage transfers from the macOS menu bar or Windows system tray. |
| [Desktop interface](#download) | Try the new icons and illustrations, then check for updates in **Settings → About**. |

[Release notes](https://github.com/ultimatevegance/jetfetch/releases/tag/v1.1.0) · [Speed demo](https://ultimatevegance.github.io/jetfetch/#speed) · [Feature tour](https://ultimatevegance.github.io/jetfetch/#features)

The screenshots show JetFetch 1.1.0 with test downloads and public catalogs. A fresh profile starts with an empty queue. The [interactive tour](https://ultimatevegance.github.io/jetfetch/#tour) shows all eight views in English, Simplified Chinese and Traditional Chinese, in light and dark mode. The app, website and extension follow your system or browser language by default.

## Download

[JetFetch v1.1.0](https://github.com/ultimatevegance/jetfetch/releases/tag/v1.1.0) includes **aria2, FFmpeg and ffprobe**. Choose one package for your computer. You can use file downloads and BitTorrent immediately.

| Platform | Installer | Archive |
| --- | --- | --- |
| macOS 12+ · Apple silicon and Intel | [DMG](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/JetFetch-macOS-universal.dmg) | [Universal ZIP](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/JetFetch-macOS-universal.zip) |
| Windows · x64 | [Setup](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/JetFetch-Windows-x64-Setup.exe) | [Portable ZIP](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/JetFetch-Windows-x64-Portable.zip) |
| Linux · x86-64 | [DEB](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/JetFetch-Linux-amd64.deb) | [TAR.GZ](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/JetFetch-Linux-x86_64.tar.gz) |

- **macOS** — Open the DMG and drag JetFetch to Applications. The app is ad hoc signed and has not been notarized by Apple.
- **Windows** — Run the per-user installer or extract the entire archive and open `JetFetch.exe`. The Windows build is unsigned.
- **Linux** — On Ubuntu 24.04, use `sudo apt install ./JetFetch-Linux-amd64.deb`. The archive also requires glibc 2.39 or newer, compatible desktop libraries, X11 or XWayland, and Vulkan. Keep the `engines` directory beside the executable.

Compare the package digest with [SHA256SUMS.txt](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/SHA256SUMS.txt). Use `shasum -a 256 FILE` on macOS, `Get-FileHash FILE -Algorithm SHA256` in PowerShell or `sha256sum FILE` on Linux.

Open **New download** with **⌘ N** or **Ctrl N**, paste links one per line, choose the destination and select **Download**. For video pages use [Video grabber](#video). See [Chrome](#chrome) for the companion extension.

For updates, choose **Settings → About → Check for updates**. JetFetch checks GitHub for the latest stable release. **View update** opens the release page in your browser. Download and install the package yourself.

<details>
<summary>Screenshot: About JetFetch and the v1.1.0 update check</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/readme/about.webp">
  <img src="site/readme/about-light.webp" alt="About JetFetch showing v1.1.0 and a successful check for updates">
</picture>

</details>

## Find a download

1. Open **Torrent search** and try `linux mint`. JetFetch combines results and removes duplicates by info hash or URL.
2. Filter by source or quality, compare sizes and seeders, and choose **Load more** for additional results. Availability varies by source.
3. Choose **Download** to review the result. For a remote torrent file, JetFetch checks the listed info hash when available and lets you select files. A magnet selects the full torrent. Confirm the folder and start now or choose **Schedule**.

<a href="https://ultimatevegance.github.io/jetfetch/?view=search#tour">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/public/screens/search.webp">
    <img src="site/public/screens/light/search.webp" alt="Linux Mint search results with source filters, file sizes, seeders and download buttons">
  </picture>
</a>

**Where your search goes:** Torrents-CSV, APIBay, Nyaa, Mikan and Internet Archive receive your keywords by default. JetFetch downloads the FOSS Torrents catalog and searches it locally.

In **Settings → Search**, disable individual sources or add any of these:

- **Academic Torrents** — JetFetch downloads the catalog and searches it locally.
- **Recent RSS feeds** — Search torrent entries from custom feeds you manually refreshed in the last 30 minutes. These snapshots stay in memory for the current session. Searching does not refresh feeds.
- **Custom Torznab sources** — Enter up to four HTTP(S) API URLs, one per line. These servers receive your keywords. JetFetch saves URLs and API keys in plain text in the [local library](#storage).

<details>
<summary>Screenshot: enabling sources and adding a Torznab URL</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/readme/sources.webp">
  <img src="site/readme/sources-light.webp" alt="Search settings with the six default sources enabled, two optional sources and the custom Torznab field">
</picture>

</details>

### Charts and subscriptions

- **Torrent search → Top torrents** opens APIBay’s **Top movies** and **Top TV** charts, ranked by reported seeders. Filter by 720p, 1080p or 4K and switch editions on a cover. Torrent quality labels come from release names; JetFetch does not inspect the video.
- **Subscriptions → Featured** shows a gallery of Internet Archive films, TV, cartoons, audiobooks and Chinese audio. Click a cover to review the download or a linked title to open its page in your browser.
- **Open shorts** offers Blender Studio films as direct downloads. Try **Subscriptions → Featured → Open shorts → Charge**. Choose **4K** on the cover to see the MP4 size, then open the download for confirmation. The 4K editions of *Big Buck Bunny* and *Tears of Steel* come as ZIP archives.
- **Subscriptions → RSS feeds** includes DistroWatch and FOSS Torrents. Add up to 24 custom UTF-8 RSS or Atom feeds. Refresh manually to read up to 4 MiB and 500 items per feed, including compatible enclosures and Torznab attributes.

Browsing and previews can contact indexes, feed servers, torrent metadata hosts and image providers such as Metahub and Blender Studio before you confirm. Browsing and refreshing never queue downloads automatically. Only download material you have permission to save or share.

<details>
<summary>Screenshot: reviewing an RSS item before choosing files</summary>

<a href="https://ultimatevegance.github.io/jetfetch/?view=feeds#tour">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/public/screens/site-subs.webp">
    <img src="site/public/screens/light/site-subs.webp" alt="DistroWatch feed, a selected torrent and the Review files button">
  </picture>
</a>

</details>

Film posters © Blender Foundation, [Blender Studio](https://studio.blender.org/films/) ([CC BY](https://studio.blender.org/remixing/)). JetFetch resizes and crops them for the gallery and website.

## Transfers

<a href="https://ultimatevegance.github.io/jetfetch/?view=dashboard#tour">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/public/screens/dashboard.webp">
    <img src="site/public/screens/light/dashboard.webp" alt="Three simultaneous downloads with a live speed graph, download volume and file type breakdown">
  </picture>
</a>

- Queue up to 100 HTTP, HTTPS, FTP or magnet links at a time. For several direct URLs serving identical bytes, turn on **Use links as mirrors of the same file**.
- **Settings → Network → Concurrent downloads** defaults to 3. Choose 1, 2, 3, 4, 6, 8 or 12 active tasks. Each file can use up to 16 connections (8 by default). A server must support byte ranges for parallel range transfers. Small files may use fewer connections. The aria2 rate cap applies across its jobs. A video process receives the configured rate at launch.
- Pause, resume, retry, prioritize queued work and restore the queue on restart. Resume depends on the source. Specify a filename and SHA-256 for a single direct download. A failed checksum prevents publication.
- Review live speed over 60 or 300 seconds, completed bytes over 7 or 30 days and the file type breakdown. The [speed demo](https://ultimatevegance.github.io/jetfetch/#speed) replays a minute sampled from the dashboard during three rate-limited local transfers. Search by name or host and reveal completed files in the OS file manager.
- Choose light or dark mode. Set transparency to zero for a solid window. GPUI requests native blur on translucent windows. Actual blur depends on the platform and compositor.

### Batch actions and scheduling

- **Select** multiple tasks to pause, resume, retry, schedule or remove them. Confirming removal stops transfers and seeding, deletes partial files and removes records. Completed files stay on disk.
- **Schedule** a new download or queued, paused or failed tasks for a future local time (`YYYY-MM-DD HH:MM`). The task becomes eligible for the queue at that time, or when you reopen JetFetch if it was closed.
- **Settings → Network → Automatic retries** defaults to 3 for temporary aria2 network errors. Choose **Off**, **1**, **3**, **5** or **10**. The wait starts at 5 seconds and doubles up to 5 minutes. Waiting tasks leave room for other downloads. Video tools handle their own retries.

<a href="https://ultimatevegance.github.io/jetfetch/?view=queue#tour">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/public/screens/queue.webp">
    <img src="site/public/screens/light/queue.webp" alt="Two selected downloads with batch actions and a scheduled start time">
  </picture>
</a>

### macOS menu bar and Windows system tray

Click the JetFetch menu bar icon on macOS or right-click the tray icon on Windows. Check upload and download speeds and counts of active, queued and seeding tasks. Show JetFetch, start a download or torrent search, pause or resume all downloads, or open Settings or About. On Windows, left-click the icon to show the window.

When the icon is available, closing the window hides JetFetch and transfers continue. Choose **Quit JetFetch** to exit. Linux has no tray menu. To end a completed torrent’s uploads, use **Stop seeding** in the app.

## Download history

Open **History** with **⌘ Shift H** on macOS or **Ctrl H** on Windows and Linux. Search by filename or site and filter by result or local date. Choose **Today**, **7 days**, **30 days** or **All time**. Older libraries without a completion time display the date added.

- Reveal a finished file in your file manager. Open its details to review the save location, copy the original link or set up another direct or video download.
- Retry a failed task in place. Its status updates as the transfer progresses. Each row represents one job.
- **Export CSV** exports the matching rows with filename, source host or BitTorrent, status, byte count and timestamps. It omits full URLs and local directories. Choose a new filename.
- **Clear completed** asks for confirmation and removes only completed records matching the current filters. Files, active seeds, ongoing jobs, failed jobs and dashboard statistics are preserved. Removing an unfinished task individually discards its partial files.

Task records stay on your device until removed. The dashboard keeps daily totals for 30 days. See [Storage](#storage) for the location of the library.

<details>
<summary>Screenshot: download history and CSV export</summary>

<a href="https://ultimatevegance.github.io/jetfetch/?view=history#tour">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/public/screens/history.webp">
    <img src="site/public/screens/light/history.webp" alt="Completed and failed downloads with filters, retry controls and CSV export">
  </picture>
</a>

</details>

## BitTorrent

Open a local **.torrent** in the new download dialog to review sizes and choose files. For a single web link ending in `.torrent`, choose **Review files** to inspect its contents. The regular download button saves the metadata file itself. JetFetch checks v1 piece metadata and relative paths before sending the job to [aria2](https://aria2.github.io/manual/en/html/aria2c.html). For v1 magnets, it resolves the metadata first, validates the info hash, then starts the payload. Magnets select the full torrent.

| Input or feature | Behavior |
| --- | --- |
| BitTorrent v1 | Single and multi-file torrents, up to 4 MiB of metadata |
| Magnet | `urn:btih` in 40-character hexadecimal or 32-character base32 |
| Discovery | HTTP(S) and UDP trackers, IPv4 DHT and peer exchange where allowed by the torrent |
| Distribution | Peer transfers and HTTP web seeds provided in the torrent |
| Seeding | Peers can see your IP. Uploads may occur during the download. Seeding after completion is off by default. |
| Limits | No v2-only / `btmh`-only support or local peer discovery. |

Click the details button in a torrent row to see transfer speed, file progress, peers, seeds, transferred bytes and the info hash. Each tile in the map covers one piece or a contiguous group. Hover for the piece range and counts. Green means the entire group is present locally. Blue shades show the minimum known copies of missing pieces among connected peers. Gray means no copies have been observed. This is a local view of the swarm.

<a href="https://ultimatevegance.github.io/jetfetch/?view=torrent#tour">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/public/screens/bt-map.webp">
    <img src="site/public/screens/light/bt-map.webp" alt="Torrent details showing piece availability, one local seeder, share ratio and progress for four files">
  </picture>
</a>

### BitTorrent settings

Open **Settings → BitTorrent**. The **Trackers** tab in a torrent’s details displays hostnames only, keeping private paths and query strings out of view.

- **Additional trackers** starts empty. Add up to 32 HTTP, HTTPS or UDP URLs, one per line. UDP requires a port. JetFetch applies the list on start or resume only after verifying public torrent metadata. Private torrents and unresolved magnets never use the extra trackers.
- **Seed completed torrents** suggests 30 minutes and a share ratio of 1 when enabled. Set a time (0.05–10,080 minutes), a ratio (0.01–100) or both. Use 0 to skip one limit. Limits apply on start or resume. The first limit reached stops seeding. A ratio alone has no time limit.
- **Disk space** — While seeding, JetFetch keeps the staged data separate from your finished files. Allow room for a second copy of the selected files. Seeding uses no download slot. **Stop seeding** ends uploads and keeps the finished files. Completed seeds do not restart when you reopen JetFetch.

<details>
<summary>Screenshot: tracker list and optional seeding limits</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/readme/seeding.webp">
  <img src="site/readme/seeding-light.webp" alt="BitTorrent settings with seeding enabled for up to 30 minutes or a share ratio of 1, whichever comes first">
</picture>

</details>

## Video

1. Open **Video grabber**. Select **Install video tools** if prompted. JetFetch downloads pinned [yt-dlp](https://github.com/yt-dlp/yt-dlp) and [Deno](https://deno.com/) releases from their official GitHub repositories, verifies SHA-256 digests and installs missing tools in the current profile. When only Deno is missing, **Enable more sites** offers JavaScript support.
2. Paste a public video page, media URL, HLS playlist or DASH manifest and choose **Analyze**. Choose the best stream, a resolution ceiling or MP3/M4A audio. Where available, select one subtitle language to embed in a single MP4.
3. For a playlist, switch to **Playlist** before analyzing. Review up to 50 entries, select the ones you want and choose a format. Each selected video becomes a separate task.
4. Choose a folder and select **Download**. JetFetch uses up to eight concurrent fragments. FFmpeg merges separate tracks and remuxes video to MP4. Progress is per stream and the output size can change after merging.

A current system installation of yt-dlp also works. Set `JETFETCH_YTDLP` to an absolute executable path to override the managed copy. See the [runtime guide](https://github.com/yt-dlp/yt-dlp/wiki/EJS) if an extractor needs JavaScript. Source builds need FFmpeg and ffprobe for video.

<a href="https://ultimatevegance.github.io/jetfetch/?view=video#tour">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="site/public/screens/site-video.webp">
    <img src="site/public/screens/light/site-video.webp" alt="Video grabber with resolution, audio, subtitle and scheduling options for Big Buck Bunny">
  </picture>
</a>

[yt-dlp's extractor list](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md) includes popular video, audio and social platforms. It also has generic embedded-media extraction. Extractor counts do not measure working websites. Individual pages can change, require login or restrict access by region. JetFetch does not import browser cookies, bypass DRM or record live streams. Use content you have permission to save.

## Chrome

1. Install JetFetch at a stable location. Open **Settings → General → Connect Chrome** to register its native messaging host for your account.
2. Download [JetFetch for Chrome](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/JetFetch-Chrome.zip) and extract it. This is a Manifest V3 extension distributed for manual installation.
3. Open `chrome://extensions`, turn on **Developer mode**, choose **Load unpacked** and select the extracted **extension** folder. The ID should be `niahaeammkelemlpjaebbjiimpidhkno`.
4. Send a link from its context menu, paste a batch or send the active page from the popup. **Find media on this tab** looks for video and audio elements, media metadata and recognizable HTTP(S) media resources. Choose an item and confirm in JetFetch. Play the media first if it loads dynamically.

The extension uses `activeTab` and `scripting` to inspect the current tab on request, `contextMenus` for link actions, `nativeMessaging` to contact JetFetch and `storage` for your language preference. It does not collect cookies or browsing history. Browser pages, cross-origin embedded frames and blob-only sources may not expose a link. The host accepts only the matching extension origin and opens an editor before downloading.

Choose **Connect Chrome** again after moving JetFetch. The ZIP also includes an alternative Python registration helper, `scripts/register_chrome.py --binary PATH`. To disconnect, remove the extension and run `python3 scripts/register_chrome.py --uninstall` or its Windows equivalent.

## Run from source

The Rust interface uses [Zed GPUI](https://github.com/zed-industries/gpui) and GPUI Kit controls. The desktop app and [product site](https://ultimatevegance.github.io/jetfetch/) use [Phosphor icons](packaging/PHOSPHOR.txt) (MIT). GPUI Kit components also use [Lucide icons](packaging/LUCIDE.txt). The site uses [HeroUI](https://www.heroui.com/) styles directly.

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

## HTTP proxy

In **Settings → Network**, enter `host:port` or `http://host:port` without credentials. The proxy applies to new and resumed HTTP(S) and FTP transfers, video analysis and downloads, tool installation, searches, feeds, remote torrent previews, covers and update checks. An explicit proxy overrides inherited proxy settings, including bypass rules for aria2 and yt-dlp. It can also receive requests to local indexers.

- A blank field allows environment proxy settings. JetFetch’s built-in HTTP client rejects unsupported SOCKS proxies. For searches, feeds and torrent previews, `localhost`, `127.0.0.1` and `[::1]` bypass inherited proxies. Each redirect is checked separately, with a maximum of four redirects and no HTTPS-to-HTTP downgrade.
- Covers require HTTPS. JetFetch skips custom feed covers that would need an inherited proxy. Built-in covers can use it.
- **BitTorrent peers, DHT and UDP trackers connect directly and can see your IP.** The private aria2 control connection stays on the local machine. Links opened in your browser use its network settings.

<details>
<summary>Screenshot: network limits, retries and HTTP proxy</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/readme/network.webp">
  <img src="site/readme/network-light.webp" alt="Network settings with three concurrent downloads, eight connections per file, three retries and an HTTP proxy field">
</picture>

</details>

## Storage

The local library stores complete source URLs, feed and tracker addresses, Torznab API keys, save paths and preferences in plain text. URLs can contain private query parameters. Keep this file private. When reporting a bug, remove credentials and private links from logs or screenshots.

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
npm ci --prefix site
node scripts/sync_icons.mjs --check
npm run build --prefix site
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

Each desktop package carries dependency notices. [Source archives and build scripts for the bundled engines](https://github.com/ultimatevegance/jetfetch/releases/download/v1.1.0/JetFetch-engine-sources.tar.gz) accompany the release. The upstream projects retain their own license terms.

### Staging a release

Create a GitHub release draft targeting the full commit SHA from a successful main-branch CI run. Download and verify the eight `JetFetch-*` files from that run, including the engine sources, in an otherwise empty directory. Generate a manifest with filenames sorted by byte value.

```sh
export LC_ALL=C
shasum -a 256 JetFetch-* > SHA256SUMS.txt
shasum -a 256 SHA256SUMS.txt
```

Run [Stage release files](.github/workflows/stage-release.yml) on main with the CI run ID, draft release ID and the digest of the manifest. It downloads the original artifacts, verifies the manifest and fills gaps in the draft. It preserves matching uploads and stops on any completed file with a different hash. Only incomplete uploads can be replaced. Review the notes and verify the packages before publishing the draft.
