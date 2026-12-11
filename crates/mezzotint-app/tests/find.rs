//! The Find panel against a real engine on a temp library and the local fake site: the button's label, a list page
//! opening the panel, galleries ticked as they're found (unless had or skipped), the owner's ticks standing, Select
//! all / none, Download queueing only the ticked ones (stopping a running read first), Close leaving the read going,
//! a long list built only where it shows, and the window title. Then a check and Carry on, failed photos tried again,
//! the folders read before (also after a restart), Forget and Read again with their Undo, and a gallery downloaded
//! meanwhile showing as had.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::DownloadsView;
use mezzotint_app::find::{FindView, POLL, badge, download_label, forget_tip, read_again_tip, stopped_text};
use mezzotint_core::download::favourites::{FailedPhoto, FavouritesRead, FindHow};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const FOLDER: &str = "/showfavorites.php?userid=5&folderid=1";
/// A folder whose photo pages each take 300 ms, so a read can be caught part way.
const SLOW: &str = "/showfavorites.php?userid=9&folderid=slow";
const ORGANIZER: &str = "/organizer/5/trip";
const PAGE2: &str = "/showfavorites.php?userid=5&folderid=1&page=2";
/// Photos 1-3 are a captcha until solved; photo 5 is gone (404) the first time.
const CAPTCHA: &str = "/showfavorites.php?userid=7&folderid=captcha";

struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn fixture(settings: &Value) -> Fixture {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    site.set(|k| k.photo_delay = Duration::from_millis(300));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let mut s = json!({ "pageDelayMs": 20, "imageDelayMs": 0, "minFreeMB": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    Fixture { site, data, d, _rt: rt }
}

fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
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

fn panel(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Entity<FindView>> {
    screen(view, cx).read_with(cx, |v, _| v.find.clone())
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

/// Pastes `path`'s address, presses the button, and hands back the panel once `find` has answered.
fn find(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture, path: &str) -> Entity<FindView> {
    paste(view, cx, &f.site.url(path));
    click(cx, "download-add");
    frame(cx);
    let p = panel(view, cx).expect("the panel opened");
    assert!(p.read_with(cx, |p, _| p.read.is_some()), "find answered");
    p
}

fn read_id(p: &Entity<FindView>, cx: &mut VisualTestContext) -> String {
    p.read_with(cx, |p, _| p.read.as_ref().unwrap().id.clone())
}

/// Waits in real time for the engine's view to hold `f`, then lets the panel's own 500 ms timer take it.
fn wait(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
    p: &Entity<FindView>,
    f: impl Fn(&FavouritesRead) -> bool,
) {
    let (engine, id) = (dl(view, cx), read_id(p, cx));
    until("the read", || f(&engine.find_view(&id).unwrap()));
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    frame(cx);
}

fn finished(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, p: &Entity<FindView>) {
    wait(view, cx, p, |r| r.finished);
    assert!(
        p.read_with(cx, |p, _| p.read.as_ref().unwrap().finished),
        "the panel took the last view"
    );
}

fn urls(p: &Entity<FindView>, cx: &mut VisualTestContext) -> Vec<String> {
    p.read_with(cx, |p, _| {
        p.read
            .as_ref()
            .unwrap()
            .galleries
            .iter()
            .map(|g| g.url.clone())
            .collect()
    })
}

fn ticks(p: &Entity<FindView>, cx: &mut VisualTestContext) -> Vec<bool> {
    p.read_with(cx, |p, _| {
        p.read
            .as_ref()
            .unwrap()
            .galleries
            .iter()
            .map(|g| p.ticked.contains(&g.url))
            .collect()
    })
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
}

#[gpui_kit::test]
fn folder_opens_panel(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let gallery = f.site.url("/g/a-2-800-0");
    paste(&view, cx, &format!("{}\n{gallery}", f.site.url(FOLDER)));
    click(cx, "download-add");
    frame(cx);
    let p = panel(&view, cx).expect("the panel opened");
    assert_eq!(p.read_with(cx, |p, _| p.url.clone()), f.site.url(FOLDER));
    let input = screen(&view, cx).read_with(cx, |v, cx| v.input.read(cx).value().to_string());
    assert_eq!(
        input, gallery,
        "the folder left the box, the gallery waits for the next press"
    );
    assert!(dl(&view, cx).snapshot().is_empty(), "nothing downloads");
    finished(&view, cx, &p);
}

#[gpui_kit::test]
fn galleries_appear_ticked(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    assert_eq!(ticks(&p, cx), [true; 4]);
    let five = f.site.url("/gallery/5");
    let favourites = p.read_with(cx, |p, _| {
        p.read
            .as_ref()
            .unwrap()
            .galleries
            .iter()
            .find(|g| g.url == five)
            .unwrap()
            .favourites
    });
    assert_eq!(favourites, 2);
    assert!(p.read_with(cx, |p, _| p.rows_built) >= 4, "the rows were drawn");
    assert!(dl(&view, cx).snapshot().is_empty(), "nothing downloads until Download");
}

/// A new link shows its own galleries: folder B (the same kind and numbers as A, another list by a parameter) opens
/// a panel of its own read, never drawing A's galleries before or while B reads.
#[gpui_kit::test]
fn new_link_shows_its_own_galleries(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let a = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &a);
    let five = f.site.url("/gallery/5");
    assert!(urls(&a, cx).contains(&five));
    let other = "/showfavorites.php?userid=5&folderid=1&list=9";
    paste(&view, cx, &f.site.url(other));
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("download-add", cx);
        window.render_frame(cx);
    });
    let b = panel(&view, cx).expect("the panel opened");
    assert_ne!(a.entity_id(), b.entity_id(), "a panel of its own");
    assert!(b.read_with(cx, |p, _| p.read.is_none()), "nothing of A's read is shown");
    frame(cx);
    assert_eq!(b.read_with(cx, |p, _| p.url.clone()), f.site.url(other));
    let shown = urls(&b, cx);
    assert!(!shown.contains(&five), "A's galleries under B's address: {shown:?}");
    finished(&view, cx, &b);
    let shown = urls(&b, cx);
    assert_eq!(shown.len(), 4, "{shown:?}");
    assert!(!shown.contains(&five), "{shown:?}");
}

#[gpui_kit::test]
fn known_and_skipped_start_unticked(cx: &mut TestAppContext) {
    let f = fixture(&json!({ "skipWords": ["Second"] }));
    let (view, cx) = open(cx, &f);
    let engine = dl(&view, cx);
    assert!(engine.add(&[f.site.url("/gallery/5")])[0].is_ok());
    assert!(engine.wait_idle(Duration::from_secs(20)));
    let p = find(&view, cx, &f, ORGANIZER);
    finished(&view, cx, &p);
    let base = |n: u32| f.site.url(&format!("/gallery/{n}"));
    assert_eq!(urls(&p, cx), [base(5), base(6), base(7)]);
    assert_eq!(ticks(&p, cx), [false, false, true]);
    let badges: Vec<Option<String>> = p.read_with(cx, |p, _| {
        p.read
            .as_ref()
            .unwrap()
            .galleries
            .iter()
            .map(|g| badge(g).map(String::from))
            .collect()
    });
    assert_eq!(
        badges,
        [
            Some("In your library".into()),
            Some("Title has your skip word “Second”".into()),
            None
        ]
    );
}

#[gpui_kit::test]
fn tick_stands_across_views(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, SLOW);
    wait(&view, cx, &p, |r| !r.galleries.is_empty() && !r.finished);
    assert!(ticks(&p, cx)[0]);
    click(cx, ("find-tick", 0usize));
    assert!(!ticks(&p, cx)[0], "unticked");
    let seq = p.read_with(cx, |p, _| p.read.as_ref().unwrap().seq);
    finished(&view, cx, &p);
    assert!(
        p.read_with(cx, |p, _| p.read.as_ref().unwrap().seq) > seq,
        "more views came"
    );
    let t = ticks(&p, cx);
    assert_eq!(t.len(), 4);
    assert_eq!(t, [false, true, true, true], "the owner's untick stands");
}

#[gpui_kit::test]
fn select_all_none(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    click(cx, "find-none");
    assert_eq!(ticks(&p, cx), [false; 4]);
    click(cx, "find-all");
    assert_eq!(ticks(&p, cx), [true; 4]);
}

#[gpui_kit::test]
fn download_queues_only_ticked(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    let all = urls(&p, cx);
    click(cx, "find-none");
    click(cx, ("find-tick", 0usize));
    click(cx, ("find-tick", 2usize));
    click(cx, "find-download");
    frame(cx);
    let engine = dl(&view, cx);
    let mut queued: Vec<String> = engine.snapshot().into_iter().map(|j| j.url).collect();
    queued.sort();
    let mut want = vec![all[0].clone(), all[2].clone()];
    want.sort();
    assert_eq!(queued, want);
    assert!(panel(&view, cx).is_none(), "the panel closed");
    let (notice, problem) = screen(&view, cx).read_with(cx, |v, _| (v.notice.clone(), v.problem.clone()));
    assert_eq!(notice.as_deref(), Some("Queued 2 galleries"), "a neutral line");
    assert_eq!(problem, None, "not the problem line");
    assert!(cx.debug_bounds("download-notice").is_some());
    assert!(cx.debug_bounds("download-problem").is_none());
    assert!(engine.wait_idle(Duration::from_secs(20)));
}

