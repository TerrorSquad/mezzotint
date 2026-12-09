//! The bounds on decoded pictures held for a slideshow: `MAX_DECODED` / `MAX_PIXELS` and `keep` from the library
//! format's reference implementation (app/composables/useSlideshow.ts), "the reference" below. Pure bookkeeping:
//! the caller owns the images and drops what comes back.

use std::collections::VecDeque;

/// The reference's `MAX_DECODED`.
pub const MAX_DECODED: usize = 200;
/// The reference's `MAX_PIXELS`: about 600 MB decoded at worst.
pub const MAX_PIXELS: u64 = 150_000_000;

/// What a slideshow decodes for a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Full,
    /// The 960 px thumbnail, standing in until the full size comes.
    Thumb,
    /// The full size at most the strip's width: a picture in the vertical strip.
    Strip,
}

/// Decoded pictures, oldest first, bounded by count and by pixels.
pub struct Budget<K, V> {
    entries: VecDeque<(K, V, u64)>,
    pixels: u64,
    max_count: usize,
    max_pixels: u64,
}

impl<K: PartialEq, V> Budget<K, V> {
    #[must_use]
    pub fn new(max_count: usize, max_pixels: u64) -> Self {
        Budget {
            entries: VecDeque::new(),
            pixels: 0,
            max_count,
            max_pixels,
        }
    }

    // ponytail: linear scans; at most 200 entries, a map plus order list if the bound ever grows
    #[must_use]
    pub fn get(&self, key: &K) -> Option<&V> {
        self.entries.iter().find(|e| e.0 == *key).map(|e| &e.1)
    }

    #[must_use]
    pub fn contains(&self, key: &K) -> bool {
        self.entries.iter().any(|e| e.0 == *key)
    }

    /// The reference's `keep`: a re-insert moves the key to the newest end without counting it twice; then the oldest
    /// unpinned entries go until both bounds hold, or only pinned ones and the new one are left. Returns every value
    /// let go (an old value under the same key included), for `drop_image`.
    pub fn insert(&mut self, key: K, value: V, pixels: u64, pinned: &[K]) -> Vec<V> {
        let mut gone = Vec::new();
        if let Some(at) = self.entries.iter().position(|e| e.0 == key) {
            let (_, old, px) = self.entries.remove(at).expect("position is in range");
            self.pixels -= px;
            gone.push(old);
        }
        self.entries.push_back((key, value, pixels));
        self.pixels += pixels;
        let last = self.entries.len() - 1;
        self.shrink(pinned, last, &mut gone);
        gone
    }

    /// Counts `key` as `pixels` now (an animation's frames held beside its picture): then the oldest unpinned
    /// entries go, as `insert`'s do, until both bounds hold; `key` itself stays. Returns every value let go.
    pub fn recount(&mut self, key: &K, pixels: u64, pinned: &[K]) -> Vec<V> {
        let mut gone = Vec::new();
        let Some(at) = self.entries.iter().position(|e| e.0 == *key) else {
            return gone;
        };
        self.pixels = self.pixels - self.entries[at].2 + pixels;
        self.entries[at].2 = pixels;
        self.shrink(pinned, at, &mut gone);
        gone
    }

    /// Lets the oldest entries go, never a pinned one or the one at `keep`, until both bounds hold.
    fn shrink(&mut self, pinned: &[K], mut keep: usize, gone: &mut Vec<V>) {
        while self.entries.len() > self.max_count || self.pixels > self.max_pixels {
            let Some(at) = (0..self.entries.len()).find(|&i| i != keep && !pinned.contains(&self.entries[i].0)) else {
                break;
            };
            let (_, v, px) = self.entries.remove(at).expect("position is in range");
            self.pixels -= px;
            gone.push(v);
            if at < keep {
                keep -= 1;
            }
        }
    }

    pub fn retain(&mut self, mut f: impl FnMut(&K) -> bool) -> Vec<V> {
        let mut gone = Vec::new();
        let mut kept = VecDeque::new();
        for e in self.entries.drain(..) {
            if f(&e.0) {
                kept.push_back(e);
            } else {
                self.pixels -= e.2;
                gone.push(e.1);
            }
        }
        self.entries = kept;
        gone
    }

