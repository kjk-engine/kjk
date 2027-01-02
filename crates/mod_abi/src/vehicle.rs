//! The capability `kjk.vehicle@1`.
//!
//! With it a mod moves vehicles in its own way and changes what hits do to them.
//!
//! `kjk_handling` is the hook of the mod's handling models. A model is declared in `mod.toml`
//! under `[vehicle.handling.<name>]`, and the record of a handling names it as
//! `<mod id>:<name>`. The host calls the hook once for each vehicle with such a handling and for
//! each tick. A player's own computer calls it as well and gets the same bits. The hook has no
//! access to stored values, events or random numbers for this reason. It gives accelerations.
//! The host adds the gravity, moves the vehicle and stops it at walls.
//!
//! `kjk_on_craft_damage` runs only on the host. It is called for hits on vehicles that have a
//! component of the mod.
//!
//! `kjk_part_tick` runs only on the host too. It is called for the parts whose records name a part
//! hook of the mod (`[vehicle.parts.<name>]`), some times in a second and whenever the effect of
//! such a part begins or ends.
//!
//! The functions that think for AI pilots, AI gunners and missiles are in [`crate::pilots`].
//!
//! The functions in [`vehicle`] read the vehicles and change them. They work in the hooks that can
//! read the campaign: in events, in systems, in services, in `kjk_part_tick` and in
//! `kjk_pilot_plan`. A change happens at the end of the tick. When it is not possible then, the mod
//! hears `change.refused`. The first actor of that event is the vehicle, and its payload has
//! `vehicle` as `change`, what the mod asked for as `request` and the reason as `reason`.
//!
//! All directions and places are in metres along the axes of the vehicle. The first axis points
//! forward, the second one to the left and the third one up.

/// The capability that lets a mod work on vehicles.
pub const VEHICLE_CAPABILITY: &str = "kjk.vehicle@1";
/// The module that the functions of `kjk.vehicle@1` are imported from.
pub const VEHICLE_MODULE: &str = "kjk_vehicle_v1";

/// The hook that moves the vehicles with a handling model of the mod.
pub const EXPORT_HANDLING: &str = "kjk_handling";
/// The hook that changes what a hit does to a vehicle.
pub const EXPORT_CRAFT_DAMAGE: &str = "kjk_on_craft_damage";

/// The hook that does the work of the mod's parts.
pub const EXPORT_PART_TICK: &str = "kjk_part_tick";

/// `cast(from, to, radius, out) -> 1 if something is in the way`
pub const IMPORT_CAST: &str = "cast";
/// `list_crafts(after, out, cap) -> how many numbers were written`
pub const IMPORT_LIST_CRAFTS: &str = "list_crafts";
/// `read_craft(craft, out) -> 0`
pub const IMPORT_READ_CRAFT: &str = "read_craft";
/// `read_craft_cargo(craft) -> kilograms`
pub const IMPORT_READ_CRAFT_CARGO: &str = "read_craft_cargo";
/// `read_craft_parts(craft, first, out, cap) -> how many parts were written`
pub const IMPORT_READ_CRAFT_PARTS: &str = "read_craft_parts";
/// `read_craft_seats(craft, first, out, cap) -> how many seats were written`
pub const IMPORT_READ_CRAFT_SEATS: &str = "read_craft_seats";
/// `read_craft_contacts(craft, first, out, cap) -> how many contacts were written`
pub const IMPORT_READ_CRAFT_CONTACTS: &str = "read_craft_contacts";
/// `change_craft_stat(craft, key, stat, thousandths, for_ms) -> 0`
pub const IMPORT_CHANGE_CRAFT_STAT: &str = "change_craft_stat";
/// `change_craft_hull(craft, points) -> 0`
pub const IMPORT_CHANGE_CRAFT_HULL: &str = "change_craft_hull";
/// `set_craft_part(craft, hardpoint: i64, integrity) -> 0`
pub const IMPORT_SET_CRAFT_PART: &str = "set_craft_part";
/// `switch_craft_part(craft, hardpoint: i64, is_on) -> 0`
pub const IMPORT_SWITCH_CRAFT_PART: &str = "switch_craft_part";
/// `refit_craft_part(craft, hardpoint: i64, part: i64) -> 0`
pub const IMPORT_REFIT_CRAFT_PART: &str = "refit_craft_part";
/// `set_craft_pilot(craft, pilot: i64, faction) -> 0`
pub const IMPORT_SET_CRAFT_PILOT: &str = "set_craft_pilot";
/// `order_craft(craft, order, target, x: f32, y: f32, z: f32) -> 0`
pub const IMPORT_ORDER_CRAFT: &str = "order_craft";
/// `create_craft(new) -> 0`
pub const IMPORT_CREATE_CRAFT: &str = "create_craft";
/// `remove_craft(craft) -> 0`
pub const IMPORT_REMOVE_CRAFT: &str = "remove_craft";
/// `seat_character(who, craft, seat: i64) -> 0`
pub const IMPORT_SEAT_CHARACTER: &str = "seat_character";
/// `unseat_character(who) -> 0`
pub const IMPORT_UNSEAT_CHARACTER: &str = "unseat_character";
/// `set_crew_skill(craft, seat: i64, skill) -> 0`
pub const IMPORT_SET_CREW_SKILL: &str = "set_crew_skill";
/// `set_craft_gunner(craft, seat: i64, gunner: i64) -> 0`
pub const IMPORT_SET_CRAFT_GUNNER: &str = "set_craft_gunner";
/// `lock_craft_seat(craft, seat: i64, is_locked) -> 0`
pub const IMPORT_LOCK_CRAFT_SEAT: &str = "lock_craft_seat";
/// `set_craft_cargo(craft, kilograms) -> 0`
pub const IMPORT_SET_CRAFT_CARGO: &str = "set_craft_cargo";
/// `dock_craft(craft) -> 0`
pub const IMPORT_DOCK_CRAFT: &str = "dock_craft";
/// `undock_craft(craft) -> 0`
pub const IMPORT_UNDOCK_CRAFT: &str = "undock_craft";

