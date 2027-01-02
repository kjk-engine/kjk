//! The console's table of commands (`docs/CONSOLE.md`).
//!
//! Every command the console and the `--cmds` scripts of headless runs
//! accept is one `Spec` in `table`. A spec names the command, the other
//! names it is accepted by, its arguments, its help sentence, where it may
//! run and what it changes. Its `run` function is pure. It reads the parsed
//! arguments and the `Facts` of the moment, and returns what the command
//! asks for as `Effect` values, or a `Refusal` that tells the player why
//! not. The game carries out the effects. A command that changes the game
//! asks for an order to the simulation (`Effect::Order`), so nothing outside
//! the simulation writes to the game's state.
//!
//! The crate has no Bevy, so the launcher's check of `--cmds` lines,
//! `kjk commands` and the documentation page read the table without the
//! game.

mod builtin;
pub mod complete;
pub mod help;
pub mod mods;
pub mod page;
#[cfg(feature = "probes")]
pub mod probes;
pub mod words;

use std::fmt;
use std::sync::Arc;

use sim::SimId;
use sim::action::Action;

/// One command of the table.
pub struct Spec {
    /// The command's name, in lower case.
    pub name: &'static str,
    /// The other names the command is accepted by.
    pub aliases: &'static [Alias],
    /// The arguments, in order. Optional ones come last.
    pub args: &'static [Arg],
    /// One plain sentence or two that say what the command does.
    pub help: &'static str,
    /// A line that uses the command.
    pub example: &'static str,
    /// The group `help` lists the command in.
    pub group: Group,
    pub place: Place,
    pub kind: Kind,
    /// What the command asks for. It cannot touch the game.
    pub run: fn(&Parsed, &Facts) -> Result<Vec<Effect>, Refusal>,
}

/// Another name a command is accepted by. A name may be two words
/// (`arena spawn`). `words` are put in front of the typed arguments, so
/// `setstrength 18` runs `attribute strength 18`.
pub struct Alias {
    pub name: &'static str,
    pub words: &'static [&'static str],
}

impl Alias {
    /// A plain other name.
    pub const fn plain(name: &'static str) -> Alias {
        Alias { name, words: &[] }
    }
}

/// One argument of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arg {
    /// The name shown in the usage line, in capitals.
    pub name: &'static str,
    pub kind: ArgKind,
    pub optional: bool,
}

impl Arg {
    pub const fn new(name: &'static str, kind: ArgKind) -> Arg {
        Arg {
            name,
            kind,
            optional: false,
        }
    }

    pub const fn optional(name: &'static str, kind: ArgKind) -> Arg {
        Arg {
            name,
            kind,
            optional: true,
        }
    }
}

/// What an argument may be. Each kind checks a word, converts it and
/// completes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    /// A whole number from `min` to `max`.
    Int { min: i64, max: i64 },
    /// One word.
    Word,
    /// The rest of the line.
    Text,
    /// A creature template (`.utc`), checked against the game's list when
    /// the game has given one.
    Creature,
    /// An item template (`.uti`), checked against the game's list when the
    /// game has given one.
    Item,
    /// A party member: `me`, or a party member's number from 1.
    Who,
    /// An attribute, by its name or its number from 0 (`ABILITIES`).
    Ability,
    /// A skill, by its name or its `skills.2da` row (`SKILLS`).
    Skill,
    /// A class, by its `classes.2da` row or its label.
    Class,
    /// A script, by resref, checked against the game's list when the game
    /// has given one.
    Script,
    /// A vehicle or a set of parts for one, by the id of its record
    /// (`kjk.vehicles:vehicle/courier`), checked against the game's list when the
    /// game has given one. The last word of the id is enough when only one record
    /// has it (`courier`).
    Vehicle,
    /// An AI pilot of vehicles, by the id of its record in the same way.
    Pilot,
    /// A star, a planet, a moon or a station, by the id of its record in the same way. When none has
    /// the name, it is the name of a star system.
    SpacePlace,
    /// One of these words.
    OneOf(&'static [&'static str]),
    /// A command's name.
    CommandName,
}

