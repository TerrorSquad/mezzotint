//! The built-in gallery software families (WordPress with its page fallback, Lychee, Piwigo) and the generic listing
//! page of galleries, each against the fake site answering as that software does for guests (`start_as`): an album
//! saved whole at full size, smaller copies never asked for, a picture hidden from guests failing clearly,
//! robots.txt's Crawl-delay kept, WordPress and Lychee read only when assigned, Piwigo found by one probe, and the
//! listing giving the links that match the owner's gallery pattern, its subscription queueing only new galleries.
#![allow(clippy::unwrap_used)]

use crate::families_common;

use families_common::{E, SCALED_FLOOR, SLOW_ROBOTS, crawl_delay_kept, engine, saved};
use mezzotint_core::download::job::{ItemStatus, Job};
use mezzotint_core::download::sites::{self, walk::GUESTS};
use mezzotint_core::download::watch::WatchKind;
use mezzotint_fake_site::Family;
use serde_json::{Value, json};

const WP_POST: &str = "/2024/05/a-day-out/";
const WP_UPLOADS: &str = "/wp-content/uploads/";
const LYCHEE_ALBUM: &str = "/gallery/summer24";
const PIWIGO_ALBUM: &str = "/index.php?/category/5";

/// The engine and a server answering as `f`, with `id` assigned to its site when given.
fn assigned(f: Family, id: Option<&str>, closed: bool) -> E {
    let e = engine(f, |_| {});
    e.site.set(|k| k.api_closed = closed);
    if let Some(id) = id {
        e.dl.assign_site("127.0.0.1", Some(id)).unwrap();
    }
    e
}

fn failed(job: &Job) -> Vec<Option<String>> {
    job.items
        .iter()
        .filter(|i| i.status == ItemStatus::Failed)
        .map(|i| i.error.clone())
        .collect()
}

/// Requests for a picture's smaller copies: WordPress's `-WxH` and `-scaled` files.
fn wp_copies(e: &E) -> Vec<String> {
    e.hits(WP_UPLOADS)
        .into_iter()
        .filter(|p| p.rsplit('/').next().is_some_and(|f| f.contains('-')))
        .collect()
}

#[test]
fn wordpress_assigned_downloads() {
    let e = assigned(Family::WordPress, Some("wordpress"), false);
    let job = e.download(WP_POST);
    assert_eq!(job.definition.as_deref(), Some("wordpress"), "{job:?}");
    assert_eq!(saved(&job), 9, "{job:?}");
    assert_eq!(e.files(&job).len(), 9);
    // named by the post's h1, not its og:title or its address
    assert_eq!(job.name.as_deref(), Some("by-the-sea"), "{job:?}");
    // two pages of five and four, then 400 past the last
    assert_eq!(
        e.hits("/wp-json/"),
        [1, 2, 3].map(|p| format!("/wp-json/wp/v2/media?parent=42&per_page=100&page={p}"))
    );
    // the scaled picture came from its upload, never the `-scaled` copy
    assert!(
        e.hits(&format!("{WP_UPLOADS}2024/05/p3.jpeg")).len() == 1,
        "{:?}",
        e.hits(WP_UPLOADS)
    );
    assert_eq!(wp_copies(&e), Vec::<String>::new());
}

#[test]
fn wordpress_not_auto() {
    let e = assigned(Family::WordPress, None, false);
    let job = e.download(WP_POST);
    assert_eq!(job.definition, None, "{job:?}");
    assert_eq!(e.hits("/wp-json/"), Vec::<String>::new());
}

#[test]
fn wordpress_rest_closed_falls_back_html() {
    let e = assigned(Family::WordPress, Some("wordpress"), true);
    let job = e.download(WP_POST);
    assert_eq!(job.definition.as_deref(), Some("wordpress"), "{job:?}");
    assert!(
        job.notes.iter().any(|n| n.contains("refused its API to guests")),
        "{:?}",
        job.notes
    );
    assert_eq!(job.name.as_deref(), Some("by-the-sea"), "{job:?}");
    // the eight links to files are saved; the one to an attachment page fails, its img never taken instead
    assert_eq!(saved(&job), 8, "{job:?}");
    assert_eq!(failed(&job), [Some(GUESTS.to_string())]);
    assert_eq!(wp_copies(&e), Vec::<String>::new());
    assert_eq!(e.hits("/2024/05/a-day-out/p9/"), Vec::<String>::new());
    // the fallback reads the post page the API walk already read, not asking for it again
    assert_eq!(e.site.hits_to(WP_POST).len(), 1, "{:?}", e.hits("/"));
}

