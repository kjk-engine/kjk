//! The capability `kjk.view_vehicle@1`.
//!
//! With it a view module (`[view_wasm]`) draws scanners, navigation maps and marks for ships. It
//! reads the vehicle that its player sits in, the other vehicles that this player may know of, and
//! the star systems. It can also put the camera at a place beside the vehicle. The functions in
//! [`view_vehicle`] work only in `kjk_view_frame`, and they change nothing in the game.
//!
//! What a player may know depends on the sensors of the player's vehicle, as on the usual display.
//! A ship that is only detected has a place and a speed. When it is identified, its record, how it
//! is turned, its hull and its shields come in addition. When it is scanned, the module also reads
//! whether it has cargo. A character on foot and one in a vehicle without sensors know each vehicle
//! that is less than [`SEEN_M`] away as if it was identified. The player's own vehicle and the
//! ships of its squad are always known.

use crate::space::ShipFacts;

/// The capability that lets a view module read vehicles and star systems.
pub const VIEW_VEHICLE_CAPABILITY: &str = "kjk.view_vehicle@1";
/// The module that the functions of `kjk.view_vehicle@1` are imported from.
pub const VIEW_VEHICLE_MODULE: &str = "kjk_view_vehicle_v1";

/// `read_own_seat(out) -> 1, or 0 on foot`
pub const IMPORT_READ_OWN_SEAT: &str = "read_own_seat";
/// `list_view_crafts(first, out, cap) -> number of rows`
pub const IMPORT_LIST_VIEW_CRAFTS: &str = "list_view_crafts";
/// `read_view_craft(craft, out) -> 1, or 0 when the player does not know it`
pub const IMPORT_READ_VIEW_CRAFT: &str = "read_view_craft";
/// `read_own_parts(first, out, cap) -> number of rows`
pub const IMPORT_READ_OWN_PARTS: &str = "read_own_parts";
/// `read_view_space(out) -> 1, or 0 without star systems`
pub const IMPORT_READ_VIEW_SPACE: &str = "read_view_space";
/// `list_view_places(system: i64, first, out, cap) -> number of rows`
pub const IMPORT_LIST_VIEW_PLACES: &str = "list_view_places";
/// `list_view_lanes(system: i64, first, out, cap) -> number of rows`
pub const IMPORT_LIST_VIEW_LANES: &str = "list_view_lanes";
/// `read_view_name(number: i64, out, cap) -> number of bytes`
pub const IMPORT_READ_VIEW_NAME: &str = "read_view_name";
/// `set_craft_camera(at) -> 1, or 0 when the player sits in no vehicle`
pub const IMPORT_SET_CRAFT_CAMERA: &str = "set_craft_camera";

/// Without sensors a player knows the vehicles that are nearer than this, in metres.
pub const SEEN_M: f32 = 10_000.0;
/// The longest name that `read_view_name` writes, in bytes.
pub const MOST_VIEW_NAME: usize = 128;
/// A camera can be so many times the size of its vehicle away from the middle of it. The size is
/// [`ViewCraft::reach_m`].
pub const CRAFT_CAMERA_REACHES: f32 = 4.0;
/// A camera can be so many metres away from the middle of its vehicle, however small that is.
pub const CRAFT_CAMERA_M: f32 = 12.0;

/// The bits of [`ViewSeat::state`].
pub mod view_seat {
    /// The player steers the vehicle from this seat.
    pub const STEERS: u32 = 1 << 0;
    /// The seat has guns.
    pub const GUNS: u32 = 1 << 1;
    /// The player can give orders to the ship from this seat.
    pub const COMMANDS: u32 = 1 << 2;
    /// The vehicle has sensors, so the player knows only what they have found.
    pub const SENSORS: u32 = 1 << 3;
}

