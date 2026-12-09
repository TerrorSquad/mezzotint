//! The plugin directory (ADR 0025, decision 5): its signed list checked before it is read, its caps and hosts, each
//! plugin file checked by size and SHA-256, the fetch sending nothing but the GET, and the switch that keeps a
//! shipped build from asking at all. A local server and a test key stand in for the repository and the owner's key.
#![allow(clippy::unwrap_used)]

use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use stillroom_core::directory::{
    self, ALLOWED_HOSTS, DirectoryError, ENABLED, Entry, MAX_ENTRIES, MAX_INDEX_BYTES, Source, check_wasm, fetch_index,
    fetch_wasm, parse, verified, verify,
};
use stillroom_core::download::Stop;
use stillroom_core::download::queue::{Downloads, Env};
use stillroom_core::library::OpenLibrary;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TEST_KEY: [u8; 32] = [7; 32];
const WASM: &[u8] = b"\0asm a plugin's bytes, exactly these";

fn signing() -> SigningKey {
    SigningKey::from_bytes(&TEST_KEY)
}

fn public() -> [u8; 32] {
    signing().verifying_key().to_bytes()
}

fn sign(bytes: &[u8]) -> Vec<u8> {
    signing().sign(bytes).to_bytes().to_vec()
}

fn sha(b: &[u8]) -> String {
    use sha2::Digest;
    use std::fmt::Write;
    sha2::Sha256::digest(b).iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

fn entry_json(id: &str, url: &str) -> Value {
    json!({
        "id": id, "name": "Sample", "version": "1.0.0", "description": "A sample plugin",
        "author": "Someone", "homepage": "https://example.org/sample", "permissions": ["library.read"],
        "netHosts": [], "url": url, "sha256": sha(WASM), "size": WASM.len(), "minStillroom": "0.25"
    })
}

fn index_json(plugins: &[Value]) -> Vec<u8> {
    serde_json::to_vec(&json!({ "format": 1, "updated": "2026-12-16", "plugins": plugins })).unwrap()
}

fn pinned_hosts() -> Vec<String> {
    ALLOWED_HOSTS.iter().map(|h| (*h).to_string()).collect()
}

fn test_source(addr: SocketAddr) -> Source {
    let base = format!("http://{addr}");
    Source::for_tests(
        &format!("{base}/index.json"),
        &format!("{base}/index.json.sig"),
        &[&addr.to_string()],
        public(),
    )
}

fn invalid(r: Result<impl std::fmt::Debug, DirectoryError>) -> String {
    match r {
        Err(DirectoryError::Invalid(m)) => m,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// A local server: each path's bytes, and every request's head as it came.
struct Server {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<String>>>,
}

async fn serve(files: HashMap<String, Vec<u8>>) -> Server {
    let (listener, addr) = port().await;
    serve_on(listener, addr, files)
}

/// A bound port to name in a list before its server starts (the list names its own server).
async fn port() -> (tokio::net::TcpListener, SocketAddr) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = l.local_addr().unwrap();
    (l, a)
}

fn serve_on(listener: tokio::net::TcpListener, addr: SocketAddr, files: HashMap<String, Vec<u8>>) -> Server {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (files, log) = (Arc::new(files), seen.clone());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let (files, log) = (files.clone(), log.clone());
            tokio::spawn(async move {
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(head);
                let reply = match files.get(&path) {
                    Some(body) => {
                        let mut r = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        r.extend(body);
                        r
                    }
                    None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = s.write_all(&reply).await;
            });
        }
    });
    Server { addr, seen }
}

/// The server's files for a list naming `wasm_path` on `addr`, signed with the test key.
fn signed_files(addr: SocketAddr, wasm_path: &str, wasm: &[u8]) -> HashMap<String, Vec<u8>> {
    let index = index_json(&[entry_json("sample", &format!("http://{addr}{wasm_path}"))]);
    HashMap::from([
        ("/index.json".to_string(), index.clone()),
        ("/index.json.sig".to_string(), sign(&index)),
        (wasm_path.to_string(), wasm.to_vec()),
    ])
}

/// A server whose signed list names its own `wasm_path`.
async fn signed_server(wasm_path: &str, wasm: &[u8]) -> Server {
    let (listener, addr) = port().await;
    serve_on(listener, addr, signed_files(addr, wasm_path, wasm))
}

fn no_env(_: &str) -> Option<String> {
    None
}

/// An open library and its engine, let through to the loopback server, with a cookie for that host in the jar.
struct Engine {
    _d: tempfile::TempDir,
    data: std::path::PathBuf,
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
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "STILLROOM_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib, env, start_dir).unwrap();
    Engine { _d: d, data, dl }
}

