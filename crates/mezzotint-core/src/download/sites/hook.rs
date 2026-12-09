//! Site plugins (ADR 0025, decision 2): the `SiteHook` port a plugin host fills, and the walk that drives it. The
//! plugin only reads: it is handed the address and the pages it asked for, and answers with more pages to fetch, a
//! gallery's pictures or a listing's galleries. Every request is the engine's own: pages through `Net::get_page` on
//! the address' own site (each checked when it is asked for, a redirect off the site not followed), pictures through
//! `fetch.rs` as a definition's are. A thumbnail-shaped `full` is never a picture to fetch, and rounds, pages and
//! pictures are capped.
//!
//! Core never names the plugin runtime: the app sets a `SiteHook` on `Downloads` at open; the CLI sets none, so it
//! never runs a plugin.

use super::def::{DefKind, SiteDef, compile, redact};
use super::psl::same_site;
use super::walk::{MAX_PICTURES, SiteTest};
use crate::download::Stop;
use crate::download::health::Cause;
use crate::download::net::{Net, NetError};
use crate::download::walk::{GalleryBatch, GalleryItem, WalkError};
use crate::ports::http::is_thumbnail_address;
use crate::ports::scraper::name_from_url;
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

/// The id prefix of a plugin site, in `siteDefinitions.off`, a site's assigned definition and a job's `definition`.
pub const PREFIX: &str = "plugin:";
/// The most `read` calls for one address.
pub const MAX_ROUNDS: usize = 32;
/// The most pages one read asks the site for.
pub const MAX_PAGES: usize = 64;
/// The most pages one answer may ask for.
pub const MAX_PER_ANSWER: usize = 8;
/// The most tags a gallery answer carries; the rest are left out.
pub const MAX_TAGS: usize = 200;
/// The most gallery addresses one listing answer gives; the rest are left out.
pub const MAX_LISTED: usize = 1000;
/// The most sites one plugin may read.
pub const MAX_SITES: usize = 8;
/// The pages a Test of a plugin site may ask for.
pub const TEST_PAGES: usize = 3;
/// A read that went past a cap: the job's words.
pub const TOO_MANY_PAGES: &str = "The plugin asked for too many pages";

/// One site a plugin reads: what `resolve` matches (hosts and paths, as a site definition's) and who reads it.
#[derive(Clone, Debug)]
pub struct PluginSite {
    pub plugin: String,
    pub plugin_name: String,
    pub plugin_version: String,
    pub site: String,
    pub name: String,
    pub hosts: Vec<String>,
    pub paths: Vec<String>,
    /// Hosts and compiled paths, matched as a site definition's.
    def: Arc<SiteDef>,
}

impl PartialEq for PluginSite {
    fn eq(&self, o: &Self) -> bool {
        (&self.plugin, &self.site, &self.hosts, &self.paths) == (&o.plugin, &o.site, &o.hosts, &o.paths)
    }
}

impl PluginSite {
    /// A plugin's site. Paths are regular expressions over the path and query, as a site definition's; one that
    /// doesn't compile matches nothing (the plugin host checks them at install with `path_ok`).
    #[must_use]
    pub fn new(
        plugin: (&str, &str, &str),
        site: &str,
        name: &str,
        hosts: Vec<String>,
        paths: Vec<String>,
    ) -> PluginSite {
        let (plugin, plugin_name, plugin_version) = plugin;
        let id = format!("{PREFIX}{plugin}/{site}");
        let def = SiteDef {
            format: 1,
            id,
            name: name.to_string(),
            kind: DefKind::Site,
            hosts: hosts.clone(),
            paths: paths.clone(),
            path_res: paths.iter().filter_map(|p| compile(p).ok()).collect(),
            ..SiteDef::default()
        };
        PluginSite {
            plugin: plugin.to_string(),
            plugin_name: plugin_name.to_string(),
            plugin_version: plugin_version.to_string(),
            site: site.to_string(),
            name: name.to_string(),
            hosts,
            paths,
            def: Arc::new(def),
        }
    }

    /// `plugin:<plugin>/<site>`: its id beside the definitions' (on/off, assigning, a job's reader).
    #[must_use]
    pub fn id(&self) -> &str {
        &self.def.id
    }

    /// The address' host is one of its hosts.
    #[must_use]
    pub fn matches_host(&self, host: &str) -> bool {
        self.def.matches_host(host)
    }

    /// One of its paths matches the address' path and query.
    #[must_use]
    pub fn matches_path(&self, url: &url::Url) -> bool {
        self.def.matches_path(url)
    }

