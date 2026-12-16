//! `kjk combat bosses sheets`: the boss benchmarks as a document
//! (`docs/BOSS-BENCHMARKS.md`). Every number comes from the benchmark files
//! and from the sheets the game makes of them (`party::restore`), and
//! every row and template is named from the game's install (`names`).

use std::fmt::Write as _;

use sim::combat::effects;
use sim::combat::sheet::Ability;

use super::names::{self, ABILITIES, Names};
use super::party::{self, Benchmark, Member, Restored};
use crate::levels::Installers;

/// The document's opening, before the fights.
const OPENING: &str = "# Boss fight benchmarks

This document lists the party of four playtest saves, each taken just before a boss fight. They are the benchmark for playtesting the Force rules and the companion and enemy AI. The fights are Darth Malak in KOTOR 1, and Darth Nihilus, Darth Sion and Darth Traya in KOTOR 2.

The command `kjk combat bosses sheets --out docs/BOSS-BENCHMARKS.md` writes this document from the files in `data/benchmarks/bosses`. Do not edit it by hand. The names come from the game installs on the machine that ran the command. The numbers in the second column of each table come from the sheet the game makes of the character when it restores the party in the boss's module, with everything the character wears.

## How to read the numbers

- The files keep hit points and Force points in hundredths of a point (`hp`, `fp`). This document shows them in whole points.
- `max_hp` and `max_fp` in the files are the character's own sheet values. `max_fp` is the Force dice its levels rolled. It is not the character's most Force points.
- A Force user's most Force points are worked out each time the game asks for them (`Sheet::force_points`). They are `max_fp`, plus the Wisdom modifier for each level, plus in KOTOR 1 the Charisma modifier for each level as well, plus KOTOR 2's bonus Force points. They are never fewer than the character's level. So a file's `fp` can be higher than its `max_fp`, and that is not an error.
- A character with no Force points (`max_fp` 0 after the restore) has Stamina in the same bar. Its size comes from the Constitution modifier (`Sheet::pool`). Such a companion's `fp` is its Stamina.
- Feats, powers, classes and skills are rows of `feat.2da`, `spells.2da`, `classes.2da` and `skills.2da`. Each row number is kept beside its name.
- An item's template is its resref. A template with `@module` after it is a module's own item of that name.
- Alignment runs from 0 (dark side) to 100 (light side).
";

/// The text of the document for every benchmark.
pub(super) fn document(discovery: &vfs::Discovery) -> Result<String, String> {
    let mut installers = Installers::default();
    let mut out = String::from(OPENING);
    for name in party::NAMES {
        let benchmark = party::read(name)?;
        let installer = installers.get(discovery, &benchmark.game)?;
        let level = party::boss_level(&installer, &benchmark.place.module)?;
        let (restored, lost) = party::restore(&installer, &level, &benchmark)?;
        let names = Names::new(&installer);
        fight(&mut out, &names, &benchmark, &restored, &lost);
    }
    Ok(out)
}

/// The game's name in words.
fn game_name(key: &str) -> &'static str {
    if key == "tsl" { "KOTOR 2" } else { "KOTOR 1" }
}

/// Whole points of hundredths, to two places.
fn points(hundredths: i32) -> String {
    let value = f64::from(hundredths) / 100.0;
    if hundredths % 100 == 0 {
        format!("{value:.0}")
    } else {
        format!("{value:.2}")
    }
}

/// A modifier with its sign.
fn signed(value: i32) -> String {
    format!("{value:+}")
}

