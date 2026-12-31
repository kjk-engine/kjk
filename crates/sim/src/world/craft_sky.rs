//! What the AI pilots, the AI gunners and the launchers of a cell see.
//!
//! [`Sky::flight`] looks at every craft once and keeps what they all need of it. The
//! sides of the crafts are few, so who attacks whom is worked out once for each pair
//! of sides and not for each pair of crafts. What the parts of a craft can do comes from
//! [`Fittings`], which keeps it for the next look.

use std::sync::Arc;

use bevy_ecs::prelude::{Query, Ref, Res, With, World};
use bevy_ecs::system::{SystemParam, SystemState};
use rules::RuleBook;
use sim_core::math::{Vec3, dot, fmin, mad};
use sim_core::{CraftPos, InternId, SimId};
use sim_world::contacts::{Contacts, SensorContact};
use sim_world::craft::{
    AttachSlot, Attached, Choice, CraftBody, CraftMissile, CraftPilot, CraftStats, CraftSystems,
    Helm, Presence, SeatState, Seats,
};
use sim_world::object::{Adjustments, Side};
use sim_world::{Clock, CombatLevel, FactionReputation, Fighting, Id, in_party};
use vehicle_api::{
    GunnerDef, HELMSMAN, SeenCraft, Supply, VehicleCatalog, VehicleDef, records::DisconnectPolicy,
};

use super::craft_docks::said_of;
use super::craft_fittings::{Barrel, Fitting, Fittings};
use super::craft_missiles::{Aims, Mark};
use super::craft_systems::part_rules;
use super::scripts::Scripts;
use super::{Avatar, Level, Object, PlayerSheet, RuleBookRes, Static};
use crate::combat::sheet::{Ability, Sheet, factions, skills};
use crate::components::ModComponentTables;
use crate::input::Seat;

/// Everything that a craft is for an AI pilot.
pub(super) type Crafts<'w, 's> = Query<
    'w,
    's,
    (
        &'static Id,
        &'static CraftBody,
        Option<&'static Seats>,
        Option<Ref<'static, CraftSystems>>,
        Option<&'static CraftStats>,
        Option<&'static CraftPilot>,
        Option<&'static Helm>,
        Option<&'static Attached>,
    ),
>;

/// A character who can sit in a craft.
type Person = (
    &'static Id,
    Option<&'static Avatar>,
    &'static Fighting,
    Option<&'static PlayerSheet>,
    Option<&'static Object>,
);

/// What the crews of a cell look at.
#[derive(SystemParam)]
pub(super) struct Sky<'w, 's> {
    pub clock: Res<'w, Clock>,
    pub level: Res<'w, Static>,
    combat: Res<'w, CombatLevel>,
    reputation: Res<'w, FactionReputation>,
    scripts: Res<'w, Scripts>,
    pub rulebook: Res<'w, RuleBookRes>,
    people: Query<'w, 's, Person, With<Attached>>,
    missiles: Query<'w, 's, (&'static CraftBody, &'static CraftMissile)>,
    components: Option<Res<'w, ModComponentTables>>,
}

/// A character in a seat.
#[derive(Clone, Copy)]
struct Rider {
    id: SimId,
    party: bool,
    faction: Option<u8>,
    player: Option<Seat>,
    /// It is awake. Somebody who is knocked out or dies in open space stays in the seat.
    is_able: bool,
    /// How well a character without a player aims a gun: the Dexterity modifier and the
    /// ranks in Awareness.
    points: i32,
}

/// Who has the guns of a seat in the hands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hands {
    Player,
    /// The player of the character in the seat lost the connection.
    Lost,
    /// A character without a player, with [`Rider::points`].
    Companion(i32),
    /// A character without a player who is knocked out or dead.
    Limp,
    Empty,
}

/// A seat whose guns an AI gunner fires now.
pub(super) struct Gunning<'c> {
    pub seat: usize,
    pub state: SeatState,
    pub gunner: &'c GunnerDef,
    /// How far the gunner aims past the target, in degrees.
    pub aim_error_deg: f32,
    pub guns: &'c [Barrel],
    /// The button that fires a missile, when the lock on a target is complete.
    pub locked: Option<(SimId, u8)>,
}

