//! The functions of `kjk.space@1` that take part in decisions of the engine.
//!
//! The engine decides what sensors find, which crafts of a large battle are simulated in full
//! detail, how ships travel, what goods cost, what traders do, which ships wait at a point of
//! interest and which star systems a galaxy has. A mod can take part in each of these decisions.
//! Its `mod.toml` has a section for each, such as `[space.travel]`, which says how:
//!
//! - `way = "replace"`: the mod decides in the place of the engine. Two mods cannot replace the
//!   same decision.
//! - `way = "claim"`: the mod decides only about the records in its list `claims`.
//! - `way = "modify"`: the mod changes what was decided before it.
//!
//! The function is the same for all three. Each row has the result so far, and an answer that
//! repeats it changes nothing. When a call fails, or when an answer is not possible, the result
//! so far stays.
//!
//! The functions only calculate. They cannot read the campaign, and no function of the host can
//! be called in them. The answer may follow only from the arguments, because the engine asks the
//! same thing again after a load and on another computer.
//!
//! All records are the numbers of their names (`crate::campaign::name_number`), and 0 stands for
//! none.

use crate::NO_ID;
use crate::pilots::{Asked, asked};

/// `kjk_space_sensors`: what the sensors of crafts find.
pub const EXPORT_SPACE_SENSORS: &str = "kjk_space_sensors";
/// `kjk_space_detail`: how important full detail is for the crafts of a large battle.
pub const EXPORT_SPACE_DETAIL: &str = "kjk_space_detail";
/// `kjk_space_travel`: how ships travel through the galaxy.
pub const EXPORT_SPACE_TRAVEL: &str = "kjk_space_travel";
/// `kjk_space_prices`: what goods usually cost at the markets.
pub const EXPORT_SPACE_PRICES: &str = "kjk_space_prices";
/// `kjk_space_trade`: what a trader does next.
pub const EXPORT_SPACE_TRADE: &str = "kjk_space_trade";
/// `kjk_space_encounter`: which ships are at a point of interest.
pub const EXPORT_SPACE_ENCOUNTER: &str = "kjk_space_encounter";
/// `kjk_space_generate`: the star systems of a part of a galaxy.
pub const EXPORT_SPACE_GENERATE: &str = "kjk_space_generate";

/// The fuel of a call of each function except `kjk_space_generate`.
pub const PROVIDER_FUEL: u64 = 100_000;
/// The fuel of a call of `kjk_space_generate`.
pub const GENERATE_FUEL: u64 = 1_000_000;

/// The most rows of a call of `kjk_space_sensors`. With more of them there are more calls.
pub const MOST_LOOKS_OF_CALL: usize = 51;
/// The most rows that `kjk_space_sensors` of all mods together gets in a tick of a cell. Each mod
/// has the same share of them. The looks of crafts with a player on board come first, and then
/// those at the nearest crafts. The others keep the result so far.
pub const MOST_LOOKS_OF_TICK: usize = 2_048;
/// The most rows of a call of `kjk_space_detail`.
pub const MOST_DETAILS_OF_CALL: usize = 146;
/// The most rows that `kjk_space_detail` of all mods together gets in a tick of a cell. Each mod
/// has the same share of them, and the crafts that are the nearest to a player come first. The
/// others keep the result so far.
pub const MOST_DETAILS_OF_TICK: usize = 8 * MOST_DETAILS_OF_CALL;
/// The most rows of a call of `kjk_space_prices`.
pub const MOST_GOODS_OF_CALL: usize = 68;
/// The most groups of ships at a point of interest that a mod can see or create.
pub const MOST_GROUPS: usize = 16;
/// The most bytes of text of a call of `kjk_space_generate`.
pub const MOST_TEXT_OF_CALL: usize = 4_000;
/// The most calls of `kjk_space_generate` for one sector.
pub const MOST_CALLS_OF_SECTOR: u32 = 64;
/// The most generators of a mod.
pub const MOST_GENERATORS: usize = 8;
/// How many times as far as usual the engine can look for other crafts (`[space.sensors].reach`).
pub const SENSOR_REACH: [f32; 2] = [1.0, 10.0];

/// The head of the arguments of a function that gets rows.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowsCtx {
    /// How many rows follow.
    pub rows: u32,
    pub reserved: u32,
}

