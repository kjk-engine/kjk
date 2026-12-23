//! A mod's own models and `.png` pictures, converted to KOTOR's files.
//!
//! The functions here take the bytes of the files and return the bytes of
//! the converted files, so the game, `kjk mod check` and `kjk mod pack` all
//! convert in the same way. The files of a mod come from another person.
//! Each function therefore checks sizes before it reserves memory, and it
//! refuses a file with a message that says what is wrong.
//!
//! The converted model takes part in the game's rules, so every computer must
//! convert a file to the same bytes. `clippy.toml` forbids the functions of
//! the standard library whose results differ between computers.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use fmt_odyssey::mdl_write::GameTarget;
use fmt_odyssey::texture::PixelFormat;
use fmt_odyssey::tpc_write::{TpcWriteOptions, write_tpc};
use image::{ColorType, DynamicImage, ImageDecoder};

use crate::glb::{GlbDocument, GltfMesh, GltfNode, GltfPrimitive};
use crate::limits::{self, Size};
use crate::mesh_ops::MAX_SKIN_PARTS;
use crate::pack::{PackOptions, PackedModel, pack_in_memory};
use crate::shapes;
use crate::sidecar::{MeshKind, MeshMeta, Sidecar, SidecarError};

/// The version of the conversion. It must go up when a change makes the
/// same source convert to other bytes, so that kept results are made again.
pub const VERSION: u32 = 3;

/// The largest `.glb` and the largest `.png` that kjk reads, in bytes.
pub const MAX_SOURCE_BYTES: u64 = 64 << 20;
/// The largest `.kjkmdl.toml` that kjk reads, in bytes.
pub const MAX_SIDECAR_BYTES: u64 = 2 << 20;
/// The largest `.txi` that kjk reads, in bytes.
pub const MAX_TXI_BYTES: u64 = 64 << 10;
/// The most characters in the name of a model or a texture.
pub const MAX_NAME: usize = 16;

/// The longest side of a picture, in pixels.
const MAX_SIDE: u32 = 8_192;
/// A picture whose sides are at most this long is not compressed. Small
/// icons look bad when they are.
const PLAIN_SIDE: u32 = 128;
/// The longest side of a picture that cannot be compressed.
const MAX_PLAIN_SIDE: u32 = 2_048;
/// The most memory for the parts of a `.png` that are not its pixels, such as
/// its colour profile and its comments, in bytes.
const PICTURE_NOTES: u64 = 32 << 20;
/// The longest name of a model's part that KOTOR's format can hold, less the
/// room for the number that makes a name different from the others.
const PART_NAME: usize = 56;

/// The most materials on one mesh.
const MAX_MATERIALS: usize = 64;

/// The starts of the names of lightsaber hilts.
const HILTS: [&str; 3] = ["w_lghtsbr", "w_shortsbr", "w_dblsbr"];

/// Whether the model `name` is the hilt of a lightsaber.
pub fn is_hilt(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    HILTS.iter().any(|start| name.starts_with(start))
}

/// Checks the name of a model or a texture, which is the name of its file
/// without the ending. The game finds a file only by a name of at most 16
/// lower-case letters, digits and underscores.
pub fn check_name(name: &str) -> Result<(), String> {
    let known = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if name.is_empty() || name.len() > MAX_NAME || !name.chars().all(known) {
        return Err(format!(
            "the name {name:?} does not work in the game. A name has 1 to {MAX_NAME} \
             characters, and each is a lower-case letter, a digit or an underscore"
        ));
    }
    Ok(())
}

/// Whether the `.glb` file `bytes` is a whole model, and not a file that
/// replaces meshes of one of the game's own models. A damaged file is
/// neither.
pub fn is_whole_model(bytes: &[u8]) -> bool {
    GlbDocument::from_bytes(bytes).is_ok_and(|glb| !glb.replaces_meshes())
}

