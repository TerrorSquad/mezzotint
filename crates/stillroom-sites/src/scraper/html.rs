//! The HTML half of scraper.ts: picture links, slides, stated totals, titles and "next" links. Pages are
//! read with html5ever, through `scraper`, matching cheerio (parse5) where the sites' pages lean on it; both follow
//! the HTML standard, so the trees agree. Where they part, the cheerio side is matched:
//! - scraper's `Html::select` walks its node arena, not the document, so elements are always found by
//!   walking the tree in document order (`elements`), as css-select does.
//! - cheerio's `replaceWith(text)` parses a fragment in a `<template>`; here the `<noscript>` text is parsed
//!   as a `<body>` fragment, which only differs for stray table parts, which noscript fallbacks don't hold.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ego_tree::NodeId;
use regex::Regex;
use regex::bytes::Regex as BytesRegex;
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::util::jsparse::js_trim;

use super::{IMAGE_LINK, big_address, is_placeholder, links_full_size, slug, small_address, stem};

/// JS's `\s`, as a regex class.
const SPACE: &str = r"[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]";

fn fixed(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

fn fixed_bytes(pattern: &str) -> BytesRegex {
    BytesRegex::new(pattern).expect("a fixed pattern")
}

/// Attributes that hold the full-size file, best first. WordPress/Jetpack and lightbox plugins use these.
const FULL_ATTRS: [&str; 6] = [
    "data-orig-file",
    "data-large-file",
    "data-full",
    "data-full-src",
    "data-zoom-src",
    "data-hi-res",
];
const LAZY_ATTRS: [&str; 5] = ["data-original", "data-src", "data-lazy-src", "data-lazy", "data-url"];

// --- a parsed page --------------------------------------------------------------------------------

/// A parsed page and the address its links are read against.
struct Page {
    html: Html,
    base: String,
}

/// cheerio's `load(html)`.
fn load(html: &str) -> Html {
    Html::parse_document(html)
}

/// scraper.ts's `parse`: noscript fallbacks (which often hold the real `<img>` of a lazy gallery) become
/// part of the page, and `<base href>` sets the address links are read against.
fn parse(html: &str, page_url: &str) -> Page {
    let mut doc = load(html);
    let noscripts: Vec<(NodeId, String)> = elements(&doc)
        .filter(|e| e.value().name() == "noscript")
        .map(|e| (e.id(), text(e)))
        .collect();
    for (id, inner) in noscripts {
        let fragment = Html::parse_fragment(&inner);
        let root = doc.tree.extend_tree(fragment.tree).id();
        // a fragment is a root holding an <html> element that holds what was parsed
        let kids: Vec<NodeId> = doc
            .tree
            .get(root)
            .and_then(|r| r.first_child())
            .map(|html| html.children().map(|k| k.id()).collect())
            .unwrap_or_default();
        if let Some(mut noscript) = doc.tree.get_mut(id) {
            for k in kids {
                noscript.insert_id_before(k);
            }
            noscript.detach();
        }
    }
    let mut base = page_url.to_string();
    let href = elements(&doc)
        .find(|e| e.value().name() == "base" && e.value().attr("href").is_some())
        .and_then(|e| e.value().attr("href"));
    if let Some(href) = href.filter(|h| !h.is_empty())
        && let Ok(u) = Url::parse(page_url).and_then(|p| p.join(href))
    {
        base = u.to_string();
    }
    Page { html: doc, base }
}

/// Every element, in document order.
fn elements(doc: &Html) -> impl Iterator<Item = ElementRef<'_>> {
    doc.tree.root().descendants().filter_map(ElementRef::wrap)
}

/// cheerio's `.text()`: every text node inside, script and style text included.
fn text(e: ElementRef<'_>) -> String {
    e.text().collect()
}

/// A part of the selector `s` read by the `selectors` crate, with JS's error when it can't be.
fn part_selector(s: &str, css: &str) -> Result<Selector, String> {
    Selector::parse(css).map_err(|_| format!("\"{s}\" isn't a valid CSS selector"))
}

/// A fixed selector of this file's own.
fn known(s: &str) -> Selector {
    Selector::parse(s).expect("a fixed selector")
}

