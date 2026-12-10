//! M32 Task 12: faults through the real window. Each test makes one fault happen under a window on a temp library
//! (the disk full, a read-only folder, a file that vanishes, a damaged sealed file, an I/O error, a flaky site) and
//! checks what the owner sees: a message in plain words, nothing lost or half-written (`tree_digest` before and
//! after, and the library still opens), no panic, and the window still answering afterwards.

use super::frames;
use crate::common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::{DownloadsView, status_line};
use mezzotint_app::qa::walk::{digest_diff, tree_digest};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::fsio::{Fault, Faults, Op};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_core::verify::Progress;
use mezzotint_fake_site::Fault as SiteFault;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The fake site on a runtime the test owns, and a library with one gallery of its own.
struct Site {
    server: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn site() -> Site {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("keep", 2)]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    Site {
        server: site,
        data,
        d,
        _rt: rt,
    }
}

fn open_downloads<'a>(cx: &'a mut TestAppContext, f: &Site) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    (view, cx)
}

fn engine(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<Downloads> {
    view.read_with(cx, |app, _| app.downloads.clone()).unwrap()
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<DownloadsView> {
    view.read_with(cx, |app, _| app.downloads_view.clone()).unwrap()
}

/// Pastes `address`, presses Download and waits for the engine to settle.
fn download(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, address: &str) {
    let input = screen(view, cx).read_with(cx, |v, _| v.input.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.set_value(address.to_string(), window, cx)));
    click(cx, "download-add");
    idle(view, cx);
}

fn idle(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let dl = engine(view, cx);
    assert!(dl.wait_idle(Duration::from_secs(20)), "{:?}", dl.snapshot());
    screen(view, cx).update(cx, DownloadsView::refresh);
    frames(cx);
}

fn lines(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    screen(view, cx).read_with(cx, |v, _| v.rows.iter().map(status_line).collect())
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

/// Everything the window draws now, as text.
fn drawn(cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// No `.tmp` or partial file left among the galleries.
fn nothing_half_written(data: &Path) {
    let mut todo = vec![data.join("images")];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            assert!(
                !name.contains(".tmp") && !name.to_ascii_lowercase().ends_with(".part"),
                "left behind: {}",
                p.display()
            );
            if p.is_dir() {
                todo.push(p);
            }
        }
    }
}

const K1: &str = super::crawl::K1;

fn no_env(_: &str) -> Option<String> {
    None
}

/// Words a message for the owner never holds: an OS error's code, a Rust type's debug shape, a path's insides.
const NOT_PLAIN: &[&str] = &[
    "os error", "Os {", "Error {", "kind:", "Kind(", "errno", "::", "Io(", "Some(", "\"}",
];

/// A message the owner reads: not empty, starts with a capital, no OS or debug words, no banned words (the copy
/// lint's list).
#[track_caller]
fn plain(what: &str, text: &str) {
    assert!(text.chars().next().is_some_and(char::is_uppercase), "{what}: {text:?}");
    plain_words(what, text);
}

/// `plain` for a line that starts with a file's name.
#[track_caller]
fn plain_words(what: &str, text: &str) {
    for w in NOT_PLAIN {
        assert!(!text.contains(w), "{what}: {w:?} in {text:?}");
    }
    for (w, _) in super::copy::BANNED {
        assert!(!super::copy::has_word(text, w), "{what}: banned {w:?} in {text:?}");
    }
}

/// The library opens after the fault, lists its galleries, every `gallery.json` parses and Verify finds nothing.
fn still_opens(data: &Path, key: Option<&str>) {
    nothing_half_written(data);
    let lib = OpenLibrary::open(data.to_path_buf(), &no_env, key.map(|k| Key::parse(k).unwrap())).unwrap();
    lib.sync().unwrap();
    assert_ne!(lib.galleries().unwrap().len(), 0);
    let damaged = lib.verify(&Progress::default()).unwrap().unwrap();
    assert!(damaged.is_empty(), "{damaged:?}");
}

/// The window still answers: it goes to Galleries and draws its cards.
fn still_usable(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    assert!(
        cx.update(|window, _| window.try_find(("gallery-card", 0usize)).is_some()),
        "cards drawn"
    );
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

fn open_library<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    data: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    // past the welcome, as an owner who has used it before
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(data.join("stillroom/prefs.json"), r#"{"welcomed":true}"#).unwrap();
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// The disk fills mid-download: the row says the disk is full, the library's own gallery is untouched, nothing
/// half-written is left, and once there is room Retry brings every picture.
#[gpui_kit::test]
fn full_disk_shows_banner_not_panic(cx: &mut TestAppContext) {
    let f = site();
    let (view, cx) = open_downloads(cx, &f);
    let before = tree_digest(&f.data.join("images/keep"), None);
    let faults = Faults::under(&f.data.join("images"));
    faults.add(&[Op::Open, Op::Write, Op::Link, Op::Rename], 2, None, Fault::Full);
    download(&view, cx, &f.server.url("/g/full-6-800-0"));
    assert!(faults.hits()[0] > 0, "the disk never filled");
    let line = lines(&view, cx).remove(0);
    assert!(line.contains("disk is full"), "{line}");
    plain("the row", &line);
    faults.clear();
    assert_eq!(
        digest_diff(&before, &tree_digest(&f.data.join("images/keep"), None)),
        Vec::<String>::new()
    );
    nothing_half_written(&f.data);
    click(cx, ("job-retry", 0usize));
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Done · 6 saved"]);
    still_usable(&view, cx);
    still_opens(&f.data, None);
}

/// The site drops, stalls and resets mid-picture: the download ends with what it could save and says how many
/// failed and why, nothing half-written is left, and Retry brings the rest once the site behaves.
#[gpui_kit::test]
fn network_drop_on_downloads_screen(cx: &mut TestAppContext) {
    let f = site();
    let (view, cx) = open_downloads(cx, &f);
    f.server.fault("/p/net-1-", SiteFault::Drop, None);
    f.server
        .fault("/p/net-2-", SiteFault::StallFor(Duration::from_millis(200)), Some(1));
    f.server.fault("/p/net-3-", SiteFault::ResetAfter(500), None);
    download(&view, cx, &f.server.url("/g/net-6-800-0"));
    let line = lines(&view, cx).remove(0);
    // how many didn't come, and why in plain words (M31 T5's reasons): the drop and the reset, not the one stall
    assert!(line.contains("2 cut off by the network"), "{line}");
    plain("the row", &line);
    nothing_half_written(&f.data);
    for p in ["/p/net-1-", "/p/net-2-", "/p/net-3-"] {
        assert!(
            f.server.hits().iter().any(|h| h.path_and_query.starts_with(p)),
            "{p} never asked for"
        );
    }
    // the site behaves again
    f.server.clear_faults();
    click(cx, ("job-retry", 0usize));
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Done · 6 saved"]);
    still_usable(&view, cx);
    still_opens(&f.data, None);
}

/// A gallery folder that can't be written (real permissions): tagging it says why in plain words, changes nothing,
/// and works once the folder is writable again. Skipped as root, which permissions don't stop.
#[cfg(unix)]
#[gpui_kit::test]
fn read_only_library_opens_read_only_or_refuses(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let dir = data.join("images/alpha");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(dir.join(".probe"), b"").is_ok() {
        std::fs::remove_file(dir.join(".probe")).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!("skipped: running as root, which a read-only folder doesn't stop");
        return;
    }
    let (view, cx) = open_library(cx, d.path(), &data, None);
    let before = tree_digest(&data, None);
    let tags = || mezzotint_core::edits::Edit::Tags(vec![("alpha".into(), vec!["holiday".into()])]);
    view.update(cx, |a, cx| a.apply_edit(tags(), cx));
    frames(cx);
    let said = toast(&view, cx).expect("a toast says it didn't work");
    assert!(said.starts_with("Couldn't"), "{said}");
    plain("the toast", &said);
    assert!(
        digest_diff(&before, &tree_digest(&data, None)).is_empty(),
        "a refused edit wrote"
    );
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    still_usable(&view, cx);
    view.update(cx, |a, cx| a.apply_edit(tags(), cx));
    frames(cx);
    assert!(
        !digest_diff(&before, &tree_digest(&data, None)).is_empty(),
        "tagged once writable"
    );
    still_opens(&data, None);
}

/// A picture removed between its listing and its thumbnail's read: its tile shows a stand-in, the rest draw, and
/// the library opens without it.
#[gpui_kit::test]
fn vanished_thumbnail_keeps_the_grid(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1)]);
    let (view, cx) = open_library(cx, d.path(), &data, None);
    let faults = Faults::under(&data.join("images/alpha"));
    faults.add(&[Op::Read], 0, Some(1), Fault::Vanish);
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    assert_eq!(faults.hits(), [1], "a picture vanished");
    for i in 0..3usize {
        assert!(cx.update(|w, _| w.try_find(("picture-tile", i)).is_some()), "tile {i}");
    }
    println!("VANISH {}", drawn(cx));
    still_usable(&view, cx);
    still_opens(&data, None);
}

