//! The update check (ADR 0026): one pinned GET, five fields read, semver against this build, drafts and
//! pre-releases ignored, the 24 h gate, nothing personal sent, and a shipped build with the check off asking nothing.
//! The fake site answers as GitHub's releases API does.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::Stop;
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::update::{
    self, ACCEPT, ALLOWED_HOST, CURRENT, ENABLED, EVERY, LATEST_URL, MAX_BYTES, Outcome, START_DELAY, UpdateError, due,
    first_check_in, is_newer, next_check_in, on_releases_page, outcome, parse_latest, parse_tag,
};
use mezzotint_fake_site::{LATEST_RELEASE, Release, Site};
use proptest::prelude::*;
use std::path::Path;
use std::sync::{Arc, Mutex};

const DAY: u64 = 24 * 60 * 60 * 1000;

fn answer(tag: &str, draft: bool, prerelease: bool, html_url: &str) -> Vec<u8> {
    serde_json::json!({
        "tag_name": tag, "draft": draft, "prerelease": prerelease, "html_url": html_url,
        "published_at": "2026-12-01T11:00:00Z", "id": 9, "assets": [{"name": "x"}], "body": "notes",
        "author": {"login": "someone"}
    })
    .to_string()
    .into_bytes()
}

fn page(tag: &str) -> String {
    format!("https://github.com/TerrorSquad/mezzotint/releases/tag/{tag}")
}

