//! The Downloads screen's Sites section and the box's "Find its galleries" for any listing, against a real engine on
//! a temp library and the fake site answering as one family's software (`start_as`): the three sources listed, a
//! switch saving the off set, a family assigned to a site, a broken file's banner going on Reload, a Test reading
//! pages only, a listing's galleries waiting in the arrivals panel for Download, and "Watch this page".
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::{DownloadsView, NONE_FOUND};
use mezzotint_app::sites::{NO_DEFINITION, SitesSection};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::net::PACE_PER_MILLE;
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::download::sites::def::Source;
use mezzotint_core::download::watch::WatchKind;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Family, Site, start_as};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const MINE: &str = r#"format = 1
id = "mine"
name = "My site"
kind = "site"
hosts = ["example.org"]
paths = ['^/album/(?<album>\d+)$']

[list]
url = "{origin}/album/{album}?page={page}"
css = "a.photo"
full = ["href"]
"#;

struct Fixture {
    site: Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn fixture(f: Family) -> Fixture {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    // the family servers ask for `Crawl-delay: 1`: kept, at a tenth, so a test doesn't wait out a second a page
    PACE_PER_MILLE.store(100, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start_as("127.0.0.1", f));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "skipSimilar": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    Fixture { site, data, d, _rt: rt }
}

fn own(f: &Fixture) -> PathBuf {
    f.data.join("mezzotint")
}

fn put_definition(f: &Fixture, name: &str, text: &str) {
    let dir = own(f).join("sites");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), text).unwrap();
}

fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    // tall enough that the section's rows are on screen without scrolling it
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2400.)));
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

