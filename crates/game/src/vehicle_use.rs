//! The player's side of a seat in a vehicle.
//!
//! `take_keys` runs right after the keys and the pads are read. It finds the
//! seat that the player's character sits in ([`VehicleUse`]) and takes away the
//! keys that only do something on foot. In the pilot's seat of a ground vehicle
//! the keys for left and right turn the player's view.
//!
//! [`steer`] then makes the controls of the vehicle from what is left. The nose
//! of the vehicle follows where the player looks. The other keys in a pilot's
//! seat are these:
//!
//! | Key | Ground vehicle | Ship |
//! |---|---|---|
//! | Forward, Backward | Throttle and reverse | Throttle and reverse |
//! | Left, Right | Turn | Move to the side |
//! | Jump | Jump | Move up |
//! | Crouch | Brake | Move down |
//! | Walk | Boost | Boost |
//! | Stealth | | Switch the flight assist off while it is held |
//! | Holster | | Dock, and leave the dock port again |
//!
//! The keys for the attack and the other attack fire the guns of the seat.
//! In every seat the use key leaves the vehicle, and the keys of the action bar
//! change to the seat with that number.
//!
//! The play view draws every craft at the moment that it draws the characters at
//! ([`drawn`]), and its camera stands behind the vehicle ([`Chase`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::math::DVec3;
use bevy::prelude::*;
use sim::action::Action;
use sim::craft::{CraftBody, CraftState, vehicle_buttons};
use sim::math::{add, scale};
use sim::{Command, DetQuat, InternId, SimId, Snapshot, VehicleAxes, buttons};
use vehicle_api::{VehicleCatalog, VehicleDef};

use crate::leader_view::{Busy, busy};
use crate::loot::Outgoing;
use crate::pad::Actions;
use crate::scripted_input::ScriptedPlayInput;
use crate::settings::Action as Key;
use crate::sim_host::{Look, OwnSeat, OwnView, PresentedSnapshot, SceneSwap, look_view_angles};

/// How fast the nose turns to where the player looks. When it is one degree
/// away, it turns with this many degrees in a second.
const FOLLOW_HZ: f32 = 4.0;

/// How much of the fastest turn the keys for left and right ask for. The rest
/// lets the nose catch up with the view.
const KEY_TURN: f32 = 0.85;

/// How far a ship leans into its fastest turn, in degrees.
const BANK_DEG: f32 = 25.0;

/// The keys that do nothing in a seat.
const ON_FOOT: [Key; 26] = [
    Key::Attack,
    Key::AltAttack,
    Key::Aim,
    Key::Block,
    Key::Kick,
    Key::DuelAltAttack,
    Key::SaberStyle,
    Key::NextFeat,
    Key::Security,
    Key::Wheel,
    Key::Holster,
    Key::SwitchWeapons,
    Key::Form,
    Key::RightHand,
    Key::LeftHand,
    Key::LockOn,
    Key::Bar1,
    Key::Bar2,
    Key::Bar3,
    Key::Bar4,
    Key::Bar5,
    Key::Bar6,
    Key::Bar7,
    Key::Bar8,
    Key::Bar9,
    Key::Bar10,
];

/// The keys that change the seat, by the number of the seat.
const SEATS: [Key; 10] = [
    Key::Bar1,
    Key::Bar2,
    Key::Bar3,
    Key::Bar4,
    Key::Bar5,
    Key::Bar6,
    Key::Bar7,
    Key::Bar8,
    Key::Bar9,
    Key::Bar10,
];

/// The seat that the player's character sits in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seated {
    pub vehicle: SimId,
    /// The vehicle's record.
    pub class: InternId,
    /// The place of the seat in the record.
    pub seat: u8,
    /// Whether the player steers the vehicle from this seat now.
    pub steers: bool,
    /// Whether the keys for left and right turn the vehicle.
    side_keys_turn: bool,
    rot: DetQuat,
    /// How fast the vehicle can pitch, yaw and roll, in radians per second.
    turn: [f32; 3],
    /// Metres per second.
    pub top_speed: f32,
}