/// The attributes' names, in the order of the `Ability` order's numbers.
pub const ABILITIES: [&str; 6] = [
    "strength",
    "dexterity",
    "constitution",
    "intelligence",
    "wisdom",
    "charisma",
];

/// The skills' names, in the order of `skills.2da`'s rows. The second name
/// of a pair is also accepted.
pub const SKILLS: [(&str, &str); 8] = [
    ("computer", "computeruse"),
    ("demolitions", "demolitions"),
    ("stealth", "stealth"),
    ("awareness", "awareness"),
    ("persuade", "persuade"),
    ("repair", "repair"),
    ("security", "security"),
    ("treat", "treatinjury"),
];

/// Where a command may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// At the main menu and in a game.
    Anywhere,
    /// Only while a module is loaded.
    Game,
    /// Only at the main menu, outside the co-op lobby.
    Menu,
    /// Only on a level with arena rules: the Debug Mode map and the other
    /// combat test levels. The simulation carries out the arena's orders
    /// only there.
    Arena,
    /// Only in a `--cmds` script. The script queue runs these itself.
    ScriptOnly,
}

/// What a command changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Nothing in the game.
    Local,
    /// The session on this machine.
    Session,
    /// The game's state, through an order to the simulation.
    Cheat,
}

/// The groups `help` lists commands in, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    General,
    Character,
    World,
    Session,
    Script,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::General,
        Group::Character,
        Group::World,
        Group::Session,
        Group::Script,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::General => "General",
            Group::Character => "Character",
            Group::World => "World",
            Group::Session => "Session",
            Group::Script => "Command scripts",
        }
    }
}

/// A checked and converted argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Word(String),
    /// A table row: an attribute's, a skill's or a class's number.
    Row(u8),
    Who(Who),
}

/// A party member as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Me,
    /// The party member's number, from 1 (the player's own body).
    Party(u8),
}

/// A command's arguments, one for each of its spec's `args`, `None` for an
/// optional one not given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed(pub Vec<Option<Value>>);

impl Parsed {
    fn get(&self, at: usize) -> Option<&Value> {
        self.0.get(at).and_then(Option::as_ref)
    }

    /// The number at `at`, 0 when there is none.
    pub fn int(&self, at: usize) -> i64 {
        match self.get(at) {
            Some(Value::Int(n)) => *n,
            _ => 0,
        }
    }

    /// The number at `at` as a byte. The argument's limits keep it in range.
    pub fn byte(&self, at: usize) -> u8 {
        u8::try_from(self.int(at).clamp(0, i64::from(u8::MAX))).unwrap_or(u8::MAX)
    }

    pub fn word(&self, at: usize) -> Option<&str> {
        match self.get(at) {
            Some(Value::Word(word)) => Some(word),
            _ => None,
        }
    }

    pub fn row(&self, at: usize) -> Option<u8> {
        match self.get(at) {
            Some(Value::Row(row)) => Some(*row),
            _ => None,
        }
    }

    /// Whether the argument at `at` was given.
    pub fn given(&self, at: usize) -> bool {
        self.get(at).is_some()
    }

    /// The party member at `at`, the player's own body when none is given.
    pub fn who(&self, at: usize, facts: &Facts) -> Result<SimId, Refusal> {
        let who = match self.get(at) {
            Some(Value::Who(who)) => *who,
            _ => Who::Me,
        };
        match who {
            Who::Me => facts
                .me
                .ok_or_else(|| Refusal::new("No player character in this area.")),
            Who::Party(n) => (usize::from(n).checked_sub(1))
                .and_then(|at| facts.party.get(at).copied())
                .ok_or_else(|| Refusal(format!("No party member #{n}."))),
        }
    }
}

