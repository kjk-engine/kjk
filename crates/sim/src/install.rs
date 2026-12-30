//! Installing a module: the commit of the install transaction. The host
//! resolves everything first (the module's facts, its collision: a
//! `Level`), and only then calls `SimWorld::install`, which cannot fail
//! halfway: it builds the whole next state, then swaps the world.
//!
//! What happens, as a pure function of the state before and the level
//! (`assemble`), so a client given the same announcement reaches the same
//! snapshot, bit for bit:
//! - the module being left keeps its objects in the stash (KOTOR keeps a
//!   module as it was left), replacing an older stay there;
//! - the module arrived in takes its objects from the stash when it was
//!   visited before, else fresh from its facts (new ids, in the facts'
//!   order);
//! - each seat's player carries over (its id and seat; the first seat's
//!   switch as the party table has it, `SimWorld::settle_switch`), standing at the
//!   arrival: the door or waypoint the transition names, else the module's
//!   entry, moved onto the walkmesh when its height is off every floor
//!   there, dropped to the floor there, the next seats on free spots
//!   around it (an arrival over no floor: around the walkmesh's nearest
//!   face, else at the arrival itself, so an install never fails for want
//!   of room); each looks the arrival's way;
//! - the party's companions (creatures following a seat) come along as
//!   objects made in the new module (`snapshot::Spawned`, from their
//!   templates), keeping their ids, fights and sheets, on the next free
//!   spots; the module left does not keep them;
//! - a creature that one of them rides comes along with its riders in its
//!   seats, made anew from its template like a companion. It stands where its
//!   first rider would (`world::craft_mounts::Ride`);
//! - a trigger leading out that the arrival stands in already counts the
//!   player (and a guest's companion, as its seat) as inside, so arriving
//!   never fires it (nor bounces the party back); any other is entered;
//! - the first seat stands at the arrival's spot itself where the walkmesh
//!   there is floor, though a body's box does not fit (KOTOR's walker is a
//!   point: TSL's Peragus wakes the Exile in its kolto tank);
//! - wanderers stay behind (they belong to the placeholder world), the
//!   transition asked for is done, tick, time and random streams go on.

use crate::math::DetFloat as _;
use std::fmt;
use std::sync::Arc;

use collision::{CollisionWorld, Contents, Extents, Shape, UNIT};

use crate::combat::fighter::FighterSimExt as _;
use crate::combat::{Fighter, Sheet};
use crate::input::Seat;
use crate::instance::Instances;
use crate::math;
use crate::module::ObjectData;
use crate::module::{ModuleData, ObjectKind, Spot};
use crate::motion::{self, MotionState};
use crate::reconcile::{Held, Party, Report, drop_stale_left_code, reconcile, roster};
use crate::script::LibraryDigests;
use crate::snapshot::{
    CellId, EntityState, Kind, ObjectState, Place, SimId, Snapshot, SnapshotHash, Stashed,
};
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};
use crate::world::craft_mounts::Ride;
use crate::world::{Digests, Level, OwnShip, SimWorld, craft_entity, in_doorway};
use sim_core::OutOfLimits;
use sim_world::craft::CraftState;

/// Why an install (or a restore) did not happen. Nothing changed.
#[derive(Debug, Clone, PartialEq)]
pub enum InstallError {
    /// The level has no module to install.
    NoModule,
    /// A snapshot restored into a level other than its own: the modules
    /// they are ("" for none; the same name when their data differs).
    WrongLevel { snapshot: String, level: String },
    /// A snapshot's object the level's module does not have.
    UnknownObject { id: SimId },
    /// Those who came from another cell are not the ones of the snapshot.
    OtherVisitors,
    /// The module was left in a state taken with other data than the
    /// level's (another install, another build).
    StashChanged { module: String },
    /// A seat past the last a world holds (`MAX_SEATS`).
    Seat(Seat),
    /// A number is outside of its limits, such as that of the active cells.
    Limit(OutOfLimits),
    /// The code of these mods works only while one area is active, and the world has several.
    OneArea { mods: Vec<String> },
    /// A recording was made with stance sets that the level does not have
    /// exactly (`Recording::check_stances`). `missing` holds the names of the
    /// recording's sets that the level lacks. It is empty when the level only
    /// has more sets, or the same sets in another order.
    StanceSets { missing: Vec<String> },
    /// A recording was made under MDA in a level without stance sets, and
    /// the level here has sets (`Recording::check_stances`).
    NoStanceSets,
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = |module: &str| {
            if module.is_empty() {
                "no module".to_string()
            } else {
                module.to_string()
            }
        };
        match self {
            InstallError::NoModule => f.write_str("the level has no module"),
            InstallError::WrongLevel { snapshot, level } => write!(
                f,
                "the state was made in {}, the level here is {} (or their data differ)",
                name(snapshot),
                name(level)
            ),
            InstallError::UnknownObject { id } => {
                write!(f, "entity {} is no object of the level's module", id.0)
            }
            InstallError::OtherVisitors => {
                f.write_str("the visitors of the cell do not fit the snapshot's objects")
            }
            InstallError::StashChanged { module } => {
                write!(f, "{module} was left with other module data than this")
            }
            InstallError::Seat(seat) => write!(
                f,
                "seat {}: a world holds seats 0 to {}",
                seat.0,
                crate::world::MAX_SEATS - 1
            ),
            InstallError::Limit(broken) => broken.fmt(f),
            InstallError::OneArea { mods } => write!(
                f,
                "several areas are active at once in this game, and these mods do not say that they work with that: {}. Turn them off, or ask their authors for `multi_cell = true` under `[streaming]` in `mod.toml`",
                mods.join(", ")
            ),
            InstallError::StanceSets { missing } if missing.is_empty() => f.write_str(
                "this recording needs other Movie Duels stance sets than this machine has",
            ),
            InstallError::StanceSets { missing } => write!(
                f,
                "this recording needs Movie Duels' stance sets, and this machine lacks: {}",
                missing.join(", ")
            ),
            InstallError::NoStanceSets => f.write_str(
                "this recording was made without Movie Duels stance sets, and this machine has them",
            ),
        }
    }
}

impl std::error::Error for InstallError {}

impl From<OutOfLimits> for InstallError {
    fn from(broken: OutOfLimits) -> Self {
        Self::Limit(broken)
    }
}

/// A module stamped with other data than this build reads it with (its
/// `Place::digest`): a save's own, or one it left behind, taken on with
/// the level's digest (the save migrations design, part 3). kjk reading the
/// same game differently (collision, nav, anims, scripts) or the player's
/// files changing leaves the saved state as right as it was; another game,
/// module or player count is still refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restamp {
    pub module: String,
    pub from: [u8; 32],
    pub to: [u8; 32],
}

impl Restamp {
    /// Whether `stamped` is `here`, or is but for its digest (a module's
    /// name in any case: a story restore keeps the modules left by their
    /// lowercase names).
    pub fn matches(stamped: &Place, here: &Place) -> bool {
        stamped.game == here.game
            && stamped.module.eq_ignore_ascii_case(&here.module)
            && stamped.players == here.players
    }

    /// `stamped` taken on as `here`: none when it is `here` already or is
    /// another place.
    pub fn of(stamped: &Place, here: &Place) -> Option<Restamp> {
        (Restamp::matches(stamped, here) && stamped.digest != here.digest).then(|| Restamp {
            module: here.module.clone(),
            from: stamped.digest,
            to: here.digest,
        })
    }
}

impl fmt::Display for Restamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let short = |digest: &[u8; 32]| -> String {
            digest[..4]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        };
        write!(
            f,
            "{} data changed since the save ({} → {}), re-stamped",
            self.module,
            short(&self.from),
            short(&self.to)
        )
    }
}

impl SimWorld {
    /// What installing `level` re-stamps: the module's place left behind
    /// with other data, if it was (`assemble` takes it on).
    pub fn stale_stamp(&self, level: &Level) -> Option<Restamp> {
        let here = level.place()?;
        self.stash()
            .iter()
            .find(|stashed| stashed.place.module.eq_ignore_ascii_case(&here.module))
            .and_then(|stashed| Restamp::of(&stashed.place, &here))
    }

    /// Installs `level`'s module, arriving at the door or waypoint tagged
    /// `arrival` (else the module's entry): see the module documentation.
    /// The world is unchanged on an error.
    pub fn install(
        &mut self,
        level: Level,
        arrival: Option<&str>,
    ) -> Result<Snapshot, InstallError> {
        self.settle_switch();
        let before = self.snapshot();
        let mut party = self.script_state().party.clone();
        let kept = kept_templates(&party, &before, self.level(), &level);
        keep_templates(&mut party, &kept);
        let level = with_party_templates(level, &party);
        // All of the party table's members come along, following or not
        // (KOTOR places the whole party at a module's arrival).
        let members = members(&party);
        let lent = crate::world::lent(&party);
        let items = &self.script_state().items;
        let lifetimes: std::collections::BTreeMap<
            (String, String),
            sim_core::hooks::ComponentLifetime,
        > = {
            let tables = self.mod_components();
            tables
                .descriptors()
                .iter()
                .enumerate()
                .map(|(idx, d)| {
                    (
                        (d.mod_id.clone(), d.component_id.clone()),
                        tables.lifetime(idx),
                    )
                })
                .collect()
        };
        let (mut after, reconciled, fallback) = assemble(
            &before,
            &level,
            arrival,
            Some(self.level()),
            &members,
            items,
            lent,
            &lifetimes,
        )?;
        // Under MDA the fighters placed take the stance sets the level's
        // table gives them. Under JA's rules this leaves them alone.
        crate::world::stances::restance_snapshot(&mut after, &level);
        let empty = crate::inventory::Catalog::new([]);
        let catalog = |level: &Level| level.scripts().map(|library| library.items().clone());
        let (last, next_catalog) = (catalog(self.level()), catalog(&level));
        // The world in the next module plays by the same rule book, built-in
        // combat modes, and mod settings.
        let level = if !level.combat_modes().has_builtin_modes()
            && self.level().combat_modes().has_builtin_modes()
        {
            level.with_combat_modes(self.level().combat_modes().builtin_only())
        } else {
            level
        };
        let level = match (
            level.explicit_stage_plugins(),
            self.level().explicit_stage_plugins(),
        ) {
            (None, Some(plugins)) => level.with_stage_plugins(Arc::clone(plugins)),
            _ => level,
        };
        let mut next = SimWorld::from_snapshot_with_rules(&after, level, self.rule_book())?;
        *next.mod_settings_mut() = self.mod_settings().clone();
        // Every companion standing in the module left is kept by the party
        // table as it stands (TSL's executable does so at a module change).
        let objects = crate::Instances::in_snapshot(self.level(), &before);
        let mut carried = self.take_scripts();
        keep_templates(&mut carried.state.party, &kept);
        crate::script::keep_standing(&mut carried.state, &before, &objects);
        // What waits in the module left stays with it (its objects: those
        // that did not come along), to go on when the party is back.
        if let Some(place) = &before.place {
            let come: std::collections::BTreeSet<u32> =
                after.entities.iter().map(|entity| entity.id.0).collect();
            let stay: std::collections::BTreeSet<u32> = before
                .entities
                .iter()
                .filter(|entity| {
                    matches!(entity.kind, Kind::Object(..)) && !come.contains(&entity.id.0)
                })
                .map(|entity| entity.id.0)
                .collect();
            carried
                .state
                .leave_module(&place.module, &stay, before.time_ms);
        }
        carried.state.carry_known(
            last.as_ref().unwrap_or(&empty),
            next_catalog.as_ref().unwrap_or(&empty),
        );
        // What the module left waiting in scripts it lacks, or that changed
        // since, cannot be resumed.
        let dropped = match (next.level().scripts(), &after.place) {
            (Some(library), Some(place)) => {
                drop_stale_left_code(library, &mut carried.state, &place.module)
            }
            _ => Vec::new(),
        };
        // A host that keeps the events of mods goes on with that in the next module.
        let kept = std::mem::take(&mut *self.world.resource_mut::<crate::events::KeptEvents>());
        *self = next;
        *self.world.resource_mut::<crate::events::KeptEvents>() = kept;
        self.enter_module(carried);
        if let Some(report) = reconciled {
            self.reconciled_with(report);
        }
        self.dropped_code_with(dropped);
        self.arrival_fallback_with(fallback);
        Ok(after)
    }
}

/// Those who come into a module from other cells of a universe.
#[derive(Debug, Default)]
pub(crate) struct Arriving {
    /// The bodies that players play, by rising seat.
    pub players: Vec<(Seat, SimId)>,
    /// Their companions, and the own characters of players who play a companion.
    pub companions: Vec<SimId>,
    /// No other player is in the module.
    pub is_first: bool,
    /// The creatures that they ride. All of them stand on the ground until they have arrived.
    pub rides: Vec<Ride>,
}

impl Arriving {
    fn has(&self, id: SimId) -> bool {
        self.companions.contains(&id)
            || self.players.iter().any(|(_, own)| *own == id)
            || self.rides.iter().any(|ride| ride.mount == id)
    }
}

