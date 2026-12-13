//! Settings › About and the update banner (M26 Task 5, ADR 0026 decisions 5 and 6): the version, build and licences
//! shown, Copy details without a path, the third-party list scrolling, the update section absent while the check is
//! off in this build, and, with the test seam pointing the check at the fake site: once a day on the executor's
//! clock, never under the cover or while locked, a banner once per version, Dismiss remembered, Release notes one
//! page per click, a failure only said on About.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::about::{self, NOT_OPEN, Shown};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::prefs::Prefs;
use mezzotint_app::settings::Category;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::update;
use mezzotint_fake_site::{LATEST_RELEASE, Release, Site};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// The seam is process-wide: tests that set it take turns (nextest runs each in its own process anyway).
static SEAM: Mutex<()> = Mutex::new(());

struct Seam(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Seam {
    fn set(url: Option<String>) -> Seam {
        let g = SEAM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *update::TEST_URL.write().unwrap() = url;
        Seam(g)
    }
}

impl Drop for Seam {
    fn drop(&mut self) {
        *update::TEST_URL.write().unwrap() = None;
    }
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

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn drawn(cx: &mut VisualTestContext, id: &'static str) -> bool {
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

fn until(cx: &mut VisualTestContext, what: &str, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..500 {
        frames(cx);
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{what} never happened");
}

/// The fake site answering GitHub's latest release, on a runtime the test owns.
struct Fixture {
    site: Site,
    d: tempfile::TempDir,
    data: PathBuf,
    _rt: tokio::runtime::Runtime,
}

fn fixture(keyed: bool) -> Fixture {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), keyed.then_some(K1), &[("alpha", 1)]);
    Fixture { site, d, data, _rt: rt }
}

/// The window on the fixture's library, private addresses let through to the fake site, the engine started.
fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture, keyed: bool) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut vars = vec![
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    if keyed {
        vars.push(("MEZZOTINT_KEY", K1));
    }
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    until(cx, "the engine started", |cx| {
        view.read_with(cx, |a, _| a.downloads.is_some())
    });
    (view, cx)
}

fn checks(f: &Fixture) -> usize {
    f.site.hits_to(LATEST_RELEASE).len()
}

fn turn_on(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update(cx, |a, cx| a.set_update_check(true, cx));
    frames(cx);
}

/// Moves the executor's clock by `by`, then lets what it woke run.
fn advance(cx: &mut VisualTestContext, by: Duration) {
    cx.executor().advance_clock(by);
    frames(cx);
}

/// Waits for a check in flight to land.
fn settled(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    until(cx, "the check landed", |cx| {
        view.read_with(cx, |a, _| !a.update.checking)
    });
}

/// The latest release the fake site answers with: `tag`, on Mezzotint's releases page.
fn release(tag: &str) -> Release {
    Release {
        tag: tag.into(),
        ..Release::default()
    }
}

fn page(tag: &str) -> String {
    format!("https://github.com/TerrorSquad/mezzotint/releases/tag/{tag}")
}

#[gpui_kit::test]
fn about_shows_version_and_build(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f, false);
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::OpenAbout), cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Settings);
    assert_eq!(view.read_with(cx, |a, _| a.settings_category), Category::About);
    let shown = painted(cx);
    for want in [
        update::CURRENT,
        about::build(),
        about::target(),
        about::LICENCE,
        "Data folder",
    ] {
        assert!(shown.iter().any(|t| t == want), "{want} isn't drawn: {shown:?}");
    }
    assert_ne!(about::target(), "");
    // the data folder under the home folder, written from `~`
    let rel = f.data.strip_prefix(f.d.path()).unwrap();
    let folder = format!("~/{}", rel.display());
    assert!(shown.contains(&folder), "{folder} isn't drawn: {shown:?}");
}

