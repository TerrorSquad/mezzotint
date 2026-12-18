//! Toolbars, the sidebar and the start screen to taste (ADR 0021): the pure tables, then the window.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::customise::{
    self, Place, SECTIONS, SIDEBAR_REM, SidebarPrefs, StartScreen, Toolbars, candidates, defaults, group_labels, more,
    sections, start as start_of, toolbar,
};
use mezzotint_app::look::{self, Look, TextSize};
use serde_json::{Value, json};
use std::path::Path;

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn toolbar_table() {
    for p in [Place::Galleries, Place::Pictures, Place::Viewer] {
        // nothing saved: today's buttons
        assert_eq!(toolbar(p, None), defaults(p), "{p:?}");
        // every default is a candidate
        for d in defaults(p) {
            assert!(candidates(p).contains(d), "{p:?}: {d}");
        }
        // every candidate is a registry id with an icon
        for c in candidates(p) {
            assert!(
                mezzotint_app::actions::find(c).is_some_and(|d| d.icon.is_some()),
                "{p:?}: {c}"
            );
        }
        // an empty saved list is a bar with none (the owner's choice), not the defaults
        assert_eq!(toolbar(p, Some(&[])), Vec::<&str>::new());
        // unknown ids dropped, repeats dropped, a non-candidate dropped, the rest in the saved order
        let c = candidates(p);
        let saved = strings(&["nope.nothing", c[0], c[0], "app.quit", c[1]]);
        let want: Vec<&str> = [c[0], c[1]].into_iter().take(customise::max_buttons(p)).collect();
        assert_eq!(toolbar(p, Some(&saved)), want, "{p:?}");
        // capped
        let all: Vec<String> = c.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(
            toolbar(p, Some(&all)).len(),
            c.len().min(customise::max_buttons(p)),
            "{p:?}"
        );
        // the More menu is what isn't on the bar, bar and More agreeing
        let bar = toolbar(p, Some(&saved));
        let rest = more(p, &bar);
        for id in &bar {
            assert!(!rest.contains(id), "{p:?}: {id} on both");
        }
        for id in candidates(p) {
            assert!(bar.contains(&id) || rest.contains(&id), "{p:?}: {id} nowhere");
        }
    }
    // Galleries: Select on the bar, Play all and the rest in More, as before
    assert_eq!(defaults(Place::Galleries), ["galleries.select"]);
    // the Pictures bar is full with its fixed controls: its buttons live in More, so the sort reads in full
    assert_eq!(customise::max_buttons(Place::Pictures), 0);
    assert_eq!(
        more(Place::Galleries, defaults(Place::Galleries)),
        mezzotint_app::actions::GALLERIES_MORE
    );
}

#[test]
fn sections_table() {
    let s = SidebarPrefs::default();
    assert_eq!(sections(&s), SECTIONS);
    assert!((SIDEBAR_REM.contains(&s.width_rem)) && (s.width_rem - 14.5).abs() < f32::EPSILON);
    // reordered, one hidden, one unknown
    let s = SidebarPrefs {
        order: strings(&["smart", "nope", "nav.trash", "smart"]),
        hidden: strings(&["nav.starred", "nope"]),
        ..SidebarPrefs::default()
    };
    // the ones the save doesn't name go in after the row they follow by default (Starred, first by default, first)
    assert_eq!(
        sections(&s),
        [
            "nav.home",
            "nav.new",
            "nav.overview",
            "nav.downloads",
            "nav.sites",
            "nav.import",
            "nav.duplicates",
            "smart",
            "nav.trash",
            "nav.rules",
            "nav.plugins",
            "collections"
        ]
    );
    // a save from before Import was a row (and with Saved searches, which became smart folders): Import comes in
    // under Downloads, "searches" is read as not there, and the groups keep their labels
    let before = SidebarPrefs {
        order: strings(&[
            "nav.starred",
            "nav.downloads",
            "nav.duplicates",
            "nav.trash",
            "searches",
            "collections",
            "smart",
        ]),
        hidden: strings(&["searches"]),
        collapsed: strings(&["searches"]),
        ..SidebarPrefs::default()
    };
    assert_eq!(sections(&before), SECTIONS);
    // a save from before Home was a row (M46): Home comes in first, under Galleries, New pictures (M47) after it,
    // and the rest keep their order
    let no_home = SidebarPrefs {
        order: strings(&["nav.trash", "nav.starred", "smart"]),
        ..SidebarPrefs::default()
    };
    assert_eq!(customise::all_sections(&no_home)[..2], ["nav.home", "nav.new"]);
    assert_eq!(
        customise::all_sections(&no_home)
            .iter()
            .position(|id| *id == "nav.trash"),
        Some(2),
        "the saved order follows them"
    );
    assert!(!SECTIONS.contains(&"searches") && before.shows("smart") && !before.is_collapsed("smart"));
    assert!(group_labels(&sections(&before)).is_some());
    // the width is kept inside its range when read
    let wide = SidebarPrefs {
        width_rem: 99.,
        ..SidebarPrefs::default()
    };
    assert!((wide.clamped().width_rem - 22.).abs() < f32::EPSILON);
    let thin = SidebarPrefs {
        width_rem: f32::NAN,
        ..SidebarPrefs::default()
    };
    assert!((thin.clamped().width_rem - 14.5).abs() < f32::EPSILON);
}