/// One fight's section.
fn fight(out: &mut String, names: &Names, benchmark: &Benchmark, restored: &[Option<Restored>], lost: &[String]) {
    let source = &benchmark.source;
    let place = &benchmark.place;
    let fighting: Vec<usize> = (0..benchmark.party.len())
        .filter(|&at| benchmark.party[at].fights())
        .collect();
    let _ = writeln!(out, "\n## {}\n", benchmark.boss);
    let _ = writeln!(
        out,
        "The fight is in {} in module `{}` (\"{}\"). The save stands at waypoint `{}`, at position ({:.2}, {:.2}, {:.2}), facing {:.1} degrees.",
        game_name(&benchmark.game),
        place.module,
        source.save_name,
        place.waypoint,
        place.position[0],
        place.position[1],
        place.position[2],
        place.facing,
    );
    let formats: Vec<String> = source.formats.iter().map(|(what, version)| format!("{what} {version}")).collect();
    let _ = writeln!(
        out,
        "The save was made with kjk {} (commit `{}`). Its formats are {}. Its file's BLAKE3 hash is `{}`.",
        source.kjk_version,
        source.kjk_build,
        formats.join(", "),
        source.save_blake3,
    );
    let who: Vec<&str> = fighting.iter().map(|&at| benchmark.party[at].label()).collect();
    let _ = writeln!(
        out,
        "\nOf the {} characters in the party table, {} fight: {}. The party holds {} credits, {} components and {} chemicals. The party's AI setting is {}.",
        benchmark.party.len(),
        fighting.len(),
        who.join(", "),
        benchmark.gold,
        benchmark.components,
        benchmark.chemicals,
        benchmark.party_ai,
    );
    for &at in &fighting {
        member(out, names, benchmark, &benchmark.party[at], restored[at].as_ref());
    }
    away(out, names, benchmark, restored);
    inventory(out, names, benchmark);
    oddities(out, benchmark, restored, lost);
}

/// One fighting member's sheet.
fn member(out: &mut String, names: &Names, benchmark: &Benchmark, member: &Member, restored: Option<&Restored>) {
    let character = &member.character;
    let role = if character.seat.is_some() {
        "the player's character".to_string()
    } else {
        format!("companion `NPC_*` {}, template `{}`", character.npc.unwrap_or(0), character.template)
    };
    let _ = writeln!(out, "\n### {} ({role})\n", member.label());
    let classes: Vec<String> = character
        .classes
        .iter()
        .map(|&(class, levels)| format!("{levels} levels of {} (row {class})", names.class(class)))
        .collect();
    let career = if classes.is_empty() {
        "The party table keeps no class levels for this character.".to_string()
    } else {
        format!("The character has {}.", classes.join(" and "))
    };
    let _ = writeln!(
        out,
        "{career} Its total level is {}. It has {} experience points. Its alignment is {}.",
        character.level, character.xp, character.alignment,
    );
    let effective = restored.map(|restored| effects::sheet_now(restored.sheet, &restored.fighter, 0));
    let _ = writeln!(out, "\n| Ability | In the file | With items worn |\n|---|---|---|");
    for (at, ability) in ABILITIES.iter().enumerate() {
        let score = character.abilities[at];
        let worn = effective.map_or("-".into(), |sheet| {
            let ability_kind = ability_at(at);
            format!("{} ({})", sheet.abilities[at], signed(sheet.modifier(ability_kind)))
        });
        let modifier = (i32::from(score) - 10).div_euclid(2);
        let _ = writeln!(out, "| {ability} | {score} ({}) | {worn} |", signed(modifier));
    }
    let _ = writeln!(out, "\n| Skill (row) | Ranks in the file | Ranks with feats, items worn |\n|---|---|---|");
    for (at, ranks) in character.skills.iter().enumerate() {
        let total = effective.map_or("-".into(), |sheet| sheet.skill(at).to_string());
        let _ = writeln!(out, "| {} ({at}) | {ranks} | {total} |", names.skill(at));
    }
    let _ = writeln!(out, "\n| Number | In the file | As the game works it out |\n|---|---|---|");
    let rows: Vec<(&str, String, String)> = vec![
        (
            "Hit points now",
            format!("{} (hp {})", points(character.hp), character.hp),
            restored.map_or("-".into(), |r| points(r.fighter.hp)),
        ),
        (
            "Most hit points",
            format!("{} (max_hp)", character.max_hp),
            effective.map_or("-".into(), |sheet| sheet.max_hp.to_string()),
        ),
        (
            "Force points or Stamina now",
            format!("{} (fp {})", points(character.fp), character.fp),
            restored.map_or("-".into(), |r| points(r.fighter.fp)),
        ),
        (
            "Force dice (max_fp)",
            character.max_fp.to_string(),
            effective.map_or("-".into(), |sheet| sheet.max_fp.to_string()),
        ),
        (
            "Most Force points or Stamina (the bar)",
            "-".into(),
            effective.map_or("-".into(), |sheet| bar(&sheet)),
        ),
        (
            "Defense",
            "-".into(),
            effective.map_or("-".into(), |sheet| sheet.defence().to_string()),
        ),
        (
            "Fortitude, Reflex and Will saves",
            "-".into(),
            effective.map_or("-".into(), |sheet| {
                format!("{}, {}, {}", signed(sheet.save(0)), signed(sheet.save(1)), signed(sheet.save(2)))
            }),
        ),
        (
            "Base attack bonus",
            "-".into(),
            effective.map_or("-".into(), |sheet| signed(i32::from(sheet.bab))),
        ),
    ];
    for (what, file, game) in rows {
        let _ = writeln!(out, "| {what} | {file} | {game} |");
    }
    let feats: Vec<String> = character
        .feats
        .iter()
        .map(|&row| format!("{} ({row})", names.feat(row)))
        .collect();
    let _ = writeln!(out, "\nThe character knows {} feats: {}.", feats.len(), feats.join(", "));
    if character.powers.is_empty() {
        let _ = writeln!(out, "\nThe character knows no Force powers.");
    } else {
        let _ = writeln!(out, "\n| Force power | Row | Listed cost |\n|---|---|---|");
        for &row in &character.powers {
            let cost = names.power_cost(row).map_or("-".into(), |cost| cost.to_string());
            let _ = writeln!(out, "| {} | {row} | {cost} |", names.power(row));
        }
    }
    items_table(out, names, benchmark, "What the character wears", &member.equipment);
    if !member.carried.is_empty() {
        items_table(out, names, benchmark, "What the character carries", &member.carried);
    }
}

