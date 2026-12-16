//! The numbers of the main shader's functions, read from a table in a
//! look-dev build (docs/MAIN-SHADER.md, "Numbers read from a table").
//!
//! When an edit of a module of the main shader changes only numbers in a
//! function, that function is armed (`shader_edited`): from then on its
//! float numbers are read from the look-dev values (`super::VALUES`, binding
//! 47), and a later edit of its numbers alone writes them there and
//! compiles nothing. The first edit compiles it once. The armed functions
//! are kept in a file (`armed_file`), so a restarted program arms them again
//! before the shader is first compiled.

use bevy::prelude::*;
use shader_lookdev::{Edited, Edits, Rewriter};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Called with the old and the new text of a shader file that changed,
/// before the shader is replaced (`shader_lookdev::Edits::edited`). A
/// function of the main shader whose numbers alone changed is armed, or has
/// its numbers written when it is armed already. An armed function whose
/// code changed is armed again with its new numbers. The replaced shader
/// then compiles only what changed beyond the numbers of armed functions.
/// The new text is compared with the last text of the file that parsed, so
/// a save that does not parse changes nothing in the table.
pub(crate) fn shader_edited(
    rewriter: &Rewriter,
    edits: &mut Edits,
    file: &str,
    old: &str,
    new: &str,
) {
    let Some(module) = super::module_of(file) else {
        return;
    };
    let mut newly_armed = false;
    for done in edits.edited(rewriter, &module, file, old, new) {
        let name = |key: &str| key.split('#').next().unwrap_or(key).to_owned();
        match done {
            Edited::Written { function } => info!(
                "look-dev: {file}: the numbers of {} are written to its table, and nothing is compiled for them",
                name(&function)
            ),
            Edited::Armed { function, count } => {
                newly_armed = true;
                info!(
                    "look-dev: {file}: {} now reads its {count} numbers from a table. This edit compiles it once, and a later edit of its numbers alone compiles nothing.",
                    name(&function)
                );
            }
            Edited::ArmedAgain { .. } => {}
            Edited::Full {
                function,
                was_armed: false,
            } => warn!(
                "look-dev: {file}: {} is not armed, as the table of numbers is full. KJK_LOOKDEV_DISARM=1 at the next start disarms every function and empties it.",
                name(&function)
            ),
            Edited::Full {
                function,
                was_armed: true,
            } => warn!(
                "look-dev: {file}: {} changed and the table of numbers is full, so it keeps its numbers in the text. KJK_LOOKDEV_DISARM=1 at the next start disarms every function and empties it.",
                name(&function)
            ),
        }
    }
    if newly_armed {
        save_armed(rewriter);
    }
}

/// The file that keeps the armed functions between runs: one for each
/// shader folder, in the build folder. A folder named by a relative path
/// keys the same file as its full path.
fn armed_file() -> PathBuf {
    let folder = super::folder();
    let dir = std::fs::canonicalize(folder)
        .unwrap_or_else(|_| folder.to_owned())
        .to_string_lossy()
        .into_owned();
    let hash = dir.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    // The build folder the program was built into.
    let target = option_env!("CARGO_TARGET_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    target
        .join("lookdev")
        .join(format!("armed-{hash:016x}.txt"))
}

fn save_armed(rewriter: &Rewriter) {
    let mut lines: Vec<String> = rewriter
        .armed()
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
pub(super) fn rearm(rewriter: &Rewriter) {
    // An armed function reads every number from the table, which the
    // compiler cannot fold. KJK_LOOKDEV_DISARM=1 starts with none armed.
    if matches!(
        std::env::var("KJK_LOOKDEV_DISARM").as_deref(),
        Ok("1" | "on")
    ) {
        if std::fs::remove_file(armed_file()).is_ok() {
            info!(
                "look-dev: KJK_LOOKDEV_DISARM: no function reads its numbers from a table ({} removed)",
                armed_file().display()
            );
        }
        return;
    }
    let Ok(text) = std::fs::read_to_string(armed_file()) else {
        return;
    };
    // Each module is read once, however many of its functions are armed.
    let mut by_module: HashMap<&str, Vec<&str>> = HashMap::new();
    for line in text.lines() {
        if let Some((module, key)) = line.split_once(' ') {
            by_module.entry(module).or_default().push(key);
        }
    }
    let mut armed = 0;
    for (module, keys) in by_module {
        let Some(file) = module
            .strip_prefix("kjk::")
            .map(|stem| format!("{stem}.wesl"))
        else {
            continue;
        };
        if super::module_of(&file).is_none() {
            continue;
        }
        let Some(shader) = crate::shaders::SHADERS
            .iter()
            .find(|shader| shader.file == file)
        else {
            continue;
        };
        let Some(numbers) = shader_lookdev::numbers_of(&shader.text()) else {
            continue;
        };
        for key in keys {
            if let Some(function) = numbers.iter().find(|f| f.key == key)
                && rewriter.arm(module, key, &function.values)
            {
                armed += 1;
            }
        }
    }
    if armed > 0 {
        info!(
            "look-dev: {armed} functions read their numbers from a table, as a run before left them ({}). KJK_LOOKDEV_DISARM=1 at start disarms them.",
            armed_file().display()
        );
    }
}
