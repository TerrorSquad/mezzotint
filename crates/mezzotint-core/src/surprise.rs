//! Surprise me (ADR 0020): a random gallery, weighted toward those not yet seen (M16's seen marks) and away from the
//! ones this session already picked. The pick is pure: the random number is passed in.

use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use rand::SeedableRng;
use rand::rngs::StdRng;

/// An unseen gallery weighs this much; a seen one weighs 1.
pub const UNSEEN_WEIGHT: u32 = 4;
/// How many of this session's picks are kept out of the next ones.
pub const RECENT: usize = 20;
/// One gallery from `candidates` (folder, seen), weighted by `UNSEEN_WEIGHT`; one in `recent` only once every
/// other was picked. Same `rand`, same pick.
#[must_use]
pub fn pick(candidates: &[(String, bool)], recent: &[String], rand: u64) -> Option<String> {
    let fresh: Vec<_> = candidates.iter().filter(|(n, _)| !recent.contains(n)).collect();
    let pool = if fresh.is_empty() {
        candidates.iter().collect()
    } else {
        fresh
    };
    let weight = |seen: bool| if seen { 1 } else { u64::from(UNSEEN_WEIGHT) };
    let total: u64 = pool.iter().map(|(_, s)| weight(*s)).sum();
    if total == 0 {
        return None;
    }
    let mut r = rand::RngExt::random_range(&mut StdRng::seed_from_u64(rand), 0..total);
    pool.into_iter()
        .find(|(_, s)| {
            let w = weight(*s);
            r < w || {
                r -= w;
                false
            }
        })
        .map(|(n, _)| n.clone())
}

impl OpenLibrary {
    /// (folder, seen) for every gallery the window lists (`galleries()`) with a picture in it: what Surprise me
    /// picks from.
    pub fn surprise_candidates(&self) -> Result<Vec<(String, bool)>, LibraryError> {
        let seen = self.index().seen_galleries()?;
        Ok(self
            .galleries()?
            .into_iter()
            .filter(|g| g.count > 0)
            .map(|g| {
                let s = seen.contains(&g.name);
                (g.name, s)
            })
            .collect())
    }
}
