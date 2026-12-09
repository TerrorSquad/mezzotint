//! The representative searches on a big library, in every scope. Run it on a copy of the library (under
//! `~/.cache`, say): it writes ratings, labels and hide and safe marks, and a panic midway leaves them there.
//! `STILLROOM_BENCH_DATA=<library> cargo nextest run -p stillroom-core --test query_bench --run-ignored only --release
//! --no-capture` (about 300 galleries and 50k pictures): median < 30 ms, worst < 100 ms each. An encrypted library
//! too: `STILLROOM_BENCH_KEY=<its key>`. It rates, labels and marks seen part of the library for `rating:`, `label:`
//! and `unseen`, hides a fifth of the galleries and marks half of them safe, runs each search in the usual view and
//! in safe mode (`Shown`), and undoes the ratings, labels and marks after (seen is cleared only when nothing was seen
//! before: on a library with seen marks already, it leaves its own marks there). `bench_label_write_50k`, on the same marks, times
//! one rating (median < 80 ms: its file, then its cache reloaded whole under the index lock, about 40 ms of it on
//! 50k pictures) and one seen write (median < 50 ms: only the marks it adds go into the cache).
#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};
use stillroom_core::edits::Edit;
use stillroom_core::key::Key;
use stillroom_core::labels::{Colour, Rated};
use stillroom_core::library::OpenLibrary;
use stillroom_core::query::parse;
use stillroom_core::query_sql::PictureScope;
use stillroom_core::seen::SeenWriter;
use stillroom_core::shown::Shown;

const QUERIES: [&str; 14] = [
    "tag:cats",
    "note:summer",
    "cats",
    "site:example.org",
    "w>=2000",
    "shape:portrait",
    "-starred type:png",
    "added:30d size>1mb",
    "site:example.org shape:landscape w>1000 -type:gif",
    "\"two words\" count>100",
    "rating>=4",
    "label:red",
    "unseen",
    "rating:0 -unseen shape:portrait",
];
const RUNS: usize = 15;

/// The bench library, synced.
fn bench_library() -> OpenLibrary {
    let data = std::env::var("STILLROOM_BENCH_DATA").expect("STILLROOM_BENCH_DATA names a big library");
    let key = std::env::var("STILLROOM_BENCH_KEY")
        .ok()
        .map(|k| Key::parse(&k).unwrap());
    let lib = OpenLibrary::open(data.into(), &|_| None, key).unwrap();
    lib.sync().unwrap();
    lib
}

/// What `marked` put on the library, to take off again.
struct Marks {
    undo_ratings: Edit,
    undo_colours: Edit,
    undo_hide: Edit,
    undo_safe: Edit,
    nothing_seen: bool,
}

impl Marks {
    fn undo(self, lib: &OpenLibrary) {
        lib.apply(&self.undo_ratings, 0).unwrap();
        lib.apply(&self.undo_colours, 0).unwrap();
        lib.apply(&self.undo_hide, 0).unwrap();
        lib.apply(&self.undo_safe, 0).unwrap();
        if self.nothing_seen {
            lib.clear_seen().unwrap();
        }
    }
}

/// A seventh of the pictures rated, a third of the galleries rated and a quarter red, half of each seen; a fifth of
/// the galleries hidden, half marked safe.
fn marked(lib: &OpenLibrary, galleries: &[stillroom_core::gallery::GallerySummary]) -> Marks {
    let mut ratings = Vec::new();
    let mut colours = Vec::new();
    let (mut hide, mut safe) = (Vec::new(), Vec::new());
    let seen = SeenWriter::default();
    let nothing_seen = lib.seen().unwrap().0.is_empty() && lib.seen().unwrap().1.is_empty();
    for (i, g) in galleries.iter().enumerate() {
        if i % 3 == 0 {
            ratings.push((Rated::Gallery(g.name.clone()), u8::try_from(i % 5 + 1).unwrap()));
        }
        if i % 4 == 0 {
            colours.push((g.name.clone(), Some(Colour::Red)));
        }
        if i % 2 == 0 {
            seen.gallery(&g.name);
        }
        if i % 5 == 1 {
            hide.push((g.name.clone(), true));
        }
        if i % 2 == 1 {
            safe.push((g.name.clone(), true));
        }
        for (j, p) in lib.pictures(&g.name).unwrap().into_iter().enumerate() {
            if j % 7 == 0 {
                ratings.push((Rated::Picture(p.file.clone()), u8::try_from(j % 5 + 1).unwrap()));
            }
            if j % 2 == 0 {
                seen.picture(&p.file);
            }
        }
    }
    let undo_ratings = lib.apply(&Edit::Ratings(ratings), 0).unwrap().undo;
    let undo_colours = lib.apply(&Edit::ColourLabels(colours), 0).unwrap().undo;
    let undo_hide = lib.apply(&Edit::Hide(hide), 0).unwrap().undo;
    let undo_safe = lib.apply(&Edit::Safe(safe), 0).unwrap().undo;
    seen.flush(lib).unwrap();
    Marks {
        undo_ratings,
        undo_colours,
        undo_hide,
        undo_safe,
        nothing_seen,
    }
}

