//! How fast a site may be asked: the slowest of Mezzotint's own slow-down, the settings' and the site definition's
//! hints (`gap_for`, `pictures_at_once`, `raise_gap`, `ease_pace`), and the night window for retries
//! (`next_retry_at`). Every rule takes
//! the clock and the random number as arguments.

use super::Kind;
use super::settings::{AutoPace, AutoRetry, DownloadSettings, RetryMode, SitePace};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use jiff::{ToSpan, ZonedDateTime};
use serde_json::Value;
use std::collections::BTreeMap;

const PREFS: &str = "prefs.json";

/// The fixed limits of every request.
pub struct Limits {
    pub page_concurrency: usize,
    pub image_concurrency: usize,
    pub headers_secs: u64,
    pub idle_secs: u64,
    pub retries: u32,
    pub max_backoff_ms: u64,
    pub ease_after: u32,
    pub max_redirects: u32,
}

pub const LIMITS: Limits = Limits {
    page_concurrency: 1,
    image_concurrency: 4,
    headers_secs: 30,
    idle_secs: 30,
    retries: 2,
    max_backoff_ms: 60_000,
    ease_after: 100,
    max_redirects: 5,
};

/// The cap on a picture gap; pages cap at 30 s.
const IMAGE_CAP_MS: u64 = 10_000;
const PAGE_CAP_MS: u64 = 30_000;

pub struct Pace<'a> {
    pub settings: &'a DownloadSettings,
    /// Mezzotint's own slow-downs, by site (`prefs.json`).
    pub own: &'a BTreeMap<String, AutoPace>,
    /// The site definition's `[pace]` hints for this site: one more source, which can only slow it down.
    pub hints: Option<&'a SitePace>,
}

fn gap_of(a: &AutoPace, kind: Kind) -> Option<u64> {
    match kind {
        Kind::Page => a.page_delay_ms,
        Kind::Image => a.image_delay_ms,
    }
}

impl Pace<'_> {
    fn site(&self, site: &str) -> Option<&SitePace> {
        self.settings.sites.get(site)
    }

    /// The gap you set for the site, else the global one (`yourGap`).
    fn your_gap(&self, site: &str, kind: Kind) -> u64 {
        let own = self.site(site).and_then(|s| match kind {
            Kind::Page => s.page_delay_ms,
            Kind::Image => s.image_delay_ms,
        });
        own.unwrap_or(match kind {
            Kind::Page => self.settings.page_delay_ms,
            Kind::Image => self.settings.image_delay_ms,
        })
    }

    fn your_at_once(&self, site: &str) -> usize {
        self.site(site)
            .and_then(|s| s.image_concurrency)
            .unwrap_or(LIMITS.image_concurrency)
    }

    /// The gap between requests to this site: the slowest of the three (`gapFor`).
    #[must_use]
    pub fn gap_for(&self, site: &str, kind: Kind) -> u64 {
        let ours = self.own.get(site).and_then(|a| gap_of(a, kind));
        let theirs = self
            .site(site)
            .and_then(|s| s.auto.as_ref())
            .and_then(|a| gap_of(a, kind));
        let hint = self.hints.and_then(|h| match kind {
            Kind::Page => h.page_delay_ms,
            Kind::Image => h.image_delay_ms,
        });
        ours.unwrap_or(0)
            .max(theirs.unwrap_or(0))
            .max(self.your_gap(site, kind))
            .max(hint.unwrap_or(0))
    }

    /// How many of the site's pictures are asked for at once: the fewest of the three (`picturesAtOnce`).
    #[must_use]
    pub fn pictures_at_once(&self, site: &str) -> usize {
        let ours = self.own.get(site).and_then(|a| a.image_concurrency);
        let theirs = self
            .site(site)
            .and_then(|s| s.auto.as_ref())
            .and_then(|a| a.image_concurrency);
        let hint = self.hints.and_then(|h| h.image_concurrency);
        ours.unwrap_or(usize::MAX)
            .min(theirs.unwrap_or(usize::MAX))
            .min(self.your_at_once(site))
            .min(hint.unwrap_or(usize::MAX))
    }
}

