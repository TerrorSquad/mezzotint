//! Which thumbnails to load first, and the bounded cache they live in. Pure, so it's tested without a window.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::ops::Range;

/// Takes from `a` and `b` in turn, `a` first, until both run out.
fn interleave(a: impl Iterator<Item = usize>, b: impl Iterator<Item = usize>) -> Vec<usize> {
    let (mut a, mut b) = (a.fuse(), b.fuse());
    let mut out = Vec::new();
    loop {
        match (a.next(), b.next()) {
            (None, None) => return out,
            (x, y) => out.extend(x.into_iter().chain(y)),
        }
    }
}

/// The visible items from the middle outwards, then `overscan` items above and below, interleaved nearest first;
/// nothing at or past `total`. The grid passes `overscan` as rows × tiles per row.
#[must_use]
pub fn near_to_far(visible: Range<usize>, total: usize, overscan: usize) -> Vec<usize> {
    let end = visible.end.min(total);
    let start = visible.start.min(end);
    let mid = start + (end - start) / 2;
    let mut out = interleave(mid..end, (start..mid).rev());
    out.extend(interleave(
        (start.saturating_sub(overscan)..start).rev(),
        end..end.saturating_add(overscan).min(total),
    ));
    out
}

/// Rows above and below the visible ones whose thumbnails load next.
pub const OVERSCAN_ROWS: usize = 2;

/// A grid's items to load for its visible `rows` of `cols` items each, nearest first, with `overscan_rows` rows
/// above and below.
#[must_use]
pub fn grid_wanted(rows: Range<usize>, cols: usize, total: usize, overscan_rows: usize) -> Vec<usize> {
    let visible = (rows.start * cols).min(total)..(rows.end * cols).min(total);
    near_to_far(visible, total, overscan_rows * cols)
}

/// A least-recently-used map of at most `cap` entries. Each touch pushes a stamp; stale stamps are skipped when
/// evicting and swept out once they outnumber the entries.
pub struct Lru<K, V> {
    cap: usize,
    map: HashMap<K, (V, u64)>,
    order: VecDeque<(K, u64)>,
    clock: u64,
}

impl<K: Hash + Eq + Clone, V> Lru<K, V> {
    #[must_use]
    pub fn new(cap: usize) -> Self {
        Lru {
            cap,
            map: HashMap::new(),
            order: VecDeque::new(),
            clock: 0,
        }
    }

    fn touch(&mut self, key: &K) -> u64 {
        self.clock += 1;
        self.order.push_back((key.clone(), self.clock));
        if self.order.len() > 4 * self.cap.max(16) {
            let map = &self.map;
            self.order
                .retain(|(k, s)| map.get(k).is_some_and(|(_, current)| current == s) || *s == self.clock);
        }
        self.clock
    }

    /// The value, marked as just used.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        if !self.map.contains_key(key) {
            return None;
        }
        let stamp = self.touch(key);
        let entry = self.map.get_mut(key)?;
        entry.1 = stamp;
        Some(&entry.0)
    }

    /// The value, without marking it used (for a reader that can't change the order, as a row being drawn).
    #[must_use]
    pub fn peek(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|(v, _)| v)
    }

    /// Inserts (or replaces) the value and returns what fell out: the oldest entries past `cap`, and a replaced value.
    pub fn insert(&mut self, key: K, value: V) -> Vec<V> {
        let stamp = self.touch(&key);
        let mut evicted: Vec<V> = self
            .map
            .insert(key, (value, stamp))
            .map(|(v, _)| v)
            .into_iter()
            .collect();
        while self.map.len() > self.cap {
            let Some((k, s)) = self.order.pop_front() else { break };
            if self.map.get(&k).is_some_and(|(_, current)| *current == s)
                && let Some((v, _)) = self.map.remove(&k)
            {
                evicted.push(v);
            }
        }
        evicted
    }

    /// Takes out the least recently used entry.
    pub fn pop_oldest(&mut self) -> Option<V> {
        while let Some((k, s)) = self.order.pop_front() {
            if self.map.get(&k).is_some_and(|(_, current)| *current == s) {
                return self.map.remove(&k).map(|(v, _)| v);
            }
        }
        None
    }

    /// Empties it, handing back every value.
    pub fn drain(&mut self) -> Vec<V> {
        self.order.clear();
        self.map.drain().map(|(_, (v, _))| v).collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{Lru, near_to_far};
    use proptest::prelude::{prop_assert, prop_assert_eq, proptest};
    use std::collections::HashSet;

    #[test]
    fn near_to_far_orders() {
        assert_eq!(near_to_far(10..14, 100, 3), [12, 11, 13, 10, 9, 14, 8, 15, 7, 16]);
        assert_eq!(near_to_far(0..3, 100, 2), [1, 0, 2, 3, 4], "nothing above the top");
        assert_eq!(near_to_far(8..10, 10, 3), [9, 8, 7, 6, 5], "nothing past the end");
        assert_eq!(near_to_far(0..10, 4, 2), [2, 1, 3, 0], "total smaller than the range");
        assert_eq!(
            near_to_far(20..30, 4, 2),
            [3, 2],
            "range past the end: the overscan above the end"
        );
        assert_eq!(near_to_far(5..5, 10, 1), [4, 5], "nothing visible: overscan only");
    }

    proptest! {
        #[test]
        fn near_to_far_covers_each_once(start in 0usize..200, len in 0usize..60, total in 0usize..250, overscan in 0usize..40) {
            let got = near_to_far(start..start + len, total, overscan);
            let set: HashSet<_> = got.iter().copied().collect();
            prop_assert_eq!(set.len(), got.len(), "no repeats");
            let end = (start + len).min(total);
            let begin = start.min(end);
            let expected: HashSet<_> = (begin.saturating_sub(overscan)..(end + overscan).min(total)).collect();
            prop_assert_eq!(&set, &expected);
            prop_assert!(got[..end - begin].iter().all(|i| (begin..end).contains(i)), "visible first");
        }
    }

    #[test]
    fn lru_evicts_oldest_and_returns_them() {
        let mut lru = Lru::new(3);
        for (k, v) in [(1, "a"), (2, "b"), (3, "c")] {
            assert_eq!(lru.insert(k, v), Vec::<&str>::new());
        }
        assert_eq!(lru.get(&1), Some(&"a"), "1 is now the newest");
        assert_eq!(lru.insert(4, "d"), ["b"]);
        assert_eq!(lru.insert(5, "e"), ["c"]);
        assert_eq!(lru.len(), 3);
        assert_eq!(lru.get(&2), None);
        assert_eq!(lru.insert(1, "A"), ["a"], "a replaced value comes back too");
        // many touches don't grow it or confuse the order
        for _ in 0..1000 {
            lru.get(&4);
        }
        assert_eq!(lru.insert(6, "f"), ["e"]);
        assert_eq!(lru.insert(7, "g"), ["A"]);
        assert_eq!(lru.len(), 3);
        lru.get(&4);
        assert_eq!(lru.pop_oldest(), Some("f"), "4 was touched last");
        let mut all = lru.drain();
        all.sort_unstable();
        assert_eq!(all, ["d", "g"]);
        assert_eq!(lru.pop_oldest(), None);
        assert!(lru.is_empty());
    }
}
