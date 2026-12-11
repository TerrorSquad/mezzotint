//! The duplicate finder: near-copy pairs from the dHash table (`download::similar::near_index`), the bigger picture of
//! each first, and the pairs the owner settled: "not the same" (`pairs`) and "keep both" (`keptBoth`), both kept in
//! `<data>/mezzotint/not-same.json` by file name and never listed again. Names are content ids, so a settled pair stays
//! settled when a gallery is merged or renamed. A file from before Keep both was remembered has `pairs` only.

use crate::download::Stop;
use crate::download::similar::{near_index, pixels};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// dHash Hamming distance for a near copy.
pub const NEAR_BITS: u32 = 6;

/// The most pairs the window keeps: a clustered library (thousands of near-identical pictures) has millions of
/// pairs, and only the closest are worth a look before the next Find.
pub const PAIRS_KEPT: usize = 2_000;

const NOT_SAME: &str = "not-same.json";
/// `not-same.json`'s two lists: pairs marked not the same, and pairs kept both.
const NOT_SAME_KEY: &str = "pairs";
const KEPT_BOTH_KEY: &str = "keptBoth";

/// A picture as (gallery, file).
pub type Picture = (String, String);

/// Two pictures, each (gallery, file), `distance` bits apart; `identical` when they are the same file in two
/// galleries. The bigger of the two is `a`; `a_bigger` is false when they are the same size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub a: (String, String),
    pub b: (String, String),
    pub distance: u32,
    pub identical: bool,
    pub a_bigger: bool,
}

/// Which of two (pixels, bytes) is bigger: more pixels, else more bytes; None when they are the same.
#[must_use]
pub fn bigger(left: (u64, u64), right: (u64, u64)) -> Option<usize> {
    match left.cmp(&right) {
        std::cmp::Ordering::Greater => Some(0),
        std::cmp::Ordering::Less => Some(1),
        std::cmp::Ordering::Equal => None,
    }
}

/// (distance, i, j): two hashes' places and how many bits apart they are.
pub type Near = (u32, usize, usize);

/// A flat picture (2 or fewer bits set) looks like every other flat picture.
fn flat(h: u64) -> bool {
    h.count_ones() <= 2
}

/// Every (distance, i, j) with i < j and `hashes[i]`, `hashes[j]` at most `bits` apart, closest first, then by
/// index. Flat hashes pair with nothing. None when `stop` is set midway.
/// ponytail: O(n²) pairs, a BK-tree when 50k stops fitting in the 5 s budget
#[must_use]
pub fn pairs_within(hashes: &[u64], bits: u32, stop: &Stop) -> Option<Vec<Near>> {
    pairs_within_capped(hashes, bits, usize::MAX, stop).map(|(pairs, _)| pairs)
}

/// `pairs_within`, keeping only the closest `cap`, so memory stays bounded however clustered the hashes are; true
/// when more were found than kept.
#[must_use]
pub fn pairs_within_capped(hashes: &[u64], bits: u32, cap: usize, stop: &Stop) -> Option<(Vec<Near>, bool)> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get().saturating_sub(1))
        .max(2);
    let next = AtomicUsize::new(0);
    let more = AtomicBool::new(false);
    let out = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads.min(hashes.len()) {
            s.spawn(|| {
                let mut found = Vec::new();
                // rows handed out one at a time: early rows are longer, so this keeps the threads even
                while !stop.is_stopped() {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&h) = hashes.get(i) else { break };
                    if flat(h) {
                        continue;
                    }
                    for (j, &g) in hashes.iter().enumerate().skip(i + 1) {
                        let d = (h ^ g).count_ones();
                        if d <= bits && !flat(g) {
                            found.push((d, i, j));
                        }
                    }
                    if found.len() >= cap.saturating_mul(2) {
                        found.sort_unstable();
                        found.truncate(cap);
                        more.store(true, Ordering::Relaxed);
                    }
                }
                out.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .append(&mut found);
            });
        }
    });
    if stop.is_stopped() {
        return None;
    }
    let mut pairs = out.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    pairs.sort_unstable();
    let more = more.into_inner() || pairs.len() > cap;
    pairs.truncate(cap);
    Some((pairs, more))
}

