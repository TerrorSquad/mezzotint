//! The retry policy: which failures a later try can fix, which pictures were saved small, and when a download is
//! unfinished. It works on the job JSON (mezzotint-core's `download/job.rs`).

use crate::util::jsparse::to_number;
use crate::util::small_address;
use serde_json::Value;

/// A failure reason a later try can fix; a missing picture (404), a web page instead of a picture or a file that
/// is too big stay as they are. No reason at all counts as fixable.
const FIXABLE: [&str; 6] = ["blocked", "slow-down", "timeout", "server", "network", "corrupt"];

fn is_undefined(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|o| o.len() == 1 && o.get("$undefined") == Some(&Value::Bool(true)))
}

fn nullish(v: Option<&Value>) -> bool {
    v.is_none_or(|v| v.is_null() || is_undefined(v))
}

/// JS truthiness of a JSON value (NaN, Infinity and -0 arrive as `{"$num": ...}`).
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null | Value::Bool(false)) => false,
        Some(v) if is_undefined(v) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(v @ Value::Number(_)) => to_number(v) != 0.0,
        Some(v) if v.get("$num").is_some() => !to_number(v).is_nan() && to_number(v) != 0.0,
        Some(_) => true,
    }
}

fn status(v: &Value) -> Option<&str> {
    v.get("status").and_then(Value::as_str)
}

/// Whether a failure reason is one a later try can fix. A picture with no reason is fixable, but one whose reason
/// is null is not (`null_counts` false); a job's null reason reads as none (`??`).
fn reason_fixable(reason: Option<&Value>, null_counts: bool) -> bool {
    match reason {
        None => true,
        Some(v) if is_undefined(v) => true,
        Some(Value::Null) => null_counts,
        Some(Value::String(r)) => FIXABLE.contains(&r.as_str()),
        Some(_) => false,
    }
}

/// `job.items.<method>`: the list, or the TypeError JS throws reading it.
fn items<'a>(job: &'a Value, method: &str) -> Result<&'a Vec<Value>, String> {
    if job.is_null() {
        return Err("Cannot read properties of null (reading 'items')".into());
    }
    match job.get("items") {
        Some(Value::Array(a)) => Ok(a),
        Some(Value::Null) => Err(format!("Cannot read properties of null (reading '{method}')")),
        Some(v) if !is_undefined(v) => Err(format!("job.items.{method} is not a function")),
        _ => Err(format!("Cannot read properties of undefined (reading '{method}')")),
    }
}

/// `i.status` on a list entry: null can't be read.
fn entry(i: &Value) -> Result<&Value, String> {
    if i.is_null() {
        Err("Cannot read properties of null (reading 'status')".into())
    } else {
        Ok(i)
    }
}

/// Pictures waiting for their full size are fetched again by reading the gallery pages again.
pub fn retry_waiting(job: &mut Value) -> bool {
    try_retry_waiting(job).unwrap_or(false)
}

pub(crate) fn try_retry_waiting(job: &mut Value) -> Result<bool, String> {
    let waiting = items(job, "some")?
        .iter()
        .map(|i| entry(i).map(|i| status(i) == Some("waiting")))
        .collect::<Result<Vec<_>, _>>()?;
    if !waiting.contains(&true) {
        return Ok(false);
    }
    job["complete"] = Value::Bool(false);
    job["retryAt"] = Value::Null;
    Ok(true)
}

/// `(width ?? 0) * (height ?? 0)`
fn pixels(i: &Value) -> f64 {
    let side = |k: &str| {
        if nullish(i.get(k)) { 0.0 } else { to_number(&i[k]) }
    };
    side("width") * side("height")
}

/// The saved pictures of a job that have an address, with their positions.
fn kept(job: &Value) -> Result<Vec<(usize, &Value)>, String> {
    let kept = |(_, i): &(usize, &Value)| {
        !i.is_null() && matches!(status(i), Some("saved" | "duplicate")) && truthy(i.get("src"))
    };
    Ok(items(job, "filter")?.iter().enumerate().filter(kept).collect())
}

/// `smallAddress(i.src)`: a src that isn't an address throws, as `new URL` does.
fn small_src(i: &Value) -> Result<bool, String> {
    small_address(i.get("src").and_then(Value::as_str).unwrap_or(""))
}

/// Pictures an older version saved as thumbnails, and ones saved from a small copy (their address, after
/// redirects, in a "mini" or "thumb" folder) that are clearly smaller (under a quarter of the pixels) than the
/// gallery's other pictures. A small copy's address that led to the full picture is not one of them: its pixels
/// say so. Which of the job's items they are, by position.
pub(crate) fn thumb_only_at(job: &Value) -> Result<Vec<usize>, String> {
    let kept = kept(job)?;
    // the median pixels of the pictures saved from full-size addresses; 0 when there are none
    let mut others = Vec::new();
    for (_, i) in &kept {
        if !small_src(i)? && pixels(i) != 0.0 && !pixels(i).is_nan() {
            others.push(pixels(i));
        }
    }
    others.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let typical = others.get(others.len() >> 1).copied().unwrap_or(0.0);
    let mut at = Vec::new();
    for (n, i) in kept {
        let px = pixels(i);
        if i.get("src") == i.get("thumb")
            || (small_src(i)? && !truthy(i.get("triedFull")) && px != 0.0 && !px.is_nan() && px * 4.0 < typical)
        {
            at.push(n);
        }
    }
    Ok(at)
}

pub fn thumb_only(job: &Value) -> Vec<Value> {
    let at = thumb_only_at(job).unwrap_or_default();
    at.iter().map(|&n| job["items"][n].clone()).collect()
}

/// Marks those pictures as waiting for their full size, and returns how many.
pub fn upgrade_thumbs(job: &mut Value) -> usize {
    try_upgrade_thumbs(job).unwrap_or(0)
}

pub(crate) fn try_upgrade_thumbs(job: &mut Value) -> Result<usize, String> {
    let at = thumb_only_at(job)?;
    for &n in &at {
        let item = &mut job["items"][n];
        item["replaces"] = item.get("file").cloned().unwrap_or(Value::Null);
        item["status"] = Value::String("waiting".into());
    }
    if !at.is_empty() {
        try_retry_waiting(job)?;
    }
    Ok(at.len())
}

pub fn fixable_item(item: &Value) -> bool {
    status(item) == Some("failed") && reason_fixable(item.get("reason"), false)
}

/// Worth another try by itself: something is still missing that a retry could bring.
pub fn unfinished_job(job: &Value) -> bool {
    try_unfinished_job(job).unwrap_or(false)
}

pub(crate) fn try_unfinished_job(job: &Value) -> Result<bool, String> {
    if job.is_null() {
        return Err("Cannot read properties of null (reading 'status')".into());
    }
    if status(job) == Some("stopped") || truthy(job.get("botCheck")) {
        return Ok(false); // stopped by hand, or needs you to solve the check first
    }
    if status(job) == Some("failed") {
        return Ok(reason_fixable(job.get("reason"), true)); // not a full disk or a missing folder
    }
    for i in items(job, "some")? {
        if fixable_item(entry(i)?) || status(i) == Some("waiting") {
            return Ok(true);
        }
    }
    Ok(!thumb_only_at(job)?.is_empty())
}