/// Where a search runs: the whole page (`$.root()`), or the elements a selector matched.
enum Scope<'a> {
    Page,
    Within(Vec<ElementRef<'a>>),
}

/// scraper.ts's `select`: what `$(selector)` matched, in document order. `$('')` is an empty selection. A
/// selector cheerio reads but `css` doesn't is an error that says so.
fn select<'a>(doc: &'a Html, s: &str) -> Result<Vec<ElementRef<'a>>, String> {
    let groups = super::css::translate(s).map_err(|e| {
        if e == super::css::UNSUPPORTED {
            format!("\"{s}\" uses a selector feature Stillroom doesn't support")
        } else {
            format!("\"{s}\" isn't a valid CSS selector")
        }
    })?;
    // as cheerio-select: each group with a filter on its own, the plain ones in one go, then all in document
    // order, each once
    let mut found: Vec<Vec<ElementRef<'a>>> = Vec::new();
    let mut plain: Vec<String> = Vec::new();
    for g in groups {
        if g.filters.is_empty() {
            plain.extend(g.parts.into_iter().map(|p| p.css));
        } else {
            found.push(filtered(doc, s, &g)?);
        }
    }
    if !plain.is_empty() {
        let sel = part_selector(s, &plain.join(", "))?;
        found.push(elements(doc).filter(|e| sel.matches(e)).collect());
    }
    if found.len() <= 1 {
        return Ok(found.pop().unwrap_or_default());
    }
    let ids: HashSet<NodeId> = found.iter().flatten().map(|e| e.id()).collect();
    Ok(elements(doc).filter(|e| ids.contains(&e.id())).collect())
}

/// cheerio-select's `findFilterElements` for `:first`, `:last` and `:eq(n)`: what the part before a filter
/// matches (over the whole page for the first part; an empty first part is the root element), picked by
/// position, then the next part from there. Each filter leaves one element at most.
fn filtered<'a>(doc: &'a Html, s: &str, g: &super::css::Group) -> Result<Vec<ElementRef<'a>>, String> {
    let first = &g.parts[0].css;
    let mut elems: Vec<ElementRef<'a>> = if first.is_empty() {
        vec![doc.root_element()]
    } else {
        let sel = part_selector(s, first)?;
        elements(doc).filter(|e| sel.matches(e)).collect()
    };
    for (f, part) in g.filters.iter().zip(&g.parts[1..]) {
        let picked = match *f {
            super::css::Filter::First => elems.first().copied(),
            super::css::Filter::Last => elems.last().copied(),
            // JS: |n| < length, from the end when negative; NaN and ±Infinity pick nothing
            super::css::Filter::Eq(Some(n)) if n.is_finite() && n.abs() < elems.len() as f64 => {
                let i = if n < 0.0 { elems.len() as f64 + n } else { n };
                elems.get(i as usize).copied()
            }
            super::css::Filter::Eq(_) => None,
        };
        let Some(picked) = picked else {
            return Ok(Vec::new());
        };
        elems = if part.css.is_empty() {
            vec![picked]
        } else {
            let sel = part_selector(s, &part.css)?;
            if part.scoped {
                elements(doc)
                    .filter(|e| sel.matches_with_scope(e, Some(picked)))
                    .collect()
            } else {
                [picked].into_iter().filter(|e| sel.matches(e)).collect()
            }
        };
    }
    Ok(elems)
}

/// `scope.find(sel)`, plus `.addBack(sel)` with `back`: in document order, each once.
fn find<'a>(doc: &'a Html, scope: &Scope<'a>, sel: &Selector, back: bool) -> Vec<ElementRef<'a>> {
    match scope {
        Scope::Page => elements(doc).filter(|e| sel.matches(e)).collect(),
        Scope::Within(roots) => {
            let ids: HashSet<NodeId> = roots.iter().map(|r| r.id()).collect();
            elements(doc)
                .filter(|e| {
                    sel.matches(e) && ((back && ids.contains(&e.id())) || e.ancestors().any(|a| ids.contains(&a.id())))
                })
                .collect()
        }
    }
}

