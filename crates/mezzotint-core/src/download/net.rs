//! The polite HTTP client: per-host lanes with jittered
//! gaps, robots.txt and its Crawl-delay for pages, Retry-After pushing a whole host back, the private-network guard
//! on every hop, thumbnail addresses never asked for, and two clocks (for the answer to start, then between bytes).
//! This is the only file that names `reqwest` (ADR 0004): everything else sees `Net`, `Response` and `NetError`.
// clippy.toml bans reqwest's client everywhere else.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

pub use super::UA;
use super::cookies::Jar;
use super::log::{Hold, Step, kept};
use super::pace::{LIMITS, Pace, hours_wait, lane_gap};
use super::settings::{AutoPace, DownloadSettings, SitePace};
use super::{Kind, Stop};
use crate::ports::http::{Robots, is_challenge, is_thumbnail_address, parse_robots, retry_after_ms, robots_allows};
use crate::ports::port_util::site_of;
use regex::Regex;
/// The headers of an answer, for code outside this file.
pub use reqwest::header::HeaderMap;
use reqwest::header::{HeaderName, HeaderValue, LOCATION, RETRY_AFTER, SET_COOKIE, USER_AGENT};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, OnceCell};
use url::{Host, Url};

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum NetError {
    /// The site or its robots.txt said no, or the address is on a private network; which of them, typed (site
    /// health's likely cause reads it, never the words).
    #[error("{0}")]
    Blocked(String, Refusal),
    /// A captcha, bot check or login wall: something a person could get past. `refused`: a plain 401/403.
    /// `sign_in`: what a sign-in gets past (a login redirect, a 401/403), not a captcha (the row's words, ADR 0040).
    #[error("{message}")]
    BotCheck {
        message: String,
        url: String,
        kind: Kind,
        refused: bool,
        sign_in: bool,
    },
    #[error("A thumbnail address, never asked for: {0}")]
    Thumbnail(String),
    /// `phase` is `"headers"` (no answer) or `"idle"` (the answer stopped coming).
    #[error("The operation was aborted due to timeout")]
    Timeout { phase: &'static str },
    #[error("More than {} redirects", LIMITS.max_redirects)]
    TooManyRedirects,
    #[error("{0}")]
    Network(String),
    /// A page answered with an error status (not a refusal or rate limiting, which are `Blocked` / `BotCheck`).
    #[error("HTTP {0}")]
    Status(u16),
    #[error("This operation was aborted")]
    Stopped,
    /// A page that must stay on its site (a site definition's) was sent to another one; the hop isn't followed.
    #[error("{0}")]
    OffSite(String),
    /// A plugin's `net.get` asked for (or was sent on to) a host the owner didn't grant it; not asked for.
    #[error("{0} isn't one of the sites this plugin may reach")]
    NotGranted(String),
}

/// What every hop of a request must keep to.
#[derive(Clone, Copy)]
enum Hops<'a> {
    Any,
    /// A site definition's page: no hop leaves this address' site.
    OnSite(&'a str),
    /// A plugin's `net.get`: every hop's host is one the owner granted, and the jar is never read nor written.
    Granted(&'a HostGrants),
    /// Pinned addresses (the update check, the demo pictures): every hop's host and port is one of these.
    Hosts(&'a [String]),
}

/// The most hosts a plugin's manifest may name in `net-hosts`.
pub const MAX_NET_HOSTS: usize = 16;
/// The most bytes of one answer a plugin's `net.get` reads (a definition Test's cap).
pub const MAX_PLUGIN_BODY: usize = 8 << 20;

/// Whether `pattern` may be a `net-hosts` entry: a registrable domain (`example.org`) or `*.` and one
/// (`*.example.org`), lower case. No IP literal, port, path, bare `*` or public suffix (`*.co.uk`): the public
/// suffix list `site_of` uses decides.
#[must_use]
pub fn net_host_ok(pattern: &str) -> bool {
    let domain = pattern.strip_prefix("*.").unwrap_or(pattern);
    !domain.is_empty()
        && domain
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        && crate::download::sites::psl::registrable(domain).as_deref() == Some(domain)
}

/// The hosts the owner granted one plugin (`netHosts` in `plugins.json`): `example.org` is that host only,
/// `*.example.org` any host under it (not `example.org` itself). Matching ignores case and a trailing dot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostGrants(Vec<String>);

impl HostGrants {
    #[must_use]
    pub fn new<S: Into<String>>(hosts: impl IntoIterator<Item = S>) -> HostGrants {
        HostGrants(hosts.into_iter().map(|h| h.into().to_ascii_lowercase()).collect())
    }

    #[must_use]
    pub fn hosts(&self) -> &[String] {
        &self.0
    }

    /// Whether a request to `host` (no port) is granted.
    #[must_use]
    pub fn allows(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.0.iter().any(|g| match g.strip_prefix("*.") {
            Some(d) => host
                .strip_suffix(d)
                .is_some_and(|rest| rest.len() > 1 && rest.ends_with('.')),
            None => *g == host,
        })
    }

    fn allows_url(&self, u: &Url) -> bool {
        matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| self.allows(h))
    }
}

/// A plugin's `net.get` answer: the final address, its status, its content type and its body (at most
/// `MAX_PLUGIN_BODY`). No headers: a plugin sees none, and none it could set was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginPage {
    pub url: String,
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// Why a plugin's `net.get` gave no page. Carries no address or header: a plugin learns only the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PluginNetError {
    /// A host (or a redirect's) the owner didn't grant, or not http(s).
    #[error("not a granted site")]
    Denied,
    /// A private network address, or robots.txt said no.
    #[error("refused")]
    Refused,
    #[error("the answer is too large")]
    TooLarge,
    #[error("the request timed out")]
    Timeout,
    /// Stopped: a lock, a cover, a Cancel, the call's deadline, or held by a pause past it.
    #[error("stopped")]
    Stopped,
    #[error("the request failed")]
    Failed,
}

/// A redirect hop of a definition's page that leaves the first address' site (`same_site`, the public suffix list):
/// not followed.
fn off_site(current: &str, first: &str) -> Option<NetError> {
    (!crate::download::sites::psl::same_site(current, first)).then(|| {
        NetError::OffSite(format!(
            "{} sent a page on to another site ({}), and a site definition only reads pages on the site itself",
            site_of(first).unwrap_or_default(),
            crate::download::sites::def::redact(current)
        ))
    })
}

/// Why `NetError::Blocked` said no.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Robots,
    RateLimit,
    /// A private network, or an insecure model address.
    Other,
}

// --- the private-network guard ---------------------------------------------------------------------

