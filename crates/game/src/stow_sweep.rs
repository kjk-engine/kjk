//! `kjk stow-check`: how deep the weapons that a dressed body carries lie in
//! its clothes, through whole clips and without a window (`run`).
//!
//! The clothes are the posed triangles of the dressed body. Loose cloth does not
//! move in `sweep`. In the game it gives way to the weapons (`loose_parts`), so a
//! weapon does not count as sunk in it (`firm`). `in_moving_cloth` moves the cloth
//! as the game does, and measures whether it gives way to a weapon on the back.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use asset_ja::rig::{Options, retarget_with};
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::{Matrix, ModelIr};
use bevy::prelude::*;
use character_gen::helper_joints::HelperJoint;
use loose::Frame;
use loose::drape::Prop;
use loose_wear::model::Model;
use loose_wear::wearing::Wearing;
use vfs::resolver::{Resolver, TextureQuality};

use crate::hilt_stow::hang::rest_pose;
use crate::hilt_stow::swing::{Moment, Swing};
use crate::hilt_stow::{BodySkin, Gridded, HipRig};
use crate::remade::{Asked, Remade, dressed};
use crate::scene::to_mat4;
use crate::stow_fit::{Follow, Rests, StandOff};
use crate::viewer::{self, BladeSpec, Placed};
use crate::viewer_ja::{self, Files};
use crate::weapons::{Held, ROD, Stow, arm, rod, stow_nodes};

/// The weapons that are measured: the model, whether it is a lightsaber, how it
/// is carried, and the side (0 is the right one).
pub(crate) const WEAPONS: [(&str, bool, Stow, usize); 8] = [
    ("w_lghtsbr_001", true, Stow::Hip, 0),
    ("w_lghtsbr_001", true, Stow::Hip, 1),
    ("w_dblsbr_001", true, Stow::Hip, 0),
    ("w_blstrpstl_001", false, Stow::Thigh, 0),
    ("w_blstrpstl_001", false, Stow::Thigh, 1),
    ("w_blstrrfl_001", false, Stow::Back, 0),
    ("w_vbroswrd_001", false, Stow::Back, 0),
    ("w_dblswrd_001", false, Stow::Staff, 0),
];

/// Frames a second that the hilts swing at, and every how many frames are
/// measured.
const RATE: f32 = 60.0;
pub(crate) const EVERY: usize = 3;

/// Each looping clip is played this often before it is measured, so that the
/// hilts swing as they do while it goes on.
const LEAD_IN: f32 = 1.5;

/// A point deeper than this counts as sunk, in metres.
const SUNK: f32 = 0.005;

/// Two gaps count as the same one when they differ by less than this, in metres.
const SAME: f32 = 0.0005;

/// A weapon model as the game arms a character with it.
pub(crate) struct Weapon {
    pub(crate) label: String,
    pub(crate) held: Held,
    points: Vec<Vec3>,
    middle: Vec3,
    pub(crate) stow: Stow,
    side: usize,
}

impl Weapon {
    pub(crate) fn read(
        resolver: &Resolver,
        (name, saber, stow, side): (&str, bool, Stow, usize),
    ) -> Result<Option<Self>, String> {
        let Some(ir) = viewer::model(resolver, name)? else {
            return Ok(None);
        };
        let mut models = vec![Placed::at(ir, [0.0; 3])];
        let [held, _] = arm(
            &mut models,
            &mut Vec::new(),
            [Some(0), None],
            [Some(saber), None],
            &crate::hilt_stow::plain_sabers(),
            &mut Vec::new(),
        );
        let held = held.ok_or(format!("{name} cannot be held"))?;
        Ok(Some(Self::carried(name, held, stow, side)))
    }

    /// The weapon `name`, carried as `stow` says on the side `side`.
    pub(crate) fn carried(name: &str, held: Held, stow: Stow, side: usize) -> Self {
        let middle = match held.ends.as_slice() {
            [(first, _), (second, _), ..] => (*first + *second) / 2.0,
            _ => Vec3::ZERO,
        };
        let side_name = ["right", "left"][side];
        Self {
            label: format!("{name} {stow:?} {side_name}"),
            points: held.outline.to_vec(),
            held,
            middle,
            stow,
            side,
        }
    }

