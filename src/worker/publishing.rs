//! Serialize large disk copies separately from queue commands. An interrupted
//! job can only discard its own private copy; final names belong to the queue.
use super::*;
use crate::torrent::{Prepared, Torrent};
#[cfg(test)]
mod tests;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Publisher {
    pub(super) id: Uuid,
    cancel: Arc<AtomicBool>,
    handle: thread::JoinHandle<Result<Prepared>>,
}

impl Publisher {
    fn start(mut task: Download) -> Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        Ok(Self {
            id: task.id,
            cancel,
            handle: thread::Builder::new()
                .name("torrent-files".into())
                .spawn(move || Torrent::stage(&mut task, &flag))?,
        })
    }

    fn cancel(self) {
        self.cancel.store(true, Ordering::Relaxed);
        // Reuse and deletion of this staging directory are safe only after
        // the background reader is gone. Drop even a finished, uncommitted copy.
        let _ = self.handle.join();
    }
}

impl Worker {
    pub(super) fn cancel_publication(&mut self) {
        if let Some(publisher) = self.publisher.take() {
            publisher.cancel();
        }
    }

    fn publish_failed(&mut self, index: usize, err: anyhow::Error) -> Result<()> {
        let task = &mut self.library.tasks[index];
        if let Some(gid) = &task.gid {
            self.engine
                .as_ref()
                .context(t("disconnected"))?
                .remove(gid)?;
        }
        task.peer.as_mut().expect("publishing torrent").publishing = false;
        task.fail(format!("{err:#}"));
        Ok(())
    }

    pub(super) fn publish_torrents(&mut self) -> Result<bool> {
        if self
            .publisher
            .as_ref()
            .is_some_and(|p| !p.handle.is_finished())
        {
            return Ok(false);
        }
        let mut changed = false;
        if let Some(publisher) = self.publisher.take() {
            let prepared = publisher
                .handle
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!(t("link_error"))));
            if let Some(index) = self
                .library
                .tasks
                .iter()
                .position(|task| task.id == publisher.id && task.publishing())
            {
                let mut names = self.library.reserved();
                let task = &mut self.library.tasks[index];
                let gid = task.gid.clone();
                match prepared.and_then(|data| data.commit(task, &mut names)) {
                    Ok(()) => {
                        let peer = task.peer.as_mut().expect("publishing torrent");
                        peer.publishing = false;
                        task.gid = gid;
                        if task.gid.is_none() {
                            peer.seed_started = None;
                            self.library.cleanup.push(Cleanup::from(&*task));
                        }
                        self.library
                            .daily
                            .entry(task.completion_day())
                            .or_default()
                            .record(task);
                    }
                    Err(err) => self.publish_failed(index, err)?,
                }
                changed = true;
            }
        }
        // A single staging job bounds I/O and temporary memory across the
        // queue. Waiting copies and seeding never occupy download slots.
        if let Some(index) = self.library.tasks.iter().position(Download::publishing) {
            match Publisher::start(self.library.tasks[index].clone()) {
                Ok(job) => self.publisher = Some(job),
                Err(err) => {
                    self.publish_failed(index, err)?;
                    changed = true;
                }
            }
        }
        Ok(changed)
    }
}
