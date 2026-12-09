//! Hide from screen sharing (ADR 0019), macOS only: with the switch on, every window's sharing type is `None`, so
//! screen shares, recordings and screenshots show it black while the owner sees it as usual; `ReadOnly` (macOS's
//! default) with it off. Only safe objc2-app-kit calls. Linux has no way for an app to ask, so nothing happens there
//! and Settings doesn't draw the row.

/// Whether this system can keep the window out of screen sharing (Settings draws the row only here).
pub const AVAILABLE: bool = cfg!(target_os = "macos");

/// Every window of the app shared (false) or kept out of screen sharing (true). Called on the main thread (at each
/// open, with the library's setting, on the switch, and for each window opened, a new `NSWindow`); anywhere else it
/// does nothing.
pub fn apply(hide: bool) {
    #[cfg(feature = "test-support")]
    APPLIED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(hide);
    set(hide);
}

/// Tests: every value `apply` was given, in order (the test platform has no NSWindow to look at).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static APPLIED: std::sync::Mutex<Vec<bool>> = std::sync::Mutex::new(Vec::new());

#[cfg(target_os = "macos")]
fn set(hide: bool) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSWindowSharingType};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let kind = if hide {
        NSWindowSharingType::None
    } else {
        NSWindowSharingType::ReadOnly
    };
    for window in NSApplication::sharedApplication(mtm).windows().to_vec() {
        window.setSharingType(kind);
    }
}

/// Elsewhere there is nothing to ask.
#[cfg(not(target_os = "macos"))]
fn set(_hide: bool) {}
