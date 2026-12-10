//! The polite HTTP client against the local fake site, in real time with tiny gaps.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::cookies::{Jar, load};
use mezzotint_core::download::net::{
    GuardedResolver, Net, NetConfig, NetError, Refusal, Timeouts, UA, allow_from_env, captcha_sign, is_login_redirect,
    is_public,
};
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::{Kind, Stop};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

fn no_env(_: &str) -> Option<String> {
    None
}

/// Only the fake site's own addresses get through, so anything else proves the guard.
fn local_only(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST) || ip == IpAddr::V6(Ipv6Addr::LOCALHOST)
}

fn random() -> f64 {
    0.5
}

struct Setup {
    settings: Value,
    session: Option<(&'static str, Value)>,
    timeouts: Timeouts,
    allow: fn(IpAddr) -> bool,
}

impl Default for Setup {
    fn default() -> Self {
        Setup {
            settings: json!({ "pageDelayMs": 50, "imageDelayMs": 20 }),
            session: None,
            timeouts: Timeouts::default(),
            allow: local_only,
        }
    }
}

struct Env {
    _d: tempfile::TempDir,
    net: Net,
    jar: Arc<Jar>,
}

fn env(s: Setup) -> Env {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    write_stored(
        &data.join("test-downloads.json"),
        s.settings.to_string().as_bytes(),
        None,
    )
    .unwrap();
    if let Some((ua, cookie)) = s.session {
        std::fs::create_dir_all(data.join("sessions")).unwrap();
        let doc = json!({ "site": "127.0.0.1", "savedAt": "2026-01-01T00:00:00.000Z", "mode": "cookies",
                          "userAgent": ua, "cookies": [cookie] });
        write_stored(&data.join("sessions/127.0.0.1.json"), doc.to_string().as_bytes(), None).unwrap();
    }
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = read_settings(lib.paths(), None).unwrap();
    let jar = Arc::new(load(&lib, &no_env, d.path(), 1_700_000_000_000.0).unwrap());
    let net = Net::new(NetConfig {
        allow: s.allow,
        timeouts: s.timeouts,
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar: jar.clone(),
        random,
    })
    .unwrap();
    Env { _d: d, net, jar }
}

async fn page(net: &Net, site: &Site, path: &str) -> Result<String, NetError> {
    let r = net
        .polite_get(&site.url(path), Kind::Page, &Stop::new(), &[], false)
        .await?;
    r.text(&Stop::new()).await
}

async fn picture(net: &Net, url: &str) -> Result<u16, NetError> {
    let r = net.polite_get(url, Kind::Image, &Stop::new(), &[], true).await?;
    let status = r.status;
    r.text(&Stop::new()).await?;
    Ok(status)
}

fn gaps(site: &Site, prefix: &str) -> Vec<Duration> {
    let at: Vec<Instant> = site
        .hits()
        .iter()
        .filter(|h| h.path_and_query.starts_with(prefix))
        .map(|h| h.at)
        .collect();
    at.windows(2).map(|w| w[1] - w[0]).collect()
}

#[tokio::test]
async fn pages_one_at_a_time() {
    let site = start("127.0.0.1").await;
    let e = env(Setup::default());
    let (p1, p2, p3) = tokio::join!(
        page(&e.net, &site, "/page/1"),
        page(&e.net, &site, "/page/2"),
        page(&e.net, &site, "/page/3")
    );
    for r in [p1, p2, p3] {
        assert!(r.unwrap().contains("<h1>Page"));
    }
    assert_eq!(site.max_in_flight(), 1, "never two at once");
    let g = gaps(&site, "/page/");
    assert_eq!(g.len(), 2);
    assert!(g.iter().all(|g| *g >= Duration::from_micros(37_500)), "{g:?}");
}

#[tokio::test]
async fn pictures_at_once() {
    // a site set above the limit still gets at most 4
    for (limit, want) in [(None, 4), (Some(2), 2), (Some(8), 4)] {
        let site = start("127.0.0.1").await;
        let mut s = Setup::default();
        if let Some(n) = limit {
            s.settings["sites"] = json!({ "127.0.0.1": { "imageConcurrency": n } });
        }
        let e = env(s);
        let all = (0..8).map(|i| {
            let url = site.url(&format!("/slow/{i}"));
            let net = e.net.clone();
            async move { picture(&net, &url).await }
        });
        for r in futures_join(all).await {
            assert_eq!(r.unwrap(), 200);
        }
        assert_eq!(site.max_in_flight(), want, "limit {limit:?}");
    }
}

/// Runs futures at once and keeps their results in order.
async fn futures_join<F: std::future::Future + Send + 'static>(fs: impl Iterator<Item = F>) -> Vec<F::Output>
where
    F::Output: Send + 'static,
{
    let handles: Vec<_> = fs.map(tokio::spawn).collect();
    let mut out = Vec::new();
    for h in handles {
        out.push(h.await.unwrap());
    }
    out
}

#[tokio::test]
async fn crawl_delay_raises_gap() {
    let site = start("127.0.0.1").await;
    site.set(|k| k.robots = "User-agent: *\nCrawl-delay: 1\n".into());
    let e = env(Setup::default());
    page(&e.net, &site, "/page/1").await.unwrap();
    page(&e.net, &site, "/page/2").await.unwrap();
    let g = gaps(&site, "/page/");
    assert!(g[0] >= Duration::from_millis(750), "{g:?}");
    let t = Instant::now();
    picture(&e.net, &site.url("/slow/a")).await.unwrap();
    picture(&e.net, &site.url("/slow/b")).await.unwrap();
    // two 300 ms answers and a 20 ms gap: nowhere near the page's second
    assert!(t.elapsed() < Duration::from_millis(900), "{:?}", t.elapsed());
}

#[tokio::test]
async fn robots_blocks_pages() {
    let site = start("127.0.0.1").await;
    site.set(|k| k.robots = "User-agent: *\nDisallow: /page/\n".into());
    let e = env(Setup::default());
    let err = page(&e.net, &site, "/page/1").await.unwrap_err();
    assert_eq!(
        err,
        NetError::Blocked(
            "robots.txt asks scrapers to stay away from this page".into(),
            Refusal::Robots
        )
    );
    assert!(site.hits_to("/page/1").is_empty());
    // robots.txt is for pages: a picture under it still loads
    assert_eq!(picture(&e.net, &site.url("/page/2.jpg")).await.unwrap(), 200);
    assert_eq!(site.hits_to("/robots.txt").len(), 1, "one fetch per origin");
}

#[tokio::test]
async fn robots_read_up_to_500_kb() {
    let site = start("127.0.0.1").await;
    let padding = "# a very long robots.txt\n".repeat(25_000); // ~600 KB
    site.set(|k| k.robots = format!("User-agent: *\nDisallow: /page/1\n{padding}Disallow: /page/2\n"));
    let e = env(Setup::default());
    // the rules before the cap still hold; the ones past it are never read
    assert!(matches!(
        page(&e.net, &site, "/page/1").await,
        Err(NetError::Blocked(..))
    ));
    assert!(page(&e.net, &site, "/page/2").await.unwrap().contains("<h1>Page"));
}

#[tokio::test]
async fn retry_after_pushes_host_back() {
    let site = start("127.0.0.1").await;
    site.set(|k| k.retry_after = Some("1".into()));
    let e = env(Setup::default());
    let net = e.net.clone();
    let busy_url = site.url("/busy");
    let busy = tokio::spawn(async move { net.polite_get(&busy_url, Kind::Page, &Stop::new(), &[], false).await });
    // a picture asked once the first 429 is in waits for the host too
    while site.hits_to("/busy").is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    picture(&e.net, &site.url("/slow/meanwhile")).await.unwrap();
    let r = busy.await.unwrap().unwrap();
    assert_eq!(r.status, 200, "the third try");
    let busy = site.hits_to("/busy");
    assert_eq!(busy.len(), 3);
    assert!(busy[1].at - busy[0].at >= Duration::from_secs(1));
    let pic = site.hits_to("/slow/meanwhile")[0].at;
    assert!(pic - busy[0].at >= Duration::from_secs(1), "the picture waited too");
}

#[tokio::test]
async fn retry_after_two_retries_then_the_answer() {
    // three 429s: two retries, then the 429 itself
    let site = start("127.0.0.1").await;
    site.set(|k| {
        k.retry_after = Some("0".into()); // at least 1 s, as the reference rounds up
        k.busy_times = 3;
    });
    let e = env(Setup::default());
    let r = e
        .net
        .polite_get(&site.url("/busy"), Kind::Image, &Stop::new(), &[], true)
        .await
        .unwrap();
    assert_eq!(r.status, 429);
    assert_eq!(site.hits_to("/busy").len(), 3);
}

#[tokio::test]
async fn private_redirect_refused() {
    let site = start("127.0.0.1").await;
    let e = env(Setup::default());
    for path in ["/to-private", "/to-loopback2"] {
        let err = page(&e.net, &site, path).await.unwrap_err();
        assert!(
            matches!(&err, NetError::Blocked(m, _) if m.ends_with("is on a private network. Mezzotint only downloads from the public internet")),
            "{path}: {err:?}"
        );
    }
    // 127.0.0.2 isn't listened on: a connection would have been a network error, not Blocked
    let err = page(&e.net, &site, "/to-loopback2").await.unwrap_err();
    assert!(matches!(err, NetError::Blocked(m, _) if m.starts_with("127.0.0.2 ")));
}

#[tokio::test]
async fn private_literal_refused() {
    let e = env(Setup::default());
    let t = Instant::now();
    let err = picture(&e.net, "http://10.0.0.1/").await.unwrap_err();
    assert_eq!(
        err,
        NetError::Blocked(
            "10.0.0.1 is on a private network. Mezzotint only downloads from the public internet".into(),
            Refusal::Other
        )
    );
    assert!(t.elapsed() < Duration::from_millis(200), "refused before connecting");
    let err = picture(&e.net, "http://[fe80::1]/a.jpg").await.unwrap_err();
    assert!(matches!(err, NetError::Blocked(m, _) if m.starts_with("[fe80::1] ")));
}

fn fake_lookup(_: String) -> std::pin::Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>> {
    Box::pin(async {
        Ok(vec![
            SocketAddr::from(([1, 2, 3, 4], 0)),
            SocketAddr::from(([192, 168, 1, 1], 0)),
        ])
    })
}

fn public_lookup(_: String) -> std::pin::Pin<Box<dyn Future<Output = std::io::Result<Vec<SocketAddr>>> + Send>> {
    Box::pin(async { Ok(vec![SocketAddr::from(([1, 2, 3, 4], 0))]) })
}

#[tokio::test]
async fn resolver_refuses_private() {
    let err = GuardedResolver::with_lookup(is_public, fake_lookup)
        .resolve_host("mixed.test")
        .await
        .unwrap_err();
    assert_eq!(
        err,
        NetError::Blocked(
            "mixed.test is on a private network. Mezzotint only downloads from the public internet".into(),
            Refusal::Other
        )
    );
    let ok = GuardedResolver::with_lookup(is_public, public_lookup)
        .resolve_host("public.test")
        .await
        .unwrap();
    assert_eq!(ok, vec![SocketAddr::from(([1, 2, 3, 4], 0))]);
    // and the client really resolves through it: a name for the loopback is refused by the public-only guard
    let site = start("127.0.0.1").await;
    let e = env(Setup {
        allow: is_public,
        ..Setup::default()
    });
    let url = format!("http://localhost:{}/page/1", site.port);
    let err = picture(&e.net, &url).await.unwrap_err();
    assert!(
        matches!(&err, NetError::Blocked(m, _) if m.starts_with("localhost ")),
        "{err:?}"
    );
    assert!(site.hits().is_empty());
}

#[test]
fn is_public_table() {
    let v4 = |s: &str| is_public(s.parse().unwrap());
    // each range's first and last address, and its neighbours outside
    for (first, last, before, after) in [
        ("0.0.0.0", "0.255.255.255", None, Some("1.0.0.0")),
        ("10.0.0.0", "10.255.255.255", Some("9.255.255.255"), Some("11.0.0.0")),
        (
            "100.64.0.0",
            "100.127.255.255",
            Some("100.63.255.255"),
            Some("100.128.0.0"),
        ),
        (
            "127.0.0.0",
            "127.255.255.255",
            Some("126.255.255.255"),
            Some("128.0.0.0"),
        ),
        (
            "169.254.0.0",
            "169.254.255.255",
            Some("169.253.255.255"),
            Some("169.255.0.0"),
        ),
        (
            "172.16.0.0",
            "172.31.255.255",
            Some("172.15.255.255"),
            Some("172.32.0.0"),
        ),
        ("192.0.0.0", "192.0.0.255", Some("191.255.255.255"), Some("192.0.1.0")),
        (
            "192.168.0.0",
            "192.168.255.255",
            Some("192.167.255.255"),
            Some("192.169.0.0"),
        ),
        (
            "198.18.0.0",
            "198.19.255.255",
            Some("198.17.255.255"),
            Some("198.20.0.0"),
        ),
        ("224.0.0.0", "255.255.255.255", Some("223.255.255.255"), None),
        ("::", "::1", None, None),
        (
            "fc00::",
            "fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            Some("fbff:ffff:ffff:ffff:ffff:ffff:ffff:ffff"),
            Some("fe00::"),
        ),
        (
            "fe80::",
            "febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            Some("fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff"),
            None, // fec0:: is site-local, below
        ),
        ("fec0::", "feff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", None, None),
        (
            "2001::", // Teredo, whose IPv4 address is scrambled in: refused whole
            "2001:0:ffff:ffff:ffff:ffff:ffff:ffff",
            Some("2000:ffff:ffff:ffff:ffff:ffff:ffff:ffff"),
            Some("2001:1::"),
        ),
        (
            "ff00::",
            "ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
            None, // feff:… is site-local, above
            None,
        ),
    ] {
        assert!(!v4(first) && !v4(last), "{first}..{last} is private");
        for out in [before, after].into_iter().flatten() {
            assert!(v4(out), "{out} is public");
        }
    }
    assert!(!v4("::ffff:127.0.0.1"), "IPv4 written as IPv6");
    assert!(!v4("::ffff:10.1.2.3"));
    assert!(v4("::ffff:8.8.8.8"));
    assert!(v4("2606:4700::1111"));
    // IPv4 inside IPv6 a router would forward: judged by the IPv4 address
    for (private, public) in [
        ("64:ff9b::7f00:1", "64:ff9b::808:808"),           // NAT64
        ("64:ff9b::a9fe:a9fe", "64:ff9b::101:101"),        // NAT64 to cloud metadata
        ("::127.0.0.1", "::8.8.8.8"),                      // IPv4-compatible
        ("::10.0.0.1", "::1.1.1.1"),                       // IPv4-compatible
        ("2002:7f00:1::", "2002:808:808::"),               // 6to4
        ("2002:c0a8:101:1234::1", "2002:101:101:1234::1"), // 6to4 with a subnet
    ] {
        assert!(!v4(private), "{private} carries a private IPv4");
        assert!(v4(public), "{public} carries a public IPv4");
    }
}

#[test]
fn allow_from_env_needs_exactly_one() {
    let private: IpAddr = "10.0.0.1".parse().unwrap();
    let with = |v: Option<&'static str>| {
        allow_from_env(&move |name: &str| {
            (name == "MEZZOTINT_ALLOW_PRIVATE_NETWORK")
                .then_some(v)
                .flatten()
                .map(String::from)
        })
    };
    assert!(with(Some("1"))(private), "1 allows a private address");
    for v in [None, Some(""), Some("0"), Some("true"), Some("yes"), Some(" 1")] {
        assert!(!with(v)(private), "{v:?} keeps the guard");
        assert!(with(v)("8.8.8.8".parse().unwrap()));
    }
}

