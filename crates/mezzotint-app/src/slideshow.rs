//! Slideshow logic ported from the library format's reference implementation (useSlideshow.ts,
//! useViewerSettings.ts, useViewerNav.ts, useViewerLayers.ts): speeds, orders, the play sequence, the clock and the
//! fade maths. "The reference" below means that implementation. Pure: the clock is fed the time.

// Picture counts, ms and speed steps are far inside the casts' ranges.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use crate::order::{PictureSort, sort_pictures};
use crate::pictures::Item;
use crate::zoom::Fit;
use mezzotint_core::gallery::Picture;
use rand::SeedableRng;
use rand::rngs::StdRng;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// The reference's `SPEEDS`: ms per picture.
pub const SPEEDS: [u32; 11] = [10, 25, 50, 100, 250, 500, 1000, 2000, 3000, 5000, 10_000];
/// Below this many ms per picture a show is "fast": thumbnails, never waiting.
pub const FAST_BELOW: u32 = 200;

#[must_use]
pub fn fast(interval: u32) -> bool {
    interval < FAST_BELOW
}

/// The reference's `changeSpeed`: -1 faster, +1 slower. Snaps up to a step first, clamps at the ends.
#[must_use]
pub fn change_speed(interval: u32, d: i32) -> u32 {
    let at = SPEEDS.iter().position(|&s| s >= interval).unwrap_or(SPEEDS.len() - 1);
    let to = (at as i64 + i64::from(d)).clamp(0, SPEEDS.len() as i64 - 1);
    SPEEDS[usize::try_from(to).unwrap_or(0)]
}

#[must_use]
pub fn speed_label(ms: u32) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{} s", ms / 1000)
    }
}

/// The reference's `ViewerOrder`. An unknown value reads as Gallery.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase", from = "String")]
pub enum Order {
    #[default]
    Gallery,
    Bytes,
    Pixels,
    Shuffle,
}

impl From<String> for Order {
    fn from(s: String) -> Self {
        match s.as_str() {
            "bytes" => Order::Bytes,
            "pixels" => Order::Pixels,
            "shuffle" => Order::Shuffle,
            _ => Order::Gallery,
        }
    }
}

impl Order {
    /// The reference's `ORDERS` labels.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Order::Gallery => "Gallery order",
            Order::Bytes => "Largest file first",
            Order::Pixels => "Highest resolution first",
            Order::Shuffle => "Shuffle",
        }
    }

    /// The reference's `cycleOrder` (O).
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Order::Gallery => Order::Bytes,
            Order::Bytes => Order::Pixels,
            Order::Pixels => Order::Shuffle,
            Order::Shuffle => Order::Gallery,
        }
    }

    /// The reference's `toggleShuffle` (S).
    #[must_use]
    pub fn toggle_shuffle(self) -> Self {
        if self == Order::Shuffle {
            Order::Gallery
        } else {
            Order::Shuffle
        }
    }
}

/// The transitions: the reference's two, and Ken Burns (milestone 21); any other word reads as Fade.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase", from = "String")]
pub enum Transition {
    #[default]
    Fade,
    KenBurns,
    None,
}

impl From<String> for Transition {
    fn from(s: String) -> Self {
        match s.as_str() {
            "none" => Transition::None,
            "kenburns" => Transition::KenBurns,
            _ => Transition::Fade,
        }
    }
}

impl Transition {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Transition::Fade => "Crossfade",
            Transition::KenBurns => "Ken Burns",
            Transition::None => "None",
        }
    }

    /// The reference's `cycleTransition` (T), with Ken Burns after the crossfade.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Transition::Fade => Transition::KenBurns,
            Transition::KenBurns => Transition::None,
            Transition::None => Transition::Fade,
        }
    }
}

/// What the viewer's filmstrip and top bar do when the pointer rests (`viewer.bars`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Bars {
    /// Stay drawn (they fade only while a show plays or in full screen).
    Stay,
    /// Fade after `IDLE_AFTER` in a window too, and come back with the pointer. The default: the picture is what the
    /// viewer is for, and a click on it brings the bars back (or sends them away) like a photo app's.
    #[default]
    Fade,
    /// Always drawn, at `SEE_THROUGH` until the pointer is over them.
    SeeThrough,
}

/// The slideshow settings (`viewer` in `prefs.json`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SlidePrefs {
    pub interval: u32,
    pub transition: Transition,
    #[serde(rename = "loop")]
    pub loop_on: bool,
    pub order: Order,
    /// ← → carry on round from the last picture to the first (and back); a playing show follows `loop_on`.
    pub wrap: bool,
    pub bars: Bars,
}

