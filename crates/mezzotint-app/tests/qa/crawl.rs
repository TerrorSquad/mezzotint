//! The crawler (M32 decision 1, Task 6): every screen and dialog from a route table, every noted control clicked and
//! every registry action that applies run there, each checked the same way: no panic, frames still draw, Esc (up to
//! three presses) or the overlay's close button brings back the same `Place`, and a library change undoes (the
//! files digested before and after, `qa::walk::tree_digest`).
//!
//! A failure names the route, the control or action, and the steps from a fresh window; a panic prints the steps
//! taken so far (`Trail`). Each test crawls one group of routes so a failure localises.

use super::{clickable, controls, frames, still_redrawing};
use crate::common::{env, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Entity, Modifiers, Role, TestAppContext, VisualTestContext};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::customise::SidebarPrefs;
use mezzotint_app::looks_view::{Asked, LookResults};
use mezzotint_app::pictures::PlaySource;
use mezzotint_app::qa::walk::{self, Entry, Place};
use mezzotint_app::qa::{Control, Kind};
use mezzotint_core::collections::Collection;
use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::looks::model::{FILES_FOR_TESTS, ModelFile};
use mezzotint_core::rules::{Action, Rule, When};
use mezzotint_core::smart::{Match, SmartFolder};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// Registry actions the crawler never runs, each with its reason. Every other action that applies on a route is run.
pub(super) const NEVER_RUN: &[(&str, &str)] = &[
    (
        "app.quit",
        "ends the test process's app; quitting has its own tests (privacy.rs, lock.rs)",
    ),
    (
        "app.panic",
        "minimises and locks by design, nothing to unwind with Esc; its steps are tested in panic.rs",
    ),
    (
        "app.quick_hide",
        "the cover stays until the same key, not Esc (by design); tested in privacy.rs",
    ),
    (
        "app.lock",
        "a lock is a full close by design (ADR 0008); tested in lock.rs and onboarding.rs",
    ),
    ("edit.undo", "the crawler's own tool for checking every change"),
    (
        "edit.redo",
        "only after an undo; the crawler's undo check covers the pair",
    ),
];

/// Registry actions and controls whose library change has no undo, by design, each with its reason (M32 decision
/// 1's `UNDO_EXEMPT`). Matched against the action id, or the control's id.
pub(super) const UNDO_EXEMPT: &[(&str, &str)] = &[
    (
        "pictures.mark_seen",
        "seen marks are history (ADR 0017), not an Edit; Settings' Clear what I've seen is the way back",
    ),
    (
        "new-mark-seen",
        "New pictures' Mark all as seen button, as pictures.mark_seen",
    ),
    (
        "Watch this folder",
        "the Find screen's Watch this folder makes a subscription, the engine's record (ADR 0009): the Watching \
         section removes it with its own Undo",
    ),
    (
        "library.reveal_hidden",
        "a reveal is memory only; any write is the marks file read back",
    ),
    (
        "delete-now-confirm",
        "Delete now and Empty the Trash delete for good after their own confirmation (ADR 0029): nothing to undo",
    ),
    (
        "duplicates.undo_choice",
        "Undo this choice is itself the way back: it clears a pair's mark, which isn't an Edit (ADR 0015)",
    ),
    (
        "duplicate-undo-choice",
        "Undo this choice's button, as duplicates.undo_choice",
    ),
    (
        "site-delete-confirm",
        "Delete on the owner's own definition takes its file for good after asking in its row; it isn't library data",
    ),
    (
        "site-health-clear",
        "Clear forgets how the sites' downloads went, a record the next downloads make again",
    ),
    (
        "rebuild-turn-off",
        "Turn off forgets the rebuild folder and passphrase, a setting set again the same way; the files stay",
    ),
    (
        "fetched-confirm",
        "Forget clears the download archive after asking in its row, and says it can't be undone (ADR 0009)",
    ),
    (
        "looks-remove-model",
        "Remove the model takes a downloaded public file; the same page downloads it again",
    ),
    ("faces-remove-models", "Remove the models, as looks-remove-model"),
    (
        "gallery.repair",
        "Repair queues a download of what is missing (a job file, the engine's own record); a download is not an \
         edit (ADR 0009)",
    ),
    (
        "editor-save",
        "the definition editor's Save writes the owner's own `sites/<id>.toml`, as a text editor saves a file \
         (ADR 0018); it is changed again in the editor or removed in Sites, not undone",
    ),
    ("editor.save", "the definition editor's Save by its key, as editor-save"),
    (
        "editor-replace",
        "Replace is Save over a definition file already there, after the owner confirmed it (ADR 0018), as \
         editor-save",
    ),
    (
        "app.start_over",
        "Start over can't be undone, and its dialog says so before the typed phrase (ADR 0028); the crawler only \
         opens and cancels it",
    ),
    (
        "sign-in-confirm-",
        "Forget takes a site's cookies out of the engine's jar after asking in its row: the jar isn't a library file an \
         edit writes, and an undo would keep the cookies' values on the undo stack",
    ),
    (
        "sign-ins-expired-confirm",
        "Forget all expired takes expired cookies out of the engine's jar after asking in its row, as Forget does: \
         not a library file an edit writes, and nothing a person would want back",
    ),
    (
        "find-download",
        "the Find screen's Download queues the ticked galleries: a download is the engine's record, not an edit \
         (ADR 0009), and the jobs list has its own Remove",
    ),
    (
        "find-as-found",
        "Download as found queues what the reads tick, as find-download does: the engine's records, not an edit",
    ),
    (
        "log.clear",
        "Clear log removes the engine's diagnostic steps, not library content; downloads stay",
    ),
    (
        "downloads.clear_finished",
        "finished jobs are the engine's records, not library content; nothing to restore",
    ),
];

/// Steps that add a picture to a gallery: their undo sets the picture aside, never deletes it (ADR 0013), so its
/// `.deleted` file, the gallery's `deleted.json` and its `gallery.json` entry stay after the undo.
pub(super) const ADDS_A_PICTURE: &[(&str, &str)] = &[(
    "upscale-confirm",
    "Upscale adds a copy beside the original (ADR 0033); Undo sets the copy aside",
)];

/// A line `walk::digest_diff` writes for a picture set aside by an undo (`ADDS_A_PICTURE`).
fn set_aside_by_undo(line: &str) -> bool {
    let gallery_file = |l: &str, name: &str| l.starts_with("images/") && l.ends_with(name);
    match line.split_once(' ') {
        Some(("+", l)) => l.ends_with(".deleted") || gallery_file(l, "/deleted.json"),
        Some(("~", l)) => gallery_file(l, "/deleted.json") || gallery_file(l, "/gallery.json"),
        _ => false,
    }
}

/// What an undo may leave behind: an undone new gallery (a split, Move to new gallery) goes to the Trash, never
/// deleted (ADR 0013: the 30-day purge is the one deletion).
pub(super) const TRASHED_BY_UNDO: &str = "+ images/.trash/";

/// `path` with a Trash folder named by its gallery alone: an undone restore trashes the gallery again under a new
/// time (`<ms>-<name>`), so the same entry comes back with another name.
pub(super) fn trash_free(path: &str) -> String {
    match path.strip_prefix("images/.trash/") {
        Some(rest) => {
            let rest = rest.split_once('-').map_or(rest, |(_, r)| r);
            format!("images/.trash/{rest}")
        }
        None => path.to_string(),
    }
}

/// A digest by `trash_free` paths.
pub(super) fn trash_free_digest(d: Vec<walk::Entry>) -> Vec<walk::Entry> {
    let mut d: Vec<walk::Entry> = d.into_iter().map(|(p, l, h)| (trash_free(&p), l, h)).collect();
    d.sort();
    d
}

/// Controls the crawler never clicks, each with its reason.
pub(super) const NEVER_CLICK: &[(&str, &str)] = &[
    ("nav-quit", "the same as app.quit"),
    (
        "start-over-confirm",
        "Start over removes the library's own files and has no undo (ADR 0028); it waits for a typed phrase the \
         crawler and the monkey never type, and tests/start_over.rs confirms it",
    ),
    (
        "convert-start",
        "I saved it starts Encrypt's or Rotate's conversion, which closes the library for its whole run (ADR 0016); \
         it is reached only with a passphrase typed twice, which the crawler and the monkey never type, and \
         tests/convert.rs starts it",
    ),
    (
        "convert-skip-start",
        "Start without it: the same conversion as I saved it, after Skip's warning (tests/convert.rs)",
    ),
    (
        "delete-now-confirm",
        "Delete deletes Trash entries for good with no undo (ADR 0029); the crawler only opens and cancels the \
         dialog, the monkey never confirms it, and tests/trash.rs confirms it",
    ),
];

