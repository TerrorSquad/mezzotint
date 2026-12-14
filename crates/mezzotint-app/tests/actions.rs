//! The action registry in the window: what runs where, and that a key and a click take one path.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable as _, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::actions::{self, ACTIONS, Group};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::listing::SearchState;
use mezzotint_core::edits::Edit;
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn app<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    (view, cx)
}

/// `secondary-<key>` as the test platform types it.
fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

fn run(id: &str, cx: &mut VisualTestContext) -> bool {
    let ran = cx.update(|window, cx| actions::run(id, window, cx));
    frames(cx);
    ran
}

fn available(cx: &mut VisualTestContext) -> Vec<&'static str> {
    cx.update(|window, cx| actions::available(window, cx).iter().map(|d| d.id).collect())
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |a, _| a.screen.clone())
}

#[cfg(feature = "plugins")]
fn choosing(a: &MezzotintApp) -> Option<String> {
    a.choosing.map(|c| format!("{c:?}"))
}

#[cfg(not(feature = "plugins"))]
fn choosing(_: &MezzotintApp) -> Option<String> {
    None
}

/// What an action on the Galleries screen can change.
#[derive(Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
struct Seen {
    zoom: u16,
    screen: Screen,
    hidden: bool,
    cheat_sheet: bool,
    palette: bool,
    blur: bool,
    selecting: bool,
    search_focused: bool,
    /// The filter bar shows.
    filter: bool,
    /// Something to undo, something to redo.
    history: (bool, bool),
    /// Clear what I've seen, Start over or Open rebuild file… is asking first.
    asking: bool,
    /// Import from or Export to's chooser shows.
    choosing: Option<String>,
    /// What the library shows: hidden galleries revealed, safe mode.
    shown: (bool, bool),
    /// Hidden from screen sharing.
    sharing: bool,
    /// Pause everything is on.
    paused_all: bool,
    /// The toast showing (Copy details says it copied).
    toast: Option<String>,
    /// Which library is open (its address in memory): Switch library… opens another.
    library: Option<usize>,
    /// The ☰ menu is open.
    app_menu: bool,
    /// The sidebar is folded away.
    folded: bool,
    /// The last page opened in the browser (the guide).
    opened: Option<String>,
    /// The Tours card shows.
    tours_card: bool,
}

fn seen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Seen {
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let search = grid.read_with(cx, |g, _| g.search.clone());
    let search_focused = cx.update(|window, cx| search.read(cx).focus_handle(cx).is_focused(window));
    let opened = cx.opened_url();
    view.read_with(cx, |a, cx| Seen {
        screen: a.screen.clone(),
        hidden: a.hidden,
        cheat_sheet: a.cheat_sheet,
        palette: a.palette.is_some(),
        blur: a.prefs.blur,
        zoom: a.prefs.appearance.zoom.get(),
        selecting: grid.read(cx).selecting,
        search_focused,
        filter: grid.read(cx).ui.shown(&grid.read(cx).filter.query),
        history: (a.undo.can_undo(), a.undo.can_redo()),
        asking: a.clear_seen_ask || a.start_over.is_some() || a.rebuild.is_some(),
        choosing: choosing(a),
        shown: a.library.as_ref().map_or((false, false), |l| {
            let s = l.shown();
            (s.reveal, s.safe_only)
        }),
        sharing: a.prefs.privacy.hide_from_sharing,
        paused_all: a.prefs.downloads.pause_all,
        toast: a.toast.as_ref().map(|t| t.text.to_string()),
        library: a.library.as_ref().map(|l| std::sync::Arc::as_ptr(l) as usize),
        app_menu: a.app_menu.is_some(),
        folded: a.prefs.sidebar.folded,
        opened,
        tours_card: a.tours_card,
    })
}

