//! The sections of `mod.toml` for the parts of a mod that work on the campaign: `[wasm.system]`,
//! `[wasm.actors]`, `[tables.<name>]`, `[encounters.<name>]` and `[session]`.

use mod_abi::campaign::{
    CADENCES, EXPORT_SYSTEM_TICK, EXPORT_TIME_ADVANCE, MOST_CREATURES, MOST_ENCOUNTER_RANGE_M,
    MOST_TABLE_BYTES_OF_MOD, MOST_TABLE_VALUE_BYTES, MOST_TABLES,
};
use mod_abi::interact::{EXPORT_ACTOR_TICK, MOST_ACTOR_COMPONENTS};
use serde::Serialize;
use toml_edit::{DocumentMut, Item, TableLike};

use crate::manifest::WasmSection;

/// The most bytes of the name of a table, an encounter or a handling model.
const MOST_NAME_BYTES: usize = 32;
/// The most bytes of the name of a creature's template.
const MOST_TEMPLATE_BYTES: usize = 16;
/// The most kinds of creatures in one encounter.
const MOST_KINDS: usize = 16;
/// How far from the character the creatures of an encounter can appear without `range_m`.
const RANGE_M: f32 = 10.0;
/// The longest time that a trade can wait for the project's answer, in seconds.
const MOST_APPROVAL_S: i64 = 600;
/// The longest time that a mark for an attack can last, in seconds.
const MOST_MARK_S: i64 = 3600;
/// The most players of one world, as `sim::MAX_SEATS` has it.
const MOST_SEATS: i64 = 64;
/// The longest time between two saves of the host, in minutes.
const MOST_SAVE_MIN: i64 = 1440;
/// The most credits that a character can bring along from another world.
const MOST_BROUGHT: i64 = 1_000_000_000;

/// How a module's system runs (`[wasm.system]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SystemSection {
    /// One of `mod_abi::campaign::CADENCES`.
    pub cadence: String,
    /// Whether it also runs while conversations have stopped the world.
    pub run_in_dialogue: bool,
    /// Whether it hears of skips of the campaign's clock.
    pub on_time_advance: bool,
}

/// What the keys of a table are (`[tables.<name>].key`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum TableKey {
    U64,
    /// A text of at most this many bytes.
    Text(u8),
}

impl TableKey {
    pub const fn most_bytes(self) -> u64 {
        match self {
            Self::U64 => 8,
            Self::Text(most) => most as u64,
        }
    }
}

/// How long the values of a table are (`[tables.<name>].value`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum TableValue {
    /// Every value has exactly this many bytes.
    Fixed(u16),
    /// A value has at most this many bytes.
    Most(u16),
}

impl TableValue {
    pub const fn most_bytes(self) -> u64 {
        match self {
            Self::Fixed(bytes) | Self::Most(bytes) => bytes as u64,
        }
    }
}

/// A campaign table (`[tables.<name>]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TableSection {
    pub name: String,
    pub key: TableKey,
    pub value: TableValue,
    pub max_rows: u32,
    pub schema_version: u32,
}

impl TableSection {
    /// The bytes that the table can have at most.
    pub fn most_bytes(&self) -> u64 {
        u64::from(self.max_rows) * (self.key.most_bytes() + self.value.most_bytes())
    }
}

/// A group of creatures that the mod can bring into an area (`[encounters.<name>]`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EncounterSection {
    pub name: String,
    /// The templates of the creatures, each with a number of creatures.
    pub creatures: Vec<(String, u8)>,
    /// How far from the character they can appear, in metres.
    pub range_m: f32,
}

// `range_m` is a finite number, which `encounters` checks.
impl Eq for EncounterSection {}