/// The bits of [`LookRow::state`].
pub mod look_state {
    /// A planet or a station is between the two crafts.
    pub const HIDDEN: u32 = 1;
    /// A player is on board of the own craft.
    pub const PLAYER: u32 = 2;
}

/// A craft that looks at another one. A craft looks about ten times a second.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookRow {
    /// The record of the own craft's vehicle.
    pub own_vehicle: u64,
    /// The record of the other craft's vehicle.
    pub other_vehicle: u64,
    /// The own craft.
    pub own: u32,
    /// The craft that it looks at.
    pub other: u32,
    /// How far the own sensors reach, in metres.
    pub sensors_m: f32,
    /// From how many times as far away as usual others find the other craft.
    pub signature: f32,
    /// The way to the other craft, in metres forward, to the left and up from the own one.
    pub at: [f32; 3],
    /// How long ago the craft looked for the last time.
    pub since_ms: u32,
    /// What it knew then: one of `crate::vehicle::contact_level`, or 0 for nothing.
    pub level_before: u32,
    /// For how long it had scanned the other craft then.
    pub scan_before_ms: u32,
    /// What it knows now, as far as it is decided. 0 means that it does not see the other
    /// craft.
    pub level: u32,
    /// For how long it has scanned the other craft now, as far as it is decided.
    pub scan_ms: u32,
    /// The bits of [`look_state`].
    pub state: u32,
    pub reserved: u32,
}

/// What a craft knows of another one (`kjk_space_sensors`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reading {
    /// One of `crate::vehicle::contact_level`, or 0 when the craft does not see the other one.
    pub level: u32,
    /// For how long it has scanned the other craft.
    pub scan_ms: u32,
}

impl LookRow {
    /// The result so far.
    pub fn so_far(&self) -> Reading {
        Reading {
            level: self.level,
            scan_ms: self.scan_ms,
        }
    }

    /// Whether the row has all of `bits` ([`look_state`]).
    pub fn is(&self, bits: u32) -> bool {
        self.state & bits == bits
    }
}

/// The bits of [`DetailRow::state`].
pub mod detail_state {
    /// A player is on board.
    pub const PLAYER: u32 = 1;
    /// The missiles of a player are aimed at the craft.
    pub const TARGET: u32 = 2;
    /// The craft attacks one with a player on board.
    pub const THREAT: u32 = 4;
}

/// A craft of a cell that has more crafts than can have full detail. Crafts with a player,
/// their targets and their attackers always come first.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetailRow {
    /// The record of the vehicle.
    pub vehicle: u64,
    pub craft: u32,
    /// How far away the nearest player is, in metres. Without a player in the cell it is a very
    /// large number.
    pub far_m: f32,
    /// The bits of [`detail_state`].
    pub state: u32,
    /// The rank so far. The crafts with the lowest ranks get full detail. A craft whose rank is
    /// infinite never gets it.
    pub rank: f32,
}

/// What the engine asks about the travel of a ship ([`TravelRow::what`]).
pub mod travel {
    /// Whether the ship may jump. The answer has `charge_ms`, `way_ms` and `stages`.
    pub const JUMP: u32 = 0;
    /// Whether the ship goes on with its jump at the stage `nth` of `of`. When it is refused,
    /// the ship comes out between the stars.
    pub const STAGE: u32 = 1;
    /// How long the engines charge before a fast flight. The answer has `charge_ms`.
    pub const CHARGE: u32 = 2;
    /// How fast the ship can fly where it is now. The answer has `number`, in metres per
    /// second. When it is refused, the ship returns to its usual speed.
    pub const CRUISE: u32 = 3;
    /// How far from the surface the ship comes out. The answer has `number`, in metres.
    pub const ARRIVE: u32 = 4;
    /// Whether the ship can come out where `ships` ships are already. When it is refused, the
    /// ship waits, and the question comes again a second later.
    pub const WAIT: u32 = 5;
    /// Whether the ship may fly down to an area. The answer has `charge_ms`.
    pub const LAND: u32 = 6;
    /// How long the ship prepares before it leaves an area for space. The answer has
    /// `charge_ms`.
    pub const LAUNCH: u32 = 7;
}