/// The ability at index `at`.
fn ability_at(at: usize) -> Ability {
    [
        Ability::Strength,
        Ability::Dexterity,
        Ability::Constitution,
        Ability::Intelligence,
        Ability::Wisdom,
        Ability::Charisma,
    ][at.min(5)]
}

/// The bar's size in words: Force points for a Force user, else Stamina.
fn bar(sheet: &sim::combat::Sheet) -> String {
    if sheet.max_fp > 0 {
        format!("{} Force points", sheet.force_points())
    } else {
        format!("{} Stamina", sheet.pool())
    }
}

/// A table of items.
fn items_table(out: &mut String, names: &Names, benchmark: &Benchmark, title: &str, items: &[saves::story::StoryItem]) {
    let _ = writeln!(out, "\n{title}:\n\n| Slot | Template | Name | Stack | Upgrades |\n|---|---|---|---|---|");
    for item in items {
        let upgrades = if benchmark.game == "tsl" {
            let fitted: Vec<String> = item
                .fitted
                .iter()
                .map(|template| format!("{} (`{template}`)", names.item(template)))
                .collect();
            fitted.join(", ")
        } else {
            names.upgrades(item.upgrades).join(", ")
        };
        let upgrades = if upgrades.is_empty() { "none".into() } else { upgrades };
        let _ = writeln!(
            out,
            "| {} | `{}` | {} | {} | {upgrades} |",
            names::slot(item.slot),
            item.template,
            names.item(&item.template),
            item.stack,
        );
    }
}

