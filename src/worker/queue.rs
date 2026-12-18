use super::*;
use anyhow::ensure;

impl Worker {
    pub(super) fn pause(&mut self, matches: impl Fn(&Download) -> bool) -> Result<()> {
        if let Some(job) = &self.publisher
            && self
                .library
                .tasks
                .iter()
                .any(|task| task.id == job.id && matches(task))
        {
            self.cancel_publication();
        }
        for task in &mut self.library.tasks {
            if !task.status.pending() || !matches(task) {
                continue;
            }
            // Keep the staging data and release the aria2 job. Re-registering
            // on resume applies the current proxy, trackers and seed limits.
            if let Some(gid) = &task.gid
                && self
                    .engine
                    .as_ref()
                    .context(t("disconnected"))?
                    .remove(gid)?
                    == crate::engine::Stopped::Complete
                && !task.publishing()
            {
                // Completion won the race. The next refresh will publish it.
                continue;
            }
            self.videos.remove(&task.id);
            if let Some(peer) = &mut task.peer {
                peer.publishing = false;
            }
            task.gid = None;
            task.status = Status::Paused;
            task.retry = None;
            task.error = None;
            task.speed = 0;
            task.upload = 0;
            task.connections = 0;
        }
        Ok(())
    }

    pub(super) fn resume(&mut self, matches: impl Fn(&Download) -> bool) {
        for task in &mut self.library.tasks {
            if matches!(task.status, Status::Paused | Status::Failed) && matches(task) {
                task.requeue(task.scheduled_at);
            }
        }
    }

    pub(super) fn bulk(
        &mut self,
        action: BulkAction,
        ids: &HashSet<Uuid>,
    ) -> Result<Option<Event>> {
        ensure!(!ids.is_empty(), t("not_found"));
        match action {
            BulkAction::Pause => self.pause(|task| ids.contains(&task.id))?,
            BulkAction::Resume => {
                self.resume(|task| task.status == Status::Paused && ids.contains(&task.id))
            }
            BulkAction::Retry => {
                self.resume(|task| task.status == Status::Failed && ids.contains(&task.id))
            }
            BulkAction::Remove => return Ok(Some(Event::Changed(self.remove_tasks(ids)?))),
            BulkAction::Schedule(at) => {
                ensure!(at.is_none_or(|at| at > timestamp()), t("schedule_past"));
                let mut next = self.library.clone();
                let mut changed = 0;
                for task in &mut next.tasks {
                    if ids.contains(&task.id) && task.can_schedule() {
                        task.requeue(at);
                        changed += 1;
                    }
                }
                ensure!(changed != 0, t("schedule_unavailable"));
                self.store.save(&next).context(t("save_error"))?;
                self.library = next;
                return Ok(Some(Event::Changed(changed)));
            }
        }
        Ok(None)
    }

    /// Stop producers first, then commit one snapshot for the entire set.
    /// A failed commit leaves the rows and their resumable data intact.
    pub(super) fn remove_tasks(&mut self, ids: &HashSet<Uuid>) -> Result<usize> {
        if self
            .publisher
            .as_ref()
            .is_some_and(|job| ids.contains(&job.id))
        {
            self.cancel_publication();
        }
        for task in self
            .library
            .tasks
            .iter_mut()
            .filter(|t| ids.contains(&t.id))
        {
            if let Some(gid) = &task.gid {
                self.engine
                    .as_ref()
                    .context(t("disconnected"))?
                    .remove(gid)?;
            }
            if task.seeding() {
                self.library.cleanup.push(Self::end_seed(task));
            }
            self.videos.remove(&task.id);
            if let Some(peer) = &mut task.peer {
                peer.publishing = false;
            }
            task.gid = None;
            if task.status == Status::Active {
                task.status = Status::Paused;
                task.retry = None;
                task.speed = 0;
                task.upload = 0;
                task.connections = 0;
            }
        }
        let mut next = self.library.clone();
        next.cleanup.extend(
            self.library
                .tasks
                .iter()
                .filter(|task| ids.contains(&task.id) && task.status != Status::Complete)
                .map(Cleanup::from),
        );
        next.tasks.retain(|d| !ids.contains(&d.id));
        let count = self.library.tasks.len() - next.tasks.len();
        ensure!(count > 0, t("not_found"));
        self.store.save(&next).context(t("save_error"))?;
        self.library = next;
        self.cleanup_committed();
        Ok(count)
    }
}