#[gpui_kit::test]
fn whole_row_ticks(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    click(cx, "find-none");
    // the row's middle is its title, not the box: it ticks, and again unticks
    click(cx, ("find-row", 1usize));
    assert_eq!(ticks(&p, cx), [false, true, false, false]);
    click(cx, ("find-row", 1usize));
    assert_eq!(ticks(&p, cx), [false; 4]);
    // the box itself is still one toggle, not two
    click(cx, ("find-tick", 1usize));
    assert_eq!(ticks(&p, cx), [false, true, false, false]);
}

#[gpui_kit::test]
fn stop_reading_and_download(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, SLOW);
    wait(&view, cx, &p, |r| !r.galleries.is_empty() && !r.finished);
    let (ticked, running) = p.read_with(cx, |p, _| (p.ticked.len(), p.running()));
    assert!(running);
    assert!(download_label(ticked, running).starts_with("Stop reading and download "));
    let (engine, id) = (dl(&view, cx), read_id(&p, cx));
    click(cx, "find-download");
    frame(cx);
    until("stopped", || engine.find_view(&id).unwrap().finished);
    let r = engine.find_view(&id).unwrap();
    assert!(r.cancelled, "the read was stopped");
    assert_eq!(engine.snapshot().len(), ticked, "the ticked ones were queued");
    assert!(engine.wait_idle(Duration::from_secs(20)));
}

#[gpui_kit::test]
fn close_leaves_read_going(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, SLOW);
    let id = read_id(&p, cx);
    click(cx, "find-close");
    assert!(panel(&view, cx).is_none(), "closed");
    let engine = dl(&view, cx);
    until("more read", || engine.find_view(&id).unwrap().done >= 2);
    assert!(!engine.find_view(&id).unwrap().cancelled, "still reading");
    let p = find(&view, cx, &f, SLOW);
    assert_eq!(read_id(&p, cx), id, "the same read, joined");
    assert!(
        p.read_with(cx, |p, _| p.read.as_ref().unwrap().done) >= 2,
        "further along"
    );
    finished(&view, cx, &p);
}

#[gpui_kit::test]
fn find_panel_uniform_list(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    f.site.set(|k| k.organizer_galleries = 300);
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, ORGANIZER);
    finished(&view, cx, &p);
    assert_eq!(urls(&p, cx).len(), 300);
    p.update(cx, |p, _| p.rows_built = 0);
    let t = Instant::now();
    cx.update(|window, cx| {
        window.refresh();
        window.render_frame(cx);
    });
    let took = t.elapsed();
    let built = p.read_with(cx, |p, _| p.rows_built);
    assert!(built > 0 && built < 60, "only the visible rows are built: {built}");
    assert!(took < Duration::from_millis(250), "a frame took {took:?}");
}

/// With the panel open in a narrow window, the box's buttons keep their labels and don't run over each other: they
/// move down a line instead.
#[gpui_kit::test]
fn box_buttons_keep_their_room_beside_the_panel(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, ORGANIZER);
    finished(&view, cx, &p);
    // a page the listing can read shows the box's own Find; Options shows the archive tick
    paste(&view, cx, &f.site.url("/list/1"));
    frame(cx);
    click(cx, "box-options");
    for width in [1280., 1024.] {
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(700.)));
        frame(cx);
        let (find, add, check, panel) = cx.update(|window, _| {
            let b = |id: &'static str| window.find(id).bounds();
            (
                b("box-find"),
                b("download-add"),
                b("box-ignore-archive"),
                b("find-panel"),
            )
        });
        let at = format!("{width}: {add:?} {find:?} {check:?} {panel:?}");
        assert!(
            !add.intersects(&find) && !add.intersects(&check) && !find.intersects(&check),
            "{at}"
        );
        assert!(
            add.right() <= panel.left() && find.right() <= panel.left(),
            "under the panel: {at}"
        );
        assert!(add.size.width > gpui_kit::px(90.), "Download keeps its label: {at}");
        assert!(find.size.width > gpui_kit::px(120.), "Find keeps its label: {at}");
    }
}

