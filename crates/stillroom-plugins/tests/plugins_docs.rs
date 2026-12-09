//! `docs/plugins.md`, the authoring guide, against the host: its permission table names exactly `Permission::ALL`,
//! every WIT excerpt is in `wit/` as written, and its sample manifest is the sample's own and parses.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use stillroom_plugins::{Manifest, Permission};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn guide() -> String {
    std::fs::read_to_string(root().join("docs/plugins.md")).unwrap()
}

/// The fenced blocks of `lang` in the guide, as written.
fn blocks(text: &str, lang: &str) -> Vec<String> {
    let open = format!("```{lang}\n");
    text.split(&open)
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap().to_owned())
        .collect()
}

#[test]
fn plugins_docs_permissions_match() {
    let text = guide();
    let section = text.split("## Permissions").nth(1).unwrap();
    let table: Vec<&str> = section
        .lines()
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .skip(2)
        .map(|l| l.split('`').nth(1).unwrap())
        .collect();
    let all: Vec<&str> = Permission::ALL.iter().map(|p| p.as_str()).collect();
    assert_eq!(table, all, "the table lists every permission, in order");
}

#[test]
fn plugins_docs_wit_matches() {
    let mut wit = String::new();
    for f in std::fs::read_dir(root().join("crates/stillroom-plugins/wit")).unwrap() {
        wit.push_str(&std::fs::read_to_string(f.unwrap().path()).unwrap());
    }
    let excerpts = blocks(&guide(), "wit");
    assert!(excerpts.len() >= 3, "the guide shows the WIT");
    for e in excerpts {
        assert!(wit.contains(&e), "not in wit/ as written:\n{e}");
    }
}

#[test]
fn plugins_docs_manifest_is_the_samples() {
    let shown = blocks(&guide(), "toml").remove(0);
    let sample = std::fs::read_to_string(root().join("plugins/sample/manifest.toml")).unwrap();
    assert_eq!(shown, sample);
    Manifest::parse(shown.as_bytes()).unwrap();
}
