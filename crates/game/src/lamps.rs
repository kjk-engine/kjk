//! Lamps placed by hand (`level_data::area::Lamp`): models of the game drawn
//! where an area had no lamp, so the lighting of a level can be reworked with
//! new fittings and not only with invisible lights.
//!
//! A lamp is a whole model (a placeable's lamp) or one mesh of a model (a
//! light mesh, such as a ceiling panel of a room). Every scene of a module
//! draws its area's lamps (`place`, from `viewer::module_scene`). The fitted
//! lights then light a lamp's glowing meshes as they light a fitting of the
//! area's own (`fitted_lights`), by the kind its texture names.
//!
//! Under Classic lighting, both built-in lamps and mod lamps stay off
//! (decision D23). Under Enhanced lighting, a mod's `[[lamp]]` entries add to
//! the built-in lamps of `data/lights/fittings.toml`, unless the mod sets
//! `own_lights = true`, which turns off the built-in lamps first.
//!
//! A light mesh drops the lightmap of the room it was taken from, which was
//! baked for another place. It is lit at runtime as a placeable is. A light
//! mesh that does not glow in its model's files (a room's lamp that its
//! lightmap alone made bright) is set to glow fully, so it looks lit. No
//! lamp casts a shadow, so its own mesh never darkens its light. A lamp is
//! not solid.

use std::collections::BTreeMap;

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use bevy::math::Vec3;
use level_data::area::{Fixture, Lamp};
use vfs::Game;
use vfs::resolver::Resolver;

use crate::level_data::LevelData;
use crate::scene::to_mat4;
use crate::viewer::Placed;

/// The built-in lights' table, which names the lamps of the areas that come
/// with none of their own (`[[lamp]]`) as well as the fitted lights' placed
/// lights (`fitted_lights`).
pub const FITTINGS: &str = include_str!("../../../data/lights/fittings.toml");

/// The built-in lamps of `FITTINGS`, read once.
fn built_in() -> &'static BuiltInLamps {
    static READ: std::sync::OnceLock<BuiltInLamps> = std::sync::OnceLock::new();
    READ.get_or_init(|| BuiltInLamps::read(FITTINGS))
}

/// Built-in `[[lamp]]` tables read once from `data/lights/fittings.toml`,
/// keyed by `(game_lower, module_lower)`.
#[derive(Debug, Clone, Default)]
pub(crate) struct BuiltInLamps(BTreeMap<(String, String), Vec<Lamp>>);

impl BuiltInLamps {
    pub(crate) fn read(text: &str) -> Self {
        let mut by_area: BTreeMap<(String, String), Vec<Lamp>> = BTreeMap::new();
        let Ok(doc) = toml_edit::Document::parse(text) else {
            return Self::default();
        };
        let Some(tables) = doc
            .get("lamp")
            .and_then(toml_edit::Item::as_array_of_tables)
        else {
            return Self::default();
        };
        let str_field = |t: &toml_edit::Table, k: &str| {
            t.get(k)
                .and_then(toml_edit::Item::as_str)
                .map(str::to_string)
        };
        let num = |item: Option<&toml_edit::Item>| -> Option<f32> {
            let v = item?.as_value()?;
            let f = v.as_float().or_else(|| v.as_integer().map(|n| n as f64))? as f32;
            f.is_finite().then_some(f)
        };
        let triple = |item: Option<&toml_edit::Item>| -> Option<[f32; 3]> {
            let arr = item?.as_array()?;
            if arr.len() != 3 {
                return None;
            }
            let mut out = [0.0f32; 3];
            for (i, v) in arr.iter().enumerate() {
                let f = v.as_float().or_else(|| v.as_integer().map(|n| n as f64))? as f32;
                if !f.is_finite() {
                    return None;
                }
                out[i] = f;
            }
            Some(out)
        };
        for (idx, table) in tables.iter().enumerate() {
            let (Some(game), Some(area), Some(model), Some(at)) = (
                str_field(table, "game"),
                str_field(table, "area"),
                str_field(table, "model"),
                triple(table.get("at")),
            ) else {
                continue;
            };
            let mesh = str_field(table, "mesh").unwrap_or_else(String::new);
            let on = match str_field(table, "on").as_deref() {
                None => {
                    if mesh.is_empty() {
                        Fixture::Placeable
                    } else {
                        Fixture::Room
                    }
                }
                Some(word) if word.eq_ignore_ascii_case("placeable") => Fixture::Placeable,
                Some(word) if word.eq_ignore_ascii_case("room") => Fixture::Room,
                _ => continue,
            };
            by_area
                .entry((game.to_ascii_lowercase(), area.to_ascii_lowercase()))
                .or_default()
                .push(Lamp {
                    name: format!("builtin.lamp-{idx}"),
                    model: model.to_ascii_lowercase(),
                    mesh,
                    on,
                    at,
                    yaw: num(table.get("yaw")).unwrap_or(0.0),
                    pitch: num(table.get("pitch")).unwrap_or(0.0),
                    roll: num(table.get("roll")).unwrap_or(0.0),
                    reason: str_field(table, "reason").unwrap_or_else(String::new),
                });
        }
        BuiltInLamps(by_area)
    }

