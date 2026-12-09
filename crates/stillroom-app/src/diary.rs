//! The usage diary (M32, the plan's decision 12): what the owner of a dev build did, to find the steps that are slow,
//! undone or abandoned. Built only with the `diary` feature, which a release refuses (below), and recording only with
//! `STILLROOM_DIARY=1`. One JSON Lines file per day, 0600, outside the library (`dir_for`), never sent anywhere.
//!
//! What a line can hold is fixed by its type: every text field is a `&'static str` from the binary (a registry id,
//! a screen kind from `qa::screen_name`, a dialog kind, a source), the rest numbers about time and the session's undo
//! depth. No name, title, tag, address, search text, path or count of the library can reach it. Nothing is recorded
//! under quick-hide's cover, while locked or before a library opens.

// The diary is for the developer's own dev builds: a release can't carry it, whatever its flags.
#[cfg(all(feature = "diary", not(debug_assertions)))]
compile_error!("the `diary` feature is for dev builds only: a release build (or dist) never records a usage diary");

use gpui_kit::{AnyElement, App};
use std::path::{Path, PathBuf};

/// Where an action came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Key,
    Menu,
    Palette,
    /// A button, or anything else that dispatched it.
    Click,
}

impl Source {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Source::Key => "key",
            Source::Menu => "menu",
            Source::Palette => "palette",
            Source::Click => "click",
        }
    }
}

/// Whether the environment asks for a diary: `STILLROOM_DIARY=1` and nothing else.
#[must_use]
pub fn wanted(value: Option<&str>) -> bool {
    value == Some("1")
}

/// The diary's folder: `~/Library/Logs/Stillroom/diary` on macOS, else `$XDG_STATE_HOME/stillroom/diary` (or
/// `~/.local/state/stillroom/diary`). `None` without a home to put it in.
#[must_use]
pub fn dir_for(macos: bool, home: Option<&Path>, xdg_state: Option<&Path>) -> Option<PathBuf> {
    if macos {
        return home.map(|h| h.join("Library/Logs/Stillroom/diary"));
    }
    let state = match xdg_state.filter(|p| p.is_absolute()) {
        Some(s) => s.to_path_buf(),
        None => home?.join(".local/state"),
    };
    Some(state.join("stillroom/diary"))
}