/// The companions who are not in the fight, in brief.
fn away(out: &mut String, names: &Names, benchmark: &Benchmark, restored: &[Option<Restored>]) {
    let away: Vec<usize> = (0..benchmark.party.len())
        .filter(|&at| !benchmark.party[at].fights())
        .collect();
    if away.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "\n### Companions not in the fight\n\nThese companions are in the party table but not in the party when the save was made.\n\n| Companion | Classes | Level | Hit points now | Most hit points | Force points or Stamina now | The bar | Powers |\n|---|---|---|---|---|---|---|---|"
    );
    for at in away {
        let character = &benchmark.party[at].character;
        let classes: Vec<String> = character
            .classes
            .iter()
            .map(|&(class, levels)| format!("{} {levels}", names.class(class)))
            .collect();
        let bar = restored[at]
            .map(|restored| bar(&effects::sheet_now(restored.sheet, &restored.fighter, 0)))
            .unwrap_or_else(|| "-".into());
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {bar} | {} |",
            benchmark.party[at].label(),
            if classes.is_empty() { "none kept".into() } else { classes.join(", ") },
            character.level,
            points(character.hp),
            character.max_hp,
            points(character.fp),
            character.powers.len(),
        );
    }
}

/// The party's shared inventory.
fn inventory(out: &mut String, names: &Names, benchmark: &Benchmark) {
    let _ = writeln!(
        out,
        "\n### The party's inventory\n\nThe party shares {} stacks of items.\n",
        benchmark.shared_inventory.len()
    );
    let listed: Vec<String> = benchmark
        .shared_inventory
        .iter()
        .map(|item| {
            let stack = if item.stack > 1 { format!(" x{}", item.stack) } else { String::new() };
            format!("{} (`{}`){stack}", names.item(&item.template), item.template)
        })
        .collect();
    let _ = writeln!(out, "{}.", listed.join(", "));
}

/// What looks odd in the data, and what it means in the code.
fn oddities(out: &mut String, benchmark: &Benchmark, restored: &[Option<Restored>], lost: &[String]) {
    let mut lines = Vec::new();
    let mut stamina = Vec::new();
    for (member, restored) in benchmark.party.iter().zip(restored) {
        let character = &member.character;
        let label = member.label();
        let sheet = restored.map(|restored| effects::sheet_now(restored.sheet, &restored.fighter, 0));
        let force_user = sheet.is_some_and(|sheet| sheet.max_fp > 0);
        if force_user && character.fp > i32::from(character.max_fp) * 100 {
            let most = sheet.map_or("an unknown number of".into(), |sheet| sheet.force_points().to_string());
            lines.push(format!(
                "{label} has {} Force points with `max_fp` {}. This is not an error. The most Force points the game works out for this character are {most}, because each level adds the Wisdom modifier (and in KOTOR 1 the Charisma modifier) to the Force dice.",
                points(character.fp),
                character.max_fp,
            ));
        }
        if let Some(sheet) = sheet
            && sheet.max_fp == 0
            && character.fp > 0
        {
            stamina.push(format!("{label} ({} of {})", points(character.fp), sheet.pool()));
            if character.max_fp > 0 {
                lines.push(format!(
                    "{label} has `max_fp` {} in the file, but the restored sheet has none. A companion whose classes all have no Force die, and who lacks Force Sensitive, is given no Force points when a story is restored (`Restore::sheet`).",
                    character.max_fp,
                ));
            }
        }
        if character.max_hp > 0 && character.hp * 10 < i32::from(character.max_hp) * 100 {
            let note = if member.fights() {
                "The character starts the fight badly hurt."
            } else {
                "The character is not in the fight, so this does not change the benchmark. The party table keeps the points the companion had when it left the party."
            };
            lines.push(format!(
                "{label} has {} of {} hit points. {note}",
                points(character.hp),
                character.max_hp,
            ));
        }
        if character.classes.is_empty() {
            lines.push(format!(
                "{label} has no class levels in the file, at level {}. The restore keeps the template's own sheet for such a companion and sets only its scores, feats, powers and points.",
                character.level,
            ));
        }
        if restored.is_none() {
            lines.push(format!("The restore made no sheet for {label}."));
        }
    }
    if !stamina.is_empty() {
        lines.push(format!(
            "These characters have no Force points, so their `fp` is Stamina, which pays for lightsaber and feat specials: {}.",
            stamina.join(", ")
        ));
    }
    for line in lost {
        lines.push(format!("The restore could not bring this back: {line}."));
    }
    if lines.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n### Notes on the data\n");
    for line in lines {
        let _ = writeln!(out, "- {line}");
    }
}