#[test]
fn start_screen_table() {
    let all = |_: &StartScreen| true;
    let none = |_: &StartScreen| false;
    let coll = StartScreen::Collection { id: "c1".into() };
    let smart = StartScreen::Smart { id: "s1".into() };
    for s in [
        StartScreen::Galleries,
        StartScreen::Starred,
        StartScreen::Downloads,
        coll.clone(),
        smart.clone(),
    ] {
        assert_eq!(start_of(&s, None, all), s);
    }
    // a collection or smart folder that's gone: Galleries
    assert_eq!(start_of(&coll, None, none), StartScreen::Galleries);
    assert_eq!(start_of(&smart, None, none), StartScreen::Galleries);
    // the top-level ones never go missing
    assert_eq!(start_of(&StartScreen::Starred, None, none), StartScreen::Starred);
    // Last: what was saved, or Galleries with nothing saved, or when it is gone
    assert_eq!(
        start_of(&StartScreen::Last, Some(&StartScreen::Downloads), all),
        StartScreen::Downloads
    );
    assert_eq!(start_of(&StartScreen::Last, None, all), StartScreen::Galleries);
    assert_eq!(start_of(&StartScreen::Last, Some(&coll), none), StartScreen::Galleries);
    // Last of Last is nothing
    assert_eq!(
        start_of(&StartScreen::Last, Some(&StartScreen::Last), all),
        StartScreen::Galleries
    );
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn write_prefs(data: &Path, prefs: &Value) {
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(data.join("mezzotint/prefs.json"), prefs.to_string()).unwrap();
}

fn saved(data: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(data.join("mezzotint/prefs.json")).unwrap()).unwrap()
}

fn wait_saved(data: &Path, cx: &mut VisualTestContext, done: impl Fn(&Value) -> bool) {
    for _ in 0..100 {
        cx.run_until_parked();
        if let Ok(bytes) = std::fs::read(data.join("mezzotint/prefs.json"))
            && let Ok(v) = serde_json::from_slice::<Value>(&bytes)
            && done(&v)
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("prefs.json never reached the state: {}", saved(data));
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// The app opens `data` again from disk, as a restart does (another library in between: one app, one library).
fn restart_with(
    view: &Entity<MezzotintApp>,
    data: &Path,
    other: &Path,
    prefs: Option<&Value>,
    cx: &mut VisualTestContext,
) {
    view.update(cx, |app, cx| app.open(other.to_path_buf(), cx));
    frames(cx);
    // a save the closed library still has in flight lands before anything is written to its prefs
    std::thread::sleep(std::time::Duration::from_millis(150));
    cx.run_until_parked();
    if let Some(prefs) = prefs {
        write_prefs(data, prefs);
    }
    view.update(cx, |app, cx| app.open(data.to_path_buf(), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "reopened");
}

/// Waits for the start screen's own (background) check to land.
fn wait_screen(view: &Entity<MezzotintApp>, want: &Screen, cx: &mut VisualTestContext) {
    for _ in 0..100 {
        frames(cx);
        if screen(view, cx) == *want {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(screen(view, cx), *want);
}

fn restart(view: &Entity<MezzotintApp>, data: &Path, other: &Path, cx: &mut VisualTestContext) {
    restart_with(view, data, other, None, cx);
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn has(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_string();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |a, _| a.screen.clone())
}

fn larger(cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(1024.), px(700.)));
    cx.update(|window, cx| {
        let look = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    frames(cx);
}

/// Every id is whole and on screen.
fn all_on_screen(cx: &mut VisualTestContext, ids: &[String]) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let width = window.viewport_size().width;
        for id in ids {
            let b = window.find(id.clone()).bounds();
            assert!(
                b.left() >= px(0.) && b.right() <= width,
                "{id} off screen: {b:?} in {width:?}"
            );
            assert!(b.size.width > px(12.), "{id} squeezed: {b:?}");
        }
    });
}

/// With the most buttons each bar takes, of the widest candidates, the bars still fit 1024 px at Larger text; and
/// Downloads' and the Log's fixed bars with the widest sidebar.
#[gpui_kit::test]
fn toolbar_fits_full(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let take = |p: Place| -> Vec<String> {
        candidates(p)
            .into_iter()
            .take(customise::max_buttons(p))
            .map(String::from)
            .collect()
    };
    let all = Toolbars {
        galleries: Some(take(Place::Galleries)),
        pictures: Some(take(Place::Pictures)),
        viewer: Some(take(Place::Viewer)),
    };
    view.update(cx, |app, cx| app.set_toolbars(all, cx));
    larger(cx);
    // Galleries: the buttons, Select, and More
    let mut ids: Vec<String> = take(Place::Galleries)
        .iter()
        .map(|id| {
            if id == "galleries.select" {
                "select".into()
            } else {
                format!("bar-{id}")
            }
        })
        .collect();
    ids.push("galleries-more".into());
    all_on_screen(cx, &ids);
    // a gallery, its name the longest a folder may have
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    let mut gallery_ids: Vec<String> = take(Place::Pictures).iter().map(|id| format!("bar-{id}")).collect();
    gallery_ids.extend(
        [
            "pictures-more",
            "picture-view",
            "slideshow",
            "picture-sort",
            "filter-toggle",
        ]
        .map(String::from),
    );
    all_on_screen(cx, &gallery_ids);
    // the viewer
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let mut ids: Vec<String> = take(Place::Viewer)
        .iter()
        .map(|id| match id.as_str() {
            "viewer.star" => "viewer-star".to_string(),
            "viewer.play_pause" => "viewer-play".to_string(),
            "viewer.details" => "viewer-details".to_string(),
            "viewer.fullscreen" => "viewer-fullscreen".to_string(),
            id => format!("viewer-bar-{id}"),
        })
        .collect();
    ids.extend(["viewer-more", "viewer-slideshow", "viewer-mode", "viewer-close"].map(String::from));
    all_on_screen(cx, &ids);
    // the widest sidebar is drawn no wider than leaves the bars their room
    view.update(cx, |app, cx| app.set_sidebar_width(*customise::SIDEBAR_REM.end(), cx));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    all_on_screen(cx, &["select".into(), "galleries-more".into()]);
    // Downloads' bar (History, Log, Retry all, Browser button…) and the Log's (a site, Problems only, Copy)
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    let ids = ["downloads-history", "downloads-log", "downloads-sites", "send-help"];
    all_on_screen(cx, &ids.map(String::from));
    view.update(cx, |app, cx| app.go(Screen::Log, cx));
    frames(cx);
    all_on_screen(cx, &["log-site", "log-problems", "log-copy"].map(String::from));
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    all_on_screen(cx, &gallery_ids);
    // folded away, with the unfold button and the ☰ leading each bar: the bars keep everything on screen
    cx.update(|_, cx| {
        cx.set_global(mezzotint_app::thumbs::QaKnobs {
            menu_button: Some(true),
            ..mezzotint_app::thumbs::QaKnobs::default()
        });
    });
    view.update(cx, MezzotintApp::toggle_sidebar);
    frames(cx);
    let lead = ["sidebar-fold".to_string(), "app-menu".to_string()];
    all_on_screen(cx, &[lead.as_slice(), &gallery_ids].concat());
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    all_on_screen(
        cx,
        &[lead.as_slice(), &["select".into(), "galleries-more".into()]].concat(),
    );
    view.update(cx, MezzotintApp::toggle_sidebar);
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    // the sort reads in full: it never gives way
    cx.update(|window, cx| {
        window.render_frame(cx);
        let sort = window.find("picture-sort").bounds().size.width;
        let rem = window.rem_size();
        assert!(sort >= rem * 10. - px(0.5), "the sort squeezed to {sort:?}");
    });
}

/// Settings' Customise page, tall enough for its sections.
fn on_settings(cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(1280.), px(8000.)));
    click(cx, "nav-settings");
    frames(cx);
    click(cx, "settings-cat-customise");
    frames(cx);
}