impl Seated {
    /// Whether the vehicle drives or floats over the ground. A ship flies.
    pub const fn on_ground(&self) -> bool {
        self.side_keys_turn
    }
}

/// The seat of the player at this computer.
#[derive(Resource, Debug, Default)]
pub struct VehicleUse {
    pub seated: Option<Seated>,
    /// Whether the use key was up since the character sat down. The press that
    /// got the character in does not get it out again. The sim has this rule
    /// too, but a player who joined learns of the seat later than the host.
    use_was_up: bool,
    /// Whether the keys for the attack and for the other attack are held.
    fires: [bool; 2],
    /// Whether the key that docks is held.
    docks: bool,
}

/// A craft at the moment that is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnCraft {
    pub class: InternId,
    /// The middle of the craft in the area, in metres.
    pub at: Vec3,
    /// How the craft is turned. It looks along its X axis, and Z is up.
    pub rot: Quat,
    /// Metres per second, along the axes of the area.
    pub vel: Vec3,
}

/// Every craft of the area as the play view drew this frame.
#[derive(Resource, Debug, Default)]
pub struct DrawnCrafts(pub BTreeMap<SimId, DrawnCraft>);

/// What names a shot of a vehicle: the vehicle, its gun, and the time at which
/// it fired.
pub type ShotKey = (SimId, u8, u64);

/// A shot of a vehicle at the moment that is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnShot {
    /// The record of the shot.
    pub kind: InternId,
    /// Where it is in the area, in metres.
    pub at: Vec3,
    /// Metres per second, along the axes of the area.
    pub vel: Vec3,
    /// How long it has flown.
    pub age_ms: f32,
}

/// Every shot of a vehicle in the area as the play view drew this frame.
#[derive(Resource, Debug, Default)]
pub struct DrawnShots(pub BTreeMap<ShotKey, DrawnShot>);

pub struct VehicleUsePlugin;

impl Plugin for VehicleUsePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VehicleUse>()
            .init_resource::<DrawnCrafts>()
            .init_resource::<DrawnShots>()
            .add_systems(
                PreUpdate,
                take_keys
                    .in_set(crate::pad::Sampled)
                    .after(crate::photo_mode::take_keys)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .run_if(resource_exists::<OwnSeat>)
                    .run_if(resource_exists::<SceneSwap>),
            )
            .add_systems(
                Update,
                fact.run_if(resource_exists::<PresentedSnapshot>)
                    .run_if(resource_exists::<console::DumpFacts>),
            );
    }
}

/// The vehicles in a run's `dump`: the seat of the player, what the player asks
/// of it, and every craft and shot that is drawn.
fn fact(
    (used, crafts, shots): (Res<VehicleUse>, Res<DrawnCrafts>, Res<DrawnShots>),
    presented: Res<PresentedSnapshot>,
    mut facts: ResMut<console::DumpFacts>,
) {
    if !facts.wanted() {
        return;
    }
    let snapshot = presented.0.current();
    let seated = used.seated.map(|seated| {
        serde_json::json!({
            "vehicle": seated.vehicle.0,
            "seat": seated.seat,
            "steers": seated.steers,
            "fires": used.fires,
            "docks": used.docks,
        })
    });
    let crafts = crafts.0.iter().map(|(id, craft)| {
        let state = craft_of(snapshot, *id);
        serde_json::json!({
            "id": id.0,
            "at": craft.at.to_array(),
            "speed_m_s": craft.vel.length(),
            "hull": state.and_then(|state| state.systems.as_ref()).map(|systems| systems.hull),
            "docked": state.and_then(|state| state.body.as_ref())
                .is_some_and(|body| matches!(body.contact, sim::craft::Contact::Docked(..))),
        })
    });
    let crafts: Vec<serde_json::Value> = crafts.collect();
    let fact = serde_json::json!({
        "seated": seated,
        "crafts": crafts,
        "shots": shots.0.len(),
    });
    facts.0.insert("vehicles".into(), fact);
}

