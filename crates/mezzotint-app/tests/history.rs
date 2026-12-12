//! The History screen (ADR 0035) on a library whose history was written before it opened: rows newest first, the
//! search and the two filters, Open, Download again through the Downloads box, a hidden gallery's row, nothing under
//! the cover, and Clear history… asking first.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::history_view::HistoryView;
use mezzotint_core::download::history::{History, Kind, Outcome};
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const NOW: u64 = 1_800_000_000_000;

struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn no_env(_: &str) -> Option<String> {
    None
}

/// A library with gallery alpha, and a history of four addresses, oldest first: alpha's (downloaded), an
/// example.org favourites folder, a fake site gallery that failed, and a watched page on example.org.
fn fixture(hide_alpha: bool) -> Fixture {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let s = serde_json::json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
    lib.sync().unwrap();
    let mut h = History::default();
    h.record(
        Kind::Gallery,
        "https://example.com/alpha",
        Some("alpha"),
        Outcome::Downloaded { pictures: 2 },
        NOW,
    );
    h.record(
        Kind::Favourites,
        "https://example.org/fav?f=1",
        None,
        Outcome::Found { galleries: 3 },
        NOW + 1,
    );
    h.record(
        Kind::Gallery,
        &site.url("/g/again-2-800-0"),
        None,
        Outcome::Failed {
            why: "The page didn't answer".into(),
        },
        NOW + 2,
    );
    h.record(
        Kind::Subscription,
        "https://example.org/g/watched",
        None,
        Outcome::Watching,
        NOW + 3,
    );
    h.save(&lib).unwrap();
    if hide_alpha {
        lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), NOW).unwrap();
    }
    drop(lib);
    Fixture { site, data, d, _rt: rt }
}

fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frame(cx);
    assert!(
        view.read_with(cx, |app, _| app.downloads.is_some()),
        "the engine started"
    );
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    click(cx, "downloads-history");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::History);
    (view, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frame(cx);
}

fn history(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<HistoryView> {
    view.read_with(cx, |app, _| app.history.as_ref().map(|(h, _)| h.clone()))
        .unwrap()
}

/// The shown rows' addresses ("" for a hidden one), newest first.
fn shown(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    history(view, cx).read_with(cx, |v, _| {
        let rows = v.rows.clone().unwrap();
        v.shown
            .iter()
            .map(|&i| rows[i].url.clone().unwrap_or_default())
            .collect()
    })
}

fn search(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, text: &str) {
    let input = history(view, cx).read_with(cx, |v, _| v.search.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.set_value(text.to_string(), window, cx)));
    frame(cx);
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn rows_search_and_filters(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f);
    let failed = f.site.url("/g/again-2-800-0");
    assert_eq!(
        shown(&view, cx),
        [
            "https://example.org/g/watched",
            failed.as_str(),
            "https://example.org/fav?f=1",
            "https://example.com/alpha",
        ],
        "newest first"
    );
    for i in 0..4 {
        let row = Box::leak(format!("history-row-{i}").into_boxed_str());
        assert!(cx.debug_bounds(row).is_some(), "row {i} drawn");
    }
    search(&view, cx, "FAV");
    assert_eq!(
        shown(&view, cx),
        ["https://example.org/fav?f=1"],
        "the address, case ignored"
    );
    search(&view, cx, "example.org");
    assert_eq!(shown(&view, cx).len(), 2, "by site");
    search(&view, cx, "");
    let h = history(&view, cx);
    h.update(cx, |v, cx| v.filter(Some(Kind::Gallery), 0, cx));
    assert_eq!(shown(&view, cx), [failed.as_str(), "https://example.com/alpha"]);
    h.update(cx, |v, cx| v.filter(None, 3, cx));
    assert_eq!(shown(&view, cx), [failed.as_str()], "failed only");
    h.update(cx, |v, cx| v.filter(None, 0, cx));
    frame(cx);
    click(cx, ("history-open", 3usize));
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery("alpha".into())
    );
}

/// Download again is the Downloads box's own Download: the address arrives as a job on the engine, the screen is
/// Downloads, and the history moves it to the top as it settles.
#[gpui_kit::test]
fn download_again_goes_through_the_box(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f);
    let url = f.site.url("/g/again-2-800-0");
    click(cx, ("history-again", 1usize));
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Downloads);
    let dl = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    assert!(dl.snapshot().iter().any(|j| j.url == url), "{:?}", dl.snapshot());
    assert!(dl.wait_idle(Duration::from_secs(10)));
    let rows = dl.history().unwrap();
    assert_eq!(rows[0].url.as_deref(), Some(url.as_str()));
    assert!(rows[0].outcome == Outcome::Downloaded { pictures: 2 }, "settled");
}

