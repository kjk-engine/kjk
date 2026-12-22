//! The build step of an import (`docs/vanilla-save-import-plan.md`): a
//! translated story turned into a normal kjk save, checked before anything
//! is written.
//!
//! The story's module is planned as kjk's install has it, and the story is
//! restored in it (`Story::restore`). The restored world is then checked in
//! four ways, and the import is refused when any check fails.
//!
//! 1. The world reads back as it was written, loads in its module and
//!    plays `TICKS` ticks. Its scripts make no error that a new game in the
//!    same module does not make too.
//! 2. The story written again from the restored world is the translated
//!    story. Each entry that differs must be one that the restore said it
//!    could not bring back. A placement the translation says nothing of is
//!    compared with a new game in the module, and a companion's own items
//!    and placement are read from the restored world, because the story
//!    written again leaves them out.
//! 3. The party, the credits, the number of items, the journal and a sample
//!    of the globals agree with the original save itself.
//! 4. The leader stands within `LEADER_SLACK_M` of where the translated
//!    story puts the party, or at the waypoint the restore moved the party
//!    to when that place has no ground in kjk.
//!
//! The save that is written is the restored world before those ticks, with
//! its `meta.json`, its story and the original save's picture. It always
//! gets a new number, so it never replaces a save.

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use fmt_odyssey::save::{Creature, VanillaSave};
use saves::story::{Difference, OriginKey, Story, StoryItem};
use session::portraits::Portraits;
use sim::module::{Global, ObjectKind};
use sim::{Level, Save, SimWorld, WorldConfig};
use ui::intent::CharacterDesc;

use crate::install::Install;
use crate::mods::Fingerprint;
use crate::report::Fact;
use crate::{Translation, box_of};

/// Ticks the restored world plays in check 1: as many as the save editor
/// plays an edited save before it writes it.
pub const TICKS: u64 = 60;

/// How far the leader may stand from the place the translated story gives
/// the party, in metres.
pub const LEADER_SLACK_M: f32 = saves::story::PLACE_SLACK_M;

/// How many globals of each kind check 3 compares with the original save.
const GLOBALS_SAMPLE: usize = 32;

/// The step of the build that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// The story could not be restored in its module at all.
    Restore,
    /// Check 1, the restored world loading and playing.
    Steps,
    /// Check 2, the story written again from the restored world.
    Story,
    /// Check 3, the restored world against the original save.
    Original,
    /// Check 4, where the leader stands.
    Place,
}

impl Check {
    /// What the check makes sure of, as the report says it.
    pub fn title(self) -> &'static str {
        match self {
            Check::Restore => "The game is rebuilt in its area",
            Check::Steps => "The rebuilt game loads and plays without new script errors",
            Check::Story => "The rebuilt game keeps everything that was brought over",
            Check::Original => {
                "The party, the credits, the items, the journal and the global variables match the original save"
            }
            Check::Place => "The party stands where the original save left it",
        }
    }
}

/// A check that failed, and why. Nothing is written after one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub check: Check,
    pub why: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The check \"{}\" failed, so nothing was written. {}",
            self.check.title(),
            self.why
        )
    }
}

fn failed(check: Check, why: impl Into<String>) -> Failure {
    Failure {
        check,
        why: why.into(),
    }
}

/// The save editor that imports: what `meta.json` names as the build and
/// the release that wrote the save.
#[derive(Debug, Clone, Default)]
pub struct Editor {
    pub build: Option<String>,
    pub version: String,
}

/// A save built and checked, ready to write.
#[derive(Debug, Clone)]
pub struct Built {
    /// The restored world, as `save.kjkv` keeps it.
    pub save: Save,
    /// The story of the restored world, as `story.json` keeps it.
    pub story: Story,
    pub meta: saves::Meta,
    /// The original save's picture as a PNG, when it has one.
    pub shot: Option<Vec<u8>>,
    /// What the restore said it could not bring back, one line each.
    pub lost: Vec<String>,
    /// What the checks found that the report should say: entries the
    /// restore could not bring back, and the waypoint the party was moved
    /// to.
    pub notes: Vec<String>,
}

