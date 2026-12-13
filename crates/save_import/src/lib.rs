//! A save of the original KOTOR or KOTOR 2 turned into a kjk story
//! (`saves::Story`), with a report of what could not come over
//! (`docs/vanilla-save-import-plan.md`).
//!
//! The import has three steps. The reader (`fmt_odyssey::save`) reads the
//! save's files. This crate translates what it read into a story and a
//! report, with kjk's install of the game (`Install`). The build step
//! (`build`) makes a checked kjk save from the story. Each part of the save is translated on its
//! own, and a broken part becomes a line of the report. Only a broken part
//! the game cannot go on without refuses the import.

pub mod build;
mod characters;
mod flags;
mod globals;
pub mod install;
mod items;
pub mod maps;
pub mod mods;
pub mod modules;
pub mod names;
mod party;
pub mod report;
pub mod templates;

use std::collections::{BTreeMap, BTreeSet};

use fmt_odyssey::save::{Creature, ModuleArchive, VanillaSave};
use saves::story::{STORY_SCHEMA, Story, StoryHints, StoryPlace};
use sim::fog::Explored;
use sim::module::ObjectKind;
use vfs::Game;

pub use install::{
    CreatureTemplate, Install, Library, ModuleFacts, ObjectTemplate, Placed, TableRows,
};
pub use names::Names;
pub use party::PAZAAK_CARDS;
pub use report::{Fact, Group, Line, Refusal, Report};

/// What is added to the name of a save imported from KOTOR, to show it was
/// imported.
pub const IMPORTED: &str = " (from KOTOR)";

/// What is added to the name of a save imported from KOTOR 2.
pub const IMPORTED_TSL: &str = " (from KOTOR 2)";

/// What is added to the name of a save imported from `game`.
pub fn imported(game: Game) -> &'static str {
    match game {
        Game::Kotor2 => IMPORTED_TSL,
        Game::Kotor1 | Game::JediAcademy => IMPORTED,
    }
}

/// What a kjk save's `meta.json` takes from the vanilla save.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Header {
    /// The save's name with `imported`'s words for its game added, the
    /// area's name and the module the party is in.
    pub name: String,
    pub area: String,
    pub module: String,
    /// The time played, in seconds.
    pub played: u64,
    /// Whether cheats were used: `CHEATUSED` 1, or `PT_CHEAT_USED` set.
    /// TSL after Aspyr's update writes `CHEATUSED` 2 without cheats, so 2
    /// does not count. Both raw values are kept.
    pub cheats: bool,
    pub cheat_used: i64,
    pub party_cheat_used: bool,
    /// The party's portraits, `PORTRAIT0` to `PORTRAIT2`.
    pub portraits: Vec<String>,
    /// `PT_XP_POOL`, kept for the record only.
    pub xp_pool: i64,
    pub timestamp: Option<i64>,
    pub autosave: bool,
}

/// A translated save.
#[derive(Debug, Clone, Default)]
pub struct Translation {
    pub story: Story,
    pub header: Header,
    /// The explored part of each module's map, in kjk's grid, sorted by
    /// module (`sim::Snapshot::explored`).
    pub explored: Vec<Explored>,
    /// The custom dialogue tokens of the module the party is in
    /// (`Mod_Tokens`): each token's number and its text.
    pub tokens: Vec<(u32, String)>,
    /// The known mods the save's game had and the known mods kjk's install
    /// has, which a kjk save keeps in its record of the import.
    pub mods: mods::Compared,
    pub report: Report,
}

/// Whether module `name` is named as TSL names its modules: three digits
/// and then letters, such as `101per`.
fn tsl_module(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 3 && bytes[..3].iter().all(u8::is_ascii_digit)
}

