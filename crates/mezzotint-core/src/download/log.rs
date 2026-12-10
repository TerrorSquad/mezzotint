//! The log: what each download and Find read did, a step at a time (the page or picture asked for and its answer, the
//! waits, what was skipped and why, the check that stopped a read). Recorded through one function, `Stop::log`, on the
//! stop signal the work already carries: the engine gives a download's and a Find read's stop a `Recorder`, and every
//! other stop (a Test, a plugin's request, the update check) records nothing.
//!
//! A download keeps its last `PER_JOB` steps in its own job file (sealed with a key, as the job is); the session keeps
//! the last `SESSION` steps of everything in memory only, gone with the engine (a lock, a close, quit).
//!
//! A step holds only what the engine itself decides or measures: addresses without their query values (`redact`),
//! status codes, sizes, waits, and the engine's own words for a failure (what the Downloads screen shows already).
//! Never a header, a cookie, a page's text or anything a plugin returned (a download a site plugin reads logs one
//! `Plugin` step and nothing more). Nothing here derives `Debug`: a step never reaches a log through `{:?}`.

use super::sites::def::redact;
use crate::ports::port_util::site_of;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fmt::{self, Write as _};
use std::sync::{Arc, LazyLock};

/// Steps a download keeps in its job file: the oldest go.
pub const PER_JOB: usize = 500;
/// Steps the session keeps, across every download and read.
pub const SESSION: usize = 5000;

/// What made a request wait before it went.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Hold {
    /// The download hours.
    Hours,
    /// Pause everything.
    Paused,
}

/// One step. Addresses are kept without query values (`redact`).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "s", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Step {
    /// A download or a read started, on its own address.
    Began {
        url: String,
    },
    /// A page or a picture answered, after `waited_ms` for its turn (the site's pace, its lane).
    Asked {
        url: String,
        picture: bool,
        status: u16,
        waited_ms: u64,
    },
    Redirected {
        url: String,
        to: String,
    },
    /// A 429 or 503: the whole site waits this long (its Retry-After, or the engine's own back-off), then it's asked
    /// again.
    SlowedDown {
        url: String,
        status: u16,
        wait_ms: u64,
    },
    /// A picture's bytes, and how long the speed limit held them back.
    Received {
        url: String,
        bytes: u64,
        limited_ms: u64,
    },
    /// A picture under the smallest size kept.
    TooSmall {
        url: String,
        width: u32,
        height: u32,
    },
    /// Saved once and deleted since: the archive keeps it from being asked for again.
    InArchive {
        url: String,
    },
    /// Already in the library: this address in another gallery.
    InLibrary {
        url: String,
    },
    /// A near copy of a picture the library has at least as big (skipSimilar): fetched, compared, not kept.
    Similar {
        url: String,
    },
    /// A check (a captcha, a bot check, a login wall) stopped the read: the engine's words for what it found.
    Check {
        url: String,
        words: String,
    },
    /// robots.txt keeps scrapers from this page: not asked for.
    Robots {
        url: String,
    },
    /// On a private network: not asked for.
    PrivateNetwork {
        url: String,
    },
    /// The download hours or Pause everything held the next request this long.
    Held {
        why: Hold,
        ms: u64,
    },
    /// A picture didn't arrive, in the engine's words; `again`: it's tried again.
    Failed {
        url: String,
        why: String,
        again: bool,
    },
    /// The download or read ended; `why` when it failed.
    Ended {
        why: Option<String>,
    },
    /// A site plugin reads this download: its steps aren't logged (nothing a plugin returns is).
    Plugin,
}

/// What kind of line a step is, for its icon.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Page,
    Picture,
    Wait,
    Skip,
    Problem,
    Mark,
}

fn seconds(ms: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let s = ms as f64 / 1000.0;
    if s < 10.0 {
        format!("{s:.1} s")
    } else if s < 120.0 {
        format!("{s:.0} s")
    } else {
        format!("{:.0} min", s / 60.0)
    }
}

fn bytes(n: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let n = n as f64;
    if n < 1024.0 {
        format!("{n} bytes")
    } else if n < 1024.0 * 1024.0 {
        format!("{:.0} KB", n / 1024.0)
    } else {
        format!("{:.1} MB", n / (1024.0 * 1024.0))
    }
}

