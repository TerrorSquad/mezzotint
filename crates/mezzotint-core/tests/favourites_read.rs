//! Reading a favourites folder or organizer against the local fake site: what it finds is what the site lists,
//! only pages are asked for, a check stops it and keeps what was read, and a stopped read carries on from its
//! page without asking anything twice.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::cookies::load;
use mezzotint_core::download::favourites::read::{MAX_PAGES_NOW, ReadCtx, Run, read_favourites};
use mezzotint_core::download::favourites::state::{TitleWords, load_folder, save_folder, where_in};
use mezzotint_core::download::favourites::{FavouritesRead, FolderState, Photo};
use mezzotint_core::download::fetch::Ctx;
use mezzotint_core::download::net::{Net, NetConfig, Timeouts};
use mezzotint_core::download::pace::load_own_pace;
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::ports::favourites::Gallery;
use mezzotint_core::ports::list_pages::list_page_of;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

const FOLDER: &str = "/showfavorites.php?userid=5&folderid=1";
const PAGE2: &str = "/showfavorites.php?userid=5&folderid=1&page=2";
const CAPTCHA: &str = "/showfavorites.php?userid=7&folderid=captcha";
const CAPTCHA_SIGN: &str = "found a captcha box (g-recaptcha) on the page";

fn no_env(_: &str) -> Option<String> {
    None
}

