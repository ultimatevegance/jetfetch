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

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub enum Import {
    Direct { links: Vec<String> },
    Video { url: String },
    Local { path: PathBuf },
}

impl Import {
    fn validate(&self, local: bool) -> Result<()> {
        match self {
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
    fn from_args() -> Result<Option<Self>> {
        let mut args = env::args_os().skip(1);
        let Some(first) = args.next() else {
            return Ok(None);
        };
        let path = PathBuf::from(&first);
        let input = if first == "--video" {
            Self::Video {
                url: args.next().context("Missing URL")?.to_string_lossy().into(),
            }
        } else if path.is_file()
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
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
    file.persist_noclobber(inbox.join(format!("{}.json", Uuid::new_v4())))?;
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
    if let Some(arg) = env::args().nth(1)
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
    if let Some(input) = Import::from_args()? {
        return enqueue(root, &input);
    }
    Ok(true)
}

pub fn next() -> Option<Import> {
    let inbox = Store::location().ok()?.join("inbox");
    if inbox.is_symlink() {
        return None;
    }
    let mut pending = fs::read_dir(inbox)
        .ok()?
        .flatten()
        .filter(|entry| {
            entry.path().extension().is_some_and(|e| e == "json")
                && entry.file_type().is_ok_and(|ty| ty.is_file())
        })
        .collect::<Vec<_>>();
    pending.sort_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    for entry in pending {
        let path = entry.path();
        let input = fs::File::open(&path)
            .ok()
            .and_then(|file| serde_json::from_reader::<_, Import>(file.take(MAX as u64 + 1)).ok());
        if fs::remove_file(path).is_ok()
            && let Some(input) = input
            && input.validate(true).is_ok()
        {
            return Some(input);
        }
    }
    None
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
        r#"{"mode":"local","path":"/test.torrent"}"#,
        r#"{"mode":"direct","links":["file:///secret"]}"#,
        r#"{"mode":"video","url":"https://example.net","exec":"anything"}"#,
        r#"{"mode":"direct","links":[]}"#,
    ] {
        assert!(read_message(wire(raw).as_slice()).is_err());
    }
    assert!(read_message(&u32::MAX.to_ne_bytes()[..]).is_err());
}
