//! One picture against the local fake site: resuming, the size limits, the item rules (thumbnails never saved),
//! near-copies set aside, and the retry and slow-down rules.
// an empty list reads plainly as `is_empty`; file names here are the app's own, lower case
#![allow(
    clippy::unwrap_used,
    clippy::assert_is_empty,
    clippy::case_sensitive_file_extension_comparisons
)]

use mezzotint_core::download::cookies::load;
use mezzotint_core::download::fetch::{
    Ctx, FetchError, Got, JobRun, RETRY_DELAY_MS, SIZE_PREFIX, answered, download_item, fetch_image, size_from_prefix,
};
use mezzotint_core::download::job::{FailReason, ItemStatus, Job, JobItem, ONLY_THUMB};
use mezzotint_core::download::log::Step;
use mezzotint_core::download::meta::{FileRecord, MetaUpdate, file_entry, update_meta};
use mezzotint_core::download::net::{Net, NetConfig, Timeouts};
use mezzotint_core::download::settings::{AutoPace, read_settings};
use mezzotint_core::download::similar::{NearIndex, near_index};
use mezzotint_core::download::store::{Prepared, store_picture};
use mezzotint_core::download::walk::GalleryItem;
use mezzotint_core::download::{Kind, Stop, StopWhy};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::{stored_size, write_stored};
use mezzotint_fake_site::{Site, resumable_body, start};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn local_only(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn random() -> f64 {
    0.5
}

struct Env {
    _d: tempfile::TempDir,
    data: PathBuf,
    ctx: Ctx,
    site: Site,
}

/// A temp library (sealed with `key`), the fake site, tiny gaps, retries 10 ms apart; `settings` adds to
/// the test settings (`test-downloads.json`).
async fn env_with(settings: &Value, key: Option<&str>) -> Env {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let parse = || key.map(|k| Key::parse(k).unwrap());
    let key = parse();
    if let Some(k) = &key {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    let mut s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    write_stored(
        &data.join("test-downloads.json"),
        s.to_string().as_bytes(),
        key.as_ref(),
    )
    .unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &images_env(settings), parse()).unwrap());
    let settings = Arc::new(RwLock::new(read_settings(lib.paths(), key.as_ref()).unwrap()));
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
    Env { _d: d, data, ctx, site }
}

async fn env() -> Env {
    env_with(&json!({}), None).await
}

fn job(name: &str) -> Job {
    serde_json::from_value(json!({
        "id": "j", "url": "http://127.0.0.1/g", "selector": "#gallery", "slideshowSelector": "#slideshow",
        "name": name, "status": "running", "error": null, "stated": null, "items": [],
        "createdAt": "t", "updatedAt": "t"
    }))
    .unwrap()
}

impl Env {
    fn url(&self, path: &str) -> String {
        self.site.url(path)
    }

    fn item(&self, offset: u32, variants: &[&str]) -> JobItem {
        JobItem::new(GalleryItem {
            offset,
            via: format!("{}#{offset}", self.url("/s/x")),
            thumb: None,
            variants: variants.iter().map(|p| self.url(p)).collect(),
            measure: false,
            page: None,
            on_page: None,
            shown_on: None,
        })
    }

    /// One picture downloaded into gallery `g`.
    async fn download(&self, it: &mut JobItem) -> Result<Option<String>, StopWhy> {
        let run = JobRun::new(job("g"));
        download_item(&self.ctx, &run, it, None, &Stop::new()).await
    }

    async fn fetch(&self, path: &str) -> Result<Got, FetchError> {
        fetch_image(&self.ctx, &self.url(path), None, &Stop::new()).await
    }

    /// The pictures in a gallery folder (no dot files, no records).
    fn files(&self, gallery: &str) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(self.data.join("images").join(gallery)).map_or_default(|d| {
            d.filter_map(|e| e.ok()?.file_name().into_string().ok())
                .filter(|n| !n.starts_with('.') && !n.ends_with(".json"))
                .collect()
        });
        out.sort();
        out
    }

    fn pieces(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.data.join("mezzotint/partial"))
            .map_or_default(|d| d.filter_map(|e| Some(e.ok()?.path())).collect())
    }

    fn picture(&self, gallery: &str, file: &str) -> Vec<u8> {
        self.ctx.lib.picture_bytes(gallery, file).unwrap()
    }

    fn hits(&self, path: &str) -> usize {
        self.site.hits_to(path).len()
    }
}

fn image(got: Result<Got, FetchError>) -> Vec<u8> {
    match got {
        Ok(Got::Image(i)) => i.bytes,
        other => panic!("{other:?}"),
    }
}

fn the_piece(e: &Env) -> PathBuf {
    let pieces: Vec<PathBuf> = e.pieces().into_iter().filter(|p| p.extension().is_none()).collect();
    assert_eq!(pieces.len(), 1, "{pieces:?}");
    pieces[0].clone()
}

// --- resuming --------------------------------------------------------------------------------------