    /// The node that carries it and its place there, for all but a hilt on the
    /// belt. `fixed` leaves it where the bodies of KOTOR have it.
    fn place(&self, body: &ModelIr, rests: Option<&Rests>) -> Option<(usize, Transform)> {
        let (node, place) = stow_nodes(body, false, self.stow)[self.side]?;
        let lay = self.held.lay[self.side];
        let lay = match self.stow {
            Stow::Back => lay,
            Stow::Staff => Transform::from_rotation(lay.rotation),
            _ => Transform::IDENTITY,
        };
        let place = place * lay * Transform::from_translation(-self.middle);
        let place = rests.map_or(place, |rests| {
            rests.laid(self.stow, self.side, place, &self.held.outline)
        });
        Some((node, place))
    }

    /// In which half of the weapon each of its points lies, along its length.
    fn halves(&self) -> Vec<usize> {
        let start = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (low, high) =
            (self.points.iter()).fold(start, |(low, high), at| (low.min(*at), high.max(*at)));
        let axis = (high - low).max_position();
        let middle = (low[axis] + high[axis]) / 2.0;
        let half = |point: &Vec3| usize::from(point[axis] > middle);
        self.points.iter().map(half).collect()
    }

    /// How it follows the back of `body`, if it lies there.
    fn follow(&self, body: &ModelIr, rests: Option<&'static Rests>) -> Option<Follow> {
        if !matches!(self.stow, Stow::Back | Stow::Staff) {
            return None;
        }
        // The entities are not used here: the place of a node goes by its number.
        let nodes = vec![Entity::PLACEHOLDER; body.nodes.len()];
        let (_, laid) = self.place(body, rests)?;
        Follow::new(rests?.mount(&nodes)?, laid, &self.held.outline)
    }
}

/// Where the blades or the shots of the weapon `name` start, how it is held, and
/// how it lies on the back, as named points and directions in its own space.
pub(crate) fn marks(resolver: &Resolver, name: &str) -> Result<Vec<(String, Vec3)>, String> {
    let ir = viewer::model(resolver, name)?.ok_or(format!("{name} is no model"))?;
    let mut models = vec![Placed::at(ir, [0.0; 3])];
    let mut blades = Vec::new();
    let [held, _] = arm(
        &mut models,
        &mut blades,
        [Some(0), None],
        [Some(name.to_ascii_lowercase().contains("sbr_")), None],
        &crate::hilt_stow::plain_sabers(),
        &mut Vec::new(),
    );
    let held = held.ok_or(format!("{name} cannot be held"))?;
    Ok(marks_of(&held, &blades))
}

/// `marks` of a weapon that `arm` readied together with its blades.
pub(crate) fn marks_of(held: &Held, blades: &[BladeSpec]) -> Vec<(String, Vec3)> {
    let mut all = Vec::new();
    for (n, ((start, way), blade)) in held.ends.iter().zip(blades).enumerate() {
        all.push((format!("blade {n} starts at"), *start));
        all.push((format!("blade {n} points along"), *way));
        let size = Vec3::new(blade.length, blade.radius, 0.0) * asset_ja::UNIT;
        all.push((format!("blade {n} length and radius"), size));
    }
    if let Some(gun) = &held.gun {
        all.push(("shots start at".into(), gun.muzzle));
        all.push(("the barrel points along".into(), gun.barrel));
        all.push(("up".into(), gun.up));
        all.push(("rear end".into(), gun.butt));
        all.push(("point in the shoulder".into(), gun.seat));
        let sights = Vec3::new(gun.top, gun.tip_across, 0.0);
        all.push(("height and side of the sights".into(), sights));
        for share in [0.5, 1.0] {
            let hold = gun.foregrip(share);
            all.push((format!("the other hand, share {share}"), hold));
        }
    }
    for (side, lay) in ["right", "left"].iter().zip(&held.lay) {
        all.push((format!("on the back, {side}"), lay.translation));
    }
    all
}

/// Says for each weapon of `names` where its blades or its shots start in the
/// model of the game, and how far the model of the profile's mods differs. The
/// model of the game comes from the game's archives, because the override
/// folder of an install can hold the weapons of another mod.
pub fn starts(
    discovery: &vfs::Discovery,
    resolver: &Resolver,
    names: &[String],
) -> Result<String, String> {
    let install = crate::installs::open(discovery, resolver.game)?;
    let plain = Resolver::stock(resolver.game, &install.index, TextureQuality::High)
        .map_err(|why| why.to_string())?;
    let mut out =
        String::from("each point in the model of the game, and how far the mod moves it\n");
    for name in names {
        let _ = writeln!(out, "\n{name}");
        let (old, new) = match (marks(&plain, name), marks(resolver, name)) {
            (Ok(old), Ok(new)) => (old, new),
            (Err(why), _) => {
                let _ = writeln!(out, "  not read from the game: {why}");
                continue;
            }
            (_, Err(why)) => {
                let _ = writeln!(out, "  not read from the mod: {why}");
                continue;
            }
        };
        if old.len() != new.len() {
            let _ = writeln!(
                out,
                "  {} marks in the game, {} in the mod",
                old.len(),
                new.len()
            );
        }
        for ((what, old), (_, new)) in old.iter().zip(&new) {
            let mm = *old * 1000.0;
            let _ = writeln!(
                out,
                "  {what:<32} {:8.2} {:8.2} {:8.2} mm, moved by {:.3} mm",
                mm.x,
                mm.y,
                mm.z,
                old.distance(*new) * 1000.0
            );
        }
    }
    Ok(out)
}

