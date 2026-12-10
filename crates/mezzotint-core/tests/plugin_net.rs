//! A plugin's `net.get` (ADR 0025): `Net::plugin_get` and `Downloads::plugin_get` against the fake site. Only granted
//! hosts, every redirect hop too; no cookie jar and no session user agent; the same lanes, gaps, robots.txt, private
//! network guard, Pause everything and download hours as any page; at most 8 MiB of body.
#![allow(clippy::unwrap_used)]

use jiff::ZonedDateTime;
use mezzotint_core::download::cookies::load;
use mezzotint_core::download::net::{
    HostGrants, MAX_PLUGIN_BODY, Net, NetConfig, PluginNetError, Timeouts, UA, is_public, net_host_ok,
};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::{Kind, Stop};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

fn no_env(_: &str) -> Option<String> {
    None
}

fn local_only(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST) || ip == IpAddr::V6(Ipv6Addr::LOCALHOST)
}

fn random() -> f64 {
    0.5
}

/// A `Net` over a library whose `sessions/127.0.0.1.json` holds a cookie and its own user agent.
struct N {
    _d: tempfile::TempDir,
    net: Net,
}

fn net(settings: &Value, allow: fn(IpAddr) -> bool) -> N {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    std::fs::create_dir_all(data.join("sessions")).unwrap();
    write_stored(&data.join("test-downloads.json"), settings.to_string().as_bytes(), None).unwrap();
    let session = json!({ "site": "127.0.0.1", "savedAt": "2026-01-01T00:00:00.000Z", "mode": "cookies",
        "userAgent": "SessionBrowser/1.0",
        "cookies": [{ "name": "sid", "value": "OWNERSESSION", "domain": "127.0.0.1", "path": "/", "expires": -1,
            "httpOnly": false, "secure": false, "sameSite": "Lax" }] });
    write_stored(
        &data.join("sessions/127.0.0.1.json"),
        session.to_string().as_bytes(),
        None,
    )
    .unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = read_settings(lib.paths(), None).unwrap();
    let jar = Arc::new(load(&lib, &no_env, d.path(), 1_700_000_000_000.0).unwrap());
    let net = Net::new(NetConfig {
        allow,
        timeouts: Timeouts::default(),
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar,
        random,
    })
    .unwrap();
    N { _d: d, net }
}

fn fast() -> Value {
    json!({ "pageDelayMs": 20, "imageDelayMs": 20 })
}

fn loopback() -> HostGrants {
    HostGrants::new(["127.0.0.1"])
}

async fn get(n: &N, site: &Site, path: &str) -> Result<String, PluginNetError> {
    let p = n
        .net
        .plugin_get(&site.url(path), &loopback(), false, &Stop::new())
        .await?;
    Ok(String::from_utf8(p.body).unwrap())
}

#[tokio::test]
async fn plugin_get_only_granted_hosts() {
    let site = start("127.0.0.1").await;
    let n = net(&fast(), local_only);
    let page = n
        .net
        .plugin_get(&site.url("/page/1"), &loopback(), false, &Stop::new())
        .await
        .unwrap();
    assert_eq!(page.status, 200);
    assert_eq!(page.url, site.url("/page/1"));
    assert!(page.content_type.starts_with("text/html"), "{}", page.content_type);
    assert!(String::from_utf8(page.body).unwrap().contains("Page 1"));
    // the same server by another name, never granted: not asked for at all
    let other = format!("http://localhost:{}/page/2", site.port);
    let before = site.hits().len();
    for hosts in [HostGrants::default(), HostGrants::new(["example.org"]), loopback()] {
        let got = n.net.plugin_get(&other, &hosts, false, &Stop::new()).await;
        assert_eq!(got, Err(PluginNetError::Denied), "{hosts:?}");
    }
    for bad in ["ftp://127.0.0.1/x", "not an address", "file:///etc/passwd"] {
        assert_eq!(
            n.net.plugin_get(bad, &loopback(), false, &Stop::new()).await,
            Err(PluginNetError::Denied),
            "{bad}"
        );
    }
    assert_eq!(site.hits().len(), before, "nothing ungranted was sent");
    // the grant rules themselves
    let g = HostGrants::new(["example.org", "*.example.net"]);
    assert!(g.allows("example.org") && g.allows("EXAMPLE.org."));
    assert!(!g.allows("www.example.org"), "a bare domain is that host only");
    assert!(g.allows("a.example.net") && g.allows("b.a.example.net"));
    assert!(!g.allows("example.net"), "*. is under it, not itself");
    assert!(!g.allows("badexample.net") && !g.allows("example.org.evil.test"));
}

