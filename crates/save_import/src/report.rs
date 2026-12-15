//! The import's report: every fact of the save that could not come over,
//! or came over changed, with the reason and the object it concerns. It is
//! typed data, so the save editor can show it as it likes, and it renders
//! as plain text for a log or a terminal.
//!
//! The facts name what they concern by the names of its files: a module, a
//! companion's number, an item's tag. The report's `Names` holds what a
//! player knows each of them by, and a line of the report (`Report::line`)
//! speaks of them by those names. A line keeps a file's name, in brackets
//! after the plain name, only where a player may need it to report a
//! problem.

use std::fmt;

use crate::mods::{Known, Version, listed};
use crate::names::Names;

/// Why an import is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The save's files point to different games.
    GameUnclear,
    /// The save is of one game and the install of the other.
    WrongGame {
        save: &'static str,
        install: &'static str,
    },
    /// A part of the save the game cannot go on without does not read:
    /// the part, as a phrase that begins a sentence and names its file, and
    /// why.
    Broken { part: String, why: String },
    /// kjk's install has the module the party is in, but the module does
    /// not read: the module, its area's name where the install gives one,
    /// and why.
    UnreadModule {
        module: String,
        area: Option<String>,
        why: String,
    },
    /// No player character could be found.
    NoPlayer,
    /// The save names no module the party is in, and none can be told.
    NoModule,
    /// The module the party is in is not in kjk's install, with its area's
    /// name where the save gives one. The mod that adds it is named where it
    /// is known, and with it the mod that mod needs when kjk's install lacks
    /// that too.
    MissingModule {
        module: String,
        area: Option<String>,
        by: Option<Known>,
        needs: Option<Known>,
    },
}

/// What a player does to bring mod `by` into kjk, as the end of a
/// sentence: where to install it.
fn install_advice(by: Known) -> String {
    let workshop = if by.on_workshop() {
        ", or subscribe to it on the Steam Workshop"
    } else {
        ""
    };
    format!(
        "install {} into the game folder kjk uses{workshop}, then import the save again.",
        by.short()
    )
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::GameUnclear => write!(
                f,
                "The save's files do not agree on which game made the save, so it cannot be imported."
            ),
            Refusal::WrongGame { save, install } => write!(
                f,
                "This is a {} save, but the import opened kjk's {} install for it, so it cannot be imported.",
                game_name(save),
                game_name(install)
            ),
            Refusal::Broken { part, why } => write!(
                f,
                "{part} does not read ({why}). The import cannot go on without it, so the save cannot be imported."
            ),
            Refusal::UnreadModule { module, area, why } => write!(
                f,
                "Your party is in {}, and kjk's install has this area, but its files do not read ({why}). Check that the game's files are complete, for example with \"Verify integrity of game files\" in Steam, then import the save again.",
                area_or_module(area.as_deref(), module)
            ),
            Refusal::NoPlayer => write!(
                f,
                "The save has no player character that reads, so it cannot be imported."
            ),
            Refusal::NoModule => write!(
                f,
                "The save does not say which area your party is in, and kjk could not work it out, so the save cannot be imported."
            ),
            Refusal::MissingModule {
                module,
                area,
                by,
                needs,
            } => {
                write!(
                    f,
                    "Your party is in {}, and kjk's install of the game does not have this area.",
                    area_or_module(area.as_deref(), module)
                )?;
                match by {
                    Some(by) => {
                        write!(
                            f,
                            " The area comes from {}. {}",
                            by.name(),
                            capital(&install_advice(*by))
                        )?;
                        if let Some(needs) = needs {
                            write!(
                                f,
                                " {} needs {}, which kjk's install does not have either. Install {} first.",
                                by.short(),
                                needs.name(),
                                needs.short()
                            )?;
                        }
                        Ok(())
                    }
                    None => write!(
                        f,
                        " The area probably comes from a mod that the game of your save had. Install that mod into the game folder kjk uses, then import the save again."
                    ),
                }
            }
        }
    }
}

/// An area by its name with its module's name in brackets, or by the
/// module's name alone where the area has no name.
fn area_or_module(area: Option<&str>, module: &str) -> String {
    match area {
        Some(area) => format!("{area} ({module})"),
        None => format!("the area {module}"),
    }
}

/// A game's name for the player.
pub fn game_name(key: &str) -> &'static str {
    if key == "tsl" { "KOTOR 2" } else { "KOTOR" }
}

/// Which part of the report a fact belongs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// What came over as it was.
    Exact,
    /// What came over with a known difference.
    Approximate,
    /// What was lost.
    NotBroughtOver,
    /// What the mods of the save's game or of kjk's install change.
    Mods,
}

impl Group {
    pub const ALL: [Group; 4] = [
        Group::Exact,
        Group::Approximate,
        Group::NotBroughtOver,
        Group::Mods,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::Exact => "Brought over as it was",
            Group::Approximate => "Brought over with a difference",
            Group::NotBroughtOver => "Not brought over",
            Group::Mods => "Mods",
        }
    }
}