/// Why a ship may not travel ([`Way::refusal`]). The pilot gets a message.
pub mod refusal {
    /// It may.
    pub const NONE: u32 = 0;
    /// Nobody knows the place.
    pub const NO_SUCH_PLACE: u32 = 1;
    /// The ship is too close to [`super::Way::place`](super::Way).
    pub const TOO_CLOSE: u32 = 2;
    /// The ship is too far away from [`super::Way::place`](super::Way).
    pub const TOO_FAR: u32 = 3;
    /// No way leads there.
    pub const NO_WAY: u32 = 4;
    /// The ship has no drive for it.
    pub const NO_DRIVE: u32 = 5;
    /// It is not possible now.
    pub const NOT_NOW: u32 = 6;
}

/// The answer of `kjk_space_travel`. Which of the numbers count follows from the question
/// ([`travel`]).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Way {
    /// The speed or the distance, from 0 to 1,000,000,000,000.
    pub number: f64,
    /// The place that a refusal is about.
    pub place: u64,
    /// One of [`refusal`].
    pub refusal: u32,
    /// How long the ship charges or prepares, at most an hour.
    pub charge_ms: u32,
    /// How long a jump takes, at least 1 and at most 30 days.
    pub way_ms: u32,
    /// How often the ship is asked on the way whether it goes on, at most 100 times.
    pub stages: u32,
}

/// A question about the travel of a ship. The traffic of a galaxy asks too.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TravelRow {
    /// The record of the ship's vehicle.
    pub ship: u64,
    /// The star system where the ship is. It is 0 between the stars.
    pub system: u64,
    /// The body or the station that the ship flies to, arrives at or leaves.
    pub place: u64,
    /// The star system of `place`.
    pub place_system: u64,
    /// The lane of a jump.
    pub lane: u64,
    /// The body, the station or the point of interest whose surface is nearest to the ship.
    pub near: u64,
    /// The time of the galaxy.
    pub galaxy_ms: u64,
    /// How far away the surface of `near` is, in metres.
    pub near_m: f64,
    /// One of [`travel`].
    pub what: u32,
    /// The stage of a jump. The first one is 1.
    pub nth: u32,
    /// How many stages the jump has.
    pub of: u32,
    /// How many ships are where this one would come out.
    pub ships: u32,
    /// How far a jump is.
    pub light_years: f32,
    /// How many times as long as usual a jump with this ship's drive takes.
    pub drive: f32,
    /// A random number from 0 to 1 for this stage of a jump.
    pub chance: f32,
    pub reserved: u32,
    /// The result so far.
    pub so_far: Way,
}

/// A good of a market. The engine asks once an hour of the galaxy for each market that somebody
/// trades with.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GoodRow {
    /// The record of the market.
    pub market: u64,
    /// The body or the station of the market.
    pub place: u64,
    /// The star system of `place`.
    pub system: u64,
    /// The record of the good.
    pub good: u64,
    /// The time of the galaxy at the beginning of the hour.
    pub galaxy_ms: u64,
    /// What one unit usually costs in the record of the good.
    pub cost: u32,
    /// What one unit usually costs, as far as it is decided. What the market really asks follows
    /// from that and from how much it has.
    pub so_far: u32,
    /// How many units the market has room for.
    pub most: u32,
    /// How many units it makes in an hour. It uses them up when the number is less than 0.
    pub per_hour: i32,
}

/// What a trader does next (`kjk_space_trade`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Deal {
    /// Where the trader goes: one of the places in the arguments. 0 means that it stays for
    /// another while.
    pub to: u64,
    /// The good that it buys before, or 0. It cannot buy anything while it has cargo.
    pub good: u64,
    /// How many units it buys, at most as many as its hold takes.
    pub units: u32,
    pub reserved: u32,
}

/// A trader who is about to leave a place.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TraderCtx {
    /// The record of the traffic that the trader belongs to.
    pub work: u64,
    /// The body or the station where the trader is.
    pub place: u64,
    pub galaxy_ms: u64,
    pub credits: i64,
    /// What is still aboard, because the market here did not want it. 0 stands for nothing.
    pub cargo: u64,
    /// How many units of `cargo` there are.
    pub cargo_units: u32,
    /// How many units the ships carry at most.
    pub hold: u32,
    /// How many of the shelves belong to the market here. They are the first ones.
    pub here: u32,
    /// How many places follow.
    pub places: u32,
    /// How many shelves follow after the places.
    pub shelves: u32,
    /// How long a stay at a place takes, in seconds.
    pub stay_s: f32,
    /// The result so far.
    pub so_far: Deal,
}

