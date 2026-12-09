//! Picture metadata (ADR 0024): EXIF and generation data read from bytes in memory, bounded, never panicking, and
//! never shown through `Debug`.
#![allow(clippy::unwrap_used)]

use std::io::Cursor;
use std::time::Instant;

use proptest::prelude::*;
use stillroom_core::meta_read::{
    self, CUT_MARK, MAX_CHUNKS, MAX_OTHER, MAX_OTHER_CHARS, MAX_TEXT, Tool, parse_a1111, parse_comfy_prompt,
    parse_invoke, parse_novelai,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/pictures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap()
}

/// A 2x2 PNG with these text chunks (`t` tEXt, `z` zTXt, `i` iTXt) before its pixels.
fn png_with(chunks: &[(char, &str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(Cursor::new(&mut out), 2, 2);
    enc.set_color(png::ColorType::Rgb);
    for (kind, k, v) in chunks {
        let (k, v) = ((*k).to_owned(), (*v).to_owned());
        match kind {
            't' => enc.add_text_chunk(k, v),
            'z' => enc.add_ztxt_chunk(k, v),
            _ => enc.add_itxt_chunk(k, v),
        }
        .unwrap();
    }
    let mut w = enc.write_header().unwrap();
    w.write_image_data(&[0; 12]).unwrap();
    w.finish().unwrap();
    out
}

#[test]
fn exif_camera_lens_exposure() {
    let m = meta_read::read(&fixture("exif.jpg"));
    assert_eq!(m.camera.as_deref(), Some("Canon EOS R5"));
    assert_eq!(m.lens.as_deref(), Some("RF24-70mm F2.8 L IS USM"));
    assert_eq!(m.exposure.time.as_deref(), Some("1/250 s"));
    assert_eq!(m.exposure.aperture.as_deref(), Some("f/2.8"));
    assert_eq!(m.exposure.iso, Some(400));
    assert_eq!(m.exposure.focal.as_deref(), Some("35 mm (52 mm)"));
    assert_eq!(m.exposure.flash, Some(true));
    assert_eq!(m.taken.as_deref(), Some("2024-05-01 12:34:56 +02:00"));
    assert_eq!(m.software.as_deref(), Some("Test Software 1.0"));
    assert_eq!(m.orientation, Some("Turned 90° right"));
    assert!(m.location.is_none());
    assert!(!m.stripped_hint);
}

#[test]
fn make_dropped_when_model_has_it() {
    // the fixture's Make is "Canon" and its Model "Canon EOS R5": not "Canon Canon EOS R5"
    let m = meta_read::read(&fixture("exif.jpg"));
    assert!(!m.camera.unwrap().starts_with("Canon Canon"));
}

#[test]
fn a1111_parameters_split() {
    let g = parse_a1111(
        "a cat, (fluffy:1.2)\nsecond line\nNegative prompt: dog, \nblurry\n\
         Steps: 30, Sampler: Euler a, CFG scale: 7.5, Seed: 99, Size: 512x768, Model hash: ff, Model: m1, \
         Lora hashes: \"a: 1, b: 2\", Version: v1",
    );
    assert_eq!(g.tool, Tool::A1111);
    assert_eq!(g.prompt.as_deref(), Some("a cat, (fluffy:1.2)\nsecond line"));
    assert_eq!(g.negative.as_deref(), Some("dog, \nblurry"));
    assert_eq!(g.steps.as_deref(), Some("30"));
    assert_eq!(g.sampler.as_deref(), Some("Euler a"));
    assert_eq!(g.cfg.as_deref(), Some("7.5"));
    assert_eq!(g.seed.as_deref(), Some("99"));
    assert_eq!(g.model.as_deref(), Some("m1"));
    let extra: Vec<(&str, &str)> = g.extra.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        extra,
        [
            ("Size", "512x768"),
            ("Model hash", "ff"),
            ("Lora hashes", "a: 1, b: 2"),
            ("Version", "v1")
        ]
    );

    // no negative prompt, no parameters line
    let g = parse_a1111("just a prompt\nSteps: 10, Seed: 1");
    assert_eq!(g.prompt.as_deref(), Some("just a prompt"));
    assert_eq!(g.negative, None);
    assert_eq!(g.steps.as_deref(), Some("10"));
    let g = parse_a1111("only words");
    assert_eq!(g.prompt.as_deref(), Some("only words"));
    assert_eq!(g.steps, None);

    // the extra pairs are capped
    let line: Vec<String> = (0..100).map(|i| format!("K{i}: {i}")).collect();
    let g = parse_a1111(&format!("p\nSteps: 1, {}", line.join(", ")));
    assert_eq!(g.extra.len(), meta_read::MAX_EXTRA);

    // the PNG fixture
    let m = meta_read::read(&fixture("a1111.png"));
    let g = m.generation.unwrap();
    assert_eq!(g.tool, Tool::A1111);
    assert_eq!(g.seed.as_deref(), Some("1234567890"));
    assert_eq!(g.negative.as_deref(), Some("blurry, lowres"));
    assert!(m.other_text.is_empty(), "parameters isn't listed again as other text");
}

#[test]
fn a1111_in_jpeg_user_comment() {
    let m = meta_read::read(&fixture("a1111.jpg"));
    let g = m.generation.expect("generation data from UserComment");
    assert_eq!(g.tool, Tool::A1111);
    assert_eq!(
        g.prompt.as_deref(),
        Some("a lighthouse on a cliff, (sunset:1.2), oil painting")
    );
    assert_eq!(g.model.as_deref(), Some("dreamy_v1"));
    assert_eq!(g.steps.as_deref(), Some("20"));
}

#[test]
fn comfy_follows_sampler_links() {
    let m = meta_read::read(&fixture("comfy.png"));
    let g = m.generation.unwrap();
    assert_eq!(g.tool, Tool::ComfyUi);
    assert_eq!(g.prompt.as_deref(), Some("a red fox in snow"));
    assert_eq!(g.negative.as_deref(), Some("watermark, text"));
    assert!(g.unlabelled.is_empty(), "both prompts were labelled");
    assert_eq!(g.seed.as_deref(), Some("42"));
    assert_eq!(g.steps.as_deref(), Some("25"));
    assert_eq!(g.cfg.as_deref(), Some("6.5"));
    assert_eq!(g.sampler.as_deref(), Some("euler"));
    assert_eq!(g.model.as_deref(), Some("dreamy_v1.safetensors"));
    assert!(g.workflow_present);
    assert!(m.other_text.is_empty(), "prompt and workflow aren't listed again");
}

#[test]
fn comfy_unlinked_lists_all() {
    // the sampler's positive goes through a node that isn't a text encoder: both prompts unlabelled
    let g = parse_comfy_prompt(
        r#"{"1": {"class_type": "KSamplerAdvanced", "inputs": {"noise_seed": 7, "positive": ["9", 0], "negative": "x"}},
            "2": {"class_type": "CLIPTextEncode", "inputs": {"text": "one"}},
            "3": {"class_type": "CLIPTextEncode", "inputs": {"text": "two"}},
            "9": {"class_type": "ConditioningCombine", "inputs": {}}}"#,
    )
    .unwrap();
    assert_eq!(g.prompt, None);
    assert_eq!(g.negative, None);
    assert_eq!(g.unlabelled, ["one", "two"]);
    assert_eq!(g.seed.as_deref(), Some("7"));
    // not a graph at all
    assert!(parse_comfy_prompt("[1, 2]").is_none());
    assert!(parse_comfy_prompt("not json").is_none());
}

