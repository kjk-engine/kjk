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
//! | Block | | Put the landing gear out while it is held |
//! | Holster | | Dock, and leave the dock port again |
//!
//! In every seat of a ship in space, [`EJECT_KEY`] gets the character into an escape pod
//! once it was held for [`EJECT_HELD_S`]. It takes that long because nobody should lose the
//! ship by a slip of the finger.
//!
//! A joystick (`joystick`) turns the vehicle itself, and the view goes along with
//! a ship, also when it rolls. The mouse takes over again when the player moves
//! it. A lever for the throttle works beside both.
//!
//! The keys for the attack and the other attack fire the guns of the seat.
//! In every seat the use key leaves the vehicle, and the keys of the action bar
//! change to the seat with that number.
//!
//! Two keys use the parts with effects ([`PART_KEYS`]), and the last four keys of
//! the action bar share the power ([`POWER_KEYS`]). They work in every seat, because
//! the sim knows which seats may do that. The pilot uses an object in space, such as a cargo
//! capsule, with [`OBJECT_KEY`].
//!
//! A mod can have keys of its own for a seat ([`reaches`]). In every seat
//! [`crate::vehicle_screen::SCREEN_KEY`] opens the screen for the vehicle.
//!
//! The missiles of a seat fly to the middle of the ship that they are locked on. [`AIM_KEY`]
//! picks a part of that ship for them, and each further press the next part.
//!
//! The pilot also gives orders to the own squad with the keys of [`WING_KEYS`], and so does
//! somebody else who can give orders to the ship ([`Seated::commands`]). The keys
//! of [`HELM_KEYS`] order the ship itself to fly on, or to keep a side to another ship.
//! While it does so the mouse only turns the view. The ship is steered by hand again as
//! soon as the player presses a key that moves it.
//!
//! A character on foot repairs a damaged part of a vehicle while the use key is held at
//! the place for it ([`Repair`]).
//!
//! The play view draws every craft at the moment that it draws the characters at
//! ([`drawn`]), and its camera stands where the seat says ([`Chase`]). A player whose camera
//! is in first person looks out from the seat, and so does a player in a pod at an open port
//! (`hatches`). The console command `seat` gets the character
//! into a seat and chooses another camera ([`VehicleUse::ask`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::math::DVec3;
use bevy::prelude::*;
use mod_abi::view_vehicle::{CRAFT_CAMERA_M, CRAFT_CAMERA_REACHES, CraftCamera, camera_axes};
use session::mod_hooks::ResolvedModInput;
use session::view_vehicles::Known;
use sim::action::{Action, CraftOrder, HelmOrder, HelmSide, TravelOrder, WingOrder};
use sim::craft::{Course, CraftBody, CraftState, Helm, Load, RigidState, vehicle_buttons};
use sim::travel::Travel;
use sim::{Command, DetQuat, InternId, SimId, Snapshot, VehicleAxes, buttons};
use vehicle_api::records::{SeatCamera, SeatRecord};
use vehicle_api::{
    DockPort, HardpointDef, Moving, PartRules, PathDef, ShownText, VehicleCatalog, VehicleDef,
    aimed,
};
use vfs::resolver::Resolver;

use crate::console_view::ConsoleLog;
use crate::crafts_around::{CraftViews, SkyViews};
use crate::doorways::SeenDoorways;
use crate::hatches::{self, Hatch};
use crate::joystick::{Flight, Joystick};
use crate::leader_view::{Busy, busy};
use crate::loot::Outgoing;
use crate::pad::Actions;
use crate::profile::ActiveRules;
use crate::scripted_input::ScriptedPlayInput;
use crate::settings::Action as Key;
use crate::ship_inside::{self, AtPort};
use crate::sim_host::{Look, OwnSeat, OwnView, PresentedSnapshot, SceneSwap, look_view_angles};
use crate::space_trips;
use crate::teardown::SessionResources;
use crate::vehicle_says::VehicleSays;
use crate::vehicle_shots::DrawnShots;

/// How fast the nose turns to where the player looks. When it is one degree
/// away, it turns with this many degrees in a second.
const FOLLOW_HZ: f32 = 4.0;

/// How much of the fastest turn the keys for left and right ask for. The rest
/// lets the nose catch up with the view.
const KEY_TURN: f32 = 0.85;

/// How far a ship leans into its fastest turn, in degrees.
const BANK_DEG: f32 = 25.0;

/// A joystick that is pushed further than this steers in place of the mouse.
const STICK_STEERS: f32 = 0.1;

/// The mouse steers again when it moves by this many pixels in a frame.
const MOUSE_STEERS_PX: f32 = 3.0;

/// How fast the view follows a ship that a joystick turns. When it is one degree
/// away, it turns with this many degrees in a second.
const VIEW_FOLLOWS_HZ: f32 = 7.0;

/// The view of the mouse has taken over when it is within this angle, in
/// radians.
const VIEW_IS_THERE: f32 = 0.01;

/// The keys that do nothing in a seat.
const ON_FOOT: [Key; 27] = [
    Key::Attack,
    Key::AltAttack,
    Key::Aim,
    AIM_KEY,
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

/// The keys that use the parts with effects, and the button of each.
pub const PART_KEYS: [(Key, u16); 2] = [
    (Key::Kick, vehicle_buttons::SPECIAL),
    (Key::NextFeat, vehicle_buttons::COUNTERMEASURES),
];

/// The keys that let the engines, the shields, the weapons or the other systems go
/// first when the parts share the power. In a vehicle with so many seats that such a
/// key belongs to a seat, it changes the seat.
pub const POWER_KEYS: [Key; 4] = [Key::Bar7, Key::Bar8, Key::Bar9, Key::Bar10];

/// The place of the first of [`POWER_KEYS`] in [`SEATS`].
const FIRST_POWER_KEY: usize = SEATS.len() - POWER_KEYS.len();

/// The keys that give an order to the own squad, and each order.
pub const WING_KEYS: [(Key, WingOrder); 4] = [
    (Key::Form, WingOrder::Attack),
    (Key::SwitchWeapons, WingOrder::Free),
    (Key::LeftHand, WingOrder::Follow),
    (Key::RightHand, WingOrder::Hold),
];

/// The keys that give an order to the own ship. The first one lets it fly on to where the
/// player looks, or ends the order that it has. With the second one it keeps its left side
/// to the target, and with each further press the next side.
pub const HELM_KEYS: [Key; 2] = [Key::Wheel, Key::SaberStyle];

/// The keys that choose where the ship flies to, back and on, and the key that gives the
/// chosen order. The last one changes the leader of the party while nothing is chosen.
pub const TRIP_KEYS: [Key; 3] = [Key::PreviousInteraction, Key::NextInteraction, Key::Leader];

/// The key that uses an object in space, such as a cargo capsule.
pub const OBJECT_KEY: Key = Key::DuelAltAttack;

/// The key that locks the missiles on the ship that is closest to the crosshair.
pub const TARGET_KEY: Key = Key::Aim;

/// The key that lets the missiles fly to the next part of the ship that they are locked on.
pub const AIM_KEY: Key = Key::SwapShoulder;

/// The keys that a character with a pistol has in an open seat. The attack keys belong to every
/// seat.
const PISTOL_KEYS: [Key; 2] = [Key::Aim, Key::Holster];

/// The key for the escape pod.
pub const EJECT_KEY: Key = Key::Security;

/// How long this key has to be held, in seconds.
const EJECT_HELD_S: f32 = 1.0;

/// How long the console's `seat leave` holds the use key, and `seat special` the key for the
/// special part.
const LEAVE_HELD_S: f32 = 0.1;

/// A ship turns by less than this between two frames, in degrees.
const MOST_TURN_DEG: f32 = 30.0;

/// The sides of a ship in the order in which the key goes through them.
const HELM_SIDES: [HelmSide; 4] = [
    HelmSide::Left,
    HelmSide::Right,
    HelmSide::Front,
    HelmSide::Rear,
];

/// A ship with an order flies at least with this share of its top speed. One that stands
/// still when the order comes would stay where it is.
const LEAST_ORDERED: f32 = 0.25;

/// A damaged part of a vehicle that the player's character is close enough to for a
/// repair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repair {
    pub vehicle: SimId,
    /// The hardpoint that the part is in.
    pub hardpoint: InternId,
}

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
    /// Whether the player can give an order to the ship from this seat ([`HELM_KEYS`]), and to
    /// the ships of its squad ([`WING_KEYS`]).
    pub commands: bool,
    /// Whether the vehicle can fly in space. The host refuses the journey of any other one.
    pub flies_in_space: bool,
    /// Whether the player can send the ship on a journey from this seat. Nobody can who controls
    /// it from a distance, because the character would stay behind.
    pub travels: bool,
    /// The order that the ship carries out by itself.
    pub helm: Option<Helm>,
    /// How the ship travels through the galaxy.
    pub travel: Option<Travel>,
    /// Whether the keys for left and right turn the vehicle.
    side_keys_turn: bool,
    /// Whether the character can use a pistol in this seat. The keys that aim it and that put it
    /// away then work as on foot.
    has_free_hands: bool,
    rot: DetQuat,
    /// How fast the vehicle can pitch, yaw and roll, in radians per second.
    turn: [f32; 3],
    /// How fast the vehicle is, in metres per second.
    speed: f32,
    /// Metres per second.
    pub top_speed: f32,
}

impl Seated {
    /// The order that the key with the number `nth` in [`HELM_KEYS`] gives.
    fn told(&self, nth: usize) -> HelmOrder {
        let share = if self.top_speed > 0.0 {
            (self.speed / self.top_speed).clamp(LEAST_ORDERED, 1.0)
        } else {
            1.0
        };
        let speed = (share * 255.0).round() as u8;
        match (nth, self.helm.map(|helm| (helm.course, helm.speed))) {
            (0, Some(_)) => HelmOrder::End,
            (0, None) => HelmOrder::Course { speed },
            (_, Some((Course::Keep { to, side, far_m }, speed))) => {
                let now = HELM_SIDES.iter().position(|own| *own == side);
                let next = now.map_or(0, |now| (now + 1) % HELM_SIDES.len());
                HelmOrder::Keep {
                    to: Some(to),
                    side: HELM_SIDES[next],
                    far_m,
                    speed,
                }
            }
            _ => HelmOrder::Keep {
                to: None,
                side: HELM_SIDES[0],
                far_m: 0,
                speed,
            },
        }
    }

