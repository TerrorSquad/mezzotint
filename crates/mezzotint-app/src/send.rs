//! What arrives from outside, parsed by mezzotint-core's `send` (shared with `mezzotint-cli download`).

pub use mezzotint_core::send::*;

/// The window's command line before it is handed off: an argument naming an existing regular file (a file manager's
/// "Open with" passes a path) becomes its absolute, canonical `file://` URL, since the running window has another
/// working folder. Options and anything with a scheme (`mezzotint:`, `https:`, `file:`) stay as they are, and so
/// does text that names no file.
#[must_use]
pub fn local_args(args: Vec<String>) -> Vec<String> {
    args.into_iter()
        .map(|arg| {
            if arg.starts_with('-') || has_scheme(&arg) || !std::fs::metadata(&arg).is_ok_and(|m| m.is_file()) {
                return arg;
            }
            std::fs::canonicalize(&arg)
                .ok()
                .and_then(|path| url::Url::from_file_path(path).ok())
                .map_or(arg, String::from)
        })
        .collect()
}

/// `scheme:…`: a letter, then letters, digits, `+`, `-` or `.`, before the first `:`.
fn has_scheme(arg: &str) -> bool {
    arg.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}
