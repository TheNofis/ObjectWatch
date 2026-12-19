use crate::transfer::{Progress, Transfer};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Instant,
};

#[derive(Debug, PartialEq)]
pub enum Status {
    Queued,
    Running,
    Conflict,
    Failed(String),
    Incomplete(String),
    Complete,
    Skipped,
    Cancelled,
}

pub enum Retry {
    Restart,
    Replace,
    KeepBoth(String),
}

pub struct Job {
    pub task: Transfer,
    pub state: Status,
    pub(super) progress: Arc<Progress>,
    pub(super) started: Instant,
    pub(super) paused_at: Option<Instant>,
}

impl Job {
    pub fn active(&self) -> bool {
        matches!(self.state, Status::Queued | Status::Running)
    }

    pub fn paused(&self) -> bool {
        self.paused_at.is_some()
    }

    pub fn cancelling(&self) -> bool {
        self.state == Status::Running && self.progress.cancelled()
    }

    pub(super) fn set_paused(&mut self, pause: bool) {
        if !self.active() || self.cancelling() || pause == self.paused() {
            return;
        }
        if pause {
            self.paused_at = Some(Instant::now());
        } else if let Some(at) = self.paused_at.take() {
            self.started += at.elapsed();
        }
        self.progress.set_paused(pause);
    }

    pub(super) fn uses(&self, id: &str) -> bool {
        [&self.task.from, &self.task.to]
            .iter()
            .any(|loc| loc.profile_id() == Some(id))
    }

    pub fn bytes(&self) -> u64 {
        self.progress.bytes.load(Relaxed)
    }

    pub fn speed(&self) -> u64 {
        if self.state != Status::Running || self.paused() {
            return 0;
        }
        (self.bytes() as f64 / self.started.elapsed().as_secs_f64().max(0.1)) as u64
    }
}
