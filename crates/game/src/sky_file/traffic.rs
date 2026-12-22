//! The ships of a sky file: its `[[ship]]` kinds and its `[[lane]]` paths
//! (`docs/SKY.md`). They only decorate, so the simulation never sees them.

use bevy::math::{Quat, Vec3};
use toml_edit::{Item, Table};

use super::flight::Flight;
use super::{Keys, colour, names, numbers, tables};

/// The most ships one lane may have.
pub const MOST_SHIPS: usize = 256;

/// The glow that stands for a ship too far away, or too dark, to be seen.
#[derive(Clone, Debug, PartialEq)]
pub struct Streak {
    /// In metres.
    pub length: f64,
    pub width: f64,
    pub colour: [f64; 3],
    pub alpha: f64,
}

/// What a ship leaves behind it in the air: a thin ribbon along the way it
/// has flown.
#[derive(Clone, Debug, PartialEq)]
pub struct Trail {
    /// In metres: how far it reaches behind the ship, and how wide it is at
    /// the ship and at its end.
    pub length: f64,
    pub width: f64,
    pub end_width: f64,
    /// How far behind the hull it starts, in metres.
    pub gap: f64,
    /// How early it widens and how early it fades, as powers of the way to
    /// its end. 1 is even. A small `spread` widens it at once, and a large
    /// `fade` takes it away at once.
    pub spread: f64,
    pub fade: f64,
    /// How far the wind has bent it at its end, in metres for each metre a
    /// second of wind.
    pub waver: f64,
    /// How much light its middle takes on right behind the ship.
    pub density: f64,
    /// The share of each colour that it scatters.
    pub colour: [f64; 3],
}

/// What flies on a lane: a model, a streak, or a model that turns into a
/// streak.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    pub name: String,
    /// A model's name in the mod's `ships` folder, or meshes of a room of the
    /// game as `room/node+node`, placed around the first node.
    pub model: Option<String>,
    pub streak: Option<Streak>,
    /// How far away, in metres, the model has become its streak. 0 keeps the
    /// model at every distance.
    pub streak_from_m: f64,
    /// Whether the streak is shown at night at every distance.
    pub streak_at_night: bool,
    pub size: f64,
    pub trail: Option<Trail>,
    /// How strongly its metal reflects the sky and flashes in the suns. 0 is a
    /// dull ship, and 1 is bare metal.
    pub glint: f64,
}

/// A place of a path, in game space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    pub at: [f64; 3],
    /// When a ship is there, in seconds from the path's start.
    pub time: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Path {
    /// With times of their own, straight from stop to stop. Otherwise the stops
    /// are the corners of a flight (`Lane::flight`). `turns` has one turn (x, y, z, w) for each
    /// stop, or none when the ships face the way they fly.
    Stops {
        stops: Vec<Stop>,
        turns: Vec<[f64; 4]>,
    },
    Ellipse {
        centre: [f64; 3],
        radius_x: f64,
        radius_y: f64,
    },
}

/// How much one ship of a lane differs from the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Variation {
    /// As shares: of the gap between two ships, of the ellipse's radius, of
    /// the speed, and of the size.
    pub spacing: f64,
    pub radius: f64,
    pub speed: f64,
    pub size: f64,
    /// In metres, from the lowest ship to the highest.
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub name: String,
    pub path: Path,
    /// The kinds that take turns on it, by their place in `Traffic::kinds`.
    pub kinds: Vec<usize>,
    pub count: usize,
    /// In metres a second. Below 0 the ships fly the other way. A path whose
    /// stops have times of their own takes it as a factor of them.
    pub speed: f64,
    /// Whether the path's stops had times of their own.
    pub timed: bool,
    /// Added to the path's height, in metres.
    pub height: f64,
    pub variation: Variation,
    /// The flight over the stops of a path without times and turns.
    pub flight: Option<Flight>,
    /// How far a ship may lean into a turn, in degrees.
    pub bank_deg: f64,
    /// How long no ship of the lane is in the air after each flight, and how
    /// late its first one starts, in seconds.
    pub rest_s: f64,
    pub delay_s: f64,
    /// Over how many metres a ship comes out of the haze at the start of an
    /// open flight, and goes into it at the end.
    pub fade_m: f64,
    pub fade_end_m: f64,
    /// Whether any ship flies on it.
    pub on: bool,
    /// How many ships fly together, and how far apart, in metres.
    pub wing: usize,
    pub wing_gap_m: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Traffic {
    pub kinds: Vec<Kind>,
    pub lanes: Vec<Lane>,
}

