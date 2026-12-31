//! The step's scripts (I16, I17; `crate::script`): on the authority, after
//! the rest of the step, the events the world raised are queued, what is
//! due runs against the world as it then stands (`scripts`), and what the
//! scripts changed is applied (`apply`). Installs carry the scripts' state
//! over and queue the new module's entry events (`SimWorld::enter_module`).
//!
//! The events, each running the object's hook with itself calling:
//! - **spawn** (`ScriptSpawn`): each creature of a module the first time it
//!   is installed, in the module's order, before the module's own events;
//! - **heartbeat** (`ScriptHeartbeat`, `OnHeartbeat`, `Mod_OnHeartbeat`):
//!   every `HEARTBEAT_MS`, each object at its own moment in the period (by
//!   its id: they spread over the period instead of all landing on one
//!   step), the area and the module at its start; not for the dead, nor
//!   for an object whose heartbeat `RemoveHeartbeat` took away;
//! - **encounters** (`world::spawners`): their creatures made, their
//!   resets, heartbeats, and those coming into and leaving them;
//! - **trigger enter and exit** (`ScriptOnEnter`, `ScriptOnExit`): a living
//!   character, player or creature, coming into or leaving a trigger (over
//!   its outline, on its floor: `ObjectData::contains`); a trigger that
//!   leads out runs no enter script (its transition is the module's);
//! - **door open and fail to open** (`OnOpen`, `OnFailToOpen`): a door
//!   opened by a player's use, a creature running into it, or another's
//!   script action (in the next step's scripts, the door open by then); a
//!   locked door or container used; the opener is `GetLastOpenedBy`'s;
//! - **unlock and lock** (`OnUnlock`, `OnLock`): a door or placeable a
//!   key or Security unlocked (`world::locks`), or a script's action
//!   (`ActionUnlockObject`, `ActionLockObject`); who did it is
//!   `GetLastUnlocked`'s, `GetLastLocked`'s;
//! - **damaged** (`ScriptDamaged`): a character losing HP, at most once
//!   every `DAMAGED_EVERY_MS` (I22 C15), HP lost meanwhile raising it after; **death** (`ScriptDeath`): one
//!   dying; the attacker is `GetLastDamager`'s and `GetLastKiller`'s;
//! - **notice** (`ScriptOnNotice`): each living creature with senses at
//!   KOTOR's cadence (`rules::stealth::perception`, shorter while its AI
//!   is active): another character within its hearing range is heard; one within
//!   its sight range with nothing solid between its eye and the other's
//!   chest is seen, whichever way it faces (xoreos; reone's field of view
//!   is not the game's, see `perceive`); a stealthed one only past the
//!   listen and spot checks (`stealth`).
//!   Each one newly heard or seen, or no longer, runs the hook with
//!   `GetLastPerceived` and the kind (`GetLastPerceptionSeen`, ...);
//! - **attacked** (`ScriptAttacked`): a character hit, at most every
//!   `DAMAGED_EVERY_MS` per attacker (C15), before its damaged event; the
//!   attacker is `GetLastAttacker`'s;
//! - **spell cast at** (`ScriptSpellAt`; C15): a power that reached it
//!   (`SpellsAt`, from the powers step), at most every `DAMAGED_EVERY_MS`
//!   per caster; `GetLastSpellCaster`, `GetLastSpell`,
//!   `GetLastSpellHarmful`;
//! - **end of round** (`ScriptEndRound`; I22 C14): a creature in combat
//!   (`Fighter::combat_until`), every `ROUND_MS` from when it entered it.
//!   K1's handler asks `k_ai_master` for the round; its `ActionAttack`
//!   becomes the mind's target for a round (`Intent`, `world::minds`).

use crate::math::DetFloat as _;
use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::*;
use script_ncs::vm::ObjectId;
use sim_core::events::topics;

use super::{
    Avatar, Away, Benched, Clock, Fighting, Id, Level, Object, Placed, Player, PlayerSheet,
    SimWorld, Static, Streams, door_states, faction_of, in_party, sheet_of, slide,
};
use crate::action::Action;
use crate::combat::idle::Acting;
use crate::combat::mind;
use crate::combat::{Sheath, Sheet};
use crate::math::{self, Vec3, scale};
use crate::module::{ObjectKind, Senses, Side};
use crate::script::actions::{Goal, Intent};
use crate::script::dialogue::{Answer, Pick};
use crate::script::{
    self, AREA, Change, Character, Hook, MODULE, Out, Pending, Perceived, Report, State, Thing,
    View, Watched, perception,
};
use crate::snapshot::Going;
use crate::snapshot::{SimId, lock};
pub(crate) mod seats;
use seats::*;
mod perceiving;
pub use perceiving::*;
mod apply;
mod own_character;
pub use apply::*;

/// How often objects' heartbeats run (ms).
pub const HEARTBEAT_MS: u64 = rules::world::timings::HEARTBEAT_MS;
/// The most often one character's damaged script runs (ms; C15).
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub const DAMAGED_EVERY_MS: u64 = rules::world::timings::DAMAGED_EVERY_MS;

/// Doors the step opened or failed to open (`interact`): the door, who
/// (a player; none for a creature running into it), and how it went.
#[derive(Resource, Default, Clone)]
pub(crate) struct Opened(pub Vec<(SimId, Option<SimId>, Opening)>);

/// How a door or container's opening went (`Opened`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Opening {
    Opened,
    /// A player opened a door a player closed last: it opened, but its
    /// `OnOpen` does not run.
    Reopened,
    Failed,
}

impl Opening {
    pub(crate) fn opened(self) -> bool {
        self != Opening::Failed
    }
}

/// Creatures whose walk ran into a shut door this step (`interact`): who,
/// the door. Their `OnBlocked` (`GetBlockingDoor`).
#[derive(Resource, Default, Clone)]
pub(crate) struct Blocked(pub Vec<(SimId, SimId)>);

/// Doors players closed this step (`world::uses`): the door, who.
#[derive(Resource, Default, Clone)]
pub(crate) struct Closed(pub Vec<(SimId, SimId)>);

/// Open doors players used this step (`world::uses`): the door, who (its
/// `OnClick`, `GetClickingObject`).
#[derive(Resource, Default, Clone)]
pub(crate) struct Clicked(pub Vec<(SimId, SimId)>);

/// What players used this step (`interact`): the object, the player. A
/// creature or placeable is talked to (its dialogue hook with pattern −1,
/// else its conversation; a placeable with neither its `OnUsed`), a
/// container with an `OnUsed` as well as it opens or stays locked
/// (`uses::use_object`); a locked door with a conversation starts it after
/// its fail-to-open script, if that left it locked (`door_speaks`).
#[derive(Resource, Default, Clone)]
pub(crate) struct Used(pub Vec<(SimId, SimId)>);

pub(crate) use sim_world::{SpellAt, SpellsAt};

/// The powers cast this step whose rows have impact scripts (C10): they
/// run first in the scripts' step (`script::run_due`). Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct Casts(pub Vec<script::Cast>);

/// The powers cast this step whose rows a mod gave a shape
/// (`powers/*.toml`) and no impact script. No script runs for them, so only
/// the power hooks read them (`crate::hooks::run_power`). A first-party row
/// is never one of them. Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct ShapedCasts(pub Vec<script::Cast>);

/// For each Classic cast in `ShapedCasts`, the cast of the game's own power
/// with the same shape (`force::own_row`). Its impact script does what the
/// mod's row does. The power hooks read the mod's row in `ShapedCasts`, so
/// they do not read these. Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct StandIns(pub Vec<script::Cast>);

/// The scripted grips let go this step while their impact's deferred code
/// still waited (caster, `spells.2da` row, victim): that code goes with
/// them, so a choke's damage is the grip's while it holds (K1's choke, kill
/// and wound tick from deferred code, `powers::Cast::squeeze`). Authority
/// only.
#[derive(Resource, Default, Clone)]
pub(crate) struct LetGo(pub Vec<(ObjectId, u16, ObjectId)>);

/// The party members whose players ordered a Force power this step
/// (`world::powers`): each breaks TSL's `FORFEIT_NO_FORCE_POWERS` in the
/// scripts' step (`script::forfeit`). Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct Ordered(pub Vec<SimId>);

/// The items' spells minds used as talents this step (a droid's utility
/// item: `ActionUseTalentOnObject`), by user, `spells.2da` row and target:
/// each used in the scripts' step (`script::items::State::item_talent`).
/// Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct ItemTalents(pub Vec<(crate::snapshot::SimId, u16, crate::snapshot::SimId)>);

/// The feat lines minds chose this step (`combat::picks`), by user, hand,
/// `feat.2da` row, and whether the engine's chooser chose it rather than a
/// script's talent: each kept in the scripts' step. Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct FeatTalents(pub Vec<(crate::snapshot::SimId, u8, u16, bool)>);

/// The fighters whose minds switched their weapon sets this step (a
/// creature whose target stands out of its reach switches to its ranged
/// weapon, `minds::perch`): each switch is done in the scripts' step
/// (`script::switch_weapons`). Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct WeaponSwaps(pub Vec<crate::snapshot::SimId>);

/// The combat rounds fighters began this step (`minds`: a melee fight
/// between creatures nobody plays runs as KOTOR's rounds): each joins the
/// scripts' blows (`script::effects::Strike`) in their step. Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct Rounds(pub Vec<script::effects::Strike>);

/// The characters whose KOTOR state ended this step in a way that runs
/// their end-of-round script (`combat::effects::state::ends_round`: the AI
/// resumes), by `hurt`; raised in the scripts' step. Authority only.
#[derive(Resource, Default, Clone)]
pub(crate) struct StatesEnded(pub Vec<SimId>);

/// Live per-move telemetry for scripted `Action::Move` actions under way
/// (`Report::active_moves`). Empty and zero-cost without `probes`.
#[derive(Resource, Default, Clone)]
pub(crate) struct MoveMeter {
    #[cfg(feature = "probes")]
    pub active: BTreeMap<u32, script::MoveStats>,
}

impl MoveMeter {
    #[cfg(feature = "probes")]
    pub(crate) fn active_move(state: &State, who: u32) -> Option<bool> {
        match state.actions.get(&who)?.first()?.action {
            script::actions::Action::Move { run, .. } => Some(run),
            _ => None,
        }
    }

    #[cfg(feature = "probes")]
    pub(crate) fn swap_into(&mut self, report: &mut Report) {
        std::mem::swap(&mut self.active, &mut report.active_moves);
    }

    #[cfg(not(feature = "probes"))]
    pub(crate) fn swap_into(&mut self, _report: &mut Report) {}

    #[cfg(feature = "probes")]
    pub(crate) fn finish(&mut self, report: &mut Report, state: &State) {
        std::mem::swap(&mut self.active, &mut report.active_moves);
        self.active
            .retain(|who, _| Self::active_move(state, *who).is_some());
    }

    #[cfg(not(feature = "probes"))]
    pub(crate) fn finish(&mut self, _report: &mut Report, _state: &State) {}

    #[cfg(feature = "probes")]
    pub(crate) fn add_replans(&mut self, who: u32, replans: u16) {
        if replans > 0 {
            let stats = self.active.entry(who).or_default();
            stats.replans = stats.replans.saturating_add(replans);
        }
    }
}

/// The items used this step, by user and `spells.2da` row: each taken
/// from its holder's goods in the scripts' step (`item_uses::spend`).
/// Authority only.
pub(crate) use sim_world::Spent;

/// The scripts' state, what they did, and what they want of the world.
#[derive(Resource, Default, Clone)]
pub struct Scripts {
    pub state: State,
    pub report: Report,
    /// What the last step's scripts change in the world, tell its players
    /// (`apply`), the area's sound as they left it and the fade they set.
    pub changes: Vec<Change>,
    pub notices: Vec<(Option<ObjectId>, crate::notice::Notice)>,
    /// What the engine tells the mods, until the stage of the mods' events in the same tick.
    pub told: Vec<crate::events::Told>,
    /// The screens of mods that scripts open or close, until the same stage.
    pub screens: Vec<sim_core::screens::ScreenRequest>,
    /// A host reads every event (`SimWorld::keep_mod_events`).
    pub(crate) is_watched: bool,
    pub area_sound: Option<crate::snapshot::AreaSound>,
    pub fade: Option<crate::snapshot::Fade>,
    pub world_fade_in: Option<crate::snapshot::WorldFadeIn>,
    pub video_effect: Option<Option<u16>>,
    pub new_module: Option<script::NewModule>,
    /// The objects they made (`script::Made`), for `apply` to put in.
    pub made: Vec<script::Made>,
    /// A script ended the game lost (`script::Out::lost`), for `apply`.
    pub lost: bool,
    /// Who wants to sit down in a seat with a check in this tick. The list is empty at the end of
    /// it.
    pub(crate) seat_asks: Vec<script::vehicles::SeatAsk>,
    /// The party's leaving through the exit it asks for has been heard
    /// (`script::leaving`), while it goes on asking.
    leaving: bool,
    /// The party's characters the goods were last gathered for.
    members: Vec<u32>,
    /// The containers held open the goods were last gathered for.
    open: Vec<u32>,
    /// AI styles carried in a snapshot when a world is built from one
    /// without authoritative script state (`SimWorld::from_snapshot`).
    /// Cleared once authoritative script state is restored (`set_script_state`).
    pub(crate) told_ai_styles: Option<Vec<(crate::snapshot::SimId, u8)>>,
    /// What the goods and the usable items were last gathered from, when
    /// that gathering changed no sheet: while it is the same, gathering
    /// again would find the same.
    gathered: Option<std::sync::Arc<Gathered>>,
    /// How many of each item the party had after the last step, for the
    /// events `item.acquired` and `item.removed` (`Counted`).
    counted: Option<Counted>,
    /// The step's list of things (`View::things`) as the last step left
    /// it. Each step writes every thing in it again before anything reads
    /// it, so it is no state: it is kept for its memory.
    pub things: Vec<Thing>,
    /// Compact `ObjectId` mirror of `things` for cache-friendly lookups; no state.
    pub(super) thing_ids: Vec<ObjectId>,
}

impl Scripts {
    /// Marks the cached goods and usable-item gathering as stale so the next
    /// running step refreshes it (`modes::paused_actions`).
    pub(super) fn invalidate_goods(&mut self) {
        self.gathered = None;
    }

    /// Has the next step gather the goods again, even one in which nothing
    /// else is due.
    pub(crate) fn gather_goods_again(&mut self) {
        self.members.clear();
        self.gathered = None;
    }

    /// A copy without the campaign's half of the state, the report and the
    /// list of things. The first is the universe's, and the other two are no
    /// state.
    pub(super) fn without_campaign(&mut self) -> Scripts {
        let report = std::mem::take(&mut self.report);
        let things = std::mem::take(&mut self.things);
        let thing_ids = std::mem::take(&mut self.thing_ids);
        let (campaign, cell) = std::mem::take(&mut self.state).split_campaign_cell();
        let mut copy = self.clone();
        copy.state = State::join_campaign_cell(Default::default(), cell.clone());
        self.state = State::join_campaign_cell(campaign, cell);
        self.report = report;
        self.things = things;
        self.thing_ids = thing_ids;
        copy
    }

    /// The items the party holds: its goods and what its members here wear.
    pub(crate) fn party_items(&self) -> BTreeSet<u32> {
        party_items(&self.state, &self.members).collect()
    }
}

/// The items in the goods of the party and of the players' groups, and those `members` wear.
fn party_items<'a>(state: &'a State, members: &'a [u32]) -> impl Iterator<Item = u32> + 'a {
    (state.shared_packs().into_iter())
        .chain(members.iter().copied())
        .flat_map(|holder| state.items.held_ids(holder))
}

/// How many of each item the party has, with what its members wear. It is counted again only
/// when an item or the party changed, and only for a game with a mod that hears events.
#[derive(Clone, PartialEq)]
struct Counted {
    /// The items (`Items::stamp`).
    items: u64,
    members: Vec<u32>,
    counts: BTreeMap<String, u32>,
}

impl Counted {
    fn of(state: &State, members: &[u32]) -> Self {
        let mut counts = BTreeMap::new();
        for id in party_items(state, members) {
            if let Some(item) = state.items.get(&id) {
                let template = item.template.to_ascii_lowercase();
                *counts.entry(template).or_insert(0) += u32::from(item.stack.max(1));
            }
        }
        Self {
            items: state.items.stamp(),
            members: members.to_vec(),
            counts,
        }
    }

    fn is_of(&self, state: &State, members: &[u32]) -> bool {
        self.items == state.items.stamp() && self.members == members
    }

    /// What the party gained and lost since.
    fn told(&self, now: &Self) -> Vec<crate::events::Told> {
        use sim_core::events::topics::{ITEM_ACQUIRED, ITEM_REMOVED};
        let templates: BTreeSet<&String> = self.counts.keys().chain(now.counts.keys()).collect();
        let count = |of: &Self, template: &String| of.counts.get(template).copied().unwrap_or(0);
        let changes = templates.into_iter().filter_map(|template| {
            let (was, is) = (count(self, template), count(now, template));
            let topic = match was.cmp(&is) {
                std::cmp::Ordering::Less => ITEM_ACQUIRED,
                std::cmp::Ordering::Equal => return None,
                std::cmp::Ordering::Greater => ITEM_REMOVED,
            };
            let count = was.abs_diff(is).to_string();
            let facts = [("item", template.as_str()), ("count", count.as_str())];
            Some(crate::events::Told::new(topic, [None, None], &facts))
        });
        changes.collect()
    }
}

