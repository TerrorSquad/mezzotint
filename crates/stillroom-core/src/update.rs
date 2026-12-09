//! The update check (ADR 0026, the plan's decision 5): one pinned GET of the repository's latest release, read for
//! five fields and compared with this build's version. It only tells; installing is the owner's package manager's.
//!
//! The address, its host and the releases page a release must link to are consts, never a pref, so nothing that
//! writes `prefs.json` can point the check elsewhere. With `ENABLED` false, or in a test build without `TEST_URL`,
//! `check` asks nothing. When to check is pure maths here (`due`, `first_check_in`, `next_check_in`, the clock passed
//! in); the window keeps `lastChecked` in its `prefs.json` `updates` and runs the timer on the executor's clock.

use crate::download::Stop;
use crate::download::net::{Net, NetError};
use semver::Version;
use serde::Deserialize;
use std::cmp::Ordering;
use std::time::Duration;
use url::Url;

/// On since the repository went public; the check itself stays off until the owner turns on **Check for updates**.
/// A test build never asks the real GitHub (`endpoint`): a test reaches the check only through `TEST_URL`.
pub const ENABLED: bool = true;

/// The one address the check asks.
pub const LATEST_URL: &str = "https://api.github.com/repos/TerrorSquad/stillroom/releases/latest";
/// `LATEST_URL`'s host: no hop of the request may leave it.
pub const ALLOWED_HOST: &str = "api.github.com";
/// Where a release's `html_url` must point, else the answer is not offered.
pub const RELEASES_PAGE: &str = "https://github.com/TerrorSquad/stillroom/releases/";
/// The `Accept` header GitHub's REST API asks for.
pub const ACCEPT: &str = "application/vnd.github+json";
/// The most of the answer read; a longer one is refused.
pub const MAX_BYTES: usize = 256 << 10;

/// How long after the window opens the first check may run (owner answer 5).
pub const START_DELAY: Duration = Duration::from_secs(60);
/// The least time between two checks.
pub const EVERY: Duration = Duration::from_hours(24);

/// This build's version, the one a release must be newer than.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// The test seam: the address to ask in place of `LATEST_URL` (the fake site's), which also opens the check in a
/// build with `ENABLED` false. It exists only with `test-hooks`, which only dev-dependencies and stillroom-app's
/// `test-support` turn on (`update_url_knob_test_only`).
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub static TEST_URL: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// `ENABLED` is false: nothing was asked.
    #[error("Checking for updates isn't available in this build")]
    Off,
    #[error("{0}")]
    Net(String),
    #[error("the server answered {0}")]
    Status(u16),
    #[error("the answer was over {} KiB", MAX_BYTES >> 10)]
    TooLarge,
    /// Not JSON, or a field of the wrong type or missing.
    #[error("the answer couldn't be read")]
    BadAnswer,
    /// A tag that isn't a version.
    #[error("the release's tag isn't a version")]
    BadTag,
    /// A release linking anywhere but Stillroom's releases page.
    #[error("the release doesn't link to Stillroom's releases page")]
    OffRepo,
}

impl From<NetError> for UpdateError {
    fn from(e: NetError) -> Self {
        UpdateError::Net(e.to_string())
    }
}

/// A published release newer than this build, or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Available(Release),
    /// No newer release (a draft or pre-release counts as none).
    UpToDate,
}

/// The latest release, from its five fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    /// On `RELEASES_PAGE`; opened only by the owner's Release notes click.
    pub html_url: String,
    pub published_at: Option<String>,
}

/// The only fields read; serde skips the rest of GitHub's answer without keeping it.
#[derive(Deserialize)]
struct Raw {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
}

/// A tag as a version: one leading `v` stripped; `None` when it isn't semver.
#[must_use]
pub fn parse_tag(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()
}

/// Whether `candidate` is strictly newer than `current` by semver precedence (build metadata doesn't count).
#[must_use]
pub fn is_newer(candidate: &Version, current: &Version) -> bool {
    candidate.cmp_precedence(current) == Ordering::Greater
}