    pub(crate) fn of_area(&self, game: &str, module: &str) -> &[Lamp] {
        self.0
            .get(&(game.to_ascii_lowercase(), module.to_ascii_lowercase()))
            .map_or(&[], Vec::as_slice)
    }
}

/// The lamps of `game`'s module `module` under decision D23:
/// - Under Classic lighting (`classic == true`), both built-in and mod lamps
///   stay off.
/// - Under Enhanced lighting, a mod's `[[lamp]]` entries add to the built-in
///   lamps of `fittings.toml`, unless `own_lights = true`, which turns off the
///   built-in lamps first.
pub fn of_area(game: Game, module: &str, level_data: &LevelData, classic: bool) -> Vec<Lamp> {
    if classic {
        return Vec::new();
    }
    let area = level_data.area(module);
    let own_lights = area.and_then(|a| a.own_lights).unwrap_or(false);
    let mut out = if own_lights {
        Vec::new()
    } else {
        built_in().of_area(game.key(), module).to_vec()
    };
    if let Some(area) = area {
        out.extend(area.lamps.iter().cloned());
    }
    out
}

/// How a lamp's mesh is drawn: without the lightmap of the place it came
/// from, and casting no shadow. A light mesh (`glow`) that does not glow
/// in its files glows fully.
fn lamp_look(mesh: &mut MeshIr, glow: bool) {
    mesh.lightmap = None;
    mesh.uv2.clear();
    mesh.shadow = false;
    if glow && mesh.self_illum.iter().all(|&v| v <= 0.0) {
        mesh.self_illum = [1.0; 3];
    }
}

/// `lamp`'s model as it is drawn: the whole model, or its one mesh with
/// the mesh's middle at the model's origin.
pub fn model(resolver: &Resolver, lamp: &Lamp) -> Result<ModelIr, String> {
    let mut ir = crate::viewer::model(resolver, &lamp.model)?
        .ok_or_else(|| format!("the install has no model {}", lamp.model))?;
    if lamp.mesh.is_empty() {
        for mesh in &mut ir.meshes {
            lamp_look(mesh, false);
        }
        return Ok(ir);
    }
    light_mesh(ir, &lamp.mesh)
}

