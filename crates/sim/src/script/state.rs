//! What scripts keep between runs (`State`), and its encoding in a save.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use script_ncs::vm::{Deferred, Handle, ObjectId, Value};
use sim_core::{EffectIds, InternId, ItemIds};
use space_api::GeneratedGalaxies;

use super::actions::{Action, Goal, Intent, Queued, Target, Use};
use super::dialogue::Talk;
use super::effects::{Applied, Effect, Strike};
use super::hooks::Hook;
use super::party::Party;
use super::{Cast, SpellEvent, key};
use crate::inventory::Item;
use crate::module::ObjectData;
use crate::remains::Corpse;
use crate::wire::{DecodeError, Reader, Writer};

/// Code a script deferred, waiting to run.
#[derive(Debug, Clone, PartialEq)]
pub struct Delayed {
    /// Sim ms it runs at or after.
    pub due_ms: u64,
    /// The order it was deferred in: ties run first-deferred first.
    pub order: u64,
    /// Whom it runs for (`OBJECT_SELF`).
    pub caller: ObjectId,
    /// The script whose code it is.
    pub script: String,
    pub deferred: Deferred,
    /// The cast whose impact deferred it: its code runs as that impact
    /// (`GetSpellId`, the effects' spell), as KOTOR's does.
    pub spell: Option<Cast>,
    /// The conversation whose script deferred it (`dialogue::running`): a
    /// pause it queues holds that one.
    pub talk: Option<u32>,
    /// The trigger's `OnEnter` the deferring run stems from (`Event::cue`).
    pub cue: Option<super::Cue>,
    /// The minigame run whose thing deferred it (`Event::run`).
    pub run: Option<u8>,
    /// Deferred by a run of its caller's own AI (`Event::ai`): it runs as
    /// that AI still.
    pub ai: bool,
    /// The digest of `script`'s bytes it was deferred from
    /// (`Library::script_digest`); none for a save from before it was kept.
    pub code: Option<[u8; 32]>,
    /// Deferred by a run after it showed the upgrade bench: it waits while
    /// the bench is up (`State::bench_up`), as both games pause under it.
    pub bench: bool,
    /// The cell whose script library owns this deferred closure (`PR 4.0b` / `M1`).
    pub origin_cell: crate::CellId,
}

/// A script to run from its start, for an event: its caller, the object
/// entering or leaving (`GetEnteringObject`, `GetExitingObject`), and the
/// event's number (`GetUserDefinedEventNumber`). Who opened, damaged or
/// killed an object is kept on it (`State::last`); so is, as a notice event
/// runs, what it perceived (`entering`) and how (`perception`).
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub script: String,
    pub caller: ObjectId,
    pub entering: Option<ObjectId>,
    pub number: i32,
    /// A notice event's `perception` kind; 0 for any other event.
    pub perception: u8,
    /// Whether the run is the caller's own AI (`Event::ai`). That is a
    /// user-defined event its AI run signalled to itself, and its dialogue
    /// hook answering a line one of its listen patterns heard (`speak`).
    pub ai: bool,
    /// The companion a guest drives whose own act raised it (a door it
    /// opened or failed to open, a lock it picked, a thing it used): its
    /// run sees that companion lead the party (`Event::leads`).
    pub leads: Option<ObjectId>,
    /// The body whose use raised it (a dialogue hook, an `OnUsed`): a
    /// conversation its run starts is that body's (R1, `Event::asker`).
    pub asker: Option<ObjectId>,
    /// Its `GetRunScriptVar`: the party selection screen's script runs
    /// with `party::ACCEPTED` once a player accepted the party (TSL's
    /// `check_party_gui` keeps the party aboard the Ebon Hawk on 0, the
    /// screen cancelled); 0 for any other.
    pub script_var: i32,
    /// What KOTOR 2's `GetScriptParameter` and `GetScriptStringParameter`
    /// read in the run: the parameters a console command gave the script
    /// (`CheatOrder::Script`); none for any other run.
    pub params: Option<Arc<fmt_odyssey::dlg::Call>>,
    /// The cell whose script library owns this pending script run (`PR 4.0b` / `M1`).
    pub origin_cell: crate::CellId,
    /// A signalled event (`SignalEvent`) waits behind the code deferred
    /// before it: its `State::next` when it was signalled. Code with a lower
    /// `Delayed::order` that is due runs first, as KOTOR keeps both in one
    /// queue. 0 for an event that waits for none.
    pub after: u64,
}

impl Pending {
    pub fn new(script: &str, caller: ObjectId) -> Pending {
        Pending {
            script: script.to_string(),
            caller,
            entering: None,
            number: 0,
            perception: 0,
            ai: false,
            leads: None,
            asker: None,
            script_var: 0,
            params: None,
            origin_cell: crate::CellId::ROOT,
            after: 0,
        }
    }
}

/// The most location, effect or spell event values kept from one step to
/// the next before those no deferred code holds go (`State::compact`).
const VALUES_KEPT: usize = 1024;

/// A spell event value (`EventSpellCastAt`) is a `Value::Event` with this
/// bit and its number in `State::spell_events`; a user-defined event's is
/// its number.
pub(super) const SPELL_EVENT: u32 = 0x4000_0000;

/// A global's value by name, its case aside (KOTOR's global names are
/// one whatever their case: Ebon Hawk's capture sets `Lev_Escape`, the
/// Leviathan's cell block reads `lev_escape`).
pub fn global<'m, V>(globals: &'m BTreeMap<String, V>, name: &str) -> Option<&'m V> {
    globals.get(name).or_else(|| {
        globals
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    })
}

/// A global set by name, its case aside: under the name first written.
pub fn set_global<V>(globals: &mut BTreeMap<String, V>, name: &str, value: V) {
    let key = if globals.contains_key(name) {
        name.to_string()
    } else {
        globals
            .keys()
            .find(|key| key.eq_ignore_ascii_case(name))
            .cloned()
            .unwrap_or_else(|| name.to_string())
    };
    globals.insert(key, value);
}

/// What scripts keep between runs, on the authority; what a save carries.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// Globals by name (`SetGlobalNumber`, `Boolean`, `String`).
    pub numbers: BTreeMap<String, i32>,
    pub booleans: BTreeMap<String, bool>,
    pub strings: BTreeMap<String, String>,
    /// Location globals by name (`SetGlobalLocation`): a place and facing.
    pub places: BTreeMap<String, ([f32; 3], f32)>,
    /// Cell qualification for `places` (`PR 4.0b` / `B6`, defaults to `CellId::ROOT`).
    pub place_cells: BTreeMap<String, crate::CellId>,
    /// The modules whose area the party may not leave for the Ebon Hawk
    /// (`SetAreaUnescapable`).
    pub unescapable: BTreeSet<String>,
    /// What scripts left waiting in each module the party left, by
    /// lowercase name (`Left`).
    pub left: BTreeMap<String, Left>,
    /// Objects' locals: (collision-free owner key, 0 for booleans or 1 for numbers, index).
    pub locals: BTreeMap<(crate::LocalOwnerKey, u8, i32), i32>,
    pub pending: VecDeque<Pending>,
    pub delayed: Vec<Delayed>,
    /// The next `Delayed::order`.
    pub next: u64,
    /// When a script showed the first seat the upgrade bench, while it is
    /// up: the code that script deferred after waits (`Delayed::bench`).
    pub bench_up: Option<u64>,
    /// Each object's action queue, front first.
    pub actions: BTreeMap<u32, Vec<Queued>>,
    /// Location values (position in metres, facing in degrees): a
    /// `Value::Location(Handle(n))` is `locations[n - 1]`.
    pub locations: Vec<([f32; 3], f32)>,
    /// Cell qualification for `locations` (`PR 4.0b` / `B6`, defaults to `CellId::ROOT`).
    pub location_cells: Vec<crate::CellId>,
    /// Who last opened, used, damaged or killed an object
    /// (`engine::last`), for `GetLast…`.
    pub last: BTreeMap<(u32, u8), u32>,
    /// Objects `SetCommandable(FALSE)` made deaf to actions.
    pub uncommandable: BTreeSet<u32>,
    /// Creatures a script called `SetOrientOnClick` on, and whether it
    /// turned their turning in conversations on or off (`turns_on_click`).
    pub orient_on_click: BTreeMap<u32, bool>,
    /// Objects `SetLockOrientationInDialog(TRUE)` keeps from turning toward
    /// the listener in conversations; persists across conversations until
    /// `SetLockOrientationInDialog(FALSE)` removes them.
    pub lock_turn: BTreeSet<u32>,
    /// Objects `SetLockHeadFollowInDialog(TRUE)` keeps from tracking the
    /// listener with their head; persists across conversations until
    /// `SetLockHeadFollowInDialog(FALSE)` removes them.
    pub lock_head: BTreeSet<u32>,
    /// Objects `SetForceAlwaysUpdate(TRUE)` flagged (TSL): a conversation
    /// finds one of them as a line's speaker however far it stands from the
    /// owner (`dialogue::Step::speaker_for`).
    pub always_update: BTreeSet<u32>,
    /// Who stands in each trigger (by the trigger's id), for its enter and
    /// exit events.
    pub occupants: BTreeMap<u32, Vec<u32>>,
    /// The modules whose creatures' spawn scripts have run (once each).
    pub spawned: BTreeSet<String>,
    /// Whom each creature sees and hears now (by the creature's id), for
    /// its notice events and `GetObjectSeen`, `GetObjectHeard`.
    pub perceived: BTreeMap<u32, Perceived>,
    /// When each character in combat ends its round next (sim ms), for
    /// its end-of-round event.
    pub rounds: BTreeMap<u32, u64>,
    /// Effect values (`script::effects`): a `Value::Effect(Handle(n))` is
    /// `effects[n - 1]`.
    pub effects: Vec<Effect>,
    /// Spell event values: a `Value::Event(Handle(SPELL_EVENT | n))` is
    /// `spell_events[n - 1]`.
    pub spell_events: Vec<SpellEvent>,
    /// Effects applied, for the next step's damage pipeline, and lasting
    /// effects to take off (an object, one id or all of them, and how many
    /// applied effects came before: they are carried out in the scripts'
    /// order); the counter of the lasting effects' ids.
    pub applied: Vec<Applied>,
    pub removed: Vec<(u32, Option<u32>, u32)>,
    /// Scripts' bashes struck this step (`Action::Bash`: the door, the
    /// striker), for the next step's blows on objects (`world::objects`).
    pub bashes: Vec<(u32, u32)>,
    pub next_effect: EffectIds,
    /// Who listens to shouts (`SetListening`), and the patterns each
    /// hears with their numbers (`SetListenPattern`).
    pub listening: BTreeSet<u32>,
    pub patterns: BTreeMap<u32, Vec<(String, i32)>>,
    /// The items in play by object id (`inventory::Item`, I19), the counter
    /// of their numbers (`State::take_item_id`), and the party's gold.
    pub items: crate::inventory::Items,
    pub next_item: ItemIds,
    pub gold: i32,
    /// The gold of creatures outside the party, by id
    /// (`GiveGoldToCreature`): left with their remains (`world::remains`).
    pub purses: BTreeMap<u32, i32>,
    /// The party table (`script::party`).
    pub party: Party,
    /// Conversations under way, barks, custom tokens (I18).
    pub talk: Talk,
    /// Objects whose heartbeat `RemoveHeartbeat` took away.
    pub heartless: BTreeSet<u32>,
    /// The trades under way (`OpenStore`, `script::stores`), by player id.
    pub trades: BTreeMap<u32, crate::inventory::Trade>,
    /// The prices of mods in those trades, by player id.
    pub quotes: BTreeMap<u32, super::quotes::Quotes>,
    /// The entry each quest has reached, by lowercase tag, the latest
    /// updated last (`script::journal`).
    pub journal: Vec<(String, i32)>,
    /// XP by holder: the party's pool under `inventory::PARTY`, a creature
    /// outside the party by its id (`script::xp`).
    pub xp: BTreeMap<u32, i32>,
    /// The classes and levels each character took here, by id
    /// (`script::levelling`), and the levels asked for, not yet taken.
    pub careers: BTreeMap<u32, crate::levels::Career>,
    /// The skill points each character left unspent, by id: its next level
    /// adds its own to them (`CSWCLevelUpStats::AddSkillPointsPerLevel`).
    pub unspent: BTreeMap<u32, u8>,
    pub levelling: Vec<(u32, crate::levels::Choices)>,
    /// Blows scripts decided, waiting for their hit (`effects::Strike`).
    pub strikes: Vec<Strike>,
    /// When each attacker's last round's swing began (sim ms): its next
    /// waits a round on (`combat::rounds`).
    pub swung: BTreeMap<u32, u64>,
    /// The facts of items in play whose templates the module's catalog
    /// lacks: made where their template was a module's own (Gadon's papers),
    /// carried on (`SimWorld::install`). KOTOR's item keeps its own data.
    pub known: BTreeMap<String, crate::inventory::ItemFacts>,
    /// Creatures kept after death (`SetIsDestroyable(FALSE)`); the rest
    /// are taken away a while after it (`world::remains`).
    pub kept: BTreeSet<u32>,
    /// The galaxy map's planets (`planetary.2da` rows).
    pub galaxy: Galaxy,
    /// The dead outside the party the engine takes away, by id: when, and
    /// the remains they leave (`world::remains`).
    pub corpses: BTreeMap<u32, Corpse>,
    /// What the last step's queues ask of the next step's minds, by object
    /// id (`script::actions`): where scripted moves route each one, and
    /// whom scripted attacks have it fight. A save carries them, so a
    /// loaded world's first step acts as the saved one's would have.
    pub goals: BTreeMap<u32, Goal>,
    pub intents: BTreeMap<u32, Intent>,
    /// What the step's events are told from (`world::scripts`). A save
    /// carries it, so a loaded world's first step raises the events the
    /// saved one's would have.
    pub watch: Watch,
    /// What scripts changed of how factions stand (`AdjustReputation`),
    /// the game's from then on, in every module.
    pub reputation: std::sync::Arc<crate::module::Adjustments>,
    /// What each trap in play keeps beyond its facts, by the trap's id
    /// (`world::traps`).
    pub traps: BTreeMap<u32, TrapState>,
    /// The skills each seat is using on a trap (`world::traps`), by seat.
    pub skill_uses: BTreeMap<u8, SkillUse>,
    /// TSL's mines set on locks, by the door's or placeable's id
    /// (`world::traps`).
    pub door_mines: BTreeMap<u32, DoorMine>,
    /// When the creatures last looked for traps (sim ms, `world::traps`).
    pub last_detect_ms: u64,
    /// The standard factions scripts gave doors and placeables
    /// (`ChangeToStandardFaction`), by id: what `GetFactionEqual` reads and
    /// whether the party attacks one (`world::objects::attackable`).
    pub factions: BTreeMap<u32, u8>,
    /// Where the loading screens' hints stand: what the games keep in their
    /// saves (`GAMEPLAYHINT`, `STORYHINT`).
    pub hints: Hints,
    /// When each body next perceives (sim ms; its AI's cadence), and the
    /// rolls it holds (`stealth::Rolls`), by id (`world::scripts`).
    pub perception: BTreeMap<u32, (u64, crate::stealth::Rolls)>,
    /// Each area's stealth XP, by its resref (`script::traps`).
    pub stealth_xp: BTreeMap<String, StealthXp>,
    /// When each creature that newly saw the party costs the area's stealth
    /// XP its loss (sim ms), by the creature's id (`world::scripts`).
    pub stealth_loss: BTreeMap<u32, u64>,
    /// The pazaak matches scripts started (`PlayPazaak`, `script::pazaak`),
    /// one a player body, in the order they began; and whether the player
    /// of the last to end won it (`GetLastPazaakResult`).
    pub pazaak: Vec<crate::pazaak::Match>,
    pub pazaak_won: bool,
    /// The party's components and chemicals (TSL's item creation,
    /// `inventory::workshop`).
    pub components: i32,
    pub chemicals: i32,
    /// The components and chemicals of creatures outside the party, by id
    /// (TSL's, `script::workbench`): what was given them, never in their
    /// remains, added to the party's whenever they join it.
    pub hoards: BTreeMap<u32, (i32, i32)>,
    /// The objects TSL's `ForceHeartbeat` ran: the moment (sim ms) their
    /// heartbeat's period counts from since, by id (`world::scripts`).
    pub beats: BTreeMap<u32, u64>,
    /// Whether each area's `DisableTransit` a script set, by module name
    /// (`SetDisableTransit`); the rest keep their ARE's.
    pub transit: BTreeMap<String, bool>,
    /// TSL's movies queued (`QueueMovie`: resref, skippable), which the
    /// next `PlayMovieQueue` plays: KOTOR's client application keeps them,
    /// so they outlast a module change, and no save carries them.
    pub movies: Vec<(String, bool)>,
    /// The `PlayMovieQueue` runs so far, each run's movies one group to a
    /// skip (`notice::Screen::Movie`); not saved.
    pub movie_runs: u16,
    /// Until when (sim ms) a click uses no placeable and starts no
    /// conversation (`NoClicksFor`: KOTOR's client keeps it; not saved).
    pub no_clicks_until: u64,
    /// TSL's `SetKeepStealthInDialog`: a conversation starting leaves its
    /// parties in stealth (KOTOR's client keeps it; not saved).
    pub keep_stealth: bool,
    /// Statuses told that the status summary is still to show: it shows
    /// once no conversation holds the world, and closing it runs
    /// `presentation::SUMMARY_CLOSED` (KOTOR's client keeps it; not saved).
    pub summary_owed: bool,
    /// The map page's return button as `SetReturnStrref` last set it:
    /// shown, label, confirm box. KOTOR's party table does not save it
    /// (`k_sup_guiopen` sets it anew each time an in-game screen opens,
    /// before anything reads it); a save carries it here because the
    /// snapshot does (`Snapshot::screens`), so a loaded world is the one
    /// saved.
    pub return_button: (bool, u32, u32),
    /// KOTOR's encounters as they run, by the encounter's id
    /// (`crate::spawner`): those of the module here (a module left keeps
    /// its own in `left`).
    pub encounters: BTreeMap<u32, crate::spawner::Spawn>,
    /// The creatures encounters made, by the creature's id, each with its
    /// encounter and whether its death or going was counted. Not saved, as
    /// the games' saves keep no such link (QUIRKS.md Q-0261).
    pub encounter_creatures: BTreeMap<u32, crate::spawner::Link>,
    /// The items lying on an area's floor (`CreateItemOnFloor`), by the
    /// item's id: the module whose area it lies in, and where. Each is
    /// held by the area (`AREA`) while it lies there (`State::lying_in`).
    pub floor: BTreeMap<u32, (String, crate::inventory::Lying)>,
    /// What `ChangeItemCost` multiplied the value of every item of a
    /// `baseitems.2da` row by, by the row; the rest are 1. Both executables
    /// keep it on the base item for as long as the game runs, so no save
    /// carries it (not saved).
    pub cost_multipliers: BTreeMap<u16, f32>,
    /// `SetButtonMashCheck`'s number: the server application keeps it, and
    /// only `GetButtonMashCheck` reads it (not saved).
    pub button_mash: i32,
    /// The in-game screen a seat shows now (`SUBSCREEN_ID_*`, 0 none), as
    /// `GetSubScreenID` reads it: KOTOR's client keeps it (not saved).
    pub subscreen: u8,
    /// Whether `StartCreditSequence` or a credits-rolling ending movie has
    /// started: `EndGame(FALSE)` ends the game to the main menu once credits
    /// roll, while any other `EndGame` loses the game (`Snapshot::lost`).
    pub credits_started: bool,
    /// Lowercased datapad templates previously carried by the party (`PARTY`),
    /// persisted across module transitions and saves for UI preview toasts.
    pub seen_templates: BTreeSet<String>,
    /// True after decoding an older save before `seen_templates` existed so
    /// the next step with an item catalog seeds carried datapads (not saved).
    pub(crate) seed_seen_datapads: bool,
    /// Whether the world is a story restore of a module the party was
    /// already in (`saves::Story::restore`) whose first step has not run
    /// yet. `GetLoadFromSaveGame` returns 1 while it is set, as both games
    /// return on a load. The first step clears it once its scripts have
    /// run. A save keeps it, because a restored world can be saved before
    /// its first step.
    pub load_from_save: bool,
    /// Active cell currently stepping this script state (`B2` Opus review; not saved).
    pub current_cell: crate::CellId,
    /// Whether this cell never stops for a conversation (`TimeRule::Shared`;
    /// not saved, because the cell's frame says it).
    pub time_runs_on: bool,
    /// How the fight between ships in this area goes on (`Level::ship_fight`).
    pub ship_fight: Option<crate::minigame::ShipFight>,
    /// What mods added to the campaign.
    pub mods: super::mods::ModCampaign,
}

