//! The walkthrough driver's questions (M32 Task 13, `tools/qa/walk.py`), answered over the single-instance socket so
//! its scripts name controls and never coordinates. Only in `test-support` builds (a dist build has no
//! `test-support`: `qa_socket_absent_in_release`), and only after `enable` (`STILLROOM_QA_SOCKET` set at start):
//!
//! - `where <id>`: `x y w h` of a control drawn in the last frame, in window pixels, else `none`. The id is the
//!   registry's (`qa::note`; a menu row is `menu:<label>`), else an observed element's own id (`gallery-card-0`),
//!   else `label:<accessible name>`.
//! - `screen`: the screen the last frame drew (`qa::screen_name`).
//! - `controls`: the registry's ids drawn in the last frame, one per line.
//!
//! The UI thread copies the frame into a shared table once per frame tick (`watch`); the socket's thread reads it, so
//! a question never waits on the window.

use super::controls::{Kind, noted};
use gpui_kit::{App, Window};
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);
static WATCHING: AtomicBool = AtomicBool::new(false);
static PLACED: Mutex<Placed> = Mutex::new(Placed {
    screen: "",
    entries: Vec::new(),
});

struct Placed {
    screen: &'static str,
    entries: Vec<Entry>,
}

struct Entry {
    id: String,
    label: Option<String>,
    bounds: [f32; 4],
    /// Noted in the registry (else only observed).
    noted: bool,
}

/// Turns the questions on (or off again, for a test). Off, every message is an ordinary hand-off.
pub fn enable(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

#[must_use]
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Called as the root renders: starts the per-tick copy once, while the questions are on.
pub fn watch(window: &Window) {
    if on() && !WATCHING.swap(true, Ordering::Relaxed) {
        window.on_next_frame(tick);
    }
}

fn tick(window: &mut Window, _: &mut App) {
    publish(window);
    window.on_next_frame(tick);
}

/// Copies the last frame's noted controls and observed elements into the table the socket reads.
pub fn publish(window: &Window) {
    let (screen, entries) = placed(window);
    if let Ok(mut p) = PLACED.lock() {
        *p = Placed { screen, entries };
    }
}

/// `where <id>` asked of `window`'s last frame directly, with no socket and no shared table: the click budgets'
/// harness driver (M32 Task 14) finds controls exactly as the real window's driver does. `x y w h`.
#[must_use]
pub fn where_in(window: &Window, id: &str) -> Option<[f32; 4]> {
    let (_, entries) = placed(window);
    locate(&entries, id).map(|e| e.bounds)
}

/// The screen and the controls of `window`'s last frame.
fn placed(window: &Window) -> (&'static str, Vec<Entry>) {
    let drawn = gpui_kit::base::test_support::snapshots(window);
    let mut entries = Vec::new();
    let mut screen = "";
    for c in noted() {
        screen = c.screen;
        let hit = if c.kind == Kind::MenuItem {
            drawn.iter().find(|e| e.label() == c.label.as_deref())
        } else {
            drawn.iter().find(|e| e.path().last() == Some(&c.id))
        };
        let bounds = c.bounds.or(hit
            .filter(|e| e.visible())
            .map(gpui_kit::base::test_support::ElementSnapshot::bounds));
        if let Some(b) = bounds {
            entries.push(Entry {
                id: c.id.to_string(),
                label: c.label.or_else(|| hit.and_then(|e| e.label()).map(str::to_string)),
                bounds: [
                    b.origin.x.into(),
                    b.origin.y.into(),
                    b.size.width.into(),
                    b.size.height.into(),
                ],
                noted: true,
            });
        }
    }
    for e in drawn.iter().filter(|e| e.visible()) {
        let Some(id) = e.path().last() else { continue };
        let b = e.bounds();
        entries.push(Entry {
            id: id.to_string(),
            label: e.label().map(str::to_string),
            bounds: [
                b.origin.x.into(),
                b.origin.y.into(),
                b.size.width.into(),
                b.size.height.into(),
            ],
            noted: false,
        });
    }
    (screen, entries)
}

/// The answer to a QA question, or `None` when the message isn't one (or the questions are off): it is then an
/// ordinary hand-off.
#[must_use]
pub fn answer(args: &[String]) -> Option<String> {
    if !on() {
        return None;
    }
    let placed = PLACED.lock().ok()?;
    match args {
        [cmd, id] if cmd == "where" => Some(match locate(&placed.entries, id) {
            Some(e) => format!("{} {} {} {}\n", e.bounds[0], e.bounds[1], e.bounds[2], e.bounds[3]),
            None => "none\n".into(),
        }),
        [cmd] if cmd == "screen" => Some(format!("{}\n", placed.screen)),
        [cmd] if cmd == "controls" => {
            let mut out = String::new();
            for e in placed.entries.iter().filter(|e| e.noted) {
                let _ = writeln!(out, "{}\t{}", e.id, e.label.as_deref().unwrap_or(""));
            }
            Some(out)
        }
        _ => None,
    }
}

fn locate<'a>(entries: &'a [Entry], id: &str) -> Option<&'a Entry> {
    let sized = |e: &&Entry| e.bounds[2] > 0. && e.bounds[3] > 0.;
    if let Some(label) = id.strip_prefix("label:") {
        entries.iter().filter(sized).find(|e| e.label.as_deref() == Some(label))
    } else {
        let menu = id.strip_prefix("menu:");
        entries
            .iter()
            .filter(sized)
            .find(|e| e.noted && (e.id == id || menu.is_some() && e.label.as_deref() == menu))
            .or_else(|| entries.iter().filter(sized).find(|e| !e.noted && e.id == id))
    }
}
