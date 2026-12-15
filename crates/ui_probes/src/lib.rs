//! The checks on the screens of `ui`: `kjk gui probes` prints them, and the
//! approved test `gui_layouts` needs every one to pass.

// The probes were written inside `ui` and name its modules as `crate::…`.
use ui::*;

mod probes;

pub use probes::{Check, all};