/// A craft with the side that it is on.
pub(super) struct Flown<'c> {
    pub seen: SeenCraft<'c>,
    /// The side that it is on: a place in [`Flight::camps`].
    camp: Option<usize>,
    pub stats: Option<CraftStats>,
    /// What its parts can do.
    pub fitting: &'c Fitting,
    /// The AI pilot, while it flies the craft. A craft that a player steers, that is
    /// held by another craft or that is out of action has none here.
    pub pilot: Option<CraftPilot>,
    /// Its AI pilot has surrendered, and no player steers it. Nobody attacks it.
    pub has_given_up: bool,
    /// The order that the craft carries out by itself. `pilot` is its helmsman then.
    pub helm: Option<Helm>,
    pub gunners: Vec<Gunning<'c>>,
    /// The characters in its seats.
    pub crew: Vec<SimId>,
    /// The craft that holds it.
    pub holder: Option<SimId>,
    /// That craft holds it by force.
    by_force: bool,
    /// The craft that the missiles of the pilot's seat are locked on, and the
    /// button that fires one.
    pub locked: Option<(SimId, u8)>,
    /// The craft that the missiles of the seat that steers are being locked on.
    pub lock: Option<SimId>,
    /// The hardpoint of that craft that the seat that steers aims at.
    pub part: Option<InternId>,
    /// How far away the nearest missile is that follows it.
    pub missile_m: Option<f32>,
}

impl Flown<'_> {
    /// Whether its jammer reaches the craft `other`.
    fn reaches(&self, other: &Flown<'_>) -> bool {
        self.fitting.jam_m.is_some_and(|jam_m| {
            let way = other.seen.body.pos.minus(self.seen.body.pos);
            dot(way, way) <= f32::from(jam_m) * f32::from(jam_m)
        })
    }
}

/// The side of a craft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Camp {
    /// Whether it is that of the party.
    pub party: bool,
    pub faction: u8,
    /// The number of the craft when it, or somebody in it, has more than a faction of the game
    /// (`sim_world::factions`).
    pub own: Option<SimId>,
}

impl Camp {
    pub fn new((party, faction): (bool, u8), craft: SimId, changed: &Adjustments) -> Self {
        let allegiances = changed.allegiances.as_ref();
        Self {
            party,
            faction,
            own: allegiances.and_then(|all| all.has(craft.0).then_some(craft)),
        }
    }
}

/// Every craft of a cell at one moment.
pub(super) struct Flight<'c> {
    /// By rising number.
    pub list: Vec<Flown<'c>>,
    /// The numbers of the crafts in the same order. A search in this short list is much
    /// quicker than one in the long entries of `list`.
    ids: Vec<SimId>,
    /// The sides of the crafts.
    camps: Vec<Camp>,
    /// Whether one side attacks another one. Each side has a row with a place for each
    /// side.
    attacks: Vec<bool>,
    /// The places in the list of the crafts whose jammer works now.
    jammers: Vec<usize>,
}

/// The crafts that the sensors of one craft have found.
pub(super) enum Known<'a> {
    /// A craft without sensors sees everybody.
    All,
    /// By rising number.
    Found(&'a [SensorContact]),
}

impl<'a> Known<'a> {
    pub fn by(contacts: &'a Contacts, own: &Flown<'_>) -> Self {
        match own.seen.vehicle.record.sensors_m <= 0.0 {
            true => Self::All,
            false => Self::Found(contacts.of(own.seen.id)),
        }
    }

    /// The crafts of `flight` that are known, as a mark for each place in the list. Whoever
    /// asks about every craft of the list is quicker with it than with [`Self::has`].
    pub fn all(&self, flight: &Flight<'_>, marks: &mut Vec<bool>) {
        marks.clear();
        marks.resize(flight.list.len(), matches!(self, Self::All));
        if let Self::Found(list) = self {
            // Both lists are by rising number.
            let mut at = 0;
            for contact in *list {
                while flight.ids.get(at).is_some_and(|id| *id < contact.craft) {
                    at += 1;
                }
                if flight.ids.get(at) == Some(&contact.craft) {
                    marks[at] = true;
                }
            }
        }
    }

