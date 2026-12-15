//! What stays of Help in the window (ADR 0036): the guide opened on the site, the cheat-sheet, the welcome and the
//! update card, tooltips from the registry, and Show me's ring (tours, Search settings).
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, Entity, Focusable as _, Pixels, TestAppContext, VisualTestContext, px, size};
use mezzotint_app::actions::{ACTIONS, Group, ScreenKind, cheat_rows};
use mezzotint_app::app::{KEY_UNUSED, MezzotintApp, Screen};
use mezzotint_app::showme::Place;
use mezzotint_app::showme::{Anchors, NOT_ON_SCREEN, Placed, RING_FOR};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use serde_json::{Value, json};
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            // the app isn't inside gpui-kit's Root, which would forget the last frame's text
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// A plain library with one gallery, open, its engine started.
fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(
        view.read_with(cx, |app, _| app.downloads_view.is_some()),
        "the engine started"
    );
    (view, cx)
}

fn show_me(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, place: Place, id: &'static str) {
    view.update(cx, |app, cx| app.show(place, id, cx));
    frames(cx);
}

fn in_window(cx: &mut VisualTestContext, b: Bounds<Pixels>) -> bool {
    let window = cx.update(|window, _| Bounds::new(gpui_kit::point(px(0.), px(0.)), window.viewport_size()));
    window.contains(&b.origin) && window.contains(&b.bottom_right())
}

fn placed(cx: &mut VisualTestContext, id: &str) -> Option<Placed> {
    cx.update(|_, cx| cx.try_global::<Anchors>().and_then(|a| a.placed.get(id).copied()))
}

fn ring(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.update(|_, cx| cx.try_global::<Anchors>().and_then(|a| a.ring))
}

/// Every `.rs` file under `src/`, folders too, as one text.
fn source() -> String {
    fn read(dir: &Path, all: &mut String) {
        for f in std::fs::read_dir(dir).unwrap() {
            let path = f.unwrap().path();
            if path.is_dir() {
                read(&path, all);
            } else if path.extension().is_some_and(|e| e == "rs") {
                all.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut all = String::new();
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
    all
}

/// The text of each call to `name(` in `all`, up to its closing parenthesis.
fn calls<'a>(all: &'a str, name: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut rest = all;
    let open = format!("{name}(");
    while let Some(at) = rest.find(&open) {
        let start = at + open.len();
        let mut depth = 1;
        let end = rest[start..]
            .char_indices()
            .find_map(|(i, c)| {
                depth += match c {
                    '(' => 1,
                    ')' => -1,
                    _ => 0,
                };
                (depth == 0).then_some(start + i)
            })
            .unwrap();
        // not the definition itself
        if !rest[..at].ends_with("fn ") {
            found.push(&rest[start..end]);
        }
        rest = &rest[end..];
    }
    found
}

#[test]
fn registry_buttons_use_registry_tooltips() {
    let all = source();
    let literal = regex::Regex::new(r#""([^"]*)""#).unwrap();
    let labels: Vec<&str> = ACTIONS.iter().map(|d| d.label).collect();
    let icon_buttons = calls(&all, "icon_button");
    assert!(icon_buttons.len() >= 5, "icon buttons are found");
    for call in icon_buttons {
        for c in literal.captures_iter(call) {
            assert!(
                !labels.contains(&&c[1]),
                "icon_button({call}) names the registry's \"{}\": use action_button",
                &c[1]
            );
        }
    }
    let mut actions = calls(&all, "action_button");
    actions.extend(calls(&all, "action_toggle"));
    assert!(actions.len() >= 8, "action buttons are found");
    // `action_toggle` hands its id on to `action_button`: a call with no literal at all forwards one
    for call in actions.into_iter().filter(|c| c.contains('"')) {
        let id = literal
            .captures_iter(call)
            .map(|c| c.get(1).unwrap().as_str())
            .find(|s| s.contains('.'))
            .unwrap_or_else(|| panic!("action_button({call}) names an action id"));
        assert!(mezzotint_app::actions::find(id).is_some(), "{id} isn't in the table");
    }
}

#[gpui_kit::test]
fn ring_drawn_then_gone(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    show_me(&view, cx, Place::Downloads, "box-options");
    let target = placed(cx, "box-options").unwrap();
    let r = ring(cx).expect("ringed");
    assert!(
        r.contains(&target.bounds.origin) && r.contains(&target.bounds.bottom_right()) && r != target.bounds,
        "{r:?} wraps {target:?}"
    );
    cx.executor().advance_clock(RING_FOR);
    frames(cx);
    assert_eq!(ring(cx), None, "gone after RING_FOR");
    assert!(view.read_with(cx, |app, _| app.ring.is_none()));
    // a click takes it away sooner
    show_me(&view, cx, Place::Downloads, "box-options");
    assert!(ring(cx).is_some());
    cx.update(|window, cx| window.click("box-options", cx));
    frames(cx);
    assert_eq!(ring(cx), None, "gone on a click");
    // and so does a key
    show_me(&view, cx, Place::Downloads, "box-options");
    assert!(ring(cx).is_some());
    cx.simulate_keystrokes("a");
    frames(cx);
    assert_eq!(ring(cx), None, "gone on a key");
}

#[gpui_kit::test]
fn ring_scrolls_settings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    cx.simulate_resize(size(px(900.), px(280.)));
    // on its own page, below the fold
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Privacy, cx);
    });
    frames(cx);
    let before = placed(cx, "quick-hide-key").unwrap();
    assert!(
        !in_window(cx, before.visible),
        "below the fold to start with: {before:?}"
    );
    // and from another page: Show me opens Privacy first
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Appearance, cx);
    });
    frames(cx);
    assert!(placed(cx, "quick-hide-key").is_none(), "not on Appearance");
    show_me(&view, cx, Place::Settings, "quick-hide-key");
    let after = placed(cx, "quick-hide-key").unwrap();
    assert!(in_window(cx, after.bounds), "scrolled into the window: {after:?}");
    assert!(ring(cx).is_some());
    assert!(view.read_with(cx, |app, _| app.notice.is_none()));
}

