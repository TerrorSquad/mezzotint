//! Decoder plugins through the sandbox (M25, ADR 0025 decision 3): the sample's toy PPM decoder end to end (route,
//! probe, decode, the caps, a thumbnail), misbehave's lying decoders held to the caps, a trap and a deadline as
//! errors (never a panic), refusals while covered, without `decode` or once the host is gone, and the first-party
//! PSD example. Core's routing and caps alone are in mezzotint-core's `tests/decoders.rs`.
#![allow(clippy::unwrap_used, clippy::case_sensitive_file_extension_comparisons)]

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use mezzotint_core::decoders::{DecodeError, Decoders, Route};
use mezzotint_core::import::{Mode, plan_import_claiming};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::thumbs::{Size, thumb_path};
use mezzotint_core::verify::Progress;
use mezzotint_plugins::Permission;
use mezzotint_plugins::decoder_hook::PluginDecoders;
use mezzotint_plugins::grants;
use mezzotint_plugins::host::PluginHost;
use mezzotint_plugins::runtime::Limits;

struct Lib {
    d: tempfile::TempDir,
    open: Arc<OpenLibrary>,
    host: Arc<PluginHost>,
}

fn library() -> Lib {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let open = Arc::new(OpenLibrary::open(data, &|_| None, None).unwrap());
    let host = Arc::new(PluginHost::new(Arc::clone(&open)).unwrap());
    Lib { d, open, host }
}

fn plugin_file(rel: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap()
}

fn install(l: &Lib, bytes: Vec<u8>, granted: &[Permission]) {
    let granted: BTreeSet<Permission> = granted.iter().copied().collect();
    grants::install(l.host.runtime(), bytes)
        .unwrap()
        .commit(&l.open, &granted, false)
        .unwrap();
}

/// A binary PPM: `w` x `h`, each pixel (x, y, 7).
fn ppm(w: u8, h: u8) -> Vec<u8> {
    let mut out = format!("P6\n# a comment\n{w} {h}\n255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            out.extend_from_slice(&[x, y, 7]);
        }
    }
    out
}

fn route(plugin: &str, decoder: &str) -> Route {
    Route {
        plugin: plugin.into(),
        plugin_name: String::new(),
        decoder: decoder.into(),
    }
}

#[test]
fn ppm_sample_round_trip() {
    let l = library();
    install(&l, plugin_file("tests/fixtures/sample.wasm"), &[Permission::Decode]);
    let decoders = Arc::new(PluginDecoders::new(&l.host).unwrap());
    let bytes = ppm(5, 3);
    let r = decoders
        .route("abcdef012345.ppm", &bytes)
        .expect("routed to the sample");
    assert_eq!(
        (r.plugin.as_str(), r.plugin_name.as_str(), r.decoder.as_str()),
        ("sample", "Sample", "ppm")
    );
    // by its magic under any name
    assert_eq!(decoders.route("abcdef012345.bin", &bytes), Some(r.clone()));
    let img = decoders.decode(&r, &bytes, None).unwrap();
    assert_eq!(img.dimensions(), (5, 3));
    assert_eq!(img.get_pixel(4, 2).0, [4, 2, 7, 255]);
    // a probe declines what isn't its variant
    assert_eq!(
        decoders.decode(&r, b"P3 1 1 255 0 0 0", None),
        Err(DecodeError::Declined)
    );

    // the same through the library: import, then a thumbnail
    l.open.set_decoders(Some(decoders.clone()));
    let src = l.d.path().join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("small.ppm"), &bytes).unwrap();
    let plan = plan_import_claiming(&src, &decoders.extensions()).unwrap();
    let report = l.open.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    assert_eq!(report.imported, 1, "{report:?}");
    let gallery = &report.made[0];
    let file = std::fs::read_dir(l.open.paths().images_dir.join(gallery))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .find(|n| n.ends_with(".ppm"))
        .unwrap();
    let webp = l.open.thumbnail(gallery, &file, Size::Normal).unwrap();
    assert_eq!(image::load_from_memory(&webp).unwrap().width(), 5);
}

#[test]
fn decoder_needs_its_grant() {
    let l = library();
    install(&l, plugin_file("tests/fixtures/sample.wasm"), &[]);
    let decoders = PluginDecoders::new(&l.host).unwrap();
    assert!(
        decoders.route("abcdef012345.ppm", &ppm(1, 1)).is_none(),
        "not granted: not routed"
    );
    // asked directly anyway: refused, never run
    assert!(matches!(
        decoders.decode(&route("sample", "ppm"), &ppm(1, 1), None),
        Err(DecodeError::Refused(_))
    ));
}

