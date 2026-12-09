//! What a picture says about itself (ADR 0024): EXIF (camera, lens, exposure, the date taken, GPS) and the
//! generation data image generators write into PNG text chunks or EXIF's `UserComment`.
//!
//! Pure: bytes already in memory in, a [`PictureMeta`] out. Nothing here writes, logs or indexes a value, and
//! `PictureMeta`'s `Debug` prints field names only: a prompt or a place is the owner's business. GPS is kept apart in
//! [`PictureMeta::location`], for the window to show only on a click. The only file naming `exif`.

use std::fmt;
use std::io::Cursor;

use exif::{In, Tag, Value};
use serde_json::Value as Json;

use crate::import::MAX_PICTURE_BYTES;

/// The most text chunks read from one PNG; the rest are left alone.
pub const MAX_CHUNKS: usize = 64;
/// The most one text chunk's text may be (after inflating); longer text is cut and marked with [`CUT_MARK`].
pub const MAX_TEXT: usize = 256 << 10;
/// Ends a text that was cut at [`MAX_TEXT`].
pub const CUT_MARK: &str = " [cut]";
/// The most nodes a ComfyUI graph may have to be read.
pub const MAX_NODES: usize = 2_000;
/// The deepest JSON read (counted before parsing).
pub const MAX_DEPTH: usize = 64;
/// The most "other text" chunks shown, and the most characters of each.
pub const MAX_OTHER: usize = 8;
pub const MAX_OTHER_CHARS: usize = 2_000;
/// The most extra `Key: value` pairs kept from an A1111 parameters line.
pub const MAX_EXTRA: usize = 40;
/// The most characters kept of one EXIF text (a camera or lens name).
const MAX_EXIF_TEXT: usize = 200;

/// What one picture says about itself. Every part is optional: a part that won't read is `None`, never an error.
#[derive(Clone, Default, PartialEq)]
pub struct PictureMeta {
    /// Make and Model ("Canon EOS R5"), Make dropped when Model starts with it.
    pub camera: Option<String>,
    /// `LensModel`, else `LensMake`.
    pub lens: Option<String>,
    pub exposure: Exposure,
    /// `DateTimeOriginal` as the picture says it (`2024-05-01 12:34:56`, with `+02:00` when `OffsetTimeOriginal` is
    /// there): never converted through a clock.
    pub taken: Option<String>,
    pub software: Option<String>,
    /// The EXIF orientation in words ("Turned 90° right").
    pub orientation: Option<&'static str>,
    pub generation: Option<Generation>,
    /// Up to [`MAX_OTHER`] other text chunks, each value cut at [`MAX_OTHER_CHARS`].
    pub other_text: Vec<(String, String)>,
    /// GPS, kept apart: shown only on a click, never searchable.
    pub location: Option<Location>,
    /// A JPEG with no camera data: Mezzotint takes it out of downloads and imports, and the panel says so.
    pub stripped_hint: bool,
}

/// How the picture was exposed, each part ready to show.
#[derive(Clone, Default, PartialEq)]
pub struct Exposure {
    /// `1/250 s`, `2 s`.
    pub time: Option<String>,
    /// `f/2.8`.
    pub aperture: Option<String>,
    pub iso: Option<u32>,
    /// `35 mm`, with the 35 mm equivalent in brackets when known: `35 mm (52 mm)`.
    pub focal: Option<String>,
    /// Whether the flash fired.
    pub flash: Option<bool>,
}

impl Exposure {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Where the picture was taken (degrees, metres).
#[derive(Clone, Copy, PartialEq)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: Option<f64>,
}

/// Which generator wrote the generation data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// A1111, Forge, SD.Next: the `parameters` text.
    A1111,
    /// ComfyUI's `prompt` graph.
    ComfyUi,
    NovelAi,
    InvokeAi,
}

