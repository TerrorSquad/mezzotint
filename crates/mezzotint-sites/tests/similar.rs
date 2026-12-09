//! The Rust API's own promises: bit counts, and which picture `nearest` picks.

use mezzotint_sites::similar::{distance, nearest};

#[test]
fn distance_counts_differing_bits() {
    assert_eq!(distance("0000000000000000", "ffffffffffffffff"), 64);
    assert_eq!(distance("3c3c3c3c3c3c3c3c", "3c3c3c3c3c3c3c3d"), 1);
    assert_eq!(distance("8000000000000001", "0000000000000000"), 2);
    // JS reads an empty half as NaN, which counts as 0
    assert_eq!(distance("", "0000000f"), 4);
}

struct Picture {
    hash: &'static str,
}

fn by(p: &Picture) -> &str {
    p.hash
}

#[test]
fn nearest_takes_the_closest_first_and_skips_flat_pictures() {
    let pictures = [
        "0000000000000003",
        "3c3c3c3c3c3c3cff",
        "3c3c3c3c3c3c3c3d",
        "3c3c3c3c3c3c3c3e",
    ]
    .map(|hash| Picture { hash });
    let found = |hash, upto, from: &[Picture]| nearest(hash, from, upto, by).map(|p| p.hash);
    assert_eq!(found("3c3c3c3c3c3c3c3c", 6, &pictures), Some("3c3c3c3c3c3c3c3d"));
    assert_eq!(found("3c3c3c3c3c3c3c3c", 0, &pictures), None);
    // a flat picture is never a match, even at any distance
    assert_eq!(found("3c3c3c3c3c3c3c3c", 64, &pictures[..1]), None);
    // nor is a flat hash looked up
    assert_eq!(found("0000000000000006", 64, &pictures), None);
}
