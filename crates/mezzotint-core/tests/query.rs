//! Searches evaluated in the index, against a reference evaluator written here over `galleries()` / `pictures()`,
//! on the fixture libraries (plain and keyed) with generated galleries added.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::edits::Edit;
use mezzotint_core::gallery::{GallerySummary, Picture, is_video};
use mezzotint_core::key::Key;
use mezzotint_core::labels::{Colour, Rated};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::organise::clean_tag;
use mezzotint_core::ports::port_util::site_of;
use mezzotint_core::query::{Clause, Cmp, Query, Shape, Term, parse, shape_of};
use mezzotint_core::query_sql::PictureScope;
use mezzotint_core::seen::SeenWriter;
use mezzotint_core::smart::{Match, Place, SmartFolder};
use mezzotint_core::stored::write_stored;
use proptest::prelude::*;
use serde_json::json;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
/// 2026-11-30 12:00 at +01:00.
const NOW_S: i64 = 1_796_036_400;

fn now() -> jiff::ZonedDateTime {
    jiff::Timestamp::from_second(NOW_S)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::fixed(jiff::tz::offset(1)))
}

#[derive(Debug, Clone)]
struct Pic {
    /// Index into a small pool of names, so the same file shows up in several galleries.
    name: u8,
    ext: &'static str,
    dims: Option<(u32, u32)>,
    bytes: usize,
    starred: bool,
    hidden: bool,
    age_min: i64,
    tags: Vec<&'static str>,
}

#[derive(Debug, Clone)]
struct Gal {
    title: &'static str,
    tags: Vec<&'static str>,
    sources: Vec<&'static str>,
    scraped: Option<u8>,
    note: Option<&'static str>,
    pics: Vec<Pic>,
}

/// Writes `g` as gallery `name` in the library format, sealed with `key`.
fn write_gallery(data: &Path, key: Option<&Key>, name: &str, g: &Gal, now_s: i64) {
    let dir = data.join("images").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |file: &str, bytes: &[u8]| write_stored(&dir.join(file), bytes, key).unwrap();
    let mut seen = HashSet::new();
    let pics: Vec<&Pic> = g.pics.iter().filter(|p| seen.insert(p.name)).collect();
    let file = |p: &Pic| format!("{:012x}.{}", p.name, p.ext);
    let files: Vec<_> = pics
        .iter()
        .map(|p| json!({"file": file(p), "width": p.dims.map(|d| d.0), "height": p.dims.map(|d| d.1)}))
        .collect();
    let sources: Vec<_> = g
        .sources
        .iter()
        .map(|u| json!({"url": u, "scrapedAt": g.scraped.map(|d| format!("2026-10-{:02}T00:00:00.000Z", d + 1))}))
        .collect();
    let meta = json!({"title": g.title, "sources": sources, "files": files});
    put("gallery.json", meta.to_string().as_bytes());
    put("tags.json", json!(g.tags).to_string().as_bytes());
    if let Some(n) = g.note {
        put("note.txt", n.as_bytes());
    }
    let list = |f: fn(&Pic) -> bool| json!(pics.iter().filter(|p| f(p)).map(|p| file(p)).collect::<Vec<_>>());
    put("starred.json", list(|p| p.starred).to_string().as_bytes());
    put("hidden.json", list(|p| p.hidden).to_string().as_bytes());
    let tagged: serde_json::Map<String, serde_json::Value> = pics
        .iter()
        .filter(|p| !p.tags.is_empty())
        .map(|p| (file(p), json!(p.tags)))
        .collect();
    if !tagged.is_empty() {
        put(
            "picture-tags.json",
            serde_json::Value::Object(tagged).to_string().as_bytes(),
        );
    }
    for p in &pics {
        let path = dir.join(file(p));
        write_stored(&path, &vec![0u8; p.bytes], key).unwrap();
        let t = UNIX_EPOCH + Duration::from_secs(u64::try_from(now_s - p.age_min * 60).unwrap());
        std::fs::File::open(&path).unwrap().set_modified(t).unwrap();
    }
}

/// The fixture library (`keyed` or plain) with `gals` added as `gen-0`, `gen-1`…, synced.
fn library(keyed: bool, gals: &[Gal]) -> (tempfile::TempDir, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if keyed { "keyed" } else { "plain" }, &data);
    let key = keyed.then(|| Key::parse(K1).unwrap());
    for (i, g) in gals.iter().enumerate() {
        write_gallery(&data, key.as_ref(), &format!("gen-{i}"), g, NOW_S);
    }
    let lib = OpenLibrary::open(data, &|_| None, key).unwrap();
    lib.sync().unwrap();
    (d, lib)
}

