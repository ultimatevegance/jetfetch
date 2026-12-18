//! A crash between an exclusive rename and the next library save must not
//! hand an already published hard link back to aria2 for integrity repair.
use super::*;
use std::io::ErrorKind;

const RECEIPT: &str = "delivery.json";

#[derive(Serialize, Deserialize)]
struct Receipt {
    id: uuid::Uuid,
    hash: String,
    name: String,
    // The original torrent name can differ from the final name after collisions.
    single: Option<String>,
    bytes: u64,
    finished: u64,
}

pub(super) fn write(
    dir: &Path,
    task: &Download,
    bytes: u64,
    single: Option<&str>,
) -> Result<PathBuf> {
    let path = dir.join(RECEIPT);
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(
        &mut temp,
        &Receipt {
            id: task.id,
            hash: task.peer.as_ref().context(t("bt_lost"))?.hash.clone(),
            name: task.name.clone(),
            single: single.map(str::to_owned),
            bytes,
            finished: crate::model::timestamp(),
        },
    )?;
    temp.as_file().sync_all()?;
    // The directory belongs exclusively to this job. Use an atomic rename,
    // never an empty placeholder that could survive an interrupted write.
    temp.persist(&path).map_err(|err| err.error)?;
    Ok(path)
}

impl Torrent {
    pub fn recover(task: &mut Download) -> Result<bool> {
        if task.peer.is_none() {
            return Ok(false);
        }
        let part = task.part();
        let peer = task.peer.as_mut().expect("torrent");
        ensure!(!part.is_symlink(), t("unsafe_path"));
        let dirs = match fs::read_dir(&part) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
            dirs => dirs?,
        };
        for entry in dirs {
            let entry = entry?;
            if !entry.file_name().to_string_lossy().starts_with("publish-")
                || !entry.file_type()?.is_dir()
            {
                continue;
            }
            let path = entry.path().join(RECEIPT);
            let meta = match fs::symlink_metadata(&path) {
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                meta => meta?,
            };
            ensure!(meta.is_file() && meta.len() <= 4096, t("unsafe_path"));
            let receipt: Receipt = serde_json::from_reader(fs::File::open(&path)?.take(4096))?;
            ensure!(
                receipt.id == task.id && receipt.hash == peer.hash,
                t("bt_lost")
            );
            safe_name(&receipt.name)?;
            let destination = task.directory.join(&receipt.name);
            let ready = if let Some(name) = &receipt.single {
                safe_name(name)?;
                let payload = part.join("payload");
                ensure!(!payload.is_symlink(), t("unsafe_path"));
                payload.join(name)
            } else {
                entry.path().join("ready")
            };
            if !moved(&ready, &destination)? {
                // Interrupted before rename. The next staging job can discard
                // this incomplete directory after rechecking the original data.
                fs::remove_file(path)?;
                continue;
            }
            // Never test a user's edits against the original payload hash. If
            // the destination disappeared, retain the private data for recovery.
            let meta = fs::symlink_metadata(destination).context(t("delivery_missing"))?;
            ensure!(meta.is_dir() || meta.is_file(), t("unsafe_path"));
            peer.seed_started = None;
            peer.publishing = false;
            task.name = receipt.name;
            task.complete(receipt.bytes);
            task.finished = Some(receipt.finished);
            return Ok(true);
        }
        Ok(false)
    }
}

