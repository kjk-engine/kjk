//! What the crowns need on the graphics card, made while the area loads.

use std::any::Any;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use bevy::prelude::*;
use crown::shapes::{FORMS, Four, LEAF_CORNERS, LEAVES, Shapes};
use crown::{Crown, Kind};
use kjk_game::crowns;
use kjk_game::limb_sway::{self, AreaLimbs, TreeLimbs};
use kjk_game::viewer::LoadedScene;

use crate::light::Shade;

/// Which form of the twigs the rays meet.
const RAY_FORM: usize = 6;
/// The numbers of one kind (`crown.wesl`'s `Kind`).
pub const KIND_VECS: usize = 11;
/// The numbers of one twig, one piece of wood and one branch in the buffers
/// (`crown_move.wesl`).
pub const TWIG_VECS: usize = 4;
pub const WOOD_VECS: usize = 6;
pub const BRANCH_VECS: usize = 3;

/// The crowns of one area.
pub struct AreaCrowns {
    pub trees: Vec<Tree>,
    /// The shapes of all kinds: the leaves' corners, then each twig's leaves,
    /// the twigs' wood, and the round wood.
    pub shapes: Vec<Four>,
    pub kinds: Vec<Four>,
    pub branches: Vec<Four>,
    pub twigs: Vec<Four>,
    pub wood: Vec<Four>,
    pub indices: Vec<u32>,
    pub lists: Vec<[u32; 2]>,
    pub twig_count: usize,
    pub wood_count: usize,
    /// The arms of all trees, with one more for wood on none.
    pub arm_count: usize,
    /// The box round all of it, in game space.
    pub low: Vec3,
    pub high: Vec3,
}

pub struct Tree {
    pub room: usize,
    pub middle: Vec3,
    pub shade: Shade,
    pub twigs: std::ops::Range<usize>,
    pub wood: std::ops::Range<usize>,
    pub stand_in: Vec<[Vec3; 3]>,
    pub ray_colour: [f32; 3],
}

impl AreaCrowns {
    /// The twigs and the pieces of wood.
    pub fn parts(&self) -> usize {
        self.twig_count + self.wood_count
    }
}

/// A crown as its files give it, with its room and that room's place.
struct Read {
    kind: String,
    entry: crowns::Entry,
    room: usize,
    place: Mat4,
    crown: Crown,
}

type Kinds = BTreeMap<String, (Kind, Shapes)>;

/// The crowns of an area, in the order of its file. What does not read is
/// left out, for the crowns and for the arms (`limbs_of_area`) alike.
fn read_area(scene: &LoadedScene, says: bool) -> Option<(Kinds, Vec<Read>)> {
    if crowns::mode() == crowns::Mode::Off {
        return None;
    }
    let warns = |what: String| {
        if says {
            warn!("crowns: {what}");
        }
    };
    let area_data = &scene.area_data;
    let area = area_data.area();
    let mods: Vec<&Path> = area_data.mod_dirs().collect();
    let (folder, entries) = match crowns::find(mods.into_iter(), area)? {
        Ok(found) => found,
        Err(why) => {
            warns(format!("{why}, so the trees keep KOTOR's leaves"));
            return None;
        }
    };
    let mut kinds: Kinds = BTreeMap::new();
    let mut trees = Vec::new();
    for entry in entries {
        if !kinds.contains_key(&entry.kind) {
            let path = folder.join("kinds").join(format!("{}.toml", entry.kind));
            let read = std::fs::read_to_string(&path).map_err(|why| why.to_string());
            match read.and_then(|text| Kind::parse(&text)) {
                Ok(kind) => {
                    let shapes = Shapes::of(&kind);
                    kinds.insert(entry.kind.clone(), (kind, shapes));
                }
                Err(why) => {
                    warns(format!("{area}: {}: {why}", path.display()));
                    continue;
                }
            }
        }
        let path = folder.join(&entry.file);
        let read = std::fs::read(&path).map_err(|why| why.to_string());
        let crown = match read.and_then(|bytes| Crown::read(&bytes)) {
            Ok(crown) => crown,
            Err(why) => {
                warns(format!("{area}: {}: {why}", path.display()));
                continue;
            }
        };
        let Some((room, place)) = crate::room_of(scene, &entry.room) else {
            warns(format!(
                "{area}: {}: the area has no room {}",
                entry.file, entry.room
            ));
            continue;
        };
        trees.push(Read {
            kind: entry.kind.clone(),
            entry,
            room,
            place,
            crown,
        });
    }
    Some((kinds, trees))
}

pub fn build_area(scene: &LoadedScene, _game: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let (kinds, trees) = read_area(scene, true)?;
    Some(Arc::new(pack(&kinds, &trees)?))
}

