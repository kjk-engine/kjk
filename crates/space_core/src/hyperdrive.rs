//! Flying fast through a star system, and jumping to another one.
//!
//! On a long flight a ship is slower the closer it is to something, so that it neither
//! shoots past its goal nor flies into it. It gets a share of the way to the nearest
//! surface behind it in each second. Close to a surface that is no more than an ordinary
//! flight, and the ship returns to its usual speed.
//!
//! A jump cannot begin close to a body, because of its gravity. How long it takes depends on
//! the way in light years and on the ship's drive. A lane can make it shorter or longer, and
//! it can be dangerous.

use sim_core::math::{fclamp, fmax};
use sim_core::{InternId, SimRng};
use space_api::records::LaneKind;
use space_api::{Arrival, Cruising, Departure, JumpPlan, Refusal, Spot, Stage, TravelRules};
use vehicle_api::ModelKey;

/// The most parts that a jump can have.
const MOST_STAGES: f32 = 100.0;

const KEYS: [ModelKey; 23] = [
    ModelKey::with(
        "charge_s",
        6.0,
        [0.0, 600.0],
        "How long the drive charges before a jump, in seconds.",
    ),
    ModelKey::with(
        "least_s",
        15.0,
        [0.1, 3_600.0],
        "How long a jump takes at least, in seconds.",
    ),
    ModelKey::with(
        "most_s",
        90.0,
        [0.1, 86_400.0],
        "How long a jump takes at most, in seconds.",
    ),
    ModelKey::with(
        "light_years_per_s",
        600.0,
        [0.001, 1.0e9],
        "How far a ship comes in a second of its jump, in light years.",
    ),
    ModelKey::with(
        "range_light_years",
        0.0,
        [0.0, 1.0e9],
        "How far a ship can jump at most, in light years. With 0 it can jump to every system.",
    ),
    ModelKey::with(
        "well_radii",
        0.5,
        [0.0, 1_000.0],
        "How far a ship has to be from the surface of a body before it can jump, in radii of the body.",
    ),
    ModelKey::with(
        "well_km",
        5.0,
        [0.0, 1.0e9],
        "How far a ship has to be from every body and every station before it can jump, in kilometres.",
    ),
    ModelKey::with(
        "lanes_only",
        0.0,
        [0.0, 1.0],
        "With 1 a ship can only jump to a system that a lane leads to.",
    ),
    ModelKey::with(
        "gate_km",
        50.0,
        [0.0, 1.0e9],
        "How close a ship has to be to the beginning of a lane of the kind `gate`, in kilometres.",
    ),
    ModelKey::with(
        "stages",
        3.0,
        [0.0, MOST_STAGES],
        "How often something can pull a ship out of its jump.",
    ),
    ModelKey::with(
        "danger_thousandths",
        0.0,
        [0.0, 1_000.0],
        "How likely that is each time, in thousandths. The danger of the lane comes on top.",
    ),
    ModelKey::with(
        "cruise_charge_s",
        4.0,
        [0.0, 600.0],
        "How long the engines charge before a fast flight through the star system, in seconds.",
    ),
    ModelKey::with(
        "cruise_most_km_s",
        30_000_000.0,
        [0.1, 1.0e9],
        "How fast a ship is at most on such a flight, in kilometres per second.",
    ),
    ModelKey::with(
        "cruise_least_m_s",
        1_000.0,
        [1.0, 1.0e9],
        "A ship that would be slower than this so close to something returns to its usual speed. The number is in metres per second.",
    ),
    ModelKey::with(
        "cruise_share_per_s",
        0.3,
        [0.001, 10.0],
        "The share of the way to the nearest surface that a ship flies in a second.",
    ),
    ModelKey::with(
        "cruise_settle_s",
        1.0,
        [0.01, 60.0],
        "How long a ship takes to get close to another speed on such a flight, in seconds.",
    ),
    ModelKey::with(
        "arrive_km",
        15.0,
        [0.1, 1.0e9],
        "How far from the surface of a body or from a station a ship comes out at least, in kilometres.",
    ),
    ModelKey::with(
        "arrive_radii",
        0.1,
        [0.0, 1_000.0],
        "How far from the surface of a body a ship comes out at least, in radii of the body.",
    ),
    ModelKey::with(
        "land_km",
        100.0,
        [0.0, 1.0e9],
        "How close to the surface of a body or to a station a ship has to be before it can land there, in kilometres. A body with `land_radii` can allow more.",
    ),
    ModelKey::with(
        "land_radii",
        0.25,
        [0.0, 1_000.0],
        "How close to the surface of a body a ship has to be before it can land there, in radii of the body.",
    ),
    ModelKey::with(
        "land_charge_s",
        2.0,
        [0.0, 600.0],
        "How long a ship prepares before it flies down to an area, in seconds.",
    ),
    ModelKey::with(
        "launch_charge_s",
        4.0,
        [0.0, 600.0],
        "How long a ship prepares before it leaves an area for space, in seconds.",
    ),
    ModelKey::with(
        "range_by_drive",
        0.0,
        [0.0, 1.0],
        "With 1 a ship can jump as far as `range_light_years` divided by the number `jump_drive` of its drive.",
    ),
];

