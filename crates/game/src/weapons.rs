//! What the characters of `kjk play` hold: their weapon models in hand and
//! their lightsabers' blades, drawn from the presented snapshots.
//!
//! - **Models.** A creature's are its UTC's right and left weapon slot items
//!   (`viewer::CreatureLoad::place`, `creature::weapon_model`); a player's
//!   are its sheet's base items at model variation 1 until the inventory
//!   (I19).
//!   KOTOR hangs a weapon at the body's `rhand` or `lhand` node, its grip at
//!   the node and its blade up the node's +Z; on JA's own body (`--body ja`)
//!   it hangs at the `*r_hand` or `*l_hand` bolt, turned so its +Z runs
//!   along the bolt's −X, as a JA blade leaves its hilt.
//! - **Which.** The weapon of the hand the fighter has out (`cast::weapon`)
//!   is in the right hand, as JA holds every weapon; two blades fight
//!   together (the dual style), the second in the left hand. The other is
//!   not shown in a fight; out of one, someone holding theirs in hand holds
//!   the left slot's item in the left hand, as reone hangs each equipped
//!   item at its own hand (the Bith musicians' instruments, in the left
//!   slot beside an empty pistol in the right).
//! - **When.** Readied in a fight (`armed`): out while the saber is lit or
//!   away, the fighter is in combat (the sim's `combat_until`), fights
//!   someone or is fought, and once dead; otherwise the hand does not grip
//!   them. The players' characters carry theirs then (`Stow`), and once
//!   their player holsters them (H) until they attack; everyone else holds
//!   theirs in hand all the time, as reone hangs a creature's equipped
//!   weapons in its hands (`Hands::carries`). A lightsaber carried at
//!   the hip hangs from a belt loop and swings on it (`hilt_stow`,
//!   `Wielded::hang_hilts`). They go while an animation
//!   that hides equipped items plays (`acting::hides_items`) and as a
//!   conversation hides them (`Hide`). They appear and go at once.
//!   A character without a fighter keeps them out.
//! - **The grip.** A blade weapon out is held JA's way
//!   (`asset_ja::rig::Grip`, `cast::BodyRig::gripped`): the hand turned so
//!   the hilt points as JA's `single_1` (`dual_1` for a double-bladed one)
//!   points in JA's hand, where the sim has its blades. A double-bladed
//!   lightsaber hilt hangs by its middle (between its blades' starts), as
//!   JA's is held; KOTOR holds it by one end, its model's origin. Its
//!   blades start at its ends and reach as far as JA's (`dual_1`'s hilt is
//!   22 cm longer).
//! - **Guns.** A gun's shape is read once from its model (`GunShape`): its
//!   muzzle (the `bullethook`), barrel and up, and its underside along the
//!   barrel, cut from its triangles. `cast` holds a gun out up and aimed
//!   with it (`asset_ja::rig::Aim`): the barrel down its shots' way, the
//!   other hand under it at the foregrip (`GunShape::foregrip`), each shot
//!   kicking as its blaster does (`handling`).
//! - **Blades.** A lightsaber hilt carries each blade as a saber mesh with
//!   crossed planes of its texture (`kotor_blades`); they are dropped and
//!   JA's blade drawn instead, from where the planes leave the hilt, at JA's
//!   length and radius (`single_1`'s, `dual_1`'s), in the blade texture's
//!   colour (`SaberColor::of_texture`; the hilt's model variation picks it:
//!   1 blue, 2 red, 3 green, 4 yellow, 5 violet); a colour JA has no blade
//!   of (K1's Heart of the Guardian and Mantle of the Force, orange and
//!   cyan; TSL's silver, cyan, viridian, bronze) is JA's blue blade
//!   recoloured by the KOTOR texture's own colour (`own_colour`), with
//!   KOTOR's hilt or a JA hilt drawn in its place. A mod can ship its
//!   own blade with its hilt: beside the planes, meshes of other textures
//!   that the hilt's power clips grow from nothing (Crazy34's blades carry
//!   a core and an inner glow, and a light). Such a blade is drawn as the
//!   mod made it, its planes, core and glow with their own textures and
//!   TXI blending, in place of JA's glow and core (`BladeSpec::meshes`). It
//!   grows, reaches and trails as JA's would, its trail and its light in
//!   the colour of the hilt's light. A mod can also give a blade a texture
//!   that is not added to the picture (its TXI has no `blending additive`,
//!   which every blade of both games has), as a blade with a black core
//!   needs. Light cannot show black, so such a blade is drawn as its own
//!   saber meshes and planes too (`BladeSpec::planes`, `blade_planes`).
//!   A crossguard hilt's side blades (its
//!   saber nodes that run across the hilt) are drawn too, each along its
//!   own node, as long and as wide against the main blade as the model
//!   has them, lit with the main blade; only the main blade cuts
//!   (`BladeSpec::follows`). A blade is lit
//!   as the sim lights it (`saber::blades::slots`: the saber on, a staff's
//!   second blade unless put out, none while the saber is away, none once
//!   its holder is dead), grows and shrinks as JA's do, and trails while the
//!   torso plays a saber move (`asset_ja::saber_trail_ms`). The gripping
//!   hand reaches for the sim's blade (`cast`, `Wielded::blades_in`), so it is drawn
//!   where it cuts.
//! - **Power.** A weapon model with power clips (`Power`: a quarterstaff,
//!   a force pike) unfolds by them while readied in hand and folds when
//!   put away; a lightsaber hilt's power is its JA blade instead.
//! - **Away.** A saber out of the hand (`SaberState::thrown`) hangs from the
//!   scene where the snapshots put it: flying out spun as JA spins it, back
//!   pointing away from its owner (`saber_flight`), lit and trailing (JA's
//!   `SABER_TRAIL_TIME`, 40 ms, a segment); knocked out it falls unlit,
//!   tumbling, then lies flat (stand-ins: JA tumbles it at random rates and
//!   bounces it).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use asset_ja::Bolt;
use asset_odyssey::hooks;
use asset_odyssey::model::{BladeShape, Matrix, MeshIr, ModelIr, Refusal};
use asset_odyssey::texture::{TextureFacts, TextureIr};
use bevy::prelude::*;
use sim::combat::saber::throw::Flight;
use sim::combat::saber::{Gun, Kit, blades};
use sim::combat::sheet::{Blaster, Sheet};
use sim::combat::{Fighter, Sheath};
use sim::skeleton::Hand;
use vfs::resolver::Resolver;

use crate::hilt_stow::hang::Pose;
use crate::hilt_stow::swing::{self, Swing};
use crate::hilt_stow::{self, HiltStowShape, HipMount, HipRig};
use crate::scene::LiveBlades;
use crate::settled::{InHand, InHands, Shape};
use crate::stow_fit::{ClothesMount, Follow, Rests, StandOff};
use crate::viewer::{self, BladeSpec, Placed, SaberColor};
use crate::viewer_ja::{self, Files};

/// Who holds weapons in a play scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    /// A creature, by its object index (a module's, or one made in play).
    Creature(u32),
    Seat(u8),
}

/// A weapon model in the scene and, for a lightsaber hilt, its blades'
/// indices in `LoadedScene::blades` (a double-bladed hilt's upper first)
/// and where each leaves the hilt; for a gun, its shape (`GunShape`).
#[derive(Debug, Clone)]
pub struct Held {
    pub model: usize,
    pub name: String,
    pub blades: Vec<usize>,
    /// For each of `blades`, the main blade it is lit with: its own number,
    /// or for a crossguard's side blade its main blade's.
    pub follows: Vec<usize>,
    pub ends: Vec<BladeEnd>,
    pub gun: Option<GunShape>,
    pub power: Option<PowerClips>,
    /// How the model lies when carried on the back, on the right side and
    /// on the left (`back_lay`).
    pub lay: [Transform; 2],
    /// A lightsaber hilt's shape, for hanging it from the belt
    /// (`hilt_stow`).
    pub stow: Option<HiltStowShape>,
    /// The outermost points of the model, for laying it against the clothes
    /// of a dressed body (`stow_fit`).
    pub outline: Arc<[Vec3]>,
    /// Its triangles, for the hands that close round it (`settled`).
    pub shape: Arc<Shape>,
}

/// Where a blade leaves its hilt and which way it runs, in the hilt's space
/// (metres).
pub type BladeEnd = (Vec3, Vec3);

/// A character's weapon models by weapon slot (right, left).
pub type Arms = [Option<Held>; 2];

/// A weapon model spawned in the scene: its root entity, its name, its
/// blades' indices in `LiveBlades` and ends, a gun's shape, and a powered
/// item's clips.
#[derive(Debug, Clone)]
pub struct Armed {
    pub root: Entity,
    pub name: String,
    pub blades: Vec<usize>,
    /// For each of `blades`, the main blade it is lit with (`Held::follows`).
    pub follows: Vec<usize>,
    pub ends: Vec<BladeEnd>,
    pub gun: Option<GunShape>,
    pub power: Option<Power>,
    /// How the model lies when carried on the back, on the right side and
    /// on the left (`back_lay`).
    pub lay: [Transform; 2],
    /// A lightsaber hilt's shape (`Held::stow`).
    pub stow: Option<HiltStowShape>,
    /// The outermost points of the model (`Held::outline`).
    pub outline: Arc<[Vec3]>,
    /// Its triangles (`Held::shape`). `None` where no hand closes round it.
    pub shape: Option<Arc<Shape>>,
}

/// Where the hand holds a weapon whose blades leave it at `ends`, in its
/// model's space. A double-bladed hilt is held at its middle, where JA's is
/// (its model's origin, where KOTOR holds it, is at one end). Every other
/// weapon is held at its origin.
fn middle(ends: &[BladeEnd]) -> Vec3 {
    match ends {
        [(first, first_dir), (second, second_dir), ..] if first_dir.dot(*second_dir) < 0.0 => {
            (*first + *second) / 2.0
        }
        _ => Vec3::ZERO,
    }
}

impl Held {
    /// Where the hand holds it, in its model's space.
    pub fn middle(&self) -> Vec3 {
        middle(&self.ends)
    }

    /// The weapon as spawned, `models` being the scene's by index.
    pub fn armed(&self, models: &[Option<(Entity, Vec<Entity>)>]) -> Option<Armed> {
        let (root, nodes) = models.get(self.model)?.as_ref()?;
        Some(self.spawned((*root, nodes), 0))
    }

    /// The weapon spawned later as `root` with its node entities, its
    /// blades `first_blade` on in `LiveBlades`
    /// (`game_render::spawn::Spawner::live_blades`).
    pub fn spawned(&self, (root, nodes): (Entity, &[Entity]), first_blade: usize) -> Armed {
        Armed {
            root,
            name: self.name.clone(),
            blades: self
                .blades
                .iter()
                .map(|blade| first_blade + blade)
                .collect(),
            follows: self.follows.clone(),
            ends: self.ends.clone(),
            gun: self.gun.clone(),
            power: self.power.as_ref().map(|clips| clips.bind(nodes)),
            lay: self.lay,
            stow: self.stow,
            outline: Arc::clone(&self.outline),
            shape: Some(self.shape.clone()),
        }
    }
}

/// A powered item's state clips, as its model names them: `off`,
/// `powerup`, `powered` and `powerdown` (K1's and TSL's quarterstaffs
/// and TSL's force pike unfold by them; K1's heavy repeaters and every
/// lightsaber hilt have them too).
const POWER_CLIPS: [&str; 4] = ["off", "powerup", "powered", "powerdown"];

/// A weapon model's power clips (`POWER_CLIPS`), before it is spawned.
#[derive(Debug, Clone)]
pub struct PowerClips([Option<crate::scene::Unbound>; 4]);

impl PowerClips {
    /// `ir`'s, for a model with a `powerup` or `powered` clip.
    fn of(ir: &ModelIr) -> Option<PowerClips> {
        let clips = POWER_CLIPS.map(|name| {
            let clip = std::sync::Arc::new(ir.animation(name)?.clone());
            crate::scene::unbound(ir, &clip)
        });
        (clips[1].is_some() || clips[2].is_some()).then_some(PowerClips(clips))
    }

    fn bind(&self, nodes: &[Entity]) -> Power {
        Power {
            clips: self.0.each_ref().map(|clip| clip.as_ref()?.bind(nodes)),
            on: false,
            since: None,
        }
    }
}

/// A spawned weapon's power: its clips (`POWER_CLIPS`) on its nodes,
/// whether it is powered, and since when (sim ms; `None` until it first
/// powers).
#[derive(Debug, Clone)]
pub struct Power {
    clips: [Option<crate::scene::Animator>; 4],
    on: bool,
    since: Option<f64>,
}

impl Power {
    /// Poses the model powered (`on`) or not at `ms` (sim ms), as TSL's
    /// executable powers a wielder's items as it readies them and unpowers
    /// them as it puts them away (K1's reads the same `baseitems.2da`
    /// power columns, `PoweredItem` and its sounds): `powerup` once, then `powered` (a pose,
    /// or looped); `powerdown` once, then `off`. The clip it shows.
    fn show(&mut self, on: bool, ms: f64, transforms: &mut Query<&mut Transform>) -> &'static str {
        if on != self.on {
            self.on = on;
            self.since = Some(ms);
        }
        let Some(since) = self.since else {
            // Never powered: as the model rests.
            for clip in self.clips.iter().flatten() {
                clip.rest(transforms);
            }
            return POWER_CLIPS[0];
        };
        let seconds = ((ms - since) / 1000.0).max(0.0) as f32;
        let (change, after) = if on { (1, 2) } else { (3, 0) };
        let changing = self.clips[change]
            .as_ref()
            .filter(|clip| seconds < clip.length());
        let (index, clip, at) = match (changing, &self.clips[after]) {
            (Some(clip), _) => (change, clip, seconds),
            // Settled: a pose (length 0, the staff's `powered` and `off`)
            // or a loop.
            (None, Some(clip)) => {
                let past = self.clips[change]
                    .as_ref()
                    .map_or(0.0, |clip| clip.length());
                (after, clip, clip.looped(seconds - past))
            }
            // No clip to settle in: the change's last pose.
            (None, None) => match &self.clips[change] {
                Some(clip) => (change, clip, clip.length()),
                None => return POWER_CLIPS[after],
            },
        };
        clip.pose(at, transforms);
        POWER_CLIPS[index]
    }
}

/// How far apart a gun's underside is read along its barrel (metres).
const PROFILE_STEP: f32 = 0.02;
/// The furthest from the grip the other hand holds a gun (metres).
const FOREGRIP: f32 = 0.3;
/// How deep (metres) along the barrel a gun's rear end is taken to be
/// (`GunShape::butt`).
const BUTT_DEPTH: f32 = 0.015;

/// A gun model's shape as its hold reads it, in its own space (metres):
/// where its shots leave it (its `bullethook` node, KOTOR's, else its
/// `muzzlehook`; one that shoots nothing, a stun baton, its tip: the end of
/// its longest axis furthest from the grip, the model's origin, where a
/// first-person eye holds it up as a gun, `cast::gun_aim`); its barrel, the
/// model's axis it is longest along, toward
/// the muzzle; its up, of the other two axes the one the muzzle lies
/// furthest along, toward it (above the grip, the model's origin); and its
/// underside and middle across, every `PROFILE_STEP` along the barrel from
/// the grip to as far as it is held (`FOREGRIP`); and the middle of its
/// rear end, the corners within `BUTT_DEPTH` of its rearmost along the
/// barrel (a rifle's stock against the shoulder).
#[derive(Debug, Clone)]
pub struct GunShape {
    pub muzzle: Vec3,
    pub barrel: Vec3,
    pub up: Vec3,
    pub butt: Vec3,
    /// The point of the gun placed in the shoulder when it is raised
    /// (`asset_ja::rig::Aim::butt`, `seat`).
    pub seat: Vec3,
    /// How high the gun's highest point stands along `up` from its origin
    /// (metres). This is the top of its sights, its scope or its body. A
    /// player who aims the gun in first person looks along it just over
    /// this height (`cast::gun_aim`).
    pub top: f32,
    /// How far to the gun's right (`barrel` crossed with `up`) the middle
    /// of its barrel's tip stands from `muzzle` (metres, under 0 to its
    /// left). The tip is every corner within `TIP_DEPTH` of the gun's
    /// foremost point along the barrel and within `TIP_HEIGHT` of the
    /// muzzle's height. A player who aims the gun in first person has the
    /// tip in the middle of the view, under the sight (`cast::gun_aim`).
    /// K1's blaster rifle (`w_blstrrfl_001`) has its `bullethook` 2 mm to
    /// the right of its barrel's middle.
    pub tip_across: f32,
    profile: Vec<(f32, f32)>,
}

/// How far back (metres) from a gun's foremost point its barrel's tip
/// reaches (`GunShape::tip_across`).
const TIP_DEPTH: f32 = 0.03;
/// How far above or below the muzzle (metres) a corner of the gun's front
/// end may stand to count as its barrel's tip (`GunShape::tip_across`).
const TIP_HEIGHT: f32 = 0.03;
/// The furthest (metres) the middle of a barrel's tip is taken to stand
/// across from the muzzle (`GunShape::tip_across`).
const TIP_ACROSS_MOST: f32 = 0.02;

/// How far (metres) below the top of a gun's rear end its seat in the
/// shoulder stands (`seat`). On the blaster rifle (`w_blstrrfl_001`) the
/// top of the stock stands 3.64 cm above the middle of its rear end.
const COMB_DROP: f32 = 0.0364;
/// The furthest (metres) a gun's seat may stand under the line of its
/// barrel through the muzzle (`seat`). A gun with no stock is then seated
/// at its receiver rather than at the bottom of its grip, so it is held as
/// high as a rifle.
const SEAT_UNDER_BARREL_MOST: f32 = 0.03;
/// How far (metres) along the barrel from its rearmost point a gun's rear
/// end is taken to reach, for its top and its side toward the face
/// (`seat`). The blaster carbine's scope starts 3 to 5 cm ahead of its
/// rearmost point.
const REAR_END: f32 = 0.03;
/// How much higher (metres) than the top of a gun's rear end a part of it
/// stands to count as its sight (`seat`): a scope, or a raised rail.
const SIGHT_RISE: f32 = 0.01;
/// The nearest (metres, along the barrel) a gun's sight starts ahead of its
/// seat (`seat`), so the sight stays in front of the eye. The blaster
/// rifle's starts 12.4 cm ahead. The scope of the yellow blaster carbine
/// (`w_blstrcrbn_003`) starts 8.1 cm ahead of where its rear end alone would
/// put the seat, and its rear touches the eye. At 11.5 cm its scope keeps
/// at least 1 cm from Carth's eye through a shot.
const SIGHT_NEAREST: f32 = 0.115;
/// How far (metres) under a gun's seat its grip may stand before the gun is
/// held further out (`seat`). The blaster rifle's grip stands 10 cm under
/// its seat.
const LOW_GRIP_FROM: f32 = 0.10;
/// How much further out (metres) a gun is held for each metre its grip
/// stands lower under its seat than `LOW_GRIP_FROM` (`seat`). A low grip
/// puts the trigger hand low in front of the chest, and its forearm runs up
/// through the chest to the elbow.
const LOW_GRIP_OUT: f32 = 1.0;
/// The furthest (metres) a low grip holds a gun further out (`seat`). The
/// heavy repeating blaster's grip stands 18.8 cm under its seat.
const LOW_GRIP_OUT_MOST: f32 = 0.045;
/// The least distance (metres) from the middle of a gun's seat across to
/// the side of its rear end toward the face (`seat`): half the width of the
/// blaster rifle's stock.
const CHEEK_SIDE: f32 = 0.022;

/// The point of a gun (its `triangles` in its own space, along `barrel`
/// with `up` its up) that a raised gun puts in the shoulder pocket
/// (`asset_ja::rig::POCKET`). The gun's rearmost point along the barrel is
/// `rearmost`, and the middle of its rear end is `butt`. The rules were
/// fitted so that the blaster rifle's seat is the middle of its rear end,
/// as it was before every gun had its own seat.
///
/// - Along the barrel, the middle of its rear end, unless its grip would
///   then stand nearer the shoulder than `asset_ja::rig::GRIP_NEAREST`.
///   Then the seat is a point behind the gun, so the gun is held further
///   out. The blaster carbine's rear end is 6.5 cm behind its grip, so the
///   carbine is held 9.4 cm further out than its rear end would put it.
///   A gun whose grip stands lower under its seat than `LOW_GRIP_FROM` is
///   held `LOW_GRIP_OUT` times as much further out again, at most
///   `LOW_GRIP_OUT_MOST`, so the trigger forearm stays out of the chest.
///   The blaster carbine with the long magazine (`w_blstrcrbn_004`) and the
///   disruptor rifle are held 4.5 cm further out.
/// - Further forward still when the gun's sight (any part more than
///   `SIGHT_RISE` higher than its rear end) would then start nearer than
///   `SIGHT_NEAREST` ahead of the seat.
/// - Its height, `COMB_DROP` below the top of the gun's rear end (within
///   `REAR_END` of its rearmost point). Every gun's rear end then stands as
///   high beside the cheek as the blaster rifle's stock. The middle of a
///   gun's rear end is no good for this, since not every gun has a stock.
///   The blaster carbine's rear end is the back of its grip, and its middle
///   stands 19 cm lower than the top of the gun there. The seat is never
///   more than `SEAT_UNDER_BARREL_MOST` under the line of the barrel, which
///   stands `barrel_high` above the grip. Without that limit, the blaster carbine's seat stood 19 cm
///   under its barrel, and the carbine was held above the head.
/// - Across, the middle of its rear end, or further out from the face on a
///   gun wider than the blaster rifle, so that the side of its rear end
///   toward the face stands where the blaster rifle's does. The heavy
///   repeating blaster's rear end reaches 10 cm toward the face.
fn seat(
    triangles: &[[Vec3; 3]],
    (barrel, up): (Vec3, Vec3),
    (rearmost, butt): (f32, Vec3),
    barrel_high: f32,
) -> Vec3 {
    let rear: Vec<Vec3> = (triangles.iter().flatten())
        .filter(|p| (rearmost..rearmost + REAR_END).contains(&p.dot(barrel)))
        .copied()
        .collect();
    let side = barrel.cross(up);
    let most = |of: Vec3, pick: fn(f32, f32) -> f32| rear.iter().map(|p| p.dot(of)).reduce(pick);
    let top = most(up, f32::max).unwrap_or(butt.dot(up));
    // Where its sight starts: the rearmost point higher than its rear end.
    let sight = (triangles.iter().flatten())
        .filter(|p| p.dot(up) > top + SIGHT_RISE)
        .map(|p| p.dot(barrel))
        .reduce(f32::min);
    let [ahead, ..] = asset_ja::rig::POCKET;
    // How far under the seat the grip (the gun's origin) stands.
    let high = (top - COMB_DROP).max(barrel_high - SEAT_UNDER_BARREL_MOST);
    let low_grip = ((high - LOW_GRIP_FROM).max(0.0) * LOW_GRIP_OUT).min(LOW_GRIP_OUT_MOST);
    let along = butt
        .dot(barrel)
        .min(ahead - asset_ja::rig::GRIP_NEAREST - low_grip)
        .min(sight.map_or(f32::INFINITY, |sight| sight - SIGHT_NEAREST));
    // The face is on the gun's left, toward its −side. A seat further
    // toward the −side holds the gun further from the face.
    let face = most(side, f32::min).unwrap_or(butt.dot(side));
    let across = butt.dot(side).min(face + CHEEK_SIDE);
    barrel * along + up * high + side * across
}

impl GunShape {
    /// Where the model itself says that its shots leave it.
    fn hook(model: &ModelIr) -> Option<Vec3> {
        ["bullethook", "muzzlehook"].iter().find_map(|hook| {
            let node = model.node(hook)?;
            Some(crate::scene::to_mat4(&node.world).w_axis.truncate())
        })
    }

    /// Whether the model itself says where its shots leave it.
    pub fn has_muzzle(model: &ModelIr) -> bool {
        GunShape::hook(model).is_some()
    }

