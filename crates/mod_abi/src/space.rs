//! The capability `kjk.space@1`.
//!
//! With it a mod sends ships through space. Star systems, stations, lanes and points of interest
//! are records, and a mod adds those without any code. The functions in [`space`] work in the hooks
//! that can read the campaign, as those of `kjk.vehicle@1` do.

/// The capability that lets a mod send ships through space.
pub const SPACE_CAPABILITY: &str = "kjk.space@1";
/// The module that the functions of `kjk.space@1` are imported from.
pub const SPACE_MODULE: &str = "kjk_space_v1";

/// `read_ship(craft, out) -> 0`
pub const IMPORT_READ_SHIP: &str = "read_ship";
/// `start_travel(craft, how, place: i64) -> 0`
pub const IMPORT_START_TRAVEL: &str = "start_travel";

/// `create_object(new: *const NewObject) -> 0`
pub const IMPORT_CREATE_OBJECT: &str = "create_object";

/// The most objects that one mod can create in a tick.
pub const MOST_NEW_OBJECTS: usize = 16;

/// The fastest that a new object can drift along each axis, in metres per second.
pub const MOST_OBJECT_M_S: f32 = 3_000.0;

/// An object in space that a mod creates (`create_object`), such as a cargo capsule or a mine. It
/// has a record of the kind `object`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NewObject {
    /// The record of the object, as `crate::campaign::name_number` of its name.
    pub object: u64,
    /// The vehicle or the character near which it appears.
    pub near: u32,
    /// A number of the mod's own. The event `space.object.created` and a refusal repeat it.
    pub key: u32,
    /// Where it appears, in metres from `near` and along its axes: forward, to the left and up.
    pub at: [f32; 3],
    /// How it drifts, in metres per second along the axes of the cell, as
    /// `crate::vehicle::CraftFacts::vel`. With the speed of a ship it stays beside that ship.
    pub vel: [f32; 3],
    /// How it is turned from the direction of `near`: yaw, pitch and roll in degrees.
    pub turn_deg: [f32; 3],
    /// How long it stays, in milliseconds. With 0 it stays for as long as its record says.
    pub stays_ms: u32,
}

/// How a ship travels (`start_travel`).
pub mod journey {
    /// It stops charging, or it returns from a fast flight to its usual speed. A jump that has
    /// begun goes on.
    pub const STOP: u32 = 0;
    /// It flies fast to a body, a station or a point of interest of its star system. Without a
    /// place it flies where it points.
    pub const CRUISE: u32 = 1;
    /// It jumps to another star system.
    pub const JUMP: u32 = 2;
    /// It lands in an area.
    pub const LAND: u32 = 3;
    /// It takes off from the area that it stands in.
    pub const LAUNCH: u32 = 4;
    /// The same words for scripts, each at the place of its number.
    pub const NAMES: [&str; 5] = ["stop", "cruise", "jump", "land", "launch"];
}

/// The values of [`ShipFacts::journey`].
pub mod under_way {
    /// The ship is on no journey.
    pub const NONE: u32 = 0;
    /// It charges for a fast flight, a jump, a landing or a launch.
    pub const CHARGES: u32 = 1;
    /// It is on a fast flight through its star system.
    pub const CRUISES: u32 = 2;
    /// It is in a jump, and in no star system.
    pub const JUMPS: u32 = 3;
    /// It flies down to an area.
    pub const LANDS: u32 = 4;
    /// It comes up from an area.
    pub const RISES: u32 = 5;
    /// The same words for scripts, each at the place of its number.
    pub const NAMES: [&str; 6] = ["none", "charges", "cruises", "jumps", "lands", "rises"];
}

/// Where a ship is in the galaxy and where it goes (`read_ship`). All places are records, as
/// `crate::campaign::name_number` of their names, and 0 stands for none.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShipFacts {
    /// The star system. It is 0 between the stars and in an area that belongs to no planet and no
    /// station.
    pub system: u64,
    /// The planet, the station or the point of interest whose space the ship is in, or the one
    /// that the area of a landed ship belongs to.
    pub near: u64,
    /// The area in which the ship has landed.
    pub site: u64,
    /// Where its journey goes. A fast flight can have no goal.
    pub goal: u64,
    /// How far the ship is from the middle of `near`, in kilometres. It is 0 when there is none.
    pub near_km: f32,
    pub craft: u32,
    /// One of [`under_way`].
    pub journey: u32,
    /// How long the charge, the jump, the landing or the launch still takes, in milliseconds.
    pub left_ms: u32,
}

/// The functions of `kjk.space@1`, for a mod to call.
#[cfg(target_arch = "wasm32")]
pub mod space {
    use super::{NewObject, ShipFacts};

    #[link(wasm_import_module = "kjk_space_v1")]
    unsafe extern "C" {
        #[link_name = "read_ship"]
        fn ship_raw(craft: u32, out: *mut ShipFacts) -> i32;
        #[link_name = "start_travel"]
        fn travel_raw(craft: u32, how: u32, place: u64) -> i32;
        #[link_name = "create_object"]
        fn create_raw(new: *const NewObject) -> i32;
    }

    /// Where a ship is in the galaxy. `None` when no such vehicle is there, or when the game has no
    /// star systems.
    pub fn ship(craft: u32) -> Option<ShipFacts> {
        let mut out = ShipFacts::default();
        // SAFETY: the host defines the import with this signature and writes one `ShipFacts`.
        let status = unsafe { ship_raw(craft, &raw mut out) };
        (status == 0).then_some(out)
    }

    /// Sends a ship on a journey. `how` is one of [`super::journey`], and `place` is the record of
    /// the place as `crate::campaign::name_number` of its name, or 0. The rules for travel are the
    /// same as for a player's order, and a ship that cannot go is told as `change.refused`. It is
    /// false when the numbers are wrong or the mod asked for too much in this tick.
    pub fn travel(craft: u32, how: u32, place: u64) -> bool {
        // SAFETY: the host defines the import with this signature.
        unsafe { travel_raw(craft, how, place) == 0 }
    }

    /// Creates an object in space. The mod hears `space.object.created` with the number of the new
    /// object. `crate::vehicle::vehicle::remove` takes it away again. It is false when the numbers
    /// are wrong or the mod asked for too much in this tick.
    pub fn create_object(new: &NewObject) -> bool {
        // SAFETY: the host defines the import with this signature and reads one `NewObject`.
        unsafe { create_raw(&raw const *new) == 0 }
    }
}
