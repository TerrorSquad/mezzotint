//! Settings › Downloads' engine settings (`prefs.json` `downloads`, `own_prefs::DownloadPrefs`): each round-trips
//! through the file, reaches the engine as it starts and at once through `apply_prefs`, and none can make Mezzotint
//! ask a site faster than its built-in pace.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::favourites::FindHow;
use mezzotint_core::download::own_prefs::{self, DownloadPrefs, field_by_field};
use mezzotint_core::download::pace::{LIMITS, Pace};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::download::settings::{DownloadSettings, RetryMode};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct E {
    // dropped first: the engine stops before the site and the folder go
    dl: Arc<Downloads>,
    site: Site,
    data: PathBuf,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

/// The fake site, an empty plain library with tiny gaps, and `prefs` as prefs.json before the engine starts.
fn engine(prefs: &Value) -> E {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    let base = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), base.to_string().as_bytes(), None).unwrap();
    std::fs::write(data.join("mezzotint/prefs.json"), prefs.to_string()).unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib, &env).unwrap();
    E {
        dl,
        site,
        data,
        _rt: rt,
        _d: d,
    }
}

fn every_setting() -> DownloadPrefs {
    DownloadPrefs {
        galleries_at_once: Some(2),
        galleries_per_site: Some(2),
        slow_down: true,
        webp: true,
        strip_exif: true,
        skip_similar: Some(6),
        max_video_mb: Some(512),
        min_free_gb: Some(5),
        ask_pictures: Some(0),
        ask_mb: Some(250),
        retry_mode: Some(RetryMode::Always),
        retry_hours: Some([22, 5]),
        retry_every_min: Some(30),
        retry_tries: Some(3),
        skip_words: vec!["sketch".into()],
        only_words: vec!["landscape".into(), "sea".into()],
        ..DownloadPrefs::default()
    }
}

#[test]
fn settings_round_trip_through_prefs_json() {
    let p = every_setting();
    let raw = serde_json::to_value(&p).unwrap();
    assert_eq!(raw["retryMode"], "always");
    assert_eq!(raw["minFreeGb"], 5);
    assert_eq!(raw["skipWords"], json!(["sketch"]));
    assert_eq!(field_by_field::<DownloadPrefs>(raw.clone()), p);
    // an engine started on the file has every one, and an unknown key beside them costs nothing
    let mut downloads = raw;
    downloads["fromANewerVersion"] = json!(true);
    let e = engine(&json!({ "downloads": downloads }));
    let s = e.dl.settings();
    assert_eq!((s.galleries_at_once, s.galleries_per_site), (2, 2));
    assert!(s.auto_slow_down && s.convert_to_webp && s.strip_exif);
    assert_eq!((s.skip_similar, s.max_video_mb, s.min_free_mb), (6, 512, 5 * 1024));
    assert_eq!((s.confirm_pictures, s.confirm_mb), (0, 250));
    let r = s.auto_retry;
    assert_eq!(
        (r.mode, r.from, r.to, r.every_min, r.max_tries),
        (RetryMode::Always, 22, 5, 30, 3)
    );
    assert_eq!(
        (s.skip_words, s.only_words),
        (vec!["sketch".to_string()], vec!["landscape".into(), "sea".into()])
    );
    assert_eq!(e.dl.min_free_mb(), 5 * 1024);
    assert_eq!(e.dl.retry_window(), None, "any time: not held to the night");
}

/// None set: the built-in settings, as before the settings existed.
#[test]
fn settings_unset_keep_the_built_in() {
    let base = DownloadSettings {
        convert_to_webp: true,
        ..DownloadSettings::default()
    };
    let shipped = DownloadSettings {
        auto_slow_down: true, // the one built-in a fresh library turns on
        ..base.clone()
    };
    assert_eq!(DownloadPrefs::default().over(base.clone()), shipped);
    // empty words and blank ones are no list
    let p = DownloadPrefs {
        skip_words: vec![" ".into(), String::new()],
        ..DownloadPrefs::default()
    };
    assert_eq!(p.over(DownloadSettings::default()).skip_words, Vec::<String>::new());
}

/// Hand-edited out of bounds: clamped, and nothing here makes a site's gaps shorter or asks more than four of its
/// pictures at once.
#[test]
fn settings_clamped_never_faster() {
    let wild: DownloadPrefs = field_by_field(json!({
        "galleriesAtOnce": 99, "galleriesPerSite": 0, "skipSimilar": 64, "maxVideoMb": 1,
        "minFreeGb": 0, "retryEveryMin": 1, "retryTries": 0, "retryHours": [3, 3],
        "pageDelayMs": 0, "imageDelayMs": 0, "imageConcurrency": 64,
    }));
    let built_in = DownloadSettings::default();
    let s = wild.over(built_in.clone());
    assert_eq!((s.galleries_at_once, s.galleries_per_site), (6, 1));
    assert_eq!((s.skip_similar, s.max_video_mb, s.min_free_mb), (12, 16, 1024));
    assert_eq!((s.auto_retry.every_min, s.auto_retry.max_tries), (15, 1));
    assert_eq!(
        (s.auto_retry.from, s.auto_retry.to),
        (built_in.auto_retry.from, built_in.auto_retry.to),
        "no window: kept"
    );
    assert_eq!(
        (s.page_delay_ms, s.image_delay_ms),
        (built_in.page_delay_ms, built_in.image_delay_ms)
    );
    let own = BTreeMap::new();
    let pace = Pace {
        settings: &s,
        own: &own,
        hints: None,
    };
    assert!(pace.pictures_at_once("a.com") <= LIMITS.image_concurrency);
    // the most anything here allows: every gallery from one site shares its one lane
    let fastest = DownloadPrefs {
        galleries_at_once: Some(u32::MAX),
        galleries_per_site: Some(u32::MAX),
        ..DownloadPrefs::default()
    }
    .over(built_in);
    assert_eq!((fastest.galleries_at_once, fastest.galleries_per_site), (6, 3));
}