// What isn't the public internet: loopback, private LANs, link-local (cloud metadata at 169.254.169.254), carrier NAT,
// multicast and reserved ranges.
const PRIVATE_V4: [([u8; 4], u32); 10] = [
    ([0, 0, 0, 0], 8),
    ([10, 0, 0, 0], 8),
    ([100, 64, 0, 0], 10),
    ([127, 0, 0, 0], 8),
    ([169, 254, 0, 0], 16),
    ([172, 16, 0, 0], 12),
    ([192, 0, 0, 0], 24),
    ([192, 168, 0, 0], 16),
    ([198, 18, 0, 0], 15),
    ([224, 0, 0, 0], 3), // multicast, reserved, broadcast
];
const PRIVATE_V6: [(Ipv6Addr, u32); 6] = [
    (Ipv6Addr::UNSPECIFIED, 127), // unspecified and loopback
    (Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
    (Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0xfec0, 0, 0, 0, 0, 0, 0, 0), 10), // the old site-local, still routed inside some networks
    // Teredo tunnels to an IPv4 address hidden in the last bits: refused whole rather than unscrambled
    (Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8),
];

/// The IPv4 address an IPv6 one carries, where a router would reach it: mapped `::ffff:a.b.c.d`, NAT64
/// `64:ff9b::a.b.c.d`, the old IPv4-compatible `::a.b.c.d`, and 6to4 `2002:aabb:ccdd::/48`.
fn embedded_v4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    let n = u128::from(v6);
    #[allow(clippy::cast_possible_truncation)] // the shifts leave 32 bits
    let low = Ipv4Addr::from(n as u32);
    match v6.segments() {
        [0, 0, 0, 0, 0, 0xffff, _, _] | [0x64, 0xff9b, 0, 0, 0, 0, _, _] => Some(low),
        // `::` and `::1` are IPv6's own (unspecified, loopback), already on the private list
        [0, 0, 0, 0, 0, 0, _, _] if n > 1 => Some(low),
        #[allow(clippy::cast_possible_truncation)]
        [0x2002, ..] => Some(Ipv4Addr::from((n >> 80) as u32)),
        _ => None,
    }
}

/// Whether an address is on the public internet (outside `PRIVATE`). An IPv6 address that carries an
/// IPv4 one (mapped, NAT64, IPv4-compatible, 6to4) is judged by that IPv4 address, so `64:ff9b::7f00:1` can't
/// reach loopback through a NAT64 gateway.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => embedded_v4(v6).map_or(ip, IpAddr::V4),
        v4 @ IpAddr::V4(_) => v4,
    };
    match ip {
        IpAddr::V4(a) => {
            let n = u32::from(a);
            !PRIVATE_V4
                .iter()
                .any(|&(net, bits)| n >> (32 - bits) == u32::from(Ipv4Addr::from(net)) >> (32 - bits))
        }
        IpAddr::V6(a) => {
            let n = u128::from(a);
            !PRIVATE_V6
                .iter()
                .any(|&(net, bits)| n >> (128 - bits) == u128::from(net) >> (128 - bits))
        }
    }
}

fn allow_all(_: IpAddr) -> bool {
    true
}

/// The guard from the environment: every address with `MEZZOTINT_ALLOW_PRIVATE_NETWORK=1` (for a gallery
/// on the owner's LAN), else only public ones.
#[must_use]
pub fn allow_from_env(env: &impl Fn(&str) -> Option<String>) -> fn(IpAddr) -> bool {
    if env("MEZZOTINT_ALLOW_PRIVATE_NETWORK").as_deref() == Some("1") {
        allow_all
    } else {
        is_public
    }
}

fn private_network(host: &str) -> NetError {
    NetError::Blocked(
        format!("{host} is on a private network. Mezzotint only downloads from the public internet"),
        Refusal::Other,
    )
}

pub type Lookup = fn(String) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>>;

fn system_lookup(host: String) -> Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>> {
    Box::pin(async move { Ok(tokio::net::lookup_host((host.as_str(), 0)).await?.collect()) })
}

/// Name resolution that refuses a name when any of its addresses isn't allowed (`assertPublic`'s `every`). Doing
/// it here, where the connection gets its address, leaves no gap for a name that changes between a check and the
/// connection (DNS rebinding). IP-literal hosts never reach a resolver: `guarded` checks those.
#[derive(Clone)]
pub struct GuardedResolver {
    allow: fn(IpAddr) -> bool,
    lookup: Lookup,
}

impl GuardedResolver {
    #[must_use]
    pub fn new(allow: fn(IpAddr) -> bool) -> GuardedResolver {
        GuardedResolver::with_lookup(allow, system_lookup)
    }

    /// With another look-up, for tests.
    #[must_use]
    pub fn with_lookup(allow: fn(IpAddr) -> bool, lookup: Lookup) -> GuardedResolver {
        GuardedResolver { allow, lookup }
    }

    pub async fn resolve_host(&self, host: &str) -> Result<Vec<SocketAddr>, NetError> {
        let addrs = (self.lookup)(host.to_string())
            .await
            .map_err(|e| NetError::Network(e.to_string()))?;
        if addrs.iter().all(|a| (self.allow)(a.ip())) {
            Ok(addrs)
        } else {
            Err(private_network(host))
        }
    }
}

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let me = self.clone();
        Box::pin(async move {
            let addrs = me.resolve_host(name.as_str()).await?;
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

// --- configuration ---------------------------------------------------------------------------------

/// The two clocks (`limits.headersMs`, `limits.idleMs`); tests shorten them.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub headers: Duration,
    pub idle: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts {
            headers: Duration::from_secs(LIMITS.headers_secs),
            idle: Duration::from_secs(LIMITS.idle_secs),
        }
    }
}

/// What the client reads as it goes. It never opens the library: the engine hands it the jar and the paces it
/// keeps, so one open library (and its locks) serves the whole app.
pub struct NetConfig {
    /// `is_public`, or `allow_from_env`'s answer; tests let their own fake site through.
    pub allow: fn(IpAddr) -> bool,
    pub timeouts: Timeouts,
    /// The settings, read again by the engine at each job start; lanes see a new pace on their next request.
    pub settings: Arc<RwLock<DownloadSettings>>,
    /// Mezzotint's own slow-downs (`prefs.json`).
    pub own_pace: Arc<Mutex<BTreeMap<String, AutoPace>>>,
    pub jar: Arc<Jar>,
    /// A random number in `[0, 1)`, for the jitter.
    pub random: fn() -> f64,
}

// --- responses -------------------------------------------------------------------------------------

/// An answer whose body is read a chunk at a time under the idle clock. `url` is the final address after
/// redirects. Not `Debug`-printable beyond status and address: its headers may carry cookies.
pub struct Response {
    pub status: u16,
    pub url: String,
    pub headers: HeaderMap,
    body: reqwest::Response,
    idle: Duration,
    limit: Arc<RateLimit>,
    /// How long the speed limit has held this body back so far (the log's `Received`).
    pub limited: Duration,
}

/// The speed limit: one token bucket every lane's bodies draw from, so the whole engine reads no faster than the
/// rate however many requests run. 0 is no limit. It only ever waits after bytes came, so it can slow a download
/// but never let a request start sooner than its lane's pace.
#[derive(Default)]
pub struct RateLimit {
    rate: AtomicU64,
    /// When the bytes taken so far have been paid for.
    next: Mutex<Option<tokio::time::Instant>>,
    /// Wakes chunks waiting at the old rate when it changes.
    changed: tokio::sync::Notify,
}