    pub fn has(&self, other: SimId) -> bool {
        match self {
            Self::All => true,
            Self::Found(list) => {
                (list.binary_search_by_key(&other, |contact| contact.craft)).is_ok()
            }
        }
    }
}

/// Where all crafts of a cell are and how they move, in the order of [`Flight::list`].
///
/// In every tick each pilot looks for the crafts that can get in its way. In a battle of
/// 300 crafts that is 90,000 pairs. Each number has a list of its own here, so that the
/// processor works on several crafts at the same time.
pub(super) struct Courses {
    /// In metres of the cell, a few centimetres off far away from its middle.
    at: [Vec<f32>; 3],
    vel: [Vec<f32>; 3],
    reach: Vec<f32>,
}

impl Courses {
    /// The places in the list of the crafts that come close to the craft `own` in the next
    /// `ahead` seconds when both fly on as they do now. Pilots keep more room than the
    /// sizes of both, so it counts twice. A craft that is close already counts too, and so
    /// does `own` itself. `marks` is room for the work. The comparisons are plain ones,
    /// because the compiler turns only these into work on several crafts at once.
    pub fn meet<'a>(
        &self,
        own: usize,
        ahead: f32,
        marks: &'a mut Vec<u8>,
    ) -> impl Iterator<Item = usize> + use<'a> {
        let count = self.reach.len();
        let [x, y, z] = self.at.each_ref().map(|part| &part[..count]);
        let [u, v, w] = self.vel.each_ref().map(|part| &part[..count]);
        let reach = &self.reach[..count];
        let at = [x[own], y[own], z[own]];
        let vel = [u[own], v[own], w[own]];
        // One metre more for the rounding of the places.
        let own_room = 2.0 * reach[own] + 1.0;
        marks.clear();
        marks.extend((0..count).map(|nth| {
            let way = [x[nth] - at[0], y[nth] - at[1], z[nth] - at[2]];
            let closing = [vel[0] - u[nth], vel[1] - v[nth], vel[2] - w[nth]];
            // Two crafts with the same speed stay as far apart as they are.
            let wide = dot(closing, closing);
            let when = dot(way, closing) / if wide > 1.0e-6 { wide } else { 1.0e-6 };
            let when = if when > 0.0 { when } else { 0.0 };
            let when = if when < ahead { when } else { ahead };
            let miss = mad(way, -when, closing);
            let room = own_room + 2.0 * reach[nth];
            u8::from(dot(miss, miss) <= room * room)
        }));
        (marks.iter().enumerate())
            .filter(|(_, meets)| **meets != 0)
            .map(|(nth, _)| nth)
    }
}

impl Flight<'_> {
    pub fn courses(&self) -> Courses {
        let places = self
            .list
            .iter()
            .map(|craft| craft.seen.body.pos.metres_f32());
        let places: Vec<Vec3> = places.collect();
        let crafts = || self.list.iter().map(|craft| &craft.seen);
        Courses {
            at: std::array::from_fn(|axis| places.iter().map(|at| at[axis]).collect()),
            vel: std::array::from_fn(|axis| crafts().map(|own| own.body.vel[axis]).collect()),
            reach: crafts().map(|own| own.vehicle.reach).collect(),
        }
    }

    pub fn place_of(&self, id: SimId) -> Option<usize> {
        self.ids.binary_search(&id).ok()
    }
}