fn craft_of(snapshot: &Snapshot, id: SimId) -> Option<&CraftState> {
    let at = (snapshot.crafts)
        .binary_search_by_key(&id, |(id, _)| *id)
        .ok()?;
    Some(&snapshot.crafts[at].1)
}

/// The seat that the character `who` sits in.
fn seated(snapshot: &Snapshot, catalog: &VehicleCatalog, who: SimId) -> Option<Seated> {
    let (vehicle, body, seats, state) = snapshot.crafts.iter().find_map(|(id, state)| {
        let (body, seats) = (state.body.as_ref()?, state.seats.as_ref()?);
        seats.of(who).map(|_| (*id, body, seats, state))
    })?;
    let seat = seats.of(who)?;
    let def = catalog.vehicle(body.class)?;
    let stats = state.stats.or_else(|| catalog.stats(state));
    let tuning = catalog.tuning(body.tuning);
    Some(Seated {
        vehicle,
        class: body.class,
        seat,
        steers: def.steering(seats) == Some(usize::from(seat)),
        side_keys_turn: tuning.is_some_and(|tuning| tuning.model.side_keys_turn()),
        rot: body.body.rot,
        turn: stats.map_or([0.0; 3], |stats| stats.turn),
        top_speed: stats.map_or(0.0, |stats| stats.top_speed),
    })
}

/// How the view has to turn to look along the vehicle, in degrees to the right
/// and down. It is for a player whose character has just sat down. Without it, a
/// vehicle turns at once to where the player looked on foot.
fn turn_to_the_front(snapshot: &Snapshot, seat: sim::Seat, rot: DetQuat) -> Option<Vec2> {
    use sim::combat::mind::turn;
    let view = snapshot.body(seat)?.player?.view;
    let front = rot.turn_f32([1.0, 0.0, 0.0]);
    let yaw = front[1].atan2(front[0]).to_degrees();
    let down = (-front[2]).atan2(front[0].hypot(front[1])).to_degrees();
    Some(Vec2::new(turn(view[1], yaw), turn(down, view[0])))
}

/// Finds the seat of the player's character, takes the keys away that do
/// nothing in it, and turns the view with the keys that turn a ground vehicle.
#[allow(clippy::too_many_arguments)]
fn take_keys(
    mut used: ResMut<VehicleUse>,
    mut actions: ResMut<Actions>,
    mut outgoing: Option<ResMut<Outgoing>>,
    (presented, own): (Res<PresentedSnapshot>, Option<Res<OwnView>>),
    (seat, swap): (Res<OwnSeat>, Res<SceneSwap>),
    (taken, scripted): (Busy, Option<Res<ScriptedPlayInput>>),
    time: Res<Time>,
) {
    let snapshot = own
        .as_ref()
        .map_or(&presented.0, |own| &own.presented)
        .current();
    let catalog = swap.level.vehicles();
    let now = (snapshot.standing(seat.0)).and_then(|body| seated(snapshot, catalog, body.id));
    let vehicle = |seated: &Option<Seated>| seated.as_ref().map(|seated| seated.vehicle);
    if vehicle(&now) != vehicle(&used.seated) {
        used.use_was_up = false;
        let front = (now.as_ref()).and_then(|now| turn_to_the_front(snapshot, seat.0, now.rot));
        actions.look += front.unwrap_or_default();
    }
    used.seated = now;
    (used.fires, used.docks) = ([false; 2], false);
    let Some(now) = now else {
        return;
    };
    let by_script = |key| {
        scripted
            .as_ref()
            .is_some_and(|scripted| scripted.holds(key))
    };
    let guns = [Key::Attack, Key::AltAttack].map(|key| actions.held(key) || by_script(key));
    let docks = actions.held(Key::Holster);
    let picked = (SEATS.iter()).position(|key| actions.pressed(*key));
    for key in ON_FOOT {
        actions.set_held(key, false);
        actions.clear_pressed(key);
    }
    if busy(taken) {
        return;
    }
    (used.fires, used.docks) = (guns, docks);
    if !actions.held(Key::Use) {
        used.use_was_up = true;
    }
    let seats = (catalog.vehicle(now.class)).map_or(0, |vehicle| vehicle.seats.len());
    if let (Some(seat), Some(outgoing)) = (picked, &mut outgoing)
        && seat < seats
        && seat != usize::from(now.seat)
    {
        outgoing.0.push(Action::EnterSeat {
            vehicle: now.vehicle,
            seat: seat as u8,
        });
    }
    let side = side_turn(&now, &actions);
    actions.look.x += (side * time.delta_secs()).to_degrees();
}