/// A toolbar button's ⋯ menu in Settings, opened, and its `row` clicked.
fn bar_menu(cx: &mut VisualTestContext, menu: &'static str, row: &str) {
    click(cx, menu);
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        gpui_kit::test::TestQueryExt::find_all_by_role(&*window, gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some(row))
            .unwrap_or_else(|| panic!("no {row} in {menu}"))
            .bounds()
            .center()
    });
    cx.simulate_click(at, Modifiers::none());
    frames(cx);
}

#[gpui_kit::test]
fn toolbar_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let d2 = tempfile::tempdir().unwrap();
    let other = library(d2.path(), None, &[("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(has(cx, "select"), "Select on the bar by default");
    assert!(!has(cx, "bar-galleries.play_all"));
    on_settings(cx);
    // the More menu's rows wait behind their disclosure
    assert!(!has(cx, "tb-galleries-rest-galleries.play_all"));
    click(cx, "tb-galleries-more");
    // Play all to the bar: it leaves More, Select stays
    click(cx, "tb-galleries-bar-galleries.play_all-add");
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.toolbars.bar(Place::Galleries)),
        ["galleries.select", "galleries.play_all"]
    );
    assert!(has(cx, "tb-galleries-bar-galleries.play_all"), "listed on the bar");
    assert!(!has(cx, "tb-galleries-rest-galleries.play_all"), "and not in More");
    // Select to More
    bar_menu(cx, "tb-galleries-menu-galleries.select", "Move to More");
    assert!(has(cx, "tb-galleries-rest-galleries.select"));
    assert!(!has(cx, "tb-galleries-bar-galleries.select"));
    wait_saved(&data, cx, |p| {
        p["toolbars"]["galleries"] == json!(["galleries.play_all"])
    });
    click(cx, "nav-galleries");
    assert!(!has(cx, "select"), "the bar follows");
    assert!(has(cx, "bar-galleries.play_all"));
    // a restart keeps it
    restart(&view, &data, &other, cx);
    assert!(has(cx, "bar-galleries.play_all") && !has(cx, "select"));
    // Reset
    on_settings(cx);
    click(cx, "tb-galleries-reset");
    assert_eq!(view.read_with(cx, |a, _| a.prefs.toolbars.clone()), Toolbars::default());
    wait_saved(&data, cx, |p| p["toolbars"]["galleries"].is_null());
    click(cx, "nav-galleries");
    assert!(has(cx, "select") && !has(cx, "bar-galleries.play_all"));
}

#[gpui_kit::test]
fn toolbar_order_and_cap(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    // ids this version doesn't know stay on disk through a change
    write_prefs(
        &data,
        &json!({"toolbars": {"galleries": ["galleries.select", "future.thing"]}}),
    );
    let (view, cx) = open(cx, &data, d.path());
    on_settings(cx);
    click(cx, "tb-galleries-more");
    click(cx, "tb-galleries-bar-galleries.play_all-add");
    bar_menu(cx, "tb-galleries-menu-galleries.play_all", "Move up");
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.toolbars.bar(Place::Galleries)),
        ["galleries.play_all", "galleries.select"]
    );
    wait_saved(&data, cx, |p| {
        p["toolbars"]["galleries"] == json!(["galleries.play_all", "galleries.select", "future.thing"])
    });
}

/// A toolbar button dragged by its handle onto another row of its bar takes that row's place, and is saved.
#[gpui_kit::test]
fn toolbar_drag_to_reorder(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    on_settings(cx);
    click(cx, "tb-galleries-more");
    click(cx, "tb-galleries-bar-galleries.play_all-add");
    frames(cx);
    let (from, to) = cx.update(|window, _| {
        (
            window.find("tb-galleries-grip-galleries.play_all").bounds().center(),
            window.find("tb-galleries-bar-galleries.select").bounds().center(),
        )
    });
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(from.x, from.y - px(4.)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.toolbars.bar(Place::Galleries)),
        ["galleries.play_all", "galleries.select"]
    );
    wait_saved(&data, cx, |p| {
        p["toolbars"]["galleries"] == json!(["galleries.play_all", "galleries.select"])
    });
}

