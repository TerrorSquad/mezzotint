#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| mezzotint_fuzz::core_targets::query_parse(data));