/// Universe-global campaign partition of [`State`] (`PR 4.0a`).
///
/// Survives across cell activations, demotions, and `StartNewModule` barriers.
/// Every field of [`State`] belongs to **either** [`CampaignScriptState`] or
/// [`CellScriptState`], enforced at compile time via exhaustive destructuring
/// in [`State::split_campaign_cell`] / [`State::join_campaign_cell`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CampaignScriptState {
    pub numbers: BTreeMap<String, i32>,
    pub booleans: BTreeMap<String, bool>,
    pub strings: BTreeMap<String, String>,
    pub places: BTreeMap<String, ([f32; 3], f32)>,
    pub place_cells: BTreeMap<String, crate::CellId>,
    pub unescapable: BTreeSet<String>,
    pub left: BTreeMap<String, Left>,
    pub next: u64,
    pub spawned: BTreeSet<String>,
    pub next_effect: EffectIds,
    pub items: crate::inventory::Items,
    pub next_item: ItemIds,
    pub gold: i32,
    pub party: Party,
    pub talk: super::dialogue::TalkCampaign,
    pub journal: Vec<(String, i32)>,
    pub xp: BTreeMap<u32, i32>,
    pub careers: BTreeMap<u32, crate::levels::Career>,
    pub unspent: BTreeMap<u32, u8>,
    pub levelling: Vec<(u32, crate::levels::Choices)>,
    pub known: BTreeMap<String, crate::inventory::ItemFacts>,
    pub galaxy: Galaxy,
    pub reputation: std::sync::Arc<crate::module::Adjustments>,
    pub hints: Hints,
    pub stealth_xp: BTreeMap<String, StealthXp>,
    pub pazaak_won: bool,
    pub components: i32,
    pub chemicals: i32,
    pub hoards: BTreeMap<u32, (i32, i32)>,
    pub transit: BTreeMap<String, bool>,
    pub movies: Vec<(String, bool)>,
    pub movie_runs: u16,
    pub no_clicks_until: u64,
    pub keep_stealth: bool,
    pub summary_owed: bool,
    pub return_button: (bool, u32, u32),
    pub cost_multipliers: BTreeMap<u16, f32>,
    pub button_mash: i32,
    pub subscreen: u8,
    pub credits_started: bool,
    pub seen_templates: BTreeSet<String>,
    pub(crate) seed_seen_datapads: bool,
    pub load_from_save: bool,
    /// [`State::mods`].
    pub mods: super::mods::ModCampaign,
}

/// Per-cell script state partition of [`State`] (`PR 4.0a`).
///
/// Owned independently by each active [`crate::CellWorld`]. Entity-keyed maps
/// here are migrated cleanly by `rehome()` when an entity crosses cells.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellScriptState {
    pub locals: BTreeMap<(crate::LocalOwnerKey, u8, i32), i32>,
    pub pending: VecDeque<Pending>,
    pub delayed: Vec<Delayed>,
    pub bench_up: Option<u64>,
    pub actions: BTreeMap<u32, Vec<Queued>>,
    pub locations: Vec<([f32; 3], f32)>,
    pub location_cells: Vec<crate::CellId>,
    pub last: BTreeMap<(u32, u8), u32>,
    pub uncommandable: BTreeSet<u32>,
    pub orient_on_click: BTreeMap<u32, bool>,
    pub lock_turn: BTreeSet<u32>,
    pub lock_head: BTreeSet<u32>,
    pub always_update: BTreeSet<u32>,
    pub occupants: BTreeMap<u32, Vec<u32>>,
    pub perceived: BTreeMap<u32, Perceived>,
    pub rounds: BTreeMap<u32, u64>,
    pub effects: Vec<Effect>,
    pub spell_events: Vec<SpellEvent>,
    pub applied: Vec<Applied>,
    pub removed: Vec<(u32, Option<u32>, u32)>,
    pub bashes: Vec<(u32, u32)>,
    pub listening: BTreeSet<u32>,
    pub patterns: BTreeMap<u32, Vec<(String, i32)>>,
    pub purses: BTreeMap<u32, i32>,
    pub talk: super::dialogue::TalkCell,
    pub heartless: BTreeSet<u32>,
    pub trades: BTreeMap<u32, crate::inventory::Trade>,
    pub quotes: BTreeMap<u32, super::quotes::Quotes>,
    pub strikes: Vec<Strike>,
    pub swung: BTreeMap<u32, u64>,
    pub kept: BTreeSet<u32>,
    pub corpses: BTreeMap<u32, Corpse>,
    pub goals: BTreeMap<u32, Goal>,
    pub intents: BTreeMap<u32, Intent>,
    pub watch: Watch,
    pub traps: BTreeMap<u32, TrapState>,
    pub skill_uses: BTreeMap<u8, SkillUse>,
    pub door_mines: BTreeMap<u32, DoorMine>,
    pub last_detect_ms: u64,
    pub factions: BTreeMap<u32, u8>,
    pub perception: BTreeMap<u32, (u64, crate::stealth::Rolls)>,
    pub stealth_loss: BTreeMap<u32, u64>,
    pub pazaak: Vec<crate::pazaak::Match>,
    pub beats: BTreeMap<u32, u64>,
    pub encounters: BTreeMap<u32, crate::spawner::Spawn>,
    pub encounter_creatures: BTreeMap<u32, crate::spawner::Link>,
    pub floor: BTreeMap<u32, (String, crate::inventory::Lying)>,
    /// Active cell currently stepping this cell script state (`B2`; not saved).
    pub current_cell: crate::CellId,
    /// [`State::time_runs_on`].
    pub time_runs_on: bool,
    /// [`State::ship_fight`].
    pub ship_fight: Option<crate::minigame::ShipFight>,
    /// This cell's own `next`, `next_item` and `next_effect`. In a universe of
    /// several cells each counts through its own numbers, so what is kept of a
    /// cell must keep them too.
    pub next: u64,
    pub next_item: ItemIds,
    pub next_effect: EffectIds,
}

impl CellScriptState {
    /// Resets cell-transient script queues and runtime tables when entering a
    /// new module in single-cell mode, returning the count of scripts/queues
    /// left behind. Preserves carried party entity records (`locals`, etc.).
    pub fn reset_for_module_entry(&mut self) -> usize {
        let left =
            self.pending.len() + self.delayed.len() + self.actions.len() + self.strikes.len();
        self.pending.clear();
        self.delayed.clear();
        for id in self.actions.keys() {
            self.uncommandable.remove(id);
        }
        self.actions.clear();
        self.occupants.clear();
        self.perceived.clear();
        self.rounds.clear();
        self.beats.clear();
        self.goals.clear();
        self.intents.clear();
        self.watch = Watch::default();
        self.strikes.clear();
        self.kept.clear();
        self.talk.conversations.clear();
        self.talk.asked.clear();
        self.talk.barks.clear();
        self.talk.picked = None;
        self.trades.clear();
        self.quotes.clear();
        self.ship_fight = None;
        left
    }
}