#[gpui_kit::test]
fn sidebar_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(has(cx, "nav-trash") && has(cx, "nav-starred"));
    on_settings(cx);
    // hide Trash: the row is gone, its key still opens it
    click(cx, "sb-show-nav.trash");
    assert!(!has(cx, "nav-trash"), "hidden");
    assert!(has(cx, "nav-duplicates"));
    let key = if cfg!(target_os = "macos") { "cmd-4" } else { "ctrl-4" };
    cx.simulate_keystrokes(key);
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Trash);
    // reorder: Duplicates above Downloads
    on_settings(cx);
    click(cx, "sb-up-nav.duplicates");
    click(cx, "sb-up-nav.duplicates");
    click(cx, "sb-up-nav.duplicates");
    assert_eq!(
        view.read_with(cx, |a, _| sections(&a.prefs.sidebar)),
        [
            "nav.home",
            "nav.new",
            "nav.starred",
            "nav.overview",
            "nav.duplicates",
            "nav.downloads",
            "nav.sites",
            "nav.import",
            "nav.rules",
            "nav.plugins",
            "collections",
            "smart"
        ]
    );
    wait_saved(&data, cx, |p| {
        p["sidebar"]["hidden"] == json!(["nav.trash"])
            && p["sidebar"]["order"][0] == json!("nav.home")
            && p["sidebar"]["order"][4] == json!("nav.duplicates")
    });
}

#[gpui_kit::test]
fn sidebar_collapse_and_resize(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    // Collections has its heading and a plus; folding it keeps the heading and hides the rest
    assert!(has(cx, "collection-new"));
    click(cx, "section-collections-toggle");
    assert!(view.read_with(cx, |a, _| a.prefs.sidebar.is_collapsed("collections")));
    wait_saved(&data, cx, |p| p["sidebar"]["collapsed"] == json!(["collections"]));
    click(cx, "section-collections-toggle");
    assert!(!view.read_with(cx, |a, _| a.prefs.sidebar.is_collapsed("collections")));
    // the edge drags: the width follows the pointer and is saved when the button comes up
    let edge = cx.update(|window, _| window.find("sidebar-edge").bounds());
    let rem = cx.update(|window, _| f32::from(window.rem_size()));
    let from = point(edge.center().x, edge.center().y);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(from.x + px(rem * 2.), from.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(from.x + px(rem * 2.), from.y),
        MouseButton::Left,
        Modifiers::none(),
    );
    frames(cx);
    let width = view.read_with(cx, |a, _| a.prefs.sidebar.width_rem);
    assert!((width - 16.5).abs() < 0.1, "{width}");
    wait_saved(&data, cx, |p| {
        (p["sidebar"]["widthRem"].as_f64().unwrap_or(0.) - 16.5).abs() < 0.1
    });
    // far past the range: kept inside it
    let edge = cx.update(|window, _| window.find("sidebar-edge").bounds());
    let from = edge.center();
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(from.x + px(rem * 40.), from.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_up(from, MouseButton::Left, Modifiers::none());
    frames(cx);
    assert!((view.read_with(cx, |a, _| a.prefs.sidebar.width_rem) - 22.).abs() < 0.01);
    // a double click puts it back
    let edge = cx.update(|window, _| window.find("sidebar-edge").bounds());
    cx.simulate_event(gpui_kit::MouseDownEvent {
        position: edge.center(),
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    frames(cx);
    assert!((view.read_with(cx, |a, _| a.prefs.sidebar.width_rem) - 14.5).abs() < 0.01);
    let sidebar = cx.update(|window, _| window.find("nav-galleries").bounds());
    // the row fills the sidebar's inside (8 px of padding each side)
    assert!(
        (f32::from(sidebar.size.width) + 16. - 14.5 * rem).abs() < 3.,
        "{sidebar:?}"
    );
}

#[gpui_kit::test]
fn start_screen_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let d2 = tempfile::tempdir().unwrap();
    let other = library(d2.path(), None, &[("beta", 1)]);
    write_prefs(&data, &json!({"startScreen": {"kind": "starred"}}));
    let (view, cx) = open(cx, &data, d.path());
    assert_eq!(screen(&view, cx), Screen::Starred, "opens on Starred");
    // a collection that is gone: Galleries
    restart_with(
        &view,
        &data,
        &other,
        Some(&json!({"startScreen": {"kind": "collection", "id": "gone"}})),
        cx,
    );
    assert_eq!(screen(&view, cx), Screen::Galleries);
    // a collection that is there: it opens
    std::fs::write(
        data.join("collections.json"),
        r#"[{"id":"aaaaaaaa","name":"Trips","galleries":[]}]"#,
    )
    .unwrap();
    let prefs = json!({"startScreen": {"kind": "collection", "id": "aaaaaaaa"}});
    restart_with(&view, &data, &other, Some(&prefs), cx);
    wait_screen(&view, &Screen::Collection("aaaaaaaa".into()), cx);
    // the last screen used
    restart_with(
        &view,
        &data,
        &other,
        Some(&json!({"startScreen": {"kind": "last"}})),
        cx,
    );
    assert_eq!(screen(&view, cx), Screen::Galleries, "nothing saved yet");
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    wait_saved(&data, cx, |p| p["lastScreen"] == json!({"kind": "downloads"}));
    restart(&view, &data, &other, cx);
    assert_eq!(screen(&view, cx), Screen::Downloads, "Last: Downloads");
    // Settings choose it
    on_settings(cx);
    click(cx, "start-starred-pick");
    wait_saved(&data, cx, |p| p["startScreen"] == json!({"kind": "starred"}));
}

/// Opening a gallery never writes its folder name as the last screen.
#[gpui_kit::test]
fn last_never_names_folder(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    write_prefs(&data, &json!({"startScreen": {"kind": "last"}}));
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Starred, cx));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Settings, cx));
    frames(cx);
    wait_saved(&data, cx, |p| p["lastScreen"] == json!({"kind": "starred"}));
    assert!(
        !saved(&data).to_string().contains("alpha"),
        "no folder name in prefs.json"
    );
}

/// The last screen is remembered only while the start screen is "The last screen I used".
#[gpui_kit::test]
fn last_kept_only_when_chosen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Starred, cx));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.prefs.last_screen.clone()), None);
    // another change is saved without one
    view.update(cx, |app, cx| app.set_sidebar_width(16., cx));
    wait_saved(&data, cx, |p| p["sidebar"]["widthRem"] == json!(16.0));
    assert!(saved(&data)["lastScreen"].is_null());
}

