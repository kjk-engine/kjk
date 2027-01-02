//! Which crafts of a large battle are simulated in a simpler way.
//!
//! The first stage that looks at the crafts asks the policy (`vehicle_api::DetailPolicy`),
//! and all later stages of the tick use the answer. No snapshot has it, because it follows
//! from where the players and the crafts are.

use bevy_ecs::prelude::{Query, Res, ResMut, Resource};
use bevy_ecs::system::SystemParam;
use collision::UNIT;
use rules::RuleBook;
use sim_core::SimId;
use sim_core::math::{Vec3, dot, fmin, sub};
use sim_world::Id;
use sim_world::craft::{ControlFrame, Seats};
use vehicle_api::{Detail, DetailLook, DetailNumbers, VehicleCatalog, details};

use super::craft_hooks::CraftTallies;
use super::craft_seats::Insides;
use super::craft_sky::{Flight, Flown};
use super::scripts::Scripts;
use super::{Avatar, Player};

/// The crafts that have simple detail in this tick, by rising number.
#[derive(Debug, Clone, Default, Resource)]
pub(super) struct SimpleCrafts(Vec<SimId>);

impl SimpleCrafts {
    pub fn has(&self, craft: SimId) -> bool {
        !self.0.is_empty() && self.0.binary_search(&craft).is_ok()
    }

    /// Whether the crew of `craft` moves the controls in the tick `tick`. The crews of
    /// simple crafts do so in one of `every` ticks, and not all of them in the same one.
    pub fn moves(&self, craft: SimId, tick: u64, every: u32) -> bool {
        !self.has(craft) || (tick + u64::from(craft.0)).is_multiple_of(u64::from(every.max(1)))
    }
}

/// What the crews of a large battle pressed in the last tick. The controls of a craft start
/// from nothing in every tick, and a simple crew that does not move them in this one keeps
/// to these. Every tick begins by making the list again from the controls of the crafts and the
/// triggers of their seats. A snapshot has both, so the list itself is in no snapshot and in no
/// `RewindPoint`.
#[derive(Debug, Clone, Default, Resource)]
pub(super) struct LastPressed {
    controls: Vec<(SimId, ControlFrame)>,
    /// The seats that fired, each with its triggers.
    fires: Vec<(SimId, u8, u8)>,
}

impl LastPressed {
    pub fn clear(&mut self) {
        if !self.controls.is_empty() {
            self.controls.clear();
            self.fires.clear();
        }
    }

    pub fn note(&mut self, craft: SimId, control: &ControlFrame, seats: &Seats) {
        self.controls.push((craft, *control));
        let fires = (seats.0.iter().zip(0..)).filter(|(state, _)| state.fires != 0);
        self.fires
            .extend(fires.map(|(state, seat)| (craft, seat, state.fires)));
    }

    /// The controls and the triggers have to be in the order of the crafts.
    pub fn sort(&mut self) {
        self.controls.sort_unstable_by_key(|(id, _)| *id);
        self.fires.sort_unstable();
    }

    pub fn control(&self, craft: SimId) -> Option<ControlFrame> {
        let at = self.controls.binary_search_by_key(&craft, |(id, _)| *id);
        at.ok().map(|at| self.controls[at].1)
    }

    /// The seats of `craft` that fired, and their triggers.
    pub fn fires(&self, craft: SimId) -> impl Iterator<Item = (usize, u8)> + '_ {
        let first = self.fires.partition_point(|(id, ..)| *id < craft);
        (self.fires[first..].iter())
            .take_while(move |(id, ..)| *id == craft)
            .map(|(_, seat, fires)| (usize::from(*seat), *fires))
    }
}

/// The players of a cell, who see the crafts.
#[derive(SystemParam)]
pub(super) struct Onlookers<'w, 's> {
    scripts: Res<'w, Scripts>,
    people: Query<'w, 's, (&'static Id, &'static Player, Option<&'static Avatar>)>,
    insides: Res<'w, Insides>,
    simple: ResMut<'w, SimpleCrafts>,
    pub tallies: ResMut<'w, CraftTallies>,
}

impl Onlookers<'_, '_> {
    /// All crafts have full detail.
    pub fn clear(&mut self) {
        if !self.simple.0.is_empty() {
            self.simple.0.clear();
        }
    }