/// The sentence before the build's notes. The restore and the checks write
/// these notes in kjk's own terms, for a bug report.
pub const NOTES_HEADING: &str = "kjk wrote down these details while it rebuilt your save. They use kjk's own terms and are meant for a bug report. You do not need to do anything about them.";

impl Built {
    /// The build's part of the report, as plain text.
    pub fn text(&self) -> String {
        let mut out = String::from("The import's checks all passed.\n");
        let mut notes = self.lost.iter().chain(&self.notes).peekable();
        if notes.peek().is_some() {
            out.push_str(&format!("\n{NOTES_HEADING}\n"));
        }
        for line in notes {
            out.push_str(&format!("- {line}\n"));
        }
        out
    }
}

/// The facts of an item template of `install`, a template of the shared
/// data or one of a module's own (`fmt_odyssey::own_template`): what the
/// restore looks an item up with.
pub fn item_facts(install: &Install, template: &str) -> Option<sim::inventory::ItemFacts> {
    match fmt_odyssey::module_of(template) {
        Some(module) => install.own_items(module).get(template).cloned(),
        None => install.items.get(template).cloned(),
    }
}

/// The level the translated `story` is restored in: its module planned as
/// `discovery`'s install has it, for the story's players.
pub fn plan(discovery: &vfs::Discovery, game: vfs::Game, story: &Story) -> Result<Level, Failure> {
    let seats = story.seats();
    edit::plan_module(discovery, game, &story.place.module, (seats, seats))
        .map_err(|why| failed(Check::Restore, why))
}

/// `world` as a save of `level`.
/// A new game in `level`: each placement as the module places it, before
/// any script has run.
fn new_game(level: &Level) -> Result<Save, Failure> {
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).map_err(|error| {
        failed(
            Check::Restore,
            format!("A new game in the area cannot be made: {error}"),
        )
    })?;
    Ok(saved(&mut world, level))
}

fn saved(world: &mut SimWorld, level: &Level) -> Save {
    Save {
        hz: sim::TICK_HZ,
        level: level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    }
}

/// The kjk save `translation` of `vanilla` makes in `level` (the story's
/// module, planned), checked, with `install`'s items and `portraits`. A
/// translation the translator refused is never built.
pub fn build(
    vanilla: &VanillaSave,
    translation: &Translation,
    install: &Install,
    level: &Level,
    portraits: Option<&Portraits>,
    editor: &Editor,
) -> Result<Built, Failure> {
    if let Some(refusal) = &translation.report.refusal {
        return Err(failed(Check::Restore, refusal.to_string()));
    }
    let story = &translation.story;
    let items = |template: &str| item_facts(install, template);
    let (mut world, lost) = edit_caught(|| story.restore(level, 1, &items))
        .map_err(|why| failed(Check::Restore, why))?;
    if !translation.tokens.is_empty() {
        let mut state = world.script_state().clone();
        for (number, text) in &translation.tokens {
            if let Ok(number) = i32::try_from(*number) {
                state.talk.tokens.insert(number, text.clone());
            }
        }
        world.set_script_state(state);
    }
    let mut save = saved(&mut world, level);
    save.snapshot.explored = Arc::new(translation.explored.clone());
    let again = Story::of(&save, level);
    let fresh = new_game(level)?;
    let placed = Story::of(&fresh, level);
    // What checks 2 and 3 compare: the story written again, with the items
    // of companions that it leaves out.
    let mut checked = again.clone();
    with_companion_items(&mut checked, story, &save);
    let mut notes = Vec::new();
    same_story(story, &checked, &save, &placed, &lost, &mut notes)?;
    same_as_original(vanilla, translation, install, &checked)?;
    in_place(story, &again, level, &mut notes)?;
    no_new_faults(&save, &fresh, level)?;
    let meta = meta(vanilla, translation, &save, &again, portraits, editor);
    Ok(Built {
        shot: vanilla.screen.as_ref().ok().and_then(png),
        save,
        story: again,
        meta,
        lost,
        notes,
    })
}

/// `run` with a panic in it told as an error.
fn edit_caught<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|panic| {
        Err(format!(
            "the restore panicked: {}",
            saves::corpus::panic_words(&*panic)
        ))
    })
}

// --- Check 2: the story again ---------------------------------------------

