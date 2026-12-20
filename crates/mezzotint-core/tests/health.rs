//! Site health (ADR 0018): `site-health.json`'s shape, sealed with a key, kept short; the likely cause; one record
//! per job from the engine against the local fake site, with no cookie or address in it; and the walk's same-site
//! rule by the public suffix list.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::Stop;
use mezzotint_core::download::cookies::load;
use mezzotint_core::download::health::{self, Cause, KEPT, MAX_SITES, Outcome, likely_cause};
use mezzotint_core::download::net::{Answer, Net, NetConfig, Timeouts};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::sites::def::{Source, parse};
use mezzotint_core::download::sites::psl::{registrable, same_site};
use mezzotint_core::download::sites::walk::test;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::{SEALED_MAGIC, seal};
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::start;
use serde_json::json;
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const COOKIE_VALUE: &str = "HEALTHCOOKIE";

fn no_env(_: &str) -> Option<String> {
    None
}

fn library(dir: &Path, key: Option<&str>) -> OpenLibrary {
    let data = dir.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    if let Some(k) = key {
        let k = Key::parse(k).unwrap();
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    OpenLibrary::open(data, &no_env, key.map(|k| Key::parse(k).unwrap())).unwrap()
}

fn file(lib: &OpenLibrary) -> std::path::PathBuf {
    lib.paths().own_dir.join(health::FILE)
}

#[test]
fn health_format() {
    let d = tempfile::tempdir().unwrap();
    let lib = library(d.path(), None);
    health::record(&lib, "example.org", Ok(()), 1_000).unwrap();
    health::record(&lib, "example.org", Err(Cause::Robots), 2_000).unwrap();
    health::record(&lib, "example.net", Err(Cause::OnlyThumbnails), 3_000).unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(file(&lib)).unwrap()).unwrap();
    insta::assert_snapshot!(serde_json::to_string_pretty(&raw).unwrap());
}

#[test]
fn health_keyed_roundtrip() {
    let d = tempfile::tempdir().unwrap();
    let lib = library(d.path(), Some(K1));
    health::record(&lib, "example.org", Err(Cause::BotCheck), 5).unwrap();
    let raw = std::fs::read(file(&lib)).unwrap();
    assert!(raw.starts_with(SEALED_MAGIC), "sealed under a key");
    assert!(!String::from_utf8_lossy(&raw).contains("example.org"));
    let h = health::health(&lib).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(
        (h[0].site.as_str(), h[0].failed, h[0].ok),
        ("example.org", Some(5), None)
    );
    assert_eq!((h[0].failures, h[0].of), (1, 1));
}

#[test]
fn kept_and_capped() {
    let d = tempfile::tempdir().unwrap();
    let lib = library(d.path(), None);
    for i in 0..25 {
        health::record(&lib, "busy.org", Ok(()), 1_000_000 + i).unwrap();
    }
    for i in 0..u64::try_from(MAX_SITES).unwrap() {
        health::record(&lib, &format!("s{i}.org"), Ok(()), 10 + i).unwrap();
    }
    let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(file(&lib)).unwrap()).unwrap();
    let sites = raw["sites"].as_object().unwrap();
    assert_eq!(sites.len(), MAX_SITES);
    assert_eq!(sites["busy.org"]["recent"].as_array().unwrap().len(), KEPT);
    assert_eq!(
        sites["busy.org"]["recent"][0]["at"], 1_000_005,
        "the oldest outcomes go"
    );
    assert!(!sites.contains_key("s0.org"), "the least recently used site goes");
    assert!(sites.contains_key("s1.org"));
}

fn o(cause: Option<Cause>) -> Outcome {
    Outcome { at: 0, cause }
}

#[test]
fn likely_cause_table() {
    use Cause::{BotCheck, NotFound, Robots, Timeout};
    let ok = || o(None);
    let rows: [(Vec<Outcome>, Option<Cause>); 6] = [
        (vec![], None),
        (vec![o(Some(Robots)), o(Some(Robots)), ok()], None),
        (vec![o(Some(Robots)), o(Some(Robots)), o(Some(Timeout))], Some(Robots)),
        // a tie: the latest
        (
            vec![o(Some(Robots)), o(Some(NotFound)), o(Some(NotFound)), o(Some(Robots))],
            Some(Robots),
        ),
        // only the last ten count: three old failures, then ten that worked
        ([vec![o(Some(BotCheck)); 3], vec![ok(); 10]].concat(), None),
        (
            [
                vec![ok(); 7],
                vec![o(Some(Timeout)), o(Some(BotCheck)), o(Some(Timeout))],
            ]
            .concat(),
            Some(Timeout),
        ),
    ];
    for (recent, want) in rows {
        assert_eq!(likely_cause(&recent), want, "{recent:?}");
    }
}

