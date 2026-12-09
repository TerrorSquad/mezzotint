//! M32's QA tooling inside the window. Only `controls` for now: the controls each frame draws, noted by the shared
//! builders so a test can list, find and click every one. Everything here is a no-op without `test-support`, which
//! only dev-dependencies turn on (`test_support_test_only`, `qa_registry_test_only`): a shipped window keeps no list.

pub mod controls;
// the walkthrough driver's `where <id>`: never in a shipped build (`qa_socket_absent_in_release`)
#[cfg(feature = "test-support")]
pub mod socket;
// the walkthrough scripts' language, for the driver's scripts and Task 14's budgets
#[cfg(feature = "test-support")]
pub mod steps;

#[cfg(feature = "test-support")]
pub use controls::{Control, EmptyNote, empties, noted};
pub use controls::{Kind, begin_frame, frame_name, note, note_at, note_empty, note_menu, screen_name};
#[cfg(feature = "test-support")]
pub mod walk;
// the model-based tests' model of the window and the library (M32 decision 9)
#[cfg(feature = "test-support")]
pub mod model;
