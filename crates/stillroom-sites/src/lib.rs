//! What Stillroom knows about gallery sites, kept apart from the library and the engine: reading gallery and
//! favourites pages, picture and gallery names, the cookie jar, robots.txt and Retry-After, which failures a later
//! try can fix, and how alike two pictures are (dHash). Pure functions: no network, no disk.
//!
//! The rules follow JS semantics where the sites' pages and the saved files expect them (UTF-16 offsets, JS number
//! printing, V8's sort order), which is what `js` and `utf16` are for.

#![forbid(unsafe_code)]

pub mod cookies;
pub mod dhash;
pub mod favourites;
pub mod http;
pub mod naming;
pub mod retry;
pub mod scraper;
pub mod similar;
pub mod util;

pub use util::list_pages;

mod js;
mod utf16;