/// A start screen read from disk (a collection) is chosen before Galleries is drawn: no flash of Galleries first.
#[gpui_kit::test]
fn start_screen_without_flash(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let d2 = tempfile::tempdir().unwrap();
    let other = library(d2.path(), None, &[("beta", 1)]);
    std::fs::write(
        data.join("collections.json"),
        r#"[{"id":"aaaaaaaa","name":"Trips","galleries":[]}]"#,
    )
    .unwrap();
    write_prefs(&data, &json!({"startScreen": {"kind": "collection", "id": "aaaaaaaa"}}));
    let (view, cx) = open(cx, &other, d2.path());
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = seen.clone();
    let _watch = cx.update(|_, cx| {
        cx.observe(&view, move |v, cx| {
            let a = v.read(cx);
            record.borrow_mut().push((a.screen.clone(), a.busy));
        })
    });
    view.update(cx, |app, cx| app.open(data.clone(), cx));
    wait_screen(&view, &Screen::Collection("aaaaaaaa".into()), cx);
    let seen = seen.borrow();
    assert!(
        !seen.iter().any(|(s, busy)| *s == Screen::Galleries && !busy),
        "Galleries drawn before the start screen: {seen:?}"
    );
}

/// A saved width wider than the window allows is drawn narrower; a drag starts from what is drawn, so the edge
/// follows the pointer at once instead of first crossing the hidden excess.
#[gpui_kit::test]
fn sidebar_drag_starts_from_drawn_width(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let rem = cx.update(|window, _| f32::from(window.rem_size()));
    // room for the main area and 16 rem of sidebar
    cx.simulate_resize(size(px(rem * (customise::MAIN_MIN_REM + 16.)), px(800.)));
    view.update(cx, |app, cx| app.set_sidebar_width(22., cx));
    frames(cx);
    let (rem, edge) = cx.update(|window, _| (f32::from(window.rem_size()), window.find("sidebar-edge").bounds()));
    let drawn = f32::from(edge.center().x) / rem;
    assert!((drawn - 16.).abs() < 0.6, "capped by the window: {drawn}");
    let from = edge.center();
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let to = point(from.x - px(rem), from.y);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frames(cx);
    let width = view.read_with(cx, |a, _| a.prefs.sidebar.width_rem);
    assert!(
        (width - (drawn - 1.)).abs() < 0.6,
        "from the drawn {drawn}, got {width}"
    );
}

/// The group labels follow the owner's order: Library, Get, Tidy and Automate over their rows in the default order and in one
/// that keeps the groups together; none at all when the order splits a group or puts a row below the lists.
#[test]
fn group_labels_follow_the_order() {
    let default = sections(&SidebarPrefs::default());
    assert_eq!(
        group_labels(&default),
        Some(vec![
            None,
            None,
            None,
            None,
            Some("Get"),
            None,
            None,
            Some("Tidy"),
            None,
            Some("Automate"),
            None,
            None,
            None
        ]),
        "Home, New pictures, Starred and Overview under Library, which is drawn over Galleries"
    );
    // Trash above Duplicates and Starred hidden: still whole groups
    assert_eq!(
        group_labels(&["nav.downloads", "nav.trash", "nav.duplicates", "smart"]),
        Some(vec![Some("Get"), Some("Tidy"), None, None])
    );
    // Tidy split by Downloads, Get above Starred, a row below a list: no labels
    assert_eq!(group_labels(&["nav.trash", "nav.downloads", "nav.duplicates"]), None);
    assert_eq!(group_labels(&["nav.downloads", "nav.starred"]), None);
    assert_eq!(group_labels(&["nav.starred", "collections", "nav.trash"]), None);
}

/// Rules and Plugins are sidebar rows under Automate (review 2026-12-11 N1): each opens its screen and shows as the
/// current row there; Customise hides each.
#[gpui_kit::test]
fn automate_rows(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(has(cx, "group-automate"));
    click(cx, "nav-rules");
    assert_eq!(screen(&view, cx), Screen::Rules);
    assert_eq!(cx.update(|window, _| window.find("nav-rules").selected()), Some(true));
    #[cfg(feature = "plugins")]
    {
        click(cx, "nav-plugins");
        assert_eq!(screen(&view, cx), Screen::Plugins);
        on_settings(cx);
        click(cx, "sb-show-nav.plugins");
        assert!(!has(cx, "nav-plugins"), "hidden");
    }
    on_settings(cx);
    click(cx, "sb-show-nav.rules");
    assert!(!has(cx, "nav-rules"), "hidden");
}

/// Sites is a sidebar row under Get, after Downloads (review 2026-12-11 L1): it opens the Sites screen and shows as
/// the current row there; Customise hides it.
#[gpui_kit::test]
fn sites_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let (downloads, sites, import) = cx.update(|window, _| {
        let top = |id: &'static str| window.find(id).bounds().top();
        (top("nav-downloads"), top("nav-sites"), top("nav-import"))
    });
    assert!(downloads < sites && sites < import, "under Downloads, above Import");
    click(cx, "nav-sites");
    assert_eq!(screen(&view, cx), Screen::Sites);
    assert_eq!(cx.update(|window, _| window.find("nav-sites").selected()), Some(true));
    on_settings(cx);
    click(cx, "sb-show-nav.sites");
    assert!(!has(cx, "nav-sites"), "hidden");
}

/// Import is a sidebar row under Get (M31 decision 4): it opens the Import screen, as Import a folder does, and
/// shows as the current row there.
#[gpui_kit::test]
fn sidebar_has_import(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(has(cx, "group-get") && has(cx, "nav-import"));
    let (get, import, tidy) = cx.update(|window, _| {
        let top = |id: &'static str| window.find(id).bounds().top();
        (top("group-get"), top("nav-import"), top("group-tidy"))
    });
    assert!(get < import && import < tidy, "under Get, above Tidy");
    click(cx, "nav-import");
    assert_eq!(screen(&view, cx), Screen::Import);
    assert_eq!(
        cx.update(|window, _| window.find("nav-import").selected()),
        Some(true),
        "the current row"
    );
}

