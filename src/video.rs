//! Explicit, user-initiated media imports. Never import a browser cookie jar or
//! persist extracted stream URLs. Re-resolve the original page when resuming.
use crate::{
    i18n::t,
    model::{Download, parse_url},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Seek},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use url::Url;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Quality {
    #[default]
    Best,
    Height(u16),
    Mp3,
    M4a,
}
impl Quality {
    pub fn label(self) -> String {
        match self {
            Self::Best => t("best").into(),
            Self::Height(h) => format!("{h}p"),
            Self::Mp3 => "MP3".into(),
            Self::M4a => "M4A".into(),
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            _ => "mp4",
        }
    }
    pub fn filename(self, title: &str) -> String {
        let mut stem = String::new();
        for ch in title.chars() {
            if stem.len() >= 190 {
                break;
            }
            if ch.is_control() || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                continue;
            }
            stem.push(if "/\\:?*\"<>|".contains(ch) { '_' } else { ch });
        }
        let stem = stem.trim().trim_matches('.').trim();
        let stem = if stem.is_empty() { "Media" } else { stem };
        let file = format!("{stem}.{}", self.extension());
        if crate::model::safe_name(&file).is_err() {
            format!("Media-{file}")
        } else {
            file
        }
    }
    fn options(self, command: &mut Command) {
        match self {
            Self::Mp3 | Self::M4a => {
                command.args([
                    "-f",
                    "ba/b",
                    "--extract-audio",
                    "--audio-format",
                    self.extension(),
                    "--audio-quality",
                    "0",
                ]);
            }
            _ => {
                let filter = if let Self::Height(h) = self {
                    format!("[height<={h}]")
                } else {
                    String::new()
                };
                let format = format!("bv*{filter}+ba/b{filter}/bv{filter}");
                command.args([
                    "-f",
                    &format,
                    "--merge-output-format",
                    "mp4",
                    "--remux-video",
                    "mp4",
                ]);
            }
        }
    }
}

#[derive(Debug)]
pub struct Preview {
    pub url: String,
    pub title: String,
    pub duration: Option<u64>,
    pub extractor: String,
    pub streams: Vec<&'static str>,
    pub choices: Vec<Quality>,
    pub size: Option<u64>,
    pub captions: Vec<String>,
    pub clips: Vec<Clip>,
}

#[derive(Debug, Clone)]
pub struct Clip {
    pub url: String,
    pub title: String,
    pub selected: bool,
}