    pub fn of(model: &ModelIr) -> Option<GunShape> {
        let hooked = GunShape::hook(model);
        // Its triangles in its own space.
        let triangles: Vec<[Vec3; 3]> = model
            .meshes
            .iter()
            .flat_map(|mesh| {
                let place = crate::scene::to_mat4(&model.nodes[mesh.node].world);
                let corner = move |i: u32| {
                    let p = mesh.positions.get(i as usize)?;
                    Some(place.transform_point3(Vec3::from_array(*p)))
                };
                let (corners, _) = mesh.indices.as_chunks::<3>();
                corners
                    .iter()
                    .filter_map(move |&[a, b, c]| Some([corner(a)?, corner(b)?, corner(c)?]))
            })
            .collect();
        if triangles.is_empty() {
            return None;
        }
        let (lo, hi) = triangles.iter().flatten().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        let longest = |a: &Vec3, b: &Vec3| (hi - lo).dot(*a).total_cmp(&(hi - lo).dot(*b));
        let muzzle = match hooked {
            Some(muzzle) => muzzle,
            None => {
                let axis = axes.into_iter().max_by(longest)?;
                let (near, far) = (lo.dot(axis), hi.dot(axis));
                axis * if far.abs() >= near.abs() { far } else { near }
            }
        };
        let toward = |axis: Vec3| axis * if muzzle.dot(axis) < 0.0 { -1.0 } else { 1.0 };
        let barrel = toward(axes.into_iter().max_by(longest)?);
        let up = toward(
            axes.into_iter()
                .filter(|axis| axis.dot(barrel) == 0.0)
                .max_by(|a, b| muzzle.dot(*a).abs().total_cmp(&muzzle.dot(*b).abs()))?,
        );
        let side = barrel.cross(up);
        let steps = (muzzle.dot(barrel).min(FOREGRIP) / PROFILE_STEP)
            .ceil()
            .max(0.0) as usize;
        let profile = (0..=steps)
            .map(|step| {
                let at = step as f32 * PROFILE_STEP;
                // Where the triangles cross the plane square to the barrel
                // there: its lowest, and its middle across.
                let crossings = triangles.iter().flat_map(|t| {
                    (0..3).filter_map(move |e| {
                        let (a, b) = (t[e], t[(e + 1) % 3]);
                        let (da, db) = (a.dot(barrel) - at, b.dot(barrel) - at);
                        (da * db <= 0.0 && da != db).then(|| a + (b - a) * (da / (da - db)))
                    })
                });
                let (under, lo, hi) = crossings.fold(
                    (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY),
                    |(under, lo, hi), p| {
                        let across = p.dot(side);
                        (under.min(p.dot(up)), lo.min(across), hi.max(across))
                    },
                );
                if under.is_finite() {
                    (under, (lo + hi) / 2.0)
                } else {
                    (muzzle.dot(up), 0.0)
                }
            })
            .collect();
        let rearmost = (triangles.iter().flatten())
            .map(|p| p.dot(barrel))
            .fold(f32::INFINITY, f32::min);
        let rear: Vec<Vec3> = (triangles.iter().flatten())
            .filter(|p| p.dot(barrel) <= rearmost + BUTT_DEPTH)
            .copied()
            .collect();
        let butt = rear.iter().sum::<Vec3>() / rear.len().max(1) as f32;
        let seat = seat(&triangles, (barrel, up), (rearmost, butt), muzzle.dot(up));
        let top = (triangles.iter().flatten())
            .map(|p| p.dot(up))
            .fold(muzzle.dot(up), f32::max);
        // The middle of the barrel's tip, across. A gun with no hook has
        // its muzzle read from its shape, so it has none to compare.
        let foremost = (triangles.iter().flatten())
            .map(|p| p.dot(barrel))
            .fold(f32::NEG_INFINITY, f32::max);
        let (left, right) = (triangles.iter().flatten())
            .filter(|p| p.dot(barrel) >= foremost - TIP_DEPTH)
            .filter(|p| (p.dot(up) - muzzle.dot(up)).abs() <= TIP_HEIGHT)
            .map(|p| p.dot(side))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), across| {
                (lo.min(across), hi.max(across))
            });
        let tip_across = if hooked.is_some() && left.is_finite() {
            ((left + right) / 2.0 - muzzle.dot(side)).clamp(-TIP_ACROSS_MOST, TIP_ACROSS_MOST)
        } else {
            0.0
        };
        Some(GunShape {
            muzzle,
            barrel,
            up,
            butt,
            seat,
            top,
            tip_across,
            profile,
        })
    }

    /// Where the other hand holds it, `share` of the way from the grip to
    /// the muzzle but no further than `FOREGRIP` (an arm's comfortable
    /// reach past the other hand): under it there, in its middle across.
    pub fn foregrip(&self, share: f32) -> Vec3 {
        let at = (self.muzzle.dot(self.barrel) * share).min(FOREGRIP);
        let step = ((at / PROFILE_STEP).round().max(0.0) as usize).min(self.profile.len() - 1);
        let (under, across) = self.profile[step];
        self.barrel * at + self.up * under + self.barrel.cross(self.up) * across
    }

    /// A pistol for the probes: `reach` metres from its grip to its muzzle
    /// along its barrel (+Y), its rear end 0.1 m behind the grip, its top
    /// 0.05 m up (+Z), and no profile.
    #[cfg(feature = "probes")]
    pub(crate) fn probe_pistol(reach: f32) -> GunShape {
        GunShape {
            muzzle: Vec3::new(0.0, reach, 0.04),
            barrel: Vec3::Y,
            up: Vec3::Z,
            butt: Vec3::new(0.0, -0.1, 0.0),
            seat: Vec3::new(0.0, -0.1, 0.0),
            top: 0.05,
            tip_across: 0.0,
            profile: vec![(0.0, 0.0)],
        }
    }

    /// How long the gun is (metres): from its muzzle to the middle of its
    /// rear end, along its barrel.
    pub fn length(&self) -> f32 {
        (self.muzzle - self.butt).dot(self.barrel)
    }

    /// This shape for its model drawn `scale` times as large about its
    /// origin, the grip (`eye_scale`). Its profile is read again every
    /// `PROFILE_STEP` along the larger or smaller gun.
    pub fn scaled(&self, scale: f32) -> GunShape {
        let scale = scale.max(1e-3);
        let reach = (self.muzzle.dot(self.barrel) * scale).min(FOREGRIP);
        let steps = (reach / PROFILE_STEP).ceil().max(0.0) as usize;
        let last = self.profile.len().saturating_sub(1);
        let profile = (0..=steps)
            .map(|step| {
                let unscaled = step as f32 * PROFILE_STEP / scale;
                let read = ((unscaled / PROFILE_STEP).round() as usize).min(last);
                self.profile.get(read).map_or(
                    (self.muzzle.dot(self.up) * scale, 0.0),
                    |&(under, across)| (under * scale, across * scale),
                )
            })
            .collect();
        GunShape {
            muzzle: self.muzzle * scale,
            barrel: self.barrel,
            up: self.up,
            butt: self.butt * scale,
            seat: self.seat * scale,
            top: self.top * scale,
            tip_across: self.tip_across * scale,
            profile,
        }
    }

    /// Where the left hand's palm lies on a pistol held in both hands: on
    /// the left side of its grip, over the fingers of the right hand that
    /// grips it (`BESIDE_GRIP`, `asset_ja::rig::SupportWay::Beside`).
    pub fn beside_grip(&self) -> Vec3 {
        let [ahead, down, left] = BESIDE_GRIP;
        self.barrel * ahead - self.up * down - self.barrel.cross(self.up) * left
    }
}

/// Where the left hand's palm lies on a pistol held in both hands
/// (`GunShape::beside_grip`): metres ahead of the grip along the barrel,
/// down from it, and to its left. The right hand grips the pistol at the
/// model's origin. Its fingers close round the front of the grip and end on
/// the grip's left side, so the left palm presses against them there. The
/// left fingers then wrap the front of the right ones.
///
/// The palm lies 2.5 cm behind the grip's origin, 0.5 cm over it and
/// 3.3 cm to its left. Drawn from KOTOR's own models, the base of the left
/// thumb then stands under the right thumb, 1 cm left of its middle joint,
/// and the back of the left thumb presses against the right hand, as in
/// Ready or Not's grip of a pistol in both hands. The left hand touches the
/// right hand all along its side.
///
/// Drawn the same way, the right hand round the blaster pistol
/// (`w_blstrpstl_001`, in KOTOR's pistol stance `g5r1`) reaches from 3.5 cm
/// under the grip's origin to 7 cm over it. Its fingertips end 2 to 3.4 cm
/// left of the grip's middle.
const BESIDE_GRIP: [f32; 3] = [-0.025, -0.005, 0.033];

/// How long KOTOR's blaster pistol is (metres): from its muzzle to the
/// middle of its rear end, along its barrel, as `GunShape::length` measures
/// it. K1's and TSL's blaster pistols (`w_blstrpstl_001`) are both this
/// long.
pub const KOTOR_PISTOL_LENGTH: f32 = 0.35;

/// How long a single pistol may be drawn before its holder's own eyes, as
/// a share of KOTOR's blaster pistol's length (`eye_scale`). A pistol of a
/// pair may be as long as the blaster pistol.
///
/// A pair's pistols are held nearer the eye, at the sides of the view, so a
/// single pistol of the same length would show far smaller. On the screen
/// it would cover 41% of the area that one gun of a pair covers. At 1.2 times
/// the length it covers as much as one gun of a pair, and its rear end
/// stands 0.16 m ahead of the eye, as a pair's do.
pub const SINGLE_PISTOL_CAP: f32 = 1.2;

/// How long a single pistol may be drawn when it is raised all the way to
/// the eye, as a share of KOTOR's blaster pistol's length (`eye_scale`).
///
/// At the sights the pistol is placed by its sights, so a longer pistol
/// reaches further out from the eye and never back into it. A pistol 0.6 m
/// long is drawn at 0.93 of its size at the sights. The cap at the hip
/// (`SINGLE_PISTOL_CAP`) would draw it at 0.7.
pub const SIGHTS_PISTOL_CAP: f32 = 1.6;

/// How large a pistol is drawn before the eyes of the body that holds it
/// (0 to 1, a share of its model's size).
///
/// - A single pistol at the hip longer than 1.2 times KOTOR's blaster
///   pistol (`SINGLE_PISTOL_CAP`, `KOTOR_PISTOL_LENGTH`) is shrunk to that
///   length.
/// - As it is raised to the eye (`sighted`, 0 to 1), the length it may keep
///   grows to 1.6 times the blaster pistol's (`SIGHTS_PISTOL_CAP`).
/// - A pistol of a pair (`pair`) longer than the blaster pistol is shrunk
///   to the blaster pistol's length.
///
/// A large pistol from a mod so does not fill the screen like a rifle. Seen
/// from outside, every pistol keeps its size. A pistol is held by its muzzle
/// at the hip and at the low ready (`fp_hands::GunPose`), so a shrunk
/// pistol's rear end stands no nearer the eye than a pistol of that
/// length's.
pub fn eye_scale(shape: &GunShape, pair: bool, sighted: f32) -> f32 {
    let most = if pair {
        KOTOR_PISTOL_LENGTH
    } else {
        let share = sighted.clamp(0.0, 1.0);
        KOTOR_PISTOL_LENGTH * (SINGLE_PISTOL_CAP + (SIGHTS_PISTOL_CAP - SINGLE_PISTOL_CAP) * share)
    };
    let length = shape.length();
    if length > most { most / length } else { 1.0 }
}

/// How a gun is held up and kicks (`asset_ja::rig::Aim`, `cast`): where the
/// other hand holds it, as a share of the way from the grip to the muzzle
/// (none for one hand); how far the wrist goes forward of where JA's pose
/// has it (metres); how long a shot's kick takes to peak and to settle
/// (ms), and the share of it that lingers and how long that takes to
/// settle (ms); its muzzle flash's colour, as a multiple of its model's;
/// and its flash before the eyes. How far a shot pushes the gun is the
/// firing motion's (`recoil::push`).
#[derive(Debug, Clone, Copy)]
pub struct Handling {
    pub support: Option<f32>,
    pub forward: f32,
    pub rise_ms: f32,
    pub settle_ms: f32,
    pub tail: (f32, f32),
    pub flash_tint: Vec3,
    pub eye_flash: EyeFlash,
}

/// A muzzle flash before the eyes the camera looks through: how much bigger
/// than its model; how long it stands at its brightest instead of playing
/// its clip (`blaster_view::Flash`, ms); and how brightly it lights what is
/// near (0 for no light).
#[derive(Debug, Clone, Copy)]
pub struct EyeFlash {
    pub scale: f32,
    pub lasts_ms: Option<f64>,
    pub glow: f32,
}

impl Handling {
    /// What shoots nothing: one hand, no kick.
    pub const STILL: Handling = Handling {
        support: None,
        forward: 0.0,
        rise_ms: 1.0,
        settle_ms: 1.0,
        tail: (0.0, 1.0),
        flash_tint: Vec3::ONE,
        eye_flash: EyeFlash {
            scale: crate::first_person::FLASH_SCALE,
            lasts_ms: None,
            glow: 0.0,
        },
    };

    /// How much of its kick a gun shows (0 to 1) `since` ms after its last
    /// shot: up over `rise_ms`, then settling. With a kick that lingers it
    /// rises from what was left of the shot `gap` ms before it. The settle
    /// is lowered by `KICK_CUT` and stretched back to the full height, so
    /// it reaches exactly nothing once it would fall below that share, and
    /// it never jumps there.
    pub fn kick(&self, since: f32, gap: Option<f32>) -> f32 {
        let (share, tail_ms) = self.tail;
        if since < 0.0 {
            0.0
        } else if since < self.rise_ms {
            let left = gap
                .filter(|_| share > 0.0)
                .map_or(0.0, |gap| self.kick(gap, None));
            left + (1.0 - left) * since / self.rise_ms
        } else {
            let after = since - self.rise_ms;
            let left = (1.0 - share) * (-after * 3.0 / self.settle_ms).exp()
                + share * (-after * 3.0 / tail_ms).exp();
            ((left - KICK_CUT) / (1.0 - KICK_CUT)).max(0.0)
        }
    }
}

/// The share of a shot's kick below which it is gone (`Handling::kick`).
const KICK_CUT: f32 = 0.01;

/// How far (metres) below a gun's underside the other hand's palm is held
/// (`GunShape::foregrip`, `cast::gun_aim`). The palm lies against the
/// underside of every gun but a repeating blaster. A repeating blaster is
/// much wider than a rifle where the other hand holds it. The fingers of a
/// hand against its underside would close round its far side and reach up
/// into its body. So the palm is held 3.5 cm lower under every repeating
/// blaster (`REPEATER_PALM_DROP`), and the fingers then end at its
/// underside.
pub fn support_drop(blaster: Option<Blaster>) -> f32 {
    match blaster {
        Some(Blaster::Repeater) => REPEATER_PALM_DROP,
        _ => 0.0,
    }
}

/// How far (metres) below a repeating blaster's underside the other hand's
/// palm is held (`support_drop`).
const REPEATER_PALM_DROP: f32 = 0.035;

/// How long a muzzle flash stands at its brightest before the eyes (ms): two
/// frames at 60 frames a second.
const FLASH_LASTS_MS: f64 = 30.0;

/// Each blaster's `Handling` (tuning, after the feel of a modern shooter's
/// rifle): a kick shoves the gun back into the shoulder and is still easing
/// out as the next shot comes, the camera turned a touch, with a flash that
/// fills the eye, its bolt's colour. The heavier the shot, the harder and
/// slower all of it: a pistol's flips up in one hand, a repeater's each shot
/// small and quick, its lingering share holding the gun back as it fires.
pub fn handling(blaster: Blaster) -> Handling {
    let (support, forward) = match blaster {
        Blaster::Pistol => (None, 0.0),
        Blaster::Repeater => (Some(0.45), 0.08),
        _ => (Some(0.5), 0.0),
    };
    // The kick's rise and settle (ms) and its tail (the camera turns with
    // the sim's kick, `sim::combat::bloom`); the flash's colour; its size
    // and light.
    let (rise_ms, settle_ms, tail) = match blaster {
        Blaster::Pistol => (30.0, 110.0, (0.35, 500.0)),
        Blaster::Rifle => (40.0, 90.0, (0.45, 600.0)),
        Blaster::Repeater => (20.0, 45.0, (0.5, 350.0)),
        Blaster::Bowcaster => (50.0, 140.0, (0.45, 800.0)),
        Blaster::Disruptor => (40.0, 150.0, (0.5, 900.0)),
        Blaster::Ion => (40.0, 100.0, (0.45, 600.0)),
        Blaster::Sonic => (35.0, 110.0, (0.4, 600.0)),
    };
    let flash_tint = match blaster {
        Blaster::Pistol | Blaster::Rifle => Vec3::new(1.0, 0.4, 0.3),
        Blaster::Repeater | Blaster::Disruptor => Vec3::new(0.7, 0.85, 1.0),
        Blaster::Bowcaster => Vec3::new(0.4, 1.0, 0.4),
        Blaster::Ion => Vec3::new(0.45, 0.65, 1.0),
        Blaster::Sonic => Vec3::new(0.9, 0.9, 1.0),
    };
    let (scale, glow) = match blaster {
        Blaster::Pistol => (0.8, 0.4),
        Blaster::Rifle => (1.0, 0.5),
        Blaster::Repeater => (0.6, 0.2),
        Blaster::Bowcaster => (1.0, 0.6),
        Blaster::Disruptor => (1.1, 0.7),
        Blaster::Ion => (0.9, 0.5),
        Blaster::Sonic => (1.0, 0.5),
    };
    Handling {
        support,
        forward,
        rise_ms,
        settle_ms,
        tail,
        flash_tint,
        eye_flash: EyeFlash {
            scale,
            lasts_ms: Some(FLASH_LASTS_MS),
            glow,
        },
    }
}

/// A JA saber the KOTOR hilts' blades take after: each blade's length and
/// the radius (units), and where each leaves its hilt (metres) and which
/// way it runs (the first's is what the hand's grip aims).
#[derive(Debug, Clone)]
pub struct JaSaber {
    pub lengths: Vec<f32>,
    pub radius: f32,
    pub ends: Vec<([f32; 3], [f32; 3])>,
}

impl JaSaber {
    /// The first blade's direction in the hilt.
    pub fn dir(&self) -> [f32; 3] {
        self.ends.first().map_or([0.0, 0.0, 1.0], |end| end.1)
    }
}

/// The JA sabers the sim's blades are (`sim::combat::saber::blades::SABERS`),
/// and the JA hilts KOTOR's lightsabers are drawn with (`with_hilts`).
#[derive(Debug, Clone)]
pub struct Sabers {
    pub single: JaSaber,
    pub staff: JaSaber,
    /// By what a `saber.hilt.<key>` setting names: a KOTOR hilt's model
    /// (lowercased, `w_lghtsbr_001`), or `single` / `double` for every
    /// hilt of one or two blades.
    pub hilts: BTreeMap<String, Arc<JaHilt>>,
}

/// How far (metres) from the hand each blade of JA's `dual_1` starts. The
/// blades of a double-bladed lightsaber reach as far from the hand as JA's do
/// (`arm`), so `Sabers::stand_in` needs this number.
const STAFF_BLADE_START: f32 = 0.292;

/// The settings that draw a KOTOR lightsaber with a JA hilt:
/// `saber.hilt.<key> = <.sab name>` (`Sabers::hilts` has the keys).
pub const HILT_SETTING: &str = "saber.hilt.";

/// A JA hilt (a `.sab` block's model, `kjk sabers` lists them) a KOTOR
/// lightsaber is drawn with, in the view alone: the sim's blades stay
/// `Sabers::single`'s or `staff`'s. Turned so its first blade runs up +Z
/// from the grip (its origin, where JA's hand holds it), as a KOTOR
/// hilt's; its meshes drawn whole, unskinned (a hilt's skeleton is one
/// bone at rest).
#[derive(Debug)]
pub struct JaHilt {
    pub sab: String,
    pub ir: ModelIr,
    /// Where each blade leaves it and which way it runs.
    pub ends: Vec<([f32; 3], [f32; 3])>,
}

impl JaHilt {
    /// `sab`'s hilt, turned to KOTOR's way.
    pub(crate) fn load(files: &Files, sab: &str) -> Result<JaHilt, String> {
        let (mut ir, blades, _) = viewer_ja::hilt(files, sab)?;
        let first = blades.first().ok_or(format!("saber {sab}: no blade"))?;
        let turn = Quat::from_rotation_arc(Vec3::from_array(first.dir).normalize(), Vec3::Z);
        let turned = |p: [f32; 3]| (turn * Vec3::from_array(p)).to_array();
        ir.nodes.truncate(1);
        if let Some(root) = ir.nodes.first_mut() {
            root.animated = false;
        }
        for mesh in &mut ir.meshes {
            mesh.node = 0;
            mesh.skinned = false;
            mesh.skin = None;
            for p in mesh.positions.iter_mut().chain(&mut mesh.normals) {
                *p = turned(*p);
            }
        }
        Ok(JaHilt {
            sab: sab.to_string(),
            ir,
            ends: blades
                .iter()
                .map(|blade| (turned(blade.origin), turned(blade.dir)))
                .collect(),
        })
    }

    /// Its model, named as the KOTOR hilt it stands for (`kotor`). It keeps
    /// the KOTOR hilt's refused saber meshes, which name the blade texture:
    /// the scene loads that texture by them, and a blade in a colour JA has
    /// no blade of (`BladeSpec::own`) takes its colour from it. Their node
    /// numbers are the KOTOR hilt's, so nothing places a blade by them here.
    fn model(&self, kotor: &ModelIr) -> ModelIr {
        let blades = (kotor.refusals.iter())
            .filter(|(_, refusal)| matches!(refusal, Refusal::SaberBlade { .. }))
            .cloned();
        ModelIr {
            name: kotor.name.clone(),
            refusals: self.ir.refusals.iter().cloned().chain(blades).collect(),
            ..self.ir.clone()
        }
    }

    /// Its blades, each as KOTOR's of the same place (`kotor`, its colour
    /// and look) from where JA's leaves this hilt.
    fn blades(&self, kotor: &[BladeSpec]) -> Vec<BladeSpec> {
        self.ends
            .iter()
            .zip(kotor)
            .map(|(&(origin, dir), spec)| BladeSpec {
                origin,
                dir,
                guard: 0.0,
                planes: moved(&spec.planes, (spec.origin, spec.dir), (origin, dir)),
                ..spec.clone()
            })
            .collect()
    }
}

impl Sabers {
    pub fn load(files: &Files) -> Result<Sabers, String> {
        let one = |name: &str| -> Result<JaSaber, String> {
            let (mut saber, hilt) = viewer_ja::saber_and_hilt(files, name)?;
            let ends: Vec<_> = asset_ja::blade_tags(&hilt, saber.lengths.len())
                .iter()
                .map(|tag| {
                    asset_ja::bolt(&hilt, tag)
                        .map(|bolt| viewer_ja::blade_axis(&bolt))
                        .ok_or(format!("{name}: {tag} has no bolt"))
                })
                .collect::<Result<_, _>>()?;
            saber.lengths.truncate(ends.len());
            Ok(JaSaber {
                lengths: saber.lengths,
                radius: saber.radius,
                ends,
            })
        };
        let [single, staff] = blades::SABERS;
        Ok(Sabers {
            single: one(single)?,
            staff: one(staff)?,
            hilts: BTreeMap::new(),
        })
    }

    /// These sabers with the JA hilts `settings` name (`HILT_SETTING`),
    /// and their textures; a hilt that does not load is said in `notes`
    /// and left KOTOR's. `[base, all]`: a hilt JA has is read from JA's
    /// own files, any other from a mod folder's too (Movie Duels').
    /// The sabers of a session without Jedi Academy
    /// (`session::odyssey_anim::JaAssets::StandIn`), matching JA's `single_1`
    /// (40 units) and `dual_1` (two 32-unit blades that start
    /// `STAFF_BLADE_START` from the hand), each with a radius of 3 along the
    /// hilt's axis. No JA hilt replaces a KOTOR hilt.
    pub fn stand_in() -> Sabers {
        let blade = |start: f32, up: f32| ([0.0, 0.0, start * up], [0.0, 0.0, up]);
        Sabers {
            single: JaSaber {
                lengths: vec![40.0],
                radius: 3.0,
                ends: vec![blade(0.0, 1.0)],
            },
            staff: JaSaber {
                lengths: vec![32.0, 32.0],
                radius: 3.0,
                ends: [1.0, -1.0].map(|up| blade(STAFF_BLADE_START, up)).into(),
            },
            hilts: BTreeMap::new(),
        }
    }

    pub fn with_hilts(
        mut self,
        [base, all]: [&Files; 2],
        settings: &BTreeMap<String, String>,
        notes: &mut Vec<String>,
    ) -> (Sabers, BTreeMap<String, TextureIr>) {
        // Each hilt, and the files it was read from (its textures' too).
        let mut loaded: BTreeMap<String, Option<(Arc<JaHilt>, &Files)>> = BTreeMap::new();
        for (key, sab) in settings {
            let Some(kotor) = key.strip_prefix(HILT_SETTING) else {
                continue;
            };
            let sab = sab.trim().to_ascii_lowercase();
            if sab.is_empty() {
                continue;
            }
            let hilt = loaded.entry(sab.clone()).or_insert_with(|| {
                let files = if base.has_saber(&sab) { base } else { all };
                JaHilt::load(files, &sab)
                    .inspect_err(|error| notes.push(format!("{key}: {error}; KOTOR's hilt stays")))
                    .ok()
                    .map(|hilt| (Arc::new(hilt), files))
            });
            if let Some((hilt, _)) = hilt {
                notes.push(format!(
                    "{key}: drawn with JA's {} ({} blade{})",
                    hilt.sab,
                    hilt.ends.len(),
                    if hilt.ends.len() == 1 { "" } else { "s" }
                ));
                self.hilts.insert(kotor.to_ascii_lowercase(), hilt.clone());
            }
        }
        let mut textures = BTreeMap::new();
        for files in [base, all] {
            let names: Vec<String> = loaded
                .values()
                .flatten()
                .filter(|(_, from)| std::ptr::eq(*from, files))
                .flat_map(|(hilt, _)| {
                    hilt.ir
                        .meshes
                        .iter()
                        .filter_map(|mesh| mesh.texture.clone())
                })
                .collect();
            if names.is_empty() {
                continue;
            }
            let (found, missing) = viewer_ja::textures(files, &names);
            textures.extend(found);
            notes.extend(
                missing
                    .iter()
                    .map(|name| format!("JA hilt texture {name}: not found")),
            );
        }
        (self, textures)
    }

    /// The JA hilt a KOTOR hilt (`model`, of `blades` blades) is drawn
    /// with: its model's, else its kind's (`single`, `double`), when that
    /// hilt has as many blades.
    fn hilt_for(&self, model: &str, blades: usize) -> Option<&JaHilt> {
        let kind = if blades > 1 { "double" } else { "single" };
        [model.to_ascii_lowercase().as_str(), kind]
            .iter()
            .find_map(|key| self.hilts.get(*key))
            .map(Arc::as_ref)
            .filter(|hilt| hilt.ends.len() == blades)
    }

    pub fn of(&self, double: bool) -> &JaSaber {
        if double { &self.staff } else { &self.single }
    }
}

/// The JA shaders the blades of every colour are drawn with.
pub fn shaders() -> Vec<String> {
    SaberColor::ALL
        .iter()
        .flat_map(|color| [color.glow(), color.core()])
        .chain([
            SaberColor::TRAIL.to_string(),
            crate::viewer_ja::second_stage(SaberColor::TRAIL),
        ])
        .collect()
}