impl<'c> Flight<'c> {
    pub fn find(&self, id: SimId) -> Option<&Flown<'c>> {
        Some(&self.list[self.place_of(id)?])
    }

    /// Whether the crew of `a` attacks `b`. Nobody fires at a craft at the other end of a
    /// dock port, at one that is `spared` or at one that has surrendered. Only the crew of a craft that is held by force
    /// fires at the one that holds it.
    pub fn attacks(&self, a: &Flown<'_>, b: &Flown<'_>) -> bool {
        let holds = b.holder == Some(a.seen.id);
        let is_docked = a.holder == Some(b.seen.id) && !a.by_force;
        let is_out_of_it = b.seen.vehicle.record.spared || a.has_given_up || b.has_given_up;
        !holds && !is_docked && !is_out_of_it && self.is_against(a, b)
    }

    /// Whether the side of `a` attacks the side of `b`.
    pub fn is_against(&self, a: &Flown<'_>, b: &Flown<'_>) -> bool {
        let (Some(a), Some(b)) = (a.camp, b.camp) else {
            return false;
        };
        self.attacks[a * self.camps.len() + b]
    }

    /// Whether `a` and `b` are on the same side.
    fn is_with(&self, a: &Flown<'_>, b: &Flown<'_>) -> bool {
        let (Some(from), Some(to)) = (a.camp, b.camp) else {
            return false;
        };
        let (one, other) = (self.camps[from], self.camps[to]);
        // Two crafts of the players can be enemies, for example in a duel.
        from == to
            || (one.party, one.faction) == (other.party, other.faction) && !self.is_against(a, b)
    }

    /// Whether the jammer of an enemy reaches `own`. Nobody can lock a missile then.
    fn is_jammed(&self, own: &Flown<'_>) -> bool {
        (self.jammers.iter().map(|at| &self.list[*at]))
            .any(|jammer| jammer.reaches(own) && self.is_against(jammer, own))
    }

    /// The crafts that the jammers of the crafts `ids` protect, by rising number. These are all
    /// crafts of the same side in reach, and the craft with the jammer itself.
    pub fn protected(&self, ids: &[SimId]) -> Vec<SimId> {
        let jammers: Vec<&Flown<'_>> = (self.jammers.iter().map(|at| &self.list[*at]))
            .filter(|jammer| ids.contains(&jammer.seen.id))
            .collect();
        let is_protected = |craft: &&Flown<'_>| {
            jammers.iter().any(|jammer| {
                jammer.seen.id == craft.seen.id
                    || jammer.reaches(craft) && self.is_with(jammer, craft)
            })
        };
        (self.list.iter().filter(is_protected))
            .map(|craft| craft.seen.id)
            .collect()
    }

    /// The crafts that the craft `own` can lock a missile on, or only the craft `only`
    /// when it is among them. The sensors have to see them now, which they did when the
    /// last look was not before `fresh_ms`. Nobody locks a missile on the own side, on a
    /// craft at the other end of a dock port or on one that dropped chaff a moment ago. A
    /// craft in the reach of an enemy's jammer cannot lock any.
    pub fn marks(
        &self,
        contacts: &Contacts,
        (own, aims): (SimId, Aims),
        fresh_ms: u64,
    ) -> Vec<Mark> {
        let is_gun = aims == Aims::Guns;
        let Some(own) = (self.find(own)).filter(|own| is_gun || !self.is_jammed(own)) else {
            return Vec::new();
        };
        let mark = |other: &Flown<'_>| Mark {
            id: other.seen.id,
            body: other.seen.body,
            is_foe: self.attacks(own, other),
        };
        let is_target = |other: &&Flown<'_>| {
            let is_held = other.holder == Some(own.seen.id) || own.holder == Some(other.seen.id);
            let is_hidden = other.fitting.has_chaff && !is_gun;
            !other.seen.is_disabled && !is_hidden && !is_held && !self.is_with(own, other)
        };
        // Whoever has no sensors sees everybody, but only guns can be aimed like that.
        if is_gun && matches!(Known::by(contacts, own), Known::All) {
            let others = self
                .list
                .iter()
                .filter(|other| other.seen.id != own.seen.id);
            return others.filter(is_target).map(mark).collect();
        }
        let mut known = contacts.of(own.seen.id);
        if let Aims::Missiles(Some(only)) = aims {
            let at = known.binary_search_by_key(&only, |contact| contact.craft);
            known = at.map_or(&[], |at| &known[at..=at]);
        }
        (known.iter())
            .filter(|contact| contact.seen_ms >= fresh_ms)
            .filter_map(|contact| self.find(contact.craft))
            .filter(is_target)
            .map(mark)
            .collect()
    }

    /// `other` as the craft `own` sees it. `known` says whether the sensors of the own one
    /// have found it. Until then it is no enemy.
    pub fn seen_by(
        &self,
        known: impl Fn() -> bool,
        own: &Flown<'_>,
        other: &Flown<'c>,
    ) -> SeenCraft<'c> {
        SeenCraft {
            is_foe: self.attacks(own, other) && known(),
            ..other.seen
        }
    }
}

