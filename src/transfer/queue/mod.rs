//! Single-owner scheduler. A job ID identifies one attempt, independent of the visible row.
mod job;
mod summary;
#[cfg(test)]
mod tests;
use super::{Cancelled, IncompleteMove, Transfer};
use crate::{
    model::{Conflict, validate_name},
    storage::error_message,
};
use anyhow::{Context, Result, ensure};
pub use job::{Job, Retry, Status};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Instant,
};
pub use summary::{Operation, QueueSummary};

const MAX_RUNNING: usize = 3;

#[derive(Default)]
pub struct Queue {
    next_id: usize,
    // Keep tree nodes small when moving large batches of transfers into history.
    current: BTreeMap<usize, Box<Job>>,
    history: BTreeMap<usize, Box<Job>>,
    waiting: BTreeSet<usize>,
    running: Vec<usize>,
    closing: bool,
}

impl Queue {
    fn jobs(&self, history: bool) -> &BTreeMap<usize, Box<Job>> {
        if history {
            &self.history
        } else {
            &self.current
        }
    }

    pub fn ids(&self, history: bool) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.jobs(history).keys().copied()
    }

    pub fn job(&self, id: usize, history: bool) -> Option<&Job> {
        self.jobs(history).get(&id).map(Box::as_ref)
    }

    pub fn active(&self) -> usize {
        self.waiting.len() + self.running.len()
    }

    pub fn running(&self) -> bool {
        !self.running.is_empty()
    }

    pub fn attention(&self) -> usize {
        self.current.len() - self.active()
    }

    pub fn all_paused(&self) -> bool {
        self.active() > 0
            && self
                .running
                .iter()
                .chain(&self.waiting)
                .all(|id| self.current[id].paused())
    }

    pub fn closing(&self) -> bool {
        self.closing
    }

    pub fn enqueue(&mut self, tasks: impl IntoIterator<Item = Transfer>) {
        if self.closing {
            return;
        }
        for task in tasks {
            let id = self.next_id;
            self.next_id += 1;
            self.current.insert(
                id,
                Box::new(Job {
                    task,
                    state: Status::Queued,
                    progress: Arc::default(),
                    started: Instant::now(),
                    paused_at: None,
                }),
            );
            self.waiting.insert(id);
        }
    }

    pub fn start_next(
        &mut self,
        limit: u64,
    ) -> Option<(usize, impl Future<Output = Result<()>> + Send + use<>)> {
        if self.running.len() == MAX_RUNNING || self.closing {
            return None;
        }
        let id = self.waiting.iter().copied().find(|id| {
            let job = &self.current[id];
            !job.paused()
                && self
                    .running
                    .iter()
                    .all(|other| !job.task.interferes_with(&self.current[other].task))
        })?;
        self.waiting.remove(&id);
        self.running.push(id);
        let job = self.current.get_mut(&id).unwrap();
        job.state = Status::Running;
        job.started = Instant::now();
        job.progress.limit.store(limit, Relaxed);
        let task = job.task.clone();
        let progress = job.progress.clone();
        Some((id, async move { task.run(&progress).await }))
    }

    pub fn finish(&mut self, id: usize, result: Result<()>) {
        let Some(index) = self.running.iter().position(|&i| i == id) else {
            return;
        };
        self.running.swap_remove(index);
        let job = self.current.get_mut(&id).unwrap();
        match result {
            Ok(()) => self.archive(id, Status::Complete),
            Err(e) if e.is::<IncompleteMove>() => {
                self.closing = false;
                job.state = Status::Incomplete(error_message(&e));
            }
            Err(e) if e.is::<Cancelled>() => self.archive(id, Status::Cancelled),
            Err(e) => match e.downcast::<Conflict>() {
                Ok(Conflict(existing)) => {
                    job.task.replace = Some(existing);
                    job.state = Status::Conflict;
                }
                Err(e) => {
                    self.closing = false;
                    job.state = Status::Failed(error_message(&e));
                }
            },
        }
    }

    fn archive(&mut self, id: usize, state: Status) {
        let mut job = self.current.remove(&id).unwrap();
        job.state = state;
        self.history.insert(id, job);
    }

    pub fn set_limit(&self, rate: u64) {
        for id in &self.running {
            self.current[id].progress.limit.store(rate, Relaxed);
        }
    }

    pub fn toggle(&mut self, id: Option<usize>) {
        if let Some(id) = id {
            if let Some(job) = self.current.get_mut(&id) {
                job.set_paused(!job.paused());
            }
        } else {
            let pause = !self.all_paused();
            for job in self.current.values_mut() {
                job.set_paused(pause);
            }
        }
    }

    pub fn cancel(&mut self, id: usize) {
        let Some(job) = self.current.get(&id) else {
            return;
        };
        match job.state {
            Status::Running => job.progress.cancel(),
            Status::Queued | Status::Failed(_) | Status::Conflict => {
                self.waiting.remove(&id);
                self.archive(id, Status::Cancelled);
            }
            _ => (),
        }
    }

    pub fn shutdown(&mut self) {
        self.closing = true;
        for id in std::mem::take(&mut self.waiting) {
            self.archive(id, Status::Cancelled);
        }
        for id in &self.running {
            self.current[id].progress.cancel();
        }
    }

    pub fn skip(&mut self, id: Option<usize>) {
        let conflicts = self
            .current
            .iter()
            .filter_map(|(&i, job)| {
                (id.is_none_or(|id| id == i) && job.state == Status::Conflict).then_some(i)
            })
            .collect::<Vec<_>>();
        for i in conflicts {
            self.archive(i, Status::Skipped);
        }
    }

    pub fn acknowledge(&mut self, id: usize) {
        if self
            .current
            .get(&id)
            .is_some_and(|j| matches!(j.state, Status::Incomplete(_)))
        {
            self.history.insert(id, self.current.remove(&id).unwrap());
        }
    }

    pub fn retry(&mut self, id: usize, choice: Retry) -> Result<()> {
        ensure!(!self.closing, "ObjectWatch is quitting");
        let jobs = if self.current.contains_key(&id) {
            &mut self.current
        } else {
            &mut self.history
        };
        let job = jobs.get_mut(&id).context("The transfer was removed")?;
        match (&job.state, choice) {
            (Status::Conflict, Retry::KeepBoth(name)) => {
                validate_name(&name)?;
                ensure!(name != job.task.name, "Choose a different name");
                job.task.name = name;
                job.task.replace = None;
            }
            (Status::Conflict, Retry::Replace) => {}
            (Status::Failed(_) | Status::Cancelled, Retry::Restart) => job.task.replace = None,
            _ => anyhow::bail!("This transfer cannot be retried"),
        }
        let job = jobs.remove(&id).unwrap();
        self.enqueue([job.task]);
        Ok(())
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    pub fn using_profile(&self, id: &str) -> bool {
        self.current.values().any(|j| j.active() && j.uses(id))
    }

    pub fn forget_profile(&mut self, id: &str) {
        self.current.retain(|_, j| j.active() || !j.uses(id));
        self.history.retain(|_, j| !j.uses(id));
    }
}