#[tokio::test]
async fn resumes_with_range() {
    let e = env().await;
    let mut it = e.item(0, &["/r/a"]);
    let saved = e.download(&mut it).await.unwrap().unwrap();
    assert_eq!(it.status, ItemStatus::Saved);
    let hits = e.site.hits_to("/r/a");
    assert_eq!(hits.len(), 2, "cut once, then resumed");
    assert_eq!(hits[0].header("range"), None);
    assert_eq!(hits[1].header("range"), Some("bytes=102400-"));
    assert_eq!(hits[1].header("if-range"), Some("\"v1\""));
    assert_eq!(e.picture("g", &saved), resumable_body("\"v1\""));
    assert!(e.pieces().is_empty(), "{:?}", e.pieces());
}

#[tokio::test]
async fn changed_file_starts_over() {
    let e = env().await;
    assert_eq!(e.fetch("/r/a").await.unwrap_err().reason, FailReason::Network);
    assert_eq!(std::fs::metadata(the_piece(&e)).unwrap().len(), 100 << 10);
    e.site.set(|k| k.etag = "\"v2\"".into());
    assert_eq!(image(e.fetch("/r/a").await), resumable_body("\"v2\""));
    assert_eq!(e.site.hits_to("/r/a")[1].header("if-range"), Some("\"v1\""));
    assert!(e.pieces().is_empty());
}

#[tokio::test]
async fn weak_etag_not_resumed() {
    let e = env().await;
    e.site.set(|k| k.weak_etag = true);
    assert!(e.fetch("/r/a").await.is_err());
    assert!(e.pieces().iter().all(|p| p.extension().is_none()), "no validator kept");
    assert_eq!(image(e.fetch("/r/a").await), resumable_body("\"v1\""));
    assert_eq!(e.site.hits_to("/r/a")[1].header("range"), None);
}

#[tokio::test]
async fn wrong_range_dropped() {
    let e = env().await;
    e.site.set(|k| k.wrong_range = true);
    assert!(e.fetch("/r/a").await.is_err());
    let err = e.fetch("/r/a").await.unwrap_err();
    assert_eq!(
        (err.message.as_str(), err.reason),
        ("The server sent the wrong part of the file", FailReason::Server)
    );
    assert!(e.pieces().is_empty());
    assert_eq!(image(e.fetch("/r/a").await), resumable_body("\"v1\""));
    assert_eq!(e.site.hits_to("/r/a")[2].header("range"), None);
}

#[tokio::test]
async fn range_416_dropped() {
    let e = env().await;
    e.site.set(|k| k.range_416 = true);
    assert!(e.fetch("/r/a").await.is_err());
    let err = e.fetch("/r/a").await.unwrap_err();
    assert_eq!((err.message.as_str(), err.reason), ("HTTP 416", FailReason::Server));
    assert!(e.pieces().is_empty());
    assert_eq!(image(e.fetch("/r/a").await), resumable_body("\"v1\""));
}

#[tokio::test]
async fn sealed_piece_resumes() {
    let e = env_with(&json!({}), Some(K1)).await;
    assert!(e.fetch("/r/a").await.is_err());
    let piece = the_piece(&e);
    let raw = std::fs::read(&piece).unwrap();
    assert!(
        raw.starts_with(mezzotint_core::sealed::SEALED_MAGIC),
        "the piece is sealed"
    );
    assert_eq!(stored_size(&piece).unwrap(), 100 << 10);
    let validator = std::fs::read(piece.with_extension("json")).unwrap();
    assert!(
        validator.starts_with(mezzotint_core::sealed::SEALED_MAGIC),
        "its validator too"
    );
    // named by a keyed hash, not the address's sha1
    assert_eq!(piece.file_name().unwrap().len(), 12);
    assert_eq!(image(e.fetch("/r/a").await), resumable_body("\"v1\""));
    assert_eq!(e.site.hits_to("/r/a")[1].header("range"), Some("bytes=102400-"));
    assert!(e.pieces().is_empty());
}

// --- limits ----------------------------------------------------------------------------------------

#[tokio::test]
async fn too_big_refused() {
    let e = env().await;
    let err = e.fetch("/huge-picture").await.unwrap_err();
    assert_eq!(
        (err.message.as_str(), err.reason),
        ("larger than 100 MB", FailReason::TooBig)
    );
    let err = e.fetch("/huge-chunked").await.unwrap_err();
    assert_eq!(err.reason, FailReason::TooBig);
    // cut at 100 MB: what went past it sits in the socket buffers (a few MB), never read; the route would send 1 GB
    let streamed = e.site.streamed();
    assert!(streamed < (101 << 20) + (64 << 10) + (8 << 20), "{streamed}");
}