#[test]
fn parse_latest_reads_only_known_fields() {
    let r = parse_latest(&answer("v1.2.3", false, false, &page("v1.2.3")))
        .unwrap()
        .unwrap();
    assert_eq!(r.version, semver::Version::new(1, 2, 3));
    assert_eq!(r.tag, "v1.2.3");
    assert_eq!(r.html_url, page("v1.2.3"));
    assert_eq!(r.published_at.as_deref(), Some("2026-12-01T11:00:00Z"));
    // a missing optional field is fine; a missing or mistyped needed one isn't, and nothing panics
    let bare = br#"{"tag_name":"1.0.0","html_url":"https://github.com/TerrorSquad/mezzotint/releases/tag/1.0.0"}"#;
    assert!(parse_latest(bare).unwrap().is_some());
    for bad in [
        &b"not json"[..],
        b"",
        b"[]",
        b"{}",
        br#"{"tag_name":5,"html_url":"x"}"#,
        br#"{"tag_name":"1.0.0"}"#,
        br#"{"tag_name":"1.0.0","html_url":"https://github.com/TerrorSquad/mezzotint/releases/x","draft":"no"}"#,
    ] {
        assert_eq!(
            parse_latest(bad),
            Err(UpdateError::BadAnswer),
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
}

#[test]
fn prerelease_and_draft_ignored() {
    assert_eq!(
        parse_latest(&answer("v99.0.0", true, false, &page("v99.0.0"))),
        Ok(None)
    );
    assert_eq!(
        parse_latest(&answer("v99.0.0", false, true, &page("v99.0.0"))),
        Ok(None)
    );
    // a pre-release tag not flagged as one is still one
    assert_eq!(
        parse_latest(&answer("v99.0.0-rc.1", false, false, &page("x"))),
        Ok(None)
    );
    assert_eq!(
        outcome(&answer("v99.0.0", false, true, &page("v99.0.0")), "0.1.0"),
        Ok(Outcome::UpToDate)
    );
}

#[test]
fn bad_tag_is_couldnt_check() {
    for tag in ["latest", "", "v1", "1.2", "vv1.2.3", "release-1.2.3"] {
        assert_eq!(
            parse_latest(&answer(tag, false, false, &page("x"))),
            Err(UpdateError::BadTag),
            "{tag}"
        );
    }
}

#[test]
fn html_url_off_repo_ignored() {
    for url in [
        "https://evil.example.org/TerrorSquad/mezzotint/releases/tag/v2.0.0",
        "http://github.com/TerrorSquad/mezzotint/releases/tag/v2.0.0",
        "https://github.com/TerrorSquad/other/releases/tag/v2.0.0",
        "https://github.com/TerrorSquad/mezzotint/releases/../../other/x",
        "https://github.com.example.org/TerrorSquad/mezzotint/releases/x",
        "https://github.com@example.org/TerrorSquad/mezzotint/releases/x",
        "https://user@github.com/TerrorSquad/mezzotint/releases/x",
        "https://github.com/TerrorSquad/mezzotint/releases/",
        "javascript:alert(1)",
        "",
    ] {
        assert!(!on_releases_page(url), "{url}");
        assert_eq!(
            outcome(&answer("v99.0.0", false, false, url), "0.1.0"),
            Err(UpdateError::OffRepo),
            "{url}"
        );
    }
    assert!(on_releases_page(&page("v2.0.0")));
}

#[test]
fn version_compare_newer_only() {
    let v = |s| parse_tag(s).unwrap();
    assert!(is_newer(&v("v0.2.0"), &v("0.1.9")));
    assert!(!is_newer(&v("v0.1.0"), &v("0.1.0")));
    assert!(!is_newer(&v("0.1.0+build.5"), &v("0.1.0")));
    assert!(is_newer(&v("1.0.0"), &v("1.0.0-rc.1")));
    let release = answer("v99.0.0", false, false, &page("v99.0.0"));
    assert!(matches!(outcome(&release, "0.1.0"), Ok(Outcome::Available(r)) if r.tag == "v99.0.0"));
    assert_eq!(outcome(&release, "99.0.0"), Ok(Outcome::UpToDate));
    assert_eq!(outcome(&release, "100.0.0"), Ok(Outcome::UpToDate));
    assert!(parse_tag(CURRENT).is_some(), "this build's version is semver");
}

proptest! {
    #[test]
    fn version_compare_semver(a in (0u64..50, 0u64..50, 0u64..50), b in (0u64..50, 0u64..50, 0u64..50), pa: bool) {
        let va = semver::Version::new(a.0, a.1, a.2);
        let vb = semver::Version::new(b.0, b.1, b.2);
        // antisymmetric: never both newer than each other; one of them is unless they're equal
        prop_assert!(!(is_newer(&va, &vb) && is_newer(&vb, &va)));
        prop_assert_eq!(va == vb, !is_newer(&va, &vb) && !is_newer(&vb, &va));
        // the `v` prefix changes nothing
        let tag = if pa { format!("v{va}") } else { va.to_string() };
        prop_assert_eq!(parse_tag(&tag), Some(va.clone()));
        prop_assert_eq!(is_newer(&va, &vb), (a.0, a.1, a.2) > (b.0, b.1, b.2));
    }
}

#[test]
fn due_after_24h_only() {
    let now = 1_800_000_000_000;
    assert!(due(None, now));
    assert!(!due(Some(now), now));
    assert!(!due(Some(now - DAY + 1), now));
    assert!(due(Some(now - DAY), now));
    assert!(due(Some(now - 3 * DAY), now));
    // a last check in the future (the clock went back) doesn't hold checks off
    assert!(due(Some(now + 5), now));
    assert_eq!(EVERY.as_millis(), u128::from(DAY));
    assert_eq!(next_check_in(None, now), std::time::Duration::ZERO);
    assert_eq!(next_check_in(Some(now - DAY + 1000), now).as_millis(), 1000);
    assert_eq!(next_check_in(Some(now - DAY), now), std::time::Duration::ZERO);
    // the first check waits START_DELAY at the soonest (owner answer 5), longer while the last is fresh
    assert_eq!(START_DELAY.as_secs(), 60);
    assert_eq!(first_check_in(None, now), START_DELAY);
    assert_eq!(first_check_in(Some(now - DAY), now), START_DELAY);
    assert_eq!(
        first_check_in(Some(now - 1000), now).as_millis(),
        u128::from(DAY - 1000)
    );
}

// --- against the fake site ---------------------------------------------------------------------------------------

/// The seam is process-wide: tests that set it take turns.
static SEAM: Mutex<()> = Mutex::new(());

struct Seam(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Seam {
    fn set(url: Option<String>) -> Seam {
        let g = SEAM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *update::TEST_URL.write().unwrap() = url;
        Seam(g)
    }
}

impl Drop for Seam {
    fn drop(&mut self) {
        *update::TEST_URL.write().unwrap() = None;
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

/// An open library and its engine, let through to loopback, with a cookie for the fake site's host in the jar.
struct Engine {
    _d: tempfile::TempDir,
    dl: Arc<Downloads>,
}

fn engine() -> Engine {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let start_dir = d.path().join("start");
    std::fs::create_dir_all(data.join("images")).unwrap();
    std::fs::create_dir_all(&start_dir).unwrap();
    std::fs::write(
        start_dir.join("cookies.txt"),
        "# Netscape HTTP Cookie File\n127.0.0.1\tFALSE\t/\tFALSE\t0\tsid\tsecret-cookie-value\n",
    )
    .unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib, env, start_dir).unwrap();
    Engine { _d: d, dl }
}

fn site(rt: &tokio::runtime::Runtime, release: Release) -> Site {
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    site.set(|k| k.release = release);
    site
}

#[test]
fn check_finds_a_newer_release() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let site = site(&rt, Release::default());
    let e = engine();
    let _seam = Seam::set(Some(site.url(LATEST_RELEASE)));
    match e.dl.update_check().unwrap() {
        Outcome::Available(r) => {
            assert_eq!(r.tag, "v99.0.0");
            assert_eq!(r.html_url, page("v99.0.0"));
        }
        o @ Outcome::UpToDate => panic!("{o:?}"),
    }
    // a draft or a pre-release on the wire is no update
    for release in [
        Release {
            draft: true,
            ..Release::default()
        },
        Release {
            prerelease: true,
            ..Release::default()
        },
    ] {
        site.set(|k| k.release = release);
        assert_eq!(e.dl.update_check(), Ok(Outcome::UpToDate));
    }
}

#[test]
fn request_carries_nothing_personal() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let site = site(&rt, Release::default());
    let e = engine();
    let _seam = Seam::set(Some(site.url(LATEST_RELEASE)));
    e.dl.update_check().unwrap();
    let hits = site.hits();
    // one request, the bare path: no query, no id, no robots.txt (it reads a file, not a page to crawl)
    let paths: Vec<&str> = hits.iter().map(|h| h.path_and_query.as_str()).collect();
    assert_eq!(paths, [LATEST_RELEASE]);
    for h in &hits {
        for (name, value) in &h.headers {
            assert!(
                ["host", "user-agent", "accept", "accept-encoding"].contains(&name.as_str()),
                "an unexpected header: {name}"
            );
            assert!(!value.contains("secret-cookie-value"));
        }
        assert_eq!(h.header("user-agent"), Some(mezzotint_core::download::UA));
        assert_eq!(h.header("accept"), Some(ACCEPT));
    }
}

#[test]
fn pinned_host_only() {
    assert_eq!(url::Url::parse(LATEST_URL).unwrap().host_str(), Some(ALLOWED_HOST));
    assert!(LATEST_URL.starts_with("https://"));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let other = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let site = site(
        &rt,
        Release {
            redirect: Some(other.url(LATEST_RELEASE)),
            ..Release::default()
        },
    );
    let e = engine();
    let _seam = Seam::set(Some(site.url(LATEST_RELEASE)));
    // another port on the same address is another host: refused, never asked
    assert!(e.dl.update_check().is_err());
    assert!(other.hits().is_empty());
    // a redirect on the same host is followed
    site.set(|k| k.release.redirect = Some("/page/1".into()));
    let got = e.dl.update_check();
    assert!(site.hits_to("/page/1").len() == 1, "{got:?}");
    assert!(got.is_err(), "a page that isn't the API's JSON is couldn't check");
}

#[test]
fn malformed_answer_is_quiet() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let site = site(
        &rt,
        Release {
            raw: Some("{\"tag_name\": [".into()),
            ..Release::default()
        },
    );
    let e = engine();
    let _seam = Seam::set(Some(site.url(LATEST_RELEASE)));
    assert_eq!(e.dl.update_check(), Err(UpdateError::BadAnswer.to_string()));
    site.set(|k| {
        k.release.raw = None;
        k.release.tag = "nightly".into();
    });
    assert_eq!(e.dl.update_check(), Err(UpdateError::BadTag.to_string()));
    site.set(|k| {
        k.release.tag = "v99.0.0".into();
        k.release.html_url = Some("https://example.org/download".into());
    });
    assert_eq!(e.dl.update_check(), Err(UpdateError::OffRepo.to_string()));
}

#[test]
fn response_over_cap_refused() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let padded = format!(
        r#"{{"tag_name":"v99.0.0","html_url":"{}","body":"{}"}}"#,
        page("v99.0.0"),
        "a".repeat(MAX_BYTES)
    );
    assert_eq!(parse_latest(padded.as_bytes()), Err(UpdateError::TooLarge));
    let site = site(
        &rt,
        Release {
            raw: Some(padded),
            ..Release::default()
        },
    );
    let e = engine();
    let _seam = Seam::set(Some(site.url(LATEST_RELEASE)));
    assert_eq!(e.dl.update_check(), Err(UpdateError::TooLarge.to_string()));
}