/// A place where a trader can go. When there are too many for one call, the farthest ones are
/// left out.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaceRow {
    /// The body or the station.
    pub place: u64,
    /// The number of the first shelf of its market.
    pub first: u32,
    /// How many shelves it has.
    pub count: u32,
    /// How long the way there takes, in seconds.
    pub way_s: f32,
    pub reserved: u32,
}

/// How much of a good a market has.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShelfRow {
    pub good: u64,
    /// How many units there are. A market that makes goods can have a part of one.
    pub stock: f64,
    /// How many units it has room for.
    pub most: u32,
    /// What one unit usually costs.
    pub price: u32,
}

/// A point of interest that a player comes to.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisitCtx {
    /// The record of the point of interest.
    pub place: u64,
    pub system: u64,
    /// The record of the fight that the point of interest names, or 0.
    pub encounter: u64,
    pub galaxy_ms: u64,
    /// A number for random choices. It is another one for each place and each visit.
    pub seed: u64,
    /// How often the engine has asked for this place before.
    pub times: u32,
    /// How many groups there are, as far as it is decided. They follow. At most
    /// [`MOST_GROUPS`] are shown.
    pub groups: u32,
}

/// The values of [`GroupRow::side`].
pub mod side {
    pub const ENEMY: u32 = 0;
    pub const ALLY: u32 = 1;
}

/// Ships that are at a point of interest together. The fields are those of a group in a record
/// of the kind `encounter`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupRow {
    /// A record of the kind `vehicle` or `loadout`.
    pub ship: u64,
    /// A record of the kind `pilot`.
    pub pilot: u64,
    /// A record of the kind `formation`.
    pub formation: u64,
    /// Where the first ship is, in metres from the point of interest along the axes of the star
    /// system.
    pub at: [f32; 3],
    /// Where the ships look, in degrees to the left of the X axis of the star system.
    pub facing_deg: f32,
    /// How many seconds after the player the group comes.
    pub after_s: f32,
    /// How much of its hull the first ship and the last ship have left, from 0 to 1.
    pub hull: [f32; 2],
    pub count: u32,
    /// One of [`side`].
    pub side: u32,
    /// How many of the ships are out of action already.
    pub adrift: u32,
    /// The number of a row in `repute.2da`, or `NO_ID`.
    pub faction: u32,
    /// The number of the group that these ships attack from the beginning, or `NO_ID`. The first
    /// group is 0.
    pub attacks: u32,
}

impl GroupRow {
    /// `count` ships of the kind `ship` with the pilots `pilot`, with the usual values in
    /// everything else.
    pub const fn new(ship: u64, pilot: u64, count: u32) -> Self {
        Self {
            ship,
            pilot,
            formation: crate::campaign::name_number("kjk.vehicles:formation/arrowhead"),
            at: [2_000.0, 0.0, 0.0],
            facing_deg: 180.0,
            after_s: 0.0,
            hull: [1.0, 1.0],
            count,
            side: side::ENEMY,
            adrift: 0,
            faction: NO_ID,
            attacks: NO_ID,
        }
    }
}

/// The values of [`Visited::how`].
pub mod visited {
    /// The groups so far stay.
    pub const KEEP: u32 = 0;
    /// Nobody is there.
    pub const NOBODY: u32 = 1;
    /// The groups of the fight [`super::Visited::encounter`](super::Visited) are there.
    pub const RECORD: u32 = 2;
    /// The groups that follow are there.
    pub const GROUPS: u32 = 3;
}

/// The head of the answer of `kjk_space_encounter`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Visited {
    /// A record of the kind `encounter`, for [`visited::RECORD`].
    pub encounter: u64,
    /// One of [`visited`].
    pub how: u32,
    /// How many groups follow, for [`visited::GROUPS`].
    pub groups: u32,
}

/// A part of a galaxy that somebody comes to for the first time, or that a saved game has.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectorCtx {
    /// The record of the galaxy.
    pub galaxy: u64,
    /// The generator: `crate::interop::method` of its name in `mod.toml`.
    pub generator: u32,
    /// The version of the generator that the galaxy was made with.
    pub version: u32,
    /// The seed in the record of the galaxy.
    pub seed: u32,
    /// The sector. A sector is a cube of 100 light years.
    pub sector: [i32; 3],
    /// What the call before this one kept. It is 0 in the first call.
    pub cursor: [u8; 16],
}