impl Default for SlidePrefs {
    fn default() -> Self {
        SlidePrefs {
            interval: 3000,
            transition: Transition::Fade,
            loop_on: true,
            order: Order::Gallery,
            wrap: false,
            bars: Bars::Fade,
        }
    }
}

impl SlidePrefs {
    /// The interval put on a step, as `changeSpeed(0)`.
    #[must_use]
    pub fn snapped(self) -> Self {
        SlidePrefs {
            interval: change_speed(self.interval, 0),
            ..self
        }
    }
}

/// The reference's `lookAhead`: how many pictures to read ahead.
#[must_use]
pub fn look_ahead(interval: u32, playing: bool) -> usize {
    if !playing {
        return 3;
    }
    let cap = if fast(interval) { 80 } else { 8 };
    cap.min(3.max(2000_usize.div_ceil(interval.max(1) as usize)))
}

/// The reference's transition `duration` / `effect`: ms the leaving picture takes to fade.
#[must_use]
pub fn fade_ms(t: Transition, playing: bool, interval: u32, fit: Fit) -> u32 {
    if t == Transition::None || fit == Fit::Actual {
        0
    } else if !playing {
        320
    } else if interval < 150 {
        0
    } else {
        // in u64: a huge interval can't overflow, and the cap keeps the result in u32
        (u64::from(interval) * 45 / 100).min(800) as u32
    }
}

/// How far Ken Burns zooms over the interval: 12 % over fit.
pub const KEN_BURNS_ZOOM: f32 = 1.12;

/// Scale over fit and offset (as fractions of the picture's size) at `progress` 0..=1 of the slide: zooming in on
/// even seeds, out on odd ones, toward one of four corners chosen by the seed. The picture always covers what it
/// covered at fit: no stage shows where picture was.
#[must_use]
pub fn ken_burns(progress: f32, seed: u64) -> (f32, (f32, f32)) {
    let p = progress.clamp(0.0, 1.0);
    let p = if seed.is_multiple_of(2) { p } else { 1.0 - p };
    let scale = 1.0 + (KEN_BURNS_ZOOM - 1.0) * p;
    // scaled about its centre the picture overhangs by (scale - 1) / 2 a side: moving it up to that far toward a
    // corner leaves its far edges where they were, so it still covers the fit rectangle
    let room = (scale - 1.0) / 2.0;
    let corner = (seed / 2) % 4;
    let dx = if corner & 1 == 0 { -room } else { room };
    let dy = if corner & 2 == 0 { -room } else { room };
    (scale, (dx, dy))
}

/// The leaving picture's opacity, 1.0 down to 0.0 over `ms`.
#[must_use]
pub fn fade_alpha(since: Duration, ms: u32) -> f32 {
    if ms == 0 {
        return 0.0;
    }
    (1.0 - since.as_secs_f32() * 1000.0 / ms as f32).clamp(0.0, 1.0)
}

/// The one order that next, the slideshow and the filmstrip follow (the reference's `useViewerNav.order`).
pub struct Sequence {
    order: Vec<usize>,
    pos_of: Vec<usize>,
}