/// One fact of the report.
#[derive(Debug, Clone, PartialEq)]
pub enum Fact {
    // What came over as it was.
    /// The globals brought over, by kind.
    Globals {
        booleans: usize,
        numbers: usize,
        strings: usize,
        places: usize,
    },
    /// The companions the party table lists, by number, and those of them
    /// in the party.
    Companions {
        available: Vec<u8>,
        members: Vec<u8>,
    },
    /// The items brought over.
    Items { count: usize },
    /// The journal's quests.
    Journal { quests: usize },
    /// The modules visited, and how many of their maps were brought over.
    Modules { visited: usize, maps: usize },
    /// The containers and stores whose items were brought over, the
    /// objects that scripts made, and the encounters that play had woken.
    Objects {
        containers: usize,
        stores: usize,
        made: usize,
        encounters: usize,
    },

    // What came over with a known difference.
    /// Every companion has the party's XP.
    CompanionXp,
    /// A companion's template was found by its tag alone.
    CompanionTemplate {
        npc: u8,
        tag: String,
        template: String,
    },
    /// A companion's template is found only in one module's own files.
    CompanionModuleTemplate {
        npc: u8,
        template: String,
        module: String,
    },
    /// kjk grants a companion of KOTOR 2 the feats of its own column of
    /// `feat.2da` up to its level (`sim::levels::Classes::catch_up_companion`),
    /// and these feats of that column were missing in the save. They are
    /// named as the game names them.
    CompanionFeats {
        npc: u8,
        level: u8,
        feats: Vec<String>,
    },
    /// Several templates fit an item, and the import picked one for each
    /// copy. One fact covers every copy with the tag.
    ItemTie {
        tag: String,
        /// The templates chosen, in the order found.
        chosen: Vec<String>,
        /// The templates that fit but no copy was given.
        others: Vec<String>,
    },
    /// A value outside kjk's range was cut to fit. `what` names the value
    /// and whose it is, to begin a sentence.
    Clamped { what: String, value: i64, to: i64 },
    /// A module's saved objects matched too few of its placements, so only
    /// the exact matches were brought over.
    PartlyReset {
        module: String,
        matched: usize,
        saved: usize,
    },
    /// An autosave's party arrives at a waypoint or at the module's entry.
    Arrival {
        module: String,
        waypoint: Option<String>,
    },
    /// The save's information file did not read, so the name and the area
    /// came from elsewhere.
    NoSaveInfo { why: String },

    // What was lost.
    /// Globals the install does not declare and no known mod adds.
    UndeclaredGlobals { names: Vec<String> },
    /// Visited modules that kjk's install does not have, and the known mod
    /// that adds them.
    MissingModules {
        by: Option<Known>,
        modules: Vec<String>,
    },
    /// An item with no template in the install. A plot item gets a warning.
    /// One fact covers every copy with the tag.
    UnknownItem {
        name: String,
        tag: String,
        plot: bool,
        copies: usize,
    },
    /// A companion left out, and why, as the end of a sentence.
    CompanionLeftOut { npc: u8, tag: String, why: String },
    /// A puppet left out, and why, as the end of a sentence.
    PuppetLeftOut { number: u8, why: String },
    /// A visited module the import could not use, and why, as the end of a
    /// sentence.
    ModuleLeftOut { module: String, why: String },
    /// The factions' standings did not read.
    NoReputation { why: String },
    /// A faction of the save that the install's table lacks.
    UnknownFaction { faction: u32 },
    /// The party's inventory did not read.
    NoInventory { why: String },
    /// The screenshot did not read.
    NoScreenshot,
    /// Effects other than those of equipped items and innate ones.
    Effects { count: usize },
    /// Pending events: how many the module the party is in has, and how
    /// many the modules the party has left have, with those modules.
    Events {
        module: String,
        current: usize,
        left: usize,
        modules: Vec<String>,
    },
    /// Items lying on the floor, and the modules they lie in.
    FloorItems { count: usize, modules: Vec<String> },
    /// Objects that scripts made whose template kjk's install lacks: how
    /// many, the modules they are in, and their tags.
    Unmade {
        count: usize,
        modules: Vec<String>,
        tags: Vec<String>,
    },
    /// Creatures of modules the party has left that were hurt, had moved or
    /// were put in another faction.
    LeftCreatures { count: usize },
    /// Creatures of modules the party has left with flags that scripts
    /// had changed and that kjk does not keep there, and what those flags
    /// say of a creature.
    LeftFlags { count: usize, flags: Vec<String> },
    /// Creatures that carried items of their own.
    CreatureItems { count: usize },
    /// The encounters brought over, which forget who last entered and left
    /// them, and how many of them waited to reset.
    EncounterMemory { count: usize, resetting: usize },
    /// The swoop race records.
    Swoop,
    /// The game's date and time of day.
    Calendar,
    /// The message logs.
    Logs,
    /// An autosave's movies.
    Movies { count: usize },
    /// The pazaak side deck.
    SideDeck,
    /// Messages and sounds that waited to be shown, such as an XP gain.
    PendingMessages,
    /// TSL upgrades fitted in an item whose kjk template takes none.
    LostUpgrades { tag: String, count: usize },
    /// A map whose width differs from the install's.
    MapWidth {
        module: String,
        saved: i32,
        install: i32,
    },
    /// The save was made in combat.
    Combat,
    /// A row of a table the install lacks, named by what used it: "your
    /// character" or a companion's name.
    MissingRow {
        table: &'static str,
        row: i64,
        of: String,
    },

