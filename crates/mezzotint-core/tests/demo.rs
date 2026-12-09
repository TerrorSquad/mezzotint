//! Sample pictures (M28, decision 3): the pinned file checked by size and SHA-256 before a byte of it is read, the
//! zip's caps and name rules checked before anything is written, every hop on the pinned hosts, the switch that keeps
//! a shipped build from asking, and the galleries arriving as an import's do, plain and keyed. The fake site stands
//! in for GitHub's release asset (`test-demo`).
#![allow(clippy::unwrap_used)]

use mezzotint_core::demo::{
    self, ALLOWED_HOSTS, ASSET_URL, DemoError, ENABLED, MAX_ASSET, MAX_ENTRIES, MAX_ENTRY_BYTES, SHA256, SIZE, Source,
    check, fetch, unpack,
};
use mezzotint_core::download::Stop;
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::verify::Progress;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const ZIP_PATH: &str = "/mezzotint-demo-1.zip";

fn no_env(_: &str) -> Option<String> {
    None
}

fn sha(b: &[u8]) -> String {
    use sha2::Digest;
    use std::fmt::Write;
    sha2::Sha256::digest(b).iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

/// A small PNG of its own colour.
fn png(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(9, 7, image::Rgb([shade, 255 - shade, 40]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A zip of stored entries, in the order given.
fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, body) in entries {
        w.start_file(*name, o).unwrap();
        w.write_all(body).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Two galleries of pictures and the credits.
fn sample_zip() -> Vec<u8> {
    let (a, b, c) = (png(10), png(90), png(170));
    zip_of(&[
        ("CREDITS.txt", b"Each artwork, its museum page and CC0."),
        ("Hokusai prints/a.png", &a),
        ("Hokusai prints/b.png", &b),
        ("Still lifes/c.png", &c),
    ])
}

fn source_for(site: &mezzotint_fake_site::Site, bytes: &[u8]) -> Source {
    let host = site.url("").trim_start_matches("http://").to_string();
    Source::for_tests(&site.url(ZIP_PATH), &[&host], bytes.len() as u64, &sha(bytes))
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

/// An open library (sealed under K1 when `keyed`) and its engine, let through to loopback, with a cookie for that
/// host in the jar.
struct Engine {
    _d: tempfile::TempDir,
    lib: Arc<OpenLibrary>,
    dl: Arc<Downloads>,
}

fn engine(keyed: bool) -> Engine {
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
    let key = keyed.then(|| Key::parse(K1).unwrap());
    if let Some(k) = &key {
        std::fs::write(data.join("key-check"), k.sealed_check()).unwrap();
    }
    let lib = Arc::new(OpenLibrary::open(data, &no_env, key).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), env, start_dir).unwrap();
    Engine { _d: d, lib, dl }
}

/// The seam is process-wide: tests that set it, or read the pinned source through it, take turns.
static SEAM: Mutex<()> = Mutex::new(());

struct Seam(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Seam {
    fn set(source: Option<Source>) -> Seam {
        let g = SEAM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *demo::TEST_SOURCE.write().unwrap() = source;
        Seam(g)
    }
}

impl Drop for Seam {
    fn drop(&mut self) {
        *demo::TEST_SOURCE.write().unwrap() = None;
    }
}

fn invalid(r: Result<(), DemoError>) -> String {
    match r {
        Err(DemoError::Invalid(m)) => m,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).unwrap().next().is_none()
}

#[test]
/// A shipped build offers the pinned asset (`ENABLED`); a test build never fetches it, so no test reaches the real
/// GitHub: tests open the path only through `TEST_SOURCE`.
fn demo_pinned_closed_in_tests() {
    const { assert!(ENABLED, "a shipped build offers the sample pictures") };
    let pinned = Source::pinned();
    assert!(!pinned.open());
    let u = url::Url::parse(ASSET_URL).unwrap();
    assert_eq!(u.scheme(), "https");
    assert_eq!(u.host_str(), Some("github.com"));
    assert!(ASSET_URL.starts_with("https://github.com/TerrorSquad/mezzotint/releases/download/"));
    assert!(ALLOWED_HOSTS.contains(&"github.com"));
    assert_eq!(SHA256.len(), 64);
    assert!(SHA256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    const { assert!(SIZE > 0 && SIZE <= MAX_ASSET) };
    // a closed source answers before any request
    let rt = tokio::runtime::Runtime::new().unwrap();
    let net = rt.block_on(async { net() });
    assert_eq!(rt.block_on(fetch(&net, &pinned, &Stop::new())), Err(DemoError::Closed));
    drop((net, rt));
    // and with no test seam set, the engine uses the pinned, closed source
    let _seam = Seam::set(None);
    assert_eq!(Source::current(), pinned);
    let e = engine(false);
    assert_eq!(e.dl.demo_asset().unwrap_err(), demo::CLOSED);
    assert_eq!(
        demo::add_samples(&e.dl, &e.lib, &Progress::default()),
        Err(DemoError::Net(demo::CLOSED.into()))
    );
}

#[test]
fn digest_checked_before_parsing() {
    let zip = sample_zip();
    let source = Source::for_tests("http://127.0.0.1/z", &["127.0.0.1"], zip.len() as u64, &sha(&zip));
    check(&source, &zip).unwrap();
    // the same length, one byte changed: refused as not the pinned file, never read as a zip
    let mut other = zip.clone();
    other[40] ^= 1;
    assert_eq!(check(&source, &other), Err(DemoError::Mismatch));
    // garbage of the pinned length is refused the same way, never a parse error
    assert_eq!(check(&source, &vec![b'x'; zip.len()]), Err(DemoError::Mismatch));
    // fetched: the server sends other bytes of the pinned length, and nothing comes back
    let rt = tokio::runtime::Runtime::new().unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    site.set(|k| {
        k.files.insert(ZIP_PATH.into(), other.clone());
    });
    let net = rt.block_on(async { net() });
    let got = rt.block_on(fetch(&net, &source_for(&site, &zip), &Stop::new()));
    assert_eq!(got, Err(DemoError::Mismatch));
    // the right bytes come back whole
    site.set(|k| {
        k.files.insert(ZIP_PATH.into(), zip.clone());
    });
    let got = rt.block_on(fetch(&net, &source_for(&site, &zip), &Stop::new()));
    assert_eq!(got.unwrap(), zip);
}

#[test]
fn size_over_cap_refused() {
    let zip = sample_zip();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let net = rt.block_on(async { net() });
    for served in [[&zip[..], b"and more"].concat(), zip[..zip.len() - 1].to_vec()] {
        site.set(|k| {
            k.files.insert(ZIP_PATH.into(), served.clone());
        });
        let got = rt.block_on(fetch(&net, &source_for(&site, &zip), &Stop::new()));
        assert_eq!(got, Err(DemoError::Mismatch));
    }
    // a source past the cap is refused before it asks
    let before = site.hits().len();
    let host = site.url("").trim_start_matches("http://").to_string();
    let huge = Source::for_tests(&site.url(ZIP_PATH), &[&host], MAX_ASSET + 1, &sha(&zip));
    assert_eq!(rt.block_on(fetch(&net, &huge, &Stop::new())), Err(DemoError::Mismatch));
    assert_eq!(site.hits().len(), before);
}

#[test]
fn hop_off_pinned_hosts_refused() {
    let zip = sample_zip();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let other = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    other.set(|k| {
        k.files.insert(ZIP_PATH.into(), zip.clone());
    });
    site.set(|k| {
        k.redirects.insert(ZIP_PATH.into(), other.url(ZIP_PATH));
    });
    let net = rt.block_on(async { net() });
    // a redirect to a host the source doesn't name is never followed
    let got = rt.block_on(fetch(&net, &source_for(&site, &zip), &Stop::new()));
    assert!(matches!(got, Err(DemoError::Net(_))), "{got:?}");
    assert!(other.hits().is_empty());
    // a first address off the hosts isn't asked either
    let host = site.url("").trim_start_matches("http://").to_string();
    let off = Source::for_tests(&other.url(ZIP_PATH), &[&host], zip.len() as u64, &sha(&zip));
    assert!(rt.block_on(fetch(&net, &off, &Stop::new())).is_err());
    assert!(other.hits().is_empty());
    // with both hosts named, the redirect is followed (as github.com's to its asset host is)
    let other_host = other.url("").trim_start_matches("http://").to_string();
    let both = Source::for_tests(&site.url(ZIP_PATH), &[&host, &other_host], zip.len() as u64, &sha(&zip));
    assert_eq!(rt.block_on(fetch(&net, &both, &Stop::new())).unwrap(), zip);
    assert_eq!(other.hits_to(ZIP_PATH).len(), 1);
}

#[test]
fn damaged_zip_refused() {
    let zip = sample_zip();
    let d = tempfile::tempdir().unwrap();
    // not a zip, cut short, empty
    for bad in [&b"not a zip at all"[..], &zip[..zip.len() / 2], &[]] {
        invalid(unpack(bad, d.path()));
        assert!(is_empty(d.path()));
    }
    // a picture's bytes changed after the zip was made: its CRC fails, and nothing is half-written
    let body = png(10);
    let one = zip_of(&[("Gallery/a.png", &body)]);
    let at = one.windows(body.len()).position(|w| w == body).unwrap();
    let mut flipped = one.clone();
    flipped[at + 20] ^= 1;
    assert!(unpack(&flipped, d.path()).is_err());
    unpack(&one, d.path()).unwrap();
    assert_eq!(std::fs::read(d.path().join("Gallery/a.png")).unwrap(), body);
}

#[test]
fn names_and_caps_checked() {
    let p = png(10);
    for name in [
        "../a.png",
        "Gallery/../a.png",
        "/abs/a.png",
        "top.png",
        "a/b/c.png",
        ".hidden/a.png",
        "Gallery/.a.png",
        "Gallery/",
        "Gal\\lery/a.png",
        "Gallery/a\u{7}.png",
        "credits.txt",
    ] {
        let d = tempfile::tempdir().unwrap();
        // a good entry first: nothing is written when a later one is refused
        let zip = zip_of(&[("Good/a.png", &p), (name, &p)]);
        let m = invalid(unpack(&zip, d.path()));
        assert!(!m.is_empty(), "{name}");
        assert!(is_empty(d.path()), "{name}: nothing written");
    }
    // a link is refused
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    w.add_symlink("Gallery/a.png", "/etc/passwd", zip::write::SimpleFileOptions::default())
        .unwrap();
    let link = w.finish().unwrap().into_inner();
    let d = tempfile::tempdir().unwrap();
    invalid(unpack(&link, d.path()));
    // too many entries
    let names: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("Gallery/{i}.png")).collect();
    let many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
    assert!(invalid(unpack(&zip_of(&many), d.path())).contains("300"));
    // one entry over its cap
    #[allow(clippy::cast_possible_truncation)]
    let big = vec![0u8; MAX_ENTRY_BYTES as usize + 1];
    assert!(invalid(unpack(&zip_of(&[("Gallery/big.png", &big)]), d.path())).contains("MiB"));
    assert!(is_empty(d.path()));
    // CREDITS.txt at the top is left out
    unpack(&sample_zip(), d.path()).unwrap();
    let mut top: Vec<String> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    top.sort();
    assert_eq!(top, ["Hokusai prints", "Still lifes"]);
}

fn adds_samples(keyed: bool) {
    let zip = sample_zip();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    site.set(|k| {
        k.files.insert(ZIP_PATH.into(), zip.clone());
    });
    let e = engine(keyed);
    let _seam = Seam::set(Some(source_for(&site, &zip)));
    let r = demo::add_samples(&e.dl, &e.lib, &Progress::default()).unwrap();
    assert_eq!((r.made.len(), r.imported, r.failed), (2, 3, 0), "{r:?}");
    e.lib.sync().unwrap();
    let mut titles: Vec<String> = e.lib.galleries().unwrap().into_iter().map(|g| g.title).collect();
    titles.sort();
    assert_eq!(titles, ["Hokusai prints", "Still lifes"]);
    // a second time, the pictures are already in the library; the galleries still come under free names
    let again = demo::add_samples(&e.dl, &e.lib, &Progress::default()).unwrap();
    assert_eq!((again.imported, again.duplicates), (0, 3), "{again:?}");
    // one GET, nothing personal: no cookie, the plain user agent
    let hits = site.hits_to(ZIP_PATH);
    assert_eq!(hits.len(), 2);
    for h in &hits {
        for (name, value) in &h.headers {
            assert!(
                ["host", "user-agent", "accept", "accept-encoding"].contains(&name.as_str()),
                "an unexpected header: {name}"
            );
            assert!(!value.contains("secret-cookie-value"));
        }
        assert_eq!(h.header("user-agent"), Some(mezzotint_core::download::UA));
    }
}

#[test]
fn adds_samples_plain() {
    adds_samples(false);
}

#[test]
fn adds_samples_keyed() {
    adds_samples(true);
}

/// The zip `tools/demo-asset.sh` wrote matches the pinned size and digest and unpacks into the manifest's galleries.
/// Run by name after building it, before uploading: `cargo nextest run -p mezzotint-core --test it --run-ignored only
/// -E 'test(real_asset_matches_the_pin)'`.
#[test]
#[ignore = "needs target/demo/mezzotint-demo-1.zip from tools/demo-asset.sh"]
fn real_asset_matches_the_pin() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bytes = std::fs::read(root.join("target/demo/mezzotint-demo-1.zip")).unwrap();
    let pinned = Source::for_tests(ASSET_URL, ALLOWED_HOSTS, SIZE, SHA256);
    check(&pinned, &bytes).unwrap();
    let d = tempfile::tempdir().unwrap();
    unpack(&bytes, d.path()).unwrap();
    let plan = mezzotint_core::import::plan_import(d.path()).unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("tools/demo-library/manifest.json")).unwrap()).unwrap();
    let galleries = manifest["galleries"].as_array().unwrap();
    let mut want: Vec<(String, usize)> = galleries
        .iter()
        .map(|g| {
            (
                g["title"].as_str().unwrap().to_string(),
                g["items"].as_array().unwrap().len(),
            )
        })
        .collect();
    want.sort();
    let got: Vec<(String, usize)> = plan.iter().map(|g| (g.title.clone(), g.pictures)).collect();
    assert_eq!(got, want);
}

/// `test-demo` (the seam pointing the sample pictures at a local zip) is defined in mezzotint-core's `[features]` and
/// turned on only from `[dev-dependencies]`, so a shipped build has no knob; and the seam's code is all behind the
/// feature.
#[test]
fn demo_url_knob_test_only() {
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
            } else if !t.starts_with('#') && t.contains("test-demo") {
                let defined = section == "[features]" && t.starts_with("test-demo =");
                assert!(
                    defined || section == "[dev-dependencies]",
                    "{}: test-demo turned on outside [dev-dependencies]: {section} {t}",
                    m.display()
                );
            }
        }
    }
    let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/demo.rs")).unwrap();
    let lines: Vec<&str> = src.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        if l.contains("pub static TEST_SOURCE") || l.contains("pub fn for_tests") {
            let above = &lines[i.saturating_sub(3)..i];
            assert!(
                above.iter().any(|a| a.contains("#[cfg(feature = \"test-demo\")]")),
                "line {} isn't behind the test-demo feature: {l}",
                i + 1
            );
        }
    }
    // `current` reads the seam only under the feature
    let current = src.split("pub fn current()").nth(1).unwrap();
    let before_read = current.split("TEST_SOURCE").next().unwrap();
    assert!(before_read.contains("#[cfg(feature = \"test-demo\")]"));
}
