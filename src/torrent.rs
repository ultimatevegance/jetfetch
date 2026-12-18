//! Parse and validate BitTorrent v1 metadata before allowing payload downloads.
use crate::{
    i18n::t,
    model::{Download, available_name, safe_name},
};
use anyhow::{Context, Result, bail, ensure};
use bendy::{
    decoding::{Decoder, FromBencode, Object},
    value::Value,
};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use url::Url;

const MAX_META: usize = 4 * 1024 * 1024;

#[cfg(test)]
mod padding_tests;
mod receipt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SeedLimits {
    pub minutes: f64,
    pub ratio: f64,
}

impl SeedLimits {
    pub fn enabled(self) -> bool {
        self.minutes > 0. || self.ratio > 0.
    }

    pub fn validate(self) -> Result<()> {
        ensure!(
            (self.minutes == 0. || (0.05..=10080.).contains(&self.minutes))
                && (self.ratio == 0. || (0.01..=100.).contains(&self.ratio)),
            t("seed_error")
        );
        Ok(())
    }

    pub fn options(self, opts: &mut serde_json::Value) {
        // aria2's default ratio is 1. A zero time stops immediately, including
        // in ratio-only mode, so omit the time entirely in that case.
        opts["seed-ratio"] = self.ratio.to_string().into();
        if self.minutes > 0. || !self.enabled() {
            opts["seed-time"] = self.minutes.to_string().into();
        }
    }
}

/// aria2 receives a comma-separated argument. Reject separators, credentials
/// and non-tracker protocols before the list reaches its RPC parser.
pub fn trackers(input: &[String]) -> Result<Vec<String>> {
    let mut result = Vec::new();
    for (i, line) in input.iter().enumerate() {
        let raw = line.trim();
        if raw.is_empty() {
            continue;
        }
        let error = || anyhow::anyhow!("{} {} · {}", t("line"), i + 1, t("tracker_error"));
        let mut url = Url::parse(raw).map_err(|_| error())?;
        ensure!(
            raw.len() <= 2048
                && raw
                    .split_once("://")
                    .is_some_and(|(_, rest)| !rest.starts_with('/'))
                && !raw.contains([',', '\\'])
                && !raw.contains(|c: char| c.is_control() || c.is_whitespace())
                && matches!(url.scheme(), "http" | "https" | "udp")
                && url.host_str().is_some()
                && url.port() != Some(0)
                && (url.scheme() != "udp" || url.port().is_some())
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none(),
            error()
        );
        // UDP is a non-special URL scheme, so the URL parser leaves DNS
        // names case-sensitive. Normalize them just like HTTP authorities.
        if url.scheme() == "udp"
            && let Some(url::Host::Domain(name)) = url.host()
        {
            url.set_host(Some(&name.to_ascii_lowercase()))
                .map_err(|_| error())?;
        }
        let value = url.to_string();
        // Escaped paths can be longer than the input. Everything written to
        // settings must still pass validation on the next launch.
        ensure!(value.len() <= 2048, error());
        if !result.contains(&value) {
            ensure!(result.len() < 32, t("tracker_limit"));
            result.push(value);
        }
    }
    Ok(result)
}