/// The engine on a fresh library against the fake site, a cookie in its jar; four galleries, one after another: a
/// robots refusal, a 404, one with only thumbnails, a good one.
fn four_jobs() -> (tempfile::TempDir, Arc<OpenLibrary>, String) {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    site.set(|k| {
        k.robots = "User-agent: *\nDisallow: /g/robots\n".into();
        k.set_cookie = Some(format!("rot={COOKIE_VALUE}; Path=/"));
    });
    let d = tempfile::tempdir().unwrap();
    let lib = Arc::new(library(d.path(), None));
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "skipSimilar": 0 });
    write_stored(
        &lib.paths().data_dir.join("test-downloads.json"),
        s.to_string().as_bytes(),
        None,
    )
    .unwrap();
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), &env).unwrap();
    for path in ["/g/robots-3-800-0", "/nothing-here", "/w/thumbs", "/g/good-3-800-0"] {
        dl.add(&[site.url(path)]).remove(0).unwrap();
        assert!(dl.wait_idle(Duration::from_secs(30)), "{:?}", dl.snapshot());
    }
    let text = String::from_utf8(std::fs::read(file(&lib)).unwrap()).unwrap();
    dl.shutdown();
    drop(dl);
    drop(site);
    drop(rt);
    (d, lib, text)
}

#[test]
fn job_end_records() {
    let (_d, lib, _) = four_jobs();
    let h = health::health(&lib).unwrap();
    assert_eq!(h.len(), 1, "{h:?}");
    assert_eq!(h[0].site, "127.0.0.1");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(file(&lib)).unwrap()).unwrap();
    let causes: Vec<Option<&str>> = v["sites"]["127.0.0.1"]["recent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["cause"].as_str())
        .collect();
    assert_eq!(
        causes,
        [Some("robots"), Some("not-found"), Some("only-thumbnails"), None],
        "one record per job, with its cause"
    );
    assert_eq!((h[0].failures, h[0].of), (3, 4));
    assert_eq!(
        h[0].likely,
        Some(Cause::OnlyThumbnails),
        "a three-way tie: the latest failure"
    );
    assert!(h[0].ok.is_some_and(|ok| h[0].failed.is_some_and(|f| ok >= f)));
}

#[test]
fn health_has_no_cookie() {
    let (_d, _lib, text) = four_jobs();
    for bad in [COOKIE_VALUE, "rot=", "/g/", "/w/", "http"] {
        assert!(!text.contains(bad), "{bad} in {text}");
    }
}

#[test]
fn psl_same_site_table() {
    for (a, b, same) in [
        ("https://a.github.io/x", "https://b.github.io/x", false),
        ("https://www.example.co.uk/a", "https://img.example.co.uk/b", true),
        ("https://www.example.com/", "https://cdn.example.com/", true),
        // a wildcard rule (*.ck): each label under it is its own suffix's site
        ("https://x.foo.ck/", "https://img.x.foo.ck/", true),
        ("https://x.foo.ck/", "https://y.foo.ck/", false),
        // its exception (!www.ck): www.ck is a site
        ("https://a.www.ck/", "https://b.www.ck/", true),
        ("http://127.0.0.1:1/", "http://127.0.0.1:2/", true),
        ("http://127.0.0.1/", "http://127.0.0.2/", false),
        ("http://localhost:1/", "http://localhost:2/", true),
        ("http://localhost/", "http://127.0.0.1/", false),
        // the parser's host, not the text after the last dot: an opaque address is evil.com's
        ("http:evil.com#.example.com", "https://www.example.com/", false),
        ("http://evil.com#.example.com", "https://example.com/", false),
    ] {
        assert_eq!(same_site(a, b), same, "{a} {b}");
    }
    assert_eq!(registrable("a.github.io").as_deref(), Some("a.github.io"));
    assert_eq!(registrable("img.example.co.uk").as_deref(), Some("example.co.uk"));
    assert_eq!(registrable("localhost"), None);
}

