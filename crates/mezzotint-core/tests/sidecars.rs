//! Sidecar readers and writers (ADR 0042): XMP round trips, the other programs' shapes, and the caps.
#![allow(clippy::unwrap_used)]

use mezzotint_core::organise::MAX_TAGS;
use mezzotint_core::sidecars::{
    GalleryCarried, MAX_SIDECAR, PictureCarried, read_eagle_folders, read_eagle_item, read_json_tags, read_txt,
    read_xmp_gallery, read_xmp_picture, write_gallery_xmp, write_picture_xmp,
};
use std::fmt::Write;

fn sample() -> PictureCarried {
    PictureCarried {
        tags: vec!["red car".into(), "boat".into()],
        rating: 4,
        starred: true,
        source: Some("https://example.org/p/1".into()),
    }
}

#[test]
fn xmp_round_trip_picture() {
    let xmp = write_picture_xmp(&sample()).unwrap();
    assert_eq!(read_xmp_picture(xmp.as_bytes()).unwrap(), sample());
}

#[test]
fn picture_xmp_snapshot() {
    insta::assert_snapshot!("picture_xmp", write_picture_xmp(&sample()).unwrap());
}

#[test]
fn xmp_round_trip_gallery() {
    let g = GalleryCarried {
        title: Some("Harbour".into()),
        tags: vec!["sea".into()],
        note: Some("line one\nline two".into()),
        rating: 5,
        source: Some("https://example.org/g".into()),
    };
    assert_eq!(read_xmp_gallery(write_gallery_xmp(&g).as_bytes()).unwrap(), g);
}

#[test]
fn xmp_attribute_form_reads() {
    let xmp = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
        <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="3"/></rdf:RDF></x:xmpmeta>"#;
    assert_eq!(read_xmp_picture(xmp.as_bytes()).unwrap().rating, 3);
}