impl State {
    /// Exhaustively splits [`State`] into its campaign-global and per-cell halves.
    pub fn split_campaign_cell(self) -> (CampaignScriptState, CellScriptState) {
        let State {
            numbers,
            booleans,
            strings,
            places,
            place_cells,
            unescapable,
            left,
            locals,
            pending,
            delayed,
            next,
            bench_up,
            actions,
            locations,
            location_cells,
            last,
            uncommandable,
            orient_on_click,
            lock_turn,
            lock_head,
            always_update,
            occupants,
            spawned,
            perceived,
            rounds,
            effects,
            spell_events,
            applied,
            removed,
            bashes,
            next_effect,
            listening,
            patterns,
            items,
            next_item,
            gold,
            purses,
            party,
            talk,
            heartless,
            trades,
            quotes,
            journal,
            xp,
            careers,
            unspent,
            levelling,
            strikes,
            swung,
            known,
            kept,
            galaxy,
            corpses,
            goals,
            intents,
            watch,
            reputation,
            traps,
            skill_uses,
            door_mines,
            last_detect_ms,
            factions,
            hints,
            perception,
            stealth_xp,
            stealth_loss,
            pazaak,
            pazaak_won,
            components,
            chemicals,
            hoards,
            beats,
            transit,
            movies,
            movie_runs,
            no_clicks_until,
            keep_stealth,
            summary_owed,
            return_button,
            encounters,
            encounter_creatures,
            floor,
            cost_multipliers,
            button_mash,
            subscreen,
            credits_started,
            seen_templates,
            seed_seen_datapads,
            load_from_save,
            current_cell,
            time_runs_on,
            ship_fight,
            mods,
        } = self;
        let (talk_campaign, talk_cell) = talk.split_campaign_cell();
        (
            CampaignScriptState {
                numbers,
                booleans,
                strings,
                places,
                place_cells,
                unescapable,
                left,
                next,
                spawned,
                next_effect,
                items,
                next_item,
                gold,
                party,
                talk: talk_campaign,
                journal,
                xp,
                careers,
                unspent,
                levelling,
                known,
                galaxy,
                // What belongs to one area alone is no part of the campaign.
                reputation: match reputation.allegiances {
                    Some(_) => std::sync::Arc::new(reputation.with_allegiances(None)),
                    None => reputation,
                },
                hints,
                stealth_xp,
                pazaak_won,
                components,
                chemicals,
                hoards,
                transit,
                movies,
                movie_runs,
                no_clicks_until,
                keep_stealth,
                summary_owed,
                return_button,
                cost_multipliers,
                button_mash,
                subscreen,
                credits_started,
                seen_templates,
                seed_seen_datapads,
                load_from_save,
                mods,
            },
            CellScriptState {
                locals,
                pending,
                delayed,
                bench_up,
                actions,
                locations,
                location_cells,
                last,
                uncommandable,
                orient_on_click,
                lock_turn,
                lock_head,
                always_update,
                occupants,
                perceived,
                rounds,
                effects,
                spell_events,
                applied,
                removed,
                bashes,
                listening,
                patterns,
                purses,
                talk: talk_cell,
                heartless,
                trades,
                quotes,
                strikes,
                swung,
                kept,
                corpses,
                goals,
                intents,
                watch,
                traps,
                skill_uses,
                door_mines,
                last_detect_ms,
                factions,
                perception,
                stealth_loss,
                pazaak,
                beats,
                encounters,
                encounter_creatures,
                floor,
                current_cell,
                time_runs_on,
                ship_fight,
                next,
                next_item,
                next_effect,
            },
        )
    }

    /// Rejoins [`CampaignScriptState`] and [`CellScriptState`] losslessly into
    /// [`State`]. The counters are the cell's own (`CellScriptState::next`).
    pub fn join_campaign_cell(campaign: CampaignScriptState, cell: CellScriptState) -> Self {
        let CampaignScriptState {
            numbers,
            booleans,
            strings,
            places,
            place_cells,
            unescapable,
            left,
            next: _,
            spawned,
            next_effect: _,
            items,
            next_item: _,
            gold,
            party,
            talk: talk_campaign,
            journal,
            xp,
            careers,
            unspent,
            levelling,
            known,
            galaxy,
            reputation,
            hints,
            stealth_xp,
            pazaak_won,
            components,
            chemicals,
            hoards,
            transit,
            movies,
            movie_runs,
            no_clicks_until,
            keep_stealth,
            summary_owed,
            return_button,
            cost_multipliers,
            button_mash,
            subscreen,
            credits_started,
            seen_templates,
            seed_seen_datapads,
            load_from_save,
            mods,
        } = campaign;
        let CellScriptState {
            locals,
            pending,
            delayed,
            bench_up,
            actions,
            locations,
            location_cells,
            last,
            uncommandable,
            orient_on_click,
            lock_turn,
            lock_head,
            always_update,
            occupants,
            perceived,
            rounds,
            effects,
            spell_events,
            applied,
            removed,
            bashes,
            listening,
            patterns,
            purses,
            talk: talk_cell,
            heartless,
            trades,
            quotes,
            strikes,
            swung,
            kept,
            corpses,
            goals,
            intents,
            watch,
            traps,
            skill_uses,
            door_mines,
            last_detect_ms,
            factions,
            perception,
            stealth_loss,
            pazaak,
            beats,
            encounters,
            encounter_creatures,
            floor,
            current_cell,
            time_runs_on,
            ship_fight,
            next,
            next_item,
            next_effect,
        } = cell;
        Self {
            numbers,
            booleans,
            strings,
            places,
            place_cells,
            unescapable,
            left,
            locals,
            pending,
            delayed,
            next,
            bench_up,
            actions,
            locations,
            location_cells,
            last,
            uncommandable,
            orient_on_click,
            lock_turn,
            lock_head,
            always_update,
            occupants,
            spawned,
            perceived,
            rounds,
            effects,
            spell_events,
            applied,
            removed,
            bashes,
            next_effect,
            listening,
            patterns,
            items,
            next_item,
            gold,
            purses,
            party,
            talk: super::dialogue::Talk::join_campaign_cell(talk_campaign, talk_cell),
            heartless,
            trades,
            quotes,
            journal,
            xp,
            careers,
            unspent,
            levelling,
            strikes,
            swung,
            known,
            kept,
            galaxy,
            corpses,
            goals,
            intents,
            watch,
            reputation,
            traps,
            skill_uses,
            door_mines,
            last_detect_ms,
            factions,
            hints,
            perception,
            stealth_xp,
            stealth_loss,
            pazaak,
            pazaak_won,
            components,
            chemicals,
            hoards,
            beats,
            transit,
            movies,
            movie_runs,
            no_clicks_until,
            keep_stealth,
            summary_owed,
            return_button,
            encounters,
            encounter_creatures,
            floor,
            cost_multipliers,
            button_mash,
            subscreen,
            credits_started,
            seen_templates,
            seed_seen_datapads,
            load_from_save,
            current_cell,
            time_runs_on,
            ship_fight,
            mods,
        }
    }
}

/// Where the loading screen's hints stand, as the games save them. Each
/// counter is the next row to show in a column of hints. There is one
/// counter for the gameplay hints. KOTOR 1 has one counter for the story
/// hints, which is `story[0]`. KOTOR 2 has one for each planet, picked by
/// the digit its module's name starts with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hints {
    pub gameplay: u8,
    pub story: [u8; 10],
}

impl Hints {
    /// The strref in the column `cell` reads (a row's cell, `None` where it
    /// has no value) at the row `next` names, and `next` one row on. Where
    /// that row has no value the column starts over at its first row, and a
    /// column whose first row has none gives nothing.
    pub fn take_row(next: &mut u8, cell: impl Fn(usize) -> Option<i64>) -> Option<i64> {
        let strref = cell(usize::from(*next)).or_else(|| {
            *next = 0;
            cell(0)
        })?;
        *next = next.wrapping_add(1);
        Some(strref)
    }

    /// KOTOR 2's story hint for the module of `planet` (the digit its name
    /// starts with) in a table of `rows` rows: `hint` of the next row whose
    /// `area` is `planet`, and `next` just past it. The search skips the
    /// rows of other planets, starts over at the first row when it runs
    /// out of rows, and gives up after as many tries as the table has rows.
    pub fn take_planet_row(
        next: &mut u8,
        planet: u8,
        rows: usize,
        area: impl Fn(usize) -> Option<i64>,
        hint: impl Fn(usize) -> Option<i64>,
    ) -> Option<i64> {
        let mut tries = 0;
        loop {
            match area(usize::from(*next)) {
                None => *next = 0,
                Some(found) if found == i64::from(planet) => {
                    let strref = hint(usize::from(*next));
                    *next = next.wrapping_add(1);
                    return strref;
                }
                Some(_) => *next = next.wrapping_add(1),
            }
            if tries > rows {
                return None;
            }
            tries += 1;
        }
    }
}

/// What a skill's use is: on a trap (`world::traps`), or Security on a
/// lock (`world::locks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UseKind {
    Disarm,
    Recover,
    Lay,
    Unlock,
    /// TSL's mine set on a lock (`world::traps`).
    MineDoor,
}

impl UseKind {
    const ALL: [UseKind; 5] = [
        UseKind::Disarm,
        UseKind::Recover,
        UseKind::Lay,
        UseKind::Unlock,
        UseKind::MineDoor,
    ];
}

/// A mine set on a lock (TSL, `world::traps`): who set it, the mine laid
/// at the door or placeable (its id), the kit's blast strength, when it
/// blasts the lock (sim ms), and when a door then opens, once it blasted
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoorMine {
    pub setter: u32,
    pub mine: u32,
    pub strength: u8,
    pub blast_at: u64,
    pub open_at: Option<u64>,
}

/// A skill's use under way: what, by whom, on what (a trap's or a lock's
/// id; a kit's item id to lay), with what (a security spike's item id),
/// from where the user stood (metres), done when.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkillUse {
    pub kind: UseKind,
    pub by: u32,
    pub object: u32,
    pub tool: Option<u32>,
    pub from: [f32; 3],
    pub until: u64,
}

/// A trap's state beyond its facts: the creatures that detected it (for
/// `GetTrapDetectedBy`), and a laid mine's creator, the creator's faction
/// then and its DCs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrapState {
    pub detected_by: Vec<u32>,
    pub creator: Option<u32>,
    pub faction: Option<u8>,
    pub laid: Option<crate::traps::Laid>,
    /// A script disabled it (`SetTrapDisabled`).
    pub disabled: bool,
    /// The Demolitions its creator had as it set it (TSL's
    /// `OwnerDemolitionsSkill`: the total rank then, a signed byte; 0 for
    /// one no creature set): what its blast reads.
    pub owner_demolitions: i8,
}

/// An area's stealth XP (its ARE's, as scripts change it): the most, what
/// is left to award, what a creature seeing the party costs, and whether
/// it is still to be awarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StealthXp {
    pub max: i32,
    pub current: i32,
    pub loss: i32,
    pub enabled: bool,
}

/// The world as the scripts' step last saw it, to tell its events from
/// (`world::scripts`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Watch {
    /// Each character's life as last seen, by id: damage and death.
    pub seen: BTreeMap<u32, Watched>,
    /// When each (victim, attacker)'s attacked and spell-cast-at scripts
    /// last ran (C15).
    pub attacked: BTreeMap<(u32, u32), u64>,
    pub spelled: BTreeMap<(u32, u32), u64>,
    /// The items the party's store and the party members in this cell held
    /// as last seen: what acquire events are told from. Each cell tells its
    /// own, so one item is told once however many cells are active.
    pub held: Option<BTreeSet<u32>>,
}

/// A character's HP and life as last seen, and when its damaged script
/// last ran.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Watched {
    pub hp: i32,
    pub alive: bool,
    pub dead: bool,
    /// When the last hit it took landed (`Fighter::last_attacker`).
    pub hit_at: u64,
    pub damaged_at: Option<u64>,
    /// Staged cutscene damage (in hundredths of a hit point) owed since the
    /// last damaged event (`Source::Script { staged: true, .. }`), which fires
    /// `Hook::Damaged` even while a conversation holds the world without
    /// releasing live-combat damage held back in `hp`.
    pub staged_damage: i32,
}

/// The galaxy map: the planets scripts made available (shown) and
/// selectable (travelled to), and the one last picked (`GetSelectedPlanet`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Galaxy {
    pub available: BTreeSet<u8>,
    pub selectable: BTreeSet<u8>,
    pub selected: Option<u8>,
    pub current: Option<u8>,
    /// The galaxies that a generator fills. The game keeps the generator, its
    /// version and the seed that it began with, so a later version of kjk or of a
    /// mod does not change the star systems of a saved game.
    pub generated: GeneratedGalaxies,
}

impl Galaxy {
    /// A player may travel to `planet`: shown, selectable, and not already occupied.
    pub fn travels_to(&self, planet: u8) -> bool {
        self.current != Some(planet)
            && self.available.contains(&planet)
            && self.selectable.contains(&planet)
    }

    /// The map `ShowGalaxyMap` opens on `planet` (or none), as the screen
    /// shows it, with the `sites` of the star systems it offers.
    pub fn shown(&self, planet: Option<u8>, sites: Vec<InternId>) -> crate::notice::Screen {
        let bits = |planets: &BTreeSet<u8>| {
            planets
                .iter()
                .filter_map(|planet| 1u32.checked_shl(u32::from(*planet)))
                .fold(0, |bits, bit| bits | bit)
        };
        crate::notice::Screen::GalaxyMap {
            planet,
            available: bits(&self.available),
            selectable: bits(&self.selectable),
            sites,
        }
    }
}

/// Whom a creature sees and hears, by id, in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Perceived {
    pub seen: Vec<u32>,
    pub heard: Vec<u32>,
}

impl State {
    /// Whether the spawn script of the object `id` still waits. In a cell that
    /// spreads its first scripts (`spreads_first_scripts`), a creature does
    /// nothing before that script has run.
    pub(crate) fn spawn_script_waits(&self, id: u32, facts: Option<&ObjectData>) -> bool {
        let mut own = (self.pending.iter()).filter(|event| event.caller.0 == id);
        own.any(|event| facts.and_then(|facts| Hook::Spawn.of(facts)) == Some(&event.script))
    }

    /// Whether a conversation has been requested (`talk.asked`) or queued via
    /// `Action::Converse`, so a script-lit lightsaber on a party member is
    /// kept lit across the gap tick before the conversation opens.
    pub fn has_pending_talk(&self) -> bool {
        !self.talk.asked.is_empty()
            || self.actions.values().any(|queue| {
                queue
                    .iter()
                    .any(|queued| matches!(queued.action, Action::Converse { .. }))
            })
    }

    /// Whether `who` turns to a player who uses it to start a conversation:
    /// as a script's last `SetOrientOnClick` set it, else unless its file
    /// says `NotReorienting`. The turns at the starts of lines do not ask
    /// this (`dialogue::lines::face_pair`).
    pub fn turns_on_click(&self, who: u32, not_reorienting: bool) -> bool {
        self.orient_on_click
            .get(&who)
            .copied()
            .unwrap_or(!not_reorienting)
    }