/// A sealed picture damaged on disk: the viewer says it didn't open in plain words, Verify lists it, nothing else
/// changes, and the window goes on.
#[gpui_kit::test]
fn sealed_damage_shows_error_screen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open_library(cx, d.path(), &data, Some(K1));
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let alpha = grid.read_with(cx, |g, _| {
        g.list.iter().find(|g| g.title == "alpha").unwrap().name.clone()
    });
    let folder = data.join("images").join(&alpha);
    let mut pics: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    pics.sort();
    let mut bytes = std::fs::read(&pics[0]).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&pics[0], bytes).unwrap();
    let before = tree_digest(&data, Some(&Key::parse(K1).unwrap()));

    view.update(cx, |a, cx| a.go(Screen::Gallery(alpha.clone()), cx));
    frames(cx);
    let pictures = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    let damaged = pictures.read_with(cx, |p, _| {
        p.shown
            .iter()
            .position(|&i| folder.join(&p.items[i].1.file) == pics[0])
            .unwrap()
    });
    cx.update(|w, cx| w.click(("picture-tile", damaged), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "the viewer opened");
    for _ in 0..10 {
        cx.background_executor.advance_clock(Duration::from_millis(100));
        frames(cx);
    }
    assert!(cx.debug_bounds("viewer-problem").is_some(), "drawn as didn't open");
    let viewer = view.read_with(cx, |a, _| a.viewer.clone()).unwrap();
    let problem = viewer.read_with(cx, |v, _| v.problem().cloned()).expect("a problem");
    // as the viewer draws it
    let line = format!("This picture didn't open: {problem}");
    assert!(line.contains("damaged"), "{line}");
    plain("the viewer", &line);
    cx.simulate_keystrokes("escape");
    frames(cx);

    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(3200.)));
    view.update(cx, |a, cx| {
        a.set_settings_category(mezzotint_app::settings::Category::Security, cx);
        a.go(Screen::Settings, cx);
    });
    frames(cx);
    click(cx, "verify-run");
    let text = drawn(cx);
    assert!(cx.update(|w, _| w.try_find("verify-row-0").is_some()), "listed: {text}");
    for l in text.lines().filter(|l| l.contains(".png")) {
        plain_words("Verify's row", l);
    }
    assert!(
        digest_diff(&before, &tree_digest(&data, Some(&Key::parse(K1).unwrap()))).is_empty(),
        "opening a damaged file changed the library"
    );
    still_usable(&view, cx);
}

