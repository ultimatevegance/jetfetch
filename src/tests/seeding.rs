use super::*;
use crate::torrent::{SeedLimits, Torrent};
use serde_json::json;
use std::{
    io::{Read, Seek},
    sync::mpsc,
};

#[test]
fn seed_limits_distinguish_disabled_from_ratio_only() {
    for (minutes, ratio, expected) in [
        (0., 0., json!({"seed-time":"0", "seed-ratio":"0"})),
        (0.05, 0., json!({"seed-time":"0.05", "seed-ratio":"0"})),
        (0., 0.5, json!({"seed-ratio":"0.5"})),
    ] {
        let mut options = json!({});
        SeedLimits { minutes, ratio }.options(&mut options);
        assert_eq!(options, expected);
    }
}

#[test]
#[ignore = "requires aria2c; loopback web seed and tracker only"]
fn public_torrent_publishes_before_seed_timeout() {
    check_seeding(
        "timed.iso",
        SeedLimits {
            minutes: 0.05,
            ratio: 1.,
        },
        SeedEnd::Automatic,
    );
}

#[test]
#[ignore = "requires aria2c; loopback web seed, tracker and peer only"]
fn public_torrent_stops_at_share_ratio() {
    check_seeding(
        "upload.iso",
        SeedLimits {
            minutes: 0.,
            ratio: 0.01,
        },
        SeedEnd::Automatic,
    );
}

#[test]
#[ignore = "requires aria2c; loopback web seed and tracker only"]
fn private_ratio_seed_frees_download_slot_and_survives_history_clear_until_manual_stop() {
    check_seeding(
        "ratio.iso",
        SeedLimits {
            minutes: 0.,
            ratio: 0.5,
        },
        SeedEnd::Manual,
    );
}

#[test]
#[ignore = "requires aria2c; loopback web seed and tracker only"]
fn disabling_seeding_globally_stops_active_seed() {
    check_seeding(
        "disable.iso",
        SeedLimits {
            minutes: 0.,
            ratio: 0.5,
        },
        SeedEnd::Disable,
    );
}

#[test]
#[ignore = "requires aria2c; local fixtures only"]
fn restart_retires_published_seed_and_preserves_paused_payload() {
    let dir = tempdir().unwrap();
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    lib.settings.seeding.ratio = 1.;
    let staged = ["seed.iso", "paused.iso"].map(|name| {
        let mut input = batch(dir.path(), "");
        let raw = metainfo(name, b"data", "http://127.0.0.1/file");
        input.torrent = Some(Torrent::parse(raw).unwrap().into());
        input.paused = true;
        let task = lib.prepare(input).unwrap().remove(0);
        let payload = task.part().join("payload");
        fs::create_dir_all(&payload).unwrap();
        fs::write(payload.join(name), b"data").unwrap();
        lib.tasks.push(task);
        payload.join(name)
    });
    let mut reserved = lib.reserved();
    let seed = &mut lib.tasks[0];
    seed.gid = Some("live-seed".into());
    let peer = seed.peer.as_mut().unwrap();
    peer.seed_started = Some(timestamp());
    peer.uploaded = 2;
    seed.publish(&mut reserved).unwrap();
    let stage = seed.part();
    let file = seed.path();
    fs::write(&file, b"edited").unwrap();
    assert_eq!(fs::read(&staged[0]).unwrap(), b"data");
    store.save(&lib).unwrap();
    drop(store); // No worker shutdown to retire the seed.

    let (store, lib) = Store::open(dir.path()).unwrap();
    assert!(lib.tasks[0].peer.as_ref().unwrap().seed_started.is_some());
    let (tx, rx, handle) = Worker::spawn(store, lib);
    let recovered = wait_for(&rx, |_| true);
    let seed = &recovered.tasks[0];
    assert_eq!(seed.status, Status::Complete);
    assert!(seed.gid.is_none());
    let peer = seed.peer.as_ref().unwrap();
    assert_eq!(peer.seed_started, None);
    assert_eq!(peer.uploaded, 2);
    assert!(!stage.try_exists().unwrap());
    assert_eq!(recovered.tasks[1].status, Status::Paused);
    assert_eq!(fs::read(&staged[1]).unwrap(), b"data");
    assert_eq!(fs::read(file).unwrap(), b"edited");
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
}

