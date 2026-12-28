//! The game's scripts in the sim (I16): what a level's scripts are
//! (`Library`), what they keep between runs (`State`: globals, objects'
//! locals, events waiting, deferred code), and the engine routines they
//! call (`Engine`, over a `View` of the world).
//!
//! Scripts run on the authority only, inside the step (`world::scripts`),
//! never in prediction: what they change reaches clients through
//! snapshots. Their randomness is the authority stream; nothing else they
//! read changes outside the step, so a replay runs them the same way. Their
//! state is not in snapshots; a save carries it (`Save::script`).
//!
//! When scripts run (until I17 brings objects' events and action queues):
//! - a module's install queues its `Mod_OnModLoad` (the module calling),
//!   then for each player `Mod_OnClientEntr` (the module) and the area's
//!   `OnEnter` (the area), the player the entering object;
//! - `DelayCommand` runs its code when due; `AssignCommand` runs its code
//!   for the target with the tick's deferred code, after the running
//!   script (and before the next line of a conversation whose reply
//!   assigned it, `Step::run_assigned`); `ActionDoCommand` queues it;
//!   `ExecuteScript` runs at once, nested.
//!
//! A routine without a binding here is a gap: it returns its type's empty
//! value and is counted (`Report`).

use crate::math::DetFloat as _;
pub mod actions;
pub mod calls;
pub mod dialogue;
#[cfg(feature = "probes")]
pub mod dialogue_probes;
pub mod effects;
mod engine;
pub mod factions;
pub use engine::legacy_local_owner_hash;
mod force;
#[cfg(feature = "probes")]
pub(crate) use force::random_destination;
pub mod hooks;
pub mod influence;
pub mod items;
pub mod journal;
pub mod levelling;
mod locks;

use crate::module::ObjectDataSimExt as _;
mod maths;
/// The string and maths routines' workings, for their probes
/// (`world::routine_probes`).
#[cfg(feature = "probes")]
pub(crate) mod mod_routines {
    pub(crate) use super::engine::{distance, inserted, leading_float};

    /// What maths routine `name` gives for `x` (and `y`); `None`: no such.
    pub(crate) fn maths(name: &str, x: f32, y: f32) -> Option<f32> {
        super::maths::Maths::named(name).map(|maths| maths.of(x, y))
    }
}
#[cfg(feature = "probes")]
pub mod flee_probes;
mod minigame;
pub mod mods;
#[cfg(feature = "probes")]
pub(crate) use minigame::answered_drift;
mod pazaak;
pub mod quotes;
pub(crate) use minigame::commit as commit_race;
#[cfg(feature = "probes")]
pub(crate) use pazaak::deal as deal_pazaak;
pub(crate) use pazaak::{WatchRule, Watcher};
pub mod party;
pub mod party_choice;
pub mod presentation;
mod rare;
mod rows;
mod shapes;
#[cfg(feature = "probes")]
pub use shapes::probes as shape_probes;
mod sites;
mod state;
mod stores;
mod trace_log;
mod traps;
pub mod unbound;
pub mod vehicles;
pub mod workbench;
pub mod xp;

pub use actions::DOOR_REACH;
#[cfg(feature = "probes")]
pub(crate) use engine::MOVE_TO_LOCATION_RANGE;
#[cfg(feature = "probes")]
pub(crate) use engine::chooser_casts;
pub(crate) use engine::immune_effect;
pub use engine::{CONVERSATION_RANGE, bound};
pub use engine::{last, local, local_owner};
pub use hooks::{Holder, Hook};
pub use presentation::ENGINE_SCRIPTS;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fmt_odyssey::dlg::Dlg;
use fmt_odyssey::ncs::Ncs;
use fmt_odyssey::tlk::Tlk;
use script_ncs::catalog::Catalog;
use script_ncs::vm::{self, Deferred, ObjectId, Program, Routines};
use sim_core::SimId;

pub use state::{
    CampaignScriptState, CellScriptState, Delayed, DoorMine, Galaxy, Hints, Left, Pending,
    Perceived, SkillUse, State, StealthXp, TrapState, UseKind, Watch, Watched, global, set_global,
};

/// `GetNearestCreature`'s criteria (`CREATURE_TYPE_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Criterion {
    Race,
    PlayerChar,
    Class,
    Reputation,
    Alive,
    HasEffect,
    LacksEffect,
    Perception,
}

const CRITERIA: [(&str, Criterion); 8] = [
    ("CREATURE_TYPE_RACIAL_TYPE", Criterion::Race),
    ("CREATURE_TYPE_PLAYER_CHAR", Criterion::PlayerChar),
    ("CREATURE_TYPE_CLASS", Criterion::Class),
    ("CREATURE_TYPE_REPUTATION", Criterion::Reputation),
    ("CREATURE_TYPE_IS_ALIVE", Criterion::Alive),
    ("CREATURE_TYPE_HAS_SPELL_EFFECT", Criterion::HasEffect),
    (
        "CREATURE_TYPE_DOES_NOT_HAVE_SPELL_EFFECT",
        Criterion::LacksEffect,
    ),
    ("CREATURE_TYPE_PERCEPTION", Criterion::Perception),
];

/// The perception criterion's values: whether the target must see and
/// hear the creature (`None`: either).
const PERCEPTIONS: [(&str, Option<bool>, Option<bool>); 8] = [
    ("PERCEPTION_SEEN_AND_HEARD", Some(true), Some(true)),
    (
        "PERCEPTION_NOT_SEEN_AND_NOT_HEARD",
        Some(false),
        Some(false),
    ),
    ("PERCEPTION_HEARD_AND_NOT_SEEN", Some(false), Some(true)),
    ("PERCEPTION_SEEN_AND_NOT_HEARD", Some(true), Some(false)),
    ("PERCEPTION_NOT_HEARD", None, Some(false)),
    ("PERCEPTION_HEARD", None, Some(true)),
    ("PERCEPTION_NOT_SEEN", Some(false), None),
    ("PERCEPTION_SEEN", Some(true), None),
];

/// How a notice event's object was perceived (`Pending::perception`).
pub mod perception {
    pub const SEEN: u8 = 1;
    pub const VANISHED: u8 = 2;
    pub const HEARD: u8 = 3;
    pub const INAUDIBLE: u8 = 4;
}

use crate::module::{ModuleData, ObjectData, ObjectKind};
use crate::rng::SimRng;
use actions::{ACTIONS_PER_STEP, Action, Goal, Intent, ROUND_MS, Target, Use};
use engine::{Bound, Engine};

/// A resref, tag, quest tag, module or global name as the script layer
/// keys it: lowercase, as the games' data is one whatever its case (the
/// resource system's names, `GetObjectByTag`, `Lev_Escape` and
/// `lev_escape`). Names are keyed by this once, where they come in.
pub fn key(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// `digest` with the templates of one `kind` a library gains folded in;
/// unchanged when there are none.
fn templates_digest(
    digest: [u8; 32],
    kind: &str,
    templates: &BTreeMap<String, Arc<ObjectData>>,
) -> [u8; 32] {
    if templates.is_empty() {
        return digest;
    }
    let mut out = crate::wire::Writer::default();
    out.bytes(&digest);
    out.string(kind);
    out.u32(templates.len() as u32);
    for (name, facts) in templates {
        out.string(name);
        facts.digest_into(&mut out);
    }
    *blake3::hash(&out.0).as_bytes()
}

/// The characters a resref holds.
const RESREF_LEN: usize = 16;

/// A resource a script names (a template, a script, a conversation), keyed
/// as `key` does and cut to the 16 characters a resref holds: both games
/// keep a longer name's first 16, as their archives do. A mod's
/// `CreateObject("jfts_trask_remains")` makes the template its installer
/// put in the module as `jfts_trask_remai`.
pub fn resref(name: &str) -> String {
    key(name).chars().take(RESREF_LEN).collect()
}

/// Why the party selection screen `player` opened in play may not change
/// the party (`notice::Refusal`), none when it may. Both executables
/// refuse first in an unescapable area. KOTOR 2's then refuses while one of
/// the party is unconscious, then in combat. KOTOR 1's map page, whose
/// Party Selection button opens the screen, refuses while a party member
/// stands far from the leader (`party_apart`), then while a hostile
/// creature sees one of the party (`foe_sees`). In co-op only the first seat's player changes the party
/// this way, as the story is the host's; the others' screens only show
/// it.
pub(crate) fn party_refusal(
    view: &View,
    state: &State,
    player: ObjectId,
) -> Option<crate::notice::Refusal> {
    use crate::combat::passive::Game;
    use crate::notice::Refusal;
    let downed = |id: ObjectId| {
        view.thing(id).is_some_and(|thing| {
            thing.hp.is_some_and(|(hp, _)| hp <= 0) || thing.character.is_some_and(|c| c.downed)
        })
    };
    let party: Vec<ObjectId> = std::iter::once(player)
        .chain(state.party.creatures().map(ObjectId))
        .collect();
    let tsl = Game::named(&view.module.game) == Game::Tsl;
    if view.party.first() != Some(&player) {
        Some(Refusal::LookOnly)
    } else if state.unescapable.contains(&key(&view.module.name)) {
        Some(Refusal::Unescapable)
    } else if tsl && party.iter().copied().any(downed) {
        Some(Refusal::Unconscious)
    } else if tsl && view.in_combat {
        Some(Refusal::Combat)
    } else if !tsl && party_apart(view, &party) {
        Some(Refusal::Apart)
    } else if !tsl && foe_sees(view, state, &party) {
        Some(Refusal::Foes)
    } else {
        None
    }
}

/// Whether a member of `party` stands farther from the leader (the first
/// seat's body) than `rules::party::return_to_ship::TOGETHER_M`, as KOTOR
/// 1's map page measures it: the straight distance, height too.
fn party_apart(view: &View, party: &[ObjectId]) -> bool {
    use rules::party::return_to_ship::TOGETHER_M;
    let leader = (view.seats.iter())
        .find(|(seat, _)| *seat == 0)
        .map_or(party[0], |(_, body)| *body);
    let Some(from) = view.thing(leader).map(|thing| thing.position) else {
        return false;
    };
    party.iter().filter_map(|id| view.thing(*id)).any(|thing| {
        let d: f32 = (0..3)
            .map(|axis| {
                let delta = thing.position[axis] - from[axis];
                delta * delta
            })
            .sum();
        d > TOGETHER_M * TOGETHER_M
    })
}

/// Whether a living creature that a member of `party` takes for an enemy
/// sees that member now (`State::perceived`), as KOTOR 1's map page asks
/// before it lets the party change: "That cannot be done while there are
/// enemies nearby." The dead are left out, as they perceive no more.
fn foe_sees(view: &View, state: &State, party: &[ObjectId]) -> bool {
    let repute = view.module.repute.with(&state.reputation);
    let faction = |id: ObjectId| {
        view.thing(id)
            .and_then(|thing| thing.character)
            .map(|c| c.faction)
    };
    state.perceived.iter().any(|(observer, perceived)| {
        let observer = ObjectId(*observer);
        let living = view
            .thing(observer)
            .is_some_and(|thing| thing.hp.is_none_or(|(hp, _)| hp > 0));
        living
            && !party.contains(&observer)
            && perceived
                .seen
                .iter()
                .map(|seen| ObjectId(*seen))
                .any(|seen| {
                    party.contains(&seen)
                        && faction(seen)
                            .zip(faction(observer))
                            .is_some_and(|(member, foe)| {
                                let side = |id: ObjectId, faction, party| crate::module::Side {
                                    id: id.0,
                                    faction,
                                    party,
                                };
                                let is_enemy = repute.hostile(member, foe);
                                let (own, other) =
                                    (side(seen, member, true), side(observer, foe, false));
                                repute.are_enemies(own, other, is_enemy)
                            })
                })
    })
}

/// An object answering to a tag (`tagged`): its id, kind (`None` for a
/// player, or an item lying on the floor) and where it stands (metres).
pub(super) struct Tagged {
    pub id: ObjectId,
    pub kind: Option<ObjectKind>,
    pub at: [f32; 3],
}

/// Every object tagged `tag` (any case, `key`): the world's, then those
/// made this step, as KOTOR's `CreateObject` makes one at once (Ahto's
/// module load makes the arbiter its area's enter script then sends to the
/// party; a DLG's speaker made by the node before); none deleted this step
/// (`Out::deleted`). A KOTOR 1 door answers to the tag in its GIT entry as
/// well as to its template's (`module::ObjectData::placed_tag`).
pub(super) fn tagged<'a>(
    view: &'a View,
    out: &'a Out,
    tag: &str,
) -> impl Iterator<Item = Tagged> + 'a {
    let made = &out.made;
    let tag = key(tag);
    let placed = view.things.iter().map(|thing| {
        let tagged = Tagged {
            id: thing.id,
            kind: thing.kind,
            at: thing.position,
        };
        let placed_tag = (thing.kind == Some(ObjectKind::Door))
            .then_some(thing.facts.as_ref())
            .flatten()
            .map_or("", |facts| facts.placed_tag.as_str());
        ((thing.tag(), placed_tag), tagged)
    });
    let made = made.iter().map(|made| {
        let tagged = Tagged {
            id: made.id,
            kind: Some(made.facts.kind),
            at: made.at,
        };
        ((made.facts.tag.as_str(), ""), tagged)
    });
    placed
        .chain(made)
        .filter(move |((of, placed), _)| *of == tag || (!placed.is_empty() && *placed == tag))
        .map(|(_, tagged)| tagged)
        .filter(|tagged| !out.deleted.contains(&tagged.id) && !out.destroyed.contains(&tagged.id))
}

/// The `nth` (from 1) nearest of `found` (distance, object), ties by id;
/// `INVALID` for none.
pub(super) fn nth_nearest(found: Vec<(f32, ObjectId)>, nth: i32) -> ObjectId {
    usize::try_from(nth - 1)
        .ok()
        .and_then(|at| nearest_first(found).nth(at))
        .unwrap_or(ObjectId::INVALID)
}

/// `found` (distance, object) nearest first, ties by id.
pub(super) fn nearest_first(mut found: Vec<(f32, ObjectId)>) -> impl Iterator<Item = ObjectId> {
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, id)| id)
}

/// A whole HP or FP in the fighters' points (`combat::Fighter` keeps
/// hundredths, C3).
pub(crate) const HUNDREDTHS: i32 = 100;

/// Twice a weapon's average damage, to stay in whole numbers: its dice,
/// its bonus dice and its flat bonus.
pub(super) fn twice_average(weapon: &crate::combat::Weapon) -> i32 {
    let dice = |count: u8, sides: u8| i32::from(count) * (i32::from(sides) + 1);
    dice(weapon.dice, weapon.die)
        + dice(weapon.bonus_dice, weapon.bonus_die)
        + 2 * i32::from(weapon.damage_bonus)
}

/// The module and its area as scripts see them (`GetModule`, `GetArea`).
pub const MODULE: ObjectId = ObjectId(0x7e00_0001);
pub const AREA: ObjectId = ObjectId(0x7e00_0002);

/// An `appearance.2da` row whose `footsteptype` is blank
/// (`Library::with_footsteps`).
pub const NO_FOOTSTEPS: u8 = u8::MAX;

/// The script the galaxy map's travel runs, for the traveller: both games'
/// exes name the same one (K1's `KOTOR_Exe`, TSL's `KOTOR2sub`), and both
/// installs ship it.
pub const TRAVEL_SCRIPT: &str = "k_sup_galaxymap";
/// How deep `ExecuteScript` nests.
const MOST_NESTED: u8 = 8;
/// The most scripts and deferred blocks one step runs; the rest wait.
const RUNS_PER_STEP: usize = 256;
/// The most first scripts that a step runs in a cell in which no player has a
/// body, when the universe can have several cells. A first script is the spawn
/// script of a creature or the load script of the module. In a new cell they all
/// wait at once, and in one step they took several milliseconds too long for the
/// players in the other cells.
pub const FIRST_SCRIPTS_PER_STEP: usize = 8;

/// Whether a cell runs its first scripts over several steps
/// (`FIRST_SCRIPTS_PER_STEP`).
pub(crate) fn spreads_first_scripts(
    universe: Option<&sim_world::UniversePartyView>,
    has_a_player: bool,
) -> bool {
    !has_a_player && universe.is_some_and(|view| view.several_cells)
}

/// Trace lines a report keeps: its first, and its last (a blocker's
/// lines are the last; heartbeats fill thousands a minute).
const TRACE_LINES: usize = 4000;
const TRACE_TAIL: usize = 100_000;

/// A Force power's or feat's talent facts (`spells.2da`, `feat.2da`): its
/// category code (the AI's codes are masks of it, `GetCreatureTalent…`),
/// its challenge rating (`maxcr`), whether a spell is used on a foe
/// (`hostilesetting`: a grenade, a droid's weapon) and how far it reaches
/// (`range`'s `ranges.2da` `primaryrange`, decimetres).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Talent {
    pub category: u16,
    pub maxcr: u8,
    pub hostile: bool,
    /// An item's spell used on the item's own user, from the list of items
    /// its player may use (`itemtargeting` 1: the shields, the disguises,
    /// Manaan's sonic emitter), whether or not it is hostile. The emitter's
    /// spell is hostile, and its script kills the sharks round its user.
    pub on_user: bool,
    pub reach_dm: u16,
    /// A power's conjure and cast time (`spells.2da` `conjtime` +
    /// `casttime`, ms): how long a script's cast takes (`Action::Cast`).
    pub cast_ms: u16,
    /// How much of `cast_ms` is its conjuring (`conjtime`).
    pub conjure_ms: u16,
    /// The clip played once for `conjure_ms` and the one looped for the rest
    /// (`creature::cast_rows`; 0 for none).
    pub cast_clips: [u16; 2],
    /// The menu of Force powers that offers a power to its player
    /// (`spells.2da` `forcehostile`, `forcefriendly`).
    pub menu: Menu,
    /// The row has a name (`name` not blank or 0) and an icon
    /// (`iconresref`), as every power a screen shows has.
    pub shown: bool,
    /// `spells.2da` `innate` level (used for item-cast `ResistForce` caster
    /// level: `2 * innate - 1`).
    pub innate: u8,
}

impl Talent {
    /// How far a spell reaches (metres): its `spells.2da` range, and a metre
    /// more for the bodies' size [verify in K1's exe].
    pub fn reach_m(&self) -> f32 {
        f32::from(self.reach_dm) / 10.0 + 1.0
    }
}

/// Which of KOTOR's Force power menus offers a power. Both games' action
/// menus list a power the character knows on its foe's menu when the row
/// has a `forcehostile` group, and on the character's own menu when it
/// has a `forcefriendly` group. A row with neither, such as a passive
/// power or a script's own row, is never offered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Menu {
    #[default]
    None,
    Hostile,
    Friendly,
}

/// A `forceshields.2da` row (`EffectForceShield`: the energy shields' own
/// numbers): the damage types it takes (`damageflags`, `DAMAGE_TYPE_*`
/// bits), how much of them in all (`amount`; 0 for no end), the types that
/// spend it faster (`vulnerflags`), the most it takes of one hit
/// (`resistance`), and how it looks: the visual (`visualeffects.2da` row)
/// on a body of each appearance listed (`appearance_NN`,
/// `visualeffect_NN`), else `visualeffectdef` (`u16::MAX` for none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShieldRow {
    pub types: u16,
    pub points: u16,
    pub vulnerable: u16,
    pub resist: u16,
    pub looks: [(u16, u16); 4],
    pub visual: u16,
}

impl Default for ShieldRow {
    fn default() -> ShieldRow {
        ShieldRow {
            types: 0,
            points: 0,
            vulnerable: 0,
            resist: 0,
            looks: [(u16::MAX, u16::MAX); 4],
            visual: u16::MAX,
        }
    }
}

impl ShieldRow {
    /// Its visual on a body of `appearance.2da` row `appearance`: the
    /// executable's pick, the first listed appearance it matches, else the
    /// row's default.
    pub fn visual_on(&self, appearance: Option<u16>) -> Option<u16> {
        let listed = appearance.and_then(|appearance| {
            self.looks
                .iter()
                .find(|(of, _)| *of == appearance)
                .map(|(_, visual)| *visual)
        });
        Some(listed.unwrap_or(self.visual)).filter(|row| *row != u16::MAX)
    }
}

/// Every power's and feat's talent facts, by row, each power's impact
/// script (`spells.2da` `impactscript`, lowercase; empty for none), each
/// skill's key ability (`skills.2da` `keyability`, a
/// `combat::sheet::Ability`; K1's Security is Wisdom's, TSL's
/// Intelligence's), the shields by `forceshields.2da` row and the poisons'
/// courses by `poison.2da` row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Talents {
    pub spells: Vec<Talent>,
    pub feats: Vec<Talent>,
    pub impacts: Vec<String>,
    pub skill_abilities: Vec<u8>,
    pub shields: Vec<ShieldRow>,
    pub poisons: Vec<crate::combat::items::Course>,
}

/// The clip a camera model plays for a node's `CameraAnimation` (and a
/// stunt model for a line with no `AnimList` entry for it): from 1200
/// (`cut001w`) the one the number names (`fmt_odyssey::dlg::camera_cut_clip`).
pub fn camera_clip_name(animation: u16) -> Option<String> {
    let named = (animation >= FIRST_CUT_CLIP).then(|| fmt_odyssey::dlg::camera_cut_clip(animation));
    named.flatten().map(|(name, _)| name)
}

/// The clip a node's `CameraAnimation` has its conversation's camera model
/// play, and whether it carries on the one already playing: 1200 on start
/// `cut001w` and up (`camera_clip_name`); 1000 on carry on the clip the
/// number a run above names, from where it is (TSL: Kreia's lines on
/// arriving at Korriban, `kreia_kr`'s 1000s after the pan's 1200;
/// `miratch`'s 1001 after 1201) [verify in the exe]. reone names a 1000
/// `cut-199w`, a clip no model has, so its camera plays on as well.
pub fn camera_cue(animation: u16) -> Option<(String, bool)> {
    let carried = animation.checked_sub(fmt_odyssey::dlg::FIRST_CUT)? < CUT_RUN;
    let started = if carried {
        animation + CUT_RUN
    } else {
        animation
    };
    Some((camera_clip_name(started)?, carried))
}

/// How far a camera's started clips are numbered from those it carries on
/// (`camera_cue`); the first `CameraAnimation` value naming a clip
/// (`camera_clip_name`), and the first `AnimList` value naming a
/// `dialoganimations.2da` row (`Library::dialog_animation`).
const CUT_RUN: u16 = fmt_odyssey::dlg::CUT_RUN;
const FIRST_CUT_CLIP: u16 = fmt_odyssey::dlg::FIRST_CUT + CUT_RUN;
const FIRST_DIALOG_ANIMATION: u16 = 10000;
/// Where TSL's scripts number `animations.2da`'s rows from
/// (`Library::script_animation`).
const SCRIPT_ROWS: i32 = 10_000;

/// The walk and run rates (m/s) of two `creaturespeed.2da` rows, by their
/// `2DAName`: `PLAYER`, a player's body's, and `DEFAULT`, row 7's
/// (`walk::rates`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MoveRates {
    pub player: Option<(f32, f32)>,
    pub default: Option<(f32, f32)>,
}

/// TSL's natural healing (`regeneration.2da`, `CSWSCreature`'s regeneration
/// in its executable): how many seconds a hit point takes, and the rate's
/// parts (out of combat and in it; per Constitution modifier point; per
/// rank in Treat Injury, Repair for a droid); and its Force points' (`fp`).
/// K1's table has no such rows (`HealthRegeneration`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Regeneration {
    pub time_per_hp: f32,
    pub out_of_combat: f32,
    pub in_combat: f32,
    pub con_bonus: f32,
    pub skill_bonus: f32,
    pub fp: FpRegeneration,
}

/// K1's natural healing (its `regeneration.2da`, rows `InCombat` and
/// `OutOfCombat`, column `healthregen`; the creature's update in its
/// executable): a living party member heals that percent of its most hit
/// points a second, at least 0.0001 a second, given in whole points. K1
/// ships 0 for both, so 1 point every 10,000 s. (Its `forceregen` column,
/// 1 % a second out of combat, is not read: C13 keeps JA's refill.)
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HealthRegeneration {
    pub in_combat: f32,
    pub out_of_combat: f32,
}

impl HealthRegeneration {
    /// The fewest hit points a second it heals (K1's executable's floor).
    pub const LEAST: f32 = rules::world::healing::LEAST_HP_PER_S;

    /// The milliseconds between whole points for a creature of `max_hp`,
    /// fighting or not, knowing Regenerate Vitality Points (`feat`) or not.
    /// The feat adds what it adds in KOTOR 2 on top, in combat and out of
    /// it: `force.tsl_regeneration.healing_feat_rate` hit points every
    /// `force.k1_regeneration.healing_time_s`.
    pub fn every_ms(&self, max_hp: u16, fighting: bool, feat: bool) -> u64 {
        self.every_ms_with_rules(max_hp, fighting, feat, &rules::DEFAULTS)
    }

    /// [`Self::every_ms`] reading a live [`rules::RuleBook`].
    pub fn every_ms_with_rules(
        &self,
        max_hp: u16,
        fighting: bool,
        feat: bool,
        book: &rules::RuleBook,
    ) -> u64 {
        let percent = if fighting {
            self.in_combat
        } else {
            self.out_of_combat
        };
        let mut rate = percent / 100.0 * f32::from(max_hp);
        if feat {
            rate += book.force.tsl_regeneration.healing_feat_rate
                / book.force.k1_regeneration.healing_time_s;
        }
        ((1000.0 / rate.fmax(book.world.healing.least_hp_per_s)) as u64).max(1)
    }
}

/// K1's Force point regeneration (`regeneration.2da`, rows `InCombat` and
/// `OutOfCombat`, column `forceregen`): each second a party member regains
/// `forceregen * scale * (max_fp + bonus_fp)`, floored at `floor_per_s`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct K1ForceRegeneration {
    pub in_combat: f32,
    pub out_of_combat: f32,
}

impl K1ForceRegeneration {
    /// K1's shipped `regeneration.2da` `forceregen` rates (`0.0` in combat,
    /// `1.0` out of combat).
    pub const K1_SHIPPED: K1ForceRegeneration = K1ForceRegeneration {
        in_combat: 0.0,
        out_of_combat: 1.0,
    };
}

/// TSL's Force point regeneration (`regeneration.2da`'s `fpregentime`,
/// `outofcombatfpbase`, `incombatfpbase`, `wismodbonus`;
/// `CSWSCreature::HandleFPRegeneration`): the seconds a whole pool takes at
/// a rate of 1, and the rate's parts. A time of 0: none (`world::powers`
/// keeps JA's refill, C13).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FpRegeneration {
    pub time: f32,
    pub out_of_combat: f32,
    pub in_combat: f32,
    pub wis_bonus: f32,
}

/// What the presentation routines read of the 2DAs (`script::presentation`):
/// whether each `tutorial.2da` row has words for its window (`Message_PC0`
/// set: KOTOR shows no window for the rest); `feedbacktext.2da`'s strrefs;
/// each `appearance.2da` row's `normalhead` (a `heads.2da` row; -1 blank),
/// the head `DuplicateHeadAppearance` gives; and each row's TSL
/// `equipslotslocked`, the slots a body of it may not have filled or
/// emptied by its player (`inventory::slots::locked`; K1's table has no
/// such column: none locked).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Presentation {
    pub tutorials: Vec<bool>,
    pub feedback: Vec<u32>,
    pub heads: Vec<i16>,
    pub locked: Vec<u32>,
}

/// The `appearance.2da` row of a body: the one a script changed it to
/// (`look`, `ChangeObjectAppearance`), else its creature template's
/// (`facts`), a player's persona's.
pub fn body_row(
    look: crate::combat::Look,
    facts: Option<&crate::module::ObjectData>,
    persona: Option<&crate::persona::Persona>,
) -> Option<u16> {
    look.appearance
        .or(facts
            .and_then(|facts| facts.body)
            .map(|body| body.appearance))
        .or(persona.map(|persona| persona.appearance))
}

/// Whether `row` (an `appearance.2da` row) has both weapon hands locked in
/// `equipslotslocked` and thus cannot equip weapons, throw grenades, or use
/// hand-operated consumables.
pub fn row_hands_locked(library: Option<&Library>, row: Option<u16>) -> bool {
    library.zip(row).is_some_and(|(library, row)| {
        crate::inventory::slots::hands_locked(library.locked_slots(row))
    })
}

/// Whether a creature's body (`look`, `facts`, `persona`) has both weapon
/// hands locked in `appearance.2da` (`equipslotslocked`).
pub fn body_hands_locked(
    library: Option<&Library>,
    look: crate::combat::Look,
    facts: Option<&crate::module::ObjectData>,
    persona: Option<&crate::persona::Persona>,
) -> bool {
    row_hands_locked(library, body_row(look, facts, persona))
}

/// The key of `weapondischarge.2da`'s rows every body shares
/// (`Library::discharge`), beside those of one `appearance.2da` row.
pub const ANY_BODY: u16 = u16::MAX;

/// The alien speech `node` of `dlg` plays in TSL, its sound's name before
/// the variant's number: in `sounds` (by `alienvo.2da` row, then
/// `emotion.2da` row, `Library::with_alien_voices`), its race's
/// (`Dlg::alien_race`) for its `Emotion`, where the race says something
/// for it.
pub fn alien_sound<'a>(
    sounds: &'a [Vec<String>],
    dlg: &Dlg,
    node: &fmt_odyssey::dlg::Node,
) -> Option<&'a str> {
    let row = sounds.get(dlg.alien_race(node)? as usize)?;
    let sound = row.get(usize::try_from(node.emotion).ok()?)?;
    (!sound.is_empty()).then_some(sound.as_str())
}

