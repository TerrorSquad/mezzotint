//! Reading a gallery: its pages, each page's slideshow page, and the pictures numbered as the site numbers them (the
//! reference's `galleryItems` and `picturesOnPage`, without the browser: pages are read as the site sends them).

use super::Kind;
use super::Stop;
use super::net::{Net, NetError, Page, captcha_sign};
use super::sites::def::SiteDef;
use crate::ports::scraper::{
    PictureLink, Slide, name_from_url, next_page_link, page_address, page_title, picture_identity, picture_links,
    slides_on, stated_total, stem,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

/// One picture of a gallery, as a job carries it (the reference's `GalleryItem`, same JSON).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryItem {
    /// Its place in the gallery: the site's own number less one ("84 of 104": 83) when it says one.
    pub offset: u32,
    /// The first picture link plus `#offset`.
    pub via: String,
    /// The gallery's thumbnail (`null` in the reference's JSON when there is none, so it is kept).
    #[serde(default)]
    pub thumb: Option<String>,
    /// Full-size candidates from the slideshow page, best guess first.
    pub variants: Vec<String>,
    /// The slideshow lists several sizes without saying which is the full one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub measure: bool,
    /// The gallery page it was found from: read again when its address stops working.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// Its place among that page's pictures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_page: Option<u32>,
    /// The picture page that listed it: its Referer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_on: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryBatch {
    /// The gallery's name from its address.
    pub name: String,
    /// The gallery's name on its first page, if it shows one.
    pub title: Option<String>,
    /// The total the gallery states ("1 of 47"), from its first page.
    pub stated: Option<u64>,
    pub items: Vec<GalleryItem>,
    /// How pictures were found: fine as is.
    pub notes: Vec<String>,
    /// Something may be off.
    pub warnings: Vec<String>,
    /// `stop_after_known` ended the walk before the gallery's last page (ours: not in the reference's shape).
    #[serde(skip)]
    pub stopped_early: bool,
    /// The site definition whose walk read it (its id): a fallback's when the first refused guests.
    #[serde(skip)]
    pub site_used: Option<String>,
    /// The tags (and artists) a site definition's `[gallery]` read from the gallery's own page, cleaned.
    #[serde(skip)]
    pub tags: Vec<String>,
}

/// With page numbers: start at gallery page `page`, numbering its pictures from `offset`, the gallery known by
/// `base` (its first picture link), so pages whose pictures are all saved aren't read again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resume {
    pub page: u32,
    pub offset: u32,
    pub base: String,
}

#[derive(Clone, Debug, Default)]
pub struct GalleryOptions {
    /// The element holding the thumbnails, e.g. `#gallery`.
    pub selector: String,
    /// The element holding the slides on a slideshow page.
    pub slideshow_selector: Option<String>,
    /// Gallery pages to read at most (1: just this one).
    pub max_pages: Option<u32>,
    /// Added to every gallery page address, e.g. `view=2`.
    pub page_query: Option<String>,
    /// Gallery pages are the address with this set to 0, 1, 2… instead of "next" links.
    pub page_param: Option<String>,
    pub resume: Option<Resume>,
    /// Stop after this many gallery pages in a row whose every picture is in `known`, once a page had something new
    /// (a subscription's fresh walk: a gallery adding at the top isn't read to its end on every check).
    pub stop_after_known: Option<u32>,
    /// Picture identities (`picture_identity`) the job already has.
    pub known: HashSet<String>,
    /// The site definition that reads this gallery: its walk replaces this one.
    pub site: Option<Arc<SiteDef>>,
    /// The definition its `fallback` names, used once when the first list page refuses guests (401/403).
    pub site_fallback: Option<Arc<SiteDef>>,
    /// A site plugin reads this gallery (ADR 0025): its walk replaces both.
    pub plugin: Option<super::sites::hook::PluginRead>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WalkError {
    Net(NetError),
    /// A page that couldn't be read for pictures, said in the reference's words.
    Page(String),
    /// A page a site definition asked for that answered badly, in words naming the page, and why typed (site
    /// health's likely cause reads that, never the words).
    Read(String, super::health::Cause),
}

impl fmt::Display for WalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WalkError::Net(e) => e.fmt(f),
            WalkError::Page(m) | WalkError::Read(m, _) => f.write_str(m),
        }
    }
}