#[tokio::test]
async fn video_limit() {
    let e = env_with(&json!({ "maxVideoMB": 1 }), None).await;
    let mut it = e.item(0, &["/m/long.webm"]);
    e.download(&mut it).await.unwrap();
    assert_eq!((it.status, it.reason), (ItemStatus::Failed, Some(FailReason::TooBig)));
    assert_eq!(it.error.as_deref(), Some("larger than 1 MB"));
    assert!(e.files("g").is_empty());

    let e = env().await;
    let mut it = e.item(0, &["/m/long.webm"]);
    let saved = e.download(&mut it).await.unwrap().unwrap();
    assert!(saved.ends_with(".webm"), "{saved}");
    assert_eq!(it.bytes, Some(3 << 19));
    assert!(e.pieces().is_empty());
}

// --- refusals and damage ---------------------------------------------------------------------------

#[tokio::test]
async fn missing_404() {
    let e = env().await;
    let mut it = e.item(0, &["/nope.jpg"]);
    e.download(&mut it).await.unwrap();
    assert_eq!((it.status, it.reason), (ItemStatus::Failed, Some(FailReason::Missing)));
    assert_eq!(it.error.as_deref(), Some("No longer there (HTTP 404)"));
    assert_eq!(e.hits("/nope.jpg"), 1, "no point asking again");
}

#[tokio::test]
async fn gone_410_is_blocked() {
    let e = env().await;
    let mut it = e.item(0, &["/gone"]);
    e.download(&mut it).await.unwrap();
    assert_eq!((it.status, it.reason), (ItemStatus::Failed, Some(FailReason::Blocked)));
    assert_eq!(it.error.as_deref(), Some("The address has expired (HTTP 410)"));
    assert_eq!(it.attempts, 3);
}

#[tokio::test]
async fn captcha_picture_is_botcheck() {
    let e = env().await;
    let mut it = e.item(0, &["/captcha.jpg"]);
    let run = JobRun::new(job("g"));
    let stop = Stop::new();
    let got = download_item(&e.ctx, &run, &mut it, None, &stop).await;
    let want = StopWhy::BotCheck {
        url: e.url("/captcha.jpg"),
        kind: Kind::Image,
        sign_in: false,
    };
    assert_eq!(got, Err(want.clone()));
    assert_eq!(stop.reason(), Some(want), "the run stops");
    assert_eq!(e.hits("/captcha.jpg"), 1);
}

#[tokio::test]
async fn cut_picture_is_corrupt_after_3_tries() {
    let e = env().await;
    let mut it = e.item(0, &["/cut.jpg"]);
    e.download(&mut it).await.unwrap();
    assert_eq!((it.status, it.reason), (ItemStatus::Failed, Some(FailReason::Corrupt)));
    assert_eq!(it.error.as_deref(), Some("The picture arrived damaged or cut off"));
    assert_eq!((it.attempts, e.hits("/cut.jpg")), (3, 3));
    assert!(e.files("g").is_empty());
}

// --- thumbnails never saved ------------------------------------------------------------------------