fn files_under(root: &Path) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.push((p.display().to_string(), e.metadata().unwrap().len()));
            }
        }
    }
    out.sort();
    out
}

/// The seam is process-wide: tests that set it, or read the pinned source through it, take turns.
static SEAM: Mutex<()> = Mutex::new(());

struct Seam(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Seam {
    fn set(source: Option<Source>) -> Seam {
        let g = SEAM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *directory::TEST_SOURCE.write().unwrap() = source;
        Seam(g)
    }
}

impl Drop for Seam {
    fn drop(&mut self) {
        *directory::TEST_SOURCE.write().unwrap() = None;
    }
}

#[test]
fn signature_checked_before_parse() {
    let source = Source::for_tests("http://127.0.0.1/i", "http://127.0.0.1/s", &["127.0.0.1"], public());
    // not JSON at all: with a wrong signature it is refused as unsigned, never read (no parse error shows)
    let garbage = b"{ this is not json";
    assert_eq!(verified(&source, garbage, &[0; 64]), Err(DirectoryError::Signature));
    // signed, the same bytes reach the parser, which says why
    invalid(verified(&source, garbage, &sign(garbage)));
    // an index that breaks the format and has no good signature says only that it didn't check out
    let unknown = br#"{"format":1,"updated":"x","plugins":[],"extra":1}"#;
    let e = verified(&source, unknown, &[1; 64]).unwrap_err();
    assert_eq!(e, DirectoryError::Signature);
    assert_eq!(e.to_string(), directory::DIDNT_CHECK_OUT);
}

#[test]
fn bad_signature_refused() {
    let index = index_json(&[entry_json(
        "sample",
        "https://github.com/o/r/releases/download/v1/s.wasm",
    )]);
    let good = sign(&index);
    let key = public();
    verify(&key, &index, &good).unwrap();
    // another key's signature
    let other = SigningKey::from_bytes(&[9; 32]).sign(&index).to_bytes();
    assert_eq!(verify(&key, &index, &other), Err(DirectoryError::Signature));
    // a byte of the list changed after signing
    let mut tampered = index.clone();
    tampered[10] ^= 1;
    assert_eq!(verify(&key, &tampered, &good), Err(DirectoryError::Signature));
    // missing, short, long
    for sig in [&[][..], &good[..63], &[good.clone(), vec![0]].concat()[..]] {
        assert_eq!(verify(&key, &index, sig), Err(DirectoryError::Signature));
    }
    // the pinned placeholder key (a small-order point) verifies nothing, so an unset key can't be signed for
    assert_eq!(
        verify(&directory::PUBLIC_KEY, &index, &good),
        Err(DirectoryError::Signature)
    );
}

#[test]
fn unknown_field_refused() {
    let hosts = pinned_hosts();
    let url = "https://raw.githubusercontent.com/o/r/main/s.wasm";
    let top = serde_json::to_vec(&json!({ "format": 1, "updated": "x", "plugins": [], "note": "hi" })).unwrap();
    invalid(parse(&top, &hosts));
    let mut e = entry_json("sample", url);
    e["install"] = json!("anything");
    invalid(parse(&index_json(&[e]), &hosts));
    // a field left out is refused too
    let mut e = entry_json("sample", url);
    e.as_object_mut().unwrap().remove("sha256");
    invalid(parse(&index_json(&[e]), &hosts));
    // and the well-formed one reads
    let got = parse(&index_json(&[entry_json("sample", url)]), &hosts).unwrap();
    assert_eq!(got.plugins[0].net_hosts, Vec::<String>::new());
    assert_eq!(got.plugins[0].min_stillroom, "0.25");
}

#[test]
fn index_caps() {
    let hosts = pinned_hosts();
    let url = "https://raw.githubusercontent.com/o/r/main/s.wasm";
    let many: Vec<Value> = (0..=MAX_ENTRIES).map(|i| entry_json(&format!("p{i}"), url)).collect();
    assert!(invalid(parse(&index_json(&many), &hosts)).contains("500"));
    let fine: Vec<Value> = (0..MAX_ENTRIES).map(|i| entry_json(&format!("p{i}"), url)).collect();
    assert_eq!(parse(&index_json(&fine), &hosts).unwrap().plugins.len(), MAX_ENTRIES);
    // over 1 MiB, however well-formed
    let mut big = entry_json("big", url);
    big["description"] = json!("x".repeat(MAX_INDEX_BYTES));
    assert!(invalid(parse(&index_json(&[big]), &hosts)).contains("MiB"));
    let bad_format = serde_json::to_vec(&json!({ "format": 2, "updated": "x", "plugins": [] })).unwrap();
    invalid(parse(&bad_format, &hosts));
    let tweak = |k: &str, v: Value| {
        let mut e = entry_json("sample", url);
        e[k] = v;
        index_json(&[e])
    };
    invalid(parse(&tweak("size", json!(0)), &hosts));
    invalid(parse(&tweak("size", json!((32u64 << 20) + 1)), &hosts));
    invalid(parse(&tweak("sha256", json!("ABC")), &hosts));
    invalid(parse(&tweak("sha256", json!(sha(WASM).to_uppercase())), &hosts));
    invalid(parse(&tweak("homepage", json!("http://example.org/")), &hosts));
    invalid(parse(&tweak("id", json!("")), &hosts));
    let twice = index_json(&[entry_json("same", url), entry_json("same", url)]);
    invalid(parse(&twice, &hosts));
}

#[test]
fn wasm_url_host_allow_listed() {
    let hosts = pinned_hosts();
    for ok in [
        "https://raw.githubusercontent.com/TerrorSquad/stillroom-plugins-directory/main/p.wasm",
        "https://github.com/TerrorSquad/stillroom-plugins-directory/releases/download/v1/p.wasm",
    ] {
        assert!(directory::allowed_file(ok, &hosts), "{ok}");
        parse(&index_json(&[entry_json("p", ok)]), &hosts).unwrap();
    }
    for bad in [
        "https://example.org/p.wasm",
        "https://github.com.example.org/p.wasm",
        "https://raw.githubusercontent.com:8443/p.wasm",
        "http://raw.githubusercontent.com/p.wasm",
        "https://user:pw@github.com/p.wasm",
        "ftp://github.com/p.wasm",
        "not an address",
    ] {
        assert!(!directory::allowed_file(bad, &hosts), "{bad}");
        invalid(parse(&index_json(&[entry_json("p", bad)]), &hosts));
    }
}

#[tokio::test]
async fn wasm_checksum_mismatch_refused() {
    // the pure check: same length, other bytes
    let entry: Entry = parse(
        &index_json(&[entry_json("p", "https://github.com/p.wasm")]),
        &pinned_hosts(),
    )
    .unwrap()
    .plugins
    .remove(0);
    check_wasm(&entry, WASM).unwrap();
    let mut other = WASM.to_vec();
    other[5] ^= 1;
    assert_eq!(check_wasm(&entry, &other), Err(DirectoryError::Mismatch));
    // fetched: the server hands back other bytes of the listed length, and nothing comes back
    let server = signed_server("/p.wasm", &other).await;
    let net = net();
    let source = test_source(server.addr);
    let index = fetch_index(&net, &source, &Stop::new()).await.unwrap();
    let got = fetch_wasm(&net, &source, &index.plugins[0], &Stop::new()).await;
    assert_eq!(got, Err(DirectoryError::Mismatch));
}

#[tokio::test]
async fn wasm_size_mismatch_refused() {
    let entry: Entry = parse(
        &index_json(&[entry_json("p", "https://github.com/p.wasm")]),
        &pinned_hosts(),
    )
    .unwrap()
    .plugins
    .remove(0);
    assert_eq!(check_wasm(&entry, &WASM[1..]), Err(DirectoryError::Mismatch));
    assert_eq!(
        check_wasm(&entry, &[WASM, b"!"].concat()),
        Err(DirectoryError::Mismatch)
    );
    let net = net();
    for served in [[WASM, b"and more"].concat(), WASM[..4].to_vec()] {
        let server = signed_server("/p.wasm", &served).await;
        let source = test_source(server.addr);
        let index = fetch_index(&net, &source, &Stop::new()).await.unwrap();
        let got = fetch_wasm(&net, &source, &index.plugins[0], &Stop::new()).await;
        assert_eq!(got, Err(DirectoryError::Mismatch));
    }
}

#[test]
fn fetch_sends_no_cookie_and_nothing_else() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(signed_server("/p.wasm", WASM));
    let e = engine();
    let _seam = Seam::set(Some(test_source(server.addr)));
    let index = e.dl.directory_index().unwrap();
    e.dl.directory_wasm(&index.plugins[0]).unwrap();
    let seen = server.seen.lock().unwrap().clone();
    let paths: Vec<&str> = seen.iter().map(|h| h.split_whitespace().nth(1).unwrap()).collect();
    assert_eq!(paths, ["/index.json.sig", "/index.json", "/p.wasm"]);
    for head in &seen {
        let mut lines = head.split("\r\n");
        assert!(lines.next().unwrap().starts_with("GET /"), "{head}");
        assert!(!head.to_ascii_lowercase().contains("secret-cookie-value"), "{head}");
        for line in lines.filter(|l| !l.is_empty()) {
            let (name, value) = line.split_once(':').unwrap();
            let name = name.to_ascii_lowercase();
            assert!(
                ["host", "user-agent", "accept", "accept-encoding"].contains(&name.as_str()),
                "an unexpected header: {name}"
            );
            if name == "user-agent" {
                assert_eq!(value.trim(), stillroom_core::download::UA);
            }
        }
    }
}