/// The sidebar draws the group labels, and the empty Collections and Smart folders each say what they are for; a
/// click on the line makes the first one.
#[gpui_kit::test]
fn sidebar_groups_and_empty_lines(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    for id in [
        "group-library",
        "group-get",
        "group-tidy",
        "collections-empty",
        "smart-empty",
    ] {
        assert!(has(cx, id), "{id}");
    }
    click(cx, "collections-empty");
    assert!(
        view.read_with(cx, |a, _| a.collection_naming.is_some()),
        "naming a new collection"
    );
    click(cx, "smart-empty");
    assert!(view.read_with(cx, |a, _| a.smart_dialog.is_some()), "the rule dialog");
    // an order that splits Tidy: no labels at all
    view.update(cx, |a, cx| {
        a.prefs.sidebar.order = strings(&["nav.trash", "nav.downloads", "nav.duplicates"]);
        cx.notify();
    });
    frames(cx);
    assert!(!has(cx, "group-library") && !has(cx, "group-tidy"));
    assert!(has(cx, "nav-trash"), "the rows themselves stay");
}

/// `secondary-b` on this system.
const FOLD_KEY: &str = if cfg!(target_os = "macos") { "cmd-b" } else { "ctrl-b" };

fn folded(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |a, _| a.prefs.sidebar.folded)
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).bounds()
    })
}

/// The unfold button is first in the toolbar: at the window's left edge (after the traffic lights' room on macOS),
/// before the title and on its line.
fn assert_leads(cx: &mut VisualTestContext) {
    let (unfold, title) = (bounds(cx, "sidebar-fold"), bounds(cx, "toolbar-title"));
    let rem = cx.update(|window, _| window.rem_size());
    let lights = if mezzotint_app::chrome::UNIFIED {
        mezzotint_app::chrome::LIGHTS_ROOM
    } else {
        px(0.)
    };
    assert!(
        unfold.left() < lights + rem * 2.
            && unfold.right() <= title.left()
            && (unfold.center().y - title.center().y).abs() < px(4.),
        "the unfold button leads the toolbar: {unfold:?}, title {title:?}"
    );
}

/// The fold button folds the sidebar away; folded, the same switch sits at the toolbar's left end and brings it
/// back; the state is saved and a restart opens folded.
#[gpui_kit::test]
fn fold_remembered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let d2 = tempfile::tempdir().unwrap();
    let other = library(d2.path(), None, &[("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let (button, side) = (bounds(cx, "sidebar-fold"), bounds(cx, "sidebar"));
    assert!(
        side.contains(&button.center()) && button.top() < side.top() + cx.update(|window, _| window.rem_size()) * 3.,
        "the fold button is at the sidebar's top, where the unfold button sits folded: {button:?} in {side:?}"
    );
    click(cx, "sidebar-fold");
    assert!(folded(&view, cx) && !has(cx, "sidebar"), "folded away");
    assert_leads(cx);
    wait_saved(&data, cx, |p| p["sidebar"]["folded"] == json!(true));
    restart(&view, &data, &other, cx);
    assert!(folded(&view, cx) && !has(cx, "sidebar"), "still folded after a restart");
    click(cx, "sidebar-fold");
    assert!(!folded(&view, cx) && has(cx, "sidebar"), "back");
    wait_saved(&data, cx, |p| p["sidebar"]["folded"] == json!(false));
    // Reset in Settings › Sidebar puts the rows back, not the fold
    view.update(cx, MezzotintApp::toggle_sidebar);
    cx.simulate_resize(size(px(1280.), px(8000.)));
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Customise, cx);
    });
    frames(cx);
    click(cx, "sb-show-nav.trash");
    click(cx, "sb-reset");
    assert!(folded(&view, cx), "Reset keeps it folded");
    assert!(
        view.read_with(cx, |a, _| a.prefs.sidebar.shows("nav.trash")),
        "and shows Trash again"
    );
}

/// `secondary-b` folds and unfolds on any screen, and the palette and ☰ menu list it.
#[gpui_kit::test]
fn secondary_b_folds(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(
        !mezzotint_app::actions::is_field_key("secondary-b"),
        "not a text field's key"
    );
    let listed = cx.update(|window, cx| {
        mezzotint_app::actions::available(window, cx)
            .iter()
            .any(|d| d.id == "app.toggle_sidebar")
    });
    assert!(listed, "in the palette");
    assert!(
        mezzotint_app::actions::MENU_BAR
            .iter()
            .any(|(menu, ids)| *menu == "View" && ids.contains(&"app.toggle_sidebar")),
        "in the View menu"
    );
    for screen in [Screen::Galleries, Screen::Downloads, Screen::Settings] {
        view.update(cx, |app, cx| app.go(screen.clone(), cx));
        frames(cx);
        cx.simulate_keystrokes(FOLD_KEY);
        frames(cx);
        assert!(folded(&view, cx) && !has(cx, "sidebar"), "{screen:?}: folded");
        cx.simulate_keystrokes(FOLD_KEY);
        frames(cx);
        assert!(!folded(&view, cx) && has(cx, "sidebar"), "{screen:?}: back");
    }
}

/// Opens the first picture of `alpha` in the viewer.
fn open_viewer(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |a, cx| {
            a.pictures.as_ref().is_some_and(|p| !p.read(cx).items.is_empty())
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer_shown()), "the viewer shows");
}