/// All that the players' goods (`State::goods`) and the characters' usable
/// items (`item_uses::usable`) are worked out from, beside the party's
/// members and the open containers.
#[derive(PartialEq, Clone)]
struct Gathered {
    /// The items (`Items::stamp`: also the facts known of them).
    items: u64,
    gold: i32,
    purses: Vec<(u8, i32)>,
    packs: Vec<script::mods::Purse>,
    trades: BTreeMap<u32, crate::inventory::Trade>,
    costs: BTreeMap<u16, f32>,
    floor: BTreeMap<u32, (String, crate::inventory::Lying)>,
    module: String,
    /// The module's scripts and catalog, by where they are kept.
    library: usize,
    here: Vec<u32>,
    containers: Vec<u32>,
    characters: Vec<super::item_uses::Character>,
}

/// A character's life as the events read it this step.
struct Life {
    id: ObjectId,
    creature: bool,
    hp: i32,
    alive: bool,
    dead: bool,
    in_combat: bool,
    /// In a grapple finisher, holding or held (`world::grapples`).
    grappled: bool,
    /// The last to hit it, and when.
    attacker: Option<(u32, u64)>,
    /// It is using an item through an action (`Character::item_use`).
    using_item: bool,
}

/// Queues `id`'s hook for `event`, if it has one.
pub(super) fn raise(
    view: &View,
    state: &mut State,
    id: ObjectId,
    event: Hook,
    entering: Option<ObjectId>,
) {
    raise_with(view, state, id, event, entering, 0);
}

/// `raise` for what `by` did: a companion a guest drives leads the party
/// in the script its own act raised (`Pending::leads`).
fn raise_by(
    view: &View,
    state: &mut State,
    id: ObjectId,
    event: Hook,
    entering: Option<ObjectId>,
    by: ObjectId,
) {
    if let Some(script) = view.hook(id, event) {
        let mut pending = Pending::new(&script, id);
        pending.entering = entering;
        pending.leads = guest_body(view, by);
        state.pending.push_back(pending);
    }
}

/// `by`, if it is a companion a guest drives (`script::Character::driver`).
fn guest_body(view: &View, by: ObjectId) -> Option<ObjectId> {
    view.thing(by)?
        .character?
        .driver
        .filter(|seat| *seat != super::LEADER_SEAT)
        .map(|_| by)
}

/// `raise`, a notice's with how `entering` was perceived.
fn raise_with(
    view: &View,
    state: &mut State,
    id: ObjectId,
    event: Hook,
    entering: Option<ObjectId>,
    perception: u8,
) {
    if let Some(script) = view.hook(id, event) {
        let mut pending = Pending::new(&script, id);
        pending.entering = entering;
        pending.perception = perception;
        state.pending.push_back(pending);
    }
}

/// Keeps what `by`'s attack that reached its target struck with
/// (`GetLastWeaponUsed`): the item in its right hand, else its own weapons
/// (claws, a bite), else its gloves; none with all empty [verify: which
/// hand an off-hand blow names].
fn struck_with(state: &mut State, by: u32) {
    use crate::inventory::slots::{
        CREATURE_BITE, CREATURE_LEFT, CREATURE_RIGHT, HANDS, RIGHT_WEAPON,
    };
    let item = [
        RIGHT_WEAPON,
        CREATURE_RIGHT,
        CREATURE_LEFT,
        CREATURE_BITE,
        HANDS,
    ]
    .into_iter()
    .find_map(|slot| state.in_slot(by, slot));
    match item {
        Some(item) => state.last.insert((by, script::last::WEAPON), item.0),
        None => state.last.remove(&(by, script::last::WEAPON)),
    };
}

/// Whether a script's attack in `who`'s action queue (`ActionAttack`) is
/// under way, so that a use by `who` waits behind it. A player's body that
/// a script told to strike a door or placeable strikes it only while it
/// stands within reach of it (`View::strikes_object`). Farther away, that
/// attack waits until the player walks back. A use does not wait behind
/// such an attack, because the use would then wait as long as the attack
/// does, which may be for good. On TSL's Peragus, a player who picked
/// "[Destroy the console]" at the shift console and walked off before the
/// hidden object beside it broke could use no console or workbench in the
/// area again (issue 1267).
fn attacking(view: &View, state: &State, who: ObjectId, book: &rules::RuleBook) -> bool {
    use script::actions::Action;
    let body = view.thing(who);
    let waits_for_legs = |target: ObjectId| {
        body.is_some_and(|body| {
            body.kind.is_none()
                && view
                    .thing(target)
                    .is_some_and(script::Thing::struck_as_object)
                && !view.strikes_object(body, target, book)
        })
    };
    state.actions.get(&who.0).is_some_and(|queue| {
        queue.iter().any(|queued| match queued.action {
            Action::Attack { target, .. } => !waits_for_legs(target),
            Action::Bash { .. } => true,
            _ => false,
        })
    })
}

/// Whether the moment `phase` (ms) of every `period` falls in this step,
/// the one ending at `now_ms`, `msec` long.
pub(super) fn moment(now_ms: u64, msec: u32, period: u64, phase: u64) -> bool {
    (now_ms + period - phase % period) % period < u64::from(msec)
}

/// What `dead`'s death gives the party: its challenge rating's worth at
/// the level the party's XP reaches (`script::xp`), if it was no party
/// member and the first PC's enemy [verify: whoever killed it]. Both
/// executables read the row of `xptable.2da` by the level that the
/// player's XP is enough for, not by the level taken, so a level-up put
/// off gains nothing.
fn kill_xp(
    view: &View,
    library: &script::Library,
    state: &script::State,
    (dead, by): (ObjectId, Option<u32>),
    book: &rules::RuleBook,
) -> i32 {
    let worth = || {
        let thing = view.thing(dead)?;
        let character = thing.character?;
        let main = (view.thing(script::xp::main_character(view, state, by)))
            .and_then(|main| main.character)
            .map(|main| (main.faction, main.level));
        let (faction, level) = match main {
            Some(main) => main,
            // The main character is in another cell of the universe. The XP
            // says which level it reaches (`Classes::potential_level`).
            None if view.party_view.is_some() => {
                let level = u8::try_from(state.pc_level()).unwrap_or(0).max(1);
                (crate::combat::sheet::factions::PLAYER, level)
            }
            None => return None,
        };
        let standing = view.module.repute.with(&state.reputation);
        let side = |id: ObjectId, faction, party| Side {
            id: id.0,
            faction,
            party,
        };
        let is_enemy = standing.hostile(character.faction, faction);
        let own = side(view.first_main_character(&state.party), faction, true);
        if character.party
            || !standing.are_enemies(side(dead, character.faction, false), own, is_enemy)
        {
            return None;
        }
        let facts = view.facts(dead)?;
        let experience = library.experience();
        let learner = by.map_or(state.first_learner(), |by| state.learner(by));
        let xp = state.xp(learner);
        let potential = library.classes().potential_level(level, xp);
        if crate::combat::passive::Game::named(&view.module.game)
            != crate::combat::passive::Game::Tsl
        {
            return Some(experience.kill(potential, facts.challenge));
        }
        // TSL's: an autobalanced creature rated by its `MultiplierSet`'s
        // `CRMod` past the PC's level stored when the creature spawned
        // (`Fighter::spawn_player_level`, falling back to `G_PC_LEVEL` /
        // `main.level` on older snapshots without a stored spawn level).
        let autobalanced = (facts.multiplier_set != 0).then(|| {
            let pc_level = if character.spawn_player_level > 0 {
                character.spawn_player_level
            } else {
                script::global(&state.numbers, script::xp::PC_LEVEL)
                    .and_then(|level| u8::try_from(*level).ok())
                    .unwrap_or(level)
            };
            (facts.multiplier_set, pc_level)
        });
        // `PER_NPC_Bonus` counts active NPC companions only (excluding the PC).
        let members = state.party.members.len();
        let kill =
            experience.tsl_kill_with_rules(potential, facts.challenge, autobalanced, members, book);
        Some(script::xp::mentor_with_rules(view, state, kill, book))
    };
    worth().unwrap_or(0)
}

/// A character as perception sees it (units, degrees): where it is, its
/// senses, and what the stealth checks read of it (`stealth::Watcher`,
/// `Sneaker`).
struct Body {
    id: u32,
    origin: Vec3,
    eye: Vec3,
    chest: Vec3,
    alive: bool,
    senses: Option<Senses>,
    /// Its Stealth total while in stealth mode.
    stealth: Option<i16>,
    awareness: i16,
    in_combat: bool,
    still: bool,
    running: bool,
    npc: bool,
    /// Its facing across the floor (unit).
    facing: [f32; 2],
    /// What its worn items give: True Seeing, Dampen Sound (`gear::traits`).
    traits: u8,
    /// `appearance.2da` `sizecategory`.
    size: u8,
    /// Blind (`Modifies::Blind`): it neither sees nor hears others.
    blind: bool,
    /// Invisible (`Modifies::Invisibility`): not seen but by those that see
    /// the invisible (`sees_invisible`: true seeing, its items' or an
    /// effect's).
    invisible: bool,
    sees_invisible: bool,
}

/// Whether something of the players does not simply belong to the party, or did not until now
/// (`[session.belongs_to]`, `set_group` of `kjk.faction@1`).
fn shares_anything(state: &State, rules: &sim_core::campaign::SessionRules) -> bool {
    let none = script::mods::Shares::default();
    let mods = &state.mods;
    script::mods::Shares::of(rules) != none
        || mods.own != none
        || mods.apart
        || !mods.players.is_empty()
        || !mods.factions.groups.is_empty()
}

/// Puts everything of the players where the rules of the project want it. `here` has the players
/// of this area by their seats. `start` says how much experience a new character has, or `None`
/// when this area cannot tell.
fn share_out(
    state: &mut State,
    rules: &sim_core::campaign::SessionRules,
    (here, view): (
        &BTreeMap<u8, script::mods::Purse>,
        Option<&sim_world::UniversePartyView>,
    ),
    start: impl Fn(&State, u32) -> Option<i32>,
) {
    let seats = view.into_iter().flat_map(|view| view.seat_cells.keys());
    let elsewhere = seats.map(|seat| seat.0);
    let elsewhere = elsewhere.filter(|seat| !here.contains_key(seat)).collect();
    state.follow_rule(script::mods::Shares::of(rules), here, &elsewhere, start);
}