/// A level's compiled scripts and the routines they are compiled against.
#[derive(Clone)]
pub struct Library {
    routines: Routines,
    programs: BTreeMap<String, Program>,
    /// BLAKE3 of each program's compiled bytes, by script name: what a
    /// saved continuation of it is checked against (`script_digest`).
    digests: BTreeMap<String, [u8; 32]>,
    bound: Vec<Option<Bound>>,
    /// `OBJECT_TYPE_*` by kind, from the catalog.
    object_types: BTreeMap<ObjectKind, i32>,
    /// `CREATURE_TYPE_*` and `PERCEPTION_*` by value, from the catalog.
    criteria: BTreeMap<i32, Criterion>,
    perceptions: BTreeMap<i32, (Option<bool>, Option<bool>)>,
    regards: [Option<i32>; 3],
    talents: Talents,
    /// The level's conversations, by lowercase resref.
    dialogues: BTreeMap<String, Dlg>,
    /// How long each voiced line of them plays (ms), by sound resref.
    voices: BTreeMap<String, u32>,
    /// TSL's alien speech (`alienvo.2da` by `emotion.2da`): the lowercase
    /// sound each race says for each emotion, numbered 1 to 3 after it
    /// (`entry_voice`); empty for none.
    alien_voices: Vec<Vec<String>>,
    /// How long the clips of their camera models play (ms), by lowercase
    /// model and clip name.
    camera_clips: BTreeMap<(String, String), u32>,
    /// How long the clip an `ANIMATION_…` constant names plays on a body
    /// (ms), by its `appearance.2da` row and the constant: the clips of the
    /// module's creature models (`clip_ms`).
    clips: BTreeMap<(u16, u16), u32>,
    /// When the bolts of each gun's attack clip leave the gun
    /// (`weapondischarge.2da`), by the `appearance.2da` row whose own row it
    /// is (`ANY_BODY` for the rows every body shares) and the attack's
    /// animation (`discharge`).
    discharges: BTreeMap<(u16, u16), effects::Discharge>,
    /// What a round between creatures swings and answers with
    /// (`combat::rounds`).
    rounds: crate::combat::rounds::Table,
    /// The `ANIMATION_…` constant of each `dialoganimations.2da` row an
    /// `AnimList` names (as row + 10000), where it has one.
    dialog_animations: Vec<Option<u16>>,
    /// TSL's `animations.2da` rows as animations (`with_animation_rows`).
    animation_rows: Vec<u16>,
    /// The animations of `animations.2da` by their names in lower case letters, numbered as
    /// `animation_rows` are (`with_animation_names`).
    animation_names: BTreeMap<String, u16>,
    /// Each `appearance.2da` row's `head_arc_h` (degrees): a player's body
    /// reads its head arc here by its persona's appearance (a creature's
    /// rides its template, `module::Body`).
    head_arcs: Vec<f32>,
    /// `creaturespeed.2da`'s walk and run rates (m/s) of its `PLAYER` row
    /// (a player's body, which has no template) and its `DEFAULT` row (a
    /// creature whose own row reads as nothing), where it has them.
    move_rates: MoveRates,
    /// Each `appearance.2da` row's `driveanimwalk` (m/s): the walk of a
    /// body its player drives (`drive_walk`).
    drive_walks: Vec<f32>,
    /// Each `appearance.2da` row's `footsteptype`, a row of
    /// `footstepsounds.2da` (`NO_FOOTSTEPS` where blank). A body that rolls
    /// or floats has no legs to jump with (`legless`).
    footsteps: Vec<u8>,
    /// Each `appearance.2da` row whose droid body stays on the ground even
    /// without rolling or floating footsteps (protocol droids such as B-4D4
    /// and Bao-Dur's Remote; `legless`).
    grounded: Vec<bool>,
    /// Each `appearance.2da` row's walk and run rates (m/s): the
    /// `creaturespeed.2da` row its `moverate` names, none where it names
    /// none. A disguise moves its wearer at its body's (`appearance_rates`).
    appearance_rates: Vec<Option<(f32, f32)>>,
    regeneration: Option<Regeneration>,
    health_regeneration: Option<HealthRegeneration>,
    k1_force_regeneration: Option<K1ForceRegeneration>,
    /// TSL's `influence.2da`: each companion tag's base influence
    /// (`script::influence`); none in K1.
    influence: Vec<(String, u8)>,
    /// The tables the presentation routines read (`Presentation`).
    presentation: Presentation,
    /// The rows-by-label maps of the level's tables (`rules::rows`): how a
    /// script's install rows of `spells.2da` and `feat.2da` become
    /// canonical numbers (`rows`).
    rows: rules::rows::RowMaps,
    /// The scripts that speak canonical numbers: KOTOR 2's impact scripts
    /// lent to a KOTOR 1 install, by lowercase name. Every other script
    /// speaks install numbers.
    canonical_scripts: std::collections::BTreeSet<String>,
    /// Canonical-to-install `effecticon.2da` row remapping for lent KOTOR 2
    /// scripts when a KOTOR 1 mod already occupies row 76+. Empty unless
    /// `effecticon.2da` was shifted.
    lent_icons: BTreeMap<u16, u16>,
    /// The item templates scripts may make (I19), and `OBJECT_TYPE_ITEM`.
    items: Arc<crate::inventory::Catalog>,
    item_type: i32,
    /// The install's talk table (`GetStringByStrRef`).
    talk: Option<Arc<Tlk>>,
    /// The creature templates scripts and the party may make, by lowercase
    /// resref (I19: companions, `CreateObject`).
    creatures: Arc<BTreeMap<String, Arc<ObjectData>>>,
    /// The placeable templates scripts may make (`CreateObject`), by
    /// lowercase resref.
    placeables: Arc<BTreeMap<String, Arc<ObjectData>>>,
    /// The waypoint templates scripts may make (`CreateObject`), by
    /// lowercase resref.
    waypoints: Arc<BTreeMap<String, Arc<ObjectData>>>,
    /// The store templates scripts may make (`CreateObject`), by lowercase
    /// resref.
    stores: Arc<BTreeMap<String, Arc<ObjectData>>>,
    /// The journal's quests (`global.jrl`, I19).
    quests: Arc<journal::Quests>,
    /// The XP tables (`plot.2da`, `xptable.2da`, I19).
    experience: Arc<xp::Experience>,
    /// The classes as levels grow them (I19).
    classes: Arc<crate::levels::Classes>,
    /// TSL's item creation tables (`inventory::workshop`).
    workshop: Arc<crate::inventory::workshop::Workshop>,
    /// The pazaak decks and cards (`crate::pazaak::Decks`).
    pazaak: Arc<crate::pazaak::Decks>,
    /// Compositional base digest covering scripts, dialogues, templates, and tables
    /// (excluding talk-table lines and voice durations so voice tables can be adopted
    /// from the host without rebuilding scripts).
    digest: [u8; 32],
    /// The digest of the talk-table lines it may read (`with_talk`). It is
    /// zeros without a talk table.
    text_digest: [u8; 32],
    /// `spells.2da` and `feat.2da` `(row, lowercase label)` tables captured for
    /// save-game remapping across mod load-order changes (not part of the level digest).
    power_labels: Vec<(u16, String)>,
    feat_labels: Vec<(u16, String)>,
    /// The power shapes that mods give their own `spells.2da` rows
    /// (`with_shapes`).
    shapes: crate::combat::force::Shapes,
    /// The lightsaber styles that mods declare (`with_styles`).
    styles: crate::combat::saber::styles::ModStyles,
    /// Whether one of its scripts calls a routine of `kjk_vehicles`.
    knows_vehicles: bool,
}

/// A script library's digest, and the digests of parts of it. A co-op
/// join compares the game's tables, modules and overrides, which hold the
/// scripts, conversations and templates. It does not compare `dialog.tlk`
/// or the voice files, so a library that differs between two machines that
/// joined differs in `text` or in `voices`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibraryDigests {
    /// `Library::digest`: everything the library holds.
    pub whole: [u8; 32],
    /// Everything the library holds except the talk-table lines: its
    /// scripts, conversations, templates and voiced lines' lengths. Two
    /// libraries that differ only in `dialog.tlk` have the same `code`.
    pub code: [u8; 32],
    /// The talk-table lines the library may read (`Library::with_talk`).
    pub text: [u8; 32],
    /// The length of each voiced line of its conversations
    /// (`Library::with_dialogues`), read from the voice files.
    pub voices: [u8; 32],
}

/// A talk-table line as scripts and conversations read it. A line with no
/// text, an empty line and a line of only spaces all read as no line, and
/// the level's digest holds them as no line. A script gets an empty string
/// for each of them (`GetStringByStrRef`, `GetName`). A conversation times
/// each of them as the shortest line, because it times a line by its text
/// without the spaces round it (`dialogue::said_text`). Aspyr's Windows K1
/// table holds 46 lines of one to five spaces where the Mac table has no
/// text, so the two tables read alike.
fn talk_line(talk: &Tlk, strref: u32) -> Option<&[u8]> {
    talk.text(strref)
        .filter(|text| !text.trim_ascii().is_empty())
}

/// Whether a script calls a routine of `kjk_vehicles`.
fn calls_vehicles(script: &Ncs) -> bool {
    use fmt_odyssey::ncs::Op;
    (script.code.iter()).any(|instruction| match instruction.op {
        Op::Action { routine, .. } => script_ncs::kjk::place(routine).is_some(),
        _ => false,
    })
}