/// A read-only description of the moment, filled by the game before each
/// command. A list the game has not given (`None`) is not checked against.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// A module is loaded and its world is up.
    pub loaded: bool,
    /// The player is at the main menu: no game is loaded or loading, and
    /// the co-op lobby is not open.
    pub menu: bool,
    /// The co-op lobby is open.
    pub lobby: bool,
    /// The level has arena rules.
    pub arena: bool,
    /// The module's name.
    pub module: Option<String>,
    /// Where the player's body stands (game space, metres).
    pub position: Option<[f32; 3]>,
    /// The player's own body.
    pub me: Option<SimId>,
    /// The party, the player's body first.
    pub party: Vec<SimId>,
    /// Every creature template the game knows, in lower case.
    pub creatures: Option<Vec<String>>,
    /// The classes, as `classes.2da` row and label.
    pub classes: Option<Vec<(u8, String)>>,
    /// Every item template the game knows, in lower case.
    pub items: Option<Vec<String>>,
    /// Every script the game can run, by resref, in lower case.
    pub scripts: Option<Vec<String>>,
    /// The ids of the records of all vehicles, and of all sets of parts for them.
    pub vehicles: Option<Vec<String>>,
    /// The ids of the records of all AI pilots of vehicles.
    pub pilots: Option<Vec<String>>,
    /// The ids of the records of all stars, planets, moons and stations.
    pub places: Option<Vec<String>>,
    /// The ids of the records of all star systems to which a ship can jump.
    pub systems: Option<Vec<String>>,
    /// The commands that mods add (`kjkconsole.2da`).
    pub mods: Arc<mods::Table>,
    /// What the player's crosshair is on.
    pub target: Option<SimId>,
    /// Whether the player's own character is currently in god mode.
    pub god: bool,
    /// The party's experience, when a world is up.
    pub xp: Option<i32>,
    /// The experience the party's next level needs, when it is known.
    pub next_level_xp: Option<i32>,
    /// Who may cheat in this session (`sim::cheats::Rule`).
    pub cheats: sim::cheats::Rule,
    /// This player is the host (the first seat). In solo play the player
    /// is the host.
    pub host: bool,
    /// kjk's version text.
    pub version: String,
}

/// What a command asks for, as data.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// An order to the simulation.
    Order(Action),
    /// The arena's `Restore` order for `who`, with the Debug Mode map's
    /// starting character, which only the game can make.
    Restore { who: SimId },
    /// A line in the console's log.
    Print(String),
    /// The console's log emptied.
    ClearLog,
    /// Words for the game's screens, as a script's `ui` words.
    Ui(Vec<String>),
    /// Words for the view's visual effects, as a script's `vfx` words.
    Vfx(Vec<String>),
    /// The ground shaken around a place (`docs/GROUND-SHAKES.md`).
    Shake {
        at: [f32; 3],
        strength: f32,
        reach_m: f32,
        lasts_s: f32,
    },
    /// A game started, loaded or joined, or a module loaded in the game.
    Start(Start),
    /// The saves listed in the console's log.
    Saves,
    /// The mods the game reads listed in the console's log.
    Mods,
    /// What the code of each mod costs (`mods costs`), told by the game that runs the world.
    ModCosts,
    /// The records of vehicles read again from the mods' files, and the game
    /// goes on with them.
    ReloadVehicles,
    /// The player shows which axis of a joystick does what, or asks for it.
    Joystick(Vec<String>),
    /// The player sits down in a seat of a vehicle, or has another camera there.
    Seat(Vec<String>),
}

/// What `Effect::Start` asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// At the main menu, a new solo game in `module` with a quick
    /// character. In a game, `module` loaded for everyone. Either way the
    /// game is marked as cheated (`sim::action::CheatOrder::Warped`).
    Warp {
        module: String,
        arrival: Option<String>,
    },
    /// The Debug Mode map, played alone.
    Sandbox,
    /// The space stage, played alone or hosted for other players (`is_hosted`).
    Space { is_hosted: bool },
    /// The save with this number loaded.
    Load(String),
    /// A co-op lobby for a new game, or for the save with this number.
    Host(Option<String>),
    /// The game hosted at this address joined, as `name` when one is given.
    Join {
        address: String,
        name: Option<String>,
    },
}

/// Why a command did not run, as one plain sentence for the player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