fn no_thumbnail_asked(e: &Env) {
    let hits = e.site.hits();
    assert!(
        hits.iter().all(|h| !h.path_and_query.starts_with("/t/")
            && !h.path_and_query.starts_with("/images/thumbs/")
            && !h.path_and_query.starts_with("/mini/")),
        "{:?}",
        hits.iter().map(|h| &h.path_and_query).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn only_thumbnail_waits() {
    let e = env().await;
    let mut it = e.item(0, &[]);
    it.item.thumb = Some(e.url("/t/a-0.jpeg"));
    assert_eq!(e.download(&mut it).await, Ok(None));
    assert_eq!(it.status, ItemStatus::Waiting);
    assert_eq!(it.error.as_deref(), Some(ONLY_THUMB));
    assert!(e.site.hits().is_empty(), "nothing asked for");
    assert!(e.files("g").is_empty());
}

#[tokio::test]
async fn redirect_to_thumbnail_waits() {
    let e = env().await;
    // says "thumb" itself: left out before asking
    let mut it = e.item(0, &["/to-thumb"]);
    e.download(&mut it).await.unwrap();
    assert_eq!(it.status, ItemStatus::Waiting);
    assert_eq!(e.hits("/to-thumb"), 0);
    // only leads to one: the redirect isn't followed
    let mut it = e.item(1, &["/to-tiny"]);
    e.download(&mut it).await.unwrap();
    assert_eq!(it.status, ItemStatus::Waiting);
    assert_eq!(it.error.as_deref(), Some(ONLY_THUMB));
    assert_eq!(e.hits("/to-tiny"), 1);
    no_thumbnail_asked(&e);
    assert!(e.files("g").is_empty());
}

#[tokio::test]
async fn full_size_led_to_thumbnail_waits() {
    let e = env().await;
    let mut it = e.item(0, &["/full/x.jpg"]);
    e.download(&mut it).await.unwrap();
    assert_eq!(it.status, ItemStatus::Waiting);
    assert_eq!(it.error.as_deref(), Some(ONLY_THUMB));
    no_thumbnail_asked(&e);
    assert!(e.files("g").is_empty());
}

#[tokio::test]
async fn placeholder_filtered() {
    let e = env().await;
    let mut it = e.item(0, &["/img/ajax-loader.gif"]);
    e.download(&mut it).await.unwrap();
    assert_eq!(it.status, ItemStatus::Filtered);
    assert_eq!(it.error.as_deref(), Some("A loading placeholder, not a picture"));
    assert!(e.site.hits().is_empty());
}

// --- candidates ------------------------------------------------------------------------------------

#[tokio::test]
async fn measure_picks_largest() {
    let e = env().await;
    let mut it = e.item(0, &["/p/a-0-400-0.jpeg", "/p/a-0-800-0.jpeg"]);
    it.item.measure = true;
    e.download(&mut it).await.unwrap().unwrap();
    assert_eq!((it.width, it.height), (Some(800), Some(600)));
    assert_eq!(it.src, Some(e.url("/p/a-0-800-0.jpeg")));
}

#[tokio::test]
async fn link_to_page_reads_page() {
    let e = env().await;
    let mut it = e.item(0, &["/linkpage/q"]);
    e.download(&mut it).await.unwrap().unwrap();
    assert_eq!(it.status, ItemStatus::Saved);
    assert_eq!(it.src, Some(e.url("/p/q-0-800-0.jpeg")));
}

// --- the site's pace -------------------------------------------------------------------------------

fn prefs(e: &Env) -> Value {
    std::fs::read(e.data.join("mezzotint/prefs.json")).map_or(Value::Null, |b| serde_json::from_slice(&b).unwrap())
}

#[tokio::test]
async fn refused_slows_site_once() {
    for on in [true, false] {
        let e = env_with(&json!({ "autoSlowDown": on }), None).await;
        let run = JobRun::new(job("g"));
        for offset in 0..2 {
            let mut it = e.item(offset, &["/forbidden"]);
            download_item(&e.ctx, &run, &mut it, None, &Stop::new()).await.unwrap();
            assert_eq!((it.status, it.reason), (ItemStatus::Failed, Some(FailReason::Blocked)));
        }
        let notes = run.job.lock().unwrap().notes.clone();
        if on {
            let sites = prefs(&e)["sites"].as_object().unwrap().clone();
            assert_eq!(sites.len(), 1);
            let auto = &sites.values().next().unwrap()["auto"];
            assert_eq!(auto["imageDelayMs"], 500, "raised once: 0 → 500 ms");
            assert_eq!(auto["imageConcurrency"], 1);
            assert_eq!(notes.len(), 1, "{notes:?}");
            assert!(
                notes[0].ends_with(
                    "refused a picture (HTTP 403), so Mezzotint now asks for its pictures one at a time and waits 500 ms between them."
                ),
                "{notes:?}"
            );
        } else {
            assert_eq!(prefs(&e), Value::Null);
            assert!(notes.is_empty());
        }
    }
}

#[tokio::test]
async fn answered_eases_after_100() {
    let e = env_with(&json!({ "imageDelayMs": 100 }), None).await;
    let slowed = AutoPace {
        image_delay_ms: Some(2000),
        image_concurrency: Some(1),
        ..AutoPace::default()
    };
    e.ctx.own_pace.lock().unwrap().insert("a.com".into(), slowed.clone());
    let run = JobRun::new(job("g"));
    for _ in 0..99 {
        answered(&e.ctx, Some(&run), "a.com").await;
        answered(&e.ctx, Some(&run), "b.com").await; // not slowed: nothing to ease
    }
    assert_eq!(e.ctx.own_pace.lock().unwrap()["a.com"], slowed);
    assert_eq!(prefs(&e), Value::Null);
    answered(&e.ctx, Some(&run), "a.com").await;
    let eased = e.ctx.own_pace.lock().unwrap()["a.com"].clone();
    assert_eq!((eased.image_delay_ms, eased.image_concurrency), (Some(1050), Some(2)));
    assert_eq!(prefs(&e)["sites"]["a.com"]["auto"]["imageDelayMs"], 1050);
    assert_eq!(
        run.job.lock().unwrap().notes,
        vec![
            "a.com gave 100 pictures in a row without refusing, so Mezzotint eases back: its pictures 2 at once, 1.1 s apart."
        ]
    );
    assert!(!e.ctx.own_pace.lock().unwrap().contains_key("b.com"));
}

// --- near-copies -----------------------------------------------------------------------------------

/// A picture of the fake site stored into `gallery` as it came, the index synced.
async fn library_holds(e: &Env, gallery: &str, path: &str) -> String {
    let Ok(Got::Image(img)) = e.fetch(path).await else {
        panic!("{path}")
    };
    let p = Prepared {
        bytes: img.bytes,
        mime: img.mime,
        width: img.info.width,
        height: img.info.height,
    };
    let file = store_picture(&e.ctx.lib, gallery, &p, &img.info.src).unwrap().file;
    e.ctx.lib.sync().unwrap();
    file
}

fn near(e: &Env) -> Mutex<NearIndex> {
    Mutex::new(near_index(&e.ctx.lib, 10, &Stop::new()).unwrap().unwrap())
}

#[tokio::test]
async fn skip_similar_skips_smaller() {
    let e = env().await;
    let old = library_holds(&e, "old", "/p/a-0-800-0.jpeg").await;
    let near = near(&e);
    let mut it = e.item(0, &["/p/a-0-400-0.jpeg"]);
    let run = JobRun::new(job("new"));
    // its log says it was a near copy, not that the library already had this address
    let steps = Arc::new(Mutex::new(Vec::new()));
    let to = steps.clone();
    let stop = Stop::new().logged(Arc::new(move |s: Step| to.lock().unwrap().push(s)));
    download_item(&e.ctx, &run, &mut it, Some(&near), &stop).await.unwrap();
    assert_eq!(it.status, ItemStatus::Similar);
    let steps = steps.lock().unwrap();
    assert!(
        steps
            .iter()
            .any(|s| matches!(s, Step::Similar { url } if url.contains("/p/a-0-400-0"))),
        "{:?}",
        steps.iter().map(|s| s.words(true)).collect::<Vec<_>>()
    );
    assert!(!steps.iter().any(|s| matches!(s, Step::InLibrary { .. })));
    assert_eq!(
        steps
            .iter()
            .find(|s| matches!(s, Step::Similar { .. }))
            .unwrap()
            .words(true),
        "Similar to a picture you have: not kept"
    );
    let similar = it.similar.unwrap();
    assert_eq!((similar.gallery.as_str(), similar.file), ("old", old));
    assert!(e.files("new").is_empty());
}

#[tokio::test]
async fn skip_similar_keeps_bigger() {
    let e = env().await;
    let old = library_holds(&e, "old", "/p/a-0-400-0.jpeg").await;
    let near = near(&e);
    let mut it = e.item(0, &["/p/a-0-800-0.jpeg"]);
    let run = JobRun::new(job("new"));
    let saved = download_item(&e.ctx, &run, &mut it, Some(&near), &Stop::new())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(it.status, ItemStatus::Saved);
    assert_eq!(e.files("new"), vec![saved.clone()]);
    assert_eq!(e.files("old"), vec![format!("{old}.deleted")]);
    let deleted: Value =
        serde_json::from_slice(&std::fs::read(e.data.join("images/old/deleted.json")).unwrap()).unwrap();
    assert!(deleted[&old].as_u64().unwrap() > 0, "{deleted}");
    let similar = it.similar.unwrap();
    assert_eq!((similar.gallery.as_str(), similar.file.as_str()), ("old", old.as_str()));
    let pictures = near.lock().unwrap().pictures.clone();
    assert!(pictures.iter().all(|p| p.file != old));
    assert!(pictures.iter().any(|p| p.gallery == "new" && p.file == saved));
    assert!(
        e.ctx.lib.pictures("old").unwrap().is_empty(),
        "the index knows it's set aside"
    );
}

#[tokio::test]
async fn address_saved_elsewhere_skipped() {
    let e = env().await;
    let file = library_holds(&e, "old", "/p/b-0-800-0.jpeg").await;
    let src = e.url("/p/a-0-800-0.jpeg");
    let record = file_entry(&FileRecord {
        file: file.clone(),
        src: Some(src.clone()),
        ..FileRecord::default()
    });
    let update = MetaUpdate {
        files: vec![record],
        ..MetaUpdate::default()
    };
    update_meta(e.ctx.lib.paths(), None, "old", update).unwrap();
    e.ctx.lib.sync().unwrap();
    let mut it = e.item(0, &["/p/a-0-800-0.jpeg"]);
    e.download(&mut it).await.unwrap();
    assert_eq!((it.status, it.same_address), (ItemStatus::Similar, Some(true)));
    assert_eq!(it.similar.unwrap().file, file);
    assert_eq!(e.hits("/p/a-0-800-0.jpeg"), 0, "not asked for again");
}

/// Renumbering takes a picture's new offset and page; a page of null (a picture a stopped-early check moved) drops
/// the page recorded, and one left out keeps it.
#[tokio::test]
async fn renumber_drops_a_null_page() {
    let e = env().await;
    let entry = |name: &str, offset: u32, page: Value| {
        json!({ "file": name, "offset": offset, "via": "v", "page": page })
            .as_object()
            .unwrap()
            .clone()
    };
    let put = |files: Vec<Map<String, Value>>, renumber: bool| {
        let u = MetaUpdate {
            files,
            renumber,
            ..MetaUpdate::default()
        };
        update_meta(e.ctx.lib.paths(), None, "pg", u).unwrap();
    };
    put(
        vec![entry("a.jpg", 0, json!("p1")), entry("b.jpg", 1, json!("p1"))],
        false,
    );
    let mut b = entry("b.jpg", 5, Value::Null);
    let mut a = entry("a.jpg", 4, Value::Null);
    a.remove("page");
    b.insert("page".into(), Value::Null);
    put(vec![a, b], true);
    let meta = mezzotint_core::download::meta::read_meta(e.ctx.lib.paths(), None, "pg").unwrap();
    let pages: Vec<(u64, Option<&Value>)> = meta
        .files
        .iter()
        .map(|f| (f["offset"].as_u64().unwrap(), f.get("page")))
        .collect();
    assert_eq!(pages, [(4, Some(&json!("p1"))), (5, None)]);
}

// --- the job's limits and filter, and preparing ----------------------------------------------------

#[tokio::test]
async fn min_free_stops_job() {
    let e = env_with(&json!({ "minFreeMB": 1_000_000_000_u64 }), None).await;
    let mut it = e.item(0, &["/p/a-0-800-0.jpeg"]);
    let got = e.download(&mut it).await;
    let Err(StopWhy::Failed { message, reason }) = got else {
        panic!("{got:?}")
    };
    assert_eq!(reason, Some(FailReason::DiskFull));
    assert_eq!(
        message,
        "Disk almost full (under 1000000000 MB free). Free some space, then resume."
    );
    assert!(e.files("g").is_empty());
}

#[tokio::test]
async fn prepared_on_save() {
    let e = env_with(&json!({ "convertTo": "webp", "stripExif": true }), None).await;
    let mut it = e.item(0, &["/exif6.jpg"]);
    let saved = e.download(&mut it).await.unwrap().unwrap();
    assert!(Path::new(&saved).extension().unwrap() == "webp", "{saved}");
    assert_eq!((it.width, it.height), (Some(600), Some(800)), "upright");
    let img = image::load_from_memory(&e.picture("g", &saved)).unwrap();
    assert_eq!((img.width(), img.height()), (600, 800));
}

/// Settings › Downloads' **Remove camera and location data** (`downloads.stripExif`) laid over the engine's settings:
/// a JPEG with EXIF is stored as a JPEG with none, turned upright.
#[tokio::test]
async fn strip_exif_from_settings() {
    use mezzotint_core::download::own_prefs::DownloadPrefs;
    let e = env().await;
    let on = DownloadPrefs {
        strip_exif: true,
        ..DownloadPrefs::default()
    };
    let laid = on.over(e.ctx.settings.read().unwrap().clone());
    *e.ctx.settings.write().unwrap() = laid;
    let mut it = e.item(0, &["/exif6.jpg"]);
    let saved = e.download(&mut it).await.unwrap().unwrap();
    assert!(Path::new(&saved).extension().unwrap() == "jpg", "{saved}");
    let bytes = e.picture("g", &saved);
    assert!(!bytes.windows(6).any(|w| w == b"Exif\0\0"), "no EXIF left");
    assert_eq!((it.width, it.height), (Some(600), Some(800)), "upright");
}

// --- carried from the queue's task: safer resume, the disk check, set-aside results, refreshes, old pieces ----

#[tokio::test]
async fn unasked_206_never_spliced() {
    let e = env().await;
    // a stale piece with no validator: nothing to resume from, so nothing is asked with Range
    let url = e.url("/r/a");
    let piece = {
        use sha1::Digest;
        let hex = sha1::Sha1::digest(url.as_bytes())
            .iter()
            .fold(String::new(), |mut s, b| {
                use std::fmt::Write as _;
                let _ = write!(s, "{b:02x}");
                s
            });
        e.data.join("mezzotint/partial").join(&hex[..16])
    };
    std::fs::create_dir_all(piece.parent().unwrap()).unwrap();
    std::fs::write(&piece, b"STALE BYTES").unwrap();
    e.site.set(|k| k.unasked_206 = true);
    assert_eq!(
        image(e.fetch("/r/a").await),
        resumable_body("\"v1\""),
        "the 206 is the whole file"
    );
    assert_eq!(e.site.hits_to("/r/a")[0].header("range"), None);
}

#[cfg(unix)]
#[tokio::test]
async fn free_space_unknown_retries() {
    use std::os::unix::fs::PermissionsExt;
    let outer = tempfile::tempdir().unwrap();
    let locked = outer.path().join("locked");
    std::fs::create_dir_all(locked.join("images")).unwrap();
    let e = env_with(&json!({ "imagesDir": locked.join("images") }), None).await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&locked).is_ok() {
        // root reads it anyway: the disk can't be made unaskable here
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let mut it = e.item(0, &["/p/a-0-800-0.jpeg"]);
    let got = e.download(&mut it).await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        got,
        Ok(None),
        "tried again like a network error, not let past the check"
    );
    assert_eq!(
        (it.status, it.reason, it.attempts),
        (ItemStatus::Failed, Some(FailReason::Network), 3)
    );
    assert_eq!(e.hits("/p/a-0-800-0.jpeg"), 3);
}

#[tokio::test]
async fn set_aside_failure_retries() {
    let e = env().await;
    let old = library_holds(&e, "old", "/p/a-0-400-0.jpeg").await;
    let near = near(&e);
    // the smaller copy went away behind our back: it can't be set aside
    std::fs::remove_file(e.data.join("images/old").join(&old)).unwrap();
    let mut it = e.item(0, &["/p/a-0-800-0.jpeg"]);
    let run = JobRun::new(job("new"));
    let got = download_item(&e.ctx, &run, &mut it, Some(&near), &Stop::new()).await;
    assert_eq!(got, Ok(None));
    assert_eq!(
        (it.status, it.reason, it.attempts),
        (ItemStatus::Failed, Some(FailReason::Network), 3)
    );
    assert_eq!(it.similar, None, "it replaced nothing");
    assert_eq!(e.hits("/p/a-0-800-0.jpeg"), 3);
}

#[tokio::test]
async fn changed_address_read_again_once() {
    let e = env().await;
    // its page now lists a newer address (a token): the old one has expired
    let mut it = e.item(0, &["/expp/1/x-0.jpeg"]);
    it.item.page = Some(e.url("/exp/x"));
    it.item.thumb = Some(e.url("/t/x-0.jpeg"));
    let mut other = e.item(1, &["/expp/1/x-0.jpeg"]);
    other.item.page = it.item.page.clone();
    other.item.thumb = Some(e.url("/t/x-0.jpeg"));
    let run = JobRun::new(job("g"));
    let saved = download_item(&e.ctx, &run, &mut it, None, &Stop::new()).await.unwrap();
    assert!(saved.is_some(), "{it:?}");
    assert_eq!(it.status, ItemStatus::Saved);
    assert_eq!(it.item.variants, [e.url("/expp/2/x-0.jpeg")]);
    assert_eq!(e.hits("/expp/1/x-0.jpeg"), 1, "the expired address isn't asked again");
    assert_eq!(e.hits("/exp/x"), 1);
    // the second picture of that page in the same run: its page isn't read again
    download_item(&e.ctx, &run, &mut other, None, &Stop::new())
        .await
        .unwrap();
    assert_eq!(e.hits("/exp/x"), 1, "read once per run");
}

#[tokio::test]
async fn old_pieces_purged() {
    let e = env().await;
    let dir = e.data.join("mezzotint/partial");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, days) in [("old", 8), ("old.json", 8), ("fresh", 1)] {
        let f = std::fs::File::create(dir.join(name)).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_hours(24 * days))
            .unwrap();
    }
    mezzotint_core::download::fetch::purge_partials(&e.ctx.lib);
    let left: Vec<String> = e
        .pieces()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, ["fresh"]);
}

