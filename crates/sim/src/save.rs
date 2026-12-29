//! A save is a snapshot plus the script VM's state, and the tick rate the
//! world ran at. Loading one gives a world that continues exactly as the
//! saved one would have.
//!
//! Not a KOTOR save: original save games are out of scope (`ROADMAP.md`).

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::combat::Fighter;
use crate::combat::sheet::{Rows, Sheet, Weapon};
use crate::install::{InstallError, Restamp};
use crate::inventory::{ItemFacts, Limit, Property};
use crate::reconcile::{Held, Party, reconcile};
use crate::script::actions::{Action, Queued, Use};
use crate::script::effects::Applied;
use crate::script::{Delayed, last};
use crate::snapshot::{EntityState, Kind, Snapshot};
use crate::wire::{DecodeError, Prerelease, Reader, Stored, Versions, Writer};
use crate::world::{Level, LevelId, SimWorld};
use sim_core::cold_cx::{ColdCx, LEGACY_SCHEMA_VERSION, SavedModRecord};

const MAGIC: &[u8; 4] = b"KJKV";
/// 2: the level it was saved in (I14). 3: the scripts' action queues,
/// trigger occupants and perception (I17). 4: combat rounds, effects (C14).
/// 5: listeners (shouts), random walks. 6: lasting effects. 7: visual
/// effects carried, effects at a place. 9: items, inventories and gold
/// (I19). 10: the party table (I19). 11: conversations, barks, custom tokens
/// (I18). 12: heartbeats removed (`RemoveHeartbeat`). 13: trades under way
/// (stores, I19). 14: the journal, XP and levels (I19). 15: the party
/// selection screen a script showed, and blows scripts decided waiting for
/// their hit (`CutsceneAttack`). 16: item facts carried from the module
/// whose own template an item was (`script::State::known`). 17: the galaxy
/// map's planets. 18: the dead become remains (`script::State::remains`).
/// 19: the scripts' moves and attacks for the next step's minds
/// (`script::State::goals`, `intents`). 20: a start asked for carries who
/// asked; conversations their markers; answers heard by seat (I30 P6–P9).
/// 21: the party table the companion the first seat is switched to
/// (`SwitchPlayerCharacter`, `script::party::Party::switched`). 22: what
/// the scripts' step watches the world by (`script::State::watch`), spell
/// event values (`spell_events`). 23: how scripts changed the factions'
/// standing (`script::State::reputation`). 24: location globals
/// (`script::State::places`), areas made unescapable. 25: conversations the
/// placed camera a script cut to (`SetDialogPlaceableCamera`). 26: what the
/// party table keeps of a companion (`script::party::Kept`). 27: a shield's
/// damage types, effects of script shields, temporary hit points and a
/// resurrection (`script::effects::Effect`); what scripts left waiting in
/// each module the party left (`script::State::left`). 28: a poison effect
/// carries its `poison.2da` course (`combat::items::Course`). 29: main's
/// cameras with the second engine-smells batch. 30: the pazaak match a
/// script started and the last one's result (`script::State::pazaak`,
/// `pazaak_won`), items' upgrades fitted (`inventory::Item::upgrades`), the
/// party table's kept sheets' weapons' build (`Weapon::build`). 31: items
/// carried from another module keep their skill bonuses, trap and stealth
/// unit (`inventory::ItemFacts`); the traps' state (`script::State::traps`).
/// 32: items carry every property in force and TSL's upgrades
/// (`inventory::ItemFacts::properties`, `Item::fitted`); sheets what worn
/// items give (`Sheet::gear`). 33: the dead waiting to be taken away and
/// leave their remains in place of remains in their bodies
/// (`script::State::corpses`, also in each module left), creatures' own
/// gold (`script::State::purses`). 34: Security as a skill's use, with the
/// spike it is tried with (`script::SkillUse::tool`). 35: a scene's blows
/// carry their result, a miss too, and bolts whether a script fired them
/// (`script::effects::Strike::landed`, `combat::Missile::scripted`). 36: a
/// scene's blows carry the animation the script named, and whether it has
/// begun (`script::effects::Strike::animation`, `began`). 37: an event
/// waiting carries whether its caller's own AI raised it
/// (`script::Pending::ai`). 38: the pazaak match says whose it is
/// (`pazaak::Match::player`). 39: an event waiting carries the companion a
/// guest drives whose act raised it (`script::Pending::leads`). 40: a
/// conversation's listener, joined bodies, party, lock, request, wait and
/// the match its line dealt (private conversations); an event waiting and a queued
/// `ActionStartConversation` carry the body whose use raised them
/// (`script::Pending::asker`); the pazaak matches, each player's, with a
/// match's pause, its player's seat dropped, its hurt and who watches it
/// (`script::State::pazaak`); a held action and deferred code carry the
/// conversation they wait on (`Action::Hold::talk`, `Delayed::talk`). 41:
/// a conversation's camera angle, its default-angle table's place, step and
/// direction, its nodes' angles, the line's listener, the previous line's
/// pair and its turn and head-follow locks (scene mode). 42: TSL's
/// influence, puppets, `DisableHealthRegen`, `SetOrientOnClick` and mines
/// set on doors (`script::party`, `script::State::door_mines`). 43: the
/// workbench's components and chemicals (`script::State::components`,
/// `chemicals`). 44: TSL's companions' base alignments
/// (`script::party::Party::bases`). 45: TSL's forfeit conditions and the
/// last broken (`Party::forfeit`, `violation`). 46: a queued
/// `ActionSwitchWeapons` (`script::actions::Action::SwitchWeapons`) and
/// items in the second weapon set (`inventory::slots::RIGHT_WEAPON_2`,
/// `LEFT_WEAPON_2`).
/// 47: the components and chemicals of creatures outside the party
/// (`script::State::hoards`).
/// 48: a queued cast and surrender (`script::actions::Action::Cast`,
/// `Surrender`), a KOTOR state effect waiting
/// (`script::effects::Effect::State`).
/// 49: a trap keeps the Demolitions its setter had
/// (`script::TrapState::owner_demolitions`); the heartbeats TSL's
/// `ForceHeartbeat` ran (`script::State::beats`); the party table's kept
/// sheets TSL's bonus Force points, base saves and Form.
/// 50: the map jammed and the tutorial windows shown (`Party::no_map`,
/// `tutorials`), the areas' transit scripts set and the map page's return
/// button (`script::State::transit`, `return_button`), a queued bark
/// (`Action::Bark`).
/// 51: KOTOR's encounters as they run (`script::State::encounters`, also
/// in each module left).
/// 52: a queued puppet's follow of its owner (`Action::FollowOwner`).
/// 53: the items lying on an area's floor (`script::State::floor`).
/// 54: a scene's gunner's blow carries when its clip fires its bolts
/// (`script::effects::Strike::shots`).
/// 55: a script's push waiting (`script::effects::Effect::Pushed`).
/// 56: an item's flag that no one may put it on (`Item::non_equippable`,
/// `SetItemNonEquippable`).
/// 57: a blow carries its target's answer and its hit's moment
/// (`script::effects::Strike::answer`, `hit_ms`), and each attacker its
/// last round's swing (`script::State::swung`).
/// 58: a gunner's blow carries the hand each of its clip's bolts leaves
/// (`Discharge`'s switchmask).
/// 59: the party table keeps a companion's template made available by template
/// (`party::Npc::template_data`, `sim::pack`'s creature encoding), so a module
/// without it makes the companion all the same.
/// 60: a script waiting to run carries its run script var
/// (`Pending::script_var`). Old saves: old saves read a waiting script's run
/// script var as 0, none set.
/// 61: an effect value may be EffectDeath keeping the body
/// (`Effect::DeathKept`). Old saves: old saves read as before: EffectDeath
/// keeping the body is a new effect code (16) no older save holds.
/// 62: the script state keeps the objects SetForceAlwaysUpdate flagged
/// (`State::always_update`). Old saves: old saves read with no object flagged:
/// none was kept before.
/// 63: a queued conversation pause (`Action::Pause`, its conversation). Old
/// saves: old saves read as before: a queued pause is a new action code (58) no
/// older save holds.
/// 64: a save records the pack version its companions' templates were written
/// in (`Save` header), so a pack bump migrates them. Old saves: saves before it
/// read pack version 20, v0.1.0's.
/// 65: the script state keeps the skill points each character left unspent
/// (`State::unspent`). Old saves: old saves read no points unspent: every level
/// spent or lost them all.
/// 66: deferred code, a queued `ActionStartConversation` and a conversation
/// asked for carry the trigger's `OnEnter` they stem from (`Delayed::cue`,
/// `Action::Converse::cue`, `dialogue::Start::cue`). Old saves: old saves read
/// no cue: nothing in them was set going by a trigger's OnEnter, as far as the
/// harness's reports go.
/// 67: deferred code keeps the minigame run whose thing deferred it
/// (`Delayed::run`). Old saves: old saves read no run: saves are refused in a
/// minigame, so no deferred code in one is a race's.
/// 68: a kept companion's sheet carries the feat attacks chosen
/// (`combat::picks::Picks`). Old saves: old saves read no choices on a kept
/// companion's sheet: it has its own lines, as the snapshot's bodies do.
/// 69: a kept companion's choices carry the item kind picked for each key
/// (`Picks::items`). Old saves: old saves read no item picks on a kept
/// companion's sheet: each key uses what it did.
/// 70: the party table keeps the item a companion wore in each slot
/// (`party::Kept::worn`). Old saves: old saves read no worn items: a companion
/// made from one is dressed as the creature it left stands.
/// 71: deferred and queued code carry whether their caller's own AI deferred
/// them (`Delayed::ai`, `Action::Code::ai`). Old saves: old saves read `ai =
/// false`: code deferred before ran as a story script's, as it did.
/// 72: deferred code keeps its script's digest (`Delayed::code`). Old saves:
/// old saves read `code = None`: trusted as before.
/// 73: a conversation carries when its camera clip began
/// (`Conversation::clip_from_ms`). Old saves: old saves read `clip_from_ms =
/// 0`: no camera clip playing.
/// 74: the scripts' reputation changes are kept by the table's cell (how one
/// faction stands to another, the player's both ways one), the standing held as
/// it changed, not by unordered pair (`module::Adjustments`). Old saves: an old
/// save's change of a pair becomes the same change in each of the pair's cells
/// (`module::adjustment_cells`), so every standing reads as before; one held
/// past an end in the old way reads at that end and the next change starts from
/// there.
/// 75: a script's shield effect carries its forceshields.2da row, vulnerable
/// types and resistance (`Effect::Shield`). Old saves: an old save's shield
/// effect reads with no look, no vulnerable types and no cap on a hit..
/// 76: a pending effect may be a knockdown (`Effect::Knockdown`), and its
/// lasting parts the three new `Modifies`. Old saves: old saves read as they
/// are: the knockdown's tag and the new kinds are new, which no old save holds.
/// 77: a queued action may be a forced follow, a pick-up or a put-down
/// (`Action::Follow`, `PickUp`, `PutDown`), and a pending effect one of three
/// integers (`Effect::Ints`: a damage reduction, a damage shield). Old saves:
/// old saves read as they are: the new actions' and the reduction's tags are
/// new, which no old save holds.
/// 78: a pending effect's lasting part may be a blaster deflection change
/// (`Modifies::BlasterDeflection`). Old saves: old saves read as they are: the
/// new kind is a new index after the old, which no old save holds.
/// 79: the party table keeps what scripts made of a companion's body
/// (`party::Kept::look`). Old saves: old saves read no body change on a kept
/// companion: it comes back in its template's body, as it did.
/// 80: deferred code keeps whether it waits for the upgrade bench
/// (`Delayed::bench`), and the scripts' state when a script showed the bench
/// (`State::bench_up`). Old saves: old saves read no deferred code as waiting
/// for the bench and no bench as up: what they hold runs as it did.
/// 81: a script's open party selection screen keeps whether the player may back
/// out of it (`Selection::cancel`). Old saves: old saves read `cancel = false`:
/// the screen's script did not allow backing out.
/// 82: a save names the stance sets its world played, each with its digest
/// (`Save::stances`). Old saves: old saves name no stance sets: none was made
/// with stance sets in the sim.
/// 83: the scripts' state keeps the standard factions scripts gave doors and
/// placeables (`State::factions`). Old saves: old saves read no faction changes
/// for doors and placeables: none was kept before.
/// 84: a corpse keeps when it died and the code its death script deferred that
/// its body waits for (`Corpse::died_ms`, `Corpse::waits`). Old saves: old
/// saves read a corpse as dying when it is due and waiting for no code.
/// 85: a party member's picks keep the melee line chosen for fists and a stun
/// baton (`Picks::hands`). Old saves: old saves read no melee line chosen for
/// fists.
/// 86: a party member's kept sheet keeps its action bar (`Sheet::bar`). Old
/// saves: old saves read an empty action bar that has not been filled yet.
/// 87: a party member's kept sheet keeps the kinds of item worn that bar or
/// allow Force powers (`Gear::force_items`). Old saves: old saves read no item
/// worn that bars a power; the mask is set again the next time the character's
/// equipment changes.
/// 88: the snapshot a save holds keeps one bar of block points and no mishap
/// count, fatigued mark, drained mark or decay time. Old saves: a save's own
/// sections are unchanged, and the snapshot it holds is read by the snapshot's
/// own version, so an old save loads and its sabers keep their block points.
/// 89: the snapshot a save holds keeps the forty-two new fields of a blade
/// wielder's pace and the three new fields of its duel. Old saves: a save's own
/// sections are unchanged, and the snapshot it holds is read by the snapshot's
/// own version, so an old save loads.
/// 90: the snapshot a save holds keeps whether the session plays with targeted
/// blocks, each saber's camera turn, and the striker's move of each held hit,
/// and each saber's late swing. Old saves: a save's own sections are unchanged,
/// and the snapshot it holds is read by the snapshot's own version, so an old
/// save loads.
/// 91: a script's applied effect keeps the save its target failed against its
/// creator (`Applied::save`). Old saves: old saves read no failed save, so a
/// hold applied in the step before the save rolls against its creator's power
/// DC.
/// 92: a script's applied effect keeps whether a mine that a character laid
/// applied it (`Applied::laid`). Old saves: old saves read no laid mine, so an
/// effect applied in the step before the save keeps its old meaning.
/// 93: Effect::Resurrection carries its nHPPercent (tag 19 when non-zero; tag
/// 12 stays 0). Old saves: old saves carry tag 12 for Effect::Resurrection(0);
/// tag 19 adds the health percentage..
/// 94: an object's action queue can hold a sound a script played
/// (`Action::Sound`). Old saves: an older save has no queued sound, so its
/// queues read as before.
/// 95: the script state keeps where the loading screens' hints stand
/// (`script::State::hints`), as the games' saves do. Old saves: an older save
/// reads the first row of every hint: the hints start again at the beginning.
/// 96: a conversation keeps the reply shown before it runs
/// (`Conversation::chosen`), and the scripts' state keeps the seats that do not
/// join nearby conversations and whether chosen replies are shown
/// (`Talk::quiet`, `Talk::hide_replies`). The seats with a screen open are not
/// saved. Old saves: an older save reads no reply shown, every seat joining
/// nearby conversations, and chosen replies shown.
/// 97: a waiting script keeps the parameters a console command gave it
/// (`Pending::params`). Old saves: old saves read no parameters for every
/// waiting script, as no script waited with any.
/// 98: keep `Effect::ForceJump` active and pending script effects in saves. Old
/// saves: old saves have no pending ForceJump effects.
/// 99: a kept companion sheet carries its Jedi Weapon Master class level
/// (`Sheet::weapon_master_level`). Old saves: old saves read
/// `weapon_master_level = 0` and recompute it when the sheet is next built.
/// 100: a queued conversation carries the conversation that started it
/// (`Action::Converse::after_talk`, `dialogue::Start::after_talk`). Old saves:
/// old saves read `after_talk = None`: no queued conversation waits on an
/// ending conversation.
/// 101: a companion kept outside the party keeps the marks of the feat lines
/// the player picked (`Picks::player`). Old saves: old saves read no player
/// feat marks: no line of a companion kept outside the party counts as the
/// player's pick until the player picks again.
/// 102: dialog orientation and head-follow locks persist in `script::State`
/// (`lock_turn`, `lock_head`) across conversations instead of living only on
/// active conversations. Old saves: old saves read empty `lock_turn` and
/// `lock_head` sets.
/// 103: the script state keeps the creatures a script turned back to facing
/// (`State::orient_on_click`). Old saves: old saves read no creature turned
/// back on, so each creature's file decides.
/// 104: State keeps whether credits or an ending movie rolled
/// (`State::credits_started`); Talk keeps pending reply-paused entries
/// (`Talk::pending_entry`) and conversations that hit a missing action script
/// (`Talk::missed_script`). Old saves: old saves read `credits_started =
/// false`, no pending paused entries, and no missed dialogue scripts.
/// 105: a save records `spells.2da` and `feat.2da` row labels
/// (`Save::power_labels`, `Save::feat_labels`) so powers and feats remap by
/// label across mod load-order changes. Old saves: old saves read empty
/// `power_labels` and `feat_labels`, leaving their saved row numbers
/// untouched..
/// 106: a saved party `Kept` sheet carries `Sheet::mastery`, `Picks::item`
/// carries a fifth Wrist Launcher slot, and `Bar` encodes `Shelf::Launcher`.
/// Old saves: old saves read `mastery = 0` and recompute it from `careers` and
/// template classes in `migrate::save`, and read the fifth `Picks::item` slot
/// as `None`..
/// 107: script state tracks previously carried datapad templates
/// (`State::seen_templates`) and current galaxy planet (`Galaxy::current`). Old
/// saves: old saves initialize `seen_templates` empty and seed from currently
/// carried datapads once loaded.
/// 108: Phase 4: saved sim-affecting mod manifest records (`Save::mods`) for
/// mid-save lifecycle checks and upgrades. Old saves: old saves read empty
/// `Save::mods`; active mods with pre-existing rows receive `from_schema =
/// LEGACY (u32::MAX)`.
/// 109: kept party sheets carry `Sheet::force_levels` and `PLAYER_CHARACTER`;
/// deferred casts carry `Cast::from_item` and `Cast::area_effect`. Old saves:
/// old saves read `force_levels = [0; 4]`, `PLAYER_CHARACTER` cleared,
/// `from_item = false`, and `area_effect = None`.
/// 110: the scripts' state keeps whether a story restore's first step is still
/// to come (`State::load_from_save`), which `GetLoadFromSaveGame` reads. Old
/// saves: old saves read `load_from_save = false`, so `GetLoadFromSaveGame`
/// returns 0 for them, as it always did before.
/// 111: a conversation and a conversation asked for keep their other party when
/// two non-players converse (`Conversation::partner`, `Start::partner`). Old
/// saves: an old save's conversations and starts read `partner = INVALID`:
/// their lines fall back to the player, as they did when the game was saved.
/// 112: script `locals` use collision-free `LocalOwnerKey`;
/// `Delayed`/`Pending`/`Action::Code` carry `origin_cell`; `places`/`locations`
/// carry `CellId`; optional `UniverseHead` & per-cell incremental stash. A
/// cell's frame keeps its origin in millimetres, what moves the origin, how
/// time passes, how often the origin was moved and how far. A universe keeps
/// which ids each cell has, which ids are left, how far the box of each portal
/// was moved, until when a character that went through a portal may not go
/// back, whom `StartNewModule` moves, which modules players wait for, and once
/// for all cells which modules the party left. A universe and each of its
/// stored cells name the versions of the save, snapshot and pack formats that
/// they are in. A cell keeps the facts and the numbers of the characters who
/// came from another cell, and which of its own characters are in another cell.
/// Old saves: old saves decode u32 `locals` keys into
/// `LocalOwnerKey::Entity`/`LegacyHash` (resolving live item IDs), default
/// `origin_cell = CellId(0)` and `location`/`place` cells to `CellId(0)`, and
/// load as single-cell.
/// 113: a cast that deferred code keeps says who finds its targets and pushes
/// them back: a real-time delivery or its own script
/// (`script::Cast::delivery`). Old saves: old saves read `delivery =
/// CastDelivery::RealTime`: a power cast before the save goes on as it began,
/// and its script's push moves nobody.
/// 114: a universe with several cells keeps whether its portals wait for the
/// players' clients, and which cells each client has loaded. A game that is
/// loaded begins without either of them, because only its host knows its
/// clients. Old saves: no released build saved a universe with several cells,
/// so every older save is a save of one cell and has neither..
/// 115: a waiting event keeps which deferred code runs before it
/// (`Pending::after`). Old saves: old saves read `after = 0`, so an event that
/// waits in one runs before the deferred code, as it did before..
/// 116: a script's effect value keeps its subtype (`Effect::Marked`), and one
/// that names an effect on a character keeps which of the linked effects it is
/// (`Effect::Slot::part`). Old saves: old saves have no marked effect values,
/// and read `part = 0`, the first of the linked effects, as scripts did
/// before..
pub const VERSION: u32 = 116 + crate::pending::SAVE;
/// The version this build writes, for a save's meta to name.
pub const FORMAT: u32 = VERSION;

