//! `mezzotint-cli` on its own (development, `cargo run`, the CLI tests): the command line is
//! `mezzotint_core::cli`. A release ships it inside the window's program instead, run under this name.
fn main() -> std::process::ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    mezzotint_core::cli::main(&args)
}
