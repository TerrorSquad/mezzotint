//! The manifest and the permission map (M24 Task 1).

use std::path::Path;

use mezzotint_plugins::manifest::{AppliesTo, MAX_ENTRIES, ManifestError};
use mezzotint_plugins::permission::{self, HOOKS, IMPORTS, Need, qualified};
use mezzotint_plugins::{Manifest, Permission, Undeclared};

const SAMPLE: &str = r#"
id = "sample"
name = "Sample"
version = "0.1.0"
description = "Tags landscapes, mirrors a picture, reads a page, imports a list, exports an index, reads PPM and albums."
permissions = [
  "library.read",
  "pictures.read",
  "library.write",
  "ui.menu",
  "files.export",
  "net",
  "decode",
  "sites.read",
]
net-hosts = ["example.org"]
actions = [
  { id = "tag-landscape", label = "Tag as landscape", applies-to = "pictures" },
  { id = "mirror-copy", label = "Mirror copy", applies-to = "pictures" },
  { id = "fetch-page", label = "Fetch example.org", applies-to = "galleries" },
]
importers = [{ id = "list-txt", label = "A list.txt folder" }]
exporters = [{ id = "index-html", label = "An index.html page" }]
decoders = [{ id = "ppm", name = "PPM", extensions = ["ppm"], magic = [{ offset = 0, hex = "5036" }] }]
sites = [{ id = "albums", name = "Album pages", hosts = ["example.org"], paths = ['^/album/\d+$', '^/albums$'] }]
"#;

fn parse(text: &str) -> Result<Manifest, ManifestError> {
    Manifest::parse(text.as_bytes())
}

#[test]
fn manifest_parses_sample_shape() {
    let m = parse(SAMPLE).expect("sample");
    assert_eq!(m.id, "sample");
    assert_eq!(m.permissions.len(), Permission::ALL.len());
    assert_eq!(m.actions.len(), 3);
    assert_eq!(m.actions[1].applies_to, AppliesTo::Pictures);
    assert_eq!(m.importers[0].id, "list-txt");
    assert_eq!(m.exporters[0].label, "An index.html page");
}

#[test]
fn manifest_rejects_unknown_fields() {
    let top = format!("{SAMPLE}\nhomepage = \"x\"\n");
    assert!(matches!(parse(&top), Err(ManifestError::Format(_))));
    let action = SAMPLE.replace(
        "applies-to = \"galleries\" },\n]",
        "applies-to = \"galleries\", key = \"k\" },\n]",
    );
    assert_ne!(action, SAMPLE);
    assert!(matches!(parse(&action), Err(ManifestError::Format(_))));
    let perm = SAMPLE.replace("\"ui.menu\"", "\"ui.panel\"");
    assert!(matches!(parse(&perm), Err(ManifestError::Format(_))));
    assert!(matches!(Manifest::parse(&[0xff, 0xfe]), Err(ManifestError::NotText)));
    assert!(matches!(
        Manifest::parse(&vec![b' '; 64 * 1024 + 1]),
        Err(ManifestError::TooLarge)
    ));
}

#[test]
fn manifest_limits() {
    for bad in ["", "Upper", "a_b", "a b", &"a".repeat(41)] {
        let text = SAMPLE.replace("id = \"sample\"", &format!("id = \"{bad}\""));
        assert!(matches!(parse(&text), Err(ManifestError::BadId(_))), "{bad:?}");
    }
    assert!(parse(&SAMPLE.replace("id = \"sample\"", &format!("id = \"{}\"", "a".repeat(40)))).is_ok());

    let long = "x".repeat(61);
    let text = SAMPLE.replace("Tag as landscape", &long);
    assert_eq!(parse(&text), Err(ManifestError::BadLabel));
    assert!(parse(&SAMPLE.replace("Tag as landscape", &"x".repeat(60))).is_ok());

    let dup = SAMPLE.replace("mirror-copy", "tag-landscape");
    assert_eq!(parse(&dup), Err(ManifestError::DuplicateId("tag-landscape".into())));

    let actions = |n: usize| {
        let rows: Vec<String> = (0..n)
            .map(|i| format!("{{ id = \"a{i}\", label = \"A{i}\", applies-to = \"galleries\" }}"))
            .collect();
        format!(
            "id = \"p\"\nname = \"P\"\nversion = \"1\"\npermissions = [\"ui.menu\"]\nactions = [{}]\n",
            rows.join(", ")
        )
    };
    assert!(parse(&actions(MAX_ENTRIES)).is_ok());
    assert_eq!(parse(&actions(MAX_ENTRIES + 1)), Err(ManifestError::TooMany("actions")));

    let no_menu = SAMPLE.replace("  \"ui.menu\",\n", "");
    assert_eq!(
        parse(&no_menu),
        Err(ManifestError::Needs("actions", Permission::UiMenu))
    );
}

