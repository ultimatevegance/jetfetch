use super::*;
use crate::engine::Progress;

impl Worker {
    pub(super) fn end_seed(task: &mut Download) -> Cleanup {
        task.gid = None;
        task.upload = 0;
        task.connections = 0;
        task.peer.as_mut().expect("torrent seed").seed_started = None;
        Cleanup::from(&*task)
    }

    // Called only when no aria2 process owns this profile (startup, shutdown,
    // disconnect). Reopening the app must not grant a fresh seeding allowance.
    pub(super) fn retire_seeds(&mut self) {
        for task in &mut self.library.tasks {
            if task.status == Status::Complete
                && task.peer.as_ref().is_some_and(|p| p.seed_started.is_some())
            {
                self.library.cleanup.push(Self::end_seed(task));
            }
        }
    }

    fn transfer_error(task: &mut Download, progress: &Progress, limit: u8) {
        let reason = progress.reason();
        if progress.retryable()
            && let Some(next) = Retry::next(task.retry, limit, timestamp())
        {
            task.requeue(None);
            task.retry = Some(next);
            task.error = Some(reason);
            task.gid = None;
            task.speed = 0;
            task.upload = 0;
            task.connections = 0;
        } else {
            task.fail(reason);
        }
    }

    pub(super) fn poll_aria(&mut self) -> Result<bool> {
        let Some(engine) = &self.engine else {
            return Ok(false);
        };
        let tracked = |task: &Download| {
            task.gid.is_some() && (task.status == Status::Active || task.seeding())
        };
        let ids = self
            .library
            .tasks
            .iter()
            .filter(|t| tracked(t))
            .filter_map(|t| t.gid.clone())
            .collect::<Vec<_>>();
        if ids.is_empty() {
            return Ok(false);
        }
        let progress = engine.poll(&ids)?;
        let mut reserved = if self
            .library
            .tasks
            .iter()
            .filter(|t| tracked(t))
            .zip(&progress)
            .any(|(t, p)| t.status == Status::Active && t.peer.is_none() && p.status == "complete")
        {
            self.library.reserved()
        } else {
            Default::default()
        };
        let mut changed = false;
        let settings = &self.library.settings;
        for (task, p) in self
            .library
            .tasks
            .iter_mut()
            .filter(|t| tracked(t))
            .zip(progress)
        {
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
                if let Some(field) = &p.bitfield {
                    peer.bitfield.clone_from(field);
                }
                if let Some(bytes) = p.upload_length.as_deref().and_then(|v| v.parse().ok()) {
                    peer.uploaded = bytes;
                }
                if self.inspect == Some(task.id)
                    && let Some(gid) = &task.gid
                    && let Ok(live) = engine.inspect(gid, peer.manifest.count)
                {
                    peer.live = live.into();
                }
            }

            if task.seeding() || task.publishing() {
                // The payload was already verified. An upload failure must
                // never invalidate it, even if the independent copy is busy.
                if matches!(p.status.as_str(), "complete" | "removed" | "error") {
                    if task.publishing() {
                        task.gid = None;
                        task.upload = 0;
                        task.connections = 0;
                    } else {
                        self.library.cleanup.push(Self::end_seed(task));
                    }
                    changed = true;
                } else if !settings.seeding.enabled() {
                    engine.remove(task.gid.as_deref().expect("seeding gid"))?;
                }
                continue;
            }
            task.total = p.total_length.parse().unwrap_or(0);
            task.done = p.completed_length.parse().unwrap_or(0);
            if let Some(peer) = &task.peer {
                (task.done, task.total) = peer.progress(task.done, task.total);
            }
            task.speed = p.download_speed.parse().unwrap_or(0);
            let seed = p.is_seed()
                && task
                    .peer
                    .as_ref()
                    .is_some_and(|peer| peer.ready && peer.limits.enabled());
            match p.status.as_str() {
                "complete" if task.peer.as_ref().is_some_and(|p| !p.ready) => {
                    if let Err(err) = crate::torrent::Torrent::resolve(task) {
                        task.fail(format!("{err:#}"));
                    }
                }
                "complete" | "active" if seed || p.status == "complete" && task.peer.is_some() => {
                    let peer = task.peer.as_mut().expect("completed torrent");
                    // A short seed can reach its limit between polls. Its first
                    // observed state may already be "complete". Remember that
                    // allowance even if we never saw the active upload.
                    if peer.limits.enabled() {
                        peer.seed_started.get_or_insert_with(timestamp);
                    }
                    if !seed || !settings.seeding.enabled() {
                        if seed {
                            engine.remove(task.gid.as_deref().expect("tracked gid"))?;
                        }
                        task.gid = None;
                        task.upload = 0;
                        task.connections = 0;
                    }
                    task.speed = 0;
                    peer.publishing = true;
                }
                "complete" => {
                    if let Err(error) = task.publish(&mut reserved) {
                        task.fail(format!("{error:#}"));
                    } else {
                        self.library
                            .daily
                            .entry(task.completion_day())
                            .or_default()
                            .record(task);
                        self.library.cleanup.push(Cleanup::from(&*task));
                    }
                }
                "error" | "removed" => Self::transfer_error(task, &p, settings.retry_limit),
                "paused" => {
                    engine.remove(task.gid.as_deref().expect("tracked gid"))?;
                    task.gid = None;
                    task.status = Status::Paused;
                    task.retry = None;
                    task.speed = 0;
                }
                _ => continue,
            }
            changed = true;
        }
        Ok(changed)
    }
}
