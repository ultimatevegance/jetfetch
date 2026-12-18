//! Discover tools relative to the application. Optional video tools are installed
//! only by an explicit user action, under the local profile, without a shell.
use crate::{i18n::t, model::Store};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tempfile::tempdir_in;
use zip::ZipArchive;

pub fn bundled() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let parent = exe.parent()?;
    #[cfg(target_os = "macos")]
    if parent.ends_with("Contents/MacOS") {
        return Some(parent.parent()?.join("Helpers"));
    }
    Some(parent.join("engines"))
}

fn executable(dir: &Path, name: &str) -> Option<PathBuf> {
    let file = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    file.is_file().then_some(file)
}

pub fn aria2() -> PathBuf {
    env::var_os("ARIA2C")
        .map(PathBuf::from)
        .or_else(|| bundled().and_then(|dir| executable(&dir, "aria2c")))
        .or_else(|| {
            system_paths()
                .iter()
                .find_map(|dir| executable(dir, "aria2c"))
        })
        .unwrap_or_else(|| "aria2c".into())
}

fn system_paths() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(path) = env::var_os("PATH") {
        dirs.extend(env::split_paths(&path).filter(|dir| dir.is_absolute()));
    }
    #[cfg(unix)]
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    dirs
}

pub struct Paths {
    pub search: Vec<PathBuf>,
    pub extractor: Option<PathBuf>,
    pub ffmpeg: bool,
    pub deno: bool,
}

impl Paths {
    pub fn discover() -> Self {
        let mut search = Vec::new();
        if let Some(dir) = bundled() {
            search.push(dir);
        }
        if let Ok(home) = Store::location() {
            let tools = home.join("tools");
            for pkg in packages().into_iter().flatten() {
                search.push(tools.join(pkg.directory()));
            }
            search.push(
                tools
                    .join("video")
                    .join(if cfg!(windows) { "Scripts" } else { "bin" }),
            );
        }
        search.extend(system_paths());
        let find = |name: &str| search.iter().find_map(|dir| executable(dir, name));
        let extractor = env::var_os("JETFETCH_YTDLP")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file())
            .or_else(|| find("yt-dlp"));
        let ffmpeg = find("ffmpeg").is_some() && find("ffprobe").is_some();
        let deno = find("deno").is_some();
        Self {
            extractor,
            ffmpeg,
            deno,
            search,
        }
    }

    pub fn missing(&self) -> Vec<Package> {
        packages()
            .into_iter()
            .flatten()
            .filter(|pkg| match pkg.name {
                "yt-dlp" => self.extractor.is_none(),
                "deno" => !self.deno,
                _ => false,
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
pub struct Package {
    pub name: &'static str,
    pub version: &'static str,
    pub size_mib: u32,
    filename: &'static str,
    digest: &'static str,
}

impl Package {
    fn url(self) -> String {
        if self.name == "deno" {
            format!(
                "https://github.com/denoland/deno/releases/download/v{}/{}",
                self.version, self.filename
            )
        } else {
            format!(
                "https://github.com/yt-dlp/yt-dlp/releases/download/{}/{}",
                self.version, self.filename
            )
        }
    }
    fn directory(self) -> String {
        format!("{}-{}-{}", self.name, self.version, &self.digest[..12])
    }
}

// Digests are pinned to specific upstream artifacts. A newer release can
// never silently replace the code a user chose to install.
fn packages() -> [Option<Package>; 2] {
    let (yt, deno) = match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64" | "x86_64") => {
            let deno = if cfg!(target_arch = "aarch64") {
                (
                    "deno-aarch64-apple-darwin.zip",
                    "09a92f9c78ae8f6215631156dd5585f038aa81f9e20d185d6f8a7dcfe925e17f",
                    38,
                )
            } else {
                (
                    "deno-x86_64-apple-darwin.zip",
                    "a9b39ef1fb1839eb3a5c37573f3967ce43be4ea0cc0592cacec7a924b2f9e6cb",
                    43,
                )
            };
            (
                (
                    "yt-dlp_macos.zip",
                    "29148ce37b511c90c7df1972b0c42746b20eef22dfc307224a1364ca3b5e1991",
                    54,
                ),
                deno,
            )
        }
        ("windows", "x86_64") => (
            (
                "yt-dlp_win.zip",
                "838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7",
                23,
            ),
            (
                "deno-x86_64-pc-windows-msvc.zip",
                "efdeb5d780faba02b4af2dddaaae6b360c188f97f0e43774df56e0240b7aeade",
                43,
            ),
        ),
        ("linux", "x86_64") => (
            (
                "yt-dlp_linux.zip",
                "37490532c844b62736f0625b355ef7af7f9006ffc7a7fcb51a4a0edd07294367",
                40,
            ),
            (
                "deno-x86_64-unknown-linux-gnu.zip",
                "96d071a7efe3104f3aab665ea4cfd7be8268a9b0e1ecdb4648b0108da91dd909",
                42,
            ),
        ),
        _ => return [None, None],
    };
    [
        Some(Package {
            name: "yt-dlp",
            version: "2026.12.12",
            size_mib: yt.2,
            filename: yt.0,
            digest: yt.1,
        }),
        Some(Package {
            name: "deno",
            version: "2.9.9",
            size_mib: deno.2,
            filename: deno.0,
            digest: deno.1,
        }),
    ]
}

fn verified_copy(
    mut data: impl Read,
    mut output: impl Write,
    expected: &str,
    cancelled: &AtomicBool,
    mut report: impl FnMut(u64),
) -> Result<()> {
    let mut sha = Sha256::new();
    let mut count = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        ensure!(!cancelled.load(Ordering::Relaxed), t("cancel"));
        let n = data.read(&mut buf)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        ensure!(count <= 80 * 1024 * 1024, t("tool_integrity"));
        sha.update(&buf[..n]);
        output.write_all(&buf[..n])?;
        report(count);
    }
    ensure!(
        data_encoding::HEXLOWER.encode(&sha.finalize()) == expected,
        t("tool_integrity")
    );
    Ok(())
}