impl RateLimit {
    /// Bytes per second, 0 for none; a chunk already waiting pays what is left at the new rate.
    pub fn set_rate(&self, bytes_per_sec: u64) {
        self.rate.store(bytes_per_sec, std::sync::atomic::Ordering::Relaxed);
        *lock(&self.next) = None;
        self.changed.notify_waiters();
    }

    /// What `set_rate` gave: bytes per second, 0 for none.
    #[must_use]
    pub fn rate(&self) -> u64 {
        self.rate.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Waits until `n` more bytes fit under the rate (none with no limit). A reader stopped mid-wait gives its
    /// wait back when no one reserved after it.
    pub async fn take(&self, n: usize, stop: &Stop) -> Result<(), NetError> {
        let mut n = n;
        loop {
            // made before the rate is read, so a change landing between the two still wakes it
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let rate = self.rate.load(std::sync::atomic::Ordering::Relaxed);
            if rate == 0 || n == 0 {
                return Ok(());
            }
            let (start, until) = {
                let mut next = lock(&self.next);
                let now = tokio::time::Instant::now();
                let start = next.filter(|t| *t > now).unwrap_or(now);
                #[allow(clippy::cast_precision_loss)]
                let end = start + Duration::from_secs_f64(n as f64 / rate as f64);
                *next = Some(end);
                (start, end)
            };
            tokio::select! {
                biased;
                () = stop.stopped() => {
                    // ponytail: only the last reservation is given back; one with readers queued behind it stays
                    // owed until they finish (slower, never faster)
                    let mut next = lock(&self.next);
                    if *next == Some(until) {
                        *next = Some(start);
                    }
                    return Err(NetError::Stopped);
                }
                () = tokio::time::sleep_until(until) => return Ok(()),
                () = &mut changed => {
                    // what is left of this chunk, in bytes at the old rate, paid again at the new one
                    let left = until.saturating_duration_since(tokio::time::Instant::now().max(start));
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
                    let bytes = (left.as_secs_f64() * rate as f64).ceil() as usize;
                    n = bytes.min(n);
                }
            }
        }
    }
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// The most of a page read: no gallery page comes near it, an endless one is cut off.
pub const MAX_PAGE_BYTES: usize = 20 << 20;

impl Response {
    /// The next piece of the body, `None` at its end (`timedFetch`'s body: the idle clock runs only while waiting
    /// for bytes, so a slow big picture takes as long as it takes while bytes keep coming).
    pub async fn chunk(&mut self, stop: &Stop) -> Result<Option<bytes::Bytes>, NetError> {
        tokio::select! {
            biased;
            () = stop.stopped() => Err(NetError::Stopped),
            r = tokio::time::timeout(self.idle, self.body.chunk()) => match r {
                Err(_) => Err(NetError::Timeout { phase: "idle" }),
                Ok(Ok(Some(c))) => {
                    // the speed limit, paid after the bytes came: the idle clock never counts it
                    let held = tokio::time::Instant::now();
                    self.limit.take(c.len(), stop).await?;
                    self.limited += held.elapsed();
                    Ok(Some(c))
                }
                Ok(r) => r.map_err(net_error),
            },
        }
    }

    /// The whole body as text, as `Response.text()`: UTF-8, a leading BOM dropped, bad bytes replaced.
    pub async fn text(self, stop: &Stop) -> Result<String, NetError> {
        self.text_capped(stop, usize::MAX).await
    }

    /// `text`, refused once the body passes `cap` bytes: a page that never ends can't fill the memory.
    pub(crate) async fn text_capped(self, stop: &Stop, cap: usize) -> Result<String, NetError> {
        match self.read_upto(stop, cap).await? {
            (_, true) => Err(NetError::Network(format!("The page is bigger than {} MB", cap >> 20))),
            (buf, false) => Ok(as_text(&buf)),
        }
    }

    /// The body up to `cap` bytes, and whether there was more (left unread).
    async fn read_upto(mut self, stop: &Stop, cap: usize) -> Result<(Vec<u8>, bool), NetError> {
        let mut buf = Vec::new();
        while let Some(c) = self.chunk(stop).await? {
            buf.extend_from_slice(&c);
            if buf.len() > cap {
                buf.truncate(cap);
                return Ok((buf, true));
            }
        }
        Ok((buf, false))
    }

    /// Leaves the body unread and closes the connection.
    #[allow(clippy::unused_async)]
    pub async fn cancel(self) {}
}

/// Bytes as `Response.text()` reads them: UTF-8, a leading BOM dropped, bad bytes replaced.
fn as_text(buf: &[u8]) -> String {
    String::from_utf8_lossy(buf.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(buf)).into_owned()
}

/// The most of a robots.txt that is read (Google's limit too): a file that never ends can't fill the memory.
const MAX_ROBOTS_BYTES: usize = 500 << 10;

/// An error from reqwest in our terms: the guard's refusal comes back as itself.
fn net_error(e: reqwest::Error) -> NetError {
    // reqwest's words name the address with its query, and query values never reach an error
    let e = e.without_url();
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(&e);
    let mut words = Vec::new();
    while let Some(s) = source {
        if let Some(ours) = s.downcast_ref::<NetError>() {
            return ours.clone();
        }
        words.push(s.to_string());
        source = s.source();
    }
    if e.is_timeout() {
        return NetError::Timeout { phase: "headers" };
    }
    NetError::Network(words.join(": "))
}

fn now_ms() -> f64 {
    #[allow(clippy::cast_precision_loss)]
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

fn invalid_url() -> NetError {
    NetError::Network("Invalid URL".into())
}

/// JS's `new URL(url).host`: the host name, with the port when it isn't the scheme's own.
fn host_of(u: &Url) -> String {
    let h = u.host_str().unwrap_or("");
    u.port().map_or_else(|| h.to_string(), |p| format!("{h}:{p}"))
}

/// https, or (only in tests, through the `test-http` feature) plain http to a loopback address.
/// `host` or `host:port` when the address names a port.
fn host_port(u: &Url) -> String {
    let host = u.host_str().unwrap_or("");
    u.port().map_or_else(|| host.to_string(), |p| format!("{host}:{p}"))
}

fn https_or_test(u: &Url) -> bool {
    u.scheme() == "https"
        || (cfg!(feature = "test-http")
            && u.scheme() == "http"
            && matches!(u.host(), Some(Host::Ipv4(a)) if a.is_loopback()))
}

fn is_thumb(url: &str) -> Result<bool, NetError> {
    is_thumbnail_address(url).map_err(|_| invalid_url())
}

// --- the client ------------------------------------------------------------------------------------

struct LaneState {
    active: usize,
    next: Instant,
}

/// One host's queue for one kind of request (`Lane`): how many are under way and when the next may start.
struct Lane {
    state: Mutex<LaneState>,
    freed: Notify,
}

impl Lane {
    fn lock(&self) -> MutexGuard<'_, LaneState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A taken place in a lane, given back however the request ends (done, failed or dropped by a stop).
struct Slot<'a>(&'a Lane);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.lock().active -= 1;
        self.0.freed.notify_waiters();
    }
}

struct Inner {
    client: reqwest::Client,
    cfg: NetConfig,
    lanes: Mutex<HashMap<(String, Kind), Arc<Lane>>>,
    robots: Mutex<HashMap<String, Arc<OnceCell<Robots>>>>,
    /// Each site's held `[pace]` hints, by hold: the slowest of them applies (`hold_hints`).
    hints: Mutex<HashMap<String, Vec<(u64, SitePace)>>>,
    next_hold: std::sync::atomic::AtomicU64,
    limit: Arc<RateLimit>,
    /// The download hours (`from`, `to`), none for always, and a wake for their change.
    hours: Mutex<Option<(u32, u32)>>,
    /// Pause everything: held requests wait until it is off (`hours_changed` wakes them too).
    paused: std::sync::atomic::AtomicBool,
    hours_changed: Notify,
    /// The owner's requests a minute as the shortest gaps (ms) on a host's page and picture lanes, 0 for none.
    min_gaps: [std::sync::atomic::AtomicU64; 2],
}

#[derive(Clone)]
pub struct Net(Arc<Inner>);

/// A read's hold on its site's `[pace]` hints (`Net::hold_hints`): let go when dropped.
pub struct HintHold {
    net: Net,
    site: String,
    id: u64,
}

impl Drop for HintHold {
    fn drop(&mut self) {
        let mut all = lock(&self.net.0.hints);
        if let Some(held) = all.get_mut(&self.site) {
            held.retain(|(id, _)| *id != self.id);
            if held.is_empty() {
                all.remove(&self.site);
            }
        }
    }
}

/// A page's answer before `check_page` judges it: its status, final address and text.
#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    pub url: String,
    pub body: String,
}