/// Whether `url` is a page under `RELEASES_PAGE`: https, github.com, no user-info, after the address is normalised
/// (so `..` can't climb out).
#[must_use]
pub fn on_releases_page(url: &str) -> bool {
    Url::parse(url).is_ok_and(|u| {
        u.username().is_empty()
            && u.password().is_none()
            && u.as_str().starts_with(RELEASES_PAGE)
            && u.as_str().len() > RELEASES_PAGE.len()
    })
}

/// The answer's release; `None` for a draft or a pre-release (by its flag or its tag), which are ignored.
pub fn parse_latest(body: &[u8]) -> Result<Option<Release>, UpdateError> {
    if body.len() > MAX_BYTES {
        return Err(UpdateError::TooLarge);
    }
    let raw: Raw = serde_json::from_slice(body).map_err(|_| UpdateError::BadAnswer)?;
    if raw.draft || raw.prerelease {
        return Ok(None);
    }
    let version = parse_tag(&raw.tag_name).ok_or(UpdateError::BadTag)?;
    if !version.pre.is_empty() {
        return Ok(None);
    }
    if !on_releases_page(&raw.html_url) {
        return Err(UpdateError::OffRepo);
    }
    Ok(Some(Release {
        version,
        tag: raw.tag_name,
        html_url: raw.html_url,
        published_at: raw.published_at,
    }))
}

/// The answer against `current`.
pub fn outcome(body: &[u8], current: &str) -> Result<Outcome, UpdateError> {
    let current = parse_tag(current).ok_or(UpdateError::BadTag)?;
    Ok(match parse_latest(body)? {
        Some(r) if is_newer(&r.version, &current) => Outcome::Available(r),
        _ => Outcome::UpToDate,
    })
}

#[allow(clippy::cast_possible_truncation)] // a day in ms
const EVERY_MS: u64 = EVERY.as_millis() as u64;

/// Whether a check may run at `now_ms`: never checked, the last over 24 h ago, or a last time in the future (the
/// clock went back: a stored time it can't trust shouldn't hold checks off for ever).
#[must_use]
pub fn due(last_checked_ms: Option<u64>, now_ms: u64) -> bool {
    match last_checked_ms {
        None => true,
        Some(last) => now_ms < last || now_ms - last >= EVERY_MS,
    }
}

/// How long from `now_ms` until a check is due (zero when it is).
#[must_use]
pub fn next_check_in(last_checked_ms: Option<u64>, now_ms: u64) -> Duration {
    match last_checked_ms {
        Some(last) if !due(Some(last), now_ms) => Duration::from_millis(last + EVERY_MS - now_ms),
        _ => Duration::ZERO,
    }
}

/// The first check after the window opens: `START_DELAY` at the soonest, later while the last is under 24 h old.
#[must_use]
pub fn first_check_in(last_checked_ms: Option<u64>, now_ms: u64) -> Duration {
    next_check_in(last_checked_ms, now_ms).max(START_DELAY)
}

/// The address to ask: the test seam's when a test set one, else `LATEST_URL` only once `ENABLED`.
#[must_use]
pub fn endpoint() -> Option<String> {
    #[cfg(feature = "test-hooks")]
    if let Some(u) = TEST_URL
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
    {
        return Some(u);
    }
    (ENABLED && !cfg!(feature = "test-hooks")).then(|| LATEST_URL.to_string())
}

/// One check: a GET of `endpoint()` on its own host (a redirect elsewhere isn't followed), https, no cookie, the
/// user agent and `Accept` only, at most `MAX_BYTES` read. Asks nothing while the check is off.
pub async fn check(net: &Net, stop: &Stop) -> Result<Outcome, UpdateError> {
    let Some(url) = endpoint() else {
        return Err(UpdateError::Off);
    };
    let (status, body, more) = net.pinned_host_get(&url, ACCEPT, stop, MAX_BYTES).await?;
    if status != 200 {
        return Err(UpdateError::Status(status));
    }
    if more {
        return Err(UpdateError::TooLarge);
    }
    outcome(&body, CURRENT)
}
