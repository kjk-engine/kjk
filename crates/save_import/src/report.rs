//! The import's report: every fact of the save that could not come over,
//! or came over changed, with the reason and the object it concerns. It is
//! typed data, so the save editor can show it as it likes, and it renders
//! as plain text for a log or a terminal.

use std::fmt;

use crate::mods::{Known, Version, listed};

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
    /// A part the game cannot go on without does not read: the file and
    /// why.
    Broken { part: String, why: String },
    /// No player character could be found.
    NoPlayer,
    /// The save names no module the party is in, and none can be told.
    NoModule,
    /// The module the party is in is not in kjk's install. The mod that
    /// adds it is named where it is known, and with it the mod that mod
    /// needs when kjk's install lacks that too.
    MissingModule {
        module: String,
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
                "The save is a {} save, but it was opened with kjk's {} install.",
                game_name(save),
                game_name(install)
            ),
            Refusal::Broken { part, why } => write!(
                f,
                "The save's {part} does not read ({why}). The game cannot go on without it, so the save cannot be imported."
            ),
            Refusal::NoPlayer => write!(
                f,
                "The save has no player character that reads, so it cannot be imported."
            ),
            Refusal::NoModule => write!(
                f,
                "The save does not say which area the party is in, and kjk could not work it out."
            ),
            Refusal::MissingModule { module, by, needs } => {
                write!(
                    f,
                    "The party is in the module {module}, and kjk's install of the game does not have it."
                )?;
                match by {
                    Some(by) => {
                        write!(
                            f,
                            " The module comes from {}. {}",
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
                        " The module probably comes from a mod that the save's game had. Install that mod into the game folder kjk uses, then import the save again."
                    ),
                }
            }
        }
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
    /// The companions the party table lists, and how many are in the party.
    Companions { available: usize, members: usize },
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
    /// Several templates fit an item, and the import picked one for each
    /// copy. One fact covers every copy with the tag.
    ItemTie {
        tag: String,
        /// The templates chosen, in the order found.
        chosen: Vec<String>,
        /// The templates that fit but no copy was given.
        others: Vec<String>,
    },
    /// A value outside kjk's range was cut to fit.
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
    /// A creature that was hurt, moved or put in another faction is matched
    /// with its placement only by its tag.
    UnsureCreature { module: String, tag: String },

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
    /// A companion left out of the party, and why.
    CompanionLeftOut { npc: u8, tag: String, why: String },
    /// A puppet left out, and why.
    PuppetLeftOut { number: u8, why: String },
    /// A visited module the import could not use, and why.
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
    /// A row of a table the install lacks, named by what used it.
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
            | ItemTie { .. }
            | Clamped { .. }
            | PartlyReset { .. }
            | Arrival { .. }
            | NoSaveInfo { .. }
            | UnsureCreature { .. } => Group::Approximate,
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

/// The most globals of a known mod a line of the report names. A save made
/// with a whole mod the install lacks has dozens of them, and their names
/// tell the player nothing the mod's name does not.
const NAMED_GLOBALS: usize = 10;