#[test]
/// A shipped build asks `LATEST_URL` (`ENABLED`); a test build with no `TEST_URL` asks nothing, so no test reaches the
/// real GitHub.
fn update_check_never_requests_in_tests() {
    const { assert!(ENABLED, "a shipped build offers the update check") };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let site = site(&rt, Release::default());
    let _seam = Seam::set(None);
    assert_eq!(update::endpoint(), None);
    let e = engine();
    assert_eq!(e.dl.update_check(), Err(UpdateError::Off.to_string()));
    let net_err = rt.block_on(async {
        let net = net();
        update::check(&net, &Stop::new()).await
    });
    assert_eq!(net_err, Err(UpdateError::Off));
    assert!(site.hits().is_empty());
}

/// `test-hooks` is turned on only from `[dev-dependencies]` and mezzotint-app's `test-support` feature, and the
/// seam's code in `update.rs` is all behind it.
#[test]
fn update_url_knob_test_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut manifests = vec![root.join("Cargo.toml")];
    for e in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        manifests.push(e.path().join("Cargo.toml"));
    }
    for m in manifests.iter().filter(|m| m.exists()) {
        let text = std::fs::read_to_string(m).unwrap();
        let mut section = String::new();
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                section = t.to_string();
            } else if !t.starts_with('#') && t.contains("\"test-hooks\"") {
                let ok = section == "[dev-dependencies]" || (section == "[features]" && t.starts_with("test-support"));
                assert!(ok, "{}: test-hooks turned on outside tests: {section} {t}", m.display());
            }
        }
    }
    let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/update.rs")).unwrap();
    let lines: Vec<&str> = src.lines().collect();
    let seam = regex::Regex::new(r"\bTEST_URL\b").unwrap();
    for (i, l) in lines.iter().enumerate() {
        if seam.is_match(l) && !l.trim_start().starts_with("//") {
            let above = &lines[i.saturating_sub(3)..i];
            assert!(
                above.iter().any(|a| a.contains("#[cfg(feature = \"test-hooks\")]")),
                "line {} isn't behind test-hooks: {l}",
                i + 1
            );
        }
    }
}

fn net() -> mezzotint_core::download::net::Net {
    use mezzotint_core::download::net::{Net, NetConfig, Timeouts};
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = mezzotint_core::download::settings::read_settings(lib.paths(), None, &no_env).unwrap();
    let jar = Arc::new(mezzotint_core::download::cookies::load(&lib, &no_env, d.path(), 1_700_000_000_000.0).unwrap());
    Net::new(NetConfig {
        allow: |ip| ip.is_loopback(),
        timeouts: Timeouts {
            headers: std::time::Duration::from_secs(5),
            idle: std::time::Duration::from_secs(5),
        },
        settings: Arc::new(std::sync::RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar,
        random: || 0.5,
    })
    .unwrap()
}