/// Disk, index and sealing work in the picture path runs on the blocking pool, never on the engine's two async
/// workers: one picture stuck on the index lock or a slow disk must not freeze every other job's progress and Stop.
/// Each such call in fetch.rs sits inside a `blocking(…)` call (or the disk side `piece_to_disk`, which only runs
/// there).
#[test]
fn disk_work_runs_off_the_async_workers() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/download/fetch.rs");
    let src = std::fs::read_to_string(path).unwrap();
    // the byte spans of every `blocking(…)` call, by matching parentheses
    let mut spans = Vec::new();
    for (start, _) in src.match_indices("blocking(") {
        let open = start + "blocking".len();
        let mut depth = 0;
        for (i, c) in src[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                spans.push(open..open + i);
                break;
            }
        }
    }
    let disk_side = {
        let a = src.find("fn piece_to_disk(").unwrap();
        a..a + src[a..].find("\n}\n").unwrap()
    };
    let needles = [
        "picture_from(",
        "set_aside(",
        "sync_gallery(",
        "update_meta(",
        "save_own_pace(",
        "write_stored(",
        "read_stored(",
        "read_stored_json(",
        "store_picture(",
        "store_video(",
        "piece_sealed(",
        "stored_size(",
        "pieces_dir(",
    ];
    let mut offenders = Vec::new();
    for needle in needles {
        for (at, _) in src.match_indices(needle) {
            let line_start = src[..at].rfind('\n').map_or(0, |i| i + 1);
            let line = src[line_start..].lines().next().unwrap().trim_start();
            let before = &src[line_start..at];
            let declared = before.trim_end().ends_with("fn") || line.starts_with("use ") || line.starts_with("//");
            let ident_part = before.ends_with(|c: char| c.is_alphanumeric() || c == '_');
            if declared || ident_part || line.starts_with("///") || before.contains("//") {
                continue;
            }
            if !spans.iter().any(|s| s.contains(&at)) && !disk_side.contains(&at) {
                offenders.push(format!("{needle} in: {line}"));
            }
        }
    }
    assert!(offenders.is_empty(), "on an async worker: {offenders:#?}");
}