#[gpui_kit::test]
fn ring_not_drawn_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    show_me(&view, cx, Place::Settings, "blur");
    assert!(ring(cx).is_some());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(ring(cx), None, "only the cover");
    assert!(placed(cx, "blur").is_none(), "nothing named under the cover");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let r = ring(cx).expect("still placed");
    assert_eq!(
        r,
        placed(cx, "blur").unwrap().bounds.dilate(px(4.)),
        "at this frame's bounds"
    );
    // expired under the cover: nothing when it comes down
    view.update(cx, MezzotintApp::toggle_hidden);
    cx.executor().advance_clock(RING_FOR);
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(ring(cx), None);
}

#[gpui_kit::test]
fn missing_target_says_so(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.show(Place::Galleries, "no-such-control", cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Galleries);
    assert!(view.read_with(cx, |app, _| app.notice.is_some()));
    assert_eq!(ring(cx), None);
    assert!(view.read_with(cx, |app, _| app.ring.is_none()));
    assert_eq!(
        view.read_with(cx, |app, _| app.notice.clone()).as_deref(),
        Some(NOT_ON_SCREEN)
    );
    // the next Show me takes the notice away
    show_me(&view, cx, Place::Galleries, "nav-galleries");
    assert!(view.read_with(cx, |app, _| app.notice.is_none()));
}

/// A Show me miss doesn't take the place of the key warning, which is said once a session.
#[gpui_kit::test]
fn missing_target_keeps_key_warning(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    let notice = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |app, _| app.notice.clone()).map(|n| n.to_string())
    };
    assert_eq!(notice(&view, cx).as_deref(), Some(KEY_UNUSED));
    view.update(cx, |app, cx| app.show(Place::Galleries, "no-such-control", cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.ring.is_none()));
    assert_eq!(notice(&view, cx).as_deref(), Some(KEY_UNUSED));
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

/// Every text painted in the last frame, one per line.
fn painted(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn exists(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frames(cx);
}

/// `secondary-<key>` as the test platform types it.
fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        gpui_kit::OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

/// A click in the middle of the control named `id` for Show me, as the pointer would.
fn click_anchor(cx: &mut VisualTestContext, id: &str) {
    let at = placed(cx, id).unwrap_or_else(|| panic!("{id} drawn")).visible.center();
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    frames(cx);
}

#[gpui_kit::test]
fn cheat_sheet_this_screen_first(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "?");
    assert!(exists(cx, "cheat-sheet"));
    let search_keys = cx.update(|window, _| {
        cheat_rows(Group::Galleries, "", window)
            .into_iter()
            .find(|r| r.1 == "Search galleries")
            .unwrap()
            .0
    });
    assert!(painted(cx).lines().any(|l| l == search_keys), "{search_keys} shown");
    let (here, everywhere) = cx.update(|window, _| {
        (
            window.find("cheat-Galleries").bounds().top(),
            window.find("cheat-Everywhere").bounds().top(),
        )
    });
    assert!(here < everywhere, "this screen's keys first");
    // a click into the sheet's search, then typing
    click(cx, "cheat-search");
    cx.simulate_input("star");
    frames(cx);
    assert!(!exists(cx, "cheat-Galleries"));
    let shown = painted(cx);
    assert!(
        shown.lines().any(|l| l == "Starred") && !shown.lines().any(|l| l == "Quit"),
        "{shown}"
    );
    keys(cx, "escape");
    assert!(!exists(cx, "cheat-sheet"));
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet));
    assert_eq!(screen(&view, cx), Screen::Galleries);
    // `?` again closes it too, and it opens empty
    keys(cx, "?");
    assert!(view.read_with(cx, |app, cx| {
        app.cheat.as_ref().unwrap().input.read(cx).value().is_empty()
    }));
    keys(cx, "?");
    assert!(!exists(cx, "cheat-sheet"));
}

