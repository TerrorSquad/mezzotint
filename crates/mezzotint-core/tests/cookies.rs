#![allow(clippy::unwrap_used)]

use mezzotint_core::download::cookies::load;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::path::PathBuf;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const NOW: f64 = 1_700_000_000_000.0;

fn no_env(_: &str) -> Option<String> {
    None
}

fn cookie(name: &str, value: &str, domain: &str) -> Value {
    json!({ "name": name, "value": value, "domain": domain, "path": "/", "expires": -1,
            "httpOnly": false, "secure": false, "sameSite": "Lax" })
}

struct Fixture {
    _d: tempfile::TempDir,
    data: PathBuf,
    key: Option<Key>,
}

impl Fixture {
    fn new(keyed: bool) -> Fixture {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images")).unwrap();
        let key = keyed.then(|| Key::parse(K1).unwrap());
        if let Some(k) = &key {
            std::fs::write(
                data.join("key-check"),
                seal(mezzotint_core::key::CHECK_TEXT, k.content()),
            )
            .unwrap();
        }
        Fixture { _d: d, data, key }
    }

    /// `cookies.json` holding these sites' cookies.
    fn jar_file(&self, sites: &[(&str, &[Value])]) {
        std::fs::create_dir_all(self.data.join("mezzotint")).unwrap();
        let doc: serde_json::Map<String, Value> = sites
            .iter()
            .map(|(site, c)| ((*site).to_string(), json!({ "cookies": c })))
            .collect();
        write_stored(
            &self.own_file(),
            Value::Object(doc).to_string().as_bytes(),
            self.key.as_ref(),
        )
        .unwrap();
    }

    fn key(&self) -> Option<Key> {
        self.key.as_ref().map(|_| Key::parse(K1).unwrap())
    }

    fn open(&self) -> OpenLibrary {
        OpenLibrary::open(self.data.clone(), &no_env, self.key()).unwrap()
    }

    fn own_file(&self) -> PathBuf {
        self.data.join("mezzotint/cookies.json")
    }
}

#[test]
fn jar_cookies_sent() {
    for keyed in [false, true] {
        let f = Fixture::new(keyed);
        f.jar_file(&[("example.com", &[cookie("sid", "abc", ".example.com")])]);
        let jar = load(&f.open()).unwrap();
        assert_eq!(
            jar.header_for("https://www.example.com/g/1", NOW).as_deref(),
            Some("sid=abc"),
            "keyed={keyed}"
        );
        assert_eq!(jar.header_for("https://other.org/", NOW), None);
    }
}

#[test]
fn cdn_cookie_via_other_site() {
    let f = Fixture::new(false);
    f.jar_file(&[("example.com", &[cookie("cdn", "tok", "cdn.other.net")])]);
    let jar = load(&f.open()).unwrap();
    assert_eq!(
        jar.header_for("https://cdn.other.net/p/1.jpg", NOW).as_deref(),
        Some("cdn=tok")
    );
    assert_eq!(
        jar.header_for("https://img.third.net/1.jpg", NOW),
        None,
        "no cookie matches"
    );
}

#[test]
fn set_cookie_kept_only_for_a_site_in_the_jar() {
    let f = Fixture::new(false);
    let lib = f.open();
    // an empty jar: nothing kept, no file
    let jar = load(&lib).unwrap();
    let set = [
        "fresh=1; Path=/".to_string(),
        "sid=renewed; Path=/; Domain=example.com".to_string(),
    ];
    jar.store("https://example.com/x", &set, NOW);
    jar.save(&lib).unwrap();
    assert!(!f.own_file().exists(), "no site in the jar, nothing kept");

    f.jar_file(&[("example.com", &[cookie("sid", "abc", ".example.com")])]);
    let jar = load(&lib).unwrap();
    jar.store("https://nosite.org/x", &set, NOW);
    assert_eq!(jar.header_for("https://nosite.org/", NOW), None);
    jar.store("https://example.com/x", &set, NOW);
    let c = jar.header_for("https://example.com/y", NOW).unwrap();
    assert!(c.contains("fresh=1") && c.contains("sid=renewed") && !c.contains("sid=abc"));
    jar.save(&lib).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(f.own_file()).unwrap()).unwrap();
    assert_eq!(saved["example.com"]["cookies"].as_array().unwrap().len(), 2);
    assert!(saved.get("nosite.org").is_none());

    // a new run sees it
    let again = load(&lib).unwrap();
    assert!(
        again
            .header_for("https://example.com/", NOW)
            .unwrap()
            .contains("sid=renewed")
    );
    // save is a no-op when nothing changed
    std::fs::remove_file(f.own_file()).unwrap();
    again.save(&lib).unwrap();
    assert!(!f.own_file().exists());
}

