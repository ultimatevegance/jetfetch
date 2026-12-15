//! Explicit, user-initiated media imports. Never import a browser cookie jar or
//! persist extracted stream URLs. Re-resolve the original page when resuming.
use crate::{
    i18n::t,
    model::{Download, Store, parse_url},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Seek},
    path::PathBuf,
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
}

impl Preview {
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
        Ok(Self {
            url,
            title,
            duration,
            extractor,
            streams,
            choices,
            size,
        })
    }
}

fn tool_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(dir) = Store::default_location() {
        paths.push(
            dir.join("tools/video")
                .join(if cfg!(windows) { "Scripts" } else { "bin" }),
        );
    }
    if let Some(path) = env::var_os("PATH") {
        paths.extend(env::split_paths(&path).filter(|dir| dir.is_absolute()));
    }
    #[cfg(unix)]
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    paths
}

fn command(url: &Url) -> Result<Command> {
    let dirs = tool_paths();
    let find = |name: &str| {
        dirs.iter()
            .map(|p| p.join(format!("{name}{}", env::consts::EXE_SUFFIX)))
            .find(|p| p.is_file())
    };
    let ytdlp = env::var_os("JETFETCH_YTDLP")
        .map(PathBuf::from)
        .or_else(|| find("yt-dlp"))
        .context(t("video_install"))?;
    ensure!(
        find("ffmpeg").is_some() && find("ffprobe").is_some(),
        t("video_ffmpeg")
    );
    let mut cmd = Command::new(ytdlp);
    cmd.env("PATH", env::join_paths(dirs)?)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-playlist",
            "--playlist-items",
            "1",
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
    if matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) {
        cmd.args(["--proxy", ""]);
    }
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

pub fn inspect(raw: &str, cancelled: &AtomicBool) -> Result<Preview> {
    let url = web_url(raw)?;
    let mut file = tempfile::tempfile()?;
    let mut child = Process(
        command(&url)?
            .args(["--skip-download", "--no-progress", "-j", "--", url.as_str()])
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
            ensure!(status.success(), t("video_error"));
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
    Preview::parse(&buf, url.into())
}

#[derive(Default, Clone, Copy)]
struct Meter {
    done: u64,
    total: u64,
    speed: u64,
}

pub struct Job {
    child: Process,
    state: Arc<Mutex<Meter>>,
}

impl Job {
    pub fn start(task: &Download, quality: Quality, fragments: u8, limit: u32) -> Result<Self> {
        let url = web_url(&task.url)?;
        let mut cmd = command(&url)?;
        quality.options(&mut cmd);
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
        Ok(Self { child, state })
    }

    pub fn poll(&mut self, task: &mut Download) -> Result<bool> {
        if let Ok(m) = self.state.lock() {
            task.done = m.done;
            task.total = m.total;
            task.speed = m.speed;
        }
        if let Some(status) = self.child.0.try_wait()? {
            if !status.success() {
                bail!(t("video_failure"));
            }
            // The final container size can differ from the sum of its streams.
            task.total = 0;
            return Ok(true);
        }
        Ok(false)
    }
}