impl Step {
    /// The address it is about, as kept (no query values).
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        match self {
            Step::Began { url }
            | Step::Asked { url, .. }
            | Step::Redirected { url, .. }
            | Step::SlowedDown { url, .. }
            | Step::Received { url, .. }
            | Step::TooSmall { url, .. }
            | Step::InArchive { url }
            | Step::InLibrary { url }
            | Step::Similar { url }
            | Step::Check { url, .. }
            | Step::Robots { url }
            | Step::PrivateNetwork { url }
            | Step::Failed { url, .. } => Some(url),
            Step::Held { .. } | Step::Ended { .. } | Step::Plugin => None,
        }
    }

    /// Something went wrong (**Problems only**).
    #[must_use]
    pub fn problem(&self) -> bool {
        match self {
            Step::Asked { status, .. } => *status >= 400,
            Step::SlowedDown { .. }
            | Step::Check { .. }
            | Step::Robots { .. }
            | Step::PrivateNetwork { .. }
            | Step::Failed { .. } => true,
            Step::Ended { why } => why.is_some(),
            _ => false,
        }
    }

    #[must_use]
    pub fn sort(&self) -> Sort {
        if self.problem() {
            return Sort::Problem;
        }
        match self {
            Step::Asked { picture: false, .. } | Step::Redirected { .. } => Sort::Page,
            Step::Asked { picture: true, .. } | Step::Received { .. } => Sort::Picture,
            Step::Held { .. } => Sort::Wait,
            Step::TooSmall { .. } | Step::InArchive { .. } | Step::InLibrary { .. } | Step::Similar { .. } => {
                Sort::Skip
            }
            _ => Sort::Mark,
        }
    }

    /// The step in plain words, its own address left to the row. `open`: words that may name a site (a redirect's
    /// target, a check's or a failure's words) are shown; a hidden gallery's step says only what kind of thing
    /// happened.
    #[must_use]
    pub fn words(&self, open: bool) -> String {
        match self {
            Step::Began { .. } => "Started".into(),
            Step::Asked {
                picture,
                status,
                waited_ms,
                ..
            } => {
                let what = if *picture { "Picture" } else { "Page" };
                let mut s = format!("{what} answered {status}");
                if *waited_ms >= 100 {
                    let _ = write!(s, ", after waiting {} for its turn", seconds(*waited_ms));
                }
                s
            }
            Step::Redirected { to, .. } if open => format!("Sent on to {to}"),
            Step::Redirected { .. } => "Sent on to another address".into(),
            Step::SlowedDown { status, wait_ms, .. } => {
                format!(
                    "The site answered {status}: the site waits {} before the next try",
                    seconds(*wait_ms)
                )
            }
            Step::Received {
                bytes: n, limited_ms, ..
            } => {
                let mut s = format!("Received {}", bytes(*n));
                if *limited_ms >= 100 {
                    let _ = write!(s, ", the speed limit held it {}", seconds(*limited_ms));
                }
                s
            }
            Step::TooSmall { width, height, .. } => format!("Too small ({width} × {height}), not kept"),
            Step::InArchive { .. } => "Already in the download archive: not asked for again".into(),
            Step::InLibrary { .. } => "Already in the library: not asked for again".into(),
            Step::Similar { .. } => "Similar to a picture you have: not kept".into(),
            Step::Check { words, .. } if open => format!("Stopped by a check: {words}"),
            Step::Check { .. } => "Stopped by a check".into(),
            Step::Robots { .. } => "robots.txt asks scrapers to stay away: not asked for".into(),
            Step::PrivateNetwork { .. } => "On a private network: not asked for".into(),
            Step::Held { why, ms } => match why {
                Hold::Hours => format!("Waited {} for the download hours", seconds(*ms)),
                Hold::Paused => format!("Waited {} while everything was paused", seconds(*ms)),
            },
            Step::Failed { why, again, .. } => {
                let why = if open { why.as_str() } else { "Didn't arrive" };
                if *again {
                    format!("{why}; trying again")
                } else {
                    why.to_string()
                }
            }
            Step::Ended { why: None } => "Ended".into(),
            Step::Ended { why: Some(w) } if open => format!("Ended: {w}"),
            Step::Ended { why: Some(_) } => "Ended with a problem".into(),
            Step::Plugin => "Read by a site plugin: its steps aren't logged".into(),
        }
    }
}

