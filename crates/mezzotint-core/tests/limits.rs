//! The speed limit and the download hours (ADR 0018): one token bucket every lane draws from, changed live and off
//! by default; the hours hold a download's and a retry's next request (never the owner's own reads), by the local
//! clock with DST as the night window has it. Both only slow or hold: never faster than a site's pace.
#![allow(clippy::unwrap_used)]

use jiff::tz::TimeZone;
use jiff::{ToSpan, ZonedDateTime};
use mezzotint_core::download::cookies::load;
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::job::JobStatus;
use mezzotint_core::download::net::{Net, NetConfig, NetError, RateLimit, Refusal, Timeouts};
use mezzotint_core::download::pace::{hours_meet, hours_wait, in_hours};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::{Kind, Stop};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::{Site, start};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const KIB: u64 = 1024;

fn no_env(_: &str) -> Option<String> {
    None
}

/// `lanes` readers each taking `bytes` in 16 KiB chunks from one bucket; how long they took on the paused clock.
async fn read_through(limit: &Arc<RateLimit>, lanes: usize, bytes: u64) -> Duration {
    let t0 = tokio::time::Instant::now();
    let tasks: Vec<_> = (0..lanes)
        .map(|_| {
            let limit = limit.clone();
            tokio::spawn(async move {
                let stop = Stop::new();
                for _ in 0..bytes / (16 * KIB) {
                    limit.take(16 * 1024, &stop).await.unwrap();
                }
            })
        })
        .collect();
    for t in tasks {
        t.await.unwrap();
    }
    t0.elapsed()
}

#[tokio::test(start_paused = true)]
async fn limit_holds_across_lanes() {
    let limit = Arc::new(RateLimit::default());
    limit.set_rate(256 * KIB);
    let took = read_through(&limit, 2, 1024 * KIB).await;
    assert!(
        took >= Duration::from_millis(7900) && took <= Duration::from_millis(8100),
        "two lanes of 1 MiB at 256 KB/s share it: about 8 s, not 4 ({took:?})"
    );
}

#[tokio::test(start_paused = true)]
async fn limit_changes_live() {
    let limit = Arc::new(RateLimit::default());
    limit.set_rate(64 * KIB);
    let reader = {
        let limit = limit.clone();
        tokio::spawn(async move { read_through(&limit, 1, 1024 * KIB).await })
    };
    tokio::time::sleep(Duration::from_secs(2)).await;
    // 16 s at 64 KB/s; turned off after 2 s, the rest goes at once
    limit.set_rate(0);
    let took = reader.await.unwrap();
    assert!(took < Duration::from_millis(2500), "{took:?}");
    // and back on: 512 KiB at 128 KB/s is 4 s
    limit.set_rate(128 * KIB);
    let took = read_through(&limit, 1, 512 * KIB).await;
    assert!(
        took >= Duration::from_millis(3900) && took <= Duration::from_millis(4100),
        "{took:?}"
    );
}

/// A change wakes a chunk already waiting at the old rate, and a reader stopped mid-wait gives its wait back.
#[tokio::test(start_paused = true)]
async fn limit_lifted_wakes_readers() {
    let limit = Arc::new(RateLimit::default());
    limit.set_rate(KIB);
    let waiting = {
        let limit = limit.clone();
        tokio::spawn(async move {
            let t0 = tokio::time::Instant::now();
            limit.take(64 * 1024, &Stop::new()).await.unwrap();
            t0.elapsed()
        })
    };
    tokio::time::sleep(Duration::from_secs(1)).await;
    limit.set_rate(0);
    let took = waiting.await.unwrap();
    assert!(
        took < Duration::from_millis(1100),
        "64 s at 1 KB/s, lifted after 1 s: {took:?}"
    );

    limit.set_rate(KIB);
    let stop = Stop::new();
    let stopped = {
        let (limit, stop) = (limit.clone(), stop.clone());
        tokio::spawn(async move { limit.take(64 * 1024, &stop).await })
    };
    tokio::time::sleep(Duration::from_secs(1)).await;
    stop.stop(mezzotint_core::download::StopWhy::Stop);
    assert!(stopped.await.unwrap().is_err());
    let t0 = tokio::time::Instant::now();
    limit.take(1024, &Stop::new()).await.unwrap();
    assert!(
        t0.elapsed() <= Duration::from_millis(1100),
        "the stopped reader's 63 s aren't owed: {:?}",
        t0.elapsed()
    );
}

