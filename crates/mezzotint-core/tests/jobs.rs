//! The download queue against the local fake site: jobs that run, persist, come back after a restart, stop, resume,
//! retry and go; the limits on galleries at once; asking first; a bot check pausing its site; the night retry; an
//! address already in the library; an unplugged folder; encryption; and the job file's shape.
#![allow(clippy::unwrap_used)]

use jiff::ZonedDateTime;
use jiff::tz::TimeZone;
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::job::{
    Ask, FailReason, ItemStatus, JobStatus, JobSummary, job_id, plain_error, status_words,
};
use mezzotint_core::download::meta::read_meta;
use mezzotint_core::download::queue::{Action, Downloads, Env, IN_TRASH, PICTURES_AT_ONCE};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use mezzotint_core::thumbs::{Size, thumb_path};
use mezzotint_fake_site::{Fault, Site, start};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// The engine's environment: the fake site is on the loopback, which the guard lets through only with this.
fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

struct T {
    // dropped first: the engine stops before the site and the folder go
    dl: Option<Arc<Downloads>>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    key: Option<Key>,
    rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

/// A temp library (sealed with `key`), the fake site on 127.0.0.1, tiny gaps and retries; `settings` adds to
/// the test settings (`test-downloads.json`).
fn setup_with(settings: &Value, key: Option<&str>) -> T {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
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
    write_settings(&data, key.as_ref(), settings);
    let lib = Arc::new(OpenLibrary::open(data.clone(), &images_env(settings), parse()).unwrap());
    let dl = Downloads::start(lib.clone(), &env()).unwrap();
    T {
        dl: Some(dl),
        lib,
        site,
        data,
        key,
        rt,
        _d: d,
    }
}

fn setup(settings: &Value) -> T {
    setup_with(settings, None)
}

fn write_settings(data: &Path, key: Option<&Key>, settings: &Value) {
    let mut s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), key).unwrap();
}

impl T {
    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    fn url(&self, path: &str) -> String {
        self.site.url(path)
    }

    /// Adds one address and gives its job's id.
    fn add(&self, path: &str) -> String {
        self.dl().add(&[self.url(path)]).remove(0).unwrap().id
    }

    fn idle(&self) {
        assert!(
            self.dl().wait_idle(Duration::from_secs(30)),
            "{:?}",
            self.dl().snapshot()
        );
    }

    fn summary(&self, id: &str) -> JobSummary {
        self.dl().snapshot().into_iter().find(|s| s.id == id).unwrap()
    }

    fn name(&self, id: &str) -> String {
        self.dl().job(id).unwrap().name.unwrap()
    }

    /// Requests for pictures (`/p/…`).
    fn picture_hits(&self) -> usize {
        self.site
            .hits()
            .iter()
            .filter(|h| h.path_and_query.starts_with("/p/"))
            .count()
    }

    fn job_file(&self, id: &str) -> PathBuf {
        self.data.join("mezzotint/jobs").join(format!("{id}.json"))
    }
}

/// Waits (polling, briefly) until `f` holds.
fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// When requests for a gallery's seed first and last reached the site.
fn window(site: &Site, seed: &str) -> (Instant, Instant) {
    let mark = format!("/{seed}-");
    let at: Vec<Instant> = site
        .hits()
        .into_iter()
        .filter(|h| h.path_and_query.contains(&mark))
        .map(|h| h.at)
        .collect();
    (*at.iter().min().unwrap(), *at.iter().max().unwrap())
}

fn one_after_another(a: (Instant, Instant), b: (Instant, Instant)) -> bool {
    a.1 < b.0 || b.1 < a.0
}

#[test]
fn add_downloads_gallery() {
    let t = setup(&json!({}));
    let id = t.add("/g/a-6-800-0");
    t.idle();
    let s = t.summary(&id);
    assert_eq!(
        (s.status, s.counts.saved, s.counts.total),
        (JobStatus::Done, 6, 6),
        "{s:?}"
    );
    let name = t.name(&id);
    let meta = read_meta(t.lib.paths(), None, &name).unwrap();
    let offsets: Vec<u64> = meta.files.iter().map(|f| f["offset"].as_u64().unwrap()).collect();
    assert_eq!(offsets, [0, 1, 2, 3, 4, 5]);
    assert_eq!(meta.sources.len(), 1);
    assert_eq!(meta.sources[0]["url"], json!(t.url("/g/a-6-800-0")));
    assert!(
        t.lib
            .galleries()
            .unwrap()
            .iter()
            .any(|g| g.name == name && g.count == 6),
        "indexed"
    );
    for f in &meta.files {
        let thumb = thumb_path(t.lib.paths(), &name, f["file"].as_str().unwrap(), Size::Normal);
        assert!(thumb.exists(), "{thumb:?}");
    }
}