fn cmp<T: Ord + Copy>(a: T, c: Cmp, b: T) -> bool {
    match c {
        Cmp::Lt => a < b,
        Cmp::Le => a <= b,
        Cmp::Eq => a == b,
        Cmp::Ge => a >= b,
        Cmp::Gt => a > b,
    }
}

/// Generated labels: per gallery (rating, colour, seen, starred) and, cycled over the library's file names, (rating, seen).
#[derive(Debug, Clone)]
struct Labels {
    galleries: Vec<(u8, Option<Colour>, bool, bool)>,
    pictures: Vec<(u8, bool)>,
}

/// Puts `labels` on the library through the edits and the seen writer, as the window would.
fn label(lib: &OpenLibrary, labels: &Labels) {
    let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    let files: BTreeSet<String> = names
        .iter()
        .flat_map(|g| lib.pictures(g).unwrap().into_iter().map(|p| p.file))
        .collect();
    let seen = SeenWriter::default();
    let mut ratings = vec![(Rated::Picture("ffffffffffff.png".into()), 5)];
    let mut colours = Vec::new();
    let mut stars = Vec::new();
    for (name, (rating, colour, was_seen, star)) in names.iter().zip(labels.galleries.iter().cycle()) {
        ratings.push((Rated::Gallery(name.clone()), *rating));
        colours.push((name.clone(), *colour));
        stars.push((name.clone(), *star));
        if *was_seen {
            seen.gallery(name);
        }
    }
    for (file, (rating, was_seen)) in files.iter().zip(labels.pictures.iter().cycle()) {
        ratings.push((Rated::Picture(file.clone()), *rating));
        if *was_seen {
            seen.picture(file);
        }
    }
    lib.apply(&Edit::Ratings(ratings), 0).unwrap();
    lib.apply(&Edit::ColourLabels(colours), 0).unwrap();
    lib.apply(&Edit::GalleryStars(stars), 0).unwrap();
    seen.flush(lib).unwrap();
}

fn labels() -> impl Strategy<Value = Labels> {
    let colour = prop::option::of(prop_oneof![Just(Colour::Red), Just(Colour::Blue), Just(Colour::Grey)]);
    (
        prop::collection::vec((0u8..=5, colour, any::<bool>(), any::<bool>()), 1..5),
        prop::collection::vec((0u8..=5, any::<bool>()), 1..7),
    )
        .prop_map(|(galleries, pictures)| Labels { galleries, pictures })
}

// --- the reference evaluator: what each field means, written out in Rust ---

/// What Mezzotint's own files say, read back through the core's readers (not the index).
struct Own {
    galleries: HashMap<String, (u8, Option<Colour>)>,
    marks: HashMap<String, mezzotint_core::shown::Marks>,
    pictures: HashMap<String, u8>,
    seen: (BTreeSet<String>, BTreeSet<String>),
}

fn own(lib: &OpenLibrary) -> Own {
    Own {
        galleries: lib.gallery_labels().unwrap(),
        marks: lib.gallery_marks().unwrap(),
        pictures: lib.picture_ratings().unwrap(),
        seen: lib.seen().unwrap(),
    }
}

/// Words, sites, counts, colour labels and notes: about the gallery on every grid.
fn gallery_fact(g: &GallerySummary, t: &Term, own: &Own) -> Option<bool> {
    let labels = own.galleries.get(&g.name).copied().unwrap_or_default();
    Some(match t {
        Term::Label(c) => labels.1 == Some(*c),
        Term::HasNote => g.note.as_deref().is_some_and(|n| !n.trim().is_empty()),
        Term::GalleryStarred => own.marks.get(&g.name).is_some_and(|m| m.star),
        Term::Word(w) => {
            let mut parts = vec![g.title.clone()];
            parts.extend(g.tags.iter().cloned());
            parts.extend(g.sources.iter().cloned());
            parts.extend(g.note.clone());
            // a match inside one field only
            parts.iter().any(|p| p.to_lowercase().contains(w.as_str()))
        }
        Term::Site(s) => g.sources.iter().any(|u| site_of(u).as_ref() == Ok(s)),
        Term::Count(c, n) => cmp(g.count as u64, *c, u64::from(*n)),
        Term::Note(n) => g.note.as_ref().is_some_and(|x| x.to_lowercase().contains(n.as_str())),
        _ => return None,
    })
}

