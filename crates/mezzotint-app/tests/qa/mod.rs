//! M32's QA tooling: the control registry (`qa::controls`), its guard `every_clickable_noted`, and the route table
//! the crawler (Task 6) walks.
#![allow(clippy::unwrap_used)]

mod a11y;
mod budgets;
mod copy;
mod crawl;
mod faults;
mod model;
mod monkey;
mod overlays;
mod reach;
mod walks;

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{ElementId, Entity, Role, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::pictures::PlaySource;
use mezzotint_app::qa::{self, Control, Kind};
use std::path::Path;

/// What a screen needs before the crawler can stand on it. `Library` screens are reached here with `go`; the rest
/// need a state the crawler's fixtures make (Task 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Needs {
    /// An open plain library with galleries.
    Library,
    /// A library that hasn't opened (no folder, a missing key, a damaged one).
    Closed,
    /// A conversion under way (`convert.json`).
    Conversion,
    /// A look search's results (the model and an index).
    LookResults,
    /// A collection or smart folder made first.
    Made,
}

/// The route table: what each screen needs. An exhaustive match, so a new `Screen` doesn't compile until it is
/// listed.
fn needs(screen: &Screen) -> Needs {
    match screen {
        Screen::Start(_) | Screen::KeyNeeded { .. } | Screen::Problem(_) => Needs::Closed,
        Screen::Converting => Needs::Conversion,
        Screen::Looks(_) => Needs::LookResults,
        Screen::Collection(_) | Screen::SmartFolder(_) => Needs::Made,
        Screen::Galleries
        | Screen::Home
        | Screen::NewPictures
        | Screen::Gallery(_)
        | Screen::Starred
        | Screen::Overview
        | Screen::Play(_)
        | Screen::Search(_)
        | Screen::Downloads
        | Screen::Sites
        | Screen::Settings
        | Screen::Trash
        | Screen::History
        | Screen::Log
        | Screen::Find
        | Screen::Duplicates
        | Screen::Import
        | Screen::Rules
        | Screen::SiteEditor(_) => Needs::Library,
        #[cfg(feature = "plugins")]
        Screen::Plugins => Needs::Library,
    }
}

/// Every screen an open library reaches with `go`, one of each.
fn library_routes() -> Vec<Screen> {
    let all = vec![
        Screen::Galleries,
        Screen::Gallery("alpha".into()),
        Screen::Starred,
        Screen::Overview,
        Screen::Play(PlaySource::All),
        Screen::Search("alpha".into()),
        Screen::Downloads,
        Screen::Sites,
        Screen::Settings,
        Screen::Trash,
        Screen::History,
        Screen::Log,
        Screen::Find,
        Screen::Duplicates,
        Screen::Import,
        Screen::Rules,
        #[cfg(feature = "plugins")]
        Screen::Plugins,
        Screen::SiteEditor(None),
    ];
    assert!(all.iter().all(|s| needs(s) == Needs::Library));
    all
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// What a frame draws, by place and name: two frames that draw the same have nothing left to do.
fn drawn(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| {
        window
            .elements()
            .into_iter()
            .map(|e| format!("{:?} {:?} {:?}", e.path(), e.label(), e.bounds()))
            .collect()
    })
}

/// A step that hasn't settled: after its frames, `ROUNDS` more rounds (each a frame and the work it starts) still
/// change what is drawn. This is the crawler's, monkey's and model walk's hang check that doesn't read the clock:
/// a frame that keeps asking for another (a notify in render, a task that re-arms itself) changes it every round
/// however busy the machine is, and a settled one draws the same twice whatever it cost. A frame that never returns
/// (a loop, a blocking wait) is caught by `HUNG_FRAME`'s generous wall limit, or nextest's own.
pub(super) fn still_redrawing(cx: &mut VisualTestContext) -> bool {
    const ROUNDS: usize = 3;
    let mut last = drawn(cx);
    for _ in 0..ROUNDS {
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        let now = drawn(cx);
        if now == last {
            return false;
        }
        last = now;
    }
    true
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// Roles a pointer or the keyboard acts on.
fn clickable(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::Switch
            | Role::Tab
            | Role::Link
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::RadioButton
            | Role::ComboBox
            | Role::Slider
    )
}