#[test]
fn cookies_json_sealed_0600() {
    for keyed in [false, true] {
        let f = Fixture::new(keyed);
        f.jar_file(&[("example.com", &[cookie("sid", "abc", ".example.com")])]);
        let lib = f.open();
        let jar = load(&lib).unwrap();
        jar.store("https://example.com/", &["n=v".to_string()], NOW);
        jar.save(&lib).unwrap();
        let raw = std::fs::read(f.own_file()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(f.own_file()).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(raw.starts_with(mezzotint_core::sealed::SEALED_MAGIC), keyed);
        assert_eq!(
            String::from_utf8_lossy(&raw).contains("\"value\":\"v\""),
            !keyed,
            "plain without a key only"
        );
        assert!(
            load(&lib)
                .unwrap()
                .header_for("https://example.com/", NOW)
                .unwrap()
                .contains("n=v")
        );
        let mut temps = std::fs::read_dir(f.data.join("mezzotint")).unwrap().flatten();
        assert!(temps.all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));
    }
}

#[test]
fn bad_cookie_skipped_wrong_key_errors() {
    let f = Fixture::new(false);
    f.jar_file(&[
        (
            "example.com",
            &[cookie("sid", "abc", ".example.com"), json!({ "value": "no name" })],
        ),
        ("../evil", &[cookie("x", "1", "evil")]),
    ]);
    let jar = load(&f.open()).unwrap();
    assert_eq!(
        jar.header_for("https://example.com/", NOW).as_deref(),
        Some("sid=abc"),
        "bad cookie skipped alone"
    );
    assert!(
        !format!("{jar:?}").contains("evil"),
        "a name that isn't a site is dropped"
    );

    // a sealed jar that won't open is an error, never an empty jar
    let k = Fixture::new(true);
    let lib = k.open();
    std::fs::create_dir_all(k.data.join("mezzotint")).unwrap();
    std::fs::write(k.own_file(), seal(b"{}", Key::parse(K2).unwrap().content())).unwrap();
    assert!(load(&lib).is_err());
}

#[test]
fn jar_debug_hides_values() {
    let f = Fixture::new(false);
    f.jar_file(&[("example.com", &[cookie("sid", "SECRETVALUE", ".example.com")])]);
    let jar = load(&f.open()).unwrap();
    let shown = format!("{jar:?}");
    assert!(
        !shown.contains("SECRETVALUE") && shown.contains("example.com"),
        "{shown}"
    );
}

#[test]
fn deleted_cookie_stays_deleted_and_unchanged_set_cookie_writes_nothing() {
    let f = Fixture::new(false);
    f.jar_file(&[(
        "example.com",
        &[
            cookie("sid", "abc", ".example.com"),
            cookie("keep", "k", ".example.com"),
        ],
    )]);
    let lib = f.open();
    let jar = load(&lib).unwrap();
    let del = |n: &str| format!("{n}=; Path=/; Domain=example.com; Max-Age=0");
    jar.store("https://example.com/", &[del("sid")], NOW);
    assert_eq!(jar.header_for("https://example.com/", NOW).as_deref(), Some("keep=k"));
    jar.save(&lib).unwrap();
    let jar = load(&lib).unwrap();
    assert_eq!(
        jar.header_for("https://example.com/", NOW).as_deref(),
        Some("keep=k"),
        "gone after load"
    );
    // set again: back
    jar.store(
        "https://example.com/",
        &["sid=back; Path=/; Domain=example.com".to_string()],
        NOW,
    );
    assert!(
        jar.header_for("https://example.com/", NOW)
            .unwrap()
            .contains("sid=back")
    );

    // the same Set-Cookie twice: one write
    let f = Fixture::new(false);
    f.jar_file(&[("example.com", &[cookie("a", "1", ".example.com")])]);
    let lib = f.open();
    let jar = load(&lib).unwrap();
    let line = ["n=v; Path=/".to_string()];
    jar.store("https://example.com/", &line, NOW);
    jar.save(&lib).unwrap();
    std::fs::remove_file(f.own_file()).unwrap();
    jar.store("https://example.com/", &line, NOW);
    jar.save(&lib).unwrap();
    assert!(!f.own_file().exists(), "nothing changed, nothing written");
}