/// `.closest(sel)`: the element itself or its nearest ancestor that matches.
fn closest<'a>(e: ElementRef<'a>, sel: &Selector) -> Option<ElementRef<'a>> {
    std::iter::once(e)
        .chain(e.ancestors().filter_map(ElementRef::wrap))
        .find(|a| sel.matches(a))
}

/// The first `<img>` or `<source>` inside an element.
fn first_picture(e: ElementRef<'_>) -> Option<ElementRef<'_>> {
    static PICTURE: LazyLock<Selector> = LazyLock::new(|| known("img, source"));
    e.select(&PICTURE).next()
}

/// scraper.ts's `absolute`: an http(s) address from an attribute, read against `base`.
fn absolute(raw: Option<&str>, base: &str) -> Option<String> {
    let v = js_trim(raw?);
    if v.is_empty() || v.starts_with("data:") {
        return None;
    }
    let u = Url::parse(base).ok()?.join(v).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

/// JS `parseFloat`: the longest number at the start, NaN when there is none.
fn parse_float(s: &str) -> f64 {
    static NUMBER: LazyLock<Regex> =
        LazyLock::new(|| fixed(r"^[+-]?(?:Infinity|(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?)"));
    let s = s.trim_start_matches(crate::util::jsparse::is_js_space);
    match NUMBER.find(s).map(|m| m.as_str()) {
        Some(n) if n.ends_with("Infinity") => {
            if n.starts_with('-') {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }
        }
        Some(n) => n.parse().unwrap_or(f64::NAN),
        None => f64::NAN,
    }
}

/// The largest candidate in a srcset, by its "800w" / "2x" descriptor.
fn largest(srcset: Option<&str>) -> Option<String> {
    static COMMA: LazyLock<Regex> = LazyLock::new(|| fixed(&format!(",{SPACE}+")));
    static SPACES: LazyLock<Regex> = LazyLock::new(|| fixed(&format!("{SPACE}+")));
    let mut parts: Vec<Vec<&str>> = COMMA
        .split(srcset?)
        .map(|s| SPACES.split(js_trim(s)).collect::<Vec<_>>())
        .filter(|p| !p[0].is_empty())
        .collect();
    let size = |p: &Vec<&str>| parse_float(p.get(1).copied().unwrap_or("1"));
    crate::js::sort(&mut parts, |a, b| size(b) - size(a));
    parts.first().map(|p| p[0].to_string())
}

/// The address an `<img>` or `<source>` shows: the largest srcset entry, a lazy-load attribute, or src. A
/// placeholder there means the real address waits in another data- attribute.
fn shown_src(e: Option<ElementRef<'_>>) -> Option<String> {
    static PICTURE_FILE: LazyLock<Regex> = LazyLock::new(|| fixed(r"(?i-u)\.(jpe?g|png|gif|webp|avif)(\?|#|$)"));
    let el = e?.value();
    let src = largest(el.attr("data-srcset").or_else(|| el.attr("srcset")))
        .or_else(|| {
            LAZY_ATTRS
                .iter()
                .filter_map(|n| el.attr(n))
                .find(|v| !v.is_empty())
                .map(str::to_string)
        })
        .or_else(|| el.attr("src").map(str::to_string))?;
    if src.is_empty() || !is_placeholder(&src) {
        return Some(src);
    }
    el.attrs()
        .find(|(name, v)| name.starts_with("data-") && !is_placeholder(v) && PICTURE_FILE.is_match(v))
        .map(|(_, v)| v.to_string())
}

// --- numbers on thumbnails ----------------------------------------------------------------------------

/// "12 of 47" in a thumbnail's alt or title text: the picture's own number, and how many the gallery has.
fn numbered(text: Option<&str>) -> Option<(f64, f64)> {
    static NUMBERED: LazyLock<Regex> = LazyLock::new(|| {
        fixed(&format!(
            r"(?-u:\b)([0-9]+){SPACE}*(?:(?i-u:of)|/){SPACE}*([0-9]+)(?-u:\b)"
        ))
    });
    let c = NUMBERED.captures(text?)?;
    let (n, of): (f64, f64) = (c[1].parse().ok()?, c[2].parse().ok()?);
    (n >= 1.0 && n <= of).then_some((n, of))
}

/// The site's own place for a thumbnail (0 for "1 of 47"), from its alt or title, or its link's title.
fn number_of(e: ElementRef<'_>) -> Option<u32> {
    static TITLED: LazyLock<Selector> = LazyLock::new(|| known("a[title]"));
    let link = closest(e, &TITLED).and_then(|a| a.value().attr("title"));
    let (n, _) = [e.value().attr("alt"), e.value().attr("title"), link]
        .into_iter()
        .find_map(numbered)?;
    // ponytail: a number past u32 saturates; no gallery has four billion pictures
    Some((n - 1.0) as u32)
}

// --- the gallery page -----------------------------------------------------------------------------

/// A link that wraps a picture: its address, the thumbnail it shows, and the site's own number for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureLink {
    pub link: String,
    pub thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u32>,
}

/// What a gallery page's element holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureLinks {
    /// elements the selector matched
    pub matched: usize,
    /// links that wrap a picture, in page order, no repeats
    pub links: Vec<PictureLink>,
    /// links before the first picture link that hold no picture (view switches, paging)
    pub skipped: Vec<String>,
    /// why nothing was found, in plain words
    pub hint: Option<String>,
}