#[gpui_kit::test]
#[allow(clippy::too_many_lines)] // one block per kind of action, each run and checked in turn
fn every_action_dispatches(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    // the ☰ menu's action is handled only where its button is drawn (not on macOS): on here, whatever the system
    cx.update(|_, cx| {
        cx.set_global(mezzotint_app::thumbs::QaKnobs {
            menu_button: Some(true),
            ..Default::default()
        });
    });
    let ids: Vec<&str> = ACTIONS
        .iter()
        .filter(|a| matches!(a.group, Group::Everywhere | Group::Galleries))
        // Quit would end the test; a guide page needs its name (the `?` buttons, tests/help.rs); a saved search's
        // actions need one
        // (tests/filter.rs runs them), a collection's theirs (tests/collections.rs) and a smart folder's theirs
        // (tests/smart.rs)
        .filter(|a| {
            // a tour needs its id (tests/tours.rs starts each)
            !["app.quit", "app.open_help", "help.start_tour"].contains(&a.id)
                && !a.id.starts_with("searches.")
                && !a.id.starts_with("collections.")
                && !a.id.starts_with("smart.")
                // a plugin's actions need one installed, or a file picked (tests/plugins.rs)
                && !a.id.starts_with("plugins.")
                // a rule's own actions need one (tests/rules.rs)
                && !["rules.run_now", "rules.toggle", "rules.delete"].contains(&a.id)
                // Delete now and Empty the Trash need the Trash screen with something in it (tests/trash.rs)
                && !a.id.starts_with("trash.")
                // Clear history… needs History with something in it (tests/history.rs)
                && !a.id.starts_with("history.")
                // Copy for a bug report needs the Log with steps in it (tests/log.rs)
                && !a.id.starts_with("log.")
                // the update check's need it open in this build and a newer release (tests/about.rs)
                && !["about.check_updates", "about.release_notes"].contains(&a.id)
                // Open in browser and Copy address need an address shown in a row (tests/downloads.rs and the other
                // surfaces' tests run them)
                && !a.id.starts_with("address.")
                // the Find screen's need it showing with galleries listed (tests/find_screen.rs runs them)
                && !a.id.starts_with("find.")
                // Lock now needs an encrypted library (tests/onboarding.rs locks one)
                && a.id != "app.lock"
                // only where the system can keep a window out of screen sharing
                && (a.id != "app.hide_from_sharing" || mezzotint_app::sharing::AVAILABLE)
        })
        .map(|a| a.id)
        .collect();
    for id in ids {
        // Galleries' own row starts from another screen
        let from = if id == "app.go_galleries" {
            Screen::Starred
        } else {
            Screen::Galleries
        };
        view.update(cx, |a, cx| {
            a.go(from, cx);
            if a.hidden {
                a.toggle_hidden(cx);
            }
            a.cheat_sheet = false;
            a.tours_card = false;
            a.palette = None;
            // a dialog the last action opened holds the keyboard: closed, as Esc would
            a.tag_editor = None;
            a.regroup = None;
            a.smart_dialog = None;
            a.colour_picker = None;
            a.export = None;
            a.collection_picker = None;
            a.reveal_prompt = None;
            #[cfg(feature = "plugins")]
            {
                a.choosing = None;
            }
            // each zoom action has a step to take: Actual size from 110 %
            a.set_zoom(mezzotint_app::look::Zoom::percent(110), cx);
            a.clear_seen_ask = false;
            a.start_over = None;
            a.rebuild = None;
            a.app_menu = None;
            a.set_reveal(false, cx);
            if a.prefs.safe_mode {
                a.toggle_safe_mode(cx);
            }
            a.galleries.clone().unwrap().update(cx, |g, cx| {
                g.set_selecting(false, cx);
                // Show pictures is offered beside a search that reads
                g.filter = SearchState::default();
                if id == "galleries.show_pictures" {
                    g.filter.edit("alpha");
                }
            });
        });
        cx.update(gpui_kit::Window::blur);
        frames(cx);
        if id == "galleries.leave_select" {
            assert!(run("galleries.select", cx));
        }
        // Esc has something to close only with the cheat-sheet up
        if id == "app.back" {
            assert!(run("app.keys", cx));
        }
        // Go back needs a screen left behind, Go forward one stepped back from
        if id == "app.go_back" || id == "app.go_forward" {
            view.update(cx, |a, cx| a.go(Screen::Trash, cx));
            view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
            frames(cx);
        }
        if id == "app.go_forward" {
            assert!(run("app.go_back", cx));
        }
        // Hide again is there only while hidden galleries are revealed
        if id == "library.hide_again" {
            view.update(cx, |a, cx| a.set_reveal(true, cx));
            frames(cx);
        }
        // Find this colour is there only while Search by look is on
        let looks = id.starts_with("looks.");
        if looks {
            view.update(cx, |a, cx| a.set_looks(true, cx));
            frames(cx);
        }
        if id == "galleries.play_selected" {
            assert!(run("galleries.select", cx));
            cx.update(|window, cx| window.click(("gallery-card", 0usize), cx));
            frames(cx);
        }
        // an entry to take back, or to make again (an edit that changes nothing)
        view.update(cx, |a, cx| match id {
            "edit.undo" => a.undo.record("Nothing".into(), Edit::Stars(Vec::new())),
            "edit.redo" => a.undo.undone("Nothing".into(), Edit::Stars(Vec::new())),
            _ => cx.notify(),
        });
        frames(cx);
        let before = seen(&view, cx);
        assert!(run(id, cx), "{id} is available on Galleries");
        if looks {
            view.update(cx, |a, cx| a.set_looks(false, cx));
        }
        // Switch library… opens the start screen over the open library; back to Galleries, so the rest run on
        let switched = id == "library.switch";
        if switched {
            frames(cx);
            assert!(
                matches!(screen(&view, cx), Screen::Start(_)),
                "{id} opens the start screen"
            );
        }
        assert_ne!(seen(&view, cx), before, "{id} did something");
        if switched {
            view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
            frames(cx);
        }
    }
}