/// The fuel of one call of `kjk_handling`.
pub const HANDLING_FUEL: u64 = 50_000;
/// The fuel of one call of `kjk_on_craft_damage`.
pub const CRAFT_DAMAGE_FUEL: u64 = 250_000;
/// The fuel of one call of `kjk_part_tick`.
pub const PART_FUEL: u64 = 250_000;
/// The fuel of `cast`.
pub const FUEL_CAST: u64 = 1_000;
/// The fuel of `read`, which works out the facts of a vehicle.
pub const FUEL_CRAFT: u64 = 2_400;
/// The fuel of `contacts` for each contact, because the host has to find out who is an enemy and
/// how strong it is.
pub const FUEL_CONTACT: u64 = 300;

/// The most handling models of one mod.
pub const MOST_HANDLING_MODELS: usize = 8;
/// The most numbers of one handling model.
pub const MOST_HANDLING_KEYS: usize = 64;
/// The bytes that a handling model keeps for each vehicle from one tick to the next.
pub const HANDLING_STATE_BYTES: usize = 64;
/// The most part hooks of one mod.
pub const MOST_PART_HOOKS: usize = 32;
/// The most parts of one call of `kjk_part_tick`.
pub const MOST_PARTS_OF_CALL: usize = 32;
/// The shortest and the longest time between two turns of a part, in milliseconds
/// (`[vehicle.parts.<name>].every_ms`), and the time that a hook gets which names none.
pub const PART_MS: [u32; 2] = [8, 60_000];
pub const PART_MS_DEFAULT: u32 = 200;

/// By how many thousandths one effect of a mod can lower and raise a number of a vehicle.
pub const STAT_CHANGE: [i32; 2] = [-1_000, 9_000];
/// The longest time that such an effect lasts, in milliseconds. It is an hour. A mod that wants it
/// for longer asks for it again.
pub const MOST_STAT_MS: u32 = 60 * 60 * 1_000;
/// How many vehicles one mod can create in a tick.
pub const MOST_NEW_CRAFTS: usize = 8;
/// How far from the vehicle or the character that it names a new vehicle can be, in metres. It
/// holds for each of the three axes.
pub const MOST_NEW_CRAFT_M: f32 = 20_000.0;
/// The number of the faction of a vehicle that fights for the players' party.
pub const FACTION_PARTY: u32 = crate::NO_ID;

/// What an AI pilot does because a mod told it to (`order_craft`).
pub mod order {
    /// It attacks the enemies that it finds.
    pub const FREE: u32 = 0;
    /// It joins the squad of the vehicle `target`, keeps its place there and attacks nobody. Without
    /// a target it stays in its squad.
    pub const FOLLOW: u32 = 1;
    /// It attacks the vehicle `target` and nobody else.
    pub const ATTACK: u32 = 2;
    /// It goes to a place, stays there and attacks nobody.
    pub const HOLD: u32 = 3;
    /// It goes to a place, and it attacks the enemies that it finds on its way.
    pub const GO: u32 = 4;
    /// It goes to a place after the places that it was sent to before. With [`HOLD`] as the first
    /// order it attacks nobody on the whole way, and with [`GO`] it attacks the enemies that it
    /// finds.
    pub const THEN: u32 = 5;
    /// The same words for scripts, each at the place of its number.
    pub const NAMES: [&str; 6] = ["free", "follow", "attack", "hold", "go", "then"];
}

/// A vehicle that a mod creates (`create_craft`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NewCraft {
    /// The record of the vehicle or of a loadout, as `crate::campaign::name_number` of its name.
    /// Only vehicles with a record can be created. For objects in space there is
    /// `crate::space::NewObject`.
    pub vehicle: u64,
    /// The record of its AI pilot, or 0 when nobody is in it.
    pub pilot: u64,
    /// The vehicle or the character near which it appears.
    pub near: u32,
    /// A number of the mod's own. The event `vehicle.created` and a refusal repeat it.
    pub key: u32,
    /// The faction of its pilot, as a row of `repute.2da`, or [`FACTION_PARTY`].
    pub faction: u32,
    /// How far it is turned to the left from the direction of `near`, in degrees.
    pub turn_deg: f32,
    /// Where it appears, in metres from `near` and along its axes: forward, to the left and up. On
    /// a planet it stands on the ground there. Near a character on foot it does so in space too.
    pub at: [f32; 3],
    pub reserved: u32,
}

/// The most effects of mods on one vehicle.
pub const MOST_STAT_EFFECTS: usize = 64;
/// How many of them each mod can have, whatever the other mods do.
pub const STAT_EFFECTS_OF_MOD: usize = 8;