/// The links inside the gallery element that wrap a picture: one per thumbnail, in gallery order.
/// `rendered`: the HTML is what a browser built (scripts ran), which changes the explanation.
pub fn picture_links(html: &str, page_url: &str, selector_text: &str, rendered: bool) -> Result<PictureLinks, String> {
    static LINK: LazyLock<Selector> = LazyLock::new(|| known("a[href]"));
    let page = parse(html, page_url);
    let scope = select(&page.html, selector_text)?;
    if scope.is_empty() {
        return Ok(PictureLinks {
            matched: 0,
            links: Vec::new(),
            skipped: Vec::new(),
            hint: Some(explain_empty_selector(html, selector_text, rendered)),
        });
    }
    let matched = scope.len();
    let (mut links, mut skipped) = (Vec::<PictureLink>::new(), Vec::new());
    let mut seen = HashSet::new();
    for a in find(&page.html, &Scope::Within(scope), &LINK, false) {
        let Some(link) = absolute(a.value().attr("href"), &page.base) else {
            continue;
        };
        let Some(img) = first_picture(a) else {
            if links.is_empty() {
                skipped.push(link);
            }
            continue;
        };
        if !seen.insert(link.clone()) {
            continue;
        }
        let thumb = absolute(shown_src(Some(img)).as_deref(), &page.base);
        links.push(PictureLink {
            link,
            thumb,
            n: number_of(img),
        });
    }
    let n = skipped.len();
    let hint = if !links.is_empty() {
        None
    } else if n == 1 {
        Some(format!("The link inside {selector_text} has no image in it."))
    } else if n > 1 {
        Some(format!("The {n} links inside {selector_text} have no images in them."))
    } else {
        Some(format!("There are no links inside {selector_text}."))
    };
    Ok(PictureLinks {
        matched,
        links,
        skipped,
        hint,
    })
}

/// The biggest total the gallery's thumbnails state ("3 of 120": 120), None when none says one.
pub fn stated_total(html: &str, selector_text: &str) -> Result<Option<u64>, String> {
    static NUMBERED_EL: LazyLock<Selector> = LazyLock::new(|| known("img[alt], img[title], a[title]"));
    let page = parse(html, "http://x/");
    let scope = Scope::Within(select(&page.html, selector_text)?);
    let best = find(&page.html, &scope, &NUMBERED_EL, false)
        .iter()
        .flat_map(|e| [e.value().attr("alt"), e.value().attr("title")])
        .filter_map(|t| numbered(t).map(|(_, of)| of))
        .fold(0.0, f64::max);
    // ponytail: a total past u64 saturates
    Ok((best > 0.0).then_some(best as u64))
}

// --- explaining an empty selector ---------------------------------------------------------------------