/// The prompt, seed and model an image generator wrote into the picture.
#[derive(Clone, PartialEq)]
pub struct Generation {
    pub tool: Tool,
    pub prompt: Option<String>,
    pub negative: Option<String>,
    /// Prompts that couldn't be told positive or negative (a ComfyUI graph whose links don't lead to them).
    pub unlabelled: Vec<String>,
    pub seed: Option<String>,
    pub steps: Option<String>,
    pub sampler: Option<String>,
    pub cfg: Option<String>,
    pub model: Option<String>,
    pub extra: Vec<(String, String)>,
    /// A ComfyUI `workflow` graph is there (never parsed).
    pub workflow_present: bool,
}

impl Generation {
    fn new(tool: Tool) -> Self {
        Self {
            tool,
            prompt: None,
            negative: None,
            unlabelled: Vec::new(),
            seed: None,
            steps: None,
            sampler: None,
            cfg: None,
            model: None,
            extra: Vec::new(),
            workflow_present: false,
        }
    }
}

// Names only: a value (a prompt, a place, a camera's serial-like name) never reaches a log through `{:?}`.
impl fmt::Debug for PictureMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut set = f.debug_set();
        let parts = [
            ("camera", self.camera.is_some()),
            ("lens", self.lens.is_some()),
            ("exposure", !self.exposure.is_empty()),
            ("taken", self.taken.is_some()),
            ("software", self.software.is_some()),
            ("orientation", self.orientation.is_some()),
            ("generation", self.generation.is_some()),
            ("other_text", !self.other_text.is_empty()),
            ("location", self.location.is_some()),
            ("stripped_hint", self.stripped_hint),
        ];
        for (name, _) in parts.iter().filter(|(_, has)| *has) {
            set.entry(name);
        }
        set.finish()
    }
}

impl fmt::Debug for Exposure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Exposure")
    }
}

impl fmt::Debug for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Location")
    }
}

impl fmt::Debug for Generation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Generation({:?})", self.tool)
    }
}

/// Everything the picture's bytes say about it. Never fails and never panics: what won't read is left out.
#[must_use]
pub fn read(bytes: &[u8]) -> PictureMeta {
    let mut meta = PictureMeta::default();
    if bytes.len() > MAX_PICTURE_BYTES {
        return meta;
    }
    let exif = if crate::jxl::is_jxl(bytes) {
        // a plain `Exif` box, found by jxl.rs's box walk
        crate::jxl::exif(bytes).and_then(|raw| exif::Reader::new().read_raw(raw.to_vec()).ok())
    } else {
        exif::Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()
    };
    read_exif_into(&mut meta, exif.as_ref());
    if is_png(bytes) {
        read_png_text(&mut meta, bytes);
    }
    let is_jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    meta.stripped_hint = is_jpeg && meta.camera.is_none() && meta.lens.is_none() && meta.exposure.is_empty();
    meta
}

