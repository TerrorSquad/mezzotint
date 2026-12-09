//! Address helpers more than one module needs: the site of an address, small (thumbnail) folders, gallery keys,
//! list pages, and the JS string and number parsing they lean on.

#![forbid(unsafe_code)]

pub mod jsparse;
pub mod list_pages;

pub use list_pages::{LIST_PAGES, ListPage, list_id_of, list_label_of, list_page_named, list_page_of, query_get};

use std::net::IpAddr;
use std::sync::LazyLock;

/// `siteOf`: the best guess at the registrable domain, so www.nasa.gov and
/// science.nasa.gov count as one site. Short second-level labels (co.uk, com.au) keep a third label.
pub fn site_of(url: &str) -> Result<String, String> {
    let u = url::Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
    // JS's `hostname`: brackets kept around IPv6, empty when there is no host (file:, mailto:)
    let host = u.host_str().unwrap_or("");
    // an address is its own site, not "0.1"
    if host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .is_ok()
    {
        return Ok(host.to_string());
    }
    let labels: Vec<&str> = host.split('.').collect();
    let n = labels.len();
    let keep = if n >= 3 && labels[n - 2].len() <= 3 && labels[n - 1].len() == 2 {
        3
    } else {
        2
    };
    Ok(labels[n.saturating_sub(keep)..].join("."))
}

/// Scraper's `folders`: the folders in a URL's path, not the file name (`pathname.split('/').slice(0, -1)`).
/// A URL with no path (mailto:) has an empty pathname, so no folders. `Err("Invalid URL")` as `new URL`.
pub fn folders(url: &str) -> Result<Vec<String>, String> {
    let u = url::Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
    let mut parts: Vec<String> = u.path().split('/').map(str::to_string).collect();
    parts.pop();
    Ok(parts)
}

/// Scraper's `SMALL_DIR`: a folder that marks a small copy. JS's /i without the u flag folds ASCII only,
/// which eq_ignore_ascii_case matches.
pub fn is_small_dir(dir: &str) -> bool {
    [
        "mini",
        "thumb",
        "thumbs",
        "thumbnail",
        "small",
        "medium",
        "preview",
        "sm",
        "xs",
    ]
    .iter()
    .any(|w| dir.eq_ignore_ascii_case(w))
}

/// `smallAddress`: a folder in the path (not the file name) is one that
/// marks a small copy: mini, thumb(s), thumbnail, small, medium, preview, sm, xs. `Err("Invalid URL")` as `new URL`.
pub fn small_address(url: &str) -> Result<bool, String> {
    Ok(folders(url)?.iter().any(|d| is_small_dir(d)))
}

static NUMBERED: LazyLock<regex::Regex> = LazyLock::new(|| {
    // ASCII-only folding and digits, as JS's /i and \d without the u flag
    regex::Regex::new(r"(?i-u)/(?:pictures|gallery|galleries|album|albums|photos|pics|set|sets|g)/([0-9]+)(?:/|$)")
        .expect("a fixed pattern")
});

/// `galleryKey`: a gallery's number on its site, when its address has one
/// after a word that names galleries, as "<site> <n>". Sites show one gallery at several addresses
/// (/pictures/7?gid=1, /gallery/7), and they are one gallery. None for an invalid address.
pub fn gallery_key(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let n = NUMBERED.captures(u.path())?.get(1)?.as_str();
    Some(format!("{} {n}", site_of(url).ok()?))
}

#[cfg(test)]
mod tests {
    use super::{gallery_key, site_of, small_address};

    #[test]
    fn small_addresses() {
        assert!(small_address("https://a.com/images/mini/x.jpg").unwrap());
        assert!(small_address("https://a.com/Thumbs/x.jpg").unwrap());
        assert!(small_address("https://a.com/xs/b/x.jpg").unwrap());
        assert!(!small_address("https://a.com/images/full/x.jpg").unwrap());
        // the file name is not a folder
        assert!(!small_address("https://a.com/images/mini").unwrap());
        assert!(!small_address("https://a.com/small.jpg").unwrap());
        assert!(!small_address("https://a.com").unwrap());
        assert_eq!(small_address("nope").unwrap_err(), "Invalid URL");
    }

    #[test]
    fn sites() {
        assert_eq!(site_of("https://shop.example.co.uk/x").unwrap(), "example.co.uk");
        assert_eq!(site_of("https://example.co.uk/").unwrap(), "example.co.uk");
        assert_eq!(site_of("https://www.nasa.gov/x").unwrap(), "nasa.gov");
        assert_eq!(site_of("https://[::1]:8080/").unwrap(), "[::1]");
        assert_eq!(site_of("http://127.0.0.1:3000/").unwrap(), "127.0.0.1");
        // WHATWG reads 0x7f.0.0.1 as an IPv4 address
        assert_eq!(site_of("http://0x7f.0.0.1/").unwrap(), "127.0.0.1");
        assert_eq!(site_of("https://www.bücher.de/").unwrap(), "xn--bcher-kva.de");
        assert_eq!(site_of("http://localhost/").unwrap(), "localhost");
        assert_eq!(site_of("file:///etc/passwd").unwrap(), "");
        assert_eq!(site_of("not a url").unwrap_err(), "Invalid URL");
        assert_eq!(site_of("").unwrap_err(), "Invalid URL");
    }

    #[test]
    fn gallery_keys() {
        let k = |u| gallery_key(u);
        assert_eq!(k("https://www.example.com/gallery/12/"), Some("example.com 12".into()));
        assert_eq!(k("https://example.com/Pictures/7?gid=1"), Some("example.com 7".into()));
        assert_eq!(k("https://example.co.uk/g/99"), Some("example.co.uk 99".into()));
        assert_eq!(k("https://example.com/gallery/9x"), None);
        assert_eq!(k("https://example.com/xgallery/9"), None);
        // Arabic-Indic digits are not \d without the u flag
        assert_eq!(k("https://example.com/set/\u{663}"), None);
        assert_eq!(k("https://example.com/gallery"), None);
        assert_eq!(k("nope"), None);
    }
}
