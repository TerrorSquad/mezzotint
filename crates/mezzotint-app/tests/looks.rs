//! Search by look in the window: nothing runs by itself (the indexer only with the switch on, the model only on a
//! click), a lock lets the indexer go, a slideshow pauses it, and colour, More like this and a dropped picture open
//! the ranked results without keeping anything of the dropped file.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Entity, ExternalPaths, FileDropEvent, InputEvent as _, OperatingSystem, TestAppContext, VisualTestContext,
};
use mezzotint_app::actions::SimilarColour;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::converting::Phase;
use mezzotint_app::looks_view::{Asked, EmbedFn};
use mezzotint_app::prefs::Prefs;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::model::{FILES_FOR_TESTS, ModelFile};
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const RED: [u8; 3] = [200, 30, 20];
const BLUE: [u8; 3] = [20, 40, 200];

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            // the app isn't inside gpui-kit's Root, which would forget the last frame's text
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
}

/// A row of Galleries' More menu, as choosing it runs it.
fn more(cx: &mut VisualTestContext, action: Box<dyn gpui_kit::Action>) {
    cx.update(|window, cx| window.dispatch_action(action, cx));
}

/// Select all, on the results grid: the grid has the keyboard without a click first.
fn select_all(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> usize {
    let all = match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => "cmd-a",
        _ => "ctrl-a",
    };
    cx.simulate_keystrokes(all);
    frames(cx);
    view.read_with(cx, |app, cx| app.pictures.as_ref().unwrap().read(cx).selected.len())
}

/// Settings at its Search by look page, scrolled to its end.
fn looks_section(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    // tall, so the section shows whatever sections follow it
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(8000.)));
    click(cx, "nav-settings");
    frames(cx);
    click(cx, "settings-cat-looks");
    to_the_end(view, cx);
}

fn to_the_end(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.read_with(cx, |app, _| app.settings.as_ref().unwrap().scroll.scroll_to_bottom());
    frames(cx);
}

fn painted(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Waits (the indexer is a real thread) until `done` holds, drawing meanwhile.
pub(crate) fn until(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(cx) {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    frames(cx);
}

/// `until`, moving the executor's clock on meanwhile, for a wait on its timers (a conversion's begin waits on them for
/// the library to be let go).
fn until_ticking(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(cx) {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    frames(cx);
}

/// Every picture the indexer has finished, or 0 with the switch off.
fn done(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |app, _| app.looks.as_ref().map_or(0, |h| h.shared.done()))
}

pub(crate) fn indexed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |app, _| {
        app.looks
            .as_ref()
            .is_some_and(|h| h.shared.all.load(Ordering::SeqCst) > 0 && h.shared.left() == 0)
    })
}

fn vectors(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |app, _| {
        app.looks
            .as_ref()
            .and_then(|h| h.shared.vectors())
            .map_or(0, |v| v.0.len())
    })
}

/// A vector from a picture's first pixel, after `delay`: alike colours, alike vectors.
fn embed(delay: Duration) -> EmbedFn {
    Arc::new(move |img| {
        std::thread::sleep(delay);
        let p = img.to_rgb8().get_pixel(0, 0).0;
        let mut v = [0f32; 512];
        for i in 0..3 {
            v[i] = f32::from(p[i]) + 1.;
        }
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        Some(v.map(|x| x / n))
    })
}

/// Pictures alternating red and blue, each with one pixel of its own colour in a corner, so no two share a file.
pub(crate) fn red_and_blue(dir: &Path, key: Option<&str>, galleries: &[(&str, usize)]) -> PathBuf {
    library_painted(dir, key, galleries, &|i, own| {
        let rgb = if i % 2 == 0 { RED } else { BLUE };
        let mut p = image::RgbImage::from_pixel(8, 6, image::Rgb(rgb));
        p.put_pixel(7, 5, image::Rgb(own));
        p
    })
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    vars: &[(&str, &str)],
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut all = vec![("DATA_DIR", data.to_str().unwrap())];
    all.extend_from_slice(vars);
    let (view, cx) = start(cx, env(home, &all));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()), "opened");
    (view, cx)
}

pub(crate) fn turn_on(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, embed: Option<EmbedFn>) {
    view.update(cx, |app, cx| {
        app.looks_embed = embed;
        app.set_looks(true, cx);
    });
    frames(cx);
}

pub(crate) fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

