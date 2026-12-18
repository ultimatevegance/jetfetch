use super::*;
use crate::tests::{batch, metainfo};
use std::{fs, path::Path};
use tempfile::tempdir;

fn open(dir: &Path) -> Result<Worker> {
    let (store, library) = Store::open(dir)?;
    Ok(Worker::new(store, library, async_channel::unbounded().0))
}

// Stop between the disk thread finishing and the queue consuming its result.
fn staged(dir: &Path) -> Result<Worker> {
    staged_with_seed(dir, false)
}

fn staged_with_seed(dir: &Path, live: bool) -> Result<Worker> {
    let mut worker = open(dir)?;
    let mut input = batch(dir, "");
    input.torrent = Some(Torrent::parse(metainfo("file.bin", b"abc", "http://localhost/"))?.into());
    worker.apply(Command::Add(input))?;
    let task = &mut worker.library.tasks[0];
    task.status = Status::Active;
    task.peer.as_mut().unwrap().publishing = true;
    if live {
        task.gid = Some("active".into());
        task.peer.as_mut().unwrap().seed_started = Some(timestamp());
    }
    let part = task.part();
    fs::create_dir_all(part.join("payload"))?;
    fs::write(part.join("payload/file.bin"), b"abc")?;
    worker.save()?;
    assert!(!worker.publish_torrents()?);
    let job = worker.publisher.as_ref().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !job.handle.is_finished() {
        assert!(Instant::now() < deadline, "staging timed out");
        thread::yield_now();
    }
    assert_eq!(fs::read(part.join("payload/file.bin"))?, b"abc");
    let pending = fs::read_dir(&part)?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("publish-"))
        .unwrap();
    if live {
        let copy = pending.path().join("ready");
        fs::write(part.join("payload/file.bin"), b"new")?;
        assert_eq!(fs::read(copy)?, b"abc");
    } else {
        assert!(
            fs::read_dir(pending.path())?.next().is_none(),
            "single-file stage must not duplicate the payload"
        );
    }
    Ok(worker)
}

#[test]
fn pause_remove_and_shutdown_discard_unconsumed_publications() -> Result<()> {
    for expected in [Some(Status::Paused), None, Some(Status::Queued)] {
        let dir = tempdir()?;
        let mut worker = staged(dir.path())?;
        let task = &worker.library.tasks[0];
        let (id, part, output) = (task.id, task.part(), task.path());
        let cancel = worker.publisher.as_ref().unwrap().cancel.clone();
        if expected == Some(Status::Queued) {
            worker.shutdown();
        } else {
            worker.apply(if expected.is_some() {
                Command::Pause(Some(id))
            } else {
                Command::Remove(id)
            })?;
            assert!(worker.publisher.is_none());
            worker.refresh(true);
        }
        assert!(cancel.load(Ordering::Relaxed));
        assert!(worker.publisher.is_none());
        drop(worker);

        let worker = open(dir.path())?;
        assert_eq!(worker.library.tasks.first().map(|t| t.status), expected);
        assert!(worker.library.daily.is_empty());
        assert!(!output.exists());
        if expected.is_some() {
            assert_eq!(fs::read(part.join("payload/file.bin"))?, b"abc");
            assert!(!fs::read_dir(part)?.any(|e| {
                e.unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("publish-")
            }));
        } else {
            assert!(!part.exists());
        }
    }
    Ok(())
}

