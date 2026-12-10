//! What a favourites folder's or organizer's pages link. Pages are read with html5ever (`scraper`), walking the
//! tree in document order.

use std::sync::LazyLock;

use crate::util::jsparse::is_js_space;
use crate::util::{ListPage, list_page_of, query_get, site_of};
use regex::Regex;
use scraper::{ElementRef, Html};
use serde::{Deserialize, Serialize};

/// A gallery a page links: its address as `/gallery/N` on its host, and the text of a link to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gallery {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// What a list holds: galleries it links itself, or photos to open for theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Holds {
    Galleries,
    Photos,
}

impl Holds {
    fn name(self) -> &'static str {
        match self {
            Holds::Galleries => "galleries",
            Holds::Photos => "photos",
        }
    }
}

/// A photo a list page links: its key (site + `/photo/N`) and the link itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Photo {
    pub key: String,
    pub url: String,
}

/// What one page of a list links (`folderPageLinks`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderPage {
    /// Its links show page=0: the list counts its pages from 0.
    pub zero: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
    pub galleries: Vec<Gallery>,
    pub photos: Vec<Photo>,
    /// The links that are pages of this list, in page order (not deduplicated).
    pub pages: Vec<String>,
}

static GALLERY_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^/gallery/([0-9]+)(?:/|$)").expect("a fixed pattern"));

/// `linkOn`: a link on a page as an http(s) address on the page's own site, without its fragment. An empty
/// href is no link (JS's falsy ''), though one of spaces is the page itself.
fn link_on(href: &str, base: &str) -> Option<url::Url> {
    if href.is_empty() {
        return None;
    }
    let base = url::Url::parse(base).ok()?;
    let mut u = base.join(href.trim_matches(is_js_space)).ok()?;
    if !matches!(u.scheme(), "http" | "https") || site_of(u.as_str()).ok()? != site_of(base.as_str()).ok()? {
        return None;
    }
    u.set_fragment(None);
    Some(u)
}

/// `galleryAt`: a link to a gallery, /gallery/N… or /gallery.php?gid=N, as /gallery/N on that host.
fn gallery_at(u: &url::Url) -> Option<String> {
    let n = match GALLERY_PATH.captures(u.path()) {
        Some(c) => Some(c[1].to_string()),
        None if u.path().eq_ignore_ascii_case("/gallery.php") => query_get(u, "gid"),
        None => None,
    }?;
    // JS's \d is ASCII
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("{}/gallery/{n}", u.origin().ascii_serialization()))
}

/// `linkText`: the link's title, else its text (script and style text too, as cheerio), on one line.
fn link_text(a: ElementRef<'_>) -> String {
    let raw = match a.attr("title") {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => a.text().collect(),
    };
    raw.split(is_js_space)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// cheerio's `$('a[href]')` with each one's address on the page (`linkOn`), in document order.
fn links<'a>(doc: &'a Html, page_url: &str) -> Vec<(url::Url, ElementRef<'a>)> {
    doc.tree
        .root()
        .descendants()
        .filter_map(ElementRef::wrap)
        .filter(|e| e.value().name() == "a")
        .filter_map(|a| {
            let href = a.attr("href")?;
            link_on(href, page_url).map(|l| (l, a))
        })
        .collect()
}

/// `galleryOnPage`: the photo's gallery on its page. A page linking several galleries (a "more galleries"
/// box beside its own) gives the one linked most often (its breadcrumb, title and back link), the first on a
/// tie, named by the first link to it that has text.
pub fn gallery_on_page(html: &str, page_url: &str) -> Option<Gallery> {
    let doc = Html::parse_document(html);
    // in the order first linked, as JS's Map
    let mut found: Vec<(String, usize, Vec<String>)> = Vec::new();
    for (l, a) in links(&doc, page_url) {
        let Some(url) = gallery_at(&l) else { continue };
        let i = match found.iter().position(|g| g.0 == url) {
            Some(i) => i,
            None => {
                found.push((url, 0, Vec::new()));
                found.len() - 1
            }
        };
        found[i].1 += 1;
        let text = link_text(a);
        if !text.is_empty() {
            found[i].2.push(text);
        }
    }
    let mut best: Option<&(String, usize, Vec<String>)> = None;
    for g in &found {
        if best.is_none_or(|b| g.1 > b.1) {
            best = Some(g);
        }
    }
    let (url, _, texts) = best?;
    Some(Gallery {
        url: url.clone(),
        title: texts.first().cloned(),
    })
}