/// A file-name pair in the order `not-same.json` keeps it.
fn sorted(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.into(), b.into())
    } else {
        (b.into(), a.into())
    }
}

impl OpenLibrary {
    /// Every near-copy pair across the library from `near_index` (hashing what isn't hashed yet, stoppable), flat
    /// pictures left out, pairs in `not-same.json` left out; identical names in two galleries are pairs with
    /// `identical`. Closest first; a picture in many pairs is listed with its closest only once per partner.
    ///
    /// Hidden pictures are left out, as in the look searches. A file in several galleries stands for itself by its
    /// first gallery in each near pair, and is paired with each of its other copies once.
    pub fn duplicate_pairs(&self, stop: &Stop) -> Result<Option<Vec<Pair>>, LibraryError> {
        Ok(self.duplicate_pairs_capped(usize::MAX, stop)?.map(|(pairs, _)| pairs))
    }

    /// `duplicate_pairs`, the closest `cap` only; true when there were more.
    pub fn duplicate_pairs_capped(&self, cap: usize, stop: &Stop) -> Result<Option<(Vec<Pair>, bool)>, LibraryError> {
        let Some(near) = near_index(self, NEAR_BITS, stop)? else {
            return Ok(None);
        };
        let not_same = self.settled()?;
        let visible = self.visible()?;
        // one hash per file name (the same name is the same picture), with the galleries showing it
        let mut files: Vec<(String, u64)> = Vec::new();
        let mut at: HashMap<&str, usize> = HashMap::new();
        for p in &near.pictures {
            let Ok(h) = u64::from_str_radix(&p.hash, 16) else {
                continue;
            };
            if visible.get(&p.file).is_some_and(|g| g.contains(&p.gallery)) && !at.contains_key(p.file.as_str()) {
                at.insert(&p.file, files.len());
                files.push((p.file.clone(), h));
            }
        }
        let hashes: Vec<u64> = files.iter().map(|(_, h)| *h).collect();
        // pairs marked "not the same" are dropped below, so they mustn't take the kept places
        let Some((near_pairs, mut more)) =
            pairs_within_capped(&hashes, NEAR_BITS, cap.saturating_add(not_same.len()), stop)
        else {
            return Ok(None);
        };
        let first = |file: &str| visible[file][0].clone();
        let mut pairs = Vec::new();
        for (file, _) in &files {
            let galleries = &visible[file];
            if galleries.len() > 1 && !not_same.contains(&sorted(file, file)) {
                for g in &galleries[1..] {
                    pairs.push(Pair {
                        a: (galleries[0].clone(), file.clone()),
                        b: (g.clone(), file.clone()),
                        distance: 0,
                        identical: true,
                        a_bigger: false,
                    });
                }
            }
        }
        for (distance, i, j) in near_pairs {
            let (fa, fb) = (&files[i].0, &files[j].0);
            if !not_same.contains(&sorted(fa, fb)) {
                pairs.push(Pair {
                    a: (first(fa), fa.clone()),
                    b: (first(fb), fb.clone()),
                    distance,
                    identical: false,
                    a_bigger: false,
                });
            }
        }
        pairs.sort_by(|x, y| (x.distance, !x.identical, &x.a, &x.b).cmp(&(y.distance, !y.identical, &y.a, &y.b)));
        more |= pairs.len() > cap;
        pairs.truncate(cap);
        // the bigger on the left: listed pixels, then the file's size on disk (the same order sealed or plain)
        let dims: HashMap<&str, (Option<u32>, Option<u32>)> = near
            .pictures
            .iter()
            .map(|p| (p.file.as_str(), (p.width, p.height)))
            .collect();
        let images = &self.paths().images_dir;
        let size = |(g, f): &Picture| {
            let (w, h) = dims.get(f.as_str()).copied().unwrap_or_default();
            let bytes = std::fs::metadata(images.join(g).join(f)).map_or(0, |m| m.len());
            (pixels(w, h), bytes)
        };
        for p in pairs.iter_mut().filter(|p| !p.identical) {
            match bigger(size(&p.a), size(&p.b)) {
                Some(0) => p.a_bigger = true,
                Some(_) => {
                    std::mem::swap(&mut p.a, &mut p.b);
                    p.a_bigger = true;
                }
                None => {}
            }
        }
        Ok(Some((pairs, more)))
    }