impl SimWorld {
    /// Those in `who` have just come into this cell. They stand where an install puts the
    /// party that arrives at the door or the waypoint `tag`, and the scripts of the module
    /// hear of them.
    pub(crate) fn receive(&mut self, tag: &str, who: &Arriving) {
        let level = self.level().clone();
        let here = self.snapshot();
        let instances = Instances::in_snapshot(&level, &here);
        let others: Vec<EntityState> = (here.entities.iter())
            .filter(|entity| !who.has(entity.id))
            .copied()
            .collect();
        let spot = level.module().map_or(
            Spot {
                position: [0.0; 3],
                yaw: 0.0,
            },
            |module| {
                let spot = arrival_spot(module, Some(tag), &instances, &others);
                onto_walkmesh(&level, spot)
            },
        );
        let states = level.states(objects(&others));
        let stands = |entity: &&EntityState| matches!(entity.kind, Kind::Avatar(_));
        let taken: Vec<([f32; 3], f32)> = (others.iter().filter(stands))
            .filter_map(|entity| Some((entity.player?.origin, APART)))
            .collect();
        let count = who.players.len();
        let placed = stand_players(&level, states.as_deref(), spot, &taken, count);
        let by_index: std::collections::BTreeMap<u32, ObjectState> = objects(&others)
            .map(|(index, state)| (index, *state))
            .collect();
        let object_state = |index: u32| {
            let state = by_index.get(&index).copied();
            state.unwrap_or_else(ObjectState::default)
        };
        let space_of = |entity: &EntityState| {
            let facts = instances.of_entity(entity);
            crate::world::strikes::humanoid_space(facts.map_or(0.0, |facts| facts.personal_space))
        };
        let mut stood: Vec<([f32; 3], f32)> = (placed.origins.iter())
            .map(|origin| (*origin, crate::world::strikes::humanoid_space(0.0)))
            .chain(others.iter().filter_map(|entity| {
                let alive = entity.fighter.is_none_or(|fighter| fighter.alive());
                alive.then_some((entity.player?.origin, space_of(entity)))
            }))
            .collect();
        let mut at: Vec<(SimId, [f32; 3])> = (who.players.iter().map(|(_, id)| *id))
            .zip(placed.origins.iter().copied())
            .collect();
        let mut passing = std::collections::BTreeMap::new();
        for id in &who.companions {
            let Some(entity) = here.entities.iter().find(|entity| entity.id == *id) else {
                continue;
            };
            let space = space_of(entity);
            let states = states.as_deref();
            let origin = placed.companion(&level, states, &stood, space, &object_state);
            stood.push((origin, space));
            passing.insert(*id, inside_of(origin, &at));
            at.push((*id, origin));
        }
        for ride in &who.rides {
            // The creature stands where its first rider would.
            let is_rider = |id: SimId| ride.riders.iter().any(|(rider, _)| *rider == id);
            let Some((_, origin)) = at.iter().copied().find(|(id, _)| is_rider(*id)) else {
                continue;
            };
            let on_foot: Vec<(SimId, [f32; 3])> = (at.iter())
                .filter(|(id, _)| !is_rider(*id))
                .copied()
                .collect();
            passing.insert(ride.mount, inside_of(origin, &on_foot));
            at.push((ride.mount, origin));
        }
        let now_ms = here.time_ms;
        let mut bodies = self.world.query::<(
            &sim_world::Id,
            &mut sim_world::Player,
            Option<&mut sim_world::Fighting>,
        )>();
        for (id, mut player, fighting) in bodies.iter_mut(&mut self.world) {
            let Some((_, origin)) = at.iter().find(|(of, _)| *of == id.0) else {
                continue;
            };
            let command_angles = player.0.command_angles;
            player.0 = MotionState::standing(*origin, spot.yaw);
            player.0.command_angles = command_angles;
            player.0.set_view([0.0, spot.yaw, 0.0]);
            if let Some(passing) = passing.get(&id.0) {
                player.0.jam.passing = *passing;
            }
            if let Some(mut fighting) = fighting
                && let Some(fighter) = arrived(Some(fighting.0))
            {
                fighting.0 = fighter;
            }
        }
        for ride in &who.rides {
            ride.mount_up(&mut self.world);
        }
        self.enters_exits(&level, who);
        if who.is_first {
            let mut module = self.world.resource_mut::<crate::world::Module>();
            module.fade = Some(crate::snapshot::Fade::level_load(now_ms));
            module.world_fade_in = crate::snapshot::WorldFadeIn::AfterArrival;
        }
        let fallback = placed.fallback.map(|how| how.told(&level, &spot));
        self.arrival_fallback_with(fallback);
        self.greet(who);
    }

    /// Whoever arrives in a trigger that leads out, or in an open doorway, does not enter it.
    fn enters_exits(&mut self, level: &Level, who: &Arriving) {
        let world = &mut self.world;
        let mut bodies = world.query::<(&sim_world::Id, &sim_world::Player)>();
        let players: Vec<(u64, MotionState)> = (bodies.iter(world))
            .filter_map(|(id, player)| {
                let (seat, _) = who.players.iter().find(|(_, own)| *own == id.0)?;
                Some((crate::party::bit(*seat), player.0))
            })
            .collect();
        let mut objects = world.query::<&mut sim_world::Object>();
        for mut object in objects.iter_mut(world) {
            let Some(facts) = object.facts.clone() else {
                continue;
            };
            let what = (facts.kind, object.index);
            let inside = (players.iter())
                .filter(|(_, player)| arrives_in_exit(level, what, &facts, &object.state, player))
                .fold(0, |bits, (bit, _)| bits | bit);
            if object.state.tenants | inside != object.state.tenants {
                object.state.tenants |= inside;
            }
        }
    }
}

/// The party table's members' creatures, each with its template.
pub(crate) fn members(party: &crate::script::party::Party) -> Vec<(u32, String)> {
    party
        .members
        .iter()
        .filter_map(|npc| {
            let slot = party.available.get(npc)?;
            Some((slot.object?, slot.template.clone()))
        })
        .collect()
}

/// The templates of the party table's companions that `next`'s library
/// lacks and the table has not kept yet, read from their creatures in the
/// module being left (`before`, made in `old`), by `NPC_*` number. A save
/// from before companions made available by object kept their creature
/// has no template kept for them. TSL's executable keeps the whole creature in its party
/// table at a module change, so such a companion is made in a module that
/// does not ship its template. TSL's Telos needs it. The player plays the
/// droid B-4D4, whose template only the Ithorian compound and the Czerka
/// offices ship. Taken through the docks (201TEL), the droid arrived there
/// without its facts, so the portrait at the bottom left was blank. At the
/// next module change the droid was left behind, and the player was their
/// own character again.
fn kept_templates(
    party: &crate::script::party::Party,
    before: &Snapshot,
    old: &Level,
    next: &Level,
) -> Vec<(u8, std::sync::Arc<[u8]>)> {
    let Some(library) = next.scripts() else {
        return Vec::new();
    };
    let instances = Instances::in_snapshot(old, before);
    party
        .available
        .iter()
        .filter(|(_, npc)| npc.template_data.is_none() && library.creature(&npc.template).is_none())
        .filter_map(|(number, npc)| {
            let id = npc.object?;
            let entity = before.entities.iter().find(|entity| entity.id.0 == id)?;
            let facts = instances
                .of_entity(entity)
                .filter(|facts| facts.kind == ObjectKind::Creature)?;
            Some((*number, crate::pack::creature_bytes(facts).into()))
        })
        .collect()
}

/// The templates `kept_templates` read, kept in `party`'s table.
fn keep_templates(party: &mut crate::script::party::Party, kept: &[(u8, std::sync::Arc<[u8]>)]) {
    for (number, data) in kept {
        if let Some(npc) = party.available.get_mut(number) {
            npc.template_data = Some(data.clone());
        }
    }
}

/// `level` with the creature templates the party table kept for its
/// companions (`party::Npc::template_data`). A companion made available by
/// a module's own template is made, and carried in, as itself where
/// another module does not ship that template (KOTOR's table keeps the
/// creature). Where the module ships its own template of the same name,
/// the companion is made from that template, but with the portrait of the
/// creature the table kept. TSL's 203TEL and 209TEL ship an `n_b4d4` whose
/// portrait row is empty, so the droid B-4D4 that the player took there
/// from 204TEL had no portrait. The original game loads the whole kept
/// creature, portrait included.
pub(crate) fn with_party_templates(level: Level, party: &crate::script::party::Party) -> Level {
    let Some(library) = level.scripts() else {
        return level;
    };
    let kept: std::collections::BTreeMap<String, std::sync::Arc<crate::module::ObjectData>> = party
        .available
        .values()
        .filter_map(|npc| {
            let facts = crate::pack::creature_of(
                npc.template_data.as_deref()?,
                crate::wire::Versions::THIS_BUILD,
            )
            .ok()?;
            let facts = match library.creature(&npc.template) {
                None => facts,
                Some(own) if facts.portrait.is_some() && facts.portrait != own.portrait => {
                    crate::module::ObjectData {
                        portrait: facts.portrait,
                        ..(**own).clone()
                    }
                }
                Some(_) => return None,
            };
            Some((npc.template.clone(), std::sync::Arc::new(facts)))
        })
        .collect();
    level.with_companions(kept)
}

/// A companion of the party in `before` (a creature following a seat), with
/// its template and sheet from its instance in `old`, the level it was in.
fn companions(before: &Snapshot, old: Option<&Level>) -> Vec<(EntityState, String)> {
    let Some(old) = old else {
        return Vec::new();
    };
    let instances = Instances::in_snapshot(old, before);
    before
        .entities
        .iter()
        .filter(|entity| entity.fighter.is_some_and(|f| f.mind.leader.is_some()))
        .filter_map(|entity| {
            let Kind::Object(ObjectKind::Creature, index) = entity.kind else {
                return None;
            };
            let facts = instances.get(index)?;
            let entity = EntityState {
                sheet: entity.sheet.or(facts.sheet),
                ..*entity
            };
            Some((entity, facts.template.clone()))
        })
        .collect()
}

/// The creatures that the players and `companions` ride in `before`, each with its template. A
/// creature stays behind when `to`, the level that they go to, does not know its template.
fn rides(
    before: &Snapshot,
    (from, to): (&Level, &Level),
    companions: &[(EntityState, String)],
) -> Vec<(Ride, EntityState, String)> {
    let players = (before.entities.iter())
        .filter(|entity| matches!(entity.kind, Kind::Avatar(_)))
        .map(|entity| entity.id);
    let who = players
        .chain(companions.iter().map(|(entity, _)| entity.id))
        .collect();
    let rides = Ride::all_in(from.vehicles(), &before.crafts, &who);
    if rides.is_empty() {
        return Vec::new();
    }
    let instances = Instances::in_snapshot(from, before);
    (rides.into_iter())
        .filter_map(|ride| {
            let mut all = before.entities.iter();
            let mount = all.find(|entity| entity.id == ride.mount)?;
            let facts = instances.of_entity(mount)?;
            to.template(ObjectKind::Creature, &facts.template)?;
            let mount = EntityState {
                sheet: mount.sheet.or(facts.sheet),
                ..*mount
            };
            Some((ride, mount, facts.template.clone()))
        })
        .collect()
}

/// Puts the riders of `ride` into their seats. The creature stands where the first of them
/// stands in `entities`, and it looks along `yaw`. The answer is its body, and what all of them
/// have of a craft. `state` is what the creature had.
fn seated(
    ride: &Ride,
    level: &Level,
    state: Option<&(SimId, CraftState)>,
    (entities, yaw): (&mut [EntityState], f32),
) -> Option<(MotionState, Vec<(SimId, CraftState)>)> {
    let is_rider = |id: SimId| ride.riders.iter().any(|(rider, _)| *rider == id);
    let (first, _) = ride.riders.first()?;
    let first = entities.iter().find(|entity| entity.id == *first)?;
    let origin = first.player?.origin;
    let mut player = MotionState::standing(origin, yaw);
    player.set_view([0.0, yaw, 0.0]);
    let on_foot: Vec<(SimId, [f32; 3])> = (entities.iter())
        .filter(|entity| matches!(entity.kind, Kind::Avatar(_)) && !is_rider(entity.id))
        .filter_map(|entity| Some((entity.id, entity.player?.origin)))
        .collect();
    player.jam.passing = inside_of(origin, &on_foot);
    let (own, riders) = ride.arrived(level.vehicles(), &state?.1, &player)?;
    let mut crafts = vec![(ride.mount, own)];
    for (who, state, at) in riders {
        if let Some(entity) = entities.iter_mut().find(|entity| entity.id == who) {
            entity.position = at;
            if let Some(player) = &mut entity.player {
                player.origin = math::scale(at, 1.0 / UNIT);
            }
            crafts.push((who, state));
        }
    }
    Some((player, crafts))
}

/// Puts the ship of the players into the area with `players` and `companions` in its seats.
/// Returns what all of them have of a craft.
fn on_board(
    entities: &mut Vec<EntityState>,
    ship: &mut OwnShip,
    ids: &mut sim_world::NextId,
    (players, companions): (&[SimId], &[SimId]),
) -> Vec<(SimId, CraftState)> {
    let (Some(id), Some(body)) = (ids.take(), ship.craft.body) else {
        return Vec::new();
    };
    let seated = ship.seat(id, players, companions);
    let mut crafts: Vec<(SimId, CraftState)> = Vec::new();
    for (who, on, at) in seated {
        let Some(entity) = entities.iter_mut().find(|entity| entity.id == who) else {
            continue;
        };
        entity.position = at;
        if let Some(player) = &mut entity.player {
            player.origin = math::scale(at, 1.0 / UNIT);
        }
        let state = CraftState {
            attached: Some(on),
            ..CraftState::default()
        };
        crafts.push((who, state));
    }
    entities.push(craft_entity(id, &body));
    crafts.push((id, ship.craft.clone()));
    crafts.sort_unstable_by_key(|(id, _)| *id);
    crafts
}

/// The party members (`party`: each with its box origin, units) whose boxes
/// a companion put at `origin` stands inside, as its `Jam::passing` names
/// them. An arrival with no room round it (the narrow way into Taris's
/// sewers) puts companions on the player's own place. They walk through
/// each other until they have parted, else each holds the other where it is.
fn inside_of(origin: [f32; 3], party: &[(SimId, [f32; 3])]) -> [u32; 2] {
    let mut inside = party
        .iter()
        .filter(|(_, other)| {
            (0..2).all(|axis| (origin[axis] - other[axis]).abs() < 2.0 * motion::HALF_WIDTH)
                && (origin[2] - other[2]).abs() < motion::STAND_HEIGHT - motion::SOLE_Z
        })
        .map(|(id, _)| id.0 | crate::world::BODY);
    std::array::from_fn(|_| inside.next().unwrap_or(0))
}