fn tracker(mut stream: TcpStream, ports: &mpsc::Sender<u16>) -> std::io::Result<()> {
    let mut lines = BufReader::new(&stream).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    if request.starts_with("GET /announce?") && request.contains("info_hash=") {
        let query = request
            .split_once('?')
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        let port = query
            .split('&')
            .find_map(|p| p.strip_prefix("port="))
            .unwrap()
            .parse()
            .unwrap();
        ports.send(port).unwrap();
    }
    for line in lines {
        if line?.is_empty() {
            break;
        }
    }
    let body = "d8:intervali600e5:peers0:e";
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

const BLOCK: usize = 16 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);

fn peer_message(stream: &mut TcpStream, kind: u8) -> Vec<u8> {
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < TIMEOUT, "waiting for BT message {kind}");
        let mut prefix = [0; 4];
        stream.read_exact(&mut prefix).unwrap();
        let len = u32::from_be_bytes(prefix) as usize;
        assert!(len <= BLOCK + 9);
        let mut msg = vec![0; len];
        stream.read_exact(&mut msg).unwrap();
        if msg.first() == Some(&kind) {
            return msg;
        }
    }
}

fn fetch_piece(port: u16, hash: &str, index: u32, expected: &[u8]) {
    let addr = ([127, 0, 0, 1], port).into();
    let mut stream = TcpStream::connect_timeout(&addr, TIMEOUT).unwrap();
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    stream.set_write_timeout(Some(TIMEOUT)).unwrap();
    let mut handshake = [0; 68];
    handshake[..20].copy_from_slice(b"\x13BitTorrent protocol");
    handshake[28..48].copy_from_slice(&data_encoding::HEXLOWER.decode(hash.as_bytes()).unwrap());
    handshake[48..].copy_from_slice(b"-JF1100-loopbackpeer");
    stream.write_all(&handshake).unwrap();
    let mut reply = [0; 68];
    stream.read_exact(&mut reply).unwrap();
    assert_eq!(reply[28..48], handshake[28..48]);
    stream.write_all(&[0, 0, 0, 1, 2]).unwrap(); // interested
    peer_message(&mut stream, 1); // unchoke

    for offset in (0..expected.len()).step_by(BLOCK) {
        let mut request = [0; 17];
        request[3] = 13;
        request[4] = 6; // request
        request[5..9].copy_from_slice(&index.to_be_bytes());
        request[9..13].copy_from_slice(&(offset as u32).to_be_bytes());
        request[13..].copy_from_slice(&(BLOCK as u32).to_be_bytes());
        if offset == 5 * BLOCK {
            // Give aria2 time to evaluate the ratio. Five blocks already
            // exceed 1% of the published bytes, but not the verified bytes.
            thread::sleep(Duration::from_secs(2));
        }
        stream.write_all(&request).unwrap();
        let piece = peer_message(&mut stream, 7);
        assert_eq!(piece[1..9], request[5..13]);
        assert_eq!(piece[9..], expected[offset..offset + BLOCK]);
    }
}

enum SeedEnd {
    Automatic,
    Partial,
    Manual,
    Disable,
}

#[test]
#[ignore = "requires aria2c; loopback web seed and tracker only"]
fn partial_selection_resumes_and_seeds_until_timeout() {
    check_seeding(
        "timed",
        SeedLimits {
            minutes: 0.05,
            ratio: 0.,
        },
        SeedEnd::Partial,
    );
}

#[test]
#[ignore = "requires aria2c; loopback web seed, tracker and peer only"]
fn partial_selection_seeds_to_shared_piece_ratio() {
    check_seeding(
        "shared",
        SeedLimits {
            minutes: 0.,
            ratio: 0.01,
        },
        SeedEnd::Partial,
    );
}

// Both web-seed paths serve the same 6 MiB fixture. The middle 4 MiB
// piece straddles the files; the last belongs entirely to the skipped file.
const PIECE: usize = 4 * 1024 * 1024;