/// The step's scripts (see the module documentation).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn scripts(
    clock: Res<Clock>,
    level: Res<Static>,
    (opened, closed, clicked, blocked): (Res<Opened>, Res<Closed>, Res<Clicked>, Res<Blocked>),
    (containers, locks, battered): (
        Res<super::containers::Containers>,
        Res<super::locks::Locks>,
        Res<super::objects::Battered>,
    ),
    (used, spent, item_talents, feat_talents, swaps, mut game): (
        Res<Used>,
        Res<Spent>,
        Res<ItemTalents>,
        Res<FeatTalents>,
        Res<WeaponSwaps>,
        ResMut<super::minigame::Minigame>,
    ),
    (inputs, (fight, embattled), mut leaving): (
        Res<super::Inputs>,
        (Res<super::InCombat>, Res<super::party::Embattled>),
        ResMut<super::party::Leaving>,
    ),
    (mut talking, mut holding, mut progressed, mut personas, mut tabled): (
        ResMut<super::Talking>,
        ResMut<super::Holding>,
        ResMut<super::Progressed>,
        ResMut<super::Personas>,
        ResMut<super::Tabled>,
    ),
    (spells, held, mut states_ended, mut move_meter, struck): (
        Res<SpellsAt>,
        Res<super::scene::Held>,
        ResMut<StatesEnded>,
        ResMut<MoveMeter>,
        Res<super::minigame::Struck>,
    ),
    (casts, mut bolt_casts, mut scene_strikes, presses, begun, ordered, let_go, mut shot): (
        Res<Casts>,
        ResMut<sim_world::Casts>,
        ResMut<sim_world::SceneStrikes>,
        Res<super::covert::Presses>,
        Res<Rounds>,
        Res<Ordered>,
        Res<LetGo>,
        ResMut<super::traps::Shot>,
    ),
    (
        area,
        mut cheats,
        rulebook,
        hooks,
        (shaped, stand_ins),
        mut mod_components,
        modes,
        (party_view, mut campaign_overlay),
        mod_kv,
        crafts,
    ): (
        Res<super::Module>,
        ResMut<super::CheatState>,
        Res<super::RuleBookRes>,
        Res<crate::hooks::Hooks>,
        (Res<ShapedCasts>, Res<StandIns>),
        ResMut<crate::components::ModComponentTables>,
        Res<super::modes::ActiveSimModes>,
        (
            Option<Res<sim_world::UniversePartyView>>,
            Option<ResMut<sim_world::CampaignOverlay>>,
        ),
        Res<crate::kv::ModKvStore>,
        super::craft_facts::CraftsOfCell,
    ),
    mut next_id: ResMut<super::NextId>,
    mut streams: ResMut<Streams>,
    mut scripts: ResMut<Scripts>,
    doors: Query<&Object>,
    things: Query<
        (
            &Id,
            Option<&Avatar>,
            Option<&Object>,
            Option<&Player>,
            Option<&Placed>,
            Option<&Fighting>,
            Option<&PlayerSheet>,
            Option<&Benched>,
            Has<Away>,
        ),
        bevy_ecs::query::Allow<Away>,
    >,
) {
    let level = &level.0;
    let book = &rulebook.0;
    // The mines players' bolts met this step, emptied whatever the level.
    let shot = std::mem::take(&mut shot.0);
    // Classic combat has no real-time delivery for powers and items. This
    // stays so while a conversation stops the world, when real-time combat
    // plays the scene. A real-time power marks its own casts then
    // (`powers::force`). Nothing has delivered the casts below, so only their
    // scripts can find the targets and push them, as in the original games.
    let delivery = if modes.replaced(crate::hooks::ModeCaps::FORCE_CAST) {
        script::CastDelivery::Script
    } else {
        script::CastDelivery::RealTime
    };
    let floor = |at: Vec3| {
        level
            .nav()
            .and_then(|nav| nav.height(at, script::FLOOR_SEARCH_M, script::FLOOR_SEARCH_M))
    };
    // Where a cast's script finds its place. A grenade bursts at the middle of
    // a body, and the original games aim it at the feet.
    let place = |[x, y, z]: Vec3| match delivery {
        script::CastDelivery::Script => [x, y, floor([x, y, z]).unwrap_or(z)],
        script::CastDelivery::RealTime => [x, y, z],
    };
    // Drain combat-stage impact casts and replay any scripted strike removals
    // performed during `combat.bolts` before early-returning on scriptless levels.
    let bolt_casts: Vec<script::Cast> = bolt_casts
        .0
        .drain(..)
        .map(|cast| script::Cast {
            caster: ObjectId(cast.caster.0),
            row: cast.row,
            target: cast.target.map_or(ObjectId::INVALID, |id| ObjectId(id.0)),
            at: place(cast.at),
            caught: cast.caught.into_iter().map(|id| ObjectId(id.0)).collect(),
            rolled: Vec::new(),
            from_item: cast.from_item,
            area_effect: None,
            delivery,
        })
        .collect();
    for idx in scene_strikes.removed.drain(..) {
        if idx < scripts.state.strikes.len() {
            scripts.state.strikes.remove(idx);
        }
    }
    let (Some(library), Some(module)) = (level.scripts(), level.script_module()) else {
        // Run power hooks on scriptless or arena casts (such as Classic casts
        // and shaped mod powers) even when no module script library is loaded.
        if !hooks.power.is_empty() && !shaped.0.is_empty() {
            crate::hooks::run_power(
                &hooks.power,
                &shaped.0,
                |_| true,
                &mut scripts.state,
                clock.time_ms,
            );
        }
        // Players can also begin in an area without scripts, such as a space port of a server.
        if shares_anything(&scripts.state, &hooks.session) {
            let lent = super::lent(&scripts.state.party);
            let here = things.iter().filter_map(|(id, avatar, ..)| {
                let (seat, own) = (avatar?.0, id.0);
                let acts = super::acting_body(seat, own, lent).0;
                Some((seat.0, script::mods::Purse { own: own.0, acts }))
            });
            let here = here.collect();
            // Only the library knows how much experience a level needs, so a new character has to
            // wait for an area with scripts.
            let start = |_: &State, _: u32| None;
            let view = party_view.as_deref();
            share_out(&mut scripts.state, &hooks.session, (&here, view), start);
        }
        // An area without scripts shows no items, but its players have credits.
        let (gold, purses) = (scripts.state.gold, scripts.state.player_purses());
        if (holding.0.gold, &holding.0.purses) != (gold, &purses) {
            let goods = std::sync::Arc::make_mut(&mut holding.0);
            (goods.gold, goods.purses) = (gold, purses);
        }
        return;
    };
    let scripts = &mut *scripts;
    let talked = scripts.report.talk.len();
    let now = clock.time_ms;
    // The things in id order, so that the lists made from them need no
    // sorting afterwards. The sort is stable: ties, were there any, keep
    // the order the world gives them in.
    let mut rows: Vec<_> = things.iter().collect();
    rows.sort_by_key(|(id, ..)| id.0.0);
    // The last step's list (`Scripts::things`). Each thing is written over
    // the one left in its place, so a thing that is no character costs a
    // few fields, not the 2016 bytes a whole thing takes.
    let mut list = std::mem::take(&mut scripts.things);
    let mut thing_ids = std::mem::take(&mut scripts.thing_ids);
    list.reserve(rows.len().saturating_sub(list.len()));
    thing_ids.clear();
    thing_ids.reserve(rows.len().saturating_sub(thing_ids.capacity()));
    let mut filled = 0;
    let mut party = Vec::new();
    // The players' own characters, by seat: those benched too.
    let mut own = Vec::new();
    let mut lives = Vec::new();
    let mut bodies = Vec::new();
    // The bodies a walk stopped by may wait for (`Character::bumped_stuck`):
    // a seat's own character, whose player can step aside, and any body on
    // the move. A still creature may stand in the way for good.
    let will_clear: BTreeSet<SimId> = rows
        .iter()
        .filter(|(_, avatar, object, player, ..)| {
            (avatar.is_some() && object.is_none())
                || player.is_some_and(|player| {
                    crate::math::flat_length(player.0.velocity) * collision::UNIT
                        >= book.walking.pace.least_walk
                })
        })
        .map(|(id, ..)| id.0)
        .collect();
    for (id, avatar, object, player, placed, fighting, sheet, benched, away) in rows {
        let data = object.and_then(|object| object.facts.as_deref());
        // A character's sheet as it wears it, and with its effects and
        // items, each worked out once.
        let worn = (fighting.is_some() || player.is_some()).then(|| sheet_of(sheet, object));
        let affected = fighting.zip(worn).map(|(fighting, worn)| {
            crate::combat::effects::sheet_now_with_rules(worn, &fighting.0, now, book)
        });
        // Out of the area while its seat plays another: none perceives it.
        if let Some((player, worn)) = player.filter(|_| !away).zip(worn) {
            let ps = &player.0;
            let now_sheet = affected.unwrap_or(worn);
            let skill = |row| crate::stealth::total(Some(library), &worn, &now_sheet, row);
            let (still, running) = crate::stealth::pace_with_rules(ps.velocity, book);
            let (sin, cos) = math::sin_cos_deg(ps.view[1]);
            bodies.push(Body {
                id: id.0.0,
                origin: ps.origin,
                eye: mind::eye(ps),
                chest: mind::chest_of(ps, super::bulk_of(data)),
                alive: fighting.is_none_or(|fighting| fighting.0.alive()),
                // A player's own character has no template, so it sees and
                // hears as `ranges.2da` gives the player (`PercepRngPlayer`).
                // Without this it perceived no one, and a script asking what
                // the leader sees (a banter trigger's enemy check) found
                // nothing next to a fight.
                senses: match object {
                    Some(_) => data.and_then(|data| data.senses),
                    None => Some(module.ranges.player),
                },
                // An attack out of stealth stays hidden until its opener
                // lands or runs out (`stealth::OPENER_MS`): KOTOR's round
                // begins in stealth.
                stealth: fighting
                    .filter(|fighting| {
                        fighting.0.covert.stealth || fighting.0.covert.opener_until >= now
                    })
                    .map(|_| {
                        let tsl = crate::combat::passive::Game::named(&module.game)
                            == crate::combat::passive::Game::Tsl;
                        crate::stealth::rank_with_rules(
                            Some(library),
                            &worn,
                            &now_sheet,
                            crate::combat::sheet::skills::STEALTH,
                            tsl,
                            book,
                        )
                        .clamp(i16::MIN as i32, i16::MAX as i32) as i16
                    }),
                awareness: skill(crate::combat::sheet::skills::AWARENESS).unwrap_or(0),
                in_combat: fighting.is_some_and(|fighting| fighting.0.combat_until > now),
                still,
                running,
                npc: object.is_some(),
                facing: [cos, sin],
                size: data.and_then(|data| data.body).map_or(3, |body| body.size),
                traits: now_sheet.gear.traits,
                blind: fighting.is_some_and(|fighting| fighting.0.effects.blind(now)),
                invisible: fighting.is_some_and(|fighting| fighting.0.effects.invisible(now).0),
                sees_invisible: now_sheet.gear.traits & crate::combat::gear::traits::TRUE_SEEING
                    != 0
                    || fighting.is_some_and(|fighting| fighting.0.effects.sees_invisible(now)),
            });
        }
        let (position, yaw) = match (player, placed) {
            (Some(player), _) => (scale(player.0.origin, collision::UNIT), player.0.view[1]),
            (None, Some(placed)) => (
                placed.0,
                data.map_or(0.0, |data| data.kind.facing(data.yaw)),
            ),
            _ => continue,
        };
        let fighter = fighting
            .zip(worn)
            .zip(affected)
            .map(|((fighting, worn), affected)| (&fighting.0, worn, affected));
        // A seat's own character, benched or not: its player's persona.
        let persona = avatar
            .map(|avatar| avatar.0)
            .or(benched.map(|benched| benched.0))
            .filter(|_| object.is_none())
            .and_then(|seat| crate::persona::of(&personas.0, seat))
            .cloned();
        // A door's or placeable's as blows left them (`world::objects`).
        let hp = fighter
            .map(|(fighter, sheet, _)| {
                // For scripts an unconscious character is like a fallen member of the party.
                let hp = if fighter.unconscious() {
                    0
                } else {
                    fighter.whole_hp()
                };
                (hp, i32::from(sheet.max_hp))
            })
            .or_else(|| {
                object
                    .zip(data)
                    .and_then(|(o, data)| o.state.hit_points(data))
            });
        let character = fighter.map(|(fighter, sheet, affected)| Character {
            faction: faction_of(fighter, &sheet),
            poisoned: fighter.pack.poison.map(|poison| ObjectId(poison.by.0)),
            race: sheet.race,
            level: sheet.level,
            party: in_party(avatar, fighter),
            // A creature's player is its mind's driver (`drivers::assign`
            // sets and clears it in place); a player's, its avatar's seat.
            driver: match object {
                Some(_) => fighter.mind.driver,
                None => avatar.map(|avatar| avatar.0),
            },
            target: fighter.target.map(|target| ObjectId(target.0)),
            in_combat: fighter.in_combat(now),
            fake_combat: fighter.faking(now),
            stuck: fighter.mind.walker.is_some_and(|walker| walker.stuck()),
            bumped_stuck: fighter.mind.walker.is_some_and(|walker| {
                walker.bumped_stuck()
                    && walker
                        .bumped
                        .is_some_and(|(body, _)| will_clear.contains(&body))
            }),
            arrived_beside: fighter
                .mind
                .walker
                .is_some_and(|walker| walker.arrived_beside),
            walking: fighter.mind.walker.is_some_and(|walker| walker.stalls == 0)
                && player.is_some_and(|player| {
                    crate::math::flat_length(player.0.velocity) * collision::UNIT
                        >= book.walking.pace.least_walk
                }),
            airborne: player.is_some_and(|player| player.0.ground.is_none()),
            held_still: fighter.pain_until > now
                || fighter.is_held()
                || player.is_some_and(|player| {
                    player.0.flags & crate::motion::motion_flags::KNOCKBACK_HOLD != 0
                        || modes.ground_nav() && slide::helpless(&player.0, fighter)
                }),
            struck: fighter.last_attacker.map(|(by, at)| (ObjectId(by.0), at)),
            downed: fighter.downed() || fighter.unconscious(),
            debilitated: fighter.force.stunned(now) || fighter.force.confused_until > now,
            lying: (fighter.acting)
                .is_some_and(|acting| crate::combat::gesture::lying(acting.animation)),
            grappled: fighter.is_held(),
            fp: fighter.fp,
            feats: sheet.feats,
            // Ended effects are gone, as the executable drops them: their
            // slots wait to be reused, but a recast's `GetHasSpellEffect`
            // or effect walk must not find them (issue 125).
            lasting: fighter
                .effects
                .lasting
                .map(|slot| slot.filter(|l| l.until > now)),
            sheet: affected,
            worn: sheet,
            hand: fighter.hand,
            absorbing: fighter.force.absorbing(now),
            gender: persona
                .as_ref()
                .map_or(data.map_or(0, |data| data.gender), |persona| persona.gender),
            subrace: data.map_or(0, |data| data.subrace),
            // As its level-up reads them (`script::levelling::career`).
            classes: std::array::from_fn(|at| {
                let template = data.map_or(&[][..], |data| &data.classes[..]);
                match scripts.state.careers.get(&id.0.0) {
                    Some(career) => career.get(at).copied(),
                    None => crate::levels::untaken_class(template, sheet.level, at),
                }
                .unwrap_or((u8::MAX, 0))
            }),
            powers: sheet.powers,
            still: player.is_none_or(|player| crate::stealth::pace(player.0.velocity).0),
            running: player.is_some_and(|player| crate::stealth::pace(player.0.velocity).1),
            attacking: fighter.last_command.attacks(),
            stealth: fighter.covert.stealth,
            look: fighter.look,
            item_used_ms: fighter.pack.last.1,
            item_use: (fighter.pack.using)
                .filter(|_| fighter.pack.ordered)
                .map(|(row, _)| row),
            spawn_player_level: fighter.spawn_player_level,
        });
        let sim = ObjectId(id.0.0);
        if let Some(fighting) = fighting {
            let fighter = &fighting.0;
            lives.push(Life {
                id: sim,
                creature: object.is_some(),
                hp: fighter.hp,
                // Nobody dies by becoming unconscious.
                alive: fighter.alive() || fighter.unconscious(),
                dead: fighter.dead(),
                in_combat: fighter.combat_until > now,
                grappled: fighter.is_held(),
                attacker: fighter.last_attacker.map(|(by, at)| (by.0, at)),
                using_item: fighter.pack.using.is_some() && fighter.pack.ordered,
            });
        }
        if filled == list.len() {
            list.push(Thing {
                id: sim,
                kind: None,
                index: None,
                facts: None,
                position,
                yaw,
                hp: None,
                open: None,
                locked: None,
                sound: None,
                trap: 0,
                character: None,
                persona: None,
                away: false,
            });
        }
        // Every field is named here and written below: one added to
        // `Thing` and not written would not compile.
        let Thing {
            id: its_id,
            kind: its_kind,
            index: its_index,
            facts: its_facts,
            position: its_position,
            yaw: its_yaw,
            hp: its_hp,
            open: its_open,
            locked: its_locked,
            sound: its_sound,
            trap: its_trap,
            character: its_character,
            persona: its_persona,
            away: its_away,
        } = &mut list[filled];
        filled += 1;
        *its_id = sim;
        *its_kind = object.map(|object| object.kind);
        *its_index = object.map(|object| object.index);
        // The same shared facts are left in place, not shared once more.
        let facts = object.and_then(|object| object.facts.as_ref());
        let same = match (its_facts.as_ref(), facts) {
            (Some(kept), Some(facts)) => std::sync::Arc::ptr_eq(kept, facts),
            (None, None) => true,
            _ => false,
        };
        if !same {
            *its_facts = facts.cloned();
        }
        *its_position = position;
        *its_yaw = yaw;
        *its_hp = hp;
        // A placeable's look is open or not (`snapshot::look`).
        *its_open = object
            .filter(|object| {
                object.kind == ObjectKind::Door || data.is_some_and(|data| data.container)
            })
            .map(|object| match object.kind {
                ObjectKind::Placeable => {
                    u8::from(object.state.state == crate::snapshot::look::OPEN)
                }
                _ => object.state.state,
            });
        *its_locked = object
            .filter(|object| matches!(object.kind, ObjectKind::Door | ObjectKind::Placeable))
            .zip(data)
            .map(|(object, data)| object.state.locked(data.opens));
        *its_sound = object
            .filter(|object| object.kind == ObjectKind::Sound)
            .map(|object| (object.state.state, object.state.volume));
        *its_trap = object.map_or(0, |object| object.state.trap);
        // No character over no character is left as it is: writing it
        // would copy the room a character takes.
        if character.is_some() || its_character.is_some() {
            *its_character = character;
        }
        *its_persona = persona;
        *its_away = away;
        if let Some(avatar) = avatar {
            party.push((avatar.0, sim));
            if object.is_none() {
                own.push((avatar.0, sim));
            }
        }
        if let Some(benched) = benched {
            own.push((benched.0, sim));
        }
    }
    list.truncate(filled);
    thing_ids.extend(list.iter().map(|thing| thing.id));
    party.sort();
    let mut picks = answers(&mut scripts.state, &inputs.0, &party, party_view.as_deref());
    // The companion leading answers for its player where it stands: a
    // conversation a script started with the party leader (Trask's Security
    // tutorial), or one its use started.
    if let Some(body) = super::lent(&scripts.state.party).map(|body| ObjectId(body.0))
        && scripts
            .state
            .talk
            .conversations
            .iter()
            .any(|c| c.holds(body))
        && let Some(answer) = picks.get_mut(&super::LEADER_SEAT.0)
    {
        answer.by = body;
    }
    // A seat whose ready for an exit leaves what it is in (R11,
    // `party::ready`): its conversation or its watching (R9a) as its Leave
    // would, whatever else it answered; its store below.
    let leaving = std::mem::take(&mut leaving.0);
    for &(seat, body) in &leaving {
        let by = ObjectId(body.0);
        picks.insert(
            seat.0,
            Answer {
                by,
                pick: Pick::Leave,
            },
        );
    }
    let leader_own = own
        .iter()
        .find(|(seat, _)| *seat == super::LEADER_SEAT)
        .map(|(_, player)| player.0);
    let fighters: BTreeMap<u32, &crate::combat::Fighter> = things
        .iter()
        .filter_map(|(id, .., fighting, _, _, _)| Some((id.0.0, &fighting?.0)))
        .collect();
    // The body the first seat leads with now, to hand its view on should
    // the leader change (below).
    let leading_before = party_orders(
        &mut scripts.state,
        inputs.0.actions(),
        leader_own,
        &fighters,
        held.world,
    );
    // Players closing the party selection screen, in seat order.
    let chosen: Vec<(ObjectId, Option<[u8; 2]>)> = inputs
        .0
        .actions()
        .iter()
        .filter_map(|(seat, action)| match action {
            Action::ChooseParty(picks) => party
                .iter()
                .find(|(of, _)| of == seat)
                .map(|(_, player)| (*player, *picks)),
            _ => None,
        })
        .collect();
    // The host travelling from the galaxy map (its story is the host's, as
    // its conversations' replies are: I30 P6).
    let travels: Vec<(ObjectId, u8)> = inputs
        .0
        .actions()
        .iter()
        .filter_map(|(seat, action)| match action {
            Action::Travel(planet) if *seat == super::LEADER_SEAT => party
                .iter()
                .find(|(of, _)| of == seat)
                .map(|(_, player)| (*player, *planet)),
            _ => None,
        })
        .collect();
    // The host travelling from the map to a site of the star systems.
    let trips: Vec<(ObjectId, sim_core::InternId)> = inputs
        .0
        .actions()
        .iter()
        .filter_map(|(seat, action)| match action {
            Action::TravelTo(site) if *seat == super::LEADER_SEAT => party
                .iter()
                .find(|(of, _)| of == seat)
                .map(|(_, player)| (*player, *site)),
            _ => None,
        })
        .collect();
    // The host's answers to guests asking it into their conversations (R5).
    let requests: Vec<(u8, u32, bool)> = inputs
        .0
        .actions()
        .iter()
        .filter_map(|(seat, action)| match action {
            Action::Request { talk, accept } if *seat == super::LEADER_SEAT => {
                Some((seat.0, *talk, *accept))
            }
            _ => None,
        })
        .collect();
    // The pazaak moves, each with the body of the match its seat plays (I30
    // P8: whoever asked for a match plays it alone; the first seat one whose
    // body no seat drives now).
    let driven = party.iter().map(|(seat, body)| (*seat, body.0));
    let pazaak: Vec<(ObjectId, crate::pazaak::Move)> = inputs
        .0
        .actions()
        .iter()
        .filter_map(|(seat, action)| match action {
            Action::Pazaak(played) => {
                let table = crate::pazaak::played_by(&scripts.state.pazaak, *seat, driven.clone())?;
                Some((ObjectId(table.player), *played))
            }
            _ => None,
        })
        .collect();
    let seats = party.clone();
    let lent = super::lent(&scripts.state.party);
    let seat_bodies: Vec<(u8, ObjectId)> = seats
        .iter()
        .map(|(seat, body)| {
            let acting = super::acting_body(*seat, SimId(body.0), lent);
            (seat.0, ObjectId(acting.0))
        })
        .collect();
    // The asks to watch a match (R9a), in seat order: each seat's
    // `Action::Watch`, and its body's use of a body at a table (`talk_to`
    // leaves that use to them).
    let mut watches: Vec<(u8, ObjectId, u32)> = inputs
        .0
        .actions()
        .iter()
        .filter_map(|(seat, action)| match *action {
            Action::Watch { player } => seat_bodies
                .iter()
                .find(|(of, _)| *of == seat.0)
                .map(|&(seat, body)| (seat, body, player)),
            _ => None,
        })
        .collect();
    for (object, user) in &used.0 {
        let user = seat_bodies.iter().find(|(_, body)| body.0 == user.0);
        if let Some(&(seat, body)) = user
            && scripts.state.plays_pazaak(ObjectId(object.0))
        {
            watches.push((seat, body, object.0));
        }
    }
    watches.sort_by_key(|(seat, ..)| *seat);
    let watches: Vec<(ObjectId, u32)> = watches
        .into_iter()
        .map(|(_, body, player)| (body, player))
        .collect();
    let embattled: Vec<ObjectId> = embattled.0.iter().map(|id| ObjectId(id.0)).collect();
    // The seats holding a container open, for the conversations they may
    // join (`View::looting`).
    let looting = doors
        .iter()
        .filter(|object| object.facts.as_ref().is_some_and(|facts| facts.container))
        .fold(0, |seats, object| seats | object.state.tenants);
    let members: Vec<u32> = list
        .iter()
        .filter(|thing| thing.character.is_some_and(|character| character.party))
        .map(|thing| thing.id.0)
        .collect();
    // The seats' own characters, by seat, for the main characters
    // (`View::main_characters`). While the first seat is switched to a
    // creature, that creature is the first seat's main character. A
    // companion a guest drives is still the companion to the scripts
    // (I30 P2), never a second main character.
    own.sort();
    let party: Vec<ObjectId> = own.into_iter().map(|(_, id)| id).collect();
    // Few steps' scripts ask about the doors, and no door changes during
    // the step. Each list of the doors' states is put together when it is
    // first asked for, and serves the rest of the step.
    let has_links = level.nav().is_some_and(|nav| !nav.links.is_empty());
    let ground_nav = modes.ground_nav();
    let table = super::move_rates(level);
    let actor_caps: BTreeMap<u32, collision::nav::LinkCaps> = if has_links {
        things
            .iter()
            .filter_map(
                |(id, avatar, object, player, _, fighting, sheet, benched, _)| {
                    let ps = &player?.0;
                    let fighter = &fighting?.0;
                    let data = object.and_then(|o| o.facts.as_deref());
                    let own_body = data.and_then(|d| d.body.as_ref());
                    let appearance = own_body.map(|b| b.appearance).or_else(|| {
                        avatar
                            .map(|a| a.0)
                            .or(benched.map(|b| b.0))
                            .filter(|_| object.is_none())
                            .and_then(|seat| crate::persona::of(&personas.0, seat))
                            .map(|p| p.appearance)
                    });
                    let actor_sheet = super::sheet_of(sheet, object);
                    let disguise = fighter
                        .effects
                        .disguise(now)
                        .or(actor_sheet.gear.disguise)
                        .and_then(|app| super::disguise_rates(level, app, fighter.covert.stealth));
                    let rates = if disguise.is_some() {
                        disguise
                    } else {
                        let drive_walk = appearance
                            .filter(|_| fighter.covert.stealth)
                            .and_then(|app| super::drive_walk(level, app));
                        crate::walk::rates(
                            own_body,
                            avatar.is_some() || object.is_none(),
                            drive_walk,
                            table,
                        )
                    };
                    let is_legless = appearance.is_some_and(|app| super::legless(level, app, book));
                    let walk_only =
                        fighter.effects.worn_traits & crate::combat::gear::traits::WALK_ONLY != 0;
                    let stealth_walk = fighter.covert.stealth
                        && !actor_sheet
                            .feats
                            .has(crate::combat::sheet::feats::STEALTH_RUN);
                    let (caps, _) = super::ground_nav::actor_link_caps(
                        rates,
                        fighter,
                        ps,
                        is_legless,
                        walk_only,
                        stealth_walk,
                        fighter.mind.wandering,
                        ground_nav,
                        now,
                        book,
                    );
                    Some((id.0.0, caps))
                },
            )
            .collect()
    } else {
        BTreeMap::new()
    };
    let door_state = std::cell::OnceCell::new();
    let leads = |who: Option<ObjectId>, from: Vec3, to: Vec3| {
        let door_state: &BTreeMap<u32, crate::snapshot::ObjectState> =
            door_state.get_or_init(|| {
                doors
                    .iter()
                    .map(|object| (object.index, object.state))
                    .collect()
            });
        let state = |index: u32| {
            door_state
                .get(&index)
                .copied()
                .unwrap_or(crate::snapshot::ObjectState::GONE)
        };
        let stays = who.is_none() && from == to;
        let from = from.map(|v| v / collision::UNIT);
        if stays {
            return crate::walk::leaves_walkmesh_with_rules(level, from, book);
        }
        let to = crate::walk::on_floor_walkmesh_with_rules(level, script::standing(to), book);
        if has_links
            && let Some(who) = who
            && let Some(&caps) = actor_caps.get(&who.0)
        {
            crate::walk::leads_walkmesh_with_links_rules(level, from, to, &state, caps, book)
        } else {
            crate::walk::leads_walkmesh_with_rules(level, from, to, &state, book)
        }
    };
    // The collision's states are one per door, whatever order the doors
    // are read in, so the scripts' sight and perception share one list.
    let states = std::cell::OnceCell::new();
    let states = || states.get_or_init(|| door_states(level, &doors)).as_deref();
    let sees = |from: Vec3, to: Vec3| {
        level.with(states(), |world| {
            super::unobstructed(&world.trace(
                from,
                to,
                &collision::Extents::POINT,
                collision::Contents::SOLID,
            ))
        })
    };
    // A creature's position is its origin (metres); a place is where it
    // stands (`script::standing`).
    let spot = |from: Vec3, to: Vec3| {
        let from = from.map(|v| v / collision::UNIT);
        crate::walk::safe_spot_walkmesh_with_rules(level, from, script::standing(to), book)
            .map_or(to, |[x, y, z]| {
                math::scale([x, y, z + crate::motion::SOLE_Z], collision::UNIT)
            })
    };
    // A straight walk is also blocked by a shut door across it, as the
    // executables' direct line test meets the door's walkmesh.
    let walks = |from: Vec3, to: Vec3| {
        let lift = |at: Vec3| [at[0], at[1], at[2] + book.scripts.sight.clear_m];
        crate::walk::straight_with_rules(level, script::standing(from), script::standing(to), book)
            && sees(lift(from), lift(to))
    };
    // The last step's, which this step's scripts replace.
    let intents = std::mem::take(&mut scripts.state.intents);
    // The scripts of an area where ships fight see the turret fight that was there.
    let stand_in = (scripts.state.ship_fight.as_ref())
        .zip(level.minigame())
        .map(|(fight, rules)| fight.course(rules));
    let active_party_view = party_view.as_deref().filter(|pv| !pv.entities.is_empty());
    let cell_id = active_party_view
        .map(|pv| pv.local_cell)
        .or_else(|| area.place.as_ref().map(|p| p.cell))
        .unwrap_or(crate::CellId::ROOT);
    let asked_at = sim_core::cold_cx::Moment {
        now_ms: now,
        campaign_ms: now.saturating_add(scripts.state.mods.skipped_ms),
        tick: clock.tick,
        cell: cell_id,
    };
    let side_of = |who: SimId| {
        let thing = list.iter().find(|thing| thing.id.0 == who.0)?;
        thing.character.map(|character| Side {
            id: who.0,
            faction: character.faction,
            party: character.party,
        })
    };
    let factions = super::mod_factions::Here {
        level,
        ledger: std::sync::Arc::clone(&scripts.state.mods.factions),
        changed: std::sync::Arc::clone(&scripts.state.reputation),
        session: hooks.session,
        side: &side_of,
    };
    let asks = |script: &str, people: [ObjectId; 2]| {
        let people = people.map(|id| SimId(id.0));
        crate::hooks::condition(&hooks, script, people, (&mod_kv, &factions), asked_at)
    };
    let vehicles = crafts.seen((level, book), (cell_id, now), &list);
    let view = View {
        asks: &asks,
        vehicles: &vehicles,
        things: &list,
        thing_ids: &thing_ids,
        party: &party,
        seats: &seat_bodies,
        module,
        instances: &area.instances,
        now_ms: now,
        intents: &intents,
        picks: &picks,
        requests: &requests,
        in_combat: fight.0,
        embattled: &embattled,
        chosen: &chosen,
        travels: &travels,
        trips: &trips,
        universe: level.universe(),
        pazaak: &pazaak,
        watches: &watches,
        looting,
        area_sound: area.sound.clone(),
        fade: area.fade,
        world_fade_in: area.world_fade_in,
        leads: &leads,
        sees: &sees,
        floor: &floor,
        spot: &spot,
        walks: &walks,
        minigame: (game.0.as_ref().or(stand_in.as_ref()))
            .zip(level.minigame().map(|rules| &**rules)),
        held: held.world,
        combat_ai_replaced: modes.combat_ai_replaced_now(held.world),
        delivery,
        has_nav_links: level.nav().is_some_and(|nav| !nav.links.is_empty()),
        cell_id,
        party_view: active_party_view,
    };
    let state = &mut scripts.state;
    state.talk.rule = hooks.session.conversations;
    if shares_anything(state, &hooks.session) {
        let here = seats.iter().zip(&seat_bodies);
        let here = here.map(|((seat, own), (_, acts))| {
            let (own, acts) = (own.0, acts.0);
            (seat.0, script::mods::Purse { own, acts })
        });
        let here = here.collect();
        // A companion begins with what the first player has, as the party's companions do. Any
        // other character begins with what its level needs.
        let start = |state: &State, who: u32| {
            let mut companions = state.party.available.values();
            if companions.any(|npc| npc.object == Some(who)) {
                return Some(state.xp(state.first_learner()));
            }
            let character = view.thing(ObjectId(who)).and_then(|thing| thing.character);
            let level = character.map_or(1, |character| character.worn.level);
            let needed = library.classes().next(level.saturating_sub(1));
            Some(needed.filter(|_| level > 1).unwrap_or(0))
        };
        share_out(state, &hooks.session, (&here, active_party_view), start);
    }
    // What the party had before this step. Another cell can have changed it since the last
    // one, and that cell tells the mods about it.
    let counts_items = !hooks.event_hooks.is_empty() || scripts.is_watched;
    let counted = scripts.counted.take().filter(|_| counts_items);
    let counted = match counted {
        Some(counted) if counted.is_of(state, &members) => Some(counted),
        _ => counts_items.then(|| Counted::of(state, &members)),
    };
    if std::mem::take(&mut state.seed_seen_datapads) {
        state.record_party_seen_templates(library.items());
    }
    // What players did with items: taken from containers (before the
    // containers' scripts hear of it), traded, worn.
    let mut out = Out {
        ids: *next_id,
        ..Out::default()
    };
    // Components and chemicals taken are the party's counts, told to all.
    let mut acquired = Vec::new();
    // How each container's inventory was disturbed, for its disturbed
    // event's script (`GetInventoryDisturbType`): both executables'
    // `CSWSItem::SetPossessor` tell a placeable an item went out
    // (`INVENTORY_DISTURB_TYPE_REMOVED`) or came in (`ADDED`).
    let disturbed = |state: &mut script::State, container: u32, removed: bool| {
        let kind = (container, script::last::DISTURB_TYPE);
        state.last.insert(kind, u32::from(removed));
    };
    for &(container, item, count, who) in &containers.taken {
        acquired.push(state.take_item(library, container.0, item, count, who.0));
        disturbed(state, container.0, true);
    }
    for &(container, who) in &containers.took_all {
        let (any, gained) = state.take_rest(library, container.0, who.0);
        acquired.push(gained);
        if any {
            disturbed(state, container.0, true);
        } else {
            scripts
                .notices
                .push((Some(ObjectId(who.0)), crate::notice::Notice::Empty));
        }
    }
    let told = acquired
        .into_iter()
        .flat_map(script::workbench::Acquired::told);
    scripts.notices.extend(told.map(|notice| (None, notice)));
    for &(container, item, count) in &containers.put {
        let item = state.put_in(item, container.0, count);
        disturbed(state, container.0, false);
        // What its disturbed event's script reads (`GetInventoryDisturbItem`;
        // an item taken out is not kept).
        state
            .last
            .insert((container.0, script::last::DISTURB_ITEM), item);
    }
    let closed_now: Vec<ObjectId> = containers
        .events
        .iter()
        .filter(|(.., event)| *event == Hook::Closed)
        .map(|(container, ..)| ObjectId(container.0))
        .collect();
    super::remains::closed_empty(&view, state, &mut out, &closed_now);
    let taken = super::item_uses::spend(state, library.items(), &view, &mut out, &spent.0);
    let blacked_out = super::movement::screen_blacked_out(&area, now);
    let force_cast_replaced = modes.replaced_now(crate::hooks::ModeCaps::FORCE_CAST, held.world);
    let rules_kotor_replaced = modes.replaced_now(crate::hooks::ModeCaps::RULES_KOTOR, held.world);
    let items_combat_replaced =
        modes.replaced_now(crate::hooks::ModeCaps::ITEMS_COMBAT, held.world);
    let (acted, used_items) = seat_actions(
        state,
        (library, &hooks, &mut mod_components, book),
        &view,
        (
            &inputs.0,
            blacked_out,
            force_cast_replaced,
            rules_kotor_replaced,
            items_combat_replaced,
        ),
        &seats,
        &mut scripts.notices,
        &mut out,
    );
    // The arena's orders and the console's cheats (`cheats`).
    let rules = level.arena_rules();
    let cheating = (inputs.0.actions().iter())
        .any(|(_, action)| matches!(action, Action::Arena(_) | Action::Cheat(_)));
    let mut arena_edits = false;
    let makes = |(_, action): &(_, Action)| {
        matches!(action, Action::MakeCharacter(_) | Action::BringCharacter(_))
    };
    if !fight.0 && inputs.0.actions().iter().any(makes) {
        let is_tsl = level.game() == crate::combat::passive::Game::Tsl;
        arena_edits = own_character::made(
            library,
            &view,
            state,
            &mut personas,
            &inputs.0,
            (is_tsl, hooks.session.newcomers),
            &seats,
            &mut out,
        );
    }
    if rules.is_some() || cheating {
        let bodies: Vec<super::arena::SeatBody> = seats
            .iter()
            .map(|&(seat, player)| (seat, player, acting(&view, seat.0, player)))
            .collect();
        let cheats = &mut cheats.0;
        super::cheats::policy(&inputs.0, &bodies, cheats, &mut out);
        let orders = (&inputs.0, used.0.as_slice());
        arena_edits |= super::arena::orders(
            library,
            &view,
            state,
            orders,
            &bodies,
            (rules, cheats, &mut out),
            book,
        );
        let cheat_orders = (&inputs.0, bodies.as_slice());
        let arena = (rules.is_some(), cheats);
        let known = (&**library, &**level.vehicles());
        arena_edits |=
            super::cheats::orders(known, &view, state, cheat_orders, arena, &mut out, book);
    }
    // The feat lines the minds chose, by a script's talent or by the
    // engine's chooser.
    for &(user, hand, row, engine) in &feat_talents.0 {
        use crate::combat::picks::Picks;
        let who = ObjectId(user.0);
        if let Some(character) = view.thing(who).and_then(|thing| thing.character) {
            let mut sheet = out.sheet(who, character.worn);
            let chosen = if engine {
                Picks::steer(&mut sheet, hand, row)
            } else {
                Picks::choose(&mut sheet, hand, row)
            };
            if chosen {
                out.changes.push(Change::Sheet { who, sheet });
            }
        }
    }
    // The weapon sets the minds switched.
    for who in &swaps.0 {
        script::switch_weapons(library, &view, state, &mut out, ObjectId(who.0));
    }
    // The items' spells the minds used as talents.
    // Each one used leaves the goods (`use_item`), so they are gathered
    // again.
    let mut talents_used = false;
    let talents: Vec<script::Cast> = item_talents
        .0
        .iter()
        .filter_map(|&(user, row, target)| {
            let (user, target) = (ObjectId(user.0), ObjectId(target.0));
            let used = state
                .item_talent(library.items(), &view, user, row)
                .and_then(|item| {
                    state
                        .use_item(library, &view, &mut out, user, item, target)
                        .ok()
                });
            talents_used |= used.is_some();
            // Its talent's action is done once it is used, as KOTOR's
            // ActionUseTalentOnObject: one item for one action, not one
            // again as its round ends (its mind's next "once a round"
            // falls on that very step). Refused (no such item left, its
            // target out of reach), the action fails and goes too: its
            // mind is not asked again every step, its AI choosing anew at
            // its next round.
            if let Some(queue) = state.actions.get_mut(&user.0)
                && queue.first().is_some_and(|front| {
                    matches!(front.action, script::actions::Action::Talent {
                        talent: script::actions::Use::Power(of), ..
                    } if of == row)
                })
            {
                queue.remove(0);
            }
            used.flatten()
        })
        .collect();
    // The grips let go end their impacts' deferred code (`LetGo`).
    state.delayed.retain(|delayed| {
        !delayed
            .spell
            .as_ref()
            .is_some_and(|cast| let_go.0.contains(&(cast.caster, cast.row, cast.target)))
    });
    // The step's casts: the powers' and items' from the fight's step, the
    // items the players used from their screens and the minds' talents. The
    // casts that stand for a mod's rows come last, and no hook reads them.
    let mut casts: Vec<script::Cast> = casts
        .0
        .iter()
        .cloned()
        .chain(bolt_casts)
        .chain(used_items)
        .chain(talents)
        .collect();
    let hooked = casts.len();
    casts.extend(stand_ins.0.iter().cloned());
    // TSL: a party member's player ordering a Force power in a duel that
    // forbids them.
    for who in &ordered.0 {
        if script::in_party(&view, state, ObjectId(who.0)) {
            script::forfeit(&view, state, script::party::forfeit::FORCE_POWERS);
        }
    }
    // The stores of the seats readying for an exit end (R11).
    let mut left_stores = false;
    for (_, body) in &leaving {
        left_stores |= state.end_trade(body.0);
    }
    let handled = acted
        || arena_edits
        || left_stores
        || !taken.is_empty()
        || talents_used
        || !containers.taken.is_empty()
        || !containers.took_all.is_empty()
        || !containers.put.is_empty()
        || locks.used_items;
    heartbeats(&view, library, state, clock.msec, book);
    super::traps::detect(
        &view,
        library,
        state,
        &mut out,
        &mut streams.authority,
        book,
    );
    let mut handled = super::traps::skill_uses(
        &view,
        level,
        library,
        state,
        (&inputs.0, &presses.0),
        &seats,
        &mut out,
        &mut streams.authority,
        book,
    ) || handled;
    triggers(&view, level, library.items(), state, &mut out, book);
    super::traps::shot(&view, state, &mut out, &shot);
    super::spawners::step(
        &view,
        level,
        library,
        state,
        &mut out,
        &mut streams.authority,
        book,
    );
    super::traps::opened_and_used(
        &view,
        library.items(),
        state,
        &mut out,
        &opened.0,
        &used.0,
        book,
    );
    let sight = |from: Vec3, to: Vec3| level.sees(states(), from, to);
    // How much solid stands between two points (metres): the stretch
    // neither end's trace crosses.
    let walls = |from: Vec3, to: Vec3| {
        let length = math::length(math::sub(to, from)) * collision::UNIT;
        let [there, back] = [(from, to), (to, from)].map(|(a, b)| {
            level.with(states(), |world| {
                world
                    .trace(a, b, &collision::Extents::POINT, collision::Contents::SOLID)
                    .fraction
            })
        });
        (1.0 - there - back).fmax(0.0) * length
    };
    perceive(
        &view,
        state,
        &bodies,
        &sight,
        &walls,
        &mut streams.authority,
        book,
    );
    stealth_loss(&view, state);
    // A state that ended runs its bearer's end-of-round script: its AI
    // takes up the fight again. The dead have no round (`rounds`).
    for id in std::mem::take(&mut states_ended.0) {
        if view.thing(ObjectId(id.0)).is_some_and(Thing::dead) {
            continue;
        }
        raise(&view, state, ObjectId(id.0), Hook::EndRound, None);
    }
    for (object, by) in &locks.unlocked {
        let (object, by) = (ObjectId(object.0), ObjectId(by.0));
        state.last.insert((object.0, script::last::UNLOCKED), by.0);
        raise_by(&view, state, object, Hook::Unlock, None, by);
    }
    // Doors and placeables struck: attacked by a weapon (its striker's
    // weapon kept), damaged where the blow told, and dying when they broke.
    // A door that damage broke was opened by its attacker. Its `OnOpen`
    // runs before `OnDamaged`, because both games run it from the damage
    // itself and only queue the damaged event. Its `OnDeath` does not run.
    // TSL's Peragus dormitory door removes the invisible blocker behind it
    // from its `OnOpen`.
    for &super::objects::BlowTaken {
        object,
        by,
        attacked,
        lost,
        broke,
        opened,
        removed,
    } in &battered.0
    {
        if attacked {
            state.last.insert((object.0, script::last::ATTACKER), by.0);
            struck_with(state, by.0);
            raise(&view, state, ObjectId(object.0), Hook::Attacked, None);
        }
        if lost == 0 {
            continue;
        }
        if opened {
            let door = ObjectId(object.0);
            state.last.insert((object.0, script::last::OPENED), by.0);
            raise_by(&view, state, door, Hook::Open, None, ObjectId(by.0));
        }
        state.last.insert((object.0, script::last::DAMAGER), by.0);
        state
            .last
            .insert((object.0, script::last::DAMAGE), u32::from(lost));
        raise(&view, state, ObjectId(object.0), Hook::Damaged, None);
        if broke && !opened {
            state.last.insert((object.0, script::last::KILLER), by.0);
            raise(&view, state, ObjectId(object.0), Hook::Death, None);
        }
        if removed {
            out.changes.push(Change::Destroy {
                who: ObjectId(object.0),
                ms: book.world.timings.killed_placeable_ms,
                going: None,
            });
        }
    }
    // The 107per turret's bolts that met the area's things: each one's
    // user-defined event, the bolt's damage its number (TSL's executable;
    // `world::minigame`).
    for &(thing, damage) in &struck.0 {
        if let Some(script) = view.hook(ObjectId(thing.0), Hook::UserDefined) {
            let mut pending = Pending::new(&script, ObjectId(thing.0));
            pending.number = damage;
            state.pending.push_back(pending);
        }
    }
    for &(door, by, opening) in &opened.0 {
        let door = ObjectId(door.0);
        let hook = if opening.opened() {
            Hook::Open
        } else {
            Hook::FailToOpen
        };
        match by {
            Some(by) => {
                state.last.insert((door.0, script::last::OPENED), by.0);
                if opening != Opening::Reopened {
                    raise_by(&view, state, door, hook, None, ObjectId(by.0));
                }
            }
            None => raise(&view, state, door, hook, None),
        }
    }
    // A creature whose walk a shut door holds (KOTOR's `OnBlocked`: its
    // AI opens the door or bashes a locked one, `k_ai_master`'s 1009):
    // once as the door opens for it, every `BLOCKED_EVERY_MS` while it
    // stays shut.
    let blocked_every_ms = book.scripts.hooks.blocked_every_ms;
    for &(who, door) in &blocked.0 {
        let opens = (opened.0.iter())
            .any(|&(at, by, opening)| at == door && by == Some(who) && opening.opened());
        let again = moment(now, clock.msec, blocked_every_ms, u64::from(who.0));
        if opens || again {
            let who = ObjectId(who.0);
            state
                .last
                .insert((who.0, script::last::BLOCKING_DOOR), door.0);
            raise(&view, state, who, Hook::Blocked, None);
        }
    }
    for (door, by) in &closed.0 {
        let (door, by) = (ObjectId(door.0), ObjectId(by.0));
        state.last.insert((door.0, script::last::CLOSED), by.0);
        raise_by(&view, state, door, Hook::Closed, None, by);
    }
    for (door, by) in &clicked.0 {
        let by = ObjectId(by.0);
        raise_by(&view, state, ObjectId(door.0), Hook::Click, Some(by), by);
    }
    for (container, by, event) in &containers.events {
        let kind = if *event == Hook::Closed {
            script::last::CLOSED
        } else {
            script::last::DISTURBED
        };
        let (container, by) = (ObjectId(container.0), ObjectId(by.0));
        state.last.insert((container.0, kind), by.0);
        raise_by(&view, state, container, *event, None, by);
    }
    // One use of a thing a step for each user: a player's use key and its
    // click (KOTOR's) on it in the same step are one use, as KOTOR's click
    // is, not two (Manaan's water buttons swap a pair of rooms each use:
    // used twice, the swap undid itself).
    let mut once = BTreeSet::new();
    let mut doors = Vec::new();
    for (object, player) in &used.0 {
        let (object, player) = (ObjectId(object.0), ObjectId(player.0));
        if !once.insert((object.0, player.0)) {
            continue;
        }
        let thing = view.thing(object);
        let is_door = thing.and_then(|thing| thing.kind) == Some(ObjectKind::Door);
        if !is_door {
            out.told.push(crate::events::Told::new(
                topics::OBJECT_USED,
                [Some(player.0), Some(object.0)],
                &[("tag", thing.map_or("", Thing::tag))],
            ));
        }
        if is_door {
            doors.push((object, player));
        } else if attacking(&view, state, player, book) {
            // A use while a script has the user attacking waits behind the
            // attack, as KOTOR queues a click behind the character's
            // actions. The script that hears the blow can then clear it.
            // An attack the player stands too far away to strike does not
            // count (`attacking`).
            // Peragus's turbolift console is destroyed by an attack on a
            // hidden object beside it (`a_bash_console`). The blow's script
            // (`k_destroytu`) clears the player's actions and starts the
            // conversation that unlocks the door. The console's menu,
            // opened at once by a use during the attack, held the world
            // then, so that conversation was refused and the door stayed
            // locked for good.
            state.queue(player, script::actions::Action::UseObject { object });
        } else {
            talk_to(&view, state, object, player);
        }
    }
    // A character out of combat has no last hostile actor. TSL's executable
    // clears it whenever a creature's combat state ends, and `CancelCombat`
    // and a surrender end it (K1's [verify]). K1's `k_ai_master` will not
    // talk while the
    // speaker's last hostile actor is alive and in sight: a stun duel's
    // beaten opponent, still standing in Taris's cantina, kept every
    // duelist from talking after it.
    for life in lives.iter().filter(|life| !life.in_combat) {
        state.last.remove(&(life.id.0, script::last::HOSTILE));
    }
    // Powers that reached someone (C15): at most every `DAMAGED_EVERY_MS`
    // per target and caster, a channel's ticks so one event.
    let damaged_every_ms = book.world.timings.damaged_every_ms;
    for spell in &spells.0 {
        let (target, caster) = (spell.target.0, spell.caster.0);
        let last = state.watch.spelled.get(&(target, caster));
        if last.is_some_and(|last| now < last + damaged_every_ms) {
            continue;
        }
        state.watch.spelled.insert((target, caster), now);
        state
            .last
            .insert((target, script::last::SPELL_CASTER), caster);
        state
            .last
            .insert((target, script::last::SPELL), u32::from(spell.row));
        state.last.insert(
            (target, script::last::SPELL_HARMFUL),
            u32::from(spell.harmful),
        );
        if spell.harmful {
            state.last.insert((target, script::last::HOSTILE), caster);
        }
        raise(&view, state, ObjectId(target), Hook::SpellCastAt, None);
    }
    let dead: Vec<ObjectId> = lives
        .iter()
        .filter(|life| life.dead)
        .map(|life| life.id)
        .collect();
    // The characters players control: their own bodies, and those a seat
    // drives.
    let players: Vec<ObjectId> = lives
        .iter()
        .map(|life| life.id)
        .filter(|id| {
            view.thing(*id).is_some_and(|thing| {
                thing.kind.is_none() || thing.character.as_ref().is_some_and(|c| c.driver.is_some())
            })
        })
        .collect();
    for life in lives {
        let Life {
            id,
            hp,
            alive,
            dead,
            ..
        } = life;
        rounds(&view, state, &life, book, view.combat_ai_replaced);
        let hit_at = life.attacker.map_or(0, |(_, at)| at);
        let was = state.watch.seen.insert(
            id.0,
            Watched {
                hp,
                alive,
                dead,
                hit_at,
                damaged_at: None,
                staged_damage: 0,
            },
        );
        let Some(was) = was else { continue };
        let mut damaged_at = was.damaged_at;
        let staged_damage = was.staged_damage.max(0);
        let by = life.attacker.map(|(by, _)| by);
        if let Some(by) = by {
            state.last.insert((id.0, script::last::DAMAGER), by);
        }
        // Attacked (C15): a new hit, at most every `DAMAGED_EVERY_MS` for
        // one attacker; before the damaged event, as KOTOR runs them.
        if let Some((by, at)) = life.attacker
            && was.alive
            && at > was.hit_at
        {
            state.last.insert((id.0, script::last::ATTACKER), by);
            state.last.insert((id.0, script::last::HOSTILE), by);
            struck_with(state, by);
            let last = state.watch.attacked.get(&(id.0, by));
            if last.is_none_or(|last| now >= last + damaged_every_ms) {
                state.watch.attacked.insert((id.0, by), now);
                raise(&view, state, id, Hook::Attacked, None);
            }
        }
        // HP lost while a damaged event waits out `DAMAGED_EVERY_MS` stays
        // owed: its event comes once the wait is over, for all lost since
        // (Davik, held at 1 HP by his script, waits for the event that sees
        // him there; the blow taking him from 2 to 1 came inside the wait,
        // and none after can take more).
        // A death effect (`EffectDeath`) raises no damaged event: TSL's
        // death effect signals only the death [verify in K1's exe].
        // Malachor's Sion, killed so by his last talk's `a_sion`, would
        // otherwise run his damaged event at 1 HP or less (`k_sion_ud`)
        // and start the talk again from his body.
        let total_loss = i64::from(was.hp) - i64::from(hp);
        let death_effect = total_loss >= i64::from(crate::combat::damage::DEATH_BLOW);
        let owed = total_loss > 0 && was.alive && !death_effect;
        let ready = damaged_at.is_none_or(|at| now >= at + damaged_every_ms);
        // Boss HP-threshold scripts run from OnDamaged (TSL's Darth Nihilus at
        // 1 HP calling `a_start_ending` -> `ActionStartConversation("852end")`)
        // have their conversation refused while a world-holding cutscene plays
        // (`852nih`'s half-HP roar, `view.held`): keep live-combat damaged
        // events owed until the held conversation ends, while letting staged
        // cutscene damage (`EffectDamage`, `CutsceneAttack`, assured scripted
        // attacks — K1's Taris duel intro `k_ptar_fight` -> `k_ptar_dueler_ud`)
        // run `Hook::Damaged` immediately during the scene for only the staged
        // portion (leaving any held-back live-combat damage owed until the
        // scene releases), and still interrupting private talks, matches,
        // watching and trades at once (`talk.hurt`, `end_trade`).
        let staged_loss = i64::from(staged_damage).min(total_loss.max(0));
        let due_loss = if !view.held { total_loss } else { staged_loss };
        let due = ready && due_loss > 0;
        if owed && due {
            damaged_at = Some(now);
            // In i64: a death's blow is `i32::MAX` hundredths, so the
            // difference is too.
            let scale = i64::from(script::HUNDREDTHS);
            let lost = (due_loss + scale / 2) / scale;
            let lost = u32::try_from(lost).unwrap_or(u32::MAX);
            state.last.insert((id.0, script::last::DAMAGE), lost);
            raise(&view, state, id, Hook::Damaged, None);
        }
        if owed && ready {
            // A hurt body's conversation is interrupted (R7), its match
            // paused (R9), its watching stopped (R9a), decided from the
            // damage itself: DLG scripts clear actions mid-talk.
            if state.talk.holding(id).is_some()
                || state.plays_pazaak(id)
                || state.watching(id).is_some()
            {
                state.talk.hurt.push(id);
            }
            // A hurt shopper leaves the store (R8), while more than one seat
            // plays a body: one player shops on, as the originals do.
            if view.together() {
                handled |= state.end_trade(id.0);
            }
        }
        // A player's character falling (downed or dead) runs the module's
        // `Mod_OnPlrDeath`, the player its `GetLastPlayerDied`: both
        // executables raise it as a player-controlled creature's hit points
        // reach 0 (`OnApplyDeath`). TSLRCM's Ebon Hawk ends Visas's sparring
        // so, raising the Exile (`k_ebo_plrdead`); the loss waits a step
        // for it (`falls`).
        if was.alive && !alive && players.contains(&id) {
            state
                .last
                .insert((script::MODULE.0, script::last::PLAYER_DIED), id.0);
            raise(&view, state, script::MODULE, Hook::PlayerDeath, None);
        }
        // A fall runs the creature's `OnDeath` as both executables'
        // `OnApplyDeath` does when a party member's hit points reach 0
        // (Atton's `a_attonspirit`); only a death records a killer or gives
        // XP.
        if !was.dead
            && dead
            && let Some(by) = by
        {
            state.last.insert((id.0, script::last::KILLER), by);
        }
        if (was.alive && !alive) || (!was.dead && dead) {
            raise(&view, state, id, Hook::Death, None);
        }
        if !was.dead && dead {
            let tag = view.thing(id).map_or("", Thing::tag);
            out.told.push(crate::events::Told::new(
                topics::CHARACTER_DIED,
                [Some(id.0), by],
                &[("tag", tag)],
            ));
            let xp = kill_xp(&view, library, state, (id, by), book);
            state.reward(&view, by, xp, &mut scripts.notices);
            script::xp::tell_pc_level(library, &view, state);
            if xp > 0 {
                std::sync::Arc::make_mut(&mut progressed.0)
                    .kills
                    .push(crate::snapshot::Kill {
                        dead: id.0,
                        xp,
                        at_ms: now,
                    });
            }
            // A creature not of the party is taken away a while after,
            // leaving its remains (`remains`).
            let party = view
                .thing(id)
                .and_then(|thing| thing.character)
                .is_some_and(|character| character.party);
            if life.creature && !party {
                super::remains::died(&view, state, id, now, book);
            }
        }
        if let Some(watched) = state.watch.seen.get_mut(&id.0) {
            watched.damaged_at = damaged_at;
            if owed && alive {
                if !due {
                    watched.hp = was.hp;
                    watched.staged_damage = staged_damage;
                } else if view.held && staged_loss < total_loss {
                    // Only the staged portion fired during the held scene;
                    // keep the live-combat remainder owed until release.
                    watched.hp = (i64::from(was.hp) - staged_loss)
                        .clamp(i64::from(hp), i64::from(was.hp))
                        as i32;
                }
            }
        }
    }
    super::remains::take_away(&view, library, state, &mut out, &dead, book);
    // Items the party gained and lost: the module's acquire hook for each
    // gained (`GetModuleItemAcquired`; Tatooine's chieftain's map sets a
    // global so), then its unacquire hook for each lost (`GetModuleItemLost`;
    // TSL's Ebon Hawk tells the mine is gone so). What its members wear is
    // the party's too: a weapon put back is neither.
    let mut held: Vec<u32> = party_items(state, &members).collect();
    held.sort_unstable();
    held.dedup();
    // On nearly every step the party holds what it held on the last one.
    // Then nothing was gained or lost, and the set kept is left as it is.
    let same = (state.watch.held.as_ref()).is_some_and(|before| before.iter().eq(&held));
    let (gained, lost): (Vec<u32>, Vec<u32>) = match &state.watch.held {
        Some(before) if !same => {
            let held: BTreeSet<u32> = held.iter().copied().collect();
            (
                held.difference(before).copied().collect(),
                before.difference(&held).copied().collect(),
            )
        }
        _ => (Vec::new(), Vec::new()),
    };
    if !same {
        state.watch.held = Some(held.into_iter().collect());
    }
    let changed = (gained.into_iter().map(|item| (Hook::AcquireItem, item)))
        .chain(lost.into_iter().map(|item| (Hook::UnacquireItem, item)));
    for (hook, item) in changed {
        raise(&view, state, script::MODULE, hook, Some(ObjectId(item)));
    }
    if let Some(before) = counted {
        scripts.counted = Some(match before.is_of(state, &members) {
            true => before,
            false => {
                let now = Counted::of(state, &members);
                out.told.extend(before.told(&now));
                now
            }
        });
    }
    // The party going through an exit (the ready check's ask this step,
    // `party::ready`): the module goes after the step, so its leaving's
    // events run now, once while the party goes on asking.
    let asking = area.pending.is_some();
    if asking && !scripts.leaving {
        state.pending.extend(script::leaving(&view, &state.party));
    }
    scripts.leaving = asking;
    state.strikes.extend(begun.0.iter().copied());
    let talk = &state.talk;
    let conversing = !talk.conversations.is_empty() || !talk.asked.is_empty();
    let busy = !casts.is_empty()
        || !chosen.is_empty()
        || !travels.is_empty()
        || !trips.is_empty()
        || !pazaak.is_empty()
        || !state.pazaak.is_empty()
        || !state.strikes.is_empty()
        || !state.pending.is_empty()
        || !state.actions.is_empty()
        || state.delayed.iter().any(|d| d.due_ms <= now)
        || conversing
        || state.summary_owed
        || !talk.released.is_empty()
        || !talk.barks.is_empty()
        || !state.levelling.is_empty()
        || !scripts.seat_asks.is_empty()
        || script::presentation::level_up_dlg_due(library, state, &view);
    if busy {
        move_meter.swap_into(&mut scripts.report);
        script::ask_checks(
            library,
            state,
            &view,
            &mut scripts.seat_asks,
            &mut streams.authority,
            &mut scripts.report,
            &mut out,
            book,
        );
        script::run_due_with_rules(
            library,
            state,
            &view,
            &casts,
            &mut streams.authority,
            &mut scripts.report,
            &mut out,
            book,
        );
        // The power hooks, after every cast's impact script has run, on the
        // casts of rows a Force power menu offers (`crate::hooks`).
        if !hooks.power.is_empty() {
            let is_power = |row| library.spell(row).menu != script::Menu::None;
            let casts = &casts[..hooked];
            crate::hooks::run_power(&hooks.power, casts, is_power, &mut scripts.state, now);
        }
        move_meter.finish(&mut scripts.report, &scripts.state);
        door_speaks(&view, &mut scripts.state, &out.changes, &doors);
        super::traps::forget(&mut scripts.state, &out.changes);
        scripts.state.goals = out.goals;
        scripts.state.intents = out.intents;
        scripts.changes = out.changes;
        scripts.notices.extend(out.notices);
        if !out.statuses.is_empty() {
            std::sync::Arc::make_mut(&mut progressed.0).statuses.extend(
                out.statuses
                    .into_iter()
                    .map(|kind| crate::snapshot::Status { kind, at_ms: now }),
            );
        }
        float(&mut progressed.0, out.feedback, now);
        scripts.area_sound = out.area_sound;
        scripts.fade = out.fade;
        scripts.world_fade_in = out.world_fade_in;
        scripts.video_effect = out.video_effect;
        if let Some(overlay) = campaign_overlay.as_deref_mut() {
            for intent in out.campaign_intents.drain(..) {
                overlay.push(intent);
            }
        }
        scripts.new_module = out.new_module;
        scripts.lost |= out.lost;
        if let Some(course) = out.minigame {
            match &mut scripts.state.ship_fight {
                Some(fight) => fight.keep(&course),
                None => game.0 = Some(course),
            }
        }
        let told = scripts.state.talk.told();
        if talking.0 != told {
            talking.0 = told;
        }
    } else {
        // A seat's equipping dresses its character anew.
        state.dress_changed(library.items(), &view, &mut out);
        door_speaks(&view, &mut scripts.state, &out.changes, &doors);
        super::traps::forget(&mut scripts.state, &out.changes);
        scripts.changes = out.changes;
        // What the engine's own work told this step (`world::traps`), and
        // floated (a skill check's outcome over its user).
        scripts.notices.extend(out.notices);
        float(&mut progressed.0, out.feedback, now);
        scripts.state.goals.clear();
        move_meter.swap_into(&mut scripts.report);
        move_meter.finish(&mut scripts.report, &scripts.state);
    }
    // A story restore's load is over once its first step's scripts have
    // run: from now on `GetLoadFromSaveGame` returns 0 again.
    scripts.state.load_from_save = false;
    // The power hooks on the casts of mod rows that have a shape and no
    // impact script. Each such row is a Force power, since its shape is one.
    if !hooks.power.is_empty() && !shaped.0.is_empty() {
        crate::hooks::run_power(&hooks.power, &shaped.0, |_| true, &mut scripts.state, now);
    }
    // A co-op race leaves once its runs have finished, or the first long
    // enough ago (M10).
    if scripts.new_module.is_none()
        && let Some(course) = game.0.as_mut()
        && let Some(leaving) = course.leave_due_with_rules(book)
    {
        // The first to finish: its globals the real ones, its movies shown.
        if let Some(winner) = course.run(usize::from(leaving.run)) {
            script::commit_race(&mut scripts.state, &winner.overlay);
        }
        scripts.notices.extend(leaving.movies.iter().map(|movie| {
            let screen = crate::notice::Screen::movie(movie);
            (None, crate::notice::Notice::Show(screen))
        }));
        scripts.new_module = Some(script::NewModule {
            by: ObjectId(leaving.by),
            module: leaving.module,
            tag: leaving.tag,
        });
    }
    // L6 (Opus review): a universe hears who leaves for which module. A cell
    // alone only shows it in its snapshot, and queues nothing for a universe.
    if let Some(new) = &scripts.new_module
        && party_view.as_deref().is_some_and(|view| view.several_cells)
        && let Some(overlay) = campaign_overlay.as_deref_mut()
    {
        overlay.push(sim_world::CampaignIntent::RequestStartNewModule {
            module: new.module.clone(),
            entry: Some(new.tag.clone()),
        });
    }
    // The mods hear what happened, and which quests moved on.
    let quests = scripts.report.talk.iter().skip(talked);
    let quests: Vec<crate::events::Told> = quests
        .filter_map(|line| match line {
            script::dialogue::Line::Journal { quest, entry, .. } => Some(crate::events::Told::new(
                topics::QUEST_STAGE,
                [None, None],
                &[("quest", quest), ("stage", &entry.to_string())],
            )),
            _ => None,
        })
        .collect();
    scripts.told.extend(out.told);
    scripts.screens.extend(out.screens);
    scripts.told.extend(quests);
    // The ids the made objects took are taken (scripts', and mines the
    // engine laid); their spawn scripts run once they stand in the world.
    *next_id = out.ids;
    for made in &out.made {
        first_scripts(&mut scripts.state, made.id, &made.facts);
    }
    scripts.made = out.made;
    // What players see of the items: gathered again when the scripts or a
    // player may have changed them, or the party changed.
    // The containers a seat holds open: what they hold is shown.
    let open: Vec<u32> = things
        .iter()
        .filter_map(|(id, _, object, ..)| {
            let object = object?;
            let container = object.facts.as_ref()?.container;
            (container && object.state.tenants != 0).then_some(id.0.0)
        })
        .collect();
    if busy || handled || scripts.members != members || scripts.open != open {
        // Those in the module: its things, and those made this step.
        let here: Vec<u32> = things
            .iter()
            .map(|(id, ..)| id.0.0)
            .chain(scripts.made.iter().map(|made| made.id.0))
            .collect();
        // The module's containers, in order: those holding nothing are told.
        let mut containers: Vec<u32> = things
            .iter()
            .filter_map(|(id, _, object, ..)| object?.facts.as_ref()?.container.then_some(id.0.0))
            .collect();
        containers.sort_unstable();
        // The living characters, in the order the world gives them in.
        let characters = things
            .iter()
            .filter_map(
                |(id, avatar, object, player, placed, fighting, sheet, ..)| {
                    let fighter = &fighting?.0;
                    (fighter.alive() && (player.is_some() || placed.is_some())).then(|| {
                        let persona =
                            avatar.and_then(|avatar| crate::persona::of(&personas.0, avatar.0));
                        let hands_locked = crate::script::body_hands_locked(
                            Some(library),
                            fighter.look,
                            object.and_then(|o| o.facts.as_deref()),
                            persona,
                        );
                        super::item_uses::Character {
                            id: ObjectId(id.0.0),
                            holder: if in_party(avatar, fighter) {
                                scripts.state.pack_of(id.0.0)
                            } else {
                                id.0.0
                            },
                            sheet: sheet_of(sheet, object),
                            used: fighter.pack.used,
                            hands_locked,
                        }
                    })
                },
            )
            .collect();
        // Scripts are due on every step of a fight, and nearly none of
        // them touches an item: gathering again from the same finds the
        // same, so it is skipped (#395). A sheet changed this step is read
        // by `usable`, so it gathers.
        let state = &scripts.state;
        let from = Gathered {
            items: state.items.stamp(),
            gold: state.gold,
            purses: state.player_purses(),
            packs: state.player_packs(),
            trades: state.trades.clone(),
            costs: state.cost_multipliers.clone(),
            floor: state.floor.clone(),
            module: module.name.clone(),
            library: std::sync::Arc::as_ptr(library) as usize,
            here,
            containers,
            characters,
        };
        let sheets = scripts
            .changes
            .iter()
            .any(|change| matches!(change, Change::Sheet { .. }));
        if handled
            || sheets
            || scripts.members != members
            || scripts.open != open
            || scripts.gathered.as_deref() != Some(&from)
        {
            // The companions waiting at a base are on the pages and the
            // upgrade bench too, so all they wear is shown, not only what
            // is drawn on them (a weapon in their second set).
            let mut shown = members.clone();
            if crate::script::party::at_base(&module.name) {
                shown.extend(scripts.state.party.waiting_creatures());
            }
            let goods = scripts.state.goods(
                &shown,
                from.here.iter().copied(),
                &open,
                &from.containers,
                &module.name,
            );
            if *holding.0 != goods {
                *std::sync::Arc::make_mut(&mut holding.0) = goods;
            }
            scripts.members = members;
            scripts.open = open;
            let before = scripts.changes.len();
            super::item_uses::usable(
                &scripts.state,
                library,
                &from.characters,
                &taken,
                &mut scripts.changes,
            );
            // A sheet `usable` changed is not yet the character's: the
            // next step gathers again.
            scripts.gathered = (scripts.changes.len() == before).then(|| std::sync::Arc::new(from));
        }
    }
    // A new party leader (a portrait click, `SetPartyLeader`) takes the
    // view the first seat had: its player goes on looking the same way,
    // rather than through the body's own old aim, which turned it round.
    let leading_after = super::lent(&scripts.state.party)
        .map(|body| body.0)
        .or(leader_own);
    let seat_angles = inputs
        .0
        .get(super::LEADER_SEAT)
        .map(|command| command.angles);
    if let (Some(before), Some(after), Some(angles)) = (leading_before, leading_after, seat_angles)
        && before != after
        && let Some(view) = things.iter().find_map(|(id, _, _, player, ..)| {
            (id.0.0 == before).then(|| player.map(|player| player.0.view))?
        })
    {
        scripts.changes.push(Change::TakeView {
            who: ObjectId(after),
            angles,
            view,
        });
    }
    show_progress(&scripts.state, now, &mut progressed);
    if tabled.0 != scripts.state.pazaak {
        tabled.0.clone_from(&scripts.state.pazaak);
    }
    scripts.things = list;
    scripts.thing_ids = thing_ids;
}