#[tokio::test]
async fn thumbnail_never_requested() {
    let site = start("127.0.0.1").await;
    let e = env(Setup::default());
    let direct = site.url("/images/thumbs/a.jpg");
    assert_eq!(
        picture(&e.net, &direct).await.unwrap_err(),
        NetError::Thumbnail(direct.clone())
    );
    // an address that says "thumb" is refused before it's asked
    let to_thumb = site.url("/to-thumb");
    assert_eq!(
        picture(&e.net, &to_thumb).await.unwrap_err(),
        NetError::Thumbnail(to_thumb)
    );
    assert!(site.hits_to("/to-thumb").is_empty());
    // and one that only leads to a thumbnail stops at the redirect
    assert_eq!(
        picture(&e.net, &site.url("/to-tiny")).await.unwrap_err(),
        NetError::Thumbnail(site.url("/images/thumbs/x.jpg"))
    );
    assert_eq!(site.hits_to("/to-tiny").len(), 1);
    assert!(!site.hits().iter().any(|h| h.path_and_query.contains("/images/thumbs/")));
}

#[tokio::test]
async fn user_agent_and_cookies_sent() {
    let site = start("127.0.0.1").await;
    let e = env(Setup::default());
    let text = page(&e.net, &site, "/echo").await.unwrap();
    assert!(text.contains(&format!("user-agent: {UA}\n")), "{text}");
    assert!(text.contains("accept: text/html,*/*;q=0.8\n"));
    assert!(!text.contains("cookie:"));

    let session_ua = "Mozilla/5.0 (X11; Linux) Firefox/146.0";
    let site = start("127.0.0.1").await;
    let e = env(Setup {
        session: Some((
            session_ua,
            json!({ "name": "pass", "value": "abc", "domain": "127.0.0.1", "path": "/", "expires": -1,
                    "httpOnly": false, "secure": false, "sameSite": "Lax" }),
        )),
        ..Setup::default()
    });
    let text = page(&e.net, &site, "/echo").await.unwrap();
    assert!(text.contains(&format!("user-agent: {session_ua}\n")), "{text}");
    assert!(text.contains("cookie: pass=abc\n"), "{text}");
    page(&e.net, &site, "/cookie").await.unwrap();
    let (cookie, _) = e.jar.headers_for(&site.url("/"), 1_700_000_000_000.0);
    assert!(
        cookie.unwrap().contains("sid=SECRETVALUE"),
        "Set-Cookie reached the jar"
    );
    let text = page(&e.net, &site, "/echo").await.unwrap();
    assert!(text.contains("sid=SECRETVALUE"));
}

