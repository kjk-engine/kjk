//! The factions of kjk and of mods: their records and the catalog of them.
//!
//! A faction is a group that characters can be members of. It has ranks, it thinks something of
//! other factions, and it remembers the fame and the infamy of characters. The campaign keeps who
//! is a member and what the factions remember (`sim::script::factions`).

pub mod records;

use std::collections::BTreeMap;

use record_types::{CatalogError, FieldError, FromRecord, Value};
use sim_core::InternId;
use sim_core::faction::{MOST_RELATION, MOST_REPUTATION, Reputation};

use records::{FactionRecord, RankRecord};

/// A faction with its record.
#[derive(Debug, Clone, PartialEq)]
pub struct FactionDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: FactionRecord,
    /// What it thinks of others when nothing happened yet.
    defaults: BTreeMap<InternId, i16>,
}

impl FactionDef {
    /// What the faction thinks of the faction `other` when nothing happened yet. `None` when its
    /// record does not say it.
    pub fn default_relation(&self, other: InternId) -> Option<i16> {
        self.defaults.get(&other).copied()
    }

    /// The rank with the number `rank`, with its name in the record.
    pub fn rank(&self, rank: i16) -> Option<(&str, &RankRecord)> {
        let mut ranks = self.record.ranks.iter();
        let (name, rank) = ranks.find(|(_, of)| of.rank == i32::from(rank))?;
        Some((name, rank))
    }

    /// Whether the faction attacks somebody with this reputation on sight.
    pub fn attacks(&self, reputation: Reputation) -> bool {
        let is_enough = |least: u16| reputation.infamy >= least;
        reputation.infamy > reputation.fame && self.record.attack_at_infamy.is_some_and(is_enough)
    }

    /// Whether the faction is a friend of somebody with this reputation.
    pub fn welcomes(&self, reputation: Reputation) -> bool {
        let is_enough = |least: u16| reputation.fame >= least;
        !self.attacks(reputation) && self.record.friendly_at_fame.is_some_and(is_enough)
    }
}

impl RankRecord {
    /// Whether somebody with this reputation can have the rank.
    pub fn allows(&self, reputation: Reputation) -> bool {
        reputation.fame >= self.min_fame
            && self.max_infamy.is_none_or(|most| reputation.infamy <= most)
    }
}

/// The factions of a game, by the numbers of their records.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FactionCatalog {
    factions: BTreeMap<InternId, FactionDef>,
    /// The factions that stand for a row of the game's own table, by the row.
    rows: BTreeMap<u8, InternId>,
}

impl FactionCatalog {
    /// Makes the catalog from the records of the kind `faction`, each with its id. The error has
    /// everything that is wrong.
    pub fn build<'a>(
        records: impl IntoIterator<Item = (&'a str, &'a Value)>,
    ) -> Result<Self, Vec<CatalogError>> {
        let mut all = Self::default();
        let mut errors = Vec::new();
        for (name, value) in records {
            let mut fault = |field| {
                errors.push(CatalogError {
                    record: name.to_string(),
                    field,
                });
            };
            let record = match FactionRecord::read(value, "") {
                Ok(record) => record,
                Err(field) => {
                    fault(field);
                    continue;
                }
            };
            let id = InternId::of(name);
            if let Some(other) = all.factions.get(&id) {
                let says = format!(
                    "its name gets the same number as `{}`. Give it another name",
                    other.name
                );
                fault(FieldError::new("", says));
                continue;
            }
            if let Some(row) = record.game_faction
                && let Some(other) = all.rows.insert(row, id)
            {
                let says = format!(
                    "the faction `{}` stands for the row {row} already",
                    all.factions[&other].name
                );
                fault(FieldError::new("game_faction", says));
            }
            let mut defaults = BTreeMap::new();
            for (other, relation) in &record.default_relations {
                defaults.insert(InternId::of(other), *relation);
            }
            check(&record).into_iter().for_each(&mut fault);
            let name = name.to_string();
            all.factions.insert(
                id,
                FactionDef {
                    id,
                    name,
                    record,
                    defaults,
                },
            );
        }
        for of in all.factions.values() {
            for other in of.record.default_relations.keys() {
                if !all.factions.contains_key(&InternId::of(other)) {
                    errors.push(CatalogError {
                        record: of.name.clone(),
                        field: FieldError::new(
                            record_types::join("default_relations", other),
                            "there is no faction with this id",
                        ),
                    });
                }
            }
        }
        if errors.is_empty() {
            Ok(all)
        } else {
            errors.sort_by(|a, b| a.record.cmp(&b.record));
            Err(errors)
        }
    }

    pub fn get(&self, id: InternId) -> Option<&FactionDef> {
        self.factions.get(&id)
    }

    /// Whether the faction with this id exists, and with a name of a rank whether it has this
    /// rank.
    pub fn has(&self, faction: &str, rank: Option<&str>) -> bool {
        let of = self.get(InternId::of(faction));
        of.is_some_and(|of| rank.is_none_or(|rank| of.record.ranks.contains_key(rank)))
    }

    /// Every faction, by its number.
    pub fn iter(&self) -> impl Iterator<Item = &FactionDef> {
        self.factions.values()
    }

    /// The factions that stand for a row of the game's own table, each with the row.
    pub fn of_game(&self) -> impl Iterator<Item = (u8, &FactionDef)> {
        self.rows.iter().map(|(row, id)| (*row, &self.factions[id]))
    }

    pub fn is_empty(&self) -> bool {
        self.factions.is_empty()
    }
}

/// What is wrong with a record that can be read.
fn check(record: &FactionRecord) -> Vec<FieldError> {
    let mut faults = Vec::new();
    let reputations = [
        ("attack_at_infamy", record.attack_at_infamy),
        ("friendly_at_fame", record.friendly_at_fame),
    ];
    for (field, value) in reputations {
        if value.is_some_and(|value| value == 0 || value > MOST_REPUTATION) {
            let says = format!("it has to be from 1 to {MOST_REPUTATION}");
            faults.push(FieldError::new(field, says));
        }
    }
    if record.infamy_decay_per_day > MOST_REPUTATION {
        let says = format!("it has to be from 0 to {MOST_REPUTATION}");
        faults.push(FieldError::new("infamy_decay_per_day", says));
    }
    for (other, relation) in &record.default_relations {
        if !(-MOST_RELATION..=MOST_RELATION).contains(relation) {
            let says = format!("it has to be from -{MOST_RELATION} to {MOST_RELATION}");
            let field = record_types::join("default_relations", other);
            faults.push(FieldError::new(field, says));
        }
    }
    let mut numbers: BTreeMap<i32, &str> = BTreeMap::new();
    for (name, rank) in &record.ranks {
        let of = |field: &str| format!("ranks.{name}.{field}");
        if i16::try_from(rank.rank).is_err() {
            faults.push(FieldError::new(
                of("rank"),
                "it has to be from -32768 to 32767",
            ));
        }
        if let Some(other) = numbers.insert(rank.rank, name) {
            let says = format!("the rank `{other}` has the same number");
            faults.push(FieldError::new(of("rank"), says));
        }
        let limits = [
            ("min_fame", Some(rank.min_fame)),
            ("max_infamy", rank.max_infamy),
        ];
        for (field, value) in limits {
            if value.is_some_and(|value| value > MOST_REPUTATION) {
                let says = format!("it has to be from 0 to {MOST_REPUTATION}");
                faults.push(FieldError::new(of(field), says));
            }
        }
    }
    faults
}
