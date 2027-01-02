//! A generator for a galaxy that nobody made by hand.
//!
//! One sector gets between 2 and 14 star systems. There are fewer of them far
//! above and below the middle of the galaxy. Each system has a star, up to 8
//! planets with moons, and in three of ten systems a station. Lanes lead from
//! each system to the two nearest ones of its sector.
//!
//! A sector depends on the seed and its own place alone. Nothing that the
//! generator writes may change in a version that kjk was released with. A better
//! generator gets the next version and a file of its own.

use serde_json::{Value, json};
use space_api::{GeneratedRecord, SECTOR_KM, SystemGenerator};

/// The owner in the ids of the generated records.
const OWNER: &str = "kjk.space";

const LEAST_SYSTEMS: u32 = 2;
const MOST_SYSTEMS: u32 = 14;
/// So many systems fewer has a sector for each sector that it is away from the
/// middle plane of the galaxy.
const FEWER_PER_STEP: u32 = 3;
const MOST_PLANETS: u32 = 8;
const MOST_MOONS: u32 = 3;
/// The moons of a planet are this far apart, in kilometres, and the first one is
/// this far away.
const MOON_STEP_KM: [u32; 2] = [240_000, 400_000];
const MOON_RADIUS_KM: [u32; 2] = [400, 2_600];
/// The first moon takes this many days, and each further one this many more.
const MOON_DAYS: [u32; 2] = [10, 14];
/// A planet at this distance from a star like the sun takes a year.
const YEAR_AT: f64 = 150.0;
const DAYS_PER_YEAR: f64 = 365.0;
/// Of a hundred systems, this many have a station.
const STATIONS_PERCENT: u32 = 30;
/// How many lanes lead from a system to its neighbours.
const LANES: usize = 2;

const FIRST_SYLLABLES: [&str; 20] = [
    "Ar", "Bel", "Cor", "Dra", "El", "Fen", "Gar", "Hal", "Ith", "Jar", "Kel", "Lor", "Mar", "Nev",
    "Or", "Pra", "Quen", "Ras", "Sel", "Tor",
];
const MIDDLE_SYLLABLES: [&str; 12] = [
    "a", "e", "i", "o", "u", "ada", "eri", "ila", "ova", "umi", "anto", "essa",
];
const LAST_SYLLABLES: [&str; 14] = [
    "dan", "gar", "kesh", "lon", "mir", "nar", "phos", "ra", "ris", "sk", "th", "vane", "xis",
    "zan",
];
const NUMERALS: [&str; 8] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII"];
const LETTERS: [&str; 3] = ["a", "b", "c"];

/// A kind of star: how many of a hundred stars are of it, its radius in
/// kilometres, its light and its colour.
struct StarClass {
    percent: u32,
    radius_km: [u32; 2],
    light: f64,
    color: [f64; 3],
}

const STARS: [StarClass; 5] = [
    StarClass {
        percent: 42,
        radius_km: [150_000, 420_000],
        light: 0.6,
        color: [1.0, 0.62, 0.42],
    },
    StarClass {
        percent: 26,
        radius_km: [450_000, 660_000],
        light: 0.85,
        color: [1.0, 0.82, 0.62],
    },
    StarClass {
        percent: 18,
        radius_km: [640_000, 800_000],
        light: 1.0,
        color: [1.0, 0.95, 0.86],
    },
    StarClass {
        percent: 10,
        radius_km: [850_000, 1_300_000],
        light: 1.3,
        color: [0.9, 0.94, 1.0],
    },
    StarClass {
        percent: 4,
        radius_km: [1_500_000, 4_000_000],
        light: 1.7,
        color: [0.7, 0.8, 1.0],
    },
];

/// A kind of planet: its radius in kilometres, how high its air is, and its two
/// colours with the colour of its air.
struct PlanetClass {
    radius_km: [u32; 2],
    air_km: u32,
    colors: [[f64; 3]; 3],
}

const BARREN: PlanetClass = PlanetClass {
    radius_km: [1_800, 5_200],
    air_km: 0,
    colors: [[0.40, 0.36, 0.33], [0.26, 0.24, 0.23], [0.0; 3]],
};
const LAVA: PlanetClass = PlanetClass {
    radius_km: [2_400, 6_000],
    air_km: 60,
    colors: [[0.18, 0.13, 0.12], [0.82, 0.30, 0.09], [0.55, 0.28, 0.16]],
};
const DESERT: PlanetClass = PlanetClass {
    radius_km: [3_800, 7_400],
    air_km: 90,
    colors: [[0.72, 0.54, 0.32], [0.56, 0.38, 0.22], [0.78, 0.64, 0.48]],
};
const TEMPERATE: PlanetClass = PlanetClass {
    radius_km: [4_600, 8_200],
    air_km: 110,
    colors: [[0.10, 0.22, 0.42], [0.30, 0.38, 0.20], [0.35, 0.55, 0.95]],
};
const ICE: PlanetClass = PlanetClass {
    radius_km: [2_200, 7_000],
    air_km: 40,
    colors: [[0.78, 0.86, 0.92], [0.56, 0.68, 0.78], [0.70, 0.82, 0.95]],
};
const GIANT: PlanetClass = PlanetClass {
    radius_km: [24_000, 78_000],
    air_km: 900,
    colors: [[0.72, 0.56, 0.38], [0.86, 0.78, 0.64], [0.85, 0.72, 0.52]],
};