/// A handling model gets the numbers of these keys back as what the vehicle can do now, after its
/// parts, its crew and its damage ([`HandlingCtx::thrust`], [`HandlingCtx::turn`],
/// [`HandlingCtx::top_speed`] and [`HandlingCtx::boost_speed`]). A model without one of them has
/// 0 there. Speeds are in metres per second, accelerations in metres per second squared, and
/// turns in degrees per second.
pub mod stat_keys {
    pub const TOP_SPEED: &str = "top_speed_m_s";
    pub const BOOST_SPEED: &str = "boost_speed_m_s";
    /// Forward, back, to the left, to the right, up and down.
    pub const THRUST: [&str; 6] = [
        "accel_m_s2",
        "brake_m_s2",
        "left_accel_m_s2",
        "right_accel_m_s2",
        "up_accel_m_s2",
        "down_accel_m_s2",
    ];
    /// Pitch, yaw and roll.
    pub const TURN: [&str; 3] = ["pitch_deg_s", "yaw_deg_s", "roll_deg_s"];
    /// How high the middle of a vehicle that rests on level ground is above it, in metres.
    pub const REST_HEIGHT: &str = "hover_height_m";
}

/// The numbers of a vehicle that `change_craft_stat` changes, each with the name that scripts
/// use.
pub mod stat {
    pub const MASS: u32 = 0;
    /// How fast the vehicle speeds up forward.
    pub const ACCEL: u32 = 1;
    pub const BRAKE: u32 = 2;
    pub const LEFT_ACCEL: u32 = 3;
    pub const RIGHT_ACCEL: u32 = 4;
    pub const UP_ACCEL: u32 = 5;
    pub const DOWN_ACCEL: u32 = 6;
    /// How fast it turns.
    pub const PITCH: u32 = 7;
    pub const YAW: u32 = 8;
    pub const ROLL: u32 = 9;
    pub const TOP_SPEED: u32 = 10;
    pub const BOOST_SPEED: u32 = 11;
    /// The most points of each shield.
    pub const SHIELD: u32 = 12;
    /// How fast the shields get their points back.
    pub const SHIELD_RECHARGE: u32 = 13;
    /// How far the vehicle's own sensors reach.
    pub const SENSORS: u32 = 14;
    /// How far others find the vehicle.
    pub const SIGNATURE: u32 = 15;
    /// How long the jump drive charges.
    pub const JUMP_TIME: u32 = 16;
    /// All six ways to speed up at once.
    pub const THRUST: u32 = 17;
    /// All three ways to turn at once.
    pub const TURN: u32 = 18;
    /// How far the shots of the guns stray.
    pub const SPREAD: u32 = 19;

    /// The names, each at the place of its number.
    pub const NAMES: [&str; 20] = [
        "mass",
        "accel",
        "brake",
        "left_accel",
        "right_accel",
        "up_accel",
        "down_accel",
        "pitch",
        "yaw",
        "roll",
        "top_speed",
        "boost_speed",
        "shield",
        "shield_recharge",
        "sensors",
        "signature",
        "jump_time",
        "thrust",
        "turn",
        "spread",
    ];
}

/// The bits of [`PartRow::state`] and [`PartFacts::state`].
pub mod part_state {
    /// The part works: it is switched on, it is not destroyed or too hot, and it has power.
    pub const WORKS: u32 = 1 << 0;
    /// The effect that its key starts lasts now.
    pub const ACTIVE: u32 = 1 << 1;
    /// This effect began in this tick. Only `kjk_part_tick` sees it.
    pub const BEGAN: u32 = 1 << 2;
    /// This effect ended in this tick. Only `kjk_part_tick` sees it.
    pub const ENDED: u32 = 1 << 3;
    pub const ON: u32 = 1 << 4;
    pub const TOO_HOT: u32 = 1 << 5;
}

/// The bits of [`CraftFacts::state`].
pub mod craft_state {
    /// The vehicle is out of action.
    pub const OUT: u32 = 1 << 0;
    /// It is on the side of the players.
    pub const PARTY: u32 = 1 << 1;
    /// Somebody steers it: a character or an AI pilot.
    pub const STEERED: u32 = 1 << 2;
    /// It stands on the ground.
    pub const GROUNDED: u32 = 1 << 3;
    /// Another vehicle or a station holds it.
    pub const DOCKED: u32 = 1 << 4;
    /// It is on a fast flight or in a jump, or it charges its drive for one.
    pub const TRAVELS: u32 = 1 << 5;
    /// It is in open space.
    pub const IN_SPACE: u32 = 1 << 6;
    /// It is an object in space that nobody flies, such as a cargo capsule or a mine.
    pub const OBJECT: u32 = 1 << 7;
}

/// The bits of [`SeatFacts::state`].
pub mod seat_state {
    /// Who sits here steers the vehicle.
    pub const STEERS: u32 = 1 << 0;
    /// A player plays the character who sits here.
    pub const PLAYER: u32 = 1 << 1;
    /// A crew member without a body fires the guns of this seat or repairs from it while nobody
    /// sits here.
    pub const CREW: u32 = 1 << 2;
    /// Nobody can enter. Whoever sits here stays.
    pub const LOCKED: u32 = 1 << 3;
}

/// The values of [`ContactFacts::level`].
pub mod contact_level {
    /// The sensors know that something is there.
    pub const DETECTED: u32 = 1;
    /// They know what it is.
    pub const IDENTIFIED: u32 = 2;
    /// They know what is in it.
    pub const SCANNED: u32 = 3;
}

/// The values of [`HandlingCtx::medium`].
pub mod medium {
    pub const AIR: u32 = 0;
    pub const VACUUM: u32 = 1;
    pub const WATER: u32 = 2;
}