/// Whether `seat` may set the AI style of creature `body`
/// (`Action::AiStyle`): it is an available companion of the party table,
/// and either `seat` plays it, or `seat` is the first seat and no other
/// seat plays it.
fn sets_ai_style(
    table: &crate::script::party::Party,
    fighters: &BTreeMap<u32, &crate::combat::Fighter>,
    seat: crate::input::Seat,
    body: u32,
) -> bool {
    let companion = table.available.values().any(|npc| npc.object == Some(body));
    let driver = fighters.get(&body).and_then(|fighter| fighter.mind.driver);
    companion
        && match driver {
            Some(driver) => driver == seat,
            None => seat == super::LEADER_SEAT,
        }
}

/// The first seat's player making a companion in the party its leader,
/// or itself again (the party table is the host's, I30 P4), or turning
/// solo mode on or off: the companions follow the first seat's leader,
/// so only that seat's solo mode is theirs (a guest leads no one). Then
/// control passes on from a fallen leader (`passes_on`). `leader_own` is
/// the first seat's own character, and `fighters` every character's
/// fighter by id. Returns the body the first seat led with before the
/// orders, for the view hand-over (`Change::TakeView`).
///
/// A player may also set a companion's AI style here (`sets_ai_style`).
///
/// The scripts' step runs it, and so does a zero-time step while the party
/// is paused (`modes::paused_actions`), so a leader, solo or AI style change
/// taken during a pause is the same as one taken while the game runs.
pub(super) fn party_orders(
    state: &mut State,
    actions: &[(crate::input::Seat, Action)],
    leader_own: Option<u32>,
    fighters: &BTreeMap<u32, &crate::combat::Fighter>,
    world_held: bool,
) -> Option<u32> {
    let leading_before = super::lent(&state.party).map(|body| body.0).or(leader_own);
    // A companion another seat plays is that seat's, so the first seat
    // cannot lead through it.
    let guests = |body: Option<u32>| {
        body.and_then(|body| fighters.get(&body))
            .and_then(|fighter| fighter.mind.driver)
            .is_some_and(|seat| seat != super::LEADER_SEAT)
    };
    for (seat, action) in actions {
        let table = &mut state.party;
        let leads = *seat == super::LEADER_SEAT;
        match *action {
            Action::SetLeader(u8::MAX) if leads => table.leader = None,
            Action::SetLeader(npc)
                if leads
                    && table.has(npc)
                    && !guests(table.available.get(&npc).and_then(|slot| slot.object)) =>
            {
                table.leader = Some(npc);
            }
            Action::Lead(body) if leads && !guests(Some(body.0)) => {
                table.lead(body.0, leader_own);
            }
            Action::Solo(on) if leads => table.solo = on,
            Action::AiStyle { who, style }
                if crate::script::party::OFFERED_AI_STYLES.contains(&style)
                    && sets_ai_style(table, fighters, *seat, who.0) =>
            {
                table.ai_styles.insert(who.0, i32::from(style));
            }
            _ => {}
        }
    }
    if let Some(next) = passes_on(&state.party, leader_own, fighters) {
        state.party.lead(next, leader_own);
    }
    let leading_after = super::lent(&state.party).map(|body| body.0).or(leader_own);
    if !world_held
        && leading_after != leading_before
        && let Some(new_leader) = leading_after
    {
        // Drop stale companion AI follow moves (`force_ms: None`) and their
        // active movement goal when leadership changes outside cutscenes so
        // manual seat input takes control instead of being suppressed as driven.
        if let Some(queue) = state.actions.get_mut(&new_leader) {
            queue.retain(|queued| {
                !matches!(
                    queued.action,
                    crate::script::actions::Action::Move { force_ms: None, .. }
                )
            });
            if queue.is_empty() {
                state.actions.remove(&new_leader);
            }
        }
        state.goals.remove(&new_leader);
    }
    leading_before
}