pub(crate) struct Clip {
    pub(crate) name: String,
    ir: AnimationIr,
    bound: Vec<Option<usize>>,
    loops: bool,
    /// The helper joints of the outfits on the body.
    joints: Vec<HelperJoint>,
}

impl Clip {
    fn new(name: &str, ir: AnimationIr, body: &ModelIr) -> Self {
        Self {
            name: name.into(),
            bound: ir.bind(body),
            loops: !name.starts_with("ja:") && !["sitdown", "kneel"].contains(&name),
            ir,
            joints: crate::remade::of(&body.name)
                .map_or_else(Vec::new, |body| body.levels[0].joints.clone()),
        }
    }

    /// The length of the clip in seconds.
    pub(crate) fn length(&self) -> f32 {
        self.ir.length
    }

    /// Every how many frames `sweep` has to measure to look at about `moments`
    /// moments of the clip.
    pub(crate) fn every(&self, moments: usize) -> usize {
        ((self.ir.length * RATE) as usize / moments.max(1)).max(1)
    }

    /// Every node's place under its parent, and in the model.
    pub(crate) fn pose(&self, body: &ModelIr, seconds: f32) -> (Vec<Transform>, Vec<Mat4>) {
        let length = self.ir.length.max(1e-3);
        let at = match self.loops {
            true => seconds % length,
            false => seconds.min(length),
        };
        let mut worlds: Vec<Mat4> = Vec::with_capacity(body.nodes.len());
        let mut locals: Vec<Transform> = (body.nodes.iter().zip(&self.bound))
            .map(|(node, track)| {
                let rest = (node.translation, node.rotation);
                let (place, turn) = self.ir.local(*track, rest, body.animation_scale, at);
                Transform::from_translation(place.into())
                    .with_rotation(Quat::from_array(turn).normalize())
            })
            .collect();
        for (node, local) in body.nodes.iter().zip(&locals) {
            let parent = node.parent.map_or(Mat4::IDENTITY, |at| worlds[at]);
            worlds.push(parent * local.to_matrix());
        }
        for joint in &self.joints {
            joint.pose(&mut worlds);
            let local = worlds[joint.main()].inverse() * worlds[joint.node];
            locals[joint.node] = Transform::from_matrix(local);
        }
        (locals, worlds)
    }
}

/// The clips `names` on the body `ir`. `ja:` before a name means Jedi Academy.
pub(crate) fn clips(
    discovery: &vfs::Discovery,
    resolver: &Resolver,
    ir: &ModelIr,
    names: &[String],
) -> Result<Vec<Clip>, String> {
    let chain = viewer::chain_clips(&mut BTreeMap::new(), resolver, ir)?;
    let mut academy = None;
    let mut out = Vec::new();
    for name in names {
        let clip = match name.strip_prefix("ja:") {
            None => (chain.iter())
                .find(|clip| clip.name.eq_ignore_ascii_case(name))
                .cloned()
                .ok_or(format!("there is no clip {name}"))?,
            Some(sequence) => {
                if academy.is_none() {
                    let stack = viewer_ja::stack(discovery)?;
                    let files = Files::base(&stack);
                    academy = Some(viewer_ja::glm_and_gla(&files, crate::viewer_rig::JA_BODY)?);
                }
                let (glm, gla, path) = academy.as_ref().ok_or("no Jedi Academy")?;
                let stack = viewer_ja::stack(discovery)?;
                let files = Files::base(&stack);
                let (clip, _) = viewer_ja::sequences_cued(&files, gla, path, sequence, false)?;
                let options = Options {
                    ja_sole: crate::viewer_rig::sole_height(glm),
                    ..Options::default()
                };
                retarget_with(ir, gla, &clip, &options)
            }
        };
        out.push(Clip::new(name, clip, ir));
    }
    Ok(out)
}