/// What a line of the restore must name to account for a difference: its
/// `word`, and one of `any` when that is not empty.
struct Subject {
    word: String,
    any: &'static [&'static str],
}

impl Subject {
    fn accounts(&self, line: &str) -> bool {
        names(line, &self.word) && (self.any.is_empty() || self.any.iter().any(|w| names(line, w)))
    }
}

/// What a line of the restore must name to account for `difference`. None
/// for a difference that no line of the restore speaks of.
fn subject(difference: &Difference, story: &Story) -> Option<Subject> {
    let mut entry = difference.entry.split('.');
    let first = entry.next().unwrap_or("").to_string();
    let (word, any): (String, &'static [&'static str]) = match difference.field {
        "party" | "items" => (first, &[]),
        // A line of a module names the module, and the placement it found
        // no match for, the object a script made, the item it could not
        // make, or the facts it lost with the module.
        "visited" => match entry.next()? {
            "spawned" => (first, &["made", "facts"]),
            "contents" | "stores" => (first, &["placement", "item", "facts"]),
            "destroyed" | "doors" | "locals" | "creatures" | "encounters" => {
                (first, &["placement", "facts"])
            }
            _ => return None,
        },
        "place" => (story.place.module.clone(), &[]),
        "leader" => (story.leader.clone(), &[]),
        "switched" => (format!("npc{}", story.switched?), &[]),
        // The restore names a puppet `pup<number>`.
        "puppets" => (format!("pup{PREFIX}"), &[]),
        _ => return None,
    };
    (!word.is_empty()).then_some(Subject { word, any })
}

/// Ends a word that any word starting with it matches (`names`).
const PREFIX: char = '*';

/// Whether `line` names `word` on its own, not inside a longer name, or,
/// for a word ending in `PREFIX`, names a word starting with it.
fn names(line: &str, word: &str) -> bool {
    let words = line.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '@'));
    match word.strip_suffix(PREFIX) {
        Some(start) => words.into_iter().any(|part| part.starts_with(start)),
        None => words
            .into_iter()
            .any(|part| part.eq_ignore_ascii_case(word)),
    }
}

/// Check 2: `again`, the story of the restored world `save`, differs from
/// the translated `story` only where a line of the restore (`lost`) says
/// so. An entry of the module the party is in that `story` says nothing
/// of, and that is as a new game (`placed`) has it, is the module's own and
/// no difference.
fn same_story(
    story: &Story,
    again: &Story,
    save: &Save,
    placed: &Story,
    lost: &[String],
    notes: &mut Vec<String>,
) -> Result<(), Failure> {
    let (mut story, mut again) = (story.clone(), again.clone());
    // The waypoint nearest the leader is worked out again from where the
    // restore put the leader. Check 4 checks that place.
    again.place.waypoint.clone_from(&story.place.waypoint);
    let module = story.place.module.to_ascii_lowercase();
    // A companion the module places itself is that placement's creature,
    // which `Story::of` keeps as the party's and not among the module's.
    let companions = companion_placements(save);
    if let Some(kept) = story.visited.get_mut(&module) {
        kept.creatures
            .retain(|creature| !companions.contains(&creature.key.index));
    }
    if let (Some(kept), Some(here), Some(new)) = (
        story.visited.get(&module),
        again.visited.get_mut(&module),
        placed.visited.get(&module),
    ) {
        as_placed(&mut here.doors, &kept.doors, &new.doors, |door| &door.0);
        as_placed(&mut here.locals, &kept.locals, &new.locals, |local| {
            &local.0
        });
        as_placed(&mut here.contents, &kept.contents, &new.contents, |held| {
            &held.0
        });
        as_placed(&mut here.stores, &kept.stores, &new.stores, |held| &held.0);
        as_placed(
            &mut here.creatures,
            &kept.creatures,
            &new.creatures,
            |creature| &creature.key,
        );
        as_placed(
            &mut here.encounters,
            &kept.encounters,
            &new.encounters,
            |encounter| &encounter.key,
        );
    }
    let (differences, _) = story.differences(&again);
    let mut unexplained = Vec::new();
    for difference in differences {
        let explained = subject(&difference, &story)
            .is_some_and(|subject| lost.iter().any(|line| subject.accounts(line)));
        if explained {
            notes.push(format!("The rebuilt game differs in {difference}."));
        } else {
            unexplained.push(difference.to_string());
        }
    }
    if unexplained.is_empty() {
        return Ok(());
    }
    let count = unexplained.len();
    unexplained.truncate(5);
    Err(failed(
        Check::Story,
        format!(
            "The rebuilt game differs from what was brought over in {count} places that the rebuild did not account for. The first are: {}.",
            unexplained.join("; ")
        ),
    ))
}

