//! Serialized queue ownership. The GPUI event loop never waits for downloads or disk I/O.
use crate::i18n::t;
use crate::{
    engine::Engine,
    model::{Batch, Library, Settings, Status, Store},
};
use anyhow::{Context, Result, bail};
use async_channel::{Receiver, Sender};
use std::{
    collections::HashMap,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub enum Command {
    Add(Batch),
    Pause(Option<Uuid>),
    Resume(Option<Uuid>),
    Remove(Uuid),
    ClearCompleted(std::collections::HashSet<Uuid>),
    Export(Vec<Uuid>, std::path::PathBuf),
    Prioritize(Uuid),
    Inspect(Option<Uuid>),
    Configure(Settings),
    Reconnect,
    Quit,
}

pub enum Event {
    Snapshot(Library),
    Progress(Vec<(usize, crate::model::Download)>),
    Engine(Option<String>),
    Added(usize),
    Cleared(usize),
    Exported,
    Saved,
    Error(String),
}

pub type Client = mpsc::Sender<Command>;

pub struct Worker {
    store: Store,
    library: Library,
    engine: Option<Engine>,
    events: Sender<Event>,
    last_save: Instant,
    needs_flush: bool,
    pending_cleanup: Vec<crate::model::Download>,
    inspect: Option<Uuid>,
    videos: HashMap<Uuid, crate::video::Job>,
}

impl Worker {
    pub fn spawn(
        store: Store,
        library: Library,
    ) -> (Client, Receiver<Event>, thread::JoinHandle<()>) {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = async_channel::unbounded();
        let handle = thread::spawn(move || {
            let mut worker = Self {
                store,
                library,
                engine: None,
                events,
                last_save: Instant::now(),
                needs_flush: false,
                pending_cleanup: Vec::new(),
                inspect: None,
                videos: HashMap::new(),
            };
            worker.connect();
            if worker.library.tasks.iter().any(|t| t.status.pending()) {
                worker.refresh(true);
            }
            loop {
                let busy = worker.library.tasks.iter().any(|t| t.status.pending());
                let period = if busy {
                    Duration::from_millis(500)
                } else {
                    Duration::from_secs(5)
                };
                match commands.recv_timeout(period) {
                    Ok(Command::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Ok(Command::Inspect(id)) => worker.inspect = id,
                    Ok(Command::Export(ids, path)) => {
                        let result = crate::history::export(&worker.library.tasks, &ids, &path);
                        worker.emit(match result {
                            Ok(()) => Event::Exported,
                            Err(_) => Event::Error(t("history_export_error").into()),
                        })
                    }
                    Ok(command) => {
                        let response = worker.apply(command);
                        worker.refresh(true);
                        match response {
                            Ok(Some(event)) => worker.emit(event),
                            Ok(None) => (),
                            Err(e) => worker.emit(Event::Error(format!("{e:#}"))),
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if worker.engine.as_mut().is_some_and(Engine::stopped) {
                            worker.disconnect(t("engine_exit").into());
                        } else if busy && (worker.engine.is_some() || !worker.videos.is_empty()) {
                            worker.refresh(false);
                        } else if worker.needs_flush
                            && worker.last_save.elapsed() >= Duration::from_secs(5)
                        {
                            // Retry transient disk errors even after the last job finishes.
                            let _ = worker.save();
                        }
                    }
                }
            }
            let _ = worker.save();
            drop(worker.engine.take());
        });
        (tx, rx, handle)
    }

    fn emit(&self, event: Event) {
        let _ = self.events.try_send(event);
    }

    fn connect(&mut self) {
        if self.engine.is_some() {
            return;
        }
        match Engine::launch(&self.library.settings) {
            Ok(engine) => {
                self.engine = Some(engine);
                self.emit(Event::Engine(None));
            }
            Err(e) => self.emit(Event::Engine(Some(format!("{e:#}")))),
        }
    }

    fn disconnect(&mut self, message: String) {
        self.emit(Event::Engine(Some(message)));
        for task in &mut self.library.tasks {
            if task.video.is_some() {
                continue;
            }
            task.gid = None;
            task.speed = 0;
            if task.status == Status::Active {
                task.status = Status::Queued;
            }
        }
        self.emit(Event::Snapshot(self.library.clone()));
        drop(self.engine.take());
    }

    fn apply(&mut self, cmd: Command) -> Result<Option<Event>> {
        match cmd {
            Command::Add(batch) => {
                let tasks = self.library.prepare(batch)?;
                let n = tasks.len();
                self.library.tasks.extend(tasks);
                if let Err(err) = self.save() {
                    for task in self.library.tasks.drain(self.library.tasks.len() - n..) {
                        if task.peer.is_some() {
                            let _ = task.clean_partial();
                        }
                    }
                    return Err(err);
                }
                return Ok(Some(Event::Added(n)));
            }
            Command::Pause(id) => {
                for task in &mut self.library.tasks {
                    if task.status.pending() && id.is_none_or(|id| id == task.id) {
                        if task.status == Status::Active
                            && let Some(gid) = &task.gid
                        {
                            self.engine
                                .as_ref()
                                .context(t("disconnected"))?
                                .pause(gid)?;
                        }
                        self.videos.remove(&task.id);
                        task.status = Status::Paused;
                        task.speed = 0;
                    }
                }
            }
            Command::Resume(id) => {
                for task in &mut self.library.tasks {
                    if id.is_none_or(|id| id == task.id)
                        && (task.status == Status::Paused
                            || (id.is_some() && task.status == Status::Failed))
                    {
                        task.status = Status::Queued;
                        task.finished = None;
                        task.error = None;
                    }
                }
            }
            Command::ClearCompleted(ids) => {
                // The confirmation captured exact IDs. A download that finishes
                // while the dialog is open must still be visible afterwards.
                let mut next = self.library.clone();
                next.tasks
                    .retain(|d| d.status != Status::Complete || !ids.contains(&d.id));
                let count = self.library.tasks.len() - next.tasks.len();
                self.store.save(&next).context(t("save_error"))?;
                self.library = next;
                self.last_save = Instant::now();
                return Ok(Some(Event::Cleared(count)));
            }
            Command::Remove(id) => {
                let index = self
                    .library
                    .tasks
                    .iter()
                    .position(|t| t.id == id)
                    .context(t("not_found"))?;
                let task = &self.library.tasks[index];
                self.videos.remove(&id);
                if let Some(gid) = &task.gid {
                    self.engine
                        .as_ref()
                        .context(t("disconnected"))?
                        .remove(gid)?;
                }
                let mut removed = self.library.tasks.remove(index);
                if let Err(error) = self.save() {
                    // Preserve resumable data if the removal cannot be committed.
                    removed.gid = None;
                    if removed.status == Status::Active {
                        removed.status = Status::Paused;
                        removed.speed = 0;
                    }
                    self.library.tasks.insert(index, removed);
                    return Err(error);
                }
                if removed.status != Status::Complete
                    && let Err(e) = removed.clean_partial()
                {
                    self.emit(Event::Error(format!("{} · {e}", t("cleanup"))));
                }
            }
            Command::Prioritize(id) => {
                if let Some(pos) = self
                    .library
                    .tasks
                    .iter()
                    .position(|t| t.id == id && t.status == Status::Queued)
                {
                    let task = self.library.tasks.remove(pos);
                    self.library.tasks.insert(0, task);
                }
            }
            Command::Configure(settings) => {
                if !settings.directory.is_dir() {
                    bail!(t("invalid_directory"));
                }
                if let Some(engine) = &self.engine {
                    engine.configure(&settings)?;
                }
                let old = std::mem::replace(&mut self.library.settings, settings);
                if let Err(error) = self.save() {
                    self.library.settings = old;
                    if let Some(engine) = &self.engine {
                        let _ = engine.configure(&self.library.settings);
                    }
                    return Err(error);
                }
                return Ok(Some(Event::Saved));
            }
            Command::Reconnect => self.connect(),
            Command::Quit | Command::Inspect(_) | Command::Export(..) => unreachable!(),
        }
        Ok(None)
    }

    fn save(&mut self) -> Result<()> {
        self.last_save = Instant::now();
        self.needs_flush = true;
        self.store.save(&self.library).context(t("save_error"))?;
        self.needs_flush = false;
        for part in self.pending_cleanup.drain(..) {
            let _ = part.clean_partial();
        }
        Ok(())
    }

    fn refresh(&mut self, force: bool) {
        let mut dirty = force;
        let mut published = Vec::new();
        if let Some(engine) = &self.engine {
            let ids: Vec<_> = self
                .library
                .tasks
                .iter()
                .filter(|t| t.status == Status::Active)
                .filter_map(|t| t.gid.clone())
                .collect();
            if !ids.is_empty() {
                let progress = match engine.poll(&ids) {
                    Ok(values) => values,
                    Err(e) => {
                        self.disconnect(format!("{} · {e}", t("poll_error")));
                        return;
                    }
                };
                let mut reserved = if progress.iter().any(|p| p.status == "complete") {
                    self.library.reserved()
                } else {
                    Default::default()
                };
                let active = self
                    .library
                    .tasks
                    .iter_mut()
                    .filter(|t| t.status == Status::Active && t.gid.is_some());
                for (task, p) in active.zip(progress) {
                    task.total = p.total_length.parse().unwrap_or(0);
                    task.done = p.completed_length.parse().unwrap_or(0);
                    task.speed = p.download_speed.parse().unwrap_or(0);
                    task.upload = p
                        .upload_speed
                        .as_deref()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    task.connections = p
                        .connections
                        .as_deref()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    if let Some(peer) = &mut task.peer
                        && peer.ready
                    {
                        peer.bitfield = p.bitfield.clone().unwrap_or_default();
                        peer.uploaded = p
                            .upload_length
                            .as_deref()
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(0);
                        if self.inspect == Some(task.id)
                            && let Some(gid) = &task.gid
                            && let Ok(live) = engine.inspect(gid, peer.manifest.count)
                        {
                            peer.live = live.into();
                        }
                    }
                    match p.status.as_str() {
                        "complete" if task.peer.as_ref().is_some_and(|p| !p.ready) => {
                            if let Err(err) = crate::torrent::Torrent::resolve(task) {
                                task.fail(format!("{err:#}"));
                            }
                        }
                        "complete" => {
                            if let Err(e) = task.publish(&mut reserved) {
                                task.fail(format!("{e:#}"));
                            } else {
                                self.library
                                    .daily
                                    .entry(crate::model::today().to_string())
                                    .or_default()
                                    .record(task);
                                published.push(task.clone());
                            }
                        }
                        "error" | "removed" => task.fail(p.reason()),
                        "paused" => {
                            task.status = Status::Paused;
                            task.speed = 0;
                        }
                        _ => continue,
                    }
                    dirty = true;
                }
            }
        }
        if !self.videos.is_empty() {
            let mut reserved = None;
            for task in self
                .library
                .tasks
                .iter_mut()
                .filter(|t| t.status == Status::Active && t.video.is_some())
            {
                let Some(job) = self.videos.get_mut(&task.id) else {
                    continue;
                };
                match job.poll(task) {
                    Ok(false) => continue,
                    Ok(true) => {
                        reserved.get_or_insert_with(Vec::new).push(task.id);
                    }
                    Err(error) => task.fail(format!("{error:#}")),
                }
                self.videos.remove(&task.id);
                dirty = true;
            }
            if let Some(ids) = reserved {
                let mut names = self.library.reserved();
                for task in self
                    .library
                    .tasks
                    .iter_mut()
                    .filter(|t| ids.contains(&t.id))
                {
                    match task.publish(&mut names) {
                        Ok(()) => {
                            self.library
                                .daily
                                .entry(crate::model::today().to_string())
                                .or_default()
                                .record(task);
                            published.push(task.clone());
                        }
                        Err(error) => task.fail(format!("{error:#}")),
                    }
                }
            }
        }
        {
            let settings = &self.library.settings;
            let mut n = self
                .library
                .tasks
                .iter()
                .filter(|t| t.status == Status::Active)
                .count();
            for task in self
                .library
                .tasks
                .iter_mut()
                .filter(|t| t.status == Status::Queued)
            {
                if n >= settings.parallel as usize {
                    break;
                }
                if let Some(q) = task.video {
                    match crate::video::Job::start(
                        task,
                        q,
                        settings.connections,
                        settings.limit_kib,
                    ) {
                        Ok(job) => {
                            self.videos.insert(task.id, job);
                            task.status = Status::Active;
                            n += 1;
                        }
                        Err(error) => task.fail(format!("{error:#}")),
                    }
                    dirty = true;
                    continue;
                }
                let Some(engine) = &self.engine else { continue };
                match engine.start(task, settings.connections) {
                    Ok(gid) => {
                        task.gid = Some(gid);
                        task.status = Status::Active;
                        n += 1;
                    }
                    Err(e) => task.fail(format!("{e:#}")),
                }
                dirty = true;
            }
        }
        if !published.is_empty() {
            self.library.trim_statistics();
            self.pending_cleanup.extend(published);
        }
        if (dirty || self.last_save.elapsed() > Duration::from_secs(5))
            && let Err(e) = self.save()
        {
            self.emit(Event::Error(format!("{e:#}")));
        }
        if dirty {
            self.emit(Event::Snapshot(self.library.clone()));
        } else {
            let updates = self
                .library
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, item)| item.status == Status::Active)
                .map(|(i, item)| (i, item.clone()))
                .collect::<Vec<_>>();
            if !updates.is_empty() {
                self.emit(Event::Progress(updates));
            }
        }
    }
}

#[test]
fn failed_commit_keeps_resumable_files_and_retries_cleanup() {
    use crate::model::Download;
    use std::fs;
    let profile = tempfile::tempdir().unwrap();
    let (store, mut library) = Store::open(profile.path()).unwrap();
    let id = Uuid::new_v4();
    let task: Download = serde_json::from_value(serde_json::json!({
        "id":id,"url":"https://example.org/file.bin","directory":profile.path(),
        "status":"Paused","done":3,"total":8,"name":"file.bin","created":0
    }))
    .unwrap();
    let part = task.part();
    fs::write(&part, b"abc").unwrap();
    library.tasks.push(task);
    let mut worker = Worker {
        store,
        library,
        engine: None,
        events: async_channel::unbounded().0,
        last_save: Instant::now(),
        needs_flush: false,
        pending_cleanup: Vec::new(),
        inspect: None,
        videos: HashMap::new(),
    };
    // A directory occupying the destination forces persist() to fail even as root.
    let blocked = profile.path().join("library.json");
    fs::create_dir(&blocked).unwrap();
    assert!(worker.apply(Command::Remove(id)).is_err());
    assert_eq!(worker.library.tasks[0].id, id);
    assert_eq!(fs::read(&part).unwrap(), b"abc");
    worker.library.tasks[0].complete(3);
    worker.pending_cleanup.push(worker.library.tasks[0].clone());
    assert!(worker.save().is_err() && worker.needs_flush && part.exists());
    fs::remove_dir(&blocked).unwrap();
    worker.save().unwrap();
    assert!(!worker.needs_flush && !part.exists());
    drop(worker);
    let (_, library) = Store::open(profile.path()).unwrap();
    assert_eq!(library.tasks[0].status, Status::Complete);
}
