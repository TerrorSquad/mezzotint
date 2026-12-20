//! Hidden and safe galleries (ADR 0019): every listing the window reads leaves out what `Shown` says is out of sight
//! (one table, a row per path), every listing function is classified as filtered or engine-only, the engine still
//! sees hidden galleries, and the marks' file is pinned, sealed with a key and undone exactly.
#![allow(clippy::unwrap_used)]
use crate::common;

use image::codecs::png::PngEncoder;
use image::{DynamicImage, Rgb, RgbImage};
use mezzotint_core::download::Stop;
use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::labels::Rated;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::{LookSearch, Progress};
use mezzotint_core::paths::LibraryError;
use mezzotint_core::query::parse;
use mezzotint_core::query_sql::PictureScope;
use mezzotint_core::sealed::{is_sealed, seal};
use mezzotint_core::shown::{Marks, Shown};
use mezzotint_core::smart::{Match, Place, SmartFolder};
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const NOW: u64 = 1_800_000_000_000;
/// The same picture in every gallery.
const X: &str = "aaaaaaaaaaaa.png";
/// Hidden, hidden and safe, safe, safe, plain.
const LIVE: [&str; 5] = ["hid", "both", "safe", "safe2", "plain"];
const GONE: &str = "-gone";

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

fn now() -> jiff::ZonedDateTime {
    jiff::ZonedDateTime::now()
}

fn png(img: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    DynamicImage::ImageRgb8(img.clone())
        .write_with_encoder(PngEncoder::new(&mut out))
        .unwrap();
    out
}

/// Red, brighter to the right: red to a colour search, never a flat dHash.
fn red() -> Vec<u8> {
    png(&RgbImage::from_fn(32, 32, |x, _| {
        Rgb([150 + u8::try_from(x * 3).unwrap(), 0, 0])
    }))
}

/// Blue and green bands, `seed` placing them.
fn other(seed: u32) -> Vec<u8> {
    png(&RgbImage::from_fn(32, 32, |x, y| {
        if (x / (seed + 2) + y).is_multiple_of(2) {
            Rgb([0, 0, 200])
        } else {
            Rgb([0, 180, 0])
        }
    }))
}

fn unique(i: usize, n: usize) -> String {
    format!("{:012x}.png", n * 0x100 + i)
}

fn gallery(data: &Path, k: Option<&str>, name: &str, i: usize) {
    let dir = data.join("images").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let k = key(k);
    let site = name.trim_end_matches(GONE);
    let meta = json!({"title": format!("Title {name}"), "sources": [{"url": format!("https://{site}.org/g/{i}")}],
        "files": [{"file": X, "src": format!("https://{site}.org/x.png")}]});
    write_stored(&dir.join("gallery.json"), meta.to_string().as_bytes(), k.as_ref()).unwrap();
    write_stored(&dir.join(X), &red(), k.as_ref()).unwrap();
    write_stored(&dir.join(unique(i, 1)), &other(u32::try_from(i).unwrap()), k.as_ref()).unwrap();
    write_stored(&dir.join(unique(i, 2)), &other(9), k.as_ref()).unwrap();
    let starred = json!([unique(i, 1)]).to_string();
    write_stored(&dir.join("starred.json"), starred.as_bytes(), k.as_ref()).unwrap();
    let tags = json!(["cats", format!("tag-{site}")]).to_string();
    write_stored(&dir.join("tags.json"), tags.as_bytes(), k.as_ref()).unwrap();
    let ptags = json!({unique(i, 1): [format!("ptag-{site}")]}).to_string();
    write_stored(&dir.join("picture-tags.json"), ptags.as_bytes(), k.as_ref()).unwrap();
}

/// Each name's marks: `hid` hidden, `both` hidden and safe, `safe` and `safe2` safe, `plain` neither; every one
/// starred, so Starred's galleries list what the view does.
fn marks(lib: &OpenLibrary, suffix: &str) {
    let n = |g: &str| format!("{g}{suffix}");
    lib.apply(&Edit::GalleryStars(LIVE.iter().map(|g| (n(g), true)).collect()), NOW)
        .unwrap();
    lib.apply(&Edit::Hide(vec![(n("hid"), true), (n("both"), true)]), NOW)
        .unwrap();
    lib.apply(
        &Edit::Safe(vec![(n("both"), true), (n("safe"), true), (n("safe2"), true)]),
        NOW,
    )
    .unwrap();
}