#[tokio::test(start_paused = true)]
async fn limit_off_by_default() {
    let limit = Arc::new(RateLimit::default());
    assert_eq!(read_through(&limit, 2, 64 * 1024 * KIB).await, Duration::ZERO);
}

fn net(data: &std::path::Path, start_dir: &std::path::Path) -> Net {
    net_with(data, start_dir, Timeouts::default())
}

fn net_with(data: &std::path::Path, start_dir: &std::path::Path, timeouts: Timeouts) -> Net {
    write_stored(
        &data.join("test-downloads.json"),
        json!({ "pageDelayMs": 0, "imageDelayMs": 0 }).to_string().as_bytes(),
        None,
    )
    .unwrap();
    let lib = OpenLibrary::open(data.to_path_buf(), &no_env, None).unwrap();
    let settings = read_settings(lib.paths(), None).unwrap();
    Net::new(NetConfig {
        allow: |_| true,
        timeouts,
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar: Arc::new(load(&lib, &no_env, start_dir, 1_700_000_000_000.0).unwrap()),
        random: || 0.5,
    })
    .unwrap()
}

async fn body_len(net: &Net, url: &str, kind: Kind) -> usize {
    let mut r = net.polite_get(url, kind, &Stop::new(), &[], false).await.unwrap();
    let mut n = 0;
    while let Some(c) = r.chunk(&Stop::new()).await.unwrap() {
        n += c.len();
    }
    n
}

/// Pages a minute and Pictures a minute (Settings › Downloads) on the wire: each lane keeps the owner's floor
/// between two requests to one host, set and lifted live, one kind's limit never slowing the other.
#[tokio::test]
async fn requests_a_minute_on_the_wire() {
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("data/images")).unwrap();
    let net = net(&d.path().join("data"), d.path());
    let url = site.url("/g/rate-1-200-0");
    // robots.txt read first, so only the requests below are timed
    body_len(&net, &url, Kind::Page).await;
    let gaps = |n: usize| {
        let hits: Vec<Instant> = site.hits_to("/g/rate-1-200-0").iter().map(|h| h.at).collect();
        hits[hits.len() - n..]
            .windows(2)
            .map(|w| w[1] - w[0])
            .collect::<Vec<_>>()
    };
    // 200 pictures a minute: 300 ms apart (the settings' own gap is 0)
    net.set_request_gaps(0, 300);
    assert_eq!(net.request_gaps(), (0, 300));
    for _ in 0..3 {
        body_len(&net, &url, Kind::Image).await;
    }
    let first = gaps(3);
    assert!(first.iter().all(|g| *g >= Duration::from_millis(290)), "{first:?}");
    // pages aren't held by the pictures' limit
    let t = Instant::now();
    body_len(&net, &url, Kind::Page).await;
    body_len(&net, &url, Kind::Page).await;
    assert!(t.elapsed() < Duration::from_millis(250), "{:?}", t.elapsed());
    // lifted: the next pictures go at the settings' pace again
    net.set_request_gaps(0, 0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let t = Instant::now();
    for _ in 0..3 {
        body_len(&net, &url, Kind::Image).await;
    }
    assert!(t.elapsed() < Duration::from_millis(250), "{:?}", t.elapsed());
}