impl Sequence {
    /// Shuffle is a seeded Fisher-Yates permutation with `current` moved first.
    #[must_use]
    pub fn new(items: &[Item], order: Order, current: usize, seed: u64) -> Sequence {
        let pics: Vec<&Picture> = items.iter().map(|i| &i.1).collect();
        let order = match order {
            Order::Gallery => (0..items.len()).collect(),
            Order::Bytes => sort_pictures(&pics, PictureSort::Bytes, false),
            Order::Pixels => sort_pictures(&pics, PictureSort::Pixels, false),
            Order::Shuffle => {
                let mut v: Vec<usize> = (0..items.len()).collect();
                let mut rng = StdRng::seed_from_u64(seed);
                for i in (1..v.len()).rev() {
                    v.swap(i, rand::RngExt::random_range(&mut rng, 0..=i));
                }
                if let Some(at) = v.iter().position(|&i| i == current) {
                    v.remove(at);
                    v.insert(0, current);
                }
                v
            }
        };
        let mut pos_of = vec![0; order.len()];
        for (p, &i) in order.iter().enumerate() {
            pos_of[i] = p;
        }
        Sequence { order, pos_of }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The item index at a position.
    #[must_use]
    pub fn at(&self, pos: usize) -> usize {
        self.order[pos]
    }

    /// The position of an item index.
    #[must_use]
    /// 0 for an index the sequence doesn't have (a stale one), so a caller never panics on it.
    pub fn pos(&self, item: usize) -> usize {
        self.pos_of.get(item).copied().unwrap_or(0)
    }

    /// The reference's `walk` (no A-B range, no "seen"): up to `count` item indices from `from` in direction `dir`,
    /// wrapping only with `loop_on`, never yielding `from`.
    #[must_use]
    pub fn walk(&self, from: usize, dir: isize, count: usize, loop_on: bool) -> Vec<usize> {
        let m = self.order.len() as isize;
        // an empty sequence or a stale index walks nowhere
        let Some(&start) = self.pos_of.get(from) else {
            return Vec::new();
        };
        let start = start as isize;
        let mut out = Vec::new();
        for k in 1..=m {
            if out.len() >= count {
                break;
            }
            let mut p = start + k * dir;
            if p < 0 || p >= m {
                if !loop_on {
                    break;
                }
                p = p.rem_euclid(m);
            }
            let i = self.order[p as usize];
            if i != from {
                out.push(i);
            }
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    Stay,
    /// Go to this item index.
    Go(usize),
    Stop,
}

/// The reference's frame-accurate slideshow clock (`tick` in useSlideshow.ts), fed the time.
#[derive(Default)]
pub struct Clock {
    elapsed_ms: f64,
    last: Option<Instant>,
    /// Waited for a slow original: the next pause starts afresh.
    late: bool,
}

impl Clock {
    pub fn reset(&mut self) {
        *self = Clock::default();
    }

    /// A fresh pause counted from `now` (play pressed), so the first picture stays exactly one interval.
    pub fn start(&mut self, now: Instant) {
        *self = Clock {
            last: Some(now),
            ..Clock::default()
        };
    }

    /// How far the current pause has run toward the next slide, from 0 to 1: the progress hairline's width.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // clamped to 0..=1 first
    pub fn fraction(&self, interval: u32) -> f32 {
        (self.elapsed_ms / f64::from(interval.max(1))).clamp(0.0, 1.0) as f32
    }

    /// The reference's `tick`, line for line.
    pub fn tick(
        &mut self,
        now: Instant,
        interval: u32,
        current: usize,
        upcoming: &dyn Fn(usize) -> Vec<usize>,
        loop_on: bool,
        ready: &dyn Fn(usize) -> bool,
    ) -> Tick {
        if let Some(last) = self.last {
            self.elapsed_ms += now.saturating_duration_since(last).as_secs_f64() * 1000.0;
        }
        self.last = Some(now);
        // 0 would make every tick an endless run of steps
        let interval = interval.max(1);
        let pace = f64::from(interval);
        if self.elapsed_ms < pace {
            return Tick::Stay;
        }
        let is_fast = fast(interval);
        let steps = if is_fast {
            (self.elapsed_ms / pace).floor() as usize
        } else {
            1
        };
        let next = upcoming(steps.max(if is_fast { look_ahead(interval, true) } else { 1 }));
        // saturating: an empty list gives `at` 0 and nothing there
        let at = steps.min(next.len()).saturating_sub(1);
        let Some(&to) = next.get(at).or(loop_on.then_some(&current)) else {
            return Tick::Stop;
        };
        if is_fast {
            // never wait: one that isn't ready is passed over, and if none is, the current stays a little longer
            let go = next.get(at..).and_then(|rest| rest.iter().copied().find(|&i| ready(i)));
            self.elapsed_ms -= steps as f64 * pace;
            go.map_or(Tick::Stay, Tick::Go)
        } else if ready(to) || self.elapsed_ms >= pace + f64::from(interval.min(2000)) {
            // normal speeds wait for the original rather than flash an empty frame, but not for long
            self.elapsed_ms = if self.late { 0.0 } else { self.elapsed_ms - pace };
            self.late = false;
            Tick::Go(to)
        } else {
            self.late = true;
            Tick::Stay
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn speeds_step_and_snap() {
        assert_eq!(change_speed(3000, -1), 2000);
        assert_eq!(change_speed(10, -1), 10);
        assert_eq!(change_speed(10_000, 1), 10_000);
        assert_eq!(change_speed(1200, 0), 2000);
        assert_eq!(change_speed(1200, -1), 1000);
        assert_eq!(change_speed(20_000, -1), 5000);
        assert_eq!(speed_label(500), "500 ms");
        assert_eq!(speed_label(10), "10 ms");
        assert_eq!(speed_label(1000), "1 s");
        assert_eq!(speed_label(10_000), "10 s");
    }

    #[test]
    fn fast_below_200() {
        assert!(fast(100));
        assert!(!fast(200));
        assert!(!fast(250));
    }

    #[test]
    fn look_ahead_table() {
        assert_eq!(look_ahead(10, true), 80);
        assert_eq!(look_ahead(250, true), 8);
        assert_eq!(look_ahead(1000, true), 3);
        assert_eq!(look_ahead(3000, true), 3);
        assert_eq!(look_ahead(10, false), 3);
    }

    #[test]
    fn orders_cycle_and_shuffle_toggles() {
        let mut o = Order::Gallery;
        let seen: Vec<_> = (0..4)
            .map(|_| {
                o = o.next();
                o
            })
            .collect();
        assert_eq!(seen, [Order::Bytes, Order::Pixels, Order::Shuffle, Order::Gallery]);
        assert_eq!(Order::Gallery.toggle_shuffle(), Order::Shuffle);
        assert_eq!(Order::Shuffle.toggle_shuffle(), Order::Gallery);
        assert_eq!(Order::Bytes.toggle_shuffle(), Order::Shuffle);
        assert_eq!(Order::Pixels.label(), "Highest resolution first");
        assert_eq!(Transition::Fade.next().next().next(), Transition::Fade);
        assert_eq!(Transition::Fade.next(), Transition::KenBurns);
        assert_eq!(
            (
                Transition::Fade.label(),
                Transition::KenBurns.label(),
                Transition::None.label()
            ),
            ("Crossfade", "Ken Burns", "None")
        );
    }

    #[test]
    fn transition_cycle() {
        let read = |w: &str| serde_json::from_str::<Transition>(&format!("\"{w}\"")).unwrap();
        assert_eq!(read("fade"), Transition::Fade);
        assert_eq!(read("none"), Transition::None);
        assert_eq!(read("kenburns"), Transition::KenBurns);
        assert_eq!(read("sparkle"), Transition::Fade, "an unknown word reads as Fade");
        assert_eq!(serde_json::to_string(&Transition::KenBurns).unwrap(), "\"kenburns\"");
    }

    #[test]
    fn ken_burns_table() {
        let z = KEN_BURNS_ZOOM;
        let r = (z - 1.0) / 2.0;
        // seed 0: in, corner 0 (up left); seed 2: in, corner 1; seed 4: corner 2; seed 6: corner 3
        assert_eq!(ken_burns(0.0, 0), (1.0, (0.0, 0.0)));
        assert_eq!(ken_burns(1.0, 0), (z, (-r, -r)));
        assert_eq!(ken_burns(1.0, 2), (z, (r, -r)));
        assert_eq!(ken_burns(1.0, 4), (z, (-r, r)));
        assert_eq!(ken_burns(1.0, 6), (z, (r, r)));
        // odd seeds zoom out: full zoom first, fit last
        assert_eq!(ken_burns(0.0, 1), (z, (-r, -r)));
        assert_eq!(ken_burns(1.0, 1), (1.0, (0.0, 0.0)));
        assert_eq!(ken_burns(2.0, 0), ken_burns(1.0, 0), "progress is clamped");
    }

    #[test]
    fn fade_durations() {
        let f = Fit::Fit;
        assert_eq!(fade_ms(Transition::None, true, 3000, f), 0);
        assert_eq!(fade_ms(Transition::Fade, true, 3000, Fit::Actual), 0);
        assert_eq!(fade_ms(Transition::Fade, true, 100, f), 0);
        assert_eq!(fade_ms(Transition::Fade, true, 1000, f), 450);
        assert_eq!(fade_ms(Transition::Fade, true, 3000, f), 800);
        assert_eq!(fade_ms(Transition::Fade, false, 3000, f), 320);
        assert!((fade_alpha(Duration::ZERO, 400) - 1.0).abs() < 1e-6);
        assert!((fade_alpha(Duration::from_millis(200), 400) - 0.5).abs() < 1e-6);
        assert!(fade_alpha(Duration::from_millis(500), 400).abs() < 1e-6);
        assert!(fade_alpha(Duration::ZERO, 0).abs() < 1e-6);
        assert_eq!(fade_ms(Transition::Fade, true, u32::MAX, f), 800, "no overflow");
    }

    fn item(i: usize, bytes: u64, wh: (u32, u32)) -> Item {
        let p = Picture {
            file: format!("{i:012x}.jpg"),
            width: Some(wh.0),
            height: Some(wh.1),
            bytes,
            starred: false,
            hidden: false,
            mtime_ms: 0,
            src: None,
            page: None,
        };
        ("g".into(), p)
    }

    #[test]
    fn sequence_orders() {
        let items: Vec<Item> = [(5, (1, 9)), (9, (2, 2)), (7, (3, 4)), (9, (1, 1))]
            .iter()
            .enumerate()
            .map(|(i, &(b, wh))| item(i, b, wh))
            .collect();
        let pics: Vec<&Picture> = items.iter().map(|i| &i.1).collect();
        let seq = |o| Sequence::new(&items, o, 0, 1);
        let ids = |s: &Sequence| (0..s.len()).map(|p| s.at(p)).collect::<Vec<_>>();
        assert_eq!(ids(&seq(Order::Gallery)), [0, 1, 2, 3]);
        assert_eq!(ids(&seq(Order::Bytes)), sort_pictures(&pics, PictureSort::Bytes, false));
        assert_eq!(
            ids(&seq(Order::Pixels)),
            sort_pictures(&pics, PictureSort::Pixels, false)
        );
        let s = seq(Order::Bytes);
        assert!((0..4).all(|i| s.at(s.pos(i)) == i));
    }

    proptest! {
        #[test]
        fn never_uncovers(progress in -0.5f32..1.5, seed: u64) {
            let (scale, (dx, dy)) = ken_burns(progress, seed);
            prop_assert!((1.0..=KEN_BURNS_ZOOM).contains(&scale));
            // the picture's edges, as fractions of its fit size, must reach past 0 and 1 on both axes
            for d in [dx, dy] {
                let (near, far) = (-(scale - 1.0) / 2.0 + d, 1.0 + (scale - 1.0) / 2.0 + d);
                prop_assert!(near <= 1e-6 && far >= 1.0 - 1e-6, "{near} {far}");
            }
        }

        #[test]
        fn shuffle_is_seeded_permutation(seed: u64, len in 1usize..60, cur in 0usize..60) {
            let current = cur % len;
            let items: Vec<Item> = (0..len).map(|i| item(i, 1, (1, 1))).collect();
            let a = Sequence::new(&items, Order::Shuffle, current, seed);
            let b = Sequence::new(&items, Order::Shuffle, current, seed);
            let ids = |s: &Sequence| (0..s.len()).map(|p| s.at(p)).collect::<Vec<_>>();
            prop_assert_eq!(ids(&a), ids(&b));
            prop_assert_eq!(a.at(0), current);
            let mut sorted = ids(&a);
            sorted.sort_unstable();
            prop_assert_eq!(sorted, (0..len).collect::<Vec<_>>());
        }
    }

    #[test]
    fn walk_steps_through_in_order() {
        let items: Vec<Item> = (0..5).map(|i| item(i, 1, (1, 1))).collect();
        let s = Sequence::new(&items, Order::Gallery, 0, 0);
        assert_eq!(s.walk(1, 1, 2, false), [2, 3]);
        assert_eq!(s.walk(3, 1, 5, false), [4], "stops at the end");
        assert_eq!(s.walk(4, 1, 3, false), Vec::<usize>::new());
        assert_eq!(s.walk(4, 1, 3, true), [0, 1, 2], "wraps");
        assert_eq!(s.walk(0, -1, 2, true), [4, 3]);
        assert_eq!(s.walk(0, -1, 2, false), Vec::<usize>::new());
        assert_eq!(s.walk(2, 1, 99, true), [3, 4, 0, 1], "never yields from");
        let one = Sequence::new(&items[..1], Order::Gallery, 0, 0);
        assert_eq!(one.walk(0, 1, 3, true), Vec::<usize>::new());
        assert_eq!(one.walk(0, 1, 3, false), Vec::<usize>::new());
        // a gallery that emptied, or an index left over from a longer list, never panics
        let empty = Sequence::new(&[], Order::Gallery, 0, 0);
        assert_eq!(empty.walk(0, 1, 3, true), Vec::<usize>::new());
        assert_eq!(empty.pos(0), 0);
        assert_eq!(s.walk(9, 1, 3, true), Vec::<usize>::new());
        assert_eq!(s.pos(9), 0);
    }

    fn ms(base: Instant, n: u64) -> Instant {
        base + Duration::from_millis(n)
    }
    fn up(c: usize) -> impl Fn(usize) -> Vec<usize> {
        move |n| (1..=n).map(|k| c + k).collect()
    }

    #[test]
    fn clock_normal_pace() {
        let (mut c, t0) = (Clock::default(), Instant::now());
        let all = |_| true;
        assert_eq!(c.tick(t0, 3000, 0, &up(0), true, &all), Tick::Stay);
        assert_eq!(c.tick(ms(t0, 2999), 3000, 0, &up(0), true, &all), Tick::Stay);
        assert_eq!(c.tick(ms(t0, 3000), 3000, 0, &up(0), true, &all), Tick::Go(1));
        assert_eq!(c.tick(ms(t0, 5999), 3000, 1, &up(1), true, &all), Tick::Stay);
        assert_eq!(c.tick(ms(t0, 6000), 3000, 1, &up(1), true, &all), Tick::Go(2));
    }

    #[test]
    fn clock_waits_for_original_at_most() {
        let (mut c, t0) = (Clock::default(), Instant::now());
        let none = |_| false;
        c.tick(t0, 3000, 0, &up(0), true, &none);
        assert_eq!(c.tick(ms(t0, 3000), 3000, 0, &up(0), true, &none), Tick::Stay);
        assert_eq!(c.tick(ms(t0, 4999), 3000, 0, &up(0), true, &none), Tick::Stay);
        assert_eq!(c.tick(ms(t0, 5000), 3000, 0, &up(0), true, &none), Tick::Go(1));
        // the pause starts afresh
        assert_eq!(c.tick(ms(t0, 7999), 3000, 1, &up(1), true, &|_| true), Tick::Stay);
        assert_eq!(c.tick(ms(t0, 8000), 3000, 1, &up(1), true, &|_| true), Tick::Go(2));
    }

    #[test]
    fn clock_fast_skips_unready() {
        let (mut c, t0) = (Clock::default(), Instant::now());
        let ready = |i: usize| i >= 4; // next = 1.., so next[2] = 3 isn't ready and next[3] = 4 is
        c.tick(t0, 10, 0, &up(0), true, &ready);
        assert_eq!(c.tick(ms(t0, 35), 10, 0, &up(0), true, &ready), Tick::Go(4));
        // 5 ms carried: the next 5 ms make a step
        assert_eq!(c.tick(ms(t0, 39), 10, 4, &up(4), true, &|_| true), Tick::Stay);
        assert_eq!(c.tick(ms(t0, 40), 10, 4, &up(4), true, &|_| true), Tick::Go(5));
    }

    #[test]
    fn clock_fast_none_ready_stays() {
        let (mut c, t0) = (Clock::default(), Instant::now());
        c.tick(t0, 10, 0, &up(0), true, &|_| false);
        assert_eq!(c.tick(ms(t0, 35), 10, 0, &up(0), true, &|_| false), Tick::Stay);
        // the clock ran on: 5 ms are carried
        assert_eq!(c.tick(ms(t0, 40), 10, 0, &up(0), true, &|_| true), Tick::Go(1));
    }

    #[test]
    fn clock_zero_interval_is_one() {
        let (mut c, t0) = (Clock::default(), Instant::now());
        c.start(t0);
        let seen = std::cell::Cell::new(0);
        let up = |n: usize| {
            seen.set(n);
            (1..=n).collect()
        };
        assert_eq!(c.tick(ms(t0, 5), 0, 0, &up, true, &|_| true), Tick::Go(5));
        assert_eq!(seen.get(), 80, "5 steps of 1 ms, read ahead as at 1 ms: no huge count");
    }

    #[test]
    fn clock_start_counts_from_play() {
        let (mut c, t0) = (Clock::default(), Instant::now());
        c.start(t0);
        assert_eq!(c.tick(ms(t0, 2999), 3000, 0, &up(0), true, &|_| true), Tick::Stay);
        assert_eq!(c.tick(ms(t0, 3000), 3000, 0, &up(0), true, &|_| true), Tick::Go(1));
    }

    #[test]
    fn clock_stops_at_end_without_loop() {
        let (mut c, t0) = (Clock::default(), Instant::now());
        let end = |_| Vec::new();
        c.tick(t0, 3000, 4, &end, false, &|_| true);
        assert_eq!(c.tick(ms(t0, 3000), 3000, 4, &end, false, &|_| true), Tick::Stop);
        let mut c = Clock::default();
        c.tick(t0, 3000, 0, &end, true, &|_| true);
        assert_eq!(c.tick(ms(t0, 3000), 3000, 0, &end, true, &|_| true), Tick::Go(0));
    }
}
