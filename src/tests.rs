use super::{
    model::*,
    worker::{Command, Event, Worker},
};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

fn batch(dir: &Path, links: &str) -> Batch {
    Batch {
        links: links.into(),
        directory: dir.into(),
        paused: false,
        mirrors: false,
        torrent: None,
        video: None,
        name: String::new(),
        checksum: String::new(),
    }
}

#[test]
fn handles_encoded_names_duplicates_and_collision_at_completion() {
    let dir = tempdir().unwrap();
    let lib = Library::default();
    let mut tasks = lib
        .prepare(batch(
            dir.path(),
            "https://example.org/%E5%9B%BE.png?a=1\nhttps://example.org/图.png?a=2",
        ))
        .unwrap();
    assert_eq!(tasks[0].name, "图.png");
    assert_eq!(tasks[1].name, "图 (1).png");
    assert_eq!(Category::of("DOC.PDF"), Category::Document);
    let item = &mut tasks[0];
    let existing = item.path();
    fs::write(&existing, "original").unwrap();
    fs::write(item.part(), "new").unwrap();
    item.publish(&mut lib.reserved()).unwrap();
    assert_eq!(fs::read_to_string(existing).unwrap(), "original");
    assert_eq!(fs::read_to_string(item.path()).unwrap(), "new");
}

#[test]
fn rejects_unsafe_names_bad_protocols_and_duplicates() {
    let dir = tempdir().unwrap();
    let lib = Library::default();
    for raw in [
        "file:///tmp/x",
        "https://a/b%2Fsecret",
        "https://user:p@host/x",
        "https://a/b%00",
        "http://a/.zshrc",
        "https://a/good\ninvalid",
        "https://a/x\nhttps://a/x#fragment",
    ] {
        assert!(lib.prepare(batch(dir.path(), raw)).is_err(), "{raw}");
    }
    let mut b = batch(dir.path(), "https://a/file");
    b.name = "../oops".into();
    assert!(lib.prepare(b).is_err());
}

#[test]
fn library_lock_and_restore() {
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    assert!(Store::open(dir.path()).is_err());
    lib.tasks = lib
        .prepare(batch(dir.path(), "http://a/file\nhttps://b/file"))
        .unwrap();
    lib.tasks[0].status = Status::Active;
    lib.tasks[1].status = Status::Paused;
    lib.settings.glass = 0;
    store.save(&lib).unwrap();
    drop(store);
    let (_, lib) = Store::open(dir.path()).unwrap();
    assert_eq!(lib.settings.glass, 0);
    assert_eq!(lib.tasks[0].status, Status::Queued);
    assert_eq!(lib.tasks[1].status, Status::Paused);
}

#[test]
fn corrupt_library_is_preserved() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("library.json");
    fs::write(&file, "{").unwrap();
    assert!(Store::open(dir.path()).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "{");
}

const SIZE: usize = 6 * 1024 * 1024;
fn data(start: usize, end: usize) -> Vec<u8> {
    (start..end).map(|i| (i % 251) as u8).collect()
}

fn serve(mut stream: TcpStream, resumed: Arc<AtomicBool>) -> std::io::Result<()> {
    let mut offset = 0;
    let mut missing = false;
    for line in BufReader::new(&stream).lines() {
        let line = line?.to_lowercase();
        if line.is_empty() {
            break;
        }
        if line.starts_with("get /missing") {
            missing = true;
        }
        if let Some(range) = line.strip_prefix("range: bytes=") {
            offset = range.split('-').next().unwrap().parse::<usize>().unwrap();
        }
    }
    if missing {
        return stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    }
    if offset > 0 {
        resumed.store(true, Ordering::SeqCst);
        write!(
            stream,
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {offset}-{}/{SIZE}\r\n",
            SIZE - 1
        )?;
    } else {
        write!(stream, "HTTP/1.1 200 OK\r\n")?;
    }
    write!(
        stream,
        "Accept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        SIZE - offset
    )?;
    for start in (offset..SIZE).step_by(32768) {
        stream.write_all(&data(start, SIZE.min(start + 32768)))?;
        thread::sleep(Duration::from_millis(14));
    }
    Ok(())
}

fn wait_for(rx: &async_channel::Receiver<Event>, ready: impl Fn(&Library) -> bool) -> Library {
    let start = Instant::now();
    let mut last = Library::default();
    while start.elapsed() < Duration::from_secs(20) {
        match rx.try_recv() {
            Ok(Event::Snapshot(state)) => {
                if ready(&state) {
                    return state;
                }
                last = state;
            }
            Ok(Event::Engine(Some(e)) | Event::Error(e)) => panic!("{e}"),
            Ok(_) => (),
            Err(_) => thread::sleep(Duration::from_millis(25)),
        }
    }
    panic!("timeout, last state: {last:?}")
}