#[gpui_kit::test]
fn library_actions_need_a_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    let ids = available(cx);
    assert!(!ids.contains(&"app.go_starred"));
    assert!(ids.contains(&"app.help") && ids.contains(&"app.keys"), "{ids:?}");
    assert!(!run("app.go_starred", cx));
    assert!(!run("app.no_such_thing", cx));
    // with the cheat-sheet up (so Esc has something to close), what runs is just what it lists before unlock
    assert!(run("app.keys", cx));
    let ids = available(cx);
    for def in ACTIONS.iter().filter(|d| d.group == Group::Everywhere) {
        if def.keys.is_empty() && def.id != "app.quick_hide" {
            continue;
        }
        assert_eq!(
            ids.contains(&def.id),
            actions::BEFORE_UNLOCK.contains(&def.id),
            "{}: BEFORE_UNLOCK is what the root handles then",
            def.id
        );
    }
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
}

#[gpui_kit::test]
fn actions_unavailable_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    assert!(available(cx).contains(&"app.go_downloads"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(available(cx), ["app.quit", "app.quick_hide", "app.panic"]);
    let key = secondary("3", cx);
    cx.simulate_keystrokes(&key);
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries, "nothing changed behind the cover");
}

#[gpui_kit::test]
fn sidebar_click_and_key_agree(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    cx.update(|window, cx| window.click("nav-downloads", cx));
    frames(cx);
    let clicked = screen(&view, cx);
    assert_eq!(clicked, Screen::Downloads);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    let key = secondary("3", cx);
    cx.simulate_keystrokes(&key);
    frames(cx);
    assert_eq!(screen(&view, cx), clicked);
}

#[gpui_kit::test]
fn question_mark_types_in_fields(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    // outside a field `?` opens the cheat-sheet
    cx.simulate_keystrokes("?");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.cheat_sheet));
    view.update(cx, |a, _| a.cheat_sheet = false);
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("a");
    cx.simulate_keystrokes("?");
    frames(cx);
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "a?");
    assert!(!view.read_with(cx, |a, _| a.cheat_sheet), "no cheat-sheet from a field");
}

#[gpui_kit::test]
fn select_all_key_selects_text_in_fields(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("abc");
    let key = secondary("a", cx);
    cx.simulate_keystrokes(&key);
    cx.simulate_input("x");
    frames(cx);
    assert_eq!(
        search.read_with(cx, |s, _| s.value().to_string()),
        "x",
        "the field's text was selected"
    );
}