/// A party member carried into a module: the downed arrive standing at 1
/// HP (I30 P11; an arrival is out of combat), clear of every timed effect.
/// One a script hid in the module left is drawn in the new one, because
/// the games keep that flag on the object in its area.
fn arrived(fighter: Option<Fighter>) -> Option<Fighter> {
    fighter.map(|mut fighter| {
        if fighter.downed() {
            fighter.rise(crate::falls::RISE_HP, 0);
        }
        // An unconscious one wakes, and no move of a mod goes on in another module.
        if fighter.unconscious() {
            fighter.rise(1, 0);
        }
        fighter.lock = None;
        fighter.hidden = false;
        // Leaving an area ends any in-progress fight and drops targets left behind.
        fighter.combat_until = 0;
        fighter.target = None;
        fighter
    })
}

/// The state after installing `level`'s module over `before`, made in
/// `old` (none for a world's first module), the party table's `members`
/// (each one's creature and template) coming along whether they follow a
/// seat or not: one left behind in the module left, or in another's stash
/// (the dark side's Bastila at her Battle Meditation on the Star Forge,
/// whose lines the ceremony after it says), arrives with the party, as
/// KOTOR places the whole party at a module's arrival. With it, what
/// reconciling the module left with the level's placements did, if it ran
/// (`items`: every item in play, for what the party stored in it), and
/// where the party stood instead when its arrival is over no floor.
/// `lent` is the companion leading the party, if one does
/// (`crate::world::lent`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn assemble(
    before: &Snapshot,
    level: &Level,
    arrival: Option<&str>,
    old: Option<&Level>,
    members: &[(u32, String)],
    items: &crate::inventory::Items,
    lent: Option<SimId>,
    lifetimes: &std::collections::BTreeMap<(String, String), sim_core::hooks::ComponentLifetime>,
) -> Result<(Snapshot, Option<Report>, Option<String>), InstallError> {
    use sim_core::hooks::ComponentLifetime;
    let lifetime_of = |sec: &crate::components::ComponentSection| -> ComponentLifetime {
        lifetimes
            .get(&(sec.mod_id.clone(), sec.component_id.clone()))
            .copied()
            .unwrap_or(ComponentLifetime::Entity)
    };
    let module = level.module().cloned().ok_or(InstallError::NoModule)?;
    let mut place = level.place().ok_or(InstallError::NoModule)?;
    let mut stash = before.stash.to_vec();
    let mut ids = before.ids;
    let mut next_cell = before.next_cell;
    let mut active_all = Vec::new();
    let mut game_all = Vec::new();
    for sec in &before.mod_components {
        match lifetime_of(sec) {
            ComponentLifetime::Area => {}
            ComponentLifetime::Game => game_all.push(sec.clone()),
            ComponentLifetime::Entity => active_all.push(sec.clone()),
        }
    }
    let mut active_auth = Vec::new();
    let mut game_auth = Vec::new();
    for sec in &before.authority_components {
        match lifetime_of(sec) {
            ComponentLifetime::Area => {}
            ComponentLifetime::Game => game_auth.push(sec.clone()),
            ComponentLifetime::Entity => active_auth.push(sec.clone()),
        }
    }
    let mut pulled_all = Vec::new();
    let mut pulled_auth = Vec::new();
    // A minigame's area takes no companions: they wait in the module left
    // (its stash, below) and arrive with the party in the next. Peragus's
    // hangar turret ships its own Atton, out of the troopers' way, to speak
    // its scenes; the party's Atton carried in stood in the hangar, fought
    // the troopers as they came and fell in the turret's fire, and its last
    // scene (turend, his) never began.
    let minigame = level.minigame().is_some();
    // Where ships fight, the companions who follow the players get the seats that are
    // free. The others wait like those of a minigame.
    let mut ship = OwnShip::of(level);
    let mut companions = match (minigame, &ship) {
        (true, None) => Vec::new(),
        (true, Some(ship)) => {
            let is_player = |entity: &&EntityState| matches!(entity.kind, Kind::Avatar(_));
            let players = before.entities.iter().filter(is_player).count();
            let mut companions = companions(before, old);
            companions.truncate(ship.free_for_companions(players));
            companions
        }
        (false, _) => companions(before, old),
    };
    for (id, template) in members.iter().filter(|_| !minigame) {
        if companions.iter().any(|(c, _)| c.id.0 == *id) {
            continue;
        }
        let here = before
            .entities
            .iter()
            .find(|entity| entity.id.0 == *id)
            .copied();
        let left = here.or_else(|| {
            stash.iter_mut().find_map(|stashed| {
                let at = stashed
                    .entities
                    .iter()
                    .position(|entity| entity.id.0 == *id)?;
                let entity = stashed.entities.remove(at);
                let pulled =
                    crate::components::take_from_sections(&mut stashed.mod_components, |eid| {
                        eid == entity.id
                    });
                crate::components::merge_sections(&mut pulled_all, pulled);
                let pulled = crate::components::take_from_sections(
                    &mut stashed.authority_components,
                    |eid| eid == entity.id,
                );
                crate::components::merge_sections(&mut pulled_auth, pulled);
                Some(entity)
            })
        });
        if let Some(entity) = left.filter(|entity| entity.fighter.is_some_and(|f| f.alive())) {
            companions.push((entity, template.clone()));
        }
    }
    // The creatures that they ride come along too.
    let rides = match old.filter(|_| !minigame) {
        Some(old) => rides(before, (old, level), &companions),
        None => Vec::new(),
    };
    let following = |entity: &EntityState| {
        companions.iter().any(|(c, _)| c.id == entity.id)
            || rides.iter().any(|(ride, ..)| ride.mount == entity.id)
    };
    if let Some(current) = &before.place {
        // A fight between ships begins anew each time, so its ships do not stay.
        let is_fight = old.is_some_and(|old| old.ship_fight().is_some());
        let objects: Vec<EntityState> = before
            .entities
            .iter()
            .filter(|entity| {
                (matches!(entity.kind, Kind::Object(..))
                    || (entity.kind == Kind::Craft && !is_fight))
                    && !following(entity)
                    && !matches!(entity.going, Some(crate::snapshot::Going::Departs(_)))
            })
            .map(|entity| EntityState {
                object: entity.object.map(|object| ObjectState {
                    tenants: 0,
                    ..object
                }),
                ..*entity
            })
            .collect();
        let mut stashed_ids: Vec<SimId> = objects.iter().map(|e| e.id).collect();
        stashed_ids.sort_unstable();
        // Vehicles stay in the area. A seat of somebody who goes on is free when
        // the party comes back (`craft_seats::vehicle_seats`).
        let crafts = (before.crafts.iter())
            .filter(|(id, _)| stashed_ids.binary_search(id).is_ok())
            .cloned()
            .collect();
        let stashed_all = crate::components::take_from_sections(&mut active_all, |eid| {
            stashed_ids.binary_search(&eid).is_ok()
        });
        let stashed_auth = crate::components::take_from_sections(&mut active_auth, |eid| {
            stashed_ids.binary_search(&eid).is_ok()
        });
        stash.retain(|stashed| !stashed.place.module.eq_ignore_ascii_case(&current.module));
        stash.push(Stashed {
            place: current.clone(),
            entities: objects,
            spawned: before.spawned.to_vec(),
            roster: before.roster.as_deref().cloned(),
            mod_components: stashed_all,
            authority_components: stashed_auth,
            // The arrival made the ones its stash entry had (`reconcile`).
            awaited: Vec::new(),
            crafts,
        });
    }
    // The area as it was left, else its placements anew (new ids, in their
    // order).
    let mut stashed = stash
        .iter()
        .position(|stashed| stashed.place.module.eq_ignore_ascii_case(&place.module))
        .map(|at| stash.remove(at));
    if let Some(stashed) = &stashed {
        place.cell = stashed.place.cell;
        next_cell = next_cell.max(place.cell.0.saturating_add(1));
    } else {
        place.cell = CellId(next_cell);
        next_cell = next_cell.saturating_add(1);
    }
    // Left with other data than the level's: re-stamped when only the
    // digest moved (`Restamp`), as a save loads after an update.
    if stashed
        .as_ref()
        .is_some_and(|stashed| !Restamp::matches(&stashed.place, &place))
    {
        return Err(InstallError::StashChanged {
            module: place.module,
        });
    }
    // Its objects brought onto the level's placements when the data moved
    // or it was left before rosters were kept (`crate::reconcile`).
    let reconciled = stashed
        .as_mut()
        .filter(|stashed| stashed.roster.is_none() || Restamp::of(&stashed.place, &place).is_some())
        .map(|stashed| {
            let party = Party { members, items };
            let held = Held {
                entities: &mut stashed.entities,
                spawned: &mut stashed.spawned,
                roster: &mut stashed.roster,
                awaited: &mut stashed.awaited,
                ids: &mut ids,
                snap: Restamp::of(&stashed.place, &place).is_some(),
            };
            reconcile(held, level, &party)
        });
    // The placements as the module was first installed: kept through the
    // stash, taken from the level only when it is planned anew.
    let roster = match &stashed {
        Some(stashed) => stashed.roster.clone().map(Arc::new),
        None => Some(Arc::new(roster(level.placed()))),
    };
    let made = stashed.as_ref().map_or(&[][..], |stashed| &stashed.spawned);
    let mut instances = Instances::of(level, made);
    let (mut returned_all, mut returned_auth) = (Vec::new(), Vec::new());
    let mut crafts;
    let mut entities = match stashed {
        Some(stashed) => {
            returned_all = stashed.mod_components;
            returned_auth = stashed.authority_components;
            crafts = stashed.crafts;
            stashed.entities
        }
        None => {
            let numbers: Vec<u32> = instances.placements().map(|(index, _)| index).collect();
            let mut entities = anew(level, &instances, &numbers, &mut ids, &[]);
            let started = crate::world::level_crafts(level, &mut ids);
            entities.extend(started.iter().map(|(entity, _)| *entity));
            crafts = started
                .into_iter()
                .map(|(entity, craft)| (entity.id, craft))
                .collect();
            entities
        }
    };
    stash.sort_by(|a, b| a.place.module.cmp(&b.place.module));

    // The players, where they arrive.
    let states = level.states(objects(&entities));
    let spot = onto_walkmesh(level, arrival_spot(&module, arrival, &instances, &entities));
    let mut avatars: Vec<&EntityState> = before
        .entities
        .iter()
        .filter(|entity| matches!(entity.kind, Kind::Avatar(_)))
        .collect();
    avatars.sort_by_key(|entity| match entity.kind {
        Kind::Avatar(seat) => seat,
        _ => unreachable!("filtered to avatars"),
    });
    let count = avatars.len();
    let placed_players = stand_players(level, states.as_deref(), spot, &[], count);
    let origins = &placed_players.origins;
    // The companions follow, made anew in this module from their templates,
    // each where the safe-location search stands it within `PARTY` of the
    // arrival (`PARTY`), clear of the seats, the area's living creatures and
    // the companions before it. The search takes a place with a route back
    // to the arrival where there is one. When it finds none, the companion
    // stands on the last seat's place. The route leads to where the first
    // seat stands, which is on the floor even when the arrival point itself
    // is above it or inside a door.
    let states_by_index: std::collections::BTreeMap<u32, ObjectState> = objects(&entities)
        .map(|(index, state)| (index, *state))
        .collect();
    let object_state = |index: u32| {
        states_by_index
            .get(&index)
            .copied()
            .unwrap_or(ObjectState::default())
    };
    let mut stood: Vec<([f32; 3], f32)> = origins
        .iter()
        .map(|origin| (*origin, crate::world::strikes::humanoid_space(0.0)))
        .chain(entities.iter().filter_map(|entity| {
            let player = entity.player?;
            let alive = entity.fighter.is_none_or(|fighter| fighter.alive());
            let own = instances
                .of_entity(entity)
                .map_or(0.0, |facts| facts.personal_space);
            alive.then_some((player.origin, crate::world::strikes::humanoid_space(own)))
        }))
        .collect();
    let mut party_at: Vec<(SimId, [f32; 3])> = avatars
        .iter()
        .map(|avatar| avatar.id)
        .zip(origins.iter().copied())
        .collect();
    for (companion, template) in &companions {
        let made = crate::snapshot::Spawned {
            kind: ObjectKind::Creature,
            template: template.to_string(),
            yaw: spot.yaw,
            holds: Vec::new(),
        };
        let index = instances.make(level, made);
        let space = crate::world::strikes::humanoid_space(
            instances
                .get(index)
                .map_or(0.0, |facts| facts.personal_space),
        );
        let origin =
            placed_players.companion(level, states.as_deref(), &stood, space, &object_state);
        stood.push((origin, space));
        let mut player = MotionState::standing(origin, spot.yaw);
        player.jam.passing = inside_of(origin, &party_at);
        party_at.push((companion.id, origin));
        // One a guest drives, or the one leading the party, turns from its
        // seat's commands, as a player. Its view is set from the commands it
        // had, so the seat's next commands keep it facing the arrival's way.
        let driven = companion.fighter.is_some_and(|f| f.mind.driver.is_some());
        if (driven || lent == Some(companion.id))
            && let Some(old) = companion.player
        {
            player.command_angles = old.command_angles;
        }
        player.set_view([0.0, spot.yaw, 0.0]);
        entities.push(EntityState {
            kind: Kind::Object(ObjectKind::Creature, index),
            position: math::scale(origin, UNIT),
            velocity: [0.0; 3],
            player: Some(player),
            object: Some(ObjectState::default()),
            fighter: arrived(companion.fighter),
            ..*companion
        });
    }
    for (avatar, origin) in avatars.iter().zip(origins.iter().copied()) {
        let old = avatar.player.unwrap_or_else(|| {
            MotionState::standing(math::scale(avatar.position, 1.0 / UNIT), 0.0)
        });
        let mut player = MotionState::standing(origin, spot.yaw);
        player.command_angles = old.command_angles;
        player.set_view([0.0, spot.yaw, 0.0]);
        // The player's fight and sheet carry over.
        entities.push(EntityState {
            id: avatar.id,
            kind: avatar.kind,
            position: math::scale(origin, UNIT),
            velocity: [0.0; 3],
            player: Some(player),
            retarget_ms: 0,
            life_ms: None,
            going: None,
            object: None,
            fighter: arrived(avatar.fighter),
            sheet: avatar.sheet,
            missile: None,
        });
    }
    // A seat playing a creature (`world::switch`), or Seat 0 leading through
    // a companion (`world::lent`): that creature, the scripts' PC, arrives
    // where its seat's player does, and the seat's own character stands in
    // the creature's place: TSL's Atton, played from the cantina back to the
    // Ebon Hawk, stands on the waypoint whose trigger asks whether the PC
    // entered it (`k_301_attonwarn2`), and Bastila leading out of the Jedi
    // Enclave arrives on the courtyard waypoint rather than behind it in the
    // open doorway back inside.
    let driven: Vec<(usize, usize)> = entities
        .iter()
        .enumerate()
        .filter_map(|(at, entity)| match entity.kind {
            Kind::Avatar(seat) => entities
                .iter()
                .position(|other| {
                    matches!(other.kind, Kind::Object(..))
                        && other.fighter.and_then(|f| f.mind.driver) == Some(seat)
                })
                .or_else(|| {
                    let leader = lent.filter(|_| seat == Seat(0))?;
                    entities.iter().position(|other| {
                        matches!(other.kind, Kind::Object(..)) && other.id == leader
                    })
                })
                .map(|creature| (at, creature)),
            _ => None,
        })
        .collect();
    for (avatar, creature) in driven {
        let (a, c) = (entities[avatar], entities[creature]);
        let swapped = |entity: EntityState, with: EntityState| {
            let player = entity.player.zip(with.player).map(|(mut player, with)| {
                player.origin = with.origin;
                player
            });
            EntityState {
                position: with.position,
                player,
                ..entity
            }
        };
        entities[avatar] = swapped(a, c);
        entities[creature] = swapped(c, a);
    }
    for (ride, mount, template) in &rides {
        let made = crate::snapshot::Spawned {
            kind: ObjectKind::Creature,
            template: template.to_string(),
            yaw: spot.yaw,
            holds: Vec::new(),
        };
        let index = instances.make(level, made);
        let state = (before.crafts.iter()).find(|(id, _)| *id == ride.mount);
        let come = seated(ride, level, state, (&mut entities, spot.yaw));
        let Some((player, own)) = come else {
            continue;
        };
        crafts.extend(own);
        entities.push(EntityState {
            kind: Kind::Object(ObjectKind::Creature, index),
            position: math::scale(player.origin, UNIT),
            velocity: [0.0; 3],
            player: Some(player),
            object: Some(ObjectState::default()),
            fighter: arrived(mount.fighter),
            ..*mount
        });
    }
    if !rides.is_empty() {
        crafts.sort_unstable_by_key(|(id, _)| *id);
    }
    // Arriving inside a trigger that leads out, or in an open door's
    // doorway, is not entering it (no bounce back): for each seat's player,
    // the companion a guest drives as its seat (`world::drivers`), and the
    // companion Seat 0 leads through (`world::lent`). Any other trigger the
    // party arrives in is entered, as reone's first move in it enters it
    // (TSL's Peragus wakes the Exile so: its `Awaken` trigger lies on the
    // module's entry, in the kolto tank).
    let seats: Vec<(u64, MotionState)> = entities
        .iter()
        .filter_map(|entity| {
            let seat = match entity.kind {
                Kind::Avatar(seat) => seat,
                _ => entity
                    .fighter?
                    .mind
                    .driver
                    .or_else(|| lent.filter(|id| *id == entity.id).map(|_| Seat(0)))?,
            };
            Some((crate::party::bit(seat), entity.player?))
        })
        .collect();
    for entity in &mut entities {
        let (Kind::Object(kind, index), Some(object)) = (entity.kind, &mut entity.object) else {
            continue;
        };
        let Some(facts) = instances.get(index) else {
            continue;
        };
        for (bit, player) in &seats {
            if arrives_in_exit(level, (kind, index), facts, object, player) {
                object.tenants |= bit;
            }
        }
    }
    if let Some(ship) = &mut ship {
        let players: Vec<SimId> = avatars.iter().map(|avatar| avatar.id).collect();
        let followers: Vec<SimId> = companions.iter().map(|(entity, _)| entity.id).collect();
        crafts.extend(on_board(
            &mut entities,
            ship,
            &mut ids,
            (&players, &followers),
        ));
        crafts.sort_unstable_by_key(|(id, _)| *id);
    }
    entities.sort_by_key(|entity| entity.id);
    pulled_all.retain(|s| lifetime_of(s) == ComponentLifetime::Entity);
    returned_all.retain(|s| lifetime_of(s) == ComponentLifetime::Entity);
    crate::components::merge_sections(&mut active_all, pulled_all);
    crate::components::merge_sections(&mut active_all, returned_all);
    crate::components::retain_section_entities(&mut active_all, |eid| {
        entities.binary_search_by_key(&eid, |e| e.id).is_ok()
    });
    crate::components::merge_sections(&mut active_all, game_all);
    pulled_auth.retain(|s| lifetime_of(s) == ComponentLifetime::Entity);
    returned_auth.retain(|s| lifetime_of(s) == ComponentLifetime::Entity);
    crate::components::merge_sections(&mut active_auth, pulled_auth);
    crate::components::merge_sections(&mut active_auth, returned_auth);
    crate::components::retain_section_entities(&mut active_auth, |eid| {
        entities.binary_search_by_key(&eid, |e| e.id).is_ok()
    });
    crate::components::merge_sections(&mut active_auth, game_auth);
    let after = Snapshot {
        tick: before.tick,
        time_ms: before.time_ms,
        place: Some(place),
        entities,
        transition: None,
        stash: stash.into(),
        // Conversations end with the module left; custom tokens stay.
        talk: crate::script::dialogue::Told {
            tokens: before.talk.tokens.clone(),
            ..Default::default()
        },
        // The party keeps its gold and items; trades end (`enter_module`),
        // and what lies on the floor is the area left's.
        goods: Arc::new(crate::inventory::Goods {
            trades: Vec::new(),
            offers: Vec::new(),
            floor: Vec::new(),
            empty: Vec::new(),
            ..(*before.goods).clone()
        }),
        // The new area's own sound until its scripts set any.
        area_sound: crate::snapshot::AreaSound::default(),
        // A module loads under black, lifted once its arrival's scripts have
        // run (`snapshot::WorldFadeIn`).
        fade: Some(crate::snapshot::Fade::level_load(before.time_ms)),
        world_fade_in: crate::snapshot::WorldFadeIn::AfterArrival,
        // On until a script disables it ("apply indefinitely").
        video_effect: before.video_effect,
        progress: before.progress.clone(),
        personas: before.personas.clone(),
        // A minigame's area starts its course; any other has none.
        minigame: (level.minigame())
            .filter(|_| level.ship_fight().is_none())
            .map(|rules| crate::minigame::Course::new(rules)),
        // Matches end with the module left (`State::leave_matches`, in
        // `enter_module`).
        pazaak: Vec::new(),
        // The party keeps what it explored, of every area.
        explored: before.explored.clone(),
        // The module's visuals stay with it.
        visuals: Vec::new(),
        // What was drawn going stays behind with the area left.
        departing: Vec::new(),
        // The party table's map carries on; the next snapshot tells the new
        // area's return button.
        screens: before.screens,
        // The droids are made again by the party in the new area.
        remotes: Vec::new(),
        puppets: Vec::new(),
        waiting: Vec::new(),
        // Standings are the whole game's, kept by the scripts.
        standing: before.standing.clone(),
        // The session's rules hold in every module.
        saber_rules: before.saber_rules,
        targeted_blocks: before.targeted_blocks,
        damage_taken: before.damage_taken,
        cheats: before.cheats,
        combat_exchanges: Vec::new(),
        force_leaps: Vec::new(),
        // A new area starts unpaused with no stored mod pause reason.
        mod_pause: None,
        world_conversations: before.world_conversations,
        // The next step lists them again from the scripts' party table.
        ai_styles: before.ai_styles.clone(),
        // Active mod nav, facing goals, and off-mesh link crossings belong to
        // the previous area's walkmesh.
        mod_nav_goals: Vec::new(),
        mod_facing_goals: Vec::new(),
        link_crossings: Vec::new(),
        crafts,
        shots: Vec::new(),
        // An arrival is never lost.
        lost: None,
        // A new area: no fight, no break, no proposal (`world::party`).
        in_combat: false,
        paused_by: None,
        ready: None,
        // The companions stay kept for their seats.
        kept: before.kept.clone(),
        absent: before.absent.clone(),
        // The party table names the leader's body again once the world
        // stands (`world::lent`).
        leading: None,
        // As the scripts' party table has it, once the world stands.
        solo: before.solo,
        spawned: instances.made_shared().clone(),
        visitors: Arc::default(),
        roster,
        shared: before.shared,
        authority: before.authority,
        ids,
        next_cell,
        // A switchable `[sim]` mode, its counter, and any pending switch stay
        // across area installation so a switch requested during an area change
        // runs on the first step of the new area.
        active_sim_modes: before.active_sim_modes.clone(),
        mode_epoch: before.mode_epoch,
        pending_mode_switch: before.pending_mode_switch,
        mod_components: sim_world::SharedSections::from_vec(active_all),
        authority_components: sim_world::SharedSections::from_vec(active_auth),
        mod_kv: before.mod_kv.clone(),
        authority_kv: before.authority_kv.clone(),
        deferred_mod_events: before.deferred_mod_events.clone(),
        // The sensors look around anew in the area that is entered.
        contacts: Default::default(),
        mod_data: before.mod_data.clone(),
        seats_held: before.seats_held,
    };
    let fallback = placed_players.fallback;
    let fallback = fallback.map(|how| how.told(level, &spot));
    Ok((after, reconciled, fallback))
}