/// The five galleries, each also once in the Trash (`<name>-gone`, marked the same), one picture of each set aside,
/// the looks indexed. Opened at `Shown::default()`.
fn library(k: Option<&str>) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    if let Some(k) = key(k) {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    for (i, name) in LIVE.iter().enumerate() {
        gallery(&data, k, name, i);
        gallery(&data, k, &format!("{name}{GONE}"), i + 10);
    }
    let lib = OpenLibrary::open(data.clone(), &|_| None, key(k)).unwrap();
    lib.sync().unwrap();
    marks(&lib, "");
    marks(&lib, GONE);
    let gone: Vec<String> = LIVE.iter().map(|g| format!("{g}{GONE}")).collect();
    lib.apply(&Edit::TrashGalleries(gone), NOW).unwrap();
    let aside: Vec<(String, String)> = LIVE
        .iter()
        .enumerate()
        .map(|(i, g)| ((*g).to_string(), unique(i, 2)))
        .collect();
    lib.apply(&Edit::SetAside(aside), NOW).unwrap();
    lib.apply(
        &Edit::Ratings(
            LIVE.iter()
                .enumerate()
                .map(|(i, _)| (Rated::Picture(unique(i, 1)), 3))
                .collect(),
        ),
        NOW,
    )
    .unwrap();
    lib.sync().unwrap();
    let todo = lib.looks_todo(false).unwrap();
    lib.index_looks(&todo, None, &Progress::default()).unwrap();
    (d, data, lib)
}

const SHOWN: [Shown; 4] = [
    Shown {
        reveal: false,
        safe_only: false,
    },
    Shown {
        reveal: true,
        safe_only: false,
    },
    Shown {
        reveal: false,
        safe_only: true,
    },
    Shown {
        reveal: true,
        safe_only: true,
    },
];

/// The galleries the window may list under `s`.
fn expected(s: Shown) -> BTreeSet<String> {
    let names: &[&str] = match (s.reveal, s.safe_only) {
        (_, true) => &["safe", "safe2"],
        (true, false) => &LIVE,
        (false, false) => &["safe", "safe2", "plain"],
    };
    names.iter().map(ToString::to_string).collect()
}

type Names = BTreeSet<String>;

/// One listing path: its function's name, the galleries it lists, and names it never lists whatever `Shown` says
/// (More like this leaves out the picture asked about).
struct Row {
    name: &'static str,
    list: Box<dyn Fn(&OpenLibrary) -> Names>,
    never: &'static [&'static str],
}

fn row(name: &'static str, list: impl Fn(&OpenLibrary) -> Names + 'static) -> Row {
    Row {
        name,
        list: Box::new(list),
        never: &[],
    }
}

fn of<'a>(names: impl IntoIterator<Item = &'a String>) -> Names {
    names.into_iter().cloned().collect()
}

/// Which of the live galleries `f` lists (a non-empty answer).
fn live_where(f: impl Fn(&str) -> bool) -> Names {
    LIVE.iter().filter(|g| f(g)).map(ToString::to_string).collect()
}

fn smart(q: &str, matches: Match) -> SmartFolder {
    SmartFolder {
        id: "smart001".into(),
        name: "S".into(),
        matches,
        query: q.into(),
        place: Place::Galleries,
    }
}

