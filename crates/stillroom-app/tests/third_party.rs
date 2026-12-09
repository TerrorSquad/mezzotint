//! The third-party licence list (assets/third-party.txt, `mise run licences`): it names every crate the release
//! ships, and accepts only the licences cargo-deny allows.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn toml_at(path: &str) -> toml::Table {
    let text = std::fs::read_to_string(root().join(path)).expect(path);
    text.parse().expect(path)
}

fn strings(value: &toml::Value) -> impl Iterator<Item = String> + '_ {
    value
        .as_array()
        .expect("an array")
        .iter()
        .map(|v| v.as_str().expect("a string").to_owned())
}

/// `name version` of every package stillroom-app (with dist's `cli` feature) needs on `target`: its normal and
/// build dependencies as `cargo tree` resolves them from Cargo.lock (no other tool), our own path crates left out.
fn shipped(target: &str) -> BTreeSet<String> {
    let out = Command::new(env!("CARGO"))
        .current_dir(root())
        .args([
            "tree",
            "--locked",
            "-p",
            "stillroom-app",
            "-F",
            "cli",
            "-e",
            "normal,build",
            "--prefix",
            "none",
        ])
        .args(["--format", "{p}", "--target", target])
        .output()
        .expect("cargo tree");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout)
        .expect("cargo tree prints UTF-8")
        .lines()
        // `name v1.2.3`, then ` (/path)` for a path crate, ` (registry or git source)` and ` (*)` when repeated
        .filter(|line| !line.contains(" (/"))
        .filter_map(|line| {
            let mut words = line.split(' ');
            Some(format!("{} {}", words.next()?, words.next()?.strip_prefix('v')?))
        })
        .collect()
}

#[test]
fn third_party_lists_every_crate() {
    let text = std::fs::read_to_string(root().join("crates/stillroom-app/assets/third-party.txt")).unwrap();
    let listed: BTreeSet<&str> = text
        .lines()
        .filter_map(|l| l.split_once(": ").map(|(crate_, _)| crate_))
        .collect();
    let about = toml_at("about.toml");
    let mut missing = BTreeSet::new();
    for target in strings(&about["targets"]) {
        missing.extend(shipped(&target).into_iter().filter(|c| !listed.contains(c.as_str())));
    }
    assert!(
        missing.is_empty(),
        "third-party.txt is stale (mise run licences); missing: {missing:?}"
    );
}

#[test]
fn third_party_licences_in_deny_allow_list() {
    let deny = toml_at("deny.toml");
    let licenses = &deny["licenses"];
    let mut allowed: BTreeSet<String> = strings(&licenses["allow"]).collect();
    for exception in licenses["exceptions"].as_array().unwrap() {
        allowed.extend(strings(&exception["allow"]));
    }
    let accepted: BTreeSet<String> = strings(&toml_at("about.toml")["accepted"]).collect();
    assert_eq!(
        accepted, allowed,
        "about.toml's accepted must be deny.toml's allow list and exceptions"
    );
}
