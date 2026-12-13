//! A sidebar that grows with use (M46 decision 8, ADR 0040): a new empty library starts with the rows a newcomer
//! needs and opens on Home; Overview, Sites, Duplicates, Trash, Rules and Plugins join once there is something on
//! their screen or their screen was visited, and stay. A library made before (a `prefs.json` without `grown`, or
//! galleries already there) shows every row, as before.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::customise::{ALWAYS, SECTIONS, SidebarPrefs, StartScreen};
use mezzotint_core::edits::Edit;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// The rows that grow: every section but the ones always shown (Plugins only with the plugin host).
fn growing() -> Vec<&'static str> {
    SECTIONS
        .iter()
        .copied()
        .filter(|id| !ALWAYS.contains(id))
        .filter(|id| cfg!(feature = "plugins") || *id != "nav.plugins")
        .collect()
}

/// A section id's row on screen (`nav.trash` is drawn as `nav-trash`); the lists have no row id of their own.
fn row(id: &str) -> Option<String> {
    id.strip_prefix("nav.").map(|r| format!("nav-{r}"))
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn has(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_string();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn write_prefs(data: &Path, prefs: &Value) {
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(data.join("mezzotint/prefs.json"), prefs.to_string()).unwrap();
}

fn saved(data: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(data.join("mezzotint/prefs.json")).ok()?).ok()
}

/// Waits until `prefs.json` reads as `done` wants (saves are off the UI thread).
fn wait_saved(data: &Path, cx: &mut VisualTestContext, done: impl Fn(&Value) -> bool) {
    for _ in 0..200 {
        cx.run_until_parked();
        if saved(data).is_some_and(|v| done(&v)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("prefs.json never reached the state: {:?}", saved(data));
}

/// Waits until `done` holds of the app (the growth probes run off the UI thread).
fn until(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, what: &str, done: impl Fn(&MezzotintApp) -> bool) {
    for _ in 0..200 {
        frames(cx);
        if view.read_with(cx, |a, _| done(a)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never: {what}");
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
    view.update(cx, |a, _| a.prefs.welcomed = true);
    // tall, so every row the sidebar draws is on screen to find
    cx.simulate_resize(size(px(1280.), px(2000.)));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    until(&view, cx, "synced", |a| !a.busy);
    (view, cx)
}

/// Opens the same library again from disk, as a restart does.
fn reopen(view: &Entity<MezzotintApp>, data: &Path, cx: &mut VisualTestContext) {
    // a save in flight lands first
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(100));
    cx.run_until_parked();
    view.update(cx, |app, cx| app.open(data.to_path_buf(), cx));
    frames(cx);
    until(view, cx, "reopened", |a| a.library.is_some() && !a.busy);
}

fn grown(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    view.read_with(cx, |a, _| a.prefs.sidebar.grown.clone())
}

fn assert_every_row(cx: &mut VisualTestContext) {
    for id in SECTIONS
        .iter()
        .filter(|id| cfg!(feature = "plugins") || **id != "nav.plugins")
    {
        if let Some(r) = row(id) {
            assert!(has(cx, &r), "{r} drawn");
        }
    }
    assert!(has(cx, "nav-galleries"), "and Galleries");
}

#[test]
fn growing_table() {
    let mut s = SidebarPrefs::default();
    assert!(SECTIONS.iter().all(|id| s.shows(id)), "None shows every row");
    assert!(!s.grow("nav.trash"), "a sidebar that doesn't grow never changes");
    assert_eq!(s.grown, None);
    s.grown = Some(Vec::new());
    for id in ALWAYS {
        assert!(s.shows(id), "{id} always");
        assert!(!s.grow(id), "{id} never needs to grow");
    }
    for id in growing() {
        assert!(!s.shows(id), "{id} not yet");
    }
    assert!(s.grow("nav.trash"));
    assert!(!s.grow("nav.trash"), "once");
    assert!(s.shows("nav.trash"));
    s.hidden.push("nav.trash".into());
    assert!(!s.shows("nav.trash"), "the owner's hide wins over grown");
    assert_eq!(mezzotint_app::customise::row_of_anchor("nav-trash"), Some("nav.trash"));
    assert_eq!(
        mezzotint_app::customise::row_of_anchor("nav-help"),
        None,
        "not a section"
    );
    assert_eq!(mezzotint_app::customise::row_of_anchor("select"), None);
}

/// A `prefs.json` from before M46 (no `grown`) shows every row, on an empty library too.
#[gpui_kit::test]
fn old_prefs_show_every_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    write_prefs(&data, &json!({ "welcomed": true, "sidebar": { "widthRem": 14.5 } }));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(grown(&view, cx), None);
    assert_every_row(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.start_screen.clone()),
        StartScreen::Galleries
    );
    assert!(saved(&data).unwrap()["sidebar"].get("grown").is_none(), "nothing added");
}

/// A library with galleries and no `prefs.json` (the fixtures, a library made by an earlier version that never saved
/// a setting) isn't a new one: every row.
#[gpui_kit::test]
fn fixture_library_shows_every_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(grown(&view, cx), None);
    assert_every_row(cx);
}

/// A new empty library: the short sidebar, and Home as its start screen from now on (Galleries' empty state shows
/// while there is nothing for Home), both saved.
#[gpui_kit::test]
fn new_empty_library_starts_short_and_on_home(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(grown(&view, cx), Some(Vec::new()));
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.start_screen.clone()),
        StartScreen::Home
    );
    for r in [
        "nav-galleries",
        "nav-home",
        "nav-starred",
        "nav-downloads",
        "nav-import",
    ] {
        assert!(has(cx, r), "{r} drawn");
    }
    for id in growing() {
        assert!(!has(cx, &row(id).unwrap()), "{id} not yet");
    }
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    wait_saved(&data, cx, |p| {
        p["sidebar"]["grown"] == json!([]) && p["startScreen"] == json!({ "kind": "home" })
    });
    // opened again it is no longer new (it has a prefs.json), and stays short
    reopen(&view, &data, cx);
    assert_eq!(grown(&view, cx), Some(Vec::new()));
    assert!(!has(cx, "nav-trash"));
}