/// Every listing the window reads, one row each.
#[allow(clippy::too_many_lines)]
fn rows() -> Vec<Row> {
    let all: Vec<String> = LIVE.iter().map(ToString::to_string).collect();
    vec![
        row("galleries", |l| {
            l.galleries().unwrap().iter().map(|g| g.name.clone()).collect()
        }),
        row("galleries_matching", |l| {
            l.galleries_matching(&parse("").unwrap(), &now())
                .unwrap()
                .into_iter()
                .collect()
        }),
        row("galleries_matching", |l| {
            l.galleries_matching(&parse("tag:cats").unwrap(), &now())
                .unwrap()
                .into_iter()
                .collect()
        }),
        row("smart_galleries", |l| {
            l.smart_galleries(&smart("tag:cats", Match::All), &now())
                .unwrap()
                .into_iter()
                .collect()
        }),
        row("smart_galleries", |l| {
            l.smart_galleries(&smart("tag:cats tag:nothing", Match::Any), &now())
                .unwrap()
                .into_iter()
                .collect()
        }),
        row("pictures", |l| {
            live_where(|g| match l.pictures(g) {
                Ok(v) => !v.is_empty(),
                Err(LibraryError::OutOfSight) => false,
                Err(e) => panic!("{e}"),
            })
        }),
        row("starred", |l| {
            l.starred().unwrap().iter().map(|(g, _)| g.clone()).collect()
        }),
        row("starred_galleries", |l| {
            l.starred_galleries().unwrap().iter().map(|g| g.name.clone()).collect()
        }),
        row("play", |l| {
            l.play(None).unwrap().iter().map(|(g, _)| g.clone()).collect()
        }),
        row("play", move |l| {
            l.play(Some(&all)).unwrap().iter().map(|(g, _)| g.clone()).collect()
        }),
        row("pictures_matching", |l| {
            let q = parse("").unwrap();
            of(l.pictures_matching(&PictureScope::Library, &q, &now())
                .unwrap()
                .iter()
                .map(|(g, _)| g))
        }),
        row("pictures_matching", |l| {
            let q = parse("type:png").unwrap();
            of(l.pictures_matching(&PictureScope::Starred, &q, &now())
                .unwrap()
                .iter()
                .map(|(g, _)| g))
        }),
        row("pictures_matching", |l| {
            live_where(|g| {
                let scope = PictureScope::Gallery(g.to_string());
                !l.pictures_matching(&scope, &parse("").unwrap(), &now())
                    .unwrap()
                    .is_empty()
            })
        }),
        row("sites", |l| {
            l.sites()
                .unwrap()
                .iter()
                .map(|(s, _)| s.trim_end_matches(".org").to_string())
                .collect()
        }),
        row("all_tags", |l| {
            let tags = l.all_tags().unwrap();
            assert!(
                tags.iter().all(|(t, n)| t != "cats" || *n == (tags.len() - 1) / 2),
                "counts too: {tags:?}"
            );
            tags.iter()
                .filter(|(t, _)| t != "cats")
                .map(|(t, _)| t.trim_start_matches('p').trim_start_matches("tag-").to_string())
                .collect()
        }),
        row("tagged_pictures", |l| {
            of(l.tagged_pictures(None).unwrap().keys().map(|(g, _)| g))
        }),
        row("statistics", |l| {
            let s = l.statistics(&Stop::new()).unwrap().unwrap();
            let names: Names = s.largest.iter().map(|(g, _, _)| g.clone()).collect();
            let n = names.len();
            assert_eq!(
                (s.galleries, s.pictures, s.rated, s.unseen),
                (n, 2 * n, n, n),
                "counts too"
            );
            let sites: Names = s
                .sources
                .iter()
                .filter_map(|s| Some(s.site.as_ref()?.trim_end_matches(".org").to_string()))
                .collect();
            assert_eq!(sites, names, "sites too");
            assert_eq!(s.by_type, vec![("png".to_string(), 2 * n)], "types too");
            assert_eq!(s.by_month.iter().map(|m| m.1).sum::<usize>(), 2 * n, "months too");
            names
        }),
        row("search_looks", |l| {
            let q = LookSearch::Colour([255, 0, 0]);
            of(l.search_looks(&q, None, None, &Stop::new())
                .unwrap()
                .iter()
                .map(|h| &h.gallery))
        }),
        Row {
            name: "search_looks",
            list: Box::new(|l| {
                let q = LookSearch::LikeThis("safe".into(), X.into());
                of(l.search_looks(&q, None, None, &Stop::new())
                    .unwrap()
                    .iter()
                    .map(|h| &h.gallery))
            }),
            never: &["safe"],
        },
        row("duplicate_pairs", |l| {
            let pairs = l.duplicate_pairs(&Stop::new()).unwrap().unwrap();
            pairs.iter().flat_map(|p| [p.a.0.clone(), p.b.0.clone()]).collect()
        }),
        row("settled_pairs", |l| {
            // every two galleries' own pictures settled, the hidden ones' too: only the shown ones are listed
            let own: Vec<_> = LIVE
                .iter()
                .enumerate()
                .map(|(i, g)| ((*g).to_string(), unique(i, 1)))
                .collect();
            let every: Vec<_> = (0..own.len())
                .flat_map(|i| (0..i).map(move |j| (j, i)))
                .map(|(j, i)| (own[j].clone(), own[i].clone()))
                .collect();
            l.set_not_same(&every, true).unwrap();
            let (pairs, _) = l.settled_pairs(100, &Stop::new()).unwrap().unwrap();
            l.set_not_same(&every, false).unwrap();
            pairs.iter().flat_map(|(p, _)| [p.a.0.clone(), p.b.0.clone()]).collect()
        }),
        row("trash", |l| {
            let t = l.trash().unwrap();
            let mut names: Names = t
                .galleries
                .iter()
                .map(|g| g.name.trim_end_matches(GONE).to_string())
                .collect();
            let pictures: Names = t.pictures.iter().map(|p| p.gallery.clone()).collect();
            assert_eq!(names, pictures, "galleries and pictures alike");
            names.append(&mut pictures.clone());
            names
        }),
        row("out_of_sight", |l| {
            let out = l.out_of_sight().unwrap();
            live_where(|g| !out.contains(g))
        }),
        row("in_sight", |l| live_where(|g| l.in_sight(g).unwrap())),
        row("surprise_candidates", |l| {
            l.surprise_candidates().unwrap().into_iter().map(|(g, _)| g).collect()
        }),
    ]
}

#[test]
fn every_path_hides() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = library(k);
        assert_eq!(lib.shown(), Shown::default(), "an open starts at the usual view");
        for s in SHOWN {
            lib.set_shown(s);
            assert_eq!(lib.shown(), s);
            for r in rows() {
                let want: Names = expected(s)
                    .into_iter()
                    .filter(|g| !r.never.contains(&g.as_str()))
                    .collect();
                assert_eq!((r.list)(&lib), want, "{} under {s:?}, keyed {}", r.name, k.is_some());
            }
        }
    }
}

#[test]
fn out_of_sight_gallery_not_found() {
    let (_d, _data, lib) = library(None);
    let e = lib.pictures("hid").unwrap_err();
    assert!(matches!(e, LibraryError::OutOfSight), "{e}");
    assert!(!format!("{e} {e:?}").contains("hid"), "the error names nothing");
    lib.set_shown(SHOWN[1]);
    assert_eq!(lib.pictures("hid").unwrap().len(), 2);
    lib.set_shown(SHOWN[2]);
    assert!(matches!(lib.pictures("plain"), Err(LibraryError::OutOfSight)));
}