/// Control passing on from a fallen leader, as in K1 and TSL: when the body
/// the first seat leads through (`own`, its own character; the one it is
/// switched to; the companion leading) is down, the next party member
/// standing leads, in the leader key's order (the seat's character, then
/// the companions by id, from the fallen one round), past any companion a
/// guest plays. None while the leader stands or no one else does (the whole
/// party down is the loss, `falls`). It leads as the key's choice would
/// (`Party::lead`), and keeps leading once the fallen get up.
fn passes_on(
    table: &crate::script::party::Party,
    own: Option<u32>,
    fighters: &BTreeMap<u32, &crate::combat::Fighter>,
) -> Option<u32> {
    let switched = table.switched_body();
    let acting = super::lent(table).map(|body| body.0).or(switched).or(own)?;
    if !fighters
        .get(&acting)
        .is_some_and(|fighter| fighter.downed() || fighter.unconscious())
    {
        return None;
    }
    let mut companions: Vec<u32> = table
        .creatures()
        .filter(|body| Some(*body) != switched)
        .collect();
    companions.sort_unstable();
    let order: Vec<u32> = switched.or(own).into_iter().chain(companions).collect();
    let at = order.iter().position(|body| *body == acting)?;
    let free = |body: &u32| {
        fighters.get(body).is_some_and(|fighter| {
            fighter.alive()
                && fighter
                    .mind
                    .driver
                    .is_none_or(|seat| seat == super::LEADER_SEAT)
        })
    };
    order
        .iter()
        .cycle()
        .skip(at + 1)
        .take(order.len() - 1)
        .copied()
        .find(free)
}