/// The oldest version read: v0.1.0's. Each change since keeps its old read
/// (`crate::since::save`, `bumps/README.md`).
pub const OLDEST: u32 = crate::wire::later(59, crate::pending::oldest::SAVE);

/// The companions' templates' version in a save from before it recorded
/// theirs (`since::save::SAVE_MIGRATIONS`): v0.1.0's, whatever the oldest
/// read is now.
const PACK_BEFORE_RECORDED: u32 = 20;

/// The scripts' state (`script::State`): globals, objects' locals, events
/// waiting and deferred code. `SimWorld::script_state` gives it, and
/// `set_script_state` puts a loaded one back.
pub type ScriptVmState = crate::script::State;

#[derive(Debug, Clone, PartialEq)]
pub struct Save {
    /// Ticks per second the world ran at. A tick's milliseconds depend on
    /// it, so a host at another rate refuses the save.
    pub hz: u32,
    /// The level the snapshot is in: loading it needs that level (a
    /// module's is planned from `snapshot.place`), and refuses another; its
    /// digest is re-stamped when only the data moved (`restamp`).
    pub level: LevelId,
    pub snapshot: Snapshot,
    pub script: ScriptVmState,
    /// The stance sets the world played, each by its name and its digest
    /// (`SimWorld::stance_ids`): the level's under MDA, and none under JA's
    /// rules. A load fits the snapshot's set numbers to the sets its level
    /// has (`fit`).
    pub stances: Vec<(String, [u8; 32])>,
    /// `spells.2da` `(row, lowercase label)` pairs active when saved.
    pub power_labels: Vec<(u16, String)>,
    /// `feat.2da` `(row, lowercase label)` pairs active when saved.
    pub feat_labels: Vec<(u16, String)>,
    /// Sim-affecting mods active when saved (client-only mods excluded, PR 4.3).
    pub mods: Vec<SavedModRecord>,
}