/// Where the players of an arrival stand.
struct Stood {
    spot: Spot,
    /// Their box origins, in units.
    origins: Vec<[f32; 3]>,
    /// Where the companions gather around them, in metres.
    soles: [f32; 3],
    /// Where the players stand instead, when the arrival is over no floor.
    fallback: Option<Fallback>,
}

/// Where a party stands whose arrival is over no floor.
struct Fallback {
    how: &'static str,
    at: [f32; 3],
}

impl Fallback {
    /// What the host is told of it. `spot` is the arrival.
    fn told(&self, level: &Level, spot: &Spot) -> String {
        let ([ax, ay, az], [x, y, z], how) = (spot.position, self.at, self.how);
        format!(
            "{}: the arrival ({ax:.2}, {ay:.2}, {az:.2}) is over no floor: the party stands {how} ({x:.2}, {y:.2}, {z:.2})",
            level.name()
        )
    }
}

/// Where the soles of a character are that comes to somebody who stands at `at` in `level` and
/// looks along `yaw`. Everybody in `taken` keeps the place. `at` and the answer are in metres, and
/// `taken` are the origins of the others in units.
pub(crate) fn beside(level: &Level, at: [f32; 3], yaw: f32, taken: &[[f32; 3]]) -> [f32; 3] {
    let spot = Spot {
        position: [at[0], at[1], at[2] + motion::SOLE_Z * UNIT],
        yaw,
    };
    let taken: Vec<_> = taken.iter().map(|origin| (*origin, APART)).collect();
    let stood = stand_players(level, None, spot, &taken, 1);
    let origin = stood.origins.first();
    origin.map_or(spot.position, |origin| {
        [
            origin[0] * UNIT,
            origin[1] * UNIT,
            (origin[2] + motion::SOLE_Z) * UNIT,
        ]
    })
}

/// Finds places for `count` players who arrive at `spot`. `states` are those of the level's
/// objects. `taken` are the places of others in the area, each with the distance to keep from
/// it, in units.
fn stand_players(
    level: &Level,
    states: Option<&[u8]>,
    spot: Spot,
    taken: &[([f32; 3], f32)],
    count: usize,
) -> Stood {
    // The first seat stands where the arrival puts it when the walkmesh
    // there is floor, though a body's box does not fit around it: KOTOR's
    // walker is a point (TSL's Peragus stands the Exile in its kolto tank,
    // and its waking scene moves the body out onto the floor). The other
    // seats stand clear around it.
    let own = (count > 0)
        .then(|| {
            let fits = level.with(states, |world| {
                spots(world, &spot, 1, &[], None, 0).is_some()
            });
            let [x, y, z] = spot.position;
            let floor = level.nav()?.height([x, y, z], OWN_FLOOR_M, OWN_FLOOR_M)?;
            (!fits).then(|| [x / UNIT, y / UNIT, floor / UNIT - motion::SOLE_Z])
        })
        .flatten();
    let origins = level.with(states, |world| match own {
        Some(own) => {
            let mut taken = taken.to_vec();
            taken.push((own, APART));
            spots(world, &spot, count - 1, &taken, None, RINGS).map(|rest| {
                let mut all = vec![own];
                all.extend(rest);
                all
            })
        }
        None => spots(world, &spot, count, taken, None, RINGS),
    });
    // An arrival nowhere over its walkmesh (a cutscene module's entry off
    // its rooms in other data than ours) stands the party round the
    // walkmesh's closest face, crowded onto the face itself where no room
    // is found round it; a module with no walkmesh, at the arrival itself:
    // a transition always lands. Where the party stood is said
    // (`SimWorld::arrival_fallback`), and the companions gather there.
    let (origins, soles, fallback) = match origins {
        Some(origins) => (origins, spot.position, None),
        None => match level.nav().and_then(|nav| nav.closest(spot.position)) {
            Some(face) => {
                let moved = Spot {
                    position: face,
                    ..spot
                };
                let found = level.with(states, |world| {
                    spots(world, &moved, count, taken, None, RINGS)
                });
                let how = if found.is_some() {
                    "round the walkmesh's closest face"
                } else {
                    "crowded on the walkmesh's closest face"
                };
                let origins = found.unwrap_or_else(|| at_spot(&moved, count));
                (origins, face, Some((how, face)))
            }
            None => (
                at_spot(&spot, count),
                spot.position,
                Some((
                    "at the arrival, the module having no walkmesh",
                    spot.position,
                )),
            ),
        },
    };
    let fallback = fallback.map(|(how, at)| Fallback { how, at });
    Stood {
        spot,
        origins,
        soles,
        fallback,
    }
}