/// The items of each companion whom `story` lists items for and `again`
/// does not, as the restored world `save` holds them. `Story::of` leaves
/// out the items of a companion who is not in the party when they are her
/// template's own, such as the hide of a companion the player controls.
fn with_companion_items(again: &mut Story, story: &Story, save: &Save) {
    for label in story.items.keys() {
        let number = label.strip_prefix("npc").and_then(|n| n.parse::<u8>().ok());
        let object = number
            .and_then(|number| save.script.party.available.get(&number))
            .and_then(|npc| npc.object);
        let (Some(id), false) = (object, again.items.contains_key(label)) else {
            continue;
        };
        let held: Vec<StoryItem> = save
            .script
            .items
            .held_by(id)
            .map(|(_, item)| StoryItem::of(item))
            .collect();
        if !held.is_empty() {
            again.items.insert(label.clone(), held);
        }
    }
}

/// The numbers of the placements whose creature the restore made a
/// companion of (`Story::restore` makes a companion that the module places
/// itself of that placement).
fn companion_placements(save: &Save) -> BTreeSet<u32> {
    let ids: BTreeSet<u32> = save
        .script
        .party
        .available
        .values()
        .filter_map(|npc| npc.object)
        .collect();
    save.snapshot
        .entities
        .iter()
        .filter(|entity| ids.contains(&entity.id.0))
        .filter_map(|entity| match entity.kind {
            sim::Kind::Object(ObjectKind::Creature, number) => Some(number),
            _ => None,
        })
        .collect()
}

/// `again` without each entry whose placement `kept` does not name and
/// that a new game (`new`) has too: a placement the translation left as
/// the module places it, such as one a mod in kjk's install added.
fn as_placed<T: PartialEq>(
    again: &mut Vec<T>,
    kept: &[T],
    new: &[T],
    key: impl Fn(&T) -> &OriginKey,
) {
    again.retain(|entry| kept.iter().any(|other| key(other) == key(entry)) || !new.contains(entry));
}

// --- Check 3: the original save once more ---------------------------------

/// The body that holds companion `number`'s items in `vanilla`: the body in
/// the world for the companion in control, else its own file.
fn companion<'a>(
    vanilla: &'a VanillaSave,
    number: u8,
    controlled: Option<&'a Creature>,
) -> Option<&'a Creature> {
    let party = vanilla.party.as_ref().ok()?;
    if u8::try_from(party.controlled_npc).ok() == Some(number) {
        return controlled;
    }
    let game = vanilla.game.as_ref().ok()?;
    game.companions
        .iter()
        .find(|file| file.number == u32::from(number))
        .and_then(|file| file.creature.as_ref().ok())
}

/// The body of the character in control in the world, as the translator
/// finds it: an autosave's `pifo.ifo`, else the module's primary player.
fn in_world<'a>(vanilla: &'a VanillaSave, module: &str, autosave: bool) -> Option<&'a Creature> {
    if autosave {
        let pifo = vanilla.pifo.as_ref()?.as_ref().ok()?;
        return pifo.players.first().map(|first| &first.creature);
    }
    let game = vanilla.game.as_ref().ok()?;
    let saved = game.modules.iter().find(|saved| saved.name == module)?;
    saved
        .archive
        .as_ref()
        .ok()?
        .info
        .as_ref()
        .ok()?
        .primary_player()
}

