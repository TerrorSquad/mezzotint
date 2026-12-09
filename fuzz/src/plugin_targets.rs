//! The plugin manifest's fuzz body (M32, decision 10): a module of `fuzz/` (with its `plugins` feature) and of
//! mezzotint-plugins' `it` test binary, like `core_targets.rs`.

/// A component's manifest section: read and checked, an error and never a panic.
pub fn plugin_manifest(data: &[u8]) {
    let _ = mezzotint_plugins::manifest::Manifest::parse(data);
}

/// A target's name and its body.
pub type Target = (&'static str, fn(&[u8]));

pub const TARGETS: &[Target] = &[("plugin_manifest", plugin_manifest)];
