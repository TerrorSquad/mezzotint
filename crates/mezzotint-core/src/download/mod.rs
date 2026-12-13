//! Downloading: the engine's pure rules and shared types. Settings and pace come from `settings.rs`'s defaults and
//! `prefs.json`; the night window is a pure function of a clock the caller passes.

pub mod archive;
pub mod cookies;
pub mod favourites;
pub mod fetch;
pub mod health;
pub mod history;
pub mod job;
pub mod log;
pub mod merge;
pub mod meta;
pub mod net;
pub mod own_prefs;
pub mod pace;
pub mod prepare;
pub mod queue;
pub mod settings;
pub mod similar;
pub mod sites;
pub mod store;
pub mod walk;
pub mod watch;

use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

/// The User-Agent every request sends; robots.txt rules for `mezzotint` apply to it.
pub const UA: &str = "Mozilla/5.0 (compatible; Mezzotint/1.0; image scraper)";

/// A request is for a page or for a picture: they have separate gaps and lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Page,
    Image,
}

/// Why a run was told to stop.
#[derive(Clone, Debug, PartialEq)]
pub enum StopWhy {
    Stop,
    Remove,
    Shutdown,
    Ask,
    /// `sign_in`: a sign-in gets past it (a login wall or a refusal), not a captcha (`NetError::BotCheck`'s).
    BotCheck {
        url: String,
        kind: Kind,
        sign_in: bool,
    },
    /// The job can't go on (a full disk, an unplugged folder, a page that refuses): it fails with this.
    Failed {
        message: String,
        reason: Option<job::FailReason>,
    },
}

/// One run's stop signal: the first reason wins.
/// A run's stop signal also says whether its requests wait for the download hours (`Net::set_hours`) and Pause
/// everything (`Net::set_paused`): a download job's and a subscription check's do; the owner's own reads (Find, a
/// Test) don't (Pause everything stops and refuses Find reads in the engine instead). A plugin's own `net.get` outside
/// a download (a picture action's, a rule's) waits while everything is paused but not for the hours.
///
/// A download's or a Find read's stop also carries where its steps go (`log`); every other stop records nothing.
#[derive(Clone, Default)]
pub struct Stop(Arc<(Mutex<Option<StopWhy>>, Notify)>, Holds, Option<log::Recorder>);

/// What a stop signal's requests wait for.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Holds {
    #[default]
    Nothing,
    Pause,
    PauseAndHours,
}

impl Stop {
    #[must_use]
    pub fn new() -> Stop {
        Stop::default()
    }

    /// A stop signal whose requests wait for the download hours and while everything is paused.
    #[must_use]
    pub fn held_to_hours() -> Stop {
        Stop(Arc::default(), Holds::PauseAndHours, None)
    }

    /// A stop signal whose requests wait while everything is paused, but not for the download hours: a plugin's
    /// `net.get` the owner set off now (a picture action, a rule's plugin action).
    #[must_use]
    pub fn held_to_pause() -> Stop {
        Stop(Arc::default(), Holds::Pause, None)
    }

    /// The same stop signal, its steps going to `to` (`log`).
    #[must_use]
    pub fn logged(&self, to: log::Recorder) -> Stop {
        Stop(self.0.clone(), self.1, Some(to))
    }

    /// The same stop signal, recording nothing: a site plugin's read, whose steps are what the plugin asked for.
    #[must_use]
    pub fn unlogged(&self) -> Stop {
        Stop(self.0.clone(), self.1, None)
    }

    /// The one way a step is recorded: made only when this stop records.
    pub fn log(&self, step: impl FnOnce() -> log::Step) {
        if let Some(to) = &self.2 {
            to(step());
        }
    }

    #[must_use]
    pub fn obeys_hours(&self) -> bool {
        self.1 == Holds::PauseAndHours
    }

    #[must_use]
    pub fn obeys_pause(&self) -> bool {
        self.1 != Holds::Nothing
    }

    pub fn stop(&self, why: StopWhy) {
        let mut reason = self.0.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if reason.is_none() {
            *reason = Some(why);
            self.0.1.notify_waiters();
        }
    }

    #[must_use]
    pub fn reason(&self) -> Option<StopWhy> {
        self.0
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The same stop signal (a clone of it), not just one stopped for the same reason.
    #[must_use]
    pub fn same(&self, other: &Stop) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.reason().is_some()
    }

    /// Resolves once stopped, for `tokio::select!`.
    pub async fn stopped(&self) {
        loop {
            // made before the check, so a stop landing between the two still wakes it
            let woken = self.0.1.notified();
            if self.is_stopped() {
                return;
            }
            woken.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Stop, StopWhy};

    #[tokio::test]
    async fn first_reason_wins_and_wakes() {
        let s = Stop::new();
        let waiter = tokio::spawn({
            let s = s.clone();
            async move { s.stopped().await }
        });
        s.stop(StopWhy::BotCheck {
            url: "u".into(),
            kind: Kind::Page,
            sign_in: false,
        });
        s.stop(StopWhy::Stop);
        waiter.await.unwrap();
        assert!(matches!(s.reason(), Some(StopWhy::BotCheck { .. })));
        s.stopped().await; // already stopped: returns at once
    }
}
