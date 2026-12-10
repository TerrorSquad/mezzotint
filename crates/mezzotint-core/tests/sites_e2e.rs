//! Site definitions driving the engine against the local fake site's generic album (`Knobs::album`): API and HTML
//! walks, `[post]` pages read only for missing pictures, every paging mode, full size or nothing, pace hints that
//! only slow down, a family probed once per site, fallbacks only for a refusal, the same-site rule, redacted errors,
//! the Test, and a listing subscription.
#![allow(clippy::unwrap_used)]

use jiff::ZonedDateTime;
use mezzotint_core::download::cookies::load;
use mezzotint_core::download::job::{ItemStatus, Job, JobStatus};
use mezzotint_core::download::net::{Net, NetConfig, Timeouts};
use mezzotint_core::download::queue::{Action, Downloads, Env, WatchAction};
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::sites::def::{Source, parse, validate};
use mezzotint_core::download::sites::walk::{GUESTS, items};
use mezzotint_core::download::sites::{self, USER_DIR};
use mezzotint_core::download::walk::WalkError;
use mezzotint_core::download::{Stop, store};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

fn no_env(_: &str) -> Option<String> {
    None
}

fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

const API: &str = r#"format = 1
id = "album-api"
name = "Album API"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/album/(?<album>\d+)$']

[list]
url = "{origin}/api/album/{album}/photos?page={page}"
per_page = 7
json = ["photos[*]"]
full = ["file_url"]
thumb = "preview_url"
item_title = "title"
"#;

const HTML: &str = r##"format = 1
id = "album-html"
name = "Album pages"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/album/(?<album>\d+)$']

[gallery]
title = { css = "h1.title" }

[list]
url = "{origin}/album/{album}?page={page}"
per_page = 7
css = "a.photo"
attr = "href"
thumb = "img.src"

[post]
css = "#full"
attr = "src"
"##;

const LISTING: &str = r#"format = 1
id = "album-listing"
name = "Album listing"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/albums$']

[listing]
css = "a.album"
"#;

fn family(id: &str, detect: &str) -> String {
    format!(
        "format = 1\nid = \"{id}\"\nname = \"{id}\"\nkind = \"family\"\nauto = true\npaths = ['^/album/(?<album>\\d+)$']\n\n\
         [detect]\nurl = \"{detect}\"\njson = \"photos[0].id\"\n\n\
         [list]\nurl = \"{{origin}}/api/album/{{album}}/photos?page={{page}}\"\nper_page = 7\njson = [\"photos[*]\"]\n\
         full = [\"file_url\"]\n"
    )
}