/// A step and when (ms since 1970). `job` and `gallery` say whose it is in the session's memory; the job file knows.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub at: u64,
    pub step: Step,
    #[serde(skip)]
    pub job: Option<String>,
    #[serde(skip)]
    pub gallery: Option<String>,
}

/// Only how many: a job's `Debug` never prints a step's address.
impl fmt::Debug for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Line")
    }
}

/// Where a stop's steps go (`Stop::log`).
pub type Recorder = Arc<dyn Fn(Step) + Send + Sync>;

/// `push` at most `max`, the oldest going.
pub fn push(lines: &mut VecDeque<Line>, line: Line, max: usize) {
    lines.push_back(line);
    while lines.len() > max {
        lines.pop_front();
    }
}

/// An address as a step keeps it.
#[must_use]
pub fn kept(url: &str) -> String {
    redact(url)
}

/// A line the window may show: `hidden` when its gallery is out of sight (no address, no site's words).
#[derive(Clone, PartialEq)]
pub struct Row {
    pub at: u64,
    pub job: Option<String>,
    pub hidden: bool,
    pub step: Step,
}

impl Row {
    /// Its address, unless hidden.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        (!self.hidden).then(|| self.step.url()).flatten()
    }

    /// Its site (`site_of`), empty when hidden or about no address.
    #[must_use]
    pub fn site(&self) -> String {
        self.url().and_then(|u| site_of(u).ok()).unwrap_or_default()
    }
}

/// The lines the window may show, newest first, through the history's one filter: a line whose gallery is out of
/// sight now is hidden (no address, no site's words). `gallery_of` names a line's gallery (its job's, as known now).
pub fn rows<'a>(
    lib: &crate::library::OpenLibrary,
    lines: impl DoubleEndedIterator<Item = &'a Line>,
    gallery_of: impl Fn(&Line) -> Option<String>,
) -> Result<Vec<Row>, crate::paths::LibraryError> {
    let mut sight = super::history::Sight::new(lib)?;
    let mut rows = Vec::new();
    for l in lines.rev() {
        rows.push(Row {
            at: l.at,
            job: l.job.clone(),
            hidden: sight.hides(gallery_of(l).as_deref())?,
            step: l.step.clone(),
        });
    }
    Ok(rows)
}

static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-zA-Z][a-zA-Z0-9+.-]*://[^\s)\]]+").expect("valid"));

/// Addresses as placeholders, the same part the same name throughout one copy: each host `site-N`, each path part
/// `pN`, the query and the fragment left out.
#[derive(Default)]
struct Placeholders {
    sites: HashMap<String, String>,
    parts: HashMap<String, String>,
}

impl Placeholders {
    fn site(&mut self, host: &str) -> String {
        let key = site_of(&format!("https://{host}/")).unwrap_or_else(|_| host.to_lowercase());
        let n = self.sites.len() + 1;
        self.sites.entry(key).or_insert_with(|| format!("site-{n}")).clone()
    }

    fn address(&mut self, url: &str) -> String {
        let Ok(u) = url::Url::parse(url) else {
            return "an address".into();
        };
        let mut out = self.site(u.host_str().unwrap_or(""));
        for seg in u.path_segments().into_iter().flatten().filter(|s| !s.is_empty()) {
            let n = self.parts.len() + 1;
            let p = self
                .parts
                .entry(seg.to_string())
                .or_insert_with(|| format!("p{n}"))
                .clone();
            out.push('/');
            out.push_str(&p);
        }
        if u.query().is_some() {
            out.push_str("?…");
        }
        out
    }

    /// Words with every address in them a placeholder, then every host named bare (as a site's own words name it).
    fn text(&mut self, words: &str) -> String {
        let mut out = String::new();
        let mut last = 0;
        for m in ADDRESS.find_iter(words) {
            out.push_str(&words[last..m.start()]);
            out.push_str(&self.address(m.as_str()));
            last = m.end();
        }
        out.push_str(&words[last..]);
        out
    }

    /// Bare host names (`example.org showed a bot check`) the copy met in an address, as their placeholder.
    fn hosts(&self, text: &str, hosts: &[String]) -> String {
        let mut text = text.to_string();
        let mut hosts = hosts.to_vec();
        // the longest first, so `www.example.org` isn't left as `www.site-1`
        hosts.sort_by_key(|h| std::cmp::Reverse(h.len()));
        for h in hosts {
            let key = site_of(&format!("https://{h}/")).unwrap_or_else(|_| h.clone());
            let p = self.sites.get(&key).or_else(|| self.sites.get(&h));
            if let Some(p) = p {
                text = replace_ignoring_case(&text, &h, p);
            }
        }
        text
    }
}