/// The files of one model of a mod.
#[derive(Clone, Copy, Debug)]
pub enum ModelFiles<'a> {
    /// The bytes of the `.glb`, and the text of its `.kjkmdl.toml` when it has
    /// one.
    Glb(&'a [u8], Option<&'a str>),
    /// The text of a `.kjkmdl.toml` that describes the whole model with
    /// `[[shapes]]`.
    Shapes(&'a str),
}

/// Why kjk cannot convert a model or a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// Whether the mistake is in the text file beside the model or picture.
    pub in_side_file: bool,
    /// The line of that text file.
    pub line: Option<usize>,
    pub why: String,
}

impl<T: Into<String>> From<T> for Refusal {
    fn from(why: T) -> Refusal {
        Refusal {
            in_side_file: false,
            line: None,
            why: why.into(),
        }
    }
}

impl From<SidecarError> for Refusal {
    fn from(error: SidecarError) -> Refusal {
        Refusal {
            in_side_file: true,
            line: error.line,
            why: error.why,
        }
    }
}

/// What the conversion of a file came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made<T> {
    Done(T),
    /// The conversion did not start, or it stopped early, because it needs
    /// this much memory in bytes. That is more than it was allowed.
    Needs(u64),
}

impl<T> Made<T> {
    /// The result of a conversion that was allowed any amount of memory.
    pub fn done(self) -> T {
        match self {
            Made::Done(result) => result,
            Made::Needs(bytes) => unreachable!("{bytes} bytes are more than any amount"),
        }
    }
}

/// How much memory it takes to read the text files of a model, in bytes. A
/// value of a list takes two characters in a `.kjkmdl.toml` and about 450
/// bytes in memory. A short name in the JSON part of a `.glb` takes six
/// characters and about 80 bytes.
pub fn reading_memory(files: &ModelFiles) -> u64 {
    const FOR_ANY_MODEL: u64 = 16 << 20;
    const SIDECAR: usize = 256;
    const JSON: usize = 14;
    let bytes = match files {
        ModelFiles::Shapes(text) => text.len() * SIDECAR,
        ModelFiles::Glb(bytes, text) => {
            // The binary part is copied out of the file.
            bytes.len() + GlbDocument::json_bytes(bytes) * JSON + text.map_or(0, str::len) * SIDECAR
        }
    };
    FOR_ANY_MODEL + bytes as u64
}

/// How much memory it takes to convert a model of the size `size` when its
/// files are read, in bytes. The numbers are above what the test
/// `a_conversion_stays_within_its_memory` measures.
fn packing_memory(size: &Size) -> u64 {
    let parts = size.skinned * MAX_SKIN_PARTS;
    let places = (parts * (size.nodes + parts)).min(limits::MAX_BONE_PLACES);
    let bytes = |count: usize, each: usize| count.saturating_mul(each) as u64;
    bytes(size.nodes, 4_096)
        + bytes(size.vertices, 480)
        + bytes(size.indices, 48)
        + bytes(size.keys, 64)
        + bytes(size.joints, 320)
        + bytes(places, 200)
}

