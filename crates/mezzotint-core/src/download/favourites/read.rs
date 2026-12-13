//! Reading a folder: its pages one at a time through the engine's `Net` (the site's pace, robots.txt, the shared
//! page lane), each page's new photos read for their gallery before the next page is asked for, and the checks that
//! stop a read. Only pages are asked for:
//! never a thumbnail, a picture or a gallery page. Every step is saved, so a stopped read carries on from its page.

use super::state::{TitleWords, Where, save_folder, view};
use super::{Check, FavouritesRead, FolderState, MAX_PAGES, Photo, SUSPECTS_IN_A_ROW, Walk};
use crate::download::fetch::{Ctx, answered, slow_site};
use crate::download::health;
use crate::download::job::iso_now;
use crate::download::net::{NetError, captcha_sign};
use crate::download::{Kind, Stop};
use crate::ports::favourites::{Gallery, Photo as PagePhoto, folder_key, folder_page_links, gallery_on_page, page_key};
use crate::ports::list_pages::{ListPage, list_label_of, list_page_of};
use crate::ports::port_util::site_of;
use crate::ports::scraper::next_page_link;
use indexmap::{IndexMap, IndexSet};
use std::collections::HashSet;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};
use url::Url;

/// What a read stopped by a site's check tells the owner to do.
pub const CHECK_ADVICE: &str = "Try again later with Carry on. A sign-in from Settings › Sign-ins may get past it.";

/// `MAX_PAGES` as a read uses it; tests lower it to reach the cap. Process-wide: assumes nextest's process per test.
#[doc(hidden)]
pub static MAX_PAGES_NOW: AtomicU32 = AtomicU32::new(MAX_PAGES);

/// `PAGE_PARAM`: the query parameters that number a folder's pages; any other one (a sort, a view) is the same page.
static PAGE_PARAM: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new("^(?i-u:page|p|pg|start|offset)$").expect("a fixed pattern"));

/// One read of a folder: its view, the folder as known, and what it was started with.
pub struct Run {
    pub read: FavouritesRead,
    pub state: FolderState,
    /// `folderKey`: the folder as one key; pages outside it aren't followed.
    pub key: String,
    pub url: String,
    pub kind: &'static ListPage,
    /// Checked between pages and photos: the read stops at the next step.
    pub stop: Stop,
    /// Drops the page in hand too. A shutdown stops only `stop` at first, so a photo page already asked for is
    /// answered and kept rather than asked for again after the restart.
    pub hard: Stop,
    pub where_: Where,
    pub words: TitleWords,
}

impl Run {
    /// A read of `url` (a list page) starting from `state`; `retry`: only the failed photos, again.
    pub fn new(url: &str, state: FolderState, retry: bool, where_: Where, words: TitleWords) -> Result<Run, String> {
        let kind = list_page_of(url).ok_or("Not a favourites folder or organizer")?;
        Ok(Run {
            read: FavouritesRead {
                url: url.to_string(),
                what: kind.what,
                folder: list_label_of(url, kind)?,
                retry,
                ..FavouritesRead::default()
            },
            state,
            key: folder_key(url, kind)?,
            url: url.to_string(),
            kind,
            stop: Stop::new(),
            hard: Stop::new(),
            where_,
            words,
        })
    }
}

/// What a read needs from the engine. `tell` is called after each page and each photo, once the state is saved.
pub struct ReadCtx<'a> {
    pub ctx: &'a Ctx,
    pub tell: &'a (dyn Fn(&Run) + Send + Sync),
}

/// Why a read stopped early.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{0}")]
    Net(NetError),
    /// The site may be showing a check. `again`: said before (an emptied folder), so the site isn't slowed twice.
    #[error("{message}")]
    Check { message: String, url: String, again: bool },
    #[error("{0}")]
    Plain(String),
    /// The library, not the site (a save that failed: an unplugged folder, a full disk).
    #[error("{0}")]
    Library(String),
    #[error("This operation was aborted")]
    Stopped,
}