impl Sky<'_, '_> {
    /// Every craft of the cell.
    pub fn flight<'c>(
        &self,
        catalog: &'c Arc<VehicleCatalog>,
        fittings: &'c mut Fittings,
        crafts: &Crafts<'_, '_>,
    ) -> Flight<'c> {
        fittings.look(catalog, part_rules(&self.rulebook.0), crafts);
        // The world lists the crafts in the same order both times.
        let fittings: &'c Fittings = fittings;
        let mut fittings = fittings.iter();
        let riders = self.riders();
        let followers = self.followers();
        let mut camps: Vec<Camp> = Vec::new();
        let mut list: Vec<Flown<'c>> = Vec::with_capacity(fittings.size_hint().0);
        list.extend((crafts.iter()).filter_map(
            |(id, craft, seats, systems, stats, pilot, helm, on)| {
                let vehicle = catalog.vehicle(craft.class)?;
                let (of_craft, fitting) = fittings.next()?;
                debug_assert_eq!(of_craft, id.0, "the fitting is that of another craft");
                let states = seats.map_or(&[][..], |seats| &seats.0);
                let of = |who: Option<SimId>| {
                    let at = riders.binary_search_by_key(&who?, |rider| rider.id).ok()?;
                    Some(riders[at])
                };
                let crew = || states.iter().filter_map(|seat| of(seat.occupant));
                let hands = |seat: &SeatState| match (seat.occupant, of(seat.occupant)) {
                    (None, _) => Hands::Empty,
                    (_, Some(rider)) if rider.player.is_none() => match rider.is_able {
                        true => Hands::Companion(rider.points),
                        false => Hands::Limp,
                    },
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
                    let camp = Camp::new(camp, id.0, &self.reputation.0);
                    (camps.iter().position(|known| *known == camp)).unwrap_or_else(|| {
                        camps.push(camp);
                        camps.len() - 1
                    })
                });
                let steering = seats.and_then(|seats| vehicle.steering(seats));
                let steers = steering.is_some_and(|nth| hands(&states[nth]) == Hands::Player);
                let own = systems.as_deref().zip(fitting.supply.as_ref());
                let is_disabled = fitting.is_disabled;
                let is_free = !is_disabled && craft.contact.craft().is_none();
                let has_given_up =
                    pilot.is_some_and(|pilot| !steers && pilot.choice == Choice::Surrender);
                let pilot = pilot.filter(|_| !steers && is_free);
                // The ship's own pilot flies in place of a player who lost the connection,
                // and the order waits.
                let helm = helm.filter(|_| pilot.is_none() && is_free);
                let pilot = (pilot.copied()).or_else(|| Some(helmsman(vehicle, helm?)));
                let gunners = match own {
                    Some(own) if !fitting.barrels.is_empty() => {
                        let hands: Vec<Hands> = states.iter().map(hands).collect();
                        let own = (own, &fitting.barrels[..]);
                        let named = vehicle.record.disconnect_by.as_deref();
                        let said = said_of(self.components.as_deref(), named, id.0);
                        let policy = (vehicle, vehicle.on_disconnect(said));
                        gunners(catalog, policy, (states, &hands), own, &self.rulebook.0)
                    }
                    _ => Vec::new(),
                };
                let of_missiles = followers.partition_point(|(target, _)| *target < id.0);
                let missiles = (followers[of_missiles..].iter())
                    .take_while(|(target, _)| *target == id.0)
                    .map(|(_, at)| {
                        let way = at.minus(craft.body.pos);
                        dot(way, way).sqrt()
                    });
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
                    fitting,
                    // Only a pilot asks for it.
                    locked: (own.filter(|_| pilot.is_some())).and_then(|own| {
                        let nth = vehicle.pilot_seat()?;
                        locked(catalog, vehicle, (nth, states.get(nth)?), own)
                    }),
                    pilot,
                    has_given_up,
                    helm: helm.copied(),
                    gunners,
                    lock: steering.and_then(|nth| states[nth].lock),
                    part: steering.and_then(|nth| states[nth].part),
                    crew: states.iter().filter_map(|seat| seat.occupant).collect(),
                    holder: craft.contact.craft(),
                    by_force: on.is_some_and(|on| matches!(on.slot, AttachSlot::Held(_))),
                    missile_m: missiles.reduce(fmin),
                })
            },
        ));
        list.sort_unstable_by_key(|craft| craft.seen.id);
        let attacks = (camps.iter().enumerate())
            .flat_map(|a| (camps.iter().enumerate()).map(move |b| (a, b)))
            .map(|(a, b)| self.attacks(side(a), side(b)))
            .collect();
        let jams = |(at, craft): (usize, &Flown<'_>)| craft.fitting.jam_m.map(|_| at);
        Flight {
            jammers: list.iter().enumerate().filter_map(jams).collect(),
            ids: list.iter().map(|craft| craft.seen.id).collect(),
            list,
            camps,
            attacks,
        }
    }

    /// The characters in seats, by rising number.
    fn riders(&self) -> Vec<Rider> {
        let lent = super::lent(&self.scripts.state.party);
        let mut riders: Vec<Rider> = (self.people.iter())
            .map(|(id, avatar, fighting, sheet, object)| {
                let player = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent);
                let points = || hand(&super::sheet_of(sheet, object), &self.rulebook.0);
                Rider {
                    id: id.0,
                    party: in_party(avatar, &fighting.0),
                    faction: fighting.0.faction,
                    player,
                    is_able: fighting.0.alive(),
                    points: player.map_or_else(points, |_| 0),
                }
            })
            .collect();
        riders.sort_unstable_by_key(|rider| rider.id);
        riders
    }

    /// The seat of the player who plays the character `who` in a seat of a craft.
    pub fn player(&self, who: SimId) -> Option<Seat> {
        let (id, avatar, ..) = self.people.iter().find(|(id, ..)| id.0 == who)?;
        let lent = super::lent(&self.scripts.state.party);
        super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)
    }

    /// The craft in which the character of the player `seat` sits, and the place of its
    /// seat in the craft. There is none for somebody who is knocked out, because such a
    /// character gives no orders.
    pub fn ship_of(&self, seat: Seat, crafts: &Crafts<'_, '_>) -> Option<(SimId, u8)> {
        let rider = self
            .riders()
            .into_iter()
            .find(|rider| rider.player == Some(seat) && rider.is_able)?;
        crafts
            .iter()
            .find_map(|(id, _, seats, ..)| Some((id.0, seats?.of(rider.id)?)))
    }

    /// Where the missiles are that follow a craft, by the rising number of that craft.
    fn followers(&self) -> Vec<(SimId, CraftPos)> {
        let mut followers: Vec<(SimId, CraftPos)> = (self.missiles.iter())
            .filter_map(|(missile, follows)| Some((follows.target?, missile.body.pos)))
            .collect();
        followers.sort_unstable_by_key(|(target, _)| *target);
        followers
    }

    /// Whether the side `a` attacks the side `b`. A level without the tables of a
    /// game knows only that the hostile factions attack the party.
    fn attacks(&self, a: Side, b: Side) -> bool {
        attacks((&self.combat, &self.reputation), a, b)
    }
}

