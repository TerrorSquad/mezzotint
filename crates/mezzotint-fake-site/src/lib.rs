//! A fake gallery site for tests: hand-written HTTP/1.1 on a tokio listener, so a test can cut a body, stall, send
//! any header and see every request that reached it. One connection per request (`Connection: close`).

// a test fixture: building small strings the plain way reads better than write!
#![allow(clippy::format_push_string, clippy::format_collect)]

mod faults;
mod galleries;

pub use faults::Fault;
pub use galleries::{Content, Family};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// One request the site saw.
#[derive(Clone, Debug)]
pub struct Hit {
    pub path_and_query: String,
    /// Lower-case names, in the order sent.
    pub headers: Vec<(String, String)>,
    pub at: Instant,
}

impl Hit {
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// What a test can change while the site runs.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)] // independent switches a test flips one at a time
pub struct Knobs {
    /// `/robots.txt`'s text.
    pub robots: String,
    /// `/busy`'s Retry-After header; `None` sends none.
    pub retry_after: Option<String>,
    /// How many times `/busy` answers 429 before a 200.
    pub busy_times: usize,
    /// How long `/slow/<n>` waits before answering.
    pub slow: Duration,
    /// `/r/<id>`'s `ETag` (its bytes follow it: a new one is a changed file).
    pub etag: String,
    /// `/r/<id>` sends its `ETag` weak (`W/"…"`), which can't vouch for a range.
    pub weak_etag: bool,
    /// `/r/<id>` answers a range with the wrong `Content-Range` start.
    pub wrong_range: bool,
    /// `/r/<id>` answers a range with 416.
    pub range_416: bool,
    /// `/r/<id>` answers a request without a `Range` with a 206 of the whole file (`bytes 0-…`), whole on the first
    /// request too.
    pub unasked_206: bool,
    /// `/p/` pictures send half their body, wait this long, then the rest; they carry an `ETag` and honour `Range` +
    /// `If-Range`, so a picture cut off mid-way can be resumed.
    pub trickle: Option<Duration>,
    /// A `Set-Cookie` line every gallery page sends (a site rotating its session cookie).
    pub set_cookie: Option<String>,
    /// How long a favourites folder's `?slow=1` photo page waits (two seconds by default).
    pub photo_delay: Duration,
    /// A favourites folder's second page answers the captcha form in place of its photos.
    pub folder_captcha: bool,
    /// A favourites folder's pages show no photos (a folder emptied, or a check without a captcha box).
    pub folder_empty: bool,
    /// An organizer's first page links this many galleries (`n`, `n+1`, …, titled "Gallery i"); 0 keeps the usual
    /// two, a long list for the window's 50k rule.
    pub organizer_galleries: u32,
    /// Names the organizer's galleries in place of "Gallery i" (the screenshots' tidy titles; the rest keep theirs),
    /// and makes it one page.
    pub organizer_titles: Vec<String>,
    /// The gallery that grows (`/grow/…`) and the organizer that grows.
    pub grow: Grow,
    /// The generic album API and pages (`/api/album/…`, `/album/…`, `/photo/…`, `/albums`).
    pub album: Album,
    /// A family's API answers 401 to guests (WordPress's REST API) (`start_as`).
    pub api_closed: bool,
    /// What a family's site holds (`start_as`).
    pub content: Content,
    /// Requests (path and query, exact) that answer 502 the first time they are asked.
    pub fail_once: Vec<String>,
    /// Requests (path and query, exact) that answer 404 the first time they are asked: a picture gone for one
    /// download, there again for the next (a repair's).
    pub missing_once: Vec<String>,
    /// Fixed answers by path and query (exact): JSON when the text starts with `{` or `[`, else HTML. For a test
    /// that needs one real site's shape (the docs' example definitions) without a family of its own.
    pub pages: HashMap<String, String>,
    /// Fixed files by path and query (exact), sent as bytes (the sample pictures' zip).
    pub files: HashMap<String, Vec<u8>>,
    /// Paths (exact) that answer 302 to the address given.
    pub redirects: HashMap<String, String>,
    /// `/repos/TerrorSquad/mezzotint/releases/latest`, answered as GitHub's releases API does.
    pub release: Release,
}

/// The latest release `/repos/TerrorSquad/mezzotint/releases/latest` answers with, in GitHub's shape (its other
/// fields too: `id`, `assets`, `author`, `body`…, which a reader should skip).
#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub draft: bool,
    pub prerelease: bool,
    /// `None`: the repository's release page for `tag`.
    pub html_url: Option<String>,
    /// Answer this text instead (a malformed or oversized answer).
    pub raw: Option<String>,
    /// Redirect here instead.
    pub redirect: Option<String>,
}

impl Default for Release {
    fn default() -> Self {
        Release {
            tag: "v99.0.0".into(),
            draft: false,
            prerelease: false,
            html_url: None,
            raw: None,
            redirect: None,
        }
    }
}

/// The path GitHub serves the latest release at.
pub const LATEST_RELEASE: &str = "/repos/TerrorSquad/mezzotint/releases/latest";

fn latest_release(r: &Release) -> Reply {
    if let Some(to) = &r.redirect {
        return redirect(to.clone());
    }
    if let Some(raw) = &r.raw {
        return json_reply(200, raw.clone());
    }
    let html_url = r
        .html_url
        .clone()
        .unwrap_or_else(|| format!("https://github.com/TerrorSquad/mezzotint/releases/tag/{}", r.tag));
    // `{:?}` quotes a plain ASCII string as JSON does; the tests' tags and addresses are plain
    let body = format!(
        r#"{{"url":"https://api.github.com/repos/TerrorSquad/mezzotint/releases/1","html_url":{html_url:?},"id":1,"author":{{"login":"someone","id":2}},"tag_name":{tag:?},"target_commitish":"main","name":{tag:?},"draft":{draft},"prerelease":{pre},"created_at":"2026-12-01T10:00:00Z","published_at":"2026-12-01T11:00:00Z","assets":[{{"name":"mezzotint.tar.xz","size":1234}}],"body":"What changed."}}"#,
        tag = r.tag,
        draft = r.draft,
        pre = r.prerelease,
    );
    json_reply(200, body)
}

/// A generic photo album site, for site definitions: album `n` has `n` pictures (ids `<n>-0` … `<n>-<n-1>`), at
/// full size `/p/album<n>-<i>-800-0.jpeg`; `/samples/` and `/thumbs/` addresses answer 403 (and are counted, as
/// every request is). The format goes round jpeg, png, webp by `i`, as the gallery site's pictures do.
///
/// - `/api/album/<n>/photos?page=k` (k from 1), `?offset=o` or `?cursor=c<o>`: JSON
///   `{"photos": [{id, title, file_url, sample_url, preview_url}], "next": "c<o>" | null}`, `per_page` a page.
/// - `/album/<n>?page=k` (k from 1): HTML, `<a class="photo" href="/photo/a<n>-<i>"><img src="/thumbs/…"></a>`,
///   `<h1 class="title">`, and `<a rel="next">` while there are more.
/// - `/photo/a<n>-<i>`: `<img id="full" src="…">`, the full size.
/// - `/albums`: `<a class="album" href="/album/<n>">` for albums 1 … `listed`.
#[derive(Clone, Debug)]
pub struct Album {
    pub per_page: u32,
    /// The API answers this status (401, 403…) instead of its photos.
    pub api_status: Option<u16>,
    /// The API answers 403 with a captcha page.
    pub api_captcha: bool,
    /// The API redirects here.
    pub api_redirect: Option<String>,
    /// Photos carry only their sample and preview addresses.
    pub no_full: bool,
    /// The API's next cursor is always the second page's, so a cursor walk would go round.
    pub cursor_loop: bool,
    /// A page past the last answers this status rather than an empty list.
    pub past_end: Option<u16>,
    /// Albums `/albums` lists.
    pub listed: u32,
    /// The HTML pages' next link goes here instead of the album's next page.
    pub next_href: Option<String>,
    /// `/login` answers this status (a login page that refuses, as some do with 401).
    pub login_status: Option<u16>,
}