#[tokio::test]
async fn too_many_redirects() {
    let site = start("127.0.0.1").await;
    let e = env(Setup::default());
    assert!(page(&e.net, &site, "/redir/5").await.unwrap().contains("Arrived"));
    let err = page(&e.net, &site, "/redir/6").await.unwrap_err();
    assert_eq!(err, NetError::TooManyRedirects);
    assert_eq!(err.to_string(), "More than 5 redirects");
}

#[tokio::test]
async fn headers_and_idle_timeouts() {
    let site = start("127.0.0.1").await;
    let e = env(Setup {
        timeouts: Timeouts {
            headers: Duration::from_millis(300),
            idle: Duration::from_millis(300),
        },
        ..Setup::default()
    });
    let t = Instant::now();
    let err = picture(&e.net, &site.url("/never")).await.unwrap_err();
    assert_eq!(err, NetError::Timeout { phase: "headers" });
    assert!(t.elapsed() < Duration::from_secs(1));
    let mut r = e
        .net
        .polite_get(&site.url("/stall"), Kind::Image, &Stop::new(), &[], true)
        .await
        .unwrap();
    assert_eq!(r.status, 200);
    assert_eq!(
        r.chunk(&Stop::new()).await.unwrap_err(),
        NetError::Timeout { phase: "idle" }
    );
    // a Stop ends a wait at once
    let mut r = e
        .net
        .polite_get(&site.url("/stall"), Kind::Image, &Stop::new(), &[], true)
        .await
        .unwrap();
    let stop = Stop::new();
    stop.stop(mezzotint_core::download::StopWhy::Stop);
    assert_eq!(r.chunk(&stop).await.unwrap_err(), NetError::Stopped);
}