/// Policy controlling how `Save::world_with_policy` responds when active mods
/// differ from the mods recorded in the save (PR 4.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SaveLoadPolicy {
    /// Default (`Fit`): allow adding/removing/upgrading mods, run
    /// `on_save_upgrade` hooks in `sim_mod_index` order before
    /// `fit_components()`, strip removed component sections, keep removed
    /// mods' `authority_kv` dormant, and still strictly refuse schema downgrades.
    #[default]
    Fit,
    /// Opt-in strict mode: refuse to load whenever any sim-affecting mod was
    /// added, removed, upgraded, or downgraded relative to the save.
    Strict,
}

/// One mod's schema version transition detected on save load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveModUpgrade {
    pub mod_id: String,
    pub from_schema: u32,
    pub to_schema: u32,
}

/// Diff between a save's recorded sim-affecting mods and the active profile's
/// sim-affecting mods (client-only mods are excluded).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveModDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub upgraded: Vec<SaveModUpgrade>,
    pub downgraded: Vec<SaveModUpgrade>,
    /// Mods whose semver string changed while `schema_version` remained equal
    /// (`(mod_id, saved_version, active_version)`). Allowed under `Fit`.
    pub version_changed: Vec<(String, String, String)>,
}

impl SaveModDiff {
    /// True if any sim-affecting mod was added, removed, or changed schema version.
    pub fn has_mod_changes(&self) -> bool {
        !self.added.is_empty()
            || !self.removed.is_empty()
            || !self.upgraded.is_empty()
            || !self.downgraded.is_empty()
    }

    /// True if loading under `Fit` will strip removed mod data or run schema
    /// upgrades, requiring an automatic `save-backups/mod-strip-...` backup
    /// before mutating or loading the save.
    pub fn requires_backup(&self) -> bool {
        !self.removed.is_empty() || !self.upgraded.is_empty()
    }
}

/// Structured error returned by [`Save::world_with_policy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveLoadError {
    /// Refused under both `Fit` and `Strict`: an active mod's `schema_version`
    /// is strictly lower than the save's recorded `schema_version`.
    DowngradeRefused(SaveModDiff),
    /// Refused under `SaveLoadPolicy::Strict`: active sim-affecting mods do not
    /// match the save's mod manifest.
    StrictPolicyRefused(SaveModDiff),
    /// A mod's `on_save_upgrade` hook returned an error (its mutations were
    /// rolled back atomically via `ColdCx`).
    UpgradeHookFailed { mod_id: String, reason: String },
    /// Any other save-load failure (level mismatch, install error, etc.).
    Other(String),
}

impl std::fmt::Display for SaveLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveLoadError::DowngradeRefused(diff) => {
                write!(f, "save refused due to mod schema downgrade: ")?;
                for (i, d) in diff.downgraded.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(
                        f,
                        "{} (save v{} -> active v{})",
                        d.mod_id, d.from_schema, d.to_schema
                    )?;
                }
                Ok(())
            }
            SaveLoadError::StrictPolicyRefused(diff) => write!(
                f,
                "save refused under Strict mod policy (added={:?}, removed={:?}, upgraded={:?})",
                diff.added, diff.removed, diff.upgraded
            ),
            SaveLoadError::UpgradeHookFailed { mod_id, reason } => {
                write!(f, "mod {mod_id:?} save upgrade failed: {reason}")
            }
            SaveLoadError::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for SaveLoadError {}

impl From<SaveLoadError> for String {
    fn from(err: SaveLoadError) -> String {
        err.to_string()
    }
}

fn normalize_label(label: &str) -> Option<Cow<'_, str>> {
    let trimmed = label.trim();
    if trimmed.is_empty() || trimmed == "****" {
        return None;
    }
    if trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
        Some(Cow::Owned(trimmed.to_ascii_lowercase()))
    } else {
        Some(Cow::Borrowed(trimmed))
    }
}

/// Lookup table mapping old 2DA row numbers to the loaded level's numbers
/// via normalized lowercase `label` strings.
struct RowRemap {
    old_to_new: BTreeMap<u16, u16>,
    removed_labels: BTreeMap<u16, String>,
    gone: BTreeSet<String>,
}

impl RowRemap {
    fn build(was: &[(u16, String)], now: &[(u16, String)]) -> Option<Self> {
        if was.is_empty() || now.is_empty() || was == now {
            return None;
        }
        let mut old_by_row: BTreeMap<u16, Cow<'_, str>> = BTreeMap::new();
        for (row, label) in was {
            if let Some(clean) = normalize_label(label) {
                old_by_row.entry(*row).or_insert(clean);
            }
        }
        let mut new_by_row: BTreeMap<u16, Cow<'_, str>> = BTreeMap::new();
        for (row, label) in now {
            if let Some(clean) = normalize_label(label) {
                new_by_row.entry(*row).or_insert(clean);
            }
        }
        if old_by_row.is_empty() || new_by_row.is_empty() || old_by_row == new_by_row {
            return None;
        }

        // Pin rows whose label stayed at the exact same row index first so
        // unchanged duplicate-label rows never shift onto each other.
        let mut old_to_new = BTreeMap::new();
        let mut used_new = BTreeSet::new();
        let mut unpinned_old: BTreeMap<Cow<'_, str>, Vec<u16>> = BTreeMap::new();
        for (&row, label) in &old_by_row {
            if new_by_row
                .get(&row)
                .is_some_and(|now_label| now_label == label)
            {
                old_to_new.insert(row, row);
                used_new.insert(row);
            } else {
                unpinned_old.entry(label.clone()).or_default().push(row);
            }
        }

        let mut avail_new: BTreeMap<Cow<'_, str>, Vec<u16>> = BTreeMap::new();
        for (&row, label) in &new_by_row {
            if !used_new.contains(&row) {
                avail_new.entry(label.clone()).or_default().push(row);
            }
        }

        // Pair remaining unpinned rows with the same label 1-to-1 in ascending
        // row order; any excess old copies have no remaining slot and are removed.
        let mut removed_labels = BTreeMap::new();
        for (label, old_rows) in unpinned_old {
            let new_rows = avail_new.get(&label).map(Vec::as_slice).unwrap_or(&[]);
            for (idx, &old_row) in old_rows.iter().enumerate() {
                if let Some(&new_row) = new_rows.get(idx) {
                    old_to_new.insert(old_row, new_row);
                } else {
                    removed_labels.insert(old_row, label.clone().into_owned());
                }
            }
        }

        if removed_labels.is_empty() && old_to_new.iter().all(|(old, new)| old == new) {
            return None;
        }
        Some(Self {
            old_to_new,
            removed_labels,
            gone: BTreeSet::new(),
        })
    }

    fn map_row(&mut self, old: u16, record_gone: bool) -> Option<u16> {
        if let Some(&new_row) = self.old_to_new.get(&old) {
            return Some(new_row);
        }
        if let Some(label) = self.removed_labels.get(&old) {
            if record_gone {
                self.gone.insert(label.clone());
            }
            return None;
        }
        Some(old)
    }

