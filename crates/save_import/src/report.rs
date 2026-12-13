//! The import's report: every fact of the save that could not come over,
//! or came over changed, with the reason and the object it concerns. It is
//! typed data, so the save editor can show it as it likes, and it renders
//! as plain text for a log or a terminal.

use std::fmt;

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
    /// probably adds it is named where it is known.
    MissingModule {
        module: String,
        by: Option<&'static str>,
    },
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
            Refusal::MissingModule { module, by } => {
                write!(
                    f,
                    "The party is in the module {module}, and kjk's install of the game does not have it."
                )?;
                if let Some(by) = by {
                    write!(
                        f,
                        " It probably comes from {by}. Install {by} into the game folder kjk uses, then import the save again."
                    )?;
                }
                Ok(())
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
    /// Pending events of a module.
    Events { module: String, count: usize },
    /// Items lying on the floor of a module.
    FloorItems { module: String, count: usize },
    /// Objects that scripts made in a module whose template kjk's install
    /// lacks: how many, and their tags.
    Unmade {
        module: String,
        count: usize,
        tags: Vec<String>,
    },
    /// Creatures of modules the party has left that were hurt, had moved or
    /// were put in another faction.
    LeftCreatures { count: usize },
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
    /// Globals of a mod the save's game had and kjk's install lacks, by
    /// name.
    SaveMod {
        by: &'static str,
        names: Vec<String>,
    },
    /// Globals the install declares and the save lacks: a mod in kjk's
    /// install that the save's game did not have, or had in an older
    /// version (`older`), where the mod is known.
    InstallMod {
        by: Option<&'static str>,
        globals: usize,
        older: bool,
    },
    /// Placements a mod in kjk's install added to a module, or whose
    /// template, tag or place it changed. They are never marked destroyed.
    ModPlacements { module: String, count: usize },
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
            SaveMod { .. } | InstallMod { .. } | ModPlacements { .. } => Group::Mods,
            _ => Group::NotBroughtOver,
        }
    }

    /// Whether the player should be warned of it before importing.
    pub fn warning(&self) -> bool {
        matches!(
            self,
            Fact::UnknownItem { plot: true, .. }
                | Fact::NoInventory { .. }
                | Fact::CompanionLeftOut { .. }
                | Fact::PartlyReset { .. }
                | Fact::InstallMod { .. }
                | Fact::Combat
        )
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
            Events { module, count } => write!(
                f,
                "{} of the module {module} {} not brought over. A timed event that was about to happen, such as a reinforcement wave, may not happen. Saving in a quiet place avoids this.",
                n(*count, "pending event", "pending events"),
                verb(*count, "was", "were"),
            ),
            FloorItems { module, count } => write!(
                f,
                "{} on the floor of the module {module} {} gone.",
                n(*count, "item lying", "items lying"),
                verb(*count, "is", "are"),
            ),
            Unmade {
                module,
                count,
                tags,
            } => write!(
                f,
                "{} that scripts made in the module {module} {} left out, because kjk's install has no template with {} tag. The {} {}.",
                n(*count, "object", "objects"),
                verb(*count, "was", "were"),
                verb(*count, "its", "their"),
                verb(tags.len(), "tag is", "tags are"),
                tags.join(", "),
            ),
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
            SaveMod { by, names } => write!(
                f,
                "The save's game had {by}, which kjk's install does not have. The save has {} of the mod, which {} left out. {} {}. What the mod added to the game is missing.",
                n(names.len(), "global", "globals"),
                verb(names.len(), "was", "were"),
                verb(names.len(), "Its name is", "Their names are"),
                names.join(", ")
            ),
            InstallMod {
                by: Some(by),
                globals,
                older: true,
            } => write!(
                f,
                "kjk's install has a newer version of {by} than the save's game had. The save lacks {globals} of the newer version's globals, and {} unset.",
                verb(*globals, "it starts", "they start"),
            ),
            InstallMod {
                by: Some(by),
                globals,
                older: false,
            } => write!(
                f,
                "kjk's install has {by}, which the save's game did not have. The save lacks {globals} of its globals. Content the mod restores before the save's point in the story will not happen.{}",
                if *by == crate::mods::TSLRCM {
                    " TSLRCM's own readme says: \"You cannot use savegames made with vanilla Sith Lords or TSLRCM 1.8.2 or lower.\""
                } else {
                    ""
                }
            ),
            InstallMod {
                by: None, globals, ..
            } => write!(
                f,
                "kjk's install declares {} that the save lacks. The install probably has a mod that the save's game did not have.",
                n(*globals, "global", "globals"),
            ),
            ModPlacements { module, count } => write!(
                f,
                "A mod in kjk's install added or changed {} of the module {module}. The save's game did not have {} as {} now, so {} as destroyed.",
                n(*count, "placement", "placements"),
                verb(*count, "it", "them"),
                verb(*count, "it is", "they are"),
                verb(*count, "it does not count", "none of them counts"),
            ),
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
