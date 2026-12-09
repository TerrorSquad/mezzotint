//! JS string indexing in Rust.
//!
//! JS strings are indexed in UTF-16 code units; Rust `str` in UTF-8 bytes. Offsets the site rules count must use
//! these helpers, or non-ASCII text gets wrong results silently.

#![forbid(unsafe_code)]

/// The UTF-16 code units of `s`, as JS sees the string.
pub fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// JS `slice` on code units, exactly: `units[start..end]`, clamped to the string, a lone
/// surrogate kept.
pub fn slice_units(units: &[u16], start: usize, end: usize) -> &[u16] {
    let end = end.min(units.len());
    let start = start.min(end);
    &units[start..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_js_indexing() {
        assert_eq!(units("a👍b").len(), 4);
        // A cut surrogate pair: JS keeps the half, `slice_units` too.
        assert_eq!(slice_units(&units("😀"), 0, 1), &[0xD83D]);
        assert_eq!(slice_units(&units("a👍b"), 3, 9), &units("b")[..]);
    }
}
