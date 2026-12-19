//! What an impostor kind is baked from (`impostor`): its source's meshes
//! and textures, read as kjk draws them. A room's meshes come with a mod's
//! replacement of the room in their place (`replacement`), and a texture
//! with a mod's file in its place, so the bake matches the model as the
//! game draws it.

use std::path::Path;
use std::sync::Arc;

use bevy::math::{Mat4, Vec3};
use fmt_odyssey::texture::texture_txi;
use vfs::Discovery;
use vfs::resolver::Resolver;

use crate::impostor::{BakeMesh, KindFile, Picture, Source};

/// A kind's source, ready to bake.
pub struct Sources {
    pub meshes: Vec<BakeMesh>,
    /// The textures and lightmaps read, in lower case.
    pub textures: Vec<String>,
    /// Where the pivot stands in the source (game space).
    pub pivot: Vec3,
    /// The meshes taken, each `room/node (texture, triangles)`, for the
    /// command's report.
    pub taken: Vec<String>,
}

/// Reads the meshes of `kind`'s source from the install of `game` (`k1` or
/// `tsl`) with `profile`'s mods.
pub fn sources(
    discovery: &Discovery,
    game: &str,
    kind: &KindFile,
    profile: Option<&crate::profile::LoadedProfile>,
) -> Result<Sources, String> {
    let game_key = vfs::Game::from_key(game)
        .filter(|g| *g != vfs::Game::JediAcademy)
        .ok_or("use k1 or tsl")?;
    let install = match profile.filter(|loaded| loaded.profile.game == game_key) {
        Some(loaded) => crate::installs::open_with_profile(discovery, game_key, loaded, None)?,
        None => crate::installs::open(discovery, game_key)?,
    };
    match &kind.kind.source {
        Source::Room {
            module,
            room,
            reach_m,
            ..
        } => {
            let resolver = install.resolver(Some(module))?;
            let area = crate::viewer::module_rooms(discovery, game, module, profile)?;
            let placed = area
                .rooms
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case(room))
                .and_then(|r| r.model)
                .map(|index| &area.models[index])
                .ok_or_else(|| format!("{module} has no room {room}"))?;
            let replaced = crate::replacement::draw_meshes(&area.area_data, &placed.ir, true);
            let drawn = replaced.as_deref().unwrap_or(&placed.ir.meshes);
            let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
            let frame = crate::scene::placement(placed);
            let node_of = |part: &asset_odyssey::model::MeshIr| {
                placed
                    .ir
                    .nodes
                    .get(part.node)
                    .map_or(String::new(), |n| n.name.to_ascii_lowercase())
            };
            let to_game = |part: &asset_odyssey::model::MeshIr| {
                frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY)
            };
            let pivot = drawn
                .iter()
                .find(|part| kind.kind.is_pivot(&node_of(part)) && !part.indices.is_empty())
                .ok_or_else(|| format!("no mesh of {room} is the pivot of {}", kind.kind.name))?;
            let foot = foot_of(pivot, to_game(pivot));
            let mut textures = Textures::new(&resolver);
            let mut meshes = Vec::new();
            let mut taken = Vec::new();
            for part in drawn {
                let node = node_of(part);
                if part.indices.is_empty() || !kind.kind.takes_mesh(&node) {
                    continue;
                }
                let to_game = to_game(part);
                let positions: Vec<Vec3> = part
                    .positions
                    .iter()
                    .map(|&p| to_game.transform_point3(Vec3::from_array(p)))
                    .collect();
                let (low, high) = positions
                    .iter()
                    .fold((Vec3::MAX, Vec3::MIN), |(l, h), &p| (l.min(p), h.max(p)));
                let middle = (low + high) * 0.5;
                if (middle.truncate() - foot.truncate()).length() > *reach_m {
                    continue;
                }
                let normals = part
                    .normals
                    .iter()
                    .map(|&n| {
                        to_game
                            .transform_vector3(Vec3::from_array(n))
                            .normalize_or(Vec3::Z)
                    })
                    .collect();
                let (texture, cut_out) = textures.colour(part.texture.as_deref());
                let lightmap = if kind.kind.lightmap && part.uv2.len() == part.positions.len() {
                    textures.lightmap(part.lightmap.as_deref(), kind.kind.lightmap_floor)
                } else {
                    None
                };
                taken.push(format!(
                    "{room}/{node} ({}, {} triangles)",
                    part.texture.as_deref().unwrap_or("no texture"),
                    part.indices.len() / 3
                ));
                meshes.push(BakeMesh {
                    positions: positions.into_iter().map(|p| p - foot).collect(),
                    normals,
                    uv1: part.uv1.clone(),
                    uv2: part.uv2.clone(),
                    indices: part.indices.clone(),
                    texture,
                    lightmap,
                    cut_out,
                });
            }
            if meshes.is_empty() {
                return Err(format!("no mesh of {room} is taken by {}", kind.kind.name));
            }
            Ok(Sources {
                meshes,
                textures: textures.names(),
                pivot: foot,
                taken,
            })
        }
        Source::Model { path } => {
            let file = kind.root.join(path);
            let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let glb = crate::model_glb::read_glb(&bytes)
                .map_err(|why| format!("{}: {why}", file.display()))?;
            let resolver = install.resolver(None)?;
            let mut textures = Textures::new(&resolver);
            textures.beside = file.parent().map(Path::to_path_buf);
            let low_z = glb
                .iter()
                .flat_map(|m| m.positions.iter())
                .map(|p| p[2])
                .fold(f32::MAX, f32::min);
            let mut meshes = Vec::new();
            let mut taken = Vec::new();
            for mesh in &glb {
                let (texture_name, lightmap_name) = mesh
                    .material
                    .split_once('|')
                    .unwrap_or((&mesh.material, ""));
                let (texture, cut_out) =
                    textures.colour((!texture_name.is_empty()).then_some(texture_name));
                let lightmap = if kind.kind.lightmap && mesh.uv2.len() == mesh.positions.len() {
                    textures.lightmap(
                        (!lightmap_name.is_empty()).then_some(lightmap_name),
                        kind.kind.lightmap_floor,
                    )
                } else {
                    None
                };
                taken.push(format!(
                    "{path}/{} ({texture_name}, {} triangles)",
                    mesh.name,
                    mesh.indices.len() / 3
                ));
                meshes.push(BakeMesh {
                    positions: mesh
                        .positions
                        .iter()
                        .map(|&p| Vec3::new(p[0], p[1], p[2] - low_z))
                        .collect(),
                    normals: mesh.normals.iter().map(|&n| Vec3::from_array(n)).collect(),
                    uv1: mesh.uv1.clone(),
                    uv2: mesh.uv2.clone(),
                    indices: mesh.indices.clone(),
                    texture,
                    lightmap,
                    cut_out,
                });
            }
            Ok(Sources {
                meshes,
                textures: textures.names(),
                pivot: Vec3::new(0.0, 0.0, low_z),
                taken,
            })
        }
    }
}