#[test]
fn engine_sees_hidden() {
    let (_d, _data, lib) = library(None);
    for s in [Shown::default(), SHOWN[2]] {
        lib.set_shown(s);
        assert_eq!(
            lib.picture_from("https://hid.org/x.png", "plain").unwrap(),
            Some(("hid".to_string(), X.to_string()))
        );
        assert_eq!(
            lib.gallery_with_source("https://hid.org/g/0").unwrap(),
            Some("hid".to_string())
        );
        let every: Names = lib.every_gallery().unwrap().iter().map(|g| g.name.clone()).collect();
        assert_eq!(every, LIVE.iter().map(ToString::to_string).collect());
    }
}

/// The source files a test reads to find listing functions: every file that adds to `OpenLibrary`, `Index` or a
/// backup's reading, and the one-shot gallery readers, so a new path anywhere there must pick a side.
fn sources() -> Vec<String> {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    let mut dirs = vec![src.clone()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let rel = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
                if ["impl OpenLibrary", "impl Index", "impl Backup"]
                    .iter()
                    .any(|i| text.contains(i))
                    || rel == "gallery.rs"
                {
                    out.push(rel);
                }
            }
        }
    }
    out.sort();
    out
}
/// Return types that carry gallery or picture names.
const NAMES_IN: [&str; 14] = [
    "Collection",
    "Damaged",
    "BackedUpGallery",
    "String",
    "str",
    "GallerySummary",
    "Picture",
    "PictureSize",
    "TrashList",
    "Stats",
    "LookHit",
    "Pair",
    "Vectors",
    "Batch",
];
/// Listing functions the window reads, each with the row of `every_path_hides` that holds it (an index function is
/// held through the library function that calls it).
const FILTERED: &[(&str, &str)] = &[
    ("library.rs:galleries", "galleries"),
    ("library.rs:pictures", "pictures"),
    ("library.rs:starred", "starred"),
    ("library.rs:starred_galleries", "starred_galleries"),
    ("library.rs:play", "play"),
    ("library.rs:galleries_matching", "galleries_matching"),
    ("library.rs:pictures_matching", "pictures_matching"),
    ("library.rs:sites", "sites"),
    ("index.rs:galleries", "galleries"),
    ("index.rs:starred", "starred"),
    ("index.rs:galleries_where", "galleries_matching"),
    ("index.rs:pictures_where", "pictures_matching"),
    ("index.rs:sites", "sites"),
    ("index.rs:tags", "all_tags"),
    ("index.rs:tagged_pictures", "tagged_pictures"),
    ("organise.rs:all_tags", "all_tags"),
    ("organise.rs:tagged_pictures", "tagged_pictures"),
    ("stats.rs:statistics", "statistics"),
    ("looks/mod.rs:search_looks", "search_looks"),
    ("looks/duplicates.rs:duplicate_pairs", "duplicate_pairs"),
    ("looks/duplicates.rs:duplicate_pairs_capped", "duplicate_pairs"),
    ("looks/duplicates.rs:settled_pairs", "settled_pairs"),
    // Reads `near_files` like the pair list, so the pair list's row holds it.
    ("looks/duplicates.rs:bigger_batch_all", "duplicate_pairs"),
    ("smart.rs:smart_galleries", "smart_galleries"),
    ("trash.rs:trash", "trash"),
    ("shown.rs:out_of_sight", "out_of_sight"),
    ("index.rs:out_of_sight", "out_of_sight"),
    ("surprise.rs:surprise_candidates", "surprise_candidates"),
];
/// The engine's and the editors' lookups: they see every gallery, hidden or not (a download into a hidden gallery
/// and the dedupe against it work as before; an edit acts on the names it was given).
const ENGINE_ONLY: &[&str] = &[
    "library.rs:every_gallery",
    "library.rs:picture_from",
    "library.rs:gallery_with_source",
    "index.rs:stamp",
    "index.rs:pictures",
    "index.rs:picture_from",
    "index.rs:all_pictures",
    "index.rs:hashes",
    "looks/mod.rs:looks_todo",
    // the galleries whose faces are blurred and the pictures a face pass looks at: never drawn as a list
    "looks/face_blur.rs:face_blurred",
    "looks/face_blur.rs:face_todo",
    "looks/mod.rs:load_vectors",
    "trash.rs:parse_trash_dir",
    "trash.rs:set_aside",
    "trash.rs:set_aside_moved",
    "trash.rs:restore",
    "trash.rs:restore_moved",
    "trash.rs:move_many",
    "trash.rs:trash_gallery",
    "trash.rs:restore_gallery",
    // Repair's by-gallery lookup of what the purge took, never drawn as a list
    "trash.rs:purged",
    "organise.rs:picture_tags",
    "organise.rs:order_with",
    "organise.rs:order_moving",
    "organise.rs:move_within",
    "organise.rs:read_strings",
    "organise.rs:strings",
    "edits.rs:by_gallery",
    "gallery.rs:gallery_names",
    "gallery.rs:scan",
    "gallery.rs:write_stars",
    "verify.rs:items",
    // a backup's own check: the window shows only how many files are damaged
    "backup.rs:check",
    // a plugin's new pictures and galleries (ADR 0023): the names written, which go into the edit's undo
    "import.rs:add_pictures",
    "import.rs:import_bytes",
];
/// By-name lookups: maps the window asks about a name it already shows (a card's marks, a rating, seen), never
/// iterated into a drawn list; and the one-shot readers outside an open library, which the window never calls.
const LOOKUP: &[&str] = &[
    "shown.rs:gallery_marks",
    "labels.rs:gallery_entries",
    "labels.rs:gallery_labels",
    "labels.rs:picture_ratings",
    "seen.rs:seen",
    "gallery.rs:read_gallery",
    "gallery.rs:list_galleries",
    // one named gallery's chosen cover, asked only about a gallery a filtered grid already shows (Rotate covers)
    "library.rs:pinned_cover",
    // a backup's own hide marks: names the Restore list leaves out, never drawn
    "backup.rs:hidden_galleries",
    "labels.rs:hidden_in",
    // the galleries ever seen, a membership set behind `surprise_candidates`, never drawn
    "index.rs:seen_galleries",
    // each gallery's place, asked about the gallery a grid or Continue where I was opens
    "places.rs:places",
    // each gallery's own view (ADR 0021), asked only about the gallery a grid opens, never drawn
    "views.rs:gallery_views",
];
/// Lists the window draws only after filtering them itself by `in_sight` (held by the app's
/// `hidden_nowhere_on_screen`), or reads only through a filtered list.
const WINDOW_FILTERS: &[(&str, &str)] = &[
    ("backup.rs:galleries", "the Restore list keeps what is in sight"),
    (
        "verify.rs:verify",
        "Verify's list says Hidden gallery for one out of sight",
    ),
    (
        "collections.rs:collections",
        "the source of Edit::Collections; a collection's galleries show through the filtered grid",
    ),
    (
        "collage/mod.rs:read_recipe",
        "a collage's source is named only when the filtered `galleries()` lists it, else \"Made from a hidden \
         gallery\" (`collage_view::made_from`, `hidden_source_banner_says_hidden`); the rebuild file reads it too",
    ),
];
/// A plugin's listings (ADR 0023) and a rule's matches (ADR 0025, the same view): filtered like the window's, but
/// never revealed (`plugin_listings_never_reveal`, rules' `hidden_gallery_never_matched`).
const PLUGINS: &[&str] = &[
    "shown.rs:plugin_galleries",
    "shown.rs:plugin_pictures",
    "rules/mod.rs:rule_matches",
];
/// Functions returning text that is no gallery or picture name (tags, notes, ids, SQL).
const NOT_NAMES: &[&str] = &[
    "index.rs:search_text",
    "index.rs:sight",
    "index.rs:sight_and",
    "organise.rs:read_object",
    "smart.rs:new_id",
    "organise.rs:clean_tag",
    "organise.rs:clean_tags",
    "organise.rs:split_tags",
    "organise.rs:clean_title",
    "organise.rs:clean_note",
    "organise.rs:read_note_raw",
    "backup.rs:earlier_library_ids",
    "backup.rs:library_id_made",
    "backup.rs:read_library_id",
    "collections.rs:new_collection_id",
    "gallery.rs:size_label",
    "gallery.rs:shown_title",
    "gallery.rs:title_from_url",
    // a view mode's label
    "places.rs:label",
    // a MIME type from a picture's header
    "import.rs:picture_mime",
    // a MIME type from a file name's extension (M48)
    "import.rs:mime_of",
    // the title a planned import will give its new gallery, from the picked folder or its gallery.xmp (M48)
    "import.rs:title_to_make",
    // a new, empty folder the caller just made (import, rebuild)
    "import.rs:new_folder",
    // a pure pick over names `surprise_candidates` already filtered
    "surprise.rs:pick",
];