/// On the wire, in real time: a picture and a page read at once on their two lanes share the one limit.
#[tokio::test]
async fn limit_holds_on_the_wire() {
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("data/images")).unwrap();
    let net = net(&d.path().join("data"), d.path());
    let (pic, page) = (site.url("/p/lim-1-1600-0.png"), site.url("/g/lim-40-800-0"));
    let t0 = Instant::now();
    let (a, b) = tokio::join!(body_len(&net, &pic, Kind::Image), body_len(&net, &page, Kind::Page));
    let free = t0.elapsed();
    let total = (a + b) as u64;
    // a rate that makes the pair take about 600 ms
    let rate = total * 1000 / 600;
    net.set_rate(rate);
    let t0 = Instant::now();
    let (a2, b2) = tokio::join!(body_len(&net, &pic, Kind::Image), body_len(&net, &page, Kind::Page));
    let limited = t0.elapsed();
    assert_eq!((a2, b2), (a, b));
    assert!(
        limited >= Duration::from_millis(550),
        "{total} bytes at {rate} B/s took {limited:?} (unlimited {free:?})"
    );
}

/// robots.txt never pays the speed limit: at 1 KB/s a 4 KiB robots.txt would outlast the 1 s clock, and its
/// Disallow and Crawl-delay must still hold, never "no rules".
#[tokio::test]
async fn robots_survive_the_limit() {
    let site = start("127.0.0.1").await;
    let rules = format!(
        "User-agent: *\nCrawl-delay: 1\nDisallow: /private\n{}",
        "# padding\n".repeat(410)
    );
    site.set(|k| k.robots = rules);
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("data/images")).unwrap();
    let timeouts = Timeouts {
        headers: Duration::from_secs(1),
        idle: Duration::from_secs(1),
    };
    let net = net_with(&d.path().join("data"), d.path(), timeouts);
    net.set_rate(KIB);
    let stop = Stop::new();
    let refused = net
        .polite_get(&site.url("/private"), Kind::Page, &stop, &[], false)
        .await;
    assert!(
        matches!(refused, Err(NetError::Blocked(_, Refusal::Robots))),
        "{refused:?}"
    );
    // and its Crawl-delay holds between two pages
    let t0 = Instant::now();
    net.polite_get(&site.url("/g/a-1-800-0"), Kind::Page, &stop, &[], false)
        .await
        .unwrap()
        .cancel()
        .await;
    net.polite_get(&site.url("/g/b-1-800-0"), Kind::Page, &stop, &[], false)
        .await
        .unwrap()
        .cancel()
        .await;
    assert!(t0.elapsed() >= Duration::from_millis(900), "{:?}", t0.elapsed());
}

/// A robots.txt whose body stops coming is a failure for the page, never cached as "no rules": the next page asks
/// again and its Disallow holds.
#[tokio::test]
async fn robots_cut_off_is_no_pass() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let robots_reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let reads = robots_reads.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let reads = reads.clone();
            tokio::spawn(async move {
                let mut buf = vec![0; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let body = if buf[..n].starts_with(b"GET /robots.txt") {
                    "User-agent: *\nDisallow: /private\n"
                } else {
                    "<html>ok</html>"
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes()).await;
                if body.starts_with("User") && reads.fetch_add(1, Ordering::SeqCst) == 0 {
                    // the first robots.txt sends a few bytes and stops
                    let _ = s.write_all(&body.as_bytes()[..10]).await;
                    tokio::time::sleep(Duration::from_secs(60)).await;
                } else {
                    let _ = s.write_all(body.as_bytes()).await;
                }
            });
        }
    });
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("data/images")).unwrap();
    let timeouts = Timeouts {
        headers: Duration::from_secs(2),
        idle: Duration::from_millis(300),
    };
    let net = net_with(&d.path().join("data"), d.path(), timeouts);
    let stop = Stop::new();
    let url = format!("{base}/private");
    let first = net.polite_get(&url, Kind::Page, &stop, &[], false).await;
    assert!(matches!(first, Err(NetError::Timeout { .. })), "{first:?}");
    let second = net.polite_get(&url, Kind::Page, &stop, &[], false).await;
    assert!(
        matches!(second, Err(NetError::Blocked(_, Refusal::Robots))),
        "{second:?}"
    );
    assert_eq!(robots_reads.load(Ordering::SeqCst), 2);
}