#[test]
fn add_same_address_reuses_job() {
    let t = setup(&json!({}));
    let id = t.add("/g/a-4-800-0");
    t.idle();
    let fetched = t.picture_hits();
    assert_eq!(fetched, 4);
    let again = t.dl().add(&[t.url("/g/a-4-800-0")]).remove(0).unwrap();
    assert_eq!((again.id.as_str(), again.existed), (id.as_str(), true));
    t.idle();
    assert_eq!(t.dl().snapshot().len(), 1, "no new job");
    assert_eq!(t.picture_hits(), fetched, "no picture fetched again");
    assert_eq!(t.summary(&id).status, JobStatus::Done);
    assert!(t.dl().add(&["ftp://a.com/g".into()])[0].is_err(), "only web addresses");
}

#[test]
fn galleries_at_once_and_per_site() {
    // pictures one at a time, so a gallery's requests span its whole run
    // one gallery at a time in all: two sites, still one after the other
    let t = setup(&json!({ "galleriesAtOnce": 1, "imageConcurrency": 1 }));
    let other = t.rt.block_on(start("localhost"));
    t.dl().add(&[t.url("/g/a-3-800-60"), other.url("/g/b-3-800-60")]);
    t.idle();
    assert!(one_after_another(window(&t.site, "a"), window(&other, "b")));

    // one at a time per site: two sites side by side, two on one site one after the other
    let t = setup(&json!({ "galleriesAtOnce": 3, "galleriesPerSite": 1, "imageConcurrency": 1 }));
    let other = t.rt.block_on(start("localhost"));
    t.dl().add(&[
        t.url("/g/c-3-800-60"),
        other.url("/g/d-3-800-60"),
        t.url("/g/e-3-800-60"),
    ]);
    t.idle();
    let (c, d, e) = (window(&t.site, "c"), window(&other, "d"), window(&t.site, "e"));
    let t0 = c.0.min(d.0).min(e.0);
    assert!(
        !one_after_another(c, d),
        "side by side: c {:?} d {:?} e {:?}",
        (c.0 - t0, c.1 - t0),
        (d.0 - t0, d.1 - t0),
        (e.0 - t0, e.1 - t0)
    );
    assert!(one_after_another(c, e), "one site, one after the other");
    assert!(t.dl().snapshot().iter().all(|s| s.status == JobStatus::Done));
}