/// After a bot check or a refused picture (`raiseGap`): the site's gap doubles (at least +0.5 s) up to the cap, never
/// below yours, and pictures are asked for one at a time. Returns the site's new own slow-down and the new gap.
#[must_use]
pub fn raise_gap(p: &Pace, site: &str, kind: Kind) -> (AutoPace, u64) {
    let cur = p.gap_for(site, kind);
    let cap = cur.max(if kind == Kind::Page { PAGE_CAP_MS } else { IMAGE_CAP_MS });
    // saturating: a huge saved gap must never wrap round to a short one
    let next = cur.saturating_mul(2).max(cur.saturating_add(500)).min(cap);
    let mut auto = p.own.get(site).cloned().unwrap_or_default();
    match kind {
        Kind::Page => auto.page_delay_ms = Some(next),
        Kind::Image => {
            auto.image_delay_ms = Some(next);
            auto.image_concurrency = Some(1);
        }
    }
    (auto, next)
}

/// The pace a site is at after easing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eased {
    pub image_delay_ms: u64,
    pub image_concurrency: usize,
    pub done: bool,
}

/// After `ease_after` clean pictures (`easePace`): half of what was added to each gap comes off (all of it under
/// 100 ms) and one more picture goes at once, until the site is back at your pace. `None` when the site has no own
/// slow-down; `Some((None, _))` when it eased all the way back.
#[must_use]
pub fn ease_pace(p: &Pace, site: &str) -> Option<(Option<AutoPace>, Eased)> {
    let mut next = p.own.get(site)?.clone();
    for kind in [Kind::Page, Kind::Image] {
        let slot = match kind {
            Kind::Page => &mut next.page_delay_ms,
            Kind::Image => &mut next.image_delay_ms,
        };
        let Some(raised) = *slot else { continue };
        let yours = p.your_gap(site, kind);
        let extra = raised.saturating_sub(yours) / 2;
        *slot = if extra < 100 { None } else { Some(yours + extra) };
    }
    if let Some(n) = next.image_concurrency {
        next.image_concurrency = (n + 1 < p.your_at_once(site)).then_some(n + 1);
    }
    let mut own = p.own.clone();
    let left = (!next.is_empty()).then_some(next);
    match &left {
        Some(a) => own.insert(site.to_string(), a.clone()),
        None => own.remove(site),
    };
    let after = Pace {
        settings: p.settings,
        own: &own,
        hints: None,
    };
    let eased = Eased {
        image_delay_ms: after.gap_for(site, Kind::Image),
        image_concurrency: after.pictures_at_once(site),
        done: left.is_none(),
    };
    Some((left, eased))
}

/// A gap with jitter, ×0.75 to ×1.25, so requests don't land on a beat; `r` is a random number in `[0, 1)`.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn jitter(ms: u64, r: f64) -> u64 {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let out = ms as f64 * (0.75 + r * 0.5);
    out as u64
}

/// Settings › Downloads' **Pages a minute** or **Pictures a minute** as the shortest gap between two requests to one
/// server, rounded up so the limit is never beaten; none is 0 (no floor).
#[must_use]
pub fn per_minute_gap(per_minute: Option<u32>) -> u64 {
    per_minute
        .filter(|n| *n > 0)
        .map_or(0, |n| 60_000u64.div_ceil(u64::from(n)))
}

/// The gap a lane keeps after a request: the jittered pace, never under the owner's floor. The floor is applied after
/// the jitter, so a short draw can't slip past a requests-a-minute limit, and as a floor it only ever slows: a
/// site's pace, robots.txt's Crawl-delay and Retry-After stay as they were when they are slower.
#[must_use]
pub fn lane_gap(pace_ms: u64, floor_ms: u64, r: f64) -> u64 {
    jitter(pace_ms, r).max(floor_ms)
}

