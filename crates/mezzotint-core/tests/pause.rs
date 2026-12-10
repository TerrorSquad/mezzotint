//! Pause everything (ADR 0022): one more hold in the download hours' gate. Downloads and subscription checks wait
//! (a picture already coming finishes, nothing new is asked for), every Find read stops and new ones are refused,
//! and a held check is no failure. `downloads.pauseAll` in prefs.json holds an engine from its start.
#![allow(clippy::unwrap_used)]

use jiff::ToSpan;
use jiff::tz::TimeZone;
use mezzotint_core::download::favourites::FindHow;
use mezzotint_core::download::job::JobStatus;
use mezzotint_core::download::own_prefs::{self, DownloadPrefs, Smallest};
use mezzotint_core::download::queue::{Downloads, Env, PAUSED};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const SLOW: &str = "/showfavorites.php?userid=30&folderid=slow";

fn no_env(_: &str) -> Option<String> {
    None
}

struct E {
    // dropped first: the engine stops before the site and the folder go
    dl: Arc<Downloads>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

/// The fake site and an empty plain library; `settings` over tiny gaps, and `prefs` written as prefs.json before the
/// engine starts.
fn engine_with(settings: &serde_json::Value, prefs: Option<&serde_json::Value>) -> E {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let mut s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "minFreeMB": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    if let Some(p) = prefs {
        std::fs::create_dir_all(data.join("mezzotint")).unwrap();
        std::fs::write(data.join("mezzotint/prefs.json"), p.to_string()).unwrap();
    }
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), &env).unwrap();
    E {
        dl,
        lib,
        site,
        data,
        _rt: rt,
        _d: d,
    }
}

fn engine(prefs: Option<&serde_json::Value>) -> E {
    engine_with(&json!({}), prefs)
}

impl E {
    /// One minute tick, as the engine's ticker runs it.
    fn tick(&self) {
        let now = jiff::ZonedDateTime::now();
        self.dl.auto_retry_due(&now);
        self.dl.watch_due(&now);
    }
}

