#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| stillroom_fuzz::app_targets::theme_import(data));