    /// Marks pairs "not the same" (or clears the mark): `<data>/mezzotint/not-same.json`, file-name pairs sorted.
    pub fn set_not_same(&self, pairs: &[(Picture, Picture)], on: bool) -> Result<(), LibraryError> {
        self.settle(NOT_SAME_KEY, pairs, on)
    }

    /// Marks pairs "keep both" (or clears the mark, Keep both's undo), beside the "not the same" ones.
    pub fn set_kept_both(&self, pairs: &[(Picture, Picture)], on: bool) -> Result<(), LibraryError> {
        self.settle(KEPT_BOTH_KEY, pairs, on)
    }

    /// Adds pairs to (or takes them from) the list `key` of `not-same.json`; the other list is kept as it is.
    fn settle(&self, key: &str, pairs: &[(Picture, Picture)], on: bool) -> Result<(), LibraryError> {
        for ((ga, fa), (gb, fb)) in pairs {
            // checks both names, so nothing but picture names goes into the file
            self.picture_path(ga, fa)?;
            self.picture_path(gb, fb)?;
        }
        self.update_own_json(NOT_SAME, |v| {
            let mut set: BTreeSet<(String, String)> = serde_json::from_value(v[key].take()).unwrap_or_default();
            for ((_, fa), (_, fb)) in pairs {
                if on {
                    set.insert(sorted(fa, fb));
                } else {
                    set.remove(&sorted(fa, fb));
                }
            }
            v[key] = serde_json::json!(set);
        })
    }

    /// The settled file-name pairs: not the same, and kept both.
    fn settled(&self) -> Result<BTreeSet<(String, String)>, LibraryError> {
        #[derive(serde::Deserialize, Default)]
        struct Settled {
            #[serde(default)]
            pairs: BTreeSet<(String, String)>,
            #[serde(default, rename = "keptBoth")]
            kept_both: BTreeSet<(String, String)>,
        }
        let mut s = self.read_own_json(NOT_SAME, Settled::default())?;
        s.pairs.append(&mut s.kept_both);
        Ok(s.pairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_within_closest_first_flat_left_out() {
        let a = 0x0f0f_0f0f_0f0f_0f0f_u64;
        let hashes = [a, a ^ 0b111, a ^ 0b1, 0b11, 0b1, a ^ 0xff_ffff];
        let pairs = pairs_within(&hashes, NEAR_BITS, &Stop::new()).unwrap();
        // flat hashes 3 and 4 are 1 bit apart but don't pair; 5 is 24 bits from a
        assert_eq!(pairs, vec![(1, 0, 2), (2, 1, 2), (3, 0, 1)]);
    }

    #[test]
    fn pairs_within_capped_keeps_the_closest() {
        let a = 0x0f0f_0f0f_0f0f_0f0f_u64;
        // 40 copies within a bit or two of each other: 780 pairs, the closest 5 kept
        let hashes: Vec<u64> = (0..40).map(|i| a ^ (i & 3)).collect();
        let all = pairs_within(&hashes, NEAR_BITS, &Stop::new()).unwrap();
        let (kept, more) = pairs_within_capped(&hashes, NEAR_BITS, 5, &Stop::new()).unwrap();
        assert!(more && all.len() == 780);
        assert_eq!(kept, all[..5]);
        let (kept, more) = pairs_within_capped(&hashes, NEAR_BITS, 780, &Stop::new()).unwrap();
        assert!(!more && kept == all);
    }

    #[test]
    fn pairs_within_stops() {
        let stop = Stop::new();
        stop.stop(crate::download::StopWhy::Shutdown);
        assert_eq!(pairs_within(&[1, 1, 1], NEAR_BITS, &stop), None);
    }
}