    /// The characters of the players and where they are, in metres.
    fn players(&self) -> Vec<(SimId, Vec3)> {
        let lent = super::lent(&self.scripts.state.party);
        (self.people.iter())
            .filter(|(id, _, avatar)| {
                super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent).is_some()
            })
            .map(|(id, player, _)| (id.0, player.0.origin.map(|part| part * UNIT)))
            .collect()
    }

    /// Whether each craft of `flight` has one of `players` on board. Somebody is or was in the
    /// inside of a craft that has one, so it counts as a craft with a player.
    fn aboard(&self, flight: &Flight<'_>, players: &[(SimId, Vec3)]) -> Vec<bool> {
        let is_player = |who: &SimId| players.iter().any(|(id, _)| id == who);
        (flight.list.iter())
            .map(|craft| self.insides.has(craft.seen.id) || craft.crew.iter().any(is_player))
            .collect()
    }

    /// Whether each craft of `flight` has a player on board.
    pub fn with_players(&self, flight: &Flight<'_>) -> Vec<bool> {
        self.aboard(flight, &self.players())
    }

    /// Finds out which crafts have simple detail now.
    pub fn look(&mut self, flight: &Flight<'_>, catalog: &VehicleCatalog, book: &RuleBook) {
        self.clear();
        let most = usize::try_from(book.vehicles.detail.crafts).unwrap_or(usize::MAX);
        // An object that nobody flies costs nothing, so it takes no place of a ship away.
        let is_ship = |craft: &&Flown<'_>| craft.seen.vehicle.object.is_none();
        if flight.list.iter().filter(is_ship).count() <= most {
            return;
        }
        let players = self.players();
        let has_player = self.aboard(flight, &players);
        let crafts = || flight.list.iter().zip(&has_player);
        let mut eyes: Vec<Vec3> = players.into_iter().map(|(_, at)| at).collect();
        eyes.extend(
            crafts()
                .filter(|(_, has_player)| **has_player)
                .map(|(craft, _)| craft.seen.body.pos.metres_f32()),
        );
        let mut targets: Vec<SimId> = crafts()
            .filter(|(_, has_player)| **has_player)
            .filter_map(|(craft, _)| craft.lock)
            .collect();
        targets.sort_unstable();
        let is_ours = |id: Option<SimId>| {
            let at = id.and_then(|id| flight.place_of(id));
            at.is_some_and(|at| has_player[at])
        };
        let looks: Vec<DetailLook> = crafts()
            .filter(|(craft, _)| is_ship(craft))
            .map(|(craft, has_player)| {
                let at = craft.seen.body.pos.metres_f32();
                let nearest = (eyes.iter())
                    .map(|eye| {
                        let way = sub(at, *eye);
                        dot(way, way)
                    })
                    .reduce(fmin);
                let hunts = craft.pilot.is_some_and(|pilot| is_ours(pilot.target));
                let aims = || (craft.gunners.iter()).any(|gunning| is_ours(gunning.state.prey));
                DetailLook {
                    id: craft.seen.id,
                    vehicle: craft.seen.vehicle.id,
                    far_m: nearest.map_or(f32::MAX, f32::sqrt),
                    has_player: *has_player,
                    is_target: targets.binary_search(&craft.seen.id).is_ok(),
                    is_threat: hunts || aims(),
                }
            })
            .collect();
        let numbers = DetailNumbers {
            most,
            near_m: book.vehicles.detail.near_m,
        };
        let policy = catalog.details();
        let mut ranks: Vec<f32> = (looks.iter())
            .map(|look| policy.rank(look, &numbers))
            .collect();
        let most_rows = sim_core::craft::MOST_DETAILS_OF_TICK;
        (catalog.detail_changes()).change((&looks, &mut ranks), most_rows, |index, missed| {
            self.tallies.0.entry(index).or_default().missed += missed as u64;
        });
        self.simple.0.extend(
            (looks.iter().zip(details(&looks, &ranks, most)))
                .filter(|(_, detail)| *detail == Detail::Simple)
                .map(|(look, _)| look.id),
        );
    }
}
