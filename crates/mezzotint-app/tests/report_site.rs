//! **Report this site…** (M48, ADR 0042): a failed download whose site may have changed (or that failed for a reason
//! nothing names) offers a preview of a new GitHub issue, every address and the site's name a placeholder; **Open on
//! GitHub** opens that one pinned address, once. Never on a hidden gallery's row, never covered or locked; the
//! cover, the panic key, a lock and a closed window take the preview.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::texts;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::DownloadsView;
use mezzotint_app::panic::Panic;
use mezzotint_app::report::{self, Fields, ISSUE_PREFIX, LEFT_OUT, MAX_URL};
use mezzotint_app::report_site::{self, INTRO, ReportSiteView, TITLE};
use mezzotint_core::download::job::{Counts, FailReason, Failure, JobStatus, JobSummary};
use mezzotint_core::download::log::{Row, Step};
use mezzotint_core::stored::write_stored;
use std::path::Path;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(TestWindowExt::render_frame);
    }
    cx.run_until_parked();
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
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn painted(cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        window.render_frame(cx);
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// The window on a library (keyed with `key`), its engine started, showing Downloads.
fn open<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = common::library(home, key, &[("alpha", 1)]);
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "autoRetry": { "mode": "off" } }"#;
    write_stored(
        &data.join("test-downloads.json"),
        settings.as_bytes(),
        key.map(|k| mezzotint_core::key::Key::parse(k).unwrap()).as_ref(),
    )
    .unwrap();
    let mut vars = vec![
        ("DATA_DIR", data.to_str().unwrap().to_string()),
        // the fake site is on the loopback, which the private-network guard lets through only with this
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1".to_string()),
    ];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k.to_string()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.downloads.is_some()), "engine started");
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(1200.)));
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    (view, cx)
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<DownloadsView> {
    view.read_with(cx, |a, _| a.downloads_view.clone()).unwrap()
}

fn seed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, rows: Vec<JobSummary>) {
    screen(view, cx).update(cx, |v, cx| {
        v.rows = rows;
        v.recount(true, cx);
    });
    frames(cx);
}

/// A failed row for `reason` (none: it found no pictures, as a site that changed).
fn failed(id: &str, reason: Option<FailReason>) -> JobSummary {
    JobSummary {
        id: id.into(),
        url: format!("https://a.example/g/{id}"),
        title: id.into(),
        status: JobStatus::Failed,
        error: None,
        reason,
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
    }
}

fn report(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Entity<ReportSiteView>> {
    view.read_with(cx, |a, _| a.report.clone())
}

/// The preview's fields, once built off the UI thread.
fn fields(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Fields {
    for _ in 0..200 {
        frames(cx);
        if let Some(f) = report(view, cx).and_then(|r| r.read_with(cx, |r, _| r.fields().cloned())) {
            return f;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the preview's fields never arrived");
}

#[gpui_kit::test]
fn report_button_on_site_changed_and_other_rows_only(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), None);
    let full = failed("full", Some(FailReason::DiskFull));
    let mut signin = failed("s1", Some(FailReason::Blocked));
    signin.bot_check = Some("https://a.example/login".into());
    signin.sign_in = true;
    let mut done = failed("done", None);
    done.status = JobStatus::Done;
    // one row at a time, so each is drawn whatever the window's height
    for (row, want) in [
        (failed("empty", None), true),
        (failed("plugin", Some(FailReason::Plugin)), true),
        (failed("other", Some(FailReason::Timeout)), true),
        (failed("slow", Some(FailReason::SlowDown)), false),
        (failed("gone", Some(FailReason::Missing)), false),
        (failed("kept", Some(FailReason::Robots)), false),
        (full, false),
        (signin, false),
        (done, false),
    ] {
        let id = row.id.clone();
        let cause = Failure::of(&row);
        assert_eq!(
            mezzotint_app::downloads::reportable(&row, false),
            want,
            "{id}: {cause:?}"
        );
        seed(&view, cx, vec![row]);
        assert_eq!(drawn(cx, ("row-report", 0usize)), want, "{id}: {cause:?}");
    }
    // it opens the preview over Downloads, which the crawler and the walk see
    seed(&view, cx, vec![failed("empty", None)]);
    click(cx, ("row-report", 0usize));
    assert!(report(&view, cx).is_some());
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Downloads);
    let _ = fields(&view, cx);
    let text = painted(cx);
    assert!(text.contains(TITLE) && text.contains(INTRO), "{text}");
    assert!(drawn(cx, "report-open") && drawn(cx, "report-cancel"));
    let place = view.read_with(cx, mezzotint_app::qa::walk::place);
    assert!(place.overlays.contains(&"report-site"), "{place:?}");
    // Esc closes it, and so does Cancel
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(report(&view, cx).is_none(), "Esc closes");
    click(cx, ("row-report", 0usize));
    click(cx, "report-cancel");
    assert!(report(&view, cx).is_none(), "Cancel closes");
    assert_eq!(cx.opened_url(), None, "nothing opened");
    // the palette's runs for the newest row that offers it
    assert!(cx.update(|window, cx| mezzotint_app::actions::run("downloads.report_site", window, cx)));
    frames(cx);
    assert!(report(&view, cx).is_some());
}

#[gpui_kit::test]
fn never_on_hidden_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), None);
    assert!(!mezzotint_app::downloads::reportable(&failed("empty", None), true));
    seed(&view, cx, vec![failed("empty", None)]);
    assert!(drawn(cx, ("row-report", 0usize)), "in sight: offered");
    // Safe mode: a row naming no gallery marked safe is out of sight
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frames(cx);
    assert!(!drawn(cx, ("row-report", 0usize)), "out of sight: not offered");
    // nor from the palette, nor asked for by its id
    cx.update(|window, cx| mezzotint_app::actions::run("downloads.report_site", window, cx));
    view.update_in(cx, |a, window, cx| a.open_report(Some("empty"), window, cx));
    frames(cx);
    assert!(report(&view, cx).is_none());
}