/// `file:name` of each `pub` or `pub(crate)` function outside tests whose return type names a type in `NAMES_IN`.
fn returning_names() -> BTreeSet<String> {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = BTreeSet::new();
    for file in sources() {
        let text = std::fs::read_to_string(src.join(&file)).unwrap();
        let text = text.split("\nmod tests {").next().unwrap();
        for (at, _) in text.match_indices("fn ") {
            let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let head = text[line_start..at].trim();
            if !(head.starts_with("pub ") || head.starts_with("pub(crate) ") || head == "pub" || head == "pub(crate)") {
                continue;
            }
            let rest = &text[at + 3..];
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            let sig = &rest[..rest.find('{').unwrap_or(rest.len())];
            // the last arrow: one in a parameter (`impl Fn(&str) -> T`) isn't the return type
            let Some(returns) = sig.rsplit_once("->").map(|(_, r)| r) else {
                continue;
            };
            let words: BTreeSet<&str> = returns.split(|c: char| !(c.is_alphanumeric() || c == '_')).collect();
            if NAMES_IN.iter().any(|t| words.contains(t)) {
                out.insert(format!("{file}:{name}"));
            }
        }
    }
    out
}

#[test]
fn every_listing_classified() {
    let found = returning_names();
    let filtered: BTreeSet<String> = FILTERED.iter().map(|(f, _)| (*f).to_string()).collect();
    let engine: BTreeSet<String> = ENGINE_ONLY.iter().map(ToString::to_string).collect();
    let not_names: BTreeSet<String> = NOT_NAMES.iter().map(ToString::to_string).collect();
    let lookup: BTreeSet<String> = LOOKUP.iter().map(ToString::to_string).collect();
    let window: BTreeSet<String> = WINDOW_FILTERS.iter().map(|(f, _)| (*f).to_string()).collect();
    let plugins: BTreeSet<String> = PLUGINS.iter().map(ToString::to_string).collect();
    let sides = [&filtered, &engine, &not_names, &lookup, &window, &plugins];
    let classified: BTreeSet<String> = sides.iter().flat_map(|s| s.iter().cloned()).collect();
    assert_eq!(
        classified.len(),
        sides.iter().map(|s| s.len()).sum::<usize>(),
        "one side each"
    );
    let unclassified: Vec<&String> = found.difference(&classified).collect();
    assert!(
        unclassified.is_empty(),
        "pick a side (FILTERED, ENGINE_ONLY, LOOKUP, WINDOW_FILTERS, PLUGINS or NOT_NAMES): {unclassified:?}"
    );
    let stale: Vec<&String> = classified.difference(&found).collect();
    assert!(stale.is_empty(), "no longer there: {stale:?}");
    assert!(filtered.is_disjoint(&engine), "one side each");
    let held: BTreeSet<&str> = rows().iter().map(|r| r.name).collect();
    for (f, r) in FILTERED {
        assert!(held.contains(r), "{f}: no row {r} in every_path_hides");
    }
}