/// [`attacks`] by the tables of the level and what the campaign changed about them.
pub(super) fn attacks(
    (combat, reputation): (&CombatLevel, &FactionReputation),
    a: Side,
    b: Side,
) -> bool {
    sim_world::factions::attacks(combat.repute.as_ref(), &reputation.0, a, b)
}

/// Whether the side `a` attacks the side `b` in `level`, after what the campaign `changed` about
/// the factions. The display marks enemies by it.
pub fn side_attacks(level: &Level, changed: &Adjustments, a: Side, b: Side) -> bool {
    sim_world::factions::attacks(level.repute(), changed, a, b)
}

/// Who carries out the order `helm` on a ship of the kind `vehicle`.
fn helmsman(vehicle: &VehicleDef, helm: &Helm) -> CraftPilot {
    let skill = vehicle.record.helmsman.as_deref().unwrap_or(HELMSMAN);
    CraftPilot {
        target: helm.target(),
        ..CraftPilot::new(InternId::of(skill), factions::NEUTRAL)
    }
}

/// The crafts of a cell now, for work that is not done by a stage of its own.
///
/// Such work can change the parts of a craft between two looks, and the world does not tell
/// these changes apart. So it does not use the fittings of the stages, and brings empty ones.
pub(super) fn flight_now<'c>(
    world: &mut World,
    catalog: &'c Arc<VehicleCatalog>,
    fittings: &'c mut Fittings,
) -> Flight<'c> {
    let mut state = SystemState::<(Sky<'_, '_>, Crafts<'_, '_>)>::new(world);
    let (sky, crafts) = state.get(world).expect("a world of the sim has all of it");
    sky.flight(catalog, fittings, &crafts)
}