// ---- Settings › Sign-ins: importing a cookies.txt and forgetting a site ----

const SECRET: &str = "SECRETVALUE7f3a";

/// A cookies.txt as a browser extension exports it: two sites, a subdomain, a comment, an `#HttpOnly_` line, an expired
/// cookie, a malformed line and one for a whole domain ending.
fn cookies_txt() -> String {
    let soon = NOW / 1000.0 + 12.0 * 86_400.0;
    let later = NOW / 1000.0 + 300.0 * 86_400.0;
    [
        "# Netscape HTTP Cookie File".to_string(),
        String::new(),
        format!(".a.example\tTRUE\t/\tTRUE\t{later:.0}\tsid\t{SECRET}"),
        format!("#HttpOnly_www.a.example\tFALSE\t/\tFALSE\t{soon:.0}\tcsrf\ttok"),
        format!(".b.example\tTRUE\t/\tFALSE\t0\tsession\t{SECRET}"),
        format!(".a.example\tTRUE\t/\tFALSE\t{:.0}\told\tgone", NOW / 1000.0 - 60.0),
        "not a cookie line".to_string(),
        format!(".com\tTRUE\t/\tFALSE\t{later:.0}\twide\teverywhere"),
    ]
    .join("\n")
}

fn write_txt(dir: &std::path::Path, text: &str) -> PathBuf {
    let p = dir.join("cookies.txt");
    std::fs::write(&p, text).unwrap();
    p
}

#[test]
fn import_puts_each_cookie_under_its_own_site() {
    use mezzotint_core::download::cookies::read_cookies_txt;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let now = NOW as u64;
    for keyed in [false, true] {
        let f = Fixture::new(keyed);
        let lib = f.open();
        let jar = load(&lib).unwrap();
        let txt = tempfile::tempdir().unwrap();
        let path = write_txt(txt.path(), &cookies_txt());
        let before = std::fs::read(&path).unwrap();
        let (cookies, ignored) = read_cookies_txt(&path, now).unwrap();
        assert_eq!(
            (cookies.len(), ignored),
            (4, 2),
            "the expired and the malformed line are left out"
        );
        let got = jar.import(cookies, now);
        assert_eq!(
            (got.sites, got.cookies, got.ignored),
            (2, 3, 1),
            "the .com cookie goes nowhere"
        );
        jar.save(&lib).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the file itself is never changed"
        );

        // each site's own cookies, to its own hosts only
        let a = jar.header_for("https://www.a.example/g/1", NOW).unwrap();
        assert!(
            a.contains("sid=") && a.contains("csrf=tok") && !a.contains("session"),
            "{a}"
        );
        assert_eq!(
            jar.header_for("https://b.example/", NOW).as_deref(),
            Some(format!("session={SECRET}").as_str())
        );
        assert_eq!(jar.header_for("https://c.example/", NOW), None, "never another site");
        assert_eq!(
            jar.header_for("https://shop.com/", NOW),
            None,
            "never a whole domain ending"
        );

        let signed = jar.sign_ins();
        assert_eq!(signed.len(), 2);
        assert_eq!((signed[0].site.as_str(), signed[0].cookies), ("a.example", 2));
        assert_eq!(signed[0].soonest_ms, Some((now / 1000 + 12 * 86_400) * 1000));
        assert_eq!(
            (signed[1].site.as_str(), signed[1].soonest_ms),
            ("b.example", None),
            "a session cookie"
        );

        // nothing of a value in Debug, and the jar file sealed with a key
        assert!(!format!("{jar:?}{signed:?}{got:?}").contains(SECRET));
        let raw = std::fs::read(f.own_file()).unwrap();
        assert_eq!(String::from_utf8_lossy(&raw).contains(SECRET), !keyed);
        assert_eq!(load(&lib).unwrap().sign_ins(), signed, "read back");
    }
}

