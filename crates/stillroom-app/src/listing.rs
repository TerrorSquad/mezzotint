//! The galleries page's order and labels, as the library format's reference implementation has them, and the search
//! boxes' state. Pure but for `run_search`, so it's tested without a window.

use gpui_kit::{AppContext as _, AsyncApp, Context, WeakEntity};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use stillroom_core::gallery::GallerySummary;
pub use stillroom_core::gallery::size_label;
use stillroom_core::paths::LibraryError;
use stillroom_core::query::{ParseError, Query, parse};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GallerySort {
    #[default]
    Newest,
    Largest,
    Count,
    Name,
}

impl GallerySort {
    pub const ALL: [GallerySort; 4] = [Self::Newest, Self::Largest, Self::Count, Self::Name];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Newest => "Newest",
            Self::Largest => "Largest",
            Self::Count => "Most pictures",
            Self::Name => "Name",
        }
    }

    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.label() == label)
    }
}

/// Indexes into `list` in the chosen order; ties keep the given order, as JS's stable `toSorted` does.
#[must_use]
pub fn sort_galleries(list: &[GallerySummary], sort: GallerySort) -> Vec<usize> {
    let mut order: Vec<usize> = (0..list.len()).collect();
    match sort {
        // `galleries()` already lists the most recently downloaded first
        GallerySort::Newest => {}
        GallerySort::Largest => order.sort_by(|&a, &b| list[b].bytes.cmp(&list[a].bytes)),
        GallerySort::Count => order.sort_by(|&a, &b| list[b].count.cmp(&list[a].count)),
        // The library format's reference implementation uses localeCompare (ICU). Lowercase comparison agrees on
        // plain ASCII titles; accents, punctuation and titles differing only in case may order differently, a
        // difference we accept over shipping ICU.
        GallerySort::Name => order.sort_by_cached_key(|&i| (list[i].title.to_lowercase(), list[i].title.clone())),
    }
    order
}

/// How long a search box waits for typing to pause before it asks the index.
pub const SEARCH_PAUSE: Duration = Duration::from_millis(150);

/// A grid's search box: its text, the query it parses to (the last good one while the text doesn't parse), the parse
/// error, and the generation of the newest query asked for: an answer for an older one is dropped.
#[derive(Debug, Default)]
pub struct SearchState {
    pub text: String,
    pub query: Query,
    pub error: Option<ParseError>,
    generation: u64,
    /// Queries that ran (passed their pause and asked the index).
    #[cfg(feature = "test-support")]
    pub runs: u64,
    /// A test hook: the next query to run waits this long on its background thread before it answers.
    #[cfg(feature = "test-support")]
    pub delay_next: Option<Duration>,
}

