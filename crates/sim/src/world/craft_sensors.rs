//! What the sensors of the crafts find.
//!
//! In every tick a tenth of the crafts look around ([`look_around`]). What they
//! find stands in [`Contacts`]. The AI pilots attack only what is in the list of
//! their own craft, and a missile can be locked only on that. The rules come from
//! the crates that plug into the engine (`vehicle_api::SensorRules`).

use sim_core::craft::MOST_LOOKS_OF_TICK;
use sim_core::{CraftPos, GravityField, SimId};
use sim_world::Clock;
use sim_world::contacts::{ContactList, Contacts, MAX_CONTACTS, SensorContact};
use sim_world::craft::RigidState;
use vehicle_api::{Reading, Senses, SensorLook, SensorNumbers, VehicleCatalog, VehicleDef};

use super::craft_hooks::CraftTallies;
use super::craft_news::CraftNews;

/// A craft that looks around or can be found.
#[derive(Clone, Copy)]
pub(super) struct Afloat<'a> {
    pub id: SimId,
    pub body: RigidState,
    pub vehicle: &'a VehicleDef,
    pub senses: Senses,
    pub is_disabled: bool,
    /// The craft that holds it at a port or on a deck.
    pub holder: Option<SimId>,
    /// A player is on board. It is known only when mods change what sensors find.
    pub has_player: bool,
}

/// What hides crafts from each other.
struct Hiders<'a> {
    /// The radius of the planet around the middle of the cell, in metres.
    planet_m: Option<f64>,
    stations: Vec<Afloat<'a>>,
}

impl Hiders<'_> {
    /// Whether something is between `a` and `b`. A station does not hide what it
    /// holds.
    fn hide(&self, a: &Afloat<'_>, b: &Afloat<'_>) -> bool {
        let is_part = |station: &Afloat<'_>| {
            [a, b]
                .iter()
                .any(|end| end.id == station.id || end.holder == Some(station.id))
        };
        self.behind_planet(a.body.pos, b.body.pos)
            || (self.stations.iter())
                .filter(|station| !is_part(station))
                .any(|station| {
                    let into = station.body.rot.inverse();
                    let [from, to] =
                        [a, b].map(|end| into.turn_f32(end.body.pos.minus(station.body.pos)));
                    station.vehicle.struck(from, to, 0.0, 0.0).is_some()
                })
    }

    fn behind_planet(&self, a: CraftPos, b: CraftPos) -> bool {
        let Some(radius) = self.planet_m else {
            return false;
        };
        let (a, b) = (a.metres(), b.metres());
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let way: [f64; 3] = std::array::from_fn(|axis| b[axis] - a[axis]);
        let long = dot(way, way);
        if long <= 0.0 {
            return false;
        }
        // Only a planet that the way goes into and comes out of again hides
        // anything. A craft in a valley is not hidden from the sky above it.
        let share = -dot(a, way) / long;
        if !(0.0..=1.0).contains(&share) {
            return false;
        }
        let nearest: [f64; 3] = std::array::from_fn(|axis| a[axis] + way[axis] * share);
        let square = |value: f64| value * value;
        let least = [square(radius), dot(a, a), dot(b, b)];
        let least = least.into_iter().fold(
            f64::INFINITY,
            |least, next| {
                if next < least { next } else { least }
            },
        );
        // One metre is less than any hill.
        let low = least.sqrt() - 1.0;
        low > 0.0 && dot(nearest, nearest) < square(low)
    }
}

/// What a craft knows of another one after a look.
struct Found {
    /// The square of the way between them, in metres.
    far: f32,
    other: SimId,
    /// How long ago it saw the other one for the last time.
    since: u64,
    before: Option<SensorContact>,
    reading: Option<Reading>,
}

impl Found {
    /// The contact at `now_ms`. A craft that nobody sees any more is remembered for
    /// `forget_ms`.
    fn contact(&self, now_ms: u64, forget_ms: u64) -> Option<SensorContact> {
        let Some(reading) = self.reading else {
            return self.before.filter(|_| self.since <= forget_ms);
        };
        let same = self.before.filter(|before| before.level == reading.level);
        Some(SensorContact {
            craft: self.other,
            level: reading.level,
            since_ms: same.map_or(now_ms, |before| before.since_ms),
            seen_ms: now_ms,
            scan_ms: reading.scan_ms,
        })
    }
}

/// Puts what `own` found into its list, each with the square of the way. The nearest ones stay
/// when there are too many.
fn put(
    (contacts, news): (&mut Contacts, &mut CraftNews),
    own: SimId,
    mut found: Vec<(f32, SensorContact)>,
) {
    if found.len() > MAX_CONTACTS {
        let order = |a: &(f32, SensorContact), b: &(f32, SensorContact)| {
            (a.0.total_cmp(&b.0)).then(a.1.craft.cmp(&b.1.craft))
        };
        found.select_nth_unstable_by(MAX_CONTACTS, order);
        found.truncate(MAX_CONTACTS);
    }
    let found = found.into_iter().map(|(_, contact)| contact).collect();
    let found = ContactList::new(own, found);
    news.compare(own, contacts.of(own), found.contacts());
    contacts.put(found);
}