/// The registry's list for the last frame, each control joined with the snapshot for its label and bounds (an
/// anchor keeps its own bounds); a noted control the frame didn't draw (built, then left out) is dropped.
fn controls(cx: &mut VisualTestContext) -> Vec<Control> {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        let drawn = window.elements();
        qa::noted()
            .into_iter()
            .filter_map(|mut c| {
                let hit = if c.kind == Kind::MenuItem {
                    // a menu's rows stay noted after it closes: only a drawn menu row is one, never a sidebar
                    // button that shares its label ("Downloads", "Help")
                    drawn.iter().find(|e| {
                        e.label() == c.label.as_deref()
                            && e.role().is_some_and(|r| {
                                matches!(r, Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio)
                            })
                    })
                } else {
                    drawn.iter().find(|e| e.path().last() == Some(&c.id))
                };
                match (hit, c.kind) {
                    (Some(e), _) => {
                        c.label = e.label().map(str::to_string).or(c.label);
                        c.bounds = c.bounds.or(Some(e.bounds()));
                        Some(c)
                    }
                    (None, Kind::Anchor) => Some(c),
                    (None, _) => None,
                }
            })
            .collect()
    })
}

/// The clickable elements of the last frame nothing noted: neither the element nor a control around it (a button
/// inside a noted row), and no menu row of that label.
fn strays(cx: &mut VisualTestContext) -> Vec<String> {
    let noted = controls(cx);
    cx.update(|window, _| {
        window
            .elements()
            .into_iter()
            .filter(|e| e.role().is_some_and(clickable))
            .filter(|e| {
                !noted.iter().any(|c| {
                    if c.kind == Kind::MenuItem {
                        e.label().is_some() && e.label() == c.label.as_deref()
                    } else {
                        e.path().contains(&c.id)
                    }
                })
            })
            .map(|e| format!("{:?} {:?} at {:?}", e.role().unwrap(), e.label(), e.path().last()))
            .collect()
    })
}

fn go(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, screen: Screen) {
    view.update(cx, |app, cx| app.go(screen, cx));
    frames(cx);
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn find<'a>(list: &'a [Control], id: &'static str) -> &'a Control {
    let id = ElementId::from(id);
    list.iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("{id:?} not noted: {list:#?}"))
}

/// Galleries' toolbar, its More menu and the sidebar's rows are noted with their kind, registry action, label,
/// bounds and the screen.
#[gpui_kit::test]
fn controls_listed_on_galleries(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (_view, cx) = open(cx, &data, dir.path());
    let list = controls(cx);
    assert!(list.iter().all(|c| c.screen == "galleries"), "{list:#?}");

    let filter = find(&list, "filter-toggle");
    assert_eq!(filter.label.as_deref(), Some("Filter"));
    assert!(filter.bounds.is_some_and(|b| b.size.width > gpui_kit::px(0.)));
    let more = find(&list, "galleries-more");
    assert_eq!(more.kind, Kind::Menu);
    let nav = find(&list, "nav-starred");
    assert_eq!((nav.kind, nav.label.as_deref()), (Kind::Navigates, Some("Starred")));
    let settings = find(&list, "nav-settings");
    assert_eq!(settings.action, Some("app.settings"));

    click(cx, "galleries-more");
    let list = controls(cx);
    let rows: Vec<_> = list.iter().filter(|c| c.kind == Kind::MenuItem).collect();
    assert!(!rows.is_empty(), "More's rows noted: {list:#?}");
    assert!(
        rows.iter().all(|r| r.action.is_some() && r.bounds.is_some()),
        "{rows:#?}"
    );
    assert!(rows.iter().any(|r| r.action == Some("library.surprise")), "{rows:#?}");
}