/// Where a ship is, in game space, and how it is turned. A model's front is +Y.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub at: Vec3,
    pub turn: Quat,
    /// How much of it is there, from 0 to 1.
    pub there: f32,
}

fn vec3(at: [f64; 3]) -> Vec3 {
    Vec3::from_array(at.map(|part| part as f32))
}

/// The turn that looks along `way` with its wings level.
fn facing(way: Vec3) -> Quat {
    let front = way.normalize_or(Vec3::Y);
    let right = front.cross(Vec3::Z).normalize_or(Vec3::X);
    Quat::from_mat3(&bevy::math::Mat3::from_cols(
        right,
        front,
        right.cross(front),
    ))
}

impl Lane {
    /// How many ships fly on it, with those of every group.
    pub fn ships(&self) -> usize {
        if self.on { self.count * self.wing } else { 0 }
    }

    /// How long a ship is in the air on one round, in seconds.
    pub fn flight_s(&self) -> f64 {
        (self.flight.as_ref()).map_or_else(|| self.round_s(), |flight| flight.seconds().into())
    }

    /// How much of a ship is there `metres` along its flight, from 0 to 1.
    pub fn there(&self, metres: f32) -> f32 {
        let Some(flight) = self.flight.as_ref().filter(|_| !self.closes()) else {
            return 1.0;
        };
        let share = |metres: f32, over: f64| metres / (over as f32).max(1.0);
        let part = share(metres, self.fade_m)
            .min(share(flight.length() - metres, self.fade_end_m))
            .clamp(0.0, 1.0);
        part * part * (3.0 - 2.0 * part)
    }

    /// How long one round of the path takes, in seconds, with the rest after
    /// it.
    pub fn round_s(&self) -> f64 {
        if let Some(flight) = &self.flight {
            return f64::from(flight.seconds()) + self.rest_s;
        }
        match &self.path {
            Path::Stops { stops, .. } => {
                let last = stops.last().map_or(0.0, |stop| stop.time);
                last / self.speed.abs().max(1e-6)
            }
            Path::Ellipse {
                radius_x, radius_y, ..
            } => {
                let mean = 0.5 * (radius_x.abs() + radius_y.abs());
                std::f64::consts::TAU * mean.max(10.0) / self.speed.abs().max(1e-6)
            }
        }
    }

    /// How long the path is, in metres.
    pub fn metres(&self) -> f64 {
        if let Some(flight) = &self.flight {
            return flight.length().into();
        }
        match &self.path {
            Path::Stops { stops, .. } => (stops.windows(2))
                .map(|pair| f64::from(vec3(pair[0].at).distance(vec3(pair[1].at))))
                .sum(),
            Path::Ellipse {
                radius_x, radius_y, ..
            } => std::f64::consts::PI * (radius_x.abs() + radius_y.abs()),
        }
    }

    /// Whether the path ends where it starts, so a ship flies on at its end.
    pub fn closes(&self) -> bool {
        match &self.path {
            Path::Stops { stops, .. } => match (stops.first(), stops.last()) {
                (Some(a), Some(b)) => vec3(a.at).distance(vec3(b.at)) < 2.0,
                _ => false,
            },
            Path::Ellipse { .. } => true,
        }
    }