struct E {
    dl: Option<Arc<Downloads>>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

/// A library with these definition files (name, text) and `profiles.json`, the engine started on it.
fn engine(defs: &[(&str, &str)], profiles: &Value, page_delay: u64) -> E {
    engine_with(
        defs,
        profiles,
        &json!({ "pageDelayMs": page_delay, "imageDelayMs": 0, "skipSimilar": 0 }),
    )
}

/// `engine` with these settings.
fn engine_with(defs: &[(&str, &str)], profiles: &Value, settings: &Value) -> E {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let put = |rel: &str, v: &Value| write_stored(&data.join(rel), v.to_string().as_bytes(), None).unwrap();
    put("test-downloads.json", settings);
    put("profiles.json", profiles);
    let dir = data.join("stillroom").join(USER_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in defs {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
    let dl = Downloads::start(lib.clone(), env(), d.path().to_path_buf()).unwrap();
    assert!(dl.sites().errors.is_empty(), "{:?}", dl.sites().errors);
    E {
        dl: Some(dl),
        lib,
        site,
        data,
        _rt: rt,
        _d: d,
    }
}

impl E {
    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    fn idle(&self) {
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
    }

    fn download(&self, path: &str) -> Job {
        let id = self.dl().add(&[self.site.url(path)]).remove(0).unwrap().id;
        self.idle();
        self.dl().job(&id).unwrap()
    }

    fn hits(&self, prefix: &str) -> Vec<String> {
        self.site
            .hits()
            .into_iter()
            .map(|h| h.path_and_query)
            .filter(|p| p.starts_with(prefix))
            .collect()
    }

    fn saved(job: &Job) -> usize {
        job.items.iter().filter(|i| i.status == ItemStatus::Saved).count()
    }

    fn pictures_on_disk(&self, job: &Job) -> usize {
        let re = regex::Regex::new(r"^[a-f0-9]{12}\.[a-z0-9]{3,4}$").unwrap();
        std::fs::read_dir(self.data.join("images").join(job.name.as_ref().unwrap()))
            .unwrap()
            .flatten()
            .filter(|e| re.is_match(&e.file_name().to_string_lossy()))
            .count()
    }
}

fn never_samples_or_thumbs(e: &E) {
    assert!(e.hits("/samples/").is_empty(), "{:?}", e.hits("/samples/"));
    assert!(e.hits("/thumbs/").is_empty(), "{:?}", e.hits("/thumbs/"));
}

#[test]
fn api_album_downloads() {
    let e = engine(&[("api.toml", API)], &json!({}), 0);
    let job = e.download("/album/21");
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert_eq!(job.definition.as_deref(), Some("album-api"));
    assert_eq!(E::saved(&job), 21);
    assert_eq!(e.pictures_on_disk(&job), 21);
    // three full pages, then the empty fourth ends it
    let api: Vec<String> = e.hits("/api/");
    assert_eq!(
        api,
        (1..=4)
            .map(|k| format!("/api/album/21/photos?page={k}"))
            .collect::<Vec<_>>()
    );
    never_samples_or_thumbs(&e);
    // the API pages asked for JSON
    let hit = e
        .site
        .hits()
        .into_iter()
        .find(|h| h.path_and_query.starts_with("/api/"))
        .unwrap();
    assert_eq!(hit.header("accept"), Some("application/json"));
}

#[test]
fn html_album_with_post_pages() {
    let e = engine(&[("html.toml", HTML)], &json!({}), 0);
    let job = e.download("/album/21");
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert_eq!(E::saved(&job), 21, "{job:?}");
    let photos = e.hits("/photo/");
    assert_eq!(photos.len(), 21, "each photo page once: {photos:?}");
    assert_eq!(photos.iter().collect::<HashSet<_>>().len(), 21);
    never_samples_or_thumbs(&e);

    // one picture set aside, and the gallery downloaded again: no photo page is read for the 20 still saved
    let file = job.items[3].file.clone().unwrap();
    store::set_aside(&e.lib, job.name.as_ref().unwrap(), &file).unwrap();
    e.lib.sync().unwrap();
    let again = e.download("/album/21");
    assert_eq!(again.status, JobStatus::Done, "{again:?}");
    let photos = e.hits("/photo/");
    for i in (0..21).filter(|i| *i != 3) {
        let n = photos.iter().filter(|p| **p == format!("/photo/a21-{i}")).count();
        assert_eq!(n, 1, "photo {i} read again: {photos:?}");
    }
    never_samples_or_thumbs(&e);
}

#[test]
fn post_page_server_error_is_retried_not_missing() {
    let e = engine(&[("html.toml", HTML)], &json!({}), 0);
    e.site.set(|k| k.fail_once = vec!["/photo/a3-1".into()]);
    let job = e.download("/album/3");
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert_eq!(E::saved(&job), 3, "{job:?}");
    assert_eq!(e.hits("/photo/a3-1").len(), 2);
}

#[test]
fn no_full_size_is_failed_not_sample() {
    let e = engine(&[("api.toml", API)], &json!({}), 0);
    e.site.set(|k| k.album.no_full = true);
    let job = e.download("/album/5");
    assert_eq!(job.items.len(), 5);
    for i in &job.items {
        assert_eq!(i.status, ItemStatus::Failed, "{i:?}");
        assert_eq!(i.error.as_deref(), Some(GUESTS));
    }
    never_samples_or_thumbs(&e);
    assert_eq!(e.hits("/p/"), Vec::<String>::new());
}

#[test]
fn hints_only_slow_down() {
    // the pace rules themselves: pace.rs's `hints_are_one_more_slow_source`; here the engine keeps to them
    let hinted = format!("{API}\n[pace]\npictures_at_once = 1\n");
    let e = engine(&[("api.toml", &hinted)], &json!({}), 0);
    let job = e.download("/album/14");
    assert_eq!(E::saved(&job), 14);
    assert_eq!(e.site.max_in_flight(), 1);
}

/// Find its galleries is offered for a list: any web address while the generic listing is on; with it off, only a
/// favourites page or an address a definition's `[listing]` claims. Never a request.
#[test]
fn lists_without_asking_the_site() {
    let listing = r#"format = 1
id = "album-pages-listing"
name = "Album pages as a listing"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/album/\d+$']

[listing]
css = "a.photo"
"#;
    let e = engine(&[("listing.toml", listing)], &json!({}), 0);
    let dl = e.dl();
    assert!(
        dl.lists(&e.site.url("/gallery/1")),
        "the generic listing reads any page"
    );
    assert!(!dl.lists("not an address"));
    assert!(!dl.lists(""));
    dl.set_site_on(sites::GENERIC_LISTING, false).unwrap();
    assert!(!dl.lists(&e.site.url("/gallery/1")));
    assert!(dl.lists(&e.site.url("/album/21")), "its definition's listing");
    assert!(dl.lists("https://example.org/showfavorites.php?userid=1&folderid=2"));
    assert!(e.site.hits().is_empty(), "{:?}", e.site.hits());
}

#[test]
fn hints_pace_listing_reads() {
    // album pages read as a listing of their photo pages, three pages long, with a page gap far above the settings'
    let listing = r#"format = 1
id = "album-pages-listing"
name = "Album pages as a listing"
kind = "site"
hosts = ["127.0.0.1"]
paths = ['^/album/\d+$']

[listing]
css = "a.photo"
next_css = "a[rel=next]"

[pace]
page_delay_ms = 300
"#;
    let e = engine(&[("listing.toml", listing)], &json!({}), 0);
    let gaps = |e: &E| {
        let at: Vec<Instant> = e
            .site
            .hits()
            .into_iter()
            .filter(|h| h.path_and_query.starts_with("/album/"))
            .map(|h| h.at)
            .collect();
        at.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>()
    };
    assert_eq!(e.dl().read_listing(&e.site.url("/album/21")).unwrap().len(), 21);
    let read = gaps(&e);
    assert_eq!(read.len(), 2, "{read:?}");
    // jittered from x0.75
    assert!(read.iter().all(|g| *g >= Duration::from_millis(220)), "{read:?}");
}

#[test]
fn probe_once_remembered() {
    let miss = family("fam-a", "{origin}/api/nothing");
    let hit = family("fam-b", "{origin}/api/album/1/photos?page=1");
    let e = engine(&[("fam-a.toml", &miss), ("fam-b.toml", &hit)], &json!({}), 0);
    let job = e.download("/album/3");
    assert_eq!(job.definition.as_deref(), Some("fam-b"), "{job:?}");
    assert_eq!(E::saved(&job), 3);
    assert_eq!(e.hits("/api/nothing").len(), 1);
    assert_eq!(e.hits("/api/album/1/").len(), 1);
    let prefs = e.lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs.pointer("/sites/127.0.0.1/definition"), Some(&json!("fam-b")));
    assert_eq!(prefs.pointer("/sites/127.0.0.1/detected"), Some(&json!(true)));
    // another gallery on the site: no probe
    let other = e.download("/album/4");
    assert_eq!(other.definition.as_deref(), Some("fam-b"));
    assert_eq!(e.hits("/api/nothing").len(), 1);
    assert_eq!(e.hits("/api/album/1/").len(), 1);
}

#[test]
fn remembered_family_reads_only_its_addresses() {
    let hit = family("fam-b", "{origin}/api/album/1/photos?page=1");
    let e = engine(&[("fam-b.toml", &hit)], &json!({}), 0);
    // a page-reader download on the site before any family was found
    let before = e.download("/g/plain-3-800-0");
    assert_eq!(before.definition, None);
    let job = e.download("/album/3");
    assert_eq!(job.definition.as_deref(), Some("fam-b"), "{job:?}");
    let api = e.hits("/api/").len();
    // an address the family's paths don't match stays with the page reader: no feed walk with empty variables
    let other = e.download("/g/plain-4-800-0");
    assert_eq!(other.definition, None, "{other:?}");
    assert_eq!(other.status, JobStatus::Done, "{other:?}");
    // nor does the earlier page-reader download switch when it is added again
    let again = e.download("/g/plain-3-800-0");
    assert_eq!(again.id, before.id);
    assert_eq!(again.definition, None, "{again:?}");
    assert_eq!(e.hits("/api/").len(), api, "{:?}", e.hits("/api/"));
}

#[test]
fn one_probe_per_site_at_a_time() {
    let miss = family("fam-a", "{origin}/api/nothing");
    let hit = family("fam-b", "{origin}/api/album/1/photos?page=1");
    let e = engine_with(
        &[("fam-a.toml", &miss), ("fam-b.toml", &hit)],
        &json!({}),
        &json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "galleriesPerSite": 3 }),
    );
    let urls: Vec<String> = ["/album/3", "/album/4", "/album/5"]
        .iter()
        .map(|p| e.site.url(p))
        .collect();
    let ids: Vec<String> = e.dl().add(&urls).into_iter().map(|a| a.unwrap().id).collect();
    e.idle();
    for id in &ids {
        let job = e.dl().job(id).unwrap();
        assert_eq!(job.definition.as_deref(), Some("fam-b"), "{job:?}");
    }
    // the jobs started together, and the site was asked once per candidate
    assert_eq!(e.hits("/api/nothing").len(), 1);
    assert_eq!(e.hits("/api/album/1/").len(), 1);
}