/// A switch to flip back: an action to run, or a control to click again.
enum Back {
    Run(&'static str),
    Click(String),
}

/// Actions that switch something on and off (or a pair that undo each other): the crawler switches back after the
/// checks, since Esc doesn't and shouldn't (Safe mode, a reveal, Starred only, the details panel).
pub(super) const SWITCHES: &[(&str, &str)] = &[
    ("app.toggle_blur", "app.toggle_blur"),
    ("app.toggle_sidebar", "app.toggle_sidebar"),
    ("app.zoom_in", "app.zoom_out"),
    ("app.zoom_out", "app.zoom_in"),
    ("pictures.starred_only", "pictures.starred_only"),
    ("viewer.details", "viewer.details"),
    ("viewer.fullscreen", "viewer.fullscreen"),
    ("viewer.sidebar", "viewer.sidebar"),
    ("viewer.play_pause", "viewer.play_pause"),
    ("viewer.toggle_loop", "viewer.toggle_loop"),
    ("viewer.toggle_shuffle", "viewer.toggle_shuffle"),
    ("viewer.anim_toggle", "viewer.anim_toggle"),
    ("library.reveal_hidden", "library.reveal_hidden"),
    ("library.safe_mode", "library.safe_mode"),
    ("app.pause_everything", "app.pause_everything"),
    ("app.hide_from_sharing", "app.hide_from_sharing"),
    ("rules.toggle", "rules.toggle"),
    ("plugins.toggle", "plugins.toggle"),
];

/// Steps whose job is to change the picks (pick all): Esc then leaves picking, as it should, so the place is
/// compared without the picks.
const CHANGES_PICKS: &[(&str, &str)] = &[
    ("select-all", "picks every gallery or picture shown"),
    ("gallery-card", "a click while picking picks the card (or unpicks it)"),
    ("picture-tile", "a click while picking picks the tile (or unpicks it)"),
    ("pictures.select_all", "picks every picture shown"),
    ("galleries.select_all", "picks every gallery shown"),
    ("trash-tick", "a tick box ticks its Trash entry, or unticks it"),
    (
        "trash-select-all",
        "ticks everything the Trash lists, or nothing when all were",
    ),
    (
        "trash.select_all",
        "ticks everything the Trash lists, or nothing when all were",
    ),
];

thread_local! {
    /// Key needed as the window first showed it: its route goes back to it.
    static KEY_SCREEN: RefCell<Option<Screen>> = const { RefCell::new(None) };
    /// The steps taken since the window opened: printed when a step panics.
    static TRAIL: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Prints the trail when the crawl panics, so the failing step and how to get there are in the output.
pub(super) struct Trail;

impl Drop for Trail {
    fn drop(&mut self) {
        if std::thread::panicking() {
            TRAIL.with_borrow(|t| {
                eprintln!("crawler: panicked; steps from a fresh window:\n  {}", t.join("\n  "));
            });
        }
    }
}

pub(super) fn trail(step: impl Into<String>) {
    TRAIL.with_borrow_mut(|t| t.push(step.into()));
}

/// Forgets the steps so far: a panic then prints only those after.
pub(super) fn trail_forget() {
    TRAIL.with_borrow_mut(Vec::clear);
}

/// The library the crawler walks: three galleries (alpha holds two near-copy pairs for Duplicates), a fourth in
/// the Trash, a collection, a smart folder and a rule.
/// The crawl fixture's galleries.
const GALLERIES: &[(&str, usize)] = &[("alpha", 4), ("beta", 2), ("gamma", 1), ("delta", 1)];

/// An encrypted fixture has a passphrase too (ADR 0016, amended 2026-12-22: passphrase first), so Key needed's
/// **Use the recovery key** and Security's **Show the recovery key…** are drawn and crawled. Wrapped cheaply: the
/// crawl never types it.
fn fixture(dir: &Path, key: Option<&str>) -> PathBuf {
    let data = fixture_of(dir, key, GALLERIES);
    if let Some(k) = key {
        let fast = mezzotint_core::passphrase::Params { m_kib: 64, t: 1, p: 1 };
        mezzotint_core::passphrase::set(&data, &Key::parse(k).unwrap(), "a crawl passphrase", fast).unwrap();
    }
    data
}

fn fixture_of(dir: &Path, key: Option<&str>, galleries: &[(&str, usize)]) -> PathBuf {
    library_painted(dir, key, galleries, &|i, rgb| {
        image::RgbImage::from_fn(64 + u32::try_from(i % 2).unwrap() * 16, 48, |x, y| {
            let s = u8::try_from((i / 2) % 4).unwrap();
            let v = u8::try_from((x * 3 + y * (5 + u32::from(s))) % 256).unwrap();
            image::Rgb([v, rgb[1] ^ v, rgb[2]])
        })
    })
}

/// A window on the fixture, its made state written through edits (before the crawl's first digest).
pub(super) struct World<'a> {
    pub(super) view: Entity<MezzotintApp>,
    pub(super) cx: &'a mut VisualTestContext,
    pub(super) data: PathBuf,
    pub(super) key: Option<Key>,
    pub(super) report: Report,
    /// The step before this one: a failure can depend on what it left behind (focus, a sub-view's state).
    last: String,
    /// The sidebar's controls and the actions that apply everywhere, once crawled: the same on every route.
    done: BTreeSet<String>,
    /// How to switch a switch back (a toggle, Zoom in): run after the step's checks when it left the library alone
    /// (one that changed it was undone instead).
    back: Option<Back>,
    /// The galleries shown after the made state, by name: the grid is let go on other screens.
    pub(super) names: Vec<String>,
    /// On a dialog's route: the place under it. A control that closes the dialog and lands there did its job.
    under: Option<Place>,
}

#[derive(Default)]
pub(super) struct Report {
    failures: Vec<String>,
    clicked: usize,
    ran: usize,
    routes: BTreeSet<String>,
    screens: BTreeSet<&'static str>,
    pub(super) out_of_view: usize,
    slowest: (Duration, String),
}

pub(super) fn open_world<'a>(cx: &'a mut TestAppContext, dir: &Path, key: Option<&str>) -> World<'a> {
    open_world_of(cx, dir, key, GALLERIES)
}

/// `open_world` on a library of `galleries` (none: the empty library a first start makes).
fn open_world_of<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
    key: Option<&str>,
    galleries: &[(&str, usize)],
) -> World<'a> {
    let data = fixture_of(dir, key, galleries);
    open_world_at(cx, dir, data, key, !galleries.is_empty())
}

/// A window on the library at `data` (the crawl fixture, or a big library a soak walks: `MEZZOTINT_MONKEY_DATA`),
/// home and config under `dir`; `made` writes the fixture's made state through edits.
pub(super) fn open_world_at<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
    data: PathBuf,
    key: Option<&str>,
    made: bool,
) -> World<'a> {
    // Settings' Download for Search by look fetches the CLIP model from the pinned addresses on the internet: a
    // click here asks a loopback address instead, which the private-network guard refuses, so no test leaves the
    // machine (found by the monkey, seed 3016, which fetched part of the real model)
    *FILES_FOR_TESTS.write().unwrap() = Some(&[ModelFile {
        name: "model.onnx",
        url: "http://127.0.0.1:9/model.onnx",
        bytes: 1,
        sha256: "0000000000000000000000000000000000000000000000000000000000000000",
    }]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap().to_string())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k.to_string()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (view, cx) = start(cx, env(dir, &vars));
    view.update(cx, |a, _| a.prefs.welcomed = true);
    // Linux's ☰ menu whatever the system (`QaKnobs::menu_button`), so a Mac walks the window CI walks: on macOS the
    // menu bar holds what the ☰ offers (Import from…, Open a rebuild file…), which the test platform doesn't draw
    cx.update(|_, cx| {
        let mut knobs = cx
            .try_global::<mezzotint_app::thumbs::QaKnobs>()
            .cloned()
            .unwrap_or_default();
        knobs.menu_button = Some(true);
        cx.set_global(knobs);
    });
    // the test platform's window starts inactive; the owner's is active, and some fields act only then
    cx.update(|window, _| window.activate_window());
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    TRAIL.with_borrow_mut(|t| {
        t.clear();
        t.push(format!(
            "open the crawl fixture ({})",
            if key.is_some() { "encrypted" } else { "plain" }
        ));
    });
    let mut w = World {
        view,
        cx,
        data,
        key: key.map(|k| Key::parse(k).unwrap()),
        report: Report::default(),
        last: String::new(),
        done: BTreeSet::new(),
        under: None,
        back: None,
        names: Vec::new(),
    };
    // an empty library has nothing to trash or collect: it stays as a first start leaves it
    if made {
        w.make_state();
    }
    w.names = w.galleries();
    w
}

