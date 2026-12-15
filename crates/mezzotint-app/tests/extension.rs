//! The browser extension (`extension/`, M48): its generated constants in step with the engine, its manifests, its
//! permissions pinned, its ids matching the host's, no remote code, and its helpers run under node on fake pages
//! beside the bookmarklet.
#![allow(clippy::unwrap_used)]

use mezzotint_app::bookmarklet::{
    DEFAULT_PATTERN, TARGET, bookmarklet_code, encode_uri_component, extension_constants,
};
use mezzotint_app::install::CHROME_EXTENSION_ID;
use mezzotint_core::native_host::{FIREFOX_ID, HOST_NAME};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(root().join("extension").join(name)).unwrap()
}

fn manifest(browser: &str) -> Value {
    serde_json::from_str(&read(&format!("manifest.{browser}.json"))).unwrap()
}

/// Whether node can run the tests; a failure on CI, a skip elsewhere.
fn have_node() -> bool {
    if Command::new("node").arg("--version").output().is_ok() {
        return true;
    }
    assert!(std::env::var("CI").is_err(), "CI needs node");
    println!("skipped: node missing");
    false
}

fn node(args: &[&str]) -> String {
    let out = Command::new("node")
        .arg(root().join("tools/extension-run.mjs"))
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn gallery_js_matches_the_engine() {
    assert_eq!(read("gallery.js"), extension_constants());
}

#[test]
fn permissions_pinned() {
    for browser in ["firefox", "chrome"] {
        let m = manifest(browser);
        assert_eq!(m["manifest_version"], 3, "{browser}");
        let mut got: Vec<&str> = m["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap())
            .collect();
        got.sort_unstable();
        assert_eq!(
            got,
            ["activeTab", "contextMenus", "nativeMessaging", "scripting"],
            "{browser}"
        );
        for key in [
            "host_permissions",
            "optional_permissions",
            "optional_host_permissions",
            "content_scripts",
        ] {
            assert!(m.get(key).is_none(), "{browser} has {key}");
        }
        assert!(!m.to_string().contains("cookies"), "{browser}");
    }
}

#[test]
fn manifests_agree() {
    let (f, c) = (manifest("firefox"), manifest("chrome"));
    for key in ["name", "version", "description", "permissions", "icons", "action"] {
        assert_eq!(f[key], c[key], "{key}");
    }
    assert_eq!(f["name"], "Send to Mezzotint");
    assert_eq!(
        f["background"]["scripts"],
        serde_json::json!(["gallery.js", "background.js"])
    );
    assert_eq!(c["background"]["service_worker"], "background.js");
    assert_eq!(c["minimum_chrome_version"], "116");
    assert_eq!(f["browser_specific_settings"]["gecko"]["strict_min_version"], "121.0");
    for size in ["16", "32", "48", "128"] {
        let icon = f["icons"][size].as_str().unwrap();
        assert!(root().join("extension").join(icon).is_file(), "{icon}");
    }
}

#[test]
fn firefox_id_matches_host() {
    assert_eq!(
        manifest("firefox")["browser_specific_settings"]["gecko"]["id"],
        FIREFOX_ID
    );
}

/// Chrome's extension id: the first 16 bytes of the SHA-256 of the DER key, each nibble as `a`-`p`.
fn chrome_id(key_b64: &str) -> String {
    let (mut der, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in key_b64.bytes().filter(|&c| c != b'=') {
        let v = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
            .iter()
            .position(|&a| a == c)
            .unwrap();
        acc = (acc << 6) | u32::try_from(v).unwrap();
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            der.push(u8::try_from((acc >> bits) & 0xFF).unwrap());
        }
    }
    Sha256::digest(der)[..16]
        .iter()
        .flat_map(|b| [b >> 4, b & 15])
        .map(|n| char::from(b'a' + n))
        .collect()
}

#[test]
fn chrome_key_matches_pinned_id() {
    let Some(key) = manifest("chrome").get("key").and_then(Value::as_str).map(str::to_owned) else {
        println!("skipped: no key pinned yet");
        return;
    };
    assert_eq!(chrome_id(&key), CHROME_EXTENSION_ID);
}

#[test]
fn host_name_matches() {
    assert!(read("background.js").contains(&format!("\"{HOST_NAME}\"")));
}

#[test]
fn no_remote_code() {
    let js = read("background.js");
    for banned in [
        "fetch(",
        "XMLHttpRequest",
        "eval(",
        "new Function",
        "WebSocket",
        "import(",
    ] {
        assert!(!js.contains(banned), "background.js has {banned}");
    }
    assert!(
        !regex::Regex::new(r"https?:").unwrap().is_match(&js),
        "an http address in background.js"
    );
}

#[test]
fn node_pick_matches_bookmarklet() {
    if !have_node() {
        return;
    }
    let here = "https://example.org/";
    let pages: [(&str, &[&str]); 5] = [
        (
            here,
            &[
                "/gallery/2",
                "/gallery/1",
                "/gallery/2",
                "https://other.org/gallery/9",
                "/about",
                "/gallery/x",
            ],
        ),
        ("https://example.org/gallery/5", &["/gallery/6"]),
        (here, &["/about", "/contact"]),
        (
            "https://example.org/showfavorites.php?userid=1&folderid=2",
            &["/gallery/6"],
        ),
        (
            "https://example.org/showfavorites.php?userid=1",
            &["/gallery/6", "/gallery/7?x=1"],
        ),
    ];
    let bookmarklet = bookmarklet_code(DEFAULT_PATTERN);
    for (page, hrefs) in pages {
        let hrefs = serde_json::to_string(hrefs).unwrap();
        let picked: Vec<String> = serde_json::from_str(&node(&["pick", page, &hrefs])).unwrap();
        let bm = Command::new("node")
            .arg(root().join("tools/bookmarklet-run.mjs"))
            .args([&bookmarklet, page, &hrefs])
            .output()
            .unwrap();
        let sent = String::from_utf8(bm.stdout).unwrap();
        let want = format!("{TARGET}{}", encode_uri_component(&picked.join(" ")));
        assert_eq!(sent, want, "{page} {hrefs}");
    }
}

#[test]
fn node_fallback_link_encodes() {
    if !have_node() {
        return;
    }
    let urls = ["https://example.org/a b?x=1&y=é#z", "https://example.org/gallery/2"];
    let got: String = serde_json::from_str(&node(&["fallback", &serde_json::to_string(&urls).unwrap()])).unwrap();
    assert_eq!(got, format!("{TARGET}{}", encode_uri_component(&urls.join(" "))));
    // at most 1000 addresses go in one message
    assert_eq!(node(&["cap", "1500"]), "1000");
    assert_eq!(node(&["cap", "3"]), "3");
}

#[test]
fn node_outcome_of_each_answer() {
    if !have_node() {
        return;
    }
    let outcome =
        |answer: &str, failed: &str| -> Value { serde_json::from_str(&node(&["outcome", answer, failed])).unwrap() };
    let fallback = serde_json::json!({ "kind": "fallback" });
    assert_eq!(
        outcome(r#"{"ok":false,"why":"no-answer"}"#, "0"),
        serde_json::json!({ "kind": "badge", "text": "!", "title": "Mezzotint didn't answer; close it and try again." })
    );
    for answer in [
        r#"{"ok":false,"why":"not-running"}"#,
        r#"{"ok":false,"why":"no-socket"}"#,
        r#"{"ok":false,"why":"bad-message"}"#,
        r#"{"ok":false,"why":"something-new"}"#,
        "null",
    ] {
        assert_eq!(outcome(answer, "0"), fallback, "{answer}");
    }
    assert_eq!(outcome(r#"{"ok":true,"sent":3}"#, "1"), fallback, "a lastError wins");
    assert_eq!(outcome("null", "1"), fallback);
    assert_eq!(
        outcome(r#"{"ok":true,"sent":3,"ignored":0}"#, "0"),
        serde_json::json!({ "kind": "badge", "text": "3" })
    );
    // nothing usable was sent (a browser page): no badge, no fallback
    assert_eq!(
        outcome(r#"{"ok":true,"sent":0,"ignored":1}"#, "0"),
        serde_json::json!({ "kind": "none" })
    );
}
