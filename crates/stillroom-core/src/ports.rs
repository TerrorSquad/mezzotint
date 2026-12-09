//! What Stillroom knows about gallery sites, from the `stillroom-sites` crate: the one place stillroom-core names it.

pub use stillroom_sites::util as port_util;
pub use stillroom_sites::{cookies, dhash, favourites, http, list_pages, naming, retry, scraper, similar};