impl ReadError {
    fn check(message: impl Into<String>, url: &str) -> ReadError {
        ReadError::Check {
            message: message.into(),
            url: url.to_string(),
            again: false,
        }
    }
}

/// A failed read's cause on its site's health: none when the library failed (a save), not the site, as for jobs.
fn cause_of(e: &ReadError) -> Option<health::Cause> {
    match e {
        ReadError::Net(n) => Some(health::net_cause(n)),
        ReadError::Check { .. } => Some(health::Cause::BotCheck),
        ReadError::Plain(_) => Some(health::Cause::Other),
        ReadError::Library(_) | ReadError::Stopped => None,
    }
}

/// JS's `||`: an empty string counts as nothing.
fn truthy(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

/// The view worked out again, then handed to the engine.
fn tell(rc: &ReadCtx<'_>, run: &mut Run) {
    view(&run.state, &mut run.read, &run.where_, &run.words);
    (rc.tell)(run);
}

/// `save`, off the async workers.
async fn save(rc: &ReadCtx<'_>, run: &Run) -> Result<(), ReadError> {
    let (lib, url, kind, state) = (rc.ctx.lib.clone(), run.url.clone(), run.kind, run.state.clone());
    tokio::task::spawn_blocking(move || save_folder(&lib, &url, kind, &state))
        .await
        .map_err(|e| ReadError::Library(e.to_string()))?
        .map_err(|e| ReadError::Library(e.to_string()))
}

/// `readFavourites`: Try failed again reads only the failed photos; otherwise first the photos known but not read,
/// then the walk, reading each page's new photos before asking for the next page. A photo is read once per run.
pub async fn read_favourites(rc: &ReadCtx<'_>, run: &mut Run) {
    tell(rc, run);
    let mut suspects = Vec::new();
    let mut tried = HashSet::new();
    let result = if run.read.retry {
        let failed: Vec<String> = run
            .state
            .photos
            .iter()
            .filter(|(_, p)| truthy(p.failed.as_deref()).is_some())
            .map(|(k, _)| k.clone())
            .collect();
        photos_at(rc, run, failed, &mut tried, &mut suspects).await
    } else {
        let known: Vec<String> = run.state.photos.keys().cloned().collect();
        match photos_at(rc, run, known, &mut tried, &mut suspects).await {
            Ok(()) => walk(rc, run, &mut tried, &mut suspects).await,
            e => e,
        }
    };
    match result {
        Ok(()) => {}
        Err(_) if run.stop.is_stopped() => run.read.cancelled = true,
        Err(e) => {
            let mut error = e.to_string();
            let check = match &e {
                ReadError::Net(NetError::BotCheck { url, .. }) => Some((url.clone(), false)),
                ReadError::Check { url, again, .. } => Some((url.clone(), *again)),
                _ => None,
            };
            if let Some((url, again)) = check {
                run.hard.log(|| crate::download::log::Step::Check {
                    url: crate::download::log::kept(&url),
                    words: e.to_string(),
                });
                let site = site_of(&url).unwrap_or_default();
                error = format!("{error}. Seen on {url}. {CHECK_ADVICE}");
                // as a download's check does, when "Slow down a site by itself" is on; an emptied folder said once
                // already isn't the site's doing again
                if !again && let Some(gap) = slow_site(rc.ctx, None, &site, Kind::Page, "showed a check").await {
                    run.read.pace = Some(format!(
                        "Mezzotint now waits {} s between {site}’s pages.",
                        gap.saturating_add(500) / 1000
                    ));
                }
                run.read.check = Some(Check { site, url });
            }
            run.read.cause = cause_of(&e);
            run.read.on_library = matches!(e, ReadError::Library(_));
            run.read.error = Some(error);
        }
    }
    run.read.finished = true;
    tell(rc, run);
}

/// `photoAt` over `toRead(keys)` (or every key given, for Try failed again): each read, saved and told.
async fn photos_at(
    rc: &ReadCtx<'_>,
    run: &mut Run,
    keys: Vec<String>,
    tried: &mut HashSet<String>,
    suspects: &mut Vec<String>,
) -> Result<(), ReadError> {
    let retry = run.read.retry;
    for k in keys {
        // `toRead`, asked as each comes up: not tried this run, no gallery, and not failed unless suspect
        let to_read = run.state.photos.get(&k).is_some_and(|p| {
            retry
                || (!tried.contains(&k)
                    && p.gallery.is_none()
                    && (truthy(p.failed.as_deref()).is_none() || p.suspect == Some(true)))
        });
        if !to_read {
            continue;
        }
        tried.insert(k.clone());
        let read = read_photo(rc, run, &k, suspects).await;
        // saved whatever happened; a failed save stops the read
        save(rc, run).await?;
        read?;
        tell(rc, run);
    }
    Ok(())
}

/// `failure`: how a photo page that showed no gallery went, and whether a check could look like this (`suspect`).
/// A site saying no to everything (a challenge page, robots.txt, rate limiting) stops the read at once.
fn failure(e: NetError) -> Result<(String, bool), ReadError> {
    static REFUSED: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"refused access \(HTTP ([0-9]+)\)").expect("a fixed pattern"));
    static HTTP: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^HTTP ([0-9]+)$").expect("a fixed pattern"));
    match &e {
        NetError::BotCheck { message, .. } => match REFUSED.captures(message) {
            Some(c) => Ok((format!("refused (HTTP {})", &c[1]), true)),
            None => Err(ReadError::Net(e)),
        },
        NetError::Blocked(..) => Err(ReadError::Net(e)),
        _ => {
            let m = e.to_string();
            Ok(match HTTP.captures(&m).map(|c| c[1].to_string()) {
                Some(n) if n == "404" || n == "410" => (format!("gone ({m})"), false),
                Some(_) => (m, false),
                // no answer: a timeout, a dropped connection
                None => (m, true),
            })
        }
    }
}