#[test]
fn directory_disabled_in_release() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    const { assert!(!ENABLED, "the directory stays off until its repository is public") };
    let pinned = Source::pinned();
    assert!(!pinned.open());
    assert!(
        directory::INDEX_URL.starts_with("https://raw.githubusercontent.com/TerrorSquad/stillroom-plugins-directory/")
    );
    assert_eq!(directory::SIG_URL, format!("{}.sig", directory::INDEX_URL));
    // nothing is asked: a closed source answers before any request
    let net = rt.block_on(async { net() });
    let got = rt.block_on(fetch_index(&net, &pinned, &Stop::new()));
    assert_eq!(got, Err(DirectoryError::Closed));
    let entry: Entry = parse(
        &index_json(&[entry_json("p", "https://github.com/p.wasm")]),
        &pinned_hosts(),
    )
    .unwrap()
    .plugins
    .remove(0);
    let got = rt.block_on(fetch_wasm(&net, &pinned, &entry, &Stop::new()));
    assert_eq!(got, Err(DirectoryError::Closed));
    drop((net, rt));
    // and with no test seam set, the engine uses the pinned, closed source
    let _seam = Seam::set(None);
    assert_eq!(Source::current(), pinned);
    let e = engine();
    assert_eq!(e.dl.directory_index().unwrap_err(), directory::CLOSED);
}

