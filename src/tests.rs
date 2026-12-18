mod queue;
mod seeding;
mod settings;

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

pub(crate) fn batch(dir: &Path, links: &str) -> Batch {
    Batch {
        links: links.into(),
        directory: dir.into(),
        paused: false,
        scheduled_at: None,
        mirrors: false,
        torrent: None,
        video: None,
        clips: Vec::new(),
        captions: None,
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
                    return *state;
                }
                last = *state;
            }
            Ok(Event::Progress(updates)) => {
                last.apply_progress(updates);
                if ready(&last) {
                    return last;
                }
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
fn playlist_selection_and_captions_are_bounded() {
    use crate::video::{Preview, caption_code};
    for code in ["zh-Hans", "en", "es_419", "fr-CA"] {
        assert!(caption_code(code));
    }
    for code in [
        "all",
        "live_chat",
        "-en",
        "en,es",
        "en.*",
        "video:en",
        "../en",
        "",
    ] {
        assert!(!caption_code(code));
    }
    let list = Preview::playlist(
        br#"{"entries":[
        {"_type":"url","url":"https://example.org/clip","title":"First"},
        {"webpage_url":"https://example.org/clip","title":"Duplicate"},
        {"url":"https://cdn.example.org/private?expires=1"},
        {"webpage_url":"https://example.org/live","is_live":true},
        {"webpage_url":"https://example.org/protected","has_drm":true},
        {"_type":"url","url":"file:///tmp/unsafe"},
        {"_type":"url","url":"https://example.org/second","title":"First"}
    ]}"#,
        "https://example.org/list".into(),
    )
    .unwrap();
    assert_eq!(list.clips.len(), 2);
    assert!(list.clips.iter().all(|c| c.selected));
    let dir = tempdir().unwrap();
    let mut input = batch(dir.path(), "");
    input.video = Some(crate::video::Quality::Best);
    input.clips = list.clips;
    let tasks = Library::default().prepare(input).unwrap();
    assert_eq!(tasks[0].name, "First.mp4");
    assert_ne!(tasks[1].name, tasks[0].name);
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
        ("caption.html", Quality::Best),
    ] {
        let preview = inspect(
            &format!("{base}/{name}"),
            false,
            &AtomicBool::new(false),
            "",
        )
        .unwrap();
        assert!(preview.choices.contains(&q), "{preview:?}");
        let mut input = batch(dir.path(), &preview.url);
        input.video = Some(q);
        input.name = q.filename(&preview.title);
        if name == "caption.html" {
            assert!(preview.captions.iter().any(|s| s == "en"), "{preview:?}");
            input.captions = Some("en".to_string());
        }
        tx.send(Command::Add(input)).unwrap();
    }
    tx.send(Command::Add(batch(
        dir.path(),
        &format!("{base}/subtitles.vtt"),
    )))
    .unwrap();
    wait_for(&rx, |state| {
        state.tasks.len() == 6 && !state.tasks.iter().any(|task| task.status.pending())
    });
    let preview = inspect(
        &format!("{base}/series.html"),
        true,
        &AtomicBool::new(false),
        "",
    )
    .unwrap();
    assert_eq!(preview.clips.len(), 2, "{preview:?}");
    let mut input = batch(dir.path(), "");
    input.video = Some(Quality::Best);
    input.clips = preview.clips;
    tx.send(Command::Add(input)).unwrap();
    let lib = wait_for(&rx, |state| {
        state.tasks.len() == 8 && !state.tasks.iter().any(|task| task.status.pending())
    });
    for task in lib.tasks {
        assert_eq!(task.status, Status::Complete, "{:?}", task.error);
        if task.video.is_none() {
            assert!(
                fs::read_to_string(task.path())
                    .unwrap()
                    .contains("JetFetch local subtitle check")
            );
            continue;
        }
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
        assert_eq!(
            streams.iter().any(|s| s["codec_type"] == "subtitle"),
            task.captions.is_some()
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

pub(crate) fn metainfo(name: &str, payload: &[u8], url: &str) -> Vec<u8> {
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
    task.gid = Some("live-seed".into());
    let peer = task.peer.as_mut().unwrap();
    peer.seed_started = Some(timestamp());
    peer.bitfield = "80".into();
    peer.uploaded = 3;
    assert_eq!(peer.progress(3, 3), (1, 1));
    peer.selected = vec![2];
    assert_eq!(peer.progress(3, 3), (2, 2));
    peer.selected = vec![1];
    task.publish(&mut lib.reserved()).unwrap();
    // Both files occupy one piece. Only the selected byte counts as saved.
    assert_eq!(task.done, 1);
    assert_eq!(task.peer.as_ref().unwrap().share_ratio(task.done), Some(1.));
    assert_eq!(task.name, "test (1)");
    assert_eq!(fs::read(task.path().join("a")).unwrap(), b"a");
    assert!(!task.path().join("b").exists());
    fs::write(task.path().join("a"), b"edited").unwrap();
    assert_eq!(fs::read(stage.join("a")).unwrap(), b"a");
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

// A deliberately per-connection-limited loopback fixture. The comparison
// exercises the same split and checksum options as a user-created download.
#[test]
#[ignore = "local throughput comparison, run in release mode with aria2c"]
fn range_benchmark() {
    use super::engine::Engine;
    use std::sync::atomic::AtomicUsize;
    const LENGTH: usize = 32 * 1024 * 1024;
    const BLOCK: usize = 64 * 1024;
    const CHECKSUM: &str = "83ee47245398adee79bd9c0a8bc57b821e92aba10f5f9ade8a5d1fae4d8c4302";
    fn respond(mut s: TcpStream, ranges: &AtomicUsize) -> std::io::Result<()> {
        let mut span = None;
        for line in BufReader::new(&s).lines() {
            let line = line?.to_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("range: bytes=")
                && let Some((first, last)) = value.split_once('-')
            {
                span = Some((
                    first.parse().unwrap_or(0),
                    last.parse().unwrap_or(LENGTH - 1),
                ));
            }
        }
        let (start, end) = span.unwrap_or((0, LENGTH - 1));
        if span.is_some() {
            ranges.fetch_add(1, Ordering::Relaxed);
            write!(
                s,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{end}/{LENGTH}\r\n"
            )?;
        } else {
            write!(s, "HTTP/1.1 200 OK\r\n")?;
        }
        write!(
            s,
            "Content-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            end + 1 - start
        )?;
        for i in (start..=end).step_by(BLOCK) {
            thread::sleep(Duration::from_millis(16));
            s.write_all(&[0u8; BLOCK][..BLOCK.min(end + 1 - i)])?;
        }
        Ok(())
    }
    let temp = tempdir().unwrap();
    let lib = Library::default();
    let engine = Engine::launch(&lib.settings).unwrap();
    for count in [1, 8] {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let ranges = Arc::new(AtomicUsize::new(0));
        let requests = ranges.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let handle = thread::spawn(move || {
            for stream in server.incoming().flatten() {
                if done.load(Ordering::Relaxed) {
                    break;
                }
                let ranges = requests.clone();
                thread::spawn(move || {
                    let _ = respond(stream, &ranges);
                });
            }
        });
        let mut input = batch(temp.path(), &format!("http://{addr}/sample-{count}.bin"));
        input.checksum = CHECKSUM.into();
        let mut task = lib.prepare(input).unwrap().remove(0);
        let start = Instant::now();
        let settings = Settings {
            connections: count,
            ..lib.settings.clone()
        };
        let id = engine.start(&mut task, &settings).unwrap();
        let mut peak = 0;
        loop {
            assert!(start.elapsed() < Duration::from_secs(60));
            let progress = engine.poll(std::slice::from_ref(&id)).unwrap().remove(0);
            peak = peak.max(
                progress
                    .connections
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(0),
            );
            if progress.status == "complete" {
                break;
            }
            assert_ne!(
                progress.status, "error",
                "aria2 error {:?}",
                progress.error_code
            );
            thread::sleep(Duration::from_millis(40));
        }
        task.publish(&mut lib.reserved()).unwrap();
        let seconds = start.elapsed().as_secs_f64();
        assert_eq!(task.total, LENGTH as u64);
        let bytes = fs::read(task.path()).unwrap();
        assert!(bytes.iter().all(|b| *b == 0));
        let n = ranges.load(Ordering::Relaxed);
        println!(
            "split={count}, peak connections={peak}, Range requests={n}, time={seconds:.3}s, speed={:.2} MiB/s, SHA-256 OK",
            32. / seconds
        );
        if count > 1 {
            assert!(n > 0 && peak > 1);
        }
        stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(addr);
        handle.join().unwrap();
    }
}

#[test]
#[ignore = "measures a synthetic history on a private temporary volume"]
fn history_benchmark() {
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    for block in 0..100 {
        let lines = (0..100)
            .map(|offset| {
                format!(
                    "https://archive.example.org/sample-{:05}.zip",
                    block * 100 + offset
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let mut tasks = lib.prepare(batch(dir.path(), &lines)).unwrap();
        for task in &mut tasks {
            task.total = 80 * 1024 * 1024;
            task.done = task.total;
            task.status = Status::Complete;
        }
        lib.tasks.extend(tasks);
    }
    let start = Instant::now();
    store.save(&lib).unwrap();
    let save = start.elapsed();
    drop(store);
    let start = Instant::now();
    let (_, copy) = Store::open(dir.path()).unwrap();
    let read = start.elapsed();
    assert_eq!(copy.tasks.len(), lib.tasks.len());
    assert_eq!(copy.tasks.last().unwrap().name, "sample-09999.zip");
    let len = fs::metadata(dir.path().join("library.json")).unwrap().len();
    println!("10,000 completed tasks, {len} bytes, save {save:?}, open {read:?}");
}

#[test]
fn history_survives_statistics_retention_and_old_profiles() {
    let dir = tempdir().unwrap();
    let (store, mut library) = Store::open(dir.path()).unwrap();
    library.tasks=library.prepare(batch(dir.path(),
        "https://example.org/report.pdf?signature=keep-private\nhttps://example.org/part.zip\nhttps://example.org/error.zip")).unwrap();
    let old = crate::history::since(90);
    let task = &mut library.tasks[0];
    task.created = old - 30;
    task.complete(1024);
    task.finished = Some(old);
    let id = task.id;
    library.tasks[1].status = Status::Paused;
    library.tasks[2].fail("404".to_string());
    let failed = library.tasks[2].finished;
    library.daily.insert("2001-01-01".into(), Daily::default());
    store.save(&library).unwrap();
    drop(store);
    let (store, loaded) = Store::open(dir.path()).unwrap();
    assert!(loaded.daily.is_empty());
    assert_eq!(loaded.tasks.len(), 3);
    assert_eq!(loaded.tasks[0].id, id);
    assert_eq!(loaded.tasks[0].history_time(), old);
    assert_eq!(loaded.tasks[1].status, Status::Paused);
    assert_eq!(loaded.tasks[2].finished, failed);
    assert!(loaded.tasks[2].finished.is_some());
    assert!(old < crate::history::since(30));
    assert!(!crate::history::display_time(old).is_empty());
    // Simulate a pre-1.0 record without a finish timestamp.
    let file = dir.path().join("library.json");
    let mut json = serde_json::to_value(&loaded).unwrap();
    json["tasks"][0].as_object_mut().unwrap().remove("finished");
    for key in ["retry_limit", "proxy", "trackers", "seeding"] {
        json["settings"].as_object_mut().unwrap().remove(key);
    }
    fs::write(file, serde_json::to_vec(&json).unwrap()).unwrap();
    drop(store);
    let (_, old_layout) = Store::open(dir.path()).unwrap();
    assert_eq!(old_layout.tasks[0].history_time(), old - 30);
    assert_eq!(old_layout.tasks[0].finished, None);
    assert_eq!(old_layout.settings.retry_limit, 3);
    assert!(old_layout.settings.proxy.is_empty());
    assert!(old_layout.settings.trackers.is_empty());
    assert!(!old_layout.settings.seeding.enabled());
    assert!(
        old_layout
            .tasks
            .iter()
            .all(|d| d.retry.is_none() && d.scheduled_at.is_none())
    );
}

#[test]
fn history_export_is_private_bounded_and_never_overwrites() {
    let dir = tempdir().unwrap();
    let mut tasks=Library::default().prepare(batch(dir.path(),
       "https://example.org/%3D1%2B2.csv?key=private-query\nhttps://example.org/skip.txt\nhttps://example.com/pending")).unwrap();
    tasks[0].complete(4096);
    tasks[1].complete(9900);
    let ids = [tasks[0].id, tasks[2].id];
    let file = dir.path().join("history.csv");
    crate::history::export(&tasks, &ids, &file).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.contains("example.org") && text.contains("4096") && text.contains("'=1+2.csv"));
    for forbidden in [
        "private-query",
        "skip.txt",
        "pending",
        dir.path().to_str().unwrap(),
    ] {
        assert!(!text.contains(forbidden));
    }
    assert!(crate::history::export(&tasks, &ids, &file).is_err());
    assert_eq!(text, fs::read_to_string(file).unwrap());
    assert!(crate::history::export(&tasks, &ids, &dir.path().join("bad.cmd")).is_err());
}

#[test]
#[ignore = "starts the packaged aria2 engine, does not make external requests"]
fn clearing_history_preserves_files_and_unselected_rows() {
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    lib.tasks = lib
        .prepare(batch(
            dir.path(),
            "https://example.com/a.zip\nhttps://example.com/b.zip\nhttps://example.com/c.zip",
        ))
        .unwrap();
    let id = lib.tasks[0].id;
    let file = lib.tasks[0].path();
    fs::write(&file, b"fixture").unwrap();
    lib.tasks[0].complete(7);
    lib.tasks[1].complete(11);
    lib.tasks[2].fail("404".into());
    let failed = lib.tasks[2].id;
    lib.daily
        .entry(today().to_string())
        .or_default()
        .record(&lib.tasks[0]);
    store.save(&lib).unwrap();
    let (tx, rx, handle) = Worker::spawn(store, lib);
    tx.send(Command::ClearCompleted([id, failed].into_iter().collect()))
        .unwrap();
    wait_for(&rx, |state| state.tasks.len() == 2);
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    let (_, reopened) = Store::open(dir.path()).unwrap();
    assert_eq!(
        reopened
            .tasks
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["b.zip", "c.zip"]
    );
    assert_eq!(reopened.tasks[1].status, Status::Failed);
    assert_eq!(reopened.daily.values().next().unwrap().total(), 7);
    assert_eq!(fs::read(file).unwrap(), b"fixture");
}

#[test]
fn long_collision_names_remain_valid_after_restart() {
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    let name = format!("{}x.mp4", "文".repeat(75));
    for i in 0..12 {
        let mut add = batch(dir.path(), &format!("https://public.example/{i}"));
        add.name = name.clone();
        add.paused = true;
        let task = lib.prepare(add).unwrap().pop().unwrap();
        assert!(task.name.len() <= 230 && task.name.ends_with(".mp4"));
        lib.tasks.push(task);
    }
    store.save(&lib).unwrap();
    drop(store);
    let (_, after) = Store::open(dir.path()).unwrap();
    assert_eq!(after.tasks.len(), 12);
    assert!(after.tasks[11].name.ends_with(" (11).mp4"));
}
