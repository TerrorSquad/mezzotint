#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use stillroom_core::download::UA;
use stillroom_core::download::cookies::{Jar, load};
use stillroom_core::key::Key;
use stillroom_core::library::OpenLibrary;
use stillroom_core::sealed::seal;
use stillroom_core::stored::write_stored;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const NOW: f64 = 1_700_000_000_000.0;
const SESSION_UA: &str = "Mozilla/5.0 (X11; Linux) Firefox/146.0";

fn no_env(_: &str) -> Option<String> {
    None
}

fn env<'a>(pairs: &'a [(&'a str, String)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.clone())
}

fn cookie(name: &str, value: &str, domain: &str) -> Value {
    json!({ "name": name, "value": value, "domain": domain, "path": "/", "expires": -1,
            "httpOnly": false, "secure": false, "sameSite": "Lax" })
}

struct Fixture {
    _d: tempfile::TempDir,
    data: PathBuf,
    start: PathBuf,
    key: Option<Key>,
}

impl Fixture {
    fn new(keyed: bool) -> Fixture {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let start = d.path().join("start");
        std::fs::create_dir_all(data.join("images")).unwrap();
        std::fs::create_dir_all(&start).unwrap();
        let key = keyed.then(|| Key::parse(K1).unwrap());
        if let Some(k) = &key {
            std::fs::write(data.join("key-check"), seal(b"stillroom-key-check-v1", k.content())).unwrap();
        }
        Fixture {
            _d: d,
            data,
            start,
            key,
        }
    }

    /// A saved session in the reference's shape, named as it names it (an HMAC with a key).
    fn session(&self, site: &str, ua: &str, cookies: &[Value]) {
        let dir = self.data.join("sessions");
        std::fs::create_dir_all(&dir).unwrap();
        let name = self
            .key
            .as_ref()
            .map_or_else(|| site.to_string(), |k| k.name_hmac(site.as_bytes()));
        let doc = json!({ "site": site, "savedAt": "2026-01-01T00:00:00.000Z", "mode": "cookies",
                          "userAgent": ua, "cookies": cookies });
        write_stored(
            &dir.join(format!("{name}.json")),
            doc.to_string().as_bytes(),
            self.key.as_ref(),
        )
        .unwrap();
    }

    fn txt(&self, lines: &[&str]) -> PathBuf {
        let p = self.start.join("cookies.txt");
        std::fs::write(&p, format!("# Netscape HTTP Cookie File\n{}\n", lines.join("\n"))).unwrap();
        p
    }

    fn key(&self) -> Option<Key> {
        self.key.as_ref().map(|_| Key::parse(K1).unwrap())
    }

    fn open(&self) -> OpenLibrary {
        OpenLibrary::open(self.data.clone(), &no_env, self.key()).unwrap()
    }

    fn jar(&self, lib: &OpenLibrary) -> Jar {
        load(lib, &no_env, &self.start, NOW).unwrap()
    }

    fn own_file(&self) -> PathBuf {
        self.data.join("stillroom/cookies.json")
    }
}

#[test]
fn session_cookies_sent() {
    for keyed in [false, true] {
        let f = Fixture::new(keyed);
        f.session("example.com", SESSION_UA, &[cookie("sid", "abc", ".example.com")]);
        let jar = f.jar(&f.open());
        let (c, ua) = jar.headers_for("https://www.example.com/g/1", NOW);
        assert_eq!(c.as_deref(), Some("sid=abc"), "keyed={keyed}");
        assert_eq!(ua.as_deref(), Some(SESSION_UA));
        assert_eq!(jar.headers_for("https://other.org/", NOW), (None, None));
    }
}

#[test]
fn cookies_txt_wins_over_session() {
    let f = Fixture::new(false);
    f.session(
        "example.com",
        SESSION_UA,
        &[
            cookie("sid", "old", ".example.com"),
            cookie("keep", "k", ".example.com"),
        ],
    );
    f.txt(&[".example.com\tTRUE\t/\tFALSE\t0\tsid\tnew"]);
    let jar = f.jar(&f.open());
    let c = jar.headers_for("https://example.com/", NOW).0.unwrap();
    assert!(
        c.contains("sid=new") && !c.contains("sid=old") && c.contains("keep=k"),
        "{}",
        c.len()
    );
    assert_eq!(jar.imported(), vec![("example.com".to_string(), 1)]);

    // STILLROOM_COOKIES names another file and wins over start_dir
    let other = f.start.join("elsewhere.txt");
    std::fs::write(&other, ".example.com\tTRUE\t/\tFALSE\t0\tsid\tenvfile\n").unwrap();
    let pairs = [("STILLROOM_COOKIES", other.to_string_lossy().into_owned())];
    let jar = load(&f.open(), &env(&pairs), &f.start, NOW).unwrap();
    assert!(
        jar.headers_for("https://example.com/", NOW)
            .0
            .unwrap()
            .contains("sid=envfile")
    );
}

#[test]
fn user_agent_order() {
    let f = Fixture::new(false);
    f.session("example.com", SESSION_UA, &[cookie("a", "1", ".example.com")]);
    f.txt(&[".plain.org\tTRUE\t/\tFALSE\t0\tb\t2"]);
    let lib = f.open();
    let ua = |jar: &Jar, url: &str| jar.headers_for(url, NOW).1;
    let jar = f.jar(&lib);
    assert_eq!(
        ua(&jar, "https://example.com/").as_deref(),
        Some(SESSION_UA),
        "session over default"
    );
    assert_eq!(ua(&jar, "https://plain.org/").as_deref(), Some(UA), "default last");
    let pairs = [("STILLROOM_USER_AGENT", "Custom/1".to_string())];
    let jar = load(&lib, &env(&pairs), &f.start, NOW).unwrap();
    assert_eq!(
        ua(&jar, "https://example.com/").as_deref(),
        Some(SESSION_UA),
        "a session not in cookies.txt keeps its own"
    );
    assert_eq!(ua(&jar, "https://plain.org/").as_deref(), Some("Custom/1"));
    // in cookies.txt too: the import's user agent wins, as `importCookies` does
    f.txt(&[".example.com\tTRUE\t/\tFALSE\t0\tc\t3"]);
    let jar = load(&lib, &env(&pairs), &f.start, NOW).unwrap();
    assert_eq!(
        ua(&jar, "https://example.com/").as_deref(),
        Some("Custom/1"),
        "env over session for imported cookies"
    );
}

#[test]
fn cdn_cookie_via_other_session() {
    let f = Fixture::new(false);
    f.session("example.com", SESSION_UA, &[cookie("cdn", "tok", "cdn.other.net")]);
    let jar = f.jar(&f.open());
    let (c, ua) = jar.headers_for("https://cdn.other.net/p/1.jpg", NOW);
    assert_eq!(c.as_deref(), Some("cdn=tok"));
    assert_eq!(ua.as_deref(), Some(SESSION_UA));
    assert_eq!(
        jar.headers_for("https://img.third.net/1.jpg", NOW),
        (None, None),
        "no cookie matches"
    );
}

#[test]
fn set_cookie_kept_only_with_session() {
    let f = Fixture::new(false);
    f.session("example.com", SESSION_UA, &[cookie("sid", "abc", ".example.com")]);
    let lib = f.open();
    let jar = f.jar(&lib);
    let set = [
        "fresh=1; Path=/".to_string(),
        "sid=renewed; Path=/; Domain=example.com".to_string(),
    ];
    jar.store("https://nosession.org/x", &set, NOW);
    jar.save(&lib).unwrap();
    assert!(!f.own_file().exists(), "no session, nothing kept, no file");
    assert_eq!(jar.headers_for("https://nosession.org/", NOW), (None, None));

    jar.store("https://example.com/x", &set, NOW);
    let c = jar.headers_for("https://example.com/y", NOW).0.unwrap();
    assert!(c.contains("fresh=1") && c.contains("sid=renewed") && !c.contains("sid=abc"));
    jar.save(&lib).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(f.own_file()).unwrap()).unwrap();
    assert_eq!(saved["example.com"]["cookies"].as_array().unwrap().len(), 2);

    // a new run sees it, over the session
    let again = f.jar(&lib);
    assert!(
        again
            .headers_for("https://example.com/", NOW)
            .0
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
        f.session("example.com", SESSION_UA, &[cookie("sid", "abc", ".example.com")]);
        let lib = f.open();
        let jar = f.jar(&lib);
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
        assert_eq!(raw.starts_with(b"STILLRM1"), keyed);
        assert_eq!(
            String::from_utf8_lossy(&raw).contains("\"value\":\"v\""),
            !keyed,
            "plain without a key only"
        );
        assert!(
            f.jar(&lib)
                .headers_for("https://example.com/", NOW)
                .0
                .unwrap()
                .contains("n=v")
        );
        let mut temps = std::fs::read_dir(f.data.join("stillroom")).unwrap().flatten();
        assert!(temps.all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));
    }
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let md = e.metadata().unwrap();
        if md.is_file() {
            out.insert(e.path(), (std::fs::read(e.path()).unwrap(), md.modified().unwrap()));
        }
    }
    out
}