/// Check 3: the restored world (`again`) agrees with `vanilla` itself in
/// its party, its credits, its number of items, its journal and a sample
/// of its globals.
fn same_as_original(
    vanilla: &VanillaSave,
    translation: &Translation,
    install: &Install,
    again: &Story,
) -> Result<(), Failure> {
    let report = &translation.report;
    let wrong = |why: String| Err(failed(Check::Original, why));
    let party = vanilla
        .party
        .as_ref()
        .map_err(|error| failed(Check::Original, error.to_string()))?;

    // The credits, as the translator caps them.
    let gold = party.gold.clamp(0, i64::from(i32::MAX));
    if i64::from(again.gold) != gold {
        return wrong(format!(
            "The original save has {} credits, and the rebuilt game has {}.",
            party.gold, again.gold
        ));
    }

    // The companions, less those the report says were left out.
    let left_out: BTreeSet<u8> = report
        .facts
        .iter()
        .filter_map(|fact| match fact {
            Fact::CompanionLeftOut { npc, .. } => Some(*npc),
            _ => None,
        })
        .collect();
    let available: BTreeSet<u8> = (0u8..)
        .zip(&party.available_npcs)
        .filter(|(number, availability)| availability.available && !left_out.contains(number))
        .map(|(number, _)| number)
        .collect();
    let members: BTreeSet<u8> = party
        .members
        .iter()
        .filter_map(|member| u8::try_from(member.id).ok())
        .filter(|number| available.contains(number))
        .collect();
    let companions = |member: bool| -> BTreeSet<u8> {
        again
            .party
            .iter()
            .filter(|character| !member || character.member)
            .filter_map(|character| character.npc)
            .collect()
    };
    if companions(false) != available || companions(true) != members {
        return wrong(format!(
            "The original save has the companions {available:?} with {members:?} in the party, and the rebuilt game has {:?} with {:?}.",
            companions(false),
            companions(true)
        ));
    }

    // The items: those the party and its characters hold, and the pazaak
    // cards the translator makes items of, less those the report says have
    // no template.
    let autosave = translation.header.autosave;
    let controlled = in_world(vanilla, &again.place.module, autosave);
    let count = |creature: &Creature| creature.equipped.len() + creature.items.len();
    let player = vanilla.player().map_or(0, count);
    let held: usize = available
        .iter()
        .filter_map(|&number| companion(vanilla, number, controlled))
        .map(count)
        .sum();
    let pool = vanilla
        .game
        .as_ref()
        .ok()
        .and_then(|game| game.inventory.as_ref().ok())
        .map_or(0, Vec::len);
    let cards = crate::party::pazaak_cards(party, install).len();
    let original = player + held + pool + cards;
    let unknown: usize = report
        .facts
        .iter()
        .map(|fact| match fact {
            Fact::UnknownItem { copies, .. } => *copies,
            _ => 0,
        })
        .sum();
    let rebuilt: usize = again.items.values().map(Vec::len).sum();
    if rebuilt > original || rebuilt + unknown < original {
        return wrong(format!(
            "The original save has {original} items, {unknown} of them without a template in kjk's install, and the rebuilt game has {rebuilt}."
        ));
    }

    // The journal, each quest at its entry.
    let quests = |entries: &mut dyn Iterator<Item = (String, i64)>| -> BTreeSet<(String, i64)> {
        entries
            .map(|(tag, state)| (tag.to_ascii_lowercase(), state))
            .collect()
    };
    let saved = quests(
        &mut party
            .journal
            .iter()
            .map(|entry| (entry.plot_id.clone(), entry.state)),
    );
    let rebuilt = quests(
        &mut again
            .journal
            .iter()
            .map(|(tag, state)| (tag.clone(), i64::from(*state))),
    );
    if saved != rebuilt {
        let missing: Vec<_> = saved.difference(&rebuilt).collect();
        let added: Vec<_> = rebuilt.difference(&saved).collect();
        return wrong(format!(
            "The journal differs. The rebuilt game lacks {missing:?} and has {added:?} besides."
        ));
    }

    // A sample of the globals the install declares, spread over the list.
    let globals = vanilla
        .globals
        .as_ref()
        .map_err(|error| failed(Check::Original, error.to_string()))?;
    let declared = |name: &str, kind: Global| {
        let key = name.to_ascii_lowercase();
        (install.globals.get(&key) == Some(&kind)).then_some(key)
    };
    let sample = |count: usize| (count / GLOBALS_SAMPLE).max(1);
    let booleans = globals
        .booleans
        .iter()
        .step_by(sample(globals.booleans.len()));
    for (name, value) in booleans {
        let Some(key) = declared(name, Global::Boolean) else {
            continue;
        };
        if again.globals.booleans.get(&key).copied().unwrap_or(false) != *value {
            return wrong(format!(
                "The global {name} is {value} in the original save, and not in the rebuilt game."
            ));
        }
    }
    let numbers = globals
        .numbers
        .iter()
        .step_by(sample(globals.numbers.len()));
    for (name, value) in numbers {
        let Some(key) = declared(name, Global::Number) else {
            continue;
        };
        let rebuilt = again.globals.numbers.get(&key).copied().unwrap_or(0);
        if rebuilt != i32::from(*value) {
            return wrong(format!(
                "The global {name} is {value} in the original save, and {rebuilt} in the rebuilt game."
            ));
        }
    }
    Ok(())
}