/// A fetched HTML page and the address it ended up at.
#[derive(Clone, Debug)]
pub struct Page {
    pub html: String,
    pub url: String,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Net {
    pub fn new(cfg: NetConfig) -> Result<Net, NetError> {
        // rustls on ring (ADR 0004); an error only means a provider is already installed, which then serves.
        // rustls 0.23.49 deprecates ring's provider for having no post-quantum key exchange; moving to aws-lc-rs (a C
        // build, a larger program) is its own decision, so ring stays until then
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let _ = provider.install_default();
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .dns_resolver(Arc::new(GuardedResolver::new(cfg.allow)))
            .connect_timeout(cfg.timeouts.headers)
            .build()
            .map_err(net_error)?;
        Ok(Net(Arc::new(Inner {
            client,
            cfg,
            lanes: Mutex::default(),
            robots: Mutex::default(),
            hints: Mutex::default(),
            next_hold: std::sync::atomic::AtomicU64::new(0),
            limit: Arc::default(),
            hours: Mutex::default(),
            paused: std::sync::atomic::AtomicBool::new(false),
            hours_changed: Notify::new(),
            min_gaps: Default::default(),
        })))
    }

    /// The speed limit for every lane, live: bytes per second, 0 for none.
    pub fn set_rate(&self, bytes_per_sec: u64) {
        self.0.limit.set_rate(bytes_per_sec);
    }

    /// The speed limit in force: bytes per second, 0 for none.
    #[must_use]
    pub fn rate(&self) -> u64 {
        self.0.limit.rate()
    }

    /// The owner's requests a minute as the shortest gaps (ms) between two page and two picture requests to one
    /// host, 0 for none, live: the next request on each lane keeps it. A floor, so it only ever slows a lane.
    pub fn set_request_gaps(&self, page_ms: u64, image_ms: u64) {
        let [page, image] = &self.0.min_gaps;
        page.store(page_ms, std::sync::atomic::Ordering::Relaxed);
        image.store(image_ms, std::sync::atomic::Ordering::Relaxed);
    }

    /// The shortest gaps (ms) `set_request_gaps` gave: pages, then pictures.
    #[must_use]
    pub fn request_gaps(&self) -> (u64, u64) {
        let [page, image] = &self.0.min_gaps;
        let load = |a: &std::sync::atomic::AtomicU64| a.load(std::sync::atomic::Ordering::Relaxed);
        (load(page), load(image))
    }

    fn min_gap(&self, kind: Kind) -> u64 {
        let (page, image) = self.request_gaps();
        if kind == Kind::Page { page } else { image }
    }

    /// The download hours, live: `None` (or `from == to`) for always. Requests waiting for them look again.
    pub fn set_hours(&self, hours: Option<(u32, u32)>) {
        *lock(&self.0.hours) = hours.filter(|(f, t)| f != t);
        self.0.hours_changed.notify_waiters();
    }

    /// Outside the download hours now: a job's next request waits.
    #[must_use]
    pub fn outside_hours(&self) -> bool {
        let hours = *lock(&self.0.hours);
        hours.is_some_and(|(f, t)| hours_wait(&jiff::ZonedDateTime::now(), f, t).is_some())
    }

    /// Pause everything, live: on, held requests (a job's, a subscription check's) wait; off, they go on.
    pub fn set_paused(&self, on: bool) {
        self.0.paused.store(on, std::sync::atomic::Ordering::SeqCst);
        self.0.hours_changed.notify_waiters();
    }

    #[must_use]
    pub fn paused(&self) -> bool {
        self.0.paused.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// How long a request under `stop` waits before looking again: while paused, or outside the download hours,
    /// when `stop` obeys them; `None` to go now.
    fn hold(&self, stop: &Stop) -> Option<Duration> {
        if !stop.obeys_pause() {
            return None;
        }
        if self.paused() {
            return Some(Duration::from_secs(60));
        }
        if !stop.obeys_hours() {
            return None;
        }
        let hours = *lock(&self.0.hours);
        hours.and_then(|(f, t)| hours_wait(&jiff::ZonedDateTime::now(), f, t))
    }

    /// Waits for the download hours and Pause everything when `stop` obeys them. Woken by a change of either; looks
    /// at the clock again at least each minute (a suspend, a clock change), so it never sleeps past the start.
    async fn wait_hours(&self, stop: &Stop) -> Result<(), NetError> {
        // what held it first, and since when: the log's `Held`, once it goes on (or is stopped)
        let mut held: Option<(Hold, Instant)> = None;
        let logged = |held: Option<(Hold, Instant)>| {
            if let Some((why, since)) = held {
                let ms = u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX);
                stop.log(|| Step::Held { why, ms });
            }
        };
        loop {
            let changed = self.0.hours_changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let Some(wait) = self.hold(stop) else {
                logged(held);
                return Ok(());
            };
            held.get_or_insert_with(|| (if self.paused() { Hold::Paused } else { Hold::Hours }, Instant::now()));
            tokio::select! {
                () = stop.stopped() => {
                    logged(held);
                    return Err(NetError::Stopped);
                }
                () = changed => {}
                () = tokio::time::sleep(wait.min(Duration::from_secs(60))) => {}
            }
        }
    }

    fn pace<T>(&self, site: &str, f: impl FnOnce(&Pace) -> T) -> T {
        let settings = self.0.cfg.settings.read().unwrap_or_else(PoisonError::into_inner);
        let own = lock(&self.0.cfg.own_pace);
        let hints = self.hints(site);
        f(&Pace {
            settings: &settings,
            own: &own,
            hints: hints.as_ref(),
        })
    }

    /// A site definition's `[pace]` hints for a site while the returned hold lives (a download's run, a listing
    /// read, a Test): the lanes and the picture gate see them on their next request. Several reads of one site
    /// each hold their own, and the slowest applies, so one ending never speeds up another still running. They
    /// only ever slow the site down.
    #[must_use]
    pub fn hold_hints(&self, site: &str, hints: Option<SitePace>) -> HintHold {
        let id = self.0.next_hold.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(h) = hints {
            lock(&self.0.hints).entry(site.to_string()).or_default().push((id, h));
        }
        HintHold {
            net: self.clone(),
            site: site.to_string(),
            id,
        }
    }

    /// The slowest of a site's held hints: the longest gaps and the fewest pictures at once.
    #[must_use]
    pub fn hints(&self, site: &str) -> Option<SitePace> {
        let all = lock(&self.0.hints);
        let held = all.get(site)?;
        let max = |a: Option<u64>, b: Option<u64>| a.max(b);
        let min = |a: Option<usize>, b: Option<usize>| match (a, b) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        held.iter().map(|(_, h)| h.clone()).reduce(|a, b| SitePace {
            page_delay_ms: max(a.page_delay_ms, b.page_delay_ms),
            image_delay_ms: max(a.image_delay_ms, b.image_delay_ms),
            image_concurrency: min(a.image_concurrency, b.image_concurrency),
        })
    }

    fn lane(&self, host: &str, kind: Kind) -> Arc<Lane> {
        lock(&self.0.lanes)
            .entry((host.to_string(), kind))
            .or_insert_with(|| {
                Arc::new(Lane {
                    state: Mutex::new(LaneState {
                        active: 0,
                        next: Instant::now(),
                    }),
                    freed: Notify::new(),
                })
            })
            .clone()
    }

    /// How many requests of this kind may be under way to the site: pages one, pictures `pictures_at_once`, never
    /// more than 4 (the most Mezzotint asks of one site) and never none (a hand-edited 0 would stall the lane for good).
    fn at_once(&self, site: &str, kind: Kind) -> usize {
        match kind {
            Kind::Page => LIMITS.page_concurrency,
            Kind::Image => self
                .pace(site, |p| p.pictures_at_once(site))
                .clamp(1, LIMITS.image_concurrency),
        }
    }

    /// Pushes every later request to this host back (`slowDown`), on both lanes, e.g. after a 429.
    pub fn slow_down(&self, host: &str, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        for kind in [Kind::Page, Kind::Image] {
            let lane = self.lane(host, kind);
            let mut st = lane.lock();
            st.next = st.next.max(until);
        }
    }

    /// `inLane`: waits for a place in the host's lane, then for the host's gap, then runs `f`; a request held meanwhile
    /// (`hold`) lets its place go and waits as a new one would.
    async fn in_lane<T, F>(
        &self,
        (host, site): (&str, &str),
        kind: Kind,
        delay_ms: u64,
        stop: &Stop,
        f: impl FnOnce() -> F,
    ) -> Result<T, NetError>
    where
        F: Future<Output = Result<T, NetError>>,
    {
        let lane = self.lane(host, kind);
        loop {
            loop {
                let freed = lane.freed.notified();
                tokio::pin!(freed);
                // registered before the check, so a place freed in between still wakes us
                freed.as_mut().enable();
                {
                    // asked again after each wait: a site slowed down meanwhile gets fewer at once straight away
                    let max = self.at_once(site, kind);
                    let mut st = lane.lock();
                    if st.active < max {
                        st.active += 1;
                        break;
                    }
                }
                tokio::select! {
                    () = freed => {}
                    () = stop.stopped() => return Err(NetError::Stopped),
                }
            }
            let slot = Slot(&lane);
            loop {
                if stop.is_stopped() {
                    return Err(NetError::Stopped);
                }
                let wait_until = {
                    // checked and taken under one lock, so two woken requests can't both take the same moment
                    let mut st = lane.lock();
                    let now = Instant::now();
                    if st.next <= now {
                        // the floor read now, so a limit changed while this waited applies to it
                        let gap = lane_gap(delay_ms, self.min_gap(kind), (self.0.cfg.random)());
                        st.next = now + Duration::from_millis(gap);
                        break;
                    }
                    st.next
                };
                tokio::select! {
                    () = tokio::time::sleep_until(wait_until.into()) => {}
                    () = stop.stopped() => return Err(NetError::Stopped),
                }
            }
            // paused (or the hours ended) while it waited for its place or its gap: nothing starts after a pause, and
            // the place goes back so the owner's own reads of the site aren't stuck behind a held request
            if self.hold(stop).is_none() {
                let _slot = slot;
                return f().await;
            }
            drop(slot);
            self.wait_hours(stop).await?;
        }
    }

    /// `robotsFor`: one fetch per origin. Unreachable, not 2xx or no answer in time: no rules. Rules that started
    /// coming but stopped are a failure for this page and aren't kept, so the next page asks again: a cut-off file
    /// never reads as "no rules". Never paced by the speed limit (it is politeness, not bandwidth, and at most 500 KiB).
    async fn robots_for(&self, u: &Url, stop: &Stop) -> Result<Arc<OnceCell<Robots>>, NetError> {
        let origin = u.origin().ascii_serialization();
        let cell = lock(&self.0.robots).entry(origin.clone()).or_default().clone();
        let fetch = cell.get_or_try_init(|| async {
            // its own never-stopped signal, so a Stop can't leave empty rules behind; the caller's Stop
            // drops this whole fetch instead, and the next page asks again
            let inner = Stop::new();
            let deadline = tokio::time::Instant::now() + self.0.cfg.timeouts.headers;
            let at = format!("{origin}/robots.txt");
            let asked = self.guarded(&at, &[], false, Hops::Any, false, &inner);
            let mut r = match tokio::time::timeout_at(deadline, asked).await {
                Ok(Ok(r)) if (200..300).contains(&r.status) => r,
                _ => return Ok(parse_robots("")),
            };
            r.limit = Arc::default();
            let (mut buf, more) = tokio::time::timeout_at(deadline, r.read_upto(&inner, MAX_ROBOTS_BYTES))
                .await
                .unwrap_or(Err(NetError::Timeout { phase: "idle" }))?;
            // past the cap, the rules read so far, up to the last whole line
            if more {
                buf.truncate(buf.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1));
            }
            Ok::<_, NetError>(parse_robots(&as_text(&buf)))
        });
        tokio::select! {
            biased;
            () = stop.stopped() => return Err(NetError::Stopped),
            r = fetch => { r?; }
        }
        Ok(cell)
    }