/// `test-directory` (the seam pointing the directory at a test list and key) is defined in stillroom-core's
/// `[features]` and turned on only from `[dev-dependencies]`, so a shipped build has no knob; and the seam's code is
/// all behind the feature.
#[test]
fn directory_url_knob_test_only() {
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
            } else if !t.starts_with('#') && t.contains("test-directory") {
                let defined = section == "[features]" && t.starts_with("test-directory =");
                assert!(
                    defined || section == "[dev-dependencies]",
                    "{}: test-directory turned on outside [dev-dependencies]: {section} {t}",
                    m.display()
                );
            }
        }
    }
    let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/directory.rs")).unwrap();
    let lines: Vec<&str> = src.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        if l.contains("pub static TEST_SOURCE") || l.contains("pub fn for_tests") || l.contains("TEST_SOURCE\n") {
            let above = &lines[i.saturating_sub(3)..i];
            assert!(
                above.iter().any(|a| a.contains("#[cfg(feature = \"test-directory\")]")),
                "line {} isn't behind the test-directory feature: {l}",
                i + 1
            );
        }
    }
    // `current` reads the seam only under the feature
    let current = src.split("pub fn current()").nth(1).unwrap();
    let before_read = current.split("TEST_SOURCE").next().unwrap();
    assert!(before_read.contains("#[cfg(feature = \"test-directory\")]"));
}

#[test]
fn directory_with_fake_index() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(signed_server("/sample.wasm", WASM));
    let e = engine();
    // the engine's one-time archive import writes its mark at start: wait for it, so only our reads come after
    let mark = e.data.join("stillroom/archive/imported");
    for _ in 0..500 {
        if mark.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let before = files_under(&e.data);
    let seam = Seam::set(Some(test_source(server.addr)));
    let index = e.dl.directory_index().unwrap();
    assert_eq!(index.format, 1);
    assert_eq!(index.plugins.len(), 1);
    let p = &index.plugins[0];
    assert_eq!((p.id.as_str(), p.version.as_str()), ("sample", "1.0.0"));
    assert_eq!(p.permissions, ["library.read"]);
    let bytes = e.dl.directory_wasm(p).unwrap();
    assert_eq!(bytes, WASM);
    // held in memory only: the library's folder is as it was
    assert_eq!(files_under(&e.data), before);
    // a list the server changed after signing doesn't check out, through the engine as well
    drop(seam);
    let mut files = signed_files(server.addr, "/sample.wasm", WASM);
    files.insert("/index.json.sig".into(), sign(b"another list"));
    let tampered = rt.block_on(serve(files));
    let _seam = Seam::set(Some(test_source(tampered.addr)));
    assert_eq!(e.dl.directory_index().unwrap_err(), directory::DIDNT_CHECK_OUT);
}

fn net() -> stillroom_core::download::net::Net {
    use stillroom_core::download::net::{Net, NetConfig, Timeouts};
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = stillroom_core::download::settings::read_settings(lib.paths(), None, &no_env).unwrap();
    let jar = Arc::new(stillroom_core::download::cookies::load(&lib, &no_env, d.path(), 1_700_000_000_000.0).unwrap());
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