impl Refusal {
    pub fn new(text: &str) -> Refusal {
        Refusal(text.to_string())
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Every command, in the order `help` lists them within a group.
pub fn table() -> &'static [&'static Spec] {
    &builtin::TABLE
}

/// The command named `name` (by its name or any alias), regardless of upper
/// or lower case.
pub fn find(name: &str) -> Option<&'static Spec> {
    let name = name.to_ascii_lowercase();
    table()
        .iter()
        .copied()
        .find(|spec| spec.name == name || spec.aliases.iter().any(|alias| alias.name == name))
}

/// The command a line's words name, and its arguments: the alias's own
/// words, then the rest of the line. A two-word name (`arena spawn`) is
/// tried before a one-word name.
pub fn resolve(words: &[String]) -> Result<(&'static Spec, Vec<String>), Refusal> {
    let Some(first) = words.first() else {
        return Err(Refusal::new(
            "Enter a command, or type \"help\" to list commands.",
        ));
    };
    let first = first.to_ascii_lowercase();
    let two = words
        .get(1)
        .map(|second| format!("{first} {}", second.to_ascii_lowercase()));
    let named = |name: &str| {
        table().iter().copied().find_map(|spec| {
            if spec.name == name {
                return Some((spec, &[][..]));
            }
            (spec.aliases.iter())
                .find(|alias| alias.name == name)
                .map(|alias| (spec, alias.words))
        })
    };
    let (spec, preset, used) = match two.as_deref().and_then(named) {
        Some((spec, preset)) => (spec, preset, 2),
        None => match named(&first) {
            Some((spec, preset)) => (spec, preset, 1),
            None => return Err(unknown(&first, &[])),
        },
    };
    let args = (preset.iter().map(|word| word.to_string()))
        .chain(words.iter().skip(used).cloned())
        .collect();
    Ok((spec, args))
}

/// The refusal for a name that is no command, with the closest built-in or
/// mod command name.
fn unknown(name: &str, tables: &[&mods::Table]) -> Refusal {
    match complete::closest_with(name, tables) {
        Some(close) => Refusal(format!(
            "Unknown command \"{name}\". Did you mean \"{close}\"?"
        )),
        None => Refusal(format!(
            "Unknown command \"{name}\". Type \"help\" to list commands."
        )),
    }
}

/// `args` checked and converted by `spec`'s arguments.
pub fn parse_args(spec: &Spec, args: &[String], facts: &Facts) -> Result<Parsed, Refusal> {
    parse(spec.args, args, facts, &|| help::usage(spec))
}

/// `words` checked and converted by the arguments `args`. `usage` gives
/// the usage line that a refusal shows.
pub(crate) fn parse(
    args: &[Arg],
    words: &[String],
    facts: &Facts,
    usage: &dyn Fn() -> String,
) -> Result<Parsed, Refusal> {
    let mut values = Vec::with_capacity(args.len());
    let mut rest = words.iter();
    for arg in args {
        if matches!(arg.kind, ArgKind::Text | ArgKind::CommandName) {
            let text: Vec<&str> = rest.by_ref().map(String::as_str).collect();
            if text.is_empty() {
                if arg.optional {
                    values.push(None);
                    continue;
                }
                return Err(missing(arg, &usage()));
            }
            let joined = text.join(" ");
            let word = if arg.kind == ArgKind::CommandName {
                joined.to_ascii_lowercase()
            } else {
                joined
            };
            values.push(Some(Value::Word(word)));
            continue;
        }
        let Some(word) = rest.next() else {
            if arg.optional {
                values.push(None);
                continue;
            }
            return Err(missing(arg, &usage()));
        };
        values.push(Some(value(arg, word, facts, usage)?));
    }
    if rest.next().is_some() {
        return Err(Refusal(format!("Too many arguments. Usage: {}", usage())));
    }
    Ok(Parsed(values))
}

fn missing(arg: &Arg, usage: &str) -> Refusal {
    Refusal(format!("Missing {}. Usage: {usage}", arg.name))
}