    /// The locals of object `of`, each as its kind (0 for a boolean, 1 for
    /// a number), its index and its value.
    pub(crate) fn locals_of(&self, of: u32) -> impl Iterator<Item = (u8, i32, i32)> + '_ {
        self.locals_of_owner(crate::LocalOwnerKey::Entity(of))
    }

    /// The locals of collision-free owner `owner`.
    pub(crate) fn locals_of_owner(
        &self,
        owner: crate::LocalOwnerKey,
    ) -> impl Iterator<Item = (u8, i32, i32)> + '_ {
        self.locals
            .range((owner.clone(), u8::MIN, i32::MIN)..=(owner, u8::MAX, i32::MAX))
            .map(|((_, kind, index), &value)| (*kind, *index, value))
    }

    /// Copies the local booleans and numbers of object `from` to object
    /// `to`. Object `from` keeps its own.
    pub(super) fn copy_locals(&mut self, from: u32, to: u32) {
        let copied: Vec<((crate::LocalOwnerKey, u8, i32), i32)> = self
            .locals_of(from)
            .map(|(kind, index, value)| ((crate::LocalOwnerKey::Entity(to), kind, index), value))
            .collect();
        self.locals.extend(copied);
    }

    pub(super) fn defer(
        &mut self,
        due_ms: u64,
        caller: ObjectId,
        script: &str,
        deferred: Deferred,
        (spell, talk, cue, run, ai): (
            Option<Cast>,
            Option<u32>,
            Option<super::Cue>,
            Option<u8>,
            bool,
        ),
        code: Option<[u8; 32]>,
    ) {
        self.delayed.push(Delayed {
            due_ms,
            order: self.next,
            caller,
            script: script.to_string(),
            deferred,
            spell,
            talk,
            cue,
            run,
            ai,
            code,
            bench: false,
            origin_cell: self.current_cell,
        });
        self.next += 1;
    }

    /// `dead`'s death script has run at `now`, deferring the code from
    /// order `from` on. Both executables run the death script at once as the
    /// creature dies, and only then post the event that takes its body
    /// away. Of two events due at one moment, the one posted first runs
    /// first. So the code the death script deferred to run at or before the
    /// moment the body goes is kept on the corpse, and the body waits for it
    /// (`remains::take_away`). A death script run late (the step's runs
    /// spent) is measured from the death: its code's times less that delay.
    pub(super) fn after_death_script(&mut self, dead: ObjectId, from: u64, now: u64) {
        let Some(corpse) = self.corpses.get_mut(&dead.0) else {
            return;
        };
        let late = now.saturating_sub(corpse.died_ms);
        let before = (self.delayed.iter())
            .filter(|delayed| delayed.order >= from)
            .filter(|delayed| delayed.due_ms.saturating_sub(late) <= corpse.due_ms)
            .map(|delayed| delayed.order);
        corpse.waits.extend(before);
    }

    /// Whether code `id` deferred (`DelayCommand`, its `OBJECT_SELF`) is
    /// due after `now_ms` and within `within_ms` of it: a scene of its
    /// scripts still to play its next part.
    pub fn due_soon(&self, id: u32, now_ms: u64, within_ms: u64) -> bool {
        self.delayed
            .iter()
            .any(|d| d.caller.0 == id && d.due_ms > now_ms && d.due_ms <= now_ms + within_ms)
    }

    /// Whether `id`'s scripts have something still under way for it: a
    /// conversation asked for with it or queued for it to start
    /// (`ActionStartConversation`), code queued for it (`ActionDoCommand`),
    /// or code it deferred due within `within_ms` (`due_soon`); not its
    /// walks and animations, which an idle creature's own scripts keep
    /// queued. What a use set going has played out once none is.
    pub fn busy(&self, id: u32, now_ms: u64, within_ms: u64) -> bool {
        let queued = self.actions.get(&id).is_some_and(|queue| {
            queue.iter().any(|queued| {
                matches!(queued.action, Action::Converse { .. } | Action::Code { .. })
            })
        });
        queued
            || self.talk.asked.iter().any(|start| start.owner.0 == id)
            || self.due_soon(id, now_ms, within_ms)
    }

    /// The deferred code due at `now_ms` that was deferred first.
    pub(super) fn next_due(&mut self, now_ms: u64) -> Option<Delayed> {
        let at = self.due_at(now_ms, |_| true)?;
        Some(self.delayed.remove(at))
    }

    /// Where in `delayed` the code stands that is due at `now_ms` and was
    /// deferred first, among the code that `wanted` picks.
    pub(super) fn due_at(&self, now_ms: u64, wanted: impl Fn(&Delayed) -> bool) -> Option<usize> {
        self.delayed
            .iter()
            .enumerate()
            .filter(|(_, d)| d.due_ms <= now_ms && !(d.bench && self.bench_up.is_some()))
            .filter(|(_, d)| wanted(d))
            .min_by_key(|(_, d)| (d.due_ms, d.order))
            .map(|(at, _)| at)
    }

    /// The upgrade bench a script showed closed at `now_ms`: the code it
    /// deferred after showing it is due as long after now as it was asked
    /// for, the time the bench was up not counted.
    pub fn bench_closed(&mut self, now_ms: u64) {
        let Some(shown) = self.bench_up.take() else {
            return;
        };
        let held = now_ms.saturating_sub(shown);
        for delayed in self.delayed.iter_mut().filter(|delayed| delayed.bench) {
            delayed.due_ms += held;
            delayed.bench = false;
        }
    }

    /// Appends `action` to `object`'s queue (a script's `Action…`; a
    /// probe's).
    pub fn queue(&mut self, object: ObjectId, action: Action) {
        self.actions.entry(object.0).or_default().push(Queued {
            action,
            started_ms: None,
        });
    }

    /// `object` does `action` before everything else that it has to do.
    pub(crate) fn queue_first(&mut self, object: ObjectId, action: Action) {
        let queued = Queued {
            action,
            started_ms: None,
        };
        self.actions.entry(object.0).or_default().insert(0, queued);
    }

    /// `who` no longer walks to a seat of a vehicle, or not to one of `vehicle`.
    pub(crate) fn forget_seat(&mut self, who: ObjectId, vehicle: Option<ObjectId>) {
        if let Some(queue) = self.actions.get_mut(&who.0) {
            queue.retain(|queued| match queued.action {
                Action::EnterSeat { vehicle: to, .. } => vehicle.is_some_and(|only| only != to),
                _ => true,
            });
        }
    }

    /// `who`'s queue cleared (`host` the host's two bodies, `View::host`).
    /// A pause in it stays: the executables' `ActionPauseConversation`
    /// queues nothing, it sets the object's pause at once, and
    /// `ClearAllActions` only empties the queue (TSL's
    /// `ExecuteCommandActionPauseConversation`, `CSWSObject::ClearAllActions`);
    /// the Star Forge's `k_psta_malaklght` pauses, clears and only then
    /// queues its wait and resume. A resume dropped with it lets the
    /// conversation it would resume go on: nothing else would ever resume it
    /// (K1's `k_ai_master` clears the queue of one clicked by a player who
    /// is not in its conversation).
    pub fn clear_queue(&mut self, who: ObjectId, host: [ObjectId; 2]) {
        let Some(queue) = self.actions.remove(&who.0) else {
            return;
        };
        for queued in queue {
            if let Action::Hold { talk } = queued.action
                && let Some(at) = self.talk.held_by(who, talk, host)
            {
                self.talk.conversations[at].paused = false;
            }
        }
    }

    /// Ends the forced move that `who` is carrying out when a script jumps
    /// it (`JumpToLocation`, `JumpToObject`). The move is dropped only when
    /// it is at the front of the queue and has started. Without this, the
    /// move's timeout would later jump the body back to the place the move
    /// was heading for. Brotherhood of Shadow's `vision3` jumps creatures
    /// that are still on a forced move. The rest of the queue stays,
    /// because KOTOR's `nwscript.nss` says that both routines add the jump
    /// to the top of the action queue. A forced move queued but not yet
    /// started also stays, and it starts after the jump from the new place.
    pub fn end_forced_move(&mut self, who: ObjectId) {
        let Some(queue) = self.actions.get_mut(&who.0) else {
            return;
        };
        let forced_under_way = queue.first().is_some_and(|front| {
            front.started_ms.is_some()
                && matches!(
                    front.action,
                    Action::Move {
                        force_ms: Some(_),
                        ..
                    }
                )
        });
        if forced_under_way {
            queue.remove(0);
        }
        if queue.is_empty() {
            self.actions.remove(&who.0);
        }
    }

    /// A location value for `at` (metres) facing `yaw`: the same handle
    /// for the same place.
    pub(super) fn location(&mut self, at: [f32; 3], yaw: f32) -> Handle {
        let same = |(p, f): &([f32; 3], f32)| {
            p.map(f32::to_bits) == at.map(f32::to_bits) && f.to_bits() == yaw.to_bits()
        };
        if let Some(n) = self.locations.iter().position(same) {
            return Handle(n as u32 + 1);
        }
        self.locations.push((at, yaw));
        Handle(self.locations.len() as u32)
    }

    pub(super) fn location_at(&self, handle: Handle) -> Option<([f32; 3], f32)> {
        let n = usize::try_from(handle.0).ok()?.checked_sub(1)?;
        self.locations.get(n).copied()
    }

    /// Every deferred stack (waiting code and queued code).
    fn stacks(&mut self) -> impl Iterator<Item = &mut Deferred> {
        // The modules left keep theirs too.
        let left = self.left.values_mut().flat_map(|left| {
            left.delayed
                .iter_mut()
                .map(|delayed| &mut delayed.deferred)
                .chain(left.actions.values_mut().flatten().filter_map(queued_code))
        });
        self.delayed
            .iter_mut()
            .map(|delayed| &mut delayed.deferred)
            .chain(self.actions.values_mut().flatten().filter_map(queued_code))
            .chain(left)
    }

    /// Drops the location, effect and spell event values no deferred code
    /// holds, of each kind past `VALUES_KEPT`, renumbering those it holds.
    /// Only while no script runs: a running one's stack holds values too.
    pub(super) fn compact(&mut self) {
        if self.locations.len() > VALUES_KEPT {
            let old = std::mem::take(&mut self.locations);
            self.locations = compact(old, self.stacks(), 0, location_handle);
        }
        if self.effects.len() > VALUES_KEPT {
            let old = std::mem::take(&mut self.effects);
            self.effects = compact(old, self.stacks(), 0, effect_handle);
        }
        if self.spell_events.len() > VALUES_KEPT {
            let old = std::mem::take(&mut self.spell_events);
            self.spell_events = compact(old, self.stacks(), SPELL_EVENT, spell_event_handle);
        }
    }

    /// Copies the location, effect and spell event values that `actions` and
    /// `delayed` refer to, and renumbers the references to match the copy.
    /// Each cell numbers its own values, so code that goes to another cell
    /// takes them along (`put_values`).
    pub(crate) fn take_values(
        &self,
        actions: &mut [Queued],
        delayed: &mut [Delayed],
    ) -> CodeValues {
        CodeValues {
            locations: compact(
                self.locations.clone(),
                code_stacks(actions, delayed),
                0,
                location_handle,
            ),
            effects: compact(
                self.effects.clone(),
                code_stacks(actions, delayed),
                0,
                effect_handle,
            ),
            spell_events: compact(
                self.spell_events.clone(),
                code_stacks(actions, delayed),
                SPELL_EVENT,
                spell_event_handle,
            ),
        }
    }

    /// Adds `values` to this state's own, and points `actions` and `delayed`,
    /// which refer to them, at their numbers here.
    pub(crate) fn put_values(
        &mut self,
        values: CodeValues,
        actions: &mut [Queued],
        delayed: &mut [Delayed],
    ) {
        let CodeValues {
            locations,
            effects,
            spell_events,
        } = values;
        let locations: Vec<Handle> = locations
            .into_iter()
            .map(|(at, yaw)| self.location(at, yaw))
            .collect();
        let effects: Vec<Handle> = effects.into_iter().map(|e| self.effect(e)).collect();
        let spell_events: Vec<Handle> = spell_events
            .into_iter()
            .map(|event| self.spell_event(event))
            .collect();
        let here = |handle: &mut Handle, numbers: &[Handle], bits: u32| {
            let n = usize::try_from(handle.0 & !bits).ok();
            if let Some(now) = n.and_then(|n| numbers.get(n.checked_sub(1)?)) {
                *handle = *now;
            }
        };
        for deferred in code_stacks(actions, delayed) {
            for value in deferred.globals.iter_mut().chain(&mut deferred.locals) {
                if let Some(handle) = location_handle(value) {
                    here(handle, &locations, 0);
                } else if let Some(handle) = effect_handle(value) {
                    here(handle, &effects, 0);
                } else if let Some(handle) = spell_event_handle(value) {
                    here(handle, &spell_events, SPELL_EVENT);
                }
            }
        }
    }

    /// An effect value for `effect`.
    pub(super) fn effect(&mut self, effect: Effect) -> Handle {
        self.effects.push(effect);
        Handle(self.effects.len() as u32)
    }

    pub(super) fn effect_at(&self, handle: Handle) -> Option<&Effect> {
        let n = usize::try_from(handle.0).ok()?.checked_sub(1)?;
        self.effects.get(n)
    }

    /// A spell event value for `event`.
    pub(super) fn spell_event(&mut self, event: SpellEvent) -> Handle {
        self.spell_events.push(event);
        Handle(SPELL_EVENT | self.spell_events.len() as u32)
    }

    pub(super) fn spell_event_at(&self, handle: Handle) -> Option<SpellEvent> {
        if handle.0 & SPELL_EVENT == 0 {
            return None;
        }
        let n = usize::try_from(handle.0 & !SPELL_EVENT)
            .ok()?
            .checked_sub(1)?;
        self.spell_events.get(n).copied()
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.numbers.len() as u32);
        for (name, value) in &self.numbers {
            out.string(name);
            out.u32(*value as u32);
        }
        out.u32(self.booleans.len() as u32);
        for (name, value) in &self.booleans {
            out.string(name);
            out.u8(u8::from(*value));
        }
        out.u32(self.strings.len() as u32);
        for (name, value) in &self.strings {
            out.string(name);
            out.string(value);
        }
        out.u32(self.places.len() as u32);
        for (name, (at, yaw)) in &self.places {
            out.string(name);
            at.iter().for_each(|axis| out.f32(*axis));
            out.f32(*yaw);
        }
        out.u32(self.unescapable.len() as u32);
        for module in &self.unescapable {
            out.string(module);
        }
        out.u32(self.left.len() as u32);
        for (module, left) in &self.left {
            out.string(module);
            left.encode(out);
        }
        out.u32(self.locals.len() as u32);
        for ((owner, kind, index), value) in &self.locals {
            encode_local_owner_key(out, owner);
            out.u8(*kind);
            out.u32(*index as u32);
            out.u32(*value as u32);
        }
        encode_pendings(out, &self.pending);
        encode_delayeds(out, &self.delayed);
        out.u64(self.next);
        out.u64(self.bench_up.unwrap_or(u64::MAX));
        encode_queues(out, &self.actions);
        out.u32(self.locations.len() as u32);
        for (at, yaw) in &self.locations {
            for v in at {
                out.f32(*v);
            }
            out.f32(*yaw);
        }
        out.u32(self.last.len() as u32);
        for ((object, kind), by) in &self.last {
            out.u32(*object);
            out.u8(*kind);
            out.u32(*by);
        }
        for on in [false, true] {
            let objects: Vec<u32> = (self.orient_on_click.iter())
                .filter(|&(_, &set)| set == on)
                .map(|(&object, _)| object)
                .collect();
            out.u32(objects.len() as u32);
            for object in objects {
                out.u32(object);
            }
        }
        out.u32(self.always_update.len() as u32);
        for object in &self.always_update {
            out.u32(*object);
        }
        out.u32(self.lock_turn.len() as u32);
        for object in &self.lock_turn {
            out.u32(*object);
        }
        out.u32(self.lock_head.len() as u32);
        for object in &self.lock_head {
            out.u32(*object);
        }
        out.u32(self.uncommandable.len() as u32);
        for object in &self.uncommandable {
            out.u32(*object);
        }
        out.u32(self.occupants.len() as u32);
        for (trigger, inside) in &self.occupants {
            out.u32(*trigger);
            encode_ids(out, inside);
        }
        out.u32(self.spawned.len() as u32);
        for module in &self.spawned {
            out.string(module);
        }
        out.u32(self.perceived.len() as u32);
        for (creature, perceived) in &self.perceived {
            out.u32(*creature);
            for ids in [&perceived.seen, &perceived.heard] {
                encode_ids(out, ids);
            }
        }
        out.u32(self.rounds.len() as u32);
        for (id, at) in &self.rounds {
            out.u32(*id);
            out.u64(*at);
        }
        out.u32(self.effects.len() as u32);
        for effect in &self.effects {
            effect.encode(out);
        }
        out.u32(self.spell_events.len() as u32);
        for (caster, spell, harmful) in &self.spell_events {
            out.u32(caster.0);
            out.u32(*spell as u32);
            out.u8(u8::from(*harmful));
        }
        out.u32(self.applied.len() as u32);
        for applied in &self.applied {
            applied.encode(out);
        }
        out.u32(self.removed.len() as u32);
        for (object, id, after) in &self.removed {
            out.u32(*object);
            out.u32(id.unwrap_or(u32::MAX));
            out.u32(*after);
        }
        out.u32(self.bashes.len() as u32);
        for (door, by) in &self.bashes {
            out.u32(*door);
            out.u32(*by);
        }
        out.u32(self.next_effect.peek());
        out.u32(self.listening.len() as u32);
        for id in &self.listening {
            out.u32(*id);
        }
        out.u32(self.patterns.len() as u32);
        for (id, patterns) in &self.patterns {
            out.u32(*id);
            out.u32(patterns.len() as u32);
            for (pattern, number) in patterns {
                out.string(pattern);
                out.u32(*number as u32);
            }
        }
        out.u32(self.items.len() as u32);
        for (id, item) in &self.items {
            out.u32(*id);
            item.encode(out);
        }
        out.u32(self.next_item.peek());
        out.u32(self.gold as u32);
        self.party.encode(out);
        self.talk.encode(out);
        out.u32(self.heartless.len() as u32);
        for id in &self.heartless {
            out.u32(*id);
        }
        out.u32(self.trades.len() as u32);
        for (player, trade) in &self.trades {
            out.u32(*player);
            trade.encode(out);
        }
        super::journal::encode_journal(out, &self.journal);
        out.u32(self.xp.len() as u32);
        for (holder, xp) in &self.xp {
            out.u32(*holder);
            out.u32(*xp as u32);
        }
        out.u32(self.careers.len() as u32);
        for (id, career) in &self.careers {
            out.u32(*id);
            out.u32(career.len() as u32);
            for (class, levels) in career {
                out.u8(*class);
                out.u8(*levels);
            }
        }
        out.u32(self.unspent.len() as u32);
        for (id, points) in &self.unspent {
            out.u32(*id);
            out.u8(*points);
        }
        out.u32(self.levelling.len() as u32);
        for (id, choices) in &self.levelling {
            out.u32(*id);
            choices.encode(out);
        }
        out.u32(self.strikes.len() as u32);
        for strike in &self.strikes {
            strike.encode(out);
        }
        out.u32(self.swung.len() as u32);
        for (id, ms) in &self.swung {
            out.u32(*id);
            out.u64(*ms);
        }
        out.u32(self.known.len() as u32);
        for facts in self.known.values() {
            crate::pack::encode_item(facts, out);
        }
        encode_ids(out, &self.kept.iter().copied().collect::<Vec<_>>());
        for planets in [&self.galaxy.available, &self.galaxy.selectable] {
            encode_ids(
                out,
                &planets.iter().map(|p| u32::from(*p)).collect::<Vec<_>>(),
            );
        }
        out.u8(self.galaxy.selected.unwrap_or(u8::MAX));
        encode_corpses(out, &self.corpses);
        out.u32(self.purses.len() as u32);
        for (id, gold) in &self.purses {
            out.u32(*id);
            out.u32(*gold as u32);
        }
        out.u32(self.goals.len() as u32);
        for (id, goal) in &self.goals {
            out.u32(*id);
            for v in goal.point {
                out.f32(v);
            }
            out.f32(goal.range);
            out.u8(u8::from(goal.run));
        }
        out.u32(self.intents.len() as u32);
        for (id, intent) in &self.intents {
            out.u32(*id);
            out.u32(intent.target.0);
            out.u8(u8::from(intent.passive));
            encode_use(out, intent.talent);
        }
        self.watch.encode(out);
        crate::snapshot::encode_standing(&self.reputation, out);
        out.u32(self.traps.len() as u32);
        for (id, trap) in &self.traps {
            out.u32(*id);
            encode_ids(out, &trap.detected_by);
            out.u32(trap.creator.unwrap_or(u32::MAX));
            out.u8(trap.faction.unwrap_or(u8::MAX));
            match trap.laid {
                Some(laid) => out.bytes(&[1, laid.detect_dc, laid.disarm_dc]),
                None => out.bytes(&[0, 0, 0]),
            }
            out.u8(u8::from(trap.disabled));
            out.i8(trap.owner_demolitions);
        }
        out.u64(self.last_detect_ms);
        out.u32(self.perception.len() as u32);
        for (id, (next, rolls)) in &self.perception {
            out.u32(*id);
            out.u64(*next);
            rolls.encode(out);
        }
        out.u32(self.stealth_xp.len() as u32);
        for (area, xp) in &self.stealth_xp {
            out.string(area);
            for value in [xp.max, xp.current, xp.loss] {
                out.u32(value as u32);
            }
            out.u8(u8::from(xp.enabled));
        }
        out.u32(self.stealth_loss.len() as u32);
        for (id, at) in &self.stealth_loss {
            out.u32(*id);
            out.u64(*at);
        }
        out.u32(self.skill_uses.len() as u32);
        for (seat, used) in &self.skill_uses {
            out.u8(*seat);
            out.u8(UseKind::ALL
                .iter()
                .position(|kind| *kind == used.kind)
                .unwrap_or(0) as u8);
            out.u32(used.by);
            out.u32(used.object);
            out.u32(used.tool.unwrap_or(u32::MAX));
            for v in used.from {
                out.f32(v);
            }
            out.u64(used.until);
        }
        out.u32(self.door_mines.len() as u32);
        for (door, mine) in &self.door_mines {
            for id in [*door, mine.setter, mine.mine] {
                out.u32(id);
            }
            out.u8(mine.strength);
            out.u64(mine.blast_at);
            out.u64(mine.open_at.unwrap_or(u64::MAX));
        }
        crate::pazaak::encode_tables(&self.pazaak, out);
        out.u8(u8::from(self.pazaak_won));
        out.u32(self.components as u32);
        out.u32(self.chemicals as u32);
        out.u32(self.hoards.len() as u32);
        for (id, (components, chemicals)) in &self.hoards {
            out.u32(*id);
            out.u32(*components as u32);
            out.u32(*chemicals as u32);
        }
        out.u32(self.beats.len() as u32);
        for (id, at) in &self.beats {
            out.u32(*id);
            out.u64(*at);
        }
        out.u32(self.transit.len() as u32);
        for (module, disabled) in &self.transit {
            out.string(module);
            out.u8(u8::from(*disabled));
        }
        let (show, label, query) = self.return_button;
        out.u8(u8::from(show));
        out.u32(label);
        out.u32(query);
        crate::spawner::encode_spawns(out, &self.encounters);
        out.u32(self.floor.len() as u32);
        for (id, (module, lying)) in &self.floor {
            out.u32(*id);
            out.string(module);
            lying.encode(out);
        }
        out.u32(self.factions.len() as u32);
        for (id, faction) in &self.factions {
            out.u32(*id);
            out.u8(*faction);
        }
        out.u8(self.hints.gameplay);
        self.hints.story.iter().for_each(|row| out.u8(*row));
        out.u8(u8::from(self.credits_started));
        out.u32(self.seen_templates.len() as u32);
        for template in &self.seen_templates {
            out.string(template);
        }
        out.u8(self.galaxy.current.unwrap_or(u8::MAX));
        out.u8(u8::from(self.seed_seen_datapads));
        out.u8(u8::from(self.load_from_save));
        out.u32(self.place_cells.len() as u32);
        for (name, cell) in &self.place_cells {
            out.string(name);
            out.u32(cell.0);
        }
        out.u32(self.location_cells.len() as u32);
        for cell in &self.location_cells {
            out.u32(cell.0);
        }
        self.encode_newest(out);
    }

    /// What `since::save::M5_SPACE_VEHICLES_SHIPS` added at the end.
    pub(crate) fn encode_newest(&self, out: &mut Writer) {
        self.galaxy.generated.encode(out);
        out.u8(u8::from(self.ship_fight.is_some()));
        if let Some(fight) = &self.ship_fight {
            fight.encode(out);
        }
        self.mods.encode(out);
        super::quotes::encode(&self.quotes, out);
    }

    /// An item template's facts in play (`inventory::facts_in_play`).
    /// The player's level as KOTOR 2's scripts keep it in the global
    /// `G_PC_LEVEL`, which a scaled lock reads (`Lock::difficulty`). It is 0
    /// until a script has set it.
    pub fn pc_level(&self) -> i32 {
        self.numbers.get("G_PC_LEVEL").copied().unwrap_or(0)
    }

    /// The DC to open `facts`' lock now (`Lock::difficulty`); 0 for an
    /// object with no lock.
    pub fn lock_dc(&self, facts: &crate::module::ObjectData) -> u8 {
        let level = self.pc_level();
        facts.lock.as_ref().map_or(0, |lock| lock.difficulty(level))
    }

    pub fn item_facts<'a>(
        &'a self,
        catalog: &'a crate::inventory::Catalog,
        template: &str,
    ) -> Option<&'a crate::inventory::ItemFacts> {
        crate::inventory::facts_in_play(catalog, &self.known, template)
    }

    /// `known` for a module whose catalog is `next`, leaving one whose
    /// catalog was `last`: the facts of every item in play `next` lacks,
    /// and of every upgrade fitted to one (TSL's `Item::fitted`).
    pub(crate) fn carry_known(
        &mut self,
        last: &crate::inventory::Catalog,
        next: &crate::inventory::Catalog,
    ) {
        let known = self
            .items
            .values()
            .flat_map(|item| std::iter::once(&item.template).chain(&item.fitted))
            .filter(|template| next.get(template).is_none())
            .filter_map(|template| self.item_facts(last, template).cloned())
            .map(|facts| (facts.template.clone(), facts))
            .collect();
        self.known = known;
        self.items.touch();
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<State, DecodeError> {
        let mut state = State::default();
        for _ in 0..input.u32()? {
            state.numbers.insert(input.string()?, input.u32()? as i32);
        }
        for _ in 0..input.u32()? {
            state.booleans.insert(input.string()?, input.u8()? != 0);
        }
        for _ in 0..input.u32()? {
            state.strings.insert(input.string()?, input.string()?);
        }
        for _ in 0..input.u32()? {
            let name = input.string()?;
            let at = [input.f32()?, input.f32()?, input.f32()?];
            state.places.insert(name, (at, input.f32()?));
        }
        for _ in 0..input.u32()? {
            state.unescapable.insert(input.string()?);
        }
        for _ in 0..input.u32()? {
            let module = input.string()?;
            state.left.insert(module, Left::decode(input)?);
        }
        let has_m4 = input.since(crate::since::save::M4_WORLD_STREAMING);
        for _ in 0..input.u32()? {
            let owner = if has_m4 {
                decode_local_owner_key(input)?
            } else {
                let raw = input.u32()?;
                if (sim_core::id_space::FIRST_ITEM..=sim_core::id_space::ITEM_ID_MAX).contains(&raw)
                {
                    crate::LocalOwnerKey::LegacyHash(raw)
                } else {
                    crate::LocalOwnerKey::Entity(raw)
                }
            };
            let key = (owner, input.u8()?, input.u32()? as i32);
            state.locals.insert(key, input.u32()? as i32);
        }
        state.pending = decode_pendings(input)?;
        state.delayed = decode_delayeds(input)?;
        state.next = input.u64()?;
        if input.since(crate::since::save::FIX_JEDI_FROM_THE_START) {
            state.bench_up = Some(input.u64()?).filter(|shown| *shown != u64::MAX);
        }
        state.actions = decode_queues(input)?;
        for _ in 0..input.u32()? {
            let at = [input.f32()?, input.f32()?, input.f32()?];
            state.locations.push((at, input.f32()?));
        }
        for _ in 0..input.u32()? {
            let key = (input.u32()?, input.u8()?);
            state.last.insert(key, input.u32()?);
        }
        for _ in 0..input.u32()? {
            state.orient_on_click.insert(input.u32()?, false);
        }
        if input.since(crate::since::save::FIX_1003_NOT_REORIENTING) {
            for _ in 0..input.u32()? {
                state.orient_on_click.insert(input.u32()?, true);
            }
        }
        if input.since(crate::since::save::CLAUDE_TSL_ONDERON) {
            for _ in 0..input.u32()? {
                state.always_update.insert(input.u32()?);
            }
        }
        if input.since(crate::since::save::TSL_CUTSCENE_VALIDATION) {
            for _ in 0..input.u32()? {
                state.lock_turn.insert(input.u32()?);
            }
            for _ in 0..input.u32()? {
                state.lock_head.insert(input.u32()?);
            }
        }
        for _ in 0..input.u32()? {
            state.uncommandable.insert(input.u32()?);
        }
        for _ in 0..input.u32()? {
            let trigger = input.u32()?;
            state.occupants.insert(trigger, decode_ids(input)?);
        }
        for _ in 0..input.u32()? {
            state.spawned.insert(input.string()?);
        }
        for _ in 0..input.u32()? {
            let creature = input.u32()?;
            let seen = decode_ids(input)?;
            let heard = decode_ids(input)?;
            state.perceived.insert(creature, Perceived { seen, heard });
        }
        for _ in 0..input.u32()? {
            state.rounds.insert(input.u32()?, input.u64()?);
        }
        for _ in 0..input.u32()? {
            state.effects.push(Effect::decode(input)?);
        }
        for _ in 0..input.u32()? {
            let caster = ObjectId(input.u32()?);
            let spell = input.u32()? as i32;
            state.spell_events.push((caster, spell, input.u8()? != 0));
        }
        for _ in 0..input.u32()? {
            state.applied.push(Applied::decode(input)?);
        }
        for _ in 0..input.u32()? {
            let object = input.u32()?;
            let id = Some(input.u32()?).filter(|id| *id != u32::MAX);
            state.removed.push((object, id, input.u32()?));
        }
        for _ in 0..input.u32()? {
            state.bashes.push((input.u32()?, input.u32()?));
        }
        state.next_effect = EffectIds::alone(input.u32()?);
        for _ in 0..input.u32()? {
            state.listening.insert(input.u32()?);
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let patterns = (0..input.u32()?)
                .map(|_| Ok((input.string()?, input.u32()? as i32)))
                .collect::<Result<_, DecodeError>>()?;
            state.patterns.insert(id, patterns);
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            state.items.insert(id, Item::decode(input)?);
        }
        state.next_item = ItemIds::alone(input.u32()?);
        state.gold = input.u32()? as i32;
        state.party = Party::decode(input)?;
        state.talk = Talk::decode(input)?;
        for _ in 0..input.u32()? {
            state.heartless.insert(input.u32()?);
        }
        for _ in 0..input.u32()? {
            let player = input.u32()?;
            state
                .trades
                .insert(player, crate::inventory::Trade::decode(input)?);
        }
        state.journal = super::journal::decode_journal(input)?;
        for _ in 0..input.u32()? {
            state.xp.insert(input.u32()?, input.u32()? as i32);
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let career = (0..input.u32()?)
                .map(|_| Ok((input.u8()?, input.u8()?)))
                .collect::<Result<_, DecodeError>>()?;
            state.careers.insert(id, career);
        }
        if input.since(crate::since::save::TSL_BUGS) {
            for _ in 0..input.u32()? {
                state.unspent.insert(input.u32()?, input.u8()?);
            }
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let choices = crate::levels::Choices::decode(input)?;
            state.levelling.push((id, choices));
        }
        for _ in 0..input.u32()? {
            state.strikes.push(Strike::decode(input)?);
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            state.swung.insert(id, input.u64()?);
        }
        for _ in 0..input.u32()? {
            let facts = crate::pack::decode_item(input)?;
            state.known.insert(facts.template.clone(), facts);
        }
        state.kept = decode_ids(input)?.into_iter().collect();
        let mut planets = || -> Result<BTreeSet<u8>, DecodeError> {
            Ok(decode_ids(input)?
                .into_iter()
                .filter_map(|p| u8::try_from(p).ok())
                .collect())
        };
        state.galaxy.available = planets()?;
        state.galaxy.selectable = planets()?;
        state.galaxy.selected = Some(input.u8()?).filter(|p| *p != u8::MAX);
        state.corpses = decode_corpses(input)?;
        for _ in 0..input.u32()? {
            state.purses.insert(input.u32()?, input.u32()? as i32);
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let goal = Goal {
                point: [input.f32()?, input.f32()?, input.f32()?],
                range: input.f32()?,
                run: input.u8()? != 0,
            };
            state.goals.insert(id, goal);
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let intent = Intent {
                target: ObjectId(input.u32()?),
                passive: input.u8()? != 0,
                talent: decode_use(input)?,
            };
            state.intents.insert(id, intent);
        }
        state.watch = Watch::decode(input)?;
        let by_cell = input.since(crate::since::save::REPUTATION_HELD);
        let rep = std::sync::Arc::make_mut(&mut state.reputation);
        let count = input.u32()?;
        for _ in 0..crate::snapshot::standings_in(count) {
            let (a, b, by) = (input.u8()?, input.u8()?, input.u16()? as i16);
            if by_cell {
                rep.insert((a, b), by);
            } else {
                rep.extend(crate::module::adjustment_cells(a, b, by));
            }
        }
        crate::snapshot::decode_after_standings(input, count, rep)?;
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let detected_by = decode_ids(input)?;
            let creator = Some(input.u32()?).filter(|id| *id != u32::MAX);
            let faction = Some(input.u8()?).filter(|faction| *faction != u8::MAX);
            let [laid, detect_dc, disarm_dc] = input.array()?;
            let trap = TrapState {
                detected_by,
                creator,
                faction,
                laid: (laid != 0).then_some(crate::traps::Laid {
                    detect_dc,
                    disarm_dc,
                }),
                disabled: input.u8()? != 0,
                owner_demolitions: input.i8()?,
            };
            state.traps.insert(id, trap);
        }
        state.last_detect_ms = input.u64()?;
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let next = input.u64()?;
            state
                .perception
                .insert(id, (next, crate::stealth::Rolls::decode(input)?));
        }
        for _ in 0..input.u32()? {
            let area = input.string()?;
            let xp = StealthXp {
                max: input.u32()? as i32,
                current: input.u32()? as i32,
                loss: input.u32()? as i32,
                enabled: input.u8()? != 0,
            };
            state.stealth_xp.insert(area, xp);
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            state.stealth_loss.insert(id, input.u64()?);
        }
        for _ in 0..input.u32()? {
            let seat = input.u8()?;
            let at = input.at();
            let kind = *UseKind::ALL
                .get(usize::from(input.u8()?))
                .ok_or_else(|| input.invalid("skill use", at))?;
            let used = SkillUse {
                kind,
                by: input.u32()?,
                object: input.u32()?,
                tool: optional_id(input)?.map(|id| id.0),
                from: [input.f32()?, input.f32()?, input.f32()?],
                until: input.u64()?,
            };
            state.skill_uses.insert(seat, used);
        }
        for _ in 0..input.u32()? {
            let door = input.u32()?;
            let mine = DoorMine {
                setter: input.u32()?,
                mine: input.u32()?,
                strength: input.u8()?,
                blast_at: input.u64()?,
                open_at: Some(input.u64()?).filter(|at| *at != u64::MAX),
            };
            state.door_mines.insert(door, mine);
        }
        state.pazaak = crate::pazaak::decode_tables(input)?;
        state.pazaak_won = input.u8()? != 0;
        state.components = input.u32()? as i32;
        state.chemicals = input.u32()? as i32;
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let hoard = (input.u32()? as i32, input.u32()? as i32);
            state.hoards.insert(id, hoard);
        }
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            state.beats.insert(id, input.u64()?);
        }
        for _ in 0..input.u32()? {
            let module = input.string()?;
            state.transit.insert(module, input.u8()? != 0);
        }
        state.return_button = (input.u8()? != 0, input.u32()?, input.u32()?);
        state.encounters = crate::spawner::decode_spawns(input)?;
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let module = input.string()?;
            let lying = crate::inventory::Lying::decode(input)?;
            state.floor.insert(id, (module, lying));
        }
        if input.since(crate::since::save::FIX_ISSUE_366) {
            for _ in 0..input.u32()? {
                let id = input.u32()?;
                state.factions.insert(id, input.u8()?);
            }
        }
        if input.since(crate::since::save::FIX_648) {
            state.hints.gameplay = input.u8()?;
            for row in &mut state.hints.story {
                *row = input.u8()?;
            }
        }
        if input.since(crate::since::save::FIX_MANAAN_BUGS) {
            state.credits_started = input.u8()? != 0;
        }
        if input.since(crate::since::save::PERAGUS_TELOS_2026_12_04) {
            for _ in 0..input.u32()? {
                state.seen_templates.insert(input.string()?);
            }
            state.galaxy.current = Some(input.u8()?).filter(|p| *p != u8::MAX);
            state.seed_seen_datapads = input.u8()? != 0;
        } else {
            state.seed_seen_datapads = true;
        }
        if input.since(crate::since::save::VANILLA_IMPORT_PHASE_2A_STORY) {
            state.load_from_save = input.u8()? != 0;
        }
        if input.since(crate::since::save::M4_WORLD_STREAMING) {
            for _ in 0..input.u32()? {
                let name = input.string()?;
                state.place_cells.insert(name, crate::CellId(input.u32()?));
            }
            for _ in 0..input.u32()? {
                state.location_cells.push(crate::CellId(input.u32()?));
            }
        } else {
            let promoted: Vec<((crate::LocalOwnerKey, u8, i32), i32)> = state
                .locals
                .iter()
                .filter_map(|((owner, kind, idx), &val)| match owner {
                    crate::LocalOwnerKey::LegacyHash(raw) if state.items.contains_key(raw) => {
                        Some(((crate::LocalOwnerKey::Entity(*raw), *kind, *idx), val))
                    }
                    _ => None,
                })
                .collect();
            for ((new_owner, kind, idx), val) in promoted {
                if let crate::LocalOwnerKey::Entity(raw) = new_owner {
                    state
                        .locals
                        .remove(&(crate::LocalOwnerKey::LegacyHash(raw), kind, idx));
                }
                state.locals.insert((new_owner, kind, idx), val);
            }
        }
        if input.since(crate::since::save::M5_SPACE_VEHICLES_SHIPS) {
            state.galaxy.generated = GeneratedGalaxies::decode(input)?;
            if input.u8()? != 0 {
                state.ship_fight = Some(crate::minigame::ShipFight::decode(input)?);
            }
            state.mods = super::mods::ModCampaign::decode(input)?;
            state.quotes = super::quotes::decode(input)?;
        }
        Ok(state)
    }
}