/// What was measured of one weapon through a clip, in metres.
#[derive(Clone, Copy)]
pub(crate) struct Seen {
    pub(crate) deepest: f32,
    pub(crate) at: f32,
    /// The largest share of its points that were sunk in one frame.
    sunk: f32,
    /// How far its nearest point stood off the clothes, at the most.
    pub(crate) off: f32,
    /// The same for the half of the weapon that stood off farther. A weapon that
    /// lies against the clothes at one end alone has a large number here.
    end: f32,
}

/// The way out of the body at `point`, for a weapon that hangs on `node`.
fn way_out(ir: &ModelIr, worlds: &[Mat4], stow: Stow, side: usize, point: Vec3) -> Option<Vec3> {
    let node = ir.node_index(stow.nodes()[side])?;
    let world = worlds[node];
    // The model's axes in the rest pose, as the node carries them now.
    let turned = world * to_mat4(&ir.nodes[node].world).inverse();
    let way = match stow {
        Stow::Back | Stow::Staff => {
            let on = ir.node_index(asset_odyssey::hooks::UPPER_TORSO)?;
            let turned = worlds[on] * to_mat4(&ir.nodes[on].world).inverse();
            turned.transform_vector3(Vec3::NEG_Y)
        }
        Stow::Thigh => {
            let out = [Vec3::X, Vec3::NEG_X][side];
            turned.transform_vector3(out)
        }
        Stow::Hip => {
            let up = turned.transform_vector3(Vec3::Z).normalize_or_zero();
            let from = point - world.transform_point3(Vec3::ZERO);
            from - up * from.dot(up)
        }
    };
    way.try_normalize()
}

/// The hilts on the belt through a clip.
struct Belt<'a> {
    rig: &'a HipRig,
    swings: BTreeMap<usize, Swing>,
    /// How each hilt stands off the clothes, by the number of the weapon.
    stand_offs: BTreeMap<usize, StandOff>,
}

impl Belt<'_> {
    /// The place of the hilt `weapon` under the pelvis, at `seconds`.
    fn hang(
        &mut self,
        number: usize,
        weapon: &Weapon,
        (locals, worlds): (&[Transform], &[Mat4]),
        seconds: f32,
    ) -> Option<Transform> {
        let (rig, side) = (self.rig, weapon.side);
        let shape = weapon.held.stow?;
        let world = Transform::from_matrix(worlds[rig.pelvis]);
        let pelvis = (world.translation, world.rotation * rig.turn);
        let gravity = pelvis.1.inverse() * Vec3::NEG_Z;
        let legs = (locals[rig.thighs[side]], locals[rig.shins[side]]);
        let around = crate::hilt_stow::around(rig, &shape, side, legs, gravity);
        let rest = rest_pose(&shape, rig, side, &around);
        let ms = f64::from(seconds) * 1000.0;
        let swing = self.swings.get_mut(&number);
        let at = Moment {
            shape: &shape,
            rig,
            side,
            around: &around,
            rest,
            pelvis,
            pelvis_ms: swing.as_ref().map_or(ms, |swing| swing.ms()),
            gravity,
            ms,
        };
        let pose = match swing {
            Some(swing) if !swing.stale(&at) => swing.step(&at),
            _ => {
                let fresh = Swing::new(&at, false);
                let pose = fresh.pose();
                self.swings.insert(number, fresh);
                pose
            }
        };
        let local = |_, node: usize| locals.get(node).copied();
        let pose = match self.stand_offs.get(&number) {
            Some(clothes) => clothes.clear(&shape, pose, local),
            None => pose,
        };
        Some(crate::hilt_stow::placed(&pose, &shape, rig))
    }
}

/// What is measured.
pub struct Order<'a> {
    /// The names of dressed bodies, such as `p_carthbh`. For the body of a
    /// player, the letter of the item stands after a colon, such as `pmbam:h`.
    pub bodies: &'a [String],
    pub clips: &'a [String],
    /// Leave the weapons at the fixed places of the bodies of KOTOR.
    pub fixed: bool,
    /// Also measure the weapons on the back in loose cloth that moves
    /// (`in_moving_cloth`).
    pub cloth: bool,
}

/// The model of `body` without its loose cloth. None when all of its clothes are
/// firm.
pub(crate) fn firm(body: &Remade) -> Option<ModelIr> {
    let mut ir = body.levels[0].ir.clone();
    let mut is_loose = false;
    for mesh in &mut ir.meshes {
        let count = mesh.positions.len();
        let Some(loose) = loose_points(body.cloth(), mesh.node, count) else {
            continue;
        };
        let corners = mesh.indices.as_chunks::<3>().0.iter();
        let kept = corners.filter(|corners| !corners.iter().all(|&at| loose[at as usize]));
        let kept: Vec<u32> = kept.flatten().copied().collect();
        is_loose |= kept.len() < mesh.indices.len();
        mesh.indices = kept;
    }
    is_loose.then_some(ir)
}

