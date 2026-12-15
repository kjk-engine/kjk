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
//!
//! **Numbers read from a table.** When an edit of a module of the main
//! shader changes only numbers in a function, that function is armed
//! (`shader_edited`): from then on its float numbers are read from the
//! look-dev values (`VALUES`, binding 47), and a later edit of its numbers
//! alone writes them there and compiles nothing. The first edit compiles it
//! once. The armed functions are kept in a file (`armed_file`), so a
//! restarted program arms them again before the shader is first compiled.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy_shader::lookdev::{FunctionNumbers, Lookdev, NumberTable, SoftSwitch};
use std::collections::HashMap;
use std::path::PathBuf;

use crate::material::SOFT_SWITCHES;

/// The look-dev values (`odyssey_bindings::lookdev_values`, binding 47): the
/// spare values first, then the numbers of the armed functions from
/// `NUMBERS_AT` on. Its size never changes, so a write keeps every bind group.
pub const VALUES: Handle<ShaderBuffer> = uuid_handle!("2c7f0a91-5b3e-4d68-a1c4-7e9d3f0b6a25");

/// Where the armed functions' numbers start in `VALUES`.
pub(crate) const NUMBERS_AT: usize = 64;

/// How many numbers `VALUES` holds.
const VALUES_LEN: usize = NUMBERS_AT + bevy_shader::lookdev::TABLE_LEN;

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

/// The rewrites of the main shader's text for a look-dev build: the soft
/// switches when `wide`, and the numbers of the armed functions.
fn rewrites(wide: bool) -> Lookdev {
    let soft = SOFT_SWITCHES
        .iter()
        .enumerate()
        .map(|(bit, name)| SoftSwitch {
            name: (*name).into(),
            test: format!(
                "(kjk::odyssey_bindings::params.switches & {}u) != 0u",
                1u32 << bit
            ),
        })
        .collect();
    Lookdev {
        root: "kjk::odyssey".into(),
        home: "kjk::odyssey_bindings".into(),
        soft: if wide { soft } else { Vec::new() },
        numbers: Some(NumberTable {
            array: "kjk::odyssey_bindings::lookdev_values".into(),
            first: NUMBERS_AT,
            when: "LOOKDEV".into(),
        }),
    }
}

/// Sets up the main shader's look-dev rewrites, before any of its variants
/// is linked, and the look-dev values with the functions armed before.
pub(crate) fn install(app: &mut App) {
    if wide() {
        info!(
            "look-dev: the main shader draws with wide variants, which test {} switches at run \
             time. KJK_WIDE_SHADERS=off draws one variant per combination, as players' builds do.",
            SOFT_SWITCHES.len()
        );
    } else {
        info!(
            "look-dev: KJK_WIDE_SHADERS=off, so the main shader draws one variant per combination of switches"
        );
    }
    bevy_shader::lookdev::set(Some(rewrites(wide())));
    rearm();
    let zeros = vec![0u8; VALUES_LEN * 4];
    let _ = app
        .world_mut()
        .resource_mut::<Assets<ShaderBuffer>>()
        .insert(
            &VALUES,
            ShaderBuffer::new(zeros, RenderAssetUsages::default()),
        );
    app.add_systems(Update, upload_values);
}

/// The module of the main shader that the file `file` holds, such as
/// `kjk::odyssey_rock_wall`, or `None` for another shader's file.
fn module_of(file: &str) -> Option<String> {
    let main = file == "odyssey.wesl" || crate::shader_checks::odyssey_modules().any(|m| m == file);
    main.then(|| format!("kjk::{}", file.trim_end_matches(".wesl")))
}

/// Called with the old and the new text of a shader file that changed,
/// before the shader is replaced. A function of the main shader whose
/// numbers alone changed is armed, or has its numbers written when it is
/// armed already. An armed function whose code changed is armed again with
/// its new numbers. The replaced shader then compiles only what changed
/// beyond the numbers of armed functions (`bevy_shader::lookdev`).
pub(crate) fn shader_edited(file: &str, old: &str, new: &str) {
    let Some(module) = module_of(file) else {
        return;
    };
    let (Some(old), Some(new)) = (
        bevy_shader::lookdev::numbers_of(old),
        bevy_shader::lookdev::numbers_of(new),
    ) else {
        return;
    };
    let old: HashMap<&str, &FunctionNumbers> = old.iter().map(|f| (f.key.as_str(), f)).collect();
    let mut newly_armed = false;
    for function in &new {
        let name = function.key.split('#').next().unwrap_or(&function.key);
        let armed = bevy_shader::lookdev::is_armed(&module, &function.key);
        match old.get(function.key.as_str()) {
            Some(before) if before.masked == function.masked => {
                if before.values == function.values {
                    continue;
                }
                if armed {
                    bevy_shader::lookdev::write(&module, &function.key, &function.values);
                    info!(
                        "look-dev: {file}: the numbers of {name} are written to its table, and nothing is compiled for them"
                    );
                } else if bevy_shader::lookdev::arm(&module, &function.key, &function.values) {
                    newly_armed = true;
                    info!(
                        "look-dev: {file}: {name} now reads its {} numbers from a table. This edit compiles it once, and a later edit of its numbers alone compiles nothing.",
                        function.values.len()
                    );
                } else {
                    warn!(
                        "look-dev: {file}: {name} is not armed, as the table of numbers is full. A restart empties it."
                    );
                }
            }
            _ if armed => {
                // Its code changed: it compiles, and reads its new numbers
                // from the table once it is ready.
                if !bevy_shader::lookdev::arm(&module, &function.key, &function.values) {
                    warn!(
                        "look-dev: {file}: {name} changed and the table of numbers is full, so it keeps its numbers in the text. A restart empties it."
                    );
                }
            }
            _ => {}
        }
    }
    if newly_armed {
        save_armed();
    }
}