/// The first set-aside grows Trash; it stays after the Trash empties, and after a reopen.
#[gpui_kit::test]
fn trash_grows_with_first_set_aside_and_stays(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    write_prefs(&data, &json!({ "welcomed": true, "sidebar": { "grown": [] } }));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert!(!has(cx, "nav-trash"), "nothing in the Trash yet");
    view.update(cx, |a, cx| a.apply_edit(Edit::TrashGalleries(vec!["beta".into()]), cx));
    until(&view, cx, "Trash grew", |a| a.prefs.sidebar.shows("nav.trash"));
    assert!(has(cx, "nav-trash"));
    // the Trash empties (the set-aside undone): the row stays
    view.update(cx, MezzotintApp::undo_last);
    until(&view, cx, "undone", |a| !a.undo.busy);
    frames(cx);
    assert!(has(cx, "nav-trash"), "stays");
    wait_saved(&data, cx, |p| {
        p["sidebar"]["grown"]
            .as_array()
            .is_some_and(|g| g.contains(&json!("nav.trash")))
    });
    reopen(&view, &data, cx);
    assert!(has(cx, "nav-trash"), "and after a reopen");
}

/// Something already in the Trash at open grows its row.
#[gpui_kit::test]
fn trash_at_open_grows(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.apply_edit(Edit::TrashGalleries(vec!["alpha".into()]), cx));
    until(&view, cx, "set aside", |a| !a.undo.busy);
    // a growing sidebar with nothing grown, then opened again: the Trash's entry grows it
    view.update(cx, |a, cx| {
        let mut s = a.prefs.sidebar.clone();
        s.grown = Some(Vec::new());
        a.set_sidebar(s, cx);
    });
    reopen(&view, &data, cx);
    until(&view, cx, "Trash grew at open", |a| a.prefs.sidebar.shows("nav.trash"));
}

/// The first gallery grows Overview.
#[gpui_kit::test]
fn overview_grows_with_first_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert!(!has(cx, "nav-overview"));
    // a gallery arrives (as an import or a download writes one), and the grid lists again
    library(d.path(), None, &[("alpha", 1)]);
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    lib.sync().unwrap();
    view.update(cx, |a, cx| {
        a.galleries_added("Import", vec!["alpha".into()], "Imported".into(), cx);
    });
    until(&view, cx, "Overview grew", |a| a.prefs.sidebar.shows("nav.overview"));
    assert!(has(cx, "nav-overview"));
}