#[test]
fn jobs_resume_after_restart() {
    // one picture at a time, each half sent then the rest a moment later
    let mut t = setup(&json!({ "imageConcurrency": 1 }));
    t.site.set(|k| k.trickle = Some(Duration::from_millis(200)));
    let id = t.add("/g/r-6-800-0");
    // the picture on its way when the app closes has its first half kept in a piece
    let piece = || {
        std::fs::read_dir(t.data.join("mezzotint/partial"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.path().extension().is_none() && e.metadata().is_ok_and(|m| m.len() > 0))
    };
    until("3 saved and the next one half there", || {
        t.summary(&id).counts.saved >= 3 && piece()
    });
    t.dl.take().unwrap().shutdown();
    let saved: Value = serde_json::from_slice(&std::fs::read(t.job_file(&id)).unwrap()).unwrap();
    assert_eq!(saved["status"], json!("queued"), "parked until the next start");
    t.dl = Some(Downloads::start(t.lib.clone(), &env()).unwrap());
    t.idle();
    let s = t.summary(&id);
    assert_eq!((s.status, s.counts.saved), (JobStatus::Done, 6), "{s:?}");
    let mut cut = 0;
    for i in 0..6 {
        let path = format!("/p/r-{i}-800-0.{}", ["jpeg", "png", "webp"][i % 3]);
        let hits = t.site.hits_to(&path);
        if hits.len() == 2 {
            cut += 1;
            assert_eq!(hits[0].header("range"), None);
            assert!(hits[1].header("range").unwrap().starts_with("bytes="), "{path} resumed");
        } else {
            assert_eq!(hits.len(), 1, "{path} fetched once");
        }
    }
    assert_eq!(cut, 1, "only the picture cut mid-way is asked again");
}

#[test]
fn stop_resume_retry_remove() {
    let t = setup(&json!({ "imageConcurrency": 1 }));
    // Stop, then Resume finishes
    let id = t.add("/g/s-6-800-120");
    until("one saved", || t.summary(&id).counts.saved >= 1);
    assert!(t.dl().act(&id, Action::Stop));
    t.idle();
    let s = t.summary(&id);
    assert_eq!(s.status, JobStatus::Stopped);
    assert!(s.counts.saved < 6);
    assert!(t.dl().act(&id, Action::Resume));
    t.idle();
    let s = t.summary(&id);
    assert_eq!((s.status, s.counts.saved), (JobStatus::Done, 6));

    // Retry resets a failed picture, which fails again
    let broken = t.add("/g/broken-3-800-0");
    t.idle();
    assert_eq!(t.summary(&broken).counts.failed, 1);
    let item = t.dl().job(&broken).unwrap().items[1].clone();
    assert_eq!((item.status, item.attempts), (ItemStatus::Failed, 3));
    assert!(t.dl().act(&broken, Action::Retry));
    let item = t.dl().job(&broken).unwrap().items[1].clone();
    assert_eq!((item.status, item.attempts), (ItemStatus::Pending, 0), "reset");
    t.idle();
    assert_eq!(t.summary(&broken).counts.failed, 1);
    assert_eq!(t.site.hits_to("/p/broken-1-800-0.png").len(), 2, "asked again once");

    // Remove drops the record; the pictures stay
    let name = t.name(&id);
    assert!(t.job_file(&id).exists());
    assert!(t.dl().act(&id, Action::Remove));
    assert!(!t.job_file(&id).exists());
    assert!(t.dl().job(&id).is_none());
    assert_eq!(t.lib.pictures(&name).unwrap().len(), 6);
    assert!(!t.dl().act(&id, Action::Resume), "gone");
}

#[test]
fn confirm_asks_then_yes() {
    let t = setup(&json!({ "confirmPictures": 5, "confirmMB": 0 }));
    let id = t.add("/g/c-30-800-0");
    t.idle();
    let s = t.summary(&id);
    assert_eq!(s.status, JobStatus::Stopped);
    assert_eq!(
        s.confirm,
        Some(Ask {
            pictures: 30,
            bytes: None
        })
    );
    assert_eq!(t.picture_hits(), 0, "nothing fetched before the yes");
    assert_eq!(s.retry_at, None, "never tried again by itself without asking");
    assert!(t.dl().act(&id, Action::Resume));
    t.idle();
    let s = t.summary(&id);
    assert_eq!((s.status, s.counts.saved, s.confirm), (JobStatus::Done, 30, None));
}

/// The place of the first request to `path` (a prefix) among all of them.
fn first_hit(t: &T, path: &str) -> usize {
    let hits = t.site.hits();
    hits.iter().position(|h| h.path_and_query.starts_with(path)).unwrap()
}

/// A gallery's pictures start while its later pages are still to be read, by the page reader and by a definition's
/// walk; each is asked for once and keeps the site's order.
#[test]
fn pictures_start_before_the_last_page() {
    let t = setup(&json!({ "pageDelayMs": 250 }));
    let id = t.add("/grow/early-12");
    t.idle();
    assert_eq!(
        (t.summary(&id).status, t.summary(&id).counts.saved),
        (JobStatus::Done, 12)
    );
    assert!(first_hit(&t, "/p/early-") < first_hit(&t, "/grow/early-12?page=3"));
    assert_eq!(t.picture_hits(), 12, "each once");
    let job = t.dl().job(&id).unwrap();
    for (i, it) in job.items.iter().enumerate() {
        assert_eq!(it.item.offset as usize, i);
        assert!(it.src.as_deref().unwrap().contains(&format!("/p/early-{i}-")), "{it:?}");
    }
    assert!(job.complete);

    let def = r#"format = 1
id = "album-api"
name = "Album API"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/album/(?<album>\d+)$']

[list]
url = "{origin}/api/album/{album}/photos?page={page}"
json = ["photos[*]"]
full = ["file_url"]
"#;
    t.dl().save_site(def, None).unwrap();
    let id = t.add("/album/21");
    t.idle();
    assert_eq!(t.summary(&id).counts.saved, 21, "{:?}", t.summary(&id));
    assert!(first_hit(&t, "/p/album21-") < first_hit(&t, "/api/album/21/photos?page=3"));
}

/// A later page failing keeps what the earlier ones brought; a retry fetches only the rest.
#[test]
fn late_page_failure_keeps_pictures() {
    let t = setup(&json!({ "pageDelayMs": 250 }));
    t.site.set(|k| k.grow.fail_from = Some(3));
    let id = t.add("/grow/cut-12");
    t.idle();
    let s = t.summary(&id);
    assert_eq!(s.status, JobStatus::Failed);
    assert!(s.counts.saved >= 3, "{s:?}");
    assert!(!t.dl().job(&id).unwrap().complete);
    t.site.set(|k| k.grow.fail_from = None);
    assert!(t.dl().act(&id, Action::Retry));
    t.idle();
    assert_eq!(
        (t.summary(&id).status, t.summary(&id).counts.saved),
        (JobStatus::Done, 12)
    );
    assert_eq!(t.picture_hits(), 12, "none asked for twice");
}

/// A gallery that states no total and grows past the size that asks first: the pictures before it are kept, the
/// question comes with the whole count, and a yes reads no page again.
#[test]
fn growing_past_the_limit_asks() {
    let t = setup(&json!({ "pageDelayMs": 250, "confirmPictures": 7, "confirmMB": 0 }));
    let id = t.add("/grow/big-15");
    t.idle();
    let s = t.summary(&id);
    assert_eq!(s.status, JobStatus::Stopped);
    assert!((3..=7).contains(&s.counts.saved), "{s:?}");
    assert_eq!(s.confirm.as_ref().map(|a| a.pictures), Some(15 - s.counts.saved));
    let pages = t.site.hits().len() - t.picture_hits();
    assert!(t.dl().act(&id, Action::Resume));
    t.idle();
    let s = t.summary(&id);
    assert_eq!((s.status, s.counts.saved, s.confirm), (JobStatus::Done, 15, None));
    assert_eq!(t.site.hits().len() - t.picture_hits(), pages, "no page read again");
    assert_eq!(t.picture_hits(), 15);
}

#[test]
fn bot_check_pauses_site() {
    let mut t = setup(&json!({}));
    let added = t.dl().add(&[t.url("/b/a-3-800-0"), t.url("/b/c-2-800-0")]);
    let ids: Vec<String> = added.into_iter().map(|a| a.unwrap().id).collect();
    t.idle();
    let mut snap = t.dl().snapshot();
    snap.sort_by_key(|s| s.status != JobStatus::Failed);
    let (checked, waiting) = (&snap[0], &snap[1]);
    assert_eq!(checked.status, JobStatus::Failed, "{snap:?}");
    assert_eq!(checked.reason, Some(FailReason::Blocked));
    assert!(checked.bot_check.as_deref().unwrap().contains("/b/"));
    assert!(checked.notes.iter().any(|n| n.contains("Try again later with Retry")));
    assert_eq!(waiting.status, JobStatus::Queued, "its site waits");
    assert_eq!(t.picture_hits(), 0);
    // the site's cookie in the jar (the check lets it through), seen by the next start
    t.dl.take().unwrap().shutdown();
    crate::common::jar_cookie(&t.data, None, "127.0.0.1", "pass", "1");
    t.dl = Some(Downloads::start(t.lib.clone(), &env()).unwrap());
    assert!(t.dl().act(&checked.id, Action::Retry));
    t.idle();
    for id in &ids {
        let s = t.summary(id);
        assert_eq!((s.status, s.bot_check.clone()), (JobStatus::Done, None), "{s:?}");
    }
    assert_eq!(t.summary(&ids[0]).counts.saved + t.summary(&ids[1]).counts.saved, 5);
}

#[test]
fn auto_retry_window() {
    let t = setup(&json!({}));
    let id = t.add("/w/x");
    t.idle();
    let s = t.summary(&id);
    assert_eq!((s.status, s.counts.waiting), (JobStatus::Done, 1), "{s:?}");
    let local = |iso: &str| {
        iso.parse::<jiff::Timestamp>()
            .unwrap()
            .to_zoned_datetime(TimeZone::system())
    };
    let at = local(&s.retry_at.unwrap());
    assert!((1..6).contains(&at.hour()), "in the night window: {at}");

    // due: queued again, one try counted
    let read = t.site.hits_to("/w/x").len();
    t.dl().auto_retry_due(&at);
    t.idle();
    let job = t.dl().job(&id).unwrap();
    assert_eq!(job.retries, Some(1));
    assert_eq!(job.status, JobStatus::Done);
    assert!(t.site.hits_to("/w/x").len() > read, "its page read again");

    // the night went by while the app was closed: noon moves it to tonight
    let next = local(job.retry_at.as_deref().unwrap());
    let noon = next
        .date()
        .at(12, 0, 0, 0)
        .to_zoned_datetime(TimeZone::system())
        .unwrap();
    t.dl().auto_retry_due(&noon);
    let job = t.dl().job(&id).unwrap();
    let moved = local(job.retry_at.as_deref().unwrap());
    let tonight: ZonedDateTime = next
        .date()
        .tomorrow()
        .unwrap()
        .at(1, 0, 0, 0)
        .to_zoned_datetime(TimeZone::system())
        .unwrap();
    assert_eq!(moved.timestamp(), tonight.timestamp());
    assert_eq!((job.status, job.retries), (JobStatus::Done, Some(1)), "not run at noon");

    // its tries used up: no more
    write_settings(&t.data, None, &json!({ "autoRetry": { "maxTries": 1 } }));
    t.dl().auto_retry_due(&moved);
    let job = t.dl().job(&id).unwrap();
    assert_eq!((job.retry_at, job.status), (None, JobStatus::Done));
}

#[test]
fn already_in_library_seeds() {
    let t = setup(&json!({}));
    let id = t.add("/g/k-4-800-0");
    t.idle();
    let name = t.name(&id);
    assert_eq!(t.picture_hits(), 4);
    assert!(t.dl().act(&id, Action::Remove));
    let again = t.dl().add(&[t.url("/g/k-4-800-0")]).remove(0).unwrap();
    assert!(!again.existed);
    let job = t.dl().job(&again.id).unwrap();
    assert_eq!(job.name.as_deref(), Some(name.as_str()), "into its gallery");
    t.idle();
    let s = t.summary(&again.id);
    assert_eq!(
        (s.status, s.counts.duplicate, s.counts.saved),
        (JobStatus::Done, 4, 0),
        "{s:?}"
    );
    assert_eq!(t.picture_hits(), 4, "no picture requested");
}

#[test]
fn job_fails_when_unplugged() {
    let outer = tempfile::tempdir().unwrap();
    let custom = outer.path().join("drive");
    std::fs::create_dir_all(&custom).unwrap();
    let t = setup(&json!({ "imagesDir": custom, "imageConcurrency": 1 }));
    let id = t.add("/g/u-6-800-150");
    until("one saved", || t.summary(&id).counts.saved >= 1);
    std::fs::remove_dir_all(&custom).unwrap(); // the drive is unplugged
    t.idle();
    let s = t.summary(&id);
    assert_eq!(
        (s.status, s.reason),
        (JobStatus::Failed, Some(FailReason::Folder)),
        "{s:?}"
    );
    assert!(!custom.exists(), "never made again");
}

#[test]
fn jobs_sealed_with_key() {
    let t = setup_with(&json!({}), Some(K1));
    let url = t.url("/g/e-2-800-0");
    let id = t.add("/g/e-2-800-0");
    t.idle();
    assert_eq!(t.summary(&id).counts.saved, 2);
    assert_eq!(id, job_id(&url, "#gallery", "#slideshow", t.key.as_ref()));
    assert_ne!(
        id,
        job_id(&url, "#gallery", "#slideshow", None),
        "keyed, not the address's sha1"
    );
    let jobs: Vec<PathBuf> = std::fs::read_dir(t.data.join("mezzotint/jobs"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(jobs, [t.job_file(&id)]);
    assert!(
        std::fs::read(&jobs[0])
            .unwrap()
            .starts_with(mezzotint_core::sealed::SEALED_MAGIC)
    );
    // nothing Mezzotint keeps says what was downloaded
    let mut stack = vec![t.data.join("mezzotint")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let bytes = std::fs::read(&p).unwrap();
                assert!(
                    !bytes.windows(url.len()).any(|w| w == url.as_bytes()),
                    "{p:?} holds the address"
                );
            }
        }
    }
}

#[test]
fn job_file_shape() {
    let t = setup(&json!({}));
    let id = t.add("/g/f-2-800-0");
    t.idle();
    let raw = std::fs::read_to_string(t.job_file(&id)).unwrap();
    let job: Value = serde_json::from_str(&raw.replace(&t.site.base, "http://site")).unwrap();
    assert!(
        !mezzotint_core::ports::retry::unfinished_job(&job),
        "the retry rules read it"
    );
    let mut shown = job.clone();
    // the id and the folder name come from the address, which holds the site's port
    for k in ["id", "name", "createdAt", "updatedAt"] {
        shown[k] = json!(format!("[{k}]"));
    }
    // the log's steps by kind (times and waits differ run to run, pictures side by side land in either order)
    let mut steps: Vec<String> = shown["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            assert!(l["at"].as_u64().is_some(), "{l}");
            l["step"]["s"].as_str().unwrap().to_string()
        })
        .collect();
    steps.sort();
    shown["log"] = json!(steps);
    // pictures on their way side by side land in either order
    shown["recent"]
        .as_array_mut()
        .unwrap()
        .sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    insta::assert_snapshot!(serde_json::to_string_pretty(&shown).unwrap());
    // and it reads back as a job
    let back: mezzotint_core::download::job::Job = serde_json::from_value(job).unwrap();
    assert_eq!(back.items.len(), 2);
    assert!(!mezzotint_core::ports::retry::unfinished_job(
        &serde_json::to_value(&back).unwrap()
    ));
}