/// Containers that hold several images, most first, as selectors you could type instead.
fn image_containers(doc: &Html) -> Vec<String> {
    static CLASS_SPACE: LazyLock<Regex> = LazyLock::new(|| fixed(&format!("{SPACE}+")));
    let mut counts: Vec<(String, usize)> = Vec::new();
    for img in elements(doc).filter(|e| e.value().name() == "img") {
        let mut seen = HashSet::new();
        // closest first, as cheerio's .parents() gives them
        for p in img.ancestors().filter_map(ElementRef::wrap) {
            let id = p.value().attr("id").filter(|v| !v.is_empty());
            let cls = p
                .value()
                .attr("class")
                .and_then(|c| CLASS_SPACE.split(js_trim(c)).next())
                .filter(|v| !v.is_empty());
            for key in [id.map(|v| format!("#{v}")), cls.map(|v| format!(".{v}"))]
                .into_iter()
                .flatten()
            {
                if seen.insert(key.clone()) {
                    match counts.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, n)) => *n += 1,
                        None => counts.push((key, 1)),
                    }
                }
            }
        }
    }
    counts.retain(|(_, n)| *n >= 2);
    crate::js::sort(&mut counts, |a, b| b.1 as f64 - a.1 as f64);
    counts
        .into_iter()
        .take(5)
        .map(|(key, n)| format!("{key} ({n} images)"))
        .collect()
}