const TENANT: &str = r#"format = 1
id = "tenant"
name = "Tenant pages"
kind = "site"
hosts = ["*.github.io"]
paths = ['^/album/(?<album>\d+)$']

[list]
url = "{origin}/album/{album}?page={page}"
per_page = 7
css = "a.photo"
attr = "href"

[post]
css = "img.full"
"#;

fn net(dir: &Path) -> Net {
    let lib = library(dir, None);
    let settings = read_settings(lib.paths(), None).unwrap();
    let jar = Arc::new(load(&lib).unwrap());
    Net::new(NetConfig {
        allow: |_: IpAddr| false,
        timeouts: Timeouts::default(),
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar,
        random: || 0.5,
    })
    .unwrap()
}

/// A Test of a definition over a kept list page (no request is made): its first picture's own page is on `post`.
async fn tested(net: &Net, post: &str) -> String {
    let def = parse(TENANT, Source::User("tenant.toml".into())).unwrap();
    let list = "https://a.github.io/album/1?page=1";
    let body = format!(r#"<a class="photo" href="{post}"><img src="/t/1.jpg"></a>"#);
    let kept = HashMap::from([(
        (false, list.to_string()),
        Answer {
            status: 200,
            url: list.into(),
            body,
        },
    )]);
    let (t, _) = test(net, &def, "https://a.github.io/album/1", &Stop::new(), 0, true, kept).await;
    t.problem.unwrap_or_default()
}

#[tokio::test]
async fn tenant_page_refused() {
    let d = tempfile::tempdir().unwrap();
    let net = net(d.path());
    // another tenant of github.io (a private suffix): another site, never asked for
    let other = tested(&net, "https://b.github.io/photo/1").await;
    assert!(other.contains("on another site"), "{other}");
    // the address' own tenant: only the Test's press would read it
    let own = tested(&net, "https://a.github.io/photo/1").await;
    assert!(own.contains("Press Test"), "{own}");
}

/// The likely cause is read from what kind of failure the engine had, never from its words: an error that says
/// "robots.txt" without that kind is no robots refusal, and a typed one is whatever its message says.
#[test]
fn cause_is_typed() {
    use mezzotint_core::download::Kind;
    use mezzotint_core::download::job::{FailReason, Job, JobStatus};
    use mezzotint_core::download::net::{NetError, Refusal};
    use mezzotint_core::download::walk::WalkError;
    let bot = |refused| NetError::BotCheck {
        message: "words".into(),
        url: "u".into(),
        kind: Kind::Page,
        refused,
        sign_in: refused,
    };
    for (e, want) in [
        (NetError::Blocked("words".into(), Refusal::Robots), Cause::Robots),
        (
            NetError::Blocked("robots.txt".into(), Refusal::RateLimit),
            Cause::Refused,
        ),
        (NetError::Blocked("robots.txt".into(), Refusal::Other), Cause::Other),
        (bot(true), Cause::Refused),
        (bot(false), Cause::BotCheck),
        (NetError::Status(404), Cause::NotFound),
        (NetError::Status(410), Cause::NotFound),
        (NetError::Status(500), Cause::Other),
        (NetError::Timeout { phase: "idle" }, Cause::Timeout),
        (
            NetError::Network("timed out, robots.txt, HTTP 404".into()),
            Cause::Other,
        ),
    ] {
        assert_eq!(health::net_cause(&e), want, "{e:?}");
    }
    let walk = |e: WalkError| health::walk_outcome(&Err::<(), _>(e));
    assert_eq!(
        walk(WalkError::Page("robots.txt HTTP 404 timed out".into())),
        Some(Err(Cause::Other))
    );
    assert_eq!(
        walk(WalkError::Read("anything".into(), Cause::NotFound)),
        Some(Err(Cause::NotFound))
    );
    assert_eq!(walk(WalkError::Net(NetError::Stopped)), None);
    let job = |reason: Option<FailReason>, error: &str| -> Job {
        let mut j: Job = serde_json::from_value(json!({
            "id": "j", "url": "https://example.org/g/1", "selector": "#gallery", "slideshowSelector": "#slideshow",
            "name": "g", "status": "failed", "error": error, "stated": null, "items": [],
            "createdAt": "t", "updatedAt": "t"
        }))
        .unwrap();
        j.reason = reason;
        assert_eq!(j.status, JobStatus::Failed);
        j
    };
    for (reason, error, want) in [
        (
            None,
            "robots.txt asks scrapers to stay away (HTTP 404, timed out)",
            Some(Err(Cause::Other)),
        ),
        (Some(FailReason::Robots), "words", Some(Err(Cause::Robots))),
        (Some(FailReason::Blocked), "words", Some(Err(Cause::Refused))),
        (Some(FailReason::Missing), "words", Some(Err(Cause::NotFound))),
        (Some(FailReason::Timeout), "words", Some(Err(Cause::Timeout))),
        (Some(FailReason::DiskFull), "robots.txt", None),
    ] {
        assert_eq!(health::job_outcome(&job(reason, error)), want, "{reason:?} {error}");
    }
}

/// A listing read that ends while the engine closes (a lock, quit or conversion) writes no health record after it.
#[test]
fn no_health_after_closing() {
    use std::sync::atomic::Ordering;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let lib = Arc::new(library(d.path(), None));
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0 });
    write_stored(
        &lib.paths().data_dir.join("test-downloads.json"),
        s.to_string().as_bytes(),
        None,
    )
    .unwrap();
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), &env).unwrap();
    mezzotint_core::download::queue::HEALTH_PAUSE_MS.store(1500, Ordering::Relaxed);
    let url = site.url("/albums");
    let reading = {
        let dl = dl.clone();
        std::thread::spawn(move || dl.read_listing(&url))
    };
    // the listing page answered: the read is in its pause before the record
    let started = std::time::Instant::now();
    while site.hits_to("/albums").is_empty() && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(300));
    dl.shutdown();
    let _ = reading.join();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!file(&lib).exists(), "a record landed after the engine closed");
}