/// Somebody of a side. `relation` compares the numbers to know whether both are the same
/// one, which two crafts never are, and to know whether both are in crews that board each
/// other. No character has a number this high. A craft with more than a faction of the game has
/// its own number.
pub(super) fn side((nth, camp): (usize, &Camp)) -> Side {
    Side {
        id: camp.own.map_or(u32::MAX - nth as u32, |craft| craft.0),
        faction: camp.faction,
        party: camp.party,
    }
}

/// How well a character with this sheet aims a gun and steers a vehicle: the Dexterity modifier
/// and the ranks in Awareness together.
pub(super) fn hand(sheet: &Sheet, book: &RuleBook) -> i32 {
    sheet.modifier(Ability::Dexterity) + sheet.skill_with_rules(skills::AWARENESS, book)
}

/// How much of a gunner's mistake and of the spread of the guns `points` take away, from 0 to 1.
pub(super) fn steadier(points: i32, book: &RuleBook) -> f32 {
    let rules = &book.vehicles.crew;
    fmin(points.max(0) as f32 * rules.aim_per_point, rules.aim_most)
}

/// The seats of a craft whose guns an AI gunner fires now. `barrels` are the guns of each seat.
///
/// A seat without anybody has a gunner when its record names one. A companion who is awake fires
/// too, and Dexterity and Awareness make the companion's aim better. A player who lost the connection is replaced only when the ship's own pilot
/// takes over as well. A player in another seat with the same guns keeps them.
fn gunners<'c>(
    catalog: &'c VehicleCatalog,
    (vehicle, on_disconnect): (&'c VehicleDef, DisconnectPolicy),
    (states, hands): (&[SeatState], &[Hands]),
    (own, barrels): ((&CraftSystems, &Supply), &'c [Vec<Barrel>]),
    book: &RuleBook,
) -> Vec<Gunning<'c>> {
    let of_players = |group: u8| {
        (vehicle.seats.iter().zip(hands))
            .any(|(seat, hands)| *hands == Hands::Player && seat.guns().any(|own| own == group))
    };
    (vehicle.seats.iter().zip(states).zip(hands).enumerate())
        .filter(|(nth, ((seat, state), hands))| {
            let is_manned = match hands {
                Hands::Player | Hands::Limp => false,
                Hands::Lost => on_disconnect == DisconnectPolicy::Ai,
                Hands::Companion(_) => true,
                Hands::Empty => seat.crew(state).is_some(),
            };
            is_manned && vehicle.has_gunner(*nth) && !seat.guns().any(of_players)
        })
        .filter_map(|(nth, ((seat, state), hands))| {
            let gunner = catalog.gunner_in(vehicle, (nth, state))?;
            let points = match hands {
                Hands::Companion(points) => *points,
                Hands::Empty => i32::from(seat.crew(state).unwrap_or(0)),
                Hands::Player | Hands::Lost | Hands::Limp => 0,
            };
            Some(Gunning {
                seat: nth,
                state: *state,
                gunner,
                aim_error_deg: gunner.record.aim_error_deg * (1.0 - steadier(points, book)),
                guns: &barrels[nth],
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
