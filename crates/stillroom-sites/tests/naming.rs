//! `free_name` and the gallery key.

use stillroom_sites::naming::*;

#[test]
fn free_name_numbers_from_two() {
    let none = |_: &str| false;
    assert_eq!(free_name("summer-at-the-lake", None, none), "summer-at-the-lake");
    let taken = |n: &str| n == "taken" || n == "taken-2";
    assert_eq!(free_name("taken", None, taken), "taken-3");
    // its own name stays free to it
    assert_eq!(
        free_name("summer-at-the-lake", Some("summer-at-the-lake"), |_| true),
        "summer-at-the-lake"
    );
    assert_eq!(free_name(&"a".repeat(80), None, none).len(), 80);
}

#[test]
fn free_name_cuts_the_base_to_leave_room_for_the_suffix() {
    let base = "a".repeat(80);
    let name = free_name(&base, None, |n| n == base);
    assert_eq!(name, format!("{}-2", "a".repeat(78)));
    // a dash left at the cut goes, so no double dash
    let base = format!("{}-b", "a".repeat(77));
    assert_eq!(free_name(&base, None, |n| n == base), format!("{}-2", "a".repeat(77)));
}

#[test]
fn free_name_counts_utf16_units_and_may_cut_a_surrogate_pair() {
    // 79 ASCII + one emoji (2 units): JS cuts to 80 units, leaving a lone high surrogate, which is
    // U+FFFD once it is a Rust string
    let base = format!("{}😀", "a".repeat(79));
    assert_eq!(free_name(&base, None, |_| false), format!("{}\u{FFFD}", "a".repeat(79)));
    // an emoji that fits whole is kept; with the suffix, 78 units of room
    let base = format!("{}😀", "a".repeat(78));
    assert_eq!(free_name(&base, None, |_| false), base);
    assert_eq!(free_name(&base, None, |n| n == base), format!("{}-2", "a".repeat(78)));
    // CJK: one unit each, so 80 of them fit
    let cjk = "東".repeat(100);
    assert_eq!(free_name(&cjk, None, |_| false).chars().count(), 80);
}

#[test]
fn same_gallery_follows_the_site_and_number() {
    assert!(same_gallery(
        "https://x.com/pictures/7?gid=1&view=2&page=0",
        "https://x.com/gallery/7"
    ));
    assert!(same_gallery("https://x.com/gallery/7/", "https://www.x.com/pictures/7"));
    assert!(same_gallery("https://x.com/some/page", "https://x.com/some/page"));
    assert!(!same_gallery("https://x.com/pictures/7", "https://x.com/gallery/8"));
    assert!(!same_gallery("https://x.com/pictures/7", "https://y.com/gallery/7"));
    assert!(!same_gallery("https://x.com/page/7", "https://x.com/news/7"));
    assert!(!same_gallery("nope", "https://x.com/g/1"));
    assert_eq!(gallery_key("https://x.com/g/1").as_deref(), Some("x.com 1"));
}
