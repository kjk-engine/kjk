//! The stones, slabs and roots that the floor shape bake placed as meshes
//! (`floor_pieces`), as one model of the area.
//!
//! The bake writes every piece's place into `ground/<area>.pieces.placed.toml`,
//! with the meshes it may use. When the area loads, each mesh's OBJ file and
//! pictures are read, every piece of it is set where the bake put it, and
//! all the pieces of one mesh become one mesh of the model, in the game's
//! space. Its texture is named `PREFIX` and the mesh's name, with a normal
//! map (`_n`) and a roughness and occlusion map (`_rm`) beside it.
//!
//! The spawn draws these meshes through the rock walls' path with their own
//! texture as the rock (`OdysseyMaterial::own_surface`). Each corner
//! carries how far it stands over the floor under its piece, so the piece's
//! foot takes the floor's own surface and its top takes the rock's moss.
//! With no placed file, nothing is added and the area draws as before.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::{Encoding, TextureIr};
use bevy::math::{Quat, Vec3};

use crate::floor_pieces::{Placed, read_obj};

/// The start of every texture name of the pieces' meshes.
pub const PREFIX: &str = "kjkpiece_";

/// The name of the pieces' model.
pub const MODEL: &str = "kjk_ground_pieces";

/// What the spawn asks of the pieces beside their model and textures
/// (`Built`): how far each mesh's corners are from the floor.
#[derive(Debug)]
pub struct GroundStones {
    /// By texture name and first corner: how far each corner of a mesh is
    /// from the floor (`contact_of`).
    contact: HashMap<(String, [u32; 3]), Vec<f32>>,
    /// How many pieces, and how many triangles in all.
    pub pieces: usize,
    pub triangles: usize,
}

/// The pieces as the area's loader takes them. The scene owns the model and
/// the textures, which are hundreds of megabytes, so neither is held twice.
pub struct Built {
    pub stones: GroundStones,
    pub model: ModelIr,
    pub textures: Vec<(String, TextureIr)>,
}

impl GroundStones {
    /// Whether `texture` is one of the pieces' textures.
    pub fn is_piece(texture: &str) -> bool {
        texture.starts_with(PREFIX)
    }

    /// The tangents of the model's mesh with `texture` and `positions`, one
    /// a corner, whose `w` is how far the corner is from the floor.
    pub fn contact(&self, texture: &str, positions: &[[f32; 3]]) -> Option<Vec<[f32; 4]>> {
        let first = positions.first()?.map(f32::to_bits);
        let contact = self.contact.get(&(texture.to_owned(), first))?;
        (contact.len() == positions.len())
            .then(|| contact.iter().map(|&w| [1.0, 0.0, 0.0, w]).collect())
    }
}

/// Takes what only the spawn reads of `scene`'s pieces: their corners, their
/// triangles, their pictures and how far they are from the floor. The graphics
/// card holds all of it by then. The meshes themselves stay in the model, with
/// nothing in them, so that a mesh's place in its list still names it. The
/// caller drops what this returns on another thread.
pub fn take_drawn(scene: &mut crate::viewer::LoadedScene) -> impl Send + use<> {
    let mut meshes = Vec::new();
    for placed in (scene.models.iter_mut()).filter(|placed| placed.ir.name == MODEL) {
        for mesh in &mut placed.ir.meshes {
            meshes.push((
                std::mem::take(&mut mesh.positions),
                std::mem::take(&mut mesh.normals),
                std::mem::take(&mut mesh.uv1),
                std::mem::take(&mut mesh.uv2),
                std::mem::take(&mut mesh.indices),
            ));
        }
    }
    let pixels: Vec<_> = (scene.textures.iter_mut())
        .filter(|(name, _)| GroundStones::is_piece(name))
        .map(|(_, texture)| crate::viewer::take_texture_pixels(texture))
        .collect();
    let stones = scene.builds.shared::<GroundStones>();
    scene.builds.remove::<GroundStones>();
    (meshes, pixels, stones)
}

/// The side in metres of the square tiles each mesh's pieces are merged
/// in: one merged mesh over all of an area's pieces could pass the largest
/// buffer a graphics card takes (wgpu's default is 256 MiB), and a tile out
/// of view is not drawn.
const TILE_M: f32 = 16.0;

/// `contact` as the rock wall's shader reads it (`wall_surface`): its foot
/// is all floor under a contact of 0.45, and none over 0.78. A corner
/// `height` metres over the floor is all floor up to `foot[0]` and none
/// from `foot[1]`.
fn contact_of(height: f32, foot: [f32; 2]) -> f32 {
    let span = (foot[1] - foot[0]).max(0.002);
    (0.45 + (height - foot[0]) / span * 0.33).clamp(0.0, 1.0)
}

/// A picture as a texture, its mipmaps made by halving.
fn picture(path: &Path, grey: bool) -> Result<image::RgbaImage, String> {
    let picture = image::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(if grey {
        image::DynamicImage::ImageLuma8(picture.to_luma8()).to_rgba8()
    } else {
        picture.to_rgba8()
    })
}

