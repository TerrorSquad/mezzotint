//! The target triple for Settings › About (`about::target`): cargo gives it only to build scripts.

fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    println!("cargo:rustc-env=MEZZOTINT_TARGET={target}");
    println!("cargo:rerun-if-env-changed=MEZZOTINT_BUILD_COMMIT");
    println!("cargo:rerun-if-changed=build.rs");
}