#[test]
#[ignore = "requires aria2c, uses only a local HTTP fixture"]
fn aria2_queue_pause_restart_resume_and_integrity() {
    let dir = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let resumed = Arc::new(AtomicBool::new(false));
    let flag = resumed.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let shutdown = stop.clone();
    let server = thread::spawn(move || {
        for incoming in listener.incoming() {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            let flag = flag.clone();
            thread::spawn(move || {
                let _ = serve(incoming.unwrap(), flag);
            });
        }
    });
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    lib.settings.parallel = 1;
    lib.settings.connections = 1;
    let (tx, rx, handle) = Worker::spawn(store, lib);
    tx.send(Command::Add(batch(
        dir.path(),
        &format!("http://{addr}/payload.zip\nhttp://{addr}/missing"),
    )))
    .unwrap();
    let lib = wait_for(&rx, |l| l.tasks.first().is_some_and(|t| t.done > 1100000));
    assert_eq!(lib.tasks[1].status, Status::Queued);
    let id = lib.tasks[0].id;
    tx.send(Command::Pause(Some(id))).unwrap();
    let lib = wait_for(&rx, |l| {
        l.tasks[0].status == Status::Paused && l.tasks[1].status == Status::Failed
    });
    assert!(lib.tasks[0].part().is_file());
    assert!(!lib.tasks[0].path().exists());
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();

    let (store, lib) = Store::open(dir.path()).unwrap();
    assert_eq!(lib.tasks[0].status, Status::Paused);
    let (tx, rx, handle) = Worker::spawn(store, lib);
    tx.send(Command::Resume(Some(id))).unwrap();
    let lib = wait_for(&rx, |l| l.tasks[0].status == Status::Complete);
    assert!(
        resumed.load(Ordering::SeqCst),
        "server never received Range request"
    );
    assert_eq!(fs::read(lib.tasks[0].path()).unwrap(), data(0, SIZE));
    assert!(!lib.tasks[0].part().exists());
    tx.send(Command::Remove(id)).unwrap();
    wait_for(&rx, |l| l.tasks.len() == 1);
    assert!(
        lib.tasks[0].path().exists(),
        "removing history deleted user data"
    );
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(addr);
    server.join().unwrap();
}

#[test]
fn video_format_selection_and_filename_safety() {
    use crate::video::{Preview, Quality};
    let preview = Preview::parse(
        br#"{"title":"../../demo:video","formats":[
        {"protocol":"m3u8_native","height":720},{"protocol":"http_dash_segments","height":2160},
        {"protocol":"m3u8_native","height":2160},{"protocol":"http","height":4320,"has_drm":true}
    ]}"#,
        "https://example.net/".into(),
    )
    .unwrap();
    assert_eq!(
        preview.choices,
        vec![
            Quality::Best,
            Quality::Height(2160),
            Quality::Height(720),
            Quality::Mp3,
            Quality::M4a
        ]
    );
    for name in [&preview.title, "NUL", " . ", "/../file", "file.bin\u{202e}"] {
        let filename = Quality::Mp3.filename(name);
        safe_name(&filename).unwrap();
        assert!(filename.ends_with(".mp3"));
    }
    for input in [
        r#"{"is_live":true,"formats":[{"protocol":"https"}]}"#,
        r#"{"formats":[{"protocol":"https","has_drm":true}]}"#,
    ] {
        assert!(Preview::parse(input.as_bytes(), String::new()).is_err());
    }
}

#[test]
#[ignore = "requires a generated media fixture, yt-dlp, and FFmpeg"]
fn local_video_fixture() {
    use crate::video::{Quality, inspect};
    let Ok(base) = std::env::var("JETFETCH_VIDEO_FIXTURE") else {
        return;
    };
    assert!(base.starts_with("http://127.0.0.1:"));
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    lib.settings.parallel = 2;
    let (tx, rx, handle) = Worker::spawn(store, lib);
    for (name, q) in [
        ("index.html", Quality::Best),
        ("master.m3u8", Quality::Height(720)),
        ("jet.mpd", Quality::Best),
        ("jet.mp4", Quality::Mp3),
    ] {
        let preview = inspect(&format!("{base}/{name}"), &AtomicBool::new(false)).unwrap();
        assert!(preview.choices.contains(&q), "{preview:?}");
        let mut input = batch(dir.path(), &preview.url);
        input.video = Some(q);
        input.name = q.filename(&preview.title);
        tx.send(Command::Add(input)).unwrap();
    }
    let lib = wait_for(&rx, |state| {
        state.tasks.len() == 4 && !state.tasks.iter().any(|task| task.status.pending())
    });
    for task in lib.tasks {
        assert_eq!(task.status, Status::Complete, "{:?}", task.error);
        let probe = std::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type:format=duration",
                "-of",
                "json",
            ])
            .arg(task.path())
            .output()
            .unwrap();
        assert!(probe.status.success());
        let media: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
        let streams = media["streams"].as_array().unwrap();
        assert!(streams.iter().any(|s| s["codec_type"] == "audio"));
        assert_eq!(
            streams.iter().any(|s| s["codec_type"] == "video"),
            task.video != Some(Quality::Mp3)
        );
        let length = media["format"]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((length - 12.).abs() < 0.3);
        println!(
            "{}: {} bytes, {} streams, {:.2}s",
            task.name,
            task.total,
            streams.len(),
            length
        );
    }
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
}