/// The results grid once it has listed: its header and (gallery, file) in order.
pub(crate) fn results(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> (String, Vec<(String, String)>) {
    until(cx, "the results screen", |cx| {
        matches!(screen(view, cx), Screen::Looks(_))
    });
    until(cx, "the results listed", |cx| {
        view.read_with(cx, |app, cx| app.pictures.as_ref().is_some_and(|p| !p.read(cx).loading))
    });
    view.read_with(cx, |app, cx| {
        let p = app.pictures.as_ref().unwrap().read(cx);
        (
            p.title.clone(),
            p.items.iter().map(|(g, pic)| (g.clone(), pic.file.clone())).collect(),
        )
    })
}

fn colour_of(lib: &OpenLibrary, gallery: &str, file: &str) -> [u8; 3] {
    let bytes = lib.picture_bytes(gallery, file).unwrap();
    image::load_from_memory(&bytes).unwrap().to_rgb8().get_pixel(0, 0).0
}

/// Find this colour is in the palette only while Search by look is on, as in Galleries' More.
#[gpui_kit::test]
fn colour_actions_only_with_looks_on(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let listed = |cx: &mut VisualTestContext| -> Vec<&'static str> {
        cx.update(|window, cx| {
            mezzotint_app::actions::available(window, cx)
                .iter()
                .map(|d| d.id)
                .collect()
        })
    };
    let ids = listed(cx);
    assert!(!ids.contains(&"looks.similar_colour"), "{ids:?}");
    turn_on(&view, cx, None);
    let ids = listed(cx);
    assert!(ids.contains(&"looks.similar_colour"), "{ids:?}");
}

#[gpui_kit::test]
fn indexer_off_by_default(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 6), ("beta", 4)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    cx.run_until_parked();
    assert!(view.read_with(cx, |app, _| app.looks.is_none()), "no indexer");
    assert_eq!(lib.looks_todo(false).unwrap().len(), 10, "no picture looked at");

    view.update(cx, |app, _| app.looks_embed = Some(embed(Duration::ZERO)));
    looks_section(&view, cx);
    click(cx, "looks-on-toggle");
    frames(cx);
    until(cx, "every picture looked at", |cx| done(&view, cx) == 10);
    until(cx, "the rows written", |_| lib.looks_todo(true).unwrap().is_empty());
    assert!(painted(cx).contains("Every picture looked at"));
    // the switch is remembered
    let reopened = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    until(cx, "prefs saved", |_| Prefs::load(&reopened).looks);
}

/// A plain-http server on loopback that answers every request with `body` and counts them.
fn fake_host(body: Vec<u8>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            counted.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    (format!("http://{addr}/model.onnx"), hits)
}

#[gpui_kit::test]
fn download_needs_click(cx: &mut TestAppContext) {
    let body = b"not the model you pinned".to_vec();
    let (url, hits) = fake_host(body.clone());
    let files: &'static [ModelFile] = Box::leak(Box::new([ModelFile {
        name: "model.onnx",
        url: Box::leak(url.into_boxed_str()),
        bytes: body.len() as u64,
        sha256: "0000000000000000000000000000000000000000000000000000000000000000",
    }]));
    *FILES_FOR_TESTS.write().unwrap() = Some(files);

    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1")]);
    looks_section(&view, cx);
    click(cx, "looks-on-toggle");
    frames(cx);
    until(cx, "the engine started", |cx| {
        view.read_with(cx, |app, _| app.downloads.is_some())
    });
    to_the_end(&view, cx);
    std::thread::sleep(Duration::from_millis(300));
    cx.run_until_parked();
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "Settings and the switch ask nothing of the model host"
    );
    assert!(cx.update(|window, _| window.try_find("looks-download").is_some()));

    click(cx, "looks-download");
    until(cx, "the download answered", |cx| {
        cx.executor().advance_clock(Duration::from_secs(1));
        view.read_with(cx, |app, _| app.looks.as_ref().is_some_and(|h| h.problem.is_some()))
    });
    assert!(hits.load(Ordering::SeqCst) >= 1, "the click asked");
    assert!(painted(cx).contains("The download didn't match; nothing was kept"));
    let dir = data.join("mezzotint/models/clip-vit-b32");
    let kept: Vec<_> = std::fs::read_dir(&dir).map_or_else(|_| Vec::new(), |r| r.flatten().collect());
    assert!(kept.is_empty(), "nothing kept: {kept:?}");
    assert!(
        cx.update(|window, _| window.try_find("looks-download").is_some()),
        "offered again"
    );
}