fn section(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<SitesSection> {
    screen(view, cx).read_with(cx, |v, _| v.sites.clone())
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frame(cx);
}

fn shown(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

/// The Sites screen, from its sidebar row, its list read.
fn open_section(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<SitesSection> {
    // the row's action (a new empty library's sidebar grows Sites only with a download's row, M46)
    cx.update(|window, cx| assert!(mezzotint_app::actions::run("app.go_sites", window, cx)));
    frame(cx);
    let s = section(view, cx);
    assert!(s.read_with(cx, |s, _| s.view.is_some()), "the list was read");
    s
}

/// The row index of definition `id`.
fn row_of(s: &Entity<SitesSection>, cx: &mut VisualTestContext, id: &str) -> usize {
    let id = id.to_string();
    s.read_with(cx, |s, _| {
        s.view.as_ref().unwrap().defs.iter().position(|d| d.id == id).unwrap()
    })
}

fn type_into(cx: &mut VisualTestContext, input: &Entity<gpui_kit::component::input::InputState>, text: &str) {
    let text = text.to_string();
    input.update_in(cx, |s, window, cx| s.set_value(text, window, cx));
    frame(cx);
}

fn idle(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let engine = dl(view, cx);
    assert!(engine.wait_idle(Duration::from_secs(30)), "{:?}", engine.snapshot());
    frame(cx);
}

/// A debug selector made at run time (the lookup wants a `'static` name).
fn selector(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

fn hits(site: &Site, prefix: &str) -> Vec<String> {
    site.hits()
        .into_iter()
        .map(|h| h.path_and_query)
        .filter(|p| p.starts_with(prefix))
        .collect()
}

#[gpui_kit::test]
fn sites_lists_both_sources(cx: &mut TestAppContext) {
    let f = fixture(Family::WordPress);
    put_definition(&f, "mine.toml", MINE);
    let (view, cx) = open(cx, &f);
    assert!(
        !shown(cx, "sites-section"),
        "Sites has its own screen, not a section of Downloads"
    );
    let s = open_section(&view, cx);
    let defs = s.read_with(cx, |s, _| s.view.clone().unwrap().defs);
    for tag in ["Built in", "Your file"] {
        assert!(
            defs.iter().any(|d| mezzotint_app::sites::source_tag(&d.source) == tag),
            "{tag}: {defs:?} {:?}",
            s.read_with(cx, |s, _| s.view.clone().unwrap().errors)
        );
    }
    let mine = row_of(&s, cx, "mine");
    assert!(matches!(defs[mine].source, Source::User(_)));
    assert!(shown(cx, ("site-on", mine)));
    assert!(cx.debug_bounds(selector(format!("site-tag-{mine}"))).is_some());
    // a family says it reads any site running it; the generic listing is never offered for a site
    let wordpress = row_of(&s, cx, "wordpress");
    assert!(shown(cx, ("site-assign", wordpress)));
    let listing = row_of(&s, cx, "listing");
    assert!(!shown(cx, ("site-assign", listing)));
    assert!(!shown(cx, ("site-assign", mine)), "a site definition names its hosts");
}

#[gpui_kit::test]
fn switch_saves_off_set(cx: &mut TestAppContext) {
    let f = fixture(Family::Piwigo);
    // another prefs key, which the switch must keep
    std::fs::create_dir_all(own(&f)).unwrap();
    std::fs::write(own(&f).join("prefs.json"), r#"{"galleryPattern":"/g/{id}"}"#).unwrap();
    let (view, cx) = open(cx, &f);
    let s = open_section(&view, cx);
    let i = row_of(&s, cx, "piwigo");
    click(cx, ("site-on", i));
    let prefs = || {
        let text = std::fs::read_to_string(own(&f).join("prefs.json")).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let p = prefs();
    assert_eq!(p.pointer("/siteDefinitions/off"), Some(&json!(["piwigo"])), "{p}");
    assert_eq!(p.get("galleryPattern"), Some(&json!("/g/{id}")), "{p}");
    assert!(s.read_with(cx, |s, _| !s.view.as_ref().unwrap().defs[i].on));
    // the album downloads with the page reader now: no probe, no API page
    let engine = dl(&view, cx);
    let id = engine
        .add(&[f.site.url("/index.php?/category/5")])
        .remove(0)
        .unwrap()
        .id;
    idle(&view, cx);
    assert_eq!(engine.job(&id).unwrap().definition, None);
    assert_eq!(hits(&f.site, "/ws.php"), Vec::<String>::new());
    // and back on
    click(cx, ("site-on", i));
    assert_eq!(prefs().pointer("/siteDefinitions/off"), Some(&json!([])));
}

#[gpui_kit::test]
fn assign_family_to_site(cx: &mut TestAppContext) {
    let f = fixture(Family::WordPress);
    let (view, cx) = open(cx, &f);
    let s = open_section(&view, cx);
    let i = row_of(&s, cx, "wordpress");
    click(cx, ("site-assign", i));
    let host = s.read_with(cx, |s, _| s.host.clone());
    type_into(cx, &host, &format!("127.0.0.1:{}", f.site.port));
    click(cx, "site-assign-save");
    let assigned = s.read_with(cx, |s, _| s.view.as_ref().unwrap().defs[i].assigned.clone());
    assert_eq!(assigned, ["127.0.0.1"]);
    assert!(cx.debug_bounds(selector(format!("site-summary-{i}"))).is_some());
    let engine = dl(&view, cx);
    let id = engine.add(&[f.site.url("/2024/05/a-day-out/")]).remove(0).unwrap().id;
    idle(&view, cx);
    let job = engine.job(&id).unwrap();
    assert_eq!(job.definition.as_deref(), Some("wordpress"), "{job:?}");
    assert_ne!(hits(&f.site, "/wp-json/wp/v2/media"), Vec::<String>::new());
    // its × takes it off the site again
    click(cx, gpui_kit::SharedString::from(format!("site-unassign-{i}-0")));
    assert!(s.read_with(cx, |s, _| s.view.as_ref().unwrap().defs[i].assigned.is_empty()));
}

#[gpui_kit::test]
fn bad_file_banner(cx: &mut TestAppContext) {
    let f = fixture(Family::WordPress);
    put_definition(&f, "mine.toml", "format = 1\nid = \"mine\"\nname = \n");
    let (view, cx) = open(cx, &f);
    let s = open_section(&view, cx);
    assert!(
        cx.debug_bounds("site-error-0").is_some(),
        "the broken file's banner shows"
    );
    let errors = s.read_with(cx, |s, _| s.view.as_ref().unwrap().errors.clone());
    assert!(errors[0].to_string().starts_with("mine.toml"), "{errors:?}");
    assert!(!s.read_with(cx, |s, _| s.view.as_ref().unwrap().defs.iter().any(|d| d.id == "mine")));
    put_definition(&f, "mine.toml", MINE);
    click(cx, "sites-reload");
    assert!(cx.debug_bounds("site-error-0").is_none(), "the banner went");
    let mine = row_of(&s, cx, "mine");
    assert!(shown(cx, ("site-on", mine)), "the row appears");
}

#[gpui_kit::test]
fn test_button_line(cx: &mut TestAppContext) {
    let f = fixture(Family::Piwigo);
    let (view, cx) = open(cx, &f);
    let s = open_section(&view, cx);
    let address = s.read_with(cx, |s, _| s.address.clone());
    type_into(cx, &address, &f.site.url("/index.php?/category/5"));
    click(cx, "site-test");
    let line = s.read_with(cx, |s, _| s.test_line.clone()).unwrap();
    assert!(line.starts_with("Piwigo gallery: "), "{line}");
    assert!(
        line.contains("pictures on the first page, full size like http://127.0.0.1"),
        "{line}"
    );
    assert!(
        line.ends_with("/upload/2024/05/01/…") && !line.contains('?'),
        "redacted: {line}"
    );
    assert!(cx.debug_bounds("site-test-line").is_some());
    let asked: Vec<String> = hits(&f.site, "/").into_iter().filter(|p| p != "/robots.txt").collect();
    assert!(asked.len() <= 3, "{asked:?}");
    assert_eq!(hits(&f.site, "/upload/"), Vec::<String>::new(), "no picture");
    assert_eq!(hits(&f.site, "/i.php"), Vec::<String>::new());
    // an address nothing but the page reader reads
    type_into(cx, &address, "http://127.0.0.2:9/a/page");
    click(cx, "site-test");
    assert_eq!(
        s.read_with(cx, |s, _| s.test_line.clone()).as_deref(),
        Some(NO_DEFINITION)
    );
}

/// "Find its galleries" on the fake listing: its five galleries in the arrivals panel, ticked.
fn find_listing(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture) {
    let input = screen(view, cx).read_with(cx, |v, _| v.input.clone());
    let url = f.site.url("/list");
    input.update_in(cx, |s, window, cx| s.set_value(url, window, cx));
    frame(cx);
    click(cx, "box-find");
    frame(cx);
}

#[gpui_kit::test]
fn box_find_listing_to_arrivals(cx: &mut TestAppContext) {
    let f = fixture(Family::Listing);
    let (view, cx) = open(cx, &f);
    find_listing(&view, cx, &f);
    let panel = screen(&view, cx).read_with(cx, |v, _| v.arrivals.clone());
    let rows: Vec<(String, bool)> =
        panel.read_with(cx, |p, _| p.rows.iter().map(|r| (r.url.clone(), r.ticked)).collect());
    let want: Vec<(String, bool)> = (1..=5).map(|n| (f.site.url(&format!("/gallery/{n}")), true)).collect();
    assert_eq!(rows, want);
    assert!(cx.debug_bounds("arrived-header").is_some());
    let header = panel.read_with(cx, |p, _| {
        let n = p.listing.as_ref().map_or(0, |l| l.1);
        mezzotint_app::arrivals::header(p.rows.len(), 0, mezzotint_app::arrivals::Origin::Listing(n))
    });
    assert_eq!(header[0], "Found 5 galleries on that page");
    // pages only, and nothing queued until the click
    let engine = dl(&view, cx);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(engine.snapshot().len(), 0);
    assert_eq!(hits(&f.site, "/gallery/"), Vec::<String>::new());
    click(cx, "arrived-download");
    idle(&view, cx);
    assert_eq!(engine.snapshot().len(), 5);

    // a page that lists none says what to do
    let input = screen(&view, cx).read_with(cx, |v, _| v.input.clone());
    let none = f.site.url("/gallery/1");
    input.update_in(cx, |s, window, cx| s.set_value(none.clone(), window, cx));
    frame(cx);
    click(cx, "box-find");
    frame(cx);
    let problem = screen(&view, cx).read_with(cx, |v, _| v.problem.clone());
    assert_eq!(problem.as_deref(), Some(NONE_FOUND));
    // and its address is back in the box, to fix or to download as a gallery
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), none);
}

#[gpui_kit::test]
fn arrived_watch_listing(cx: &mut TestAppContext) {
    let f = fixture(Family::Listing);
    let (view, cx) = open(cx, &f);
    find_listing(&view, cx, &f);
    let engine = dl(&view, cx);
    assert_eq!(engine.watches().len(), 0);
    click(cx, "arrived-watch");
    frame(cx);
    let subs = engine.watches();
    assert_eq!(subs.len(), 1, "{subs:?}");
    assert_eq!(
        (subs[0].url.as_str(), subs[0].kind, subs[0].every_hours),
        (f.site.url("/list").as_str(), WatchKind::Listing, 24)
    );
    let panel = screen(&view, cx).read_with(cx, |v, _| v.arrivals.clone());
    assert!(panel.read_with(cx, |p, _| p.watched));
    assert!(engine.snapshot().is_empty(), "watching queues nothing by itself");
}

#[gpui_kit::test]
fn sites_hidden_behind_cover(cx: &mut TestAppContext) {
    let f = fixture(Family::WordPress);
    put_definition(&f, "mine.toml", MINE);
    let (view, cx) = open(cx, &f);
    let s = open_section(&view, cx);
    let mine = row_of(&s, cx, "mine");
    assert!(shown(cx, ("site-on", mine)));
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(shown(cx, "cover"));
    for id in ["sites-screen", "sites-section", "sites-body"] {
        assert!(!shown(cx, id), "{id} drawn under the cover");
    }
    assert!(!shown(cx, ("site-on", mine)));
    cx.update(|window, _| {
        let title = window.window_title();
        assert!(!title.contains("example.org") && !title.contains("My site"), "{title}");
    });
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(shown(cx, "sites-body"));
}

/// Delete on the owner's own definition asks in its row, then its file goes; a built-in has no Delete.
#[gpui_kit::test]
fn delete_own_definition(cx: &mut TestAppContext) {
    let f = fixture(Family::WordPress);
    put_definition(&f, "mine.toml", MINE);
    let (view, cx) = open(cx, &f);
    let s = open_section(&view, cx);
    let file = own(&f).join("sites/mine.toml");
    let (mine, built_in) = (row_of(&s, cx, "mine"), row_of(&s, cx, "wordpress"));
    assert!(!shown(cx, ("site-delete", built_in)));
    click(cx, ("site-delete", mine));
    click(cx, ("site-delete-cancel", mine));
    assert!(file.exists(), "asked first");
    click(cx, ("site-delete", mine));
    click(cx, ("site-delete-confirm", mine));
    assert!(!file.exists());
    assert!(!s.read_with(cx, |s, _| s.view.as_ref().unwrap().defs.iter().any(|d| d.id == "mine")));
}
