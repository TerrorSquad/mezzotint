//! The Log screen: the session's steps from downloads on the fake site, drawn newest first, a site and Problems only;
//! a job row's Show log on one download's own steps (its job file's, written before the library opened); a hidden
//! gallery's download reading Hidden gallery; nothing under the cover; and Copy for a bug report's text keeping no
//! part of an address.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::log_view::LogView;
use mezzotint_core::download::log::Step;
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use std::path::PathBuf;
use std::time::Duration;

const NOW: u64 = 1_800_000_000_000;
/// alpha's download, as its job file names it.
const JOB: &str = "a1b2c3d4e5f6";
const ALPHA: &str = "https://www.private-host.example/galleries/alpha-trip?session=zzz";

struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn no_env(_: &str) -> Option<String> {
    None
}

/// A library with gallery alpha and alpha's finished download, whose job file holds four steps: began, a redirect to
/// another host, a page refused (a problem) and the end.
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
    let page = "https://www.private-host.example/galleries/alpha-trip";
    let to = "https://cdn.elsewhere.example/hidden-path/photo-one";
    let job = serde_json::json!({
        "id": JOB, "url": ALPHA, "selector": "#gallery", "slideshowSelector": "#slideshow", "name": "alpha",
        "status": "done", "error": null, "stated": 2, "items": [], "createdAt": "t", "updatedAt": "t",
        "log": [
            { "at": NOW, "step": { "s": "began", "url": page } },
            { "at": NOW + 1, "step": { "s": "redirected", "url": page, "to": to } },
            { "at": NOW + 2, "step": { "s": "asked", "url": to, "picture": true, "status": 403, "waitedMs": 0 } },
            { "at": NOW + 3, "step": { "s": "ended", "why": null } },
        ],
    });
    std::fs::create_dir_all(data.join("mezzotint/jobs")).unwrap();
    std::fs::write(data.join(format!("mezzotint/jobs/{JOB}.json")), job.to_string()).unwrap();
    let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
    lib.sync().unwrap();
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

fn log(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<LogView> {
    view.read_with(cx, |app, _| app.log.as_ref().map(|(l, _)| l.clone()))
        .unwrap()
}

/// The shown rows' steps, newest first, and whether each is hidden.
fn shown(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<(Step, bool)> {
    log(view, cx).read_with(cx, |v, _| {
        let rows = v.rows.clone().unwrap();
        v.shown
            .iter()
            .map(|&i| (rows[i].step.clone(), rows[i].hidden))
            .collect()
    })
}

/// Downloads on the fake site: one that arrives, one that isn't there.
fn download(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture) {
    let dl = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    for path in ["/g/logged-2-800-0", "/nothing-here"] {
        dl.add(&[f.site.url(path)]).remove(0).unwrap();
        assert!(dl.wait_idle(Duration::from_secs(20)), "{:?}", dl.snapshot());
    }
}

#[gpui_kit::test]
fn lines_drawn_and_filtered(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f);
    download(&view, cx, &f);
    click(cx, "downloads-log");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Log);
    let all = shown(&view, cx);
    assert!(all.len() > 6, "{}", all.len());
    assert!(matches!(all.last(), Some((Step::Began { .. }, false))), "newest first");
    for i in 0..3 {
        let row = Box::leak(format!("log-row-{i}").into_boxed_str());
        assert!(cx.debug_bounds(row).is_some(), "row {i} drawn");
    }
    // Problems only: the missing gallery's page and its end
    click(cx, "log-problems");
    let problems = shown(&view, cx);
    assert!(!problems.is_empty() && problems.len() < all.len());
    assert!(problems.iter().all(|(s, _)| s.problem()));
    assert!(
        problems
            .iter()
            .any(|(s, _)| matches!(s, Step::Asked { status: 404, .. }))
    );
    click(cx, "log-problems");
    // a site: every step is the fake site's; another site shows nothing
    let l = log(&view, cx);
    l.update(cx, |v, cx| v.set_site("127.0.0.1".into(), cx));
    frame(cx);
    assert_eq!(
        shown(&view, cx).len(),
        all.len() - 2,
        "all but the two ends, which name no address"
    );
    l.update(cx, |v, cx| v.set_site("example.com".into(), cx));
    frame(cx);
    assert!(shown(&view, cx).is_empty());
}

/// A job row's Show log opens the Log on that download's own steps (its job file's), and Show every download goes
/// back to the session's.
#[gpui_kit::test]
fn show_log_filters_to_one_download(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f);
    click(cx, ("job-log", 0usize));
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Log);
    assert_eq!(
        log(&view, cx).read_with(cx, |v, _| v.job.clone()),
        Some(JOB.to_string())
    );
    let steps = shown(&view, cx);
    assert_eq!(steps.len(), 4);
    assert!(matches!(steps[0], (Step::Ended { .. }, false)));
    assert!(matches!(&steps[3], (Step::Began { url }, false) if url.contains("alpha-trip")));
    assert!(cx.debug_bounds("log-one-download").is_some());
    click(cx, "log-all-downloads");
    assert_eq!(log(&view, cx).read_with(cx, |v, _| v.job.clone()), None);
    assert!(shown(&view, cx).is_empty(), "nothing ran this session");
    assert!(cx.debug_bounds("empty-log").is_some());
}

