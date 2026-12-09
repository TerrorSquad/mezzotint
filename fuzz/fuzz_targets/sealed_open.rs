#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| stillroom_fuzz::core_targets::sealed_open(data));