#[test]
fn comfy_workflow_only_noted() {
    let m = meta_read::read(&png_with(&[(
        't',
        "workflow",
        r#"{"nodes": [{"type": "CLIPTextEncode"}]}"#,
    )]));
    let g = m.generation.unwrap();
    assert_eq!(g.tool, Tool::ComfyUi);
    assert!(g.workflow_present);
    assert_eq!(g.prompt, None);
    assert!(g.unlabelled.is_empty(), "the workflow graph is never parsed");
}

#[test]
fn novelai_comment() {
    let comment = r#"{"prompt": "p from comment", "steps": 28, "scale": 5.0, "seed": 31337, "sampler": "k_euler", "uc": "lowres"}"#;
    let g = parse_novelai(Some("a castle"), comment).unwrap();
    assert_eq!(g.tool, Tool::NovelAi);
    assert_eq!(g.prompt.as_deref(), Some("a castle"));
    assert_eq!(g.negative.as_deref(), Some("lowres"));
    assert_eq!(g.seed.as_deref(), Some("31337"));
    assert_eq!(g.cfg.as_deref(), Some("5.0"));
    assert_eq!(
        parse_novelai(None, comment).unwrap().prompt.as_deref(),
        Some("p from comment")
    );
    // an ordinary comment isn't NovelAI's
    assert!(parse_novelai(None, "hello").is_none());
    assert!(parse_novelai(None, r#"{"note": 1}"#).is_none());

    let m = meta_read::read(&png_with(&[
        ('t', "Description", "a castle"),
        ('t', "Comment", comment),
    ]));
    assert_eq!(m.generation.unwrap().tool, Tool::NovelAi);
}

#[test]
fn invoke_metadata() {
    let g = parse_invoke(
        r#"{"positive_prompt": "a boat", "negative_prompt": "fog", "seed": 5, "steps": 30, "cfg_scale": 7,
            "scheduler": "euler", "model": {"name": "sdxl-base", "hash": "x"}}"#,
    )
    .unwrap();
    assert_eq!(g.tool, Tool::InvokeAi);
    assert_eq!(g.prompt.as_deref(), Some("a boat"));
    assert_eq!(g.negative.as_deref(), Some("fog"));
    assert_eq!(g.model.as_deref(), Some("sdxl-base"));
    assert_eq!(g.seed.as_deref(), Some("5"));
    let m = meta_read::read(&png_with(&[('i', "invokeai_metadata", r#"{"positive_prompt": "x"}"#)]));
    assert_eq!(m.generation.unwrap().tool, Tool::InvokeAi);
}

#[test]
fn other_text_capped() {
    let long = "y".repeat(MAX_OTHER_CHARS + 500);
    let chunks: Vec<(char, String, String)> = (0..12)
        .map(|i| {
            (
                't',
                format!("Key{i}"),
                if i == 0 { long.clone() } else { format!("v{i}") },
            )
        })
        .collect();
    let refs: Vec<(char, &str, &str)> = chunks.iter().map(|(c, k, v)| (*c, k.as_str(), v.as_str())).collect();
    let m = meta_read::read(&png_with(&refs));
    assert!(m.generation.is_none());
    assert_eq!(m.other_text.len(), MAX_OTHER);
    assert_eq!(m.other_text[0].0, "Key0");
    assert_eq!(m.other_text[0].1.chars().count(), MAX_OTHER_CHARS + CUT_MARK.len());
    assert!(m.other_text[0].1.ends_with(CUT_MARK));
    assert_eq!(m.other_text[1], ("Key1".to_owned(), "v1".to_owned()));
}

#[test]
fn ztxt_bomb_cut() {
    // 50 MiB of one letter deflates to a few tens of KiB: inflating stops at the cap
    let bomb = "a".repeat(50 << 20);
    let png = png_with(&[('z', "parameters", &bomb)]);
    assert!(png.len() < 256 << 10, "the chunk itself is small: {}", png.len());
    let start = Instant::now();
    let m = meta_read::read(&png);
    assert!(start.elapsed().as_secs() < 5);
    let g = m.generation.unwrap();
    let text = g.prompt.unwrap_or_default();
    assert!(text.len() <= MAX_TEXT, "{}", text.len());
    assert!(text.ends_with(CUT_MARK.trim_start()), "marked as cut");

    // a plain tEXt over the cap is cut on a character boundary and marked
    let big = "é".repeat(MAX_TEXT);
    let m = meta_read::read(&png_with(&[('t', "Something", &big)]));
    // tEXt is Latin-1: "é" is one byte there and two in UTF-8
    let (_, v) = &m.other_text[0];
    assert!(v.ends_with(CUT_MARK));
}

#[test]
fn deep_json_refused() {
    let deep = format!("{}{}", "[".repeat(65), "]".repeat(65));
    assert!(parse_comfy_prompt(&format!(r#"{{"1": {deep}}}"#)).is_none());
    assert!(parse_invoke(&deep).is_none());
    assert!(parse_novelai(None, &format!(r#"{{"steps": {deep}}}"#)).is_none());
    // brackets inside a string don't count
    let quoted = format!(r#"{{"positive_prompt": "{}"}}"#, "[".repeat(200));
    assert!(parse_invoke(&quoted).is_some());
    // a graph past the node cap isn't read
    let nodes: Vec<String> = (0..=meta_read::MAX_NODES).map(|i| format!(r#""{i}": {{}}"#)).collect();
    assert!(parse_comfy_prompt(&format!("{{{}}}", nodes.join(","))).is_none());
}

#[test]
fn too_many_chunks() {
    let chunks: Vec<(char, String, String)> = (0..10_000).map(|i| ('t', format!("K{i}"), "v".to_owned())).collect();
    let refs: Vec<(char, &str, &str)> = chunks.iter().map(|(c, k, v)| (*c, k.as_str(), v.as_str())).collect();
    let png = png_with(&refs);
    let start = Instant::now();
    let m = meta_read::read(&png);
    assert!(start.elapsed().as_secs() < 5);
    assert_eq!(m.other_text.len(), MAX_OTHER);
    const { assert!(MAX_CHUNKS < 10_000) };
    // generation data past the first MAX_CHUNKS chunks isn't looked for
    let mut chunks = chunks;
    chunks.push(('t', "parameters".to_owned(), "late\nSteps: 1".to_owned()));
    let refs: Vec<(char, &str, &str)> = chunks.iter().map(|(c, k, v)| (*c, k.as_str(), v.as_str())).collect();
    assert!(meta_read::read(&png_with(&refs)).generation.is_none());
}

#[test]
fn gps_kept_apart() {
    let m = meta_read::read(&fixture("gps.jpg"));
    let loc = m.location.unwrap();
    assert!((loc.latitude - 48.858_222).abs() < 1e-4, "{}", loc.latitude);
    assert!(
        (loc.longitude + 2.2945).abs() < 1e-4,
        "west is negative: {}",
        loc.longitude
    );
    assert!((loc.altitude.unwrap() - 35.5).abs() < 1e-6);
    // nothing else carries it
    assert!(m.camera.is_none() && m.taken.is_none() && m.software.is_none() && m.other_text.is_empty());
    // and the camera fixture has none
    assert!(meta_read::read(&fixture("exif.jpg")).location.is_none());
}

#[test]
fn meta_debug_has_no_values() {
    for name in ["exif.jpg", "gps.jpg", "a1111.png", "a1111.jpg", "comfy.png"] {
        let m = meta_read::read(&fixture(name));
        let debug = format!("{m:?} {:?} {:?} {:?}", m.exposure, m.location, m.generation);
        for value in [
            "Canon",
            "EOS",
            "250",
            "2.8",
            "2024",
            "48",
            "lighthouse",
            "fox",
            "42",
            "dreamy",
            "Test Software",
        ] {
            assert!(!debug.contains(value), "{name}: {value} in {debug}");
        }
    }
    assert_eq!(
        format!("{:?}", meta_read::read(&fixture("gps.jpg"))),
        r#"{"location", "stripped_hint"}"#
    );
}

#[test]
fn jpeg_without_exif_sets_hint() {
    let mut jpeg = Vec::new();
    image::DynamicImage::new_rgb8(4, 4)
        .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .unwrap();
    let m = meta_read::read(&jpeg);
    assert!(m.stripped_hint);
    // GPS alone isn't camera data: the hint still shows
    assert!(meta_read::read(&fixture("gps.jpg")).stripped_hint);
    // a PNG never does
    assert!(!meta_read::read(&fixture("a1111.png")).stripped_hint);
    assert!(!meta_read::read(&fixture("exif.jpg")).stripped_hint);
}

#[test]
fn over_the_size_cap_not_read() {
    let mut big = fixture("exif.jpg");
    big.resize(stillroom_core::import::MAX_PICTURE_BYTES + 1, 0);
    assert_eq!(meta_read::read(&big), meta_read::PictureMeta::default());
}

fn fixtures() -> Vec<Vec<u8>> {
    ["exif.jpg", "gps.jpg", "a1111.png", "a1111.jpg", "comfy.png"]
        .iter()
        .map(|n| fixture(n))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn meta_never_panics(
        which in 0usize..5,
        flips in proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..16),
        cut in any::<prop::sample::Index>(),
        random in proptest::collection::vec(any::<u8>(), 0..512),
    ) {
        let mut bytes = fixtures().swap_remove(which);
        for (at, b) in flips {
            let i = at.index(bytes.len());
            bytes[i] = b;
        }
        let keep = cut.index(bytes.len() + 1);
        let _ = meta_read::read(&bytes[..keep]);
        let _ = meta_read::read(&bytes);
        let _ = meta_read::read(&random);
        let text = String::from_utf8_lossy(&random);
        let _ = parse_a1111(&text);
        let _ = parse_comfy_prompt(&text);
        let _ = parse_invoke(&text);
        let _ = parse_novelai(Some(&text), &text);
    }
}

/// Only `meta_read.rs` names the EXIF crate (`exif::`), so its reads stay behind the bounds and the names-only
/// `Debug` there.
#[test]
fn only_meta_read_names_exif() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let mut stack = vec![std::path::PathBuf::from(root)];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs")
                && path.components().any(|c| c.as_os_str() == "src")
                && !path.ends_with("stillroom-core/src/meta_read.rs")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(
                    !text.contains("exif::") && !text.contains("use exif"),
                    "{}",
                    path.display()
                );
            }
        }
    }
}