impl Stood {
    /// Where a companion with the personal space `space` stands. `stood` are those who stand
    /// there already.
    fn companion(
        &self,
        level: &Level,
        states: Option<&[u8]>,
        stood: &[([f32; 3], f32)],
        space: f32,
        object_state: &dyn Fn(u32) -> ObjectState,
    ) -> [f32; 3] {
        let soles = self.soles;
        let first = self.origins.first().copied();
        let arrival = first.unwrap_or_else(|| origin_at(soles));
        level
            .with(states, |world| {
                stand_among_reachable(level, world, soles, stood, (space, PARTY), &|stand| {
                    crate::walk::leads(level, stand, arrival, object_state)
                })
            })
            .or_else(|| self.origins.last().copied())
            .unwrap_or_else(|| {
                at_spot(
                    &Spot {
                        position: soles,
                        ..self.spot
                    },
                    1,
                )[0]
            })
    }
}

/// Whether somebody who arrives as `player` stands in a trigger that leads out of the module,
/// or in the doorway of an open door that does. `index`, `facts` and `object` are those of
/// the trigger or the door.
fn arrives_in_exit(
    level: &Level,
    (kind, index): (ObjectKind, u32),
    facts: &ObjectData,
    object: &ObjectState,
    player: &MotionState,
) -> bool {
    match kind {
        ObjectKind::Trigger => {
            facts.exit().is_some()
                && level.in_trigger(facts, crate::math::scale(player.origin, UNIT))
        }
        ObjectKind::Door => {
            object.state != 0
                && facts.exit().is_some()
                && in_doorway(level, index, player.origin, player.maxs_z)
        }
        _ => false,
    }
}

/// The module's creatures stood where KOTOR's area loader stands them, one
/// after another: each GIT place goes through the jump's safe-location
/// search (`jump_place`: on the walkmesh, clear of the creatures stood
/// before it by both personal spaces, a straight walk back to its place),
/// and stays as the GIT writes it where none is found (K1's loader, as TSL's
/// named one).
fn settle(
    level: &Level,
    world: &dyn CollisionWorld,
    instances: &Instances,
    entities: &mut [EntityState],
) {
    let spaces: Vec<f32> = instances
        .placements()
        .map(|(_, object)| crate::world::strikes::humanoid_space(object.personal_space))
        .collect();
    let space = |index: u32| {
        let own = spaces.get(index as usize).copied();
        own.unwrap_or_else(|| crate::world::strikes::humanoid_space(0.0))
    };
    let mut stood: Vec<([f32; 3], f32)> = Vec::new();
    for entity in entities.iter_mut() {
        let Kind::Object(ObjectKind::Creature, index) = entity.kind else {
            continue;
        };
        let Some(player) = entity.player.as_mut() else {
            continue;
        };
        let mine = space(index);
        let soles = {
            let [x, y, z] = math::scale(player.origin, UNIT);
            [x, y, z + motion::SOLE_Z * UNIT]
        };
        if let Some(place) = stand_among(level, world, soles, &stood, (mine, JUMP)) {
            player.origin = place;
            entity.position = math::scale(place, UNIT);
        }
        if entity
            .fighter
            .as_ref()
            .is_none_or(|fighter| fighter.alive())
        {
            stood.push((player.origin, mine));
        }
    }
}

/// The objects' states among `entities`, by number (`Level::states`).
fn objects(entities: &[EntityState]) -> impl Iterator<Item = (u32, &ObjectState)> {
    entities
        .iter()
        .filter_map(|entity| match (entity.kind, entity.object.as_ref()) {
            (Kind::Object(_, index), Some(object)) => Some((index, object)),
            _ => None,
        })
}

/// The box origin (units) of a body whose soles are at `soles` (metres).
pub fn origin_at([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x / UNIT, y / UNIT, z / UNIT - motion::SOLE_Z]
}

/// Where arriving by `tag` puts the party: the module's own door or
/// waypoint with that tag (`ModuleData::entry_for`), else one a script made
/// in the area before the party left it, else the module's entry. KOTOR's
/// `StartNewModule` looks among every waypoint of the area as it was saved,
/// so TSLRCM's Red Eclipse scene brings the party back to the waypoint its
/// script made where the player stood (`a_delredecl`, `tr_re_zb2`).
fn arrival_spot(
    module: &ModuleData,
    tag: Option<&str>,
    instances: &Instances,
    entities: &[EntityState],
) -> Spot {
    let (spot, found) = module.entry_for(tag);
    let Some(tag) = tag.filter(|tag| found.is_none() && !tag.is_empty()) else {
        return spot;
    };
    entities
        .iter()
        .find_map(|entity| {
            let Kind::Object(ObjectKind::Door | ObjectKind::Waypoint, index) = entity.kind else {
                return None;
            };
            instances.made_from(index)?;
            let facts = instances.get(index)?;
            facts.tag.eq_ignore_ascii_case(tag).then_some(Spot {
                position: entity.position,
                yaw: facts.yaw,
            })
        })
        .unwrap_or(spot)
}

/// `spot` moved onto the walkmesh when its height is off every floor of
/// its column. KOTOR stands an arrival on the walkmesh under or over its
/// waypoint, whatever height the waypoint says. Manaan's West Central gives
/// one 50 m under its floor. Mission to Sleheyron gives its landing pad's
/// arrival 2.5 m under the pad, where no walkmesh is, and the drop from
/// there stood the player on the ground drawn under the pad. A spot within
/// `OWN_FLOOR_M` of a floor is kept, so the drop onto the floor drawn there
/// finds it (`spots`).
fn onto_walkmesh(level: &Level, spot: Spot) -> Spot {
    let Some(nav) = level.nav() else {
        return spot;
    };
    let at = spot.position;
    if nav.height(at, OWN_FLOOR_M, OWN_FLOOR_M).is_some() {
        return spot;
    }
    match nav.height(at, ARRIVAL_SEARCH_M, ARRIVAL_SEARCH_M) {
        Some(floor) => Spot {
            position: [at[0], at[1], floor],
            ..spot
        },
        None => spot,
    }
}

/// Placements `numbers` of `instances` as a module's first install makes
/// them, as entities numbered by `ids`: each where the module puts it
/// (`placed`), the creatures settled one after another (`settle`) with the
/// doors as they and `others` leave them. When no number is left, the rest of
/// the placements are not made.
pub(crate) fn anew(
    level: &Level,
    instances: &Instances,
    numbers: &[u32],
    ids: &mut sim_world::NextId,
    others: &[EntityState],
) -> Vec<EntityState> {
    let entities: Vec<EntityState> = numbers
        .iter()
        .filter_map(|&index| {
            let object = instances.get(index)?;
            if level.skips_creatures() && object.kind == ObjectKind::Creature {
                return None;
            }
            Some(placed(ids.take()?, index, object))
        })
        .collect();
    settled(level, instances, entities, others)
}

/// `entities`, new in the module, with their creatures settled one after
/// another (`settle`), with the doors as they and `others` leave them.
pub(crate) fn settled(
    level: &Level,
    instances: &Instances,
    mut entities: Vec<EntityState>,
    others: &[EntityState],
) -> Vec<EntityState> {
    let states = level.states(objects(others).chain(objects(&entities)));
    level.with(states.as_deref(), |world| {
        settle(level, world, instances, &mut entities)
    });
    entities
}

/// Placement `index` (`object`) as the module puts it, as entity `id`. A
/// creature is placed where the GIT puts it, facing the GIT's way, as hurt
/// as its template has it (`Fighter::hurt_as`). A creature that starts
/// alive stands. A creature that starts dead lies dead there, with no fall
/// played.
pub(crate) fn placed(id: SimId, index: u32, object: &ObjectData) -> EntityState {
    let (player, fighter) = if object.kind == ObjectKind::Creature {
        let sheet = object.sheet.unwrap_or_else(Sheet::commoner);
        let mut origin = math::scale(object.position, 1.0 / UNIT);
        origin[2] += 0.125 - motion::SOLE_Z;
        let mut fighter = Fighter::of(&sheet).hurt_as(object.hit_points, sheet.flags);
        fighter.hidden = object.will_not_render;
        let motion = if fighter.alive() {
            MotionState::standing(origin, object.yaw)
        } else {
            MotionState::dead(origin, object.yaw)
        };
        (Some(motion), Some(fighter))
    } else {
        (None, None)
    };
    EntityState {
        id,
        kind: Kind::Object(object.kind, index),
        position: player.map_or(object.position, |player| math::scale(player.origin, UNIT)),
        velocity: [0.0; 3],
        player,
        retarget_ms: 0,
        life_ms: None,
        going: None,
        object: Some(ObjectState {
            state: object.state,
            lock: crate::snapshot::lock::PLACED,
            hidden: object.will_not_render && fighter.is_none(),
            ..ObjectState::default()
        }),
        fighter,
        sheet: None,
        missile: None,
    }
}

/// How far down from a spot the floor is looked for (units), and how far
/// apart the players stand.
const FLOOR_BELOW: f32 = 64.0;
pub const APART: f32 = 36.0;
/// Rings of candidate spots around the arrival: this many, this far apart
/// (metres).
pub(crate) const RINGS: usize = 8;
const RING_STEP: f32 = 0.4;
/// How many heights the drop is tried from, a step apart: a step above
/// the spot first, then higher, for a spot buried under the floor.
const LIFTS: usize = 4;
/// How far up or down (metres) an arrival with no room where its waypoint
/// says is looked for on the walkmesh under it.
const ARRIVAL_SEARCH_M: f32 = 100.0;
/// How far from an arrival's height its own floor is looked for (metres):
/// the first seat stands on it though its box does not fit (`assemble`).
const OWN_FLOOR_M: f32 = 0.5;

/// `count` places to stand (box origins, units) at or near `spot`, none
/// within `APART` of another or within its clearance (units) of each of
/// those `taken`, and with `seen_from` (a
/// box origin, units) each in its sight; the first as near as it can be: the spot, then `rings` rings of spots around it,
/// each dropped from a step's height onto the floor below; a place whose
/// box starts in a solid, finds no floor or a slope too steep to stand on
/// is passed over. Where that leaves too few, the same spots are dropped
/// from a step higher, and so on (`LIFTS`): KOTOR stands an arrival on its
/// walkmesh, which may lie under the floor drawn there by more than a step
/// (K1's swoop track draws its floor half a metre above the walkmesh its
/// entry is on).
pub(crate) fn spots(
    world: &dyn CollisionWorld,
    spot: &Spot,
    count: usize,
    taken: &[([f32; 3], f32)],
    seen_from: Option<[f32; 3]>,
    rings: usize,
) -> Option<Vec<[f32; 3]>> {
    let box_extents = motion::body_box(motion::STAND_HEIGHT);
    let mut found: Vec<[f32; 3]> = Vec::new();
    let mut candidates = vec![spot.position];
    for ring in 1..=rings {
        let around = 8 * ring;
        let radius = ring as f32 * RING_STEP;
        for k in 0..around {
            let (sin, cos) = math::sin_cos_deg(spot.yaw + 360.0 * k as f32 / around as f32);
            let [x, y, z] = spot.position;
            candidates.push([x + radius * cos, y + radius * sin, z]);
        }
    }
    let drops = (1..=LIFTS).flat_map(|lift| candidates.iter().map(move |soles| (lift, soles)));
    for (lift, soles) in drops {
        if found.len() == count {
            break;
        }
        let mut origin = math::scale(*soles, 1.0 / UNIT);
        origin[2] -= motion::SOLE_Z;
        let from = [
            origin[0],
            origin[1],
            origin[2] + motion::STEP_HEIGHT * lift as f32,
        ];
        let to = [origin[0], origin[1], origin[2] - FLOOR_BELOW];
        let trace = world.trace(
            math::scale(from, UNIT),
            math::scale(to, UNIT),
            &box_extents,
            Contents::PLAYER_SOLID,
        );
        if !on_walkable(&trace) {
            continue;
        }
        let stand = math::scale(trace.end, 1.0 / UNIT);
        let clear = found
            .iter()
            .map(|other| (other, APART))
            .chain(taken.iter().map(|(other, apart)| (other, *apart)))
            .all(|(other, apart)| {
                let (dx, dy) = (other[0] - stand[0], other[1] - stand[1]);
                dx * dx + dy * dy >= apart * apart
            });
        let seen = seen_from.is_none_or(|eye| {
            let sight = world.trace(
                math::scale(eye, UNIT),
                trace.end,
                &Extents::POINT,
                Contents::SOLID,
            );
            crate::world::unobstructed(&sight)
        });
        if clear && seen {
            found.push(stand);
        }
    }
    (found.len() == count).then_some(found)
}

/// `count` box origins (units) at `spot` itself, `APART` from one another
/// along x: where an arrival with no floor anywhere stands its seats.
fn at_spot(spot: &Spot, count: usize) -> Vec<[f32; 3]> {
    let [x, y, z] = math::scale(spot.position, 1.0 / UNIT);
    (0..count)
        .map(|seat| {
            if count <= 4 {
                [x + seat as f32 * APART, y, z - motion::SOLE_Z]
            } else {
                let [dx, dy] = crate::world::state::spawn_offset_m(seat as u8, count as u8);
                [x + dx / UNIT, y + dy / UNIT, z - motion::SOLE_Z]
            }
        })
        .collect()
}