/// The points of the mesh on the node `node` that loose cloth moves.
pub(crate) fn loose_points(cloth: Option<&Model>, node: usize, count: usize) -> Option<Vec<bool>> {
    let garments = cloth?.garments.as_ref()?;
    let sheet = (garments.meshes.iter()).find(|mesh| mesh.node == node && mesh.count == count)?;
    let mut open = vec![false; count];
    for &point in &sheet.points {
        if let Some(open) = open.get_mut(point as usize) {
            *open = true;
        }
    }
    open.contains(&true).then_some(open)
}

/// Carries `weapons` on the body `ir` through `clip`, and measures them in
/// every frame whose number is a multiple of `every`. `firm` is the same body
/// without its loose cloth, when it has some.
pub(crate) fn sweep(
    (ir, firm): (&ModelIr, Option<&ModelIr>),
    weapons: &[Weapon],
    clip: &Clip,
    rests: Option<&'static Rests>,
    every: usize,
) -> Vec<Option<Seen>> {
    let skin = BodySkin::new(ir);
    let firm = firm.map(BodySkin::new);
    let rig = HipRig::cached(ir);
    // The entities are not used here: the place of a node goes by its number.
    let nodes = vec![Entity::PLACEHOLDER; ir.nodes.len()];
    let mut belt = rig.map(|rig| Belt {
        rig,
        swings: BTreeMap::new(),
        stand_offs: (weapons.iter().enumerate())
            .filter_map(|(number, weapon)| {
                let shape = weapon.held.stow.filter(|_| weapon.stow == Stow::Hip)?;
                let clothes = rests?.hip(weapon.side, &nodes)?;
                Some((number, StandOff::new(clothes, rig, &shape, weapon.side)))
            })
            .collect(),
    });
    let places: Vec<_> = (weapons.iter())
        .map(|weapon| match weapon.stow {
            Stow::Hip => None,
            _ => weapon.place(ir, rests),
        })
        .collect();
    let follows: Vec<_> = (weapons.iter())
        .map(|weapon| weapon.follow(ir, rests))
        .collect();
    let halves: Vec<_> = weapons.iter().map(Weapon::halves).collect();
    let lead = if clip.loops { LEAD_IN } else { 0.0 };
    let frames = ((lead + clip.ir.length) * RATE).ceil() as usize;
    let mut seen: Vec<Option<Seen>> = vec![None; weapons.len()];
    for frame in 0..=frames {
        let seconds = frame as f32 / RATE;
        let (locals, worlds) = clip.pose(ir, seconds);
        let measured = seconds >= lead && frame % every == 0;
        let posed: Vec<Matrix> = (worlds.iter())
            .map(|world| world.transpose().to_cols_array_2d())
            .collect();
        let surface = measured.then(|| Gridded::new(skin.surface(&posed)));
        let firm = (firm.as_ref().filter(|_| measured)).map(|skin| skin.surface(&posed));
        let firm = firm.map(Gridded::new);
        for (number, weapon) in weapons.iter().enumerate() {
            let hung = match (&mut belt, weapon.stow) {
                (Some(belt), Stow::Hip) => belt
                    .hang(number, weapon, (&locals, &worlds), seconds)
                    .map(|place| (belt.rig.pelvis, place)),
                _ => places[number].map(|(node, laid)| {
                    let follow = follows[number].as_ref();
                    let now =
                        follow.and_then(|follow| follow.place(|_, node| locals.get(node).copied()));
                    (node, now.unwrap_or(laid))
                }),
            };
            let (Some((node, place)), Some(surface)) = (hung, &surface) else {
                continue;
            };
            let world = worlds[node] * place.to_matrix();
            let points: Vec<Vec3> = (weapon.points.iter())
                .map(|point| world.transform_point3(*point))
                .collect();
            let (mut deepest, mut sunk) = (0.0_f32, 0);
            // How far the nearest point of each half stands off.
            let mut off = [f32::INFINITY; 2];
            for (point, half) in points.iter().zip(&halves[number]) {
                let Some(way) = way_out(ir, &worlds, weapon.stow, weapon.side, *point) else {
                    continue;
                };
                let depth = (firm.as_ref().unwrap_or(surface)).depth_along(*point, way);
                deepest = deepest.max(depth);
                sunk += usize::from(depth > SUNK);
                let off = &mut off[*half];
                // Loose cloth moves to the weapon or away from it, so a weapon
                // over it does not count as one that stands off.
                let gap = surface.gap_along(*point, way);
                let is_over = |firm: &Gridded| {
                    let own = firm.gap_along(*point, way);
                    surface.depth_along(*point, way) > 0.0
                        || gap.is_some_and(|gap| own.is_none_or(|own| own > gap + SAME))
                };
                if depth > 0.0 || firm.as_ref().is_some_and(is_over) {
                    *off = 0.0;
                } else if let Some(gap) = gap {
                    *off = off.min(gap);
                }
            }
            let sunk = sunk as f32 / points.len().max(1) as f32;
            let one = seen[number].get_or_insert(Seen {
                deepest: 0.0,
                at: 0.0,
                sunk: 0.0,
                off: 0.0,
                end: 0.0,
            });
            if deepest > one.deepest {
                (one.deepest, one.at) = (deepest, seconds - lead);
            }
            one.sunk = one.sunk.max(sunk);
            let [first, second] = off;
            for (most, off) in [
                (&mut one.off, first.min(second)),
                (&mut one.end, first.max(second)),
            ] {
                if off.is_finite() {
                    *most = most.max(off);
                }
            }
        }
    }
    seen
}