/// The journal, the party's XP, the careers and the skill points left
/// unspent as everyone sees them, when
/// they moved; the kills' XP and the statuses kept until their time
/// (`now_ms`) is up.
fn show_progress(state: &State, now_ms: u64, progressed: &mut super::Progressed) {
    use crate::snapshot::{Feedback, Kill, Status};
    let xp = state.xp(state.first_learner());
    let learners = state.player_learners();
    let current = &progressed.0;
    let expired = current
        .kills
        .iter()
        .any(|kill| now_ms >= kill.at_ms + Kill::SHOWN_MS)
        || current
            .feedback
            .iter()
            .any(|feedback| now_ms >= feedback.at_ms + Feedback::SHOWN_MS)
        || current
            .statuses
            .iter()
            .any(|status| now_ms >= status.at_ms + Status::KEPT_MS);
    let companions: std::collections::BTreeMap<u32, u8> = state
        .party
        .available
        .iter()
        .filter_map(|(&npc, slot)| Some((slot.object?, npc)))
        .collect();
    let unjoined_switch = state.is_object_switch();
    let differs = current.xp != xp
        || current.learners != learners
        || current.journal != state.journal
        || current.careers != state.careers
        || current.unspent != state.unspent
        || current.companions != companions
        || current.unjoined_switch != unjoined_switch;
    if !expired && !differs {
        return;
    }
    let shown = std::sync::Arc::make_mut(&mut progressed.0);
    if expired {
        shown
            .kills
            .retain(|kill| now_ms < kill.at_ms + Kill::SHOWN_MS);
        shown
            .feedback
            .retain(|feedback| now_ms < feedback.at_ms + Feedback::SHOWN_MS);
        shown
            .statuses
            .retain(|status| now_ms < status.at_ms + Status::KEPT_MS);
    }
    if differs {
        shown.journal.clone_from(&state.journal);
        shown.xp = xp;
        shown.learners = learners;
        shown.careers.clone_from(&state.careers);
        shown.unspent.clone_from(&state.unspent);
        shown.companions = companions;
        shown.unjoined_switch = unjoined_switch;
    }
}