// --- review round 1 ----------------------------------------------------------------------------------

#[test]
fn one_job_never_runs_twice() {
    let t = setup(&json!({ "galleriesPerSite": 2 }));
    // every add runs the queue again while the first run is only just starting
    let id = t.add("/g/a-3-800-50");
    for _ in 0..5 {
        assert_eq!(t.add("/g/a-3-800-50"), id);
    }
    t.add("/g/b-2-800-0");
    t.idle();
    assert_eq!(t.site.hits_to("/g/a-3-800-50").len(), 1, "one run");
    assert_eq!(t.summary(&id).status, JobStatus::Done);
}

#[test]
fn removed_and_added_again_while_winding_down() {
    let t = setup(&json!({ "imageConcurrency": 1 }));
    let id = t.add("/g/w-4-800-150");
    until("one saved", || t.summary(&id).counts.saved >= 1);
    assert!(t.dl().act(&id, Action::Remove));
    assert_eq!(t.add("/g/w-4-800-150"), id, "the same address: the same id");
    t.idle();
    let s = t.summary(&id);
    assert_eq!(s.status, JobStatus::Done, "{s:?}");
    assert_eq!(s.counts.saved + s.counts.duplicate, 4, "{s:?}");
    assert_eq!(
        t.site.hits_to("/g/w-4-800-150").len(),
        2,
        "the old run, then the new one: never side by side"
    );
}