#[test]
fn import_caps_and_plain_errors() {
    use mezzotint_core::download::cookies::{MAX_IMPORT_BYTES, MAX_IMPORT_COOKIES, read_cookies_txt};
    let d = tempfile::tempdir().unwrap();
    let now = 1_700_000_000_000;
    let says = |text: &[u8]| {
        let p = d.path().join("c.txt");
        std::fs::write(&p, text).unwrap();
        let e = read_cookies_txt(&p, now).unwrap_err();
        let shown = format!("{e} {e:?}");
        assert!(!shown.contains(SECRET), "{shown}");
        e.to_string()
    };
    let line = format!(".a.example\tTRUE\t/\tFALSE\t0\tn\t{SECRET}\n");
    let big = line.repeat(usize::try_from(MAX_IMPORT_BYTES).unwrap() / line.len() + 1);
    assert_eq!(
        says(big.as_bytes()),
        "That file is over 4 MB: a cookies.txt file is much smaller."
    );
    let many = line.repeat(MAX_IMPORT_COOKIES + 1);
    assert!(says(many.as_bytes()).starts_with("That file holds more than 10,000 cookies"));
    let mut binary = SECRET.as_bytes().to_vec();
    binary.extend([0xff, 0xfe, 0x00]);
    assert_eq!(says(&binary), "That file isn't a cookies.txt file.");
    assert!(says_missing(&d.path().join("none.txt")).starts_with("Couldn't read that file"));
}

fn says_missing(p: &std::path::Path) -> String {
    mezzotint_core::download::cookies::read_cookies_txt(p, 0)
        .unwrap_err()
        .to_string()
}

#[test]
fn forget_takes_one_site_only() {
    let f = Fixture::new(true);
    f.jar_file(&[
        ("a.example", &[cookie("sid", "1", ".a.example")]),
        ("b.example", &[cookie("sid", "2", ".b.example")]),
    ]);
    let lib = f.open();
    let jar = load(&lib).unwrap();
    assert!(jar.forget("a.example"));
    assert!(!jar.forget("a.example"), "already gone");
    jar.save(&lib).unwrap();
    let jar = load(&lib).unwrap();
    assert_eq!(jar.header_for("https://a.example/", NOW), None);
    assert_eq!(jar.header_for("https://b.example/", NOW).as_deref(), Some("sid=2"));
    assert_eq!(jar.sign_ins().len(), 1);
}

#[test]
fn forget_expired_keeps_live_and_session_cookies() {
    let f = Fixture::new(true);
    let at = |name: &str, domain: &str, secs: f64| {
        let mut c = cookie(name, "v", domain);
        c["expires"] = json!(secs);
        c
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let now_ms = NOW as u64;
    let past = NOW / 1000.0 - 60.0;
    let future = NOW / 1000.0 + 86_400.0;
    f.jar_file(&[
        // only expired: the whole site goes
        ("a.example", &[at("x", ".a.example", past), at("y", ".a.example", past)]),
        // one expired, one live, one for the session
        (
            "b.example",
            &[
                at("old", ".b.example", past),
                at("live", ".b.example", future),
                cookie("sess", "1", ".b.example"),
            ],
        ),
        // only a session cookie: never expired
        ("c.example", &[cookie("sess", "2", ".c.example")]),
    ]);
    let lib = f.open();
    let jar = load(&lib).unwrap();
    assert_eq!(jar.expired(now_ms), (3, 2));
    assert_eq!(jar.forget_expired(now_ms), (3, 2));
    assert_eq!(jar.expired(now_ms), (0, 0), "nothing left to forget");
    assert_eq!(jar.forget_expired(now_ms), (0, 0));
    jar.save(&lib).unwrap();
    let jar = load(&lib).unwrap();
    let left: Vec<(String, usize)> = jar.sign_ins().into_iter().map(|s| (s.site, s.cookies)).collect();
    assert_eq!(left, [("b.example".to_string(), 2), ("c.example".to_string(), 1)]);
    assert!(format!("{jar:?}").contains("b.example"));
    assert!(!format!("{jar:?}").contains("live"), "no cookie names in Debug");
}