#[gpui_kit::test]
fn indexer_stops_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 30), ("beta", 30)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    turn_on(&view, cx, Some(embed(Duration::from_millis(40))));
    until(cx, "looking at pictures", |cx| done(&view, cx) >= 2);
    let (lib, shared) = view.read_with(cx, |app, _| {
        (
            Arc::downgrade(app.library.as_ref().unwrap()),
            Arc::downgrade(&app.looks.as_ref().unwrap().shared),
        )
    });
    assert!(done(&view, cx) < 60, "mid-run");
    view.update(cx, MezzotintApp::lock);
    drop(view.read_with(cx, |app, _| app.retiring()).settle());
    until(cx, "the indexer thread ended", |_| shared.upgrade().is_none());
    until(cx, "nothing holds the library", |_| lib.upgrade().is_none());
    assert!(view.read_with(cx, |app, _| app.looks.is_none()));
}

#[gpui_kit::test]
fn pause_holds_during_slideshow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 30), ("beta", 30)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    // No wall-clock race: a gate, not the machine's speed, keeps the indexer from finishing all 60 before the slideshow
    // starts (on a loaded machine the window's frames slow down and the indexer's sleeps don't), and the check below
    // holds however long the pictures in hand take.
    let gate = Arc::new(AtomicUsize::new(6));
    turn_on(&view, cx, Some(gated_embed(Duration::from_millis(100), gate.clone())));
    until(cx, "looking at pictures", |cx| done(&view, cx) >= 2);
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    click(cx, "slideshow");
    frames(cx);
    assert!(view.read_with(cx, |app, cx| app.viewer.as_ref().is_some_and(|v| v.read(cx).playing)));
    assert!(view.read_with(cx, |app, _| {
        app.looks
            .as_ref()
            .unwrap()
            .shared
            .progress
            .paused
            .load(Ordering::SeqCst)
    }));
    // read after the pause is set: each thread may still finish the one picture it took before, never another
    let most = done(&view, cx) + mezzotint_core::looks::THREADS;
    assert!(most < 60);
    gate.store(usize::MAX, Ordering::SeqCst);
    // unpaused, the pictures left would run at 100 ms each on two threads: far past `most` in this time
    std::thread::sleep(Duration::from_millis(1200));
    assert!(done(&view, cx) <= most, "paused while the slideshow plays");
    // closing the slideshow lets it go on
    cx.update(|window, cx| window.press("escape", cx));
    frames(cx);
    until(cx, "going on after the slideshow", |cx| done(&view, cx) > most);
}

/// `embed`, letting only the first `gate` pictures through until the test raises it.
fn gated_embed(delay: Duration, gate: Arc<AtomicUsize>) -> EmbedFn {
    let inner = embed(delay);
    let entered = AtomicUsize::new(0);
    Arc::new(move |img| {
        let me = entered.fetch_add(1, Ordering::SeqCst);
        while me >= gate.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        inner(img)
    })
}

#[gpui_kit::test]
fn colour_search_opens_results(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 6), ("beta", 4)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    // colours need no model
    turn_on(&view, cx, None);
    until(cx, "every picture looked at", |cx| indexed(&view, cx));
    let controls = view.read_with(cx, |app, cx| {
        app.galleries.as_ref().unwrap().read(cx).look_controls.clone().unwrap()
    });
    assert!(cx.update(|window, _| window.try_find("search-colour").is_some()));
    controls.update(cx, |c, cx| {
        c.picked = Some(RED);
        cx.notify();
    });
    frames(cx);
    more(cx, Box::new(SimilarColour));
    let (title, hits) = results(&view, cx);
    assert_eq!(title, "Mostly #c81e14");
    assert_eq!(hits.len(), 5, "the five red pictures");
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    assert!(hits.iter().all(|(g, f)| colour_of(&lib, g, f) == RED));
    assert!(painted(cx).contains("Mostly #c81e14"));
    // a ranked list: no search, filter or Save on it
    view.read_with(cx, |app, cx| {
        let p = app.pictures.as_ref().unwrap().read(cx);
        assert!(p.source.scope().is_none() && p.save_place().is_none() && !p.search_shown());
    });
    assert_eq!(select_all(&view, cx), 5, "the grid's keys work on fresh results");
}