impl Default for Album {
    fn default() -> Self {
        Album {
            per_page: 7,
            api_status: None,
            api_captcha: false,
            api_redirect: None,
            no_full: false,
            cursor_loop: false,
            past_end: None,
            listed: 3,
            next_href: None,
            login_status: None,
        }
    }
}

/// A gallery that grows: `/grow/<seed>-<n>` is `n` pictures (ids 0…n-1), three to a gallery page (`?page=k`, "Next"
/// links), each page's slideshow listing only that page's pictures. `append` more come after them (ids n…), `prepend`
/// more before them, newest first (ids 1000+prepend-1 … 1000). Pictures are `/p/<seed>-<id>-800-0`, thumbnails
/// `/t/<seed>-<id>`.
#[derive(Clone, Debug, Default)]
pub struct Grow {
    pub append: u32,
    pub prepend: u32,
    /// The organizer's second page lists this many more galleries after its third (`n+3`, `n+4`, …).
    pub organizer: u32,
    /// Every `/grow/` gallery page answers 500.
    pub fail: bool,
    /// `/grow/` gallery pages from this one on (`?page=k`, k >= it) answer 500: a walk cut off part way.
    pub fail_from: Option<u32>,
}

/// Gallery pictures per page of a growing gallery.
const GROW_PAGE: usize = 3;

impl Default for Knobs {
    fn default() -> Self {
        Knobs {
            robots: String::new(),
            retry_after: None,
            busy_times: 2,
            slow: Duration::from_millis(300),
            etag: "\"v1\"".into(),
            weak_etag: false,
            wrong_range: false,
            range_416: false,
            unasked_206: false,
            trickle: None,
            set_cookie: None,
            photo_delay: Duration::from_secs(2),
            folder_captcha: false,
            folder_empty: false,
            organizer_galleries: 0,
            organizer_titles: Vec::new(),
            grow: Grow::default(),
            album: Album::default(),
            api_closed: false,
            content: Content::default(),
            fail_once: Vec::new(),
            missing_once: Vec::new(),
            pages: HashMap::new(),
            files: HashMap::new(),
            redirects: HashMap::new(),
            release: Release::default(),
        }
    }
}

#[derive(Default)]
struct State {
    hits: Vec<Hit>,
    knobs: Knobs,
    counts: HashMap<String, usize>,
    in_flight: usize,
    max_in_flight: usize,
    streamed: u64,
    /// Favourites folders whose captcha photos were solved (`/solve-captcha?n=`), and whose photo 5 was gone once.
    solved: HashSet<u32>,
    gone: HashSet<u32>,
    /// The software a family server answers as (`start_as`): it answers only that software's addresses.
    family: Option<Family>,
    /// Faults by path prefix (`Site::fault`).
    faults: Vec<faults::Rule>,
}

pub struct Site {
    /// `http://<host>:<port>`, no trailing slash.
    pub base: String,
    pub port: u16,
    state: Arc<Mutex<State>>,
}

fn lock(s: &Mutex<State>) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts the site on `host` (`"127.0.0.1"` or `"localhost"`), on a free port, in the current tokio runtime.
pub async fn start(host: &str) -> Site {
    serve_on(host, 0, State::default()).await
}

/// `start` on a fixed `port`, for screenshots that show the site's address: the same address draws the same pixels
/// on every run. Pick a port below 32768, which no OS hands out at random, and one per test.
pub async fn start_on(host: &str, port: u16) -> Site {
    serve_on(host, port, State::default()).await
}

/// Starts a server answering as `f` does for guests (`galleries.rs`), with `robots.txt` asking for `Crawl-delay: 1`.
pub async fn start_as(host: &str, f: Family) -> Site {
    start_as_on(host, 0, f).await
}

/// `start_as` on a fixed `port` (see `start_on`).
pub async fn start_as_on(host: &str, port: u16, f: Family) -> Site {
    let knobs = Knobs {
        robots: "User-agent: *\nCrawl-delay: 1\n".into(),
        ..Knobs::default()
    };
    serve_on(
        host,
        port,
        State {
            knobs,
            family: Some(f),
            ..State::default()
        },
    )
    .await
}

async fn serve_on(host: &str, port: u16, state: State) -> Site {
    let listener = TcpListener::bind((host, port)).await.expect("the fake site binds");
    let port = listener.local_addr().expect("a bound address").port();
    let state = Arc::new(Mutex::new(state));
    let shared = state.clone();
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            tokio::spawn(serve(sock, shared.clone(), port));
        }
    });
    Site {
        base: format!("http://{host}:{port}"),
        port,
        state,
    }
}

impl Site {
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    #[must_use]
    pub fn hits(&self) -> Vec<Hit> {
        lock(&self.state).hits.clone()
    }

    /// Requests to `path` (path and query, exact).
    #[must_use]
    pub fn hits_to(&self, path: &str) -> Vec<Hit> {
        self.hits().into_iter().filter(|h| h.path_and_query == path).collect()
    }

    /// The most requests the site was answering at the same time.
    #[must_use]
    pub fn max_in_flight(&self) -> usize {
        lock(&self.state).max_in_flight
    }

    /// Bytes `/huge-chunked` or the last `/sized/` picture got onto the wire before the client hung up.
    #[must_use]
    pub fn streamed(&self) -> u64 {
        lock(&self.state).streamed
    }

    pub fn set(&self, f: impl FnOnce(&mut Knobs)) {
        f(&mut lock(&self.state).knobs);
    }

    /// `fault` for the next `times` requests whose path and query start with `prefix` (`None`: every one), after
    /// any set before it are used up. Each request is still counted in `hits`.
    pub fn fault(&self, prefix: &str, fault: Fault, times: Option<usize>) {
        lock(&self.state).faults.push(faults::Rule {
            prefix: prefix.to_string(),
            fault,
            left: times,
        });
    }

    /// The site behaves again: every fault set is dropped.
    pub fn clear_faults(&self) {
        lock(&self.state).faults.clear();
    }
}

struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    /// The `Content-Length` sent when it isn't the body's: more than is sent is a body cut off.
    declared: Option<usize>,
    /// Send this many bytes of the body, wait, then the rest.
    pause: Option<(usize, Duration)>,
}

fn reply(status: u16, body: impl Into<Vec<u8>>) -> Reply {
    Reply {
        status,
        headers: vec![],
        body: body.into(),
        declared: None,
        pause: None,
    }
}