#[tokio::test]
async fn download_stores_jxl() {
    // "Convert to WebP" and "Take out camera data" both on: a JPEG XL is still stored as it came
    let small = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/pictures/small.jxl"
    ))
    .unwrap();
    // one library each: the same bytes twice would be a duplicate
    for path in ["/small.jxl", "/plain/small.jxl"] {
        let e = env_with(&json!({ "convertTo": "webp", "stripExif": true }), None).await;
        let mut it = e.item(0, &[path]);
        let saved = e.download(&mut it).await.unwrap();
        let saved = saved.unwrap_or_else(|| panic!("{path}: {:?} {:?}", it.status, it.error));
        assert!(Path::new(&saved).extension().unwrap() == "jxl", "{path}: {saved}");
        assert_eq!((it.width, it.height), (Some(16), Some(12)), "{path}");
        assert_eq!(e.picture("g", &saved), small, "{path}");
    }
}

// --- the smallest picture ----------------------------------------------------------------------------

/// Noise `w` × `h` as RGB: it hardly compresses, so a picture's header is a small part of it.
fn noise(w: u32, h: u32) -> image::RgbImage {
    let mut x: u32 = 0x9e37_79b9;
    image::RgbImage::from_fn(w, h, |_, _| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        image::Rgb([x.to_le_bytes()[0], x.to_le_bytes()[1], x.to_le_bytes()[2]])
    })
}