impl World<'_> {
    pub(super) fn galleries(&mut self) -> Vec<String> {
        let mut names = self.view.read_with(self.cx, |a, cx| {
            a.galleries
                .as_ref()
                .map_or_default(|g| g.read(cx).list.iter().map(|s| s.name.clone()).collect::<Vec<_>>())
        });
        // by name, so a changed sort doesn't move the route's gallery
        names.sort();
        names
    }

    /// The fixture's made state: delta in the Trash, a collection, a smart folder, a rule.
    fn make_state(&mut self) {
        let names = self.galleries();
        let delta = names.last().unwrap().clone();
        let edit = Edit::Batch(vec![
            Edit::TrashGalleries(vec![delta]),
            Edit::Collections(vec![Collection {
                id: "trips000".into(),
                name: "Trips".into(),
                galleries: names[..2].to_vec(),
            }]),
            Edit::SmartFolders(vec![SmartFolder {
                id: "smart000".into(),
                name: "Small".into(),
                matches: Match::All,
                query: "pictures:<3".into(),
                place: mezzotint_core::smart::Place::Galleries,
            }]),
            Edit::Rules(vec![Rule {
                id: "rule0000".into(),
                name: "Arrivals".into(),
                on: false,
                when: vec![When::Added],
                matches: String::new(),
                match_all: true,
                actions: vec![Action::Tag(vec!["new".into()])],
                created: 1,
            }]),
        ]);
        self.view.update(self.cx, |a, cx| a.apply_edit(edit, cx));
        frames(self.cx);
        trail("make the fixture's state (delta trashed, a collection, a smart folder, a rule)");
    }

    pub(super) fn place(&mut self) -> Place {
        let mut p = self.view.read_with(self.cx, walk::place);
        let menu = self.cx.update(|window, cx| {
            window.render_frame(cx);
            !window.find_all_by_role(Role::MenuItem).is_empty()
        });
        if menu {
            p.overlays.push("menu");
        }
        p
    }

    /// The library's files, once the download engine has finished what a step sent it: a queued download (Find's
    /// Download, Repair) runs on the engine's own threads and saves its job file as it ends, which on a busy machine
    /// came after the step's own digest and was blamed on the next step.
    pub(super) fn digest(&self) -> Vec<Entry> {
        if let Some(dl) = self.view.read_with(self.cx, |a, _| a.downloads.clone()) {
            // bounded: a step that leaves work running for longer is still checked, its writes then the next step's
            let _ = dl.wait_idle(Duration::from_secs(10));
        }
        walk::tree_digest(&self.data, self.key.as_ref())
    }

    pub(super) fn go(&mut self, screen: Screen) {
        trail(format!("go {screen:?}"));
        self.view.update(self.cx, |a, cx| a.go(screen, cx));
        frames(self.cx);
    }

    pub(super) fn press(&mut self, keys: &str) {
        trail(format!("press {keys}"));
        self.cx.simulate_keystrokes(keys);
        frames(self.cx);
    }

    /// Answers any platform prompt a step opened (a folder picker, a save picker, an alert) with Cancel.
    pub(super) fn answer_prompts(&mut self) -> bool {
        let mut any = false;
        for _ in 0..4 {
            if self.cx.did_prompt_for_paths() {
                trail("cancel the folder picker");
                self.cx.simulate_path_prompt_response(|_| None);
            } else if self.cx.did_prompt_for_new_path() {
                trail("cancel the save picker");
                self.cx.simulate_new_path_selection(|_| None);
            } else if self.cx.has_pending_prompt() {
                trail("answer the alert Cancel");
                self.cx.simulate_prompt_answer("Cancel");
            } else {
                break;
            }
            any = true;
            frames(self.cx);
        }
        any
    }

    /// Esc until nothing is over the screen and nothing picked, then the route's own steps.
    pub(super) fn enter(&mut self, route: &Route) {
        trail(format!("-- route {}", route.name));
        for _ in 0..4 {
            let p = self.place();
            if p.overlays.is_empty() && p.selection.is_empty() {
                break;
            }
            self.press("escape");
        }
        // a pass with a mark holds every move elsewhere behind its card (M47 D1): it goes unwritten first
        let viewer = self.view.read_with(self.cx, |a, _| a.viewer.clone());
        if let Some(v) = viewer
            && v.read_with(self.cx, |v, _| v.pass.is_some())
        {
            trail("forget the pass");
            v.update(self.cx, mezzotint_app::viewer::Viewer::pass_forget);
            frames(self.cx);
        }
        // every route but `folded` stands with the sidebar out, whatever a step before it folded away
        self.view.update(self.cx, |a, cx| {
            if a.prefs.sidebar.folded {
                let out = SidebarPrefs {
                    folded: false,
                    ..a.prefs.sidebar.clone()
                };
                a.set_sidebar(out, cx);
            }
        });
        // and with Galleries' search empty: the grid lives across screens, and a step before (Home's Show all puts
        // `unseen` in it) would leave a route's picked gallery filtered out once a step marks it seen
        let grid = self.view.read_with(self.cx, |a, _| a.galleries.clone());
        if let Some(grid) = grid
            && grid.read_with(self.cx, |g, cx| !g.search.read(cx).value().is_empty())
        {
            trail("empty the Galleries search");
            self.cx
                .update(|window, cx| grid.update(cx, |g, cx| g.clear_search(window, cx)));
            frames(self.cx);
        }
        (route.enter)(self);
        self.answer_prompts();
    }

    /// Runs one step (a click or an action) from the route's `base`, and checks it.
    #[allow(clippy::too_many_lines)] // one step's checks in the order decision 1 lists them
    fn step(&mut self, route: &Route, base: &Place, what: &str, run: &mut dyn FnMut(&mut World) -> bool) {
        self.back = None;
        let before = self.digest();
        let top = self.undo_top();
        let mark = TRAIL.with_borrow(Vec::len);
        let started = Instant::now();
        if !run(self) {
            return;
        }
        frames(self.cx);
        self.answer_prompts();
        let took = started.elapsed();
        if took > self.report.slowest.0 {
            self.report.slowest = (took, format!("{}: {what}", route.name));
        }
        let mut problems = Vec::new();
        // the frame still draws, and in time (a step's own frames, not the work it sent off the UI thread)
        if took > HUNG_FRAME {
            problems.push(format!("took {took:?} to settle"));
        } else if still_redrawing(self.cx) {
            problems.push("still redrawing after its frames".into());
        }
        let after = self.place();
        self.report.screens.insert(after.screen);
        // a step whose job is to go elsewhere, or to close what is open (Close, Done, Cancel, a confirm): it
        // lands with less open and nothing new
        let navigated = (after.screen != base.screen && after.overlays.iter().all(|o| *o == "viewer"))
            || self.under.as_ref() == Some(&after)
            || closed(base, &after);
        if !navigated {
            let mut presses = 0;
            let mut now = after.clone();
            while now != *base && presses < 3 {
                self.press("escape");
                presses += 1;
                now = self.place();
            }
            if now != *base && self.close_button() {
                now = self.place();
            }
            let picks_changed = CHANGES_PICKS.iter().any(|(id, _)| what.contains(id))
                && now.screen == base.screen
                && now.overlays == base.overlays;
            // a dialog's choice that opens the next dialog (Export to… › A folder… opens Export): Esc closes that and
            // lands under both, where the dialog's route began
            let under = self.under.as_ref() == Some(&now);
            let left = now.screen != base.screen && now.overlays.is_empty();
            if now != *base && !(picks_changed || under || left) {
                problems.push(format!(
                    "Esc (3 presses) and the close button didn't come back: before {base:?}, after the step \
                     {after:?}, after Esc {now:?}"
                ));
            }
        }
        let changed = self.digest();
        if let Some(back) = self.back.take()
            && changed == before
        {
            match back {
                Back::Run(id) => {
                    trail(format!("run {id} (switch back)"));
                    self.cx.update(|window, cx| actions::run(id, window, cx));
                }
                Back::Click(id) => {
                    if let Some(c) = everything(self.cx).into_iter().find(|c| show(c) == id) {
                        trail("(switch back)");
                        self.click(&c);
                    }
                }
            }
            frames(self.cx);
        }
        if changed != before {
            let exempt = UNDO_EXEMPT.iter().any(|(id, _)| what.contains(id));
            // an undo only when the step recorded one: else Undo would take back an earlier, unrelated edit
            let recorded = self.undo_top() != top
                || self
                    .view
                    .read_with(self.cx, |a, _| a.toast.as_ref().is_some_and(|t| t.settled.is_some()));
            if !exempt && !recorded {
                problems.push(format!(
                    "changed the library and recorded no undo: {:?}",
                    walk::digest_diff(&before, &changed)
                ));
            } else if !exempt {
                self.undo();
                let undone = trash_free_digest(self.digest());
                let left: Vec<String> = walk::digest_diff(&trash_free_digest(before.clone()), &undone)
                    .into_iter()
                    .filter(|l| !l.starts_with(TRASHED_BY_UNDO))
                    .filter(|l| !(ADDS_A_PICTURE.iter().any(|(id, _)| what.contains(id)) && set_aside_by_undo(l)))
                    .collect();
                if !left.is_empty() {
                    problems.push(format!("changed the library and Undo didn't restore it: {left:?}"));
                }
            }
        }
        if !problems.is_empty() {
            let steps = TRAIL.with_borrow(|t| {
                let start = t[..mark].iter().rposition(|s| s.starts_with("-- route")).unwrap_or(0);
                let mut steps = vec![t[0].clone()];
                steps.extend(t[start..].iter().cloned());
                steps
            });
            self.report.failures.push(format!(
                "{}: {what}: {}\n    steps: {}\n    (the step before: {})",
                route.name,
                problems.join("; "),
                steps.join(" → "),
                self.last
            ));
        }
        self.last = format!("{}: {what}", route.name);
    }

    /// Clicks the noted control called like a close button on an overlay, if one is drawn.
    fn close_button(&mut self) -> bool {
        let list = everything(self.cx);
        let close = list.iter().find(|c| {
            let id = format!("{:?}", c.id).to_lowercase();
            ["close", "cancel"].iter().any(|w| id.contains(w))
        });
        let Some(c) = close.cloned() else { return false };
        self.click(&c)
    }

    /// The newest undo step's id: a step that recorded one changes it.
    pub(super) fn undo_top(&mut self) -> Option<u64> {
        self.view.read_with(self.cx, |a, _| a.undo.top())
    }

    pub(super) fn undo(&mut self) {
        trail("run edit.undo");
        let ran = self.cx.update(|window, cx| actions::run("edit.undo", window, cx));
        if !ran {
            // undo is the root's: give the window the keyboard back first
            self.view.update(self.cx, MezzotintApp::undo_last);
        }
        frames(self.cx);
    }

    pub(super) fn click(&mut self, c: &Control) -> bool {
        let Some(mut b) = c.bounds else { return false };
        let size = self.cx.update(|window, _| window.viewport_size());
        let outside = |b: gpui_kit::Bounds<gpui_kit::Pixels>| {
            let at = b.center();
            at.x < gpui_kit::px(0.) || at.y < gpui_kit::px(0.) || at.x > size.width || at.y > size.height
        };
        // a Settings page longer than the window: scroll it into view as a person would
        for _ in 0..40 {
            if !outside(b) || self.cx.update(|window, _| window.try_find("settings").is_none()) {
                break;
            }
            let down = if b.center().y > size.height { -200. } else { 200. };
            trail(format!("scroll settings by {down}"));
            self.cx.update(|window, cx| {
                window.scroll(
                    "settings",
                    gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(down))),
                    cx,
                );
                window.render_frame(cx);
            });
            self.cx.run_until_parked();
            let Some(now) = everything(self.cx).into_iter().find(|n| show(n) == show(c)) else {
                break;
            };
            let Some(nb) = now.bounds else { break };
            b = nb;
        }
        if outside(b) {
            self.report.out_of_view += 1;
            return false;
        }
        let at = b.center();
        trail(format!(
            "click {} ({:?}{})",
            show(c),
            c.kind,
            c.action.map_or_default(|a| format!(", {a}"))
        ));
        self.cx.simulate_click(at, Modifiers::none());
        true
    }

    /// Crawls one route: its controls, the rows of each menu it opens, then every registry action that applies.
    #[allow(clippy::too_many_lines)] // controls, then menu rows, then actions: one route's walk
    fn crawl(&mut self, route: &Route) {
        self.enter(route);
        let base = self.place();
        self.report.routes.insert(route.name.to_string());
        self.report.screens.insert(base.screen);
        let mut under = None;
        let behind: BTreeSet<String> = route.behind.map_or_default(|b| {
            self.enter(&self::route("under", b));
            under = Some(self.place());
            let ids = everything(self.cx).iter().map(show).collect();
            self.enter(route);
            ids
        });
        self.under = under;
        if route.behind.is_none() && base.overlays.iter().any(|o| *o != "viewer") {
            self.report.failures.push(format!(
                "{}: the route didn't start clear: {base:?} (left by {})",
                route.name, self.last
            ));
            return;
        }
        let sidebar = self
            .cx
            .update(|window, _| window.try_find("sidebar").map(|e| e.bounds()));
        let mut list = crawlable(&everything(self.cx), &behind);
        list.retain(|c| {
            let shared = match (sidebar, c.bounds) {
                (Some(s), Some(b)) => s.contains(&b.center()),
                _ => false,
            };
            !shared || self.done.insert(format!("sidebar:{}", show(c)))
        });
        // only Settings scrolls a control into view (`click`): elsewhere one drawn off the window is counted, not
        // walked to
        if self.cx.update(|window, _| window.try_find("settings").is_none()) {
            let size = self.cx.update(|window, _| window.viewport_size());
            let before = list.len();
            list.retain(|c| {
                c.bounds.is_some_and(|b| {
                    let at = b.center();
                    at.x >= gpui_kit::px(0.) && at.y >= gpui_kit::px(0.) && at.x <= size.width && at.y <= size.height
                })
            });
            self.report.out_of_view += before - list.len();
        }
        for c in &list {
            let what = format!("click {} ({:?})", show(c), c.kind);
            let id = show(c);
            self.enter(route);
            if self.place() != base {
                let now = self.place();
                self.report.failures.push(format!(
                    "{}: couldn't come back to {base:?}: {now:?} (after {})",
                    route.name, self.last
                ));
                return;
            }
            let mut opened_menu = Vec::new();
            self.step(route, &base, &what, &mut |w| {
                let Some(now) = everything(w.cx).into_iter().find(|n| show(n) == id) else {
                    return false;
                };
                let clicked = w.click(&now);
                if clicked {
                    w.report.clicked += 1;
                    if now.kind == Kind::Toggle {
                        w.back = Some(Back::Click(show(&now)));
                    }
                    frames(w.cx);
                    if now.kind == Kind::Menu {
                        opened_menu = everything(w.cx)
                            .into_iter()
                            .filter(|r| r.kind == Kind::MenuItem)
                            .collect();
                    }
                }
                clicked
            });
            for row in &opened_menu {
                let label = row.label.clone().unwrap_or_default();
                if NEVER_RUN.iter().any(|(a, _)| row.action == Some(*a)) {
                    continue;
                }
                let what = format!("menu {id} › {label}");
                self.enter(route);
                self.step(route, &base, &what, &mut |w| {
                    let Some(menu) = everything(w.cx).into_iter().find(|n| show(n) == id) else {
                        return false;
                    };
                    if !w.click(&menu) {
                        return false;
                    }
                    frames(w.cx);
                    let Some(now) = everything(w.cx)
                        .into_iter()
                        .find(|n| n.kind == Kind::MenuItem && n.label.as_deref() == Some(label.as_str()))
                    else {
                        return false;
                    };
                    w.report.clicked += 1;
                    w.click(&now)
                });
            }
        }
        // every registry action something on this route handles
        if route.actions {
            self.enter(route);
            let ids: Vec<&'static str> = self
                .cx
                .update(|window, cx| actions::available(window, cx))
                .into_iter()
                .filter(|d| d.group != actions::Group::Everywhere || self.done.insert(format!("action:{}", d.id)))
                .map(|d| d.id)
                .filter(|id| !NEVER_RUN.iter().any(|(n, _)| n == id))
                .collect();
            for id in ids {
                self.enter(route);
                self.step(route, &base, &format!("action {id}"), &mut |w| {
                    trail(format!("run {id}"));
                    let ran = w.cx.update(|window, cx| actions::run(id, window, cx));
                    if ran {
                        w.report.ran += 1;
                        w.back = SWITCHES.iter().find(|(a, _)| *a == id).map(|(_, b)| Back::Run(b));
                    }
                    ran
                });
            }
        }
    }

    fn finish(self, group: &str) {
        let r = self.report;
        println!(
            "crawl {group}: {} routes, screens {:?}, {} clicks, {} actions, {} out of view, slowest {:?} ({})",
            r.routes.len(),
            r.screens,
            r.clicked,
            r.ran,
            r.out_of_view,
            r.slowest.0,
            r.slowest.1
        );
        assert!(r.failures.is_empty(), "crawl {group}:\n{}", r.failures.join("\n"));
    }
}