/// The pivot of a mesh in the game's space: the middle of its lowest ring
/// of corners (those within 0.3 m of its lowest point), at that lowest point.
fn foot_of(part: &asset_odyssey::model::MeshIr, to_game: Mat4) -> Vec3 {
    let points: Vec<Vec3> = part
        .positions
        .iter()
        .map(|&p| to_game.transform_point3(Vec3::from_array(p)))
        .collect();
    let low = points.iter().map(|p| p.z).fold(f32::MAX, f32::min);
    let ring: Vec<&Vec3> = points.iter().filter(|p| p.z < low + 0.3).collect();
    let middle = ring.iter().fold(Vec3::ZERO, |sum, p| sum + **p) / ring.len().max(1) as f32;
    Vec3::new(middle.x, middle.y, low)
}

/// The textures a bake reads, each once.
struct Textures<'a> {
    resolver: &'a Resolver,
    /// A folder to look in first for `<texture>.png`, the model's own.
    beside: Option<std::path::PathBuf>,
    read: std::collections::BTreeMap<String, Option<(Arc<Picture>, bool)>>,
}

impl<'a> Textures<'a> {
    fn new(resolver: &'a Resolver) -> Textures<'a> {
        Textures {
            resolver,
            beside: None,
            read: Default::default(),
        }
    }

    fn names(&self) -> Vec<String> {
        self.read.keys().cloned().collect()
    }

    /// The picture of texture `name`, and whether its alpha cuts holes in
    /// it as KOTOR's alpha test does.
    fn colour(&mut self, name: Option<&str>) -> (Option<Arc<Picture>>, bool) {
        let Some(name) = name.map(str::to_ascii_lowercase) else {
            return (None, false);
        };
        let entry = self.read.entry(name.clone()).or_insert_with(|| {
            if let Some(png) = self.beside.as_ref().map(|d| d.join(format!("{name}.png")))
                && let Ok(image) = image::open(&png)
            {
                let image = image.to_rgba8();
                let cut = image.pixels().any(|p| p[3] < 250);
                return Some((
                    Arc::new(Picture {
                        width: image.width(),
                        height: image.height(),
                        rgba: image.into_raw(),
                    }),
                    cut,
                ));
            }
            let texture = crate::viewer::texture(self.resolver, &name)?;
            let cut = self.resolver.texture(&name).is_some_and(|parsed| {
                let txi = texture_txi(Some(&parsed), |restype| self.resolver.read(&name, restype));
                let facts = asset_odyssey::texture::TextureFacts::from_txi(
                    txi.as_ref().unwrap_or(&parsed.txi),
                    parsed.has_alpha(),
                );
                facts.alpha && facts.envmap.is_none() && facts.bumpmap.is_none()
            });
            picture_of(&texture).map(|p| (Arc::new(p), cut))
        });
        match entry {
            Some((picture, cut)) => (Some(picture.clone()), *cut),
            None => (None, false),
        }
    }

    /// The lightmap `name`, no texel of it darker than `floor`.
    fn lightmap(&mut self, name: Option<&str>, floor: f32) -> Option<Arc<Picture>> {
        let name = name?.to_ascii_lowercase();
        let resolver = self.resolver;
        let least = (floor * 255.0).round() as u8;
        self.read
            .entry(name.clone())
            .or_insert_with(|| {
                let texture = crate::viewer::texture(resolver, &name)?;
                picture_of(&texture).map(|mut p| {
                    for texel in p.rgba.chunks_mut(4) {
                        for channel in &mut texel[..3] {
                            *channel = (*channel).max(least);
                        }
                    }
                    (Arc::new(p), false)
                })
            })
            .as_ref()
            .map(|(p, _)| p.clone())
    }
}

/// The first level of `texture` as 8-bit RGBA, or none for a texture stored
/// another way (such as a baked HDR lightmap).
fn picture_of(texture: &asset_odyssey::texture::TextureIr) -> Option<Picture> {
    let decoded = texture.decoded();
    if decoded.encoding != asset_odyssey::texture::Encoding::Rgba8 {
        return None;
    }
    let rgba = decoded.mips.first()?.clone();
    (rgba.len() == (decoded.width * decoded.height * 4) as usize).then_some(Picture {
        width: decoded.width,
        height: decoded.height,
        rgba,
    })
}
