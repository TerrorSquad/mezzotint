//! Download progress on the Dock or taskbar icon: one percentage, nothing else (no names, no counts: the icon is
//! seen over the shoulder like the tray). Linux: the `com.canonical.Unity.LauncherEntry` signal that KDE, Dash to
//! Dock and Plank read (stock GNOME ignores it, and then nothing shows). macOS: the Dock badge "42%".
//!
//! `fraction` is pure; `Throttle` decides what is worth sending (the same whole percent isn't, and nothing goes
//! more than once a second, except clearing); `show` and `clear` are the outlets.

use mezzotint_core::download::job::{JobStatus, JobSummary};
use std::time::Duration;

/// The least time between two updates.
pub const EVERY: Duration = Duration::from_secs(1);

/// Pictures done over pictures known across running and waiting jobs; `None` when nothing runs, everything is
/// paused, the library is locked or the cover is up (or no job knows its pictures yet).
#[must_use]
pub fn fraction(jobs: &[JobSummary], paused_all: bool, locked: bool, covered: bool) -> Option<f32> {
    if paused_all || locked || covered {
        return None;
    }
    let (mut done, mut total) = (0u64, 0u64);
    for j in jobs
        .iter()
        .filter(|j| matches!(j.status, JobStatus::Running | JobStatus::Queued))
    {
        let c = &j.counts;
        done += c.saved + c.duplicate + c.similar + c.filtered + c.failed;
        total += c.total;
    }
    if total == 0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    Some((done.min(total) as f32 / total as f32).clamp(0.0, 1.0))
}

/// What to send, and when: the percent shown last and when it was sent.
#[derive(Debug, Default)]
pub struct Throttle {
    shown: Option<u8>,
    at: Option<Duration>,
}

impl Throttle {
    /// What `f` is worth at `now` (a clock that only moves forward): `Some(percent)` or `Some(None)` to send, `None`
    /// to send nothing. A clear is never held back; a new percent waits out `EVERY` (the next offer catches up).
    // `Some(None)` is a clear, `None` is nothing to send: the two differ, so the nesting stays
    #[allow(clippy::option_option)]
    pub fn offer(&mut self, f: Option<f32>, now: Duration) -> Option<Option<u8>> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pct = f.map(|f| (f.clamp(0.0, 1.0) * 100.0).round() as u8);
        if pct == self.shown {
            return None;
        }
        if pct.is_some() && self.at.is_some_and(|t| now.saturating_sub(t) < EVERY) {
            return None;
        }
        self.shown = pct;
        self.at = Some(now);
        Some(pct)
    }
}

use std::sync::{Mutex, OnceLock};

struct Dock {
    throttle: Throttle,
    start: std::time::Instant,
}

static DOCK: OnceLock<Mutex<Dock>> = OnceLock::new();

#[allow(clippy::option_option)]
fn offer(f: Option<f32>) -> Option<Option<u8>> {
    let dock = DOCK.get_or_init(|| {
        Mutex::new(Dock {
            throttle: Throttle::default(),
            start: std::time::Instant::now(),
        })
    });
    let mut d = dock.lock().ok()?;
    let now = d.start.elapsed();
    d.throttle.offer(f, now)
}

/// Shows the fraction (or clears it for `None`), at most once a second. Call it from the main thread.
pub fn show(f: Option<f32>) {
    #[cfg(feature = "test-support")]
    fed::record(f);
    if let Some(p) = offer(f) {
        out::send(p, false);
    }
}

/// Clears the icon and waits briefly for it to go out: for quit only, so the process doesn't end first. The wait (up
/// to 500 ms on the UI thread) is why a lock, the cover or a pause clear it through `show(None)` instead.
pub fn clear() {
    #[cfg(feature = "test-support")]
    fed::CLEARED.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(p) = offer(None) {
        out::send(p, true);
    }
}

/// Tests: what the app fed `show` (the last value and how many), and whether `clear` ran.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod fed {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    pub static LAST: Mutex<Option<Option<f32>>> = Mutex::new(None);
    pub static COUNT: AtomicUsize = AtomicUsize::new(0);
    pub static CLEARED: AtomicBool = AtomicBool::new(false);

    pub(super) fn record(f: Option<f32>) {
        *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(f);
        COUNT.fetch_add(1, Ordering::SeqCst);
    }

    /// The value fed last (`None` before any).
    #[must_use]
    pub fn last() -> Option<Option<f32>> {
        *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(target_os = "linux")]
mod out {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock, mpsc};
    use zbus::zvariant::Value;

    type Job = (Option<u8>, Option<mpsc::Sender<()>>);

    /// The one thread that owns the bus connection, so a slow bus never holds a frame.
    fn thread() -> &'static Mutex<mpsc::Sender<Job>> {
        static T: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
        T.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            let _ = std::thread::Builder::new()
                .name("mezzotint-dock".into())
                .spawn(move || {
                    let mut conn = None;
                    for (p, ack) in rx {
                        if conn.is_none() {
                            conn = zbus::block_on(zbus::Connection::session()).ok();
                        }
                        if let Some(c) = &conn {
                            let _ = zbus::block_on(emit(c, p));
                        }
                        if let Some(ack) = ack {
                            let _ = ack.send(());
                        }
                    }
                });
            Mutex::new(tx)
        })
    }

    /// The signal: the entry's address, then `progress` and `progress-visible` and nothing else.
    async fn emit(c: &zbus::Connection, p: Option<u8>) -> zbus::Result<()> {
        let mut props: HashMap<&str, Value<'_>> = HashMap::new();
        props.insert("progress", Value::F64(f64::from(p.unwrap_or(0)) / 100.0));
        props.insert("progress-visible", Value::Bool(p.is_some()));
        c.emit_signal(
            None::<&str>,
            "/com/canonical/unity/launcherentry/1",
            "com.canonical.Unity.LauncherEntry",
            "Update",
            &(format!("application://{}", crate::install::desktop_name()), props),
        )
        .await
    }

    pub fn send(p: Option<u8>, wait: bool) {
        let (ack_tx, ack_rx) = mpsc::channel();
        let Ok(tx) = thread().lock() else { return };
        if tx.send((p, wait.then_some(ack_tx))).is_ok() && wait {
            drop(tx);
            let _ = ack_rx.recv_timeout(std::time::Duration::from_millis(500));
        }
    }
}

#[cfg(target_os = "macos")]
mod out {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;

    /// The Dock badge "42%", or none. Only on the main thread (where the window code runs); elsewhere it does nothing.
    pub fn send(p: Option<u8>, _wait: bool) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let tile = NSApplication::sharedApplication(mtm).dockTile();
        match p {
            Some(p) => tile.setBadgeLabel(Some(&NSString::from_str(&format!("{p}%")))),
            None => tile.setBadgeLabel(None),
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod out {
    pub fn send(_: Option<u8>, _: bool) {}
}