/// The wall-clock backstop for a step's frames: a frame that blocks (a loop that ends, a wait on a file) shows here.
/// It is generous on purpose: at 3 s, steps that settle in well under a second alone took longer on a machine busy
/// with parallel builds and tests, and failed. A frame that keeps redrawing is caught without the clock, by
/// `still_redrawing`; one that never returns, by nextest's terminate-after.
pub(super) const HUNG_FRAME: Duration = Duration::from_secs(30);

/// The registry's controls, and every clickable element of the frame nothing noted (as a plain button, or a menu
/// row): the crawler clicks what is drawn, not only what the registry knows (`every_clickable_noted` holds the
/// registry to the same list).
pub(super) fn everything(cx: &mut VisualTestContext) -> Vec<Control> {
    let mut list = controls(cx);
    let extra: Vec<Control> = cx.update(|window, _| {
        window
            .elements()
            .into_iter()
            .filter(|e| e.role().is_some_and(clickable))
            .filter(|e| {
                !list.iter().any(|c| {
                    if c.kind == Kind::MenuItem {
                        e.label().is_some() && e.label() == c.label.as_deref()
                    } else {
                        e.path().contains(&c.id)
                    }
                })
            })
            .filter_map(|e| {
                let role = e.role()?;
                // gpui-kit draws a menu's separators (2 px tall) with a menu-item role and no name: nothing to click
                if matches!(role, Role::MenuItem) && e.label().is_none() && e.bounds().size.height < gpui_kit::px(4.) {
                    return None;
                }
                Some(Control {
                    id: e.path().last()?.clone(),
                    kind: match role {
                        Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio => Kind::MenuItem,
                        Role::ComboBox | Role::Slider => Kind::Field,
                        _ => Kind::Button,
                    },
                    action: None,
                    label: e.label().map(str::to_string),
                    bounds: Some(e.bounds()),
                    screen: "",
                })
            })
            .collect()
    });
    list.extend(extra);
    list
}

/// `after` is `base` with something closed or left: the same screen, no overlay and no pick it didn't have (Done,
/// Cancel, a confirm, Leave select).
fn closed(base: &Place, after: &Place) -> bool {
    after != base
        && after.screen == base.screen
        && after.overlays.iter().all(|o| base.overlays.contains(o))
        && after.selection.iter().all(|s| base.selection.contains(s))
}

pub(super) fn show(c: &Control) -> String {
    match c.kind {
        Kind::MenuItem => format!("menu row {:?}", c.label.as_deref().unwrap_or("")),
        _ => format!("{}", c.id).trim_matches('"').to_string(),
    }
}

/// The controls worth a click: not fields (they take input), anchors (their control is noted on its own) or menu
/// rows (crawled through their menu), nothing in `NEVER_CLICK` or running a `NEVER_RUN` action, nothing drawn
/// behind a dialog, and at most two of a repeated control (tiles, rows).
fn crawlable(list: &[Control], behind: &BTreeSet<String>) -> Vec<Control> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out: Vec<Control> = Vec::new();
    for c in list {
        let id = show(c);
        if matches!(c.kind, Kind::Field | Kind::Anchor | Kind::MenuItem)
            || behind.contains(&id)
            || NEVER_CLICK.iter().any(|(n, _)| id == *n)
            || c.action.is_some_and(|a| NEVER_RUN.iter().any(|(n, _)| *n == a))
            || out.iter().any(|o| show(o) == id)
        {
            continue;
        }
        let family: String = id.chars().filter(|ch| !ch.is_ascii_digit()).collect();
        let n = seen.entry(family).or_default();
        *n += 1;
        if *n <= 2 {
            out.push(c.clone());
        }
    }
    out
}

/// One entry of the route table: how to stand there from any screen with nothing open.
#[derive(Clone, Copy)]
pub(super) struct Route {
    pub(super) name: &'static str,
    pub(super) enter: fn(&mut World),
    /// Run every registry action that applies here too (controls alone on routes that add nothing new).
    actions: bool,
    /// For a dialog: the route under it, whose controls aren't crawled again.
    pub(super) behind: Option<fn(&mut World)>,
}

pub(super) const fn route(name: &'static str, enter: fn(&mut World)) -> Route {
    Route {
        name,
        enter,
        actions: true,
        behind: None,
    }
}

pub(super) fn first(w: &mut World) -> String {
    w.names[0].clone()
}

pub(super) fn gallery(w: &mut World) {
    let g = first(w);
    w.go(Screen::Gallery(g));
}

pub(super) fn viewer(w: &mut World) {
    gallery(w);
    trail("open the first picture");
    w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, ("picture-tile", 0usize), cx));
    frames(w.cx);
}

pub(super) fn picking_galleries(w: &mut World) {
    w.go(Screen::Galleries);
    trail("pick the first gallery");
    let grid = w.view.read_with(w.cx, |a, _| a.galleries.clone()).unwrap();
    // by name, the smallest: a step may have changed the sort, and the route must pick the same one each time
    grid.update(w.cx, |g, cx| {
        g.set_selecting(true, cx);
        let at = (0..g.shown.len()).min_by_key(|&i| g.list[g.shown[i]].name.clone());
        // `pick` toggles: only when it isn't picked yet
        if let Some(at) = at
            && !g.selected.contains(&g.list[g.shown[at]].name)
        {
            g.pick(at, cx);
        }
    });
    frames(w.cx);
}

fn picking_pictures(w: &mut World) {
    gallery(w);
    trail("pick the first picture");
    let grid = w.view.read_with(w.cx, |a, _| a.pictures.clone()).unwrap();
    if !grid.read_with(w.cx, |g, _| g.selecting) {
        w.cx.update(|window, cx| actions::run("pictures.select", window, cx));
        frames(w.cx);
    }
    w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, ("picture-tile", 0usize), cx));
    frames(w.cx);
}

/// The first gallery picking with its first two pictures picked (and only those): Compare applies.
pub(super) fn picking_two(w: &mut World) {
    gallery(w);
    trail("pick the first two pictures");
    let grid = w.view.read_with(w.cx, |a, _| a.pictures.clone()).unwrap();
    if !grid.read_with(w.cx, |g, _| g.selecting) {
        w.cx.update(|window, cx| actions::run("pictures.select", window, cx));
        frames(w.cx);
    }
    let picked = |at: usize, w: &mut World| {
        grid.read_with(w.cx, |g, _| {
            let (gallery, p) = &g.items[g.shown[at]];
            g.selected.contains(&(gallery.clone(), p.file.clone()))
        })
    };
    // the fixture's encrypted twin may list one picture: then Compare has nothing to open
    let two = grid.read_with(w.cx, |g, _| g.shown.len().min(2));
    let others = grid.read_with(w.cx, |g, _| g.selected.len()) != (0..two).filter(|&at| picked(at, w)).count();
    if others {
        grid.update(w.cx, |g, cx| g.set_picks(&[], cx));
        frames(w.cx);
    }
    for at in 0..two {
        if !picked(at, w) {
            w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, ("picture-tile", at), cx));
            frames(w.cx);
        }
    }
}