/// `readPhoto`: the photo's page, for the link to its gallery. Photos that showed no gallery in a way a check could,
/// in a row (neighbours in folder order only), stop the read, unless they are the very photos that stopped the last
/// read, failing the same way: then they are photos without a gallery.
async fn read_photo(rc: &ReadCtx<'_>, run: &mut Run, key: &str, suspects: &mut Vec<String>) -> Result<(), ReadError> {
    if run.stop.is_stopped() {
        return Err(ReadError::Stopped);
    }
    let Some(photo) = run.state.photos.get(key) else {
        return Ok(());
    };
    let before = (photo.suspect == Some(true)).then(|| photo.failed.clone()).flatten();
    let url = photo.url.clone();
    let (gallery, failed, mut suspect): (Option<Gallery>, Option<String>, bool) =
        match rc.ctx.net.fetch_page(&url, &run.hard).await {
            Ok(page) => {
                if let Some(g) = gallery_on_page(&page.html, &page.url) {
                    (Some(g), None, false)
                } else {
                    let why = captcha_sign(&page.html).map_or("no gallery link".into(), |s| format!("found {s}"));
                    (None, Some(why), true)
                }
            }
            Err(_) if run.stop.is_stopped() => return Err(ReadError::Stopped),
            Err(e) => {
                let (f, s) = failure(e)?;
                (None, Some(f), s)
            }
        };
    // the same answer as last time, twice now: it is what this photo's page shows, not a check
    if suspect && failed == before {
        suspect = false;
    }
    let state = &mut run.state;
    let photo = state.photos.get_mut(key).expect("looked up above");
    photo.failed.clone_from(&failed);
    photo.suspect = suspect.then_some(true);
    let found = gallery.is_some();
    if gallery.is_some() {
        photo.gallery = gallery;
    }
    if found {
        if state.stopped_on.as_ref().is_some_and(|s| s.contains_key(key)) {
            state.stopped_on = None; // that stop was a check after all
        }
        answered(rc.ctx, None, &site_of(&url).unwrap_or_default()).await; // a slowed-down site eases back in time
    }
    if !suspect {
        suspects.clear();
        return Ok(());
    }
    if let Some(last) = suspects.last()
        && state
            .photos
            .get_index_of(last)
            .and_then(|i| state.photos.get_index(i + 1))
            .map(|(k, _)| k.as_str())
            != Some(key)
    {
        suspects.clear();
    }
    suspects.push(key.to_string());
    if suspects.len() < SUSPECTS_IN_A_ROW {
        return Ok(());
    }
    let failed: IndexMap<String, String> = suspects
        .iter()
        .map(|k| (k.clone(), state.photos[k].failed.clone().unwrap_or_default()))
        .collect();
    // the photos that stopped the last read, failing the same way after it: they have no gallery
    if failed
        .iter()
        .all(|(k, f)| state.stopped_on.as_ref().and_then(|s| s.get(k)) == Some(f))
    {
        for k in suspects.iter() {
            state.photos[k].suspect = None;
        }
        suspects.clear();
        return Ok(());
    }
    // a run of them: the site is showing something else than its photos, not these photos
    let why: IndexSet<&str> = failed.values().map(String::as_str).collect();
    let why = why.into_iter().collect::<Vec<_>>().join("; ");
    // the reasons are lowercase fragments ("found a captcha box…"); here one starts a sentence
    let mut why = why.chars();
    let why: String = why
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(why).collect());
    let message = format!(
        "{} photos in a row showed no gallery. {why}: the site may be showing a check",
        suspects.len(),
    );
    for k in suspects.iter() {
        let p: &mut Photo = &mut state.photos[k];
        p.failed = None;
        p.suspect = None;
    }
    state.stopped_on = Some(failed);
    Err(ReadError::check(message, &url))
}

