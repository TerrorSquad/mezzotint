//! Subscriptions ("Watching"): a gallery, or a listing page of galleries, the owner asked Mezzotint to check on a
//! schedule. This file holds what is kept (`<data>/mezzotint/subscriptions.json`) and the pure scheduling maths; the
//! checks themselves are ordinary jobs and Find reads, started by the engine's one-minute ticker (`queue.rs`).
//!
//! Politeness: the shortest interval is 6 hours, every next check is jittered by ±10 % (the random number is passed
//! in), a check that fails doubles the wait up to 7 days, and after 5 failures in a row the subscription pauses
//! itself. A site that showed a bot check holds every subscription on it. A listing's check queues at most `PER_CHECK`
//! new galleries; the rest wait in its `held` (ADR 0041).

use super::job::{Job, JobStatus};
use super::queue::WatchAction;
use super::settings::AutoRetry;
use crate::key::{Key, hex};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::list_pages::list_page_of;
use crate::ports::port_util::site_of;
use jiff::{ToSpan, ZonedDateTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::collections::HashSet;

/// The shortest interval, in hours.
pub const MIN_HOURS: u32 = 6;
/// The intervals the owner can pick, in hours.
pub const CHOICES_HOURS: [u32; 5] = [6, 12, 24, 72, 168];
/// Failed checks in a row before a subscription pauses itself.
pub const SELF_PAUSE_AFTER: u32 = 5;
/// The longest wait between checks, before jitter (7 days).
const MAX_HOURS: u32 = 168;
/// The file in Mezzotint's own folder.
pub const FILE: &str = "subscriptions.json";
/// The most new galleries one listing check queues (ADR 0041): a folder that suddenly lists hundreds doesn't fill the
/// download list at once; the rest wait in `held`.
pub const PER_CHECK: usize = 20;

/// What a subscription watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatchKind {
    /// Any address `Downloads::add` takes: its new pictures land in the gallery it already fills.
    Gallery,
    /// A favourites folder or organizer (`list_page_of`): its new galleries become new downloads.
    Listing,
}

/// One subscription. Times are ISO strings (UTC, as job files keep them).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub id: String,
    pub url: String,
    pub kind: WatchKind,
    pub every_hours: u32,
    pub night_only: bool,
    pub paused: bool,
    #[serde(default)]
    pub paused_why: Option<String>,
    #[serde(default)]
    pub last_checked: Option<String>,
    /// New pictures (a gallery) or galleries queued (a listing) the last check found.
    #[serde(default)]
    pub last_new: Option<u32>,
    #[serde(default)]
    pub next_at: Option<String>,
    /// Failed checks in a row.
    #[serde(default)]
    pub fails: u32,
    /// The site that showed a bot check to this subscription's listing read: every subscription on it waits until
    /// the owner gets past the check (a Find read of the address that ends without one, or Resume / Check now).
    #[serde(default)]
    pub bot_check: Option<String>,
    /// The number of the Find read that met the check (`read_number`): only a read started after it that ends
    /// cleanly counts as got past. A view's `seq` won't do, as a later refresh bumps an old read's views too.
    #[serde(default)]
    pub bot_check_seq: u64,
    /// A listing's galleries seen by its checks, the first clean one being the baseline (none of those is queued):
    /// only galleries that appear after it are new. `None` until that first clean check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Vec<String>>,
    /// The site definition whose `[listing]` read the listing when it was watched: with it off or gone, a check
    /// fails rather than reading the page another way (its `seen` came from that definition's links).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// Galleries a listing check found beyond `PER_CHECK`, queued first by the next checks or **Fetch the rest**.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<String>,
    pub created_at: String,
}

/// A subscription's id, as `job_id` names jobs: with a key the keyed name of the address (so the file doesn't say
/// what is watched by its ids), else 12 hex of its sha1.
#[must_use]
pub fn watch_id(url: &str, key: Option<&Key>) -> String {
    match key {
        Some(k) => k.name_hmac(url.as_bytes()),
        None => hex(&Sha1::digest(url.as_bytes()))[..12].to_string(),
    }
}