/// TSL's forfeit conditions an equip by a player's `action` on `who` broke
/// (`script::forfeit_equip`).
fn equipped(
    library: &script::Library,
    view: &View,
    state: &mut State,
    who: ObjectId,
    action: &Action,
) {
    if let Action::Equip { item, slot } | Action::EquipOn { item, slot, .. } = action {
        script::forfeit_equip(library, view, state, who, (*item, *slot));
    }
}

/// The locked doors players used this step (`doors`: door, user) speak
/// their `Conversation` once their fail-to-open scripts have run: only a
/// door the scripts left locked and shut (`changes`) that nobody talks
/// with already and that barked nothing. A door's `Conversation` is the
/// UTD's own field; reone never speaks one, and when K1's exe does is not
/// read [verify in the game]: Room 3's door on the Endar Spire explains
/// Security so (its script only brings Trask over); the first door's
/// script unlocks and opens it for Trask, or speaks itself.
fn door_speaks(view: &View, state: &mut State, changes: &[Change], doors: &[(ObjectId, ObjectId)]) {
    for &(door, user) in doors {
        let unlocked = changes.iter().any(|change| match *change {
            Change::Lock { door: of, locked } => of == door && !locked,
            Change::Door { door: of, open, .. } => of == door && open,
            _ => false,
        });
        let locked = view.thing(door).and_then(|thing| thing.locked) == Some(true);
        // A conversation of one line is a bark, over at once: one its
        // script barked is its answer too ("Locked" over it is the
        // engine's, `world::locks`).
        let talk = &state.talk;
        let locked_word = script::dialogue::Said::StrRef(super::locks::lines::LOCKED_WORD);
        let talking = talk.conversations.iter().any(|c| c.owner == door)
            || talk.asked.iter().any(|start| start.owner == door)
            || talk
                .barks
                .iter()
                .any(|bark| bark.who == door && bark.text != locked_word);
        if locked && !unlocked && !talking {
            talk_to(view, state, door, user);
        }
    }
}

/// A creature's combat rounds (I22 C14): from when it is in combat, a round
/// every `ROUND_MS` while it lives and stays so, each ending in its
/// end-of-round event. One taking part in a conversation (its owner, its
/// player, the one speaking) hears no end of its rounds, as KOTOR's
/// dialogue holds its creatures out of combat: Jorak Uln, in combat from
/// the punishment his questions deal, would run `k_ai_master`'s round,
/// whose `ClearAllActions` takes the resume his scene queued. Its rounds
/// run all the same, for a script's attack lasts to the end of its round
/// (`Action::Attack`): a conversation's owner told to spar while its line
/// pauses (Garrum on Tar'eelok, a mod's `dan13_cort`) ends its attack, and
/// the resume queued behind it comes. A round a scene's blow began
/// (`CutsceneAttack`, `script::last::SCENE_ROUND`) ends with no event
/// either, as TSL's executable ends a cutscene round with no end-of-round
/// script and no attack of its own queued [verify in K1's exe]: the
/// Handmaiden, sparring in TSLRCM's `atthand` with blows the scene
/// scripts, would otherwise turn her own AI on Atton as he stands by, and
/// Kreia, hearing him shout, would come and kill her.
fn rounds(
    view: &View,
    state: &mut State,
    life: &Life,
    book: &rules::RuleBook,
    combat_ai_replaced: bool,
) {
    let id = life.id;
    if !(life.creature && life.alive && life.in_combat) {
        // A scene's blow is given before its giver is in combat (the blow
        // lands half a round on): its mark goes only with a fight that was.
        if state.rounds.remove(&id.0).is_some() {
            state.last.remove(&(id.0, crate::script::last::SCENE_ROUND));
        }
        return;
    }
    let now = view.now_ms;
    let round_ms = book.combat.timing.round_ms;
    let next = state.rounds.entry(id.0).or_insert(now + round_ms);
    // A combat round does not end while the character uses an item through
    // an action. It ends on the first step after the use is over. The
    // round's AI script clears the character's actions, and that would
    // break the use off.
    if now >= *next && !life.using_item {
        *next = now + round_ms;
        let talking = state.talk.with(id, view.host(&state.party)).is_some();
        let scene = (state.last).contains_key(&(id.0, crate::script::last::SCENE_ROUND));
        // A character in a grapple finisher decides nothing until it is let
        // go: its AI would change its weapon or use a talent in the hold.
        if !combat_ai_replaced && !talking && !scene && !life.grappled {
            raise(view, state, id, Hook::EndRound, None);
        }
    }
}

/// Each object's heartbeat when its moment in the period comes this step.
fn heartbeats(
    view: &View,
    library: &script::Library,
    state: &mut State,
    msec: u32,
    book: &rules::RuleBook,
) {
    let heartbeat_ms = book.world.timings.heartbeat_ms;
    let due = |phase: u64| moment(view.now_ms, msec, heartbeat_ms, phase);
    for id in [AREA, MODULE] {
        if due(0) {
            raise(view, state, id, Hook::Heartbeat, None);
        }
    }
    let has_pc_heartbeat = library
        .program(script::presentation::PC_HEARTBEAT)
        .is_some();
    // An encounter's runs on its own clock while it is active
    // (`world::spawners`).
    let beating = |thing: &&Thing| {
        (thing.index.is_some() && thing.kind != Some(ObjectKind::Encounter))
            || thing.character.is_some()
    };
    for thing in view.things.iter().filter(beating) {
        if thing.dead()
            || state.heartless.contains(&thing.id.0)
            || (view.facts(thing.id).is_none() && !has_pc_heartbeat)
        {
            continue;
        }
        // KOTOR's objects keep each its own timer from when it was
        // made; a prime spreads the phases by id instead [verify in K1's
        // exe], but one TSL's `ForceHeartbeat` ran keeps its period from
        // then (`State::beats`).
        let phase = state
            .beats
            .get(&thing.id.0)
            .copied()
            .unwrap_or(u64::from(thing.id.0) * 997);
        if due(phase) {
            raise(view, state, thing.id, Hook::Heartbeat, None);
        }
    }
}

/// Characters coming into and leaving triggers; one coming into a trap
/// springs it first (`traps::spring`), then the trigger's `OnEnter` runs.
fn triggers(
    view: &View,
    level: &Level,
    catalog: &crate::inventory::Catalog,
    state: &mut State,
    out: &mut Out,
    book: &rules::RuleBook,
) {
    let characters: Vec<&Thing> = view
        .things
        .iter()
        // Characters only: a door or placeable has hit points too (the
        // Unknown World temple's tile lights stand on its tiles). A downed
        // party member stays where it fell, inside.
        .filter(|thing| {
            thing.character.is_some_and(|c| {
                thing.hp.is_some_and(|(hp, _)| hp > 0) || c.downed
            })
        })
        .collect();
    for trigger in view
        .things
        .iter()
        .filter(|t| t.kind == Some(ObjectKind::Trigger))
    {
        let Some(facts) = trigger.index.and_then(|index| view.object(index)) else {
            continue;
        };
        let inside: Vec<u32> = characters
            .iter()
            .filter(|thing| {
                super::traps::holds(level, facts, trigger.position, thing.position, book)
            })
            .map(|thing| thing.id.0)
            .collect();
        let before = state
            .occupants
            .get(&trigger.id.0)
            .cloned()
            .unwrap_or_else(Vec::new);
        for id in &inside {
            if !before.contains(id) {
                if let Some(creature) = view.thing(ObjectId(*id))
                    && super::traps::armed(trigger)
                {
                    super::traps::spring(
                        (view, catalog),
                        state,
                        out,
                        trigger,
                        creature,
                        false,
                        book,
                    );
                }
                if facts.exit().is_none() {
                    out.told.push(crate::events::Told::new(
                        topics::TRIGGER_ENTERED,
                        [Some(*id), Some(trigger.id.0)],
                        &[("tag", trigger.tag())],
                    ));
                    raise(view, state, trigger.id, Hook::Enter, Some(ObjectId(*id)));
                }
            }
        }
        for id in &before {
            if !inside.contains(id) {
                raise(view, state, trigger.id, Hook::Exit, Some(ObjectId(*id)));
            }
        }
        if inside.is_empty() {
            state.occupants.remove(&trigger.id.0);
        } else {
            state.occupants.insert(trigger.id.0, inside);
        }
    }
}

/// A jump of `who` at `ms` to `mark` (metres, soles) as it came out: the
/// place `free` found (a box origin, units), and of the living bodies
/// `others` (id, box origin in units, clearance in units) the one nearest
/// the mark whose clearance covers it: what displaced the jump.
#[cfg(feature = "probes")]
fn jumped(
    (ms, who): (u64, ObjectId),
    (mark, from, on_mesh): ([f32; 3], [f32; 3], bool),
    free: Option<[f32; 3]>,
    others: impl Iterator<Item = (u32, [f32; 3], f32)>,
) -> crate::script::Jumped {
    let soles = |origin: [f32; 3]| {
        let at = scale(origin, collision::UNIT);
        [
            at[0],
            at[1],
            at[2] + crate::motion::SOLE_Z * collision::UNIT,
        ]
    };
    let displaced_by = others
        .map(|(id, origin, clearance)| {
            let apart = crate::math::flat_distance(soles(origin), mark);
            (id, apart, clearance * collision::UNIT)
        })
        .filter(|&(_, apart, clearance)| apart < clearance)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, ..)| id);
    crate::script::Jumped {
        ms,
        who,
        mark,
        from: soles(from),
        on_mesh,
        landed: free.map(soles),
        displaced_by,
    }
}

impl SimWorld {
    /// What the scripts keep (a save carries it).
    pub fn script_state(&self) -> &State {
        &self.world.resource::<Scripts>().state
    }

    pub fn hints(&self) -> crate::script::Hints {
        self.script_state().hints
    }

    /// The loading screens' hints, as they stand after one was shown.
    pub fn set_hints(&mut self, hints: crate::script::Hints) {
        self.world.resource_mut::<Scripts>().state.hints = hints;
    }

    /// The scripts' state from a save or a recording.
    ///
    /// The reply last picked (`Talk::picked`) is not in the script state's
    /// bytes. The snapshot carries it (`Told::picked`), so the world keeps
    /// the one its snapshot shows. A state read back from bytes would
    /// otherwise forget the reply, the next step would show none, and the
    /// world would no longer hash as the world that was saved or recorded.
    pub fn set_script_state(&mut self, mut state: State) {
        if let Some(talking) = self.world.get_resource::<super::Talking>() {
            state.talk.picked = talking.0.picked.clone();
        }
        let factions = state.factions.clone();
        {
            let mut scripts = self.world.resource_mut::<Scripts>();
            scripts.state = state;
            scripts.gather_goods_again();
            scripts.told_ai_styles = None;
        }
        // Pre-bump saves only kept script-changed object factions in script state.
        if !factions.is_empty() {
            let mut objects = self.world.query::<(&super::Id, &mut super::Object)>();
            for (id, mut object) in objects.iter_mut(&mut self.world) {
                if object.state.faction.is_none()
                    && let Some(&faction) = factions.get(&id.0.0)
                {
                    object.state.faction = Some(faction);
                }
            }
        }
        super::scene::resync_world_views(&mut self.world);
    }

    /// Where scripted moves route objects now (units), by id.
    pub fn script_goals(&self) -> &BTreeMap<u32, Goal> {
        &self.world.resource::<Scripts>().state.goals
    }

    /// Whom scripted attacks have objects fight now, by id.
    pub fn script_intents(&self) -> &BTreeMap<u32, Intent> {
        &self.world.resource::<Scripts>().state.intents
    }

    /// The door or placeable a script's attack has `who` (a player) strike
    /// now, at the front of its queue: struck once it stands within
    /// `script::DOOR_REACH` of it, its legs its seat's (`Action::Attack` on
    /// an object). TSL's Peragus shift console's "[Destroy the console]".
    pub fn assigned_strike(&self, who: SimId) -> Option<SimId> {
        let state = &self.world.resource::<Scripts>().state;
        match state.actions.get(&who.0)?.first()?.action {
            crate::script::actions::Action::Attack { target, .. } => Some(SimId(target.0)),
            _ => None,
        }
    }

    /// What the scripts did, for reports.
    pub fn script_report(&self) -> &Report {
        &self.world.resource::<Scripts>().report
    }

    /// The scripts' state and report, out of this world (an install
    /// carries them to the next).
    pub(crate) fn take_scripts(&mut self) -> Scripts {
        self.world
            .remove_resource::<Scripts>()
            .unwrap_or_else(Scripts::default)
    }

