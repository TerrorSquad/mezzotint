//! What rules react to (ADR 0025): a gallery arriving, a download finishing, a subscription finding new galleries.
//! Never an edit: no event says a gallery changed, so a rule's own writes can't set another rule off. The engine and
//! the import publish to the open library's bus only when the window gave it one (`OpenLibrary::set_rules_bus`); the
//! CLI never does, so it runs no rules. The bus is memory only and bounded: past `BUS_CAP` the oldest event goes and
//! is counted as missed.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// The most events waiting; a later one pushes the oldest out.
pub const BUS_CAP: usize = 1000;

/// How a new gallery came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Download,
    Import,
    /// Made by a plugin: a rule reacts only when its `when` lists `plugin` (`When::Plugin`).
    Plugin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A gallery folder new to the library. `depth` is 0 for the owner's own arrivals and one more than the rule run
    /// that caused it (a rule's plugin action making a gallery); past 1 it is dropped.
    GalleryAdded { gallery: String, how: How, depth: u8 },
    /// A download job's gallery finished (a new gallery or one it added to).
    DownloadDone { gallery: String },
    /// A watched listing's check queued new galleries: their addresses (not downloaded yet).
    SubscriptionFound {
        subscription: String,
        galleries: Vec<String>,
    },
}

/// The bounded queue the window drains.
#[derive(Debug, Default)]
pub struct Bus {
    waiting: Mutex<VecDeque<Event>>,
    missed: AtomicU64,
}

impl Bus {
    #[must_use]
    pub fn new() -> Bus {
        Bus::default()
    }

    /// Queues `e`; when full, the oldest waiting event is dropped and counted.
    pub fn publish(&self, e: Event) {
        let mut q = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if q.len() >= BUS_CAP {
            q.pop_front();
            self.missed.fetch_add(1, Ordering::SeqCst);
        }
        q.push_back(e);
    }

    /// Every waiting event, oldest first.
    pub fn drain(&self) -> Vec<Event> {
        self.waiting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
            .collect()
    }

    /// Events dropped for room since the bus was made (the Rules screen's "missed" line).
    #[must_use]
    pub fn missed(&self) -> u64 {
        self.missed.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn waiting(&self) -> usize {
        self.waiting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }
}