#[gpui_kit::test]
fn window_title_stays(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, SLOW);
    wait(&view, cx, &p, |r| !r.galleries.is_empty() && !r.finished);
    // the test window opens untitled; what matters is that nothing the read found reaches it
    cx.update(|window, _| {
        let title = window.window_title();
        for leak in ["127.0.0.1", "showfavorites", "gallery", "First"] {
            assert!(!title.contains(leak), "{title}");
        }
    });
    assert_eq!(mezzotint_app::privacy::TITLE, "Mezzotint");
    finished(&view, cx, &p);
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

fn photo_hits(f: &Fixture) -> usize {
    f.site
        .hits()
        .iter()
        .filter(|h| h.path_and_query.starts_with("/photo/"))
        .count()
}

fn shown(p: &Entity<FindView>, cx: &mut VisualTestContext) -> Arc<FavouritesRead> {
    p.read_with(cx, |p, _| p.read.clone().unwrap())
}

/// After a button starts a new read in the panel: waits for it (not `old`) to finish.
fn next_finished(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, p: &Entity<FindView>, old: &str) {
    frame(cx);
    assert_ne!(read_id(p, cx), old, "a new read");
    finished(view, cx, p);
}

fn folders(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    screen(view, cx).read_with(cx, |v, _| v.folders.iter().map(|f| f.url.clone()).collect())
}

fn folder_line(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    screen(view, cx).read_with(cx, |v, _| {
        mezzotint_app::downloads::folder_line(&v.folders[0], std::time::SystemTime::now())
    })
}

fn check_found(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture) -> Entity<FindView> {
    let p = find(view, cx, f, CAPTCHA);
    finished(view, cx, &p);
    let r = shown(&p, cx);
    assert!(r.check.is_some(), "{r:?}");
    assert_eq!(stopped_text(&r).unwrap().0, "The site showed a check");
    assert!(cx.debug_bounds("find-check").is_some(), "shown");
    solve(f, 7);
    let id = read_id(&p, cx);
    click(cx, "find-carry-on");
    next_finished(view, cx, &p, &id);
    p
}

#[gpui_kit::test]
fn check_then_carry_on(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = check_found(&view, cx, &f);
    let r = shown(&p, cx);
    assert_eq!((r.check.as_ref(), r.galleries.len()), (None, 3), "{r:?}");
    assert_eq!(
        r.failed,
        [FailedPhoto {
            url: f.site.url("/photo/705?captcha=1"),
            reason: "gone (HTTP 404)".into()
        }]
    );
    assert!(cx.debug_bounds("find-check").is_none(), "the check is answered");
}

#[gpui_kit::test]
fn try_failed_again(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = check_found(&view, cx, &f);
    click(cx, "find-failed");
    assert!(p.read_with(cx, |p, _| p.failed_open), "the list opened");
    let id = read_id(&p, cx);
    click(cx, "find-retry");
    next_finished(&view, cx, &p, &id);
    let r = shown(&p, cx);
    assert!(r.failed.is_empty(), "{r:?}");
    assert!(
        r.galleries.iter().any(|g| g.url == f.site.url("/gallery/10")),
        "photo 5's gallery"
    );
}

#[gpui_kit::test]
fn read_before_lists_and_reopens(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    assert_eq!(folders(&view, cx), Vec::<String>::new());
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    frame(cx);
    assert_eq!(folders(&view, cx), [f.site.url(FOLDER)]);
    assert!(folder_line(&view, cx).starts_with("4 galleries in 5 favourites · read through "));
    click(cx, "find-close");
    let (first, second, photos) = (
        f.site.hits_to(FOLDER).len(),
        f.site.hits_to(PAGE2).len(),
        photo_hits(&f),
    );
    click(cx, ("folder-open", 0usize));
    frame(cx);
    let p = panel(&view, cx).expect("the panel opened");
    finished(&view, cx, &p);
    assert_eq!(shown(&p, cx).galleries.len(), 4);
    assert_eq!(f.site.hits_to(FOLDER).len(), first + 1, "each folder page once");
    assert_eq!(f.site.hits_to(PAGE2).len(), second + 1);
    assert_eq!(photo_hits(&f), photos, "no photo again");
}