    fn remap_slot(&mut self, row: &mut u16, record_gone: bool) -> bool {
        match self.map_row(*row, record_gone) {
            Some(new_row) => {
                *row = new_row;
                true
            }
            None => false,
        }
    }

    fn map_bitset<const WORDS: usize>(
        &mut self,
        rows: Rows<WORDS>,
        record_gone: bool,
    ) -> Rows<WORDS> {
        rows.remap(|row| self.map_row(row, record_gone))
    }

    fn finish(self) -> Vec<String> {
        self.gone.into_iter().collect()
    }
}

fn remap_weapon_feats(weapon: &mut Weapon, feats: &mut RowRemap) {
    weapon.proficiency = weapon.proficiency.and_then(|row| feats.map_row(row, false));
    weapon.focus = weapon.focus.and_then(|row| feats.map_row(row, false));
    weapon.specialization = weapon
        .specialization
        .and_then(|row| feats.map_row(row, false));
}

fn remap_sheet(sheet: &mut Sheet, powers: Option<&mut RowRemap>, feats: Option<&mut RowRemap>) {
    if let Some(p) = powers {
        sheet.powers = p.map_bitset(sheet.powers, true);
        if sheet.form != 0 && !p.remap_slot(&mut sheet.form, true) {
            sheet.form = 0;
        }
        for slot in &mut sheet.items {
            if let Some(carried) = slot.as_mut()
                && !p.remap_slot(&mut carried.row, true)
            {
                *slot = None;
            }
        }
        sheet.picks.remap_powers(&mut |row| p.map_row(row, true));
        sheet
            .bar
            .remap_powers(&mut |row, warn| p.map_row(row, warn));
    }
    if let Some(f) = feats {
        sheet.feats = f.map_bitset(sheet.feats, true);
        sheet.gear.feats = f.map_bitset(sheet.gear.feats, true);
        for weapon in sheet.weapons.iter_mut().flatten() {
            remap_weapon_feats(weapon, f);
        }
    }
}

fn remap_fighter(fighter: &mut Fighter, powers: &mut RowRemap) -> bool {
    let before = (
        fighter.last_command.force,
        fighter.effects.lasting,
        fighter.pack,
    );
    if fighter.last_command.force != 0 && !powers.remap_slot(&mut fighter.last_command.force, true)
    {
        fighter.last_command.force = 0;
    }
    for slot in &mut fighter.effects.lasting {
        if let Some(lasting) = slot.as_mut()
            && lasting.spell != u16::MAX
            && !powers.remap_slot(&mut lasting.spell, true)
        {
            *slot = None;
        }
    }
    if let Some(shield) = fighter.pack.shield.as_mut()
        && shield.row != u16::MAX
        && !powers.remap_slot(&mut shield.row, true)
    {
        fighter.pack.shield = None;
    }
    if let Some(stim) = fighter.pack.stim.as_mut()
        && !powers.remap_slot(&mut stim.row, true)
    {
        fighter.pack.stim = None;
        fighter.pack.vitality = 0;
    }
    if let Some((row, _)) = fighter.pack.using.as_mut()
        && !powers.remap_slot(row, true)
    {
        fighter.pack.using = None;
        fighter.pack.ordered = false;
    }
    if let Some(row) = fighter.pack.queued.as_mut()
        && !powers.remap_slot(row, true)
    {
        fighter.pack.queued = None;
    }
    if fighter.pack.last.1 != 0 && !powers.remap_slot(&mut fighter.pack.last.0, false) {
        fighter.pack.last = (0, 0);
    }
    (
        fighter.last_command.force,
        fighter.effects.lasting,
        fighter.pack,
    ) != before
}

fn remap_entity(
    entity: &mut EntityState,
    mut powers: Option<&mut RowRemap>,
    feats: Option<&mut RowRemap>,
) -> bool {
    let mut changed = false;
    if let Some(sheet) = entity.sheet.as_mut() {
        let before = *sheet;
        remap_sheet(sheet, powers.as_deref_mut(), feats);
        changed |= *sheet != before;
    }
    if let (Some(fighter), Some(p)) = (entity.fighter.as_mut(), powers) {
        changed |= remap_fighter(fighter, p);
    }
    changed
}

fn remap_properties(props: &mut Vec<Property>, feats: &mut RowRemap, record_gone: bool) {
    props.retain_mut(|prop| match prop {
        Property::Feat(row) | Property::Limit(Limit::Feat(row)) => {
            feats.remap_slot(row, record_gone)
        }
        _ => true,
    });
}

fn remap_item_facts(
    facts: &mut ItemFacts,
    powers: Option<&mut RowRemap>,
    feats: Option<&mut RowRemap>,
) {
    if let Some(p) = powers
        && let Some(spell) = facts.spell.as_mut()
        && !p.remap_slot(&mut spell.row, true)
    {
        facts.spell = None;
    }
    if let Some(f) = feats {
        remap_properties(&mut facts.properties, f, true);
        for upgrade in &mut facts.upgrades {
            remap_properties(&mut upgrade.properties, f, true);
        }
        facts.limits.retain_mut(|limit| match limit {
            Limit::Feat(row) => f.remap_slot(row, true),
            _ => true,
        });
        facts.needs.retain_mut(|row| f.remap_slot(row, true));
        facts.gear.feats = f.map_bitset(facts.gear.feats, false);
        if let Some(weapon) = facts.weapon.as_mut() {
            remap_weapon_feats(weapon, f);
        }
        if let Some(bare) = facts.bare.as_mut() {
            remap_weapon_feats(bare, f);
        }
    }
}

fn remap_use(
    talent: &mut Use,
    powers: Option<&mut RowRemap>,
    feats: Option<&mut RowRemap>,
) -> bool {
    match talent {
        Use::Power(row) => powers.is_none_or(|p| p.remap_slot(row, true)),
        Use::Feat(row) => feats.is_none_or(|f| f.remap_slot(row, true)),
    }
}

fn remap_delayed(delayed: &mut Vec<Delayed>, powers: &mut RowRemap) {
    delayed.retain_mut(|entry| {
        let Some(cast) = entry.spell.as_mut() else {
            return true;
        };
        powers.remap_slot(&mut cast.row, true)
    });
}

fn remap_queues(
    actions: &mut BTreeMap<u32, Vec<Queued>>,
    mut powers: Option<&mut RowRemap>,
    mut feats: Option<&mut RowRemap>,
) {
    actions.retain(|_, queue| {
        queue.retain_mut(|queued| match &mut queued.action {
            Action::Cast { row, .. } => powers
                .as_deref_mut()
                .is_none_or(|p| p.remap_slot(row, true)),
            Action::Talent { talent, .. } => {
                remap_use(talent, powers.as_deref_mut(), feats.as_deref_mut())
            }
            _ => true,
        });
        !queue.is_empty()
    });
}

/// Remaps saved Force power and feat row numbers across mod additions,
/// removals, or load-order shifts using the `spells.2da` and `feat.2da`
/// label tables stored with the save.
fn fit_powers_and_feats(
    snapshot: &mut Snapshot,
    script: &mut ScriptVmState,
    was_powers: &[(u16, String)],
    was_feats: &[(u16, String)],
    level: &Level,
) -> (Vec<String>, Vec<String>) {
    let (now_powers, now_feats) = level.scripts().map_or((&[][..], &[][..]), |lib| {
        (lib.power_labels(), lib.feat_labels())
    });
    let mut power_map = RowRemap::build(was_powers, now_powers);
    let mut feat_map = RowRemap::build(was_feats, now_feats);
    if power_map.is_none() && feat_map.is_none() {
        return (Vec::new(), Vec::new());
    }

    snapshot.remap_entities(|entity| remap_entity(entity, power_map.as_mut(), feat_map.as_mut()));
    if !snapshot.goods.known.is_empty() {
        let goods = Arc::make_mut(&mut snapshot.goods);
        for facts in goods.known.values_mut() {
            remap_item_facts(facts, power_map.as_mut(), feat_map.as_mut());
        }
    }
    for slot in script.party.available.values_mut() {
        if let Some(kept) = slot.kept.as_mut() {
            remap_sheet(&mut kept.sheet, power_map.as_mut(), feat_map.as_mut());
        }
    }
    for facts in script.known.values_mut() {
        remap_item_facts(facts, power_map.as_mut(), feat_map.as_mut());
    }
    if let Some(p) = power_map.as_mut() {
        script.applied.retain_mut(|applied| {
            matches!(applied.spell, u16::MAX | Applied::BLOW)
                || p.remap_slot(&mut applied.spell, true)
        });
        remap_delayed(&mut script.delayed, p);
        for (_, spell, _) in &mut script.spell_events {
            if let Ok(row) = u16::try_from(*spell) {
                *spell = p.map_row(row, false).map_or(-1, i32::from);
            }
        }
        script.last.retain(|&(_, kind), value| {
            if kind != last::SPELL {
                return true;
            }
            let Ok(row) = u16::try_from(*value) else {
                return true;
            };
            match p.map_row(row, false) {
                Some(new_row) => {
                    *value = u32::from(new_row);
                    true
                }
                None => false,
            }
        });
    }
    remap_queues(&mut script.actions, power_map.as_mut(), feat_map.as_mut());
    for left in script.left.values_mut() {
        if let Some(p) = power_map.as_mut() {
            remap_delayed(&mut left.delayed, p);
        }
        remap_queues(&mut left.actions, power_map.as_mut(), feat_map.as_mut());
    }
    for intent in script.intents.values_mut() {
        if let Some(talent) = intent.talent.as_mut()
            && !remap_use(talent, power_map.as_mut(), feat_map.as_mut())
        {
            intent.talent = None;
        }
    }
    for (_, choices) in &mut script.levelling {
        if let Some(p) = power_map.as_mut() {
            choices.powers.retain_mut(|row| p.remap_slot(row, true));
        }
        if let Some(f) = feat_map.as_mut() {
            choices.feats.retain_mut(|row| f.remap_slot(row, true));
        }
    }

    (
        power_map.map_or_else(Vec::new, RowRemap::finish),
        feat_map.map_or_else(Vec::new, RowRemap::finish),
    )
}