/// A drive counts at least as this much for the range, so that no range is without end.
const LEAST_DRIVE: f32 = 0.01;

/// The numbers of a record, by their names.
struct Numbers<'n>(&'n [f32]);

impl Numbers<'_> {
    fn charge_ms(&self) -> u32 {
        ms(self.0[0])
    }
    /// The shortest and the longest jump, in seconds.
    fn times_s(&self) -> [f32; 2] {
        [self.0[1], fmax(self.0[1], self.0[2])]
    }
    fn light_years_per_s(&self) -> f32 {
        self.0[3]
    }
    /// How far a ship with this drive can jump, in light years. With 0 there is no limit.
    fn range(&self, drive: f32) -> f32 {
        match self.0[22] >= 0.5 {
            true => self.0[4] / fmax(drive, LEAST_DRIVE),
            false => self.0[4],
        }
    }
    fn well_radii(&self) -> f64 {
        f64::from(self.0[5])
    }
    fn well_m(&self) -> f64 {
        f64::from(self.0[6]) * 1_000.0
    }
    fn lanes_only(&self) -> bool {
        self.0[7] >= 0.5
    }
    fn gate_m(&self) -> f64 {
        f64::from(self.0[8]) * 1_000.0
    }
    fn stages(&self) -> u8 {
        self.0[9] as u8
    }
    fn danger(&self) -> f32 {
        self.0[10]
    }
    fn cruise_charge_ms(&self) -> u32 {
        ms(self.0[11])
    }
    fn cruise_most_m_s(&self) -> f64 {
        f64::from(self.0[12]) * 1_000.0
    }
    fn cruise_least_m_s(&self) -> f64 {
        f64::from(self.0[13])
    }
    fn cruise_share(&self) -> f64 {
        f64::from(self.0[14])
    }
    fn cruise_settle_s(&self) -> f32 {
        self.0[15]
    }
    fn arrive_m(&self) -> f64 {
        f64::from(self.0[16]) * 1_000.0
    }
    fn arrive_radii(&self) -> f64 {
        f64::from(self.0[17])
    }
    fn land_m(&self) -> f64 {
        f64::from(self.0[18]) * 1_000.0
    }
    fn land_radii(&self) -> f64 {
        f64::from(self.0[19])
    }
    fn land_charge_ms(&self) -> u32 {
        ms(self.0[20])
    }
    fn launch_charge_ms(&self) -> u32 {
        ms(self.0[21])
    }
}

fn ms(seconds: f32) -> u32 {
    (seconds * 1_000.0) as u32
}

/// The usual rules of kjk. The records of the kind `travel` name them `hyperdrive`.
pub struct Hyperdrive;

impl Hyperdrive {
    /// Whether the ship is far enough from everything to jump.
    fn is_free(numbers: &Numbers<'_>, ask: &Departure<'_>) -> Result<(), Refusal> {
        let Spot::In { system, at_mm } = ask.from else {
            return Ok(());
        };
        let here = Cruising {
            catalog: ask.catalog,
            ship: ask.ship,
            galaxy_ms: ask.galaxy_ms,
            system,
            at_mm,
            target: None,
        };
        let places = ask.catalog.system(system).map(|system| &system.places);
        for place in places.into_iter().flatten() {
            let Some(away_m) = here.away_m(*place) else {
                continue;
            };
            let radius_m = ask.catalog.radius_mm(*place) as f64 / 1_000.0;
            let well_m = radius_m * numbers.well_radii();
            if away_m < well_m || away_m < numbers.well_m() {
                return Err(Refusal::TooClose(*place));
            }
        }
        Ok(())
    }

    /// Whether the ship is at the beginning of a gate.
    fn is_at_gate(numbers: &Numbers<'_>, ask: &Departure<'_>) -> bool {
        let Some((Spot::In { system, at_mm }, lane)) = ask.lane().map(|lane| (ask.from, lane))
        else {
            return false;
        };
        let here = Cruising {
            catalog: ask.catalog,
            ship: ask.ship,
            galaxy_ms: ask.galaxy_ms,
            system,
            at_mm,
            target: None,
        };
        let end = match lane.systems[0] == system {
            true => &lane.record.from,
            false => &lane.record.to,
        };
        let end = InternId::of(end);
        // A gate that names only a system can be used everywhere in it.
        (here.away_m(end)).is_none_or(|away_m| away_m <= numbers.gate_m())
    }
}

