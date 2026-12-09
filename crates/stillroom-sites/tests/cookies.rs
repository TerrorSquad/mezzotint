//! The cookie jar: what it keeps and sends, and that a value is never printed.

use stillroom_sites::cookies::*;

const NOW: f64 = 1_700_000_000_000.0;

fn cookie(name: &str, domain: &str, path: &str) -> Cookie {
    Cookie {
        name: name.into(),
        value: "secret-value".into(),
        domain: domain.into(),
        path: path.into(),
        expires: -1.0,
        http_only: false,
        secure: false,
        same_site: SameSite::Lax,
    }
}

#[test]
fn debug_never_prints_cookie_value() {
    let c = cookie("sid", ".example.com", "/");
    let shown = format!("{c:?} {:?} {:#?}", vec![c.clone()], Some(&c));
    assert!(!shown.contains("secret-value"), "{shown}");
    assert!(shown.contains("sid"));
}

#[test]
fn cookies_txt() {
    let text = "# Netscape HTTP Cookie File\r\n\
        .example.com\tTRUE\t/\tTRUE\t1900000000\ta\tx\r\n\
        #HttpOnly_.example.com\tTRUE\t/\tTRUE\t1900000000\tb\ty\tz\tw\n\
        old.com\tFALSE\t/\tFALSE\t1000000000\told\tv\n\
        session.com\tFALSE\tp\tFALSE\t0\ts\t1\n\
        bad host.com\tTRUE\t/\tFALSE\t0\tn\tv\n";
    let jar = parse_cookies_txt(text, NOW);
    assert_eq!(jar.len(), 3, "expired and bad-host lines are left out");
    assert_eq!(
        (jar[0].domain.as_str(), jar[0].secure, jar[0].http_only),
        (".example.com", true, false)
    );
    assert_eq!((jar[1].value.as_str(), jar[1].http_only), ("y\tz\tw", true));
    assert_eq!((jar[2].path.as_str(), jar[2].expires), ("/", -1.0));
}

#[test]
fn header_and_matching() {
    let mut secure = cookie("s", "shop.example.com", "/a/b");
    secure.secure = true;
    let jar = [
        cookie("a", ".example.com", "/"),
        cookie("b", "shop.example.com", "/a"),
        secure,
    ];
    assert_eq!(
        cookie_header(&jar, "https://shop.example.com/a/b/c", NOW).unwrap(),
        "s=secret-value; b=secret-value; a=secret-value"
    );
    assert_eq!(
        cookie_header(&jar, "http://shop.example.com/a/b/c", NOW).unwrap(),
        "b=secret-value; a=secret-value"
    );
    assert!(!cookie_matches(&jar[1], "https://shop.example.com/ab", NOW).unwrap());
    assert_eq!(cookie_header(&jar, "nope", NOW).unwrap_err(), "Invalid URL");
}

#[test]
fn set_cookie_rules() {
    let url = "https://shop.example.com/a/b/c.html";
    let c = parse_set_cookie(
        "sid=1; Domain=Example.com; Max-Age=60; HttpOnly; SameSite=strict",
        url,
        NOW,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (c.domain.as_str(), c.path.as_str(), c.expires),
        (".example.com", "/a/b", NOW / 1000.0 + 60.0)
    );
    assert!(c.http_only && c.same_site == SameSite::Strict);
    assert!(parse_set_cookie("a=b; Domain=other.com", url, NOW).unwrap().is_none());
    assert!(parse_set_cookie("novalue", url, NOW).unwrap().is_none());
    let past = parse_set_cookie("a=b; Max-Age=0; Expires=Wed, 21 Oct 2099 07:28:00 GMT", url, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(past.expires, 0.0, "Max-Age wins over an Expires before it too");
    let dated = parse_set_cookie("a=b; Expires=Wed, 21 Oct 2015 07:28:00 GMT", url, NOW)
        .unwrap()
        .unwrap();
    assert_eq!(dated.expires, 1_445_412_480.0);
}

#[test]
fn merging() {
    let a = cookie("a", ".example.com", "/");
    let b = cookie("b", ".example.com", "/");
    let mut changed = a.clone();
    changed.value = "new".into();
    assert!(merge_cookies(std::slice::from_ref(&a), &[], NOW).is_none());
    assert!(merge_cookies(std::slice::from_ref(&a), std::slice::from_ref(&a), NOW).is_none());
    let merged = merge_cookies(&[a.clone(), b.clone()], &[changed], NOW).unwrap();
    assert_eq!(
        (merged[0].value.as_str(), merged.len()),
        ("new", 2),
        "replaced in place"
    );
    let mut gone = a.clone();
    gone.expires = 0.0;
    let merged = merge_cookies(&[a.clone(), b.clone()], &[gone.clone()], NOW).unwrap();
    assert_eq!(merged.len(), 1);
    assert!(
        merge_cookies(&[b], &[gone], NOW).is_none(),
        "deleting what isn't there changes nothing"
    );
}

#[test]
fn bad_cookie_is_refused() {
    // a saved jar entry with a field of the wrong kind is dropped (stillroom-core keeps only what reads back)
    for c in [
        serde_json::json!({"name": "a", "value": "hunter2", "domain": "x.com", "path": "/", "expires": -1, "httpOnly": "hunter2"}),
        serde_json::json!({"name": "a", "value": "hunter2", "domain": "x.com", "path": "/", "expires": -1, "httpOnly": false, "secure": false, "sameSite": "hunter2"}),
    ] {
        assert!(serde_json::from_value::<Cookie>(c).is_err());
    }
}
