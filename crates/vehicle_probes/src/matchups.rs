//! Fights between two groups of ships with AI pilots, from the start to the end.
//!
//! The program `matchups` in `examples` runs many of them on all cores of the computer.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sim::fight_groups::{self, Course, Fate, Group};
use sim_core::InternId;
use sim_world::craft::Cargo;
use vehicle_api::VehicleCatalog;

use crate::checked;

/// The ships of the fights that no record of kjk has.
pub const SHIPS: &str = r#"
schema = 1

[[records]]
record = "probe.fights:vehicle/fighter"
[records.fields]
name = "Fighter"
mass_kg = 6000
hull = [{ at = [0.0, 0.0, 0.0], half = [6.0, 5.0, 2.0] }]
tuning = { vacuum = "probe.fights:handling/fighter" }
hull_points = 400
signature = 0.8
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.4]
channels = ["flight", "weapon.0"]
[records.fields.hardpoints.gun]
kinds = ["weapon"]
at = [5.0, 0.0, -0.5]
half = [0.8, 0.2, 0.2]
[records.fields.loadout]
gun = "kjk.vehicles:part/light_laser_cannon"

[[records]]
record = "probe.fights:handling/fighter"
[records.fields]
model = "space"
top_speed_m_s = 160.0
boost_speed_m_s = 240.0
reverse_speed_m_s = 20.0
strafe_speed_m_s = 40.0
accel_m_s2 = 50.0
brake_m_s2 = 50.0
strafe_accel_m_s2 = 30.0
pitch_deg_s = 70.0
yaw_deg_s = 50.0
roll_deg_s = 120.0
turn_response_hz = 3.0
assist = "velocity"

[[records]]
record = "probe.fights:pilot/poor"
[records.fields]
model = "fighter"
sight_m = 8000.0
reaction_ms = 700
aim_error_deg = 1.6
turn_share = 0.6
fire_angle_deg = 3.0
fire_range_share = 0.9
break_m = 150.0
break_ms = 4000
chase_m = 450.0
"#;

/// The ships of one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band {
    /// A vehicle or a loadout.
    pub ship: &'static str,
    pub pilot: &'static str,
    pub count: u8,
}

/// Two groups that meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matchup {
    pub name: &'static str,
    pub sides: [Band; 2],
}

const FIGHTER: &str = "probe.fights:vehicle/fighter";
const COURIER: &str = crate::COURIER;
const REGULAR: &str = "kjk.vehicles:pilot/regular";
const POOR: &str = "probe.fights:pilot/poor";

const fn band(count: u8, ship: &'static str, pilot: &'static str) -> Band {
    Band { ship, pilot, count }
}

/// The fights that are compared.
pub const MATCHUPS: [Matchup; 6] = [
    Matchup {
        name: "3 fighters against 2",
        sides: [band(3, FIGHTER, REGULAR), band(2, FIGHTER, REGULAR)],
    },
    Matchup {
        name: "2 fighters against 2 with poor pilots",
        sides: [band(2, FIGHTER, REGULAR), band(2, FIGHTER, POOR)],
    },
    Matchup {
        name: "a courier against 4 fighters",
        sides: [band(1, COURIER, REGULAR), band(4, FIGHTER, REGULAR)],
    },
    Matchup {
        name: "a courier against 6 fighters with poor pilots",
        sides: [band(1, COURIER, REGULAR), band(6, FIGHTER, POOR)],
    },
    Matchup {
        name: "2 couriers against 2 with poor pilots",
        sides: [band(2, COURIER, REGULAR), band(2, COURIER, POOR)],
    },
    Matchup {
        name: "a freighter against 5 fighters",
        sides: [
            band(1, "kjk.vehicles:vehicle/freighter", REGULAR),
            band(5, FIGHTER, REGULAR),
        ],
    },
];

/// A fight that is not over after so many seconds has no winner.
pub const LONGEST_S: u32 = 900;

