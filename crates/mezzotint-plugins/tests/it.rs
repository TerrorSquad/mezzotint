//! The crate's integration tests in one binary: each tests/*.rs used to link the whole crate graph on its
//! own. A new test file is a `mod` here, not a new binary (see CLAUDE.md, Commands).

mod caps;
mod decoders;
mod examples;
mod fixtures;
mod fuzz_corpus;
mod grants;
mod manifest;
mod net;
mod plugins_docs;
mod sandbox;
mod site_hook;