/// The mesh of `ir`'s node `node` alone, as a model of one node: its
/// vertices in the model's space, then moved so the middle of its bounds is
/// at the origin.
pub fn light_mesh(ir: ModelIr, node: &str) -> Result<ModelIr, String> {
    let at = (ir.nodes.iter())
        .position(|found| found.name.eq_ignore_ascii_case(node))
        .ok_or_else(|| format!("the model {} has no node {node}", ir.name))?;
    let world = to_mat4(&ir.nodes[at].world);
    let mut meshes: Vec<MeshIr> = (ir.meshes.into_iter())
        .filter(|mesh| mesh.node == at && mesh.skin.is_none())
        .collect();
    if meshes.is_empty() {
        return Err(format!("the node {node} of {} has no mesh", ir.name));
    }
    let (mut low, mut high) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for mesh in &mut meshes {
        for point in &mut mesh.positions {
            let moved = world.transform_point3(Vec3::from_array(*point));
            (low, high) = (low.min(moved), high.max(moved));
            *point = moved.to_array();
        }
        for normal in &mut mesh.normals {
            *normal = (world.transform_vector3(Vec3::from_array(*normal)))
                .normalize_or_zero()
                .to_array();
        }
    }
    let middle = if low.is_finite() && high.is_finite() {
        (low + high) * 0.5
    } else {
        Vec3::ZERO
    };
    for mesh in &mut meshes {
        for point in &mut mesh.positions {
            *point = (Vec3::from_array(*point) - middle).to_array();
        }
        mesh.node = 0;
        mesh.dangly = None;
        lamp_look(mesh, true);
    }
    let name = format!("{}:{node}", ir.name);
    Ok(ModelIr {
        id: 0,
        name: name.clone(),
        supermodel: None,
        nodes: vec![NodeIr {
            name,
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
        affected_by_fog: ir.affected_by_fog,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    })
}

/// A lamp's pitch and roll as the turn its model takes under its yaw
/// (`Placed::attach`, which `scene::placement` applies after the facing):
/// its roll about X first, then its pitch about Y. `None` for a lamp that
/// is neither tipped nor rolled.
pub fn tilt(lamp: &Lamp) -> Option<asset_odyssey::model::Matrix> {
    if lamp.pitch == 0.0 && lamp.roll == 0.0 {
        return None;
    }
    let turn = bevy::math::Quat::from_rotation_y(lamp.pitch.to_radians())
        * bevy::math::Quat::from_rotation_x(lamp.roll.to_radians());
    // `Matrix` is kept by rows (`scene::to_mat4`).
    Some(
        bevy::math::Mat4::from_quat(turn)
            .transpose()
            .to_cols_array_2d(),
    )
}

fn label(lamp: &Lamp) -> String {
    match lamp.mesh.is_empty() {
        true => lamp.model.clone(),
        false => format!("{} / {}", lamp.model, lamp.mesh),
    }
}

/// Adds `game`'s module `module`'s lamps to `models` (a module's scene
/// before its textures are read). Returns each lamp's model index (`None`
/// for one whose model does not read) and whether its glowing texture is a
/// placeable's kind, in the order the area lists them
/// (`LoadedScene::lamps`).
pub fn place(
    resolver: &Resolver,
    game: Game,
    module: &str,
    level_data: &LevelData,
    classic: bool,
    models: &mut Vec<Placed>,
) -> Vec<(Option<usize>, bool)> {
    let mut read: BTreeMap<(String, String), Option<ModelIr>> = BTreeMap::new();
    let mut placed = Vec::new();
    for lamp in of_area(game, module, level_data, classic) {
        let key = (
            lamp.model.to_ascii_lowercase(),
            lamp.mesh.to_ascii_lowercase(),
        );
        let ir = read.entry(key).or_insert_with(|| {
            model(resolver, &lamp)
                .map_err(|why| bevy::log::warn!("lamp {} is not drawn: {why}", label(&lamp)))
                .ok()
        });
        let index = ir.as_ref().map(|ir| {
            models.push(Placed {
                facing: lamp.yaw.to_radians(),
                attach: tilt(&lamp),
                ..Placed::at(ir.clone(), lamp.at)
            });
            models.len() - 1
        });
        placed.push((index, lamp.on == Fixture::Placeable));
    }
    placed
}
