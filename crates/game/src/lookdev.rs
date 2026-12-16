//! The main surface shader in a look-dev build, one built with the
//! `disk-shaders` feature (docs/MAIN-SHADER.md, "In a look-dev build").
//!
//! **Wide variants.** The main shader's soft switches
//! (`material::SOFT_SWITCHES`) only guard statements. In a look-dev build
//! each `@if` on a statement that names one becomes an ordinary `if` that
//! reads the switch from the material's uniform (`OdysseyParams::switches`),
//! through the rewrite in `bevy_shader::lookdev`. The materials' keys leave
//! those switches out (`OdysseyKey::widened`), so the scene draws with a few
//! wide variants, and an edit of a function compiles a few of them in place
//! of one per combination of switches. Players' builds keep one variant per
//! combination. `KJK_WIDE_SHADERS=off` draws a look-dev build with them too.

use bevy::prelude::*;
use bevy_shader::lookdev::{Lookdev, SoftSwitch};

use crate::material::SOFT_SWITCHES;

/// Whether the main shader draws with wide variants: on unless
/// `KJK_WIDE_SHADERS` is `off` or `0`.
pub(crate) fn wide() -> bool {
    static WIDE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WIDE.get_or_init(|| {
        !matches!(
            std::env::var("KJK_WIDE_SHADERS").as_deref(),
            Ok("off" | "0")
        )
    })
}

/// The rewrites of the main shader's text for a look-dev build.
fn rewrites() -> Lookdev {
    Lookdev {
        root: "kjk::odyssey".into(),
        home: "kjk::odyssey_bindings".into(),
        soft: SOFT_SWITCHES
            .iter()
            .enumerate()
            .map(|(bit, name)| SoftSwitch {
                name: (*name).into(),
                test: format!(
                    "(kjk::odyssey_bindings::params.switches & {}u) != 0u",
                    1u32 << bit
                ),
            })
            .collect(),
    }
}

/// Sets up the main shader's look-dev rewrites, before any of its variants
/// is linked.
pub(crate) fn install() {
    if wide() {
        info!(
            "look-dev: the main shader draws with wide variants, which test {} switches at run \
             time. KJK_WIDE_SHADERS=off draws one variant per combination, as players' builds do.",
            SOFT_SWITCHES.len()
        );
        bevy_shader::lookdev::set(Some(rewrites()));
    } else {
        info!(
            "look-dev: KJK_WIDE_SHADERS=off, so the main shader draws one variant per combination of switches"
        );
        bevy_shader::lookdev::set(None);
    }
}
