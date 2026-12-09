//! Gallery names: a gallery's key on its site, and a free folder name.

use crate::utf16::{slice_units, units};

/// A gallery's number on its site, as "<site> <n>" (see `crate::util::gallery_key`).
pub fn gallery_key(url: &str) -> Option<String> {
    crate::util::gallery_key(url)
}

/// Two addresses of one gallery: the same address, or the same site and gallery number.
pub fn same_gallery(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let k = gallery_key(a);
    k.is_some() && k == gallery_key(b)
}

/// `freeName`: `base`, or base-2, base-3...,
/// the first that `taken` doesn't claim. `taken` stands for "a folder has it, or another download does".
/// `own` is a gallery's own name: it may keep it. The base is cut to `80 - suffix` UTF-16 units, as JS does,
/// and trailing dashes are dropped before the suffix.
pub fn free_name(base: &str, own: Option<&str>, taken: impl Fn(&str) -> bool) -> String {
    let base = units(base);
    let own = own.map(units);
    for i in 1usize.. {
        let end = if i == 1 { String::new() } else { format!("-{i}") };
        let cut = slice_units(&base, 0, 80usize.saturating_sub(end.len()));
        let keep = cut.iter().rposition(|&u| u != u16::from(b'-')).map_or(0, |p| p + 1);
        let mut name = cut[..keep].to_vec();
        name.extend(end.encode_utf16());
        let text = String::from_utf16_lossy(&name);
        if own.as_deref() == Some(name.as_slice()) || !taken(&text) {
            return text;
        }
    }
    unreachable!("the loop only ends by returning")
}
