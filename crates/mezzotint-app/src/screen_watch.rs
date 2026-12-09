//! Lock with the screen: the desktop's screen lock reaches the app as a `ScreenEvent` on a channel, and the reaction
//! (`on_screen_lock`) is auto-lock's lock for an encrypted library or quick-hide's cover for a plain one.
//!
//! Linux: the screen saver's `ActiveChanged(true)` (`org.freedesktop.ScreenSaver`, `org.gnome.ScreenSaver`) on the
//! session bus and logind's `Lock` for this session on the system bus, read with zbus on two threads of our own.
//! macOS has no safe binding for it (`CGSessionCopyCurrentDictionary` gives an untyped dictionary that only an
//! `unsafe` cast reads, and the distributed notification's block observer is `unsafe` too), so there is no watch
//! there and Settings doesn't offer it.

/// What the desktop said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenEvent {
    Locked,
}

/// What the window does about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reaction {
    Lock,
    Cover,
}

/// Whether this platform can tell when the screen locks (and so whether Settings offers the switch).
pub const AVAILABLE: bool = cfg!(target_os = "linux");

/// The screen locked: an encrypted library locks, a plain one (no key to drop) is covered; nothing with it off.
#[must_use]
pub fn on_screen_lock(encrypted: bool, on: bool) -> Option<Reaction> {
    match (on, encrypted) {
        (false, _) => None,
        (true, true) => Some(Reaction::Lock),
        (true, false) => Some(Reaction::Cover),
    }
}

/// A running watch: dropping it ends its threads (and their bus connections) at once.
pub struct Watch {
    _stop: async_channel::Sender<()>,
    /// Its threads still listening: one whose bus isn't there, or went away, ends.
    alive: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Watch {
    /// Whether anything still listens. A watch whose threads all ended isn't started again by itself (that would
    /// try every frame): turning the setting off and on again does.
    #[must_use]
    pub fn running(&self) -> bool {
        self.alive.load(std::sync::atomic::Ordering::SeqCst) > 0
    }
}

/// Tests: the session bus at this address (a private one, or none there) stands in for the desktop's, and no
/// system bus is asked, so no test listens on the real buses.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static TEST_BUS: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Starts the platform's watch; events arrive on `tx`. None where there is no way.
#[must_use]
pub fn start(tx: &async_channel::Sender<ScreenEvent>) -> Option<Watch> {
    #[cfg(target_os = "linux")]
    {
        #[cfg(feature = "test-support")]
        if let Some(address) = TEST_BUS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return Some(linux::start(Some(address), false, tx));
        }
        Some(linux::start(None, true, tx))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = tx;
        None
    }
}

