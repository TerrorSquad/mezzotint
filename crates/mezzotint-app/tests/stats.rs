//! Library overview: opened from the sidebar and the palette (no longer a Settings page), where the library came from
//! drawn first, each row opening what it counts through the ordinary search (a site, a month, a gallery; Imported
//! isn't a link), let go off its screen, and nothing of it painted under quick-hide's cover.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
use mezzotint_app::stats_screen::{health_word, month_query, share, source_line};
use mezzotint_core::download::health::{Cause, SiteHealth};
use mezzotint_core::stats::Source;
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

/// A library of alpha (3 pictures) and beta (1), beta imported: its `gallery.json` names no source.
fn fixture(d: &Path) -> std::path::PathBuf {
    let data = library(d, None, &[("alpha", 3), ("beta", 1)]);
    let json = data.join("images/beta/gallery.json");
    let mut meta: serde_json::Value = serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    meta.as_object_mut().unwrap().remove("sources");
    std::fs::write(&json, meta.to_string()).unwrap();
    data
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |a, _| a.screen.clone())
}

/// The sidebar's Overview and the palette's `library.statistics` (the id Statistics had) open Library overview;
/// Settings lists no Statistics page any more.
#[gpui_kit::test]
fn overview_from_sidebar_and_palette(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(!mezzotint_app::actions::GALLERIES_MORE.contains(&"library.statistics"));
    click(cx, "nav-overview");
    assert_eq!(screen(&view, cx), Screen::Overview);
    assert!(drawn(cx, "stats-figures"));
    assert!(painted(cx).iter().any(|t| t == "Library overview"));
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    assert!(cx.update(|window, cx| mezzotint_app::actions::run("library.statistics", window, cx)));
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Overview);
    click(cx, "nav-settings");
    assert!(drawn(cx, "settings-cat-about"));
    assert!(!drawn(cx, "settings-cat-statistics"), "the old page is gone");
    assert!(!painted(cx).iter().any(|t| t == "Statistics"));
}

#[gpui_kit::test]
fn overview_draws(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = fixture(d.path());
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Overview, cx));
    frames(cx);
    assert!(drawn(cx, "stats-screen") && drawn(cx, "stats-figures") && drawn(cx, "overview-bar"));
    let stats = view.read_with(cx, |a, _| a.stats.clone()).unwrap();
    let s = stats.read_with(cx, |v, _| v.stats.clone()).unwrap().unwrap();
    assert_eq!((s.galleries, s.pictures, s.unseen), (2, 4, 2));
    assert_eq!(s.sources.len(), 2, "example.com, then Imported: {:?}", s.sources);
    let text = painted(cx);
    for words in [
        "Library overview",
        "Where it came from",
        "example.com",
        "Imported",
        "Galleries",
        "Largest galleries",
        "Growth",
    ] {
        assert!(text.iter().any(|t| t == words), "{words} in {text:?}");
    }
    assert!(
        text.iter()
            .any(|t| t.starts_with("1 gallery · ") && t.ends_with(" · 50%")),
        "{text:?}"
    );
    assert!(text.iter().any(|t| t == "Last arrived 1 Jan 2026"), "{text:?}");
    assert!(drawn(cx, "stats-month-0") && drawn(cx, "overview-imported"));
    // the largest gallery first; its row opens it
    assert_eq!(s.largest[0].0, "alpha");
    click(cx, "stats-largest-0");
    assert_eq!(screen(&view, cx), Screen::Gallery("alpha".into()));
    assert!(view.read_with(cx, |a, _| a.stats.is_none()), "let go off its screen");
}

#[gpui_kit::test]
fn stats_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Overview, cx));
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

fn search_text(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string())
}

/// A site row shows Galleries searched by that site, a month row what arrived that month, as typed in the box;
/// Imported (no query says "no source") isn't a link.
#[gpui_kit::test]
fn overview_rows_search(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = fixture(d.path());
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Overview, cx));
    frames(cx);
    click(cx, "overview-site-0");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert_eq!(search_text(&view, cx), "site:example.com");
    view.update(cx, |a, cx| a.go(Screen::Overview, cx));
    frames(cx);
    let month = view.read_with(cx, |a, cx| {
        let s = a.stats.as_ref().unwrap().read(cx).stats.clone().unwrap().unwrap();
        *s.by_month.iter().map(|m| &m.0).next_back().unwrap()
    });
    click(cx, "stats-month-0");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert_eq!(search_text(&view, cx), month_query(month));
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    assert_eq!(grid.read_with(cx, |g, _| g.shown.len()), 2, "both arrived this month");
    view.update(cx, |a, cx| a.go(Screen::Overview, cx));
    frames(cx);
    click(cx, "overview-imported");
    assert_eq!(screen(&view, cx), Screen::Overview, "Imported opens nothing");
}

#[test]
fn overview_words() {
    let d = |s: &str| s.parse::<jiff::civil::Date>().unwrap();
    assert_eq!(month_query(d("2026-11-01")), "added>=2026-11-01 added<2026-12-01");
    assert_eq!(month_query(d("2026-12-01")), "added>=2026-12-01 added<2027-01-01");
    let q = mezzotint_core::query::parse(&month_query(d("2026-02-01"))).unwrap();
    assert_eq!(
        q.to_string(),
        "added>=2026-02-01 added<2026-03-01",
        "the search reads it back"
    );
    assert_eq!(
        (share(1, 2), share(1, 300), share(0, 5), share(2, 3)),
        ("50%".into(), "<1%".into(), "0%".into(), "67%".into())
    );
    let health = |ok, failures, likely| SiteHealth {
        site: "example.org".into(),
        ok,
        failed: None,
        failures,
        of: 10,
        likely,
    };
    assert_eq!(health_word(None), None);
    assert_eq!(health_word(Some(&health(None, 0, None))), None, "never tried");
    assert_eq!(health_word(Some(&health(Some(1), 0, None))), Some("Working"));
    assert_eq!(health_word(Some(&health(Some(1), 1, None))), Some("Some failures"));
    assert_eq!(
        health_word(Some(&health(Some(1), 4, Some(Cause::Timeout)))),
        Some("Failing")
    );
    let s = Source {
        site: Some("example.org".into()),
        galleries: 3,
        bytes: 1,
        watched: 2,
        last: Some(d("2026-03-02")),
        health: Some(health(Some(1), 0, None)),
    };
    assert_eq!(source_line(&s), "2 watched · Last arrived 2 Mar 2026 · Working");
    assert_eq!(source_line(&Source::default()), "");
}