/// The head of the answer of `kjk_space_generate`. The text follows.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SectorPart {
    /// What the next call gets.
    pub cursor: [u8; 16],
    /// How many bytes of text there are.
    pub bytes: u32,
    /// 1 when there has to be another call.
    pub more: u32,
}

/// How many kilometres a light year has.
pub const LIGHT_YEAR_KM: i64 = 9_460_730_472_581;
/// How many kilometres a sector is long, wide and high.
pub const SECTOR_KM: i64 = 100 * LIGHT_YEAR_KM;

/// Reads the arguments of `kjk_space_sensors`.
///
/// # Safety
/// The function got `input` and `output` from the host.
pub unsafe fn sensors<'a>(
    input: *const u8,
    output: *mut u8,
) -> Asked<'a, RowsCtx, LookRow, Reading> {
    // SAFETY: the caller keeps to what `asked` needs.
    unsafe { asked(input, output, |ctx: &RowsCtx| ctx.rows) }
}

/// Reads the arguments of `kjk_space_detail`. The answers are ranks.
///
/// # Safety
/// As in [`sensors`].
pub unsafe fn details<'a>(input: *const u8, output: *mut u8) -> Asked<'a, RowsCtx, DetailRow, f32> {
    // SAFETY: the caller keeps to what `asked` needs.
    unsafe { asked(input, output, |ctx: &RowsCtx| ctx.rows) }
}

/// Reads the arguments of `kjk_space_prices`. The answers are what one unit usually costs.
///
/// # Safety
/// As in [`sensors`].
pub unsafe fn prices<'a>(input: *const u8, output: *mut u8) -> Asked<'a, RowsCtx, GoodRow, u32> {
    // SAFETY: the caller keeps to what `asked` needs.
    unsafe { asked(input, output, |ctx: &RowsCtx| ctx.rows) }
}

/// Answers the question of a call of `kjk_space_travel`. Gives the result of the function.
///
/// # Safety
/// As in [`sensors`].
pub unsafe fn way(
    input: *const u8,
    output: *mut u8,
    answer: impl FnOnce(&TravelRow) -> Way,
) -> i32 {
    // SAFETY: the host wrote a row at `input`, and there is room for the answer at `output`. Both
    // are aligned.
    unsafe {
        let answer = answer(&*input.cast::<TravelRow>());
        output.cast::<Way>().write(answer);
    }
    0
}

/// The arguments of a call of `kjk_space_trade`.
pub struct Trader<'a> {
    pub ctx: TraderCtx,
    /// Where the trader can go.
    pub places: &'a [PlaceRow],
    shelves: &'a [ShelfRow],
    out: *mut Deal,
}

/// Reads the arguments of `kjk_space_trade`.
///
/// # Safety
/// As in [`sensors`].
pub unsafe fn trader<'a>(input: *const u8, output: *mut u8) -> Trader<'a> {
    // SAFETY: the host wrote the head, then the places and then the shelves, all aligned to 8
    // bytes.
    unsafe {
        let ctx = *input.cast::<TraderCtx>();
        let places = input.add(size_of::<TraderCtx>()).cast::<PlaceRow>();
        let shelves = places.add(ctx.places as usize).cast::<ShelfRow>();
        Trader {
            places: core::slice::from_raw_parts(places, ctx.places as usize),
            shelves: core::slice::from_raw_parts(shelves, ctx.shelves as usize),
            out: output.cast(),
            ctx,
        }
    }
}

impl<'a> Trader<'a> {
    /// What the market here has.
    pub fn here(&self) -> &'a [ShelfRow] {
        self.shelves.get(..self.ctx.here as usize).unwrap_or(&[])
    }

    /// What the market of `place` has.
    pub fn at(&self, place: &PlaceRow) -> &'a [ShelfRow] {
        let first = place.first as usize;
        let shelves = self.shelves.get(first..first + place.count as usize);
        shelves.unwrap_or(&[])
    }

    /// Says what the trader does next. Without a deal it stays. Gives the result of the
    /// function.
    pub fn answer(self, deal: Option<Deal>) -> i32 {
        // SAFETY: there is room for a deal at `out`, which is aligned.
        unsafe { self.out.write(deal.unwrap_or_else(Deal::default)) };
        0
    }
}

/// The arguments of a call of `kjk_space_encounter`.
pub struct Visit<'a> {
    pub ctx: VisitCtx,
    /// The groups so far.
    pub groups: &'a [GroupRow],
    out: *mut u8,
}