    /// Whether the vehicle drives or floats over the ground. A ship flies.
    pub const fn on_ground(&self) -> bool {
        self.side_keys_turn
    }
}

/// The seat of the player at this computer.
#[derive(Resource, Debug, Default)]
pub struct VehicleUse {
    pub seated: Option<Seated>,
    /// The channels of this seat, such as `flight` or `my_mod:sensors`.
    channels: Vec<String>,
    /// What the character on foot can repair where it stands.
    pub repair: Option<Repair>,
    /// Whether the use key has something to do with a vehicle here, such as a free seat
    /// or a damaged part. The screen tells the player so.
    pub offers: bool,
    /// Whether the use key was up since the character sat down. The press that
    /// got the character in does not get it out again. The sim has this rule
    /// too, but a player who joined learns of the seat later than the host.
    use_was_up: bool,
    /// How long the use key is still held because the console asked for that (`seat leave`).
    leaves_s: f32,
    /// The same for the key of the special part (`seat special`).
    uses_part_s: f32,
    /// Whether the keys for the attack and for the other attack are held.
    fires: [bool; 2],
    /// Whether the key that docks is held.
    docks: bool,
    /// Whether the key for the landing gear is held.
    gear: bool,
    /// Whether the key that picks another target for the missiles is held.
    picks: bool,
    /// Whether the key that locks the missiles on the ship at the crosshair is held.
    locks: bool,
    /// How long [`EJECT_KEY`] is held already, in seconds.
    eject_held_s: f32,
    /// The buttons of [`PART_KEYS`], [`POWER_KEYS`] and [`OBJECT_KEY`] that are held, as bits
    /// of [`vehicle_buttons`].
    parts: u16,
    /// What the axes of the joysticks ask of the vehicle.
    flight: Flight,
    /// Whether a joystick turns the vehicle, and not the player's view.
    by_stick: bool,
    /// How the view of a ship is turned while a joystick steers it, and shortly
    /// after that.
    leans: Option<Quat>,
    /// What the display tells the player for some seconds.
    pub says: VehicleSays,
    /// How many orders for a journey the pilot can choose from now (`space_trips`).
    pub trips: usize,
    /// The one that is chosen.
    pub trip: Option<TravelOrder>,
    /// Where a mod wants the camera in this frame (`kjk.view_vehicle@1`).
    pub(crate) mod_camera: Option<CraftCamera>,
    /// Whether the player looks around freely and the view does not steer. The cameras `orbit`
    /// and `rail` are like this.
    looks_around: bool,
    /// How far the vehicle turns the player's view in this frame, in degrees to the right and
    /// down (`sim_host::PlayerInput::read`).
    pub(crate) turned: Vec2,
    /// Where the view of a player looks from this frame on whose character has just sat down. This is
    /// the front of the vehicle. Without it, a vehicle turns at once to where the player looked on
    /// foot.
    pub(crate) front: Option<[f32; 3]>,
    /// Whether the player looks through the port of a vehicle without an inside (`hatches`).
    pub(crate) looks_out: bool,
    /// How many notches of the mouse wheel closer the camera `orbit` is.
    closer: f32,
    /// The camera that the console asked for in place of the one of the seat.
    asked_camera: Option<AskedCamera>,
    /// The words of the console's `seat` commands that were not carried out yet.
    asked: Vec<Vec<String>>,
}

/// A camera that the console asked for (`seat camera`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct AskedCamera {
    kind: SeatCamera,
    /// How far the camera `orbit` is to the left of the nose and up from the vehicle, in
    /// degrees. Without it the camera stands where the player looks from.
    side: Option<[f32; 2]>,
    /// How many times further away than usual the camera `orbit` is.
    far: f32,
}

/// The vehicle that the camera is inside of in this frame. Its room is drawn in place of its hull.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct Cockpit(pub Option<SimId>);

/// Whether an input of a mod works now. One that belongs to a channel of a seat works only
/// while the player's character sits in such a seat. The host has the same rule for actions.
/// The other inputs of a combat mode (`of_mode`) work only on foot, because the vehicle has
/// the same keys and buttons.
pub(crate) fn reaches(used: Option<&VehicleUse>, input: &ResolvedModInput, of_mode: bool) -> bool {
    let Some(channel) = &input.channel else {
        return !(of_mode && sits(used));
    };
    used.is_some_and(|used| used.seated.is_some() && used.channels.contains(channel))
}

/// Whether the player's character sits in a vehicle. Then the keys, the mouse and the camera
/// belong to the vehicle in each combat mode (`combat_modes`).
pub fn sits(used: Option<&VehicleUse>) -> bool {
    used.is_some_and(|used| used.seated.is_some())
}

/// The vehicles around the player's character, for a `seat` command of the console.
struct Place<'a> {
    crafts: Vec<(SimId, &'a CraftState)>,
    /// The crafts that the character gets into through a port, such as a boarding pod.
    ports: Vec<AtPort>,
    catalog: &'a VehicleCatalog,
    /// Where the character is, in metres.
    at: Vec3,
}

impl Place<'_> {
    /// The vehicle that the character sits in, or else the closest one with a seat that `name`
    /// means, and the number of that seat.
    fn seat(&self, own: Option<SimId>, name: &str) -> Option<(SimId, u8)> {
        let number = name
            .parse::<usize>()
            .ok()
            .and_then(|nth| nth.checked_sub(1));
        let here = self.crafts.iter().filter_map(|(id, craft)| {
            let body = craft.body.as_ref()?;
            let at = DVec3::from_array(body.body.pos.metres());
            Some((*id, body.class, at))
        });
        let behind = (self.ports.iter()).map(|at| (at.id, at.class, at.port.as_dvec3()));
        let mut found = Vec::new();
        for (id, class, at) in here.chain(behind) {
            let Some(def) = self.catalog.vehicle(class) else {
                continue;
            };
            let named = def.seats.iter().position(|seat| seat.name == name);
            let nth = named.or(number).filter(|nth| *nth < def.seats.len());
            let away = at.distance(self.at.as_dvec3());
            let away = if own == Some(id) { -1.0 } else { away };
            found.extend(nth.map(|nth| (away, id, nth as u8)));
        }
        let nearest = found.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
        nearest.map(|(_, id, nth)| (id, nth))
    }
}

impl VehicleUse {
    /// Whether an order from the console waits for its answer.
    pub(crate) fn was_asked(&self) -> bool {
        !self.asked.is_empty()
    }

    /// Whether the player presses the key that uses an object in space ([`OBJECT_KEY`]).
    pub fn uses_object(&self) -> bool {
        self.parts & vehicle_buttons::USE_OBJECT != 0
    }

    /// Runs the console's `seat` command in the next frame.
    pub fn ask(&mut self, words: Vec<String>) {
        self.asked.push(words);
    }

    /// Carries out a `seat` command. The answer is what the simulation has to do for it.
    fn carry_out(&mut self, words: &[String], place: &Place) -> Result<Option<Action>, String> {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["camera"] | ["camera", "off"] => {
                self.asked_camera = None;
                Ok(None)
            }
            ["camera", kind, numbers @ ..] => {
                let kind = (SeatCamera::ALL.iter().copied())
                    .find(|camera| camera.word() == *kind)
                    .ok_or_else(|| format!("There is no camera \"{kind}\" for a seat."))?;
                let number = |text: &&str| {
                    (text.parse::<f32>().ok())
                        .filter(|number| number.is_finite())
                        .ok_or_else(|| format!("\"{text}\" is not a number."))
                };
                let numbers = numbers.iter().map(number).collect::<Result<Vec<_>, _>>()?;
                self.asked_camera = Some(AskedCamera {
                    kind,
                    side: (numbers.first())
                        .map(|left| [*left, numbers.get(1).copied().unwrap_or(0.0)]),
                    far: numbers.get(2).map_or(1.0, |far| far.clamp(0.1, 20.0)),
                });
                Ok(None)
            }
            ["leave"] => {
                (self.seated).ok_or("You do not sit in a vehicle.")?;
                self.leaves_s = LEAVE_HELD_S;
                Ok(None)
            }
            ["special"] => {
                (self.seated).ok_or("You do not sit in a vehicle.")?;
                self.uses_part_s = LEAVE_HELD_S;
                Ok(None)
            }
            ["part"] => {
                (self.seated).ok_or("You do not sit in a vehicle.")?;
                Ok(Some(Action::OrderCraft(CraftOrder::Aim {
                    hardpoint: None,
                })))
            }
            ["part", name] => {
                (self.seated).ok_or("You do not sit in a vehicle.")?;
                let hardpoint = Some(InternId::of(name));
                Ok(Some(Action::OrderCraft(CraftOrder::Aim { hardpoint })))
            }
            [name] => {
                let own = self.seated.map(|seated| seated.vehicle);
                let (vehicle, seat) = (place.seat(own, name))
                    .ok_or_else(|| format!("No vehicle here has a seat \"{name}\"."))?;
                Ok(Some(Action::EnterSeat { vehicle, seat }))
            }
            _ => Err("The command seat needs a seat or the word camera.".to_string()),
        }
    }
}

#[cfg(feature = "probes")]
impl VehicleUse {
    /// The seat that the character `who` has in `snapshot`, for the checks of the screen.
    pub fn of(snapshot: &Snapshot, catalog: &VehicleCatalog, who: SimId) -> Self {
        Self {
            seated: seated(snapshot, catalog, who),
            ..Self::default()
        }
    }

    /// The same while the player presses the key for an object in space.
    pub fn at_object(self) -> Self {
        Self {
            parts: vehicle_buttons::USE_OBJECT,
            ..self
        }
    }