fn texture_of(rgba: image::RgbaImage) -> TextureIr {
    let (w, h) = rgba.dimensions();
    let mut mips = vec![rgba.clone().into_raw()];
    // Each level the mean of four texels of the one above.
    let mut level = rgba;
    while level.width() > 1 || level.height() > 1 {
        let (lw, lh) = ((level.width() / 2).max(1), (level.height() / 2).max(1));
        let above = &level;
        let next = image::RgbaImage::from_fn(lw, lh, |x, y| {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = above.get_pixel(
                    (2 * x + dx).min(above.width() - 1),
                    (2 * y + dy).min(above.height() - 1),
                );
                for c in 0..4 {
                    sum[c] += u32::from(p[c]);
                }
            }
            image::Rgba(sum.map(|v| ((v + 2) / 4) as u8))
        });
        mips.push(next.as_raw().clone());
        level = next;
    }
    TextureIr {
        width: w,
        height: h,
        encoding: Encoding::Rgba8,
        mips,
        cube: false,
        frames: 1,
        facts: Default::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

/// The pieces of `placed`, whose files lie under `folder` (the mod folder's
/// `ground` folder).
pub fn build(placed: &Placed, folder: &Path) -> Result<Built, String> {
    let mut meshes = Vec::new();
    let mut textures = Vec::new();
    let mut contact = HashMap::new();
    let mut by_mesh: BTreeMap<&str, BTreeMap<[i32; 2], Vec<usize>>> = BTreeMap::new();
    for (i, piece) in placed.piece.iter().enumerate() {
        let tile = [
            (piece.floor[0] / TILE_M).floor() as i32,
            (piece.floor[1] / TILE_M).floor() as i32,
        ];
        by_mesh
            .entry(piece.mesh.as_str())
            .or_default()
            .entry(tile)
            .or_default()
            .push(i);
    }
    let mut triangles = 0;
    for (name, tiles) in by_mesh {
        let Some(files) = placed.meshes.iter().find(|m| m.name == name) else {
            return Err(format!(
                "the placed pieces name a mesh `{name}` that the file does not list"
            ));
        };
        let obj = read_obj(&folder.join(&files.obj))?;
        let texture = format!("{PREFIX}{}", name.to_ascii_lowercase());
        for pieces in tiles.values() {
            let mut mesh = MeshIr {
                node: 0,
                positions: Vec::new(),
                normals: Vec::new(),
                uv1: Vec::new(),
                uv2: Vec::new(),
                indices: Vec::new(),
                texture: Some(texture.clone()),
                lightmap: None,
                transparency_hint: 0,
                skinned: false,
                shadow: true,
                self_illum: [0.0; 3],
                alpha: 1.0,
                ambient: [1.0; 3],
                diffuse: [1.0; 3],
                uv_scroll: None,
                skin: None,
                dangly: None,
                referenced: false,
            };
            let mut contacts = Vec::new();
            for &i in pieces {
                let piece = &placed.piece[i];
                let turn = Quat::from_array(piece.turn).normalize();
                let at = Vec3::from_array(piece.at);
                let floor = Vec3::from_array(piece.floor);
                let up = Vec3::from_array(piece.floor_up).normalize_or(Vec3::Z);
                let base = mesh.positions.len() as u32;
                for (k, p) in obj.positions.iter().enumerate() {
                    let world = at + turn * (Vec3::from_array(*p) * piece.scale);
                    mesh.positions.push(world.to_array());
                    let n = turn * Vec3::from_array(obj.normals[k]);
                    mesh.normals.push(n.normalize_or(Vec3::Z).to_array());
                    // KOTOR's texture rows run down the picture.
                    let [u, v] = obj.uvs[k];
                    mesh.uv1.push([u, 1.0 - v]);
                    let over = (world - floor).dot(up);
                    contacts.push(contact_of(over, piece.foot_m));
                }
                mesh.indices.extend(obj.indices.iter().map(|&i| base + i));
                triangles += obj.indices.len() / 3;
            }
            if let Some(first) = mesh.positions.first() {
                contact.insert((texture.clone(), first.map(f32::to_bits)), contacts);
                meshes.push(mesh);
            }
        }
        // The colour, then the normal map, then roughness in red and
        // occlusion in blue, as a `_rm` map has them.
        textures.push((
            texture.clone(),
            texture_of(picture(&folder.join(&files.picture), false)?),
        ));
        if let Some(normal) = &files.normal {
            let mut n = picture(&folder.join(normal), false)?;
            for px in n.pixels_mut() {
                px[3] = 255;
            }
            textures.push((format!("{texture}_n"), texture_of(n)));
        }
        if files.roughness.is_some() || files.occlusion.is_some() {
            let rough = files
                .roughness
                .as_ref()
                .map(|r| picture(&folder.join(r), true))
                .transpose()?;
            let occ = files
                .occlusion
                .as_ref()
                .map(|o| picture(&folder.join(o), true))
                .transpose()?;
            let (w, h) = rough
                .as_ref()
                .or(occ.as_ref())
                .map_or((1, 1), image::RgbaImage::dimensions);
            let fit = |p: Option<image::RgbaImage>| {
                p.map(|p| {
                    if p.dimensions() == (w, h) {
                        p
                    } else {
                        image::imageops::resize(&p, w, h, image::imageops::FilterType::Triangle)
                    }
                })
            };
            let (rough, occ) = (fit(rough), fit(occ));
            let rm = image::RgbaImage::from_fn(w, h, |x, y| {
                let r = rough.as_ref().map_or(200, |p| p.get_pixel(x, y)[0]);
                let o = occ.as_ref().map_or(255, |p| p.get_pixel(x, y)[0]);
                image::Rgba([r, 0, o, 255])
            });
            textures.push((format!("{texture}_rm"), texture_of(rm)));
        }
    }
    let model = ModelIr {
        id: 0,
        name: MODEL.into(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: MODEL.into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes,
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
    };
    Ok(Built {
        stones: GroundStones {
            contact,
            pieces: placed.piece.len(),
            triangles,
        },
        model,
        textures,
    })
}
