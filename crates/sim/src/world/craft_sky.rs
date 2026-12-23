//! What the AI pilots, the AI gunners and the launchers of a cell see.
//!
//! [`Sky::flight`] looks at every craft once and keeps what they all need of it. The
//! sides of the crafts are few, so who attacks whom is worked out once for each pair
//! of sides and not for each pair of crafts.

use bevy_ecs::prelude::{Query, Res, With};
use bevy_ecs::system::SystemParam;
use sim_core::math::{dot, fmin};
use sim_core::{InternId, SimId};
use sim_world::contacts::Contacts;
use sim_world::craft::{
    Attached, CraftBody, CraftMissile, CraftPilot, CraftStats, CraftSystems, Presence, SeatState,
    Seats, triggers,
};
use sim_world::object::{Side, relation};
use sim_world::{Clock, CombatLevel, FactionReputation, Fighting, Id, in_party};
use vehicle_api::{
    Effect, GunReach, GunnerDef, HardpointDef, REGULAR_GUNNER, SeenCraft, Senses, Supply,
    VehicleCatalog, VehicleDef, records::DisconnectPolicy,
};

use super::craft_missiles::Mark;
use super::craft_systems::part_rules;
use super::scripts::Scripts;
use super::{Avatar, RuleBookRes, Static};
use crate::combat::damage::Relation;
use crate::combat::sheet::factions;
use crate::input::Seat;

/// Everything that a craft is for an AI pilot.
pub(super) type Crafts<'w, 's> = Query<
    'w,
    's,
    (
        &'static Id,
        &'static CraftBody,
        Option<&'static Seats>,
        Option<&'static CraftSystems>,
        Option<&'static CraftStats>,
        Option<&'static CraftPilot>,
    ),
>;

/// What the crews of a cell look at.
#[derive(SystemParam)]
pub(super) struct Sky<'w, 's> {
    pub clock: Res<'w, Clock>,
    pub level: Res<'w, Static>,
    combat: Res<'w, CombatLevel>,
    reputation: Res<'w, FactionReputation>,
    scripts: Res<'w, Scripts>,
    pub rulebook: Res<'w, RuleBookRes>,
    people:
        Query<'w, 's, (&'static Id, Option<&'static Avatar>, &'static Fighting), With<Attached>>,
    missiles: Query<'w, 's, (&'static CraftBody, &'static CraftMissile)>,
}

/// A character in a seat.
#[derive(Clone, Copy)]
struct Rider {
    id: SimId,
    party: bool,
    faction: Option<u8>,
    player: Option<Seat>,
}

/// Who has the guns of a seat in the hands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hands {
    Player,
    /// The player of the character in the seat lost the connection.
    Lost,
    /// A character without a player.
    Companion,
    Empty,
}

/// A gun of a seat that works.
#[derive(Clone, Copy)]
pub(super) struct Barrel<'c> {
    /// The button that fires it, as a bit of `sim_world::craft::triggers`.
    pub fires: u8,
    pub hardpoint: &'c HardpointDef,
    pub reach: GunReach,
    /// It fires missiles, which need a lock.
    pub is_launcher: bool,
}

/// A seat whose guns an AI gunner fires now.
pub(super) struct Gunning<'c> {
    pub seat: usize,
    pub state: SeatState,
    pub gunner: &'c GunnerDef,
    pub guns: Vec<Barrel<'c>>,
    /// The button that fires a missile, when the lock on a target is complete.
    pub locked: Option<(SimId, u8)>,
}

/// A craft with the side that it is on.
pub(super) struct Flown<'c> {
    pub seen: SeenCraft<'c>,
    /// The side that it is on: a place in [`Flight::camps`].
    camp: Option<usize>,
    pub stats: Option<CraftStats>,
    pub senses: Senses,
    /// Its chaff still hides it from missiles.
    has_chaff: bool,
    /// How much of its hull is left, from 0 to 1.
    pub hull_share: f32,
    /// What the guns of the AI pilot can do.
    pub guns: Option<GunReach>,
    /// The AI pilot, while it flies the craft. A craft that a player steers, that is
    /// held by another craft or that is out of action has none here.
    pub pilot: Option<CraftPilot>,
    pub gunners: Vec<Gunning<'c>>,
    /// The craft that holds it.
    pub holder: Option<SimId>,
    /// The craft that the missiles of the pilot's seat are locked on, and the
    /// button that fires one.
    pub locked: Option<(SimId, u8)>,
    /// The craft that the missiles of the seat that steers are being locked on.
    pub lock: Option<SimId>,
    /// How far away the nearest missile is that follows it.
    pub missile_m: Option<f32>,
}