/// What a project decides about its sessions (`[session]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct SessionSection {
    /// `[session.belongs_to].credits = "character"`. The character of each player has credits
    /// of its own. Otherwise all players share the credits of the party.
    pub own_credits: bool,
    /// How many seconds a trade of a mod waits for the project's own approver
    /// (`trade_approval_s`). Without it the simulation decides at once.
    pub trade_approval_s: Option<u32>,
    pub clock: ClockRule,
    /// Whose reputation counts for a character of the players (`[session.belongs_to].reputation`).
    pub reputation: ReputationOwner,
    /// How players in different groups stand to each other (`players`).
    pub players: BetweenGroups,
    /// How many seconds a character stays an enemy of the side that it attacked without a reason
    /// (`attack_mark_s`).
    pub attack_mark_s: Option<u32>,
    /// The most players (`seats`).
    pub seats: Option<u32>,
    pub guests: GuestPlays,
    pub items: ReputationOwner,
    pub experience: ReputationOwner,
    pub conversations: Conversations,
    pub pause: PauseRule,
    pub defeat: DefeatRule,
    pub absent: AbsentRule,
    pub new_module: ModuleMoves,
    /// How many minutes pass between two saves of the host (`save_every_min`).
    pub save_every_min: Option<u32>,
    pub newcomers: Option<NewcomerSection>,
    pub helpers: HelperRule,
    /// `agreements = "asked"`. Two players have to accept a duel or a war between them.
    pub needs_consent: bool,
    /// The lowest rank of a member who may take money from the purse of a faction
    /// (`purse_rank`). Without it every trade of a mod may take some.
    pub purse_rank: Option<u32>,
}

impl Default for SessionSection {
    fn default() -> Self {
        Self {
            own_credits: false,
            trade_approval_s: None,
            clock: ClockRule::Free,
            reputation: ReputationOwner::Group,
            players: BetweenGroups::Friends,
            attack_mark_s: None,
            seats: None,
            guests: GuestPlays::Companion,
            items: ReputationOwner::Group,
            experience: ReputationOwner::Group,
            conversations: Conversations::Gather,
            pause: PauseRule::Anyone,
            defeat: DefeatRule::LoadSave,
            absent: AbsentRule::Stays,
            new_module: ModuleMoves::Everybody,
            save_every_min: None,
            newcomers: None,
            helpers: HelperRule::Free,
            needs_consent: true,
            purse_rank: None,
        }
    }
}

/// Whom something of a character of the players belongs to (`[session.belongs_to]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum ReputationOwner {
    #[default]
    Group,
    Character,
    World,
}

/// How players in different groups stand to each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum BetweenGroups {
    #[default]
    Friends,
    Neutral,
    Enemies,
}

/// What a player who joins somebody's world plays (`guests`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum GuestPlays {
    #[default]
    Companion,
    Character,
    Nobody,
}

/// What a conversation of one player does to the others (`conversations`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum Conversations {
    #[default]
    Gather,
    StopPlace,
    Private,
}

/// Who can move the campaign's clock forward by waiting (`clock`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum ClockRule {
    #[default]
    Free,
    Agreed,
    Fixed,
}

/// Who can pause the game (`pause`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum PauseRule {
    #[default]
    Anyone,
    Host,
    Nobody,
}

/// What happens when nobody of a group of players stands any more (`defeat`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum DefeatRule {
    #[default]
    LoadSave,
    SafePlace,
    Script,
}

/// What happens to the character of a player who is away (`absent`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum AbsentRule {
    #[default]
    Stays,
    Disappears,
    SleepsAboard,
    Companion,
}

/// Whom `StartNewModule` moves (`new_module`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum ModuleMoves {
    #[default]
    Everybody,
    Place,
    Group,
}

/// What a character may bring along from another world (`[session.newcomers]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct NewcomerSection {
    pub items: bool,
    /// The most credits that come along (`credits`).
    pub credits: u32,
}

/// What happens when a third character helps a side of a duel or a war (`helpers`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum HelperRule {
    #[default]
    Free,
    Joins,
    Refused,
}