    /// The seat of a pilot, for the checks of the devices.
    pub(crate) fn piloting() -> Self {
        Self {
            seated: Some(Seated {
                vehicle: SimId(1),
                class: InternId::NONE,
                seat: 0,
                steers: true,
                commands: true,
                flies_in_space: false,
                travels: true,
                helm: None,
                travel: None,
                side_keys_turn: false,
                has_free_hands: false,
                rot: DetQuat::IDENTITY,
                turn: [1.0; 3],
                speed: 0.0,
                top_speed: 100.0,
            }),
            ..Self::default()
        }
    }
}

/// A craft at the moment that is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnCraft {
    pub class: InternId,
    /// The middle of the craft in the area, in metres.
    pub at: Vec3,
    /// The same place with all its digits. Far from the middle of the area, `at`
    /// steps by millimetres.
    pub exact: DVec3,
    /// How the craft is turned. It looks along its X axis, and Z is up.
    pub rot: Quat,
    /// Metres per second, along the axes of the area.
    pub vel: Vec3,
    /// What moves on the craft besides its body.
    pub moving: Moving,
    /// Where the turrets of each seat point, along the axes of the craft. A vehicle
    /// without turrets has none.
    pub aims: Vec<Vec3>,
}

impl DrawnCraft {
    /// The ship around the room or the area that is drawn, with the body that
    /// `ship_inside::around` gives it. It does not move.
    pub fn around(craft: &CraftBody) -> Self {
        let exact = DVec3::from_array(craft.body.pos.metres());
        let rot = craft.body.rot.unit().map(|part| part as f32);
        Self {
            class: craft.class,
            at: exact.as_vec3(),
            exact,
            rot: Quat::from_array(rot).normalize(),
            vel: Vec3::ZERO,
            moving: Moving::default(),
            aims: Vec::new(),
        }
    }
}

/// Every craft of the area as the play view drew this frame.
#[derive(Resource, Debug, Default)]
pub struct DrawnCrafts(pub BTreeMap<SimId, DrawnCraft>);

/// The crafts whose model is in the scene. A craft without one cannot be seen, because its model is
/// still read. A dump names them.
#[derive(Resource, Debug, Default)]
pub struct CraftsWithModel(pub BTreeSet<SimId>);

/// How many pieces of ships that broke up are drawn. A dump names the number.
#[derive(Resource, Debug, Default)]
pub struct DrawnPieces(pub usize);

pub struct VehicleUsePlugin;

impl Plugin for VehicleUsePlugin {
    fn build(&self, app: &mut App) {
        add_take_keys(app);
        app.init_session_resource::<VehicleUse>()
            .init_session_resource::<DrawnCrafts>()
            .init_session_resource::<DrawnShots>()
            .init_session_resource::<DrawnPieces>()
            .init_session_resource::<CraftsWithModel>()
            .init_session_resource::<Cockpit>()
            .init_session_resource::<hatches::Turning>()
            .add_systems(
                PreUpdate,
                hatches::look
                    .in_set(CraftViews)
                    .in_set(crate::pad::Sampled)
                    .after(take_keys)
                    .run_if(resource_exists::<Hatch>)
                    .run_if(resource_exists::<OwnView>)
                    .run_if(resource_exists::<OwnSeat>),
            )
            .add_systems(
                PostUpdate,
                hatches::follow
                    .in_set(CraftViews)
                    .in_set(crate::play_view::Drawn)
                    .after(crate::play_view::draw)
                    .run_if(resource_exists::<Hatch>)
                    .run_if(resource_exists::<SeenDoorways>),
            )
            .add_systems(
                Update,
                crate::charts::follow
                    .in_set(SkyViews)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .run_if(resource_exists::<SceneSwap>),
            )
            .add_systems(
                Update,
                crate::vehicle_screen::show
                    .in_set(CraftViews)
                    .before(crate::ui_view::Stepped)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .run_if(resource_exists::<OwnSeat>)
                    .run_if(resource_exists::<SceneSwap>),
            )
            .add_systems(
                Update,
                fact.run_if(console::facts_are_wanted)
                    .run_if(resource_exists::<PresentedSnapshot>),
            );
    }
}

/// The vehicles in a run's `dump`: the seat of the player, what the player asks
/// of it, every craft and shot that is drawn, and how many suns, planets and
/// other bodies are in the sky.
fn fact(
    (used, crafts, models): (Res<VehicleUse>, Res<DrawnCrafts>, Res<CraftsWithModel>),
    (shots, pieces): (Res<DrawnShots>, Res<DrawnPieces>),
    (presented, sky, swap): (
        Res<PresentedSnapshot>,
        Option<Res<crate::space_bodies::SpaceSky>>,
        Option<Res<SceneSwap>>,
    ),
    mut facts: ResMut<console::DumpFacts>,
) {
    let snapshot = presented.0.current();
    let seated = used.seated.map(|seated| {
        let body = craft_of(snapshot, seated.vehicle).and_then(|craft| craft.body.as_ref());
        let turns = body.map(|body| Vec3::from_array(body.body.spin).length().to_degrees());
        serde_json::json!({
            "vehicle": seated.vehicle.0,
            "turns_deg_s": turns,
            "seat": seated.seat,
            "steers": seated.steers,
            "fires": used.fires,
            "docks": used.docks,
            "picks": used.picks,
            "locks": used.locks,
            "ejects": used.eject_held_s >= EJECT_HELD_S,
            "parts": used.parts,
            "helm": seated.helm.map(|helm| format!("{helm:?}")),
            "travel": seated.travel.map(|travel| format!("{travel:?}")),
            "port": (swap.as_deref())
                .and_then(|swap| way_to_port(snapshot, swap.level.vehicles(), seated.vehicle))
                .map(|way| way.to_array()),
        })
    });
    let systems = (used.seated)
        .and_then(|seated| craft_of(snapshot, seated.vehicle)?.systems.as_ref())
        .map(|systems| {
            let parts = systems.parts.iter().map(|part| {
                serde_json::json!({
                    "integrity": part.integrity,
                    "heat": part.heat,
                    "hot": part.hot,
                    "wait_ms": part.wait_ms,
                    "on": part.on,
                })
            });
            let parts: Vec<serde_json::Value> = parts.collect();
            serde_json::json!({ "pips": systems.pips, "shields": systems.shields, "parts": parts })
        });
    let lock = (used.seated)
        .and_then(|seated| Some((seated, craft_of(snapshot, seated.vehicle)?.seats.as_ref()?)))
        .and_then(|(seated, seats)| seats.0.get(usize::from(seated.seat)))
        .and_then(|seat| {
            let part = seat.part.map(|part| part.0);
            Some(serde_json::json!({ "on": seat.lock?.0, "ms": seat.lock_ms, "part": part }))
        });
    let missiles = (snapshot.crafts.iter()).filter(|(_, craft)| craft.missile.is_some());
    let crafts = crafts.0.iter().map(|(id, craft)| {
        let state = craft_of(snapshot, *id);
        serde_json::json!({
            "id": id.0,
            "at": craft.at.to_array(),
            "turned": craft.rot.to_array(),
            "speed_m_s": craft.vel.length(),
            "model": models.0.contains(id),
            "hull": state.and_then(|state| state.systems.as_ref()).map(|systems| systems.hull),
            "docked": state.and_then(|state| state.body.as_ref())
                .is_some_and(|body| matches!(body.contact, sim::craft::Contact::Docked(..))),
        })
    });
    let crafts: Vec<serde_json::Value> = crafts.collect();
    let fact = serde_json::json!({
        "sky_bodies": sky.map_or(0, |sky| sky.bodies.len()),
        "seated": seated,
        "repairs": used.repair.map(|repair| repair.vehicle.0),
        "systems": systems,
        "crafts": crafts,
        "shots": shots.0.len(),
        "pieces": pieces.0,
        "missiles": missiles.count(),
        "says": used.says.words(),
        "lock": lock,
    });
    facts.0.insert("vehicles".into(), fact);
}

/// The way from a dock port of the ship `own` to the nearest port of another craft that it fits, in
/// metres. The way is along the axes of the ship: ahead, to the left and up.
pub fn way_to_port(snapshot: &Snapshot, catalog: &VehicleCatalog, own: SimId) -> Option<Vec3> {
    let ship = craft_of(snapshot, own)?.body?;
    let place = |body: &RigidState, port: &DockPort| {
        DVec3::from_array(body.point(port.at.pos.metres_f32()))
    };
    let others = || (snapshot.crafts.iter()).filter(|(id, _)| *id != own);
    let ways = catalog.vehicle(ship.class)?.docks().flat_map(|mine| {
        let here = place(&ship.body, &mine);
        let ports = others().filter_map(|(_, other)| {
            let body = other.body?;
            Some((body.body, catalog.vehicle(body.class)?))
        });
        let ports = ports.flat_map(|(body, def)| def.docks().map(move |port| (body, port)));
        ports
            .filter(move |(_, port)| port.takes(&mine))
            .map(move |(body, port)| (place(&body, &port) - here).as_vec3())
    });
    let way = ways.min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?;
    Some(ship.body.rot.inverse().turn_f32(way.to_array()).into())
}

fn craft_of(snapshot: &Snapshot, id: SimId) -> Option<&CraftState> {
    let at = (snapshot.crafts)
        .binary_search_by_key(&id, |(id, _)| *id)
        .ok()?;
    Some(&snapshot.crafts[at].1)
}

/// The crafts that a character on foot can be at: those of its own area, and the ship
/// `around` the room that it is in (`ship_inside::around`).
pub fn nearby<'a>(
    snapshot: &'a Snapshot,
    around: Option<&'a (SimId, CraftState)>,
) -> impl Iterator<Item = (SimId, &'a CraftState)> {
    let around = around.map(|(id, craft)| (*id, craft));
    let here = snapshot.crafts.iter().map(|(id, craft)| (*id, craft));
    here.chain(around)
}