// Announce paths and query strings often contain private tracker passkeys.
// Only retain host labels for the details view.
fn remember_host(hosts: &mut Vec<String>, raw: &[u8]) {
    if hosts.len() < 64
        && raw.len() <= 2048
        && let Ok(raw) = std::str::from_utf8(raw)
        && let Ok(url) = Url::parse(raw)
        && matches!(url.scheme(), "http" | "https" | "udp")
        && let Some(host) = url.host_str()
        && !hosts.iter().any(|other| other == host)
    {
        hosts.push(host.to_owned());
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PeerTask {
    pub hash: String,
    pub selected: Vec<usize>,
    pub ready: bool,
    #[serde(default)]
    pub manifest: std::sync::Arc<Manifest>,
    #[serde(default)]
    pub bitfield: String,
    #[serde(skip)]
    pub live: std::sync::Arc<LivePeers>,
    #[serde(default)]
    pub uploaded: u64,
    // A completed, seed-enabled transfer has consumed its allowance, even
    // if the first poll saw a terminal state. Only a live gid needs a copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_started: Option<u64>,
    #[serde(skip)]
    pub publishing: bool,
    #[serde(skip)]
    pub limits: SeedLimits,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_hosts: Vec<String>,
}

impl PeerTask {
    /// aria2 reports whole pieces, including the edges shared with skipped
    /// files. Count only verified overlaps for a partial selection. Full
    /// transfers can use the finer-grained byte counter directly.
    pub fn progress(&self, done: u64, total: u64) -> (u64, u64) {
        let meta = &self.manifest;
        if !self.ready
            || self.selected.is_empty()
            || self.selected.len() == meta.files.len()
            || meta.piece_size == 0
        {
            return (done, total);
        }
        let mut offset = 0u64;
        let mut wanted = 0;
        let mut verified = 0;
        let mut selected = self.selected.iter().copied().peekable();
        for (i, (_, len)) in meta.files.iter().enumerate() {
            let end = offset + len;
            if selected.next_if_eq(&(i + 1)).is_some() {
                wanted += len;
                let first = offset / meta.piece_size;
                let after = end.div_ceil(meta.piece_size).min(meta.count as u64);
                for piece in first..after {
                    if bit(&self.bitfield, piece as usize) {
                        let start = piece * meta.piece_size;
                        verified +=
                            end.min(start.saturating_add(meta.piece_size)) - offset.max(start);
                    }
                }
            }
            offset = end;
        }
        (verified.min(done), wanted)
    }

    pub fn share_ratio(&self, done: u64) -> Option<f64> {
        let mut bytes = done;
        let meta = &self.manifest;
        // aria2 counts whole pieces when testing its ratio. A selection may
        // include pieces shared with files that were never published.
        if !self.selected.is_empty()
            && self.selected.len() < meta.files.len()
            && meta.count > 0
            && meta.piece_size > 0
            && !self.bitfield.is_empty()
        {
            let last = meta.count - 1;
            let full = (0..last.min(self.bitfield.len() * 4))
                .filter(|&i| bit(&self.bitfield, i))
                .count() as u64;
            let tail = if bit(&self.bitfield, last) {
                let total = meta
                    .files
                    .iter()
                    .fold(0u64, |n, (_, len)| n.saturating_add(*len));
                total.saturating_sub((last as u64).saturating_mul(meta.piece_size))
            } else {
                0
            };
            bytes = bytes.max(full.saturating_mul(meta.piece_size).saturating_add(tail));
        }
        (bytes > 0).then(|| self.uploaded as f64 / bytes as f64)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub count: usize,
    pub piece_size: u64,
    pub files: Vec<(String, u64)>,
    #[serde(default)]
    pub private: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracker_hosts: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct LivePeers {
    pub seeds: usize,
    pub peers: usize,
    pub copies: Vec<u16>,
    pub file_bytes: Vec<u64>,
}

pub fn bit(field: &str, index: usize) -> bool {
    field
        .as_bytes()
        .get(index / 4)
        .and_then(|b| (*b as char).to_digit(16))
        .is_some_and(|n| n & (8 >> (index % 4)) != 0)
}

impl LivePeers {
    pub fn from_rpc(count: usize, peers: &serde_json::Value, files: &serde_json::Value) -> Self {
        let mut live = Self {
            copies: vec![0; count],
            ..Default::default()
        };
        for peer in peers.as_array().into_iter().flatten() {
            live.peers += 1;
            live.seeds += usize::from(peer["seeder"] == "true");
            if let Some(field) = peer["bitfield"].as_str() {
                for (i, n) in live.copies.iter_mut().enumerate() {
                    *n = n.saturating_add(u16::from(bit(field, i)));
                }
            }
        }
        for file in files.as_array().into_iter().flatten() {
            live.file_bytes.push(
                file["completedLength"]
                    .as_str()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_default(),
            );
        }
        live
    }
}

#[derive(Clone)]
pub struct TorrentFile {
    pub path: PathBuf,
    pub length: u64,
    pub selected: bool,
    pub padding: bool,
}

#[derive(Clone)]
pub struct Torrent {
    piece_size: u64,
    count: usize,
    pub name: String,
    pub hash: String,
    pub files: Vec<TorrentFile>,
    pub private: bool,
    tracker_hosts: Vec<String>,
    multi: bool,
    raw: Vec<u8>,
}

/// The disk worker may only write inside the private staging directory. The
/// queue owner alone can make a result visible or record a completion.
pub struct Prepared {
    staged: tempfile::TempDir,
    name: String,
    bytes: u64,
    move_payload: bool,
}

impl Prepared {
    pub fn commit(self, task: &mut Download, reserved: &mut HashSet<String>) -> Result<()> {
        let single = self.move_payload.then_some(self.name.as_str());
        let ready = if let Some(name) = single {
            ensure!(task.gid.is_none(), t("unsafe_path"));
            let root = task.part().join("payload");
            let path = root.join(name);
            let meta = fs::symlink_metadata(&path)?;
            ensure!(
                !root.is_symlink() && meta.is_file() && meta.len() == self.bytes,
                t("unsafe_path")
            );
            path
        } else {
            self.staged.path().join("ready")
        };
        loop {
            let receipt = receipt::write(self.staged.path(), task, self.bytes, single)?;
            let Err(error) = crate::publication::move_new(&ready, &task.path()) else {
                // Keep the receipt until the library records completion. A
                // restart can then finish the transaction without calling aria2.
                let _ = self.staged.keep();
                task.complete(self.bytes);
                return Ok(());
            };
            // Invalidate the receipt *before* dropping the uncommitted data.
            // If that fails, preserve both so recovery can tell no move occurred.
            if let Err(err) = fs::remove_file(receipt) {
                let _ = self.staged.keep();
                return Err(err).context(t("link_error"));
            }
            if error.kind() != std::io::ErrorKind::AlreadyExists && !task.path().is_symlink() {
                return Err(error).context(t("link_error"));
            }
            task.name = available_name(&task.directory, &self.name, reserved)?;
        }
    }
}

fn get<'a>(v: &'a Value<'_>, key: &[u8]) -> Option<&'a Value<'a>> {
    match v {
        Value::Dict(d) => d.get(key),
        _ => None,
    }
}

fn component(value: &Value<'_>) -> Result<String> {
    let Value::Bytes(bytes) = value else {
        bail!(t("bad_torrent"))
    };
    let name = std::str::from_utf8(bytes)?;
    safe_name(name)?;
    Ok(name.to_owned())
}

fn length(value: &Value<'_>) -> Result<u64> {
    let Some(Value::Integer(n)) = get(value, b"length") else {
        bail!(t("bad_torrent"))
    };
    Ok(u64::try_from(*n)?)
}

// Archive numbers its pads by ID; BEP 47 uses the number of bytes instead.
// Only these literal two-component paths may bypass safe_name for the directory.
fn padding_path(segments: &[Value<'_>], len: u64) -> Option<PathBuf> {
    let [Value::Bytes(dir), Value::Bytes(number)] = segments else {
        return None;
    };
    let number = std::str::from_utf8(number).ok()?;
    if number.is_empty() || number.len() > 230 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let dir = match dir.as_ref() {
        b".____padding_file" => ".____padding_file",
        b".pad" if number.parse::<u64>().ok() == Some(len) => ".pad",
        _ => return None,
    };
    Some(Path::new(dir).join(number))
}

fn check_payload(entry: &Value<'_>) -> Result<()> {
    // Never expose a symlink or an unrecognized padding convention as payload.
    ensure!(
        get(entry, b"symlink path").is_none()
            && get(entry, b"attr").is_none_or(
                |a| matches!(a, Value::Bytes(v) if !v.contains(&b'p') && !v.contains(&b'l'))
            ),
        t("bad_torrent")
    );
    Ok(())
}

impl Torrent {
    pub fn read(path: &Path) -> Result<Self> {
        let mut data = Vec::new();
        ensure!(fs::symlink_metadata(path)?.is_file(), t("bad_torrent"));
        fs::File::open(path)?
            .take((MAX_META + 1) as u64)
            .read_to_end(&mut data)?;
        Self::parse(data).context(t("bad_torrent"))
    }

    pub fn parse(raw: Vec<u8>) -> Result<Self> {
        ensure!(raw.len() <= MAX_META, t("bad_torrent"));
        let mut decoder = Decoder::new(&raw).with_max_depth(24);
        let mut root = decoder
            .next_object()?
            .context(t("bad_torrent"))?
            .try_into_dictionary()?;
        let mut bytes = None;
        let mut tracker_hosts = Vec::new();
        while let Some((key, value)) = root.next_pair()? {
            match (key, value) {
                (b"info", value) => bytes = Some(value.try_into_dictionary()?.into_raw()?),
                (b"announce", Object::Bytes(url)) => remember_host(&mut tracker_hosts, url),
                (b"announce-list", Object::List(mut tiers)) => {
                    while let Some(tier) = tiers.next_object()? {
                        if let Object::List(mut urls) = tier {
                            while let Some(item) = urls.next_object()? {
                                if let Object::Bytes(url) = item {
                                    remember_host(&mut tracker_hosts, url);
                                }
                            }
                        }
                    }
                }
                _ => (),
            }
        }
        drop(root);
        ensure!(decoder.next_object()?.is_none(), t("bad_torrent"));
        // BEP 3 hashes the original info dictionary byte for byte.
        let bytes = bytes.context(t("bad_torrent"))?;
        let hash = format!("{:x}", Sha1::digest(bytes));
        let mut inner = Decoder::new(bytes).with_max_depth(24);
        let info = &Value::decode_bencode_object(inner.next_object()?.context(t("bad_torrent"))?)?;
        // Fail closed on an unrecognised private flag. Never announce the
        // info hash to a user's public trackers until metadata is verified.
        let private = !matches!(get(info, b"private"), None | Some(Value::Integer(0)));
        let name = component(get(info, b"name").context(t("bad_torrent"))?)?;
        if let Some(alias) = get(info, b"name.utf-8") {
            ensure!(component(alias)? == name, t("bad_torrent"));
        }

        let Some(Value::Integer(piece)) = get(info, b"piece length") else {
            bail!(t("bad_torrent"))
        };
        let piece_size = u64::try_from(*piece)?;
        ensure!(piece_size > 0, t("bad_torrent"));
        let mut total = 0u64;
        let mut files = Vec::new();
        let multi = get(info, b"files").is_some();
        if multi {
            let Some(Value::List(entries)) = get(info, b"files") else {
                bail!(t("bad_torrent"))
            };
            ensure!((1..=20_000).contains(&entries.len()), t("bad_torrent"));
            let mut unique = HashSet::new();
            for entry in entries {
                let Some(Value::List(segments)) = get(entry, b"path") else {
                    bail!(t("bad_torrent"))
                };
                ensure!(
                    !segments.is_empty() && segments.len() <= 64,
                    t("bad_torrent")
                );
                ensure!(
                    get(entry, b"path.utf-8")
                        .is_none_or(|alias| Some(alias) == get(entry, b"path")),
                    t("bad_torrent")
                );
                let length = length(entry)?;
                total = total.checked_add(length).context(t("bad_torrent"))?;
                let pad = padding_path(segments, length);
                let padding = pad.is_some();
                let path = if let Some(path) = pad {
                    ensure!(
                        length > 0
                            && length < piece_size
                            && total.is_multiple_of(piece_size)
                            && get(entry, b"symlink path").is_none()
                            && get(entry, b"attr")
                                .is_none_or(|a| matches!(a, Value::Bytes(v) if v.as_ref() == b"p")),
                        t("bad_torrent")
                    );
                    path
                } else {
                    check_payload(entry)?;
                    let mut path = PathBuf::new();
                    for segment in segments {
                        path.push(component(segment)?);
                    }
                    path
                };
                // BEP 47 names pads by length, so equal gaps share a path.
                // Archive pad IDs and payload paths must still be unique.
                ensure!(
                    (padding && path.starts_with(".pad"))
                        || unique.insert(path.to_string_lossy().to_lowercase()),
                    t("bad_torrent")
                );
                files.push(TorrentFile {
                    path,
                    length,
                    selected: !padding,
                    padding,
                });
            }
        } else {
            check_payload(info)?;
            total = length(info)?;
            files.push(TorrentFile {
                path: PathBuf::from(&name),
                length: total,
                selected: true,
                padding: false,
            });
        }
        let Some(Value::Bytes(pieces)) = get(info, b"pieces") else {
            bail!(t("bad_torrent"))
        };
        ensure!(
            total > 0
                && pieces.len() % 20 == 0
                && total.div_ceil(piece_size) == (pieces.len() / 20) as u64,
            t("bad_torrent")
        );
        Ok(Self {
            name,
            hash,
            private,
            tracker_hosts,
            files,
            multi,
            raw,
            piece_size,
            count: pieces.len() / 20,
        })
    }

    pub fn manifest(&self) -> Manifest {
        Manifest {
            count: self.count,
            piece_size: self.piece_size,
            private: self.private,
            tracker_hosts: self.tracker_hosts.clone(),
            files: self
                .files
                .iter()
                .map(|file| (file.path.display().to_string(), file.length))
                .collect(),
        }
    }

    pub fn additional_trackers(&self, trackers: &[String], peer: &mut PeerTask) -> Option<String> {
        peer.extra_hosts.clear();
        if self.private || trackers.is_empty() {
            return None;
        }
        for url in trackers {
            remember_host(&mut peer.extra_hosts, url.as_bytes());
        }
        Some(trackers.join(","))
    }

    pub fn selected(&self) -> Vec<usize> {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.padding && f.selected)
            .map(|(i, _)| i + 1)
            .collect()
    }

    pub fn cache(&self, task: &Download) -> Result<()> {
        let dir = task.part();
        fs::create_dir(&dir)?;
        let mut file = fs::File::create_new(dir.join("source.torrent"))?;
        file.write_all(&self.raw)?;
        file.sync_all()?;
        Ok(())
    }

    pub fn checked(task: &mut Download) -> Result<Self> {
        let metadata = Self::read(&task.part().join("source.torrent"))?;
        let peer = task.peer.as_mut().context(t("bt_lost"))?;
        ensure!(metadata.hash == peer.hash, t("bt_lost"));
        // Revalidate persisted indices before both addTorrent and publication.
        // An empty aria2 selection would include every padding file.
        if peer.selected.is_empty() && metadata.files.iter().any(|f| f.padding) {
            peer.selected = metadata.selected();
        }
        peer.selected.sort_unstable();
        peer.selected.dedup();
        ensure!(
            peer.selected
                .iter()
                .all(|&i| i > 0 && metadata.files.get(i - 1).is_some_and(|f| !f.padding)),
            t("bt_select")
        );
        Ok(metadata)
    }

    pub fn encoded(&self) -> String {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        STANDARD.encode(&self.raw)
    }

    pub fn resolve(task: &mut Download) -> Result<()> {
        let dir = task.part();
        let peer = task.peer.as_mut().context(t("bt_lost"))?;
        let file = fs::read_dir(dir.join("meta"))?
            .flatten()
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&format!("{}.torrent", peer.hash))
            })
            .context(t("bt_lost"))?;
        let metadata = Self::read(&file.path())?;
        ensure!(metadata.hash == peer.hash, t("bt_lost"));
        fs::rename(file.path(), dir.join("source.torrent"))?;
        peer.ready = true;
        if metadata.files.iter().any(|f| f.padding) {
            peer.selected = metadata.selected();
        }
        peer.manifest = metadata.manifest().into();
        task.name = metadata.name;
        task.gid = None;
        task.requeue(None);
        task.done = 0;
        task.total = 0;
        task.speed = 0;
        Ok(())
    }

    pub fn publish(task: &mut Download, reserved: &mut HashSet<String>) -> Result<()> {
        Self::stage(task, &AtomicBool::new(false))?.commit(task, reserved)
    }

    pub fn stage(task: &mut Download, cancel: &AtomicBool) -> Result<Prepared> {
        let meta = Self::checked(task)?;
        let selected: HashSet<_> = task
            .peer
            .as_ref()
            .unwrap()
            .selected
            .iter()
            .copied()
            .collect();
        let root = task.part().join("payload");
        ensure!(
            !root.is_symlink() && !task.part().is_symlink(),
            t("unsafe_path")
        );
        let base = root.canonicalize()?;
        let payload = root.join(&meta.name);
        // A retired seed may need to retry after an out-of-space error.
        // Only a running producer may still serve data to another peer.
        let independent = task.gid.is_some();
        // A stopped single-file torrent is already a complete publishable
        // unit. Leave it in place until commit, even on exFAT, so cancel and
        // out-of-space retries never require another copy of the payload.
        let move_payload = !independent && !meta.multi;
        // A crash may leave a large, unpublished copy on disk. Only this
        // task's queue owner can start a staging job for its private UUID.
        for entry in fs::read_dir(task.part())? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with("publish-")
                && entry.file_type()?.is_dir()
            {
                fs::remove_dir_all(entry.path())?;
            }
        }
        let staged = tempfile::Builder::new()
            .prefix("publish-")
            .tempdir_in(task.part())?;
        let ready = staged.path().join("ready");
        let mut bytes = 0;
        let mut count = 0;
        for (i, file) in meta.files.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(std::io::Error::from(std::io::ErrorKind::Interrupted).into());
            }
            if file.padding || (!selected.is_empty() && !selected.contains(&(i + 1))) {
                continue;
            }
            let path = if meta.multi {
                payload.join(&file.path)
            } else {
                payload.clone()
            };
            let attr = fs::symlink_metadata(&path)?;
            ensure!(
                attr.is_file() && attr.len() == file.length,
                t("length_error")
            );
            ensure!(path.canonicalize()?.starts_with(&base), t("unsafe_path"));
            let target = if meta.multi {
                let target = ready.join(&file.path);
                fs::create_dir_all(target.parent().unwrap())?;
                target
            } else {
                ready.clone()
            };
            if !move_payload {
                crate::publication::stage_member(&path, &target, file.length, independent, cancel)?;
            }
            bytes += file.length;
            count += 1;
        }
        ensure!(count > 0, t("bt_select"));
        Ok(Prepared {
            staged,
            name: meta.name,
            bytes,
            move_payload,
        })
    }
}

pub fn magnet(url: &Url) -> Result<(String, String)> {
    let mut name = None;
    let mut digest = None;
    for (k, v) in url.query_pairs() {
        if k == "dn" && safe_name(&v).is_ok() {
            name = Some(v.to_string());
        }
        if k == "xt" && v.to_ascii_lowercase().starts_with("urn:btih:") {
            let raw = &v[9..];
            let hash = if raw.len() == 40 && raw.bytes().all(|c| c.is_ascii_hexdigit()) {
                raw.to_ascii_lowercase()
            } else if raw.len() == 32 {
                let decoded = data_encoding::BASE32
                    .decode(raw.to_uppercase().as_bytes())
                    .context(t("bad_magnet"))?;
                data_encoding::HEXLOWER.encode(&decoded)
            } else {
                bail!(t("bad_magnet"));
            };
            // Never let the UI and the engine choose different v1 hashes.
            ensure!(
                digest.as_ref().is_none_or(|old| old == &hash),
                t("bad_magnet")
            );
            digest = Some(hash);
        }
    }
    let hash = digest.context(t("bad_magnet"))?;
    Ok((name.unwrap_or_else(|| hash.clone()), hash))
}