fn wait_for(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn pause_holds_jobs() {
    let e = engine(None);
    assert!(!e.dl.paused_all(), "off by default");
    e.dl.set_paused_all(true);
    assert!(e.dl.paused_all());
    let id = e.dl.add(&[e.site.url("/g/held-3-800-0")]).remove(0).unwrap().id;
    std::thread::sleep(Duration::from_millis(500));
    assert!(e.site.hits().is_empty(), "no request while paused: {:?}", e.site.hits());
    assert!(!e.dl.wait_idle(Duration::from_millis(100)), "held, not done");
    e.dl.set_paused_all(false);
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    assert_eq!(e.dl.job(&id).unwrap().status, JobStatus::Done);
    assert!(!e.site.hits().is_empty());
}

/// Paused mid-gallery: the pictures already coming finish and are saved, no request starts after (one waiting for
/// its gap in the site's lane neither), and Resume carries the gallery on to the end.
#[test]
fn pause_holds_running() {
    let e = engine_with(&json!({ "imageDelayMs": 800 }), None);
    let id = e.dl.add(&[e.site.url("/g/run-6-800-400")]).remove(0).unwrap().id;
    let pictures = || {
        e.site
            .hits()
            .iter()
            .filter(|h| h.path_and_query.starts_with("/p/"))
            .count()
    };
    wait_for("the first picture asked for", || pictures() > 0);
    e.dl.set_paused_all(true);
    // a request past its last check as the pause landed may still arrive: counted once what came is saved
    wait_for("the pictures in flight saved", || {
        e.dl.snapshot()[0].counts.saved == pictures() as u64
    });
    let (asked, all) = (pictures(), e.site.hits().len());
    assert!(asked < 6, "paused before the end: {asked}");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(e.site.hits().len(), all, "no request after the pause");
    assert_eq!(e.dl.snapshot()[0].status, JobStatus::Running, "held, not stopped");
    e.dl.set_paused_all(false);
    assert!(e.dl.wait_idle(Duration::from_secs(60)));
    let job = e.dl.job(&id).unwrap();
    assert_eq!((job.status, e.dl.snapshot()[0].counts.saved), (JobStatus::Done, 6u64));
}

/// A Find read running is stopped (what it read is kept), and a new one, or a listing's read, is refused with the
/// reason until resumed.
#[test]
fn pause_stops_find() {
    let e = engine(None);
    e.site.set(|k| k.photo_delay = Duration::from_millis(500));
    let read = e.dl.find(&e.site.url(SLOW), FindHow::default()).unwrap();
    wait_for("the read under way", || !e.site.hits_to(SLOW).is_empty());
    e.dl.set_paused_all(true);
    wait_for("the read stopped", || {
        e.dl.find_view(&read.id).is_some_and(|v| v.finished)
    });
    let v = e.dl.find_view(&read.id).unwrap();
    assert!(v.cancelled && v.error.is_none(), "stopped, not failed: {v:?}");
    std::thread::sleep(Duration::from_millis(200));
    let hits = e.site.hits().len();
    assert_eq!(e.dl.find(&e.site.url(SLOW), FindHow::default()).unwrap_err(), PAUSED);
    let carry = FindHow {
        carry_on: true,
        ..FindHow::default()
    };
    assert_eq!(e.dl.find(&e.site.url(SLOW), carry).unwrap_err(), PAUSED);
    assert_eq!(e.dl.read_listing(&e.site.url("/list/1")).unwrap_err(), PAUSED);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(e.site.hits().len(), hits, "nothing read while paused");
    e.dl.set_paused_all(false);
    let again = e.dl.find(&e.site.url(SLOW), carry).unwrap();
    assert_ne!(again.id, read.id, "a new read after Resume");
    wait_for("the read reading again", || e.site.hits().len() > hits);
}

/// A due check doesn't start while paused and isn't counted against its subscription; it runs at the first tick
/// after Resume. A listing check under way when the pause lands is stopped and stays due, as if it hadn't run.
#[test]
fn pause_holds_subscriptions() {
    let e = engine(None);
    let gallery = e.dl.watch(&e.site.url("/g/sub-2-800-0"), 6, false).unwrap();
    let sub = |id: &str| e.dl.watches().into_iter().find(|s| s.id == id).unwrap();
    let before = sub(&gallery);
    e.dl.set_paused_all(true);
    e.tick();
    std::thread::sleep(Duration::from_millis(300));
    assert!(e.site.hits().is_empty(), "{:?}", e.site.hits());
    assert!(e.dl.snapshot().is_empty(), "no check started");
    assert_eq!(sub(&gallery), before, "its schedule and failures as they were");
    e.dl.set_paused_all(false);
    e.tick();
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    let after = sub(&gallery);
    assert_eq!((after.fails, after.last_new), (0, Some(2)), "{after:?}");

    e.site.set(|k| k.photo_delay = Duration::from_millis(500));
    let listing = e.dl.watch(&e.site.url(SLOW), 6, false).unwrap();
    e.tick();
    wait_for("the listing check reading", || !e.site.hits_to(SLOW).is_empty());
    let before = sub(&listing);
    e.dl.set_paused_all(true);
    // the check's thread looks at its read about once a second
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(sub(&listing), before, "no outcome recorded: still due");
    e.tick();
    let hits = e.site.hits().len();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(e.site.hits().len(), hits);
    e.dl.set_paused_all(false);
    e.tick();
    wait_for("the check over", || sub(&listing).last_checked.is_some());
    let s = sub(&listing);
    assert_eq!((s.fails, s.paused), (0, false), "{s:?}");
}

/// Whether a stopped listing check is still due is asked of its read, not of the pause when the check's thread
/// looks (about once a second): a Resume within that second keeps it due, and a pause landing after the owner's own
/// Stop doesn't make it run again.
#[test]
fn pause_listing_check_asks_its_read() {
    let e = engine(None);
    e.site.set(|k| k.photo_delay = Duration::from_millis(500));
    let sub = |id: &str| e.dl.watches().into_iter().find(|s| s.id == id).unwrap();
    let listing = e.dl.watch(&e.site.url(SLOW), 6, false).unwrap();
    e.tick();
    wait_for("the listing check reading", || !e.site.hits_to(SLOW).is_empty());
    let before = sub(&listing);
    e.dl.set_paused_all(true);
    e.dl.set_paused_all(false);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(sub(&listing), before, "stopped by the pause: still due");
    let hits = e.site.hits().len();
    e.tick();
    wait_for("checked again", || e.site.hits().len() > hits);
    // the owner stops the check's read, and a pause lands before the check's thread looks
    let read = e.dl.find(&e.site.url(SLOW), FindHow::default()).unwrap();
    assert!(e.dl.find_stop(&read.id));
    e.dl.set_paused_all(true);
    wait_for("the owner's stop recorded", || sub(&listing).last_checked.is_some());
    e.dl.set_paused_all(false);
    let hits = e.site.hits().len();
    e.tick();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        e.site.hits().len(),
        hits,
        "an owner's Stop isn't run again after Resume"
    );
}

