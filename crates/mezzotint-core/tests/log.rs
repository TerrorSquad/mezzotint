//! The log: steps recorded by the engine at each point on the fake site (a 429 with Retry-After, a redirect, a picture
//! too small, an archive hit, a check that stops a read, a robots.txt refusal, a listing read and a watched listing's
//! check), a download's last `PER_JOB` in its sealed job file, no cookie value in any step, and the session's ring let
//! go when the engine stops.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::log::{self, Line, PER_JOB, Row, SESSION, Step};
use mezzotint_core::download::queue::{Action, Downloads, Env};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::{SEALED_MAGIC, seal};
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Fault, Site, start};
use serde_json::json;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const JAR_VALUE: &str = "JARSECRET";
const SET_VALUE: &str = "SETSECRET";

fn no_env(_: &str) -> Option<String> {
    None
}

struct E {
    dl: Arc<Downloads>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

/// The fake site (setting a cookie on every gallery page) and an empty library, a cookie in the jar for the site.
fn engine(keyed: bool, prefs: Option<&serde_json::Value>) -> E {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    site.set(|k| k.set_cookie = Some(format!("rot={SET_VALUE}; Path=/")));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let key = keyed.then(|| Key::parse(K1).unwrap());
    if let Some(k) = &key {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "minFreeMB": 0 });
    write_stored(
        &data.join("test-downloads.json"),
        s.to_string().as_bytes(),
        key.as_ref(),
    )
    .unwrap();
    crate::common::jar_cookie(&data, key.as_ref(), "127.0.0.1", "sid", JAR_VALUE);
    if let Some(p) = prefs {
        std::fs::write(data.join("mezzotint/prefs.json"), p.to_string()).unwrap();
    }
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, keyed.then(|| Key::parse(K1).unwrap())).unwrap());
    let dl = start_engine(&lib);
    E {
        dl,
        lib,
        site,
        data,
        _rt: rt,
        _d: d,
    }
}

fn start_engine(lib: &Arc<OpenLibrary>) -> Arc<Downloads> {
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    Downloads::start(lib.clone(), &env).unwrap()
}

impl E {
    /// `path` downloaded to its end; its job id.
    fn download(&self, path: &str) -> String {
        let id = self.dl.add(&[self.site.url(path)]).remove(0).unwrap().id;
        assert!(self.dl.wait_idle(Duration::from_secs(30)), "{:?}", self.dl.snapshot());
        id
    }

    fn steps(&self, id: &str) -> Vec<Step> {
        self.dl.job(id).unwrap().log.into_iter().map(|l| l.step).collect()
    }
}