impl Watch {
    fn encode(&self, out: &mut Writer) {
        out.u32(self.seen.len() as u32);
        for (id, watched) in &self.seen {
            out.u32(*id);
            out.u32(watched.hp as u32);
            out.u8(u8::from(watched.alive)
                | u8::from(watched.dead) << 1
                | u8::from(watched.staged_damage > 0) << 2);
            out.u64(watched.hit_at);
            out.u64(watched.damaged_at.unwrap_or(u64::MAX));
            if watched.staged_damage > 0 {
                out.u32(watched.staged_damage as u32);
            }
        }
        for last in [&self.attacked, &self.spelled] {
            out.u32(last.len() as u32);
            for ((victim, by), at) in last {
                out.u32(*victim);
                out.u32(*by);
                out.u64(*at);
            }
        }
        match &self.held {
            Some(held) => {
                out.u8(1);
                encode_ids(out, &held.iter().copied().collect::<Vec<_>>());
            }
            None => out.u8(0),
        }
    }

    fn decode(input: &mut Reader) -> Result<Watch, DecodeError> {
        let mut watch = Watch::default();
        for _ in 0..input.u32()? {
            let id = input.u32()?;
            let hp = input.u32()? as i32;
            let life = input.u8()?;
            let watched = Watched {
                hp,
                alive: life & 1 != 0,
                dead: life & 2 != 0,
                hit_at: input.u64()?,
                damaged_at: Some(input.u64()?).filter(|at| *at != u64::MAX),
                staged_damage: if life & 4 != 0 {
                    input.u32()? as i32
                } else {
                    0
                },
            };
            watch.seen.insert(id, watched);
        }
        for last in [&mut watch.attacked, &mut watch.spelled] {
            for _ in 0..input.u32()? {
                let key = (input.u32()?, input.u32()?);
                last.insert(key, input.u64()?);
            }
        }
        if input.u8()? != 0 {
            watch.held = Some(decode_ids(input)?.into_iter().collect());
        }
        Ok(watch)
    }
}