/// How fast the keys for left and right turn the vehicle, in radians per second
/// to the right.
fn side_turn(seated: &Seated, actions: &Actions) -> f32 {
    if !seated.steers || !seated.side_keys_turn {
        return 0.0;
    }
    let (_, right) = crate::pad::step(actions, false, || false);
    f32::from(right) / 127.0 * seated.turn[1] * KEY_TURN
}

/// The command of a player whose character sits in a vehicle. `look` and
/// `offset_deg` are where the player looks (`sim_host::look_view_angles`). On
/// foot the command stays as it is.
pub(crate) fn steer(
    used: Option<&VehicleUse>,
    actions: &Actions,
    (look, offset_deg): (Look, [f32; 2]),
    command: Command,
) -> Command {
    let Some((used, seated)) = used.and_then(|used| Some((used, used.seated.as_ref()?))) else {
        return command;
    };
    let buttons = [
        (actions.held(Key::Use) && used.use_was_up, buttons::USE),
        (used.fires[0], buttons::ATTACK),
        (used.fires[1], buttons::ALT_ATTACK),
    ];
    let mut command = Command {
        forward: 0,
        right: 0,
        up: 0,
        buttons: (buttons.into_iter())
            .filter(|(is_held, _)| *is_held)
            .fold(0, |all, (_, button)| all | button),
        force: 0,
        holds: 0,
        // The low bits belong to the vehicle. The others are those of mods.
        extra: command.extra & !u64::from(u16::MAX),
        ..command
    };
    if !seated.steers {
        return command;
    }
    let held = |key| actions.held(key);
    let (forward, right) = crate::pad::step(actions, false, || false);
    let mut pressed = vec![(held(Key::Walk), vehicle_buttons::BOOST)];
    command.forward = forward;
    if seated.side_keys_turn {
        pressed.push((held(Key::Jump), vehicle_buttons::JUMP));
        pressed.push((held(Key::Crouch), vehicle_buttons::BRAKE));
    } else {
        command.right = right;
        command.up = 127 * i8::from(held(Key::Jump)) - 127 * i8::from(held(Key::Crouch));
        pressed.push((held(Key::Stealth), vehicle_buttons::ASSIST_OFF));
        pressed.push((used.docks, vehicle_buttons::DOCK));
    }
    for (_, button) in pressed.into_iter().filter(|(on, _)| *on) {
        command.extra |= u64::from(button);
    }
    let view = look_view_angles(look, offset_deg);
    command.vehicle_axes = VehicleAxes::new(turn_rates(seated, view, side_turn(seated, actions)));
    command
}