/// Generates an RGBA8 procedural texture with clamp addressing for additive
/// or alpha-blended saber/effect shaders.
pub(crate) fn procedural_rgba8(
    width: u32,
    height: u32,
    blending: asset_odyssey::texture::Blending,
    mut pixel: impl FnMut(f32, f32) -> [f32; 4],
) -> TextureIr {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    let denom_x = (width.saturating_sub(1)).max(1) as f32;
    let denom_y = (height.saturating_sub(1)).max(1) as f32;
    for y in 0..height {
        let v = y as f32 / denom_y;
        for x in 0..width {
            let u = x as f32 / denom_x;
            let [r, g, b, a] = pixel(u, v);
            data.push((r.clamp(0.0, 1.0) * 255.0).round() as u8);
            data.push((g.clamp(0.0, 1.0) * 255.0).round() as u8);
            data.push((b.clamp(0.0, 1.0) * 255.0).round() as u8);
            data.push((a.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    let facts = asset_odyssey::texture::TextureFacts {
        blending,
        clamp: true,
        ..Default::default()
    };
    TextureIr {
        width,
        height,
        encoding: asset_odyssey::texture::Encoding::Rgba8,
        mips: vec![data],
        cube: false,
        frames: 1,
        facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

pub(crate) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Filmic outer-halo RGB, warm inner-halo tint RGB, and core-fringe RGB for
/// each standard blade colour, calibrated to `saber_capsule.wesl` (volumetric
/// outer glow + nearest-point core) and KOTOR crystal recolouring
/// (`coloured()`). Keeping the outer halo deeply saturated while confining
/// luminance warmth to the inner core avoids milky grey edges on electric blue
/// and violet blades.
fn blade_palette(color: SaberColor) -> ([f32; 3], [f32; 3], [f32; 3]) {
    match color {
        SaberColor::Blue => ([0.04, 0.15, 0.56], [0.15, 0.10, 0.00], [0.18, 0.52, 1.00]),
        SaberColor::Red => ([0.48, 0.005, 0.005], [0.02, 0.01, 0.01], [1.00, 0.05, 0.02]),
        SaberColor::Green => ([0.10, 0.48, 0.01], [0.05, 0.02, 0.01], [0.24, 1.00, 0.12]),
        SaberColor::Yellow => ([0.51, 0.43, 0.005], [0.02, 0.02, 0.00], [1.00, 0.86, 0.06]),
        SaberColor::Purple => ([0.34, 0.06, 0.48], [0.04, 0.06, 0.02], [0.78, 0.18, 1.00]),
        SaberColor::Orange => ([0.50, 0.22, 0.005], [0.03, 0.02, 0.005], [1.00, 0.46, 0.05]),
    }
}

/// Unified procedural lightsaber glow, tapered core, and two-stage swing-trail
/// textures keyed under JA's shader names. Used across every session (with or
/// without Jedi Academy) so volumetric `saber_capsule` blades, sprite fallback,
/// trails, KOTOR crystal recolouring, and grenade glows share one artifact-free
/// look.
pub fn procedural_blade_textures() -> BTreeMap<String, TextureIr> {
    use asset_odyssey::texture::Blending;
    const SIZE: u32 = 128;
    const CORE_H: u32 = 256;
    let mut map = BTreeMap::new();
    for color in SaberColor::ALL {
        let ([or, og, ob], [ir, ig, ib], [fr, fg, fb]) = blade_palette(color);
        let glow = procedural_rgba8(SIZE, SIZE, Blending::Additive, |u, v| {
            let dx = 2.0 * u - 1.0;
            let dy = 2.0 * v - 1.0;
            let r = (dx * dx + dy * dy).sqrt();
            if r >= 1.0 {
                return [0.0, 0.0, 0.0, 1.0];
            }
            let edge = smoothstep(1.0, 0.86, r);
            let halo = (-3.1 * r * r).exp() * edge;
            let inner = (-9.5 * r * r).exp() * edge;
            [
                (or * halo + ir * inner).min(1.0),
                (og * halo + ig * inner).min(1.0),
                (ob * halo + ib * inner).min(1.0),
                1.0,
            ]
        });
        let core = procedural_rgba8(SIZE, CORE_H, Blending::Additive, |u, v| {
            // Sleek upper-half taper and rounded tip (`v = 0` tip, `v = 0.85`
            // emitter base), matching JA's `*_line` core silhouette without a
            // flat white slab or fat outer fringe tail.
            let tip_round = smoothstep(0.01, 0.09, v).sqrt();
            let taper = (0.75 + 0.25 * smoothstep(0.35, 0.50, v)) * tip_round;
            let off = ((2.0 * u - 1.0).abs() / taper.max(1e-3)).min(1.0);
            if off >= 1.0 {
                return [0.0, 0.0, 0.0, 1.0];
            }
            let tip = smoothstep(0.0, 0.045, v);
            let base = smoothstep(1.0, 0.94, v);
            let env = tip * base;
            let white = (-3.6 * off * off - 6.0 * off.powi(4)).exp() * smoothstep(0.85, 0.55, off);
            let fringe = (-3.0 * off * off).exp() * smoothstep(1.0, 0.72, off);
            let mix = |f: f32, w: f32| (f * fringe * (1.0 - white) + w * white) * env;
            [mix(fr, 0.96), mix(fg, 0.96), mix(fb, 1.00), 1.0]
        });
        map.insert(color.glow(), glow);
        map.insert(color.core(), core);
    }
    // Two-stage swing trail matching JA's `blurglow` / `blurcore` profiles:
    // full-strength coloured ribbon (`trail`, attenuated by vertex `1 - age`
    // alpha) plus a bright white leading wedge (`trail_core`) that holds near
    // peak brightness across the front half of the arc before fading smoothly.
    let trail = procedural_rgba8(SIZE, SIZE, Blending::Additive, |u, v| {
        let along = smoothstep(1.0, 0.60, u).powf(0.75);
        let across = smoothstep(0.0, 0.16, v) * smoothstep(1.0, 0.86, v);
        let a = along * across;
        [a, a, a, 1.0]
    });
    let trail_core = procedural_rgba8(SIZE, SIZE, Blending::Additive, |u, v| {
        let along = smoothstep(0.84, 0.28, u).powf(0.75) * 0.93;
        let across = smoothstep(0.06, 0.22, v) * smoothstep(1.0, 0.90, v);
        let a = along * across;
        [a, a, a, 1.0]
    });
    map.insert(SaberColor::TRAIL.to_string(), trail);
    map.insert(
        crate::viewer_ja::second_stage(SaberColor::TRAIL),
        trail_core,
    );
    map
}

/// Procedural radial flare sprite for saber parry/clash flashes and mod FX
/// when Jedi Academy's `gfx/effects/saberFlare` texture is absent.
pub fn stand_in_flare_texture() -> TextureIr {
    use asset_odyssey::texture::Blending;
    procedural_rgba8(128, 128, Blending::Additive, |u, v| {
        let dx = 2.0 * u - 1.0;
        let dy = 2.0 * v - 1.0;
        let r = (dx * dx + dy * dy).sqrt();
        if r >= 1.0 {
            return [0.0, 0.0, 0.0, 1.0];
        }
        let edge = smoothstep(1.0, 0.84, r);
        let halo = (-3.2 * r * r).exp() * edge;
        let h_ray = (-36.0 * dy * dy).exp() * (-2.2 * dx * dx).exp() * 0.55;
        let v_ray = (-36.0 * dx * dx).exp() * (-2.2 * dy * dy).exp() * 0.35;
        let d1 = (dx + dy) * std::f32::consts::FRAC_1_SQRT_2;
        let d2 = (dx - dy) * std::f32::consts::FRAC_1_SQRT_2;
        let diag = ((-48.0 * d1 * d1).exp() * (-4.0 * d2 * d2).exp()
            + (-48.0 * d2 * d2).exp() * (-4.0 * d1 * d1).exp())
            * 0.25;
        let s = ((halo + (h_ray + v_ray + diag) * edge) * 1.05).min(1.0);
        [s, s * 0.96, s * 0.90, 1.0]
    })
}

/// The colour of a KOTOR blade texture (a glow round a bright dot, which
/// the game draws on crossed planes): its texels' colours weighted by their
/// brightness, scaled so the strongest channel is full. `None` for a
/// texture without light. Worked out once a texture name: every blade lit
/// after that takes it as it was.
pub fn own_colour(name: &str, texture: &TextureIr) -> Option<[f32; 3]> {
    static KNOWN: Mutex<BTreeMap<String, Option<[f32; 3]>>> = Mutex::new(BTreeMap::new());
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    *known
        .entry(name.to_string())
        .or_insert_with(|| texture_colour(texture))
}

fn texture_colour(texture: &TextureIr) -> Option<[f32; 3]> {
    let decoded = texture.decoded();
    let level = decoded.mips.first()?;
    let mut sum = [0.0f64; 3];
    for texel in level.as_chunks::<4>().0 {
        let rgb = [texel[0], texel[1], texel[2]].map(f64::from);
        let weight = rgb.into_iter().fold(0.0, f64::max);
        for (total, channel) in sum.iter_mut().zip(rgb) {
            *total += channel * weight;
        }
    }
    let most = sum.into_iter().fold(0.0, f64::max);
    (most > 0.0).then(|| sum.map(|total| (total / most) as f32))
}

/// The planes that a blade is drawn with in place of JA's glow and core,
/// from its own (`BladeSpec::planes`) and the facts of their textures.
///
/// Both games add every blade texture of theirs to the picture (its TXI says
/// `blending additive`), and JA's blade stands in for those. A mod's texture
/// without that word covers what is behind it by its alpha. That is how the
/// games show a black core, because added light cannot darken anything. When
/// one of a blade's textures is such a one, the blade is all of its planes,
/// those that add light first, so that a dark core covers its own halo.
/// Otherwise there are none. A texture without alpha would show as a solid
/// rectangle, so it does not count.
pub fn blade_planes<'a, 'f>(
    planes: &'a [MeshIr],
    facts: impl Fn(&str) -> Option<&'f TextureFacts>,
) -> Vec<(&'a MeshIr, bool)> {
    let mut drawn: Vec<(&MeshIr, bool)> = (planes.iter())
        .filter_map(|plane| {
            let facts = facts(plane.texture.as_deref()?)?;
            let covers = !facts.adds_light();
            (!covers || facts.alpha).then_some((plane, covers))
        })
        .collect();
    if !drawn.iter().any(|&(_, covers)| covers) {
        return Vec::new();
    }
    drawn.sort_by_key(|&(_, covers)| covers);
    drawn
}

/// How far `planes` reach from `origin` along `dir`, in metres.
pub fn planes_reach(planes: &[(&MeshIr, bool)], origin: Vec3, dir: Vec3) -> f32 {
    (planes.iter())
        .flat_map(|(plane, _)| &plane.positions)
        .map(|&p| (Vec3::from_array(p) - origin).dot(dir))
        .fold(0.0, f32::max)
}

/// The mean colour of what a texture covers, each texel weighted by its
/// alpha. It is the light of a blade that covers what is behind it, so a
/// black blade gives none (`blade_planes`).
pub fn covering_colour(texture: &TextureIr) -> [f32; 3] {
    let decoded = texture.decoded();
    let mut sum = [0.0f64; 4];
    for texel in decoded
        .mips
        .iter()
        .take(1)
        .flat_map(|m| m.as_chunks::<4>().0)
    {
        let alpha = f64::from(texel[3]);
        for (total, &channel) in sum.iter_mut().zip(&texel[..3]) {
            *total += f64::from(channel) * alpha;
        }
        sum[3] += alpha * 255.0;
    }
    [0, 1, 2].map(|c| (sum[c] / sum[3].max(1.0)) as f32)
}

/// `meshes` of a blade that starts at the first of a line's `from`, along
/// its second, moved to run from the start of `to` along it.
fn moved(meshes: &[MeshIr], from: ([f32; 3], [f32; 3]), to: ([f32; 3], [f32; 3])) -> Vec<MeshIr> {
    let turn = Quat::from_rotation_arc(Vec3::from_array(from.1), Vec3::from_array(to.1));
    let place = |p: [f32; 3]| {
        (Vec3::from_array(to.0) + turn * (Vec3::from_array(p) - Vec3::from_array(from.0)))
            .to_array()
    };
    (meshes.iter())
        .map(|mesh| MeshIr {
            positions: mesh.positions.iter().map(|&p| place(p)).collect(),
            normals: (mesh.normals.iter())
                .map(|&n| (turn * Vec3::from_array(n)).to_array())
                .collect(),
            ..mesh.clone()
        })
        .collect()
}

/// How far past a main blade's raw `origin` (along `dir`, up to `limit`
/// metres) the hilt's own metal geometry forms a closed 360-degree sleeve
/// around the blade axis. Measuring perimeter triangle-edge coverage across
/// 24 angular sectors advances the blade flush to cylindrical or polygonal
/// emitters on standard, short, and double-bladed hilts while stopping at the
/// true emitter mouth inside one-sided shrouds and two-sided U-cutout shrouds
/// (such as KOTOR's short and double-bladed sabers).
///
/// The second number is how far past the mouth the hilt's guard reaches: the
/// metal that covers at least half of the directions around the blade
/// (`BladeSpec::guard`). It is 0 for a hilt that ends at its mouth.
fn emitter_mouth(
    ir: &ModelIr,
    skip: impl Fn(&MeshIr) -> bool,
    origin: Vec3,
    dir: Vec3,
    limit: f32,
) -> (f32, f32) {
    const HILT_MAX_RADIUS: f32 = 0.05;
    const EMITTER_INSET: f32 = 0.003;
    const BINS: usize = 24;
    const BIN_WIDTH: f32 = std::f32::consts::TAU / BINS as f32;
    // Edges spanning more than ~149 degrees cut across the bore rather than
    // following the emitter perimeter.
    const MAX_EDGE_ARC: f32 = 2.6;
    if limit <= 0.0 {
        return (0.0, 0.0);
    }
    let ref_axis = if dir.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let axis_u = dir.cross(ref_axis).normalize();
    let axis_v = dir.cross(axis_u);
    let mut bin_max = [0.0f32; BINS];
    for mesh in &ir.meshes {
        if skip(mesh) {
            continue;
        }
        let Some(node) = ir.nodes.get(mesh.node) else {
            continue;
        };
        let w = &node.world;
        let project = |index: u32| -> Option<(f32, f32)> {
            let p = *mesh.positions.get(index as usize)?;
            let world = Vec3::new(
                w[0][0] * p[0] + w[0][1] * p[1] + w[0][2] * p[2] + w[0][3],
                w[1][0] * p[0] + w[1][1] * p[1] + w[1][2] * p[2] + w[1][3],
                w[2][0] * p[0] + w[2][1] * p[1] + w[2][2] * p[2] + w[2][3],
            );
            let rel = world - origin;
            let along = rel.dot(dir);
            let radial = rel - dir * along;
            let r2 = radial.length_squared();
            if r2 <= 1e-8 || r2 > HILT_MAX_RADIUS * HILT_MAX_RADIUS {
                return None;
            }
            let angle = radial
                .dot(axis_v)
                .atan2(radial.dot(axis_u))
                .rem_euclid(std::f32::consts::TAU);
            Some((along, angle))
        };
        for tri in mesh.indices.as_chunks::<3>().0 {
            let verts = [project(tri[0]), project(tri[1]), project(tri[2])];
            for e in 0..3 {
                let (Some((along0, a0)), Some((along1, a1))) = (verts[e], verts[(e + 1) % 3])
                else {
                    continue;
                };
                if along0.max(along1) <= 0.0 || along0.min(along1) >= limit {
                    continue;
                }
                let mut delta = a1 - a0;
                if delta > std::f32::consts::PI {
                    delta -= std::f32::consts::TAU;
                } else if delta < -std::f32::consts::PI {
                    delta += std::f32::consts::TAU;
                }
                if delta.abs() <= 1e-5 || delta.abs() > MAX_EDGE_ARC {
                    continue;
                }
                let (lo, hi) = if delta >= 0.0 {
                    (a0, a0 + delta)
                } else {
                    (a0 + delta, a0)
                };
                let first = (lo / BIN_WIDTH).floor() as isize;
                let last = (hi / BIN_WIDTH).floor() as isize;
                for b in first..=last {
                    let bin_lo = b as f32 * BIN_WIDTH;
                    let bin_hi = bin_lo + BIN_WIDTH;
                    let ov_lo = lo.max(bin_lo);
                    let ov_hi = hi.min(bin_hi);
                    if ov_hi <= ov_lo + 1e-6 {
                        continue;
                    }
                    let mid = 0.5 * (ov_lo + ov_hi);
                    let t = ((mid - a0) / delta).clamp(0.0, 1.0);
                    let along = along0 + (along1 - along0) * t;
                    if along > 0.0 && along < limit {
                        let idx = b.rem_euclid(BINS as isize) as usize;
                        bin_max[idx] = bin_max[idx].max(along);
                    }
                }
            }
        }
    }
    bin_max.sort_by(f32::total_cmp);
    let [mouth, guard_end] =
        [bin_max[0], bin_max[BINS / 2]].map(|along| (along - EMITTER_INSET).max(0.0));
    (mouth, guard_end - mouth)
}

/// Where a KOTOR hilt's blades run, and the hilt without them. A hilt's
/// blades are its saber meshes (the nodes' saber flag), which the model
/// reader refuses (with their boxes); most come with crossed planes drawn
/// flat with the same texture, some hilts (K1's and TSL's purple, gold,
/// cyan, viridian and silver ones) with saber meshes alone. Those planes
/// are dropped, and a JA blade is drawn for each group of planes and saber
/// mesh boxes: those above the grip run up +Z, those below it (a
/// double-bladed hilt's second blade) down −Z, each from its end nearest
/// the grip, as long. A main blade whose node leans, and whose planes lean
/// with it, runs along its node's line instead. A blade the mod ships (see
/// the module documentation) takes its meshes on its side of the grip, and
/// the hilt loses them too.
///
/// A crossguard hilt has more blades: short ones whose nodes run across
/// the hilt (their +Z more than 45° off the hilt's). Each node place and
/// direction they share is a side blade (`BladeSpec::follows`), drawn from
/// where its planes start, along its node's +Z, as long as its planes and
/// as wide against the main blade as they are, with its own shipped
/// meshes. It is lit with the main blade on its side of the grip. The main
/// blades come first. `None` for a model without blades (anything but a
/// lightsaber).
pub fn kotor_blades(mut ir: ModelIr) -> Option<(ModelIr, Vec<BladeSpec>)> {
    let textures: Vec<String> = ir.saber_textures().map(str::to_string).collect();
    let is_blade = |mesh: &MeshIr| {
        mesh.texture
            .as_ref()
            .is_some_and(|texture| textures.contains(texture))
    };
    let texture = textures.first();
    let ja_color = texture.and_then(|texture| SaberColor::of_texture(texture));
    let color = ja_color.unwrap_or(SaberColor::Blue);
    let own = texture.filter(|_| ja_color.is_none()).cloned();
    let place = |node: usize, p: [f32; 3]| Vec3::from_array(apply(&ir.nodes[node].world, p, 1.0));
    // The blade a mod ships (`BladeSpec::meshes`): every mesh the hilt's
    // power clips grow from nothing, when one of them is more than a plane
    // of the blade's texture.
    let shipped = ir
        .folded
        .iter()
        .any(|mesh| mesh.texture.is_some() && !is_blade(mesh));
    let parts: Vec<MeshIr> = ir
        .folded
        .iter()
        .filter(|mesh| shipped && mesh.texture.is_some())
        .map(|mesh| in_model(&ir, mesh))
        .collect();
    // The blade's planes as the games draw them (`BladeSpec::planes`): its
    // saber meshes, and the planes of its textures that are no shipped mesh
    // (`parts`), as the power clips grow them.
    let shapes = ir.refusals.iter().filter_map(|(_, refusal)| match refusal {
        Refusal::SaberBlade { shape, .. } => Some(&*shape.as_ref()?.0),
        _ => None,
    });
    let grown = |mesh: &MeshIr| ir.folded.iter().any(|folded| folded.node == mesh.node);
    let flat = (ir.folded.iter().filter(|_| !shipped))
        .chain(ir.meshes.iter().filter(|mesh| !grown(mesh)))
        .filter(|mesh| is_blade(mesh));
    let own_planes: Vec<MeshIr> = (shapes.chain(flat))
        .filter(|mesh| mesh.node < ir.nodes.len())
        .map(|mesh| in_model(&ir, mesh))
        .collect();
    let points = |mesh: &MeshIr| -> Vec<Vec3> {
        mesh.positions
            .iter()
            .copied()
            .map(Vec3::from_array)
            .collect()
    };
    // Where a node sits and which way its +Z runs, in the model's space.
    let node_line = |node: usize| {
        let w = &ir.nodes[node].world;
        let at = Vec3::new(w[0][3], w[1][3], w[2][3]);
        let along = Vec3::new(w[0][2], w[1][2], w[2][2]).normalize_or_zero();
        (at, along)
    };
    let across = |node: usize| node_line(node).1.z.abs() < std::f32::consts::FRAC_1_SQRT_2;
    // Each plane of the blades' texture with its node, in the model's
    // space: as the hilt rests, and as its power clips grow it.
    let rest_planes = ir.meshes.iter().filter(|m| is_blade(m)).map(|mesh| {
        let points = mesh.positions.iter().map(|&p| place(mesh.node, p));
        (mesh.node, points.collect::<Vec<_>>())
    });
    let grown_planes = (ir.folded.iter())
        .filter(|mesh| is_blade(mesh))
        .map(|mesh| (mesh.node, points(&in_model(&ir, mesh))));
    let planes: Vec<(usize, Vec<Vec3>)> = rest_planes.collect();
    let grown_planes: Vec<(usize, Vec<Vec3>)> = grown_planes.collect();
    // Each piece of a blade: its node and its points in the model's space.
    // Every blade plane, every shipped mesh, and each saber mesh's box's
    // corners (a hilt whose planes are all saber meshes has only those).
    // A side blade without shipped meshes is its planes as the power clips
    // grow them too: some hilts rest with their planes shrunk to nothing.
    let boxes = ir.refusals.iter().filter_map(|(_, refusal)| {
        let Refusal::SaberBlade {
            node,
            bounds: b,
            shape,
            ..
        } = refusal
        else {
            return None;
        };
        let node = *node;
        ir.nodes.get(node)?;
        // Some tools write an empty box. The blade is then as long as its
        // vertices say.
        if *b == [0.0; 6]
            && let Some(BladeShape(shape)) = shape
        {
            return Some((node, points(&in_model(&ir, shape))));
        }
        let corners = (0..8).map(|c: usize| {
            let pick = |axis: usize| b[axis + 3 * ((c >> axis) & 1)];
            place(node, [pick(0), pick(1), pick(2)])
        });
        Some((node, corners.collect()))
    });
    let grown = (grown_planes.iter())
        .filter(|(node, _)| !shipped && across(*node))
        .cloned();
    let pieces: Vec<(usize, Vec<Vec3>)> = (planes.iter().cloned())
        .chain(parts.iter().map(|mesh| (mesh.node, points(mesh))))
        .chain(boxes)
        .chain(grown)
        .collect();
    // Above the grip (0) or below it (1).
    let group_of = |points: &[Vec3]| {
        let centre = points.iter().sum::<Vec3>() / points.len().max(1) as f32;
        usize::from(centre.z < 0.0)
    };
    // (low, high) of the main blades above and below the grip.
    let mut groups = [(Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)); 2];
    for (_, points) in pieces.iter().filter(|(node, _)| !across(*node)) {
        let group = &mut groups[group_of(points)];
        for &p in points {
            group.0 = group.0.min(p);
            group.1 = group.1.max(p);
        }
    }
    // The light a shipped blade casts: the colour of the hilt's light on
    // its side of the grip, which the power clips turn on with the blade.
    let light = |below: usize| {
        ir.lights
            .iter()
            .find(|light| group_of(&[place(light.node, [0.0; 3])]) == below)
            .map(|light| light.color)
    };
    // How far a blade's core reaches from `origin` along `dir` (its glow
    // and planes, without one): the end of the blade as it shows.
    let reach_of = |meshes: &[MeshIr], origin: Vec3, dir: Vec3| {
        let reach = |mesh: &MeshIr| {
            (mesh.positions.iter())
                .map(|&p| (Vec3::from_array(p) - origin).dot(dir))
                .fold(0.0, f32::max)
        };
        let cores = meshes.iter().filter(|mesh| !is_blade(mesh));
        (cores.map(reach).reduce(f32::max))
            .or_else(|| meshes.iter().map(reach).reduce(f32::max))
            .unwrap_or(0.0)
    };
    // The size of the planes `ours` takes, resting or grown, about a
    // blade's line: how wide they spread from it, and how long they run
    // along it.
    let size_of = |ours: &dyn Fn(usize, &[Vec3]) -> bool, origin: Vec3, dir: Vec3| {
        let points = (planes.iter().chain(&grown_planes))
            .filter(|(node, points)| ours(*node, points))
            .flat_map(|(_, points)| points);
        let (mut width, mut low, mut high) = (0.0f32, f32::MAX, f32::MIN);
        for &p in points {
            width = width.max((p - origin).reject_from_normalized(dir).length());
            let along = (p - origin).dot(dir);
            (low, high) = (low.min(along), high.max(along));
        }
        (width, (high - low).max(0.0))
    };
    let spec =
        |origin: Vec3, dir: Vec3, length: f32, meshes: Vec<MeshIr>, light: Option<[f32; 3]>| {
            let light = light.filter(|_| !meshes.is_empty());
            let reach = reach_of(&meshes, origin, dir);
            let spec = BladeSpec::new(
                origin.to_array(),
                dir.to_array(),
                length / asset_ja::UNIT,
                3.0,
                color,
            );
            BladeSpec {
                own: own.clone().filter(|_| light.is_none()),
                trail_color: light.unwrap_or(spec.trail_color),
                meshes,
                reach,
                ..spec
            }
        };
    // The line of a main blade that leans: where it starts, which way it
    // runs and how long it is. `None` for an upright blade.
    let leaning = |below: usize, centre: Vec3| {
        let ours: Vec<&(usize, Vec<Vec3>)> = (pieces.iter())
            .filter(|(node, points)| !across(*node) && group_of(points) == below)
            .collect();
        let (at, along) = node_line(ours.first()?.0);
        let one_way = (ours.iter()).all(|(node, _)| node_line(*node).1.dot(along) > SIDE_SAME_WAY);
        if along.z.abs() > UPRIGHT || !one_way {
            return None;
        }
        // Some hilts have a turned node and planes that stand upright all
        // the same, so the planes decide.
        let points = || ours.iter().flat_map(|(_, points)| points);
        let off = |from: Vec3, way: Vec3| {
            (points().map(|&p| (p - from).reject_from_normalized(way).length())).fold(0.0, f32::max)
        };
        if off(at, along) >= off(centre, Vec3::Z) {
            return None;
        }
        let dir = along * if below == 0 { 1.0 } else { -1.0 } * along.z.signum();
        let (low, high) = (points().map(|&p| (p - at).dot(dir)))
            .fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
        Some((at + dir * low, dir, high - low))
    };
    let mut mains = Vec::new();
    let mut blades: Vec<BladeSpec> = Vec::new();
    for (below, (low, high)) in groups.iter().enumerate() {
        if low.z > high.z {
            continue;
        }
        let centre = (*low + *high) / 2.0;
        let (raw_origin, dir, long) = leaning(below, centre).unwrap_or_else(|| {
            let (start, dir) = if below == 0 {
                (low.z, Vec3::Z)
            } else {
                (high.z, Vec3::NEG_Z)
            };
            let origin = Vec3::new(centre.x, centre.y, start);
            (origin, dir, high.z - low.z)
        });
        let meshes: Vec<MeshIr> = (parts.iter())
            .filter(|mesh| !across(mesh.node) && group_of(&points(mesh)) == below)
            .cloned()
            .collect();
        let main = |node: usize, points: &[Vec3]| !across(node) && group_of(points) == below;
        let size = size_of(&main, raw_origin, dir);
        mains.push((below, size));
        // A hilt resting with its planes shrunk to nothing is as long as
        // its grown planes.
        let raw_length = Some(long).filter(|&length| length > 0.0).unwrap_or(size.1);
        // KOTOR's saber blade planes (especially short and double-bladed hilts)
        // often start several centimetres inside the metal emitter sleeve.
        // Advance the blade origin to the closed emitter mouth so the 3D
        // capsule does not outline the narrower hilt cylinder, while keeping
        // `raw_length` for short-saber detection.
        let (advance, guard) = if meshes.is_empty() {
            emitter_mouth(&ir, is_blade, raw_origin, dir, raw_length * 0.5)
        } else {
            (0.0, 0.0)
        };
        let origin = raw_origin + dir * advance;
        blades.push(BladeSpec {
            guard,
            planes: (own_planes.iter())
                .filter(|mesh| main(mesh.node, &points(mesh)))
                .cloned()
                .collect(),
            ..spec(origin, dir, raw_length, meshes, light(below))
        });
    }
    if blades.is_empty() {
        return None;
    }
    // The side blades: the pieces across the hilt, by the node place and
    // direction they share.
    let mut sides: Vec<(Vec3, Vec3, Vec<usize>)> = Vec::new();
    for &(node, _) in pieces.iter().filter(|(node, _)| across(*node)) {
        let (at, along) = node_line(node);
        let same = |(a, d, _): &&mut (Vec3, Vec3, Vec<usize>)| {
            a.distance(at) < SIDE_SAME_PLACE && d.dot(along) > SIDE_SAME_WAY
        };
        match sides.iter_mut().find(same) {
            Some((_, _, nodes)) => nodes.push(node),
            None => sides.push((at, along, vec![node])),
        }
    }
    for (at, along, nodes) in sides {
        let ours = |node: usize, _: &[Vec3]| nodes.contains(&node);
        let spread: Vec<f32> = (pieces.iter())
            .filter(|(node, _)| nodes.contains(node))
            .flat_map(|(_, points)| points.iter().map(|&p| (p - at).dot(along)))
            .collect();
        let (low, high) = spread
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
        // The blade runs the way most of it lies from its node.
        let (dir, start, length) = if high >= -low {
            (along, low.max(0.0), high - low.max(0.0))
        } else {
            (-along, (-high).max(0.0), -low - (-high).max(0.0))
        };
        if length <= 0.0 {
            continue;
        }
        let origin = at + dir * start;
        let below = group_of(&[origin]);
        let follows = (mains.iter())
            .position(|(group, _)| *group == below)
            .unwrap_or(0);
        let (main_width, main_span) = mains[follows].1;
        let (width, span) = size_of(&ours, origin, dir);
        let meshes: Vec<MeshIr> = (parts.iter())
            .filter(|mesh| nodes.contains(&mesh.node))
            .cloned()
            .collect();
        let main = &blades[follows];
        let side = spec(origin, dir, length, meshes, light(below));
        // Its size against the main blade's, by their planes.
        let share = |side: f32, main: f32| (side > 0.0 && main > 0.0).then(|| side / main);
        blades.push(BladeSpec {
            length: share(span, main_span).map_or(side.length, |share| main.length * share),
            radius: main.radius * share(width, main_width).unwrap_or(1.0),
            follows: Some(follows),
            planes: (own_planes.iter())
                .filter(|mesh| nodes.contains(&mesh.node))
                .cloned()
                .collect(),
            ..side
        });
    }
    let grown: Vec<usize> = parts.iter().map(|mesh| mesh.node).collect();
    ir.meshes
        .retain(|m| !is_blade(m) && !grown.contains(&m.node));
    Some((ir, blades))
}

/// The cosine of the angle off the hilt's own line up to which a main blade
/// is an upright one: 1 degree.
const UPRIGHT: f32 = 0.999_85;

/// Two side blade pieces whose nodes are closer than this (metres) and
/// run the same way (`SIDE_SAME_WAY`) are one blade.
const SIDE_SAME_PLACE: f32 = 0.005;

/// The cosine of the angle under which two side blade nodes run the same
/// way.
const SIDE_SAME_WAY: f32 = 0.99;

/// `p` through `w`: a point moved by its translation too (`point` 1), a
/// direction only turned (`point` 0).
fn apply(w: &Matrix, p: [f32; 3], point: f32) -> [f32; 3] {
    [0, 1, 2].map(|r| w[r][0] * p[0] + w[r][1] * p[1] + w[r][2] * p[2] + w[r][3] * point)
}

/// `mesh` (one of `ir`'s) with its vertices and normals where its node puts
/// them in the model's space.
pub(crate) fn in_model(ir: &ModelIr, mesh: &MeshIr) -> MeshIr {
    let w = &ir.nodes[mesh.node].world;
    MeshIr {
        positions: mesh.positions.iter().map(|&p| apply(w, p, 1.0)).collect(),
        normals: mesh.normals.iter().map(|&n| apply(w, n, 0.0)).collect(),
        ..mesh.clone()
    }
}

/// A single blade whose KOTOR planes are shorter than this (units) is a
/// short lightsaber's. The short lightsabers' planes are 33.6 units long in
/// K1 and TSL, and the regular ones' 40.3 units.
const SHORT_PLANES_BELOW: f32 = 37.0;

/// Readies one character's weapon models (`slots`, by model index) to be
/// held: a lightsaber hilt loses its planes and gets a live JA blade for
/// each (see the module documentation), pushed onto `blades`.
/// `lightsabers` says whether each slot's item is a lightsaber, `None` when
/// that is not known. Only an item known not to be one (a vibroblade whose
/// model carries saber nodes for its slash effect) gets a swing trail in
/// place of a lit blade. A model with saber nodes whose item is not known
/// is armed as a lightsaber.
pub fn arm(
    models: &mut [Placed],
    blades: &mut Vec<BladeSpec>,
    slots: [Option<usize>; 2],
    lightsabers: [Option<bool>; 2],
    sabers: &Sabers,
    notes: &mut Vec<String>,
) -> Arms {
    [0, 1].map(|hand| {
        let (model, lightsaber) = (slots[hand], lightsabers[hand]);
        let placed = models.get_mut(model?)?;
        let mut held = Held {
            model: model?,
            name: placed.ir.name.clone(),
            blades: Vec::new(),
            follows: Vec::new(),
            ends: Vec::new(),
            gun: GunShape::of(&placed.ir),
            power: PowerClips::of(&placed.ir),
            lay: [Transform::IDENTITY; 2],
            stow: None,
            outline: Arc::default(),
            shape: Arc::default(),
        };
        if let Some((hilt, specs)) = kotor_blades(placed.ir.clone()) {
            let (specs, sides): (Vec<BladeSpec>, Vec<BladeSpec>) =
                specs.into_iter().partition(|spec| spec.follows.is_none());
            if lightsaber == Some(false) {
                // Non-lightsaber melee weapons (e.g. HQ Vibro Weapons + Effects)
                // carry `FLAG_SABER` slash-effect meshes rather than a lit beam.
                // Strip the static slash planes and emit a swing-trail-only blade.
                placed.ir = hilt;
                for (n, spec) in specs.into_iter().enumerate() {
                    held.blades.push(blades.len());
                    held.follows.push(n);
                    held.ends
                        .push((Vec3::from_array(spec.origin), Vec3::from_array(spec.dir)));
                    let trail_color = if spec.own.is_none()
                        && spec.trail_color == SaberColor::Blue.trail()
                    {
                        [0.65, 0.72, 0.80]
                    } else {
                        spec.trail_color
                    };
                    blades.push(BladeSpec {
                        model: held.model,
                        length: spec.length.max(10.0),
                        radius: spec.radius,
                        live: true,
                        trail_only: true,
                        trail_color,
                        meshes: Vec::new(),
                        planes: Vec::new(),
                        reach: 0.0,
                        ..spec
                    });
                }
                held.lay = back_lay(&placed.ir, held.gun.as_ref());
                held.outline = outline(&placed.ir);
                held.shape = Shape::of(&placed.ir);
                return Some(held);
            }
            // A JA hilt the settings name in its place (`Sabers::hilts`),
            // its blades leaving it where JA's do; it has no side blades.
            let (hilt, specs, sides) = match sabers.hilt_for(&held.name, specs.len()) {
                Some(ja) => (ja.model(&hilt), ja.blades(&specs), Vec::new()),
                None => (hilt, specs, sides),
            };
            // A short lightsaber's single blade has shorter planes.
            let short = matches!(specs.as_slice(), [one] if one.length < SHORT_PLANES_BELOW);
            let all: Vec<BladeSpec> = specs.iter().chain(&sides).cloned().collect();
            held.stow = Some(hilt_stow::shape(&hilt, &all, short));
            placed.ir = hilt;
            // A lightsaber's power is its JA blade, lit as the sim lights it.
            held.power = None;
            let ja = sabers.of(specs.len() > 1);
            // A double-bladed hilt is held by its middle (`Wielded::new`);
            // each blade reaches as far past the middle as JA's does, its
            // hilt being shorter than JA's.
            let middle = match specs.as_slice() {
                [first, second, ..] => {
                    Some((Vec3::from_array(first.origin) + Vec3::from_array(second.origin)) / 2.0)
                }
                _ => None,
            };
            let mut drawn = Vec::new();
            for (n, spec) in specs.into_iter().enumerate() {
                let longer = middle.zip(ja.ends.get(n)).map_or(0.0, |(middle, end)| {
                    (Vec3::from_array(end.0).length()
                        - Vec3::from_array(spec.origin).distance(middle))
                        / asset_ja::UNIT
                });
                // A short lightsaber's blade is shorter by the sim's share.
                let share = if middle.is_none() && spec.length < SHORT_PLANES_BELOW {
                    sim::combat::saber::blades::SHORT_SABER_SHARE
                } else {
                    1.0
                };
                let length = ja
                    .lengths
                    .get(n)
                    .or(ja.lengths.first())
                    .map(|length| (length + longer) * share);
                notes.push(format!(
                    "{}: blade {n} {} from {:?} along {:?}, KOTOR's planes {:.1} units, JA's {length:?}",
                    held.name, spec.glow, spec.origin, spec.dir, spec.length
                ));
                held.blades.push(blades.len());
                held.follows.push(n);
                held.ends
                    .push((Vec3::from_array(spec.origin), Vec3::from_array(spec.dir)));
                let length = length.unwrap_or(spec.length);
                drawn.push((spec.length, spec.reach, spec.radius, length));
                blades.push(BladeSpec {
                    model: held.model,
                    length,
                    radius: ja.radius,
                    live: true,
                    ..spec
                });
            }
            // A crossguard's side blades keep their size against the main
            // blade they are lit with, as the model has them: their shipped
            // cores' reach against its core's, else their planes' length
            // against its planes'.
            for side in sides {
                let n = side.follows.unwrap_or(0);
                let Some(&(planes, reach, radius, length)) = drawn.get(n) else {
                    continue;
                };
                let share = if side.reach > 0.0 && reach > 0.0 {
                    side.reach / reach
                } else if planes > 0.0 {
                    side.length / planes
                } else {
                    continue;
                };
                notes.push(format!(
                    "{}: side blade of blade {n} from {:?} along {:?}, KOTOR's planes {:.1} units",
                    held.name, side.origin, side.dir, side.length
                ));
                held.blades.push(blades.len());
                held.follows.push(n);
                blades.push(BladeSpec {
                    model: held.model,
                    length: length * share,
                    radius: ja.radius * side.radius / radius,
                    live: true,
                    ..side
                });
            }
        }
        held.lay = back_lay(&placed.ir, held.gun.as_ref());
        held.outline = outline(&placed.ir);
        held.shape = Shape::of(&placed.ir);
        Some(held)
    })
}

/// The outermost points of the weapon model `ir` (`Held::outline`). The long
/// blades of KOTOR have corners at their ends only, so points along the edges
/// count too.
fn outline(ir: &ModelIr) -> Arc<[Vec3]> {
    let mut points = Vec::new();
    for mesh in &ir.meshes {
        let mesh = in_model(ir, mesh);
        let at = |corner: u32| mesh.positions.get(corner as usize).copied();
        points.extend(mesh.positions.iter().copied().map(Vec3::from_array));
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                let (Some(from), Some(to)) = (at(from), at(to)) else {
                    continue;
                };
                points.extend(crate::stow_fit::along(from.into(), to.into()));
            }
        }
    }
    crate::stow_fit::outline(points.into_iter()).into()
}

/// The radius of the rod that stands for a weapon without a blade of light
/// (`rod`), in metres.
pub(crate) const ROD: f32 = 0.02;

/// The ends of a rod through a sword, a staff or another weapon without a blade
/// of light, from the outermost points of its model (`Held::outline`). Loose
/// cloth keeps off the rod. A sword reaches from its grip in one direction, and
/// a staff reaches from its middle in both. None for a model without points.
pub(crate) fn rod(outline: &[Vec3]) -> Option<[Vec3; 2]> {
    /// The points this near to an end of the weapon say where that end is, in
    /// metres.
    const TIP: f32 = 0.03;
    let low = outline.iter().copied().reduce(Vec3::min)?;
    let high = outline.iter().copied().reduce(Vec3::max)?;
    let axis = (high - low).max_position();
    // The round ends of the rod reach as far as the weapon.
    let inside = ROD.min((high[axis] - low[axis]) / 2.0);
    let end = |at: f32, inward: f32| {
        let tip = outline
            .iter()
            .filter(|point| (point[axis] - at).abs() <= TIP);
        let count = tip.clone().count().max(1) as f32;
        let mut end = tip.sum::<Vec3>() / count;
        end[axis] = at + inward;
        end
    };
    Some([end(low[axis], inside), end(high[axis], -inside)])
}

/// Whether each of `sheet`'s two hands holds a lightsaber, for `arm`. A
/// hand that holds a melee weapon, blaster, or stun baton holds none. For a
/// hand with no weapon equipped, it is not known (`None`).
pub fn sheet_lightsabers(sheet: &Sheet) -> [Option<bool>; 2] {
    let kit = Kit::of(sheet);
    [0, 1].map(|hand| match kit.held(hand) {
        sim::combat::saber::Held::Blade(blade) => Some(blade.saber),
        sim::combat::saber::Held::Blaster(_) => Some(false),
        sim::combat::saber::Held::Other if sheet.weapons[usize::from(hand)].is_some() => {
            Some(false)
        }
        _ => None,
    })
}

/// The models of `sheet`'s weapons by slot, from KOTOR 1's tables and
/// models: the item `worn` in that hand's (its `ModelVariation`: a
/// lightsaber's colour), else (none worn, or its template not in
/// `resolver`) its base item's at variation 1 (a blue lightsaber).
pub fn sheet_models(
    resolver: &Resolver,
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    sheet: &Sheet,
    worn: &[Option<String>; 2],
) -> Result<[Option<ModelIr>; 2], String> {
    let source = viewer::ResolverSource(resolver);
    let mut models = [None, None];
    for (slot, weapon) in sheet.weapons.iter().enumerate() {
        let Some(weapon) = weapon else {
            continue;
        };
        let base = i64::from(weapon.base_item);
        let template = worn[slot].as_deref();
        let explicit_null =
            template.is_some_and(|t| t.to_ascii_lowercase().starts_with("g_w_null"));
        let preferred =
            template.and_then(|template| asset_odyssey::creature::item_model(&source, template));
        let fallback = || asset_odyssey::creature::weapon_model(&source, base, 1);

        let mut loaded = None;
        if let Some(name) = &preferred {
            match viewer::cached(cache, resolver, name) {
                Ok(Some(ir)) if !ir.meshes.is_empty() || explicit_null => loaded = Some(ir),
                Ok(Some(_)) => {
                    warn!(
                        target: "armory",
                        slot,
                        template = ?template,
                        model = %name,
                        "weapon model has no meshes; falling back to default variation"
                    );
                }
                Ok(None) => {
                    warn!(
                        target: "armory",
                        slot,
                        template = ?template,
                        model = %name,
                        "weapon model not found; falling back to default variation"
                    );
                }
                Err(error) => {
                    warn!(
                        target: "armory",
                        slot,
                        template = ?template,
                        model = %name,
                        %error,
                        "weapon model failed to load; falling back to default variation"
                    );
                }
            }
        }
        if loaded.is_none()
            && let Some(default_name) = fallback()
            && preferred.as_deref() != Some(default_name.as_str())
        {
            match viewer::cached(cache, resolver, &default_name) {
                Ok(Some(ir)) => loaded = Some(ir),
                Ok(None) => {
                    warn!(
                        target: "armory",
                        slot,
                        base_item = weapon.base_item,
                        model = %default_name,
                        "fallback weapon model not found"
                    );
                }
                Err(error) => {
                    warn!(
                        target: "armory",
                        slot,
                        base_item = weapon.base_item,
                        model = %default_name,
                        %error,
                        "fallback weapon model failed to load"
                    );
                }
            }
        }
        models[slot] = loaded;
    }
    Ok(models)
}

/// The KOTOR weapon nodes of the right and left hands.
pub const WEAPON_NODES: [&str; 2] = hooks::HANDS;

/// Where a body holds a weapon in each hand (right, left): the node it
/// hangs from and its place there. A KOTOR body hangs it at its weapon
/// node as it is; JA's own model (`ja_hands`, its hand bolts) at the bolt's
/// bone (node `bone + 1`), its +Z (the blade) along the bolt's −X as a JA
/// hilt's blade leaves it (turned a quarter about Y; how it rolls about
/// the blade is a guess).
pub fn hand_nodes(
    body: &ModelIr,
    ja_hands: Option<&[Option<Bolt>; 2]>,
) -> [Option<(usize, Matrix)>; 2] {
    const Z_TO_MINUS_X: Matrix = [
        [0.0, 0.0, -1.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    std::array::from_fn(|hand| match ja_hands {
        Some(bolts) => {
            let bolt = bolts[hand].as_ref()?;
            let local = asset_odyssey::model::multiply(&bolt.matrix, &Z_TO_MINUS_X);
            Some((bolt.bone + 1, local))
        }
        None => body
            .node_index(WEAPON_NODES[hand])
            .map(|node| (node, asset_odyssey::model::IDENTITY)),
    })
}

/// Where a body holds weapons: each hand's node (right, left) and a
/// weapon's place under it, and where each side carries one not in hand
/// (`Stow`).
#[derive(Clone, Copy, Default)]
pub struct Hands {
    /// Its weapons out of a fight are carried (the players' characters and
    /// their party members, who holster them). Everyone else's stay in
    /// hand, as reone hangs a creature's equipped weapons in its hands (the
    /// owner's ruling, 2026-10-19).
    pub carries: bool,
    pub held: [Option<(Entity, Transform)>; 2],
    pub hips: [Option<(Entity, Transform)>; 2],
    pub thighs: [Option<(Entity, Transform)>; 2],
    /// The thighs' holsters as body nodes (`stow_nodes`): where a draw's
    /// hand takes the gun from (`draw_anim`).
    pub holsters: [Option<(usize, Transform)>; 2],
    pub backs: [Option<(Entity, Transform)>; 2],
    pub staffs: [Option<(Entity, Transform)>; 2],
    /// Where a hilt on the belt hangs from its loop, on a body that
    /// carries its weapons and has hips and legs (`hilt_stow`). Without
    /// it a hilt is carried at its fixed place (`Stow::Hip`).
    pub hip: Option<HipMount>,
    /// The clothes that the other weapons not in hand lie on. Only a dressed
    /// body that carries its weapons has them.
    pub rests: Option<&'static Rests>,
    /// The back of such a body, for the weapons that follow it.
    pub back: Option<ClothesMount>,
    /// The clothes on its right and its left hip, for the hilts on the belt.
    pub beside: [Option<ClothesMount>; 2],
}

/// Where a KOTOR body carries a weapon not in hand: a lightsaber clipped
/// to the belt at the hip, a pistol in a holster on the thigh (right, left
/// for the second hand's), a sword, vibroblade or long gun across the back
/// (two cross), a double-bladed one across the middle of the back.
/// A lightsaber on a body with hips and legs (`Hands::hip`) hangs from a
/// belt loop at the hip instead of its fixed place, its pose worked out
/// each frame (`hilt_stow`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stow {
    Hip,
    Thigh,
    Back,
    Staff,
}

impl Stow {
    /// Where `held` is carried, if anywhere: a gun held in one hand (any
    /// pistol), and any gun of a `pair` (a pistol in each hand), on its
    /// thigh.
    fn of(held: sim::combat::saber::Held, pair: bool) -> Option<Stow> {
        use sim::combat::saber::Held;
        match held {
            Held::Blade(blade) if blade.saber => Some(Stow::Hip),
            Held::Blade(blade) if blade.double => Some(Stow::Staff),
            Held::Blaster(gun) if gun.one_handed || pair => Some(Stow::Thigh),
            Held::Blade(_) | Held::Blaster(_) => Some(Stow::Back),
            Held::Nothing | Held::Other => None,
        }
    }

    /// The body nodes its place (`place`) is measured from (right, left).
    pub(crate) fn nodes(self) -> [&'static str; 2] {
        match self {
            Stow::Hip => [hooks::PELVIS, hooks::PELVIS],
            Stow::Thigh => ["rthigh_g", "lthigh_g"],
            Stow::Back | Stow::Staff => [hooks::TORSO, hooks::TORSO],
        }
    }

    /// The node that moves the part of the body it lies against, where
    /// that is not the node it is measured from (`nodes`): the upper back,
    /// which turns over the lower torso as the body breathes (`pause1`,
    /// `stance`) and twists; hung from the lower, the weapon would stay
    /// still while the back moved under it.
    fn lies_on(self) -> Option<&'static str> {
        match self {
            Stow::Back | Stow::Staff => Some(hooks::UPPER_TORSO),
            Stow::Hip | Stow::Thigh => None,
        }
    }

    /// The right side's place under its node, tuning fitted by eye to the
    /// K1 bodies (the owner's approved look; neither reference carries a
    /// weapon away): x y z in metres (the node's x across the body, y forward,
    /// z up), then turns about x, y, z in degrees. A hilt hangs emitter
    /// down at the front of the hip; a pistol barrel down on the outer
    /// thigh, its grip at the hand; a blade flat across the back, its hilt
    /// over the right shoulder; a double-bladed one by its middle (where it
    /// is held) at the middle of the back, steeper.
    fn place(self) -> Transform {
        let [x, y, z, rx, ry, rz] = match self {
            Stow::Hip => [0.13, 0.08, -0.17, 160.0, 0.0, 0.0],
            Stow::Thigh => [0.11, -0.06, -0.11, -90.0, 0.0, 0.0],
            Stow::Back => [-0.15, -0.12, 0.38, 0.0, 150.0, 90.0],
            Stow::Staff => [0.0, -0.13, 0.12, 0.0, 160.0, 90.0],
        };
        Transform::from_translation(Vec3::new(x, y, z)).with_rotation(Quat::from_euler(
            EulerRot::XYZ,
            f32::to_radians(rx),
            f32::to_radians(ry),
            f32::to_radians(rz),
        ))
    }

    /// The place (`place`) on the right side (`side` 0), or on the left
    /// (`side` 1), mirrored across the body's x.
    fn placed(self, side: usize) -> Transform {
        let place = self.place();
        if side == 0 {
            return place;
        }
        Transform {
            translation: place.translation * Vec3::new(-1.0, 1.0, 1.0),
            rotation: Quat::from_xyzw(
                place.rotation.x,
                -place.rotation.y,
                -place.rotation.z,
                place.rotation.w,
            ),
            scale: place.scale,
        }
    }
}

impl Stow {
    /// How far the clothes of a dressed body (`crate::remade`) move the place
    /// on `side` out, under its node. Zero for any other body.
    fn lift(self, body: &ModelIr, side: usize) -> Vec3 {
        let Some(dressed) = crate::remade::of(&body.name) else {
            return Vec3::ZERO;
        };
        let out = [Vec3::X, Vec3::NEG_X][side];
        let (slots, out) = match self {
            Stow::Hip => (["belt_right", "belt_left"], out),
            Stow::Thigh => (["thigh_right", "thigh_left"], out),
            Stow::Back | Stow::Staff => (["back", "back"], Vec3::NEG_Y),
        };
        out * dressed.lift(slots[side])
    }
}

/// How far past its place on the back a weapon's near end may reach
/// (metres): a long hilt over the shoulder.
const BACK_REACH: f32 = 0.2;

/// How far (metres) a weapon on the back may reach in front of its place,
/// into the body: half a blade's thickness, the depth the place was fitted
/// with.
const BACK_SINK: f32 = 0.01;

/// How a weapon model lies on the back, under its `Stow::Back` place, on
/// the right side and on the left. The place is tuned for a blade, whose
/// length runs along its model's +Z from the hilt and whose flat faces its
/// ±X, against the back. A blade keeps that lie. Any other model, such as
/// a gun whose barrel runs along its +Y, is turned to lie the same way.
/// Its longest side runs along +Z, toward its end farther from its origin
/// (a gun's muzzle). Its thinnest side faces ±X, against the back. A gun's
/// top (`GunShape::up`) faces +Y, the way a blade's edge does. Any model is
/// then moved down along its length until its near end reaches no more
/// than `BACK_REACH` past the place, so a long gun's stock does not stand
/// up past the shoulder. Last, a model thicker than a blade is moved back
/// off the body until no part of it reaches more than `BACK_SINK` in front
/// of the place. A heavy repeating blaster placed by its middle, as a blade
/// is, sank into the back, and only its stock and its muzzle showed.
fn back_lay(model: &ModelIr, gun: Option<&GunShape>) -> [Transform; 2] {
    let (lo, hi) = model
        .meshes
        .iter()
        .flat_map(|mesh| in_model(model, mesh).positions)
        .map(Vec3::from_array)
        .fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(p), hi.max(p)),
        );
    if lo.x > hi.x {
        return [Transform::IDENTITY; 2];
    }
    let size = hi - lo;
    let by_size = |a: &Vec3, b: &Vec3| size.dot(*a).total_cmp(&size.dot(*b));
    let mut axes = [Vec3::X, Vec3::Y, Vec3::Z];
    axes.sort_by(by_size);
    let [thin, _, long] = axes;
    let length = if hi.dot(long) >= -lo.dot(long) {
        long
    } else {
        -long
    };
    let rotation = if length == Vec3::Z {
        Quat::IDENTITY
    } else {
        let thin = if gun.is_some_and(|gun| gun.up.dot(length.cross(thin)) < 0.0) {
            -thin
        } else {
            thin
        };
        Quat::from_mat3(&Mat3::from_cols(thin, length.cross(thin), length).transpose())
    };
    // How far its near end reaches behind its origin, along its length.
    let behind = -lo.dot(length).min(hi.dot(length));
    let down = (behind - BACK_REACH).max(0.0);
    let laid = Transform::from_translation(Vec3::Z * down).with_rotation(rotation);
    let corners = (0..8).map(|corner: u8| {
        let pick = |bit: u8, low: f32, high: f32| if corner & bit == 0 { low } else { high };
        laid.transform_point(Vec3::new(
            pick(1, lo.x, hi.x),
            pick(2, lo.y, hi.y),
            pick(4, lo.z, hi.z),
        ))
    });
    std::array::from_fn(|side| {
        // The way into the body (the node's +Y) as the model lies.
        let into = Stow::Back.placed(side).rotation.inverse() * Vec3::Y;
        let deepest = corners
            .clone()
            .map(|corner| corner.dot(into))
            .fold(f32::NEG_INFINITY, f32::max);
        let back = (deepest - BACK_SINK).max(0.0);
        Transform {
            translation: laid.translation - into * back,
            ..laid
        }
    })
}

/// Where `body` carries a `stow`ed weapon (right, left): its node and the
/// weapon's place under it, the left the right's mirrored across the
/// body's x; hung from the node it lies on (`Stow::lies_on`) where the
/// body has it, at the same place in the rest pose. The clothes of a dressed
/// body move the place out (`Stow::lift`). None on JA's own model.
pub fn stow_nodes(body: &ModelIr, ja: bool, stow: Stow) -> [Option<(usize, Transform)>; 2] {
    if ja {
        return [None, None];
    }
    let names = stow.nodes();
    let lies_on = stow.lies_on().and_then(|name| body.node_index(name));
    let rest = |node: usize| crate::scene::to_mat4(&body.nodes[node].world);
    std::array::from_fn(|side| {
        let node = body.node_index(names[side])?;
        let mut place = stow.placed(side);
        place.translation += stow.lift(body, side);
        Some(match lies_on {
            Some(on) => (
                on,
                Transform::from_matrix(rest(on).inverse() * rest(node)) * place,
            ),
            None => (node, place),
        })
    })
}

/// Hangs a weapon model from `node` (a hand, the scene's root), placed at
/// `local` if given. A model gone by the time the commands run is a
/// warning, not a crash: what is drawn never stops the game.
fn hang(commands: &mut Commands, model: Entity, node: Entity, local: Option<Transform>) {
    commands.entity(model).queue_handled(
        move |mut model: EntityWorldMut| {
            model.insert(ChildOf(node));
            if let Some(local) = local {
                model.insert(local);
            }
        },
        bevy::ecs::error::warn,
    );
}

/// Hides a weapon model that no hand holds. A model gone by the time the
/// commands run is a warning, as in `hang`.
fn hide(commands: &mut Commands, model: Entity) {
    commands.entity(model).queue_handled(
        |mut model: EntityWorldMut| {
            model.insert(Visibility::Hidden);
        },
        bevy::ecs::error::warn,
    );
}

/// KOTOR's Heavy Repeating Blaster (its `baseitems.2da` row in KOTOR and
/// KOTOR 2). In first person it is never raised to the eye, unlike the
/// other repeating blasters (`Wielded::heavy_repeater`).
pub const HEAVY_REPEATER: u16 = 24;

/// A character's weapons as drawn (see the module documentation).
pub struct Wielded {
    kit: Kit,
    hold: Hold,
    /// Each slot's weapon's `baseitems.2da` row, as its sheet has it.
    bases: [Option<u16>; 2],
    /// Its weapons out of a fight are carried (`Hands::carries`), else in
    /// hand.
    carries: bool,
    slots: [Option<Wield>; 2],
    /// Each slot's weapon the body has no hand to hold (K1's envirosuit has
    /// no weapon nodes), kept hidden for the next body the character is
    /// drawn in (`into_arms`).
    unhung: [Option<Armed>; 2],

    /// The slot of the hand out, as last drawn.
    out: usize,
    /// What the last frame drew, for dumps.
    drawn: Drawn,
}

/// One weapon model.
struct Wield {
    root: Entity,
    name: String,
    blades: Vec<usize>,
    /// For each of `blades`, the main blade it is lit with.
    follows: Vec<usize>,
    ends: Vec<BladeEnd>,
    gun: Option<GunShape>,
    /// The hand node it hangs from, and its place under it.
    hand: Entity,
    local: Transform,
    /// Where it is held and turns about, in its own space (a double-bladed
    /// hilt's middle).
    middle: Vec3,
    /// Away from the hand, hung from the scene's root.
    away: bool,
    /// Where it is carried while not in hand (`Stow`).
    belt: Option<(Entity, Transform)>,
    /// A gun's holster on the thigh, as a body node (`Hands::holsters`).
    holster: Option<(usize, Transform)>,
    /// The left slot's item out of a fight: the left hand, and its place
    /// there (`Hung::Rest`).
    rest: Option<(Entity, Transform)>,
    /// Where it hangs now.
    hung: Hung,
    /// A powered item's clips (`Power`).
    power: Option<Power>,
    /// How it lies when carried on the back, on the right side and on the
    /// left (`back_lay`).
    lay: [Transform; 2],
    /// The outermost points of the model (`Held::outline`).
    outline: Arc<[Vec3]>,
    /// For a weapon without a blade of light, the ends of the rod that stands
    /// for it (`rod`).
    rod: Option<[Vec3; 2]>,
    /// For a weapon on the back of a dressed body, how it follows the clothes
    /// under it.
    follow: Option<Follow>,
    /// A lightsaber hilt's shape (`Held::stow`).
    stow: Option<HiltStowShape>,
    /// For a hilt carried on the belt, where it hangs from its loop
    /// (`Hands::hip`).
    hip: Option<HipMount>,
    /// For a hilt on the belt of a dressed body, how it stands off the clothes.
    stand_off: Option<StandOff>,
    /// The clothes on that side, until `stand_off` is made of them. It needs
    /// the hilt's fit, which a thread works out (`fit::ready`).
    beside: Option<ClothesMount>,
    /// Its swing on the belt loop while it hangs there (`hilt_stow::swing`).
    swing: Option<Swing>,
    /// Where it hangs from its loop now, without the loose cloth below it.
    hanging: Option<Pose>,
    /// It was just put on the belt from the hand: its swing starts by
    /// settling against the leg.
    settle: bool,
    /// Its triangles (`Armed::shape`).
    shape: Option<Arc<Shape>>,
    /// A hand had it as last drawn, at its own size.
    grasped: bool,
}

impl Wield {
    /// Whether the place of a hilt on the belt is worked out for `slot`'s
    /// side (`fit::ready`). Any other weapon needs none.
    fn fitted(&self, slot: usize) -> bool {
        match (&self.stow, &self.hip) {
            (Some(shape), Some(hip)) => {
                crate::hilt_stow::fit::ready(hip.rig, shape, usize::from(slot == 1))
            }
            _ => true,
        }
    }

    /// Whether it is a hilt that hangs from a belt loop now.
    fn on_loop(&self) -> bool {
        let hangs = self.hung == Hung::Belt && !self.away;
        hangs && self.stow.is_some() && self.hip.is_some() && self.follow.is_none()
    }
}

/// A hilt that hangs from a belt loop, as the body and its own swing hold it.
/// The loose cloth below it turns it farther outward (`loose_parts`).
#[derive(Clone, Copy, Debug)]
pub struct HangingHilt {
    /// The model's root entity, and the node of the pelvis above it.
    pub root: Entity,
    pub node: Entity,
    pub rig: &'static HipRig,
    pub shape: HiltStowShape,
    /// 0 on the right side and 1 on the left one.
    pub side: usize,
    /// How it hangs, in the hip frame.
    pub pose: Pose,
}

/// Where a weapon model hangs: the hand that holds it in a fight, where it
/// is carried (`Stow`), or the left slot's item at rest in the left hand.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hung {
    Hand,
    Belt,
    Rest,
}