fn write_saved_mods(out: &mut Writer, mods: &[SavedModRecord]) {
    out.u32(u32::try_from(mods.len()).expect("fewer than 2^32 saved mods"));
    for m in mods {
        out.string(&m.id);
        out.string(&m.version);
        out.u32(m.schema_version);
        out.bytes(&m.digest);
    }
}

fn read_saved_mods(input: &mut Reader) -> Result<Vec<SavedModRecord>, DecodeError> {
    let count = input.u32()? as usize;
    if count > 4096 {
        return Err(input.invalid("saved mod count", input.at()));
    }
    let mut mods = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let id = input.string()?;
        let version = input.string()?;
        let schema_version = input.u32()?;
        let digest: [u8; 32] = input.array()?;
        mods.push(SavedModRecord {
            id,
            version,
            schema_version,
            digest,
        });
    }
    Ok(mods)
}

fn snapshot_has_trace_of_mod(snapshot: &Snapshot, mod_id: &str) -> bool {
    snapshot
        .mod_components
        .iter()
        .chain(&snapshot.authority_components)
        .any(|s| s.mod_id == mod_id && !s.rows.is_empty())
        || snapshot.stash.iter().any(|stashed| {
            stashed
                .mod_components
                .iter()
                .chain(&stashed.authority_components)
                .any(|s| s.mod_id == mod_id && !s.rows.is_empty())
        })
        || snapshot
            .mod_kv
            .iter()
            .chain(&snapshot.authority_kv)
            .any(|s| s.mod_id == mod_id && (!s.entries.is_empty() || s.rng_counter != 0))
        || (snapshot.mod_data.tables.filled()).any(|table| table.mod_id() == mod_id)
}

fn snapshot_referenced_mod_ids(snapshot: &Snapshot) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for s in snapshot
        .mod_components
        .iter()
        .chain(&snapshot.authority_components)
    {
        ids.insert(s.mod_id.clone());
    }
    for stashed in snapshot.stash.iter() {
        for s in stashed
            .mod_components
            .iter()
            .chain(&stashed.authority_components)
        {
            ids.insert(s.mod_id.clone());
        }
    }
    for s in snapshot.mod_kv.iter().chain(&snapshot.authority_kv) {
        ids.insert(s.mod_id.clone());
    }
    for table in snapshot.mod_data.tables.filled() {
        ids.insert(table.mod_id().to_string());
    }
    ids
}

fn write_row_labels(out: &mut Writer, labels: &[(u16, String)]) {
    out.u32(labels.len() as u32);
    for (row, label) in labels {
        out.u16(*row);
        out.string(label);
    }
}

fn read_row_labels(input: &mut Reader) -> Result<Vec<(u16, String)>, DecodeError> {
    let count = input.u32()? as usize;
    let mut labels = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let row = input.u16()?;
        let label = input.string()?;
        labels.push((row, label));
    }
    Ok(labels)
}

/// Fits `snapshot`, made with the sets `was`, to `level`'s sets
/// (`Snapshot::fit_stances`). The sets it is fitted to are the level's when
/// the snapshot's rules are MDA, and none under JA's rules, as
/// `SimWorld::stance_ids` gives them. In a level without Jedi Academy's
/// skeleton no fighter keeps a pose. Returns those sets and the names of the
/// sets that are gone.
fn fit_snapshot(
    snapshot: &mut Snapshot,
    was: &[(String, [u8; 32])],
    level: &Level,
) -> (Vec<(String, [u8; 32])>, Vec<String>) {
    let now = crate::world::stances::played_ids(snapshot.saber_rules, level);
    let lent = crate::world::stances::own_frames(level);
    let gone = snapshot.fit_stances(was, &now, lent);
    (now, gone)
}

/// KOTOR 2's global that says the main character is a man.
pub const PLAYER_GENDER: &str = "000_PLAYER_GENDER";

/// Sets KOTOR 2's `000_PLAYER_GENDER` to TRUE in a save that lacks it when
/// the first seat's character is a man (issue 522). The game's scripts set
/// it only to TRUE and only for a man: the prologue's first entry
/// (`a_bet3m4`, 001EBO) and every fresh entry into Peragus's medical bay
/// (`a_hatchopen`, 101PER). The original's skip-prologue choice passes
/// through 001EBO first. No other script writes it outside a developer's
/// cutscene setup (`a_setup_cs`, 301NAR), which writes it FALSE, so a
/// save that holds it at all is left alone. A man's save without it lost
/// it, and the scenes that test it (`c_ismale`: the Handmaiden joining on
/// the Ebon Hawk after Telos) would play as for a woman. Only a module
/// whose `globalcat.2da` declares the boolean is touched.
pub fn restore_player_gender(
    script: &mut ScriptVmState,
    declared: &BTreeMap<String, crate::module::Global>,
    personas: &[crate::persona::Persona],
) -> bool {
    let is_declared =
        declared.get(&crate::script::key(PLAYER_GENDER)) == Some(&crate::module::Global::Boolean);
    let held = script
        .booleans
        .keys()
        .any(|name| name.eq_ignore_ascii_case(PLAYER_GENDER));
    let man = crate::persona::of(personas, crate::input::Seat(0))
        .is_some_and(|persona| persona.gender == crate::persona::MALE);
    let restore = is_declared && !held && man;
    if restore {
        crate::script::set_global(&mut script.booleans, PLAYER_GENDER, true);
    }
    restore
}

/// The world made from `snapshot`, already fitted to `level`'s sets
/// (`fit_snapshot`), with the scripts' state `script`. `gone` names the sets
/// the fit found gone. Under MDA in a level with sets, a fighter the fit left
/// in no set takes its table row's set. Under JA's rules, or in a level
/// without sets, no stance upkeep runs, so the world is the saved one.
fn fit_sim_modes(
    snapshot: &mut Snapshot,
    saved_mods: &[SavedModRecord],
    diff: &SaveModDiff,
    level: &Level,
) {
    let has_non_builtin = snapshot
        .active_sim_modes
        .iter()
        .copied()
        .chain(snapshot.pending_mode_switch.map(|p| p.mod_index))
        .any(|idx| !combat_api::is_builtin_index(idx));
    if !has_non_builtin {
        return;
    }
    let hooks = level.mods().map(|mods| mods.hooks());
    let switchable_indices: BTreeSet<u16> = hooks
        .as_ref()
        .map_or(&[][..], |h| h.sim_modes.as_slice())
        .iter()
        .filter(|spec| spec.switchable)
        .map(|spec| spec.mod_index)
        .collect();
    let added_indices: BTreeSet<u16> = if diff.added.is_empty() {
        BTreeSet::new()
    } else if let Some(hooks) = hooks.as_ref() {
        let added_ids: BTreeSet<&str> = diff.added.iter().map(String::as_str).collect();
        hooks
            .mod_ids
            .iter()
            .filter(|(_, id)| added_ids.contains(id.as_str()))
            .filter_map(|(&idx, _)| u16::try_from(idx).ok())
            .collect()
    } else {
        BTreeSet::new()
    };
    let was_saved_builtin = |idx: u16| {
        saved_mods.get(usize::from(idx)).is_some_and(|saved| {
            level.combat_modes().by_id(&saved.id).is_some_and(|entry| {
                entry
                    .mod_index_u16()
                    .is_some_and(combat_api::is_builtin_index)
            })
        })
    };
    let keep = |idx: u16| {
        combat_api::is_builtin_index(idx)
            || (switchable_indices.contains(&idx)
                && !added_indices.contains(&idx)
                && !was_saved_builtin(idx))
    };
    snapshot.active_sim_modes.retain(|&idx| keep(idx));
    if let Some(pending) = snapshot.pending_mode_switch
        && !keep(pending.mod_index)
    {
        snapshot.pending_mode_switch = None;
    }
}

fn fit_components(snapshot: &mut Snapshot, level: &Level) -> Vec<String> {
    let mut descriptors = level
        .mods()
        .map_or_else(Vec::new, |mods| mods.components().to_vec());
    for (nth, native) in (0..).zip(level.native_hooks()) {
        let mod_index = u32::from(sim_world::native_hooks::FIRST_NATIVE + nth);
        let components = (0..).zip(native.components);
        descriptors.extend(components.map(|(local_index, component)| {
            crate::hooks::ComponentDescriptor {
                mod_id: native.id.clone(),
                component_id: component.id,
                mod_index,
                local_index,
                size: component.size,
                sync: component.sync,
            }
        }));
    }
    for registered in level.combat_modes().entries() {
        let mod_id = &registered.description().id;
        for comp in &registered.description().components {
            let desc = crate::hooks::ComponentDescriptor {
                mod_id: mod_id.clone(),
                component_id: comp.component_id.clone(),
                mod_index: registered.mod_index(),
                local_index: comp.local_index,
                size: comp.size,
                sync: comp.sync,
            };
            if let Some(slot) = descriptors
                .iter_mut()
                .find(|d| d.mod_id == desc.mod_id && d.component_id == desc.component_id)
            {
                *slot = desc;
            } else {
                descriptors.push(desc);
            }
        }
    }
    let mut gone = Vec::new();
    crate::components::fit_sections(
        snapshot.mod_components.as_mut_vec(),
        crate::hooks::ComponentSync::AllPeers,
        &descriptors,
        &mut gone,
    );
    crate::components::fit_sections(
        snapshot.authority_components.as_mut_vec(),
        crate::hooks::ComponentSync::AuthorityOnly,
        &descriptors,
        &mut gone,
    );
    let mut stashed_changed = false;
    let mut modules = snapshot.stash.to_vec();
    for stashed in &mut modules {
        let before_all = stashed.mod_components.len();
        let before_auth = stashed.authority_components.len();
        crate::components::fit_sections(
            &mut stashed.mod_components,
            crate::hooks::ComponentSync::AllPeers,
            &descriptors,
            &mut gone,
        );
        crate::components::fit_sections(
            &mut stashed.authority_components,
            crate::hooks::ComponentSync::AuthorityOnly,
            &descriptors,
            &mut gone,
        );
        if stashed.mod_components.len() != before_all
            || stashed.authority_components.len() != before_auth
        {
            stashed_changed = true;
        }
    }
    if stashed_changed {
        snapshot.stash = crate::snapshot::Stash::new(modules);
    }
    gone
}