/// A malformed site record is dropped alone: the others are read, and kept by the next record.
#[test]
fn malformed_record_alone() {
    let d = tempfile::tempdir().unwrap();
    let lib = library(d.path(), None);
    let v = json!({ "sites": {
        "good.org": { "ok": 5, "recent": [{ "at": 5 }] },
        "bad.org": { "recent": "not a list" },
    }});
    std::fs::create_dir_all(&lib.paths().own_dir).unwrap();
    std::fs::write(file(&lib), v.to_string()).unwrap();
    let h = health::health(&lib).unwrap();
    assert_eq!(h.iter().map(|h| h.site.as_str()).collect::<Vec<_>>(), ["good.org"]);
    health::record(&lib, "new.org", Ok(()), 10).unwrap();
    let mut sites: Vec<String> = health::health(&lib).unwrap().into_iter().map(|h| h.site).collect();
    sites.sort();
    assert_eq!(sites, ["good.org", "new.org"]);
}

/// A Find read's end on its site's health: an error with no typed cause is Other (never nothing), one on the
/// library or stopped by the owner is left out.
#[test]
fn find_outcome_table() {
    use mezzotint_core::download::favourites::{Check, FavouritesRead};
    let v = |f: &dyn Fn(&mut FavouritesRead)| {
        let mut r = FavouritesRead::default();
        f(&mut r);
        health::find_outcome(&r)
    };
    let err = |r: &mut FavouritesRead| r.error = Some("x".into());
    assert_eq!(v(&|_| {}), Some(Ok(())));
    assert_eq!(v(&|r| r.cancelled = true), None);
    assert_eq!(v(&err), Some(Err(Cause::Other)), "no cause: Other");
    assert_eq!(
        v(&|r| {
            err(r);
            r.cause = Some(Cause::Timeout);
        }),
        Some(Err(Cause::Timeout))
    );
    assert_eq!(
        v(&|r| {
            err(r);
            r.on_library = true;
        }),
        None,
        "a save that failed isn't the site's"
    );
    assert_eq!(
        v(&|r| {
            err(r);
            r.check = Some(Check {
                site: "a.test".into(),
                url: "https://a.test/".into(),
            });
        }),
        Some(Err(Cause::BotCheck))
    );
}

#[test]
fn clear_forgets_every_site() {
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let lib = library(d.path(), k);
        health::record(&lib, "example.org", Err(Cause::Robots), 1_000).unwrap();
        assert_eq!(health::health(&lib).unwrap().len(), 1);
        health::clear(&lib).unwrap();
        assert_eq!(health::health(&lib).unwrap().len(), 0);
        health::record(&lib, "example.net", Ok(()), 2_000).unwrap();
        assert_eq!(health::health(&lib).unwrap().len(), 1, "recorded again after");
    }
}