#[gpui_kit::test]
fn like_this_from_viewer(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 6), ("beta", 4)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    turn_on(&view, cx, Some(embed(Duration::ZERO)));
    until(cx, "every picture's vector", |cx| vectors(&view, cx) == 10);
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let first = view.read_with(cx, |app, cx| {
        let v = app.viewer.as_ref().unwrap().read(cx);
        (v.items[v.index].0.clone(), v.items[v.index].1.file.clone())
    });
    cx.simulate_keystrokes("m");
    let (title, hits) = results(&view, cx);
    assert_eq!(title, "More like this");
    assert!(
        view.read_with(cx, |app, _| app.viewer.is_none()),
        "the results replace the viewer"
    );
    assert!(!hits.contains(&first), "not the picture itself");
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    assert!(
        hits[..4].iter().all(|(g, f)| colour_of(&lib, g, f) == RED),
        "the other reds first"
    );
    // the viewer opened on the results and closed again: the keyboard comes back to their grid
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()));
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_none()));
    assert_eq!(select_all(&view, cx), hits.len());
}

/// Every file under `dir`.
pub(crate) fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

#[gpui_kit::test]
fn drop_on_search_box(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 6), ("beta", 4)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    turn_on(&view, cx, None);
    until(cx, "every picture looked at", |cx| indexed(&view, cx));
    // a picture from elsewhere, with a name that must never show
    let outside = d.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let dropped = outside.join("secret-holiday-name.png");
    let picture = image::RgbImage::from_fn(64, 64, |x, y| {
        image::Rgb([u8::try_from(x * 4).unwrap(), u8::try_from(y * 4).unwrap(), 90])
    });
    picture.save(&dropped).unwrap();
    let bytes = std::fs::read(&dropped).unwrap();

    let at = cx.update(|window, _| window.find("search-drop").bounds().center());
    cx.update(|window, cx| {
        let paths = ExternalPaths([dropped.clone()].into_iter().collect());
        window.dispatch_event(FileDropEvent::Entered { position: at, paths }.to_platform_input(), cx);
        window.dispatch_event(FileDropEvent::Submit { position: at }.to_platform_input(), cx);
    });
    let (title, _) = results(&view, cx);
    assert_eq!(title, "Like the dropped picture");
    assert!(view.read_with(
        cx,
        |app, _| matches!(&app.screen, Screen::Looks(f) if f.asked == Asked::Dropped)
    ));
    let text = painted(cx);
    assert!(text.contains("Like the dropped picture"));
    assert!(
        !text.contains("secret-holiday-name") && !text.contains("elsewhere"),
        "never its name"
    );
    for f in files_under(&data) {
        assert!(!f.to_string_lossy().contains("secret-holiday-name"), "{f:?}");
        assert_ne!(std::fs::read(&f).unwrap(), bytes, "a copy of the dropped file: {f:?}");
    }
}