#[test]
fn shutdown_ends_waited_reads() {
    // a definition whose list page never answers, and a listing that never answers
    let slow = API.replace("/api/album/{album}/photos?page={page}", "/never?a={album}&page={page}");
    let listing = LISTING.replace("^/albums$", "^/never$");
    let mut e = engine(&[("api.toml", &slow), ("listing.toml", &listing)], &json!({}), 0);
    let dl = e.dl.take().unwrap();
    let (test_url, listing_url) = (e.site.url("/album/3"), e.site.url("/never"));
    let (d1, d2) = (dl.clone(), dl.clone());
    let test = std::thread::spawn(move || d1.test_site(&test_url));
    let read = std::thread::spawn(move || d2.read_listing(&listing_url));
    let deadline = Instant::now() + Duration::from_secs(10);
    // one page at a time on the site: the other read waits on its lane
    while e.hits("/never").is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(e.hits("/never").len(), 1);
    let at = Instant::now();
    dl.shutdown();
    assert!(test.join().unwrap().is_err());
    assert!(read.join().unwrap().is_err());
    assert!(at.elapsed() < Duration::from_secs(5), "{:?}", at.elapsed());
    // nothing is asked after the lock, and nothing holds the library but the test
    assert!(dl.test_site(&e.site.url("/album/3")).is_err());
    drop(dl);
    assert_eq!(Arc::strong_count(&e.lib), 1);
    let prefs = e.lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs.pointer("/sites"), None, "{prefs}");
}