pub(super) fn duplicates(w: &mut World) {
    w.go(Screen::Duplicates);
    trail("click duplicates-find and wait");
    w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, "duplicates-find", cx));
    for _ in 0..200 {
        frames(w.cx);
        let done = w.view.read_with(w.cx, |a, cx| {
            a.duplicates
                .as_ref()
                .is_some_and(|d| matches!(d.read(cx).finding, mezzotint_app::duplicates_screen::Finding::Done))
        });
        if done {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn looks(w: &mut World) {
    let g = first(w);
    let files = w.view.read_with(w.cx, |a, _| {
        a.library
            .as_ref()
            .unwrap()
            .pictures(&g)
            .unwrap()
            .into_iter()
            .map(|p| p.file)
            .collect::<Vec<_>>()
    });
    let results = Arc::new(LookResults {
        asked: Asked::Colour([200, 40, 40]),
        hits: files.into_iter().map(|f| (g.clone(), f)).collect(),
        still: 0,
    });
    w.go(Screen::Looks(results));
}

/// The upscale model "downloaded" (a file of its pinned size, never read: the stand-in model runs instead, a
/// nearest-neighbour enlargement), so Upscale… opens its dialog.
fn upscale_ready(w: &mut World) {
    use mezzotint_core::looks::upscale::{DIR, FILES, RUN_FOR_TESTS};
    fn nearest(input: &[f32]) -> Vec<f32> {
        let (s, o) = (128, 512);
        (0..3 * o * o)
            .map(|i| {
                let (c, k) = (i / (o * o), i % (o * o));
                input[c * s * s + (k / o / 4) * s + (k % o) / 4]
            })
            .collect()
    }
    *RUN_FOR_TESTS.write().unwrap() = Some(nearest);
    let own = w
        .view
        .read_with(w.cx, |a, _| a.library.as_ref().unwrap().paths().own_dir.clone());
    std::fs::create_dir_all(own.join(DIR)).unwrap();
    std::fs::write(
        own.join(DIR).join(FILES[0].name),
        vec![0; usize::try_from(FILES[0].bytes).unwrap()],
    )
    .unwrap();
}

fn upscale_viewer(w: &mut World) {
    upscale_ready(w);
    viewer(w);
}

fn upscale_picking(w: &mut World) {
    upscale_ready(w);
    picking_pictures(w);
}

/// Opens a dialog by its registry action from `under`.
fn dialog(w: &mut World, under: fn(&mut World), id: &'static str) {
    under(w);
    trail(format!("run {id}"));
    w.cx.update(|window, cx| actions::run(id, window, cx));
    frames(w.cx);
}

macro_rules! dialog_route {
    ($name:literal, $under:path, $id:literal) => {
        Route {
            name: $name,
            enter: |w| dialog(w, $under, $id),
            actions: false,
            behind: Some($under),
        }
    };
}

pub(super) fn galleries_routes() -> Vec<Route> {
    vec![
        route("galleries", |w| w.go(Screen::Galleries)),
        route("home", |w| w.go(Screen::Home)),
        route("new pictures", |w| w.go(Screen::NewPictures)),
        route("galleries picking", picking_galleries),
        route("collection", |w| w.go(Screen::Collection("trips000".into()))),
        route("smart folder", |w| w.go(Screen::SmartFolder("smart000".into()))),
        route("overview", |w| w.go(Screen::Overview)),
        route("trash", |w| w.go(Screen::Trash)),
        route("trash picked", trash_picked),
        route("duplicates", duplicates),
        route("search", |w| w.go(Screen::Search("alpha".into()))),
        // the sidebar folded away (M33): the toolbar's unfold button and, on Linux, its ☰; the actions are every
        // screen's, run on the routes above
        Route {
            name: "folded",
            enter: folded,
            actions: false,
            behind: None,
        },
        // the first-run welcome over Galleries: its theme choices, Encrypt…, Change…, Search by look, Take the tour
        // and Start; the actions are Galleries'
        Route {
            name: "welcome",
            enter: welcome,
            actions: false,
            behind: None,
        },
    ]
}

/// Galleries with the first-run welcome up again.
fn welcome(w: &mut World) {
    w.go(Screen::Galleries);
    trail("bring the welcome back");
    w.view.update(w.cx, |a, cx| {
        a.prefs.welcomed = false;
        cx.notify();
    });
    frames(w.cx);
}

/// Trash (a short toolbar) with the sidebar folded away.
fn folded(w: &mut World) {
    w.go(Screen::Trash);
    trail("fold the sidebar away");
    w.view.update(w.cx, MezzotintApp::toggle_sidebar);
    frames(w.cx);
}

pub(super) fn viewer_routes() -> Vec<Route> {
    vec![
        route("gallery", gallery),
        route("gallery picking", picking_pictures),
        route("viewer", viewer),
        route("starred", |w| w.go(Screen::Starred)),
        route("play", |w| w.go(Screen::Play(PlaySource::All))),
        route("looks", looks),
    ]
}

/// A picture search, picking and in the viewer, where Go to gallery applies: its own group, since each is a whole grid
/// or viewer walk and `crawl_viewer` alone was near nextest's 5 minutes with them.
pub(super) fn search_routes() -> Vec<Route> {
    vec![
        route("search picking", search_picking),
        route("search viewer", search_viewer),
    ]
}

/// A picture search for alpha, listed: the tile of its first picture by gallery and name, the same picture from every
/// fresh stand (the grid's order can differ between stands).
fn searched(w: &mut World) -> usize {
    w.go(Screen::Search("alpha".into()));
    let grid = w.view.read_with(w.cx, |a, _| a.pictures.clone()).unwrap();
    w.cx.executor().advance_clock(Duration::from_secs(1));
    frames(w.cx);
    grid.read_with(w.cx, |g, _| {
        (0..g.shown.len())
            .min_by_key(|&at| {
                let (gallery, p) = &g.items[g.shown[at]];
                (gallery.clone(), p.file.clone())
            })
            .unwrap_or(0)
    })
}

/// A picture search (pictures of many galleries) with its first picture picked: Go to gallery applies.
pub(super) fn search_picking(w: &mut World) {
    let at = searched(w);
    trail("pick the first picture");
    let grid = w.view.read_with(w.cx, |a, _| a.pictures.clone()).unwrap();
    if !grid.read_with(w.cx, |g, _| g.selecting) {
        w.cx.update(|window, cx| actions::run("pictures.select", window, cx));
        frames(w.cx);
    }
    // Select picks the picture under the keyboard cursor, left on this tile by the stand before: a click would unpick it
    let picked = grid.read_with(w.cx, |g, _| {
        let (gallery, p) = &g.items[g.shown[at]];
        g.selected.contains(&(gallery.clone(), p.file.clone()))
    });
    if !picked {
        w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, ("picture-tile", at), cx));
        frames(w.cx);
    }
}

/// The viewer over a picture search: Go to gallery applies.
pub(super) fn search_viewer(w: &mut World) {
    let at = searched(w);
    trail("open the first picture");
    w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, ("picture-tile", at), cx));
    frames(w.cx);
}

/// Settings at one page (`settings::Category`), by its place in `Category::ALL`. A page with **Reset to defaults** has
/// one value off its default, so the button is there to press (and no toast from a step before).
fn settings_at(w: &mut World, i: usize) {
    use mezzotint_app::settings::Category;
    let category = Category::ALL[i];
    w.go(Screen::Settings);
    trail(format!("open the {category:?} page"));
    w.view.update(w.cx, |a, cx| {
        a.set_settings_category(category, cx);
        a.toast = None;
        match category {
            Category::Appearance => {
                let look = mezzotint_app::look::Look {
                    accent: mezzotint_app::look::Accent::Teal,
                    ..a.prefs.appearance.clone()
                };
                a.set_look(look, cx);
            }
            Category::Browsing => {
                let look = mezzotint_app::look::Look {
                    thumb_size: mezzotint_app::look::ThumbSize::Large,
                    ..a.prefs.appearance.clone()
                };
                a.set_look(look, cx);
            }
            Category::Viewer => {
                let p = mezzotint_app::slideshow::SlidePrefs {
                    loop_on: false,
                    ..a.prefs.viewer
                };
                a.set_slide_prefs(p, cx);
            }
            Category::Privacy => {
                a.set_hide_key(mezzotint_app::prefs::HideKey::F9, cx);
                a.set_face_style(mezzotint_core::looks::faces::Style::Pixelate, cx);
            }
            Category::Downloads => a.change_downloads(|d| d.max_kbps = Some(512), cx),
            Category::Looks => a.set_looks(true, cx),
            Category::Desktop => a.set_start_at_login(true, cx),
            Category::Customise => a.set_start_screen(mezzotint_app::customise::StartScreen::Starred, cx),
            _ => {}
        }
    });
    frames(w.cx);
}

/// A page just reset: its toast up, with Undo.
fn reset_at(w: &mut World, i: usize) {
    settings_at(w, i);
    trail("press Reset to defaults");
    crate::common::settings_into_view(w.cx, "settings-reset");
    w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, "settings-reset", cx));
    frames(w.cx);
}

/// A page's reset toast, crawled over the page (whose own controls, Reset to defaults too, the page's route crawls).
macro_rules! reset_route {
    ($name:literal, $i:literal) => {
        Route {
            name: $name,
            enter: |w| reset_at(w, $i),
            actions: false,
            behind: Some(|w| settings_at(w, $i)),
        }
    };
}

/// Every page with **Reset to defaults**: the toast's Undo after it.
pub(super) fn settings_reset_routes() -> Vec<Route> {
    let pages = mezzotint_app::settings::Category::ALL
        .into_iter()
        .filter(|c| mezzotint_app::settings_reset::resets(*c))
        .count();
    assert_eq!(pages, 8, "a page with Reset to defaults needs its route");
    vec![
        reset_route!("settings appearance reset", 0),
        reset_route!("settings browsing reset", 1),
        reset_route!("settings viewer reset", 2),
        reset_route!("settings privacy reset", 3),
        reset_route!("settings downloads reset", 6),
        reset_route!("settings looks reset", 8),
        reset_route!("settings desktop reset", 9),
        reset_route!("settings customise reset", 11),
    ]
}

macro_rules! settings_route {
    ($name:literal, $i:literal) => {
        Route {
            name: $name,
            enter: |w| settings_at(w, $i),
            // the actions are the same as on any screen: crawled on the first page
            actions: $i == 0,
            behind: None,
        }
    };
}

pub(super) fn settings_routes() -> Vec<Route> {
    assert_eq!(
        mezzotint_app::settings::Category::ALL.len(),
        13,
        "a new Settings page needs its route"
    );
    vec![
        settings_route!("settings appearance", 0),
        settings_route!("settings browsing", 1),
        settings_route!("settings viewer", 2),
        settings_route!("settings privacy", 3),
        settings_route!("settings security", 4),
        settings_route!("settings backup", 5),
        settings_route!("settings downloads", 6),
        settings_route!("settings sign-ins", 7),
        settings_route!("settings looks", 8),
        settings_route!("settings desktop", 9),
        settings_route!("settings keyboard", 10),
        settings_route!("settings customise", 11),
        settings_route!("settings about", 12),
    ]
}