/// The galleries grid has the keyboard (Select, then Done), as M13 makes the rule: the sheet still takes Esc, keys
/// don't reach the screen under it, and closing hands the keyboard back to the grid.
#[gpui_kit::test]
fn cheat_sheet_takes_the_keyboard(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = view.read_with(cx, |app, _| app.galleries.clone()).unwrap();
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::StartSelect), cx));
    frames(cx);
    click(cx, "select-done");
    let grid_focused = |cx: &mut VisualTestContext| cx.update(|window, cx| grid.read(cx).focus.is_focused(window));
    assert!(grid_focused(cx), "the grid has the keyboard");
    keys(cx, "?");
    assert!(exists(cx, "cheat-sheet"));
    // Ctrl+F would put the cursor in the galleries search behind the card
    let find = secondary("f", cx);
    keys(cx, &find);
    let search = grid.read_with(cx, |g, _| g.search.clone());
    assert!(!cx.update(|window, cx| search.read(cx).focus_handle(cx).is_focused(window)));
    keys(cx, "escape");
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet), "Esc closed it");
    assert!(!exists(cx, "cheat-sheet"));
    assert!(grid_focused(cx), "the keyboard went back to the grid");
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

/// A short window: the card fits inside it and scrolls, title and search in view.
#[gpui_kit::test]
fn cheat_sheet_fits_a_short_window(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (_view, cx) = open(cx, &data, d.path());
    cx.simulate_resize(size(px(1000.), px(480.)));
    keys(cx, "?");
    let search = cx.update(|window, _| window.find("cheat-search").bounds());
    assert!(in_window(cx, search), "{search:?}");
    let card = cx.update(|window, _| window.find("cheat-sheet").bounds());
    assert!(in_window(cx, card), "{card:?}");
}

#[gpui_kit::test]
fn cheat_sheet_click_outside_goes_no_further(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "?");
    let (tile, card) = cx.update(|window, _| {
        (
            window.find(("gallery-card", 0usize)).bounds().center(),
            window.find("cheat-sheet").bounds(),
        )
    });
    assert!(!card.contains(&tile), "the gallery card is beside the sheet");
    cx.simulate_click(tile, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet));
    assert_eq!(
        screen(&view, cx),
        Screen::Galleries,
        "the click didn't open the gallery"
    );
}

#[gpui_kit::test]
fn cheat_sheet_closes_on_a_click_outside(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "?");
    let (inside, outside) = cx.update(|window, _| {
        let card = window.find("cheat-sheet").bounds();
        (card.center(), gpui_kit::point(card.left() / 2., card.top() + px(10.)))
    });
    cx.simulate_click(inside, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(exists(cx, "cheat-sheet"), "a click on the card keeps it");
    cx.simulate_click(outside, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(
        !view.read_with(cx, |app, _| app.cheat_sheet),
        "a click beside it closes it"
    );
    assert!(!exists(cx, "cheat-sheet"));
}

#[gpui_kit::test]
fn f1_from_a_text_field(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    // into the paste box, above its Options
    let at = cx.update(|window, _| window.find("box-options").bounds().center()) - gpui_kit::point(px(0.), px(60.));
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    frames(cx);
    cx.simulate_input("abc");
    frames(cx);
    keys(cx, "f1");
    assert_eq!(
        cx.opened_url(),
        mezzotint_app::site::url("index"),
        "the guide, in the browser"
    );
}

#[gpui_kit::test]
fn cheat_sheet_before_unlock_only_everywhere(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    keys(cx, "?");
    assert!(view.read_with(cx, |app, _| app.cheat_sheet));
    assert!(exists(cx, "cheat-Everywhere"));
    for group in ["cheat-Galleries", "cheat-Downloads", "cheat-The viewer"] {
        assert!(!exists(cx, group), "{group}");
    }
    // only keys that do something before unlock: Help's, not the screens'
    let shown = painted(cx);
    assert!(shown.lines().any(|l| l == "Help"), "{shown}");
    for label in ["Galleries", "Starred", "Downloads", "Settings"] {
        assert!(!shown.lines().any(|l| l == label), "{label} listed: {shown}");
    }
}

#[gpui_kit::test]
fn cheat_sheet_shows_chosen_hide_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let hide =
        |cx: &mut VisualTestContext| cx.update(|window, _| cheat_rows(Group::Everywhere, "hide", window)[0].0.clone());
    assert_eq!(hide(cx), "`");
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Privacy, cx);
    });
    frames(cx);
    click(cx, "hide-key-f9");
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    keys(cx, "?");
    assert_eq!(hide(cx), "F9");
    assert!(painted(cx).lines().any(|l| l == "F9"), "the Hide now row says F9");
}