/// The bits of [`HandlingCtx::buttons`].
pub mod vehicle_buttons {
    pub const BOOST: u32 = 1 << 0;
    pub const BRAKE: u32 = 1 << 1;
    /// The pilot wants to fly without the flight assist.
    pub const ASSIST_OFF: u32 = 1 << 2;
    pub const LANDING_GEAR: u32 = 1 << 6;
    pub const SPECIAL: u32 = 1 << 7;
    pub const JUMP: u32 = 1 << 12;
}

/// The head of the input of `kjk_handling`. The numbers of the handling record follow it, in the
/// order of their keys in `mod.toml`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandlingCtx {
    /// Which model of the mod it is, as `crate::interop::method` of its name in `mod.toml`.
    pub model: u32,
    /// The length of the tick in milliseconds.
    pub msec: u32,
    /// One of [`medium`].
    pub medium: u32,
    /// Bits of [`vehicle_buttons`]. Others can be set as well.
    pub buttons: u32,
    /// What the pilot wants forward, to the right and up, from -1 to 1.
    pub translate: [f32; 3],
    /// The throttle lever, from 0 to 1.
    pub throttle: f32,
    /// How fast the pilot wants to turn, as pitch, yaw and roll from -1 to 1. The nose goes up, to
    /// the left and over the right wing when they are positive.
    pub rotate: [f32; 3],
    pub mass_kg: f32,
    /// The velocity in metres per second.
    pub vel: [f32; 3],
    pub top_speed: f32,
    /// How fast the vehicle turns about its three axes, in radians per second.
    pub spin: [f32; 3],
    pub boost_speed: f32,
    /// The gravity in metres per second squared. The host adds it to what the hook gives.
    pub gravity: [f32; 3],
    /// How many numbers follow.
    pub numbers: u32,
    /// How hard the vehicle can speed up forward, back, to the left, to the right, up and down.
    pub thrust: [f32; 6],
    /// How fast it can pitch, yaw and roll, in radians per second.
    pub turn: [f32; 3],
    pub reserved: [u32; 3],
    /// What the last call wrote to [`HandlingOut::state`]. It is 0 in a new vehicle.
    pub state: [u8; HANDLING_STATE_BYTES],
}

/// The output of `kjk_handling`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandlingOut {
    /// How the velocity changes, in metres per second squared.
    pub accel: [f32; 3],
    /// Not 0 when the ground carries the vehicle. Characters can get out there, and a ship can
    /// let down its ramp.
    pub is_grounded: u32,
    /// How the turning changes about the three axes, in radians per second squared.
    pub spin_accel: [f32; 3],
    pub reserved: u32,
    /// What the next call gets as [`HandlingCtx::state`].
    pub state: [u8; HANDLING_STATE_BYTES],
}

impl Default for HandlingOut {
    fn default() -> Self {
        Self {
            accel: [0.0; 3],
            is_grounded: 0,
            spin_accel: [0.0; 3],
            reserved: 0,
            state: [0; HANDLING_STATE_BYTES],
        }
    }
}

/// What `cast` found.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cast {
    /// How much of the way was free, from 0 to 1.
    pub fraction: f32,
    /// The direction away from the surface.
    pub normal: [f32; 3],
}

/// The value of [`CraftDamageCtx::part`] when no part was hit, and of
/// [`CraftDamageCtx::gunner`] when nobody is at the gun.
pub const NO_PART: u32 = u32::MAX;

/// The input of `kjk_on_craft_damage`: a hit with everything that it does by the rules of the
/// engine and of the mods before this one.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CraftDamageCtx {
    pub now_ms: u64,
    pub tick: u64,
    /// The records of the vehicle that was hit, of the shot and of the kind of damage, as
    /// `crate::campaign::name_number` of their names. The last one is 0 when the shot names none.
    pub vehicle: u64,
    pub weapon: u64,
    pub damage_type: u64,
    /// The vehicle that was hit.
    pub craft: u32,
    /// The vehicle that fired.
    pub attacker: u32,
    /// The character at the gun, or [`crate::NO_ID`].
    pub gunner: u32,
    /// Which shield covers the place: 0 is the front, 1 the rear, 2 the left and 3 the right.
    pub side: u32,
    /// The place in the list of hardpoints of the part that was hit, or [`NO_PART`].
    pub part: u32,
    /// How many shots of the gun it stands for.
    pub shots: u32,
    /// Where it was hit, in centimetres from the middle of the vehicle.
    pub at_cm: [i32; 3],
    /// The points of the shield and of the hull before the hit.
    pub shield_left: i32,
    pub hull_left: i32,
    /// What is left of the part, in thousandths of a whole one.
    pub part_left: u32,
    /// What the hit does.
    pub harm: CraftHarm,
    pub reserved: u32,
}

/// What a hit takes from a vehicle. It is also the output of `kjk_on_craft_damage`. All three at 0
/// cancel the hit. The host takes no more than there is, and a hit cannot give anything back.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CraftHarm {
    /// Points of the shield.
    pub shield: i32,
    /// Points of the hull.
    pub hull: i32,
    /// Thousandths of the part.
    pub part: u32,
}

/// The head of the input of `kjk_part_tick`. [`Self::rows`] of [`PartRow`] follow it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartsCtx {
    pub now_ms: u64,
    pub tick: u64,
    pub rows: u32,
    pub reserved: u32,
}

