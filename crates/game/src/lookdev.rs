//! The main surface shader in a look-dev build, one built with the
//! `disk-shaders` feature (docs/MAIN-SHADER.md, "In a look-dev build").
//!
//! **Wide variants.** The main shader's soft switches
//! (`material::SOFT_SWITCHES`) only guard statements. In a look-dev build
//! each `@if` on a statement that names one becomes an ordinary `if` that
//! reads the switch from the material's uniform (`OdysseyParams::switches`),
//! through the rewrite in `shader_lookdev`. The materials' keys leave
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
//!
//! **Spare slots.** `lookdev.toml` in the shader folder names spare values,
//! spare textures and spare switches (`read_spare`). A value or a texture
//! is read through a function of the module `kjk::lookdev`, which is made
//! from the file (`spare_module`). A spare switch is a soft switch whose
//! bit is in the look-dev values. So a new value, texture or switch is a
//! shader edit, with no Rust build. A shipped shader may not name a spare
//! slot (`spare_slots.rs`): what it keeps moves into a real Rust field.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::{Shader, ShaderDefVal};
use bevy::time::common_conditions::on_real_timer;
use shader_lookdev::{FunctionNumbers, Lookdev, NumberTable, SoftSwitch};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crate::material::SOFT_SWITCHES;

/// The look-dev values (`odyssey_bindings::lookdev_values`, binding 47): the
/// spare values from 0, the spare switches from `SWITCHES_AT`, then
/// the numbers of the armed functions from `NUMBERS_AT` on. Its size never
/// changes, so a write keeps every bind group.
pub const VALUES: Handle<ShaderBuffer> = uuid_handle!("2c7f0a91-5b3e-4d68-a1c4-7e9d3f0b6a25");

/// How many spare values there may be, at the start of `VALUES`.
const SPARE_VALUES: usize = 32;

/// Where the spare switches are in `VALUES`, one value each: 1.0 when on
/// and 0.0 when off. A bit pattern packed into one `f32` would be a
/// subnormal number, which a graphics card may read as 0.
const SWITCHES_AT: usize = SPARE_VALUES;

/// How many spare switches there may be.
const SPARE_SWITCHES: usize = 16;

/// The spare textures, at bindings 48 to 51. They are sampled with the
/// material's linear, repeating `water_spectrum_sampler` (binding 25): a
/// sampler of their own would be Metal's 16th of the fragment stage in an
/// area with weather and water.
pub const SPARE_TEXTURES: [Handle<Image>; 4] = [
    uuid_handle!("6d1b8e44-0f6a-4c3e-9b27-51c0a7e2d913"),
    uuid_handle!("a3e95f02-7c41-4b8d-8e66-2f1d0b9c4a57"),
    uuid_handle!("0c84d7b3-9e25-4f1a-b6c3-7a5e2d18f069"),
    uuid_handle!("f52a1c6e-3b07-4d94-a8e1-6c9b0d3e7f28"),
];

/// `kjk::lookdev`, the module of the spare values and textures.
const SPARE_MODULE: Handle<Shader> = uuid_handle!("8e3c5a17-2d94-4b6f-a0c8-1f7e9b2d4c63");

/// Where the armed functions' numbers start in `VALUES`.
pub(crate) const NUMBERS_AT: usize = 64;