/// The kinds of planets near a star, at the distance where water stays liquid,
/// and far away.
const NEAR: [&PlanetClass; 3] = [&LAVA, &BARREN, &DESERT];
const MIDDLE: [&PlanetClass; 3] = [&TEMPERATE, &DESERT, &TEMPERATE];
const FAR: [&PlanetClass; 4] = [&GIANT, &ICE, &GIANT, &BARREN];

/// Up to this distance from a star of light 1 a planet is hot, in millions of
/// kilometres. The light of the star moves both limits.
const HOT_TO: f64 = 105.0;
const COLD_FROM: f64 = 260.0;

/// The first version of the generator.
pub struct FrontierV1;

impl SystemGenerator for FrontierV1 {
    fn id(&self) -> &'static str {
        "kjk.space:frontier"
    }

    fn version(&self) -> u32 {
        1
    }

    fn sector(&self, galaxy: &str, seed: u32, sector: [i32; 3]) -> Vec<GeneratedRecord> {
        let mut draw = Draw::new(seed, sector);
        let far = sector[2].unsigned_abs().min(MOST_SYSTEMS);
        let most = MOST_SYSTEMS.saturating_sub(far * FEWER_PER_STEP);
        let count = draw.between([LEAST_SYSTEMS, most.max(LEAST_SYSTEMS)]);
        let short = galaxy.rsplit_once('/').map_or(galaxy, |(_, name)| name);
        let [x, y, z] = sector;
        let mut out = Vec::new();
        let mut systems = Vec::new();
        for nth in 0..count {
            let key = format!("{short}_{x}_{y}_{z}_{nth}");
            let at = sector.map(|part| {
                // A system is at one of a thousand places along each side.
                i64::from(part) * SECTOR_KM + SECTOR_KM / 1000 * i64::from(draw.below(1000))
            });
            system(&mut draw, galaxy, &key, at, &mut out);
            systems.push((key, at));
        }
        lanes(&systems, &mut out);
        out
    }
}

/// The random numbers of this version (SplitMix64). They are written here and
/// not taken from the simulation, because the simulation's may change.
struct Draw(u64);

impl Draw {
    /// Two sectors beside each other have nothing in common.
    fn new(seed: u32, sector: [i32; 3]) -> Self {
        let mut draw = Self(u64::from(seed));
        for part in sector {
            draw.0 ^= u64::from(part as u32);
            draw.0 = draw.next();
        }
        draw
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `bound`.
    fn below(&mut self, bound: u32) -> u32 {
        (((self.next() >> 32) * u64::from(bound)) >> 32) as u32
    }

    /// A number between the two, or one of them.
    fn between(&mut self, [least, most]: [u32; 2]) -> u32 {
        least + self.below(most - least + 1)
    }

    fn one_of<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        &list[self.below(list.len() as u32) as usize]
    }

    fn name(&mut self) -> String {
        let first = self.one_of(&FIRST_SYLLABLES);
        let middle = self.one_of(&MIDDLE_SYLLABLES);
        let last = self.one_of(&LAST_SYLLABLES);
        format!("{first}{middle}{last}")
    }

    fn star(&mut self) -> &'static StarClass {
        let mut left = self.below(100);
        for class in &STARS {
            if left < class.percent {
                return class;
            }
            left -= class.percent;
        }
        &STARS[0]
    }
}

fn id(kind: &str, key: &str) -> String {
    format!("{OWNER}:{kind}/{key}")
}

fn record(kind: &str, key: &str, fields: Value) -> GeneratedRecord {
    GeneratedRecord {
        id: id(kind, key),
        fields,
    }
}