#[gpui_kit::test]
fn forget_with_undo(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    frame(cx);
    // behind the ⋯: rarer than Read again and Watch
    assert!(cx.update(|window, _| window.try_find("find-forget").is_none()));
    click(cx, "find-more");
    frame(cx);
    click(cx, "find-forget");
    frame(cx);
    assert!(panel(&view, cx).is_none(), "the panel closed");
    assert_eq!(folders(&view, cx), Vec::<String>::new(), "nothing read before");
    let line = screen(&view, cx).read_with(cx, |v, _| v.undo.as_ref().map(mezzotint_app::downloads::Undo::line));
    let line = line.as_deref();
    assert_eq!(line, Some("Forgot what was read of this folder"));
    let photos = photo_hits(&f);
    click(cx, "find-undo");
    frame(cx);
    let p = panel(&view, cx).expect("reopened");
    finished(&view, cx, &p);
    assert_eq!(shown(&p, cx).galleries.len(), 4);
    assert_eq!(photo_hits(&f), photos, "what was read came back");
    assert_eq!(folders(&view, cx), [f.site.url(FOLDER)]);
    assert!(
        screen(&view, cx).read_with(cx, |v, _| v.undo.is_none()),
        "Undo is spent"
    );
}

#[gpui_kit::test]
fn read_again_reads_everything(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    let r = shown(&p, cx);
    let photos = photo_hits(&f);
    assert_eq!(photos, r.photos);
    click(cx, "find-read-again");
    next_finished(&view, cx, &p, &r.id);
    assert_eq!(panel(&view, cx).unwrap().entity_id(), p.entity_id(), "the same panel");
    assert_eq!(photo_hits(&f), 2 * photos, "every photo asked for again");
    let line = screen(&view, cx).read_with(cx, |v, _| v.undo.as_ref().map(mezzotint_app::downloads::Undo::line));
    let line = line.as_deref();
    assert_eq!(line, Some("Reading the folder afresh"));
    click(cx, "find-undo");
    frame(cx);
    let p = panel(&view, cx).unwrap();
    finished(&view, cx, &p);
    assert_eq!(shown(&p, cx).galleries.len(), 4);
    assert_eq!(photo_hits(&f), 2 * photos, "the old read came back: nothing asked");
}

#[gpui_kit::test]
fn unfinished_after_restart(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, SLOW);
    wait(&view, cx, &p, |r| r.done >= 1 && !r.finished);
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frame(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    assert_eq!(folders(&view, cx), [f.site.url(SLOW)]);
    assert!(
        folder_line(&view, cx).ends_with(" · Not read to the end"),
        "{}",
        folder_line(&view, cx)
    );
    let first = f.site.hits_to("/photo/901?slow=1").len();
    click(cx, ("folder-open", 0usize));
    frame(cx);
    let p = panel(&view, cx).expect("the panel opened");
    finished(&view, cx, &p);
    let r = shown(&p, cx);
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
    let p = find(&view, cx, &f, ORGANIZER);
    finished(&view, cx, &p);
    assert_eq!(
        p.read_with(cx, |p, _| badge(&p.read.as_ref().unwrap().galleries[0])
            .map(String::from)),
        None
    );
    let engine = dl(&view, cx);
    assert!(engine.add(&[f.site.url("/gallery/5")])[0].is_ok());
    assert!(engine.wait_idle(Duration::from_secs(20)));
    // the screen's next look sees the job ended
    cx.executor().advance_clock(mezzotint_app::downloads::POLL);
    cx.run_until_parked();
    frame(cx);
    let first = p.read_with(cx, |p, _| {
        badge(&p.read.as_ref().unwrap().galleries[0]).map(String::from)
    });
    assert_eq!(first.as_deref(), Some("In your library"));
}

#[gpui_kit::test]
fn let_go_read_shows_stopped(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, SLOW);
    wait(&view, cx, &p, |r| !r.galleries.is_empty() && !r.finished);
    p.update(cx, FindView::let_go);
    frame(cx);
    let (running, r) = p.read_with(cx, |p, _| (p.running(), p.read.clone().unwrap()));
    assert!(!running && r.cancelled, "shown as stopped");
    assert!(download_label(1, running).starts_with("Download "));
    assert!(cx.debug_bounds("find-stop").is_none());
    let (engine, id) = (dl(&view, cx), r.id.clone());
    engine.find_stop(&id);
    until("stopped", || engine.find_view(&id).unwrap().finished);
}

#[gpui_kit::test]
fn failed_start_hides_status(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    screen(&view, cx).update(cx, |v, cx| {
        v.open_find("https://example.com/not-a-folder".into(), FindHow::default(), cx);
    });
    frame(cx);
    let p = panel(&view, cx).unwrap();
    assert!(p.read_with(cx, |p, _| p.problem.is_some()));
    assert!(cx.debug_bounds("find-problem").is_some());
    assert!(cx.debug_bounds("find-status").is_none(), "no \"Reading the folder…\"");
}

