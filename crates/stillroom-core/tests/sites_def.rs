//! Site definitions: the format, its validator (credentials, headers, user-info, same site) and the registry.
#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use stillroom_core::download::pace::save_own_pace;
use stillroom_core::download::settings::AutoPace;
use stillroom_core::download::sites::def::{
    DefKind, Paging, SiteDef, Source, Title, fallback_cycle, parse, redact, validate,
};
use stillroom_core::download::sites::{Resolved, USER_DIR, assign, load, set_on};
use stillroom_core::library::OpenLibrary;
use stillroom_core::stored::write_stored;

fn no_env(_: &str) -> Option<String> {
    None
}

fn library() -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
    (d, data, lib)
}

fn user_dir(data: &Path) -> PathBuf {
    let dir = data.join("stillroom").join(USER_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The format's sample, as written in the plan (with `fallback` moved above the tables, where TOML keeps it a
/// top-level key).
const FULL: &str = r##"
format = 1
id = "example-photos"            # [a-z0-9-]{2,40}, unique across built-in and user definitions
name = "Example photo site"
kind = "site"                    # "site" (named hosts) | "family" (any host)
hosts = ["photos.example.org"]   # site: 1..=20 hosts (exact, or "*.example.org"); family: none
paths = ['^/album/(?<album>\d+)'] # regexes over path + query, at least one; named groups become variables
auto = true                      # family only: may be picked by a probe (else only when assigned to a site)
fallback = "example-photos-html" # another definition's id, used when list.url answers 401/403

[detect]                         # family with auto only
url = "{origin}/api/albums?limit=1"
json = "albums[0].id"            # or css = "div.album" ; the probe matches when it finds something

[vars]                           # more variables, beside the path groups
tags = { query = "tags" }        # from the address' query
post = { page = "link[rel=shortlink]", attr = "href", regex = '[?&]p=(\d+)' }  # read from the address' page

[gallery]
title = "{tags}"                 # a template, or { css = "h1" } / { json = "album.title", url = "…" }

[list]
url = "{origin}/api/album/{album}/photos?page={page}&per_page=100"
first = "…"                      # optional: the first page's address, when it differs (cursor paging)
paging = "number"                # number ({page}) | offset ({offset}) | cursor ({cursor}) | next ({next_css})
page_start = 1
per_page = 100                   # offset paging, and the "short page ends it" rule
cursor = "continue.token"        # cursor paging: the JSON path of the next cursor; absent ends it
next_css = "a[rel=next]"         # next paging
max_pages = 200
end_status = [400]               # statuses past the first page that mean "no more pages" (WordPress)
json = ["photos[*]", "[*]"]      # items: the first path that gives an array wins
# or css = "a.thumb", with attr = "href" for each item's own page
full = ["original_url"]          # JSON paths on each item: the first present is the full size
thumb = "preview_url"            # kept as the item's thumb, never requested
page_url = "{origin}/photo/{item.id}"  # the item's own page (its Referer, and for [post])
item_title = "title"             # optional

[post]                           # only when the full size is on each item's own page
css = "#main_image"
attr = "src"                     # or json = "photo.url" when page_url answers JSON

[listing]                        # a listing of galleries instead of pictures
css = "a.album"                  # or json = "albums[*].url"
attr = "href"

[pace]                           # hints: only ever slower than the owner's settings
page_delay_ms = 1000
image_delay_ms = 500
pictures_at_once = 2
"##;

/// A minimal valid site definition.
const MINIMAL: &str = r#"format = 1
id = "example-photos"
name = "Example photo site"
kind = "site"
hosts = ["photos.example.org"]
paths = ['^/album/(?<album>\d+)']

[list]
url = "{origin}/api/album/{album}/photos?page={page}"
json = ["photos[*]"]
full = ["original_url"]
"#;

fn user(name: &str) -> Source {
    Source::User(PathBuf::from(format!("/defs/{name}")))
}

/// Every problem with a definition text, one per line ("" when it is fine).
fn problems(text: &str, others: &[&str]) -> String {
    let ids: HashSet<String> = others.iter().map(|s| (*s).to_string()).collect();
    match parse(text, user("bad.toml")) {
        Err(e) => e.to_string(),
        Ok(def) => match validate(&def, &ids) {
            Ok(()) => String::new(),
            Err(errs) => errs.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"),
        },
    }
}

/// The definitions besides the built-in families: the owner's files and the profiles.
fn own(reg: &stillroom_core::download::sites::Registry) -> Vec<std::sync::Arc<SiteDef>> {
    reg.defs()
        .iter()
        .filter(|d| d.source != Source::Builtin)
        .cloned()
        .collect()
}

#[test]
fn parse_minimal_and_full() {
    let full = parse(FULL, Source::Builtin).unwrap();
    assert_eq!(full.id, "example-photos");
    assert_eq!(full.kind, DefKind::Site);
    assert_eq!(full.vars.keys().collect::<Vec<_>>(), ["post", "tags"]);
    assert!(matches!(full.gallery.unwrap().title, Some(Title::Template(t)) if t == "{tags}"));
    let list = full.list.unwrap();
    assert_eq!(list.paging, Paging::Number);
    assert_eq!(list.json, ["photos[*]", "[*]"]);
    assert_eq!(list.end_status, [400]);
    assert_eq!(full.pace.unwrap().pictures_at_once, Some(2));
    assert_eq!(full.fallback.as_deref(), Some("example-photos-html"));

    let min = parse(MINIMAL, user("min.toml")).unwrap();
    assert_eq!(validate(&min, &HashSet::new()), Ok(()));
    assert!(min.matches_host("photos.example.org"));
    assert!(min.matches_path(&url::Url::parse("https://photos.example.org/album/12?x=1").unwrap()));
    assert!(!min.matches_path(&url::Url::parse("https://photos.example.org/user/12").unwrap()));
}

#[test]
fn validation_errors_table() {
    let cases: Vec<(&str, String, Vec<&str>)> = vec![
        (
            "unknown key",
            MINIMAL.replace("kind = \"site\"\n", "pasword = \"x\"\nkind = \"site\"\n"),
            vec![],
        ),
        (
            "bad regex",
            MINIMAL.replace(r"(?<album>\d+)'", r"(?<album>\d+'"),
            vec![],
        ),
        (
            "bad selector",
            MINIMAL.replace("json = [\"photos[*]\"]", "css = \"a[[\""),
            vec![],
        ),
        (
            "unknown template variable",
            MINIMAL.replace("{album}/photos", "{albm}/photos"),
            vec![],
        ),
        (
            "cursor paging without cursor",
            MINIMAL.replace("[list]\n", "[list]\npaging = \"cursor\"\n"),
            vec![],
        ),
        (
            "both list and listing",
            format!("{MINIMAL}\n[listing]\ncss = \"a.album\"\n"),
            vec![],
        ),
        ("duplicate id", MINIMAL.to_string(), vec!["example-photos"]),
        (
            "fallback to itself",
            MINIMAL.replace("kind =", "fallback = \"example-photos\"\nkind ="),
            vec![],
        ),
        (
            "hints out of range",
            format!("{MINIMAL}\n[pace]\npictures_at_once = 9\npage_delay_ms = 70000\n"),
            vec![],
        ),
        (
            "a 70 KiB file",
            format!("{MINIMAL}{}", "# padding padding padding\n".repeat(70 * 1024 / 26)),
            vec![],
        ),
    ];
    let mut out = String::new();
    for (name, text, others) in cases {
        let p = problems(&text, &others);
        assert!(!p.is_empty(), "{name} gave no problem");
        writeln!(out, "{name}:\n{p}\n").unwrap();
    }

    // a cycle through two definitions
    let mut a = parse(MINIMAL, user("a.toml")).unwrap();
    a.id = "site-a".into();
    a.fallback = Some("site-b".into());
    let fallbacks = HashMap::from([
        ("site-a".to_string(), "site-b".to_string()),
        ("site-b".into(), "site-a".into()),
    ]);
    let cycle = fallback_cycle(&a, &fallbacks).unwrap();
    writeln!(out, "fallback cycle:\n{cycle}").unwrap();
    insta::assert_snapshot!(out);
}

#[test]
fn gallery_format_keys() {
    let listing = |body: &str| {
        format!(
            "format = 1\nid = \"pages\"\nname = \"Pages\"\nkind = \"site\"\nhosts = [\"photos.example.org\"]\n\
             paths = ['^/']\n\n[listing]\n{body}"
        )
    };
    // the owner's gallery pattern, followed through next links
    assert_eq!(
        problems(&listing("pattern = \"gallery\"\nnext_css = \"a[rel=next]\"\n"), &[]),
        ""
    );
    for (body, words) in [
        ("pattern = \"links\"\n", "can only be \"gallery\""),
        (
            "pattern = \"gallery\"\ncss = \"a\"\n",
            "exactly one of `css`, `json` and `pattern`",
        ),
        ("json = \"items[*]\"\nnext_css = \"a\"\n", "can't go with `json`"),
    ] {
        let p = problems(&listing(body), &[]);
        assert!(p.contains(words), "{body}: {p}");
    }
    // a title tried in turn, full sizes checked against a pattern and read beside another field, one page
    let ok = MINIMAL
        .replace(
            "[list]\n",
            "[gallery]\ntitle = [{ css = \"h1\" }, { css = \"meta\", attr = \"content\" }]\n\n[list]\n",
        )
        .replace(
            "full = [\"original_url\"]",
            "full = [\"name\", \"url\"]\nfull_base = \"url\"\nfull_match = '\\.jpg$'\nthumb = [\"a\", \"b\"]",
        );
    assert_eq!(problems(&ok, &[]), "");
    let one_page = MINIMAL
        .replace("?page={page}", "")
        .replace("[list]\n", "[list]\npaging = \"none\"\n");
    assert_eq!(problems(&one_page, &[]), "");
    let bad = MINIMAL.replace("full = [\"original_url\"]", "full = [\"url\"]\nfull_match = '('");
    assert!(
        problems(&bad, &[]).contains("`full_match` doesn't compile"),
        "{}",
        problems(&bad, &[])
    );
    let empty_title = MINIMAL.replace("[list]\n", "[gallery]\ntitle = []\n\n[list]\n");
    assert!(
        problems(&empty_title, &[]).contains("lists no reads"),
        "{}",
        problems(&empty_title, &[])
    );
}

#[test]
fn credential_names_refused() {
    let cases = [
        MINIMAL.replace("kind =", "api_key = \"s3cr3t\"\nkind ="),
        format!("{MINIMAL}\n[vars]\napi_key = {{ query = \"s3cr3t\" }}\n"),
        MINIMAL.replace("?page={page}", "?page={page}&api_key={k}"),
        MINIMAL.replace("kind =", "Pass-Hash = \"s3cr3t\"\nkind ="),
    ];
    for text in cases {
        let p = problems(&text, &[]);
        assert!(
            p.contains("looks like a credential, and a definition can't carry passwords"),
            "{p}"
        );
        assert!(!p.contains("s3cr3t"), "{p}");
    }
    let query = problems(&MINIMAL.replace("?page={page}", "?page={page}&api_key=s3cr3t"), &[]);
    assert!(
        query.contains("the query parameter `api_key` looks like a credential"),
        "{query}"
    );
    assert!(!query.contains("s3cr3t"), "{query}");
}

#[test]
fn userinfo_refused() {
    let text = MINIMAL.replace("{origin}/api", "https://u:p@photos.example.org/api");
    let p = problems(&text, &[]);
    assert!(p.contains("has a user name or password in it"), "{p}");
    assert!(!p.contains("u:p"), "{p}");
}

#[test]
fn headers_refused() {
    let p = problems(&format!("{MINIMAL}\n[headers]\nAccept = \"x\"\n"), &[]);
    assert!(
        p.starts_with("bad.toml line 13: unknown key `headers`: a definition can't set request headers"),
        "{p}"
    );
}

#[test]
fn off_site_page_refused() {
    let hosts = MINIMAL.replace("photos.example.org", "example.org");
    let off = problems(&hosts.replace("{origin}/api", "https://api.other.example/api"), &[]);
    assert!(
        off.contains("must start with {origin} or an address on the site's own hosts"),
        "{off}"
    );
    assert_eq!(
        problems(&hosts.replace("{origin}/api", "https://api.example.org/api"), &[]),
        ""
    );
    // {origin} followed by anything but a path or query could change the host
    let sneaky = problems(&hosts.replace("{origin}/api", "{origin}.other.example/api"), &[]);
    assert!(sneaky.contains("must go on from {origin} with / or ?"), "{sneaky}");
    // a family has no hosts: only {origin} pages
    let family = "format = 1\nid = \"fam\"\nname = \"F\"\nkind = \"family\"\npaths = ['^/']\n\n[list]\n\
                  url = \"https://example.org/?page={page}\"\njson = [\"a\"]\nfull = [\"u\"]\n";
    assert!(problems(family, &[]).contains("must start with {origin}"));
}

#[test]
fn bad_file_skipped_rest_load() {
    let (_d, data, lib) = library();
    let dir = user_dir(&data);
    std::fs::write(dir.join("a-good.toml"), MINIMAL).unwrap();
    std::fs::write(dir.join("b-bad.toml"), "format = 1\nid = \"b\"\nname = = \"x\"\n").unwrap();
    std::fs::write(dir.join("notes.txt"), "not a definition").unwrap();
    let reg = load(&lib, &Value::Null);
    assert_eq!(
        own(&reg).iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["example-photos"]
    );
    assert_eq!(reg.errors().len(), 1, "{:?}", reg.errors());
    assert_eq!(reg.errors()[0].file, "b-bad.toml");
    assert_eq!(reg.errors()[0].line, Some(3));
}

#[cfg(unix)]
#[test]
fn symlink_leaving_folder_refused() {
    let (d, data, lib) = library();
    let outside = d.path().join("outside.toml");
    std::fs::write(&outside, MINIMAL).unwrap();
    std::os::unix::fs::symlink(&outside, user_dir(&data).join("link.toml")).unwrap();
    let reg = load(&lib, &Value::Null);
    assert!(own(&reg).is_empty());
    assert!(
        reg.errors()[0]
            .to_string()
            .contains("link.toml: it points outside the sites folder")
    );
}

#[test]
fn duplicate_id_first_wins() {
    let (_d, data, lib) = library();
    let dir = user_dir(&data);
    std::fs::write(dir.join("a.toml"), MINIMAL).unwrap();
    std::fs::write(dir.join("b.toml"), MINIMAL).unwrap();
    let reg = load(&lib, &Value::Null);
    assert_eq!(own(&reg).len(), 1);
    assert_eq!(own(&reg)[0].source, Source::User(dir.join("a.toml")));
    assert!(
        reg.errors()[0]
            .to_string()
            .starts_with("b.toml: the id `example-photos` is already used")
    );
}

fn family(id: &str, auto: bool) -> String {
    let detect = if auto {
        "auto = true\n\n[detect]\nurl = \"{origin}/api?limit=1\"\njson = \"a\"\n"
    } else {
        ""
    };
    format!(
        "format = 1\nid = \"{id}\"\nname = \"{id}\"\nkind = \"family\"\npaths = ['^/posts']\n{detect}\n[list]\n\
         url = \"{{origin}}/api?page={{page}}\"\njson = [\"posts[*]\"]\nfull = [\"file_url\"]\n"
    )
}

fn id_of(r: &Resolved) -> String {
    match r {
        Resolved::Def(d) => d.id.clone(),
        Resolved::Probe(ds) => format!(
            "probe {}",
            ds.iter().map(|d| d.id.as_str()).collect::<Vec<_>>().join(",")
        ),
        Resolved::Plugin(p) => p.id().to_string(),
        Resolved::Scraper => "scraper".into(),
    }
}

#[test]
fn resolve_order() {
    let (_d, data, lib) = library();
    let dir = user_dir(&data);
    std::fs::write(dir.join("user-site.toml"), MINIMAL).unwrap();
    for id in ["fam-a", "fam-b", "fam-c"] {
        std::fs::write(dir.join(format!("{id}.toml")), family(id, true)).unwrap();
    }
    std::fs::write(
        dir.join("fam-x.toml"),
        family("fam-x", false).replace("'^/posts'", "'^/'"),
    )
    .unwrap();
    let profiles = json!({ "example.org": { "selector": "#g" }, "example.com": {} });

    let reg = load(&lib, &profiles);
    assert!(reg.errors().is_empty(), "{:?}", reg.errors());
    let table = [
        ("https://photos.example.org/album/1", Some("fam-x"), "fam-x"),
        ("https://photos.example.org/album/1", None, "example-photos"),
        ("https://photos.example.org/album/1", Some("no-such"), "example-photos"),
        ("https://www.example.org/album/1", None, "example.org"),
        ("https://example.com/posts/5", None, "example.com"),
        ("https://board.example.net/posts/5", None, "probe fam-a,fam-b"),
        ("https://board.example.net/about", None, "scraper"),
        ("https://board.example.net/about", Some("fam-x"), "fam-x"),
        ("not an address", None, "scraper"),
    ];
    for (url, assigned, want) in table {
        assert_eq!(id_of(&reg.resolve(url, assigned)), want, "{url} {assigned:?}");
    }

    // switched off: skipped wherever it would have won
    for id in ["example-photos", "fam-x", "fam-a"] {
        set_on(&lib, id, false).unwrap();
    }
    let reg = load(&lib, &profiles);
    assert!(!reg.is_on("fam-a"));
    assert_eq!(
        id_of(&reg.resolve("https://photos.example.org/album/1", Some("fam-x"))),
        "example.org"
    );
    assert_eq!(
        id_of(&reg.resolve("https://board.example.net/posts/5", None)),
        "probe fam-b,fam-c"
    );
    set_on(&lib, "fam-a", true).unwrap();
    assert!(load(&lib, &profiles).is_on("fam-a"));
}

#[test]
fn profiles_listed_read_only() {
    let (_d, data, lib) = library();
    let raw = json!({ "example.org": { "selector": "#g", "slideshowSelector": "#s", "pageQuery": "a.p", "pageParam": "pg" } });
    let file = data.join("profiles.json");
    write_stored(&file, raw.to_string().as_bytes(), None).unwrap();
    let before = std::fs::read(&file).unwrap();

    let reg = load(&lib, &raw);
    let d: &SiteDef = &own(&reg)[0];
    assert_eq!(d.source, Source::Profile);
    assert_eq!(d.kind, DefKind::Site);
    let walk = d.profile.as_ref().unwrap();
    assert_eq!(walk.selector.as_deref(), Some("#g"));
    assert_eq!(walk.slideshow_selector.as_deref(), Some("#s"));
    assert_eq!(walk.page_query.as_deref(), Some("a.p"));
    assert_eq!(walk.page_param.as_deref(), Some("pg"));
    set_on(&lib, "example.org", false).unwrap();
    assign(&lib, "example.org", Some("example.org")).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

/// The assigned definition and the site's own slow-down share `sites.<site>`: each writer keeps the other's key.
#[test]
fn assignment_and_own_pace_share_the_site() {
    let (_d, _data, lib) = library();
    let slow = AutoPace {
        image_delay_ms: Some(600),
        ..AutoPace::default()
    };
    assign(&lib, "example.org", Some("fam-a")).unwrap();
    save_own_pace(&lib, "example.org", Some(&slow)).unwrap();
    let prefs: Value = lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(
        prefs["sites"]["example.org"],
        json!({ "definition": "fam-a", "auto": { "imageDelayMs": 600 } })
    );
    save_own_pace(&lib, "example.org", None).unwrap();
    let prefs: Value = lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs["sites"]["example.org"], json!({ "definition": "fam-a" }));
    save_own_pace(&lib, "example.org", Some(&slow)).unwrap();
    assign(&lib, "example.org", None).unwrap();
    let prefs: Value = lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(
        prefs["sites"]["example.org"],
        json!({ "auto": { "imageDelayMs": 600 } })
    );
    save_own_pace(&lib, "example.org", None).unwrap();
    let prefs: Value = lib.read_own_json("prefs.json", Value::Null).unwrap();
    assert_eq!(prefs["sites"], json!({}));
}

#[test]
fn redact_table() {
    for (url, want) in [
        (
            "https://example.org/a/b?tags=cat&page=2",
            "https://example.org/a/b?tags=…&page=…",
        ),
        ("https://example.org/a/b", "https://example.org/a/b"),
        ("https://example.org/a#frag", "https://example.org/a"),
        ("https://example.org/a?k=v#frag", "https://example.org/a?k=…"),
        ("https://u:p@example.org/a?flag", "https://example.org/a?flag=…"),
        ("{origin}/api?page={page}", "{origin}/api?page=…"),
    ] {
        assert_eq!(redact(url), want);
    }
}

#[test]
fn ranges_and_shapes_validated() {
    let list = |extra: &str| MINIMAL.replace("[list]\n", &format!("[list]\n{extra}\n"));
    let p = problems(&list("per_page = 0"), &[]);
    assert!(p.contains("`per_page` must be 1 to 1000"), "{p}");
    let p = problems(&list("page_start = 2000000"), &[]);
    assert!(p.contains("`page_start` can be at most"), "{p}");
    let p = problems(&list("end_status = [200]"), &[]);
    assert!(p.contains("`end_status` can only name 400, 404 and 410"), "{p}");
    assert_eq!(problems(&list("end_status = [400, 404, 410]"), &[]), "");
    // a list with nowhere to find the full size
    let p = problems(&MINIMAL.replace("full = [\"original_url\"]\n", ""), &[]);
    assert!(p.contains("[list] needs `full`"), "{p}");
    // item fields only on an item's own page
    let p = problems(&MINIMAL.replace("{album}/photos", "{item.id}/photos"), &[]);
    assert!(p.contains("item fields can only be used in `page_url`"), "{p}");
    assert_eq!(problems(&list("page_url = \"{origin}/photo/{item.id}\""), &[]), "");
    // an absolute page address: https only, no port of its own
    let hosts = MINIMAL.replace("{origin}/api", "http://photos.example.org/api");
    assert!(problems(&hosts, &[]).contains("must use https:// or {origin}"));
    let port = MINIMAL.replace("{origin}/api", "https://photos.example.org:8443/api");
    assert!(problems(&port, &[]).contains("names a port"));
}

#[test]
fn type_errors_never_echo_values() {
    let p = problems(&MINIMAL.replace("[list]\n", "[list]\nper_page = \"s3cr3t\"\n"), &[]);
    assert!(p.contains("a value isn't what this key takes"), "{p}");
    assert!(!p.contains("s3cr3t"), "{p}");
    let p = problems(&MINIMAL.replace("kind = \"site\"", "kind = \"s3cr3t\""), &[]);
    assert!(!p.contains("s3cr3t"), "{p}");
}

#[test]
fn error_lines_point_at_the_key_not_a_mention() {
    // `api_key` is mentioned in a comment and a value first; the line is the one that sets it
    let text = MINIMAL.replace(
        "kind = \"site\"\n",
        "# no api_key here\nkind = \"site\"\nnote = \"api_key\"\napi_key = \"x\"\n",
    );
    let e = parse(&text, user("bad.toml")).unwrap_err();
    assert_eq!(e.line, Some(7), "{e}");
}

#[test]
fn fallback_to_a_dropped_definition_is_none() {
    let (_d, data, lib) = library();
    let dir = user_dir(&data);
    let with = MINIMAL.replace("kind =", "fallback = \"broken-html\"\nkind =");
    std::fs::write(dir.join("a.toml"), with).unwrap();
    // the definition it names doesn't validate, so it isn't loaded
    let broken = MINIMAL
        .replace("id = \"example-photos\"", "id = \"broken-html\"")
        .replace("{album}/photos", "{nope}/photos");
    std::fs::write(dir.join("b.toml"), broken).unwrap();
    let reg = load(&lib, &Value::Null);
    assert_eq!(own(&reg).len(), 1, "{:?}", reg.errors());
    assert_eq!(own(&reg)[0].fallback, None);
}

#[test]
fn an_invalid_first_copy_doesnt_take_the_id() {
    let (_d, data, lib) = library();
    let dir = user_dir(&data);
    std::fs::write(dir.join("a.toml"), MINIMAL.replace("{album}/photos", "{nope}/photos")).unwrap();
    std::fs::write(dir.join("b.toml"), MINIMAL).unwrap();
    let reg = load(&lib, &Value::Null);
    assert_eq!(own(&reg).len(), 1);
    assert_eq!(own(&reg)[0].source, Source::User(dir.join("b.toml")));
}

#[cfg(unix)]
#[test]
fn a_pipe_in_the_folder_never_blocks_loading() {
    let (_d, data, lib) = library();
    let dir = user_dir(&data);
    std::fs::write(dir.join("a.toml"), MINIMAL).unwrap();
    let ok = std::process::Command::new("mkfifo")
        .arg(dir.join("b.toml"))
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return; // no mkfifo here
    }
    let reg = load(&lib, &Value::Null);
    assert_eq!(own(&reg).len(), 1);
    assert!(
        reg.errors()[0].to_string().contains("isn't a plain file"),
        "{:?}",
        reg.errors()
    );
}
