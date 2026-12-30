//! Characters in the seats of vehicles.
//!
//! The simulation carries a rider along with the craft, but a character of the
//! simulation always stands upright. This view leans the rider with the craft
//! and puts it on the seat as the craft is drawn in this frame. A passenger who
//! joined a game sees the craft and the own character at the same moment this
//! way. A creature that is ridden is put there too, so it stays under its rider. In the room inside
//! of a ship the people in the seats of this ship are put on their seats in the same way.
//! While the camera is at the eyes of somebody in a seat, the people who walk about in the room of
//! the ship are put into this room as it is drawn ([`walk`]).
//!
//! A character that gets in goes from the place where it stood to the seat, and one that gets out
//! goes to its exit ([`Way`]). The animation of the record plays in the meantime (`cast`). In the
//! seat the hands and the feet go to the places that the record names (`GripRecord`).

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use kjk_game::cast::BodyRoots;
use kjk_game::hud_api::{
    Cockpit, DrawnCraft, DrawnCrafts, OwnView, PresentedSnapshot, SceneSwap, nearby,
};
use kjk_game::limbs::Limbs;
use kjk_game::scene::{RenderOrigin, SceneEntity, game_to_bevy, to_bevy_exact};
use kjk_game::ship_inside;
use sim::combat::Sheath;
use sim::craft::SeatState;
use sim::{Presented, SimId, Snapshot};
use vehicle_api::records::{GripRecord, SeatRecord};
use vehicle_api::{SeatDef, VehicleDef};

use crate::looks::Looks;

/// The soles of a character are this far under its origin, in metres.
const SOLES_M: f32 = -sim::motion::SOLE_Z * collision::UNIT;

/// The hands and feet of somebody who gets in or out hold on to the vehicle in this share of the
/// time at the seat.
const HOLDS: f32 = 0.35;

/// How far a character is on its way, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Way {
    In(f32),
    /// To the exit with this number.
    Out(f32, u8),
    Sits,
}

impl Way {
    /// The way of the character in the seat `state`, `ago_ms` before the moment of that state.
    pub fn of(state: &SeatState, record: &SeatRecord, ago_ms: f32) -> Self {
        let done = |whole_ms: u16| {
            let left_ms = f32::from(state.busy_ms) + ago_ms;
            (1.0 - left_ms / f32::from(whole_ms.max(1))).clamp(0.0, 1.0)
        };
        match state.leaving {
            Some(exit) => Self::Out(done(record.leave_ms), exit),
            None if state.is_busy() => Self::In(done(record.enter_ms)),
            None => Self::Sits,
        }
    }

    /// How far the character is from the seat, from 0 to 1. It starts and stops gently.
    pub fn away(self) -> f32 {
        let gentle = |share: f32| share * share * (3.0 - 2.0 * share);
        match self {
            Self::In(done) => 1.0 - gentle(done),
            Self::Out(done, _) => gentle(done),
            Self::Sits => 0.0,
        }
    }

    /// How much the hands and the feet hold on to the vehicle, from 0 to 1.
    pub fn holds(self) -> f32 {
        match self {
            Self::In(done) => ((done - 1.0 + HOLDS) / HOLDS).clamp(0.0, 1.0),
            Self::Out(done, _) => (1.0 - done / HOLDS).clamp(0.0, 1.0),
            Self::Sits => 1.0,
        }
    }
}

/// A place for the soles of a character and the way that it looks, seen from the craft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stand {
    at: Vec3,
    turn: Quat,
}

impl Stand {
    fn seat(record: &SeatRecord) -> Self {
        Self {
            at: Vec3::from_array(record.at) - Vec3::Z * SOLES_M,
            // KOTOR's characters look along their Y axis.
            turn: Quat::from_rotation_z(record.facing_deg.to_radians() - FRAC_PI_2),
        }
    }

    /// The exit `exit` of the seat `nth`, where the character stands upright on the ground of
    /// `level`. The exits of a vehicle that hovers are over the ground.
    fn exit(vehicle: &VehicleDef, nth: usize, exit: u8, (craft, level): Around) -> Self {
        let exits = match vehicle.record.inside {
            Some(_) => vehicle.exits_inside(nth),
            None => vehicle.ways_out(nth),
        };
        let seat = Self::seat(&vehicle.seats[nth].record);
        let at = exits.get(usize::from(exit));
        let ahead = craft.rot * seat.turn * Vec3::Y;
        let upright = Quat::from_rotation_z(ahead.y.atan2(ahead.x) - FRAC_PI_2);
        let at = at.map_or(seat.at, |at| Vec3::from_array(*at));
        let soles = (craft.exact + (craft.rot * at).as_dvec3()).as_vec3();
        let ground = sim::standing_room(level, soles.to_array());
        let down = ground.map_or(0.0, |ground| ground[2] - soles.z);
        let back = craft.rot.inverse();
        Self {
            at: at + back * (Vec3::Z * down),
            turn: back * upright,
        }
    }