impl Library {
    /// `scripts` by lowercase resref.
    pub fn new(catalog: Catalog, scripts: BTreeMap<String, Ncs>, talents: Talents) -> Library {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"KJKS-library");
        for table in [&talents.spells, &talents.feats] {
            hasher.update(&(table.len() as u32).to_le_bytes());
            for talent in table {
                hasher.update(&talent.category.to_le_bytes());
                hasher.update(&[talent.maxcr]);
                // Only a hostile one adds a byte, so a table without keeps
                // its digest.
                if talent.hostile {
                    hasher.update(b"hostile");
                }
                if talent.on_user {
                    hasher.update(b"on user");
                }
                if talent.reach_dm != 0 {
                    hasher.update(b"reach");
                    hasher.update(&talent.reach_dm.to_le_bytes());
                }
                if talent.cast_ms != 0 {
                    hasher.update(b"cast");
                    hasher.update(&talent.cast_ms.to_le_bytes());
                }
                if talent.cast_clips != [0; 2] {
                    hasher.update(b"clips");
                    hasher.update(&talent.conjure_ms.to_le_bytes());
                    hasher.update(&talent.cast_clips[0].to_le_bytes());
                    hasher.update(&talent.cast_clips[1].to_le_bytes());
                }
                if talent.menu != Menu::None {
                    hasher.update(b"menu");
                    hasher.update(&[talent.menu as u8]);
                }
                if talent.shown {
                    hasher.update(b"shown");
                }
            }
        }
        for impact in &talents.impacts {
            hasher.update(impact.as_bytes());
            hasher.update(&[0]);
        }
        // Only a library with skills names them, so one without keeps its
        // digest.
        if !talents.skill_abilities.is_empty() {
            hasher.update(b"skills");
            hasher.update(&talents.skill_abilities);
        }
        for routine in &catalog.routines {
            hasher.update(routine.to_string().as_bytes());
        }
        // Only scripts that use kjk's own routines name them, so a library
        // of the games' scripts alone keeps its digest.
        let knows_vehicles = scripts.values().any(calls_vehicles);
        if knows_vehicles {
            for routine in &script_ncs::kjk::catalog().routines {
                hasher.update(routine.to_string().as_bytes());
            }
        }
        let mut digests = BTreeMap::new();
        for (name, ncs) in &scripts {
            let bytes = ncs.write();
            hasher.update(name.as_bytes());
            hasher.update(&bytes);
            digests.insert(name.clone(), *blake3::hash(&bytes).as_bytes());
        }
        let bound = catalog
            .routines
            .iter()
            .map(|routine| Bound::named(&routine.name))
            .collect();
        let object_types = [
            (ObjectKind::Creature, "OBJECT_TYPE_CREATURE"),
            (ObjectKind::Door, "OBJECT_TYPE_DOOR"),
            (ObjectKind::Placeable, "OBJECT_TYPE_PLACEABLE"),
            (ObjectKind::Trigger, "OBJECT_TYPE_TRIGGER"),
            (ObjectKind::Waypoint, "OBJECT_TYPE_WAYPOINT"),
            (ObjectKind::Sound, "OBJECT_TYPE_SOUND"),
            (ObjectKind::Encounter, "OBJECT_TYPE_ENCOUNTER"),
            (ObjectKind::Store, "OBJECT_TYPE_STORE"),
        ]
        .into_iter()
        .filter_map(|(kind, name)| Some((kind, int_constant(&catalog, name)?)))
        .collect();
        let criteria = CRITERIA
            .into_iter()
            .filter_map(|(name, criterion)| Some((int_constant(&catalog, name)?, criterion)))
            .collect();
        let perceptions = PERCEPTIONS
            .into_iter()
            .filter_map(|(name, seen, heard)| Some((int_constant(&catalog, name)?, (seen, heard))))
            .collect();
        let item_type = int_constant(&catalog, "OBJECT_TYPE_ITEM").unwrap_or(2);
        let regards = engine::REGARDS.map(|(name, _)| int_constant(&catalog, name));
        Library {
            routines: Routines::new(Arc::new(catalog)),
            programs: scripts
                .into_iter()
                .map(|(name, ncs)| (name, Program::new(ncs)))
                .collect(),
            digests,
            bound,
            object_types,
            criteria,
            perceptions,
            regards,
            talents,
            dialogues: BTreeMap::new(),
            voices: BTreeMap::new(),
            alien_voices: Vec::new(),
            camera_clips: BTreeMap::new(),
            clips: BTreeMap::new(),
            discharges: BTreeMap::new(),
            rounds: crate::combat::rounds::Table::default(),
            dialog_animations: Vec::new(),
            animation_rows: Vec::new(),
            animation_names: BTreeMap::new(),
            head_arcs: Vec::new(),
            move_rates: MoveRates::default(),
            drive_walks: Vec::new(),
            footsteps: Vec::new(),
            grounded: Vec::new(),
            appearance_rates: Vec::new(),
            regeneration: None,
            health_regeneration: None,
            k1_force_regeneration: None,
            influence: Vec::new(),
            presentation: Presentation::default(),
            rows: rules::rows::RowMaps::default(),
            canonical_scripts: std::collections::BTreeSet::new(),
            lent_icons: BTreeMap::new(),
            items: Arc::default(),
            creatures: Arc::default(),
            placeables: Arc::default(),
            waypoints: Arc::default(),
            stores: Arc::default(),
            quests: Arc::default(),
            experience: Arc::default(),
            classes: Arc::default(),
            workshop: Arc::default(),
            pazaak: Arc::default(),
            item_type,
            talk: None,
            digest: *hasher.finalize().as_bytes(),
            text_digest: [0; 32],
            power_labels: Vec::new(),
            feat_labels: Vec::new(),
            shapes: crate::combat::force::Shapes::new(),
            styles: crate::combat::saber::styles::ModStyles::new(),
            knows_vehicles,
        }
    }

    /// Whether one of its scripts calls a routine of `kjk_vehicles`.
    pub fn knows_vehicles(&self) -> bool {
        self.knows_vehicles
    }

    /// The power shapes that mods give their own `spells.2da` rows, in the
    /// digest when there are any. Two co-op peers whose mods shape rows
    /// differently therefore have different level digests.
    pub fn with_shapes(mut self, shapes: crate::combat::force::Shapes) -> Library {
        if shapes.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"shapes");
        for &(row, power, level) in shapes.rows() {
            hasher.update(&row.to_le_bytes());
            hasher.update(crate::combat::force::shape_name(power).as_bytes());
            hasher.update(&[0, level]);
        }
        self.shapes = shapes;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The power shapes that mods give their own `spells.2da` rows
    /// (`with_shapes`).
    pub fn shapes(&self) -> &crate::combat::force::Shapes {
        &self.shapes
    }

    /// The lightsaber styles that mods declare, in the digest when there
    /// are any. Two co-op peers whose mods declare different styles
    /// therefore have different level digests.
    pub fn with_styles(mut self, styles: crate::combat::saber::styles::ModStyles) -> Library {
        if styles.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        crate::combat::saber::styles::digest(&styles, &mut hasher);
        self.styles = styles;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The lightsaber styles that mods declare (`with_styles`).
    pub fn styles(&self) -> &crate::combat::saber::styles::ModStyles {
        &self.styles
    }

    /// Attaches canonical `spells.2da` and `feat.2da` row labels for save
    /// remapping across mod changes (intentionally omitted from `self.digest`).
    pub fn with_row_labels(
        mut self,
        power_labels: Vec<(u16, String)>,
        feat_labels: Vec<(u16, String)>,
    ) -> Library {
        self.power_labels = power_labels;
        self.feat_labels = feat_labels;
        self
    }

    /// `spells.2da` `(row, lowercase label)` pairs for save remapping.
    pub fn power_labels(&self) -> &[(u16, String)] {
        &self.power_labels
    }

    /// `feat.2da` `(row, lowercase label)` pairs for save remapping.
    pub fn feat_labels(&self) -> &[(u16, String)] {
        &self.feat_labels
    }

    /// The conversations (by lowercase resref) and their voiced lines'
    /// lengths (ms by sound resref), in the digest (each conversation as it
    /// runs: what the DLG holds that it does not read changes nothing).
    pub fn with_dialogues(
        mut self,
        dialogues: BTreeMap<String, Dlg>,
        voices: BTreeMap<String, u32>,
    ) -> Library {
        if dialogues.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        for (name, mut dlg) in dialogues {
            dialogue::fixes::apply(&name, &mut dlg);
            let mut out = crate::wire::Writer::default();
            crate::pack::encode_dlg(&dlg, &mut out);
            hasher.update(name.as_bytes());
            hasher.update(&out.0);
            self.dialogues.insert(name, dlg);
        }
        self.voices = voices;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// Maximum single voice duration (10 minutes) accepted when adopting a
    /// host's voice-length table in co-op.
    pub const MAX_ADOPTED_VOICE_MS: u32 = 10 * 60 * 1000;

    /// Deterministic sorted list of every voice resref referenced by this
    /// library's conversations and TSL alien speech variants.
    pub fn referenced_voice_names(&self) -> Vec<String> {
        let mut names = std::collections::BTreeSet::new();
        for dlg in self.dialogues.values() {
            for node in dlg.entries.iter().chain(&dlg.replies) {
                for name in [&node.sound, &node.vo] {
                    if !name.is_empty() {
                        names.insert(name.clone());
                    }
                }
            }
            for node in &dlg.entries {
                if let Some(sound) = alien_sound(&self.alien_voices, dlg, node) {
                    for variant in 1..=3 {
                        names.insert(format!("{sound}{variant}"));
                    }
                }
            }
        }
        names.into_iter().collect()
    }

    /// Ordered voice durations matching `referenced_voice_names()`, for
    /// transmission in co-op install announcements.
    pub fn voice_durations_table(&self) -> Vec<Option<u32>> {
        self.referenced_voice_names()
            .into_iter()
            .map(|name| self.voices.get(&name).copied())
            .collect()
    }

    /// Replaces this library's voice-length map with `durations` aligned to
    /// `referenced_voice_names()`. Keeps absent (`None`) entries absent rather
    /// than merging local lengths, and rejects mismatched counts or durations
    /// exceeding `MAX_ADOPTED_VOICE_MS`.
    pub fn with_adopted_voices(&self, durations: &[Option<u32>]) -> Option<Library> {
        let names = self.referenced_voice_names();
        if durations.len() != names.len() {
            return None;
        }
        let mut voices = BTreeMap::new();
        for (name, &entry) in names.into_iter().zip(durations) {
            if let Some(ms) = entry {
                if ms > Self::MAX_ADOPTED_VOICE_MS {
                    return None;
                }
                voices.insert(name, ms);
            }
        }
        let mut adopted = self.clone();
        adopted.voices = voices;
        Some(adopted)
    }

    /// The voice lengths currently loaded in this library, by resref.
    pub fn voices_map(&self) -> &BTreeMap<String, u32> {
        &self.voices
    }

    /// This library with the conversation `name` added, or put in place of
    /// the one of that name, and in its digest: a conversation written in
    /// the level editor played where nothing names it yet (`kjk
    /// try-conversation`).
    pub fn with_dialogue(mut self, name: &str, dlg: Dlg) -> Library {
        let name = name.to_ascii_lowercase();
        let mut out = crate::wire::Writer::default();
        crate::pack::encode_dlg(&dlg, &mut out);
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"dialogue");
        hasher.update(name.as_bytes());
        hasher.update(&out.0);
        self.digest = *hasher.finalize().as_bytes();
        self.dialogues.insert(name, dlg);
        self
    }

    /// TSL's alien speech, by `alienvo.2da` row and `emotion.2da` row
    /// (`alien_voices`), in the digest when there is any.
    pub fn with_alien_voices(mut self, rows: Vec<Vec<String>>) -> Library {
        if rows.iter().flatten().all(String::is_empty) {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"alien voices");
        for row in &rows {
            hasher.update(&(row.len() as u32).to_le_bytes());
            for sound in row {
                hasher.update(sound.as_bytes());
                hasher.update(&[0]);
            }
        }
        self.alien_voices = rows;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The alien speech `node` of `dlg` plays in TSL (`alien_sound`).
    pub fn alien_voice(&self, dlg: &Dlg, node: &fmt_odyssey::dlg::Node) -> Option<&str> {
        alien_sound(&self.alien_voices, dlg, node)
    }

    /// The voice entry `node` of `dlg` plays and how long (ms): its alien
    /// speech (`alien_voice`) as variant `variant` (1 to 3) where it has
    /// one, which TSL plays in place of its own; else its own (`voice`).
    pub fn entry_voice<'a>(
        &'a self,
        dlg: &Dlg,
        node: &'a fmt_odyssey::dlg::Node,
        variant: Option<u8>,
    ) -> Option<(std::borrow::Cow<'a, str>, u32)> {
        let Some(alien) = self.alien_voice(dlg, node) else {
            return self.voice(node).map(|(name, ms)| (name.into(), ms));
        };
        let name = format!("{alien}{}", variant?);
        let ms = *self.voices.get(&name)?;
        Some((name.into(), ms))
    }

    /// The clips of the conversations' camera models and how long each
    /// plays (ms), by lowercase model and clip name, in the digest when
    /// there are any.
    pub fn with_camera_clips(mut self, clips: BTreeMap<(String, String), u32>) -> Library {
        if clips.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"camera clips");
        for ((model, clip), ms) in &clips {
            for name in [model, clip] {
                hasher.update(name.as_bytes());
                hasher.update(&[0]);
            }
            hasher.update(&ms.to_le_bytes());
        }
        self.camera_clips = clips;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// How long the clips the `ANIMATION_…` constants name play on the
    /// module's bodies (ms), by `appearance.2da` row and constant, in the
    /// digest when there are any.
    pub fn with_clips(mut self, clips: BTreeMap<(u16, u16), u32>) -> Library {
        if clips.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"clips");
        for ((appearance, animation), ms) in &clips {
            hasher.update(&appearance.to_le_bytes());
            hasher.update(&animation.to_le_bytes());
            hasher.update(&ms.to_le_bytes());
        }
        self.clips = clips;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// How long (ms) the clip `animation` (an `ANIMATION_…` constant) names
    /// plays once on a body of `appearance.2da` row `appearance`, if its
    /// model has it. The sim knows a body by its row, not its model: the
    /// row's unarmoured model was measured (`session::library`).
    pub fn clip_ms(&self, appearance: u16, animation: u16) -> Option<u32> {
        self.clips.get(&(appearance, animation)).copied()
    }

    /// When the bolts of the guns' attack clips leave the gun
    /// (`weapondischarge.2da`), by `appearance.2da` row (`ANY_BODY` for
    /// every body's) and attack animation (`discharge`), in the digest when
    /// there are any.
    pub fn with_discharges(
        mut self,
        discharges: BTreeMap<(u16, u16), effects::Discharge>,
    ) -> Library {
        if discharges.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"discharges");
        for ((appearance, animation), shots) in &discharges {
            hasher.update(&appearance.to_le_bytes());
            hasher.update(&animation.to_le_bytes());
            let mut out = crate::wire::Writer::default();
            shots.encode(&mut out);
            hasher.update(&out.0);
        }
        self.discharges = discharges;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The game's round tables (`combat::rounds::Table`), in the digest
    /// when there are any.
    pub fn with_rounds(mut self, rounds: crate::combat::rounds::Table) -> Library {
        if rounds == crate::combat::rounds::Table::default() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        rounds.digest(&mut hasher);
        self.rounds = rounds;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// What a round between creatures swings and answers with.
    pub fn rounds(&self) -> &crate::combat::rounds::Table {
        &self.rounds
    }

    /// The animation each `animations.2da` row plays as (TSL's: the rows
    /// its scripts play by number, `script_animation`), numbered as
    /// `asset_odyssey::creature::row_animation` numbers it, in the digest
    /// when there are any.
    pub fn with_animation_rows(mut self, rows: Vec<u16>) -> Library {
        if rows.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"animation rows");
        for row in &rows {
            hasher.update(&row.to_le_bytes());
        }
        self.animation_rows = rows;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The animations of `animations.2da` by their names, for the moves of mods
    /// (`world::mod_interact`). The simulation of the game does not read them, so they are not in
    /// the digest.
    pub fn with_animation_names(mut self, names: BTreeMap<String, u16>) -> Library {
        self.animation_names = names;
        self
    }

    /// The animation of the game with this name.
    pub fn animation_named(&self, name: &str) -> Option<u16> {
        self.animation_names
            .get(&name.to_ascii_lowercase())
            .copied()
    }

    /// When the bolts of attack `animation` (an `animations.2da` row) leave
    /// the gun of a body of
    /// `appearance.2da` row `appearance`: its own row's (a droid's, HK-47's),
    /// else every body's; none for a clip the table has no shots for.
    pub fn discharge(&self, appearance: Option<u16>, animation: u16) -> Option<effects::Discharge> {
        appearance
            .and_then(|row| self.discharges.get(&(row, animation)))
            .or_else(|| self.discharges.get(&(ANY_BODY, animation)))
            .copied()
            .filter(|shots| !shots.times().is_empty())
    }

    /// What a script's `ActionPlayAnimation` or `PlayAnimation` value plays
    /// on a creature, as both executables turn it: a value their table of
    /// constants does not reach (K1's from 10 000, TSL's 10 000 itself, a
    /// negative one) plays that table's default, `ANIMATION_LOOPING_PAUSE`;
    /// TSL's from 10 001 are `animations.2da` rows, 10 000 and the row
    /// (`with_animation_rows`; a row past the table, nothing).
    pub fn script_animation(&self, value: i32, tsl: bool) -> u16 {
        match value {
            v if v < 0 || v == SCRIPT_ROWS || (!tsl && v > SCRIPT_ROWS) => 0,
            v if v > SCRIPT_ROWS => usize::try_from(v - SCRIPT_ROWS)
                .ok()
                .and_then(|row| self.animation_rows.get(row).copied())
                .unwrap_or(u16::MAX),
            v => u16::try_from(v).unwrap_or(u16::MAX),
        }
    }

    /// The `ANIMATION_…` constants of `dialoganimations.2da`'s rows (none
    /// where a row names no animation), in the digest when there are any.
    pub fn with_dialog_animations(mut self, rows: Vec<Option<u16>>) -> Library {
        if rows.iter().all(Option::is_none) {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"dialog animations");
        for row in &rows {
            hasher.update(&row.map_or(u32::MAX, u32::from).to_le_bytes());
        }
        self.dialog_animations = rows;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The `head_arc_h` of each `appearance.2da` row (degrees, 0 where
    /// blank), in the digest when any is not 0.
    pub fn with_head_arcs(mut self, arcs: Vec<f32>) -> Library {
        if arcs.iter().all(|arc| *arc == 0.0) {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"head arcs");
        for arc in &arcs {
            hasher.update(&arc.to_le_bytes());
        }
        self.head_arcs = arcs;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// `creaturespeed.2da`'s `PLAYER` and `DEFAULT` rows (`MoveRates`), in
    /// the digest when it has either.
    pub fn with_move_rates(mut self, rates: MoveRates) -> Library {
        if rates == MoveRates::default() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"move rates");
        for (walk, run) in [rates.player, rates.default].into_iter().flatten() {
            hasher.update(&walk.to_le_bytes());
            hasher.update(&run.to_le_bytes());
        }
        self.move_rates = rates;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// `creaturespeed.2da`'s `PLAYER` and `DEFAULT` rows, where read.
    pub fn move_rates(&self) -> MoveRates {
        self.move_rates
    }

    /// The `driveanimwalk` of each `appearance.2da` row (m/s, 0 where
    /// blank), in the digest when any is not 0.
    pub fn with_drive_walks(mut self, walks: Vec<f32>) -> Library {
        if walks.iter().all(|walk| *walk == 0.0) {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"drive walks");
        for walk in &walks {
            hasher.update(&walk.to_le_bytes());
        }
        self.drive_walks = walks;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// How fast (m/s) a body of `appearance.2da` row `appearance` walks
    /// while its player drives it (`driveanimwalk`, `walk::rates`); none
    /// for a row it doesn't know or that leaves it blank.
    pub fn drive_walk(&self, appearance: u16) -> Option<f32> {
        self.drive_walks
            .get(usize::from(appearance))
            .copied()
            .filter(|walk| *walk > 0.0)
    }

    /// The `footsteptype` of each `appearance.2da` row (`NO_FOOTSTEPS`
    /// where blank), in the digest when any row has one.
    pub fn with_footsteps(mut self, footsteps: Vec<u8>) -> Library {
        if footsteps.iter().all(|row| *row == NO_FOOTSTEPS) {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"footsteps");
        hasher.update(&footsteps);
        self.footsteps = footsteps;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// Whether a body of `appearance.2da` row `appearance` has no legs: its
    /// footsteps are a rolling or a floating droid's
    /// (`movement.body.legless_footsteps`), or it is a grounded droid body
    /// (`with_grounded`). Such a body cannot jump, crouch or roll. T3-M4
    /// and the astromechs roll. G0-T0, the probe droids, the sentry droids,
    /// the mouse droids and the floating mines float. B-4D4, the other
    /// protocol droids and Bao-Dur's Remote stay grounded too.
    pub fn legless(&self, appearance: u16) -> bool {
        self.legless_with_rules(appearance, &rules::DEFAULTS)
    }

    /// [`Self::legless`] reading a live [`rules::RuleBook`].
    pub fn legless_with_rules(&self, appearance: u16, book: &rules::RuleBook) -> bool {
        let index = usize::from(appearance);
        self.footsteps
            .get(index)
            .is_some_and(|row| book.movement.body.legless_footsteps.contains(row))
            || self.grounded.get(index).copied().unwrap_or(false)
    }

    /// Each `appearance.2da` row that is a grounded droid body (`legless`),
    /// in the digest when any row is true.
    pub fn with_grounded(mut self, grounded: Vec<bool>) -> Library {
        if grounded.iter().all(|row| !*row) {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"grounded");
        for row in &grounded {
            hasher.update(&[u8::from(*row)]);
        }
        self.grounded = grounded;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// Each `appearance.2da` row's `creaturespeed.2da` rates (its
    /// `moverate`'s row), in the digest when any row has them.
    pub fn with_appearance_rates(mut self, rates: Vec<Option<(f32, f32)>>) -> Library {
        if rates.iter().all(Option::is_none) {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"appearance rates");
        for (walk, run) in rates.iter().map(|rates| rates.unwrap_or((-1.0, -1.0))) {
            hasher.update(&walk.to_le_bytes());
            hasher.update(&run.to_le_bytes());
        }
        self.appearance_rates = rates;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The walk and run rates (m/s) of a body of `appearance.2da` row
    /// `appearance`: the `creaturespeed.2da` row its `moverate` names.
    /// Both executables move a disguised character at its disguise's
    /// rates, the player too (K1's Manaan envirosuit and Leviathan space
    /// suit are `VSLOW`). None for a row it doesn't know.
    pub fn appearance_rates(&self, appearance: u16) -> Option<(f32, f32)> {
        self.appearance_rates
            .get(usize::from(appearance))
            .copied()
            .flatten()
    }

    /// TSL's natural healing (`Regeneration`), in the digest when read.
    pub fn with_regeneration(mut self, regeneration: Option<Regeneration>) -> Library {
        let Some(r) = regeneration else {
            return self;
        };
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"regeneration");
        for v in [
            r.time_per_hp,
            r.out_of_combat,
            r.in_combat,
            r.con_bonus,
            r.skill_bonus,
        ] {
            hasher.update(&v.to_le_bytes());
        }
        // Only a table with the Force's rows names them, so one without
        // keeps its digest.
        if r.fp != FpRegeneration::default() {
            hasher.update(b"fp");
            for v in [
                r.fp.time,
                r.fp.out_of_combat,
                r.fp.in_combat,
                r.fp.wis_bonus,
            ] {
                hasher.update(&v.to_le_bytes());
            }
        }
        self.regeneration = Some(r);
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// TSL's natural healing, where the game has it.
    pub fn regeneration(&self) -> Option<Regeneration> {
        self.regeneration
    }

    /// K1's natural healing (`HealthRegeneration`), in the digest when read.
    pub fn with_health_regeneration(mut self, rates: Option<HealthRegeneration>) -> Library {
        let Some(rates) = rates else {
            return self;
        };
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"health regeneration");
        for v in [rates.in_combat, rates.out_of_combat] {
            hasher.update(&v.to_le_bytes());
        }
        self.health_regeneration = Some(rates);
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// K1's natural healing, where the game has it.
    pub fn health_regeneration(&self) -> Option<HealthRegeneration> {
        self.health_regeneration
    }

    /// K1's `regeneration.2da` `forceregen` column (`K1ForceRegeneration`),
    /// in the digest when read.
    pub fn with_k1_force_regeneration(mut self, rates: Option<K1ForceRegeneration>) -> Library {
        let Some(rates) = rates else {
            return self;
        };
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"k1 force regeneration");
        for v in [rates.in_combat, rates.out_of_combat] {
            hasher.update(&v.to_le_bytes());
        }
        self.k1_force_regeneration = Some(rates);
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// K1's `regeneration.2da` `forceregen` rates, where the game has them.
    pub fn k1_force_regeneration(&self) -> Option<K1ForceRegeneration> {
        self.k1_force_regeneration
    }

    /// TSL's `influence.2da` (lowercase tag, base influence), in the digest
    /// when it has rows.
    pub fn with_influence(mut self, rows: Vec<(String, u8)>) -> Library {
        if rows.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"influence");
        for (tag, base) in &rows {
            hasher.update(tag.as_bytes());
            hasher.update(&[0, *base]);
        }
        self.influence = rows;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The tables the presentation routines read (`Presentation`), in the
    /// digest when read.
    pub fn with_presentation(mut self, tables: Presentation) -> Library {
        if tables == Presentation::default() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"presentation");
        for (name, values) in [
            (
                "tutorials",
                tables.tutorials.iter().map(|&v| i32::from(v)).collect(),
            ),
            (
                "feedback",
                tables.feedback.iter().map(|&v| v as i32).collect(),
            ),
            (
                "heads",
                tables
                    .heads
                    .iter()
                    .map(|&v| i32::from(v))
                    .collect::<Vec<_>>(),
            ),
        ] {
            hasher.update(name.as_bytes());
            hasher.update(&(values.len() as u32).to_le_bytes());
            for value in values {
                hasher.update(&value.to_le_bytes());
            }
        }
        self.presentation = tables;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The library with the rows-by-label maps of the level's tables
    /// (`rules::rows`) and the scripts that speak canonical numbers (the
    /// lent ones, `asset_odyssey::module::Source::lent_script`). Without a
    /// map other than the identity, nothing changes.
    pub fn with_rows(
        mut self,
        rows: rules::rows::RowMaps,
        canonical_scripts: std::collections::BTreeSet<String>,
    ) -> Library {
        if rows.is_identity() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"rows by label");
        hasher.update(&rows.bytes());
        for name in &canonical_scripts {
            hasher.update(name.as_bytes());
            hasher.update(b"\n");
        }
        self.rows = rows;
        self.canonical_scripts = canonical_scripts;
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// The rows-by-label maps of the level's tables.
    pub fn rows(&self) -> &rules::rows::RowMaps {
        &self.rows
    }

    /// Whether script `name` speaks install numbers of `spells.2da` and
    /// `feat.2da`, which its routine calls must translate (`rows`): every
    /// script but a lent one, where a map is not the identity.
    pub(crate) fn speaks_install(&self, name: &str) -> bool {
        !self.rows.is_identity() && !self.canonical_scripts.contains(&name.to_ascii_lowercase())
    }

    /// Canonical-to-install `effecticon.2da` row map applied to lent scripts
    /// when a KOTOR 1 mod shifted KOTOR 2's lent icons past row 76.
    pub fn with_lent_icons(
        mut self,
        icons: BTreeMap<u16, u16>,
        canonical_scripts: std::collections::BTreeSet<String>,
    ) -> Library {
        if icons.is_empty() {
            return self;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.digest);
        hasher.update(b"lent effect icons");
        hasher.update(&(icons.len() as u32).to_le_bytes());
        for (&from, &to) in &icons {
            hasher.update(&from.to_le_bytes());
            hasher.update(&to.to_le_bytes());
        }
        for name in &canonical_scripts {
            hasher.update(name.as_bytes());
            hasher.update(b"\n");
        }
        self.lent_icons = icons;
        self.canonical_scripts.extend(canonical_scripts);
        self.digest = *hasher.finalize().as_bytes();
        self
    }

    /// Whether script `name` is one of KOTOR 2's lent impact scripts.
    pub(crate) fn is_lent_script(&self, name: &str) -> bool {
        self.canonical_scripts.contains(&name.to_ascii_lowercase())
    }

    /// Remaps canonical `effecticon.2da` row `row` to the install's shifted row.
    pub(crate) fn lent_icon(&self, row: i32) -> i32 {
        u16::try_from(row)
            .ok()
            .and_then(|key| self.lent_icons.get(&key).copied())
            .map_or(row, i32::from)
    }

    /// The tables the presentation routines read.
    pub fn presentation(&self) -> &Presentation {
        &self.presentation
    }

    /// The slots a body of `appearance.2da` row `appearance` has locked
    /// (`Presentation::locked`): TSL's one-handed Kreia's off hands.
    pub fn locked_slots(&self, appearance: u16) -> u32 {
        (self.presentation.locked)
            .get(usize::from(appearance))
            .copied()
            .unwrap_or(0)
    }

    /// Whether the game keeps influence (TSL).
    pub fn influences(&self) -> bool {
        !self.influence.is_empty()
    }

    /// The base influence of the companion tagged `tag` (any case), if
    /// `influence.2da` lists it.
    pub fn base_influence(&self, tag: &str) -> Option<u8> {
        self.influence
            .iter()
            .find(|(of, _)| of.eq_ignore_ascii_case(tag))
            .map(|(_, base)| *base)
    }

    /// How far (degrees) the head of a body of `appearance.2da` row
    /// `appearance` turns from it; 0 for a row it doesn't know, and for a
    /// row whose `headtrack` is 0 (`asset_odyssey::creature::head_arc_h`).
    pub fn head_arc(&self, appearance: u16) -> f32 {
        self.head_arcs
            .get(usize::from(appearance))
            .copied()
            .unwrap_or(0.0)
    }

    /// What an `AnimList` entry plays on a body: a `dialoganimations.2da`
    /// row + 10000 its row's `ANIMATION_…` constant, if the row names one;
    /// below, the cutscene clip the number names
    /// (`fmt_odyssey::dlg::cut_animation`).
    pub fn dialog_animation(&self, value: u16) -> Option<u16> {
        match value.checked_sub(FIRST_DIALOG_ANIMATION) {
            Some(row) => self
                .dialog_animations
                .get(usize::from(row))
                .copied()
                .flatten(),
            None => fmt_odyssey::dlg::cut_animation(value),
        }
    }

    /// How long a conversation's camera model plays a node's
    /// `CameraAnimation` (ms) from its start, if the model has that clip
    /// (`camera_cue`).
    pub fn camera_clip(&self, model: &str, animation: u16) -> Option<u32> {
        let (clip, _) = camera_cue(animation)?;
        self.camera_clips.get(&(key(model), clip)).copied()
    }

    /// The sound a node plays and how long (ms): its `Sound`, else its
    /// `VO_ResRef`, whichever the install has (reone's preference).
    pub fn voice<'a>(&self, node: &'a fmt_odyssey::dlg::Node) -> Option<(&'a str, u32)> {
        [node.sound.as_str(), node.vo.as_str()]
            .into_iter()
            .find_map(|name| Some((name, *self.voices.get(name)?)))
    }

    /// This library with the item templates scripts may make.
    pub fn with_items(self, items: crate::inventory::Catalog) -> Library {
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        items.digest_into(&mut out);
        Library {
            items: Arc::new(items),
            digest: *blake3::hash(&out.0).as_bytes(),
            ..self
        }
    }

    /// This library with the install's talk table, and in the digest the
    /// lines it may read (`talk_used`) as it reads them (`talk_line`).
    /// Lines nothing here reads are left out, so two installs whose tables
    /// differ only there make the same levels.
    ///
    /// Aspyr's Mac K1 `dialog.tlk` and the Windows one differ in 47 lines.
    /// One is the anti-aliasing option's description, which only the
    /// options screen shows. The other 46 hold one to five spaces on
    /// Windows and no text on the Mac. Conversations in the Endar Spire,
    /// on Taris, on the Leviathan, on the Unknown World and in several
    /// cutscene modules read some of them. A line of only spaces reads as
    /// no line, so both tables make the same levels there too. Called after
    /// `with_items`, whose names it reads.
    pub fn with_talk(self, talk: Arc<Tlk>) -> Library {
        let mut lines = blake3::Hasher::new();
        for strref in self.talk_used() {
            let text = talk_line(&talk, strref);
            let length = text
                .map_or(u32::MAX, |text| text.len() as u32)
                .to_le_bytes();
            for part in [&strref.to_le_bytes()[..], &length, text.unwrap_or(&[])] {
                lines.update(part);
            }
        }
        Library {
            talk: Some(talk),
            text_digest: *lines.finalize().as_bytes(),
            ..self
        }
    }

    /// Digest of this library's measured voice durations alone.
    pub fn voices_digest(&self) -> [u8; 32] {
        let mut voices = blake3::Hasher::new();
        for (name, ms) in &self.voices {
            voices.update(name.as_bytes());
            voices.update(&[0]);
            voices.update(&ms.to_le_bytes());
        }
        *voices.finalize().as_bytes()
    }

    /// The library's digest, and the digests of the two parts of it that
    /// come from files a co-op join does not compare.
    pub fn digests(&self) -> LibraryDigests {
        let voices = self.voices_digest();
        let whole = self.compose_digest(&voices);
        LibraryDigests {
            whole,
            code: self.digest,
            text: self.text_digest,
            voices,
        }
    }

    fn compose_digest(&self, voices: &[u8; 32]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"KJKS-composed");
        hasher.update(&self.digest);
        hasher.update(voices);
        if self.talk.is_some() {
            hasher.update(b"talk");
            hasher.update(&self.text_digest);
        }
        *hasher.finalize().as_bytes()
    }

    /// The talk-table lines this library's levels may read, in order: its
    /// conversations' lines, its items' names (`GetName`), and every integer
    /// its scripts hold, any of which `GetStringByStrRef` may be given (a
    /// line asked for by a computed number is not among them).
    fn talk_used(&self) -> std::collections::BTreeSet<u32> {
        let lines = self
            .dialogues
            .values()
            .flat_map(|dlg| dlg.entries.iter().chain(&dlg.replies))
            .map(|node| node.text.strref);
        let names = self.items.iter().map(|facts| facts.name);
        let numbers = self
            .programs
            .values()
            .flat_map(|program| &program.ncs.code)
            .filter_map(|instruction| match &instruction.op {
                fmt_odyssey::ncs::Op::Const(fmt_odyssey::ncs::Const::Int(value)) => {
                    u32::try_from(*value).ok()
                }
                _ => None,
            });
        lines.chain(names).chain(numbers).collect()
    }

    /// A talk-table line as scripts and conversations read it
    /// (`talk_line`), in the game's code page (one character a byte).
    pub fn text(&self, strref: u32) -> Option<String> {
        let bytes = talk_line(self.talk.as_ref()?, strref)?;
        Some(bytes.iter().map(|&byte| char::from(byte)).collect())
    }

    /// The item templates scripts may make.
    pub fn items(&self) -> &crate::inventory::Catalog {
        &self.items
    }

    /// The gun template a sheet's `@ROW` puts in hand, for `baseitems.2da`
    /// row `row`. It is a ranged weapon of that row that is no plot item.
    /// The game's own templates (named `g_w_…`) come first, then the rest
    /// in the order of their names.
    pub fn gun_of_row(&self, row: u16) -> Option<&str> {
        self.items
            .iter()
            .filter(|item| !item.plot && item.base_item == row)
            .filter(|item| item.weapon.is_some_and(|w| w.delivery.ranged()))
            .min_by_key(|item| (!item.template.starts_with("g_w_"), &item.template))
            .map(|item| item.template.as_str())
    }

    /// This library with the creature templates the party and scripts may
    /// make.
    pub fn with_placeables(self, placeables: BTreeMap<String, Arc<ObjectData>>) -> Library {
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        out.u32(placeables.len() as u32);
        for (name, facts) in &placeables {
            out.string(name);
            facts.digest_into(&mut out);
        }
        Library {
            placeables: Arc::new(placeables),
            digest: *blake3::hash(&out.0).as_bytes(),
            ..self
        }
    }

    /// This library with the waypoint templates scripts may make, in the
    /// digest when it has any (a library without keeps its digest).
    pub fn with_waypoints(self, waypoints: BTreeMap<String, Arc<ObjectData>>) -> Library {
        let digest = templates_digest(self.digest, "waypoints", &waypoints);
        Library {
            waypoints: Arc::new(waypoints),
            digest,
            ..self
        }
    }

    /// This library with the store templates scripts may make, in the
    /// digest when it has any (a library without keeps its digest).
    pub fn with_stores(self, stores: BTreeMap<String, Arc<ObjectData>>) -> Library {
        let digest = templates_digest(self.digest, "stores", &stores);
        Library {
            stores: Arc::new(stores),
            digest,
            ..self
        }
    }

    pub fn with_creatures(self, creatures: BTreeMap<String, Arc<ObjectData>>) -> Library {
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        out.u32(creatures.len() as u32);
        for (name, facts) in &creatures {
            out.string(name);
            facts.digest_into(&mut out);
        }
        Library {
            creatures: Arc::new(creatures),
            digest: *blake3::hash(&out.0).as_bytes(),
            ..self
        }
    }

    /// This library with the journal's quests, in the digest.
    pub fn with_quests(self, quests: journal::Quests) -> Library {
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        quests.digest_into(&mut out);
        Library {
            quests: Arc::new(quests),
            digest: *blake3::hash(&out.0).as_bytes(),
            ..self
        }
    }

    /// The journal's quests.
    pub fn quests(&self) -> &journal::Quests {
        &self.quests
    }

    /// This library with the pazaak decks and cards, in the digest when it
    /// has any.
    pub fn with_pazaak(self, decks: crate::pazaak::Decks) -> Library {
        if decks == crate::pazaak::Decks::default() {
            return self;
        }
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        out.string("pazaak");
        decks.digest_into(&mut out);
        Library {
            pazaak: Arc::new(decks),
            digest: *blake3::hash(&out.0).as_bytes(),
            ..self
        }
    }

    /// The pazaak decks and cards.
    pub fn pazaak(&self) -> &crate::pazaak::Decks {
        &self.pazaak
    }

    /// This library with the XP tables, in the digest.
    pub fn with_experience(self, experience: xp::Experience) -> Library {
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        experience.digest_into(&mut out);
        Library {
            experience: Arc::new(experience),
            digest: *blake3::hash(&out.0).as_bytes(),
            ..self
        }
    }

    /// The XP tables.
    pub fn experience(&self) -> &xp::Experience {
        &self.experience
    }

    /// This library with the classes as levels grow them, in the digest.
    pub fn with_classes(self, classes: crate::levels::Classes) -> Library {
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        classes.digest_into(&mut out);
        Library {
            classes: Arc::new(classes),
            digest: *blake3::hash(&out.0).as_bytes(),
            ..self
        }
    }

    /// The classes as levels grow them.
    pub fn classes(&self) -> &crate::levels::Classes {
        &self.classes
    }

    /// This library with TSL's item creation tables, in the digest (a
    /// library without keeps its digest).
    pub fn with_workshop(self, workshop: crate::inventory::workshop::Workshop) -> Library {
        if workshop == crate::inventory::workshop::Workshop::default() {
            return self;
        }
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        workshop.digest_into(&mut out);
        Library {
            workshop: Arc::new(workshop),
            digest: *blake3::hash(&out.0).as_bytes(),
            ..self
        }
    }

    /// TSL's item creation tables (empty for K1).
    pub fn workshop(&self) -> &crate::inventory::workshop::Workshop {
        &self.workshop
    }

    /// Every creature template, by resref.
    pub fn creatures(&self) -> &BTreeMap<String, Arc<ObjectData>> {
        &self.creatures
    }

    /// A creature template's facts, if the library has it.
    pub fn creature(&self, template: &str) -> Option<&Arc<ObjectData>> {
        self.creatures.get(&key(template))
    }

    pub fn placeable(&self, template: &str) -> Option<&Arc<ObjectData>> {
        self.placeables.get(&key(template))
    }

    /// A waypoint template's facts, if the library has it.
    pub fn waypoint(&self, template: &str) -> Option<&Arc<ObjectData>> {
        self.waypoints.get(&key(template))
    }

    /// A store template's facts, if the library has it.
    pub fn store(&self, template: &str) -> Option<&Arc<ObjectData>> {
        self.stores.get(&key(template))
    }

    /// How many creature templates it has.
    pub fn creature_count(&self) -> usize {
        self.creatures.len()
    }

    pub fn digest(&self) -> [u8; 32] {
        let voices = self.voices_digest();
        self.compose_digest(&voices)
    }

    pub fn dialogue(&self, name: &str) -> Option<&Dlg> {
        self.dialogues.get(&key(name))
    }

    pub fn dialogues(&self) -> impl Iterator<Item = (&str, &Dlg)> {
        self.dialogues
            .iter()
            .map(|(name, dlg)| (name.as_str(), dlg))
    }

    /// Skill `row`'s key ability, if the library knows it.
    pub fn skill_ability(&self, row: usize) -> Option<crate::combat::sheet::Ability> {
        crate::combat::sheet::Ability::ALL
            .get(usize::from(*self.talents.skill_abilities.get(row)?))
            .copied()
    }

    /// The impact script of power `row`, if it has one in the library.
    /// `forceshields.2da` row `row`.
    pub fn shield(&self, row: usize) -> Option<ShieldRow> {
        self.talents.shields.get(row).copied()
    }

    /// `poison.2da` row `row`.
    pub fn poison(&self, row: usize) -> Option<crate::combat::items::Course> {
        self.talents.poisons.get(row).copied()
    }

    /// `spells.2da` row `row`'s talent facts (none for a row past the
    /// table).
    pub fn spell(&self, row: u16) -> Talent {
        self.talents
            .spells
            .get(usize::from(row))
            .copied()
            .unwrap_or(Talent::default())
    }

    /// `spells.2da` `hostile` and `category` facts for `row`, or `None` for a
    /// row past the table.
    pub fn spell_facts(&self, row: u16) -> Option<crate::combat::choose::SpellFacts> {
        self.talents
            .spells
            .get(usize::from(row))
            .map(|talent| crate::combat::choose::SpellFacts {
                hostile: talent.hostile,
                category: talent.category,
            })
    }

    /// The menu that offers power `row`, where its impact script can run:
    /// `Menu::None` for a row no menu offers, or one with no script here.
    pub fn offered(&self, row: u16) -> Menu {
        match self.impact(row) {
            Some(_) => self.spell(row).menu,
            None => Menu::None,
        }
    }

    /// Whether the level's `spells.2da` has no power at `row` that a screen
    /// could show: a row past its end, or one without a name or an icon
    /// (KOTOR 1's blank rows at Fury's and Force Sight's numbers, between
    /// the KOTOR 2 powers lent to it, its unused row 39, and KOTOR 2's
    /// Enemy Battle Meditation rows, which only creatures use). A library
    /// whose table shows no row lacks nothing.
    pub fn lacks_power(&self, row: u16) -> bool {
        let spells = &self.talents.spells;
        spells.iter().any(|talent| talent.shown)
            && spells
                .get(usize::from(row))
                .is_none_or(|talent| !talent.shown)
    }

    /// What `spells.2da` row `row` says to the item buttons
    /// (`inventory::kinds`): whether its impact script is here, and whether
    /// an item casting it uses it on its own user (`Talent::on_user`, or a
    /// row not used on a foe).
    pub fn item_row(&self, row: u16) -> crate::inventory::RowUse {
        let talent = self.spell(row);
        crate::inventory::RowUse {
            scripted: self.impact(row).is_some(),
            on_user: !talent.hostile || talent.on_user,
        }
    }

    pub fn impact(&self, row: u16) -> Option<&str> {
        let name = self.talents.impacts.get(usize::from(row))?;
        self.programs
            .contains_key(&key(name))
            .then_some(name.as_str())
    }

    /// All `spells.2da` rows that have a compiled impact script in this
    /// library (`CombatLevel::impact_spells`).
    pub(crate) fn impact_rows(&self) -> std::collections::BTreeSet<u16> {
        self.talents
            .impacts
            .iter()
            .enumerate()
            .filter_map(|(row, name)| {
                self.programs
                    .contains_key(&key(name))
                    .then(|| u16::try_from(row).ok())
                    .flatten()
            })
            .collect()
    }

    /// This library with the script `name` added, or put in place of the
    /// one of that name, and in its digest: a script written in the level
    /// editor run where nothing names it yet (`kjk try-script`).
    pub fn with_script(mut self, name: &str, ncs: Ncs) -> Library {
        let bytes = ncs.write();
        let mut out = crate::wire::Writer::default();
        out.bytes(&self.digest);
        out.string("script");
        out.string(&key(name));
        out.bytes(&bytes);
        self.digest = *blake3::hash(&out.0).as_bytes();
        self.digests
            .insert(key(name), *blake3::hash(&bytes).as_bytes());
        self.programs.insert(key(name), Program::new(ncs));
        self
    }

    pub fn program(&self, name: &str) -> Option<&Program> {
        self.programs.get(&key(name))
    }

    /// The BLAKE3 of script `name`'s compiled bytes, taken once as the
    /// library was built.
    pub fn script_digest(&self, name: &str) -> Option<[u8; 32]> {
        self.digests.get(&key(name)).copied()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.programs.keys().map(String::as_str)
    }

    /// The globals its scripts write by a constant name (`SetGlobalNumber`,
    /// `SetGlobalBoolean`, `SetGlobalString`: the name the last constant
    /// pushed before the call, as arguments go right to left), each of its
    /// kind, lowercase: what a test's own scripts keep, for its module's
    /// catalogue to declare (`Level::declaring`).
    pub fn globals_written(&self) -> Vec<(String, crate::module::Global)> {
        use crate::module::Global;
        use fmt_odyssey::ncs::{Const, Op};
        let catalog = self.routines.catalog();
        let kind = |routine: u16| match catalog.routine_by_id(routine)?.name.as_str() {
            "SetGlobalNumber" => Some(Global::Number),
            "SetGlobalBoolean" => Some(Global::Boolean),
            "SetGlobalString" => Some(Global::String),
            _ => None,
        };
        let mut written = Vec::new();
        for program in self.programs.values() {
            let mut last = None;
            for instruction in &program.ncs.code {
                match &instruction.op {
                    Op::Const(Const::String(name)) => last = Some(name),
                    Op::Action { routine, .. } => {
                        if let (Some(kind), Some(name)) = (kind(*routine), last) {
                            let name = key(&String::from_utf8_lossy(name));
                            written.push((name, kind));
                        }
                        last = None;
                    }
                    _ => {}
                }
            }
        }
        written
    }

    /// Whether script `name` may call one of `routines` (by name): any of
    /// its code does, or a script it runs by a constant name
    /// (`ExecuteScript`), a few deep. A missing script calls nothing.
    pub fn may_call(&self, name: &str, routines: &[&str]) -> bool {
        self.calls_within(name, routines, 3)
    }

    fn calls_within(&self, name: &str, routines: &[&str], depth: usize) -> bool {
        use fmt_odyssey::ncs::{Const, Op};
        let Some(program) = self.program(name) else {
            return false;
        };
        let catalog = self.routines.catalog();
        let mut last = None;
        for instruction in &program.ncs.code {
            match &instruction.op {
                Op::Const(Const::String(text)) => last = Some(text),
                Op::Action { routine, .. } => {
                    let called = catalog.routine_by_id(*routine).map(|r| r.name.as_str());
                    if called.is_some_and(|called| routines.contains(&called)) {
                        return true;
                    }
                    if called == Some("ExecuteScript")
                        && depth > 0
                        && let Some(script) = last
                        && self.calls_within(&String::from_utf8_lossy(script), routines, depth - 1)
                    {
                        return true;
                    }
                    last = None;
                }
                _ => {}
            }
        }
        false
    }

    pub fn routines(&self) -> &Routines {
        &self.routines
    }

    /// A catalog constant's value (`ACTION_INVALID`, ...), if an int.
    pub fn constant(&self, name: &str) -> Option<i32> {
        int_constant(self.routines.catalog(), name)
    }

    /// How many of the catalog's routines have a binding here (`bound`):
    /// the table's, and the minigames' answered on a course.
    pub fn bound(&self) -> usize {
        let routines = &self.routines.catalog().routines;
        self.bound
            .iter()
            .zip(routines)
            .filter(|(table, routine)| table.is_some() || minigame::handles(&routine.name))
            .count()
    }
}

fn int_constant(catalog: &Catalog, name: &str) -> Option<i32> {
    match catalog.constant_named(name)?.value {
        script_ncs::catalog::Value::Int(value) => Some(value),
        _ => None,
    }
}

/// One thing a script may name.
#[derive(Debug, Clone)]
pub struct Thing {
    pub id: ObjectId,
    /// `None` for a player.
    pub kind: Option<ObjectKind>,
    /// Its number among the area's objects (its instance), if it is one.
    pub index: Option<u32>,
    /// Its module's facts, shared, whose tag it answers to (`tag`); `None`
    /// for a player.
    pub facts: Option<Arc<crate::module::ObjectData>>,
    /// Metres, game space.
    pub position: [f32; 3],
    /// Degrees from +X.
    pub yaw: f32,
    /// Whole hit points now and at most, for a character.
    pub hp: Option<(i32, i32)>,
    /// A door's state (0 closed).
    pub open: Option<u8>,
    /// Whether a door or placeable is locked
    /// (`snapshot::ObjectState::locked`).
    pub locked: Option<bool>,
    /// A sound object's state and volume as scripts set them
    /// (`snapshot::ObjectState`).
    pub sound: Option<(u8, u8)>,
    /// A trap's bits (`snapshot::trap`); 0 for the rest.
    pub trap: u8,
    /// A character's facts beyond its hit points.
    pub character: Option<Character>,
    /// Who a player is (`persona`): a seat's own character's, never a
    /// companion's it drives.
    pub persona: Option<crate::persona::Persona>,
    /// Whether it is out of the area while its player plays another
    /// character. No search of a shape finds it.
    pub away: bool,
}

impl Thing {
    /// Its Odyssey world-space feet / floor position (metres). Creatures store
    /// Quake/JA hull-centre Z in `position` (`floor_z - SOLE_Z * UNIT`), so
    /// NWScript coordinate queries (`GetPosition`, `GetLocation`,
    /// `ActionPutDownItem`, remains spawns) must convert creatures to feet Z
    /// while static objects (placeables, doors, waypoints) already sit on the
    /// floor.
    pub fn feet(&self) -> [f32; 3] {
        let [x, y, z] = self.position;
        if self.character.is_some() {
            [x, y, z + crate::motion::SOLE_Z * collision::UNIT]
        } else {
            [x, y, z]
        }
    }

    /// Its tag, lowercase; empty for none.
    pub fn tag(&self) -> &str {
        self.facts.as_ref().map_or("", |facts| facts.tag.as_str())
    }

    /// Whether it is a creature or a player: a body that turns and stands
    /// in a shot.
    pub fn creature(&self) -> bool {
        matches!(self.kind, None | Some(ObjectKind::Creature))
    }

    /// Whether it has hit points and none left: a dead character, a broken
    /// placeable. Such a thing hears no heartbeat nor a conversation's end,
    /// and a dead character's queue does not move.
    pub fn dead(&self) -> bool {
        self.hp.is_some_and(|(hp, _)| hp <= 0)
    }

    /// Whether it is dead for good: `dead`, but not a party member knocked
    /// out (`Character::downed`), who gets up again where it fell.
    pub fn dead_for_good(&self) -> bool {
        self.dead() && !self.character.is_some_and(|character| character.downed)
    }

    /// Whether blows may break it open (`module::bashable`).
    pub fn bashable(&self) -> bool {
        let locked = self.locked == Some(true);
        (self.facts.as_deref()).is_some_and(|facts| crate::module::bashable(facts, locked, self.hp))
    }

    /// Whether it is a door or placeable a script's attack strikes
    /// (`Action::Attack` on an object): no character, of either kind.
    pub fn struck_as_object(&self) -> bool {
        self.character.is_none()
            && matches!(self.kind, Some(ObjectKind::Door | ObjectKind::Placeable))
    }

    /// Whether a script's attack may still break it: as `bashable`, locked
    /// or not (KOTOR's attack of an object is no Bash of a lock). A door that
    /// stands open is attacked no more, because KOTOR lets no one target an
    /// open door. TSL's Telos force fields open to Bao-Dur's blow and stay
    /// locked, so his attack ends when the field opens.
    pub fn breakable(&self) -> bool {
        let open_door =
            self.kind == Some(ObjectKind::Door) && self.open.is_some_and(|state| state != 0);
        !open_door
            && (self.facts.as_deref())
                .is_some_and(|facts| crate::module::bashable(facts, true, self.hp))
    }
}

impl Character {
    /// The weapon it has out (`Sheet::held`).
    pub fn held(&self) -> crate::combat::Weapon {
        self.sheet.held(self.hand)
    }

    /// Whether the weapon it has out is a gun (`Sheet::gunner`): what a
    /// scene's blow goes out as, a shot or a melee strike.
    pub fn gunner(&self) -> bool {
        self.sheet.gunner(self.hand)
    }
}

/// How many stalls a walk takes before its mover is stuck (`Character::stuck`).
pub const STUCK_STALLS: u8 = rules::scripts::moves::STUCK_STALLS;

/// What scripts read of a character besides its hit points.
#[derive(Debug, Clone, Copy)]
pub struct Character {
    /// Its standard faction now (`repute.2da` row).
    pub faction: u8,
    /// Who poisoned it, while it is (`combat::items::Poisoned`).
    pub poisoned: Option<ObjectId>,
    /// `racialtypes.2da` row.
    pub race: u8,
    /// Total character level (`GetHitDice`).
    pub level: u8,
    /// A player or a companion.
    pub party: bool,
    /// The seat whose body it is: a player's own seat, or the seat driving
    /// a companion (`Mind::driver`); `None` for a character nobody plays.
    pub driver: Option<crate::input::Seat>,
    /// Whom it fights.
    pub target: Option<ObjectId>,
    /// In combat (`GetIsInCombat`: 8 s after its last hit or attack, or in
    /// TSL's fake combat, `fake_combat`).
    pub in_combat: bool,
    pub fake_combat: bool,
    /// Its walk has stalled again and again (`STUCK_STALLS`): it can come
    /// no nearer where it is going.
    pub stuck: bool,
    /// KOTOR's walker gave up only on bumping into a body, and that body is
    /// a seat's own character or is on the move, so it will clear the way
    /// (`walk::Walker::bumped_stuck`).
    pub bumped_stuck: bool,
    /// Stopped beside an unpushable body within `arrive_beside_m` of a
    /// non-trigger goal (or inside a trigger goal's outline).
    pub arrived_beside: bool,
    /// Its walk carries it on now: not stalled, its body moving.
    pub walking: bool,
    /// Off the floor: thrown, falling, jumping.
    pub airborne: bool,
    /// Held still by pain, grapple or knockback.
    pub held_still: bool,
    /// The last to hurt it, and when (sim ms).
    pub struck: Option<(ObjectId, u64)>,
    /// A party member down (I30 P11): out of the fight but still the
    /// party's, where it fell.
    pub downed: bool,
    /// Stunned, held or confused (`GetIsDebilitated`).
    pub debilitated: bool,
    /// Playing a loop that a body lies down in (`combat::gesture::lying`).
    pub lying: bool,
    /// In a grapple finisher, holding or held (`world::grapples`). Its
    /// weapons stay in its hands until the finisher lets it go.
    pub grappled: bool,
    /// Hundredths of its FP (the talents it can pay for).
    pub fp: i32,
    /// `feat.2da` rows known.
    pub feats: crate::combat::sheet::Feats,
    /// Its classes (`classes.2da` rows) and levels, the first two; 0
    /// levels for none.
    pub classes: [(u8, u8); 2],
    /// `Gender`, `SubraceIndex` (0 for a player until the party table).
    pub gender: u8,
    pub subrace: u8,
    /// What it is now (its sheet as its items and effects change it,
    /// `effects::sheet_now`), and the absorb tier it holds (Resist Force,
    /// Force Immunity).
    pub sheet: crate::combat::Sheet,
    /// Its sheet as its items make it, without its effects.
    pub worn: crate::combat::Sheet,
    /// Which hand's weapon it has out (`Fighter::hand`).
    pub hand: u8,
    pub absorbing: u8,
    /// The lasting effects on it (`combat::effects::Lasting`).
    pub lasting: [Option<crate::combat::effects::Lasting>; crate::combat::effects::LASTING_SLOTS],
    /// `spells.2da` rows known.
    pub powers: crate::combat::sheet::Powers,
    /// How it moves now (`stealth::Pace`): standing still, running.
    pub still: bool,
    pub running: bool,
    /// Its command holds an attack (the attack or alternate attack
    /// button): what breaks off a skill's use.
    pub attacking: bool,
    /// In stealth mode (`IsStealthed`).
    pub stealth: bool,
    /// What scripts made of its body for good (`combat::Look`).
    pub look: crate::combat::Look,
    /// When it last used an item (sim ms; 0 for never,
    /// `combat::items::Pack::last`).
    pub item_used_ms: u64,
    /// The `spells.2da` row of an item it is using through an action, while
    /// the use runs. Such an action is Use Item or an AI's item talent
    /// (`combat::items::Pack::ordered`). The talent's action leaves the
    /// queue as the use begins, but scripts still see the use as its current
    /// action (`GetCurrentAction`) with itself as the spell's target
    /// (`GetAttemptedSpellTarget`). The games' damaged scripts start a new
    /// combat round only for a character with no action of that kind, and a
    /// new round's `ClearAllActions` would break the use off.
    pub item_use: Option<u16>,
    /// The main character's level when this creature spawned under KOTOR 2's
    /// `autobalance.2da` (`Fighter::spawn_player_level`), or `0` when unscaled.
    pub spawn_player_level: u8,
}

/// The world as scripts read it this step: things in id order, the
/// players by seat.
pub struct View<'a> {
    pub things: &'a [Thing],
    /// Sorted `ObjectId`s mirroring `things` for cache-friendly binary search.
    pub thing_ids: &'a [ObjectId],
    pub party: &'a [ObjectId],
    /// Each seat's body, the one it acts through (`world::acting_body`:
    /// its avatar, the companion it drives, or for the first seat the
    /// companion leading), in seat order; a watching seat has none.
    pub seats: &'a [(u8, ObjectId)],
    pub module: &'a ModuleData,
    /// Every object of the area, by number (`Thing::index`).
    pub instances: &'a crate::instance::Instances,
    pub now_ms: u64,
    /// Whom objects fight and what talent they use, from the last step's
    /// scripts (`GetAttemptedSpellTarget`).
    pub intents: &'a BTreeMap<u32, Intent>,
    /// Each seat's new answer this step, by seat: what it asks and the body
    /// it drives (`dialogue::Answer`).
    pub picks: &'a BTreeMap<u8, dialogue::Answer>,
    /// The host's answers to guests asking it into a conversation this step
    /// (`Action::Request`): the seat, the conversation and whether it
    /// joins it.
    pub requests: &'a [(u8, u32, bool)],
    /// The party is in combat (`world::InCombat`, what an exit's ready
    /// check reads).
    pub in_combat: bool,
    /// The party members a fight is near (`world::party::embattled`: a
    /// hostile one keeping the party in combat within its reach), by id.
    pub embattled: &'a [ObjectId],
    /// Players (by id) closing the party selection screen this step, with
    /// the companions they picked (`Action::ChooseParty`).
    pub chosen: &'a [(ObjectId, Option<[u8; 2]>)],
    /// Players (by id) travelling from the galaxy map this step, with the
    /// planet picked (`Action::Travel`).
    pub travels: &'a [(ObjectId, u8)],
    /// Players (by id) travelling from the galaxy map this step to a site of
    /// the star systems (`Action::TravelTo`).
    pub trips: &'a [(ObjectId, sim_core::InternId)],
    /// The star systems of the game and its mods (`Level::with_universe`).
    pub universe: &'a space_api::UniverseCatalog,
    /// The moves at the pazaak tables this step (`Action::Pazaak`), each
    /// with the body whose match it is.
    pub pazaak: &'a [(ObjectId, crate::pazaak::Move)],
    /// The asks to watch a match this step (`Action::Watch`, or a use of a
    /// body at a table), in seat order: the asking seat's body, and the
    /// body whose match it is (`u32::MAX`: stop watching).
    pub watches: &'a [(ObjectId, u32)],
    /// The seats holding a container open (`world::containers`), one bit a
    /// seat (`world::party::bit`): such a seat is busy, and joins no
    /// conversation by standing near it.
    pub looting: u64,
    /// The area's sound as scripts set it so far.
    pub area_sound: crate::snapshot::AreaSound,
    /// The screen's fade as scripts set it so far.
    pub fade: Option<crate::snapshot::Fade>,
    /// Where the engine's fade in at the module's beginning stands.
    pub world_fade_in: crate::snapshot::WorldFadeIn,
    /// Whether a way leads a character standing at the first place to the
    /// second (metres), through the doors as they stand (`walk::route`).
    /// With no character named, a way leads from a place to itself if a walk
    /// can begin there. Where that is false, no way leads from there at all.
    pub leads: &'a dyn Fn(Option<ObjectId>, [f32; 3], [f32; 3]) -> bool,
    /// Whether sight runs clear from the first place to the second
    /// (metres), through the doors as they stand.
    pub sees: &'a dyn Fn([f32; 3], [f32; 3]) -> bool,
    /// The walkable floor's height under a place (metres), if one is near.
    pub floor: &'a dyn Fn([f32; 3]) -> Option<f32>,
    /// Where a scripted move of a body standing at the first place to the
    /// second (metres) ends: the second place itself, or the walkable spot
    /// beside it when no floor lies under it (`walk::safe_spot`).
    pub spot: &'a dyn Fn([f32; 3], [f32; 3]) -> [f32; 3],
    /// Whether a body standing at the first place (soles, metres) walks
    /// straight to the second (`walk::straight`; TSL's `TestDirectLine`).
    pub walks: &'a dyn Fn([f32; 3], [f32; 3]) -> bool,
    /// What a mod answers to a condition of a conversation (its script's name). The second
    /// argument is the owner of the conversation and the character who talks with it. `None` when
    /// no mod answers it, so that the game's script does.
    pub asks: &'a dyn Fn(&str, [ObjectId; 2]) -> Option<bool>,
    /// The minigame in play and its rules, in a minigame's module.
    pub minigame: Option<(&'a crate::minigame::Course, &'a crate::minigame::Rules)>,
    /// Whether a conversation holds the world this step (S1,
    /// `world::scene::Held`).
    pub held: bool,
    /// Whether an active `[sim]` mod replaces `"decide.combat_ai"` (PR 5.1):
    /// when true, generic combat AI scripts queue their talents directly
    /// instead of leaving them to the game's real-time chooser
    /// (`Engine::leaves_talent_to_chooser`).
    pub combat_ai_replaced: bool,
    /// Who delivers a cast that a script or an item makes now. In Classic
    /// combat (an active `[sim]` mod replaces `"force.cast"`) it is the cast's
    /// own script, also while a conversation stops the world.
    pub delivery: CastDelivery,
    /// Whether the active level's navigation mesh carries off-mesh links
    /// (enabling height-aware move arrival on stacked storeys, Finding 22).
    pub has_nav_links: bool,
    /// Cell identity of the executing world (`CellId::ROOT` in `SingleCell`).
    pub cell_id: crate::CellId,
    /// Frozen Step 1 universe entity/party read view (`None` in `SingleCell` fast path).
    pub party_view: Option<&'a sim_world::UniversePartyView>,
    /// The vehicles of this cell. [`vehicles::NoVehicles`] is for a cell without any.
    pub vehicles: &'a dyn vehicles::Vehicles,
}

/// Area-of-effect origin carried by a [`Cast`] so `GetSpellSaveDC` asks the
/// creator's sheet while the creator still exists and falls back to
/// `stored_dc` once the creator is gone, and `ResistForce` uses `level`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaEffectCast {
    pub creator: ObjectId,
    pub stored_dc: i32,
    pub last_power: Option<u16>,
    pub level: u8,
}

/// Who finds the targets of a [`Cast`] and pushes them back. It is a real-time
/// delivery or the impact script itself. It decides what the script's
/// `GetFirstObjectInShape` and `EffectForcePushed` do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CastDelivery {
    /// Real-time combat. The delivery found the targets (`Cast::caught`) and
    /// pushed them. The script reads those targets, and its own push moves
    /// nobody.
    #[default]
    RealTime,
    /// Classic combat. Nothing was delivered. The script finds the
    /// creatures in its own shape (`script::shapes`), and its push knocks
    /// them back. The script of a thrown grenade does the same.
    Script,
}

/// A power cast this step (`world::powers`), for its impact script (I22
/// C10: JA delivers, KOTOR decides): the caster, the `spells.2da` row, the
/// one aimed at (`INVALID` for none), where (metres), and whom JA's
/// delivery caught (the impact's `GetFirst/NextObjectInShape`).
#[derive(Debug, Clone, PartialEq)]
pub struct Cast {
    pub caster: ObjectId,
    pub row: u16,
    pub target: ObjectId,
    pub at: [f32; 3],
    pub caught: Vec<ObjectId>,
    /// The caught a throw's delivery already rolled for, and whether each
    /// made its Reflex save (`world::powers`, QUIRKS.md Q-0734): none of
    /// them resisted the Force. The impact's own `ResistForce` and
    /// `ReflexSave` on one of them answer so instead of rolling again. Only
    /// the impact's own run reads it: code it defers rolls for itself
    /// (`Cast::deferred`), so it is never written to a snapshot.
    pub rolled: Vec<(ObjectId, bool)>,
    /// Whether this cast came from an item (`ResistForce` uses `2 * innate - 1`
    /// as caster level).
    pub from_item: bool,
    /// When this cast runs on behalf of an area effect, its creator, fallback
    /// DC, power row, and caster level.
    pub area_effect: Option<AreaEffectCast>,
    /// Who finds this cast's targets and pushes them back.
    pub delivery: CastDelivery,
}

impl Cast {
    /// The cast as code its impact defers carries it: without the
    /// delivery's rolls, which a snapshot does not keep.
    pub fn deferred(&self) -> Cast {
        Cast {
            rolled: Vec::new(),
            ..self.clone()
        }
    }

    /// Whether a push that this cast's script makes (`EffectForcePushed`,
    /// `EffectForcePushTargeted`) moves its target. It always does in Classic
    /// combat, where nothing else pushes ([`CastDelivery::Script`]). In
    /// real-time combat it does in a power that a mod added, unless the power
    /// has the shape of Force Push and `shapes` therefore pushes for it. The
    /// game's own powers and every item, such as a grenade, leave the push to
    /// Jedi Academy's delivery there.
    pub fn script_pushes(&self, shapes: &crate::combat::force::Shapes) -> bool {
        self.delivery == CastDelivery::Script
            || rules::rows::spells::added_by_mod(self.row)
                && !self.from_item
                && !shapes.is_throw(self.row)
    }

    /// The delivery's roll for `them`, if it made one: whether it saved.
    pub fn rolled_for(&self, them: ObjectId) -> Option<bool> {
        self.rolled
            .iter()
            .find(|(who, _)| *who == them)
            .map(|(_, saved)| *saved)
    }
}

/// An event `EventSpellCastAt` made, for `SignalEvent`: the caster, the
/// spell row, whether harmful.
pub type SpellEvent = (ObjectId, i32, bool);

/// The objects a `GetFirst…`/`GetNext…` pair walks, by (caller, kind),
/// and how far along: for one step's scripts.
pub(super) type Iterators = BTreeMap<(u32, u8), (Vec<ObjectId>, usize)>;

impl View<'_> {
    /// Whether this cell runs its first scripts over several steps.
    pub(crate) fn spreads_first_scripts(&self) -> bool {
        spreads_first_scripts(self.party_view, !self.seats.is_empty())
    }

    /// Whether `event` is a first script (`FIRST_SCRIPTS_PER_STEP`).
    fn is_first_script(&self, event: &Pending) -> bool {
        let hook = match event.caller {
            MODULE => Hook::ModuleLoad,
            _ => Hook::Spawn,
        };
        self.hook(event.caller, hook).as_deref() == Some(&event.script)
    }

    pub fn thing(&self, id: ObjectId) -> Option<&Thing> {
        let found = if self.thing_ids.len() == self.things.len() {
            self.thing_ids.binary_search(&id)
        } else {
            self.things.binary_search_by_key(&id, |thing| thing.id)
        };
        found.ok().map(|at| &self.things[at])
    }

    /// Where minigame thing `id` is (metres), if it is one
    /// (`crate::minigame::thing`).
    pub fn minigame_place(&self, id: ObjectId) -> Option<[f32; 3]> {
        let (course, rules) = self.minigame?;
        let run = course.run(crate::minigame::run(id.0)?)?;
        run.place(rules, crate::minigame::thing(id.0)?)
    }

    /// Object `index`'s facts (its instance's).
    pub fn object(&self, index: u32) -> Option<&ObjectData> {
        self.instances.get(index)
    }

    /// The facts of thing `id`, if it is an object of the area.
    pub fn facts(&self, id: ObjectId) -> Option<&ObjectData> {
        self.object(self.thing(id)?.index?)
    }

    /// Whether `id` is a companion a guest drives: a seat's but the first
    /// one's, and not that seat's own character.
    pub fn guest_companion(&self, table: &party::Party, id: ObjectId) -> bool {
        let driver = self.thing(id).and_then(|thing| thing.character?.driver);
        driver.is_some_and(|seat| seat != crate::world::LEADER_SEAT)
            && !self.is_main_character(table, id)
    }

    /// The bodies the seats act through (`seats`), for whether a
    /// conversation holds the world (`Talk::holds_world`).
    pub fn seat_bodies(&self) -> Vec<ObjectId> {
        self.seats.iter().map(|(_, body)| *body).collect()
    }

    /// The `appearance.2da` row of `id`'s body: the one a script changed it
    /// to (`ChangeObjectAppearance`), else a creature's template's, a
    /// player's persona's.
    pub fn appearance(&self, id: ObjectId) -> Option<u16> {
        let thing = self.thing(id);
        // Not a character: no script changed its body.
        let look = (thing.and_then(|thing| thing.character.as_ref()))
            .map_or(crate::combat::Look::default(), |c| c.look);
        let persona = thing.and_then(|thing| thing.persona.as_ref());
        body_row(look, self.facts(id), persona)
    }

    /// The script `id` runs for `hook`, if it names one: the module's, the
    /// area's, or a module object's.
    pub fn hook(&self, id: ObjectId, hook: Hook) -> Option<String> {
        let (holder, scripts): (_, &[(String, String)]) = match id {
            MODULE => (Holder::Module, &self.module.module_scripts),
            AREA => (Holder::Area, &self.module.area_scripts),
            _ => match self.facts(id) {
                Some(facts) => (Holder::Object(facts.kind), &facts.scripts),
                None => {
                    return (hook == Hook::Heartbeat
                        && self.thing(id).is_some_and(|t| t.character.is_some()))
                    .then(|| presentation::PC_HEARTBEAT.to_string());
                }
            },
        };
        hook.in_scripts(holder, scripts).map(str::to_string)
    }

    /// Where a cast that is made now is aimed at `thing` (metres). Both games
    /// aim it at an object's position, which is at a creature's feet. A
    /// real-time delivery starts from the middle of the body.
    fn aimed_at(&self, thing: &Thing) -> [f32; 3] {
        match self.delivery {
            CastDelivery::Script => thing.feet(),
            CastDelivery::RealTime => thing.position,
        }
    }

    /// Where `target` is: metres and facing.
    fn place(&self, target: Target) -> Option<([f32; 3], f32)> {
        match target {
            Target::Object(id) => (self.thing(id).map(|thing| (thing.position, thing.yaw)))
                .or_else(|| self.vehicle_place(id)),
            Target::Point(at, yaw) => Some((at, yaw)),
        }
    }

    /// Where vehicle `id` of this cell is (metres), and where its nose
    /// points (degrees).
    fn vehicle_place(&self, id: ObjectId) -> Option<([f32; 3], f32)> {
        (id != ObjectId::INVALID).then(|| self.vehicles.place(SimId(id.0)))?
    }

    /// Whether `id` is a vehicle that the scripts of this cell can read.
    fn is_vehicle(&self, id: ObjectId) -> bool {
        id != ObjectId::INVALID && self.vehicles.craft(SimId(id.0)).is_some()
    }

    /// Whether a player's body `who` stands close enough to strike the door
    /// or placeable `target` that a script's attack told it to strike
    /// (`Action::Attack`). That is within a conversation's range of it, the
    /// farthest the player may have chosen the reply that told it from. The
    /// sim never walks a player's body, so farther away the attack waits
    /// until the player walks up to the object.
    pub(crate) fn strikes_object(
        &self,
        who: &Thing,
        target: ObjectId,
        book: &rules::RuleBook,
    ) -> bool {
        self.place(Target::Object(target))
            .is_some_and(|(at, _)| flat(who.position, at) <= book.scripts.talk.conversation_range)
    }
}

/// What a step's scripts change in the world, for `world::scripts` to
/// apply after them, and where moving objects route next step.
#[derive(Debug, Clone, Default)]
pub struct Out {
    pub changes: Vec<Change>,
    /// What scripts tell players: one character's, or (none) every one.
    pub notices: Vec<(Option<ObjectId>, crate::notice::Notice)>,
    /// What the engine tells the mods (`events::announce`).
    pub told: Vec<crate::events::Told>,
    /// The screens of mods that scripts open or close (`OpenModScreen`).
    pub screens: Vec<sim_core::screens::ScreenRequest>,
    /// By object id (units).
    pub goals: BTreeMap<u32, Goal>,
    /// Whom objects fight for their scripts, by object id.
    pub intents: BTreeMap<u32, Intent>,
    /// The area's sound as this step's scripts left it, if they touched
    /// it.
    pub area_sound: Option<crate::snapshot::AreaSound>,
    /// The screen's fade this step's scripts last set, if they set one.
    pub fade: Option<crate::snapshot::Fade>,
    /// The engine's fade in at the module's beginning, if they moved it.
    pub world_fade_in: Option<crate::snapshot::WorldFadeIn>,
    /// The video effect as this step's scripts last left it, if they
    /// enabled (a `videoeffects.2da` row) or disabled (`None`) one.
    pub video_effect: Option<Option<u16>>,
    /// The module a script started, if one did (the last, if several).
    pub new_module: Option<NewModule>,
    /// What each character whose equipment changed this step wore before
    /// (slot, template), until `items::dress_changed` dresses it anew.
    pub worn_before: BTreeMap<u32, Vec<items::Worn>>,
    /// Objects scripts made this step, in the order they were made.
    pub made: Vec<Made>,
    /// Numbers those objects (`Out::number`).
    pub ids: sim_world::NextId,
    /// Semantic campaign-level mutations emitted during Step 2 for Step 3 merge (`B1`/`S1`).
    pub campaign_intents: Vec<sim_world::CampaignIntent>,
    /// Objects the executable deletes at once rather than as the step
    /// ends, so no script or conversation finds them for the rest of it
    /// (TSL's `RemoveNPCFromPartyToBase`: `CSWPartyTable::KillNPCObject`
    /// deletes the companion's creature then and there; a body the engine
    /// takes away after its death, `world::remains`). Their
    /// `Change::Destroy` takes them out of the world.
    pub deleted: Vec<ObjectId>,
    /// Objects a script's `DestroyObject` took away this step with no
    /// delay: they hear no more of the step's events (`Step::gone`). The
    /// engine's own take-aways (a sprung trap, a body's remains) are not
    /// here: a sprung trap's own script runs as it goes.
    pub destroyed: Vec<ObjectId>,
    /// The minigame as this step's scripts left it, once one changed it
    /// (`script::minigame`): what they read from then on.
    pub minigame: Option<crate::minigame::Course>,
    /// A script ended the game lost (`EndGame` with its death screen):
    /// the party's loss (`Snapshot::lost`).
    pub lost: bool,
    /// What this step's scripts told the party's status summary
    /// (`Progress::statuses`).
    pub statuses: Vec<crate::snapshot::StatusKind>,
    /// The feedback this step's scripts floated over objects (over whom,
    /// strref: `Progress::feedback`).
    pub feedback: Vec<(ObjectId, u32)>,
    /// The code `AssignCommand` handed out this step and not yet run, by
    /// its `Delayed::order` (`Step::run_assigned`).
    pub assigned: Vec<u64>,
    /// Mirrors `Change::Faction` entries pushed this step so `Out::faction`
    /// avoids scanning all of `self.changes` on the common path.
    pub(super) faction_overrides: Vec<(ObjectId, u8)>,
}

impl Out {
    /// Records a standard faction change for `who` in both `changes` and the
    /// fast lookup list.
    pub(super) fn set_faction(&mut self, who: ObjectId, faction: u8) {
        self.changes.push(Change::Faction { who, faction });
        self.faction_overrides.push((who, faction));
    }
    /// The id of one more object, or `None` when this world has none left.
    /// Take it before changing anything.
    pub(crate) fn number(&mut self) -> Option<ObjectId> {
        self.ids.take().map(|id| ObjectId(id.0))
    }

    /// The screen's fade as this step's scripts leave it so far.
    pub(super) fn fade(&self, view: &View) -> Option<crate::snapshot::Fade> {
        self.fade.or(view.fade)
    }

    /// Sets a fade from now, from as covered as the screen is (`Fade::set`).
    pub(super) fn set_fade(
        &mut self,
        view: &View,
        (wait, length): (f32, f32),
        colour: [f32; 3],
        out: bool,
    ) -> &mut crate::snapshot::Fade {
        let now = view.now_ms;
        let from = self.fade(view).map_or(0.0, |fade| fade.alpha(now));
        self.fade.insert(crate::snapshot::Fade::set(
            now, wait, length, colour, out, from,
        ))
    }

    /// Whether door or placeable `id` is locked as this step's scripts
    /// leave it so far (their `SetLocked` and finished lock actions over
    /// the step's view); `None` for what is neither. KOTOR's `SetLocked`
    /// sets the object's flag at once, so the same script reads it back:
    /// the Taris Sith base's cell panels (`tar09_wall1`…`5`) flip
    /// themselves and their neighbours, then free the Duros when all five
    /// read locked.
    pub(super) fn locked(&self, view: &View, id: ObjectId) -> Option<bool> {
        let now = view.thing(id)?.locked?;
        let set = last_change(&self.changes, |change| match *change {
            Change::Lock { door, locked } if door == id => Some(locked),
            _ => None,
        });
        Some(set.unwrap_or(now))
    }

    /// Character `id`'s standard faction as this step's scripts leave it so
    /// far (their `ChangeToStandardFaction` and by-faction moves over the
    /// step's view); `None` for what is not a character. KOTOR changes a
    /// creature's faction at once, so the same script's combat round reads
    /// it back: K1's `k_ptat_grifenemy` turns Griff hostile, then
    /// `DetermineCombatRound`'s `GetNearestCreature` looks for an enemy.
    /// A creature made earlier in the step stands up as the step's end puts
    /// it in (`world::scripts::apply`): its sheet's faction, moved by the
    /// step's joins, leaves and faction changes in the order the scripts
    /// made them.
    pub(super) fn faction(&self, view: &View, id: ObjectId) -> Option<u8> {
        let Some(thing) = view.thing(id) else {
            let made = self.made.iter().find(|made| made.id == id)?;
            if made.facts.kind != crate::module::ObjectKind::Creature {
                return None;
            }
            let set = (self.changes.iter())
                .fold(None, |faction, change| faction_step(faction, change, id));
            return Some(set.unwrap_or(made_sheet(made, &self.changes).faction));
        };
        let now = thing.character?.faction;
        let set = if self.faction_overrides.is_empty() {
            None
        } else {
            self.faction_overrides
                .iter()
                .rev()
                .find(|(who, _)| *who == id)
                .map(|(_, faction)| *faction)
        };
        Some(set.unwrap_or(now))
    }

    /// The module's fade in as this step's scripts leave it so far.
    pub(super) fn world_fade_in(&self, view: &View) -> crate::snapshot::WorldFadeIn {
        self.world_fade_in.unwrap_or(view.world_fade_in)
    }

    /// A conversation starts: the engine lifts a covering fade not locked,
    /// and the module's fade in held for it (`snapshot::WorldFadeIn`).
    pub(super) fn lift_fade(&mut self, view: &View) {
        use crate::snapshot::WorldFadeIn;
        self.fade = self.fade(view).map(|fade| fade.lifted(view.now_ms));
        if self.world_fade_in(view) == WorldFadeIn::AtDialog {
            self.world_fade_in = Some(WorldFadeIn::Done);
        }
    }

    /// A conversation is started, whatever it then shows: the module's
    /// fade in held for it (`HoldWorldFadeInForDialog`) goes on, and the
    /// covering fade lifts. Without a hold nothing changes.
    pub(super) fn release_held_fade(&mut self, view: &View) {
        if self.world_fade_in(view) == crate::snapshot::WorldFadeIn::AtDialog {
            self.lift_fade(view);
        }
    }
}

/// An object a script made (`CreateObject`, `SpawnAvailableNPC`): its id,
/// its template's facts, where (metres) facing `yaw` (degrees).
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub id: ObjectId,
    pub facts: Arc<ObjectData>,
    pub at: [f32; 3],
    pub yaw: f32,
    /// A companion the party table kept (`make_npc`): made as it was.
    pub kept: Option<party::Kept>,
    pub(crate) reach: crate::install::Reach,
}

/// What the latest of `changes` that `pick` answers for gives.
pub(crate) fn last_change<T>(
    changes: &[Change],
    pick: impl FnMut(&Change) -> Option<T>,
) -> Option<T> {
    changes.iter().rev().find_map(pick)
}

/// The sheet creature `made` stands up with: one a script set on it in the
/// step, else the one the party table kept for it, else its template's.
pub(crate) fn made_sheet(made: &Made, changes: &[Change]) -> crate::combat::Sheet {
    let set = last_change(changes, |change| match *change {
        Change::Sheet { who, sheet } if who == made.id => Some(sheet),
        _ => None,
    });
    set.unwrap_or_else(|| match made.kept {
        Some(kept) => kept.sheet,
        None => made
            .facts
            .sheet
            .unwrap_or_else(crate::combat::Sheet::commoner),
    })
}

/// Whether the object `made` starts hidden: the latest `EnableRendering` a
/// script called on it in the step that made it, or else its template's
/// `WillNotRender`. The object is put in the world after the step's changes,
/// so it would miss the change otherwise.
pub(crate) fn made_hidden(made: &Made, changes: &[Change]) -> bool {
    last_change(changes, |change| match *change {
        Change::Render { who, enabled } if who == made.id => Some(!enabled),
        _ => None,
    })
    .unwrap_or(made.facts.will_not_render)
}

/// A faction set at run time (`None`: the sheet's) after a creature joins
/// the party (`joins`) or leaves it. One joining takes the party's faction.
/// One leaving keeps a faction a script gave it (Mission and Zaalbar
/// turned hostile, then taken from the party, on the Unknown World's dark
/// way); only the party's own goes.
pub(crate) fn joined(faction: Option<u8>, joins: bool) -> Option<u8> {
    let party = crate::combat::sheet::factions::PLAYER;
    match faction {
        _ if joins => Some(party),
        Some(own) if own == party => None,
        kept => kept,
    }
}

/// Creature `id`'s run-time faction (`None`: the sheet's) after `change`:
/// a script's faction change, the party joined or left.
pub(crate) fn faction_step(faction: Option<u8>, change: &Change, id: ObjectId) -> Option<u8> {
    match *change {
        Change::Faction { who, faction } if who == id => Some(faction),
        Change::Join { who } if who == id => joined(faction, true),
        Change::Leave { who } if who == id => joined(faction, false),
        _ => faction,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Change {
    /// `who` picked a grenade with its button held: what it charged is
    /// dropped (`Pack::charge_off`).
    DropCharge { who: ObjectId },
    /// Put `who` at `to` (metres), facing `yaw`.
    Jump {
        who: ObjectId,
        to: [f32; 3],
        yaw: f32,
        /// Whether a script asked for it (`JumpToObject`, `JumpToLocation`).
        /// Both games put such a jump at the front of the queue, so clearing
        /// the queue later in the step calls it off (`Engine::clear_all`).
        queued: bool,
    },
    /// Show or hide `who` (`EnableRendering`).
    Render { who: ObjectId, enabled: bool },
    /// `by` opens or closes a door.
    Door {
        door: ObjectId,
        open: bool,
        by: ObjectId,
    },
    /// Lock or unlock a door or placeable (`SetLocked`, the lock actions).
    Lock { door: ObjectId, locked: bool },
    /// Show or hide a waypoint's note on the map (`SetMapPinEnabled`).
    MapPin { pin: ObjectId, enabled: bool },
    /// Explore the area's map (`ExploreAreaForPlayer`, `RevealMap`).
    Reveal(crate::fog::Reveal),
    /// Set a trap's bits (`snapshot::trap`).
    Trap { object: ObjectId, bits: u8 },
    /// Turn `who` to `yaw` (degrees).
    Face { who: ObjectId, yaw: f32 },
    /// Put a vehicle next to the player who asked for it.
    CallVehicle(crate::world::craft_spawn::Called),
    /// Give the vehicle that a player's character sits in other parts.
    Refit(crate::world::craft_spawn::Refitted),
    /// Create, change or command a vehicle (`script::vehicles`). It waits
    /// for the requests of the mods, which are carried out at the end of the
    /// step.
    Craft(sim_core::craft::CraftRequest),
    /// Stop `who` where it stands: what was left of its run is gone, so it
    /// does not slide on (a mine being set, `world::traps`).
    Halt { who: ObjectId },
    /// `who` takes the first seat's view as it was (`view`, degrees) and
    /// its commands from `angles` on: the body a new party leader leads
    /// with, so the camera keeps its way (`world::scripts`).
    TakeView {
        who: ObjectId,
        angles: [i16; 3],
        view: [f32; 3],
    },
    /// `who` plays an `ANIMATION_…` constant for `ms` (`u32::MAX`: until
    /// stopped), from now.
    Animate {
        who: ObjectId,
        play: (u16, u32),
        origin: crate::combat::idle::ActingOrigin,
    },
    /// As `Animate`, but a body already playing that clip goes on with it.
    KeepAnimating { who: ObjectId, play: (u16, u32) },
    /// Conversation `talk`'s line has `who` play a gesture for `ms`
    /// (`u32::MAX`: a loop, until a line ends it), over what it played
    /// (`combat::gesture`, `Fighter::gesture`).
    Gesture {
        who: ObjectId,
        play: (u16, u32),
        talk: u32,
    },
    /// `who`'s looping gesture `animation` ends, its line gone: the body
    /// goes back to what the gesture went over (`Fighter::end_gesture`). A
    /// script's loop is no gesture and goes on.
    StopAnimating { who: ObjectId, animation: u16 },
    /// `who` stands up from any loop it sits or meditates in as a player
    /// starts a conversation with it, unless it lies down or is stunned or
    /// dead (`Fighter::debilitated`): its gesture is forgotten too.
    ResetDialogPose { who: ObjectId, keep_posture: bool },
    /// `who` struck by a scene's shot that landed without its bolt, its
    /// answer row `row` (`effects::blows::struck`).
    Struck { who: ObjectId, row: u16 },
    /// `who`'s actions cleared (`ClearAllActions`): what it plays stops,
    /// and so does its chase of a foe out of sight, the mind's stand-in
    /// for KOTOR's attack still in the queue.
    Clear { who: ObjectId },
    /// A move of `who`'s begun (`Action::Move`, `anew`): its walk is a new
    /// one, its bumps and stalls counted afresh, as KOTOR's walker paths
    /// each move anew; or a forced move's walk taken up again: its bumps
    /// counted afresh. An animation looping on until something else plays
    /// (`u32::MAX`) ends.
    Walk { who: ObjectId, anew: bool },
    /// A sound object started, stopped (`snapshot::sound::*`) or its
    /// volume set (1 + 0..=127).
    Sound {
        object: ObjectId,
        state: Option<u8>,
        volume: Option<u8>,
        pitch: Option<u16>,
        /// Started (`SoundObjectPlay`): from its first sound, at once.
        play: bool,
        /// Stopped over this long (ms; `SoundObjectFadeAndStop`), or at once.
        fade: Option<u16>,
    },
    /// `who` joins the party: it follows and fights for the first seat.
    Join { who: ObjectId },
    /// `who` leaves the party: it fights for itself again.
    Leave { who: ObjectId },
    /// `DestroyObject` on a thing: it leaves the world after `ms`, drawn
    /// going as `going` says (none: not drawn after).
    Destroy {
        who: ObjectId,
        ms: u32,
        going: Option<crate::snapshot::Going>,
    },
    /// `who`'s sheet as its equipment now dresses it (`script::items`),
    /// or as a script set its flags (`SetMinOneHP`).
    Sheet {
        who: ObjectId,
        sheet: crate::combat::Sheet,
    },
    /// `who`'s sheet with the items it may use as its holder's goods have
    /// them (`world::item_uses`), and its uses not yet taken from them.
    Usable {
        who: ObjectId,
        sheet: crate::combat::Sheet,
        used: [u8; crate::combat::items::KINDS],
    },
    /// `who` fights for standard faction `faction` from now
    /// (`ChangeToStandardFaction`).
    Faction { who: ObjectId, faction: u8 },
    /// `who`'s hit points set to `hp` (whole), at most its most
    /// (`SetMaxHitPoints` makes it whole at its new most).
    HitPoints { who: ObjectId, hp: u16 },
    /// `who` took a level, its sheet `before` it and `after`: its hit points
    /// whole at its new most, its Force points up by what their most rose
    /// (both games' `CSWSCreatureStats::LevelUp`; `script::levelling`).
    Levelled {
        who: ObjectId,
        before: crate::combat::Sheet,
        after: crate::combat::Sheet,
    },
    /// `who`'s hit points and Force points full at the most `sheet` gives
    /// it (the Debug Mode terminal's rebuild and restore,
    /// `world::arena::edits`).
    Whole {
        who: ObjectId,
        sheet: crate::combat::Sheet,
    },
    /// `who` leaves combat: no one to fight, out of it from now
    /// (`CancelCombat`).
    CancelCombat { who: ObjectId },
    /// `who`, a hostile held by a conversation (`dialogue::pass`), fights
    /// no one: no target kept and out of combat from now, its blade as it
    /// was (a conversation puts out no saber).
    Disengage { who: ObjectId },
    /// `who` attacks a target in its reach with a blade or fists, uses a
    /// feat on one, or begins using a talent on itself: in combat from now,
    /// as after a blow (`script::actions`, attack and talent).
    InCombat { who: ObjectId },
    /// `who` in TSL's fake combat (`on`, unless it fights for real) or out
    /// of it (`SetFakeCombatState`, `combat::Fighter::fake_until`).
    FakeCombat { who: ObjectId, on: bool },
    /// `who` flourishes its weapon (`CreatureFlourishWeapon`): lit, in fake
    /// combat for 8 s.
    Flourish { who: ObjectId },
    /// `who`'s lightsaber lit or put out by a script
    /// (`SetLightsaberPowered`), held lit until a script lets go, or by a
    /// scene's blow, lit as in a fight (`combat::Sheath`).
    SaberPower { who: ObjectId, on: bool, held: bool },
    /// Holds `who`'s equipped weapon in hand during a conversation
    /// (`combat::Sheath::Lit`) without changing `saber.on` or blocking
    /// `light_cutscene_sabers`.
    HoldWeapon { who: ObjectId },
    /// `who` used an item of `spells.2da` row `row` on itself that an item
    /// button takes (Use Item, an item talent; `script::items`): its fighter
    /// takes it as that button's press would (`combat::items::Pack::queued`).
    UseItem { who: ObjectId, row: u16 },
    /// `who` cast the spell of `spells.2da` row `row` from an item on
    /// another (`script::items`): its fighter keeps when, as its last use
    /// (`combat::items::Pack::last`), so that its next waits out the round.
    ItemCast { who: ObjectId, row: u16 },
    /// A player swapped `who`'s weapon sets (`Action::SwitchWeapons`): in a
    /// fight its weapon waits `combat::SWAP_MS` after what it was doing.
    Swapped { who: ObjectId },
    /// `who`'s weapon sets were exchanged, by anyone (`State::switch_weapons`):
    /// its mind may choose the feat line of the new weapon at once
    /// (`Mind::feat_at` cleared).
    WeaponSetsSwitched { who: ObjectId },
    /// A conversation began around `around`: its PC, or the body whose use
    /// started it; or the host joined one, around its owner (R5). Those
    /// `who` names, far off, come to it
    /// (`world::coop_talk::gather`).
    Gather { around: ObjectId, who: Gathered },
    /// `who` holds its hand out for `ms` from now: a script's cast
    /// (`Action::Cast`), with the hand every power here shows.
    Hand { who: ObjectId, ms: u32 },
    /// `who` pays `cost` (hundredths of FP, `engine::cast_cost`) as a cast
    /// landing does (`combat::effects::charge`: Force Body's share, and as
    /// much from its health, what it lacks forgiven).
    Pay { who: ObjectId, cost: i32 },
    /// `who`'s stealth mode turned on or off (`ActionUseSkill`).
    Stealth { who: ObjectId, on: bool },
    /// `who`'s body as scripts made it for good (`combat::Look`:
    /// `ChangeObjectAppearance`, `DuplicateHeadAppearance`).
    Look {
        who: ObjectId,
        look: crate::combat::Look,
    },
    /// A sound object moved to `to` (metres; `SoundObjectSetPosition`).
    Place { object: ObjectId, to: [f32; 3] },
    /// `who` out of stealth mode (a conversation began with it).
    Unstealth { who: ObjectId },
}

/// Who a conversation brings to it as it begins (`Change::Gather`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gathered {
    /// A player's own conversation, its listener seat `.0`'s body (R1):
    /// the companions following that seat that no seat drives, as KOTOR's
    /// party comes to its leader's, and that seat's own character (the
    /// host's, while it leads through a companion). A guest's brings
    /// nobody.
    Companions(u8),
    /// Every party member, the seats' bodies too: a party conversation.
    Everyone,
}

impl Change {
    /// `who` taken away at once, unfaded.
    pub fn destroy(who: ObjectId) -> Self {
        Change::Destroy {
            who,
            ms: 0,
            going: None,
        }
    }

    /// `who`, of `kind`, taken away now, fading as `DestroyObject` fades
    /// one.
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    pub fn fade_away(who: ObjectId, kind: Option<ObjectKind>) -> Self {
        Self::fade_away_with_rules(who, kind, &rules::DEFAULTS)
    }

    /// [`Self::fade_away`] reading a live [`rules::RuleBook`].
    pub fn fade_away_with_rules(
        who: ObjectId,
        kind: Option<ObjectKind>,
        book: &rules::RuleBook,
    ) -> Self {
        Change::Destroy {
            who,
            ms: 0,
            going: engine::destroy_going(kind, false, 0.0, book),
        }
    }
}

/// `StartNewModule`: the party goes to `module`, arriving at the door or
/// waypoint tagged `tag` (empty: the module's entry); `by` asked.
#[derive(Debug, Clone, PartialEq)]
pub struct NewModule {
    pub by: ObjectId,
    pub module: String,
    pub tag: String,
}

impl Out {
    /// `who`'s sheet as this step's scripts leave it: the last one they
    /// set, else `worn` (the sheet its items make it).
    pub(super) fn sheet(&self, who: ObjectId, worn: crate::combat::Sheet) -> crate::combat::Sheet {
        self.changes
            .iter()
            .rev()
            .find_map(|change| match change {
                Change::Sheet { who: of, sheet } if *of == who => Some(*sheet),
                _ => None,
            })
            .unwrap_or(worn)
    }
}

/// What scripts did, for reports (not state: nothing reads it back).
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Scripts run from their start, and deferred blocks run, by script.
    pub runs: BTreeMap<String, usize>,
    pub deferred: BTreeMap<String, usize>,
    /// Calls by routine: bound, and gaps.
    pub calls: BTreeMap<String, usize>,
    pub gaps: BTreeMap<String, usize>,
    /// Actions completed, by kind.
    pub actions: BTreeMap<&'static str, usize>,
    pub faults: Vec<String>,
    /// Runs stopped at the instruction limit, as KOTOR's machine stops
    /// them: the games' own endless loops, not ours.
    pub runaways: Vec<String>,
    /// Runs stopped at a routine's argument of the wrong type, as KOTOR's
    /// machine stops them (`vm::Fault::Argument`): the games' own errors.
    pub aborted: Vec<String>,
    /// Scripts named to run that the library does not have, by times
    /// named: nothing runs (the games ship hooks naming scripts they lack).
    pub missing: BTreeMap<String, usize>,
    pub instructions: usize,
    /// Conversations' lines, offers, picks and ends, and the journal's
    /// updates, in order (I18, I19).
    pub talk: Vec<dialogue::Line>,
    /// One line a run and a call (`first_lines`, `trace_lines`).
    trace: trace_log::TraceLog,
    /// Every script jump, where it was asked and where it landed
    /// (`kjk dialogue check`).
    #[cfg(feature = "probes")]
    pub jumps: Vec<Jumped>,
    /// Every script move as it ended (`kjk dialogue check`).
    #[cfg(feature = "probes")]
    pub moves: Vec<Moved>,
    /// Live per-move counters for each scripted `Action::Move` under way,
    /// keyed by mover id (`world::scripts::MoveMeter`).
    #[cfg(feature = "probes")]
    pub active_moves: BTreeMap<u32, MoveStats>,
    /// The objects a conversation's script gave actions to, and when (sim
    /// ms): the ones it directs (`kjk dialogue check`).
    #[cfg(feature = "probes")]
    pub directed: Vec<(ObjectId, u64)>,
    /// Every effect as it took hold, in order (`kjk dialogue check`).
    #[cfg(feature = "probes")]
    pub took: Vec<Took>,
}

/// An effect taking hold: when (sim ms), on whom, by whom, its name, the
/// `visualeffects.2da` rows it shows, and the place it was put, if at one.
#[cfg(feature = "probes")]
#[derive(Debug, Clone, PartialEq)]
pub struct Took {
    pub ms: u64,
    pub target: ObjectId,
    pub by: ObjectId,
    pub effect: String,
    pub death: bool,
    pub visuals: Vec<u16>,
    pub at: Option<[f32; 3]>,
    /// A spell's impact (a power, a grenade), not a script's own.
    pub cast: bool,
}

/// A script's jump as it came out: when (sim ms), who, its mark (metres,
/// the soles), where the body stood (its soles), where it landed (its
/// soles; none: no free place, no jump), and the body nearest the mark that
/// took the place (none: the floor at the mark itself was not free).
#[cfg(feature = "probes")]
#[derive(Debug, Clone, PartialEq)]
pub struct Jumped {
    pub ms: u64,
    pub who: ObjectId,
    pub mark: [f32; 3],
    pub from: [f32; 3],
    /// Whether the walkmesh lies under the mark (one off it lands on the
    /// nearest ring place on it, as the executables' search puts it).
    pub on_mesh: bool,
    pub landed: Option<[f32; 3]>,
    pub displaced_by: Option<u32>,
}

/// Live per-move counters accumulated while a scripted `Action::Move` is
/// running (`Moved`).
#[cfg(feature = "probes")]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MoveStats {
    pub initialized: bool,
    pub route_mm: u32,
    pub expected_ms: u32,
    pub walked_m: f64,
    pub replans: u16,
    pub bumps: u16,
    pub pushes: u16,
    pub stand_ticks: u16,
    pub door_ticks: u16,
    pub fallback_ticks: u16,
    pub slide_ticks: u16,
    pub pass_ticks: u16,
    pub solid_ticks: u16,
}

