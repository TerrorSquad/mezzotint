#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| mezzotint_fuzz::plugin_targets::plugin_manifest(data));