/// Each picture read's wait in `slow_disk_keeps_frames_under_budget`.
const SLOW_READ: Duration = Duration::from_millis(250);

/// A slow disk slows the reads, never the frames: a frame of the gallery draws in less than one read takes while
/// every picture read waits.
#[gpui_kit::test]
fn slow_disk_keeps_frames_under_budget(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 6)]);
    let (view, cx) = open_library(cx, d.path(), &data, None);
    let faults = Faults::under(&data.join("images"));
    faults.add(&[Op::Read], 0, None, Fault::Slow(SLOW_READ));
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    let mut worst = Duration::ZERO;
    for _ in 0..6 {
        let t = std::time::Instant::now();
        cx.update(gpui_kit::test::TestWindowExt::render_frame);
        worst = worst.max(t.elapsed());
        cx.run_until_parked();
    }
    assert!(faults.hits()[0] > 0, "the reads went through the slow disk");
    // the frame itself reads nothing: one read on the UI thread would take the whole SLOW_READ. The budget is that
    // read, not a frame's 16 ms: a loaded machine (the full suite) stretches a frame past 30 ms with no read at all
    assert!(worst < SLOW_READ, "a frame took {worst:?}");
    faults.clear();
    still_usable(&view, cx);
}

/// A backup to a drive that fills: Settings says the disk is full in plain words, the library is untouched, no
/// `.part` file is left on the drive, and once there is room the backup finishes.
#[gpui_kit::test]
fn backup_to_full_drive(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1)]);
    let dest = d.path().join("drive");
    std::fs::create_dir(&dest).unwrap();
    let (view, cx) = open_library(cx, d.path(), &data, None);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(3200.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-backup");
    click(cx, "backup-choose");
    let to = dest.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![to]));
    frames(cx);
    let before = tree_digest(&data, None);
    let faults = Faults::under(&dest);
    faults.add(&[Op::Open, Op::Write], 3, None, Fault::Full);
    click(cx, "backup-run");
    assert!(faults.hits()[0] > 0, "the drive never filled");
    let b = view.read_with(cx, |a, _| a.prefs.backup.clone());
    assert!(!b.last_ok, "{b:?}");
    let text = drawn(cx);
    let line = text
        .lines()
        .find(|l| l.contains("disk is full"))
        .unwrap_or_else(|| panic!("no message: {text}"))
        .to_string();
    plain("Backup's line", &line);
    // the first backup gives the library its id (`backup::library_id_made`), by design
    let diff: Vec<String> = digest_diff(&before, &tree_digest(&data, None))
        .into_iter()
        .filter(|l| l != "+ stillroom/library-id.json")
        .collect();
    assert!(diff.is_empty(), "{diff:#?}");
    let mut todo = vec![dest.clone()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            assert!(!e.file_name().to_string_lossy().ends_with(".part"), "{:?}", e.path());
            if e.path().is_dir() {
                todo.push(e.path());
            }
        }
    }
    faults.clear();
    click(cx, "backup-run");
    assert!(view.read_with(cx, |a, _| a.prefs.backup.last_ok));
    still_usable(&view, cx);
    still_opens(&data, None);
}