#[gpui_kit::test]
fn cheat_sheet_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys(cx, "?");
    assert!(exists(cx, "cheat-sheet"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!exists(cx, "cheat-sheet"), "only the cover");
    // F1, Settings' key and `?` do nothing under the cover
    keys(cx, "f1");
    let settings = secondary(",", cx);
    keys(cx, &settings);
    keys(cx, "?");
    assert!(view.read_with(cx, |app, _| app.cheat_sheet), "`?` didn't reach it");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries, "nothing changed behind the cover");
    assert!(exists(cx, "cheat-sheet"), "back as it was");
    assert_eq!(cx.opened_url(), None, "F1 opened no guide under the cover");
}

#[gpui_kit::test]
fn text_fields_take_typing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    click_anchor(cx, "galleries-search");
    cx.simulate_input("al?");
    frames(cx);
    let grid = view.read_with(cx, |app, _| app.galleries.clone()).unwrap();
    assert_eq!(grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string()), "al?");
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet), "`?` typed");
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    click_anchor(cx, "downloads-box");
    cx.simulate_input("https://example.org/g/1?");
    frames(cx);
    let input = view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).input.clone()
    });
    assert_eq!(
        input.read_with(cx, |s, _| s.value().to_string()),
        "https://example.org/g/1?"
    );
    assert!(!view.read_with(cx, |app, _| app.cheat_sheet));
    assert_eq!(screen(&view, cx), Screen::Downloads);
}

#[gpui_kit::test]
fn viewer_key_panel_from_registry(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(
        !cx.update(|_, cx| gpui_kit::component::ActiveTheme::theme(cx).is_dark()),
        "the Light theme"
    );
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, cx| {
            app.pictures.as_ref().is_some_and(|p| !p.read(cx).items.is_empty())
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()));
    keys(cx, "?");
    assert!(exists(cx, "viewer-key-list"));
    assert!(!exists(cx, "cheat-sheet"), "the viewer keeps its own list");
    let shown = painted(cx);
    let rows = cx.update(|window, _| cheat_rows(Group::Viewer, "", window));
    assert!(
        !shown.contains("in the folder"),
        "no plain viewer row in the viewer's list"
    );
    for def in ACTIONS
        .iter()
        // the plain viewer's rows are its own, never in the library viewer's list (the guide lists them)
        .filter(|d| d.group == Group::Viewer && !d.keys.is_empty() && !d.applies.contains(&ScreenKind::Loose))
    {
        let (keys, _, _) = rows
            .iter()
            .find(|r| r.1 == def.label)
            .unwrap_or_else(|| panic!("{} has a row", def.id));
        assert!(shown.lines().any(|l| l == def.description), "{}'s row", def.id);
        assert!(shown.lines().any(|l| l == keys), "{}'s keys {keys}", def.id);
    }
    // the panel's colours are the viewer's fixed dark ones (look.rs), whatever the theme: tests/smoke.rs checks the
    // pixels of viewer-keys.png in Light
}

/// An empty plain library, open, its engine started.
fn open_empty<'a>(cx: &'a mut TestAppContext, d: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(d, None, &[]);
    open(cx, &data, d)
}

