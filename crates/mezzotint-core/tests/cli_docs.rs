//! `docs/cli.md` stays complete: every command the CLI's help lists, every JSON field its outputs carry (read from
//! `cli`'s snapshots of them) and every exit code and error kind.
#![allow(clippy::unwrap_used)]
use crate::common;

use serde_json::Value;
use std::collections::BTreeSet;

fn keys(v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                out.insert(k.clone());
                keys(v, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|v| keys(v, out)),
        _ => {}
    }
}

#[test]
fn cli_docs_complete() {
    let doc = std::fs::read_to_string(common::root().join("docs/cli.md")).unwrap();
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    let commands: Vec<&str> = help
        .lines()
        .filter_map(|l| {
            l.strip_prefix("  ")
                .filter(|r| !r.starts_with(' '))?
                .split_whitespace()
                .next()
        })
        .filter(|w| w.chars().all(|c| c.is_ascii_lowercase()))
        .collect();
    assert!(commands.len() >= 7, "{help}");
    for c in commands {
        assert!(doc.contains(&format!("### `{c}")), "docs/cli.md has no section for {c}");
    }
    let mut fields = BTreeSet::new();
    let snaps = common::root().join("crates/mezzotint-core/tests/snapshots");
    for e in std::fs::read_dir(snaps).unwrap() {
        let path = e.unwrap().path();
        if !path.file_name().unwrap().to_string_lossy().starts_with("it__cli__cli_") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        // the snapshot's header ends at the second `---`
        let body = text.splitn(3, "---\n").nth(2).unwrap();
        keys(&serde_json::from_str(body).unwrap(), &mut fields);
    }
    for f in ["galleries", "pictures", "jobs", "status", "kind", "error"] {
        assert!(fields.contains(f), "the snapshots carry {f}");
    }
    for f in &fields {
        assert!(
            doc.contains(&format!("`{f}`")),
            "docs/cli.md doesn't name the field {f}"
        );
    }
    // a headless download runs the engine as the window would: it says what else that does
    let download = doc.split("### `download").nth(1).unwrap();
    assert!(
        download.contains("queued") && download.contains("subscription"),
        "docs/cli.md's download says it carries on queued downloads and due subscription checks"
    );
    for code in 0..=4 {
        assert!(
            doc.contains(&format!("| {code} |")),
            "docs/cli.md has no row for exit code {code}"
        );
    }
    for kind in ["usage", "failed", "paused", "busy"] {
        assert!(
            doc.contains(&format!("`{kind}`")),
            "docs/cli.md doesn't name the error kind {kind}"
        );
    }
}
