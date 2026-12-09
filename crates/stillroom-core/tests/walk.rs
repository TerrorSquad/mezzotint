//! The gallery page walk against the local fake site, checked against the reference's own `galleryItems`.
#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex, RwLock};
use stillroom_core::download::Stop;
use stillroom_core::download::cookies::{Jar, load};
use stillroom_core::download::net::{Net, NetConfig, NetError, Timeouts};
use stillroom_core::download::settings::read_settings;
use stillroom_core::download::walk::{GalleryOptions, Resume, WalkError, gallery_items, pictures_on_page};
use stillroom_core::library::OpenLibrary;
use stillroom_core::stored::write_stored;
use stillroom_fake_site::start;

fn no_env(_: &str) -> Option<String> {
    None
}

fn local_only(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn random() -> f64 {
    0.5
}

struct Env {
    _d: tempfile::TempDir,
    net: Net,
    _jar: Arc<Jar>,
}

fn env() -> Env {
    env_paced(0)
}

/// With `page_delay` ms between pages.
fn env_paced(page_delay: u64) -> Env {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let settings = json!({ "pageDelayMs": page_delay, "imageDelayMs": 0 });
    write_stored(&data.join("settings.json"), settings.to_string().as_bytes(), None).unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = read_settings(lib.paths(), None, &no_env).unwrap();
    let jar = Arc::new(load(&lib, &no_env, d.path(), 1_700_000_000_000.0).unwrap());
    let net = Net::new(NetConfig {
        allow: local_only,
        timeouts: Timeouts::default(),
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar: jar.clone(),
        random,
    })
    .unwrap();
    Env { _d: d, net, _jar: jar }
}

fn gallery() -> GalleryOptions {
    GalleryOptions {
        selector: "#gallery".into(),
        slideshow_selector: Some("#slideshow".into()),
        ..GalleryOptions::default()
    }
}

/// Our walk as JSON: the batch, or a bot check / block by name and message.
async fn ours(e: &Env, url: &str, o: &GalleryOptions) -> Value {
    match gallery_items(&e.net, url, o, &Stop::new()).await {
        Ok(b) => serde_json::to_value(b).unwrap(),
        Err(WalkError::Net(NetError::BotCheck { message, .. })) => {
            json!({ "error": "BotCheckError", "message": message })
        }
        Err(WalkError::Net(NetError::Blocked(message, _))) => json!({ "error": "BlockedError", "message": message }),
        Err(other) => panic!("{other}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn walk_cases_read_what_they_read() {
    let site = start("127.0.0.1").await;
    let e = env();
    let paged = GalleryOptions {
        page_query: Some("view=2".into()),
        page_param: Some("page".into()),
        ..gallery()
    };
    let resumed = GalleryOptions {
        resume: Some(Resume {
            page: 1,
            offset: 3,
            base: site.url("/s/x-7-800-0/0"),
        }),
        ..paged.clone()
    };
    let cases = [
        ("/g/a-12-800-0", gallery()),
        ("/g/a-12-800-0?title=My%20Gallery", gallery()),
        ("/pictures/x", paged),
        ("/pictures/x", resumed),
        ("/v/c", gallery()),
        ("/g/broken-4-800-0", gallery()),
        ("/gallery/7", gallery()),
        ("/b/a-3-800-0", gallery()),
    ];
    // each case's batch, with the fake site's address as http://site (and `site` in names) (`snapshots/it__walk__walk@<n>.snap`)
    for (n, (path, o)) in cases.into_iter().enumerate() {
        let url = site.url(path);
        let got = ours(&e, &url, &o).await;
        if path.starts_with("/b/") {
            assert_eq!(got["error"], "BotCheckError");
        } else {
            assert!(!got["items"].as_array().unwrap().is_empty(), "{path}: {got}");
        }
        // the address, and the name made from it, carry the fake site's port
        let port = site.url("").rsplit(':').next().unwrap().to_string();
        let text = serde_json::to_string_pretty(&got)
            .unwrap()
            .replace(&site.url(""), "http://site")
            .replace(&format!("127-0-0-1-{port}"), "site");
        insta::assert_snapshot!(format!("walk@{n}"), text, path);
    }
}

/// The paged gallery's thumbnails are named like its full sizes, but none is ever asked for.
#[tokio::test(flavor = "multi_thread")]
async fn walk_never_requests_thumbnails() {
    let site = start("127.0.0.1").await;
    let e = env();
    let o = GalleryOptions {
        page_query: Some("view=2".into()),
        page_param: Some("page".into()),
        ..gallery()
    };
    let b = gallery_items(&e.net, &site.url("/pictures/x"), &o, &Stop::new())
        .await
        .unwrap();
    assert_eq!(b.stated, Some(7));
    assert_eq!(
        b.items.iter().map(|i| i.offset).collect::<Vec<_>>(),
        (0..7).collect::<Vec<_>>()
    );
    let hits = site.hits();
    assert!(hits.iter().any(|h| h.path_and_query.starts_with("/pictures/x")));
    assert!(
        hits.iter()
            .all(|h| !h.path_and_query.starts_with("/images/thumbs/") && !h.path_and_query.starts_with("/t/")),
        "{:?}",
        hits.iter().map(|h| &h.path_and_query).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn walk_robots_blocked() {
    let site = start("127.0.0.1").await;
    site.set(|k| k.robots = "User-agent: *\nDisallow: /g/\n".into());
    let e = env();
    let got = gallery_items(&e.net, &site.url("/g/a-3-800-0"), &gallery(), &Stop::new()).await;
    assert!(matches!(got, Err(WalkError::Net(NetError::Blocked(..)))), "{got:?}");
    assert!(site.hits_to("/g/a-3-800-0").is_empty());
}

#[tokio::test]
async fn walk_empty_selector() {
    let site = start("127.0.0.1").await;
    let e = env();
    let o = GalleryOptions {
        selector: "#nothing".into(),
        ..gallery()
    };
    let got = gallery_items(&e.net, &site.url("/g/a-3-800-0"), &o, &Stop::new()).await;
    let Err(WalkError::Page(m)) = got else {
        panic!("{got:?}")
    };
    // the reference's explanation, and no advice about JavaScript (there's no browser here)
    assert!(m.starts_with("#nothing isn't"), "{m}");
    assert!(
        m.contains("Containers that do hold images here: #gallery (3 images)"),
        "{m}"
    );
    assert!(!m.contains("Settings > Downloads"), "{m}");
}

#[tokio::test]
async fn pictures_on_page_picks_by_stem() {
    let site = start("127.0.0.1").await;
    let e = env();
    let stop = Stop::new();
    // three slides: the one named like the thumbnail
    let three = site.url("/s/a-3-800-0/1");
    let got = pictures_on_page(
        &e.net,
        &three,
        Some("#slideshow"),
        Some(&site.url("/images/thumbs/a-1-800-0.png")),
        &stop,
    )
    .await
    .unwrap();
    assert_eq!(got, vec![site.url("/p/a-1-800-0.png")]);
    // nothing matches among three: it can't tell which
    let none = pictures_on_page(
        &e.net,
        &three,
        Some("#slideshow"),
        Some(&site.url("/t/zz-9.png")),
        &stop,
    )
    .await
    .unwrap();
    assert_eq!(none, Vec::<String>::new());
    // a single slide is taken as is
    let one = site.url("/s/q-1-800-0/0");
    let got = pictures_on_page(&e.net, &one, Some("#slideshow"), Some(&site.url("/t/zz-9.png")), &stop)
        .await
        .unwrap();
    assert_eq!(got, vec![site.url("/p/q-0-800-0.jpeg")]);
}

fn paged() -> GalleryOptions {
    GalleryOptions {
        page_query: Some("view=2".into()),
        page_param: Some("page".into()),
        ..gallery()
    }
}

#[tokio::test]
async fn walk_max_pages_bound() {
    let site = start("127.0.0.1").await;
    let e = env();
    let o = GalleryOptions {
        max_pages: Some(2),
        ..paged()
    };
    let b = gallery_items(&e.net, &site.url("/pictures/x"), &o, &Stop::new())
        .await
        .unwrap();
    assert_eq!(b.items.len(), 6, "two pages of three");
    assert!(
        b.warnings
            .contains(&"Found 6 of the 7 pictures the gallery states.".to_string())
    );
    let pages: Vec<String> = site
        .hits()
        .into_iter()
        .map(|h| h.path_and_query)
        .filter(|p| p.starts_with("/pictures/x"))
        .collect();
    assert_eq!(pages.len(), 2, "{pages:?}");
    assert!(pages.iter().all(|p| !p.contains("page=2")), "{pages:?}");
}

#[tokio::test]
async fn walk_next_link_cycle() {
    let site = start("127.0.0.1").await;
    let e = env();
    let b = gallery_items(&e.net, &site.url("/cycle/0"), &gallery(), &Stop::new())
        .await
        .unwrap();
    assert_eq!(b.items.len(), 4, "both pages' pictures");
    assert_eq!(site.hits_to("/cycle/0").len(), 1, "the link back isn't followed");
    assert_eq!(site.hits_to("/cycle/1").len(), 1);
}

#[tokio::test]
async fn walk_page_param_does_nothing() {
    let site = start("127.0.0.1").await;
    let e = env();
    // without view=2 the site ignores the page number: page 2 shows page 1 again
    let o = GalleryOptions {
        page_query: None,
        ..paged()
    };
    let b = gallery_items(&e.net, &site.url("/pictures/x"), &o, &Stop::new())
        .await
        .unwrap();
    assert_eq!(b.items.len(), 3);
    assert!(
        b.warnings.iter().any(|w| w
            == "Gallery page 2 showed the same pictures as an earlier page: the page parameter (page) does nothing on this address, so no further pages were read."),
        "{:?}",
        b.warnings
    );
}

#[tokio::test]
async fn walk_stop_mid_walk() {
    let site = start("127.0.0.1").await;
    // the slideshow page waits 400 ms for its turn: the stop lands while it waits
    let e = env_paced(400);
    let stop = Stop::new();
    let walk = tokio::spawn({
        let (net, url, stop) = (e.net.clone(), site.url("/g/a-3-800-0"), stop.clone());
        async move { gallery_items(&net, &url, &gallery(), &stop).await }
    });
    while site.hits_to("/g/a-3-800-0").is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    stop.stop(stillroom_core::download::StopWhy::Stop);
    let got = walk.await.unwrap();
    assert_eq!(
        got.unwrap_err(),
        WalkError::Net(NetError::Stopped),
        "an error, not a warning"
    );
    assert!(site.hits_to("/s/a-3-800-0/0").is_empty());
}
