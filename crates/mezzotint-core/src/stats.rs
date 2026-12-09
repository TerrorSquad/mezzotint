//! The library's numbers (Statistics): a few plain queries over the index, no table of their own. Label and seen
//! rows of names no longer in the library are kept in their tables (ADR 0017), so every count here joins with the
//! galleries and pictures there are. Only the galleries shown now count (`shown.rs`): a hidden one is in no number.

use crate::download::Stop;
use crate::index::sight;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use jiff::civil::Date;

/// How many rows each ranked list keeps.
pub const TOP: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stats {
    pub galleries: usize,
    pub pictures: usize,
    pub bytes: u64,
    /// (site, galleries, bytes), most bytes first, at most `TOP`.
    pub by_site: Vec<(String, usize, u64)>,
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

// `{S}`: the one filter (`index::sight`) over `galleries g`
const TOTALS: &str = "SELECT (SELECT count(*) FROM galleries g WHERE {S}),
  (SELECT count(*) FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {S}),
  (SELECT coalesce(sum(bytes), 0) FROM galleries g WHERE {S}),
  (SELECT count(*) FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {S} AND p.rating > 0),
  (SELECT count(*) FROM galleries g WHERE {S} AND g.name NOT IN (SELECT name FROM seen WHERE kind = 0))";
const BY_SITE: &str =
    "SELECT s.site, count(*), sum(g.bytes) AS b FROM gallery_sites s JOIN galleries g ON g.name = s.gallery
  WHERE {S} GROUP BY s.site ORDER BY b DESC, s.site LIMIT ?";
const LARGEST: &str = "SELECT name, title, bytes FROM galleries g WHERE {S} ORDER BY bytes DESC, name LIMIT ?";
// ponytail: months in UTC (SQLite's clock, not the owner's zone); a picture saved near midnight on the 1st may land
// a month early, pass the zone's offset in if that ever matters
const BY_MONTH: &str = "SELECT strftime('%Y-%m', p.mtime / 1000000000, 'unixepoch') AS m, count(*), sum(p.bytes)
  FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {S} GROUP BY m ORDER BY m";
const BY_TYPE: &str = "SELECT substr(p.file, instr(p.file, '.') + 1) AS t, count(*) AS n
  FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {S} GROUP BY t ORDER BY n DESC, t";

impl OpenLibrary {
    /// The library's numbers, as indexed. `None` when `stop` is set midway (the screen went away).
    pub fn statistics(&self, stop: &Stop) -> Result<Option<Stats>, LibraryError> {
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
        s.by_site = db
            .prepare(&shown(BY_SITE))?
            .query_map([top], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        s.largest = db
            .prepare(&shown(LARGEST))?
            .query_map([top], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        if stop.is_stopped() {
            return Ok(None);
        }
        let months: Vec<(String, usize, u64)> = db
            .prepare(&shown(BY_MONTH))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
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