/// The viewer hides the sidebar whatever `folded` says, its own `B` brings it back for the viewing, and
/// `secondary-b` does nothing there (the remembered state stays).
#[gpui_kit::test]
fn viewer_b_unchanged(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    for fold in [false, true] {
        if fold != folded(&view, cx) {
            view.update(cx, MezzotintApp::toggle_sidebar);
        }
        open_viewer(&view, cx);
        assert!(!has(cx, "sidebar"), "folded={fold}: the viewer hides it");
        assert!(!has(cx, "sidebar-fold"), "folded={fold}: and draws no unfold button");
        cx.simulate_keystrokes(FOLD_KEY);
        frames(cx);
        assert_eq!(folded(&view, cx), fold, "secondary-b changes nothing in the viewer");
        assert!(!has(cx, "sidebar"));
        let listed = cx.update(|window, cx| {
            mezzotint_app::actions::available(window, cx)
                .iter()
                .any(|d| d.id == "app.toggle_sidebar")
        });
        assert!(!listed, "greyed out in the viewer");
        cx.simulate_keystrokes("b");
        frames(cx);
        assert!(has(cx, "sidebar"), "folded={fold}: B brings it back");
        assert_eq!(folded(&view, cx), fold, "B saves nothing");
        assert!(
            !has(cx, "sidebar-fold"),
            "folded={fold}: no fold button in the viewer's sidebar (the key does nothing there)"
        );
        cx.simulate_keystrokes("b");
        frames(cx);
        assert!(!has(cx, "sidebar"));
        view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
        frames(cx);
    }
}

/// The unfold button (and, with the ☰, the menu beside it) is drawn at every toolbar's start only while folded.
#[gpui_kit::test]
fn unfold_button_only_folded(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    cx.update(|_, cx| {
        cx.set_global(mezzotint_app::thumbs::QaKnobs {
            menu_button: Some(true),
            ..mezzotint_app::thumbs::QaKnobs::default()
        });
    });
    let screens = [
        Screen::Galleries,
        Screen::Gallery("alpha".into()),
        Screen::Starred,
        Screen::Downloads,
        Screen::Settings,
        Screen::Trash,
        Screen::Duplicates,
        Screen::Import,
        Screen::Rules,
    ];
    for screen in &screens {
        view.update(cx, |app, cx| app.go(screen.clone(), cx));
        frames(cx);
        let (button, side) = (bounds(cx, "sidebar-fold"), bounds(cx, "sidebar"));
        assert!(
            side.contains(&button.center()),
            "{screen:?}: unfolded, only the sidebar's"
        );
    }
    view.update(cx, MezzotintApp::toggle_sidebar);
    for screen in &screens {
        view.update(cx, |app, cx| app.go(screen.clone(), cx));
        frames(cx);
        assert!(!has(cx, "sidebar"), "{screen:?}");
        assert_leads(cx);
        let (unfold, menu) = (bounds(cx, "sidebar-fold"), bounds(cx, "app-menu"));
        assert!(
            menu.left() >= unfold.right() && (menu.center().y - unfold.center().y).abs() < gpui_kit::px(2.),
            "{screen:?}: the ☰ beside it: {menu:?}"
        );
    }
    // no ☰ (macOS): the unfold button alone
    cx.update(|_, cx| {
        cx.set_global(mezzotint_app::thumbs::QaKnobs {
            menu_button: Some(false),
            ..mezzotint_app::thumbs::QaKnobs::default()
        });
    });
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    assert!(has(cx, "sidebar-fold") && !has(cx, "app-menu"));
}

/// A Show me ring on a control in a folded sidebar unfolds it while the ring shows, then folds it back, saving
/// nothing.
#[gpui_kit::test]
fn show_me_unfolds_and_folds_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, MezzotintApp::toggle_sidebar);
    frames(cx);
    wait_saved(&data, cx, |p| p["sidebar"]["folded"] == json!(true));
    view.update(cx, |app, cx| {
        app.show(mezzotint_app::showme::Place::Galleries, "nav-trash", cx);
    });
    frames(cx);
    assert!(has(cx, "sidebar"), "unfolded for the ring");
    let ring = cx.update(|_, cx| cx.global::<mezzotint_app::showme::Anchors>().ring);
    let trash = bounds(cx, "nav-trash");
    assert!(
        ring.is_some_and(|r| r.contains(&trash.center())),
        "and the ring is on Trash"
    );
    assert!(folded(&view, cx), "still folded underneath");
    // the foot's button tells the truth meanwhile: folding is on, and pressing it unfolds for good
    let on = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("sidebar-fold").checked()
    });
    assert_eq!(on, Some(true), "the foot's button is on while the ring shows");
    click(cx, "sidebar-fold");
    assert!(!folded(&view, cx), "a press unfolds it");
    cx.executor()
        .advance_clock(mezzotint_app::showme::RING_FOR + std::time::Duration::from_secs(1));
    frames(cx);
    assert!(has(cx, "sidebar"), "and it stays out after the ring");
    view.update(cx, MezzotintApp::toggle_sidebar);
    view.update(cx, |app, cx| {
        app.show(mezzotint_app::showme::Place::Galleries, "nav-trash", cx);
    });
    frames(cx);
    cx.executor()
        .advance_clock(mezzotint_app::showme::RING_FOR + std::time::Duration::from_secs(1));
    frames(cx);
    assert!(!has(cx, "sidebar"), "folded back when the ring goes");
    assert_eq!(saved(&data)["sidebar"]["folded"], json!(true), "nothing saved");
    // a ring on a control outside the sidebar leaves it folded
    view.update(cx, |app, cx| {
        app.show(mezzotint_app::showme::Place::Galleries, "app-menu", cx);
    });
    frames(cx);
    assert!(!has(cx, "sidebar"));
    // a click on the ringed row itself: the ring goes on the press, the row still takes the click
    view.update(cx, |app, cx| {
        app.show(mezzotint_app::showme::Place::Galleries, "nav-trash", cx);
    });
    frames(cx);
    click(cx, "nav-trash");
    assert_eq!(screen(&view, cx), Screen::Trash, "the ringed row took the click");
    assert!(!has(cx, "sidebar") && folded(&view, cx), "and the sidebar folded back");
}