pub fn caption_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 35
        && code.as_bytes()[0].is_ascii_alphabetic()
        && !matches!(code, "all" | "live_chat")
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Preview {
    pub fn playlist(raw: &[u8], url: String) -> Result<Self> {
        let data: Value = serde_json::from_slice(raw).context(t("video_error"))?;
        let entries = data["entries"].as_array().context(t("not_playlist"))?;
        let mut clips = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let base = web_url(&url)?;
        for entry in entries.iter().take(50) {
            if entry["is_live"] == true
                || entry["has_drm"] == true
                || matches!(
                    entry["live_status"].as_str(),
                    Some("is_live" | "is_upcoming")
                )
            {
                continue;
            }
            // Prefer canonical item pages. Never persist transient signed
            // stream URLs from a resolved playlist entry.
            let page = entry["webpage_url"].as_str().filter(|s| *s != url);
            let link = page.or_else(|| {
                entry["url"].as_str().filter(|s| {
                    matches!(entry["_type"].as_str(), Some("url" | "url_transparent"))
                        || web_url(s)
                            .is_ok_and(|u| u.origin() == base.origin() && u.query().is_none())
                })
            });
            let Some(link) = link.and_then(|s| web_url(s).ok()) else {
                continue;
            };
            if link == base || !seen.insert(link.clone()) {
                continue;
            }
            let title = entry["title"]
                .as_str()
                .or_else(|| entry["id"].as_str())
                .unwrap_or("Media")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            clips.push(Clip {
                url: link.to_string(),
                title,
                selected: true,
            });
        }
        ensure!(!clips.is_empty(), t("not_playlist"));
        Ok(Self {
            title: data["title"].as_str().unwrap_or(t("playlist")).to_owned(),
            url,
            duration: None,
            size: None,
            streams: Vec::new(),
            captions: Vec::new(),
            clips,
            extractor: data["extractor"].as_str().unwrap_or("yt-dlp").to_owned(),
            choices: vec![Quality::Best, Quality::Mp3, Quality::M4a],
        })
    }
    pub fn parse(raw: &[u8], url: String) -> Result<Self> {
        let item: Value = serde_json::from_slice(raw).context(t("video_error"))?;
        ensure!(
            item["is_live"] != true && item["live_status"] != "is_upcoming",
            t("no_live")
        );
        ensure!(item["has_drm"] != true, t("drm"));
        let mut heights = Vec::new();
        let mut video = false;
        let mut audio = false;
        let mut streams = Vec::new();
        let mut protected = false;
        for fmt in item["formats"].as_array().into_iter().flatten() {
            if fmt["has_drm"] == true {
                protected = true;
                continue;
            }
            let protocol = fmt["protocol"].as_str().unwrap_or("");
            if matches!(protocol, "mhtml" | "images" | "data") {
                continue;
            }
            let label = match protocol {
                "m3u8" | "m3u8_native" => "HLS",
                "http_dash_segments" | "dash" => "DASH",
                "http" | "https" => "HTTP",
                _ => continue,
            };
            if !streams.contains(&label) {
                streams.push(label);
            }
            if fmt["vcodec"] != "none" {
                video = true;
                if let Some(h) = fmt["height"].as_u64().filter(|h| (1..=16384).contains(h)) {
                    heights.push(h as u16);
                }
            }
            audio |= fmt["acodec"] != "none";
        }
        ensure!(
            video || audio,
            if protected {
                t("drm")
            } else {
                t("video_error")
            }
        );
        heights.sort_unstable_by(|a, b| b.cmp(a));
        heights.dedup();
        let mut choices = Vec::new();
        if video {
            choices.push(Quality::Best);
            choices.extend(heights.into_iter().take(16).map(Quality::Height));
        }
        if audio {
            choices.extend([Quality::Mp3, Quality::M4a]);
        }
        let title = item["title"]
            .as_str()
            .unwrap_or("Media")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let duration = item["duration"]
            .as_f64()
            .filter(|n| *n > 0.)
            .map(|n| n.round() as u64);
        let size = item["filesize"]
            .as_u64()
            .or_else(|| item["filesize_approx"].as_u64());
        let extractor = item["extractor"].as_str().unwrap_or("yt-dlp").to_owned();
        let captions = item["subtitles"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.iter())
            .filter(|(language, formats)| {
                caption_code(language) && formats.as_array().is_some_and(|rows| !rows.is_empty())
            })
            .map(|(language, _)| language.clone())
            .take(128)
            .collect();
        Ok(Self {
            url,
            title,
            captions,
            clips: Vec::new(),
            duration,
            extractor,
            streams,
            choices,
            size,
        })
    }
}

fn configure_proxy(cmd: &mut Command, url: &Url, proxy: &str) -> Result<()> {
    let proxy = crate::proxy::normalize(proxy)?;
    if !proxy.is_empty() {
        cmd.arg("--proxy").arg(&proxy);
        // Keep subprocesses such as FFmpeg on the same proxy as yt-dlp.
        for key in [
            "http_proxy",
            "HTTP_PROXY",
            "https_proxy",
            "HTTPS_PROXY",
            "all_proxy",
            "ALL_PROXY",
        ] {
            cmd.env(key, &proxy);
        }
        cmd.env_remove("no_proxy").env_remove("NO_PROXY");
    } else if matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) {
        cmd.args(["--proxy", ""]);
    }
    Ok(())
}

