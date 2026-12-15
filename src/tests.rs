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