#[test]
fn wordpress_samples_and_thumbs_never_requested() {
    for closed in [false, true] {
        let e = assigned(Family::WordPress, Some("wordpress"), closed);
        let job = e.download(WP_POST);
        assert!(saved(&job) >= 8, "{job:?}");
        assert_eq!(wp_copies(&e), Vec::<String>::new(), "closed: {closed}");
    }
}

#[test]
fn wordpress_robots_and_crawl_delay_kept() {
    let e = assigned(Family::WordPress, Some("wordpress"), false);
    e.site.set(|k| k.robots = SLOW_ROBOTS.into());
    let job = e.download(WP_POST);
    assert_eq!(saved(&job), 9, "{job:?}");
    // the post, then three REST pages
    crawl_delay_kept(&e.site, &[WP_UPLOADS], 4, SCALED_FLOOR);
}

#[test]
fn lychee_album_downloads() {
    let e = assigned(Family::Lychee, Some("lychee"), false);
    let job = e.download(LYCHEE_ALBUM);
    assert_eq!(job.definition.as_deref(), Some("lychee"), "{job:?}");
    // named by the album's title, not its id
    assert_eq!(job.name.as_deref(), Some("summer-walk"), "{job:?}");
    // 10 photos, one whose original guests may not see
    assert_eq!(saved(&job), 9, "{job:?}");
    assert_eq!(failed(&job), [Some(GUESTS.to_string())]);
    assert_eq!(e.files(&job).len(), 9);
    // three pages of four, then an empty one
    assert_eq!(e.hits("/api/v2/Album::photos").len(), 4, "{:?}", e.hits("/api/"));
}

#[test]
fn lychee_not_auto() {
    let e = assigned(Family::Lychee, None, false);
    let job = e.download(LYCHEE_ALBUM);
    assert_eq!(job.definition, None, "{job:?}");
    assert_eq!(e.hits("/api/"), Vec::<String>::new());
}

#[test]
fn lychee_samples_and_thumbs_never_requested() {
    let e = assigned(Family::Lychee, Some("lychee"), false);
    let job = e.download(LYCHEE_ALBUM);
    assert_eq!(saved(&job), 9, "{job:?}");
    assert_eq!(e.hits("/uploads/medium/"), Vec::<String>::new());
    assert_eq!(e.hits("/uploads/thumb/"), Vec::<String>::new());
}

#[test]
fn lychee_robots_and_crawl_delay_kept() {
    let e = assigned(Family::Lychee, Some("lychee"), false);
    e.site.set(|k| k.robots = SLOW_ROBOTS.into());
    let job = e.download(LYCHEE_ALBUM);
    assert_eq!(saved(&job), 9, "{job:?}");
    crawl_delay_kept(&e.site, &["/uploads/original/"], 4, SCALED_FLOOR);
}

#[test]
fn piwigo_probe_and_download() {
    let e = assigned(Family::Piwigo, None, false);
    let job = e.download(PIWIGO_ALBUM);
    assert_eq!(job.definition.as_deref(), Some("piwigo"), "{job:?}");
    assert_eq!(
        e.hits("/ws.php?format=json&method=pwg.session.getStatus").len(),
        1,
        "probed once"
    );
    // three pages of pictures (4, 4, 2, the server's own page size), then an empty one
    let pages = e.hits("/ws.php?format=json&method=pwg.categories.getImages");
    assert_eq!(pages.len(), 4, "{pages:?}");
    assert!(pages[0].ends_with("&page=0"), "{pages:?}");
    assert_eq!(saved(&job), 9, "{job:?}");
    assert_eq!(failed(&job), [Some(GUESTS.to_string())]);
    // derivatives are smaller sizes: never asked for
    assert_eq!(e.hits("/i.php"), Vec::<String>::new());
    let prefs = e.lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs.pointer("/sites/127.0.0.1/definition"), Some(&json!("piwigo")));
    // remembered: a second album asks no probe
    let _ = e.download("/index.php?/category/6");
    assert_eq!(e.hits("/ws.php?format=json&method=pwg.session.getStatus").len(), 1);
}

#[test]
fn piwigo_samples_and_thumbs_never_requested() {
    let e = assigned(Family::Piwigo, None, false);
    let job = e.download(PIWIGO_ALBUM);
    assert_eq!(saved(&job), 9, "{job:?}");
    assert_eq!(e.hits("/i.php"), Vec::<String>::new());
}