/// A night retry that falls due while paused isn't used up: it waits for the first tick after Resume.
#[test]
fn pause_holds_night_retries() {
    let e = engine(None);
    let id = e.dl.add(&[e.site.url("/w/x")]).remove(0).unwrap().id;
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    let at: jiff::Timestamp = e.dl.job(&id).unwrap().retry_at.unwrap().parse().unwrap();
    let due = at
        .to_zoned_datetime(TimeZone::system())
        .checked_add(1.minute())
        .unwrap();
    e.dl.set_paused_all(true);
    e.dl.auto_retry_due(&due);
    std::thread::sleep(Duration::from_millis(300));
    let job = e.dl.job(&id).unwrap();
    assert_eq!(
        (job.retries, job.retry_at.is_some()),
        (None, true),
        "not used up: {job:?}"
    );
    e.dl.set_paused_all(false);
    e.dl.auto_retry_due(&due);
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    assert_eq!(e.dl.job(&id).unwrap().retries, Some(1));
}

/// `downloads.pauseAll` in prefs.json holds the engine from its start: a job left queued makes no request.
#[test]
fn pause_read_at_start() {
    let e = engine(Some(&json!({ "downloads": { "pauseAll": true, "maxKbps": 64 } })));
    assert!(e.dl.paused_all());
    e.dl.add(&[e.site.url("/g/start-2-800-0")]).remove(0).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(e.site.hits().is_empty());
    assert_eq!(own_prefs::read(&e.lib).unwrap().max_kbps, Some(64));
    assert!(e.data.join("mezzotint/prefs.json").exists());
}

/// `downloads.pagesPerMinute` and `picturesPerMinute` reach the engine at its start (one out of bounds counts as no
/// limit), and `apply_prefs` changes them live.
#[test]
fn requests_a_minute_read_at_start() {
    let e = engine(Some(
        &json!({ "downloads": { "pagesPerMinute": 30, "picturesPerMinute": 99_999 } }),
    ));
    assert_eq!(e.dl.request_gaps(), (2000, 0));
    e.dl.apply_prefs(&DownloadPrefs {
        pictures_per_minute: Some(120),
        ..DownloadPrefs::default()
    });
    assert_eq!(e.dl.request_gaps(), (0, 500));
}

/// `downloads.smallest` reaches the engine at its start, and `apply_prefs` changes it live.
#[test]
fn smallest_read_at_start() {
    let e = engine(Some(
        &json!({ "downloads": { "smallest": { "longSide": 1920, "height": 0 } } }),
    ));
    assert_eq!(
        e.dl.smallest(),
        Smallest {
            long_side: Some(1920),
            width: None,
            height: Some(0),
        }
    );
    e.dl.apply_prefs(&DownloadPrefs::default());
    assert!(e.dl.smallest().is_off());
}