struct FittedGone {
    stances: Vec<String>,
    powers: Vec<String>,
    feats: Vec<String>,
    components: Vec<String>,
}

fn fitted_world(
    snapshot: &Snapshot,
    level: Level,
    script: ScriptVmState,
    gone: FittedGone,
    rules: Arc<rules::RuleBook>,
) -> Result<SimWorld, InstallError> {
    let mut script = script;
    if let Some(module) = level.module() {
        restore_player_gender(&mut script, &module.globals, &snapshot.personas);
    }
    let mut world = SimWorld::from_snapshot_with_rules(snapshot, level, rules)?;
    if !world.stance_ids().is_empty() {
        world.restance();
    }
    world.set_script_state(script);
    world.stances_gone_with(gone.stances);
    world.powers_gone_with(gone.powers);
    world.feats_gone_with(gone.feats);
    world.components_gone_with(gone.components);
    Ok(world)
}

impl Save {
    /// Fits the save's snapshot to `level`'s sets, powers, and feats and updates
    /// its stored label tables (`fit_snapshot`, `fit_powers_and_feats`).
    /// Returns the names of the stance sets that are gone.
    pub fn fit(&mut self, level: &Level) -> Vec<String> {
        let (now, gone) = fit_snapshot(&mut self.snapshot, &self.stances, level);
        self.stances = now;
        let _ = fit_powers_and_feats(
            &mut self.snapshot,
            &mut self.script,
            &self.power_labels,
            &self.feat_labels,
            level,
        );
        let power_labels = level.power_labels();
        if !power_labels.is_empty() {
            self.power_labels = power_labels;
        }
        let feat_labels = level.feat_labels();
        if !feat_labels.is_empty() {
            self.feat_labels = feat_labels;
        }
        gone
    }

    /// What loading in `level` re-stamps (the save migrations design, part
    /// 3): none when the save is stamped with `level`'s data already, else
    /// its digest, taken on. Refused when `level` is another level (or
    /// game, or player count): only the data under it may have changed.
    /// The modules it left are re-stamped as they are entered
    /// (`SimWorld::stale_stamp`).
    pub fn restamp(&self, level: &Level) -> Result<Option<Restamp>, String> {
        let here = level.id();
        let same = self.level.name == here.name
            && match (&self.snapshot.place, level.place()) {
                (Some(stamped), Some(place)) => Restamp::matches(stamped, &place),
                (None, None) => true,
                _ => false,
            };
        if !same {
            let error = InstallError::WrongLevel {
                snapshot: self.level.name.clone(),
                level: here.name,
            };
            return Err(format!("{error}: the save was made in another level"));
        }
        Ok((self.level.digest != here.digest).then_some(Restamp {
            module: here.name,
            from: self.level.digest,
            to: here.digest,
        }))
    }

    /// The world going on from this save in `level` (the level it was
    /// made in, re-stamped with its data if that changed, else refused:
    /// `restamp`), for a session that holds `seats`: the save's
    /// own count does not fix it (I31: guests take its companions), though
    /// every player of its own keeps a seat. Numbered from `tick` when given,
    /// as a running session's ticks only rise (the reload after the party
    /// fell, I30 P13). The menu's load and the reload both make it here.
    /// No container is held open in it (`containers::let_go`), no video
    /// effect shows, and the area's music plays as placed
    /// (`AreaSound::play_as_placed`), and its area fades in
    /// (`Snapshot::fade_in_as_loaded`). The save's set numbers are fitted to
    /// the stance sets `level` has (`fit`), and the world names the sets
    /// that are gone (`SimWorld::stances_gone`).
    pub fn world(&self, level: &Level, seats: u8, tick: Option<u64>) -> Result<SimWorld, String> {
        self.world_with_rules(level, seats, tick, Arc::new(rules::RuleBook::defaults()))
    }

    /// Computes the sim-affecting mod diff between this save and `level`'s
    /// active mod profile (client-only mods are ignored).
    pub fn diff_mods(&self, level: &Level) -> SaveModDiff {
        let active: &[SavedModRecord] = &level.saved_records();
        let builtin_mode_ids: BTreeSet<&str> = level
            .combat_modes()
            .entries()
            .iter()
            .filter(|m| m.mod_index_u16().is_some_and(combat_api::is_builtin_index))
            .map(|m| m.description().id.as_str())
            .collect();
        let mut diff = SaveModDiff::default();
        if self.mods.is_empty() {
            let mut active_ids: BTreeSet<&str> = active.iter().map(|m| m.id.as_str()).collect();
            active_ids.extend(builtin_mode_ids.iter().copied());
            for active_mod in active {
                let has_trace = snapshot_has_trace_of_mod(&self.snapshot, &active_mod.id);
                if has_trace {
                    if active_mod.schema_version > 0 {
                        diff.upgraded.push(SaveModUpgrade {
                            mod_id: active_mod.id.clone(),
                            from_schema: LEGACY_SCHEMA_VERSION,
                            to_schema: active_mod.schema_version,
                        });
                    }
                } else {
                    diff.added.push(active_mod.id.clone());
                    if active_mod.schema_version > 0 {
                        diff.upgraded.push(SaveModUpgrade {
                            mod_id: active_mod.id.clone(),
                            from_schema: 0,
                            to_schema: active_mod.schema_version,
                        });
                    }
                }
            }
            for saved_mod_id in snapshot_referenced_mod_ids(&self.snapshot) {
                if !active_ids.contains(saved_mod_id.as_str()) {
                    diff.removed.push(saved_mod_id);
                }
            }
            return diff;
        }

        let active_by_id: BTreeMap<&str, &SavedModRecord> =
            active.iter().map(|m| (m.id.as_str(), m)).collect();
        let saved_by_id: BTreeMap<&str, &SavedModRecord> =
            self.mods.iter().map(|m| (m.id.as_str(), m)).collect();

        for saved_mod in &self.mods {
            if builtin_mode_ids.contains(saved_mod.id.as_str()) {
                continue;
            }
            match active_by_id.get(saved_mod.id.as_str()) {
                None => diff.removed.push(saved_mod.id.clone()),
                Some(active_mod) => {
                    if active_mod.schema_version < saved_mod.schema_version {
                        diff.downgraded.push(SaveModUpgrade {
                            mod_id: saved_mod.id.clone(),
                            from_schema: saved_mod.schema_version,
                            to_schema: active_mod.schema_version,
                        });
                    } else if active_mod.schema_version > saved_mod.schema_version {
                        diff.upgraded.push(SaveModUpgrade {
                            mod_id: saved_mod.id.clone(),
                            from_schema: saved_mod.schema_version,
                            to_schema: active_mod.schema_version,
                        });
                    } else if active_mod.version != saved_mod.version {
                        diff.version_changed.push((
                            saved_mod.id.clone(),
                            saved_mod.version.clone(),
                            active_mod.version.clone(),
                        ));
                    }
                }
            }
        }
        for active_mod in active {
            if !saved_by_id.contains_key(active_mod.id.as_str()) {
                diff.added.push(active_mod.id.clone());
                if active_mod.schema_version > 0 {
                    diff.upgraded.push(SaveModUpgrade {
                        mod_id: active_mod.id.clone(),
                        from_schema: 0,
                        to_schema: active_mod.schema_version,
                    });
                }
            }
        }
        diff
    }

    /// Rebuilds the world from this save in `level` using `rules` and
    /// `SaveLoadPolicy::Fit` (the default mid-save mod lifecycle policy).
    pub fn world_with_rules(
        &self,
        level: &Level,
        seats: u8,
        tick: Option<u64>,
        rules: Arc<rules::RuleBook>,
    ) -> Result<SimWorld, String> {
        self.world_with_policy(level, seats, tick, rules, SaveLoadPolicy::Fit)
            .map_err(String::from)
    }

