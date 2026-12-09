//! The `net` permission's plugin side (ADR 0025): `net-hosts` in the manifest, the granted subset in
//! `plugins.json`, an M24 file still opening, and no network crate anywhere in this crate (every request goes
//! through mezzotint-core's `Net`).

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use mezzotint_core::library::OpenLibrary;
use mezzotint_plugins::grants::{self, GrantsError, Installed};
use mezzotint_plugins::manifest::{MAX_NET_HOSTS, ManifestError};
use mezzotint_plugins::runtime::Runtime;
use mezzotint_plugins::{Manifest, Permission};

fn manifest(permissions: &str, hosts: Option<&str>) -> String {
    let hosts = hosts.map_or_else(String::new, |h| format!("net-hosts = [{h}]\n"));
    format!("id = \"reader\"\nname = \"Reader\"\nversion = \"1\"\npermissions = [{permissions}]\n{hosts}")
}

/// A component carrying `manifest` and importing nothing.
fn component(manifest: &str) -> Vec<u8> {
    let escaped = manifest.replace('"', "\\\"").replace('\n', "\\n");
    wat::parse_str(format!(r#"(component (@custom "stillroom-plugin" "{escaped}"))"#)).unwrap()
}

fn library() -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
    (d, data, lib)
}

fn hosts(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(ToString::to_string).collect()
}

#[test]
fn net_without_hosts_refused() {
    let m = |p: &str, h: Option<&str>| Manifest::parse(manifest(p, h).as_bytes());
    assert_eq!(m("\"net\"", None), Err(ManifestError::NetWithoutHosts));
    assert_eq!(m("\"net\"", Some("")), Err(ManifestError::NetWithoutHosts));
    assert_eq!(
        m("\"ui.menu\"", Some("\"example.org\"")),
        Err(ManifestError::Needs("net-hosts", Permission::Net)),
        "hosts without net"
    );
    let ok = m("\"net\"", Some("\"example.org\", \"*.example.net\"")).unwrap();
    assert_eq!(ok.net_hosts, ["example.org", "*.example.net"]);
    for bad in [
        "*",
        "*.co.uk",
        "127.0.0.1",
        "example.org:443",
        "www.example.org",
        "localhost",
    ] {
        assert_eq!(
            m("\"net\"", Some(&format!("\"{bad}\""))),
            Err(ManifestError::BadHost(bad.into())),
            "{bad}"
        );
    }
    assert_eq!(
        m("\"net\"", Some("\"example.org\", \"example.org\"")),
        Err(ManifestError::BadHost("example.org".into())),
        "twice"
    );
    let many: Vec<String> = (0..=MAX_NET_HOSTS).map(|i| format!("\"site{i}.example\"")).collect();
    assert_eq!(MAX_NET_HOSTS, 16);
    assert_eq!(
        m("\"net\"", Some(&many.join(", "))),
        Err(ManifestError::TooMany("net-hosts"))
    );
    // and at install
    let rt = Runtime::new().unwrap();
    assert!(grants::install(&rt, component(&manifest("\"net\"", None))).is_err());
}

#[test]
fn net_hosts_subset_granted() {
    let rt = Runtime::new().unwrap();
    let (_d, data, lib) = library();
    let v1 = component(&manifest("\"net\"", Some("\"example.org\", \"*.example.net\"")));
    let net = BTreeSet::from([Permission::Net]);
    grants::install(&rt, v1)
        .unwrap()
        .commit_with_hosts(&lib, &net, &hosts(&["example.org", "evil.test"]), false)
        .unwrap();
    let p = Installed::read(&lib).unwrap().get("reader").unwrap().clone();
    assert_eq!(p.asked_hosts, hosts(&["example.org", "*.example.net"]));
    assert_eq!(
        p.net_hosts,
        hosts(&["example.org"]),
        "only what was ticked and asked for"
    );
    let file: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("stillroom/plugins.json")).unwrap()).unwrap();
    assert_eq!(file["plugins"][0]["netHosts"], serde_json::json!(["example.org"]));
    // one more, one back, one never asked for
    grants::grant_host(&lib, "reader", "*.example.net").unwrap();
    assert!(matches!(
        grants::grant_host(&lib, "reader", "evil.test"),
        Err(GrantsError::HostNotAsked(_))
    ));
    grants::revoke_host(&lib, "reader", "example.org").unwrap();
    let installed = Installed::read(&lib).unwrap();
    assert_eq!(installed.get("reader").unwrap().net_hosts, hosts(&["*.example.net"]));
    // an update asking for a new host: the old grants it still asks for carry, the new one starts unticked
    let v2 = component(
        &manifest("\"net\"", Some("\"*.example.net\", \"example.com\"")).replace("version = \"1\"", "version = \"2\""),
    );
    let pending = grants::install(&rt, v2).unwrap();
    assert_eq!(pending.carried_hosts(&installed), hosts(&["*.example.net"]));
    pending.commit(&lib, &net, true).unwrap();
    let p = Installed::read(&lib).unwrap().get("reader").unwrap().clone();
    assert_eq!(p.net_hosts, hosts(&["*.example.net"]));
    assert_eq!(p.asked_hosts, hosts(&["*.example.net", "example.com"]));
}

#[test]
fn m24_file_still_opens() {
    let rt = Runtime::new().unwrap();
    let (_d, data, lib) = library();
    let wasm = component(&manifest("\"library.read\"", None));
    grants::install(&rt, wasm)
        .unwrap()
        .commit(&lib, &BTreeSet::from([Permission::LibraryRead]), false)
        .unwrap();
    // the entry as M24 wrote it: no askedHosts, no netHosts; and a key from some later build
    let path = data.join("stillroom/plugins.json");
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let entry = v["plugins"][0].as_object_mut().unwrap();
    entry.remove("askedHosts");
    entry.remove("netHosts");
    entry.insert("source".into(), serde_json::json!("file"));
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    let installed = Installed::read(&lib).unwrap();
    let p = installed.get("reader").unwrap();
    assert!(p.damage.is_none(), "{:?}", p.damage);
    assert!(p.on);
    assert_eq!(p.granted, BTreeSet::from([Permission::LibraryRead]));
    assert!(p.asked_hosts.is_empty() && p.net_hosts.is_empty());
    grants::set_on(&lib, "reader", false).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(v["plugins"][0]["source"], "file", "unknown keys kept");
    // an entry whose hosts aren't a list of names doesn't read: damaged, never guessed
    let mut v = v;
    v["plugins"][0]["netHosts"] = serde_json::json!("example.org");
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    assert!(Installed::read(&lib).unwrap().plugins[0].damage.is_some());
}

/// Every source file under `dir`, recursively.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs" || x == "toml") {
            out.push(p);
        }
    }
}

#[test]
fn plugins_name_no_network_crate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("Cargo.toml")];
    sources(&root.join("src"), &mut files);
    let banned = [
        "reqwest",
        "hyper",
        "TcpStream",
        "TcpListener",
        "UdpSocket",
        "std::net",
        "tokio::net",
        "ureq",
        "curl",
    ];
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for b in banned {
            assert!(
                !text.contains(b),
                "{} names {b}: a plugin's requests go only through Net",
                f.display()
            );
        }
    }
}