/// What a character's weapons drew last frame.
#[derive(Default, Clone)]
pub struct Drawn {
    pub shown: Vec<String>,
    pub lit: usize,
    pub away: Option<&'static str>,
    /// Each lit blade in hand: its place among the sim's blades
    /// (`blades::slots`) and its index in `LiveBlades`.
    pub blades: Vec<(usize, usize)>,
    /// Each powered item's clip (`Power::show`).
    pub powered: Vec<&'static str>,
}

/// A character's state for its weapons at the drawn moment.
pub struct Moment<'a> {
    pub fighter: &'a Fighter,
    pub alive: bool,
    /// Sim ms.
    pub ms: f64,
    /// Its origin, and its saber's place away from the hand (units).
    pub origin: [f32; 3],
    pub thrown_at: Option<[f32; 3]>,
    /// What its torso plays.
    pub torso: &'static str,
    /// Its weapons are out (`armed`).
    pub armed: bool,
    /// What a conversation hides of them.
    pub hidden: Hide,
    /// Its holstered guns in hand or not, as a draw has them
    /// (`draw_anim`); none: as `in_hand` says.
    pub guns_in_hand: Option<bool>,
    /// The camera looks through its own eyes. A large pistol in its hand is
    /// then drawn shrunk (`eye_scale`).
    pub eye: bool,
    /// How far its gun is raised to the eye (0 to 1, `fp_hands::Carry::
    /// sighted`). A large pistol is shrunk less the further it is raised
    /// (`eye_scale`).
    pub sighted: f32,
    /// Whether the character's active clip hides equipped items (for example
    /// `inject`, Security, or a mine clip; `OdysseyNative` grenade throws do
    /// not hide equipped items).
    pub hiding: bool,
    /// Swing trail duration (ms) driven by an active Classic (`OdysseyNative`)
    /// paired combat exchange, when the sim torso stays idle (`BOTH_STAND*`).
    pub odyssey_trail_ms: f32,
}