fn command(url: &Url, proxy: &str) -> Result<Command> {
    let tools = crate::runtime::Paths::discover();
    let ytdlp = tools.extractor.context(t("video_install"))?;
    ensure!(tools.ffmpeg, t("video_ffmpeg"));
    let dirs = tools.search;
    let mut cmd = Command::new(ytdlp);
    cmd.env("PATH", env::join_paths(dirs)?)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-warnings",
            "--no-colors",
            "--no-exec",
            "--socket-timeout",
            "14",
            "--retries",
            "2",
            "--extractor-retries",
            "2",
            "--match-filter",
            "!is_live",
        ]);
    configure_proxy(&mut cmd, url, proxy)?;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    Ok(cmd)
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_some() {
            return;
        }
        // Stop any FFmpeg remuxer in the same process tree before cleanup.
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.0.id() as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill.exe")
                .args(["/PID", &self.0.id().to_string(), "/T", "/F"])
                .creation_flags(0x08000000)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn web_url(raw: &str) -> Result<Url> {
    let url = parse_url(raw.trim())?;
    ensure!(matches!(url.scheme(), "http" | "https"), t("video_url"));
    Ok(url)
}

pub fn inspect(raw: &str, playlist: bool, cancelled: &AtomicBool, proxy: &str) -> Result<Preview> {
    let url = web_url(raw)?;
    let mut file = tempfile::tempfile()?;
    let errors = tempfile::tempfile()?;
    let mut cmd = command(&url, proxy)?;
    if playlist {
        cmd.args([
            "--yes-playlist",
            "--flat-playlist",
            "--playlist-items",
            "1:50",
            "-J",
        ]);
    } else {
        cmd.args(["--no-playlist", "--playlist-items", "1", "-j"]);
    }
    let mut child = Process(
        cmd.stderr(errors.try_clone()?)
            .args(["--skip-download", "--no-progress", "--", url.as_str()])
            .stdout(file.try_clone()?)
            .spawn()
            .context(t("video_install"))?,
    );
    let start = Instant::now();
    const MAX: u64 = 24 * 1024 * 1024;
    loop {
        ensure!(!cancelled.load(Ordering::Relaxed), t("cancel"));
        ensure!(start.elapsed() < Duration::from_secs(65), t("timeout"));
        ensure!(file.metadata()?.len() <= MAX, t("video_error"));
        if let Some(status) = child.0.try_wait()? {
            if !status.success() {
                bail!(diagnostic(&errors, "video_error"));
            }
            break;
        }
        thread::sleep(Duration::from_millis(60));
    }
    file.rewind()?;
    let mut buf = Vec::new();
    file.take(MAX + 1).read_to_end(&mut buf)?;
    ensure!(
        !buf.is_empty() && buf.len() <= MAX as usize,
        t("video_error")
    );
    if playlist {
        Preview::playlist(&buf, url.into())
    } else {
        Preview::parse(&buf, url.into())
    }
}