#[gpui_kit::test]
fn copy_details_has_no_paths(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f, false);
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    click(cx, "about-copy-details");
    let copied = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .expect("text on the clipboard");
    assert!(
        copied.starts_with(&format!("Mezzotint {}\n", update::CURRENT)),
        "{copied}"
    );
    for line in ["Build: ", "Target: ", "Packaging: "] {
        assert!(copied.contains(line), "{line} missing: {copied}");
    }
    assert!(
        !copied.contains('/') && !copied.contains('~') && !copied.contains('\\'),
        "a path: {copied}"
    );
    let home = f.d.path().to_string_lossy().to_string();
    assert!(!copied.contains(&home));
    // nor the library's id
    let id = std::fs::read_to_string(f.data.join("mezzotint/library-id.json")).unwrap_or_default();
    let id: serde_json::Value = serde_json::from_str(&id).unwrap_or_default();
    if let Some(id) = id.get("id").and_then(|v| v.as_str()) {
        assert!(!copied.contains(id), "the library id: {copied}");
    }
    assert_eq!(copied.lines().count(), 4, "{copied}");
}

#[gpui_kit::test]
fn third_party_dialog_scrolls(cx: &mut TestAppContext) {
    let f = fixture(false);
    let (view, cx) = open(cx, &f, false);
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    click(cx, "about-third-party");
    assert_eq!(view.read_with(cx, |a, _| a.about_text), Some(Shown::ThirdParty));
    let lines = Shown::ThirdParty.lines();
    assert!(lines.len() > 1000, "the whole list: {} lines", lines.len());
    let first = painted(cx);
    assert!(first.iter().any(|t| t == "Third-party licences"));
    let last = lines.iter().rev().find(|l| !l.trim().is_empty()).unwrap().to_string();
    assert!(
        first.contains(&lines[3].to_string()),
        "the list's top is drawn: {first:?}"
    );
    assert!(!first.contains(&last), "the end isn't drawn before scrolling");
    view.update(cx, |a, _| {
        a.about_scroll
            .scroll_to_item(lines.len() - 1, gpui_kit::ScrollStrategy::Bottom);
    });
    frames(cx);
    let end = painted(cx);
    assert!(end.contains(&last), "{last} isn't drawn after scrolling: {end:?}");
    // the dialog holds the keyboard; Esc closes it
    assert!(view.read_with(cx, |a, _| a.dialog_open()));
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.about_text), None);
    // the licence too
    click(cx, "about-view-licence");
    assert!(painted(cx).iter().any(|t| t.contains("GNU GENERAL PUBLIC LICENSE")));
    click(cx, "about-text-close");
    assert_eq!(view.read_with(cx, |a, _| a.about_text), None);
}

#[gpui_kit::test]
/// A shipped build has the check (`update::ENABLED`); a test build without an address of its own draws it as a closed
/// build does and never asks the real GitHub.
fn update_row_hidden_without_an_address(cx: &mut TestAppContext) {
    const { assert!(update::ENABLED, "a shipped build offers the update check") };
    let f = fixture(false);
    let (view, cx) = open(cx, &f, false);
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    assert!(!drawn(cx, "check-updates-switch"));
    assert!(!drawn(cx, "about-check-now"));
    assert!(painted(cx).iter().any(|t| t == NOT_OPEN));
    // no action to run, and nothing asked even with the pref on
    let ids: Vec<&str> = cx.update(|window, cx| {
        mezzotint_app::actions::available(window, cx)
            .iter()
            .map(|d| d.id)
            .collect()
    });
    assert!(ids.contains(&"about.open") && ids.contains(&"about.copy_details"));
    assert!(!ids.contains(&"about.check_updates") && !ids.contains(&"about.release_notes"));
    view.update(cx, |a, cx| {
        a.prefs.updates.check = true;
        a.check_updates(cx);
    });
    advance(cx, Duration::from_hours(48));
    assert_eq!(checks(&f), 0);
    assert!(view.read_with(cx, |a, _| a.prefs.updates.last_checked.is_none()));
    // search doesn't offer the row its page won't draw
    let found = mezzotint_app::settings::matching("updates", |o| view.read_with(cx, |a, _| a.settings_row_shown(o)));
    assert!(found.is_empty(), "{found:?}");
}