pub(super) fn downloads_routes() -> Vec<Route> {
    vec![
        route("downloads", |w| w.go(Screen::Downloads)),
        route("sites", |w| w.go(Screen::Sites)),
        route("history", |w| w.go(Screen::History)),
        route("log", |w| w.go(Screen::Log)),
        route("find", |w| w.go(Screen::Find)),
        route("download details", download_details),
        route("find several folders", find_folders),
        route("site editor", |w| w.go(Screen::SiteEditor(None))),
    ]
}

/// The Find screen on two folders, each with a gallery and stopped as the engine shows a read stopped part way (Carry
/// on): the crawl library has no fake site, so the screen is on addresses the engine refuses to read at once (no
/// request made, Carry on refused again), and the views are put in as it would list them.
fn find_folders(w: &mut World) {
    use mezzotint_core::download::favourites::{FavouritesRead, FoundGallery};
    w.go(Screen::Downloads);
    trail("find the galleries of two folders");
    let v = w.view.read_with(w.cx, |a, _| a.downloads_view.clone()).unwrap();
    let urls: Vec<String> = (1..=2).map(|n| format!("https://127.0.0.1:9/folder/{n}")).collect();
    v.update(w.cx, |v, cx| v.open_finds(urls.clone(), cx));
    frames(w.cx);
    let find = v.read_with(w.cx, |v, _| v.find_screen.clone());
    for (i, url) in urls.into_iter().enumerate() {
        find.update(w.cx, |f, cx| {
            let r = FavouritesRead {
                id: format!("crawl-read-{i}"),
                url,
                what: "favourites folder",
                seq: 1,
                pages: 1,
                photos: 1,
                done: 1,
                finished: true,
                cancelled: true,
                galleries: vec![FoundGallery {
                    url: format!("https://127.0.0.1:9/gallery/{i}"),
                    title: Some(format!("Gallery {i}")),
                    favourites: 1,
                    known: None,
                    skipped: None,
                }],
                ..FavouritesRead::default()
            };
            f.take(Arc::new(r), cx);
        });
    }
    frames(w.cx);
}

/// Downloads with a failed row that needs a sign-in, as the engine would list it (the crawl library has no fake site).
fn downloads_sign_in_row(w: &mut World) {
    use mezzotint_core::download::job::{Counts, FailReason, JobStatus, JobSummary};
    w.go(Screen::Downloads);
    trail("a download that needs a sign-in");
    let v = w.view.read_with(w.cx, |a, _| a.downloads_view.clone()).unwrap();
    v.update(w.cx, |v, cx| {
        v.rows.insert(
            0,
            JobSummary {
                id: "crawl-sign-in".into(),
                url: "https://example.org/members/1".into(),
                title: "A members gallery".into(),
                status: JobStatus::Failed,
                error: None,
                reason: Some(FailReason::Blocked),
                stated: None,
                counts: Counts::default(),
                confirm: None,
                bot_check: Some("https://example.org/login".into()),
                sign_in: true,
                retry_at: None,
                notes: vec![],
                warnings: vec![],
                updated_at: String::new(),
                repair: false,
            },
        );
        v.recount(true, cx);
    });
    frames(w.cx);
}

/// Downloads with a download that found no pictures (the site may have changed), as `downloads-failures` lists one:
/// the crawl library has no fake site, so the row is put in as the engine would list it.
fn downloads_site_changed_row(w: &mut World) {
    use mezzotint_core::download::job::{Counts, FailReason, JobStatus, JobSummary};
    w.go(Screen::Downloads);
    trail("a download whose site may have changed");
    let v = w.view.read_with(w.cx, |a, _| a.downloads_view.clone()).unwrap();
    v.update(w.cx, |v, cx| {
        v.rows.insert(
            0,
            JobSummary {
                id: "crawl-site-changed".into(),
                url: "https://example.org/page/1".into(),
                title: "A gallery".into(),
                status: JobStatus::Failed,
                error: None,
                reason: Some(FailReason::Plugin),
                stated: None,
                counts: Counts::default(),
                confirm: None,
                bot_check: None,
                sign_in: false,
                retry_at: None,
                notes: vec![],
                warnings: vec![],
                updated_at: String::new(),
                repair: false,
            },
        );
        v.recount(true, cx);
    });
    frames(w.cx);
}

/// Downloads with a failed row whose pictures didn't all arrive, its Details open: the crawl library has no fake site, so
/// the row and the list are put in as the engine would list them.
fn download_details(w: &mut World) {
    use mezzotint_app::downloads::Details;
    use mezzotint_core::download::job::{Counts, FailReason, FailedPicture, JobStatus, JobSummary};
    w.go(Screen::Downloads);
    trail("open a failed download's Details");
    let v = w.view.read_with(w.cx, |a, _| a.downloads_view.clone()).unwrap();
    v.update(w.cx, |v, cx| {
        let counts = Counts {
            saved: 1,
            failed: 2,
            total: 3,
            failed_by: [(FailReason::Missing, 2)].into(),
            ..Counts::default()
        };
        v.rows.insert(
            0,
            JobSummary {
                id: "crawl-details".into(),
                url: "https://example.org/g/1".into(),
                title: "A gallery".into(),
                // failed, not done: a done row's Watch would add a subscription, which has no undo by design
                status: JobStatus::Failed,
                error: Some("HTTP 404".into()),
                reason: Some(FailReason::Missing),
                stated: None,
                counts,
                confirm: None,
                bot_check: None,
                sign_in: false,
                retry_at: None,
                notes: vec![],
                warnings: vec![],
                updated_at: String::new(),
                repair: false,
            },
        );
        let picture = |i: u32| FailedPicture {
            address: format!("https://example.org/p/{i}.jpeg"),
            reason: Some(FailReason::Missing),
            code: Some(404),
            waiting: false,
            too_small: None,
        };
        v.details = Some(Details {
            id: "crawl-details".into(),
            title: "A gallery".into(),
            key: mezzotint_app::out_of_sight::job_key("crawl-details", "A gallery"),
            pictures: Some(vec![picture(1), picture(2)]),
            total: 2,
        });
        cx.notify();
    });
    frames(w.cx);
    assert!(
        w.cx.update(|window, _| window.try_find("download-details-close").is_some()),
        "Details is drawn"
    );
}

pub(super) fn tour_routes() -> Vec<Route> {
    // a guided tour, started on Galleries and Next to its last step: its card's Back, Done and Skip tour, and the
    // scrim under it taking every other click; Esc ends it back on Galleries. The actions are every screen's, held
    // while it shows. Like a dialog it starts over something (its card and scrim are an overlay), so it names the
    // place under it: Galleries, where it began and where ending it returns.
    let tour = Route {
        name: "tour",
        enter: tour_to_the_end,
        actions: false,
        behind: Some(tour_start),
    };
    vec![tour]
}

fn tour_start(w: &mut World) {
    w.go(Screen::Galleries);
}

fn tour_to_the_end(w: &mut World) {
    tour_start(w);
    trail("start the first-look tour");
    let start = actions::StartTour {
        id: "first-look".into(),
    };
    w.cx.update(|window, cx| window.dispatch_action(Box::new(start), cx));
    frames(w.cx);
    while w
        .view
        .read_with(w.cx, |a, _| a.tour.as_ref().is_some_and(|t| !t.last()))
    {
        trail("tour: Next");
        w.view.update(w.cx, MezzotintApp::tour_next);
        frames(w.cx);
    }
}

pub(super) fn plugins_rules_routes() -> Vec<Route> {
    vec![
        route("import", |w| w.go(Screen::Import)),
        route("rules", |w| w.go(Screen::Rules)),
        #[cfg(feature = "plugins")]
        route("plugins", |w| w.go(Screen::Plugins)),
    ]
}

/// A folder of three pictures beside the library, outside it, made once: what "Open with" hands the plain viewer.
pub(super) fn loose_folder(data: &Path) -> PathBuf {
    let dir = data.parent().unwrap().join("loose");
    if !dir.exists() {
        std::fs::create_dir_all(&dir).unwrap();
        for (name, v) in [("a.png", 40u8), ("b.png", 120), ("c.png", 200)] {
            image::RgbaImage::from_pixel(64, 48, image::Rgba([v, v, v, 255]))
                .save(dir.join(name))
                .unwrap();
        }
    }
    dir
}

/// The plain viewer (M48) over Galleries, on the middle of three pictures outside the library.
pub(super) fn loose_viewer(w: &mut World) {
    galleries_screen(w);
    let path = loose_folder(&w.data).join("b.png");
    trail("open a picture from the file manager");
    w.view.update_in(w.cx, |a, window, cx| a.open_loose(path, window, cx));
    frames(w.cx);
}

pub(super) fn galleries_screen(w: &mut World) {
    w.go(Screen::Galleries);
}

fn trash_screen(w: &mut World) {
    w.go(Screen::Trash);
}

/// The Trash with its first entry ticked: the picking bar up.
pub(super) fn trash_picked(w: &mut World) {
    w.go(Screen::Trash);
    trail("tick the Trash's first entry");
    w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, ("trash-tick", 0usize), cx));
    frames(w.cx);
}

