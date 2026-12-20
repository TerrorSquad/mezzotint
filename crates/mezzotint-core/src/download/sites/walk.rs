//! The interpreter: a site definition turned into the same `GalleryBatch` the scraper walk gives (its list pages
//! read by its paging), a `[post]` page read for one picture's full size, a `[listing]` read for gallery addresses,
//! and a family's probe.
//!
//! Every request is a page on the page lane (`Net::get_page`), on the address' own site: each page address is
//! checked when it is asked for (templates, `{cursor}` values, next links, an assigned definition's pages) and a
//! redirect off the site isn't followed. Only the `full` values are ever pictures; `thumb` is kept, never asked for.

use super::def::{Paging, SiteDef, Title, redact};
use super::jpath;
use super::psl::same_site;
use crate::download::net::{Answer, Net, NetError, Page, captcha_sign, check_page, is_login_redirect};
use crate::download::walk::{GalleryBatch, GalleryItem, PageRead, PageSender, WalkError};
use crate::download::{Kind, Stop};
use crate::ports::http::is_challenge;
use crate::ports::port_util::site_of;
use crate::ports::scraper::{name_from_url, picture_identity};
use regex::RegexBuilder;
use scraper::{ElementRef, Html, Selector};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// The most list pages a gallery is read to, whatever its definition says.
pub const MAX_LIST_PAGES: u64 = 200;
/// The most pictures one gallery gives.
pub const MAX_PICTURES: usize = 10_000;
/// A listing's most galleries.
pub const MAX_LISTED: usize = 10_000;
/// The most pages one listing read follows.
pub const MAX_LISTING_PAGES: u32 = 50;
/// A failed item's words when the site shows no full size: never a sample in its place.
pub const GUESTS: &str =
    "The site doesn't show this picture's full size to guests: a sign-in from Settings › Sign-ins may help";

/// What a Test of a definition found, from at most three page requests (never a picture or thumbnail).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteTest {
    pub definition: Option<String>,
    pub title: Option<String>,
    /// Pictures on the first list page.
    pub pictures: usize,
    /// The first picture's full-size address, without its query values.
    pub first_full: Option<String>,
    /// Pictures on the first page with no full size (failed in a download).
    pub missing_full: usize,
    pub problem: Option<String>,
    /// No definition reads the address: the page reader downloads it (nothing was asked for).
    pub page_reader: bool,
}

/// One walk's context: the address, its variables, the pages read for them (each once), and an optional budget of
/// page requests (a Test's).
struct Walk<'a> {
    net: &'a Net,
    def: &'a SiteDef,
    stop: &'a Stop,
    address: String,
    origin: String,
    site: String,
    /// Already in address form (path groups and query values as the address has them, page values encoded).
    vars: HashMap<String, String>,
    /// Pages read once per walk, by address and whether they were asked for as JSON. A fallback's walk takes them
    /// over, so WordPress's page-reading fallback doesn't ask again for the post page the API walk already read.
    cache: HashMap<(bool, String), Answer>,
    /// A Test's page requests left. With a budget every page fetched is kept in `cache`, and a kept one is free.
    budget: Option<usize>,
    /// The editor's re-run as the owner types: no request at all, only the pages a Test kept.
    typing: bool,
    /// The first list page answered 401/403 without a captcha: a fallback may take over.
    refused: bool,
    /// A subscription's check: the pictures already had, and how many known pages in a row (after a page with
    /// something new) end the walk, as the page reader's `stop_after_known`.
    known: Option<(&'a HashSet<String>, u32)>,
    /// Each list page's pictures go here as they are read.
    pages: Option<&'a PageSender>,
}

