//! Surprise me (ADR 0020): a weighted pick, unseen galleries four times as likely, this session's picks left until
//! every other is used, the same random number the same pick; its candidates are the listing with seen marks.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::library::OpenLibrary;
use mezzotint_core::seen::SeenWriter;
use mezzotint_core::surprise::{UNSEEN_WEIGHT, pick};
use std::collections::{BTreeSet, HashMap};

fn c(names: &[(&str, bool)]) -> Vec<(String, bool)> {
    names.iter().map(|(n, s)| ((*n).to_string(), *s)).collect()
}

#[test]
fn pick_weights() {
    // unseen picked about four times as often as a seen one
    let cands = c(&[("u", false), ("s", true)]);
    let mut count: HashMap<String, u32> = HashMap::new();
    for r in 0..10_000u64 {
        let got = pick(&cands, &[], r.wrapping_mul(0x9E37_79B9_7F4A_7C15)).unwrap();
        *count.entry(got).or_default() += 1;
    }
    let ratio = f64::from(count["u"]) / f64::from(count["s"]);
    assert!((3.5..4.5).contains(&ratio), "{count:?}");
    assert_eq!(UNSEEN_WEIGHT, 4);

    // recent left out until all are recent
    let many = c(&[("a", false), ("b", true), ("c", false), ("d", true), ("e", false)]);
    let recent = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    for r in 0..200 {
        let one = pick(&many, &recent, r).unwrap();
        assert!(one == "d" || one == "e", "{one:?}");
    }
    let all_recent: Vec<String> = many.iter().map(|(n, _)| n.clone()).collect();
    assert!(pick(&many, &all_recent, 7).is_some(), "everything recent still picks");

    // none from none
    assert_eq!(pick(&[], &[], 7), None);

    // same rand, same pick; another rand, another pick somewhere
    assert_eq!(pick(&many, &recent, 42), pick(&many, &recent, 42));
    assert!((0..50).any(|r| pick(&many, &[], r) != pick(&many, &[], r + 1)));
    // every one can come up
    let seen: BTreeSet<_> = (0..500).filter_map(|r| pick(&many, &[], r)).collect();
    assert_eq!(seen.len(), 5);
}

#[test]
fn surprise_candidates_seen() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library("plain", &data);
    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    lib.sync().unwrap();
    let listed: BTreeSet<String> = lib
        .galleries()
        .unwrap()
        .into_iter()
        .filter(|g| g.count > 0)
        .map(|g| g.name)
        .collect();
    let seen = SeenWriter::default();
    seen.gallery("alpha");
    seen.flush(&lib).unwrap();
    let cands = lib.surprise_candidates().unwrap();
    assert_eq!(cands.iter().map(|(n, _)| n.clone()).collect::<BTreeSet<_>>(), listed);
    for (name, was_seen) in &cands {
        assert_eq!(*was_seen, name == "alpha", "{name}");
    }
}