    // Mods.
    /// The save's game had a known mod that kjk's install does not have:
    /// the mod's globals, which were left out, and the game's own globals
    /// it renamed, which start unset.
    SaveMod {
        by: Known,
        version: Version,
        globals: Vec<String>,
        renamed: Vec<String>,
    },
    /// kjk's install has a known mod that the save does not show, and how
    /// many of the mod's globals start unset.
    InstallMod {
        by: Known,
        version: Version,
        globals: usize,
    },
    /// The save's game and kjk's install have a known mod in different
    /// versions: the install's globals of the mod that the save lacks,
    /// which start unset, and the save's that the install lacks, which were
    /// left out.
    ModVersions {
        by: Known,
        save: Version,
        install: Version,
        unset: Vec<String>,
        left_out: Vec<String>,
    },
    /// The save's game and kjk's install have a known mod in the same
    /// version.
    ModsMatch { by: Known, version: Version },
    /// Globals the install declares that the save lacks and that no known
    /// mod adds.
    UnknownInstallGlobals { count: usize },
    /// Placements that a mod in kjk's install added, or whose template, tag
    /// or place it changed, in modules where the save's game did not have
    /// the mod's version: the mod where it is known, the modules and how
    /// many placements. They are never marked destroyed.
    ModPlacements {
        by: Option<Known>,
        modules: Vec<String>,
        count: usize,
    },
}

impl Fact {
    pub fn group(&self) -> Group {
        use Fact::*;
        match self {
            Globals { .. }
            | Companions { .. }
            | Items { .. }
            | Journal { .. }
            | Modules { .. }
            | Objects { .. } => Group::Exact,
            CompanionXp
            | CompanionTemplate { .. }
            | CompanionModuleTemplate { .. }
            | CompanionFeats { .. }
            | ItemTie { .. }
            | Clamped { .. }
            | PartlyReset { .. }
            | Arrival { .. }
            | NoSaveInfo { .. } => Group::Approximate,
            SaveMod { .. }
            | InstallMod { .. }
            | ModVersions { .. }
            | ModsMatch { .. }
            | UnknownInstallGlobals { .. }
            | ModPlacements { .. }
            | MissingModules { by: Some(_), .. } => Group::Mods,
            _ => Group::NotBroughtOver,
        }
    }

    /// Whether the player should be warned of it before importing.
    pub fn warning(&self) -> bool {
        match self {
            Fact::ModVersions {
                unset, left_out, ..
            } => !unset.is_empty() || !left_out.is_empty(),
            _ => matches!(
                self,
                Fact::UnknownItem { plot: true, .. }
                    | Fact::NoInventory { .. }
                    | Fact::CompanionLeftOut { .. }
                    | Fact::PartlyReset { .. }
                    | Fact::SaveMod { .. }
                    | Fact::InstallMod { .. }
                    | Fact::UnknownInstallGlobals { .. }
                    | Fact::Combat
            ),
        }
    }
}

/// TSLRCM's own advice on saves, from its readme.
const TSLRCM_ADVICE: &str = "TSLRCM's readme gives this advice. \"You cannot use savegames made with vanilla Sith Lords or TSLRCM 1.8.2 or lower.\" The same readme says that saves made with TSLRCM 1.8.3 or later can be used, although some fixes may not take effect.";

/// `name` and its version in words, where the version is told.
fn with_version(name: &str, version: Version) -> String {
    match version.words() {
        Some(words) => format!("{name} {words}"),
        None => name.to_string(),
    }
}

/// The most names a line of the report lists: of a known mod's global
/// variables, of tags, or of areas inside a sentence.
const NAMED: usize = 10;

/// The sentence that names the global variables `names` of a known mod,
/// after a space, or nothing when there are more than `NAMED` of them. A
/// save made with a whole mod the install lacks has dozens of them, and
/// their names tell the player nothing the mod's name does not.
fn named_globals(names: &[String]) -> String {
    match names {
        [only] => format!(" Its name is {only}."),
        _ if names.len() > NAMED => String::new(),
        _ => format!(" Their names are {}.", listed(names)),
    }
}

/// The sentence that names `names` of something no known mod explains,
/// after a space: all of them, or the first `NAMED` of them. `what` is
/// what they are names of, such as "tags".
fn first_names(names: &[String], what: &str) -> String {
    match names {
        [] => String::new(),
        [only] => format!(" Its {} is {only}.", what.trim_end_matches('s')),
        _ if names.len() > NAMED => format!(
            " The first {NAMED} of their {} {what} are {}.",
            names.len(),
            listed(&names[..NAMED])
        ),
        _ => format!(" Their {what} are {}.", listed(names)),
    }
}

/// `text` with its first letter in capitals, to begin a sentence.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// `count` and the words after it, `one` for 1 and `more` for any other
/// count.
fn n(count: usize, one: &str, more: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {more}")
    }
}