/// Every registry action that opens a dialog, from where it applies (`routes_cover_every_screen` holds the list to
/// the table).
pub(super) fn dialog_routes() -> Vec<Route> {
    vec![
        dialog_route!("palette", galleries_screen, "app.palette"),
        dialog_route!("keys", galleries_screen, "app.keys"),
        dialog_route!("tag galleries", picking_galleries, "selection.tag"),
        dialog_route!("colour label", picking_galleries, "selection.colour_label"),
        dialog_route!("rename gallery", picking_galleries, "galleries.rename"),
        dialog_route!("merge galleries", picking_galleries, "galleries.merge"),
        dialog_route!("add to collection", picking_galleries, "collections.add"),
        dialog_route!("export galleries", picking_galleries, "galleries.export"),
        dialog_route!("export gallery", gallery, "gallery.export"),
        dialog_route!("make collages", gallery, "gallery.make_collages"),
        dialog_route!("make collages picked", picking_galleries, "gallery.make_collages"),
        dialog_route!("split pictures", picking_pictures, "pictures.split"),
        dialog_route!("tag picture", viewer, "viewer.tag"),
        dialog_route!("upscale picture", upscale_viewer, "viewer.upscale"),
        dialog_route!("upscale picked", upscale_picking, "pictures.upscale"),
        dialog_route!("new smart folder", galleries_screen, "smart.new"),
        dialog_route!("new rule", galleries_screen, "rules.new"),
        dialog_route!("import from", galleries_screen, "library.import_from"),
        dialog_route!("export to", galleries_screen, "library.export_to"),
        dialog_route!("address list", downloads_screen, "downloads.open_list"),
        dialog_route!("import site", downloads_screen, "sites.import"),
        dialog_route!("sign-in help", downloads_sign_in_row, "downloads.sign_in_help"),
        // Report this site… (M48): the preview over a failed row whose site may have changed; its Esc closes it
        dialog_route!("report site", downloads_site_changed_row, "downloads.report_site"),
        dialog_route!("start over", settings_about, "app.start_over"),
        dialog_route!("open rebuild file", galleries_screen, "library.open_rebuild"),
        dialog_route!("empty trash", trash_screen, "trash.empty"),
        dialog_route!("delete picked", trash_picked, "trash.delete_picked"),
        dialog_route!("keep bigger", duplicates, "duplicates.keep_bigger"),
        dialog_route!("app menu", galleries_screen, "app.menu"),
        // Compare what you picked (M47 C3): the survey over two picks; its Esc (`survey.done`) leaves them picked
        dialog_route!("survey", picking_two, "pictures.compare"),
        // Go through one by one's card (M47 D1): a pass with a picture marked for the Trash, ended with Esc; the
        // card's Esc is Keep going's way back, so `World::enter` closes it with Forget the changes, and its buttons
        // are crawled here
        Route {
            name: "pass card",
            enter: pass_card,
            actions: false,
            behind: Some(gallery),
        },
        // the plain viewer (M48): a picture opened from the file manager, over Galleries; its buttons and keys are
        // crawled, and its Esc closes it
        Route {
            name: "loose-viewer",
            enter: loose_viewer,
            actions: true,
            behind: Some(galleries_screen),
        },
        #[cfg(feature = "plugins")]
        dialog_route!("install plugin", plugins_screen, "plugins.install"),
    ]
}

/// A pass over the first gallery, its first picture marked for the Trash, at its card (`World::enter` has let a pass
/// left by a step before go, unwritten, with Forget the changes).
fn pass_card(w: &mut World) {
    gallery(w);
    for id in ["pictures.go_through", "viewer.set_aside", "viewer.escape"] {
        trail(format!("run {id}"));
        w.cx.update(|window, cx| actions::run(id, window, cx));
        frames(w.cx);
    }
}

fn settings_about(w: &mut World) {
    settings_at(w, 11);
}

fn downloads_screen(w: &mut World) {
    w.go(Screen::Downloads);
}

#[cfg(feature = "plugins")]
fn plugins_screen(w: &mut World) {
    w.go(Screen::Plugins);
}

/// Actions whose dialog has a route of its own, by id: every `opens_dialog` registry row is one of these or says
/// why it needs none.
const DIALOG_NEEDS_NO_ROUTE: &[(&str, &str)] = &[
    (
        "library.switch",
        "Switch library… opens the start screen (M42), crawled with no library open in crawl_closed's start routes; \
         crawled over an open library its Start a new library would leave the crawled library for another",
    ),
    (
        "app.tours",
        "Take a tour… opens the Tours card, whose rows each start a tour: the tour route",
    ),
    (
        "smart.rename",
        "acts on one smart folder from its sidebar menu; crawled through the menu",
    ),
    (
        "smart.edit",
        "acts on one smart folder from its sidebar menu; crawled through the menu",
    ),
    (
        "trash.delete_now",
        "acts on one Trash row from its Delete now… button, crawled on the trash route; its dialog is Empty the \
         Trash's (the empty trash route)",
    ),
    (
        "history.clear",
        "asks only with addresses listed, and the crawl library's history is empty; tests/history.rs opens it and \
         answers each way",
    ),
];

fn crawl_group(cx: &mut TestAppContext, group: &str, key: Option<&str>, routes: &[Route]) {
    let _trail = Trail;
    let dir = tempfile::tempdir().unwrap();
    let mut w = open_world(cx, dir.path(), key);
    let started = Instant::now();
    for r in routes {
        w.crawl(r);
    }
    println!("crawl {group}: {:?}", started.elapsed());
    w.finish(group);
}

/// Every `Screen` has a route (an exhaustive match: a new variant doesn't compile until it is listed), and every
/// registry action that opens a dialog has one or a reason.
#[test]
fn routes_cover_every_screen() {
    fn covered(screen: &Screen) -> &'static str {
        match screen {
            Screen::Start(_) => "crawl_closed: start",
            Screen::KeyNeeded { .. } => "crawl_closed: key needed",
            Screen::Problem(_) => "crawl_closed: problem",
            Screen::Converting => "crawl_closed: converting",
            Screen::Galleries => "galleries",
            Screen::Home => "home",
            Screen::NewPictures => "new pictures",
            Screen::Gallery(_) => "gallery",
            Screen::Starred => "starred",
            Screen::Overview => "overview",
            Screen::Play(_) => "play",
            Screen::Search(_) => "search",
            Screen::Downloads => "downloads",
            Screen::Sites => "sites",
            Screen::Settings => "settings appearance",
            Screen::Trash => "trash",
            Screen::History => "history",
            Screen::Log => "log",
            Screen::Find => "find",
            Screen::Looks(_) => "looks",
            Screen::Duplicates => "duplicates",
            Screen::Import => "import",
            Screen::Collection(_) => "collection",
            Screen::SmartFolder(_) => "smart folder",
            Screen::Rules => "rules",
            #[cfg(feature = "plugins")]
            Screen::Plugins => "plugins",
            Screen::SiteEditor(_) => "site editor",
        }
    }
    let all: Vec<Route> = [
        galleries_routes(),
        viewer_routes(),
        settings_routes(),
        downloads_routes(),
        plugins_rules_routes(),
        tour_routes(),
    ]
    .concat();
    let samples = [
        Screen::Galleries,
        Screen::Home,
        Screen::NewPictures,
        Screen::Gallery(String::new()),
        Screen::Starred,
        Screen::Overview,
        Screen::Play(PlaySource::All),
        Screen::Search(String::new()),
        Screen::Downloads,
        Screen::Sites,
        Screen::Settings,
        Screen::Trash,
        Screen::History,
        Screen::Log,
        Screen::Find,
        Screen::Duplicates,
        Screen::Import,
        Screen::Collection(String::new()),
        Screen::SmartFolder(String::new()),
        Screen::Rules,
        #[cfg(feature = "plugins")]
        Screen::Plugins,
        Screen::SiteEditor(None),
    ];
    for s in &samples {
        let name = covered(s);
        assert!(all.iter().any(|r| r.name == name), "no route for {s:?} ({name})");
    }
    let dialogs = dialog_routes();
    let mut missing = Vec::new();
    for def in actions::ACTIONS.iter().filter(|d| d.opens_dialog) {
        let routed = dialogs.iter().any(|r| route_action(r.name) == Some(def.id));
        if !routed && !DIALOG_NEEDS_NO_ROUTE.iter().any(|(id, _)| *id == def.id) {
            missing.push(def.id);
        }
    }
    assert!(missing.is_empty(), "dialogs with no route: {missing:?}");
}

/// The action a dialog route runs, from its name (the table's own text).
fn route_action(name: &str) -> Option<&'static str> {
    const BY_NAME: &[(&str, &str)] = &[
        ("palette", "app.palette"),
        ("keys", "app.keys"),
        ("tag galleries", "selection.tag"),
        ("colour label", "selection.colour_label"),
        ("rename gallery", "galleries.rename"),
        ("merge galleries", "galleries.merge"),
        ("add to collection", "collections.add"),
        ("export galleries", "galleries.export"),
        ("export gallery", "gallery.export"),
        ("make collages", "gallery.make_collages"),
        ("make collages picked", "gallery.make_collages"),
        ("split pictures", "pictures.split"),
        ("tag picture", "viewer.tag"),
        ("upscale picture", "viewer.upscale"),
        ("upscale picked", "pictures.upscale"),
        ("new smart folder", "smart.new"),
        ("new rule", "rules.new"),
        ("import from", "library.import_from"),
        ("export to", "library.export_to"),
        ("address list", "downloads.open_list"),
        ("import site", "sites.import"),
        ("sign-in help", "downloads.sign_in_help"),
        ("report site", "downloads.report_site"),
        ("start over", "app.start_over"),
        ("open rebuild file", "library.open_rebuild"),
        ("empty trash", "trash.empty"),
        ("delete picked", "trash.delete_picked"),
        ("keep bigger", "duplicates.keep_bigger"),
        ("app menu", "app.menu"),
        ("survey", "pictures.compare"),
        ("install plugin", "plugins.install"),
    ];
    BY_NAME.iter().find(|(n, _)| *n == name).map(|(_, a)| *a)
}

#[gpui_kit::test]
fn crawl_galleries(cx: &mut TestAppContext) {
    crawl_group(cx, "galleries", None, &galleries_routes());
}

#[gpui_kit::test]
fn crawl_viewer(cx: &mut TestAppContext) {
    crawl_group(cx, "viewer", None, &viewer_routes());
}

#[gpui_kit::test]
fn crawl_search(cx: &mut TestAppContext) {
    crawl_group(cx, "search", None, &search_routes());
}

/// Settings' first six pages (the rest in `crawl_settings_more`: two tests keep each under the slow mark).
#[gpui_kit::test]
fn crawl_settings(cx: &mut TestAppContext) {
    crawl_group(cx, "settings", None, &settings_routes()[..6]);
}

#[gpui_kit::test]
fn crawl_settings_more(cx: &mut TestAppContext) {
    crawl_group(cx, "settings more", None, &settings_routes()[6..]);
}

/// Each page's Reset to defaults toast, and its Undo.
#[gpui_kit::test]
fn crawl_settings_reset(cx: &mut TestAppContext) {
    crawl_group(cx, "settings reset", None, &settings_reset_routes());
}

#[gpui_kit::test]
fn crawl_downloads(cx: &mut TestAppContext) {
    crawl_group(cx, "downloads", None, &downloads_routes());
}

#[gpui_kit::test]
fn crawl_plugins_rules(cx: &mut TestAppContext) {
    crawl_group(cx, "plugins, rules and import", None, &plugins_rules_routes());
}