/// A script move as it ended: who, when it began and ended (sim ms), how,
/// where the body stood then and where it was sent (its origin's, units),
/// whether it was a party member while a conversation held the world
/// (it opens no door, S4), and its per-move report card.
#[cfg(feature = "probes")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    pub who: ObjectId,
    pub from_ms: u64,
    pub to_ms: u64,
    pub ended: Ended,
    pub at: [f32; 3],
    pub to: [f32; 3],
    pub held_party: bool,
    pub route_mm: u32,
    pub walked_mm: u32,
    pub expected_ms: u32,
    pub replans: u16,
    pub bumps: u16,
    pub pushes: u16,
    pub stand_ticks: u16,
    pub door_ticks: u16,
    pub fallback_ticks: u16,
    pub slide_ticks: u16,
    pub pass_ticks: u16,
    pub solid_ticks: u16,
    pub end_gap_mm: u32,
}

/// How a script move ended: there; beside an unpushable body near a
/// non-trigger mark; no way leading there; its walk given up short of it;
/// or, forced, jumped there at its timeout, its walk held (`TimedOut`) or
/// still carrying it on (`TimedOutWalking`: the script's timeout is shorter
/// than the walk, as KOTOR's walkways make a long leg's, and the jump is
/// the script's own plan).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Arrived,
    ArrivedBeside,
    NoWay,
    GaveUp,
    TimedOut,
    TimedOutWalking,
}