#[gpui_kit::test]
fn check_runs_once_a_day(cx: &mut TestAppContext) {
    let f = fixture(false);
    let _seam = Seam::set(Some(f.site.url(LATEST_RELEASE)));
    let (view, cx) = open(cx, &f, false);
    // off by default: nothing asked
    advance(cx, Duration::from_secs(120));
    assert_eq!(checks(&f), 0, "off at first");
    turn_on(&view, cx);
    advance(cx, update::START_DELAY.checked_sub(Duration::from_secs(1)).unwrap());
    assert_eq!(checks(&f), 0, "not before a minute");
    advance(cx, Duration::from_secs(2));
    settled(&view, cx);
    assert_eq!(checks(&f), 1);
    assert!(view.read_with(cx, |a, _| a.prefs.updates.last_checked.is_some()));
    advance(cx, Duration::from_hours(23));
    assert_eq!(checks(&f), 1, "not again within the day");
    advance(cx, Duration::from_secs(3601));
    settled(&view, cx);
    assert_eq!(checks(&f), 2, "again a day later");
    // Check now asks at once
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    click(cx, "about-check-now");
    settled(&view, cx);
    assert_eq!(checks(&f), 3);
    // and saved: lastChecked in prefs.json's updates
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    until(cx, "prefs saved", |_| Prefs::load(&lib).updates.last_checked.is_some());
}

#[gpui_kit::test]
fn no_check_while_locked_or_covered(cx: &mut TestAppContext) {
    let f = fixture(true);
    let _seam = Seam::set(Some(f.site.url(LATEST_RELEASE)));
    let (view, cx) = open(cx, &f, true);
    turn_on(&view, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    advance(cx, Duration::from_mins(10));
    assert_eq!(checks(&f), 0, "none under the cover");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    advance(cx, about::RETRY + Duration::from_secs(1));
    settled(&view, cx);
    assert_eq!(checks(&f), 1, "the cover down, the check runs");
    // locked: nothing, even a day later (and Check now can't reach it)
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()));
    view.update(cx, MezzotintApp::check_updates);
    advance(cx, Duration::from_hours(48));
    assert_eq!(checks(&f), 1, "none while locked");
}

/// A check that finds `tag`, through Check now.
fn check_now(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update(cx, MezzotintApp::check_updates);
    frames(cx);
    settled(view, cx);
}

