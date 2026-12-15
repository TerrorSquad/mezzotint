//! Guards over the repository's own files (M27, ADR 0027): every Cargo manifest's licence, CONTRIBUTING's commands
//! and links, a notice for every bundled or test picture, every fixture key allow-listed for the secret scan, and
//! the security files (SECURITY.md and the code of conduct name one contact, every test the threat model names
//! exists, the issue forms parse and ask for nothing private), and no tracked file names the app's earlier names
//! (ADR 0034). They read files only, by line where YAML is
//! concerned (no YAML dependency for a guard); nothing here builds or runs.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn read(rel: &str) -> String {
    fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Every file under `dir`, skipping build output, VCS data and vendored crates.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if !matches!(name.as_str(), "target" | ".git" | "node_modules" | "vendor") && !name.starts_with('.') {
                walk(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

#[test]
fn every_manifest_is_gpl3_or_later() {
    let mut files = Vec::new();
    walk(&root(), &mut files);
    let manifests: Vec<_> = files
        .iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "Cargo.toml"))
        .collect();
    // The workspace, its crates, the plugins and fuzz/: well over a handful.
    assert!(manifests.len() >= 10, "found only {} manifests", manifests.len());
    let mut bad = Vec::new();
    for path in manifests {
        let text = fs::read_to_string(path).unwrap();
        let doc: toml::Table = text.parse().unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let licence = doc
            .get("package")
            .or_else(|| doc.get("workspace").and_then(|w| w.get("package")))
            .and_then(|p| p.get("license"));
        let ok = match licence {
            Some(toml::Value::String(s)) => s == "GPL-3.0-or-later",
            // `license.workspace = true` inherits the workspace's, checked as its own manifest.
            Some(toml::Value::Table(t)) => t.get("workspace") == Some(&toml::Value::Boolean(true)),
            _ => false,
        };
        if !ok {
            bad.push(path.strip_prefix(root()).unwrap().display().to_string());
        }
    }
    assert!(
        bad.is_empty(),
        "manifests without license = \"GPL-3.0-or-later\": {bad:?}"
    );
}

#[test]
fn contributing_commands_exist() {
    let mise: toml::Table = read("mise.toml").parse().unwrap();
    let tasks = mise["tasks"].as_table().unwrap();
    let text = read("CONTRIBUTING.md");
    let named: Vec<&str> = text
        .split("mise run ")
        .skip(1)
        .map(|rest| {
            rest.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
                .next()
                .unwrap()
        })
        .collect();
    assert!(named.contains(&"check"), "CONTRIBUTING names `mise run check`");
    let missing: Vec<_> = named.iter().filter(|t| !tasks.contains_key(**t)).collect();
    assert!(
        missing.is_empty(),
        "CONTRIBUTING names tasks mise.toml lacks: {missing:?}"
    );
}

/// The relative targets of Markdown links, `[text](target)` and `[label]: target`, without anchors.
fn relative_links(text: &str) -> Vec<String> {
    let inline = regex::Regex::new(r"\]\(([^)\s]+)\)").unwrap();
    let reference = regex::Regex::new(r"(?m)^\[[^\]]+\]:\s*(\S+)").unwrap();
    inline
        .captures_iter(text)
        .chain(reference.captures_iter(text))
        .map(|c| c[1].split('#').next().unwrap().to_owned())
        .filter(|t| !t.is_empty() && !t.contains("://") && !t.starts_with("mailto:"))
        .collect()
}

#[test]
fn contributing_links_resolve() {
    let mut broken = Vec::new();
    // SECURITY.md and the threat model join once they exist (M27 T4); CONTRIBUTING always.
    for doc in ["CONTRIBUTING.md", "SECURITY.md", "docs/security/threat-model.md"] {
        let path = root().join(doc);
        if doc != "CONTRIBUTING.md" && !path.exists() {
            continue;
        }
        let text = read(doc);
        let base = path.parent().unwrap();
        for link in relative_links(&text) {
            if !base.join(&link).exists() {
                broken.push(format!("{doc}: {link}"));
            }
        }
    }
    assert!(broken.is_empty(), "links to files that don't exist: {broken:?}");
}

#[test]
fn relative_links_found() {
    let found = relative_links("[a](docs/x.md#top) [b](https://example.org)\n[c]: ../y.md\n[d]: mailto:a@example.org");
    assert_eq!(found, ["docs/x.md", "../y.md"]);
}

