//! Auto-lock's rules, pure: when it applies, the idle maths, and where a key may come from to open the library again.
//! The app's idle watcher and sleep observer call these; the clock is passed in (GPUI's executor clock), never read.

use crate::prefs::AutoLock;
use std::time::Duration;

/// Auto-lock only means something for an encrypted library (a plain one has no key to drop), and only when one of
/// its two triggers is on.
#[must_use]
pub fn applies(encrypted: bool, a: &AutoLock) -> bool {
    encrypted && (a.idle_min.is_some() || a.on_sleep)
}

/// Time left before the idle lock: `Some(ZERO)` when it is due, `None` while `holding` (a slideshow playing in the
/// active window holds it off, as a video player holds off the screen saver). A clock that seems to run backwards
/// (input "after" now) counts as input just now.
#[must_use]
pub fn idle_left(last_input: Duration, now: Duration, idle_min: u32, holding: bool) -> Option<Duration> {
    if holding {
        return None;
    }
    let span = Duration::from_secs(u64::from(idle_min) * 60);
    Some(span.saturating_sub(now.saturating_sub(last_input)))
}

/// Where a key may come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnlockSources {
    /// `MEZZOTINT_KEY`, `.env` or the keychain entry read at start, which the OS hands over without asking anyone: one
    /// switch, as they are always allowed together.
    pub stored: bool,
    /// The keychain item the OS reads only after Touch ID or the login password (`unlock.rs`).
    pub presence_keychain: bool,
    pub typed: bool,
}

/// At start: the environment, the plain keychain entry and a typed key, as always. After a lock, never the
/// environment or the plain entry: they would open the library for whoever sits at the desk. Only a typed key, or
/// the keychain item the OS checks the person for first, where there is one.
#[must_use]
pub fn unlock_sources(after_lock: bool) -> UnlockSources {
    UnlockSources {
        stored: !after_lock,
        presence_keychain: after_lock && crate::unlock::available(),
        typed: true,
    }
}

/// Why the library locked: the Locked card says so, rather than "locked itself" after the owner's own click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LockCause {
    /// Lock from the tray, or a lock with no other cause known.
    #[default]
    Manual,
    Idle,
    Sleep,
    ScreenLock,
    Panic,
}

/// The Locked card's first line for each cause.
#[must_use]
pub fn locked_words(cause: LockCause) -> &'static str {
    match cause {
        LockCause::Manual => "You locked Mezzotint. Your downloads carry on after you unlock.",
        LockCause::Idle => "Mezzotint locked itself while you were away. Your downloads carry on after you unlock.",
        LockCause::Sleep => {
            "Mezzotint locked when the computer went to sleep. Your downloads carry on after you unlock."
        }
        LockCause::ScreenLock => "Mezzotint locked with the screen. Your downloads carry on after you unlock.",
        LockCause::Panic => "You locked Mezzotint with the panic key. Downloads stay paused until you resume them.",
    }
}

#[cfg(test)]
mod tests {
    use super::{applies, idle_left, unlock_sources};
    use crate::prefs::AutoLock;
    use std::time::Duration;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn idle_left_table() {
        // 5 minutes from the last input at t = 100 s
        assert_eq!(idle_left(S(100), S(160), 5, false), Some(S(240)), "not yet due");
        assert_eq!(idle_left(S(100), S(400), 5, false), Some(Duration::ZERO), "exactly due");
        assert_eq!(idle_left(S(100), S(9000), 5, false), Some(Duration::ZERO), "past due");
        assert_eq!(idle_left(S(100), S(9000), 5, true), None, "a slideshow holds it off");
        assert_eq!(
            idle_left(S(100), S(100), 0, false),
            Some(Duration::ZERO),
            "a zero span is due at once"
        );
        assert_eq!(
            idle_left(S(500), S(100), 5, false),
            Some(S(300)),
            "a negative span: input just now"
        );
    }

    #[test]
    fn applies_only_encrypted() {
        let idle = AutoLock {
            idle_min: Some(5),
            on_sleep: false,
            on_screen_lock: false,
        };
        let sleep = AutoLock {
            idle_min: None,
            on_sleep: true,
            on_screen_lock: false,
        };
        assert!(applies(true, &idle));
        assert!(applies(true, &sleep));
        assert!(!applies(false, &idle), "a plain library has no key to drop");
        assert!(!applies(false, &sleep));
        assert!(!applies(true, &AutoLock::default()), "off by default");
    }

    #[test]
    fn unlock_sources_after_lock() {
        let start = unlock_sources(false);
        assert!(start.stored && start.typed && !start.presence_keychain);
        let after = unlock_sources(true);
        assert!(
            !after.stored,
            "MEZZOTINT_KEY, .env and the keychain entry the OS gives without asking are never read again after a lock"
        );
        assert!(after.typed);
        assert_eq!(after.presence_keychain, crate::unlock::available());
    }
}
