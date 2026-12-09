//! The fuzz targets' seeds (`fuzz/seeds/<target>/`) replayed on stable (M32, decision 10): the bodies are the
//! fuzzer's own (`fuzz/src/core_targets.rs`), so a crash it found, once its input is a seed, is a regular test here.
#[path = "../../../fuzz/src/core_targets.rs"]
mod core_targets;

#[test]
fn fuzz_corpus_replays() {
    let n = core_targets::replay(core_targets::TARGETS);
    assert!(n >= core_targets::TARGETS.len(), "{n} seeds");
}