/// Whether a list page's items are JSON or HTML elements.
fn wants_json(def: &SiteDef) -> bool {
    def.list.as_ref().is_some_and(|l| !l.json.is_empty())
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// A value from an address, decoded for reading (`a+b%21` is `a b!`).
fn decoded(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={s}").as_bytes())
        .next()
        .map_or_else(|| s.to_string(), |(_, v)| v.into_owned())
}

/// `s` against `base`, when it is a web address. An empty value is none (a site leaves a hidden picture's file address
/// empty), never the page it was read on.
fn resolve(base: &str, s: &str) -> Option<String> {
    if s.trim().is_empty() {
        return None;
    }
    let u = url::Url::parse(base).ok()?.join(s.trim()).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

/// Text with its runs of white space made one, or none when nothing is left.
fn words(s: &str) -> Option<String> {
    let text = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// The first text a JSON path reaches.
fn pick(v: &Value, path: &str) -> Option<String> {
    let steps = jpath::parse(path).ok()?;
    jpath::select(v, &steps).into_iter().find_map(jpath::text)
}

fn selector(css: &str) -> Result<Selector, WalkError> {
    Selector::parse(css).map_err(|_| WalkError::Page(format!("The CSS selector `{css}` doesn't parse")))
}

/// An element as an item: its attributes, its `text`, and its first picture's attributes under `img`, so `full`,
/// `thumb` and `{item.…}` read an HTML item the way they read a JSON one.
fn element_json(e: ElementRef, img: &Selector) -> Value {
    let attrs = |e: ElementRef| -> Map<String, Value> {
        e.value()
            .attrs()
            .map(|(k, v)| (k.to_string(), Value::from(v)))
            .collect()
    };
    let mut m = attrs(e);
    let text: Vec<&str> = e.text().flat_map(str::split_whitespace).collect();
    m.insert("text".into(), text.join(" ").into());
    if let Some(i) = e.select(img).next() {
        m.insert("img".into(), Value::Object(attrs(i)));
    }
    Value::Object(m)
}

/// A captcha in an answer that should have been the site's data.
fn bot_check(url: &str, body: &str) -> Option<WalkError> {
    captcha_sign(body).map(|sign| {
        WalkError::Net(NetError::BotCheck {
            message: format!("The site showed a captcha and no pictures. Found {sign}"),
            url: url.to_string(),
            kind: Kind::Page,
            refused: false,
            sign_in: false,
        })
    })
}

/// A plain refusal of an API page: 401/403 with no captcha or bot check, and not a login page. Only this lets a
/// `fallback` read the site's pages instead.
fn plain_refusal(asked: &str, a: &Answer) -> bool {
    matches!(a.status, 401 | 403)
        && captcha_sign(&a.body).is_none()
        && !is_challenge(&a.body)
        && !is_login_redirect(asked, &a.url)
}

/// One list page read: its items, and where the next page is.
#[derive(Debug, Default)]
pub(crate) struct PageItems {
    pub items: Vec<Value>,
    pub cursor: Option<String>,
    pub next: Option<String>,
}

/// A list page's answer as items (pure: the proptest feeds it random JSON). `site` names the site in the words.
pub(crate) fn page_items(def: &SiteDef, site: &str, page: &Page) -> Result<PageItems, WalkError> {
    let Some(list) = &def.list else {
        return Err(WalkError::Page("This definition lists galleries, not pictures".into()));
    };
    let mut out = PageItems::default();
    if list.json.is_empty() {
        if serde_json::from_str::<Value>(&page.html).is_ok_and(|v| v.is_object() || v.is_array()) {
            return Err(WalkError::Page(format!(
                "{site} answered something that isn't a page at {}",
                redact(&page.url)
            )));
        }
        let doc = Html::parse_document(&page.html);
        if let Some(css) = &list.css {
            let img = selector("img")?;
            out.items = doc
                .select(&selector(css)?)
                .take(MAX_PICTURES)
                .map(|e| element_json(e, &img))
                .collect();
        }
        if let Some(css) = &list.next_css {
            out.next = doc
                .select(&selector(css)?)
                .find_map(|e| e.value().attr("href").and_then(|h| resolve(&page.url, h)));
        }
        return Ok(out);
    }
    let v: Value = serde_json::from_str(&page.html).map_err(|_| {
        bot_check(&page.url, &page.html).unwrap_or_else(|| {
            WalkError::Page(format!(
                "{site} answered something that isn't JSON at {}",
                redact(&page.url)
            ))
        })
    })?;
    for path in &list.json {
        let Ok(steps) = jpath::parse(path) else { continue };
        // a bare `[*]` reads an answer that is a list: an object (a wrapper that leaves its list out when it is
        // empty) holds no items, never its own fields as pictures
        if steps == [jpath::Step::All] && !v.is_array() {
            continue;
        }
        let hits = jpath::select(&v, &steps);
        let items: Vec<Value> = match hits.as_slice() {
            [Value::Array(a)] => a.iter().take(MAX_PICTURES).cloned().collect(),
            _ => hits.into_iter().take(MAX_PICTURES).cloned().collect(),
        };
        if !items.is_empty() {
            out.items = items;
            break;
        }
    }
    out.cursor = list.cursor.as_deref().and_then(|c| pick(&v, c));
    Ok(out)
}

/// One item as a picture of the gallery. `fill` builds its own page from `page_url`.
pub(crate) fn to_item(
    def: &SiteDef,
    item: &Value,
    list_page: &str,
    offset: u32,
    on_page: u32,
    page_url: Option<String>,
) -> GalleryItem {
    let list = def.list.as_ref();
    let mut variants: Vec<String> = Vec::new();
    // with [post] the full size is on the item's own page, read only when the picture is still missing
    if let (None, Some(l)) = (&def.post, list) {
        // `full_base`: values beside another of the item's addresses (a file name in that file's folder)
        let base = match &l.full_base {
            Some(p) => pick(item, p).and_then(|b| resolve(list_page, &b)),
            None => Some(list_page.to_string()),
        };
        let only = l
            .full_match
            .as_deref()
            .and_then(|r| RegexBuilder::new(r).size_limit(64 * 1024).build().ok());
        for path in &l.full {
            if let Some(u) = base
                .as_deref()
                .and_then(|b| pick(item, path).and_then(|s| resolve(b, &s)))
                && only.as_ref().is_none_or(|re| re.is_match(&u))
                && !variants.contains(&u)
            {
                variants.push(u);
            }
        }
    }
    let thumb = list
        .and_then(|l| l.thumb.iter().find_map(|p| pick(item, p)))
        .and_then(|s| resolve(list_page, &s));
    GalleryItem {
        offset,
        via: page_url.clone().unwrap_or_else(|| format!("{list_page}#{offset}")),
        thumb,
        variants,
        measure: false,
        page: Some(list_page.to_string()),
        on_page: Some(on_page),
        shown_on: page_url,
    }
}

impl<'a> Walk<'a> {
    fn new(net: &'a Net, def: &'a SiteDef, url: &str, stop: &'a Stop) -> Result<Walk<'a>, WalkError> {
        let bad = || WalkError::Page(format!("Not a web address: {}", redact(url)));
        let u = url::Url::parse(url).map_err(|_| bad())?;
        if !matches!(u.scheme(), "http" | "https") {
            return Err(bad());
        }
        let site = site_of(url).map_err(|_| bad())?;
        let mut vars = HashMap::new();
        let target = match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_string(),
        };
        if let Some(c) = def.path_res.iter().find_map(|r| r.captures(&target)) {
            for r in &def.path_res {
                for name in r.capture_names().flatten() {
                    if let Some(m) = c.name(name) {
                        vars.insert(name.to_string(), m.as_str().to_string());
                    }
                }
            }
        }
        Ok(Walk {
            net,
            def,
            stop,
            address: url.to_string(),
            origin: u.origin().ascii_serialization(),
            site,
            vars,
            cache: HashMap::new(),
            budget: None,
            typing: false,
            refused: false,
            known: None,
            pages: None,
        })
    }

    /// A template with its variables put in; `extra` are the walk's own (`page`, `offset`, `cursor`).
    fn fill(&self, t: &str, extra: &[(&str, String)], item: Option<&Value>) -> String {
        let mut out = String::new();
        let mut rest = t;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let Some(len) = rest[open..].find('}') else {
                out.push_str(&rest[open..]);
                return out;
            };
            let name = &rest[open + 1..open + len];
            let value = if name == "origin" {
                Some(self.origin.clone())
            } else if name == "item" {
                // a list of bare ids (`[1, 2]`): the item is its own value
                item.and_then(jpath::text).map(|s| enc(&s))
            } else if let Some(field) = name.strip_prefix("item.") {
                item.and_then(|v| pick(v, field)).map(|s| enc(&s))
            } else {
                extra
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v.clone())
                    .or_else(|| self.vars.get(name).cloned())
            };
            out.push_str(&value.unwrap_or_default());
            rest = &rest[open + len + 1..];
        }
        out.push_str(rest);
        out
    }

    /// A page must be on the address' site, whatever built it (a template, a cursor, a next link, an assigned
    /// definition whose hosts aren't the address').
    fn on_site(&self, url: &str) -> Result<(), WalkError> {
        if same_site(url, &self.address) {
            return Ok(());
        }
        Err(WalkError::Page(format!(
            "{} is on another site than the address ({}), and a site definition only reads pages on the address' \
             own site",
            redact(url),
            self.site
        )))
    }

    /// A net error in a definition's words: a bot check, a refusal and a stop stay what they are (the job handles
    /// them); the rest say which page, without its query values.
    fn net_err(url: &str, e: NetError) -> WalkError {
        match e {
            NetError::BotCheck { .. } | NetError::Blocked(..) | NetError::Stopped | NetError::Thumbnail(_) => {
                WalkError::Net(e)
            }
            NetError::OffSite(m) => WalkError::Page(m),
            e => {
                let cause = super::super::health::net_cause(&e);
                WalkError::Read(format!("Couldn't read {}: {e}", redact(url)), cause)
            }
        }
    }

    /// `net_err`, but a timeout, a dropped connection or a server error stays a net error: a `[post]` page's
    /// passing failure is tried again like a picture's, never taken for "no full size".
    fn post_err(url: &str, e: NetError) -> WalkError {
        match e {
            NetError::Timeout { .. } | NetError::Network(_) | NetError::Status(_) | NetError::TooManyRedirects => {
                WalkError::Net(e)
            }
            e => Walk::net_err(url, e),
        }
    }

    async fn fetch(&mut self, url: &str, json: bool) -> Result<Answer, WalkError> {
        self.ask(url, json).await?.map_err(|e| Walk::net_err(url, e))
    }

    /// One page on the address' site, within a Test's budget; the net error as it came.
    async fn ask(&mut self, url: &str, json: bool) -> Result<Result<Answer, NetError>, WalkError> {
        self.on_site(url)?;
        let Some(left) = self.budget else {
            return Ok(self.net.get_page(url, self.stop, json, true).await);
        };
        let key = (json, url.to_string());
        if let Some(a) = self.cache.get(&key) {
            return Ok(Ok(a.clone()));
        }
        if left == 0 {
            return Err(WalkError::Page(if self.typing {
                format!("Press Test to read {}", redact(url))
            } else {
                "A Test reads at most three pages".into()
            }));
        }
        self.budget = Some(left - 1);
        let got = self.net.get_page(url, self.stop, json, true).await;
        if let Ok(a) = &got {
            self.cache.insert(key, a.clone());
        }
        Ok(got)
    }

    /// A page read once per walk (the address' own page serves its variables and the title).
    async fn cached(&mut self, url: &str, json: bool) -> Result<Page, WalkError> {
        // a kept page is read only for the address' own site, as a fetched one is
        self.on_site(url)?;
        let key = (json, url.to_string());
        let a = if let Some(a) = self.cache.get(&key) {
            a.clone()
        } else {
            let a = self.fetch(url, json).await?;
            self.cache.insert(key, a.clone());
            a
        };
        check_page(url, a).map_err(|e| Walk::net_err(url, e))
    }

    /// `[vars]`: query values first, then values read from pages.
    async fn read_vars(&mut self) -> Result<(), WalkError> {
        let query: Vec<(String, String)> = url::Url::parse(&self.address)
            .ok()
            .and_then(|u| u.query().map(String::from))
            .unwrap_or_default()
            .split('&')
            .filter_map(|p| p.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
            .collect();
        let def = self.def;
        let pattern = |r: &Option<String>, s: &str| -> Option<String> {
            let Some(r) = r else { return Some(s.to_string()) };
            let re = RegexBuilder::new(r).size_limit(64 * 1024).build().ok()?;
            let c = re.captures(s)?;
            c.get(1).or_else(|| c.get(0)).map(|m| m.as_str().to_string())
        };
        for (name, v) in &def.vars {
            if let Some(q) = &v.query {
                let raw = query.iter().find(|(k, _)| k == q).map_or("", |(_, v)| v.as_str());
                let value = pattern(&v.regex, raw).unwrap_or_default();
                self.vars.insert(name.clone(), value);
            }
        }
        for (name, v) in &def.vars {
            let Some(css) = &v.page else { continue };
            let url = v
                .url
                .as_ref()
                .map_or_else(|| self.address.clone(), |t| self.fill(t, &[], None));
            let page = self.cached(&url, false).await?;
            let doc = Html::parse_document(&page.html);
            let found = doc.select(&selector(css)?).next().and_then(|e| match &v.attr {
                Some(a) => e.value().attr(a).map(String::from),
                None => Some(e.text().collect::<String>().trim().to_string()),
            });
            let value = found.and_then(|s| pattern(&v.regex, &s)).filter(|s| !s.is_empty());
            let Some(value) = value else {
                return Err(WalkError::Page(format!(
                    "{} doesn't show `{name}` at {}",
                    self.site,
                    redact(&url)
                )));
            };
            self.vars.insert(name.clone(), enc(&value));
        }
        Ok(())
    }

    /// `[gallery]`'s title, when it says one: a template, or a value read from a page. A title that can't be read
    /// is none (the first item's, then the address' name stand in).
    async fn title(&mut self) -> Option<String> {
        let title = self.def.gallery.as_ref()?.title.as_ref()?;
        if let Title::Template(t) = title {
            return words(&decoded(&self.fill(t, &[], None)));
        }
        for r in title.reads() {
            // a Test's last request is the list page's: a title read never takes it (a page already read is free)
            let url = r
                .url
                .as_ref()
                .map_or_else(|| self.address.clone(), |t| self.fill(t, &[], None));
            if !self.cache.contains_key(&(r.json.is_some(), url.clone())) && self.budget.is_some_and(|left| left <= 1) {
                continue;
            }
            if let Some(text) = self.read_one(r, &url).await.as_deref().and_then(words) {
                return Some(text);
            }
        }
        None
    }

    /// `[gallery]`'s `tags` and `artist`: every match on the address' own page, when this walk read it (as its list
    /// page, a variable's or the title's); never a request of its own. Cleaned, at most `MAX_TAGS`.
    fn source_tags(&self) -> Vec<String> {
        let Some(g) = &self.def.gallery else { return Vec::new() };
        let mut raw: Vec<String> = Vec::new();
        for r in [&g.tags, &g.artist]
            .into_iter()
            .flatten()
            .flat_map(super::def::Reads::reads)
        {
            let Some(a) = self.cache.get(&(r.json.is_some(), self.address.clone())) else {
                continue;
            };
            if !(200..300).contains(&a.status) {
                continue;
            }
            if let Some(path) = &r.json {
                let (Ok(v), Ok(steps)) = (serde_json::from_str::<Value>(&a.body), jpath::parse(path)) else {
                    continue;
                };
                for hit in jpath::select(&v, &steps) {
                    match hit {
                        Value::Array(items) => raw.extend(items.iter().filter_map(jpath::text)),
                        v => raw.extend(jpath::text(v)),
                    }
                }
            } else if let Some(Ok(sel)) = r.css.as_deref().map(Selector::parse) {
                let doc = Html::parse_document(&a.body);
                raw.extend(doc.select(&sel).filter_map(|e| match &r.attr {
                    Some(at) => e.value().attr(at).map(String::from),
                    None => Some(e.text().collect::<Vec<_>>().join(" ")),
                }));
            }
        }
        crate::organise::clean_tags(raw.iter().map(String::as_str))
    }

    async fn read_one(&mut self, r: &super::def::Read, url: &str) -> Option<String> {
        let page = self.cached(url, r.json.is_some()).await.ok()?;
        if let Some(path) = &r.json {
            return pick(&serde_json::from_str(&page.html).ok()?, path);
        }
        let doc = Html::parse_document(&page.html);
        let e = doc.select(&selector(r.css.as_deref()?).ok()?).next()?;
        Some(match &r.attr {
            Some(a) => e.value().attr(a)?.to_string(),
            None => e.text().collect::<Vec<_>>().join(" "),
        })
    }

    /// The list pages, by the definition's paging, up to `max_pages`.
    #[allow(clippy::too_many_lines)] // one paging loop: every way it ends reads best in one place
    async fn items(&mut self, max_pages: u64) -> Result<GalleryBatch, WalkError> {
        let def = self.def;
        let Some(list) = &def.list else {
            return Err(WalkError::Page(
                "This definition lists galleries, not pictures: press Find its galleries".into(),
            ));
        };
        self.read_vars().await?;
        let title = self.title().await;
        let json = wants_json(def);
        let max_pages = list
            .max_pages
            .unwrap_or(MAX_LIST_PAGES)
            .min(MAX_LIST_PAGES)
            .min(max_pages);
        let start = list.page_start.unwrap_or(1);
        let per = list.per_page;
        let mut warnings = Vec::new();
        let mut items: Vec<GalleryItem> = Vec::new();
        let mut first_title: Option<String> = None;
        let mut seen_pages: HashSet<String> = HashSet::new();
        let mut seen_items: HashSet<String> = HashSet::new();
        let mut cursor: Option<String> = None;
        let mut next: Option<String> = None;
        let (mut seen_new, mut known_pages, mut stopped_early) = (false, 0u32, false);
        for k in 0..max_pages {
            let template = match (k, &list.first) {
                (0, Some(f)) => f.as_str(),
                _ => list.url.as_str(),
            };
            let url = match list.paging {
                Paging::Number => self.fill(template, &[("page", start.saturating_add(k).to_string())], None),
                Paging::Offset => {
                    let offset = k.saturating_mul(per.unwrap_or(0));
                    self.fill(template, &[("offset", offset.to_string())], None)
                }
                Paging::Cursor => {
                    let c = if k == 0 {
                        String::new()
                    } else {
                        match cursor.take() {
                            Some(c) => enc(&c),
                            None => break,
                        }
                    };
                    self.fill(template, &[("cursor", c)], None)
                }
                Paging::Single if k > 0 => break,
                Paging::Single => self.fill(template, &[], None),
                Paging::Next => {
                    if k == 0 {
                        self.fill(template, &[], None)
                    } else {
                        match next.take() {
                            Some(n) => n,
                            None => break,
                        }
                    }
                }
            };
            // the same address again: the site's cursor or next link went round in a loop
            if !seen_pages.insert(url.clone()) {
                break;
            }
            if k > 0
                && let Err(WalkError::Page(m)) = self.on_site(&url)
            {
                // a cursor or next link that leaves the site: what was read stands, and the job says why it ended
                warnings.push(m);
                break;
            }
            if k == 0 {
                self.on_site(&url)?;
            }
            // a list page this walk already read (the address' own page, read for its variables or title) isn't asked
            // for again
            let a = match self.cache.get(&(json, url.clone())) {
                Some(a) => a.clone(),
                None => self.fetch(&url, json).await?,
            };
            // the first list page is kept for `[gallery]` tags, read from pages the walk asks for anyway
            if k == 0 {
                self.cache.entry((json, url.clone())).or_insert_with(|| a.clone());
            }
            if k > 0 && list.end_status.contains(&a.status) {
                break;
            }
            if k == 0 && json && plain_refusal(&url, &a) {
                self.refused = true;
            }
            let body_for_captcha = (k == 0).then(|| a.body.clone());
            let page = check_page(&url, a).map_err(|e| Walk::net_err(&url, e))?;
            let read = page_items(def, &self.site, &page)?;
            if read.items.is_empty() {
                if let Some(e) = body_for_captcha.and_then(|b| bot_check(&url, &b)) {
                    return Err(e);
                }
                break;
            }
            let count = read.items.len();
            let page_start = items.len();
            let mut added = 0;
            for (i, item) in read.items.iter().enumerate() {
                let page_url = match &list.page_url {
                    Some(t) => resolve(&page.url, &self.fill(t, &[], Some(item))),
                    None if list.css.is_some() => list
                        .attr
                        .as_deref()
                        .and_then(|a| pick(item, &format!("[\"{a}\"]")))
                        .and_then(|s| resolve(&page.url, &s)),
                    None => None,
                };
                let offset = u32::try_from(items.len()).unwrap_or(u32::MAX);
                let on_page = u32::try_from(i).unwrap_or(u32::MAX);
                let it = to_item(def, item, &page.url, offset, on_page, page_url);
                // a picture seen on an earlier page (a site ignoring the page number) isn't a new one
                let key = it
                    .shown_on
                    .clone()
                    .or_else(|| it.variants.first().cloned())
                    .or_else(|| it.thumb.clone())
                    .unwrap_or_else(|| item.to_string());
                if !seen_items.insert(key) {
                    continue;
                }
                if first_title.is_none() {
                    first_title = list.item_title.as_deref().and_then(|p| pick(item, p));
                }
                items.push(it);
                added += 1;
                if items.len() >= MAX_PICTURES {
                    warnings.push(format!(
                        "Only the first {MAX_PICTURES} pictures were read: the most one gallery gives."
                    ));
                    break;
                }
            }
            if let Some(to) = self.pages
                && added > 0
            {
                let _ = to.send(PageRead {
                    name: name_from_url(&self.address)?,
                    title: title.clone().or_else(|| first_title.clone()),
                    stated: None,
                    site_used: Some(def.id.clone()),
                    items: items[page_start..].to_vec(),
                });
            }
            if let Some((known, enough)) = self.known {
                // a picture with no full size (hidden from guests) is never saved, so never known: it says nothing
                // about whether the page is new
                let page_known = items[page_start..]
                    .iter()
                    .filter(|it| !it.variants.is_empty() || it.shown_on.is_some())
                    .all(|it| {
                        it.variants
                            .iter()
                            .map(String::as_str)
                            .chain(it.thumb.as_deref())
                            .filter_map(picture_identity)
                            .any(|i| known.contains(&i))
                    });
                // counted only once a page showed something new, as the page reader does: a site adds at the top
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
            if added == 0 || items.len() >= MAX_PICTURES || per.is_some_and(|p| (count as u64) < p) {
                break;
            }
            cursor = read.cursor;
            next = read.next;
        }
        Ok(GalleryBatch {
            name: name_from_url(&self.address)?,
            title: title.or(first_title),
            stated: None,
            items,
            notes: Vec::new(),
            warnings,
            stopped_early,
            site_used: Some(def.id.clone()),
            tags: self.source_tags(),
        })
    }
}

/// A gallery's pictures as its definition reads them.
pub async fn items(net: &Net, def: &SiteDef, url: &str, stop: &Stop) -> Result<GalleryBatch, WalkError> {
    items_with(net, def, None, url, stop, None, None).await
}

/// `items`, and when the first API list page answers 401/403 (never a captcha or a login page) and `fallback` is
/// given, the walk once more with it, said in the batch's notes. `known` is a subscription check's (see `Walk`).
#[allow(clippy::implicit_hasher)] // the page reader's `GalleryOptions::known` is a plain HashSet
pub async fn items_with(
    net: &Net,
    def: &SiteDef,
    fallback: Option<&SiteDef>,
    url: &str,
    stop: &Stop,
    known: Option<(&HashSet<String>, u32)>,
    pages: Option<&PageSender>,
) -> Result<GalleryBatch, WalkError> {
    let mut w = Walk::new(net, def, url, stop)?;
    w.known = known;
    w.pages = pages;
    match w.items(MAX_LIST_PAGES).await {
        Err(e) if w.refused && !stop.is_stopped() && fallback.is_some() => {
            let Some(fb) = fallback else { return Err(e) };
            // the pages are read at the fallback's pace, not the refused API's
            let _hints = net.hold_hints(&site_of(url).unwrap_or_default(), super::hints(fb));
            let mut fw = Walk::new(net, fb, url, stop)?;
            fw.known = known;
            fw.pages = pages;
            fw.cache = std::mem::take(&mut w.cache);
            let mut batch = fw.items(MAX_LIST_PAGES).await?;
            batch.notes.push(format!(
                "{} refused its API to guests, so its pages were read with “{}” instead.",
                site_of(url).unwrap_or_default(),
                fb.name
            ));
            Ok(batch)
        }
        r => r,
    }
}

/// One picture's full size from its own page (`[post]`): every address its selector or path gives, first first.
/// `address` is the gallery's: the page must be on its site.
pub async fn full_from_post(
    net: &Net,
    def: &SiteDef,
    address: &str,
    page_url: &str,
    stop: &Stop,
) -> Result<Vec<String>, WalkError> {
    let mut w = Walk::new(net, def, address, stop)?;
    post_page(&mut w, page_url).await
}

async fn post_page(w: &mut Walk<'_>, page_url: &str) -> Result<Vec<String>, WalkError> {
    let Some(post) = &w.def.post else {
        return Ok(Vec::new());
    };
    let a = w
        .ask(page_url, post.json.is_some())
        .await?
        .map_err(|e| Walk::post_err(page_url, e))?;
    let page = check_page(page_url, a).map_err(|e| Walk::post_err(page_url, e))?;
    let mut out: Vec<String> = Vec::new();
    if let Some(path) = &post.json {
        let v: Value = serde_json::from_str(&page.html).map_err(|_| {
            bot_check(page_url, &page.html).unwrap_or_else(|| {
                WalkError::Page(format!(
                    "{} answered something that isn't JSON at {}",
                    w.site,
                    redact(page_url)
                ))
            })
        })?;
        let steps = jpath::parse(path).map_err(WalkError::Page)?;
        out.extend(
            jpath::select(&v, &steps)
                .into_iter()
                .filter_map(jpath::text)
                .filter_map(|s| resolve(&page.url, &s)),
        );
    } else if let Some(css) = &post.css {
        let doc = Html::parse_document(&page.html);
        for e in doc.select(&selector(css)?) {
            let v = match &post.attr {
                Some(a) => e.value().attr(a),
                None => e.value().attr("src").or_else(|| e.value().attr("href")),
            };
            out.extend(v.and_then(|s| resolve(&page.url, s)));
        }
        if out.is_empty()
            && let Some(e) = bot_check(page_url, &page.html)
        {
            return Err(e);
        }
    }
    out.dedup();
    Ok(out)
}

/// A listing's galleries with the words each link shows (its title, for the owner's title words): same-site,
/// without repeats, in page order, from up to `MAX_LISTING_PAGES` pages when `next_css` names the next one.
/// `gallery_re` is the owner's gallery link pattern (`gallery_pattern`), which `[listing] pattern = "gallery"` reads.
/// `seen` is a subscription check's galleries listed before: a page whose gallery links were all seen ends the read
/// (newest first, so nothing new lies past it), as the page reader stops at known pages.
#[allow(clippy::implicit_hasher)] // the subscription's seen list, collected as a plain HashSet
pub async fn listing_titled(
    net: &Net,
    def: &SiteDef,
    url: &str,
    gallery_re: Option<&regex::Regex>,
    stop: &Stop,
    seen: Option<&HashSet<String>>,
) -> Result<Vec<(String, Option<String>)>, WalkError> {
    let Some(l) = &def.listing else {
        return Err(WalkError::Page("This definition reads galleries, not a listing".into()));
    };
    let mut w = Walk::new(net, def, url, stop)?;
    w.read_vars().await?;
    let own = url.split('#').next().unwrap_or(url).to_string();
    let mut found: Vec<(String, Option<String>)> = Vec::new();
    let mut at = own.clone();
    let mut seen_pages = HashSet::new();
    for k in 0..MAX_LISTING_PAGES {
        if !seen_pages.insert(at.clone()) || (k > 0 && w.on_site(&at).is_err()) {
            break;
        }
        // `cached`: a variable read from the listing's own page already fetched it
        let page = w.cached(&at, l.json.is_some()).await?;
        let before = found.len();
        let mut next_page = None;
        if let Some(path) = &l.json {
            let v: Value = serde_json::from_str(&page.html).map_err(|_| {
                bot_check(&at, &page.html).unwrap_or_else(|| {
                    WalkError::Page(format!(
                        "{} answered something that isn't JSON at {}",
                        w.site,
                        redact(&at)
                    ))
                })
            })?;
            let steps = jpath::parse(path).map_err(WalkError::Page)?;
            found.extend(
                jpath::select(&v, &steps)
                    .into_iter()
                    .filter_map(jpath::text)
                    .filter_map(|s| resolve(&page.url, &s))
                    .map(|u| (u, None)),
            );
        } else {
            let doc = Html::parse_document(&page.html);
            let links = match (&l.css, &l.pattern) {
                (Some(css), _) => selector(css)?,
                (None, Some(_)) => selector("a[href]")?,
                (None, None) => return Err(WalkError::Page("This listing names no links to read".into())),
            };
            for e in doc.select(&links) {
                let href = e.value().attr(l.attr.as_deref().unwrap_or("href"));
                let Some(u) = href.and_then(|h| resolve(&page.url, h)) else {
                    continue;
                };
                if l.pattern.is_some() {
                    // the bookmarklet's rule: the link's path and query match the gallery pattern
                    let Ok(parsed) = url::Url::parse(&u) else { continue };
                    let target = match parsed.query() {
                        Some(q) => format!("{}?{q}", parsed.path()),
                        None => parsed.path().to_string(),
                    };
                    if !gallery_re.is_some_and(|re| re.is_match(&target)) {
                        continue;
                    }
                }
                let text = e.text().flat_map(str::split_whitespace).collect::<Vec<_>>().join(" ");
                found.push((u, (!text.is_empty()).then_some(text)));
            }
            if let Some(css) = &l.next_css {
                next_page = doc
                    .select(&selector(css)?)
                    .find_map(|e| e.value().attr("href").and_then(|h| resolve(&page.url, h)));
            }
        }
        if k == 0
            && found.len() == before
            && let Some(e) = bot_check(&at, &page.html)
        {
            return Err(e);
        }
        // only the page's links on the listing's own site count: the others are dropped below, never seen
        let all_seen = seen.is_some_and(|seen| {
            let mut on_site = found[before..]
                .iter()
                .filter(|(u, _)| same_site(u, &w.address))
                .peekable();
            on_site.peek().is_some() && on_site.all(|(u, _)| seen.contains(u.split('#').next().unwrap_or(u)))
        });
        match next_page {
            Some(_) if all_seen => break,
            Some(n) if found.len() < MAX_LISTED => at = n.split('#').next().unwrap_or(&n).to_string(),
            _ => break,
        }
    }
    let mut seen = HashSet::new();
    // one address per gallery, without its fragment: `/g/1#top` and `/g/1` are the same gallery
    let found = found
        .into_iter()
        .map(|(u, t)| (u.split('#').next().unwrap_or(&u).to_string(), t))
        .filter(|(u, _)| same_site(u, &w.address) && !seen_pages.contains(u) && seen.insert(u.clone()))
        .take(MAX_LISTED)
        .collect();
    Ok(found)
}

/// What a family probe found.
#[derive(Clone, Debug)]
pub enum Probed {
    Found(Arc<SiteDef>),
    /// Every candidate answered clearly that it doesn't run there (an answer without its mark, or a 404):
    /// remembered for the site.
    NotThere,
    /// No match, but some answer wasn't clear (a server error, a refusal with no fallback): nothing is remembered,
    /// so the next download asks again.
    Unsure,
}

/// The first candidate family whose `[detect]` finds something at the address' site: one page request each, and
/// one in all when they ask the same address. A bot check, a rate limit, a stop or a network error is passed up and
/// nothing is decided.
pub async fn probe(net: &Net, candidates: &[Arc<SiteDef>], url: &str, stop: &Stop) -> Result<Probed, WalkError> {
    probe_counted(net, candidates, url, stop).await.0
}

/// `probe`, and how many requests it made.
pub(crate) async fn probe_counted(
    net: &Net,
    candidates: &[Arc<SiteDef>],
    url: &str,
    stop: &Stop,
) -> (Result<Probed, WalkError>, usize) {
    let mut asked = 0;
    let mut unsure = false;
    let mut answers: HashMap<(String, bool), Answer> = HashMap::new();
    for def in candidates.iter().take(2) {
        let Some(d) = &def.detect else { continue };
        let mut w = match Walk::new(net, def, url, stop) {
            Ok(w) => w,
            Err(e) => return (Err(e), asked),
        };
        let at = w.fill(&d.url, &[], None);
        let key = (at.clone(), !d.json.is_empty());
        let a = if let Some(a) = answers.get(&key) {
            a.clone()
        } else {
            asked += 1;
            match w.fetch(&at, key.1).await {
                Ok(a) => {
                    answers.insert(key, a.clone());
                    a
                }
                Err(e) => return (Err(e), asked),
            }
        };
        // an API closed to guests is still this software's when the family can read its pages instead
        if plain_refusal(&at, &a) {
            if def.fallback.is_some() {
                return (Ok(Probed::Found(def.clone())), asked);
            }
            unsure = true;
            continue;
        }
        // only a page that answered, or one plainly not there, says the software doesn't run here
        let clear = (200..300).contains(&a.status) || a.status == 404;
        let page = match check_page(&at, a) {
            Ok(p) => p,
            Err(e @ (NetError::BotCheck { .. } | NetError::Blocked(..))) => return (Err(WalkError::Net(e)), asked),
            Err(_) => {
                unsure |= !clear;
                continue;
            }
        };
        let found = if let Some(css) = &d.css {
            Selector::parse(css).is_ok_and(|s| Html::parse_document(&page.html).select(&s).next().is_some())
        } else {
            serde_json::from_str::<Value>(&page.html).is_ok_and(|v| {
                d.json
                    .iter()
                    .filter_map(|p| jpath::parse(p).ok())
                    .any(|steps| !jpath::select(&v, &steps).is_empty())
            })
        };
        if found {
            return (Ok(Probed::Found(def.clone())), asked);
        }
        unsure |= !clear;
    }
    (Ok(if unsure { Probed::Unsure } else { Probed::NotThere }), asked)
}

/// Pages a Test read, by whether they were asked for as JSON and their address.
pub type TestCache = HashMap<(bool, String), Answer>;

/// A Test: the first list page and, with `[post]`, the first picture's own page, within `budget` page requests.
/// `pages` are pages read before (free); every page this Test reads is added, and the good ones (2xx, no bot check
/// or login) come back: a failed answer is asked for again on the next press. `typing` asks for nothing: a page not
/// kept ends the walk with "Press Test to read …".
pub async fn test(
    net: &Net,
    def: &SiteDef,
    url: &str,
    stop: &Stop,
    budget: usize,
    typing: bool,
    pages: TestCache,
) -> (SiteTest, TestCache) {
    let mut out = SiteTest {
        definition: Some(def.id.clone()),
        ..SiteTest::default()
    };
    let mut w = match Walk::new(net, def, url, stop) {
        Ok(w) => w,
        Err(e) => {
            out.problem = Some(e.to_string());
            return (out, pages);
        }
    };
    w.budget = Some(if typing { 0 } else { budget });
    w.typing = typing;
    w.cache = pages;
    let batch = match w.items(1).await {
        Ok(b) => b,
        Err(e) => {
            out.problem = Some(e.to_string());
            return (out, good_pages(w.cache));
        }
    };
    out.title = batch.title.clone();
    out.pictures = batch.items.len();
    if def.post.is_some() {
        if let Some(page) = batch.items.first().and_then(|i| i.shown_on.clone()) {
            match post_page(&mut w, &page).await {
                Ok(found) => out.first_full = found.first().map(|u| redact(u)),
                Err(e) => out.problem = Some(e.to_string()),
            }
        }
        out.missing_full = batch.items.iter().filter(|i| i.shown_on.is_none()).count();
    } else {
        out.first_full = batch.items.iter().find_map(|i| i.variants.first()).map(|u| redact(u));
        out.missing_full = batch.items.iter().filter(|i| i.variants.is_empty()).count();
    }
    if out.pictures == 0 && out.problem.is_none() {
        out.problem = Some("The first list page showed no pictures".into());
    }
    (out, good_pages(w.cache))
}

/// Only answers a walk can read again: a refusal, a rate limit or a bot check is asked for anew next time.
fn good_pages(mut pages: TestCache) -> TestCache {
    pages.retain(|(_, url), a| check_page(url, a.clone()).is_ok());
    pages
}

#[cfg(test)]
mod tests {
    use super::{GUESTS, page_items, to_item};
    use crate::download::net::Page;
    use crate::download::sites::def::{SiteDef, Source, parse};
    use proptest::prelude::*;
    use serde_json::{Value, json};

    const API: &str = r#"format = 1
id = "album-api"
name = "Album API"
kind = "site"
hosts = ["example.org"]
paths = ['^/album/(?<album>\d+)']

[list]
url = "{origin}/api/album/{album}/photos?page={page}"
per_page = 7
json = ["photos[*]"]
full = ["file_url", "original"]
thumb = "preview_url"
item_title = "title"
"#;

    fn def(text: &str) -> SiteDef {
        parse(text, Source::Builtin).unwrap()
    }

    fn page(body: &str) -> Page {
        Page {
            html: body.into(),
            url: "https://example.org/api/album/3/photos?page=1".into(),
        }
    }

    #[test]
    fn items_take_full_sizes_never_samples() {
        let d = def(API);
        let body = json!({ "photos": [
            { "file_url": "/p/a.jpg", "preview_url": "/thumbs/a.jpg" },
            { "sample_url": "/samples/b.jpg", "preview_url": "/thumbs/b.jpg" },
        ]})
        .to_string();
        let read = page_items(&d, "example.org", &page(&body)).unwrap();
        let p = page(&body);
        let a = to_item(&d, &read.items[0], &p.url, 0, 0, None);
        assert_eq!(a.variants, ["https://example.org/p/a.jpg"]);
        assert_eq!(a.thumb.as_deref(), Some("https://example.org/thumbs/a.jpg"));
        assert_eq!(a.via, format!("{}#0", p.url));
        let b = to_item(&d, &read.items[1], &p.url, 1, 1, None);
        assert!(b.variants.is_empty(), "{b:?}");
        assert_ne!(GUESTS, "");
    }

    #[test]
    fn empty_full_size_is_none_not_the_page() {
        let d = def(API);
        let body = json!({ "photos": [{ "file_url": "", "sample_url": "/samples/b.jpg" }] }).to_string();
        let p = page(&body);
        let read = page_items(&d, "example.org", &p).unwrap();
        assert_eq!(
            to_item(&d, &read.items[0], &p.url, 0, 0, None).variants,
            Vec::<String>::new()
        );
    }

    #[test]
    fn bare_list_path_reads_only_a_list() {
        let d = def(&API.replace(r#"json = ["photos[*]"]"#, r#"json = ["photos[*]", "[*]"]"#));
        let empty = page_items(&d, "example.org", &page(r#"{"@attributes":{"count":0}}"#)).unwrap();
        assert!(empty.items.is_empty(), "{:?}", empty.items);
        let bare = page_items(&d, "example.org", &page(r#"[{"file_url":"/p/a.jpg"}]"#)).unwrap();
        assert_eq!(bare.items.len(), 1);
    }

    #[test]
    fn not_json_said_plainly() {
        let e = page_items(&def(API), "example.org", &page("<html>hi</html>")).unwrap_err();
        assert_eq!(
            e.to_string(),
            "example.org answered something that isn't JSON at https://example.org/api/album/3/photos?page=…"
        );
    }

    #[test]
    fn html_items_read_attributes_and_the_picture() {
        let d = def(&API
            .replace("json = [\"photos[*]\"]", "css = \"a.photo\"\nattr = \"href\"")
            .replace("full = [\"file_url\", \"original\"]", "full = [\"data-full\"]")
            .replace("thumb = \"preview_url\"", "thumb = \"img.src\""));
        let p = page(r#"<a class="photo" href="/photo/1" data-full="/p/1.jpg"><img src="/thumbs/1.jpg"> One </a>"#);
        let read = page_items(&d, "example.org", &p).unwrap();
        let it = to_item(&d, &read.items[0], &p.url, 0, 0, None);
        assert_eq!(it.variants, ["https://example.org/p/1.jpg"]);
        assert_eq!(it.thumb.as_deref(), Some("https://example.org/thumbs/1.jpg"));
        assert_eq!(read.items[0]["text"], "One");
        // a JSON answer where a page was expected
        let e = page_items(&d, "example.org", &page("{\"a\":1}")).unwrap_err();
        assert!(e.to_string().contains("isn't a page at"), "{e}");
    }

    fn any_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            "[a-z/:.%?#]{0,12}".prop_map(Value::from),
        ];
        leaf.prop_recursive(4, 48, 5, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..5).prop_map(Value::from),
                prop::collection::btree_map(
                    prop_oneof![
                        Just("photos".to_string()),
                        Just("file_url".to_string()),
                        Just("preview_url".to_string()),
                        Just("title".to_string()),
                        "[a-z]{1,4}"
                    ],
                    inner,
                    0..5
                )
                .prop_map(|m| Value::Object(m.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #[test]
        fn interpreter_never_panics(v in any_json()) {
            let d = def(API);
            let p = page(&v.to_string());
            if let Ok(read) = page_items(&d, "example.org", &p) {
                for (i, item) in read.items.iter().enumerate() {
                    let n = u32::try_from(i).unwrap_or(u32::MAX);
                    let _ = to_item(&d, item, &p.url, n, n, None);
                }
            }
        }
    }
}