    /// Redirects followed by hand so every hop is checked, the jar's cookies on each hop it speaks for, and what each hop sets kept. One clock covers all hops.
    /// `pinned` (a model file): every hop must be https, and the jar is neither read nor written.
    #[allow(clippy::too_many_lines)] // one hop loop: each rule it checks per hop reads best in its place
    async fn guarded(
        &self,
        url: &str,
        init: &[(&str, String)],
        picture: bool,
        hops: Hops<'_>,
        pinned: bool,
        stop: &Stop,
    ) -> Result<Response, NetError> {
        // a plugin's request uses no jar: no cookie sent, none kept
        let jarless = pinned || matches!(hops, Hops::Granted(_));
        let hops = async {
            let mut current = url.to_string();
            for _ in 0..=LIMITS.max_redirects {
                if picture && is_thumb(&current)? {
                    return Err(NetError::Thumbnail(current));
                }
                if let Hops::OnSite(first) = hops
                    && let Some(e) = off_site(&current, first)
                {
                    return Err(e);
                }
                let u = Url::parse(&current).map_err(|_| invalid_url())?;
                if let Hops::Granted(g) = hops
                    && !g.allows_url(&u)
                {
                    return Err(NetError::NotGranted(u.host_str().unwrap_or("").to_string()));
                }
                if let Hops::Hosts(hs) = hops
                    && !hs.contains(&host_port(&u))
                {
                    let from = Url::parse(url).map_or_default(|f| host_port(&f));
                    return Err(NetError::OffSite(format!(
                        "{from} sent the request on to another host, which isn't followed"
                    )));
                }
                if pinned && !https_or_test(&u) {
                    return Err(NetError::Blocked(
                        "This file is only downloaded over a secure (https) connection".into(),
                        Refusal::Other,
                    ));
                }
                let literal = match u.host() {
                    Some(Host::Ipv4(a)) => Some(IpAddr::V4(a)),
                    Some(Host::Ipv6(a)) => Some(IpAddr::V6(a)),
                    _ => None,
                };
                if literal.is_some_and(|ip| !(self.0.cfg.allow)(ip)) {
                    stop.log(|| Step::PrivateNetwork { url: kept(&current) });
                    return Err(private_network(u.host_str().unwrap_or("")));
                }
                let mut headers = HeaderMap::new();
                headers.insert(USER_AGENT, HeaderValue::from_static(UA));
                for (name, value) in init {
                    let bad = || NetError::Network(format!("A bad request header: {name}"));
                    headers.insert(
                        HeaderName::from_bytes(name.as_bytes()).map_err(|_| bad())?,
                        HeaderValue::from_str(value).map_err(|_| bad())?,
                    );
                }
                let cookie = (!jarless)
                    .then(|| self.0.cfg.jar.header_for(&current, now_ms()))
                    .flatten();
                if let Some(v) = cookie.and_then(|v| HeaderValue::from_str(&v).ok()) {
                    headers.insert(reqwest::header::COOKIE, v);
                }
                let res = self
                    .0
                    .client
                    .get(u.clone())
                    .headers(headers)
                    .send()
                    .await
                    .map_err(net_error)
                    .inspect_err(|e| {
                        // the guarded resolver's refusal is the only `Blocked` reqwest hands back
                        if matches!(e, NetError::Blocked(..)) {
                            stop.log(|| Step::PrivateNetwork { url: kept(&current) });
                        }
                    })?;
                let set: Vec<String> = res
                    .headers()
                    .get_all(SET_COOKIE)
                    .iter()
                    .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
                    .collect();
                if !set.is_empty() && !jarless {
                    self.0.cfg.jar.store(&current, &set, now_ms());
                }
                let status = res.status().as_u16();
                let location = (300..400)
                    .contains(&status)
                    .then(|| res.headers().get(LOCATION))
                    .flatten()
                    .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned());
                let Some(location) = location else {
                    return Ok(Response {
                        status,
                        url: current,
                        headers: res.headers().clone(),
                        body: res,
                        idle: self.0.cfg.timeouts.idle,
                        limit: self.0.limit.clone(),
                        limited: Duration::ZERO,
                    });
                };
                drop(res);
                let next = u.join(&location).map_err(|_| invalid_url())?.to_string();
                stop.log(|| Step::Redirected {
                    url: kept(&current),
                    to: kept(&next),
                });
                current = next;
            }
            Err(NetError::TooManyRedirects)
        };
        tokio::select! {
            biased;
            () = stop.stopped() => Err(NetError::Stopped),
            r = tokio::time::timeout(self.0.cfg.timeouts.headers, hops) => {
                r.unwrap_or(Err(NetError::Timeout { phase: "headers" }))
            }
        }
    }

    /// `politeFetch` without the browser. `headers` adds request headers (Range, Referer). `picture`: no thumbnail
    /// address is asked for, not even through a redirect.
    pub async fn polite_get(
        &self,
        url: &str,
        kind: Kind,
        stop: &Stop,
        headers: &[(&str, String)],
        picture: bool,
    ) -> Result<Response, NetError> {
        self.polite(url, kind, stop, headers, picture, Hops::Any, false).await
    }

    /// A plugin's `net.get` (ADR 0025): a page through the same lane, gap, robots.txt, Crawl-delay, Retry-After,
    /// hours and pause gate and private-network guard as any page, but only to `hosts` (every redirect hop too: one
    /// to another host isn't followed), without the cookie jar, and at most
    /// `MAX_PLUGIN_BODY` of body. `json` asks for JSON. GET only, and no header a plugin chose.
    pub async fn plugin_get(
        &self,
        url: &str,
        hosts: &HostGrants,
        json: bool,
        stop: &Stop,
    ) -> Result<PluginPage, PluginNetError> {
        let u = Url::parse(url).map_err(|_| PluginNetError::Denied)?;
        if !hosts.allows_url(&u) {
            return Err(PluginNetError::Denied);
        }
        let accept = [("accept", "application/json".to_string())];
        let headers: &[(&str, String)] = if json { &accept } else { &[] };
        let res = self
            .polite(url, Kind::Page, stop, headers, false, Hops::Granted(hosts), false)
            .await
            .map_err(|e| plugin_error(&e))?;
        let (status, got) = (res.status, res.url.clone());
        let content_type = res
            .headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        match res
            .read_upto(stop, MAX_PLUGIN_BODY)
            .await
            .map_err(|e| plugin_error(&e))?
        {
            (_, true) => Err(PluginNetError::TooLarge),
            (body, false) => Ok(PluginPage {
                url: got,
                status,
                content_type,
                body,
            }),
        }
    }

    /// A pinned file (the plugin directory's index, its signature, a listed plugin) on `kind`'s lane, with its pace,
    /// download hours and Retry-After, but as `fetch_file` asks: https only on every hop, no cookie jar read or
    /// written, no header but the user agent and `Accept`. The status and the body up to `cap` bytes, and whether
    /// there was more (left unread).
    pub async fn pinned_get(
        &self,
        url: &str,
        kind: Kind,
        stop: &Stop,
        cap: usize,
    ) -> Result<(u16, Vec<u8>, bool), NetError> {
        let res = self.polite(url, kind, stop, &[], false, Hops::Any, true).await?;
        let status = res.status;
        let (body, more) = res.read_upto(stop, cap).await?;
        Ok((status, body, more))
    }

    /// `pinned_get` kept to the address' own host and port on every hop (a redirect elsewhere is an error, never
    /// followed), on the picture lane (a file, no robots.txt), with `accept` as its `Accept` header.
    pub async fn pinned_host_get(
        &self,
        url: &str,
        accept: &str,
        stop: &Stop,
        cap: usize,
    ) -> Result<(u16, Vec<u8>, bool), NetError> {
        let u = Url::parse(url).map_err(|_| invalid_url())?;
        let host = [host_port(&u)];
        let headers = [("accept", accept.to_string())];
        let res = self
            .polite(url, Kind::Image, stop, &headers, false, Hops::Hosts(&host), true)
            .await?;
        let status = res.status;
        let (body, more) = res.read_upto(stop, cap).await?;
        Ok((status, body, more))
    }

    /// `pinned_get` with every hop (the first too) on one of `hosts` (`host` or `host:port`): a redirect elsewhere is
    /// an error, never followed.
    pub async fn pinned_hosts_get(
        &self,
        url: &str,
        hosts: &[String],
        stop: &Stop,
        cap: usize,
    ) -> Result<(u16, Vec<u8>, bool), NetError> {
        let res = self
            .polite(url, Kind::Image, stop, &[], false, Hops::Hosts(hosts), true)
            .await?;
        let status = res.status;
        let (body, more) = res.read_upto(stop, cap).await?;
        Ok((status, body, more))
    }

    /// `polite_get`, and every hop kept to `hops`; `pinned` as `guarded` has it.
    #[allow(clippy::too_many_arguments)] // the request's one road: each flag is one rule `guarded` applies
    async fn polite(
        &self,
        url: &str,
        kind: Kind,
        stop: &Stop,
        headers: &[(&str, String)],
        picture: bool,
        hops: Hops<'_>,
        pinned: bool,
    ) -> Result<Response, NetError> {
        if picture && is_thumb(url)? {
            return Err(NetError::Thumbnail(url.to_string()));
        }
        // outside the download hours a job's next request (its robots.txt too) waits; one under way finishes
        self.wait_hours(stop).await?;
        let u = Url::parse(url).map_err(|_| invalid_url())?;
        let host = host_of(&u);
        let site = site_of(url).map_err(|_| invalid_url())?;
        let mut delay = self.pace(&site, |p| p.gap_for(&site, kind));
        if kind == Kind::Page {
            let robots = self.robots_for(&u, stop).await?;
            if let Some(r) = robots.get() {
                if !robots_allows(r, url).unwrap_or(true) {
                    stop.log(|| Step::Robots { url: kept(url) });
                    return Err(NetError::Blocked(
                        "robots.txt asks scrapers to stay away from this page".into(),
                        Refusal::Robots,
                    ));
                }
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let crawl = r.crawl_delay_ms as u64;
                delay = delay.max(crawl);
            }
        }
        delay = delay.saturating_mul(pace_per_mille()) / 1000;
        let accept = match kind {
            Kind::Page => "text/html,*/*;q=0.8",
            Kind::Image => "image/*,*/*;q=0.8",
        };
        let mut init = vec![("accept", accept.to_string())];
        init.extend(headers.iter().cloned());
        let mut attempt = 0;
        loop {
            attempt += 1;
            let queued = Instant::now();
            let mut waited = 0;
            let res = self
                .in_lane((&host, &site), kind, delay, stop, || {
                    waited = u64::try_from(queued.elapsed().as_millis()).unwrap_or(u64::MAX);
                    self.guarded(url, &init, picture, hops, pinned, stop)
                })
                .await?;
            stop.log(|| Step::Asked {
                url: kept(url),
                picture: kind == Kind::Image,
                status: res.status,
                waited_ms: waited,
            });
            if matches!(res.status, 429 | 503) && attempt <= LIMITS.retries {
                let header = res.headers.get(RETRY_AFTER).and_then(|v| v.to_str().ok());
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let wait = retry_after_ms(header, attempt, now_ms()) as u64;
                let status = res.status;
                drop(res);
                stop.log(|| Step::SlowedDown {
                    url: kept(url),
                    status,
                    wait_ms: wait,
                });
                self.slow_down(&host, wait);
                continue;
            }
            return Ok(res);
        }
    }

    /// One file over https from a pinned address to `dest` via `<dest>.part`: size cap, SHA-256 checked before the
    /// rename, redirects https-only (5 at most, each hop guarded), `progress` updated in bytes, `stop` honoured.
    /// Each received chunk's length is added to `progress`. Any failure leaves no `.part` behind: the next try starts
    /// over (a model file is fetched once, so resuming isn't worth a Range dance).
    pub async fn fetch_file(
        &self,
        url: &str,
        bytes: u64,
        sha256: &str,
        dest: &Path,
        progress: &AtomicU64,
        stop: &Stop,
    ) -> Result<(), NetError> {
        let mut part = dest.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let got = self.fetch_to_part(url, bytes, sha256, &part, progress, stop).await;
        let got = got.and_then(|()| std::fs::rename(&part, dest).map_err(|e| NetError::Network(e.to_string())));
        if got.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        got
    }

    async fn fetch_to_part(
        &self,
        url: &str,
        bytes: u64,
        sha256: &str,
        part: &Path,
        progress: &AtomicU64,
        stop: &Stop,
    ) -> Result<(), NetError> {
        use sha2::Digest;
        use std::io::Write;
        let io = |e: std::io::Error| NetError::Network(e.to_string());
        let mut res = self.guarded(url, &[], false, Hops::Any, true, stop).await?;
        if res.status != 200 {
            return Err(NetError::Network(format!("The model's server answered {}", res.status)));
        }
        // the file writes, the digest and the final sync run on a blocking thread, so the engine's two runtime
        // threads stay free for gallery downloads
        let (tx, mut rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(8);
        let path = part.to_path_buf();
        let writer = tokio::task::spawn_blocking(move || -> std::io::Result<String> {
            let mut file = std::fs::File::create(&path)?;
            let mut hash = sha2::Sha256::new();
            while let Some(chunk) = rx.blocking_recv() {
                hash.update(&chunk);
                file.write_all(&chunk)?;
            }
            file.sync_all()?;
            Ok(crate::key::hex(&hash.finalize()))
        });
        let mut seen = 0u64;
        let streamed: Result<(), NetError> = async {
            while let Some(chunk) = res.chunk(stop).await? {
                seen += chunk.len() as u64;
                if seen > bytes {
                    return Err(NetError::Network("The model file is bigger than it should be".into()));
                }
                let len = chunk.len() as u64;
                if tx.send(chunk).await.is_err() {
                    // the writer failed: its error is the one reported
                    break;
                }
                progress.fetch_add(len, std::sync::atomic::Ordering::SeqCst);
            }
            Ok(())
        }
        .await;
        drop(tx);
        // always waited for, so the caller never removes the .part while the writer still holds it
        let digest = writer.await.map_err(|e| NetError::Network(e.to_string()))?;
        streamed?;
        let digest = digest.map_err(io)?;
        if seen != bytes || digest != sha256 {
            return Err(NetError::Network("The download didn't match; nothing was kept".into()));
        }
        Ok(())
    }

    /// `fetchPage`: an HTML page, or the site's no in plain words (a `BotCheck` when a person could get past it).
    pub async fn fetch_page(&self, url: &str, stop: &Stop) -> Result<Page, NetError> {
        let a = self.get_page(url, stop, false, false).await?;
        check_page(url, a)
    }

    /// A page on the page lane, not yet judged (a site definition reads the status itself: an `end_status`, a
    /// refusal its fallback answers). `json` asks for JSON (`Accept: application/json`, the only header a definition
    /// adds); `same_site` refuses any redirect off the address' site, without following it.
    pub async fn get_page(&self, url: &str, stop: &Stop, json: bool, same_site: bool) -> Result<Answer, NetError> {
        // every hop stays on the page's own site (the public suffix list's rule, `psl::same_site`)
        let site = if same_site { Hops::OnSite(url) } else { Hops::Any };
        let accept = [("accept", "application/json".to_string())];
        let headers: &[(&str, String)] = if json { &accept } else { &[] };
        let res = self.polite(url, Kind::Page, stop, headers, false, site, false).await?;
        let (status, got) = (res.status, res.url.clone());
        let body = res.text_capped(stop, MAX_PAGE_BYTES).await?;
        Ok(Answer { status, url: got, body })
    }
}