/// When the next automatic try may run (`nextRetryAt`): `every_min` after `after`, moved to the next window start
/// when that falls outside the night window, by the clock of `after`'s time zone; `None` when retrying is off.
#[must_use]
pub fn next_retry_at(after: &ZonedDateTime, r: &AutoRetry) -> Option<ZonedDateTime> {
    if r.mode == RetryMode::Off {
        return None;
    }
    next_in_window(after, r.every_min, r.from, r.to, r.mode == RetryMode::Night)
}

/// `every_min` after `after`; with `window_only`, moved to the next start of the `from`-`to` window (hours, by the
/// clock of `after`'s time zone) when it falls outside it. Retries and subscriptions share it.
#[must_use]
pub fn next_in_window(
    after: &ZonedDateTime,
    every_min: u32,
    from: u32,
    to: u32,
    window_only: bool,
) -> Option<ZonedDateTime> {
    let t = after.checked_add(i64::from(every_min).minutes()).ok()?;
    let h = u32::try_from(t.hour()).ok()?;
    let inside = if from <= to {
        h >= from && h < to
    } else {
        h >= from || h < to
    };
    if !window_only || inside {
        return Some(t);
    }
    // a local time that doesn't exist (clocks going forward) moves forward, as `setHours` does
    let start_on = |date: jiff::civil::Date| {
        let hour = i8::try_from(from.min(23)).ok()?;
        date.at(hour, 0, 0, 0).to_zoned_datetime(t.time_zone().clone()).ok()
    };
    let start = start_on(t.date())?;
    if start > t {
        Some(start)
    } else {
        start_on(t.date().tomorrow().ok()?)
    }
}

/// Whether `now` is inside the download hours `from`-`to` (whole hours by `now`'s clock; `from > to` spans midnight,
/// `from == to` is all day).
#[must_use]
pub fn in_hours(now: &ZonedDateTime, from_hour: u32, to_hour: u32) -> bool {
    let h = u32::try_from(now.hour()).unwrap_or(0);
    hours_meet((from_hour, to_hour), (h, (h + 1) % 24))
}

/// Whether two hour windows share an hour (Settings says so when the download hours and the night window for
/// automatic retries never meet: the retries would then never run).
#[must_use]
pub fn hours_meet(a: (u32, u32), b: (u32, u32)) -> bool {
    let inside = |(from, to): (u32, u32), h: u32| match from.cmp(&to) {
        std::cmp::Ordering::Equal => true,
        std::cmp::Ordering::Less => h >= from && h < to,
        std::cmp::Ordering::Greater => h >= from || h < to,
    };
    (0..24).any(|h| inside(a, h) && inside(b, h))
}

/// How long until the download hours start again: `None` inside them. The start is `next_in_window`'s, so a clock
/// change (DST) moves it as it moves the night window.
#[must_use]
pub fn hours_wait(now: &ZonedDateTime, from_hour: u32, to_hour: u32) -> Option<std::time::Duration> {
    if in_hours(now, from_hour, to_hour) {
        return None;
    }
    let start = next_in_window(now, 0, from_hour, to_hour, true)?;
    std::time::Duration::try_from(start.timestamp().duration_since(now.timestamp())).ok()
}

/// Mezzotint's own slow-downs from `prefs.json` `sites.<site>.auto`; anything unreadable is none.
#[must_use]
pub fn load_own_pace(lib: &OpenLibrary) -> BTreeMap<String, AutoPace> {
    let raw = lib.read_own_json(PREFS, Value::Null).unwrap_or(Value::Null);
    let Some(Value::Object(sites)) = raw.get("sites") else {
        return BTreeMap::new();
    };
    sites
        .iter()
        .filter_map(|(site, v)| {
            let auto = AutoPace::lenient(v.get("auto")?);
            (!auto.is_empty()).then(|| (site.clone(), auto))
        })
        .collect()
}