fn with_fallback() -> String {
    API.replace("paths =", "fallback = \"album-html\"\npaths =")
}

#[test]
fn fallback_on_401_only() {
    let api = with_fallback();
    let e = engine(&[("a-api.toml", &api), ("b-html.toml", HTML)], &json!({}), 0);
    e.site.set(|k| k.album.api_status = Some(401));
    let job = e.download("/album/7");
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert_eq!(E::saved(&job), 7, "{job:?}");
    assert!(
        job.notes
            .iter()
            .any(|n| n.contains("refused its API to guests") && n.contains("Album pages")),
        "{:?}",
        job.notes
    );
    // the API open again: the next read says nothing of the fallback
    e.site.set(|k| k.album.api_status = None);
    let job = e.download("/album/7");
    assert!(
        !job.notes.iter().any(|n| n.contains("refused its API")),
        "{:?}",
        job.notes
    );
}

#[test]
fn fallback_not_on_captcha() {
    let api = with_fallback();
    let e = engine(&[("a-api.toml", &api), ("b-html.toml", HTML)], &json!({}), 0);
    e.site.set(|k| k.album.api_captcha = true);
    let job = e.download("/album/7");
    assert_eq!(job.status, JobStatus::Failed);
    assert!(job.bot_check.is_some(), "{job:?}");
    assert!(
        e.hits("/album/").is_empty(),
        "the fallback asked: {:?}",
        e.hits("/album/")
    );
}

#[test]
fn login_redirect_fails_job() {
    let api = with_fallback();
    let e = engine(&[("a-api.toml", &api), ("b-html.toml", HTML)], &json!({}), 0);
    e.site.set(|k| k.album.api_redirect = Some("/login".into()));
    let job = e.download("/album/7");
    assert_eq!(job.status, JobStatus::Failed);
    // as a page reader's login redirect: the site waits for the owner to get past it
    assert_eq!(job.error.as_deref(), Some("127.0.0.1 showed a bot check"));
    assert!(job.bot_check.is_some());
    assert_eq!(e.hits("/album/"), Vec::<String>::new());
}

#[test]
fn off_site_redirect_refused() {
    let e = engine(&[("api.toml", API)], &json!({}), 0);
    let port = e.site.port;
    e.site
        .set(|k| k.album.api_redirect = Some(format!("http://localhost:{port}/elsewhere?x=1")));
    let job = e.download("/album/7");
    assert_eq!(job.status, JobStatus::Failed);
    let error = job.error.unwrap();
    assert!(error.contains("another site (http://localhost:"), "{error}");
    assert!(error.contains("x=…"), "{error}");
    assert_eq!(e.hits("/elsewhere"), Vec::<String>::new());
}

#[test]
fn errors_redacted() {
    let def = API.replace(
        "/api/album/{album}/photos?page={page}",
        "/nope/{album}?q=secret&page={page}",
    );
    let e = engine(&[("api.toml", &def)], &json!({}), 0);
    let job = e.download("/album/7");
    assert_eq!(job.status, JobStatus::Failed);
    let error = job.error.unwrap();
    assert!(
        error.contains("/nope/7?q=…&page=…") && error.contains("HTTP 404"),
        "{error}"
    );
    assert!(!error.contains("secret"), "{error}");
    let t = e.dl().test_site(&e.site.url("/album/7")).unwrap();
    let problem = t.problem.unwrap();
    assert!(problem.contains("q=…") && !problem.contains("secret"), "{problem}");
}