fn plugin_error(e: &NetError) -> PluginNetError {
    match e {
        NetError::NotGranted(_) => PluginNetError::Denied,
        NetError::Blocked(..) | NetError::Thumbnail(_) | NetError::OffSite(_) => PluginNetError::Refused,
        NetError::Timeout { .. } => PluginNetError::Timeout,
        NetError::Stopped => PluginNetError::Stopped,
        _ => PluginNetError::Failed,
    }
}

/// `fetchPage`'s judgement of an answer: a captcha or bot check, a refusal, rate limiting, another error status or
/// a login redirect said in plain words; else the page.
pub fn check_page(url: &str, a: Answer) -> Result<Page, NetError> {
    let Answer {
        status,
        url: got,
        body: html,
    } = a;
    let bot = |message: String, refused: bool, sign_in: bool| NetError::BotCheck {
        message,
        url: url.to_string(),
        kind: Kind::Page,
        refused,
        sign_in,
    };
    if is_challenge(&html) {
        return Err(bot("The site showed a captcha or bot check".into(), false, false));
    }
    if status == 401 || status == 403 {
        return Err(bot(format!("The site refused access (HTTP {status})"), true, true));
    }
    if status == 429 || status == 503 {
        return Err(NetError::Blocked(
            format!("The site is rate limiting us (HTTP {status}). Try again later."),
            Refusal::RateLimit,
        ));
    }
    if !(200..300).contains(&status) {
        return Err(NetError::Status(status));
    }
    if is_login_redirect(url, &got) {
        let g = Url::parse(&got).map_err(|_| invalid_url())?;
        return Err(bot(
            format!(
                "The site redirected to {}{}, which looks like a login or check page",
                host_of(&g),
                g.path()
            ),
            false,
            true,
        ));
    }
    Ok(Page { html, url: got })
}

