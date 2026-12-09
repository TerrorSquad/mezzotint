//! `embed-manifest <component.wasm> <manifest.toml> <out.wasm>`: checks the manifest and appends it to the component
//! as its `stillroom-plugin` custom section, so a plugin is one file (ADR 0023). A plugin author runs it after
//! `wasm-tools component new`.

use std::process::ExitCode;

use stillroom_plugins::Manifest;
use stillroom_plugins::manifest::SECTION;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [component, manifest, out] = args.as_slice() else {
        eprintln!("usage: embed-manifest <component.wasm> <manifest.toml> <out.wasm>");
        return ExitCode::FAILURE;
    };
    match run(component, manifest, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("embed-manifest: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(component: &str, manifest: &str, out: &str) -> Result<(), String> {
    let mut bytes = std::fs::read(component).map_err(|e| format!("{component}: {e}"))?;
    let text = std::fs::read(manifest).map_err(|e| format!("{manifest}: {e}"))?;
    Manifest::parse(&text).map_err(|e| format!("{manifest}: {e}"))?;
    // A component starts with `\0asm`, then a version and a layer of 1 (a core module's layer is 0).
    if bytes.get(..4) != Some(b"\0asm") || bytes.get(6..8) != Some(&[1, 0]) {
        return Err(format!(
            "{component}: not a component (run `wasm-tools component new` first)"
        ));
    }
    bytes.extend(custom_section(SECTION, &text));
    std::fs::write(out, bytes).map_err(|e| format!("{out}: {e}"))
}

/// A custom section: id 0, its size, then the name (length-prefixed) and the payload. Sizes are unsigned LEB128.
fn custom_section(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut body = leb128(name.len());
    body.extend(name.as_bytes());
    body.extend(payload);
    let mut section = vec![0];
    section.extend(leb128(body.len()));
    section.extend(body);
    section
}

fn leb128(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = u8::try_from(n & 0x7f).unwrap_or(0);
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}
