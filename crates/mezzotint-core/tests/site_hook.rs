//! Site plugins (ADR 0025, decision 2) through the `SiteHook` port, against the fake site: `resolve`'s place for
//! them (the owner's TOML beats a plugin, a plugin beats profiles, built-ins and probes), the engine making every
//! request (pages on the address' own site, pictures through the picture fetch, a thumbnail never), the caps on
//! rounds, pages and pictures, site health's two plugin causes, the Test writing nothing, Find reading a plugin's
//! listing, a stopped call holding the job, and the CLI never running a plugin. The hook here is plain Rust standing
//! in for the plugin host (`mezzotint-plugins`' `PluginSites`, tested there against the wasm fixtures).
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::Stop;
use mezzotint_core::download::cookies::load as load_jar;
use mezzotint_core::download::health::Cause;
use mezzotint_core::download::job::{FailReason, ItemStatus, Job, JobStatus};
use mezzotint_core::download::net::{Net, NetConfig, Timeouts};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::sites::hook::{
    self, GalleryAnswer, HookError, HookPage, MAX_ROUNDS, PageRequest, PictureRef, PluginRead, PluginSite, SiteAnswer,
    SiteHook,
};
use mezzotint_core::download::sites::walk::{GUESTS, MAX_PICTURES};
use mezzotint_core::download::sites::{self, Resolved, USER_DIR, assign, set_on};
use mezzotint_core::download::walk::WalkError;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const FORMATS: [&str; 3] = ["jpeg", "png", "webp"];

fn no_env(_: &str) -> Option<String> {
    None
}

fn env() -> Env {
    Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()))
}

fn plugin_site(host: &str) -> PluginSite {
    PluginSite::new(
        ("example", "Example", "1.2"),
        "albums",
        "Example albums",
        vec![host.to_string()],
        vec![r"^/album/\d+$".into(), "^/albums$".into(), r"^/bad/[a-z-]+$".into()],
    )
}

/// The sample plugin's reading, in Rust: the album page, its photos at full size (`/p/album<n>-<i>-800-0.<fmt>`)
/// and its next page; `/albums` lists the albums; `/bad/<how>` misbehaves.
#[derive(Default)]
struct Fake {
    site: Option<PluginSite>,
    calls: AtomicUsize,
    /// The pages each call was handed.
    handed: Mutex<Vec<Vec<HookPage>>>,
    /// Blocks every call until the test lets go.
    hold: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

fn origin(url: &str) -> String {
    url.split('/').take(3).collect::<Vec<_>>().join("/")
}

fn attr_after(html: &str, marker: &str) -> Vec<String> {
    html.split(marker)
        .skip(1)
        .filter_map(|r| r.split('"').next())
        .map(str::to_owned)
        .collect()
}

impl SiteHook for Fake {
    fn sites(&self) -> Vec<PluginSite> {
        self.site.clone().into_iter().collect()
    }