#[test]
fn late_conflict_and_cleanup_retry_record_only_one_completion() -> Result<()> {
    let dir = tempdir()?;
    let mut worker = staged(dir.path())?;
    let original = worker.library.tasks[0].path();
    fs::write(&original, b"existing")?;
    assert!(worker.publish_torrents()?);
    let task = &worker.library.tasks[0];
    assert_eq!(task.status, Status::Complete);
    assert_eq!(task.name, "file (1).bin");
    let (part, output) = (task.part(), task.path());

    // A regular file blocks remove_dir_all even when running as root.
    let backup = dir.path().join("backup");
    fs::rename(&part, &backup)?;
    fs::write(&part, b"blocked")?;
    worker.save()?;
    assert!(worker.cleanup_failed);
    assert_eq!(worker.library.cleanup.len(), 1);
    drop(worker);

    fs::remove_file(&part)?;
    fs::rename(backup, &part)?;
    let mut worker = open(dir.path())?;
    assert_eq!(worker.library.cleanup.len(), 1);
    worker.refresh(true);
    assert!(!part.exists());
    worker.refresh(true);
    drop(worker);

    let worker = open(dir.path())?;
    assert!(worker.library.cleanup.is_empty());
    assert_eq!(worker.library.daily.len(), 1);
    let day = worker.library.daily.values().next().unwrap();
    assert_eq!((day.count, day.total()), (1, 3));
    assert_eq!(fs::read(original)?, b"existing");
    assert_eq!(fs::read(output)?, b"abc");
    Ok(())
}

#[test]
fn recovery_preserves_edits_after_rename_before_library_save() -> Result<()> {
    let dir = tempdir()?;
    let mut worker = staged(dir.path())?;
    let original = worker.library.tasks[0].path();
    fs::write(&original, b"existing")?;
    assert!(worker.publish_torrents()?);
    let output = worker.library.tasks[0].path();
    drop(worker); // Simulate a crash without shutdown or save.
    fs::write(&output, b"user edits")?;

    let mut worker = open(dir.path())?;
    assert_eq!(worker.library.tasks[0].status, Status::Queued);
    assert_eq!(worker.library.tasks[0].path(), original);
    worker.refresh(true);
    let task = &worker.library.tasks[0];
    assert_eq!(task.status, Status::Complete);
    assert_eq!(task.path(), output);
    assert_eq!((task.done, task.total), (3, 3));
    assert_eq!(fs::read(original)?, b"existing");
    assert_eq!(fs::read(output)?, b"user edits");
    assert!(!task.part().exists());
    assert_eq!(worker.library.daily[&task.completion_day()].count, 1);
    Ok(())
}

#[test]
fn directory_recovery_preserves_hard_link_edits_and_the_original_day() -> Result<()> {
    let dir = tempdir()?;
    let mut worker = open(dir.path())?;
    let mut input = batch(dir.path(), "");
    let raw = b"d4:infod5:filesld6:lengthi3e4:pathl1:aeee4:name4:test12:piece lengthi65536e6:pieces20:01234567890123456789ee";
    input.torrent = Some(Torrent::parse(raw.to_vec())?.into());
    worker.apply(Command::Add(input))?;
    let task = &mut worker.library.tasks[0];
    let original = task.part().join("payload/test/a");
    fs::create_dir_all(original.parent().unwrap())?;
    fs::write(&original, b"abc")?;
    task.publish(&mut HashSet::new())?;
    let file = task.path().join("a");
    fs::write(&file, b"user edits")?;
    let receipt = fs::read_dir(task.part())?
        .flatten()
        .map(|e| e.path().join("delivery.json"))
        .find(|p| p.is_file())
        .unwrap();
    let yesterday = jiff::Zoned::now().checked_sub(jiff::Span::new().days(1))?;
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&receipt)?)?;
    data["finished"] = yesterday.timestamp().as_second().into();
    fs::write(receipt, serde_json::to_vec(&data)?)?;
    drop(worker);
    let mut worker = open(dir.path())?;
    worker.refresh(true);
    worker.refresh(true);
    assert_eq!(worker.library.tasks[0].status, Status::Complete);
    assert_eq!(worker.library.daily[&yesterday.date().to_string()].count, 1);
    assert_eq!(worker.library.daily.len(), 1);
    assert_eq!(fs::read(file)?, b"user edits");
    assert!(!original.exists());
    Ok(())
}

