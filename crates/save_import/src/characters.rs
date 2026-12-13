//! The player character, the companions and TSL's puppets into the story's
//! party, with the items each holds.

use std::collections::BTreeMap;

use fmt_odyssey::gff::GffStruct;
use fmt_odyssey::save::{Creature, Locals, Numbered, PartyTable, SaveGame};
use rules::rows::Table;
use saves::story::{CreatureFlags, Flag, StoryCharacter, StoryItem, StoryPuppet};

use crate::install::{CreatureTemplate, Install};
use crate::items::{Items, clamp, text};
use crate::report::{Fact, Report};
use crate::templates::{self, Kin};

/// The story's locals of `locals`, as kjk keeps them for `install`'s game:
/// each set boolean as 1 and each number as its byte, within the slots the
/// game keeps.
pub(crate) fn story_locals(locals: &Locals, install: &Install) -> saves::story::Locals {
    let book = rules::RuleBook::defaults();
    let slots = &book.scripts.locals;
    let (booleans, numbers) = if install.is_tsl() {
        (slots.tsl_booleans, slots.tsl_numbers)
    } else {
        (slots.k1_booleans, slots.k1_numbers)
    };
    let within =
        |index: usize, slots| i64::try_from(index).is_ok_and(|index| index < i64::from(slots));
    let booleans = locals
        .set_booleans()
        .into_iter()
        .filter(|&index| within(index, booleans))
        .map(|index| (0u8, index as u32, 1));
    let numbers = locals
        .numbers
        .iter()
        .enumerate()
        .filter(|&(index, &value)| value != 0 && within(index, numbers))
        .map(|(index, &value)| (1u8, index as u32, i32::from(value)));
    booleans.chain(numbers).collect()
}

/// The ids of the items `creature` wears and carries.
fn item_ids(creature: &Creature) -> Vec<u32> {
    let worn = creature.equipped.iter().map(|worn| &worn.item);
    worn.chain(&creature.items)
        .filter_map(|item| item.raw.uint("ObjectId"))
        .collect()
}

/// How many of `creature`'s effects do not come back by themselves: those
/// neither of its own items nor innate.
pub(crate) fn dropped_effects(creature: &Creature) -> usize {
    let items = item_ids(creature);
    creature
        .raw
        .list("EffectList")
        .iter()
        .filter(|effect| {
            let own_item = effect
                .uint("CreatorId")
                .is_some_and(|creator| items.contains(&creator));
            // The duration kind is the subtype's lowest three bits: 3 is an
            // equipped item's effect, 4 an innate one.
            let kind = effect.int("SubType").unwrap_or(0) & 7;
            !own_item && kind != 3 && kind != 4
        })
        .count()
}

/// Whether `creature` was in a combat round when the game saved.
pub(crate) fn in_combat(creature: &GffStruct) -> bool {
    creature
        .child("CombatRoundData")
        .and_then(|round| round.int("RoundStarted"))
        == Some(1)
}

/// The classes `creature` took, in the order taken: the order of their
/// first level in `LvlStatList`, with the classes it has no record of first.
fn classes(
    creature: &GffStruct,
    install: &Install,
    who: &str,
    report: &mut Report,
) -> Vec<(u8, u8)> {
    let taken: Vec<i64> = creature
        .list("LvlStatList")
        .iter()
        .filter_map(|level| level.int("LvlStatClass"))
        .collect();
    let mut classes: Vec<(i64, i64)> = creature
        .list("ClassList")
        .iter()
        .filter_map(|class| Some((class.int("Class")?, class.int("ClassLevel")?)))
        .collect();
    classes.sort_by_key(|(class, _)| taken.iter().position(|taken| taken == class));
    classes
        .into_iter()
        .filter_map(|(class, levels)| {
            let row = u8::try_from(class).ok().filter(|row| {
                install.tables.classes == 0 || usize::from(*row) < install.tables.classes
            });
            if row.is_none() {
                report.push(Fact::MissingRow {
                    table: "classes",
                    row: class,
                    of: who.to_string(),
                });
            }
            Some((row?, levels.clamp(0, i64::from(u8::MAX)) as u8))
        })
        .collect()
}