#[test]
fn sessions_untouched() {
    let f = Fixture::new(true);
    f.session("example.com", SESSION_UA, &[cookie("sid", "abc", ".example.com")]);
    f.txt(&[".example.com\tTRUE\t/\tFALSE\t0\tsid\tnew"]);
    let before = (snapshot(&f.data.join("sessions")), snapshot(&f.start));
    let lib = f.open();
    let jar = f.jar(&lib);
    jar.store("https://example.com/", &["x=1".to_string()], NOW);
    jar.save(&lib).unwrap();
    jar.reload_if_changed(&no_env, &f.start, NOW);
    assert_eq!(before, (snapshot(&f.data.join("sessions")), snapshot(&f.start)));
}

#[test]
fn cookies_txt_reread_on_change() {
    let f = Fixture::new(false);
    let path = f.txt(&[".example.com\tTRUE\t/\tFALSE\t0\tsid\tone"]);
    let jar = f.jar(&f.open());
    let sid = |jar: &Jar| jar.headers_for("https://example.com/", NOW).0;
    assert_eq!(sid(&jar).as_deref(), Some("sid=one"));
    // same mtime: not read again, even if the bytes differ
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, ".example.com\tTRUE\t/\tFALSE\t0\tsid\ttwo\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    jar.reload_if_changed(&no_env, &f.start, NOW);
    assert_eq!(sid(&jar).as_deref(), Some("sid=one"));
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime + Duration::from_secs(5))
        .unwrap();
    jar.reload_if_changed(&no_env, &f.start, NOW);
    assert_eq!(sid(&jar).as_deref(), Some("sid=two"));
    // gone: the jar keeps what it has
    std::fs::remove_file(&path).unwrap();
    jar.reload_if_changed(&no_env, &f.start, NOW);
    assert_eq!(sid(&jar).as_deref(), Some("sid=two"));
}

