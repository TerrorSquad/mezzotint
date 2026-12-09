//! The plugin manifest fuzz target's seeds (`fuzz/seeds/plugin_manifest/`) replayed on stable (M32, decision 10),
//! through the fuzzer's own body (`fuzz/src/plugin_targets.rs`).
#![allow(clippy::unwrap_used)]

#[path = "../../../fuzz/src/plugin_targets.rs"]
mod plugin_targets;

#[test]
fn fuzz_corpus_replays() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds");
    for (name, body) in plugin_targets::TARGETS {
        let mut seeds: Vec<_> = std::fs::read_dir(root.join(name))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        seeds.sort();
        assert!(!seeds.is_empty(), "{name} has no seeds");
        for seed in seeds {
            let bytes = std::fs::read(&seed).unwrap();
            assert!(
                std::panic::catch_unwind(|| body(&bytes)).is_ok(),
                "{name} panicked on {}",
                seed.display()
            );
        }
    }
}