/// The file that keeps the armed functions between runs: one for each
/// shader folder, in the build folder.
fn armed_file() -> PathBuf {
    let dir = crate::shader_checks::shader_dir()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    let hash = dir.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/lookdev")
        .join(format!("armed-{hash:016x}.txt"))
}

fn save_armed() {
    let mut lines: Vec<String> = bevy_shader::lookdev::armed()
        .into_iter()
        .map(|(module, key)| format!("{module} {key}\n"))
        .collect();
    lines.sort();
    let path = armed_file();
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, lines.concat()));
    if let Err(error) = written {
        warn!(
            "look-dev: the armed functions are not kept in {}: {error}",
            path.display()
        );
    }
}

/// Arms again the functions a run before armed, with their numbers as the
/// files hold them now. A function that is gone is left out.
fn rearm() {
    let Ok(text) = std::fs::read_to_string(armed_file()) else {
        return;
    };
    let mut armed = 0;
    for line in text.lines() {
        let Some((module, key)) = line.split_once(' ') else {
            continue;
        };
        let Some(file) = module
            .strip_prefix("kjk::")
            .map(|stem| format!("{stem}.wesl"))
        else {
            continue;
        };
        if module_of(&file).is_none() {
            continue;
        }
        let source = crate::shader_checks::listed_source(&file);
        let Some(numbers) = bevy_shader::lookdev::numbers_of(source) else {
            continue;
        };
        if let Some(function) = numbers.iter().find(|f| f.key == key)
            && bevy_shader::lookdev::arm(module, key, &function.values)
        {
            armed += 1;
        }
    }
    if armed > 0 {
        info!(
            "look-dev: {armed} functions read their numbers from a table, as a run before left them ({})",
            armed_file().display()
        );
    }
}

/// Writes the look-dev values to the graphics card when they changed.
fn upload_values(mut buffers: ResMut<Assets<ShaderBuffer>>) {
    let Some(numbers) = bevy_shader::lookdev::take_table() else {
        return;
    };
    let Some(mut buffer) = buffers.get_mut(&VALUES) else {
        return;
    };
    let mut values = vec![0.0f32; VALUES_LEN];
    if let Some(bytes) = crate::shader_data::bytes(&buffer) {
        for (value, word) in values[..NUMBERS_AT].iter_mut().zip(bytes.chunks_exact(4)) {
            *value = f32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        }
    }
    values[NUMBERS_AT..NUMBERS_AT + numbers.len()].copy_from_slice(&numbers);
    let bytes = values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let _ = crate::shader_data::replace_bytes(&mut buffer, bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every module of the main shader turns its soft switches into
    /// run-time tests, with a set of switches like a lit room's.
    #[test]
    fn every_soft_switch_becomes_a_run_time_test() {
        let rewrites = rewrites(true);
        let mut features = bevy_shader::lookdev::Features::default();
        for name in SOFT_SWITCHES.iter().chain(&[
            "ENHANCED_LIGHTING",
            "FITTED_LIGHTS",
            "TILED_LIGHTS",
            "SS_OPT",
            "VERTEX_UVS_A",
            "VERTEX_UVS_B",
            "VERTEX_NORMALS",
            "VERTEX_TANGENTS",
            "DEPTH_PREPASS",
            "MATERIAL_MAPS",
            "MATERIAL_WEATHER",
            "LOOKDEV",
        ]) {
            features
                .flags
                .insert((*name).into(), bevy_shader::lookdev::Feature::Enable);
        }
        let mut failed = Vec::new();
        for file in std::iter::once("odyssey.wesl").chain(crate::shader_checks::odyssey_modules()) {
            let source = crate::shader_checks::listed_source(file);
            let module = format!("kjk::{}", file.trim_end_matches(".wesl"));
            match bevy_shader::lookdev::soften(source, &module, &rewrites, &features) {
                Ok(Some(text)) => assert_eq!(
                    text.lines().count(),
                    source.lines().count(),
                    "{file} lost its line numbers"
                ),
                Ok(None) => {}
                Err(why) => failed.push(format!("{file}: {why}")),
            }
        }
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    }
}
