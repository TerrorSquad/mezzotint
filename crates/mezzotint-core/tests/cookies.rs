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