/// Converts the model `name` of a mod for `game`. The conversion may use
/// `memory` bytes. The result is `None` when the file is a `.glb` without a
/// sidecar that replaces meshes of one of the game's own models
/// (`kjk export-model`), as the game reads such a file as it is.
pub fn model(
    name: &str,
    files: ModelFiles<'_>,
    game: GameTarget,
    memory: u64,
) -> Result<Made<Option<PackedModel>>, Refusal> {
    let reading = reading_memory(&files);
    if reading > memory {
        return Ok(Made::Needs(reading));
    }
    let (glb, text) = match files {
        ModelFiles::Shapes(text) => (None, Some(text)),
        ModelFiles::Glb(bytes, text) => {
            at_most_bytes(bytes.len(), MAX_SOURCE_BYTES)?;
            let glb = GlbDocument::from_bytes(bytes)
                .map_err(|why| format!("the file is not a whole .glb file: {why}"))?;
            if text.is_none() && glb.replaces_meshes() {
                return Ok(Made::Done(None));
            }
            (Some(glb), text)
        }
    };
    check_name(name)?;
    let sidecar = (text.map(|text| Sidecar::for_mod(text, name, game))).transpose()?;
    let (mut glb, mut sidecar) = match (glb, sidecar) {
        (Some(glb), None) => {
            needs_no_sidecar(name, &glb)?;
            (glb, Sidecar::plain(name, game))
        }
        (Some(glb), Some(sidecar)) if sidecar.shapes.is_empty() => (glb, sidecar),
        (None, Some(sidecar)) if !sidecar.shapes.is_empty() => {
            (shapes::document(name, &sidecar.shapes), sidecar)
        }
        (Some(_), Some(_)) => {
            let why = format!(
                "the file has [[shapes]], and {name}.glb is there too. Both describe the whole \
                 model. Take out the [[shapes]] or the .glb"
            );
            return Err(SidecarError::from(why).into());
        }
        (None, _) => {
            let why = format!(
                "the file {name}.glb is missing. Add it beside this file, or describe the model \
                 in this file with [[shapes]]"
            );
            return Err(SidecarError::from(why).into());
        }
    };
    let drawn = glb.root.nodes.iter().any(|node| node.mesh.is_some());
    let has_saber = |sidecar: &Sidecar| {
        !sidecar.blades.is_empty() || sidecar.meshes.iter().any(|m| m.kind == MeshKind::Saber)
    };
    if !drawn && !has_saber(&sidecar) {
        return Err("the file has no mesh, so there is nothing to draw".into());
    }
    check_sidecar_names(&glb, &sidecar).map_err(|(name, why)| SidecarError {
        line: text.and_then(|text| line_with(text, name)),
        why,
    })?;
    let all = reading + packing_memory(&limits::check(&glb)?);
    if all > memory {
        return Ok(Made::Needs(all));
    }
    split_materials(&mut glb, &mut sidecar)?;
    tidy_names(&mut glb, &mut sidecar);
    let options = PackOptions {
        auto_split_skin: true,
        allow_dangly_fallback: true,
        ..PackOptions::standard()
    };
    let packed = pack_in_memory(&glb, &sidecar, None, &options)?;
    if packed.dangly_fallback_vertices > 0 {
        return Err(Refusal::from(format!(
            "{} vertices of a mesh with kind = \"dangly\" have no value that says how freely \
             they swing. Export the .glb with its vertex colours, or add dangly_curved_rim to \
             the mesh in {name}.kjkmdl.toml",
            packed.dangly_fallback_vertices
        )));
    }
    Ok(Made::Done(Some(packed)))
}

/// Refuses a model without a sidecar when the `.glb` alone does not say
/// enough about it.
fn needs_no_sidecar(name: &str, glb: &GlbDocument) -> Result<(), String> {
    let (what, reason, first_lines) = if is_hilt(name) {
        (
            "a lightsaber's hilt",
            "it says where each blade starts and how long it is",
            "[[blades]]\nstart = [0.0, 0.0, 0.1]\nlength = 1.0\ntexture = \"w_lsabreblue01\"",
        )
    } else if !glb.root.skins.is_empty() {
        (
            "a model with bones",
            "it says what kind of model it is and which of the game's models it moves like",
            "[model]\nclassification = \"character\"\nsupermodel = \"s_female02\"",
        )
    } else if !glb.root.animations.is_empty() {
        (
            "a model with animations",
            "it says what kind of model it is and how long each animation is",
            "[model]\nclassification = \"placeable\"",
        )
    } else {
        return Ok(());
    };
    Err(format!(
        "the file {name}.kjkmdl.toml is missing. It belongs beside {name}.glb. {} needs it, \
         because {reason}. Make the file with a text editor. It can start with these lines:\n\
         {first_lines}",
        capital(what)
    ))
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_else(String::new)
}