fn typed(body: Vec<u8>, mime: &str) -> Reply {
    let mut r = reply(200, body);
    r.headers.push(("Content-Type", mime.into()));
    r
}

fn redirect(to: String) -> Reply {
    Reply {
        status: 302,
        headers: vec![("Location", to)],
        body: vec![],
        declared: None,
        pause: None,
    }
}

fn html(title: &str) -> Reply {
    let mut r = reply(
        200,
        format!("<!doctype html><html><head><title>{title}</title></head><body><h1>{title}</h1></body></html>"),
    );
    r.headers.push(("Content-Type", "text/html; charset=utf-8".into()));
    r
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        410 => "Gone",
        416 => "Range Not Satisfiable",
        302 => "Found",
        204 => "No Content",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "",
    }
}

/// Reads one request head; `None` when the client went away or sent nonsense.
async fn read_head(sock: &mut TcpStream) -> Option<(String, Vec<(String, String)>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 || buf.len() > 64 * 1024 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = text.split("\r\n");
    let target = lines.next()?.split(' ').nth(1)?.to_string();
    let headers = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    Some((target, headers))
}

#[allow(clippy::too_many_lines)] // one request, its special bodies in order
async fn serve(mut sock: TcpStream, state: Arc<Mutex<State>>, port: u16) {
    let Some((path, headers)) = read_head(&mut sock).await else {
        return;
    };
    let (knobs, count, family, fault) = {
        let mut st = lock(&state);
        let fault = faults::take(&mut st.faults, &path);
        let count = {
            let c = st.counts.entry(path.clone()).or_default();
            *c += 1;
            *c
        };
        st.in_flight += 1;
        st.max_in_flight = st.max_in_flight.max(st.in_flight);
        st.hits.push(Hit {
            path_and_query: path.clone(),
            headers: headers.clone(),
            at: Instant::now(),
        });
        (st.knobs.clone(), count, st.family, fault)
    };
    if faults::before(&mut sock, fault.as_ref()).await {
        lock(&state).in_flight -= 1;
        return;
    }
    let r = if let Some(r) = fault.as_ref().and_then(faults::status) {
        r
    } else if count == 1 && knobs.fail_once.contains(&path) {
        reply(502, "Bad Gateway")
    } else if count == 1 && knobs.missing_once.contains(&path) {
        reply(404, "not found")
    } else if let Some(f) = family {
        if path == "/robots.txt" {
            reply(200, knobs.robots.clone())
        } else {
            // off the async workers, as a gallery's pictures are drawn
            let (p, k) = (path.clone(), knobs.clone());
            tokio::task::spawn_blocking(move || galleries::route(f, &p, &k).unwrap_or_else(|| reply(404, "not found")))
                .await
                .unwrap_or_else(|_| reply(500, "the fake site failed"))
        }
    } else {
        match favourites(&path, &state, &knobs).await {
            Some(r) => r,
            None => route(&path, &headers, &knobs, count, port).await,
        }
    };
    let mut out = format!("HTTP/1.1 {} {}\r\nConnection: close\r\n", r.status, reason(r.status));
    for (n, v) in &r.headers {
        out.push_str(&format!("{n}: {v}\r\n"));
    }
    if path == "/stall" {
        // a promised body that never comes
        out.push_str("Content-Length: 100\r\n\r\n");
        let _ = sock.write_all(out.as_bytes()).await;
        lock(&state).in_flight -= 1;
        std::future::pending::<()>().await;
    }
    if path == "/huge-chunked" {
        // a picture with no length that never ends: written until the client hangs up
        out.push_str("Content-Type: image/jpeg\r\nTransfer-Encoding: chunked\r\n\r\n");
        let mut ok = sock.write_all(out.as_bytes()).await.is_ok();
        let chunk = vec![0u8; 64 << 10];
        let mut sent = 0u64;
        while ok && sent < 1 << 30 {
            let mut piece = format!("{:x}\r\n", chunk.len()).into_bytes();
            piece.extend_from_slice(&chunk);
            piece.extend_from_slice(b"\r\n");
            ok = sock.write_all(&piece).await.is_ok();
            if ok {
                sent += chunk.len() as u64;
                lock(&state).streamed = sent;
            }
        }
        lock(&state).in_flight -= 1;
        return;
    }
    if path.starts_with("/sized/") && r.status == 200 {
        send_sized(sock, out, &r.body, &state).await;
        return;
    }
    out.push_str(&format!(
        "Content-Length: {}\r\n\r\n",
        r.declared.unwrap_or(r.body.len())
    ));
    let mut bytes = out.into_bytes();
    if let Some(f @ (Fault::ResetAfter(_) | Fault::Trickle { .. })) = fault {
        faults::send(sock, bytes, &r.body, &f).await;
        lock(&state).in_flight -= 1;
        return;
    }
    let (now, later) = r
        .body
        .split_at(r.pause.map_or(r.body.len(), |(n, _)| n.min(r.body.len())));
    bytes.extend_from_slice(now);
    let mut ok = sock.write_all(&bytes).await.is_ok();
    if let Some((_, wait)) = r.pause {
        let _ = sock.flush().await;
        tokio::time::sleep(wait).await;
        ok = ok && sock.write_all(later).await.is_ok();
    }
    let _ = ok;
    let _ = sock.shutdown().await;
    lock(&state).in_flight -= 1;
}

async fn route(path: &str, headers: &[(String, String)], knobs: &Knobs, count: usize, port: u16) -> Reply {
    let bare = path.split('?').next().unwrap_or(path);
    if bare == "/robots.txt" {
        return reply(200, knobs.robots.clone());
    }
    if let Some(text) = knobs.pages.get(path) {
        if text.starts_with(['{', '[']) {
            return json_reply(200, text.clone());
        }
        let mut r = reply(200, text.clone());
        r.headers.push(("Content-Type", "text/html; charset=utf-8".into()));
        return r;
    }
    if let Some(body) = knobs.files.get(path) {
        return typed(body.clone(), "application/octet-stream");
    }
    if let Some(to) = knobs.redirects.get(path) {
        return redirect(to.clone());
    }
    if bare == LATEST_RELEASE {
        return latest_release(&knobs.release);
    }
    if let Some(n) = bare.strip_prefix("/page/") {
        return html(&format!("Page {n}"));
    }
    if bare.starts_with("/slow/") {
        tokio::time::sleep(knobs.slow).await;
        return reply(200, vec![0u8; 64]);
    }
    if bare == "/busy" {
        if count > knobs.busy_times {
            return html("Busy no more");
        }
        let mut r = reply(429, "slow down");
        if let Some(v) = &knobs.retry_after {
            r.headers.push(("Retry-After", v.clone()));
        }
        return r;
    }
    // a members-only gallery: guests are sent to the sign-in page (`/login`, the album site's)
    if bare.starts_with("/members/") {
        return redirect("/login".into());
    }
    if let Some(n) = bare.strip_prefix("/redir/") {
        return match n.parse::<u32>() {
            Ok(0) => html("Arrived"),
            Ok(n) => redirect(format!("/redir/{}", n - 1)),
            Err(_) => reply(404, "no"),
        };
    }
    if let Some(r) = album(path, &knobs.album) {
        return r;
    }
    if let Some(mut r) = gallery(path, headers).await {
        if let Some(c) = &knobs.set_cookie
            && r.headers.iter().any(|(n, v)| *n == "Content-Type" && v == "text/html")
        {
            r.headers.push(("Set-Cookie", c.clone()));
        }
        return match knobs.trickle {
            Some(wait) if bare.starts_with("/p/") && r.status == 200 => trickled(r, bare, headers, wait),
            _ => r,
        };
    }
    if let Some(r) = grown(path, knobs) {
        return r;
    }
    if let Some(r) = pictures(bare, headers, knobs, count) {
        return r;
    }
    match bare {
        "/to-private" => redirect("http://10.0.0.1/x".into()),
        "/to-loopback2" => redirect(format!("http://127.0.0.2:{port}/page/1")),
        // `/to-thumb` says "thumb" itself, so it's refused before asking; `/to-tiny` only leads to one
        "/to-thumb" | "/to-tiny" => redirect("/images/thumbs/x.jpg".into()),
        "/stall" => reply(200, ""),
        "/cookie" => {
            let mut r = html("Cookie");
            r.headers.push(("Set-Cookie", "sid=SECRETVALUE; Path=/".into()));
            r
        }
        "/echo" => reply(
            200,
            headers.iter().map(|(n, v)| format!("{n}: {v}\n")).collect::<String>(),
        ),
        "/never" => std::future::pending().await,
        // one byte past the client's 20 MB page cap
        "/huge" => html(&"a".repeat((20 << 20) + 1)),
        // the site refuses its thumbnails and counts them against you
        _ if bare.starts_with("/images/thumbs/") => reply(403, "no thumbnails"),
        _ => reply(404, "not found"),
    }
}