/// The rates of pitch, yaw and roll that bring the nose to where the player
/// looks, from -1 to 1. `view` has pitch, yaw and roll in degrees, and the view
/// itself turns to the right by `side` radians per second.
fn turn_rates(seated: &Seated, view: [f32; 3], side: f32) -> [f32; 3] {
    let (forward, _, up) = sim::math::angle_vectors(view);
    // Where the player looks, along the axes of the vehicle.
    let back = seated.rot.inverse();
    let (ahead, top) = (back.turn_f32(forward), back.turn_f32(up));
    let share = |radians_s: f32, most: f32| {
        if most > 0.0 {
            (radians_s / most).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    };
    let [pitch, yaw, roll] = seated.turn;
    let left = ahead[1].atan2(ahead[0]);
    let turn = share(left * FOLLOW_HZ - side, yaw);
    if seated.side_keys_turn {
        return [0.0, turn, 0.0];
    }
    let nose_up = ahead[2].atan2(ahead[0].hypot(ahead[1]));
    // A ship keeps its top where the player's view has it, and leans into its
    // turns. Its own up tells nothing while it looks the other way.
    let level = if ahead[0] > 0.0 {
        (-top[1]).atan2(top[2]) - turn * BANK_DEG.to_radians()
    } else {
        0.0
    };
    [
        share(nose_up * FOLLOW_HZ, pitch),
        turn,
        share(level * FOLLOW_HZ, roll),
    ]
}

/// The pose of every character that sits in a vehicle, as its seat names it. The
/// text is empty when the seat names none.
pub(crate) fn poses<'a>(
    snapshot: &Snapshot,
    catalog: &'a VehicleCatalog,
) -> BTreeMap<SimId, &'a str> {
    let mut poses = BTreeMap::new();
    for (_, craft) in &snapshot.crafts {
        let (Some(seats), Some(body)) = (&craft.seats, &craft.body) else {
            continue;
        };
        let Some(vehicle) = catalog.vehicle(body.class) else {
            continue;
        };
        for (seat, taken) in vehicle.seats.iter().zip(&seats.0) {
            let pose = seat.record.pose.as_deref().unwrap_or("");
            poses.extend(taken.occupant.map(|who| (who, pose)));
        }
    }
    poses
}

/// Where the crafts are at the moment `ms` of `history`. The craft `steered`,
/// which the player steers, comes from the player's own predictions (`own`) as
/// the player's character does.
pub(crate) fn drawn(
    (history, ms): (&[Arc<Snapshot>], f64),
    own: Option<&crate::cast::Own<'_>>,
    steered: Option<SimId>,
) -> BTreeMap<SimId, DrawnCraft> {
    let mut crafts = BTreeMap::new();
    if let Some((from, to, t)) = crate::cast::snapshots_at(history, ms) {
        for (id, _) in &to.crafts {
            crafts.extend(between((from, to, t), *id).map(|craft| (*id, craft)));
        }
    }
    if let (Some(own), Some(id)) = (own, steered)
        && let Some(at) = crate::cast::snapshots_at(own.history, own.ms)
        && let Some(mut craft) = between(at, id)
    {
        craft.at += Vec3::from_array(own.correction) * collision::UNIT;
        crafts.insert(id, craft);
    }
    crafts
}

/// Where the shots of vehicles are at the moment `ms` of `history`. The shots of
/// the craft `steered` come from the player's own predictions, so that they
/// leave the guns where the player sees them.
pub(crate) fn drawn_shots(
    (history, ms): (&[Arc<Snapshot>], f64),
    own: Option<&crate::cast::Own<'_>>,
    steered: Option<SimId>,
) -> BTreeMap<ShotKey, DrawnShot> {
    let ours = own.and(steered);
    let mut shots = BTreeMap::new();
    let mut add = |history: &[Arc<Snapshot>], ms: f64, is_own: bool| {
        let Some((from, to, _)) = crate::cast::snapshots_at(history, ms) else {
            return;
        };
        // A shot that hits something is gone from the later snapshot.
        for shot in from.shots.iter().chain(&to.shots) {
            let age_ms = ms - shot.start_ms as f64;
            if age_ms < 0.0 || (ours == Some(shot.shooter)) != is_own {
                continue;
            }
            let vel = Vec3::from_array(shot.vel);
            let flown = vel.as_dvec3() * (age_ms / 1_000.0);
            let at = DVec3::from_array(shot.from.metres()) + flown;
            let drawn = DrawnShot {
                kind: shot.kind,
                at: at.as_vec3(),
                vel,
                age_ms: age_ms as f32,
            };
            shots.insert((shot.shooter, shot.gun, shot.start_ms), drawn);
        }
    };
    add(history, ms, false);
    if let Some(own) = own.filter(|_| ours.is_some()) {
        add(own.history, own.ms, true);
    }
    shots
}