/// What a raw EXIF block (a TIFF header onwards, as JPEG XL's `Exif` box holds after its offset) says.
#[must_use]
pub fn read_exif_block(raw: &[u8]) -> PictureMeta {
    let mut meta = PictureMeta::default();
    if raw.len() <= MAX_PICTURE_BYTES {
        let exif = exif::Reader::new().read_raw(raw.to_vec()).ok();
        read_exif_into(&mut meta, exif.as_ref());
    }
    meta
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn read_exif_into(meta: &mut PictureMeta, exif: Option<&exif::Exif>) {
    let Some(exif) = exif else { return };
    let get = |tag: Tag| exif.get_field(tag, In::PRIMARY).map(|f| &f.value);
    let text = |tag: Tag| get(tag).and_then(ascii);
    let make = text(Tag::Make);
    meta.camera = match (make, text(Tag::Model)) {
        (Some(make), Some(model)) => {
            if model.to_lowercase().starts_with(&make.to_lowercase()) {
                Some(model)
            } else {
                Some(format!("{make} {model}"))
            }
        }
        (make, model) => model.or(make),
    };
    meta.lens = text(Tag::LensModel).or_else(|| text(Tag::LensMake));
    meta.software = text(Tag::Software);
    meta.taken = text(Tag::DateTimeOriginal).map(|t| {
        let t = date_text(&t);
        match text(Tag::OffsetTimeOriginal) {
            Some(offset) => format!("{t} {offset}"),
            None => t,
        }
    });
    meta.orientation = get(Tag::Orientation)
        .and_then(|v| v.get_uint(0))
        .and_then(orientation_words);
    meta.exposure = Exposure {
        time: get(Tag::ExposureTime).and_then(rational).map(exposure_time),
        aperture: get(Tag::FNumber)
            .and_then(rational)
            .filter(|f| *f > 0.0)
            .map(|f| format!("f/{}", short(f))),
        iso: get(Tag::PhotographicSensitivity)
            .and_then(|v| v.get_uint(0))
            .filter(|i| *i > 0),
        focal: get(Tag::FocalLength).and_then(rational).filter(|f| *f > 0.0).map(|f| {
            match get(Tag::FocalLengthIn35mmFilm)
                .and_then(|v| v.get_uint(0))
                .filter(|e| *e > 0)
            {
                Some(equiv) => format!("{} mm ({equiv} mm)", short(f)),
                None => format!("{} mm", short(f)),
            }
        }),
        flash: get(Tag::Flash).and_then(|v| v.get_uint(0)).map(|f| f & 1 == 1),
    };
    meta.location = location(exif);
    if let Some(Value::Undefined(raw, _)) = get(Tag::UserComment)
        && let Some(comment) = user_comment(raw)
        && comment.contains("Steps: ")
    {
        meta.generation = Some(parse_a1111(&comment));
    }
}

/// An EXIF ASCII value, trimmed, control characters dropped, at most [`MAX_EXIF_TEXT`] characters.
fn ascii(v: &Value) -> Option<String> {
    let Value::Ascii(parts) = v else { return None };
    let raw = parts.first()?;
    let s: String = String::from_utf8_lossy(raw)
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_EXIF_TEXT)
        .collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

fn rational(v: &Value) -> Option<f64> {
    let f = match v {
        Value::Rational(r) => r.first().filter(|r| r.denom != 0)?.to_f64(),
        Value::SRational(r) => r.first().filter(|r| r.denom != 0)?.to_f64(),
        _ => return None,
    };
    f.is_finite().then_some(f)
}

/// One decimal at most, a trailing `.0` dropped: `2.8`, `8`.
fn short(f: f64) -> String {
    let s = format!("{f:.1}");
    s.strip_suffix(".0").map_or(s.clone(), str::to_owned)
}

fn exposure_time(t: f64) -> String {
    if t >= 1.0 || t <= 0.0 {
        format!("{} s", short(t))
    } else {
        format!("1/{} s", (1.0 / t).round())
    }
}

/// `2024:05:01 12:34:56` as `2024-05-01 12:34:56`; anything else as it is.
fn date_text(text: &str) -> String {
    let colons = text.as_bytes().get(4) == Some(&b':') && text.as_bytes().get(7) == Some(&b':');
    match (text.get(..4), text.get(5..7), text.get(8..10), text.get(10..)) {
        (Some(year), Some(month), Some(day), Some(rest)) if colons => format!("{year}-{month}-{day}{rest}"),
        _ => text.to_owned(),
    }
}

fn orientation_words(o: u32) -> Option<&'static str> {
    Some(match o {
        1 => "Upright",
        2 => "Mirrored",
        3 => "Turned 180°",
        4 => "Mirrored and turned 180°",
        5 => "Turned 90° right and mirrored",
        6 => "Turned 90° right",
        7 => "Turned 90° left and mirrored",
        8 => "Turned 90° left",
        _ => return None,
    })
}