    fn towards(self, to: Self, share: f32) -> Self {
        Self {
            at: self.at.lerp(to.at, share),
            turn: self.turn.slerp(to.turn, share),
        }
    }
}

/// A craft as it is drawn, and the level that it is in.
type Around<'a> = (&'a DrawnCraft, &'a sim::Level);

/// Where the character in the seat `nth` of the craft `around` is on its way `way`. It got in from
/// the place `from`.
fn place(
    (vehicle, nth): (&VehicleDef, usize),
    way: Way,
    around: Around,
    from: Option<Stand>,
) -> Stand {
    let seat = Stand::seat(&vehicle.seats[nth].record);
    let other = match way {
        Way::Sits => return seat,
        Way::Out(_, exit) => Stand::exit(vehicle, nth, exit, around),
        Way::In(_) => from.unwrap_or(seat),
    };
    seat.towards(other, way.away())
}

/// Where each character that gets into a seat came from.
type Starts = BTreeMap<SimId, Stand>;

/// Where `who` stood before it got into a seat of `craft`, whose body has the turn `turn` now.
fn start(shown: &Presented, who: SimId, craft: &DrawnCraft, turn: Quat) -> Option<Stand> {
    let before = shown.previous();
    let seated = before
        .crafts
        .iter()
        .filter_map(|(_, own)| own.seats.as_ref());
    if seated
        .flat_map(|seats| &seats.0)
        .any(|seat| seat.occupant == Some(who))
    {
        return None;
    }
    let soles = Vec3::from_array(before.get(who)?.position) - Vec3::Z * SOLES_M;
    let back = craft.rot.inverse();
    Some(Stand {
        at: back * (soles.as_dvec3() - craft.exact).as_vec3(),
        turn: back * turn,
    })
}

/// The places that the record names for the hands or for the feet, seen from the craft.
fn grips(
    (names, places): (&[String], &[[f32; 3]]),
    node: impl Fn(&str) -> Option<Vec3>,
) -> [Option<Vec3>; 2] {
    std::array::from_fn(|side| {
        let own = places.get(side).map(|at| Vec3::from_array(*at));
        match names.get(side) {
            Some(name) => Some(node(name)? + own.unwrap_or(Vec3::ZERO)),
            None => own,
        }
    })
}

/// Holds the hands and the feet of a body to the places in `record`. `stand` is where the body is
/// in the craft, and `share` says how much they hold.
fn hold(
    limbs: &Limbs,
    record: &GripRecord,
    (stand, scale, share): (Stand, Vec3, f32),
    node: impl Fn(&str, &Query<&mut Transform>) -> Option<Vec3>,
    transforms: &mut Query<&mut Transform>,
) {
    let body = Transform::from_translation(stand.at)
        .with_rotation(stand.turn)
        .with_scale(scale);
    let to_body = body.compute_affine().inverse();
    let hands = (&limbs.hands, &record.hands, &record.hands_at);
    let feet = (&limbs.feet, &record.feet, &record.feet_at);
    for (own, names, places) in [hands, feet] {
        let wanted = grips((names, places), |name| node(name, transforms));
        for (limb, wanted) in own.iter().zip(wanted) {
            if let (Some(limb), Some(wanted)) = (limb, wanted) {
                limb.reach(to_body.transform_point3(wanted), share, transforms);
            }
        }
    }
}

/// How far ahead of its eyes somebody who aims a pistol points the arm, in metres. The arm is
/// shorter than that, so it is straight.
const AIMS_M: f32 = 10.0;

/// Where `who` points a pistol from the seat `seat`, seen from the shoulders and along the axes of
/// the game. There is nothing for somebody whose weapon is away, and in a seat where nobody can
/// use an own weapon.
fn aims(now: &Snapshot, who: SimId, seat: &SeatDef) -> Option<Vec3> {
    if !seat.record.open || seat.guns().next().is_some() {
        return None;
    }
    let at = now.entities.binary_search_by_key(&who, |entity| entity.id);
    let entity = &now.entities[at.ok()?];
    let is_out = entity.fighter.as_ref()?.sheath == Sheath::Drawn;
    let (ahead, ..) = sim::math::angle_vectors(entity.player.as_ref()?.view);
    is_out.then(|| Vec3::from_array(ahead) * AIMS_M)
}