#[gpui_kit::test]
fn take_drops_older_views(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    let r = shown(&p, cx);
    let older = Arc::new(FavouritesRead {
        seq: r.seq - 1,
        galleries: vec![],
        ..(*r).clone()
    });
    p.update(cx, |p, cx| p.take(older, cx));
    assert_eq!(shown(&p, cx).seq, r.seq, "the older view was dropped");
    assert_eq!(shown(&p, cx).galleries.len(), 4);
}

#[gpui_kit::test]
fn double_read_again_keeps_the_first_read(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    let id = read_id(&p, cx);
    // two presses before the first forget is answered: the second waits (the engine refuses one anyway)
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("find-read-again", cx);
    });
    assert!(
        p.read_with(cx, |p, _| p.forgetting),
        "both buttons wait while forgetting"
    );
    cx.update(|window, cx| window.click("find-read-again", cx));
    cx.run_until_parked();
    assert!(!p.read_with(cx, |p, _| p.forgetting));
    next_finished(&view, cx, &p, &id);
    let photos = photo_hits(&f);
    click(cx, "find-undo");
    frame(cx);
    let p = panel(&view, cx).unwrap();
    finished(&view, cx, &p);
    assert_eq!(shown(&p, cx).galleries.len(), 4);
    assert_eq!(photo_hits(&f), photos, "the first read came back: nothing asked");
}

#[gpui_kit::test]
fn undo_that_brings_nothing_back_stays(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url(ORGANIZER);
    screen(&view, cx).update(cx, |v, cx| {
        v.undo = Some(mezzotint_app::downloads::Undo {
            url,
            again: false,
            from_row: false,
        });
        cx.notify();
    });
    frame(cx);
    let line = screen(&view, cx).read_with(cx, |v, _| v.undo.as_ref().map(mezzotint_app::downloads::Undo::line));
    assert_eq!(line.as_deref(), Some("Forgot what was read of this organizer"));
    click(cx, "find-undo");
    frame(cx);
    let (undo, notice) = screen(&view, cx).read_with(cx, |v, _| (v.undo.is_some(), v.notice.clone()));
    assert!(undo, "Undo is put back to try again");
    assert_eq!(
        notice.as_deref(),
        Some("Nothing came back this time. Try Undo again in a moment.")
    );
    assert!(panel(&view, cx).is_none());
}

/// The panel is narrow, so "Read again" and "Forget" keep short labels; the full counts are in their tooltips.
#[gpui_kit::test]
fn find_labels_short_counts_in_tooltip(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    let r = shown(&p, cx);
    click(cx, "find-more");
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("find-read-again").label(), Some("Read again"));
        assert_eq!(window.find("find-forget").label(), Some("Forget"));
        assert_eq!(window.find("find-close").label(), Some("Close"));
    });
    assert_eq!(read_again_tip(&r), format!("Read again (all {} photos)", r.photos));
    assert_eq!(forget_tip(FOLDER), "Forget this folder");
}

/// A read that ends with nothing found says what a favourites address looks like, instead of an empty list.
#[gpui_kit::test]
fn find_empty_says_what_to_paste(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    f.site.set(|k| k.folder_empty = true);
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    assert!(
        !cx.update(|window, _| window.try_find("find-empty").is_some()),
        "not while it reads"
    );
    finished(&view, cx, &p);
    assert_eq!(urls(&p, cx), Vec::<String>::new());
    assert!(cx.update(|window, _| window.try_find("find-empty").is_some()));
}

// --- several folders at once ------------------------------------------------------------------------------------

use mezzotint_app::find_many::{Entry, FindsView, MAX_FOLDERS, over_cap};

/// Folder 5's galleries are 5-8, folder 6's 6-9: three listed by both.
const FOLDER6: &str = "/showfavorites.php?userid=6&folderid=1";