#[test]
fn in_hours_table() {
    let at = |h: i8| {
        jiff::civil::date(2026, 6, 15)
            .at(h, 30, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
    };
    for (from, to, inside, outside) in [
        (9, 17, vec![9, 12, 16], vec![8, 17, 23, 0]),
        (22, 6, vec![22, 23, 0, 5], vec![6, 12, 21]),
        (0, 24 % 24, (0..24).collect(), vec![]),
        (7, 7, (0..24).collect(), vec![]),
    ] {
        for h in inside {
            assert!(in_hours(&at(h), from, to), "{h} in {from}-{to}");
            assert_eq!(hours_wait(&at(h), from, to), None);
        }
        for h in outside {
            assert!(!in_hours(&at(h), from, to), "{h} not in {from}-{to}");
            assert!(hours_wait(&at(h), from, to).is_some());
        }
    }
    // 12:30, hours 22-06: 9.5 h to wait; 06:30: 15.5 h
    assert_eq!(hours_wait(&at(12), 22, 6), Some(Duration::from_mins(570)));
    assert_eq!(hours_wait(&at(6), 22, 6), Some(Duration::from_mins(930)));
}

/// The clock goes forward overnight (New York, 2026-03-08 02:00 -> 03:00): 00:30 to 04:00 is 2.5 real hours.
#[test]
fn hours_wait_across_dst() {
    let tz = TimeZone::get("America/New_York").unwrap();
    let now = jiff::civil::date(2026, 3, 8)
        .at(0, 30, 0, 0)
        .to_zoned_datetime(tz.clone())
        .unwrap();
    assert_eq!(hours_wait(&now, 4, 6), Some(Duration::from_mins(150)));
    // hours starting at the hour that doesn't exist: they start when the clock lands at 03:00
    assert_eq!(hours_wait(&now, 2, 6), Some(Duration::from_mins(90)));
    // and back (2026-11-01 02:00 -> 01:00): 00:30 to 03:00 is 3.5 real hours
    let now = jiff::civil::date(2026, 11, 1)
        .at(0, 30, 0, 0)
        .to_zoned_datetime(tz)
        .unwrap();
    assert_eq!(hours_wait(&now, 3, 6), Some(Duration::from_mins(210)));
}

#[test]
fn hours_meet_table() {
    assert!(hours_meet((1, 6), (0, 8)));
    assert!(hours_meet((22, 6), (1, 6)));
    assert!(!hours_meet((9, 17), (1, 6)), "office hours never meet the night window");
    assert!(hours_meet((5, 5), (1, 6)), "all day meets anything");
    assert!(!hours_meet((6, 9), (1, 6)), "6 is where the night ends");
}

// --- the engine -------------------------------------------------------------------------------------

struct E {
    // dropped first: the engine stops before the site and the folder go
    dl: Arc<Downloads>,
    site: Site,
    _rt: tokio::runtime::Runtime,
    _d: tempfile::TempDir,
    _data: PathBuf,
}

fn engine(settings: &Value) -> E {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let mut s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "minFreeMB": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib, env, d.path().to_path_buf()).unwrap();
    E {
        dl,
        site,
        _rt: rt,
        _d: d,
        _data: data,
    }
}

/// Hours that start two hours from now: the clock is outside them for the whole test.
fn closed_hours() -> (u32, u32) {
    let h = u32::try_from(ZonedDateTime::now().hour()).unwrap();
    ((h + 2) % 24, (h + 3) % 24)
}