/// What a registry button's tooltip shows: its text (the button's description) and the key its `Kbd` finds, found
/// the way gpui-kit's tooltip finds it. The tooltip itself draws through gpui-kit's Root, which these tests don't
/// wrap the app in, so it is read from the same parts rather than hovered.
fn tooltip(cx: &mut VisualTestContext, id: &'static str, action: &str) -> (Option<String>, String) {
    let def = mezzotint_app::actions::find(action).unwrap();
    cx.update(|window, _| {
        let text = window.find(id).description().map(str::to_string);
        let bound = gpui_kit::component::kbd::Kbd::binding_for_action(&*(def.make)(), def.context, window);
        assert!(bound.is_some(), "{action} has a key for the tooltip's Kbd");
        let keys = cheat_rows(def.group, "", window)
            .into_iter()
            .find(|r| r.1 == def.label)
            .unwrap()
            .0;
        (text, keys)
    })
}

#[gpui_kit::test]
fn tooltip_shows_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let (text, keys) = tooltip(cx, "nav-settings", "app.settings");
    assert_eq!(text.as_deref(), Some("Settings"));
    let want = match cx.update(|_, cx| cx.platform_info().os) {
        gpui_kit::OperatingSystem::Mac => "⌘,",
        _ => "Ctrl+,",
    };
    assert_eq!(keys, want);
    assert_eq!(
        cx.update(|window, _| window.find("nav-settings").label().map(str::to_string))
            .as_deref(),
        Some("Settings"),
        "named from the table too"
    );
    // the viewer's star still says P
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, cx| {
            app.pictures.as_ref().is_some_and(|p| !p.read(cx).items.is_empty())
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()));
    let (text, keys) = tooltip(cx, "viewer-star", "viewer.star");
    assert_eq!((text.as_deref(), keys.as_str()), (Some("Star"), "P"));
}

/// Blur's switch is in the sidebar's Privacy popover, named from the action table and showing whether it is on.
#[gpui_kit::test]
fn blur_switch_in_privacy(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let state = |cx: &mut VisualTestContext| cx.update(|window, _| window.find("blur-toggle-quick").checked());
    click(cx, "privacy");
    assert_eq!(state(cx), Some(false));
    click(cx, "blur-toggle-quick");
    assert!(view.read_with(cx, |app, _| app.prefs.blur));
    assert_eq!(state(cx), Some(true), "the popover stays open on a switch");
}

#[gpui_kit::test]
fn help_links_open_the_guide(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    // the archive tick and its ? sit under the box's Options
    click(cx, "box-options");
    frames(cx);
    assert_eq!(
        cx.update(|window, _| window.find("help-archive").label().map(str::to_string))
            .as_deref(),
        Some("Guide: Downloading")
    );
    click(cx, "help-archive");
    assert_eq!(cx.opened_url(), mezzotint_app::site::url("downloading"));
    assert_eq!(screen(&view, cx), Screen::Downloads, "the window stays where it was");
    // Settings › Security's, below its rows
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Security, cx);
    });
    frames(cx);
    common::settings_into_view(cx, "help-encryption");
    click(cx, "help-encryption");
    assert_eq!(cx.opened_url(), mezzotint_app::site::url("encryption"));
}

/// The guide opens on a click only, never under quick-hide's cover: the opener refuses there whatever asks it.
#[gpui_kit::test]
fn guide_not_opened_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::Help), cx));
    let page = mezzotint_app::actions::OpenHelp { page: "privacy".into() };
    cx.update(|window, cx| window.dispatch_action(Box::new(page), cx));
    frames(cx);
    assert_eq!(cx.opened_url(), None, "nothing opened under the cover");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    keys(cx, "f1");
    assert_eq!(cx.opened_url(), mezzotint_app::site::url("index"));
}