/// Starts the diary when the build has it and `STILLROOM_DIARY=1`; otherwise nothing.
pub fn start(cx: &mut App) {
    #[cfg(feature = "diary")]
    {
        if !wanted(std::env::var("STILLROOM_DIARY").ok().as_deref()) {
            return;
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
        if let Some(dir) = dir_for(cfg!(target_os = "macos"), home.as_deref(), state.as_deref()) {
            imp::start_at(dir, cx);
        }
    }
    #[cfg(not(feature = "diary"))]
    let _ = cx;
}

#[cfg(any(feature = "diary", feature = "test-support"))]
pub use imp::start_at;

/// Whether a diary is recording (paused or not).
#[must_use]
pub fn on() -> bool {
    #[cfg(any(feature = "diary", feature = "test-support"))]
    return imp::on();
    #[cfg(not(any(feature = "diary", feature = "test-support")))]
    false
}

/// Pauses (the cover is up, the library locked or closed) or resumes recording.
pub fn set_paused(paused: bool) {
    #[cfg(any(feature = "diary", feature = "test-support"))]
    imp::set_paused(paused);
    #[cfg(not(any(feature = "diary", feature = "test-support")))]
    let _ = paused;
}

/// Each frame: whether recording pauses, the screen's kind and the dialog open, if any. A change is a line.
pub fn frame(paused: bool, screen: &'static str, dialog: Option<&'static str>) {
    #[cfg(any(feature = "diary", feature = "test-support"))]
    imp::frame(paused, screen, dialog);
    #[cfg(not(any(feature = "diary", feature = "test-support")))]
    let _ = (paused, screen, dialog);
}

/// The next registry action comes from `source` (the palette's and a menu's dispatch is deferred).
pub fn from(source: Source) {
    #[cfg(any(feature = "diary", feature = "test-support"))]
    imp::from(source);
    #[cfg(not(any(feature = "diary", feature = "test-support")))]
    let _ = source;
}

/// An edit asked for (`"edit"`), or an undo or redo, with the undo and redo depth after it.
pub fn edit(kind: &'static str, undo: usize, redo: usize) {
    #[cfg(any(feature = "diary", feature = "test-support"))]
    imp::edit(kind, undo, redo);
    #[cfg(not(any(feature = "diary", feature = "test-support")))]
    let _ = (kind, undo, redo);
}

/// The window's root, with the diary's ear on every registry action dispatched in it when one records.
#[must_use]
pub fn wrap(root: AnyElement) -> AnyElement {
    #[cfg(any(feature = "diary", feature = "test-support"))]
    if imp::on() {
        return gpui_kit::IntoElement::into_any_element(imp::Ear(root));
    }
    root
}

#[cfg(any(feature = "diary", feature = "test-support"))]
mod imp {
    use super::Source;
    use gpui_kit::{
        AnyElement, App, Bounds, DispatchPhase, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
        Pixels, Window,
    };
    use serde::Serialize;
    use std::any::TypeId;
    use std::cell::RefCell;
    use std::io::Write as _;
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::time::Instant;

    /// One line. Every text is `&'static str`: nothing read from the library can be one.
    #[derive(Serialize, Default)]
    pub(super) struct Line {
        /// Minutes since the diary started (not the wall clock).
        t: f64,
        /// Seconds since the line before.
        gap_s: f64,
        ev: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        screen: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dialog: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        acted: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        open_s: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        undo: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        redo: Option<usize>,
    }

    struct State {
        dir: PathBuf,
        started: Instant,
        last: Instant,
        paused: bool,
        screen: &'static str,
        /// The dialog open, when it opened and whether anything was done in it.
        dialog: Option<(&'static str, Instant, bool)>,
        source: Option<Source>,
        /// The key being handled is Esc: what it dispatches (Back, a close) isn't acting in a dialog.
        escape: bool,
    }

    thread_local! {
        static DIARY: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn round(x: f64, places: i32) -> f64 {
        let k = 10f64.powi(places);
        (x * k).round() / k
    }

    impl State {
        fn write(&mut self, mut line: Line) {
            let now = Instant::now();
            line.t = round(now.duration_since(self.started).as_secs_f64() / 60.0, 3);
            line.gap_s = round(now.duration_since(self.last).as_secs_f64(), 2);
            self.last = now;
            let Ok(mut text) = serde_json::to_string(&line) else {
                return;
            };
            text.push('\n');
            let day = jiff::ZonedDateTime::now().date();
            let path = self.dir.join(format!("{day}.jsonl"));
            let mut open = std::fs::OpenOptions::new();
            open.create(true).append(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
            // a dev tool: a diary that can't be written is simply not kept
            if let Ok(mut f) = open.open(path) {
                let _ = f.write_all(text.as_bytes());
            }
        }
    }

    fn with(f: impl FnOnce(&mut State)) {
        DIARY.with_borrow_mut(|d| {
            if let Some(s) = d.as_mut()
                && !s.paused
            {
                f(s);
            }
        });
    }

    /// Starts recording into `dir` (made 0700 if missing). The keyboard is heard from here on: the interceptor marks
    /// what a key dispatches, the observer notes Esc.
    pub fn start_at(dir: PathBuf, cx: &mut App) {
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        #[cfg(unix)]
        let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let now = Instant::now();
        DIARY.with_borrow_mut(|d| {
            *d = Some(State {
                dir,
                started: now,
                last: now,
                // until the first frame says a library is open
                paused: true,
                screen: "",
                dialog: None,
                source: None,
                escape: false,
            });
        });
        cx.intercept_keystrokes(|e, _, _| {
            from(Source::Key);
            let escape = e.keystroke.key == "escape";
            DIARY.with_borrow_mut(|d| {
                if let Some(s) = d.as_mut() {
                    s.escape = escape;
                }
            });
        })
        .detach();
        cx.observe_keystrokes(|e, _, _| {
            DIARY.with_borrow_mut(|d| {
                if let Some(s) = d.as_mut() {
                    s.escape = false;
                    if s.source == Some(Source::Key) {
                        s.source = None;
                    }
                }
            });
            if e.keystroke.key == "escape" {
                with(|s| {
                    let screen = Some(s.screen);
                    s.write(Line {
                        ev: "escape",
                        screen,
                        dialog: s.dialog.map(|d| d.0),
                        ..Line::default()
                    });
                });
            }
        })
        .detach();
    }

    pub fn on() -> bool {
        DIARY.with_borrow(Option::is_some)
    }

    pub fn set_paused(paused: bool) {
        DIARY.with_borrow_mut(|d| {
            if let Some(s) = d.as_mut() {
                s.paused = paused;
                if paused {
                    // what was on screen is drawn again after the cover or the lock: a fresh line then
                    s.screen = "";
                    s.dialog = None;
                    s.source = None;
                }
            }
        });
    }

    pub fn frame(paused: bool, screen: &'static str, dialog: Option<&'static str>) {
        set_paused(paused);
        with(|s| {
            if s.screen != screen {
                s.screen = screen;
                s.write(Line {
                    ev: "screen",
                    screen: Some(screen),
                    ..Line::default()
                });
            }
            let open = s.dialog.map(|d| d.0);
            if open != dialog {
                if let Some((kind, since, acted)) = s.dialog.take() {
                    let open_s = round(since.elapsed().as_secs_f64(), 2);
                    s.write(Line {
                        ev: "dialog-close",
                        dialog: Some(kind),
                        acted: Some(acted),
                        open_s: Some(open_s),
                        screen: Some(screen),
                        ..Line::default()
                    });
                }
                if let Some(kind) = dialog {
                    s.dialog = Some((kind, Instant::now(), false));
                    s.write(Line {
                        ev: "dialog-open",
                        dialog: Some(kind),
                        screen: Some(screen),
                        ..Line::default()
                    });
                }
            }
        });
    }

    pub fn from(source: Source) {
        DIARY.with_borrow_mut(|d| {
            if let Some(s) = d.as_mut() {
                s.source = Some(source);
            }
        });
    }

    pub fn edit(kind: &'static str, undo: usize, redo: usize) {
        with(|s| {
            if let Some(d) = s.dialog.as_mut() {
                d.2 = true;
            }
            let screen = Some(s.screen);
            s.write(Line {
                ev: kind,
                screen,
                undo: Some(undo),
                redo: Some(redo),
                ..Line::default()
            });
        });
    }

    fn action(id: &'static str) {
        with(|s| {
            let from = s.source.take().unwrap_or(Source::Click);
            if let Some(d) = s.dialog.as_mut()
                && !s.escape
            {
                d.2 = true;
            }
            let screen = Some(s.screen);
            s.write(Line {
                ev: "action",
                id: Some(id),
                from: Some(from.name()),
                screen,
                dialog: s.dialog.map(|d| d.0),
                ..Line::default()
            });
        });
    }

    /// Each registry action's type, with the first id that names it.
    fn types() -> &'static [(TypeId, &'static str)] {
        static TYPES: OnceLock<Vec<(TypeId, &'static str)>> = OnceLock::new();
        TYPES.get_or_init(|| {
            let mut v: Vec<(TypeId, &'static str)> = Vec::new();
            for def in crate::actions::ACTIONS {
                let t = (def.make)().as_any().type_id();
                if !v.iter().any(|(seen, _)| *seen == t) {
                    v.push((t, def.id));
                }
            }
            v
        })
    }

    /// The root wrapped: its paint puts a capture listener for every registry action on the root's own dispatch node,
    /// an ancestor of whatever has the keyboard, so every dispatch in the window passes it first. It only listens.
    pub struct Ear(pub AnyElement);

    impl Element for Ear {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            window: &mut Window,
            cx: &mut App,
        ) -> (LayoutId, ()) {
            (self.0.request_layout(window, cx), ())
        }

        fn prepaint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            (): &mut (),
            window: &mut Window,
            cx: &mut App,
        ) {
            self.0.prepaint(window, cx);
        }

        fn paint(
            &mut self,
            _: Option<&GlobalElementId>,
            _: Option<&InspectorElementId>,
            _: Bounds<Pixels>,
            (): &mut (),
            (): &mut (),
            window: &mut Window,
            cx: &mut App,
        ) {
            for &(t, id) in types() {
                window.on_action(t, move |_, phase, _, _| {
                    if phase == DispatchPhase::Capture {
                        action(id);
                    }
                });
            }
            self.0.paint(window, cx);
        }
    }
}