#[gpui_kit::test]
fn looks_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 6)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    turn_on(&view, cx, None);
    until(cx, "every picture looked at", |cx| indexed(&view, cx));
    let controls = view.read_with(cx, |app, cx| {
        app.galleries.as_ref().unwrap().read(cx).look_controls.clone().unwrap()
    });
    controls.update(cx, |c, cx| {
        c.picked = Some(BLUE);
        cx.notify();
    });
    frames(cx);
    more(cx, Box::new(SimilarColour));
    results(&view, cx);
    assert!(painted(cx).contains("Mostly #1428c8"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let text = painted(cx);
    assert!(
        !text.contains("Mostly") && !text.contains("picture"),
        "only the cover: {text}"
    );
    assert!(cx.update(|window, _| window.try_find(("picture-tile", 0usize)).is_none()));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(painted(cx).contains("Mostly #1428c8"), "back as it was");
}

#[gpui_kit::test]
fn idle_indexer_lets_model_go(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let tower = embed(Duration::from_millis(100));
    turn_on(&view, cx, Some(tower.clone()));
    // held by this test, the app's stand-in and the indexer's loader; a round with work holds one more
    until(cx, "a round holds the tower", |_| Arc::strong_count(&tower) > 3);
    until(cx, "every picture's vector", |cx| vectors(&view, cx) == 4);
    until(cx, "the idle indexer let the tower go", |_| {
        Arc::strong_count(&tower) == 3
    });

    // idle, the window doesn't redraw by itself (after the poll has seen the last count)
    for _ in 0..2 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    let redraws = Arc::new(AtomicUsize::new(0));
    let counted = redraws.clone();
    let _watch = cx.update(|_, cx| {
        cx.observe(&view, move |_, _| {
            counted.fetch_add(1, Ordering::SeqCst);
        })
    });
    for _ in 0..5 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert_eq!(redraws.load(Ordering::SeqCst), 0, "no redraw while idle");
}

#[gpui_kit::test]
fn pause_survives_model_download(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    turn_on(&view, cx, None);
    view.update(cx, MezzotintApp::toggle_looks_pause);
    // what a finished download does: the indexer starts again, now with the model
    view.update(cx, MezzotintApp::start_looks);
    assert!(
        view.read_with(cx, |app, _| app.looks.as_ref().unwrap().user_paused),
        "still paused"
    );
}

#[gpui_kit::test]
fn results_skip_gallery_gone(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    let file = lib.pictures("alpha").unwrap()[0].file.clone();
    // a hit whose gallery went to the Trash between the search and the listing
    let hits = vec![("gone".to_string(), file.clone()), ("alpha".to_string(), file.clone())];
    let asked = mezzotint_app::looks_view::LookResults {
        asked: Asked::LikeThis,
        hits,
        still: 0,
    };
    view.update(cx, |app, cx| app.go(Screen::Looks(Arc::new(asked)), cx));
    let (_, listed) = results(&view, cx);
    assert_eq!(listed, vec![("alpha".to_string(), file)], "the rest still listed");
}

#[gpui_kit::test]
fn like_this_says_searching_and_stops(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    let file = lib.pictures("alpha").unwrap()[0].file.clone();
    // no vectors: it reads every picture's dHash, which says so, with Stop (drawn before the search can answer)
    view.update(cx, |app, cx| {
        app.look_search(mezzotint_core::looks::LookSearch::LikeThis("alpha".into(), file), cx);
    });
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
    });
    assert!(painted(cx).contains("Searching\u{2026}"));
    click(cx, "look-search-stop");
    frames(cx);
    assert!(!painted(cx).contains("Searching\u{2026}"), "gone once stopped");
    assert_eq!(screen(&view, cx), Screen::Galleries, "and its answer dropped");
}

/// With Search by look on, the model there and a colour picked, Galleries' and a gallery's toolbars still fit the
/// smallest window at the largest text: every control whole and on screen. Galleries keeps Same and Similar in More.
#[gpui_kit::test]
fn look_controls_fit_at_larger_text(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 6), ("beta", 4)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    turn_on(&view, cx, Some(embed(Duration::ZERO)));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1024.), gpui_kit::px(700.)));
    cx.update(|window, cx| {
        let look = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    let fits = |cx: &mut VisualTestContext, ids: &[&'static str]| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let width = window.viewport_size().width;
            let rem = window.rem_size();
            for &id in ids {
                let b = window.find(id).bounds();
                assert!(
                    b.left() >= gpui_kit::px(0.) && b.right() <= width,
                    "{id} off screen: {b:?} in {width:?}"
                );
                assert!(b.size.width > rem * 1.5, "{id} squeezed: {b:?}");
            }
        });
    };
    let galleries = view.read_with(cx, |app, cx| {
        app.galleries.as_ref().unwrap().read(cx).look_controls.clone().unwrap()
    });
    galleries.update(cx, |c, cx| {
        c.picked = Some(RED);
        cx.notify();
    });
    frames(cx);
    fits(
        cx,
        &[
            "search-drop",
            "search-by-look-toggle",
            "search-colour",
            "select",
            "galleries-more",
        ],
    );
    assert!(
        cx.update(|window, _| window.try_find("search-similar").is_none()),
        "Find this colour is in More here"
    );
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    let gallery = view.read_with(cx, |app, cx| {
        app.pictures.as_ref().unwrap().read(cx).look_controls.clone().unwrap()
    });
    gallery.update(cx, |c, cx| {
        c.picked = Some(RED);
        cx.notify();
    });
    frames(cx);
    fits(cx, &["search-drop", "search-colour", "search-similar", "slideshow"]);
}