/// What the player's seat aims at after what it aims at now: the next part of its target, or after
/// the last part the whole ship. There is nothing without a target, and nothing on a ship whose
/// parts cannot be hit on their own.
fn next_aim(
    snapshot: &Snapshot,
    catalog: &VehicleCatalog,
    seated: &Seated,
) -> Option<Option<InternId>> {
    let seats = craft_of(snapshot, seated.vehicle)?.seats.as_ref()?;
    let seat = seats.0.get(usize::from(seated.seat))?;
    let target = craft_of(snapshot, seat.lock?)?;
    let vehicle = catalog.vehicle(target.body.as_ref()?.class)?;
    let mut parts = vehicle.aims(target.systems.as_ref()?).map(|place| place.id);
    let next = match seat.part {
        None => parts.next(),
        Some(part) => parts.skip_while(|id| *id != part).nth(1),
    };
    (next.is_some() || seat.part.is_some()).then_some(next)
}

/// Whether other crafts are in a squad that `craft` leads.
fn leads_wing(snapshot: &Snapshot, craft: SimId) -> bool {
    (snapshot.crafts.iter())
        .filter_map(|(_, state)| state.pilot?.wing)
        .any(|wing| wing.leader == craft)
}

/// How much the player knows of each vehicle whose character sits in the vehicle `own`. `joined`
/// is there only for a player who joined, and has what the host told about the contacts.
pub fn known(
    snapshot: &Snapshot,
    catalog: &VehicleCatalog,
    own: Option<SimId>,
    joined: Option<&OwnView>,
) -> Known {
    let told = joined.map(|joined| {
        let told = (joined.contacts.as_ref()).filter(|told| told.craft == own);
        told.map_or(&[][..], |told| &told.found)
    });
    Known::new((snapshot, catalog), own, told)
}

/// The words of a name in a record. There are none when the game does not have the
/// line of its talk table.
pub fn text_of(name: &ShownText, resolver: Option<&Resolver>) -> Option<String> {
    let line = |number: u32| -> Option<String> {
        let talk = resolver?.talk.get()?;
        let text = talk.text(number)?;
        Some(text.iter().copied().map(char::from).collect::<String>())
    };
    match name {
        ShownText::Text(text) => Some(text.clone()),
        ShownText::Line(number) => line(*number),
    }
    .filter(|name| !name.is_empty())
}

/// What a drawing module with `kjk.view_vehicle@1` reads in this frame.
#[cfg(feature = "wasm-mods")]
pub(crate) fn shown(
    snapshot: &Snapshot,
    swap: &SceneSwap,
    seat: sim::Seat,
    (crafts, joined, rules): (&DrawnCrafts, Option<&OwnView>, &PartRules),
) -> session::view_vehicles::Shown {
    use session::view_vehicles::{Look, Pose, seat_of};
    let catalog = swap.level.vehicles();
    let who = snapshot.standing(seat).map(|body| body.id);
    let own = who.and_then(|who| seat_of(snapshot, who));
    let known = known(snapshot, catalog, own.map(|(craft, _)| craft), joined);
    let pose = |craft: &DrawnCraft| Pose {
        at: craft.at.to_array(),
        turn: craft.rot.to_array(),
        vel: craft.vel.to_array(),
    };
    let poses = crafts.0.iter().map(|(id, craft)| (*id, pose(craft)));
    let resolver = swap.resolver.clone();
    let look = Look {
        snapshot,
        level: &swap.level,
        who,
        known: &known,
        rules,
        poses: &poses.collect(),
        galaxy: (joined.and_then(|own| Some(own.place?.now(snapshot.time_ms))))
            .or_else(|| crate::space_arena::in_galaxy(&swap.level)),
        words: std::sync::Arc::new(move |name| text_of(name, resolver.as_deref())),
    };
    look.view()
}

/// The seat that the character `who` sits in.
pub(crate) fn seated(snapshot: &Snapshot, catalog: &VehicleCatalog, who: SimId) -> Option<Seated> {
    let (vehicle, body, seats, state) = snapshot.crafts.iter().find_map(|(id, state)| {
        let (body, seats) = (state.body.as_ref()?, state.seats.as_ref()?);
        seats.of(who).map(|_| (*id, body, seats, state))
    })?;
    let seat = seats.of(who)?;
    let def = catalog.vehicle(body.class)?;
    // A client that has just joined has no stats yet. The numbers of a new craft are
    // near enough until then.
    let stats = (state.stats).or_else(|| {
        let systems = state.systems.as_ref();
        catalog.stats(body, systems, Load::default(), &PartRules::default())
    });
    let steers = def.steering(seats) == Some(usize::from(seat));
    let side_keys_turn = catalog.side_keys_turn(body);
    let own = def.seats.get(usize::from(seat));
    let is_open = own.is_some_and(|seat| seat.record.open && seat.guns().next().is_none());
    let commands = own.is_some_and(|seat| seat.commands()) && catalog.flies(body);
    Some(Seated {
        vehicle,
        class: body.class,
        seat,
        steers,
        commands,
        flies_in_space: def.tuning(sim_core::Medium::Vacuum).is_some(),
        travels: commands && own.is_some_and(|seat| !seat.is_remote()),
        helm: state.helm,
        travel: state.travel,
        side_keys_turn,
        // The pilot of a ship docks with the key that puts a weapon away.
        has_free_hands: is_open && (side_keys_turn || !steers),
        rot: body.body.rot,
        turn: stats.map_or([0.0; 3], |stats| stats.turn),
        speed: Vec3::from_array(body.body.vel).length(),
        top_speed: stats.map_or(0.0, |stats| stats.top_speed),
    })
}

/// The nearest part of `crafts` that the character `who` could repair where it stands. The sim
/// has the same rule (`sim::world::craft_repairs`).
fn repair<'a>(
    snapshot: &Snapshot,
    crafts: impl Iterator<Item = (SimId, &'a CraftState)>,
    catalog: &VehicleCatalog,
    who: SimId,
    rules: &rules::VehiclesRepairRules,
) -> Option<Repair> {
    let from = Vec3::from_array(snapshot.get(who)?.player?.origin) * collision::UNIT;
    let mut nearest: Option<(f32, Repair)> = None;
    for (id, state) in crafts {
        let (Some(craft), Some(systems)) = (&state.body, &state.systems) else {
            continue;
        };
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        for part in (systems.parts.iter()).filter(|part| part.integrity < rules.field_most) {
            // An escape pod that left the ship does not come back.
            if (catalog.part(part.part)).is_some_and(|part| part.pod.is_some()) {
                continue;
            }
            let place = (vehicle.hardpoints.iter())
                .find(|hardpoint| hardpoint.id == part.hardpoint)
                .and_then(|hardpoint| hardpoint.record.repair_at);
            let Some(place) = place else { continue };
            let place = Vec3::from_array(craft.body.point(place).map(|part| part as f32));
            let away = place.distance(from);
            if away <= rules.reach_m && nearest.is_none_or(|(least, _)| away < least) {
                let found = Repair {
                    vehicle: id,
                    hardpoint: part.hardpoint,
                };
                nearest = Some((away, found));
            }
        }
    }
    nearest.map(|(_, found)| found)
}

/// How the view has to turn to look along the vehicle, in degrees to the right
/// and down.
fn turn_to_the_front(snapshot: &Snapshot, seat: sim::Seat, rot: DetQuat) -> Option<Vec2> {
    turn_to(snapshot, seat, rot.turn_f32([1.0, 0.0, 0.0]))
}

/// How the view has to turn to look along `front`, in degrees to the right and down.
pub(crate) fn turn_to(snapshot: &Snapshot, seat: sim::Seat, front: [f32; 3]) -> Option<Vec2> {
    let [pitch, yaw, _] = snapshot.body(seat)?.player?.view;
    Some(turn_from(Vec2::new(pitch, yaw), front))
}

/// The same for a view with this pitch and this yaw, in degrees.
pub(crate) fn turn_from(view: Vec2, front: [f32; 3]) -> Vec2 {
    use sim::combat::mind::turn;
    let yaw = front[1].atan2(front[0]).to_degrees();
    let down = (-front[2]).atan2(front[0].hypot(front[1])).to_degrees();
    Vec2::new(turn(view.y, yaw), turn(down, view.x))
}

/// How far the ship has turned by itself between two frames of a fast flight to a place, in
/// degrees to the right and down. The view turns along, so the player sees where the ship flies.
/// When the flight is over, the ship keeps its direction, because the player already looks there.
fn turned_on_way(had: &Seated, now: &Seated) -> Option<Vec2> {
    use sim::combat::mind::turn;
    let is_on_way = had.vehicle == now.vehicle
        && matches!(had.helm?.course, Course::Heading(_))
        && matches!(had.travel?, Travel::Cruise(cruise) if cruise.target.is_some());
    let front = |seated: &Seated| {
        let front = seated.rot.turn_f32([1.0, 0.0, 0.0]);
        let yaw = front[1].atan2(front[0]).to_degrees();
        [
            yaw,
            (-front[2]).atan2(front[0].hypot(front[1])).to_degrees(),
        ]
    };
    let ([from_yaw, from_down], [yaw, down]) = (front(had), front(now));
    let turned = Vec2::new(turn(from_yaw, yaw), turn(down, from_down));
    // A larger step is another cell with other axes, and not a turn.
    (is_on_way && turned.length() < MOST_TURN_DEG).then_some(turned)
}

/// The keys of a vehicle are taken after those of the photo mode, as soon as there is a player in
/// a scene.
pub(crate) fn add_take_keys(app: &mut App) {
    app.add_systems(
        PreUpdate,
        take_keys
            .in_set(CraftViews)
            .in_set(crate::pad::Sampled)
            .after(crate::photo_mode::take_keys)
            .run_if(resource_exists::<PresentedSnapshot>)
            .run_if(resource_exists::<OwnSeat>)
            .run_if(resource_exists::<SceneSwap>),
    );
}

