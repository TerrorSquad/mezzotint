//! Site plugins' plugin side (ADR 0025): the manifest's `sites` behind `sites.read`, `PluginSites` offering only
//! granted, on plugins' sites, the sample's site hook reading an album page and a listing, and a spinning hook
//! ended by `stop_all` as a stop (the job is held, never failed). The engine's side (every request its own, the
//! caps) is stillroom-core's `tests/site_hook.rs`.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use stillroom_core::download::Stop;
use stillroom_core::download::sites::hook::{Fetched, HookError, HookPage, PageRequest, SiteAnswer, SiteHook};
use stillroom_core::library::OpenLibrary;
use stillroom_plugins::grants;
use stillroom_plugins::host::PluginHost;
use stillroom_plugins::manifest::{MAX_SITES, ManifestError};
use stillroom_plugins::site_hook::PluginSites;
use stillroom_plugins::{Manifest, Permission};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
}

struct L {
    _d: tempfile::TempDir,
    lib: Arc<OpenLibrary>,
    host: Arc<PluginHost>,
}

fn library() -> L {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &|_| None, None).unwrap());
    let host = Arc::new(PluginHost::new(Arc::clone(&lib)).unwrap());
    L { _d: d, lib, host }
}

fn install(l: &L, name: &str, granted: &[Permission]) {
    let granted: BTreeSet<Permission> = granted.iter().copied().collect();
    grants::install(l.host.runtime(), fixture(name))
        .unwrap()
        .commit(&l.lib, &granted, false)
        .unwrap();
}

fn manifest(permissions: &str, sites: &str) -> Result<Manifest, ManifestError> {
    let text = format!(
        "id = \"reader\"\nname = \"Reader\"\nversion = \"1\"\npermissions = [{permissions}]\n{}",
        if sites.is_empty() {
            String::new()
        } else {
            format!("sites = [{sites}]\n")
        }
    );
    Manifest::parse(text.as_bytes())
}

fn site(id: &str, hosts: &str, paths: &str) -> String {
    format!("{{ id = \"{id}\", name = \"A site\", hosts = [{hosts}], paths = [{paths}] }}")
}

#[test]
fn site_manifest_rules() {
    let ok = site("albums", "\"example.org\", \"*.example.net\"", r"'^/g/\d+$'");
    let m = manifest("\"sites.read\"", &ok).unwrap();
    assert_eq!(m.sites[0].hosts, ["example.org", "*.example.net"]);
    assert_eq!(manifest("\"ui.menu\"", &ok), Err(ManifestError::SitesWithoutPermission));
    assert_eq!(
        manifest("\"sites.read\"", ""),
        Err(ManifestError::SitesWithoutPermission)
    );
    for (hosts, paths) in [
        ("\"127.0.0.1\"", "'^/'"),
        ("\"*\"", "'^/'"),
        ("\"*.co.uk\"", "'^/'"),
        ("\"example.org:8080\"", "'^/'"),
        ("", "'^/'"),
        ("\"example.org\"", ""),
        ("\"example.org\"", "'('"),
        ("\"example.org\"", "''"),
    ] {
        assert_eq!(
            manifest("\"sites.read\"", &site("s", hosts, paths)),
            Err(ManifestError::BadSite("s".into())),
            "{hosts} {paths}"
        );
    }
    let twice = format!("{ok}, {ok}");
    assert_eq!(
        manifest("\"sites.read\"", &twice),
        Err(ManifestError::DuplicateId("albums".into()))
    );
    let many: Vec<String> = (0..=MAX_SITES)
        .map(|i| site(&format!("s{i}"), "\"example.org\"", "'^/'"))
        .collect();
    assert_eq!(MAX_SITES, 8);
    assert_eq!(
        manifest("\"sites.read\"", &many.join(", ")),
        Err(ManifestError::TooMany("sites"))
    );
}

/// The fake site's plain album page, as it serves `/album/9`.
fn album_page() -> String {
    let links = (0..7).fold(String::new(), |mut s, i| {
        let _ = write!(
            s,
            r#"<a class="photo" href="/photo/a9-{i}"><img src="/thumbs/album9-{i}.jpg"></a>"#
        );
        s
    });
    format!(
        r#"<h1 class="title">Album 9</h1><div class="photos">{links}</div><a rel="next" href="/album/9?page=2">Next</a>"#
    )
}

fn page(asked: &str, body: String) -> HookPage {
    HookPage {
        asked: asked.into(),
        got: Ok(Fetched {
            url: asked.into(),
            status: 200,
            body,
        }),
    }
}