    /// The site definition a job's run carries for it: no list, no `[post]`, so a picture without a full size
    /// fails (`GUESTS`) and nothing is guessed from a thumbnail or a page read again.
    #[must_use]
    pub fn as_def(&self) -> Arc<SiteDef> {
        self.def.clone()
    }

    /// "Read by plugin Example 1.2": what the Sites list and a health row name.
    #[must_use]
    pub fn read_by(&self) -> String {
        format!("Read by plugin {} {}", self.plugin_name, self.plugin_version)
    }
}

/// Whether `p` is a path pattern a plugin site may carry (a regular expression within the definitions' size cap).
#[must_use]
pub fn path_ok(p: &str) -> bool {
    !p.trim().is_empty() && compile(p).is_ok()
}

/// A page the plugin asks the engine for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub url: String,
    /// Asks for JSON (`Accept: application/json`).
    pub json: bool,
}

/// What came back for one asked page: the page, or why it wasn't fetched (another site, a network error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookPage {
    pub asked: String,
    pub got: Result<Fetched, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// The final address, after redirects on the site.
    pub url: String,
    pub status: u16,
    pub body: String,
}

/// One picture of a gallery answer. `thumb` is kept, never requested.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PictureRef {
    pub full: String,
    pub thumb: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GalleryAnswer {
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub pictures: Vec<PictureRef>,
    /// The gallery's next list page: fetched, then handed to the plugin.
    pub next: Option<String>,
}

/// A plugin's answer to one `read`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SiteAnswer {
    Fetch(Vec<PageRequest>),
    Gallery(GalleryAnswer),
    Listing(Vec<String>),
}

/// Why a `read` gave no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookError {
    /// The plugin's own error, a trap, or the plugin is off, gone or damaged.
    Plugin(String),
    /// Its deadline or memory cap.
    Limit(String),
    /// Stopped (lock, cover, panic): the job is held, not failed.
    Stopped,
}

impl fmt::Display for HookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HookError::Plugin(m) | HookError::Limit(m) => f.write_str(m),
            HookError::Stopped => f.write_str("The plugin was stopped"),
        }
    }
}

/// The port: a plugin host's site plugins. `read` blocks (the plugin runs in it): the walk calls it off the async
/// threads. `stop` is the job's: a plugin's own `net.get` waits for what the job's requests wait for.
pub trait SiteHook: Send + Sync {
    /// The sites of every on, undamaged plugin granted `sites.read`.
    fn sites(&self) -> Vec<PluginSite>;
    /// One round.
    ///
    /// # Errors
    /// A [`HookError`] when the plugin gave no answer.
    fn read(
        &self,
        site: &PluginSite,
        address: &str,
        pages: Vec<HookPage>,
        stop: &Stop,
    ) -> Result<SiteAnswer, HookError>;
}

/// A plugin site and the hook that reads it: what a walk needs.
#[derive(Clone)]
pub struct PluginRead {
    pub hook: Arc<dyn SiteHook>,
    pub site: PluginSite,
}

impl fmt::Debug for PluginRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PluginRead").field(&self.site.id()).finish()
    }
}

/// What a read is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Gallery,
    Listing,
}

fn limit(m: impl Into<String>) -> WalkError {
    WalkError::Read(m.into(), Cause::PluginLimit)
}

fn plugin_err(m: impl Into<String>) -> WalkError {
    WalkError::Read(m.into(), Cause::PluginError)
}

/// One walk: the rounds, the pages asked for, and an optional budget (a Test's).
struct Walk<'a> {
    net: &'a Net,
    p: &'a PluginRead,
    address: &'a str,
    stop: &'a Stop,
    rounds: usize,
    pages: usize,
    budget: Option<usize>,
}