// --- Check 4: where the leader stands -------------------------------------

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Check 4: the leader of the restored world (`again`) stands near the
/// place the translated `story` gives the party, or at the waypoint the
/// restore moved the party to.
fn in_place(
    story: &Story,
    again: &Story,
    level: &Level,
    notes: &mut Vec<String>,
) -> Result<(), Failure> {
    let off = apart(story.place.position, again.place.position);
    if off <= LEADER_SLACK_M {
        return Ok(());
    }
    let waypoint = level.placed().iter().find(|placed| {
        placed.kind == ObjectKind::Waypoint
            && placed.tag.eq_ignore_ascii_case(&story.place.waypoint)
    });
    if let Some(waypoint) = waypoint
        && apart(box_of(waypoint.position), again.place.position) <= LEADER_SLACK_M
    {
        notes.push(format!(
            "kjk has no floor where your party stood, so your party stands {off:.1} metres away instead, at the nearest spot that the area marks ({}).",
            waypoint.tag
        ));
        return Ok(());
    }
    Err(failed(
        Check::Place,
        format!(
            "The leader stands {off:.1} metres from where the original save left the party, and more than {LEADER_SLACK_M} metres from the waypoint {} nearest to it.",
            story.place.waypoint
        ),
    ))
}

// --- Check 1: the restored world plays -------------------------------------

/// The script errors of `save`, loaded in `level` and played `TICKS` ticks,
/// with the runs stopped at the instruction limit.
fn faults(save: &Save, level: &Level) -> Result<Vec<String>, String> {
    let world = edit::step_in(save, level, TICKS)?;
    let report = world.script_report();
    Ok(report
        .faults
        .iter()
        .chain(&report.runaways)
        .cloned()
        .collect())
}

/// Check 1: `save` reads back, loads in `level` and plays, and its scripts
/// make no error that a new game in the module (`new_game`) does not make
/// too.
fn no_new_faults(save: &Save, new_game: &Save, level: &Level) -> Result<(), Failure> {
    let made = faults(save, level).map_err(|why| failed(Check::Steps, why))?;
    if made.is_empty() {
        return Ok(());
    }
    let fresh = faults(new_game, level).map_err(|why| {
        failed(
            Check::Steps,
            format!("A new game in the area does not play either: {why}"),
        )
    })?;
    let new: BTreeSet<&String> = made.iter().filter(|fault| !fresh.contains(fault)).collect();
    if new.is_empty() {
        return Ok(());
    }
    let shown: Vec<&str> = new.iter().take(5).map(|fault| fault.as_str()).collect();
    Err(failed(
        Check::Steps,
        format!(
            "Its scripts made {} errors that a new game in the area does not make. The first are: {}.",
            new.len(),
            shown.join("; ")
        ),
    ))
}

// --- What is written --------------------------------------------------------

