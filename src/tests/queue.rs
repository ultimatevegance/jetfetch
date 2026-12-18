use super::*;
use crate::worker::BulkAction;
use std::{collections::HashMap, sync::mpsc};

type Requests = HashMap<String, Vec<u64>>;

#[test]
fn restart_enforces_a_lowered_retry_limit_before_scheduling() {
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    lib.tasks = lib
        .prepare(batch(
            dir.path(),
            "https://example.org/a\nhttps://example.org/b",
        ))
        .unwrap();
    lib.settings.retry_limit = 1;
    for (i, task) in lib.tasks.iter_mut().enumerate() {
        task.retry = Some(crate::schedule::Retry {
            attempt: i as u8 + 1,
            at: 1,
        });
        task.error = Some("503".to_owned());
    }
    store.save(&lib).unwrap();
    drop(store);
    let (_, lib) = Store::open(dir.path()).unwrap();
    assert!(lib.tasks[0].due(timestamp()));
    assert_eq!(lib.tasks[1].status, Status::Failed);
    assert_eq!(lib.tasks[1].error.as_deref(), Some("503"));
    assert!(lib.tasks[1].retry.is_none() && !lib.tasks[1].due(timestamp()));
}

fn fixture(lib: &mut Library) -> (String, impl FnOnce() -> Requests + use<>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    lib.settings.proxy = format!("http://{}", listener.local_addr().unwrap());
    lib.settings.parallel = 1;
    lib.settings.connections = 1;
    lib.settings.retry_limit = 1;
    let (stop, shutdown) = mpsc::channel();
    let server = thread::spawn(move || proxy(listener, shutdown));
    // Reserve a separate origin port so only the configured proxy can respond.
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    (
        format!("http://{}", origin.local_addr().unwrap()),
        move || {
            drop(origin);
            drop(stop);
            server.join().unwrap()
        },
    )
}

// Capture request times at the proxy, independently of worker snapshot delivery.
fn proxy(listener: TcpListener, stop: mpsc::Receiver<()>) -> Requests {
    let mut requests = Requests::new();
    listener.set_nonblocking(true).unwrap();
    loop {
        let (mut stream, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if matches!(
                    stop.recv_timeout(Duration::from_millis(10)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    continue;
                }
                return requests;
            }
            Err(e) => panic!("{e}"),
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut lines = BufReader::new(&stream).lines();
        let request = lines.next().unwrap().unwrap();
        let url = request.strip_prefix("GET http://127.0.0.1:").unwrap();
        let name = url
            .split_once('/')
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        let times = requests.entry(name.to_owned()).or_default();
        times.push(timestamp());
        for line in lines {
            if line.unwrap().is_empty() {
                break;
            }
        }
        let (status, body) = match name {
            "busy" if times.len() == 1 => ("503 Service Unavailable", ""),
            "limited" => ("429 Too Many Requests", ""),
            "denied" => ("403 Forbidden", ""),
            "missing" => ("404 Not Found", ""),
            _ => ("200 OK", name),
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    }
}

#[test]
#[ignore = "requires aria2c and a loopback HTTP proxy"]
fn temporary_errors_stop_at_retry_limit_and_permanent_errors_do_not_retry() {
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    let (base, finish) = fixture(&mut lib);
    lib.settings.directory = dir.path().into();
    let (tx, rx, handle) = Worker::spawn(store, lib);
    tx.send(Command::Add(batch(
        dir.path(),
        &format!("{base}/limited\n{base}/denied"),
    )))
    .unwrap();
    let failed = wait_for(&rx, |l| {
        l.tasks.len() == 2 && l.tasks.iter().all(|task| task.status == Status::Failed)
    });
    assert!(
        failed
            .tasks
            .iter()
            .all(|task| task.retry.is_none() && task.finished.is_some())
    );
    let mut settings = failed.settings;
    settings.retry_limit = 0;
    tx.send(Command::Configure(settings)).unwrap();
    tx.send(Command::Add(batch(dir.path(), &format!("{base}/busy"))))
        .unwrap();
    wait_for(&rx, |l| {
        l.tasks.len() == 3 && l.tasks[2].status == Status::Failed
    });
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    let requests = finish();
    assert_eq!(requests["limited"].len(), 2);
    assert_eq!(requests["denied"].len(), 1);
    assert_eq!(requests["busy"].len(), 1);
}

#[test]
#[ignore = "requires aria2c and two active loopback transfers"]
fn bulk_remove_stops_active_writers_and_keeps_unselected_partial_files() {
    let dir = tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let connections: Vec<_> = listener
            .incoming()
            .take(2)
            .map(|stream| {
                thread::spawn(move || {
                    let stream = stream.unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    stream
                        .set_write_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let _ = serve(stream, Arc::new(AtomicBool::new(false)));
                })
            })
            .collect();
        for connection in connections {
            connection.join().unwrap();
        }
    });
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    lib.settings.parallel = 2;
    lib.settings.connections = 1;
    lib.tasks = lib
        .prepare(batch(
            dir.path(),
            &format!("http://{addr}/first\nhttp://{addr}/second\nhttp://{addr}/keep"),
        ))
        .unwrap();
    // Both deadlines passed while JetFetch was closed. A paused task stays paused.
    for task in &mut lib.tasks {
        task.scheduled_at = Some(timestamp() - 1);
    }
    lib.tasks[2].status = Status::Paused;
    let keep = lib.tasks[2].part();
    fs::write(&keep, b"keep").unwrap();
    store.save(&lib).unwrap();
    drop(store);
    let (store, lib) = Store::open(dir.path()).unwrap();
    let (tx, rx, handle) = Worker::spawn(store, lib);
    let active = wait_for(&rx, |l| {
        l.tasks.len() == 3
            && l.tasks[..2]
                .iter()
                .all(|t| t.status == Status::Active && t.done > 0)
    });
    assert!(
        active.tasks[..2]
            .iter()
            .all(|t| t.part().is_file() && t.scheduled_at.is_none())
    );
    let ids = active.tasks[..2].iter().map(|t| t.id).collect();
    tx.send(Command::Bulk(BulkAction::Remove, ids)).unwrap();
    let left = wait_for(&rx, |l| l.tasks.len() == 1);
    assert_eq!(left.tasks[0].id, active.tasks[2].id);
    assert_eq!(left.tasks[0].status, Status::Paused);
    server.join().unwrap();
    for task in &active.tasks[..2] {
        assert!(!task.path().exists() && !task.part().exists() && !task.control().exists());
    }
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    let (_, restored) = Store::open(dir.path()).unwrap();
    assert_eq!(restored.tasks.len(), 1);
    assert_eq!(fs::read(keep).unwrap(), b"keep");
}

