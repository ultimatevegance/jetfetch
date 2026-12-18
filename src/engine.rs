//! One isolated aria2 process per library. Only the worker thread calls this module.
use crate::i18n::t;
use crate::model::{Download, Settings};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    io::Write,
    net::TcpListener,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

#[cfg(test)]
mod tests;

const METADATA_TIMEOUT: Duration = Duration::from_secs(180);

/// The child may have accepted an add. Disconnect all its jobs before scheduling more.
#[derive(Debug)]
pub struct AmbiguousAdd;

impl std::fmt::Display for AmbiguousAdd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t("offline"))
    }
}

impl std::error::Error for AmbiguousAdd {}

pub struct Engine {
    child: RefCell<Child>,
    metadata_deadlines: RefCell<HashMap<String, Instant>>,
    agent: ureq::Agent,
    url: String,
    token: String,
    _session: tempfile::TempDir,
}

#[derive(PartialEq, Eq)]
pub enum Stopped {
    Interrupted,
    Complete,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub status: String,
    pub total_length: String,
    pub completed_length: String,
    pub download_speed: String,
    pub error_code: Option<String>,
    // Used only for classification. Never display, log or persist this field:
    // it can contain signed source URLs.
    error_message: Option<String>,
    seeder: Option<String>,
    verified_length: Option<String>,
    verify_integrity_pending: Option<String>,
    pub upload_speed: Option<String>,
    pub upload_length: Option<String>,
    pub bitfield: Option<String>,
    pub connections: Option<String>,
}

impl Progress {
    pub fn is_seed(&self) -> bool {
        self.status == "active"
            && self.seeder.as_deref() == Some("true")
            && self.verified_length.is_none()
            && self.verify_integrity_pending.as_deref() != Some("true")
    }

    pub fn retryable(&self) -> bool {
        if self.status != "error" {
            return false;
        }
        let message = self.error_message.as_deref().unwrap_or_default();
        match self.error_code.as_deref() {
            Some("2" | "5" | "6" | "19" | "29") => true,
            // aria2 uses its catch-all code for connection refusal, and 22
            // for both permanent and transient HTTP responses.
            Some("1") => {
                message.starts_with("Failed to establish connection")
                    || message.starts_with("Connection reset by peer")
            }
            Some("22") => matches!(
                message.split_whitespace().next_back(),
                Some(
                    "status=408"
                        | "status=429"
                        | "status=500"
                        | "status=502"
                        | "status=503"
                        | "status=504"
                )
            ),
            _ => false,
        }
    }

    pub fn reason(&self) -> String {
        // aria2's full errorMessage may contain credentials from signed URLs.
        let code = self.error_code.as_deref().unwrap_or("?");
        let hint = match code {
            "2" | "5" => t("timeout"),
            "3" | "4" => t("missing"),
            "6" | "19" => t("network"),
            "8" => t("no_resume"),
            "9" => t("disk_full"),
            "13" | "14" | "15" | "16" | "17" | "18" => t("write_failed"),
            "24" => t("auth"),
            "1" | "22" if self.retryable() => t("unavailable"),
            "22" => t("bad_response"),
            "29" => t("unavailable"),
            "32" => t("mismatch"),
            _ => t("failure"),
        };
        format!("{hint} · aria2 {code}")
    }
}