/// The arms of the area's trees, which move the bark in the rooms' meshes.
pub fn limbs_of_area(scene: &LoadedScene, _game: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    if !limb_sway::enabled() {
        return None;
    }
    let (kinds, trees) = read_area(scene, false)?;
    let wind = kjk_game::area_wind::AreaWind::of(scene);
    let trees = trees
        .iter()
        .map(|tree| {
            let bark = (tree.entry.bark.iter())
                .map(|mesh| crowns::Named::read(&tree.entry.room, mesh))
                .collect();
            TreeLimbs::new(
                bark,
                tree.place,
                &tree.crown,
                kinds[&tree.kind].0.wind.arm_deg,
                &wind,
            )
        })
        .collect();
    Some(Arc::new(AreaLimbs { trees }))
}

fn pack(kinds: &Kinds, trees: &[Read]) -> Option<AreaCrowns> {
    let (_, first) = kinds.values().next()?;
    let mut out = AreaCrowns {
        trees: Vec::new(),
        shapes: Vec::new(),
        kinds: Vec::new(),
        branches: Vec::new(),
        twigs: Vec::new(),
        wood: Vec::new(),
        // The lists are the same for every kind (`crown::shapes`).
        indices: first.indices.clone(),
        lists: first.lists.clone(),
        twig_count: 0,
        wood_count: 0,
        arm_count: 1 + trees
            .iter()
            .map(|tree| tree.crown.arms.len())
            .sum::<usize>(),
        low: Vec3::MAX,
        high: Vec3::MIN,
    };
    let tubes = out.shapes.len();
    out.shapes.extend(&first.tubes);
    for (kind, shapes) in kinds.values() {
        let corners = out.shapes.len();
        out.shapes.extend(shapes.corners.iter().flatten());
        let leaves = out.shapes.len();
        out.shapes.extend(shapes.leaves.iter().flatten());
        let stems = out.shapes.len();
        out.shapes.extend(shapes.stems.iter().flatten());
        let whole = |v: usize| f32::from_bits(v as u32);
        let linear = |c: [f32; 3], w: f32| {
            let [r, g, b] = c.map(|v| v.clamp(0.0, 1.0).powf(2.2));
            [r, g, b, w]
        };
        let (leaf, wood, wind) = (&kind.leaf, &kind.wood, &kind.wind);
        let own: [Four; KIND_VECS] = [
            [whole(corners), whole(leaves), whole(stems), whole(tubes)],
            [
                whole(shapes.stem_corners),
                shapes.middle,
                shapes.radius,
                leaf.length_m * leaf.width,
            ],
            linear(leaf.upper, leaf.vary),
            linear(leaf.lower, leaf.shine),
            linear(leaf.through, leaf.roughness),
            linear(leaf.other, leaf.other_share),
            linear(wood.thick, leaf.stalk),
            linear(wood.thin, wind.leaf_deg.to_radians()),
            linear(wood.thorn, 0.0),
            [leaf.length_m, 0.0, 0.0, 0.0],
            leaf.other_through.map_or_else(
                || {
                    let [r, g, b, w] = linear(leaf.through, 0.0);
                    [r * 1.1, g * 0.8, b * 0.6, w]
                },
                |colour| linear(colour, 0.0),
            ),
        ];
        out.kinds.extend(own);
    }
    // The first turn of `crown_move.wesl` belongs to wood on no arm.
    let mut first_arm = 1;
    for (
        tree,
        Read {
            kind,
            room,
            place,
            crown,
            ..
        },
    ) in trees.iter().enumerate()
    {
        let number = kinds.keys().position(|name| name == kind)?;
        let (kind, shapes) = &kinds[kind];
        add_tree(
            &mut out,
            (tree, number, first_arm),
            (kind, shapes),
            (*room, *place),
            crown,
        );
        first_arm += crown.arms.len() as u32;
    }
    (!out.trees.is_empty()).then_some(out)
}