#[test]
#[ignore = "requires aria2c and a loopback HTTP proxy"]
fn scheduled_and_backing_off_jobs_yield_the_slot_and_survive_restart() {
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    let (base, finish) = fixture(&mut lib);
    let scheduled = timestamp() + 8;
    let mut later = batch(dir.path(), &format!("{base}/later"));
    later.scheduled_at = Some(scheduled);
    lib.tasks = lib.prepare(later).unwrap();
    let (tx, rx, handle) = Worker::spawn(store, lib);
    tx.send(Command::Add(batch(
        dir.path(),
        &format!("{base}/busy\n{base}/missing"),
    )))
    .unwrap();
    let state = wait_for(&rx, |l| {
        l.tasks.len() == 3 && l.tasks[2].status == Status::Failed
    });
    let retry = state.tasks[1].retry.expect("503 should back off");
    assert_eq!(retry.attempt, 1);
    assert_eq!(state.tasks[1].status, Status::Queued);
    assert!(state.tasks[1].error.is_some());
    assert!(state.tasks[2].retry.is_none());
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();

    let (store, lib) = Store::open(dir.path()).unwrap();
    assert_eq!(lib.tasks[0].scheduled_at, Some(scheduled));
    let restored = lib.tasks[1].retry.unwrap();
    assert_eq!((restored.attempt, restored.at), (1, retry.at));
    let (tx, rx, handle) = Worker::spawn(store, lib);
    let state = wait_for(&rx, |l| {
        l.tasks.len() == 3 && l.tasks.iter().all(|t| !t.status.pending())
    });
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    let requests = finish();
    assert_eq!(requests["missing"].len(), 1);
    assert_eq!(requests["busy"].len(), 2);
    assert_eq!(requests["later"].len(), 1);
    assert!(requests["missing"][0] < retry.at.min(scheduled));
    assert!(requests["busy"][1] >= retry.at);
    assert!(requests["later"][0] >= scheduled);
    assert_eq!(state.tasks[2].status, Status::Failed);
    for task in &state.tasks[..2] {
        assert_eq!(task.status, Status::Complete);
        assert!(task.retry.is_none() && task.scheduled_at.is_none() && task.error.is_none());
        assert_eq!(fs::read_to_string(task.path()).unwrap(), task.name);
    }
}