/// `one` for a count of 1, `more` for any other count.
fn verb<'a>(count: usize, one: &'a str, more: &'a str) -> &'a str {
    if count == 1 { one } else { more }
}

/// A template as its file names it, for a line a player may report: a
/// module's own template is named with its module.
fn template(name: &str) -> String {
    match fmt_odyssey::module_of(name) {
        Some(module) => format!("{} of {module}", fmt_odyssey::resref_of(name)),
        None => name.to_string(),
    }
}

/// The templates `names` in words.
fn templates(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|name| template(name)).collect();
    listed(&names)
}

/// The areas of `modules`, as a sentence names them: their names when
/// there are at most 3, else how many, with a sentence after it that names
/// them all.
struct Areas {
    /// "Taris - Upper City South" or "5 areas".
    inline: String,
    /// " These areas are A, B, C, D and E." or nothing.
    after: String,
}

impl Areas {
    fn of(names: &Names, modules: &[String]) -> Areas {
        let count = names.area_count(modules);
        if count <= 3 {
            Areas {
                inline: names.areas(modules),
                after: String::new(),
            }
        } else {
            Areas {
                inline: format!("{count} areas"),
                after: format!(" These areas are {}.", names.areas(modules)),
            }
        }
    }
}

/// One line of the report: a fact, with the names a player knows the
/// things it concerns by.
pub struct Line<'a> {
    pub fact: &'a Fact,
    pub names: &'a Names,
}

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Fact::*;
        let names = self.names;
        match self.fact {
            Globals {
                booleans,
                numbers,
                strings,
                places,
            } => write!(
                f,
                "The import brought over the story's progress, which the game's scripts keep in {}.",
                n(
                    booleans + numbers + strings + places,
                    "global variable",
                    "global variables"
                ),
            ),
            Companions { available, members } => {
                let named = |npcs: &[u8]| {
                    let list: Vec<String> = npcs.iter().map(|&npc| names.companion(npc)).collect();
                    listed(&list)
                };
                match (available.as_slice(), members.is_empty()) {
                    ([], _) => write!(f, "You have no companions yet."),
                    ([only], true) => write!(
                        f,
                        "Your only companion is {}, who is not in your party now.",
                        names.companion(*only)
                    ),
                    ([only], false) => write!(
                        f,
                        "Your only companion is {}, who is in your party.",
                        names.companion(*only)
                    ),
                    (all, true) => write!(
                        f,
                        "You have {} companions. They are {}. None of them is in your party now.",
                        all.len(),
                        named(all)
                    ),
                    (all, false) => write!(
                        f,
                        "You have {} companions. They are {}. {} {} in your party.",
                        all.len(),
                        named(all),
                        named(members),
                        verb(members.len(), "is", "are"),
                    ),
                }
            }
            Items { count } => write!(f, "The import brought over {}.", n(*count, "item", "items")),
            Journal { quests: 0 } => write!(f, "Your journal has no quests yet."),
            Journal { quests } => write!(
                f,
                "The import brought over your journal, which has {}.",
                n(*quests, "quest", "quests")
            ),
            Modules { visited, maps } => {
                write!(
                    f,
                    "Your party has visited {}.",
                    n(*visited, "area", "areas")
                )?;
                match (*visited, *maps) {
                    (_, 0) => write!(f, " The import brought over no explored map."),
                    (1, _) => write!(f, " The import brought over the explored part of its map."),
                    (visited, maps) if visited == maps => write!(
                        f,
                        " The import brought over the explored part of the map of each of them."
                    ),
                    (_, maps) => write!(
                        f,
                        " The import brought over the explored part of the map of {maps} of them."
                    ),
                }
            }
            Objects {
                containers,
                stores,
                made,
                encounters,
            } => {
                let mut sentences = Vec::new();
                let holders: Vec<String> = [
                    (*containers, "container", "containers"),
                    (*stores, "store", "stores"),
                ]
                .into_iter()
                .filter(|(count, _, _)| *count > 0)
                .map(|(count, one, more)| n(count, one, more))
                .collect();
                if !holders.is_empty() {
                    sentences.push(format!(
                        "{} still {} the items {} held in your save.",
                        listed(&holders),
                        verb(containers + stores, "holds", "hold"),
                        verb(containers + stores, "it", "they"),
                    ));
                }
                if *made > 0 {
                    sentences.push(format!(
                        "The import brought over {} that the game's scripts made during play.",
                        n(*made, "object", "objects"),
                    ));
                }
                if *encounters > 0 {
                    sentences.push(format!(
                        "{} that your party had set off {} the state {} had in your save. An encounter is a spot where enemies appear when your party comes near.",
                        n(*encounters, "encounter", "encounters"),
                        verb(*encounters, "keeps", "keep"),
                        verb(*encounters, "it", "they"),
                    ));
                }
                write!(f, "{}", sentences.join(" "))
            }
            CompanionXp => write!(
                f,
                "In kjk, every companion has the same XP as your character. In the original game a companion has about 80% of it, so each companion now has about 25% more XP. A companion may be able to level up soon after the import."
            ),
            CompanionTemplate { npc, template, .. } => write!(
                f,
                "In your save, {} has a conversation that kjk's install does not have. kjk makes this companion from the install's character with the same tag ({template}), so conversations with this companion may differ from your original game.",
                names.companion(*npc)
            ),
            CompanionModuleTemplate {
                npc,
                template,
                module,
            } => write!(
                f,
                "The game's shared files do not have {}, so kjk makes this companion from the files of {} ({}).",
                names.companion(*npc),
                names.area(module),
                fmt_odyssey::resref_of(template)
            ),
            CompanionFeats { npc, level, feats } => {
                let who = names.companion(*npc);
                write!(
                    f,
                    "{who} learns {} in kjk. kjk grants each companion the feats of the companion's own feat list once the companion reaches the level that the list names. {who} is level {level} in your save and did not have {} yet.",
                    listed(feats),
                    verb(feats.len(), "this feat", "these feats"),
                )
            }
            ItemTie {
                tag,
                chosen,
                others,
            } => {
                let item = names.item(tag);
                let count = chosen.len() + others.len();
                if chosen.len() > 1 {
                    write!(
                        f,
                        "The copies of the item \"{item}\" in your save are not all the same, and kjk's install has {count} different items that match them. The import gave each copy the item most like it, so their properties or their value may differ from the copies in your save"
                    )?;
                } else {
                    write!(
                        f,
                        "kjk's install has {count} different items that match the item \"{item}\" in your save, and the import chose the one most like it. Its properties or its value may differ from the item in your save"
                    )?;
                }
                match others.as_slice() {
                    [] => write!(f, " (the import chose {}).", templates(chosen)),
                    _ => write!(
                        f,
                        " (the import chose {} over {}).",
                        templates(chosen),
                        templates(others)
                    ),
                }
            }
            Clamped { what, value, to } => write!(
                f,
                "{what} was {value}, which is outside what kjk allows. It is now {to}."
            ),
            PartlyReset {
                module,
                matched,
                saved,
            } => write!(
                f,
                "Only {matched} of the {saved} doors and objects saved in {} match the ones in kjk's install. kjk's install probably has another version of this area than the game that made your save, for example because of a mod. The import brought over only the ones that match, so everything the area places is there again, and enemies you defeated there may be back.",
                names.area(module)
            ),
            Arrival { module, waypoint } => {
                write!(
                    f,
                    "This autosave was made as your party entered {}.",
                    names.area(module)
                )?;
                match waypoint {
                    Some(_) => write!(f, " Your party starts where it enters the area."),
                    None => write!(
                        f,
                        " kjk could not find where your party enters, so your party starts at the area's default starting point."
                    ),
                }
            }
            NoSaveInfo { why } => write!(
                f,
                "The save's information file (savenfo.res) does not read ({why}). The new save takes its name from the save's folder."
            ),
            UndeclaredGlobals { names: globals } => match globals.as_slice() {
                [name] => write!(
                    f,
                    "Your save has the global variable {name}, which kjk's install does not have, so the import left it out. A mod that the game of your save had probably added it."
                ),
                _ => write!(
                    f,
                    "Your save has {} global variables that kjk's install does not have, so the import left them out. A mod that the game of your save had probably added them.{}",
                    globals.len(),
                    first_names(globals, "names")
                ),
            },
            UnknownItem {
                name,
                tag,
                plot,
                copies,
            } => {
                let name = names.items.get(&tag.to_ascii_lowercase()).unwrap_or(name);
                if name.eq_ignore_ascii_case(tag) {
                    write!(
                        f,
                        "kjk's install has no item with the tag {tag}, so the import left "
                    )?;
                } else {
                    write!(
                        f,
                        "kjk's install has no item \"{name}\" ({tag}), so the import left "
                    )?;
                }
                match *copies {
                    1 => write!(f, "it out.")?,
                    2 => write!(f, "out both copies of it.")?,
                    _ => write!(f, "out all {copies} copies of it.")?,
                }
                if *plot {
                    write!(f, " It is a plot item, so a quest may need it.")?;
                }
                Ok(())
            }
            CompanionLeftOut { npc, why, .. } => write!(
                f,
                "The import left out your companion {}, because {why}.",
                names.companion(*npc)
            ),
            PuppetLeftOut { number, why } => write!(
                f,
                "The import left out your puppet {}, because {why}.",
                names.puppet(*number)
            ),
            ModuleLeftOut { module, why } => write!(
                f,
                "The import left out what happened in {}, because {why}. The area will be as new when your party next goes there.",
                names.area_and_module(module)
            ),
            NoReputation { why } => write!(
                f,
                "The save's record of how the factions regard each other does not read ({why}). Every faction regards the others as at the start of the game."
            ),
            UnknownFaction { faction } => write!(
                f,
                "Your save has faction number {faction}, which kjk's install does not have. The import left out how the other factions regard it."
            ),
            NoInventory { why } => write!(
                f,
                "Your party's inventory does not read ({why}). Your party starts with an empty inventory."
            ),
            NoScreenshot => write!(
                f,
                "The save's picture does not read, so the new save has no picture."
            ),
            Effects { count: 1 } => write!(
                f,
                "1 effect of a Force power, a stim or the like was still running in your save, and it ends at the import."
            ),
            Effects { count } => write!(
                f,
                "{count} effects of Force powers, stims and the like were still running in your save, and they end at the import."
            ),
            Events {
                module,
                current,
                left,
                modules,
            } => {
                if *current > 0 {
                    write!(
                        f,
                        "{} waiting to happen in {}, where your party is, and the import did not bring {} over. ",
                        n(*current, "scripted event was", "scripted events were"),
                        names.area(module),
                        verb(*current, "it", "them"),
                    )?;
                }
                if *left > 0 {
                    let areas = Areas::of(names, modules);
                    let left_areas = if areas.after.is_empty() {
                        format!("{}, which your party has left", areas.inline)
                    } else {
                        format!("{} that your party has left", areas.inline)
                    };
                    write!(
                        f,
                        "{} waiting in {left_areas}.{} The import did not bring {} over, and the original game would run {} when your party returns. ",
                        n(*left, "scripted event was", "scripted events were"),
                        areas.after,
                        verb(*left, "it", "them"),
                        verb(*left, "it", "them"),
                    )?;
                }
                write!(
                    f,
                    "A timed event that was about to happen, such as a wave of reinforcements, may not happen. Saving in a quiet place avoids this."
                )
            }
            FloorItems { count, modules } => {
                let areas = Areas::of(names, modules);
                write!(
                    f,
                    "{} on the floor in {} {} gone.{}",
                    n(*count, "item that lay", "items that lay"),
                    areas.inline,
                    verb(*count, "is", "are"),
                    areas.after,
                )
            }
            Unmade {
                count,
                modules,
                tags,
            } => {
                let areas = Areas::of(names, modules);
                write!(
                    f,
                    "The game's scripts had made {} in {} that kjk's install has no file for, so the import left {} out.{}{}",
                    n(*count, "object", "objects"),
                    areas.inline,
                    verb(*count, "it", "them"),
                    areas.after,
                    first_names(tags, "tags"),
                )
            }
            MissingModules { by, modules } => {
                let one = modules.len() == 1;
                let list: Vec<String> = modules
                    .iter()
                    .map(|module| names.area_and_module(module))
                    .collect();
                let named = modules.iter().any(|module| names.knows_area(module));
                match (one, named) {
                    (true, true) => write!(
                        f,
                        "Your party has been to {}, an area that kjk's install does not have.",
                        listed(&list)
                    )?,
                    (true, false) => write!(
                        f,
                        "Your party has been to an area that kjk's install does not have. The save knows it only by its code, {}.",
                        listed(&list)
                    )?,
                    (false, true) => write!(
                        f,
                        "Your party has been to {} areas that kjk's install does not have. They are {}.",
                        modules.len(),
                        listed(&list)
                    )?,
                    (false, false) => write!(
                        f,
                        "Your party has been to {} areas that kjk's install does not have. The save knows them only by their codes, which are {}.",
                        modules.len(),
                        listed(&list)
                    )?,
                }
                write!(f, " The import left out what happened there.")?;
                match by {
                    Some(by) => write!(
                        f,
                        " {} from {}. To keep what your party did there, {}",
                        if one {
                            "The area comes"
                        } else {
                            "These areas come"
                        },
                        by.name(),
                        install_advice(*by)
                    ),
                    None => write!(
                        f,
                        " A mod that the game of your save had probably added {}. To keep what your party did there, install that mod into the game folder kjk uses, then import the save again.",
                        verb(modules.len(), "it", "them"),
                    ),
                }
            }
            LeftCreatures { count } => write!(
                f,
                "{} in areas your party has left {} hurt, had moved or had changed sides. kjk does not keep this for an area your party has left, so {} with full health and on {} original side when your party returns.",
                n(*count, "creature", "creatures"),
                verb(*count, "was", "were"),
                verb(
                    *count,
                    "the creature stands at its place",
                    "these creatures stand at their places"
                ),
                verb(*count, "its", "their"),
            ),
            LeftFlags { count, flags } => write!(
                f,
                "For {} in areas your party has left, scripts had changed {}. kjk does not keep these changes for an area your party has left, so {} as the area first placed {} when your party returns.",
                n(*count, "creature", "creatures"),
                listed(flags),
                verb(*count, "the creature will be", "these creatures will be"),
                verb(*count, "it", "them"),
            ),
            CreatureItems { count } => write!(
                f,
                "{} carried items of {} own in your save. In kjk, every creature starts with the items of its template, so what {} and {} may differ.",
                n(*count, "creature", "creatures"),
                verb(*count, "its", "their"),
                verb(*count, "the creature carries", "these creatures carry"),
                verb(*count, "drops", "drop"),
            ),
            EncounterMemory { count, resetting } => {
                write!(
                    f,
                    "{} {} which creatures last walked in and out of {}. An encounter is a spot where enemies appear when your party comes near.",
                    n(*count, "encounter", "encounters"),
                    verb(*count, "forgets", "forget"),
                    verb(*count, "it", "them"),
                )?;
                if *resetting > 0 {
                    write!(
                        f,
                        " {} to reset {} the wait again from the beginning.",
                        n(
                            *resetting,
                            "encounter that was waiting",
                            "encounters that were waiting"
                        ),
                        verb(*resetting, "starts", "start"),
                    )?;
                }
                Ok(())
            }
            Swoop => write!(f, "Your swoop race records start empty."),
            Calendar => write!(
                f,
                "The game's date and time of day start again from the beginning."
            ),
            Logs => write!(f, "The message log and the conversation log start empty."),
            Movies { count } => write!(
                f,
                "This autosave would play {} before your party arrives, and kjk will not play {}.",
                n(*count, "movie", "movies"),
                verb(*count, "it", "them"),
            ),
            SideDeck => write!(
                f,
                "Your pazaak side deck was not brought over. You pick a side deck again before your next match."
            ),
            PendingMessages => write!(
                f,
                "Messages and sounds that were waiting to be shown, such as an XP gain or a new journal entry, will not be shown."
            ),
            LostUpgrades { tag, count } => write!(
                f,
                "The item \"{}\" had {} fitted, but kjk's version of this item takes no upgrades, so the import left the upgrades out.",
                names.item(tag),
                n(*count, "upgrade", "upgrades"),
            ),
            MapWidth {
                module,
                saved,
                install,
            } => write!(
                f,
                "The map of {} is {saved} squares wide in your save and {install} squares wide in kjk's install, so the map of this area starts unexplored.",
                names.area(module)
            ),
            Combat => write!(
                f,
                "Your save was made in combat. The enemies will be back at their places and on full alert."
            ),
            MissingRow { table, row, of } => {
                let (thing, kept) = match *table {
                    "classes" => ("class", false),
                    "feat" => ("feat", false),
                    "spells" => ("Force power", false),
                    "appearance" => ("look", true),
                    "portraits" => ("portrait", true),
                    _ => ("row", false),
                };
                write!(
                    f,
                    "{} has a {thing} that kjk's install does not have (row {row} of {table}.2da), so the import ",
                    capital(of)
                )?;
                if kept {
                    write!(f, "used the {thing} in row 0 instead.")?;
                } else {
                    write!(f, "left it out.")?;
                }
                write!(
                    f,
                    " kjk's install may have a mod that the game of your save did not have, or the other way around."
                )
            }
            SaveMod {
                by,
                version,
                globals,
                renamed,
            } => {
                write!(
                    f,
                    "The game that made your save had {}, and kjk's install does not have it.",
                    with_version(by.name(), *version)
                )?;
                if !globals.is_empty() {
                    write!(
                        f,
                        " Your save has {} of {}, and the import left {} out.{}",
                        n(globals.len(), "global variable", "global variables"),
                        by.short(),
                        verb(globals.len(), "it", "them"),
                        named_globals(globals)
                    )?;
                }
                if !renamed.is_empty() {
                    write!(
                        f,
                        " {} renames {} of the game's own global variables, so your save lacks them, and they start unset.{}",
                        by.short(),
                        renamed.len(),
                        named_globals(renamed)
                    )?;
                }
                write!(
                    f,
                    " Quests and scenes that {} adds or changes may not go on in kjk. To keep them, {}",
                    by.short(),
                    install_advice(*by)
                )
            }
            InstallMod {
                by,
                version,
                globals,
            } => {
                write!(
                    f,
                    "kjk's install has {}, and your save does not show it.",
                    with_version(by.name(), *version)
                )?;
                match (by, version) {
                    (Known::K1cp, Version::K1cpSince110) => write!(
                        f,
                        " Your save lacks the global variable {}, which K1CP added in version 1.10.0, so the game that made your save had no K1CP or a version older than 1.10.0. The global variable starts unset.",
                        crate::mods::K1CP_XOR_SPAWNED
                    )?,
                    (Known::K1cp, _) => write!(
                        f,
                        " K1CP before version 1.10.0 adds no global variable, and none of the areas in your save names one of K1CP's scripts, templates or objects, so the game that made your save may not have had it."
                    )?,
                    _ if *globals > 0 => write!(
                        f,
                        " Your save lacks {} of {}, and {} unset.",
                        n(*globals, "global variable", "global variables"),
                        by.short(),
                        verb(*globals, "it starts", "they start"),
                    )?,
                    _ => {}
                }
                write!(
                    f,
                    " What {} adds or changes before your save's point in the story will not happen.",
                    by.short()
                )?;
                if *by == Known::Tslrcm {
                    write!(f, " {TSLRCM_ADVICE}")?;
                }
                Ok(())
            }
            ModVersions {
                by,
                save,
                install,
                unset,
                left_out,
            } => {
                write!(
                    f,
                    "The game that made your save had {}, and kjk's install has {}.",
                    with_version(by.name(), *save),
                    with_version("it", *install)
                )?;
                if !unset.is_empty() {
                    write!(
                        f,
                        " Your save lacks {} of {} that kjk's install has, and {} unset.{}",
                        n(unset.len(), "global variable", "global variables"),
                        by.short(),
                        verb(unset.len(), "it starts", "they start"),
                        named_globals(unset)
                    )?;
                }
                if !left_out.is_empty() {
                    write!(
                        f,
                        " kjk's install lacks {} of {} that your save has, and the import left {} out.{}",
                        n(left_out.len(), "global variable", "global variables"),
                        by.short(),
                        verb(left_out.len(), "it", "them"),
                        named_globals(left_out)
                    )?;
                }
                if *by == Known::Tslrcm && !unset.is_empty() {
                    write!(f, " {TSLRCM_ADVICE}")?;
                }
                Ok(())
            }
            ModsMatch { by, version } => write!(
                f,
                "The game that made your save and kjk's install both have {}.",
                with_version(by.name(), *version)
            ),
            UnknownInstallGlobals { count } => write!(
                f,
                "kjk's install has {} that your save lacks and that no mod the import knows adds. kjk's install probably has a mod that the game of your save did not have. {} unset.",
                n(*count, "global variable", "global variables"),
                verb(
                    *count,
                    "The global variable starts",
                    "These global variables start"
                ),
            ),
            ModPlacements { by, modules, count } => {
                let (name, short) = match by {
                    Some(by) => (by.name(), by.short()),
                    None => ("a mod that the import does not know", "the mod"),
                };
                let areas = Areas::of(names, modules);
                let one = names.area_count(modules) == 1;
                write!(
                    f,
                    "{} in kjk's install adds or changes {} in {}.{} The game that made your save did not have {short}'s version of {}, so you will find {} there as {short} places {}.",
                    capital(name),
                    n(*count, "object", "objects"),
                    areas.inline,
                    areas.after,
                    if one { "this area" } else { "these areas" },
                    verb(*count, "this object", "these objects"),
                    verb(*count, "it", "them"),
                )
            }
        }
    }
}

