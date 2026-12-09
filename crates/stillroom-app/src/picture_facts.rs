//! What the details panel says a picture carries (ADR 0024): the date taken, the camera, the exposure, an image
//! generator's prompt and seed, a histogram, the aspect ratio and, only on a click, where it was taken.
//!
//! The values live here and on the viewer only while the panel shows one picture: read from the picture's plain bytes
//! in memory, never written, indexed, logged or put in `Debug` (no type here derives it). The location is shown only
//! after **Show location**, and hidden again by the next picture, the cover, the panic key and a lock.

use std::fmt::Write as _;
use std::sync::Arc;

use gpui_kit::{Bounds, Hsla, IntoElement, RenderImage, Styled as _, Task, canvas, point, px, quad, size};
use stillroom_core::histogram::{BINS, Bins, bins, sqrt_heights};
use stillroom_core::meta_read::{Generation, Location, PictureMeta, Tool};

use crate::look;

/// The panel's facts about one picture: what its bytes said and its histogram, each `None` until read.
pub struct Facts {
    /// The item they are about.
    pub index: usize,
    pub meta: Option<PictureMeta>,
    pub bins: Option<Bins>,
    /// **Show location** was clicked for this picture.
    pub location_shown: bool,
    /// The bytes' read and the histogram's count, under way; dropping them cancels.
    pub read: Option<Task<()>>,
    pub count: Option<Task<()>>,
    /// Suggested tags (Search by look on): what to offer, and the task working it out.
    pub offer: Option<crate::suggest_view::Offer>,
    pub offering: Option<Task<()>>,
}

impl Facts {
    #[must_use]
    pub fn new(index: usize) -> Self {
        Self {
            index,
            meta: None,
            bins: None,
            location_shown: false,
            read: None,
            count: None,
            offer: None,
            offering: None,
        }
    }
}

/// One line of a section: an optional small key ("Lens") and its value. A `code` value is selectable text (a
/// prompt, a seed), never a link.
pub struct Line {
    pub key: Option<&'static str>,
    pub value: String,
    pub code: bool,
}

fn line(key: Option<&'static str>, value: impl Into<String>) -> Line {
    Line {
        key,
        value: value.into(),
        code: false,
    }
}

fn code(key: &'static str, value: impl Into<String>) -> Line {
    Line {
        key: Some(key),
        value: value.into(),
        code: true,
    }
}

/// The note shown for a JPEG with no camera data.
pub const STRIPPED: &str = "No camera data (Stillroom takes it out of downloads and imports)";