fn metainfo(name: &str, payload: &[u8], url: &str) -> Vec<u8> {
    use sha1::{Digest, Sha1};
    let mut info = format!(
        "d6:lengthi{}e4:name{}:{name}12:piece lengthi65536e6:pieces{}:",
        payload.len(),
        name.len(),
        payload.len().div_ceil(65536) * 20
    )
    .into_bytes();
    for piece in payload.chunks(65536) {
        info.extend_from_slice(&Sha1::digest(piece));
    }
    info.extend_from_slice(b"7:privatei1ee");
    let mut raw = b"d4:info".to_vec();
    raw.extend(info);
    raw.extend(format!("8:url-list{}:{url}e", url.len()).as_bytes());
    raw
}

#[test]
fn torrent_info_hash_paths_and_health() {
    use crate::torrent::{LivePeers, Torrent, bit, magnet};
    use serde_json::json;
    use sha1::{Digest, Sha1};
    let payload = data(0, 80000);
    let raw = metainfo("sample.iso", &payload, "http://127.0.0.1/sample.iso");
    let index = raw.windows(10).position(|w| w == b"8:url-list").unwrap();
    let expected = format!("{:x}", Sha1::digest(&raw[7..index]));
    let torrent = Torrent::parse(raw).unwrap();
    assert_eq!(torrent.hash, expected);
    assert_eq!(torrent.manifest().count, 2);
    for name in ["..", "C:", "a/b", "..\\image", "CON"] {
        assert!(Torrent::parse(metainfo(name, b"test", "x")).is_err());
    }
    let magnet_url =
        url::Url::parse(&format!("magnet:?xt=urn:btih:{expected}&dn=sample.iso")).unwrap();
    assert_eq!(
        magnet(&magnet_url).unwrap(),
        ("sample.iso".into(), expected)
    );
    assert!(magnet(&url::Url::parse("magnet:?xt=urn:btmh:1220").unwrap()).is_err());
    assert!(bit("81", 0) && !bit("81", 1) && bit("81", 7) && !bit("81", 8));
    let live = LivePeers::from_rpc(
        4,
        &json!([{"seeder":"true","bitfield":"f0"},{"bitfield":"a0"}]),
        &json!([{"completedLength":"200"}]),
    );
    assert_eq!(live.copies, [2, 1, 2, 1]);
    assert_eq!(live.seeds, 1);
    assert_eq!(live.file_bytes, [200]);
}

#[test]
fn multi_file_torrent_publishes_only_selected_files() {
    use crate::torrent::Torrent;
    let dir = tempdir().unwrap();
    let raw=b"d4:infod5:filesld6:lengthi1e4:pathl1:aeed6:lengthi2e4:pathl1:beee4:name4:test12:piece lengthi65536e6:pieces20:01234567890123456789ee";
    let mut meta = Torrent::parse(raw.to_vec()).unwrap();
    meta.files[1].selected = false;
    let mut input = batch(dir.path(), "");
    input.torrent = Some(Arc::new(meta));
    let lib = Library::default();
    let mut task = lib.prepare(input).unwrap().remove(0);
    let stage = task.part().join("payload/test");
    fs::create_dir_all(&stage).unwrap();
    fs::write(stage.join("a"), b"a").unwrap();
    fs::write(stage.join("b"), b"bb").unwrap();
    fs::create_dir(dir.path().join("test")).unwrap();
    task.publish(&mut lib.reserved()).unwrap();
    assert_eq!(task.name, "test (1)");
    assert_eq!(fs::read(task.path().join("a")).unwrap(), b"a");
    assert!(!task.path().join("b").exists());
}

#[test]
#[ignore = "requires aria2c and a loopback HTTP web seed"]
fn torrent_web_seed() {
    use crate::torrent::Torrent;
    let dir = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let end = stop.clone();
    let server = thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if end.load(Ordering::Relaxed) {
                break;
            }
            thread::spawn(move || {
                let _ = serve(stream, Arc::new(AtomicBool::new(false)));
            });
        }
    });
    let expected = data(0, SIZE);
    let torrent = Torrent::parse(metainfo(
        "sample.iso",
        &expected,
        &format!("http://{addr}/sample.iso"),
    ))
    .unwrap();
    let mut input = batch(dir.path(), "");
    input.torrent = Some(torrent.into());
    let (store, lib) = Store::open(dir.path()).unwrap();
    let (tx, rx, handle) = Worker::spawn(store, lib);
    tx.send(Command::Add(input)).unwrap();
    let lib = wait_for(&rx, |l| {
        l.tasks
            .first()
            .is_some_and(|t| t.done > 0 || t.status == Status::Failed)
    });
    let task = &lib.tasks[0];
    assert_ne!(task.status, Status::Failed, "{:?}", task.error);
    assert!(!task.peer.as_ref().unwrap().bitfield.is_empty());
    let lib = wait_for(&rx, |l| {
        l.tasks.first().is_some_and(|t| !t.status.pending())
    });
    let task = &lib.tasks[0];
    assert_eq!(task.status, Status::Complete, "{:?}", task.error);
    assert_eq!(fs::read(task.path()).unwrap(), expected);
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(addr);
    server.join().unwrap();
}
