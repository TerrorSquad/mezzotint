//! How far apart two dHashes are (`distance`) and which saved picture is nearest (`nearest`), for skipping
//! similar pictures. The arithmetic follows JS (`parseInt(…, 16)` on each half, then 32-bit `^` and a float-fed
//! popcount), so odd text in a saved `hashes.json` gives the answer it always gave.

use crate::util::jsparse::is_js_space;

/// JS `parseInt(units, 16)`: leading whitespace, a sign, an optional `0x`, then hex digits (NaN for none),
/// rounded to the nearest double as V8 does.
fn parse_hex(units: &[u16]) -> f64 {
    let mut s = units;
    while let Some((&u, rest)) = s.split_first() {
        if !char::from_u32(u32::from(u)).is_some_and(is_js_space) {
            break;
        }
        s = rest;
    }
    let mut negative = false;
    if let Some((&u, rest)) = s.split_first()
        && (u == u16::from(b'-') || u == u16::from(b'+'))
    {
        negative = u == u16::from(b'-');
        s = rest;
    }
    if s.len() >= 2 && s[0] == u16::from(b'0') && (s[1] == u16::from(b'x') || s[1] == u16::from(b'X')) {
        s = &s[2..];
    }
    let digits: Vec<u64> = s
        .iter()
        .map_while(|&u| char::from_u32(u32::from(u)).and_then(|c| c.to_digit(16)).map(u64::from))
        .collect();
    if digits.is_empty() {
        return f64::NAN;
    }
    let significant = &digits[digits.iter().position(|&d| d != 0).unwrap_or(digits.len())..];
    let value = if significant.len() <= 16 {
        // u64 to f64 rounds to nearest, ties to even, as V8 does
        significant.iter().fold(0u64, |m, &d| (m << 4) | d) as f64
    } else {
        // The first 64 bits, with any later non-zero digit kept as a sticky bit so rounding still sees it.
        let mut m = significant[..16].iter().fold(0u64, |m, &d| (m << 4) | d);
        if significant[16..].iter().any(|&d| d != 0) {
            m |= 1;
        }
        let shift = i32::try_from(4 * (significant.len() - 16)).unwrap_or(i32::MAX);
        m as f64 * 2f64.powi(shift)
    };
    if negative { -value } else { value }
}

/// JS ToUint32.
fn to_u32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    x.trunc().rem_euclid(4_294_967_296.0) as u32
}

/// `popcount(n)` with a JS number in: its first step subtracts in floating point, which can round
/// when `n` is huge (a long run of hex digits), so it is kept as JS runs it.
fn popcount(n: f64) -> u32 {
    let n = n - f64::from((to_u32(n) >> 1) & 0x5555_5555);
    let n = to_u32(n);
    let n = (n & 0x3333_3333) + ((n >> 2) & 0x3333_3333);
    let n = (n + (n >> 4)) & 0x0f0f_0f0f;
    (u64::from(n) * 0x0101_0101) as u32 >> 24
}

/// The halves `h.slice(0, 8)` and `h.slice(8)`, in UTF-16 units as JS slices them.
fn halves(h: &str) -> (f64, f64) {
    let units: Vec<u16> = h.encode_utf16().collect();
    let cut = units.len().min(8);
    (parse_hex(&units[..cut]), parse_hex(&units[cut..]))
}

/// How many bits two hashes differ in.
pub fn distance(a: &str, b: &str) -> u32 {
    let ((a0, a1), (b0, b1)) = (halves(a), halves(b));
    popcount(f64::from(to_u32(a0) ^ to_u32(b0))) + popcount(f64::from(to_u32(a1) ^ to_u32(b1)))
}

/// How many bits a hash has set: flat pictures (2 or fewer) all look alike.
pub(crate) fn bits(h: &str) -> u32 {
    let (hi, lo) = halves(h);
    popcount(hi) + popcount(lo)
}

/// The picture closest to `hash`, if one is within `threshold` bits; the first one wins a tie. Pictures with
/// 2 or fewer set bits are left out, on either side.
pub fn nearest<'a, T>(hash: &str, pictures: &'a [T], threshold: u32, hash_of: impl Fn(&T) -> &str) -> Option<&'a T> {
    if bits(hash) <= 2 {
        return None;
    }
    pictures
        .iter()
        .map(|p| (distance(hash, hash_of(p)), p))
        .filter(|&(d, p)| d <= threshold && bits(hash_of(p)) > 2)
        .min_by_key(|&(d, _)| d)
        .map(|(_, p)| p)
}
