//! Serialized queue ownership. The GPUI event loop never waits for downloads or disk I/O.
mod aria;
mod publishing;
mod queue;

use crate::i18n::t;
use crate::{
    engine::Engine,
    model::{Batch, Cleanup, Download, Library, Settings, Status, Store, timestamp},
    schedule::Retry,
};
use anyhow::{Context, Result, bail};
use async_channel::{Receiver, Sender};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum BulkAction {
    Pause,
    Resume,
    Retry,
    Remove,
    Schedule(Option<u64>),
}

pub enum Command {
    Add(Batch),
    Pause(Option<Uuid>),
    Resume(Option<Uuid>),
    Remove(Uuid),
    Bulk(BulkAction, HashSet<Uuid>),
    StopSeeding(Uuid),
    ClearCompleted(HashSet<Uuid>),
    Export(Vec<Uuid>, std::path::PathBuf),
    Prioritize(Uuid),
    Inspect(Option<Uuid>),
    Configure(Settings),
    Subscribe(String),
    Unsubscribe(String),
    Reconnect,
    Quit,
}

pub enum Event {
    Snapshot(Box<Library>),
    Progress(Vec<(usize, crate::model::Download)>),
    Engine(Option<String>),
    Added(usize),
    Cleared(usize),
    Changed(usize),
    Exported,
    Saved,
    Error(String),
}

pub type Client = mpsc::Sender<Command>;

pub struct Worker {
    library: Library,
    engine: Option<Engine>,
    events: Sender<Event>,
    last_save: Instant,
    needs_flush: bool,
    cleanup_failed: bool,
    publisher: Option<publishing::Publisher>,
    inspect: Option<Uuid>,
    videos: HashMap<Uuid, crate::video::Job>,
    // Release the profile lock last, even on an unexpected return.
    store: Store,
}

impl Worker {
    fn new(store: Store, library: Library, events: Sender<Event>) -> Self {
        Self {
            store,
            library,
            engine: None,
            events,
            last_save: Instant::now(),
            needs_flush: false,
            cleanup_failed: false,
            publisher: None,
            inspect: None,
            videos: HashMap::new(),
        }
    }