#[test]
fn fixture_pictures_have_a_notice() {
    let notices = read("THIRD-PARTY-NOTICES.md");
    let mut files = Vec::new();
    walk(
        &root().join("crates/mezzotint-core/tests/fixtures/pictures"),
        &mut files,
    );
    walk(&root().join("crates/mezzotint-app/assets"), &mut files);
    let pictures = [
        "png", "jpg", "jpeg", "jxl", "webp", "gif", "svg", "icns", "ttf", "otf", "woff", "woff2",
    ];
    let mut checked = 0;
    let mut missing = Vec::new();
    for path in files {
        let ext = path
            .extension()
            .map_or_else(String::new, |e| e.to_string_lossy().to_lowercase());
        if !pictures.contains(&ext.as_str()) {
            continue;
        }
        checked += 1;
        let name = path.file_name().unwrap().to_string_lossy();
        if !notices.contains(&format!("`{name}`")) {
            missing.push(path.strip_prefix(root()).unwrap().display().to_string());
        }
    }
    assert!(checked >= 30, "found only {checked} pictures");
    assert!(
        missing.is_empty(),
        "pictures with no row in THIRD-PARTY-NOTICES.md: {missing:?}"
    );
}

/// Every base64 string shaped like a 32-byte key (`MEZZOTINT_KEY`'s form) in the tree outside the allow-listed
/// paths matches one of `tools/scrub/allow.toml`'s fixture regexes: the scan silences only the throwaway keys the
/// tests use, so a real key anywhere else is never hidden by the list.
#[test]
fn fixture_keys_are_allow_listed() {
    let allow: toml::Value = toml::from_str(&read("tools/scrub/allow.toml")).unwrap();
    let mut regexes = Vec::new();
    let mut paths = Vec::new();
    for list in allow["allowlists"].as_array().unwrap() {
        for r in list.get("regexes").and_then(|v| v.as_array()).into_iter().flatten() {
            // gitleaks matches the whole finding against these
            regexes.push(regex::Regex::new(&format!("^(?:{})$", r.as_str().unwrap())).unwrap());
        }
        for p in list.get("paths").and_then(|v| v.as_array()).into_iter().flatten() {
            paths.push(regex::Regex::new(p.as_str().unwrap()).unwrap());
        }
    }
    let key = regex::Regex::new(r"[A-Za-z0-9+/]{43}=").unwrap();
    let root = root();
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut seen = 0;
    let mut unlisted = BTreeSet::new();
    for file in files {
        let rel = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if paths.iter().any(|p| p.is_match(&rel)) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&file) else { continue };
        for m in key.find_iter(&text) {
            seen += 1;
            if !regexes.iter().any(|r| r.is_match(m.as_str())) {
                unlisted.insert(format!("{rel}: {}", m.as_str()));
            }
        }
    }
    assert!(seen > 0, "no fixture key found: the walk or the shape is wrong");
    assert!(
        unlisted.is_empty(),
        "key-shaped strings not in allow.toml: {unlisted:?}"
    );
}

/// The one address security reports and conduct reports go to.
const CONTACT: &str = "goran@goranninkovic.com";

/// The email-shaped words a file names.
fn contacts(text: &str) -> BTreeSet<String> {
    text.split(|c: char| c.is_whitespace() || "<>()[],;`*".contains(c))
        .map(|w| w.trim_end_matches('.'))
        .filter(|w| w.contains('@') && w.contains('.') && !w.starts_with('@'))
        .map(str::to_owned)
        .collect()
}

#[test]
fn contact_is_the_address() {
    let security = contacts(&read("SECURITY.md"));
    assert_eq!(
        security,
        BTreeSet::from([CONTACT.to_owned()]),
        "SECURITY.md names the one contact"
    );
    let conduct = contacts(&read("CODE_OF_CONDUCT.md"));
    assert_eq!(
        conduct, security,
        "CODE_OF_CONDUCT.md and SECURITY.md name different contacts"
    );
}

/// Every Rust file under `dir`.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "target") {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Names of functions marked as tests (`#[test]`, `#[tokio::test]`, `#[gpui_kit::test]`, a proptest's `#[test]`)
/// within the three lines above them.
fn test_names() -> BTreeSet<String> {
    let mut files = Vec::new();
    for dir in ["crates", "plugins"] {
        rust_files(&root().join(dir), &mut files);
    }
    let mut names = BTreeSet::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let t = line.trim_start().trim_start_matches("async ");
            let Some(rest) = t.strip_prefix("fn ") else { continue };
            let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            let marked = lines[i.saturating_sub(3)..i].iter().any(|l| {
                let l = l.trim();
                l.starts_with("#[") && l.contains("test")
            });
            if marked {
                names.insert(name);
            }
        }
    }
    names
}

#[test]
fn threat_model_tests_exist() {
    let model = read("docs/security/threat-model.md");
    let tests = test_names();
    // a "Held by:" list runs from its line to the next blank line or the next "Held by:"
    let mut named = Vec::new();
    let mut in_list = false;
    for line in model.lines() {
        if line.contains("Held by:") {
            in_list = true;
        } else if line.trim().is_empty() || line.trim_start().starts_with("- ") {
            in_list = false;
        }
        if in_list {
            named.extend(line.split('`').skip(1).step_by(2).map(str::to_owned));
        }
    }
    assert!(named.len() >= 40, "too few tests named: {named:?}");
    let missing: Vec<_> = named.iter().filter(|n| !tests.contains(*n)).collect();
    assert!(
        missing.is_empty(),
        "the threat model names tests that don't exist: {missing:?}"
    );
}