#[test]
fn own_prefs_lenient() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images")).unwrap();
    std::fs::create_dir_all(d.path().join("mezzotint")).unwrap();
    let lib = OpenLibrary::open(d.path().to_path_buf(), &no_env, None).unwrap();
    let file = d.path().join("mezzotint/prefs.json");
    assert_eq!(own_prefs::read(&lib).unwrap(), DownloadPrefs::default(), "missing");
    let table = [
        // milestone 20's file: no pauseAll
        (
            json!({ "blur": true, "downloads": { "maxKbps": 500, "hours": [22, 6] } }),
            DownloadPrefs {
                max_kbps: Some(500),
                hours: Some([22, 6]),
                pause_all: false,
                ..DownloadPrefs::default()
            },
        ),
        // a bad field keeps its default, the others are read
        (
            json!({ "downloads": { "maxKbps": "fast", "hours": [1, 2], "pauseAll": true, "newer": 1 } }),
            DownloadPrefs {
                max_kbps: None,
                hours: Some([1, 2]),
                pause_all: true,
                ..DownloadPrefs::default()
            },
        ),
        (json!({ "downloads": { "pauseAll": "yes" } }), DownloadPrefs::default()),
        (json!({ "downloads": [1, 2] }), DownloadPrefs::default()),
        (json!([1]), DownloadPrefs::default()),
    ];
    for (raw, want) in table {
        std::fs::write(&file, raw.to_string()).unwrap();
        assert_eq!(own_prefs::read(&lib).unwrap(), want, "{raw}");
    }
    std::fs::write(&file, "{nope").unwrap();
    assert_eq!(own_prefs::read(&lib).unwrap(), DownloadPrefs::default(), "not JSON");

    // sealed with the key in use; with another key it is an error, never a default
    let k = Key::parse(K1).unwrap();
    std::fs::write(
        d.path().join("key-check"),
        seal(mezzotint_core::key::CHECK_TEXT, k.content()),
    )
    .unwrap();
    let keyed = OpenLibrary::open(d.path().to_path_buf(), &no_env, Some(Key::parse(K1).unwrap())).unwrap();
    let raw = json!({ "downloads": { "pauseAll": true } }).to_string();
    write_stored(&file, raw.as_bytes(), Some(&k)).unwrap();
    assert!(own_prefs::read(&keyed).unwrap().pause_all);
    let e = own_prefs::read(&lib).unwrap_err().to_string();
    assert!(
        e.contains("prefs.json"),
        "sealed, read without its key: an error naming the file: {e}"
    );
}

/// A picture held back as too small comes back when the smallest picture no longer keeps it out: the same address
/// added again fetches it (one request) and its row stops counting it; while it is still too small, it is asked for
/// nothing.
#[test]
fn too_small_comes_back_when_allowed() {
    let e = engine(Some(&json!({ "downloads": { "smallest": { "width": 1000 } } })));
    let url = e.site.url("/g/tiny-1-640-0");
    let pictures = || {
        e.site
            .hits()
            .iter()
            .filter(|h| h.path_and_query.starts_with("/p/"))
            .count()
    };
    let id = e.dl.add(std::slice::from_ref(&url)).remove(0).unwrap().id;
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    let row = |e: &E| e.dl.snapshot().into_iter().find(|s| s.id == id).unwrap().counts;
    assert_eq!((row(&e).too_small, row(&e).saved), (1, 0));
    assert_eq!(pictures(), 1);
    // still too small: added again, nothing asked for
    e.dl.add(std::slice::from_ref(&url));
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    assert_eq!((row(&e).too_small, pictures()), (1, 1));
    e.dl.apply_prefs(&DownloadPrefs::default());
    e.dl.add(std::slice::from_ref(&url));
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    assert_eq!((row(&e).too_small, row(&e).saved), (0, 1));
    assert_eq!(pictures(), 2, "one request for it");
}
