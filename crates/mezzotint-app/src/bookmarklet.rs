//! The "Send to Mezzotint" bookmarklet: a small script that opens `mezzotint://send?urls=` with the addresses it
//! picks from the page. On a gallery page it sends that page; on a page
//! that lists galleries it sends every same-site link that looks like the gallery pattern, in page order; on any
//! other page, a favourites folder or an organizer it sends the page itself. Nothing downloads until a click here.

use std::fmt::Write as _;

/// Where the bookmarklet sends the browser; the addresses follow, joined by spaces and percent-encoded.
pub const TARGET: &str = "mezzotint://send?urls=";
/// The engine's own default and pattern rule, so the bookmarklet and a listing read pick the same links. Its
/// escapes (`regex::escape`) are identity escapes in a JavaScript `RegExp` without the `u` flag, as the script builds it.
pub use mezzotint_core::download::sites::{DEFAULT_GALLERY_PATTERN as DEFAULT_PATTERN, gallery_pattern};

/// The JS source text of each list page's path regex and its `needs`, one row per `LIST_PAGES` row. The port's Rust
/// regexes use another syntax, so these are written out by hand; a test keeps the two lists in step.
pub(crate) const LIST_SOURCES: [(&str, &[&str]); 2] = [
    (r"^\/showfavorites\.php$", &["userid", "folderid"]),
    (r"^\/organizer\/(\d+)(?:\/[^/]*)?\/?$", &[]),
];

/// JS's `encodeURIComponent`: everything but `A-Z a-z 0-9 - _ . ! ~ * ' ( )` as percent-encoded UTF-8.
#[must_use]
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// A JS literal for `value`. Strings and string lists always serialize: an empty result would be a script with a
/// missing regex, so a failure here is a bug, not a case to hide.
fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("strings serialize")
}

/// The longest gallery pattern kept: a real one is a few dozen characters, and the whole bookmarklet has to fit in a
/// bookmark's address.
pub const MAX_PATTERN: usize = 512;

/// The pattern as remembered: at most `MAX_PATTERN` characters, the rest dropped.
#[must_use]
pub fn capped(pattern: &str) -> String {
    pattern.chars().take(MAX_PATTERN).collect()
}

/// `bookmarkletCode`: the `javascript:` address to save as a bookmark; an empty pattern means the default.
#[must_use]
pub fn bookmarklet_code(pattern: &str) -> String {
    let re = json(&gallery_pattern(if pattern.is_empty() {
        DEFAULT_PATTERN
    } else {
        pattern
    }));
    let lists = json(&LIST_SOURCES);
    let js = format!(
        "(()=>{{const re=new RegExp({re}),at=u=>u.pathname+u.search,o=location.origin,q=new URLSearchParams(location.search);let l=[];if(!re.test(at(location))&&!{lists}.some(([p,n])=>new RegExp(p,'i').test(location.pathname)&&n.every(k=>q.get(k))))l=[...new Set([...document.querySelectorAll('a[href]')].map(a=>{{try{{const u=new URL(a.href);return u.origin===o&&re.test(at(u))?u.origin+at(u):''}}catch(e){{return''}}}}).filter(Boolean))];location.href={target}+encodeURIComponent((l.length?l:[location.href]).join(' '))}})()",
        target = json(&TARGET)
    );
    format!("javascript:{}", encode_uri_component(&js))
}

/// `extension/gallery.js`: the default gallery pattern and the list pages as two constants, for the browser extension
/// (which can't know the owner's own pattern). A test keeps the committed file equal to this text.
#[must_use]
pub fn extension_constants() -> String {
    format!(
        "const GALLERY = {};\nconst LISTS = {};\n",
        json(&gallery_pattern(DEFAULT_PATTERN)),
        json(&LIST_SOURCES)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mezzotint_core::ports::list_pages::LIST_PAGES;
    use regex::Regex;

    fn matches(pattern: &str, path: &str) -> bool {
        Regex::new(&gallery_pattern(pattern)).unwrap().is_match(path)
    }

    #[test]
    fn gallery_pattern_table() {
        for ok in ["/gallery/1", "/gallery/12345", "/gallery/7/"] {
            assert!(matches("/gallery/{id}", ok), "{ok}");
        }
        for no in [
            "/gallery/",
            "/gallery/abc",
            "/gallery/12/photos",
            "/galleryx/1",
            "/en/gallery/1",
        ] {
            assert!(!matches("/gallery/{id}", no), "{no}");
        }
        assert!(matches("/album.php?id={id}", "/album.php?id=42"));
        assert!(!matches("/album.php?id={id}", "/album.php?id=42&x=1"));
        assert!(!matches("/album.php?id={id}", "/albumXphp?id=42"), "the dot is a dot");
        assert_eq!(gallery_pattern("  /g/{id}  "), r"^/g/\d+/?$");
        assert_eq!(gallery_pattern("a.b{id}c"), r"^a\.b\d+c/?$");
    }

    #[test]
    fn list_sources_cover_list_pages() {
        assert_eq!(LIST_SOURCES.len(), LIST_PAGES.len());
        for ((_, needs), page) in LIST_SOURCES.iter().zip(LIST_PAGES.iter()) {
            assert_eq!(*needs, page.needs, "{}", page.what);
        }
    }

    #[test]
    fn capped_at_max() {
        assert_eq!(capped("/gallery/{id}"), "/gallery/{id}");
        let long = "é".repeat(MAX_PATTERN + 10);
        assert_eq!(capped(&long).chars().count(), MAX_PATTERN);
    }

    #[test]
    fn encode_uri_component_table() {
        let kept = "AZaz09-_.!~*'()";
        assert_eq!(encode_uri_component(kept), kept);
        assert_eq!(encode_uri_component(" %#&é"), "%20%25%23%26%C3%A9");
        assert_eq!(encode_uri_component("\u{1F600}"), "%F0%9F%98%80");
    }
}