/// How fast a character moves through the world in the clip `name`, in metres
/// per second. The air pushes loose cloth back while they move.
fn speed(name: &str) -> f32 {
    match name {
        "walk" => 1.75,
        "run" => 5.4,
        _ => 0.0,
    }
}

/// What was measured of one weapon in loose cloth that moves.
#[derive(Clone, Copy, Default)]
struct InCloth {
    /// The deepest point of the weapon in the clothes, in metres, and the time of
    /// it in seconds.
    deepest: f32,
    at: f32,
    /// The largest share of its points that were sunk in one frame.
    sunk: f32,
    /// The share of the time in which a point was deeper than `SHOWS`.
    shown: f32,
}

/// Cloth this deep over a weapon can be seen, in metres.
const SHOWS: f32 = 0.01;

/// How deep `weapon` lies in the clothes of `body` through `clip`. The loose cloth
/// moves as in the game. It keeps off a rod with the ends `rod` in the weapon's
/// space, or it does not know the weapon. None for a weapon that is not on the
/// back, and for a body without loose cloth.
fn in_moving_cloth(
    body: &Remade,
    weapon: &Weapon,
    clip: &Clip,
    rests: Option<&'static Rests>,
    rod: Option<[Vec3; 2]>,
) -> Option<InCloth> {
    if !matches!(weapon.stow, Stow::Back | Stow::Staff) {
        return None;
    }
    let ir = &body.levels[0].ir;
    let model = body.cloth()?;
    let sheets = &model.garments.as_ref()?.meshes;
    let skin = BodySkin::new(ir);
    let (node, laid) = weapon.place(ir, rests)?;
    let follow = weapon.follow(ir, rests);
    let nodes: Vec<usize> = (0..ir.nodes.len()).collect();
    let mut wearing = Wearing::new(model);
    let lead = if clip.loops { LEAD_IN } else { 0.0 };
    let frames = ((lead + clip.ir.length) * RATE).ceil() as usize;
    let mut most = InCloth::default();
    let (mut shown, mut measured) = (0, 0);
    for frame in 0..=frames {
        let seconds = frame as f32 / RATE;
        let (locals, worlds) = clip.pose(ir, seconds);
        let place = (follow.as_ref())
            .and_then(|follow| follow.place(|_, node| locals.get(node).copied()))
            .unwrap_or(laid);
        let props = rod.map(|ends| Prop {
            node,
            ends: ends.map(|end| place.transform_point(end)),
            radius: ROD,
        });
        wearing.set_props(props.as_slice());
        let way = Vec3::Y * (speed(&clip.name) * seconds);
        let time = (frame > 0).then_some(1.0 / RATE);
        let ground = (Frame::new(way, Quat::IDENTITY), Some(0.0), 0.0);
        wearing.step(time, ground, &nodes, |node| {
            let local = locals.get(node)?;
            Some(Frame::new(local.translation, local.rotation))
        });
        if seconds < lead || frame % EVERY != 0 {
            continue;
        }
        let drape = wearing.drape()?;
        let posed: Vec<Matrix> = (worlds.iter())
            .map(|world| world.transpose().to_cols_array_2d())
            .collect();
        let surface = Gridded::new(skin.surface_with(&posed, |mesh, points| {
            let node = ir.meshes[mesh].node;
            let own = |sheet: &(usize, &loose_wear::dressed::ClothMesh)| {
                sheet.1.node == node && sheet.1.count == points.len()
            };
            let Some((number, sheet)) = sheets.iter().enumerate().find(own) else {
                return;
            };
            for (&point, (at, _)) in sheet.points.iter().zip(drape.drawn(number)) {
                if let Some(point) = points.get_mut(point as usize) {
                    *point = *at - way;
                }
            }
        }));
        let world = worlds[node] * place.to_matrix();
        let (mut sunk, mut deepest) = (0, 0.0_f32);
        for point in &weapon.points {
            let point = world.transform_point3(*point);
            let Some(out) = way_out(ir, &worlds, weapon.stow, weapon.side, point) else {
                continue;
            };
            let depth = surface.depth_along(point, out);
            sunk += usize::from(depth > SUNK);
            deepest = deepest.max(depth);
        }
        if deepest > most.deepest {
            (most.deepest, most.at) = (deepest, seconds - lead);
        }
        most.sunk = (most.sunk).max(sunk as f32 / weapon.points.len().max(1) as f32);
        shown += usize::from(deepest > SHOWS);
        measured += 1;
    }
    most.shown = shown as f32 / measured.max(1) as f32;
    Some(most)
}

