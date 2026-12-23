//! A save's characters: its players, the companions in the party, and
//! those the party table holds away from it.

use sim::combat::sheet::Sheet;
use sim::levels::Career;
use sim::persona::Persona;
use sim::{Kind, Level, PcSlot, Save, SimId};

/// Who a character is in a save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// A player's own character, by its slot: the protagonist's is 0.
    Player(PcSlot),
    /// A companion in the party, its body in the module.
    Companion { npc: u8, id: SimId },
    /// A companion the party table holds, not in the party.
    Away { npc: u8 },
}

impl Who {
    /// The companion's `NPC_*` party number, or `None` for a player.
    pub(crate) fn npc(&self) -> Option<u8> {
        match *self {
            Who::Companion { npc, .. } | Who::Away { npc } => Some(npc),
            Who::Player(_) => None,
        }
    }
}

/// A character as a save holds it: its sheet and its hit and Force points
/// (hundredths, as `combat::Fighter` keeps them).
#[derive(Debug, Clone, PartialEq)]
pub struct Character {
    pub who: Who,
    /// Its template: a companion's; empty for a player.
    pub template: String,
    pub sheet: Sheet,
    pub hp: i32,
    pub fp: i32,
    /// Its classes and their levels, as the scripts' state keeps them
    /// (empty when it keeps none).
    pub career: Career,
    /// A player's head, body, gender and name. A companion has none,
    /// because its look comes from its template.
    pub persona: Option<Persona>,
}

/// The characters of `save`: its players by slot, the party's members in
/// the order they joined, then the companions away from it by number. A
/// member whose sheet neither its body nor `level` gives is left out
/// (`unsheeted`).
pub fn characters(save: &Save, level: Option<&Level>) -> Vec<Character> {
    let mut players: Vec<Character> = save
        .snapshot
        .entities
        .iter()
        .filter_map(|entity| {
            let Kind::Avatar(slot) = entity.kind else {
                return None;
            };
            let sheet = entity.sheet?;
            let (hp, fp) = points(entity.fighter.as_ref(), &sheet);
            Some(Character {
                who: Who::Player(slot),
                template: String::new(),
                sheet,
                hp,
                fp,
                career: career(save, entity.id.0, None, sheet.level),
                persona: sim::persona::of(&save.snapshot.personas, slot).cloned(),
            })
        })
        .collect();
    players.sort_by_key(|character| match character.who {
        Who::Player(slot) => slot.0,
        _ => u8::MAX,
    });
    let party = &save.script.party;
    let members = party.members.iter().filter_map(|&npc| {
        let id = SimId(party.available.get(&npc)?.object?);
        let entity = save.snapshot.get(id)?;
        let sheet = entity.sheet.or_else(|| module_sheet(entity.kind, level))?;
        let (hp, fp) = points(entity.fighter.as_ref(), &sheet);
        Some(Character {
            who: Who::Companion { npc, id },
            template: party.available[&npc].template.clone(),
            sheet,
            hp,
            fp,
            career: career(save, id.0, Some(npc), sheet.level),
            persona: None,
        })
    });
    let away = party
        .available
        .iter()
        .filter(|(npc, _)| !party.members.contains(npc))
        .map(|(&npc, slot)| {
            // Its creature standing in the module (made but not joined) is
            // what joining takes: its body's, as an edit writes it.
            let standing = slot
                .object
                .and_then(|id| save.snapshot.get(SimId(id)))
                .and_then(|entity| {
                    let sheet = entity.sheet.or_else(|| module_sheet(entity.kind, level))?;
                    let (hp, fp) = points(entity.fighter.as_ref(), &sheet);
                    Some((sheet, hp, fp))
                });
            let (sheet, hp, fp) = match (standing, &slot.kept) {
                (Some(standing), _) => standing,
                (None, Some(kept)) => (kept.sheet, kept.hp, kept.fp),
                // As the world makes it: a template without a sheet of
                // its own stands as a commoner (`sim::world::sheet_of`).
                (None, None) => {
                    let sheet = slot
                        .template_facts()
                        .and_then(|facts| facts.sheet)
                        .unwrap_or_else(Sheet::commoner);
                    let (hp, fp) = points(None, &sheet);
                    (sheet, hp, fp)
                }
            };
            Character {
                who: Who::Away { npc },
                template: slot.template.clone(),
                sheet,
                hp,
                fp,
                career: career(
                    save,
                    slot.object
                        .filter(|_| standing.is_some())
                        .or(slot.kept.map(|kept| kept.from))
                        .unwrap_or(u32::MAX),
                    Some(npc),
                    sheet.level,
                ),
                persona: None,
            }
        });
    players.extend(members);
    players.extend(away);
    players
}

/// The members of `save`'s party whose sheet neither their body nor
/// `level` gives (without the level, a creature placed by its module whose
/// equipment never changed), or who have no body: listed only with the
/// save's level (`edit::level_of`), if then.
pub fn unsheeted(save: &Save, level: Option<&Level>) -> Vec<u8> {
    let listed = characters(save, level);
    save.script
        .party
        .members
        .iter()
        .copied()
        .filter(|npc| {
            !listed
                .iter()
                .any(|c| matches!(c.who, Who::Companion { npc: n, .. } if n == *npc))
        })
        .collect()
}

/// `holder`'s classes as the scripts' state keeps them. When it keeps
/// none, companion `npc`'s template's classes with the sheet's `level`
/// (`levels::untaken`), as the level-up screen reads them; empty for a
/// player whose career the save does not record.
pub(crate) fn career(save: &Save, holder: u32, npc: Option<u8>, level: u8) -> Career {
    if let Some(career) = save.script.careers.get(&holder) {
        return career.clone();
    }
    let template = npc
        .and_then(|npc| save.script.party.available.get(&npc))
        .and_then(|slot| slot.template_facts())
        .map(|facts| facts.classes)
        .filter(|classes| !classes.is_empty());
    template.map_or_else(Career::new, |classes| {
        sim::levels::untaken(&classes, level, 0)
    })
}

/// A placed creature's sheet as its module's facts give it.
pub(crate) fn module_sheet(kind: Kind, level: Option<&Level>) -> Option<Sheet> {
    let Kind::Object(_, index) = kind else {
        return None;
    };
    level?.module()?.object(index as usize)?.sheet
}

/// Hit and Force points (hundredths): the fighter's, else full as
/// `Fighter::of` makes them (the bar a stamina pool for one without the
/// Force).
pub(crate) fn points(fighter: Option<&sim::combat::Fighter>, sheet: &Sheet) -> (i32, i32) {
    match fighter {
        Some(fighter) => (fighter.hp, fighter.fp),
        None => (i32::from(sheet.max_hp) * 100, i32::from(sheet.pool()) * 100),
    }
}

/// Who holds `who`'s items in `save` (`Item::holder`): its body's id, or for
/// a companion away with no creature standing, the creature the party
/// table kept it from; none when the save does not keep it.
pub fn holder_of(save: &Save, who: &Who) -> Option<u32> {
    match *who {
        Who::Player(slot) => save
            .snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == Kind::Avatar(slot))
            .map(|entity| entity.id.0),
        Who::Companion { id, .. } => Some(id.0),
        Who::Away { npc } => {
            let slot = save.script.party.available.get(&npc)?;
            slot.object
                .filter(|id| save.snapshot.get(SimId(*id)).is_some())
                .or(slot.kept.map(|kept| kept.from))
        }
    }
}