fn location(exif: &exif::Exif) -> Option<Location> {
    let get = |tag: Tag| exif.get_field(tag, In::PRIMARY).map(|f| &f.value);
    let degrees = |tag: Tag, reference: Tag, negative: u8| -> Option<f64> {
        let Value::Rational(r) = get(tag)? else { return None };
        if r.len() < 3 || r.iter().take(3).any(|r| r.denom == 0) {
            return None;
        }
        let d = r[0].to_f64() + r[1].to_f64() / 60.0 + r[2].to_f64() / 3600.0;
        let sign = match get(reference) {
            Some(Value::Ascii(a)) if a.first().and_then(|s| s.first()) == Some(&negative) => -1.0,
            _ => 1.0,
        };
        Some(sign * d)
    };
    let latitude = degrees(Tag::GPSLatitude, Tag::GPSLatitudeRef, b'S').filter(|l| l.abs() <= 90.0)?;
    let longitude = degrees(Tag::GPSLongitude, Tag::GPSLongitudeRef, b'W').filter(|l| l.abs() <= 180.0)?;
    let altitude = get(Tag::GPSAltitude).and_then(rational).map(|a| {
        let below = matches!(get(Tag::GPSAltitudeRef), Some(Value::Byte(b)) if b.first() == Some(&1));
        if below { -a } else { a }
    });
    Some(Location {
        latitude,
        longitude,
        altitude,
    })
}

/// EXIF `UserComment`: an 8-byte character code, then the text (A1111 writes its parameters here in JPEG and WebP).
fn user_comment(raw: &[u8]) -> Option<String> {
    if raw.len() < 8 {
        return None;
    }
    let (code, body) = raw.split_at(8);
    let body = &body[..body.len().min(MAX_TEXT * 2)];
    let text = if code == b"UNICODE\0" {
        // UTF-16 with no byte order mark: the side with more zero bytes is the high byte (mostly ASCII text)
        let even = body.iter().step_by(2).filter(|b| **b == 0).count();
        let odd = body.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
        let units = body.as_chunks::<2>().0.iter().map(|c| {
            if even >= odd {
                u16::from_be_bytes(*c)
            } else {
                u16::from_le_bytes(*c)
            }
        });
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    } else {
        String::from_utf8_lossy(body).into_owned()
    };
    let text = text.trim_end_matches('\0').trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// A PNG's text chunks (`tEXt`, `zTXt`, `iTXt`), at most [`MAX_CHUNKS`] of them, each at most [`MAX_TEXT`].
fn png_text(bytes: &[u8]) -> Vec<(String, String)> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let Ok(reader) = decoder.read_info() else {
        return Vec::new();
    };
    let info = reader.info();
    let mut out = Vec::new();
    for chunk in &info.uncompressed_latin1_text {
        out.push((chunk.keyword.clone(), chunk.text.clone()));
    }
    for chunk in &info.compressed_latin1_text {
        if out.len() >= MAX_CHUNKS {
            break;
        }
        let mut chunk = chunk.clone();
        let text = match chunk.decompress_text_with_limit(MAX_TEXT) {
            Ok(()) => chunk.get_text().unwrap_or_default(),
            // inflating past the cap: nothing of it is kept but the mark
            Err(_) => CUT_MARK.trim_start().to_owned(),
        };
        out.push((chunk.keyword, text));
    }
    for chunk in &info.utf8_text {
        if out.len() >= MAX_CHUNKS {
            break;
        }
        let mut chunk = chunk.clone();
        let text = match chunk.decompress_text_with_limit(MAX_TEXT) {
            Ok(()) => chunk.get_text().unwrap_or_default(),
            Err(_) => CUT_MARK.trim_start().to_owned(),
        };
        out.push((chunk.keyword, text));
    }
    out.truncate(MAX_CHUNKS);
    for (_, text) in &mut out {
        cut(text, MAX_TEXT);
    }
    out
}