/// Saves one site's own slow-down in `prefs.json` `sites.<site>.auto`; `None` removes it, and the site when nothing
/// else is left. The site's other keys (its assigned definition) stay.
pub fn save_own_pace(lib: &OpenLibrary, site: &str, auto: Option<&AutoPace>) -> Result<(), LibraryError> {
    let auto = auto.map(|a| serde_json::json!(a));
    lib.update_own_json(PREFS, |v| {
        let Some(root) = v.as_object_mut() else { return };
        let sites = root.entry("sites").or_insert_with(|| serde_json::json!({}));
        if !sites.is_object() {
            *sites = serde_json::json!({});
        }
        let Some(sites) = sites.as_object_mut() else { return };
        let entry = sites.entry(site).or_insert_with(|| serde_json::json!({}));
        if !entry.is_object() {
            *entry = serde_json::json!({});
        }
        let Some(entry) = entry.as_object_mut() else { return };
        if let Some(a) = auto {
            entry.insert("auto".into(), a);
        } else {
            entry.shift_remove("auto");
            if entry.is_empty() {
                sites.shift_remove(site);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{civil, tz};
    use proptest::prelude::*;

    fn settings(page: u64, image: u64, sites: &[(&str, SitePace)]) -> DownloadSettings {
        DownloadSettings {
            page_delay_ms: page,
            image_delay_ms: image,
            galleries_at_once: 3,
            galleries_per_site: 1,
            min_free_mb: 1024,
            convert_to_webp: false,
            strip_exif: false,
            auto_retry: AutoRetry::default(),
            sites: sites.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect(),
            skip_similar: 0,
            confirm_pictures: 500,
            confirm_mb: 1024,
            max_video_mb: 2048,
            auto_slow_down: true,
            skip_words: Vec::new(),
            only_words: Vec::new(),
        }
    }

    fn auto(page: Option<u64>, image: Option<u64>, conc: Option<usize>) -> AutoPace {
        AutoPace {
            page_delay_ms: page,
            image_delay_ms: image,
            image_concurrency: conc,
        }
    }

    #[test]
    fn hints_only_slow_down() {
        let none = BTreeMap::new();
        let slow = SitePace {
            page_delay_ms: Some(2000),
            image_concurrency: Some(1),
            ..SitePace::default()
        };
        let s = settings(500, 0, &[]);
        let p = Pace {
            settings: &s,
            own: &none,
            hints: Some(&slow),
        };
        let gap = p.gap_for("a.com", Kind::Page);
        assert_eq!(gap, 2000);
        assert!(jitter(gap, 0.0) >= 1500, "the shortest jittered gap");
        assert_eq!(p.pictures_at_once("a.com"), 1);
        // a hint faster than the settings changes nothing
        let fast = SitePace {
            page_delay_ms: Some(100),
            image_concurrency: Some(4),
            ..SitePace::default()
        };
        let s = settings(1000, 0, &[]);
        let p = Pace {
            settings: &s,
            own: &none,
            hints: Some(&fast),
        };
        assert_eq!(p.gap_for("a.com", Kind::Page), 1000);
        assert_eq!(p.pictures_at_once("a.com"), 4);
    }

    #[test]
    fn gap_is_slowest() {
        let theirs = SitePace {
            page_delay_ms: Some(2000),
            image_concurrency: Some(3),
            auto: Some(auto(Some(4000), Some(700), Some(2))),
            ..SitePace::default()
        };
        let s = settings(1000, 100, &[("a.com", theirs)]);
        let own = BTreeMap::from([("a.com".to_string(), auto(Some(3000), Some(900), Some(1)))]);
        let p = Pace {
            settings: &s,
            own: &own,
            hints: None,
        };
        assert_eq!(
            p.gap_for("a.com", Kind::Page),
            4000,
            "the settings' auto beats ours and the site's"
        );
        assert_eq!(
            p.gap_for("a.com", Kind::Image),
            900,
            "ours beats the settings' and the global"
        );
        assert_eq!(p.pictures_at_once("a.com"), 1);
        assert_eq!(p.gap_for("b.com", Kind::Page), 1000, "other sites: the global pace");
        assert_eq!(p.gap_for("b.com", Kind::Image), 100);
        assert_eq!(p.pictures_at_once("b.com"), 4);
        let none = BTreeMap::new();
        let p = Pace {
            settings: &s,
            own: &none,
            hints: None,
        };
        assert_eq!(
            p.pictures_at_once("a.com"),
            2,
            "the settings' auto, then the site's (3), then 4"
        );
        let yours_only = settings(
            1000,
            100,
            &[(
                "c.com",
                SitePace {
                    image_delay_ms: Some(5000),
                    ..SitePace::default()
                },
            )],
        );
        let p = Pace {
            settings: &yours_only,
            own: &none,
            hints: None,
        };
        assert_eq!(
            p.gap_for("c.com", Kind::Image),
            5000,
            "the site's own pace replaces the global one"
        );
    }

    /// Raising a gap after a check and easing it after clean pages, step by step, with the settings in memory.
    #[test]
    #[allow(clippy::too_many_lines, clippy::many_single_char_names)]
    fn raise_and_ease_step_by_step() {
        let mut s = settings(0, 0, &[]);
        let mut own = BTreeMap::new();
        for want in [500, 1000, 2000] {
            let (a, gap) = raise_gap(
                &Pace {
                    settings: &s,
                    own: &own,
                    hints: None,
                },
                "a.com",
                Kind::Page,
            );
            assert_eq!(gap, want);
            own.insert("a.com".into(), a);
        }
        let p = Pace {
            settings: &s,
            own: &own,
            hints: None,
        };
        assert_eq!(p.gap_for("a.com", Kind::Image), 0, "pictures keep their gap");
        assert_eq!(
            p.pictures_at_once("a.com"),
            4,
            "a page check leaves pictures at full speed"
        );
        s.sites.insert(
            "a.com".into(),
            SitePace {
                page_delay_ms: Some(25_000),
                ..SitePace::default()
            },
        );
        let p = Pace {
            settings: &s,
            own: &own,
            hints: None,
        };
        assert_eq!(raise_gap(&p, "a.com", Kind::Page).1, 30_000);
        let (a, gap) = raise_gap(&p, "a.com", Kind::Image);
        assert_eq!(gap, 500);
        assert_eq!(a.image_concurrency, Some(1));
        own.insert("a.com".into(), a);
        assert_eq!(
            Pace {
                settings: &s,
                own: &own,
                hints: None
            }
            .pictures_at_once("a.com"),
            1
        );

        // yours already past the cap: never lowered
        let s2 = settings(60_000, 0, &[]);
        let none = BTreeMap::new();
        assert_eq!(
            raise_gap(
                &Pace {
                    settings: &s2,
                    own: &none,
                    hints: None
                },
                "x.com",
                Kind::Page
            )
            .1,
            60_000
        );

        // the real defaults: pages 1000 -> 2000 -> 4000 ... stays at 30000; pictures 100 -> 600 (+500 wins)
        let s3 = settings(1000, 100, &[]);
        let mut own = BTreeMap::new();
        let mut gaps = vec![];
        for _ in 0..7 {
            let (a, g) = raise_gap(
                &Pace {
                    settings: &s3,
                    own: &own,
                    hints: None,
                },
                "d.com",
                Kind::Page,
            );
            gaps.push(g);
            own.insert("d.com".into(), a);
        }
        assert_eq!(gaps, [2000, 4000, 8000, 16_000, 30_000, 30_000, 30_000]);
        let (a, g) = raise_gap(
            &Pace {
                settings: &s3,
                own: &BTreeMap::new(),
                hints: None,
            },
            "e.com",
            Kind::Image,
        );
        assert_eq!((g, a.image_concurrency), (600, Some(1)));

        // easing: half the extra comes off, under 100 ms all of it, one more picture at once until yours
        let own = BTreeMap::from([("e.com".to_string(), auto(None, Some(1100), Some(1)))]);
        let (left, e) = ease_pace(
            &Pace {
                settings: &s3,
                own: &own,
                hints: None,
            },
            "e.com",
        )
        .unwrap();
        assert_eq!(left, Some(auto(None, Some(600), Some(2))));
        assert_eq!((e.image_delay_ms, e.image_concurrency, e.done), (600, 2, false));
        let own = BTreeMap::from([("e.com".to_string(), left.unwrap())]);
        let (left, e) = ease_pace(
            &Pace {
                settings: &s3,
                own: &own,
                hints: None,
            },
            "e.com",
        )
        .unwrap();
        assert_eq!(left, Some(auto(None, Some(350), Some(3))));
        assert_eq!(e.image_delay_ms, 350);
        let own = BTreeMap::from([("e.com".to_string(), auto(None, Some(250), Some(3)))]);
        let (left, e) = ease_pace(
            &Pace {
                settings: &s3,
                own: &own,
                hints: None,
            },
            "e.com",
        )
        .unwrap();
        assert_eq!(left, None);
        assert_eq!(
            (e.image_delay_ms, e.image_concurrency, e.done),
            (100, 4, true),
            "all the way back"
        );
        assert!(
            ease_pace(
                &Pace {
                    settings: &s3,
                    own: &BTreeMap::new(),
                    hints: None
                },
                "e.com"
            )
            .is_none()
        );
    }

    #[test]
    fn raise_gap_never_shrinks_on_overflow() {
        let s = settings(u64::MAX, u64::MAX, &[]);
        let own = BTreeMap::new();
        let p = Pace {
            settings: &s,
            own: &own,
            hints: None,
        };
        assert_eq!(raise_gap(&p, "a.com", Kind::Page).1, u64::MAX);
        assert_eq!(raise_gap(&p, "a.com", Kind::Image).1, u64::MAX);
    }

    #[test]
    fn next_retry_at_dst_gap() {
        // 02:00 on 2026-03-08 doesn't exist in New York (clocks jump to 03:00): the start moves forward, as setHours
        let ny = tz::db().get("America/New_York").unwrap();
        let after = civil::date(2026, 3, 7)
            .at(14, 0, 0, 0)
            .to_zoned_datetime(ny.clone())
            .unwrap();
        let r = AutoRetry {
            from: 2,
            ..AutoRetry::default()
        };
        let want = civil::date(2026, 3, 8).at(3, 0, 0, 0).to_zoned_datetime(ny).unwrap();
        assert_eq!(next_retry_at(&after, &r), Some(want));
    }

    #[test]
    fn next_retry_at_table() {
        let zone = |hours: i8| tz::TimeZone::fixed(tz::offset(hours));
        let in_zone = |z: &tz::TimeZone, day: i8, h: i8, m: i8| {
            civil::date(2026, 11, day)
                .at(h, m, 0, 0)
                .to_zoned_datetime(z.clone())
                .unwrap()
        };
        let tz = zone(2);
        let at = |day, h, m| in_zone(&tz, day, h, m);
        let night = AutoRetry::default();
        let wrap = AutoRetry {
            from: 22,
            to: 5,
            ..night
        };
        let go = |from: ZonedDateTime, r: &AutoRetry| next_retry_at(&from, r);
        assert_eq!(go(at(18, 2, 0), &night), Some(at(18, 3, 0)), "inside: an hour later");
        assert_eq!(
            go(at(18, 5, 30), &night),
            Some(at(19, 1, 0)),
            "06:30 is outside: tomorrow 01:00"
        );
        assert_eq!(
            go(at(18, 14, 0), &night),
            Some(at(19, 1, 0)),
            "afternoon: tonight at 01:00"
        );
        assert_eq!(
            go(at(18, 0, 30), &night),
            Some(at(18, 1, 30)),
            "an hour after 00:30 is inside"
        );
        assert_eq!(
            go(at(18, 23, 30), &night),
            Some(at(19, 1, 0)),
            "late evening: the start tomorrow"
        );
        assert_eq!(
            go(at(18, 23, 0), &wrap),
            Some(at(19, 0, 0)),
            "22-05 wraps: midnight is inside"
        );
        assert_eq!(go(at(18, 12, 0), &wrap), Some(at(18, 22, 0)));
        assert_eq!(
            go(
                at(18, 12, 0),
                &AutoRetry {
                    mode: RetryMode::Always,
                    ..night
                }
            ),
            Some(at(18, 13, 0))
        );
        assert_eq!(
            go(
                at(18, 12, 0),
                &AutoRetry {
                    mode: RetryMode::Off,
                    ..night
                }
            ),
            None
        );
        let quick = AutoRetry {
            mode: RetryMode::Always,
            every_min: 15,
            ..night
        };
        assert_eq!(go(at(18, 12, 0), &quick), Some(at(18, 12, 15)), "everyMin");
        // the window is in the clock of the zone it is asked in
        let west = zone(-5);
        assert_eq!(go(in_zone(&west, 18, 14, 0), &night), Some(in_zone(&west, 19, 1, 0)));
    }

    #[test]
    fn per_minute_gap_rounds_up() {
        assert_eq!(per_minute_gap(None), 0, "no limit, no floor");
        assert_eq!(per_minute_gap(Some(0)), 0, "a 0 never stalls a lane");
        assert_eq!(per_minute_gap(Some(1)), 60_000);
        assert_eq!(per_minute_gap(Some(60)), 1000);
        assert_eq!(per_minute_gap(Some(7)), 8572, "rounded up: never more than 7 a minute");
        assert_eq!(per_minute_gap(Some(6000)), 10);
    }

    #[test]
    fn lane_gap_only_slows() {
        // the floor wins over a faster pace, even on the shortest jitter draw
        assert_eq!(lane_gap(1000, 6000, 0.0), 6000);
        // a slower pace (a site's, Crawl-delay's) keeps its own jitter
        assert_eq!(lane_gap(10_000, 6000, 0.0), 7500);
        assert_eq!(lane_gap(10_000, 6000, 0.5), 10_000);
        // no floor: the pace as it was
        assert_eq!(lane_gap(1000, 0, 0.5), jitter(1000, 0.5));
    }

    proptest! {
        #[test]
        fn next_in_window_matches_retry(
            secs in 1_700_000_000i64..1_900_000_000,
            every in 0u32..3000,
            from in 0u32..24,
            to in 0u32..24,
            mode in 0u8..2,
            zone in 0usize..3,
        ) {
            let zones = ["UTC", "America/New_York", "Europe/Belgrade"];
            let tz = tz::db().get(zones[zone]).unwrap();
            let t = jiff::Timestamp::from_second(secs).unwrap().to_zoned_datetime(tz);
            let r = AutoRetry {
                mode: if mode == 0 { RetryMode::Night } else { RetryMode::Always },
                every_min: every,
                from,
                to,
                ..AutoRetry::default()
            };
            prop_assert_eq!(next_retry_at(&t, &r), next_in_window(&t, r.every_min, r.from, r.to, r.mode == RetryMode::Night));
        }

        #[test]
        fn jitter_bounds(ms in 0u64..10_000_000, r in 0.0f64..1.0) {
            let j = jitter(ms, r);
            prop_assert!(j * 4 + 4 >= ms * 3 && j * 4 <= ms * 5, "{j} for {ms}");
        }

        #[test]
        fn lane_gap_never_faster(pace in 0u64..1_000_000, n in 1u32..10_000, r in 0.0f64..1.0) {
            let floor = per_minute_gap(Some(n));
            let g = lane_gap(pace, floor, r);
            prop_assert!(g >= floor && g >= jitter(pace, r));
            // at most n requests in any minute: n gaps of at least `floor` span a minute or more
            prop_assert!(floor * u64::from(n) >= 60_000);
        }
    }
}