#[test]
fn piwigo_robots_and_crawl_delay_kept() {
    let e = assigned(Family::Piwigo, None, false);
    e.site.set(|k| k.robots = SLOW_ROBOTS.into());
    let job = e.download(PIWIGO_ALBUM);
    assert_eq!(saved(&job), 9, "{job:?}");
    crawl_delay_kept(&e.site, &["/upload/"], 4, SCALED_FLOOR);
}

#[test]
fn listing_finds_pattern_links() {
    let e = assigned(Family::Listing, None, false);
    let found = e.dl.read_listing(&e.site.url("/list")).unwrap();
    let want: Vec<String> = (1..=5).map(|n| e.site.url(&format!("/gallery/{n}"))).collect();
    assert_eq!(found, want);
    // pages only: the listing's two
    assert_eq!(e.hits("/list"), ["/list", "/list?page=2"]);
    assert_eq!(e.hits("/gallery/"), Vec::<String>::new());
}

#[test]
fn listing_reads_the_owners_pattern() {
    let e = assigned(Family::Listing, None, false);
    e.lib
        .update_own_json("prefs.json", |v| v["galleryPattern"] = json!("/gallery/{id}/comments"))
        .unwrap();
    let found = e.dl.read_listing(&e.site.url("/list")).unwrap();
    assert_eq!(found, [e.site.url("/gallery/2/comments")]);
}

#[test]
fn listing_never_reads_a_gallery() {
    // explicit only: the generic listing never takes an address someone downloads
    let e = assigned(Family::Listing, None, false);
    let job = e.download("/list");
    assert_eq!(job.definition, None, "{job:?}");
}

#[test]
fn listing_subscription_generic() {
    let e = assigned(Family::Listing, None, false);
    let url = e.site.url("/list");
    // a plain page watched as a gallery stays one; the owner says when it is a listing
    let id = e.dl.watch_listing(&url, 24, false).unwrap();
    let sub = |e: &E| e.dl.watches().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(sub(&e).kind, WatchKind::Listing);
    // the first check is the baseline
    e.check(&id);
    assert_eq!(sub(&e).last_new, Some(0), "{:?}", sub(&e));
    assert_eq!(sub(&e).seen.as_ref().map(Vec::len), Some(5), "{:?}", sub(&e));
    assert_eq!(e.dl.snapshot().len(), 0);
    // a later check queues only the galleries added since
    e.site.set(|k| k.content.added = 2);
    e.check(&id);
    assert_eq!(sub(&e).last_new, Some(2), "{:?}", sub(&e));
    let mut queued: Vec<String> = e.dl.snapshot().into_iter().map(|j| j.url).collect();
    queued.sort();
    assert_eq!(queued, [e.site.url("/gallery/101"), e.site.url("/gallery/102")]);
    // nothing new since: the first page's links were all seen, so the check reads no further
    let before = e.hits("/list").len();
    e.check(&id);
    assert_eq!(sub(&e).last_new, Some(0), "{:?}", sub(&e));
    assert_eq!(e.hits("/list")[before..], ["/list"]);
}

#[test]
fn listing_page_watched_plainly_is_a_gallery() {
    let e = assigned(Family::Listing, None, false);
    let id = e.dl.watch(&e.site.url("/list"), 24, false).unwrap();
    let sub = e.dl.watches().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(sub.kind, WatchKind::Gallery);
}

#[test]
fn listing_never_assigned_to_a_site() {
    let e = assigned(Family::Listing, None, false);
    assert!(sites::assign(&e.lib, "127.0.0.1", Some(sites::GENERIC_LISTING)).is_err());
    let refused = e.dl.assign_site("127.0.0.1", Some(sites::GENERIC_LISTING)).unwrap_err();
    assert!(refused.contains("never for a site"), "{refused}");
    let prefs = e.lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs.pointer("/sites/127.0.0.1"), None, "{prefs}");
}

#[test]
fn listing_robots_and_crawl_delay_kept() {
    let e = assigned(Family::Listing, None, false);
    e.site.set(|k| k.robots = SLOW_ROBOTS.into());
    assert_eq!(e.dl.read_listing(&e.site.url("/list")).unwrap().len(), 5);
    crawl_delay_kept(&e.site, &[], 2, SCALED_FLOOR);
}