#[gpui_kit::test]
fn empty_guides_offer_one_step(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_empty(cx, d.path());
    assert!(exists(cx, "empty-galleries"));
    click(cx, "go-downloads");
    assert_eq!(screen(&view, cx), Screen::Downloads);
    // Downloads' button puts the cursor in the box
    assert!(exists(cx, "empty-downloads"));
    let input = view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).input.clone()
    });
    click(cx, "empty-paste");
    assert!(cx.update(|window, cx| input.read(cx).focus_handle(cx).is_focused(window)));
    assert!(!exists(cx, "watch-hint"), "nothing finished, so nothing to watch");
    click(cx, "learn-downloading");
    assert_eq!(cx.opened_url(), mezzotint_app::site::url("downloading"));
    // Starred's opens Galleries
    view.update(cx, |app, cx| app.go(Screen::Starred, cx));
    frames(cx);
    for _ in 0..50 {
        if exists(cx, "empty-starred") {
            break;
        }
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(cx, "open-galleries");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    // with nothing watched, Show me's Watching rings the empty list, where Watch will be
    show_me(&view, cx, Place::Downloads, "watching");
    assert!(exists(cx, "empty-downloads"));
    assert!(placed(cx, "watching").is_some(), "Watching's Show me has a target");
    assert!(view.read_with(cx, |app, _| app.notice.is_none()));
    // Sites is its own screen: Show me goes there
    show_me(&view, cx, Place::Sites, "sites");
    assert_eq!(screen(&view, cx), Screen::Sites);
    assert!(view.read_with(cx, |app, _| app.notice.is_none()));
    // Sites with no files of the owner's says where they go
    for _ in 0..50 {
        if exists(cx, "sites-none-own") {
            break;
        }
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(cx, "sites-own-help");
    assert_eq!(cx.opened_url(), mezzotint_app::site::url("sites"));
}

#[gpui_kit::test]
fn ring_cleared_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, _| app.downloads_view.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    show_me(&view, cx, Place::Settings, "blur");
    assert!(view.read_with(cx, |app, _| app.ring.is_some()));
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(
        matches!(screen(&view, cx), Screen::KeyNeeded { .. }),
        "locked: {:?}",
        screen(&view, cx)
    );
    assert!(
        view.read_with(cx, |app, _| app.ring.is_none()),
        "nothing of the library rings after a lock"
    );
    assert_eq!(ring(cx), None);
}

/// `prefs.json` as saved, read raw (sealed with `key` when given), once the background save has `done`.
fn saved_prefs(data: &Path, key: Option<&str>, cx: &mut VisualTestContext, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..100 {
        cx.run_until_parked();
        let key = key.map(|k| Key::parse(k).unwrap());
        let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, key).unwrap();
        let raw: Value = lib.read_own_json("prefs.json", Value::Null).unwrap();
        if done(&raw) {
            return raw;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("prefs.json never reached the state");
}

/// A plain library with one gallery whose `prefs.json` holds `prefs`.
fn with_prefs(dir: &Path, prefs: &str) -> std::path::PathBuf {
    let data = library(dir, None, &[("alpha", 2)]);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(data.join("mezzotint/prefs.json"), prefs).unwrap();
    data
}

fn reopen(view: &Entity<MezzotintApp>, data: &Path, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| app.open(data.to_path_buf(), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some() && !app.busy));
}

const WELCOME: &str = "Welcome to Mezzotint";

#[gpui_kit::test]
fn welcome_only_after_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    assert!(!exists(cx, "welcome") && !painted(cx).contains(WELCOME));
    // Help before the key: the guide in the browser, and still no welcome
    click(cx, "startup-help");
    assert_eq!(cx.opened_url(), mezzotint_app::site::url("index"));
    assert!(!exists(cx, "welcome"));
    click(cx, "key-field");
    cx.simulate_input(K1);
    frames(cx);
    click(cx, "try-again");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert!(exists(cx, "welcome") && painted(cx).contains(WELCOME));
}

#[gpui_kit::test]
fn welcome_skip_remembered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    {
        let lib = OpenLibrary::open(data.clone(), &|_: &str| None, Some(Key::parse(K1).unwrap())).unwrap();
        let other = json!({ "sites": { "example.com": { "pace": 9 } }, "appearance": { "theme": "dark" } });
        lib.save_own_json("prefs.json", &other).unwrap();
    }
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    assert!(exists(cx, "welcome"));
    click(cx, "welcome-start");
    assert!(!exists(cx, "welcome"), "gone at once");
    assert_eq!(screen(&view, cx), Screen::Galleries, "Skip stays put");
    let raw = saved_prefs(&data, Some(K1), cx, |v| v["welcomed"] == json!(true));
    assert_eq!(
        raw["sites"],
        json!({ "example.com": { "pace": 9 } }),
        "the engine's key kept"
    );
    assert_eq!(raw["appearance"]["theme"], json!("dark"));
    assert_eq!(
        raw["lastVersion"],
        json!(mezzotint_core::update::CURRENT),
        "the first run's version with it"
    );
    assert!(mezzotint_core::sealed::is_sealed(
        &std::fs::read(data.join("mezzotint/prefs.json")).unwrap()
    ));
    reopen(&view, &data, cx);
    assert!(!exists(cx, "welcome") && !exists(cx, "whats-new-notice"));
    // Take the tour starts the first look, and counts as seen too
    let d2 = tempfile::tempdir().unwrap();
    let plain = library(d2.path(), None, &[("alpha", 1)]);
    reopen(&view, &plain, cx);
    click(cx, "welcome-tour");
    assert_eq!(
        view.read_with(cx, |a, _| a.tour.as_ref().map(|t| t.tour.id)),
        Some("first-look")
    );
    assert!(!exists(cx, "welcome"));
    saved_prefs(&plain, None, cx, |v| v["welcomed"] == json!(true));
}

