//! One library through the whole engine against the local fake site, plain and keyed: an organizer's galleries are
//! found, the ones not skipped are downloaded, a slow folder stopped by a shutdown carries on after a restart without
//! asking for a photo twice, the result opens in the reference implementation, every folder file is sealed under a
//! name that tells nothing, the reference's own `favourites/` is left alone, and the site is asked only for pages and
//! the ticked galleries' full-size pictures.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::favourites::{FavouritesRead, FindHow};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::{SEALED_MAGIC, seal};
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
/// Galleries 10 ("First"), 11 ("Second", skipped by `skipWords`) and 12 ("Third", on the organizer's second page).
const ORGANIZER: &str = "/organizer/10/name";
/// Five photos over two pages, each photo page taking 300 ms; galleries 30 to 33.
const SLOW: &str = "/showfavorites.php?userid=30&folderid=slow";

const GO: FindHow = FindHow {
    carry_on: false,
    retry: false,
};
const CARRY_ON: FindHow = FindHow {
    carry_on: true,
    retry: false,
};

fn no_env(_: &str) -> Option<String> {
    None
}

/// The fake site is on the loopback, which the guard lets through only with this.
fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

struct Run {
    // dropped first: the engine stops before the site and the folder go
    dl: Option<Arc<Downloads>>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    start_dir: PathBuf,
    key: Option<Key>,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

/// M5's end-to-end settings plus a skip word, and a planted `favourites/x.json` of the reference's.
fn library(keyed: bool) -> Run {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    site.set(|k| k.photo_delay = Duration::from_millis(300));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let start_dir = d.path().join("start");
    std::fs::create_dir_all(data.join("images")).unwrap();
    std::fs::create_dir_all(data.join("favourites")).unwrap();
    std::fs::create_dir_all(&start_dir).unwrap();
    let key = keyed.then(|| Key::parse(K1).unwrap());
    if let Some(k) = &key {
        std::fs::write(data.join("key-check"), seal(b"stillroom-key-check-v1", k.content())).unwrap();
    }
    let settings = json!({ "convertTo": "webp", "stripExif": true, "skipSimilar": 6, "pageDelayMs": 50,
                           "imageDelayMs": 10, "skipWords": ["Second"] });
    write_stored(
        &data.join("test-downloads.json"),
        settings.to_string().as_bytes(),
        key.as_ref(),
    )
    .unwrap();
    std::fs::write(data.join("favourites/x.json"), r#"{"url":"planted","photos":{}}"#).unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, keyed.then(|| Key::parse(K1).unwrap())).unwrap());
    let dl = Downloads::start(lib.clone(), env(), start_dir.clone()).unwrap();
    Run {
        dl: Some(dl),
        lib,
        site,
        data,
        start_dir,
        key,
        _rt: rt,
        _d: d,
    }
}

impl Run {
    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    fn find(&self, path: &str, how: FindHow) -> String {
        self.dl().find(&self.site.url(path), how).unwrap().id.clone()
    }

    fn until(&self, id: &str, f: impl Fn(&FavouritesRead) -> bool) -> Arc<FavouritesRead> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let v = self.dl().find_view(id).unwrap();
            if f(&v) {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out: {v:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Find its galleries, then Download with the galleries ticked as they come (new, not skipped).
    fn find_then_download(&self) -> Arc<FavouritesRead> {
        let id = self.find(ORGANIZER, GO);
        let v = self.until(&id, |v| v.finished);
        let ticked: Vec<String> = v
            .galleries
            .iter()
            .filter(|g| g.known.is_none() && g.skipped.is_none())
            .map(|g| g.url.clone())
            .collect();
        for added in self.dl().add(&ticked) {
            added.unwrap();
        }
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
        v
    }

    /// The slow folder, shut down part way through its photos, then carried on by a new engine.
    fn restart_carries_on(&mut self) {
        let id = self.find(SLOW, GO);
        self.until(&id, |v| v.done >= 2);
        self.dl.take().unwrap().shutdown();
        self.dl = Some(Downloads::start(self.lib.clone(), env(), self.start_dir.clone()).unwrap());
        let url = self.site.url(SLOW);
        let folders = self.dl().folders().unwrap();
        let slow = folders.iter().find(|f| f.url == url).unwrap();
        assert!(slow.unfinished, "{slow:?}");
        let id = self.find(SLOW, CARRY_ON);
        let v = self.until(&id, |v| v.finished);
        assert_eq!((v.galleries.len(), v.error.as_deref()), (4, None), "{v:?}");
        let slow = self.dl().folders().unwrap().into_iter().find(|f| f.url == url).unwrap();
        assert!(!slow.unfinished);
    }

    fn hits(&self) -> Vec<String> {
        self.site.hits().into_iter().map(|h| h.path_and_query).collect()
    }
}

/// Every file under `dir`, recursively; with `dirs`, the folders too.
fn entries(dir: &Path, dirs: bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            if dirs {
                out.push(p.clone());
            }
            out.extend(entries(&p, dirs));
        } else {
            out.push(p);
        }
    }
    out
}

/// The gallery the fake site serves for `/gallery/<n>`.
fn served(n: u32) -> String {
    format!("f{n}-2-800-0")
}

// --- find, then download the ticked ones ---------------------------------------------------------------

#[test]
fn e2e_find_then_download() {
    for keyed in [false, true] {
        let r = library(keyed);
        let v = r.find_then_download();
        let found: Vec<(String, Option<&str>, bool)> = v
            .galleries
            .iter()
            .map(|g| (g.url.clone(), g.title.as_deref(), g.skipped.is_some()))
            .collect();
        assert_eq!(
            found,
            [
                (r.site.url("/gallery/10"), Some("First"), false),
                (r.site.url("/gallery/11"), Some("Second"), true),
                (r.site.url("/gallery/12"), Some("Third"), false),
            ],
            "keyed={keyed}"
        );
        r.lib.sync().unwrap();
        let mut got: Vec<(Vec<String>, usize)> = r
            .lib
            .galleries()
            .unwrap()
            .into_iter()
            .map(|g| (g.sources, g.count))
            .collect();
        got.sort();
        assert_eq!(
            got,
            [
                (vec![r.site.url("/gallery/10")], 2),
                (vec![r.site.url("/gallery/12")], 2)
            ],
            "keyed={keyed}"
        );
    }
}

// --- reads back ---------------------------------------------------------------------------------------

#[test]
fn e2e_find_reads_back() {
    for keyed in [false, true] {
        let r = library(keyed);
        r.find_then_download();
        r.lib.sync().unwrap();
        let ours = r.lib.galleries().unwrap();
        assert_eq!(ours.len(), 2, "{ours:?}");
        for g in &ours {
            assert!(!g.sources.is_empty() && g.count > 0, "keyed={keyed}: {g:?}");
            assert_eq!(r.lib.pictures(&g.name).unwrap().len(), g.count);
        }
    }
}

// --- carries on after a restart ------------------------------------------------------------------------

#[test]
fn e2e_restart_carries_on() {
    for keyed in [false, true] {
        let mut r = library(keyed);
        r.restart_carries_on();
        let hits = r.hits();
        for k in 1..=5 {
            let photo = format!("/photo/300{k}?slow=1");
            let asked = hits.iter().filter(|h| **h == photo).count();
            assert_eq!(asked, 1, "{photo} keyed={keyed}: {hits:?}");
        }
    }
}

// --- sealed with a key ---------------------------------------------------------------------------------

#[test]
fn e2e_keyed_all_sealed() {
    let mut r = library(true);
    r.find_then_download();
    r.restart_carries_on();
    let own = r.data.join("stillroom");
    let folder_files = entries(&own.join("favourites"), false);
    assert_eq!(folder_files.len(), 2, "{folder_files:?}");
    for f in &folder_files {
        assert!(
            std::fs::read(f).unwrap().starts_with(SEALED_MAGIC),
            "{} isn't sealed",
            f.display()
        );
    }
    // sites, address parts and the found galleries' titles
    let words = [
        "127.0.0.1",
        "localhost",
        &r.site.port.to_string(),
        "organizer",
        "showfavorites",
        "userid",
        "folderid",
        "slow",
        "gallery",
        "photo",
        "first",
        "second",
        "third",
    ];
    for p in entries(&own, true) {
        let name = p.file_name().unwrap().to_string_lossy().to_lowercase();
        for w in words {
            assert!(!name.contains(w), "{} names {w}", p.display());
        }
    }
    assert!(r.key.is_some());
}

// --- the reference's favourites ------------------------------------------------------------------------

#[test]
fn e2e_reference_favourites_untouched() {
    for keyed in [false, true] {
        let mut r = library(keyed);
        let planted = r.data.join("favourites/x.json");
        let before = (
            std::fs::read(&planted).unwrap(),
            std::fs::metadata(&planted).unwrap().modified().unwrap(),
        );
        r.find_then_download();
        r.restart_carries_on();
        r.dl.take().unwrap().shutdown();
        let after = (
            std::fs::read(&planted).unwrap(),
            std::fs::metadata(&planted).unwrap().modified().unwrap(),
        );
        assert_eq!(after, before, "keyed={keyed}");
        assert_eq!(entries(&r.data.join("favourites"), true), [planted], "keyed={keyed}");
    }
}

// --- only pages, and the ticked galleries' pictures ----------------------------------------------------

#[test]
fn e2e_only_pages_and_pictures_of_ticked() {
    for keyed in [false, true] {
        let mut r = library(keyed);
        r.find_then_download();
        r.restart_carries_on();
        let hits = r.hits();
        let ticked = [served(10), served(12)];
        for h in &hits {
            let path = h.split('?').next().unwrap();
            let allowed = h == "/robots.txt"
                || path.starts_with("/organizer/10")
                || path == "/showfavorites.php"
                || path.starts_with("/photo/")
                || path == "/gallery/10"
                || path == "/gallery/12"
                // a downloaded gallery's slide pages and full-size pictures (`/p/<seed>-<i>-800-0.<ext>`)
                || ticked.iter().any(|g| path.starts_with(&format!("/s/{g}/")))
                || ["f10-", "f12-"].iter().any(|s| path.starts_with(&format!("/p/{s}")) && path.contains("-800-0."));
            assert!(allowed, "keyed={keyed}: asked for {h}: {hits:?}");
            assert!(!h.contains("thumbs") && !path.starts_with("/t/"), "a thumbnail: {h}");
        }
        assert!(hits.iter().any(|h| h.starts_with("/p/f10-")), "{hits:?}");
        assert!(hits.iter().any(|h| h.starts_with("/p/f12-")), "{hits:?}");
        assert!(
            !hits.iter().any(|h| h.contains("/gallery/11") || h.contains("f11-")),
            "{hits:?}"
        );
    }
}