impl TravelRules for Hyperdrive {
    fn id(&self) -> &'static str {
        "hyperdrive"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &KEYS
    }

    fn plans(&self, numbers: &[f32], ask: &Departure<'_>) -> Result<JumpPlan, Refusal> {
        let numbers = Numbers(numbers);
        let light_years = ask.light_years().ok_or(Refusal::NoSuchPlace)?;
        let there = ask.catalog.place(ask.to).map(|place| place.system);
        if let Spot::In { system, .. } = ask.from
            && there == Some(system)
        {
            return Err(Refusal::NoSuchPlace);
        }
        let lane = ask.lane();
        let kind = lane.map(|lane| lane.record.kind);
        let range = numbers.range(ask.drive);
        let is_far = range > 0.0 && light_years > f64::from(range);
        // A ship that was pulled out of a jump goes on where it is.
        let is_on_way = matches!(ask.from, Spot::Between(_));
        let is_out_of_reach = match kind {
            // A gate and a lane bring a ship farther than its drive does.
            Some(LaneKind::Gate | LaneKind::Lane) => false,
            Some(LaneKind::Route) => is_far,
            None => !is_on_way && (numbers.lanes_only() || is_far),
        };
        if is_out_of_reach {
            return Err(Refusal::NoWay);
        }
        if kind == Some(LaneKind::Gate) {
            // The gate is a station. A ship flies up to it and not away from it.
            if !Self::is_at_gate(&numbers, ask) {
                return Err(Refusal::NoWay);
            }
        } else {
            Self::is_free(&numbers, ask)?;
        }
        let [least, most] = numbers.times_s();
        let way_s = light_years as f32 / numbers.light_years_per_s();
        let own_s = fclamp(way_s * ask.drive, least, most);
        let jump_s = match lane.map(|lane| lane.record.time_s) {
            Some(time_s) if time_s > 0 => time_s as f32,
            _ => own_s,
        };
        Ok(JumpPlan {
            charge_ms: numbers.charge_ms(),
            jump_ms: ms(jump_s),
            stages: numbers.stages(),
        })
    }

    fn goes_on(&self, numbers: &[f32], stage: &Stage<'_>, rng: &mut SimRng) -> bool {
        let lane = stage.jump.lane();
        let lane = lane.map_or(0.0, |lane| f32::from(lane.record.danger_thousandths));
        rng.below(1_000) as f32 >= Numbers(numbers).danger() + lane
    }

    fn cruise_charge_ms(&self, numbers: &[f32]) -> u32 {
        Numbers(numbers).cruise_charge_ms()
    }

    fn cruise_m_s(&self, numbers: &[f32], ship: &Cruising<'_>) -> Option<f64> {
        let numbers = Numbers(numbers);
        let most = numbers.cruise_most_m_s();
        let Some((away_m, _)) = ship.nearest() else {
            return Some(most);
        };
        let speed = away_m * numbers.cruise_share();
        (speed >= numbers.cruise_least_m_s()).then_some(if speed < most { speed } else { most })
    }

    fn cruise_settle_s(&self, numbers: &[f32]) -> f32 {
        Numbers(numbers).cruise_settle_s()
    }

    fn arrives_m(&self, numbers: &[f32], ask: &Arrival<'_>) -> f64 {
        let poi = ask.catalog.poi(ask.at);
        if let Some(own_km) = poi.and_then(|poi| poi.record.arrive_km) {
            return own_km * 1_000.0;
        }
        let numbers = Numbers(numbers);
        let radius_m = ask.catalog.radius_mm(ask.at) as f64 / 1_000.0;
        let own = radius_m * numbers.arrive_radii();
        let least = numbers.arrive_m();
        if own > least { own } else { least }
    }

    fn waits(&self, _: &[f32], ask: &Arrival<'_>) -> bool {
        ask.ships_there >= ask.most_ships
    }

    fn lands(&self, numbers: &[f32], ship: &Cruising<'_>, of: InternId) -> Result<u32, Refusal> {
        let numbers = Numbers(numbers);
        let away_m = ship.away_m(of).ok_or(Refusal::NoSuchPlace)?;
        let radius_m = ship.catalog.radius_mm(of) as f64 / 1_000.0;
        let own_m = radius_m * numbers.land_radii();
        if away_m > own_m && away_m > numbers.land_m() {
            return Err(Refusal::TooFar(of));
        }
        Ok(numbers.land_charge_ms())
    }

    fn launch_ms(&self, numbers: &[f32]) -> u32 {
        Numbers(numbers).launch_charge_ms()
    }
}