fn moved(ready: &Path, _destination: &Path) -> Result<bool> {
    let staged = match fs::symlink_metadata(ready) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(true),
        meta => meta?,
    };
    ensure!(staged.is_dir() || staged.is_file(), t("unsafe_path"));
    #[cfg(unix)]
    if staged.is_file() {
        use std::os::unix::fs::MetadataExt;
        // On older filesystems persist_noclobber may link, then unlink.
        // Both names can exist if the process died between the two operations.
        match fs::symlink_metadata(_destination) {
            Ok(dest) if dest.dev() == staged.dev() && dest.ino() == staged.ino() => {
                return Ok(true);
            }
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
            _ => (),
        }
        // A user can move the public name between link and unlink. Do not
        // let aria2 repair an inode that may still be visible elsewhere.
        ensure!(staged.nlink() == 1, t("delivery_missing"));
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::Library,
        tests::{batch, metainfo},
    };

    #[cfg(unix)]
    #[test]
    fn moved_public_link_never_returns_to_an_engine_for_repair() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut input = batch(root.path(), "");
        input.torrent =
            Some(Torrent::parse(metainfo("test.bin", b"xyz", "http://localhost/"))?.into());
        let mut task = Library::default().prepare(input)?.remove(0);
        let payload = task.part().join("payload/test.bin");
        fs::create_dir_all(payload.parent().unwrap())?;
        fs::write(&payload, b"xyz")?;
        let prepared = Torrent::stage(&mut task, &AtomicBool::new(false))?;
        let receipt = write(prepared.staged.path(), &task, 3, Some(&prepared.name))?;
        let _ = prepared.staged.keep();
        fs::hard_link(&payload, task.path())?;
        let renamed = root.path().join("edited.bin");
        fs::rename(task.path(), &renamed)?;
        fs::write(&renamed, b"edited")?;
        assert!(Torrent::recover(&mut task).is_err());
        assert!(receipt.exists());
        fs::write(task.path(), b"unrelated")?;
        assert!(Torrent::recover(&mut task).is_err());
        assert!(receipt.exists());
        fs::remove_file(task.path())?;
        fs::rename(&renamed, task.path())?;
        assert!(Torrent::recover(&mut task)?);
        assert_eq!(fs::read(task.path())?, b"edited");
        Ok(())
    }

    #[test]
    fn stopped_single_file_waits_for_commit_and_recovers_on_either_side_of_move() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut input = batch(root.path(), "");
        input.torrent =
            Some(Torrent::parse(metainfo("test.bin", b"xyz", "http://localhost/"))?.into());
        let mut task = Library::default().prepare(input)?.remove(0);
        task.peer.as_mut().unwrap().seed_started = Some(crate::model::timestamp());
        let payload = task.part().join("payload/test.bin");
        fs::create_dir_all(payload.parent().unwrap())?;
        fs::write(&payload, b"xyz")?;
        let cancel = AtomicBool::new(false);
        let prepared = Torrent::stage(&mut task, &cancel)?;
        assert!(prepared.move_payload);
        assert_eq!(fs::read_dir(prepared.staged.path())?.count(), 0);
        // An interrupted receipt write leaves only an unnamed temporary
        // sibling, never a zero-byte delivery.json at the committed path.
        let empty = tempfile::NamedTempFile::new_in(prepared.staged.path())?;
        let (_, empty) = empty.keep()?;
        assert!(!Torrent::recover(&mut task)?);
        assert_eq!(fs::metadata(empty)?.len(), 0);
        // Crash before the exclusive rename, while another file owns the name.
        write(prepared.staged.path(), &task, 3, Some(&prepared.name))?;
        let _ = prepared.staged.keep();
        fs::write(task.path(), b"existing")?;
        assert!(!Torrent::recover(&mut task)?);
        assert_eq!(fs::read(&payload)?, b"xyz");
        assert_eq!(fs::read(task.path())?, b"existing");
        let mut stale = task.clone();
        Torrent::publish(&mut task, &mut HashSet::new())?;
        assert_eq!(task.name, "test (1).bin");
        assert!(!payload.exists());
        fs::remove_file(task.path())?;
        assert!(Torrent::recover(&mut stale).is_err());
        fs::write(task.path(), b"edited")?;
        assert!(Torrent::recover(&mut stale)?);
        assert_eq!(stale.path(), task.path());
        assert_eq!(fs::read(stale.path())?, b"edited");
        Ok(())
    }
}