#[test]
#[ignore = "requires aria2c and a loopback HTTP proxy"]
fn bulk_actions_respect_ids_states_and_published_files() {
    use BulkAction::*;
    use Status::*;

    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    let (base, finish) = fixture(&mut lib);
    let links = [
        "later", "keep", "backoff", "failed", "other", "done", "paused",
    ]
    .map(|name| format!("{base}/{name}"))
    .join("\n");
    lib.tasks = lib.prepare(batch(dir.path(), &links)).unwrap();
    let at = timestamp() + 3600;
    let tasks = &mut lib.tasks;
    tasks[0].scheduled_at = Some(at);
    tasks[1].scheduled_at = Some(at);
    tasks[2].retry = Some(crate::schedule::Retry { attempt: 1, at });
    tasks[2].error = Some("503".into());
    tasks[3].fail("404".into());
    tasks[4].fail("404".into());
    tasks[5].complete(4);
    tasks[6].status = Paused;
    let published = tasks[5].path();
    fs::write(&published, b"done").unwrap();
    let partial = tasks[0].part();
    let keep = tasks[1].part();
    fs::write(&partial, b"remove").unwrap();
    fs::write(&keep, b"keep").unwrap();
    let ids = tasks.iter().map(|t| t.id).collect::<Vec<_>>();
    let (tx, rx, handle) = Worker::spawn(store, lib);
    let bulk = |action, indices: &[usize]| {
        tx.send(Command::Bulk(
            action,
            indices.iter().map(|&i| ids[i]).collect(),
        ))
        .unwrap();
    };
    let selected = &[0, 2, 3, 5];
    bulk(Pause, selected);
    let state = wait_for(&rx, |l| l.tasks.len() == 7 && l.tasks[2].status == Paused);
    assert_eq!(state.tasks[0].status, Paused);
    assert!(state.tasks[2].retry.is_none() && state.tasks[2].error.is_none());
    assert_eq!(state.tasks[1].status, Queued);
    bulk(Resume, selected);
    let state = wait_for(&rx, |l| l.tasks.len() == 7 && l.tasks[2].status == Complete);
    assert_eq!(state.tasks[0].scheduled_at, Some(at));
    assert_eq!(state.tasks[0].status, Queued);
    assert_eq!(state.tasks[3].status, Failed);
    assert_eq!(state.tasks[6].status, Paused);
    bulk(Retry, &[3, 5, 6]);
    let state = wait_for(&rx, |l| l.tasks.len() == 7 && l.tasks[3].status == Complete);
    assert_eq!(state.tasks[4].status, Failed);
    assert_eq!(state.tasks[6].status, Paused);
    bulk(Schedule(Some(at + 60)), &[0, 5, 6]);
    let state = wait_for(&rx, |l| {
        l.tasks.len() == 7 && l.tasks[6].scheduled_at == Some(at + 60)
    });
    assert_eq!(state.tasks[0].scheduled_at, Some(at + 60));
    assert_eq!(state.tasks[1].scheduled_at, Some(at));
    assert_eq!(state.tasks[5].status, Complete);
    bulk(Schedule(None), &[6]);
    wait_for(&rx, |l| l.tasks.len() == 7 && l.tasks[6].status == Complete);
    bulk(Remove, selected);
    wait_for(&rx, |l| l.tasks.len() == 3);
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    let requests = finish();
    assert_eq!(requests.len(), 3);
    for name in ["backoff", "failed", "paused"] {
        assert_eq!(requests[name].len(), 1);
        assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), name);
    }
    let (_, lib) = Store::open(dir.path()).unwrap();
    assert_eq!(
        lib.tasks
            .iter()
            .map(|t| (t.id, t.status))
            .collect::<Vec<_>>(),
        [(ids[1], Queued), (ids[4], Failed), (ids[6], Complete)]
    );
    assert!(!partial.exists());
    assert_eq!(fs::read(keep).unwrap(), b"keep");
    assert_eq!(fs::read(published).unwrap(), b"done");
}

#[test]
#[ignore = "requires aria2c and two loopback listeners"]
fn paused_download_resumes_through_the_new_proxy_with_range() {
    let dir = tempdir().unwrap();
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/data.bin", origin.local_addr().unwrap());
    let new_proxy = proxy.local_addr().unwrap();
    let direct = thread::spawn(move || {
        let (stream, _) = origin.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let _ = serve(stream, Arc::new(AtomicBool::new(false)));
    });
    let stop = Arc::new(AtomicBool::new(false));
    let shutdown = stop.clone();
    let forwarded = thread::spawn(move || {
        let range = Arc::new(AtomicBool::new(false));
        // aria2 can probe the size before the actual Range request.
        for stream in proxy.incoming().flatten() {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let _ = serve(stream, range.clone());
        }
        range.load(Ordering::SeqCst)
    });
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    lib.settings.directory = dir.path().into();
    lib.settings.connections = 1;
    let (tx, rx, handle) = Worker::spawn(store, lib);
    tx.send(Command::Add(batch(dir.path(), &url))).unwrap();
    let active = wait_for(&rx, |lib| {
        lib.tasks.first().is_some_and(|t| t.done > 1_100_000)
    });
    let id = active.tasks[0].id;
    tx.send(Command::Bulk(BulkAction::Pause, [id].into()))
        .unwrap();
    let paused = wait_for(&rx, |lib| {
        lib.tasks
            .first()
            .is_some_and(|t| t.status == Status::Paused)
    });
    assert!(paused.tasks[0].gid.is_none());
    assert!(paused.tasks[0].control().exists());
    let mut changed = paused.settings;
    changed.proxy = new_proxy.to_string();
    tx.send(Command::Configure(changed)).unwrap();
    tx.send(Command::Bulk(BulkAction::Resume, [id].into()))
        .unwrap();
    let complete = wait_for(&rx, |lib| {
        lib.tasks
            .first()
            .is_some_and(|t| matches!(t.status, Status::Complete | Status::Failed))
    });
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    stop.store(true, Ordering::Relaxed);
    let _ = TcpStream::connect(new_proxy);
    direct.join().unwrap();
    assert_eq!(
        complete.tasks[0].status,
        Status::Complete,
        "{:?}",
        complete.tasks[0].error
    );
    assert!(forwarded.join().unwrap());
    assert_eq!(fs::read(complete.tasks[0].path()).unwrap(), data(0, SIZE));
}