/// Which of a character's weapon models a conversation hides (S8): its
/// DLG's `UnequipItems` every one, in the hand, carried or belted. Visual
/// only. A DLG's `UnequipHItem` hides the head item instead (TSL's
/// executable), and hides no weapon: Dantooine's training spar has the
/// player hold the practice sword its script equips (issue 392).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hide {
    None,
    All,
}

/// Where a weapon model is drawn (`place`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Hand,
    /// Where it is carried (`Stow`), if the body carries it.
    Carried,
    Nowhere,
}

/// Where a weapon is drawn, as the body holds it (`in_hand`: its hand is
/// the one out, or both are) with its weapons `out` (or being lowered)
/// and what a conversation hides (`Hide::All`: every weapon).
pub fn place(hidden: Hide, in_hand: bool, out: bool) -> Place {
    if hidden == Hide::All {
        Place::Nowhere
    } else if in_hand && out {
        Place::Hand
    } else {
        Place::Carried
    }
}

/// How a sheet's two hands hold their weapons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hold {
    /// Two blades, fought with together.
    pub dual: bool,
    /// A pistol in each hand, both out (`sim::combat::pair`).
    pub pair: bool,
    /// Hybrid stance: single lightsaber in right hand, blaster pistol in left.
    pub hybrid: bool,
    /// A weapon in the left hand and none in the right: held in the left
    /// hand whatever the right does, as reone hangs the left slot's model
    /// on `lhand` whatever it wields (the wield is the right hand's: fists).
    pub left_only: bool,
}

impl Hold {
    pub fn of(sheet: &Sheet) -> Hold {
        let kit = Kit::of(sheet);
        Hold {
            dual: kit.blade(0).is_some() && kit.blade(1).is_some(),
            pair: sheet.pistol_pair(),
            hybrid: sheet.hybrid_offhand_blaster().is_some(),
            left_only: sheet.weapons[0].is_none() && sheet.weapons[1].is_some(),
        }
    }

    /// Where slot `slot`'s weapon is drawn with the hand `out` out, the
    /// body holding its weapons (`held`, `in_hand`), readied (`armed`) or
    /// `lowering` them, and with a left hand to rest one in (`rest`); and
    /// whether it rests there. Out of a fight the left slot's item rests in
    /// the left hand while the right slot's is the one out; with nothing in
    /// the right (`left_only`), in a fight too.
    pub fn place(
        &self,
        (slot, out): (usize, usize),
        (held, armed, lowering, rest): (bool, bool, bool, bool),
        hidden: Hide,
    ) -> (Place, bool) {
        let resting = held && !lowering && out == 0 && rest && (self.left_only || !armed);
        let in_hand = self.dual || self.pair || self.hybrid || slot == out || resting;
        (place(hidden, in_hand, held), resting)
    }
}

/// Whether a body's weapons are held in hand (`place`'s `out`): readied
/// (`armed`), a gun being lowered into its holster (`lowering`), or, for one
/// who does not `carry` them (`Hands::carries`), whenever no animation that
/// hides equipped items plays (`hiding`, `acting::hides_items`).
pub fn in_hand(armed: bool, lowering: bool, (carries, hiding): (bool, bool)) -> bool {
    armed || lowering || (!carries && !hiding)
}

/// Whether a fighter has its weapons readied at `ms` (sim ms), only in a
/// fight (`in_hand` says where they are drawn otherwise): its saber lit or
/// away, in combat (the sim's `combat_until`: 8 s after its last hit or
/// attack), 8 s after its own
/// last attack (`SaberState::out_until`), fighting someone, or someone
/// fighting it (`targeted`); not while it plays an animation that
/// hides its equipped items or a grenade's throw (`acting::hides_weapons`),
/// and once its player put them away (`Sheath::Holstered`) only while its
/// saber is still lit or away (a swing finishing) or its put-away plays.
/// A script's hold on its weapon (`Sheath::Lit`) readies only a fighter
/// with a weapon equipped (`equipped`). A character with empty hands has
/// nothing to hold out, so it keeps the game's own rule and walks as
/// KOTOR's characters do. Darth Bandon in `stunt_14` is one: his spawn
/// script holds a lightsaber lit that he does not carry (issue 550).
/// The dead keep what they fell with.
pub fn armed(fighter: &Fighter, ms: f64, targeted: bool, equipped: bool) -> bool {
    armed_for(
        fighter,
        ms,
        targeted,
        equipped,
        crate::acting::hides_weapons(fighter, ms),
    )
}

/// Like [`armed`], with an explicit `hiding` override for `OdysseyNative`
/// weapon visibility rules (`acting::hides_weapons_odyssey`).
pub fn armed_for(fighter: &Fighter, ms: f64, targeted: bool, equipped: bool, hiding: bool) -> bool {
    if !fighter.alive() {
        return true;
    }
    if hiding {
        return false;
    }
    // A put-away flourish holds the hilt until it is done.
    let held = fighter.saber.on
        || fighter.saber.thrown.is_some()
        || fighter.saber.current_move == sim::combat::saber::Move::PUTAWAY;
    let sheath = match fighter.sheath {
        Sheath::Lit if !equipped => Sheath::Fight,
        sheath => sheath,
    };
    let out = !Fighter { sheath, ..*fighter }.weapon_away(ms as u64);
    held || out || (targeted && sheath == Sheath::Fight)
}

/// Whether a living fighter holds a lightsaber hilt in its hand with no
/// blade lit. This happens when the fight has drawn the hilt but nothing has
/// lit it yet, for example when an enemy targets the character, or after a
/// change of weapons, or in the player's low ready (`holster_view`). Such a
/// body stands, walks and runs on KOTOR's own clips, as a body with its
/// weapons put away does (`cast`'s gait), and not on JA's plain stand, walk
/// and run (the owner's ruling, 2026-12-17).
///
/// `blade` is the blade weapon in the hand out (`Wielded::blade`). `hybrid`
/// says that a blaster is held in the other hand as well (`Wielded::hybrid`).
/// Such a body keeps JA's pose, because KOTOR's run would swing the blaster.
/// A sword or a vibroblade is no lightsaber and keeps JA's pose too.
pub fn unlit_hilt(
    fighter: &Fighter,
    blade: Option<sim::combat::saber::Blade>,
    hybrid: bool,
) -> bool {
    fighter.alive()
        && !fighter.saber.on
        && fighter.saber.thrown.is_none()
        && !hybrid
        && blade.is_some_and(|blade| blade.saber)
}

/// What weapons draw with: the transforms (shared with the bodies), the
/// models' visibility, their parents, the live blades, and the scene's root
/// to hang a saber away from the hand from.
pub struct Props<'a, 'w, 's, 'v, 'pw, 'ps, 'cw, 'cs> {
    pub visibility: &'a mut Query<'w, 's, &'v mut Visibility>,
    pub parents: &'a Query<'pw, 'ps, &'static ChildOf>,
    pub lives: &'a mut LiveBlades,
    pub commands: &'a mut Commands<'cw, 'cs>,
    pub root: Option<Entity>,
}