/// An interval the owner asked for, as one of the fixed choices: the smallest at least as long.
#[must_use]
pub fn snap_hours(h: u32) -> u32 {
    CHOICES_HOURS.into_iter().find(|&c| c >= h).unwrap_or(MAX_HOURS)
}

/// `subscriptions.json`: the subscriptions, and how many entries were skipped as unreadable. A file that is missing
/// or isn't JSON is none; a sealed file that won't open is an error.
pub fn load(lib: &OpenLibrary) -> Result<(Vec<Subscription>, usize), LibraryError> {
    let raw: Value = lib.read_own_json(FILE, Value::Null)?;
    let mut skipped = 0;
    let mut out = Vec::new();
    for v in raw.as_array().into_iter().flatten() {
        match serde_json::from_value::<Subscription>(v.clone()) {
            Ok(mut s) => {
                // a hand-edited interval is still one of the choices, never under the floor
                s.every_hours = snap_hours(s.every_hours);
                out.push(s);
            }
            Err(_) => skipped += 1,
        }
    }
    Ok((out, skipped))
}

/// Writes `subscriptions.json`, atomically, sealed with a key.
pub fn save(lib: &OpenLibrary, subs: &[Subscription]) -> Result<(), LibraryError> {
    lib.save_own_json(FILE, &subs)
}

/// What a listing check tries to queue, in order: the galleries held back by earlier checks first, then the ones
/// this check found, each once.
#[must_use]
pub fn candidates(held: &[String], fresh: Vec<String>) -> Vec<String> {
    let mut had = HashSet::new();
    held.iter()
        .cloned()
        .chain(fresh)
        .filter(|u| had.insert(u.clone()))
        .collect()
}

/// A subscription's `held` after a round of queueing: what it holds now (a check or a Fetch the rest meanwhile may
/// have changed it), then the round's `fresh` galleries not in the `held` it started from (`had`), less everything it
/// tried (`done`), each once. An untried gallery of `had` that still waits is in `now`; one gone from `now` was
/// queued meanwhile and isn't put back.
#[must_use]
pub fn held_after<S: std::hash::BuildHasher>(
    now: &[String],
    had: &[String],
    fresh: Vec<String>,
    done: &HashSet<String, S>,
) -> Vec<String> {
    let fresh = fresh.into_iter().filter(|u| !had.contains(u)).collect();
    candidates(now, fresh)
        .into_iter()
        .filter(|u| !done.contains(u))
        .collect()
}

/// When to check next after `after`: the interval (at least `MIN_HOURS`) doubled per failure in a row (up to 5),
/// capped at 7 days, then jittered ×0.9 to ×1.1 by `r` in `[0, 1)`. With `night_only`, moved into the owner's night
/// window (`AutoRetry::from`/`to`).
#[must_use]
pub fn next_check(after: &ZonedDateTime, s: &Subscription, window: &AutoRetry, r: f64) -> ZonedDateTime {
    // clamped before the shift: a huge interval shifted left would lose its bits (down to 0 h)
    let hours = (s.every_hours.clamp(MIN_HOURS, MAX_HOURS) << s.fails.min(5)).min(MAX_HOURS);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let minutes = (f64::from(hours * 60) * (0.9 + 0.2 * r.clamp(0.0, 1.0))).round() as u32;
    let plain = || {
        after
            .checked_add(i64::from(minutes).minutes())
            .unwrap_or_else(|_| after.clone())
    };
    if s.night_only {
        super::pace::next_in_window(after, minutes, window.from, window.to, true).unwrap_or_else(plain)
    } else {
        plain()
    }
}

/// `next_check` from the last check (or `now` if there was none), for a changed interval or night setting, and for
/// subscriptions loaded at start. A time already past is now, or with `night_only` the window's next opening
/// (tonight), so a check missed while the app was closed never runs by day.
#[must_use]
pub fn reschedule(now: &ZonedDateTime, s: &Subscription, window: &AutoRetry, r: f64) -> ZonedDateTime {
    let last = s
        .last_checked
        .as_deref()
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map_or_else(|| now.clone(), |t| t.to_zoned_datetime(now.time_zone().clone()));
    let t = next_check(&last, s, window, r);
    if t >= *now {
        t
    } else if s.night_only {
        super::pace::next_in_window(now, 0, window.from, window.to, true).unwrap_or_else(|| now.clone())
    } else {
        now.clone()
    }
}