#[test]
fn bad_session_skipped_wrong_key_errors() {
    let f = Fixture::new(false);
    f.session(
        "example.com",
        SESSION_UA,
        &[cookie("sid", "abc", ".example.com"), json!({ "value": "no name" })],
    );
    let dir = f.data.join("sessions");
    std::fs::write(dir.join("half.json"), b"{\"site\": \"half.com\", \"coo").unwrap();
    std::fs::write(
        dir.join("bad-site.json"),
        json!({ "site": "../evil", "cookies": [] }).to_string(),
    )
    .unwrap();
    std::fs::write(dir.join("notes.txt"), b"ignored").unwrap();
    let jar = f.jar(&f.open());
    assert_eq!(
        jar.headers_for("https://example.com/", NOW).0.as_deref(),
        Some("sid=abc"),
        "bad cookie skipped alone"
    );
    assert_eq!(jar.headers_for("https://half.com/", NOW), (None, None));

    // a sealed session that won't open is an error, never an empty jar
    let k = Fixture::new(true);
    k.session("example.com", SESSION_UA, &[cookie("sid", "abc", ".example.com")]);
    let wrong = OpenLibrary::open(k.data.clone(), &no_env, Some(Key::parse(K1).unwrap())).unwrap();
    std::fs::write(
        k.data.join("sessions/zzz.json"),
        seal(b"{}", Key::parse(K2).unwrap().content()),
    )
    .unwrap();
    assert!(load(&wrong, &no_env, &k.start, NOW).is_err());
}