/// Changed in Settings: the running engine has it at once, and a retry window turned to night says so.
#[test]
fn settings_applied_at_once() {
    let e = engine(&json!({}));
    assert!(!e.dl.settings().strip_exif);
    let p = DownloadPrefs {
        strip_exif: true,
        min_free_gb: Some(20),
        retry_mode: Some(RetryMode::Night),
        retry_hours: Some([2, 5]),
        ..DownloadPrefs::default()
    };
    e.dl.apply_prefs(&p);
    assert!(e.dl.settings().strip_exif);
    assert_eq!(e.dl.min_free_mb(), 20 * 1024);
    assert_eq!(e.dl.retry_window(), Some((2, 5)));
    e.dl.apply_prefs(&DownloadPrefs {
        retry_mode: Some(RetryMode::Off),
        ..p
    });
    assert_eq!(e.dl.retry_window(), None);
    e.dl.apply_prefs(&DownloadPrefs::default());
    let s = e.dl.settings();
    assert!(!s.strip_exif);
    assert_eq!(s.auto_retry, DownloadSettings::default().auto_retry);
}

/// **Convert to WebP** on: a downloaded gallery's pictures are stored as WebP.
#[test]
fn settings_webp_stores_webp() {
    let e = engine(&json!({ "downloads": { "webp": true } }));
    e.dl.add(&[e.site.url("/g/w-2-800-0")]).remove(0).unwrap();
    assert!(e.dl.wait_idle(Duration::from_secs(30)), "{:?}", e.dl.snapshot());
    let mut pictures = Vec::new();
    for g in std::fs::read_dir(e.data.join("images")).unwrap() {
        let g = g.unwrap().path();
        if g.is_dir() && !g.file_name().unwrap().to_string_lossy().starts_with('.') {
            for f in std::fs::read_dir(g).unwrap() {
                let name = f.unwrap().file_name().to_string_lossy().to_string();
                if !std::path::Path::new(&name)
                    .extension()
                    .is_some_and(|x| x == "json" || x == "txt")
                {
                    pictures.push(name);
                }
            }
        }
    }
    assert_eq!(pictures.len(), 2, "{pictures:?}");
    assert!(
        pictures
            .iter()
            .all(|p| std::path::Path::new(p).extension().is_some_and(|x| x == "webp")),
        "{pictures:?}"
    );
}

/// **Skip titles with**: Find leaves a gallery whose title has the word unticked, so it isn't downloaded.
#[test]
fn settings_skip_words_reach_find() {
    let e = engine(&json!({ "downloads": { "skipWords": ["Second"] } }));
    let id =
        e.dl.find(
            &e.site.url("/organizer/10/name"),
            FindHow {
                carry_on: false,
                retry: false,
            },
        )
        .unwrap()
        .id
        .clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    let v = loop {
        let v = e.dl.find_view(&id).unwrap();
        if v.finished {
            break v;
        }
        assert!(Instant::now() < deadline, "timed out: {v:?}");
        std::thread::sleep(Duration::from_millis(5));
    };
    let skipped: Vec<Option<&str>> = v
        .galleries
        .iter()
        .filter(|g| g.skipped.is_some())
        .map(|g| g.title.as_deref())
        .collect();
    assert_eq!(skipped, [Some("Second")], "{v:?}");
}

/// The window and the CLI read the same `downloads`.
#[test]
fn settings_read_alike() {
    let e = engine(&json!({ "downloads": { "stripExif": true, "galleriesAtOnce": 4 } }));
    let lib = OpenLibrary::open(e.data.clone(), &|_: &str| None, None).unwrap();
    let p = own_prefs::read(&lib).unwrap();
    assert!(p.strip_exif);
    assert_eq!(p.over(DownloadSettings::default()).galleries_at_once, 4);
    assert_eq!(e.dl.settings().galleries_at_once, 4);
}

/// A downloaded picture is hashed as it arrives, from the bytes stored (WebP here, converted on the way), so the first
/// look search or Duplicates finds every one already hashed and decodes none, and the hash is the stored file's.
#[test]
fn downloads_hash_as_they_arrive() {
    use mezzotint_core::download::Stop;
    use mezzotint_core::download::similar::{DHASHED, near_index};
    use std::sync::atomic::Ordering;
    let e = engine(&json!({ "downloads": { "webp": true } }));
    e.dl.add(&[e.site.url("/g/w-2-800-0")]).remove(0).unwrap();
    assert!(e.dl.wait_idle(Duration::from_secs(30)), "{:?}", e.dl.snapshot());
    e.dl.shutdown();
    let lib = OpenLibrary::open(e.data.clone(), &|_: &str| None, None).unwrap();
    let before = DHASHED.load(Ordering::Relaxed);
    let near = near_index(&lib, 4, &Stop::new()).unwrap().unwrap();
    assert_eq!(
        DHASHED.load(Ordering::Relaxed),
        before,
        "nothing hashed: both arrived hashed"
    );
    assert_eq!(near.pictures.len(), 2);
    for p in &near.pictures {
        let stored = std::fs::read(e.data.join("images").join(&p.gallery).join(&p.file)).unwrap();
        assert_eq!(
            mezzotint_core::thumbs::dhash(&stored).as_deref(),
            Some(p.hash.as_str()),
            "{}",
            p.file
        );
    }
}
