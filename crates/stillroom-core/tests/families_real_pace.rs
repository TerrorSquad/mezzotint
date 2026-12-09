//! The one family test at the real pace, in a binary of its own: the request-gap scale (`PACE_PER_MILLE`) is
//! process-wide, so no scaled test may run beside it, whatever the test runner.
#![allow(clippy::unwrap_used)]

mod families_common;

use families_common::{crawl_delay_kept, engine_paced, saved};
use std::time::Duration;
use stillroom_fake_site::Family;

/// robots.txt's `Crawl-delay: 1` keeps every page a second apart, jittered from x0.75; 700 ms leaves room for a
/// request noted late. A WordPress post: the post, then three REST pages.
#[test]
fn real_crawl_delay_kept() {
    let e = engine_paced(Family::WordPress, 1000, |_| {});
    e.dl.assign_site("127.0.0.1", Some("wordpress")).unwrap();
    let job = e.download("/2024/05/a-day-out/");
    assert_eq!(saved(&job), 9, "{job:?}");
    crawl_delay_kept(&e.site, &["/wp-content/uploads/"], 4, Duration::from_millis(700));
}

/// The scale can only speed a test up, so a shipped engine must never have it: the `test-pace` feature is turned on
/// only in `[dev-dependencies]` (as is `test-http`, models over plain http), never in a crate's `[dependencies]` or another feature.
#[test]
fn pace_knob_test_only() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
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
            } else if !t.starts_with('#') {
                // test-http (models over plain http), test-hooks (a conversion's crash stops, a file vanishing
                // mid-backup) and test-argon are held to the same rule as test-pace; test-hooks may also be turned
                // on by stillroom-app's test-support, itself test-only (`test_support_test_only`)
                for feature in ["test-pace", "test-http", "test-hooks", "test-argon"] {
                    if t.contains(feature) {
                        let defined = section == "[features]" && t.starts_with(&format!("{feature} ="));
                        let via_support =
                            feature == "test-hooks" && section == "[features]" && t.starts_with("test-support =");
                        assert!(
                            defined || via_support || section == "[dev-dependencies]",
                            "{}: {feature} turned on outside [dev-dependencies]: {section} {t}",
                            m.display()
                        );
                    }
                }
            }
        }
    }
    let net = std::fs::read_to_string(root.join("crates/stillroom-core/src/download/net.rs")).unwrap();
    assert_eq!(
        knob_attributes(&net),
        Some(vec![
            "#[cfg(feature = \"test-pace\")]".to_string(),
            "#[doc(hidden)]".to_string()
        ]),
        "the static must carry the cfg itself"
    );

    // the cheap-Argon2 and low-import-cap seams: test-hooks only, so a shipped build always wraps at the real cost
    // and refuses at the real cap
    let hooks = vec![
        "#[cfg(feature = \"test-hooks\")]".to_string(),
        "#[doc(hidden)]".to_string(),
    ];
    for (file, name) in [("passphrase.rs", "CHEAP_NEW_WRAPS"), ("import.rs", "TEST_MAX_FILES")] {
        let src = std::fs::read_to_string(root.join("crates/stillroom-core/src").join(file)).unwrap();
        assert_eq!(
            static_attributes(&src, name),
            Some(hooks.clone()),
            "{file}: {name} carries the cfg itself"
        );
        let uses: Vec<usize> = src.match_indices(name).map(|(i, _)| i).collect();
        assert_eq!(
            uses.len(),
            2,
            "{file}: {name} is declared and read once, in the gated branch"
        );
        assert!(
            src[..uses[1]].rfind("#[cfg(feature = \"test-hooks\")]").unwrap() > src[..uses[1]].rfind("fn ").unwrap(),
            "{file}: {name} is read only under test-hooks"
        );
    }

    // a release build never compiles dev-dependencies: resolver 2 or later keeps their features out of a plain
    // `cargo build`, and neither CI's release build nor dist's asks for test, example or bench targets
    let workspace = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(
        workspace
            .lines()
            .any(|l| l.trim() == "resolver = \"3\"" || l.trim() == "resolver = \"2\""),
        "the workspace needs resolver 2 or later"
    );
    for f in [
        ".github/workflows/release.yml",
        ".github/workflows/ci.yml",
        "dist-workspace.toml",
    ] {
        let text = std::fs::read_to_string(root.join(f)).unwrap();
        for line in text.lines().filter(|l| l.contains("build") && !l.contains("clippy")) {
            for flag in ["--all-targets", "--examples", "--tests", "--benches", "test-pace"] {
                assert!(!line.contains(flag), "{f}: a build line asks for {flag}: {line}");
            }
        }
    }
}

/// The attributes written directly on `pub static PACE_PER_MILLE` (doc comments skipped), in order; `None` when
/// the static isn't there.
fn knob_attributes(src: &str) -> Option<Vec<String>> {
    static_attributes(src, "PACE_PER_MILLE")
}

/// The attributes written directly on `pub static <name>` (doc comments skipped), in order; `None` when it isn't there.
fn static_attributes(src: &str, name: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = src.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.trim_start().starts_with(&format!("pub static {name}:")))?;
    let mut attrs: Vec<String> = lines[..at]
        .iter()
        .rev()
        .map(|l| l.trim())
        .take_while(|l| l.starts_with("#[") || l.starts_with("///"))
        .filter(|l| l.starts_with("#["))
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    attrs.reverse();
    Some(attrs)
}

#[test]
fn knob_attributes_read_only_the_statics_own() {
    let gated = "x\n#[cfg(feature = \"test-pace\")]\n/// doc\n#[doc(hidden)]\npub static PACE_PER_MILLE: u8 = 0;";
    assert_eq!(
        knob_attributes(gated),
        Some(vec![
            "#[cfg(feature = \"test-pace\")]".to_string(),
            "#[doc(hidden)]".to_string()
        ])
    );
    // a cfg on an item above, with a blank line or code between, isn't the static's
    let apart = "#[cfg(feature = \"test-pace\")]\nfn f() {}\n#[doc(hidden)]\npub static PACE_PER_MILLE: u8 = 0;";
    assert_eq!(knob_attributes(apart), Some(vec!["#[doc(hidden)]".to_string()]));
    let blank = "#[cfg(feature = \"test-pace\")]\n\npub static PACE_PER_MILLE: u8 = 0;";
    assert_eq!(knob_attributes(blank), Some(vec![]));
    assert_eq!(knob_attributes("nothing"), None);
}