/// A part whose hook has a turn.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartRow {
    /// The number of this one part, which it keeps for good.
    pub instance: u64,
    /// The record of the part, as `crate::campaign::name_number` of its name.
    pub part: u64,
    pub craft: u32,
    /// Which hook of the mod it is, as `crate::interop::method` of its name in `mod.toml`.
    pub hook: u32,
    /// The character who steers the vehicle, or [`crate::NO_ID`].
    pub pilot: u32,
    /// For how much time this turn stands. It is 0 for a turn that comes only because an effect
    /// began or ended.
    pub since_ms: u32,
    /// How long until the key of the part works again. While its effect lasts, the rest of the
    /// effect is part of this number.
    pub wait_ms: u32,
    /// Bits of [`part_state`].
    pub state: u32,
    /// In thousandths of a whole part.
    pub integrity: u32,
    /// In thousandths of what the part can take.
    pub heat: u32,
}

/// What `read_craft` says about a vehicle.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CraftFacts {
    /// The record of the vehicle, as `crate::campaign::name_number` of its name.
    pub vehicle: u64,
    pub craft: u32,
    /// The cell that it is in. Only places in the same cell can be compared.
    pub cell: u32,
    /// Bits of [`craft_state`].
    pub state: u32,
    /// The character who steers it, or [`crate::NO_ID`].
    pub pilot: u32,
    /// The faction of its AI pilot or of its crew, as a row of `repute.2da`, or
    /// [`crate::NO_ID`] when nobody is in it.
    pub faction: u32,
    /// The vehicle that its AI pilot attacks, or [`crate::NO_ID`].
    pub target: u32,
    /// In metres from the origin of the cell.
    pub at: [f32; 3],
    /// How it is turned, as a quaternion x, y, z, w.
    pub turn: [f32; 4],
    /// In metres per second.
    pub vel: [f32; 3],
    /// The points of the hull that are left, and those of a whole one.
    pub hull: i32,
    pub hull_most: i32,
    /// The points of the shield at the front, the rear, the left and the right.
    pub shield: [i32; 4],
    /// The points of a full shield on one side.
    pub shield_most: i32,
    /// How many sides have a shield of their own: 0, 2 or 4.
    pub sides: u32,
    /// How far its sensors reach, in metres.
    pub sensors_m: f32,
    /// How easy it is to find. 1 is usual.
    pub signature: f32,
    /// How many parts and seats it has.
    pub parts: u32,
    pub seats: u32,
}

/// One part of a vehicle.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartFacts {
    pub instance: u64,
    /// The record of the part and the name of its hardpoint, as
    /// `crate::campaign::name_number`.
    pub part: u64,
    pub hardpoint: u64,
    pub integrity: u32,
    pub heat: u32,
    pub wait_ms: u32,
    /// Bits of [`part_state`].
    pub state: u32,
}

/// The channels of the engine that a seat can have. A mod names its own ones with its ID in
/// front, such as `my_mod:sensors`.
pub const SEAT_CHANNELS: [&str; 7] = [
    "flight", "helm", "turret", "weapon", "power", "systems", "repair",
];

/// The seat in which a player pressed a key that belongs to a channel (`channel` under
/// `[inputs.<id>]`). `kjk_on_action` gets it behind the bytes of the action.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActionSeat {
    /// The vehicle.
    pub craft: u32,
    /// The place of the seat in the list that `seats` gives.
    pub place: u32,
    /// The name of the seat, as `crate::campaign::name_number`.
    pub seat: u64,
}

impl ActionSeat {
    /// How many bytes it has.
    pub const BYTES: usize = core::mem::size_of::<Self>();

    pub fn encode(&self) -> [u8; Self::BYTES] {
        let mut bytes = [0; Self::BYTES];
        bytes[..4].copy_from_slice(&self.craft.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.place.to_le_bytes());
        bytes[8..].copy_from_slice(&self.seat.to_le_bytes());
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; Self::BYTES] = bytes.try_into().ok()?;
        let [a, b, c, d, e, f, g, h, seat @ ..] = *bytes;
        Some(Self {
            craft: u32::from_le_bytes([a, b, c, d]),
            place: u32::from_le_bytes([e, f, g, h]),
            seat: u64::from_le_bytes(seat),
        })
    }
}

/// One seat of a vehicle.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeatFacts {
    /// The name of the seat, as `crate::campaign::name_number`.
    pub seat: u64,
    /// The character who sits there, or [`crate::NO_ID`].
    pub occupant: u32,
    /// Bits of [`seat_state`].
    pub state: u32,
    /// How good the crew member without a body is, when [`seat_state::CREW`] is set. It counts
    /// like points of Dexterity modifier and Awareness of a gunner, or like ranks in Repair of an
    /// engineer.
    pub crew_skill: u32,
    pub unused: u32,
}

/// What the sensors of a vehicle know of another one.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ContactFacts {
    /// The record of the other vehicle. It is 0 until the contact is identified.
    pub vehicle: u64,
    pub craft: u32,
    /// One of [`contact_level`].
    pub level: u32,
    /// How long ago the sensors saw it for the last time.
    pub age_ms: u32,
    /// 1 when the two are enemies.
    pub is_enemy: u32,
    /// In metres from the origin of the cell.
    pub at: [f32; 3],
    /// In metres per second.
    pub vel: [f32; 3],
    /// How strong the other vehicle is: the square root of the damage that its guns can do in a
    /// second times the points that it can lose. The strengths of several vehicles can be added.
    /// It is 0 until the contact is identified.
    pub strength: f32,
    /// The share of its hull points that is left, from 0 to 1. It is 0 until the contact is
    /// identified.
    pub hull: f32,
}