fn panels(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Entity<FindsView>> {
    screen(view, cx).read_with(cx, |v, _| v.finds.clone())
}

/// Waits in real time until every folder's engine view holds `f`, then lets the panels' timers take them.
fn wait_all(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
    p: &Entity<FindsView>,
    f: impl Fn(&FavouritesRead) -> bool,
) {
    let engine = dl(view, cx);
    let ids: Vec<String> = p.read_with(cx, |p, cx| {
        p.folders
            .iter()
            .map(|f| f.read(cx).read.as_ref().unwrap().id.clone())
            .collect()
    });
    until("every read", || ids.iter().all(|id| f(&engine.find_view(id).unwrap())));
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    frame(cx);
}

fn box_text(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    screen(view, cx).read_with(cx, |v, cx| v.input.read(cx).value().to_string())
}

/// Two folders and a gallery in the box: one panel with a row per folder and one list, a gallery both folders list
/// shown once; ticks across both, and Download queues the ticked ones once each. The gallery waits in the box.
#[gpui_kit::test]
fn several_folders_one_panel(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let gallery = f.site.url("/g/a-2-800-0");
    paste(
        &view,
        cx,
        &format!("{}\n{}\n{gallery}", f.site.url(FOLDER), f.site.url(FOLDER6)),
    );
    let label = screen(&view, cx).read_with(cx, DownloadsView::add_label);
    assert_eq!(label, "Find galleries in 2 folders");
    click(cx, "download-add");
    frame(cx);
    assert!(panel(&view, cx).is_none(), "not the one-folder panel");
    let p = panels(&view, cx).expect("the panel opened");
    assert_eq!(p.read_with(cx, |p, _| p.folders.len()), 2);
    assert_eq!(box_text(&view, cx), gallery, "the gallery waits for the next press");
    wait_all(&view, cx, &p, |r| r.finished);
    let listed = p.read_with(cx, FindsView::gallery_urls);
    let gal = |n: u32| f.site.url(&format!("/gallery/{n}"));
    assert_eq!(listed, (5..=9).map(gal).collect::<Vec<_>>(), "each once, in order");
    let headings = p.read_with(cx, |p, _| {
        p.entries.iter().filter(|e| matches!(e, Entry::Folder(_))).count()
    });
    assert_eq!(headings, 2, "a heading per folder");
    assert!(
        cx.debug_bounds("finds-heading-1").is_some(),
        "the second folder's heading is drawn"
    );
    assert_eq!(p.read_with(cx, |p, _| p.ticked.len()), 5, "all ticked");
    assert!(dl(&view, cx).snapshot().is_empty(), "nothing downloads until Download");
    // one from each folder unticked: the rows are the combined list's (the second folder's heading at 5)
    let at = |p: &Entity<FindsView>, cx: &mut VisualTestContext, url: String| {
        p.read_with(cx, |p, cx| {
            let reads: Vec<_> = p.folders.iter().map(|f| f.read(cx).read.clone().unwrap()).collect();
            p.entries
                .iter()
                .position(|e| matches!(*e, Entry::Gallery(i, j) if reads[i].galleries[j].url == url))
                .unwrap()
        })
    };
    let (five, nine) = (at(&p, cx, gal(5)), at(&p, cx, gal(9)));
    click(cx, ("find-row", five));
    click(cx, ("find-tick", nine));
    assert_eq!(p.read_with(cx, |p, _| p.ticked.len()), 3);
    click(cx, "find-download");
    frame(cx);
    let engine = dl(&view, cx);
    until("queued", || engine.snapshot().len() == 3);
    let mut queued: Vec<String> = engine.snapshot().into_iter().map(|s| s.url).collect();
    queued.sort();
    assert_eq!(queued, [gal(6), gal(7), gal(8)], "the union, once each");
    assert!(panels(&view, cx).is_none(), "the panel closed");
    assert!(engine.wait_idle(Duration::from_secs(20)));
}

/// Stop all stops every folder's read; what was read stays.
#[gpui_kit::test]
fn stop_all_stops_every_folder(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let slow2 = "/showfavorites.php?userid=10&folderid=slow";
    paste(&view, cx, &format!("{}\n{}", f.site.url(SLOW), f.site.url(slow2)));
    click(cx, "download-add");
    frame(cx);
    let p = panels(&view, cx).expect("the panel opened");
    assert!(p.read_with(cx, FindsView::running));
    click(cx, "find-stop");
    wait_all(&view, cx, &p, |r| r.finished);
    let stopped = p.read_with(cx, |p, cx| {
        p.folders
            .iter()
            .map(|f| f.read(cx).read.as_ref().unwrap().cancelled)
            .collect::<Vec<_>>()
    });
    assert_eq!(stopped, [true, true]);
    assert!(!p.read_with(cx, FindsView::running));
    // each row offers Carry on
    cx.update(TestWindowExt::render_frame);
    for i in 0..2usize {
        assert!(
            cx.update(|window, _| window.try_find(("finds-carry-on", i)).is_some()),
            "row {i} carries on"
        );
    }
}

/// More list addresses than one Find reads: the first `MAX_FOLDERS` are read, the rest stay in the box, counted.
#[gpui_kit::test]
fn find_reads_at_most_twenty_folders(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let all: Vec<String> = (1..=MAX_FOLDERS + 2)
        .map(|n| f.site.url(&format!("/showfavorites.php?userid={n}&folderid=slow")))
        .collect();
    paste(&view, cx, &all.join("\n"));
    assert_eq!(
        screen(&view, cx).read_with(cx, DownloadsView::add_label),
        format!("Find galleries in {MAX_FOLDERS} folders")
    );
    click(cx, "download-add");
    frame(cx);
    let p = panels(&view, cx).expect("the panel opened");
    let read: Vec<String> = p.read_with(cx, |p, cx| p.folders.iter().map(|f| f.read(cx).url.clone()).collect());
    assert_eq!(read, all[..MAX_FOLDERS]);
    assert_eq!(
        box_text(&view, cx),
        all[MAX_FOLDERS..].join("\n"),
        "the rest wait in the box"
    );
    let problem = screen(&view, cx).read_with(cx, |v, _| v.problem.clone());
    assert_eq!(problem, Some(over_cap(2)));
    click(cx, "find-stop");
    wait_all(&view, cx, &p, |r| r.finished);
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

/// A "Read before" row's remove button forgets the folder as Forget does, with a toast whose Undo brings the row
/// back (and opens no panel).
#[gpui_kit::test]
fn read_before_row_removed_with_undo(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    click(cx, "find-close");
    frame(cx);
    assert_eq!(folders(&view, cx), [f.site.url(FOLDER)]);
    assert_eq!(
        cx.update(|window, _| window.find(("folder-remove", 0usize)).label().map(String::from)),
        Some("Remove from Read before".into()),
        "named by its registry row"
    );
    click(cx, ("folder-remove", 0usize));
    frame(cx);
    assert_eq!(folders(&view, cx), Vec::<String>::new(), "forgotten");
    assert_eq!(toast(&view, cx).as_deref(), Some("Removed the folder from Read before"));
    assert!(
        cx.update(|window, _| window.try_find("find-undo-line").is_none()),
        "the toast holds the Undo, not the line under the box"
    );
    let photos = photo_hits(&f);
    click(cx, "toast-undo");
    frame(cx);
    assert_eq!(folders(&view, cx), [f.site.url(FOLDER)], "the row came back");
    assert!(panel(&view, cx).is_none(), "no panel opened");
    assert_eq!(photo_hits(&f), photos, "nothing read again");
    assert_eq!(toast(&view, cx), None);
}

/// Removing the row of a folder being read stops the read first, as Forget does, and closes its panel.
#[gpui_kit::test]
fn read_before_row_stops_its_read(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, SLOW);
    wait(&view, cx, &p, |r| r.done >= 1 && !r.finished);
    let engine = dl(&view, cx);
    screen(&view, cx).update(cx, DownloadsView::refresh_folders);
    frame(cx);
    assert_eq!(folders(&view, cx), [f.site.url(SLOW)]);
    let id = read_id(&p, cx);
    click(cx, ("folder-remove", 0usize));
    until("the forget", || {
        engine.find_view(&id).is_none_or(|r| r.cancelled || r.finished)
    });
    frame(cx);
    frame(cx);
    assert!(panel(&view, cx).is_none(), "its panel closed");
    assert_eq!(folders(&view, cx), Vec::<String>::new());
    assert_eq!(toast(&view, cx).as_deref(), Some("Removed the folder from Read before"));
}

/// The Find panel's address, its gallery rows and a "Read before" row: each right-click menu opens and copies its own
/// address; a left click on a row opens nothing.
#[gpui_kit::test]
fn find_addresses_open_and_copy(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let p = find(&view, cx, &f, FOLDER);
    finished(&view, cx, &p);
    let folder = f.site.url(FOLDER);
    assert_eq!(
        common::open_and_copy(cx, "find-address"),
        (Some(folder.clone()), Some(folder.clone()))
    );
    let gallery = shown(&p, cx).galleries[0].url.clone();
    assert_eq!(
        common::open_and_copy(cx, ("find-row", 0usize)),
        (Some(gallery.clone()), Some(gallery))
    );
    click(cx, "find-close");
    // Copied's toast floats over the screen's foot, where Read before is
    view.update(cx, |a, cx| {
        a.toast = None;
        cx.notify();
    });
    frame(cx);
    let before = cx.opened_url();
    click(cx, ("folder", 0usize));
    assert_eq!(cx.opened_url(), before, "a left click opens nothing");
    assert_eq!(
        common::menu_rows(cx, ("folder", 0usize)),
        ["Open in browser", "Copy address"]
    );
    assert_eq!(
        common::open_and_copy(cx, ("folder", 0usize)),
        (Some(folder.clone()), Some(folder))
    );
}