    fn read(
        &self,
        _site: &PluginSite,
        address: &str,
        pages: Vec<HookPage>,
        _stop: &Stop,
    ) -> Result<SiteAnswer, HookError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.handed.lock().unwrap().push(pages.clone());
        if let Some(rx) = self.hold.lock().unwrap().take() {
            let _ = rx.recv();
            return Err(HookError::Stopped);
        }
        let o = origin(address);
        let gallery = |pictures: Vec<PictureRef>| {
            Ok(SiteAnswer::Gallery(GalleryAnswer {
                title: Some("Bad".into()),
                tags: Vec::new(),
                pictures,
                next: None,
            }))
        };
        if let Some(how) = address.split("/bad/").nth(1) {
            return match how {
                "off-site" if pages.is_empty() => Ok(SiteAnswer::Fetch(vec![PageRequest {
                    url: "http://elsewhere.example.net/page".into(),
                    json: false,
                }])),
                "off-site" => Err(HookError::Plugin(format!("refused: {:?}", pages[0].got))),
                "loop" => Ok(SiteAnswer::Fetch(vec![PageRequest {
                    url: format!("{o}/page/1"),
                    json: false,
                }])),
                "wide" => Ok(SiteAnswer::Fetch(
                    (0..9)
                        .map(|i| PageRequest {
                            url: format!("{o}/page/{i}"),
                            json: false,
                        })
                        .collect(),
                )),
                "thumb" => gallery(
                    (0..3)
                        .map(|i| PictureRef {
                            full: format!("{o}/thumbs/album3-{i}.jpg"),
                            thumb: Some(format!("{o}/thumbs/album3-{i}.jpg")),
                            name: None,
                        })
                        .collect(),
                ),
                "many" => gallery(
                    (0..20_000)
                        .map(|i| PictureRef {
                            full: format!("{o}/p/many-{i}-800-0.jpeg"),
                            thumb: None,
                            name: None,
                        })
                        .collect(),
                ),
                "error" => Err(HookError::Plugin("the plugin said: no such album".into())),
                "deadline" => Err(HookError::Limit("the plugin took too long".into())),
                _ => Err(HookError::Plugin(format!("no way {how}"))),
            };
        }
        let Some(page) = pages.into_iter().next() else {
            return Ok(SiteAnswer::Fetch(vec![PageRequest {
                url: address.to_string(),
                json: false,
            }]));
        };
        let got = page.got.map_err(HookError::Plugin)?;
        if address.ends_with("/albums") {
            let albums = attr_after(&got.body, "class=\"album\" href=\"")
                .into_iter()
                .map(|h| format!("{o}{h}"))
                .collect();
            return Ok(SiteAnswer::Listing(albums));
        }
        let thumbs = attr_after(&got.body, "<img src=\"");
        let pictures = attr_after(&got.body, "class=\"photo\" href=\"")
            .into_iter()
            .enumerate()
            .filter_map(|(k, href)| {
                let (n, i) = href.strip_prefix("/photo/a")?.split_once('-')?;
                let fmt = FORMATS[i.parse::<usize>().ok()? % 3];
                Some(PictureRef {
                    full: format!("{o}/p/album{n}-{i}-800-0.{fmt}"),
                    thumb: thumbs.get(k).map(|t| format!("{o}{t}")),
                    name: None,
                })
            })
            .collect();
        let title = got
            .body
            .split("<h1 class=\"title\">")
            .nth(1)
            .and_then(|r| r.split("</h1>").next())
            .map(str::to_owned);
        Ok(SiteAnswer::Gallery(GalleryAnswer {
            title,
            tags: vec!["From plugin".into()],
            pictures,
            next: attr_after(&got.body, "rel=\"next\" href=\"")
                .into_iter()
                .next()
                .map(|h| format!("{o}{h}")),
        }))
    }
}

struct E {
    dl: Option<Arc<Downloads>>,
    lib: Arc<OpenLibrary>,
    site: Site,
    data: PathBuf,
    hook: Arc<Fake>,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

impl Drop for E {
    fn drop(&mut self) {
        if let Some(dl) = self.dl.take() {
            dl.shutdown();
        }
    }
}

/// A library (keyed or plain) with these definition files, the engine on it and the fake hook set (`hooked`).
fn engine(keyed: bool, defs: &[(&str, &str)], hooked: bool) -> E {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let key = keyed.then(|| Key::parse(K1).unwrap());
    if let Some(k) = &key {
        std::fs::write(data.join("key-check"), seal(b"stillroom-key-check-v1", k.content())).unwrap();
    }
    let put = |rel: &str, v: &Value| write_stored(&data.join(rel), v.to_string().as_bytes(), key.as_ref()).unwrap();
    put(
        "test-downloads.json",
        &json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0 }),
    );
    put("profiles.json", &json!({}));
    let dir = data.join("stillroom").join(USER_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in defs {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, key).unwrap());
    let dl = Downloads::start(lib.clone(), env(), d.path().to_path_buf()).unwrap();
    let hook = Arc::new(Fake {
        site: Some(plugin_site("127.0.0.1")),
        ..Fake::default()
    });
    if hooked {
        dl.set_site_hook(Some(hook.clone()));
    }
    E {
        dl: Some(dl),
        lib,
        site,
        data,
        hook,
        _rt: rt,
        _d: d,
    }
}

impl E {
    fn dl(&self) -> &Downloads {
        self.dl.as_ref().unwrap()
    }