/// A real failure from the fake site: the preview and the issue's address carry placeholders, never its host.
#[gpui_kit::test]
fn preview_shows_placeholders_not_addresses(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), None);
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    let url = site.url("/page/1");
    assert!(dl.add(std::slice::from_ref(&url))[0].is_ok());
    assert!(dl.wait_idle(Duration::from_secs(30)));
    screen(&view, cx).update(cx, DownloadsView::refresh);
    frames(cx);
    let row = screen(&view, cx).read_with(cx, |v, _| v.rows[0].clone());
    assert_eq!(Failure::of(&row), Some(Failure::SiteChanged), "{row:?}");
    click(cx, ("row-report", 0usize));
    let f = fields(&view, cx);
    let host = url::Url::parse(&url).unwrap();
    let host = host.host_str().unwrap();
    let origin = site.url("");
    // the Downloads row behind still shows its own address: only the preview is read
    let text = report_site::preview(&f);
    let issue = report::issue_url(&f);
    for shown in [&text, &issue, &f.steps] {
        assert!(!shown.contains(host), "the host appears: {shown}");
        assert!(!shown.contains(&origin), "the address appears: {shown}");
    }
    assert!(f.steps.contains("site-1"), "placeholders: {}", f.steps);
    let drawn_text = painted(cx);
    assert!(
        drawn_text.contains(&text),
        "the preview draws exactly what is sent: {drawn_text}"
    );
    assert_eq!(f.cause, "Found no pictures: the site may have changed");
    assert!(text.contains(&f.title) && text.contains(&f.version), "{text}");
    let current = mezzotint_core::update::CURRENT;
    assert!(f.version.starts_with(&format!("{current}; ")), "{}", f.version);
    assert!(
        text.contains(&format!("Mezzotint version: {current};")),
        "the name once, not \"Mezzotint version: Mezzotint\": {text}"
    );
    drop(rt);
}

#[gpui_kit::test]
fn open_on_github_opens_one_pinned_url(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), None);
    seed(&view, cx, vec![failed("other", Some(FailReason::Timeout))]);
    click(cx, ("row-report", 0usize));
    let f = fields(&view, cx);
    assert_eq!(
        f.cause,
        report_site::FAILED,
        "the engine's message may carry the address"
    );
    assert_eq!(cx.opened_url(), None, "nothing until Open on GitHub");
    click(cx, "report-open");
    let opened = cx.opened_url().expect("the browser opened");
    assert!(opened.starts_with(ISSUE_PREFIX), "{opened}");
    assert!(opened.contains("template=site-broke.yml"), "{opened}");
    assert_eq!(opened, report::issue_url(&f));
    assert!(report(&view, cx).is_none(), "it closes: one open per click");
    assert!(!drawn(cx, "report-open"));
}

#[test]
fn url_capped_keeping_last_steps() {
    // 600 steps, newest first as the log lists them
    let rows: Vec<Row> = (0..600u64)
        .rev()
        .map(|i| Row {
            at: 1_765_000_000_000 + i * 1000,
            job: Some("j".into()),
            hidden: false,
            step: Step::Began {
                url: format!("https://gallery.example.org/album/{i}/photos?page={i}"),
            },
        })
        .collect();
    let install = mezzotint_core::packaging::Install::Native;
    let f = report_site::fields(&install, Some(Failure::SiteChanged), Some(&rows));
    let url = report::issue_url(&f);
    assert!(url.len() <= MAX_URL, "{}", url.len());
    assert!(!url.contains("gallery.example.org"));
    let fitted = f.fitted();
    assert!(
        fitted.steps.starts_with("Mezzotint log, 600 lines"),
        "the heading stays"
    );
    assert!(fitted.steps.ends_with(LEFT_OUT), "said in the text");
    let newest = f.steps.lines().nth(2).unwrap();
    let oldest = f.steps.lines().rev().find(|l| !l.is_empty()).unwrap();
    assert!(fitted.steps.contains(newest), "the newest step stays");
    assert!(!fitted.steps.contains(oldest), "the oldest goes");
    // the preview shows exactly what is sent
    assert!(report_site::preview(&f).ends_with(&fitted.steps));
}