/// Writes the records of one system.
fn system(
    draw: &mut Draw,
    galaxy: &str,
    key: &str,
    galaxy_km: [i64; 3],
    out: &mut Vec<GeneratedRecord>,
) {
    let name = draw.name();
    let class = draw.star();
    let star = format!("{key}_sun");
    let radius_km = draw.between(class.radius_km);
    let haze = [[2, 17], [2, 15], [4, 23]].map(|range| f64::from(draw.between(range)) / 100.0);
    out.push(record(
        "system",
        key,
        json!({
            "name": name,
            "galaxy": galaxy,
            "galaxy_km": galaxy_km,
            "stars": [id("body", &star)],
            "look": id("look", key),
        }),
    ));
    let stars = draw.between([3_000, 8_000]);
    out.push(record(
        "look",
        key,
        json!({ "haze_color": haze, "stars": stars }),
    ));
    out.push(record(
        "look",
        &star,
        json!({ "color": class.color, "light": class.light }),
    ));
    out.push(record(
        "body",
        &star,
        json!({
            "name": name,
            "kind": "star",
            "radius_km": radius_km,
            "space_radius_km": radius_km * 12,
            "look": id("look", &star),
        }),
    ));

    let mut planets = Vec::new();
    // In millions of kilometres.
    let mut away = f64::from(draw.between([40, 80])) * class.light;
    for numeral in NUMERALS.iter().take(draw.below(MOST_PLANETS + 1) as usize) {
        let kinds: &[&PlanetClass] = if away < HOT_TO * class.light {
            &NEAR
        } else if away < COLD_FROM * class.light {
            &MIDDLE
        } else {
            &FAR
        };
        let kind = *draw.one_of(kinds);
        // Kepler's third law: the square of the years is the cube of the
        // distance.
        let share = away / YEAR_AT;
        let planet = Body {
            key: format!("{key}_{}", numeral.to_ascii_lowercase()),
            name: format!("{name} {numeral}"),
            kind: "planet",
            parent: &star,
            radius_km: draw.between(kind.radius_km),
            class: kind,
            orbit_km: away * 1_000_000.0,
            days: DAYS_PER_YEAR * share * share.sqrt(),
        };
        planet.write(draw, out);
        let moons = draw.below(MOST_MOONS + 1) as usize;
        let mut moon_km = 0;
        for (nth, letter) in LETTERS.iter().enumerate().take(moons) {
            moon_km += draw.between(MOON_STEP_KM);
            Body {
                key: format!("{}{letter}", planet.key),
                name: format!("{}{letter}", planet.name),
                kind: "moon",
                parent: &planet.key,
                radius_km: draw.between(MOON_RADIUS_KM),
                class: if draw.below(3) == 0 { &ICE } else { &BARREN },
                orbit_km: f64::from(moon_km),
                days: f64::from(MOON_DAYS[0] + MOON_DAYS[1] * nth as u32),
            }
            .write(draw, out);
        }
        planets.push((planet.key, planet.radius_km));
        // Each planet is between 1.4 and 2 times as far away as the one before.
        away *= f64::from(draw.between([140, 200])) / 100.0;
    }

    if !planets.is_empty() && draw.below(100) < STATIONS_PERCENT {
        let (planet, radius_km) = draw.one_of(&planets);
        out.push(record(
            "station",
            key,
            json!({
                "name": format!("{name} Station"),
                "parent": id("body", planet),
                "vehicle": "kjk.vehicles:vehicle/waystation",
                "orbit": {
                    "radius_km": radius_km * 3 / 2,
                    "period_days": 0.25,
                    "phase_deg": draw.below(360),
                },
            }),
        ));
    }
}

/// A planet or a moon.
struct Body<'a> {
    key: String,
    name: String,
    kind: &'a str,
    parent: &'a str,
    radius_km: u32,
    class: &'a PlanetClass,
    orbit_km: f64,
    days: f64,
}

impl Body<'_> {
    fn write(&self, draw: &mut Draw, out: &mut Vec<GeneratedRecord>) {
        let [color, second, air] = self.class.colors;
        // A moon is too light to keep any air.
        let air_km = if self.kind == "moon" {
            0
        } else {
            self.class.air_km
        };
        out.push(record(
            "look",
            &self.key,
            json!({
                "color": color,
                "second_color": second,
                "air_color": air,
                "air_km": air_km,
            }),
        ));
        out.push(record(
            "body",
            &self.key,
            json!({
                "name": self.name,
                "kind": self.kind,
                "parent": id("body", self.parent),
                "radius_km": self.radius_km,
                "space_radius_km": self.radius_km * 10,
                "orbit": {
                    "radius_km": self.orbit_km,
                    "period_days": self.days,
                    "phase_deg": draw.below(360),
                    "tilt_deg": draw.below(6),
                    "node_deg": draw.below(360),
                },
                "spin": { "period_h": draw.between([9, 60]), "tilt_deg": draw.below(30) },
                "look": id("look", &self.key),
            }),
        ));
    }
}

/// Joins each system with the nearest ones of its sector.
fn lanes(systems: &[(String, [i64; 3])], out: &mut Vec<GeneratedRecord>) {
    let mut joined = Vec::new();
    for (nth, (_, at)) in systems.iter().enumerate() {
        let mut near: Vec<(i128, usize)> = (systems.iter().enumerate())
            .filter(|(other, _)| *other != nth)
            .map(|(other, (_, to))| {
                let away = |axis: usize| i128::from(at[axis]) - i128::from(to[axis]);
                ((0..3).map(|axis| away(axis) * away(axis)).sum(), other)
            })
            .collect();
        near.sort_unstable();
        for (_, other) in near.into_iter().take(LANES) {
            joined.push((nth.min(other), nth.max(other)));
        }
    }
    joined.sort_unstable();
    joined.dedup();
    for (from, to) in joined {
        let ((from, _), (to, _)) = (&systems[from], &systems[to]);
        out.push(record(
            "lane",
            &format!(
                "{from}__{}",
                to.rsplit_once('_').map_or(to.as_str(), |(_, nth)| nth)
            ),
            json!({ "from": id("system", from), "to": id("system", to) }),
        ));
    }
}