/// One word checked and converted by its argument's kind.
fn value(
    arg: &Arg,
    word: &str,
    facts: &Facts,
    usage: &dyn Fn() -> String,
) -> Result<Value, Refusal> {
    let lower = word.to_ascii_lowercase();
    // A name's place in its list, or the place typed as a number.
    let listed = |count: usize, at: Option<usize>| {
        at.or_else(|| lower.parse::<usize>().ok().filter(|at| *at < count))
            .and_then(|at| u8::try_from(at).ok())
    };
    let row = |at: Option<u8>, what: &str| {
        at.map(Value::Row)
            .ok_or_else(|| Refusal(format!("Invalid {what} \"{word}\". Usage: {}", usage())))
    };
    match arg.kind {
        ArgKind::Int { min, max } => {
            let Ok(n) = word.parse::<i64>() else {
                return Err(Refusal(format!(
                    "\"{word}\" is not a number. Usage: {}",
                    usage()
                )));
            };
            if !(min..=max).contains(&n) {
                return Err(Refusal(format!(
                    "{} must be between {min} and {max}.",
                    arg.name
                )));
            }
            Ok(Value::Int(n))
        }
        ArgKind::Word | ArgKind::Text => Ok(Value::Word(word.to_string())),
        ArgKind::CommandName => Ok(Value::Word(lower)),
        ArgKind::OneOf(words) if words.contains(&lower.as_str()) => Ok(Value::Word(lower)),
        ArgKind::OneOf(words) => Err(Refusal(format!(
            "{} is one of these words: {}.",
            arg.name,
            words.join(", ")
        ))),
        ArgKind::Creature => match &facts.creatures {
            Some(known) if !known.contains(&lower) => {
                Err(Refusal(format!("Unknown creature template \"{word}\".")))
            }
            _ => Ok(Value::Word(lower)),
        },
        ArgKind::Item => match &facts.items {
            Some(known) if !known.contains(&lower) => {
                Err(Refusal(format!("Unknown item template \"{word}\".")))
            }
            _ => Ok(Value::Word(lower)),
        },
        ArgKind::Script => {
            script_known(&lower, facts)?;
            Ok(Value::Word(lower))
        }
        ArgKind::Vehicle => {
            record_known(&lower, facts.vehicles.as_ref(), "vehicle").map(Value::Word)
        }
        ArgKind::Pilot => record_known(&lower, facts.pilots.as_ref(), "pilot").map(Value::Word),
        ArgKind::SpacePlace => {
            let [places, systems] = [&facts.places, &facts.systems].map(Option::as_ref);
            // A planet can have the same name as its star system.
            let known = match !names_any(&lower, places) && names_any(&lower, systems) {
                true => record_known(&lower, systems, "star system"),
                false => record_known(&lower, places, "place"),
            };
            known.map(Value::Word)
        }
        ArgKind::Who => match lower.as_str() {
            "me" => Ok(Value::Who(Who::Me)),
            _ => match lower.parse::<u8>() {
                Ok(n) if n >= 1 => Ok(Value::Who(Who::Party(n))),
                _ => Err(Refusal(format!(
                    "Invalid party member \"{word}\". Use \"me\" or a slot number starting at 1. Usage: {}",
                    usage()
                ))),
            },
        },
        ArgKind::Ability => row(
            listed(
                ABILITIES.len(),
                ABILITIES.iter().position(|name| *name == lower),
            ),
            "attribute",
        ),
        ArgKind::Skill => row(
            listed(
                SKILLS.len(),
                (SKILLS.iter()).position(|(name, other)| *name == lower || *other == lower),
            ),
            "skill",
        ),
        ArgKind::Class => {
            if let Ok(row) = lower.parse::<u8>() {
                return match &facts.classes {
                    Some(classes) if !classes.iter().any(|(at, _)| *at == row) => {
                        Err(Refusal(format!("Unknown class ID {row}.")))
                    }
                    _ => Ok(Value::Row(row)),
                };
            }
            match &facts.classes {
                None => Ok(Value::Word(lower)),
                Some(classes) => (classes.iter())
                    .find(|(_, label)| label.to_ascii_lowercase() == lower)
                    .map(|(row, _)| Value::Row(*row))
                    .ok_or_else(|| {
                        Refusal(format!(
                            "Unknown class \"{word}\". Use a class name or ID from classes.2da. Usage: {}",
                            usage()
                        ))
                    }),
            }
        }
    }
}