/// The orders for a journey that the player in the seat `now` can choose from.
fn trips_of(now: &Seated, own: &OwnView, level: &sim::Level, time_ms: u64) -> Vec<TravelOrder> {
    if !now.travels || !now.flies_in_space {
        return Vec::new();
    }
    // A pilot whose ship cannot land can bring it back into space.
    if let Some(Travel::Descent(descent)) = &now.travel
        && descent.waits(time_ms)
    {
        return vec![TravelOrder::Stop];
    }
    match own.place {
        Some(place) => space_trips::choices(level, &place.now(time_ms), now.travel.as_ref()),
        None if own.has_flights => {
            space_trips::without_place(level, now.travel.as_ref()).unwrap_or_else(Vec::new)
        }
        None => Vec::new(),
    }
}

/// Finds the seat of the player's character, takes the keys away that do
/// nothing in it, and turns the view with the keys that turn a ground vehicle.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn take_keys(
    mut used: ResMut<VehicleUse>,
    mut actions: ResMut<Actions>,
    mut outgoing: Option<ResMut<Outgoing>>,
    (presented, own): (Res<PresentedSnapshot>, Option<Res<OwnView>>),
    (seat, swap): (Res<OwnSeat>, Res<SceneSwap>),
    (taken, scripted): (Busy, Option<Res<ScriptedPlayInput>>),
    (joystick, mouse, wheel): (
        Option<Res<Joystick>>,
        Option<Res<AccumulatedMouseMotion>>,
        Option<Res<AccumulatedMouseScroll>>,
    ),
    (crafts, book): (Option<Res<DrawnCrafts>>, Option<Res<ActiveRules>>),
    mut log: Option<ResMut<ConsoleLog>>,
    time: Res<Time>,
) {
    let snapshot = own
        .as_ref()
        .map_or(&presented.0, |own| &own.presented)
        .current();
    let catalog = swap.level.vehicles();
    let now = (snapshot.standing(seat.0)).and_then(|body| seated(snapshot, catalog, body.id));
    let place = |seated: &Option<Seated>| seated.as_ref().map(|own| (own.vehicle, own.seat));
    if place(&now) != place(&used.seated) {
        used.channels.clear();
        let seat = (now.as_ref()).and_then(|now| {
            let seats = &catalog.vehicle(now.class)?.seats;
            seats.get(usize::from(now.seat))
        });
        (used.channels).extend(
            seat.iter()
                .flat_map(|seat| seat.channels().map(str::to_string)),
        );
    }
    (used.turned, used.front) = (Vec2::ZERO, None);
    let vehicle = |seated: &Option<Seated>| seated.as_ref().map(|seated| seated.vehicle);
    if vehicle(&now) != vehicle(&used.seated) {
        (used.use_was_up, used.closer) = (false, 0.0);
        used.front = (now.as_ref()).map(|now| now.rot.turn_f32([1.0, 0.0, 0.0]));
    }
    let turned = (used.seated.zip(now)).and_then(|(had, now)| turned_on_way(&had, &now));
    used.turned += turned.unwrap_or_else(Vec2::default);
    used.seated = now;
    used.looks_around = now.is_some_and(|now| {
        let seat = catalog.vehicle(now.class).and_then(|vehicle| {
            let nth = usize::from(now.seat);
            Some(camera_of(used.asked_camera, vehicle, nth)?.looks_around())
        });
        seat.unwrap_or(false)
    });
    used.says.pass(time.delta_secs());
    used.leaves_s = (used.leaves_s - time.delta_secs()).max(0.0);
    used.uses_part_s = (used.uses_part_s - time.delta_secs()).max(0.0);
    for words in std::mem::take(&mut used.asked) {
        let around = (own.as_ref()).and_then(|own| ship_inside::around(own, &swap.level));
        let who = snapshot.standing(seat.0);
        let place = Place {
            crafts: nearby(snapshot, around.as_ref()).collect(),
            ports: (own.as_ref())
                .map_or_else(Vec::new, |own| ship_inside::at_ports(own, &swap.level)),
            catalog,
            at: who.map_or(Vec3::ZERO, |who| Vec3::from_array(who.position)),
        };
        match used.carry_out(&words, &place) {
            Ok(Some(action)) => {
                if let Some(outgoing) = &mut outgoing {
                    outgoing.0.push(action);
                }
            }
            Ok(None) => {}
            Err(says) => {
                warn!(target: "console", "{says}");
                if let Some(log) = &mut log {
                    log.push(says, true);
                }
            }
        }
    }
    (used.fires, used.docks) = ([false; 2], false);
    (used.picks, used.locks) = (false, false);
    used.gear = false;
    used.parts = 0;
    let ejected_s = std::mem::take(&mut used.eject_held_s);
    used.flight = Flight::default();
    used.repair = None;
    let trips = (now.as_ref().zip(own.as_deref()))
        .map(|(now, own)| trips_of(now, own, &swap.level, snapshot.time_ms));
    let trips = trips.unwrap_or_else(Vec::new);
    used.trips = trips.len();
    used.trip = used.trip.filter(|trip| trips.contains(trip));
    let Some(now) = now else {
        (used.by_stick, used.leans) = (false, None);
        let around = (own.as_ref()).and_then(|own| ship_inside::around(own, &swap.level));
        if let (Some(body), Some(book)) = (snapshot.standing(seat.0), book)
            && (around.is_some() || !snapshot.crafts.is_empty())
            && !busy(taken)
        {
            let crafts = nearby(snapshot, around.as_ref());
            used.repair = repair(snapshot, crafts, catalog, body.id, &book.0.vehicles.repair);
        }
        return;
    };
    let by_script = |key| {
        scripted
            .as_ref()
            .is_some_and(|scripted| scripted.holds(key))
    };
    let guns = [Key::Attack, Key::AltAttack].map(|key| actions.held(key) || by_script(key));
    let (docks, picks) = (actions.held(Key::Holster), actions.held(Key::LockOn));
    let locks = actions.held(TARGET_KEY) && !now.has_free_hands;
    let gear = actions.held(Key::Block) || by_script(Key::Block);
    let ejects = actions.held(EJECT_KEY) || by_script(EJECT_KEY);
    let picked = (SEATS.iter()).position(|key| actions.pressed(*key));
    let told = (WING_KEYS.into_iter()).find(|(key, _)| now.commands && actions.pressed(*key));
    let aims = actions.pressed(AIM_KEY);
    let ordered = (HELM_KEYS.iter())
        .position(|key| now.commands && actions.pressed(*key))
        .map(|nth| now.told(nth));
    let seats = (catalog.vehicle(now.class)).map_or(0, |vehicle| vehicle.seats.len());
    let power = (POWER_KEYS.into_iter().zip(vehicle_buttons::POWER)).enumerate();
    let power = power.filter(|(nth, _)| FIRST_POWER_KEY + nth >= seats);
    let parts = (PART_KEYS.into_iter())
        .chain(power.map(|(_, key)| key))
        .chain([(OBJECT_KEY, vehicle_buttons::USE_OBJECT)])
        .filter(|(key, _)| actions.held(*key) || by_script(*key))
        .fold(0, |all, (_, button)| all | button);
    for key in ON_FOOT {
        if now.has_free_hands && PISTOL_KEYS.contains(&key) {
            continue;
        }
        actions.set_held(key, false);
        actions.clear_pressed(key);
    }
    if busy(taken) {
        return;
    }
    (used.fires, used.docks) = (guns, docks);
    (used.picks, used.locks) = (picks, locks);
    used.gear = gear;
    if ejects {
        used.eject_held_s = ejected_s + time.delta_secs();
    }
    used.parts = parts;
    if !actions.held(Key::Use) {
        used.use_was_up = true;
    }
    if let (Some(seat), Some(outgoing)) = (picked, &mut outgoing)
        && seat < seats
        && seat != usize::from(now.seat)
    {
        outgoing.0.push(Action::EnterSeat {
            vehicle: now.vehicle,
            seat: seat as u8,
        });
    }
    if let (Some((_, order)), Some(outgoing)) = (told, &mut outgoing)
        && leads_wing(snapshot, now.vehicle)
    {
        outgoing.0.push(Action::OrderWing(order));
    }
    if let (true, Some(outgoing)) = (aims, &mut outgoing)
        // The player's own prediction has no lock and no target, so this reads what the host sent.
        && let Some(hardpoint) = next_aim(presented.0.current(), catalog, &now)
    {
        outgoing
            .0
            .push(Action::OrderCraft(CraftOrder::Aim { hardpoint }));
    }
    let [back, on, go] = TRIP_KEYS;
    if !trips.is_empty() {
        let step = i8::from(actions.pressed(on)) - i8::from(actions.pressed(back));
        if step != 0 {
            used.trip = space_trips::turned(&trips, used.trip, step);
        }
        for key in [back, on] {
            actions.set_held(key, false);
            actions.clear_pressed(key);
        }
    }
    if let (Some(trip), Some(outgoing), true) = (used.trip, &mut outgoing, actions.pressed(go)) {
        outgoing.0.push(Action::OrderTravel(trip));
        used.trip = None;
        actions.clear_pressed(go);
    }
    if let (Some(order), Some(outgoing)) = (ordered, &mut outgoing) {
        outgoing.0.push(Action::OrderHelm(order));
    }
    if used.looks_around {
        let notches = wheel.map_or(0.0, |wheel| crate::view_mods::wheel_notches(&wheel).y);
        used.closer = (used.closer + notches).clamp(CLOSER.0, CLOSER.1);
    } else {
        let side = side_turn(&now, &actions);
        actions.look.x += (side * time.delta_secs()).to_degrees();
    }
    if let Some(joystick) = joystick.filter(|_| now.steers) {
        used.flight = joystick.flight();
    }
    let moved = mouse.map_or(0.0, |mouse| mouse.delta.length()) > MOUSE_STEERS_PX
        || actions.turn != Vec2::ZERO;
    used.by_stick = now.steers
        && ((used.flight.turn.iter()).any(|part| part.abs() > STICK_STEERS)
            || used.by_stick && !moved);
    let share = 1.0 - (-VIEW_FOLLOWS_HZ * time.delta_secs()).exp();
    if used.by_stick && !used.looks_around {
        // The mouse finds the view where the nose is.
        let front = turn_to_the_front(snapshot, seat.0, now.rot).unwrap_or_else(Vec2::default);
        actions.look += front * share * 0.5;
    }
    let view = (snapshot.body(seat.0)).and_then(|body| Some(body.player?.view));
    let rot = crafts.and_then(|crafts| Some(crafts.0.get(&now.vehicle)?.rot));
    let (Some(view), Some(rot)) = (view.map(looking), rot) else {
        return;
    };
    used.leans = match (used.by_stick && !now.on_ground(), used.leans) {
        (true, leans) => Some(leans.unwrap_or(view).slerp(rot, share)),
        (false, Some(leans)) => {
            Some(leans.slerp(view, share)).filter(|leans| leans.angle_between(view) > VIEW_IS_THERE)
        }
        (false, None) => None,
    };
}