/// The parts of a mod that work on the campaign.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CampaignSections {
    pub system: Option<SystemSection>,
    /// The components whose characters `kjk_actor_tick` wants (`[wasm.actors].components`), each
    /// as its place in the order of `[components.<id>]`.
    pub actors: Vec<u16>,
    /// In the order of their names.
    pub tables: Vec<TableSection>,
    /// In the order of their names.
    pub encounters: Vec<EncounterSection>,
    pub session: Option<SessionSection>,
}

impl CampaignSections {
    /// Reads the sections of a manifest. `wasm` is its `[wasm]` section, and `components` are the
    /// names of its `[components.<id>]` sections in their order.
    pub(crate) fn of(
        doc: &DocumentMut,
        wasm: Option<&WasmSection>,
        has_script: bool,
        components: &[&str],
    ) -> Result<Self, String> {
        let of_wasm = doc.get("wasm").and_then(Item::as_table_like);
        let system = of_wasm.and_then(|wasm| wasm.get("system"));
        let actors = of_wasm.and_then(|wasm| wasm.get("actors"));
        let sections = Self {
            system: system.map(system_section).transpose()?,
            actors: actors.map_or(Ok(Vec::new()), |item| actors_section(item, components))?,
            tables: doc.get("tables").map_or(Ok(Vec::new()), tables)?,
            encounters: doc.get("encounters").map_or(Ok(Vec::new()), encounters)?,
            session: doc.get("session").map(session_section).transpose()?,
        };
        for (section, is_empty) in [
            ("tables", sections.tables.is_empty()),
            ("encounters", sections.encounters.is_empty()),
        ] {
            if !is_empty && wasm.is_none() && !has_script {
                return Err(format!(
                    "mod.toml has `[{section}]`, but the mod has neither a `[wasm]` nor a `[scripts]` section that could use it"
                ));
            }
        }
        sections.check_hooks(wasm)?;
        Ok(sections)
    }