#[test]
fn odd_files_in_jobs_skipped() {
    let mut t = setup(&json!({}));
    let id = t.add("/g/o-1-800-0");
    t.idle();
    t.dl.take().unwrap().shutdown();
    let jobs = t.data.join("mezzotint/jobs");
    std::fs::create_dir(jobs.join("folder.json")).unwrap();
    std::fs::write(jobs.join("broken.json"), "{ half").unwrap();
    t.dl = Some(Downloads::start(t.lib.clone(), &env()).unwrap());
    assert_eq!(t.dl().snapshot().len(), 1);
    assert_eq!(t.summary(&id).status, JobStatus::Done);
    // a sealed job file that won't open stops the start: it would be written over
    t.dl.take().unwrap().shutdown();
    let k = Key::parse(K1).unwrap();
    std::fs::write(jobs.join("aaaaaaaaaaaa.json"), seal(b"{}", k.content())).unwrap();
    assert!(Downloads::start(t.lib.clone(), &env()).is_err());
}

#[test]
fn pictures_at_once_across_jobs() {
    PICTURES_AT_ONCE.store(1, Ordering::Relaxed);
    let t = setup(&json!({ "galleriesPerSite": 2 }));
    t.dl().add(&[t.url("/g/m-3-800-40"), t.url("/g/n-3-800-40")]);
    t.idle();
    assert!(
        t.dl()
            .snapshot()
            .iter()
            .all(|s| s.status == JobStatus::Done && s.counts.saved == 3)
    );
    // each picture takes 40 ms to answer: one at a time in all, the next is asked for only after it
    let mut at: Vec<Instant> = t
        .site
        .hits()
        .into_iter()
        .filter(|h| h.path_and_query.starts_with("/p/"))
        .map(|h| h.at)
        .collect();
    at.sort();
    assert_eq!(at.len(), 6);
    for w in at.windows(2) {
        assert!(
            w[1] - w[0] >= Duration::from_millis(35),
            "two pictures on their way at once: {:?}",
            w[1] - w[0]
        );
    }
}