/// How far a safe-location search looks around its mark (`jump_place`):
/// its rings' reach (metres), whether a ring's place needs a straight
/// walk on the walkmesh back to the mark, and what must fit there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    metres: f32,
    walks_back: bool,
    fit: Fit,
}

/// What a safe-location search needs room for at a place (`Reach`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Fit {
    /// The walker's column.
    Column,
    /// The whole body's standing box.
    WholeBody,
    /// The whole body's standing box, which may stand on ground that rises
    /// up to a step within its width, as a walking body does.
    WholeBodyOverSteps,
}

/// A script's jump, a GIT creature's or a script-made one's place, with
/// the walk back.
pub const JUMP: Reach = Reach {
    metres: rules::scripts::jumps::SEARCH_M,
    walks_back: true,
    fit: Fit::Column,
};
/// The walker's column alone can fit where half of the box is inside a wall,
/// and a body placed there stays stuck.
pub(crate) const ARENA: Reach = Reach {
    fit: Fit::WholeBody,
    ..JUMP
};
/// The party's members around their leader as they arrive. Each needs room
/// for its whole body, and no straight walk back. An arrival next to a door
/// (the elevator into Gadon's room in Taris's hidden Bek base) put a
/// companion's box half inside the shut door, and the push out of it sent
/// the companion back into the elevator.
pub const PARTY: Reach = Reach {
    metres: rules::scripts::jumps::PARTY_M,
    walks_back: false,
    fit: Fit::WholeBodyOverSteps,
};
/// The half width (metres) of a search's first ring.
const JUMP_FIRST_RING_M: f32 = rules::scripts::jumps::RING_M;
/// How far apart (metres) a jump's straight walk back to its mark is
/// looked at, and how far over or under each point its walkmesh may lie.
const JUMP_LINE_STEP_M: f32 = 0.25;
const JUMP_LINE_DROP_M: f32 = 0.5;
/// Half the width (metres) of the column a jump's place is tested with:
/// KOTOR's walker is a point.
pub const WALKER_HALF_WIDTH_M: f32 = 0.01;
/// How far over or under a jump's mark (metres) its walkmesh is looked for:
/// the whole column, the executables taking the walkmesh's height under the
/// mark whatever the mark's own (Manaan's courtroom waypoints the
/// ambassadors walk lie 50 m under their floor, as West Central's arrival
/// does, `ARRIVAL_SEARCH_M`).
const JUMP_COLUMN_M: f32 = f32::INFINITY;
/// How many steps below a place its floor is looked for (and a step above
/// it).
const JUMP_FLOOR_STEPS: f32 = 2.0;
/// How far (metres) the drawn top under a body's edge may lie over or under
/// the plane of the top under its middle, for both to count as one floor
/// (`wide_top`). It allows for the seams and bumps of a drawn floor, and it
/// is less than the height of any seat over its floor.
const WIDE_TOP_BUMP_M: f32 = 0.1;
/// What a place's column must be clear of above its floor. The executables
/// test the column against the walkmesh alone. Its non-walkable faces are
/// a table's top or a room's wall, and kjk's walls along the walkmesh's
/// open edges and the creatures' bodies stand in for its edges and its
/// creatures. The level drawn round the walkmesh (a chair's seat over the
/// floor) is not in it. The traces with this mask leave out the placeables'
/// drawn shapes (`Contents::SHAPE`).
const WALKMESH_SOLID: Contents = Contents(
    Contents::NONWALK.0 | Contents::WALK_CLIP.0 | Contents::PLAYER_CLIP.0 | Contents::BODY.0,
);

/// Whether a walker's column (`WALKER_HALF_WIDTH_M` across, from its soles
/// to `top` units over its box origin) at `at` (the box origin, metres) has
/// room on the walkmesh alone (`WALKMESH_SOLID`).
pub(crate) fn walker_has_room(world: &dyn CollisionWorld, at: [f32; 3], top: f32) -> bool {
    let column = Extents {
        mins: [
            -WALKER_HALF_WIDTH_M,
            -WALKER_HALF_WIDTH_M,
            motion::SOLE_Z * UNIT,
        ],
        maxs: [WALKER_HALF_WIDTH_M, WALKER_HALF_WIDTH_M, top * UNIT],
    };
    !world
        .trace_excluding(at, at, &column, WALKMESH_SOLID, Contents::SHAPE)
        .start_solid
}

/// Whether a trace down started in the open and stopped on a floor a body
/// can stand on.
fn on_walkable(trace: &collision::Trace) -> bool {
    !trace.start_solid && trace.fraction < 1.0 && trace.plane.normal[2] >= motion::WALKABLE_NORMAL_Z
}

/// Whether the walkable drawn top that a trace of `extents` stopped on at
/// `top` (a box origin, metres), with the plane `normal`, is as wide as a
/// body. The top counts as wide when it lies under at least three of the
/// body's four edges, a body's half width out along x and along y, within
/// `WIDE_TOP_BUMP_M` of its plane. A floor drawn a little over the walkmesh
/// is wide, also where it meets a wall on one side. A chair's seat is
/// narrower than a body, and a bench is no deeper than one.
fn wide_top(
    world: &dyn CollisionWorld,
    top: [f32; 3],
    normal: [f32; 3],
    extents: &Extents,
) -> bool {
    let half = motion::HALF_WIDTH * UNIT;
    let edges = [[half, 0.0], [-half, 0.0], [0.0, half], [0.0, -half]];
    let under = edges.iter().filter(|[dx, dy]| {
        let [x, y] = [top[0] + dx, top[1] + dy];
        let z = top[2] - (normal[0] * dx + normal[1] * dy) / normal[2];
        on_walkable(&world.trace(
            [x, y, z + WIDE_TOP_BUMP_M],
            [x, y, z - WIDE_TOP_BUMP_M],
            extents,
            Contents::PLAYER_SOLID,
        ))
    });
    under.count() + 1 >= edges.len()
}

/// Where the safe-location search (`jump_place`) stands a body of personal
/// space `space` (metres) put at `to` (soles, metres), clear of the bodies
/// `stood` (box origins, units, and their personal spaces, metres) by both
/// spaces: the area loader's and a script's made creatures', one after
/// another.
pub(crate) fn stand_among(
    level: &Level,
    world: &dyn CollisionWorld,
    to: [f32; 3],
    stood: &[([f32; 3], f32)],
    (space, reach): (f32, Reach),
) -> Option<[f32; 3]> {
    stand_among_reachable(level, world, to, stood, (space, reach), &|_| true)
}

/// [`stand_among`], preferring a place from which `reachable` holds
/// (`jump_place_reachable`).
pub(crate) fn stand_among_reachable(
    level: &Level,
    world: &dyn CollisionWorld,
    to: [f32; 3],
    stood: &[([f32; 3], f32)],
    (space, reach): (f32, Reach),
    reachable: &dyn Fn([f32; 3]) -> bool,
) -> Option<[f32; 3]> {
    let taken: Vec<([f32; 3], f32)> = stood
        .iter()
        .map(|(origin, theirs)| (*origin, (space + theirs) / UNIT))
        .collect();
    jump_place_reachable(level, world, to, &taken, (space, reach), reachable)
}

/// Whether `level`'s walkmesh lies anywhere under or over `to` (soles,
/// metres): a jump's mark the safe-location search stands on.
#[cfg(feature = "probes")]
pub(crate) fn on_walkmesh(level: &Level, to: [f32; 3]) -> bool {
    level
        .nav()
        .is_none_or(|nav| nav.height(to, JUMP_COLUMN_M, JUMP_COLUMN_M).is_some())
}

/// Where the party's arrival at `to` (soles, metres) stands: a box origin,
/// units.
#[cfg(feature = "probes")]
pub fn probe_party_place(level: &Level, to: [f32; 3]) -> Option<[f32; 3]> {
    let space = crate::world::strikes::humanoid_space(0.0);
    let arrival = origin_at(to);
    level.with(None, |world| {
        stand_among_reachable(level, world, to, &[], (space, PARTY), &|stand| {
            crate::walk::leads(level, stand, arrival, &|_| ObjectState::default())
        })
    })
}

/// Where a script's jump to `to` (soles, metres) puts its jumper (a box
/// origin, units), as the K1 and TSL executables' safe-location search
/// does. Each place tried stands on the walkmesh under its x and y, its
/// height the walkmesh's there (a mark's own height only chooses among
/// floors over one another): the mark itself when it is free, else the
/// first free place of square rings about it, the first 1 m from it each
/// way, each next wider by the jumper's personal space (`space`, metres),
/// out to `reach` (`JUMP`'s for a jump), each ring's edge tried every `space`
/// along it, its two rows across by x, then its two sides. Free is a body's
/// height of room in a column 2 cm wide on the walkmesh's floor, room on the
/// walkmesh alone (`WALKMESH_SOLID`), clear of the
/// bodies `taken` (box origins and clearances, units); where the mark itself
/// is on the walkmesh and `reach` walks back, a ring's place must also have
/// a straight walk on the walkmesh to it, so no jump lands beyond a wall.
/// A placeable's drawn shape takes no room from the column, because the
/// shape is not part of the walkmesh. The floor under the soles is the
/// top of a drawn shape that lies over the walkmesh's height within a step.
/// The place stays at the walkmesh's height when it is inside that shape.
/// A walker's column also stays there when the top is part of the room,
/// the top is narrower than a body (`wide_top`), as a chair's seat is, and
/// the column has room at the walkmesh's height (a seated character in its
/// chair). A `reach` of the
/// whole body (`ARENA`, `PARTY`) also needs room in the level for the
/// body's standing box there, drawn shapes included. `PARTY`'s box starts a
/// step over the floor, so the drawn ground's bumps do not keep a body from
/// the open ground it stands on. When no place is
/// free, there is no jump, and the jumper stays where it is.
pub fn jump_place(
    level: &Level,
    world: &dyn CollisionWorld,
    to: [f32; 3],
    taken: &[([f32; 3], f32)],
    (space, reach): (f32, Reach),
) -> Option<[f32; 3]> {
    jump_place_reachable(level, world, to, taken, (space, reach), &|_| true)
}

