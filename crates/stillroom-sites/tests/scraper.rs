//! The address and name helpers and the HTML readers.

use stillroom_sites::scraper::*;

#[test]
fn slugs() {
    assert_eq!(slug("Ünïcødé"), "unicode");
    assert_eq!(slug("Đorđe i Ćirilica"), "djordje-i-cirilica");
    assert_eq!(slug("Београд у јесен"), "beograd-u-jesen");
    assert_eq!(slug("Größe Straße"), "grosse-strasse");
    assert_eq!(slug("東京の桜 🌸"), "");
    assert_eq!(slug("--a--b--"), "a-b");
    // 80 units, then a trailing dash goes
    assert_eq!(slug(&"a".repeat(200)).len(), 80);
    assert_eq!(slug(&format!("{}-y", "x".repeat(79))), "x".repeat(79));
    assert_eq!(slug("İstanbul"), "istanbul");
}

#[test]
fn names_from_addresses() {
    assert_eq!(
        name_from_url("https://www.example.com/g/1?x=2").unwrap(),
        "example-com-g-1-x-2"
    );
    assert_eq!(
        name_from_url("https://example.com:8080/a%20b").unwrap(),
        "example-com-8080-a-b"
    );
    // a broken escape keeps the raw path
    assert_eq!(
        name_from_url("https://example.com/%E0%A4%A/x").unwrap(),
        "example-com-e0-a4-a-x"
    );
    assert_eq!(name_from_url("nope").unwrap_err(), "Invalid URL");
}

#[test]
fn stems_and_identities() {
    assert_eq!(stem("https://a.com/x/cat-300x200.jpg").unwrap(), "cat");
    assert_eq!(stem("https://a.com/x/250px-Cat.jpg").unwrap(), "cat");
    assert_eq!(stem("https://a.com/x/cat_thumb.webp").unwrap(), "cat");
    assert_eq!(stem("https://a.com/x/cat@2x.png").unwrap(), "cat");
    assert_eq!(stem("https://a.com/view.php?img=pics/cat.jpg").unwrap(), "cat");
    assert_eq!(stem("https://a.com/x/page1-120px-Cat.tiff").unwrap(), "page1-cat");
    let thumb = "https://a.com/images/thumbs/68/710/87126471.jpeg?secure=a,1";
    let full = "https://b.com/images/full/68/710/87126471.jpeg?secure=b,2";
    assert_eq!(picture_identity(thumb).as_deref(), Some("/images/68/710/87126471"));
    assert_eq!(picture_identity(thumb), picture_identity(full));
    assert_eq!(picture_identity("nope"), None);
}

#[test]
fn full_sizes_and_links() {
    assert_eq!(
        full_size_guesses("https://a.com/wp-content/cat-300x200.jpg?x=1").unwrap(),
        ["https://a.com/wp-content/cat.jpg?x=1"]
    );
    assert_eq!(
        full_size_guesses("https://u.org/wikipedia/commons/thumb/a/ab/Cat.jpg/250px-Cat.jpg").unwrap(),
        ["https://u.org/wikipedia/commons/a/ab/Cat.jpg"]
    );
    assert_eq!(
        full_size_guesses("https://a.com/i.jpg?w=300&h=2&q=80").unwrap(),
        ["https://a.com/i.jpg?q=80"]
    );
    assert!(full_size_guesses("https://a.com/i.jpg").unwrap().is_empty());
    assert!(links_full_size("https://a.com/p.jpg", "https://a.com/t/p.jpg").unwrap());
    assert!(links_full_size("https://a.com/images/full/x", "https://a.com/images/mini/x.jpg").unwrap());
    assert!(!links_full_size("https://a.com/gallery/x", "https://a.com/images/mini/x.jpg").unwrap());
    assert!(!links_full_size("https://a.com/photo/13", "https://a.com/thumbs/12.jpg").unwrap());
    assert!(big_address("https://a.com/Orig/x.jpg").unwrap());
    assert!(!big_address("https://a.com/orig").unwrap());
}

#[test]
fn placeholders() {
    for yes in [
        "data:image/gif;base64,R0",
        "https://a.com/img/ajax-loader.gif",
        "/x/Spinner.SVG?x",
        "https://a.com/a.jfif",
    ] {
        assert!(is_placeholder(yes), "{yes}");
    }
    for no in [
        "https://a.com/loading.jpg",
        "https://a.com/cat.gif",
        "DATA:image/png",
        "https://a.com/loader/x.gif",
    ] {
        assert!(!is_placeholder(no), "{no}");
    }
}