/// The parts of a call of `kjk_part_tick`.
pub struct Parts<'a> {
    pub ctx: PartsCtx,
    pub rows: &'a [PartRow],
}

/// Reads the arguments of `kjk_part_tick`.
///
/// # Safety
/// The argument must be the one that the host gave to the hook.
pub unsafe fn parts<'a>(input: *const u8) -> Parts<'a> {
    // SAFETY: the host writes a `PartsCtx` at `input`, aligned to 8, and then `rows` rows.
    unsafe {
        let ctx = input.cast::<PartsCtx>().read();
        let rows = input.add(size_of::<PartsCtx>()).cast::<PartRow>();
        Parts {
            ctx,
            rows: core::slice::from_raw_parts(rows, ctx.rows as usize),
        }
    }
}

impl PartRow {
    /// Whether `state` has all of these bits of [`part_state`].
    pub const fn is(&self, bits: u32) -> bool {
        self.state & bits == bits
    }
}

/// The work of a call of `kjk_handling`.
pub struct Handling<'a> {
    pub ctx: HandlingCtx,
    /// The numbers of the handling record, in the order of their keys in `mod.toml`.
    pub numbers: &'a [f32],
    out: &'a mut HandlingOut,
}

/// Reads the arguments of `kjk_handling`.
///
/// # Safety
/// The arguments must be the ones that the host gave to the hook, and nothing else may refer to
/// the output while the handling lives.
pub unsafe fn handling<'a>(input: *const u8, output: *mut u8) -> Handling<'a> {
    // SAFETY: the host writes a `HandlingCtx` at `input`, aligned to 8, then `numbers` numbers, and
    // gives the bytes of a `HandlingOut` at `output`, aligned to 8.
    unsafe {
        let ctx = input.cast::<HandlingCtx>().read();
        let numbers = input.add(size_of::<HandlingCtx>()).cast::<f32>();
        Handling {
            ctx,
            numbers: core::slice::from_raw_parts(numbers, ctx.numbers as usize),
            out: &mut *output.cast(),
        }
    }
}

impl Handling<'_> {
    pub fn seconds(&self) -> f32 {
        self.ctx.msec as f32 / 1_000.0
    }

    pub fn is_pressed(&self, button: u32) -> bool {
        self.ctx.buttons & button != 0
    }

    /// Ends the work with what moves the vehicle. Gives the result of the hook.
    pub fn answer(self, out: HandlingOut) -> i32 {
        *self.out = out;
        0
    }
}

/// The hit of a call of `kjk_on_craft_damage`.
pub struct Hit<'a> {
    pub ctx: CraftDamageCtx,
    out: &'a mut CraftHarm,
}

/// Reads the arguments of `kjk_on_craft_damage`.
///
/// # Safety
/// The arguments must be the ones that the host gave to the hook, and nothing else may refer to
/// the output while the hit lives.
pub unsafe fn hit<'a>(input: *const u8, output: *mut u8) -> Hit<'a> {
    // SAFETY: the host writes a `CraftDamageCtx` at `input`, aligned to 8, and gives the bytes of
    // a `CraftHarm` at `output`, aligned to 8.
    unsafe {
        Hit {
            ctx: input.cast::<CraftDamageCtx>().read(),
            out: &mut *output.cast(),
        }
    }
}

impl Hit<'_> {
    /// Ends the work with what the hit does now. Gives the result of the hook.
    pub fn answer(self, harm: CraftHarm) -> i32 {
        *self.out = harm;
        0
    }

    /// The hit does what it did before. Gives the result of the hook.
    pub fn leave(self) -> i32 {
        let harm = self.ctx.harm;
        self.answer(harm)
    }
}

/// The functions of `kjk.vehicle@1`, for a mod to call.
#[cfg(target_arch = "wasm32")]
pub mod vehicle {
    use super::{Cast, ContactFacts, CraftFacts, NewCraft, PartFacts, SeatFacts};

