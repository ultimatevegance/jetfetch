//! One isolated aria2 process per library. Only the worker thread calls this module.
use crate::i18n::t;
use crate::model::{Download, Settings};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Write,
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use tempfile::NamedTempFile;
use uuid::Uuid;

pub struct Engine {
    child: Child,
    agent: ureq::Agent,
    url: String,
    token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub status: String,
    pub total_length: String,
    pub completed_length: String,
    pub download_speed: String,
    pub error_code: Option<String>,
    pub upload_speed: Option<String>,
    pub upload_length: Option<String>,
    pub bitfield: Option<String>,
    pub connections: Option<String>,
}

impl Progress {
    pub fn reason(&self) -> String {
        // aria2's full errorMessage may contain credentials from signed URLs.
        let code = self.error_code.as_deref().unwrap_or("?");
        let hint = match code {
            "2" | "5" => t("timeout"),
            "3" | "4" => t("missing"),
            "6" => t("network"),
            "8" => t("no_resume"),
            "9" => t("disk_full"),
            "13" | "14" | "15" | "16" | "17" | "18" => t("write_failed"),
            "19" => t("auth"),
            "22" | "24" => t("bad_response"),
            "29" => t("unavailable"),
            "32" => t("mismatch"),
            _ => t("failure"),
        };
        format!("{hint} · aria2 {code}")
    }
}

fn binary() -> PathBuf {
    if let Some(path) = env::var_os("ARIA2C") {
        return path.into();
    }
    [
        "/opt/homebrew/bin/aria2c",
        "/usr/local/bin/aria2c",
        "/usr/bin/aria2c",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
    .unwrap_or_else(|| "aria2c".into())
}

impl Engine {
    pub fn launch(settings: &Settings) -> Result<Self> {
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let peer_port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let secret = Uuid::new_v4().simple().to_string();
        let mut config = NamedTempFile::new()?;
        writeln!(config, "rpc-secret={secret}")?;
        config.flush()?;
        let mut command = Command::new(binary());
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
                config.path().with_extension("dht").display()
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
                "--seed-time=0",
                "--bt-enable-lpd=false",
                "--enable-peer-exchange=true",
                "--rpc-max-request-size=12M",
                "--rpc-save-upload-metadata=false",
                "--enable-dht6=false",
                "--file-allocation=none",
                "--auto-file-renaming=false",
                "--allow-overwrite=false",
                "--auto-save-interval=1",
                "--max-tries=4",
                "--retry-wait=3",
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
            child,
            agent: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(3)))
                .build()
                .into(),
            url: format!("http://127.0.0.1:{port}/jsonrpc"),
            token: format!("token:{secret}"),
        };
        for _ in 0..80 {
            if let Some(code) = engine.child.try_wait()? {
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

    fn request(&self, method: &str, params: Value) -> Result<Value> {
        let mut response = self
            .agent
            .post(&self.url)
            .send_json(
                json!({"jsonrpc":"2.0", "id":"downloader", "method":method, "params":params}),
            )
            .context(t("offline"))?;
        let mut body = response.body_mut().read_json::<Value>()?;
        ensure!(body.get("result").is_some(), t("rejected"));
        Ok(body["result"].take())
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

    pub fn start(&self, task: &Download, connections: u8) -> Result<String> {
        if let Some(gid) = &task.gid {
            self.call("unpause", vec![json!(gid)])?;
            return Ok(gid.clone());
        }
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
            let mut opts =
                json!({"dir":dir,"seed-time":"0","check-integrity":"true","continue":"true"});
            let response = if peer.ready {
                let meta = crate::torrent::Torrent::checked(task)?;
                if !peer.selected.is_empty() {
                    opts["select-file"] = json!(
                        peer.selected
                            .iter()
                            .map(usize::to_string)
                            .collect::<Vec<_>>()
                            .join(",")
                    );
                }
                self.call("addTorrent", vec![json!(meta.encoded()), json!([]), opts])?
            } else {
                opts["bt-metadata-only"] = json!("true");
                opts["bt-save-metadata"] = json!("true");
                self.call("addUri", vec![json!([task.url]), opts])?
            };
            return response.as_str().map(str::to_owned).context(t("no_id"));
        }
        // Without a control file, sparse segments must not be mistaken for a
        // contiguous prefix. Start over with this job's private staging file.
        if task.part().is_file() && !task.control().exists() {
            fs::remove_file(task.part())?;
        }
        let mut options = json!({
            "dir": task.directory.to_str().context(t("encoding"))?,
            "out": task.part_name(),
            "split": connections.to_string(),
            "max-connection-per-server": connections.to_string(),
            "continue": "true",
            "always-resume": "false",
        });
        if let Some(checksum) = &task.sha256 {
            options["checksum"] = json!(format!("sha-256={checksum}"));
        }
        let sources = std::iter::once(&task.url)
            .chain(&task.mirrors)
            .collect::<Vec<_>>();
        self.call("addUri", vec![json!(sources), options])?
            .as_str()
            .map(str::to_owned)
            .context(t("no_id"))
    }

    pub fn pause(&self, gid: &str) -> Result<()> {
        self.call("forcePause", vec![json!(gid)])?;
        Ok(())
    }

    pub fn remove(&self, gid: &str) -> Result<()> {
        self.call("forceRemove", vec![json!(gid)])?;
        Ok(())
    }

    pub fn poll(&self, ids: &[String]) -> Result<Vec<Progress>> {
        let calls: Vec<_> = ids.iter().map(|id| json!({
            "methodName":"aria2.tellStatus",
            "params":[self.token, id, ["status","totalLength","completedLength","downloadSpeed","errorCode","connections","uploadSpeed","uploadLength","bitfield"]]
        })).collect();
        let data = self.request("system.multicall", json!([calls]))?;
        let entries = data.as_array().context(t("invalid_status"))?;
        ensure!(entries.len() == ids.len(), t("no_status"));
        entries
            .iter()
            .map(|entry| Ok(serde_json::from_value(entry[0].clone())?))
            .collect()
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
        self.child.try_wait().ok().flatten().is_some()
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
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