/// The number of the first line of a TOML file that sets something to `name`.
fn line_with(text: &str, name: &str) -> Option<usize> {
    let value = format!("{name:?}");
    let sets = |line: &str| {
        let line = line.trim();
        !line.starts_with('#')
            && line
                .split_once('=')
                .is_some_and(|(_, set)| set.contains(&value))
    };
    text.lines().position(sets).map(|at| at + 1)
}

/// Refuses a sidecar that describes a mesh or an animation the `.glb` does
/// not have. The error is the name and a message, which lists the names that
/// the file does have.
fn check_sidecar_names<'a>(
    glb: &GlbDocument,
    sidecar: &'a Sidecar,
) -> Result<(), (&'a str, String)> {
    let meshes: Vec<&str> = (glb.root.nodes.iter())
        .filter(|node| node.mesh.is_some())
        .filter_map(|node| node.name.as_deref())
        .collect();
    let animations: Vec<&str> = (glb.root.animations.iter())
        .filter_map(|animation| animation.name.as_deref())
        .collect();
    let wanted_meshes = (sidecar.meshes.iter())
        .filter(|mesh| mesh.kind != MeshKind::Saber)
        .map(|mesh| mesh.node.as_str());
    let wanted_animations = sidecar.animations.iter().map(|one| one.name.as_str());
    all_known("[[meshes]]", "mesh", wanted_meshes, &meshes)?;
    all_known(
        "[[animations]]",
        "animation",
        wanted_animations,
        &animations,
    )
}

fn all_known<'a>(
    table: &str,
    what: &str,
    mut wanted: impl Iterator<Item = &'a str>,
    known: &[&str],
) -> Result<(), (&'a str, String)> {
    let missing = wanted.find(|name| !known.iter().any(|one| one.eq_ignore_ascii_case(name)));
    let Some(missing) = missing else {
        return Ok(());
    };
    let known = if known.is_empty() {
        format!("The file has no {what} with a name")
    } else {
        let shown: Vec<String> = known
            .iter()
            .take(12)
            .map(|one| format!("{one:?}"))
            .collect();
        let more = if known.len() > shown.len() {
            ", ..."
        } else {
            ""
        };
        format!("The file has {}{more}", shown.join(", "))
    };
    let why =
        format!("{table} names the {what} {missing:?}, which the .glb does not have. {known}");
    Err((missing, why))
}

/// Makes a mesh of its own from the parts of each material of a mesh. A
/// KOTOR mesh has one texture, and a modelling program writes a mesh with two
/// materials as one mesh. A mesh whose texture the sidecar names stays whole.
fn split_materials(glb: &mut GlbDocument, sidecar: &mut Sidecar) -> Result<(), String> {
    // A sidecar with [[nodes]] lists the model's whole tree by name.
    if !sidecar.nodes.is_empty() {
        return Ok(());
    }
    for at in 0..glb.root.nodes.len() {
        let node = &glb.root.nodes[at];
        let Some(mesh) = node.mesh.and_then(|mesh| glb.root.meshes.get(mesh)) else {
            continue;
        };
        let mut by_material: Vec<(Option<usize>, Vec<GltfPrimitive>)> = Vec::new();
        for part in &mesh.primitives {
            match by_material
                .iter_mut()
                .find(|(one, _)| *one == part.material)
            {
                Some((_, parts)) => parts.push(part.clone()),
                None => by_material.push((part.material, vec![part.clone()])),
            }
            limits::at_most("materials on one mesh", by_material.len(), MAX_MATERIALS)?;
        }
        let name = (node.name.clone()).unwrap_or_else(|| format!("node_{at}"));
        let about = (sidecar.meshes.iter())
            .find(|meta| meta.node.eq_ignore_ascii_case(&name))
            .cloned();
        let one_texture = about.as_ref().is_some_and(|meta| !meta.bitmap.is_empty());
        if by_material.len() < 2 || one_texture {
            continue;
        }
        let skin = node.skin;
        glb.root.nodes[at].name = Some(name.clone());
        for (number, (_, primitives)) in (1..).zip(by_material) {
            let mesh = Some(glb.root.meshes.len());
            glb.root.meshes.push(GltfMesh {
                name: None,
                primitives,
                replaces: false,
            });
            if number == 1 {
                glb.root.nodes[at].mesh = mesh;
                continue;
            }
            let child = format!("{name}_{number}");
            sidecar.meshes.extend(about.iter().map(|meta| MeshMeta {
                node: child.clone(),
                ..meta.clone()
            }));
            let place = glb.root.nodes.len();
            glb.root.nodes[at].children.push(place);
            glb.root.nodes.push(GltfNode {
                name: Some(child),
                mesh,
                skin,
                ..GltfNode::default()
            });
            limits::at_most("nodes", glb.root.nodes.len(), limits::MAX_NODES)?;
        }
    }
    Ok(())
}