impl SearchState {
    /// New text, parsed at once. The generation to run when it reads as another query; none while it doesn't parse
    /// (the last good query and its result stay) or reads as the same query.
    pub fn edit(&mut self, text: &str) -> Option<u64> {
        text.clone_into(&mut self.text);
        match parse(text) {
            Ok(q) => {
                self.error = None;
                if q == self.query {
                    return None;
                }
                self.query = q;
                Some(self.bump())
            }
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    /// A new generation for the current query (the list was read again): answers for older ones are dropped.
    pub fn bump(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    #[must_use]
    pub fn current(&self, generation: u64) -> bool {
        generation == self.generation
    }

    /// The error line under the box: the term that is wrong, as typed, and what is wrong with it
    /// (`query::error_message`), so the owner finds it without counting characters.
    #[must_use]
    pub fn error_line(&self) -> Option<String> {
        let e = self.error.as_ref()?;
        Some(stillroom_core::query::error_message(&self.text, e))
    }
}

/// Runs a grid's query on a background thread, after `SEARCH_PAUSE` when `pause` is set; `land` gets the answer only
/// while `generation` is still the newest. `query` reads the clock itself, once.
// without the test hooks the closure below holds only a constant, which clippy would make eager
#[cfg_attr(not(feature = "test-support"), allow(clippy::unnecessary_lazy_evaluations))]
pub fn run_search<V: 'static, T: Send + 'static>(
    cx: &mut Context<V>,
    generation: u64,
    pause: bool,
    state: fn(&mut V) -> &mut SearchState,
    query: impl FnOnce(&jiff::ZonedDateTime) -> Result<T, LibraryError> + Send + 'static,
    land: impl FnOnce(&mut V, Result<T, LibraryError>, &mut Context<V>) + 'static,
) {
    cx.spawn(async move |this: WeakEntity<V>, cx: &mut AsyncApp| {
        if pause {
            cx.background_executor().timer(SEARCH_PAUSE).await;
        }
        let start = this.update(cx, |v, _| {
            let s = state(v);
            s.current(generation).then(|| {
                #[cfg(feature = "test-support")]
                {
                    s.runs += 1;
                    s.delay_next.take()
                }
                #[cfg(not(feature = "test-support"))]
                None::<Duration>
            })
        });
        let Ok(Some(delay)) = start else { return };
        let executor = cx.background_executor().clone();
        let got = cx
            .background_spawn(async move {
                if let Some(d) = delay {
                    executor.timer(d).await;
                }
                query(&jiff::ZonedDateTime::now())
            })
            .await;
        let _ = this.update(cx, |v, cx| {
            if state(v).current(generation) {
                land(v, got, cx);
            }
        });
    })
    .detach();
}

/// Items per row in a grid `width` pixels wide: as many `item`-wide ones as fit, at least one.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // floored and clamped to at least 1
pub fn columns(width: f32, item: f32) -> usize {
    ((width / item).floor() as usize).max(1)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// (year, month, day) of a day count since 1970-01-01, the inverse of `days_from_civil`.
fn civil_from_days(z: i64) -> (i64, usize, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), usize::try_from(m).unwrap_or(1), d)
}

/// Seconds since the epoch of `YYYY-MM-DDTHH:MM:SS[.fff](Z|±HH:MM)`, what the reference implementation's
/// `toISOString` writes.
fn parse_rfc3339(text: &str) -> Option<i64> {
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = text.get(r)?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok())?
    };
    let bytes = text.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hour, minute, second) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut rest = &text[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &frac[digits..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ if rest.len() == 6 && rest.is_ascii() && rest.as_bytes()[3] == b':' => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let digits = |r: std::ops::Range<usize>| {
                let part = &rest[r];
                part.bytes()
                    .all(|b| b.is_ascii_digit())
                    .then(|| part.parse::<i64>().ok())?
            };
            sign * (digits(1..3)? * 3600 + digits(4..6)? * 60)
        }
        _ => return None,
    };
    Some(days_from_civil(year, month, day) * 86400 + hour * 3600 + minute * 60 + second - offset)
}

/// "just now", "5 min ago", "3 h ago", "yesterday", "4 days ago", then the date (in UTC: no time zone database).
/// A date that doesn't parse gives an empty string.
#[must_use]
pub fn relative_time(updated_at: &str, now: SystemTime) -> String {
    let Some(then) = parse_rfc3339(updated_at) else {
        return String::new();
    };
    let now = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    // a date a little ahead (another machine's clock) is still "just now"
    match now - then {
        ..60 => "just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s @ 3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "yesterday".into(),
        s @ 172_800..604_800 => format!("{} days ago", s / 86_400),
        _ => {
            let (y, m, d) = civil_from_days(then.div_euclid(86_400));
            format!("{} {d}, {y}", MONTHS[m - 1])
        }
    }
}

/// The UTC date a gallery was last downloaded, "Jan 3, 2026"; none when it has no date or one that doesn't parse.
#[must_use]
pub fn downloaded_on(g: &GallerySummary) -> Option<String> {
    let secs = parse_rfc3339(g.updated_at.as_deref()?)?;
    Some(date_label(secs * 1000))
}

pub use stillroom_core::text::plural;

/// A gallery card's one meta line: "60 pictures · 187.8 KB · Jan 3, 2026", the date left off when there is none.
#[must_use]
pub fn meta_line(g: &GallerySummary) -> String {
    let line = format!("{} · {}", plural(g.count, "picture", "pictures"), size_label(g.bytes));
    match downloaded_on(g) {
        Some(date) => format!("{line} · {date}"),
        None => line,
    }
}

/// The UTC date of a time in ms since the epoch, as `relative_time` writes old dates: "Nov 29, 2026".
#[must_use]
pub fn date_label(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    format!("{} {d}, {y}", MONTHS[m - 1])
}

/// Longer than any page address a gallery site gives; past it the text isn't opened.
const MAX_ADDRESS: usize = 8 * 1024;