#[test]
fn builtins_validate() {
    let e = assigned(Family::Listing, None, false);
    let view = e.dl.sites();
    assert!(view.errors.is_empty(), "{:?}", view.errors);
    for id in [
        "wordpress",
        "wordpress-html",
        "lychee",
        "piwigo",
        "iiif",
        "omeka-s",
        "listing",
    ] {
        assert!(view.defs.iter().any(|d| d.id == id), "{id} missing");
    }
}

/// A plain server (its pages set by the test) holding the IIIF and Omeka S pictures, nothing assigned.
fn plain_site() -> E {
    let mut e = engine(Family::Piwigo, |_| {});
    e.site = e.rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    e.site.set(|k| {
        for i in 0..4 {
            let ext = ["jpeg", "png", "webp"][i % 3];
            for size in ["max", "full"] {
                k.redirects.insert(
                    format!("/iiif/p{i}/full/{size}/0/default.jpg"),
                    format!("/p/iiif-{i}-800-0.{ext}"),
                );
            }
            k.redirects
                .insert(format!("/files/original/o{i}.jpg"), format!("/p/omeka-{i}-800-0.{ext}"));
        }
    });
    e
}

/// A IIIF manifest of either version is found by itself, named by its label, and read in order at full size; a reduced
/// copy or a bare image service is never taken for it.
#[test]
fn iiif_manifests_download() {
    let v3 = |id: String| json!({ "type": "Canvas", "items": [{ "items": [{ "type": "Annotation", "body": { "id": id, "type": "Image" } }] }] });
    let v2 = |id: String| json!({ "images": [{ "resource": { "@id": id } }] });
    let e = plain_site();
    let at = |p: &str| e.site.url(p);
    let three = json!({
        "type": "Manifest", "label": { "en": ["A small book"] },
        "items": [
            v3(at("/iiif/p0/full/max/0/default.jpg")),
            v3(at("/iiif/p1/full/max/0/default.jpg")),
            v3(at("/iiif/p2/full/843,/0/default.jpg")),
            v3(at("/iiif/p3")),
        ],
    });
    let two = json!({
        "@type": "sc:Manifest", "label": "An older book",
        "sequences": [{ "canvases": [
            v2(at("/iiif/p2/full/full/0/default.jpg")), v2(at("/iiif/p3/full/full/0/default.jpg")),
        ] }],
    });
    e.site.set(|k| {
        k.pages.insert("/works/7/manifest.json".into(), three.to_string());
        k.pages.insert("/manifests/8".into(), two.to_string());
    });
    let job = e.download("/works/7/manifest.json");
    assert_eq!(job.definition.as_deref(), Some("iiif"), "{job:?}");
    assert_eq!(job.name.as_deref(), Some("a-small-book"), "{job:?}");
    assert_eq!(saved(&job), 2, "{job:?}");
    assert_eq!(failed(&job), [Some(GUESTS.to_string()), Some(GUESTS.to_string())]);
    assert_eq!(
        e.hits("/iiif/p2"),
        Vec::<String>::new(),
        "the reduced copy is never asked for"
    );
    let job = e.download("/manifests/8");
    assert_eq!(
        (job.name.as_deref(), saved(&job)),
        (Some("an-older-book"), 2),
        "{job:?}"
    );
}

/// An Omeka S item, in a folder of its site, is found by itself and its originals saved, page by page.
#[test]
fn omeka_s_item_downloads() {
    let e = plain_site();
    let media = |i: u32| {
        json!({
            "o:id": i, "o:title": null, "o:original_url": e.site.url(&format!("/files/original/o{i}.jpg")),
            "o:thumbnail_urls": { "medium": e.site.url(&format!("/files/medium/o{i}.jpg")) },
        })
    };
    let page = |n: u32| format!("/omeka/api/media?item_id=12&page={n}");
    e.site.set(|k| {
        k.pages.insert(
            "/omeka/api/items/12".into(),
            json!({ "o:id": 12, "o:title": "Harbour views" }).to_string(),
        );
        k.pages.insert(page(1), json!([media(0), media(1)]).to_string());
        k.pages.insert(page(2), json!([media(2)]).to_string());
        k.pages.insert(page(3), "[]".into());
    });
    let job = e.download("/omeka/s/main/item/12");
    assert_eq!(job.definition.as_deref(), Some("omeka-s"), "{job:?}");
    assert_eq!(
        (job.name.as_deref(), saved(&job)),
        (Some("harbour-views"), 3),
        "{job:?}"
    );
    assert_eq!(e.hits("/files/medium/"), Vec::<String>::new());
}
