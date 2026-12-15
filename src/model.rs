use crate::{
    i18n::t,
    torrent::{self, PeerTask, Torrent},
};
use anyhow::{Context, Result, bail, ensure};
use directories::{ProjectDirs, UserDirs};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use url::Url;
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub directory: PathBuf,
    pub parallel: u8,
    pub connections: u8,
    pub limit_kib: u32,
    pub dark: bool,
    pub feeds: Vec<String>,
    pub language: crate::i18n::Language,
    /// Percentage of the desktop visible through the window tint. Zero is opaque.
    pub glass: u8,
}

impl Default for Settings {
    fn default() -> Self {
        let directory = UserDirs::new()
            .map(|u| u.download_dir().unwrap_or(u.home_dir()).to_owned())
            .unwrap_or_else(std::env::temp_dir);
        Self {
            directory,
            parallel: 3,
            connections: 8,
            limit_kib: 0,
            dark: true,
            feeds: Vec::new(),
            language: Default::default(),
            glass: 28,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Status {
    Queued,
    Active,
    Paused,
    Failed,
    Complete,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => t("active"),
            Self::Paused => t("paused"),
            Self::Complete => t("complete"),
            Self::Failed => t("failed"),
            Self::Queued => t("queued"),
        }
    }

    pub fn pending(self) -> bool {
        matches!(self, Self::Active | Self::Queued)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Movie,
    Music,
    Image,
    Document,
    Archive,
    Software,
    Other,
}

impl Category {
    pub const ALL: [Self; 7] = [
        Self::Movie,
        Self::Music,
        Self::Image,
        Self::Document,
        Self::Archive,
        Self::Software,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Movie => t("video"),
            Self::Music => t("audio"),
            Self::Image => t("images"),
            Self::Document => t("documents"),
            Self::Archive => t("archives"),
            Self::Software => t("apps"),
            Self::Other => t("other"),
        }
    }

    pub fn of(name: &str) -> Self {
        let ext = name.rsplit_once('.').map_or("", |(_, suffix)| suffix);
        match ext.to_ascii_lowercase().as_str() {
            "mkv" | "mp4" | "mov" | "m4v" | "flv" | "avi" | "webm" | "wmv" => Self::Movie,
            "mp3" | "m4a" | "wav" | "flac" | "aac" | "ogg" | "opus" | "aiff" => Self::Music,
            "jpg" | "jpeg" | "heic" | "png" | "svg" | "bmp" | "gif" | "webp" | "avif" => {
                Self::Image
            }
            "pdf" | "md" | "txt" | "csv" | "epub" | "doc" | "docx" | "xls" | "xlsx" | "ppt"
            | "pptx" => Self::Document,
            "7z" | "rar" | "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst" => Self::Archive,
            "exe" | "pkg" | "dmg" | "msi" | "ipa" | "apk" | "deb" | "iso" | "appimage" => {
                Self::Software
            }
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Download {
    pub id: Uuid,
    pub url: String,
    #[serde(default)]
    pub mirrors: Vec<String>,
    #[serde(default)]
    pub peer: Option<PeerTask>,
    #[serde(default)]
    pub video: Option<crate::video::Quality>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captions: Option<String>,
    #[serde(skip)]
    pub upload: u64,
    #[serde(skip)]
    pub connections: u32,
    pub name: String,
    pub directory: PathBuf,
    pub sha256: Option<String>,
    pub status: Status,
    pub total: u64,
    pub done: u64,
    pub error: Option<String>,
    pub created: u64,
    // Earlier libraries only recorded when a task was added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished: Option<u64>,
    #[serde(skip)]
    pub speed: u64,
    #[serde(skip)]
    pub gid: Option<String>,
}

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Download {
    pub fn history_time(&self) -> u64 {
        self.finished.unwrap_or(self.created)
    }

    pub fn complete(&mut self, length: u64) {
        self.total = length;
        self.done = length;
        self.status = Status::Complete;
        self.finished = Some(timestamp());
        self.gid = None;
        self.speed = 0;
        self.upload = 0;
        self.connections = 0;
    }
    pub fn path(&self) -> PathBuf {
        self.directory.join(&self.name)
    }

    pub fn part_name(&self) -> String {
        format!(".jetfetch-{}.part", self.id)
    }

    pub fn part(&self) -> PathBuf {
        self.directory.join(self.part_name())
    }

    pub fn control(&self) -> PathBuf {
        self.directory.join(format!("{}.aria2", self.part_name()))
    }

    pub fn clean_partial(&self) -> std::io::Result<()> {
        if self.peer.is_some() || self.video.is_some() {
            if self.part().try_exists()? {
                fs::remove_dir_all(self.part())?;
            }
        } else {
            for path in [self.part(), self.control()] {
                if let Err(err) = fs::remove_file(path)
                    && err.kind() != ErrorKind::NotFound
                {
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    pub fn host(&self) -> String {
        if self.peer.is_some() {
            return "BitTorrent".to_string();
        }
        Url::parse(&self.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default()
    }

    pub fn fraction(&self) -> f32 {
        if self.status == Status::Complete {
            return 1.;
        }
        if self.total == 0 {
            return 0.;
        }
        (self.done as f32 / self.total as f32).min(1.)
    }

    pub fn fail(&mut self, reason: String) {
        self.status = Status::Failed;
        self.finished = Some(timestamp());
        self.speed = 0;
        self.error = Some(reason);
        self.gid = None;
    }

    // A concurrent writer must never cause an overwrite.
    pub fn publish(&mut self, reserved: &mut HashSet<String>) -> Result<()> {
        if self.peer.is_some() {
            return Torrent::publish(self, reserved);
        }
        let part = if let Some(q) = self.video {
            let path = self.part().join(format!("media.{}", q.extension()));
            ensure!(
                path.metadata().is_ok_and(|m| m.len() > 0),
                t("video_failure")
            );
            path
        } else {
            self.part()
        };
        let meta = fs::symlink_metadata(&part).context(t("part_missing"))?;
        ensure!(meta.is_file(), t("part_type"));
        ensure!(
            self.total == 0 || meta.len() == self.total,
            t("length_error")
        );
        loop {
            match crate::publication::file(&part, &self.path()) {
                Ok(()) => break,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    self.name = available_name(&self.directory, &self.name, reserved)?;
                }
                Err(e) => return Err(e).context(t("link_error")),
            }
        }
        self.complete(meta.len());
        Ok(())
    }
}

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct Daily {
    pub count: u64,
    pub bytes: [u64; Category::ALL.len()],
}

impl Daily {
    pub fn total(&self) -> u64 {
        self.bytes.iter().sum()
    }

    pub fn record(&mut self, file: &Download) {
        self.count += 1;
        self.bytes[Category::of(&file.name) as usize] += file.total;
    }
}

pub fn today() -> jiff::civil::Date {
    jiff::Zoned::now().date()
}

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct Library {
    #[serde(default)]
    pub daily: BTreeMap<String, Daily>,
    pub settings: Settings,
    pub tasks: Vec<Download>,
}

pub(crate) fn safe_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty() && !name.starts_with('.') && name.len() <= 230,
        t("bad_name")
    );
    ensure!(
        !name.contains(['/', '\\', ':', '?', '*', '"', '<', '>', '|'])
            && !name.contains(|c: char| c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
        t("name_chars")
    );
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || (stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.as_bytes()[3].is_ascii_digit());
    ensure!(!reserved && !name.ends_with([' ', '.']), t("name_chars"));
    Ok(())
}

pub(crate) fn available_name(
    directory: &Path,
    name: &str,
    reserved: &mut HashSet<String>,
) -> Result<String> {
    safe_name(name)?;
    let (stem, suffix) = name
        .rfind('.')
        .filter(|&i| name.len() - i <= 64)
        .map_or((name, ""), |i| name.split_at(i));
    for n in 0..10000 {
        let candidate = if n == 0 {
            name.into()
        } else {
            // Generated names must still pass the same check after a restart.
            let tail = format!(" ({n}){suffix}");
            let end = stem.floor_char_boundary(230 - tail.len());
            format!("{}{tail}", &stem[..end])
        };
        let path = directory.join(&candidate);
        let key = path.to_string_lossy().to_lowercase();
        if !reserved.contains(&key) && !path.try_exists()? && !path.is_symlink() {
            reserved.insert(key);
            return Ok(candidate);
        }
    }
    bail!(t("many_names"))
}

pub(crate) fn parse_url(raw: &str) -> Result<Url> {
    ensure!(
        raw.len() < 16384 && !raw.contains(char::is_control),
        t("long_link")
    );
    let mut url = Url::parse(raw).context(t("bad_link"))?;
    if url.scheme() == "magnet" {
        torrent::magnet(&url)?;
        return Ok(url);
    }
    ensure!(
        matches!(url.scheme(), "http" | "https" | "ftp") && url.host_str().is_some(),
        t("protocol")
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        t("credentials")
    );
    url.set_fragment(None);
    Ok(url)
}

pub struct Batch {
    pub links: String,
    pub name: String,
    pub checksum: String,
    pub directory: PathBuf,
    pub paused: bool,
    pub mirrors: bool,
    pub torrent: Option<std::sync::Arc<Torrent>>,
    pub video: Option<crate::video::Quality>,
    pub captions: Option<String>,
    pub clips: Vec<crate::video::Clip>,
}

impl Library {
    // The worker sends a full snapshot after any structural change. Between
    // snapshots each progress packet contains at most the current active set.
    pub fn apply_progress(&mut self, updates: Vec<(usize, Download)>) -> bool {
        let mut sizes_changed = false;
        for (i, item) in updates {
            if let Some(current) = self.tasks.get_mut(i)
                && current.id == item.id
            {
                sizes_changed |= current.total != item.total;
                *current = item;
            }
        }
        sizes_changed
    }
    pub fn history(&self, days: usize) -> Vec<(String, Daily)> {
        let mut day = today();
        let mut result = Vec::with_capacity(days);
        for _ in 0..days {
            let entry = self
                .daily
                .get(&day.to_string())
                .cloned()
                .unwrap_or_default();
            result.push((format!("{}/{}", day.month(), day.day()), entry));
            day = day.yesterday().expect("recent date");
        }
        result.reverse();
        result
    }
    pub fn trim_statistics(&mut self) {
        let cutoff = today()
            .checked_sub(jiff::Span::new().days(29))
            .expect("recent date")
            .to_string();
        self.daily.retain(|date, _| *date >= cutoff);
    }

    pub fn reserved(&self) -> HashSet<String> {
        self.tasks
            .iter()
            .filter(|item| item.status != Status::Complete)
            .map(|item| item.path().to_string_lossy().to_lowercase())
            .collect()
    }

    // Validate a batch in full before accepting any task.
    pub fn prepare(&self, batch: Batch) -> Result<Vec<Download>> {
        let local = batch.torrent.as_ref();
        let source = local.map(|meta| format!("magnet:?xt=urn:btih:{}", meta.hash));
        let list = !batch.clips.is_empty();
        if list {
            ensure!(
                batch.video.is_some()
                    && batch.clips.len() <= 50
                    && local.is_none()
                    && batch.links.is_empty(),
                t("not_playlist")
            );
        }
        let playlist = list.then(|| {
            batch
                .clips
                .iter()
                .map(|c| c.url.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        });
        let lines: Vec<_> = source
            .as_deref()
            .or(playlist.as_deref())
            .unwrap_or(&batch.links)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        ensure!(!lines.is_empty(), t("empty"));
        ensure!(lines.len() <= 100, t("too_many"));
        let name = batch.name.trim();
        if let Some(q) = batch.video {
            ensure!(
                (lines.len() == 1 || list && lines.len() == batch.clips.len())
                    && local.is_none()
                    && !batch.mirrors
                    && batch.checksum.is_empty()
                    && (list || name.ends_with(&format!(".{}", q.extension()))),
                t("video_url")
            );
            for line in &lines {
                crate::video::web_url(line)?;
            }
        }
        if let Some(code) = &batch.captions {
            ensure!(
                crate::video::caption_code(code)
                    && batch.video.is_some_and(|q| q.extension() == "mp4")
                    && !list,
                t("subtitle_invalid")
            );
        }
        let checksum = batch.checksum.trim().to_ascii_lowercase();
        ensure!(
            batch.mirrors || lines.len() == 1 || (name.is_empty() && checksum.is_empty()),
            t("single_only")
        );
        ensure!(
            checksum.is_empty()
                || (checksum.len() == 64 && checksum.bytes().all(|b| b.is_ascii_hexdigit())),
            t("hash_format")
        );
        ensure!(
            batch.directory.is_absolute() && batch.directory.is_dir(),
            t("bad_folder")
        );
        let mut urls: HashSet<_> = self
            .tasks
            .iter()
            .filter(|t| t.status != Status::Complete)
            .map(|t| t.url.clone())
            .collect();
        let mut reserved = self.reserved();
        let mut tasks: Vec<Download> = Vec::new();
        let mut hashes: HashSet<_> = self
            .tasks
            .iter()
            .filter(|d| d.status != Status::Complete)
            .filter_map(|d| d.peer.as_ref().map(|p| p.hash.clone()))
            .collect();
        ensure!(!batch.mirrors || lines.len() > 1, t("bad_mirror"));
        for (i, raw) in lines.iter().enumerate() {
            let url =
                parse_url(raw).map_err(|e| anyhow::anyhow!("{} {} · {e}", t("line"), i + 1))?;
            ensure!(
                urls.insert(url.to_string()),
                "{} {} · {}",
                t("line"),
                i + 1,
                t("duplicate")
            );
            let mut peer = None;
            let mut display = batch
                .video
                .and_then(|q| batch.clips.get(i).map(|clip| q.filename(&clip.title)));
            if url.scheme() == "magnet" {
                ensure!(!batch.mirrors, t("bad_mirror"));
                ensure!(name.is_empty() && checksum.is_empty(), t("bt_name"));
                let (filename, hash) = torrent::magnet(&url)?;
                ensure!(hashes.insert(hash.clone()), t("duplicate"));
                display = Some(local.map_or(filename, |meta| meta.name.clone()));
                let selected = local.map_or_else(Vec::new, |meta| meta.selected());
                ensure!(local.is_none() || !selected.is_empty(), t("bt_select"));
                peer = Some(PeerTask {
                    hash,
                    selected,
                    ready: local.is_some(),
                    manifest: local.map(|meta| meta.manifest()).unwrap_or_default().into(),
                    bitfield: String::new(),
                    live: Default::default(),
                    uploaded: 0,
                });
            }
            if batch.mirrors && i > 0 {
                tasks[0].mirrors.push(url.to_string());
                continue;
            }
            let segment = url
                .path_segments()
                .and_then(|mut s| s.next_back())
                .unwrap_or_default();
            let decoded = percent_decode_str(segment).decode_utf8_lossy();
            let filename = if let Some(ref s) = display {
                s.as_str()
            } else if !name.is_empty() {
                name
            } else if decoded.trim().is_empty() {
                "download"
            } else {
                decoded.trim()
            };
            safe_name(filename)?;
            tasks.push(Download {
                id: Uuid::new_v4(),
                url: url.to_string(),
                mirrors: Vec::new(),
                peer,
                video: batch.video,
                captions: batch.captions.clone(),
                upload: 0,
                connections: 0,
                name: available_name(&batch.directory, filename, &mut reserved)?,
                directory: batch.directory.clone(),
                sha256: (!checksum.is_empty()).then(|| checksum.clone()),
                status: if batch.paused {
                    Status::Paused
                } else {
                    Status::Queued
                },
                total: 0,
                done: 0,
                speed: 0,
                error: None,
                gid: None,
                created: timestamp(),
                finished: None,
            });
        }
        if let Some(meta) = local {
            meta.cache(&tasks[0])?;
        }
        Ok(tasks)
    }
}

pub struct Store {
    file: PathBuf,
    lock: File,
}

impl Drop for Store {
    fn drop(&mut self) {
        // Unlock before close so a concurrent child spawn cannot delay a restart.
        let _ = self.lock.unlock();
    }
}

impl Store {
    pub fn location() -> Result<PathBuf> {
        if let Some(path) = std::env::var_os("JETFETCH_HOME") {
            return Ok(path.into());
        }
        Self::default_location()
    }
    pub fn default_location() -> Result<PathBuf> {
        Ok(ProjectDirs::from("app", "jetfetch", "JetFetch")
            .context(t("no_home"))?
            .data_local_dir()
            .to_owned())
    }

    pub fn open(dir: &Path) -> Result<(Self, Library)> {
        fs::create_dir_all(dir)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("app.lock"))?;
        lock.try_lock().context(t("locked"))?;
        let file = dir.join("library.json");
        let mut library: Library = match fs::read(&file) {
            Ok(input) => serde_json::from_slice(&input).context(t("corrupt"))?,
            Err(e) if e.kind() == ErrorKind::NotFound => Library::default(),
            Err(e) => return Err(e.into()),
        };
        library.trim_statistics();
        let settings = &library.settings;
        ensure!(
            (1..=12).contains(&settings.parallel)
                && (1..=16).contains(&settings.connections)
                && settings.glass <= 55,
            t("setting_range")
        );
        for item in &mut library.tasks {
            safe_name(&item.name)?;
            let url = parse_url(&item.url)?;
            ensure!(
                (url.scheme() == "magnet") == item.peer.is_some(),
                t("bad_magnet")
            );
            if let Some(q) = item.video {
                ensure!(
                    matches!(url.scheme(), "http" | "https")
                        && item.name.ends_with(&format!(".{}", q.extension())),
                    t("video_url")
                );
            }
            if let Some(peer) = &item.peer {
                ensure!(torrent::magnet(&url)?.1 == peer.hash, t("bad_magnet"));
            }
            for mirror in &item.mirrors {
                ensure!(parse_url(mirror)?.scheme() != "magnet", t("bad_mirror"));
            }
            ensure!(item.directory.is_absolute(), t("bad_path"));
            if item.status == Status::Active {
                item.status = Status::Queued;
            }
            if let Some(code) = &item.captions {
                ensure!(
                    crate::video::caption_code(code)
                        && item.video.is_some_and(|q| q.extension() == "mp4"),
                    t("subtitle_invalid")
                );
            }
        }
        Ok((Self { file, lock }, library))
    }

    pub fn save(&self, library: &Library) -> Result<()> {
        let mut temp = NamedTempFile::new_in(self.file.parent().unwrap())?;
        {
            let mut output = BufWriter::with_capacity(128 * 1024, temp.as_file_mut());
            serde_json::to_writer(&mut output, library)?;
            output.flush()?;
        }
        temp.as_file().sync_all()?;
        temp.persist(&self.file)?;
        Ok(())
    }
}