/// `jump_place`, preferring ring spots from which `reachable` holds (e.g. a
/// walkmesh route back to the jumper's pre-jump origin so a script jump does
/// not trap the jumper in a sealed pocket behind a placeable) before falling
/// back to ring spots that merely clear `RING_FIT` or only `floored` +
/// `walks_to_mark`.
pub(crate) fn jump_place_reachable(
    level: &Level,
    world: &dyn CollisionWorld,
    to: [f32; 3],
    taken: &[([f32; 3], f32)],
    (space, reach): (f32, Reach),
    reachable: &dyn Fn([f32; 3]) -> bool,
) -> Option<[f32; 3]> {
    // The executables' test is a column 2 cm wide, a body high: KOTOR's
    // walker is a point, its bodies kept apart by their personal spaces.
    let half_width = WALKER_HALF_WIDTH_M;
    let box_extents = Extents {
        mins: [-half_width, -half_width, motion::SOLE_Z * UNIT],
        maxs: [half_width, half_width, motion::STAND_HEIGHT * UNIT],
    };
    // A level without a walkmesh has its floor looked for by the soles
    // alone.
    let soles_extents = Extents {
        mins: [-half_width, -half_width, motion::SOLE_Z * UNIT],
        maxs: [half_width, half_width, motion::SOLE_Z * UNIT],
    };
    let body_extents = motion::body_box(motion::STAND_HEIGHT);
    let ring_extents = Extents {
        mins: [
            body_extents.mins[0],
            body_extents.mins[1],
            (motion::SOLE_Z + motion::STEP_HEIGHT) * UNIT,
        ],
        maxs: body_extents.maxs,
    };
    let whole_extents = match reach.fit {
        Fit::Column => None,
        Fit::WholeBody => Some(body_extents),
        Fit::WholeBodyOverSteps => Some(ring_extents),
    };
    let whole_body = whole_extents.is_some();
    let nav = level.nav();
    let height = |[x, y, z]: [f32; 3]| match nav {
        Some(nav) => nav.height([x, y, z], JUMP_COLUMN_M, JUMP_COLUMN_M),
        None => Some(z),
    };
    let origin_of = |soles: [f32; 3]| {
        let mut origin = math::scale(soles, 1.0 / UNIT);
        origin[2] -= motion::SOLE_Z;
        origin
    };
    let floored = |soles: [f32; 3]| -> Option<[f32; 3]> {
        let origin = origin_of([soles[0], soles[1], height(soles)?]);
        // A placeable's drawn shape is not part of the walkmesh, so it is
        // left out of the column's room. A creature placed in a cage stays
        // under the cage's roof (Brotherhood of Shadow's `bos_tran`).
        let room_at = |at: [f32; 3]| {
            world
                .trace_excluding(at, at, &box_extents, WALKMESH_SOLID, Contents::SHAPE)
                .start_solid
        };
        let (end, stands) = match nav {
            // The walkmesh's height is the floor, as the executables take
            // it. A chair or a desk drawn over it, and a slope steeper than
            // a walker climbs, do not stop a place there (TSL's Ebon Hawk
            // cockpits, issue 479, and TSLRCM's seated characters, issues
            // 824 and 808).
            Some(_) => {
                let [x, y, z] = math::scale(origin, UNIT);
                let on_mesh = [x, y, z + collision::CONTACT_GAP];
                // The level drawn round the walkmesh, without the
                // placeables' shapes: some of it must lie within two steps
                // under the walkmesh's height or a step over it, as no body
                // stands under a floor drawn over the walkmesh or over
                // nothing (K1's swoop track draws its floor half a metre
                // above its walkmesh). It may start inside what is drawn, a
                // chair the walkmesh runs through.
                let step = motion::STEP_HEIGHT * UNIT;
                let near = world.trace_excluding(
                    [x, y, z + step],
                    [x, y, z - step * JUMP_FLOOR_STEPS],
                    &soles_extents,
                    Contents::PLAYER_SOLID,
                    Contents::SHAPE,
                );
                let drawn = near.start_solid || near.fraction < 1.0;
                // A body that moves by its box (the party's, the arena's)
                // needs its whole box in the level, shapes included, so it
                // stands on the floor of what is drawn where one lies a
                // little over the walkmesh. Any other body stands on a drawn
                // top that lies over its place too, with two exceptions. It
                // stays at the walkmesh's height when its place is inside
                // the drawn shape. It also stays there when the top is part
                // of the room, the top is narrower than a body (`wide_top`),
                // and the walkmesh's height has room for its column. A
                // seated character's place is in its chair, and the
                // executables keep it there (the bridge crew in 222tel). A
                // placeable's top still lifts a body, so that the body does
                // not stand inside the placeable's shape (a shyrack on a
                // dung heap in Korriban's shyrack cave, 711kor).
                let inside = || {
                    world
                        .trace(on_mesh, on_mesh, &soles_extents, Contents::SHAPE)
                        .start_solid
                };
                let up = (whole_body || !inside()).then(|| {
                    world.trace(
                        [x, y, z + step],
                        [x, y, z - step * JUMP_FLOOR_STEPS],
                        &soles_extents,
                        Contents::PLAYER_SOLID,
                    )
                });
                let at = match up.filter(on_walkable) {
                    Some(up)
                        if whole_body
                            || up.entity.is_some()
                            || wide_top(world, up.end, up.plane.normal, &soles_extents)
                            || room_at(on_mesh) =>
                    {
                        up.end
                    }
                    _ => on_mesh,
                };
                (at, drawn && !room_at(at))
            }
            None => {
                let reach = motion::STEP_HEIGHT * JUMP_FLOOR_STEPS;
                let from = [origin[0], origin[1], origin[2] + motion::STEP_HEIGHT];
                let below = [origin[0], origin[1], origin[2] - reach];
                let trace = world.trace(
                    math::scale(from, UNIT),
                    math::scale(below, UNIT),
                    &soles_extents,
                    Contents::PLAYER_SOLID,
                );
                (trace.end, on_walkable(&trace) && !room_at(trace.end))
            }
        };
        let stand = math::scale(end, 1.0 / UNIT);
        let clear = taken.iter().all(|(other, apart)| {
            let (dx, dy) = (other[0] - stand[0], other[1] - stand[1]);
            dx * dx + dy * dy >= apart * apart
        });
        let whole = || {
            whole_extents.is_none_or(|extents| {
                world.fits(end, &Shape::Upright(extents), Contents::PLAYER_SOLID)
            })
        };
        (stands && clear && whole()).then_some(stand)
    };
    let mark = height(to).map(|z| [to[0], to[1], z]);
    if let Some(stand) = mark.and_then(floored) {
        return Some(stand);
    }
    // The rings' places look for their floor from the mark's (its own
    // height where the walkmesh has none under it).
    let centre = mark.unwrap_or(to);
    // A straight walk on the walkmesh from a place to the mark: every
    // `JUMP_LINE_STEP_M` along it over a face (the executables' line test is
    // the walkmesh's, a point's).
    let walks_to_mark = |stand: [f32; 3]| {
        let (Some(nav), Some(mark), true) = (nav, mark, reach.walks_back) else {
            return true;
        };
        let from = [
            stand[0] * UNIT,
            stand[1] * UNIT,
            (stand[2] + motion::SOLE_Z) * UNIT,
        ];
        let way = math::sub(mark, from);
        let steps = ((math::flat_length(way) / JUMP_LINE_STEP_M).ceil() as u32).max(1);
        (1..=steps).all(|k| {
            let at = math::mad(from, k as f32 / steps as f32, way);
            nav.locate(at, JUMP_LINE_DROP_M, JUMP_LINE_DROP_M).is_some()
        })
    };
    // On the rings around an occupied or blocked mark, prefer a spot where
    // the jumper's standing body (lifted a step so sloped floors never false-
    // positive) fits clear of static walls and placeables (`ROUTED_SOLID` for
    // drawn placeables' `FOOTPRINT_CLIP`, `PLAYER_SOLID` for their `SHAPE`,
    // without `BODY` since `taken` already enforces personal space): jumping
    // to Hudrow inside `tar08_tortcage` otherwise picks the NW ring spot
    // whose 2 cm walker column fits but whose body sits embedded in
    // `tar08_tortcage`'s footprint in a sealed pocket. Fall back to the first
    // 2 cm column spot that walks back when no ring spot fits the whole body.
    const RING_FIT: Contents =
        Contents((Contents::PLAYER_SOLID.0 | Contents::ROUTED_SOLID.0) & !Contents::BODY.0);
    let body_fits = |stand: [f32; 3]| {
        whole_body
            || world.fits(
                math::scale(stand, UNIT),
                &Shape::Upright(ring_extents),
                RING_FIT,
            )
    };
    let step = space.fmax(0.1);
    let mut half = JUMP_FIRST_RING_M;
    let mut fit_fallback: Option<[f32; 3]> = None;
    let mut column_fallback: Option<[f32; 3]> = None;
    while half <= reach.metres {
        let across = (2.0 * half / step).floor() as usize;
        let along = move |k: usize| -half + k as f32 * step;
        let rows = [half, -half]
            .into_iter()
            .flat_map(move |y| (0..=across).map(move |k| (along(k), y)));
        let sides = [-half, half]
            .into_iter()
            .flat_map(move |x| (1..across).map(move |k| (x, along(k))));
        for (dx, dy) in rows.chain(sides) {
            let Some(stand) = floored([centre[0] + dx, centre[1] + dy, centre[2]]) else {
                continue;
            };
            if walks_to_mark(stand) {
                if body_fits(stand) {
                    if reachable(stand) {
                        return Some(stand);
                    }
                    fit_fallback.get_or_insert(stand);
                } else {
                    column_fallback.get_or_insert(stand);
                }
            }
        }
        half += step;
    }
    fit_fallback.or(column_fallback)
}

const MAGIC: &[u8; 4] = b"KJKA";
/// 2: the seats installed with. 4: the players planned for (I30 P21).
/// 5: the script library's digest, its digest without the game text, and the
/// digests of the game text it reads and of its voiced lines' lengths
/// (`Digests::scripts`). 6: per-section component digests (`component_digests`).
/// 6: Phase 2B: mod component section digests in install announcements for
/// desync attribution.
/// 7: install announcements carry split animation digests and host voice
/// lengths (`Announcement::anim_parts`, `Announcement::voice_durations`).
const VERSION: u32 = 7 + crate::pending::INSTALL;
/// The install version that added `component_digests` (`5 + 1`; verify against
/// `VERSION` if another install bump merges before this branch).
const COMPONENT_DIGESTS_SINCE: u32 = 6;
/// The install version that added split animation digests (`anim_parts`) and
/// host-authoritative voice lengths (`voice_durations`) (`6 + 1`; verify against
/// `VERSION` if another install bump merges before this branch).
const VOICE_AND_ANIM_PARTS_SINCE: u32 = 7;
const _: () = assert!(VOICE_AND_ANIM_PARTS_SINCE <= VERSION);
/// Maximum number of voice entries accepted in an announcement's voice table.
const MAX_ANNOUNCEMENT_VOICES: usize = 65_536;

/// The host's word that it installed a module: everything a client needs
/// to install the same one from its own install and reach the same state,
/// and what must match. Plain values, one byte encoding (`KJKA` v2); I15
/// carries it over the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcement {
    /// `k1` or `tsl`.
    pub game: String,
    pub module: String,
    /// The door or waypoint arrived at; empty for the module's entry.
    pub arrival: String,
    /// Installed after this tick's step (before the next).
    pub tick: u64,
    /// The players installed with: a client plans its arrival for as many.
    pub seats: u8,
    /// The players the module was planned for (`ModuleData::players`, I30
    /// P21): a client plans its encounters for as many.
    pub players: u8,
    pub digests: Digests,
    /// The snapshot's hash right after the install.
    pub after: SnapshotHash,
    /// Per-section 8-byte BLAKE3 digests of `after.mod_components`, used by
    /// `check_after` to attribute an install desync to a mod component.
    pub component_digests: Vec<(String, String, [u8; 8])>,
    /// Split animation sub-digests (`lengths`, `soles`, `skeleton`, `stand_in`)
    /// so animation mismatches identify the exact part that differed. Boxed so
    /// `Announcement` stays small.
    pub anim_parts: Option<Box<crate::motion::AnimDigests>>,
    /// Host-authoritative voice durations aligned to `Library::referenced_voice_names()`,
    /// adopted by guests whose scripts match so benign cross-store voice differences
    /// never break lockstep conversation timing.
    pub voice_durations: Option<Vec<Option<u32>>>,
}

/// Which part of `AnimTable` differed between the host and this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimMismatch {
    /// One machine uses Jedi Academy animations and the other uses stand-in animations.
    StandIn { host_stand_in: bool },
    /// The animation frame counts or frame rates differ.
    Lengths,
    /// The computed sole positions differ while the frame lengths match.
    Soles,
    /// The skeleton or lightsaber blade tag geometry differs.
    Skeleton,
    /// Older announcement without split animation sub-digests.
    Unknown,
}

impl fmt::Display for AnimMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnimMismatch::StandIn {
                host_stand_in: true,
            } => f.write_str(
                "the host is running in KOTOR-only mode without Jedi Academy animations, while this machine loaded Jedi Academy animations",
            ),
            AnimMismatch::StandIn {
                host_stand_in: false,
            } => f.write_str(
                "the host loaded Jedi Academy animations, while this machine is running in KOTOR-only mode without them",
            ),
            AnimMismatch::Lengths => f.write_str("the animation frame counts or rates differ"),
            AnimMismatch::Soles => f.write_str(
                "the computed foot positions differ even though the animation lengths match",
            ),
            AnimMismatch::Skeleton => {
                f.write_str("the Jedi Academy skeleton or lightsaber blade data differs")
            }
            AnimMismatch::Unknown => f.write_str("the animation tables differ"),
        }
    }
}

/// What differs between an announcement and a client's own level or
/// state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    NoModule,
    Game {
        host: String,
        here: String,
    },
    Module {
        host: String,
        here: String,
    },
    /// The module's facts differ (other game data, another build).
    ModuleData,
    Collision {
        host: String,
        here: String,
    },
    Animations(AnimMismatch),
    /// The navigation meshes differ (or one side has none).
    Nav,
    /// `module`'s conversations have voiced lines of other lengths: the
    /// voice files differ.
    Voices {
        module: String,
    },
    /// `module`'s scripts and conversations read other talk-table lines:
    /// `dialog.tlk` differs.
    Text {
        module: String,
    },
    /// `module`'s scripts, conversations or templates differ (or one side
    /// has none).
    Scripts {
        module: String,
    },
    /// The same level, but another state after installing it (the state
    /// before already differed).
    State {
        module: String,
        cell: Option<CellId>,
        tick: u64,
        host: SnapshotHash,
        here: SnapshotHash,
        /// Mod components whose section digest differed from the host's.
        components: Box<[crate::components::CorruptSection]>,
    },
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let short = |digest: &str| digest.chars().take(16).collect::<String>();
        match self {
            Mismatch::NoModule => f.write_str("the level here has no module"),
            Mismatch::Game { host, here } => write!(f, "game: host {host}, here {here}"),
            Mismatch::Module { host, here } => write!(f, "module: host {host}, here {here}"),
            Mismatch::ModuleData => f.write_str("the module's data differs"),
            Mismatch::Collision { host, here } => {
                write!(
                    f,
                    "collision: host {}, here {} (a model mod, area mod, or texture mod whose .txi/.tpc changes `blending additive` can alter level collision)",
                    short(host),
                    short(here)
                )
            }
            Mismatch::Animations(kind) => fmt::Display::fmt(kind, f),
            Mismatch::Nav => f.write_str("the navigation meshes differ"),
            Mismatch::Voices { module } => write!(
                f,
                "the voice lengths of {module}'s conversations do not match the host, and \
                 this machine could not adopt the host's voice table. The game keeps voice \
                 files in its streamwaves folder (streamvoice in KOTOR 2). Both players need \
                 matching voice lengths for conversation timing, and an older host or a voice \
                 mod with unusually long lines can prevent automatic matching"
            ),
            Mismatch::Text { module } => write!(
                f,
                "the game text {module} reads is not the same here as on the host. The game \
                 keeps it in the dialog.tlk file. Both players need the game in the same \
                 language. A mod that changes dialog.tlk must be installed on both machines \
                 or on neither"
            ),
            Mismatch::Scripts { module } => write!(
                f,
                "the scripts, conversations or templates of {module} are not the same here \
                 as on the host. Both players need the same game files and the same mods"
            ),
            Mismatch::State {
                module,
                cell,
                tick,
                host,
                here,
                components,
            } => {
                match cell {
                    Some(cell) => write!(
                        f,
                        "state after the install of {module} (cell {}, tick {tick}): host {}, here {}",
                        cell.0,
                        host.short(),
                        here.short()
                    )?,
                    None => write!(
                        f,
                        "state after the install of {module} (tick {tick}): host {}, here {}",
                        host.short(),
                        here.short()
                    )?,
                }
                if !components.is_empty() {
                    f.write_str("; mod component mismatch: ")?;
                    for (idx, bad) in components.iter().enumerate() {
                        if idx > 0 {
                            f.write_str(", ")?;
                        }
                        write!(f, "{}/{}", bad.mod_id, bad.component_id)?;
                    }
                }
                Ok(())
            }
        }
    }
}

/// Whether `module`'s script library here matches the host's. When script code
/// differs, it is reported as `Mismatch::Scripts`. When script code matches,
/// `Mismatch::Voices` and `Mismatch::Text` identify voice length and
/// `dialog.tlk` differences.
#[cfg(feature = "probes")]
pub fn same_scripts(
    module: &str,
    host: Option<LibraryDigests>,
    here: Option<LibraryDigests>,
) -> Result<(), Mismatch> {
    let list = script_mismatches(module, host, here);
    match list.into_iter().next() {
        Some(mismatch) => Err(mismatch),
        None => Ok(()),
    }
}