/// Adds the way of `weapon` through `clip` to the file that `KJK_STOW_TRACKS` names, as a
/// line of JSON. It has the node, the radius of the rod, and both ends of the rod in the
/// space of the node for every frame at `RATE`. `cloth-check --back` plays this file.
fn track(
    body: &Remade,
    weapon: &Weapon,
    clip: &Clip,
    rests: Option<&'static Rests>,
    rod: [Vec3; 2],
) -> Result<(), String> {
    let Some(path) = std::env::var_os("KJK_STOW_TRACKS") else {
        return Ok(());
    };
    let ir = &body.levels[0].ir;
    let Some((node, laid)) = weapon.place(ir, rests) else {
        return Ok(());
    };
    let follow = weapon.follow(ir, rests);
    let frames = (clip.ir.length * RATE).ceil() as usize;
    let ends: Vec<[[f32; 3]; 2]> = (0..=frames)
        .map(|frame| {
            let (locals, _) = clip.pose(ir, (frame as f32 / RATE).min(clip.ir.length));
            let place = (follow.as_ref())
                .and_then(|follow| follow.place(|_, node| locals.get(node).copied()))
                .unwrap_or(laid);
            rod.map(|end| place.transform_point(end).to_array())
        })
        .collect();
    let line = serde_json::json!({
        "weapon": weapon.label, "clip": clip.name, "node": ir.nodes[node].name,
        "radius": ROD, "rate": RATE, "ends": ends,
    });
    let mut file = (std::fs::File::options()
        .create(true)
        .append(true)
        .open(path))
    .map_err(|why| why.to_string())?;
    std::io::Write::write_all(&mut file, format!("{line}\n").as_bytes())
        .map_err(|why| why.to_string())
}

/// The part of the table of `run` about loose cloth that moves.
fn moving_cloth(
    body: &Remade,
    weapons: &[Weapon],
    clips: &[Clip],
    rests: Option<&'static Rests>,
) -> Result<String, String> {
    let mut out = String::new();
    let is_loose = body.cloth().is_some_and(|model| model.garments.is_some());
    if !is_loose {
        return Ok("  no loose cloth\n".into());
    }
    let on_back = |weapon: &&Weapon| matches!(weapon.stow, Stow::Back | Stow::Staff);
    for weapon in weapons.iter().filter(on_back) {
        let known = match &weapon.held.gun {
            Some(gun) => Some([gun.butt, gun.muzzle]),
            None => rod(&weapon.held.outline),
        };
        for (clip, rod) in clips.iter().filter_map(|clip| Some((clip, known?))) {
            track(body, weapon, clip, rests, rod)?;
        }
        for (what, rod) in [("unknown", None), ("known", known)] {
            let seen: Vec<_> = std::thread::scope(|scope| {
                let jobs: Vec<_> = (clips.iter())
                    .map(|clip| {
                        scope.spawn(move || in_moving_cloth(body, weapon, clip, rests, rod))
                    })
                    .collect();
                (jobs.into_iter())
                    .map(|job| job.join().map_err(|_| "a thread failed".to_string()))
                    .collect::<Result<_, _>>()
            })?;
            let _ = write!(out, "  {:<28}", format!("{} {what}", weapon.label));
            for seen in seen {
                let seen = seen.unwrap_or_else(InCloth::default);
                let text = format!(
                    "{:.0} @{:.2} {:.0}% shown {:.0}%",
                    seen.deepest * 1000.0,
                    seen.at,
                    seen.sunk * 100.0,
                    seen.shown * 100.0
                );
                let _ = write!(out, " {text:>34}");
            }
            out.push('\n');
        }
    }
    Ok(out)
}