/// `folderPageLinks` with `holds` as JS sees it: any string (callers may pass others). Returns the
/// page and the `holds` it ends with, which is the one given when there was one, even ''.
pub(crate) fn folder_page_links_as(
    html: &str,
    page_url: &str,
    list_url: &str,
    holds: Option<&str>,
) -> Result<(FolderPage, Option<String>), String> {
    let kind = list_page_of(list_url).ok_or_else(|| format!("Not a favourites folder or organizer: {list_url}"))?;
    let list_path = url::Url::parse(list_url)
        .map_err(|_| "Invalid URL".to_string())?
        .path()
        .to_string();
    let doc = Html::parse_document(html);
    let links = links(&doc, page_url);
    let zero = links.iter().any(|(l, _)| {
        l.query_pairs()
            .any(|(k, v)| ["page", "p", "pg"].iter().any(|n| k.eq_ignore_ascii_case(n)) && v == "0")
    });
    let holds = holds.map(str::to_string).or_else(|| {
        if links.iter().any(|(l, _)| gallery_at(l).is_some()) {
            Some("galleries".into())
        } else if links.iter().any(|(l, _)| kind.photo.is_match(l.path())) {
            Some("photos".into())
        } else {
            None
        }
    });
    let mut page = FolderPage {
        zero,
        holds: match holds.as_deref() {
            Some("galleries") => Some(Holds::Galleries),
            Some("photos") => Some(Holds::Photos),
            _ => None,
        },
        galleries: Vec::new(),
        photos: Vec::new(),
        pages: Vec::new(),
    };
    for (l, a) in &links {
        let gallery = (page.holds == Some(Holds::Galleries)).then(|| gallery_at(l)).flatten();
        let photo = (page.holds == Some(Holds::Photos))
            .then(|| kind.photo.find(l.path()))
            .flatten()
            .map(|m| m.as_str().strip_suffix('/').unwrap_or(m.as_str()).to_string());
        if let Some(url) = gallery {
            let text = link_text(*a);
            page.galleries.push(Gallery {
                url,
                title: (!text.is_empty()).then_some(text),
            });
        } else if let Some(p) = photo {
            page.photos.push(Photo {
                key: format!("{}{p}", l.origin().ascii_serialization()),
                url: l.to_string(),
            });
        } else if l.path() == list_path || list_page_of(l.as_str()).is_some_and(|k| k.what == kind.what) {
            page.pages.push(l.to_string());
        }
    }
    Ok((page, holds))
}

/// `folderPageLinks`: what one page of a list links (`list_url` is the list's own address). `holds` as known
/// so far wins; else the first page that links galleries or photos says, galleries first. Errs as JS when
/// `list_url` isn't a list page.
pub fn folder_page_links(
    html: &str,
    page_url: &str,
    list_url: &str,
    holds: Option<Holds>,
) -> Result<FolderPage, String> {
    folder_page_links_as(html, page_url, list_url, holds.map(Holds::name)).map(|(p, _)| p)
}

/// `folderKey`: which pages a walk of the list follows, as one key: its site and its numbers (an organizer by its
/// number, whatever name follows; a favourites folder by its path and the kind's `needs`), so a pager or Next link
/// adding a sort or a `from=` stays in the walk. `Err("Invalid URL")` as JS.
pub fn folder_key(url: &str, kind: &ListPage) -> Result<String, String> {
    let u = url::Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
    let mut key = vec![site_of(u.as_str())?];
    if kind.tag.is_empty() {
        key.push(u.path().to_string());
    } else {
        key.push(kind.tag.to_string());
    }
    if let Some(c) = kind.path.captures(u.path()) {
        key.extend(c.iter().skip(1).map(|m| m.map_or("", |m| m.as_str()).to_string()));
    }
    key.extend(
        kind.needs
            .iter()
            .map(|k| crate::util::query_get(&u, k).unwrap_or_default()),
    );
    Ok(key.join(" "))
}

/// The list one address names, as one key: its site and `list_id_of` (the whole path, every parameter but the
/// paging ones). Which read and which file an address gets; `folder_key` stays the looser test of which pages a walk
/// follows. `Err("Invalid URL")`.
pub fn folder_id(url: &str, kind: &ListPage) -> Result<String, String> {
    let mut key = vec![site_of(url)?];
    key.extend(crate::util::list_id_of(url, kind)?);
    Ok(key.join(" "))
}

/// `pageKey`: a page of the list as one key: the list and its page number, nothing else, so sort or view
/// variants are asked for once. The first page's number (page=1, page=0 on a list counting from 0, start=0)
/// is the bare address. `Err("Invalid URL")` as JS.
pub fn page_key(url: &str, kind: &ListPage, zero: bool) -> Result<String, String> {
    let u = url::Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
    let mut number: Vec<String> = u
        .query_pairs()
        .filter(|(k, v)| {
            let from_zero = k.eq_ignore_ascii_case("start") || k.eq_ignore_ascii_case("offset");
            ["page", "p", "pg", "start", "offset"]
                .iter()
                .any(|n| k.eq_ignore_ascii_case(n))
                && !v.is_empty()
                && v != if from_zero || zero { "0" } else { "1" }
        })
        .map(|(k, v)| format!("{}={v}", k.to_ascii_lowercase()))
        .collect();
    // JS sorts by UTF-16 code units
    number.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut key = vec![folder_key(u.as_str(), kind)?];
    key.extend(number);
    Ok(key.join(" "))
}
