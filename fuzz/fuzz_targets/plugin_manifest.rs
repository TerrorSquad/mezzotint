#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| stillroom_fuzz::plugin_targets::plugin_manifest(data));
