//! Statistics: every number of a small library worked out by hand, label and seen rows of names no longer in the
//! library left out, a stop honoured, and (ignored, a bench) the 50k library under a second.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::{Duration, Instant, UNIX_EPOCH};
use stillroom_core::download::{Stop, StopWhy};
use stillroom_core::edits::Edit;
use stillroom_core::labels::Rated;
use stillroom_core::library::OpenLibrary;
use stillroom_core::seen::SeenWriter;

fn date(s: &str) -> jiff::civil::Date {
    s.parse().unwrap()
}

/// A picture of `len` bytes saved at `secs` (Unix seconds).
fn picture(dir: &Path, file: &str, len: usize, secs: u64) {
    let path = dir.join(file);
    std::fs::write(&path, vec![0u8; len]).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

#[test]
fn stats_counts() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let images = data.join("images");
    // 2026-01-15, 2026-03-02, 2026-03-20 (UTC)
    let (jan, mar2, mar20) = (1_768_435_200, 1_772_409_600, 1_773_964_800);
    let alps = images.join("alps");
    std::fs::create_dir_all(&alps).unwrap();
    let a_json = r#"{"title":"Alps","sources":[{"url":"https://example.com/a","scrapedAt":"2026-03-02"}]}"#;
    std::fs::write(alps.join("gallery.json"), a_json).unwrap();
    picture(&alps, "aaaaaaaaaaa1.jpg", 100, jan);
    picture(&alps, "aaaaaaaaaaa2.png", 200, mar2);
    let beach = images.join("beach");
    std::fs::create_dir_all(&beach).unwrap();
    picture(&beach, "bbbbbbbbbbb1.jpg", 300, mar20);
    let city = images.join("city");
    std::fs::create_dir_all(&city).unwrap();
    let c_json = r#"{"sources":[{"url":"https://other.org/c"}]}"#;
    std::fs::write(city.join("gallery.json"), c_json).unwrap();

    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    lib.sync().unwrap();
    // a rating and a seen mark on names no longer here count for nothing
    lib.apply(
        &Edit::Ratings(vec![
            (Rated::Picture("aaaaaaaaaaa1.jpg".into()), 4),
            (Rated::Picture("ffffffffffff.jpg".into()), 5),
            (Rated::Gallery("beach".into()), 3),
        ]),
        0,
    )
    .unwrap();
    let seen = SeenWriter::default();
    seen.gallery("alps");
    seen.gallery("gone");
    seen.flush(&lib).unwrap();

    let got = lib.statistics(&Stop::new()).unwrap().unwrap();
    let a_bytes = 300 + a_json.len() as u64;
    let c_bytes = c_json.len() as u64;
    assert_eq!((got.galleries, got.pictures), (3, 3));
    assert_eq!(got.bytes, a_bytes + 300 + c_bytes);
    assert_eq!(
        got.by_site,
        vec![("example.com".into(), 1, a_bytes), ("other.org".into(), 1, c_bytes)]
    );
    assert_eq!(
        got.largest,
        vec![
            ("alps".into(), "Alps".into(), a_bytes),
            ("beach".into(), "beach".into(), 300),
            ("city".into(), "city".into(), c_bytes),
        ]
    );
    assert_eq!(
        got.by_month,
        vec![(date("2026-01-01"), 1, 100), (date("2026-03-01"), 2, 500)]
    );
    assert_eq!(got.by_type, vec![("jpg".into(), 2), ("png".into(), 1)]);
    assert_eq!(got.rated, 1, "pictures rated, here only");
    assert_eq!(got.unseen, 2, "beach and city were never opened");

    let stop = Stop::new();
    stop.stop(StopWhy::Shutdown);
    assert_eq!(lib.statistics(&stop).unwrap(), None);
}

/// `STILLROOM_BENCH_DATA=<50k library> cargo nextest run -p stillroom-core --test stats --run-ignored only --release`
#[test]
#[ignore = "needs STILLROOM_BENCH_DATA, a big library"]
fn stats_50k_fast() {
    let data = std::env::var("STILLROOM_BENCH_DATA").expect("STILLROOM_BENCH_DATA");
    let lib = OpenLibrary::open(data.into(), &|_| None, None).unwrap();
    lib.sync().unwrap();
    let t = Instant::now();
    let s = lib.statistics(&Stop::new()).unwrap().unwrap();
    let took = t.elapsed();
    println!("statistics of {} pictures in {took:?}", s.pictures);
    assert!(s.pictures > 10_000);
    assert!(took < Duration::from_secs(1), "{took:?}");
}