/// Why a selector matched nothing, in plain words, with selectors that would work.
fn explain_empty_selector(html: &str, selector_text: &str, rendered: bool) -> String {
    static NAMES: LazyLock<Regex> = LazyLock::new(|| fixed(r"([#.])([A-Za-z0-9_-]+)"));
    static JS_APP: LazyLock<BytesRegex> = LazyLock::new(|| {
        fixed_bytes(r#"(?i-u)id=["']?(__next|__nuxt|root|app)["' >]|__NEXT_DATA__|data-reactroot|ng-version="#)
    });
    let page = parse(html, "http://x/");
    let absent: Vec<&str> = NAMES
        .captures_iter(selector_text)
        .filter(|c| {
            let attr = if &c[1] == "#" { "id" } else { "class" };
            // JS's /i without u: ASCII folding, and `[^"'>]` steps over any character
            let pattern = format!(r#"(?i-u){attr}=["']?[^"'>]*\b{}\b"#, regex::escape(&c[2]));
            !fixed_bytes(&pattern).is_match(html.as_bytes())
        })
        .map(|c| c.get(0).map_or("", |m| m.as_str()))
        .collect();
    let imgs = elements(&page.html).filter(|e| e.value().name() == "img").count();
    let containers = image_containers(&page.html);
    let mut parts = Vec::new();
    if absent.is_empty() {
        parts.push(format!("Nothing on this page matches {selector_text}."));
    } else {
        let list = absent.join(", ");
        parts.push(if rendered {
            format!("{list} isn't on this page, even after its scripts ran in a browser. Check the spelling, or whether it's on a different page.")
        } else if JS_APP.is_match(html.as_bytes()) || imgs < 3 {
            format!("{list} isn't in the HTML this site sends. Your browser shows it because the page's JavaScript builds it after loading, and Stillroom only reads the HTML.")
        } else {
            format!("{list} isn't anywhere in this page's HTML. Check the spelling, or whether it's on a different page.")
        });
    }
    if !containers.is_empty() {
        parts.push(format!(
            "Containers that do hold images here: {}.",
            containers.join(", ")
        ));
    } else if imgs == 0 {
        parts.push("The HTML has no images at all, so this page needs a browser to render it.".to_string());
    }
    parts.join(" ")
}

// --- the slideshow page -----------------------------------------------------------------------------

/// A picture or video found on a slideshow page: the address to save, the smaller one shown when it
/// differs, and the site's own number for it ("3 of 47": 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundImage {
    pub src: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u32>,
}

/// Image addresses inside an element (or the whole page), in page order. A thumbnail that carries a
/// full-size attribute or sits in a link to an image file counts once, as that bigger file. Videos count
/// too: `<video src>` and its `<source>`s.
pub fn extract_images(html: &str, page_url: &str, selector_text: Option<&str>) -> Result<Vec<FoundImage>, String> {
    static MEDIA: LazyLock<Selector> = LazyLock::new(|| known("img, source, video[src]"));
    static STYLED: LazyLock<Selector> = LazyLock::new(|| known(r#"[style*="url("]"#));
    static LINK: LazyLock<Selector> = LazyLock::new(|| known("a[href]"));
    // JS's `url\(\s*(['"]?)([^'")]+)\1\s*\)` has a back reference, which Rust's regex hasn't: the three
    // quotings are spelled out, quoted first, as JS's greedy `['"]?` tries them.
    static BACKGROUND: LazyLock<Regex> = LazyLock::new(|| {
        fixed(&format!(
            r#"(?i-u:background(?:-image)?){SPACE}*:[^;]*(?i-u:url)\({SPACE}*(?:'([^'")]+)'|"([^'")]+)"|([^'")]+)){SPACE}*\)"#
        ))
    });
    let page = parse(html, page_url);
    let doc = &page.html;
    let scope = match selector_text.filter(|s| !s.is_empty()) {
        Some(s) => Scope::Within(select(doc, s)?),
        None => Scope::Page,
    };
    let abs = |raw: Option<&str>| absolute(raw, &page.base);
    let mut found: Vec<FoundImage> = Vec::new();
    let mut have = HashSet::new();
    let mut add = |src: String, thumb: Option<String>, n: Option<u32>| {
        if have.insert(src.clone()) {
            let thumb = thumb.filter(|t| *t != src);
            found.push(FoundImage { src, thumb, n });
        }
    };
    let mut consider = |e: ElementRef<'_>, shown: Option<String>, full: Option<String>| {
        let Some(shown) = shown else { return };
        let link = closest(e, &LINK).and_then(|a| abs(a.value().attr("href")));
        let target = full.or_else(|| link.filter(|l| links_full_size(l, &shown).unwrap_or(false)));
        add(target.unwrap_or_else(|| shown.clone()), Some(shown), number_of(e));
    };
    for e in find(doc, &scope, &MEDIA, true) {
        let full = FULL_ATTRS.iter().find_map(|n| abs(e.value().attr(n)));
        consider(e, abs(shown_src(Some(e)).as_deref()), full);
    }
    for e in find(doc, &scope, &STYLED, true) {
        let style = e.value().attr("style").unwrap_or("");
        let url = BACKGROUND
            .captures(style)
            .and_then(|c| c.get(1).or(c.get(2)).or(c.get(3)))
            .map(|m| m.as_str());
        consider(e, abs(url), None);
    }
    drop(consider);
    // bare links to image files, with no thumbnail inside
    for e in find(doc, &scope, &LINK, true) {
        if let Some(href) = abs(e.value().attr("href")).filter(|h| IMAGE_LINK.is_match(h)) {
            add(href, None, None);
        }
    }
    Ok(found)
}

/// A slide: its picture's addresses (thumbnail, medium, full), the full size first when the slideshow says
/// which it is; `measure` when it lists several sizes without saying.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slide {
    pub urls: Vec<String>,
    pub measure: bool,
    /// why urls[0] comes first, for the log
    pub why: String,
    /// the picture page that listed it (its Referer), when not the gallery page's first
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// The pictures inside a slideshow, in page order, one entry per picture with all its size variants grouped
/// by file name, so entry i is slide #i.
pub fn slide_groups(html: &str, page_url: &str, selector_text: Option<&str>) -> Result<Vec<Slide>, String> {
    struct Group {
        urls: Vec<String>,
        linked: bool,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut by_stem: HashMap<String, usize> = HashMap::new();
    for c in extract_images(html, page_url, selector_text)? {
        for url in std::iter::once(&c.src).chain(c.thumb.as_ref()) {
            let key = stem(url).unwrap_or_default();
            let at = *by_stem.entry(key).or_insert_with(|| {
                groups.push(Group {
                    urls: Vec::new(),
                    linked: false,
                });
                groups.len() - 1
            });
            let group = &mut groups[at];
            let i = group.urls.iter().position(|u| u == url);
            if *url == c.src && c.thumb.is_some() && !group.linked {
                // the address the slideshow gives as the full size goes first
                if let Some(i) = i {
                    group.urls.remove(i);
                }
                group.urls.insert(0, url.clone());
                group.linked = true;
            } else if i.is_none() {
                group.urls.push(url.clone());
            }
        }
    }
    // an address in a full-size folder ("full", "orig"...) is the full size, whatever else the page says;
    // one in a small folder ("mini", "thumb"...) comes last
    Ok(groups
        .into_iter()
        .map(|g| {
            let big: Vec<&String> = g.urls.iter().filter(|u| big_address(u).unwrap_or(false)).collect();
            let small: Vec<&String> = g
                .urls
                .iter()
                .filter(|u| small_address(u).unwrap_or(false) && !big.contains(u))
                .collect();
            // with a full-size address known, a thumbnail is never asked for (it would never be saved)
            let middle = g.urls.iter().filter(|u| !big.contains(u) && !small.contains(u));
            let urls: Vec<String> = big
                .iter()
                .copied()
                .chain(middle)
                .chain(small.iter().copied().filter(|_| big.is_empty()))
                .cloned()
                .collect();
            let measure = urls.len() > 1 && !g.linked && big.is_empty();
            let why = if !big.is_empty() {
                "full-size folder"
            } else if g.linked {
                "linked full size"
            } else if urls.len() == 1 {
                "only address"
            } else {
                "several sizes: the largest is measured"
            };
            Slide {
                urls,
                measure,
                why: why.to_string(),
                from: None,
            }
        })
        .collect())
}

/// The element holding the most links to full-size pictures, e.g. a slideshow plugin's hidden list of
/// slides, as a selector (#id, or tag.class). None when there is no such list.
pub fn slide_list(html: &str) -> Result<Option<String>, String> {
    static LINK: LazyLock<Selector> = LazyLock::new(|| known("a[href]"));
    static HOLDER: LazyLock<Selector> = LazyLock::new(|| known("[id], ul[class], ol[class]"));
    static CLASS_SPACE: LazyLock<Regex> = LazyLock::new(|| fixed(&format!("{SPACE}+")));
    let page = parse(html, "http://x/");
    let mut counts: Vec<(String, usize)> = Vec::new();
    for a in find(&page.html, &Scope::Page, &LINK, false) {
        let link = absolute(a.value().attr("href"), "http://x/");
        let shown = absolute(shown_src(first_picture(a)).as_deref(), "http://x/");
        let Some(link) = link else { continue };
        let full = IMAGE_LINK.is_match(&link) || shown.is_some_and(|s| links_full_size(&link, &s).unwrap_or(false));
        if !full {
            continue;
        }
        let Some(holder) = closest(a, &HOLDER) else {
            continue;
        };
        let key = match holder.value().attr("id").filter(|v| !v.is_empty()) {
            Some(id) => format!("#{id}"),
            None => {
                // an element with an empty id and no class: JS reads undefined.trim()
                let class = holder
                    .value()
                    .attr("class")
                    .ok_or("Cannot read properties of undefined (reading 'trim')")?;
                let first = CLASS_SPACE.split(js_trim(class)).next().unwrap_or("");
                format!("{}.{first}", holder.value().name().to_lowercase())
            }
        };
        match counts.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += 1,
            None => counts.push((key, 1)),
        }
    }
    crate::js::sort(&mut counts, |a, b| b.1 as f64 - a.1 as f64);
    Ok(counts.into_iter().next().filter(|(_, n)| *n >= 2).map(|(k, _)| k))
}

/// A slideshow page's pictures, and where they were read from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlidesOn {
    pub slides: Vec<Slide>,
    /// the selector the slides came from: the given one, or the hidden list's
    pub source: Option<String>,
    /// the given selector didn't hold enough, so the hidden list was read
    pub fell_back: bool,
}

/// The pictures of a slideshow page, in order: the named element if it holds enough of them, else the
/// page's hidden slide list (slideshow plugins draw the element from it with JavaScript).
pub fn slides_on(html: &str, url: &str, selector_text: Option<&str>, expected: usize) -> Result<SlidesOn, String> {
    slides_on_f(html, url, selector_text, expected as f64)
}

/// `slides_on` with `expected` as any JS number (callers may pass one).
pub(crate) fn slides_on_f(
    html: &str,
    url: &str,
    selector_text: Option<&str>,
    expected: f64,
) -> Result<SlidesOn, String> {
    let named = slide_groups(html, url, selector_text)?;
    let given = || SlidesOn {
        slides: Vec::new(),
        source: selector_text.map(str::to_string),
        fell_back: false,
    };
    if named.len() as f64 >= expected {
        return Ok(SlidesOn {
            slides: named,
            ..given()
        });
    }
    let list = slide_list(html)?;
    let listed = match &list {
        Some(l) => slide_groups(html, url, Some(l))?,
        None => Vec::new(),
    };
    Ok(if listed.len() > named.len() {
        SlidesOn {
            slides: listed,
            source: list,
            fell_back: selector_text.is_some_and(|s| !s.is_empty()),
        }
    } else {
        SlidesOn {
            slides: named,
            ..given()
        }
    })
}

// --- titles and paging --------------------------------------------------------------------------------

/// Where a gallery's own name is on its page, most specific first: the gallery site's title cell (the bold
/// link in the table under #main), its /pictures pages' menu bar, then og:title.
const TITLE_SELECTORS: [&str; 3] = [
    "#main > center:nth-child(1) > table:nth-child(4) > tbody:nth-child(1) > tr:nth-child(1) > td:nth-child(2) > b:nth-child(1) > font:nth-child(1) > a:nth-child(1) > font:nth-child(1)",
    "#menubar > table:nth-child(1) > tbody:nth-child(1) > tr:nth-child(1) > td:nth-child(2) > table:nth-child(1) > tbody:nth-child(1) > tr:nth-child(1) > td:nth-child(1) > b:nth-child(1) > font:nth-child(1)",
    r#"meta[property="og:title"]"#,
];

/// The gallery's name on its page, if it shows one. Plain `load`: noscript text stays text here.
pub fn page_title(html: &str) -> Option<String> {
    static SELECTORS: LazyLock<Vec<Selector>> = LazyLock::new(|| TITLE_SELECTORS.iter().map(|s| known(s)).collect());
    static SPACES: LazyLock<Regex> = LazyLock::new(|| fixed(&format!("{SPACE}+")));
    let doc = load(html);
    SELECTORS.iter().find_map(|sel| {
        let el = elements(&doc).find(|e| sel.matches(e));
        let raw = match el {
            Some(e) if e.value().name() == "meta" => e.value().attr("content")?.to_string(),
            Some(e) => text(e),
            None => String::new(),
        };
        let t = js_trim(&SPACES.replace_all(&raw, " ")).to_string();
        (!t.is_empty() && !slug(&t).is_empty()).then_some(t)
    })
}

/// The gallery's "next page" link, if any, skipping pages already seen (`seen` holds addresses without
/// their #fragment) and links to other sites.
pub fn next_page_link(html: &str, page_url: &str, seen: &HashSet<String>) -> Option<String> {
    static REL_NEXT: LazyLock<Selector> = LazyLock::new(|| known(r#"a[rel~="next"], link[rel~="next"]"#));
    static LINK: LazyLock<Selector> = LazyLock::new(|| known("a[href]"));
    // JS's \W is anything but ASCII letters, digits and _, so bytes: it steps over any other character
    static NEXT_TEXT: LazyLock<BytesRegex> = LazyLock::new(|| {
        fixed_bytes(r"(?i-u)^[^A-Za-z0-9_]*(next|next page|more|older)[^A-Za-z0-9_]*$|^(?:\xE2\x80\xBA|\xC2\xBB|>)+$")
    });
    let page = parse(html, page_url);
    let doc = &page.html;
    let says_next = |e: &ElementRef<'_>| {
        NEXT_TEXT.is_match(js_trim(&text(*e)).as_bytes())
            || NEXT_TEXT.is_match(e.value().attr("aria-label").unwrap_or("").as_bytes())
    };
    let candidates = find(doc, &Scope::Page, &REL_NEXT, false)
        .into_iter()
        .chain(find(doc, &Scope::Page, &LINK, false).into_iter().filter(says_next));
    let site = crate::util::site_of(page_url).ok();
    for a in candidates {
        let Some(next) = absolute(a.value().attr("href"), &page.base) else {
            continue;
        };
        let without_hash = next.split('#').next().unwrap_or("");
        if crate::util::site_of(&next).ok() == site && !seen.contains(without_hash) {
            return Some(next);
        }
    }
    None
}
