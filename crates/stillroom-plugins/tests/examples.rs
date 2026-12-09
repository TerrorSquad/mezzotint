//! The first-party example plugins (M24): `plugins/examples/dist/` holds their committed components. Each matches its
//! sum, loads through the runtime, and declares exactly the permissions its imports and entries need, nothing more.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use stillroom_plugins::Permission;
use stillroom_plugins::permission::{Need, need_of};
use stillroom_plugins::runtime::{Hook, Runtime};
use wasmtime::component::Component;

/// Each example, the permissions it declares and the one hook it offers for real.
const EXAMPLES: [(&str, &[Permission], Hook); 4] = [
    ("cbz-import.wasm", &[Permission::LibraryWrite], Hook::Importer),
    (
        "contact-sheet.wasm",
        &[
            Permission::LibraryRead,
            Permission::PicturesRead,
            Permission::FilesExport,
        ],
        Hook::Exporter,
    ),
    (
        "crop.wasm",
        &[
            Permission::LibraryRead,
            Permission::PicturesRead,
            Permission::LibraryWrite,
            Permission::UiMenu,
        ],
        Hook::PictureAction,
    ),
    ("psd.wasm", &[Permission::Decode], Hook::Decoder),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dist() -> PathBuf {
    root().join("plugins/examples/dist")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[test]
fn examples_match_sums() {
    let text = std::fs::read_to_string(dist().join("SHA256SUMS")).expect("SHA256SUMS");
    let listed: Vec<(&str, &str)> = text
        .lines()
        .map(|line| {
            let (sum, name) = line.split_once("  ").expect("`<sum>  <name>` lines");
            (name, sum)
        })
        .collect();
    let names: Vec<&str> = listed.iter().map(|(n, _)| *n).collect();
    let expected: Vec<&str> = EXAMPLES.iter().map(|(n, ..)| *n).collect();
    assert_eq!(names, expected, "SHA256SUMS lists every example");
    for (name, sum) in listed {
        let bytes = std::fs::read(dist().join(name)).expect("example");
        assert!(bytes.len() < 2 * 1024 * 1024, "{name} stays under 2 MiB");
        assert_eq!(
            hex(&Sha256::digest(&bytes)),
            sum,
            "{name} matches SHA256SUMS: `mise run plugin-examples`"
        );
    }
}

#[test]
fn examples_declare_what_they_use_and_nothing_more() {
    let rt = Runtime::new().expect("runtime");
    for (name, declared, hook) in EXAMPLES {
        let bytes = std::fs::read(dist().join(name)).expect("example");
        let loaded = rt.load(&bytes).unwrap_or_else(|e| panic!("{name} loads: {e}"));
        let manifest = loaded.manifest();
        assert_eq!(manifest.id, name.trim_end_matches(".wasm"));
        let declared: BTreeSet<Permission> = declared.iter().copied().collect();
        assert_eq!(manifest.permissions, declared, "{name}'s manifest");
        assert!(loaded.offers(hook), "{name} offers {}", hook.as_str());

        // What the component imports, plus the menu for actions, is every permission it declares.
        let component = Component::new(rt_engine(), &bytes).expect("compiles");
        let mut used: BTreeSet<Permission> = component
            .component_type()
            .imports(rt_engine())
            .filter_map(|(import, _)| match need_of(import) {
                Some(Need::Permission(p)) => Some(p),
                _ => None,
            })
            .collect();
        if !manifest.actions.is_empty() {
            used.insert(Permission::UiMenu);
        }
        if !manifest.decoders.is_empty() {
            used.insert(Permission::Decode);
        }
        assert_eq!(used, declared, "{name} declares only what it uses");
    }
}

/// An engine for reading a component's imports (the runtime keeps its own private).
fn rt_engine() -> &'static wasmtime::Engine {
    static ENGINE: std::sync::OnceLock<wasmtime::Engine> = std::sync::OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut config = wasmtime::Config::new();
        config.wasm_component_model(true);
        wasmtime::Engine::new(&config).expect("engine")
    })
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
fn examples_fresh() {
    if let Some(why) = missing_toolchain() {
        assert!(
            std::env::var_os("STILLROOM_REQUIRE_WASM").is_none(),
            "STILLROOM_REQUIRE_WASM is set but {why}"
        );
        println!("examples_fresh skipped: {why}");
        return;
    }
    let out = tempfile::tempdir().expect("temp dir");
    let status = Command::new(root().join("tools/plugin-examples.sh"))
        .arg(out.path())
        .status()
        .expect("run tools/plugin-examples.sh");
    assert!(status.success(), "tools/plugin-examples.sh failed");
    for name in EXAMPLES.iter().map(|(n, ..)| *n).chain(["SHA256SUMS"]) {
        let fresh = std::fs::read(out.path().join(name)).expect("rebuilt example");
        let committed = std::fs::read(dist().join(name)).expect("committed example");
        assert!(
            fresh == committed,
            "{name} is stale: run `mise run plugin-examples` and commit the result"
        );
    }
}