#[test]
fn definition_requests_on_lanes() {
    let e = engine(&[("api.toml", API)], &json!({}), 120);
    let job = e.download("/album/21");
    assert_eq!(E::saved(&job), 21);
    let hits = e.site.hits();
    assert_eq!(hits[0].path_and_query, "/robots.txt");
    let pages: Vec<_> = hits.iter().filter(|h| h.path_and_query.starts_with("/api/")).collect();
    assert_eq!(pages.len(), 4);
    // one at a time, the site's page gap between each (jittered from x0.75)
    for w in pages.windows(2) {
        assert!(
            w[1].at.duration_since(w[0].at) >= Duration::from_millis(85),
            "{:?}",
            w[1].at - w[0].at
        );
    }
}

#[test]
fn no_definition_uses_scraper_walk() {
    let e = engine(&[("api.toml", API)], &json!({}), 0);
    let job = e.download("/g/plain-3-800-0");
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert_eq!(job.definition, None);
    assert_eq!(E::saved(&job), 3);
    assert_eq!(e.hits("/api/"), Vec::<String>::new());
}

#[test]
fn profile_wins_over_family() {
    let fam = family("fam-b", "{origin}/api/album/1/photos?page=1");
    let e = engine(
        &[("fam-b.toml", &fam)],
        &json!({ "127.0.0.1": { "selector": "div.photos" } }),
        0,
    );
    let job = e.download("/album/3");
    assert_eq!(job.definition, None, "{job:?}");
    assert_eq!(job.selector, "div.photos");
    assert!(e.hits("/api/").is_empty(), "probed: {:?}", e.hits("/api/"));
    // a Test names the profile, not the general reader
    let t = e.dl().test_site(&e.site.url("/album/3")).unwrap();
    assert!(t.page_reader && t.definition.as_deref() == Some("127.0.0.1"), "{t:?}");
}

#[test]
fn definition_off_fails_job_clearly() {
    let e = engine(&[("api.toml", API)], &json!({}), 0);
    let job = e.download("/album/2");
    assert_eq!(job.definition.as_deref(), Some("album-api"));
    sites::set_on(&e.lib, "album-api", false).unwrap();
    assert_eq!(e.dl().reload_sites(), Vec::new());
    assert!(e.dl().act(&job.id, Action::Retry));
    e.idle();
    let job = e.dl().job(&job.id).unwrap();
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(
        job.error.as_deref(),
        Some("The site definition Album API is off or gone. Turn it on in Sites, or remove this download")
    );
    let listed = e.dl().sites();
    assert!(listed.defs.iter().any(|d| d.id == "album-api" && !d.on));
}

#[test]
fn test_site_reads_pages_only() {
    let e = engine(&[("html.toml", HTML)], &json!({}), 0);
    let t = e.dl().test_site(&e.site.url("/album/21")).unwrap();
    assert_eq!(t.problem, None, "{t:?}");
    assert_eq!(t.definition.as_deref(), Some("album-html"));
    assert_eq!(t.title.as_deref(), Some("Album 21"));
    assert_eq!(t.pictures, 7);
    assert_eq!(t.missing_full, 0);
    assert_eq!(t.first_full, Some(e.site.url("/p/album21-0-800-0.jpeg")));
    assert!(!t.page_reader);
    // an address no definition claims: said as a typed answer, and nothing is asked for
    let before = e.site.hits().len();
    let none = e.dl().test_site(&e.site.url("/gallery/3")).unwrap();
    assert!(
        none.page_reader && none.definition.is_none() && none.problem.is_none(),
        "{none:?}"
    );
    assert_eq!(e.site.hits().len(), before);
    let asked: Vec<String> = e
        .site
        .hits()
        .into_iter()
        .map(|h| h.path_and_query)
        .filter(|p| p != "/robots.txt")
        .collect();
    assert!(asked.len() <= 3, "{asked:?}");
    assert!(
        asked
            .iter()
            .all(|p| p.starts_with("/album/") || p.starts_with("/photo/")),
        "{asked:?}"
    );
}

#[test]
fn listing_subscription_with_definition() {
    let e = engine(&[("api.toml", API), ("listing.toml", LISTING)], &json!({}), 0);
    let url = e.site.url("/albums");
    let id = e.dl().watch(&url, 24, false).unwrap();
    let sub = |e: &E| e.dl().watches().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(sub(&e).kind, mezzotint_core::download::watch::WatchKind::Listing);
    let check = |e: &E| {
        let before = sub(e).last_checked;
        assert!(e.dl().watch_act(&id, WatchAction::CheckNow));
        std::thread::sleep(Duration::from_millis(2));
        e.dl().watch_due(&ZonedDateTime::now());
        let deadline = Instant::now() + Duration::from_secs(30);
        while sub(e).last_checked == before && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        e.idle();
    };
    // the first check is the baseline: what the listing shows when watching starts is never queued
    check(&e);
    assert_eq!(sub(&e).last_new, Some(0), "{:?}", sub(&e));
    assert_eq!(e.dl().snapshot().len(), 0);
    assert_eq!(sub(&e).seen.as_ref().map(Vec::len), Some(3), "{:?}", sub(&e));
    // a later check queues only the gallery added since
    e.site.set(|k| k.album.listed = 4);
    check(&e);
    assert_eq!(sub(&e).last_new, Some(1), "{:?}", sub(&e));
    let queued: Vec<String> = e.dl().snapshot().into_iter().map(|j| j.url).collect();
    assert_eq!(queued, [e.site.url("/album/4")]);
    assert_eq!(e.dl().read_listing(&url).unwrap().len(), 4);
}