fn encode_ids(out: &mut Writer, ids: &[u32]) {
    out.u32(ids.len() as u32);
    for id in ids {
        out.u32(*id);
    }
}

fn decode_ids(input: &mut Reader) -> Result<Vec<u32>, DecodeError> {
    (0..input.u32()?).map(|_| input.u32()).collect()
}

/// The values that a character's queued and deferred code refers to
/// (`State::take_values`).
#[derive(Default)]
pub(crate) struct CodeValues {
    pub locations: Vec<([f32; 3], f32)>,
    effects: Vec<Effect>,
    spell_events: Vec<SpellEvent>,
}

fn queued_code(queued: &mut Queued) -> Option<&mut Deferred> {
    match &mut queued.action {
        Action::Code { deferred, .. } => Some(deferred),
        _ => None,
    }
}

/// The stacks of one character's queued and deferred code.
fn code_stacks<'a>(
    actions: &'a mut [Queued],
    delayed: &'a mut [Delayed],
) -> impl Iterator<Item = &'a mut Deferred> {
    actions
        .iter_mut()
        .filter_map(queued_code)
        .chain(delayed.iter_mut().map(|delayed| &mut delayed.deferred))
}

fn location_handle(value: &mut Value) -> Option<&mut Handle> {
    match value {
        Value::Location(handle) => Some(handle),
        _ => None,
    }
}

fn effect_handle(value: &mut Value) -> Option<&mut Handle> {
    match value {
        Value::Effect(handle) => Some(handle),
        _ => None,
    }
}

fn spell_event_handle(value: &mut Value) -> Option<&mut Handle> {
    match value {
        Value::Event(handle) if handle.0 & SPELL_EVENT != 0 => Some(handle),
        _ => None,
    }
}

/// Keeps only the values of `old` a deferred stack holds (`pick` gives a
/// cell's handle into them: `bits` and the value's number from 1),
/// renumbered there.
fn compact<'a, T: Clone>(
    old: Vec<T>,
    stacks: impl Iterator<Item = &'a mut Deferred>,
    bits: u32,
    pick: fn(&mut Value) -> Option<&mut Handle>,
) -> Vec<T> {
    let mut kept: BTreeMap<u32, u32> = BTreeMap::new();
    let mut fresh = Vec::new();
    for deferred in stacks {
        for cell in deferred.globals.iter_mut().chain(&mut deferred.locals) {
            if let Some(handle) = pick(cell)
                && let Some(value) = usize::try_from(handle.0 & !bits)
                    .ok()
                    .and_then(|n| old.get(n.checked_sub(1)?))
            {
                let n = *kept.entry(handle.0).or_insert_with(|| {
                    fresh.push(value.clone());
                    fresh.len() as u32
                });
                *handle = Handle(bits | n);
            }
        }
    }
    fresh
}

/// A conversation's id, `u32::MAX` for none.
fn optional_talk(input: &mut Reader) -> Result<Option<u32>, DecodeError> {
    Ok(Some(input.u32()?).filter(|id| *id != u32::MAX))
}

fn optional_id(input: &mut Reader) -> Result<Option<ObjectId>, DecodeError> {
    Ok(Some(input.u32()?)
        .filter(|id| *id != u32::MAX)
        .map(ObjectId))
}

