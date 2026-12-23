//! A boss benchmark's party (`data/benchmarks/bosses/<name>.json`) as the
//! game would have it. The file holds what a save's story keeps of the
//! party (`saves::Story`): each member's career, scores, feats, powers,
//! points and what each one wears. It is read as a story, and the story is
//! restored in the boss's own module, planned as a load plans it
//! (`Story::restore`). Each member's sheet then comes out exactly as a
//! restored save makes it: grown from its classes, dressed in its items,
//! and with its hit points and Force points as they were.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use saves::story::{StoryCharacter, StoryItem, StoryPlace};
use serde::Deserialize;
use sim::combat::{Fighter, Sheet};
use sim::{Kind, SimWorld};

use kjk_game::lifecycle::{Installer, ItemSearch};

/// Where the benchmark files are, from the checkout's root.
pub(super) const FOLDER: &str = "data/benchmarks/bosses";

/// The four benchmarks, in the order the games reach them.
pub(super) const NAMES: [&str; 4] = ["malak", "nihilus", "sion", "traya"];

/// Where the save a benchmark was taken from came from.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct Source {
    pub save_name: String,
    pub module: String,
    pub saved: u64,
    pub kjk_version: String,
    pub kjk_build: String,
    pub formats: BTreeMap<String, u32>,
    pub save_blake3: String,
}

/// One party member: what a story keeps of it, and what it wears and
/// carries.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct Member {
    #[serde(flatten)]
    pub character: StoryCharacter,
    pub equipment: Vec<StoryItem>,
    pub carried: Vec<StoryItem>,
    /// The label the story keeps its items under (`player0`, `npc9`).
    pub owner: String,
}

impl Member {
    /// Whether the member is in the fight: the leader, or a companion in
    /// the party when the save was made.
    pub fn fights(&self) -> bool {
        self.character.leader || self.character.member
    }

    /// The member's name: a player's own, else its template.
    pub fn label(&self) -> &str {
        if self.character.name.is_empty() {
            &self.character.template
        } else {
            &self.character.name
        }
    }
}

/// A benchmark file.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct Benchmark {
    pub benchmark: String,
    pub boss: String,
    pub game: String,
    pub source: Source,
    pub place: StoryPlace,
    pub leader: String,
    pub party_ai: i32,
    pub party: Vec<Member>,
    pub shared_inventory: Vec<StoryItem>,
    pub gold: i32,
    pub components: i32,
    pub chemicals: i32,
}

/// The path of benchmark `name`.
pub(super) fn path(name: &str) -> PathBuf {
    Path::new(FOLDER).join(format!("{name}.json"))
}

/// Benchmark `name` read from its file.
pub(super) fn read(name: &str) -> Result<Benchmark, String> {
    let path = path(name);
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
}

impl Benchmark {
    /// The story the benchmark is a part of: its place, party, items and
    /// purse. It has no globals, journal or modules left, so a world
    /// restored from it holds the party and the module's own objects only.
    pub fn story(&self) -> saves::Story {
        let mut items: BTreeMap<String, Vec<StoryItem>> = BTreeMap::new();
        for member in &self.party {
            let worn = member.equipment.iter().chain(&member.carried).cloned();
            items.entry(member.owner.clone()).or_default().extend(worn);
        }
        items.insert("party".into(), self.shared_inventory.clone());
        saves::Story {
            schema: saves::STORY_SCHEMA,
            game: self.game.clone(),
            build: self.source.kjk_build.clone(),
            saved: self.source.saved,
            place: self.place.clone(),
            party: self.party.iter().map(|member| member.character.clone()).collect(),
            party_ai: self.party_ai,
            leader: self.leader.clone(),
            items,
            gold: self.gold,
            components: self.components,
            chemicals: self.chemicals,
            ..saves::Story::default()
        }
    }
}

/// A member's sheet and fighter as the restored world has them: the
/// member's creature's, or what the party table keeps of a companion who
/// is away. None when the restore made neither.
#[derive(Debug, Clone, Copy)]
pub(super) struct Restored {
    pub sheet: Sheet,
    pub fighter: Fighter,
}

/// The boss's module planned for one player, the level a load makes.
pub(super) fn boss_level(installer: &Installer, module: &str) -> Result<sim::Level, String> {
    Ok(installer.prepare_one(module, None)?.plan.level)
}

/// `benchmark`'s party restored in `level` (the boss's module), each
/// member's sheet and fighter in the party's order, and the lines the
/// restore could not bring back.
pub(super) fn restore(
    installer: &Installer,
    level: &sim::Level,
    benchmark: &Benchmark,
) -> Result<(Vec<Option<Restored>>, Vec<String>), String> {
    let search = ItemSearch::new(installer);
    let items = |template: &str| search.facts(template);
    let (mut world, lost) = benchmark.story().restore(level, 1, &items)?;
    let members = benchmark
        .party
        .iter()
        .map(|member| restored(&mut world, &member.character))
        .collect();
    Ok((members, lost))
}

/// `character`'s sheet and fighter in `world`.
fn restored(world: &mut SimWorld, character: &StoryCharacter) -> Option<Restored> {
    let snapshot = world.snapshot();
    let of_entity = |found: &sim::EntityState| {
        Some(Restored {
            sheet: found.sheet?,
            fighter: found.fighter?,
        })
    };
    if let Some(seat) = character.seat {
        let entity = snapshot.entities.iter().find(|e| e.kind == Kind::Avatar(sim::PcSlot(seat)))?;
        return of_entity(entity);
    }
    let npc = world.script_state().party.available.get(&character.npc?)?;
    if let Some(object) = npc.object
        && let Some(entity) = snapshot.entities.iter().find(|e| e.id.0 == object)
    {
        return of_entity(entity);
    }
    let kept = npc.kept?;
    let mut fighter = Fighter::of(&kept.sheet);
    (fighter.hp, fighter.fp) = (kept.hp, kept.fp);
    Some(Restored {
        sheet: kept.sheet,
        fighter,
    })
}