/// An overdue night-only subscription at start waits for the window; the rest keep their `next_at`.
pub fn at_start(now: &ZonedDateTime, subs: &mut [Subscription], window: &AutoRetry) {
    for s in subs.iter_mut().filter(|s| s.night_only) {
        let overdue = s
            .next_at
            .as_deref()
            .and_then(|t| t.parse::<jiff::Timestamp>().ok())
            .is_none_or(|t| t < now.timestamp());
        if overdue {
            let at = super::pace::next_in_window(now, 0, window.from, window.to, true).unwrap_or_else(|| now.clone());
            s.next_at = Some(super::job::iso(at.timestamp()));
        }
    }
}

/// A night-only check cut off by a lock or a quit, out of the night window at start: put back, not run by day. Its
/// job is stopped and no longer the check; the subscription's next check (tonight, `at_start`) picks it up again.
pub fn hold_night_checks(now: &ZonedDateTime, subs: &[Subscription], jobs: &mut [Job], window: &AutoRetry) {
    let inside = super::pace::next_in_window(now, 0, window.from, window.to, true).is_some_and(|t| t == *now);
    if inside {
        return;
    }
    let night: HashSet<&str> = subs.iter().filter(|s| s.night_only).map(|s| s.id.as_str()).collect();
    for j in jobs
        .iter_mut()
        .filter(|j| j.status == JobStatus::Queued && j.watch.as_deref().is_some_and(|w| night.contains(w)))
    {
        j.status = JobStatus::Stopped;
        j.watch = None;
        j.fresh = false;
    }
}

/// An owner's change to subscription `i`, minus the schedule (the engine works out `next_at` after it): the one rule
/// both the engine and the Watching section's at-once copy follow.
pub fn apply(subs: &mut Vec<Subscription>, i: usize, a: WatchAction) {
    let s = &mut subs[i];
    match a {
        WatchAction::Pause => s.paused = true,
        // the owner's say-so: a bot check recorded on it is taken as got past
        WatchAction::Resume => {
            s.paused = false;
            s.paused_why = None;
            s.fails = 0;
            s.bot_check = None;
        }
        WatchAction::CheckNow => s.bot_check = None,
        WatchAction::Every(h) => s.every_hours = snap_hours(h),
        WatchAction::NightOnly(on) => s.night_only = on,
        // the engine queues them; the copy on screen shows the note gone at once
        WatchAction::FetchRest => s.held.clear(),
        WatchAction::Remove => {
            subs.remove(i);
        }
    }
}

/// The subscription to check now, if any: the earliest unpaused one whose `next_at` has come, whose site isn't held
/// by a bot check (`held`, by site) and whose check isn't already under way (`running`, by id). One per tick.
#[must_use]
pub fn due<'a, S: std::hash::BuildHasher>(
    now: &jiff::Timestamp,
    subs: &'a [Subscription],
    held: &HashSet<String, S>,
    running: &HashSet<String, S>,
) -> Option<&'a Subscription> {
    subs.iter()
        .filter(|s| !s.paused && !running.contains(&s.id))
        .filter(|s| !held.contains(&site_of(&s.url).unwrap_or_default()))
        .filter_map(|s| Some((s.next_at.as_deref()?.parse::<jiff::Timestamp>().ok()?, s)))
        .filter(|(t, _)| t <= now)
        .min_by_key(|(t, _)| *t)
        .map(|(_, s)| s)
}