fn partial_torrent(name: &str, payload: &[u8], url: &str) -> Torrent {
    use sha1::{Digest, Sha1};
    let mut raw = b"d4:infod5:filesl".to_vec();
    for member in ["keep", "skip"] {
        write!(raw, "d6:lengthi{SIZE}e4:pathl4:{member}ee").unwrap();
    }
    write!(
        raw,
        "e4:name{}:{name}12:piece lengthi{PIECE}e6:pieces60:",
        name.len()
    )
    .unwrap();
    for piece in payload.repeat(2).chunks(PIECE) {
        raw.extend_from_slice(&Sha1::digest(piece));
    }
    write!(raw, "e8:url-list{}:{url}e", url.len()).unwrap();
    let mut torrent = Torrent::parse(raw).unwrap();
    torrent.files[1].selected = false;
    torrent
}

fn check_seeding(name: &str, limits: SeedLimits, end: SeedEnd) {
    let partial = matches!(end, SeedEnd::Partial);
    let public = partial || matches!(end, SeedEnd::Automatic);
    let dir = tempdir().unwrap();
    let web = TcpListener::bind("127.0.0.1:0").unwrap();
    let announce = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = web.local_addr().unwrap();
    let tracker_addr = announce.local_addr().unwrap();
    let (ports, announced) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let resumed = Arc::new(AtomicBool::new(false));
    let servers = [(web, false), (announce, true)].map(|(listener, is_tracker)| {
        let stop = stop.clone();
        let resumed = resumed.clone();
        let ports = ports.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                stream.set_read_timeout(Some(TIMEOUT)).unwrap();
                stream.set_write_timeout(Some(TIMEOUT)).unwrap();
                if is_tracker {
                    let _ = tracker(stream, &ports);
                } else {
                    let _ = serve(stream, resumed.clone());
                }
            }
        })
    });

    let expected = data(0, SIZE);
    let torrent = if partial {
        partial_torrent(name, &expected, &format!("http://{addr}/"))
    } else {
        let mut raw = metainfo(name, &expected, &format!("http://{addr}/{name}"));
        if public {
            let flag = b"7:privatei1e";
            let pos = raw.windows(flag.len()).rposition(|w| w == flag).unwrap();
            raw.drain(pos..pos + flag.len());
        }
        Torrent::parse(raw).unwrap()
    };
    let mut input = batch(dir.path(), "");
    input.torrent = Some(torrent.into());
    let (store, mut lib) = Store::open(dir.path()).unwrap();
    lib.settings.parallel = 1;
    lib.settings.connections = 1;
    lib.settings.seeding = limits;
    lib.settings.trackers = vec![format!("http://{tracker_addr}/announce")];
    let (tx, rx, handle) = Worker::spawn(store, lib);
    tx.send(Command::Add(input)).unwrap();
    let mut progress = None;
    if partial && limits.minutes > 0. {
        let active = wait_for(&rx, |l| {
            l.tasks.first().is_some_and(|t| t.done >= PIECE as u64)
        });
        let task = &active.tasks[0];
        assert_eq!(task.status, Status::Active);
        progress = Some((task.done, task.total));
        assert!(task.done < task.total);
        tx.send(Command::Pause(Some(task.id))).unwrap();
        let paused = wait_for(&rx, |l| {
            l.tasks.first().is_some_and(|t| t.status == Status::Paused)
        });
        assert!(!paused.tasks[0].path().exists());
        assert!(paused.tasks[0].part().exists());
        resumed.store(false, Ordering::SeqCst);
        tx.send(Command::Resume(Some(task.id))).unwrap();
    }
    let published = wait_for(&rx, |l| l.tasks.iter().any(Download::seeding));
    let started = Instant::now();
    let task = published.tasks.iter().find(|t| t.seeding()).unwrap();
    let id = task.id;
    let stage = task.part();
    let member = if partial {
        let peer = task.peer.as_ref().unwrap();
        assert_eq!(peer.selected, [1]);
        assert_eq!(peer.bitfield.to_lowercase(), "c0");
        assert_eq!((task.done, task.total), (SIZE as u64, SIZE as u64));
        assert!(!task.path().join("skip").exists());
        Path::new(name).join("keep")
    } else {
        Path::new(name).to_owned()
    };
    let file = dir.path().join(&member);
    assert!(stage.join("payload").join(&member).is_file());
    assert_eq!(fs::read(&file).unwrap(), expected);
    assert_eq!(published.daily.values().map(|d| d.count).sum::<u64>(), 1);

    let mut downloads = 1;
    let mut uploaded = 0;
    let mut isolated = true;
    if public {
        let port = announced
            .recv_timeout(TIMEOUT)
            .expect("missing tracker announce");
        if limits.minutes == 0. {
            // 1% of 6 MiB takes four blocks; 1% of 8 MiB takes six.
            let (index, blocks) = if partial { (1, 6) } else { (0, 4) };
            let start = index as usize * PIECE;
            fetch_piece(
                port,
                &task.peer.as_ref().unwrap().hash,
                index,
                &expected[start..start + blocks * BLOCK],
            );
            uploaded = (blocks * BLOCK) as u64;
        }
    } else if matches!(end, SeedEnd::Disable) {
        let mut settings = published.settings.clone();
        settings.directory = dir.path().into();
        settings.seeding = SeedLimits::default();
        tx.send(Command::Configure(settings)).unwrap();
    } else {
        let mut output = fs::OpenOptions::new().write(true).open(&file).unwrap();
        output.write_all(b"edit").unwrap();
        isolated = fs::read(stage.join("payload").join(name)).unwrap() == expected;
        output.rewind().unwrap();
        output.write_all(&expected[..4]).unwrap();
        drop(output);
        // No peers: the first job must still be seeding after an entire
        // second transfer, even with just one download slot.
        tx.send(Command::Add(batch(
            dir.path(),
            &format!("http://{addr}/next.zip"),
        )))
        .unwrap();
        let next = wait_for(&rx, |l| {
            l.tasks
                .iter()
                .any(|t| t.name == "next.zip" && t.status == Status::Complete)
        });
        let seed = next.tasks.iter().find(|t| t.id == id).unwrap();
        assert!(seed.seeding());
        assert_eq!(seed.peer.as_ref().unwrap().uploaded, 0);
        tx.send(Command::ClearCompleted(
            next.tasks.iter().map(|t| t.id).collect(),
        ))
        .unwrap();
        let cleared = wait_for(&rx, |l| l.tasks.len() == 1);
        assert_eq!(cleared.tasks[0].id, id);
        assert!(cleared.tasks[0].seeding());
        assert!(stage.join("payload").join(name).is_file());
        tx.send(Command::StopSeeding(id)).unwrap();
        downloads += 1;
    }
    let ended = wait_for(&rx, |l| {
        l.tasks
            .iter()
            .any(|t| t.id == id && t.status == Status::Complete && !t.seeding())
    });
    let elapsed = started.elapsed();
    // Cleanup may follow the snapshot. Quit must not be what removes staging.
    let start = Instant::now();
    while stage.exists() && start.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(25));
    }
    let cleaned = !stage.try_exists().unwrap();
    tx.send(Command::Quit).unwrap();
    handle.join().unwrap();
    stop.store(true, Ordering::Relaxed);
    for address in [addr, tracker_addr] {
        let _ = TcpStream::connect(address);
    }
    for server in servers {
        server.join().unwrap();
    }
    if !public {
        assert!(announced.try_recv().is_err(), "private torrent announced");
    }
    let finished = ended.tasks.iter().find(|t| t.id == id).unwrap();
    if matches!(end, SeedEnd::Disable) {
        assert!(!ended.settings.seeding.enabled());
    }
    assert_eq!(finished.peer.as_ref().unwrap().seed_started, None);
    assert_eq!(finished.peer.as_ref().unwrap().uploaded, uploaded);
    if partial {
        assert!(!finished.path().join("skip").exists());
        assert_eq!(
            finished.peer.as_ref().unwrap().share_ratio(finished.done),
            Some(uploaded as f64 / (2 * PIECE) as f64)
        );
        if limits.minutes > 0. {
            assert!(
                elapsed >= Duration::from_secs(1),
                "seed stopped early: {elapsed:?}"
            );
        }
    }
    assert!(cleaned, "staging still present before shutdown: {stage:?}");
    assert_eq!(fs::read(file).unwrap(), expected);
    assert_eq!(
        ended.daily.values().map(|d| d.count).sum::<u64>(),
        downloads
    );
    assert_eq!(
        ended.daily.values().map(Daily::total).sum::<u64>(),
        downloads * SIZE as u64
    );
    assert!(isolated, "editing the published file changed the seed");
    if let Some((done, total)) = progress {
        assert!(
            resumed.load(Ordering::SeqCst),
            "no Range request after resume"
        );
        assert_eq!(total, SIZE as u64, "active progress: {done}/{total}");
    }
}
