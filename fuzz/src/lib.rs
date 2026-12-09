//! Mezzotint's fuzz targets (M32, decision 10). Run with `mise run fuzz <target>` (nightly through rustup, never
//! pinned in mise.toml). The bodies live here so core's and the plugin host's stable test suites replay the same
//! code over `seeds/` (`fuzz_corpus_replays`).
pub mod core_targets;
#[cfg(feature = "plugins")]
pub mod plugin_targets;
#[cfg(feature = "app")]
pub mod app_targets;