/// A hidden gallery's row has no address and no buttons until the hidden galleries are revealed; a search never
/// finds it by its address.
#[gpui_kit::test]
fn hidden_row_until_revealed(cx: &mut TestAppContext) {
    let f = fixture(true);
    let (view, cx) = open(cx, &f);
    let urls = shown(&view, cx);
    assert_eq!(urls[3], "", "alpha's row: Hidden gallery");
    assert!(
        common::menu_rows(cx, ("history-row", 3usize)).is_empty(),
        "no address to open or copy"
    );
    assert_eq!(
        common::menu_rows(cx, ("history-row", 0usize)),
        ["Open in browser", "Copy address"]
    );
    let gallery = history(&view, cx).read_with(cx, |v, _| v.rows.as_ref().unwrap()[3].gallery.clone());
    assert_eq!(gallery, None, "nothing to open, nothing to download again");
    search(&view, cx, "alpha");
    assert_eq!(shown(&view, cx), Vec::<String>::new());
    search(&view, cx, "");
    view.update(cx, |a, cx| a.set_reveal(true, cx));
    frame(cx);
    assert_eq!(shown(&view, cx)[3], "https://example.com/alpha");
    let alpha = "https://example.com/alpha".to_string();
    assert_eq!(
        common::open_and_copy(cx, ("history-row", 3usize)),
        (Some(alpha.clone()), Some(alpha))
    );
    // and a narrowing drops what was drawn at once, before the rows are read again
    view.update(cx, |a, cx| a.set_reveal(false, cx));
    assert!(history(&view, cx).read_with(cx, |v, _| v.rows.is_none()));
    frame(cx);
    assert_eq!(shown(&view, cx)[3], "");
}

#[gpui_kit::test]
fn nothing_under_the_cover(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (_view, cx) = open(cx, &f);
    assert!(cx.debug_bounds("history-screen").is_some());
    cx.dispatch_action(mezzotint_app::privacy::QuickHide);
    frame(cx);
    assert!(cx.debug_bounds("history-screen").is_none());
    assert!(cx.debug_bounds("history-row-0").is_none());
}

/// Clear history… asks first; Esc keeps everything; with a site typed it offers that site alone; Clear all empties it.
#[gpui_kit::test]
fn clear_asks_first(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f);
    let dl = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    click(cx, "history-clear");
    assert!(cx.debug_bounds("history-clear-dialog").is_some());
    let site = history(&view, cx).read_with(cx, |v, _| v.asking.clone());
    assert_eq!(site, Some(None), "no site typed");
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(cx.debug_bounds("history-clear-dialog").is_none());
    assert_eq!(dl.history().unwrap().len(), 4, "nothing cleared");
    search(&view, cx, "example.org");
    click(cx, "history-clear");
    click(cx, "history-clear-site");
    until("the site's rows go", || dl.history().unwrap().len() == 2);
    frame(cx);
    search(&view, cx, "");
    assert_eq!(shown(&view, cx).len(), 2);
    assert!(shown(&view, cx).iter().all(|u| !u.contains("example.org")));
    click(cx, "history-clear");
    click(cx, "history-clear-all");
    until("everything goes", || dl.history().unwrap().is_empty());
    frame(cx);
    assert!(cx.debug_bounds("empty-history").is_some());
    let raw = std::fs::read(f.data.join("mezzotint/history.json")).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("example"), "off the disk");
}

/// The toolbar's count (`chrome::toolbar`) shows whole or not at all, never cut mid-word ("7 addre" at 1024 px
/// beside Back): squeezed, it sits on a clipped second line, wholly below the bar.
#[gpui_kit::test]
fn toolbar_count_whole_or_gone(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let f = fixture(false);
    let (_view, cx) = open(cx, &f);
    for (w, size) in [
        (1600., TextSize::Default),
        (1024., TextSize::Default),
        (1024., TextSize::Larger),
    ] {
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(w), gpui_kit::px(700.)));
        cx.update(|window, cx| {
            let look = Look {
                text_size: size,
                ..Look::default()
            };
            look::apply(look, window.appearance(), cx);
        });
        frame(cx);
        frame(cx);
        let (shown, text) = cx.update(|window, cx| {
            window.render_frame(cx);
            (
                window.find("toolbar-meta").bounds(),
                window.find("toolbar-meta-text").bounds(),
            )
        });
        let inside = text.left() >= shown.left() - gpui_kit::px(0.5)
            && text.right() <= shown.right() + gpui_kit::px(0.5)
            && text.top() >= shown.top() - gpui_kit::px(0.5)
            && text.bottom() <= shown.bottom() + gpui_kit::px(0.5);
        let gone = text.top() >= shown.bottom();
        assert!(inside || gone, "{w} {size:?}: the count cut: {text:?} in {shown:?}");
        if w > 1500. {
            assert!(inside, "room to spare: the count shows");
        }
        if size == TextSize::Larger {
            assert!(
                gone,
                "no room beside Back and the filters at 1024 px: the count goes whole"
            );
        }
    }
}
