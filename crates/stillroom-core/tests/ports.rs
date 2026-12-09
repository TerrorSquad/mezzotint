//! stillroom-sites, through `stillroom_core::ports`: one call into each module.
#![allow(clippy::unwrap_used)]
use serde_json::json;
use stillroom_core::ports;

#[test]
fn every_module_answers() {
    assert_eq!(ports::naming::gallery_key("not an address"), None);
    assert_eq!(
        ports::cookies::parse_cookies_txt("# Netscape HTTP Cookie File\n", 0.0).len(),
        0
    );
    assert!(!ports::http::is_challenge("<html><body>hello</body></html>"));
    assert!(!ports::retry::fixable_item(&json!({ "status": "done" })));
    assert_eq!(ports::scraper::slug("Hello World"), "hello-world");
    assert!(ports::list_pages::list_page_named("organizer").is_some());
    assert!(ports::favourites::gallery_on_page("<html></html>", "https://example.com/photo/1").is_none());
    assert_eq!(ports::similar::distance("0000000000000000", "000000000000000f"), 4);
    assert!(ports::dhash::dhash(b"not a picture").is_err());
    assert_eq!(
        ports::port_util::site_of("https://www.example.com/a").unwrap(),
        "example.com"
    );
}