/// Measures every weapon on every body of `order` through every clip, and says
/// what came out as a table.
pub fn run(
    discovery: &vfs::Discovery,
    resolver: &Resolver,
    order: &Order,
) -> Result<String, String> {
    let weapons = (WEAPONS.iter())
        .map(|one| Weapon::read(resolver, *one))
        .collect::<Result<Vec<_>, _>>()?;
    let weapons: Vec<Weapon> = weapons.into_iter().flatten().collect();
    let mut out = String::from(
        "deepest point in the clothes (mm) @ time (s), share of the points deeper than 5 mm, \
         most that the whole weapon stood off (mm), most that one half of it stood off (mm)\n",
    );
    for name in order.bodies {
        let asked = match name.split_once(':') {
            Some((body, letter)) => Asked {
                body: body.into(),
                letter: letter.chars().next().unwrap_or('a'),
                variation: 1,
                armoured: letter != "a",
                shown: None,
            },
            None => Asked::named(name).ok_or(format!("{name} is no name of a body"))?,
        };
        let body = dressed(resolver, &asked).ok_or(format!("{name} is no dressed body"))?;
        let ir = &body.levels[0].ir;
        let rests = Rests::cached(ir).filter(|_| !order.fixed);
        let worn: Vec<&str> = (body.worn.iter())
            .map(|worn| worn.garment.file.info.model.as_str())
            .collect();
        let _ = writeln!(out, "\n{name} wears {worn:?}");
        if let Some(rig) = HipRig::cached(ir) {
            for weapon in &weapons {
                let line = match (weapon.stow, weapon.held.stow) {
                    (Stow::Hip, Some(shape)) => {
                        let fit = crate::hilt_stow::fit::of(rig, &shape, weapon.side);
                        format!(
                            "belt {:.1} cm from the middle, measured {:.1}, lean {:?}, off {:?} mm",
                            fit.belt.x.abs() * 100.0,
                            rig.belt(weapon.side, shape.kind).x.abs() * 100.0,
                            fit.lean,
                            fit.gap.map(|gap| (gap * 1000.0).round()),
                        )
                    }
                    _ => {
                        let fixed = weapon.place(ir, None).map(|x| x.1);
                        let laid = weapon.place(ir, rests).map(|x| x.1);
                        let (Some(fixed), Some(laid)) = (fixed, laid) else {
                            continue;
                        };
                        format!(
                            "moved by {:.1} cm, turned by {:.0} degrees",
                            fixed.translation.distance(laid.translation) * 100.0,
                            fixed.rotation.angle_between(laid.rotation).to_degrees(),
                        )
                    }
                };
                let _ = writeln!(out, "  {:<28} {line}", weapon.label);
            }
        }
        let clips = clips(discovery, resolver, ir, order.clips)?;
        let firm = firm(&body);
        let bodies = (ir, firm.as_ref());
        let all: Vec<Vec<Option<Seen>>> = std::thread::scope(|scope| {
            let weapons = &weapons;
            let jobs: Vec<_> = (clips.iter())
                .map(|clip| scope.spawn(move || sweep(bodies, weapons, clip, rests, EVERY)))
                .collect();
            (jobs.into_iter())
                .map(|job| job.join().map_err(|_| "a thread failed".to_string()))
                .collect::<Result<_, _>>()
        })?;
        let _ = write!(out, "  {:<28}", "");
        for clip in &clips {
            let _ = write!(out, " {:>34}", clip.name);
        }
        out.push('\n');
        for (number, weapon) in weapons.iter().enumerate() {
            let _ = write!(out, "  {:<28}", weapon.label);
            for seen in &all {
                let text = seen[number].map_or("-".to_string(), |seen| {
                    format!(
                        "{:.0} @{:.2} {:.0}% off {:.0} end {:.0}",
                        seen.deepest * 1000.0,
                        seen.at,
                        seen.sunk * 100.0,
                        seen.off * 1000.0,
                        seen.end * 1000.0
                    )
                });
                let _ = write!(out, " {text:>34}");
            }
            out.push('\n');
        }
        if order.cloth {
            out.push_str(
                "  In loose cloth that moves, which knows the weapon or does not know it: deepest point (mm) @ time (s), \
                 share of the points deeper than 5 mm, share of the time with a point deeper than 10 mm\n",
            );
            out.push_str(&moving_cloth(&body, &weapons, &clips, rests)?);
        }
    }
    Ok(out)
}
