//! A level's rooms as the tools read them: every mesh's triangles in game
//! space, its texture's mean colour, how far its clips move it, and the
//! walkable floors.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use asset_odyssey::module::ModuleIr;
use bevy::math::{Mat4, Vec2, Vec3};
use kjk_game::modules::ResolverSource;
use kjk_game::profile::LoadedProfile;
use vfs::Discovery;

pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// The texel at `uv`, repeated beyond 0 to 1.
    pub fn at(&self, uv: Vec2) -> [u8; 4] {
        let texel = |v: f32, side: u32| ((v.rem_euclid(1.0) * side as f32) as u32).min(side - 1);
        let (x, y) = (texel(uv.x, self.width), texel(uv.y, self.height));
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    fn mean(&self) -> [u8; 3] {
        let mut sum = [0u64; 3];
        let mut count = 0u64;
        for texel in self.rgba.chunks_exact(4).filter(|texel| texel[3] > 127) {
            for (sum, value) in sum.iter_mut().zip(texel) {
                *sum += u64::from(*value);
            }
            count += 1;
        }
        sum.map(|sum| (sum / count.max(1)) as u8)
    }
}

/// How a clip of the room moves a mesh.
#[derive(Clone, Debug)]
pub struct Moves {
    pub clip: String,
    pub seconds: f32,
    /// The box that its places lie in, over the whole clip.
    pub low: Vec3,
    pub high: Vec3,
}

pub struct Mesh {
    pub node: String,
    pub texture: Option<String>,
    pub mean: [u8; 3],
    pub picture: Option<Arc<Picture>>,
    pub triangles: Vec<[Vec3; 3]>,
    pub uvs: Vec<[Vec2; 3]>,
    pub moves: Option<Moves>,
    pub low: Vec3,
    pub high: Vec3,
}

pub struct Room {
    pub name: String,
    pub floor: Vec<[Vec3; 3]>,
    pub meshes: Vec<Mesh>,
}

pub struct Area {
    pub game: String,
    pub module: String,
    pub entry: Vec3,
    /// The bearing the module's entry faces.
    pub entry_bearing: f32,
    pub rooms: Vec<Room>,
}

/// A mesh moves when its clip takes it farther than this from its rest.
const MOVES_M: f32 = 1.0;

/// Reads `module` of `game` (`k1` or `tsl`), with `profile`'s mods or as the
/// original.
pub fn load(
    discovery: &Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
) -> Result<Area, String> {
    let key = vfs::Game::from_key(game)
        .filter(|key| *key != vfs::Game::JediAcademy)
        .ok_or("use k1 or tsl")?;
    if let Some(loaded) = profile
        && loaded.profile.game != key
    {
        return Err(format!("the profile is not one of {game}"));
    }
    let install = match profile {
        Some(loaded) => kjk_game::installs::open_with_profile(discovery, key, loaded, None)?,
        None => kjk_game::installs::open(discovery, key)?,
    };
    let resolver = install.resolver(Some(module))?;
    let ir = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|refusal| format!("{module}: {refusal:?}"))?;
    let read = kjk_game::viewer::module_rooms(discovery, game, module, profile)?;
    let rooms = rooms(&read.rooms, &read.models, &read.area_data, &|name| {
        picture_of(&kjk_game::viewer::texture(&resolver, name)?).map(Arc::new)
    })?;
    Ok(Area {
        game: game.into(),
        module: module.to_ascii_lowercase(),
        entry: Vec3::from_array(ir.entry_position),
        entry_bearing: crate::bearing(Vec2::from_array(ir.entry_direction)),
        rooms,
    })
}

