//! Chrome Native Messaging and command-line imports share a per-profile inbox.
//! Incoming requests only open an editor. Native messages never accept paths.
use crate::{
    model::{Store, parse_url},
    video::web_url,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use uuid::Uuid;

const ORIGIN: &str = "chrome-extension://niahaeammkelemlpjaebbjiimpidhkno/";
const MAX: usize = 64 * 1024;
const HOST: &str = "app.jetfetch.bridge";

fn host_path() -> Result<PathBuf> {
    let base = directories::BaseDirs::new().context(crate::i18n::t("no_home"))?;
    #[cfg(target_os = "macos")]
    let dir = base
        .home_dir()
        .join("Library/Application Support/Google/Chrome");
    #[cfg(target_os = "windows")]
    let dir = base.data_local_dir().join("JetFetch");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let dir = base.config_dir().join("google-chrome");
    Ok(dir
        .join("NativeMessagingHosts")
        .join(format!("{HOST}.json")))
}

fn write_host(path: &Path, exe: &Path) -> Result<()> {
    let folder = path.parent().context("Missing manifest directory")?;
    ensure!(
        !path.is_symlink() && exe.is_absolute() && exe.is_file(),
        "Invalid native host path"
    );
    if path.exists() {
        let old: serde_json::Value =
            serde_json::from_reader(fs::File::open(path)?.take(MAX as u64))?;
        ensure!(old["name"] == HOST, "Another native host uses this path");
    }
    fs::create_dir_all(folder)?;
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer_pretty(
        &mut temp,
        &serde_json::json!({
            "name":HOST,"description":"JetFetch desktop bridge","type":"stdio","path":exe,"allowed_origins":[ORIGIN]
        }),
    )?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

pub fn register_chrome() -> Result<()> {
    let path = host_path()?;
    let executable = env::current_exe()?;
    #[cfg(target_os = "macos")]
    ensure!(
        !executable
            .components()
            .any(|v| v.as_os_str() == "AppTranslocation"),
        "Move JetFetch to Applications first"
    );
    write_host(&path, &executable)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let root = env::var_os("SystemRoot").context("Missing Windows directory")?;
        let registry = PathBuf::from(root).join("System32/reg.exe");
        let status = Command::new(registry)
            .args([
                "add",
                &format!(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\{HOST}"),
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
            ])
            .arg(path)
            .arg("/f")
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        ensure!(status.success(), "Could not register Chrome host");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn opened(urls: Vec<String>) {
    let Ok(root) = Store::location() else {
        return;
    };
    for raw in urls.into_iter().take(100) {
        let Ok(url) = url::Url::parse(&raw) else {
            continue;
        };
        let request = match url.scheme() {
            "magnet" => Import::Direct { links: vec![raw] },
            "file" => {
                let Ok(path) = url.to_file_path() else {
                    continue;
                };
                Import::Local { path }
            }
            _ => continue,
        };
        if request.validate(true).is_ok() {
            let _ = enqueue(&root, &request);
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub enum Import {
    Show,
    Direct { links: Vec<String> },
    Video { url: String },
    Local { path: PathBuf },
}

impl Import {
    fn validate(&self, local: bool) -> Result<()> {
        match self {
            Self::Show => ensure!(local, "Expected a local launch"),
            Self::Direct { links } => {
                ensure!((1..=100).contains(&links.len()), "Invalid link count");
                for link in links {
                    parse_url(link)?;
                }
            }
            Self::Video { url } => {
                web_url(url)?;
            }
            Self::Local { path } => {
                ensure!(
                    local
                        && path.is_absolute()
                        && path
                            .extension()
                            .is_some_and(|s| s.eq_ignore_ascii_case("torrent")),
                    "Invalid torrent path"
                );
            }
        }
        Ok(())
    }
    fn from_args(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<Option<Self>> {
        let Some(first) = args.next() else {
            return Ok(None);
        };
        let path = PathBuf::from(&first);
        let input = if first == "--video" {
            Self::Video {
                url: args.next().context("Missing URL")?.to_string_lossy().into(),
            }
        } else if let Ok(url) = url::Url::parse(&first.to_string_lossy())
            && url.scheme() == "file"
        {
            // Desktop launchers may supply a local file URI instead of a path.
            ensure!(
                url.host_str().is_none() && url.query().is_none() && url.fragment().is_none(),
                "Expected a local file URI"
            );
            let path = url
                .to_file_path()
                .map_err(|_| anyhow::anyhow!("Invalid file URI"))?;
            ensure!(path.is_file(), "Missing torrent file");
            Self::Local {
                path: fs::canonicalize(path)?,
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
            && path.is_file()
        {
            Self::Local {
                path: fs::canonicalize(path)?,
            }
        } else if first.to_string_lossy().starts_with('-') {
            return Ok(None);
        } else {
            Self::Direct {
                links: std::iter::once(first)
                    .chain(args)
                    .map(|s| s.to_string_lossy().into())
                    .collect(),
            }
        };
        input.validate(true)?;
        Ok(Some(input))
    }
}

fn read_message(mut input: impl Read) -> Result<Import> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_ne_bytes(len) as usize;
    ensure!((1..=MAX).contains(&len), "Request exceeds 64 KiB");
    let mut buffer = vec![0; len];
    input.read_exact(&mut buffer)?;
    let request: Import = serde_json::from_slice(&buffer)?;
    request.validate(false)?;
    Ok(request)
}

fn enqueue(root: &Path, request: &Import) -> Result<bool> {
    let inbox = root.join("inbox");
    fs::create_dir_all(&inbox)?;
    ensure!(!inbox.is_symlink(), "Unsafe inbox");
    let mut file = tempfile::NamedTempFile::new_in(&inbox)?;
    serde_json::to_writer(&mut file, request)?;
    ensure!(
        file.as_file().metadata()?.len() <= MAX as u64,
        "Import too large"
    );
    file.as_file().sync_all()?;
    let prefix = if matches!(request, Import::Show) {
        "show-"
    } else {
        ""
    };
    crate::publication::commit_temp(
        file,
        &inbox.join(format!("{prefix}{}.json", Uuid::new_v4())),
    )?;
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("app.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

fn native(root: &Path) -> Result<()> {
    let request = read_message(io::stdin().lock())?;
    if enqueue(root, &request)? {
        let mut cmd = Command::new(env::current_exe()?);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x00000200);
        }
        // The desktop application must outlive this one-shot host.
        #[allow(clippy::zombie_processes)]
        let _desktop = cmd.spawn()?;
    }
    Ok(())
}

pub fn startup(root: &Path) -> Result<bool> {
    if let Some(arg) = env::args_os().nth(1).and_then(|s| s.into_string().ok())
        && arg.starts_with("chrome-extension://")
    {
        let ok = arg == ORIGIN && native(root).is_ok();
        let bytes = serde_json::to_vec(&serde_json::json!({"ok":ok}))?;
        let mut output = io::stdout().lock();
        output.write_all(&(bytes.len() as u32).to_ne_bytes())?;
        output.write_all(&bytes)?;
        output.flush()?;
        return Ok(false);
    }
    if let Some(input) = Import::from_args(env::args_os().skip(1))? {
        return enqueue(root, &input);
    }
    Ok(true)
}

/// Launching the application again (e.g. from the Windows Start menu) should
/// restore the existing window even if it is hidden in the notification area.
#[cfg(any(target_os = "macos", windows))]
pub fn reopen(root: &Path, error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<std::fs::TryLockError>(),
        Some(std::fs::TryLockError::WouldBlock)
    ) && matches!(enqueue(root, &Import::Show), Ok(false))
}

#[derive(Default)]
pub struct Inbox {
    waiting: Option<(PathBuf, Import)>,
}

impl Inbox {
    pub fn poll(&mut self) -> bool {
        Store::location().is_ok_and(|root| self.poll_at(&root))
    }

    // A blocked editor keeps its next import on disk. Only new wake requests
    // need to be read while that import waits.
    fn poll_at(&mut self, root: &Path) -> bool {
        let inbox = root.join("inbox");
        let mut wake = false;
        for path in pending(&inbox, self.waiting.is_some()) {
            let Ok(file) = fs::File::open(&path) else {
                continue;
            };
            let Some(input) = serde_json::from_reader::<_, Import>(file.take(MAX as u64 + 1))
                .ok()
                .filter(|input| input.validate(true).is_ok())
            else {
                let _ = fs::remove_file(path);
                continue;
            };
            if matches!(input, Import::Show) {
                wake |= fs::remove_file(path).is_ok();
            } else if self.waiting.is_none() {
                self.waiting = Some((path, input));
                wake = true;
                break;
            }
        }
        wake
    }

    pub fn take(&mut self) -> Option<Import> {
        let (path, _) = self.waiting.as_ref()?;
        match fs::remove_file(path) {
            Ok(()) => self.waiting.take().map(|(_, input)| input),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.waiting = None;
                None
            }
            Err(_) => None,
        }
    }
}

fn pending(inbox: &Path, wake_only: bool) -> Vec<PathBuf> {
    if inbox.is_symlink() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(inbox) else {
        return Vec::new();
    };
    let is_wake = |entry: &fs::DirEntry| entry.file_name().to_string_lossy().starts_with("show-");
    let mut pending = entries
        .flatten()
        .filter(|entry| {
            (!wake_only || is_wake(entry))
                && entry.path().extension().is_some_and(|e| e == "json")
                && entry.file_type().is_ok_and(|ty| ty.is_file())
        })
        .collect::<Vec<_>>();
    pending.sort_by_cached_key(|e| (!is_wake(e), e.metadata().and_then(|m| m.modified()).ok()));
    pending.into_iter().map(|entry| entry.path()).collect()
}

#[test]
fn blocked_import_survives_relaunch_and_keeps_queue_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut inbox = Inbox::default();
    let count = || fs::read_dir(root.join("inbox")).unwrap().count();
    enqueue(
        root,
        &Import::Direct {
            links: vec!["https://example.org/first".into()],
        },
    )
    .unwrap();
    assert!(inbox.poll_at(root));
    assert!(!inbox.poll_at(root));
    enqueue(
        root,
        &Import::Video {
            url: "https://example.org/second".into(),
        },
    )
    .unwrap();
    assert!(!inbox.poll_at(root));
    for _ in 0..2 {
        enqueue(root, &Import::Show).unwrap();
        assert!(inbox.poll_at(root));
        assert_eq!(count(), 2);
        assert!(!inbox.poll_at(root));
    }
    assert!(matches!(inbox.take(), Some(Import::Direct { .. })));
    assert!(inbox.poll_at(root));
    assert!(matches!(inbox.take(), Some(Import::Video { .. })));
    assert_eq!(count(), 0);
    assert!(!inbox.poll_at(root));
}

#[test]
fn simultaneous_launches_wake_once_without_consuming_an_import() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    enqueue(
        root,
        &Import::Video {
            url: "https://example.org/video".into(),
        },
    )
    .unwrap();
    enqueue(root, &Import::Show).unwrap();
    enqueue(root, &Import::Show).unwrap();
    let mut inbox = Inbox::default();
    assert!(inbox.poll_at(root));
    assert!(!inbox.poll_at(root));
    assert_eq!(fs::read_dir(root.join("inbox")).unwrap().count(), 1);
    let mut restarted = Inbox::default();
    assert!(restarted.poll_at(root));
    assert!(matches!(restarted.take(), Some(Import::Video { .. })));
    assert!(!restarted.poll_at(root));
}

#[test]
fn native_protocol_accepts_public_links_only() {
    fn wire(raw: &str) -> Vec<u8> {
        [(raw.len() as u32).to_ne_bytes().as_slice(), raw.as_bytes()].concat()
    }
    for raw in [
        r#"{"mode":"video","url":"https://example.com/v"}"#,
        r#"{"mode":"direct","links":["https://example.com/file"]}"#,
    ] {
        assert!(read_message(wire(raw).as_slice()).is_ok());
    }
    for raw in [
        r#"{"mode":"show"}"#,
        r#"{"mode":"local","path":"/test.torrent"}"#,
        r#"{"mode":"direct","links":["file:///secret"]}"#,
        r#"{"mode":"video","url":"https://example.net","exec":"anything"}"#,
        r#"{"mode":"direct","links":[]}"#,
    ] {
        assert!(read_message(wire(raw).as_slice()).is_err());
    }
    assert!(read_message(&u32::MAX.to_ne_bytes()[..]).is_err());
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn second_launch_restores_the_profile_owner_only() {
    let root = tempfile::tempdir().unwrap();
    let (_owner, _) = Store::open(root.path()).unwrap();
    let error = Store::open(root.path()).err().unwrap();
    assert!(reopen(root.path(), &error));
    assert!(!reopen(root.path(), &anyhow::anyhow!("invalid library")));
    let inbox = fs::read_dir(root.path().join("inbox"))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(inbox.len(), 1);
    let request: Import = serde_json::from_slice(&fs::read(inbox[0].path()).unwrap()).unwrap();
    assert!(matches!(request, Import::Show));
}

#[test]
fn registered_host_is_scoped_and_does_not_replace_other_apps() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host.json");
    let executable = env::current_exe().unwrap();
    write_host(&path, &executable).unwrap();
    let read = || serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(read()["allowed_origins"], serde_json::json!([ORIGIN]));
    assert_eq!(read()["path"], serde_json::json!(executable));
    fs::write(&path, br#"{"name":"other"}"#).unwrap();
    assert!(write_host(&path, &executable).is_err());
    assert_eq!(read()["name"], "other");
}

#[test]
fn desktop_file_uris_are_local_and_torrent_only() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Deck 01.torrent");
    fs::write(&path, b"fixture").unwrap();
    let url = url::Url::from_file_path(&path).unwrap();
    let parse = |s: &str| Import::from_args([s.into()].into_iter());
    assert!(
        matches!(parse(url.as_str()).unwrap(), Some(Import::Local {path: p}) if p == fs::canonicalize(path).unwrap())
    );
    assert!(parse("file://remote.example/file.torrent").is_err());
    assert!(parse("file:///missing/file.txt").is_err());
    assert!(matches!(
        parse("https://example.org/file.torrent").unwrap(),
        Some(Import::Direct { .. })
    ));
}