/// Stretches the right arm of a body that sits at `stand` in a craft with the turn `rot` along
/// `aim`.
fn point(
    limbs: &Limbs,
    (stand, scale): (Stand, Vec3),
    (rot, aim): (Quat, Vec3),
    transforms: &mut Query<&mut Transform>,
) {
    let Some(arm) = &limbs.hands[1] else {
        return;
    };
    let body = Transform::from_rotation(stand.turn).with_scale(scale);
    let ahead = body
        .compute_affine()
        .inverse()
        .transform_vector3(rot.inverse() * aim);
    if let Some(shoulder) = arm.root(transforms) {
        arm.reach(shoulder + ahead, 1.0, transforms);
    }
}

/// Bodies moved under a `RenderOrigin`-centered root while seated so riders
/// keep exact alignment with craft hulls far from the cell origin.
#[derive(Resource, Default)]
pub struct SeatedBodies {
    generation: u32,
    /// What seated bodies hang from when the render origin is shifted. It has
    /// the axes of the game, and its middle is the render origin (`looks::Roots`).
    space: Option<Entity>,
    /// Original parent (`SceneRoot`, or `None` if unparented) of each reparented body root.
    reparented: BTreeMap<Entity, Option<Entity>>,
    starts: Starts,
}

/// Restores a reparented body to its original parent (or detaches it when it had none).
fn restore_parent(
    body: Entity,
    old_parent: Option<Entity>,
    transforms: &Query<&mut Transform>,
    commands: &mut Commands,
) {
    if !transforms.contains(body) {
        return;
    }
    match old_parent {
        Some(parent) if transforms.contains(parent) => {
            commands.entity(body).try_insert(ChildOf(parent));
        }
        Some(_) => {
            commands.entity(body).try_despawn();
        }
        None => {
            commands.entity(body).try_remove::<ChildOf>();
        }
    }
}

/// Ensures `body` is a child of the render-origin-centered `space`, remembering
/// its original parent so it can be restored when leaving the seat.
fn attach_to_space(
    body: Entity,
    state: &mut SeatedBodies,
    parents: &Query<&ChildOf>,
    kept: &mut BTreeSet<Entity>,
    commands: &mut Commands,
) {
    let space = *state.space.get_or_insert_with(|| {
        let axes = Transform::from_rotation(game_to_bevy());
        commands
            .spawn((axes, Visibility::default(), SceneEntity))
            .id()
    });
    let current = parents.get(body).ok().map(ChildOf::parent);
    if current != Some(space) {
        state.reparented.entry(body).or_insert(current);
        commands.entity(body).try_insert(ChildOf(space));
    }
    kept.insert(body);
}

/// Where somebody who walks about in the room of a ship is drawn. `body` is how the body stands in
/// the room, upright and at another place, and `place` is where the character is in the ship. The
/// middle of the ship is drawn at `at`, and the ship has the turn `rot`.
fn walk(body: Transform, place: Vec3, (at, rot): (Vec3, Quat)) -> Transform {
    Transform {
        translation: at + rot * (place - Vec3::Z * SOLES_M),
        rotation: rot * body.rotation,
        ..body
    }
}