/// The import's report.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// The save's name, as the save names it.
    pub save: String,
    /// `k1` or `tsl`, when the game could be told.
    pub game: Option<&'static str>,
    /// Why the import is refused; none when it may go on.
    pub refusal: Option<Refusal>,
    pub facts: Vec<Fact>,
    /// What a player knows the things of the facts by. It is boxed, so
    /// that a report stays small enough to move around in the editor's
    /// messages.
    pub names: Box<Names>,
}

impl Report {
    pub fn push(&mut self, fact: Fact) {
        self.facts.push(fact);
    }

    /// `fact`, a fact of this report, as a line for the player.
    pub fn line<'a>(&'a self, fact: &'a Fact) -> Line<'a> {
        Line {
            fact,
            names: &self.names,
        }
    }

    /// Records that a copy of the item `tag` has no template. Copies with
    /// the same tag share one fact.
    pub fn unknown_item(&mut self, name: String, tag: &str, plot: bool) {
        let known = self.facts.iter_mut().find_map(|fact| match fact {
            Fact::UnknownItem {
                tag: known, copies, ..
            } if known == tag => Some(copies),
            _ => None,
        });
        match known {
            Some(copies) => *copies += 1,
            None => self.push(Fact::UnknownItem {
                name,
                tag: tag.to_string(),
                plot,
                copies: 1,
            }),
        }
    }

