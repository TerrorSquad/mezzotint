//! The prebuilt plugin fixtures (M24 Task 3): committed `.wasm` files every plugin test loads, kept honest by their
//! sums and, where the wasm toolchain is installed, by a rebuild.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

const FIXTURES: [&str; 3] = ["misbehave-wasi.wasm", "misbehave.wasm", "sample.wasm"];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// `SHA256SUMS` as `(name, sum)` pairs, in its order.
fn sums(dir: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(dir.join("SHA256SUMS")).expect("SHA256SUMS");
    text.lines()
        .map(|line| {
            let (sum, name) = line.split_once("  ").expect("`<sum>  <name>` lines");
            (name.to_owned(), sum.to_owned())
        })
        .collect()
}

#[test]
fn fixtures_match_sums() {
    let dir = fixtures();
    let listed = sums(&dir);
    let names: Vec<&str> = listed.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, FIXTURES, "SHA256SUMS lists every fixture");
    for (name, sum) in listed {
        let bytes = std::fs::read(dir.join(&name)).expect("fixture");
        assert!(bytes.len() < 1024 * 1024, "{name} stays under 1 MiB");
        assert_eq!(
            hex(&Sha256::digest(&bytes)),
            sum,
            "{name} matches SHA256SUMS: `mise run plugin-fixture`"
        );
    }
}

/// Why the rebuild can't run here, or `None` when it can.
fn missing_toolchain() -> Option<&'static str> {
    let targets = Command::new("rustup").args(["target", "list", "--installed"]).output();
    match targets {
        Ok(out)
            if String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|t| t == "wasm32-unknown-unknown") => {}
        _ => return Some("the wasm32-unknown-unknown target isn't installed (`mise install`)"),
    }
    if Command::new("wasm-tools").arg("--version").output().is_err() {
        return Some("wasm-tools isn't on PATH (`mise install`)");
    }
    None
}

#[test]
fn fixtures_fresh() {
    if let Some(why) = missing_toolchain() {
        assert!(
            std::env::var_os("MEZZOTINT_REQUIRE_WASM").is_none(),
            "MEZZOTINT_REQUIRE_WASM is set but {why}"
        );
        println!("fixtures_fresh skipped: {why}");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = tempfile::tempdir().expect("temp dir");
    let status = Command::new(root.join("tools/plugin-fixture.sh"))
        .arg(out.path())
        .status()
        .expect("run tools/plugin-fixture.sh");
    assert!(status.success(), "tools/plugin-fixture.sh failed");
    for name in FIXTURES.iter().copied().chain(["SHA256SUMS"]) {
        let fresh = std::fs::read(out.path().join(name)).expect("rebuilt fixture");
        let committed = std::fs::read(fixtures().join(name)).expect("committed fixture");
        assert!(
            fresh == committed,
            "{name} is stale: run `mise run plugin-fixture` and commit the result"
        );
    }
}

fn leb128(bytes: &[u8], at: &mut usize) -> usize {
    let (mut n, mut shift) = (0, 0);
    loop {
        let byte = bytes[*at];
        *at += 1;
        n |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return n;
        }
        shift += 7;
    }
}

/// The payload of the component's top-level custom section `name` (what `embed-manifest` appended).
fn custom_section<'a>(bytes: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let mut at = 8;
    while at < bytes.len() {
        let id = bytes[at];
        at += 1;
        let size = leb128(bytes, &mut at);
        let end = at + size;
        if id == 0 {
            let mut inner = at;
            let len = leb128(bytes, &mut inner);
            if &bytes[inner..inner + len] == name.as_bytes() {
                return Some(&bytes[inner + len..end]);
            }
        }
        at = end;
    }
    None
}

#[test]
fn fixture_manifests_parse() {
    for name in FIXTURES {
        let bytes = std::fs::read(fixtures().join(name)).expect("fixture");
        let section = custom_section(&bytes, mezzotint_plugins::manifest::SECTION).expect("a manifest section");
        let manifest = mezzotint_plugins::Manifest::parse(section).expect("manifest");
        assert_eq!(manifest.id, name.trim_end_matches(".wasm").trim_end_matches("-wasi"));
    }
}
