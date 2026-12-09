//! The crate's integration tests in one binary: each tests/*.rs used to link the whole crate graph on its
//! own. A new test file is a `mod` here, not a new binary (see CLAUDE.md, Commands).

mod cookies;
mod dhash;
mod favourites;
mod naming;
mod retry;
mod scraper;
mod similar;