/// Encrypting from Settings while the indexer is looking at pictures: the library closes as a lock closes it, so
/// the indexer lets it go and the conversion begins (never "still in use"), then the library opens encrypted.
#[gpui_kit::test]
fn conversion_stops_the_indexer(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 30), ("beta", 30)]);
    // the new key goes to the keychain (the test platform's keeps nothing)
    cx.update(|cx| cx.set_global(mezzotint_app::app::MemoryKeychain::default()));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    turn_on(&view, cx, Some(embed(Duration::from_millis(40))));
    until(cx, "looking at pictures", |cx| done(&view, cx) >= 2);
    assert!(done(&view, cx) < 60, "mid-run");
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2850.)));
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Security, cx);
    });
    frames(cx);
    click(cx, "convert-encrypt");
    frames(cx);
    let key = cx
        .update(|_, cx| {
            let d = cx
                .global::<mezzotint_app::converting::LastDialog>()
                .0
                .upgrade()
                .unwrap();
            d.read(cx).key_shown()
        })
        .unwrap()
        .to_string();
    for id in ["convert-pass-new", "convert-pass-again"] {
        cx.update(|window, cx| window.click(id, cx));
        cx.run_until_parked();
        cx.simulate_input("a passphrase I remember");
    }
    // Continue waits for the free-space check
    until(cx, "the space it needs", |cx| {
        cx.update(|window, _| texts(window).iter().any(|t| t.text().starts_with("It needs about")))
    });
    click(cx, "convert-next");
    let shared = view.read_with(cx, |app, _| Arc::downgrade(&app.looks.as_ref().unwrap().shared));
    // the run stops after its first step, so the library stays closed while this looks
    mezzotint_app::converting::STOP_AT.store(1, Ordering::SeqCst);
    click(cx, "convert-start");
    let phase = |cx: &mut VisualTestContext| {
        view.read_with(cx, |app, cx| app.converting.as_ref().map(|c| c.read(cx).phase.clone()))
    };
    // the run has begun (so it has read STOP_AT) once it runs or has stopped: the library closing comes before that,
    // while begin may still wait on the executor's clock for the indexer to let the library go
    until_ticking(cx, "the start", |cx| {
        matches!(phase(cx), Some(Phase::Running | Phase::Stopped))
    });
    // the library closed as a lock closes it: the indexer was told to stop and lets its thread end
    assert!(view.read_with(cx, |app, _| app.library.is_none()), "closed");
    assert!(view.read_with(cx, |app, _| app.looks.is_none()), "the indexer let go");
    until_ticking(cx, "the indexer thread ended", |_| shared.upgrade().is_none());
    until_ticking(cx, "stopped after its first step", |cx| {
        phase(cx) == Some(Phase::Stopped)
    });
    mezzotint_app::converting::STOP_AT.store(0, Ordering::SeqCst);
    click(cx, "convert-resume");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !view.read_with(cx, |app, _| app.library.is_some() && app.screen == Screen::Galleries) {
        assert!(Instant::now() < deadline, "timed out waiting for the conversion");
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        view.read_with(cx, |app, _| app.notice.is_none()),
        "it began and finished"
    );
    let key = mezzotint_core::key::Key::parse(&key).unwrap();
    assert_eq!(
        mezzotint_core::key::key_state(&data, Some(&key)),
        mezzotint_core::key::KeyState::Ok
    );
    // no indexer thread is left inside the encrypted index when the test's process ends
    let shared = view.read_with(cx, |app, _| app.looks.as_ref().map(|h| Arc::downgrade(&h.shared)));
    view.update(cx, |app, cx| app.set_looks(false, cx));
    if let Some(shared) = shared {
        until_ticking(cx, "the new indexer thread ended", |_| shared.upgrade().is_none());
    }
}

/// Remove the model: its files go, and the download is offered again.
#[gpui_kit::test]
fn remove_the_model(cx: &mut TestAppContext) {
    let files: &'static [ModelFile] = &[ModelFile {
        name: "model.onnx",
        url: "http://127.0.0.1:9/model.onnx",
        bytes: 4,
        sha256: "0000000000000000000000000000000000000000000000000000000000000000",
    }];
    *FILES_FOR_TESTS.write().unwrap() = Some(files);
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let dir = data.join("mezzotint/models/clip-vit-b32");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("model.onnx"), b"four").unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |app, _| app.looks_embed = Some(embed(Duration::ZERO)));
    looks_section(&view, cx);
    click(cx, "looks-on-toggle");
    frames(cx);
    to_the_end(&view, cx);
    // ready from here on only by the files on disk
    view.update(cx, |app, _| app.looks_embed = None);
    click(cx, "looks-remove-model");
    until(cx, "the folder went", |_| !dir.exists());
    until(cx, "offered again", |cx| {
        frames(cx);
        cx.update(|window, _| window.try_find("looks-download").is_some())
    });
}
