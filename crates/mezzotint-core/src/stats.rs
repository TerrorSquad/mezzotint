//! The library's numbers (Library overview): a few plain queries over the index, no table of their own, with what
//! `subscriptions.json` and `site-health.json` say of each site. Label and seen rows of names no longer in the
//! library are kept in their tables (ADR 0017), so every count here joins with the galleries and pictures there are.
//! Only the galleries shown now count (`shown.rs`): a hidden one is in no number.

use crate::download::Stop;
use crate::download::health::{self, SiteHealth};
use crate::download::watch::{self, WatchKind};
use crate::index::sight;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use jiff::civil::Date;
use std::collections::{BTreeMap, HashSet};

/// How many rows each ranked list keeps.
pub const TOP: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stats {
    pub galleries: usize,
    pub pictures: usize,
    pub bytes: u64,
    /// Where the galleries came from: each site, most galleries first, at most `TOP`; then **Imported** (no
    /// source address) when there are any. A gallery from two sites counts under both.
    pub sources: Vec<Source>,
    /// The sites past `TOP`, together: (sites, galleries, bytes).
    pub more_sites: (usize, usize, u64),
    /// (folder, title, bytes), most bytes first, at most `TOP`.
    pub largest: Vec<(String, String, u64)>,
    /// (first day of the month, pictures, bytes) added each month, oldest first, from the file time: when the
    /// picture was saved here.
    pub by_month: Vec<(Date, usize, u64)>,
    /// (file type, pictures), most first.
    pub by_type: Vec<(String, usize)>,
    /// Pictures with a rating.
    pub rated: usize,
    /// Galleries never opened.
    pub unseen: usize,
}

/// One place galleries came from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Source {
    /// The site (`site_of` of a source address); `None` is Imported: galleries with no source address.
    pub site: Option<String>,
    pub galleries: usize,
    pub bytes: u64,
    /// Galleries a subscription watches, or that a watched folder listed.
    pub watched: usize,
    /// The day its newest gallery was downloaded (`scrapedAt`).
    pub last: Option<Date>,
    /// What `site-health.json` holds of the site, when it holds anything.
    pub health: Option<SiteHealth>,
}

// `{S}`: the one filter (`index::sight`) over `galleries g`
const TOTALS: &str = "SELECT (SELECT count(*) FROM galleries g WHERE {S}),
  (SELECT count(*) FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {S}),
  (SELECT coalesce(sum(bytes), 0) FROM galleries g WHERE {S}),
  (SELECT count(*) FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {S} AND p.rating > 0),
  (SELECT count(*) FROM galleries g WHERE {S} AND g.name NOT IN (SELECT name FROM seen WHERE kind = 0))";
const BY_SITE: &str = "SELECT s.site, g.bytes, g.updated_at, g.sources FROM gallery_sites s
  JOIN galleries g ON g.name = s.gallery WHERE {S}";
const IMPORTED: &str = "SELECT count(*), coalesce(sum(bytes), 0), max(updated_at) FROM galleries g
  WHERE {S} AND g.name NOT IN (SELECT gallery FROM gallery_sites)";
const LARGEST: &str = "SELECT name, title, bytes FROM galleries g WHERE {S} ORDER BY bytes DESC, name LIMIT ?";
// in the owner's zone at its offset now, as `added:` reads a date (an hour off across a DST change at most)
const BY_MONTH: &str = "SELECT strftime('%Y-%m', p.mtime / 1000000000 + ?, 'unixepoch') AS m, count(*), sum(p.bytes)
  FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {S} GROUP BY m ORDER BY m";
const BY_TYPE: &str = "SELECT substr(p.file, instr(p.file, '.') + 1) AS t, count(*) AS n
  FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {S} GROUP BY t ORDER BY n DESC, t";

impl OpenLibrary {
    /// The library's numbers, as indexed. `None` when `stop` is set midway (the screen went away).
    pub fn statistics(&self, stop: &Stop) -> Result<Option<Stats>, LibraryError> {
        // read before the index: the engine may be writing them; a sealed file that won't open is an error
        let watched = watched(self)?;
        let health = health::health(self)?;
        // one view for every number, so a `set_shown` midway can't mix two
        let view = self.view();
        let shown = |sql: &str| sql.replace("{S}", sight(view));
        let index = self.index();
        let db = index.db();
        let mut s = Stats::default();
        (s.galleries, s.pictures, s.bytes, s.rated, s.unseen) = db.query_row(&shown(TOTALS), [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        let top = i64::try_from(TOP).unwrap_or(i64::MAX);
        if stop.is_stopped() {
            return Ok(None);
        }
        let mut sites: BTreeMap<String, Source> = BTreeMap::new();
        let mut rows = db.prepare(&shown(BY_SITE))?;
        let mut rows = rows.query([])?;
        while let Some(r) = rows.next()? {
            let site: String = r.get(0)?;
            let e = sites.entry(site.clone()).or_insert_with(|| Source {
                site: Some(site),
                ..Source::default()
            });
            e.galleries += 1;
            e.bytes += r.get::<_, u64>(1)?;
            e.last = e.last.max(day(r.get(2)?));
            let sources: Vec<String> = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
            e.watched += usize::from(sources.iter().any(|u| watched.contains(u)));
        }
        let mut sites: Vec<Source> = sites.into_values().collect();
        sites.sort_by(|a, b| b.galleries.cmp(&a.galleries).then(b.bytes.cmp(&a.bytes)));
        for more in sites.split_off(TOP.min(sites.len())) {
            s.more_sites = (
                s.more_sites.0 + 1,
                s.more_sites.1 + more.galleries,
                s.more_sites.2 + more.bytes,
            );
        }
        for site in &mut sites {
            site.health = health.iter().find(|h| Some(&h.site) == site.site.as_ref()).cloned();
        }
        s.sources = sites;
        let (galleries, bytes, last): (usize, u64, Option<String>) =
            db.query_row(&shown(IMPORTED), [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        if galleries > 0 {
            s.sources.push(Source {
                galleries,
                bytes,
                last: day(last),
                ..Source::default()
            });
        }
        s.largest = db
            .prepare(&shown(LARGEST))?
            .query_map([top], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        if stop.is_stopped() {
            return Ok(None);
        }
        let offset = jiff::ZonedDateTime::now().offset().seconds();
        let months: Vec<(String, usize, u64)> = db
            .prepare(&shown(BY_MONTH))?
            .query_map([offset], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        s.by_month = months
            .into_iter()
            .filter_map(|(m, n, b)| Some((format!("{m}-01").parse::<Date>().ok()?, n, b)))
            .collect();
        if stop.is_stopped() {
            return Ok(None);
        }
        s.by_type = db
            .prepare(&shown(BY_TYPE))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(Some(s))
    }
}

/// A `scrapedAt`'s day: its first ten characters, as the job files write it (UTC).
fn day(at: Option<String>) -> Option<Date> {
    at?.get(..10)?.parse().ok()
}

/// Every gallery address a subscription watches or a watched folder listed.
// ponytail: a listing's `seen` holds its baseline too (what it listed when watching began), so a gallery downloaded
// before the folder was watched counts as watched; tell them apart if the job files ever record the subscription
fn watched(lib: &OpenLibrary) -> Result<HashSet<String>, LibraryError> {
    let (subs, _) = watch::load(lib)?;
    Ok(subs
        .into_iter()
        .flat_map(|s| match s.kind {
            WatchKind::Gallery => vec![s.url],
            WatchKind::Listing => s.seen.unwrap_or_default(),
        })
        .collect())
}