/// Every craft of a cell at one moment.
pub(super) struct Flight<'c> {
    /// By rising number.
    pub list: Vec<Flown<'c>>,
    /// The sides of the crafts: whether it is that of the party, and the faction.
    camps: Vec<(bool, u8)>,
    /// Whether one side attacks another one. Each side has a row with a place for each
    /// side.
    attacks: Vec<bool>,
}

impl Flight<'_> {
    pub fn place_of(&self, id: SimId) -> Option<usize> {
        self.list
            .binary_search_by_key(&id, |craft| craft.seen.id)
            .ok()
    }
}

impl<'c> Flight<'c> {
    pub fn find(&self, id: SimId) -> Option<&Flown<'c>> {
        Some(&self.list[self.place_of(id)?])
    }

    /// Whether the side of `a` attacks the side of `b`.
    pub fn attacks(&self, a: &Flown<'_>, b: &Flown<'_>) -> bool {
        let (Some(a), Some(b)) = (a.camp, b.camp) else {
            return false;
        };
        self.attacks[a * self.camps.len() + b]
    }

    /// The crafts that the craft `own` can lock a missile on. The sensors have to
    /// see them now, which they did when the last look was not before `fresh_ms`.
    /// Nobody locks a missile on the own side, on a craft at the other end of a dock
    /// port or on one that dropped chaff a moment ago.
    pub fn marks(&self, contacts: &Contacts, own: SimId, fresh_ms: u64) -> Vec<Mark> {
        let Some(own) = self.find(own) else {
            return Vec::new();
        };
        (contacts.of(own.seen.id).iter())
            .filter(|contact| contact.seen_ms >= fresh_ms)
            .filter_map(|contact| self.find(contact.craft))
            .filter(|other| {
                let is_held =
                    other.holder == Some(own.seen.id) || own.holder == Some(other.seen.id);
                let is_friend = own.camp.is_some() && own.camp == other.camp;
                !other.seen.is_disabled && !other.has_chaff && !is_held && !is_friend
            })
            .map(|other| Mark {
                id: other.seen.id,
                body: other.seen.body,
                is_foe: self.attacks(own, other),
            })
            .collect()
    }

    /// Whether the sensors of `own` have found `other`. A craft without sensors sees
    /// everybody.
    pub fn knows(contacts: &Contacts, own: &Flown<'_>, other: SimId) -> bool {
        own.seen.vehicle.record.sensors_m <= 0.0 || contacts.between(own.seen.id, other).is_some()
    }

    /// `other` as the craft `own` sees it. A craft that the sensors of the own one
    /// have not found is no enemy yet.
    pub fn seen_by(
        &self,
        contacts: &Contacts,
        own: &Flown<'_>,
        other: &Flown<'c>,
    ) -> SeenCraft<'c> {
        SeenCraft {
            is_foe: self.attacks(own, other) && Self::knows(contacts, own, other.seen.id),
            ..other.seen
        }
    }
}