#[gpui_kit::test]
fn banner_once_per_version(cx: &mut TestAppContext) {
    let f = fixture(false);
    let _seam = Seam::set(Some(f.site.url(LATEST_RELEASE)));
    f.site.set(|k| k.release = release("v99.0.0"));
    let (view, cx) = open(cx, &f, false);
    turn_on(&view, cx);
    check_now(&view, cx);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    assert!(drawn(cx, "update-banner"));
    assert!(painted(cx).iter().any(|t| t == "Mezzotint 99.0.0 is available."));
    // only on Galleries
    view.update(cx, |a, cx| a.go(Screen::Downloads, cx));
    frames(cx);
    assert!(!drawn(cx, "update-banner"));
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    // never under the cover
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!drawn(cx, "update-banner"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    click(cx, "update-banner-dismiss");
    assert!(!drawn(cx, "update-banner"), "dismissed");
    // the same version found again: still dismissed
    check_now(&view, cx);
    assert!(!drawn(cx, "update-banner"), "once per version");
    // a newer one shows
    f.site.set(|k| k.release = release("v100.0.0"));
    check_now(&view, cx);
    assert!(drawn(cx, "update-banner"));
    assert!(painted(cx).iter().any(|t| t == "Mezzotint 100.0.0 is available."));
    // and the setting off takes the banner away
    view.update(cx, |a, cx| a.set_update_check(false, cx));
    frames(cx);
    assert!(!drawn(cx, "update-banner"));
}

#[gpui_kit::test]
fn dismiss_remembers_version(cx: &mut TestAppContext) {
    let f = fixture(false);
    let _seam = Seam::set(Some(f.site.url(LATEST_RELEASE)));
    let (view, cx) = open(cx, &f, false);
    turn_on(&view, cx);
    check_now(&view, cx);
    click(cx, "update-banner-dismiss");
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    until(cx, "dismissed saved", |_| {
        Prefs::load(&lib).updates.dismissed.as_deref() == Some("99.0.0")
    });
    let saved = Prefs::load(&lib).updates;
    assert!(saved.check);
    assert_eq!(saved.latest.unwrap().url, page("v99.0.0"));
    // read back by another open of the same library: still no banner
    drop(lib);
    let lib = OpenLibrary::open(f.data.clone(), &|_: &str| None, None).unwrap();
    let prefs = Prefs::load(&lib);
    assert!(about::banner_release(&prefs.updates).is_none());
}

#[gpui_kit::test]
fn release_notes_one_open_per_click(cx: &mut TestAppContext) {
    let f = fixture(false);
    let _seam = Seam::set(Some(f.site.url(LATEST_RELEASE)));
    let (view, cx) = open(cx, &f, false);
    turn_on(&view, cx);
    assert_eq!(cx.opened_url(), None);
    check_now(&view, cx);
    assert_eq!(cx.opened_url(), None, "a check opens nothing");
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    click(cx, "update-banner-notes");
    assert_eq!(cx.opened_url().as_deref(), Some(page("v99.0.0").as_str()));
    // About's button opens the same page, and only it: nothing is fetched by the click
    let before = checks(&f);
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    assert!(painted(cx).iter().any(|t| t == "Mezzotint 99.0.0 is available"));
    click(cx, "about-release-notes");
    assert_eq!(cx.opened_url().as_deref(), Some(page("v99.0.0").as_str()));
    assert_eq!(checks(&f), before, "Release notes asks nothing itself");
    // a page off Mezzotint's releases saved in prefs is never opened
    view.update(cx, |a, _| {
        a.prefs.updates.latest.as_mut().unwrap().url = "https://example.org/x".into();
    });
    frames(cx);
    assert!(!drawn(cx, "about-release-notes"));
}

#[gpui_kit::test]
fn failure_is_quiet(cx: &mut TestAppContext) {
    let f = fixture(false);
    let _seam = Seam::set(Some(f.site.url(LATEST_RELEASE)));
    f.site.set(|k| {
        k.release = Release {
            raw: Some("not json".into()),
            ..Release::default()
        };
    });
    let (view, cx) = open(cx, &f, false);
    turn_on(&view, cx);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    advance(cx, update::START_DELAY + Duration::from_secs(1));
    settled(&view, cx);
    assert_eq!(checks(&f), 1);
    assert!(!drawn(cx, "update-banner"), "never a banner");
    assert!(view.read_with(cx, |a, _| a.toast.is_none()), "never a toast");
    assert!(
        view.read_with(cx, |a, _| a.prefs.updates.last_checked.is_some()),
        "tried again tomorrow"
    );
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    let shown = painted(cx);
    assert!(
        shown.iter().any(|t| t.starts_with("Couldn't check: ")),
        "About says so: {shown:?}"
    );
    // and not before the day is out
    advance(cx, Duration::from_hours(1));
    assert_eq!(checks(&f), 1);
}

#[test]
fn third_party_text_embedded() {
    assert!(about::THIRD_PARTY.starts_with("Third-party licences"));
    assert!(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/third-party.txt")
            .exists()
    );
}

/// Check now stays inside its row however long the status beside it: the status wraps, the button keeps its width
/// (it used to be pushed past the row's edge in a narrow window, `x-about.png`).
#[gpui_kit::test]
fn check_now_stays_in_its_row(cx: &mut TestAppContext) {
    let f = fixture(false);
    let _seam = Seam::set(Some(f.site.url(LATEST_RELEASE)));
    let (view, cx) = open(cx, &f, false);
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    let (button, row) = cx.update(|window, _| {
        (
            window.try_find("about-check-now").map(|e| e.bounds()),
            window.try_find("check-updates-switch").map(|e| e.bounds()),
        )
    });
    // the switch in the row above is right-aligned in the same box: the button ends no further right
    let (button, switch) = (button.expect("Check now drawn"), row.expect("the switch above drawn"));
    assert!(
        button.right() <= switch.right() + gpui_kit::px(1.),
        "Check now ends at {:?}, past the rows' edge at {:?}",
        button.right(),
        switch.right()
    );
}