/// A hidden gallery's download: no Show log on its row, and its steps read Hidden gallery with no address, in the
/// copy too.
#[gpui_kit::test]
fn hidden_download_reads_hidden_gallery(cx: &mut TestAppContext) {
    let f = fixture(true);
    let (view, cx) = open(cx, &f);
    assert!(cx.debug_bounds("job-log").is_none());
    view.update(cx, |a, cx| a.show_log(Some((JOB.into(), String::new())), cx));
    frame(cx);
    let steps = shown(&view, cx);
    assert_eq!(steps.len(), 4);
    assert!(steps.iter().all(|(_, hidden)| *hidden));
    for i in 0..4usize {
        assert!(
            common::menu_rows(cx, ("log-row", i)).is_empty(),
            "a hidden line offers no address"
        );
    }
    let text = log(&view, cx).read_with(cx, |v, _| v.report()).unwrap();
    assert!(text.contains("Hidden gallery"));
    assert!(!text.contains("example") && !text.contains("alpha"), "{text}");
    // revealed, its addresses show
    view.update(cx, |a, cx| a.set_reveal(true, cx));
    frame(cx);
    assert!(shown(&view, cx).iter().all(|(_, hidden)| !*hidden));
}

#[gpui_kit::test]
fn nothing_under_the_cover(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f);
    view.update(cx, |a, cx| a.show_log(Some((JOB.into(), String::new())), cx));
    frame(cx);
    assert!(cx.debug_bounds("log-screen").is_some());
    assert!(cx.debug_bounds("log-row-0").is_some());
    cx.dispatch_action(mezzotint_app::privacy::QuickHide);
    frame(cx);
    assert!(cx.debug_bounds("log-screen").is_none());
    assert!(cx.debug_bounds("log-row-0").is_none());
}

/// Copy for a bug report: the shown steps on the clipboard, every address a placeholder, said at the top.
#[gpui_kit::test]
fn copy_for_a_bug_report_keeps_no_address(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (_view, cx) = open(cx, &f);
    click(cx, ("job-log", 0usize));
    click(cx, "log-copy");
    let text = cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
        .unwrap();
    assert!(text.starts_with("Mezzotint log, 4 lines"), "{text}");
    assert!(text.contains("Every address is replaced"));
    for part in [
        "private-host",
        "elsewhere",
        "example",
        "galleries",
        "alpha",
        "trip",
        "session",
        "zzz",
        "hidden-path",
        "photo-one",
        "https",
    ] {
        assert!(!text.contains(part), "{part} survived:\n{text}");
    }
    // newest first, and the same address the same placeholder on every line
    assert!(text.contains("Picture answered 403 · site-1/p1/p2"), "{text}");
    assert!(text.contains("Sent on to site-1/p1/p2 · site-2/p3/p4"), "{text}");
    assert!(text.contains("Started · site-2/p3/p4"), "{text}");
}

/// A line that shows an address: its right-click menu opens and copies that address; a line with none offers nothing.
#[gpui_kit::test]
fn line_address_open_and_copy(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f);
    view.update(cx, |a, cx| a.show_log(Some((JOB.into(), String::new())), cx));
    frame(cx);
    // newest first: ended (no address), asked, redirected, began
    assert!(
        common::menu_rows(cx, ("log-row", 0usize)).is_empty(),
        "the end names no address"
    );
    let page = "https://www.private-host.example/galleries/alpha-trip".to_string();
    assert_eq!(
        common::open_and_copy(cx, ("log-row", 3usize)),
        (Some(page.clone()), Some(page))
    );
    let to = "https://cdn.elsewhere.example/hidden-path/photo-one".to_string();
    assert_eq!(
        common::open_and_copy(cx, ("log-row", 1usize)),
        (Some(to.clone()), Some(to))
    );
}

/// Clear log empties the Log and the job file on disk; the download stays.
#[gpui_kit::test]
fn clear_log_empties_it(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f);
    click(cx, ("job-log", 0usize));
    assert_eq!(shown(&view, cx).len(), 4);
    click(cx, "log-clear");
    frame(cx);
    assert!(shown(&view, cx).is_empty());
    assert!(cx.debug_bounds("empty-log").is_some());
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    assert!(
        dl.job(JOB).unwrap().log.is_empty(),
        "the download stays, without its steps"
    );
    let file = std::fs::read_to_string(f.data.join(format!("mezzotint/jobs/{JOB}.json"))).unwrap();
    assert!(!file.contains("redirected") && !file.contains("hidden-path"), "{file}");
}