#[test]
fn sample_site_reads_album() {
    let l = library();
    install(&l, "sample.wasm", &[Permission::SitesRead]);
    let hook = PluginSites::new(Arc::clone(&l.host));
    let sites = hook.sites();
    assert_eq!(sites.len(), 1);
    let s = &sites[0];
    assert_eq!(s.id(), "plugin:sample/albums");
    assert_eq!(s.read_by(), "Read by plugin Sample 0.1.0");
    assert_eq!(s.hosts, ["example.org"]);
    let address = "https://example.org/album/9";
    let stop = Stop::new();
    // first it asks for the address itself
    assert_eq!(
        hook.read(s, address, Vec::new(), &stop),
        Ok(SiteAnswer::Fetch(vec![PageRequest {
            url: address.into(),
            json: false,
        }]))
    );
    let SiteAnswer::Gallery(g) = hook.read(s, address, vec![page(address, album_page())], &stop).unwrap() else {
        panic!("a gallery")
    };
    assert_eq!(g.title.as_deref(), Some("Album 9"));
    assert_eq!(g.pictures.len(), 7);
    assert_eq!(g.pictures[0].full, "https://example.org/p/album9-0-800-0.jpeg");
    assert_eq!(g.pictures[1].full, "https://example.org/p/album9-1-800-0.png");
    assert_eq!(
        g.pictures[0].thumb.as_deref(),
        Some("https://example.org/thumbs/album9-0.jpg")
    );
    assert_eq!(g.next.as_deref(), Some("https://example.org/album/9?page=2"));
    // a listing
    let albums = "https://example.org/albums";
    let body = r#"<a class="album" href="/album/1">1</a><a class="album" href="/album/2">2</a>"#.to_string();
    assert_eq!(
        hook.read(s, albums, vec![page(albums, body)], &stop),
        Ok(SiteAnswer::Listing(vec![
            "https://example.org/album/1".into(),
            "https://example.org/album/2".into(),
        ]))
    );
    // a page the engine refused reaches it as an error, which it says back
    let refused = HookPage {
        asked: address.into(),
        got: Err("refused".into()),
    };
    assert_eq!(
        hook.read(s, address, vec![refused], &stop),
        Err(HookError::Plugin("the plugin said: refused".into()))
    );
}

#[test]
fn sites_need_grant_and_on() {
    let l = library();
    install(&l, "sample.wasm", &[Permission::Net]);
    let hook = PluginSites::new(Arc::clone(&l.host));
    assert!(hook.sites().is_empty(), "not granted sites.read");
    // a site kept from before the grant went: refused, never read
    grants::grant(&l.lib, "sample", Permission::SitesRead).unwrap();
    let s = hook.sites().remove(0);
    grants::revoke(&l.lib, "sample", Permission::SitesRead).unwrap();
    assert!(matches!(
        hook.read(&s, "https://example.org/album/1", Vec::new(), &Stop::new()),
        Err(HookError::Plugin(_))
    ));
    grants::grant(&l.lib, "sample", Permission::SitesRead).unwrap();
    grants::set_on(&l.lib, "sample", false).unwrap();
    assert!(hook.sites().is_empty(), "switched off");
}

#[test]
fn misbehaving_site_hook() {
    let l = library();
    install(&l, "misbehave.wasm", &[Permission::SitesRead]);
    let hook = Arc::new(PluginSites::new(Arc::clone(&l.host)));
    let s = hook.sites().remove(0);
    let stop = Stop::new();
    // it answers what it likes; the engine holds it to the rules (stillroom-core's tests/site_hook.rs)
    let SiteAnswer::Gallery(g) = hook
        .read(&s, "https://example.org/bad/many", Vec::new(), &stop)
        .unwrap()
    else {
        panic!("a gallery")
    };
    assert_eq!(g.pictures.len(), 20_000);
    assert!(matches!(
        hook.read(&s, "https://example.org/bad/off-site", Vec::new(), &stop),
        Ok(SiteAnswer::Fetch(r)) if r[0].url.starts_with("https://elsewhere.example.net/")
    ));
    // one that never returns: the host's stop_all (a lock, the cover, the panic key) ends it as a stop
    let (h, s2) = (Arc::clone(&hook), s.clone());
    let spin = std::thread::spawn(move || h.read(&s2, "https://example.org/bad/spin", Vec::new(), &Stop::new()));
    while l.host.runtime().running() == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    l.host.stop_all();
    assert_eq!(spin.join().unwrap(), Err(HookError::Stopped));
}