/// Cuts `text` to at most `max` bytes on a character boundary, marked with [`CUT_MARK`].
fn cut(text: &mut String, max: usize) {
    if text.len() > max {
        let mut end = max.saturating_sub(CUT_MARK.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str(CUT_MARK);
    }
}

fn read_png_text(meta: &mut PictureMeta, bytes: &[u8]) {
    let chunks = png_text(bytes);
    let find = |key: &str| chunks.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    let mut used: Vec<&str> = Vec::new();
    let generation = if let Some(p) = find("parameters") {
        used.push("parameters");
        Some(parse_a1111(p))
    } else if find("prompt").is_some() || find("workflow").is_some() {
        used.extend(["prompt", "workflow"]);
        let mut g = find("prompt")
            .and_then(parse_comfy_prompt)
            .unwrap_or_else(|| Generation::new(Tool::ComfyUi));
        g.workflow_present = find("workflow").is_some();
        Some(g)
    } else if let Some(g) = find("invokeai_metadata").and_then(parse_invoke) {
        used.push("invokeai_metadata");
        Some(g)
    } else if let Some(g) = find("Comment").and_then(|c| parse_novelai(find("Description"), c)) {
        used.extend(["Comment", "Description"]);
        Some(g)
    } else {
        None
    };
    if generation.is_some() {
        meta.generation = generation;
    }
    meta.other_text = chunks
        .iter()
        .filter(|(k, _)| !used.contains(&k.as_str()))
        .take(MAX_OTHER)
        .map(|(k, v)| {
            let v = if v.chars().count() > MAX_OTHER_CHARS {
                let mut s: String = v.chars().take(MAX_OTHER_CHARS).collect();
                s.push_str(CUT_MARK);
                s
            } else {
                v.clone()
            };
            (k.clone(), v)
        })
        .collect();
}

/// A1111's `parameters`: the prompt, `Negative prompt: …`, then a last line of `Key: value` pairs.
#[must_use]
pub fn parse_a1111(text: &str) -> Generation {
    let mut g = Generation::new(Tool::A1111);
    let lines: Vec<&str> = text.lines().collect();
    let (body, params) = match lines.split_last() {
        Some((last, rest)) if last.trim_start().starts_with("Steps: ") => (rest, Some(*last)),
        _ => (&lines[..], None),
    };
    let negative_at = body.iter().position(|l| l.starts_with("Negative prompt:"));
    let (prompt, negative) = match negative_at {
        Some(i) => (&body[..i], Some(&body[i..])),
        None => (body, None),
    };
    g.prompt = non_empty(&prompt.join("\n"));
    if let Some(neg) = negative {
        let mut neg = neg.join("\n");
        neg.drain(.."Negative prompt:".len());
        g.negative = non_empty(&neg);
    }
    for (key, value) in params.map_or_else(Vec::new, pairs) {
        let slot = match key.as_str() {
            "Steps" => &mut g.steps,
            "Sampler" => &mut g.sampler,
            "CFG scale" => &mut g.cfg,
            "Seed" => &mut g.seed,
            "Model" => &mut g.model,
            _ => {
                if g.extra.len() < MAX_EXTRA {
                    g.extra.push((key, value));
                }
                continue;
            }
        };
        *slot = Some(value);
    }
    g
}

/// `Key: value, Key: "a, b", …`: a quoted value is kept whole, commas and all (its quotes dropped).
fn pairs(line: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        let Some(colon) = rest.find(':') else { break };
        let key = rest[..colon].trim().to_owned();
        rest = rest[colon + 1..].trim_start();
        let value;
        if let Some(quoted) = rest.strip_prefix('"') {
            let mut end = None;
            let mut escaped = false;
            for (i, c) in quoted.char_indices() {
                match c {
                    '\\' if !escaped => escaped = true,
                    '"' if !escaped => {
                        end = Some(i);
                        break;
                    }
                    _ => escaped = false,
                }
            }
            let end = end.unwrap_or(quoted.len());
            value = quoted[..end].to_owned();
            rest = quoted.get(end + 1..).unwrap_or("");
            rest = rest.trim_start().strip_prefix(',').unwrap_or(rest);
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            value = rest[..end].trim().to_owned();
            rest = rest.get(end + 1..).unwrap_or("");
        }
        rest = rest.trim_start();
        if !key.is_empty() {
            out.push((key, value));
        }
        if out.len() > MAX_EXTRA + 16 {
            break;
        }
    }
    out
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// Parses JSON only when it nests at most [`MAX_DEPTH`] deep (counted before parsing).
fn json(text: &str) -> Option<Json> {
    let (mut depth, mut max, mut in_string, mut escaped) = (0usize, 0usize, false, false);
    for b in text.bytes() {
        if in_string {
            match b {
                b'\\' if !escaped => escaped = true,
                b'"' if !escaped => in_string = false,
                _ => escaped = false,
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                max = max.max(depth);
                if max > MAX_DEPTH {
                    return None;
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    serde_json::from_str(text).ok()
}

/// A JSON scalar as text: strings as they are, numbers as written.
fn scalar(v: &Json) -> Option<String> {
    match v {
        Json::String(s) => non_empty(s),
        Json::Number(n) => Some(n.to_string()),
        Json::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// ComfyUI's `prompt` (the API graph): the text encoders, the sampler and the checkpoint. Positive and negative
/// come from following the sampler's links; texts no link leads to are listed unlabelled.
#[must_use]
pub fn parse_comfy_prompt(text: &str) -> Option<Generation> {
    let graph = json(text)?;
    let nodes = graph.as_object()?;
    if nodes.len() > MAX_NODES {
        return None;
    }
    let mut g = Generation::new(Tool::ComfyUi);
    let class = |n: &Json| n.get("class_type").and_then(Json::as_str).unwrap_or("").to_owned();
    let encode_text = |id: &str| -> Option<String> {
        let node = nodes.get(id)?;
        (class(node) == "CLIPTextEncode").then(|| node.get("inputs")?.get("text").and_then(scalar))?
    };
    let sampler = nodes
        .values()
        .find(|n| matches!(class(n).as_str(), "KSampler" | "KSamplerAdvanced"));
    let mut used = Vec::new();
    if let Some(inputs) = sampler.and_then(|s| s.get("inputs")) {
        let num = |k: &str| inputs.get(k).and_then(scalar);
        g.seed = num("seed").or_else(|| num("noise_seed"));
        g.steps = num("steps");
        g.cfg = num("cfg");
        g.sampler = num("sampler_name");
        if let Some(s) = num("scheduler") {
            g.extra.push(("Scheduler".to_owned(), s));
        }
        let linked = |k: &str| {
            let id = inputs.get(k)?.as_array()?.first()?;
            let id = id
                .as_str()
                .map(str::to_owned)
                .or_else(|| id.as_u64().map(|n| n.to_string()))?;
            encode_text(&id).map(|t| (id, t))
        };
        if let Some((id, t)) = linked("positive") {
            used.push(id);
            g.prompt = Some(t);
        }
        if let Some((id, t)) = linked("negative") {
            used.push(id);
            g.negative = Some(t);
        }
    }
    for (id, node) in nodes {
        match class(node).as_str() {
            "CLIPTextEncode" if !used.contains(id) => {
                if let Some(t) = encode_text(id) {
                    g.unlabelled.push(t);
                }
            }
            "CheckpointLoaderSimple" if g.model.is_none() => {
                g.model = node.get("inputs").and_then(|i| i.get("ckpt_name")).and_then(scalar);
            }
            _ => {}
        }
    }
    Some(g)
}

/// NovelAI: the prompt in `Description`, the rest in `Comment`'s JSON.
#[must_use]
pub fn parse_novelai(description: Option<&str>, comment: &str) -> Option<Generation> {
    let c = json(comment)?;
    let c = c.as_object()?;
    if !["steps", "uc", "scale", "sampler"].iter().any(|k| c.contains_key(*k)) {
        return None;
    }
    let mut g = Generation::new(Tool::NovelAi);
    let get = |k: &str| c.get(k).and_then(scalar);
    g.prompt = description.and_then(non_empty).or_else(|| get("prompt"));
    g.negative = get("uc");
    g.seed = get("seed");
    g.steps = get("steps");
    g.cfg = get("scale");
    g.sampler = get("sampler");
    Some(g)
}

/// InvokeAI's `invokeai_metadata` JSON.
#[must_use]
pub fn parse_invoke(text: &str) -> Option<Generation> {
    let m = json(text)?;
    let m = m.as_object()?;
    let mut g = Generation::new(Tool::InvokeAi);
    let get = |k: &str| m.get(k).and_then(scalar);
    g.prompt = get("positive_prompt");
    g.negative = get("negative_prompt");
    g.seed = get("seed");
    g.steps = get("steps");
    g.cfg = get("cfg_scale");
    g.sampler = get("scheduler");
    g.model = m
        .get("model")
        .and_then(|v| v.get("name").and_then(scalar).or_else(|| scalar(v)));
    Some(g)
}