/// The rooms `views`, drawn by `models`, with the textures that `picture`
/// gives.
pub fn rooms(
    views: &[kjk_game::viewer::RoomView],
    models: &[kjk_game::viewer::Placed],
    area_data: &kjk_game::area_data::AreaData,
    picture: &dyn Fn(&str) -> Option<Arc<Picture>>,
) -> Result<Vec<Room>, String> {
    let mut pictures: BTreeMap<String, Option<Arc<Picture>>> = BTreeMap::new();
    let mut rooms = Vec::new();
    for room in views {
        if let Some(why) = &room.floor_error {
            return Err(why.clone());
        }
        let mut meshes = Vec::new();
        if let Some(placed) = room.model.map(|index| &models[index]) {
            let replaced = kjk_game::replacement::draw_meshes(area_data, &placed.ir, true);
            let rest = kjk_game::scene::node_rest_transforms(&placed.ir.nodes);
            let frame = kjk_game::scene::placement(placed);
            for part in replaced.as_deref().unwrap_or(&placed.ir.meshes) {
                if part.indices.is_empty() || part.alpha <= 0.0 {
                    continue;
                }
                let to_game = frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);
                let corners: Vec<Vec3> = (part.positions.iter())
                    .map(|&p| to_game.transform_point3(Vec3::from_array(p)))
                    .collect();
                let picture = part.texture.as_ref().and_then(|name| {
                    (pictures.entry(name.clone()))
                        .or_insert_with(|| picture(name))
                        .clone()
                });
                let uv = |i: u32| {
                    (part.uv1.get(i as usize)).map_or(Vec2::ZERO, |uv| Vec2::from_array(*uv))
                };
                let faces = || part.indices.chunks_exact(3);
                let (low, high) = (corners.iter())
                    .fold((Vec3::MAX, Vec3::MIN), |(l, h), &p| (l.min(p), h.max(p)));
                meshes.push(Mesh {
                    node: (placed.ir.nodes.get(part.node))
                        .map_or(String::new(), |node| node.name.to_ascii_lowercase()),
                    texture: part.texture.clone(),
                    mean: picture.as_ref().map_or([128; 3], |picture| picture.mean()),
                    picture,
                    triangles: faces()
                        .map(|f| [f[0], f[1], f[2]].map(|i| corners[i as usize]))
                        .collect(),
                    uvs: faces().map(|f| [uv(f[0]), uv(f[1]), uv(f[2])]).collect(),
                    moves: moves(&placed.ir, part.node, frame, &rest),
                    low,
                    high,
                });
            }
        }
        rooms.push(Room {
            name: room.name.to_ascii_lowercase(),
            floor: (room.floor.iter())
                .map(|corners| corners.map(Vec3::from_array))
                .collect(),
            meshes,
        });
    }
    Ok(rooms)
}

fn picture_of(texture: &asset_odyssey::texture::TextureIr) -> Option<Picture> {
    let decoded = texture.decoded();
    if decoded.encoding != asset_odyssey::texture::Encoding::Rgba8 {
        return None;
    }
    let rgba = decoded.mips.first()?.clone();
    let texels = (decoded.width * decoded.height) as usize;
    (texels > 0 && rgba.len() == texels * 4).then_some(Picture {
        width: decoded.width,
        height: decoded.height,
        rgba,
    })
}

/// The widest movement that one of the room's clips gives `node`, through
/// the keys of the node and of the nodes above it. Turns are left out.
fn moves(ir: &ModelIr, node: usize, frame: Mat4, rest: &[Mat4]) -> Option<Moves> {
    let mut widest: Option<Moves> = None;
    let mut above = Some(node);
    for _ in 0..ir.nodes.len() {
        let Some(at) = above else { break };
        let Some(this) = ir.nodes.get(at) else { break };
        let parent = this.parent.and_then(|p| rest.get(p)).copied();
        let to_game = frame * parent.unwrap_or(Mat4::IDENTITY);
        for clip in &ir.animations {
            let Some(track) =
                (clip.tracks.iter()).find(|track| track.node.eq_ignore_ascii_case(&this.name))
            else {
                continue;
            };
            let stands = Vec3::from_array(this.translation);
            let (low, high) = (track.positions.iter())
                .map(|(_, offset)| to_game.transform_point3(stands + Vec3::from_array(*offset)))
                .fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
            let reach = |m: &Moves| m.low.distance(m.high);
            let found = Moves {
                clip: clip.name.to_ascii_lowercase(),
                seconds: clip.length,
                low,
                high,
            };
            if !track.positions.is_empty()
                && reach(&found) > MOVES_M
                && widest.as_ref().is_none_or(|had| reach(had) < reach(&found))
            {
                widest = Some(found);
            }
        }
        above = this.parent.filter(|p| *p != at);
    }
    widest
}