/// The last word of a record's id, which names the record among those of its
/// kind.
pub(crate) fn short_name(id: &str) -> &str {
    id.rsplit_once('/').map_or(id, |(_, short)| short)
}

/// Whether `word` names at least one record of `known`.
fn names_any(word: &str, known: Option<&Vec<String>>) -> bool {
    (known.into_iter().flatten()).any(|id| id == word || short_name(id) == word)
}

/// The id of the record that `word` names. `what` is what the player calls such
/// a record.
fn record_known(word: &str, known: Option<&Vec<String>>, what: &str) -> Result<String, Refusal> {
    let Some(known) = known else {
        return Ok(word.to_string());
    };
    if known.iter().any(|id| id == word) {
        return Ok(word.to_string());
    }
    let mut named = known.iter().filter(|id| short_name(id) == word);
    match (named.next(), named.next()) {
        (Some(id), None) => Ok(id.clone()),
        (Some(first), Some(second)) => Err(Refusal(format!(
            "More than one {what} is called \"{word}\". Use the full name, such as {first} or {second}."
        ))),
        (None, _) => Err(Refusal(format!("Unknown {what} \"{word}\"."))),
    }
}

/// Why `spec` cannot run now, if it cannot.
pub fn place_refusal(spec: &Spec, facts: &Facts) -> Option<Refusal> {
    place_refused(spec.place, facts)
}

/// Why a command that may run at `place` cannot run now, if it cannot.
pub(crate) fn place_refused(place: Place, facts: &Facts) -> Option<Refusal> {
    match place {
        Place::Anywhere => None,
        Place::ScriptOnly => Some(Refusal::new("Only available in --cmds scripts.")),
        Place::Menu if facts.lobby => Some(Refusal::new("Leave the lobby to use this command.")),
        Place::Menu if !facts.menu => Some(Refusal::new("Only available from the main menu.")),
        Place::Menu => None,
        Place::Game | Place::Arena if !facts.loaded && !facts.menu && !facts.lobby => {
            Some(Refusal::new("Wait for the area to finish loading."))
        }
        Place::Game | Place::Arena if !facts.loaded => Some(Refusal::new("Load a game first.")),
        Place::Arena if !facts.arena => Some(Refusal::new(
            "Only available on Debug Mode and combat test maps.",
        )),
        Place::Game | Place::Arena => None,
    }
}

/// Why `spec` cannot run now, including host-only session restrictions on
/// `warp`, `load` and `reloadvehicles` (`help`).
pub fn spec_refusal(spec: &Spec, facts: &Facts) -> Option<Refusal> {
    if matches!(spec.name, "warp" | "load" | "reloadvehicles")
        && let Some(refusal) = builtin::session::host_refusal(facts)
    {
        return Some(refusal);
    }
    place_refusal(spec, facts).or_else(|| cheat_refusal(spec, facts))
}

/// Why a command that changes the game cannot run under the session's
/// cheat rule, if it cannot. A level with arena rules takes every such
/// command. Outside a game the rule is not checked: there such a command
/// (`warp`) starts a game that the player hosts, or says why it cannot.
/// The simulation checks the rule again for every order.
pub fn cheat_refusal(spec: &Spec, facts: &Facts) -> Option<Refusal> {
    kind_refused(spec.kind, facts)
}

/// Why a command of `kind` cannot run under the session's cheat rule, if it
/// cannot (`cheat_refusal`).
pub(crate) fn kind_refused(kind: Kind, facts: &Facts) -> Option<Refusal> {
    if kind != Kind::Cheat || facts.arena || !facts.loaded {
        return None;
    }
    match facts.cheats {
        sim::cheats::Rule::Off => Some(Refusal::new("Cheats are disabled in this game.")),
        sim::cheats::Rule::Host if !facts.host => {
            Some(Refusal::new("Only the host can use cheats in this game."))
        }
        sim::cheats::Rule::Host | sim::cheats::Rule::All => None,
    }
}