#[test]
fn page_addresses_and_names() {
    let u = "https://a.com/gallery.php?gid=1#top";
    assert_eq!(page_address(u, None, None, 3).unwrap(), u);
    assert_eq!(
        page_address(u, Some("view=2"), None, 3).unwrap(),
        "https://a.com/gallery.php?gid=1&view=2#top"
    );
    assert_eq!(
        page_address(u, None, Some("p"), 3).unwrap(),
        "https://a.com/gallery.php?gid=1&p=3#top"
    );
    assert_eq!(
        page_address("https://a.com/g?p=1&p=2", None, Some("p"), 0).unwrap(),
        "https://a.com/g?p=0"
    );
    assert_eq!(page_address("nope", Some("a=1"), None, 0).unwrap_err(), "Invalid URL");
    // a pageQuery of no pairs sets nothing, so the query isn't written again (%20 stays, not +)
    assert_eq!(
        page_address("http://h/g?a=b%20c", Some("&"), None, 0).unwrap(),
        "http://h/g?a=b%20c"
    );
    // sha1 of "x"
    assert_eq!(content_name(b"x", ".jpg"), "11f6ad8ec52a.jpg");
    assert_eq!(content_name(b"", ""), "da39a3ee5e6b");
}

#[test]
fn picture_links_on_a_gallery_page() {
    let html = r#"<div id="gallery"><a href="?view=2">Large</a><a href="/s/0"><img src="/img/loader.gif" data-src="/t/0.jpg" alt="1 of 3"></a><a href="/s/0"><img src="/t/0b.jpg"></a><noscript><a href="/s/1"><img src="/t/1.jpg"></a></noscript></div>"#;
    let found = picture_links(html, "http://h/g", "#gallery", false).unwrap();
    assert_eq!(found.matched, 1);
    assert_eq!(found.skipped, ["http://h/g?view=2"]);
    assert_eq!(
        found.links,
        [
            PictureLink {
                link: "http://h/s/0".into(),
                thumb: Some("http://h/t/0.jpg".into()),
                n: Some(0)
            },
            PictureLink {
                link: "http://h/s/1".into(),
                thumb: Some("http://h/t/1.jpg".into()),
                n: None
            },
        ]
    );
    let none = picture_links("<p>x</p>", "http://h/g", "#gallery", false).unwrap();
    assert_eq!(
        none.hint.as_deref(),
        Some(
            "#gallery isn't in the HTML this site sends. Your browser shows it because the page's JavaScript builds it after loading, and Stillroom only reads the HTML. The HTML has no images at all, so this page needs a browser to render it."
        )
    );
    // cheerio's selector reading: "a..b" is the tag a with the class ".b"; "trailing." is refused
    assert_eq!(
        picture_links("<p>x</p>", "http://h/g", "a..b", false).unwrap().matched,
        0
    );
    assert_eq!(
        picture_links("<p>x</p>", "http://h/g", "trailing.", false).unwrap_err(),
        "\"trailing.\" isn't a valid CSS selector"
    );
}

#[test]
fn totals_titles_and_next_links() {
    let html = r#"<div id="g"><img alt="Pic 3 of 120"><a title="12/47"></a></div><img alt="1 of 9999">"#;
    assert_eq!(stated_total(html, "#g").unwrap(), Some(120));
    assert_eq!(stated_total("<div id=g></div>", "#g").unwrap(), None);
    assert_eq!(
        page_title(r#"<meta property="og:title" content="  Lake   Bled ">"#).as_deref(),
        Some("Lake Bled")
    );
    assert_eq!(page_title(r#"<meta property="og:title" content="—">"#), None);
    let seen: std::collections::HashSet<String> = ["https://www.a.com/g".to_string()].into();
    let page = r#"<a href="/g#x">Next</a><a href="https://other.com/g?p=2">Next</a><a href="https://cdn.a.com/g?p=2">Next ›</a>"#;
    assert_eq!(
        next_page_link(page, "https://www.a.com/g", &seen).as_deref(),
        Some("https://cdn.a.com/g?p=2")
    );
}

#[test]
fn slides_from_a_hidden_list() {
    let html = r#"<div id="slideshow"></div><ul class="slides hidden"><li><a href="/full/one.jpg"><img src="/thumb/one.jpg"></a></li><li><a href="/full/two.jpg"><img src="/thumb/two.jpg"></a></li></ul>"#;
    assert_eq!(slide_list(html).unwrap().as_deref(), Some("ul.slides"));
    let got = slides_on(html, "http://h/s/0", Some("#slideshow"), 2).unwrap();
    assert!(got.fell_back);
    assert_eq!(got.source.as_deref(), Some("ul.slides"));
    // with the full size known, the thumbnail is never asked for
    assert_eq!(got.slides[0].urls, ["http://h/full/one.jpg"]);
    assert_eq!(got.slides[0].why, "full-size folder");
    let images = extract_images(
        r#"<div style="background-image: url('/bg/1.jpg')"></div>"#,
        "http://h/",
        None,
    )
    .unwrap();
    assert_eq!(
        images,
        [FoundImage {
            src: "http://h/bg/1.jpg".into(),
            thumb: None,
            n: None
        }]
    );
    // an element with an empty id and no class: JS throws reading its class
    assert!(slide_list(r#"<div id=""><a href="/1.jpg"></a><a href="/2.jpg"></a></div>"#).is_err());
}
