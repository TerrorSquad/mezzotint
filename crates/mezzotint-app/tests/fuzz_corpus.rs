//! The theme import fuzz target's seeds (`fuzz/seeds/theme_import/`) replayed on stable (M31 T10), through the
//! fuzzer's own body (`fuzz/src/app_targets.rs`).
#![allow(clippy::unwrap_used)]

#[path = "../../../fuzz/src/app_targets.rs"]
mod app_targets;

#[test]
fn fuzz_corpus_replays() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds");
    for (name, body) in app_targets::TARGETS {
        let mut seeds: Vec<_> = std::fs::read_dir(root.join(name))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        seeds.sort();
        assert!(seeds.len() >= 5, "{name} has its seeds");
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