/// No two controls drawn in one frame share an id: the walks' `where <id>`, the crawler and UI tests find a control
/// by its id, and a second one with it is unreachable that way (two `?` beside different sections, M41). Every
/// screen an open library reaches, every Settings page, and Galleries' More menu, read from the frame's
/// accessibility snapshot (one entry per element drawn).
#[gpui_kit::test]
fn control_ids_unique_per_frame(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, dir.path());
    let ids = |cx: &mut VisualTestContext| -> Vec<String> {
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
            window
                .elements()
                .iter()
                .filter(|e| e.role().is_some())
                .filter_map(|e| e.path().last().map(|id| format!("{id:?}")))
                // gpui-kit's text field names its own inner element so, inside each field's own id
                .filter(|id| id != "Name(\"input-state\")")
                .collect()
        })
    };
    let mut drawn: Vec<(String, Vec<String>)> = Vec::new();
    for screen in library_routes() {
        let name = format!("{screen:?}");
        go(&view, cx, screen);
        drawn.push((name, ids(cx)));
    }
    for category in mezzotint_app::settings::Category::ALL {
        view.update(cx, |app, cx| app.open_settings(category, cx));
        frames(cx);
        drawn.push((format!("Settings {category:?}"), ids(cx)));
    }
    go(&view, cx, Screen::Galleries);
    click(cx, "galleries-more");
    drawn.push(("galleries-more".into(), ids(cx)));
    let mut found = Vec::new();
    for (place, list) in drawn {
        let mut seen = std::collections::BTreeSet::new();
        for id in list {
            if !seen.insert(id.clone()) {
                found.push(format!("{place}: {id}"));
            }
        }
    }
    found.dedup();
    assert!(found.is_empty(), "ids drawn twice in one frame:\n{}", found.join("\n"));
}

/// Every clickable element on every screen an open library reaches, and in Galleries' More menu, is a noted control
/// (or inside one): a control drawn outside the `chrome` helpers fails here until it calls `qa::note`.
#[gpui_kit::test]
fn every_clickable_noted(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, dir.path());
    let mut found = Vec::new();
    for screen in library_routes() {
        let name = qa::screen_name(&screen);
        go(&view, cx, screen);
        let count = controls(cx).len();
        println!("{name}: {count} controls");
        found.extend(strays(cx).into_iter().map(|s| format!("{name}: {s}")));
    }
    go(&view, cx, Screen::Galleries);
    click(cx, "galleries-more");
    found.extend(strays(cx).into_iter().map(|s| format!("galleries more: {s}")));
    assert!(found.is_empty(), "drawn outside the registry:\n{}", found.join("\n"));
}

/// An empty library's Galleries draws its own buttons (Go to Downloads, Import pictures…, Encrypt this library…):
/// each a noted control.
#[gpui_kit::test]
fn every_clickable_noted_empty(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[]);
    let (view, cx) = open(cx, &data, dir.path());
    go(&view, cx, Screen::Galleries);
    let ids: Vec<String> = controls(cx).iter().map(|c| c.id.to_string()).collect();
    for id in ["go-downloads", "import-pictures", "empty-encrypt"] {
        assert!(ids.iter().any(|i| i == id), "{id} not noted: {ids:?}");
    }
    let found = strays(cx);
    assert!(found.is_empty(), "drawn outside the registry:\n{}", found.join("\n"));
}

/// The registry lives only in test builds: `test-support` is turned on by dev-dependencies alone
/// (`test_support_test_only`), and the list, its store and `Control` exist only under it.
#[test]
fn qa_registry_test_only() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/qa/controls.rs")).unwrap();
    let marker = "#[cfg(feature = \"test-support\")]\nmod imp {";
    let gated = src.split(marker).nth(1).expect("the store is gated");
    for item in ["pub struct Control", "thread_local!", "pub fn noted"] {
        assert!(gated.contains(item), "{item} outside the gated module");
    }
    let open = src.split(marker).next().unwrap();
    for item in ["thread_local!", "struct Control", "Vec<"] {
        assert!(!open.contains(item), "{item} in a shipped build");
    }
    let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    let features = manifest
        .split("[features]")
        .nth(1)
        .unwrap()
        .split("\n[")
        .next()
        .unwrap();
    assert!(
        !features
            .lines()
            .any(|l| l.starts_with("default") && l.contains("test-support")),
        "test-support on by default"
    );
}

/// With the viewer open over a gallery the frame is noted as "viewer", not "gallery".
#[gpui_kit::test]
fn viewer_frame_is_named_viewer(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, dir.path());
    go(&view, cx, Screen::Gallery("alpha".into()));
    assert!(controls(cx).iter().all(|c| c.screen == "gallery"));
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    grid.update(cx, |_, cx| {
        cx.emit(mezzotint_app::pictures::OpenViewer { index: 0, play: false });
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "the viewer opened");
    let list = controls(cx);
    assert!(
        !list.is_empty() && list.iter().all(|c| c.screen == "viewer"),
        "{list:#?}"
    );
}