    /// Checks that `[wasm.system]` and `[wasm.actors]` fit together with their hook functions.
    fn check_hooks(&self, wasm: Option<&WasmSection>) -> Result<(), String> {
        let has = |name: &str| {
            wasm.is_some_and(|wasm| wasm.hooks.iter().any(|(export, _)| export == name))
        };
        match (self.actors.is_empty(), has(EXPORT_ACTOR_TICK)) {
            (false, false) => {
                return Err(format!(
                    "mod.toml `[wasm.actors]` needs the hook function `{EXPORT_ACTOR_TICK}`. Add it to `[wasm.hooks]`"
                ));
            }
            (true, true) => {
                return Err(format!(
                    "mod.toml lists the hook function `{EXPORT_ACTOR_TICK}`, but there is no `[wasm.actors]` section. Add one with `components`, the names of the components whose characters it is for"
                ));
            }
            _ => {}
        }
        let Some(system) = &self.system else {
            let unused = [EXPORT_SYSTEM_TICK, EXPORT_TIME_ADVANCE];
            return match unused.into_iter().find(|name| has(name)) {
                Some(name) => Err(format!(
                    "mod.toml lists the hook function `{name}`, but there is no `[wasm.system]` section. Add one with a `cadence`, for example \"hz1\""
                )),
                None => Ok(()),
            };
        };
        let runs = system.cadence != "event_only";
        for (name, is_wanted, key) in [
            (EXPORT_SYSTEM_TICK, runs, "cadence"),
            (
                EXPORT_TIME_ADVANCE,
                system.on_time_advance,
                "on_time_advance",
            ),
        ] {
            match (is_wanted, has(name)) {
                (true, false) => {
                    return Err(format!(
                        "mod.toml `[wasm.system].{key}` needs the hook function `{name}`. Add it to `[wasm.hooks]`"
                    ));
                }
                (false, true) => {
                    return Err(format!(
                        "mod.toml lists the hook function `{name}`, but `[wasm.system].{key}` never calls it"
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The highest `schema_version` of a table.
    pub(crate) fn schema_version(&self) -> u32 {
        let versions = self.tables.iter().map(|table| table.schema_version);
        versions.max().unwrap_or(0)
    }

    /// The bytes that all tables can have at most.
    pub fn table_bytes(&self) -> u64 {
        self.tables.iter().map(TableSection::most_bytes).sum()
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

pub(crate) fn table<'a>(item: &'a Item, section: &str) -> Result<&'a dyn TableLike, String> {
    let table = item.as_table_like();
    table.ok_or_else(|| format!("mod.toml `[{section}]` must be a table"))
}

pub(crate) fn known(of: &dyn TableLike, section: &str, keys: &[&str]) -> Result<(), String> {
    match of.iter().find(|(key, _)| !keys.contains(key)) {
        Some((key, _)) => Err(format!(
            "unknown key `{key}` in `[{section}]`. The keys are {}",
            keys.join(", ")
        )),
        None => Ok(()),
    }
}

pub(crate) fn truth(of: &dyn TableLike, section: &str, key: &str) -> Result<bool, String> {
    let value = of.get(key).map(|value| {
        let value = value.as_bool();
        value.ok_or_else(|| format!("mod.toml `[{section}].{key}` must be true or false"))
    });
    Ok(value.transpose()?.unwrap_or(false))
}

fn number(
    of: &dyn TableLike,
    section: &str,
    key: &str,
    (least, most): (i64, i64),
) -> Result<Option<u32>, String> {
    let Some(value) = of.get(key) else {
        return Ok(None);
    };
    let value = value.as_integer();
    let value = value.filter(|value| (least..=most).contains(value));
    let value = value.and_then(|value| u32::try_from(value).ok());
    let wrong =
        || format!("mod.toml `[{section}].{key}` must be a whole number from {least} to {most}");
    value.map(Some).ok_or_else(wrong)
}

fn word<'a>(
    of: &'a dyn TableLike,
    section: &str,
    key: &str,
    words: &[&str],
) -> Result<Option<&'a str>, String> {
    let Some(value) = of.get(key) else {
        return Ok(None);
    };
    let value = value.as_str().filter(|word| words.contains(word));
    let quoted: Vec<String> = words.iter().map(|word| format!("{word:?}")).collect();
    let wrong = || {
        format!(
            "mod.toml `[{section}].{key}` must be {}",
            quoted.join(" or ")
        )
    };
    value.map(Some).ok_or_else(wrong)
}

fn system_section(item: &Item) -> Result<SystemSection, String> {
    const SECTION: &str = "wasm.system";
    let of = table(item, SECTION)?;
    known(
        of,
        SECTION,
        &["cadence", "run_in_dialogue", "on_time_advance"],
    )?;
    let cadence = word(of, SECTION, "cadence", &CADENCES)?;
    let cadence = cadence.ok_or_else(|| {
        format!("mod.toml `[{SECTION}]` needs `cadence`, which says how often the system runs")
    })?;
    Ok(SystemSection {
        cadence: cadence.to_string(),
        run_in_dialogue: truth(of, SECTION, "run_in_dialogue")?,
        on_time_advance: truth(of, SECTION, "on_time_advance")?,
    })
}

/// `[wasm.actors]`: for which of the mod's components `kjk_actor_tick` runs.
fn actors_section(item: &Item, components: &[&str]) -> Result<Vec<u16>, String> {
    const SECTION: &str = "wasm.actors";
    let of = table(item, SECTION)?;
    known(of, SECTION, &["components"])?;
    let wrong = || {
        format!(
            "mod.toml `[{SECTION}].components` must be a list of 1 to {MOST_ACTOR_COMPONENTS} names of components of the mod"
        )
    };
    let names = of.get("components").and_then(Item::as_array);
    let names = names.ok_or_else(wrong)?;
    if !(1..=MOST_ACTOR_COMPONENTS).contains(&names.len()) {
        return Err(wrong());
    }
    let mut out: Vec<u16> = Vec::new();
    for name in names {
        let name = name.as_str().ok_or_else(wrong)?;
        let nth = components.iter().position(|own| *own == name);
        let nth = nth.and_then(|nth| u16::try_from(nth).ok()).ok_or_else(|| {
            format!(
                "mod.toml `[{SECTION}].components` names `{name}`, but there is no `[components.{name}]` section"
            )
        })?;
        if out.contains(&nth) {
            return Err(format!(
                "mod.toml `[{SECTION}].components` names `{name}` twice"
            ));
        }
        out.push(nth);
    }
    Ok(out)
}

/// The name of a table, an encounter or a handling model.
pub(crate) fn named(name: &str, section: &str) -> Result<String, String> {
    let is_good = (1..=MOST_NAME_BYTES).contains(&name.len())
        && (name.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    match is_good {
        true => Ok(name.to_string()),
        false => Err(format!(
            "mod.toml `[{section}.{name}]` has a wrong name. A name has 1 to {MOST_NAME_BYTES} small letters, digits and underscores"
        )),
    }
}

fn tables(item: &Item) -> Result<Vec<TableSection>, String> {
    let mut out: Vec<TableSection> = Vec::new();
    for (name, item) in table(item, "tables")?.iter() {
        let name = named(name, "tables")?;
        let section = &format!("tables.{name}");
        let of = table(item, section)?;
        known(of, section, &["key", "value", "max_rows", "schema_version"])?;
        let key = match word(of, section, "key", &["u64", "str32", "str64"])? {
            Some("u64") => TableKey::U64,
            Some("str32") => TableKey::Text(32),
            Some("str64") => TableKey::Text(64),
            _ => {
                return Err(format!(
                    "mod.toml `[{section}]` needs `key`, which is \"u64\", \"str32\" or \"str64\""
                ));
            }
        };
        let value = of.get("value").and_then(Item::as_str);
        let value = value.and_then(|value| {
            let (kind, bytes) = value.split_once(':')?;
            let bytes: u16 = bytes.parse().ok()?;
            let bytes = Some(bytes).filter(|bytes| (1..=MOST_TABLE_VALUE_BYTES).contains(bytes))?;
            match kind {
                "fixed" => Some(TableValue::Fixed(bytes)),
                "var" => Some(TableValue::Most(bytes)),
                _ => None,
            }
        });
        let value = value.ok_or_else(|| {
            format!(
                "mod.toml `[{section}].value` must be \"fixed:<bytes>\" for values of one length, or \"var:<bytes>\" for values of at most this length. The number is from 1 to {MOST_TABLE_VALUE_BYTES}"
            )
        })?;
        let max_rows = number(of, section, "max_rows", (1, i64::from(u32::MAX)))?;
        let max_rows = max_rows.ok_or_else(|| {
            format!(
                "mod.toml `[{section}]` needs `max_rows`, the most rows that the table can have"
            )
        })?;
        let schema_version = number(of, section, "schema_version", (0, i64::from(u32::MAX)))?;
        let number = mod_abi::interop::method(&name);
        let same = |other: &&TableSection| mod_abi::interop::method(&other.name) == number;
        if let Some(other) = out.iter().find(same) {
            return Err(format!(
                "mod.toml has the tables `{}` and `{name}`, whose names give the same number. Give one of them another name",
                other.name
            ));
        }
        out.push(TableSection {
            name,
            key,
            value,
            max_rows,
            schema_version: schema_version.unwrap_or(0),
        });
    }
    if out.len() > MOST_TABLES {
        return Err(format!(
            "mod.toml has {} tables, and a mod may have at most {MOST_TABLES}",
            out.len()
        ));
    }
    let bytes: u64 = out.iter().map(TableSection::most_bytes).sum();
    if bytes > MOST_TABLE_BYTES_OF_MOD {
        let largest = out.iter().max_by_key(|table| table.most_bytes());
        let largest = largest.map_or("", |table| table.name.as_str());
        return Err(format!(
            "The tables in mod.toml can have {bytes} bytes together, and a mod may have at most {MOST_TABLE_BYTES_OF_MOD}. A table can have `max_rows` times the longest key and the longest value. The largest one is `[tables.{largest}]`"
        ));
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn encounters(item: &Item) -> Result<Vec<EncounterSection>, String> {
    let mut out = Vec::new();
    for (name, item) in table(item, "encounters")?.iter() {
        let name = named(name, "encounters")?;
        let section = &format!("encounters.{name}");
        let of = table(item, section)?;
        known(of, section, &["creatures", "range_m"])?;
        let creatures = of.get("creatures").and_then(Item::as_table_like);
        let creatures = creatures.ok_or_else(|| {
            format!(
                "mod.toml `[{section}]` needs `creatures`, a table with the templates of the creatures and how many there are of each, for example `creatures = {{ g_kathhound01 = 3 }}`"
            )
        })?;
        let mut kinds: Vec<(String, u8)> = Vec::new();
        for (template, count) in creatures.iter() {
            let is_template = (1..=MOST_TEMPLATE_BYTES).contains(&template.len())
                && (template.bytes()).all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
            let count = count
                .as_integer()
                .filter(|count| (1..=MOST_CREATURES as i64).contains(count));
            let (true, Some(count)) = (is_template, count) else {
                return Err(format!(
                    "mod.toml `[{section}].creatures` has the entry `{template}`. An entry is the name of a creature's template with at most {MOST_TEMPLATE_BYTES} letters, and a number from 1 to {MOST_CREATURES}"
                ));
            };
            kinds.push((template.to_ascii_lowercase(), count as u8));
        }
        let count: usize = kinds.iter().map(|(_, count)| usize::from(*count)).sum();
        if kinds.is_empty() || kinds.len() > MOST_KINDS || count > MOST_CREATURES {
            return Err(format!(
                "mod.toml `[{section}].creatures` has {count} creatures of {} kinds. An encounter has 1 to {MOST_CREATURES} creatures of at most {MOST_KINDS} kinds",
                kinds.len()
            ));
        }
        let range_m = match of.get("range_m") {
            None => RANGE_M,
            Some(value) => {
                let value = value
                    .as_float()
                    .or(value.as_integer().map(|value| value as f64));
                let value = value.map(|value| value as f32);
                let value = value.filter(|value| (1.0..=MOST_ENCOUNTER_RANGE_M).contains(value));
                value.ok_or_else(|| {
                    format!(
                        "mod.toml `[{section}].range_m` must be a number from 1 to {MOST_ENCOUNTER_RANGE_M}"
                    )
                })?
            }
        };
        out.push(EncounterSection {
            name,
            creatures: kinds,
            range_m,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn session_section(item: &Item) -> Result<SessionSection, String> {
    let of = table(item, "session")?;
    let keys = [
        "clock",
        "trade_approval_s",
        "players",
        "attack_mark_s",
        "seats",
        "guests",
        "conversations",
        "pause",
        "defeat",
        "absent",
        "new_module",
        "save_every_min",
        "helpers",
        "agreements",
        "newcomers",
        "purse_rank",
        "belongs_to",
    ];
    known(of, "session", &keys)?;
    let players = ["friends", "neutral", "enemies"];
    let mut section = SessionSection {
        clock: choice(
            of,
            "clock",
            &[
                ("free", ClockRule::Free),
                ("agreed", ClockRule::Agreed),
                ("fixed", ClockRule::Fixed),
            ],
        )?,
        trade_approval_s: number(of, "session", "trade_approval_s", (1, MOST_APPROVAL_S))?,
        players: match word(of, "session", "players", &players)? {
            Some("neutral") => BetweenGroups::Neutral,
            Some("enemies") => BetweenGroups::Enemies,
            _ => BetweenGroups::Friends,
        },
        attack_mark_s: number(of, "session", "attack_mark_s", (1, MOST_MARK_S))?,
        purse_rank: number(of, "session", "purse_rank", (0, i64::from(i16::MAX)))?,
        seats: number(of, "session", "seats", (1, MOST_SEATS))?,
        guests: choice(
            of,
            "guests",
            &[
                ("companion", GuestPlays::Companion),
                ("character", GuestPlays::Character),
                ("nobody", GuestPlays::Nobody),
            ],
        )?,
        conversations: choice(
            of,
            "conversations",
            &[
                ("gather", Conversations::Gather),
                ("stop_place", Conversations::StopPlace),
                ("private", Conversations::Private),
            ],
        )?,
        pause: choice(
            of,
            "pause",
            &[
                ("anyone", PauseRule::Anyone),
                ("host", PauseRule::Host),
                ("nobody", PauseRule::Nobody),
            ],
        )?,
        defeat: choice(
            of,
            "defeat",
            &[
                ("load_save", DefeatRule::LoadSave),
                ("safe_place", DefeatRule::SafePlace),
                ("script", DefeatRule::Script),
            ],
        )?,
        absent: choice(
            of,
            "absent",
            &[
                ("stays", AbsentRule::Stays),
                ("disappears", AbsentRule::Disappears),
                ("sleeps_aboard", AbsentRule::SleepsAboard),
                ("companion", AbsentRule::Companion),
            ],
        )?,
        new_module: choice(
            of,
            "new_module",
            &[
                ("everybody", ModuleMoves::Everybody),
                ("place", ModuleMoves::Place),
                ("group", ModuleMoves::Group),
            ],
        )?,
        save_every_min: number(of, "session", "save_every_min", (1, MOST_SAVE_MIN))?,
        helpers: choice(
            of,
            "helpers",
            &[
                ("free", HelperRule::Free),
                ("joins", HelperRule::Joins),
                ("refused", HelperRule::Refused),
            ],
        )?,
        needs_consent: word(of, "session", "agreements", &["asked", "free"])? != Some("free"),
        newcomers: of.get("newcomers").map(newcomers).transpose()?,
        ..SessionSection::default()
    };
    let Some(owners) = of.get("belongs_to") else {
        return Ok(section);
    };
    const OWNERS: &str = "session.belongs_to";
    let owners = table(owners, OWNERS)?;
    // What the engine can give only to one kind of owner has only that word.
    let kinds: [(&str, &[&str]); 5] = [
        ("credits", &["group", "character"]),
        ("items", &["group", "character"]),
        ("experience", &["group", "character"]),
        ("reputation", &["group", "character", "world"]),
        ("quests", &["world"]),
    ];
    known(owners, OWNERS, &kinds.map(|(key, _)| key))?;
    for (key, words) in kinds {
        let owner = word(owners, OWNERS, key, words)?;
        section.own_credits |= key == "credits" && owner == Some("character");
        let owner = match owner {
            Some("character") => ReputationOwner::Character,
            Some("world") => ReputationOwner::World,
            _ => ReputationOwner::Group,
        };
        match key {
            "reputation" => section.reputation = owner,
            "items" => section.items = owner,
            "experience" => section.experience = owner,
            _ => {}
        }
    }
    Ok(section)
}

/// The value of a key of `[session]` that is one of some words. Without the key it is the default.
fn choice<T: Copy + Default>(
    of: &dyn TableLike,
    key: &str,
    values: &[(&str, T)],
) -> Result<T, String> {
    let words: Vec<&str> = values.iter().map(|(word, _)| *word).collect();
    let said = word(of, "session", key, &words)?;
    let found = values.iter().find(|(word, _)| Some(*word) == said);
    Ok(found.map_or_else(T::default, |(_, value)| *value))
}

fn newcomers(item: &Item) -> Result<NewcomerSection, String> {
    const SECTION: &str = "session.newcomers";
    let of = table(item, SECTION)?;
    known(of, SECTION, &["items", "credits"])?;
    Ok(NewcomerSection {
        items: truth(of, SECTION, "items")?,
        credits: number(of, SECTION, "credits", (0, MOST_BROUGHT))?.unwrap_or(0),
    })
}