    /// Where the path is at `share` of a round, from 0 to 1, and how a ship
    /// there is turned.
    pub fn place(&self, share: f64) -> Placed {
        let up = Vec3::Z * self.height as f32;
        if let Some(flight) = &self.flight {
            let seconds = (share * self.round_s()) as f32;
            let flown = flight.at(seconds);
            let there = if seconds > flight.seconds() {
                0.0
            } else {
                self.there(flown.along)
            };
            return Placed {
                at: flown.at + up,
                turn: flown.turn,
                there,
            };
        }
        let back = self.speed < 0.0;
        let mut placed = match &self.path {
            Path::Ellipse {
                centre,
                radius_x,
                radius_y,
            } => {
                let (sin, cos) = (share * std::f64::consts::TAU).sin_cos();
                Placed {
                    at: vec3(*centre) + vec3([radius_x * cos, radius_y * sin, 0.0]),
                    turn: facing(vec3([-radius_x * sin, radius_y * cos, 0.0])),
                    there: 1.0,
                }
            }
            Path::Stops { stops, turns } => {
                let time = share * stops.last().map_or(0.0, |stop| stop.time);
                let next = stops
                    .partition_point(|stop| stop.time <= time)
                    .clamp(1, stops.len() - 1);
                let (a, b) = (stops[next - 1], stops[next]);
                let part = ((time - a.time) / (b.time - a.time).max(1e-9)).clamp(0.0, 1.0) as f32;
                let turn = match (turns.get(next - 1), turns.get(next)) {
                    (Some(a), Some(b)) => {
                        let quat = |turn: &[f64; 4]| Quat::from_array(turn.map(|v| v as f32));
                        quat(a).lerp(quat(b), part)
                    }
                    _ => facing(vec3(b.at) - vec3(a.at)),
                };
                Placed {
                    at: vec3(a.at).lerp(vec3(b.at), part),
                    turn,
                    there: 1.0,
                }
            }
        };
        placed.at += up;
        if back {
            placed.turn *= Quat::from_rotation_z(std::f32::consts::PI);
        }
        placed
    }
}

fn list(item: &Item) -> Option<Vec<f64>> {
    (item.as_array()?.iter())
        .map(|value| {
            (value.as_float())
                .or_else(|| value.as_integer().map(|value| value as f64))
                .filter(|value| value.is_finite())
        })
        .collect()
}

/// A list of lists of `N` numbers each.
fn rows<const N: usize>(item: &Item) -> Option<Vec<[f64; N]>> {
    (item.as_array()?.iter())
        .map(|row| list(&Item::Value(row.clone()))?.try_into().ok())
        .collect()
}

fn kind(table: &Table) -> Result<Kind, String> {
    let keys = Keys::over(table, "[[ship]]".into());
    let text = |key: &str| (keys.get(key)).and_then(|item| item.as_str().map(str::to_string));
    let name = text("name").ok_or("a [[ship]] has no `name`")?;
    let mut kind = Kind {
        model: text("model"),
        name,
        streak: None,
        streak_from_m: 0.0,
        streak_at_night: false,
        size: 1.0,
        trail: None,
        glint: 0.0,
    };
    let mut trail = Trail {
        length: 0.0,
        width: 0.6,
        end_width: 4.0,
        gap: 0.0,
        spread: 0.7,
        fade: 1.5,
        waver: 0.3,
        density: 0.4,
        colour: [0.9; 3],
    };
    let mut streak = Streak {
        length: 22.0,
        width: 1.5,
        colour: [1.0, 0.78, 0.45],
        alpha: 0.95,
    };
    if let Some(item) = keys.get("streak_colour") {
        streak.colour =
            colour(item).ok_or("[[ship]] `streak_colour` is not three numbers of 0 or more")?;
        kind.streak = Some(streak.clone());
    }
    keys.number("streak_length", &mut streak.length, 0.1..=500.0)?;
    keys.number("streak_width", &mut streak.width, 0.01..=50.0)?;
    keys.number("streak_alpha", &mut streak.alpha, 0.0..=4.0)?;
    keys.number("streak_from_m", &mut kind.streak_from_m, 0.0..=20_000.0)?;
    keys.number("size", &mut kind.size, 0.01..=100.0)?;
    keys.number("glint", &mut kind.glint, 0.0..=10.0)?;
    keys.number("trail_length", &mut trail.length, 0.0..=20_000.0)?;
    keys.number("trail_width", &mut trail.width, 0.01..=200.0)?;
    keys.number("trail_end_width", &mut trail.end_width, 0.01..=1000.0)?;
    keys.number("trail_gap", &mut trail.gap, 0.0..=1000.0)?;
    keys.number("trail_spread", &mut trail.spread, 0.1..=8.0)?;
    keys.number("trail_fade", &mut trail.fade, 0.1..=8.0)?;
    keys.number("trail_waver", &mut trail.waver, 0.0..=100.0)?;
    keys.number("trail_density", &mut trail.density, 0.0..=20.0)?;
    keys.share("trail_colour", &mut trail.colour)?;
    kind.trail = Some(trail).filter(|trail| trail.length > 0.0);
    if let Some(item) = keys.get("streak_at_night") {
        kind.streak_at_night =
            (item.as_bool()).ok_or("[[ship]] `streak_at_night` is not true or false")?;
    }
    keys.done()?;
    if kind.streak.is_some() {
        kind.streak = Some(streak);
    }
    if kind.model.is_none() && kind.streak.is_none() {
        return Err(format!(
            "the ship {} has no `model` and no `streak_colour`, so nothing of it can be drawn",
            kind.name
        ));
    }
    Ok(kind)
}