/// The bits of [`ViewCraft::state`].
pub mod view_craft {
    /// The player sits in it.
    pub const OWN: u32 = 1 << 0;
    /// It is on the side of the players.
    pub const PARTY: u32 = 1 << 1;
    /// It is an enemy. A ship that is only detected never has this bit.
    pub const ENEMY: u32 = 1 << 2;
    /// It is in the squad of the player's ship.
    pub const WING: u32 = 1 << 3;
    /// The missiles of the player's seat are locked on it, or they are about to be.
    pub const TARGET: u32 = 1 << 4;
    /// It stands on the ground.
    pub const GROUNDED: u32 = 1 << 5;
    /// Another vehicle or a station holds it.
    pub const DOCKED: u32 = 1 << 6;
    /// It is out of action.
    pub const OUT: u32 = 1 << 7;
    /// It charges its engines for a journey, or it is on one.
    pub const TRAVELS: u32 = 1 << 8;
    /// It has cargo. Only a scan shows that.
    pub const CARGO: u32 = 1 << 9;
    /// It is an object in space that nobody flies, such as a cargo capsule or a mine.
    pub const OBJECT: u32 = 1 << 10;
}

/// The values of [`ViewPlace::kind`].
pub mod place_kind {
    pub const SYSTEM: u32 = 0;
    pub const STAR: u32 = 1;
    pub const PLANET: u32 = 2;
    pub const MOON: u32 = 3;
    /// Rocks around a star.
    pub const BELT: u32 = 4;
    /// Rocks around a planet.
    pub const RING: u32 = 5;
    pub const STATION: u32 = 6;
    /// A point of interest.
    pub const POI: u32 = 7;
}

/// The bits of [`ViewPlace::state`].
pub mod place_state {
    /// The player's ship is in this star system, or in the space of this place.
    pub const HERE: u32 = 1 << 0;
    /// The player's ship is on its way there.
    pub const GOAL: u32 = 1 << 1;
    /// Ships can land there.
    pub const SITES: u32 = 1 << 2;
}

/// The values of [`CraftCamera::axes`].
pub mod camera_axes {
    /// The axes of the vehicle. The camera turns with it in every direction.
    pub const CRAFT: u32 = 0;
    /// The camera turns with the vehicle only to the left and to the right, and it stays level.
    pub const LEVEL: u32 = 1;
    /// The axes of the area. The camera does not turn with the vehicle.
    pub const AREA: u32 = 2;
    pub const MAX: u32 = AREA;
}

/// The seat of the player (`read_own_seat`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewSeat {
    /// The record of the vehicle and the name of the seat, as `crate::campaign::name_number`.
    pub vehicle: u64,
    pub seat: u64,
    pub craft: u32,
    /// The place of the seat in the vehicle's record, from 0.
    pub nth: u32,
    /// Bits of [`view_seat`].
    pub state: u32,
    /// The vehicle that the missiles of this seat are aimed at, or [`crate::NO_ID`].
    pub target: u32,
    /// How far they are with it, from 0 to 1. At 1 they are locked on.
    pub lock: f32,
    /// How far the sensors of the vehicle reach, in metres.
    pub sensors_m: f32,
    /// How fast the vehicle is and how fast it can be, in metres per second.
    pub speed: f32,
    pub top_speed: f32,
    /// How the power is shared between the engines, the shields, the weapons and the systems.
    pub pips: [u32; 4],
}

/// A vehicle that the player knows of, as it is drawn in this frame (`list_view_crafts`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewCraft {
    /// The record of the vehicle, as `crate::campaign::name_number` of its name. It is 0 until the
    /// vehicle is identified, and so are `reach_m`, `hull`, `shield` and `sides`.
    pub vehicle: u64,
    pub craft: u32,
    /// How much the player knows of it: one of `crate::vehicle::contact_level`.
    pub level: u32,
    /// Bits of [`view_craft`].
    pub state: u32,
    /// Its middle, in metres in the area.
    pub at: [f32; 3],
    /// How it is turned, as a quaternion x, y, z, w. A vehicle looks along its X axis. Until it is
    /// identified, this is no turn at all.
    pub turn: [f32; 4],
    /// In metres per second.
    pub vel: [f32; 3],
    /// How far its hull reaches from the middle, in metres.
    pub reach_m: f32,
    /// The share of its hull points that is left, from 0 to 1.
    pub hull: f32,
    /// What is left of the shield at the front, the rear, the left and the right, from 0 to 1.
    pub shield: [f32; 4],
    /// How many sides have a shield of their own: 0, 2 or 4.
    pub sides: u32,
}