    /// Records that `chosen` was picked among `others` for a copy of the
    /// item `tag`. Copies with the same tag share one fact.
    pub fn tie(&mut self, tag: &str, chosen: &str, others: &[String]) {
        let known = self.facts.iter_mut().find_map(|fact| match fact {
            Fact::ItemTie {
                tag: known,
                chosen,
                others,
            } if known == tag => Some((chosen, others)),
            _ => None,
        });
        let Some((all_chosen, all_others)) = known else {
            self.push(Fact::ItemTie {
                tag: tag.to_string(),
                chosen: vec![chosen.to_string()],
                others: others.to_vec(),
            });
            return;
        };
        if !all_chosen.iter().any(|name| name == chosen) {
            all_chosen.push(chosen.to_string());
        }
        for other in others {
            if !all_others.contains(other) {
                all_others.push(other.clone());
            }
        }
        all_others.retain(|name| !all_chosen.contains(name));
    }

    /// The facts of `group`, in the order found.
    pub fn of(&self, group: Group) -> impl Iterator<Item = &Fact> {
        self.facts.iter().filter(move |fact| fact.group() == group)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Fact> {
        self.facts.iter().filter(|fact| fact.warning())
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.game {
            Some(game) => writeln!(
                f,
                "Import of the {} save \"{}\"",
                game_name(game),
                self.save
            )?,
            None => writeln!(f, "Import of the save \"{}\"", self.save)?,
        }
        if let Some(refusal) = &self.refusal {
            writeln!(f)?;
            writeln!(f, "The import is refused. {refusal}")?;
        }
        for group in Group::ALL {
            let mut facts = self.of(group).peekable();
            if facts.peek().is_none() {
                continue;
            }
            writeln!(f)?;
            writeln!(f, "{}", group.title())?;
            for fact in facts {
                let mark = if fact.warning() { "Warning. " } else { "" };
                writeln!(f, "- {mark}{}", self.line(fact))?;
            }
        }
        Ok(())
    }
}