/// The canonical rows of `rows`, install rows of `table`; a row kjk does
/// not know is reported and left out.
fn canonical(
    rows: impl Iterator<Item = i64>,
    table: Table,
    install: &Install,
    who: &str,
    report: &mut Report,
) -> Vec<u16> {
    let map = install.rows.get(table);
    let mut out: Vec<u16> = rows
        .filter_map(|row| {
            let found = u16::try_from(row).ok().and_then(|row| map.canonical(row));
            if found.is_none() {
                report.push(Fact::MissingRow {
                    table: table.name().trim_end_matches(".2da"),
                    row,
                    of: who.to_string(),
                });
            }
            found
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A row number of a table with `rows` rows (none known: 0), as the story
/// keeps it; a row the install lacks is reported and becomes 0.
fn row_of(
    value: Option<i64>,
    rows: usize,
    table: &'static str,
    who: &str,
    report: &mut Report,
) -> u16 {
    let Some(value) = value else {
        return 0;
    };
    match u16::try_from(value) {
        Ok(row) if rows == 0 || usize::from(row) < rows => row,
        _ => {
            report.push(Fact::MissingRow {
                table,
                row: value,
                of: who.to_string(),
            });
            0
        }
    }
}

/// What a story keeps of `creature`'s sheet, its points and its locals.
/// `who` names it in the report.
pub(crate) fn character(
    creature: &Creature,
    install: &Install,
    who: &str,
    report: &mut Report,
) -> StoryCharacter {
    let raw = &creature.raw;
    // `label` is the field, and `words` name it for the report.
    let byte = |label: &str, words: &str, report: &mut Report| {
        clamp(
            report,
            || format!("{words} of {who}"),
            raw.int(label).unwrap_or(0),
            0,
            255,
        ) as u8
    };
    let classes = classes(raw, install, who, report);
    let level = classes
        .iter()
        .map(|&(_, levels)| u32::from(levels))
        .sum::<u32>();
    let abilities = [
        ("Str", "The strength"),
        ("Dex", "The dexterity"),
        ("Con", "The constitution"),
        ("Int", "The intelligence"),
        ("Wis", "The wisdom"),
        ("Cha", "The charisma"),
    ]
    .map(|(label, words)| byte(label, words, report));
    let mut skills = [0u8; 8];
    for (rank, skill) in skills.iter_mut().zip(raw.list("SkillList")) {
        *rank = clamp(
            report,
            || format!("A skill rank of {who}"),
            skill.int("Rank").unwrap_or(0),
            0,
            255,
        ) as u8;
    }
    let feats = canonical(
        raw.list("FeatList")
            .iter()
            .filter_map(|feat| feat.int("Feat")),
        Table::Feats,
        install,
        who,
        report,
    );
    let powers = canonical(
        raw.list("ClassList")
            .iter()
            .flat_map(|class| class.list("KnownList0"))
            .filter_map(|power| power.int("Spell")),
        Table::Spells,
        install,
        who,
        report,
    );
    let max_fp = creature.force_points.max;
    let fp = if max_fp <= 0 {
        0
    } else {
        creature.current_fp()
    };
    StoryCharacter {
        appearance: row_of(
            raw.int("Appearance_Type"),
            install.tables.appearances,
            "appearance",
            who,
            report,
        ),
        gender: byte("Gender", "The gender", report),
        portrait: row_of(
            raw.int("PortraitId"),
            install.tables.portraits,
            "portraits",
            who,
            report,
        ),
        level: level.min(255) as u8,
        classes,
        abilities,
        skills,
        feats,
        powers,
        max_hp: clamp(
            report,
            || format!("The maximum hit points of {who}"),
            creature.hit_points.max,
            0,
            i64::from(u16::MAX),
        ) as u16,
        hp: clamp(
            report,
            || format!("The hit points of {who}"),
            creature.current_hp(),
            -i64::from(u16::MAX),
            i64::from(u16::MAX),
        ) as i32
            * 100,
        max_fp: clamp(
            report,
            || format!("The maximum Force points of {who}"),
            max_fp,
            0,
            i64::from(u16::MAX),
        ) as u16,
        fp: clamp(
            report,
            || format!("The Force points of {who}"),
            fp,
            -i64::from(u16::MAX),
            i64::from(u16::MAX),
        ) as i32
            * 100,
        alignment: clamp(
            report,
            || format!("The alignment of {who}"),
            raw.int("GoodEvil").unwrap_or(50),
            0,
            100,
        ) as u8,
        locals: story_locals(&creature.locals, install),
        unspent: clamp(
            report,
            || format!("The unspent skill points of {who}"),
            raw.int("SkillPoints").unwrap_or(0),
            0,
            255,
        ) as u8,
        ..StoryCharacter::default()
    }
}

/// The player character's name: its first and last names, else the party
/// table's.
fn player_name(player: &Creature, party: &PartyTable) -> String {
    let names: Vec<String> = [player.first_name.as_ref(), player.last_name.as_ref()]
        .into_iter()
        .filter_map(text)
        .collect();
    if names.is_empty() {
        party.pc_name.clone().unwrap_or(String::new())
    } else {
        names.join(" ")
    }
}

/// The party as a story keeps it.
pub(crate) struct Party {
    pub characters: Vec<StoryCharacter>,
    pub items: BTreeMap<String, Vec<StoryItem>>,
    pub leader: String,
    pub switched: Option<u8>,
    pub switched_xp: Option<i32>,
    pub puppets: Vec<StoryPuppet>,
    /// The tags of the party's creatures, lowercase, which the matching of
    /// the module the party is in leaves alone. The puppets in the party
    /// are among them.
    pub tags: Vec<String>,
    /// The tags of every companion and puppet available, lowercase. kjk
    /// makes those that are not in the party itself, so the import never
    /// makes them as objects that scripts made.
    pub companions: Vec<String>,
    /// How many effects were dropped, and whether anyone was in combat.
    pub effects: usize,
    pub combat: bool,
}

impl Party {
    /// Keeps the items `creature` wears and carries under holder `label`.
    fn hold(&mut self, label: String, creature: &Creature, items: &mut Items, report: &mut Report) {
        let held = items.held(&creature.equipped, &creature.items, report);
        if !held.is_empty() {
            self.items.insert(label, held);
        }
    }
}

/// A creature's XP.
fn experience(creature: &Creature) -> i32 {
    creature
        .raw
        .int("Experience")
        .unwrap_or(0)
        .clamp(0, i64::from(i32::MAX)) as i32
}

/// The saved creature of companion `number`, or why there is none.
fn companion_file(numbered: &[Numbered], number: u8) -> Result<&Creature, String> {
    match numbered
        .iter()
        .find(|file| file.number == u32::from(number))
    {
        Some(Numbered {
            creature: Ok(creature),
            ..
        }) => Ok(creature),
        Some(Numbered {
            creature: Err(error),
            ..
        }) => Err(format!(
            "the save's file of this character does not read ({error})"
        )),
        None => Err("the save has no file of this character".to_string()),
    }
}

/// Why a companion or puppet is left out when no template of the install
/// has its tag, as the end of a sentence.
fn no_template(creature: &Creature) -> String {
    format!(
        "kjk's install has no character with the tag of this one ({})",
        creature.tag
    )
}

/// What the report calls the companion or puppet `creature`, whose
/// template is `template`: its name in the save, else its template's.
fn named(install: &Install, creature: &Creature, template: &CreatureTemplate) -> Option<String> {
    install
        .creature_name(creature)
        .or_else(|| (!template.name.is_empty()).then(|| template.name.clone()))
}

/// The party of `party`, `game`'s companions and puppets, with `player`
/// as the player character and `controlled` as the companion in control's
/// live body. `visited` lists the modules the save has visited.
#[allow(clippy::too_many_arguments)]
pub(crate) fn party(
    party: &PartyTable,
    game: &SaveGame,
    player: &Creature,
    controlled: Option<&Creature>,
    install: &Install,
    items: &mut Items,
    visited: &[String],
    report: &mut Report,
) -> Party {
    let switched = u8::try_from(party.controlled_npc).ok();
    let members: Vec<u8> = party
        .members
        .iter()
        .filter_map(|member| u8::try_from(member.id).ok())
        .collect();
    let leading = party
        .members
        .iter()
        .find(|member| member.leader)
        .and_then(|member| u8::try_from(member.id).ok());
    let mut out = Party {
        characters: Vec::new(),
        items: BTreeMap::new(),
        leader: "player0".to_string(),
        switched: None,
        switched_xp: None,
        puppets: Vec::new(),
        tags: vec![player.tag.to_ascii_lowercase()],
        companions: Vec::new(),
        effects: dropped_effects(player),
        combat: in_combat(&player.raw),
    };
    let mut player_character = StoryCharacter {
        seat: Some(0),
        member: true,
        name: player_name(player, party),
        xp: experience(player),
        // No template places the player's character, so every flag it
        // starts with is the same as on a creature no template sets.
        flags: crate::flags::changed(&player.raw, CreatureFlags::default()),
        ..character(player, install, "your character", report)
    };
    out.hold("player0".to_string(), player, items, report);
    let mut companions = 0;
    for (number, availability) in party.available_npcs.iter().enumerate() {
        let Ok(number) = u8::try_from(number) else {
            continue;
        };
        if !availability.available {
            continue;
        }
        let file = if switched == Some(number) {
            controlled.ok_or(
                "you were playing as this companion, and the save has no record of this companion in the area"
                    .to_string(),
            )
        } else {
            companion_file(&game.companions, number)
        };
        let creature = match file {
            Ok(creature) => creature,
            Err(why) => {
                report.push(Fact::CompanionLeftOut {
                    npc: number,
                    tag: String::new(),
                    why,
                });
                continue;
            }
        };
        if let Some(name) = install.creature_name(creature) {
            report.names.companions.insert(number, name);
        }
        let Some((template, kin)) = templates::companion(install, creature, visited) else {
            report.push(Fact::CompanionLeftOut {
                npc: number,
                tag: creature.tag.clone(),
                why: no_template(creature),
            });
            continue;
        };
        if let Some(name) = named(install, creature, &template) {
            report.names.companions.insert(number, name);
        }
        if kin == Kin::TagOnly {
            report.push(Fact::CompanionTemplate {
                npc: number,
                tag: creature.tag.clone(),
                template: template.template.clone(),
            });
        }
        if let Some(module) = &template.module {
            report.push(Fact::CompanionModuleTemplate {
                npc: number,
                template: template.template.clone(),
                module: module.clone(),
            });
        }
        let who = report.names.companion(number);
        // A companion in play keeps every flag. kjk keeps only the flags of
        // the sheet for a companion away from the party.
        let in_play = members.contains(&number) || switched == Some(number);
        let flags = crate::flags::changed(&creature.raw, template.flags);
        let influence = party
            .influence
            .as_ref()
            .and_then(|influence| influence.get(usize::from(number)))
            .filter(|&&value| value >= 0)
            .map(|&value| clamp(report, || format!("The influence of {who}"), value, 0, 100) as u8);
        let character = StoryCharacter {
            npc: Some(number),
            template: template.template.clone(),
            member: members.contains(&number),
            leader: leading == Some(number),
            influence,
            base: install
                .is_tsl()
                .then(|| creature.raw.int("BaseCNPCAlignmen"))
                .flatten()
                .map(|value| {
                    clamp(
                        report,
                        || format!("The base alignment of {who}"),
                        value,
                        0,
                        100,
                    ) as u8
                }),
            ai_style: creature
                .raw
                .int("AIState")
                .and_then(|style| i32::try_from(style).ok()),
            flags: if in_play {
                flags
            } else {
                flags.only(Flag::on_sheet)
            },
            // A story keeps the name, looks and portrait of a player only. A
            // companion is made with those of its template.
            name: String::new(),
            appearance: 0,
            gender: 0,
            portrait: 0,
            ..character(creature, install, &who, report)
        };
        let missing = install
            .classes
            .companion_missing(number, character.level, |feat| {
                character.feats.contains(&feat)
            });
        if !missing.is_empty() {
            report.push(Fact::CompanionFeats {
                npc: number,
                level: character.level,
                feats: missing
                    .iter()
                    .map(|&feat| install.feat_name(feat))
                    .collect(),
            });
        }
        if character.leader {
            out.leader = format!("npc{number}");
        }
        if switched == Some(number) {
            out.switched = Some(number);
            // The party's XP while a companion is in control is the
            // companion's. The player character's own comes back to it
            // when the player plays it again.
            out.switched_xp = Some(player_character.xp);
            player_character.xp = experience(creature);
        }
        out.companions.push(creature.tag.to_ascii_lowercase());
        if character.member || switched == Some(number) {
            out.tags.push(creature.tag.to_ascii_lowercase());
            out.effects += dropped_effects(creature);
            out.combat |= in_combat(&creature.raw);
        }
        out.hold(format!("npc{number}"), creature, items, report);
        out.characters.push(character);
        companions += 1;
    }
    player_character.leader = out.leader == "player0";
    out.characters.insert(0, player_character);
    let npcs = |member: bool| -> Vec<u8> {
        out.characters
            .iter()
            .filter(|character| !member || character.member)
            .filter_map(|character| character.npc)
            .collect()
    };
    report.push(Fact::Companions {
        available: npcs(false),
        members: npcs(true),
    });
    if companions > 0 {
        report.push(Fact::CompanionXp);
    }
    out.puppets = puppets(party, game, install, visited, report);
    for puppet in &out.puppets {
        let Ok(creature) = companion_file(&game.puppets, puppet.number) else {
            continue;
        };
        let tag = creature.tag.to_ascii_lowercase();
        if puppet.joined {
            out.tags.push(tag.clone());
        }
        out.companions.push(tag);
    }
    out
}

/// TSL's puppets: each available one's template, the companion it is
/// assigned to and whether it is in the party.
fn puppets(
    party: &PartyTable,
    game: &SaveGame,
    install: &Install,
    visited: &[String],
    report: &mut Report,
) -> Vec<StoryPuppet> {
    let owner_of = |puppet: u8| {
        game.companions.iter().find_map(|file| {
            let creature = file.creature.as_ref().ok()?;
            let available = party
                .available_npcs
                .get(usize::try_from(file.number).ok()?)
                .is_some_and(|availability| availability.available);
            (available && creature.raw.int("AssignedPup") == Some(i64::from(puppet)))
                .then(|| u8::try_from(file.number).ok())
                .flatten()
        })
    };
    let mut out = Vec::new();
    for (number, availability) in party.available_puppets.iter().enumerate() {
        let Ok(number) = u8::try_from(number) else {
            continue;
        };
        if !availability.available {
            continue;
        }
        let creature = match companion_file(&game.puppets, number) {
            Ok(creature) => creature,
            Err(why) => {
                report.push(Fact::PuppetLeftOut { number, why });
                continue;
            }
        };
        if let Some(name) = install.creature_name(creature) {
            report.names.puppets.insert(number, name);
        }
        let Some((template, _)) = templates::companion(install, creature, visited) else {
            report.push(Fact::PuppetLeftOut {
                number,
                why: no_template(creature),
            });
            continue;
        };
        if let Some(name) = named(install, creature, &template) {
            report.names.puppets.insert(number, name);
        }
        out.push(StoryPuppet {
            number,
            template: template.template,
            owner: owner_of(number),
            joined: party.puppets.contains(&i64::from(number)),
        });
    }
    out
}