    pub fn spawn(
        store: Store,
        library: Library,
    ) -> (Client, Receiver<Event>, thread::JoinHandle<()>) {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = async_channel::unbounded();
        let handle = thread::spawn(move || {
            let mut worker = Self::new(store, library, events);
            worker.retire_seeds();
            worker.connect();
            if !worker.library.cleanup.is_empty()
                || worker.library.tasks.iter().any(|t| t.status.pending())
            {
                worker.refresh(true);
            }
            loop {
                match commands.recv_timeout(worker.wait_period()) {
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
                        } else if worker.has_work() {
                            worker.refresh(false);
                        } else if (worker.needs_flush || !worker.library.cleanup.is_empty())
                            && worker.last_save.elapsed() >= Duration::from_secs(5)
                        {
                            // Retry transient disk errors even after the last job finishes.
                            if worker.needs_flush {
                                let _ = worker.save();
                            } else {
                                worker.cleanup_committed();
                            }
                        }
                    }
                }
            }
            worker.shutdown();
        });
        (tx, rx, handle)
    }

    fn shutdown(&mut self) {
        self.videos.clear();
        drop(self.engine.take());
        self.cancel_publication();
        self.retire_seeds();
        if self.save().is_ok() && self.needs_flush {
            let _ = self.store.save(&self.library);
        }
    }

    fn emit(&self, event: Event) {
        let _ = self.events.try_send(event);
    }

    fn has_work(&self) -> bool {
        let now = timestamp();
        self.library.tasks.iter().any(|t| {
            t.status == Status::Active
                || t.seeding()
                || (t.due(now) && (self.engine.is_some() || t.video.is_some()))
        })
    }

    fn wait_period(&self) -> Duration {
        // A future start alone should not cause progress polls or writes to
        // the library. Recheck the wall clock at least every five seconds.
        let now = timestamp();
        let mut wait = 5;
        for task in &self.library.tasks {
            if task.status == Status::Active || task.seeding() {
                return Duration::from_millis(500);
            }
            if task.status == Status::Queued && (self.engine.is_some() || task.video.is_some()) {
                let at = task
                    .scheduled_at
                    .or_else(|| task.retry.map(|r| r.at))
                    .unwrap_or(0);
                if at <= now {
                    return Duration::from_millis(500);
                }
                wait = wait.min(at - now);
            }
        }
        Duration::from_secs(wait)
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
        drop(self.engine.take());
        self.retire_seeds();
        for task in &mut self.library.tasks {
            if task.video.is_some() {
                continue;
            }
            task.gid = None;
            task.speed = 0;
            task.upload = 0;
            task.connections = 0;
            if task.status == Status::Active && !task.publishing() {
                task.status = Status::Queued;
            }
        }
        if let Err(error) = self.save() {
            self.emit(Event::Error(format!("{error:#}")));
        }
        self.emit(Event::Snapshot(Box::new(self.library.clone())));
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
            Command::Pause(id) => self.pause(|task| id.is_none_or(|id| id == task.id))?,
            Command::Resume(id) => {
                self.resume(|task| id.map_or(task.status == Status::Paused, |id| id == task.id))
            }
            Command::Bulk(action, ids) => return self.bulk(action, &ids),
            Command::StopSeeding(id) => {
                if let Some(task) = self
                    .library
                    .tasks
                    .iter()
                    .find(|t| t.id == id && (t.seeding() || t.publishing() && t.gid.is_some()))
                {
                    self.engine
                        .as_ref()
                        .context(t("disconnected"))?
                        .remove(task.gid.as_deref().expect("seeding gid"))?;
                    // The refresh below collects the final uploaded byte count.
                }
            }
            Command::ClearCompleted(ids) => {
                // The confirmation captured exact IDs. A download that finishes
                // while the dialog is open must still be visible afterwards.
                let mut next = self.library.clone();
                next.tasks.retain(|d| {
                    d.status != Status::Complete || d.seeding() || !ids.contains(&d.id)
                });
                let count = self.library.tasks.len() - next.tasks.len();
                self.store.save(&next).context(t("save_error"))?;
                self.library = next;
                self.last_save = Instant::now();
                return Ok(Some(Event::Cleared(count)));
            }
            Command::Remove(id) => {
                self.remove_tasks(&HashSet::from([id]))?;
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
            Command::Subscribe(url) => {
                if !self.library.settings.feeds.contains(&url) {
                    anyhow::ensure!(self.library.settings.feeds.len() < 24, t("feed_limit"));
                    crate::video::web_url(&url)?;
                    self.library.settings.feeds.push(url);
                    if let Err(err) = self.save() {
                        self.library.settings.feeds.pop();
                        return Err(err);
                    }
                }
            }
            Command::Unsubscribe(url) => {
                let feeds = self.library.settings.feeds.clone();
                self.library.settings.feeds.retain(|s| *s != url);
                if let Err(err) = self.save() {
                    self.library.settings.feeds = feeds;
                    return Err(err);
                }
            }
            Command::Configure(mut settings) => {
                settings.feeds.clone_from(&self.library.settings.feeds);
                settings.validate()?;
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
                let limit = self.library.settings.retry_limit;
                for task in &mut self.library.tasks {
                    task.enforce_retry_limit(limit);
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
        self.cleanup_committed();
        Ok(())
    }

    // Deleting a private stage before the record is durable can destroy the
    // only resumable copy. Keep failed entries in the next snapshot as well.
    fn cleanup_committed(&mut self) {
        self.last_save = Instant::now();
        let count = self.library.cleanup.len();
        let mut failure = None;
        self.library.cleanup.retain(|part| match part.run() {
            Ok(()) => false,
            Err(err) => {
                failure = Some(err);
                true
            }
        });
        self.needs_flush |= self.library.cleanup.len() != count;
        if let Some(err) = &failure
            && !self.cleanup_failed
        {
            self.emit(Event::Error(format!("{} · {err}", t("cleanup"))));
        }
        self.cleanup_failed = failure.is_some();
    }

    fn refresh(&mut self, force: bool) {
        let mut dirty = match self.poll_aria().and_then(|changed| {
            self.publish_torrents()
                .map(|published| changed || published)
        }) {
            Ok(changed) => force || changed,
            Err(e) => {
                self.disconnect(format!("{} · {e}", t("poll_error")));
                return;
            }
        };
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
                                .entry(task.completion_day())
                                .or_default()
                                .record(task);
                            self.library.cleanup.push(Cleanup::from(&*task));
                        }
                        Err(error) => task.fail(format!("{error:#}")),
                    }
                }
            }
        }
        {
            let settings = &self.library.settings;
            let now = timestamp();
            let mut n = self
                .library
                .tasks
                .iter()
                .filter(|t| t.status == Status::Active && !t.publishing())
                .count();
            for task in self.library.tasks.iter_mut().filter(|t| t.due(now)) {
                if n >= settings.parallel as usize {
                    break;
                }
                if let Some(q) = task.video {
                    task.scheduled_at = None;
                    task.error = None;
                    match crate::video::Job::start(
                        task,
                        q,
                        settings.connections,
                        settings.limit_kib,
                        &settings.proxy,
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
                // Delivery can be finalized entirely from disk, including on
                // startup when the engine executable is unavailable.
                match crate::torrent::Torrent::recover(task) {
                    Ok(true) => {
                        self.library.cleanup.push(Cleanup::from(&*task));
                        self.library
                            .daily
                            .entry(task.completion_day())
                            .or_default()
                            .record(task);
                        dirty = true;
                        continue;
                    }
                    Err(err) => {
                        task.fail(format!("{err:#}"));
                        dirty = true;
                        continue;
                    }
                    Ok(false) => (),
                }
                let Some(engine) = &self.engine else { continue };
                task.scheduled_at = None;
                task.error = None;
                match engine.start(task, settings) {
                    Ok(gid) => {
                        task.gid = Some(gid);
                        task.status = Status::Active;
                        n += 1;
                    }
                    Err(e) if e.is::<crate::engine::AmbiguousAdd>() => {
                        // The engine may have accepted this add before losing
                        // its response. Stop all producers before staging reuse.
                        self.disconnect(format!("{e:#}"));
                        return;
                    }
                    Err(e) => task.fail(format!("{e:#}")),
                }
                dirty = true;
            }
        }
        if dirty {
            self.library.trim_statistics();
        }
        if (dirty || self.last_save.elapsed() > Duration::from_secs(5))
            && let Err(e) = self.save()
        {
            self.emit(Event::Error(format!("{e:#}")));
        }
        if dirty {
            self.emit(Event::Snapshot(Box::new(self.library.clone())));
        } else {
            let updates = self
                .library
                .tasks
                .iter()
                .enumerate()
                .filter(|(_, item)| item.status == Status::Active || item.seeding())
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
    let mut other = task.clone();
    other.id = Uuid::new_v4();
    other.name = "other.bin".into();
    other.url = "https://example.org/other.bin".into();
    let other_part = other.part();
    fs::write(&other_part, b"xyz").unwrap();
    let ids = HashSet::from([id, other.id]);
    library.tasks.push(task);
    library.tasks.push(other);
    let mut worker = Worker::new(store, library, async_channel::unbounded().0);
    // A directory occupying the destination forces persist() to fail even as root.
    let blocked = profile.path().join("library.json");
    fs::create_dir(&blocked).unwrap();
    assert!(worker.apply(Command::Remove(id)).is_err());
    for action in [
        BulkAction::Schedule(Some(timestamp() + 3600)),
        BulkAction::Remove,
    ] {
        assert!(worker.apply(Command::Bulk(action, ids.clone())).is_err());
        assert_eq!(worker.library.tasks.len(), 2);
        assert!(worker.library.tasks.iter().all(|task| {
            ids.contains(&task.id) && task.status == Status::Paused && task.scheduled_at.is_none()
        }));
    }
    assert_eq!(worker.library.tasks[0].id, id);
    assert_eq!(fs::read(&part).unwrap(), b"abc");
    assert_eq!(fs::read(&other_part).unwrap(), b"xyz");
    worker.library.tasks[0].complete(3);
    worker
        .library
        .cleanup
        .push(Cleanup::from(&worker.library.tasks[0]));
    assert!(worker.save().is_err() && worker.needs_flush && part.exists());
    fs::remove_dir(&blocked).unwrap();
    worker.save().unwrap();
    assert!(!part.exists());
    worker.save().unwrap();
    assert!(!worker.needs_flush);
    drop(worker);
    let (_, library) = Store::open(profile.path()).unwrap();
    assert_eq!(library.tasks[0].status, Status::Complete);
    assert_eq!(library.tasks[1].status, Status::Paused);
    assert_eq!(fs::read(other_part).unwrap(), b"xyz");
}
