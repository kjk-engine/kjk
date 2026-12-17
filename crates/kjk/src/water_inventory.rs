//! `kjk water-inventory <game> --out <folder>`: every texture and emitter of
//! a game that any water signal matches, with its signals, the areas it
//! appears in and the role it would take in the water map
//! (`kjk_game::water_files`). It writes the list and a proposed water map
//! in the map's own format, for a person to approve (roadmap issue 51,
//! subsystem 1).
//!
//! The signals are read from the data alone: the TXI's water fields, the
//! mesh's scroll, slope, size and height, the walkmesh's surface type under
//! its vertices, the sea next to it, and the emitters near it. The list also
//! says which of kjk's own name rules match each texture today, so that each
//! rule can be checked against the signals before it leaves the engine.
//! Textures are read for their TXI only, never decoded.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use asset_odyssey::emitter::Render;
use asset_odyssey::model::{MeshIr, ModelIr};
use asset_odyssey::module::{Kind, ModuleIr};
use asset_odyssey::texture::{Blending, TextureFacts};
use bevy::math::{Mat4, Quat, Vec3};
use fmt_odyssey::ResType;
use fmt_odyssey::bwm::Walkmesh;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

use crate::modules::ResolverSource;
use crate::viewer;

/// What one texture name resolved to: its facts, and whether it is a cube.
type Resolved = Option<(TextureFacts, bool)>;

/// A mesh stands steep when the mean upward part of its faces' normals,
/// weighted by their area, is below this.
const STEEP_UP: f32 = 0.5;
/// A mesh lies flat when that mean is above this.
const FLAT_UP: f32 = 0.95;
/// A vertex is next to the sea when it lies within this many metres of a
/// sea mesh's height, and within `SEA_REACH_M` of its outline.
const SEA_HEIGHT_M: f32 = 1.5;
const SEA_REACH_M: f32 = 8.0;
/// A vertex lies on the walkmesh when the face under it is within this
/// many metres of its height.
const ON_WALK_M: f32 = 0.35;
/// An emitter is near a water mesh within this many metres across, and
/// `NEAR_HEIGHT_M` up or down.
const NEAR_M: f32 = 6.0;
const NEAR_HEIGHT_M: f32 = 4.0;
/// The walkmesh's labels that mean water or wet ground
/// (`surfacemat.2da`'s `Label`).
const WET_LABELS: [&str; 5] = ["water", "puddles", "swamp", "mud", "deepwater"];

/// The words of kjk's rock and structure rule in the shore distance field
/// (`kjk_game::water_sdf`), as it is today, so the list can say which
/// textures it matches.
const ROCK_WORDS: [&str; 13] = [
    "rock", "cliff", "boulder", "wall", "hull", "ship", "hamhed", "ebon", "metal", "stone",
    "ruin", "brick", "temple",
];

/// What the signals of one texture add up to, over every mesh that uses it.
#[derive(Default)]
struct TextureSeen {
    facts: Option<TextureFacts>,
    cube: bool,
    meshes: usize,
    room_meshes: usize,
    area_m2: f32,
    /// The area of its faces times their normal's upward part.
    up_area: f32,
    scroll: Option<[f32; 2]>,
    scrolling_meshes: usize,
    vertices: usize,
    /// Vertices with walkmesh under or over them, by the face's label.
    walk: BTreeMap<String, usize>,
    /// Vertices within `ON_WALK_M` of a walkable face.
    on_walk: usize,
    /// Vertices next to a sea (`SEA_HEIGHT_M`, `SEA_REACH_M`).
    by_sea: usize,
    /// Vertices inside a sea mesh's outline, from 0.5 m over its height
    /// to 20 m under it: a painted sea or sea floor seen through it.
    under_sea: usize,
    heights: (f32, f32),
    mesh_alpha_min: f32,
    modules: BTreeSet<String>,
    /// Example places: module, model and node.
    places: Vec<String>,
}

#[derive(Default)]
struct EmitterSeen {
    render: BTreeSet<String>,
    blend: BTreeSet<String>,
    count: usize,
    by_sea: usize,
    by_water: usize,
    by_fall: usize,
    modules: BTreeSet<String>,
    places: Vec<String>,
}

/// One mesh placed in the area, in the game's space (Z up).
struct Placed {
    texture: String,
    module: String,
    place: String,
    room: bool,
    alpha: f32,
    scroll: Option<[f32; 2]>,
    positions: Vec<Vec3>,
    triangles: Vec<[usize; 3]>,
}

/// A sea mesh's height and outline.
struct Sea {
    z: f32,
    min: (f32, f32),
    max: (f32, f32),
}

/// The walkmesh faces of an area, in a grid of 2 m cells.
#[derive(Default)]
struct WalkGrid {
    cells: BTreeMap<(i32, i32), Vec<usize>>,
    faces: Vec<([Vec3; 3], u32)>,
}

const CELL_M: f32 = 2.0;

