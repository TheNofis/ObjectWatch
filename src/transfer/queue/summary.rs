use super::{Job, Queue, Status};
use crate::storage::Location;

pub enum Operation {
    Upload,
    Download,
    Move,
    Copy,
}

impl Job {
    pub fn operation(&self) -> Operation {
        match (&self.task.from, &self.task.to) {
            (Location::Local(_), Location::S3(..) | Location::Files(..)) => Operation::Upload,
            (Location::S3(..) | Location::Files(..), Location::Local(_)) => Operation::Download,
            _ if self.task.move_source => Operation::Move,
            _ => Operation::Copy,
        }
    }
}

#[derive(Default)]
pub struct QueueSummary {
    pub running: usize,
    pub queued: usize,
    pub paused: usize,
    pub conflicts: usize,
    pub upload_rate: u64,
    pub download_rate: u64,
}

impl Queue {
    pub fn summary(&self) -> QueueSummary {
        let mut totals = QueueSummary::default();
        for job in self.current.values() {
            match job.state {
                _ if job.active() && job.paused() => totals.paused += 1,
                Status::Running => {
                    totals.running += 1;
                    match job.operation() {
                        Operation::Upload => totals.upload_rate += job.speed(),
                        Operation::Download => totals.download_rate += job.speed(),
                        _ => (),
                    }
                }
                Status::Queued => totals.queued += 1,
                Status::Conflict => totals.conflicts += 1,
                _ => (),
            }
        }
        totals
    }
}