/// What an address can be watched as: a listing when `list_page_of` knows it or its site definition has
/// `[listing]` (`site_listing`), else a gallery if it could be downloaded; otherwise the same plain refusal `add`
/// gives.
pub fn kind_of(url: &str, site_listing: bool) -> Result<WatchKind, String> {
    if list_page_of(url).is_some() || (site_listing && super::queue::downloadable(url).is_ok()) {
        return Ok(WatchKind::Listing);
    }
    super::queue::downloadable(url)?;
    Ok(WatchKind::Gallery)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{civil, tz};

    fn sub(id: &str, url: &str) -> Subscription {
        Subscription {
            id: id.into(),
            url: url.into(),
            kind: WatchKind::Gallery,
            every_hours: 24,
            night_only: false,
            paused: false,
            paused_why: None,
            last_checked: None,
            last_new: None,
            next_at: None,
            fails: 0,
            bot_check: None,
            bot_check_seq: 0,
            seen: None,
            definition: None,
            held: Vec::new(),
            created_at: "2026-01-01T00:00:00.000Z".into(),
        }
    }

    fn at(day: i8, h: i8) -> ZonedDateTime {
        civil::date(2026, 11, day)
            .at(h, 0, 0, 0)
            .to_zoned_datetime(tz::TimeZone::UTC)
            .unwrap()
    }

    fn hours_after(from: &ZonedDateTime, to: &ZonedDateTime) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let s = (to.timestamp().as_second() - from.timestamp().as_second()) as f64;
        s / 3600.0
    }

    #[test]
    fn interval_floor_and_jitter() {
        let w = AutoRetry::default();
        let t = at(10, 12);
        let mut s = sub("a", "https://a.example/g");
        s.every_hours = 1;
        assert!(
            (hours_after(&t, &next_check(&t, &s, &w, 0.5)) - 6.0).abs() < 0.01,
            "1 h acts as 6"
        );
        assert!(
            (hours_after(&t, &next_check(&t, &s, &w, 0.0)) - 5.4).abs() < 0.01,
            "r = 0: 0.9x"
        );
        assert!(
            (hours_after(&t, &next_check(&t, &s, &w, 1.0)) - 6.6).abs() < 0.01,
            "r = 1: 1.1x"
        );
        s.fails = 3;
        assert!(
            (hours_after(&t, &next_check(&t, &s, &w, 0.5)) - 48.0).abs() < 0.01,
            "three fails: 8x"
        );
        s.every_hours = 24;
        assert!(
            (hours_after(&t, &next_check(&t, &s, &w, 0.5)) - 168.0).abs() < 0.01,
            "capped at 7 days"
        );
        s.fails = 40;
        s.every_hours = u32::MAX;
        assert!(
            (hours_after(&t, &next_check(&t, &s, &w, 0.5)) - 168.0).abs() < 0.01,
            "no overflow"
        );
        // a big interval is clamped before the doubling, never shifted to 0 h
        s.fails = 5;
        s.every_hours = 1 << 28;
        assert!((hours_after(&t, &next_check(&t, &s, &w, 0.5)) - 168.0).abs() < 0.01);
        assert_eq!(snap_hours(1), 6);
        assert_eq!(snap_hours(13), 24);
        assert_eq!(snap_hours(10_000), 168);
    }

    #[test]
    fn night_check_cut_off_waits_for_night() {
        let job = |id: &str, watch: &str| -> Job {
            serde_json::from_value(serde_json::json!({
                "id": id, "url": "https://a.example/g", "selector": "#gallery", "slideshowSelector": "#slideshow",
                "status": "queued", "error": null, "stated": null, "items": [], "createdAt": "t", "updatedAt": "t",
                "watch": watch, "fresh": true
            }))
            .unwrap()
        };
        let w = AutoRetry::default(); // 1 to 7
        let mut night = sub("n", "https://a.example/g");
        night.night_only = true;
        let subs = [night, sub("d", "https://b.example/g")];
        let mut jobs = [job("1", "n"), job("2", "d")];
        hold_night_checks(&at(10, 3), &subs, &mut jobs, &w);
        assert!(
            jobs.iter().all(|j| j.status == JobStatus::Queued),
            "inside the window: both run"
        );
        hold_night_checks(&at(10, 8), &subs, &mut jobs, &w);
        assert_eq!(
            (jobs[0].status, jobs[0].watch.as_deref(), jobs[0].fresh),
            (JobStatus::Stopped, None, false)
        );
        assert_eq!(
            (jobs[1].status, jobs[1].watch.as_deref()),
            (JobStatus::Queued, Some("d"))
        );
    }

    #[test]
    fn night_only_waits_for_window() {
        let w = AutoRetry::default(); // 1-6
        let mut s = sub("a", "https://a.example/g");
        s.every_hours = 6;
        s.night_only = true;
        // checked at 08:00: due at 14:00 (r = 0.5), which is outside: tonight at 01:00
        assert_eq!(next_check(&at(10, 8), &s, &w, 0.5), at(11, 1));
        // inside the window: as it falls
        assert_eq!(next_check(&at(10, 20), &s, &w, 0.5), at(11, 2));
        // across the DST change (02:00 on 2026-03-08 doesn't exist in New York): the start moves forward
        let ny = tz::db().get("America/New_York").unwrap();
        let after = civil::date(2026, 3, 7)
            .at(8, 0, 0, 0)
            .to_zoned_datetime(ny.clone())
            .unwrap();
        let w2 = AutoRetry {
            from: 2,
            ..AutoRetry::default()
        };
        let want = civil::date(2026, 3, 8).at(3, 0, 0, 0).to_zoned_datetime(ny).unwrap();
        assert_eq!(next_check(&after, &s, &w2, 0.5), want);
    }

    #[test]
    fn reschedule_and_start() {
        let w = AutoRetry::default(); // 1-6
        let now = at(10, 12);
        let mut s = sub("a", "https://a.example/g");
        s.last_checked = Some("2026-11-10T08:00:00.000Z".into());
        s.every_hours = 6;
        assert_eq!(reschedule(&now, &s, &w, 0.5), at(10, 14), "from the last check");
        s.every_hours = 72;
        assert_eq!(reschedule(&now, &s, &w, 0.5), at(13, 8));
        s.last_checked = Some("2026-11-01T08:00:00.000Z".into());
        assert_eq!(reschedule(&now, &s, &w, 0.5), now, "already past: now");
        s.night_only = true;
        assert_eq!(
            reschedule(&now, &s, &w, 0.5),
            at(11, 1),
            "already past, night only: tonight"
        );
        s.last_checked = None;
        s.every_hours = 6;
        s.night_only = false;
        assert_eq!(reschedule(&now, &s, &w, 0.5), at(10, 18), "never checked: from now");

        let mut night = sub("n", "https://n.example/g");
        night.night_only = true;
        night.next_at = Some("2026-11-09T02:00:00.000Z".into());
        let mut day = sub("d", "https://d.example/g");
        day.next_at = Some("2026-11-09T02:00:00.000Z".into());
        let mut later = sub("l", "https://l.example/g");
        later.night_only = true;
        later.next_at = Some("2026-11-12T03:00:00.000Z".into());
        let mut subs = vec![night, day, later];
        at_start(&now, &mut subs, &w);
        assert_eq!(
            subs[0].next_at.as_deref(),
            Some("2026-11-11T01:00:00.000Z"),
            "overdue night-only: tonight"
        );
        assert_eq!(
            subs[1].next_at.as_deref(),
            Some("2026-11-09T02:00:00.000Z"),
            "the rest as they were"
        );
        assert_eq!(subs[2].next_at.as_deref(), Some("2026-11-12T03:00:00.000Z"));
    }

    #[test]
    fn due_one_per_tick() {
        let now = at(10, 12).timestamp();
        let mut a = sub("a", "https://a.example/g/1");
        a.next_at = Some("2026-11-10T11:00:00.000Z".into());
        let mut b = sub("b", "https://b.example/g/1");
        b.next_at = Some("2026-11-10T09:00:00.000Z".into());
        let mut c = sub("c", "https://c.example/g/1");
        c.next_at = Some("2026-11-10T10:00:00.000Z".into());
        let mut later = sub("d", "https://d.example/g/1");
        later.next_at = Some("2026-11-10T13:00:00.000Z".into());
        let none = HashSet::new();
        let subs = vec![a.clone(), b.clone(), c.clone(), later];
        assert_eq!(
            due(&now, &subs, &none, &none).map(|s| s.id.as_str()),
            Some("b"),
            "the earliest"
        );
        let mut paused = subs.clone();
        paused[1].paused = true;
        assert_eq!(due(&now, &paused, &none, &none).map(|s| s.id.as_str()), Some("c"));
        let held = HashSet::from(["b.example".to_string(), "c.example".to_string()]);
        assert_eq!(
            due(&now, &subs, &held, &none).map(|s| s.id.as_str()),
            Some("a"),
            "held sites wait"
        );
        let running = HashSet::from(["a".to_string()]);
        assert_eq!(
            due(&now, &subs, &held, &running),
            None,
            "a check under way isn't started twice"
        );
        let mut never = sub("e", "https://e.example/g/1");
        never.next_at = None;
        assert_eq!(due(&now, &[never], &none, &none), None);
    }

    #[test]
    fn candidates_held_first_no_repeats() {
        let v = |xs: &[&str]| xs.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert_eq!(
            candidates(&v(&["a", "b"]), v(&["c", "a", "d", "c"])),
            v(&["a", "b", "c", "d"])
        );
        assert_eq!(candidates(&[], v(&["x", "x"])), v(&["x"]));
        assert_eq!(candidates(&v(&["h"]), Vec::new()), v(&["h"]));
        assert_eq!(candidates(&[], Vec::new()), Vec::<String>::new());
    }

    #[test]
    fn held_merged_meanwhile_survives() {
        let v = |xs: &[&str]| xs.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        let set = |xs: &[&str]| xs.iter().map(|x| (*x).to_string()).collect::<HashSet<_>>();
        // order A: a check started from held [a, b], found [c, d, e], queued a and c, and wrote back first
        let after_check = held_after(&v(&["a", "b"]), &v(&["a", "b"]), v(&["c", "d", "e"]), &set(&["a", "c"]));
        assert_eq!(after_check, v(&["b", "d", "e"]));
        // then a Fetch the rest that started from [a, b] and tried both writes back: the check's d and e survive
        assert_eq!(
            held_after(&after_check, &v(&["a", "b"]), Vec::new(), &set(&["a", "b"])),
            v(&["d", "e"])
        );
        // order B: the Fetch the rest writes back first (held empty), then the check: b, which the Fetch queued and
        // the check never tried, isn't put back; only its own untried fresh ones are held
        let after_fetch = held_after(&v(&["a", "b"]), &v(&["a", "b"]), Vec::new(), &set(&["a", "b"]));
        assert_eq!(after_fetch, Vec::<String>::new());
        assert_eq!(
            held_after(&after_fetch, &v(&["a", "b"]), v(&["c", "d", "e"]), &set(&["a", "c"])),
            v(&["d", "e"])
        );
        // a shutdown's refusal (tried, not done) stays
        assert_eq!(held_after(&v(&["h"]), &v(&["h"]), v(&["x"]), &set(&[])), v(&["h", "x"]));
    }

    #[test]
    fn apply_fetch_rest_clears() {
        let mut s = sub("a", "https://a.example/organizer/1/x");
        s.kind = WatchKind::Listing;
        s.held = vec!["https://a.example/gallery/2".into()];
        let mut subs = vec![s];
        apply(&mut subs, 0, WatchAction::FetchRest);
        assert_eq!(subs[0].held, Vec::<String>::new());
        assert_eq!(subs.len(), 1);
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("https://a.example/g/1", false), Ok(WatchKind::Gallery));
        assert_eq!(kind_of("https://a.example/g/1", true), Ok(WatchKind::Listing));
        assert_eq!(
            kind_of("https://a.example/organizer/10/name", false),
            Ok(WatchKind::Listing)
        );
        assert!(kind_of("ftp://a.example/x", false).is_err());
        assert!(kind_of("not an address", false).is_err());
    }
}