impl Sky<'_, '_> {
    /// Every craft of the cell.
    pub fn flight<'c>(&self, catalog: &'c VehicleCatalog, crafts: &Crafts<'_, '_>) -> Flight<'c> {
        let riders = self.riders();
        let followers = self.followers(crafts);
        let rules = part_rules(&self.rulebook.0);
        let mut camps: Vec<(bool, u8)> = Vec::new();
        let mut list: Vec<Flown<'c>> = (crafts.iter())
            .filter_map(|(id, craft, seats, systems, stats, pilot)| {
                let vehicle = catalog.vehicle(craft.class)?;
                let states = seats.map_or(&[][..], |seats| &seats.0);
                let of = |who: Option<SimId>| {
                    let at = riders.binary_search_by_key(&who?, |rider| rider.id).ok()?;
                    Some(riders[at])
                };
                let crew = || states.iter().filter_map(|seat| of(seat.occupant));
                let hands = |seat: &SeatState| match (seat.occupant, of(seat.occupant)) {
                    (None, _) => Hands::Empty,
                    (_, Some(rider)) if rider.player.is_none() => Hands::Companion,
                    _ if matches!(seat.player, Presence::Away(_)) => Hands::Lost,
                    _ => Hands::Player,
                };
                let party = pilot.is_some_and(|pilot| pilot.party) || crew().any(|who| who.party);
                let faction = (pilot.map(|pilot| pilot.faction))
                    .or_else(|| crew().find_map(|who| who.faction));
                let camp = match (party, faction) {
                    (true, _) => Some((true, factions::PLAYER)),
                    (false, faction) => faction.map(|faction| (false, faction)),
                };
                let camp = camp.map(|camp| {
                    (camps.iter().position(|known| *known == camp)).unwrap_or_else(|| {
                        camps.push(camp);
                        camps.len() - 1
                    })
                });
                let steering = seats.and_then(|seats| vehicle.steering(seats));
                let steers = steering.is_some_and(|nth| hands(&states[nth]) == Hands::Player);
                let is_disabled = vehicle.is_disabled(systems);
                let supply = systems.map(|systems| catalog.supply(systems, &rules));
                let own = systems.zip(supply.as_ref());
                let has_chaff =
                    systems.is_some_and(|systems| catalog.has_effect(systems, Effect::Chaff));
                let rests = steers || is_disabled || craft.contact.craft().is_some();
                let pilot = pilot.copied().filter(|_| !rests);
                let gunners = match own {
                    Some(own) if !is_disabled => {
                        let hands: Vec<Hands> = states.iter().map(hands).collect();
                        gunners(catalog, vehicle, (states, &hands), own)
                    }
                    _ => Vec::new(),
                };
                Some(Flown {
                    seen: SeenCraft {
                        id: id.0,
                        body: craft.body,
                        vehicle,
                        is_foe: false,
                        is_disabled,
                    },
                    camp,
                    stats: stats.copied(),
                    senses: catalog.senses(vehicle, systems, &rules),
                    has_chaff,
                    hull_share: match (systems, vehicle.record.hull_points) {
                        (Some(systems), points) if points > 0 => {
                            systems.hull as f32 / points as f32
                        }
                        _ => 1.0,
                    },
                    // Only a pilot asks for these two.
                    guns: (own.filter(|_| pilot.is_some())).and_then(|own| {
                        let guns = barrels(catalog, vehicle, own, vehicle.pilot_seat()?);
                        shortest(guns.filter(|gun| gun.fires == triggers::FIRST))
                    }),
                    locked: (own.filter(|_| pilot.is_some())).and_then(|own| {
                        let nth = vehicle.pilot_seat()?;
                        locked(catalog, vehicle, (nth, states.get(nth)?), own)
                    }),
                    pilot,
                    gunners,
                    lock: steering.and_then(|nth| states[nth].lock),
                    holder: craft.contact.craft(),
                    missile_m: (followers.binary_search_by_key(&id.0, |(id, _)| *id).ok())
                        .map(|at| followers[at].1),
                })
            })
            .collect();
        list.sort_unstable_by_key(|craft| craft.seen.id);
        let attacks = (camps.iter().enumerate())
            .flat_map(|a| (camps.iter().enumerate()).map(move |b| (a, b)))
            .map(|(a, b)| self.attacks(side(a), side(b)))
            .collect();
        Flight {
            list,
            camps,
            attacks,
        }
    }

    /// The characters in seats, by rising number.
    fn riders(&self) -> Vec<Rider> {
        let lent = super::lent(&self.scripts.state.party);
        let mut riders: Vec<Rider> = (self.people.iter())
            .map(|(id, avatar, fighting)| Rider {
                id: id.0,
                party: in_party(avatar, &fighting.0),
                faction: fighting.0.faction,
                player: super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent),
            })
            .collect();
        riders.sort_unstable_by_key(|rider| rider.id);
        riders
    }

    /// The seat of the player who plays the character `who` in a seat of a craft.
    pub fn player(&self, who: SimId) -> Option<Seat> {
        let (id, avatar, _) = self.people.iter().find(|(id, ..)| id.0 == who)?;
        let lent = super::lent(&self.scripts.state.party);
        super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)
    }

    /// The craft in which the character of the player `seat` sits.
    pub fn ship_of(&self, seat: Seat, crafts: &Crafts<'_, '_>) -> Option<SimId> {
        let rider = self
            .riders()
            .into_iter()
            .find(|rider| rider.player == Some(seat))?;
        (crafts.iter())
            .find(|(_, _, seats, ..)| seats.is_some_and(|seats| seats.of(rider.id).is_some()))
            .map(|(id, ..)| id.0)
    }

    /// The crafts that missiles follow, by rising number, each with how far away the
    /// nearest of these missiles is.
    fn followers(&self, crafts: &Crafts<'_, '_>) -> Vec<(SimId, f32)> {
        let mut found: Vec<(SimId, f32)> = Vec::new();
        for (missile, follows) in &self.missiles {
            let Some(target) = follows.target else {
                continue;
            };
            let Some((_, craft, ..)) = crafts.iter().find(|(id, ..)| id.0 == target) else {
                continue;
            };
            let way = missile.body.pos.minus(craft.body.pos);
            let far = dot(way, way).sqrt();
            match found.iter_mut().find(|(id, _)| *id == target) {
                Some((_, nearest)) => *nearest = fmin(*nearest, far),
                None => found.push((target, far)),
            }
        }
        found.sort_unstable_by_key(|(id, _)| *id);
        found
    }

    /// Whether the side `a` attacks the side `b`. A level without the tables of a
    /// game knows only that the hostile factions attack the party.
    fn attacks(&self, a: Side, b: Side) -> bool {
        let repute = self.combat.repute.as_ref();
        let Some(repute) = repute.filter(|repute| !repute.rows.is_empty()) else {
            let hostile = |side: Side| {
                !side.party && [factions::HOSTILE_1, factions::HOSTILE_2].contains(&side.faction)
            };
            return hostile(a) && b.party || a.party && hostile(b);
        };
        let standing = repute.with(&self.reputation.0);
        relation(Some(standing), a, b) == Relation::Hostile
    }
}