/// The craft `id` between two snapshots. A craft that is new in the second one
/// stands where that one has it.
fn between((from, to, t): (&Snapshot, &Snapshot, f32), id: SimId) -> Option<DrawnCraft> {
    let body = |snapshot| craft_of(snapshot, id).and_then(|state| state.body);
    let end: CraftBody = body(to)?;
    let start = body(from).unwrap_or(end).body;
    let end_body = end.body;
    let quat = |rot: DetQuat| Quat::from_array(rot.unit().map(|part| part as f32)).normalize();
    let point = |at: [f64; 3]| DVec3::from_array(at);
    let at = point(start.pos.metres()).lerp(point(end_body.pos.metres()), f64::from(t));
    Some(DrawnCraft {
        class: end.class,
        at: at.as_vec3(),
        rot: quat(start.rot).slerp(quat(end_body.rot), t),
        vel: Vec3::from_array(start.vel).lerp(Vec3::from_array(end_body.vel), t),
    })
}

/// How the camera behind a vehicle stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Chase {
    /// What the camera looks at, in metres of the area.
    pub pivot: [f32; 3],
    /// Where the camera stands when no wall is in the way.
    pub at: [f32; 3],
    /// Pitch, yaw and roll in degrees.
    pub angles: [f32; 3],
    /// The field of view in degrees from the top of the screen to its bottom.
    pub fov: f32,
}

/// How far behind a vehicle the camera stands, for a vehicle without any
/// length and for each metre of half its length.
const BEHIND_M: [f32; 2] = [2.5, 2.0];

/// How far over the top of the hull the camera looks, for a vehicle without any
/// length and for each metre of half its length. The hull must not hide what the
/// guns point at.
const OVER_M: [f32; 2] = [0.3, 0.15];

/// How much wider the view gets at the vehicle's top speed.
const FAST_FOV: f32 = 0.18;

impl Chase {
    /// The camera behind `craft`. `view` has where the player looks, in degrees,
    /// and `fov` is the field of view on foot.
    pub(crate) fn behind(
        vehicle: &VehicleDef,
        top_speed: f32,
        craft: &DrawnCraft,
        view: [f32; 3],
        fov: f32,
    ) -> Self {
        let (low, high) = vehicle.bounds;
        let half = ((high[0] - low[0]) / 2.0).max((high[1] - low[1]) / 2.0);
        let angles = [view[0], view[1], 0.0];
        let (forward, _, _) = sim::math::angle_vectors(angles);
        let pivot = (craft.at + Vec3::Z * (high[2] + OVER_M[0] + OVER_M[1] * half)).to_array();
        let away = BEHIND_M[0] + BEHIND_M[1] * half;
        let fast = if top_speed > 0.0 {
            (craft.vel.length() / top_speed).min(1.5)
        } else {
            0.0
        };
        Self {
            pivot,
            at: add(pivot, scale(forward, -away)),
            angles,
            fov: (fov * (1.0 + FAST_FOV * fast)).min(120.0),
        }
    }
}

/// The camera of the player who sits in a vehicle, or none on foot. `view` is
/// where the player looks with the free look, in degrees.
pub(crate) fn chase(
    used: Option<&VehicleUse>,
    crafts: &BTreeMap<SimId, DrawnCraft>,
    level: &sim::Level,
    (view, fov): ([f32; 3], f32),
) -> Option<Chase> {
    let seated = used?.seated.as_ref()?;
    let craft = crafts.get(&seated.vehicle)?;
    let vehicle = level.vehicles().vehicle(craft.class)?;
    Some(Chase::behind(vehicle, seated.top_speed, craft, view, fov))
}

#[cfg(feature = "probes")]
#[path = "vehicle_use_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