/// The sentence that names the globals `names`, after a space, or nothing
/// when there are more than `NAMED_GLOBALS` of them.
fn named_globals(names: &[String]) -> String {
    match names {
        [only] => format!(" Its name is {only}."),
        _ if names.len() > NAMED_GLOBALS => String::new(),
        _ => format!(" Their names are {}.", listed(names)),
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

/// "the module a" or "the modules a and b".
fn the_modules(modules: &[String]) -> String {
    match modules {
        [only] => format!("the module {only}"),
        _ => format!("the modules {}", listed(modules)),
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

/// A template as a player reads its name: a module's own template is
/// named with its module.
fn template(name: &str) -> String {
    match fmt_odyssey::module_of(name) {
        Some(module) => format!("{} of the module {module}", fmt_odyssey::resref_of(name)),
        None => name.to_string(),
    }
}

impl fmt::Display for Fact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Fact::*;
        match self {
            Globals {
                booleans,
                numbers,
                strings,
                places,
            } => write!(
                f,
                "{}, {}, {} and {} were brought over.",
                n(*booleans, "boolean global", "boolean globals"),
                n(*numbers, "number global", "number globals"),
                n(*strings, "string global", "string globals"),
                n(*places, "location global", "location globals"),
            ),
            Companions { available, members } => write!(
                f,
                "{} available, and {members} of them {} in the party.",
                n(*available, "companion is", "companions are"),
                verb(*members, "is", "are"),
            ),
            Items { count } => write!(f, "{} brought over.", n(*count, "item was", "items were")),
            Journal { quests } => write!(f, "The journal has {}.", n(*quests, "quest", "quests")),
            Modules { visited, maps } => write!(
                f,
                "The party has visited {}. The explored part of the map was brought over for {maps} of them.",
                n(*visited, "module", "modules"),
            ),
            Objects {
                containers,
                stores,
                made,
                encounters,
            } => {
                let mut sentences = Vec::new();
                if containers + stores > 0 {
                    sentences.push(format!(
                        "{} and {} hold the items they held in the save.",
                        n(*containers, "container", "containers"),
                        n(*stores, "store", "stores"),
                    ));
                }
                if *made > 0 {
                    sentences.push(format!(
                        "{} that scripts made {} brought over.",
                        n(*made, "object", "objects"),
                        verb(*made, "was", "were"),
                    ));
                }
                if *encounters > 0 {
                    sentences.push(format!(
                        "{} that the party had set off {} the state {} had in the save.",
                        n(*encounters, "encounter", "encounters"),
                        verb(*encounters, "has", "have"),
                        verb(*encounters, "it", "they"),
                    ));
                }
                write!(f, "{}", sentences.join(" "))
            }
            CompanionXp => write!(
                f,
                "Every companion has the party's XP in kjk. In the original game a companion has about 80% of it, so each companion's XP is about 25% higher. A companion may be offered a level-up soon after the import."
            ),
            CompanionTemplate { npc, tag, template } => write!(
                f,
                "Companion {npc} ({tag}) has another conversation than every template of the install, so the template {template} was chosen by the tag alone. The companion may talk as the template does."
            ),
            CompanionModuleTemplate {
                npc,
                template,
                module,
            } => write!(
                f,
                "Companion {npc} is made from the template {template}, which only the module {module} has."
            ),
            ItemTie {
                tag,
                chosen,
                others,
            } => {
                let names = |list: &[String]| {
                    let names: Vec<String> = list.iter().map(|name| template(name)).collect();
                    match names.split_last() {
                        Some((last, rest)) if !rest.is_empty() => {
                            format!("{} and {last}", rest.join(", "))
                        }
                        _ => names.concat(),
                    }
                };
                write!(f, "Several templates fit the item {tag}.")?;
                if chosen.len() > 1 {
                    write!(
                        f,
                        " The copies differ, and each copy was given the template that fits it best. The templates {} were chosen",
                        names(chosen)
                    )?;
                } else {
                    write!(f, " The template {} was chosen", names(chosen))?;
                }
                if !others.is_empty() {
                    write!(f, " over {}", names(others))?;
                }
                write!(f, ".")
            }
            Clamped { what, value, to } => {
                write!(
                    f,
                    "{what} was {value}, which kjk cannot hold. It is now {to}."
                )
            }
            PartlyReset {
                module,
                matched,
                saved,
            } => write!(
                f,
                "Only {matched} of the {saved} doors and placeables saved in the module {module} match the install's. The install's module probably differs from the one the save was made with. Only the exact matches were brought over, and no object of the module counts as destroyed. Enemies the player defeated there may be back."
            ),
            Arrival { module, waypoint } => match waypoint {
                Some(waypoint) => write!(
                    f,
                    "The save was made on the way into the module {module}. The party arrives at the waypoint {waypoint}."
                ),
                None => write!(
                    f,
                    "The save was made on the way into the module {module}. The party arrives at the module's entry point."
                ),
            },
            NoSaveInfo { why } => write!(
                f,
                "The save's information file does not read ({why}). The save's name and area come from its folder and its party table."
            ),
            UnsureCreature { module, tag } => write!(
                f,
                "The creature {tag} in the module {module} was matched with its placement by its tag alone."
            ),
            UndeclaredGlobals { names } => match names.as_slice() {
                [name] => write!(
                    f,
                    "The global {name} is not declared by kjk's install, so kjk's scripts would ignore it. It was left out."
                ),
                _ => write!(
                    f,
                    "{} globals are not declared by kjk's install, so kjk's scripts would ignore them. They were left out. Their names are {}.",
                    names.len(),
                    names.join(", ")
                ),
            },
            UnknownItem {
                name,
                tag,
                plot,
                copies,
            } => {
                write!(
                    f,
                    "The item \"{name}\" ({tag}) has no template in kjk's install."
                )?;
                match *copies {
                    1 => write!(f, " It was left out.")?,
                    2 => write!(f, " Both copies of it were left out.")?,
                    _ => write!(f, " All {copies} copies of it were left out.")?,
                }
                if *plot {
                    write!(f, " It is a plot item, so a quest may need it.")?;
                }
                Ok(())
            }
            CompanionLeftOut { npc, tag, why } => write!(
                f,
                "Companion {npc} ({tag}) was left out of the party, because {why}."
            ),
            PuppetLeftOut { number, why } => {
                write!(f, "Puppet {number} was left out, because {why}.")
            }
            ModuleLeftOut { module, why } => write!(
                f,
                "The module {module} was left out, because {why}. It will be as new when the party next visits it."
            ),
            NoReputation { why } => write!(
                f,
                "The factions' standings do not read ({why}). Every faction stands as the game starts it."
            ),
            UnknownFaction { faction } => write!(
                f,
                "The save has a standing for faction {faction}, which kjk's install does not have. It was left out."
            ),
            NoInventory { why } => write!(
                f,
                "The party's inventory does not read ({why}). The party starts with an empty inventory."
            ),
            NoScreenshot => write!(f, "The save's picture does not read, so the save has none."),
            Effects { count } => write!(
                f,
                "{} still running, such as Force powers, {} at the import.",
                n(*count, "effect that was", "effects that were"),
                verb(*count, "ends", "end"),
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
                        "{} of the module {module}, where the party is, {} not brought over. ",
                        n(*current, "pending event", "pending events"),
                        verb(*current, "was", "were"),
                    )?;
                }
                if *left > 0 {
                    write!(
                        f,
                        "{} of {} the party has left {} not brought over. The original game runs those when the party returns. ",
                        n(*left, "pending event", "pending events"),
                        the_modules(modules),
                        verb(*left, "was", "were"),
                    )?;
                }
                write!(
                    f,
                    "A timed event that was about to happen, such as a reinforcement wave, may not happen. Saving in a quiet place avoids this."
                )
            }
            FloorItems { count, modules } => write!(
                f,
                "{} on the floor of {} {} gone.",
                n(*count, "item lying", "items lying"),
                the_modules(modules),
                verb(*count, "is", "are"),
            ),
            Unmade {
                count,
                modules,
                tags,
            } => write!(
                f,
                "{} that scripts made in {} {} left out, because kjk's install has no template with {} tag. The {} {}.",
                n(*count, "object", "objects"),
                the_modules(modules),
                verb(*count, "was", "were"),
                verb(*count, "its", "their"),
                verb(tags.len(), "tag is", "tags are"),
                listed(tags),
            ),
            MissingModules { by, modules } => {
                let one = modules.len() == 1;
                write!(
                    f,
                    "{} {} left out, because kjk's install does not have {}.",
                    capital(&the_modules(modules)),
                    verb(modules.len(), "was", "were"),
                    verb(modules.len(), "it", "them"),
                )?;
                match by {
                    Some(by) => write!(
                        f,
                        " {} from {}. To keep what the party did there, {}",
                        if one { "It comes" } else { "They come" },
                        by.name(),
                        install_advice(*by)
                    ),
                    None => write!(
                        f,
                        " A mod that the save's game had probably added {}. To keep what the party did there, install that mod into the game folder kjk uses, then import the save again.",
                        verb(modules.len(), "it", "them"),
                    ),
                }
            }
            LeftCreatures { count } => write!(
                f,
                "{} in modules the party has left {} hurt, had moved or had changed sides. kjk does not keep this for a module the party has left, so {} {} at {} place with full health and on {} first side.",
                n(*count, "creature", "creatures"),
                verb(*count, "was", "were"),
                verb(*count, "the creature", "these creatures"),
                verb(*count, "stands", "stand"),
                verb(*count, "its", "their"),
                verb(*count, "its", "their"),
            ),
            LeftFlags { count, flags } => write!(
                f,
                "{} in modules the party has left had flags that scripts had changed. The flags say {}. kjk does not keep these flags for a creature in a module the party has left, so {} {} the flags of {} template when the party returns.",
                n(*count, "creature", "creatures"),
                listed(flags),
                verb(*count, "the creature", "these creatures"),
                verb(*count, "has", "have"),
                verb(*count, "its", "their"),
            ),
            CreatureItems { count } => write!(
                f,
                "{} carried items of {} own in the save. kjk gives every creature the items of its template, so what {} {} and {} may differ.",
                n(*count, "creature", "creatures"),
                verb(*count, "its", "their"),
                verb(*count, "the creature", "these creatures"),
                verb(*count, "carries", "carry"),
                verb(*count, "drops", "drop"),
            ),
            EncounterMemory { count, resetting } => {
                write!(
                    f,
                    "{} {} who last entered and left {}.",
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
            Swoop => write!(f, "The swoop race records start empty."),
            Calendar => write!(f, "The game's date and time of day start again."),
            Logs => write!(f, "The message logs and the conversation log start empty."),
            Movies { count } => write!(
                f,
                "{} before arriving in the module will not play.",
                n(*count, "movie that plays", "movies that play"),
            ),
            SideDeck => write!(
                f,
                "The pazaak side deck was not brought over. The player picks a side deck again before the next match."
            ),
            PendingMessages => write!(
                f,
                "Messages and sounds that waited to be shown, such as an XP gain or a new journal entry, will not be shown."
            ),
            LostUpgrades { tag, count } => write!(
                f,
                "The item {tag} had {} fitted, but kjk's template of it takes no upgrades. The upgrades were left out.",
                n(*count, "upgrade", "upgrades"),
            ),
            MapWidth {
                module,
                saved,
                install,
            } => write!(
                f,
                "The map of the module {module} is {saved} cells wide in the save and {install} in kjk's install. The map starts unexplored."
            ),
            Combat => write!(
                f,
                "The save was made in combat. The enemies will be back at their places and on full alert."
            ),
            MissingRow { table, row, of } => write!(
                f,
                "Row {row} of {table}.2da, used by {of}, is not in kjk's install. It was left out. The install may have a mod that the save's game did not have, or the reverse."
            ),
            SaveMod {
                by,
                version,
                globals,
                renamed,
            } => {
                write!(
                    f,
                    "The save's game had {}, and kjk's install does not have it.",
                    with_version(by.name(), *version)
                )?;
                if !globals.is_empty() {
                    write!(
                        f,
                        " The save has {} of {}, which {} left out.{}",
                        n(globals.len(), "global", "globals"),
                        by.short(),
                        verb(globals.len(), "was", "were"),
                        named_globals(globals)
                    )?;
                }
                if !renamed.is_empty() {
                    write!(
                        f,
                        " {} renames {} of the game's own globals, so the save lacks them, and they start unset.{}",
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
                    "kjk's install has {}, and the save does not show it.",
                    with_version(by.name(), *version)
                )?;
                match (by, version) {
                    (Known::K1cp, Version::K1cpSince110) => write!(
                        f,
                        " The save lacks the global {}, which K1CP added in version 1.10.0, so the save's game had no K1CP or a version older than 1.10.0. The global starts unset.",
                        crate::mods::K1CP_XOR_SPAWNED
                    )?,
                    (Known::K1cp, _) => write!(
                        f,
                        " K1CP before version 1.10.0 adds no global, and none of the modules the save keeps names one of K1CP's scripts, templates or objects, so the save's game may not have had it."
                    )?,
                    _ if *globals > 0 => write!(
                        f,
                        " The save lacks {} of {}, and {} unset.",
                        n(*globals, "global", "globals"),
                        by.short(),
                        verb(*globals, "it starts", "they start"),
                    )?,
                    _ => {}
                }
                write!(
                    f,
                    " What {} adds or changes before the save's point in the story will not happen.",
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
                    "The save's game had {}, and kjk's install has {}.",
                    with_version(by.name(), *save),
                    with_version("it", *install)
                )?;
                if !unset.is_empty() {
                    write!(
                        f,
                        " The save lacks {} of {} that kjk's install declares, and {} unset.{}",
                        n(unset.len(), "global", "globals"),
                        by.short(),
                        verb(unset.len(), "it starts", "they start"),
                        named_globals(unset)
                    )?;
                }
                if !left_out.is_empty() {
                    write!(
                        f,
                        " kjk's install lacks {} of {} that the save has, and {} left out.{}",
                        n(left_out.len(), "global", "globals"),
                        by.short(),
                        verb(left_out.len(), "it was", "they were"),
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
                "The save's game and kjk's install both have {}.",
                with_version(by.name(), *version)
            ),
            UnknownInstallGlobals { count } => write!(
                f,
                "kjk's install declares {} that the save lacks and that no mod the import knows adds. The install probably has a mod that the save's game did not have. {} unset.",
                n(*count, "global", "globals"),
                verb(*count, "The global starts", "These globals start"),
            ),
            ModPlacements { by, modules, count } => {
                let mod_name = match by {
                    Some(by) => by.name().to_string(),
                    None => "a mod that the import does not know".to_string(),
                };
                write!(
                    f,
                    "{} in kjk's install added or changed {} in {}. The save's game did not have the mod's version of {}, so none of these placements counts as destroyed.",
                    capital(&mod_name),
                    n(*count, "placement", "placements"),
                    the_modules(modules),
                    verb(modules.len(), "this module", "these modules"),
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
}

impl Report {
    pub fn push(&mut self, fact: Fact) {
        self.facts.push(fact);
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
                writeln!(f, "- {mark}{fact}")?;
            }
        }
        Ok(())
    }
}