/// The vehicles of kjk and those of the fights.
pub fn catalog() -> Result<Arc<VehicleCatalog>, String> {
    let own = record::parse_record_toml(SHIPS, "fights.rec.toml").map_err(|e| e.to_string())?;
    let records = vehicle_builtin::records()?.with(&[("probe.fights".to_string(), own)])?;
    Ok(Arc::new(checked(&records)?))
}

/// The groups of `matchup`.
fn groups(matchup: &Matchup) -> [Group; 2] {
    matchup.sides.map(|band| Group {
        ship: InternId::of(band.ship),
        pilot: InternId::of(band.pilot),
        count: band.count,
        cargo: Cargo::None,
    })
}

/// What many fights had in common.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub fights: usize,
    /// The share that each side won.
    pub won: [f64; 2],
    pub seconds: f64,
    /// The share of the hull that the ships of the winner have left on average, with those
    /// that are out of action.
    pub hull: [f64; 2],
    /// The share of the ships of each side that fled, and of those that surrendered.
    pub fled: [f64; 2],
    pub yielded: [f64; 2],
    /// How many points the shots of a ship take away in each second of an attack: while
    /// nobody attacks it, and while somebody does.
    pub per_s: [[f64; 2]; 2],
}

impl Summary {
    pub fn of(courses: &[Course]) -> Self {
        let mut sum = Self {
            fights: courses.len(),
            ..Self::default()
        };
        let mut attacks = [[0.0; 2]; 2];
        for course in courses {
            sum.seconds += f64::from(course.seconds);
            for side in [0, 1] {
                let ships = &course.ships[side];
                let share = |fate: Fate| {
                    let count = ships.iter().filter(|ship| ship.fate == fate).count();
                    count as f64 / ships.len() as f64
                };
                sum.fled[side] += share(Fate::Fled);
                sum.yielded[side] += share(Fate::Surrendered);
                for hunted in [0, 1] {
                    attacks[side][hunted] += f64::from(course.attacks_s[side][hunted]);
                }
                if course.won == Some(side) {
                    let hull: f32 = ships.iter().map(|ship| ship.hull).sum();
                    sum.won[side] += 1.0;
                    sum.hull[side] += f64::from(hull) / ships.len() as f64;
                }
            }
            for strike in &course.strikes {
                let hunted = usize::from(strike.is_hunted);
                sum.per_s[strike.from.0][hunted] += f64::from(strike.damage);
            }
        }
        let count = courses.len().max(1) as f64;
        for side in [0, 1] {
            sum.hull[side] /= sum.won[side].max(1.0);
            sum.won[side] /= count;
            sum.fled[side] /= count;
            sum.yielded[side] /= count;
            for hunted in [0, 1] {
                sum.per_s[side][hunted] /= attacks[side][hunted].max(1.0);
            }
        }
        sum.seconds /= count;
        sum
    }
}

/// Runs `count` fights on `threads` threads, the first one with the seed `from`.
pub fn many(
    catalog: &Arc<VehicleCatalog>,
    matchup: &Matchup,
    (from, count): (u64, u64),
    threads: u64,
) -> Result<Vec<Course>, String> {
    let next = AtomicU64::new(0);
    let groups = groups(matchup);
    let run_some = || {
        let mut found = Vec::new();
        loop {
            let nth = next.fetch_add(1, Ordering::Relaxed);
            if nth >= count {
                return Ok::<_, String>(found);
            }
            let course = fight_groups::run(catalog, &groups, from + nth, LONGEST_S)?;
            found.push((nth, course));
        }
    };
    let mut all = Vec::new();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(run_some)).collect();
        for worker in workers {
            all.extend(worker.join().map_err(|_| "a thread has ended early")??);
        }
        Ok::<(), String>(())
    })?;
    all.sort_by_key(|(nth, _)| *nth);
    Ok(all.into_iter().map(|(_, course)| course).collect())
}