/// The game `save` is of, from every sign its parts give. The signs must
/// agree.
pub fn game_of(save: &VanillaSave) -> Result<Game, Refusal> {
    let mut signs: Vec<bool> = Vec::new();
    if let Ok(party) = &save.party {
        signs.push(party.influence.is_some() || party.chemicals.is_some());
    }
    if let Ok(info) = &save.info {
        if info.pc_name.is_some() || info.timestamp.is_some() || !info.story_hints.is_empty() {
            signs.push(true);
        } else if info.story_hint.is_some() {
            signs.push(false);
        }
        if !info.last_module.is_empty() {
            signs.push(tsl_module(&info.last_module));
        }
    }
    if let Ok(game) = &save.game {
        signs.extend(game.modules.iter().map(|module| tsl_module(&module.name)));
    }
    match (signs.iter().all(|&tsl| tsl), signs.iter().all(|&tsl| !tsl)) {
        _ if signs.is_empty() => Err(Refusal::GameUnclear),
        (true, _) => Ok(Game::Kotor2),
        (_, true) => Ok(Game::Kotor1),
        _ => Err(Refusal::GameUnclear),
    }
}

/// The module the party is in when the save's information file does not
/// read: the one module whose `Module.ifo` has a player, or among several,
/// the one whose player has the most XP. None when that is not one.
fn module_by_player(save: &VanillaSave) -> Option<String> {
    let game = save.game.as_ref().ok()?;
    let mut found: Vec<(i64, &str)> = game
        .modules
        .iter()
        .filter_map(|module| {
            let info = module.archive.as_ref().ok()?.info.as_ref().ok()?;
            let player = info.primary_player()?;
            Some((
                player.raw.int("Experience").unwrap_or(0),
                module.name.as_str(),
            ))
        })
        .collect();
    found.sort();
    match found.as_slice() {
        [] => None,
        [.., (less, _), (most, _)] if less == most => None,
        [.., (_, name)] => Some(name.to_string()),
    }
}

/// The translation of `save` into a story of `install`'s game. It never
/// fails: a save that cannot be imported has a report with the refusal.
pub fn translate(save: &VanillaSave, install: &Install) -> Translation {
    let mut out = Translation::default();
    out.report.save = save
        .info
        .as_ref()
        .ok()
        .map(|info| info.save_name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| save.folder.clone());
    if let Err(refusal) = translate_into(save, install, &mut out) {
        out.report.refusal = Some(refusal);
        out.story = Story::default();
        out.explored.clear();
    }
    name_areas(save, install, &mut out.report);
    out
}

/// The modules whose areas the facts of `report` speak of.
fn mentioned(report: &Report) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for fact in &report.facts {
        let (one, more): (Option<&String>, &[String]) = match fact {
            Fact::CompanionModuleTemplate { module, .. }
            | Fact::PartlyReset { module, .. }
            | Fact::Arrival { module, .. }
            | Fact::ModuleLeftOut { module, .. }
            | Fact::MapWidth { module, .. } => (Some(module), &[]),
            Fact::Events {
                module, modules, ..
            } => (Some(module), modules),
            Fact::FloorItems { modules, .. }
            | Fact::Unmade { modules, .. }
            | Fact::MissingModules { modules, .. }
            | Fact::ModPlacements { modules, .. } => (None, modules),
            _ => (None, &[]),
        };
        out.extend(
            one.into_iter()
                .chain(more)
                .map(|module| module.to_ascii_lowercase()),
        );
    }
    out
}

/// The name of each area the facts of `report` speak of: as kjk's install
/// names it, else as the save names it. The save names the area the party
/// is in, and each module it keeps may name its own.
fn name_areas(save: &VanillaSave, install: &Install, report: &mut Report) {
    let info = save.info.as_ref().ok();
    let saved = |module: &str| {
        let here = info
            .filter(|info| info.last_module.eq_ignore_ascii_case(module))
            .and_then(|info| names::area_name(Some(info.area_name.clone()), module));
        here.or_else(|| {
            let game = save.game.as_ref().ok()?;
            let kept = game
                .modules
                .iter()
                .find(|kept| kept.name.eq_ignore_ascii_case(module))?;
            let ifo = kept.archive.as_ref().ok()?.info.as_ref().ok()?;
            names::area_name(install.text(ifo.raw.root.locstring("Mod_Name")), module)
        })
    };
    for module in mentioned(report) {
        if let Some(name) = install.area_name(&module).or_else(|| saved(&module)) {
            report.names.areas.insert(module, name);
        }
    }
}