    /// Rebuilds the world from this save in `level` under `policy` (`Fit` or
    /// `Strict`). Always refuses schema downgrades (`active.schema_version <
    /// saved.schema_version`), runs `on_save_upgrade` hooks atomically via
    /// [`ColdCx`] in `sim_mod_index` order BEFORE `fit_components()`, strips
    /// removed component sections, and keeps removed mods' `authority_kv`
    /// dormant on disk.
    /// Verifies that every active or pending built-in combat mode recorded in
    /// the save's snapshot is registered on `level`.
    pub fn check_combat_modes(&self, level: &Level) -> Result<(), String> {
        let mut missing = Vec::new();
        for &mod_index in &self.snapshot.active_sim_modes {
            if combat_api::is_builtin_index(mod_index)
                && level
                    .combat_modes()
                    .by_mod_index(u32::from(mod_index))
                    .is_none()
                && !missing.contains(&mod_index)
            {
                missing.push(mod_index);
            }
        }
        if let Some(pending) = self.snapshot.pending_mode_switch
            && pending.active
            && combat_api::is_builtin_index(pending.mod_index)
            && level
                .combat_modes()
                .by_mod_index(u32::from(pending.mod_index))
                .is_none()
            && !missing.contains(&pending.mod_index)
        {
            missing.push(pending.mod_index);
        }
        if missing.is_empty() {
            return Ok(());
        }
        let records = level.saved_records();
        let known_mods: BTreeSet<&str> = records
            .iter()
            .map(|r| r.id.as_str())
            .chain(
                level
                    .combat_modes()
                    .entries()
                    .iter()
                    .map(|m| m.description().id.as_str()),
            )
            .collect();
        let unknown_ids: Vec<String> = self
            .snapshot
            .mod_components
            .iter()
            .chain(self.snapshot.authority_components.iter())
            .map(|s| s.mod_id.as_str())
            .filter(|id| !known_mods.contains(id))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_string)
            .collect();
        let index_list = missing
            .iter()
            .map(|idx| format!("0x{idx:04X}"))
            .collect::<Vec<_>>()
            .join(", ");
        if unknown_ids.is_empty() {
            Err(format!(
                "this save requires a built-in combat mode that is not included in this build (mode index {index_list})"
            ))
        } else {
            Err(format!(
                "this save requires built-in combat mode {} (mode index {index_list}), which is not included in this build",
                unknown_ids.join(", ")
            ))
        }
    }

    pub fn world_with_policy(
        &self,
        level: &Level,
        seats: u8,
        tick: Option<u64>,
        rules: Arc<rules::RuleBook>,
        policy: SaveLoadPolicy,
    ) -> Result<SimWorld, SaveLoadError> {
        self.check_combat_modes(level)
            .map_err(SaveLoadError::Other)?;
        let diff = self.diff_mods(level);
        if !diff.downgraded.is_empty() {
            return Err(SaveLoadError::DowngradeRefused(diff));
        }
        if policy == SaveLoadPolicy::Strict && diff.has_mod_changes() {
            return Err(SaveLoadError::StrictPolicyRefused(diff));
        }
        let restamp = self.restamp(level).map_err(SaveLoadError::Other)?;
        let mut snapshot = self.snapshot.clone();
        if diff.has_mod_changes() {
            // The hooks for events are others now, so all of them hear the event anew.
            snapshot.mod_data.heard.clear();
        }
        // Run `on_save_upgrade` hooks in strict `sim_mod_index` order BEFORE
        // `fit_components()`, each inside its own atomic `ColdCx` savepoint.
        if !diff.upgraded.is_empty() {
            let hooks = level.make_hooks();
            if !hooks.save_upgrades.is_empty() {
                let upgrades_by_mod: BTreeMap<&str, &SaveModUpgrade> = diff
                    .upgraded
                    .iter()
                    .map(|u| (u.mod_id.as_str(), u))
                    .collect();
                let mut kv =
                    crate::kv::ModKvStore::new(snapshot.shared.stream_seed(), hooks.kv_specs)
                        .with_tables(hooks.table_specs);
                kv.replace_from_snapshot(&snapshot.mod_kv, &snapshot.authority_kv);
                // The hook reads the rows in their old form and writes them in the new one.
                // Those that still have the old form afterwards are lost.
                kv.replace_data(&snapshot.mod_data);
                let mut components = crate::components::ModComponentTables::new(hooks.components);
                components.replace_from_snapshot(
                    &snapshot.mod_components,
                    &snapshot.authority_components,
                );
                let mut events = snapshot.deferred_mod_events.clone();
                let mut notices = Vec::new();
                for (&sim_mod_index, (mod_id, hook)) in &hooks.save_upgrades {
                    let Some(upg) = upgrades_by_mod.get(mod_id.as_str()) else {
                        continue;
                    };
                    let mut backend = crate::kv::WorldColdBackend {
                        kv: &mut kv,
                        components: &mut components,
                        events: &mut events,
                        notices: &mut notices,
                    };
                    let mut cx = ColdCx::new(mod_id.clone(), sim_mod_index, 0, false, &mut backend);
                    match hook.on_save_upgrade(upg.from_schema, upg.to_schema, &mut cx) {
                        Ok(()) => cx.commit(),
                        Err(reason) => {
                            cx.rollback();
                            return Err(SaveLoadError::UpgradeHookFailed {
                                mod_id: mod_id.clone(),
                                reason,
                            });
                        }
                    }
                }
                let (mod_kv, authority_kv) = kv.to_shared_sections();
                snapshot.mod_kv = mod_kv;
                snapshot.authority_kv = authority_kv;
                snapshot.mod_data = kv.data().clone();
                let (mod_comp, auth_comp) = components.to_sections();
                // Preserve any sections belonging to removed/other mods until
                // `fit_components()` strips them cleanly so `components_gone`
                // accurately reports every removed section.
                let active_keys: BTreeSet<(String, String)> = components
                    .descriptors()
                    .iter()
                    .map(|d| (d.mod_id.clone(), d.component_id.clone()))
                    .collect();
                snapshot
                    .mod_components
                    .retain(|s| !active_keys.contains(&(s.mod_id.clone(), s.component_id.clone())));
                snapshot.mod_components.extend(mod_comp);
                snapshot
                    .authority_components
                    .retain(|s| !active_keys.contains(&(s.mod_id.clone(), s.component_id.clone())));
                snapshot.authority_components.extend(auth_comp);
                snapshot.deferred_mod_events = events;
            }
        }
        // Under `Fit`, strip removed mods' replicated `all_peers` KV sections
        // (so dead keys are not broadcast to co-op clients) while preserving
        // removed mods' `authority_kv` namespaces dormant on disk.
        if !diff.removed.is_empty() {
            let removed_set: BTreeSet<&str> = diff.removed.iter().map(String::as_str).collect();
            snapshot
                .mod_kv
                .retain(|sec| !removed_set.contains(sec.mod_id.as_str()));
        }
        let (_, stances_gone) = fit_snapshot(&mut snapshot, &self.stances, level);
        let mut script = self.script.clone();
        let (powers_gone, feats_gone) = fit_powers_and_feats(
            &mut snapshot,
            &mut script,
            &self.power_labels,
            &self.feat_labels,
            level,
        );
        let components_gone = fit_components(&mut snapshot, level);
        fit_sim_modes(&mut snapshot, &self.mods, &diff, level);
        // The companions' kept templates the level lacks, as an install adds
        // them (`install::with_party_templates`).
        let level = crate::install::with_party_templates(level.clone(), &self.script.party);
        // Its objects brought onto the level's placements when the data
        // moved or the save was made before rosters were kept
        // (`crate::reconcile`).
        let reconciled = (level.place().is_some()
            && (restamp.is_some() || snapshot.roster.is_none()))
        .then(|| {
            let members = crate::install::members(&self.script.party);
            let party = Party {
                members: &members,
                items: &self.script.items,
            };
            let mut roster = snapshot.roster.as_deref().cloned();
            let held = Held {
                entities: &mut snapshot.entities,
                spawned: Arc::make_mut(&mut snapshot.spawned),
                roster: &mut roster,
                // Only a module left lists creatures to make.
                awaited: &mut Vec::new(),
                ids: &mut snapshot.ids,
                snap: restamp.is_some(),
            };
            let report = reconcile(held, &level, &party);
            snapshot.roster = roster.map(Arc::new);
            report
        });
        let saved_cell = snapshot.place.as_ref().map(|place| place.cell);
        snapshot.place = level.place().map(|mut place| {
            if let Some(cell) = saved_cell {
                place.cell = cell;
            }
            place
        });
        snapshot.seats_held = self.seats_for(seats);
        // The world makes its droids again (`crate::remote`).
        snapshot.remotes.clear();
        // A loaded game shows no video effect. TSL's executable writes no
        // save field for one (`CamVidEffect`, a conversation file's, is
        // the only one it names), so its saves always load untinted.
        snapshot.video_effect = None;
        // A loaded game's area plays its music, battle music and ambience
        // as placed. Both executables save each track's rows and volumes
        // (`MusicDay`, `MusicBattle`, `AmbientSndDayVol`, …) but not
        // whether a script started or stopped it. So after a load the
        // music and the ambience play again and the battle music is off,
        // even when a script had started it (issue 322).
        snapshot.area_sound.play_as_placed();
        snapshot.fade_in_as_loaded();
        crate::containers::let_go(&mut snapshot, &level);
        if let Some(tick) = tick {
            snapshot.tick = tick;
        }
        // A fighter's recent events keep the clock of the session that
        // recorded them. One stamped after the loaded tick would count as
        // a new blow on every step until the clock caught up. Its held
        // blows and the held bolts keep that clock too, and would stay held
        // until it caught up.
        for entity in &mut snapshot.entities {
            if let Some(fighter) = entity.fighter.as_mut() {
                fighter.forget_after(snapshot.tick);
                for held in fighter.grace.iter_mut().flatten() {
                    *held = held.restamped(snapshot.tick);
                }
            }
            if let Some(missile) = entity.missile.as_mut() {
                missile.held = missile.held.map(|held| held.restamped(snapshot.tick));
            }
        }
        let dropped = match (level.scripts(), level.place()) {
            (Some(library), Some(place)) => {
                crate::reconcile::drop_stale_code(library, &mut script, &place.module)
            }
            _ => Vec::new(),
        };
        // The weapons in hand made again from their items, so a save made
        // under older item rules plays by this build's (issue 483).
        if let Some(library) = level.scripts() {
            for entity in &mut snapshot.entities {
                if let Some(sheet) = entity.sheet.as_mut() {
                    *sheet = script.rearmed(library.items(), entity.id.0, *sheet);
                }
            }
            let classes = library.classes();
            let updates: Vec<(usize, crate::combat::Sheet)> = {
                let instances = crate::Instances::in_snapshot(&level, &snapshot);
                script
                    .party
                    .available
                    .iter()
                    .filter_map(|(&npc, slot)| {
                        let id = slot.object?;
                        let at = snapshot.entities.iter().position(|e| e.id.0 == id)?;
                        let entity = &snapshot.entities[at];
                        let base = entity
                            .sheet
                            .or_else(|| instances.of_entity(entity).and_then(|f| f.sheet))?;
                        let mut sheet = base;
                        classes.catch_up_companion(&mut sheet, npc);
                        (sheet != base).then_some((at, sheet))
                    })
                    .collect()
            };
            for (at, sheet) in updates {
                snapshot.entities[at].sheet = Some(sheet);
            }
            for (&npc, slot) in &mut script.party.available {
                if let Some(kept) = slot.kept.as_mut() {
                    classes.catch_up_companion(&mut kept.sheet, npc);
                }
            }
        }
        let mut world = fitted_world(
            &snapshot,
            level,
            script,
            FittedGone {
                stances: stances_gone,
                powers: powers_gone,
                feats: feats_gone,
                components: components_gone,
            },
            rules,
        )
        .map_err(|error| SaveLoadError::Other(error.to_string()))?;
        if let Some(report) = reconciled {
            world.reconciled_with(report);
        }
        world.dropped_code_with(dropped);
        world.after_save_load();
        Ok(world)
    }

    /// Each of `seats` plays the companion with the given party number when
    /// it first takes a body in the world made from this save (the co-op
    /// lobby's choices). The choice is kept for the seat as a seat that
    /// drove a companion keeps it (`drivers::KEEP_MS`), so it is part of the
    /// snapshot and every machine agrees. A seat whose companion is not in
    /// the party takes a body by the usual rule. Any choice the save kept
    /// before is dropped.
    pub fn seat_companions(&mut self, seats: &[(crate::Seat, u8)]) {
        let at_ms = self.snapshot.time_ms;
        let mut kept: Vec<crate::snapshot::Kept> = (seats.iter())
            .map(|&(seat, npc)| crate::snapshot::Kept { seat, npc, at_ms })
            .collect();
        kept.sort_by_key(|kept| kept.seat);
        self.snapshot.kept = kept;
    }

    /// Queues the routines that make `wanted` the party (by party number) as
    /// this save loads, for the co-op lobby's choices: the members not wanted
    /// leave and their creatures are dismissed (`calls::dismiss`, as the party
    /// selection screen does), then each wanted companion outside the party is
    /// made beside the first player and joins (`SpawnAvailableNPC`,
    /// `AddPartyMember`).
    pub fn queue_party(&mut self, wanted: &[u8]) -> Result<(), String> {
        use crate::script::calls::{self, Call, int};
        let members = self.script.party.members.clone();
        for npc in members.iter().filter(|npc| !wanted.contains(npc)) {
            let name = calls::dismiss(*npc)?;
            (self.script.pending)
                .push_back(crate::script::Pending::new(&name, crate::script::MODULE));
        }
        for npc in wanted.iter().filter(|npc| !members.contains(npc)) {
            let npc = i32::from(*npc);
            let step = vec![
                Call::Routine("GetFirstPC", 0),
                Call::Routine("GetLocation", 1),
                int(npc),
                Call::Routine("SpawnAvailableNPC", 2),
                int(npc),
                Call::Routine("AddPartyMember", 2),
            ];
            let name = calls::queued(&[step])?;
            (self.script.pending)
                .push_back(crate::script::Pending::new(&name, crate::script::MODULE));
        }
        Ok(())
    }

    /// The module this save was made in is planned for `players` when it
    /// loads, in place of the players it was planned for when saved
    /// (`Place::players`): the co-op lobby's players present at Start, so
    /// its encounters are scaled for them.
    pub fn plan_for(&mut self, players: u8) {
        if let Some(place) = self.snapshot.place.as_mut() {
            place.players = players.max(1);
        }
    }

    /// The world this save holds in `level`, as it was saved. Unlike `world`,
    /// nothing is re-stamped, reconciled or let go, so `level` must be the
    /// level the save was made in. The save's set numbers are fitted to the
    /// stance sets `level` has (`fit`), and the world names the sets that are
    /// gone (`SimWorld::stances_gone`).
    pub fn world_as_saved(&self, level: Level) -> Result<SimWorld, InstallError> {
        self.world_as_saved_with_rules(level, Arc::new(rules::RuleBook::defaults()))
    }

    /// Rebuilds the saved world in `level` without reconciling or re-stamping,
    /// using `rules` while the world is constructed.
    pub fn world_as_saved_with_rules(
        &self,
        level: Level,
        rules: Arc<rules::RuleBook>,
    ) -> Result<SimWorld, InstallError> {
        let mut snapshot = self.snapshot.clone();
        let (_, gone) = fit_snapshot(&mut snapshot, &self.stances, &level);
        let mut script = self.script.clone();
        let (powers_gone, feats_gone) = fit_powers_and_feats(
            &mut snapshot,
            &mut script,
            &self.power_labels,
            &self.feat_labels,
            &level,
        );
        let components_gone = fit_components(&mut snapshot, &level);
        // The companions' kept templates the level lacks, as `world` and an
        // install add them, so that a playthrough resumed from a checkpoint
        // plays as a loaded game does, and its recording replays
        // (`Recording::play_checked` adds them too).
        let level = crate::install::with_party_templates(level, &script.party);
        fitted_world(
            &snapshot,
            level,
            script,
            FittedGone {
                stances: gone,
                powers: powers_gone,
                feats: feats_gone,
                components: components_gone,
            },
            rules,
        )
    }

    /// The seats a session asking for `seats` holds going on from this
    /// save: as many, or more when the save has players of its own past
    /// them (each keeps its seat).
    pub fn seats_for(&self, seats: u8) -> u8 {
        let players = self
            .snapshot
            .entities
            .iter()
            .filter_map(|entity| match entity.kind {
                Kind::Avatar(seat) => Some(seat.0.saturating_add(1)),
                _ => None,
            })
            .max()
            .unwrap_or(1);
        seats.max(players)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        out.bytes(MAGIC);
        out.u32(VERSION);
        out.u32(self.hz);
        out.u32(crate::pack::VERSION);
        self.level.write(&mut out);
        crate::world::stances::write_ids(&mut out, &self.stances);
        write_row_labels(&mut out, &self.power_labels);
        write_row_labels(&mut out, &self.feat_labels);
        write_saved_mods(&mut out, &self.mods);
        // A save holds no droid (`crate::remote`).
        let snapshot = if self.snapshot.remotes.is_empty() {
            self.snapshot.encode()
        } else {
            let mut grounded = self.snapshot.clone();
            grounded.remotes.clear();
            grounded.encode()
        };
        out.section(&snapshot);
        let mut script = Writer::default();
        self.script.encode(&mut script);
        out.section(&script.0);
        out.0
    }

    /// Encodes the save without any `authority_only` state (neither active
    /// nor stashed `authority_components`, `authority_kv`,
    /// `deferred_mod_events`, `contacts`, or `mod_data`), for co-op save copies sent to peers so
    /// host-only state never leaves the host.
    pub fn encode_without_authority(&self) -> Vec<u8> {
        let has_active_comp = !self.snapshot.authority_components.is_empty();
        let has_active_kv = !self.snapshot.authority_kv.is_empty();
        let has_deferred = !self.snapshot.deferred_mod_events.is_empty();
        let has_stashed = self
            .snapshot
            .stash
            .iter()
            .any(|m| !m.authority_components.is_empty());
        let has_contacts = !self.snapshot.contacts.is_empty();
        let has_data = !self.snapshot.mod_data.is_empty();
        let has_host_only = has_active_comp
            || has_active_kv
            || has_deferred
            || has_contacts
            || has_data
            || has_stashed;
        if !has_host_only {
            return self.encode();
        }
        let mut shared = self.clone();
        shared.snapshot.authority_components.clear();
        shared.snapshot.authority_kv.clear();
        shared.snapshot.deferred_mod_events.clear();
        shared.snapshot.contacts.clear();
        shared.snapshot.mod_data = Default::default();
        if has_stashed {
            let mut stripped = shared.snapshot.stash.to_vec();
            for stashed in &mut stripped {
                stashed.authority_components.clear();
            }
            shared.snapshot.stash = crate::snapshot::Stash::new(stripped);
        }
        shared.encode()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        Save::decode_versioned(bytes).map(|(save, _)| save)
    }

    /// `decode`, and the versions of the stored formats the bytes were
    /// written in (what a migration read them by).
    pub fn decode_versioned(bytes: &[u8]) -> Result<(Self, StoredVersions), DecodeError> {
        Save::decode_as(bytes, None).or_else(|error| {
            crate::snapshot::PRERELEASES
                .iter()
                .find_map(|prerelease| Save::decode_as(bytes, Some(prerelease)).ok())
                .ok_or(error)
        })
    }

    /// `decode_versioned`, its snapshot read as `prerelease` wrote its
    /// version if one is given.
    fn decode_as(
        bytes: &[u8],
        prerelease: Option<&'static Prerelease>,
    ) -> Result<(Self, StoredVersions), DecodeError> {
        let mut input = Reader::new("save", bytes).with_versions(Versions {
            prerelease,
            ..Versions::THIS_BUILD
        });
        input.header_since(MAGIC, Stored::Save, OLDEST, VERSION)?;
        let hz = input.u32()?;
        // The companions' templates' version (`party::Npc::template_data`).
        let pack = if input.since(crate::since::save::SAVE_MIGRATIONS) {
            input.u32()?
        } else {
            PACK_BEFORE_RECORDED
        };
        let level = LevelId::read(&mut input)?;
        let stances = if input.since(crate::since::save::SIM_STANCE_SETS) {
            crate::world::stances::read_ids(&mut input)?
        } else {
            Vec::new()
        };
        let (power_labels, feat_labels) = if input.since(crate::since::save::SAVE_POWER_FEAT_LABELS)
        {
            (read_row_labels(&mut input)?, read_row_labels(&mut input)?)
        } else {
            (Vec::new(), Vec::new())
        };
        let mods = if input.since(crate::since::save::PHASE4_MOD_STATE_AND_MANIFEST) {
            read_saved_mods(&mut input)?
        } else {
            Vec::new()
        };
        let mut versions = input.versions();
        versions.pack = pack;
        let snapshot = Snapshot::decode_stored(input.section()?, &mut versions)?;
        // Saves from before I16 have an empty section.
        let section = input.section()?;
        let script = if section.is_empty() {
            ScriptVmState::default()
        } else {
            // Read by the snapshot's version as just decoded: a poison's
            // course in it (`Effect::Poison`) is snapshot-versioned.
            let mut script = Reader::new("save's scripts", section).with_versions(versions);
            let state = ScriptVmState::decode(&mut script)?;
            script.finish()?;
            state
        };
        input.finish()?;
        let mut save = Save {
            hz,
            level,
            snapshot,
            script,
            stances,
            power_labels,
            feat_labels,
            mods,
        };
        crate::migrate::save(&mut save, versions)?;
        let found = StoredVersions {
            save: versions.save,
            snapshot: versions.snapshot,
            pack: versions.pack,
            prerelease: prerelease.map(|prerelease| prerelease.name),
        };
        Ok((save, found))
    }
}

/// The versions of the formats a save's bytes hold (`Save::decode_versioned`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredVersions {
    pub save: u32,
    pub snapshot: u32,
    pub pack: u32,
    /// The pre-release whose layout the snapshot was read by
    /// (`crate::snapshot::PRERELEASES`), if it was one's.
    pub prerelease: Option<&'static str>,
}