impl Walk<'_> {
    /// One call into the plugin, off the async threads; a stop ends the wait at once (the plugin host's own stop
    /// ends the call).
    async fn call(&mut self, pages: Vec<HookPage>) -> Result<SiteAnswer, WalkError> {
        self.rounds += 1;
        if self.rounds > MAX_ROUNDS {
            return Err(limit(format!("{TOO_MANY_PAGES} (more than {MAX_ROUNDS} rounds)")));
        }
        let (hook, site, address, stop) = (
            self.p.hook.clone(),
            self.p.site.clone(),
            self.address.to_string(),
            self.stop.clone(),
        );
        let task = tokio::task::spawn_blocking(move || hook.read(&site, &address, pages, &stop));
        let got = tokio::select! {
            r = task => r,
            () = self.stop.stopped() => return Err(WalkError::Net(NetError::Stopped)),
        };
        match got {
            Ok(Ok(a)) => Ok(a),
            Ok(Err(HookError::Plugin(m))) => Err(plugin_err(format!("{}: {m}", self.p.site.read_by()))),
            Ok(Err(HookError::Limit(m))) => Err(limit(format!("{}: {m}", self.p.site.read_by()))),
            Ok(Err(HookError::Stopped)) => Err(WalkError::Net(NetError::Stopped)),
            Err(_) => Err(plugin_err(format!("{}: the plugin failed", self.p.site.read_by()))),
        }
    }

    /// One page on the address' own site, by the engine: another site's isn't asked for and the plugin is told so;
    /// a bot check, a refusal or a stop ends the read (the job handles them).
    async fn page(&mut self, r: &PageRequest) -> Result<HookPage, WalkError> {
        let refused = |m: String| HookPage {
            asked: r.url.clone(),
            got: Err(m),
        };
        let ok = url::Url::parse(&r.url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
        if !ok {
            return Ok(refused("not a web address".into()));
        }
        if !same_site(&r.url, self.address) {
            return Ok(refused(format!(
                "{} is on another site than the address, and a site plugin only reads pages on the address' own site",
                redact(&r.url)
            )));
        }
        if let Some(left) = self.budget {
            if left == 0 {
                return Err(WalkError::Page(format!("A Test reads at most {TEST_PAGES} pages")));
            }
            self.budget = Some(left - 1);
        }
        self.pages += 1;
        if self.pages > MAX_PAGES {
            return Err(limit(format!("{TOO_MANY_PAGES} (more than {MAX_PAGES})")));
        }
        match self.net.get_page(&r.url, self.stop, r.json, true).await {
            Ok(a) => Ok(HookPage {
                asked: r.url.clone(),
                got: Ok(Fetched {
                    url: a.url,
                    status: a.status,
                    body: a.body,
                }),
            }),
            Err(e @ (NetError::BotCheck { .. } | NetError::Blocked(..) | NetError::Stopped)) => Err(WalkError::Net(e)),
            Err(e) => Ok(refused(e.to_string())),
        }
    }

    async fn fetch_all(&mut self, asked: &[PageRequest]) -> Result<Vec<HookPage>, WalkError> {
        if asked.len() > MAX_PER_ANSWER {
            return Err(limit(format!(
                "{TOO_MANY_PAGES} (more than {MAX_PER_ANSWER} in one answer)"
            )));
        }
        let mut out = Vec::with_capacity(asked.len());
        for r in asked {
            out.push(self.page(r).await?);
        }
        Ok(out)
    }

    /// Rounds until a gallery or listing answer (`first`: a Test stops at the first gallery page).
    async fn run(&mut self, want: Want, first: bool) -> Result<Read, WalkError> {
        let mut pages = Vec::new();
        let mut out = Read::default();
        let mut seen_pictures: HashSet<String> = HashSet::new();
        let mut seen_next: HashSet<String> = HashSet::new();
        let mut answered = false;
        loop {
            match self.call(std::mem::take(&mut pages)).await? {
                SiteAnswer::Fetch(asked) => pages = self.fetch_all(&asked).await?,
                SiteAnswer::Listing(urls) if want == Want::Listing => {
                    out.listed = urls
                        .into_iter()
                        .filter(|u| url::Url::parse(u).is_ok_and(|p| matches!(p.scheme(), "http" | "https")))
                        .take(MAX_LISTED)
                        .collect();
                    return Ok(out);
                }
                SiteAnswer::Listing(_) => {
                    return Err(WalkError::Page(
                        "This address lists galleries: press Find its galleries".into(),
                    ));
                }
                SiteAnswer::Gallery(_) if want == Want::Listing => {
                    return Err(WalkError::Page(
                        "The plugin reads a gallery at this address, not a list of galleries".into(),
                    ));
                }
                SiteAnswer::Gallery(g) => {
                    if !answered {
                        answered = true;
                        out.title = g.title.and_then(|t| {
                            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                            (!t.is_empty()).then_some(t)
                        });
                        let tags = g.tags.iter().take(MAX_TAGS).map(String::as_str);
                        out.tags = crate::organise::clean_tags(tags);
                    }
                    for p in g.pictures {
                        if out.pictures.len() >= MAX_PICTURES {
                            out.warnings.push(format!(
                                "Only the first {MAX_PICTURES} pictures were read: the most one gallery gives."
                            ));
                            return Ok(out);
                        }
                        if seen_pictures.insert(p.full.clone()) {
                            out.pictures.push(p);
                        }
                    }
                    let Some(next) = g.next.filter(|_| !first) else {
                        return Ok(out);
                    };
                    // the same page again: the plugin's next link went round in a loop
                    if !seen_next.insert(next.clone()) {
                        return Ok(out);
                    }
                    let page = self.page(&PageRequest { url: next, json: false }).await?;
                    if let Err(m) = &page.got
                        && !same_site(&page.asked, self.address)
                    {
                        // a next link that leaves the site: what was read stands, and the job says why it ended
                        out.warnings.push(m.clone());
                        return Ok(out);
                    }
                    pages = vec![page];
                }
            }
        }
    }
}

