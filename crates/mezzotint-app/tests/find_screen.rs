//! The Find screen against a real engine on a temp library and the local fake site: Find its galleries opening it,
//! a folder read before opened with no request, a Read before row removed with the toast's Undo, every address a row
//! shows opened and copied from its menu, the keyboard's ticks, Download queueing only the ticked galleries,
//! this session's words skipping again and saved to Settings, reads carrying on while another screen shows, the
//! session gone at a lock, the session's cap, a hidden gallery's row and the Downloads screen's line. Then what the
//! panel's tests held, moved over: a check and Carry on, failed photos tried again, Forget and Read again with their
//! Undo, a read unfinished at a restart, a gallery downloaded meanwhile showing as had, a long list built only where
//! it shows, and the window title.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::DownloadsView;
use mezzotint_app::find::{POLL, download_label, stopped_text};
use mezzotint_app::find_many::{MAX_FOLDERS, over_cap};
use mezzotint_app::find_screen::{FindScreen, Undo, compact_line, session_over_cap};
use mezzotint_app::find_session::{Chip, Filter, MAX_SESSION, ReadState, Row, Show};
use mezzotint_core::download::favourites::{FailedPhoto, FavouritesRead, FindHow};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const FOLDER: &str = "/showfavorites.php?userid=5&folderid=1";
/// Folder 5's galleries are 5-8, folder 6's 6-9: three listed by both.
const FOLDER6: &str = "/showfavorites.php?userid=6&folderid=1";
/// A folder whose photo pages each take 300 ms, so a read can be caught part way.
const SLOW: &str = "/showfavorites.php?userid=9&folderid=slow";
const ORGANIZER: &str = "/organizer/5/trip";
/// Photos 1-3 are a captcha until solved; photo 5 is gone (404) the first time.
const CAPTCHA: &str = "/showfavorites.php?userid=7&folderid=captcha";
const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    key: Option<&'static str>,
    _rt: tokio::runtime::Runtime,
}

fn fixture(settings: &Value) -> Fixture {
    fixture_with(settings, None, &[])
}

fn fixture_with(settings: &Value, key: Option<&'static str>, galleries: &[(&str, usize)]) -> Fixture {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    site.set(|k| k.photo_delay = Duration::from_millis(300));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), key, galleries);
    let mut s = json!({ "pageDelayMs": 20, "imageDelayMs": 0, "minFreeMB": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    let k = key.map(|k| Key::parse(k).unwrap());
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), k.as_ref()).unwrap();
    Fixture {
        site,
        data,
        d,
        key,
        _rt: rt,
    }
}

fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut vars = vec![
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    if let Some(k) = f.key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frame(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    (view, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn dl(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<Downloads> {
    view.read_with(cx, |app, _| app.downloads.clone()).unwrap()
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<DownloadsView> {
    view.read_with(cx, |app, _| app.downloads_view.clone()).unwrap()
}

fn fs(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<FindScreen> {
    screen(view, cx).read_with(cx, |v, _| v.find_screen.clone())
}

fn on(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

fn paste(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, text: &str) {
    let input = screen(view, cx).read_with(cx, |v, _| v.input.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.set_value(text.to_string(), window, cx)));
    frame(cx);
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Pastes the addresses of `paths`, presses the button, and hands back the screen once every read has answered.
fn find(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture, paths: &[&str]) -> Entity<FindScreen> {
    let text: Vec<String> = paths.iter().map(|p| f.site.url(p)).collect();
    paste(view, cx, &text.join("\n"));
    click(cx, "download-add");
    frame(cx);
    assert_eq!(on(view, cx), Screen::Find, "the Find screen shows");
    let s = fs(view, cx);
    for p in paths {
        let url = f.site.url(p);
        assert!(s.read_with(cx, |s, _| s.session.read(&url).is_some()), "find answered");
    }
    s
}

fn read_of(s: &Entity<FindScreen>, cx: &mut VisualTestContext, url: &str) -> Arc<FavouritesRead> {
    s.read_with(cx, |s, _| s.session.read(url).cloned().unwrap())
}

/// Waits in real time for the engine's view of `url`'s read to hold `f`, then lets the screen's 500 ms poll take it.
fn wait(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
    s: &Entity<FindScreen>,
    url: &str,
    f: impl Fn(&FavouritesRead) -> bool,
) {
    let (engine, id) = (dl(view, cx), read_of(s, cx, url).id.clone());
    until("the read", || f(&engine.find_view(&id).unwrap()));
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    frame(cx);
}

fn finished(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, s: &Entity<FindScreen>, url: &str) {
    wait(view, cx, s, url, |r| r.finished);
    assert!(read_of(s, cx, url).finished, "the screen took the last view");
}

/// After a button starts a new read of `url`: waits for it (not `old`) to finish.
fn next_finished(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
    s: &Entity<FindScreen>,
    url: &str,
    old: &str,
) {
    frame(cx);
    assert_ne!(read_of(s, cx, url).id, old, "a new read");
    finished(view, cx, s, url);
}

/// Every row with all galleries shown, in folder order.
fn all_rows(s: &Entity<FindScreen>, cx: &mut VisualTestContext) -> Vec<Row> {
    let f = Filter {
        show: Show::All,
        ..Filter::default()
    };
    s.read_with(cx, |s, _| s.session.rows(&f))
}

fn ticked(s: &Entity<FindScreen>, cx: &mut VisualTestContext) -> Vec<String> {
    s.read_with(cx, |s, _| s.session.ticked())
}

fn gal(f: &Fixture, n: u32) -> String {
    f.site.url(&format!("/gallery/{n}"))
}

fn photo_hits(f: &Fixture) -> usize {
    f.site
        .hits()
        .iter()
        .filter(|h| h.path_and_query.starts_with("/photo/"))
        .count()
}

/// Every text the last frame drew, with the identified elements around it.
fn drawn(cx: &mut VisualTestContext) -> Vec<(Vec<gpui_kit::ElementId>, String)> {
    cx.update(|window, cx| {
        gpui_kit::base::test_support::begin_frame(window);
        window.refresh();
        window.render_frame(cx);
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| (t.path().to_vec(), t.text().to_string()))
            .collect()
    })
}

fn drew(cx: &mut VisualTestContext, text: &str) -> bool {
    drawn(cx).iter().any(|(_, t)| t == text)
}

fn set_input(cx: &mut VisualTestContext, input: &Entity<gpui_kit::component::input::InputState>, text: &str) {
    cx.update(|window, cx| input.update(cx, |i, cx| i.set_value(text.to_string(), window, cx)));
    frame(cx);
}

/// Answers the fake site's captcha for folder `n`, as getting past it in a browser would.
fn solve(f: &Fixture, n: u32) {
    use std::io::{Read as _, Write as _};
    let url = f.site.url("/");
    let host = url.trim_start_matches("http://").trim_end_matches('/');
    let mut s = std::net::TcpStream::connect(host).unwrap();
    write!(
        s,
        "GET /solve-captcha?n={n} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    let _ = s.read_to_string(&mut answer);
    assert!(answer.starts_with("HTTP/1.1 204"), "{answer}");
}

#[gpui_kit::test]
fn label_says_find(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let label = |cx: &mut VisualTestContext| screen(&view, cx).read_with(cx, DownloadsView::add_label);
    paste(&view, cx, &f.site.url(FOLDER));
    assert_eq!(label(cx), "Find its galleries");
    paste(&view, cx, &f.site.url("/g/a-2-800-0"));
    assert_eq!(label(cx), "Download");
    paste(&view, cx, &format!("{}\n{}", f.site.url(FOLDER), f.site.url(FOLDER6)));
    assert_eq!(label(cx), "Find galleries in 2 folders");
}

/// Find its galleries: the screen shows, the folder leaves the box (a gallery beside it waits), and its galleries are
/// ticked as they're found, nothing downloading until Download.
#[gpui_kit::test]
fn opens_from_find_its_galleries(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let gallery = f.site.url("/g/a-2-800-0");
    paste(&view, cx, &format!("{}\n{gallery}", f.site.url(FOLDER)));
    click(cx, "download-add");
    frame(cx);
    assert_eq!(on(&view, cx), Screen::Find);
    assert!(cx.debug_bounds("find-screen").is_some(), "drawn");
    let input = screen(&view, cx).read_with(cx, |v, cx| v.input.read(cx).value().to_string());
    assert_eq!(
        input, gallery,
        "the folder left the box, the gallery waits for the next press"
    );
    let s = fs(&view, cx);
    finished(&view, cx, &s, &f.site.url(FOLDER));
    let rows = all_rows(&s, cx);
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|r| r.ticked && r.chip == Chip::New), "{rows:?}");
    let five = rows.iter().find(|r| r.url == gal(&f, 5)).unwrap();
    assert_eq!(five.favourites, 2);
    assert!(s.read_with(cx, |s, _| s.rows_built) >= 4, "the rows were drawn");
    assert!(dl(&view, cx).snapshot().is_empty(), "nothing downloads until Download");
    // Esc on the list: back to Downloads
    let focus = s.read_with(cx, |s, _| s.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert_eq!(on(&view, cx), Screen::Downloads);
}

/// A folder read before, opened from the screen's left column: its saved galleries show, nothing is asked of the
/// site and nothing is ticked.
#[gpui_kit::test]
fn read_before_opens_without_request(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(FOLDER);
    // read once, in an earlier session
    let engine = dl(&view, cx);
    let id = engine.find(&url, FindHow::default()).unwrap().id.clone();
    until("the read", || engine.find_view(&id).unwrap().finished);
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frame(cx);
    view.update_in(cx, MezzotintApp::show_find);
    frame(cx);
    assert_eq!(on(&view, cx), Screen::Find);
    let s = fs(&view, cx);
    assert!(s.read_with(cx, |s, _| s.session.is_empty()), "a new session");
    let saved: Vec<String> = s.read_with(cx, |s, _| s.saved.iter().map(|f| f.url.clone()).collect());
    assert_eq!(saved, std::slice::from_ref(&url));
    let hits = f.site.hits().len();
    click(cx, ("find-saved", 0usize));
    frame(cx);
    let rows = all_rows(&s, cx);
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|r| !r.ticked), "nothing ticked: {rows:?}");
    let state = s.read_with(cx, |s, _| s.session.folders()[0].state.clone());
    assert_eq!(state, ReadState::Saved);
    std::thread::sleep(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(f.site.hits().len(), hits, "no request");
}

/// ↑ ↓ move, Space ticks or unticks, Shift+↓ grows a range and Shift+Space ticks it; Ctrl+A and Ctrl+Shift+A tick and
/// untick what shows.
#[gpui_kit::test]
fn keyboard_ticks(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let s = find(&view, cx, &f, &[FOLDER]);
    finished(&view, cx, &s, &f.site.url(FOLDER));
    let focus = s.read_with(cx, |s, _| s.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.simulate_keystrokes("secondary-shift-a");
    frame(cx);
    assert_eq!(ticked(&s, cx).len(), 0, "unticked all shown");
    cx.simulate_keystrokes("down space");
    frame(cx);
    assert_eq!(ticked(&s, cx), [gal(&f, 5)], "the first row ticked");
    cx.simulate_keystrokes("space");
    frame(cx);
    assert_eq!(ticked(&s, cx).len(), 0, "and unticked");
    cx.simulate_keystrokes("down shift-down shift-down shift-space");
    frame(cx);
    assert_eq!(ticked(&s, cx), [gal(&f, 6), gal(&f, 7), gal(&f, 8)], "the range");
    cx.simulate_keystrokes("up space");
    frame(cx);
    assert_eq!(ticked(&s, cx), [gal(&f, 6), gal(&f, 8)]);
    cx.simulate_keystrokes("secondary-a");
    frame(cx);
    assert_eq!(ticked(&s, cx).len(), 4, "ticked all shown");
    // a click on a row ticks it too
    click(cx, ("find-row", 1usize));
    assert_eq!(ticked(&s, cx).len(), 3);
}

/// Download queues exactly the ticked galleries, shown or not, once each across two folders; the rows read
/// Downloading and New no longer lists them.
#[gpui_kit::test]
fn download_queues_ticked_only(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let s = find(&view, cx, &f, &[FOLDER, FOLDER6]);
    finished(&view, cx, &s, &f.site.url(FOLDER));
    finished(&view, cx, &s, &f.site.url(FOLDER6));
    let rows = all_rows(&s, cx);
    let listed: Vec<String> = rows.iter().map(|r| r.url.clone()).collect();
    assert_eq!(
        listed,
        (5..=9).map(|n| gal(&f, n)).collect::<Vec<_>>(),
        "each once, in order"
    );
    s.update(cx, |s, cx| {
        s.tick_shown(false, cx);
        s.session.tick(&gal(&f, 6), true);
        s.session.tick(&gal(&f, 9), true);
        // only folder 5 shown: 9 is ticked but not shown
        s.show_folder(Some(f.site.url(FOLDER)), false, cx);
    });
    frame(cx);
    let lines: Vec<String> = drawn(cx)
        .into_iter()
        .map(|(_, t)| t)
        .filter(|t| t.contains("ticked"))
        .collect();
    assert!(drew(cx, "2 galleries ticked across 2 folders · 4 shown"), "{lines:?}");
    // the button says how many it queues (its name is the registry's, "Download ticked")
    let ticks = s.read_with(cx, |s, _| s.session.counts(&s.filter).ticked);
    assert_eq!(download_label(ticks, false), "Download 2 galleries");
    click(cx, "find-download");
    frame(cx);
    let engine = dl(&view, cx);
    until("queued", || engine.snapshot().len() == 2);
    let mut queued: Vec<String> = engine.snapshot().into_iter().map(|j| j.url).collect();
    queued.sort();
    assert_eq!(queued, [gal(&f, 6), gal(&f, 9)]);
    frame(cx);
    assert_eq!(ticked(&s, cx).len(), 0, "the queued ones unticked");
    let notice = s.read_with(cx, |s, _| s.notice.clone());
    assert_eq!(notice.as_deref(), Some("Queued 2 galleries"));
    assert!(engine.wait_idle(Duration::from_secs(20)));
}

/// Download as found queues the new galleries while their folder is still being read, never a skipped one; changing
/// the words turns it off.
#[gpui_kit::test]
fn as_found_queues_while_reading(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(SLOW);
    let s = find(&view, cx, &f, &[SLOW]);
    assert!(!s.read_with(cx, |s, _| s.as_found), "off until asked for");
    click(cx, "find-as-found");
    assert!(s.read_with(cx, |s, _| s.as_found));
    let engine = dl(&view, cx);
    wait(&view, cx, &s, &url, |r| !r.galleries.is_empty());
    until("queued", || !engine.snapshot().is_empty());
    assert!(!read_of(&s, cx, &url).finished, "before the folder is read");
    cx.run_until_parked();
    finished(&view, cx, &s, &url);
    frame(cx);
    let found = all_rows(&s, cx);
    until("all queued", || engine.snapshot().len() == found.len());
    assert_eq!(ticked(&s, cx).len(), 0);
    let skip = s.read_with(cx, |s, _| s.skip.clone());
    set_input(cx, &skip, "x");
    s.update(cx, FindScreen::words_changed);
    assert!(!s.read_with(cx, |s, _| s.as_found), "off when the words change");
    assert!(engine.wait_idle(Duration::from_secs(20)));
}

/// This session's skip words skip again every gallery not ticked by hand; one ticked by hand keeps its tick.
#[gpui_kit::test]
fn words_field_reskips(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let s = find(&view, cx, &f, &[ORGANIZER]);
    finished(&view, cx, &s, &f.site.url(ORGANIZER));
    assert_eq!(ticked(&s, cx), [gal(&f, 5), gal(&f, 6), gal(&f, 7)]);
    // 7 unticked by hand, then ticked again by hand: a word won't change it
    s.update(cx, |s, _| s.session.tick(&gal(&f, 7), true));
    let skip = s.read_with(cx, |s, _| s.skip.clone());
    set_input(cx, &skip, "Second, Third");
    s.update(cx, FindScreen::words_changed);
    let rows = all_rows(&s, cx);
    let chip = |n: u32| rows.iter().find(|r| r.url == gal(&f, n)).unwrap().chip.clone();
    assert_eq!(chip(6), Chip::Skipped("Has “Second”".into()));
    assert_eq!(
        ticked(&s, cx),
        [gal(&f, 5), gal(&f, 7)],
        "6 skipped and unticked; 7 kept by hand"
    );
    set_input(cx, &skip, "");
    s.update(cx, FindScreen::words_changed);
    assert_eq!(ticked(&s, cx), [gal(&f, 5), gal(&f, 6), gal(&f, 7)], "6 ticked again");
    assert!(
        cx.update(|window, _| window.try_find("find-save-words").is_none()),
        "no Save while the words are Settings'"
    );
}

/// Save to Settings writes the two lists to Settings' prefs, and the button goes.
#[gpui_kit::test]
fn save_words_to_settings(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    view.update_in(cx, MezzotintApp::show_find);
    frame(cx);
    let s = fs(&view, cx);
    let (skip, only) = s.read_with(cx, |s, _| (s.skip.clone(), s.only.clone()));
    set_input(cx, &skip, "party, draft");
    set_input(cx, &only, "trip");
    s.update(cx, FindScreen::words_changed);
    frame(cx);
    click(cx, "find-save-words");
    frame(cx);
    let d = view.read_with(cx, |app, _| app.prefs.downloads.clone());
    assert_eq!(d.skip_words, ["party", "draft"]);
    assert_eq!(d.only_words, ["trip"]);
    assert!(cx.update(|window, _| window.try_find("find-save-words").is_none()));
    let s = dl(&view, cx).settings();
    assert_eq!(s.skip_words, ["party", "draft"], "the engine's too");
}

/// A read started on the Find screen carries on while Downloads (or any screen) shows, and the screen has it all
/// when it comes back; the Downloads line counts it meanwhile.
#[gpui_kit::test]
fn reads_continue_off_screen(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(SLOW);
    let s = find(&view, cx, &f, &[SLOW]);
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    let id = read_of(&s, cx, &url).id.clone();
    let engine = dl(&view, cx);
    until("read on", || engine.find_view(&id).unwrap().finished);
    assert!(!engine.find_view(&id).unwrap().cancelled, "not stopped by leaving");
    cx.executor().advance_clock(POLL);
    frame(cx);
    assert!(read_of(&s, cx, &url).finished, "the poll ran off screen");
    assert_eq!(all_rows(&s, cx).len(), 4);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    let lines: Vec<String> = drawn(cx)
        .into_iter()
        .map(|(_, t)| t)
        .filter(|t| t.contains("Found") || t.contains("Finding"))
        .collect();
    assert!(drew(cx, "Found in 1 folder: 4 galleries, 4 ticked"), "{lines:?}");
    click(cx, "find-open");
    frame(cx);
    assert_eq!(on(&view, cx), Screen::Find);
}

/// A lock while reads run: the session goes with the engine, and after the unlock the screen starts empty.
#[gpui_kit::test]
fn find_screen_gone_after_lock(cx: &mut TestAppContext) {
    let f = fixture_with(&json!({}), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, &f);
    let s = find(&view, cx, &f, &[SLOW, FOLDER]);
    let weak = s.downgrade();
    drop(s);
    view.update(cx, MezzotintApp::lock);
    let retiring = view.read_with(cx, |app, _| app.retiring());
    drop(retiring.settle());
    frame(cx);
    assert!(view.read_with(cx, |app, _| app.downloads_view.is_none()), "let go");
    assert!(weak.upgrade().is_none(), "the session went with it");
    assert_ne!(on(&view, cx), Screen::Find);
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.unlock(window, cx);
    });
    let retiring = view.read_with(cx, |app, _| app.retiring());
    drop(retiring.settle());
    frame(cx);
    view.update_in(cx, MezzotintApp::show_find);
    frame(cx);
    let s = fs(&view, cx);
    assert!(s.read_with(cx, |s, _| s.session.is_empty()), "nothing half-shown");
    assert_eq!(on(&view, cx), Screen::Find);
    assert!(
        cx.update(|window, _| window.try_find("find-empty").is_some()),
        "the empty screen"
    );
}

/// Past the session's 60 folders, Find its galleries reads only what fits: the rest wait in the box, counted.
#[gpui_kit::test]
fn session_cap_refuses(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let s = fs(&view, cx);
    // the session full but for one, without asking the site
    s.update(cx, |s, _| {
        for n in 0..MAX_SESSION - 1 {
            s.session.asked(&format!("https://example.org/organizer/{n}/full"));
        }
    });
    let two = [f.site.url(FOLDER), f.site.url(FOLDER6)];
    paste(&view, cx, &two.join("\n"));
    click(cx, "download-add");
    frame(cx);
    assert!(s.read_with(cx, |s, _| s.session.has(&two[0])), "the first fits");
    assert!(!s.read_with(cx, |s, _| s.session.has(&two[1])), "the 61st doesn't");
    let input = screen(&view, cx).read_with(cx, |v, cx| v.input.read(cx).value().to_string());
    assert_eq!(input, two[1], "it waits in the box");
    let problem = screen(&view, cx).read_with(cx, |v, _| v.problem.clone());
    assert_eq!(problem, Some(session_over_cap(1)));
    finished(&view, cx, &s, &two[0]);
}

/// More list addresses than one press reads: the first `MAX_FOLDERS` are read, the rest stay in the box, counted.
#[gpui_kit::test]
fn find_reads_at_most_twenty_folders(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let all: Vec<String> = (1..=MAX_FOLDERS + 2)
        .map(|n| f.site.url(&format!("/showfavorites.php?userid={n}&folderid=slow")))
        .collect();
    paste(&view, cx, &all.join("\n"));
    click(cx, "download-add");
    frame(cx);
    let s = fs(&view, cx);
    let read: Vec<String> = s.read_with(cx, |s, _| s.session.folders().into_iter().map(|f| f.url).collect());
    assert_eq!(read, all[..MAX_FOLDERS]);
    let input = screen(&view, cx).read_with(cx, |v, cx| v.input.read(cx).value().to_string());
    assert_eq!(input, all[MAX_FOLDERS..].join("\n"), "the rest wait in the box");
    let problem = screen(&view, cx).read_with(cx, |v, _| v.problem.clone());
    assert_eq!(problem, Some(over_cap(2)));
    click(cx, "find-stop-all");
    let engine = dl(&view, cx);
    let ids: Vec<String> = s.read_with(cx, |s, _| s.session.running().into_iter().map(|(_, id)| id).collect());
    until("every read stopped", || {
        ids.iter().all(|id| engine.find_view(id).unwrap().finished)
    });
}

/// A found gallery the library has in a hidden gallery: "Hidden gallery", no title, no address; counted as had.
#[gpui_kit::test]
fn hidden_gallery_row_reads_hidden(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let engine = dl(&view, cx);
    assert!(engine.add(&[gal(&f, 5)])[0].is_ok());
    assert!(engine.wait_idle(Duration::from_secs(20)));
    frame(cx);
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    let name = lib.gallery_with_source(&gal(&f, 5)).unwrap().unwrap();
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![(name, true)]), cx));
    frame(cx);
    let s = find(&view, cx, &f, &[ORGANIZER]);
    finished(&view, cx, &s, &f.site.url(ORGANIZER));
    // the look the Downloads screen keeps comes after its next poll
    cx.executor().advance_clock(mezzotint_app::downloads::POLL);
    frame(cx);
    let rows = all_rows(&s, cx);
    let five = rows.iter().find(|r| r.url == gal(&f, 5)).unwrap();
    assert_eq!(
        (five.chip.clone(), five.title.clone(), five.ticked),
        (Chip::Hidden, None, false)
    );
    let have = s.read_with(cx, |s, _| s.session.folders()[0].have);
    assert_eq!(have, 1, "counted as had");
    s.update(cx, |s, cx| s.set_show(Show::Have, cx));
    frame(cx);
    let name = cx.update(|window, _| window.find(("find-row", 0usize)).label().map(String::from));
    assert_eq!(name.as_deref(), Some("Hidden gallery"));
    let row = gpui_kit::ElementId::from(("find-row", 0usize));
    let texts: Vec<String> = drawn(cx)
        .into_iter()
        .filter(|(p, _)| p.contains(&row))
        .map(|(_, t)| t)
        .collect();
    assert!(texts.contains(&"Hidden gallery".to_string()), "{texts:?}");
    assert!(common::menu_rows(cx, row.clone()).is_empty(), "no address menu");
    assert!(
        texts.iter().all(|t| !t.contains("/gallery/") && !t.contains("First")),
        "no address, no title: {texts:?}"
    );
}

/// The Downloads screen's line: how many folders read, galleries found and ticked, with Open; nothing while Find
/// holds nothing.
#[gpui_kit::test]
fn compact_line_counts(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    assert!(cx.debug_bounds("find-line").is_none(), "no line before a read");
    let s = find(&view, cx, &f, &[FOLDER, SLOW]);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    assert!(
        drawn(cx).iter().any(|(_, t)| t.starts_with("Finding: ")),
        "the line while reading"
    );
    finished(&view, cx, &s, &f.site.url(FOLDER));
    finished(&view, cx, &s, &f.site.url(SLOW));
    // folders 5 and 9 share no gallery: 4 + 4
    assert!(drew(cx, &compact_line(0, 2, 8, 8)));
    s.update(cx, |s, cx| s.tick_shown(false, cx));
    frame(cx);
    assert!(cx.debug_bounds("find-line").is_none(), "nothing reads, nothing ticked");
}

#[gpui_kit::test]
fn check_then_carry_on(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(CAPTCHA);
    let s = find(&view, cx, &f, &[CAPTCHA]);
    finished(&view, cx, &s, &url);
    let r = read_of(&s, cx, &url);
    assert!(r.check.is_some(), "{r:?}");
    assert_eq!(stopped_text(&r).unwrap().0, "The site showed a check");
    let state = s.read_with(cx, |s, _| s.session.folders()[0].state.clone());
    assert_eq!(state, ReadState::Checked);
    solve(&f, 7);
    click(cx, ("find-carry-on", 0usize));
    next_finished(&view, cx, &s, &url, &r.id);
    let r = read_of(&s, cx, &url);
    assert_eq!((r.check.as_ref(), r.galleries.len()), (None, 3), "{r:?}");
    assert_eq!(
        r.failed,
        [FailedPhoto {
            url: f.site.url("/photo/705?captcha=1"),
            reason: "gone (HTTP 404)".into()
        }]
    );
    assert!(cx.update(|window, _| window.try_find(("find-carry-on", 0usize)).is_none()));
    // Try failed again (the folder's menu) asks for the failed photo once more
    s.update(cx, |s, cx| s.retry(url.clone(), cx));
    next_finished(&view, cx, &s, &url, &r.id);
    let r = read_of(&s, cx, &url);
    assert!(r.failed.is_empty(), "{r:?}");
    assert!(r.galleries.iter().any(|g| g.url == gal(&f, 10)), "photo 5's gallery");
}

#[gpui_kit::test]
fn forget_with_undo(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(FOLDER);
    let s = find(&view, cx, &f, &[FOLDER]);
    finished(&view, cx, &s, &url);
    s.update(cx, |s, cx| s.forget(url.clone(), false, cx));
    frame(cx);
    assert!(
        !s.read_with(cx, |s, _| s.session.has(&url)),
        "the folder left the screen"
    );
    let line = s.read_with(cx, |s, _| s.undo.as_ref().map(Undo::line));
    assert_eq!(line.as_deref(), Some("Forgot what was read of this folder"));
    let photos = photo_hits(&f);
    click(cx, "find-undo");
    frame(cx);
    finished(&view, cx, &s, &url);
    assert_eq!(read_of(&s, cx, &url).galleries.len(), 4);
    assert_eq!(photo_hits(&f), photos, "what was read came back");
    assert!(s.read_with(cx, |s, _| s.undo.is_none()), "Undo is spent");
}

#[gpui_kit::test]
fn read_again_reads_everything(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(FOLDER);
    let s = find(&view, cx, &f, &[FOLDER]);
    finished(&view, cx, &s, &url);
    let r = read_of(&s, cx, &url);
    let photos = photo_hits(&f);
    assert_eq!(photos, r.photos);
    s.update(cx, |s, cx| s.forget(url.clone(), true, cx));
    next_finished(&view, cx, &s, &url, &r.id);
    assert_eq!(photo_hits(&f), 2 * photos, "every photo asked for again");
    let line = s.read_with(cx, |s, _| s.undo.as_ref().map(Undo::line));
    assert_eq!(line.as_deref(), Some("Reading the folder afresh"));
    click(cx, "find-undo");
    frame(cx);
    finished(&view, cx, &s, &url);
    assert_eq!(read_of(&s, cx, &url).galleries.len(), 4);
    assert_eq!(photo_hits(&f), 2 * photos, "the old read came back: nothing asked");
}

#[gpui_kit::test]
fn undo_that_brings_nothing_back_stays(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    view.update_in(cx, MezzotintApp::show_find);
    frame(cx);
    let s = fs(&view, cx);
    let url = f.site.url(ORGANIZER);
    s.update(cx, |s, cx| {
        s.undo = Some(Undo {
            url,
            again: false,
            from_row: false,
        });
        cx.notify();
    });
    frame(cx);
    click(cx, "find-undo");
    frame(cx);
    let (undo, notice) = s.read_with(cx, |s, _| (s.undo.is_some(), s.notice.clone()));
    assert!(undo, "Undo is put back to try again");
    assert_eq!(
        notice.as_deref(),
        Some("Nothing came back this time. Try Undo again in a moment.")
    );
}

/// A read left part way at a restart: Read before's Check for new carries on from where it stopped.
#[gpui_kit::test]
fn unfinished_after_restart(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(SLOW);
    let s = find(&view, cx, &f, &[SLOW]);
    wait(&view, cx, &s, &url, |r| r.done >= 1 && !r.finished);
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frame(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    let first = f.site.hits_to("/photo/901?slow=1").len();
    click(cx, ("folder-open", 0usize));
    frame(cx);
    assert_eq!(on(&view, cx), Screen::Find, "Check for new shows the screen");
    let s = fs(&view, cx);
    finished(&view, cx, &s, &url);
    let r = read_of(&s, cx, &url);
    assert!(!r.cancelled && r.error.is_none(), "{r:?}");
    assert_eq!(r.galleries.len(), 4);
    assert_eq!(
        f.site.hits_to("/photo/901?slow=1").len(),
        first,
        "carried on: photo 1 not asked again"
    );
}

#[gpui_kit::test]
fn known_after_download_ends(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(ORGANIZER);
    let s = find(&view, cx, &f, &[ORGANIZER]);
    finished(&view, cx, &s, &url);
    assert_eq!(all_rows(&s, cx)[0].chip, Chip::New);
    // downloaded meanwhile, watched from Downloads (off screen its look waits for a job it saw start)
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    let engine = dl(&view, cx);
    assert!(engine.add(&[gal(&f, 5)])[0].is_ok());
    assert!(engine.wait_idle(Duration::from_secs(20)));
    // the Downloads screen's next look sees the job ended
    cx.executor().advance_clock(mezzotint_app::downloads::POLL);
    cx.run_until_parked();
    frame(cx);
    assert_eq!(all_rows(&s, cx)[0].chip, Chip::Have);
}

#[gpui_kit::test]
fn failed_start_says_why(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = "https://example.com/not-a-folder".to_string();
    screen(&view, cx).update(cx, |v, cx| v.open_find(url.clone(), FindHow::default(), cx));
    frame(cx);
    let s = fs(&view, cx);
    let state = s.read_with(cx, |s, _| s.session.folders()[0].state.clone());
    assert!(matches!(state, ReadState::Failed(_)), "{state:?}");
}

#[gpui_kit::test]
fn find_screen_uniform_list(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    f.site.set(|k| k.organizer_galleries = 300);
    let (view, cx) = open(cx, &f);
    let url = f.site.url(ORGANIZER);
    let s = find(&view, cx, &f, &[ORGANIZER]);
    finished(&view, cx, &s, &url);
    assert_eq!(all_rows(&s, cx).len(), 300);
    s.update(cx, |s, _| s.rows_built = 0);
    let t = Instant::now();
    cx.update(|window, cx| {
        window.refresh();
        window.render_frame(cx);
    });
    let took = t.elapsed();
    let built = s.read_with(cx, |s, _| s.rows_built);
    assert!(built > 0 && built < 60, "only the visible rows are built: {built}");
    assert!(took < Duration::from_millis(250), "a frame took {took:?}");
}

#[gpui_kit::test]
fn window_title_stays(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(SLOW);
    let s = find(&view, cx, &f, &[SLOW]);
    wait(&view, cx, &s, &url, |r| !r.galleries.is_empty() && !r.finished);
    cx.update(|window, _| {
        let title = window.window_title();
        for leak in ["127.0.0.1", "showfavorites", "gallery", "First"] {
            assert!(!title.contains(leak), "{title}");
        }
    });
    assert_eq!(mezzotint_app::privacy::TITLE, "Mezzotint");
    finished(&view, cx, &s, &url);
}

/// A read that ends with nothing found says so instead of an empty list.
#[gpui_kit::test]
fn find_empty_says_so(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    f.site.set(|k| k.folder_empty = true);
    let (view, cx) = open(cx, &f);
    let url = f.site.url(FOLDER);
    let s = find(&view, cx, &f, &[FOLDER]);
    finished(&view, cx, &s, &url);
    assert_eq!(all_rows(&s, cx).len(), 0);
    assert!(cx.update(|window, _| window.try_find("find-empty").is_some()));
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

fn folders(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    screen(view, cx).read_with(cx, |v, _| v.folders.iter().map(|f| f.url.clone()).collect())
}

fn saved(s: &Entity<FindScreen>, cx: &mut VisualTestContext) -> Vec<String> {
    s.read_with(cx, |s, _| s.saved.iter().map(|f| f.url.clone()).collect())
}

/// `url` read to its end by the engine, then the library opened again: a new session with `url` under Read before.
fn read_earlier(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture, url: &str) {
    let engine = dl(view, cx);
    let id = engine.find(url, FindHow::default()).unwrap().id.clone();
    until("the read", || engine.find_view(&id).unwrap().finished);
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frame(cx);
}

/// A Read before row's remove button on the Find screen forgets the folder as Forget does, with a toast whose Undo
/// brings the row back and reads nothing.
#[gpui_kit::test]
fn read_before_row_removed_with_undo(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(FOLDER);
    read_earlier(&view, cx, &f, &url);
    view.update_in(cx, MezzotintApp::show_find);
    frame(cx);
    let s = fs(&view, cx);
    assert_eq!(saved(&s, cx), std::slice::from_ref(&url));
    assert_eq!(
        cx.update(|window, _| window.find(("find-saved-remove", 0usize)).label().map(String::from)),
        Some("Remove from Read before".into()),
        "named by its registry row"
    );
    let hits = f.site.hits().len();
    click(cx, ("find-saved-remove", 0usize));
    frame(cx);
    assert_eq!(saved(&s, cx), Vec::<String>::new(), "forgotten");
    assert_eq!(toast(&view, cx).as_deref(), Some("Removed the folder from Read before"));
    assert!(
        cx.update(|window, _| window.try_find("find-undo-line").is_none()),
        "the toast holds the Undo, not the foot"
    );
    click(cx, "toast-undo");
    frame(cx);
    assert_eq!(saved(&s, cx), std::slice::from_ref(&url), "the row came back");
    assert!(s.read_with(cx, |s, _| s.session.is_empty()), "nothing opened");
    assert_eq!(f.site.hits().len(), hits, "nothing read again");
    assert_eq!(toast(&view, cx), None);
}

/// Removing the Downloads screen's Read before row of a folder being read stops the read first, as Forget does, and
/// the folder leaves the Find screen.
#[gpui_kit::test]
fn read_before_row_stops_its_read(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(SLOW);
    let s = find(&view, cx, &f, &[SLOW]);
    wait(&view, cx, &s, &url, |r| r.done >= 1 && !r.finished);
    let (engine, id) = (dl(&view, cx), read_of(&s, cx, &url).id.clone());
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    screen(&view, cx).update(cx, DownloadsView::refresh_folders);
    frame(cx);
    assert_eq!(folders(&view, cx), std::slice::from_ref(&url));
    click(cx, ("folder-remove", 0usize));
    until("the forget", || {
        engine.find_view(&id).is_none_or(|r| r.cancelled || r.finished)
    });
    frame(cx);
    frame(cx);
    assert!(!s.read_with(cx, |s, _| s.session.has(&url)), "it left the Find screen");
    assert_eq!(folders(&view, cx), Vec::<String>::new());
    assert_eq!(toast(&view, cx).as_deref(), Some("Removed the folder from Read before"));
}

/// A folder's row, a gallery's row and a Read before row: each right-click menu opens and copies its own address, and
/// the folder's … menu offers Open in browser too; a left click on a folder opens nothing.
#[gpui_kit::test]
fn find_addresses_open_and_copy(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let folder = f.site.url(FOLDER);
    let s = find(&view, cx, &f, &[FOLDER]);
    finished(&view, cx, &s, &folder);
    assert_eq!(
        common::menu_rows(cx, ("find-folder", 0usize)),
        ["Open in browser", "Copy address"]
    );
    assert_eq!(
        common::open_and_copy(cx, ("find-folder", 0usize)),
        (Some(folder.clone()), Some(folder.clone()))
    );
    let gallery = s.read_with(cx, |s, _| s.rows[0].url.clone());
    assert_eq!(
        common::open_and_copy(cx, ("find-row", 0usize)),
        (Some(gallery.clone()), Some(gallery))
    );
    view.update(cx, |a, cx| {
        a.toast = None;
        cx.notify();
    });
    let before = cx.opened_url();
    click(cx, ("find-folder", 0usize));
    assert_eq!(cx.opened_url(), before, "a left click opens nothing");
    // the … menu: its rows, Open in browser among them
    click(cx, ("find-folder-more", 0usize));
    let rows: Vec<String> = cx.update(|window, cx| {
        use gpui_kit::test::TestQueryExt as _;
        window.render_frame(cx);
        window
            .find_all_by_role(gpui_kit::Role::MenuItem)
            .into_iter()
            .filter_map(|e| e.label().map(String::from))
            .collect()
    });
    assert!(rows.iter().any(|r| r == "Open in browser"), "{rows:?}");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    // a Read before row, in the next session
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frame(cx);
    view.update_in(cx, MezzotintApp::show_find);
    frame(cx);
    assert_eq!(
        common::open_and_copy(cx, ("find-saved", 0usize)),
        (Some(folder.clone()), Some(folder))
    );
}