impl Wielded {
    /// Returns the root entities of all currently equipped weapon models on this
    /// character so planar dismemberment skips slicing weapon subtrees.
    pub fn weapon_roots(&self) -> impl Iterator<Item = Entity> + '_ {
        self.slots.iter().flatten().map(|w| w.root)
    }

    /// Returns `(hand_node, [end_a, end_b], radius)` in the hand node's local
    /// space for each weapon currently held in hand (not stowed on belt or thrown),
    /// so dismembered ragdolls can add zero-mass floor colliders that keep guns
    /// and blades from clipping underground.
    pub fn held_weapon_capsules(&self) -> Vec<(Entity, [Vec3; 2], f32)> {
        let mut out = Vec::new();
        for wield in self.slots.iter().flatten() {
            if wield.away || wield.hung == Hung::Belt {
                continue;
            }
            let (hand, local) = match wield.hung {
                Hung::Rest => wield.rest.unwrap_or((wield.hand, wield.local)),
                _ => (wield.hand, wield.local),
            };
            let (a, b, radius) = if let Some(gun) = &wield.gun {
                (gun.butt, gun.muzzle, 0.048)
            } else if !wield.blades.is_empty() {
                // Dead lightsabers extinguish their blades, leaving only the hilt.
                (Vec3::new(0.0, 0.0, -0.14), Vec3::new(0.0, 0.0, 0.16), 0.038)
            } else {
                // Vibroblades, swords, batons: grip + lower/mid blade so it rests on
                // the floor without propping the corpse awkwardly upright.
                (Vec3::new(0.0, 0.0, -0.14), Vec3::new(0.0, 0.0, 0.52), 0.042)
            };
            out.push((
                hand,
                [local.transform_point(a), local.transform_point(b)],
                radius,
            ));
        }
        out
    }

    /// The node that each weapon hangs on now, held or stowed, with the ends
    /// and the radius of a capsule around the weapon in the space of that node.
    /// A lit blade has a capsule of its own. Loose cloth keeps off them
    /// (`loose_parts`). A hilt that hangs from a belt loop is not among them,
    /// because it lies on the cloth (`hanging_hilts`).
    pub fn weapon_capsules(&self) -> Vec<(Entity, [Vec3; 2], f32)> {
        /// The length and the radius of a lit blade, in metres.
        const BLADE: (f32, f32) = (1.0, 0.02);
        let mut out = Vec::new();
        let carried = |wield: &&Wield| !wield.away && !wield.on_loop();
        for wield in self.slots.iter().flatten().filter(carried) {
            let (node, local) = match wield.hung {
                Hung::Hand => None,
                Hung::Belt => wield.belt,
                Hung::Rest => wield.rest,
            }
            .unwrap_or((wield.hand, wield.local));
            let mut add = |[a, b]: [Vec3; 2], radius: f32| {
                let ends = [local.transform_point(a), local.transform_point(b)];
                out.push((node, ends, radius));
            };
            if let Some(gun) = &wield.gun {
                add([gun.butt, gun.muzzle], 0.03);
            } else if let Some(rod) = wield.rod {
                add(rod, ROD);
            } else {
                add([Vec3::Z * -0.12, Vec3::Z * 0.12], 0.022);
                if self.drawn.lit > 0 && wield.hung == Hung::Hand {
                    for (origin, along) in &wield.ends {
                        add([*origin, *origin + *along * BLADE.0], BLADE.1);
                    }
                }
            }
        }
        out
    }

    /// The hilts that hang from a belt loop now, for the loose cloth below them
    /// (`loose_parts`).
    pub fn hanging_hilts(&self) -> impl Iterator<Item = HangingHilt> + '_ {
        (self.slots.iter().enumerate()).filter_map(|(side, wield)| {
            let wield = wield.as_ref().filter(|wield| wield.on_loop())?;
            let hip = wield.hip?;
            Some(HangingHilt {
                root: wield.root,
                node: hip.pelvis,
                rig: hip.rig,
                shape: wield.stow?,
                side,
                pose: wield.hanging?,
            })
        })
    }

    /// Rebinds any held/stowed weapon anchor referencing `old` onto `new`
    /// (e.g. a severed `+`-side hand sibling entity), returning `true` if any
    /// slot was updated.
    pub fn rebind_node(&mut self, old: Entity, new: Entity) -> bool {
        let mut changed = false;
        for wield in self.slots.iter_mut().flatten() {
            if wield.hand == old {
                wield.hand = new;
                changed = true;
            }
            if let Some((e, _)) = &mut wield.belt
                && *e == old
            {
                *e = new;
                changed = true;
            }
            if let Some((e, _)) = &mut wield.rest
                && *e == old
            {
                *e = new;
                changed = true;
            }
        }
        changed
    }

    /// `sheet`'s weapons in `arms`, each hung from the hand it is held in
    /// (`hands`).
    pub fn new(
        sheet: &Sheet,
        arms: [Option<Armed>; 2],
        hands: &Hands,
        commands: &mut Commands,
    ) -> Wielded {
        let kit = Kit::of(sheet);
        let hold = Hold::of(sheet);
        let Hold {
            dual, pair, hybrid, ..
        } = hold;
        let mut arms = arms.map(Some);
        let mut unhung = [None, None];
        let slots = std::array::from_fn(|slot| {
            let armed = arms[slot].take().flatten()?;
            let side = usize::from((dual || pair || hybrid) && slot == 1);
            let Some((hand, local)) = hands.held[side] else {
                hide(commands, armed.root);
                unhung[slot] = Some(armed);
                return None;
            };
            let middle = if kit.blade(slot as u8).is_some_and(|b| b.double) {
                middle(&armed.ends)
            } else {
                Vec3::ZERO
            };
            let local = local * Transform::from_translation(-middle);
            hang(commands, armed.root, hand, Some(local));
            // Not in hand, it is carried on its side (`Stow`).
            let stows = |stow| match stow {
                Stow::Hip => hands.hips,
                Stow::Thigh => hands.thighs,
                Stow::Back => hands.backs,
                Stow::Staff => hands.staffs,
            };
            let stow = Stow::of(kit.held(slot as u8), pair);
            // On the back it lies along its length (`back_lay`); a
            // double-bladed one is turned the same way but stays held by
            // its middle.
            let lay = armed.lay[usize::from(slot == 1)];
            let lay = match stow {
                Some(Stow::Back) => lay,
                Some(Stow::Staff) => Transform::from_rotation(lay.rotation),
                _ => Transform::IDENTITY,
            };
            let at = usize::from(slot == 1);
            // A dressed body carries it on the outside of its clothes.
            let laid = |place: Transform| match (hands.rests, stow) {
                (Some(rests), Some(stow)) => rests.laid(stow, at, place, &armed.outline),
                _ => place,
            };
            let belt = stow.and_then(|stow| stows(stow)[at]).map(|(node, place)| {
                let place = place * lay * Transform::from_translation(-middle);
                (node, laid(place))
            });
            let follow = (hands.back.zip(belt))
                .filter(|_| matches!(stow, Some(Stow::Back | Stow::Staff)))
                .and_then(|(back, (_, place))| Follow::new(back, place, &armed.outline));
            let hip = hands
                .hip
                .filter(|_| stow == Some(Stow::Hip) && armed.stow.is_some() && belt.is_some());
            let holster = hands.holsters[at]
                .filter(|_| stow == Some(Stow::Thigh))
                .map(|(node, place)| (node, laid(place)));
            let rest = hands.held[1]
                .filter(|_| !dual && !pair && !hybrid && slot == 1)
                .map(|(node, place)| (node, place * Transform::from_translation(-middle)));
            // Its fit is begun now, so that it is most often done before the
            // hilt is first drawn.
            if let (Some(hip), Some(shape)) = (hip, &armed.stow) {
                crate::hilt_stow::fit::ready(hip.rig, shape, usize::from(slot == 1));
            }
            Some(Wield {
                root: armed.root,
                name: armed.name,
                blades: armed.blades,
                follows: armed.follows,
                ends: armed.ends,
                gun: armed.gun,
                power: armed.power,
                hand,
                local,
                middle,
                away: false,
                belt,
                holster,
                rest,
                hung: Hung::Hand,
                lay: armed.lay,
                rod: rod(&armed.outline).filter(|_| armed.stow.is_none()),
                outline: armed.outline,
                follow,
                stow: armed.stow,
                hip,
                beside: hands.beside[at].filter(|_| hip.is_some()),
                stand_off: None,
                swing: None,
                hanging: None,
                settle: false,
                shape: armed.shape,
                grasped: false,
            })
        });
        Wielded {
            kit,
            hold,
            bases: sheet
                .weapons
                .map(|weapon| weapon.map(|weapon| weapon.base_item)),
            carries: hands.carries,
            slots,
            unhung,
            out: 0,
            drawn: Drawn::default(),
        }
    }

    /// Whether the gun out is KOTOR's Heavy Repeating Blaster
    /// (`HEAVY_REPEATER`).
    pub fn heavy_repeater(&self) -> bool {
        !self.hold.pair && self.bases[self.out] == Some(HEAVY_REPEATER)
    }

    /// The blade weapon out in `hand`, if one is: held with a grip.
    pub fn blade(&self, hand: u8) -> Option<sim::combat::saber::Blade> {
        self.kit.blade(hand.min(1))
    }

    pub fn dual(&self) -> bool {
        self.hold.dual
    }

    /// A pistol in each hand, both held up (`sim::combat::pair`).
    pub fn pair(&self) -> bool {
        self.hold.pair
    }

    /// A single pistol out, with nothing in the other hand: the gun that the
    /// Combat option "Pistol grip" is for (any one-handed blaster, including
    /// disruptor, ion, and sonic pistols).
    pub fn single_pistol(&self) -> bool {
        !self.hold.pair
            && !self.hold.hybrid
            && matches!(
                self.kit.held(0),
                sim::combat::saber::Held::Blaster(gun) if gun.one_handed
            )
            && matches!(
                self.kit.held(1),
                sim::combat::saber::Held::Nothing | sim::combat::saber::Held::Other
            )
    }

    /// Hybrid stance: single lightsaber in right hand, blaster pistol in left.
    pub fn hybrid(&self) -> bool {
        self.hold.hybrid
    }

    /// Puts the weapons away for good: their models despawned; their
    /// blades' indices, to retire (`scene::RetiredBlades`).
    pub fn retire(&self, commands: &mut Commands) -> Vec<usize> {
        let held = self
            .slots
            .iter()
            .flatten()
            .map(|wield| (wield.root, &wield.blades));
        let unhung = self
            .unhung
            .iter()
            .flatten()
            .map(|armed| (armed.root, &armed.blades));
        held.chain(unhung)
            .flat_map(|(root, blades)| {
                commands.entity(root).try_despawn();
                blades.iter().copied()
            })
            .collect()
    }

    /// Its weapon models.
    pub fn models(&self) -> impl Iterator<Item = Entity> + '_ {
        self.slots.iter().flatten().map(|wield| wield.root)
    }

    /// The weapons as armed, to hang in the hands again (`Wielded::new`):
    /// those in hand and those kept for want of a hand (`unhung`).
    pub fn into_arms(self) -> [Option<Armed>; 2] {
        let [right, left] = self.slots.map(|wield| {
            wield.map(|wield| Armed {
                root: wield.root,
                name: wield.name,
                blades: wield.blades,
                follows: wield.follows,
                ends: wield.ends,
                gun: wield.gun,
                power: wield.power,
                lay: wield.lay,
                stow: wield.stow,
                outline: wield.outline,
                shape: wield.shape,
            })
        });
        let [right_kept, left_kept] = self.unhung;
        [right.or(right_kept), left.or(left_kept)]
    }

    /// The gun in the hand out as last drawn, if it is one with a muzzle:
    /// the model's root and where shots leave it, in the model's space
    /// (metres).
    pub fn gun(&self) -> Option<(Entity, Vec3)> {
        let wield = self.slots[self.out].as_ref()?;
        Some((wield.root, self.held_gun()?.1.muzzle))
    }

    /// The guns its shots leave, by the hand a shot names
    /// (`Shooting::hands`): a pair's right and left; hybrid's left-hand
    /// blaster; else the gun in the hand out first.
    pub fn guns(&self) -> [Option<(Entity, Vec3)>; 2] {
        if self.hold.pair {
            return std::array::from_fn(|slot| {
                let wield = self.slots[slot].as_ref()?;
                Some((wield.root, wield.gun.as_ref()?.muzzle))
            });
        }
        if self.hold.hybrid {
            let left = self.slots[1]
                .as_ref()
                .and_then(|wield| Some((wield.root, wield.gun.as_ref()?.muzzle)));
            return [None, left];
        }
        [self.gun(), None]
    }

    /// The gun in the hand out as last drawn, if it is one with a muzzle:
    /// which gun, and its shape (a KOTOR body hangs it as it is at the
    /// hand's weapon node, so in that node's space).
    pub fn held_gun(&self) -> Option<(Gun, &GunShape)> {
        let (gun, shape) = self.held_up()?;
        Some((gun?, shape))
    }

    /// What the hand out holds up as a gun: a gun (which blaster, how many
    /// hands hold it, and its shape), or an item that is neither gun nor
    /// blade (a stun baton) by its shape alone.
    pub fn held_up(&self) -> Option<(Option<Gun>, &GunShape)> {
        let gun = match self.kit.hands[self.out] {
            sim::combat::saber::Held::Blaster(gun) => Some(gun),
            sim::combat::saber::Held::Other => None,
            _ => return None,
        };
        Some((gun, self.slots[self.out].as_ref()?.gun.as_ref()?))
    }

    /// Each held-up gun's holster (as `held_ups` orders them), for a body
    /// that carries its guns.
    pub fn holsters(&self) -> [Option<(usize, Transform)>; 2] {
        let slot = |slot: usize| self.slots[slot].as_ref().and_then(|wield| wield.holster);
        if self.hold.pair {
            [slot(0), slot(1)]
        } else if self.hold.hybrid {
            [None, slot(1)]
        } else {
            [slot(self.out), None]
        }
    }

    /// What each hand holds up (right, left): a pair's two guns, a hybrid's
    /// left-hand pistol, else the hand out's (`held_up`) first.
    pub fn held_ups(&self) -> [Option<(Option<Gun>, &GunShape)>; 2] {
        if self.hold.pair {
            return std::array::from_fn(|slot| {
                let gun = match self.kit.hands[slot] {
                    sim::combat::saber::Held::Blaster(gun) => gun,
                    _ => return None,
                };
                Some((Some(gun), self.slots[slot].as_ref()?.gun.as_ref()?))
            });
        }
        if self.hold.hybrid {
            let left = match self.kit.hands[1] {
                sim::combat::saber::Held::Blaster(gun) => self.slots[1]
                    .as_ref()
                    .and_then(|w| w.gun.as_ref())
                    .map(|shape| (Some(gun), shape)),
                _ => None,
            };
            return [None, left];
        }
        [self.held_up(), None]
    }

    pub fn drawn(&self) -> &Drawn {
        &self.drawn
    }

    /// The blades of the weapon in `hand` with `out` the hand out, as the
    /// weapon node holds them (`BladeEnd`, through the hilt's place under
    /// the node); a weapon without a lightsaber's blade (a sword) one from
    /// its grip up its +Z.
    pub fn blades_in(&self, out: u8, hand: Hand) -> Vec<BladeEnd> {
        let slot = match hand {
            Hand::Right if self.hold.dual => Some(0),
            Hand::Right => Some(usize::from(out.min(1))),
            Hand::Left => self.hold.dual.then_some(1),
        };
        let Some(wield) = slot.and_then(|slot| self.slots[slot].as_ref()) else {
            return Vec::new();
        };
        if wield.away {
            return Vec::new();
        }
        let ends = if wield.ends.is_empty() {
            &[(Vec3::ZERO, Vec3::Z)][..]
        } else {
            &wield.ends[..]
        };
        ends.iter()
            .map(|&(origin, along)| {
                (
                    wield.local.transform_point(origin),
                    wield.local.rotation * along,
                )
            })
            .collect()
    }

    /// What the left hand and the right hand hold, as last drawn.
    pub fn in_hands(&self) -> InHands {
        let mut hands = InHands::default();
        for (slot, wield) in self.slots.iter().enumerate() {
            let Some(wield) = wield.as_ref().filter(|wield| wield.grasped) else {
                continue;
            };
            let two = self.hold.dual || self.hold.pair || self.hold.hybrid;
            let resting = wield.hung == Hung::Rest;
            let local = match wield.rest {
                Some((_, place)) if resting => place,
                _ => wield.local,
            };
            hands[usize::from(!(resting || two && slot == 1))] =
                wield.shape.clone().map(|shape| InHand {
                    shape,
                    local,
                    gun: matches!(self.kit.hands[slot], sim::combat::saber::Held::Blaster(_)),
                });
        }
        hands
    }

    /// Shows the weapons out, lights their blades and flies a saber away
    /// from the hand, at `at`.
    pub fn draw(&mut self, at: &Moment, transforms: &mut Query<&mut Transform>, props: &mut Props) {
        let fighter = at.fighter;
        let out = usize::from(fighter.hand.min(1));
        self.out = out;
        let hidden = fighter.hidden;
        let saber = &fighter.saber;
        // The slot in the right hand, and whose blades a throw takes.
        let right = if self.hold.dual { 0 } else { out };
        let lit = if hidden {
            [None; 2]
        } else {
            blades::slots(&self.kit, saber, fighter.hand)
        };
        let trail_ms = asset_ja::saber_trail_ms(at.torso).max(at.odyssey_trail_ms);
        let mut drawn = Drawn::default();
        for (slot, wield) in self.slots.iter_mut().enumerate() {
            let Some(wield) = wield else { continue };
            // Its model is gone (or not spawned yet): nothing is hung or
            // shown, and its blades go out. The slot stays, as `retire` and
            // `into_arms` give its blades' numbers back.
            if !transforms.contains(wield.root) {
                for &spec in &wield.blades {
                    if let Some(live) = props.lives.0.get_mut(spec) {
                        *live = crate::scene::LiveBlade::default();
                    }
                }
                continue;
            }
            let lowering = at.torso == "TORSO_DROPWEAP1";
            let hiding = at.hiding;
            let held = match (at.guns_in_hand, wield.holster) {
                (Some(drawn), Some(_)) => drawn && !hiding,
                _ => in_hand(at.armed, lowering, (self.carries, hiding)),
            };
            let (placed, resting) = self.hold.place(
                (slot, out),
                (held, at.armed, lowering, wield.rest.is_some()),
                at.hidden,
            );
            let shown = !hidden && placed == Place::Hand;
            // Not in hand, it is carried (`Stow`), a lightsaber unlit.
            let belted = !hidden
                && placed == Place::Carried
                && at.alive
                && saber.thrown.is_none()
                && wield.belt.is_some();
            // A hilt is not shown on the belt before its fit is worked out
            // (`fit::ready`), as it would then jump to its place.
            let fitted = !belted || wield.fitted(slot);
            if let Ok(mut visibility) = props.visibility.get_mut(wield.root) {
                visibility.set_if_neq(if shown || (belted && fitted) {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                });
            }
            let hung = if belted {
                Hung::Belt
            } else if resting && shown {
                Hung::Rest
            } else {
                Hung::Hand
            };
            let hand = if slot == right {
                Hand::Right
            } else {
                Hand::Left
            };
            // A large pistol in hand before its holder's own eyes is drawn
            // shrunk (`eye_scale`). Anything else keeps its model's size.
            let pistol = matches!(
                self.kit.hands[slot],
                sim::combat::saber::Held::Blaster(gun) if gun.one_handed
            );
            let scale = match &wield.gun {
                Some(shape) if at.eye && pistol && hung == Hung::Hand => {
                    eye_scale(shape, self.hold.pair, at.sighted)
                }
                _ => 1.0,
            };
            wield.grasped = shown && scale == 1.0;
            let thrown = saber.thrown.filter(|_| slot == right);
            let flying = thrown.is_some_and(|thrown| thrown.flight.flies());
            let place = thrown.zip(at.thrown_at);
            let parent = props.parents.get(wield.root).ok().map(ChildOf::parent);
            // Away from the hand: hung from the scene where the snapshots
            // have it; otherwise hung where `hung` says (hand, resting hand,
            // or belt). One decision owns `ChildOf` so returning from a throw
            // directly to the belt never leaves a holstered hilt parented to
            // the hand, and any parent drift heals on the next frame.
            match (place, props.root) {
                (Some((thrown, units)), Some(root)) => {
                    if !wield.away || parent != Some(root) {
                        hang(props.commands, wield.root, root, None);
                    }
                    wield.away = true;
                    wield.grasped = false;
                    wield.hung = hung;
                    let turn = away_turn(&thrown, at.origin, at.ms);
                    if let Ok(mut transform) = transforms.get_mut(wield.root) {
                        *transform =
                            Transform::from_translation(Vec3::from_array(units) * asset_ja::UNIT)
                                .with_rotation(turn)
                                * Transform::from_translation(-wield.middle);
                    }
                    drawn.away = Some(flight_name(thrown.flight));
                }
                _ => {
                    let returned = std::mem::take(&mut wield.away);
                    let changed = hung != wield.hung;
                    let (to, local) = match hung {
                        Hung::Belt => wield.belt,
                        Hung::Rest => wield.rest,
                        Hung::Hand => None,
                    }
                    .unwrap_or((wield.hand, wield.local));
                    let local = Transform {
                        scale: local.scale * scale,
                        ..local
                    };
                    let drifted = parent != Some(to);
                    // A gun in hand takes the size it is drawn at now
                    // (`eye_scale`) where it hangs.
                    if hung == Hung::Hand
                        && wield.gun.is_some()
                        && !(changed || returned || drifted)
                        && let Ok(mut transform) = transforms.get_mut(wield.root)
                        && transform.scale != local.scale
                    {
                        transform.scale = local.scale;
                    }
                    if changed || returned || drifted {
                        // A hilt hung from its belt loop is placed each frame
                        // (`hang_hilts`).
                        let place_local =
                            (hung != Hung::Belt || wield.hip.is_none()).then_some(local);
                        hang(props.commands, wield.root, to, place_local);
                        if returned
                            && let Some(local) = place_local
                            && let Ok(mut transform) = transforms.get_mut(wield.root)
                        {
                            *transform = local;
                        }
                        if changed || returned {
                            wield.settle =
                                hung == Hung::Belt && (wield.hung == Hung::Hand || returned);
                        }
                        wield.hung = hung;
                    }
                }
            }
            if shown {
                drawn.shown.push(wield.name.clone());
            }
            // Powered while readied in hand (TSL sets a wielder's power
            // bits as it readies, when a saber ignites; K1 powers the same
            // items); the dead keep it.
            if let Some(power) = &mut wield.power {
                let on = shown && at.armed;
                drawn.powered.push(power.show(on, at.ms, transforms));
            }
            for (index, (&spec, &n)) in wield.blades.iter().zip(&wield.follows).enumerate() {
                let sim = lit.iter().position(|lit| {
                    lit.is_some_and(|lit| lit.id.hand == hand && lit.id.blade == n)
                });
                // A staff thrown with its second blade off flies with the
                // first alone (`cg_players.c`: the others drawn at length 0).
                let flies_lit = flying && (n == 0 || !saber.second_off);
                let on = at.alive && shown && (flies_lit || sim.is_some());
                // A side blade is drawn with its main blade, which alone
                // cuts.
                let main = index == n;
                if let Some(sim) = sim.filter(|_| on && !flying && main) {
                    drawn.blades.push((sim, spec));
                }
                if let Some(live) = props.lives.0.get_mut(spec) {
                    *live = crate::scene::LiveBlade {
                        lit: on,
                        trail_ms: if hidden || !at.alive || !shown {
                            0.0
                        } else if flying {
                            THROWN_TRAIL_MS
                        } else {
                            trail_ms
                        },
                    };
                }
                drawn.lit += usize::from(on && main);
            }
        }
        self.drawn = drawn;
    }

    /// Places each hilt hung from its belt loop at view ms `ms`, the body
    /// posed as `transforms` have it now: swinging on its loop
    /// (`hilt_stow::swing`), or at its resting pose
    /// (`hilt_stow::hang::rest_pose`) when `sways` is false. `globals`
    /// give the pelvis's place in the world as last drawn, and
    /// `world_down` the way down in the world. A weapon on the back of a
    /// dressed body is laid on the clothes as they are now (`Follow`), and a
    /// hilt on its belt moves out where the clothes reach it (`StandOff`).
    pub fn hang_hilts(
        &mut self,
        (ms, sways): (f64, bool),
        transforms: &mut Query<&mut Transform>,
        globals: &Query<&GlobalTransform>,
        world_down: Vec3,
    ) {
        for (slot, wield) in self.slots.iter_mut().enumerate() {
            let Some(wield) = wield else { continue };
            if let Some(follow) = &wield.follow {
                let carried = wield.hung == Hung::Belt && !wield.away;
                let local = |node: Entity, _| transforms.get(node).ok().copied();
                if carried && let Some(place) = follow.place(local) {
                    if let Some((_, belt)) = &mut wield.belt {
                        *belt = place;
                    }
                    if let Ok(mut transform) = transforms.get_mut(wield.root) {
                        (transform.translation, transform.rotation) =
                            (place.translation, place.rotation);
                    }
                }
                continue;
            }
            let (Some(shape), Some(hip)) = (wield.stow, wield.hip) else {
                continue;
            };
            if wield.hung != Hung::Belt || wield.away || !wield.fitted(slot) {
                (wield.swing, wield.hanging) = (None, None);
                continue;
            }
            let side = usize::from(slot == 1);
            let pelvis = globals
                .get(hip.pelvis)
                .map_or((Vec3::ZERO, Quat::IDENTITY), |global| {
                    (global.translation(), global.rotation() * hip.rig.turn)
                });
            let gravity = hip.down(pelvis.1 * hip.rig.turn.inverse(), world_down);
            let Some(around) = hip.around(&shape, side, transforms, gravity) else {
                continue;
            };
            let rest = crate::hilt_stow::hang::rest_pose(&shape, hip.rig, side, &around);
            let at = swing::Moment {
                shape: &shape,
                rig: hip.rig,
                side,
                around: &around,
                rest,
                pelvis,
                pelvis_ms: wield.swing.as_ref().map_or(ms, Swing::ms),
                gravity,
                ms,
            };
            let settle = std::mem::take(&mut wield.settle);
            let pose = match &mut wield.swing {
                _ if !sways => rest,
                Some(swing) if !swing.stale(&at) => swing.step(&at),
                _ => {
                    let fresh = Swing::new(&at, settle);
                    let pose = fresh.pose();
                    wield.swing = Some(fresh);
                    pose
                }
            };
            if let Some(clothes) = wield.beside.take() {
                wield.stand_off = Some(StandOff::new(clothes, hip.rig, &shape, side));
            }
            let pose = match &wield.stand_off {
                Some(clothes) => {
                    clothes.clear(&shape, pose, |node, _| transforms.get(node).ok().copied())
                }
                None => pose,
            };
            let place = hilt_stow::placed(&pose, &shape, hip.rig);
            // The hilt then turns outward until it lies on the loose cloth
            // (`hanging_hilts`).
            wield.hanging = Some(pose);
            if let Some((_, belt)) = &mut wield.belt {
                *belt = place;
            }
            if let Ok(mut transform) = transforms.get_mut(wield.root) {
                *transform = place;
            }
        }
    }
}

/// JA's `SABER_TRAIL_TIME`: a flying saber's trail segments' life (ms).
const THROWN_TRAIL_MS: f32 = 40.0;

/// How fast a knocked-out saber tumbles as it falls (degrees a second, a
/// stand-in for JA's random 200 to 800 about each axis).
const TUMBLE: f32 = 500.0;

/// How a saber away from the hand is turned at `ms` (sim ms), its owner at
/// `owner` (units): see the module documentation.
fn away_turn(thrown: &sim::combat::saber::Thrown, owner: [f32; 3], ms: f64) -> Quat {
    let since = (ms - thrown.since as f64).max(0.0) as f32;
    let [x, y, _] = thrown.velocity;
    let heading = y.atan2(x);
    match thrown.flight {
        Flight::Leaving | Flight::Out => crate::saber_flight::turn_out(since, heading),
        Flight::Back => {
            crate::saber_flight::turn_back(Vec3::from_array(thrown.at) - Vec3::from_array(owner))
        }
        Flight::Falling => {
            let turned = (TUMBLE * since / 1000.0).to_radians();
            Quat::from_rotation_z(heading + turned) * Quat::from_rotation_y(turned)
        }
        Flight::Lying => Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
    }
}

fn flight_name(flight: Flight) -> &'static str {
    match flight {
        Flight::Leaving => "leaving",
        Flight::Out => "out",
        Flight::Back => "back",
        Flight::Falling => "falling",
        Flight::Lying => "lying",
    }
}

/// The view's weapon and stance rules (`kjk sim probes --only "weapons
/// view"`): a script's `ANIMATION_LOOPING_READY` shows each wield's ready
/// stance (`acting::stance_of`), a creature model's own; who holds weapons
/// in hand out of a fight (`in_hand`) and what a conversation then hides
/// (`place`); and, with K1 installed, a weapon template only a module has
/// (Endar Spire's pack vibroblade) read through that module's resources,
/// its base item's model where the template cannot be read.
#[cfg(feature = "probes")]
pub fn view_probes() -> sim::probe::Checks {
    use crate::acting::{LOOPING_READY, READY, ready_names, stance_of};
    use sim::probe::check;
    let mut checks: sim::probe::Checks = Vec::new();
    let wrong: Vec<u8> = (1..=9)
        .filter(|&wield| {
            stance_of(LOOPING_READY, wield) != [Some(READY + u16::from(wield)), Some(READY)]
        })
        .collect();
    let named = |creature| {
        ready_names(creature)
            .find(|(a, _)| *a == READY)
            .map(|(_, name)| name)
    };
    let others = [0, 5, 26, 104]
        .iter()
        .all(|&a| stance_of(a, 2) == [Some(a), None]);
    checks.push((
        "ready stance",
        check(
            wrong.is_empty() && named(true).as_deref() == Some("creadyr") && named(false).is_none() && others,
            format!(
                "19 plays g<wield>r1 for wields 1-9 (wrong: {wrong:?}), a creature model's creadyr ({:?}, none for a humanoid: {:?}); others their own: {others}",
                named(true),
                named(false)
            ),
        ),
    ));
    // (armed, lowering, carries, hiding) → in hand.
    let cases = [
        ((false, false, false, false), true),
        ((false, false, false, true), false),
        ((false, false, true, false), false),
        ((false, true, true, false), true),
        ((true, false, true, false), true),
        ((true, false, false, true), true),
    ];
    let wrong: Vec<_> = cases
        .iter()
        .filter(|&&((armed, lowering, carries, hiding), want)| {
            in_hand(armed, lowering, (carries, hiding)) != want
        })
        .collect();
    let npc = |hidden| place(hidden, true, in_hand(false, false, (false, false)));
    let hides = [npc(Hide::None), npc(Hide::All)];
    checks.push((
        "npc weapons in hand",
        check(
            wrong.is_empty() && hides == [Place::Hand, Place::Nowhere],
            format!(
                "out of a fight an NPC holds its weapons, a player carries them, an NPC's hidden by Security's or a mine's animation (wrong: {wrong:?}); a conversation's UnequipItems hides an NPC's: {hides:?}"
            ),
        ),
    ));
    // In a fight with the right hand out: a left-only weapon rests in the
    // left hand; beside a right one (not a pair), it is put away.
    let fight = |left_only| {
        let hold = Hold {
            dual: false,
            pair: false,
            hybrid: false,
            left_only,
        };
        hold.place((1, 0), (true, true, false, true), Hide::None)
    };
    let fights = [fight(true), fight(false)];
    checks.push((
        "left hand alone",
        check(
            fights == [(Place::Hand, true), (Place::Carried, false)],
            format!("left-only, beside a right: {fights:?}"),
        ),
    ));
    checks.push(("module weapon", module_weapon()));
    checks.push(("item on the floor", floor_item()));
    checks.push(("draw clip", draw_clips()));
    checks.push(("crystal blades", crystal_blades()));
    checks.push(("short saber blades", short_saber_blades()));
    checks.push(("back lay", back_lays()));
    checks.push((
        "thrown saber returning to belt stays on pelvis",
        thrown_saber_returning_to_belt_stays_on_pelvis(),
    ));
    checks.push((
        "loose cloth keeps off both ends of a staff",
        cloth_keeps_off_a_staff(),
    ));
    checks.push((
        "a saber with no model goes dark and gives its blade back",
        lost_saber_goes_dark_and_gives_its_blade_back(),
    ));
    checks.push((
        "procedural blade textures cover every saber shader",
        procedural_blade_textures_cover_every_saber_shader(),
    ));
    checks.push(("middle requires opposing blades", middle_direction_probe()));
    checks.extend(blade_probes());
    checks
}

/// The blades built from a KOTOR hilt's saber nodes (`kotor_blades`).
/// Lightsaber Hilt Variety names all eight blade nodes of its
/// double-bladed hilts `plane239`, and kjk built one blade for them.
#[cfg(feature = "probes")]
pub fn blade_probes() -> sim::probe::Checks {
    vec![
        ("blade starts at emitter mouth", emitter_mouth_probe()),
        ("double blades sharing a name", made_double_blades()),
        ("vanilla double blades renamed", renamed_double_blades()),
        ("a shipped blade's decal core glows", shipped_decal_core()),
        ("a crossguard's side blades", crossguard_blades()),
        (
            "vibroweapon slash mesh is trail-only",
            vibroweapon_slash_is_trail_only(),
        ),
    ]
}

/// A cylindrical hilt sleeve extending past a saber blade's raw start
/// advances the blade origin to the emitter mouth (inset slightly), while
/// one-sided or two-sided U-cutout shroud prongs sticking out further do not
/// detach the blade from the emitter mouth. They are the blade's guard.
#[cfg(feature = "probes")]
fn emitter_mouth_probe() -> Result<String, String> {
    // Closed 4-sided sleeve around the axis at z = 0.08 (vertices 0..4),
    // plus two wide opposing 110-degree U-shroud walls (vertices 4..10)
    // extending to z = 0.14 while leaving 70-degree open U-slots on +Y and -Y.
    let positions = vec![
        [0.018, 0.0, 0.08],
        [0.0, 0.018, 0.08],
        [-0.018, 0.0, 0.08],
        [0.0, -0.018, 0.08],
        // +X shroud wall spanning -55 deg to +55 deg at z = 0.14
        [0.010, -0.015, 0.14],
        [0.018, 0.0, 0.14],
        [0.010, 0.015, 0.14],
        // -X shroud wall spanning 125 deg to 235 deg at z = 0.14
        [-0.010, 0.015, 0.14],
        [-0.018, 0.0, 0.14],
        [-0.010, -0.015, 0.14],
    ];
    let tris: &[[u16; 3]] = &[
        // Closed perimeter sleeve at z = 0.08 (edges 0-1, 1-2, 2-3, 3-0)
        [0, 1, 2],
        [2, 3, 0],
        // Two wide U-shroud walls rising to z = 0.14 (open across +Y and -Y)
        [4, 5, 6],
        [7, 8, 9],
    ];
    let faces = tris
        .iter()
        .map(|&vertices| fmt_odyssey::mdl::Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material: 0,
            adjacent: [u16::MAX; 3],
            vertices,
        })
        .collect();
    let indices = tris.iter().flatten().copied().collect();
    let hilt = fmt_odyssey::mdl::Mesh {
        normals: vec![[0.0, 0.0, 1.0]; positions.len()],
        uv1: vec![[0.0; 2]; positions.len()],
        faces,
        indices,
        positions,
        ..probe_mesh("w_hilt", false)
    };
    let mut blade = probe_mesh("w_lsabrebld01", true);
    blade.bounds = [-0.01, -0.01, 0.0, 0.01, 0.01, 0.8];
    let mut root = probe_node("w_shortsbr_test", [0.0; 3], None);
    root.children.push(probe_node("hilt", [0.0; 3], Some(hilt)));
    root.children
        .push(probe_node("blade", [0.0; 3], Some(blade)));
    let ir = ModelIr::from_model(&probe_model(root));
    let (_, blades) = kotor_blades(ir).ok_or("no blades")?;
    let origin_z = blades.first().map(|b| b.origin[2]).unwrap_or(0.0);
    let len = blades.first().map(|b| b.length).unwrap_or(0.0);
    let guard = blades.first().map(|b| b.guard).unwrap_or(0.0);
    let ok = blades.len() == 1
        && (origin_z - 0.077).abs() < 0.002
        && (guard - 0.06).abs() < 0.002
        && (len - 0.8 / asset_ja::UNIT).abs() < 0.01;
    sim::probe::check(
        ok,
        format!(
            "blades {}, origin_z {origin_z:.4} (want ~0.077), guard {guard:.4} (want ~0.060), length {len:.2}",
            blades.len()
        ),
    )
}