fn lane(table: &Table, kinds: &[Kind]) -> Result<Lane, String> {
    let keys = Keys::over(table, "[[lane]]".into());
    let name = (keys.get("name").and_then(Item::as_str)).map_or("lane".into(), str::to_string);
    let wrong = |what: &str| format!("the lane {name}: {what}");
    let mut timed = false;
    let path = match (keys.get("points"), keys.get("centre")) {
        (Some(points), None) => {
            let mut points =
                rows::<3>(points).ok_or_else(|| wrong("`points` is not a list of places"))?;
            if points.len() < 2 {
                return Err(wrong("`points` has fewer than 2 places"));
            }
            let times = match keys.get("times") {
                Some(item) => Some(list(item).ok_or_else(|| wrong("`times` is not a list"))?),
                None => None,
            };
            let turns = match keys.get("turns") {
                Some(item) => rows::<4>(item)
                    .ok_or_else(|| wrong("`turns` is not a list of four numbers each"))?,
                None => Vec::new(),
            };
            let closed = match keys.get("closed") {
                Some(item) => {
                    (item.as_bool()).ok_or_else(|| wrong("`closed` is not true or false"))?
                }
                None => false,
            };
            if closed && (times.is_some() || !turns.is_empty()) {
                return Err(wrong(
                    "a path with `times` or `turns` closes by ending where it starts, not by `closed`",
                ));
            }
            if closed {
                points.push(points[0]);
            }
            timed = times.is_some();
            let times = times.unwrap_or_else(|| {
                let mut along = 0.0;
                let mut times = vec![0.0];
                for pair in points.windows(2) {
                    along += f64::from(vec3(pair[0]).distance(vec3(pair[1])));
                    times.push(along);
                }
                times
            });
            if times.len() != points.len()
                || times[0] != 0.0
                || times.windows(2).any(|t| t[0] >= t[1])
            {
                return Err(wrong(
                    "`times` needs one time for each place, from 0 and each later than the last",
                ));
            }
            if !turns.is_empty() && turns.len() != points.len() {
                return Err(wrong("`turns` needs one turn for each place"));
            }
            let stops = (points.into_iter().zip(times))
                .map(|(at, time)| Stop { at, time })
                .collect();
            Path::Stops { stops, turns }
        }
        (None, Some(centre)) => {
            let centre = numbers(centre).ok_or_else(|| wrong("`centre` is not three numbers"))?;
            let (mut radius_x, mut radius_y) = (280.0, 280.0);
            keys.number("radius_x", &mut radius_x, 1.0..=50_000.0)?;
            keys.number("radius_y", &mut radius_y, 1.0..=50_000.0)?;
            Path::Ellipse {
                centre,
                radius_x,
                radius_y,
            }
        }
        _ => return Err(wrong("it needs either `points` or `centre`")),
    };
    keys.get("ships");
    let used = names(table, "ships")?;
    let used: Vec<usize> = used
        .iter()
        .map(|used| {
            (kinds.iter().position(|kind| kind.name == *used))
                .ok_or_else(|| wrong(&format!("no [[ship]] is named {used}")))
        })
        .collect::<Result<_, _>>()?;
    if used.is_empty() {
        return Err(wrong("`ships` names no ship"));
    }
    let mut count = 1.0;
    keys.number("count", &mut count, 1.0..=MOST_SHIPS as f64)?;
    let mut lane = Lane {
        path,
        kinds: used,
        count: count as usize,
        speed: if timed { 1.0 } else { 55.0 },
        timed,
        height: 0.0,
        variation: Variation {
            spacing: 0.0,
            radius: 0.0,
            speed: 0.0,
            size: 0.0,
            height: 0.0,
        },
        name: name.clone(),
        flight: None,
        bank_deg: 30.0,
        rest_s: 0.0,
        delay_s: 0.0,
        fade_m: 0.0,
        fade_end_m: 0.0,
        on: true,
        wing: 1,
        wing_gap_m: 40.0,
    };
    keys.number("speed", &mut lane.speed, -2000.0..=2000.0)?;
    keys.number("height", &mut lane.height, -5000.0..=5000.0)?;
    let vary = &mut lane.variation;
    keys.number("vary_spacing", &mut vary.spacing, 0.0..=1.0)?;
    keys.number("vary_radius", &mut vary.radius, 0.0..=1.0)?;
    keys.number("vary_speed", &mut vary.speed, 0.0..=1.0)?;
    keys.number("vary_size", &mut vary.size, 0.0..=1.0)?;
    keys.number("vary_height", &mut vary.height, 0.0..=1000.0)?;
    let mut end_speed = lane.speed.abs();
    let mut wing = 1.0;
    keys.number("end_speed", &mut end_speed, 1.0..=20_000.0)?;
    keys.number("bank_deg", &mut lane.bank_deg, 1.0..=80.0)?;
    keys.number("rest_s", &mut lane.rest_s, 0.0..=3600.0)?;
    keys.number("delay_s", &mut lane.delay_s, 0.0..=3600.0)?;
    keys.number("wing", &mut wing, 1.0..=16.0)?;
    keys.number("wing_gap_m", &mut lane.wing_gap_m, 1.0..=2000.0)?;
    keys.number("fade_m", &mut lane.fade_m, 0.0..=50_000.0)?;
    lane.fade_end_m = lane.fade_m;
    keys.number("fade_end_m", &mut lane.fade_end_m, 0.0..=50_000.0)?;
    if let Some(item) = keys.get("on") {
        lane.on = (item.as_bool())
            .ok_or_else(|| format!("the lane {}: `on` is not true or false", lane.name))?;
    }
    keys.done()?;
    lane.wing = wing as usize;
    if let Path::Stops { stops, turns } = &lane.path
        && !timed
        && turns.is_empty()
    {
        let mut points: Vec<Vec3> = stops.iter().map(|stop| vec3(stop.at)).collect();
        if lane.speed < 0.0 {
            points.reverse();
        }
        let speeds = (lane.speed.abs().max(1.0) as f32, end_speed as f32);
        let bank = (lane.bank_deg as f32).to_radians();
        lane.flight = Some(Flight::new(&points, speeds, bank, lane.closes()));
    }
    Ok(lane)
}

impl Traffic {
    pub(super) fn of(table: &Table) -> Result<Traffic, String> {
        let mut kinds: Vec<Kind> = Vec::new();
        for entry in tables(table, "ship")? {
            let kind = kind(entry)?;
            if kinds.iter().any(|other| other.name == kind.name) {
                return Err(format!("two [[ship]] are named {}", kind.name));
            }
            kinds.push(kind);
        }
        let lanes = (tables(table, "lane")?.into_iter())
            .map(|entry| lane(entry, &kinds))
            .collect::<Result<_, _>>()?;
        Ok(Traffic { kinds, lanes })
    }
}
