//! The Statistics screen: opened from Galleries' More menu, its numbers drawn, a gallery row opening that gallery,
//! and nothing of it painted under quick-hide's cover.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use std::path::Path;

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

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn drawn(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect()
    })
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// Statistics, from the Galleries toolbar's More menu.
fn statistics(cx: &mut VisualTestContext) {
    click(cx, "galleries-more");
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        gpui_kit::test::TestQueryExt::find_all_by_role(&*window, gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some("Statistics"))
            .unwrap()
            .bounds()
            .center()
    });
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    frames(cx);
}

#[gpui_kit::test]
fn stats_screen_draws(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    statistics(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Statistics);
    assert!(drawn(cx, "stats-screen") && drawn(cx, "stats-figures"));
    let stats = view.read_with(cx, |a, _| a.stats.clone()).unwrap();
    let s = stats.read_with(cx, |v, _| v.stats.clone()).unwrap().unwrap();
    assert_eq!((s.galleries, s.pictures, s.unseen), (2, 4, 2));
    let text = painted(cx);
    for words in [
        "Statistics",
        "Galleries",
        "Pictures",
        "Largest galleries",
        "Growth",
        "Sites",
        "example.com",
    ] {
        assert!(text.iter().any(|t| t == words), "{words} in {text:?}");
    }
    assert!(drawn(cx, "stats-month-0"));
    // the largest gallery first; its row opens it
    assert_eq!(s.largest[0].0, "alpha");
    click(cx, "stats-largest-0");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery("alpha".into())
    );
    assert!(view.read_with(cx, |a, _| a.stats.is_none()), "let go off its screen");
}

#[gpui_kit::test]
fn stats_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Statistics, cx));
    frames(cx);
    assert!(drawn(cx, "stats-figures"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!drawn(cx, "stats-screen"), "nothing of it under the cover");
    assert!(!drawn(cx, "stats-largest-0"));
    assert!(!painted(cx).iter().any(|t| t == "Largest galleries"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(drawn(cx, "stats-largest-0"), "back after the cover");
}

/// A site row shows Galleries searched by that site, as typed in the box.
#[gpui_kit::test]
fn stats_site_row_searches(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    statistics(cx);
    assert!(drawn(cx, "stats-site-0"));
    click(cx, "stats-site-0");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let text = grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string());
    assert_eq!(text, "site:example.com");
}
