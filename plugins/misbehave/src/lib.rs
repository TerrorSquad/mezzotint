//! The sandbox's bad citizens (ADR 0023), one picture action each: `spin` never returns, `grow` allocates until
//! memory runs out, `recurse` overflows the wasm stack, `stash` counts its calls in a static (a fresh instance per
//! call answers "call 1" every time), `write-ungranted` tags a picture and reports what the host said. Built with
//! the `wasi` feature (the misbehave-wasi fixture) it also imports a stand-in `wasi:filesystem`, used by `wasi`.
//! Its decoders (M25) lie: `lie` says 4x4 and hands 15 bytes, `big` says 32768x16385 (2 GiB of RGBA, within the
//! pixel cap), `gig` says 40000x40000 (over the pixel cap), `slo` never returns and `trp` traps.
//! Its site hook (ADR 0025) reads `/bad/<how>`: `off-site` asks for another site's page, `loop` asks for the same
//! page forever, `thumb` gives thumbnails as full sizes, `many` gives 20 000 pictures and `spin` never returns.
//! Built by `tools/plugin-fixture.sh`.

use std::hint::black_box;
use std::sync::atomic::{AtomicU32, Ordering};

use exports::mezzotint::plugin::picture_action::{self, Target};
use exports::mezzotint::plugin::decoder::{self, Image};
use exports::mezzotint::plugin::site::{self, GalleryAnswer, Page, PageRequest, PictureRef, SiteAnswer};
use exports::mezzotint::plugin::{exporter, importer};
use mezzotint::plugin::types::Gallery;
use mezzotint::plugin::write;

#[cfg(not(feature = "wasi"))]
wit_bindgen::generate!({
    path: "../../crates/mezzotint-plugins/wit",
    world: "plugin-decoder",
});

#[cfg(feature = "wasi")]
wit_bindgen::generate!({
    path: ["../../crates/mezzotint-plugins/wit", "wit/wasi-filesystem", "wit/misbehave"],
    world: "mezzotint:misbehave/misbehave-wasi",
    generate_all,
});

struct Misbehave;

static CALLS: AtomicU32 = AtomicU32::new(0);

impl picture_action::Guest for Misbehave {
    fn run(action: String, target: Target) -> Result<(), String> {
        let first = match target {
            Target::Pictures(p) => p.first().copied(),
            Target::Galleries(g) => g.first().copied(),
        };
        match action.as_str() {
            "spin" => loop {
                black_box(first);
            },
            "grow" => {
                let mut held: Vec<Vec<u8>> = Vec::new();
                loop {
                    held.push(vec![1; 16 << 20]);
                    black_box(&held);
                }
            }
            "recurse" => Err(format!("depth {}", depth(black_box(u64::MAX)))),
            "stash" => Err(format!("call {}", CALLS.fetch_add(1, Ordering::Relaxed) + 1)),
            "write-ungranted" => {
                let picture = first.ok_or("no picture")?;
                write::set_picture_tags(picture, &["misbehaved".to_owned()]).map_err(|e| format!("{e:?}"))
            }
            #[cfg(feature = "wasi")]
            "wasi" => Err(format!("{:?}", wasi::filesystem::preopens::get_directories())),
            _ => Err(format!("no action {action}")),
        }
    }
}

/// Not a tail call (the result is combined after the return), so every level keeps a wasm frame.
#[inline(never)]
fn depth(n: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    depth(n - 1).wrapping_mul(31) ^ n
}

impl importer::Guest for Misbehave {
    fn run(importer: String) -> Result<Vec<importer::NewGallery>, String> {
        Err(format!("no importer {importer}"))
    }
}

impl exporter::Guest for Misbehave {
    fn run(exporter: String, _galleries: Vec<Gallery>) -> Result<(), String> {
        Err(format!("no exporter {exporter}"))
    }
}

impl decoder::Guest for Misbehave {
    fn probe(_format: String, _head: Vec<u8>) -> bool {
        true
    }

    fn decode(format: String, bytes: Vec<u8>, _max_side: Option<u32>) -> Result<Image, String> {
        let says = |width, height, len| Image {
            width,
            height,
            rgba: vec![7; len],
        };
        match format.as_str() {
            "lie" => Ok(says(4, 4, 15)),
            "big" => Ok(says(32_768, 16_385, 16)),
            "gig" => Ok(says(40_000, 40_000, 16)),
            "slo" => loop {
                black_box(&bytes);
            },
            "trp" => std::process::abort(),
            _ => Err(format!("no decoder {format}")),
        }
    }
}

impl site::Guest for Misbehave {
    fn read(_site: String, address: String, pages: Vec<Page>) -> Result<SiteAnswer, String> {
        let how = address.rsplit('/').next().unwrap_or_default().to_owned();
        let origin = address.split('/').take(3).collect::<Vec<_>>().join("/");
        let ask = |url: String| Ok(SiteAnswer::Fetch(vec![PageRequest { url, json: false }]));
        let gallery = |pictures: Vec<PictureRef>| {
            Ok(SiteAnswer::Gallery(GalleryAnswer {
                title: Some(how.clone()),
                tags: Vec::new(),
                pictures,
                next: None,
            }))
        };
        match how.as_str() {
            "off-site" if pages.is_empty() => ask("https://elsewhere.example.net/page".into()),
            "off-site" => Err(format!("{:?}", pages[0].got.as_ref().err())),
            "loop" => ask(address.clone()),
            "thumb" => gallery(
                (0..3)
                    .map(|i| PictureRef {
                        full: format!("{origin}/thumbs/album3-{i}.jpg"),
                        thumb: Some(format!("{origin}/thumbs/album3-{i}.jpg")),
                        name: None,
                    })
                    .collect(),
            ),
            "many" => gallery(
                (0..20_000)
                    .map(|i| PictureRef {
                        full: format!("{origin}/p/many-{i}-800-0.jpeg"),
                        thumb: None,
                        name: None,
                    })
                    .collect(),
            ),
            "spin" => loop {
                black_box(&pages);
            },
            _ => Err(format!("no way {how}")),
        }
    }
}

export!(Misbehave);