/// A plugin lists what the usual view (or Safe mode) lists, whatever the window reveals.
#[test]
fn plugin_listings_never_reveal() {
    let (_d, _data, lib) = library(None);
    for s in SHOWN {
        lib.set_shown(s);
        let want = expected(Shown {
            reveal: false,
            safe_only: s.safe_only,
        });
        let listed: Names = lib
            .plugin_galleries(None, &now())
            .unwrap()
            .into_iter()
            .map(|g| g.name)
            .collect();
        assert_eq!(listed, want, "plugin_galleries under {s:?}");
        let matching: Names = lib
            .plugin_galleries(Some(&parse("tag:cats").unwrap()), &now())
            .unwrap()
            .into_iter()
            .map(|g| g.name)
            .collect();
        assert_eq!(matching, want, "plugin_galleries with a query under {s:?}");
        let pictures = live_where(|g| match lib.plugin_pictures(g) {
            Ok(v) => !v.is_empty(),
            Err(LibraryError::OutOfSight) => false,
            Err(e) => panic!("{e}"),
        });
        assert_eq!(pictures, want, "plugin_pictures under {s:?}");
        for g in LIVE {
            assert_eq!(lib.plugin_in_sight(g).unwrap(), want.contains(g), "{g} under {s:?}");
        }
    }
}

fn own(lib: &OpenLibrary, name: &str) -> Vec<u8> {
    std::fs::read(lib.paths().own_dir.join(name)).unwrap()
}

/// A small library for the marks' file: the plain fixture.
fn fixture(k: Option<&str>) -> (tempfile::TempDir, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if k.is_some() { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data, &|_| None, key(k)).unwrap();
    lib.sync().unwrap();
    (d, lib)
}

#[test]
fn marks_format() {
    let (_d, lib) = fixture(None);
    lib.apply(&Edit::Ratings(vec![(Rated::Gallery("alpha".into()), 4)]), NOW)
        .unwrap();
    lib.apply(&Edit::Hide(vec![("alpha".into(), true), ("beta".into(), true)]), NOW)
        .unwrap();
    lib.apply(&Edit::Safe(vec![("gamma".into(), true), ("beta".into(), true)]), NOW)
        .unwrap();
    // an unhidden gallery's entry drops the key; one left empty drops itself
    lib.apply(&Edit::Hide(vec![("beta".into(), false)]), NOW).unwrap();
    lib.apply(&Edit::Safe(vec![("gamma".into(), false)]), NOW).unwrap();
    insta::assert_snapshot!(String::from_utf8(own(&lib, "labels.json")).unwrap());
    let m = lib.gallery_marks().unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!(
        m["alpha"],
        Marks {
            hide: true,
            safe: false,
            star: false,
        }
    );
    assert_eq!(
        m["beta"],
        Marks {
            hide: false,
            safe: true,
            star: false,
        }
    );
}