/// Reads the arguments of `kjk_space_encounter`.
///
/// # Safety
/// As in [`sensors`].
pub unsafe fn visit<'a>(input: *const u8, output: *mut u8) -> Visit<'a> {
    // SAFETY: the host wrote the head and then the groups, all aligned to 8 bytes.
    unsafe {
        let ctx = *input.cast::<VisitCtx>();
        let groups = input.add(size_of::<VisitCtx>()).cast::<GroupRow>();
        Visit {
            groups: core::slice::from_raw_parts(groups, ctx.groups as usize),
            out: output,
            ctx,
        }
    }
}

impl Visit<'_> {
    fn says(self, head: Visited) -> i32 {
        // SAFETY: there is room for the head at `out`, which is aligned.
        unsafe { self.out.cast::<Visited>().write(head) };
        0
    }

    /// The groups so far stay. Gives the result of the function, as the functions below do.
    pub fn keep(self) -> i32 {
        self.says(Visited::default())
    }

    /// Nobody is there.
    pub fn nobody(self) -> i32 {
        self.says(Visited {
            how: visited::NOBODY,
            ..Visited::default()
        })
    }

    /// The groups of `encounter`, a record of the kind `encounter`, are there.
    pub fn record(self, encounter: u64) -> i32 {
        self.says(Visited {
            how: visited::RECORD,
            encounter,
            groups: 0,
        })
    }

    /// These groups are there. Only the first [`MOST_GROUPS`] count.
    pub fn answer(self, groups: &[GroupRow]) -> i32 {
        let count = groups.len().min(MOST_GROUPS);
        // SAFETY: there is room for `MOST_GROUPS` groups after the head.
        unsafe {
            let rows = self.out.add(size_of::<Visited>()).cast::<GroupRow>();
            rows.copy_from_nonoverlapping(groups.as_ptr(), count);
        }
        self.says(Visited {
            how: visited::GROUPS,
            encounter: 0,
            groups: count as u32,
        })
    }
}

/// A call of `kjk_space_generate`. The text is written with `write!`. It is a record file as in
/// the folder `records` of a mod, without the line `schema`, and with a list of `[[records]]`.
/// The texts of all calls for a sector are put together before they are read.
///
/// A write that does not fit fails, and nothing of it counts when it is undone with
/// [`Self::back_to`]. So a mod writes one record at a time, and continues with the one that did not
/// fit in the next call.
pub struct Sector<'a> {
    pub ctx: SectorCtx,
    text: &'a mut [u8],
    used: usize,
    out: *mut SectorPart,
}

/// Reads the arguments of `kjk_space_generate`.
///
/// # Safety
/// As in [`sensors`].
pub unsafe fn sector<'a>(input: *const u8, output: *mut u8) -> Sector<'a> {
    // SAFETY: the host wrote the arguments, which are aligned, and `MOST_TEXT_OF_CALL` bytes
    // follow the head of the answer.
    unsafe {
        let text = output.add(size_of::<SectorPart>());
        Sector {
            ctx: *input.cast::<SectorCtx>(),
            text: core::slice::from_raw_parts_mut(text, MOST_TEXT_OF_CALL),
            used: 0,
            out: output.cast(),
        }
    }
}

impl Sector<'_> {
    /// How many bytes of text there are.
    pub fn used(&self) -> usize {
        self.used
    }

    /// Takes everything back that was written after there were `used` bytes.
    pub fn back_to(&mut self, used: usize) {
        self.used = self.used.min(used);
    }

    fn ends(self, cursor: [u8; 16], more: u32) -> i32 {
        let part = SectorPart {
            cursor,
            bytes: self.used as u32,
            more,
        };
        // SAFETY: there is room for the head at `out`, which is aligned.
        unsafe { self.out.write(part) };
        0
    }

    /// The sector is finished. Gives the result of the function.
    pub fn done(self) -> i32 {
        self.ends([0; 16], 0)
    }

    /// There has to be another call, which gets `cursor`. Gives the result of the function.
    pub fn more(self, cursor: [u8; 16]) -> i32 {
        self.ends(cursor, 1)
    }
}

impl core::fmt::Write for Sector<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.used + text.len();
        let room = self.text.get_mut(self.used..end).ok_or(core::fmt::Error)?;
        room.copy_from_slice(text.as_bytes());
        self.used = end;
        Ok(())
    }
}