#[derive(Default)]
struct Read {
    title: Option<String>,
    tags: Vec<String>,
    pictures: Vec<PictureRef>,
    listed: Vec<String>,
    warnings: Vec<String>,
}

/// `full` as a picture to fetch: a web address that isn't thumbnail-shaped. A thumbnail is never requested: the
/// picture fails as one with no full size does.
fn full_of(full: &str, address: &str) -> Option<String> {
    let u = url::Url::parse(address).ok()?.join(full.trim()).ok()?;
    if !matches!(u.scheme(), "http" | "https") || full.trim().is_empty() {
        return None;
    }
    let u = u.to_string();
    (!is_thumbnail_address(&u).unwrap_or(true)).then_some(u)
}

fn to_batch(p: &PluginRead, address: &str, r: Read) -> Result<GalleryBatch, WalkError> {
    let items = r
        .pictures
        .iter()
        .enumerate()
        .map(|(i, pic)| {
            let offset = u32::try_from(i).unwrap_or(u32::MAX);
            let full = full_of(&pic.full, address);
            GalleryItem {
                offset,
                via: full.clone().unwrap_or_else(|| format!("{address}#{offset}")),
                thumb: pic
                    .thumb
                    .as_deref()
                    .and_then(|t| url::Url::parse(address).ok()?.join(t).ok())
                    .map(|u| u.to_string()),
                variants: full.into_iter().collect(),
                measure: false,
                page: None,
                on_page: None,
                shown_on: None,
            }
        })
        .collect();
    Ok(GalleryBatch {
        name: name_from_url(address)?,
        title: r.title,
        stated: None,
        items,
        notes: Vec::new(),
        warnings: r.warnings,
        stopped_early: false,
        site_used: Some(p.site.id().to_string()),
        tags: r.tags,
    })
}

/// A gallery's pictures as its plugin reads them.
///
/// # Errors
/// A [`WalkError`]: `Read(_, PluginError)` for the plugin's own failure, `Read(_, PluginLimit)` past a cap.
pub async fn items(net: &Net, p: &PluginRead, address: &str, stop: &Stop) -> Result<GalleryBatch, WalkError> {
    let mut w = Walk {
        net,
        p,
        address,
        stop,
        rounds: 0,
        pages: 0,
        budget: None,
    };
    let r = w.run(Want::Gallery, false).await?;
    to_batch(p, address, r)
}

/// A listing's gallery addresses as its plugin reads them.
///
/// # Errors
/// As [`items`].
pub async fn listing(net: &Net, p: &PluginRead, address: &str, stop: &Stop) -> Result<Vec<String>, WalkError> {
    let mut w = Walk {
        net,
        p,
        address,
        stop,
        rounds: 0,
        pages: 0,
        budget: None,
    };
    Ok(w.run(Want::Listing, false).await?.listed)
}

/// A Test of a plugin site: its first gallery page within `TEST_PAGES` page requests. Writes nothing.
pub async fn test(net: &Net, p: &PluginRead, address: &str, stop: &Stop) -> SiteTest {
    let mut out = SiteTest {
        definition: Some(p.site.id().to_string()),
        ..SiteTest::default()
    };
    let mut w = Walk {
        net,
        p,
        address,
        stop,
        rounds: 0,
        pages: 0,
        budget: Some(TEST_PAGES),
    };
    match w.run(Want::Gallery, true).await.and_then(|r| to_batch(p, address, r)) {
        Ok(b) => {
            out.title = b.title;
            out.pictures = b.items.len();
            out.first_full = b.items.iter().find_map(|i| i.variants.first()).map(|u| redact(u));
            out.missing_full = b.items.iter().filter(|i| i.variants.is_empty()).count();
            if out.pictures == 0 {
                out.problem = Some("The plugin found no pictures on the first page".into());
            }
        }
        Err(e) => out.problem = Some(e.to_string()),
    }
    out
}