/// Every string a row shows or copies: its words (as open as they get) and its address.
fn texts(rows: &[Row]) -> String {
    rows.iter()
        .map(|r| format!("{} {}", r.step.words(true), r.step.url().unwrap_or("")))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn steps_recorded_at_each_point() {
    let e = engine(false, Some(&json!({ "downloads": { "smallest": { "width": 700 } } })));
    let p = |s: &str| e.site.url(s);
    // read once per site, at its first page
    e.site.set(|k| k.robots = "User-agent: *\nDisallow: /g/kept\n".into());

    // a 429 with Retry-After on the first picture: the site waits, then it's asked again and answers
    e.site.fault(
        "/p/slow-0-",
        Fault::Status {
            code: 429,
            retry_after: Some("1".into()),
        },
        Some(1),
    );
    let id = e.download("/g/slow-2-800-0");
    let steps = e.steps(&id);
    assert!(matches!(steps.first(), Some(Step::Began { url }) if *url == p("/g/slow-2-800-0")));
    assert!(matches!(steps.last(), Some(Step::Ended { why: None })));
    assert!(
        steps
            .iter()
            .any(|s| matches!(s, Step::SlowedDown { status: 429, wait_ms, url }
            if (900..=1100).contains(wait_ms) && url.contains("/p/slow-0-"))),
        "no 429"
    );
    assert!(steps.iter().any(|s| matches!(
        s,
        Step::Asked {
            picture: false,
            status: 200,
            ..
        }
    )));
    assert!(
        steps
            .iter()
            .any(|s| matches!(s, Step::Received { bytes, .. } if *bytes > 0))
    );

    // a redirect
    e.site.set(|k| {
        k.redirects.insert("/go".into(), "/g/moved-1-800-0".into());
    });
    let id = e.download("/go");
    assert!(
        e.steps(&id)
            .iter()
            .any(|s| matches!(s, Step::Redirected { url, to } if *url == p("/go") && *to == p("/g/moved-1-800-0"))),
        "no redirect"
    );

    // too small for `smallest`, measured from its first bytes
    let id = e.download("/g/tiny-1-640-0");
    assert!(
        e.steps(&id)
            .iter()
            .any(|s| matches!(s, Step::TooSmall { width: 640, .. })),
        "no too small"
    );

    // an archive hit: saved, set aside, its download removed, then another gallery listing it
    let id = e.download("/g/arc-2-800-0");
    let file = e.dl.job(&id).unwrap().items[1].file.clone().unwrap();
    let gallery = e.dl.job(&id).unwrap().name.unwrap();
    mezzotint_core::download::store::set_aside(&e.lib, &gallery, &file).unwrap();
    e.lib.sync().unwrap();
    assert!(e.dl.act(&id, Action::Remove));
    let id = e.download("/g/arc-3-800-0");
    assert!(
        e.steps(&id)
            .iter()
            .any(|s| matches!(s, Step::InArchive { url } if url.contains("/p/arc-1-"))),
        "no archive hit"
    );

    // robots.txt keeps it out: never asked for
    let id = e.download("/g/kept-1-800-0");
    assert!(
        e.steps(&id).iter().any(|s| matches!(s, Step::Robots { .. })),
        "no robots refusal: {:?}",
        e.steps(&id).iter().map(|s| s.words(true)).collect::<Vec<_>>()
    );
    assert!(e.site.hits_to("/g/kept-1-800-0").is_empty());

    // a check stops the read (last: the site's other downloads then wait for it): the engine's words for what it found
    let id = e.download("/b/chk-2-800-0");
    let steps = e.steps(&id);
    assert!(
        steps
            .iter()
            .any(|s| matches!(s, Step::Check { words, .. } if !words.is_empty())),
        "no check"
    );
    assert!(matches!(steps.last(), Some(Step::Ended { why: Some(_) })));

    // the session holds every download's steps, newest first, each with its download
    let rows = e.dl.log(None).unwrap();
    assert!(rows.windows(2).all(|w| w[0].at >= w[1].at));
    assert!(rows.iter().all(|r| r.job.is_some() && !r.hidden));
    assert!(rows.iter().any(|r| matches!(r.step, Step::Robots { .. })));
    assert!(rows.iter().any(|r| matches!(r.step, Step::SlowedDown { .. })));
    // one download's own
    let only = e.dl.log(Some(&id)).unwrap();
    assert!(!only.is_empty() && only.iter().all(|r| r.job.as_deref() == Some(id.as_str())));

    // no cookie value, sent or set, in any step
    let all = texts(&rows);
    for secret in [JAR_VALUE, SET_VALUE] {
        assert!(!all.contains(secret), "{secret} in a step");
    }
    assert!(!all.contains("Set-Cookie") && !all.contains("sid="));
}

/// A download keeps its last `PER_JOB` steps in its job file, sealed: its address isn't in the file's bytes, and the
/// steps are there after a restart; the session's are not.
#[test]
fn job_file_keeps_its_last_steps_sealed() {
    let e = engine(true, None);
    // two steps a picture (asked, received): past the cap
    let id = e.download("/g/many-300-64-0");
    let job = e.dl.job(&id).unwrap();
    assert_eq!(job.log.len(), PER_JOB);
    // the oldest went: the start is gone, the end is there
    assert!(!job.log.iter().any(|l| matches!(l.step, Step::Began { .. })));
    assert!(matches!(
        job.log.back().map(|l| &l.step),
        Some(Step::Ended { why: None })
    ));

    let bytes = std::fs::read(e.data.join("mezzotint/jobs").join(format!("{id}.json"))).unwrap();
    assert!(bytes.starts_with(SEALED_MAGIC));
    let raw = String::from_utf8_lossy(&bytes);
    assert!(!raw.contains("127.0.0.1") && !raw.contains("many-300"));

    // stopped as a lock stops it: the session goes, the job's own steps stay
    e.dl.shutdown();
    assert!(
        e.dl.log(None).unwrap().is_empty(),
        "the session's log outlived the engine"
    );
    let again = start_engine(&e.lib);
    assert!(again.log(None).unwrap().is_empty());
    assert_eq!(again.job(&id).unwrap().log.len(), PER_JOB);
    assert_eq!(again.log(Some(&id)).unwrap().len(), PER_JOB);
    again.shutdown();
}

/// The session keeps at most `SESSION` steps, the oldest going.
#[test]
fn session_ring_bounded() {
    let mut ring: VecDeque<Line> = VecDeque::new();
    for at in 0..(SESSION as u64 + 7) {
        let line = Line {
            at,
            step: Step::Plugin,
            job: None,
            gallery: None,
        };
        log::push(&mut ring, line, SESSION);
    }
    assert_eq!(ring.len(), SESSION);
    assert_eq!(ring.front().map(|l| l.at), Some(7));
}

/// A listing read (Find its galleries on a listing) logs its page steps; a watched listing's check logs its own under
/// the subscription, and a check page that stops it logs the sign it found.
#[test]
fn listing_reads_and_checks_logged() {
    use mezzotint_core::download::queue::WatchAction;
    let e = engine(false, None);
    let albums = e.site.url("/albums");
    e.dl.read_listing(&albums).unwrap();
    let rows = e.dl.log(None).unwrap();
    let listing: Vec<&Step> = rows.iter().rev().map(|r| &r.step).collect();
    assert!(
        matches!(listing[0], Step::Began { url } if *url == albums),
        "{}",
        texts(&rows)
    );
    assert!(
        listing
            .iter()
            .any(|s| matches!(s, Step::Asked { url, status: 200, picture: false, .. } if *url == albums)),
        "{}",
        texts(&rows)
    );
    assert!(
        matches!(listing.last(), Some(Step::Ended { why: None })),
        "{}",
        texts(&rows)
    );
    // a watched listing behind a check: its check stops at the check page, and says so under the subscription
    let id = e.dl.watch_listing(&e.site.url("/b/w-2-800-0"), 24, false).unwrap();
    let checked = |dl: &Downloads| dl.watches().into_iter().find(|s| s.id == id).unwrap().last_checked;
    assert!(e.dl.watch_act(&id, WatchAction::CheckNow));
    std::thread::sleep(Duration::from_millis(2));
    e.dl.watch_due(&jiff::ZonedDateTime::now());
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while checked(&e.dl).is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let rows = e.dl.log(Some(&id)).unwrap();
    assert!(rows.iter().all(|r| r.job.as_deref() == Some(id.as_str())));
    assert!(
        matches!(rows.last().map(|r| &r.step), Some(Step::Began { .. })),
        "{}",
        texts(&rows)
    );
    assert!(
        rows.iter()
            .any(|r| matches!(&r.step, Step::Check { words, .. } if !words.is_empty())),
        "{}",
        texts(&rows)
    );
    assert!(matches!(rows[0].step, Step::Ended { why: Some(_) }), "{}", texts(&rows));
}