impl Report {
    /// `script`'s program, or none: then it is counted missing.
    fn program<'a>(&mut self, library: &'a Library, script: &str) -> Option<&'a Program> {
        let program = library.program(script);
        if program.is_none() {
            self.line(format!("missing {script}: nothing runs"));
            *self.missing.entry(key(script)).or_insert(0) += 1;
        }
        program
    }

    /// Keeps only the newest `most` entries of each list.
    pub(crate) fn keep_newest(&mut self, most: usize) {
        fn cut<T>(list: &mut Vec<T>, most: usize) {
            list.drain(..list.len().saturating_sub(most));
        }
        for list in [&mut self.faults, &mut self.runaways, &mut self.aborted] {
            cut(list, most);
        }
        cut(&mut self.talk, most);
        #[cfg(feature = "probes")]
        {
            cut(&mut self.jumps, most);
            cut(&mut self.moves, most);
            cut(&mut self.directed, most);
            cut(&mut self.took, most);
        }
    }

    /// Adds a line of text to the trace.
    pub(crate) fn line(&mut self, text: String) {
        self.trace.text(&text);
    }

    /// The trace's first lines, as many as `most`.
    pub fn first_lines(&self, most: usize) -> Vec<String> {
        self.trace.first_lines(most)
    }

    /// The trace kept: its first lines, how many were dropped, its last.
    pub fn trace_lines(&self) -> Vec<String> {
        let mut lines = self.first_lines(usize::MAX);
        if self.trace_dropped() > 0 {
            lines.push(format!("… {} lines dropped …", self.trace_dropped()));
        }
        lines.extend(self.trace.last_lines());
        lines
    }

    /// How many lines the trace dropped between its first and its last.
    pub fn trace_dropped(&self) -> usize {
        self.trace.dropped()
    }
}

/// An event's facts for its script (`Pending`'s, or none).
#[derive(Debug, Clone, Default)]
pub(super) struct Event {
    pub entering: Option<ObjectId>,
    pub number: i32,
    /// `ExecuteScript`'s `nScriptVar` (`GetRunScriptVar`).
    pub script_var: i32,
    /// A conversation script's parameters (TSL's `GetScriptParameter`).
    pub params: Option<Arc<fmt_odyssey::dlg::Call>>,
    /// The creature whose own AI this run is (`engine::own_ai`), carried
    /// into what it executes and the code it defers, assigns or queues for
    /// itself (`Delayed::ai`, `Action::Code`): K1's `k_ai_master` attacks
    /// through deferred code, which steered a guest's companion into the
    /// fight while its seat played it.
    pub ai: Option<ObjectId>,
    /// The name of the script that began the creature's own AI run
    /// (`ai`). For an event on one of its hooks it is the hook's script,
    /// such as `k_def_combend01`. A script that this run executes keeps the
    /// name. For deferred code it is the script the code was written in,
    /// because a deferral keeps no more than that. `run_as` fills it in.
    pub ai_script: Option<String>,
    /// The companion a guest drives whose own act raised the event
    /// (`Pending::leads`): this run, and what it executes, see it lead the
    /// party, as KOTOR's scripts see the character its player controls
    /// (`Engine::leading`); deferred code is not followed. The Endar
    /// Spire's first door opens for Trask leading (`k_pend_door01`), so
    /// for Trask a guest plays too.
    pub leads: Option<ObjectId>,
    /// The companion a guest drives coming into or leaving the trigger or
    /// encounter whose `OnEnter` or `OnExit` this is: a PC to this run and
    /// what it executes (`GetIsPC`), as a guest's own character is, without
    /// leading the party; deferred code is not followed. KOTOR's player is
    /// the body it controls, companion or not: Taris's Sith base opens for
    /// T3-M4 coming up to it (`k_ptar_openbase`), the Leviathan's cells
    /// destroy the companions that come in that no player controls
    /// (`k_plev_killparty`).
    pub guest: Option<ObjectId>,
    /// The body whose use raised it (`Pending::asker`), carried into what
    /// it executes: a conversation it starts is that body's (R1).
    pub asker: Option<ObjectId>,
    /// The conversation whose script deferred the code running
    /// (`Delayed::talk`).
    pub talk: Option<u32>,
    /// The trigger whose `OnEnter` set this run going (`Cue`), carried into
    /// what it executes, defers and assigns, and the conversations those
    /// start.
    pub cue: Option<Cue>,
    /// The minigame run whose thing's code deferred or assigned the code
    /// running (`Delayed::run`), carried into what it executes: it is that
    /// run's still (its globals, its finish; M10).
    pub run: Option<u8>,
}

/// A trigger's `OnEnter` run for the body entering it: what a run it set
/// going, its deferred and assigned code and the conversations they start,
/// stem from. Only reported (`dialogue::Line::Cued`): the harness meets a
/// `to` a trigger whose own scene the player set off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cue {
    pub trigger: ObjectId,
    pub entering: ObjectId,
}

/// A step's scripts: the library, the world as they read it, and what
/// they keep and change.
struct Step<'a> {
    library: &'a Library,
    view: &'a View<'a>,
    state: &'a mut State,
    rng: &'a mut SimRng,
    report: &'a mut Report,
    out: &'a mut Out,
    book: &'a rules::RuleBook,
    iterators: Iterators,
    runs: usize,
    /// Whether first scripts are left for the next steps
    /// (`FIRST_SCRIPTS_PER_STEP`). Deferred code, action queues, conversations
    /// and the status summary then wait too, because they come after them.
    first_scripts_wait: bool,
    /// The seats whose Leave stopped their watching this step (R9a,
    /// `pazaak::asked_to_watch`): spent, it leaves no conversation.
    left_watching: Vec<u8>,
}

impl<'a> Step<'a> {
    fn new(
        (library, view, book): (&'a Library, &'a View<'a>, &'a rules::RuleBook),
        state: &'a mut State,
        rng: &'a mut SimRng,
        report: &'a mut Report,
        out: &'a mut Out,
    ) -> Self {
        Self {
            library,
            view,
            state,
            rng,
            report,
            out,
            book,
            iterators: Iterators::new(),
            runs: 0,
            first_scripts_wait: false,
            left_watching: Vec::new(),
        }
    }
}