fn add_tree(
    out: &mut AreaCrowns,
    (tree, number, first_arm): (usize, usize, u32),
    (kind, shapes): (&Kind, &Shapes),
    (room, place): (usize, Mat4),
    crown: &Crown,
) {
    let turn = Quat::from_mat4(&place);
    let at = |p: Vec3| place.transform_point3(p);
    let first_branch = (out.branches.len() / BRANCH_VECS) as u32;
    let bits = f32::from_bits;
    for b in &crown.branches {
        let (foot, reach) = (at(b.foot), turn * b.reach);
        let parent = match b.parent {
            crown::NO_BRANCH => crown::NO_BRANCH,
            own => first_branch + own,
        };
        let arm = if b.arm == crown::NO_ARM {
            0
        } else {
            first_arm + b.arm
        };
        out.branches.extend([
            [foot.x, foot.y, foot.z, b.gives],
            [reach.x, reach.y, reach.z, b.on_parent],
            [bits(parent), b.dice, bits(arm), 0.0],
        ]);
    }
    let leaf_area = shapes.leaf_m2 * LEAVES as f32;
    let middle_of = |t: &crown::Twig| at(t.at + t.turn * Vec3::Y * (shapes.middle * t.scale));
    let leaves: Vec<(Vec3, f32)> = (crown.twigs.iter())
        .map(|t| (middle_of(t), leaf_area * t.scale * t.scale))
        .collect();
    let shade = Shade::of(&leaves);
    // 8 bits for the kind, 12 for the tree, 4 for the model of the twig and 6
    // for the share of its leaves that take the other colour.
    let packed = |model: u32, other: f32| {
        let other = (other * 63.0).round() as u32;
        bits(number as u32 | (tree as u32) << 8 | model << 20 | other << 24)
    };
    let seen: Vec<(Vec3, f32)> = (crown.twigs.iter())
        .map(|t| (at(bough(crown, t)), shade.sky(middle_of(t))))
        .collect();
    let others = crate::colour::shares(&kind.leaf, &seen);
    let twigs = out.twig_count..out.twig_count + crown.twigs.len();
    for (t, (&(_, open), other)) in crown.twigs.iter().zip(seen.iter().zip(others)) {
        let (p, q) = (at(t.at), turn * t.turn);
        out.twigs.extend([
            [p.x, p.y, p.z, t.scale],
            q.to_array(),
            [
                bits(first_branch + t.branch),
                packed(t.model, other),
                t.along,
                t.dice,
            ],
            [1.0, 1.0, open, kind.wind.twig_deg.to_radians()],
        ]);
        let reach = Vec3::splat(2.5 * shapes.radius * t.scale + 0.3);
        out.low = out.low.min(p - reach);
        out.high = out.high.max(p + reach);
    }
    let wood = out.wood_count..out.wood_count + crown.wood.len();
    for w in &crown.wood {
        let (a, b) = (at(w.from), at(w.to));
        let (ta, tb) = (turn * w.from_way, turn * w.to_way);
        let open = shade.sky((a + b) * 0.5);
        out.wood.extend([
            [a.x, a.y, a.z, w.from_radius],
            [b.x, b.y, b.z, w.to_radius],
            [ta.x, ta.y, ta.z, w.from_along],
            [tb.x, tb.y, tb.z, w.to_along],
            [bits(first_branch + w.branch), packed(0, 0.0), w.from_m, 0.0],
            [1.0, 1.0, open, 0.0],
        ]);
    }
    out.twig_count = twigs.end;
    out.wood_count = wood.end;
    let count = crown.twigs.len().max(1) as f32;
    out.trees.push(Tree {
        room,
        middle: leaves.iter().map(|(p, _)| *p).sum::<Vec3>() / count,
        shade,
        twigs,
        wood,
        stand_in: stand_in(crown, shapes, place, turn),
        ray_colour: kind.leaf.upper.map(|v| v.powf(2.2)),
    });
}

/// Where the bough of a twig leaves the arm or the larger bough that divides
/// into it.
fn bough(crown: &Crown, twig: &crown::Twig) -> Vec3 {
    let mut own = &crown.branches[twig.branch as usize];
    while let Some(parent) = crown.branches.get(own.parent as usize) {
        if parent.parent == crown::NO_BRANCH {
            break;
        }
        own = parent;
    }
    own.foot
}

/// The leaves that the rays meet: the first few of each twig, made larger to
/// cover as much as all of them.
fn stand_in(crown: &Crown, shapes: &Shapes, place: Mat4, turn: Quat) -> Vec<[Vec3; 3]> {
    let form = FORMS[RAY_FORM];
    let grown = (LEAVES as f32 / form.leaves as f32).sqrt();
    let corners = &shapes.corners[RAY_FORM * LEAF_CORNERS..][..4];
    let mut out = Vec::with_capacity(crown.twigs.len() * form.leaves * 2);
    for t in &crown.twigs {
        for leaf in &shapes.leaves[t.model as usize * LEAVES..][..form.leaves] {
            let long = leaf[0][3];
            let own = Quat::from_array(leaf[1]);
            let corner = |k: usize| {
                let c =
                    Vec3::from_slice(&corners[k][0][..3]) * grown - Vec3::Y * (0.5 * (grown - 1.0));
                let on_twig = Vec3::from_slice(&leaf[0][..3]) + own * c * long;
                place.transform_point3(t.at) + turn * (t.turn * (on_twig * t.scale))
            };
            out.push([corner(0), corner(3), corner(1)]);
            out.push([corner(0), corner(2), corner(3)]);
        }
    }
    out
}