/// The text sections a picture's metadata fills, in the panel's order: Taken, Camera, Exposure, Generation and
/// Other text. A section with nothing is left out (the location is the viewer's, behind its button).
#[must_use]
pub fn sections(meta: &PictureMeta) -> Vec<(&'static str, Vec<Line>)> {
    let mut out = Vec::new();
    if let Some(taken) = &meta.taken {
        out.push(("Taken", vec![line(None, taken.clone())]));
    }
    let mut camera = Vec::new();
    if let Some(c) = &meta.camera {
        camera.push(line(None, c.clone()));
    }
    if let Some(l) = &meta.lens {
        camera.push(line(Some("Lens"), l.clone()));
    }
    if let Some(s) = &meta.software {
        camera.push(line(Some("Software"), s.clone()));
    }
    if let Some(o) = meta.orientation {
        camera.push(line(Some("Orientation"), o));
    }
    if camera.is_empty() && meta.stripped_hint {
        camera.push(line(None, STRIPPED));
    }
    if !camera.is_empty() {
        out.push(("Camera", camera));
    }
    let e = &meta.exposure;
    let shot: Vec<String> = [
        e.time.clone(),
        e.aperture.clone(),
        e.iso.map(|iso| format!("ISO {iso}")),
        e.focal.clone(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut exposure = Vec::new();
    if !shot.is_empty() {
        exposure.push(line(None, shot.join("  ·  ")));
    }
    if let Some(fired) = e.flash {
        exposure.push(line(None, if fired { "Flash fired" } else { "No flash" }));
    }
    if !exposure.is_empty() {
        out.push(("Exposure", exposure));
    }
    if let Some(g) = &meta.generation {
        out.push(("Generation", generation(g)));
    }
    if !meta.other_text.is_empty() {
        let other = meta
            .other_text
            .iter()
            .map(|(k, v)| Line {
                key: None,
                value: format!("{k}: {v}"),
                code: true,
            })
            .collect();
        out.push(("Other text", other));
    }
    out
}

fn generation(g: &Generation) -> Vec<Line> {
    let tool = match g.tool {
        Tool::A1111 => "Stable Diffusion web UI",
        Tool::ComfyUi => "ComfyUI",
        Tool::NovelAi => "NovelAI",
        Tool::InvokeAi => "InvokeAI",
    };
    let mut lines = vec![line(None, tool)];
    if let Some(p) = &g.prompt {
        lines.push(code("Prompt", p.clone()));
    }
    if let Some(n) = &g.negative {
        lines.push(code("Negative prompt", n.clone()));
    }
    lines.extend(g.unlabelled.iter().map(|p| code("Prompt", p.clone())));
    if let Some(s) = &g.seed {
        lines.push(code("Seed", s.clone()));
    }
    for (key, value) in [
        ("Steps", &g.steps),
        ("Sampler", &g.sampler),
        ("CFG scale", &g.cfg),
        ("Model", &g.model),
    ] {
        if let Some(v) = value {
            lines.push(line(Some(key), v.clone()));
        }
    }
    lines.extend(g.extra.iter().map(|(k, v)| line(None, format!("{k}: {v}"))));
    if g.workflow_present {
        lines.push(line(None, "ComfyUI workflow present"));
    }
    lines
}

/// The orientation word beside the aspect ratio, by the shape filter's own thresholds.
#[must_use]
pub fn shape_word(shape: stillroom_core::query::Shape) -> &'static str {
    use stillroom_core::query::Shape;
    match shape {
        Shape::Portrait => "portrait",
        Shape::Landscape => "landscape",
        Shape::Square => "square",
        Shape::Panorama => "panorama",
    }
}

/// Where the picture was taken, as plain text: degrees to 5 decimals, then the altitude.
#[must_use]
pub fn location_text(l: &Location) -> String {
    let mut s = format!("{:.5}, {:.5}", l.latitude, l.longitude);
    if let Some(a) = l.altitude {
        let _ = write!(s, "\n{a:.1} m");
    }
    s
}

/// The clipping note under the histogram: a share over 1 % of black or white pixels.
#[must_use]
pub fn clipping(b: &Bins) -> Vec<String> {
    let pct = |share: f32| (share * 100.0).round();
    let mut out = Vec::new();
    if b.clipped_dark > 0.01 {
        out.push(format!("Shadows clipped {} %", pct(b.clipped_dark)));
    }
    if b.clipped_light > 0.01 {
        out.push(format!("Highlights clipped {} %", pct(b.clipped_light)));
    }
    out
}

/// The histogram of a picture the viewer already decoded (GPUI's BGRA frame): no second decode.
#[must_use]
pub fn bins_of(image: &RenderImage) -> Option<Bins> {
    let s = image.size(0);
    let (w, h) = (u32::try_from(s.width.0).ok()?, u32::try_from(s.height.0).ok()?);
    let mut rgba = image.as_bytes(0)?.to_vec();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    image::RgbaImage::from_raw(w, h, rgba).map(|img| bins(&img))
}

/// The histogram drawn: 64 bars per channel on a square-root scale, the colours as translucent fills over the
/// luminance silhouette.
#[must_use]
pub fn histogram(b: &Bins) -> impl IntoElement + use<> {
    let b = Arc::new(b.clone());
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let h = bounds.size.height.as_f32();
            #[allow(clippy::cast_precision_loss)] // 64 bins
            let bar = bounds.size.width.as_f32() / BINS as f32;
            for (counts, colour) in [
                (&b.luma, look::HIST_LUMA),
                (&b.r, look::HIST_RED),
                (&b.g, look::HIST_GREEN),
                (&b.b, look::HIST_BLUE),
            ] {
                paint_bars(window, bounds, bar, &sqrt_heights(counts, h), colour);
            }
        },
    )
    .w_full()
    .h(px(80.))
}

fn paint_bars(window: &mut gpui_kit::Window, bounds: Bounds<gpui_kit::Pixels>, bar: f32, heights: &[f32], c: Hsla) {
    for (i, &height) in heights.iter().enumerate() {
        if height <= 0.0 {
            continue;
        }
        #[allow(clippy::cast_precision_loss)] // at most 64 bins
        let x = bounds.origin.x.as_f32() + i as f32 * bar;
        let y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() - height;
        window.paint_quad(quad(
            Bounds::new(point(px(x), px(y)), size(px(bar), px(height))),
            px(0.),
            c,
            px(0.),
            gpui_kit::transparent_black(),
            gpui_kit::BorderStyle::Solid,
        ));
    }
}
