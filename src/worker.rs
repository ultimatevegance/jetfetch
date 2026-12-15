//! Serialized queue ownership. The GPUI event loop never waits for downloads or disk I/O.
use crate::i18n::t;
use crate::{
    engine::Engine,
    model::{Batch, Library, Settings, Status, Store},
};
use anyhow::{Context, Result, bail};
use async_channel::{Receiver, Sender};
use std::{
    fs,
    io::ErrorKind,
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
    Prioritize(Uuid),
    Configure(Settings),
    Reconnect,
    Quit,
}

pub enum Event {
    Snapshot(Library),
    Engine(Option<String>),
    Added(usize),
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
            };
            worker.connect();
            worker.refresh(true);
            loop {
                let busy = worker.library.tasks.iter().any(|t| t.status.pending());
                let period = if busy {
                    Duration::from_millis(500)
                } else {
                    Duration::from_secs(5)
                };
                match commands.recv_timeout(period) {
                    Ok(Command::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Ok(command) => {
                        match worker.apply(command) {
                            Ok(Some(event)) => worker.emit(event),
                            Ok(None) => (),
                            Err(e) => worker.emit(Event::Error(format!("{e:#}"))),
                        }
                        worker.refresh(true);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if worker.engine.as_mut().is_some_and(Engine::stopped) {
                            worker.disconnect(t("engine_exit").into());
                        } else if busy && worker.engine.is_some() {
                            worker.refresh(false);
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
                    self.library.tasks.truncate(self.library.tasks.len() - n);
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
                        task.error = None;
                    }
                }
            }
            Command::Remove(id) => {
                let index = self
                    .library
                    .tasks
                    .iter()
                    .position(|t| t.id == id)
                    .context(t("not_found"))?;
                let task = &self.library.tasks[index];
                if let Some(gid) = &task.gid {
                    self.engine
                        .as_ref()
                        .context(t("disconnected"))?
                        .remove(gid)?;
                }
                if task.status != Status::Complete {
                    for path in [task.part(), task.control()] {
                        if let Err(e) = fs::remove_file(path)
                            && e.kind() != ErrorKind::NotFound
                        {
                            self.emit(Event::Error(format!("{} · {e}", t("cleanup"))));
                        }
                    }
                }
                self.library.tasks.remove(index);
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
            Command::Quit => unreachable!(),
        }
        Ok(None)
    }

    fn save(&mut self) -> Result<()> {
        self.store.save(&self.library).context(t("save_error"))?;
        self.last_save = Instant::now();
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
                let mut reserved = self.library.reserved();
                let active = self
                    .library
                    .tasks
                    .iter_mut()
                    .filter(|t| t.status == Status::Active);
                for (task, p) in active.zip(progress) {
                    task.total = p.total_length.parse().unwrap_or(0);
                    task.done = p.completed_length.parse().unwrap_or(0);
                    task.speed = p.download_speed.parse().unwrap_or(0);
                    match p.status.as_str() {
                        "complete" => {
                            if let Err(e) = task.publish(&mut reserved) {
                                task.fail(format!("{e:#}"));
                            } else {
                                self.library
                                    .daily
                                    .entry(crate::model::today().to_string())
                                    .or_default()
                                    .record(task);
                                published.push(task.part());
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
            self.library.trim_history();
        }
        if dirty || self.last_save.elapsed() > Duration::from_secs(5) {
            match self.save() {
                Ok(()) => {
                    for part in published {
                        let _ = fs::remove_file(part);
                    }
                }
                Err(e) => self.emit(Event::Error(format!("{e:#}"))),
            }
        }
        self.emit(Event::Snapshot(self.library.clone()));
    }
}