fn encode_cast(out: &mut Writer, cast: Option<&Cast>) {
    let Some(cast) = cast else {
        out.u8(0);
        return;
    };
    out.u8(1);
    out.u32(cast.caster.0);
    out.u16(cast.row);
    out.u32(cast.target.0);
    for axis in cast.at {
        out.f32(axis);
    }
    out.u32(cast.caught.len() as u32);
    for id in &cast.caught {
        out.u32(id.0);
    }
    out.u8(u8::from(cast.from_item));
    match cast.area_effect {
        Some(aoe) => {
            out.u8(1);
            out.u32(aoe.creator.0);
            out.u32(aoe.stored_dc as u32);
            out.u16(aoe.last_power.unwrap_or(u16::MAX));
            out.u8(aoe.level);
        }
        None => out.u8(0),
    }
    out.u8(u8::from(cast.delivery == super::CastDelivery::Script));
}

fn decode_cast(input: &mut Reader) -> Result<Option<Cast>, DecodeError> {
    if input.u8()? == 0 {
        return Ok(None);
    }
    let caster = ObjectId(input.u32()?);
    let row = input.u16()?;
    let target = ObjectId(input.u32()?);
    let at = [input.f32()?, input.f32()?, input.f32()?];
    let caught = (0..input.u32()?)
        .map(|_| input.u32().map(ObjectId))
        .collect::<Result<_, _>>()?;
    let (from_item, area_effect) = if input.since(crate::since::save::PHASE5_9G_FORCE_RULES) {
        let from_item = input.u8()? != 0;
        let area_effect = if input.u8()? != 0 {
            let creator = ObjectId(input.u32()?);
            let stored_dc = input.u32()? as i32;
            let last_power = Some(input.u16()?).filter(|&r| r != u16::MAX);
            let level = input.u8()?;
            Some(super::AreaEffectCast {
                creator,
                stored_dc,
                last_power,
                level,
            })
        } else {
            None
        };
        (from_item, area_effect)
    } else {
        (false, None)
    };
    let by_script = input.since(crate::since::save::CLASSIC_FORCE_PUSH) && input.u8()? != 0;
    let delivery = if by_script {
        super::CastDelivery::Script
    } else {
        super::CastDelivery::RealTime
    };
    Ok(Some(Cast {
        caster,
        row,
        target,
        at,
        caught,
        rolled: Vec::new(),
        from_item,
        area_effect,
        delivery,
    }))
}

fn encode_deferred(out: &mut Writer, deferred: &Deferred) {
    out.u32(deferred.resume);
    for cells in [&deferred.globals, &deferred.locals] {
        out.u32(cells.len() as u32);
        for cell in cells {
            encode_value(out, cell);
        }
    }
}

fn decode_deferred(input: &mut Reader) -> Result<Deferred, DecodeError> {
    let resume = input.u32()?;
    let mut cells = || -> Result<Vec<Value>, DecodeError> {
        (0..input.u32()?).map(|_| decode_value(input)).collect()
    };
    let (globals, locals) = (cells()?, cells()?);
    Ok(Deferred {
        resume,
        globals,
        locals,
    })
}

fn encode_target(out: &mut Writer, target: &Target) {
    match target {
        Target::Object(id) => {
            out.u8(0);
            out.u32(id.0);
        }
        Target::Point(at, yaw) => {
            out.u8(1);
            for v in at {
                out.f32(*v);
            }
            out.f32(*yaw);
        }
    }
}

fn decode_target(input: &mut Reader) -> Result<Target, DecodeError> {
    let at = input.at();
    Ok(match input.u8()? {
        0 => Target::Object(ObjectId(input.u32()?)),
        1 => Target::Point([input.f32()?, input.f32()?, input.f32()?], input.f32()?),
        _ => return Err(input.invalid("action target", at)),
    })
}

/// A talent: its kind (0 a power, 1 a feat, 255 none) and row.
fn encode_use(out: &mut Writer, talent: Option<Use>) {
    let (kind, row) = match talent {
        Some(Use::Power(row)) => (0, row),
        Some(Use::Feat(row)) => (1, row),
        None => (u8::MAX, 0),
    };
    out.u8(kind);
    out.u16(row);
}

fn decode_use(input: &mut Reader) -> Result<Option<Use>, DecodeError> {
    let kind = input.u8()?;
    let row = input.u16()?;
    Ok(match kind {
        0 => Some(Use::Power(row)),
        u8::MAX => None,
        _ => Some(Use::Feat(row)),
    })
}

fn encode_action(out: &mut Writer, action: &Action) {
    match action {
        Action::Code {
            script,
            deferred,
            ai,
            code,
            origin_cell,
        } => {
            out.u8(0);
            out.string(script);
            encode_deferred(out, deferred);
            out.u8(u8::from(*ai));
            encode_code(out, *code);
            out.u32(origin_cell.0);
        }
        Action::Wait { ms } => {
            out.u8(1);
            out.u32(*ms);
        }
        Action::Animate { animation, ms } => {
            out.u8(9);
            out.u16(*animation);
            out.u32(*ms);
        }
        Action::Move {
            to,
            run,
            range,
            force_ms,
        } => {
            out.u8(2);
            encode_target(out, to);
            out.u8(u8::from(*run));
            out.f32(*range);
            out.u32(force_ms.unwrap_or(u32::MAX));
        }
        Action::Jump { to } => {
            out.u8(3);
            encode_target(out, to);
        }
        Action::Door { door, open } => {
            out.u8(4);
            out.u32(door.0);
            out.u8(u8::from(*open));
        }
        Action::Lock { object, locked } => {
            out.u8(12);
            out.u32(object.0);
            out.u8(u8::from(*locked));
        }
        Action::UseObject { object } => {
            out.u8(13);
            out.u32(object.0);
        }
        Action::Bash { door } => {
            out.u8(14);
            out.u32(door.0);
        }
        Action::SwitchWeapons => out.u8(15),
        Action::Instant { routine } => {
            out.u8(5);
            out.string(routine);
        }
        Action::Attack { target, passive } => {
            out.u8(6);
            out.u32(target.0);
            out.u8(u8::from(*passive));
        }
        Action::RandomWalk { from, to } => {
            out.u8(8);
            for point in [from, to] {
                match point {
                    Some(point) => {
                        out.u8(1);
                        for v in point {
                            out.f32(*v);
                        }
                    }
                    None => out.u8(0),
                }
            }
        }
        Action::Converse {
            with,
            dialog,
            asker,
            cue,
            after_talk,
        } => {
            out.u8(10);
            out.u32(with.0);
            out.string(dialog);
            out.u32(asker.map_or(u32::MAX, |id| id.0));
            encode_cue(out, *cue);
            out.u32(after_talk.unwrap_or(u32::MAX));
        }
        Action::Hold { talk } => {
            out.u8(11);
            out.u32(talk.unwrap_or(u32::MAX));
        }
        Action::Pause { talk } => {
            out.u8(PAUSE);
            out.u32(talk.unwrap_or(u32::MAX));
        }
        Action::Talent { talent, target } => {
            out.u8(7);
            encode_use(out, Some(*talent));
            out.u32(target.0);
        }
        Action::Cast {
            row,
            target,
            fake,
            cheat,
        } => {
            out.u8(45);
            out.u16(*row);
            encode_target(out, target);
            out.u8(u8::from(*fake) | u8::from(*cheat) << 1);
        }
        Action::Surrender => out.u8(46),
        Action::Bark { strref } => {
            out.u8(BARK);
            out.u32(*strref);
        }
        Action::Sound { resref } => {
            out.u8(SOUND);
            out.string(resref);
        }
        Action::FollowOwner { range } => {
            out.u8(FOLLOW_OWNER);
            out.f32(*range);
        }
        Action::Follow { object, range } => {
            out.u8(FOLLOW);
            out.u32(object.0);
            out.f32(*range);
        }
        Action::PickUp { item, played } | Action::PutDown { item, played } => {
            out.u8(if matches!(action, Action::PickUp { .. }) {
                PICK_UP
            } else {
                PUT_DOWN
            });
            out.u32(item.0);
            out.u8(u8::from(*played));
        }
        Action::EnterSeat { vehicle, seat, run } => {
            out.u8(ENTER_SEAT);
            out.u32(vehicle.0);
            seat.encode(out);
            out.u8(u8::from(*run));
        }
        Action::LeaveSeat => out.u8(LEAVE_SEAT),
    }
}

/// A queued bark's and a puppet's follow's codes in a save (I35's own
/// numbers, apart from the rest).
const BARK: u8 = 43;
const FOLLOW_OWNER: u8 = 57;
/// A queued pause's code in a save.
const PAUSE: u8 = 58;
/// `ActionForceFollowObject`'s, `ActionPickUpItem`'s and
/// `ActionPutDownItem`'s codes in a save.
const FOLLOW: u8 = 59;
const PICK_UP: u8 = 60;
const PUT_DOWN: u8 = 61;
/// A queued `PlaySound`'s code in a save.
const SOUND: u8 = 62;
/// `ActionEnterSeat`'s and `ActionLeaveVehicle`'s codes in a save.
const ENTER_SEAT: u8 = 63;
const LEAVE_SEAT: u8 = 64;

fn decode_action(input: &mut Reader) -> Result<Action, DecodeError> {
    let at = input.at();
    Ok(match input.u8()? {
        0 => Action::Code {
            script: input.string()?,
            deferred: decode_deferred(input)?,
            ai: input.since(crate::since::save::DRIVEN_AI_DEFERRED) && input.u8()? != 0,
            code: decode_code(input)?,
            origin_cell: if input.since(crate::since::save::M4_WORLD_STREAMING) {
                crate::CellId(input.u32()?)
            } else {
                crate::CellId::ROOT
            },
        },
        1 => Action::Wait { ms: input.u32()? },
        ENTER_SEAT => Action::EnterSeat {
            vehicle: ObjectId(input.u32()?),
            seat: sim_core::InternId::decode(input)?,
            run: input.u8()? != 0,
        },
        LEAVE_SEAT => Action::LeaveSeat,
        9 => Action::Animate {
            animation: input.u16()?,
            ms: input.u32()?,
        },
        2 => Action::Move {
            to: decode_target(input)?,
            run: input.u8()? != 0,
            range: input.f32()?,
            force_ms: Some(input.u32()?).filter(|ms| *ms != u32::MAX),
        },
        3 => Action::Jump {
            to: decode_target(input)?,
        },
        4 => Action::Door {
            door: ObjectId(input.u32()?),
            open: input.u8()? != 0,
        },
        5 => Action::Instant {
            routine: input.string()?,
        },
        13 => Action::UseObject {
            object: ObjectId(input.u32()?),
        },
        14 => Action::Bash {
            door: ObjectId(input.u32()?),
        },
        15 => Action::SwitchWeapons,
        12 => Action::Lock {
            object: ObjectId(input.u32()?),
            locked: input.u8()? != 0,
        },
        6 => Action::Attack {
            target: ObjectId(input.u32()?),
            passive: input.u8()? != 0,
        },
        8 => {
            let mut point = || -> Result<Option<[f32; 3]>, DecodeError> {
                Ok(match input.u8()? {
                    0 => None,
                    _ => Some([input.f32()?, input.f32()?, input.f32()?]),
                })
            };
            Action::RandomWalk {
                from: point()?,
                to: point()?,
            }
        }
        10 => Action::Converse {
            with: ObjectId(input.u32()?),
            dialog: input.string()?,
            asker: optional_id(input)?,
            cue: decode_cue(input)?,
            after_talk: if input.since(crate::since::save::FIX_STORY_BUGS_2026_12_01) {
                optional_talk(input)?
            } else {
                None
            },
        },
        11 => Action::Hold {
            talk: optional_talk(input)?,
        },
        PAUSE => Action::Pause {
            talk: optional_talk(input)?,
        },
        7 => {
            let at = input.at();
            Action::Talent {
                talent: decode_use(input)?.ok_or_else(|| input.invalid("talent", at))?,
                target: ObjectId(input.u32()?),
            }
        }
        45 => {
            let (row, target) = (input.u16()?, decode_target(input)?);
            let flags = input.u8()?;
            Action::Cast {
                row,
                target,
                fake: flags & 1 != 0,
                cheat: flags & 2 != 0,
            }
        }
        46 => Action::Surrender,
        BARK => Action::Bark {
            strref: input.u32()?,
        },
        SOUND => Action::Sound {
            resref: input.string()?,
        },
        FOLLOW_OWNER => Action::FollowOwner {
            range: input.f32()?,
        },
        FOLLOW => Action::Follow {
            object: ObjectId(input.u32()?),
            range: input.f32()?,
        },
        PICK_UP => Action::PickUp {
            item: ObjectId(input.u32()?),
            played: input.u8()? != 0,
        },
        PUT_DOWN => Action::PutDown {
            item: ObjectId(input.u32()?),
            played: input.u8()? != 0,
        },
        _ => return Err(input.invalid("action", at)),
    })
}

/// A stack cell in a save (vectors and actions are never cells).
fn encode_value(out: &mut Writer, value: &Value) {
    match value {
        Value::Int(v) => {
            out.u8(0);
            out.u32(*v as u32);
        }
        Value::Float(v) => {
            out.u8(1);
            out.f32(*v);
        }
        Value::String(v) => {
            out.u8(2);
            out.string(v);
        }
        Value::Object(v) => {
            out.u8(3);
            out.u32(v.0);
        }
        Value::Effect(h) | Value::Event(h) | Value::Location(h) | Value::Talent(h) => {
            out.u8(match value {
                Value::Effect(_) => 4,
                Value::Event(_) => 5,
                Value::Location(_) => 6,
                _ => 7,
            });
            out.u32(h.0);
        }
        Value::Vector(_) | Value::Action(_) => out.u8(255),
    }
}

fn decode_value(input: &mut Reader) -> Result<Value, DecodeError> {
    let at = input.at();
    Ok(match input.u8()? {
        0 => Value::Int(input.u32()? as i32),
        1 => Value::Float(input.f32()?),
        2 => Value::String(Arc::from(input.string()?)),
        3 => Value::Object(ObjectId(input.u32()?)),
        4 => Value::Effect(Handle(input.u32()?)),
        5 => Value::Event(Handle(input.u32()?)),
        6 => Value::Location(Handle(input.u32()?)),
        7 => Value::Talent(Handle(input.u32()?)),
        _ => return Err(input.invalid("script cell", at)),
    })
}

fn encode_pendings(out: &mut Writer, pendings: &VecDeque<Pending>) {
    out.u32(pendings.len() as u32);
    for pending in pendings {
        out.string(&pending.script);
        out.u32(pending.caller.0);
        out.u32(pending.entering.map_or(u32::MAX, |id| id.0));
        out.u32(pending.number as u32);
        out.u8(pending.perception);
        out.u8(u8::from(pending.ai));
        out.u32(pending.leads.map_or(u32::MAX, |id| id.0));
        out.u32(pending.asker.map_or(u32::MAX, |id| id.0));
        out.u32(pending.script_var as u32);
        match &pending.params {
            None => out.u8(0),
            Some(call) => {
                out.u8(1);
                for number in call.ints {
                    out.u32(number as u32);
                }
                out.string(&fmt_odyssey::code_page(&call.string));
            }
        }
        out.u32(pending.origin_cell.0);
        out.u64(pending.after);
    }
}