fn replace_ignoring_case(text: &str, what: &str, with: &str) -> String {
    if what.is_empty() {
        return text.to_string();
    }
    let re = Regex::new(&format!("(?i){}", regex::escape(what))).expect("an escaped literal");
    re.replace_all(text, regex::NoExpand(with)).into_owned()
}

fn time(at: u64) -> String {
    i64::try_from(at)
        .ok()
        .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
        .map_or_else(String::new, |t| t.strftime("%Y-%m-%d %H:%M:%S UTC").to_string())
}

/// **Copy for a bug report**: the rows as text, every address a placeholder consistent within the copy, said at the
/// top. A hidden gallery's rows stay hidden.
#[must_use]
pub fn report(rows: &[Row]) -> String {
    let mut p = Placeholders::default();
    let mut hosts: Vec<String> = Vec::new();
    let mut lines = Vec::new();
    for r in rows {
        // every host this copy names, so the site's own name in words is replaced too
        for u in [
            r.step.url(),
            if let Step::Redirected { to, .. } = &r.step {
                Some(to.as_str())
            } else {
                None
            },
        ]
        .into_iter()
        .flatten()
        {
            if let Some(h) = url::Url::parse(u)
                .ok()
                .and_then(|u| u.host_str().map(str::to_lowercase))
            {
                // the host and its site: words may name either
                let site = site_of(&format!("https://{h}/")).unwrap_or_else(|_| h.clone());
                for name in [h, site] {
                    if !hosts.contains(&name) {
                        hosts.push(name);
                    }
                }
            }
        }
        let words = p.text(&r.step.words(!r.hidden));
        let address = if r.hidden {
            "Hidden gallery".to_string()
        } else {
            r.url().map_or_else(String::new, |u| p.address(u))
        };
        lines.push(if address.is_empty() {
            format!("{} {words}", time(r.at))
        } else {
            format!("{} {words} · {address}", time(r.at))
        });
    }
    let body: Vec<String> = lines.iter().map(|l| p.hosts(l, &hosts)).collect();
    format!(
        "Mezzotint log, {} lines, newest first. Every address is replaced: each site by site-N and each part of its \
         path by pN (the same part has the same name in this copy); query values are left out.\n\n{}\n",
        rows.len(),
        body.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::{Row, Step, report};

    fn row(step: Step) -> Row {
        Row {
            at: 1_765_000_000_000,
            job: None,
            hidden: false,
            step,
        }
    }

    #[test]
    fn report_keeps_no_part_of_an_address() {
        let rows = vec![
            row(Step::Began {
                url: "https://www.secret-host.example/gallery/sunset-pics?token=…".into(),
            }),
            row(Step::Redirected {
                url: "https://www.secret-host.example/gallery/sunset-pics".into(),
                to: "https://cdn.other-place.example/login/secretpath".into(),
            }),
            row(Step::Check {
                url: "https://www.secret-host.example/gallery/sunset-pics".into(),
                words: "secret-host.example showed a bot check at https://secret-host.example/check/abc".into(),
            }),
            row(Step::Ended {
                why: Some("www.secret-host.example showed a bot check".into()),
            }),
        ];
        let text = report(&rows);
        for part in [
            "secret-host",
            "example",
            "gallery",
            "sunset",
            "token",
            "other-place",
            "login",
            "secretpath",
            "check/abc",
            "abc",
        ] {
            assert!(!text.contains(part), "{part} survived in:\n{text}");
        }
        // the same site, the same name; the same part, the same name
        assert!(text.contains("site-1/p1/p2?…"), "{text}");
        assert!(text.contains("Sent on to site-2/"), "{text}");
        assert!(text.contains("site-1 showed a bot check"), "{text}");
        assert!(text.starts_with("Mezzotint log, 4 lines"));
    }

    #[test]
    fn hidden_rows_say_hidden_gallery() {
        let mut r = row(Step::Check {
            url: "https://a.example/g".into(),
            words: "a.example showed a check".into(),
        });
        r.hidden = true;
        let text = report(&[r]);
        assert!(text.contains("Stopped by a check · Hidden gallery"), "{text}");
        assert!(!text.contains("a.example"));
    }
}