impl Engine {
    pub fn launch(settings: &Settings) -> Result<Self> {
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let peer_port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let secret = Uuid::new_v4().simple().to_string();
        let session = tempfile::tempdir()?;
        let mut config = NamedTempFile::new_in(&session)?;
        writeln!(config, "rpc-secret={secret}")?;
        config.flush()?;
        let mut command = Command::new(crate::runtime::aria2());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW keeps the aria2 child from opening a console.
            command.creation_flags(0x08000000);
        }
        let child = command
            .arg(format!("--conf-path={}", config.path().display()))
            .arg(format!("--rpc-listen-port={port}"))
            .arg(format!("--stop-with-process={}", std::process::id()))
            .arg(format!("--listen-port={peer_port}"))
            .arg(format!("--dht-listen-port={peer_port}"))
            .arg(format!(
                "--dht-file-path={}",
                session.path().join("dht.dat").display()
            ))
            .args([
                "--enable-rpc=true",
                "--rpc-listen-all=false",
                "--rpc-allow-origin-all=false",
                "--no-netrc=true",
                "--follow-metalink=false",
                "--follow-torrent=false",
                if cfg!(test) {
                    "--enable-dht=false"
                } else {
                    "--enable-dht=true"
                },
                "--bt-detach-seed-only=true",
                "--bt-enable-lpd=false",
                "--enable-peer-exchange=true",
                "--rpc-max-request-size=12M",
                "--rpc-save-upload-metadata=false",
                "--enable-dht6=false",
                "--file-allocation=none",
                "--auto-file-renaming=false",
                "--allow-overwrite=false",
                "--auto-save-interval=1",
                // JetFetch persists the backoff across restarts. A nonzero
                // retry-wait lets aria2 classify 503 as temporary overload.
                "--max-tries=1",
                "--retry-wait=1",
                "--connect-timeout=15",
                "--timeout=30",
                "--summary-interval=0",
                "--console-log-level=error",
                "--min-split-size=2M",
                "--check-certificate=true",
                "--max-download-result=1000",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context(t("install"))?;
        let mut engine = Self {
            child: RefCell::new(child),
            metadata_deadlines: RefCell::default(),
            _session: session,
            agent: ureq::Agent::config_builder()
                .proxy(None)
                // aria2 sends JSON-RPC rejections with HTTP 400.
                .http_status_as_error(false)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(3)))
                .build()
                .into(),
            url: format!("http://127.0.0.1:{port}/jsonrpc"),
            token: format!("token:{secret}"),
        };
        for _ in 0..80 {
            if let Some(code) = engine.child.get_mut().try_wait()? {
                bail!("{} ({code})", t("launch"));
            }
            if engine.call("getVersion", vec![]).is_ok() {
                engine.configure(settings)?;
                return Ok(engine);
            }
            thread::sleep(Duration::from_millis(50));
        }
        bail!(t("start_timeout"))
    }

    fn envelope(&self, method: &str, params: Value) -> Result<Value> {
        let mut response = self
            .agent
            .post(&self.url)
            .send_json(
                json!({"jsonrpc":"2.0", "id":"downloader", "method":method, "params":params}),
            )
            .context(t("offline"))?;
        let body = response.body_mut().read_json::<Value>()?;
        ensure!(
            body["id"] == "downloader" && body["jsonrpc"] == "2.0",
            t("invalid_status")
        );
        Ok(body)
    }

    fn request(&self, method: &str, params: Value) -> Result<Value> {
        let mut body = self.envelope(method, params)?;
        ensure!(body.get("result").is_some(), t("rejected"));
        Ok(body["result"].take())
    }

    fn add(&self, method: &str, mut params: Vec<Value>, mut options: Value) -> Result<String> {
        let gid = Uuid::new_v4().simple().to_string()[..16].to_owned();
        options["gid"] = json!(gid);
        params.insert(0, json!(self.token));
        params.push(options);
        if let Ok(body) = self.envelope(method, Value::Array(params)) {
            if body.get("error").is_none() && body["result"] == gid {
                return Ok(gid);
            }
            if body.get("result").is_none()
                && body["error"]["code"].is_i64()
                && body["error"]["message"].is_string()
            {
                bail!(t("rejected"));
            }
        }
        // Even a missing GID cannot rule out a delayed add. Stop the producer
        // before the worker releases any of its staging paths.
        let mut child = self.child.borrow_mut();
        child.kill().context(AmbiguousAdd)?;
        child.wait().context(AmbiguousAdd)?;
        Err(AmbiguousAdd.into())
    }

    fn call(&self, method: &str, mut params: Vec<Value>) -> Result<Value> {
        params.insert(0, json!(self.token));
        self.request(&format!("aria2.{method}"), Value::Array(params))
    }

    pub fn configure(&self, settings: &Settings) -> Result<()> {
        self.call(
            "changeGlobalOption",
            vec![json!({
                "max-overall-download-limit": format!("{}K", settings.limit_kib),
                "max-concurrent-downloads": settings.parallel.to_string(),
            })],
        )?;
        Ok(())
    }

    fn proxy(options: &mut Value, settings: &Settings) {
        if !settings.proxy.is_empty() {
            // Per-protocol environment options take precedence over all-proxy.
            for key in ["http-proxy", "https-proxy", "ftp-proxy"] {
                options[key] = json!(settings.proxy);
            }
            options["no-proxy"] = json!("");
        }
    }

    pub fn start(&self, task: &mut Download, settings: &Settings) -> Result<String> {
        debug_assert!(task.gid.is_none());
        ensure!(task.directory.is_dir(), t("directory_lost"));
        if task.peer.is_none() {
            for path in [task.part(), task.control()] {
                ensure!(
                    !path.is_symlink() && (!path.try_exists()? || path.is_file()),
                    t("unsafe_path")
                );
            }
        }
        if let Some(peer) = &task.peer {
            let stage = task.part();
            if !stage.exists() {
                fs::create_dir(&stage)?;
            }
            ensure!(stage.is_dir() && !stage.is_symlink(), t("unsafe_path"));
            let dir = stage.join(if peer.ready { "payload" } else { "meta" });
            ensure!(!dir.is_symlink(), t("unsafe_path"));
            fs::create_dir_all(&dir)?;
            let mut opts = json!({"dir":dir,"check-integrity":"true","continue":"true"});
            Self::proxy(&mut opts, settings);
            return if peer.ready {
                let meta = crate::torrent::Torrent::checked(task)?;
                let peer = task.peer.as_mut().expect("verified torrent");
                // Recheck the original metadata, including older profiles that
                // never recorded the private flag. Don't trust a cached label.
                peer.manifest = meta.manifest().into();
                if let Some(extra) = meta.additional_trackers(&settings.trackers, peer) {
                    opts["bt-tracker"] = json!(extra);
                }
                // An interrupted publication can require another integrity
                // check, but it has already used its permission to seed.
                peer.limits = if peer.seed_started.is_some() {
                    Default::default()
                } else {
                    settings.seeding
                };
                peer.limits.options(&mut opts);
                if !peer.selected.is_empty() {
                    opts["select-file"] = json!(
                        peer.selected
                            .iter()
                            .map(usize::to_string)
                            .collect::<Vec<_>>()
                            .join(",")
                    );
                }
                self.add(
                    "aria2.addTorrent",
                    vec![json!(meta.encoded()), json!([])],
                    opts,
                )
            } else {
                // bt-save-metadata won't replace a stale file. Only discard
                // this magnet's scratch output, including mixed-case variants.
                let expected = format!("{}.torrent", peer.hash);
                for entry in fs::read_dir(dir)? {
                    let entry = entry?;
                    if entry.file_name().eq_ignore_ascii_case(&expected) {
                        ensure!(entry.file_type()?.is_file(), t("unsafe_path"));
                        fs::remove_file(entry.path())?;
                    }
                }
                crate::torrent::SeedLimits::default().options(&mut opts);
                opts["bt-metadata-only"] = json!("true");
                opts["bt-save-metadata"] = json!("true");
                let gid = self.add("aria2.addUri", vec![json!([task.url])], opts)?;
                self.metadata_deadlines
                    .borrow_mut()
                    .insert(gid.clone(), Instant::now() + METADATA_TIMEOUT);
                Ok(gid)
            };
        }
        // Without a control file, sparse segments must not be mistaken for a
        // contiguous prefix. Start over with this job's private staging file.
        if task.part().is_file() && !task.control().exists() {
            fs::remove_file(task.part())?;
        }
        let connections = settings.connections;
        let mut options = json!({
            "dir": task.directory.to_str().context(t("encoding"))?,
            "out": task.part_name(),
            "split": connections.to_string(),
            "max-connection-per-server": connections.to_string(),
            "continue": "true",
            "always-resume": "false",
        });
        Self::proxy(&mut options, settings);
        if let Some(checksum) = &task.sha256 {
            options["checksum"] = json!(format!("sha-256={checksum}"));
        }
        let sources = std::iter::once(&task.url)
            .chain(&task.mirrors)
            .collect::<Vec<_>>();
        self.add("aria2.addUri", vec![json!(sources)], options)
    }

    /// Detach a job without deleting its control file. forceRemove is only
    /// an acknowledgement: wait for writers to close before reuse or cleanup.
    pub fn remove(&self, gid: &str) -> Result<Stopped> {
        let stopped = self.stop(gid)?;
        self.metadata_deadlines.borrow_mut().remove(gid);
        Ok(stopped)
    }

    fn stop(&self, gid: &str) -> Result<Stopped> {
        let accepted = self.call("forceRemove", vec![json!(gid)]);
        let start = Instant::now();
        loop {
            // Unlike a direct call, multicall preserves a per-job error as
            // JSON so a missing GID is distinguishable from a transport error.
            let result = self.request(
                "system.multicall",
                json!([[{"methodName":"aria2.tellStatus", "params":[self.token,gid,["status"]]}]]),
            )?;
            match result[0][0]["status"].as_str() {
                // A short transfer or the native seed limit may win the race.
                Some("complete") => return Ok(Stopped::Complete),
                Some("removed" | "error") => return Ok(Stopped::Interrupted),
                // aria2 forgets a removed waiting/paused GID immediately.
                None if accepted.is_ok()
                    && result[0]["code"] == 1
                    && result[0]["message"]
                        .as_str()
                        .is_some_and(|s| s.contains(gid)) =>
                {
                    return Ok(Stopped::Interrupted);
                }
                Some("active" | "waiting" | "paused") if accepted.is_ok() => {
                    ensure!(start.elapsed() < Duration::from_secs(3), t("stop_timeout"));
                    thread::sleep(Duration::from_millis(25));
                }
                _ => {
                    accepted?;
                    bail!(t("invalid_status"));
                }
            }
        }
    }

    pub fn poll(&self, ids: &[String]) -> Result<Vec<Progress>> {
        let calls: Vec<_> = ids.iter().map(|id| json!({
            "methodName":"aria2.tellStatus",
            "params":[self.token, id, ["status","totalLength","completedLength","downloadSpeed",
                "errorCode","errorMessage","connections","uploadSpeed","uploadLength","bitfield",
                "seeder","verifiedLength","verifyIntegrityPending"]]
        })).collect();
        let data = self.request("system.multicall", json!([calls]))?;
        let entries = data.as_array().context(t("invalid_status"))?;
        ensure!(entries.len() == ids.len(), t("no_status"));
        let mut progress = entries
            .iter()
            .map(|entry| serde_json::from_value(entry[0].clone()))
            .collect::<Result<Vec<Progress>, _>>()?;
        let mut deadlines = self.metadata_deadlines.borrow_mut();
        for (gid, p) in ids.iter().zip(&mut progress) {
            let Some(&deadline) = deadlines.get(gid) else {
                continue;
            };
            if !matches!(p.status.as_str(), "complete" | "error" | "removed") {
                if Instant::now() < deadline {
                    continue;
                }
                match self.stop(gid)? {
                    Stopped::Complete => p.status = "complete".into(),
                    Stopped::Interrupted => {
                        p.status = "error".into();
                        p.error_code = Some("2".into()); // retryable timeout
                    }
                }
            }
            deadlines.remove(gid);
        }
        Ok(progress)
    }

    pub fn inspect(&self, gid: &str, count: usize) -> Result<crate::torrent::LivePeers> {
        let data = self.request(
            "system.multicall",
            json!([[
                {"methodName":"aria2.getPeers","params":[self.token,gid]},
                {"methodName":"aria2.getFiles","params":[self.token,gid]}
            ]]),
        )?;
        Ok(crate::torrent::LivePeers::from_rpc(
            count,
            &data[0][0],
            &data[1][0],
        ))
    }

    pub fn stopped(&mut self) -> bool {
        self.child.get_mut().try_wait().ok().flatten().is_some()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if self.stopped() {
            return;
        }
        let _ = self.call("forceShutdown", vec![]);
        for _ in 0..50 {
            if self.stopped() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.get_mut().kill();
        let _ = self.child.get_mut().wait();
    }
}