/// `addr` when it parses as an http or https address, else None (javascript:, file:, data:, garbage). What a
/// browser is handed is the parsed form, so nothing unescaped reaches it.
#[must_use]
pub fn web_page(addr: &str) -> Option<String> {
    let addr = addr.trim();
    if addr.len() > MAX_ADDRESS {
        return None;
    }
    let url = url::Url::parse(addr).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.host().is_some()).then(|| url.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(s: &str) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(u64::try_from(parse_rfc3339(s).unwrap()).unwrap())
    }

    #[test]
    fn date_label_is_utc() {
        assert_eq!(date_label(0), "Jan 1, 1970");
        assert_eq!(
            date_label(parse_rfc3339("2026-11-29T23:59:59Z").unwrap() * 1000),
            "Nov 29, 2026"
        );
    }

    #[test]
    fn relative_time_labels() {
        let now = at("2026-11-29T12:00:00.000Z");
        let cases = [
            ("2026-11-29T11:59:30.000Z", "just now"),
            ("2026-11-29T12:00:20.000Z", "just now"),
            ("2026-11-29T11:55:00.000Z", "5 min ago"),
            ("2026-11-29T09:00:00.000Z", "3 h ago"),
            ("2026-11-28T10:00:00.000Z", "yesterday"),
            ("2026-11-25T12:00:00.000Z", "4 days ago"),
            ("2026-11-29T13:55:00+02:00", "5 min ago"),
            ("2026-11-29T11:55:00Z", "5 min ago"),
            ("2026-01-05T08:00:00.000Z", "Jan 5, 2026"),
            ("2024-02-29T08:00:00.000Z", "Feb 29, 2024"),
            ("1999-12-31T23:59:59.999Z", "Dec 31, 1999"),
        ];
        for (date, want) in cases {
            assert_eq!(relative_time(date, now), want, "{date}");
        }
        for bad in [
            "",
            "yesterday",
            "2026-11-29",
            "2026-13-01T00:00:00Z",
            "2026-11-29T12:00:00",
            "2026-11-29T1a:00:00Z",
        ] {
            assert_eq!(relative_time(bad, now), "", "{bad:?}");
        }
    }

    #[test]
    fn civil_round_trip() {
        for days in [-800_000, -1, 0, 1, 10_957, 20_000, 2_000_000] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, i64::try_from(m).unwrap(), d), days);
        }
    }

    #[test]
    fn size_labels() {
        assert_eq!(size_label(0), "0 B");
        assert_eq!(size_label(1023), "1023 B");
        assert_eq!(size_label(1024), "1.0 KB");
        assert_eq!(size_label(1536 * 1024), "1.5 MB");
        assert_eq!(size_label(5 * 1024 * 1024 * 1024 * 1024), "5120.0 GB");
    }

    #[test]
    fn columns_fit_items() {
        assert_eq!(columns(0.0, 260.0), 1);
        assert_eq!(columns(259.0, 260.0), 1);
        assert_eq!(columns(520.0, 260.0), 2);
        assert_eq!(columns(1300.0, 260.0), 5);
        assert_eq!(columns(f32::NAN, 260.0), 1);
        assert_eq!(columns(399.0, 200.0), 1);
        assert_eq!(columns(1000.0, 200.0), 5);
    }

    #[test]
    fn meta_line_cases() {
        let g = |count, bytes, updated_at: Option<&str>| GallerySummary {
            name: "a".into(),
            title: "A".into(),
            count,
            bytes,
            cover: None,
            updated_at: updated_at.map(Into::into),
            tags: Vec::new(),
            note: None,
            sources: Vec::new(),
        };
        let cases = [
            (
                g(60, 192_307, Some("2026-01-03T10:00:00.000Z")),
                "60 pictures · 187.8 KB · Jan 3, 2026",
            ),
            (g(60, 192_307, None), "60 pictures · 187.8 KB"),
            (g(0, 0, Some("not a date")), "0 pictures · 0 B"),
            // late in the day east of UTC is still the UTC date
            (
                g(1, 1024, Some("2026-01-04T01:00:00+02:00")),
                "1 picture · 1.0 KB · Jan 3, 2026",
            ),
        ];
        for (g, want) in cases {
            assert_eq!(meta_line(&g), want);
        }
        assert_eq!(
            downloaded_on(&g(1, 1, Some("2026-01-03T10:00:00Z"))).as_deref(),
            Some("Jan 3, 2026")
        );
    }

    #[test]
    fn sort_labels_round_trip() {
        for s in GallerySort::ALL {
            assert_eq!(GallerySort::from_label(s.label()), Some(s));
        }
    }

    #[test]
    fn web_page_only_http() {
        assert_eq!(
            web_page("https://example.org/g/1").as_deref(),
            Some("https://example.org/g/1")
        );
        assert_eq!(
            web_page(" http://example.org/a b ").as_deref(),
            Some("http://example.org/a%20b")
        );
        for bad in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<b>hi</b>",
            "ftp://example.org/x",
            "",
            "example.org/g/1",
            "https://",
        ] {
            assert_eq!(web_page(bad), None, "{bad}");
        }
        let long = format!("https://example.org/{}", "x".repeat(MAX_ADDRESS));
        assert_eq!(web_page(&long), None);
        assert_eq!(web_page(&"%%garbage%%".repeat(5000)), None);
    }
}