#[gpui_kit::test]
fn welcome_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(exists(cx, "welcome"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        !exists(cx, "welcome") && !painted(cx).contains(WELCOME),
        "only the cover"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(exists(cx, "welcome"), "back as it was");
}

#[gpui_kit::test]
fn welcome_names_chosen_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    // the key is a keycap beside the words, never a backtick lost in the sentence
    assert!(exists(cx, "welcome-hide-key"));
    let text = painted(cx);
    assert!(text.contains("to cover the window at once"), "{text}");
    assert!(!text.contains("Press the ` key"), "{text}");
    let d2 = tempfile::tempdir().unwrap();
    let f9 = with_prefs(d2.path(), r#"{"hideKey":"F9"}"#);
    reopen(&view, &f9, cx);
    assert!(exists(cx, "welcome-hide-key"));
    assert!(painted(cx).contains("F9"), "{}", painted(cx));
}

/// The cover key on the welcome is a keycap at least 2 rem wide, named ("Backtick" and the key), never a 2 px tick
/// in a sentence (M32 review finding 3).
#[gpui_kit::test]
fn welcome_hide_key_readable(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (_view, cx) = open(cx, &data, d.path());
    let (cap, rem) = cx.update(|window, cx| {
        window.render_frame(cx);
        (window.find("welcome-key-0").bounds(), window.rem_size())
    });
    assert!(cap.size.width >= rem * 2., "{cap:?}");
    assert!(painted(cx).contains("Backtick (`)"), "{}", painted(cx));
}

/// The cover draws the clock and nothing else: no line naming the key that lifts it (owner, 2026-12-11), so it
/// tells an onlooker nothing, not even the program's name.
#[gpui_kit::test]
fn cover_shows_only_the_clock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(exists(cx, "cover"));
    assert!(!exists(cx, "cover-hint") && !exists(cx, "cover-key"));
    let text = cx.update(|window, cx| {
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect::<Vec<_>>()
    });
    // the clock is plain text, not a labelled one: nothing labelled is drawn
    assert!(text.is_empty(), "nothing but the clock: {text:?}");
}

/// The welcome has one primary button (review 2026-12-02): no Import pictures… of its own (the empty Galleries under
/// it has one), and while it shows the empty state's Go to Downloads is drawn outline (`WelcomeUp`).
#[gpui_kit::test]
fn welcome_has_one_primary(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_empty(cx, d.path());
    frames(cx);
    assert!(exists(cx, "welcome") && exists(cx, "go-downloads"));
    assert!(!exists(cx, "welcome-import"));
    assert!(cx.update(|_, cx| mezzotint_app::chrome::welcome_up(cx)));
    click(cx, "welcome-start");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.prefs.welcomed));
    assert!(!cx.update(|_, cx| mezzotint_app::chrome::welcome_up(cx)));
}

/// The empty Galleries screen's Import pictures… goes to the Import screen.
#[gpui_kit::test]
fn empty_galleries_import(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open_empty(cx, d.path());
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    click(cx, "import-pictures");
    assert_eq!(screen(&view, cx), Screen::Import);
}