    fn download(&self, path: &str) -> Job {
        let id = self.dl().add(&[self.site.url(path)]).remove(0).unwrap().id;
        assert!(
            self.dl().wait_idle(Duration::from_secs(60)),
            "{:?}",
            self.dl().snapshot()
        );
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

    fn likely(&self) -> Option<Cause> {
        self.dl()
            .site_health()
            .into_iter()
            .find(|h| h.site == "127.0.0.1")?
            .likely
    }
}

fn saved(job: &Job) -> usize {
    job.items.iter().filter(|i| i.status == ItemStatus::Saved).count()
}

const USER_DEF: &str = r#"format = 1
id = "own-albums"
name = "My albums"
kind = "site"
hosts = ["example.org", "127.0.0.1"]
paths = ['^/album/(?<album>\d+)$']

[list]
url = "{origin}/api/album/{album}/photos?page={page}"
per_page = 7
json = ["photos[*]"]
full = ["file_url"]
"#;

fn family(id: &str) -> String {
    format!(
        "format = 1\nid = \"{id}\"\nname = \"{id}\"\nkind = \"family\"\nauto = true\npaths = ['^/album/(?<album>\\d+)$']\n\n\
         [detect]\nurl = \"{{origin}}/api/album/1/photos\"\njson = \"photos[0].id\"\n\n\
         [list]\nurl = \"{{origin}}/api/album/{{album}}/photos?page={{page}}\"\nper_page = 7\njson = [\"photos[*]\"]\n\
         full = [\"file_url\"]\n"
    )
}

fn library(defs: &[(&str, &str)]) -> (tempfile::TempDir, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let dir = data.join("stillroom").join(USER_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in defs {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    (d, lib)
}

fn id_of(r: &Resolved) -> String {
    match r {
        Resolved::Def(d) => d.id.clone(),
        Resolved::Probe(ds) => format!("probe {}", ds.len()),
        Resolved::Plugin(p) => p.id().to_string(),
        Resolved::Scraper => "scraper".into(),
    }
}

const PLUGIN_ID: &str = "plugin:example/albums";

#[test]
fn resolve_user_def_beats_plugin() {
    let (_d, lib) = library(&[("own.toml", USER_DEF)]);
    let mut reg = sites::load(&lib, &Value::Null);
    reg.set_plugin_sites(vec![plugin_site("example.org")]);
    assert_eq!(id_of(&reg.resolve("https://example.org/album/3", None)), "own-albums");
    // where the owner's file doesn't claim it, the plugin does
    assert_eq!(id_of(&reg.resolve("https://example.org/albums", None)), PLUGIN_ID);
}

#[test]
fn resolve_plugin_beats_builtin_and_probe() {
    let (_d, lib) = library(&[("fam.toml", &family("fam-a"))]);
    let profiles = json!({ "example.org": { "selector": "#g" } });
    let without = sites::load(&lib, &profiles);
    assert_eq!(
        id_of(&without.resolve("https://example.org/album/3", None)),
        "example.org"
    );
    assert_eq!(id_of(&without.resolve("https://example.net/album/3", None)), "probe 1");
    let mut reg = sites::load(&lib, &profiles);
    reg.set_plugin_sites(vec![plugin_site("example.org"), plugin_site("example.net")]);
    // over the profile (and so over a built-in site definition, which comes after it) and over the probe
    assert_eq!(id_of(&reg.resolve("https://example.org/album/3", None)), PLUGIN_ID);
    assert_eq!(id_of(&reg.resolve("https://example.net/album/3", None)), PLUGIN_ID);
    // its paths still decide
    assert_eq!(id_of(&reg.resolve("https://example.org/about", None)), "example.org");
    // listed beside the definitions, naming the plugin
    let view = sites::view(&reg, &lib);
    assert_eq!(view.plugins.len(), 2);
    assert_eq!(view.plugins[0].id, PLUGIN_ID);
    assert_eq!(view.plugins[0].read_by, "Read by plugin Example 1.2");
    assert!(view.plugins[0].on);
}

#[test]
fn resolve_assigned_plugin() {
    let (_d, lib) = library(&[("own.toml", USER_DEF)]);
    let mut reg = sites::load(&lib, &Value::Null);
    // a plugin site assigned to another host reads it, over the owner's file, when its paths match
    reg.set_plugin_sites(vec![plugin_site("example.com")]);
    assert_eq!(
        id_of(&reg.resolve("https://127.0.0.1/album/3", Some(PLUGIN_ID))),
        PLUGIN_ID
    );
    assert_eq!(
        id_of(&reg.resolve("https://127.0.0.1/about", Some(PLUGIN_ID))),
        "scraper"
    );
    assign(&lib, "127.0.0.1", Some(PLUGIN_ID)).unwrap();
    let mut reg = sites::load(&lib, &Value::Null);
    reg.set_plugin_sites(vec![plugin_site("example.com")]);
    let view = sites::view(&reg, &lib);
    assert_eq!(view.plugins[0].assigned, ["127.0.0.1"]);
}

#[test]
fn resolve_plugin_off_falls_through() {
    let (_d, lib) = library(&[("fam.toml", &family("fam-a"))]);
    set_on(&lib, PLUGIN_ID, false).unwrap();
    let mut reg = sites::load(&lib, &Value::Null);
    reg.set_plugin_sites(vec![plugin_site("example.org")]);
    assert_eq!(id_of(&reg.resolve("https://example.org/album/3", None)), "probe 1");
    assert_eq!(
        id_of(&reg.resolve("https://example.org/album/3", Some(PLUGIN_ID))),
        "probe 1"
    );
    assert!(!sites::view(&reg, &lib).plugins[0].on);
    // a plugin switched off, removed or ungranted is simply not among the hook's sites
    let reg = sites::load(&lib, &Value::Null);
    assert_eq!(id_of(&reg.resolve("https://example.org/album/3", None)), "probe 1");
}

fn plugin_site_downloads(keyed: bool) {
    let e = engine(keyed, &[], true);
    let job = e.download("/album/9");
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert_eq!(job.definition.as_deref(), Some(PLUGIN_ID));
    assert_eq!(saved(&job), 9, "{job:?}");
    // the album's two pages, each once, and every picture at full size: no thumbnail, no photo page
    assert_eq!(e.hits("/album/"), ["/album/9", "/album/9?page=2"]);
    assert!(e.hits("/thumbs/").is_empty(), "{:?}", e.hits("/thumbs/"));
    assert_eq!(e.hits("/photo/"), Vec::<String>::new());
    assert_eq!(e.hits("/p/").len(), 9);
    // the plugin was handed only the pages it asked for: none, then each page once
    let handed = e.hook.handed.lock().unwrap().clone();
    assert_eq!(handed.len(), 3, "{handed:?}");
    assert_eq!(handed[0], Vec::<HookPage>::new());
    assert_eq!(handed[2][0].asked, e.site.url("/album/9?page=2"));
    assert_eq!(e.likely(), None);
    let name = job.name.clone().unwrap();
    let folder = e.data.join("images").join(&name);
    let files = std::fs::read_dir(&folder).unwrap().count();
    assert!(files >= 9, "{files}");
    if keyed {
        assert_eq!(name.len(), 10, "a keyed gallery folder is an id: {name}");
    }
    assert!(e.lib.galleries().unwrap().iter().any(|g| g.name == name));
}

#[test]
fn plugin_site_downloads_gallery() {
    plugin_site_downloads(false);
    plugin_site_downloads(true);
}

#[test]
fn plugin_page_off_site_refused() {
    let e = engine(false, &[], true);
    let job = e.download("/bad/off-site");
    assert_eq!(job.status, JobStatus::Failed, "{job:?}");
    // never asked for: the plugin got an error answer for it instead
    let handed = e.hook.handed.lock().unwrap().clone();
    let got = &handed[1][0];
    assert_eq!(got.asked, "http://elsewhere.example.net/page");
    assert!(got.got.as_ref().unwrap_err().contains("another site"), "{:?}", got.got);
    assert_eq!(job.reason, Some(FailReason::Plugin));
    assert_eq!(e.hits("/page"), Vec::<String>::new());
}

#[test]
fn plugin_thumb_as_full_never_requested() {
    let e = engine(false, &[], true);
    let job = e.download("/bad/thumb");
    assert_eq!(job.items.len(), 3, "{job:?}");
    for i in &job.items {
        assert_eq!(i.status, ItemStatus::Failed, "{i:?}");
        assert_eq!(i.error.as_deref(), Some(GUESTS));
        assert!(i.item.variants.is_empty(), "{i:?}");
        assert!(i.item.thumb.is_some(), "the thumbnail is kept");
    }
    assert!(e.hits("/thumbs/").is_empty(), "{:?}", e.hits("/thumbs/"));
}

#[test]
fn plugin_rounds_capped() {
    let e = engine(false, &[], true);
    let job = e.download("/bad/loop");
    assert_eq!(job.status, JobStatus::Failed, "{job:?}");
    assert_eq!(job.reason, Some(FailReason::PluginLimit));
    assert!(
        job.error.as_deref().unwrap().contains(hook::TOO_MANY_PAGES),
        "{:?}",
        job.error
    );
    assert_eq!(e.hook.calls.load(Ordering::SeqCst), MAX_ROUNDS);
    // each round but the one past the cap asked for its page
    assert_eq!(e.hits("/page/1").len(), MAX_ROUNDS);
    assert_eq!(e.likely(), None, "one failure is no likely cause yet");
    // more than eight pages in one answer: refused before any is asked for
    let wide = e.download("/bad/wide");
    assert_eq!(wide.reason, Some(FailReason::PluginLimit), "{wide:?}");
    assert_eq!(e.hits("/page/0"), Vec::<String>::new());
    e.download("/bad/deadline");
    assert_eq!(e.likely(), Some(Cause::PluginLimit));
}

fn net() -> (tempfile::TempDir, Net) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    write_stored(
        &data.join("test-downloads.json"),
        json!({ "pageDelayMs": 0 }).to_string().as_bytes(),
        None,
    )
    .unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = read_settings(lib.paths(), None).unwrap();
    let jar = Arc::new(load_jar(&lib, &no_env, d.path(), 1_700_000_000_000.0).unwrap());
    let net = Net::new(NetConfig {
        allow: |ip| ip == IpAddr::V4(Ipv4Addr::LOCALHOST),
        timeouts: Timeouts::default(),
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar,
        random: || 0.5,
    })
    .unwrap();
    (d, net)
}

#[tokio::test(flavor = "multi_thread")]
async fn plugin_pictures_capped() {
    let site = start("127.0.0.1").await;
    let (_d, net) = net();
    let p = PluginRead {
        hook: Arc::new(Fake::default()),
        site: plugin_site("127.0.0.1"),
    };
    let b = hook::items(&net, &p, &site.url("/bad/many"), &Stop::new())
        .await
        .unwrap();
    assert_eq!(b.items.len(), MAX_PICTURES);
    assert!(
        b.warnings.iter().any(|w| w.contains("Only the first")),
        "{:?}",
        b.warnings
    );
    assert_eq!(b.site_used.as_deref(), Some(PLUGIN_ID));
    assert!(site.hits().is_empty(), "the walk asked for nothing");
    // a gallery answer where a listing was asked for, and the other way round, are said plainly
    let l = hook::listing(&net, &p, &site.url("/bad/thumb"), &Stop::new()).await;
    assert!(matches!(l, Err(WalkError::Page(_))), "{l:?}");
}

#[test]
fn plugin_listing_feeds_find() {
    let e = engine(false, &[], true);
    let url = e.site.url("/albums");
    assert!(e.dl().lists(&url));
    let found = e.dl().read_listing(&url).unwrap();
    assert_eq!(
        found,
        (1..=3).map(|n| e.site.url(&format!("/album/{n}"))).collect::<Vec<_>>()
    );
    assert_eq!(e.hits("/albums"), ["/albums"]);
    // a listing address isn't a gallery to download
    let job = e.download("/albums");
    assert_eq!(job.status, JobStatus::Failed, "{job:?}");
    assert!(job.error.as_deref().unwrap().contains("Find its galleries"), "{job:?}");
}

#[test]
fn plugin_error_recorded_in_health() {
    let e = engine(false, &[], true);
    for _ in 0..3 {
        let job = e.download("/bad/error");
        assert_eq!(job.status, JobStatus::Failed, "{job:?}");
        assert_eq!(job.reason, Some(FailReason::Plugin));
        assert!(
            job.error.as_deref().unwrap().starts_with("Read by plugin Example 1.2"),
            "{job:?}"
        );
    }
    assert_eq!(e.likely(), Some(Cause::PluginError));
}

/// Every file under `dir`, with its bytes; the index and the archive's one-time import (the engine's own start,
/// running beside the test) left out.
fn tree(dir: &std::path::Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = p.file_name().unwrap().to_string_lossy();
        if name == "archive" || name.starts_with("index.db") {
            continue;
        }
        if p.is_dir() {
            out.extend(tree(&p));
        } else {
            out.push((p.clone(), std::fs::read(&p).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn plugin_test_writes_nothing() {
    let e = engine(false, &[], true);
    let before = tree(&e.data);
    let t = e.dl().test_site(&e.site.url("/album/9")).unwrap();
    assert_eq!(t.problem, None, "{t:?}");
    assert_eq!(t.definition.as_deref(), Some(PLUGIN_ID));
    assert_eq!(t.title.as_deref(), Some("Album 9"));
    assert_eq!(t.pictures, 7, "the first page only");
    assert_eq!(t.first_full, Some(e.site.url("/p/album9-0-800-0.jpeg")));
    let asked: Vec<String> = e
        .site
        .hits()
        .into_iter()
        .map(|h| h.path_and_query)
        .filter(|p| p != "/robots.txt")
        .collect();
    assert_eq!(asked, ["/album/9"]);
    // a Test that would go past three pages stops, saying so
    let wide = e.dl().test_site(&e.site.url("/bad/wide")).unwrap();
    assert!(wide.problem.is_some(), "{wide:?}");
    assert!(e.hits("/page/").len() <= hook::TEST_PAGES, "{:?}", e.hits("/page/"));
    assert_eq!(tree(&e.data), before, "a Test writes nothing");
}

#[test]
fn cli_runs_no_plugin() {
    // the CLI never sets a hook: with none, a plugin's address falls through to the page reader
    let cli = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/bin/mezzotint-cli.rs")).unwrap();
    assert!(!cli.contains("set_site_hook"), "the CLI runs no plugin");
    let e = engine(false, &[], false);
    assert_eq!(e.dl().sites().plugins.len(), 0);
    let t = e.dl().test_site(&e.site.url("/album/9")).unwrap();
    assert!(t.page_reader && t.definition.is_none(), "{t:?}");
    assert_eq!(e.hook.calls.load(Ordering::SeqCst), 0);
    // the hook let go (a lock, a close): its sites go with it
    e.dl().set_site_hook(Some(e.hook.clone()));
    assert_eq!(e.dl().sites().plugins.len(), 1);
    e.dl().set_site_hook(None);
    assert_eq!(e.dl().sites().plugins.len(), 0);
}

#[test]
fn plugin_stopped_by_stop_all_holds_job() {
    let e = engine(false, &[], true);
    let (tx, rx) = std::sync::mpsc::channel();
    *e.hook.hold.lock().unwrap() = Some(rx);
    let id = e.dl().add(&[e.site.url("/album/4")]).remove(0).unwrap().id;
    // the plugin host's stop_all (a lock, the cover, the panic key) ends the call: Stopped
    while e.hook.calls.load(Ordering::SeqCst) == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    tx.send(()).unwrap();
    assert!(e.dl().wait_idle(Duration::from_secs(30)));
    let job = e.dl().job(&id).unwrap();
    assert_eq!(job.status, JobStatus::Stopped, "held, never failed: {job:?}");
    assert!(e.dl().site_health().is_empty(), "a stopped read is no outcome");
    // the owner carries on: it reads again, now to the end
    assert!(e.dl().act(&id, mezzotint_core::download::queue::Action::Resume));
    assert!(e.dl().wait_idle(Duration::from_secs(60)));
    let job = e.dl().job(&id).unwrap();
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert_eq!(saved(&job), 4);
}