/// Why a part of the save the game cannot go on without did not read.
/// `part` begins a sentence and names its file.
fn broken(part: &str, why: impl ToString) -> Refusal {
    Refusal::Broken {
        part: part.to_string(),
        why: why.to_string(),
    }
}

/// The saved record of module `module` in `SAVEGAME.sav`, as a refusal
/// names it.
fn saved_area(module: &str) -> String {
    format!("The save's record of the area your party is in ({module}.sav in SAVEGAME.sav)")
}

fn translate_into(
    save: &VanillaSave,
    install: &Install,
    out: &mut Translation,
) -> Result<(), Refusal> {
    let game = game_of(save)?;
    out.report.game = Some(game.key());
    if game != install.game {
        return Err(Refusal::WrongGame {
            save: game.key(),
            install: install.key(),
        });
    }
    // The mods are compared before anything can refuse the save, so that a
    // refusal can name a mod.
    out.mods = mods::Compared {
        save: mods::Fingerprint::of_save(save, game),
        install: install.fingerprint(),
    };
    let compared = &out.mods;
    let report = &mut out.report;
    let saved_globals = save.globals.as_ref().map_err(|error| {
        broken(
            "The save's record of the story's progress (GLOBALVARS.res)",
            error,
        )
    })?;
    let party = save
        .party
        .as_ref()
        .map_err(|error| broken("The save's record of your party (PARTYTABLE.res)", error))?;
    let archive = save.game.as_ref().map_err(|error| {
        broken(
            "The save's record of the game's world (SAVEGAME.sav)",
            error,
        )
    })?;
    let info = save.info.as_ref().ok();
    if let Err(error) = &save.info {
        report.push(Fact::NoSaveInfo {
            why: error.to_string(),
        });
    }
    let autosave = info.is_some_and(|info| info.autosave);
    let current = match info {
        Some(info) if !info.last_module.is_empty() => info.last_module.clone(),
        _ => module_by_player(save).ok_or(Refusal::NoModule)?,
    };
    // The module the party is in must be in the install, and in a save
    // other than an autosave, its saved state must read.
    let current_facts = install.module(&current);
    let current_facts = match current_facts.as_ref() {
        Ok(facts) => facts,
        Err(why) if install.modules().contains(&current) => {
            return Err(Refusal::UnreadModule {
                area: install.area_name(&current),
                module: current,
                why: why.clone(),
            });
        }
        Err(_) => {
            let by = mods::of_module(game, &current);
            return Err(Refusal::MissingModule {
                needs: by
                    .and_then(mods::Known::needs)
                    .filter(|needed| !compared.install.has(*needed)),
                by,
                area: info
                    .and_then(|info| names::area_name(Some(info.area_name.clone()), &current)),
                module: current,
            });
        }
    };
    let saved_current = archive.modules.iter().find(|module| module.name == current);
    let current_archive: Option<&ModuleArchive> = match saved_current.map(|module| &module.archive)
    {
        Some(Ok(archive)) => Some(archive),
        Some(Err(error)) if !autosave => {
            return Err(broken(&saved_area(&current), error));
        }
        _ if !autosave => {
            return Err(broken(&saved_area(&current), "it is missing"));
        }
        _ => None,
    };
    if !autosave && let Some(Err(error)) = current_archive.map(|archive| &archive.git) {
        return Err(broken(&saved_area(&current), error));
    }
    // The player character, and the companion in control's live body.
    let player = match info {
        Some(_) => save.player(),
        None if party.controlled_npc >= 0 => archive.pc.as_ref().and_then(|pc| pc.as_ref().ok()),
        None => current_archive
            .and_then(|archive| archive.info.as_ref().ok())
            .and_then(|info| info.primary_player()),
    }
    .ok_or(Refusal::NoPlayer)?;
    let in_world: Option<&Creature> = if autosave {
        save.pifo
            .as_ref()
            .and_then(|pifo| pifo.as_ref().ok())
            .and_then(|pifo| pifo.players.first())
            .map(|first| &first.creature)
    } else {
        current_archive
            .and_then(|archive| archive.info.as_ref().ok())
            .and_then(|info| info.primary_player())
    };
    let controlled = (party.controlled_npc >= 0).then_some(in_world).flatten();
    let visited: Vec<String> = archive
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();

    let story = &mut out.story;
    story.schema = STORY_SCHEMA;
    story.game = game.key().to_string();
    let taken = globals::globals(saved_globals, install, report);
    story.globals = taken.globals;
    mods::compare(game, compared, taken.undeclared, taken.lacking, report);
    let mut index = templates::ItemIndex::new(install, visited.clone());
    let mut items = items::Items {
        index: &mut index,
        install,
        count: 0,
    };
    let party_facts = characters::party(
        party, archive, player, controlled, install, &mut items, &visited, report,
    );
    story.party = party_facts.characters;
    story.items = party_facts.items;
    story.leader = party_facts.leader;
    story.switched = party_facts.switched;
    story.switched_xp = party_facts.switched_xp;
    story.puppets = party_facts.puppets;
    let mut pool = match &archive.inventory {
        Ok(inventory) => items.held(&[], inventory, report),
        Err(error) => {
            report.push(Fact::NoInventory {
                why: error.to_string(),
            });
            Vec::new()
        }
    };
    let cards = party::pazaak_cards(party, install);
    items.count += cards.len();
    pool.extend(cards);
    if !pool.is_empty() {
        story.items.insert("party".to_string(), pool);
    }
    report.push(Fact::Items { count: items.count });
    party::party_table(party, install, story, report);
    story.hints = hints(save);
    reputation(archive, install, story, report);

    // The modules visited, the one the party is in among them.
    let mut explored: BTreeMap<String, Explored> = BTreeMap::new();
    let mut totals = modules::Totals::default();
    let installed = install.modules();
    let mut combat = party_facts.combat;
    for module in &archive.modules {
        let name = module.name.as_str();
        let here = name == current;
        let facts = install.module(name);
        let (saved, facts) = match (&module.archive, facts.as_ref()) {
            (Ok(saved), Ok(facts)) => (saved, facts),
            (Err(error), _) => {
                report.push(Fact::ModuleLeftOut {
                    module: name.to_string(),
                    why: format!("the save's record of the area does not read ({error})"),
                });
                continue;
            }
            (_, Err(_)) if !installed.iter().any(|module| module == name) => {
                totals.missing(name, mods::of_module(game, name));
                continue;
            }
            (_, Err(why)) => {
                report.push(Fact::ModuleLeftOut {
                    module: name.to_string(),
                    why: format!("kjk's install has the area, but its files do not read ({why})"),
                });
                continue;
            }
        };
        let git = match &saved.git {
            Ok(git) => git,
            Err(error) => {
                report.push(Fact::ModuleLeftOut {
                    module: name.to_string(),
                    why: format!(
                        "the save's record of the objects in the area does not read ({error})"
                    ),
                });
                continue;
            }
        };
        // The known mod that changed the module in kjk's install, if one
        // did, and whether the save's game had it.
        let by = facts
            .layer
            .as_deref()
            .and_then(|layer| mods::of_layer(&compared.install, game, name, layer));
        let visit = modules::Visit {
            name,
            archive: saved,
            git,
            facts,
            here: here.then_some(party_facts.tags.as_slice()),
            companions: &party_facts.companions,
            save_has_mod: by.is_some_and(|by| compared.save.has(by)),
        };
        let matched = modules::module(&visit, &mut items, report);
        modules::report_module(name, &matched, report);
        combat |= here && matched.combat;
        totals.add(name, &matched, by);
        // The area's properties: the `.git`'s values win over the `.are`'s.
        let properties = git.properties.as_ref();
        if properties.map_or(facts.unescapable, |properties| properties.unescapable) {
            story.unescapable.push(name.to_string());
        }
        if let Some(transit) = properties.and_then(|properties| properties.disable_transit)
            && transit != facts.disable_transit
        {
            story.transit.insert(name.to_string(), transit);
        }
        let events = saved.info.as_ref().map_or(0, |info| info.events.len());
        totals.events(name, events, here);
        totals.floor(name, git.items.len());
        if let Some(Ok(map)) = &git.map
            && let Some(grid) = maps::explored(name, map, facts, report)
        {
            explored.insert(name.to_string(), grid);
        }
        if here {
            out.tokens = tokens(saved);
        }
        story.visited.insert(name.to_string(), matched.module);
    }
    report.push(Fact::Modules {
        visited: story.visited.len(),
        maps: explored.len(),
    });
    out.explored = explored.into_values().collect();
    totals.report(report);
    if party_facts.effects > 0 {
        report.push(Fact::Effects {
            count: party_facts.effects,
        });
    }
    if combat {
        report.push(Fact::Combat);
    }
    report.push(Fact::Calendar);
    // An autosave has no picture of its own.
    if save.screen.is_err() && !autosave {
        report.push(Fact::NoScreenshot);
    }

    // Where the party stands.
    story.place = place(
        &current,
        current_facts,
        in_world.unwrap_or(player),
        info,
        report,
    );
    out.header = header(save, party, &current, out.story.place.module.as_str());
    out.header.name.push_str(imported(game));
    Ok(())
}