impl Step<'_> {
    /// `who` was an object and is gone (destroyed): what it had waiting,
    /// its delayed commands and the events sent it, goes with it, as in
    /// KOTOR (Korriban's academy, its students destroyed with their AI's
    /// commands still due). The module, the area, a minigame's things (ids
    /// from `MODULE` on), items and one made this step are no such object.
    /// One a script of this step destroyed at once (`Out::destroyed`,
    /// `Out::deleted`) is gone already, for the rest of the step: KOTOR's
    /// `DestroyObject` takes it out before the next event is dispatched, so
    /// a trigger that destroys itself on its first enter hears no second
    /// one, however many bodies stepped in together (Anchorhead's
    /// `k_ptat_gandatalk` in co-op, issue 126) [verify the exe's order of a
    /// pending destroy against queued enters]. Its delayed code already due
    /// then runs still (`step`'s loop over the due).
    fn gone(&self, who: ObjectId) -> bool {
        who.0 < MODULE.0
            && (self.out.destroyed.contains(&who)
                || self.out.deleted.contains(&who)
                || self.view.thing(who).is_none()
                    && !self.state.items.contains_key(&who.0)
                    && !self.out.made.iter().any(|made| made.id == who)
                    && !self.view.is_vehicle(who))
    }

    /// Whether any non-AI story work is still queued to run (delayed commands,
    /// pending scripts, or queued conversations / story code actions), so an
    /// unlocked covering fade may still be lifted by it.
    pub(super) fn story_work_pending(&self) -> bool {
        self.state.pending.iter().any(|p| !p.ai)
            || self.state.delayed.iter().any(|d| !d.ai)
            || self.state.actions.values().any(|queue| {
                queue.iter().any(|queued| {
                    matches!(
                        queued.action,
                        Action::Converse { .. } | Action::Code { ai: false, .. }
                    )
                })
            })
    }

    /// A player closed the party selection screen (`View::chosen`): the
    /// forced companions and those picked make the party, each on its
    /// creature here if it stands, else made beside the player; the others
    /// leave and go, as the screen sends them away. The screen's script,
    /// for the player, if it names one, reads `party::ACCEPTED`, or
    /// `party::CANCELLED` when the player backed out. A choice that would
    /// send away a companion another player is busy with is refused, the
    /// screen kept open (R11).
    fn choose_party(&mut self) -> Option<Pending> {
        let &(player, picks) = self
            .view
            .chosen
            .iter()
            .find(|(player, _)| self.view.party.first() == Some(player))?;
        let scripted = self.state.party.selection.is_some();
        let selection = match self.state.party.selection.take() {
            Some(selection) => selection,
            // The screen opened in play changes the party where KOTOR 2's
            // executable lets it (`party_refusal`), and runs no script.
            None if picks.is_some() && party_refusal(self.view, self.state, player).is_none() => {
                party::Selection::in_play()
            }
            None => return None,
        };
        // Backed out of: the party unchanged, its script told so. A screen
        // whose script allowed no backing out stays open.
        let Some(picks) = picks else {
            if !selection.cancel {
                self.state.party.selection = Some(selection);
                return None;
            }
            return (!selection.exit.is_empty()).then(|| Pending {
                script_var: party::CANCELLED,
                ..Pending::new(&selection.exit, player)
            });
        };
        let wanted = self.state.party.chosen(&selection, &picks);
        if let Some(busy) = self.busy_benched(&wanted) {
            if scripted {
                self.state.party.selection = Some(selection);
            }
            let said = crate::notice::Notice::Said(format!("{busy} is busy."));
            self.out.notices.push((Some(player), said));
            return None;
        }
        for npc in self.state.party.members.clone() {
            if !wanted.contains(&npc) {
                self.dismiss_member(npc);
            }
        }
        let (at, yaw) = self
            .view
            .thing(player)
            .map_or(([0.0; 3], 0.0), |thing| (thing.position, thing.yaw));
        for (n, npc) in wanted.iter().enumerate() {
            let Some(slot) = self.state.party.available.get(npc) else {
                continue;
            };
            // A downed member keeps its body: never a second from its
            // template.
            let standing = slot.object.map(ObjectId).filter(|id| {
                self.view.thing(*id).is_some_and(|t| {
                    t.hp.is_none_or(|(hp, _)| hp > 0) || t.character.is_some_and(|c| c.downed)
                })
            });
            // A member whose creature is gone joins again on the one made.
            if standing.is_none() {
                self.state.party.leave(*npc);
            }
            let who = match standing {
                Some(id) => Some(id),
                None => {
                    // A step to the player's left, then right.
                    let step = self.book.scripts.moves.beside_m;
                    let side = if n == 0 { step } else { -step };
                    make_npc(
                        self.library,
                        self.view,
                        self.state,
                        self.out,
                        *npc,
                        beside(at, yaw, side),
                        yaw,
                    )
                }
            };
            if let Some(who) = who
                && !self.state.party.has(*npc)
                && self.state.party.join(*npc, who.0)
            {
                self.state.takes_in(self.library.items(), who.0);
                self.out.changes.push(Change::Join { who });
                influence::follow(self.library, self.view, self.state, self.out, who);
                puppet_joins(self.library, self.view, self.state, self.out, *npc, who);
            }
        }
        (!selection.exit.is_empty()).then(|| Pending {
            script_var: party::ACCEPTED,
            ..Pending::new(&selection.exit, player)
        })
    }

    /// The name of a member leaving the party for `wanted` whom a seat
    /// drives while it stands in a conversation, trades or plays a match
    /// (R11), if any.
    fn busy_benched(&self, wanted: &[u8]) -> Option<String> {
        let (view, state) = (self.view, &*self.state);
        let busy = |body: ObjectId| {
            state.talk.holding(body).is_some()
                || state.trades.contains_key(&body.0)
                || state.plays_pazaak(body)
        };
        state
            .party
            .members
            .iter()
            .filter(|npc| !wanted.contains(npc))
            .filter_map(|npc| state.party.available.get(npc)?.object.map(ObjectId))
            .find(|body| view.seat_of(*body).is_some() && busy(*body))
            .map(|body| {
                let facts = view.facts(body);
                facts.map_or_else(String::new, |facts| facts.name.clone())
            })
    }

    /// Benches companion `npc`: keeps its state, takes it out of the party
    /// (along with its puppet), clears `slot.object` unless the first seat is
    /// switched to it, moves unequipped items it carries to the party
    /// inventory, and destroys its creature in the world.
    fn dismiss_member(&mut self, npc: u8) {
        keep_npc(self.view, self.state, self.out, npc);
        let Some(who) = self.state.party.leave(npc).map(ObjectId) else {
            return;
        };
        self.out.changes.push(Change::Leave { who });
        puppet_leaves(self.view, self.state, self.out, npc, self.book);
        if self.view.module.game == engine::TSL {
            let after = self.state.applied.len() as u32;
            self.state.removed.push((who.0, None, after));
        }
        if self.state.party.switched == Some(npc) {
            return;
        }
        if let Some(slot) = self.state.party.available.get_mut(&npc) {
            slot.object = None;
        }
        let carried: Vec<u32> = self
            .state
            .items
            .held_by(who.0)
            .filter(|(_, held)| held.slot.is_none())
            .map(|(item, _)| item)
            .collect();
        for item in carried {
            self.state
                .carry(self.out, ObjectId(item), crate::inventory::PARTY);
        }
        if self.view.thing(who).is_some() {
            self.out.deleted.push(who);
            self.out.changes.push(Change::destroy(who));
        }
    }

    /// Makes the creatures of a mod's encounter, each at a random place around `near`, and
    /// notes whose they are.
    fn encounter(&mut self, near: ObjectId, asked: &calls::Encounter) {
        let Some(from) = self.view.thing(near).map(|thing| thing.position) else {
            return;
        };
        for (template, count) in &asked.creatures {
            for _ in 0..*count {
                let at = force::random_destination_with_rules(
                    from,
                    asked.range_m as i32,
                    &mut |below| self.rng.below(below),
                    (self.view.floor, self.view.walks),
                    self.book,
                );
                // They look at the character that they appear around.
                let yaw = collision::trig::atan2_deg(from[1] - at[1], from[0] - at[0]);
                let made = make(self.library, self.state, self.out, template, at, yaw);
                match made {
                    Some(made) => {
                        let of = asked.mod_id.clone();
                        self.state.mods.made.insert(made.0, of);
                    }
                    None => (self.report).line(format!("{}: {template} not made", asked.mod_id)),
                }
            }
        }
    }

    /// Runs `script` for `caller` from its start (`None`) or deferred code;
    /// the int it returns, if it ran to its end with one.
    fn run(
        &mut self,
        script: &str,
        caller: ObjectId,
        event: Event,
        code: Option<&Deferred>,
    ) -> Option<i32> {
        self.run_as(script, caller, event, code, None)
    }

    /// `run`, as a cast's impact (`spell`) if one.
    fn run_as(
        &mut self,
        script: &str,
        caller: ObjectId,
        event: Event,
        code: Option<&Deferred>,
        spell: Option<&Cast>,
    ) -> Option<i32> {
        if let Some(npc) = calls::dismissed(script) {
            self.runs += 1;
            *self.report.runs.entry(script.to_string()).or_insert(0) += 1;
            self.dismiss_member(npc);
            return None;
        }
        if let Some(asked) = calls::encountered(script) {
            self.runs += 1;
            *self.report.runs.entry(script.to_string()).or_insert(0) += 1;
            self.encounter(caller, &asked);
            return None;
        }
        // Calls a tool queued in a save (`calls::QUEUED`): their program
        // assembled from this level's catalogue, as often as they run.
        let routines = self.library.routines();
        let queued = calls::read(script, routines.catalog()).map(|read| read.map(Program::new));
        let program = match &queued {
            Some(Ok(program)) => program,
            Some(Err(why)) => {
                self.report.line(format!("{script}: {why}"));
                return None;
            }
            None => self.report.program(self.library, script)?,
        };
        self.runs += 1;
        let counts = if code.is_some() {
            &mut self.report.deferred
        } else {
            &mut self.report.runs
        };
        engine::counted(counts, script);
        let ai_script =
            (event.ai).map(|_| (event.ai_script.clone()).unwrap_or_else(|| script.to_string()));
        let event = Event { ai_script, ..event };
        let mut engine = Engine {
            library: self.library,
            view: self.view,
            state: &mut *self.state,
            rng: &mut *self.rng,
            report: &mut *self.report,
            out: &mut *self.out,
            book: self.book,
            iterators: &mut self.iterators,
            spell,
            script,
            event,
            depth: 0,
            benched: false,
            failed: Vec::new(),
        };
        engine.trace_run(script, caller, code.is_some());
        let outcome = match code {
            Some(deferred) => vm::resume(program, routines, caller, deferred, &mut engine),
            None => vm::run(program, routines, caller, &mut engine),
        };
        finish(self.report, script, outcome)
    }

    /// Whether code that was deferred from `script` in cell `origin` can go on
    /// here. Such code is a place in a compiled script. Somebody who came from
    /// another cell can have code of a script that this module has in another
    /// version, and then it is dropped.
    fn resumes(&mut self, script: &str, code: Option<[u8; 32]>, origin: crate::CellId) -> bool {
        if origin == self.state.current_cell || code.is_none() {
            return true;
        }
        let here = self.library.script_digest(script);
        // `run_as` reports a script that is missing.
        let resumes = here.is_none() || here == code;
        if !resumes {
            let line =
                format!("deferred code of {script} dropped, this module has another version");
            self.report.line(line);
        }
        resumes
    }

    /// Runs the due code that was deferred before `event` was signalled
    /// (`Pending::after`). The code of an object that is gone stays for the
    /// step's own pass over the deferred code, which decides whether it still
    /// runs.
    fn run_deferred_before(&mut self, event: &Pending) {
        while self.runs < RUNS_PER_STEP {
            let waits = |due: &Delayed| due.order < event.after && !self.gone(due.caller);
            let Some(at) = self.state.due_at(self.view.now_ms, waits) else {
                return;
            };
            let due = self.state.delayed.remove(at);
            self.run_delayed(&due);
        }
    }

    /// Runs deferred code `due` for its caller, with what its deferral
    /// carried.
    fn run_delayed(&mut self, due: &Delayed) {
        if !self.resumes(&due.script, due.code, due.origin_cell) {
            return;
        }
        let event = Event {
            talk: due.talk,
            cue: due.cue,
            run: due.run,
            ai: due.ai.then_some(due.caller),
            ..Event::default()
        };
        self.run_as(
            &due.script,
            due.caller,
            event,
            Some(&due.deferred),
            due.spell.as_ref(),
        );
    }

    /// Runs the code `AssignCommand` handed out since `from` (of
    /// `Out::assigned`), and what that code assigns in turn, now rather
    /// than with the next tick's deferred code: what a reply's scripts
    /// assign is in its targets' queues before the next line's script runs.
    /// K1's Taris sewers: Mission's door opens itself (`k_ptar_misunlock`)
    /// before the next line's `k_ptar_zaalrun` queues the door's pause and
    /// 4 s wait, so it opens as that line's shot begins (issue 278). A
    /// reply that ends its conversation leaves its code to the next tick,
    /// the conversation over by then: the chieftain's conversation that
    /// Tatooine's guard's last reply assigns (`k_ptat_chieftalk`) is not
    /// refused as begun while the guard's still holds the world.
    fn run_assigned(&mut self, from: usize) {
        while self.runs < RUNS_PER_STEP && from < self.out.assigned.len() {
            let order = self.out.assigned.remove(from);
            let Some(at) = self.state.delayed.iter().position(|d| d.order == order) else {
                continue;
            };
            let due = self.state.delayed.remove(at);
            if !self.gone(due.caller) {
                self.run_delayed(&due);
            }
        }
    }

    /// Moves each object's queue on (see `actions`), in id order.
    fn advance(&mut self) {
        // The view on its own, so that each object's thing is read in
        // place while the step's scripts run.
        let view = self.view;
        let now = view.now_ms;
        let ids: Vec<u32> = self.state.actions.keys().copied().collect();
        // While a companion leads, the host's own character answers to no
        // seat (`world::keyed_by`), so its queue runs as a companion's: a
        // script walks it, has it attack and has it follow. Dropped as a
        // player's, its move left Hendar's gate in the Taris Undercity
        // waiting for ever for it to cross (issue 334).
        let unmanned = match self.view.host(&self.state.party) {
            [pc, acting] if pc != acting => Some(pc),
            _ => None,
        };
        for id in ids {
            let who = ObjectId(id);
            let Some(thing) = view.thing(who) else {
                // One made this step stands from its end: its queue waits.
                if !self.out.made.iter().any(|made| made.id == who) {
                    // Its lock goes with its queue (`enter_module`).
                    self.state.actions.remove(&id);
                    self.state.uncommandable.remove(&id);
                }
                continue;
            };
            // The dead act on nothing (their queue waits, should they rise),
            // but for a conversation queued for them to start: TSL's dead
            // Visquis, his own conversation's owner, starts Kreia's scene
            // after it (`a_start_kreend`) [verify in the exe].
            let dead = thing.character.is_some() && thing.dead();
            let player = thing.kind.is_none() && unmanned != Some(who);
            // A player's legs are its seat's, but in a conversation (a
            // cinematic's) a script walks it.
            let legs_free = player && !self.state.talk.conversations.iter().any(|c| c.pc == who);
            // A character in a grapple finisher, holding or held, starts its
            // queued actions only when the finisher lets it go
            // (`world::grapples`): an animation or a conversation a script
            // queued for it waits, as Marl's surrender in the Taris dueling
            // ring waits for the finisher that beat him.
            if thing.character.as_ref().is_some_and(|c| c.grappled) {
                continue;
            }
            for _ in 0..ACTIONS_PER_STEP {
                if self.runs >= RUNS_PER_STEP {
                    return;
                }
                let Some(front) = self.state.actions.get_mut(&id).and_then(|q| q.first_mut())
                else {
                    break;
                };
                if dead && !matches!(front.action, Action::Converse { .. }) {
                    break;
                }
                let starting = front.started_ms.is_none();
                let started = *front.started_ms.get_or_insert(now);
                let action = front.action.clone();
                let pop = |state: &mut State| {
                    if let Some(queue) = state.actions.get_mut(&id) {
                        queue.remove(0);
                    }
                };
                if starting && matches!(action, Action::Move { .. }) {
                    #[cfg(feature = "probes")]
                    self.report.active_moves.remove(&id);
                    self.out.changes.push(Change::Walk { who, anew: true });
                }
                let done = match &action {
                    // Code ends the object's turn this step: KOTOR starts
                    // one action a frame, so code that queues itself again
                    // (an idle loop) runs once a step, not on and on.
                    Action::Code {
                        script,
                        deferred,
                        ai,
                        code,
                        origin_cell,
                    } => {
                        pop(self.state);
                        let event = Event {
                            ai: ai.then_some(who),
                            ..Event::default()
                        };
                        if self.resumes(script, *code, *origin_cell) {
                            self.run(script, who, event, Some(deferred));
                        }
                        *self.report.actions.entry("code").or_insert(0) += 1;
                        break;
                    }
                    // Everything queued goes with it (the executable's own
                    // clear, whether or not scripts may command it), then
                    // the swap; in combat with a target it attacks on.
                    Action::SwitchWeapons => {
                        let host = self.view.host(&self.state.party);
                        self.state.clear_queue(who, host);
                        self.out.changes.push(Change::Clear { who });
                        switch_weapons(self.library, self.view, self.state, self.out, who);
                        let character = thing.character.as_ref();
                        if let Some(target) = character
                            .filter(|character| character.in_combat)
                            .and_then(|character| character.target)
                        {
                            self.state.queue(
                                who,
                                Action::Attack {
                                    target,
                                    passive: false,
                                },
                            );
                        }
                        *self.report.actions.entry(action.kind()).or_insert(0) += 1;
                        break;
                    }
                    Action::Wait { ms } => now >= started + u64::from(*ms),
                    Action::Animate { animation, ms } => {
                        if starting {
                            self.out.changes.push(Change::Animate {
                                who,
                                play: (*animation, *ms),
                                origin: crate::combat::idle::ActingOrigin::Script,
                            });
                        }
                        now >= started + u64::from(*ms)
                    }
                    // A walk begun in a conversation walks on after it
                    // ends, as TSL's queue does with no conversation to
                    // stop it: the Exile walks on into the first vision's
                    // trigger after the Korriban secret tomb's entrance
                    // scene (`a_entrance_cs`, `tr_1st_vision`).
                    Action::Move { .. } if legs_free && starting => true,
                    // While a conversation holds the world, a move to a place
                    // arrives on it (KOTOR's range 0, to the queue's floor,
                    // `ARRIVAL_FLOOR`), and a walk that can come no nearer is
                    // one KOTOR's walker gave up on bumping into bodies (S3),
                    // its stalls never counted. A place with no floor under
                    // it is walked to the floor's nearest spot (`spot`).
                    Action::Move {
                        to,
                        run,
                        range,
                        force_ms,
                    } => match self
                        .move_place(thing, *to)
                        .map(|(at, yaw)| ((self.view.spot)(thing.position, at), yaw))
                    {
                        None => true,
                        Some((at, _))
                            if flat(thing.position, at)
                                <= (self.arrival(thing, to, *range))
                                    .fmax(self.book.scripts.moves.arrival_floor)
                                && (!self.view.has_nav_links
                                    || (-self.book.walking.searches.floor_above_m
                                        ..=self.book.walking.searches.floor_below_m)
                                        .contains(&(thing.position[2] - at[2]))) =>
                        {
                            self.moved(thing, started, Ended::Arrived, at);
                            true
                        }
                        Some((at, _))
                            if !starting
                                && thing.character.as_ref().is_some_and(|c| c.arrived_beside) =>
                        {
                            self.moved(thing, started, Ended::ArrivedBeside, at);
                            true
                        }
                        Some((at, yaw))
                            if force_ms.is_some_and(|ms| now >= started + u64::from(ms)) =>
                        {
                            self.out.changes.push(Change::Jump {
                                who,
                                to: at,
                                yaw,
                                queued: false,
                            });
                            let ended = if thing.character.as_ref().is_some_and(|c| c.walking) {
                                Ended::TimedOutWalking
                            } else {
                                Ended::TimedOut
                            };
                            self.moved(thing, started, ended, at);
                            true
                        }
                        // Off the floor or immobilized (thrown by a blow,
                        // falling, stunned, grappled): its clock waits for it
                        // to land or recover, so the way there is judged from
                        // where it stands, as KOTOR's movers plan theirs
                        // (Malak knocked off the Star Forge's ledge or
                        // Whirlwinded as a drain begins).
                        Some((at, _))
                            if force_ms.is_none()
                                && thing.character.as_ref().is_some_and(|c| {
                                    c.airborne || c.debilitated || c.held_still
                                }) =>
                        {
                            if let Some(front) =
                                self.state.actions.get_mut(&id).and_then(|q| q.first_mut())
                            {
                                front.started_ms = Some(now);
                            }
                            self.goal(id, at, self.arrival(thing, to, *range), *run);
                            false
                        }
                        // No way leads to a place: the move fails, and what
                        // was queued after it goes on; `MOVE_GRACE_MS` on, so
                        // a door a script opens in the same step (a gate the
                        // scene opens for the party) is open by then. A move
                        // to an object never fails so, as TSL's
                        // `ActionMoveToObject` queues a check behind its move
                        // that queues the move again until the mover is in
                        // range: its walker waits at a door that will not open
                        // for it (`walk::ThroughShut`), or looks again after
                        // each pathfinding wait. Atris walks into her
                        // meditation chamber once its locked door opens
                        // (TSLRCM's `a_262walkatris3`).
                        Some((at, _))
                            if now >= started + self.book.scripts.moves.grace_ms
                                && now
                                    < started
                                        + self.book.scripts.moves.grace_ms
                                        + self.book.scripts.moves.check_ms
                                && force_ms.is_none()
                                && matches!(to, Target::Point(..))
                                && !(self.view.leads)(Some(who), thing.position, at) =>
                        {
                            self.moved(thing, started, Ended::NoWay, at);
                            true
                        }
                        // A forced move tries on until its timeout, path-
                        // finding again (the NWN Lexicon's
                        // `ActionForceMoveToObject`): a walk given up is
                        // taken up afresh, so a Vulkar walking out of
                        // Javyar's Cantina past Mission at the bar does not
                        // stand there until the timeout jumps it out.
                        Some((at, _))
                            if force_ms.is_some()
                                && thing.character.as_ref().is_some_and(|c| c.stuck) =>
                        {
                            self.out.changes.push(Change::Walk { who, anew: false });
                            self.goal(id, at, self.arrival(thing, to, *range), *run);
                            false
                        }
                        // `ActionMoveToObject` stopped by a body that will
                        // clear (a player's character, or one on the move)
                        // walks again. One stopped by a creature standing
                        // still gives up below, so what its script queued
                        // after the move still runs.
                        Some((at, _))
                            if force_ms.is_none()
                                && matches!(to, Target::Object(..))
                                && thing.character.as_ref().is_some_and(|c| c.bumped_stuck) =>
                        {
                            self.out.changes.push(Change::Walk { who, anew: false });
                            self.goal(id, at, self.arrival(thing, to, *range), *run);
                            false
                        }
                        // As near as it can come (its walk stalled on and
                        // on: Malak's run to a captive Jedi's prison, inside
                        // its machine): done there, as KOTOR's mover gives up
                        // short of where it cannot reach.
                        Some((at, _))
                            if force_ms.is_none()
                                && now >= started + self.book.scripts.moves.grace_ms
                                && thing.character.as_ref().is_some_and(|c| c.stuck) =>
                        {
                            self.moved(thing, started, Ended::GaveUp, at);
                            true
                        }
                        Some((at, _)) => {
                            self.goal(id, at, self.arrival(thing, to, *range), *run);
                            false
                        }
                    },
                    &Action::EnterSeat { vehicle, seat, run } => {
                        if starting {
                            self.out.changes.push(Change::Walk { who, anew: true });
                        }
                        self.enters(thing, legs_free, started, (vehicle, seat, run))
                    }
                    Action::LeaveSeat => {
                        let who = SimId(who.0);
                        let request = sim_core::craft::CraftRequest::Unseat { who };
                        self.out.changes.push(Change::Craft(request));
                        true
                    }
                    Action::Jump { to } => {
                        if let Some((at, yaw)) = self.view.place(*to) {
                            self.out.changes.push(Change::Jump {
                                who,
                                to: at,
                                yaw,
                                queued: false,
                            });
                        }
                        true
                    }
                    // A party member uses and locks nothing while a
                    // conversation holds the world (S4): the action ends,
                    // failed.
                    Action::UseObject { .. } | Action::Lock { .. } if self.held_party(thing) => {
                        true
                    }
                    // A queued opening or closing runs while a conversation
                    // holds the world, as every queued walk does: TSL's
                    // `CSWSObject::AIActionOpenDoor` has no conversation
                    // check. The Exile opens the Korriban secret tomb's
                    // first door in its entrance scene (`a_entrance_cs`).
                    &Action::Door { door, open } => {
                        self.within_reach(id, thing, legs_free, door, |step| {
                            if open {
                                step.open_door(who, door);
                            } else {
                                step.out.changes.push(Change::Door {
                                    door,
                                    open,
                                    by: who,
                                });
                            }
                        })
                    }
                    &Action::UseObject { object } => {
                        self.within_reach(id, thing, player, object, |step| {
                            step.use_object(who, object);
                        })
                    }
                    &Action::Lock { object, locked } => {
                        self.within_reach(id, thing, player, object, |step| {
                            step.lock(who, object, locked);
                        })
                    }
                    // Over once the door no longer may be broken (broken,
                    // unlocked); there, a blow a round, as KOTOR's attack.
                    Action::Bash { .. } if player => true,
                    &Action::Bash { door } => {
                        let bashable = self.view.thing(door).is_some_and(Thing::bashable);
                        if bashable
                            && self.within_reach(id, thing, false, door, |_| {})
                            && now >= started + ROUND_MS
                        {
                            self.state.bashes.push((door.0, who.0));
                            if let Some(front) =
                                self.state.actions.get_mut(&id).and_then(|q| q.first_mut())
                            {
                                front.started_ms = Some(now);
                            }
                        }
                        !bashable
                    }
                    Action::RandomWalk { .. } if player => true,
                    Action::RandomWalk { from, to } => {
                        let wander = &self.book.scripts.wander;
                        let stale = now >= started + wander.repick_ms;
                        let point = match to {
                            Some(at) if !stale && flat(thing.position, *at) > wander.reached_m => {
                                Some(*at)
                            }
                            // No line was clear: it stands until it picks again.
                            None if !stale && from.is_some() => None,
                            _ => {
                                let from = from.unwrap_or(thing.position);
                                let at = self.wander_point(from, thing.position);
                                if let Some(front) =
                                    self.state.actions.get_mut(&id).and_then(|q| q.first_mut())
                                {
                                    front.action = Action::RandomWalk {
                                        from: Some(from),
                                        to: at,
                                    };
                                    front.started_ms = Some(now);
                                }
                                at
                            }
                        };
                        if let Some(point) = point {
                            self.goal(id, point, wander.arrive_m, false);
                        }
                        false
                    }
                    // A script's attack on a door or placeable, KOTOR's
                    // attack of an object (no fighter to fight it, no Bash
                    // of a lock): within reach, a blow a round of what is in
                    // hand, as a script's bash (`State::bashes`, which hurts
                    // it locked or not and raises its `OnMeleeAttacked`),
                    // until it breaks or is gone. A creature walks up to it;
                    // a player's legs are its seat's, so the player strikes
                    // once it stands within a conversation's range, as far
                    // as the reply that told it may have been chosen from
                    // (where KOTOR's Exile walks in), the attack kept at the
                    // front of its queue meanwhile (`SimWorld::assigned_strike`).
                    // TSL's Peragus shift console, "[Destroy the console]",
                    // has the Exile attack it; its `OnMeleeAttacked` opens
                    // the dormitory door. (Dropped for a player before, the
                    // door stayed shut; then struck only within a door's
                    // reach of the console's invisible twin, so a player who
                    // had talked from farther stood there and nothing broke.)
                    &Action::Attack { target, passive }
                        if self.view.thing(target).is_some_and(Thing::struck_as_object) =>
                    {
                        let breakable = self.view.thing(target).is_some_and(Thing::breakable);
                        if breakable {
                            if starting {
                                self.attacking(id, None);
                                if !passive {
                                    self.own_round(id);
                                }
                            }
                            let near = match self.view.place(Target::Object(target)) {
                                Some(_) if player => {
                                    self.view.strikes_object(thing, target, self.book)
                                }
                                Some(_) => self.within_reach(id, thing, false, target, |_| {}),
                                None => false,
                            };
                            if near && now >= started + ROUND_MS {
                                self.state.bashes.push((target.0, who.0));
                                if let Some(front) =
                                    self.state.actions.get_mut(&id).and_then(|q| q.first_mut())
                                {
                                    front.started_ms = Some(now);
                                }
                            }
                        }
                        !breakable
                    }
                    Action::Attack { .. } if player => true,
                    Action::Attack { target, passive } => {
                        let alive = self.alive(*target);
                        // It lasts to the end of the object's round, as
                        // KOTOR's does; the round it began in, not the next
                        // ones a fight rolls on into (what was queued after
                        // it waits). With no round begun it closes in until
                        // it reaches its target, as KOTOR's attack walks to
                        // it (reone's follows until in range: Kashyyyk's
                        // katarns to Jolee), unless its walk can come no
                        // nearer (`stuck`). A cap of four rounds dropped a
                        // Star Forge freezer's attack on a player who kept
                        // moving: it stood idle, and the door it held stayed
                        // shut.
                        let end = self.state.rounds.get(&id).copied();
                        let over = match end {
                            Some(end) => now >= end.min(started + ROUND_MS),
                            None => thing.character.as_ref().is_some_and(|c| c.stuck),
                        };
                        if starting && !*passive {
                            self.attacking(id, None);
                            self.own_round(id);
                        }
                        if alive && !over {
                            let intent = Intent {
                                target: *target,
                                passive: *passive,
                                talent: None,
                            };
                            self.out.intents.insert(id, intent);
                            if !*passive && self.engages_in_reach(who, thing, *target, starting) {
                                self.assured(who, (thing, None), *target, started);
                            }
                        }
                        !alive || over
                    }
                    Action::Talent { .. } if player => true,
                    Action::Talent { talent, target } => {
                        // To the end of its round, as an attack (time to
                        // come within the talent's reach).
                        let end = self.state.rounds.get(&id).copied();
                        let over = now >= end.unwrap_or(u64::MAX).min(started + ROUND_MS);
                        // A cast on itself starts a combat round (the exes'
                        // AIActionCastSpell calls StartCombatRound), so its
                        // end-of-round script runs: the Star Forge freezer's
                        // Resist Force on itself is what makes it engage and
                        // unlock its door. A feat used on another is in
                        // combat while its target is within reach, as an
                        // attack is. A power used on another is in combat
                        // only as it lands. In combat from its start, the
                        // feats and powers of Telos's mercenaries and
                        // Korriban's Mandalorian vision kept fights going
                        // that their scripts end. A feat queued on a dead
                        // creature within reach still keeps its user in
                        // combat until the round ends. Checking here that the
                        // target lives changed fights' timings enough to block
                        // the TSL route `korriban_secret_tomb` at the door
                        // `711_2nd_door`, so that check is left for a separate
                        // change.
                        if starting {
                            self.attacking(id, Some(*talent));
                            self.own_round(id);
                            if *target == who {
                                self.out.changes.push(Change::InCombat { who });
                            }
                        }
                        if !over {
                            let intent = Intent {
                                target: *target,
                                passive: false,
                                talent: Some(*talent),
                            };
                            self.out.intents.insert(id, intent);
                            let feat = match talent {
                                Use::Feat(row) => Some(*row),
                                Use::Power(_) => None,
                            };
                            if feat.is_some() && *target != who {
                                self.engages_in_reach(who, thing, *target, starting);
                            }
                            self.assured(who, (thing, feat), *target, started);
                        }
                        over
                    }
                    Action::Converse {
                        with,
                        dialog,
                        asker,
                        cue,
                        after_talk,
                    } => {
                        let (with, dialog, asker, cue, after_talk) =
                            (*with, dialog.clone(), *asker, *cue, *after_talk);
                        self.converse(who, with, &dialog, (asker, cue, after_talk));
                        true
                    }
                    &Action::Hold { talk } => {
                        self.resume(who, talk);
                        true
                    }
                    // Its pause held since the script asked for it.
                    Action::Pause { .. } => true,
                    Action::FollowOwner { .. } if player => true,
                    // Held while its owner is near (or it has none); farther,
                    // a run there and the follow again behind what waits,
                    // which start next step (one action a frame, as KOTOR).
                    &Action::FollowOwner { range } => {
                        let alive = thing.hp.is_none_or(|(hp, _)| hp > 0);
                        let party = &self.state.party;
                        if !alive || party.puppet_of(id, true).is_none() {
                            true
                        } else if let Some(owner) = party
                            .puppet_owner(id)
                            .and_then(|owner| self.view.thing(ObjectId(owner)))
                            .map(|owner| owner.position)
                            .filter(|at| flat(thing.position, *at) >= range)
                        {
                            self.run_then(who, (Target::Point(owner, 0.0), range), &action);
                            break;
                        } else {
                            false
                        }
                    }
                    Action::Follow { .. } if player => true,
                    // Held while its object is near; farther, a run to it and
                    // the follow again behind what waits (`actions`).
                    &Action::Follow { object, range } => {
                        let alive = thing.hp.is_none_or(|(hp, _)| hp > 0);
                        match self.view.place(Target::Object(object)) {
                            Some((at, _)) if alive && flat(thing.position, at) >= range => {
                                self.run_then(who, (Target::Object(object), range), &action);
                                break;
                            }
                            Some(_) if alive => false,
                            _ => true,
                        }
                    }
                    &Action::PickUp { item, played } | &Action::PutDown { item, played } => {
                        let pick = matches!(action, Action::PickUp { .. });
                        self.handle_item(thing, (player, started), (item, played), pick)
                    }
                    Action::Instant { .. } => true,
                    Action::Surrender => {
                        engine::surrender(self.view, self.state, self.out, who, false, self.book);
                        true
                    }
                    &Action::Cast {
                        row,
                        target,
                        fake,
                        cheat,
                    } => self.cast(thing, (row, target), (fake, cheat), (starting, started)),
                    &Action::Bark { strref } => {
                        dialogue::bark(
                            self.library,
                            self.state,
                            self.report,
                            now,
                            (who, strref),
                            self.book,
                        );
                        true
                    }
                    Action::Sound { resref } => {
                        let sound = crate::notice::Sound::new(id, resref);
                        self.out
                            .notices
                            .push((None, crate::notice::Notice::Sound(sound)));
                        true
                    }
                };
                if !done {
                    break;
                }
                pop(self.state);
                *self.report.actions.entry(action.kind()).or_insert(0) += 1;
            }
            if self.state.actions.get(&id).is_some_and(Vec::is_empty) {
                self.state.actions.remove(&id);
            }
        }
    }

    /// A follow's step out of range (`Action::FollowOwner`, `Follow`): it
    /// leaves the front of `who`'s queue, and a run `to` within `range`
    /// and the follow again go behind what waits.
    fn run_then(&mut self, who: ObjectId, (to, range): (Target, f32), follow: &Action) {
        if let Some(queue) = self.state.actions.get_mut(&who.0) {
            queue.remove(0);
        }
        let run = Action::Move {
            to,
            run: true,
            range,
            force_ms: None,
        };
        self.state.queue(who, run);
        self.state.queue(who, follow.clone());
        *self.report.actions.entry(follow.kind()).or_insert(0) += 1;
    }

    /// A pick-up's or put-down's step (`Action::PickUp`, `PutDown`) for
    /// `thing`: done when it fails or the item has changed hands. Out of
    /// reach of an item on the floor, a walk to it (a player's legs stay its
    /// seat's: it fails), given up when the walk can come no nearer; in
    /// reach, first the reach-low animation in front of it, then the item
    /// taken into its holder's carried items, or laid at its feet.
    fn handle_item(
        &mut self,
        thing: &Thing,
        (player, started): (bool, u64),
        (item, played): (ObjectId, bool),
        pick: bool,
    ) -> bool {
        let who = thing.id;
        let module = self.view.module.name.clone();
        let holder = items::holder(self.view, self.state, who);
        let held = self.state.items.get(&item.0).map(|held| held.holder);
        if pick {
            let Some(lying) = self.state.lying(&module, item) else {
                return true;
            };
            let moves = &self.book.scripts.moves;
            if engine::distance(thing.position, lying.at) > moves.pick_up_reach {
                let stuck = thing.character.as_ref().is_none_or(|c| c.stuck)
                    && self.view.now_ms >= started + moves.grace_ms;
                if player || stuck {
                    return true;
                }
                self.goal(who.0, lying.at, moves.pick_up_reach, false);
                return false;
            }
        } else if held != Some(holder) && held != Some(who.0) {
            return true;
        }
        if !played {
            self.played_first(who, item, pick);
            return false;
        }
        if pick {
            self.state.carry(self.out, item, holder);
            self.state.floor.remove(&item.0);
        } else {
            self.state.carry(self.out, item, AREA.0);
            let lying = crate::inventory::Lying {
                at: thing.feet(),
                yaw: thing.yaw,
            };
            self.state.floor.insert(item.0, (module, lying));
        }
        true
    }

    /// The reach-low animation queued in front of `who`'s pick-up or
    /// put-down of `item`, which then goes on to change hands.
    fn played_first(&mut self, who: ObjectId, item: ObjectId, pick: bool) {
        let Some(queue) = self.state.actions.get_mut(&who.0) else {
            return;
        };
        let after = if pick {
            Action::PickUp { item, played: true }
        } else {
            Action::PutDown { item, played: true }
        };
        if let Some(front) = queue.first_mut() {
            front.action = after;
        }
        let animation = actions::Queued {
            action: Action::Animate {
                animation: actions::GET_LOW,
                ms: self.book.scripts.moves.pick_up_ms,
            },
            started_ms: None,
        };
        queue.insert(0, animation);
    }

    /// A cast action's step (`Action::Cast`), `thing` casting `row` at
    /// `target`: it begins turned to its target for the row's conjure and
    /// cast time (`spells.2da` `conjtime` + `casttime`), done then, showing
    /// the row's clips (`Talent::cast_clips`: both executables' cast action,
    /// its clock running from its start, a turn not waited for; its loop
    /// asked for every step, so a line's own clip over it gives way), or a
    /// hand out where it has none. The row's hand and ground visuals and
    /// projectile are not drawn. A real one is paid for as its conjuring
    /// ends (none for a `cheat`'s) and its impact script runs at the target
    /// then; a fake one does nothing more. A real one
    /// by one not commandable, or of a power it does not know or cannot pay
    /// for (but a cheat's), does nothing. A player casts as a creature does,
    /// as the games' PC is one (its power list's cast, `action::Action::Cast`).
    fn cast(
        &mut self,
        thing: &Thing,
        (row, target): (u16, Target),
        (fake, cheat): (bool, bool),
        (starting, started): (bool, u64),
    ) -> bool {
        let who = thing.id;
        let now = self.view.now_ms;
        let talent = self.library.spell(row);
        let ms = talent.cast_ms;
        if starting {
            let able = thing.character.is_some()
                && (cheat || engine::can_cast(self.view, thing, row, self.library));
            // Both executables' cast action ends at once when the items
            // worn bar the power, a cheat's too; the AI picks such a power
            // as it would any other (`ModuleData::power_barred`).
            let barred = thing
                .character
                .as_ref()
                .is_some_and(|c| self.view.module.power_barred(row, c.sheet.gear.force_items));
            if !fake && (!able || barred || self.state.uncommandable.contains(&who.0)) {
                return true;
            }
            // Its metamagic, for `GetMetaMagicFeat`: both executables'
            // `AIActionCastSpell` keep the cast's own; KOTOR has no
            // metamagic, and a cast here carries none, as a script's
            // `nMetaMagic` defaults to 0 [verify: a script passing another].
            if !fake {
                self.state.last.insert((who.0, last::METAMAGIC), 0);
            }
            if let Some((at, _)) = self
                .view
                .place(target)
                .filter(|(at, _)| *at != thing.position)
            {
                let yaw =
                    crate::math::atan2_deg(at[1] - thing.position[1], at[0] - thing.position[0]);
                self.out.changes.push(Change::Face { who, yaw });
            }
            if talent.cast_clips[0] == 0 {
                self.out.changes.push(Change::Hand {
                    who,
                    ms: u32::from(ms),
                });
            }
        }
        self.show_cast(who, row, (starting, started));
        // The impact lands as the conjuring ends and the cast's own clip
        // begins (TSL's `CSWSCreature::AIActionCastSpell` calls
        // `SpellCastAndImpact` once past `conjtime`, then holds the action
        // for `casttime`): the rest of the cast only looks cast.
        if !fake && now >= started + u64::from(talent.conjure_ms) {
            if let Some(actions::Queued {
                action: Action::Cast { fake, .. },
                ..
            }) = self
                .state
                .actions
                .get_mut(&who.0)
                .and_then(|q| q.first_mut())
            {
                *fake = true;
            }
            if let Some(cost) =
                engine::cast_cost(self.view, thing, row, self.library).filter(|_| !cheat)
            {
                self.out.changes.push(Change::Pay { who, cost });
            }
            let (object, at) = match target {
                Target::Object(id) => {
                    (id, self.view.aimed_at(self.view.thing(id).unwrap_or(thing)))
                }
                Target::Point(at, _) => (ObjectId::INVALID, at),
            };
            let caught = Some(object)
                .filter(|id| *id != ObjectId::INVALID && *id != who)
                .into_iter()
                .collect();
            self.impact(&Cast {
                caster: who,
                row,
                target: object,
                at,
                caught,
                rolled: Vec::new(),
                from_item: false,
                area_effect: None,
                delivery: self.view.delivery,
            });
        }
        now >= started + u64::from(ms)
    }

    /// `row`'s clips on `who`, cast from `started` (`Talent::cast_clips`).
    fn show_cast(&mut self, who: ObjectId, row: u16, (starting, started): (bool, u64)) {
        let now = self.view.now_ms;
        let talent = self.library.spell(row);
        let [once, looped] = talent.cast_clips;
        if starting && once != 0 && talent.conjure_ms != 0 {
            self.out.changes.push(Change::Animate {
                who,
                play: (once, u32::from(talent.conjure_ms)),
                origin: crate::combat::idle::ActingOrigin::Combat,
            });
        }
        let end = started + u64::from(talent.cast_ms);
        if looped != 0 && now >= started + u64::from(talent.conjure_ms) && now < end {
            self.out.changes.push(Change::KeepAnimating {
                who,
                play: (looped, (end - now) as u32),
            });
        }
    }

    /// `cast`'s impact: its power's impact script run by its caster, what
    /// the caster's last power reached noted first.
    fn impact(&mut self, cast: &Cast) {
        let last = &mut self.state.last;
        last.insert((cast.caster.0, last::SPELL_TARGET), cast.target.0);
        last.insert((cast.caster.0, last::POWER_LANDED), 0);
        if let Some(script) = self.library.impact(cast.row) {
            self.run_as(script, cast.caster, Event::default(), None, Some(cast));
        }
    }

    /// `id`'s own attack or talent begins: its rounds are no scene's any
    /// more (`last::SCENE_ROUND`), and their ends run its AI again.
    fn own_round(&mut self, id: u32) {
        self.state.last.remove(&(id, last::SCENE_ROUND));
    }

    /// Notes `id`'s attack as it begins, for `GetLastAttackAction` and its
    /// kin: a Force power, or a blow with the combat feat it uses (none
    /// for a plain one).
    fn attacking(&mut self, id: u32, talent: Option<Use>) {
        let kept = &mut self.state.last;
        let action = match talent {
            Some(Use::Power(row)) => {
                kept.insert((id, last::FORCE_POWER), u32::from(row));
                last::ATTACK_POWER
            }
            Some(Use::Feat(row)) => {
                kept.insert((id, last::COMBAT_FEAT), u32::from(row));
                last::ATTACK_OBJECT
            }
            None => {
                kept.remove(&(id, last::COMBAT_FEAT));
                last::ATTACK_OBJECT
            }
        };
        kept.insert((id, last::ATTACK_ACTION), action);
    }

    /// An attack a script asked for while `who` has an assured hit
    /// (`EffectAssuredHit`, a scene's killing blow; nwscript.nss: it
    /// "guarantees that all attacks are successful"): once the target is in
    /// its weapon's reach, it is the round's attack, as K1's executable
    /// plays an assured round: the swing of its feat (`feat`, a talent its
    /// script uses) or of its round's set, its target answering the hit,
    /// the blow landing at the swing's `hit1` (`combat::rounds`); a
    /// gunner's goes out as its shot, its first shot clip, half a round on.
    /// It lands whether or not the swing meets the body (KOTOR's round
    /// decides it; the bodies here may not close, a gunner backing off).
    /// One a round, so once the attack (begun at `started`, sim ms) has
    /// struck its target it waits for the round to end (Taris's duel:
    /// Gerlon's one shot, Duncan then lying in the dead pose his surrender
    /// plays, not shot again to his feet). Its damage is the weapon's
    /// average where KOTOR rolls it [verify the Taris gang scene with a
    /// roll].
    fn assured(
        &mut self,
        who: ObjectId,
        (thing, feat): (&Thing, Option<u16>),
        target: ObjectId,
        started: u64,
    ) {
        use crate::combat::rounds::{Answer, HALF_ROUND_MS, NONE, Side};
        let Some(character) = thing.character else {
            return;
        };
        let sheet = character.sheet;
        let victim = self.view.thing(target).and_then(|victim| victim.character);
        let struck = victim
            .and_then(|victim| victim.struck)
            .is_some_and(|(by, at)| by == who && at >= started);
        // One attack a round (`combat::rounds`).
        let resting = self
            .state
            .swung
            .get(&who.0)
            .is_some_and(|at| self.view.now_ms < at + crate::combat::ROUND_MS);
        if sheet.flags & crate::combat::sheet::flags::ASSURED_HIT == 0
            || struck
            || resting
            || self.state.strikes.iter().any(|strike| strike.by == who)
        {
            return;
        }
        if !self.in_reach(thing, target) {
            return;
        }
        let Some(victim) = victim else {
            return;
        };
        let amount =
            (twice_average(&character.held()) / 2).max(self.book.scripts.answers.assured_least);
        let beast = |id| {
            self.view
                .facts(id)
                .is_some_and(|facts| facts.strike.is_some())
        };
        let sides = (
            Side {
                sheet: &sheet,
                creature: beast(who),
            },
            Side {
                sheet: &victim.sheet,
                creature: beast(target),
            },
        );
        let table = self.library.rounds();
        let (animation, answer, hit_ms) = if character.gunner() {
            // A pistol in each hand shoots the two pistols' clip (wield 6:
            // as reone has them).
            let class = if sheet.pistol_pair() {
                sheet.wield_number()
            } else {
                sheet.right_class()
            };
            let row = table.row(&format!("b{class}a1")).unwrap_or(0);
            let answer = table.answer(row, Answer::Damage, sides.1);
            (row, answer, HALF_ROUND_MS)
        } else {
            let rng = &mut *self.rng;
            let Some(row) = table.swing(sides, feat, |count| 1 + rng.below(u32::from(count)) as u8)
            else {
                return;
            };
            let hit_ms = table.hit_ms(row).unwrap_or(HALF_ROUND_MS);
            (row, table.answer(row, Answer::Damage, sides.1), hit_ms)
        };
        self.state.strikes.push(effects::Strike {
            target,
            by: who,
            amount: effects::amount(amount),
            due_ms: self.view.now_ms + u64::from(hit_ms),
            assured: true,
            landed: true,
            animation,
            answer: answer.unwrap_or(NONE),
            hit_ms,
            // A gun with no shot clip of its class plays none.
            began: animation == 0,
            shots: Default::default(),
        });
    }

    /// Whether `target` stands within the reach of `thing`'s weapon: a
    /// gun's range (none known: any distance), `MELEE_REACH_M` for the
    /// rest.
    fn in_reach(&self, thing: &Thing, target: ObjectId) -> bool {
        let (Some(character), Some(victim)) = (thing.character, self.view.thing(target)) else {
            return false;
        };
        let weapon = character.held();
        let reach = match weapon.reach_m {
            _ if !weapon.delivery.ranged() => self.book.scripts.fights.melee_reach,
            0 => f32::MAX,
            metres => f32::from(metres),
        };
        flat(thing.position, victim.position) <= reach
    }

    /// Whether `target` has hit points left.
    fn alive(&self, target: ObjectId) -> bool {
        self.view
            .thing(target)
            .and_then(|thing| thing.hp)
            .is_some_and(|(hp, _)| hp > 0)
    }

    /// Marks `who` as in combat when `target` stands within the reach of
    /// `thing`'s weapon (`in_reach`), for a script's attack or feat, and
    /// returns whether it does. A blade or fists with the target within
    /// reach are in a round, and so in combat, whether or not a blow lands
    /// (reone runs a round for an attack in reach; a gun's every shot keeps
    /// it in combat already): a duel no blow lands in for a while (the Endar
    /// Spire's Jedi, a scene holding them apart) still has its rounds. Only
    /// from the action's second step: its mind first meets the target as a
    /// foe newly spotted (Awareness).
    fn engages_in_reach(
        &mut self,
        who: ObjectId,
        thing: &Thing,
        target: ObjectId,
        starting: bool,
    ) -> bool {
        let near = self.in_reach(thing, target);
        if near && !starting && !wields_gun(thing) {
            self.out.changes.push(Change::InCombat { who });
        }
        near
    }

    /// Where `id`'s mind routes it: to stand at `at` (soles, metres),
    /// stopping within `range`.
    /// `act` once `thing` (object `id`) stands within `DOOR_REACH` of
    /// `object`, its route goal meanwhile: whether the action is done (at
    /// once for a player, or with nothing there).
    fn within_reach(
        &mut self,
        id: u32,
        thing: &Thing,
        player: bool,
        object: ObjectId,
        act: impl FnOnce(&mut Self),
    ) -> bool {
        // A door is also reached at its action point, as a move to it
        // arrives there (`move_place`).
        let at_point = self
            .door_point(thing, Target::Object(object))
            .is_some_and(|point| flat(thing.position, point) <= use_range(thing));
        let door_reach = self.book.scripts.moves.door_reach;
        match self.view.place(Target::Object(object)) {
            None => true,
            Some((at, _)) if at_point || flat(thing.position, at) <= door_reach => {
                act(self);
                true
            }
            // One that cannot walk (a trigger, a placeable) acts from where
            // it is: the Unknown World's floor tiles open the catacombs'
            // door with an ActionOpenDoor of their own.
            Some(_) if thing.character.is_none() => {
                act(self);
                true
            }
            Some(_) if player => true,
            Some((at, _)) => {
                self.goal(id, at, door_reach, false);
                false
            }
        }
    }

    /// `ActionEnterSeat`: `thing` walks to the seat of a vehicle and sits
    /// down. It is done at once for a player whose legs are its seat's, and
    /// when nobody can get in there or no way leads there.
    fn enters(
        &mut self,
        thing: &Thing,
        legs_free: bool,
        started: u64,
        (vehicle, seat, run): (ObjectId, sim_core::InternId, bool),
    ) -> bool {
        let (who, craft) = (SimId(thing.id.0), SimId(vehicle.0));
        let (now, moves) = (self.view.now_ms, &self.book.scripts.moves);
        let view = self.view;
        let gives_up = match view.vehicles.way_in(craft, seat, thing.position) {
            Some(way) if way.is_near && !self.lets_in(way.check, craft, who) => {
                "the check of the seat does not let it in"
            }
            Some(way) if way.is_near => {
                let request = sim_core::craft::CraftRequest::Seat { craft, who, seat };
                self.out.changes.push(Change::Craft(request));
                return true;
            }
            None => "nobody can get in there",
            Some(_) if legs_free => "it is too far away",
            Some(way) => {
                // As a move gives up (`Action::Move`).
                let waited = now.saturating_sub(started);
                let is_stuck = waited >= moves.grace_ms
                    && (thing.character.as_ref()).is_some_and(|character| character.stuck);
                let looks = (moves.grace_ms..moves.grace_ms + moves.check_ms).contains(&waited);
                let is_cut_off =
                    looks && !(self.view.leads)(Some(thing.id), thing.position, way.at);
                if !is_stuck && !is_cut_off {
                    self.goal(thing.id.0, way.at, moves.arrival_floor, run);
                    return false;
                }
                "no way leads there"
            }
        };
        let seconds = now as f64 / 1000.0;
        let line = format!(
            "{seconds:>8.2}s {} does not get into vehicle {}: {gives_up}",
            who.0, craft.0
        );
        self.report.line(line);
        true
    }

    /// Whether `who` gets into a seat of `craft` with this `check`, a script. It runs for the
    /// craft, and `who` is its entering object. A number other than 0 lets `who` in. A seat
    /// without a check lets everybody in.
    fn lets_in(&mut self, check: Option<&str>, craft: SimId, who: SimId) -> bool {
        let Some(check) = check else { return true };
        let event = Event {
            entering: Some(ObjectId(who.0)),
            ..Event::default()
        };
        let says = self.run(check, ObjectId(craft.0), event, None);
        says.is_some_and(|says| says != 0)
    }

    /// Runs the events waiting (`State::pending`), in order, while the
    /// step has runs left.
    fn run_pending(&mut self) {
        self.run_pending_until(|_, _| false);
    }

    /// `run_pending`, but at most `FIRST_SCRIPTS_PER_STEP` first scripts in a
    /// cell that spreads them. Returns whether it stopped before another one.
    fn run_pending_and_few_first_scripts(&mut self) -> bool {
        let spreads = self.view.spreads_first_scripts();
        let mut first_scripts = 0;
        self.run_pending_until(|view, event| {
            first_scripts += usize::from(spreads && view.is_first_script(event));
            first_scripts > FIRST_SCRIPTS_PER_STEP
        })
    }

    /// `run_pending` until `stops` says so of the next event. Returns whether
    /// it did.
    fn run_pending_until(&mut self, mut stops: impl FnMut(&View, &Pending) -> bool) -> bool {
        while self.runs < RUNS_PER_STEP
            && let Some(pending) = self.state.pending.pop_front()
        {
            if stops(self.view, &pending) {
                self.state.pending.push_front(pending);
                return true;
            }
            if self.gone(pending.caller) && !self.view.vehicles.is_last_script(&pending.script) {
                continue;
            }
            self.run_deferred_before(&pending);
            if self.runs >= RUNS_PER_STEP {
                self.state.pending.push_front(pending);
                return false;
            }
            if pending.perception != 0
                && let Some(perceived) = pending.entering
            {
                let caller = pending.caller.0;
                let last = &mut self.state.last;
                last.insert((caller, last::PERCEIVED), perceived.0);
                last.insert((caller, last::PERCEPTION), u32::from(pending.perception));
            }
            let ai = pending.ai || engine::own_ai(self.view, pending.caller, &pending.script);
            let kind = self.view.thing(pending.caller).and_then(|thing| thing.kind);
            let hooked =
                |hook| self.view.hook(pending.caller, hook).as_deref() == Some(&pending.script);
            // A first heartbeat (`world::scripts::first_scripts`) whose
            // creature is dead, or whose spawn script stopped its heartbeats.
            if kind == Some(ObjectKind::Creature)
                && hooked(Hook::Heartbeat)
                && (self.state.heartless.contains(&pending.caller.0)
                    || self.view.thing(pending.caller).is_some_and(Thing::dead))
            {
                continue;
            }
            if hooked(Hook::Dialogue) {
                // Kept as the event runs, not as it is queued: a shout
                // queued after a click must not give the click its number.
                let bits = pending.number as u32;
                self.state
                    .last
                    .insert((pending.caller.0, last::PATTERN), bits);
            }
            let entered = hooked(Hook::Enter);
            let exited = hooked(Hook::Exit);
            let clicked = hooked(Hook::Click);
            if pending.perception == 0
                && let Some(who) = pending.entering
            {
                let caller = pending.caller.0;
                if entered {
                    self.state.last.insert((caller, last::ENTERED), who.0);
                }
                if exited {
                    self.state.last.insert((caller, last::EXITED), who.0);
                }
                if clicked {
                    self.state.last.insert((caller, last::CLICKED), who.0);
                }
            }
            let on_enter = kind == Some(ObjectKind::Trigger) && entered;
            let cue = pending.entering.filter(|_| on_enter).map(|entering| Cue {
                trigger: pending.caller,
                entering,
            });
            let comings = matches!(kind, Some(ObjectKind::Trigger | ObjectKind::Encounter))
                && (entered || exited);
            let guest = pending
                .entering
                .filter(|&body| comings && self.view.guest_companion(&self.state.party, body));
            let event = Event {
                entering: pending.entering,
                number: pending.number,
                ai: ai.then_some(pending.caller),
                leads: pending.leads,
                guest,
                asker: pending.asker,
                script_var: pending.script_var,
                params: pending.params.clone(),
                cue,
                ..Event::default()
            };
            let died = hooked(Hook::Death);
            let deferred_from = self.state.next;
            self.run(&pending.script, pending.caller, event, None);
            if died {
                self.state
                    .after_death_script(pending.caller, deferred_from, self.view.now_ms);
            }
        }
        false
    }

    /// Whether `thing` is a party member while a conversation holds the
    /// world (`held`).
    fn held_party(&self, thing: &Thing) -> bool {
        thing.character.is_some_and(|c| c.party) && self.held()
    }

    /// Whether a conversation holds the world this step (S1, `View::held`).
    fn held(&self) -> bool {
        self.view.held
    }

    /// How near (metres) `mover`'s move to `to` with `range` arrives: on a
    /// place while the world is held (KOTOR's range 0, S3), within its use
    /// range of a door's action point (`move_place`), else at its range.
    fn arrival(&self, mover: &Thing, to: &Target, range: f32) -> f32 {
        match to {
            Target::Point(..) if self.held() => 0.0,
            _ if self.door_point(mover, *to).is_some() => use_range(mover),
            _ => range,
        }
    }

    /// Where `mover`'s move to `to` heads (metres and facing). A character
    /// walking to a door heads for the door's action point nearest it, as
    /// TSL's `CSWSCreature::AIActionMoveToPoint` turns a walk to a door into
    /// a walk to that point (`CSWSCreature::GetUseRange`). The Exile so stops
    /// 2.3 m short of the Korriban secret tomb's first door, and enters the
    /// first vision's trigger after the entrance scene has ended
    /// (`a_entrance_cs`, `tr_1st_vision`). Anything else heads for `to`.
    fn move_place(&self, mover: &Thing, to: Target) -> Option<([f32; 3], f32)> {
        let place = self.view.place(to)?;
        Some(
            self.door_point(mover, to)
                .map_or(place, |point| (point, place.1)),
        )
    }

    /// The action point (metres) of the door `to` nearest `mover`, when
    /// `mover` is a character and `to` a door that has action points.
    fn door_point(&self, mover: &Thing, to: Target) -> Option<[f32; 3]> {
        let Target::Object(object) = to else {
            return None;
        };
        mover.character.as_ref()?;
        let door = self.view.thing(object)?;
        if door.kind != Some(ObjectKind::Door) {
            return None;
        }
        door.facts.as_ref()?.nearest_use_point(mover.position)
    }

    /// Notes a move of `who` begun at `started` as ended now, `ended` (probes
    /// only).
    #[allow(unused_variables)]
    fn moved(&mut self, thing: &Thing, started: u64, ended: Ended, to: [f32; 3]) {
        #[cfg(feature = "probes")]
        {
            let who = thing.id;
            let stats = self
                .report
                .active_moves
                .remove(&who.0)
                .unwrap_or_else(MoveStats::default);
            let walked_mm = (stats.walked_m * 1000.0)
                .round()
                .clamp(0.0, f64::from(u32::MAX)) as u32;
            let end_gap_mm = (f64::from(flat(thing.position, to)) * 1000.0)
                .round()
                .clamp(0.0, f64::from(u32::MAX)) as u32;
            self.report.moves.push(Moved {
                who,
                from_ms: started,
                to_ms: self.view.now_ms,
                ended,
                at: thing.position.map(|v| v / collision::UNIT),
                to: standing(to),
                held_party: self.held_party(thing),
                route_mm: stats.route_mm,
                walked_mm,
                expected_ms: stats.expected_ms,
                replans: stats.replans,
                bumps: stats.bumps,
                pushes: stats.pushes,
                stand_ticks: stats.stand_ticks,
                door_ticks: stats.door_ticks,
                fallback_ticks: stats.fallback_ticks,
                slide_ticks: stats.slide_ticks,
                pass_ticks: stats.pass_ticks,
                solid_ticks: stats.solid_ticks,
                end_gap_mm,
            });
        }
    }

    /// The next point of a random walk begun at `from` by a creature standing
    /// at `at`, as TSL's executable picks it. The point is a whole number of
    /// metres off `from` along each axis, `WANDER_REACH_M` at most each way,
    /// on the floor there. The creature must walk to it in a straight line
    /// from where it stands, a shut door across the line blocking it, so a
    /// wanderer never paths round a wall or through a door. A blocked line is
    /// shortened and turned (`force::straight_point`). None when no line is
    /// clear.
    fn wander_point(&mut self, from: [f32; 3], at: [f32; 3]) -> Option<[f32; 3]> {
        let wander = &self.book.scripts.wander;
        let reach = wander.reach_m;
        let mut offset = || self.rng.below(2 * reach + 1) as f32 - reach as f32;
        let (dx, dy) = (offset(), offset());
        let mut to = [from[0] + dx, from[1] + dy, at[2]];
        to[2] = (self.view.floor)(to).unwrap_or(at[2]);
        let turn = |first: f32| first * wander.turn_share;
        force::straight_point_with_rules(
            at,
            to,
            (&turn, wander.least_m),
            &mut |n| self.rng.below(n),
            self.view.walks,
            self.book,
        )
    }

    fn goal(&mut self, id: u32, at: [f32; 3], range: f32, run: bool) {
        self.out.goals.insert(
            id,
            Goal {
                point: standing(at),
                range: range / collision::UNIT,
                run,
            },
        );
    }
}

