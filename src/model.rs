use crate::i18n::t;
use anyhow::{Context, Result, bail, ensure};
use directories::{ProjectDirs, UserDirs};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::ErrorKind,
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
    pub name: String,
    pub directory: PathBuf,
    pub sha256: Option<String>,
    pub status: Status,
    pub total: u64,
    pub done: u64,
    pub error: Option<String>,
    pub created: u64,
    #[serde(skip)]
    pub speed: u64,
    #[serde(skip)]
    pub gid: Option<String>,
}

impl Download {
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

    pub fn host(&self) -> String {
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
        self.speed = 0;
        self.error = Some(reason);
        self.gid = None;
    }

    // Link first: another process creating the destination while we download
    // must never cause an overwrite. Both paths live on the same volume.
    pub fn publish(&mut self, reserved: &mut HashSet<String>) -> Result<()> {
        let part = self.part();
        let meta = fs::symlink_metadata(&part).context(t("part_missing"))?;
        ensure!(meta.is_file(), t("part_type"));
        ensure!(
            self.total == 0 || meta.len() == self.total,
            t("length_error")
        );
        loop {
            match fs::hard_link(&part, self.path()) {
                Ok(()) => break,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    self.name = available_name(&self.directory, &self.name, reserved)?;
                }
                Err(e) => return Err(e).context(t("link_error")),
            }
        }
        self.total = meta.len();
        self.done = self.total;
        self.status = Status::Complete;
        self.gid = None;
        self.speed = 0;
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

fn safe_name(name: &str) -> Result<()> {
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
    Ok(())
}

fn available_name(directory: &Path, name: &str, reserved: &mut HashSet<String>) -> Result<String> {
    let (stem, suffix) = name.rfind('.').map_or((name, ""), |i| name.split_at(i));
    for n in 0..10000 {
        let candidate = if n == 0 {
            name.into()
        } else {
            format!("{stem} ({n}){suffix}")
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

fn parse_url(raw: &str) -> Result<Url> {
    ensure!(
        raw.len() < 16384 && !raw.contains(char::is_control),
        t("long_link")
    );
    let mut url = Url::parse(raw).context(t("bad_link"))?;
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
}

impl Library {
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
    pub fn trim_history(&mut self) {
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
        let lines: Vec<_> = batch
            .links
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        ensure!(!lines.is_empty(), t("empty"));
        ensure!(lines.len() <= 100, t("too_many"));
        let name = batch.name.trim();
        let checksum = batch.checksum.trim().to_ascii_lowercase();
        ensure!(
            lines.len() == 1 || (name.is_empty() && checksum.is_empty()),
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
        let mut tasks = Vec::new();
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
            let segment = url
                .path_segments()
                .and_then(|mut s| s.next_back())
                .unwrap_or_default();
            let decoded = percent_decode_str(segment).decode_utf8_lossy();
            let filename = if !name.is_empty() {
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
                created: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            });
        }
        Ok(tasks)
    }
}

pub struct Store {
    file: PathBuf,
    _lock: File,
}

impl Store {
    pub fn location() -> Result<PathBuf> {
        if let Some(path) = std::env::var_os("JETFETCH_HOME") {
            return Ok(path.into());
        }
        Ok(ProjectDirs::from("app", "jetfetch", "JetFetch")
            .context(t("no_home"))?
            .data_local_dir()
            .to_owned())
    }

    pub fn open(dir: &Path) -> Result<(Self, Library)> {
        fs::create_dir_all(dir)?;
        let lock = File::create(dir.join("app.lock"))?;
        lock.try_lock().context(t("locked"))?;
        let file = dir.join("library.json");
        let mut library: Library = match File::open(&file) {
            Ok(input) => serde_json::from_reader(input).context(t("corrupt"))?,
            Err(e) if e.kind() == ErrorKind::NotFound => Library::default(),
            Err(e) => return Err(e.into()),
        };
        library.trim_history();
        let settings = &library.settings;
        ensure!(
            (1..=12).contains(&settings.parallel)
                && (1..=16).contains(&settings.connections)
                && settings.glass <= 55,
            t("setting_range")
        );
        for item in &mut library.tasks {
            safe_name(&item.name)?;
            parse_url(&item.url)?;
            ensure!(item.directory.is_absolute(), t("bad_path"));
            if item.status == Status::Active {
                item.status = Status::Queued;
            }
            if item.status == Status::Complete {
                // Recovery after a quit between saving completion and unlinking the staging file.
                if item.path().is_file() {
                    let _ = fs::remove_file(item.part());
                }
            }
        }
        Ok((Self { file, _lock: lock }, library))
    }

    pub fn save(&self, library: &Library) -> Result<()> {
        let mut temp = NamedTempFile::new_in(self.file.parent().unwrap())?;
        serde_json::to_writer_pretty(&mut temp, library)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.file)?;
        Ok(())
    }
}