#[test]
fn hours_hold_jobs() {
    let e = engine(&json!({}));
    e.dl.set_limits(0, Some(closed_hours()));
    assert!(e.dl.outside_hours());
    let id = e.dl.add(&[e.site.url("/g/held-3-800-0")]).remove(0).unwrap().id;
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        e.site.hits().is_empty(),
        "outside the hours no request at all: {:?}",
        e.site.hits()
    );
    let s = e.dl.snapshot();
    assert!(matches!(s[0].status, JobStatus::Queued | JobStatus::Running), "{s:?}");
    // the hours begin (here, by changing them): it starts at once
    e.dl.set_limits(0, None);
    assert!(!e.dl.outside_hours());
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    let job = e.dl.job(&id).unwrap();
    assert_eq!(job.status, JobStatus::Done, "{job:?}");
    assert!(!e.site.hits().is_empty());
}

/// A night retry that comes due outside the download hours waits too.
#[test]
fn night_retry_obeys_hours() {
    let e = engine(&json!({}));
    let id = e.dl.add(&[e.site.url("/w/x")]).remove(0).unwrap().id;
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    let job = e.dl.job(&id).unwrap();
    let at: ZonedDateTime = job
        .retry_at
        .as_deref()
        .unwrap()
        .parse::<jiff::Timestamp>()
        .unwrap()
        .to_zoned_datetime(TimeZone::system());
    e.dl.set_limits(0, Some(closed_hours()));
    let read = e.site.hits_to("/w/x").len();
    e.dl.auto_retry_due(&at.checked_add(1.minute()).unwrap());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(e.site.hits_to("/w/x").len(), read, "the retry waits for the hours");
    e.dl.set_limits(0, None);
    assert!(e.dl.wait_idle(Duration::from_secs(30)));
    assert!(e.site.hits_to("/w/x").len() > read, "then reads its page again");
    assert_eq!(e.dl.job(&id).unwrap().retries, Some(1));
}

/// The owner's own reads aren't held: a Find of a favourites folder reads at once outside the hours.
#[tokio::test]
async fn own_reads_not_held() {
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("data/images")).unwrap();
    let net = net(&d.path().join("data"), d.path());
    net.set_hours(Some(closed_hours()));
    assert!(net.outside_hours());
    let url = site.url("/g/own-2-800-0");
    // the owner's read (a plain stop) goes; a job's (held to the hours) waits
    assert!(body_len(&net, &url, Kind::Page).await > 0);
    let job = Stop::held_to_hours();
    let held = net.polite_get(&url, Kind::Page, &job, &[], false);
    assert!(
        tokio::time::timeout(Duration::from_millis(300), held).await.is_err(),
        "held"
    );
}

/// A request held by Pause everything after it took its place in the site's lane gives the place back: an owner's
/// unheld read of the same site (pages go one at a time) still goes through while it waits, and it goes on after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn held_request_gives_its_place_back() {
    let site = start("127.0.0.1").await;
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("data/images")).unwrap();
    let net = Arc::new(net(&d.path().join("data"), d.path()));
    let page = site.url("/g/lane-2-400-0");
    // robots.txt read first, so the held request goes straight for its place
    body_len(&net, &page, Kind::Page).await;
    let host = page
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap()
        .to_string();
    net.slow_down(&host, 400);
    let held = {
        let (net, page) = (net.clone(), page.clone());
        tokio::spawn(async move {
            net.polite_get(&page, Kind::Page, &Stop::held_to_hours(), &[], false)
                .await
                .map(|_| ())
        })
    };
    // in its place now, waiting out the gap
    tokio::time::sleep(Duration::from_millis(100)).await;
    net.set_paused(true);
    let before = site.hits().len();
    let owner = tokio::time::timeout(Duration::from_secs(5), body_len(&net, &page, Kind::Page)).await;
    assert!(owner.is_ok(), "the owner's read isn't stuck behind the held one");
    assert_eq!(site.hits().len(), before + 1, "and only it went: the held one waits");
    assert!(!held.is_finished());
    net.set_paused(false);
    tokio::time::timeout(Duration::from_secs(5), held)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