fn midnight_ms(d: jiff::civil::Date, now: &jiff::ZonedDateTime) -> i64 {
    d.to_zoned_datetime(now.time_zone().clone())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn picture_fact(p: &Picture, t: &Term, now: &jiff::ZonedDateTime) -> bool {
    let ext = p.file.rsplit_once('.').unwrap().1;
    match t {
        Term::Width(c, n) => p.width.is_some_and(|w| cmp(w, *c, *n)),
        Term::Height(c, n) => p.height.is_some_and(|h| cmp(h, *c, *n)),
        Term::Size(c, n) => cmp(p.bytes, *c, *n),
        Term::Type(t) if t == "video" => is_video(&p.file),
        Term::Type(t) if t == "jpg" => ext == "jpg" || ext == "jpeg",
        Term::Type(t) => ext == t,
        Term::Added(c, d) => {
            let (start, end) = (midnight_ms(*d, now), midnight_ms(d.tomorrow().unwrap(), now));
            match c {
                Cmp::Lt => p.mtime_ms < start,
                Cmp::Le => p.mtime_ms < end,
                Cmp::Eq => p.mtime_ms >= start && p.mtime_ms < end,
                Cmp::Ge => p.mtime_ms >= start,
                Cmp::Gt => p.mtime_ms >= end,
            }
        }
        Term::AddedWithin(days) => p.mtime_ms >= now.timestamp().as_millisecond() - i64::from(*days) * 86_400_000,
        Term::Starred => p.starred,
        Term::Shape(s) => p.width.zip(p.height).and_then(|(w, h)| shape_of(w, h)) == Some(*s),
        _ => unreachable!(),
    }
}

/// A picture's own labels: its rating and whether the viewer showed it.
fn picture_label(p: &Picture, t: &Term, own: &Own) -> Option<bool> {
    Some(match t {
        Term::Rating(c, n) => cmp(own.pictures.get(&p.file).copied().unwrap_or(0), *c, *n),
        Term::Unseen => !own.seen.1.contains(&p.file),
        _ => return None,
    })
}

/// A tag on the gallery itself, compared as cleaned.
fn gallery_tagged(g: &GallerySummary, t: &str) -> bool {
    g.tags.iter().any(|x| clean_tag(x).as_deref() == Some(t))
}

/// A tag on the picture itself, compared as cleaned.
fn picture_tagged(lib: &OpenLibrary, gallery: &str, file: &str, t: &str) -> bool {
    lib.picture_tags(gallery)
        .unwrap()
        .get(file)
        .is_some_and(|tags| tags.iter().any(|x| clean_tag(x).as_deref() == Some(t)))
}

fn oracle_galleries(lib: &OpenLibrary, q: &Query, now: &jiff::ZonedDateTime, any: bool) -> HashSet<String> {
    let own = own(lib);
    let mut out = HashSet::new();
    for g in lib.galleries().unwrap() {
        let pics = lib.pictures(&g.name).unwrap();
        let holds = |c: &Clause| {
            let fact = match &c.term {
                Term::Rating(cmp_, n) => cmp(own.galleries.get(&g.name).map_or(0, |l| l.0), *cmp_, *n),
                Term::Unseen => !own.seen.0.contains(&g.name),
                Term::Size(cmp_, n) => cmp(g.bytes, *cmp_, *n),
                // the gallery's tags, or a shown picture's in it
                Term::Tag(t) => {
                    gallery_tagged(&g, t)
                        || pics
                            .iter()
                            .any(|p| !p.hidden && picture_tagged(lib, &g.name, &p.file, t))
                }
                t => gallery_fact(&g, t, &own).unwrap_or_else(|| pics.iter().any(|p| picture_fact(p, t, now))),
            };
            fact != c.not
        };
        let ok = if any {
            q.clauses.iter().any(holds)
        } else {
            q.clauses.iter().all(holds)
        };
        if ok {
            out.insert(g.name);
        }
    }
    out
}

fn oracle_pictures(
    lib: &OpenLibrary,
    scope: &PictureScope,
    q: &Query,
    now: &jiff::ZonedDateTime,
) -> Vec<(String, String)> {
    let galleries = lib.galleries().unwrap();
    let own = own(lib);
    let base = match scope {
        PictureScope::Gallery(name) => lib
            .pictures(name)
            .unwrap()
            .into_iter()
            .map(|p| (name.clone(), p))
            .collect(),
        PictureScope::Starred => lib.starred().unwrap(),
        PictureScope::Library => lib.play(None).unwrap(),
    };
    base.into_iter()
        .filter(|(gname, p)| {
            let g = galleries.iter().find(|g| g.name == *gname).unwrap();
            q.clauses.iter().all(|c| {
                let fact = match &c.term {
                    Term::Tag(t) => gallery_tagged(g, t) || picture_tagged(lib, gname, &p.file, t),
                    t => gallery_fact(g, t, &own)
                        .or_else(|| picture_label(p, t, &own))
                        .unwrap_or_else(|| picture_fact(p, t, now)),
                };
                fact != c.not
            })
        })
        .map(|(g, p)| (g, p.file))
        .collect()
}

// --- generated libraries and queries ---

fn pic() -> impl Strategy<Value = Pic> {
    (
        0u8..8,
        prop_oneof![
            Just("png"),
            Just("jpg"),
            Just("jpeg"),
            Just("gif"),
            Just("webp"),
            Just("mp4")
        ],
        prop::option::weighted(0.8, (1u32..5000, 1u32..5000)),
        0usize..4000,
        any::<bool>(),
        prop::bool::weighted(0.15),
        0i64..(7 * 24 * 60),
        prop::sample::subsequence(vec!["Cat", "beach", "Red  Car"], 0..=2),
    )
        .prop_map(|(name, ext, dims, bytes, starred, hidden, age_min, tags)| Pic {
            name,
            ext,
            dims,
            bytes,
            starred,
            hidden,
            age_min,
            tags,
        })
}

fn gal() -> impl Strategy<Value = Gal> {
    (
        prop_oneof![
            Just("Ärger im Wald"),
            Just("Cats"),
            Just("two words here"),
            Just("dogs")
        ],
        prop::sample::subsequence(vec!["cat", "Blue", "ärger"], 0..=2),
        prop::sample::subsequence(
            vec![
                "https://www.example.org/a",
                "https://example.com/b",
                "https://cdn.other.net/c",
            ],
            0..=2,
        ),
        prop::option::of(0u8..28),
        prop::option::of(prop_oneof![
            Just("Seen at the Beach"),
            Just("ÄRGER"),
            Just("  summer\nnotes  "),
            Just("  \n ")
        ]),
        prop::collection::vec(pic(), 0..7),
    )
        .prop_map(|(title, tags, sources, scraped, note, pics)| Gal {
            title,
            tags,
            sources,
            scraped,
            note,
            pics,
        })
}

fn term() -> impl Strategy<Value = Term> {
    let cmp = prop_oneof![
        Just(Cmp::Lt),
        Just(Cmp::Le),
        Just(Cmp::Eq),
        Just(Cmp::Ge),
        Just(Cmp::Gt)
    ];
    let today = now().date();
    let added = (cmp.clone(), -1i32..9)
        .prop_map(move |(c, k)| Term::Added(c, today.checked_sub(jiff::Span::new().days(k)).unwrap()));
    prop_oneof![
        prop_oneof![
            Just("ärger"),
            Just("cat"),
            Just("two words"),
            Just("example"),
            Just("beach"),
            Just(""),
            Just("zzz")
        ]
        .prop_map(|w| Term::Word(w.into())),
        prop_oneof![
            Just("example.org"),
            Just("example.com"),
            Just("other.net"),
            Just("nowhere.io")
        ]
        .prop_map(|s| Term::Site(s.into())),
        (
            cmp.clone(),
            prop_oneof![Just(0u32), Just(10), Just(300), Just(1000), Just(2500), Just(4999)]
        )
            .prop_map(|(c, n)| Term::Width(c, n)),
        (cmp.clone(), prop_oneof![Just(0u32), Just(200), Just(2500)]).prop_map(|(c, n)| Term::Height(c, n)),
        (
            cmp.clone(),
            prop_oneof![Just(0u64), Just(500), Just(2000), Just(1 << 20)]
        )
            .prop_map(|(c, n)| Term::Size(c, n)),
        (cmp.clone(), 0u32..8).prop_map(|(c, n)| Term::Count(c, n)),
        prop_oneof![Just("png"), Just("jpg"), Just("gif"), Just("video"), Just("mp4")]
            .prop_map(|t| Term::Type(t.into())),
        // twice: a date only tells `<` from `<=` for pictures saved that day
        added.clone(),
        added,
        (0u32..9).prop_map(Term::AddedWithin),
        Just(Term::Starred),
        prop_oneof![
            Just(Shape::Portrait),
            Just(Shape::Landscape),
            Just(Shape::Square),
            Just(Shape::Panorama)
        ]
        .prop_map(Term::Shape),
        prop_oneof![
            Just("cat"),
            Just("blue"),
            Just("ärger"),
            Just("beach"),
            Just("red car"),
            Just("zzz")
        ]
        .prop_map(|t| Term::Tag(t.into())),
        prop_oneof![
            Just("beach"),
            Just("ärger"),
            Just("at the"),
            Just("summer\nnotes"),
            Just("zzz")
        ]
        .prop_map(|n| Term::Note(n.into())),
        (cmp.clone(), 0u8..=5).prop_map(|(c, n)| Term::Rating(c, n)),
        (cmp, 0u8..=5).prop_map(|(c, n)| Term::Rating(c, n)),
        prop_oneof![Just(Colour::Red), Just(Colour::Blue), Just(Colour::Green)].prop_map(Term::Label),
        Just(Term::Unseen),
        Just(Term::HasNote),
        Just(Term::GalleryStarred),
    ]
}

fn query() -> impl Strategy<Value = Query> {
    prop::collection::vec((prop::bool::weighted(0.3), term()), 0..4).prop_map(|clauses| Query {
        clauses: clauses.into_iter().map(|(not, term)| Clause { not, term }).collect(),
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn sql_matches_oracle(
        keyed in any::<bool>(),
        gals in prop::collection::vec(gal(), 1..4),
        labels in labels(),
        queries in prop::collection::vec(query(), 20),
    ) {
        let (_d, lib) = library(keyed, &gals);
        label(&lib, &labels);
        let now = now();
        let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        for q in &queries {
            prop_assert_eq!(lib.galleries_matching(q, &now).unwrap(), oracle_galleries(&lib, q, &now, false), "{}", q);
            for matches in [Match::All, Match::Any] {
                let f = SmartFolder { id: "smart001".into(), name: "s".into(), matches, query: q.to_string(), place: Place::Galleries };
                prop_assert_eq!(
                    lib.smart_galleries(&f, &now).unwrap(),
                    oracle_galleries(&lib, q, &now, matches == Match::Any),
                    "{} {:?}", q, matches
                );
            }
            let mut scopes = vec![PictureScope::Library, PictureScope::Starred];
            scopes.extend(names.iter().map(|n| PictureScope::Gallery(n.clone())));
            for scope in &scopes {
                let got = lib.pictures_matching(scope, q, &now).unwrap();
                prop_assert_eq!(got, oracle_pictures(&lib, scope, q, &now), "{} in {:?}", q, scope);
            }
        }
    }
}

#[test]
fn hostile_values_bound() {
    let (_d, lib) = library(false, &[]);
    let hostile = [
        "'); DROP TABLE pictures; --",
        "\"; DROP TABLE galleries; --",
        "x' OR '1'='1",
        "%",
        "_",
        "\\",
    ];
    let now = now();
    let before = lib.play(None).unwrap().len();
    for h in hostile {
        let mut queries = vec![
            Query {
                clauses: vec![Clause {
                    not: false,
                    term: Term::Word(h.into()),
                }],
            },
            Query {
                clauses: vec![Clause {
                    not: false,
                    term: Term::Site(h.into()),
                }],
            },
            Query {
                clauses: vec![Clause {
                    not: false,
                    term: Term::Type(h.into()),
                }],
            },
            Query {
                clauses: vec![Clause {
                    not: false,
                    term: Term::Tag(h.into()),
                }],
            },
            Query {
                clauses: vec![Clause {
                    not: false,
                    term: Term::Note(h.into()),
                }],
            },
        ];
        // as typed in the box too
        let quoted = format!("\"{}\"", h.replace('\\', "\\\\").replace('"', "\\\""));
        for field in ["", "tag:", "note:"] {
            if let Ok(q) = parse(&format!("{field}{quoted}")) {
                queries.push(q);
            }
        }
        // the new terms beside it, joined by AND and, in a smart folder, by OR
        for extra in ["label:red rating>=4 -unseen", "-has:note rating:0"] {
            let text = format!("{quoted} {extra}");
            queries.push(parse(&text).unwrap());
            let f = SmartFolder {
                id: "smart001".into(),
                name: h.into(),
                matches: Match::Any,
                query: format!("{quoted} label:red rating>=4 -unseen"),
                place: Place::Galleries,
            };
            assert!(
                lib.smart_galleries(&f, &now).unwrap().is_empty(),
                "{h} in a smart folder"
            );
        }
        for q in &queries {
            assert!(lib.galleries_matching(q, &now).unwrap().is_empty(), "{h}");
            for scope in [PictureScope::Library, PictureScope::Starred] {
                assert!(lib.pictures_matching(&scope, q, &now).unwrap().is_empty(), "{h}");
            }
        }
        assert!(
            lib.pictures_matching(&PictureScope::Gallery("alpha".into()), &queries[0], &now)
                .unwrap()
                .is_empty(),
            "{h} in a gallery"
        );
    }
    assert!(matches!(
        lib.pictures_matching(
            &PictureScope::Gallery("'); DROP TABLE pictures; --".into()),
            &Query::default(),
            &now
        ),
        Err(mezzotint_core::paths::LibraryError::BadName(_))
    ));
    // every table still there and full
    assert_eq!(lib.play(None).unwrap().len(), before);
    assert!(!lib.galleries().unwrap().is_empty(), "galleries still listed");
    assert!(!lib.sites().unwrap().is_empty(), "sites still listed");
    lib.sync().unwrap();
}

#[test]
fn empty_word_and_negated_empty_word() {
    let (_d, lib) = library(false, &[]);
    let now = now();
    let all: HashSet<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    assert_eq!(
        lib.galleries_matching(&parse("\"\"").unwrap(), &now).unwrap(),
        all,
        "a no-op"
    );
    assert!(
        lib.galleries_matching(&parse("-\"\"").unwrap(), &now)
            .unwrap()
            .is_empty(),
        "matches nothing"
    );
    assert_eq!(lib.galleries_matching(&Query::default(), &now).unwrap(), all);
}

#[test]
fn scopes() {
    for keyed in [false, true] {
        let (_d, lib) = library(keyed, &[]);
        let now = now();
        let q = Query::default();
        for g in lib.galleries().unwrap() {
            let got = lib
                .pictures_matching(&PictureScope::Gallery(g.name.clone()), &q, &now)
                .unwrap();
            let want: Vec<_> = lib
                .pictures(&g.name)
                .unwrap()
                .into_iter()
                .map(|p| (g.name.clone(), p.file))
                .collect();
            assert_eq!(got, want);
        }
        let ids = |rows: Vec<(String, Picture)>| -> Vec<(String, String)> {
            rows.into_iter().map(|(g, p)| (g, p.file)).collect()
        };
        assert_eq!(
            lib.pictures_matching(&PictureScope::Starred, &q, &now).unwrap(),
            ids(lib.starred().unwrap())
        );
        let library = lib.pictures_matching(&PictureScope::Library, &q, &now).unwrap();
        assert_eq!(
            library,
            ids(lib.play(None).unwrap()),
            "hidden ones left out, as `play` has it"
        );
    }
    // the same file starred in two galleries: once, from the newer; a hidden newest copy hides it
    let p = |hidden| Pic {
        name: 1,
        ext: "png",
        dims: Some((10, 10)),
        bytes: 5,
        starred: true,
        hidden,
        age_min: 5,
        tags: vec![],
    };
    let g = |scraped, hidden| Gal {
        title: "t",
        tags: vec![],
        sources: vec!["https://example.org/x"],
        scraped: Some(scraped),
        note: None,
        pics: vec![p(hidden)],
    };
    let (_d, lib) = library(false, &[g(1, false), g(5, false)]);
    let got = lib
        .pictures_matching(&PictureScope::Starred, &parse("site:example.org").unwrap(), &now())
        .unwrap();
    assert_eq!(got.iter().map(|(g, _)| g.as_str()).collect::<Vec<_>>(), vec!["gen-1"]);
    let (_d, lib) = library(false, &[g(1, false), g(5, true)]);
    let got = lib
        .pictures_matching(&PictureScope::Starred, &parse("site:example.org").unwrap(), &now())
        .unwrap();
    assert!(got.is_empty(), "as `starred` has it");
}

fn small(dims: (u32, u32), starred: bool) -> Gal {
    Gal {
        title: "Ärger",
        tags: vec![],
        sources: vec![],
        scraped: None,
        note: None,
        pics: vec![Pic {
            name: 0,
            ext: "png",
            dims: Some(dims),
            bytes: 10,
            starred,
            hidden: false,
            age_min: 0,
            tags: vec![],
        }],
    }
}

#[test]
fn galleries_picture_fields_exist() {
    let (_d, lib) = library(false, &[small((3000, 1000), false), small((100, 100), true)]);
    let now = now();
    let only = |text: &str| -> Vec<String> {
        let mut names: Vec<String> = lib
            .galleries_matching(&parse(text).unwrap(), &now)
            .unwrap()
            .into_iter()
            .filter(|n| n.starts_with("gen-"))
            .collect();
        names.sort();
        names
    };
    assert_eq!(only("w>2000"), vec!["gen-0"]);
    assert_eq!(only("-starred"), vec!["gen-0"], "no starred picture");
    assert_eq!(only("starred"), vec!["gen-1"]);
    assert_eq!(only("-w>2000"), vec!["gen-1"]);
}

/// A word matches inside one field: never the end of the title and the start of a tag.
#[test]
fn words_stay_in_one_field() {
    let g = Gal {
        title: "red",
        tags: vec!["fox"],
        sources: vec![],
        scraped: None,
        note: None,
        pics: small((1, 1), false).pics,
    };
    let (_d, lib) = library(false, &[g]);
    let now = now();
    let found = |text: &str| {
        lib.galleries_matching(&parse(text).unwrap(), &now)
            .unwrap()
            .contains("gen-0")
    };
    assert!(found("red") && found("fox"));
    for across in [
        "\"red fox\"",
        "\"red\nfox\"",
        "\"red\u{1f}fox\"",
        "\"d\u{1f}f\"",
        "\"\u{1f}\"",
    ] {
        assert!(!found(across), "{across:?}");
    }
}

#[test]
fn words_fold_unicode() {
    let (_d, lib) = library(true, &[small((1, 1), false)]);
    let now = now();
    for text in ["ärger", "ÄRGER", "Ärger"] {
        let got = lib.galleries_matching(&parse(text).unwrap(), &now).unwrap();
        assert_eq!(got, HashSet::from(["gen-0".to_string()]), "{text}");
    }
}

#[test]
fn added_local_midnight() {
    // 2026-11-29 23:30 at -05:00 is already 2026-11-30 in UTC
    let tz = jiff::tz::TimeZone::fixed(jiff::tz::offset(-5));
    let at = jiff::civil::date(2026, 11, 29)
        .at(23, 30, 0, 0)
        .to_zoned_datetime(tz.clone())
        .unwrap();
    let now = jiff::civil::date(2026, 11, 30)
        .at(12, 0, 0, 0)
        .to_zoned_datetime(tz)
        .unwrap();
    let mut g = small((10, 10), false);
    g.pics[0].age_min = (now.timestamp().as_second() - at.timestamp().as_second()) / 60;
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    write_gallery(&data, None, "night", &g, now.timestamp().as_second());
    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    lib.sync().unwrap();
    let count = |text: &str| {
        lib.pictures_matching(&PictureScope::Library, &parse(text).unwrap(), &now)
            .unwrap()
            .len()
    };
    assert_eq!(count("added<2026-11-30"), 1);
    assert_eq!(count("added>=2026-11-30"), 0);
    assert_eq!(count("added=2026-11-29"), 1);
    assert_eq!(count("added:1d"), 1);
    assert_eq!(count("-added:1d"), 0);
}

/// After each `Ratings` / `ColourLabels` edit and seen flush, `rating:`, `label:` and `unseen` answer at once (the
/// index's tables follow the own files, no sync in between).
#[test]
fn mirror_follows_edits() {
    for keyed in [false, true] {
        let (_d, lib) = library(keyed, &[small((10, 10), false), small((20, 10), false)]);
        let now = now();
        let galleries = |text: &str| {
            let mut v: Vec<String> = lib
                .galleries_matching(&parse(text).unwrap(), &now)
                .unwrap()
                .into_iter()
                .filter(|n| n.starts_with("gen-"))
                .collect();
            v.sort();
            v
        };
        let pictures = |text: &str| {
            lib.pictures_matching(&PictureScope::Gallery("gen-1".into()), &parse(text).unwrap(), &now)
                .unwrap()
                .len()
        };
        assert_eq!(galleries("rating:0"), ["gen-0", "gen-1"]);
        assert_eq!(galleries("unseen"), ["gen-0", "gen-1"]);
        let file = lib.pictures("gen-1").unwrap()[0].file.clone();
        let a = lib
            .apply(
                &Edit::Ratings(vec![
                    (Rated::Gallery("gen-0".into()), 4),
                    (Rated::Picture(file.clone()), 2),
                ]),
                0,
            )
            .unwrap();
        assert_eq!(galleries("rating>=4"), ["gen-0"]);
        assert_eq!(galleries("rating:>=4"), ["gen-0"]);
        assert_eq!(galleries("rating:0"), ["gen-1"]);
        assert_eq!(galleries("-rating<4"), ["gen-0"]);
        // the same file in both galleries: a picture's rating is its file's, wherever it is
        assert_eq!(pictures("rating:2"), 1);
        assert_eq!(pictures("rating=0"), 0);
        lib.apply(&Edit::ColourLabels(vec![("gen-1".into(), Some(Colour::Red))]), 0)
            .unwrap();
        assert_eq!(galleries("label:red"), ["gen-1"]);
        assert_eq!(pictures("label:red"), 1, "a gallery fact on a picture grid");
        assert_eq!(galleries("rating:0"), ["gen-1"], "a colour alone is unrated");
        lib.apply(&a.undo, 0).unwrap();
        assert_eq!(galleries("rating>=1"), Vec::<String>::new(), "undone at once");
        let seen = SeenWriter::default();
        seen.gallery("gen-1");
        seen.picture(&file);
        assert_eq!(galleries("unseen"), ["gen-0", "gen-1"], "nothing until the flush");
        seen.flush(&lib).unwrap();
        assert_eq!(galleries("unseen"), ["gen-0"]);
        assert_eq!(galleries("-unseen"), ["gen-1"]);
        assert_eq!(pictures("unseen"), 0);
        lib.clear_seen().unwrap();
        assert_eq!(galleries("unseen"), ["gen-0", "gen-1"]);
        assert_eq!(pictures("unseen"), 1);
    }
}

/// `has:note`: a note with something in it.
#[test]
fn has_note_found() {
    let mut a = small((10, 10), false);
    a.note = Some("summer");
    let mut b = small((10, 10), false);
    b.note = Some("  \n ");
    let (_d, lib) = library(false, &[a, b, small((10, 10), false)]);
    let mut got: Vec<String> = lib
        .galleries_matching(&parse("has:note").unwrap(), &now())
        .unwrap()
        .into_iter()
        .filter(|n| n.starts_with("gen-"))
        .collect();
    got.sort();
    assert_eq!(got, ["gen-0"]);
}

/// `tag:` on each grid: a picture's own tags or its gallery's; on Galleries, the gallery's or a shown picture's.
#[test]
fn tags_and_notes_found() {
    let mut a = small((10, 10), false);
    a.tags = vec!["Cats"];
    a.note = Some("Summer by the SEA");
    let mut b = small((10, 10), false);
    b.pics[0].tags = vec!["Red  Car"];
    let mut c = small((10, 10), false);
    c.pics[0].tags = vec!["red car"];
    c.pics[0].hidden = true;
    let (_d, lib) = library(true, &[a, b, c]);
    let now = now();
    let galleries = |text: &str| {
        let mut v: Vec<String> = lib
            .galleries_matching(&parse(text).unwrap(), &now)
            .unwrap()
            .into_iter()
            .filter(|n| n.starts_with("gen-"))
            .collect();
        v.sort();
        v
    };
    let pictures = |text: &str| -> Vec<String> {
        lib.pictures_matching(&PictureScope::Library, &parse(text).unwrap(), &now)
            .unwrap()
            .into_iter()
            .filter(|(g, _)| g.starts_with("gen-"))
            .map(|(g, _)| g)
            .collect()
    };
    assert_eq!(galleries("TAG:Cats"), ["gen-0"]);
    assert_eq!(
        galleries("tag:\"red car\""),
        ["gen-1"],
        "a hidden picture's tag doesn't count"
    );
    assert_eq!(pictures("tag:cats"), ["gen-0"], "the gallery's tag");
    assert_eq!(pictures("tag:\"RED car\""), ["gen-1"]);
    assert_eq!(galleries("note:sea"), ["gen-0"]);
    assert_eq!(galleries("-note:sea"), ["gen-1", "gen-2"]);
    assert_eq!(pictures("note:\"summer by\""), ["gen-0"]);
    assert_eq!(galleries("cats"), ["gen-0"], "plain words still match tags");
}