#[test]
#[ignore = "needs STILLROOM_BENCH_DATA, a big library"]
fn bench_query_50k() {
    let lib = bench_library();
    let galleries = lib.galleries().unwrap();
    // the biggest gallery both views show (`marked`: safe and not hidden)
    let biggest = galleries
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 2 == 1 && i % 5 != 1)
        .max_by_key(|(_, g)| g.count)
        .unwrap()
        .1
        .name
        .clone();
    let pictures: usize = galleries.iter().map(|g| g.count).sum();
    println!("{} galleries, {pictures} pictures, biggest {biggest}", galleries.len());
    let marks = marked(&lib, &galleries);
    let now = jiff::ZonedDateTime::now();
    let mut slow = Vec::new();
    let views = [
        ("usual", Shown::default()),
        (
            "safe",
            Shown {
                reveal: false,
                safe_only: true,
            },
        ),
    ];
    for (view, text) in views.into_iter().flat_map(|v| QUERIES.map(|q| (v, q))) {
        lib.set_shown(view.1);
        let view = view.0;
        let q = parse(text).unwrap();
        let scopes = [
            ("galleries", None),
            ("library", Some(PictureScope::Library)),
            ("starred", Some(PictureScope::Starred)),
            ("gallery", Some(PictureScope::Gallery(biggest.clone()))),
        ];
        for (label, scope) in scopes {
            let run = || {
                let t = Instant::now();
                let n = match &scope {
                    None => lib.galleries_matching(&q, &now).unwrap().len(),
                    Some(s) => lib.pictures_matching(s, &q, &now).unwrap().len(),
                };
                (t.elapsed(), n)
            };
            let (_, n) = run();
            let mut times: Vec<Duration> = (0..RUNS).map(|_| run().0).collect();
            times.sort();
            let (median, worst) = (times[RUNS / 2], times[RUNS - 1]);
            println!("{text:<52} {label:<10} {view:<5} {n:>6} found  median {median:>10.2?}  worst {worst:>10.2?}");
            if median >= Duration::from_millis(30) || worst >= Duration::from_millis(100) {
                slow.push(format!("{text} in {label} ({view})"));
            }
        }
    }
    lib.set_shown(Shown::default());
    marks.undo(&lib);
    assert!(slow.is_empty(), "over budget: {slow:?}");
}

/// One rating (a keypress in the viewer) and one seen write (the 30 s flush) on the marked library: each writes its
/// file and reloads its cache whole under the index lock, which a grid's query waits on.
#[test]
#[ignore = "needs STILLROOM_BENCH_DATA, a big library"]
fn bench_label_write_50k() {
    let lib = bench_library();
    let galleries = lib.galleries().unwrap();
    let marks = marked(&lib, &galleries);
    let (ratings, colours) = (
        lib.picture_ratings().unwrap().len(),
        lib.gallery_labels().unwrap().len(),
    );
    let (g_seen, p_seen) = lib.seen().unwrap();
    println!(
        "{ratings} pictures rated, {colours} galleries labelled, {} + {} seen",
        g_seen.len(),
        p_seen.len()
    );
    // `marked` hides every fifth gallery from the second on: the first stays in sight
    let files: Vec<String> = lib
        .pictures(&galleries[0].name)
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .collect();
    let time = |f: &mut dyn FnMut(usize)| {
        let mut times: Vec<Duration> = (0..RUNS)
            .map(|i| {
                let t = Instant::now();
                f(i);
                t.elapsed()
            })
            .collect();
        times.sort();
        (times[RUNS / 2], times[RUNS - 1])
    };
    let before = lib.picture_ratings().unwrap().get(&files[1]).copied().unwrap_or(0);
    let (rate, rate_worst) = time(&mut |i| {
        let r = u8::try_from(i % 5 + 1).unwrap();
        lib.apply(&Edit::Ratings(vec![(Rated::Picture(files[1].clone()), r)]), 0)
            .unwrap();
    });
    lib.apply(&Edit::Ratings(vec![(Rated::Picture(files[1].clone()), before)]), 0)
        .unwrap();
    let seen = SeenWriter::default();
    let (flush, flush_worst) = time(&mut |i| {
        seen.picture(&files[i % files.len()]);
        seen.flush(&lib).unwrap();
    });
    println!("one rating   median {rate:>10.2?}  worst {rate_worst:>10.2?}");
    println!("one seen     median {flush:>10.2?}  worst {flush_worst:>10.2?}");
    marks.undo(&lib);
    assert!(rate < Duration::from_millis(80), "a rating over budget");
    assert!(flush < Duration::from_millis(50), "a seen write over budget");
}