/// Whether the game can run the script `resref`, as far as the game has
/// said which scripts there are.
pub(crate) fn script_known(resref: &str, facts: &Facts) -> Result<(), Refusal> {
    match &facts.scripts {
        Some(known) if !known.iter().any(|name| name.eq_ignore_ascii_case(resref)) => {
            Err(Refusal(format!("Script \"{resref}\" not found.")))
        }
        _ => Ok(()),
    }
}

/// The mod command these words name, when no built-in command has the name.
fn mod_command<'a>(words: &[String], table: &'a mods::Table) -> Option<&'a mods::Command> {
    let first = words.first()?;
    resolve(words).is_err().then(|| table.find(first)).flatten()
}

/// One command's words run: looked up, its place and the cheat rule checked,
/// its arguments checked, then its `run`. A name that no built-in command
/// has may name a mod command.
pub fn run(words: &[String], facts: &Facts) -> Result<Vec<Effect>, Refusal> {
    if let Some(command) = mod_command(words, &facts.mods) {
        return mods::run(command, words.get(1..).unwrap_or(&[]), facts);
    }
    let (spec, args) = resolve(words).map_err(|refusal| skipped(words, &[&facts.mods], refusal))?;
    if let Some(refusal) = place_refusal(spec, facts).or_else(|| cheat_refusal(spec, facts)) {
        return Err(refusal);
    }
    let parsed = parse_args(spec, &args, facts)?;
    (spec.run)(&parsed, facts)
}

/// A line run: each of its commands (`words::split`) in turn, with its
/// text and what it asked for.
pub fn run_line(line: &str, facts: &Facts) -> Vec<(String, Result<Vec<Effect>, Refusal>)> {
    words::split(line)
        .into_iter()
        .map(|command| (command.join(" "), run(&command, facts)))
        .collect()
}

/// Whether a line's commands name commands of the table with the right
/// arguments, as far as that is known before the game runs: the launcher's
/// check of `--cmds` lines. Lists of names are not checked, nor where a
/// command may run.
pub fn check(line: &str) -> Result<(), String> {
    check_with(line, &[])
}

/// `check`, where a command may also be one of the mod commands of any of
/// `tables` (one for each game installed).
pub fn check_with(line: &str, tables: &[&mods::Table]) -> Result<(), String> {
    let facts = Facts::default();
    for command in words::split(line) {
        // The games' tables may give one name different arguments: the line
        // passes when it fits either.
        let rest = command.get(1..).unwrap_or(&[]);
        let fits: Vec<Result<Parsed, Refusal>> = (tables.iter())
            .filter_map(|table| mod_command(&command, table))
            .map(|added| parse(&added.args, rest, &facts, &|| mods::usage(added)))
            .collect();
        if fits.iter().any(Result::is_ok) {
            continue;
        }
        if let Some(Err(refusal)) = fits.into_iter().next() {
            return Err(refusal.0);
        }
        let (spec, args) =
            resolve(&command).map_err(|refusal| skipped(&command, tables, refusal).0)?;
        parse_args(spec, &args, &facts).map_err(|refusal| refusal.0)?;
    }
    Ok(())
}

/// The refusal for words that name no command: why a mod's row of that name
/// was skipped, when one was, else a suggestion across built-in and mod
/// commands.
fn skipped(words: &[String], tables: &[&mods::Table], refusal: Refusal) -> Refusal {
    let Some(name) = words.first() else {
        return refusal;
    };
    if let Some(row) = (tables.iter().flat_map(|table| &table.skipped))
        .find(|row| row.label.eq_ignore_ascii_case(name))
    {
        return Refusal(mods::skipped_line(row));
    }
    unknown(&name.to_ascii_lowercase(), tables)
}

/// Whether the command these words name needs a loaded game. The game
/// holds such a line while a module loads, so a line that a script gives
/// early runs once the world is up.
pub fn needs_game(words: &[String]) -> bool {
    resolve(words).is_ok_and(|(spec, _)| matches!(spec.place, Place::Game | Place::Arena))
}

/// Like `needs_game`, also returning `true` for mod commands (which always
/// need a loaded game).
pub fn needs_game_with(words: &[String], mods: &mods::Table) -> bool {
    needs_game(words) || mod_command(words, mods).is_some()
}