fn unpack(file: fs::File, dir: &Path, pkg: Package, cancelled: &AtomicBool) -> Result<()> {
    let mut archive = ZipArchive::new(file)?;
    ensure!(archive.len() <= 1024, t("tool_integrity"));
    let mut remaining = 256u64 * 1024 * 1024;
    for i in 0..archive.len() {
        ensure!(!cancelled.load(Ordering::Relaxed), t("cancel"));
        let mut entry = archive.by_index(i)?;
        let name = entry.enclosed_name().context(t("tool_integrity"))?;
        ensure!(!entry.is_symlink(), t("tool_integrity"));
        let mut path = dir.join(name);
        if entry.is_dir() {
            fs::create_dir_all(path)?;
            continue;
        }
        remaining = remaining
            .checked_sub(entry.size())
            .context(t("tool_integrity"))?;
        let main = matches!(
            entry.name()?.as_ref(),
            "yt-dlp_macos" | "yt-dlp_linux" | "yt-dlp.exe" | "deno" | "deno.exe"
        );
        if main {
            path = dir.join(format!("{}{}", pkg.name, env::consts::EXE_SUFFIX));
        }
        fs::create_dir_all(path.parent().context(t("tool_integrity"))?)?;
        let mut target = fs::File::create_new(&path)?;
        let size = entry.size();
        ensure!(
            io::copy(&mut (&mut entry).take(size + 1), &mut target)? == size,
            t("tool_integrity")
        );
        #[cfg(unix)]
        if main || entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0) {
            use std::os::unix::fs::PermissionsExt;
            target.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
    }
    ensure!(executable(dir, pkg.name).is_some(), t("tool_integrity"));
    Ok(())
}

pub fn install(
    missing: &[Package],
    cancelled: &AtomicBool,
    proxy: &str,
    mut progress: impl FnMut(u32),
) -> Result<()> {
    let tools = Store::location()?.join("tools");
    fs::create_dir_all(&tools)?;
    ensure!(!tools.is_symlink(), t("unsafe_path"));
    let mut config = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(600)))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_body(Some(Duration::from_secs(30)))
        .max_redirects(5);
    if let Some(proxy) = crate::proxy::http(proxy)? {
        config = config.proxy(Some(proxy));
    }
    let agent: ureq::Agent = crate::proxy::checked(config.build())?.into();
    let total = missing.iter().map(|p| p.size_mib).sum::<u32>().max(1);
    let mut finished = 0;
    let mut last = 0;
    for &pkg in missing {
        let dest = tools.join(pkg.directory());
        ensure!(!dest.is_symlink(), t("unsafe_path"));
        if executable(&dest, pkg.name).is_some() {
            continue;
        }
        let mut response = agent
            .get(pkg.url())
            .header(
                "User-Agent",
                concat!("JetFetch/", env!("CARGO_PKG_VERSION")),
            )
            .call()
            .map_err(|_| anyhow::anyhow!(t("tool_network")))?;
        let mut archive = tempfile::tempfile_in(&tools)?;
        verified_copy(
            response.body_mut().as_reader(),
            &mut archive,
            pkg.digest,
            cancelled,
            |done| {
                let pct = ((finished * 1024 * 1024u64 + done) * 100 / (total as u64 * 1024 * 1024))
                    .min(99) as u32;
                if last != pct {
                    last = pct;
                    progress(pct);
                }
            },
        )?;
        archive.rewind()?;
        let stage = tempdir_in(&tools)?;
        unpack(archive, stage.path(), pkg, cancelled)?;
        ensure!(!cancelled.load(Ordering::Relaxed), t("cancel"));
        fs::rename(stage.path(), &dest)?;
        finished += pkg.size_mib as u64;
    }
    progress(100);
    Ok(())
}

#[test]
fn packages_require_the_pinned_hash() {
    let cancelled = AtomicBool::new(false);
    let mut out = Vec::new();
    let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    verified_copy(&b"abc"[..], &mut out, sha, &cancelled, |_| {}).unwrap();
    assert_eq!(out, b"abc");
    assert!(verified_copy(&b"bad"[..], io::sink(), sha, &cancelled, |_| {}).is_err());
    cancelled.store(true, Ordering::Relaxed);
    assert!(verified_copy(&b"abc"[..], io::sink(), sha, &cancelled, |_| {}).is_err());
    for item in packages().into_iter().flatten() {
        assert_eq!(item.digest.len(), 64);
        assert!(item.url().starts_with("https://github.com/"));
    }
}