/// A pasted picture that makes the first gallery grows Overview too, as an import does.
#[gpui_kit::test]
fn overview_grows_with_first_pasted_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert!(!has(cx, "nav-overview"));
    let img = image::RgbImage::from_pixel(6, 6, image::Rgb([10, 90, 200]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let picture = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, png.into_inner());
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&picture));
    view.update_in(cx, MezzotintApp::paste_in);
    until(&view, cx, "Overview grew", |a| a.prefs.sidebar.shows("nav.overview"));
}

/// The first row on Downloads grows Sites (a download that fails is a row too).
#[gpui_kit::test]
fn sites_grows_with_first_download(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    until(&view, cx, "the engine started", |a| a.downloads.is_some());
    assert!(!has(cx, "nav-sites"));
    // the loopback, refused by the private-network guard: a row, and no request leaves the machine
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    dl.add(&["http://127.0.0.1:9/gallery/1".to_string()]);
    assert!(dl.wait_idle(Duration::from_secs(10)));
    let screen = view.read_with(cx, |a, _| a.downloads_view.clone()).unwrap();
    screen.update(cx, mezzotint_app::downloads::DownloadsView::refresh);
    until(&view, cx, "Sites grew", |a| a.prefs.sidebar.shows("nav.sites"));
    assert!(has(cx, "nav-sites"));
}

/// A rule grows Rules; an installed plugin grows Plugins (seen at the next open: plugins are installed on their own
/// screen, which grows it too).
#[gpui_kit::test]
fn rules_and_plugins_grow(cx: &mut TestAppContext) {
    use mezzotint_core::rules::{Rule, When};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert!(!has(cx, "nav-rules"));
    let rule = Rule {
        id: "ruleaaaa".into(),
        name: "Rule".into(),
        on: true,
        when: vec![When::Added],
        matches: String::new(),
        match_all: true,
        actions: Vec::new(),
        created: 1,
    };
    view.update(cx, |a, cx| a.change_rules("Rules".into(), vec![rule], cx));
    frames(cx);
    assert!(has(cx, "nav-rules"), "a rule grows its row");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Galleries,
        "not by a visit"
    );
    #[cfg(feature = "plugins")]
    {
        assert!(!has(cx, "nav-plugins"));
        view.update(cx, |app, _| {
            let host = app.plugin_host().unwrap();
            let bytes = std::fs::read(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../mezzotint-plugins/tests/fixtures/sample.wasm"),
            )
            .unwrap();
            mezzotint_app::plugins::grants::install(host.runtime(), bytes)
                .unwrap()
                .commit(host.library(), &std::collections::BTreeSet::new(), false)
                .unwrap();
        });
        reopen(&view, &data, cx);
        until(&view, cx, "Plugins grew", |a| a.prefs.sidebar.shows("nav.plugins"));
        assert!(has(cx, "nav-plugins"));
    }
}

/// A near-copy pair grows Duplicates, asked at open; with none it stays out.
#[gpui_kit::test]
fn duplicates_grows_when_a_pair_exists(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let paint = |_: usize, _: [u8; 3]| {
        image::RgbImage::from_fn(32, 24, |x, y| {
            image::Rgb([u8::try_from(x * 8).unwrap(), u8::try_from(y * 10).unwrap(), 90])
        })
    };
    // the same picture in two galleries: a pair
    let data = library_painted(&d.path().join("pair"), None, &[("alpha", 1), ("beta", 1)], &paint);
    write_prefs(&data, &json!({ "welcomed": true, "sidebar": { "grown": [] } }));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    until(&view, cx, "Duplicates grew", |a| {
        a.prefs.sidebar.shows("nav.duplicates")
    });
    assert!(has(cx, "nav-duplicates"));
    assert!(has(cx, "nav-overview"), "and Overview, with galleries there");

    // two different pictures: no pair, no row
    let other = library(&d.path().join("none"), None, &[("gamma", 1)]);
    write_prefs(&other, &json!({ "welcomed": true, "sidebar": { "grown": [] } }));
    reopen(&view, &other, cx);
    until(&view, cx, "Overview grew", |a| a.prefs.sidebar.shows("nav.overview"));
    // the probe has landed (Overview came with it): Duplicates didn't
    frames(cx);
    assert!(!view.read_with(cx, |a, _| a.prefs.sidebar.shows("nav.duplicates")));
    assert!(!has(cx, "nav-duplicates"));
}