/// Makes the names of the nodes usable in KOTOR's format, and changes the
/// sidecar to match. A modelling program allows names that the format does
/// not: a node without a name, two nodes with one name, a long name, or a
/// name with letters such as å. The packer finds a mesh by its name, so a mesh
/// whose name is not its own would be lost.
fn tidy_names(glb: &mut GlbDocument, sidecar: &mut Sidecar) {
    // A sidecar with [[nodes]] lists the model's whole tree by name.
    let whole_tree = !sidecar.nodes.is_empty();
    let model = sidecar.model.name.to_ascii_lowercase();
    let mut taken = HashSet::new();
    if !whole_tree {
        taken.insert(model.clone());
        let blades = sidecar.blades.iter().map(|blade| &blade.name);
        let points = sidecar.points.iter().map(|point| &point.name);
        taken.extend(blades.chain(points).map(|name| name.to_ascii_lowercase()));
    }
    let root = lone_root(glb).filter(|&at| glb.root.nodes[at].mesh.is_none());
    let mut renamed: HashMap<String, String> = HashMap::new();
    for (at, node) in glb.root.nodes.iter_mut().enumerate() {
        let old = node.name.take();
        let is_root = root == Some(at)
            && old
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case(&model));
        if is_root || (whole_tree && old.is_some()) {
            node.name = old;
            continue;
        }
        let wanted = old
            .as_deref()
            .map(plain_name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("node_{at}"));
        let mut name = wanted.clone();
        let mut number = 2;
        while !taken.insert(name.to_ascii_lowercase()) {
            name = format!("{wanted}_{number}");
            number += 1;
        }
        if let Some(old) = old {
            renamed
                .entry(old.to_ascii_lowercase())
                .or_insert_with(|| name.clone());
        }
        node.name = Some(name);
    }
    let follow = |name: &mut String| {
        if let Some(new) = renamed.get(&name.to_ascii_lowercase()) {
            name.clone_from(new);
        }
    };
    for mesh in &mut sidecar.meshes {
        follow(&mut mesh.node);
        mesh.reparent.iter_mut().for_each(&follow);
    }
    for animation in &mut sidecar.animations {
        follow(&mut animation.root_name);
    }
}

/// `name` with an underscore for each character that KOTOR's format does not
/// have, and cut to the length it allows.
fn plain_name(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| if c.is_ascii_graphic() { c } else { '_' })
        .take(PART_NAME)
        .collect()
}

/// The only node at the top of the first scene.
fn lone_root(glb: &GlbDocument) -> Option<usize> {
    let scene = glb.root.scenes.first()?;
    match scene.nodes.as_slice() {
        [one] if *one < glb.root.nodes.len() => Some(*one),
        _ => None,
    }
}