#[gpui_kit::test]
fn refused_covered_and_locked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), Some(K1));
    seed(&view, cx, vec![failed("empty", None)]);
    click(cx, ("row-report", 0usize));
    let f = fields(&view, cx);
    // covered: no browser, and no preview opens
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!view.update(cx, |a, cx| report::open(a, &f, cx)));
    view.update_in(cx, |a, window, cx| a.open_report(Some("empty"), window, cx));
    assert!(report(&view, cx).is_none(), "none under the cover");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    // locked
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| matches!(a.screen, Screen::KeyNeeded { .. })));
    assert!(!view.update(cx, |a, cx| report::open(a, &f, cx)));
    assert_eq!(cx.opened_url(), None, "nothing opened");
}

#[gpui_kit::test]
fn dialog_closed_by_cover_lock_panic(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), Some(K1));
    seed(&view, cx, vec![failed("empty", None)]);
    let open_it = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        click(cx, ("row-report", 0usize));
        let held = report(view, cx).expect("the preview opens").downgrade();
        assert!(painted(cx).contains(TITLE));
        held
    };
    // the cover
    let held = open_it(&view, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        report(&view, cx).is_none() && held.upgrade().is_none(),
        "the cover takes it"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(report(&view, cx).is_none(), "and it doesn't come back with the cover");
    // a closed window
    let held = open_it(&view, cx);
    view.update(cx, MezzotintApp::detach);
    cx.run_until_parked();
    assert!(
        report(&view, cx).is_none() && held.upgrade().is_none(),
        "a closed window lets it go"
    );
    view.update_in(cx, MezzotintApp::attach);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    seed(&view, cx, vec![failed("empty", None)]);
    // the panic key (a keyed library: it locks too)
    let held = open_it(&view, cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    frames(cx);
    assert!(
        report(&view, cx).is_none() && held.upgrade().is_none(),
        "the panic key takes it"
    );
}

/// A lock on its own takes it too (the panic key's lock above follows its cover).
#[gpui_kit::test]
fn dialog_closed_by_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), Some(K1));
    seed(&view, cx, vec![failed("empty", None)]);
    click(cx, ("row-report", 0usize));
    let held = report(&view, cx).unwrap().downgrade();
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(
        report(&view, cx).is_none() && held.upgrade().is_none(),
        "the lock takes it"
    );
}

/// A preview opened on a hidden gallery's row during a reveal goes when the reveal ends, nothing opened; one open when
/// Safe mode comes on goes too (`sight_changed`'s narrowing).
#[gpui_kit::test]
fn dialog_closed_by_narrowing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), None);
    // alpha's own address, and alpha hidden: the row reads Hidden gallery
    let mut row = failed("empty", None);
    row.url = "https://example.com/alpha".into();
    view.update(cx, |a, cx| {
        a.apply_edit(mezzotint_core::edits::Edit::Hide(vec![("alpha".into(), true)]), cx);
    });
    frames(cx);
    seed(&view, cx, vec![row]);
    screen(&view, cx).update(cx, DownloadsView::sight_changed);
    frames(cx);
    assert!(!drawn(cx, ("row-report", 0usize)), "a hidden gallery's row offers none");
    view.update(cx, |a, cx| a.set_reveal(true, cx));
    frames(cx);
    assert!(drawn(cx, ("row-report", 0usize)), "revealed: offered");
    click(cx, ("row-report", 0usize));
    let held = report(&view, cx).expect("the preview opens").downgrade();
    view.update(cx, |a, cx| a.set_reveal(false, cx));
    frames(cx);
    assert!(
        report(&view, cx).is_none() && held.upgrade().is_none(),
        "the reveal's end takes it"
    );
    assert_eq!(cx.opened_url(), None, "nothing opened");
    // Safe mode on, over a row in sight (nothing hidden: every row shows)
    view.update(cx, |a, cx| {
        a.apply_edit(mezzotint_core::edits::Edit::Hide(vec![("alpha".into(), false)]), cx);
    });
    frames(cx);
    seed(&view, cx, vec![failed("other", Some(FailReason::Timeout))]);
    screen(&view, cx).update(cx, DownloadsView::sight_changed);
    frames(cx);
    click(cx, ("row-report", 0usize));
    let held = report(&view, cx).expect("the preview opens").downgrade();
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frames(cx);
    assert!(
        report(&view, cx).is_none() && held.upgrade().is_none(),
        "Safe mode takes it"
    );
}

/// A picture opened with Open with over the preview: as the plain viewer closes, the keyboard goes back to the
/// preview, so Esc still closes it.
#[gpui_kit::test]
fn plain_viewer_closing_gives_the_preview_its_keyboard(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), None);
    seed(&view, cx, vec![failed("empty", None)]);
    click(cx, ("row-report", 0usize));
    let _ = fields(&view, cx);
    let a = mezzotint_app::send::parse_args(&["file:///p/a.png".to_string()]);
    view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.loose.is_some()), "the plain viewer on top");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.loose.is_none()),
        "Esc closes the plain viewer"
    );
    assert!(report(&view, cx).is_some(), "the preview is still there");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(report(&view, cx).is_none(), "the next Esc closes the preview");
}
