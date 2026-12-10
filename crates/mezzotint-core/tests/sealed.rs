#![allow(clippy::unwrap_used, clippy::cast_possible_truncation)]
use crate::common;

use mezzotint_core::sealed::*;
use proptest::prelude::*;
use std::io;

pub(crate) const KEY: [u8; 32] = [7; 32];
const SIZES: [usize; 6] = [0, 1, 65535, 65536, 65537, 200_000];

pub(crate) fn plain(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

#[test]
fn round_trip_sizes() {
    for n in SIZES {
        let s = seal(&plain(n), &KEY);
        assert_eq!(s.len() as u64, sealed_size(n as u64));
        assert_eq!(unseal(&s, &KEY).unwrap(), plain(n), "size {n}");
    }
    assert_eq!(seal(&[], &KEY).len(), 56);
}

#[test]
fn plain_size_inverts() {
    for n in SIZES {
        assert_eq!(plain_size(sealed_size(n as u64)).unwrap(), n as u64);
    }
}

#[test]
fn rejects_invalid_sizes() {
    for n in [0, 39, 40, 41, 55, 40 + 65552 + 5, 40 + 65552 + 16] {
        assert_eq!(plain_size(n), Err(SealedError::BadSize), "{n}");
    }
}

#[test]
fn flipped_byte_fails() {
    let mut s = seal(&plain(1000), &KEY);
    s[60] ^= 1;
    assert_eq!(unseal(&s, &KEY), Err(SealedError::Damaged));
}

#[test]
fn truncated_fails() {
    let s = seal(&plain(200_000), &KEY);
    assert!(unseal(&s[..s.len() - 1], &KEY).is_err());
    // Dropping the whole last chunk leaves a valid size but the old chunk is no longer last.
    assert!(unseal(&s[..HEADER_BYTES + 3 * (CHUNK + TAG_BYTES)], &KEY).is_err());
}

#[test]
fn swapped_chunks_fail() {
    let mut s = seal(&plain(3 * CHUNK), &KEY);
    let stored = CHUNK + TAG_BYTES;
    let a = s[HEADER_BYTES..HEADER_BYTES + stored].to_vec();
    let b = s[HEADER_BYTES + stored..HEADER_BYTES + 2 * stored].to_vec();
    s[HEADER_BYTES..HEADER_BYTES + stored].copy_from_slice(&b);
    s[HEADER_BYTES + stored..HEADER_BYTES + 2 * stored].copy_from_slice(&a);
    assert_eq!(unseal(&s, &KEY), Err(SealedError::Damaged));
}

#[test]
fn empty_final_chunk_after_full_fails() {
    let mut s = seal(&plain(CHUNK), &KEY);
    s.extend_from_slice(&[0; TAG_BYTES]);
    assert!(unseal(&s, &KEY).is_err());
}

#[test]
fn wrong_key_fails() {
    let s = seal(&plain(10), &KEY);
    assert!(unseal(&s, &[8; 32]).is_err());
    assert_eq!(unseal(b"plain text", &KEY), Err(SealedError::NotSealed));
}

fn range(s: &[u8], start: u64, end: u64) -> Vec<u8> {
    let read = |off: u64, buf: &mut [u8]| -> io::Result<()> {
        let off = off as usize;
        buf.copy_from_slice(s.get(off..off + buf.len()).ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    };
    open_range(read, s.len() as u64, &KEY, start, end).unwrap()
}

#[test]
fn range_matches_plain() {
    let p = plain(200_000);
    let s = seal(&p, &KEY);
    for (a, b) in [
        (0, 0),
        (65535, 65535),
        (65535, 65536),
        (65536, 65536),
        (65535, 131_072),
        (0, 199_999),
        (199_999, 500_000),
    ] {
        let want = &p[a as usize..=(b as usize).min(p.len() - 1)];
        assert_eq!(range(&s, a, b), want, "{a}-{b}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn range_proptest(n in 1usize..300_000, a in 0u64..300_000, len in 0u64..150_000) {
        let p = plain(n);
        let s = seal(&p, &KEY);
        let b = a + len;
        let got = range(&s, a, b);
        let want = if a as usize >= n { &[][..] } else { &p[a as usize..=(b as usize).min(n - 1)] };
        prop_assert_eq!(got, want);
    }
}

/// Files sealed earlier (tests/fixtures/sealed-<size>.bin, under KEY, by `fixtures_write`) still open: the format is fixed.
#[test]
fn existing_seals_open() {
    for n in [0, 1, 65536, 65537] {
        let sealed = std::fs::read(common::fixture(&format!("sealed-{n}.bin"))).unwrap();
        assert_eq!(unseal(&sealed, &KEY).unwrap(), plain(n), "size {n}");
        assert_eq!(sealed.len() as u64, sealed_size(n as u64));
    }
}