/// A made-up node of a probe's model, without children.
#[cfg(feature = "probes")]
pub(crate) fn probe_node(
    name: &str,
    position: [f32; 3],
    mesh: Option<fmt_odyssey::mdl::Mesh>,
) -> fmt_odyssey::mdl::Node {
    fmt_odyssey::mdl::Node {
        flags: 0,
        number: 0,
        name: name.into(),
        position,
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh,
        children: Vec::new(),
        animated: false,
    }
}

/// A made-up mesh of `texture` with a blade box 0.8 long running up from
/// its node, a saber mesh when `saber`, and no self-illumination.
#[cfg(feature = "probes")]
pub(crate) fn probe_mesh(texture: &str, saber: bool) -> fmt_odyssey::mdl::Mesh {
    fmt_odyssey::mdl::Mesh {
        bounds: [-0.01, -0.01, 0.0, 0.01, 0.01, 0.8],
        textures: [texture.into(), "".into(), "".into(), "".into()],
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        transparency_hint: 0,
        render: true,
        shadow: false,
        lightmapped: false,
        background: false,
        beaming: false,
        rotate_texture: false,
        animate_uv: None,
        positions: Vec::new(),
        normals: Vec::new(),
        uv1: Vec::new(),
        uv2: Vec::new(),
        faces: Vec::new(),
        indices: Vec::new(),
        skin: None,
        dangly: None,
        aabb: None,
        saber,
    }
}