/// Where the player's ship is in the galaxy (`read_view_space`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewSpace {
    /// The same as `read_ship` of `kjk.space@1` says. The number of the ship is [`crate::NO_ID`]
    /// for a character on foot.
    pub ship: ShipFacts,
    /// Where the ship is in its star system, in kilometres from the middle of the system.
    pub at_km: [f64; 3],
    /// The time of the galaxy, in milliseconds. The planets move with it.
    pub galaxy_ms: u64,
    /// 1 when `at_km` is known. A game that is played alone knows only the planet that its area
    /// belongs to.
    pub has_place: u32,
    pub reserved: u32,
}

/// A star system, or something in one (`list_view_places`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViewPlace {
    /// The record of the place, the one of its star system and the one of what it goes around, as
    /// `crate::campaign::name_number`. The last two are 0 when there is none.
    pub place: u64,
    pub system: u64,
    pub parent: u64,
    /// In kilometres. A star system is somewhere in the galaxy, and everything else is in its star
    /// system. The place is that of now.
    pub at_km: [f64; 3],
    /// How large it is. It is 0 for a star system and for a point of interest.
    pub radius_km: f64,
    /// One of [`place_kind`].
    pub kind: u32,
    /// Bits of [`place_state`].
    pub state: u32,
}

/// A way between two star systems (`list_view_lanes`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ViewLane {
    /// The record of the lane and those of its two star systems, as `crate::campaign::name_number`.
    pub lane: u64,
    pub from: u64,
    pub to: u64,
    /// How likely it is that something pulls a ship out of its jump there, in thousandths for each
    /// part of the jump.
    pub danger: u32,
    /// 1 when ships can only go from `from` to `to`.
    pub is_one_way: u32,
}

/// Where the camera is while the player sits in a vehicle (`set_craft_camera`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CraftCamera {
    /// In metres from the middle of the vehicle. X is ahead, Y is left and Z is up. The host brings
    /// a camera that is too far away closer ([`CRAFT_CAMERA_REACHES`], [`CRAFT_CAMERA_M`]), and it
    /// keeps the camera out of walls.
    pub at: [f32; 3],
    /// What the camera looks at, measured in the same way. It has to be another place than `at`.
    pub look: [f32; 3],
    /// How the camera is tilted, in degrees.
    pub roll: f32,
    /// The field of view in degrees, or 0 for the usual one.
    pub fov: f32,
    /// How much of this camera is taken, from 0 for the usual one to 1.
    pub blend: f32,
    /// One of [`camera_axes`].
    pub axes: u32,
}

/// The functions of `kjk.view_vehicle@1`, for a view module to call.
#[cfg(target_arch = "wasm32")]
pub mod view_vehicle {
    use super::{CraftCamera, MOST_VIEW_NAME, ViewCraft, ViewLane, ViewPlace, ViewSeat, ViewSpace};
    use crate::vehicle::PartFacts;

    #[link(wasm_import_module = "kjk_view_vehicle_v1")]
    unsafe extern "C" {
        #[link_name = "read_own_seat"]
        fn seat_raw(out: *mut ViewSeat) -> i32;
        #[link_name = "list_view_crafts"]
        fn crafts_raw(first: u32, out: *mut ViewCraft, cap: u32) -> i32;
        #[link_name = "read_view_craft"]
        fn craft_raw(craft: u32, out: *mut ViewCraft) -> i32;
        #[link_name = "read_own_parts"]
        fn parts_raw(first: u32, out: *mut PartFacts, cap: u32) -> i32;
        #[link_name = "read_view_space"]
        fn space_raw(out: *mut ViewSpace) -> i32;
        #[link_name = "list_view_places"]
        fn places_raw(system: u64, first: u32, out: *mut ViewPlace, cap: u32) -> i32;
        #[link_name = "list_view_lanes"]
        fn lanes_raw(system: u64, first: u32, out: *mut ViewLane, cap: u32) -> i32;
        #[link_name = "read_view_name"]
        fn name_raw(number: u64, out: *mut u8, cap: u32) -> i32;
        #[link_name = "set_craft_camera"]
        fn camera_raw(camera: *const CraftCamera) -> i32;
    }