/// The view with these angles, which are pitch, yaw and roll in degrees, as a
/// turn.
fn looking(view: [f32; 3]) -> Quat {
    Quat::from_rotation_z(view[1].to_radians()) * Quat::from_rotation_y(view[0].to_radians())
}

/// Pitch, yaw and roll in degrees of a view that is turned by `turn`.
fn angles_of(turn: Quat) -> [f32; 3] {
    let (forward, up) = (turn * Vec3::X, turn * Vec3::Z);
    let pitch = -forward.z.clamp(-1.0, 1.0).asin().to_degrees();
    let yaw = forward.y.atan2(forward.x).to_degrees();
    let (_, right, level) = sim::math::angle_vectors([pitch, yaw, 0.0]);
    let roll = (up.dot(Vec3::from_array(right))).atan2(up.dot(Vec3::from_array(level)));
    [pitch, yaw, roll.to_degrees()]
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
/// foot the command stays as it is, but the use key repairs a part that is in reach.
pub(crate) fn steer(
    used: Option<&VehicleUse>,
    actions: &Actions,
    (look, offset_deg): (Look, [f32; 2]),
    mut command: Command,
) -> Command {
    if used.is_some_and(|used| used.repair.is_some()) && actions.held(Key::Use) {
        command.buttons |= buttons::USE_HELD;
    }
    let Some((used, seated)) = used.and_then(|used| Some((used, used.seated.as_ref()?))) else {
        return command;
    };
    let leaves = (actions.held(Key::Use) && used.use_was_up) || used.leaves_s > 0.0;
    let buttons = [
        (leaves, buttons::USE),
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
        holds: match seated.has_free_hands {
            true => command.holds & sim::holds::AIM,
            false => 0,
        },
        // The low bits belong to the vehicle. The others are those of mods.
        extra: command.extra & !u64::from(u16::MAX),
        ..command
    };
    // Whoever is at a launcher picks its target, also when somebody else steers.
    if used.picks {
        command.extra |= u64::from(vehicle_buttons::NEXT_TARGET);
    }
    if used.locks {
        command.extra |= u64::from(vehicle_buttons::TARGET_LOCK);
    }
    if used.eject_held_s >= EJECT_HELD_S {
        command.extra |= u64::from(vehicle_buttons::EJECT);
    }
    command.extra |= u64::from(used.parts);
    if used.uses_part_s > 0.0 {
        command.extra |= u64::from(vehicle_buttons::SPECIAL);
    }
    if !seated.steers {
        return command;
    }
    let held = |key| actions.held(key);
    let (forward, right) = crate::pad::step(actions, false, || false);
    let mut pressed = vec![(held(Key::Walk), vehicle_buttons::BOOST)];
    // An order holds while nobody moves the ship by hand. Where the player looks, and a
    // throttle that stays where it was put, do not count.
    let is_ordered = seated.helm.is_some();
    let flight = Flight {
        throttle: used.flight.throttle.filter(|_| !is_ordered),
        ..used.flight
    };
    let lever = |key: i8, lever: f32| match key {
        0 => (lever * 127.0).round() as i8,
        key => key,
    };
    command.forward = lever(forward, flight.throttle.unwrap_or(0.0));
    if seated.side_keys_turn {
        pressed.push((held(Key::Jump), vehicle_buttons::JUMP));
        pressed.push((held(Key::Crouch), vehicle_buttons::BRAKE));
    } else {
        let up = 127 * i8::from(held(Key::Jump)) - 127 * i8::from(held(Key::Crouch));
        (command.right, command.up) = (lever(right, flight.side), lever(up, flight.lift));
        pressed.push((held(Key::Stealth), vehicle_buttons::ASSIST_OFF));
        pressed.push((used.docks, vehicle_buttons::DOCK));
        pressed.push((used.gear, vehicle_buttons::LANDING_GEAR));
    }
    for (_, button) in pressed.into_iter().filter(|(on, _)| *on) {
        command.extra |= u64::from(button);
    }
    let view = look_view_angles(look, offset_deg);
    let rates = if used.by_stick {
        let is_pushed = flight.turn.iter().any(|part| part.abs() > STICK_STEERS);
        if is_ordered && !is_pushed {
            [0.0; 3]
        } else {
            stick_rates(seated, flight.turn)
        }
    } else if is_ordered {
        [0.0; 3]
    } else if used.looks_around {
        key_rates(seated, side_turn(seated, actions))
    } else {
        turn_rates(seated, view, side_turn(seated, actions))
    };
    command.vehicle_axes = VehicleAxes::new(rates);
    command
}

/// The rates of pitch, yaw and roll that a joystick asks for. A ground vehicle
/// has only a turn to the left and right. The stick itself does that when nobody
/// touches the pedals.
fn stick_rates(seated: &Seated, [pitch, yaw, roll]: [f32; 3]) -> [f32; 3] {
    if !seated.side_keys_turn {
        return [pitch, yaw, roll];
    }
    let turn = if yaw.abs() >= roll.abs() { yaw } else { -roll };
    [0.0, turn, 0.0]
}

/// The rates of pitch, yaw and roll of a vehicle that only the keys turn, from -1 to 1. They
/// turn it to the right by `side` radians per second.
fn key_rates(seated: &Seated, side: f32) -> [f32; 3] {
    let most = seated.turn[1];
    let turn = if most > 0.0 { -side / most } else { 0.0 };
    [0.0, turn.clamp(-1.0, 1.0), 0.0]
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

/// What a character in a seat plays.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Riding<'a> {
    /// The animation that the seat names. The text is empty when it names none.
    pose: &'a str,
    /// The animation of getting in or out, when it began and how long it takes, in
    /// milliseconds of the simulation.
    gets: Option<(&'a str, u64, u32)>,
}

impl Riding<'_> {
    pub fn acting(&self, bound: &crate::acting::Bound) -> sim::combat::idle::Acting {
        let gets = self.gets;
        gets.and_then(|(name, since, ms)| crate::acting::getting(bound, name, since, ms))
            .unwrap_or_else(|| crate::acting::riding(bound, self.pose))
    }
}

/// What every character plays that sits in a vehicle or gets in or out. `around` is the ship
/// around the room that is drawn (`ship_inside::around`).
pub(crate) fn poses<'a>(
    snapshot: &Snapshot,
    around: Option<&(SimId, CraftState)>,
    catalog: &'a VehicleCatalog,
) -> BTreeMap<SimId, Riding<'a>> {
    let mut poses = BTreeMap::new();
    for (_, craft) in nearby(snapshot, around) {
        let (Some(seats), Some(body)) = (&craft.seats, &craft.body) else {
            continue;
        };
        let Some(vehicle) = catalog.vehicle(body.class) else {
            continue;
        };
        let seats = vehicle.seats.iter().zip(&seats.0);
        // Who has a seat from a distance stands there as everybody else.
        for (seat, taken) in seats.filter(|(seat, _)| !seat.is_remote()) {
            let record = &seat.record;
            let (name, whole_ms) = match taken.leaving {
                Some(_) => (&record.leave, record.leave_ms),
                None => (&record.enter, record.enter_ms),
            };
            let gone_ms = u64::from(whole_ms.saturating_sub(taken.busy_ms));
            let since = snapshot.time_ms.saturating_sub(gone_ms);
            let gets = (name.as_deref())
                .filter(|_| taken.is_busy())
                .map(|name| (name, since, u32::from(whole_ms)));
            let pose = record.pose.as_deref().unwrap_or("");
            poses.extend(taken.occupant.map(|who| (who, Riding { pose, gets })));
        }
    }
    poses
}

/// Where the crafts are at the moment `ms` of `history`. The craft that the player
/// steers from the seat `seated` comes from the player's own predictions (`own`) as
/// the player's character does. So do the turrets of that seat.
pub(crate) fn drawn(
    catalog: &VehicleCatalog,
    (history, ms): (&[Arc<Snapshot>], f64),
    own: Option<&crate::cast::Own<'_>>,
    seated: Option<Seated>,
) -> BTreeMap<SimId, DrawnCraft> {
    let mut crafts = BTreeMap::new();
    if let Some((from, to, t)) = crate::cast::snapshots_at(history, ms) {
        for (id, _) in &to.crafts {
            crafts.extend(between(catalog, (from, to, t), *id).map(|craft| (*id, craft)));
        }
    }
    if let (Some(own), Some(seated)) = (own, seated)
        && let Some(at) = crate::cast::snapshots_at(own.history, own.ms)
        && let Some(mut craft) = between(catalog, at, seated.vehicle)
        && let Some(shown) = crafts.get_mut(&seated.vehicle)
    {
        let nth = usize::from(seated.seat);
        if let (Some(aim), Some(own)) = (shown.aims.get_mut(nth), craft.aims.get(nth)) {
            *aim = *own;
        }
        if seated.steers {
            let correction = Vec3::from_array(own.correction) * collision::UNIT;
            craft.exact += correction.as_dvec3();
            craft.at = craft.exact.as_vec3();
            craft.aims = std::mem::take(&mut shown.aims);
            *shown = craft;
        }
    }
    crafts
}

/// Half the width of the camera of a character on foot, in metres.
const CAMERA_M: f32 = 0.1;

/// A vehicle that reaches less far from its middle than this does not stop that camera, in metres.
/// The camera passes a bike like a chair, but it does not go into a ship.
const SMALL_M: f32 = 5.0;