/// A listing check started now; waits for it to end.
fn check_now(e: &E, id: &str) {
    let sub = |e: &E| e.dl().watches().into_iter().find(|s| s.id == id).unwrap();
    let before = sub(e).last_checked;
    assert!(e.dl().watch_act(id, WatchAction::CheckNow));
    std::thread::sleep(Duration::from_millis(2));
    e.dl().watch_due(&ZonedDateTime::now());
    let deadline = Instant::now() + Duration::from_secs(30);
    while sub(e).last_checked == before && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    e.idle();
}

#[test]
fn listing_watched_through_a_definition_fails_when_it_is_off() {
    // the generic listing's pattern would take every album link the definition's selector never read
    let e = engine(&[("api.toml", API), ("listing.toml", LISTING)], &json!({}), 0);
    std::fs::write(
        e.data.join("stillroom/prefs.json"),
        json!({ "galleryPattern": "/album/{id}" }).to_string(),
    )
    .unwrap();
    let id = e.dl().watch(&e.site.url("/albums"), 24, false).unwrap();
    let sub = |e: &E| e.dl().watches().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(sub(&e).definition.as_deref(), Some("album-listing"));
    check_now(&e, &id);
    assert_eq!(sub(&e).seen.as_ref().map(Vec::len), Some(3), "{:?}", sub(&e));
    sites::set_on(&e.lib, "album-listing", false).unwrap();
    e.dl().reload_sites();
    e.site.set(|k| k.album.listed = 5);
    let asked = e.hits("/albums").len();
    check_now(&e, &id);
    assert_eq!(e.dl().snapshot().len(), 0);
    assert_eq!(e.hits("/albums").len(), asked);
    assert_eq!(sub(&e).fails, 1, "{:?}", sub(&e));
}

#[test]
fn empty_first_listing_read_is_no_baseline() {
    let e = engine(&[("api.toml", API), ("listing.toml", LISTING)], &json!({}), 0);
    let id = e.dl().watch(&e.site.url("/albums"), 24, false).unwrap();
    let sub = |e: &E| e.dl().watches().into_iter().find(|s| s.id == id).unwrap();
    // a maintenance page with no links: not what the listing shows
    e.site.set(|k| k.album.listed = 0);
    check_now(&e, &id);
    assert_eq!(sub(&e).seen, None, "{:?}", sub(&e));
    // the first read with galleries is the baseline: nothing queued
    e.site.set(|k| k.album.listed = 3);
    check_now(&e, &id);
    assert_eq!(e.dl().snapshot().len(), 0);
    assert_eq!(sub(&e).seen.as_ref().map(Vec::len), Some(3), "{:?}", sub(&e));
}

#[test]
fn login_page_refusing_is_no_fallback() {
    // the API sends guests to a login page that answers 401: a login wall, not a closed API
    let api = with_fallback();
    let e = engine(&[("a-api.toml", &api), ("b-html.toml", HTML)], &json!({}), 0);
    e.site.set(|k| {
        k.album.api_redirect = Some("/login".into());
        k.album.login_status = Some(401);
    });
    let job = e.download("/album/7");
    assert_eq!(job.status, JobStatus::Failed, "{job:?}");
    assert!(job.bot_check.is_some(), "{job:?}");
    assert_eq!(e.hits("/album/"), Vec::<String>::new());
}

#[test]
fn no_family_answer_remembered() {
    let miss = family("fam-a", "{origin}/api/nothing");
    let e = engine(&[("fam-a.toml", &miss)], &json!({}), 0);
    e.site.set(|k| k.album.per_page = 50);
    let a = e.download("/album/3");
    let b = e.download("/album/4");
    assert_eq!(a.definition, None, "{a:?}");
    assert_eq!(b.definition, None, "{b:?}");
    // asked once for the site, and the answer (none) remembered
    assert_eq!(e.hits("/api/nothing").len(), 1);
    let prefs = e.lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs.pointer("/sites/127.0.0.1/detected"), Some(&json!(true)));
    assert_eq!(prefs.pointer("/sites/127.0.0.1/definition"), None);
    // a retry doesn't ask again either
    assert!(e.dl().act(&a.id, Action::Retry));
    e.idle();
    assert_eq!(e.hits("/api/nothing").len(), 1);
    // a Test asks anew
    let t = e.dl().test_site(&e.site.url("/album/3")).unwrap();
    assert!(t.problem.is_some(), "{t:?}");
    assert_eq!(e.hits("/api/nothing").len(), 2);
}