/// How many numbers `VALUES` holds.
const VALUES_LEN: usize = NUMBERS_AT + shader_lookdev::TABLE_LEN;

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
/// switches when `wide`, the spare switches, and the numbers of the armed
/// functions.
fn rewrites(wide: bool) -> Lookdev {
    let spare = spare()
        .switches
        .into_iter()
        .enumerate()
        .map(|(bit, (name, _))| SoftSwitch {
            name,
            test: format!(
                "kjk::odyssey_bindings::lookdev_values[{}] != 0.0",
                SWITCHES_AT + bit
            ),
            when: Some("LOOKDEV".into()),
        });
    let soft: Vec<SoftSwitch> = SOFT_SWITCHES
        .iter()
        .enumerate()
        .map(|(bit, (name, _))| SoftSwitch {
            name: (*name).into(),
            test: format!(
                "(kjk::odyssey_bindings::params.switches & {}u) != 0u",
                1u32 << bit
            ),
            when: None,
        })
        .collect();
    Lookdev {
        root: "kjk::odyssey".into(),
        home: "kjk::odyssey_bindings".into(),
        soft: if wide { soft } else { Vec::new() }
            .into_iter()
            .chain(spare)
            .collect(),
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
    let spare = spare();
    shader_lookdev::set(Some(rewrites(wide())));
    if let Some(render_app) = app.get_sub_app_mut(bevy::render::RenderApp) {
        render_app.add_systems(bevy::render::RenderStartup, set_hook);
    }
    rearm();
    let zeros = vec![0u8; VALUES_LEN * 4];
    let _ = app
        .world_mut()
        .resource_mut::<Assets<ShaderBuffer>>()
        .insert(
            &VALUES,
            ShaderBuffer::new(zeros, RenderAssetUsages::default()),
        );
    write_spare_slots(&spare);
    {
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        for (index, handle) in SPARE_TEXTURES.iter().enumerate() {
            let image = spare
                .textures
                .get(index)
                .and_then(|(name, path)| spare_picture(name, path))
                .unwrap_or_else(blank_picture);
            let _ = images.insert(handle, image);
        }
    }
    let _ = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .insert(&SPARE_MODULE, module_shader(&spare));
    app.add_systems(
        Update,
        (
            reload_spare.run_if(on_real_timer(Duration::from_millis(250))),
            upload_values,
        )
            .chain(),
    );
}

/// Gives this app's shader cache the look-dev rewrites, before the
/// shaders are extracted. The hook is the cache's own, so another app in
/// the same process keeps its shaders as they are.
fn set_hook(cache: Res<bevy::render::render_resource::PipelineCache>) {
    cache.set_shader_source_hook(std::sync::Arc::new(Hook));
}

/// The copied shader cache's hook (`bevy_shader::SourceHook`), which hands
/// each module of a link to `shader_lookdev`.
struct Hook;

impl bevy::shader::SourceHook for Hook {
    fn rewrite(
        &self,
        root: &shader_lookdev::ModulePath,
        module: &shader_lookdev::ModulePath,
        source: &str,
        features: &shader_lookdev::Features,
    ) -> Result<Option<std::sync::Arc<str>>, String> {
        shader_lookdev::rewrite(root, module, source, features)
    }

    fn compared(
        &self,
        module: &str,
        source: &str,
        node: &shader_lookdev::GlobalDeclarationNode,
        earlier: usize,
    ) -> Option<String> {
        shader_lookdev::compared(source, module, node, earlier)
    }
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
/// beyond the numbers of armed functions (`shader_lookdev`).
pub(crate) fn shader_edited(file: &str, old: &str, new: &str) {
    let Some(module) = module_of(file) else {
        return;
    };
    let (Some(old), Some(new)) = (
        shader_lookdev::numbers_of(old),
        shader_lookdev::numbers_of(new),
    ) else {
        return;
    };
    let old: HashMap<&str, &FunctionNumbers> = old.iter().map(|f| (f.key.as_str(), f)).collect();
    let mut newly_armed = false;
    for function in &new {
        let name = function.key.split('#').next().unwrap_or(&function.key);
        let armed = shader_lookdev::is_armed(&module, &function.key);
        match old.get(function.key.as_str()) {
            Some(before) if before.masked == function.masked => {
                if before.values == function.values {
                    continue;
                }
                if armed && shader_lookdev::write(&module, &function.key, &function.values) {
                    info!(
                        "look-dev: {file}: the numbers of {name} are written to its table, and nothing is compiled for them"
                    );
                } else if shader_lookdev::arm(&module, &function.key, &function.values) {
                    newly_armed = true;
                    info!(
                        "look-dev: {file}: {name} now reads its {} numbers from a table. This edit compiles it once, and a later edit of its numbers alone compiles nothing.",
                        function.values.len()
                    );
                } else {
                    warn!(
                        "look-dev: {file}: {name} is not armed, as the table of numbers is full. KJK_LOOKDEV_DISARM=1 at the next start disarms every function and empties it."
                    );
                }
            }
            _ if armed => {
                // Its code changed: it compiles, and reads its new numbers
                // from the table once it is ready.
                let armed_again =
                    shader_lookdev::arm(&module, &function.key, &function.values);
                if !armed_again {
                    warn!(
                        "look-dev: {file}: {name} changed and the table of numbers is full, so it keeps its numbers in the text. KJK_LOOKDEV_DISARM=1 at the next start disarms every function and empties it."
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
        .unwrap_or(String::new());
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

fn save_armed() {
    let mut lines: Vec<String> = shader_lookdev::armed()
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
        if module_of(&file).is_none() {
            continue;
        }
        let source = crate::shader_checks::listed_source(&file);
        let Some(numbers) = shader_lookdev::numbers_of(source) else {
            continue;
        };
        for key in keys {
            if let Some(function) = numbers.iter().find(|f| f.key == key)
                && shader_lookdev::arm(module, key, &function.values)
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

/// The spare slots of the values (`SPARE_VALUES` values, then the spare
/// switches' bits), and whether they changed since `upload_values`.
static SLOTS: Mutex<(Vec<f32>, bool)> = Mutex::new((Vec::new(), false));

/// Writes the look-dev values to the graphics card when they changed: the
/// spare slots, and the table of the armed functions' numbers.
fn upload_values(mut buffers: ResMut<Assets<ShaderBuffer>>, mut table: Local<Vec<f32>>) {
    let numbers = shader_lookdev::take_table();
    let slots = {
        let mut slots = lock(&SLOTS);
        std::mem::take(&mut slots.1).then(|| slots.0.clone())
    };
    if numbers.is_none() && slots.is_none() {
        return;
    }
    if let Some(numbers) = numbers {
        *table = numbers;
    }
    let Some(mut buffer) = buffers.get_mut(&VALUES) else {
        return;
    };
    let mut values = vec![0.0f32; VALUES_LEN];
    let slots = slots.unwrap_or_else(|| lock(&SLOTS).0.clone());
    values[..slots.len()].copy_from_slice(&slots);
    values[NUMBERS_AT..NUMBERS_AT + table.len()].copy_from_slice(&table);
    let bytes = values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let _ = crate::shader_data::replace_bytes(&mut buffer, bytes);
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The spare slots that `lookdev.toml` names.
#[derive(Clone, Debug, Default, PartialEq)]
struct Spare {
    values: Vec<(String, f32)>,
    textures: Vec<(String, PathBuf)>,
    switches: Vec<(String, bool)>,
}

/// The spare slots in force, read from the file the first time they are
/// needed, which may be before `install` (the main shader's asset).
static SPARE: Mutex<Option<Spare>> = Mutex::new(None);

fn spare() -> Spare {
    lock(&SPARE)
        .get_or_insert_with(|| read_spare_file().unwrap_or(Spare::default()))
        .clone()
}

/// The switches every variant of the main shader has on: the spare
/// switches, which it tests at run time.
pub(crate) fn root_defs() -> Vec<ShaderDefVal> {
    spare()
        .switches
        .into_iter()
        .map(|(name, _)| ShaderDefVal::Bool(name.into(), true))
        .collect()
}

/// The file that names the spare slots: `lookdev.toml` in the shader folder.
fn spare_file() -> Option<PathBuf> {
    crate::shader_checks::shader_dir().map(|dir| dir.join("lookdev.toml"))
}

/// When the file was written, as it was last read.
static READ_AT: Mutex<Option<SystemTime>> = Mutex::new(None);

/// When the file was written, or `None` without a file.
fn spare_written() -> Option<SystemTime> {
    spare_file()
        .and_then(|path| std::fs::metadata(path).ok())
        .and_then(|meta| meta.modified().ok())
}

/// The spare slots as the file names them. No file names none. A file that
/// is not TOML, such as one saved half written, gives `None`, and the spare
/// slots stay as they were.
fn read_spare_file() -> Option<Spare> {
    *lock(&READ_AT) = spare_written();
    let Some(path) = spare_file() else {
        return Some(Spare::default());
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Some(Spare::default());
    };
    let (mut spare, wrong) = match read_spare(&text) {
        Ok(read) => read,
        Err(why) => {
            warn!(
                "look-dev: {}: {why}. The spare slots stay as the last file that read named them.",
                path.display()
            );
            return None;
        }
    };
    for why in wrong {
        warn!("look-dev: {}: {why}", path.display());
    }
    // A picture's path is from the file's folder.
    let folder = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or(PathBuf::new());
    for (_, picture) in &mut spare.textures {
        if picture.is_relative() {
            *picture = folder.join(&*picture);
        }
    }
    Some(spare)
}

/// The spare slots as `text` names them, and what is wrong in it, or why
/// it is not TOML.
fn read_spare(text: &str) -> Result<(Spare, Vec<String>), String> {
    let mut spare = Spare::default();
    let mut wrong = Vec::new();
    let document =
        toml_edit::Document::parse(text).map_err(|error| format!("it is not TOML: {error}"))?;
    let is_name = |name: &str| {
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let lower = |name: &str| is_name(name) && name.to_ascii_lowercase() == name;
    for (section, entries) in document.as_table().iter() {
        let Some(entries) = entries.as_table_like() else {
            wrong.push(format!("`{section}` is not a section"));
            continue;
        };
        for (name, value) in entries.iter() {
            match section {
                "values" => match value
                    .as_float()
                    .or_else(|| value.as_integer().map(|v| v as f64))
                {
                    Some(number) if lower(name) => {
                        spare.values.push((name.to_owned(), number as f32))
                    }
                    Some(_) => wrong.push(format!("the value `{name}` needs a name in lower case")),
                    None => wrong.push(format!("the value `{name}` is not a number")),
                },
                "textures" => match value.as_str() {
                    Some(path) if lower(name) => {
                        spare.textures.push((name.to_owned(), PathBuf::from(path)));
                    }
                    Some(_) => {
                        wrong.push(format!("the texture `{name}` needs a name in lower case"))
                    }
                    None => wrong.push(format!("the texture `{name}` needs a picture's path")),
                },
                "switches" => match value.as_bool() {
                    Some(on) if name.starts_with("LOOKDEV_") && is_name(name) => {
                        spare.switches.push((name.to_owned(), on));
                    }
                    Some(_) => wrong.push(format!(
                        "the switch `{name}` needs a name that starts with LOOKDEV_"
                    )),
                    None => wrong.push(format!("the switch `{name}` must be true or false")),
                },
                other => wrong.push(format!(
                    "`{other}` is not a section: they are values, textures and switches"
                )),
            }
        }
    }
    // Each name becomes a function of kjk::lookdev, and a texture also
    // gives NAME_level: a name may not be taken twice, nor be a word of
    // WGSL.
    const RESERVED: &[&str] = &[
        "alias",
        "array",
        "bitcast",
        "bool",
        "break",
        "case",
        "const",
        "const_assert",
        "continue",
        "continuing",
        "default",
        "diagnostic",
        "discard",
        "else",
        "enable",
        "f16",
        "f32",
        "false",
        "fn",
        "for",
        "i32",
        "if",
        "import",
        "let",
        "loop",
        "override",
        "package",
        "requires",
        "return",
        "select",
        "self",
        "struct",
        "super",
        "switch",
        "true",
        "u32",
        "var",
        "while",
    ];
    let mut taken: Vec<String> = Vec::new();
    let mut free = |name: &str, also: Option<String>, wrong: &mut Vec<String>| {
        let names: Vec<String> = std::iter::once(name.to_owned()).chain(also).collect();
        if let Some(clash) = names
            .iter()
            .find(|name| RESERVED.contains(&name.as_str()) || taken.contains(name))
        {
            wrong.push(format!(
                "the name `{clash}` is a word of WGSL or is given twice, so `{name}` is left out"
            ));
            return false;
        }
        taken.extend(names);
        true
    };
    spare
        .values
        .retain(|(name, _)| free(name, None, &mut wrong));
    spare
        .textures
        .retain(|(name, _)| free(name, Some(format!("{name}_level")), &mut wrong));
    let mut keep = |kind: &str, count: usize, most: usize| {
        if count > most {
            wrong.push(format!(
                "it names {count} {kind}, and only the first {most} are kept"
            ));
        }
    };
    keep("values", spare.values.len(), SPARE_VALUES);
    keep("textures", spare.textures.len(), SPARE_TEXTURES.len());
    keep("switches", spare.switches.len(), SPARE_SWITCHES);
    spare.values.truncate(SPARE_VALUES);
    spare.textures.truncate(SPARE_TEXTURES.len());
    spare.switches.truncate(SPARE_SWITCHES);
    Ok((spare, wrong))
}

/// The text of `kjk::lookdev`: a function for each spare value, and two for
/// each spare texture. A variant without `LOOKDEV`, such as a depth
/// prepass, has no look-dev bindings: there a value reads 0 and a texture
/// reads white.
fn spare_module(spare: &Spare) -> String {
    let mut read = String::new();
    let mut fallback = String::new();
    for (index, (name, _)) in spare.values.iter().enumerate() {
        read += &format!(
            "fn {name}() -> f32 {{ return kjk::odyssey_bindings::lookdev_values[{index}]; }}\n"
        );
        fallback += &format!("fn {name}() -> f32 {{ return 0.0; }}\n");
    }
    for (index, (name, _)) in spare.textures.iter().enumerate() {
        read += &format!(
            "fn {name}(uv: vec2<f32>) -> vec4<f32> {{ return textureSample(kjk::odyssey_bindings::lookdev_texture_{index}, kjk::odyssey_bindings::water_spectrum_sampler, uv); }}\n\
             fn {name}_level(uv: vec2<f32>, level: f32) -> vec4<f32> {{ return textureSampleLevel(kjk::odyssey_bindings::lookdev_texture_{index}, kjk::odyssey_bindings::water_spectrum_sampler, uv, level); }}\n"
        );
        fallback += &format!(
            "fn {name}(uv: vec2<f32>) -> vec4<f32> {{ return vec4<f32>(1.0); }}\n\
             fn {name}_level(uv: vec2<f32>, level: f32) -> vec4<f32> {{ return vec4<f32>(1.0); }}\n"
        );
    }
    format!(
        "// The spare values and textures that lookdev.toml names, in a look-dev\n\
         // build (`lookdev.rs`). A shipped shader may not use this module.\n\
         @if(LOOKDEV) {{\n{read}}}\n@if(!LOOKDEV) {{\n{fallback}}}\n"
    )
}

fn module_shader(spare: &Spare) -> Shader {
    Shader::from_wesl(spare_module(spare), "embedded://kjk/lookdev.wesl")
}

/// Puts the spare values and the spare switches' bits in the look-dev
/// values (`upload_values`).
fn write_spare_slots(spare: &Spare) {
    let mut slots = vec![0.0f32; SWITCHES_AT + SPARE_SWITCHES];
    for (slot, (_, value)) in slots.iter_mut().zip(&spare.values) {
        *slot = *value;
    }
    for (slot, (_, on)) in slots[SWITCHES_AT..].iter_mut().zip(&spare.switches) {
        *slot = if *on { 1.0 } else { 0.0 };
    }
    *lock(&SLOTS) = (slots, true);
}

/// A white picture of one texel, for a spare texture that names none.
fn blank_picture() -> Image {
    picture(1, 1, vec![255; 4])
}

fn picture(width: u32, height: u32, rgba: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// The picture of the spare texture `name`, read as it is stored (no sRGB
/// conversion), or `None` when it cannot be read.
fn spare_picture(name: &str, path: &Path) -> Option<Image> {
    match image::open(path) {
        Ok(read) => {
            let rgba = read.into_rgba8();
            let (width, height) = rgba.dimensions();
            info!(
                "look-dev: the spare texture {name} is {} ({width} by {height})",
                path.display()
            );
            Some(picture(width, height, rgba.into_raw()))
        }
        Err(error) => {
            warn!(
                "look-dev: the spare texture {name}: {} cannot be read: {error}",
                path.display()
            );
            None
        }
    }
}

/// When `lookdev.toml` changes: writes the spare values and switches,
/// makes `kjk::lookdev` again when a name changed, reads the pictures that
/// changed, and compiles the main shader again when the spare switches'
/// names changed.
fn reload_spare(
    mut shaders: ResMut<Assets<Shader>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::material::OdysseyMaterial>>,
) {
    if spare_written() == *lock(&READ_AT) {
        return;
    }
    let Some(new) = read_spare_file() else {
        return;
    };
    let old = spare();
    if new == old {
        return;
    }
    *lock(&SPARE) = Some(new.clone());
    write_spare_slots(&new);
    let names = |spare: &Spare| {
        (
            spare
                .values
                .iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>(),
            spare
                .textures
                .iter()
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>(),
        )
    };
    if names(&new) != names(&old) {
        let _ = shaders.insert(&SPARE_MODULE, module_shader(&new));
        info!(
            "look-dev: lookdev.toml names {} spare values and {} spare textures, so kjk::lookdev changed",
            new.values.len(),
            new.textures.len()
        );
    } else {
        info!(
            "look-dev: lookdev.toml: the spare values and switches are written, and nothing is compiled for them"
        );
    }
    let mut pictures = false;
    for (index, handle) in SPARE_TEXTURES.iter().enumerate() {
        let was = old.textures.get(index).map(|(_, path)| path);
        let is = new.textures.get(index);
        if was == is.map(|(_, path)| path) {
            continue;
        }
        let image = is
            .and_then(|(name, path)| spare_picture(name, path))
            .unwrap_or_else(blank_picture);
        let _ = images.insert(handle, image);
        pictures = true;
    }
    if pictures {
        // A material's bind group holds the texture's view, so each one is
        // made again with the new picture.
        for _ in materials.iter_mut() {}
    }
    let switch_names = |spare: &Spare| {
        spare
            .switches
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    if switch_names(&new) != switch_names(&old) {
        info!(
            "look-dev: lookdev.toml names {} spare switches, so the main shader is compiled again",
            new.switches.len()
        );
        shader_lookdev::set(Some(rewrites(wide())));
        crate::shader_checks::compile_again(&mut shaders, "odyssey.wesl");
    }
}