#[tokio::test]
async fn plugin_get_redirect_to_ungranted_denied() {
    let site = start("127.0.0.1").await;
    let n = net(&fast(), local_only);
    // /to-loopback2 sends on to 127.0.0.2: not granted, not followed
    assert_eq!(get(&n, &site, "/to-loopback2").await, Err(PluginNetError::Denied));
    // a redirect within the granted host is followed
    let page = n
        .net
        .plugin_get(&site.url("/redir/2"), &loopback(), false, &Stop::new())
        .await
        .unwrap();
    assert_eq!(page.url, site.url("/redir/0"));
}

#[tokio::test]
async fn plugin_get_sends_no_cookie() {
    let site = start("127.0.0.1").await;
    let n = net(&fast(), local_only);
    // the owner's own read sends the session's cookie: the jar works here
    let own = n
        .net
        .polite_get(&site.url("/echo"), Kind::Page, &Stop::new(), &[], false)
        .await
        .unwrap();
    assert!(own.text(&Stop::new()).await.unwrap().contains("OWNERSESSION"));
    let echoed = get(&n, &site, "/echo").await.unwrap();
    assert!(!echoed.contains("cookie:"), "{echoed}");
    assert!(!echoed.contains("OWNERSESSION"));
    // nothing a plugin's answer sets lands in the jar either
    get(&n, &site, "/cookie").await.unwrap();
    let own = n
        .net
        .polite_get(&site.url("/echo"), Kind::Page, &Stop::new(), &[], false)
        .await
        .unwrap();
    assert!(!own.text(&Stop::new()).await.unwrap().contains("SECRETVALUE"));
}

#[tokio::test]
async fn plugin_get_uses_mezzotint_ua() {
    let site = start("127.0.0.1").await;
    let n = net(&fast(), local_only);
    let echoed = get(&n, &site, "/echo").await.unwrap();
    assert!(echoed.contains(&format!("user-agent: {UA}\n")), "{echoed}");
    assert!(!echoed.contains("SessionBrowser"), "never the session's user agent");
    let json = n
        .net
        .plugin_get(&site.url("/echo"), &loopback(), true, &Stop::new())
        .await
        .unwrap();
    assert!(
        String::from_utf8(json.body)
            .unwrap()
            .contains("accept: application/json")
    );
}

#[tokio::test]
async fn plugin_get_private_refused() {
    let site = start("127.0.0.1").await;
    // the real guard: loopback is private, granted or not
    let n = net(&fast(), is_public);
    assert_eq!(get(&n, &site, "/page/1").await, Err(PluginNetError::Refused));
    assert!(site.hits().is_empty(), "{:?}", site.hits());
}

#[tokio::test]
async fn plugin_get_obeys_robots_and_gap() {
    let site = start("127.0.0.1").await;
    let n = net(&json!({ "pageDelayMs": 300, "imageDelayMs": 20 }), local_only);
    get(&n, &site, "/page/1").await.unwrap();
    get(&n, &site, "/page/2").await.unwrap();
    let at: Vec<Instant> = site
        .hits()
        .iter()
        .filter(|h| h.path_and_query.starts_with("/page/"))
        .map(|h| h.at)
        .collect();
    assert_eq!(at.len(), 2);
    assert!(
        at[1] - at[0] >= Duration::from_millis(225),
        "the page lane's gap: {:?}",
        at[1] - at[0]
    );
    site.set(|k| k.robots = "User-agent: *\nDisallow: /page/\n".into());
    let fresh = net(&fast(), local_only);
    assert_eq!(get(&fresh, &site, "/page/3").await, Err(PluginNetError::Refused));
    assert!(
        site.hits().iter().all(|h| h.path_and_query != "/page/3"),
        "robots.txt said no"
    );
}