/// Whether `thing` holds a gun (`Character::gunner`).
fn wields_gun(thing: &Thing) -> bool {
    thing.character.is_some_and(|character| character.gunner())
}

/// How near (metres, across the floor) `mover` uses a door from its action
/// point: its personal space plus `DOOR_POINT_REACH`, TSL's
/// `CSWSCreature::GetUseRange` for a door.
fn use_range(mover: &Thing) -> f32 {
    let space = mover
        .facts
        .as_ref()
        .map_or(0.0, |facts| facts.personal_space);
    crate::world::strikes::humanoid_space(space) + crate::target::DOOR_POINT_REACH
}

/// How far above and below a place its floor is looked for (metres,
/// `View::floor`): a step and more.
pub(crate) const FLOOR_SEARCH_M: f32 = 1.0;

/// Where a character's origin would be (units) to stand at `at` (soles,
/// metres): a move's goal.
pub(crate) fn standing(at: [f32; 3]) -> [f32; 3] {
    let mut point = at.map(|v| v / collision::UNIT);
    point[2] -= crate::motion::SOLE_Z;
    point
}

pub(super) use crate::math::flat_distance as flat;

/// Asks the checks of the seats that somebody wants to sit down in.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ask_checks(
    library: &Library,
    state: &mut State,
    view: &View,
    asks: &mut [vehicles::SeatAsk],
    rng: &mut SimRng,
    report: &mut Report,
    out: &mut Out,
    book: &rules::RuleBook,
) {
    let mut step = Step::new((library, view, book), state, rng, report, out);
    for ask in asks {
        ask.lets_in = step.lets_in(Some(&ask.check), ask.craft, ask.who);
    }
}