#[test]
fn every_interface_has_a_permission() {
    let wit = Path::new(env!("CARGO_MANIFEST_DIR")).join("wit");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(wit).expect("wit/") {
        let text = std::fs::read_to_string(entry.expect("entry").path()).expect("read");
        for line in text.lines() {
            if let Some(rest) = line.trim_start().strip_prefix("interface ") {
                let name = rest.trim_end_matches(" {").trim().trim_start_matches('%');
                found.push(name.to_owned());
            }
        }
    }
    found.sort();
    let mut listed: Vec<String> = IMPORTS
        .iter()
        .map(|(n, _)| (*n).to_owned())
        .chain(HOOKS.iter().map(|h| (*h).to_owned()))
        .collect();
    listed.sort();
    assert_eq!(found, listed, "every WIT interface is an import row or a hook");
    assert!(found.iter().any(|n| n == "net"), "net is offered (M25)");

    for p in Permission::ALL {
        assert_eq!(p.as_str().parse::<Permission>(), Ok(p));
    }
    assert_eq!("net".parse::<Permission>(), Ok(Permission::Net));
    assert!("net.post".parse::<Permission>().is_err());
    // Every permission but ui.menu (drawn by the host), decode and sites.read (each gates a hook) opens at least one
    // interface.
    let opens = |p: &Permission| !matches!(p, Permission::UiMenu | Permission::Decode | Permission::SitesRead);
    for p in Permission::ALL.into_iter().filter(opens) {
        assert!(IMPORTS.iter().any(|&(_, n)| n == Need::Permission(p)), "{p}");
    }
}

#[test]
fn undeclared_interface_refused() {
    let m = parse("id = \"p\"\nname = \"P\"\nversion = \"1\"\npermissions = [\"library.read\"]\n").expect("manifest");
    let types = qualified("types");
    let library = qualified("library");
    assert_eq!(m.imports_allowed(&[&types, &library]), Ok(()));

    let pictures = qualified("pictures");
    assert_eq!(
        m.imports_allowed(&[&library, &pictures]),
        Err(Undeclared::NotDeclared {
            interface: pictures.clone(),
            permission: Permission::PicturesRead
        })
    );
    assert!(matches!(
        m.imports_allowed(&["wasi:filesystem/types@0.2.0"]),
        Err(Undeclared::NotOffered(_))
    ));
    assert!(matches!(
        m.imports_allowed(&["mezzotint:plugin/library@9.0.0"]),
        Err(Undeclared::Newer(_))
    ));
    assert_eq!(
        permission::need_of(&qualified("picture-action")),
        None,
        "hooks are exports"
    );
}

#[test]
fn net_hosts_need_net() {
    // M25: net is offered, only declared and with hosts; an import of it without the permission is refused
    let without = SAMPLE.replace("  \"net\",\n", "");
    assert_ne!(without, SAMPLE);
    assert!(matches!(
        parse(&without),
        Err(ManifestError::Needs("net-hosts", Permission::Net))
    ));
    let bare = without.replace("net-hosts = [\"example.org\"]\n", "");
    let m = parse(&bare).expect("no net, no hosts");
    assert!(matches!(
        m.imports_allowed(&[&qualified("net")]),
        Err(Undeclared::NotDeclared { .. })
    ));
    let m = parse(SAMPLE).expect("sample");
    assert_eq!(m.imports_allowed(&[&qualified("net")]), Ok(()));
}

/// A decoder entry (M25): needs `decode`, claims by three- or four-letter extensions or by magic within the first 64
/// bytes, within the counts.
#[test]
fn manifest_decoders_checked() {
    let with = |perms: &str, decoders: &str| {
        parse(&format!(
            "id = \"d\"\nname = \"D\"\nversion = \"1\"\npermissions = [{perms}]\ndecoders = [{decoders}]\n"
        ))
    };
    let ok = r#"{ id = "toy", name = "Toy", extensions = ["toy"], magic = [{ offset = 4, hex = "544f5921" }] }"#;
    let m = with("\"decode\"", ok).expect("a decoder");
    assert_eq!(m.decoders[0].magic[0].bytes(), Some(b"TOY!".to_vec()));
    assert_eq!(with("", ok), Err(ManifestError::Needs("decoders", Permission::Decode)));
    for bad in [
        r#"{ id = "a", name = "A" }"#,
        r#"{ id = "a", name = "A", extensions = ["cr2"] }"#,
        r#"{ id = "a", name = "A", extensions = ["TOY"] }"#,
        r#"{ id = "a", name = "A", extensions = [".toy"] }"#,
        r#"{ id = "a", name = "A", magic = [{ offset = 0, hex = "abc" }] }"#,
        r#"{ id = "a", name = "A", magic = [{ offset = 60, hex = "0102030405" }] }"#,
        r#"{ id = "a", name = "A", magic = [{ offset = 0, hex = "000102030405060708090a0b0c0d0e0f10" }] }"#,
    ] {
        assert_eq!(with("\"decode\"", bad), Err(ManifestError::BadClaim), "{bad}");
    }
    let nine = (0..9)
        .map(|i| format!(r#"{{ id = "d{i}", name = "D", extensions = ["toy"] }}"#))
        .collect::<Vec<_>>()
        .join(", ");
    assert_eq!(with("\"decode\"", &nine), Err(ManifestError::TooMany("decoders")));
}