/// Run by `proxy_env_ignored` in a child process with the proxy variables set (setting them here would need
/// `unsafe`); on its own it does nothing.
#[tokio::test]
async fn proxy_env_child() {
    if std::env::var("MEZZOTINT_PROXY_CHILD").is_err() {
        return;
    }
    let site = start("127.0.0.1").await;
    let e = env(Setup::default());
    assert!(page(&e.net, &site, "/page/1").await.unwrap().contains("Page 1"));
    assert_eq!(site.hits_to("/page/1").len(), 1);
}

#[test]
fn proxy_env_ignored() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let proxy = format!("http://{closed}");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["net::proxy_env_child", "--exact"])
        .env("MEZZOTINT_PROXY_CHILD", "1")
        .env("HTTP_PROXY", &proxy)
        .env("HTTPS_PROXY", &proxy)
        .env("http_proxy", &proxy)
        .env("ALL_PROXY", &proxy)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

#[test]
fn captcha_sign_matches_reference() {
    // the reference's scripts/scrape.test.ts cases
    let menu = r#"<nav><a href="/human-verification">Verify</a></nav><script src="/js/captcha-loader.js"></script><script>var captcha = 1</script>"#;
    assert_eq!(
        captcha_sign(&format!(r#"{menu}<div id="gallery"><img src="/t/1.jpg"></div>"#)),
        None,
        "an ordinary page of the site"
    );
    assert_eq!(
        captcha_sign("<html><head><title>Just a moment...</title></head></html>").as_deref(),
        Some("a bot check page")
    );
    assert!(
        captcha_sign(&format!(r#"{menu}<div class="g-recaptcha" data-sitekey="x"></div>"#))
            .unwrap()
            .contains("captcha box (g-recaptcha)")
    );
    assert_eq!(
        captcha_sign("<p>Please complete the security check to continue</p>").as_deref(),
        Some(r#""security check" in the page text"#)
    );
    // an iframe box, and hidden text that isn't read
    assert_eq!(
        captcha_sign(r#"<iframe title="x" src="https://www.google.com/recaptcha/api2/anchor"></iframe>"#).as_deref(),
        Some("a captcha box (recaptcha) on the page")
    );
    assert_eq!(
        captcha_sign("<STYLE>.captcha{}</STYLE><Template>not a robot</template>ok"),
        None
    );
    // the leftmost tag wins: the style holds the script's opening, so the text after it is read
    assert_eq!(
        captcha_sign("<style><script></style>unusual traffic</script>").as_deref(),
        Some(r#""unusual traffic" in the page text"#)
    );
    // isLoginRedirect
    assert!(is_login_redirect("https://x.com/g/1", "https://x.com/login?next=/g/1"));
    assert!(is_login_redirect("https://x.com/g/1", "https://x.com/Account/Sign-In/"));
    assert!(
        !is_login_redirect("https://x.com/login", "https://x.com/login/2"),
        "asked for a login page"
    );
    assert!(
        !is_login_redirect("https://x.com/g/1", "https://x.com/authors/7"),
        "a word, not the path"
    );
    assert!(!is_login_redirect("https://x.com/g/1", "https://x.com/g/2"));
}

#[test]
fn only_net_names_reqwest() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    let mut dirs = vec![src.clone()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(d).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                dirs.push(p);
            } else if std::fs::read_to_string(&p).unwrap_or_default().contains("reqwest") {
                offenders.push(p.strip_prefix(&src).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    assert_eq!(offenders, vec!["download/net.rs".to_string()]);
}

#[tokio::test]
async fn fetch_page_says_why() {
    let site = start("127.0.0.1").await;
    let e = env(Setup::default());
    let p = e.net.fetch_page(&site.url("/redir/1"), &Stop::new()).await.unwrap();
    assert_eq!(p.url, site.url("/redir/0"), "the final address");
    let err = e.net.fetch_page(&site.url("/nothing"), &Stop::new()).await.unwrap_err();
    assert_eq!(err, NetError::Status(404));
    let err = e
        .net
        .fetch_page(&site.url("/images/thumbs/p"), &Stop::new())
        .await
        .unwrap_err();
    assert!(
        matches!(err, NetError::BotCheck { ref message, kind: Kind::Page, .. } if message == "The site refused access (HTTP 403)")
    );
}

#[tokio::test]
async fn fetch_page_caps_the_body() {
    let site = start("127.0.0.1").await;
    let e = env(Setup::default());
    let err = e.net.fetch_page(&site.url("/huge"), &Stop::new()).await.unwrap_err();
    assert_eq!(err, NetError::Network("The page is bigger than 20 MB".into()));
}

#[test]
fn hint_holds_take_the_slowest_and_end_alone() {
    use mezzotint_core::download::settings::SitePace;
    let e = env(Setup::default());
    let pace = |page: u64, at_once: usize| SitePace {
        page_delay_ms: Some(page),
        image_concurrency: Some(at_once),
        ..SitePace::default()
    };
    let board = e.net.hold_hints("example.org", Some(pace(1000, 2)));
    let other = e.net.hold_hints("example.org", Some(pace(500, 1)));
    let none = e.net.hold_hints("example.org", None);
    let got = e.net.hints("example.org").unwrap();
    assert_eq!((got.page_delay_ms, got.image_concurrency), (Some(1000), Some(1)));
    // a read without hints, or a faster one, ending leaves the board's still held
    drop(none);
    drop(other);
    let got = e.net.hints("example.org").unwrap();
    assert_eq!((got.page_delay_ms, got.image_concurrency), (Some(1000), Some(2)));
    drop(board);
    assert_eq!(e.net.hints("example.org"), None);
}
