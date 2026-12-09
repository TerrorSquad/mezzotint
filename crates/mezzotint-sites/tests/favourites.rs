//! What favourites folder and organizer pages link.

use mezzotint_sites::favourites::{Gallery, Holds, folder_key, folder_page_links, gallery_on_page, page_key};
use mezzotint_sites::util::list_page_named;

const FOLDER: &str = "https://www.site.co.uk/showfavorites.php?userid=7&folderid=1";

#[test]
fn a_folder_of_photos_counting_from_zero() {
    let html = r#"<a href="/photo/701"><img></a><a href="/photo/702/">x</a><a href="https://other.example/photo/9">x</a>
        <a href="?userid=7&folderid=1&page=0">1</a><a href="/showfavorites.php?userid=7&folderid=1&from=40#n">Next</a>"#;
    let page = folder_page_links(html, &format!("{FOLDER}&page=0"), FOLDER, None).unwrap();
    assert!(page.zero);
    assert_eq!(page.holds, Some(Holds::Photos));
    let keys: Vec<_> = page.photos.iter().map(|p| (p.key.as_str(), p.url.as_str())).collect();
    assert_eq!(
        keys,
        [
            ("https://www.site.co.uk/photo/701", "https://www.site.co.uk/photo/701"),
            ("https://www.site.co.uk/photo/702", "https://www.site.co.uk/photo/702/"),
        ]
    );
    assert_eq!(page.pages, [format!("{FOLDER}&page=0"), format!("{FOLDER}&from=40")]);
}

#[test]
fn any_gallery_link_makes_a_folder_of_galleries_unless_known() {
    let html = r#"<a href="/gallery/99" title=" Popular&nbsp; one ">x</a><a href="/photo/1">p</a><a href="/gallery.php?gid=98"> Second
        box </a><a href="/gallery.php?gid=abc">bad</a>"#;
    let page = folder_page_links(html, FOLDER, FOLDER, None).unwrap();
    assert_eq!(page.holds, Some(Holds::Galleries));
    assert_eq!(
        page.galleries,
        [
            Gallery {
                url: "https://www.site.co.uk/gallery/99".into(),
                title: Some("Popular one".into())
            },
            Gallery {
                url: "https://www.site.co.uk/gallery/98".into(),
                title: Some("Second box".into())
            },
        ]
    );
    let photos = folder_page_links(html, FOLDER, FOLDER, Some(Holds::Photos)).unwrap();
    assert!(photos.galleries.is_empty());
    assert_eq!(photos.photos.len(), 1);
    assert_eq!(
        folder_page_links("", FOLDER, "nope", None).unwrap_err(),
        "Not a favourites folder or organizer: nope"
    );
}

#[test]
fn the_photos_gallery_is_the_one_linked_most() {
    let html =
        r#"<a href="/gallery/5/name">Gallery five</a><a href="/gallery/6">More</a><a href="/gallery.php?gid=5"></a>"#;
    let g = gallery_on_page(html, "https://www.site.co.uk/photo/701").unwrap();
    assert_eq!(
        g,
        Gallery {
            url: "https://www.site.co.uk/gallery/5".into(),
            title: Some("Gallery five".into())
        }
    );
    assert_eq!(gallery_on_page("<a href=\"/gallery/6\">six</a>", "nope"), None);
}

#[test]
fn keys_name_the_list_and_its_page_number() {
    let folder = list_page_named("favourites folder").unwrap();
    let organizer = list_page_named("organizer").unwrap();
    assert_eq!(folder_key(FOLDER, folder).unwrap(), "site.co.uk /showfavorites.php 7 1");
    assert_eq!(
        page_key(&format!("{FOLDER}&page=1&sort=new"), folder, false).unwrap(),
        "site.co.uk /showfavorites.php 7 1"
    );
    assert_eq!(
        page_key(&format!("{FOLDER}&PG=2&start=0&offset=20"), folder, false).unwrap(),
        "site.co.uk /showfavorites.php 7 1 offset=20 pg=2"
    );
    let o = "https://site.example/organizer/12/its-name?page=1";
    assert_eq!(
        page_key(o, organizer, true).unwrap(),
        "site.example organizer 12 page=1"
    );
    assert_eq!(
        page_key("https://site.example/organizer/12?page=0", organizer, true).unwrap(),
        "site.example organizer 12"
    );
    assert_eq!(folder_key("nope", organizer).unwrap_err(), "Invalid URL");
}
