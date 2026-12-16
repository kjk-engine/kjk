//! The spare slots of a look-dev build (docs/MAIN-SHADER.md, "Spare
//! slots"). `lookdev.toml` in the shader folder names spare values, spare
//! textures and spare switches (`read_spare`). A value or a texture is read
//! through a function of the module `kjk::lookdev`, which is made from the
//! file (`spare_module`). A spare switch is a soft switch whose value is in
//! the look-dev values. So a new value, texture or switch is a shader edit,
//! with no Rust build. A shipped shader may not name a spare slot
//! (`main_shader::spare_slots_in`): what it keeps moves into a real Rust
//! field.

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::shader::Shader;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{Lookdev, SPARE_MODULE, SPARE_TEXTURES};
use main_shader::{SPARE_SWITCHES, SPARE_VALUES, SWITCHES_AT};

/// The spare slots that `lookdev.toml` names.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Spare {
    pub(super) values: Vec<(String, f32)>,
    pub(super) textures: Vec<(String, PathBuf)>,
    pub(super) switches: Vec<(String, bool)>,
}

/// The file that names the spare slots: `lookdev.toml` in the shader folder.
fn spare_file() -> Option<PathBuf> {
    kjk_game::shader_checks::shader_dir().map(|dir| dir.join("lookdev.toml"))
}

/// When the file was written, or `None` without a file.
pub(super) fn spare_written() -> Option<SystemTime> {
    spare_file()
        .and_then(|path| std::fs::metadata(path).ok())
        .and_then(|meta| meta.modified().ok())
}

/// The spare slots as the file names them. No file names none. A file that
/// is not TOML, such as one saved half written, gives `None`, and the spare
/// slots stay as they were.
pub(super) fn read_spare_file() -> Option<Spare> {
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
/// each spare texture. A variant without `LOOKDEV` has no look-dev
/// bindings: there a value reads 0 and a texture reads white. The main
/// pass's variants all have it, so this is for any other link of a module
/// that imports `kjk::lookdev`.
pub(super) fn spare_module(spare: &Spare) -> String {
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
         // build (`crates/game_render/src/lookdev/spare.rs`). A shipped shader may not use this module.\n\
         @if(LOOKDEV) {{\n{read}}}\n@if(!LOOKDEV) {{\n{fallback}}}\n"
    )
}

pub(super) fn module_shader(spare: &Spare) -> Shader {
    Shader::from_wesl(spare_module(spare), "embedded://kjk/lookdev.wesl")
}

/// The spare values and the spare switches' values, at the start of the
/// look-dev values.
pub(super) fn spare_slots(spare: &Spare) -> Vec<f32> {
    let mut slots = vec![0.0f32; SWITCHES_AT + SPARE_SWITCHES];
    for (slot, (_, value)) in slots.iter_mut().zip(&spare.values) {
        *slot = *value;
    }
    for (slot, (_, on)) in slots[SWITCHES_AT..].iter_mut().zip(&spare.switches) {
        *slot = if *on { 1.0 } else { 0.0 };
    }
    slots
}

/// A white picture of one texel, for a spare texture that names none.
pub(super) fn blank_picture() -> Image {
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
pub(super) fn spare_picture(name: &str, path: &Path) -> Option<Image> {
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
pub(super) fn reload_spare(
    mut shaders: ResMut<Assets<Shader>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::material::OdysseyMaterial>>,
    mut lookdev: ResMut<Lookdev>,
) {
    let written = spare_written();
    if written == lookdev.read_at {
        return;
    }
    lookdev.read_at = written;
    let Some(new) = read_spare_file() else {
        return;
    };
    let old = lookdev.spare.clone();
    if new == old {
        return;
    }
    lookdev.set_spare(new.clone());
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
        lookdev
            .rewriter
            .set(Some(super::rewrites(super::wide(), &new)));
        kjk_game::shader_checks::compile_again(&mut shaders, "odyssey.wesl", lookdev.root_defs());
    }
}