/// A guided tour to its last step.
#[gpui_kit::test]
fn crawl_tours(cx: &mut TestAppContext) {
    crawl_group(cx, "tours", None, &tour_routes());
}

#[gpui_kit::test]
fn crawl_dialogs(cx: &mut TestAppContext) {
    crawl_group(cx, "dialogs", None, &dialog_routes());
}

/// The library's main screens again on an encrypted library: sealed files compare by what they hold.
#[gpui_kit::test]
fn crawl_encrypted_library(cx: &mut TestAppContext) {
    let routes = [
        route("galleries", |w| w.go(Screen::Galleries)),
        route("galleries picking", picking_galleries),
        route("gallery", gallery),
        route("viewer", viewer),
        route("trash", |w| w.go(Screen::Trash)),
        // passphrase first: Change passphrase…, Remove, and Show the recovery key… (its passphrase never typed)
        settings_route!("settings security", 4),
        // Try the recovery key's dialog (M46 decision 9), from Security and from Galleries' banner (a keyed library
        // with no record is asked at once): its field, Try with nothing typed and Close
        Route {
            name: "recovery check",
            enter: recovery_check,
            actions: false,
            behind: Some(security),
        },
        Route {
            name: "recovery check from galleries",
            enter: recovery_check_banner,
            actions: false,
            behind: Some(galleries_screen),
        },
    ];
    crawl_group(cx, "encrypted", Some(K1), &routes);
}

fn security(w: &mut World) {
    settings_at(w, 4);
}

fn recovery_check(w: &mut World) {
    security(w);
    trail("click recovery-try");
    w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, "recovery-try", cx));
    frames(w.cx);
}

fn recovery_check_banner(w: &mut World) {
    // asked again, whatever the galleries route's Dismiss or a passed try left
    w.view.update(w.cx, |a, _| a.prefs.security.recovery_check = None);
    galleries_screen(w);
    trail("click recovery-banner-try");
    w.cx.update(|window, cx| gpui_kit::test::TestWindowExt::click(window, "recovery-banner-try", cx));
    frames(w.cx);
}

/// An empty plain library's Galleries (review 2026-12-07): its Go to Downloads, Import pictures… and Encrypt this
/// library… are drawn only with no gallery, so the other groups never click them.
#[gpui_kit::test]
fn crawl_empty_library(cx: &mut TestAppContext) {
    let _trail = Trail;
    let dir = tempfile::tempdir().unwrap();
    let mut w = open_world_of(cx, dir.path(), None, &[]);
    w.crawl(&route("galleries", galleries_screen));
    w.finish("empty");
}

/// The screens before a library opens: no folder, a key needed, a problem, a conversion under way. Their controls
/// are clicked and Esc checked; nothing there writes the library (the digest of the folder is checked anyway).
#[gpui_kit::test]
fn crawl_closed(cx: &mut TestAppContext) {
    let _trail = Trail;
    let dir = tempfile::tempdir().unwrap();
    let mut failures = Vec::new();
    let mut seen = Vec::new();
    let mut w = key_needed_world(cx, dir.path());
    TRAIL.with_borrow_mut(|t| {
        t.clear();
        t.push("start on an encrypted library with no key anywhere".into());
    });
    let start_screen = w.view.read_with(w.cx, |a, _| a.screen.clone());
    assert!(matches!(start_screen, Screen::KeyNeeded { .. }), "{start_screen:?}");
    KEY_SCREEN.with_borrow_mut(|k| *k = Some(start_screen));
    let states: [Route; 7] = [
        route("key needed", |w| {
            let screen = KEY_SCREEN.with_borrow(Clone::clone).unwrap();
            w.go(screen);
        }),
        // Lost the key? open: its text, Delete this library… (whose dialog's confirm is never clicked)
        route("key needed, lost the key", key_needed_lost),
        // Delete this library…'s dialog itself, over Lost the key? (the phrase never typed)
        Route {
            name: "key needed, delete this library",
            enter: |w| {
                key_needed_lost(w);
                open_delete_library(w);
            },
            actions: false,
            behind: Some(key_needed_lost),
        },
        route("problem", |w| {
            w.view.update(w.cx, |a, cx| {
                a.go(Screen::Problem("The pictures folder isn't there.".into()), cx);
            });
            frames(w.cx);
        }),
        // the start screen with its library missing and recent libraries (an encrypted one's path hidden), and
        // another library Find it… turned up: Find it…, Try again, Show path, Open anyway, each row and its Remove
        // (every folder under /nowhere: a row's click lands on the missing state again)
        route("start, missing", |w| {
            use mezzotint_core::recents::Recent;
            let row = |path: &str, encrypted| {
                let recent = Recent {
                    path: PathBuf::from(path),
                    id: None,
                    encrypted,
                    last_opened_ms: 1,
                };
                (recent, true)
            };
            w.view.update(w.cx, |a, cx| {
                let Screen::Start(mut s) = a.start(Some(PathBuf::from("/nowhere/lib")), false, "/nowhere/M".into())
                else {
                    unreachable!()
                };
                s.recents = vec![row("/nowhere/lib", true), row("/nowhere/other", false)];
                s.said = Some(mezzotint_app::start_screen::OTHER_LIBRARY.into());
                s.other = Some(PathBuf::from("/nowhere/other"));
                a.go(Screen::Start(s), cx);
            });
            frames(w.cx);
        }),
        // a first start: Start a new library (which can't make a folder under /nowhere, so it says so on the
        // problem card) and Open a library…
        route("start", |w| {
            w.view.update(w.cx, |a, cx| {
                let s = a.start(None, true, PathBuf::from("/nowhere/Mezzotint"));
                a.go(s, cx);
            });
            frames(w.cx);
        }),
        // a library already there (the folder Start over left): Open this library and Open another library…, beside
        // the crawled library so its digest is untouched (no `images/` in it, so opening it stops on the problem card)
        route("start, a library there", |w| {
            let there = w.data.with_file_name("there");
            std::fs::create_dir_all(there.join("mezzotint")).unwrap();
            w.view.update(w.cx, |a, cx| {
                let s = a.start(None, true, there);
                a.go(s, cx);
            });
            frames(w.cx);
        }),
    ];
    for r in states {
        (r.enter)(&mut w);
        failures.extend(
            super::strays(w.cx)
                .into_iter()
                .map(|s| format!("{}: not noted: {s}", r.name)),
        );
        w.crawl(&r);
        seen.push(r.name);
    }
    failures.append(&mut w.report.failures);
    println!(
        "crawl closed: {seen:?}, {} clicks, {} actions",
        w.report.clicked, w.report.ran
    );
    assert!(failures.is_empty(), "crawl closed:\n{}", failures.join("\n"));
}

/// A window started on the keyed crawl fixture with no key anywhere: Key needed, as at a first start.
pub(super) fn key_needed_world<'a>(cx: &'a mut TestAppContext, dir: &Path) -> World<'a> {
    let data = fixture(dir, Some(K1));
    let (view, vcx) = start(cx, env(dir, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(vcx);
    World {
        view,
        cx: vcx,
        data,
        key: Some(Key::parse(K1).unwrap()),
        report: Report::default(),
        last: String::new(),
        done: BTreeSet::new(),
        under: None,
        back: None,
        names: Vec::new(),
    }
}

/// The crawl's Key needed screen with **Lost the key?** open.
fn key_needed_lost(w: &mut World) {
    let screen = KEY_SCREEN.with_borrow(Clone::clone).unwrap();
    w.go(screen);
    open_key_lost(w);
}

/// Key needed's **Lost the key?**, opened.
pub(super) fn open_key_lost(w: &mut World) {
    w.view.update(w.cx, |a, cx| {
        if !a.key_lost_shown {
            a.toggle_key_lost(cx);
        }
    });
    frames(w.cx);
}

/// Key needed's **Delete this library…** dialog, its plan read.
pub(super) fn open_delete_library(w: &mut World) {
    w.cx.update(|window, cx| w.view.update(cx, |a, cx| a.open_key_lost(window, cx)));
    for _ in 0..100 {
        frames(w.cx);
        let read = w.view.read_with(w.cx, |a, cx| {
            a.start_over.as_ref().is_some_and(|(d, _)| d.read(cx).plan.is_some())
        });
        if read {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The digest sees a library change and its undo puts it back; caches and viewing history aren't in it, and a
/// sealed file compares by what it holds.
#[gpui_kit::test]
fn undo_restores_files(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut w = open_world(cx, dir.path(), Some(K1));
    let before = w.digest();
    assert!(before.iter().any(|e| e.0.ends_with("gallery.json")), "{before:?}");
    assert!(
        !before
            .iter()
            .any(|e| e.0.starts_with("thumbs/") || e.0.starts_with("mezzotint/index")),
        "caches left out: {before:?}"
    );
    let g = first(&mut w);
    let file = w.view.read_with(w.cx, |a, _| {
        a.library.as_ref().unwrap().pictures(&g).unwrap()[0].file.clone()
    });
    w.view
        .update(w.cx, |a, cx| a.apply_edit(Edit::Stars(vec![(g, file, true)]), cx));
    frames(w.cx);
    let starred = w.digest();
    assert_ne!(starred, before, "a star is a library change");
    assert!(
        walk::digest_diff(&before, &starred)
            .iter()
            .all(|l| l.contains("starred.json"))
    );
    w.undo();
    assert_eq!(w.digest(), before, "undo restored what the star wrote");
    // a re-seal of the same content is no change
    let check = w.data.join("key-check");
    let held = mezzotint_core::stored::read_stored(&check, w.key.as_ref()).unwrap();
    mezzotint_core::stored::write_stored(&check, &held, w.key.as_ref()).unwrap();
    assert_eq!(w.digest(), before, "compared by what the sealed file holds");
}

/// Cancelling Export leaves the picks as they were, as Tag… does (it used to end picking as the dialog opened).
#[gpui_kit::test]
fn export_cancel_keeps_picks(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut w = open_world(cx, dir.path(), None);
    picking_galleries(&mut w);
    let before = w.place();
    assert!(before.selection.iter().any(|s| s.starts_with("gallery:")), "{before:?}");
    w.cx.update(|window, cx| actions::run("galleries.export", window, cx));
    frames(w.cx);
    let open = w.place();
    assert_eq!(open.overlays, vec!["export"], "{open:?}");
    assert_eq!(open.selection, before.selection, "the picks stay while it asks");
    w.press("escape");
    assert_eq!(w.place(), before, "Esc closed Export and the picks are still there");
}