/// Runs what is due at `view.now_ms`: events waiting, then deferred code
/// by when it is due and the order it was deferred in, then each object's
/// action queue (`RUNS_PER_STEP` script runs at most). What they change
/// in the world goes to `out`.
#[allow(dead_code)]
pub fn run_due(
    library: &Library,
    state: &mut State,
    view: &View,
    casts: &[Cast],
    rng: &mut SimRng,
    report: &mut Report,
    out: &mut Out,
) {
    run_due_with_rules(
        library,
        state,
        view,
        casts,
        rng,
        report,
        out,
        &rules::DEFAULTS,
    );
}

/// [`run_due`] reading a live [`rules::RuleBook`].
#[allow(clippy::too_many_arguments)]
pub fn run_due_with_rules(
    library: &Library,
    state: &mut State,
    view: &View,
    casts: &[Cast],
    rng: &mut SimRng,
    report: &mut Report,
    out: &mut Out,
    book: &rules::RuleBook,
) {
    // Before any script runs, so that only deferred code holds values.
    state.compact();
    let mut step = Step::new((library, view, book), state, rng, report, out);
    let exit = step.choose_party();
    pazaak::step(&mut step);
    // The attacks that begin now: the attacker plays the animation its
    // script named and its target the answer to it (`effects::blows`); a
    // shot's target is struck as its bolt lands (`world::fly`), not before.
    let shot = |strike: &effects::Strike| view.thing(strike.by).is_some_and(wields_gun);
    // A round not yet begun goes with its attacker's or its target's death:
    // the dead act on nothing, and an attack on the dead is over.
    let dead = |who: ObjectId| view.thing(who).is_some_and(Thing::dead);
    step.state
        .strikes
        .retain(|strike| strike.began || !(dead(strike.by) || dead(strike.target)));
    // A swing a round old no longer holds its attacker back.
    step.state
        .swung
        .retain(|_, at| *at + crate::combat::ROUND_MS > view.now_ms);
    for strike in step
        .state
        .strikes
        .iter_mut()
        .filter(|strike| !strike.began && strike.starts_ms() <= view.now_ms)
    {
        strike.began = true;
        if strike.animation != 0 {
            step.state.swung.insert(strike.by.0, strike.starts_ms());
        }
        // A gunner's clip fires its bolts as the table has it.
        if shot(strike)
            && strike.animation != 0
            && let Some(shots) = library.discharge(view.appearance(strike.by), strike.animation)
        {
            strike.shots = shots;
        }
        let answer = match strike.landed {
            true if shot(strike) => None,
            true => Some(effects::blows::HURT),
            false => Some(effects::blows::GUARD),
        };
        // Both are in a fight, the blades lit.
        for who in [strike.by, strike.target] {
            step.out.changes.push(Change::InCombat { who });
            step.out.changes.push(Change::SaberPower {
                who,
                on: true,
                held: false,
            });
        }
        // The target answers with the row its round chose, if any.
        let answered = answer
            .filter(|_| strike.answer < effects::blows::ROWS)
            .map(|kind| (strike.target, kind + strike.answer));
        for (who, play) in [(strike.by, effects::blows::SWING + strike.animation)]
            .into_iter()
            .chain(answered)
        {
            step.out.changes.push(Change::Animate {
                who,
                play: (play, (actions::ROUND_MS / 2) as u32),
                origin: crate::combat::idle::ActingOrigin::Combat,
            });
        }
    }
    // Blows that reach their hit now join the step's effects; one its
    // attacker has landed meanwhile by its own swing (an assured blow on
    // a body it reached) has had its hit. A shot's waits on its bolt a
    // moment more (`effects::SHOT_GRACE_MS`), then lands without it, its
    // target struck then.
    let (due, waiting) = std::mem::take(&mut step.state.strikes)
        .into_iter()
        .partition::<Vec<_>, _>(|strike| {
            let grace = if strike.landed && shot(strike) {
                step.book.force.routines.shot_grace_ms
            } else {
                0
            };
            strike.due_ms + grace <= view.now_ms
        });
    step.state.strikes = waiting;
    for strike in due.iter().filter(|strike| strike.landed && shot(strike)) {
        step.out.changes.push(Change::Struck {
            who: strike.target,
            row: strike.answer,
        });
    }
    let due: Vec<_> = due
        .into_iter()
        .filter(|strike| {
            if !strike.assured {
                return strike.landed;
            }
            let decided = strike.starts_ms();
            view.thing(strike.target)
                .and_then(|victim| victim.character)
                .and_then(|victim| victim.struck)
                .is_none_or(|(by, at)| by != strike.by || at < decided)
        })
        .collect();
    step.state
        .applied
        .extend(due.iter().map(effects::Strike::applied));
    // The step's casts first: their impacts (C10), each its power's impact
    // script run by the caster.
    for cast in casts {
        step.impact(cast);
    }
    step.first_scripts_wait = step.run_pending_and_few_first_scripts();
    // Code already due when its object is destroyed still runs: KOTOR's
    // `DestroyObject` posts its event behind those due before it, so
    // TSL's `a_atrissis`, which defers Atris' own destruction, her
    // handmaidens' and the next module all for one moment as Atris,
    // reaches the next module.
    let due_already: BTreeSet<u64> = (step.state.delayed.iter())
        .filter(|delayed| delayed.due_ms <= view.now_ms)
        .map(|delayed| delayed.order)
        .collect();
    let destroyed_before = step.out.destroyed.len();
    let mut dropped_story_delayed = false;
    while !step.first_scripts_wait && step.runs < RUNS_PER_STEP {
        let Some(due) = step.state.next_due(view.now_ms) else {
            break;
        };
        let due_before_destroyed = || {
            due_already.contains(&due.order)
                && step.out.destroyed[destroyed_before..].contains(&due.caller)
        };
        if step.gone(due.caller) && !due_before_destroyed() {
            dropped_story_delayed |= !due.ai;
            continue;
        }
        step.run_delayed(&due);
    }
    if step.first_scripts_wait {
        // What the queues began earlier goes on.
        step.out.goals.clone_from(&step.state.goals);
        step.out.intents.clone_from(view.intents);
    } else {
        step.advance();
        dialogue::advance(&mut step);
    }
    // QUIRKS.md Q-0767: if a destroyed caller dropped a non-AI delayed command
    // (for example a cutscene NPC destroyed before its delayed `SetGlobalFadeIn`
    // fired) and no conversations, transitions, or story work remain, lift any
    // unlocked covering fade so the player is not stranded on a black screen.
    if dropped_story_delayed
        && !step.out.lost
        && step.out.new_module.is_none()
        && step.out.world_fade_in(view) == crate::snapshot::WorldFadeIn::Done
        && step.state.talk.conversations.is_empty()
        && step.state.talk.asked.is_empty()
        && !step.story_work_pending()
        && let Some(fade) = step.out.fade(view).filter(|fade| fade.out && !fade.locked)
    {
        step.out.fade = Some(fade.lifted(view.now_ms));
        step.report.line(
            "lifted orphaned fade after destroyed caller dropped delayed command".to_string(),
        );
    }
    pazaak::leaving_module(&mut step);
    pazaak::engaged_stop_watching(&mut step);
    step.levels();
    step.state.dress_changed(library.items(), view, step.out);
    light_cutscene_sabers(view, step.state, step.out);
    step.summary_closed();
    step.level_up_dlg();
    sites::travel(&mut step);
    // A module a script started: the party leaves it as this step ends,
    // so its leaving's events run now, in the module they belong to.
    if step.out.new_module.is_some() {
        let events = leaving(view, &step.state.party);
        step.state.pending.extend(events);
        step.run_pending();
    }
    // The screen's script runs the next step, when those made stand.
    state.pending.extend(exit);
    // A planet picked on the galaxy map: the travel script asks for it.
    for &(player, planet) in view.travels {
        if state.galaxy.travels_to(planet) {
            state.galaxy.selected = Some(planet);
            state.pending.push_back(Pending::new(TRAVEL_SCRIPT, player));
        }
    }
}

/// Whether a scripted animation played during a conversation or cutscene
/// should ignite an equipped lightsaber: `ANIMATION_LOOPING_READY` (`19`),
/// `ANIMATION_FIREFORGET_ACTIVATE` (`115`, used by `a_createpcsaber` and
/// `a_atrisweapon` in `262tel`), and TSL's `animations.2da` lightsaber and
/// melee combat, ready, wield, flourish, and saber-throw rows (`10_000 + row`
/// or `20_000 + row`).
fn lights_cutscene_saber(animation: u16) -> bool {
    if matches!(animation, 19 | 115) {
        return true;
    }
    let row = if (10_000..20_000).contains(&animation) {
        animation - 10_000
    } else if (20_000..30_000).contains(&animation) {
        animation - 20_000
    } else {
        return false;
    };
    matches!(row, 69 | 71 | 94..=216 | 376..=378 | 386..=454)
}

/// Ignites an equipped lightsaber when a conversation or cutscene plays a
/// lightsaber-activation, ready, flourish, or combat animation on a creature
/// holding one (`a_createpcsaber` in `262tel`, lightsaber-form training
/// cutscenes in mods like Expanded Jedi Training), unless the same step
/// explicitly called `SetLightsaberPowered` for that creature.
fn light_cutscene_sabers(view: &View, state: &State, out: &mut Out) {
    let talking = !state.talk.conversations.is_empty() || state.has_pending_talk();
    if !talking {
        return;
    }
    let mut to_light: Vec<ObjectId> = Vec::new();
    for change in &out.changes {
        let (who, animation) = match *change {
            Change::Animate {
                who,
                play: (animation, _),
                ..
            }
            | Change::KeepAnimating {
                who,
                play: (animation, _),
            }
            | Change::Gesture {
                who,
                play: (animation, _),
                ..
            } => (who, animation),
            _ => continue,
        };
        if !lights_cutscene_saber(animation) || to_light.contains(&who) {
            continue;
        }
        let explicit_power = out
            .changes
            .iter()
            .any(|c| matches!(c, Change::SaberPower { who: target, .. } if *target == who));
        if explicit_power {
            continue;
        }
        let sheet = out
            .changes
            .iter()
            .rev()
            .find_map(|c| match c {
                Change::Sheet { who: target, sheet } if *target == who => Some(*sheet),
                _ => None,
            })
            .or_else(|| view.thing(who).and_then(|t| t.character).map(|c| c.worn))
            .or_else(|| {
                out.made
                    .iter()
                    .find(|m| m.id == who)
                    .and_then(|m| m.facts.sheet)
            });
        let has_saber = sheet.is_some_and(|sheet| {
            sheet
                .weapons
                .iter()
                .flatten()
                .any(|w| matches!(w.delivery, crate::combat::sheet::Delivery::Saber(_)))
        });
        if has_saber {
            to_light.push(who);
        }
    }
    for who in to_light {
        out.changes.push(Change::SaberPower {
            who,
            on: true,
            held: true,
        });
    }
}

/// The events of the party leaving the module, as KOTOR's leaving runs
/// them (as xoreos runs it): for each PC the area's `OnExit`,
/// then the module's `Mod_OnClientLeav`, the PC their exiting object
/// (`GetExitingObject`).
pub(crate) fn leaving(view: &View, party: &party::Party) -> Vec<Pending> {
    let mains = view.main_characters(party);
    [AREA, MODULE]
        .into_iter()
        .filter_map(|holder| Some((holder, view.hook(holder, Hook::Exit)?)))
        .flat_map(|(holder, script)| {
            mains.iter().map(move |main| Pending {
                entering: Some(*main),
                ..Pending::new(&script, holder)
            })
        })
        .collect()
}

/// Where a companion made for the party stands (metres): `side` metres
/// to the left of one at `at` facing `yaw` (right for a
/// negative `side`).
pub(super) fn beside(at: [f32; 3], yaw: f32, side: f32) -> [f32; 3] {
    let (sin, cos) = crate::math::sin_cos_deg(yaw);
    [at[0] - sin * side, at[1] + cos * side, at[2]]
}

/// A creature of `template` made at `at` facing `yaw`, stocked with its
/// items: in the world from the end of the step (its spawn script runs
/// the next), its id the step's next.
pub(crate) fn make(
    library: &Library,
    state: &mut State,
    out: &mut Out,
    template: &str,
    at: [f32; 3],
    yaw: f32,
) -> Option<ObjectId> {
    // A placeable stands where it is made (a creature's place is its body's),
    // its model turned so its facing is the location's.
    let (facts, yaw) = match library.creature(template) {
        Some(facts) => (facts.clone(), yaw),
        None => {
            let mut facts = (**library.placeable(template)?).clone();
            let yaw = facts.kind.yaw_facing(yaw);
            (facts.position, facts.yaw) = (at, yaw);
            (Arc::new(facts), yaw)
        }
    };
    make_of(library, state, out, facts, at, yaw)
}

/// A waypoint or a store of `facts` (its template's) made at `at` facing
/// `yaw`. KOTOR's `CreateObject` makes one from its UTW or UTM and adds it
/// to the area. A later `StartNewModule` can arrive at the waypoint
/// (TSLRCM's Red Eclipse scene marks where the player stood before it
/// leaves the module), and `OpenStore` can open the store (a mod's merchant
/// makes its store at the player and opens it).
pub(crate) fn make_placed(
    library: &Library,
    state: &mut State,
    out: &mut Out,
    facts: &ObjectData,
    at: [f32; 3],
    yaw: f32,
) -> Option<ObjectId> {
    let mut facts = facts.clone();
    (facts.position, facts.yaw) = (at, yaw);
    make_of(library, state, out, Arc::new(facts), at, yaw)
}

/// An object of `facts` made at `at` facing `yaw` (`make`). None is made when
/// it cannot be numbered (`Out::number`).
fn make_of(
    library: &Library,
    state: &mut State,
    out: &mut Out,
    facts: Arc<ObjectData>,
    at: [f32; 3],
    yaw: f32,
) -> Option<ObjectId> {
    let id = out.number()?;
    let creature = facts.kind == crate::module::ObjectKind::Creature;
    state.stock(library, id.0, &facts.inventory, creature);
    out.made.push(Made {
        id,
        facts,
        at,
        yaw,
        kept: None,
        reach: crate::install::JUMP,
    });
    Some(id)
}

/// Companion `npc` made at `at` facing `yaw` (`SpawnAvailableNPC`, the
/// party selection's pick): as the party table kept it, when it did (its
/// items, career and XP moved on from the creature it was, its sheet and
/// points as they stood, its locals copied from it), else as its template.
///
/// KOTOR's party table keeps a companion's whole creature, its local
/// booleans and numbers with it, and the creature made from the table has
/// them before its spawn script runs. Conversations remember what a
/// companion has said through these locals. Without them, TSL's Bao-Dur
/// greeted the player as a stranger again each time the Ebon Hawk made him
/// anew, and Atton commented on the player's alignment on every arrival.
/// The creature the table kept keeps its own locals too, because the
/// module it stands in may bring it back.
fn make_npc(
    library: &Library,
    view: &View,
    state: &mut State,
    out: &mut Out,
    npc: u8,
    at: [f32; 3],
    yaw: f32,
) -> Option<ObjectId> {
    let slot = state.party.available.get(&npc)?.clone();
    // Of a template this module lacks, the one the table kept.
    let id = match library.creature(&slot.template) {
        Some(_) => make(library, state, out, &slot.template, at, yaw)?,
        None => {
            let facts = crate::pack::creature_of(
                slot.template_data.as_deref()?,
                crate::wire::Versions::THIS_BUILD,
            )
            .ok()?;
            make_of(library, state, out, Arc::new(facts), at, yaw)?
        }
    };
    if let Some(kept) = slot.kept {
        // Its own items, not its template's again.
        for item in state.items.ids_held_by(id.0) {
            state.items.remove(&item);
        }
        for item_id in state.items.ids_held_by(kept.from) {
            if let Some(mut item) = state.items.get_mut(&item_id) {
                item.holder = id.0;
            }
        }
        if let Some(worn) = &kept.worn {
            state.dress_as_kept(id.0, worn);
        }
        if let Some(career) = state.careers.remove(&kept.from) {
            state.careers.insert(id.0, career);
        }
        if let Some(points) = state.unspent.remove(&kept.from) {
            state.unspent.insert(id.0, points);
        }
        if let Some(xp) = state.xp.remove(&kept.from) {
            state.xp.insert(id.0, xp);
        }
        if let Some(hoard) = state.hoards.remove(&kept.from) {
            state.hoards.insert(id.0, hoard);
        }
        if let Some(style) = state.party.ai_styles.remove(&kept.from) {
            state.party.ai_styles.insert(id.0, style);
        }
        state.copy_locals(kept.from, id.0);
        if let Some(made) = out.made.last_mut() {
            made.kept = Some(kept);
        }
    }
    if let Some(slot) = state.party.available.get_mut(&npc) {
        slot.object = Some(id.0);
        // What was kept stands on this creature now: the next one made, with
        // no keep between, takes it from here.
        if let Some(kept) = &mut slot.kept {
            kept.from = id.0;
        }
    }
    // TSL: made from the table, it takes its influence's alignment.
    influence::follow(library, view, state, out, id);
    Some(id)
}

/// Where `who` stands (metres): in the world, or where it was made this
/// step.
fn standing_at(view: &View, out: &Out, who: ObjectId) -> Option<([f32; 3], f32)> {
    match view.thing(who) {
        Some(thing) => Some((thing.position, thing.yaw)),
        None => out
            .made
            .iter()
            .find(|made| made.id == who)
            .map(|made| (made.at, made.yaw)),
    }
}

/// TSL: companion `npc` joined the party on `owner`, so the puppet given
/// to it (`AssignPUP`) comes along: its creature here moved beside it,
/// else made there, and joined (two puppets at most), as the executable's
/// `AddMember` spawns and adds it.
fn puppet_joins(
    library: &Library,
    view: &View,
    state: &mut State,
    out: &mut Out,
    npc: u8,
    owner: ObjectId,
) {
    let Some((pup, puppet)) = state
        .party
        .puppets
        .iter()
        .find(|(_, puppet)| puppet.owner == Some(npc) && !puppet.joined)
        .map(|(pup, puppet)| (*pup, puppet.clone()))
    else {
        return;
    };
    if state.party.puppet_creatures().count() >= party::PUPPETS_JOINED {
        return;
    }
    let Some((at, yaw)) = standing_at(view, out, owner) else {
        return;
    };
    let here = puppet
        .object
        .map(ObjectId)
        .filter(|who| view.thing(*who).is_some());
    let who = match here {
        Some(who) => {
            out.changes.push(Change::Jump {
                who,
                to: at,
                yaw,
                queued: false,
            });
            Some(who)
        }
        None => make(library, state, out, &puppet.template, at, yaw),
    };
    if let (Some(who), Some(slot)) = (who, state.party.puppets.get_mut(&pup)) {
        slot.object = Some(who.0);
        slot.joined = true;
        out.changes.push(Change::Join { who });
    }
}

/// TSL: companion `npc` left the party, so the puppet with it leaves too,
/// its creature fading away (the executable's `RemoveMember`).
fn puppet_leaves(view: &View, state: &mut State, out: &mut Out, npc: u8, book: &rules::RuleBook) {
    for puppet in state.party.puppets.values_mut() {
        if puppet.owner != Some(npc) || !puppet.joined {
            continue;
        }
        puppet.joined = false;
        if let Some(who) = puppet.object.take().map(ObjectId)
            && let Some(thing) = view.thing(who)
        {
            out.changes.push(Change::Leave { who });
            out.changes
                .push(Change::fade_away_with_rules(who, thing.kind, book));
        }
    }
}

/// Whether `who` is in the party: a player's character or a companion
/// that joined.
pub(crate) fn in_party(view: &View, state: &State, who: ObjectId) -> bool {
    view.party.contains(&who) || state.party.creatures().any(|id| id == who.0)
}

/// TSL's forfeit condition `broken` (`party::forfeit`), if in force:
/// kept as the last broken (`GetLastForfeitViolation`) and told to the
/// area's user-defined script (event `forfeit::EVENT`), the act going on.
pub(crate) fn forfeit(view: &View, state: &mut State, broken: u32) {
    if state.party.forfeit & broken == 0 {
        return;
    }
    state.party.violation = broken;
    if let Some(script) = view.hook(AREA, Hook::UserDefined) {
        let mut pending = Pending::new(&script, AREA);
        pending.number = party::forfeit::EVENT;
        state.pending.push_back(pending);
    }
}

/// `who`'s weapon sets swapped (`State::switch_weapons`), each weapon
/// equipped into its new hand as TSL's executable equips it on a swap, so
/// a duel's rules see it (`forfeit_equip`).
pub(crate) fn switch_weapons(
    library: &Library,
    view: &View,
    state: &mut State,
    out: &mut Out,
    who: ObjectId,
) {
    if grappled(view, who) {
        return;
    }
    for moved in state.switch_weapons(out, who.0) {
        forfeit_equip(library, view, state, who, moved);
    }
}

/// Whether `who` is in a grapple finisher, holding or held
/// (`Character::grappled`). Nothing changes the weapons in its hands then:
/// a weapon set switched, a weapon equipped or one taken off. The view would
/// play the new weapon's draw over the finisher's clip.
pub(crate) fn grappled(view: &View, who: ObjectId) -> bool {
    view.thing(who)
        .and_then(|thing| thing.character.as_ref())
        .is_some_and(|character| character.grappled)
}

/// TSL's forfeit conditions a party member `who` equipping `item` into
/// `slot` breaks (`party::forfeit::equipping`).
pub(crate) fn forfeit_equip(
    library: &Library,
    view: &View,
    state: &mut State,
    who: ObjectId,
    (item, slot): (u32, u8),
) {
    if state.party.forfeit == 0 || !in_party(view, state, who) {
        return;
    }
    let broken = state
        .items
        .get(&item)
        .and_then(|held| state.item_facts(library.items(), &held.template))
        .and_then(|facts| {
            let delivery = facts.weapon.map(|weapon| weapon.delivery);
            party::forfeit::equipping(state.party.forfeit, slot, &facts.tag, delivery)
        });
    if let Some(broken) = broken {
        forfeit(view, state, broken);
    }
}

/// What the party table keeps of companion `npc` as its creature stands
/// now (`SaveNPCState`, a member leaving the party), if it stands here.
fn keep_npc(view: &View, state: &mut State, out: &Out, npc: u8) {
    if let Some(who) = state.party.available.get(&npc).and_then(|slot| slot.object) {
        keep_creature(view, state, out, npc, ObjectId(who));
    }
}

/// What the party table keeps of companion `npc` from creature `who` as it
/// stands now (`keep_npc`; TSL's `SaveNPCByObject`, any creature), if it
/// stands here and `npc` is available.
fn keep_creature(view: &View, state: &mut State, out: &Out, npc: u8, who: ObjectId) {
    let worn = worn_slots(state, who.0);
    let Some(slot) = state.party.available.get_mut(&npc) else {
        return;
    };
    let Some(thing) = view.thing(who) else {
        return;
    };
    let Some(c) = thing.character else {
        return;
    };
    slot.kept = Some(party::Kept {
        from: thing.id.0,
        sheet: out.sheet(thing.id, c.worn),
        hp: thing
            .hp
            .map_or(HUNDREDTHS, |(now, _)| now.max(1) * HUNDREDTHS),
        fp: c.fp,
        worn: Some(worn),
        look: c.look,
    });
}

/// The item `holder` wears in each slot (0: none), as the party table keeps
/// it (`party::Kept::worn`).
fn worn_slots(state: &State, holder: u32) -> [u32; crate::inventory::slots::COUNT as usize] {
    let mut worn = [0; crate::inventory::slots::COUNT as usize];
    for (item, held) in state.items.held_by(holder) {
        if let Some(at) = held.slot.and_then(|slot| worn.get_mut(usize::from(slot))) {
            *at = item;
        }
    }
    worn
}

/// What the party table keeps of every available companion whose creature
/// stands in `before` as the party leaves its module, in the party or not,
/// as `keep_creature` keeps one (its sheet, else its template's in
/// `objects`): TSL's executable writes each companion's whole creature into
/// its table at a module change, so 107PER's Kreia, made one-handed beside
/// the party and not in it, is spawned so on the Ebon Hawk.
pub(crate) fn keep_standing(
    state: &mut State,
    before: &crate::snapshot::Snapshot,
    objects: &crate::Instances,
) {
    let standing: Vec<(u8, &crate::snapshot::EntityState)> = (state.party.available.iter())
        .filter_map(|(npc, slot)| {
            let id = slot.object?;
            let entity = before.entities.iter().find(|entity| entity.id.0 == id)?;
            Some((*npc, entity))
        })
        .collect();
    for (npc, entity) in standing {
        let template = || objects.of_entity(entity).and_then(|facts| facts.sheet);
        let (Some(fighter), Some(sheet)) = (entity.fighter, entity.sheet.or_else(template)) else {
            continue;
        };
        let worn = worn_slots(state, entity.id.0);
        if let Some(slot) = state.party.available.get_mut(&npc) {
            slot.kept = Some(party::Kept {
                from: entity.id.0,
                sheet,
                hp: fighter.whole_hp().max(1) * HUNDREDTHS,
                fp: fighter.fp,
                worn: Some(worn),
                look: fighter.look,
            });
        }
    }
}

/// Counts a run's instructions, its fault or its stop at the limit; the
/// int it returned.
fn finish(
    report: &mut Report,
    script: &str,
    outcome: Result<vm::Finished, vm::Fault>,
) -> Option<i32> {
    match outcome {
        Ok(finished) => {
            report.instructions += finished.instructions;
            finished.returned
        }
        Err(fault @ vm::Fault::Budget { .. }) => {
            report.runaways.push(format!("{script}: {fault}"));
            None
        }
        Err(fault @ vm::Fault::Argument { .. }) => {
            report.aborted.push(format!("{script}: {fault}"));
            None
        }
        // A stop the executables make too (`minigame::aborts`): no fault.
        Err(vm::Fault::Host { error, .. }) if error == minigame::ABORTED => None,
        Err(fault) => {
            report.faults.push(format!("{script}: {fault}"));
            None
        }
    }
}

/// An object's name in a trace.
fn name(id: ObjectId) -> String {
    match id {
        MODULE => "the module".into(),
        AREA => "the area".into(),
        ObjectId::INVALID => "nothing".into(),
        ObjectId(id) => format!("#{id}"),
    }
}