/// A screen opened from the palette (any route but its row) grows its row.
#[gpui_kit::test]
fn visiting_by_palette_grows_the_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert!(!has(cx, "nav-duplicates"));
    let k = if cfg!(target_os = "macos") { "cmd-k" } else { "ctrl-k" };
    cx.simulate_keystrokes(k);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.palette.is_some()), "the palette opened");
    cx.simulate_input("duplicates");
    frames(cx);
    cx.simulate_keystrokes("enter");
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Duplicates);
    assert!(has(cx, "nav-duplicates"), "its row is there now");
    // and stays when the owner goes elsewhere
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    assert!(has(cx, "nav-duplicates"));
    wait_saved(&data, cx, |p| {
        p["sidebar"]["grown"]
            .as_array()
            .is_some_and(|g| g.contains(&json!("nav.duplicates")))
    });
}

/// Settings › Customise: a row not grown reads off; turning it on pins it (grown, not hidden).
#[gpui_kit::test]
fn customise_switch_pins_an_ungrown_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    cx.simulate_resize(size(px(1280.), px(8000.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-customise");
    let checked = |cx: &mut VisualTestContext| cx.update(|window, _| window.find("sb-show-nav.rules").checked());
    assert_eq!(checked(cx), Some(false), "not grown reads off");
    assert_eq!(
        cx.update(|window, _| window.find("sb-show-nav.starred").checked()),
        Some(true),
        "an always row reads on"
    );
    click(cx, "sb-show-nav.rules");
    assert_eq!(checked(cx), Some(true));
    assert!(has(cx, "nav-rules"), "pinned");
    let side = view.read_with(cx, |a, _| a.prefs.sidebar.clone());
    assert_eq!(side.grown, Some(vec!["nav.rules".to_string()]));
    assert_eq!(side.hidden, Vec::<String>::new());
    // off hides it, on brings it back
    click(cx, "sb-show-nav.rules");
    assert!(!has(cx, "nav-rules"));
    click(cx, "sb-show-nav.rules");
    assert!(has(cx, "nav-rules"));
    assert!(view.read_with(cx, |a, _| a.prefs.sidebar.hidden.is_empty()));
}

/// A Show me ring or a tour's step on a row not grown draws it for that span, and saves nothing.
#[gpui_kit::test]
fn tour_step_draws_ungrown_row_without_saving(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    wait_saved(&data, cx, |p| p["sidebar"]["grown"] == json!([]));
    assert!(!has(cx, "nav-trash"));
    view.update(cx, |app, cx| {
        app.show(mezzotint_app::showme::Place::Galleries, "nav-trash", cx);
    });
    frames(cx);
    assert!(has(cx, "nav-trash"), "drawn for the ring");
    cx.executor()
        .advance_clock(mezzotint_app::showme::RING_FOR + Duration::from_secs(1));
    frames(cx);
    assert!(!has(cx, "nav-trash"), "gone with the ring");

    // the Downloading tour's last step is on Sites: drawn for it, and the tour's visit grows nothing
    let start = mezzotint_app::actions::StartTour { id: "download".into() };
    cx.update(|window, cx| window.dispatch_action(Box::new(start), cx));
    frames(cx);
    let last = view.read_with(cx, |a, _| a.tour.as_ref().unwrap().steps.len() - 1);
    for _ in 0..last {
        view.update(cx, MezzotintApp::tour_next);
        frames(cx);
    }
    assert_eq!(
        view.read_with(cx, |a, _| a.tour.as_ref().map(|t| t.steps[t.at].anchor)),
        Some("nav-sites")
    );
    assert!(has(cx, "nav-sites"), "drawn for the step");
    view.update(cx, |app, cx| app.end_tour(true, cx));
    frames(cx);
    assert!(!has(cx, "nav-sites"), "gone after the tour");
    assert_eq!(grown(&view, cx), Some(Vec::new()), "nothing grew");
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(saved(&data).unwrap()["sidebar"]["grown"], json!([]), "nothing saved");
}

/// `grown` survives a save and a reload, and a newer version's sidebar key is kept beside it.
#[test]
fn grown_survives_save_and_unknown_keys() {
    use mezzotint_app::prefs::Prefs;
    use mezzotint_core::library::OpenLibrary;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    write_prefs(&data, &json!({ "sidebar": { "grown": ["nav.trash"], "future": 1 } }));
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let (mut p, found) = Prefs::load_noting(&lib);
    assert!(found);
    assert_eq!(p.sidebar.grown, Some(vec!["nav.trash".to_string()]));
    assert!(p.sidebar.grow("nav.rules"));
    p.save(&lib).unwrap();
    let v = saved(&data).unwrap();
    assert_eq!(v["sidebar"]["grown"], json!(["nav.trash", "nav.rules"]));
    assert_eq!(v["sidebar"]["future"], 1, "a newer version's key kept");
    assert_eq!(Prefs::load(&lib).sidebar.grown, p.sidebar.grown);
    // a grown that isn't a list of names is no grown (every row), and costs nothing else
    write_prefs(&data, &json!({ "sidebar": { "grown": 5, "hidden": ["nav.trash"] } }));
    let p = Prefs::load(&lib);
    assert_eq!(p.sidebar.grown, None);
    assert_eq!(p.sidebar.hidden, ["nav.trash"]);
    // and no prefs.json at all is noted
    std::fs::remove_file(data.join("mezzotint/prefs.json")).unwrap();
    assert!(!Prefs::load_noting(&lib).1);
}

/// A probe asked while one runs never stops it (a stopped hash keeps nothing, so a stream of downloads would hash
/// from scratch for ever): it is noted, and runs once more when the first lands.
#[gpui_kit::test]
fn a_second_probe_waits_for_the_first(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    write_prefs(&data, &json!({ "welcomed": true, "sidebar": { "grown": [] } }));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    until(&view, cx, "the open's probe landed", |a| {
        let (running, again, landed) = a.growth_probing();
        !running && !again && landed > 0
    });
    let landed = view.read_with(cx, |a, _| a.growth_probing().2);
    view.update(cx, |a, cx| {
        a.probe_growth(cx);
        assert_eq!(a.growth_probing(), (true, false, landed), "one runs");
        a.probe_growth(cx);
        assert_eq!(
            a.growth_probing(),
            (true, true, landed),
            "the second waits, the first runs on"
        );
    });
    until(&view, cx, "both ran, one after the other", |a| {
        a.growth_probing() == (false, false, landed + 2)
    });
}

/// No probe under quick-hide's cover: one asked there runs when the cover comes down.
#[gpui_kit::test]
fn no_probe_under_the_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(&data, &json!({ "welcomed": true, "sidebar": { "grown": [] } }));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    until(&view, cx, "the open's probe landed", |a| {
        let (running, _, landed) = a.growth_probing();
        !running && landed > 0
    });
    let landed = view.read_with(cx, |a, _| a.growth_probing().2);
    view.update(cx, MezzotintApp::toggle_hidden);
    view.update(cx, MezzotintApp::probe_growth);
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.growth_probing()),
        (false, true, landed),
        "asked, not run"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    until(&view, cx, "ran once the cover came down", |a| {
        a.growth_probing() == (false, false, landed + 1)
    });
}

/// A library whose only galleries are hidden isn't a new one, though the usual view lists none.
#[gpui_kit::test]
fn hidden_galleries_arent_a_new_library(cx: &mut TestAppContext) {
    use mezzotint_core::library::OpenLibrary;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    {
        let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
        lib.sync().unwrap();
        lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), 0).unwrap();
        assert!(lib.galleries().unwrap().is_empty(), "the usual view lists none");
    }
    assert!(!data.join("mezzotint/prefs.json").exists(), "no prefs.json");
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(grown(&view, cx), None, "every row");
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.start_screen.clone()),
        StartScreen::Galleries
    );
}