#[test]
fn misbehaving_decoders_held_to_the_caps() {
    let l = library();
    install(&l, plugin_file("tests/fixtures/misbehave.wasm"), &[Permission::Decode]);
    let decoders = PluginDecoders::new(&l.host).unwrap();
    let ask = |d: &str| decoders.decode(&route("misbehave", d), b"anything", Some(960));
    assert_eq!(
        ask("lie"),
        Err(DecodeError::SizeMismatch),
        "decoded_size_mismatch_refused"
    );
    assert_eq!(ask("big"), Err(DecodeError::TooLarge), "decoded_over_max_alloc_refused");
    assert_eq!(
        ask("gig"),
        Err(DecodeError::TooManyPixels),
        "decoded_over_max_pixels_refused"
    );
}

#[test]
fn decoder_trap_is_error_not_panic() {
    let l = library();
    install(&l, plugin_file("tests/fixtures/misbehave.wasm"), &[Permission::Decode]);
    let short = Limits {
        deadline: Duration::from_millis(300),
        ..Limits::for_hook(mezzotint_plugins::runtime::Hook::Decoder)
    };
    let decoders = PluginDecoders::new(&l.host).unwrap().with_limits(short);
    assert!(matches!(
        decoders.decode(&route("misbehave", "trp"), b"x", None),
        Err(DecodeError::Failed(_))
    ));
    assert!(matches!(
        decoders.decode(&route("misbehave", "slo"), b"x", None),
        Err(DecodeError::Failed(_))
    ));
    // and the thumbnailer: an error, no thumbnail, no panic
    l.open.set_decoders(Some(Arc::new(decoders)));
    let g = l.open.paths().images_dir.join("g");
    std::fs::create_dir_all(&g).unwrap();
    std::fs::write(g.join("abcdef012345.trp"), b"x").unwrap();
    assert!(l.open.thumbnail("g", "abcdef012345.trp", Size::Normal).is_err());
    assert!(!thumb_path(l.open.paths(), "g", "abcdef012345.trp", Size::Normal).exists());
}

#[test]
fn decode_refused_while_covered() {
    let l = library();
    install(&l, plugin_file("tests/fixtures/sample.wasm"), &[Permission::Decode]);
    let decoders = Arc::new(PluginDecoders::new(&l.host).unwrap());
    l.open.set_decoders(Some(decoders.clone()));
    let g = l.open.paths().images_dir.join("g");
    std::fs::create_dir_all(&g).unwrap();
    std::fs::write(g.join("abcdef012345.ppm"), ppm(2, 2)).unwrap();

    l.host.refuse(Some("Covered"));
    assert_eq!(
        decoders.decode(&route("sample", "ppm"), &ppm(2, 2), None),
        Err(DecodeError::Refused("Covered".into()))
    );
    assert!(l.open.thumbnail("g", "abcdef012345.ppm", Size::Normal).is_err());
    let thumb = thumb_path(l.open.paths(), "g", "abcdef012345.ppm", Size::Normal);
    assert!(!thumb.exists(), "the thumbnailer skips it, writing nothing");

    l.host.refuse(None);
    l.open.thumbnail("g", "abcdef012345.ppm", Size::Normal).unwrap();
    assert!(thumb.exists());

    // the host let go (a lock): the port holds it only weakly, and refuses
    let Lib { host, .. } = l;
    drop(host);
    assert!(matches!(
        decoders.decode(&route("sample", "ppm"), &ppm(2, 2), None),
        Err(DecodeError::Refused(_))
    ));
}

/// A tiny RGB PSD, raw image data, no layers.
fn tiny_psd(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"8BPS");
    b.extend_from_slice(&1u16.to_be_bytes());
    b.extend_from_slice(&[0; 6]);
    b.extend_from_slice(&3u16.to_be_bytes());
    b.extend_from_slice(&height.to_be_bytes());
    b.extend_from_slice(&width.to_be_bytes());
    b.extend_from_slice(&8u16.to_be_bytes());
    b.extend_from_slice(&3u16.to_be_bytes());
    b.extend_from_slice(&[0; 12]);
    b.extend_from_slice(&0u16.to_be_bytes());
    for c in rgb {
        b.extend(std::iter::repeat_n(c, (width * height) as usize));
    }
    b
}

#[test]
fn psd_example_round_trip() {
    let l = library();
    install(
        &l,
        plugin_file("../../plugins/examples/dist/psd.wasm"),
        &[Permission::Decode],
    );
    let decoders = PluginDecoders::new(&l.host).unwrap();
    let bytes = tiny_psd(6, 4, [200, 100, 50]);
    let r = decoders.route("abcdef012345.psd", &bytes).unwrap();
    let img = decoders.decode(&r, &bytes, Some(960)).unwrap();
    assert_eq!(img.dimensions(), (6, 4));
    assert_eq!(img.get_pixel(5, 3).0, [200, 100, 50, 255]);
    assert!(matches!(
        decoders.decode(&r, b"8BPS\x00\x01 cut short", None),
        Err(DecodeError::Failed(_))
    ));
}