/// A press that takes a ring off a folded sidebar holds it out only until that press comes up: a middle button's
/// release lets it go as a left one does, and a cover raised before its release lets it go too.
#[gpui_kit::test]
fn held_sidebar_goes_on_any_release(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, MezzotintApp::toggle_sidebar);
    frames(cx);
    let ring_on_trash = |cx: &mut VisualTestContext| {
        view.update(cx, |app, cx| {
            app.show(mezzotint_app::showme::Place::Galleries, "nav-trash", cx);
        });
        frames(cx);
        assert!(has(cx, "sidebar"), "unfolded for the ring");
    };
    let at = bounds(cx, "toolbar-title").center();
    ring_on_trash(cx);
    cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
    frames(cx);
    assert!(has(cx, "sidebar"), "held out until the press comes up");
    cx.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
    frames(cx);
    assert!(!has(cx, "sidebar"), "a middle button's release lets it go");

    ring_on_trash(cx);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    frames(cx);
    // the release never reaches the window (it came up over the cover, or another window)
    view.update(cx, MezzotintApp::cover);
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!has(cx, "sidebar") && folded(&view, cx), "folded after the cover");
}

/// A tour stepping into a folded sidebar unfolds it from that step to its end, then folds it back.
#[gpui_kit::test]
fn tour_into_sidebar_unfolds(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, MezzotintApp::toggle_sidebar);
    frames(cx);
    let start = mezzotint_app::actions::StartTour {
        id: "first-look".into(),
    };
    cx.update(|window, cx| window.dispatch_action(Box::new(start), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.tour.is_some()), "the tour runs");
    assert!(has(cx, "sidebar"), "its first step is in the sidebar");
    view.update(cx, MezzotintApp::tour_next);
    frames(cx);
    assert!(has(cx, "sidebar"), "it stays out for the tour, not only its step");
    view.update(cx, |app, cx| app.end_tour(true, cx));
    frames(cx);
    assert!(!has(cx, "sidebar"), "folded back at the end");
    assert!(folded(&view, cx), "and nothing changed the setting");
}

/// Every Show me anchor drawn in the sidebar is in `SIDEBAR_ANCHORS` (so a ring on it unfolds a folded sidebar),
/// and every one listed is drawn there.
#[gpui_kit::test]
fn sidebar_anchors_listed(cx: &mut TestAppContext) {
    use mezzotint_app::app::SIDEBAR_ANCHORS;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    cx.update(|_, cx| {
        cx.set_global(mezzotint_app::thumbs::QaKnobs {
            menu_button: Some(true),
            ..mezzotint_app::thumbs::QaKnobs::default()
        });
    });
    // the Privacy popover too: Safe mode's switch is in it
    view.update(cx, |app, cx| {
        app.privacy_open = true;
        cx.notify();
    });
    frames(cx);
    let side = bounds(cx, "sidebar");
    let placed = cx.update(|window, cx| {
        window.render_frame(cx);
        cx.global::<mezzotint_app::showme::Anchors>().placed.clone()
    });
    let inside: Vec<&str> = placed
        .iter()
        .filter(|(id, p)| **id != mezzotint_app::app_menu::BUTTON && p.bounds.left() < side.right())
        .map(|(id, _)| *id)
        .collect();
    for id in &inside {
        assert!(
            SIDEBAR_ANCHORS.contains(id),
            "{id} is drawn in the sidebar but not in SIDEBAR_ANCHORS"
        );
    }
    // Pause everything shows only with something to pause (or paused): listed, not drawn here
    for id in SIDEBAR_ANCHORS {
        assert!(
            inside.contains(id) || *id == "pause-everything",
            "{id} is in SIDEBAR_ANCHORS but not drawn in the sidebar"
        );
    }
}

/// A sub-screen draws **Back** at its toolbar's start, to the screen above, and keeps that screen's sidebar row
/// current (review 2026-12-11 N2, C4); a top-level screen and a gallery draw none.
#[gpui_kit::test]
fn back_and_you_are_here(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let current =
        |cx: &mut VisualTestContext, id: &'static str| cx.update(|window, _| window.find(id).selected()) == Some(true);
    // the screens under Downloads draw once the engine is up, on its own threads
    let go = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, s: Screen| {
        view.update(cx, |a, cx| a.go(s, cx));
        for _ in 0..100 {
            frames(cx);
            if has(cx, "toolbar-title") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    assert!(!has(cx, "toolbar-back"), "none on Galleries");
    // History and Log sit under Downloads
    for sub in [Screen::History, Screen::Log] {
        go(&view, cx, Screen::Downloads);
        assert!(!has(cx, "toolbar-back"), "none on Downloads");
        go(&view, cx, sub.clone());
        assert!(current(cx, "nav-downloads"), "{sub:?} keeps Downloads current");
        click(cx, "toolbar-back");
        assert_eq!(screen(&view, cx), Screen::Downloads, "{sub:?}'s Back");
    }
    // the definition editor under Sites
    view.update(cx, |a, cx| a.open_site_editor(String::new(), None, cx));
    go(&view, cx, Screen::SiteEditor(None));
    assert!(current(cx, "nav-sites"));
    click(cx, "toolbar-back");
    assert_eq!(screen(&view, cx), Screen::Sites);
    // a picture search from Galleries, and a gallery opened from it: Galleries stays current
    go(&view, cx, Screen::Galleries);
    go(&view, cx, Screen::Search("alpha".into()));
    assert!(current(cx, "nav-galleries"));
    click(cx, "toolbar-back");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    go(&view, cx, Screen::Gallery("alpha".into()));
    assert!(current(cx, "nav-galleries"));
    assert!(!has(cx, "toolbar-back"), "a gallery's bar has no room for it");
    // Library overview from the palette: a screen of its own, its sidebar row current, no Back
    go(&view, cx, Screen::Starred);
    cx.update(|window, cx| mezzotint_app::actions::run("library.statistics", window, cx));
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Overview);
    assert!(current(cx, "nav-overview"));
    assert!(!has(cx, "toolbar-back"));
    // the rule editor goes back to the rules
    go(&view, cx, Screen::Rules);
    assert!(!has(cx, "toolbar-back"));
    cx.update(|window, cx| mezzotint_app::actions::run("rules.new", window, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, cx| a.rules_view.as_ref().unwrap().0.read(cx).editing()));
    click(cx, "toolbar-back");
    assert_eq!(screen(&view, cx), Screen::Rules);
    assert!(!view.read_with(cx, |a, cx| a.rules_view.as_ref().unwrap().0.read(cx).editing()));
}