fn encode_local_owner_key(out: &mut Writer, owner: &crate::LocalOwnerKey) {
    match owner {
        crate::LocalOwnerKey::Entity(id) => {
            out.u8(0);
            out.u32(*id);
        }
        crate::LocalOwnerKey::Module(name) => {
            out.u8(1);
            out.string(name);
        }
        crate::LocalOwnerKey::Area(name) => {
            out.u8(2);
            out.string(name);
        }
        crate::LocalOwnerKey::CellArea(cell) => {
            out.u8(3);
            out.u32(cell.0);
        }
        crate::LocalOwnerKey::LegacyHash(raw) => {
            out.u8(4);
            out.u32(*raw);
        }
    }
}

fn decode_local_owner_key(input: &mut Reader) -> Result<crate::LocalOwnerKey, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(crate::LocalOwnerKey::Entity(input.u32()?)),
        1 => Ok(crate::LocalOwnerKey::Module(input.string()?)),
        2 => Ok(crate::LocalOwnerKey::Area(input.string()?)),
        3 => Ok(crate::LocalOwnerKey::CellArea(crate::CellId(input.u32()?))),
        4 => Ok(crate::LocalOwnerKey::LegacyHash(input.u32()?)),
        _ => Err(input.invalid("local owner key", at)),
    }
}

fn decode_pendings(input: &mut Reader) -> Result<VecDeque<Pending>, DecodeError> {
    (0..input.u32()?)
        .map(|_| {
            let script = input.string()?;
            let caller = ObjectId(input.u32()?);
            let entering = optional_id(input)?;
            let mut pending = Pending {
                script,
                caller,
                entering,
                number: input.u32()? as i32,
                perception: input.u8()?,
                ai: input.u8()? != 0,
                leads: optional_id(input)?,
                asker: optional_id(input)?,
                script_var: if input.since(crate::since::save::CLAUDE_TSL_DANTOOINE) {
                    input.u32()? as i32
                } else {
                    0
                },
                params: None,
                origin_cell: crate::CellId::ROOT,
                after: 0,
            };
            if input.since(crate::since::save::CONSOLE_MOD_COMMANDS) {
                pending.params = decode_params(input, &pending.script)?;
            }
            if input.since(crate::since::save::M4_WORLD_STREAMING) {
                pending.origin_cell = crate::CellId(input.u32()?);
            }
            if input.since(crate::since::save::FIX_MISSING_SAEDHE_AND_CONVERSATION_FACING) {
                pending.after = input.u64()?;
            }
            Ok(pending)
        })
        .collect()
}

/// A waiting script's parameters (`Pending::params`): a flag, then the five
/// numbers and the text.
fn decode_params(
    input: &mut Reader,
    script: &str,
) -> Result<Option<Arc<fmt_odyssey::dlg::Call>>, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(None),
        1 => {
            let mut ints = [0; 5];
            for number in &mut ints {
                *number = input.u32()? as i32;
            }
            let string = fmt_odyssey::code_page_bytes(&input.string()?);
            Ok(Some(Arc::new(fmt_odyssey::dlg::Call {
                script: script.to_string(),
                ints,
                string,
            })))
        }
        _ => Err(input.invalid("script parameters", at)),
    }
}

fn encode_delayeds(out: &mut Writer, delayeds: &[Delayed]) {
    out.u32(delayeds.len() as u32);
    for delayed in delayeds {
        out.u64(delayed.due_ms);
        out.u64(delayed.order);
        out.u32(delayed.caller.0);
        out.string(&delayed.script);
        encode_deferred(out, &delayed.deferred);
        encode_cast(out, delayed.spell.as_ref());
        out.u32(delayed.talk.unwrap_or(u32::MAX));
        encode_cue(out, delayed.cue);
        out.u8(delayed.run.unwrap_or(u8::MAX));
        out.u8(u8::from(delayed.ai));
        encode_code(out, delayed.code);
        out.u8(u8::from(delayed.bench));
        out.u32(delayed.origin_cell.0);
    }
}

/// The digest of the script deferred code stems from in a save: a flag,
/// then the 32 bytes.
fn encode_code(out: &mut Writer, code: Option<[u8; 32]>) {
    out.u8(u8::from(code.is_some()));
    if let Some(digest) = code {
        out.bytes(&digest);
    }
}

/// Deferred code's script digest from a save; none before it was kept.
fn decode_code(input: &mut Reader) -> Result<Option<[u8; 32]>, DecodeError> {
    if !input.since(crate::since::save::CLAUDE_SAVE_RECONCILE) || input.u8()? == 0 {
        return Ok(None);
    }
    Ok(Some(input.array()?))
}

/// A `Cue` in a save: the trigger, then the body entering it; `u32::MAX`
/// alone for none.
pub(super) fn encode_cue(out: &mut Writer, cue: Option<super::Cue>) {
    match cue {
        Some(cue) => {
            out.u32(cue.trigger.0);
            out.u32(cue.entering.0);
        }
        None => out.u32(u32::MAX),
    }
}

/// A `Cue` from a save; none before it was kept.
pub(super) fn decode_cue(input: &mut Reader) -> Result<Option<super::Cue>, DecodeError> {
    if !input.since(crate::since::save::CLAUDE_TSL_FINALE_2) {
        return Ok(None);
    }
    let Some(trigger) = optional_id(input)? else {
        return Ok(None);
    };
    Ok(Some(super::Cue {
        trigger,
        entering: ObjectId(input.u32()?),
    }))
}

fn decode_delayeds(input: &mut Reader) -> Result<Vec<Delayed>, DecodeError> {
    (0..input.u32()?)
        .map(|_| {
            let due_ms = input.u64()?;
            let order = input.u64()?;
            let caller = ObjectId(input.u32()?);
            let script = input.string()?;
            Ok(Delayed {
                due_ms,
                order,
                caller,
                script,
                deferred: decode_deferred(input)?,
                spell: decode_cast(input)?,
                talk: optional_talk(input)?,
                cue: decode_cue(input)?,
                run: if input.since(crate::since::save::COOP_PLAYTEST_FIXES) {
                    Some(input.u8()?).filter(|run| *run != u8::MAX)
                } else {
                    None
                },
                ai: input.since(crate::since::save::DRIVEN_AI_DEFERRED) && input.u8()? != 0,
                code: decode_code(input)?,
                bench: input.since(crate::since::save::FIX_JEDI_FROM_THE_START) && input.u8()? != 0,
                origin_cell: if input.since(crate::since::save::M4_WORLD_STREAMING) {
                    crate::CellId(input.u32()?)
                } else {
                    crate::CellId::ROOT
                },
            })
        })
        .collect()
}

fn encode_queues(out: &mut Writer, queues: &BTreeMap<u32, Vec<Queued>>) {
    out.u32(queues.len() as u32);
    for (object, queue) in queues {
        out.u32(*object);
        out.u32(queue.len() as u32);
        for queued in queue {
            out.u64(queued.started_ms.unwrap_or(u64::MAX));
            encode_action(out, &queued.action);
        }
    }
}

fn decode_queues(input: &mut Reader) -> Result<BTreeMap<u32, Vec<Queued>>, DecodeError> {
    let mut queues = BTreeMap::new();
    for _ in 0..input.u32()? {
        let object = input.u32()?;
        let mut queue = Vec::new();
        for _ in 0..input.u32()? {
            let started_ms = Some(input.u64()?).filter(|ms| *ms != u64::MAX);
            queue.push(Queued {
                action: decode_action(input)?,
                started_ms,
            });
        }
        queues.insert(object, queue);
    }
    Ok(queues)
}

/// What scripts left waiting in a module the party left (KOTOR keeps it
/// with its module, which stands still while away): its objects' and its
/// own events, deferred code, action queues and locks (`SetCommandable`),
/// its dead the engine was to take away, its encounters' state, and when
/// it was left (sim ms).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Left {
    pub at_ms: u64,
    pub pending: VecDeque<Pending>,
    pub delayed: Vec<Delayed>,
    pub actions: BTreeMap<u32, Vec<Queued>>,
    pub uncommandable: BTreeSet<u32>,
    pub corpses: BTreeMap<u32, Corpse>,
    pub encounters: BTreeMap<u32, crate::spawner::Spawn>,
}

impl Left {
    fn encode(&self, out: &mut Writer) {
        out.u64(self.at_ms);
        encode_pendings(out, &self.pending);
        encode_delayeds(out, &self.delayed);
        encode_queues(out, &self.actions);
        encode_ids(
            out,
            &self.uncommandable.iter().copied().collect::<Vec<u32>>(),
        );
        encode_corpses(out, &self.corpses);
        crate::spawner::encode_spawns(out, &self.encounters);
    }

    fn decode(input: &mut Reader) -> Result<Left, DecodeError> {
        Ok(Left {
            at_ms: input.u64()?,
            pending: decode_pendings(input)?,
            delayed: decode_delayeds(input)?,
            actions: decode_queues(input)?,
            uncommandable: decode_ids(input)?.into_iter().collect(),
            corpses: decode_corpses(input)?,
            encounters: crate::spawner::decode_spawns(input)?,
        })
    }
}

/// The purse of a player's own character.
fn own_purse(character: u32) -> sim_core::campaign::PurseId {
    use sim_core::campaign::{Owner, PurseId};
    PurseId::credits_of(Owner::Holder(sim_core::SimId(character)))
}

fn encode_corpses(out: &mut Writer, corpses: &BTreeMap<u32, Corpse>) {
    out.u32(corpses.len() as u32);
    for (id, corpse) in corpses {
        out.u32(*id);
        corpse.encode(out);
    }
}

fn decode_corpses(input: &mut Reader) -> Result<BTreeMap<u32, Corpse>, DecodeError> {
    (0..input.u32()?)
        .map(|_| Ok((input.u32()?, Corpse::decode(input)?)))
        .collect()
}

impl State {
    /// The gold `holder` has: the party's (`inventory::PARTY`), else a
    /// creature's own.
    pub fn gold_of(&self, holder: u32) -> i32 {
        if holder == crate::inventory::PARTY {
            self.gold
        } else if self.has_own_purse(holder) {
            let own = self.mods.money(own_purse(holder));
            i32::try_from(own).unwrap_or(i32::MAX)
        } else {
            self.purses.get(&holder).copied().unwrap_or(0)
        }
    }

    /// `amount` more gold for `holder` (less for a negative one, never
    /// under none); how much it moved.
    pub(crate) fn add_gold(&mut self, holder: u32, amount: i32) -> i32 {
        if self.has_own_purse(holder) {
            let was = self.gold_of(holder);
            let amount = was.saturating_add(amount).max(0) - was;
            self.mods.add(own_purse(holder), i64::from(amount));
            return amount;
        }
        let gold = if holder == crate::inventory::PARTY {
            &mut self.gold
        } else {
            self.purses.entry(holder).or_insert(0)
        };
        let was = *gold;
        *gold = gold.saturating_add(amount).max(0);
        *gold - was
    }

    /// Module `module` left at `now`: what waits for its objects (`ids`)
    /// and for the module and its area themselves goes with it (`left`).
    pub fn leave_module(&mut self, module: &str, ids: &BTreeSet<u32>, now: u64) {
        let its = |id: ObjectId| ids.contains(&id.0) || id == super::MODULE || id == super::AREA;
        let mut left = Left {
            at_ms: now,
            ..Left::default()
        };
        let (pending, kept): (VecDeque<_>, VecDeque<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| its(p.caller));
        (left.pending, self.pending) = (pending, kept);
        let (delayed, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.delayed)
            .into_iter()
            .partition(|d| its(d.caller));
        (left.delayed, self.delayed) = (delayed, kept);
        let ours: Vec<u32> = self
            .actions
            .keys()
            .copied()
            .filter(|id| ids.contains(id))
            .collect();
        for id in ours {
            if let Some(queue) = self.actions.remove(&id) {
                left.actions.insert(id, queue);
            }
        }
        let locked: Vec<u32> = self
            .uncommandable
            .iter()
            .copied()
            .filter(|id| ids.contains(id))
            .collect();
        for id in locked {
            self.uncommandable.remove(&id);
            left.uncommandable.insert(id);
        }
        // Every corpse waiting to fade or drop its remains bag belongs to the
        // module being left, including one whose body `DESTROY_MS` already
        // removed from `ids` while its bag still waits on `FADE_MS`.
        left.corpses.extend(std::mem::take(&mut self.corpses));
        let ours: Vec<u32> = self
            .encounters
            .keys()
            .copied()
            .filter(|id| ids.contains(id))
            .collect();
        for id in ours {
            if let Some(spawn) = self.encounters.remove(&id) {
                left.encounters.insert(id, spawn);
            }
        }
        let waiting = !(left.pending.is_empty()
            && left.delayed.is_empty()
            && left.actions.is_empty()
            && left.uncommandable.is_empty()
            && left.corpses.is_empty()
            && left.encounters.is_empty());
        if waiting {
            self.left.insert(key(module), left);
        }
    }

    /// Module `module` entered again at `now`: what it left waiting goes on
    /// where it stopped, its times moved on by the time away.
    pub fn return_to(&mut self, module: &str, now: u64) {
        let Some(left) = self.left.remove(&key(module)) else {
            return;
        };
        let away = now.saturating_sub(left.at_ms);
        self.pending.extend(left.pending);
        self.delayed
            .extend(left.delayed.into_iter().map(|mut delayed| {
                delayed.due_ms = delayed.due_ms.saturating_add(away);
                delayed
            }));
        for (id, mut queue) in left.actions {
            for queued in &mut queue {
                queued.started_ms = queued.started_ms.map(|ms| ms.saturating_add(away));
            }
            self.actions.insert(id, queue);
        }
        self.uncommandable.extend(left.uncommandable);
        self.corpses
            .extend(left.corpses.into_iter().map(|(id, mut corpse)| {
                corpse.due_ms = corpse.due_ms.saturating_add(away);
                corpse.died_ms = corpse.died_ms.saturating_add(away);
                (id, corpse)
            }));
        self.encounters
            .extend(left.encounters.into_iter().map(|(id, mut spawn)| {
                for at in [&mut spawn.last_spawn_ms, &mut spawn.heartbeat_ms] {
                    *at = at.map(|at| at.saturating_add(away));
                }
                (id, spawn)
            }));
    }
}
