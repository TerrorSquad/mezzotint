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
/// How many galleries Surprise mix plays.
pub const MIX: usize = 10;

/// `count` distinct galleries from `candidates` (folder, seen), each draw weighted by `UNSEEN_WEIGHT`; those in
/// `recent` only once every other is used up. Same `rand`, same pick.
#[must_use]
pub fn pick(candidates: &[(String, bool)], recent: &[String], count: usize, rand: u64) -> Vec<String> {
    let mut rng = StdRng::seed_from_u64(rand);
    let weight = |seen: bool| if seen { 1 } else { u64::from(UNSEEN_WEIGHT) };
    let (mut fresh, mut old): (Vec<_>, Vec<_>) = candidates.iter().partition(|(n, _)| !recent.contains(n));
    let mut out = Vec::new();
    for pool in [&mut fresh, &mut old] {
        while out.len() < count && !pool.is_empty() {
            let total: u64 = pool.iter().map(|(_, s)| weight(*s)).sum();
            let mut r = rand::RngExt::random_range(&mut rng, 0..total);
            let at = pool
                .iter()
                .position(|(_, s)| {
                    let w = weight(*s);
                    if r < w {
                        true
                    } else {
                        r -= w;
                        false
                    }
                })
                .unwrap_or(0);
            out.push(pool.swap_remove(at).0.clone());
        }
    }
    out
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