// --- captcha and login signs --------------------------------------------------------------------------

// JS's /i without the u flag folds ASCII only, and its \b is ASCII: hence the (?i-u:…) and (?-u:\b) groups.
/// Every gap between requests, scaled by this many thousandths (never above 1000: it can only shorten gaps). It
/// exists only with the `test-pace` feature, which only the crates' own dev-dependencies turn on, so a family's
/// tests don't wait out a real second a page; a normal build has no knob at all (`pace_per_mille` is 1000).
/// Process-wide: a test binary that turns it down must not also hold a test that needs the real pace
/// (`families_real_pace.rs` is its own binary for that reason).
#[cfg(feature = "test-pace")]
#[doc(hidden)]
pub static PACE_PER_MILLE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1000);

#[cfg(feature = "test-pace")]
fn pace_per_mille() -> u64 {
    PACE_PER_MILLE.load(std::sync::atomic::Ordering::Relaxed).min(1000)
}

/// The real pace, always, outside tests.
#[cfg(not(feature = "test-pace"))]
const fn pace_per_mille() -> u64 {
    1000
}

static LOGIN_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i-u:/(login|log-in|signin|sign-in|sign_in|auth|captcha|challenge|consent))(?-u:\b)").expect("valid")
});
static CAPTCHA_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("(?i-u:captcha|not a robot|are you (a )?(human|robot)|unusual traffic|security check)").expect("valid")
});
static CAPTCHA_WIDGET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i-u:class=)["'][^"']*(?-u:\b)(?i-u:(g-recaptcha|h-captcha|cf-turnstile))(?-u:\b)"#,
        r#"|(?i-u:<iframe)[^>]+(?i-u:src=)["'][^"']*(?i-u:(recaptcha|hcaptcha|turnstile))"#,
    ))
    .expect("valid")
});
// One alternative per tag, since `regex` has no back reference (`<(script|…)\b…<\/\1>`): the leftmost
// opening tag still wins, and each closes only at its own end tag.
static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    let alt: Vec<String> = ["script", "style", "noscript", "template"]
        .iter()
        .map(|t| format!(r"(?i-u:<{t})(?-u:\b)(?s:.)*?(?i-u:</{t}>)"))
        .collect();
    Regex::new(&alt.join("|")).expect("valid")
});
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]+>").expect("valid"));

