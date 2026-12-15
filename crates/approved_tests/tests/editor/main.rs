//! The approved tests of the save editor (`--features editor`), built as
//! one test binary. A file in this folder is built only when it is declared
//! here, which `cargo xtask publish-check` checks.

#[path = "../vanilla_gff/mod.rs"]
mod vanilla_gff;

mod vanilla_save_window;