#[test]
fn marks_keyed_roundtrip() {
    let (_d, lib) = fixture(Some(K1));
    let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    let (a, b) = (names[0].clone(), names[1].clone());
    lib.apply(&Edit::Hide(vec![(a.clone(), true)]), NOW).unwrap();
    lib.apply(&Edit::Safe(vec![(b.clone(), true)]), NOW).unwrap();
    let raw = own(&lib, "labels.json");
    assert!(is_sealed(&raw), "sealed");
    for plain in [a.as_bytes(), b.as_bytes(), b"hide", b"safe"] {
        assert!(!raw.windows(plain.len()).any(|w| w == plain), "nothing plain");
    }
    let m = lib.gallery_marks().unwrap();
    assert_eq!(
        (m[&a], m[&b]),
        (
            Marks {
                hide: true,
                safe: false,
                star: false,
            },
            Marks {
                hide: false,
                safe: true,
                star: false,
            }
        )
    );
    let listed: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    assert!(!listed.contains(&a) && listed.contains(&b));
    // the marks reach a new open (the cache is filled from the sealed file)
    let data = lib.paths().data_dir.clone();
    drop(lib);
    let lib = OpenLibrary::open(data, &|_| None, key(Some(K1))).unwrap();
    lib.set_shown(SHOWN[2]);
    let listed: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    assert_eq!(listed, vec![b]);
}

/// A gallery's star: `labels.json` `star` (sealed with a key), `starred:yes` and Starred's galleries list it, a new
/// open keeps it, and its undo takes it off.
#[test]
fn gallery_star_roundtrip() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        let a = names[0].clone();
        let undo = lib
            .apply(&Edit::GalleryStars(vec![(a.clone(), true)]), NOW)
            .unwrap()
            .undo;
        assert_eq!(undo, Edit::GalleryStars(vec![(a.clone(), false)]));
        let raw = own(&lib, "labels.json");
        if k.is_some() {
            assert!(is_sealed(&raw), "sealed");
            assert!(!raw.windows(4).any(|w| w == b"star"), "nothing plain");
        } else {
            let v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(v["galleries"][&a]["star"], json!(true));
        }
        assert!(lib.gallery_marks().unwrap()[&a].star);
        let starred = |lib: &OpenLibrary| -> Vec<String> {
            lib.starred_galleries().unwrap().into_iter().map(|g| g.name).collect()
        };
        assert_eq!(starred(&lib), vec![a.clone()]);
        let matched = lib.galleries_matching(&parse("starred:yes").unwrap(), &now()).unwrap();
        assert_eq!(matched, [a.clone()].into_iter().collect());
        let others = lib.galleries_matching(&parse("-starred:yes").unwrap(), &now()).unwrap();
        assert_eq!(others.len(), names.len() - 1);
        assert!(!others.contains(&a));
        // a new open fills the cache from the file
        let data = lib.paths().data_dir.clone();
        drop(lib);
        let lib = OpenLibrary::open(data, &|_| None, key(k)).unwrap();
        assert_eq!(starred(&lib), vec![a.clone()]);
        lib.apply(&undo, NOW).unwrap();
        assert_eq!(starred(&lib), Vec::<String>::new());
        assert!(!lib.gallery_marks().unwrap().get(&a).is_some_and(|m| m.star));
        if k.is_none() {
            let v: serde_json::Value = serde_json::from_slice(&own(&lib, "labels.json")).unwrap();
            assert!(v["galleries"].get(&a).is_none(), "an entry left empty drops itself");
        }
    }
}

#[test]
fn marks_undo_roundtrip() {
    let (_d, lib) = fixture(None);
    lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), NOW).unwrap();
    let before = own(&lib, "labels.json");
    let listed = |lib: &OpenLibrary| -> Vec<String> { lib.galleries().unwrap().into_iter().map(|g| g.name).collect() };
    let shown_before = listed(&lib);
    for edit in [
        Edit::Hide(vec![
            ("beta".into(), true),
            ("alpha".into(), false),
            ("beta".into(), true),
        ]),
        Edit::Safe(vec![("gamma".into(), true), ("alpha".into(), true)]),
    ] {
        let a = lib.apply(&edit, NOW).unwrap();
        assert_ne!(own(&lib, "labels.json"), before);
        let redo = lib.apply(&a.undo, NOW).unwrap();
        assert_eq!(own(&lib, "labels.json"), before, "{edit:?} undone exactly");
        assert_eq!(listed(&lib), shown_before);
        let again = lib.apply(&redo.undo, NOW).unwrap();
        assert_eq!(again.done, a.done, "redo does it again");
        lib.apply(&again.undo, NOW).unwrap();
        assert_eq!(own(&lib, "labels.json"), before);
    }
    // already so: nothing done, nothing written
    let a = lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), NOW).unwrap();
    assert_eq!((a.done, a.skipped, a.undo), (0, 1, Edit::Hide(Vec::new())));
}

#[test]
fn marks_bad_names_refused() {
    let (_d, lib) = fixture(None);
    for e in [
        Edit::Hide(vec![("../x".into(), true)]),
        Edit::Safe(vec![("A".into(), true)]),
    ] {
        assert!(matches!(lib.apply(&e, NOW), Err(LibraryError::BadName(_))));
    }
    assert!(!lib.paths().own_dir.join("labels.json").exists(), "nothing written");
}