/// The first `n` UTF-16 units of `s`, as JS's `slice(0, n)` (never splitting a character).
fn head(s: &str, n: usize) -> &str {
    let mut units = 0;
    let end = s
        .char_indices()
        .find(|(_, c)| {
            units += c.len_utf16();
            units > n
        })
        .map_or(s.len(), |(i, _)| i);
    &s[..end]
}

/// `captchaSign`: what makes a page look like a captcha, said plainly; `None` when nothing. Only a known challenge
/// page, a captcha box, or captcha words in the visible text count: scripts, styles and addresses don't.
#[must_use]
pub fn captcha_sign(html: &str) -> Option<String> {
    if is_challenge(html) {
        return Some("a bot check page".into());
    }
    let head = head(html, 200_000);
    if let Some(w) = CAPTCHA_WIDGET.captures(head) {
        let name = w.get(1).or_else(|| w.get(2)).map_or("", |m| m.as_str());
        return Some(format!("a captcha box ({name}) on the page"));
    }
    let text = HIDDEN.replace_all(head, " ");
    let text = TAG.replace_all(&text, " ");
    CAPTCHA_WORDS
        .find(&text)
        .map(|w| format!("\"{}\" in the page text", w.as_str()))
}

/// `isLoginRedirect`: `got` (where asking for `asked` ended up) is a login or check page and `asked` wasn't.
#[must_use]
pub fn is_login_redirect(asked: &str, got: &str) -> bool {
    let path = |u: &str| Url::parse(u).map(|u| u.path().to_string()).ok();
    match (path(asked), path(got)) {
        (Some(a), Some(g)) => LOGIN_PATH.is_match(&g) && !LOGIN_PATH.is_match(&a),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{NetError, off_site};

    /// A definition's page redirected: a hop to another tenant of a shared suffix is refused, one to another host of
    /// the same registrable domain under a two-label suffix is followed.
    #[test]
    fn redirect_hops_by_the_suffix_list() {
        let refused = off_site("https://b.github.io/x", "https://a.github.io/album/1");
        assert!(matches!(refused, Some(NetError::OffSite(m)) if m.contains("b.github.io")));
        assert_eq!(off_site("https://img.x.co.uk/p/1", "https://www.x.co.uk/album/1"), None);
    }
}