/// `linkOn`: a link as an http(s) address on the page's own site, without its fragment.
fn link_on(href: &str, base: &str) -> Option<Url> {
    let mut u = Url::parse(base).ok()?.join(href.trim()).ok()?;
    if !matches!(u.scheme(), "http" | "https") || site_of(u.as_str()).ok()? != site_of(base).ok()? {
        return None;
    }
    u.set_fragment(None);
    Some(u)
}

/// The walk as it goes: the kept `Walk` with its lists as sets, and the queued pages' addresses for `nextPageLink`.
struct Going {
    w: Walk,
    seen: IndexSet<String>,
    seen_photos: IndexSet<String>,
    hrefs: HashSet<String>,
}

impl Going {
    /// The kept walk, or a new one from the folder's first page. Not put in the state until a page is read and saved
    /// (`keep`): the state in memory stays what is on disk, whichever way the walk stops.
    fn start(run: &Run, href: &Url) -> Result<Going, ReadError> {
        let w = match run.state.walk.clone() {
            Some(w) => w,
            None => Walk {
                todo: vec![run.url.clone()],
                seen: vec![
                    page_key(href.as_str(), run.kind, run.kind.zero).map_err(ReadError::Plain)?,
                    href.to_string(),
                ],
                photos: Vec::new(),
                pages: 0,
                zero: run.kind.zero,
                empties: Vec::new(),
                hole: None,
            },
        };
        Ok(Going {
            seen: w.seen.iter().cloned().collect(),
            seen_photos: w.photos.iter().cloned().collect(),
            hrefs: w.todo.iter().cloned().collect(),
            w,
        })
    }

    /// `follow`: a page of this folder queued once, by its key. `whole`: a Next link, which may page by a parameter
    /// that isn't a page number (from=): all of its query tells its page.
    fn follow(&mut self, run: &Run, to: &Url, whole: bool) {
        let k = if whole && !to.query_pairs().any(|(k, _)| PAGE_PARAM.is_match(&k)) {
            to.to_string()
        } else {
            match page_key(to.as_str(), run.kind, self.w.zero) {
                Ok(k) => k,
                Err(_) => return,
            }
        };
        if folder_key(to.as_str(), run.kind).ok().as_deref() != Some(run.key.as_str()) || self.seen.contains(&k) {
            return;
        }
        self.seen.insert(k);
        self.hrefs.insert(to.to_string());
        self.w.todo.push(to.to_string());
    }

