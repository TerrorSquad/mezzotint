#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| mezzotint_fuzz::app_targets::theme_import(data));