/// A probe's model of `root`, named as it.
#[cfg(feature = "probes")]
pub(crate) fn probe_model(root: fmt_odyssey::mdl::Node) -> fmt_odyssey::mdl::Model {
    fmt_odyssey::mdl::Model {
        name: root.name.clone(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 0.0,
        animation_scale: 1.0,
        root,
        animations: Vec::new(),
    }
}

/// A blade core a mod ships with its hilt, as the Schematic Lightsaber
/// Mod's are: a mesh with no self-illumination whose texture's TXI says
/// `decal 1` (and nothing about blending). It glows at full light, as a
/// decal does on any other model. The same mesh with a texture that is no
/// decal keeps its black self-illumination.
#[cfg(feature = "probes")]
fn shipped_decal_core() -> Result<String, String> {
    let mut root = probe_node("w_lghtsbr_probe", [0.0; 3], None);
    // One triangle, so that the model keeps the mesh.
    let core = fmt_odyssey::mdl::Mesh {
        positions: vec![[0.0; 3], [0.01, 0.0, 0.0], [0.0, 0.0, 0.8]],
        normals: vec![[0.0, -1.0, 0.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        faces: vec![fmt_odyssey::mdl::Face {
            normal: [0.0, -1.0, 0.0],
            distance: 0.0,
            material: 0,
            adjacent: [u16::MAX; 3],
            vertices: [0, 1, 2],
        }],
        indices: vec![0, 1, 2],
        ..probe_mesh("w_lsabcrprobe01", false)
    };
    root.children
        .push(probe_node("blade", [0.0, 0.0, 0.1], Some(core)));
    let ir = ModelIr::from_model(&probe_model(root));
    let part = ir.meshes.first().ok_or("no core mesh")?;
    let glow = |decal: bool| {
        let facts = asset_odyssey::texture::TextureFacts {
            decal,
            alpha: true,
            ..Default::default()
        };
        crate::lights::Lighting::shipped_blade(part, &facts).self_illum
    };
    let (decal, plain) = (glow(true), glow(false));
    sim::probe::check(
        part.self_illum == [0.0; 3] && decal == [1.0; 3] && plain == [0.0; 3],
        format!("decal {decal:?}, not a decal {plain:?}"),
    )
}

/// Lightsabers of mods whose blades have a texture that is not added to the
/// picture (`blade_planes`).
#[cfg(feature = "probes")]
pub fn modded_blade_probes() -> sim::probe::Checks {
    vec![
        ("a dark core is drawn as its planes", dark_core_planes()),
        ("a dark blade casts no light", dark_blade_colour()),
        (
            "the games' blades keep their look",
            stock_blades_keep_look(),
        ),
    ]
}

/// A made-up saber mesh of `texture` whose vertices reach 0.9 up from its
/// node, with an empty box, as some tools write it.
#[cfg(feature = "probes")]
fn probe_shape(texture: &str) -> fmt_odyssey::mdl::Mesh {
    let positions = vec![[0.0; 3], [0.0, 0.0, 0.9], [0.03, 0.0, 0.9]];
    fmt_odyssey::mdl::Mesh {
        bounds: [0.0; 6],
        normals: vec![[0.0, -1.0, 0.0]; positions.len()],
        uv1: vec![[0.0; 2]; positions.len()],
        faces: vec![fmt_odyssey::mdl::Face {
            normal: [0.0, -1.0, 0.0],
            distance: 0.0,
            material: 0,
            adjacent: [u16::MAX; 3],
            vertices: [0, 1, 2],
        }],
        indices: vec![0, 1, 2],
        positions,
        ..probe_mesh(texture, true)
    }
}

/// A made-up hilt with a core and a halo in one place, the core first in the
/// file. When the core's texture covers what is behind it, the blade is
/// drawn as both planes, the halo first. This is so for each way a TXI can
/// say it. When both textures add light, or the core's has no alpha, the
/// blade stays JA's. The blade is as long as its vertices, because its box is
/// empty.
#[cfg(feature = "probes")]
fn dark_core_planes() -> Result<String, String> {
    use asset_odyssey::texture::Blending;
    let mut root = probe_node("w_lghtsbr_probe", [0.0; 3], None);
    for texture in ["probe_core", "probe_halo"] {
        let shape = Some(probe_shape(texture));
        (root.children).push(probe_node(texture, [0.0, 0.0, 0.1], shape));
    }
    let ir = ModelIr::from_model(&probe_model(root));
    let (_, blades) = kotor_blades(ir).ok_or("no blades")?;
    let [blade] = blades.as_slice() else {
        return Err(format!("{} blades, wanted 1", blades.len()));
    };
    let facts = |blending, odd: Option<&str>, alpha| TextureFacts {
        blending,
        odd_blending: odd.map(str::to_string),
        alpha,
        ..TextureFacts::default()
    };
    let halo = facts(Blending::Additive, None, true);
    let both: &[&str] = &["probe_halo", "probe_core"];
    let cases = [
        (facts(Blending::PunchThrough, None, true), both),
        (facts(Blending::Default, None, true), both),
        (facts(Blending::Default, Some("lighten"), true), both),
        (facts(Blending::Default, None, false), &[]),
        (facts(Blending::Additive, None, true), &[]),
        (facts(Blending::Default, Some("Additive"), true), &[]),
    ];
    let mut wrong = Vec::new();
    let (origin, dir) = (Vec3::from_array(blade.origin), Vec3::from_array(blade.dir));
    for (core, want) in &cases {
        let planes = blade_planes(&blade.planes, |name| match name {
            "probe_core" => Some(core),
            _ => Some(&halo),
        });
        let names: Vec<&str> = (planes.iter())
            .filter_map(|(plane, _)| plane.texture.as_deref())
            .collect();
        let reach = planes_reach(&planes, origin, dir);
        if names != *want || !want.is_empty() && (reach - 0.9).abs() > 1e-4 {
            wrong.push(format!("{core:?}: {names:?}, reach {reach}"));
        }
    }
    let length = blade.length * asset_ja::UNIT;
    sim::probe::check(
        wrong.is_empty() && (length - 0.9).abs() < 1e-4,
        format!("length {length}, wrong {wrong:?}"),
    )
}

/// The light of a blade with a covering texture (`covering_colour`): a black
/// core with clear texels beside it casts none, whatever colour the clear
/// texels have. A green core casts green.
#[cfg(feature = "probes")]
fn dark_blade_colour() -> Result<String, String> {
    let colour = |core: [u8; 4]| {
        covering_colour(&TextureIr {
            width: 2,
            height: 1,
            encoding: asset_odyssey::texture::Encoding::Rgba8,
            mips: vec![[core, [255, 255, 255, 0]].concat()],
            cube: false,
            frames: 1,
            facts: TextureFacts::default(),
            faces: Vec::new(),
            frame_mips: Vec::new(),
        })
    };
    let (black, green) = (colour([0, 0, 0, 255]), colour([0, 255, 0, 255]));
    sim::probe::check(
        black == [0.0; 3] && green == [0.0, 1.0, 0.0],
        format!("black {black:?}, green {green:?}"),
    )
}

/// Every lightsaber hilt of the installed games. Each blade has planes of its
/// own, and all their textures add light, so none is drawn in place of JA's
/// blade.
#[cfg(feature = "probes")]
fn stock_blades_keep_look() -> Result<String, String> {
    let (mut seen, mut wrong) = (0, Vec::new());
    let discovery = crate::discover();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let Ok(install) = crate::installs::open(&discovery, game) else {
            continue;
        };
        let resolver = &install.resolver(None)?;
        let hilts = ["w_lghtsbr", "w_dblsbr", "w_shortsbr"]
            .iter()
            .flat_map(|kind| (1..=60).map(move |n| format!("{kind}_{n:03}")));
        for name in hilts {
            let Some((_, blades)) = viewer::model(resolver, &name)?.and_then(kotor_blades) else {
                continue;
            };
            let mut facts = BTreeMap::new();
            for plane in blades.iter().flat_map(|blade| &blade.planes) {
                if let Some(texture) = plane.texture.as_deref()
                    && let Some(loaded) = viewer::texture(resolver, texture)
                {
                    facts.insert(texture.to_string(), loaded.facts);
                }
            }
            seen += blades.len();
            wrong.extend(
                (blades.iter())
                    .filter(|blade| {
                        blade.planes.is_empty()
                            || !blade_planes(&blade.planes, |name| facts.get(name)).is_empty()
                    })
                    .map(|blade| format!("{game:?} {name}: {} planes", blade.planes.len())),
            );
        }
    }
    sim::probe::check(
        wrong.is_empty(),
        format!("{seen} blades of the installed games, wrong {wrong:?}"),
    )
}

/// A vibroblade whose model carries saber nodes for its slash effect, as
/// HQ Vibro Weapons + Effects ships them. Armed as an item known not to be
/// a lightsaber, it loses its slash planes and swings a trail alone. Armed
/// as a lightsaber, or as an item that could not be told, its saber nodes
/// make a lit blade, as every model with saber nodes did before items were
/// told apart.
#[cfg(feature = "probes")]
fn vibroweapon_slash_is_trail_only() -> Result<String, String> {
    let mut root = probe_node("w_vbroswd_probe", [0.0; 3], None);
    let sword = fmt_odyssey::mdl::Mesh {
        positions: vec![[0.0; 3], [0.02, 0.0, 0.0], [0.0, 0.0, 0.9]],
        normals: vec![[0.0, -1.0, 0.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        faces: vec![fmt_odyssey::mdl::Face {
            normal: [0.0, -1.0, 0.0],
            distance: 0.0,
            material: 0,
            adjacent: [u16::MAX; 3],
            vertices: [0, 1, 2],
        }],
        indices: vec![0, 1, 2],
        ..probe_mesh("w_vbroswd_001", false)
    };
    root.children
        .push(probe_node("blade_geo", [0.0; 3], Some(sword)));
    root.children.push(probe_node(
        "slash_fx",
        [0.0, 0.0, 0.1],
        Some(probe_mesh("w_vbro_slash01", true)),
    ));
    let ir = ModelIr::from_model(&probe_model(root));
    let saber = JaSaber {
        lengths: vec![40.0],
        radius: 3.0,
        ends: vec![([0.0; 3], [0.0, 0.0, 1.0])],
    };
    let sabers = Sabers {
        single: saber.clone(),
        staff: saber,
        hilts: BTreeMap::new(),
    };
    // Whether the model armed as `lightsaber` swings a trail alone: the
    // slash planes gone, one trail-only blade with no meshes of its own.
    let trail_only = |lightsaber: Option<bool>| -> Result<bool, String> {
        let mut models = vec![Placed::at(ir.clone(), [0.0; 3])];
        let mut blades = Vec::new();
        let [held, _] = arm(
            &mut models,
            &mut blades,
            [Some(0), None],
            [lightsaber, None],
            &sabers,
            &mut Vec::new(),
        );
        let held = held.ok_or("not armed")?;
        let trail = models[0].ir.meshes.len() == 1
            && blades.len() == 1
            && blades[0].trail_only
            && blades[0].meshes.is_empty()
            && blades[0].reach == 0.0
            && held.blades == vec![0];
        let lit = !blades.is_empty() && blades.iter().all(|blade| !blade.trail_only);
        match (trail, lit) {
            (true, false) => Ok(true),
            (false, true) => Ok(false),
            _ => Err(format!(
                "armed as {lightsaber:?}: neither, blades {blades:?}"
            )),
        }
    };
    let seen =
        [Some(false), None, Some(true)].map(|lightsaber| (lightsaber, trail_only(lightsaber)));
    sim::probe::check(
        seen.iter()
            .all(|(lightsaber, trail)| *trail == Ok(*lightsaber == Some(false))),
        format!("trail only, armed as not a lightsaber, not known and a lightsaber: {seen:?}"),
    )
}

/// A made-up crossguard hilt: a main saber node 0.1 above the grip with a
/// blade box 1.0 long running up, and two side saber nodes 0.08 above the
/// grip and 0.03 to either side, turned so their +Z runs along +Y and −Y,
/// each with a blade box 0.2 long. It builds the main blade first, running
/// up +Z, and then one side blade for each side node, lit with the main
/// blade. Each side blade starts at its node and runs along its node's +Z
/// for 0.2. Held, the main blade is drawn as long as JA's, and each side
/// blade as much shorter as its box is against the main blade's.
#[cfg(feature = "probes")]
fn crossguard_blades() -> Result<String, String> {
    let mut root = probe_node("w_lghtsbr_probe", [0.0; 3], None);
    let main = fmt_odyssey::mdl::Mesh {
        bounds: [-0.01, -0.01, 0.0, 0.01, 0.01, 1.0],
        ..probe_mesh("w_lsabre_red01", true)
    };
    root.children
        .push(probe_node("plane1", [0.0, 0.0, 0.1], Some(main)));
    let half = std::f32::consts::FRAC_1_SQRT_2;
    for (y, turn) in [(0.03, -half), (-0.03, half)] {
        let side = fmt_odyssey::mdl::Mesh {
            bounds: [-0.01, -0.01, 0.0, 0.01, 0.01, 0.2],
            ..probe_mesh("w_lsabre_red01", true)
        };
        root.children.push(fmt_odyssey::mdl::Node {
            orientation: [half, turn, 0.0, 0.0],
            ..probe_node("plane2", [0.0, y, 0.08], Some(side))
        });
    }
    let ir = ModelIr::from_model(&probe_model(root));
    let (_, kotor) = kotor_blades(ir.clone()).ok_or("no blades")?;
    let near = |a: [f32; 3], b: [f32; 3]| Vec3::from_array(a).distance(Vec3::from_array(b)) < 1e-3;
    let side_length = 0.2 / asset_ja::UNIT;
    let built = kotor.len() == 3
        && kotor[0].follows.is_none()
        && near(kotor[0].dir, [0.0, 0.0, 1.0])
        && (kotor[1..]
            .iter()
            .zip([[0.0, 0.03, 0.08], [0.0, -0.03, 0.08]]))
        .all(|(side, origin)| {
            side.follows == Some(0)
                && near(side.origin, origin)
                && near(side.dir, [0.0, origin[1].signum(), 0.0])
                && (side.length - side_length).abs() < 1e-2
        });
    let saber = JaSaber {
        lengths: vec![40.0],
        radius: 3.0,
        ends: vec![([0.0; 3], [0.0, 0.0, 1.0])],
    };
    let sabers = Sabers {
        single: saber.clone(),
        staff: saber,
        hilts: BTreeMap::new(),
    };
    let mut models = vec![Placed::at(ir, [0.0; 3])];
    let mut blades = Vec::new();
    let [held, _] = arm(
        &mut models,
        &mut blades,
        [Some(0), None],
        [Some(true), None],
        &sabers,
        &mut Vec::new(),
    );
    let held = held.ok_or("not armed")?;
    let drawn_side = side_length * 40.0 / kotor[0].length;
    let armed = held.follows == [0, 0, 0]
        && held.ends.len() == 1
        && blades.len() == 3
        && (blades[0].length - 40.0).abs() < 1e-3
        && (blades[1..].iter()).all(|side| (side.length - drawn_side).abs() < 1e-2);
    let lengths: Vec<f32> = blades.iter().map(|blade| blade.length).collect();
    sim::probe::check(
        built && armed,
        format!(
            "built {:?}, drawn lengths {lengths:.2?}",
            blade_lines(&kotor)
        ),
    )
}

/// `(origin, dir, length)` of each blade, to compare two builds.
#[cfg(feature = "probes")]
fn blade_lines(blades: &[BladeSpec]) -> Vec<String> {
    (blades.iter())
        .map(|b| format!("{:.3?} {:.0?} {:.2}", b.origin, b.dir, b.length))
        .collect()
}

/// A made-up double-bladed hilt: a grip and eight saber nodes, all named
/// `plane239`. Each has a blade box 0.8 long running up from its node.
/// Four sit 0.1 above the grip, and four sit 0.9 below it, so that their
/// boxes end 0.1 below the grip. It builds two blades of the same length.
/// One leaves the grip 0.1 above it and runs up +Z, and the other leaves
/// it 0.1 below it and runs down −Z.
#[cfg(feature = "probes")]
fn made_double_blades() -> Result<String, String> {
    let mut root = probe_node("w_dblsbr_probe", [0.0; 3], None);
    for z in [0.1, -0.9] {
        for _ in 0..4 {
            let saber = probe_mesh("w_lsabre_red01", true);
            let piece = probe_node("plane239", [0.0, 0.0, z], Some(saber));
            root.children.push(piece);
        }
    }
    let ir = ModelIr::from_model(&probe_model(root));
    let (_, blades) = kotor_blades(ir).ok_or("no blades")?;
    let ends: Vec<[f32; 2]> = (blades.iter())
        .map(|blade| [blade.origin[2], blade.dir[2]])
        .collect();
    let placed = ends.len() == 2
        && (ends.iter().zip([[0.1, 1.0], [-0.1, -1.0]]))
            .all(|(got, want)| (0..2).all(|at| (got[at] - want[at]).abs() < 1e-4));
    let same_length = blades
        .windows(2)
        .all(|pair| (pair[0].length - pair[1].length).abs() < 1e-4);
    sim::probe::check(placed && same_length, format!("{:?}", blade_lines(&blades)))
}

/// K1's `w_dblsbr_001` read from the install, with every saber node given
/// one name in memory, as Lightsaber Hilt Variety names them. It builds
/// the same two blades as the model with its own names.
#[cfg(feature = "probes")]
fn renamed_double_blades() -> Result<String, String> {
    let Some(resolver) = crate::k1_resolver() else {
        return Ok("skipped: no K1 install".into());
    };
    let ir = viewer::model(&resolver, "w_dblsbr_001")?.ok_or("w_dblsbr_001: not read")?;
    let mut renamed = ir.clone();
    for (name, refusal) in &mut renamed.refusals {
        if let Refusal::SaberBlade { node, .. } = refusal {
            *name = "plane239".into();
            renamed.nodes[*node].name = "plane239".into();
        }
    }
    let lines = |ir: ModelIr| kotor_blades(ir).map(|(_, blades)| blade_lines(&blades));
    let (own, shared) = (lines(ir), lines(renamed));
    sim::probe::check(
        own.as_ref().is_some_and(|own| own.len() == 2) && own == shared,
        format!("own names {own:?}, one name {shared:?}"),
    )
}

/// How weapons lie on the back (`back_lay`), on boxes shaped like KOTOR's
/// models. A blaster rifle's barrel runs along its +Y, its top along +Z
/// and its stock 0.12 m behind its grip: it is turned so its barrel runs
/// along +Z and its top along +Y. It is 4 cm thick, so it moves 1 cm back
/// off the body, on either side. A sword's blade already runs along +Z,
/// is 2 cm thick and keeps its lie. A bowcaster's stock reaches 0.3 m
/// behind its grip, so it moves 0.1 m down its length, and it is 6 cm
/// thick, so it moves 2 cm back off the body. A heavy repeating
/// blaster 14 cm thick moves 6 cm back off the body.
#[cfg(feature = "probes")]
fn back_lays() -> Result<String, String> {
    let boxed = |lo: [f32; 3], hi: [f32; 3]| {
        let mut mesh = crate::course::mesh("box");
        mesh.positions = vec![lo, hi];
        crate::course::model_of(
            "box",
            vec![MeshIr {
                indices: vec![0, 1, 1],
                ..mesh
            }],
        )
    };
    let gun = GunShape {
        muzzle: Vec3::new(0.0, 0.6, 0.0),
        barrel: Vec3::Y,
        up: Vec3::Z,
        butt: Vec3::ZERO,
        seat: Vec3::ZERO,
        top: 0.05,
        tip_across: 0.0,
        profile: Vec::new(),
    };
    let rifle = back_lay(&boxed([-0.02, -0.12, -0.1], [0.02, 0.6, 0.05]), Some(&gun));
    let sword = back_lay(&boxed([-0.01, -0.03, -0.1], [0.01, 0.03, 0.9]), None);
    let bowcaster = back_lay(&boxed([-0.2, -0.3, -0.03], [0.2, 0.5, 0.03]), Some(&gun));
    let heavy = back_lay(&boxed([-0.07, -0.1, -0.15], [0.07, 0.7, 0.1]), Some(&gun));
    let near = |a: Vec3, b: Vec3| a.distance(b) < 1e-4;
    // How far each lay moves the model off the body, on each side.
    let off = |lay: [Transform; 2]| {
        [0, 1].map(|side| {
            let into = Stow::Back.placed(side).rotation.inverse() * Vec3::Y;
            -(lay[side].translation.dot(into))
        })
    };
    let near_each = |got: [f32; 2], want: f32| got.iter().all(|got| (got - want).abs() < 1e-4);
    let rifle_ok = rifle
        .iter()
        .all(|lay| near(lay.rotation * Vec3::Y, Vec3::Z) && near(lay.rotation * Vec3::Z, Vec3::Y))
        && near_each(off(rifle), 0.01);
    let sword_ok = sword == [Transform::IDENTITY; 2];
    let bowcaster_ok = bowcaster
        .iter()
        .all(|lay| (lay.translation.z - 0.1).abs() < 1e-4 && near(lay.rotation * Vec3::Y, Vec3::Z))
        && near_each(off(bowcaster), 0.02);
    let heavy_ok = near_each(off(heavy), 0.06);
    sim::probe::check(
        rifle_ok && sword_ok && bowcaster_ok && heavy_ok,
        format!("rifle {rifle:?}, sword {sword:?}, bowcaster {bowcaster:?}, heavy {heavy:?}"),
    )
}

/// Loose cloth keeps off a rod in each weapon (`Wielded::weapon_capsules`). The
/// rod of a staff that is held at its middle reaches to both of its ends. The rod
/// of a sword goes from its pommel to its tip. A blade that leaves a trail when it
/// is swung changes nothing about that.
#[cfg(feature = "probes")]
fn cloth_keeps_off_a_staff() -> Result<String, String> {
    use bevy::ecs::system::SystemState;

    let mut world = World::new();
    let [root, hand] = [(); 2].map(|()| world.spawn(Transform::IDENTITY).id());
    let mut state = SystemState::<Commands>::new(&mut world);
    let sheet = Sheet::dev_jedi();
    let hands = Hands {
        held: [Some((hand, Transform::IDENTITY)), None],
        ..Hands::default()
    };
    let mut rod_of = |low: f32, high: f32, blades: Vec<usize>| -> Result<[f32; 2], String> {
        let points = (0..=100).flat_map(|step| {
            let along = low + (high - low) * step as f32 / 100.0;
            [-0.01, 0.01].map(|side| Vec3::new(side, 0.0, along))
        });
        let armed = Armed {
            root,
            name: "weapon".into(),
            follows: blades.clone(),
            ends: blades.iter().map(|_| (Vec3::ZERO, Vec3::Z)).collect(),
            blades,
            gun: None,
            power: None,
            lay: [Transform::IDENTITY; 2],
            stow: None,
            outline: points.collect(),
            shape: None,
        };
        let commands = &mut state.get_mut(&mut world).map_err(|why| why.to_string())?;
        let wielded = Wielded::new(&sheet, [Some(armed), None], &hands, commands);
        match wielded.weapon_capsules().as_slice() {
            [(_, [a, b], radius)] => Ok([a.z - radius, b.z + radius]),
            other => Err(format!("{} rods in one weapon", other.len())),
        }
    };
    let staff = rod_of(-0.9, 0.9, Vec::new())?;
    let sword = rod_of(-0.14, 0.85, Vec::new())?;
    let trail = rod_of(-0.14, 0.85, vec![0])?;
    let near =
        |got: [f32; 2], want: [f32; 2]| (0..2).all(|end| (got[end] - want[end]).abs() < 1e-3);
    sim::probe::check(
        near(staff, [-0.9, 0.9]) && near(sword, [-0.14, 0.85]) && near(trail, [-0.14, 0.85]),
        format!("staff {staff:?}, sword {sword:?}, sword with a trail {trail:?}"),
    )
}

/// Every colour crystal of `upcrystals.2da`, K1's and TSL's: each
/// lightsaber template it makes (short, long, double) draws its blades in
/// the colour of its hilt's blade texture, with KOTOR's hilt and with a JA
/// hilt a `saber.hilt.*` setting puts in its place. Heart of the Guardian's
/// hilts carry the gold texture and Mantle of the Force's the turquoise
/// one: colours JA has no blade of, which the blade takes from the texture
/// itself (`own_colour`), so orange and cyan. None of them has a
/// crossguard's side blades.
#[cfg(feature = "probes")]
fn crystal_blades() -> Result<String, String> {
    use sim::probe::check;
    let tsl = crate::installs::open(&crate::discover(), vfs::Game::Kotor2)
        .and_then(|install| install.resolver(None))
        .ok();
    let games = [("K1", crate::k1_resolver()), ("TSL", tsl)];
    if games.iter().all(|(_, resolver)| resolver.is_none()) {
        return Ok("skipped: no K1 or TSL install".into());
    }
    let (mut lines, mut wrong) = (Vec::new(), Vec::new());
    for (game, resolver) in &games {
        if let Some(resolver) = resolver {
            crystal_blades_in(game, resolver, (&mut lines, &mut wrong))?;
        }
    }
    let detail = format!("wrong: {wrong:?}; {}", lines.join("; "));
    check(wrong.is_empty(), detail)
}

/// The colour a blade is drawn in, as the scene draws it: its KOTOR
/// texture's own colour where it has one and `texture` finds it, else its
/// JA glow.
#[cfg(feature = "probes")]
fn drawn_colour(blade: &BladeSpec, texture: impl Fn(&str) -> Option<TextureIr>) -> String {
    let own = (blade.own.as_deref()).and_then(|name| own_colour(name, &texture(name)?));
    own.map_or_else(|| blade.glow.clone(), |colour| format!("{colour:.2?}"))
}

#[cfg(feature = "probes")]
fn crystal_blades_in(
    game: &str,
    resolver: &Resolver,
    (lines, wrong): (&mut Vec<String>, &mut Vec<String>),
) -> Result<(), String> {
    let source = viewer::ResolverSource(resolver);
    let crystals = asset_odyssey::creature::Tables::default()
        .get(&source, "upcrystals")
        .ok_or(format!("{game}: no upcrystals.2da"))?;
    let saber = JaSaber {
        lengths: vec![40.0; 2],
        radius: 3.0,
        ends: vec![([0.0; 3], [0.0, 0.0, 1.0]); 2],
    };
    let mut cache = BTreeMap::new();
    for row in 0..crystals.cells.len() {
        let label = crystals.text(row, "label").unwrap_or_else(String::new);
        for column in ["shortmdlvar", "longmdlvar", "doublemdlvar"] {
            let Some(template) = crystals.text(row, column) else {
                continue;
            };
            // TSL's Visas and Freedon rows name templates the install
            // does not have.
            let Some(model) = asset_odyssey::creature::item_model(&source, &template) else {
                lines.push(format!("{game} {label} {template}: no template"));
                continue;
            };
            let ir = viewer::cached(&mut cache, resolver, &model)?
                .ok_or(format!("{game} {model}: not read"))?;
            let (_, kotor) =
                kotor_blades(ir.clone()).ok_or(format!("{game} {model}: no blades"))?;
            let want: Vec<String> = (kotor.iter())
                .map(|blade| drawn_colour(blade, |name| viewer::texture(resolver, name)))
                .collect();
            // Heart of the Guardian's blades are orange, Mantle of the
            // Force's cyan.
            let hue: fn([f32; 3]) -> bool = match label.as_str() {
                "Heart" => |[r, g, b]| r > g && g > b,
                "Mantle" => |[r, g, b]| g > r && b > r,
                _ => |_| true,
            };
            let hued = kotor.iter().all(|blade| {
                (blade.own.as_deref())
                    .and_then(|name| own_colour(name, &viewer::texture(resolver, name)?))
                    .map_or(label != "Heart" && label != "Mantle", hue)
            });
            if !hued {
                wrong.push(format!("{game} {label} {template}: {want:?}"));
            }
            // No hilt of the games has a crossguard.
            if kotor.iter().any(|blade| blade.follows.is_some()) {
                wrong.push(format!("{game} {label} {template}: side blades"));
            }
            // A JA hilt stands in: a model without KOTOR's blades.
            let ja = Arc::new(JaHilt {
                sab: "probe".into(),
                ir: ModelIr {
                    id: 0,
                    meshes: Vec::new(),
                    folded: Vec::new(),
                    face: None,
                    refusals: Vec::new(),
                    ..ir.clone()
                },
                ends: kotor
                    .iter()
                    .map(|blade| (blade.origin, blade.dir))
                    .collect(),
            });
            for hilts in [
                BTreeMap::new(),
                BTreeMap::from([("single", ja.clone()), ("double", ja)]),
            ] {
                let sabers = Sabers {
                    single: saber.clone(),
                    staff: saber.clone(),
                    hilts: hilts
                        .into_iter()
                        .map(|(key, hilt)| (key.to_string(), hilt))
                        .collect(),
                };
                let mut models = vec![Placed::at(ir.clone(), [0.0; 3])];
                let mut blades = Vec::new();
                arm(
                    &mut models,
                    &mut blades,
                    [Some(0), None],
                    [Some(true), None],
                    &sabers,
                    &mut Vec::new(),
                );
                let (textures, _) = viewer::textures(resolver, &models);
                let got: Vec<String> = (blades.iter())
                    .map(|blade| drawn_colour(blade, |name| textures.get(name).cloned()))
                    .collect();
                let hilt = if sabers.hilts.is_empty() {
                    "KOTOR"
                } else {
                    "JA"
                };
                if got != want {
                    wrong.push(format!(
                        "{game} {template} with {hilt}'s hilt: {got:?}, not {want:?}"
                    ));
                }
            }
            lines.push(format!("{game} {label} {template} ({model}): {want:?}"));
        }
    }
    Ok(())
}

/// Every colour crystal's short, regular and double-bladed lightsaber in K1
/// and TSL (issue 505). The blade the scene draws for a short lightsaber is
/// as much shorter than the regular one's as the original model's blade
/// planes are. A regular blade is drawn as long as JA's. The two blades of
/// a double-bladed lightsaber are drawn as long as each other. The sim's
/// blades are checked too (`sim_short_blades`).
#[cfg(feature = "probes")]
fn short_saber_blades() -> Result<String, String> {
    use sim::probe::check;
    let tsl = crate::installs::open(&crate::discover(), vfs::Game::Kotor2)
        .and_then(|install| install.resolver(None))
        .ok();
    let games = [("K1", crate::k1_resolver()), ("TSL", tsl)];
    if games.iter().all(|(_, resolver)| resolver.is_none()) {
        return Ok("skipped: no K1 or TSL install".into());
    }
    const JA: f32 = 40.0;
    let saber = |blades: usize| JaSaber {
        lengths: vec![JA; blades],
        radius: 3.0,
        ends: vec![([0.0; 3], [0.0, 0.0, 1.0]); blades],
    };
    let sabers = Sabers {
        single: saber(1),
        staff: saber(2),
        hilts: BTreeMap::new(),
    };
    let (mut lines, mut wrong) = (Vec::new(), Vec::new());
    sim_short_blades(JA, (&mut lines, &mut wrong));
    for (game, resolver) in &games {
        let Some(resolver) = resolver else { continue };
        let source = viewer::ResolverSource(resolver);
        let crystals = asset_odyssey::creature::Tables::default()
            .get(&source, "upcrystals")
            .ok_or(format!("{game}: no upcrystals.2da"))?;
        let mut cache = BTreeMap::new();
        for row in 0..crystals.cells.len() {
            // Each column's KOTOR planes and the drawn blades.
            let mut measured = Vec::new();
            for column in ["shortmdlvar", "longmdlvar", "doublemdlvar"] {
                let template = crystals.text(row, column);
                let model = (template.as_ref())
                    .and_then(|template| asset_odyssey::creature::item_model(&source, template));
                let Some(model) = model else {
                    measured.push(None);
                    continue;
                };
                let ir = viewer::cached(&mut cache, resolver, &model)?
                    .ok_or(format!("{game} {model}: not read"))?;
                let (_, kotor) =
                    kotor_blades(ir.clone()).ok_or(format!("{game} {model}: no blades"))?;
                // Both games' short and double-bladed hilts end in a guard
                // about 7 cm long that is open on one side.
                if column != "longmdlvar"
                    && let Some(blade) =
                        (kotor.iter()).find(|blade| !(0.06..0.09).contains(&blade.guard))
                {
                    wrong.push(format!("{game} {model}: a guard of {} m", blade.guard));
                }
                let mut models = vec![Placed::at(ir, [0.0; 3])];
                let mut blades = Vec::new();
                arm(
                    &mut models,
                    &mut blades,
                    [Some(0), None],
                    [Some(true), None],
                    &sabers,
                    &mut Vec::new(),
                );
                let planes: Vec<f32> = kotor.iter().map(|blade| blade.length).collect();
                let drawn: Vec<f32> = blades.iter().map(|blade| blade.length).collect();
                lines.push(format!(
                    "{game} {model}: planes {planes:.1?}, drawn {drawn:.1?}"
                ));
                measured.push(Some((model, planes, drawn)));
            }
            let [short, long, double] = [0, 1, 2].map(|n| measured.get(n).cloned().flatten());
            if let Some((model, _, drawn)) = &long
                && drawn.iter().any(|&length| (length - JA).abs() > 0.01)
            {
                wrong.push(format!("{game} {model}: drawn {drawn:?}, not {JA}"));
            }
            // The probe's staff has both blades at the grip, so a double
            // blade is drawn shorter by the hilt's half. Its two blades
            // stay the same length.
            if let Some((model, _, drawn)) = &double
                && (drawn.len() != 2 || (drawn[0] - drawn[1]).abs() > 0.01)
            {
                wrong.push(format!("{game} {model}: drawn {drawn:?}"));
            }
            let (Some((model, planes, drawn)), Some((_, long_planes, _))) = (short, long) else {
                continue;
            };
            let want = JA * planes[0] / long_planes[0];
            if drawn.len() != 1 || (drawn[0] - want).abs() > 0.05 * want {
                wrong.push(format!(
                    "{game} {model}: drawn {drawn:?}, not about {want:.1}"
                ));
            }
        }
    }
    check(
        wrong.is_empty(),
        format!("wrong: {wrong:?}; {}", lines.join("; ")),
    )
}

/// The lengths the sim gives the blades it hits and blocks with (`full`
/// being the data's single blade), for a short lightsaber alone, in the
/// right hand of a pair and in the left hand of a pair. A short blade is
/// `SHORT_SABER_SHARE` of `full`, and a regular blade is `full`.
#[cfg(feature = "probes")]
fn sim_short_blades(full: f32, (lines, wrong): (&mut Vec<String>, &mut Vec<String>)) {
    use sim::combat::saber::{Blade, Held, Kit, SaberState, blades};
    let blade = |short| {
        Held::Blade(Blade {
            saber: true,
            double: false,
            short,
            proficient: true,
        })
    };
    let lit = SaberState {
        on: true,
        ..SaberState::default()
    };
    let short = full * blades::SHORT_SABER_SHARE;
    let cases = [
        ("short alone", [blade(true), Held::Nothing], vec![short]),
        (
            "short right, regular left",
            [blade(true), blade(false)],
            vec![short, full],
        ),
        (
            "regular right, short left",
            [blade(false), blade(true)],
            vec![full, short],
        ),
        (
            "regular pair",
            [blade(false), blade(false)],
            vec![full, full],
        ),
    ];
    for (name, hands, want) in cases {
        let kit = Kit {
            hands,
            ..Kit::default()
        };
        let got: Vec<f32> = (blades::slots(&kit, &lit, 0).iter().flatten())
            .filter_map(|slot| slot.length(Some(full)))
            .collect();
        lines.push(format!("sim {name}: {got:.1?}"));
        if got != want {
            wrong.push(format!("sim {name}: {got:?}, not {want:?}"));
        }
    }
}

/// The draws (`acting::draw_names`, `DRAW` + wield): `g1w1` … `g7w1` are
/// the `animations.2da` rows the exe's table of wield types names for its
/// draw (91, 132, 173, 214, 222, 236, 244), and K1's humanoid supermodel
/// `s_male02` has each but the two-handed sword's and the double blade's
/// (`g3w1`, `g4w1`, in no model of the install: such a body draws with no
/// clip, as the exe's check for one finds none).
#[cfg(feature = "probes")]
fn draw_clips() -> Result<String, String> {
    use sim::probe::check;
    const EXE_ROWS: [usize; 7] = [91, 132, 173, 214, 222, 236, 244];
    let Some(index) = crate::k1_index() else {
        return Ok("skipped: no K1 install".into());
    };
    let resolver = crate::k1_open(&index, None)?;
    let table = resolver
        .read("animations", fmt_odyssey::ResType::TWO_DA)
        .and_then(|bytes| fmt_odyssey::twoda::TwoDa::parse(&bytes).ok())
        .ok_or("no animations.2da")?;
    let column = table.column("name").ok_or("no name column")?;
    let rows: Vec<String> = EXE_ROWS
        .iter()
        .map(|&row| {
            table
                .get(row, column)
                .and_then(|cell| std::str::from_utf8(cell).ok())
                .map_or_else(String::new, |name| name.trim().to_ascii_lowercase())
        })
        .collect();
    let clips = session::clip_names(&viewer::ResolverSource(&resolver), "s_male02");
    let names: Vec<String> = crate::acting::draw_names()
        .take(7)
        .map(|(_, name)| name)
        .collect();
    let missing: Vec<&String> = names.iter().filter(|name| !clips.contains(name)).collect();
    check(
        rows == names && missing == ["g3w1", "g4w1"],
        format!(
            "the exe's draw rows name {rows:?}, the view's draws {names:?}; missing from s_male02: {missing:?}"
        ),
    )
}

/// K1's blaster pistol (`g_w_blstrpstl001`, the one Taris's duel drops)
/// lying on the floor: its model `w_blstrpstl_001`, its base item's
/// `rotateonground` 1, so turned a quarter about its Y axis it lies flat,
/// its height the least of its extents (standing as modelled, it is not).
#[cfg(feature = "probes")]
fn floor_item() -> Result<String, String> {
    use sim::probe::check;
    const TEMPLATE: &str = "g_w_blstrpstl001";
    let Some(index) = crate::k1_index() else {
        return Ok("skipped: no K1 install".into());
    };
    let resolver = crate::k1_open(&index, None)?;
    let (model, turn) =
        asset_odyssey::creature::floor_model(&viewer::ResolverSource(&resolver), TEMPLATE)
            .ok_or(format!("{TEMPLATE}: no floor model"))?;
    let parsed = viewer::parsed(&resolver, &model)?.ok_or(format!("no model {model}"))?;
    let ir = asset_odyssey::model::ModelIr::from_model(&parsed);
    let extents = |by: &asset_odyssey::model::Matrix| {
        let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for mesh in &ir.meshes {
            let world = asset_odyssey::model::multiply(by, &ir.nodes[mesh.node].world);
            for p in &mesh.positions {
                let at = Vec3::from_array([0, 1, 2].map(|r| {
                    world[r][0] * p[0] + world[r][1] * p[1] + world[r][2] * p[2] + world[r][3]
                }));
                (low, high) = (low.min(at), high.max(at));
            }
        }
        high - low
    };
    let flat = |size: Vec3| size.z < size.x.min(size.y);
    let lying = extents(&asset_odyssey::item::ground_turn(turn));
    let standing = extents(&asset_odyssey::model::IDENTITY);
    check(
        model.eq_ignore_ascii_case("w_blstrpstl_001")
            && turn == 1
            && flat(lying)
            && !flat(standing),
        format!(
            "{TEMPLATE}: model {model}, rotateonground {turn}; lying {lying:.3?} m, as modelled {standing:.3?} m"
        ),
    )
}

/// `g_w_vbroshort002`, in `end_m01aa`'s archives only: its model through
/// the module's resources, its base item's through the install's alone.
#[cfg(feature = "probes")]
fn module_weapon() -> Result<String, String> {
    use sim::combat::sheet::Weapon;
    use sim::probe::check;
    const TEMPLATE: &str = "g_w_vbroshort002";
    let Some(index) = crate::k1_index() else {
        return Ok("skipped: no K1 install".into());
    };
    let (module, base) = (
        crate::k1_open(&index, Some("end_m01aa"))?,
        crate::k1_open(&index, None)?,
    );
    let item = |resolver: &Resolver| {
        asset_odyssey::creature::item_model(&viewer::ResolverSource(resolver), TEMPLATE)
    };
    let base_item = module
        .read(TEMPLATE, fmt_odyssey::ResType::UTI)
        .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
        .and_then(|uti| uti.root.int("BaseItem"))
        .and_then(|row| u16::try_from(row).ok())
        .ok_or(format!("{TEMPLATE}: no UTI in end_m01aa"))?;
    let mut sheet = Sheet::commoner();
    sheet.weapons[0] = Some(Weapon {
        base_item,
        ..Weapon::UNARMED
    });
    let worn = [Some(TEMPLATE.to_string()), None];
    let name = |resolver: &Resolver| -> Result<Option<String>, String> {
        let [model, _] = sheet_models(resolver, &mut BTreeMap::new(), &sheet, &worn)?;
        Ok(model.map(|ir| ir.name.to_ascii_lowercase()))
    };
    let (through_module, through_base) = (name(&module)?, name(&base)?);
    let fallback = asset_odyssey::creature::weapon_model(
        &viewer::ResolverSource(&base),
        i64::from(base_item),
        1,
    )
    .map(|name| name.to_ascii_lowercase());
    let ok = item(&base).is_none()
        && item(&module).is_some()
        && through_module.is_some()
        && through_base.is_some()
        && through_base == fallback;
    check(
        ok,
        format!(
            "{TEMPLATE} (base item {base_item}): the install alone reads no template ({:?}), the module does ({:?}); held through the module {through_module:?}, through the install alone its base item's {through_base:?} (baseitems.2da: {fallback:?})",
            item(&base),
            item(&module)
        ),
    )
}

/// The templates `entity` (its sheet `sheet`) wears in its right and left
/// hands in `snapshot`, as the armory reads them to load their models.
pub fn worn(
    snapshot: &sim::Snapshot,
    objects: &sim::Instances,
    catalog: Option<&sim::inventory::Catalog>,
    (entity, sheet): (&sim::EntityState, &Sheet),
) -> [Option<String>; 2] {
    crate::armory::worn(snapshot, objects, catalog, (entity, sheet))
}

#[cfg(feature = "probes")]
type HiltQueries = bevy::ecs::system::SystemState<(
    Query<'static, 'static, &'static mut Transform>,
    Query<'static, 'static, &'static mut Visibility>,
    Query<'static, 'static, &'static ChildOf>,
    Commands<'static, 'static>,
)>;

/// One lightsaber hung in a world of its own, for the probes of
/// `Wielded::draw`. Its blade is live blade 0, lit from the start.
#[cfg(feature = "probes")]
struct ProbeHilt {
    world: World,
    queries: HiltQueries,
    wielded: Wielded,
    lives: LiveBlades,
    fighter: Fighter,
    scene_root: Entity,
    hand: Entity,
    pelvis: Entity,
    hilt: Entity,
}

#[cfg(feature = "probes")]
impl ProbeHilt {
    fn new() -> Result<ProbeHilt, String> {
        let mut world = World::new();
        let [scene_root, hand, pelvis] =
            std::array::from_fn(|_| world.spawn(Transform::IDENTITY).id());
        let hilt = world
            .spawn((Transform::IDENTITY, Visibility::Inherited))
            .id();
        let sheet = Sheet::dev_jedi();
        let hands = Hands {
            carries: true,
            held: [Some((hand, Transform::IDENTITY)), None],
            hips: [Some((pelvis, Transform::IDENTITY)), None],
            ..Hands::default()
        };
        let armed = Armed {
            root: hilt,
            name: "saber".into(),
            blades: vec![0],
            follows: vec![0],
            ends: Vec::new(),
            gun: None,
            power: None,
            lay: [Transform::IDENTITY; 2],
            stow: None,
            outline: Arc::default(),
            shape: None,
        };
        let mut queries = HiltQueries::new(&mut world);
        let wielded = {
            let (_, _, _, mut commands) = queries
                .get_mut(&mut world)
                .map_err(|e| format!("state: {e}"))?;
            Wielded::new(&sheet, [Some(armed), None], &hands, &mut commands)
        };
        queries.apply(&mut world);
        let lit = crate::scene::LiveBlade {
            lit: true,
            trail_ms: 1.0,
        };
        Ok(ProbeHilt {
            world,
            queries,
            wielded,
            lives: LiveBlades(vec![lit]),
            fighter: Fighter::of(&sheet),
            scene_root,
            hand,
            pelvis,
            hilt,
        })
    }

    /// Draws one frame. What the hilt hangs from after it.
    fn draw(&mut self, armed: bool, thrown_at: Option<[f32; 3]>) -> Result<Option<Entity>, String> {
        let moment = Moment {
            fighter: &self.fighter,
            alive: true,
            ms: 1000.0,
            origin: [0.0; 3],
            thrown_at,
            torso: "BOTH_STAND1",
            armed,
            hidden: Hide::None,
            guns_in_hand: None,
            eye: false,
            sighted: 0.0,
            hiding: false,
            odyssey_trail_ms: 0.0,
        };
        let (mut transforms, mut visibility, parents, mut commands) = self
            .queries
            .get_mut(&mut self.world)
            .map_err(|e| format!("state: {e}"))?;
        let mut props = Props {
            visibility: &mut visibility,
            parents: &parents,
            lives: &mut self.lives,
            commands: &mut commands,
            root: Some(self.scene_root),
        };
        self.wielded.draw(&moment, &mut transforms, &mut props);
        self.queries.apply(&mut self.world);
        Ok(self.world.get::<ChildOf>(self.hilt).map(ChildOf::parent))
    }
}

/// A thrown lightsaber returning on the same frame the character is holstered
/// must hang from the pelvis, not get overwritten back onto the hand; and any
/// `ChildOf` drift onto the hand while holstered heals on the next draw.
#[cfg(feature = "probes")]
fn thrown_saber_returning_to_belt_stays_on_pelvis() -> Result<String, String> {
    use sim::combat::saber::Thrown;

    let mut hung = ProbeHilt::new()?;
    let at = [10.0, 0.0, 0.0];
    hung.fighter.saber.thrown = Some(Thrown {
        flight: Flight::Out,
        at,
        velocity: [1.0, 0.0, 0.0],
        since: 0,
        aim_at: 0,
        hit_until: 0,
        level: 1,
    });
    let flying = hung.draw(true, Some(at))?;
    hung.fighter.saber.thrown = None;
    hung.fighter.sheath = Sheath::Holstered;
    let returned = hung.draw(false, None)?;
    let (hand, pelvis, scene_root) = (hung.hand, hung.pelvis, hung.scene_root);
    hung.world.entity_mut(hung.hilt).insert(ChildOf(hand));
    let healed = hung.draw(false, None)?;

    sim::probe::check(
        flying == Some(scene_root) && returned == Some(pelvis) && healed == Some(pelvis),
        format!(
            "flying={flying:?} (want {scene_root:?}), returned={returned:?} (want {pelvis:?}), healed={healed:?} (want {pelvis:?})"
        ),
    )
}

/// A lightsaber whose model is despawned under it (its body went with an
/// area) lights no blade in the empty air, and the number of its blade is
/// given back when it is retired.
#[cfg(feature = "probes")]
fn lost_saber_goes_dark_and_gives_its_blade_back() -> Result<String, String> {
    let mut hung = ProbeHilt::new()?;
    hung.world.despawn(hung.hilt);
    hung.draw(true, None)?;
    let lit = hung.lives.get(0);
    let retired = {
        let (_, _, _, mut commands) = hung
            .queries
            .get_mut(&mut hung.world)
            .map_err(|e| format!("state: {e}"))?;
        hung.wielded.retire(&mut commands)
    };
    hung.queries.apply(&mut hung.world);
    sim::probe::check(
        lit == crate::scene::LiveBlade::default() && retired == [0],
        format!("blade {lit:?}, blades given back {retired:?}"),
    )
}

#[cfg(feature = "probes")]
fn procedural_blade_textures_cover_every_saber_shader() -> Result<String, String> {
    let map = procedural_blade_textures();
    let expected = shaders();
    for shader in &expected {
        let Some(tex) = map.get(shader) else {
            return Err(format!("missing procedural blade texture for {shader}"));
        };
        if tex.width == 0 || tex.height == 0 {
            return Err(format!("{shader} must be non-empty"));
        }
        if !tex.mips.first().is_some_and(|m| m.iter().any(|&b| b > 0)) {
            return Err(format!("{shader} must have non-zero pixel data"));
        }
    }
    let flare = stand_in_flare_texture();
    if flare.width == 0
        || flare.height == 0
        || !flare.mips.first().is_some_and(|m| m.iter().any(|&b| b > 0))
    {
        return Err("stand-in saber flare texture must be non-empty".into());
    }
    let stand_in = Sabers::stand_in();
    if stand_in.single.lengths != [40.0] || stand_in.staff.lengths != [32.0, 32.0] {
        return Err(format!(
            "unexpected stand-in saber lengths: single={:?} staff={:?}",
            stand_in.single.lengths, stand_in.staff.lengths
        ));
    }
    Ok(format!(
        "{} blade shaders + flare + lengths",
        expected.len()
    ))
}

#[cfg(feature = "probes")]
fn middle_direction_probe() -> Result<String, String> {
    let codir = [
        (Vec3::new(0.0, 0.0, 0.2), Vec3::Y),
        (Vec3::new(0.0, 0.0, 0.6), Vec3::Y),
    ];
    let opposed = [
        (Vec3::new(0.0, 0.0, -0.4), -Vec3::Z),
        (Vec3::new(0.0, 0.0, 0.4), Vec3::Z),
    ];
    let codir_mid = middle(&codir);
    let opposed_mid = middle(&opposed);
    sim::probe::check(
        codir_mid == Vec3::ZERO && opposed_mid.abs_diff_eq(Vec3::ZERO, 1e-5),
        format!("codir={codir_mid:?}, opposed={opposed_mid:?}"),
    )?;
    let shifted = [
        (Vec3::new(0.0, 0.0, 0.2), -Vec3::Z),
        (Vec3::new(0.0, 0.0, 1.0), Vec3::Z),
    ];
    let shifted_mid = middle(&shifted);
    sim::probe::check(
        shifted_mid.abs_diff_eq(Vec3::new(0.0, 0.0, 0.6), 1e-5),
        format!("shifted={shifted_mid:?}"),
    )
}