#[test]
fn xmp_rejected_rating_is_zero() {
    let make = |r: &str| format!(r#"<r xmlns:xmp="http://ns.adobe.com/xap/1.0/"><xmp:Rating>{r}</xmp:Rating></r>"#);
    assert_eq!(read_xmp_picture(make("-1").as_bytes()).unwrap().rating, 0);
    assert_eq!(read_xmp_picture(make("9").as_bytes()).unwrap().rating, 5);
    assert_eq!(read_xmp_picture(make("two").as_bytes()).unwrap().rating, 0);
}

#[test]
fn xmp_dtd_refused() {
    let xmp = r#"<!DOCTYPE a [<!ENTITY x "boom">]><a>&x;</a>"#;
    assert!(read_xmp_picture(xmp.as_bytes()).is_none());
    assert!(read_xmp_gallery(xmp.as_bytes()).is_none());
}

#[test]
fn xmp_over_cap_refused() {
    let mut xmp = write_picture_xmp(&sample()).unwrap().into_bytes();
    xmp.extend(std::iter::repeat_n(b' ', MAX_SIDECAR));
    assert!(read_xmp_picture(&xmp).is_none());
}

#[test]
fn xmp_escapes_markup() {
    let p = PictureCarried {
        tags: vec![r#"a<b&"c"#.into()],
        ..PictureCarried::default()
    };
    let xmp = write_picture_xmp(&p).unwrap();
    assert!(!xmp.contains("a<b"));
    assert_eq!(read_xmp_picture(xmp.as_bytes()).unwrap().tags, p.tags);
}

#[test]
fn empty_picture_writes_nothing() {
    assert!(write_picture_xmp(&PictureCarried::default()).is_none());
}

#[test]
fn txt_lines_tags_and_address() {
    let p = read_txt(b"Red Car\nhttps://example.org/p/1\njavascript:alert(1)\nfile:///etc/passwd\n\n  boat \n");
    assert_eq!(p.source.as_deref(), Some("https://example.org/p/1"));
    assert_eq!(p.tags, ["red car", "javascript:alert(1)", "file:///etc/passwd", "boat"]);
}

#[test]
fn json_tags_array_and_string() {
    assert_eq!(
        read_json_tags(br#"{"tags":["Red car","boat"]}"#).unwrap().tags,
        ["red car", "boat"]
    );
    assert_eq!(
        read_json_tags(br#"{"tags":"red boat  sea"}"#).unwrap().tags,
        ["red", "boat", "sea"]
    );
}

#[test]
fn json_without_tags_is_none() {
    assert!(read_json_tags(br#"{"title":"x"}"#).is_none());
    assert!(read_json_tags(br#"{"tags":7}"#).is_none());
    assert!(read_json_tags(b"not json").is_none());
}

#[test]
fn eagle_item_reads() {
    let i = read_eagle_item(
        br#"{"id":"KX1","name":"harbour","ext":"jpg","tags":["Sea"],"star":9,"url":"https://example.org/h",
        "folders":["F1","F2"],"isDeleted":true,"btime":1700000000000,"annotation":"x"}"#,
    )
    .unwrap();
    assert_eq!(i.file, "harbour.jpg");
    assert_eq!((i.tags.as_slice(), i.rating), (["sea".to_string()].as_slice(), 5));
    assert_eq!(i.source.as_deref(), Some("https://example.org/h"));
    assert_eq!(i.folders, ["F1", "F2"]);
    assert!(i.deleted && i.annotated);
    assert_eq!(i.added, 1_700_000_000_000);
}

#[test]
fn eagle_item_path_refused() {
    for name in ["a/b", "..", "..\\x", "../x"] {
        let json = format!(r#"{{"id":"K","name":{},"ext":"jpg"}}"#, serde_json::json!(name));
        assert!(read_eagle_item(json.as_bytes()).is_none(), "{name}");
    }
    assert!(read_eagle_item(br#"{"id":"../K","name":"a","ext":"jpg"}"#).is_none());
    assert!(read_eagle_item(br#"{"id":"K","name":"a","ext":"j/g"}"#).is_none());
}

#[test]
fn eagle_folders_nested_titles() {
    let f = read_eagle_folders(
        br#"{"folders":[{"id":"F1","name":"Trips","description":"d","children":[
        {"id":"F2","name":"Sea","children":[{"id":"F3","name":"Deep"}]}]},{"id":"F4","name":"Other"}]}"#,
    )
    .unwrap();
    let titles: Vec<_> = f.iter().map(|f| f.title.as_str()).collect();
    assert_eq!(titles, ["Trips", "Trips / Sea", "Trips / Sea / Deep", "Other"]);
    assert_eq!(f[0].note.as_deref(), Some("d"));
    assert_eq!(f[1].note, None);
    assert!(read_eagle_folders(b"{}").is_none());
}

#[test]
fn eagle_folders_are_capped() {
    let mut json = String::from(r#"{"folders":["#);
    for i in 0..10_050 {
        write!(json, r#"{{"id":"F{i}","name":"n"}},"#).unwrap();
    }
    json.push_str(r#"{"id":"last","name":"n"}]}"#);
    assert_eq!(read_eagle_folders(json.as_bytes()).unwrap().len(), 10_000);
    // nesting stops at 32 levels
    let mut deep = String::new();
    for i in 0..40 {
        write!(deep, r#"[{{"id":"D{i}","name":"n","children":"#).unwrap();
    }
    deep.push_str("[]");
    deep.push_str(&"}]".repeat(40));
    let f = read_eagle_folders(format!(r#"{{"folders":{deep}}}"#).as_bytes()).unwrap();
    assert_eq!(f.len(), 32);
}

#[test]
fn tags_cleaned_and_capped() {
    let many: Vec<String> = (0..300).map(|i| format!("tag{i}")).collect();
    let json = serde_json::json!({ "tags": many }).to_string();
    assert_eq!(read_json_tags(json.as_bytes()).unwrap().tags.len(), MAX_TAGS);
    let mut p = PictureCarried {
        tags: vec!["a".into()],
        rating: 2,
        ..PictureCarried::default()
    };
    p.join(PictureCarried {
        tags: vec!["A ".into(), "b".into()],
        rating: 5,
        starred: true,
        source: Some("https://example.org/".into()),
    });
    assert_eq!(
        (p.tags.as_slice(), p.rating, p.starred),
        (["a".to_string(), "b".to_string()].as_slice(), 2, true)
    );
    assert!(p.source.is_some());
}