#[test]
fn not_here_is_remembered_per_family() {
    let miss = family("fam-a", "{origin}/api/nothing");
    // another family, of another address shape, that does run there
    let other = family("fam-c", "{origin}/api/album/1/photos?page=1").replace("'^/album/", "'^/albm/");
    let e = engine(&[("fam-a.toml", &miss), ("fam-c.toml", &other)], &json!({}), 0);
    e.site.set(|k| k.album.per_page = 50);
    let a = e.download("/album/3");
    assert_eq!(a.definition, None, "{a:?}");
    assert_eq!(e.hits("/api/nothing").len(), 1);
    // fam-a's "not here" doesn't keep fam-c from being asked at its own address shape
    let c = e.download("/albm/4");
    assert_eq!(c.definition.as_deref(), Some("fam-c"), "{c:?}");
    assert_eq!(e.hits("/api/album/1/").len(), 1);
    // and each answer stays: neither is asked again
    let a2 = e.download("/album/5");
    let c2 = e.download("/albm/6");
    assert_eq!((a2.definition, c2.definition.as_deref()), (None, Some("fam-c")));
    assert_eq!(e.hits("/api/nothing").len(), 1);
    assert_eq!(e.hits("/api/album/1/").len(), 1);
}

#[test]
fn probe_bot_check_holds_site_and_decides_nothing() {
    let hit = family("fam-b", "{origin}/api/album/1/photos?page=1");
    let e = engine(&[("fam-b.toml", &hit)], &json!({}), 0);
    e.site.set(|k| k.album.api_captcha = true);
    let job = e.download("/album/3");
    assert_eq!(job.status, JobStatus::Failed, "{job:?}");
    assert!(job.bot_check.is_some(), "{job:?}");
    let prefs = e.lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs.pointer("/sites/127.0.0.1/detected"), None, "{prefs}");
    // past the check, a retry probes again and finds the family
    e.site.set(|k| k.album.api_captcha = false);
    assert!(e.dl().act(&job.id, Action::Retry));
    e.idle();
    let job = e.dl().job(&job.id).unwrap();
    assert_eq!(job.definition.as_deref(), Some("fam-b"), "{job:?}");
    assert_eq!(E::saved(&job), 3);
}

#[test]
fn test_with_probe_keeps_the_list_page() {
    // a family whose title is read from the address' own page: probe, list page, and no title read
    let fam = HTML
        .replace("id = \"album-html\"", "id = \"fam-html\"")
        .replace(
            "kind = \"site\"\nhosts = [\"127.0.0.1\"]",
            "kind = \"family\"\nauto = true",
        )
        .replace(
            "[gallery]",
            "[detect]\nurl = \"{origin}/albums\"\ncss = \"a.album\"\n\n[gallery]",
        );
    let e = engine(&[("fam.toml", &fam)], &json!({}), 0);
    let t = e.dl().test_site(&e.site.url("/album/21")).unwrap();
    assert_eq!(t.definition.as_deref(), Some("fam-html"), "{t:?}");
    assert_eq!(t.pictures, 7, "{t:?}");
    let asked: Vec<String> = e
        .site
        .hits()
        .into_iter()
        .map(|h| h.path_and_query)
        .filter(|p| p != "/robots.txt")
        .collect();
    assert!(asked.len() <= 3, "{asked:?}");
    assert!(asked.contains(&"/album/21?page=1".to_string()), "{asked:?}");
    // a Test reports what it found and remembers nothing for the site
    let prefs = e.lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs.pointer("/sites/127.0.0.1"), None, "{prefs}");
}

#[test]
fn listing_is_not_a_gallery() {
    let e = engine(&[("listing.toml", LISTING)], &json!({}), 0);
    let added = e.dl().add(&[e.site.url("/albums")]).remove(0);
    assert_eq!(
        added.err().as_deref(),
        Some("That's a listing of galleries, not a gallery: press Find its galleries to pick them")
    );
    assert!(e.site.hits().is_empty());
}

// --- the walk alone ------------------------------------------------------------------------------------