    pub fn drain(&mut self) -> Vec<V> {
        self.pixels = 0;
        self.entries.drain(..).map(|e| e.1).collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.entries.iter().map(|e| &e.0)
    }

    /// The bounds: count and pixels.
    #[must_use]
    pub fn limits(&self) -> (usize, u64) {
        (self.max_count, self.max_pixels)
    }

    #[must_use]
    pub fn pixels(&self) -> u64 {
        self.pixels
    }
}

#[cfg(test)]
mod tests {
    use super::Budget;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn budget_stays_within_bounds(ops in prop::collection::vec((0u8..30, 1u64..50_000_000, any::<bool>()), 1..80)) {
            let mut b: Budget<u8, (u8, u64)> = Budget::new(10, 150_000_000);
            let mut pinned: Vec<u8> = Vec::new();
            let mut returned = 0usize;
            for (n, (key, px, pin)) in ops.iter().enumerate() {
                if *pin && pinned.len() < 3 && !pinned.contains(key) {
                    pinned.push(*key);
                }
                returned += b.insert(*key, (*key, *px), *px, &pinned).len();
                if b.len() > 10 || b.pixels() > 150_000_000 {
                    // only allowed when everything but the newest is pinned
                    let unpinned_old = b.entries.iter().take(b.len() - 1).filter(|e| !pinned.contains(&e.0)).count();
                    prop_assert_eq!(unpinned_old, 0);
                }
                // every value inserted so far is held or was returned, exactly once
                prop_assert_eq!(b.len() + returned, n + 1);
                prop_assert_eq!(b.pixels(), b.entries.iter().map(|e| e.2).sum::<u64>());
            }
        }
    }

    #[test]
    fn budget_reinsert_counts_once() {
        let mut b = Budget::new(5, 100);
        assert_eq!(b.insert("a", 1, 40, &[]), Vec::<i32>::new());
        assert_eq!(b.insert("b", 2, 40, &[]), Vec::<i32>::new());
        assert_eq!(b.insert("a", 3, 40, &[]), vec![1], "the old value comes back");
        assert_eq!((b.len(), b.pixels()), (2, 80));
        assert_eq!(b.get(&"a"), Some(&3));
        // a is newest now, so b is the oldest to go
        assert_eq!(b.insert("c", 4, 40, &[]), vec![2]);
        assert!(b.contains(&"a") && !b.contains(&"b"));
        assert_eq!(b.retain(|k| *k != "a"), vec![3]);
        assert_eq!(b.drain(), vec![4]);
        assert_eq!((b.len(), b.pixels()), (0, 0));
    }

    #[test]
    fn recount_evicts_others() {
        let mut b = Budget::new(5, 100);
        b.insert("a", 1, 30, &[]);
        b.insert("b", 2, 30, &[]);
        b.insert("c", 3, 30, &[]);
        assert_eq!(
            b.recount(&"b", 60, &["c"]),
            vec![1],
            "the oldest unpinned goes; b itself stays"
        );
        assert_eq!(b.pixels(), 90);
        assert_eq!(b.recount(&"b", 30, &[]), Vec::<i32>::new());
        assert_eq!(b.pixels(), 60);
        assert_eq!(
            b.recount(&"z", 500, &[]),
            Vec::<i32>::new(),
            "an unknown key changes nothing"
        );
        assert_eq!(
            b.recount(&"b", 500, &["c"]),
            Vec::<i32>::new(),
            "over, with only pinned left: held"
        );
        assert_eq!((b.len(), b.pixels()), (2, 530));
    }

    #[test]
    fn pinned_survive() {
        let mut b = Budget::new(2, 1000);
        b.insert(1, "a", 1, &[]);
        b.insert(2, "b", 1, &[1]);
        assert_eq!(b.insert(3, "c", 1, &[1]), vec!["b"], "the pinned oldest stays");
    }
}