/// Somebody of a side. `relation` compares the numbers only to know whether both are
/// the same one, and two crafts never are.
fn side((nth, (party, faction)): (usize, &(bool, u8))) -> Side {
    Side {
        id: nth as u32,
        faction: *faction,
        party: *party,
    }
}

/// The seats of a craft whose guns an AI gunner fires now.
///
/// A seat without anybody has a gunner when its record names one. A companion fires
/// too. A player who lost the connection is replaced only when the ship's own pilot
/// takes over as well. A player in another seat with the same guns keeps them.
fn gunners<'c>(
    catalog: &'c VehicleCatalog,
    vehicle: &'c VehicleDef,
    (states, hands): (&[SeatState], &[Hands]),
    own: (&CraftSystems, &Supply),
) -> Vec<Gunning<'c>> {
    let of_players = |group: u8| {
        (vehicle.seats.iter().zip(hands))
            .any(|(seat, hands)| *hands == Hands::Player && seat.guns().any(|own| own == group))
    };
    (vehicle.seats.iter().zip(states).zip(hands).enumerate())
        .filter(|(nth, ((seat, _), hands))| {
            let is_manned = match hands {
                Hands::Player => false,
                Hands::Lost => vehicle.record.on_disconnect == DisconnectPolicy::Ai,
                Hands::Companion => true,
                Hands::Empty => seat.record.crew.is_some(),
            };
            is_manned && vehicle.has_gunner(*nth) && !seat.guns().any(of_players)
        })
        .filter_map(|(nth, ((seat, state), _))| {
            let name = seat.record.crew.as_deref().unwrap_or(REGULAR_GUNNER);
            let gunner = catalog.gunner(InternId::of(name))?;
            let guns: Vec<Barrel<'c>> = barrels(catalog, vehicle, own, nth).collect();
            Some(Gunning {
                seat: nth,
                state: *state,
                gunner,
                guns,
                locked: locked(catalog, vehicle, (nth, state), own),
            })
        })
        .collect()
}

/// The craft that the missiles of the seat `nth` are locked on for long enough, and
/// the button that fires one.
fn locked(
    catalog: &VehicleCatalog,
    vehicle: &VehicleDef,
    (nth, seat): (usize, &SeatState),
    own: (&CraftSystems, &Supply),
) -> Option<(SimId, u8)> {
    let lock = seat.lock?;
    let launcher = catalog.launcher(vehicle, own, (nth, seat.aim))?;
    launcher.is_locked(seat).then_some((lock, launcher.fires))
}

/// The guns of the seat `nth` that work.
fn barrels<'c>(
    catalog: &'c VehicleCatalog,
    vehicle: &'c VehicleDef,
    (systems, supply): (&CraftSystems, &Supply),
    nth: usize,
) -> impl Iterator<Item = Barrel<'c>> {
    let seat = &vehicle.seats[nth];
    (systems.parts.iter().enumerate())
        .filter(|(nth, _)| supply.works(*nth))
        .filter_map(move |(_, part)| {
            let gun = catalog.gun(part.part)?;
            let hardpoint = (vehicle.hardpoints.iter()).find(|h| h.id == part.hardpoint)?;
            let mut groups = seat.guns().take(triggers::GROUPS);
            let button = groups.position(|group| group == hardpoint.record.group)?;
            let shot = &gun.shot.record;
            Some(Barrel {
                fires: 1 << button,
                hardpoint,
                reach: GunReach {
                    speed_m_s: shot.speed_m_s,
                    reach_m: shot.speed_m_s * shot.life_ms as f32 / 1_000.0,
                },
                is_launcher: catalog.guidance(gun.shot).is_some(),
            })
        })
}

/// The slowest speed and the shortest reach of `guns`.
fn shortest<'c>(guns: impl Iterator<Item = Barrel<'c>>) -> Option<GunReach> {
    guns.map(|gun| gun.reach).reduce(|a, b| GunReach {
        speed_m_s: fmin(a.speed_m_s, b.speed_m_s),
        reach_m: fmin(a.reach_m, b.reach_m),
    })
}