#[tokio::test]
async fn plugin_get_body_capped() {
    let site = start("127.0.0.1").await;
    let n = net(&fast(), local_only);
    assert_eq!(MAX_PLUGIN_BODY, 8 << 20);
    // /huge is just over 20 MB
    assert_eq!(get(&n, &site, "/huge").await, Err(PluginNetError::TooLarge));
}

/// The engine on the fake site, private networks let through for its loopback address only in tests.
struct E {
    dl: Arc<Downloads>,
    site: Site,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
}

fn engine() -> E {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib, env, d.path().to_path_buf()).unwrap();
    E {
        dl,
        site,
        _rt: rt,
        _d: d,
    }
}

const SHORT: Duration = Duration::from_millis(600);
const LONG: Duration = Duration::from_secs(30);

#[test]
fn plugin_get_held_by_pause_everything() {
    let e = engine();
    e.dl.set_paused_all(true);
    let url = e.site.url("/page/1");
    let held = e.dl.plugin_get(&url, &loopback(), false, &Stop::held_to_pause(), SHORT);
    assert_eq!(
        held,
        Err(PluginNetError::Stopped),
        "waits while paused, then the deadline ends it"
    );
    assert!(
        e.site.hits().is_empty(),
        "nothing sent while paused: {:?}",
        e.site.hits()
    );
    e.dl.set_paused_all(false);
    let page =
        e.dl.plugin_get(&url, &loopback(), false, &Stop::held_to_pause(), LONG)
            .unwrap();
    assert_eq!(page.status, 200);
    // the same through the engine: an ungranted host is never asked for
    let other = format!("http://localhost:{}/page/2", e.site.port);
    assert_eq!(
        e.dl.plugin_get(&other, &loopback(), false, &Stop::held_to_pause(), LONG),
        Err(PluginNetError::Denied)
    );
}

fn closed_hours() -> (u32, u32) {
    let h = u32::try_from(ZonedDateTime::now().hour()).unwrap();
    ((h + 2) % 24, (h + 3) % 24)
}

#[test]
fn plugin_get_from_job_held_to_hours() {
    let e = engine();
    e.dl.set_limits(0, Some(closed_hours()));
    assert!(e.dl.outside_hours());
    let url = e.site.url("/page/1");
    // a site hook's call runs under its download job's stop: the hours hold it
    let held = e.dl.plugin_get(&url, &loopback(), false, &Stop::held_to_hours(), SHORT);
    assert_eq!(held, Err(PluginNetError::Stopped));
    assert!(e.site.hits().is_empty(), "{:?}", e.site.hits());
    // a picture action's isn't a download: the owner clicked for it now
    let page =
        e.dl.plugin_get(&url, &loopback(), false, &Stop::held_to_pause(), LONG)
            .unwrap();
    assert_eq!(page.status, 200);
}

#[test]
fn net_hosts_rules() {
    for (pattern, ok) in [
        ("example.org", true),
        ("*.example.org", true),
        ("example.co.uk", true),
        ("*.example.co.uk", true),
        ("www.example.org", false), // not a registrable domain
        ("*.*.example.org", false),
        ("*", false),
        ("*.", false),
        ("", false),
        ("*.co.uk", false), // a public suffix
        ("co.uk", false),
        ("org", false),
        ("localhost", false),
        ("127.0.0.1", false),
        ("[::1]", false),
        ("example.org:8080", false),
        ("example.org/path", false),
        ("Example.org", false),
        ("user@example.org", false),
        ("example.org.", false),
    ] {
        assert_eq!(net_host_ok(pattern), ok, "{pattern}");
    }
}
