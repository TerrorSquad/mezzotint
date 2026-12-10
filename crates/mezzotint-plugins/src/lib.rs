//! Mezzotint's plugin host (ADR 0023). Task 1 of M24: the WIT world in `wit/`, the manifest a plugin carries in its
//! `mezzotint-plugin` custom section, and the permissions each imported interface needs. Task 2: the runtime
//! (`runtime.rs`, wasmtime). Task 4: installed plugins and grants, per library (`grants.rs`). Task 5: what a
//! granted plugin reaches in the library (`caps/`) and the host the window uses (`host.rs`). mezzotint-core never
//! depends on this crate.

pub mod caps;
pub mod decoder_hook;
pub mod grants;
pub mod host;
pub mod manifest;
pub mod permission;
pub mod runtime;
pub mod site_hook;

pub use manifest::{Manifest, ManifestError, Undeclared};
pub use permission::Permission;