fn local_only(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn random() -> f64 {
    0.5
}

fn quiet(_: &Run) {}

struct Env {
    _d: tempfile::TempDir,
    ctx: Ctx,
    site: Site,
}

/// A temp library, the fake site (slow photos 300 ms), pages 20 ms apart; `settings` adds to the test settings.
async fn env_with(settings: &Value) -> Env {
    let site = start("127.0.0.1").await;
    site.set(|k| k.photo_delay = Duration::from_millis(300));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let mut s = json!({ "pageDelayMs": 20, "imageDelayMs": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, None).unwrap());
    let settings = Arc::new(RwLock::new(read_settings(lib.paths(), None).unwrap()));
    let own_pace = Arc::new(Mutex::new(BTreeMap::new()));
    let jar = Arc::new(load(&lib).unwrap());
    let net = Net::new(NetConfig {
        allow: local_only,
        timeouts: Timeouts::default(),
        settings: settings.clone(),
        own_pace: own_pace.clone(),
        jar,
        random,
    })
    .unwrap();
    let ctx = Ctx {
        lib,
        net,
        settings,
        own_pace,
        streaks: Mutex::default(),
        smallest: Mutex::default(),
    };
    Env { _d: d, ctx, site }
}

async fn env() -> Env {
    env_with(&json!({})).await
}

impl Env {
    fn url(&self, path: &str) -> String {
        self.site.url(path)
    }

    fn state(&self, path: &str) -> FolderState {
        let url = self.url(path);
        load_folder(&self.ctx.lib, &url, list_page_of(&url).unwrap()).unwrap().0
    }

    fn save(&self, path: &str, state: &FolderState) {
        let url = self.url(path);
        save_folder(&self.ctx.lib, &url, list_page_of(&url).unwrap(), state).unwrap();
    }

    async fn read_told(&self, path: &str, retry: bool, tell: &(dyn Fn(&Run) + Send + Sync)) -> Run {
        let url = self.url(path);
        let mut run = Run::new(&url, self.state(path), retry, where_in(&[], &[]), TitleWords::default()).unwrap();
        let rc = ReadCtx { ctx: &self.ctx, tell };
        read_favourites(&rc, &mut run).await;
        assert!(run.read.finished);
        run
    }

    async fn read(&self, path: &str) -> FavouritesRead {
        self.read_told(path, false, &quiet).await.read
    }

    async fn retry(&self, path: &str) -> FavouritesRead {
        self.read_told(path, true, &quiet).await.read
    }

    async fn get(&self, path: &str) {
        self.ctx.net.fetch_page(&self.url(path), &Stop::new()).await.unwrap();
    }

    fn hits(&self) -> Vec<String> {
        self.site.hits().into_iter().map(|h| h.path_and_query).collect()
    }
}

/// (gallery number, title, favourites) in order.
fn galleries(r: &FavouritesRead) -> Vec<(String, Option<String>, u32)> {
    r.galleries
        .iter()
        .map(|g| {
            (
                g.url.rsplit('/').next().unwrap().to_string(),
                g.title.clone(),
                g.favourites,
            )
        })
        .collect()
}

fn failed(r: &FavouritesRead) -> Vec<(String, String)> {
    r.failed
        .iter()
        .map(|f| (f.url.rsplit('/').next().unwrap().to_string(), f.reason.clone()))
        .collect()
}

// --- what each read keeps -------------------------------------------------------------------------

/// The view and the saved state, with the site's address made `SITE` and the read time left out.
fn kept(view: &Value, state: &Value, base: &str) -> String {
    let pick = |k: &str| view.get(k).cloned().unwrap_or(Value::Null);
    let galleries: Vec<Value> = pick("galleries")
        .as_array()
        .unwrap()
        .iter()
        .map(|g| json!({ "url": g["url"], "title": g.get("title"), "favourites": g["favourites"] }))
        .collect();
    let mut state = state.clone();
    state.as_object_mut().unwrap().remove("readAt");
    let v = json!({
        "view": {
            "galleries": galleries, "failed": pick("failed"), "holds": pick("holds"), "pages": pick("pages"),
            "photos": pick("photos"), "done": pick("done"), "capped": pick("capped"), "error": pick("error"),
            "check": pick("check"),
        },
        "state": state,
    });
    serde_json::to_string_pretty(&v).unwrap().replace(base, "SITE")
}

#[tokio::test(flavor = "multi_thread")]
async fn read_cases_keep_what_they_kept() {
    let e = env().await;
    let cases: [(&str, Value, Option<&str>); 5] = [
        (FOLDER, json!({}), None),
        ("/organizer/10/name", json!({}), None),
        (CAPTCHA, json!({}), None),
        (CAPTCHA, json!({ "carryOn": true }), Some("/solve-captcha?n=7")),
        (CAPTCHA, json!({ "retry": true }), None),
    ];
    for (i, (path, how, first)) in cases.into_iter().enumerate() {
        if let Some(solve) = first {
            e.get(solve).await;
        }
        let run = e.read_told(path, how["retry"] == true, &quiet).await;
        let r = &run.read;
        match i {
            0 => assert_eq!(
                galleries(r),
                [
                    ("5".into(), Some("First gallery".into()), 2),
                    ("6".into(), None, 1),
                    ("7".into(), None, 1),
                    ("8".into(), None, 1),
                ]
            ),
            1 => {
                assert_eq!(
                    galleries(r),
                    [
                        ("10".into(), Some("First".into()), 1),
                        ("11".into(), Some("Second".into()), 1),
                        ("12".into(), Some("Third".into()), 1),
                    ]
                );
                assert_eq!(r.pages, 2);
            }
            2 => assert!(
                r.error
                    .as_deref()
                    .unwrap()
                    .starts_with("3 photos in a row showed no gallery")
            ),
            3 => assert_eq!(failed(r), [("705?captcha=1".into(), "gone (HTTP 404)".into())]),
            _ => assert!(r.failed.is_empty() && galleries(r).len() == 4, "{r:?}"),
        }
        let (view, state) = (
            serde_json::to_value(r).unwrap(),
            serde_json::to_value(&run.state).unwrap(),
        );
        insta::assert_snapshot!(format!("read@{i}"), kept(&view, &state, &e.site.base));
        assert_eq!(e.state(path), run.state, "case {i}: saved as kept");
    }
}

// --- politeness --------------------------------------------------------------------------------------

#[tokio::test]
async fn read_asks_only_pages() {
    let e = env().await;
    let r = e.read(FOLDER).await;
    assert_eq!(r.error, None);
    let hits = e.hits();
    assert_eq!(hits.iter().filter(|h| h.starts_with("/photo/")).count(), 5);
    for h in hits {
        assert!(
            h.starts_with("/showfavorites.php") || h.starts_with("/photo/") || h == "/robots.txt",
            "{h}"
        );
    }
}

#[tokio::test]
async fn read_never_requests_thumbnails() {
    let e = env().await;
    e.read(FOLDER).await;
    assert!(e.hits().iter().all(|h| !h.contains("/images/")), "{:?}", e.hits());
}

#[tokio::test]
async fn robots_blocks_read() {
    let e = env().await;
    e.site.set(|k| k.robots = "User-agent: *\nDisallow: /photo/\n".into());
    let r = e.read(FOLDER).await;
    assert_eq!(
        r.error.as_deref(),
        Some("robots.txt asks scrapers to stay away from this page")
    );
    assert_eq!(r.check, None);
    assert!(e.hits().iter().all(|h| !h.starts_with("/photo/")));
}

#[tokio::test]
async fn state_in_memory_is_what_was_saved_when_a_walk_stops() {
    // the first folder page refused: no walk was saved, so none is kept in memory either
    let e = env().await;
    e.site
        .set(|k| k.robots = "User-agent: *\nDisallow: /showfavorites.php\n".into());
    let run = e.read_told(FOLDER, false, &quiet).await;
    assert!(run.read.error.is_some());
    assert_eq!(run.state.walk, None);
    assert_eq!(run.state, e.state(FOLDER));
    // a captcha in place of the second page: the walk as saved after the first
    let e = env().await;
    e.site.set(|k| k.folder_captcha = true);
    let run = e.read_told(FOLDER, false, &quiet).await;
    assert!(run.read.check.is_some());
    assert_eq!(run.state.walk.as_ref().unwrap().todo, [e.url(PAGE2)]);
    assert_eq!(run.state, e.state(FOLDER));
}

// --- checks ------------------------------------------------------------------------------------------

#[tokio::test]
async fn captcha_folder_page_stops() {
    let e = env().await;
    assert_eq!(e.read(FOLDER).await.error, None);
    e.site.set(|k| k.folder_captcha = true);
    let r = e.read(FOLDER).await;
    assert_eq!(
        r.error,
        Some(format!(
            "The site showed a captcha instead of the folder page. Found a captcha box (g-recaptcha) on the page. \
             Seen on {}. Try again later with Carry on. A sign-in from Settings › Sign-ins may get past it.",
            e.url(PAGE2)
        ))
    );
    assert_eq!(r.check.as_ref().unwrap().url, e.url(PAGE2));
    assert_eq!(r.check.as_ref().unwrap().site, "127.0.0.1");
    // nothing read before was dropped
    let s = e.state(FOLDER);
    assert_eq!(s.photos.len(), 5);
    assert!(s.photos.values().all(|p| p.gallery.is_some()));
    assert_eq!(galleries(&r).len(), 4);
}

fn photo(e: &Env, n: &str, gallery: Option<u32>) -> (String, Photo) {
    let key = e.url(&format!("/photo/{n}"));
    let p = Photo {
        url: format!("{key}?captcha=1"),
        gallery: gallery.map(|g| Gallery {
            url: e.url(&format!("/gallery/{g}")),
            title: None,
        }),
        ..Photo::default()
    };
    (key, p)
}

#[tokio::test]
async fn suspects_in_a_row_stop() {
    let e = env().await;
    let r = e.read(CAPTCHA).await;
    assert_eq!(
        r.error,
        Some(format!(
            "3 photos in a row showed no gallery. Found a captcha box (g-recaptcha) on the page: the site may be \
             showing a check. Seen on {}. {}",
            e.url("/photo/703?captcha=1"),
            mezzotint_core::download::favourites::read::CHECK_ADVICE
        ))
    );
    let s = e.state(CAPTCHA);
    let stopped: Vec<(String, String)> = s.stopped_on.unwrap().into_iter().collect();
    let want: Vec<(String, String)> = ["701", "702", "703"]
        .iter()
        .map(|n| (e.url(&format!("/photo/{n}")), CAPTCHA_SIGN.to_string()))
        .collect();
    assert_eq!(stopped, want);
    assert!(s.photos.values().all(|p| p.failed.is_none() && p.suspect.is_none()));
    assert_eq!(
        s.walk.unwrap().todo,
        [e.url("/showfavorites.php?userid=7&folderid=captcha&page=2")]
    );

    // two suspects apart (a found photo between them in folder order) aren't a run
    let e = env().await;
    let state = FolderState {
        url: e.url(CAPTCHA),
        photos: [photo(&e, "701", None), photo(&e, "704", None), photo(&e, "702", None)]
            .into_iter()
            .collect(),
        ..FolderState::default()
    };
    e.save(CAPTCHA, &state);
    let r = e.read(CAPTCHA).await;
    assert_eq!(r.error, None, "{r:?}");
    assert_eq!(
        failed(&r),
        [
            ("701?captcha=1".into(), CAPTCHA_SIGN.into()),
            ("702?captcha=1".into(), CAPTCHA_SIGN.into()),
            ("703?captcha=1".into(), CAPTCHA_SIGN.into()),
            ("705?captcha=1".into(), "gone (HTTP 404)".into()),
        ]
    );
}

#[tokio::test]
async fn same_failures_after_a_stop_are_photos() {
    let e = env().await;
    assert!(e.read(CAPTCHA).await.check.is_some());
    // carried on unsolved: the same three fail the same way
    let r = e.read(CAPTCHA).await;
    assert_eq!(r.error, None, "{r:?}");
    assert_eq!(
        failed(&r),
        [
            ("701?captcha=1".into(), CAPTCHA_SIGN.into()),
            ("702?captcha=1".into(), CAPTCHA_SIGN.into()),
            ("703?captcha=1".into(), CAPTCHA_SIGN.into()),
            ("705?captcha=1".into(), "gone (HTTP 404)".into()),
        ]
    );
    let s = e.state(CAPTCHA);
    assert!(
        s.photos.values().all(|p| p.suspect.is_none()),
        "kept as failed photos, not suspects"
    );
    assert!(s.read_at.is_some() && s.walk.is_none());
}

#[tokio::test]
async fn emptied_folder_is_a_check_once() {
    let e = env_with(&json!({ "autoSlowDown": true })).await;
    assert_eq!(e.read(FOLDER).await.error, None);
    e.site.set(|k| k.folder_empty = true);
    let want = format!(
        "The folder showed no photos, though it had some before: the site may be showing a check, or the folder is \
         now empty. If it is, Forget this folder to start over. Seen on {}. Try again later with Carry on. A sign-in \
         from Settings › Sign-ins may get past it.",
        e.url(FOLDER)
    );
    let r = e.read(FOLDER).await;
    assert_eq!(r.error.as_deref(), Some(want.as_str()));
    assert!(r.pace.is_some());
    let s = e.state(FOLDER);
    assert_eq!((s.walk, s.emptied, s.photos.len()), (None, Some(true), 5));
    let pace = load_own_pace(&e.ctx.lib);
    let r = e.read(FOLDER).await;
    assert_eq!(r.error.as_deref(), Some(want.as_str()));
    assert_eq!(r.pace, None, "not slowed a second time");
    assert_eq!(load_own_pace(&e.ctx.lib), pace);
}

/// A pager offering more pages than have photos: the empty pages are the folder's end, not a check. Two empty pages
/// in a row end it; the fifth page offered is never asked for.
#[tokio::test]
async fn overstated_pager_is_the_end_not_a_check() {
    let e = env_with(&json!({ "autoSlowDown": true })).await;
    let path = "/showfavorites.php?userid=5&folderid=overstated";
    let r = e.read(path).await;
    assert_eq!(
        (r.error.as_deref(), &r.check, &r.pace, r.cancelled),
        (None, &None, &None, false),
        "{r:?}"
    );
    assert_eq!(galleries(&r).len(), 4, "every photo read: {r:?}");
    assert_eq!((r.photos, r.done, r.pages), (5, 5, 4));
    let pages: Vec<String> = e
        .hits()
        .into_iter()
        .filter(|h| h.starts_with("/showfavorites"))
        .collect();
    assert!(
        !pages.iter().any(|h| h.ends_with("page=5")),
        "asked past two empty pages: {pages:?}"
    );
    let s = e.state(path);
    assert!(s.read_at.is_some() && s.walk.is_none() && s.photos.len() == 5, "{s:?}");
    assert!(load_own_pace(&e.ctx.lib).is_empty(), "not slowed down");
}

/// An empty page with photos after it is a hole in the folder, which a check looks like.
#[tokio::test]
async fn hole_in_a_folder_is_a_check() {
    let e = env().await;
    let path = "/showfavorites.php?userid=5&folderid=hole";
    let r = e.read(path).await;
    let check = r.check.as_ref().expect("a check");
    assert_eq!(check.url, e.url("/showfavorites.php?userid=5&folderid=hole&page=2"));
    assert!(
        r.error
            .as_deref()
            .unwrap()
            .starts_with("A folder page showed no photos, though a later one did"),
        "{r:?}"
    );
    assert_eq!(galleries(&r).len(), 4, "nothing read was dropped: {r:?}");
}

#[tokio::test]
async fn check_slows_site_only_with_auto() {
    let e = env_with(&json!({ "autoSlowDown": true })).await;
    let r = e.read(CAPTCHA).await;
    assert_eq!(
        r.pace.as_deref(),
        Some("Mezzotint now waits 1 s between 127.0.0.1’s pages.")
    );
    let pace = load_own_pace(&e.ctx.lib);
    assert_eq!(pace["127.0.0.1"].page_delay_ms, Some(520));

    let e = env().await;
    let r = e.read(CAPTCHA).await;
    assert!(r.check.is_some());
    assert_eq!(r.pace, None);
    assert!(load_own_pace(&e.ctx.lib).is_empty());
}

// --- carrying on ---------------------------------------------------------------------------------------

#[tokio::test]
async fn stopped_walk_goes_on_from_its_page() {
    let e = env().await;
    let stop_after_page = |run: &Run| {
        if run.read.pages == 1 {
            run.stop.stop(StopWhy::Stop);
        }
    };
    let r = e.read_told(FOLDER, false, &stop_after_page).await.read;
    assert!(r.cancelled && r.error.is_none());
    let walk = e.state(FOLDER).walk.unwrap();
    assert_eq!(walk.todo, [e.url(PAGE2)]);
    assert_eq!(walk.pages, 1);
    let r = e.read(FOLDER).await;
    assert_eq!(r.error, None);
    assert_eq!(galleries(&r).len(), 4);
    let hits = e.hits();
    assert_eq!(
        hits.iter().filter(|h| *h == FOLDER).count(),
        1,
        "page 1 never again: {hits:?}"
    );
    assert_eq!(hits.iter().filter(|h| *h == PAGE2).count(), 1);
    for n in 1..=5 {
        assert_eq!(
            hits.iter().filter(|h| **h == format!("/photo/50{n}")).count(),
            1,
            "{hits:?}"
        );
    }
}

#[tokio::test]
async fn carry_on_reads_only_new() {
    let e = env().await;
    e.read(FOLDER).await;
    let before = e.hits().len();
    let r = e.read(FOLDER).await;
    assert_eq!(r.error, None);
    assert_eq!(galleries(&r).len(), 4);
    assert_eq!(e.hits()[before..], [FOLDER.to_string(), PAGE2.to_string()]);
}

#[tokio::test]
async fn walk_drops_photos_gone() {
    let seeded = |e: &Env| {
        let gone = (
            e.url("/photo/999"),
            Photo {
                url: e.url("/photo/999"),
                gallery: Some(Gallery {
                    url: e.url("/gallery/99"),
                    title: None,
                }),
                ..Photo::default()
            },
        );
        e.save(
            FOLDER,
            &FolderState {
                url: e.url(FOLDER),
                photos: [gone].into_iter().collect(),
                ..FolderState::default()
            },
        );
    };
    let gone = |e: &Env| e.state(FOLDER).photos.contains_key(&e.url("/photo/999"));

    let e = env().await;
    seeded(&e);
    assert_eq!(e.read(FOLDER).await.error, None);
    assert!(!gone(&e), "dropped by a full walk");
    assert!(e.state(FOLDER).read_at.is_some());

    let e = env().await;
    seeded(&e);
    MAX_PAGES_NOW.store(1, Ordering::Relaxed);
    let r = e.read(FOLDER).await;
    MAX_PAGES_NOW.store(mezzotint_core::download::favourites::MAX_PAGES, Ordering::Relaxed);
    assert_eq!(r.capped, Some(1));
    assert!(gone(&e), "kept by a capped walk");
    assert!(e.state(FOLDER).read_at.is_none());

    let e = env().await;
    seeded(&e);
    e.site.set(|k| k.folder_empty = true);
    assert!(e.read(FOLDER).await.check.is_some());
    assert!(gone(&e), "kept by an emptied walk");
}

#[tokio::test]
async fn pages_cap() {
    let e = env().await;
    MAX_PAGES_NOW.store(1, Ordering::Relaxed);
    let r = e.read(FOLDER).await;
    MAX_PAGES_NOW.store(mezzotint_core::download::favourites::MAX_PAGES, Ordering::Relaxed);
    assert_eq!((r.capped, r.pages, r.error), (Some(1), 1, None));
    assert!(e.hits().iter().all(|h| h != PAGE2));
}

#[tokio::test]
async fn retry_reads_only_failed() {
    let e = env().await;
    e.read(CAPTCHA).await;
    e.read(CAPTCHA).await;
    e.get("/solve-captcha?n=7").await;
    let before = e.hits().len();
    let r = e.retry(CAPTCHA).await;
    assert!(r.retry && r.failed.is_empty() && galleries(&r).len() == 4, "{r:?}");
    let asked: Vec<String> = e.hits()[before..].to_vec();
    assert_eq!(
        asked,
        [
            "/photo/701?captcha=1",
            "/photo/702?captcha=1",
            "/photo/703?captcha=1",
            "/photo/705?captcha=1"
        ]
    );
}