/// The picture `screen` as a PNG.
fn png(screen: &fmt_odyssey::save::Screenshot) -> Option<Vec<u8>> {
    let (width, height) = (
        u32::try_from(screen.width).ok()?,
        u32::try_from(screen.height).ok()?,
    );
    let image = image::RgbaImage::from_raw(width, height, screen.rgba.clone())?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

/// A number for the character the player made, the same in every import of
/// that character's game: what the save screens group its saves by
/// (`CharacterDesc::id`). The original games keep none, so it is made from
/// what never changes in play: the game, the name, the sex, the first class
/// and the portrait.
fn character_id(game: &str, made: &CharacterDesc) -> u64 {
    let text = format!(
        "{game}\n{}\n{}\n{}\n{}",
        made.name, made.female, made.class, made.portrait
    );
    let hash = blake3::hash(text.as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&hash.as_bytes()[..8]);
    u64::from_le_bytes(bytes)
}

/// The known mods of one side's fingerprint, as a kjk save records them.
pub fn recorded(fingerprint: &Fingerprint) -> Vec<saves::ImportedMod> {
    fingerprint
        .mods
        .iter()
        .map(|found| saves::ImportedMod {
            name: found.by.short().to_string(),
            version: found.version.words().unwrap_or(String::new()),
            evidence: found.evidence(),
        })
        .collect()
}

/// `meta.json` of the save built from `vanilla`.
fn meta(
    vanilla: &VanillaSave,
    translation: &Translation,
    save: &Save,
    again: &Story,
    portraits: Option<&Portraits>,
    editor: &Editor,
) -> saves::Meta {
    let header = &translation.header;
    let character = again
        .party
        .iter()
        .find(|character| character.seat == Some(0))
        .map(|player| {
            let portrait = portraits
                .and_then(|portraits| portraits.at(player.portrait))
                .map(|portrait| portrait.texture.clone())
                .or_else(|| header.portraits.first().cloned())
                .unwrap_or(String::new());
            let mut made = CharacterDesc {
                class: player.classes.first().map_or(0, |(class, _)| *class),
                female: player.gender == 1,
                portrait,
                abilities: player.abilities,
                skills: player.skills,
                name: player.name.clone(),
                feats: player.feats.clone(),
                id: None,
            };
            made.id = Some(character_id(&again.game, &made));
            made
        });
    let info = vanilla.info.as_ref().ok();
    saves::Meta {
        name: header.name.clone(),
        module: header.module.clone(),
        area: header.area.clone(),
        saved: saves::now(),
        seats: save.snapshot.seats(),
        character,
        build: editor.build.clone(),
        version: Some(editor.version.clone()),
        game: Some(again.game.clone()),
        formats: Some(saves::Formats {
            save: sim::SAVE_FORMAT,
            snapshot: sim::SNAPSHOT_FORMAT,
            story: saves::STORY_SCHEMA,
        }),
        cheats: header.cheats,
        party: header.portraits.clone(),
        played: Some(header.played),
        imported: Some(saves::Imported {
            game: again.game.clone(),
            save: info.map_or_else(String::new, |info| info.save_name.clone()),
            folder: vanilla.folder.clone(),
            save_mods: recorded(&translation.mods.save),
            install_mods: recorded(&translation.mods.install),
            date: saves::now(),
            editor: editor.version.clone(),
            report: String::new(),
        }),
        ..saves::Meta::default()
    }
}

/// `built` written into the saves folder `root` as a new save, with
/// `report` (the import's report as text) written into the folder `logs`
/// when there is one and named in `meta.json`; the new save's id. Nothing
/// is written over a save that is there.
pub fn write(
    built: &Built,
    root: &Path,
    logs: Option<&Path>,
    report: &str,
) -> Result<String, String> {
    let mut meta = built.meta.clone();
    if let Some(logs) = logs
        && let Some(imported) = meta.imported.as_mut()
    {
        // A report that cannot be written leaves the record without one.
        imported.report = write_log(logs, report).unwrap_or(String::new());
    }
    saves::write_new(
        root,
        &built.save.encode(),
        &meta,
        Some(&built.story),
        built.shot.as_deref(),
    )
}

/// `report` written into `logs` as a file of its own; the file's name.
fn write_log(logs: &Path, report: &str) -> Option<String> {
    std::fs::create_dir_all(logs).ok()?;
    let now = saves::now();
    let (days, seconds) = (now / 86_400, now % 86_400);
    let (year, month, day) = saves::civil_from_days(days as i64);
    let base = format!(
        "import-{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    (0..100).find_map(|n| {
        let name = if n == 0 {
            format!("{base}.txt")
        } else {
            format!("{base}-{n}.txt")
        };
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(logs.join(&name))
            .ok()?;
        std::io::Write::write_all(&mut file, report.as_bytes()).ok()?;
        Some(name)
    })
}