/// The hints the save's information file names next.
fn hints(save: &VanillaSave) -> StoryHints {
    let Ok(info) = &save.info else {
        return StoryHints::default();
    };
    let byte = |value: i64| u8::try_from(value).unwrap_or(0);
    StoryHints {
        gameplay: byte(info.gameplay_hint),
        story: match info.story_hint {
            Some(hint) => vec![byte(hint)],
            None => info.story_hints.iter().map(|&hint| byte(hint)).collect(),
        },
    }
}

/// The custom dialogue tokens of a module's `Module.ifo`.
fn tokens(archive: &ModuleArchive) -> Vec<(u32, String)> {
    let Ok(info) = &archive.info else {
        return Vec::new();
    };
    info.raw
        .root
        .list("Mod_Tokens")
        .iter()
        .filter_map(|token| {
            Some((
                token.uint("Mod_TokensNumber")?,
                fmt_odyssey::code_page(token.bytes("Mod_TokensValue").unwrap_or(&[])),
            ))
        })
        .collect()
}

/// How the factions stand, as changes against the install's table. Each
/// saved pair says how its first faction regards its second.
fn reputation(
    archive: &fmt_odyssey::save::SaveGame,
    install: &Install,
    story: &mut Story,
    report: &mut Report,
) {
    let saved = match &archive.reputation {
        Ok(saved) => saved,
        Err(error) => {
            report.push(Fact::NoReputation {
                why: error.to_string(),
            });
            return;
        }
    };
    let table = &install.factions;
    let player = sim::combat::sheet::factions::PLAYER;
    let mut unknown = std::collections::BTreeSet::new();
    let mut changes: BTreeMap<(u8, u8), i16> = BTreeMap::new();
    // The player's two ways are one cell. The player's own view is taken
    // first, so that how a faction regards the player replaces it.
    let mut standings: Vec<_> = saved.standings.iter().collect();
    standings.sort_by_key(|standing| standing.from != u32::from(player));
    for standing in standings {
        let listed = |faction: u32| {
            u8::try_from(faction)
                .ok()
                .filter(|&faction| usize::from(faction) < table.rows.len())
        };
        let (Some(from), Some(to)) = (listed(standing.from), listed(standing.to)) else {
            for faction in [standing.from, standing.to] {
                if listed(faction).is_none() {
                    unknown.insert(faction);
                }
            }
            continue;
        };
        let highest = i64::from(rules::world::factions::HIGHEST);
        let value = standing.value.clamp(0, highest) as i16;
        let change = value - i16::from(table.of(from, to));
        let cell = sim::module::cell(from, to);
        if change == 0 {
            changes.remove(&cell);
        } else {
            changes.insert(cell, change);
        }
    }
    story.standings = changes.into_iter().map(|((a, b), by)| (a, b, by)).collect();
    for faction in unknown {
        report.push(Fact::UnknownFaction { faction });
    }
}

