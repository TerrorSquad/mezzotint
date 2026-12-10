//! Settings › Statistics: opened from the page list (and the palette's action, not Galleries' More menu), its numbers
//! drawn, a gallery row opening that gallery,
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

/// Statistics, from Settings' list of pages.
fn statistics(cx: &mut VisualTestContext) {
    click(cx, "nav-settings");
    click(cx, "settings-cat-statistics");
}

/// The palette's Statistics opens the page; Galleries' More menu no longer lists it.
#[gpui_kit::test]
fn statistics_action_opens_settings_page(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(!mezzotint_app::actions::GALLERIES_MORE.contains(&"library.statistics"));
    assert!(cx.update(|window, cx| mezzotint_app::actions::run("library.statistics", window, cx)));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Settings);
    assert_eq!(
        view.read_with(cx, |a, _| a.settings_category),
        mezzotint_app::settings::Category::Statistics
    );
    assert!(drawn(cx, "stats-figures"));
}

#[gpui_kit::test]
fn stats_screen_draws(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    statistics(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Settings);
    assert!(drawn(cx, "stats-screen") && drawn(cx, "stats-figures"));
    let stats = view.read_with(cx, |a, _| a.stats.clone()).unwrap();
    let s = stats.read_with(cx, |v, _| v.stats.clone()).unwrap().unwrap();
    assert_eq!((s.galleries, s.pictures, s.unseen), (2, 4, 2));
    let text = painted(cx);
    for words in [
        "Settings",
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
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Statistics, cx);
    });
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