    fn rows<T>(out: &[T], count: i32) -> &[T] {
        out.get(..count.max(0) as usize).unwrap_or(&[])
    }

    /// The seat of the player. `None` for a character on foot.
    pub fn seat() -> Option<ViewSeat> {
        let mut out = ViewSeat::default();
        // SAFETY: the host defines the import with this signature and writes one `ViewSeat`.
        (unsafe { seat_raw(&raw mut out) } == 1).then_some(out)
    }

    /// The vehicles that the player knows of, from the one at the place `first` on, as many as `out`
    /// has room for. The player's own vehicle is the first one, and the others follow with rising
    /// distance from it.
    pub fn crafts(first: u32, out: &mut [ViewCraft]) -> &[ViewCraft] {
        // SAFETY: the host defines the import with this signature and writes at most `cap` rows.
        let count = unsafe { crafts_raw(first, out.as_mut_ptr(), out.len() as u32) };
        rows(out, count)
    }

    /// One vehicle. `None` when the player does not know of it.
    pub fn craft(craft: u32) -> Option<ViewCraft> {
        let mut out = ViewCraft::default();
        // SAFETY: the host defines the import with this signature and writes one `ViewCraft`.
        (unsafe { craft_raw(craft, &raw mut out) } == 1).then_some(out)
    }

    /// The parts of the player's vehicle, from the one at the place `first` on.
    pub fn parts(first: u32, out: &mut [PartFacts]) -> &[PartFacts] {
        // SAFETY: the host defines the import with this signature and writes at most `cap` rows.
        let count = unsafe { parts_raw(first, out.as_mut_ptr(), out.len() as u32) };
        rows(out, count)
    }

    /// Where the player is in the galaxy. `None` when the game has no star systems.
    pub fn space() -> Option<ViewSpace> {
        let mut out = ViewSpace::default();
        // SAFETY: the host defines the import with this signature and writes one `ViewSpace`.
        (unsafe { space_raw(&raw mut out) } == 1).then_some(out)
    }

    /// The places in a star system, from the one at the place `first` on. With the system 0 these
    /// are the star systems of the galaxy.
    pub fn places(system: u64, first: u32, out: &mut [ViewPlace]) -> &[ViewPlace] {
        // SAFETY: the host defines the import with this signature and writes at most `cap` rows.
        let count = unsafe { places_raw(system, first, out.as_mut_ptr(), out.len() as u32) };
        rows(out, count)
    }

    /// The ways from a star system to others, from the one at the place `first` on. With the system
    /// 0 these are all of the galaxy.
    pub fn lanes(system: u64, first: u32, out: &mut [ViewLane]) -> &[ViewLane] {
        // SAFETY: the host defines the import with this signature and writes at most `cap` rows.
        let count = unsafe { lanes_raw(system, first, out.as_mut_ptr(), out.len() as u32) };
        rows(out, count)
    }

    /// The name that the player reads for a record: a vehicle, a part, a star system or a place in
    /// one. `None` when there is none with this number.
    pub fn name(number: u64, out: &mut [u8; MOST_VIEW_NAME]) -> Option<&str> {
        // SAFETY: the host defines the import with this signature and writes at most `cap` bytes.
        let count = unsafe { name_raw(number, out.as_mut_ptr(), MOST_VIEW_NAME as u32) };
        core::str::from_utf8(rows(out, count))
            .ok()
            .filter(|name| !name.is_empty())
    }

    /// Puts the camera at a place beside the vehicle for this frame. The last mod that asks for one
    /// counts. It is false when the player sits in no vehicle or a number is wrong.
    pub fn camera(camera: &CraftCamera) -> bool {
        // SAFETY: the host defines the import with this signature and reads one `CraftCamera`.
        unsafe { camera_raw(camera) == 1 }
    }
}