/// Where the party stands in module `module`: where the character in the
/// world stands, or for an autosave, at the start waypoint or the
/// module's entry point.
fn place(
    module: &str,
    facts: &ModuleFacts,
    in_world: &Creature,
    info: Option<&fmt_odyssey::save::SaveInfo>,
    report: &mut Report,
) -> StoryPlace {
    let waypoints = || {
        facts
            .placements
            .iter()
            .filter(|placed| placed.kind == ObjectKind::Waypoint)
    };
    let nearest = |at: [f32; 3]| {
        waypoints()
            .min_by(|a, b| {
                let apart = |placed: &&Placed| {
                    (placed.position[0] - at[0]).hypot(placed.position[1] - at[1])
                };
                apart(a).total_cmp(&apart(b))
            })
            .map_or_else(String::new, |placed| placed.tag.clone())
    };
    let autosave = info.filter(|info| info.autosave);
    let Some(info) = autosave else {
        return StoryPlace {
            module: module.to_string(),
            position: box_of(in_world.position),
            facing: modules::facing(in_world),
            waypoint: nearest(in_world.position),
            at_waypoint: false,
        };
    };
    let params = info.autosave_params.as_ref();
    let movies = params.map_or(0, |params| params.movies.len());
    if movies > 0 {
        report.push(Fact::Movies { count: movies });
    }
    let start = params
        .and_then(|params| params.start_waypoint.as_deref())
        .filter(|tag| *tag != "*")
        .and_then(|tag| waypoints().find(|placed| placed.tag.eq_ignore_ascii_case(tag)));
    report.push(Fact::Arrival {
        module: module.to_string(),
        waypoint: start.map(|placed| placed.tag.clone()),
    });
    match start {
        Some(waypoint) => StoryPlace {
            module: module.to_string(),
            position: box_of(waypoint.position),
            facing: waypoint.yaw,
            waypoint: waypoint.tag.clone(),
            at_waypoint: true,
        },
        None => StoryPlace {
            module: module.to_string(),
            position: box_of(facts.entry.0),
            facing: facts.entry.1,
            waypoint: nearest(facts.entry.0),
            at_waypoint: false,
        },
    }
}