/// A vehicle that is faster than this does not stop that camera either, in metres per second. The
/// camera would jump each time that a ship flies past behind it.
const STANDS_M_S: f32 = 0.5;

/// Where the camera of a character on foot stands that looks at `from` and would stand at `to`, in
/// metres, when the hull of a ship is in between. From inside of a hull the camera would see the
/// ship in place of the character.
pub(crate) fn stopped_by_hulls(
    catalog: &VehicleCatalog,
    crafts: &BTreeMap<SimId, DrawnCraft>,
    from: [f32; 3],
    to: [f32; 3],
) -> [f32; 3] {
    let still = crafts
        .values()
        .filter(|craft| craft.vel.length() < STANDS_M_S);
    let (start, end) = (Vec3::from_array(from), Vec3::from_array(to));
    let long = start.distance(end) + CAMERA_M;
    let first = still
        .filter_map(|craft| {
            let vehicle = catalog.vehicle(craft.class)?;
            if vehicle.reach < SMALL_M || craft.at.distance(start) > vehicle.reach + long {
                return None;
            }
            let seen = |at: [f32; 3]| {
                let way = Vec3::from_array(at) - craft.at;
                (craft.rot.inverse() * way).to_array()
            };
            let from = seen(from);
            // A camera that was stopped before starts right at the hull, and must not go in from
            // there.
            if vehicle.holds(from, CAMERA_M / 2.0) {
                return None;
            }
            Some(vehicle.met(from, seen(to), CAMERA_M)?.fraction)
        })
        .fold(1.0, f32::min);
    if first < 1.0 {
        start.lerp(end, first).to_array()
    } else {
        to
    }
}

/// The craft `id` between two snapshots. A craft that is new in the second one
/// stands where that one has it.
pub(crate) fn between(
    catalog: &VehicleCatalog,
    (from, to, t): (&Snapshot, &Snapshot, f32),
    id: SimId,
) -> Option<DrawnCraft> {
    let body = |snapshot| craft_of(snapshot, id).and_then(|state| state.body);
    let end: CraftBody = body(to)?;
    let aims = (catalog.vehicle(end.class))
        .filter(|vehicle| (0..vehicle.seats.len()).any(|nth| vehicle.turns(nth)))
        .map(|_| aims_between((from, to, t), id));
    let start = body(from).unwrap_or(end).body;
    let end_body = end.body;
    let quat = |rot: DetQuat| Quat::from_array(rot.unit().map(|part| part as f32)).normalize();
    let point = |at: [f64; 3]| DVec3::from_array(at);
    let at = point(start.pos.metres()).lerp(point(end_body.pos.metres()), f64::from(t));
    Some(DrawnCraft {
        class: end.class,
        at: at.as_vec3(),
        exact: at,
        rot: quat(start.rot).slerp(quat(end_body.rot), t),
        vel: Vec3::from_array(start.vel).lerp(Vec3::from_array(end_body.vel), t),
        moving: Moving {
            along: along_between(catalog, (&body(from).unwrap_or(end), &end, t)),
            ..catalog.moving(&end)
        },
        aims: aims.unwrap_or_else(Vec::new),
    })
}

/// How far along its path a vehicle is between two snapshots, in metres. There is none for a
/// vehicle that follows no path.
fn along_between(
    catalog: &VehicleCatalog,
    (from, to, t): (&CraftBody, &CraftBody, f32),
) -> Option<f64> {
    let end = catalog.moving(to).along?;
    let long = catalog.path(catalog.vehicle(to.class)?)?.long();
    let way = catalog.moving(from).along.map_or(0.0, |start| end - start);
    // Between the end and the start of a closed path the way is the short one.
    let way = if way.abs() > long * 0.5 {
        way - long * way.signum()
    } else {
        way
    };
    Some(end - way * f64::from(1.0 - t))
}

/// Where the turrets of each seat of the craft `id` point between two snapshots.
fn aims_between((from, to, t): (&Snapshot, &Snapshot, f32), id: SimId) -> Vec<Vec3> {
    let seats = |snapshot| craft_of(snapshot, id).and_then(|state| state.seats.as_ref());
    let Some(end) = seats(to) else {
        return Vec::new();
    };
    let start = seats(from).unwrap_or(end);
    (end.0.iter().enumerate())
        .map(|(nth, seat)| {
            let end = Vec3::from_array(aimed(seat.aim));
            let start = (start.0.get(nth)).map_or(end, |seat| Vec3::from_array(aimed(seat.aim)));
            start.lerp(end, t).try_normalize().unwrap_or(end)
        })
        .collect()
}

/// How the camera of a seat stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chase {
    /// What the camera looks at, in metres of the area.
    pub pivot: [f32; 3],
    /// Where the camera stands when no wall is in the way.
    pub at: [f32; 3],
    /// `pivot` with all its digits, and the way from it to `at`.
    exact: (DVec3, Vec3),
    /// Pitch, yaw and roll in degrees.
    pub angles: [f32; 3],
    /// The field of view in degrees from the top of the screen to its bottom.
    pub fov: f32,
    /// Whether the camera is inside of the vehicle, at the eyes of the character in the seat.
    pub is_inside: bool,
}

/// How far behind a vehicle the camera stands, for a vehicle without any
/// length and for each metre of half its length.
const BEHIND_M: [f32; 2] = [2.5, 2.0];

/// How far over the top of the hull the camera looks, for a vehicle without any
/// length and for each metre of half its length. The hull must not hide what the
/// guns point at.
const OVER_M: [f32; 2] = [0.3, 0.15];

/// How much closer and lower the camera of the kind `chase_low` is.
const LOW: f32 = 0.7;

/// How many times further away than `chase` the camera of the kind `orbit` is.
const ORBIT_FAR: f32 = 1.6;

/// How much further away it is after a notch of the mouse wheel, and how many notches it goes
/// away and comes closer at most.
const NOTCH: f32 = 0.88;
const CLOSER: (f32, f32) = (-6.0, 8.0);

/// How far behind a turret the camera stands, and how far over it the camera looks,
/// for a turret without any size and for each metre of half its size.
const BEHIND_TURRET_M: [f32; 2] = [3.0, 3.5];
const OVER_TURRET_M: [f32; 2] = [0.8, 1.2];

/// Where the eyes of somebody in a seat are, seen from the place of the seat: this
/// far ahead and up.
const EYES_M: [f32; 2] = [0.25, 0.75];

/// How much wider the view gets at the vehicle's top speed.
const FAST_FOV: f32 = 0.18;

/// Where the eyes of somebody in `seat` are, seen from the middle of the vehicle.
pub(crate) fn eyes_in(seat: &SeatRecord) -> Vec3 {
    let [ahead, up] = EYES_M;
    let own = Vec3::from_array(seat.at) + Vec3::new(ahead, 0.0, up);
    seat.camera_at.map_or(own, Vec3::from_array)
}

impl Chase {
    /// Where the camera stands, with all its digits. `from` is where the walls
    /// let it stand.
    pub(crate) fn stands(&self, from: [f32; 3]) -> DVec3 {
        let (pivot, way) = self.exact;
        let [pivot_m, free, stopped] = [self.pivot, self.at, from].map(Vec3::from_array);
        let whole = free.distance(pivot_m);
        let share = if whole > 0.0 {
            (stopped.distance(pivot_m) / whole).min(1.0)
        } else {
            0.0
        };
        pivot + (way * share).as_dvec3()
    }

    /// The camera behind `craft`. `view` has where the player looks, in degrees,
    /// and `fov` is the field of view on foot.
    pub(crate) fn behind(
        vehicle: &VehicleDef,
        top_speed: f32,
        craft: &DrawnCraft,
        (view, leans, share): ([f32; 3], Option<Quat>, f32),
        fov: f32,
    ) -> Self {
        let (low, high) = vehicle.bounds;
        let half = ((high[0] - low[0]) / 2.0).max((high[1] - low[1]) / 2.0);
        let angles = leans.map_or([view[0], view[1], 0.0], angles_of);
        let (forward, _, _) = sim::math::angle_vectors(angles);
        let top = leans.map_or(Vec3::Z, |leans| leans * Vec3::Z);
        let over = top * (high[2] + (OVER_M[0] + OVER_M[1] * half) * share);
        let away = (BEHIND_M[0] + BEHIND_M[1] * half) * share;
        let fast = if top_speed > 0.0 {
            (craft.vel.length() / top_speed).min(1.5)
        } else {
            0.0
        };
        Self::from_pivot(
            craft,
            (over, Vec3::from_array(forward) * -away),
            angles,
            (fov * (1.0 + FAST_FOV * fast)).min(120.0),
        )
    }

    /// The camera that looks at the place `over` of a craft, which counts from its
    /// middle along the axes of the area. `way` leads from there to the camera.
    /// `angles` are the pitch, the yaw and the roll in degrees, and `fov` is the field of view
    /// in degrees from the top of the screen to its bottom.
    pub fn from_pivot(
        craft: &DrawnCraft,
        (over, way): (Vec3, Vec3),
        angles: [f32; 3],
        fov: f32,
    ) -> Self {
        let pivot = craft.at + over;
        Self {
            pivot: pivot.to_array(),
            at: (pivot + way).to_array(),
            exact: (craft.exact + over.as_dvec3(), way),
            angles,
            fov,
            is_inside: false,
        }
    }