fn local_only(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn half() -> f64 {
    0.5
}

fn net(d: &tempfile::TempDir) -> Net {
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let settings = json!({ "pageDelayMs": 0, "imageDelayMs": 0 });
    write_stored(&data.join("test-downloads.json"), settings.to_string().as_bytes(), None).unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = read_settings(lib.paths(), None).unwrap();
    let jar = Arc::new(load(&lib, &no_env, d.path(), 1_700_000_000_000.0).unwrap());
    Net::new(NetConfig {
        allow: local_only,
        timeouts: Timeouts::default(),
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar,
        random: half,
    })
    .unwrap()
}

fn def(text: &str) -> mezzotint_core::download::sites::def::SiteDef {
    let d = parse(text, Source::Builtin).unwrap();
    validate(&d, &HashSet::new()).unwrap();
    d
}

#[tokio::test]
async fn cursor_offset_next_paging() {
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    let client = net(&d);
    let stop = Stop::new();
    let count = |since: usize, prefix: &str| {
        site.hits()[since..]
            .iter()
            .filter(|h| h.path_and_query.starts_with(prefix))
            .count()
    };
    let walk = |text: String, path: &'static str| {
        let (net, site_url, stop) = (&client, site.url(path), &stop);
        async move { items(net, &def(&text), &site_url, stop).await }
    };

    // offset: a short last page ends it
    let offset = API
        .replace("photos?page={page}", "photos?offset={offset}")
        .replace("per_page = 7", "paging = \"offset\"\nper_page = 7");
    let at = site.hits().len();
    let b = walk(offset, "/album/20").await.unwrap();
    assert_eq!(b.items.len(), 20);
    assert_eq!(count(at, "/api/"), 3);
    assert_eq!(b.items[19].offset, 19);
    assert_eq!(b.title.as_deref(), Some("Photo 0"));

    // cursor: until there is no next cursor
    let cursor = API
        .replace("photos?page={page}", "photos?cursor={cursor}")
        .replace("per_page = 7", "paging = \"cursor\"\ncursor = \"next\"");
    let at = site.hits().len();
    assert_eq!(walk(cursor.clone(), "/album/21").await.unwrap().items.len(), 21);
    assert_eq!(count(at, "/api/"), 3);

    // a cursor that comes back: the same address twice stops
    site.set(|k| k.album.cursor_loop = true);
    let at = site.hits().len();
    assert_eq!(walk(cursor, "/album/21").await.unwrap().items.len(), 14);
    assert_eq!(count(at, "/api/"), 2);
    site.set(|k| k.album.cursor_loop = false);

    // next links
    let next = HTML
        .replace("?page={page}", "?page=1")
        .replace("per_page = 7", "paging = \"next\"\nnext_css = \"a[rel=next]\"");
    let at = site.hits().len();
    assert_eq!(walk(next, "/album/21").await.unwrap().items.len(), 21);
    assert_eq!(count(at, "/album/21?page="), 3);

    // a status meaning "no more pages", past the first
    let ended = API.replace("per_page = 7\n", "end_status = [400]\n");
    site.set(|k| k.album.past_end = Some(400));
    let at = site.hits().len();
    assert_eq!(walk(ended.clone(), "/album/21").await.unwrap().items.len(), 21);
    assert_eq!(count(at, "/api/"), 4);
    // without it, the same 400 is an error that names the page, without its query values
    let plain = API.replace("per_page = 7\n", "");
    match walk(plain, "/album/21").await {
        Err(WalkError::Page(m) | WalkError::Read(m, _)) => {
            assert!(m.contains("photos?page=…") && m.contains("HTTP 400"), "{m}");
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn walk_pages_stay_on_the_site() {
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    let client = net(&d);
    // a definition assigned to a site its hosts don't name still only reads the address' own site
    let other = API
        .replace("{origin}/api", "https://example.org/api")
        .replace("127.0.0.1", "example.org");
    let e = items(&client, &def(&other), &site.url("/album/3"), &Stop::new())
        .await
        .unwrap_err();
    assert!(e.to_string().contains("is on another site than the address"), "{e}");
    assert!(site.hits().is_empty());

    // a next link leaving the site: what was read stands, the walk ends there and says why
    let port = site.port;
    site.set(|k| k.album.next_href = Some(format!("http://localhost:{port}/album/21?page=2&s=1")));
    let next = HTML
        .replace("?page={page}", "?page=1")
        .replace("per_page = 7", "paging = \"next\"\nnext_css = \"a[rel=next]\"");
    let b = items(&client, &def(&next), &site.url("/album/21"), &Stop::new())
        .await
        .unwrap();
    assert_eq!(b.items.len(), 7);
    assert!(
        b.warnings
            .iter()
            .any(|w| w.contains("localhost") && w.contains("s=…") && w.contains("another site")),
        "{:?}",
        b.warnings
    );
    assert!(site.hits().iter().all(|h| !h.path_and_query.contains("s=1")));
}

#[tokio::test]
async fn network_errors_keep_no_query_values() {
    let d = tempfile::tempdir().unwrap();
    let net = net(&d);
    // a port nothing listens on
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let def = def(&API.replace(
        "/api/album/{album}/photos?page={page}",
        "/api/album/{album}/photos?q=secret&page={page}",
    ));
    let e = items(&net, &def, &format!("http://127.0.0.1:{port}/album/3"), &Stop::new())
        .await
        .unwrap_err()
        .to_string();
    assert!(!e.contains("secret"), "{e}");
    assert!(e.contains("q=…"), "{e}");
}