/// An import that hits an I/O error part-way: the owner reads why in plain words, no half gallery is left, and the
/// library opens as it was.
#[gpui_kit::test]
fn import_io_error(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let src = d.path().join("src");
    std::fs::create_dir_all(src.join("Trip")).unwrap();
    for i in 0..3u8 {
        let img = image::RgbImage::from_pixel(8, 6, image::Rgb([i * 40, 90, 200]));
        img.save(src.join(format!("Trip/{i}.png"))).unwrap();
    }
    let (view, cx) = open_library(cx, d.path(), &data, None);
    let before = tree_digest(&data, None);
    cx.update(|w, cx| w.dispatch_action(Box::new(mezzotint_app::actions::ImportFolder), cx));
    frames(cx);
    click(cx, "import-choose");
    let from = src.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![from]));
    frames(cx);
    let faults = Faults::under(&data.join("images"));
    faults.add(&[Op::Write], 1, None, Fault::Io);
    click(cx, "import-start");
    assert!(faults.hits()[0] > 0, "the import never wrote");
    faults.clear();
    let said = toast(&view, cx).unwrap_or_else(|| drawn(cx));
    println!("IMPORT {said}");
    plain("the import", said.lines().next().unwrap());
    let diff = digest_diff(&before, &tree_digest(&data, None));
    assert!(diff.is_empty(), "a half import was left: {diff:#?}");
    still_usable(&view, cx);
    still_opens(&data, None);
}

/// An export onto a drive that fails: the row says why in plain words, no `.part` is left, the library is as it was.
#[gpui_kit::test]
fn export_io_error(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let (view, cx) = open_library(cx, d.path(), &data, None);
    let before = tree_digest(&data, None);
    click(cx, "select");
    click(cx, "select-all");
    assert!(crate::common::bulk_more(cx, "Export…"));
    frames(cx);
    let faults = Faults::under(&out);
    faults.add(&[Op::Open, Op::Write], 1, None, Fault::Io);
    click(cx, "export-choose");
    let to = out.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![to]));
    frames(cx);
    assert!(faults.hits()[0] > 0, "the export never wrote");
    let rows = view.read_with(cx, |a, cx| a.export.as_ref().unwrap().read(cx).rows.clone());
    let failed: Vec<String> = rows
        .iter()
        .filter_map(|r| match r {
            mezzotint_app::export_view::RowState::Failed(m) => Some(m.clone()),
            _ => None,
        })
        .collect();
    assert!(!failed.is_empty(), "{rows:?}");
    for m in &failed {
        plain("the export row", &format!("Couldn't export: {m}"));
    }
    faults.clear();
    for e in std::fs::read_dir(&out).unwrap().flatten() {
        assert!(!e.file_name().to_string_lossy().ends_with(".part"), "{:?}", e.path());
    }
    assert_eq!(digest_diff(&before, &tree_digest(&data, None)), Vec::<String>::new());
    click(cx, "export-close");
    still_usable(&view, cx);
    still_opens(&data, None);
}