// --- the generic album site (`Knobs::album`) ------------------------------------------------------------

fn json_reply(status: u16, body: String) -> Reply {
    let mut r = reply(status, body);
    r.headers.push(("Content-Type", "application/json".into()));
    r
}

/// The album site's answer, `None` for any other address.
#[allow(clippy::too_many_lines)] // one route table, as `gallery`'s
fn album(target: &str, a: &Album) -> Option<Reply> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let param = |name: &str| {
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if path.starts_with("/samples/") || path.starts_with("/thumbs/") {
        return Some(reply(403, "never asked for"));
    }
    if path == "/login" {
        let mut r = html("Log in");
        r.status = a.login_status.unwrap_or(200);
        return Some(r);
    }
    let per = a.per_page.max(1);
    if path == "/albums" {
        let links: String = (1..=a.listed)
            .map(|n| format!(r#"<a class="album" href="/album/{n}">Album {n}</a>"#))
            .collect();
        return Some(page(format!(
            r#"<nav><a href="/">Home</a></nav><div class="albums">{links}</div>"#
        )));
    }
    if let Some(rest) = path.strip_prefix("/api/album/") {
        let n = number(rest.strip_suffix("/photos")?)?;
        if let Some(to) = &a.api_redirect {
            return Some(redirect(to.clone()));
        }
        if a.api_captcha {
            let mut r = reply(403, CAPTCHA);
            r.headers.push(("Content-Type", "text/html".into()));
            return Some(r);
        }
        if let Some(status) = a.api_status {
            return Some(json_reply(status, r#"{"error":"no guests"}"#.into()));
        }
        let start = if let Some(o) = param("offset") {
            number(&o)?
        } else if let Some(c) = param("cursor") {
            if c.is_empty() { 0 } else { number(c.strip_prefix('c')?)? }
        } else {
            param("page").map_or(Some(1), |p| number(&p))?.saturating_sub(1) * per
        };
        if start >= n
            && start > 0
            && let Some(status) = a.past_end
        {
            return Some(json_reply(status, r#"{"error":"past the end"}"#.into()));
        }
        let end = start.saturating_add(per).min(n);
        let photos: Vec<String> = (start..end)
            .map(|i| {
                let full = if a.no_full {
                    String::new()
                } else {
                    format!(r#""file_url":"/p/album{n}-{i}-800-0.{}","#, FORMATS[(i % 3) as usize])
                };
                format!(
                    r#"{{"id":"{n}-{i}","title":"Photo {i}",{full}"sample_url":"/samples/album{n}-{i}.jpg","preview_url":"/thumbs/album{n}-{i}.jpg"}}"#
                )
            })
            .collect();
        let next = if a.cursor_loop {
            format!(r#""c{per}""#)
        } else if end < n {
            format!(r#""c{end}""#)
        } else {
            "null".into()
        };
        return Some(json_reply(
            200,
            format!(r#"{{"photos":[{}],"next":{next}}}"#, photos.join(",")),
        ));
    }
    if let Some(rest) = path.strip_prefix("/album/") {
        let n = number(rest)?;
        let k = param("page").map_or(Some(1), |p| number(&p))?.max(1);
        let start = (k - 1) * per;
        let end = start.saturating_add(per).min(n);
        let links: String = (start..end)
            .map(|i| format!(r#"<a class="photo" href="/photo/a{n}-{i}"><img src="/thumbs/album{n}-{i}.jpg"></a>"#))
            .collect();
        let next = if let Some(h) = &a.next_href {
            format!(r#"<a rel="next" href="{h}">Next</a>"#)
        } else if end < n {
            format!(r#"<a rel="next" href="/album/{n}?page={}">Next</a>"#, k + 1)
        } else {
            String::new()
        };
        return Some(page(format!(
            r#"<h1 class="title">Album {n}</h1><div class="photos">{links}</div>{next}"#
        )));
    }
    if let Some(rest) = path.strip_prefix("/photo/a") {
        let (n, i) = rest.split_once('-')?;
        let (n, i) = (number(n)?, number(i)?);
        return Some(page(format!(
            r#"<img id="full" src="/p/album{n}-{i}-800-0.{}">"#,
            FORMATS[(i % 3) as usize]
        )));
    }
    None
}

// --- a gallery that grows (`Knobs::grow`) ----------------------------------------------------------------

/// `/grow/<seed>-<n>[?page=k]` and its slideshow pages `/grows/<seed>-<n>/<k>/<i>`; `None` for any other address.
fn grown(target: &str, knobs: &Knobs) -> Option<Reply> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (slides, rest) = match path.strip_prefix("/grow/") {
        Some(r) => (false, r),
        None => (true, path.strip_prefix("/grows/")?),
    };
    let (id, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let (seed, n) = id.split_once('-')?;
    let n = number(n)?;
    if !is_seed(seed) {
        return None;
    }
    let g = &knobs.grow;
    if g.fail && !slides {
        return Some(reply(500, "broken"));
    }
    let ids: Vec<u32> = (0..g.prepend.min(1000))
        .rev()
        .map(|k| 1000 + k)
        .chain(0..n.saturating_add(g.append).min(1000))
        .collect();
    let pages: Vec<&[u32]> = ids.chunks(GROW_PAGE).collect();
    let ext = |i: u32| FORMATS[(i % 3) as usize];
    let k = if slides {
        tail.split('/').next().and_then(number)?
    } else {
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == "page")
            .map_or(Some(0), |(_, v)| number(&v))?
    };
    if !slides && g.fail_from.is_some_and(|f| k >= f) {
        return Some(reply(500, "broken"));
    }
    let on = pages.get(k as usize).copied().unwrap_or(&[]);
    let body = if slides {
        let imgs: String = on
            .iter()
            .map(|i| format!(r#"<img src="/p/{seed}-{i}-800-0.{}">"#, ext(*i)))
            .collect();
        format!(r#"<div id="slideshow">{imgs}</div>"#)
    } else {
        let thumbs: String = on
            .iter()
            .map(|i| {
                format!(
                    r#"<a href="/grows/{id}/{k}/{i}"><img src="/t/{seed}-{i}.{}"></a>"#,
                    ext(*i)
                )
            })
            .collect();
        let next = if (k as usize) + 1 < pages.len() {
            format!(r#"<a href="/grow/{id}?page={}">Next</a>"#, k + 1)
        } else {
            String::new()
        };
        format!(r#"<h1>Growing {seed}</h1><div id="gallery">{thumbs}</div>{next}"#)
    };
    Some(page(body))
}

// --- favourites folders and organizers --------------------------------------------------------------------
//
// A favourites folder (/showfavorites.php?userid=<n>&folderid=1, two pages by page=) of photos /photo/<n>0<k>, whose
// pages link their gallery: photos 1 and 2 are in gallery n (as /gallery/n/first and /gallery.php?gid=n), 3 in n+1
// (gallery.php), 4 in n+2 and 5 in n+3. folderid=slow: each photo page takes `photo_delay`. folderid=captcha: photos
// 1-3 are each a captcha until /solve-captcha?n=<n>, and photo 5 is gone (404) the first time it is asked for. An
// list=<m> is another list (photos as user <userid><m>'s). folderid=overstated: its pager offers 5 pages, photos only on the first 2 (the rest empty, no captcha).
// folderid=hole: 3 pages, the second empty and the third with photos 4 and 5. An
// organizer (/organizer/<n>/name, pages from 0 by page=): galleries n and n+1, then n+2 on its second page.

/// A site's own captcha, answered with 200 in place of the page.
const CAPTCHA: &str =
    r#"<form><div class="g-recaptcha" data-sitekey="x"></div><p>Please prove you are human</p></form>"#;

/// A favourites folder's page (`/showfavorites.php`).
fn folder_page(param: &dyn Fn(&str) -> Option<String>, knobs: &Knobs) -> Reply {
    // list=<m>: another list of the user's, its photos those of user <userid><m>
    let (user, list, f) = (
        param("userid").unwrap_or_default(),
        param("list").unwrap_or_default(),
        param("folderid").unwrap_or_default(),
    );
    let n = format!("{user}{list}");
    let also = if list.is_empty() {
        String::new()
    } else {
        format!("&list={list}")
    };
    let at = param("page").as_deref().and_then(number).unwrap_or(1);
    let second = at == 2;
    if second && knobs.folder_captcha {
        return page(CAPTCHA.into());
    }
    // overstated: its pager offers 5 pages, photos only on the first 2; hole: page 2 of 3 shows none
    let count = match f.as_str() {
        "overstated" => 5,
        "hole" => 3,
        _ => 2,
    };
    let photos: &[u32] = match (f.as_str(), at) {
        _ if knobs.folder_empty => &[],
        ("overstated", 2) | ("hole", 3) => &[4, 5],
        ("overstated" | "hole", k) if k > 1 => &[],
        (_, 2) => &[4, 5],
        _ => &[1, 2, 3],
    };
    let how = if f == "slow" || f == "captcha" {
        format!("?{f}=1")
    } else {
        String::new()
    };
    let links: String = photos
        .iter()
        .map(|k| format!(r#"<a href="/photo/{n}0{k}{how}"><img src="/images/thumbs/{n}-{k}.jpg"></a>"#))
        .collect();
    let more: String = (2..=count)
        .map(|p| format!(r#" <a href="?userid={user}&folderid={f}{also}&page={p}">{p}</a>"#))
        .collect();
    let pages = format!(r#"<a href="?userid={user}&folderid={f}{also}">1</a>{more}"#);
    page(format!("<div>{links}</div>{pages}"))
}

async fn favourites(target: &str, state: &Mutex<State>, knobs: &Knobs) -> Option<Reply> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let param = |name: &str| {
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if path == "/solve-captcha" {
        if let Some(n) = param("n").as_deref().and_then(number) {
            lock(state).solved.insert(n);
        }
        return Some(reply(204, ""));
    }
    if path == "/showfavorites.php" {
        return Some(folder_page(&param, knobs));
    }
    if let Some(rest) = path.strip_prefix("/organizer/") {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let n = number(&rest[..digits])?;
        let links = if param("page").as_deref() != Some("1") && knobs.organizer_galleries > 0 {
            (0..knobs.organizer_galleries)
                .map(|i| {
                    let title = knobs
                        .organizer_titles
                        .get(i as usize)
                        .cloned()
                        .unwrap_or(format!("Gallery {i}"));
                    format!(r#"<a href="/gallery/{}">{title}</a>"#, n + i)
                })
                .collect()
        } else if param("page").as_deref() == Some("1") {
            let more: String = (0..knobs.grow.organizer)
                .map(|i| format!(r#"<a href="/gallery/{}">More {i}</a>"#, n + 3 + i))
                .collect();
            format!(r#"<a href="/gallery/{}">Third</a>{more}"#, n + 2)
        } else {
            format!(
                r#"<a href="/gallery/{n}">First</a><a href="/gallery/{}">Second</a>"#,
                n + 1
            )
        };
        // titled galleries are a one-page organizer: its second page would list "Third" again
        let next = if knobs.organizer_titles.is_empty() {
            format!(r#"<a href="/organizer/{n}?page=1">2</a>"#)
        } else {
            String::new()
        };
        return Some(page(format!("<div>{links}</div>{next}")));
    }
    // /photo/<n>0<k>: the last digit is k, the 0 before it splits it from n
    let rest = path.strip_prefix("/photo/")?;
    let (head, k) = rest.split_at_checked(rest.len().checked_sub(1)?)?;
    let (n, k) = (number(head.strip_suffix('0')?)?, number(k)?);
    if param("slow").is_some() {
        tokio::time::sleep(knobs.photo_delay).await;
    }
    let captcha = param("captcha").is_some();
    if captcha && k <= 3 && !lock(state).solved.contains(&n) {
        return Some(page(CAPTCHA.into()));
    }
    if captcha && k == 5 && lock(state).gone.insert(n) {
        return Some(reply(404, ""));
    }
    let link = match k {
        1 => format!(r#"<a href="/gallery/{n}/first">First gallery</a>"#),
        2 => format!(r#"<a href="/gallery.php?gid={n}">its gallery</a>"#),
        3 => format!(r#"<a href="/gallery.php?gid={}"></a>"#, n + 1),
        4 => format!(r#"<a href="/gallery/{}"></a>"#, n + 2),
        5 => format!(r#"<a href="/gallery/{}"></a>"#, n + 3),
        _ => String::new(),
    };
    Some(page(format!(r#"<img src="/images/full/{n}-{k}.jpg">{link}"#)))
}

// --- single pictures: resuming, limits, refusals ----------------------------------------------------------

/// `/r/<id>`'s whole file for an `ETag`: 300 KB that differ with it.
#[must_use]
pub fn resumable_body(etag: &str) -> Vec<u8> {
    let seed = etag
        .bytes()
        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    (0..300u32 << 10)
        .map(|i| (i.wrapping_mul(2_654_435_761) ^ seed).to_le_bytes()[1])
        .collect()
}

/// An EXIF block (`Exif\0\0` + big-endian TIFF) holding only an Orientation.
fn exif(orientation: u16) -> Vec<u8> {
    let mut t: Vec<u8> = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();
    t.extend_from_slice(&1u16.to_be_bytes());
    t.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1]);
    t.extend_from_slice(&orientation.to_be_bytes());
    t.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    t
}

/// A JPEG with an APP1 EXIF segment right after SOI.
fn with_exif(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let body = exif(orientation);
    let len = u16::try_from(body.len() + 2).expect("a short segment");
    let mut out = jpeg[..2].to_vec();
    out.extend_from_slice(&[0xff, 0xe1]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// `/r/<id>`: cut after 100 KB on the first request; later ones honour `Range` + `If-Range`.
fn resumable(headers: &[(String, String)], knobs: &Knobs, count: usize) -> Reply {
    let body = resumable_body(&knobs.etag);
    let header = |name: &str| headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
    let etag = if knobs.weak_etag {
        format!("W/{}", knobs.etag)
    } else {
        knobs.etag.clone()
    };
    let mut r = typed(body.clone(), "image/x-test");
    r.headers.push(("ETag", etag));
    if knobs.unasked_206 && header("range").is_none() {
        r.status = 206;
        r.headers
            .push(("Content-Range", format!("bytes 0-{}/{}", body.len() - 1, body.len())));
        return r;
    }
    if count == 1 {
        r.declared = Some(body.len());
        r.body.truncate(100 << 10);
        return r;
    }
    let start = header("range")
        .and_then(|v| v.strip_prefix("bytes="))
        .and_then(|v| v.strip_suffix('-'))
        .and_then(|v| v.parse::<usize>().ok());
    let Some(start) = start else { return r };
    if knobs.range_416 {
        return reply(416, "");
    }
    if knobs.weak_etag || header("if-range") != Some(knobs.etag.as_str()) {
        return r; // changed: the whole new file
    }
    let from = if knobs.wrong_range { start + 1 } else { start }.min(body.len());
    r.status = 206;
    r.body = body[from..].to_vec();
    r.headers.push((
        "Content-Range",
        format!("bytes {from}-{}/{}", body.len() - 1, body.len()),
    ));
    r
}

/// A `/p/` picture sent in two halves (`Knobs::trickle`), with an `ETag` from its address, and only the rest when a
/// `Range` asks for it with that `ETag`.
fn trickled(mut r: Reply, path: &str, headers: &[(String, String)], wait: Duration) -> Reply {
    let header = |name: &str| headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
    let etag = format!("\"{}\"", path.trim_start_matches('/').replace('/', "-"));
    let start = header("range")
        .and_then(|v| v.strip_prefix("bytes="))
        .and_then(|v| v.strip_suffix('-'))
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|s| *s < r.body.len() && header("if-range") == Some(etag.as_str()));
    r.headers.push(("ETag", etag));
    if let Some(from) = start {
        let len = r.body.len();
        r.status = 206;
        r.body = r.body[from..].to_vec();
        r.headers
            .push(("Content-Range", format!("bytes {from}-{}/{len}", len - 1)));
    } else {
        r.pause = Some((r.body.len() / 2, wait));
    }
    r
}

/// Single pictures for the download tests; `None` when the address isn't one of them.
fn pictures(path: &str, headers: &[(String, String)], knobs: &Knobs, count: usize) -> Option<Reply> {
    if path.starts_with("/r/") {
        return Some(resumable(headers, knobs, count));
    }
    if let Some(x) = path.strip_prefix("/full/").and_then(|x| x.strip_suffix(".jpg")) {
        return Some(redirect(format!("/mini/{x}.jpg")));
    }
    if let Some(r) = sized(path) {
        return Some(r);
    }
    if path.starts_with("/mini/") {
        return Some(typed(picture("mini", 0, 120), "image/jpeg"));
    }
    // two gallery pages whose "Next" links lead to each other
    if let Some(k) = path.strip_prefix("/cycle/").and_then(number).filter(|k| *k < 2) {
        let links: String = (0..2)
            .map(|i| {
                format!(
                    r#"<a href="/s/cyc{k}-2-800-0/{i}"><img src="/t/cyc{k}-{i}.{}"></a>"#,
                    FORMATS[i]
                )
            })
            .collect();
        return Some(page(format!(
            r#"<div id="gallery">{links}</div><a href="/cycle/{}">Next</a>"#,
            1 - k
        )));
    }
    // /w/<seed>: one picture whose full size only leads to a thumbnail: it waits for a later try
    if let Some(x) = path.strip_prefix("/w/").filter(|x| is_seed(x)) {
        return Some(page(format!(
            r#"<div id="gallery"><a href="/ws/{x}/0"><img src="/t/{x}-0.jpeg"></a></div>"#
        )));
    }
    if let Some(x) = path
        .strip_prefix("/ws/")
        .and_then(|x| x.strip_suffix("/0"))
        .filter(|x| is_seed(x))
    {
        return Some(page(format!(r#"<div id="slideshow"><img src="/full/{x}.jpg"></div>"#)));
    }
    // /exp/<seed>: one picture whose address is new on every read of its slideshow page (a token folder: 2, 3, …;
    // its file name stays the thumbnail's); the address read before any of them (1) has expired (410)
    if let Some(x) = path.strip_prefix("/exp/").filter(|x| is_seed(x)) {
        return Some(page(format!(
            r#"<div id="gallery"><a href="/exps/{x}/0"><img src="/t/{x}-0.jpeg"></a></div>"#
        )));
    }
    if let Some(x) = path
        .strip_prefix("/exps/")
        .and_then(|x| x.strip_suffix("/0"))
        .filter(|x| is_seed(x))
    {
        return Some(page(format!(
            r#"<div id="slideshow"><img src="/expp/{}/{x}-0.jpeg"></div>"#,
            count + 1
        )));
    }
    if let Some((n, x)) = path
        .strip_prefix("/expp/")
        .and_then(|x| x.strip_suffix("-0.jpeg"))
        .and_then(|x| x.split_once('/'))
    {
        return Some(if n == "1" {
            reply(410, "expired")
        } else {
            typed(picture(x, 0, 800), "image/jpeg")
        });
    }
    if let Some(x) = path.strip_prefix("/linkpage/").filter(|x| is_seed(x)) {
        return Some(page(format!(
            r#"<div id="slideshow"><img src="/p/{x}-0-800-0.jpeg"></div>"#
        )));
    }
    Some(match path {
        // says it is 101 MB, sends 1 MB and closes
        "/huge-picture" => {
            let mut r = typed(vec![0u8; 1 << 20], "image/jpeg");
            r.declared = Some(101 << 20);
            r
        }
        // streamed by `serve` itself
        "/huge-chunked" => reply(200, ""),
        "/gone" => reply(410, "gone"),
        "/forbidden" => reply(403, "forbidden"),
        "/captcha.jpg" => {
            let html = r#"<html><body><form><div class="g-recaptcha" data-sitekey="k"></div></form></body></html>"#;
            typed(html.into(), "text/html")
        }
        // a JPEG cut off on every request (its length says so: nothing is missing on the wire)
        "/cut.jpg" => {
            let mut whole = picture("cut", 0, 800);
            whole.truncate(whole.len() / 2);
            typed(whole, "image/jpeg")
        }
        // the clip padded past 1 MB, for the video size limit
        "/m/long.webm" => {
            let mut clip = CLIP.to_vec();
            clip.resize(3 << 19, 0);
            typed(clip, "video/webm")
        }
        // 800 × 600 stored sideways: EXIF orientation 6 turns it to 600 × 800
        "/exif6.jpg" => typed(with_exif(&picture("exif", 0, 800), 6), "image/jpeg"),
        // a 16 x 12 JPEG XL, as a server that knows the type sends it and as one that sends plain bytes
        "/small.jxl" => typed(SMALL_JXL.to_vec(), "image/jxl"),
        "/plain/small.jxl" => typed(SMALL_JXL.to_vec(), "application/octet-stream"),
        _ => return None,
    })
}

/// mezzotint-core's JPEG XL fixture (`tools/make-meta-fixtures.sh`).
const SMALL_JXL: &[u8] = include_bytes!("../../mezzotint-core/tests/fixtures/pictures/small.jxl");

// --- the gallery site ------------------------------------------------------------------------------------
//
// /g/<seed>-<n>-<width>-<delay> lists n thumbnails in #gallery, each linking to its slideshow page (/s/.../<i>),
// whose #slideshow holds every full-size picture. A seed always draws the same pictures. Every third picture is
// portrait, and formats rotate through JPEG, PNG and WebP; `delay` slows each picture down. /b/... is the same
// gallery behind a bot check until the `pass` cookie, which /pass sets (an "I'm a person" button).
// /v/<seed> is two pictures and a short video. A seed that starts with "broken" has a broken second picture.

const FORMATS: [&str; 3] = ["jpeg", "png", "webp"];

/// A bot check the client knows (Cloudflare's title).
const CHECK: &str = r#"<title>Just a moment...</title><p>Checking that you are a person.</p>
<button onclick="document.cookie = 'pass=1; path=/'; location.reload()">I'm a person</button>"#;

const CLIP: &[u8] = include_bytes!("../media/clip.webm");

/// Blocks of colour from a seeded generator (FNV-1a, then a mix), 8 × 6 RGB.
fn blocks(seed: &str, i: u32) -> Vec<u8> {
    let mut h: u32 = 2_166_136_261;
    for c in format!("{seed}/{i}").bytes() {
        h = (h ^ u32::from(c)).wrapping_mul(16_777_619);
    }
    (0..8 * 6 * 3u32)
        .map(|k| {
            h = (h ^ (h >> 15)).wrapping_mul(2_246_822_507) ^ k;
            h.to_le_bytes()[0]
        })
        .collect()
}

/// Picture `i` of `seed` at `width`, upscaled by nearest neighbour and encoded as JPEG / PNG / WebP in turn. Cached:
/// a seed always draws the same bytes. Width 120 is the thumbnail `/t/` serves.
#[must_use]
pub fn picture(seed: &str, i: u32, width: u32) -> Vec<u8> {
    use image::ImageEncoder;
    static CACHE: LazyLock<Mutex<HashMap<String, Vec<u8>>>> = LazyLock::new(Mutex::default);
    let key = format!("{seed}/{i}/{width}");
    if let Some(b) = CACHE.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
        return b.clone();
    }
    let (w, h) = if i % 3 == 2 { (6, 8) } else { (8, 6) };
    // Math.round(width * h / w)
    let height = (2 * width * h + w) / (2 * w);
    let small = image::RgbImage::from_raw(w, h, blocks(seed, i)).expect("8 × 6 × 3 bytes");
    let big = image::imageops::resize(&small, width, height, image::imageops::FilterType::Nearest);
    let mut out = Vec::new();
    let t = image::ExtendedColorType::Rgb8;
    match i % 3 {
        0 => image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).write_image(&big, width, height, t),
        1 => image::codecs::png::PngEncoder::new(&mut out).write_image(&big, width, height, t),
        // the image crate's WebP encoder is lossless only
        _ => image::codecs::webp::WebPEncoder::new_lossless(&mut out).write_image(&big, width, height, t),
    }
    .expect("encodes");
    CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, out.clone());
    out
}

/// `/sized/<w>x<h>.png`: a PNG of noise that size (big for its pixels), sent a piece at a time (`send_sized`).
fn sized(path: &str) -> Option<Reply> {
    let (w, h) = path.strip_prefix("/sized/")?.strip_suffix(".png")?.split_once('x')?;
    Some(match (number(w), number(h)) {
        (Some(w), Some(h)) if w > 0 && h > 0 && w * h <= 4 << 20 => typed(noise_png(w, h), "image/png"),
        _ => reply(404, "not found"),
    })
}

/// A `/sized/` picture a piece at a time, a little apart, and counted (`streamed`): a test sees how much was read
/// before the client hung up.
async fn send_sized(mut sock: TcpStream, mut head: String, body: &[u8], state: &Mutex<State>) {
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let mut ok = sock.write_all(head.as_bytes()).await.is_ok();
    let mut sent = 0u64;
    for piece in body.chunks(16 << 10) {
        ok = ok && sock.write_all(piece).await.is_ok();
        if !ok {
            break;
        }
        sent += piece.len() as u64;
        lock(state).streamed = sent;
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let _ = sock.shutdown().await;
    lock(state).in_flight -= 1;
}

/// A `width` × `height` PNG of noise: it hardly compresses, so its header is a small part of it.
#[must_use]
pub fn noise_png(width: u32, height: u32) -> Vec<u8> {
    use image::ImageEncoder;
    let mut h: u32 = 2_166_136_261;
    let pixels: Vec<u8> = (0..width * height * 3)
        .map(|k| {
            h = (h ^ (h >> 15)).wrapping_mul(2_246_822_507) ^ k;
            h.to_le_bytes()[1]
        })
        .collect();
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgb8)
        .expect("encodes");
    out
}

fn page(body: String) -> Reply {
    let mut r = reply(200, body);
    r.headers.push(("Content-Type", "text/html".into()));
    r
}

fn number(s: &str) -> Option<u32> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn is_seed(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// `<seed>-<n>-<width>-<delay>`.
fn gallery_id(id: &str) -> Option<(&str, u32, u32, u32)> {
    let mut parts = id.split('-');
    let (seed, count, width, delay) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || !is_seed(seed) {
        return None;
    }
    Some((seed, number(count)?, number(width)?, number(delay)?))
}

/// The gallery site's answer, `None` when the address isn't one of its.
#[allow(clippy::too_many_lines)] // one route table
async fn gallery(target: &str, headers: &[(String, String)]) -> Option<Reply> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let param = |name: &str| {
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    if path == "/pass" {
        let mut r = page("<p>Thanks</p>".into());
        r.headers.push(("Set-Cookie", "pass=1; Path=/".into()));
        return Some(r);
    }
    // behind the bot check: /b, /bs and /bp are /g, /s and /p
    let checked = ["/b/", "/bs/", "/bp/"].into_iter().find(|p| path.starts_with(p));
    let mut path = path.to_string();
    if let Some(prefix) = checked {
        let cookie = headers
            .iter()
            .find(|(n, _)| n == "cookie")
            .map_or("", |(_, v)| v.as_str());
        if !cookie.split(';').any(|c| c.trim() == "pass=1") {
            let mut r = reply(403, CHECK);
            r.headers.push(("Content-Type", "text/html".into()));
            return Some(r);
        }
        let to = match prefix {
            "/b/" => "/g/",
            "/bs/" => "/s/",
            _ => "/p/",
        };
        path = format!("{to}{}", &path[prefix.len()..]);
    }
    let b = if checked.is_some() { "b" } else { "" }; // links stay behind the check
    // /gallery/<n> (also /gallery/<n>/first and /gallery.php?gid=<n>): a two-picture gallery
    if path == "/gallery.php"
        && let Some(n) = param("gid").as_deref().and_then(number)
    {
        path = format!("/g/f{n}-2-800-0");
    }
    if let Some(rest) = path.strip_prefix("/gallery/") {
        let (n, tail) = rest.split_once('/').unwrap_or((rest, ""));
        if number(n).is_some() && tail.bytes().all(|c| c.is_ascii_lowercase()) {
            path = format!("/g/f{n}-2-800-0");
        }
    }
    let ext = |i: u32| FORMATS[(i % 3) as usize];
    if let Some((kind, rest)) = path
        .strip_prefix("/g/")
        .map(|r| ('g', r))
        .or(path.strip_prefix("/s/").map(|r| ('s', r)))
    {
        let id = match rest.split_once('/') {
            Some((id, i)) if number(i).is_some() => id,
            Some(_) => return None,
            None => rest,
        };
        let (seed, n, width, delay) = gallery_id(id)?;
        let ids = 0..n.min(10_000);
        let html = if kind == 'g' {
            let thumbs: String = ids
                .map(|i| {
                    format!(
                        r#"<a href="/{b}s/{seed}-{n}-{width}-{delay}/{i}"><img src="/t/{seed}-{i}.{}"></a>"#,
                        ext(i)
                    )
                })
                .collect();
            // ?title=: the gallery's name where the real gallery site shows it (a bold link in a table)
            let named = param("title").map_or(String::new(), |t| {
                format!(
                    r##"<div id="main"><center><p></p><p></p><p></p><table><tr><td></td><td><b><font><a href="#"><font>{t}</font></a></font></b></td></tr></table></center></div>"##
                )
            });
            format!(r#"{named}<h1>Gallery {seed}</h1><div id="gallery">{thumbs}</div>"#)
        } else {
            let slides: String = ids
                .map(|i| format!(r#"<img src="/{b}p/{seed}-{i}-{width}-{delay}.{}">"#, ext(i)))
                .collect();
            format!(r#"<div id="slideshow">{slides}</div>"#)
        };
        return Some(page(html));
    }
    if let Some(rest) = path.strip_prefix("/v/") {
        if !is_seed(rest) {
            return None;
        }
        let thumbs: String = (0..3)
            .map(|i| format!(r#"<a href="/vs/{rest}/{i}"><img src="/t/{rest}-{i}.{}"></a>"#, ext(i)))
            .collect();
        return Some(page(format!(r#"<div id="gallery">{thumbs}</div>"#)));
    }
    if let Some(rest) = path.strip_prefix("/vs/") {
        let seed = rest
            .split_once('/')
            .map_or(rest, |(s, i)| if number(i).is_some() { s } else { "" });
        if !is_seed(seed) {
            return None;
        }
        return Some(page(format!(
            r#"<div id="slideshow"><img src="/p/{seed}-0-800-0.jpeg"><img src="/p/{seed}-1-800-0.png">
           <video poster="/t/{seed}-2.webp" controls><source src="/m/clip.webm" type="video/webm"></video></div>"#
        )));
    }
    if path == "/m/clip.webm" {
        let mut r = reply(200, CLIP);
        r.headers.push(("Content-Type", "video/webm".into()));
        return Some(r);
    }
    // /t/<seed>-<i>.<ext> (120 px) and /p/<seed>-<i>-<width>-<delay>.<ext>
    let (kind, rest) = path
        .strip_prefix("/t/")
        .map(|r| ('t', r))
        .or(path.strip_prefix("/p/").map(|r| ('p', r)))?;
    let (name, extension) = rest.rsplit_once('.')?;
    if !FORMATS.contains(&extension) {
        return None;
    }
    let parts: Vec<&str> = name.split('-').collect();
    let (seed, i, width, delay) = match (kind, parts.as_slice()) {
        ('t', [seed, at]) => (*seed, number(at)?, 120, 0),
        ('p', [seed, at, width, delay]) => (*seed, number(at)?, number(width)?, number(delay)?),
        _ => return None,
    };
    if !is_seed(seed) || width == 0 || width > 4000 {
        return None;
    }
    if kind == 'p' && i == 1 && seed.starts_with("broken") {
        return Some(reply(404, ""));
    }
    tokio::time::sleep(Duration::from_millis(u64::from(delay))).await;
    // drawn off the async workers: a test's runtime often has one, and encoding pictures one after another on it
    // (about 130 ms each at 800 px) would make every download in a busy suite crawl
    let s = seed.to_string();
    let bytes = tokio::task::spawn_blocking(move || picture(&s, i, width))
        .await
        .unwrap_or_default();
    let mut r = reply(200, bytes);
    r.headers.push(("Content-Type", format!("image/{extension}")));
    Some(r)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn pictures_rotate_formats_and_sizes() {
        let p = |t: &'static str| async move { super::gallery(t, &[]).await.unwrap() };
        for (target, w, h) in [
            ("/p/a-0-800-0.jpeg", 800, 600),
            ("/p/a-1-800-0.png", 800, 600),
            ("/p/a-2-800-0.webp", 800, 1067),
            ("/t/a-3.jpeg", 120, 90),
        ] {
            let r = p(target).await;
            let img = image::load_from_memory(&r.body).unwrap();
            assert_eq!((img.width(), img.height()), (w, h), "{target}");
        }
        assert_eq!(p("/p/broken-1-800-0.png").await.status, 404);
        assert_eq!(p("/b/a-3-800-0").await.status, 403);
        let passed = super::gallery("/b/a-3-800-0", &[("cookie".into(), "pass=1".into())])
            .await
            .unwrap();
        assert!(
            String::from_utf8(passed.body)
                .unwrap()
                .contains(r#"href="/bs/a-3-800-0/0""#)
        );
    }

    #[tokio::test]
    async fn organizer_titles_name_its_galleries() {
        let state = std::sync::Mutex::new(super::State::default());
        let knobs = super::Knobs {
            organizer_galleries: 3,
            organizer_titles: vec!["Fuji".into(), "Waves".into()],
            ..super::Knobs::default()
        };
        let r = super::favourites("/organizer/5/name", &state, &knobs).await.unwrap();
        let body = String::from_utf8(r.body).unwrap();
        for link in [
            r#"<a href="/gallery/5">Fuji</a>"#,
            r#"<a href="/gallery/6">Waves</a>"#,
            r#"<a href="/gallery/7">Gallery 2</a>"#,
        ] {
            assert!(body.contains(link), "{link} in {body}");
        }
        assert!(!body.contains("page=1"), "one page: {body}");
    }
}