fn script_mismatches(
    module: &str,
    host: Option<LibraryDigests>,
    here: Option<LibraryDigests>,
) -> Vec<Mismatch> {
    let module = module.to_string();
    match (host, here) {
        (host, here) if host == here => Vec::new(),
        (Some(host), Some(here)) if host.code == here.code => {
            let mut out = Vec::new();
            if host.voices != here.voices {
                out.push(Mismatch::Voices {
                    module: module.clone(),
                });
            }
            if host.text != here.text {
                out.push(Mismatch::Text { module });
            }
            out
        }
        _ => vec![Mismatch::Scripts { module }],
    }
}

/// Joins one or more level mismatches into a readable sentence list.
pub fn format_mismatches(mismatches: &[Mismatch]) -> String {
    mismatches
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

fn classify_anim_mismatch(
    host: Option<crate::motion::AnimDigests>,
    here: crate::motion::AnimDigests,
) -> AnimMismatch {
    let Some(host) = host else {
        return AnimMismatch::Unknown;
    };
    if host.stand_in != here.stand_in {
        return AnimMismatch::StandIn {
            host_stand_in: host.stand_in,
        };
    }
    if host.lengths != here.lengths {
        return AnimMismatch::Lengths;
    }
    if host.soles != here.soles {
        return AnimMismatch::Soles;
    }
    if host.skeleton != here.skeleton {
        return AnimMismatch::Skeleton;
    }
    AnimMismatch::Unknown
}

impl Announcement {
    /// What a host announces after installing `level` (arriving at
    /// `arrival`) after tick `after.tick`.
    pub fn new(level: &Level, arrival: Option<&str>, after: &Snapshot) -> Option<Announcement> {
        let module = level.module()?;
        let component_digests = after
            .mod_components
            .iter()
            .map(|s| {
                (
                    s.mod_id.clone(),
                    s.component_id.clone(),
                    crate::components::section_digest(s.size, &s.rows),
                )
            })
            .collect();
        let voice_durations = level
            .scripts()
            .map(|scripts| scripts.voice_durations_table())
            .filter(|table| {
                table.len() <= MAX_ANNOUNCEMENT_VOICES
                    && table
                        .iter()
                        .flatten()
                        .all(|&ms| ms <= crate::script::Library::MAX_ADOPTED_VOICE_MS)
            });
        Some(Announcement {
            game: module.game.clone(),
            module: module.name.clone(),
            arrival: arrival.unwrap_or("").to_string(),
            tick: after.tick,
            seats: after.seats(),
            players: module.players,
            digests: level.digests().clone(),
            after: after.hash(),
            component_digests,
            anim_parts: Some(Box::new(level.anims().digests())),
            voice_durations,
        })
    }

    /// The arrival, as `SimWorld::install` takes it.
    pub fn arrival(&self) -> Option<&str> {
        (!self.arrival.is_empty()).then_some(self.arrival.as_str())
    }

    /// Adopts the host's authoritative voice-duration table into `level` when
    /// the script code digests match and the voice digests differ.
    ///
    /// Leaves `level` unchanged if the announcement carries no voice table, if
    /// the script code differs, or if the adopted table fails validation or
    /// does not reproduce the host's voice digest.
    pub fn adopt_voices(&self, level: Level) -> Level {
        let Some(durations) = self.voice_durations.as_deref() else {
            return level;
        };
        let (Some(host_scripts), Some(here_scripts)) = (
            self.digests.scripts.as_deref(),
            level.digests().scripts.as_deref(),
        ) else {
            return level;
        };
        if host_scripts.code != here_scripts.code || host_scripts.voices == here_scripts.voices {
            return level;
        }
        let Some(adopted) = level.with_adopted_voices(durations) else {
            return level;
        };
        if adopted
            .digests()
            .scripts
            .as_deref()
            .is_some_and(|scripts| scripts.voices == host_scripts.voices)
        {
            adopted
        } else {
            level
        }
    }

    /// Whether `level` (built here from this announcement) is the host's.
    pub fn check(&self, level: &Level) -> Result<(), Mismatch> {
        match self.check_all(level).into_iter().next() {
            Some(mismatch) => Err(mismatch),
            None => Ok(()),
        }
    }

    /// Collects every difference between `level` and this announcement so a
    /// secondary difference (such as voices or text) is not hidden behind an
    /// earlier check.
    pub fn check_all(&self, level: &Level) -> Vec<Mismatch> {
        let Some(module) = level.module() else {
            return vec![Mismatch::NoModule];
        };
        let mut mismatches = Vec::new();
        if module.game != self.game {
            mismatches.push(Mismatch::Game {
                host: self.game.clone(),
                here: module.game.clone(),
            });
        }
        if module.name != self.module {
            mismatches.push(Mismatch::Module {
                host: self.module.clone(),
                here: module.name.clone(),
            });
        }
        if !mismatches.is_empty() {
            return mismatches;
        }
        let here = level.digests();
        if here.module != self.digests.module {
            mismatches.push(Mismatch::ModuleData);
        }
        if here.collision != self.digests.collision {
            mismatches.push(Mismatch::Collision {
                host: self.digests.collision.clone(),
                here: here.collision.clone(),
            });
        }
        if here.anims != self.digests.anims {
            let kind = classify_anim_mismatch(
                self.anim_parts.as_deref().copied(),
                level.anims().digests(),
            );
            mismatches.push(Mismatch::Animations(kind));
        }
        if here.nav != self.digests.nav {
            mismatches.push(Mismatch::Nav);
        }
        mismatches.extend(script_mismatches(
            &self.module,
            self.digests.scripts.as_deref().copied(),
            here.scripts.as_deref().copied(),
        ));
        mismatches
    }

    /// Whether the state reached here after installing is the host's.
    pub fn check_after(&self, after: &Snapshot) -> Result<(), Mismatch> {
        let here = after.hash();
        if here == self.after {
            Ok(())
        } else {
            let here_digests: Vec<(String, String, [u8; 8])> = after
                .mod_components
                .iter()
                .map(|s| {
                    (
                        s.mod_id.clone(),
                        s.component_id.clone(),
                        crate::components::section_digest(s.size, &s.rows),
                    )
                })
                .collect();
            let mut components = Vec::new();
            for (mod_id, component_id, host_digest) in &self.component_digests {
                let matched = here_digests
                    .iter()
                    .find(|(m, c, _)| m == mod_id && c == component_id)
                    .is_some_and(|(_, _, d)| d == host_digest);
                if !matched {
                    components.push(crate::components::CorruptSection {
                        mod_id: mod_id.clone(),
                        component_id: component_id.clone(),
                    });
                }
            }
            for (mod_id, component_id, _) in &here_digests {
                let on_host = self
                    .component_digests
                    .iter()
                    .any(|(m, c, _)| m == mod_id && c == component_id);
                if !on_host {
                    components.push(crate::components::CorruptSection {
                        mod_id: mod_id.clone(),
                        component_id: component_id.clone(),
                    });
                }
            }
            Err(Mismatch::State {
                module: self.module.clone(),
                cell: after.place.as_ref().map(|place| place.cell),
                tick: after.tick,
                host: self.after,
                here,
                components: components.into_boxed_slice(),
            })
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        self.write(&mut out);
        out.0
    }

    pub(crate) fn write(&self, out: &mut Writer) {
        out.bytes(MAGIC);
        out.u32(VERSION);
        out.string(&self.game);
        out.string(&self.module);
        out.string(&self.arrival);
        out.u64(self.tick);
        out.u8(self.seats);
        out.u8(self.players);
        out.bytes(&self.digests.module);
        out.string(&self.digests.collision);
        out.bytes(&self.digests.anims);
        write_fixed(out, self.digests.nav.as_ref(), &[0; 32], |nav, out| {
            out.bytes(nav)
        });
        out.u8(u8::from(self.digests.scripts.is_some()));
        if let Some(scripts) = &self.digests.scripts {
            for part in [
                &scripts.whole,
                &scripts.code,
                &scripts.text,
                &scripts.voices,
            ] {
                out.bytes(part);
            }
        }
        out.bytes(&self.after.0);
        out.u16(
            u16::try_from(self.component_digests.len())
                .expect("fewer than 2^16 component sections"),
        );
        for (mod_id, component_id, digest) in &self.component_digests {
            out.string(mod_id);
            out.string(component_id);
            out.bytes(digest);
        }
        match &self.anim_parts {
            Some(parts) => {
                out.u8(1);
                out.bytes(&parts.lengths);
                out.bytes(&parts.soles);
                write_fixed(out, parts.skeleton.as_ref(), &[0; 32], |skel, out| {
                    out.bytes(skel)
                });
                out.u8(u8::from(parts.stand_in));
            }
            None => out.u8(0),
        }
        match &self.voice_durations {
            Some(durations) => {
                out.u8(1);
                out.varint(durations.len() as u64);
                for &entry in durations {
                    match entry {
                        Some(ms) => out.varint(u64::from(ms) + 1),
                        None => out.varint(0),
                    }
                }
            }
            None => out.u8(0),
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Announcement, DecodeError> {
        let mut input = Reader::new("announcement", bytes);
        let announcement = Announcement::read(&mut input)?;
        input.finish()?;
        Ok(announcement)
    }

    pub(crate) fn read(input: &mut Reader) -> Result<Announcement, DecodeError> {
        Announcement::read_inner(input, false)
    }

    /// Reads an announcement of either a previous version (`5..=VERSION`) or the
    /// current version, for converted replay checking (`Recording::decode_converting`).
    pub fn decode_converting(bytes: &[u8]) -> Result<Announcement, DecodeError> {
        let mut input = Reader::new("announcement", bytes);
        let announcement = Announcement::read_converting(&mut input)?;
        input.finish()?;
        Ok(announcement)
    }

    pub(crate) fn read_converting(input: &mut Reader) -> Result<Announcement, DecodeError> {
        Announcement::read_inner(input, true)
    }

    fn read_inner(input: &mut Reader, converting: bool) -> Result<Announcement, DecodeError> {
        let version = if converting {
            let at = input.at();
            let magic = input.take(MAGIC.len())?;
            if magic != MAGIC {
                return Err(input.invalid("announcement magic", at));
            }
            let ver = input.u32()?;
            if !(5..=VERSION).contains(&ver) {
                return Err(input.invalid("announcement version", at));
            }
            ver
        } else {
            input.header(MAGIC, VERSION)?;
            VERSION
        };
        let game = input.string()?;
        let module = input.string()?;
        let arrival = input.string()?;
        let tick = input.u64()?;
        let seats = input.u8()?;
        let players = input.u8()?;
        let digests = Digests {
            module: input.array()?,
            collision: input.string()?,
            anims: input.array()?,
            nav: read_fixed(input, &[0; 32], |input| input.array(), "nav flag")?,
            scripts: {
                let at = input.at();
                match input.u8()? {
                    0 => None,
                    1 => Some(Box::new(LibraryDigests {
                        whole: input.array()?,
                        code: input.array()?,
                        text: input.array()?,
                        voices: input.array()?,
                    })),
                    _ => return Err(input.invalid("scripts flag", at)),
                }
            },
        };
        let after = SnapshotHash(input.array()?);
        let mut component_digests = Vec::new();
        if version >= COMPONENT_DIGESTS_SINCE {
            let count = usize::from(input.u16()?);
            for _ in 0..count {
                let mod_id = input.string()?;
                let component_id = input.string()?;
                let digest: [u8; 8] = input.array()?;
                component_digests.push((mod_id, component_id, digest));
            }
        }
        let (anim_parts, voice_durations) = if version >= VOICE_AND_ANIM_PARTS_SINCE {
            let at = input.at();
            let anim_parts = match input.u8()? {
                0 => None,
                1 => {
                    let lengths = input.array()?;
                    let soles = input.array()?;
                    let skeleton =
                        read_fixed(input, &[0; 32], |input| input.array(), "anim skeleton flag")?;
                    let stand_in_at = input.at();
                    let stand_in = match input.u8()? {
                        0 => false,
                        1 => true,
                        _ => return Err(input.invalid("anim stand_in flag", stand_in_at)),
                    };
                    Some(Box::new(crate::motion::AnimDigests {
                        whole: digests.anims,
                        lengths,
                        soles,
                        skeleton,
                        stand_in,
                    }))
                }
                _ => return Err(input.invalid("anim parts flag", at)),
            };
            let at = input.at();
            let voice_durations = match input.u8()? {
                0 => None,
                1 => {
                    let count = usize::try_from(input.varint()?)
                        .map_err(|_| input.invalid("voice duration count", at))?;
                    if count > MAX_ANNOUNCEMENT_VOICES {
                        return Err(input.invalid("voice duration count", at));
                    }
                    let mut durations = Vec::with_capacity(count.min(input.remaining()));
                    for _ in 0..count {
                        let raw = input.varint()?;
                        if raw == 0 {
                            durations.push(None);
                        } else {
                            let ms = u32::try_from(raw - 1)
                                .map_err(|_| input.invalid("voice duration ms", at))?;
                            if ms > crate::script::Library::MAX_ADOPTED_VOICE_MS {
                                return Err(input.invalid("voice duration ms", at));
                            }
                            durations.push(Some(ms));
                        }
                    }
                    Some(durations)
                }
                _ => return Err(input.invalid("voice durations flag", at)),
            };
            (anim_parts, voice_durations)
        } else {
            (None, None)
        };
        Ok(Announcement {
            game,
            module,
            arrival,
            tick,
            seats,
            players,
            digests,
            after,
            component_digests,
            anim_parts,
            voice_durations,
        })
    }
}

/// A module's facts, counted by kind (for reports).
pub fn counts(module: &ModuleData) -> Vec<(&'static str, usize)> {
    ObjectKind::ALL
        .iter()
        .map(|kind| (kind.name(), module.count(*kind)))
        .collect()
}