/// The crafts for which `is_due` holds look around. `crafts` has every craft of the
/// cell by rising number. Such a craft looks around every `every_ticks` ticks. What changes
/// goes into `news` for the mods that listen. Mods can change what is found.
pub(super) fn look_around(
    (contacts, news, tallies): (&mut Contacts, &mut CraftNews, &mut CraftTallies),
    crafts: &[Afloat<'_>],
    (catalog, clock, gravity): (&VehicleCatalog, &Clock, GravityField),
    (numbers, forget_ms): (&SensorNumbers, u64),
    (is_due, every_ticks): (impl Fn(SimId) -> bool, u64),
) {
    let is_there = |id: SimId| crafts.binary_search_by_key(&id, |craft| craft.id).is_ok();
    contacts.keep(is_there);
    let rules = catalog.sensors();
    let mods = catalog.sensor_changes();
    let wider = mods.reach();
    let hiders = Hiders {
        planet_m: match gravity {
            GravityField::Radial { radius_m, .. } => Some(f64::from(radius_m)),
            _ => None,
        },
        stations: (crafts.iter())
            .filter(|craft| craft.vehicle.blocks_sensors())
            .copied()
            .collect(),
    };
    let now_ms = clock.time_ms;
    let between_ms = every_ticks * u64::from(clock.msec);
    // With mods, all crafts look first, and then the mods are asked about all looks together.
    let mut looks: Vec<SensorLook<'_>> = Vec::new();
    #[allow(clippy::type_complexity)]
    let mut waiting: Vec<(SimId, Vec<(f32, SensorContact)>, Vec<Found>)> = Vec::new();
    for own in crafts.iter().filter(|craft| is_due(craft.id)) {
        if own.senses.sensors_m <= 0.0 || own.is_disabled {
            put((contacts, news), own.id, Vec::new());
            continue;
        }
        let mut known = contacts.of(own.id);
        let mut found: Vec<(f32, SensorContact)> = Vec::new();
        let mut asks: Vec<Found> = Vec::new();
        for other in crafts.iter().filter(|other| other.id != own.id) {
            let reach = rules.reach_m([own.senses, other.senses], numbers) * wider;
            let way = other.body.pos.minus(own.body.pos);
            let far = way.iter().map(|part| part * part).sum::<f32>();
            // Both lists are by rising number.
            while (known.first()).is_some_and(|contact| contact.craft < other.id) {
                known = &known[1..];
            }
            let before = (known.first().copied()).filter(|contact| contact.craft == other.id);
            let is_near = far <= reach * reach;
            if !is_near && before.is_none() {
                continue;
            }
            let since = before.map_or(0, |before| now_ms.saturating_sub(before.seen_ms));
            let look = is_near.then(|| SensorLook {
                numbers,
                ids: [own.id, other.id],
                own: (own.vehicle, &own.body),
                other: (other.vehicle, &other.body),
                senses: [own.senses, other.senses],
                far_m: far.sqrt(),
                is_hidden: hiders.hide(own, other),
                since_ms: u32::try_from(since.min(between_ms)).unwrap_or(u32::MAX),
                before,
                has_player: own.has_player,
            });
            let seen = Found {
                far,
                other: other.id,
                since,
                before,
                reading: look.as_ref().and_then(|look| rules.read(look)),
            };
            match (look, mods.is_empty()) {
                (Some(look), false) => {
                    looks.push(look);
                    asks.push(seen);
                }
                _ => found
                    .extend((seen.contact(now_ms, forget_ms)).map(|contact| (seen.far, contact))),
            }
        }
        if asks.is_empty() {
            put((contacts, news), own.id, found);
        } else {
            waiting.push((own.id, found, asks));
        }
    }
    if waiting.is_empty() {
        return;
    }
    let mut readings: Vec<Option<Reading>> = (waiting.iter())
        .flat_map(|(.., asks)| asks.iter().map(|seen| seen.reading))
        .collect();
    mods.change(
        (&looks, &mut readings),
        MOST_LOOKS_OF_TICK,
        |index, missed| {
            tallies.0.entry(index).or_default().missed += missed as u64;
        },
    );
    let mut readings = readings.into_iter();
    for (own, mut found, asks) in waiting {
        for (seen, reading) in asks.into_iter().zip(&mut readings) {
            let seen = Found { reading, ..seen };
            let contact = seen.contact(now_ms, forget_ms);
            found.extend(contact.map(|contact| (seen.far, contact)));
        }
        put((contacts, news), own, found);
    }
}