/// Tests: the screen saver's signals on the session bus at `address` (a private one), no system bus.
#[cfg(target_os = "linux")]
#[doc(hidden)]
#[must_use]
pub fn start_at(address: &str, tx: &async_channel::Sender<ScreenEvent>) -> Watch {
    linux::start(Some(address.to_string()), false, tx)
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{ScreenEvent, Watch};
    use std::future::{Future, poll_fn};
    use std::pin::pin;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Poll;
    use zbus::export::futures_core::Stream;
    use zbus::{Connection, Message, MessageStream};

    const SAVERS: [&str; 2] = ["org.freedesktop.ScreenSaver", "org.gnome.ScreenSaver"];

    pub(super) fn start(session: Option<String>, system: bool, tx: &async_channel::Sender<ScreenEvent>) -> Watch {
        let (stop, stopped) = async_channel::bounded::<()>(1);
        let mut buses = vec![Bus::Session(session)];
        if system {
            buses.push(Bus::System);
        }
        let alive = Arc::new(AtomicUsize::new(buses.len()));
        for bus in buses {
            let (tx, stopped, left) = (tx.clone(), stopped.clone(), alive.clone());
            // a bus that isn't there (no desktop session, a container) just ends its thread; the last to end says so
            // once (nothing secret in it), unless the watch was let go
            let ended = move |stopped: &async_channel::Receiver<()>| {
                if left.fetch_sub(1, Ordering::SeqCst) == 1 && !stopped.is_closed() {
                    eprintln!(
                        "mezzotint: no desktop bus tells of the screen locking now; the screen-lock watch stopped"
                    );
                }
            };
            let run = {
                let (stopped, ended) = (stopped.clone(), ended.clone());
                move || {
                    zbus::block_on(until_stopped(bus.watch(tx), &stopped));
                    ended(&stopped);
                }
            };
            if std::thread::Builder::new()
                .name("mezzotint-screen".into())
                .spawn(run)
                .is_err()
            {
                ended(&stopped);
            }
        }
        Watch { _stop: stop, alive }
    }

    enum Bus {
        /// The session bus, or the one at this address.
        Session(Option<String>),
        System,
    }

    impl Bus {
        async fn watch(self, tx: async_channel::Sender<ScreenEvent>) {
            let _ = self.watch_or_fail(&tx).await;
        }

        async fn watch_or_fail(self, tx: &async_channel::Sender<ScreenEvent>) -> zbus::Result<()> {
            let (conn, rule, locked): (Connection, String, fn(&Message) -> bool) = match self {
                Bus::Session(address) => {
                    let conn = match address {
                        Some(a) => zbus::connection::Builder::address(a.as_str())?.build().await?,
                        None => Connection::session().await?,
                    };
                    // any path: KDE sends it on two, GNOME on its own
                    (conn, "type='signal',member='ActiveChanged'".into(), saver_active)
                }
                Bus::System => {
                    let conn = Connection::system().await?;
                    // logind sends Lock on the session's own path; "auto" is ours (or the user's display session)
                    let reply = conn
                        .call_method(
                            Some("org.freedesktop.login1"),
                            "/org/freedesktop/login1",
                            Some("org.freedesktop.login1.Manager"),
                            "GetSession",
                            &("auto",),
                        )
                        .await?;
                    let path: zbus::zvariant::OwnedObjectPath = reply.body().deserialize()?;
                    (conn, logind_rule(&path), |_| true)
                }
            };
            let stream = MessageStream::for_match_rule(rule.as_str(), &conn, None).await?;
            let mut stream = pin!(stream);
            while let Some(message) = poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
                if locked(&message?) && tx.send(ScreenEvent::Locked).await.is_err() {
                    break;
                }
            }
            Ok(())
        }
    }

    /// logind's `Lock` for the session at `path`, from logind alone: the system bus lets any local account send
    /// signals, and the daemon matches `sender` against the name's owner.
    pub(super) fn logind_rule(path: &str) -> String {
        format!(
            "type='signal',sender='org.freedesktop.login1',interface='org.freedesktop.login1.Session',member='Lock',\
             path='{path}'"
        )
    }

    /// The screen saver came on.
    fn saver_active(m: &Message) -> bool {
        let header = m.header();
        header.interface().is_some_and(|i| SAVERS.contains(&i.as_str()))
            && m.body().deserialize::<bool>().ok() == Some(true)
    }

    /// Runs `work` until it ends or the watch is dropped (its stop channel closes).
    async fn until_stopped(work: impl Future<Output = ()>, stopped: &async_channel::Receiver<()>) {
        let (mut work, mut stop) = (pin!(work), pin!(stopped.recv()));
        poll_fn(|cx| {
            if stop.as_mut().poll(cx).is_ready() || work.as_mut().poll(cx).is_ready() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn logind_lock_only_from_logind() {
        let rule = super::linux::logind_rule("/org/freedesktop/login1/session/_32");
        assert_eq!(
            rule,
            "type='signal',sender='org.freedesktop.login1',interface='org.freedesktop.login1.Session',member='Lock',\
             path='/org/freedesktop/login1/session/_32'"
        );
    }
}