/// After an update the card says so once: **Dismiss** or **What's new** (that version's notes on the site) marks this
/// version seen. A first run shows nothing and holds this version, written with the next save.
#[gpui_kit::test]
fn whats_new_once(cx: &mut TestAppContext) {
    let now = json!(mezzotint_core::update::CURRENT);
    let d = tempfile::tempdir().unwrap();
    let data = with_prefs(d.path(), r#"{"welcomed":true,"lastVersion":"0.0.1","blur":true}"#);
    let (view, cx) = open(cx, &data, d.path());
    let card = format!("Updated to {}", mezzotint_core::update::CURRENT);
    assert!(exists(cx, "whats-new-notice") && painted(cx).contains(&card));
    assert!(!exists(cx, "welcome"));
    click(cx, "whats-new-dismiss");
    assert!(!exists(cx, "whats-new-notice"));
    assert_eq!(cx.opened_url(), None, "Dismiss opens nothing");
    let raw = saved_prefs(&data, None, cx, |v| v["lastVersion"] == now);
    assert_eq!(raw["blur"], json!(true));
    reopen(&view, &data, cx);
    assert!(!exists(cx, "whats-new-notice"), "once");
    // its button opens this version's notes, and counts as seen
    let d2 = tempfile::tempdir().unwrap();
    let older = with_prefs(d2.path(), r#"{"welcomed":true,"lastVersion":"0.0.1"}"#);
    reopen(&view, &older, cx);
    click(cx, "whats-new-open");
    assert_eq!(
        cx.opened_url(),
        mezzotint_app::site::url(&format!("whats-new#{}", mezzotint_core::update::CURRENT))
    );
    saved_prefs(&older, None, cx, |v| v["lastVersion"] == now);
    // the first run shows nothing and holds this version, written with the next save
    let d3 = tempfile::tempdir().unwrap();
    let first = with_prefs(d3.path(), r#"{"welcomed":true}"#);
    reopen(&view, &first, cx);
    assert!(!exists(cx, "whats-new-notice"));
    view.update(cx, MezzotintApp::toggle_blur);
    saved_prefs(&first, None, cx, |v| v["lastVersion"] == now);
    // nor under the cover
    let d4 = tempfile::tempdir().unwrap();
    let covered = with_prefs(d4.path(), r#"{"welcomed":true,"lastVersion":"0.0.1"}"#);
    reopen(&view, &covered, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!exists(cx, "whats-new-notice"), "not under the cover");
}

#[gpui_kit::test]
fn welcome_before_whats_new(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = with_prefs(d.path(), r#"{"lastVersion":"0.0.1"}"#);
    let (view, cx) = open(cx, &data, d.path());
    assert!(exists(cx, "welcome") && !exists(cx, "whats-new-notice"));
    click(cx, "welcome-start");
    assert!(!exists(cx, "whats-new-notice"), "waits for the next open");
    let raw = saved_prefs(&data, None, cx, |v| v["welcomed"] == json!(true));
    assert_eq!(raw["lastVersion"], json!("0.0.1"), "not seen yet");
    reopen(&view, &data, cx);
    assert!(exists(cx, "whats-new-notice") && !exists(cx, "welcome"));
}

/// The Locked screen answers its one question in place: the guide can't open while locked, so a line under the
/// passphrase field points at **Use the recovery key** just below it. Only a library with a passphrase shows it.
#[gpui_kit::test]
fn locked_forgot_passphrase(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    {
        let (view, cx) = start(
            cx,
            env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
        );
        frames(cx);
        view.update(cx, MezzotintApp::lock);
        frames(cx);
        assert!(!exists(cx, "forgot-passphrase"), "no passphrase, nothing to forget");
    }
    let fast = mezzotint_core::passphrase::Params { m_kib: 64, t: 1, p: 1 };
    let key = mezzotint_core::key::Key::parse(K1).unwrap();
    mezzotint_core::passphrase::set(&data, &key, "a passphrase to forget", fast).unwrap();
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(painted(cx).contains(mezzotint_app::screens::FORGOT_PASSPHRASE));
    assert!(exists(cx, "key-use-recovery"), "the way it points at is there");
    // and it goes once the field takes the recovery key
    click(cx, "key-use-recovery");
    assert!(!exists(cx, "forgot-passphrase"));
    assert_eq!(cx.opened_url(), None, "nothing opened while locked");
}

/// The threat model (docs/security/threat-model.md) is the long form of the guide's Encryption page: the facts they
/// share read the same in both, and match the code. One changing alone is the likely failure (ADR 0027).
#[test]
fn threat_model_matches_guide() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let model = std::fs::read_to_string(root.join("docs/security/threat-model.md")).unwrap();
    let body = std::fs::read_to_string(root.join("docs/guide/encryption.md")).unwrap();
    let p = mezzotint_core::passphrase::DEFAULT;
    let argon = format!("Argon2id (m {} MiB, t {}, p {})", p.m_kib / 1024, p.t, p.p);
    let magic = std::str::from_utf8(mezzotint_core::sealed::SEALED_MAGIC).unwrap();
    let shared = [
        argon.as_str(),
        "AES-256-GCM",
        magic,
        "no reset and no back door",
        "A forgotten passphrase can't be recovered",
        "how many files it holds",
        "swap",
        "SSDs especially",
        "can try passphrases against it",
        "a new passphrase is at least 12 characters",
    ];
    // both wrap lines with a newline: compare with spaces folded
    let fold = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (model, body) = (fold(&model), fold(&body));
    for fact in shared {
        assert!(body.contains(fact), "the guide's encryption page lacks {fact:?}");
        assert!(model.contains(fact), "the threat model lacks {fact:?}");
    }
    assert!(model.contains("only on Mezzotint's own website"));
}