    /// `add`: a page's galleries (read as they are found: the link names them) and photos, kept in folder order;
    /// those new to this walk are returned.
    fn add(&mut self, state: &mut FolderState, galleries: Vec<Gallery>, photos: Vec<PagePhoto>) -> Vec<String> {
        let mut here = Vec::new();
        for gallery in galleries {
            // a gallery is read as it is found: the link names it
            let key = gallery.url.clone();
            if self.seen_photos.insert(key.clone()) {
                here.push(key.clone());
            }
            let p = state.photos.entry(key).or_insert_with(|| Photo {
                url: gallery.url.clone(),
                gallery: Some(Gallery {
                    url: gallery.url.clone(),
                    title: None,
                }),
                ..Photo::default()
            });
            if let Some(kept) = p.gallery.as_mut()
                && truthy(kept.title.as_deref()).is_none()
                && gallery.title.is_some()
            {
                kept.title = gallery.title;
            }
        }
        for p in photos {
            if self.seen_photos.insert(p.key.clone()) {
                here.push(p.key.clone());
            }
            state.photos.entry(p.key).or_insert_with(|| Photo {
                url: p.url,
                ..Photo::default()
            });
        }
        here
    }

    /// The walk as kept in the folder's file.
    fn keep(&mut self, state: &mut FolderState) {
        self.w.seen = self.seen.iter().cloned().collect();
        self.w.photos = self.seen_photos.iter().cloned().collect();
        state.walk = Some(self.w.clone());
    }
}

/// Empty folder pages in a row (no check signs) that end the folder: one more after the first tells the end from a
/// hole (a page with photos after an empty one, which a check looks like) at the cost of one request.
const END_AFTER_EMPTY: usize = 2;

/// `walk`: the folder's pages one at a time, each one's new photos read before the next page is asked for. A walk
/// through every page drops photos no longer on any of them and says when (`read_at`). An empty page followed only
/// by empty ones is the folder's end (a pager may offer more pages than there are): it finishes, dropping nothing.
/// An empty page followed by photos is a check, as is the page cap's stop; both drop nothing.
async fn walk(
    rc: &ReadCtx<'_>,
    run: &mut Run,
    tried: &mut HashSet<String>,
    suspects: &mut Vec<String>,
) -> Result<(), ReadError> {
    let href = Url::parse(&run.url).map_err(|e| ReadError::Plain(e.to_string()))?;
    let mut g = Going::start(run, &href)?;
    let max = MAX_PAGES_NOW.load(Ordering::Relaxed);
    while !g.w.todo.is_empty() && g.w.pages < max {
        if run.stop.is_stopped() {
            return Err(ReadError::Stopped);
        }
        let at = g.w.todo[0].clone();
        let page = rc.ctx.net.fetch_page(&at, &run.hard).await.map_err(ReadError::Net)?;
        let found =
            folder_page_links(&page.html, &page.url, href.as_str(), run.state.holds).map_err(ReadError::Plain)?;
        g.w.zero |= found.zero;
        if run.state.holds.is_none() {
            run.state.holds = found.holds;
        }
        let here = g.add(&mut run.state, found.galleries, found.photos);
        for p in &found.pages {
            if let Ok(u) = Url::parse(p) {
                g.follow(run, &u, false);
            }
        }
        if here.is_empty() {
            // the walk as last saved is kept: Carry on asks for this page again
            if let Some(sign) = captcha_sign(&page.html) {
                return Err(ReadError::check(
                    format!("The site showed a captcha instead of the folder page. Found {sign}"),
                    &at,
                ));
            }
            // the first page empty while photos were read before: likely not the folder at all
            if g.w.pages == 0 && !run.state.photos.is_empty() {
                let again = run.state.emptied == Some(true);
                run.state.emptied = Some(true);
                run.state.walk = None;
                save(rc, run).await?;
                return Err(ReadError::Check {
                    message: "The folder showed no photos, though it had some before: the site may be showing a \
                              check, or the folder is now empty. If it is, Forget this folder to start over"
                        .into(),
                    url: at,
                    again,
                });
            }
            if g.w.pages > 0 || g.w.todo.len() > 1 {
                g.w.empties.push(at.clone());
            }
        } else {
            run.state.emptied = None;
            // photos after an empty page: a hole in the middle, not the end
            if let Some(first) = g.w.empties.first() {
                g.w.hole.get_or_insert_with(|| first.clone());
            }
            g.w.empties.clear();
        }
        // a "next" link that pages some other way, as long as it stays in this folder
        let next = next_page_link(&page.html, &page.url, &g.hrefs).and_then(|n| link_on(&n, &page.url));
        if let Some(next) = next
            && (next.path() == href.path() || list_page_of(next.as_str()).is_some_and(|k| k.what == run.kind.what))
        {
            g.follow(run, &next, true);
        }
        g.w.todo.remove(0);
        if g.w.empties.len() >= END_AFTER_EMPTY {
            // the end of the folder: the pages its pager offers past it aren't asked for
            g.w.todo.clear();
        }
        g.w.pages += 1;
        run.read.pages += 1;
        g.keep(&mut run.state);
        save(rc, run).await?;
        tell(rc, run);
        photos_at(rc, run, here, tried, suspects).await?;
    }
    run.state.walk = None;
    if g.seen_photos.is_empty() && run.state.photos.is_empty() {
        let what = if run.kind.tag.is_empty() {
            "favourite photos"
        } else {
            "galleries"
        };
        return Err(ReadError::Plain(format!(
            "No {what} on this {}: is it empty, or only shown when signed in? Settings › Sign-ins adds your sign-in.",
            run.kind.what
        )));
    }
    if !g.w.todo.is_empty() {
        run.read.capped = Some(g.w.pages);
    } else if let Some(hole) = &g.w.hole {
        save(rc, run).await?;
        return Err(ReadError::check(
            "A folder page showed no photos, though a later one did: the site may be showing a check. Nothing read \
             before was dropped",
            hole,
        ));
    } else if !g.w.empties.is_empty() {
        // the folder ended at a page with no photos (a pager offering more pages than there are): finished, but
        // nothing is dropped, since pages past it weren't read
        run.state.read_at = Some(iso_now());
    } else {
        run.state.photos.retain(|k, _| g.seen_photos.contains(k));
        run.state.read_at = Some(iso_now());
    }
    save(rc, run).await
}