#[test]
fn jar_debug_hides_values() {
    let f = Fixture::new(false);
    f.session(
        "example.com",
        SESSION_UA,
        &[cookie("sid", "SECRETVALUE", ".example.com")],
    );
    f.txt(&[".example.com\tTRUE\t/\tFALSE\t0\tt\tSECRETVALUE"]);
    let jar = f.jar(&f.open());
    let shown = format!("{jar:?}");
    assert!(
        !shown.contains("SECRETVALUE") && shown.contains("example.com"),
        "{shown}"
    );
}

#[test]
fn deleted_cookie_stays_deleted_and_unchanged_set_cookie_writes_nothing() {
    let f = Fixture::new(false);
    f.session(
        "example.com",
        SESSION_UA,
        &[
            cookie("sid", "abc", ".example.com"),
            cookie("keep", "k", ".example.com"),
        ],
    );
    f.txt(&[".example.com\tTRUE\t/\tFALSE\t0\tfromtxt\tt"]);
    let lib = f.open();
    let jar = f.jar(&lib);
    let del = |n: &str| format!("{n}=; Path=/; Domain=example.com; Max-Age=0");
    jar.store("https://example.com/", &[del("sid"), del("fromtxt")], NOW);
    let c = jar.headers_for("https://example.com/", NOW).0.unwrap();
    assert_eq!(c, "keep=k");
    jar.save(&lib).unwrap();
    let jar = f.jar(&lib);
    assert_eq!(
        jar.headers_for("https://example.com/", NOW).0.as_deref(),
        Some("keep=k"),
        "gone after load"
    );
    jar.reload_if_changed(&no_env, &f.start, NOW);
    assert_eq!(
        jar.headers_for("https://example.com/", NOW).0.as_deref(),
        Some("keep=k")
    );
    // set again: the tombstone goes
    jar.store(
        "https://example.com/",
        &["sid=back; Path=/; Domain=example.com".to_string()],
        NOW,
    );
    assert!(
        jar.headers_for("https://example.com/", NOW)
            .0
            .unwrap()
            .contains("sid=back")
    );

    // the same Set-Cookie twice: one write
    let f = Fixture::new(false);
    f.session("example.com", SESSION_UA, &[cookie("a", "1", ".example.com")]);
    let lib = f.open();
    let jar = f.jar(&lib);
    let line = ["n=v; Path=/".to_string()];
    jar.store("https://example.com/", &line, NOW);
    jar.save(&lib).unwrap();
    std::fs::remove_file(f.own_file()).unwrap();
    jar.store("https://example.com/", &line, NOW);
    jar.save(&lib).unwrap();
    assert!(!f.own_file().exists(), "nothing changed, nothing written");

    // an env user agent is not written down
    let pairs = [("STILLROOM_USER_AGENT", "EnvUA/1".to_string())];
    let jar = load(&lib, &env(&pairs), &f.start, NOW).unwrap();
    jar.store("https://example.com/", &["z=1; Path=/".to_string()], NOW);
    jar.save(&lib).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(f.own_file()).unwrap()).unwrap();
    assert_eq!(saved["example.com"]["userAgent"], SESSION_UA);
}
