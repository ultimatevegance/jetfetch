//! Parse and validate BitTorrent v1 metadata before allowing payload downloads.
use crate::{
    i18n::t,
    model::{Download, available_name, safe_name},
};
use anyhow::{Context, Result, bail, ensure};
use bendy::{
    decoding::{Decoder, FromBencode},
    value::Value,
};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use url::Url;

const MAX_META: usize = 4 * 1024 * 1024;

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
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub count: usize,
    pub piece_size: u64,
    pub files: Vec<(String, u64)>,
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
}

#[derive(Clone)]
pub struct Torrent {
    piece_size: u64,
    count: usize,
    pub name: String,
    pub hash: String,
    pub files: Vec<TorrentFile>,
    multi: bool,
    raw: Vec<u8>,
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
        while let Some((key, value)) = root.next_pair()? {
            if key == b"info" {
                bytes = Some(value.try_into_dictionary()?.into_raw()?);
            }
        }
        drop(root);
        ensure!(decoder.next_object()?.is_none(), t("bad_torrent"));
        // BEP 3 hashes the original info dictionary byte for byte.
        let bytes = bytes.context(t("bad_torrent"))?;
        let hash = format!("{:x}", Sha1::digest(bytes));
        let mut inner = Decoder::new(bytes).with_max_depth(24);
        let info = &Value::decode_bencode_object(inner.next_object()?.context(t("bad_torrent"))?)?;
        let name = component(get(info, b"name").context(t("bad_torrent"))?)?;
        if let Some(alias) = get(info, b"name.utf-8") {
            ensure!(component(alias)? == name, t("bad_torrent"));
        }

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
                ensure!(get(entry, b"symlink path").is_none(), t("bad_torrent"));
                let mut path = PathBuf::new();
                for segment in segments {
                    path.push(component(segment)?);
                }
                ensure!(
                    unique.insert(path.to_string_lossy().to_lowercase()),
                    t("bad_torrent")
                );
                files.push(TorrentFile {
                    path,
                    length: length(entry)?,
                    selected: true,
                });
            }
        } else {
            files.push(TorrentFile {
                path: PathBuf::from(&name),
                length: length(info)?,
                selected: true,
            });
        }
        let Some(Value::Bytes(pieces)) = get(info, b"pieces") else {
            bail!(t("bad_torrent"))
        };
        let Some(Value::Integer(piece)) = get(info, b"piece length") else {
            bail!(t("bad_torrent"))
        };
        let total = files
            .iter()
            .try_fold(0_u64, |sum, f| sum.checked_add(f.length))
            .context(t("bad_torrent"))?;
        ensure!(
            total > 0
                && *piece > 0
                && pieces.len() % 20 == 0
                && total.div_ceil(*piece as u64) == (pieces.len() / 20) as u64,
            t("bad_torrent")
        );
        Ok(Self {
            name,
            hash,
            files,
            multi,
            raw,
            piece_size: *piece as u64,
            count: pieces.len() / 20,
        })
    }

    pub fn manifest(&self) -> Manifest {
        Manifest {
            count: self.count,
            piece_size: self.piece_size,
            files: self
                .files
                .iter()
                .map(|file| (file.path.display().to_string(), file.length))
                .collect(),
        }
    }

    pub fn selected(&self) -> Vec<usize> {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.selected)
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

    pub fn checked(task: &Download) -> Result<Self> {
        let peer = task.peer.as_ref().context(t("bt_lost"))?;
        let metadata = Self::read(&task.part().join("source.torrent"))?;
        ensure!(metadata.hash == peer.hash, t("bt_lost"));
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
        peer.manifest = metadata.manifest().into();
        task.name = metadata.name;
        task.gid = None;
        task.status = crate::model::Status::Queued;
        task.done = 0;
        task.total = 0;
        task.speed = 0;
        Ok(())
    }

    pub fn publish(task: &mut Download, reserved: &mut HashSet<String>) -> Result<()> {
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
        let mut sources = Vec::new();
        for (i, file) in meta.files.iter().enumerate() {
            if !selected.is_empty() && !selected.contains(&(i + 1)) {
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
            sources.push((path, &file.path, file.length));
        }
        ensure!(!sources.is_empty(), t("bt_select"));
        // Always reserve a new root for multi-file torrents. Never merge into existing directories.
        if task.path().try_exists()? || task.path().is_symlink() {
            task.name = available_name(&task.directory, &meta.name, reserved)?;
        }
        let dest = task.path();
        if meta.multi {
            // Prepare the exact selection off-screen. A late conflict cannot
            // leave a partially populated folder in the user's library.
            let staged = tempfile::tempdir_in(task.part())?;
            for (source, path, length) in &sources {
                let target = staged.path().join(path);
                fs::create_dir_all(target.parent().unwrap())?;
                crate::publication::stage_member(source, &target, *length)?;
            }
            crate::publication::move_new(staged.path(), &dest)?;
        } else {
            crate::publication::file(&payload, &dest)?;
        }
        task.complete(sources.iter().map(|v| v.2).sum());
        Ok(())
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
            if raw.len() == 40 && raw.bytes().all(|c| c.is_ascii_hexdigit()) {
                digest = Some(raw.to_ascii_lowercase());
            }
            if raw.len() == 32 {
                let decoded = data_encoding::BASE32
                    .decode(raw.to_uppercase().as_bytes())
                    .context(t("bad_magnet"))?;
                digest = Some(data_encoding::HEXLOWER.encode(&decoded));
            }
        }
    }
    let hash = digest.context(t("bad_magnet"))?;
    Ok((name.unwrap_or_else(|| hash.clone()), hash))
}