#[test]
fn disconnect_retires_the_seed_but_keeps_the_verified_publication() -> Result<()> {
    let dir = tempdir()?;
    let mut worker = staged_with_seed(dir.path(), true)?;
    worker.disconnect("offline".into());
    assert!(worker.library.tasks[0].publishing());
    assert!(worker.library.tasks[0].gid.is_none());
    worker.refresh(false);
    let task = &worker.library.tasks[0];
    assert_eq!(task.status, Status::Complete);
    assert!(!task.seeding() && !task.part().exists());
    assert_eq!(fs::read(task.path())?, b"abc");
    Ok(())
}

#[test]
#[ignore = "requires aria2c; private torrent with a pre-verified loopback payload"]
fn terminal_first_poll_and_interrupted_delivery_do_not_renew_seeding() -> Result<()> {
    let dir = tempdir()?;
    let mut worker = open(dir.path())?;
    worker.library.settings.seeding.minutes = 0.05;
    let mut input = batch(dir.path(), "");
    let raw = metainfo("complete.bin", b"verified", "http://127.0.0.1:1/file");
    input.torrent = Some(Torrent::parse(raw)?.into());
    worker.apply(Command::Add(input))?;
    let payload = worker.library.tasks[0].part().join("payload");
    fs::create_dir_all(&payload)?;
    fs::write(payload.join("complete.bin"), b"verified")?;
    worker.connect();
    worker.refresh(true);
    let task = &worker.library.tasks[0];
    assert!(task.peer.as_ref().unwrap().limits.enabled());
    let gid = task.gid.as_ref().unwrap();
    // Observe the engine directly until its short seed finishes. The worker
    // itself must see only the terminal result, even on a slow CI runner.
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        let progress = worker
            .engine
            .as_ref()
            .unwrap()
            .poll(std::slice::from_ref(gid))?
            .remove(0);
        if progress.status == "complete" {
            break;
        }
        assert_ne!(progress.status, "error", "{:?}", progress.error_code);
        assert!(Instant::now() < deadline, "seed timeout");
        thread::sleep(Duration::from_millis(100));
    }
    worker.refresh(false);
    let task = &worker.library.tasks[0];
    assert!(task.publishing() && task.gid.is_none());
    let consumed = task.peer.as_ref().unwrap().seed_started.unwrap();
    // Simulate a disk-full error from the disk thread after the seed stopped.
    // Retry must neither copy the payload again nor grant extra seeding time.
    let id = task.id;
    worker.cancel_publication();
    worker.publish_failed(
        0,
        std::io::Error::from(std::io::ErrorKind::StorageFull).into(),
    )?;
    assert_eq!(worker.library.tasks[0].status, Status::Failed);
    assert_eq!(fs::read(payload.join("complete.bin"))?, b"verified");
    worker.apply(Command::Resume(Some(id)))?;
    assert_eq!(worker.library.tasks[0].status, Status::Queued);
    worker.shutdown();
    drop(worker);

    let mut worker = open(dir.path())?;
    worker.connect();
    worker.refresh(true);
    let task = &worker.library.tasks[0];
    assert_eq!(task.status, Status::Active);
    assert_eq!(task.peer.as_ref().unwrap().seed_started, Some(consumed));
    assert!(!task.peer.as_ref().unwrap().limits.enabled());
    let deadline = Instant::now() + Duration::from_secs(15);
    while worker.library.tasks[0].status == Status::Active {
        assert!(Instant::now() < deadline, "failed to publish after restart");
        worker.refresh(false);
        assert!(!worker.library.tasks[0].seeding());
        thread::sleep(Duration::from_millis(50));
    }
    let task = &worker.library.tasks[0];
    assert_eq!(task.status, Status::Complete);
    assert_eq!(fs::read(task.path())?, b"verified");
    assert!(!task.part().exists());
    worker.shutdown();
    Ok(())
}