impl WalkGrid {
    fn add(&mut self, corners: [Vec3; 3], material: u32) {
        let index = self.faces.len();
        self.faces.push((corners, material));
        let lo = corners.iter().fold(Vec3::splat(f32::MAX), |a, b| a.min(*b));
        let hi = corners.iter().fold(Vec3::splat(f32::MIN), |a, b| a.max(*b));
        for x in (lo.x / CELL_M).floor() as i32..=(hi.x / CELL_M).floor() as i32 {
            for y in (lo.y / CELL_M).floor() as i32..=(hi.y / CELL_M).floor() as i32 {
                self.cells.entry((x, y)).or_default().push(index);
            }
        }
    }

    /// The face over or under `p` nearest to it in height: its height and
    /// its material.
    fn probe(&self, p: Vec3) -> Option<(f32, u32)> {
        let key = ((p.x / CELL_M).floor() as i32, (p.y / CELL_M).floor() as i32);
        let mut best: Option<(f32, u32)> = None;
        for &i in self.cells.get(&key)? {
            let ([a, b, c], material) = self.faces[i];
            let side = |p: Vec3, q: Vec3, r: Vec3| (p.x - r.x) * (q.y - r.y) - (q.x - r.x) * (p.y - r.y);
            let (d1, d2, d3) = (side(p, a, b), side(p, b, c), side(p, c, a));
            if (d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0) {
                continue;
            }
            let n = (b - a).cross(c - a);
            if n.z.abs() < 1e-9 {
                continue;
            }
            let z = a.z - (n.x * (p.x - a.x) + n.y * (p.y - a.y)) / n.z;
            if best.is_none_or(|(bz, _)| (z - p.z).abs() < (bz - p.z).abs()) {
                best = Some((z, material));
            }
        }
        best
    }
}

