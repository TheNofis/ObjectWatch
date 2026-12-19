use anyhow::{Result, ensure};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

#[derive(Debug)]
pub(crate) struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Cancelled")
    }
}
impl std::error::Error for Cancelled {}

#[derive(Default)]
pub(crate) struct Progress {
    pub(crate) bytes: AtomicU64,
    pub(crate) limit: AtomicU64,
    paused: AtomicBool,
    cancelled: AtomicBool,
    wake: tokio::sync::Notify,
}

impl Progress {
    pub(crate) fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Relaxed);
        if !paused {
            self.wake.notify_one();
        }
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
        self.wake.notify_one();
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }

    pub(super) async fn ready(&self) -> Result<()> {
        while self.paused.load(Relaxed) && !self.cancelled() {
            self.wake.notified().await;
        }
        ensure!(!self.cancelled(), Cancelled);
        Ok(())
    }
}