impl std::error::Error for WalkError {}

impl From<NetError> for WalkError {
    fn from(e: NetError) -> Self {
        WalkError::Net(e)
    }
}

impl From<String> for WalkError {
    fn from(m: String) -> Self {
        WalkError::Page(m)
    }
}

/// A picture found on a gallery page, before it is numbered.
struct Entry {
    slide: Option<Slide>,
    thumb: Option<String>,
    on_page: u32,
    n: Option<u32>,
}

const MAX_GALLERY_PAGES: u32 = 200;

fn without_hash(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

fn stem_of(u: &str) -> Result<String, WalkError> {
    Ok(stem(u)?)
}

/// A page's HTML (`galleryItems`' `read`, without the browser): no pictures and a captcha instead means a person
/// could get past it, so the download waits for that rather than saving thumbnails.
async fn read(
    net: &Net,
    address: &str,
    stop: &Stop,
    shows: impl Fn(&str, &str) -> Result<bool, WalkError>,
) -> Result<Page, WalkError> {
    let page = net.fetch_page(address, stop).await?;
    if !shows(&page.html, &page.url)?
        && let Some(sign) = captcha_sign(&page.html)
    {
        return Err(WalkError::Net(NetError::BotCheck {
            message: format!("The site showed a captcha (found {sign}, and no pictures)"),
            url: address.to_string(),
            kind: Kind::Page,
            refused: false,
        }));
    }
    Ok(page)
}

/// `galleryItems`, step for step without the browser: picture #i is slide #i, at the slide's own addresses. Without
/// slides (an empty or blocked slideshow page), a page's thumbnails stand in, fetched at full size on a later try.
#[allow(clippy::too_many_lines)] // one walk, kept in the reference's order so the two read side by side
pub async fn gallery_items(
    net: &Net,
    page_url: &str,
    o: &GalleryOptions,
    stop: &Stop,
) -> Result<GalleryBatch, WalkError> {
    if let Some(p) = &o.plugin {
        return super::sites::hook::items(net, p, page_url, stop).await;
    }
    if let Some(def) = &o.site {
        let known = o.stop_after_known.map(|n| (&o.known, n));
        return super::sites::walk::items_with(net, def, o.site_fallback.as_deref(), page_url, stop, known).await;
    }
    let selector = o.selector.as_str();
    let slideshow = o.slideshow_selector.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let page_query = o.page_query.as_deref().filter(|s| !s.is_empty());
    let page_param = o.page_param.as_deref().filter(|s| !s.is_empty());
    let addr = |k: u32| page_address(page_url, page_query, page_param, k).map_err(WalkError::Page);

    let mut notes: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut items: Vec<GalleryItem> = Vec::new();
    let mut seen_pages: HashSet<String> = HashSet::new();
    let mut seen_links: HashSet<String> = HashSet::new();
    let mut seen_slides: HashSet<String> = HashSet::new();
    let mut first: Option<Page> = None;
    let mut base: Option<String> = None;
    let mut stated: Option<u64> = None;
    let first_url = addr(0)?;
    let resume = o.resume.as_ref().filter(|r| page_param.is_some() && r.page != 0);
    let start_offset = resume.map_or(0, |r| r.offset);
    let start_page = resume.map_or(0, |r| r.page);
    // A picture's offset is the site's own number for it when its thumbnail says one, else, with page numbers, its
    // place on its page after the pages before, else one more than the picture before.
    let mut past_last = start_offset;
    let mut page_size: u32 = 0;
    let mut taken: HashSet<u32> = HashSet::new();
    let mut twice: usize = 0;
    if let Some(r) = resume {
        base = Some(r.base.clone());
    }
    let mut url = Some(if let Some(r) = resume {
        addr(r.page)?
    } else {
        first_url.clone()
    });
    let max_pages = o.max_pages.unwrap_or(MAX_GALLERY_PAGES);
    let mut k = start_page;
    let mut known_pages: u32 = 0;
    let mut seen_new = false;
    let mut stopped_early = false;
    while let Some(at) = url.take()
        && k < max_pages
    {
        seen_pages.insert(without_hash(&at).to_string());
        let page = read(net, &at, stop, |html, u| {
            Ok(!picture_links(html, u, selector, false)?.links.is_empty())
        })
        .await?;
        seen_pages.insert(without_hash(&page.url).to_string());
        let found = picture_links(&page.html, &page.url, selector, false)?;
        if first.is_none() && found.links.is_empty() {
            // no browser here, so no advice about reading pages built by JavaScript
            return Err(WalkError::Page(
                found
                    .hint
                    .unwrap_or_else(|| format!("No picture links inside {selector}.")),
            ));
        }
        let links: Vec<PictureLink> = found
            .links
            .iter()
            .filter(|l| !seen_links.contains(&l.link))
            .cloned()
            .collect();
        for l in &links {
            seen_links.insert(l.link.clone());
        }
        // nothing new on this page: "next" led back, or the page parameter does nothing on this address
        if links.is_empty() {
            if let Some(p) = page_param
                && !found.links.is_empty()
            {
                warnings.push(format!(
                    "Gallery page {} showed the same pictures as an earlier page: the page parameter ({p}) does nothing on this address, so no further pages were read.",
                    k + 1
                ));
            }
            break;
        }
        if first.is_none() {
            stated = stated_total(&page.html, selector)?;
            first = Some(page.clone());
        }
        let base = base
            .get_or_insert_with(|| without_hash(&links[0].link).to_string())
            .clone();
        let mut slides: Vec<Slide> = Vec::new();
        // the page that lists each picture: its Referer
        let shown_on = without_hash(&links[0].link).to_string();
        let expected = links.len();
        let shows = |html: &str, u: &str| Ok(!slides_on(html, u, slideshow, expected)?.slides.is_empty());
        let slideshow_page = async {
            let show = read(net, &shown_on, stop, shows).await?;
            let got = slides_on(&show.html, &show.url, slideshow, expected)?;
            let mut slides = got.slides;
            // A picture page that lists only a window of the gallery: the picture page of the first picture still
            // missing is read next, until every picture on this gallery page is covered.
            let mut on_this_page = HashSet::new();
            for l in &links {
                if let Some(t) = &l.thumb {
                    on_this_page.insert(stem_of(t)?);
                }
            }
            for _ in 0..links.len() {
                let mut have = HashSet::new();
                for u in slides.iter().flat_map(|s| &s.urls) {
                    have.insert(stem_of(u)?);
                }
                let mut missing = None;
                for l in &links {
                    if let Some(t) = &l.thumb
                        && !have.contains(&stem_of(t)?)
                    {
                        missing = Some((l, stem_of(t)?));
                        break;
                    }
                }
                let Some((missing, wanted)) = missing else { break };
                if slides.is_empty() {
                    break;
                }
                let from = without_hash(&missing.link).to_string();
                let other = read(net, &from, stop, shows).await?;
                let mut added = Vec::new();
                for sl in slides_on(&other.html, &other.url, slideshow, expected)?.slides {
                    let stems = sl.urls.iter().map(|u| stem_of(u)).collect::<Result<Vec<_>, _>>()?;
                    // only this gallery page's own: the window's others are found with their own page
                    if !stems.iter().any(|s| have.contains(s)) && stems.iter().any(|s| on_this_page.contains(s)) {
                        added.push((
                            Slide {
                                from: Some(from.clone()),
                                ..sl
                            },
                            stems.contains(&wanted),
                        ));
                    }
                }
                if !added.iter().any(|(_, has)| *has) {
                    break; // it doesn't list it
                }
                slides.extend(added.into_iter().map(|(s, _)| s));
            }
            Ok::<_, WalkError>((slides, got.fell_back, got.source))
        };
        match slideshow_page.await {
            Ok((got, fell_back, source)) => {
                slides = got;
                let note = format!(
                    "{} is drawn by JavaScript, so pictures were read from the slide list in {}.",
                    slideshow.unwrap_or("undefined"),
                    source.as_deref().unwrap_or("null")
                );
                if fell_back && !notes.contains(&note) {
                    notes.push(note);
                }
                // An empty slideshow page is often a bot check. Thumbnails are never saved instead.
                if slides.is_empty() {
                    warnings.push(format!(
                        "Gallery page {}: its slideshow page had no pictures; they're fetched at full size later.",
                        k + 1
                    ));
                }
            }
            Err(e) => {
                if matches!(e, WalkError::Net(NetError::Blocked(..) | NetError::BotCheck { .. })) || stop.is_stopped() {
                    return Err(e);
                }
                warnings.push(format!(
                    "Gallery page {}: couldn't open its slideshow page ({e}); its pictures are fetched later.",
                    k + 1
                ));
            }
        }
        // this page's thumbnails by file name (a later one with the same name wins, as a JS Map built from them)
        let mut thumbs: HashMap<String, usize> = HashMap::new();
        for (i, l) in links.iter().enumerate() {
            if let Some(t) = &l.thumb {
                thumbs.insert(stem_of(t)?, i);
            }
        }
        // Slides already seen (a list that repeats earlier pictures) are skipped by address path: ?secure= tokens
        // can differ on every page view.
        let mut entries: Vec<Entry> = Vec::new();
        if slides.is_empty() {
            // without a slide list, this page's thumbnails stand in (fetched at full size later)
            for (i, l) in links.iter().enumerate() {
                entries.push(Entry {
                    slide: None,
                    thumb: l.thumb.clone(),
                    on_page: index(i),
                    n: l.n,
                });
            }
        } else {
            let mut fresh = Vec::new();
            for sl in &slides {
                let stems = sl.urls.iter().map(|u| stem_of(u)).collect::<Result<Vec<_>, _>>()?;
                // read by page numbers, a picture page's pictures from another gallery page are left for that one
                if page_param.is_some() && !thumbs.is_empty() && !stems.iter().any(|s| thumbs.contains_key(s)) {
                    continue;
                }
                let first_url = sl
                    .urls
                    .first()
                    .ok_or_else(|| WalkError::Page("A slide with no address".into()))?;
                let path = url::Url::parse(first_url).map_err(|_| WalkError::Page("Invalid URL".into()))?;
                // view.php?img=1.jpg differ by name
                if seen_slides.insert(format!("{}|{}", path.path(), stems[0])) {
                    fresh.push((sl.clone(), stems));
                }
            }
            for (i, (slide, stems)) in fresh.into_iter().enumerate() {
                let l = stems.iter().find_map(|s| thumbs.get(s)).map(|&at| (at, &links[at]));
                // its place among the gallery page's pictures, else its place in the list
                entries.push(Entry {
                    thumb: l.and_then(|(_, l)| l.thumb.clone()),
                    on_page: index(l.map_or(i, |(at, _)| at)),
                    n: l.and_then(|(_, l)| l.n),
                    slide: Some(slide),
                });
            }
        }
        page_size = page_size.max(index(links.len()));
        let page_start = items.len();
        // A page whose numbers clash with a picture already numbered, or fall before where this walk started,
        // numbers its pictures again by place: the whole page, never dropped.
        let restarts = entries
            .iter()
            .any(|e| e.n.is_some_and(|n| n < start_offset || taken.contains(&n)));
        if restarts {
            twice += entries.iter().filter(|e| e.n.is_some()).count();
        }
        for e in entries {
            // its place: on its page after the pages before (page numbers), else one after the last
            let placed = if page_param.is_some() {
                start_offset
                    .saturating_add((k - start_page).saturating_mul(page_size))
                    .saturating_add(e.on_page)
            } else {
                past_last
            };
            let mut offset = if restarts { None } else { e.n }.unwrap_or(placed);
            // a site number at the very end of the range has no next place: a page saying so is not a gallery
            let past = |o: u32| {
                o.checked_add(1)
                    .ok_or_else(|| WalkError::Page("A picture number out of range".into()))
            };
            while taken.contains(&offset) {
                offset = past(offset)?.max(past_last); // a place taken too: the next free number
            }
            taken.insert(offset);
            past_last = past_last.max(past(offset)?);
            let referer = e
                .slide
                .as_ref()
                .map(|s| s.from.clone().unwrap_or_else(|| shown_on.clone()));
            items.push(GalleryItem {
                offset,
                via: format!("{base}#{offset}"),
                thumb: e.thumb,
                measure: e.slide.as_ref().is_some_and(|s| s.measure),
                variants: e.slide.map_or_else(Vec::new, |s| s.urls),
                page: Some(page.url.clone()),
                on_page: Some(e.on_page),
                shown_on: referer,
            });
        }
        if let Some(enough) = o.stop_after_known {
            let page_known = items[page_start..].iter().all(|it| {
                it.variants
                    .iter()
                    .map(String::as_str)
                    .chain(it.thumb.as_deref())
                    .filter_map(picture_identity)
                    .any(|i| o.known.contains(&i))
            });
            // counted only once a page showed something new (the gallery adds at the top): a gallery that adds at the
            // end has every page before its last known, and would otherwise never be read to its new pictures
            if page_known {
                known_pages += u32::from(seen_new);
            } else {
                seen_new = true;
                known_pages = 0;
            }
            if known_pages >= enough {
                stopped_early = true;
                break;
            }
        }
        // Done when the stated count is reached; with no count, when the list covered more than this page, unless
        // pages are read by number. Otherwise the next gallery page, while there is one.
        let done = match stated.filter(|&s| s > 0) {
            Some(s) => u64::from(past_last) >= s,
            None => page_param.is_none() && slides.len() > links.len(),
        };
        if done {
            break;
        }
        url = if page_param.is_some() {
            Some(addr(k + 1)?)
        } else {
            next_page_link(&page.html, &page.url, &seen_pages)
        };
        k += 1;
    }
    let first = first.ok_or_else(|| WalkError::Page("No gallery pages were read.".into()))?;
    let found = u64::from(start_offset) + items.len() as u64;
    if let Some(s) = stated.filter(|&s| s > 0 && found < s) {
        warnings.push(format!("Found {found} of the {s} pictures the gallery states."));
    }
    if twice > 0 {
        let (one, it, its) = if twice == 1 {
            ("", "it was", "its")
        } else {
            ("s", "they were", "their")
        };
        notes.push(format!(
            "{twice} picture{one} had the same number as another one on the site's pages (the site's numbers start again on a later page), so {it} numbered by {its} place instead."
        ));
    }
    // named after the address as given, not with the parts added for paging
    let named = if resume.is_some() || first.url == first_url {
        page_url
    } else {
        first.url.as_str()
    };
    Ok(GalleryBatch {
        name: name_from_url(named)?,
        title: page_title(&first.html),
        stated,
        notes,
        warnings,
        items,
        stopped_early,
        site_used: None,
        tags: Vec::new(),
    })
}

/// A place on a page, as the JSON number it is (a page never holds 4 billion links).
fn index(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

/// `picturesOnPage`: a slide link that turned out to be a web page. Its picture's addresses, full size first: the
/// slide whose file name matches the thumbnail's or the page address's, else the page's only picture. Empty when it
/// can't tell which.
pub async fn pictures_on_page(
    net: &Net,
    url: &str,
    selector: Option<&str>,
    thumb: Option<&str>,
    stop: &Stop,
) -> Result<Vec<String>, WalkError> {
    let page = net.fetch_page(url, stop).await?;
    let slides = slides_on(&page.html, &page.url, selector, 1)?.slides;
    // the thumbnail's file name, and the page's (stem reads ?img=photo18.jpg as photo18)
    let mut wanted = HashSet::new();
    for u in thumb.into_iter().chain([url]).filter(|u| !u.is_empty()) {
        wanted.insert(stem_of(u)?);
    }
    let mut chosen = None;
    for s in &slides {
        let mut hit = false;
        for u in &s.urls {
            hit |= wanted.contains(&stem_of(u)?);
        }
        if hit {
            chosen = Some(s);
            break;
        }
    }
    let chosen = chosen.or(if slides.len() == 1 { slides.first() } else { None });
    Ok(chosen.map_or_else(Vec::new, |s| {
        s.urls
            .iter()
            .filter(|u| Some(u.as_str()) != thumb && without_hash(u) != without_hash(url))
            .cloned()
            .collect()
    }))
}