pub fn run(
    discovery: &Discovery,
    game: &str,
    out: &Path,
    map: Option<&Path>,
    show: &[String],
) -> ExitCode {
    SHOW.with(|s| *s.borrow_mut() = show.iter().map(|n| n.to_ascii_lowercase()).collect());
    let Some(game) = Game::from_key(game).filter(|game| *game != Game::JediAcademy) else {
        eprintln!("water-inventory: use k1 or tsl");
        return ExitCode::from(2);
    };
    let Some(install) = discovery.get(game) else {
        eprintln!("{}: not found (set {})", game.key(), game.env_var());
        return ExitCode::FAILURE;
    };
    let index = match DirIndex::of_install(install) {
        Ok(index) => index,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let base = match Resolver::base(game, &index, TextureQuality::High) {
        Ok(base) => base,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let labels = base
        .two_da("surfacemat")
        .map(|table| collision_odyssey::Surfaces::from_2da(&table));
    let label_of = |material: u32| -> (String, bool) {
        labels.as_ref().map_or((format!("row {material}"), true), |s| {
            let row = s.rows.get(material as usize);
            (
                row.map_or(format!("row {material}"), |r| r.label.to_ascii_lowercase()),
                row.is_some_and(|r| r.walk),
            )
        })
    };
    let mut textures: BTreeMap<String, TextureSeen> = BTreeMap::new();
    let mut emitters: BTreeMap<String, EmitterSeen> = BTreeMap::new();
    let mut refused = Vec::new();
    let names = base.all_modules();
    for name in &names {
        let resolver = match base.with_module(&index, name) {
            Ok(resolver) => resolver,
            Err(error) => {
                refused.push(format!("{name}: {error}"));
                continue;
            }
        };
        let module = match ModuleIr::build(name, &ResolverSource(&resolver)) {
            Ok(module) => module,
            Err(error) => {
                refused.push(format!("{name}: {error:?}"));
                continue;
            }
        };
        let mut models: BTreeMap<String, Option<ModelIr>> = BTreeMap::new();
        let mut facts: BTreeMap<String, Resolved> = BTreeMap::new();
        for area in &module.areas {
            survey_area(
                (name, &resolver, &label_of),
                area,
                (&mut models, &mut facts),
                (&mut textures, &mut emitters),
                &mut refused,
            );
        }
    }
    let proposals: BTreeMap<String, Proposal> = textures
        .iter()
        .filter_map(|(name, seen)| propose(name, seen).map(|p| (name.clone(), p)))
        .collect();
    let emitter_roles: BTreeMap<String, Proposal> = emitters
        .iter()
        .filter_map(|(name, seen)| propose_emitter(name, seen).map(|p| (name.clone(), p)))
        .collect();
    let current = map.map(read_map);
    if let Err(error) = std::fs::create_dir_all(out) {
        eprintln!("{}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    let key = game.key();
    let list = write_list(key, &textures, &proposals, &emitters, &emitter_roles, current.as_ref());
    let proposed = write_map(key, &textures, &proposals, &emitters, &emitter_roles);
    let list_path = out.join(format!("{key}-water-inventory.md"));
    let map_path = out.join(format!("{key}-materials.proposed.toml"));
    for (path, text) in [(&list_path, &list), (&map_path, &proposed)] {
        if let Err(error) = std::fs::write(path, text) {
            eprintln!("{}: {error}", path.display());
            return ExitCode::FAILURE;
        }
    }
    outln!(
        "{key}: {} modules, {} refused, {} textures listed and {} emitter textures seen, {} texture roles and {} emitter roles proposed for sure",
        names.len(),
        refused.len(),
        textures
            .iter()
            .filter(|(n, seen)| listed(n, seen, proposals.contains_key(*n)))
            .count(),
        emitters.len(),
        proposals.values().filter(|p| p.sure).count(),
        emitter_roles.values().filter(|p| p.sure).count(),
    );
    for line in refused.iter().take(20) {
        outln!("  refused {line}");
    }
    outln!("  wrote {}", list_path.display());
    outln!("  wrote {}", map_path.display());
    match kjk_game::water_files::WaterFiles::parse(Some(&proposed), None) {
        Ok(_) => {
            outln!("  the proposed map parses as a water map");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("  the proposed map does not parse: {error}");
            ExitCode::FAILURE
        }
    }
}

type LabelOf<'a> = dyn Fn(u32) -> (String, bool) + 'a;

fn survey_area(
    (module_name, resolver, label_of): (&str, &Resolver, &LabelOf<'_>),
    area: &asset_odyssey::module::AreaIr,
    (models, facts): (
        &mut BTreeMap<String, Option<ModelIr>>,
        &mut BTreeMap<String, Resolved>,
    ),
    (textures, emitters): (
        &mut BTreeMap<String, TextureSeen>,
        &mut BTreeMap<String, EmitterSeen>,
    ),
    refused: &mut Vec<String>,
) {
    let mut placed_models: Vec<(String, Mat4, bool)> = area
        .rooms
        .iter()
        .map(|room| {
            (
                room.model.clone(),
                Mat4::from_translation(Vec3::from_array(room.position)),
                true,
            )
        })
        .collect();
    placed_models.extend(area.instances.iter().filter_map(|instance| {
        matches!(instance.kind, Kind::Door | Kind::Placeable)
            .then(|| instance.model.clone())
            .flatten()
            .map(|model| {
                (
                    model,
                    Mat4::from_rotation_translation(
                        Quat::from_rotation_z(instance.facing),
                        Vec3::from_array(instance.position),
                    ),
                    false,
                )
            })
    }));
    let mut meshes: Vec<Placed> = Vec::new();
    let mut area_emitters: Vec<(String, Vec3, Render, String, String)> = Vec::new();
    let mut walk = WalkGrid::default();
    for (model_name, frame, room) in &placed_models {
        let key = model_name.to_ascii_lowercase();
        if !models.contains_key(&key) {
            let loaded = viewer::model(resolver, model_name).unwrap_or_else(|error| {
                refused.push(format!("{module_name}: {error}"));
                None
            });
            models.insert(key.clone(), loaded);
        }
        let Some(model) = &models[&key] else {
            continue;
        };
        let mut room_meshes = Vec::new();
        for mesh in &model.meshes {
            if let Some(placed) = place_mesh(module_name, model, mesh, *frame, *room) {
                room_meshes.push(placed);
            }
        }
        if *room
            && let Some(wok) = resolver
                .read(model_name, ResType::WOK)
                .and_then(|bytes| Walkmesh::parse(&bytes).ok())
        {
            add_walkmesh(&mut walk, &wok, *frame, &room_meshes);
        }
        meshes.extend(room_meshes);
        for emitter in &model.emitters {
            let Some(texture) = emitter.texture.as_deref().filter(|t| !t.is_empty()) else {
                continue;
            };
            let at = *frame * kjk_game::scene::to_mat4(&model.nodes[emitter.node].world);
            area_emitters.push((
                texture.to_ascii_lowercase(),
                at.transform_point3(Vec3::ZERO),
                emitter.render,
                format!("{:?}", emitter.blend),
                format!("{module_name}: {model_name}/{}", emitter.name),
            ));
        }
    }
    let mut resolve = |name: &str| -> Resolved {
        facts
            .entry(name.to_string())
            .or_insert_with(|| {
                viewer::texture_facts(resolver, name).map(|(facts, cube, _)| (facts, cube))
            })
            .clone()
    };
    let water_fields = |resolved: &Resolved| {
        resolved.as_ref().is_some_and(|(f, _)| {
            f.envmap.is_some() && f.bumpmap.is_some() && f.water_alpha.is_some()
        })
    };
    let mut seas: Vec<Sea> = Vec::new();
    let mut water_points: Vec<Vec3> = Vec::new();
    let mut fall_points: Vec<Vec3> = Vec::new();
    for mesh in &meshes {
        let resolved = resolve(&mesh.texture);
        let fields = water_fields(&resolved);
        let up = up_share(mesh);
        if fields
            && resolved
                .as_ref()
                .and_then(|(f, _)| f.water_alpha)
                .is_some_and(|a| a >= 1.0)
        {
            let lo = mesh.positions.iter().fold(Vec3::splat(f32::MAX), |a, b| a.min(*b));
            let hi = mesh.positions.iter().fold(Vec3::splat(f32::MIN), |a, b| a.max(*b));
            seas.push(Sea {
                z: 0.5 * (lo.z + hi.z),
                min: (lo.x, lo.y),
                max: (hi.x, hi.y),
            });
        }
        let plain = resolved
            .as_ref()
            .is_none_or(|(f, _)| f.blending == Blending::Default && !f.decal);
        let falls = mesh.room
            && plain
            && up < STEEP_UP
            && mesh.scroll.is_some_and(|s| s[1].abs() > 2.0 * s[0].abs());
        if falls {
            fall_points.extend(mesh.positions.iter().step_by(4).copied());
        } else if fields {
            water_points.extend(mesh.positions.iter().step_by(4).copied());
        }
    }
    for mesh in &meshes {
        let resolved = resolve(&mesh.texture);
        let seen = textures.entry(mesh.texture.clone()).or_default();
        if seen.meshes == 0 {
            seen.facts = resolved.as_ref().map(|(f, _)| f.clone());
            let envmap = resolved.as_ref().and_then(|(f, _)| f.envmap.clone());
            seen.cube = envmap.is_some_and(|name| resolve(&name).is_some_and(|(_, cube)| cube));
            seen.heights = (f32::MAX, f32::MIN);
            seen.mesh_alpha_min = 1.0;
        }
        seen.meshes += 1;
        seen.room_meshes += usize::from(mesh.room);
        seen.mesh_alpha_min = seen.mesh_alpha_min.min(mesh.alpha);
        for tri in &mesh.triangles {
            let [a, b, c] = tri.map(|i| mesh.positions[i]);
            let n = (b - a).cross(c - a);
            let area = 0.5 * n.length();
            seen.area_m2 += area;
            seen.up_area += 0.5 * n.z.abs();
        }
        if let Some(scroll) = mesh.scroll {
            seen.scroll.get_or_insert(scroll);
            seen.scrolling_meshes += 1;
        }
        for p in &mesh.positions {
            seen.vertices += 1;
            seen.heights = (seen.heights.0.min(p.z), seen.heights.1.max(p.z));
            if let Some((z, material)) = walk.probe(*p) {
                let (label, walkable) = label_of(material);
                if walkable && (p.z - z).abs() <= ON_WALK_M {
                    seen.on_walk += 1;
                }
                *seen.walk.entry(label).or_default() += 1;
            }
            let inside = |sea: &Sea, reach: f32| {
                p.x >= sea.min.0 - reach
                    && p.x <= sea.max.0 + reach
                    && p.y >= sea.min.1 - reach
                    && p.y <= sea.max.1 + reach
            };
            if seas
                .iter()
                .any(|sea| inside(sea, SEA_REACH_M) && (p.z - sea.z).abs() <= SEA_HEIGHT_M)
            {
                seen.by_sea += 1;
            }
            if seas
                .iter()
                .any(|sea| inside(sea, 0.0) && (-0.5..=20.0).contains(&(sea.z - p.z)))
            {
                seen.under_sea += 1;
            }
        }
        seen.modules.insert(mesh.module.clone());
        if seen.places.len() < 3 && !seen.places.contains(&mesh.place) {
            seen.places.push(mesh.place.clone());
        }
    }
    let near = |points: &[Vec3], at: Vec3| {
        points.iter().any(|p| {
            (p.x - at.x).hypot(p.y - at.y) <= NEAR_M && (p.z - at.z).abs() <= NEAR_HEIGHT_M
        })
    };
    for (texture, at, render, blend, place) in area_emitters {
        let seen = emitters.entry(texture).or_default();
        seen.count += 1;
        seen.render.insert(format!("{render:?}"));
        seen.blend.insert(blend);
        let by_sea = seas.iter().any(|sea| {
            at.x >= sea.min.0 - SEA_REACH_M
                && at.x <= sea.max.0 + SEA_REACH_M
                && at.y >= sea.min.1 - SEA_REACH_M
                && at.y <= sea.max.1 + SEA_REACH_M
                && (at.z - sea.z).abs() <= NEAR_HEIGHT_M
        });
        seen.by_sea += usize::from(by_sea);
        seen.by_water += usize::from(near(&water_points, at));
        seen.by_fall += usize::from(near(&fall_points, at));
        seen.modules.insert(module_name.to_string());
        if seen.places.len() < 3 {
            seen.places.push(place);
        }
    }
}

fn place_mesh(module: &str, model: &ModelIr, mesh: &MeshIr, frame: Mat4, room: bool) -> Option<Placed> {
    if mesh.skin.is_some() || mesh.dangly.is_some() {
        return None;
    }
    let texture = mesh.texture.as_deref()?.to_ascii_lowercase();
    if texture.is_empty() || texture == "null" {
        return None;
    }
    let node = frame * kjk_game::scene::to_mat4(&model.nodes[mesh.node].world);
    let positions = mesh
        .positions
        .iter()
        .map(|p| node.transform_point3(Vec3::from_array(*p)))
        .collect();
    let triangles = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| i as usize))
        .filter(|t| t.iter().all(|&i| i < mesh.positions.len()))
        .collect();
    Some(Placed {
        texture,
        module: module.to_string(),
        place: format!("{module}: {}/{}", model.name, model.nodes[mesh.node].name),
        room,
        alpha: mesh.alpha,
        scroll: mesh.uv_scroll,
        positions,
        triangles,
    })
}

/// Adds a room's walkmesh to the grid. A room's WOK holds its faces in the
/// area's space or in the room's own: the frame that puts more of the
/// room's mesh vertices over a face is taken.
fn add_walkmesh(walk: &mut WalkGrid, wok: &Walkmesh, frame: Mat4, meshes: &[Placed]) {
    let faces = |shift: Mat4| -> WalkGrid {
        let mut grid = WalkGrid::default();
        for face in &wok.faces {
            let corners = face
                .vertices
                .map(|i| shift.transform_point3(Vec3::from_array(wok.vertices[i as usize])));
            grid.add(corners, face.material);
        }
        grid
    };
    let (as_is, moved) = (faces(Mat4::IDENTITY), faces(frame));
    let hits = |grid: &WalkGrid| {
        meshes
            .iter()
            .flat_map(|m| m.positions.iter().step_by(3))
            .filter(|p| grid.probe(**p).is_some_and(|(z, _)| (z - p.z).abs() < 3.0))
            .count()
    };
    let chosen = if hits(&moved) > hits(&as_is) { moved } else { as_is };
    for (corners, material) in chosen.faces {
        walk.add(corners, material);
    }
}

/// The mean upward part of a placed mesh's normals, weighted by area.
fn up_share(mesh: &Placed) -> f32 {
    let (mut up, mut all) = (0.0, 0.0);
    for tri in &mesh.triangles {
        let [a, b, c] = tri.map(|i| mesh.positions[i]);
        let n = (b - a).cross(c - a);
        up += n.z.abs();
        all += n.length();
    }
    if all > 0.0 { up / all } else { 0.0 }
}

/// A role the inventory proposes, and why. A proposal that is not `sure`
/// goes in the map commented out, for a person to decide.
struct Proposal {
    role: &'static str,
    sure: bool,
    why: String,
}

/// The roles the water map reads today (`kjk_game::water_files::Role`).
/// The plan's other roles are written commented out until kjk reads them.
const KNOWN_ROLES: [&str; 11] = [
    "sea",
    "shore",
    "river",
    "fall",
    "pool",
    "puddle",
    "liquid",
    "tank",
    "window_to_water",
    "underwater_backdrop",
    "not_water",
];

impl TextureSeen {
    fn up(&self) -> f32 {
        if self.area_m2 > 0.0 { self.up_area / self.area_m2 } else { 0.0 }
    }

    fn share(&self, count: usize) -> f32 {
        count as f32 / self.vertices.max(1) as f32
    }

    fn wet_walk(&self) -> usize {
        self.walk
            .iter()
            .filter(|(label, _)| WET_LABELS.contains(&label.as_str()))
            .map(|(_, n)| n)
            .sum()
    }

    fn walk_of(&self, label: &str) -> usize {
        self.walk.get(label).copied().unwrap_or(0)
    }

    fn water_fields(&self) -> bool {
        self.facts.as_ref().is_some_and(|f| {
            f.envmap.is_some() && f.bumpmap.is_some() && f.water_alpha.is_some()
        })
    }

    fn signals(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(f) = &self.facts {
            if let Some(alpha) = f.water_alpha {
                out.push(format!("wateralpha {alpha}"));
            }
            if let Some(env) = &f.envmap {
                out.push(format!("env map {env}{}", if self.cube { "" } else { " (flat)" }));
            }
            if let Some(bump) = &f.bumpmap {
                out.push(format!("bump map {bump}"));
            }
            if f.alpha {
                out.push("alpha".into());
            }
            if f.blending != Blending::Default {
                out.push(format!("blending {:?}", f.blending));
            }
            if f.decal {
                out.push("decal".into());
            }
        } else {
            out.push("no texture file".into());
        }
        if let Some(s) = self.scroll {
            out.push(format!(
                "scrolls ({}, {}) on {} of {} meshes",
                s[0], s[1], self.scrolling_meshes, self.meshes
            ));
        }
        let up = self.up();
        out.push(format!(
            "{} ({up:.2} up), {:.0} m², height {:.1} to {:.1} m",
            if up >= FLAT_UP {
                "flat"
            } else if up < STEEP_UP {
                "steep"
            } else {
                "sloped"
            },
            self.area_m2,
            self.heights.0,
            self.heights.1
        ));
        if self.walk.is_empty() {
            out.push("no walkmesh under it".into());
        } else {
            let walk: Vec<String> = self
                .walk
                .iter()
                .map(|(label, n)| format!("{label} {:.0}%", 100.0 * self.share(*n)))
                .collect();
            out.push(format!(
                "walkmesh {}; on walkable ground {:.0}%",
                walk.join(", "),
                100.0 * self.share(self.on_walk)
            ));
        }
        if self.by_sea > 0 {
            out.push(format!("next to a sea {:.0}%", 100.0 * self.share(self.by_sea)));
        }
        if self.under_sea > 0 {
            out.push(format!("at or under a sea's height {:.0}%", 100.0 * self.share(self.under_sea)));
        }
        if self.room_meshes < self.meshes {
            out.push(format!("{} meshes on placeables or doors", self.meshes - self.room_meshes));
        }
        out
    }
}

/// kjk's own name rules that match texture `name` today.
fn name_rules(name: &str, seen: &TextureSeen) -> Vec<&'static str> {
    let facts = seen.facts.as_ref();
    let mut out = Vec::new();
    let by_fields = facts.is_some_and(|f| {
        f.water_alpha.is_some_and(|a| a >= 1.0) && f.envmap.is_some() && f.bumpmap.is_some()
    });
    if !by_fields && kjk_game::surface::is_opaque_water(Some(name), facts) {
        out.push("painted sea name");
    }
    if kjk_game::surface::is_shore_water(Some(name), facts) {
        out.push("shore name");
    }
    if seen.room_meshes > 0 && ["water", "watr", "wtr"].iter().any(|w| name.contains(w)) {
        out.push("grass water word");
    }
    if ROCK_WORDS.iter().any(|w| name.contains(w)) {
        out.push("shore field rock word");
    }
    out
}

fn propose(name: &str, seen: &TextureSeen) -> Option<Proposal> {
    let up = seen.up();
    let (flat, steep) = (up >= FLAT_UP, up < STEEP_UP);
    let scrolls = seen.scroll.is_some();
    let facts = seen.facts.as_ref();
    let rules = name_rules(name, seen);
    let p = |role, sure, why: &str| {
        Some(Proposal {
            role,
            sure,
            why: why.to_string(),
        })
    };
    if seen.water_fields() {
        let water_alpha = facts.and_then(|f| f.water_alpha).unwrap_or(0.0);
        if water_alpha >= 1.0 {
            return p("sea", true, "wateralpha 1 with a bump map and a cube map");
        }
        if steep && scrolls {
            return p("fall", true, "water fields, steep, scrolls");
        }
        if steep {
            return p(
                "window_to_water",
                false,
                "water fields on a steep mesh that does not scroll: glass that shows water, or a fall",
            );
        }
        if scrolls {
            return p("river", true, "water fields, scrolls");
        }
        if seen.share(seen.on_walk) > 0.9 && seen.area_m2 / (seen.meshes as f32) < 20.0 {
            return p("puddle", true, "water fields, small, on walkable floor");
        }
        return p("pool", true, "water fields, still");
    }
    if facts.is_some_and(|f| f.envmap.is_some() && f.water_alpha.is_some() && f.bumpmap.is_none()) {
        return if seen.share(seen.on_walk) > 0.9 {
            p("puddle", false, "wateralpha and a cube map but no bump map, on walkable floor")
        } else {
            p("pool", false, "wateralpha and a cube map but no bump map")
        };
    }
    let alpha = facts.is_some_and(|f| f.alpha);
    let plain = facts.is_none_or(|f| f.blending == Blending::Default && !f.decal);
    let cube = facts.is_some_and(|f| f.envmap.is_some());
    let bump = facts.is_some_and(|f| f.bumpmap.is_some());
    let by_sea = seen.share(seen.by_sea);
    let mud = seen.share(seen.walk_of("mud"));
    if flat && cube && bump && seen.share(seen.wet_walk()) >= 0.1 && seen.walk_of("mud") == 0 {
        return p(
            "liquid",
            false,
            "a cube map and a bump map with no wateralpha, over water or puddle faces of the walkmesh",
        );
    }
    if flat && cube && bump && seen.share(seen.on_walk) < 0.05 && seen.walk_of("nonwalk") > 0 {
        return p(
            "liquid",
            false,
            "a cube map and a bump map with no wateralpha, flat, over faces nobody walks on",
        );
    }
    if alpha && !cube && plain && flat && by_sea >= 0.5 && mud >= 0.03 && seen.area_m2 >= 200.0 {
        return p("shore", true, "alpha, flat, next to a sea, over mud");
    }
    if cube && by_sea >= 0.3 && mud >= 0.1 && seen.walk_of("mud") > seen.walk_of("dirt") {
        return p("wet_ground", true, "a cube map, next to a sea, over more mud than dirt");
    }
    if !cube && !alpha && flat && by_sea >= 0.9 && seen.share(seen.under_sea) >= 0.4 && seen.area_m2 > 1000.0 {
        return p("sea", true, "flat, large, opaque, at or under a sea's height: a painted sea under the water");
    }
    if cube && !bump && flat && seen.walk.is_empty() && seen.area_m2 > 100_000.0 {
        return p(
            "sea",
            false,
            "a cube map without a bump map, flat, very large, with no walkmesh: a sea seen from afar",
        );
    }
    if alpha && !cube && plain && flat && seen.share(seen.wet_walk()) >= 0.1 {
        return p(
            "waterline_band",
            false,
            "alpha without a cube map, flat, over water, puddle or deep water faces: a painted waterline",
        );
    }
    if flat && scrolls && plain && !alpha && !cube && seen.share(seen.on_walk) < 0.05 {
        return p(
            "liquid",
            false,
            "opaque, flat, scrolls, without water fields, and nobody walks on it: a coloured liquid",
        );
    }
    if steep
        && scrolls
        && plain
        && !seen.walk.is_empty()
        && seen.area_m2 / seen.meshes as f32 >= 30.0
        && seen.scroll.is_some_and(|s| s[1].abs() > 2.0 * s[0].abs())
    {
        return p(
            "fall",
            false,
            "steep, scrolls along V: a fall without water fields, or a light beam",
        );
    }
    if !rules.is_empty() && !rules.iter().all(|r| *r == "shore field rock word") {
        return p("not_water", false, "matched by a name rule only");
    }
    None
}

impl EmitterSeen {
    fn signals(&self) -> String {
        let r: Vec<&str> = self.render.iter().map(String::as_str).collect();
        let b: Vec<&str> = self.blend.iter().map(String::as_str).collect();
        format!(
            "{} emitters; render {}; blend {}; by a sea {}, by still or flowing water {}, by a fall {}",
            self.count,
            r.join(", "),
            b.join(", "),
            self.by_sea,
            self.by_water,
            self.by_fall
        )
    }
}

fn propose_emitter(_name: &str, seen: &EmitterSeen) -> Option<Proposal> {
    let p = |role, sure, why: &str| {
        Some(Proposal {
            role,
            sure,
            why: why.to_string(),
        })
    };
    let half = |n: usize| 2 * n >= seen.count;
    let aligned = seen.render.contains("AlignedToParticleDir");
    if half(seen.by_sea) && aligned {
        return p("shore_wave", true, "aligned to its flight, by a sea");
    }
    if half(seen.by_water.max(seen.by_fall)) && aligned {
        return p("shore_wave", true, "aligned to its flight, by water or a fall");
    }
    if half(seen.by_sea) {
        return p("spray", false, "by a sea, not aligned to its flight");
    }
    if half(seen.by_fall) {
        return p("spray", false, "by a fall");
    }
    if half(seen.by_water) && seen.render.contains("BillboardToWorldZ") {
        return p("splash_ring", false, "lying flat, by still or flowing water");
    }
    if half(seen.by_water) {
        return p("spray", false, "by still or flowing water");
    }
    None
}

/// Whether the list shows a texture: one that a water signal or a name rule
/// matches.
fn listed(name: &str, seen: &TextureSeen, proposed: bool) -> bool {
    SHOW.with(|show| show.borrow().iter().any(|s| s == name))
        || proposed
        || seen.water_fields()
        || seen.facts.as_ref().is_some_and(|f| f.water_alpha.is_some())
        || seen.scroll.is_some()
        || seen.share(seen.wet_walk()) >= 0.2
        || !name_rules(name, seen).is_empty()
}

fn areas(modules: &BTreeSet<String>) -> String {
    let shown: Vec<&str> = modules.iter().take(8).map(String::as_str).collect();
    if modules.len() > shown.len() {
        format!("{} and {} more", shown.join(", "), modules.len() - shown.len())
    } else {
        shown.join(", ")
    }
}

thread_local! {
    /// Textures listed whatever their signals (`--show`).
    static SHOW: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The texture and emitter roles of the current water map at `path`.
struct CurrentMap {
    textures: BTreeMap<String, String>,
    emitters: BTreeMap<String, String>,
}

fn read_map(path: &Path) -> CurrentMap {
    let table: toml::Table = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or_else(toml::Table::new);
    let roles = |key: &str| -> BTreeMap<String, String> {
        table
            .get(key)
            .and_then(|t| t.as_table())
            .map(|t| {
                t.iter()
                    .filter_map(|(name, entry)| {
                        Some((
                            name.to_ascii_lowercase(),
                            entry.get("role")?.as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_else(BTreeMap::new)
    };
    CurrentMap {
        textures: roles("texture"),
        emitters: roles("emitter"),
    }
}

fn write_list(
    game: &str,
    textures: &BTreeMap<String, TextureSeen>,
    proposals: &BTreeMap<String, Proposal>,
    emitters: &BTreeMap<String, EmitterSeen>,
    emitter_roles: &BTreeMap<String, Proposal>,
    current: Option<&CurrentMap>,
) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Water inventory of {game}\n");
    let _ = writeln!(
        s,
        "`kjk water-inventory` wrote this list. It shows every texture and emitter that a water signal or one of kjk's name rules matches. \"Proposed\" is the role the signals give. A role marked \"check\" is a guess that a person must confirm. \"Name rules\" lists kjk's own rules that match the texture today.\n"
    );
    let _ = writeln!(s, "## Textures\n");
    let _ = writeln!(s, "| Texture | Proposed | Why | Current map | Name rules | Signals | Areas |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|");
    let mut rows: Vec<(&String, &TextureSeen)> = textures
        .iter()
        .filter(|(name, seen)| listed(name, seen, proposals.contains_key(*name)))
        .collect();
    rows.sort_by_key(|(name, _)| {
        (
            proposals.get(*name).map_or("~", |p| p.role),
            proposals.get(*name).is_none_or(|p| !p.sure),
            (*name).clone(),
        )
    });
    for (name, seen) in rows {
        let proposal = proposals.get(name);
        let _ = writeln!(
            s,
            "| `{name}` | {} | {} | {} | {} | {} | {} |",
            proposal.map_or("none".into(), |p| format!(
                "{}{}",
                p.role,
                if p.sure { "" } else { " (check)" }
            )),
            proposal.map_or("", |p| p.why.as_str()),
            current
                .and_then(|c| c.textures.get(name))
                .map_or("", String::as_str),
            name_rules(name, seen).join(", "),
            seen.signals().join("; "),
            areas(&seen.modules),
        );
    }
    let _ = writeln!(s, "\n## Emitters\n");
    let _ = writeln!(s, "| Emitter texture | Proposed | Why | Current map | kjk's wave name rule | Signals | Areas |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|");
    for (name, seen) in emitters {
        let proposal = emitter_roles.get(name);
        let rule = kjk_game::surface::is_legacy_wave_emitter(name);
        if proposal.is_none() && !rule && current.is_none_or(|c| !c.emitters.contains_key(name)) {
            continue;
        }
        let _ = writeln!(
            s,
            "| `{name}` | {} | {} | {} | {} | {} | {} |",
            proposal.map_or("none".into(), |p| format!(
                "{}{}",
                p.role,
                if p.sure { "" } else { " (check)" }
            )),
            proposal.map_or("", |p| p.why.as_str()),
            current
                .and_then(|c| c.emitters.get(name))
                .map_or("", String::as_str),
            if rule { "matches" } else { "" },
            seen.signals(),
            areas(&seen.modules),
        );
    }
    if let Some(current) = current {
        let _ = writeln!(s, "\n## Against the current map\n");
        for (name, role) in &current.textures {
            match proposals.get(name) {
                Some(p) if p.role == role => {}
                Some(p) => {
                    let _ = writeln!(s, "- Texture `{name}` is `{role}` in the map, and the signals propose `{}`.", p.role);
                }
                None => {
                    let _ = writeln!(s, "- Texture `{name}` is `{role}` in the map, and the signals propose nothing.");
                }
            }
        }
        for (name, p) in proposals.iter().filter(|(n, p)| p.sure && !current.textures.contains_key(*n)) {
            let _ = writeln!(s, "- Texture `{name}` is not in the map, and the signals propose `{}`.", p.role);
        }
        for (name, role) in &current.emitters {
            match emitter_roles.get(name) {
                Some(p) if p.role == role => {}
                Some(p) => {
                    let _ = writeln!(s, "- Emitter `{name}` is `{role}` in the map, and the signals propose `{}`.", p.role);
                }
                None => {
                    let _ = writeln!(s, "- Emitter `{name}` is `{role}` in the map, and the signals propose nothing.");
                }
            }
        }
    }
    s
}

fn write_map(
    game: &str,
    textures: &BTreeMap<String, TextureSeen>,
    proposals: &BTreeMap<String, Proposal>,
    emitters: &BTreeMap<String, EmitterSeen>,
    emitter_roles: &BTreeMap<String, Proposal>,
) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "# The water map that `kjk water-inventory {game}` proposes (roadmap issue 51,\n# subsystem 1). Each entry says what signals gave its role. An entry that\n# is commented out with \"check\" is a guess for a person to decide. An\n# entry whose role kjk does not read yet is commented out too.\n"
    );
    let mut by_role: BTreeMap<&str, Vec<(&String, &Proposal)>> = BTreeMap::new();
    for (name, p) in proposals {
        by_role.entry(p.role).or_default().push((name, p));
    }
    for (role, entries) in by_role {
        let _ = writeln!(s, "# --- {role} ---\n");
        for (name, p) in entries {
            let seen = &textures[name];
            let active = p.sure && KNOWN_ROLES.contains(&role);
            let lead = if active { "" } else { "# " };
            let _ = writeln!(s, "# {}.", p.why);
            if !p.sure {
                let _ = writeln!(s, "# check: a guess for a person to decide.");
            } else if !KNOWN_ROLES.contains(&role) {
                let _ = writeln!(s, "# kjk does not read the role \"{role}\" yet.");
            }
            let _ = writeln!(s, "# Signals: {}.", seen.signals().join("; "));
            let _ = writeln!(s, "# Areas: {}.", areas(&seen.modules));
            let _ = writeln!(s, "{lead}[texture.{}]", toml_key(name));
            let _ = writeln!(s, "{lead}role = \"{role}\"\n");
        }
    }
    let _ = writeln!(s, "# --- emitters ---\n");
    for (name, p) in emitter_roles {
        let seen = &emitters[name];
        let lead = if p.sure { "" } else { "# " };
        let _ = writeln!(s, "# {}.", p.why);
        if !p.sure {
            let _ = writeln!(s, "# check: a guess for a person to decide.");
        }
        let _ = writeln!(s, "# Signals: {}.", seen.signals());
        let _ = writeln!(s, "# Areas: {}.", areas(&seen.modules));
        let _ = writeln!(s, "{lead}[emitter.{}]", toml_key(name));
        let _ = writeln!(s, "{lead}role = \"{}\"\n", p.role);
    }
    s
}

/// A texture name as a TOML key: bare when it can be, quoted otherwise.
fn toml_key(name: &str) -> String {
    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        name.to_string()
    } else {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    }
}