// Classify process errors without displaying or recording the URL, headers,
// temporary access parameters, full command line or browser account names.
fn diagnostic(mut file: &fs::File, fallback: &'static str) -> &'static str {
    let mut raw = Vec::new();
    let _ = file.rewind();
    let _ = file.take(64 * 1024).read_to_end(&mut raw);
    let message = String::from_utf8_lossy(&raw).to_ascii_lowercase();
    if message.contains("drm") {
        t("drm")
    } else if [
        "sign in",
        "log in",
        "login required",
        "logged-in",
        "authentication required",
        "requires authentication",
        "cookies-from-browser",
    ]
    .iter()
    .any(|part| message.contains(part))
    {
        t("video_login")
    } else if message.contains("unsupported url") {
        t("video_unsupported")
    } else if message.contains("not available in your country")
        || message.contains("geo-restricted")
    {
        t("video_region")
    } else if message.contains("http error 403") {
        t("video_denied")
    } else if message.contains("http error 404") {
        t("missing")
    } else if message.contains("timed out") {
        t("timeout")
    } else {
        t(fallback)
    }
}

#[derive(Default, Clone, Copy)]
struct Meter {
    done: u64,
    total: u64,
    speed: u64,
}

pub struct Job {
    child: Process,
    errors: fs::File,
    state: Arc<Mutex<Meter>>,
}

impl Job {
    pub fn start(
        task: &Download,
        quality: Quality,
        fragments: u8,
        limit: u32,
        proxy: &str,
    ) -> Result<Self> {
        let url = web_url(&task.url)?;
        let mut cmd = command(&url, proxy)?;
        quality.options(&mut cmd);
        let errors = tempfile::tempfile()?;
        cmd.stderr(errors.try_clone()?)
            .args(["--no-playlist", "--playlist-items", "1"]);
        if let Some(code) = &task.captions {
            ensure!(
                caption_code(code) && quality.extension() == "mp4",
                t("subtitle_invalid")
            );
            cmd.args(["--embed-subs", "--sub-langs", code]);
        }
        let dir = task.part();
        if !dir.exists() {
            fs::create_dir(&dir)?;
        }
        ensure!(dir.is_dir() && !dir.is_symlink(), t("unsafe_path"));
        for entry in fs::read_dir(&dir)? {
            ensure!(entry?.file_type()?.is_file(), t("unsafe_path"));
        }
        let state = Arc::new(Mutex::new(Meter::default()));
        let meter = state.clone();
        if limit > 0 {
            cmd.args(["--limit-rate", &format!("{limit}K")]);
        }
        let mut child=Process(cmd.current_dir(&dir)
            .args(["--continue","--no-overwrites","--no-simulate","--abort-on-unavailable-fragments",
                "--concurrent-fragments",&fragments.min(8).to_string(),"--newline","--progress",
                "--progress-delta","0.3","--progress-template",
                "download:JF %(progress.downloaded_bytes)s %(progress.total_bytes,progress.total_bytes_estimate)s %(progress.speed)s",
                "-o","media.%(ext)s","--",url.as_str()])
            .stdout(Stdio::piped()).spawn().context(t("video_install"))?);
        let stdout = child.0.stdout.take().context(t("video_error"))?;
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(line) = line.strip_prefix("JF ") {
                    let mut values = line
                        .split_whitespace()
                        .map(|v| v.parse::<f64>().unwrap_or(0.) as u64);
                    if let (Some(done), Some(total), Some(speed)) =
                        (values.next(), values.next(), values.next())
                        && let Ok(mut m) = meter.lock()
                    {
                        *m = Meter { done, total, speed };
                    }
                }
            }
        });
        Ok(Self {
            child,
            state,
            errors,
        })
    }

    pub fn poll(&mut self, task: &mut Download) -> Result<bool> {
        if let Ok(m) = self.state.lock() {
            task.done = m.done;
            task.total = m.total;
            task.speed = m.speed;
        }
        if let Some(status) = self.child.0.try_wait()? {
            if !status.success() {
                bail!(diagnostic(&self.errors, "video_failure"));
            }
            // The final container size can differ from the sum of its streams.
            task.total = 0;
            return Ok(true);
        }
        Ok(false)
    }
}

#[test]
fn extractor_proxy_overrides_loopback_only_when_configured() {
    let local = Url::parse("http://127.0.0.1/media").unwrap();
    let remote = Url::parse("https://example.org/media").unwrap();
    let mut cmd = Command::new("yt-dlp");
    configure_proxy(&mut cmd, &remote, "").unwrap();
    assert_eq!(cmd.get_args().count(), 0);
    assert_eq!(cmd.get_envs().count(), 0);
    configure_proxy(&mut cmd, &local, "").unwrap();
    assert!(cmd.get_args().eq(["--proxy", ""]));

    let mut cmd = Command::new("yt-dlp");
    assert!(configure_proxy(&mut cmd, &local, "secret@host:80").is_err());
    configure_proxy(&mut cmd, &local, "proxy.test:80").unwrap();
    assert!(cmd.get_args().eq(["--proxy", "http://proxy.test:80"]));
    assert!(
        cmd.get_envs()
            .any(|(key, value)| key.eq_ignore_ascii_case("NO_PROXY") && value.is_none())
    );
}