    /// An install's scripts: those carried over, without what the module
    /// left behind still waiting (its events, deferred code and queues),
    /// then the module's entry events: on its first install the area's
    /// `OnEnter` for each creature placed in it (KOTOR 2), each creature's
    /// spawn script and first heartbeat in the module's order,
    /// `Mod_OnModLoad`, then for each seat's PC (its own player, or the creature the first seat
    /// is switched to; not a companion a guest drives: it came with the
    /// party) `Mod_OnClientEntr` and the area's `OnEnter`.
    pub(crate) fn enter_module(&mut self, carried: Scripts) {
        let mut carried = Scripts {
            state: carried.state,
            report: carried.report,
            ..Scripts::default()
        };
        // Partition state into campaign-global and cell-local halves (`PR 4.0a`)
        // so module entry resets only cell-local queues/runtime state while
        // preserving universe-global campaign progress.
        let (mut campaign, mut cell) = std::mem::take(&mut carried.state).split_campaign_cell();
        let left = cell.reset_for_module_entry();
        if left > 0 {
            carried
                .report
                .line(format!("left behind: {left} scripts and queues waiting"));
        }
        campaign.party.selection = None;
        campaign.party.restrict = false;
        carried.state = State::join_campaign_cell(campaign, cell);
        let state = &mut carried.state;
        state.leave_matches();
        state.ship_fight = (self.level().ship_fight())
            .and_then(|_| Some(crate::minigame::ShipFight::new(self.level().minigame()?)));
        // A module come back to: what it left waiting goes on.
        if let Some(module) = self.level().module() {
            let now = self.world.resource::<super::Clock>().time_ms;
            state.return_to(&module.name, now);
        }
        // The animations the dropped queues played stop with them. A body
        // that died in place keeps its dying clip, so it still lies as the
        // clip left it when the party comes back. Without the clip the views
        // drop it as a ragdoll again (the krayt dragon's body fell through
        // the dunes). A loop played until stopped loops on as well
        // (`Acting::outlives_a_clear`).
        for mut fighting in self
            .world
            .query::<&mut Fighting>()
            .iter_mut(&mut self.world)
        {
            if !fighting.0.acting.is_some_and(Acting::outlives_a_clear) {
                fighting.0.acting = None;
            }
            // The new area makes its bodies afresh: a script's lit saber
            // (`SetOverrideLightsaberState`, one act) does not come along.
            if fighting.0.sheath == Sheath::Lit {
                fighting.0.sheath = Sheath::Fight;
                fighting.0.saber.on = false;
            }
        }
        let level = self.level().clone();
        if let (Some(module), Some(library)) = (level.module(), level.scripts()) {
            let ids: BTreeMap<u32, u32> = self
                .world
                .query::<(&Id, &Object)>()
                .iter(&self.world)
                .map(|(id, object)| (object.index, id.0.0))
                .collect();
            if state.spawned.insert(script::key(&module.name)) {
                // The area's ARE makes it unescapable from its first visit
                // on, until a script says otherwise.
                if module.unescapable {
                    state.unescapable.insert(script::key(&module.name));
                }
                // The first visit: the module's placements come alive,
                // every one's starting items (I19), then the creatures'
                // spawn scripts. What play made (the companions carried in
                // among it) came alive when it was made.
                let instances = &self.world.resource::<super::Module>().instances;
                let placed: Vec<(u32, &crate::module::ObjectData)> = instances
                    .placements()
                    .filter_map(|(number, facts)| Some((*ids.get(&number)?, facts)))
                    .collect();
                // In KOTOR 2 the area's OnEnter hears each creature placed
                // in it, before the creatures' own first scripts. The
                // executables raise it for every creature added to a new
                // area, and none for an area that a save brings back.
                // `k_enter_dan` puts Saedhe in place on any arrival, so it
                // must run before Saedhe's first heartbeat. K1 raises the
                // events too, but many of its OnEnter scripts do not ask
                // who enters, and none is known to need them (Q-0790).
                if crate::combat::passive::Game::named(&module.game)
                    == crate::combat::passive::Game::Tsl
                    && let Some(script) =
                        Hook::Enter.in_scripts(script::Holder::Area, &module.area_scripts)
                {
                    for (id, facts) in &placed {
                        if facts.kind == crate::module::ObjectKind::Creature {
                            let mut pending = Pending::new(script, AREA);
                            pending.entering = Some(ObjectId(*id));
                            state.pending.push_back(pending);
                        }
                    }
                }
                let book = self.world.resource::<super::RuleBookRes>().0.clone();
                let balanced = come_alive(state, library, &placed, &book, true);
                self.balance(balanced);
            }
            let mut players: Vec<(u8, ObjectId)> = self
                .world
                .query::<(&Id, &Avatar, Option<&Object>)>()
                .iter(&self.world)
                .filter(|(_, avatar, object)| super::switch::pc(avatar, *object))
                .map(|(id, avatar, _)| (avatar.0.0, ObjectId(id.0.0)))
                .collect();
            players.sort();
            let mut queue = |hook: Hook, caller: ObjectId, entering: Option<ObjectId>| {
                let (holder, scripts) = if caller == MODULE {
                    (script::Holder::Module, &module.module_scripts)
                } else {
                    (script::Holder::Area, &module.area_scripts)
                };
                if let Some(script) = hook.in_scripts(holder, scripts) {
                    let mut pending = Pending::new(script, caller);
                    pending.entering = entering;
                    state.pending.push_back(pending);
                }
            };
            let first = players.first().map(|(_, player)| player.0);
            carried.told.push(crate::events::Told::new(
                topics::MODULE_ENTERED,
                [first, None],
                &[("module", &module.name)],
            ));
            queue(Hook::ModuleLoad, MODULE, None);
            for (_, player) in &players {
                queue(Hook::Enter, MODULE, Some(*player));
                queue(Hook::Enter, AREA, Some(*player));
            }
            // The area's OnEnter hears each companion the party brings in
            // too, in the party's order, as the executables raise the
            // area's entered event for every creature added to it (TSL's
            // CSWSArea::AddObjectToArea signals script event 12 for a
            // creature, a player's or not; the module's OnClientEnter is a
            // client's alone). So a script asking whether the one entering
            // is GetFirstPC finds the main character among them, even while
            // a companion leads (232TEL's k_232_enter gives the Exile back
            // after Bao-Dur led the party in). The order [verify in the exe].
            let bodies: BTreeSet<u32> = self
                .world
                .query::<&Id>()
                .iter(&self.world)
                .map(|id| id.0.0)
                .collect();
            let companions: Vec<ObjectId> = state
                .party
                .members
                .iter()
                .filter_map(|npc| state.party.available.get(npc)?.object)
                .filter(|object| bodies.contains(object))
                .map(ObjectId)
                .filter(|object| !players.iter().any(|(_, player)| player == object))
                .collect();
            for companion in companions {
                queue(Hook::Enter, AREA, Some(companion));
            }
        }
        self.world.insert_resource(carried);
        super::scene::resync_world_views(&mut self.world);
    }

    /// The players for whom this module was made are still on their way. Its load script runs
    /// when they arrive ([`Self::greet`]), and mods hear of it then.
    pub(crate) fn begins_later(&mut self) {
        let level = self.level().clone();
        let Some(module) = level.module() else {
            return;
        };
        let load = Hook::ModuleLoad.in_scripts(script::Holder::Module, &module.module_scripts);
        let scripts = self.world.resource_mut::<Scripts>().into_inner();
        (scripts.told).retain(|told| told.topic != topics::MODULE_ENTERED);
        let pending = &mut scripts.state.pending;
        let is_load = |run: &Pending| run.caller == MODULE && Some(run.script.as_str()) == load;
        if let Some(at) = pending.iter().position(is_load) {
            pending.remove(at);
        }
    }

    /// Those in `who` have come into the running module. They bring nothing along that they
    /// had begun, and the scripts of the module and the area hear of them, as after an install
    /// ([`Self::enter_module`]).
    pub(crate) fn greet(&mut self, who: &crate::install::Arriving) {
        let bodies: BTreeSet<u32> = (who.players.iter().map(|(_, id)| id.0))
            .chain(who.companions.iter().map(|id| id.0))
            .collect();
        for (id, mut fighting) in self
            .world
            .query::<(&Id, &mut Fighting)>()
            .iter_mut(&mut self.world)
        {
            if !bodies.contains(&id.0.0) {
                continue;
            }
            if !fighting.0.acting.is_some_and(Acting::outlives_a_clear) {
                fighting.0.acting = None;
            }
            if fighting.0.sheath == Sheath::Lit {
                fighting.0.sheath = Sheath::Fight;
                fighting.0.saber.on = false;
            }
        }
        // A companion whom a guest drives enters the area as one, and not as a player.
        let pcs: BTreeSet<u32> = self
            .world
            .query::<(&Id, &Avatar, Option<&Object>)>()
            .iter(&self.world)
            .filter(|(_, avatar, object)| super::switch::pc(avatar, *object))
            .map(|(id, ..)| id.0.0)
            .collect();
        let level = self.level().clone();
        let scripts = self.world.resource_mut::<Scripts>().into_inner();
        let state = &mut scripts.state;
        for id in &bodies {
            state.actions.remove(id);
        }
        state.delayed.retain(|run| !bodies.contains(&run.caller.0));
        state.pending.retain(|run| !bodies.contains(&run.caller.0));
        if who.players.iter().any(|(seat, _)| *seat == crate::Seat(0)) {
            state.party.selection = None;
            state.party.restrict = false;
        }
        let (Some(module), Some(_)) = (level.module(), level.scripts()) else {
            return;
        };
        let cell = state.current_cell;
        let mut queue = |hook: Hook, caller: ObjectId, entering: Option<ObjectId>| {
            let (holder, scripts) = if caller == MODULE {
                (script::Holder::Module, &module.module_scripts)
            } else {
                (script::Holder::Area, &module.area_scripts)
            };
            if let Some(script) = hook.in_scripts(holder, scripts) {
                let mut pending = Pending::new(script, caller);
                pending.entering = entering;
                pending.origin_cell = cell;
                state.pending.push_back(pending);
            }
        };
        if who.is_first {
            queue(Hook::ModuleLoad, MODULE, None);
        }
        let (players, others): (Vec<u32>, Vec<u32>) = (who.players.iter().map(|(_, id)| id.0))
            .chain(who.companions.iter().map(|id| id.0))
            .partition(|id| pcs.contains(id));
        for player in &players {
            queue(Hook::Enter, MODULE, Some(ObjectId(*player)));
            queue(Hook::Enter, AREA, Some(ObjectId(*player)));
        }
        for companion in others {
            queue(Hook::Enter, AREA, Some(ObjectId(companion)));
        }
        scripts.told.push(crate::events::Told::new(
            topics::MODULE_ENTERED,
            [players.first().copied(), None],
            &[("module", &module.name)],
        ));
    }

    /// The creatures `come_alive` found scaled take their scaled sheets,
    /// which ride in the snapshot from then on, and stand at full vitality
    /// and a full second bar, as TSL's executable leaves them.
    fn balance(&mut self, balanced: Vec<(u32, Sheet, u8)>) {
        if balanced.is_empty() {
            return;
        }
        let found: Vec<(Entity, Sheet, u8)> = self
            .world
            .query::<(Entity, &Id)>()
            .iter(&self.world)
            .filter_map(|(entity, id)| {
                let &(_, sheet, spawn_pc_level) = balanced.iter().find(|(of, ..)| *of == id.0.0)?;
                Some((entity, sheet, spawn_pc_level))
            })
            .collect();
        for (entity, sheet, spawn_pc_level) in found {
            let mut entity = self.world.entity_mut(entity);
            if let Some(mut fighting) = entity.get_mut::<Fighting>() {
                fighting.0.hp = i32::from(sheet.max_hp) * script::HUNDREDTHS;
                fighting.0.fp = i32::from(sheet.pool()) * script::HUNDREDTHS;
                fighting.0.spawn_player_level = spawn_pc_level;
            }
            entity.insert(PlayerSheet(sheet));
        }
    }

    /// What reconciling the saved objects with the module's data did as
    /// this world loaded or entered its module (`crate::reconcile`); none
    /// when it did not run.
    pub fn reconciled(&self) -> Option<&crate::reconcile::Report> {
        self.world
            .resource::<super::Module>()
            .arrival
            .reconciled
            .as_ref()
    }

    /// The module's saved objects reconciled with its data (`report`): its
    /// new placements come alive, in their order, as on a first arrival.
    /// The creatures a story restore kept (`Report::resumed`) take their
    /// templates' items and KOTOR II's enemy scaling, but run no spawn
    /// script, and then the hit points the story gave them.
    pub(crate) fn reconciled_with(&mut self, report: crate::reconcile::Report) {
        let level = self.level().clone();
        if let Some(library) = level.scripts() {
            let resumed: Vec<SimId> = report.resumed.iter().map(|(id, _)| *id).collect();
            let added = self.facts_of(&report.added);
            let kept = self.facts_of(&resumed);
            let book = self.world.resource::<super::RuleBookRes>().0.clone();
            let state = &mut self.world.resource_mut::<Scripts>().into_inner().state;
            let mut balanced = come_alive(state, library, &placed_of(&added), &book, true);
            balanced.extend(come_alive(state, library, &placed_of(&kept), &book, false));
            self.balance(balanced);
            let hurt: Vec<(SimId, i32)> = report
                .resumed
                .iter()
                .filter_map(|(id, hp)| Some((*id, (*hp)?)))
                .collect();
            for (id, mut fighting) in self
                .world
                .query::<(&Id, &mut Fighting)>()
                .iter_mut(&mut self.world)
            {
                if let Some(&(_, hp)) = hurt.iter().find(|(of, _)| *of == id.0) {
                    fighting.0.hp = hp;
                }
            }
        }
        self.world
            .resource_mut::<super::Module>()
            .arrival
            .reconciled = Some(report);
    }

    /// The facts of the objects `ids` names, with each one's number and
    /// id, in their numbers' order.
    fn facts_of(
        &mut self,
        ids: &[SimId],
    ) -> Vec<(u32, u32, std::sync::Arc<crate::module::ObjectData>)> {
        let mut found: Vec<_> = self
            .world
            .query::<(&Id, &Object)>()
            .iter(&self.world)
            .filter(|(id, _)| ids.contains(&id.0))
            .filter_map(|(id, object)| Some((object.index, id.0.0, object.facts.clone()?)))
            .collect();
        found.sort_by_key(|(number, _, _)| *number);
        found
    }

    /// The saved continuations dropped as this world loaded or entered its
    /// module, one `save-migrate` line each (`reconcile::drop_stale_code`).
    pub fn dropped_code(&self) -> &[String] {
        &self.world.resource::<super::Module>().arrival.dropped_code
    }

    pub(crate) fn dropped_code_with(&mut self, lines: Vec<String>) {
        self.world
            .resource_mut::<super::Module>()
            .arrival
            .dropped_code = lines;
    }

    /// Where the party stood as it entered its module, its arrival being
    /// over no floor, in a line (`install::assemble`); none for an arrival
    /// on its floor.
    pub fn arrival_fallback(&self) -> Option<&str> {
        self.world
            .resource::<super::Module>()
            .arrival
            .fallback
            .as_deref()
    }

    pub(crate) fn arrival_fallback_with(&mut self, line: Option<String>) {
        self.world.resource_mut::<super::Module>().arrival.fallback = line;
    }
}

/// Each object of `found` (`SimWorld::facts_of`) as its id and facts.
fn placed_of(
    found: &[(u32, u32, std::sync::Arc<crate::module::ObjectData>)],
) -> Vec<(u32, &crate::module::ObjectData)> {
    found
        .iter()
        .map(|(_, id, facts)| (*id, facts.as_ref()))
        .collect()
}

/// The first scripts of `id`, which was just made: its spawn script, and for
/// a creature its first heartbeat right behind it. In both games a creature
/// runs the two together, before any event that waits for it. Its next
/// heartbeats come in their own time (`heartbeats`).
fn first_scripts(state: &mut State, id: ObjectId, facts: &crate::module::ObjectData) {
    let creature = facts.kind == crate::module::ObjectKind::Creature;
    let hooks = [Hook::Spawn, Hook::Heartbeat];
    for hook in &hooks[..if creature { 2 } else { 1 }] {
        if let Some(script) = hook.of(facts) {
            state.pending.push_back(Pending::new(script, id));
        }
    }
}

/// Placements come alive (each its entity's id and facts): every one's
/// starting items (I19), then, with `spawns`, the creatures' first scripts
/// (`first_scripts`). What it gives back is each creature KOTOR II's enemy scaling
/// grows, with its sheet so scaled (`combat::balance`), for the caller to
/// put on it before those scripts run (`SimWorld::balance`).
fn come_alive(
    state: &mut State,
    library: &crate::script::Library,
    placed: &[(u32, &crate::module::ObjectData)],
    book: &rules::RuleBook,
    spawns: bool,
) -> Vec<(u32, Sheet, u8)> {
    for (id, facts) in placed {
        let creature = facts.kind == crate::module::ObjectKind::Creature;
        state.stock(library, *id, &facts.inventory, creature);
    }
    for (id, facts) in placed.iter().filter(|_| spawns) {
        first_scripts(state, ObjectId(*id), facts);
    }
    let pc_level = state.pc_level();
    let stored_pc_level = pc_level.clamp(0, i32::from(u8::MAX)) as u8;
    placed
        .iter()
        .filter_map(|(id, facts)| {
            let set = library.experience().balance(facts.multiplier_set)?;
            Some((
                *id,
                set.scaled_with_rules(facts.sheet?, pc_level, book),
                stored_pc_level,
            ))
        })
        .collect()
}

/// The feedback the step floated over objects (`Progress::feedback`), from
/// `now`.
fn float(
    progress: &mut std::sync::Arc<crate::snapshot::Progress>,
    feedback: Vec<(ObjectId, u32)>,
    now: u64,
) {
    if feedback.is_empty() {
        return;
    }
    std::sync::Arc::make_mut(progress)
        .feedback
        .extend(
            feedback
                .into_iter()
                .map(|(over, strref)| crate::snapshot::Feedback {
                    over: over.0,
                    strref,
                    at_ms: now,
                }),
        );
}