#[test]
fn galleries_at_once_kept_in_range() {
    let t = setup(&json!({ "galleriesAtOnce": 0 }));
    let id = t.add("/g/z-1-800-0");
    t.idle();
    assert_eq!(t.summary(&id).status, JobStatus::Done, "0 still runs one");
}

#[test]
fn galleries_per_site_zero_still_runs_one() {
    let t = setup(&json!({ "galleriesPerSite": 0 }));
    let id = t.add("/g/z-1-800-0");
    t.idle();
    assert_eq!(t.summary(&id).status, JobStatus::Done, "0 would stall the site forever");
}

#[test]
fn closed_engine_refuses_add_and_act() {
    let t = setup(&json!({}));
    let id = t.add("/g/y-1-800-0");
    t.idle();
    let dl = t.dl.as_ref().unwrap();
    dl.shutdown();
    let before: Vec<_> = std::fs::read_dir(t.data.join("mezzotint/jobs"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(dl.add(&[t.url("/g/x-1-800-0")])[0].is_err(), "no job after shutdown");
    assert!(!dl.act(&id, Action::Remove), "no action after shutdown");
    let after: Vec<_> = std::fs::read_dir(t.data.join("mezzotint/jobs"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(before, after, "no job file written or removed");
    assert!(t.job_file(&id).exists());
}

#[test]
fn set_aside_gallery_stops_retries_and_resumes() {
    let t = setup(&json!({}));
    // a download that waits for its night retry
    let id = t.add("/w/x");
    t.idle();
    assert!(t.summary(&id).retry_at.is_some());
    let name = t.name(&id);
    assert!(!t.dl().galleries_in_use().contains(&name), "done: not in use");
    // its folder (here only its record: every picture is waiting)
    std::fs::create_dir_all(t.data.join("images").join(&name)).unwrap();
    let entry = t.lib.trash_gallery(&name, 1_800_000_000_000).unwrap();
    t.dl().galleries_set_aside(std::slice::from_ref(&name));
    let s = t.summary(&id);
    assert_eq!(s.retry_at, None, "no night retry into a moved folder");
    let job: Value = serde_json::from_slice(&std::fs::read(t.job_file(&id)).unwrap()).unwrap();
    assert!(job.get("retryAt").is_none_or(Value::is_null), "saved: {job}");

    for a in [Action::Resume, Action::Retry] {
        assert!(!t.dl().act(&id, a), "refused while in the Trash");
        t.idle();
        assert!(
            !t.data.join("images").join(&name).exists(),
            "the folder isn't made again"
        );
        let s = t.summary(&id);
        assert_eq!((s.status, s.error.as_deref()), (JobStatus::Done, Some(IN_TRASH)));
    }

    // a subscription's check of it fails with the same words, and makes no folder either
    t.dl().watch(&t.url("/w/x"), 24, false).unwrap();
    t.dl().watch_due(&ZonedDateTime::now());
    t.idle();
    assert!(
        !t.data.join("images").join(&name).exists(),
        "the check doesn't make the folder again"
    );
    let s = t.summary(&id);
    assert_eq!((s.status, s.error.as_deref()), (JobStatus::Failed, Some(IN_TRASH)));
    assert_eq!(s.retry_at, None);

    // restored: a resume runs again
    t.lib.restore_gallery(&entry).unwrap();
    assert!(t.dl().act(&id, Action::Resume));
    t.idle();
    assert_ne!(t.summary(&id).error.as_deref(), Some(IN_TRASH));
}

/// Failed pictures are counted by why they failed, and Details can list each: a picture the site no longer has, a
/// post with only a thumbnail (waiting, not failed), and a gallery page robots.txt keeps scrapers from (the whole
/// download fails, its words first).
#[test]
fn counts_by_reason() {
    let t = setup(&json!({}));
    t.site.set(|k| k.robots = "User-agent: *\nDisallow: /g/kept\n".into());
    t.site.fault(
        "/p/gone-1-",
        Fault::Status {
            code: 404,
            retry_after: None,
        },
        None,
    );
    t.site.fault(
        "/p/gone-2-",
        Fault::Status {
            code: 404,
            retry_after: None,
        },
        None,
    );
    let gone = t.add("/g/gone-4-800-0?session=secret");
    let thumb = t.add("/w/thumbonly");
    let kept = t.add("/g/kept-2-800-0");
    t.idle();

    let s = t.summary(&gone);
    assert_eq!(
        (s.status, s.counts.saved, s.counts.failed),
        (JobStatus::Done, 2, 2),
        "{s:?}"
    );
    assert_eq!(s.counts.failed_by.get(&FailReason::Missing), Some(&2), "{s:?}");
    assert_eq!(s.counts.main_failure(), Some((FailReason::Missing, 2)));
    let (listed, all) = t.dl().failed_pictures(&gone);
    assert_eq!(all, 2);
    for p in &listed {
        assert_eq!((p.reason, p.waiting), (Some(FailReason::Missing), false), "{p:?}");
        assert!(p.address.contains("/p/gone-"), "{p:?}");
        assert!(!p.address.contains("secret"), "no query values: {p:?}");
        assert_eq!(p.why(), "Not found on the site (HTTP 404)");
    }

    let s = t.summary(&thumb);
    assert_eq!((s.counts.waiting, s.counts.failed), (1, 0), "{s:?}");
    assert!(s.counts.failed_by.is_empty());
    let (listed, all) = t.dl().failed_pictures(&thumb);
    assert_eq!(all, 1);
    assert!(listed[0].waiting);
    assert_eq!(listed[0].why(), "Only a thumbnail was there: tried again later");

    let s = t.summary(&kept);
    assert_eq!(
        (s.status, s.reason),
        (JobStatus::Failed, Some(FailReason::Robots)),
        "{s:?}"
    );
    let error = plain_error(s.error.as_deref().unwrap());
    assert!(!error.starts_with("HTTP"), "{error}");
    assert_eq!(t.dl().failed_pictures("no such job"), (Vec::new(), 0));
}

/// Every reason has words for the row, and none leads with a status code; a bare code gets words ahead of it.
#[test]
fn reason_words_plain() {
    for r in FailReason::ALL {
        for n in [1, 3] {
            let words = r.words(n);
            assert!(!words.is_empty() && !words.contains("HTTP"), "{r:?}: {words}");
            assert_eq!(words, words.to_lowercase(), "follows a count, mid-sentence: {r:?}");
        }
        assert!(r.sentence().starts_with(char::is_uppercase), "{r:?}");
    }
    assert_eq!(plain_error("HTTP 404"), "Not found on the site (HTTP 404)");
    assert_eq!(plain_error("HTTP 503"), "The site had a problem (HTTP 503)");
    assert_eq!(
        plain_error("Couldn't read https://example.org/a?q=…: HTTP 500"),
        "Couldn't read https://example.org/a?q=…: the site had a problem (HTTP 500)"
    );
    // words already first: kept
    assert_eq!(plain_error("No longer there (HTTP 404)"), "No longer there (HTTP 404)");
    assert_eq!(plain_error("The page didn't load"), "The page didn't load");
    assert_eq!(status_words(403), "the site refused it");
}

/// The environment naming the galleries folder a test's settings give as `imagesDir`, if any.
fn images_env(settings: &Value) -> impl Fn(&str) -> Option<String> + use<> {
    let images = settings.get("imagesDir").and_then(Value::as_str).map(String::from);
    move |k: &str| images.clone().filter(|_| k == "MEZZOTINT_IMAGES_DIR")
}

/// Retry all does each download's Retry for every one with something to try again (a failed download, a done one
/// with a failed picture) and leaves the one waiting on its site's check, counting both.
#[test]
fn retry_all_leaves_check_held() {
    let t = setup(&json!({}));
    let broken = t.add("/g/broken-3-800-0");
    let failed = t.add("/nothing-here");
    let done = t.add("/g/fine-2-800-0");
    t.idle();
    let checked = t.add("/b/a-2-800-0");
    t.idle();
    assert_eq!(t.summary(&broken).counts.failed, 1);
    assert_eq!(t.summary(&failed).status, JobStatus::Failed);
    assert!(t.summary(&checked).bot_check.is_some(), "{:?}", t.summary(&checked));
    // held, so the retried ones stay queued where the test can see them
    t.dl().set_paused_all(true);
    let got = t.dl().retry_all();
    assert_eq!((got.retried, got.held), (2, 1));
    assert_eq!(t.summary(&broken).status, JobStatus::Queued);
    let item = t.dl().job(&broken).unwrap().items[1].clone();
    assert_eq!(item.status, ItemStatus::Pending, "the failed picture reset");
    assert_eq!(t.summary(&failed).status, JobStatus::Queued);
    assert_eq!(t.summary(&done).status, JobStatus::Done, "nothing to retry");
    let held = t.summary(&checked);
    assert_eq!(
        (held.status, held.bot_check.is_some()),
        (JobStatus::Failed, true),
        "left"
    );
    // the engine's own hold stays: on the site that showed the check, the retried ones wait for it
    t.dl().set_paused_all(false);
    t.idle();
    assert_eq!(t.summary(&failed).status, JobStatus::Queued, "its site waits");
}