    #[link(wasm_import_module = "kjk_vehicle_v1")]
    unsafe extern "C" {
        #[link_name = "cast"]
        fn cast_raw(from: *const f32, to: *const f32, radius: f32, out: *mut f32) -> i32;
        #[link_name = "list_crafts"]
        fn list_raw(after: u32, out: *mut u32, cap: u32) -> i32;
        #[link_name = "read_craft"]
        fn craft_raw(craft: u32, out: *mut CraftFacts) -> i32;
        #[link_name = "read_craft_cargo"]
        fn cargo_raw(craft: u32) -> i32;
        #[link_name = "read_craft_parts"]
        fn parts_raw(craft: u32, first: u32, out: *mut PartFacts, cap: u32) -> i32;
        #[link_name = "read_craft_seats"]
        fn seats_raw(craft: u32, first: u32, out: *mut SeatFacts, cap: u32) -> i32;
        #[link_name = "read_craft_contacts"]
        fn contacts_raw(craft: u32, first: u32, out: *mut ContactFacts, cap: u32) -> i32;
        #[link_name = "change_craft_stat"]
        fn stat_raw(craft: u32, key: u32, stat: u32, thousandths: i32, for_ms: u32) -> i32;
        #[link_name = "change_craft_hull"]
        fn hull_raw(craft: u32, points: i32) -> i32;
        #[link_name = "set_craft_part"]
        fn part_raw(craft: u32, hardpoint: u64, integrity: u32) -> i32;
        #[link_name = "switch_craft_part"]
        fn switch_raw(craft: u32, hardpoint: u64, is_on: u32) -> i32;
        #[link_name = "refit_craft_part"]
        fn refit_raw(craft: u32, hardpoint: u64, part: u64) -> i32;
        #[link_name = "set_craft_pilot"]
        fn pilot_raw(craft: u32, pilot: u64, faction: u32) -> i32;
        #[link_name = "order_craft"]
        fn order_raw(craft: u32, order: u32, target: u32, x: f32, y: f32, z: f32) -> i32;
        #[link_name = "create_craft"]
        fn create_raw(new: *const NewCraft) -> i32;
        #[link_name = "remove_craft"]
        fn remove_raw(craft: u32) -> i32;
        #[link_name = "seat_character"]
        fn seat_raw(who: u32, craft: u32, seat: u64) -> i32;
        #[link_name = "unseat_character"]
        fn unseat_raw(who: u32) -> i32;
        #[link_name = "set_crew_skill"]
        fn crew_raw(craft: u32, seat: u64, skill: i32) -> i32;
        #[link_name = "set_craft_gunner"]
        fn gunner_raw(craft: u32, seat: u64, gunner: u64) -> i32;
        #[link_name = "lock_craft_seat"]
        fn lock_raw(craft: u32, seat: u64, is_locked: u32) -> i32;
        #[link_name = "set_craft_cargo"]
        fn load_raw(craft: u32, kg: i32) -> i32;
        #[link_name = "dock_craft"]
        fn dock_raw(craft: u32) -> i32;
        #[link_name = "undock_craft"]
        fn undock_raw(craft: u32) -> i32;
    }

    /// The part of `out` that a function of the host filled.
    fn filled<T>(out: &mut [T], count: i32) -> &[T] {
        &out[..usize::try_from(count).unwrap_or(0)]
    }

    /// The vehicles with a higher number than `after`, by rising number, as many as `out` has
    /// room for. With 0 the list begins with the first vehicle. On a server that one can have the
    /// number 0, so `out` needs room for at least two numbers.
    pub fn list(after: u32, out: &mut [u32]) -> &[u32] {
        // SAFETY: the host defines the import with this signature and writes at most `cap`
        // numbers.
        let count = unsafe { list_raw(after, out.as_mut_ptr(), out.len() as u32) };
        filled(out, count)
    }

    /// What is known of a vehicle. `None` when no such vehicle is there.
    pub fn read(craft: u32) -> Option<CraftFacts> {
        let mut out = CraftFacts::default();
        // SAFETY: the host defines the import with this signature and writes one `CraftFacts`.
        let status = unsafe { craft_raw(craft, &raw mut out) };
        (status == 0).then_some(out)
    }

    /// The mass of a vehicle's cargo in kilograms. `None` when no such vehicle is there.
    pub fn cargo(craft: u32) -> Option<u32> {
        // SAFETY: the host defines the import with this signature.
        u32::try_from(unsafe { cargo_raw(craft) }).ok()
    }

    /// The parts of a vehicle from the one at the place `first` on.
    pub fn parts(craft: u32, first: u32, out: &mut [PartFacts]) -> &[PartFacts] {
        // SAFETY: the host defines the import with this signature and writes at most `cap` rows.
        let count = unsafe { parts_raw(craft, first, out.as_mut_ptr(), out.len() as u32) };
        filled(out, count)
    }

    /// The seats of a vehicle from the one at the place `first` on.
    pub fn seats(craft: u32, first: u32, out: &mut [SeatFacts]) -> &[SeatFacts] {
        // SAFETY: as in `parts`.
        let count = unsafe { seats_raw(craft, first, out.as_mut_ptr(), out.len() as u32) };
        filled(out, count)
    }

    /// What the sensors of a vehicle know of others, from the one at the place `first` on.
    pub fn contacts(craft: u32, first: u32, out: &mut [ContactFacts]) -> &[ContactFacts] {
        // SAFETY: as in `parts`.
        let count = unsafe { contacts_raw(craft, first, out.as_mut_ptr(), out.len() as u32) };
        filled(out, count)
    }

    /// Changes a number of a vehicle by some thousandths for `for_ms` milliseconds, at the end of
    /// this tick. `stat` is one of [`super::stat`]. An effect with the same `key` and `stat` takes
    /// the place of the one before. 0 thousandths or 0 milliseconds end it. The effects of all
    /// mods on one number add up. It is false when the numbers are wrong or the mod asked for too
    /// much in this tick.
    pub fn change_stat(craft: u32, key: u32, stat: u32, thousandths: i32, for_ms: u32) -> bool {
        // SAFETY: the host defines the import with this signature.
        unsafe { stat_raw(craft, key, stat, thousandths, for_ms) == 0 }
    }

    /// Gives the hull `points` back, or takes them when `points` is below 0. The hull keeps at
    /// least 0 points and gets no more than it has when it is whole. This function and those below
    /// are false when the mod asked for something that is never possible, or for too much in this
    /// tick.
    pub fn change_hull(craft: u32, points: i32) -> bool {
        // SAFETY: the host defines the import with this signature.
        unsafe { hull_raw(craft, points) == 0 }
    }