/// The values of `key:` lines in a form, trimmed of quotes.
fn values<'a>(form: &'a str, key: &str) -> Vec<&'a str> {
    form.lines()
        .filter_map(|l| l.trim_start().trim_start_matches("- ").strip_prefix(key))
        .map(|v| v.trim().trim_matches('"'))
        .collect()
}

const FORMS: [&str; 4] = ["bug.yml", "feature.yml", "site-definition.yml", "site-broke.yml"];

#[test]
fn issue_forms_parse() {
    let dir = ".github/ISSUE_TEMPLATE";
    for name in FORMS {
        let form = read(&format!("{dir}/{name}"));
        assert!(!form.contains('\t'), "{name}: YAML takes no tabs");
        for key in ["name:", "description:", "body:"] {
            assert!(form.lines().any(|l| l.starts_with(key)), "{name}: no top-level {key}");
        }
        // every field has a type, and every input a label
        let types = values(&form, "type:");
        assert!(!types.is_empty(), "{name}: an empty body");
        for t in &types {
            assert!(
                ["markdown", "textarea", "input", "dropdown", "checkboxes"].contains(t),
                "{name}: unknown field type {t}"
            );
        }
        let inputs = types.iter().filter(|t| **t != "markdown").count();
        assert!(
            values(&form, "label:").len() >= inputs,
            "{name}: a field without a label"
        );
    }
    let config = read(&format!("{dir}/config.yml"));
    assert!(
        config.lines().any(|l| l.trim() == "blank_issues_enabled: false"),
        "blank issues stay off"
    );
    assert!(
        values(&config, "url:").iter().any(|u| u.ends_with("/SECURITY.md")),
        "config.yml links SECURITY.md"
    );
}

#[test]
fn bug_form_asks_nothing_private() {
    const PRIVATE: [&str; 8] = [
        "library",
        "key",
        "log",
        "screenshot",
        "picture",
        "cookie",
        "address",
        "path",
    ];
    const PRIVACY_BOX: &str = "I removed addresses, gallery names and anything private from this report.";
    for name in FORMS {
        let form = read(&format!(".github/ISSUE_TEMPLATE/{name}"));
        for label in values(&form, "label:") {
            // the privacy box, and the steps Report this site… fills in, which says the addresses are gone
            if label.starts_with("I removed addresses") || label.ends_with("with every address replaced") {
                continue;
            }
            let lower = label.to_lowercase();
            for word in PRIVATE {
                assert!(!lower.contains(word), "{name}: the field {label:?} asks for {word}");
            }
        }
    }
    for name in ["bug.yml", "site-broke.yml"] {
        let form = read(&format!(".github/ISSUE_TEMPLATE/{name}"));
        let lines: Vec<&str> = form.lines().collect();
        let at = lines
            .iter()
            .position(|l| l.contains(PRIVACY_BOX))
            .unwrap_or_else(|| panic!("{name}: the privacy checkbox"));
        assert_eq!(
            lines.get(at + 1).map(|l| l.trim()),
            Some("required: true"),
            "{name}: the privacy checkbox is required"
        );
    }
}

/// The website's logo and favicon are the app's own icon: the site kept the first one for weeks after the app's
/// changed (M28).
#[test]
fn site_icon_is_the_app_icon() {
    assert_eq!(
        read("site/icon.svg"),
        read("crates/mezzotint-app/assets/icon.svg"),
        "copy crates/mezzotint-app/assets/icon.svg over site/icon.svg"
    );
}

/// Neither of the app's earlier names appears in a tracked file, in any case (ADR 0034): nothing in Mezzotint refers
/// to them. `CHANGELOG.md` keeps past release notes as they were. Binary files (not UTF-8) are skipped.
#[test]
fn no_old_names() {
    // built from parts, so this file doesn't trip its own guard
    let words = [["still", "room"].concat(), ["lou", "pe"].concat()];
    let out = std::process::Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(root())
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git ls-files failed");
    let mut hits = Vec::new();
    for rel in String::from_utf8(out.stdout)
        .unwrap()
        .split('\0')
        .filter(|r| !r.is_empty())
    {
        if rel == "CHANGELOG.md" {
            continue;
        }
        let Some(text) = fs::read(root().join(rel)).ok().and_then(|b| String::from_utf8(b).ok()) else {
            continue;
        };
        for (n, line) in text.lines().enumerate() {
            let lower = line.to_lowercase();
            if words.iter().any(|w| lower.contains(w.as_str())) {
                hits.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(hits.is_empty(), "earlier names in tracked files:\n{}", hits.join("\n"));
}