    /// The camera that a mod asked for, mixed with the camera `self` by the share that the mod
    /// named. `reach_m` is how far the hull reaches from the middle. The camera may be a few times
    /// as far away.
    fn with_mods(self, camera: &CraftCamera, craft: &DrawnCraft, reach_m: f32) -> Self {
        let axes = match camera.axes {
            camera_axes::CRAFT => craft.rot,
            camera_axes::LEVEL => {
                let front = craft.rot * Vec3::X;
                Quat::from_rotation_z(front.y.atan2(front.x))
            }
            _ => Quat::IDENTITY,
        };
        let most = CRAFT_CAMERA_M.max(CRAFT_CAMERA_REACHES * reach_m);
        let at = Vec3::from_array(camera.at).clamp_length_max(most);
        let look = Vec3::from_array(camera.look);
        let Some(forward) = (look - at).try_normalize() else {
            return self;
        };
        // Straight up and down there is no level, so the top of the picture points ahead.
        let left = (Vec3::Z.cross(forward).try_normalize()).unwrap_or(Vec3::Y);
        let turn = Quat::from_mat3(&Mat3::from_cols(forward, left, forward.cross(left)));
        let turn = axes * turn * Quat::from_rotation_x(camera.roll.to_radians());
        let share = camera.blend.clamp(0.0, 1.0);
        let own = {
            let (forward, right, up) = sim::math::angle_vectors(self.angles);
            let [forward, right, up] = [forward, right, up].map(Vec3::from_array);
            Quat::from_mat3(&Mat3::from_cols(forward, -right, up))
        };
        let over = Vec3::from_array(self.pivot) - craft.at;
        let fov = if camera.fov > 0.0 {
            camera.fov
        } else {
            self.fov
        };
        Self::from_pivot(
            craft,
            (over * (1.0 - share), self.exact.1.lerp(axes * at, share)),
            angles_of(own.slerp(turn, share)),
            self.fov + (fov - self.fov) * share,
        )
    }

    /// The camera behind the turret `turret` of `craft`. The player looks along
    /// `view`. The camera never goes into the hull: when the player looks away from
    /// it, the camera slides along the hull.
    fn at_turret(turret: &HardpointDef, craft: &DrawnCraft, view: [f32; 3], fov: f32) -> Self {
        let record = &turret.record;
        let [long, _, high] = record.half.unwrap_or([0.5; 3]);
        let out = craft.rot * Vec3::from_array(turret.outward());
        let over = craft.rot * Vec3::from_array(record.at)
            + out * (OVER_TURRET_M[0] + OVER_TURRET_M[1] * high);
        let angles = [view[0], view[1], 0.0];
        let (forward, _, _) = sim::math::angle_vectors(angles);
        let way = Vec3::from_array(forward) * -(BEHIND_TURRET_M[0] + BEHIND_TURRET_M[1] * long);
        let way = way + out * (-way.dot(out)).max(0.0);
        Self::from_pivot(craft, (over, way), angles, fov)
    }

    /// The view of somebody who sits in the seat `seat` of `craft` and looks along
    /// `view`. The top of the picture is on the side where the top of the craft is.
    fn from_seat(
        seat: &SeatRecord,
        craft: &DrawnCraft,
        (view, leans): ([f32; 3], Option<Quat>),
        fov: f32,
    ) -> Self {
        let eyes = eyes_in(seat);
        let turn = leans.unwrap_or_else(|| {
            let forward = looking(view) * Vec3::X;
            let left = (craft.rot * Vec3::Z).cross(forward).try_normalize();
            left.map_or(looking(view), |left| {
                Quat::from_mat3(&Mat3::from_cols(forward, left, forward.cross(left)))
            })
        });
        Self {
            is_inside: true,
            ..Self::from_pivot(craft, (craft.rot * eyes, Vec3::ZERO), angles_of(turn), fov)
        }
    }

    /// The camera that looks at the middle of `craft` along `view`, `far` times as far away as
    /// the one behind it.
    fn around(
        vehicle: &VehicleDef,
        craft: &DrawnCraft,
        (view, far): ([f32; 3], f32),
        fov: f32,
    ) -> Self {
        let (low, high) = vehicle.bounds;
        let [low, high] = [low, high].map(Vec3::from_array);
        let half = ((high - low) / 2.0).max_element();
        let angles = [view[0], view[1], 0.0];
        let way = looking(angles) * Vec3::NEG_X * (BEHIND_M[0] + BEHIND_M[1] * half) * far;
        let middle = craft.rot * ((low + high) / 2.0);
        Self::from_pivot(craft, (middle, way), angles, fov)
    }

    /// The camera that follows `craft` along `path` and looks ahead along it. It stays on the
    /// path when the vehicle goes to the side. Without a path it stands behind the craft, and the
    /// craft does not lean in the picture.
    fn on_rail(vehicle: &VehicleDef, craft: &DrawnCraft, path: Option<&PathDef>, fov: f32) -> Self {
        let (low, high) = vehicle.bounds;
        let half = ((high[0] - low[0]) / 2.0).max((high[1] - low[1]) / 2.0);
        let over = Vec3::Z * (high[2] + OVER_M[0] + OVER_M[1] * half);
        let away = BEHIND_M[0] + BEHIND_M[1] * half;
        let [from, to]: [Vec3; 2] = match path.zip(craft.moving.along) {
            Some((path, along)) => {
                // Before the start and after the end of an open path the camera goes straight on.
                let rails = craft.moving.rails;
                let place = |far: f64| {
                    let on = path.seen_from(rails, far);
                    let past = if path.closed {
                        0.0
                    } else {
                        far - far.clamp(0.0, path.long())
                    };
                    Vec3::from_array(on.at) + Vec3::from_array(on.ahead) * past as f32
                };
                // The vehicle can be higher than its path.
                let up = Vec3::Z * (craft.at.z - place(along).z);
                let away = f64::from(away);
                [along - away, along + away].map(|far| place(far) + up - craft.at + over)
            }
            None => [-1.0, 1.0].map(|side| craft.rot * Vec3::X * away * side + over),
        };
        let ahead = (to - from).try_normalize().unwrap_or(Vec3::X);
        let angles = [
            (-ahead.z).clamp(-1.0, 1.0).asin().to_degrees(),
            ahead.y.atan2(ahead.x).to_degrees(),
            0.0,
        ];
        Self::from_pivot(craft, (over, from - over), angles, fov)
    }
}

/// The camera of the seat `nth` of `vehicle`, or the one that the console asked for. A seat that
/// turns turrets has a camera behind the first one of them.
fn camera_of(asked: Option<AskedCamera>, vehicle: &VehicleDef, nth: usize) -> Option<SeatCamera> {
    let own = vehicle.seats.get(nth)?.record.camera;
    let usual = match vehicle.turret_of(nth) {
        Some(_) => SeatCamera::Turret,
        None => SeatCamera::Chase,
    };
    Some((asked.map(|asked| asked.kind).or(own)).unwrap_or(usual))
}

/// Where a player in a seat looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeatLook {
    /// The pitch, the yaw and the roll of the free look, in degrees.
    pub view: [f32; 3],
    /// The field of view on foot, in degrees from the top of the screen to its bottom.
    pub fov: f32,
    /// Whether the player's camera is in first person.
    pub is_first: bool,
}

/// Finds the camera of a player who sits in a vehicle. The game asks it in each frame. It is
/// [`seat_camera`], and a project can put a function of its own here. Without this resource the
/// player keeps the camera that a character on foot has.
#[derive(Resource, Clone, Copy)]
pub struct VehicleCamera(pub CameraOf);

/// Finds the camera for the seat of the player in this craft.
pub type CameraOf = fn(&VehicleUse, &DrawnCraft, &sim::Level, SeatLook) -> Option<Chase>;

/// The cameras of kjk for the seats of vehicles.
pub struct VehicleCameraPlugin;

impl Plugin for VehicleCameraPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(VehicleCamera(seat_camera));
    }
}

/// The camera of the player who sits in a vehicle, or none on foot. What mods ask for is added
/// to the camera that `camera` finds.
pub(crate) fn chase(
    camera: Option<&VehicleCamera>,
    used: Option<&VehicleUse>,
    crafts: &BTreeMap<SimId, DrawnCraft>,
    level: &sim::Level,
    look: SeatLook,
) -> Option<Chase> {
    let used = used?;
    let craft = crafts.get(&used.seated.as_ref()?.vehicle)?;
    let own = (camera?.0)(used, craft, level, look)?;
    Some(match &used.mod_camera {
        Some(camera) => {
            let vehicle = level.vehicles().vehicle(craft.class)?;
            own.with_mods(camera, craft, vehicle.reach)
        }
        None => own,
    })
}

/// The camera that the record of the seat asks for.
pub fn seat_camera(
    used: &VehicleUse,
    craft: &DrawnCraft,
    level: &sim::Level,
    look: SeatLook,
) -> Option<Chase> {
    let vehicle = level.vehicles().vehicle(craft.class)?;
    let path = level.vehicles().path(vehicle);
    let SeatLook {
        view,
        fov,
        is_first: first,
    } = look;
    let seated = used.seated.as_ref()?;
    let nth = usize::from(seated.seat);
    let seat = &vehicle.seats.get(nth)?.record;
    let kind = camera_of(used.asked_camera, vehicle, nth)?;
    let share = match (kind, vehicle.turret_of(nth)) {
        (SeatCamera::Orbit, _) => {
            let asked = used.asked_camera;
            let view = (asked.and_then(|asked| asked.side)).map_or(view, |[left, up]| {
                let nose = craft.rot * Vec3::X;
                let yaw = nose.y.atan2(nose.x).to_degrees();
                [up, yaw + left + 180.0, 0.0]
            });
            let far = ORBIT_FAR * NOTCH.powf(used.closer) * asked.map_or(1.0, |asked| asked.far);
            return Some(Chase::around(vehicle, craft, (view, far), fov));
        }
        (SeatCamera::Rail, _) => return Some(Chase::on_rail(vehicle, craft, path, fov)),
        (SeatCamera::Cockpit, _) => {
            return Some(Chase::from_seat(seat, craft, (view, used.leans), fov));
        }
        _ if first || (used.looks_out && used.asked_camera.is_none()) => {
            return Some(Chase::from_seat(seat, craft, (view, used.leans), fov));
        }
        (SeatCamera::Turret, Some(turret)) => {
            return Some(Chase::at_turret(turret, craft, view, fov));
        }
        (SeatCamera::ChaseLow, _) => LOW,
        (SeatCamera::Turret | SeatCamera::Chase, _) => 1.0,
    };
    let view = (view, used.leans, share);
    Some(Chase::behind(vehicle, seated.top_speed, craft, view, fov))
}

#[cfg(feature = "probes")]
#[path = "vehicle_use_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
