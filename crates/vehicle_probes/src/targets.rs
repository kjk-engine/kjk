//! What the program `targets` in `examples` measures besides whole battles: the time of one
//! vehicle, the memory of a ship and a galaxy that somebody wrote by hand.

use std::fmt::Write as _;
use std::time::Instant;

use sim::probe::check;
use sim_core::{InternId, Medium};
use sim_world::craft::{
    CraftBody, CraftPilot, CraftStats, CraftSystems, FittedPart, SeatState, Seats,
};
use space_api::UniverseCatalog;

use crate::traffic::catalogs_with;
use crate::{COURIER, vehicles};

/// How long one tick of each vehicle of kjk takes in the handling model alone, in
/// microseconds, by its name and the medium. Each one drives for `steps` ticks.
pub fn handling_us(steps: u32) -> Result<Vec<(String, f64)>, String> {
    let catalog = vehicles()?;
    let mut all = Vec::new();
    for vehicle in catalog.vehicles() {
        for (medium, word) in [
            (Medium::Air, "air"),
            (Medium::Vacuum, "space"),
            (Medium::Water, "water"),
        ] {
            let start = Instant::now();
            let Some(speed) = vehicle_api::drive(&catalog, vehicle, medium, steps) else {
                continue;
            };
            std::hint::black_box(speed);
            let took = start.elapsed().as_secs_f64() * 1e6 / f64::from(steps.max(1));
            let name = vehicle.name.rsplit('/').next().unwrap_or(&vehicle.name);
            all.push((format!("{name}, {word}"), took));
        }
    }
    Ok(all)
}

/// The memory that a ship takes in the simulation, in bytes.
#[derive(Debug, Clone, Copy)]
pub struct Memory {
    /// Everything but the list of its parts.
    pub ship: usize,
    /// One fitted part.
    pub part: usize,
    pub parts: usize,
}

/// The memory of a courier that an AI pilot flies.
pub fn memory() -> Result<Memory, String> {
    let catalog = vehicles()?;
    let courier = (catalog.vehicle(InternId::of(COURIER))).ok_or("there is no courier")?;
    let own = [
        size_of::<CraftBody>(),
        size_of::<CraftSystems>(),
        size_of::<CraftStats>(),
        size_of::<CraftPilot>(),
        size_of::<Seats>(),
        courier.seats.len() * size_of::<SeatState>(),
    ];
    Ok(Memory {
        ship: own.iter().sum(),
        part: size_of::<FittedPart>(),
        parts: courier.hardpoints.len(),
    })
}

/// The most memory of a ship without its parts, in bytes.
const MOST_BYTES: usize = 1_024;

/// The most memory of one fitted part, in bytes.
const MOST_BYTES_OF_PART: usize = 32;

pub(crate) fn ship_is_small() -> Result<String, String> {
    let Memory { ship, part, parts } = memory()?;
    check(
        ship <= MOST_BYTES && part <= MOST_BYTES_OF_PART,
        format!("a courier takes {ship} bytes and {part} more for each of its {parts} parts"),
    )
}

/// The records of `count` star systems like those of KOTOR. Each one has a star, four planets
/// and two moons.
fn many_systems(count: usize) -> String {
    let mut text = "schema = 1\n".to_string();
    for nth in 0..count {
        let place = nth as i64 * 40_000_000_000_000;
        let mut body = |name: &str, kind: &str, more: &str| {
            let _ = write!(
                text,
                "\n[[records]]\nrecord = \"probe.trade:body/s{nth}_{name}\"\n[records.fields]\nname = \"Body {name} of {nth}\"\nkind = \"{kind}\"\n{more}"
            );
        };
        body("sun", "star", "radius_km = 640_000\n");
        for planet in 1..=4 {
            let parent = format!(
                "parent = \"probe.trade:body/s{nth}_sun\"\nradius_km = 6_000\nspace_radius_km = 60_000\norbit = {{ radius_km = {}, period_days = {}, phase_deg = 40 }}\nspin = {{ period_h = 27 }}\n",
                planet * 90_000_000,
                planet * 180
            );
            body(&format!("p{planet}"), "planet", &parent);
        }
        for moon in 1..=2 {
            let parent = format!(
                "parent = \"probe.trade:body/s{nth}_p{moon}\"\nradius_km = 1_500\nspace_radius_km = 8_000\norbit = {{ radius_km = 290_000, period_days = 21, phase_deg = 205 }}\n"
            );
            body(&format!("m{moon}"), "moon", &parent);
        }
        let _ = write!(
            text,
            "\n[[records]]\nrecord = \"probe.trade:system/s{nth}\"\n[records.fields]\nname = \"System {nth}\"\ngalaxy_km = [{place}, {}, 0]\nstars = [\"probe.trade:body/s{nth}_sun\"]\n",
            (nth % 40) as i64 * 90_000_000_000_000
        );
    }
    text
}

/// A catalogue with kjk's own systems and `count` more.
pub fn galaxy_of(count: usize) -> Result<UniverseCatalog, String> {
    let more = match count {
        0 => String::new(),
        count => many_systems(count),
    };
    Ok(catalogs_with(&more, |_| Ok(()))?.1)
}