#[test]
fn restored_under_new_name_keeps_marks() {
    let (_d, lib) = fixture(None);
    lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), NOW).unwrap();
    lib.apply(&Edit::Safe(vec![("alpha".into(), true)]), NOW).unwrap();
    let trashed = lib.apply(&Edit::TrashGalleries(vec!["alpha".into()]), NOW).unwrap();
    // a new gallery takes the name meanwhile
    std::fs::create_dir(lib.paths().images_dir.join("alpha")).unwrap();
    let restored = lib.apply(&trashed.undo, NOW).unwrap();
    let Edit::TrashGalleries(names) = restored.undo else {
        panic!()
    };
    assert_ne!(names[0], "alpha");
    let marks = lib.gallery_marks().unwrap();
    assert_eq!(
        marks[&names[0]],
        Marks {
            hide: true,
            safe: true,
            star: false
        },
        "still hidden, still safe"
    );
    // the gallery that took the name keeps `hide` (fails closed) but never the safe mark it may not own
    assert_eq!(
        marks["alpha"],
        Marks {
            hide: true,
            safe: false,
            star: false,
        }
    );
    lib.sync().unwrap();
    assert!(!lib.galleries().unwrap().iter().any(|g| g.name == names[0]));
}

/// A restore under a new name whose marks can't be carried (the marks file won't read or take the write) is
/// refused: the gallery stays in the Trash rather than come back unhidden, and the error names no gallery.
#[test]
fn restore_refused_when_marks_wont_carry() {
    let (_d, lib) = fixture(None);
    lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), NOW).unwrap();
    let trashed = lib.apply(&Edit::TrashGalleries(vec!["alpha".into()]), NOW).unwrap();
    std::fs::create_dir(lib.paths().images_dir.join("alpha")).unwrap();
    let labels = lib.paths().own_dir.join("labels.json");
    std::fs::remove_file(&labels).unwrap();
    std::fs::create_dir(&labels).unwrap();
    let e = lib.apply(&trashed.undo, NOW).unwrap_err();
    assert!(!format!("{e} {e:?}").contains("alpha"), "names no gallery: {e}");
    let trash = lib.paths().images_dir.join(".trash");
    let left: Vec<String> = std::fs::read_dir(&trash)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        left.iter().any(|n| n.ends_with("-alpha")),
        "still in the Trash: {left:?}"
    );
    let images: Vec<String> = std::fs::read_dir(&lib.paths().images_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("alpha"))
        .collect();
    assert_eq!(images, ["alpha"], "nothing came back under a new name");
}

/// Marks that can't be read fail closed (ADR 0019): a damaged `labels.json`, plain or sealed, lists nothing in the
/// usual view or in safe mode (never every gallery), says so, and a reveal still shows everything.
#[test]
fn damaged_marks_hide_everything() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        lib.apply(&Edit::Hide(vec![(names[0].clone(), true)]), NOW).unwrap();
        lib.apply(&Edit::Safe(vec![(names[1].clone(), true)]), NOW).unwrap();
        assert!(!lib.marks_unknown());
        let path = lib.paths().own_dir.join("labels.json");
        let mut raw = std::fs::read(&path).unwrap();
        if k.is_some() {
            let last = raw.len() - 1;
            raw[last] ^= 1;
        } else {
            raw.pop();
        }
        std::fs::write(&path, raw).unwrap();
        let data = lib.paths().data_dir.clone();
        drop(lib);
        let lib = OpenLibrary::open(data, &|_| None, key(k)).unwrap();
        lib.sync().unwrap();
        assert!(lib.marks_unknown(), "{k:?}: it says so");
        for s in [SHOWN[0], SHOWN[2]] {
            lib.set_shown(s);
            assert_eq!(
                lib.galleries().unwrap().len(),
                0,
                "{k:?} {s:?}: nothing, never everything"
            );
            assert!(!lib.in_sight(&names[0]).unwrap());
        }
        lib.set_shown(SHOWN[1]);
        assert_eq!(lib.galleries().unwrap().len(), names.len(), "a reveal shows them all");
        // a rating edit on the damaged file fails and changes nothing of that
        lib.set_shown(Shown::default());
        assert!(
            lib.apply(&Edit::Ratings(vec![(Rated::Gallery(names[2].clone()), 3)]), NOW)
                .is_err()
        );
        assert_eq!(lib.galleries().unwrap().len(), 0);
    }
}

/// A listing that started before `set_shown` (or a marks change) can tell it is stale by the generation.
#[test]
fn sight_generation_moves() {
    let (_d, lib) = fixture(None);
    let g = lib.sight_generation();
    lib.set_shown(SHOWN[1]);
    let g2 = lib.sight_generation();
    assert_ne!(g, g2);
    lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), NOW).unwrap();
    assert_ne!(lib.sight_generation(), g2, "a marks change too");
}
