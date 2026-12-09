//! The panic key, pure: what it does, in order. The cover goes first, so nothing is drawn between the key and the
//! rest; `StillroomApp::panic` runs the steps.

use gpui_kit::actions;

actions!(privacy, [Panic]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Quick-hide's cover, up in the key's own update.
    Cover,
    /// A plugin call under way stops, its writes dropped (ADR 0023).
    StopPlugins,
    /// Revealed hidden galleries hide again.
    DropReveal,
    /// A picture Stillroom put on the clipboard leaves it.
    ClearClipboard,
    /// Every job that runs or waits is stopped (so an unlock doesn't start it again), and the Find read too.
    PauseDownloads,
    /// An encrypted library locks, as auto-lock locks it.
    Lock,
    Minimise,
}

/// The steps in order; `Lock` only for an encrypted library (a plain one has no key to drop).
#[must_use]
pub fn steps(encrypted: bool) -> &'static [Step] {
    use Step::{ClearClipboard, Cover, DropReveal, Lock, Minimise, PauseDownloads, StopPlugins};
    if encrypted {
        &[
            Cover,
            StopPlugins,
            DropReveal,
            ClearClipboard,
            PauseDownloads,
            Lock,
            Minimise,
        ]
    } else {
        &[Cover, StopPlugins, DropReveal, ClearClipboard, PauseDownloads, Minimise]
    }
}