/// How much memory it takes to convert the picture `png`, in bytes. `pixels`
/// is the number of its pixels, and `read` is the size of the pixels as the
/// file has them, which have two bytes for each colour in some files.
fn picture_memory(png: &[u8], txi: Option<&str>, pixels: u64, read: u64, color: ColorType) -> u64 {
    let rgba = pixels * 4;
    let reading = match color {
        ColorType::Rgba8 => rgba,
        _ => read + rgba,
    };
    // Each smaller copy of the picture has a quarter of the pixels, and two
    // copies are in memory at the same time as the picture. All copies
    // together have a third more pixels than the picture. The result has at
    // most four bytes for each pixel, and one when it is compressed.
    let most_plain = u64::from(MAX_PLAIN_SIDE) * u64::from(MAX_PLAIN_SIDE);
    let each = if pixels > most_plain { 1 } else { 4 };
    let writing = rgba + rgba / 4 + rgba / 16 + pixels * each * 4 / 3;
    let text = txi.map_or(0, str::len) as u64;
    png.len() as u64 + PICTURE_NOTES + reading.max(writing) + text * 2
}

/// Converts the `.png` picture `name` of a mod to a `.tpc`. `txi` is the text
/// of the `.txi` beside it, when it has one. The conversion may use `memory`
/// bytes.
///
/// A picture without see-through parts becomes DXT1, and one with them
/// becomes DXT5. A small picture, or one whose sides are not a multiple of
/// four, is kept without compression.
pub fn picture(
    name: &str,
    png: &[u8],
    txi: Option<&str>,
    memory: u64,
) -> Result<Made<Vec<u8>>, Refusal> {
    at_most_bytes(png.len(), MAX_SOURCE_BYTES)?;
    check_name(name)?;
    let damaged = |why: image::ImageError| format!("the file is not a whole .png picture: {why}");
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(PICTURE_NOTES);
    let mut reader = image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
    reader.limits(limits);
    // This reads the parts of the file before the pixels.
    let decoder = reader.into_decoder().map_err(damaged)?;
    let (wide, high) = decoder.dimensions();
    let longest = wide.max(high);
    let in_blocks = wide.is_multiple_of(4) && high.is_multiple_of(4);
    if longest > MAX_PLAIN_SIDE && !in_blocks {
        return Err(format!(
            "the picture has {wide} x {high} pixels. A picture larger than \
             {MAX_PLAIN_SIDE} x {MAX_PLAIN_SIDE} must have sides that are a multiple of 4"
        )
        .into());
    }
    if longest > MAX_SIDE {
        return Err(format!(
            "the picture has {wide} x {high} pixels. A side has at most {MAX_SIDE} pixels"
        )
        .into());
    }
    let pixels = u64::from(wide) * u64::from(high);
    let needed = picture_memory(
        png,
        txi,
        pixels,
        decoder.total_bytes(),
        decoder.color_type(),
    );
    if needed > memory {
        return Ok(Made::Needs(needed));
    }
    let rgba = DynamicImage::from_decoder(decoder)
        .map_err(damaged)?
        .into_rgba8();
    let plain = longest <= PLAIN_SIDE || !in_blocks;
    let opaque = rgba.pixels().all(|pixel| pixel.0[3] == u8::MAX);
    let format = match (plain, opaque) {
        (true, true) => PixelFormat::Rgb8,
        (true, false) => PixelFormat::Rgba8,
        (false, true) => PixelFormat::Dxt1,
        (false, false) => PixelFormat::Dxt5,
    };
    let options = TpcWriteOptions {
        mipmaps: true,
        txi: txi.and_then(|text| {
            let text = text.trim();
            (!text.is_empty()).then(|| format!("{text}\n"))
        }),
        ..TpcWriteOptions::new(format)
    };
    let written = write_tpc(wide as usize, high as usize, rgba.as_raw(), &options);
    written
        .map(Made::Done)
        .map_err(|why| why.to_string().into())
}

fn at_most_bytes(size: usize, most: u64) -> Result<(), String> {
    if size as u64 <= most {
        return Ok(());
    }
    Err(format!(
        "the file is {} MB large. kjk reads at most {} MB",
        size >> 20,
        most >> 20
    ))
}
