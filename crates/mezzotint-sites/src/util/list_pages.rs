//! Pages that list galleries, or photos of galleries, over several pages (a favourites folder, an organizer).
//!
//! The patterns are matched against a parsed address's path, which the URL parser has percent-encoded to
//! ASCII, so Rust's Unicode `(?i)` and JS's ASCII-only `/i` agree on every input they can see.

use std::sync::LazyLock;

use regex::Regex;

/// One kind of list page (a `LIST_PAGES` row).
#[derive(Debug)]
pub struct ListPage {
    /// What it is called, which also names the row ("favourites folder", "organizer").
    pub what: &'static str,
    /// What names its file and key besides its numbers ("" : nothing).
    pub tag: &'static str,
    /// Its path; the numbers in its parentheses name the list.
    pub path: Regex,
    /// The query parameters that name it too (each must have a value).
    pub needs: &'static [&'static str],
    /// What its photo links' paths look like.
    pub photo: Regex,
    /// Its pages count from 0 (else from 1, unless its links show page=0).
    pub zero: bool,
}

fn re(source: &str) -> Regex {
    // the patterns are fixed, so a bad one is a bug caught by the tests below
    Regex::new(source).expect("a fixed pattern")
}

/// `LIST_PAGES`, in the same order (the first that fits wins).
pub static LIST_PAGES: LazyLock<[ListPage; 2]> = LazyLock::new(|| {
    [
        ListPage {
            what: "favourites folder",
            tag: "",
            path: re(r"(?i)^/showfavorites\.php$"),
            needs: &["userid", "folderid"],
            photo: re(r"(?i)^/photo/[0-9]+(?:/|$)"),
            zero: false,
        },
        ListPage {
            what: "organizer",
            tag: "organizer",
            // /organizer/123/its-name: the number names it, whatever name follows
            path: re(r"(?i)^/organizer/([0-9]+)(?:/[^/]*)?/?$"),
            needs: &[],
            photo: re(r"(?i)^/photo/[0-9]+(?:/|$)"),
            zero: true,
        },
    ]
});

/// JS's `new URL(url)`.
fn parse(url: &str) -> Result<url::Url, String> {
    url::Url::parse(url).map_err(|_| "Invalid URL".to_string())
}

/// JS's `searchParams.get(k)`: the first value of `k`, decoded.
pub fn query_get(u: &url::Url, k: &str) -> Option<String> {
    u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned())
}

/// `listPageOf`: the kind of list page an address is, or `None` (not http(s), not one of them, or not an
/// address at all).
pub fn list_page_of(url: &str) -> Option<&'static ListPage> {
    let u = url::Url::parse(url).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    LIST_PAGES
        .iter()
        .find(|p| p.path.is_match(u.path()) && p.needs.iter().all(|k| query_get(&u, k).is_some_and(|v| !v.is_empty())))
}

/// `listPageNamed`: the row called `what`.
pub fn list_page_named(what: &str) -> Option<&'static ListPage> {
    LIST_PAGES.iter().find(|p| p.what == what)
}

/// The query parameters that page a list (any case): never part of which list it is.
pub const PAGING: &[&str] = &["page", "p", "pg", "start", "offset"];

/// What names one list of its kind: its tag, its whole path (a trailing slash dropped) and every query parameter
/// but the paging ones, sorted. Two addresses differing anywhere else are two lists. `Err("Invalid URL")`.
pub fn list_id_of(url: &str, kind: &ListPage) -> Result<Vec<String>, String> {
    let u = parse(url)?;
    let mut id: Vec<String> = Vec::new();
    if !kind.tag.is_empty() {
        id.push(kind.tag.to_string());
    }
    let path = u.path();
    id.push(
        path.strip_suffix('/')
            .filter(|p| !p.is_empty())
            .unwrap_or(path)
            .to_string(),
    );
    let mut query: Vec<String> = u
        .query_pairs()
        .filter(|(k, _)| !PAGING.iter().any(|p| k.eq_ignore_ascii_case(p)))
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    query.sort();
    id.extend(query);
    Ok(id)
}

/// `listLabelOf`: the list in words, "userid 1, folderid 2" or "organizer 123". A missing parameter reads
/// "null", as JS's template string does. `Err("Invalid URL")` as JS.
pub fn list_label_of(url: &str, kind: &ListPage) -> Result<String, String> {
    let u = parse(url)?;
    if !kind.needs.is_empty() {
        let parts: Vec<String> = kind
            .needs
            .iter()
            .map(|k| format!("{k} {}", query_get(&u, k).unwrap_or_else(|| "null".into())))
            .collect();
        return Ok(parts.join(", "));
    }
    let n = kind
        .path
        .captures(u.path())
        .and_then(|c| c.get(1))
        .map_or("", |m| m.as_str());
    Ok(format!("{} {n}", kind.what))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_ids_and_labels() {
        let f = list_page_of("https://a.example/showfavorites.php?userid=1&folderid=2").unwrap();
        assert_eq!(f.what, "favourites folder");
        assert!(list_page_of("https://a.example/showfavorites.php?userid=&folderid=2").is_none());
        let o = list_page_of("https://a.example/ORGANIZER/12/name/").unwrap();
        assert_eq!(
            list_id_of("https://a.example/organizer/12/x/?page=2", o).unwrap(),
            ["organizer", "/organizer/12/x"]
        );
        // every parameter but the paging ones, sorted: a page 2 is the same list, another parameter another
        assert_eq!(
            list_id_of(
                "https://a.example/showfavorites.php?folderid=2&Page=3&userid=1&start=9",
                f
            )
            .unwrap(),
            ["/showfavorites.php", "folderid=2", "userid=1"]
        );
        assert_ne!(
            list_id_of("https://a.example/showfavorites.php?userid=1&folderid=2&list=9", f),
            list_id_of("https://a.example/showfavorites.php?userid=1&folderid=2", f)
        );
        assert_eq!(
            list_label_of("https://a.example/organizer/12", o).unwrap(),
            "organizer 12"
        );
        assert_eq!(
            list_label_of("https://a.example/x?userid=1", f).unwrap(),
            "userid 1, folderid null"
        );
        assert_eq!(list_id_of("nope", f), Err("Invalid URL".to_string()));
        assert!(list_page_of("ftp://a.example/organizer/1").is_none());
        assert_eq!(list_page_named("organizer").map(|p| p.zero), Some(true));
    }
}
