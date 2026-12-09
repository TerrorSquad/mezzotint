//! dHash against the expected hashes of the pictures in tests/dhash-cases (cases.jsonl: libvips' hashes, from the
//! sharp version on its first line; dhash.rs follows those steps). A case with a `gap` is a known difference, shown
//! but not held to the tolerance.

use stillroom_sites::dhash::dhash;

const CASES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/dhash-cases");

fn bits_apart(a: &str, b: &str) -> u32 {
    let n = |h: &str| u64::from_str_radix(h, 16).unwrap_or_else(|e| panic!("{h}: {e}"));
    (n(a) ^ n(b)).count_ones()
}

/// At least this many pictures: a cases.jsonl cut short must not pass with nothing checked.
const MIN_CASES: usize = 33;

fn cases() -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(format!("{CASES}/cases.jsonl")).expect("cases.jsonl");
    let mut lines = text
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("a case"));
    // the first line names the sharp version that hashed them
    lines.next().expect("the sharp version line");
    lines.collect()
}

#[test]
fn matches_expected_hashes_within_tolerance() {
    let cases = cases();
    assert!(cases.len() >= MIN_CASES, "only {} cases in cases.jsonl", cases.len());
    let mut distances = Vec::new();
    let mut over = Vec::new();
    for case in &cases {
        let (file, want) = (
            case["file"].as_str().expect("file"),
            case["hash"].as_str().expect("hash"),
        );
        let bytes = std::fs::read(format!("{CASES}/{file}")).expect("the picture");
        let got = dhash(&bytes).unwrap_or_else(|e| panic!("{file}: {e}"));
        let d = bits_apart(&got, want);
        if let Some(gap) = case["gap"].as_str() {
            println!("{d:2} bits  {file}  known gap: {gap}");
            continue;
        }
        println!("{d:2} bits  {file}  (want {want}, got {got})");
        if d > 2 {
            over.push(file.to_owned());
        }
        distances.push(d);
    }
    let mean = f64::from(distances.iter().sum::<u32>()) / distances.len() as f64;
    println!("mean {mean:.2} bits over {} cases", distances.len());
    assert!(over.is_empty(), "more than 2 bits from the expected hash: {over:?}");
}

#[test]
fn unreadable_bytes_are_an_error() {
    assert!(matches!(
        dhash(b"not a picture"),
        Err(stillroom_sites::dhash::DhashError::Decode(_))
    ));
}

#[test]
fn pictures_past_the_cap_are_refused_before_decoding() {
    // a GIF that says it is 65535×65535 (4.3 billion pixels), with no pixels behind it
    let mut gif = b"GIF89a".to_vec();
    gif.extend([0xff, 0xff, 0xff, 0xff, 0, 0, 0]);
    gif.extend([0x2c, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0, 2, 2, 0x4c, 0x01, 0, 0x3b]);
    let err = dhash(&gif).expect_err("refused");
    assert!(err.to_string().contains("more than"), "{err}");
}