    /// Damages or repairs the part in the hardpoint with this name. `integrity` is what it has
    /// afterwards, in thousandths of a whole part. All names here are numbers
    /// (`crate::campaign::name_number`).
    pub fn set_part(craft: u32, hardpoint: u64, integrity: u32) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { part_raw(craft, hardpoint, integrity) == 0 }
    }

    /// Switches a part on or off.
    pub fn switch_part(craft: u32, hardpoint: u64, is_on: bool) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { switch_raw(craft, hardpoint, u32::from(is_on)) == 0 }
    }

    /// Puts a new part with the record `part` into a hardpoint. 0 leaves the hardpoint empty.
    pub fn refit_part(craft: u32, hardpoint: u64, part: u64) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { refit_raw(craft, hardpoint, part) == 0 }
    }

    /// Gives a vehicle an AI pilot with the record `pilot`. It flies whenever no player steers.
    /// 0 takes the AI pilot away. `faction` is a row of `repute.2da` or [`super::FACTION_PARTY`].
    pub fn set_pilot(craft: u32, pilot: u64, faction: u32) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { pilot_raw(craft, pilot, faction) == 0 }
    }

    /// Tells the AI pilot of a vehicle what to do. `order` is one of [`super::order`], and
    /// `target` is the vehicle for [`super::order::FOLLOW`] and [`super::order::ATTACK`].
    pub fn order(craft: u32, order: u32, target: u32) -> bool {
        let none = f32::NAN;
        // SAFETY: as in `change_hull`.
        unsafe { order_raw(craft, order, target, none, none, none) == 0 }
    }

    /// Sends the AI pilot of a vehicle to a place, which is in metres from the origin of the
    /// vehicle's cell as in [`CraftFacts::at`]. The mod hears `vehicle.arrived` when it is there.
    /// `order` is [`super::order::HOLD`], [`super::order::GO`] or [`super::order::THEN`].
    pub fn send(craft: u32, order: u32, [x, y, z]: [f32; 3]) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { order_raw(craft, order, crate::NO_ID, x, y, z) == 0 }
    }

    /// Sends the AI pilot of a vehicle to several places, one after the other. The mod hears
    /// `vehicle.arrived` at each of them. `order` is [`super::order::HOLD`] or
    /// [`super::order::GO`]. Each place is one change of the 64 that a mod can ask for in a tick.
    pub fn send_along(craft: u32, order: u32, places: &[[f32; 3]]) -> bool {
        let orders = core::iter::once(order).chain(core::iter::repeat(super::order::THEN));
        orders
            .zip(places)
            .all(|(order, place)| send(craft, order, *place))
    }

    /// Creates a vehicle. The mod hears `vehicle.created` with the number of the new vehicle.
    pub fn create(new: &NewCraft) -> bool {
        // SAFETY: the host defines the import with this signature and reads one `NewCraft`.
        unsafe { create_raw(&raw const *new) == 0 }
    }

    /// Removes a vehicle that this mod created. Nobody may be in it.
    pub fn remove(craft: u32) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { remove_raw(craft) == 0 }
    }

    /// Puts a character into the seat with this name, wherever in the area the character is. 0 is
    /// the first free seat.
    pub fn seat(who: u32, craft: u32, seat: u64) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { seat_raw(who, craft, seat) == 0 }
    }

    /// Lets a character out of its seat.
    pub fn unseat(who: u32) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { unseat_raw(who) == 0 }
    }

    /// Says how good the crew member without a body in the seat with this name is, from 0 to 255.
    /// -1 stands for what the record of the seat says. A seat without such a crew member gets one,
    /// when it has guns that the pilot does not fire or when somebody there can repair.
    pub fn set_crew_skill(craft: u32, seat: u64, skill: i32) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { crew_raw(craft, seat, skill) == 0 }
    }

    /// Says who fires the guns of the seat with this name while no player does. `gunner` is the
    /// name of a record of the kind `gunner`. 0 stands for what the record of the seat says. A
    /// seat without a crew member gets one.
    pub fn set_gunner(craft: u32, seat: u64, gunner: u64) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { gunner_raw(craft, seat, gunner) == 0 }
    }

    /// Locks the seat with this name, or unlocks it. Nobody can enter a locked seat. Whoever sits
    /// there stays.
    pub fn lock_seat(craft: u32, seat: u64, is_locked: bool) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { lock_raw(craft, seat, u32::from(is_locked)) == 0 }
    }

    /// The cargo of a vehicle has this mass from now on, in kilograms, from 0 to 16,000,000. A
    /// heavier vehicle speeds up and brakes more slowly.
    pub fn set_cargo(craft: u32, kg: i32) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { load_raw(craft, kg) == 0 }
    }

    /// Asks for a dock port as the pilot's key does. A port within reach takes the vehicle.
    pub fn dock(craft: u32) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { dock_raw(craft) == 0 }
    }

    /// Leaves the dock port.
    pub fn undock(craft: u32) -> bool {
        // SAFETY: as in `change_hull`.
        unsafe { undock_raw(craft) == 0 }
    }

    /// What a sphere of `radius` metres meets first on its way from `from` to `to`. A radius of
    /// 0 stands for a ray. The places are in metres from the middle of the vehicle and along its
    /// axes. It works only in `kjk_handling`. In other hooks nothing is ever in the way.
    pub fn cast(from: [f32; 3], to: [f32; 3], radius: f32) -> Option<Cast> {
        let mut out = [0.0; 4];
        // SAFETY: the host defines the import with this signature. It reads three numbers at each
        // of the two places and writes four at `out`.
        let status = unsafe { cast_raw(from.as_ptr(), to.as_ptr(), radius, out.as_mut_ptr()) };
        (status > 0).then(|| Cast {
            fraction: out[0],
            normal: [out[1], out[2], out[3]],
        })
    }
}
