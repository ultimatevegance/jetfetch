use super::*;
use crate::model::{Batch, Library};
use std::io::{BufRead, BufReader, Read};

#[test]
#[ignore = "requires aria2c; loopback tracker only"]
fn stalled_metadata_is_stopped_before_retry() -> Result<()> {
    let tracker = TcpListener::bind("127.0.0.1:0")?;
    tracker.set_nonblocking(true)?;
    let dir = tempfile::tempdir()?;
    let hash = "ab".repeat(20);
    let mut lib = Library::default();
    lib.settings.trackers = vec!["http://127.0.0.1:1/extra".into()];
    let mut task = lib
        .prepare(Batch {
            links: format!(
                "magnet:?xt=urn:btih:{hash}&tr=http://{}/announce",
                tracker.local_addr()?
            ),
            directory: dir.path().into(),
            paused: false,
            scheduled_at: None,
            mirrors: false,
            torrent: None,
            video: None,
            clips: vec![],
            captions: None,
            name: String::new(),
            checksum: String::new(),
        })?
        .remove(0);
    let meta = task.part().join("meta");
    fs::create_dir_all(&meta)?;
    let stale = meta.join(format!("{}.torrent", hash.to_uppercase()));
    let other = meta.join("other.torrent");
    fs::write(&other, "keep")?;
    let engine = Engine::launch(&lib.settings)?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&other, &stale)?;
        let err = engine.start(&mut task, &lib.settings).unwrap_err();
        assert_eq!(err.to_string(), t("unsafe_path"));
        assert!(stale.is_symlink());
        fs::remove_file(&stale)?;
    }
    for contents in [
        "truncated",
        "d4:infod6:lengthi1e4:name1:x12:piece lengthi1e6:pieces20:aaaaaaaaaaaaaaaaaaaaee",
    ] {
        fs::write(&stale, contents)?;
        let gid = engine.start(&mut task, &lib.settings)?;
        assert!(!stale.try_exists()?);
        assert_eq!(fs::read_to_string(&other)?, "keep");
        let opts = engine.call("getOption", vec![json!(gid)])?;
        assert_eq!(opts["bt-metadata-only"], "true");
        assert!(!opts.to_string().contains("/extra"));
        let start = Instant::now();
        let mut socket = loop {
            match tracker.accept() {
                Ok((socket, _)) => break socket,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && start.elapsed() < Duration::from_secs(5) =>
                {
                    thread::sleep(Duration::from_millis(20))
                }
                Err(e) => return Err(e).context("waiting for the loopback tracker connection"),
            }
        };
        // On macOS the accepted stream inherits the listener's nonblocking
        // flag. Accept can win the race with aria2 writing its request.
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut lines = BufReader::new(&socket).lines();
        let request = lines.next().context("missing tracker request")??;
        assert!(request.starts_with("GET /announce?"));
        for line in lines {
            if line?.is_empty() {
                break;
            }
        }
        socket
            .write_all(b"HTTP/1.0 200 OK\r\nConnection: close\r\n\r\nd8:intervali60e5:peers0:e")?;
        drop(socket);
        let ids = std::slice::from_ref(&gid);
        assert_eq!(engine.poll(ids)?[0].status, "active");
        *engine
            .metadata_deadlines
            .borrow_mut()
            .get_mut(&gid)
            .unwrap() = Instant::now();
        let p = engine.poll(ids)?.remove(0);
        assert!(p.retryable());
        assert_eq!(p.error_code.as_deref(), Some("2"));
        assert!(engine.metadata_deadlines.borrow().is_empty());
        assert_eq!(
            engine.call("tellStatus", vec![json!(gid)])?["status"],
            "removed"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires aria2c; loopback RPC only"]
fn rejected_add_keeps_engine_but_lost_success_stops_it() -> Result<()> {
    let mut engine = Engine::launch(&Library::default().settings)?;
    let err = engine
        .add("aria2.addUri", vec![json!([])], json!({}))
        .unwrap_err();
    assert!(!err.is::<AmbiguousAdd>());
    assert_eq!(err.to_string(), t("rejected"));
    assert!(!engine.stopped());

    // Forward a real request but drop the reply after aria2 accepts the job.
    let proxy = TcpListener::bind("127.0.0.1:0")?;
    let url = std::mem::replace(
        &mut engine.url,
        format!("http://{}/jsonrpc", proxy.local_addr()?),
    );
    let agent = engine.agent.clone();
    let forward = thread::spawn(move || -> Result<()> {
        let mut reader = BufReader::new(proxy.accept()?.0);
        reader
            .get_ref()
            .set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut length = None;
        loop {
            let mut line = String::new();
            ensure!(reader.read_line(&mut line)? > 0);
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = Some(value.trim().parse::<usize>()?);
            }
        }
        let mut bytes = vec![0; length.context("missing content length")?];
        reader.read_exact(&mut bytes)?;
        let request: Value = serde_json::from_slice(&bytes)?;
        let reply = agent
            .post(url)
            .send_json(&request)?
            .body_mut()
            .read_json::<Value>()?;
        assert!(reply["result"].is_string());
        assert_eq!(reply["result"], request["params"][2]["gid"]);
        Ok(())
    });
    let err = engine
        .add(
            "aria2.addUri",
            vec![json!(["http://127.0.0.1:1/test"])],
            json!({"pause":"true"}),
        )
        .unwrap_err();
    forward.join().unwrap()?;
    assert!(err.is::<AmbiguousAdd>());
    assert!(engine.stopped());
    Ok(())
}