/// Puts everybody who sits in a craft on the seat, and a creature that carries
/// somebody under its riders.
#[allow(clippy::too_many_arguments)]
pub fn sit(
    presented: Res<PresentedSnapshot>,
    crafts: Res<DrawnCrafts>,
    (swap, own, cockpit): (Res<SceneSwap>, Option<Res<OwnView>>, Option<Res<Cockpit>>),
    (roots, looks): (Res<BodyRoots>, Res<Looks>),
    origin: Option<Res<RenderOrigin>>,
    (parents, limbs): (Query<&ChildOf>, Query<&Limbs>),
    mut transforms: Query<&mut Transform>,
    mut state: ResMut<SeatedBodies>,
    mut commands: Commands,
) {
    if state.space.is_some_and(|space| !transforms.contains(space)) {
        state.space = None;
        state.reparented.clear();
    }
    if swap.generation != state.generation {
        state.generation = swap.generation;
        for (body, old_parent) in std::mem::take(&mut state.reparented) {
            restore_parent(body, old_parent, &transforms, &mut commands);
        }
        if let Some(space) = state.space.take() {
            commands.entity(space).try_despawn();
        }
    }
    let shifted = origin.as_deref().is_some_and(|o| o.origin_mm != [0, 0, 0]);
    let to_space = game_to_bevy().inverse();
    let mut kept = BTreeSet::new();
    let catalog = swap.level.vehicles();
    let (before, now) = (presented.0.previous(), presented.0.current());
    let ago_ms = now.time_ms.saturating_sub(before.time_ms) as f32 * (1.0 - presented.0.alpha());
    let mut came = Starts::new();
    // In the room of a ship the people in its seats are drawn too.
    let around = (own.as_ref()).and_then(|own| ship_inside::around(own, &swap.level));
    let ship = (around.as_ref())
        .and_then(|(id, state)| Some((*id, DrawnCraft::around(state.body.as_ref()?))));
    for (id, craft_state) in nearby(now, around.as_ref()) {
        let own_ship = ship.as_ref().filter(|(ship, _)| *ship == id);
        let drawn = own_ship
            .map(|(_, craft)| craft)
            .or_else(|| crafts.0.get(&id));
        let (Some(seats), Some(craft)) = (&craft_state.seats, drawn) else {
            continue;
        };
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        let at = if shifted {
            to_space * to_bevy_exact(craft.exact, origin.as_deref())
        } else {
            craft.exact.as_vec3()
        };
        let carries = seats.0.iter().any(|seat| seat.occupant.is_some());
        if carries
            && catalog.mount(craft.class).is_some()
            && let Some(&root) = roots.0.get(&id)
            && let Ok(mut creature) = transforms.get_mut(root)
        {
            if shifted {
                attach_to_space(root, &mut state, &parents, &mut kept, &mut commands);
            }
            creature.translation = at;
            creature.rotation = craft.rot * Quat::from_rotation_z(-FRAC_PI_2);
        }
        // Somebody who got out in the last tick is at the exit until that tick is drawn.
        let was = before.crafts.iter().find(|(other, _)| *other == id);
        let was = was.and_then(|(_, craft)| craft.seats.as_ref());
        let got_out = |nth: usize| {
            let was = was?.0.get(nth).filter(|was| was.leaving.is_some())?;
            let who = was.occupant.filter(|who| seats.of(*who).is_none())?;
            let is_drawn = presented.0.alpha() >= 1.0;
            (!is_drawn).then_some((who, Way::Out(1.0, was.leaving?)))
        };
        for (nth, (seat, taken)) in vehicle.seats.iter().zip(&seats.0).enumerate() {
            if seat.is_remote() {
                continue;
            }
            let sits = (taken.occupant).map(|who| (who, Way::of(taken, &seat.record, ago_ms)));
            let Some((who, way)) = sits.or_else(|| got_out(nth)) else {
                continue;
            };
            let Some(&root) = roots.0.get(&who) else {
                continue;
            };
            let Ok(mut transform) = transforms.get_mut(root) else {
                continue;
            };
            if shifted {
                attach_to_space(root, &mut state, &parents, &mut kept, &mut commands);
            }
            let from = matches!(way, Way::In(_)).then(|| {
                (state.starts.get(&who).copied())
                    .or_else(|| start(&presented.0, who, craft, transform.rotation))
                    .unwrap_or_else(|| Stand::exit(vehicle, nth, 0, (craft, &swap.level)))
            });
            came.extend(from.map(|from| (who, from)));
            let place = place((vehicle, nth), way, (craft, &swap.level), from);
            transform.translation = at + craft.rot * place.at;
            transform.rotation = craft.rot * place.turn;
            let scale = transform.scale;
            if let Ok(limbs) = limbs.get(root) {
                hold(
                    limbs,
                    &seat.record.ik,
                    (place, scale, way.holds()),
                    |name, transforms| looks.node(id, name, transforms),
                    &mut transforms,
                );
                let aim = aims(now, who, seat).filter(|_| way == Way::Sits);
                if let Some(aim) = aim {
                    point(limbs, (place, scale), (craft.rot, aim), &mut transforms);
                }
            }
        }
    }
    state.starts = came;
    let walkers = own.as_ref().and_then(|own| own.walkers.as_ref());
    if let Some((walkers, craft)) =
        walkers.and_then(|walkers| Some((walkers, crafts.0.get(&cockpit.as_ref()?.0?)?)))
    {
        let at = if shifted {
            to_space * to_bevy_exact(craft.exact, origin.as_deref())
        } else {
            craft.exact.as_vec3()
        };
        for (who, place) in &walkers.at {
            let Some(&root) = roots.0.get(who) else {
                continue;
            };
            let Ok(mut body) = transforms.get_mut(root) else {
                continue;
            };
            if shifted {
                attach_to_space(root, &mut state, &parents, &mut kept, &mut commands);
            }
            *body = walk(*body, *place, (at, craft.rot));
        }
    }
    let left: Vec<Entity> = state
        .reparented
        .keys()
        .copied()
        .filter(|body| !kept.contains(body))
        .collect();
    for body in left {
        let Some(old_parent) = state.reparented.remove(&body) else {
            continue;
        };
        restore_parent(body, old_parent, &transforms, &mut commands);
    }
}

/// The probe group `riders`.
#[cfg(feature = "probes")]
#[path = "riders_probes.rs"]
pub mod probes;