#[cfg(test)]
mod tests {
    use super::failure;
    use crate::download::Kind;
    use crate::download::net::NetError;

    #[test]
    fn library_failures_are_not_the_sites() {
        use super::{ReadError, cause_of};
        use crate::download::health::Cause;
        assert_eq!(cause_of(&ReadError::Library("The disk is full".into())), None);
        assert_eq!(cause_of(&ReadError::Stopped), None);
        assert_eq!(cause_of(&ReadError::Plain("x".into())), Some(Cause::Other));
        assert_eq!(cause_of(&ReadError::Net(NetError::Status(404))), Some(Cause::NotFound));
    }

    #[test]
    fn failure_table() {
        let f = |e: NetError| failure(e).ok();
        let bot = |m: &str| NetError::BotCheck {
            message: m.into(),
            url: "u".into(),
            kind: Kind::Page,
            refused: m.contains("refused"),
            sign_in: m.contains("refused"),
        };
        assert_eq!(
            f(bot("The site refused access (HTTP 403)")),
            Some(("refused (HTTP 403)".into(), true))
        );
        assert_eq!(f(bot("The site showed a captcha or bot check")), None);
        assert_eq!(
            f(NetError::Blocked(
                "robots".into(),
                crate::download::net::Refusal::Robots
            )),
            None
        );
        assert_eq!(f(NetError::Status(404)), Some(("gone (HTTP 404)".into(), false)));
        assert_eq!(f(NetError::Status(410)), Some(("gone (HTTP 410)".into(), false)));
        assert_eq!(f(NetError::Status(500)), Some(("HTTP 500".into(), false)));
        assert_eq!(
            f(NetError::Timeout { phase: "headers" }),
            Some(("The operation was aborted due to timeout".into(), true))
        );
    }
}