fn encoded(w: u32, h: u32, format: image::ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(noise(w, h))
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

/// The first `n` bytes of `bytes` (a small part of it) tell its size.
fn tells(bytes: &[u8], n: usize, size: (u32, u32)) {
    assert!(n < bytes.len(), "{n} of {}", bytes.len());
    assert_eq!(size_from_prefix(&bytes[..n]), Some(size), "from {n} bytes");
}

#[test]
fn prefix_tells_the_size() {
    use image::ImageFormat;
    tells(&encoded(640, 480, ImageFormat::Png), 1 << 10, (640, 480));
    tells(&encoded(200, 100, ImageFormat::Gif), 1 << 10, (200, 100));
    tells(&encoded(300, 200, ImageFormat::WebP), 1 << 10, (300, 200));
    let jxl = std::fs::read("tests/fixtures/pictures/small.jxl").unwrap();
    tells(&jxl, 16, (16, 12));
    // a JPEG whose size comes after 100 KiB of APP1 (EXIF) blocks: still told within the prefix read
    let jpeg = encoded(640, 480, ImageFormat::Jpeg);
    let app1 = |len: u16| {
        let mut b = vec![0xFF, 0xE1];
        b.extend_from_slice(&len.to_be_bytes());
        b.extend(std::iter::repeat_n(0u8, usize::from(len) - 2));
        b
    };
    let mut big = jpeg[..2].to_vec();
    big.extend(app1(0xFFFF));
    big.extend(app1(0x9000));
    big.extend_from_slice(&jpeg[2..]);
    assert!(big.len() - jpeg.len() > 100 << 10);
    tells(&big, (100 << 10) + (4 << 10), (640, 480));
    const { assert!((100 << 10) + (4 << 10) < SIZE_PREFIX) };
    assert_eq!(
        size_from_prefix(&big[..90 << 10]),
        None,
        "inside the EXIF block: not yet"
    );
}

/// `downloads.smallest`: a picture under it is stopped once its first bytes tell its size (one request, most of it
/// never sent, nothing on disk) and Details says so; one over it downloads through that same request.
#[tokio::test]
async fn smallest_stops_reading_a_small_picture() {
    use mezzotint_core::download::job::{TOO_SMALL, failed_pictures, summarize};
    use mezzotint_core::download::own_prefs::Smallest;
    let e = env().await;
    *e.ctx.smallest.lock().unwrap() = Smallest {
        long_side: Some(800),
        ..Smallest::default()
    };
    let small = "/sized/640x480.png";
    let mut it = e.item(0, &[small]);
    assert_eq!(e.download(&mut it).await.unwrap(), None);
    assert_eq!(it.status, ItemStatus::Filtered);
    assert_eq!(
        (it.width, it.height, it.error.as_deref()),
        (Some(640), Some(480), Some(TOO_SMALL))
    );
    assert_eq!(e.hits(small), 1);
    let whole = mezzotint_fake_site::noise_png(640, 480).len() as u64;
    assert!(e.site.streamed() < whole / 2, "{} of {whole} sent", e.site.streamed());
    assert!(e.files("g").is_empty() && e.pieces().is_empty(), "{:?}", e.pieces());
    let mut j = job("g");
    j.items.push(it);
    assert_eq!(summarize(&j).counts.too_small, 1);
    let (listed, total) = failed_pictures(&j);
    assert_eq!((listed[0].why().as_str(), total), ("Too small (640 × 480)", 1));

    let big = "/sized/1000x800.png";
    let mut it = e.item(1, &[big]);
    let saved = e.download(&mut it).await.unwrap().unwrap();
    assert_eq!(
        (it.status, it.width, it.height),
        (ItemStatus::Saved, Some(1000), Some(800))
    );
    assert_eq!(e.hits(big), 1, "the same request carried on");
    assert_eq!(e.files("g"), [saved]);
    assert!(e.pieces().is_empty());
}

/// The environment naming the galleries folder a test's settings give as `imagesDir`, if any.
fn images_env(settings: &Value) -> impl Fn(&str) -> Option<String> + use<> {
    let images = settings.get("imagesDir").and_then(Value::as_str).map(String::from);
    move |k: &str| images.clone().filter(|_| k == "MEZZOTINT_IMAGES_DIR")
}