/// The origin of the collision box (metres) of a character that stands at
/// `feet`, as a story keeps the leader's place: `sim::install` puts the
/// origin this far above the feet.
pub fn box_of(feet: [f32; 3]) -> [f32; 3] {
    let above = (0.125 - sim::motion::SOLE_Z) * sim::motion::UNIT;
    [feet[0], feet[1], feet[2] + above]
}

/// The header of `meta.json`, with the save's own name, which the caller
/// marks as imported.
fn header(
    save: &VanillaSave,
    party: &fmt_odyssey::save::PartyTable,
    current: &str,
    module: &str,
) -> Header {
    let info = save.info.as_ref().ok();
    let name = info
        .map(|info| info.save_name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| save.folder.clone());
    let cheat_used = info.map_or(0, |info| info.cheat_used);
    Header {
        name,
        area: info.map_or_else(|| current.to_string(), |info| info.area_name.clone()),
        module: module.to_string(),
        played: info
            .map(|info| info.time_played)
            .or(party.played_seconds)
            .and_then(|seconds| u64::try_from(seconds).ok())
            .unwrap_or(0),
        cheats: cheat_used == 1 || party.cheat_used,
        cheat_used,
        party_cheat_used: party.cheat_used,
        portraits: info.map_or(Vec::new(), |info| {
            info.portraits.iter().flatten().cloned().collect()
        }),
        xp_pool: party.xp_pool,
        timestamp: info.and_then(|info| info.timestamp),
        autosave: info.is_some_and(|info| info.autosave),
    }
}
