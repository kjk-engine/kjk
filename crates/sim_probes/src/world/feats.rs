//! Passive feats and feat prerequisites (`combat::passive`, `levels`):
//! their rules on sheets and classes made here, and in a world on the
//! proving ground, where the host dresses a companion nobody plays (a
//! level 3 soldier, CON 14, 30 HP, Melee Weapon Proficiency only):
//!
//! 0. Heavy armour and a level 1 implant are refused it, with the game's
//!    line; a blade is worn.
//! 1. A script grants it the three armour proficiencies and Toughness
//!    (`GrantFeat`): 3 HP more, one a level.
//! 2. The armour is worn now.
//! 3. The party has the XP for level 4, whose class grants Master
//!    Toughness, and the host asks it (the game's picks): the die, CON, 2
//!    for the two Toughness feats and 3 for
//!    Master Toughness's earlier levels. Hurt to 10 HP before it, it is
//!    whole at its new most after (both games' level-up).
//!
//! For the approved test `feats`.

use fmt_odyssey::ncs::{Const, Op};

use super::{Fighting, Id, SimWorld};
use crate::action::Action;
use crate::combat::bar::{self, Content, FeatLine, Rules};
use crate::combat::damage::{self, Blow, FriendlyFire, Relation, Source};
use crate::combat::effects::{Lasting, Modifies};
use crate::combat::fighter::Fighter;
use crate::combat::gear::{self, Struck, immunity};
use crate::combat::items::Shielded;
use crate::combat::passive::{self, Game};
use crate::combat::sheet::{
    Ability, Delivery, Rows, Sheet, Weapon, damage_types, factions, feats, flags, skills, type_rows,
};
use crate::combat::{Location, force, grenades, spells};
use crate::input::{Seat, buttons};
use crate::inventory::{Catalog, ItemFacts, PARTY, slots};
use crate::levels::{Career, Choices, Class, Classes, Needs, Refusal, SKILLS, Unpickable};
use crate::module::{ObjectKind, Placement};
use crate::notice::Notice;
use crate::probe::{Checks, check};
use crate::rng::SimRng;
use crate::snapshot::SimId;
use crate::{Snapshot, StepReason, TickInput, WorldConfig};

const ALLY: &str = "ally";
/// The companion's class and level as placed, and its CON and HP.
const START: (u8, u8) = (0, 3);
const CON: u8 = 14;
const HP: u16 = 30;
/// The XP for level 4.
const XP: i32 = 6000;
/// The granting script.
const GRANT: &str = "probe_grant";
const GRANTED: [u16; 4] = [4, 5, 6, 84];
const MASTER_TOUGHNESS: u16 = 124;
/// The companion's hit points (whole) as it takes level 4.
const HURT: u16 = 10;

/// A sheet with `feats`, the companion's numbers.
fn soldier(known: &[u16]) -> Sheet {
    let mut abilities = [12; 6];
    abilities[Ability::Constitution as usize] = CON;
    Sheet {
        abilities,
        level: START.1,
        bab: START.1,
        max_hp: HP,
        feats: known
            .iter()
            .fold(Rows::default(), |rows, feat| rows.with(*feat)),
        skills: [0; SKILLS],
        ..Sheet::dev_soldier()
    }
}

/// An item worn in `slot` that needs `needs`.
fn needing(template: &str, slot: u8, needs: &[u16]) -> ItemFacts {
    ItemFacts {
        slots: 1 << slot,
        needs: needs.to_vec(),
        ..super::containers::plain(template)
    }
}

fn catalog() -> Catalog {
    Catalog::new([
        needing("plate", slots::BODY, &[4, 5, 6]),
        needing("implant", slots::IMPLANT, &[14]),
        needing("blade", slots::RIGHT_WEAPON, &[feats::PROFICIENCY_MELEE]),
    ])
}

/// A class of twenty levels: a d10, a feat to pick a level from
/// `picks`, `granted` at its levels.
fn class(picks: &[u16], granted: &[(u8, u16)]) -> Class {
    Class {
        hit_die: 10,
        skill_points: 2,
        bab: (1..=20).collect(),
        saves: vec![[2, 0, 0]; 20],
        defence: vec![0; 20],
        feat_picks: vec![u8::from(!picks.is_empty()); 20],
        power_picks: vec![0; 20],
        granted: granted.to_vec(),
        feats: picks.to_vec(),
        class_skills: [true; SKILLS],
        ..Class::default()
    }
}

fn classes(classes: Vec<Class>) -> Classes {
    Classes {
        classes,
        levels: vec![0, 1000, 3000, XP, 10_000],
        ..Classes::default()
    }
}

/// `probe_grant`: `GrantFeat(f, OBJECT_SELF)` for each granted feat.
fn grant_script() -> crate::script::Library {
    const CATALOG: &str = "// 0\nvoid GrantFeat(int nFeat, object oCreature);\n";
    let mut asm = script_ncs::probes::Asm::default();
    for feat in GRANTED {
        asm.op(Op::Const(Const::Object(0)))
            .op(Op::Const(Const::Int(i32::from(feat))))
            .op(Op::Action {
                routine: 0,
                args: 2,
            });
    }
    asm.op(Op::Retn);
    crate::probe::library(CATALOG, [(GRANT, asm.build())])
}

/// Each step's snapshot and the notices told seat 0, by step.
struct Ran {
    ally: u32,
    snapshots: Vec<Snapshot>,
    notices: Vec<(usize, Notice)>,
    worn: Vec<Vec<(Option<u8>, String)>>,
}

fn scenario() -> Result<Ran, String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let entry = data.entry.position;
    data.placements
        .push(Placement::Own(crate::module::ObjectData {
            sheet: Some(soldier(&[feats::PROFICIENCY_MELEE])),
            classes: vec![START],
            template: ALLY.to_string(),
            ..crate::module::ObjectData::bare(
                ObjectKind::Creature,
                ALLY,
                [entry[0] + 1.5, entry[1], entry[2]],
            )
        }));
    let library = grant_script()
        .with_items(catalog())
        .with_classes(classes(vec![class(&[], &[(4, MASTER_TOUGHNESS)])]));
    let mut world = SimWorld::new(
        WorldConfig::one_seat(),
        ground.with_module(data).with_scripts(library),
    )
    .map_err(|error| error.to_string())?;
    let start = world.snapshot();
    let objects = crate::Instances::in_snapshot(world.level(), &start);
    let ally = start
        .entities
        .iter()
        .find(|entity| {
            objects
                .of_entity(entity)
                .is_some_and(|data| data.tag == ALLY)
        })
        .map(|entity| entity.id.0)
        .ok_or("no ally")?;
    let mut state = world.script_state().clone();
    state.party.available.insert(
        0,
        crate::script::party::Npc {
            template: ALLY.to_string(),
            object: Some(ally),
            kept: None,
            template_data: None,
        },
    );
    state.party.members.push(0);
    let items = catalog();
    let mut made = |template: &str| {
        state
            .make_item(&items, template, PARTY, 1, None)
            .map(|id| id.0)
            .ok_or(format!("no {template}"))
    };
    let (plate, implant, blade) = (made("plate")?, made("implant")?, made("blade")?);
    world.set_script_state(state);
    // It follows seat 0, as `AddPartyMember` leaves it.
    let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
    for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
        if id.0.0 == ally {
            fighting.0.mind.leader = Some(Seat(0));
        }
    }

    let dress = |item, slot| Action::EquipOn {
        who: ally,
        item,
        slot,
    };
    let steps: [Vec<Action>; 4] = [
        vec![
            dress(plate, slots::BODY),
            dress(implant, slots::IMPLANT),
            dress(blade, slots::RIGHT_WEAPON),
        ],
        Vec::new(),
        vec![dress(plate, slots::BODY)],
        vec![Action::LevelUpOn {
            who: ally,
            choices: Choices {
                class: START.0,
                ..Choices::default()
            },
        }],
    ];
    let (mut snapshots, mut notices, mut worn) = (Vec::new(), Vec::new(), Vec::new());
    for (at, actions) in steps.into_iter().enumerate() {
        let mut state = world.script_state().clone();
        match at {
            1 => state.pending.push_back(crate::script::Pending::new(
                GRANT,
                script_ncs::vm::ObjectId(ally),
            )),
            3 => {
                state.xp.insert(PARTY, XP);
            }
            _ => {}
        }
        world.set_script_state(state);
        if at == 3 {
            hurt(&mut world, ally);
        }
        let mut input = TickInput::default();
        input.insert(Seat(0), crate::Command::default());
        for action in actions {
            input.act(Seat(0), action);
        }
        snapshots.push(crate::step(
            &mut world,
            at as u64 + 1,
            &input,
            8,
            StepReason::Authority,
        ));
        let state = world.script_state();
        worn.push(
            state
                .items
                .held_by(ally)
                .map(|(_, item)| (item.slot, item.template.clone()))
                .collect(),
        );
        notices.extend(
            world
                .take_notices()
                .into_iter()
                .filter(|(seat, _)| *seat == Seat(0))
                .map(|(_, notice)| (at, notice)),
        );
    }
    Ok(Ran {
        ally,
        snapshots,
        notices,
        worn,
    })
}

/// The companion down to `HURT` hit points (whole).
fn hurt(world: &mut SimWorld, ally: u32) {
    let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
    for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
        if id.0.0 == ally {
            fighting.0.hp = i32::from(HURT) * 100;
        }
    }
}

/// The scenario's checks, the rules' checks, and that two runs end alike.
pub fn probes() -> Checks {
    let mut checks = rules();
    let ran = match scenario() {
        Ok(ran) => ran,
        Err(why) => {
            checks.push(("feats_scenario", Err(why)));
            return checks;
        }
    };
    checks.extend(world_cases(&ran));
    let again = scenario().map(|again| again.snapshots.last().map(Snapshot::hash));
    let last = ran.snapshots.last().map(Snapshot::hash);
    checks.push((
        "same_every_run",
        check(
            again.as_ref().is_ok_and(|hash| *hash == last),
            format!(
                "{:?} then {:?}",
                last.map(|hash| hash.short()),
                again.map(|hash| hash.map(|hash| hash.short()))
            ),
        ),
    ));
    checks
}

fn world_cases(ran: &Ran) -> Checks {
    let sheet = |step: usize| {
        ran.snapshots[step]
            .get(SimId(ran.ally))
            .and_then(|entity| entity.sheet)
    };
    let refused = Notice::Line(passive::NOT_PROFICIENT);
    let told = |step: usize| {
        ran.notices
            .iter()
            .filter(|(at, notice)| *at == step && *notice == refused)
            .count()
    };
    let wears = |step: usize, template: &str| {
        ran.worn[step]
            .iter()
            .any(|(slot, worn)| slot.is_some() && worn == template)
    };
    let hp = |step: usize| sheet(step).map(|sheet| sheet.max_hp);
    let hp_now = |step: usize| {
        ran.snapshots[step]
            .get(SimId(ran.ally))
            .and_then(|entity| entity.fighter)
            .map(|fighter| fighter.hp)
    };
    let granted = sheet(1).is_some_and(|sheet| GRANTED.iter().all(|feat| sheet.feats.has(*feat)));
    vec![
        (
            "unproficient_equip_refused",
            check(
                told(0) == 2 && !wears(0, "plate") && !wears(0, "implant"),
                format!("told {} times; worn {:?}", told(0), ran.worn[0]),
            ),
        ),
        (
            "proficient_equip_worn",
            check(wears(0, "blade"), format!("worn {:?}", ran.worn[0])),
        ),
        (
            "grant_feat_toughness",
            check(
                granted && hp(1) == Some(HP + u16::from(START.1)),
                format!("granted {granted}, HP {HP} → {:?}", hp(1)),
            ),
        ),
        (
            "granted_proficiency_equips",
            check(
                wears(2, "plate") && told(2) == 0,
                format!("worn {:?}", ran.worn[2]),
            ),
        ),
        (
            "level_up_heals",
            check(
                sheet(3).is_some_and(|sheet| hp_now(3) == Some(i32::from(sheet.max_hp) * 100)),
                format!(
                    "hurt to {HURT} HP, after the level {:?} hundredths (most {:?})",
                    hp_now(3),
                    hp(3)
                ),
            ),
        ),
        (
            "level_up_toughness",
            check(
                sheet(3).is_some_and(|sheet| {
                    sheet.level == 4
                        && sheet.feats.has(MASTER_TOUGHNESS)
                        && Some(sheet.max_hp) == hp(2).map(|hp| hp + 10 + 2 + 2 + 3)
                }),
                format!(
                    "level {:?}, HP {:?} → {:?}",
                    sheet(3).map(|sheet| sheet.level),
                    hp(2),
                    hp(3)
                ),
            ),
        ),
    ]
}

/// A weapon of base item `row`.
fn weapon(row: u16, proficiency: u16) -> Weapon {
    Weapon::plain(
        row,
        1,
        8,
        (1, 2),
        damage_types::SLASHING,
        [proficiency, u16::MAX, u16::MAX],
    )
}

fn with(known: &[u16], hands: [Option<Weapon>; 2]) -> Sheet {
    Sheet {
        weapons: hands,
        ..soldier(known)
    }
}

/// The rules on sheets and classes made here.
fn rules() -> Checks {
    let (blade, sword, pistol, staff, rifle) = (
        weapon(5, feats::PROFICIENCY_MELEE),
        weapon(2, feats::PROFICIENCY_MELEE),
        weapon(12, feats::PROFICIENCY_BLASTER),
        weapon(9, feats::PROFICIENCY_LIGHTSABER),
        weapon(77, feats::PROFICIENCY_BLASTER_RIFLE),
    );
    let two = &feats::TWO_WEAPON_FIGHTING;
    let hands = |known: &[u16], hands| {
        let sheet = with(known, hands);
        [0, 1].map(|hand| passive::hand_attack(&sheet, hand))
    };
    let pair = [Some(sword), Some(sword)];
    let tiers: Vec<[i32; 2]> = (0..=3).map(|tier| hands(&two[..tier], pair)).collect();
    let balanced = hands(&[], [Some(sword), Some(blade)]);
    let double = hands(&two[..1], [Some(staff), None]);
    let master_double = hands(two, [Some(staff), None]);
    let quarterstaff = hands(&[], [Some(weapon(0, feats::PROFICIENCY_MELEE)), None]);
    let duel = |hands: [Option<Weapon>; 2]| {
        let sheet = with(&feats::DUELING, hands);
        (
            passive::hand_attack(&sheet, 0),
            sheet.defence() - with(&[], hands).defence(),
        )
    };
    let duel_tsl = |hands: [Option<Weapon>; 2]| {
        let mut sheet = with(&[feats::DUELING[2]], hands);
        sheet.flags |= crate::combat::sheet::flags::TSL;
        let mut bare = with(&[], hands);
        bare.flags |= crate::combat::sheet::flags::TSL;
        (
            passive::hand_attack(&sheet, 0),
            sheet.defence() - bare.defence(),
        )
    };
    let bonus = |sheet: &Sheet, weapon: &Weapon| damage::attack_bonus(sheet, weapon, Game::K1);
    let plain = with(&[], [Some(blade), None]);
    let trained = with(&[feats::PROFICIENCY_MELEE], [Some(blade), None]);
    let all = with(&[feats::PROFICIENCY_ALL], [Some(blade), None]);
    let saves = |known: &[u16]| [0, 1, 2].map(|index| with(known, [None; 2]).save(index));
    let skilled = {
        let mut sheet = with(&[12, 119, 75, 7, 117, 118, 27, 10], [None; 2]);
        sheet.skills[skills::SECURITY] = 4;
        sheet.skills[skills::STEALTH] = 1;
        sheet
    };
    // Both games' `GetSkillRank` with no ranks bought. Persuade, which
    // anyone may use, totals Empathy's +1 and Charisma 12's +1. Demolitions,
    // which only the trained may use, totals 0, without Caution's +3.
    let untrained = [skills::PERSUADE, skills::DEMOLITIONS]
        .map(|skill| crate::stealth::rank(None, &skilled, &skilled, skill, false));
    let reflex = |known: &[u16]| grenades::reflex(&with(known, [None; 2]), 20, 15);
    vec![
        (
            "two_weapon_penalties",
            check(
                tiers == [[-6, -10], [-6, -6], [-4, -4], [-2, -2]],
                format!("main/off by tier {tiers:?}"),
            ),
        ),
        (
            "balanced_off_hand",
            check(
                balanced == [-4, -10] && double == [-4, -6],
                format!("a small blade in the left {balanced:?}; a staff, the feat {double:?}"),
            ),
        ),
        (
            "double_weapon_balanced",
            check(
                master_double == [0, -2] && quarterstaff == [-4, -10],
                format!(
                    "a double lightsaber with Master Two-Weapon Fighting {master_double:?}; \
                     a quarterstaff untrained {quarterstaff:?}"
                ),
            ),
        ),
        (
            "dueling_attack_and_defence",
            check(
                duel([Some(pistol), None]) == (3, 3)
                    && duel([Some(rifle), None]) == (0, 0)
                    && duel([Some(sword), Some(blade)]).1 == 0
                    && duel([None, None]) == (0, 0)
                    && duel_tsl([None, None]) == (3, 3),
                format!(
                    "Master Dueling: a pistol {:?}, a rifle {:?}, two blades {:?}, unarmed K1 {:?}, unarmed TSL {:?}",
                    duel([Some(pistol), None]),
                    duel([Some(rifle), None]),
                    duel([Some(sword), Some(blade)]),
                    duel([None, None]),
                    duel_tsl([None, None]),
                ),
            ),
        ),
        (
            "proficiency_to_hit",
            check(
                bonus(&trained, &blade) - bonus(&plain, &blade) == 4
                    && bonus(&all, &blade) == bonus(&trained, &blade),
                format!(
                    "untrained {}, trained {}, Proficiency All {}",
                    bonus(&plain, &blade),
                    bonus(&trained, &blade),
                    bonus(&all, &blade)
                ),
            ),
        ),
        (
            "may_equip",
            check(
                !passive::may_equip(&trained.feats, &[4, 5, 6])
                    && passive::may_equip(&all.feats, &[4, 5, 6])
                    && !passive::may_equip(&all.feats, &[14]),
                "heavy armour: refused untrained, worn with Proficiency All; an implant \
                 still needs its feat"
                    .into(),
            ),
        ),
        (
            "conditioning_saves",
            check(
                saves(&feats::CONDITIONING[..2])
                    .iter()
                    .zip(saves(&[]))
                    .all(|(with, without)| with - without == 2),
                format!(
                    "{:?} with Improved Conditioning, {:?} without",
                    saves(&feats::CONDITIONING[..2]),
                    saves(&[])
                ),
            ),
        ),
        (
            "uncanny_dodge_grenades",
            check(
                !reflex(&[]) && reflex(&feats::UNCANNY_DODGE),
                "d20 15 against DC 20: failed, made with Uncanny Dodge 2".into(),
            ),
        ),
        (
            "skill_feats",
            check(
                skilled.skill(skills::SECURITY) == 4 + 2 + 2
                    && skilled.skill(skills::STEALTH) == 1 + 3 + 2
                    && skilled.skill(skills::PERSUADE) == 1
                    && untrained == [2, 0],
                format!(
                    "Security {}, Stealth {}, Persuade without ranks {}, totals without \
                     ranks (Persuade, Demolitions) {untrained:?}",
                    skilled.skill(skills::SECURITY),
                    skilled.skill(skills::STEALTH),
                    skilled.skill(skills::PERSUADE)
                ),
            ),
        ),
        reduction(),
        levels(),
        most_force_points(),
        chart(),
        fast_style_level(),
        k1_lightsaber_dexterity(),
        flurry_numbers_by_game(),
        power_chart(),
        same_level_picks(),
        power_level_total(),
        ranks_apart_from_bonuses(),
        prestige_damage_reduction(),
        prestige_increase_damage(),
        superior_weapon_focus_lightsaber(),
        weapon_master_deflect(),
        companion_feat_columns(),
        echani_strike(),
        repulsor_strike(),
        assassin_protocols(),
        shield_breaker(),
        companion_abilities(),
        dialogue_feats(),
        alignment_mastery(),
        tsl_created_character_unarmed_dueling(),
        war_veteran(),
    ]
}

/// Skill ranks kept apart from what items and feats add, as both games keep
/// a skill's stored rank apart from its total. A level 3 soldier has 5
/// Repair ranks of its own, Gear Head, Intelligence 12 and a belt that gives
/// +4 Repair. Its total, as `GetSkillRank` reads it in both games, is 5 + 4 +
/// Gear Head's + 1. Its level 4, with 4 skill points banked from earlier
/// levels, still buys Repair ranks up to the cap of 7 (the level +
/// `rules::progression::levels::RANK_CAP_OVER`), because the cap counts its
/// own ranks alone. One rank past the cap is refused, and the level taken
/// keeps the belt's +4 out of the ranks.
fn ranks_apart_from_bonuses() -> (&'static str, Result<String, String>) {
    let classes = classes(vec![class(&[], &[])]);
    let gear_head = feats::SKILL_LINES[2].0[0];
    let mut belt = super::containers::plain("belt");
    belt.slots = 1 << slots::BELT;
    belt.gear.skills[skills::REPAIR] = 4;
    let mut own = soldier(&[gear_head]);
    own.skills[skills::REPAIR] = 5;
    let worn = crate::inventory::dress(own, [(slots::BELT, &belt)]);
    let now = crate::combat::effects::sheet_now(worn, &crate::combat::Fighter::of(&worn), 0);
    let total = |tsl| crate::stealth::rank(None, &worn, &now, skills::REPAIR, tsl);
    let expected_total = 5 + 4 + rules::feats::skills::LINE_PER_TIER[2] + 1;
    let career = vec![START];
    let buying = |ranks: u8| {
        let mut skills = [0; SKILLS];
        skills[skills::REPAIR] = ranks;
        let choices = Choices {
            class: 0,
            ability: Some(Ability::Strength as u8),
            skills,
            ..Choices::default()
        };
        classes.taken(&worn, &career, &choices, 4)
    };
    let cap = START.1 + 1 + rules::progression::levels::RANK_CAP_OVER;
    let to_cap = buying(2).map(|(after, ..)| {
        (
            after.skills[skills::REPAIR],
            after.gear.skills[skills::REPAIR],
        )
    });
    let past = buying(3).err();
    let most = Refusal::Ranks {
        skill: skills::REPAIR as u8,
        most: cap,
    };
    (
        "ranks_apart_from_bonuses",
        check(
            [total(false), total(true)] == [expected_total; 2]
                && to_cap == Ok((cap, 4))
                && past == Some(most),
            format!(
                "Repair total {} (K1) and {} (TSL), two ranks bought: {to_cap:?} (ranks, the \
                 belt's), three: {past:?}",
                total(false),
                total(true)
            ),
        ),
    )
}

/// A Force user's most FP as both games work it out (`Sheet::force_points`),
/// on Darth Malak's numbers (level 20, a template's 35, WIS 15, CHA 20):
/// K1 adds the Wisdom and Charisma modifiers a level (175), TSL Wisdom's
/// alone with its bonus (35 + 2 × 20 + 10); a Wisdom item counts at once; a
/// low score never takes it under the level; anyone else has none.
fn most_force_points() -> (&'static str, Result<String, String>) {
    let jedi = |wisdom: u8, charisma: u8, tsl: bool| {
        let mut sheet = Sheet::dev_soldier();
        sheet.level = 20;
        sheet.max_fp = 35;
        sheet.abilities[Ability::Wisdom as usize] = wisdom;
        sheet.abilities[Ability::Charisma as usize] = charisma;
        if tsl {
            sheet.flags |= crate::combat::sheet::flags::TSL;
            sheet.bonus_fp = 10;
        }
        sheet.force_points()
    };
    let none = Sheet {
        level: 20,
        ..Sheet::dev_soldier()
    };
    let seen = [
        jedi(15, 20, false),
        jedi(17, 20, false),
        jedi(15, 20, true),
        jedi(3, 3, false),
        none.force_points(),
    ];
    (
        "most_force_points",
        check(
            seen == [175, 195, 85, 20, 0],
            format!(
                "K1 {}, WIS 17 {}, TSL {}, low scores {}, a soldier {}",
                seen[0], seen[1], seen[2], seen[3], seen[4]
            ),
        ),
    )
}

/// Improved and Wookiee Toughness on a KOTOR attack's whole points, and
/// through the pipeline.
fn reduction() -> (&'static str, Result<String, String>) {
    let tough = |known: &[u16], game, row, points| {
        let feats = known
            .iter()
            .fold(Rows::<8>::default(), |rows, feat| rows.with(*feat));
        passive::toughness(&feats, game, Some(usize::from(row)), points)
    };
    let improved = [feats::IMPROVED_TOUGHNESS];
    let numbers = [
        tough(&improved, Game::K1, type_rows::SLASHING, 10),
        tough(&improved, Game::K1, type_rows::ENERGY, 10),
        tough(&improved, Game::Tsl, type_rows::ENERGY, 40),
        tough(
            &feats::WOOKIEE_TOUGHNESS[..1],
            Game::K1,
            type_rows::ENERGY,
            10,
        ),
        tough(
            &feats::WOOKIEE_TOUGHNESS[..2],
            Game::Tsl,
            type_rows::ENERGY,
            45,
        ),
        tough(&improved, Game::K1, type_rows::SLASHING, 1),
    ];
    let blow = Blow {
        attacker: None,
        relation: Relation::Hostile,
        source: Source::Weapon {
            weapon: weapon(5, feats::PROFICIENCY_MELEE),
            cadence_ms: 3000,
            share: 1000,
            area: false,
            second: None,
            sure: false,
        },
        location: Location::Chest,
        direction: None,
        sneak: 0,
        aim: 0,
    };
    let dealt = |known: &[u16]| {
        (0..50)
            .map(|seed| {
                let target = with(known, [None; 2]);
                let assessed = damage::assess(
                    &blow,
                    None,
                    &target,
                    FriendlyFire::Off,
                    Game::K1,
                    &mut SimRng::new(seed, 7),
                );
                i64::from(assessed.damage)
            })
            .sum::<i64>()
    };
    let (bare, hardy) = (dealt(&[]), dealt(&improved));
    (
        "damage_reduction",
        check(
            numbers == [2, 2, 4, 2, 7, 1] && hardy < bare,
            format!("{numbers:?}; 50 blades' hundredths {bare} → {hardy} with Improved Toughness"),
        ),
    )
}

/// Levels taken: Toughness picked (its earlier levels too), Wookiee
/// Toughness's extra HP, Force Sensitive granted with a new class, and an
/// ability minimum.
/// KOTOR's feat chart (`Classes::chart`) on a class made here: Flurry's
/// chain (11, 91 needing it, 53 needing both) a row; a granted feat known
/// leads its own (28, its follower 17); one granted and not known (5)
/// and one known the class may not pick (113) lead none; a follower the class
/// neither picks nor grants (83) is left out.
fn chart() -> (&'static str, Result<String, String>) {
    let mut classes = classes(vec![class(&[11, 53, 91, 17], &[(1, 28), (1, 5)])]);
    for (feat, needs) in [(91, [11, 0]), (53, [11, 91]), (17, [28, 0]), (83, [28, 17])] {
        let needs = needs.map(|need| (need != 0).then_some(need));
        classes.needs.insert(
            feat,
            Needs {
                feats: needs,
                ..Needs::default()
            },
        );
    }
    let base = &classes.classes[0];
    let made = classes.chart(base, &[28, 113]);
    let expected = vec![[Some(11), Some(91), Some(53)], [Some(28), Some(17), None]];
    // A prestige class that may pick Gear Head Adept (119) and Master (120)
    // but not Gear Head (12) still shows [12, 119, 120] when 12 is known,
    // and shows no row for it when 12 is unknown.
    let mut prestige = classes.clone();
    prestige.classes = vec![class(&[119, 120], &[])];
    for (feat, needs) in [(119, [12, 0]), (120, [12, 119])] {
        let needs = needs.map(|need| (need != 0).then_some(need));
        prestige.needs.insert(
            feat,
            Needs {
                feats: needs,
                ..Needs::default()
            },
        );
    }
    let prestige_class = &prestige.classes[0];
    let with_gear_head = prestige.chart(prestige_class, &[12, 113]);
    let without_gear_head = prestige.chart(prestige_class, &[]);
    // A first level knows what the class grants at 1, its own chart's too.
    let known = classes
        .picks(&soldier(&[]), &Vec::new(), 0)
        .map(|picks| picks.known);
    (
        "feat_chart",
        check(
            made == expected
                && with_gear_head == vec![[Some(12), Some(119), Some(120)]]
                && without_gear_head.is_empty()
                && known == Some(vec![5, 28]),
            format!(
                "{made:?}, prestige with 12 {with_gear_head:?}, without {without_gear_head:?}, known {known:?}"
            ),
        ),
    )
}

/// Master Flurry raises the fast style's offence level to 3 (matching
/// Master Power Attack on the strong style), even when learned alone.
fn fast_style_level() -> (&'static str, Result<String, String>) {
    use crate::combat::saber::{Blade, Kit, Style};
    let saber = Weapon::plain(
        9,
        2,
        16,
        (2, 10),
        damage_types::ENERGY,
        [feats::PROFICIENCY_LIGHTSABER, u16::MAX, u16::MAX],
    );
    let level_with = |known: &[u16]| -> Option<u8> {
        let sheet = with(known, [Some(saber), None]);
        let kit = Kit::of(&sheet);
        let blade = Blade::of(&saber, &sheet)?;
        Some(kit.level(Style::Fast, blade))
    };
    let levels = [
        level_with(&[]),
        level_with(&[feats::FLURRY[0]]),
        level_with(&feats::FLURRY),
        level_with(&feats::FLURRY_RANKS),
        level_with(&[feats::MASTER_FLURRY]),
    ];
    (
        "fast_style_level",
        check(
            levels == [Some(0), Some(1), Some(2), Some(3), Some(3)],
            format!("fast style levels (none, I, I..II, I..III, III): {levels:?}"),
        ),
    )
}

/// In KOTOR 1, a lightsaber always adds the higher of Dexterity and Strength
/// to hit without a feat while a vibroblade uses Strength. In KOTOR 2,
/// a lightsaber needs Finesse: Lightsabers for Dexterity.
fn k1_lightsaber_dexterity() -> (&'static str, Result<String, String>) {
    use crate::combat::Delivery;
    use crate::combat::sheet::SaberShape;
    let saber = Weapon {
        delivery: Delivery::Saber(SaberShape::Single),
        ..weapon(9, feats::PROFICIENCY_LIGHTSABER)
    };
    let vibro = Weapon {
        delivery: Delivery::Melee,
        ..weapon(5, feats::PROFICIENCY_MELEE)
    };
    let mut nimble = soldier(&[feats::PROFICIENCY_LIGHTSABER, feats::PROFICIENCY_MELEE]);
    nimble.bab = 0;
    nimble.abilities[Ability::Strength as usize] = 10;
    nimble.abilities[Ability::Dexterity as usize] = 18;
    let mut feated = nimble;
    feated.feats = feated.feats.with(feats::FINESSE_LIGHTSABERS);
    let got = [
        damage::attack_bonus(&nimble, &saber, Game::K1),
        damage::attack_bonus(&nimble, &vibro, Game::K1),
        damage::attack_bonus(&nimble, &saber, Game::Tsl),
        damage::attack_bonus(&feated, &saber, Game::Tsl),
    ];
    (
        "k1_lightsaber_dexterity",
        check(
            got == [4, 0, 0, 4],
            format!(
                "DEX 18 STR 10 (K1 saber, K1 vibro, TSL saber plain, TSL saber feated): {got:?}"
            ),
        ),
    )
}

/// Flurry's hit penalty and Defense penalty by rank (I, II, III) in each
/// game: KOTOR 1 has (4, 2, 1) and (4, 2, 1), while KOTOR 2 has (4, 2, 0)
/// and (2, 1, 0).
fn flurry_numbers_by_game() -> (&'static str, Result<String, String>) {
    use crate::combat::saber::{Kit, Style};
    let base = weapon(5, feats::PROFICIENCY_MELEE);
    let numbers = |game: Game, rank: usize| -> (i8, i8) {
        let sheet = with(&feats::FLURRY_RANKS[..rank], [Some(base), None]);
        let kit = Kit::of(&sheet);
        let swung = kit.swing(Style::Fast, base, game);
        (
            base.attack_bonus - swung.attack_bonus,
            kit.flurry_defence(Style::Fast, game),
        )
    };
    let k1: Vec<(i8, i8)> = (1..=3).map(|rank| numbers(Game::K1, rank)).collect();
    let tsl: Vec<(i8, i8)> = (1..=3).map(|rank| numbers(Game::Tsl, rank)).collect();
    (
        "flurry_numbers_by_game",
        check(
            k1 == [(4, 4), (2, 2), (1, 1)] && tsl == [(4, 2), (2, 1), (0, 0)],
            format!("K1 (hit, def) {k1:?}, TSL {tsl:?}"),
        ),
    )
}

/// KOTOR's power chart (`Classes::power_chart`) on `spells.2da`'s rows:
/// Push, Whirlwind (needing Push) and Wave (needing both) a row, Wound,
/// Choke and Kill another; TSL's Crush Opposition I-III a row and IV-VI,
/// whose IV needs III, one of their own. Wave asks for Whirlwind as well
/// as Push (`why_not_power`). Known powers the class may not pick add no
/// row. A mod's row 282 needing only Wound, as the sample mod Sith Bleed
/// adds, begins a row of its own and leaves Choke before Kill.
fn power_chart() -> (&'static str, Result<String, String>) {
    let mut classes = classes(vec![class(&[], &[])]);
    let chains = [
        (27, [23, 0]),
        (26, [23, 27]),
        (9, [50, 0]),
        (32, [50, 9]),
        (145, [144, 0]),
        (146, [144, 145]),
        (147, [146, 0]),
        (148, [147, 0]),
        (149, [147, 148]),
        // Plague lists Affliction, its row's second power, before Slow.
        (7, [45, 0]),
        (38, [7, 45]),
        (282, [50, 0]),
    ];
    for (power, needs) in chains {
        let needs = needs.map(|need| (need != 0).then_some(need));
        classes.prerequisites.insert(power, needs);
    }
    let powers = [
        23, 27, 26, 50, 9, 32, 144, 145, 146, 147, 148, 149, 45, 7, 38, 282,
    ];
    classes.classes[0].powers = powers.iter().map(|power| (1, *power)).collect();
    let class = &classes.classes[0];
    let made = classes.power_chart(class, &[]);
    let row = |powers: [u16; 3]| powers.map(Some);
    let expected = vec![
        row([23, 27, 26]),
        row([45, 7, 38]),
        row([50, 9, 32]),
        row([144, 145, 146]),
        row([147, 148, 149]),
        [Some(282), None, None],
    ];
    let wave = classes.why_not_power(class, 26, &[23], 1);
    // TSL's Force Sight (176), meditation row (202) and Force Channel form
    // (265) are known but closed to the class: the chart has no row for them.
    let with_known = classes.power_chart(class, &[23, 176, 202, 265]);
    (
        "power_chart",
        check(
            made == expected && with_known == expected && wave == Some(Unpickable::Needs(27)),
            format!(
                "{made:?}, knowing powers outside the class: {with_known:?}, Wave after Push \
                 alone: {wave:?}"
            ),
        ),
    )
}

/// A feat or power whose prerequisite is another pick of the same level,
/// as both games' level-up screens allow (TSL's executable reads a
/// prerequisite from the level's own picks too): a level with two
/// feats and two powers offers Improved Flurry with Flurry as its need and
/// Force Whirlwind with Force Push, and takes each pair in either order. A
/// level with Whirlwind alone is refused, naming Push.
fn same_level_picks() -> (&'static str, Result<String, String>) {
    let (flurry, improved, push, whirlwind) = (11, 91, 23, 27);
    let mut classes = classes(vec![class(&[flurry, improved], &[])]);
    classes.needs.insert(
        improved,
        Needs {
            feats: [Some(flurry), None],
            ..Needs::default()
        },
    );
    classes.prerequisites.insert(whirlwind, [Some(push), None]);
    let jedi = &mut classes.classes[0];
    jedi.feat_picks = vec![2; 20];
    jedi.power_picks = vec![2; 20];
    jedi.powers = vec![(1, push), (1, whirlwind)];
    let (sheet, career) = (soldier(&[]), vec![START]);
    let offered = classes.picks(&sheet, &career, 0).map(|picks| {
        (
            picks.feats,
            picks.feat_needs,
            picks.powers,
            picks.power_needs,
        )
    });
    let level = |feats: Vec<u16>, powers: Vec<u16>| Choices {
        class: 0,
        ability: Some(Ability::Strength as u8),
        feats,
        powers,
        ..Choices::default()
    };
    let both = classes
        .taken(
            &sheet,
            &career,
            &level(vec![improved, flurry], vec![whirlwind, push]),
            0,
        )
        .map(|(after, ..)| (after.feats.has(improved), after.powers.has(whirlwind)));
    let alone = classes
        .taken(&sheet, &career, &level(Vec::new(), vec![whirlwind]), 0)
        .err();
    let expected = (
        vec![flurry, improved],
        vec![(improved, vec![flurry])],
        vec![push, whirlwind],
        vec![(whirlwind, vec![push])],
    );
    (
        "same_level_picks",
        check(
            offered == Some(expected)
                && both == Ok((true, true))
                && alone == Some(Refusal::Power(whirlwind, Unpickable::Needs(push))),
            format!("offered {offered:?}, both pairs {both:?}, Whirlwind alone {alone:?}"),
        ),
    )
}

/// A power's level in its class's `spells.2da` column is held to the
/// character's total level, as both games' level-ups hold it. The Jedi
/// class here offers Force Push from level 1, Force Whirlwind from level 9
/// and Force Wave from level 15. Each case takes a Jedi level with a career
/// and names the powers that level offers. A soldier of level 8 who takes
/// up the Jedi class reaches total level 9 at the first Jedi level, so Push
/// and Whirlwind are offered there. The same character is refused Wave at
/// that level, because Wave needs total level 15.
fn power_level_total() -> (&'static str, Result<String, String>) {
    let (push, whirlwind, wave) = (23, 27, 26);
    let (soldier_class, jedi_class) = (0, 1);
    let mut classes = classes(vec![class(&[], &[]), class(&[], &[])]);
    let jedi = &mut classes.classes[usize::from(jedi_class)];
    jedi.power_picks = vec![1; 20];
    jedi.powers = vec![(1, push), (9, whirlwind), (15, wave)];
    let at = |career: &Career| {
        let mut sheet = soldier(&[]);
        sheet.level = career.iter().map(|(_, levels)| levels).sum();
        sheet
    };
    let cases: [(Career, Vec<u16>); 4] = [
        (vec![(jedi_class, 0)], vec![push]),
        (vec![(jedi_class, 8)], vec![push, whirlwind]),
        (
            vec![(soldier_class, 8), (jedi_class, 0)],
            vec![push, whirlwind],
        ),
        (
            vec![(soldier_class, 8), (jedi_class, 6)],
            vec![push, whirlwind, wave],
        ),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(career, expected)| {
            let offered = classes
                .picks(&at(career), career, jedi_class)
                .map(|picks| picks.powers);
            (offered.as_ref() != Some(expected))
                .then(|| format!("{career:?} offered {offered:?}, not {expected:?}"))
        })
        .collect();
    let career = vec![(soldier_class, 8), (jedi_class, 0)];
    let choices = Choices {
        class: jedi_class,
        powers: vec![wave],
        ..Choices::default()
    };
    let early = classes.taken(&at(&career), &career, &choices, 0).err();
    let refused = early == Some(Refusal::Power(wave, Unpickable::Level(15)));
    (
        "power_level_total",
        check(
            wrong.is_empty() && refused,
            format!("{wrong:?}, Wave at total level 9: {early:?}"),
        ),
    )
}

fn levels() -> (&'static str, Result<String, String>) {
    let toughness = feats::TOUGHNESS[0];
    let mut classes = classes(vec![
        class(&[toughness], &[]),
        class(&[], &[(1, feats::FORCE_SENSITIVE)]),
    ]);
    let take = |classes: &Classes, sheet: &Sheet, career: &Career, choices: &Choices| {
        classes
            .take(sheet, career, choices, 0)
            .map(|(sheet, ..)| sheet)
    };
    // Level 4 raises an ability: strength.
    let soldier_level = |feats| Choices {
        class: 0,
        ability: Some(Ability::Strength as u8),
        feats,
        ..Choices::default()
    };
    let career = vec![START];
    let picked = take(
        &classes,
        &soldier(&[]),
        &career,
        &soldier_level(vec![toughness]),
    );
    let wookiee = take(
        &classes,
        &soldier(&feats::WOOKIEE_TOUGHNESS[..1]),
        &career,
        &soldier_level(Vec::new()),
    );
    let jedi = take(
        &classes,
        &soldier(&[]),
        &vec![START, (1, 0)],
        &Choices {
            class: 1,
            ability: Some(Ability::Strength as u8),
            ..Choices::default()
        },
    );
    let level = 10 + 2;
    let ok = picked.is_some_and(|sheet| sheet.max_hp == HP + level + 1 + 3)
        && wookiee.is_some_and(|sheet| sheet.max_hp == HP + level + 2)
        && jedi.is_some_and(|sheet| sheet.max_fp == Sheet::dev_soldier().max_fp + 40);
    classes.needs.insert(
        toughness,
        Needs {
            abilities: [0, 0, CON + 1, 0, 0, 0],
            ..Needs::default()
        },
    );
    let short = take(
        &classes,
        &soldier(&[]),
        &career,
        &soldier_level(vec![toughness]),
    );
    let auto = classes
        .auto(&soldier(&[]), &career, 0, 0)
        .map(|choices| choices.feats);
    (
        "level_up_feats",
        check(
            ok && short.is_none() && auto == Some(Vec::new()),
            format!(
                "Toughness picked: HP {HP} → {:?}; Wookiee Toughness → {:?}; Force Sensitive's \
                 FP {:?}; needing CON {}: picked {:?}, the game's picks {auto:?}",
                picked.map(|sheet| sheet.max_hp),
                wookiee.map(|sheet| sheet.max_hp),
                jedi.map(|sheet| sheet.max_fp),
                CON + 1,
                short.map(|sheet| sheet.level)
            ),
        ),
    )
}

/// Ignore Pain I to III (150..=152) and Inner Strength I to III (169..=171):
/// 5%, 10%, 15% off weapon, grenade, Force power, and script damage, taking the
/// higher rank when both lines are held and leaving Source::Death unchanged.
fn prestige_damage_reduction() -> (&'static str, Result<String, String>) {
    let mut flat_blade = weapon(5, feats::PROFICIENCY_MELEE);
    flat_blade.die = 1;
    flat_blade.dice = 1;
    flat_blade.damage_bonus = 99;
    let assess = |known: &[u16], source: Source| {
        let mut target = with(known, [None; 2]);
        target.max_hp = 100;
        target.saves = [-128; 3];
        let blow = Blow {
            attacker: None,
            relation: Relation::Hostile,
            source,
            location: Location::Chest,
            direction: None,
            sneak: 0,
            aim: 0,
        };
        damage::assess(
            &blow,
            None,
            &target,
            FriendlyFire::Off,
            Game::Tsl,
            &mut SimRng::new(1, 7),
        )
        .damage
    };
    let sets: [&[u16]; 8] = [
        &[],
        &feats::IGNORE_PAIN[..1],
        &feats::IGNORE_PAIN[..2],
        &feats::IGNORE_PAIN[..3],
        &feats::INNER_STRENGTH[..1],
        &feats::INNER_STRENGTH[..2],
        &feats::INNER_STRENGTH[..3],
        &[feats::IGNORE_PAIN[1], feats::INNER_STRENGTH[2]],
    ];
    let weapon_got: Vec<i32> = sets
        .iter()
        .map(|known| {
            assess(
                known,
                Source::Weapon {
                    weapon: flat_blade,
                    cadence_ms: damage::WHOLE_CADENCE_MS,
                    share: 1000,
                    area: false,
                    second: None,
                    sure: true,
                },
            )
        })
        .collect();
    let grenade_got: Vec<i32> = sets
        .iter()
        .map(|known| {
            assess(
                known,
                Source::Blast {
                    row: crate::combat::spells::ITEM_ABILITY_GRENADE_THERMAL_DETONATOR,
                },
            )
        })
        .collect();
    let power_got: Vec<i32> = sets
        .iter()
        .map(|known| {
            assess(
                known,
                Source::Power {
                    points: 100,
                    extra: 0,
                    area: false,
                    pushes: false,
                    damage_type: None,
                },
            )
        })
        .collect();
    let script_got: Vec<i32> = sets
        .iter()
        .map(|known| {
            assess(
                known,
                Source::Script {
                    damage: 100,
                    damage_type: None,
                    cast: false,
                    shot: None,
                    staged: false,
                },
            )
        })
        .collect();
    let death_got: Vec<i32> = sets
        .iter()
        .map(|known| assess(known, Source::Death))
        .collect();
    let want_hundred = vec![10000, 9500, 9000, 8500, 9500, 9000, 8500, 8500];
    let want_grenade = vec![6000, 5700, 5400, 5100, 5700, 5400, 5100, 5100];
    let want_death = vec![damage::DEATH_BLOW; sets.len()];
    let ok = weapon_got == want_hundred
        && grenade_got == want_grenade
        && power_got == want_hundred
        && script_got == want_hundred
        && death_got == want_death;
    (
        "prestige_damage_reduction",
        check(
            ok,
            format!(
                "weapon {weapon_got:?}, grenade {grenade_got:?}, power {power_got:?}, \
                 script {script_got:?}, death {death_got:?}"
            ),
        ),
    )
}

/// Increase Combat Damage I to III (153..=155, all weapons) and Increase Melee
/// Damage I to III (172..=174, non-ranged weapons).
fn prestige_increase_damage() -> (&'static str, Result<String, String>) {
    use crate::combat::sheet::{Delivery, SaberShape};
    let blaster = weapon(12, feats::PROFICIENCY_BLASTER);
    let saber = Weapon {
        delivery: Delivery::Saber(SaberShape::Single),
        ..weapon(9, feats::PROFICIENCY_LIGHTSABER)
    };
    let blade = weapon(5, feats::PROFICIENCY_MELEE);
    let baton = Weapon {
        delivery: Delivery::Baton,
        ..weapon(1, feats::PROFICIENCY_MELEE)
    };
    let unarmed = Weapon::UNARMED;
    let extra = |known: &[u16], w: &Weapon| {
        let base = damage::damage_range(&with(&[], [Some(*w), None]), w).0;
        damage::damage_range(&with(known, [Some(*w), None]), w).0 - base
    };
    let combat: Vec<[i64; 2]> = [
        &[][..],
        &feats::INCREASE_COMBAT_DAMAGE[..1],
        &feats::INCREASE_COMBAT_DAMAGE[..2],
        &feats::INCREASE_COMBAT_DAMAGE[..3],
    ]
    .iter()
    .map(|known| [extra(known, &blaster), extra(known, &saber)])
    .collect();
    let melee: Vec<[i64; 5]> = [
        &[][..],
        &feats::INCREASE_MELEE_DAMAGE[..1],
        &feats::INCREASE_MELEE_DAMAGE[..2],
        &feats::INCREASE_MELEE_DAMAGE[..3],
    ]
    .iter()
    .map(|known| {
        [
            extra(known, &blaster),
            extra(known, &saber),
            extra(known, &blade),
            extra(known, &baton),
            extra(known, &unarmed),
        ]
    })
    .collect();
    let want_combat = vec![[0, 0], [2, 2], [4, 4], [6, 6]];
    let want_melee = vec![
        [0, 0, 0, 0, 0],
        [0, 2, 2, 2, 2],
        [0, 4, 4, 4, 4],
        [0, 6, 6, 6, 6],
    ];
    (
        "prestige_increase_damage",
        check(
            combat == want_combat && melee == want_melee,
            format!(
                "combat (blaster, saber) {combat:?}; melee (blaster, saber, blade, baton, fists) {melee:?}"
            ),
        ),
    )
}

/// Superior Weapon Focus Lightsaber I to III (156..=158): +1, +2, +3 to hit
/// with lightsabers by highest rank held (even rank II alone), stacking with
/// Weapon Focus Lightsaber.
fn superior_weapon_focus_lightsaber() -> (&'static str, Result<String, String>) {
    use crate::combat::sheet::{Delivery, SaberShape};
    let saber = Weapon {
        delivery: Delivery::Saber(SaberShape::Single),
        focus: Some(feats::WEAPON_FOCUS_LIGHTSABER),
        ..weapon(9, feats::PROFICIENCY_LIGHTSABER)
    };
    let blade = weapon(5, feats::PROFICIENCY_MELEE);
    let blaster = weapon(12, feats::PROFICIENCY_BLASTER);
    let base_saber = damage::attack_bonus(
        &with(&[feats::PROFICIENCY_LIGHTSABER], [None; 2]),
        &saber,
        Game::Tsl,
    );
    let hit =
        |known: &[u16], w: &Weapon| damage::attack_bonus(&with(known, [None; 2]), w, Game::Tsl);
    let saber_diff: Vec<i32> = [
        &[][..],
        &[feats::SUPERIOR_WEAPON_FOCUS_LIGHTSABER[0]],
        &[feats::SUPERIOR_WEAPON_FOCUS_LIGHTSABER[1]],
        &feats::SUPERIOR_WEAPON_FOCUS_LIGHTSABER[..],
        &[
            feats::WEAPON_FOCUS_LIGHTSABER,
            feats::SUPERIOR_WEAPON_FOCUS_LIGHTSABER[1],
        ],
    ]
    .iter()
    .map(|known| {
        let mut all = vec![feats::PROFICIENCY_LIGHTSABER];
        all.extend_from_slice(known);
        hit(&all, &saber) - base_saber
    })
    .collect();
    let other_diff = [
        hit(
            &[
                feats::PROFICIENCY_MELEE,
                feats::SUPERIOR_WEAPON_FOCUS_LIGHTSABER[2],
            ],
            &blade,
        ) - hit(&[feats::PROFICIENCY_MELEE], &blade),
        hit(
            &[
                feats::PROFICIENCY_BLASTER,
                feats::SUPERIOR_WEAPON_FOCUS_LIGHTSABER[2],
            ],
            &blaster,
        ) - hit(&[feats::PROFICIENCY_BLASTER], &blaster),
    ];
    (
        "superior_weapon_focus_lightsaber",
        check(
            saber_diff == [0, 1, 2, 3, 3] && other_diff == [0, 0],
            format!("saber diffs {saber_diff:?}, blade/blaster diffs {other_diff:?}"),
        ),
    )
}

/// Deflect (168): +1 + (weapon_master_level - 1) / 2 deflection bonus on a
/// lightsaber, probabilistic bolt-level remainder roll against Precise Shot V,
/// level progression updates, and old-snapshot compatibility.
fn weapon_master_deflect() -> (&'static str, Result<String, String>) {
    use crate::combat::saber::defence;
    use crate::combat::sheet::{Delivery, SaberShape};
    use crate::wire::{Reader, Versions, Writer};
    let saber = Weapon {
        delivery: Delivery::Saber(SaberShape::Single),
        ..weapon(9, feats::PROFICIENCY_LIGHTSABER)
    };
    let blade = weapon(5, feats::PROFICIENCY_MELEE);
    let bonus_for = |known: &[u16], level: u8, held: Option<Weapon>| {
        let mut sheet = with(known, [held, None]);
        sheet.weapon_master_level = level;
        damage::in_hand(&sheet, 0).deflect
    };
    let levels = [1u8, 5, 9, 15];
    let deflects: Vec<i8> = levels
        .iter()
        .map(|&lvl| bonus_for(&[feats::DEFLECT], lvl, Some(saber)))
        .collect();
    let no_feat = bonus_for(&[], 15, Some(saber));
    let no_saber = [
        bonus_for(&[feats::DEFLECT], 15, Some(blade)),
        bonus_for(&[feats::DEFLECT], 15, None),
    ];
    let precise_v = passive::deflect_penalty(
        &Rows::default().with(feats::PRECISE_SHOT[4]),
        &weapon(12, feats::PROFICIENCY_BLASTER),
    );
    let mut rng = SimRng::new(42, 7);
    let draws = 5000usize;
    let mut share = |def: u8, bonus: i8, want: u8| -> usize {
        (0..draws)
            .filter(|_| defence::bolt_level_roll(def, bonus, &mut rng) == want)
            .count()
    };
    let approx = |count: usize, pct: usize| {
        let exp = draws * pct / 100;
        count.abs_diff(exp) <= draws * 4 / 100
    };
    let roll_ok = approx(share(1, deflects[0], 2), 20)
        && approx(share(1, deflects[1], 2), 60)
        && share(1, deflects[2], 2) == draws
        && approx(share(1, deflects[3], 3), 60)
        && approx(share(1, deflects[3], 2), 40)
        && approx(
            share(2, passive::deflect_after(deflects[0], precise_v), 1),
            20,
        )
        && approx(
            share(2, passive::deflect_after(deflects[1], precise_v), 1),
            60,
        )
        && share(2, passive::deflect_after(deflects[2], precise_v), 1) == draws
        && approx(
            share(2, passive::deflect_after(deflects[3], precise_v), 2),
            60,
        )
        && approx(
            share(2, passive::deflect_after(deflects[3], precise_v), 1),
            40,
        );

    let mut list = vec![class(&[], &[]); usize::from(crate::levels::JEDI_WEAPON_MASTER) + 1];
    list[3] = class(&[feats::TOUGHNESS[0]], &[]);
    list[usize::from(crate::levels::JEDI_WEAPON_MASTER)] = class(&[], &[]);
    let table = classes(list);
    let jwm = crate::levels::JEDI_WEAPON_MASTER;
    let start_career = vec![(3, 3), (jwm, 0)];
    let taken_level = table
        .taken(
            &soldier(&[]),
            &start_career,
            &Choices {
                class: jwm,
                ability: Some(Ability::Strength as u8),
                ..Choices::default()
            },
            0,
        )
        .map(|(sheet, ..)| sheet.weapon_master_level);
    let grown = table.grown_to(&soldier(&[]), &vec![(3, 3)], &vec![(3, 3), (jwm, 5)]);

    let mut snap_sheet = Sheet::dev_soldier();
    snap_sheet.weapon_master_level = 9;
    let old_versions = Versions {
        snapshot: crate::since::snapshot::FEAT_MISSING_FEATS.1 - 1,
        ..Versions::THIS_BUILD
    };
    let mut old_out = Writer::default();
    crate::snapshot::encode_sheet_as(&snap_sheet, &mut old_out, old_versions);
    let old_read = crate::snapshot::decode_sheet(
        &mut Reader::new("probe", &old_out.0).with_versions(old_versions),
    )
    .map(|sheet| sheet.weapon_master_level);
    let mut now_out = Writer::default();
    crate::snapshot::encode_sheet(&snap_sheet, &mut now_out);
    let now_read = crate::snapshot::decode_sheet(&mut Reader::new("probe", &now_out.0))
        .map(|sheet| sheet.weapon_master_level);

    let ok = deflects == [1, 3, 5, 8]
        && no_feat == 0
        && no_saber == [0, 0]
        && roll_ok
        && taken_level == Ok(1)
        && grown.weapon_master_level == 5
        && old_read == Ok(0)
        && now_read == Ok(9);
    (
        "weapon_master_deflect",
        check(
            ok,
            format!(
                "deflects {deflects:?}, no_feat {no_feat}, no_saber {no_saber:?}, roll_ok {roll_ok}, \
                 taken {taken_level:?}, grown {}, old {old_read:?}, now {now_read:?}",
                grown.weapon_master_level
            ),
        ),
    )
}

/// KOTOR 2's companion feat columns: Kreia and Bao-Dur forbid picks that the
/// Exile can take, Handmaiden catches up and receives Echani Strike at total
/// character levels across multiclasses, Hanharr gains Wookiee Toughness II/III
/// at levels 9 and 17 (and on load catch-up without retroactive HP), and
/// KOTOR 1 keeps its class digest unchanged when `companions` is empty.
fn companion_feat_columns() -> (&'static str, Result<String, String>) {
    use crate::levels::CompanionFeats;
    use crate::save::Save;
    use crate::script::party::{Kept, Npc};
    use crate::wire::Writer;
    use std::collections::BTreeMap;

    let (soldier_feats, jedi_feats) = (&[3u16, 4, 5, 6, 84], &[3u16, 4, 5, 84]);
    let mut table = classes(vec![class(soldier_feats, &[]), class(jedi_feats, &[])]);
    table.classes[0].class_skills = [true; SKILLS];
    let mut with_companions = table.clone();
    with_companions.companions = BTreeMap::from([
        (
            1u8, // Bao-Dur
            CompanionFeats {
                granted: vec![],
                forbidden: vec![6],
            },
        ),
        (
            4u8, // Handmaiden
            CompanionFeats {
                granted: vec![(5, 209), (11, 210)],
                forbidden: vec![],
            },
        ),
        (
            6u8, // Kreia
            CompanionFeats {
                granted: vec![],
                forbidden: vec![3, 9, 85],
            },
        ),
        (
            10u8, // Hanharr
            CompanionFeats {
                granted: vec![(1, 231), (9, 224), (17, 225)],
                forbidden: vec![],
            },
        ),
    ]);

    let kreia_sheet = soldier(&[]);
    let kreia_why = with_companions.why_not_feat_for(
        &with_companions.classes[0],
        3,
        &[],
        &kreia_sheet,
        Some(6),
    );
    let exile_why =
        with_companions.why_not_feat_for(&with_companions.classes[0], 3, &[], &kreia_sheet, None);
    let kreia_picks = with_companions
        .picks_for(&kreia_sheet, &vec![(0, 3)], 0, Some(6))
        .expect("kreia picks");
    let exile_picks = with_companions
        .picks_for(&kreia_sheet, &vec![(0, 3)], 0, None)
        .expect("exile picks");
    let kreia_auto = with_companions
        .auto_for(&kreia_sheet, &vec![(0, 3)], 0, 0, Some(6))
        .expect("kreia auto");
    let kreia_taken = with_companions
        .taken_for(
            &kreia_sheet,
            &vec![(0, 3)],
            &Choices {
                class: 0,
                ability: Some(Ability::Strength as u8),
                feats: vec![3],
                ..Choices::default()
            },
            0,
            Some(6),
        )
        .err();
    let kreia_ok = kreia_why == Some(Unpickable::NotTheClass)
        && exile_why.is_none()
        && !kreia_picks.feats.contains(&3)
        && exile_picks.feats.contains(&3)
        && !kreia_picks.chart.iter().flatten().any(|f| *f == Some(3))
        && exile_picks.chart.iter().flatten().any(|f| *f == Some(3))
        && !kreia_auto.feats.contains(&3)
        && kreia_taken == Some(Refusal::Feat(3, Unpickable::NotTheClass));

    let baodur_picks = with_companions
        .picks_for(&kreia_sheet, &vec![(0, 3)], 0, Some(1))
        .expect("bao-dur picks");
    let baodur_ok = !baodur_picks.feats.contains(&6)
        && !baodur_picks.chart.iter().flatten().any(|f| *f == Some(6))
        && exile_picks.feats.contains(&6);

    let handmaiden_base = Sheet {
        level: 10,
        bab: 10,
        ..soldier(&[])
    };
    let (handmaiden_after, _, _) = with_companions
        .taken_for(
            &handmaiden_base,
            &vec![(0, 6), (1, 4)],
            &Choices {
                class: 1,
                ..Choices::default()
            },
            0,
            Some(4),
        )
        .expect("handmaiden level 11");
    let handmaiden_ok = handmaiden_after.level == 11
        && handmaiden_after.feats.has(209)
        && handmaiden_after.feats.has(210);

    let hanharr_at = |lvl: u8| Sheet {
        level: lvl,
        bab: lvl,
        ..soldier(&[])
    };
    let (hanharr9, _, _) = with_companions
        .taken_for(
            &hanharr_at(8),
            &vec![(0, 8)],
            &Choices {
                class: 0,
                ..Choices::default()
            },
            0,
            Some(10),
        )
        .expect("hanharr 9");
    let (hanharr17, _, _) = with_companions
        .taken_for(
            &hanharr_at(16),
            &vec![(0, 16)],
            &Choices {
                class: 0,
                ..Choices::default()
            },
            0,
            Some(10),
        )
        .expect("hanharr 17");
    let hanharr_levels_ok =
        hanharr9.feats.has(224) && !hanharr9.feats.has(225) && hanharr17.feats.has(225);

    let digest_of = |c: &Classes| {
        let mut w = Writer::default();
        c.digest_into(&mut w);
        w.0
    };
    let digest_ok = digest_of(&table)
        == digest_of(&Classes {
            companions: BTreeMap::new(),
            ..table.clone()
        })
        && digest_of(&table) != digest_of(&with_companions);

    let mut save_ok = false;
    let ground = crate::determinism::proving_ground();
    if let Some(module) = ground.module() {
        let mut data = (**module).clone();
        let hanharr_sheet = Sheet {
            level: 12,
            bab: 12,
            max_hp: 120,
            ..soldier(&[feats::WOOKIEE_TOUGHNESS[0]])
        };
        data.placements
            .push(Placement::Own(crate::module::ObjectData {
                sheet: Some(hanharr_sheet),
                classes: vec![(0, 12)],
                template: "hanharr".into(),
                ..crate::module::ObjectData::bare(
                    ObjectKind::Creature,
                    "hanharr",
                    data.entry.position,
                )
            }));
        let level = ground.with_module(data).with_scripts(
            crate::probe::library("", [] as [(&str, _); 0]).with_classes(with_companions),
        );
        if let Ok(mut world) = SimWorld::new(WorldConfig::one_seat(), level.clone()) {
            let snap = world.snapshot();
            let hanharr_id = {
                let instances = crate::Instances::in_snapshot(&level, &snap);
                snap.entities
                    .iter()
                    .find(|e| {
                        instances
                            .of_entity(e)
                            .is_some_and(|facts| facts.tag == "hanharr")
                    })
                    .map(|e| e.id)
            };
            if let Some(hanharr_id) = hanharr_id {
                let mut script = world.script_state().clone();
                script.party.available.insert(
                    10,
                    Npc {
                        template: "hanharr".into(),
                        object: Some(hanharr_id.0),
                        kept: Some(Kept {
                            from: hanharr_id.0,
                            sheet: hanharr_sheet,
                            hp: 12000,
                            fp: 0,
                            worn: None,
                            look: Default::default(),
                        }),
                        template_data: None,
                    },
                );
                let save = Save {
                    hz: crate::TICK_HZ,
                    level: level.id(),
                    snapshot: snap,
                    script,
                    stances: world.stance_ids(),
                    power_labels: world.power_labels(),
                    feat_labels: world.feat_labels(),
                    mods: world.saved_mods(),
                };
                if let Ok(mut loaded) = save.world(&level, 1, None) {
                    let loaded_snap = loaded.snapshot();
                    let live_sheet = loaded_snap.get(hanharr_id).and_then(|e| e.sheet);
                    let kept_sheet = loaded
                        .script_state()
                        .party
                        .available
                        .get(&10)
                        .and_then(|npc| npc.kept.map(|kept| kept.sheet));
                    save_ok = live_sheet.is_some_and(|s| s.feats.has(224) && s.max_hp == 120)
                        && kept_sheet.is_some_and(|s| s.feats.has(224) && s.max_hp == 120);
                }
            }
        }
    }

    (
        "companion_feat_columns",
        check(
            kreia_ok && baodur_ok && handmaiden_ok && hanharr_levels_ok && digest_ok && save_ok,
            format!(
                "kreia {kreia_ok}, baodur {baodur_ok}, handmaiden {handmaiden_ok}, \
                 hanharr {hanharr_levels_ok}, digest {digest_ok}, save {save_ok}"
            ),
        ),
    )
}

/// Echani Strike I to III: 1d4/2d4/3d4 extra unarmed damage (stacking with
/// Unarmed Specialist, highest rank only), 10%/15%/20% knockdown scaled by
/// round share against Fortitude DC 15 + attacker's level, blocked by
/// knockdown immunity.
fn echani_strike() -> (&'static str, Result<String, String>) {
    let unarmed = Weapon {
        dice: 1,
        die: 4,
        delivery: Delivery::Unarmed,
        damage_types: 1 << type_rows::BLUDGEONING,
        ..Weapon::UNARMED
    };
    let melee = weapon(5, feats::PROFICIENCY_MELEE);
    let pistol = weapon(12, feats::PROFICIENCY_BLASTER);
    let mut base_att = Sheet {
        level: 10,
        ..with(&[], [None; 2])
    };
    base_att.abilities[Ability::Strength as usize] = 10;
    let base_min = damage::weapon_roll(&unarmed, Some(&base_att), &mut |_| 1);
    let base_max = damage::weapon_roll(&unarmed, Some(&base_att), &mut |sides| i64::from(sides));

    let min_max = |known: &[u16], w: &Weapon| {
        let mut att = with(known, [None; 2]);
        att.abilities[Ability::Strength as usize] = 10;
        (
            damage::weapon_roll(w, Some(&att), &mut |_| 1),
            damage::weapon_roll(w, Some(&att), &mut |sides| i64::from(sides)),
        )
    };
    let ranks_ok = min_max(&[feats::ECHANI_STRIKE[0]], &unarmed) == (base_min + 1, base_max + 4)
        && min_max(&[feats::ECHANI_STRIKE[1]], &unarmed) == (base_min + 2, base_max + 8)
        && min_max(&[feats::ECHANI_STRIKE[2]], &unarmed) == (base_min + 3, base_max + 12)
        && min_max(
            &[feats::ECHANI_STRIKE[0], feats::ECHANI_STRIKE[2]],
            &unarmed,
        ) == (base_min + 3, base_max + 12)
        && min_max(
            &[feats::ECHANI_STRIKE[0], feats::UNARMED_SPECIALIST[0]],
            &unarmed,
        ) == (base_min + 2, base_max + 8)
        && min_max(&[feats::ECHANI_STRIKE[2]], &melee) == min_max(&[], &melee)
        && min_max(&[feats::ECHANI_STRIKE[2]], &pistol) == min_max(&[], &pistol);

    let weak = Sheet {
        saves: [-20; 3],
        ..soldier(&[])
    };
    let tough = Sheet {
        saves: [40; 3],
        ..soldier(&[])
    };
    let mut rng = SimRng::new(7, 1);
    let mut roll_rate = |rank: usize, share: u32, target: &Sheet, immune: bool, n: u32| -> u32 {
        let mut att = base_att;
        att.feats = att.feats.with(feats::ECHANI_STRIKE[rank]);
        let mut fighter = crate::combat::Fighter::of(target);
        if immune {
            fighter.effects.add(
                Lasting {
                    modifies: Modifies::Immunity,
                    amount: 0,
                    of: immunity::KNOCKDOWN,
                    until: 10_000,
                    spell: u16::MAX,
                    by: 0,
                    id: 1,
                    at: 0,
                    third: 0,
                    subtype: Default::default(),
                },
                0,
            );
        }
        (0..n)
            .filter(|_| {
                gear::feat_on_hits(&att, &unarmed, target, &fighter, (0, share), &mut rng)
                    .contains(&Struck::Knockdown)
            })
            .count() as u32
    };
    let slow_counts = [
        roll_rate(0, 1000, &weak, false, 1000),
        roll_rate(1, 1000, &weak, false, 1000),
        roll_rate(2, 1000, &weak, false, 1000),
    ];
    let fast_count = roll_rate(2, 200, &weak, false, 5000);
    let saved_count = roll_rate(2, 1000, &tough, false, 200);
    let immune_count = roll_rate(2, 1000, &weak, true, 200);
    let rates_ok = (65..=135).contains(&slow_counts[0])
        && (110..=190).contains(&slow_counts[1])
        && (160..=240).contains(&slow_counts[2])
        && (150..=250).contains(&fast_count)
        && saved_count <= 5
        && immune_count == 0;
    (
        "echani_strike",
        check(
            ranks_ok && rates_ok,
            format!(
                "ranks {ranks_ok}, slow {slow_counts:?}, fast {fast_count}/5000, \
                 saved {saved_count}, immune {immune_count}"
            ),
        ),
    )
}

/// Repulsor, Electrical and Gravitonic Strike: 1d6/2d6/3d6 electrical unarmed
/// damage taken through target's electrical guard, plus 10%/15%/20% Slow for
/// 2 rounds scaled by share vs Fortitude DC 15 + attacker's level, blocked by
/// Slow immunity.
fn repulsor_strike() -> (&'static str, Result<String, String>) {
    let unarmed = Weapon {
        dice: 1,
        die: 4,
        delivery: Delivery::Unarmed,
        damage_types: 1 << type_rows::BLUDGEONING,
        ..Weapon::UNARMED
    };
    let melee = weapon(5, feats::PROFICIENCY_MELEE);
    let mut base_att = Sheet {
        level: 10,
        ..with(&[], [None; 2])
    };
    base_att.abilities[Ability::Strength as usize] = 10;
    let plain_target = soldier(&[]);
    let mut elec_res = soldier(&[]);
    elec_res.guards.resist[usize::from(type_rows::ELECTRICAL)] = 30;

    let dmg = |known: &[u16], w: &Weapon, tgt: &Sheet| {
        let mut att = with(known, [None; 2]);
        att.abilities[Ability::Strength as usize] = 10;
        let (min_d, _) =
            damage::weapon_damage(w, Some(&att), tgt, 1, false, 0, Game::Tsl, &mut |_| 1);
        let (max_d, _) =
            damage::weapon_damage(w, Some(&att), tgt, 1, false, 0, Game::Tsl, &mut |s| {
                i64::from(s)
            });
        (min_d, max_d)
    };
    let base_d = dmg(&[], &unarmed, &plain_target);
    let melee_base = dmg(&[], &melee, &plain_target);
    let dmg_ok = dmg(&[feats::REPULSOR_STRIKE[0]], &unarmed, &plain_target)
        == (base_d.0 + 1, base_d.1 + 6)
        && dmg(&[feats::REPULSOR_STRIKE[1]], &unarmed, &plain_target)
            == (base_d.0 + 2, base_d.1 + 12)
        && dmg(&[feats::REPULSOR_STRIKE[2]], &unarmed, &plain_target)
            == (base_d.0 + 3, base_d.1 + 18)
        && dmg(&[feats::REPULSOR_STRIKE[2]], &unarmed, &elec_res) == base_d
        && dmg(&[feats::REPULSOR_STRIKE[2]], &melee, &plain_target) == melee_base;

    let weak = Sheet {
        saves: [-20; 3],
        ..soldier(&[])
    };
    let tough = Sheet {
        saves: [40; 3],
        ..soldier(&[])
    };
    let mut rng = SimRng::new(11, 3);
    let want = Struck::Slow(2 * damage::ROUND_MS);
    let mut roll_rate = |rank: usize, share: u32, target: &Sheet, immune: bool, n: u32| -> u32 {
        let mut att = base_att;
        att.feats = att.feats.with(feats::REPULSOR_STRIKE[rank]);
        let mut fighter = crate::combat::Fighter::of(target);
        if immune {
            fighter.effects.add(
                Lasting {
                    modifies: Modifies::Immunity,
                    amount: 0,
                    of: immunity::SLOW,
                    until: 10_000,
                    spell: u16::MAX,
                    by: 0,
                    id: 1,
                    at: 0,
                    third: 0,
                    subtype: Default::default(),
                },
                0,
            );
        }
        (0..n)
            .filter(|_| {
                gear::feat_on_hits(&att, &unarmed, target, &fighter, (0, share), &mut rng)
                    .contains(&want)
            })
            .count() as u32
    };
    let slow_counts = [
        roll_rate(0, 1000, &weak, false, 1000),
        roll_rate(1, 1000, &weak, false, 1000),
        roll_rate(2, 1000, &weak, false, 1000),
    ];
    let fast_count = roll_rate(2, 200, &weak, false, 5000);
    let saved_count = roll_rate(2, 1000, &tough, false, 200);
    let immune_count = roll_rate(2, 1000, &weak, true, 200);
    let rates_ok = (65..=135).contains(&slow_counts[0])
        && (110..=190).contains(&slow_counts[1])
        && (160..=240).contains(&slow_counts[2])
        && (150..=250).contains(&fast_count)
        && saved_count <= 5
        && immune_count == 0;
    (
        "repulsor_strike",
        check(
            dmg_ok && rates_ok,
            format!(
                "damage {dmg_ok}, slow {slow_counts:?}, fast {fast_count}/5000, \
                 saved {saved_count}, immune {immune_count}"
            ),
        ),
    )
}

/// Assassin Protocols I to III: on a critical hit leaving target alive, 20%
/// scaled by share vs Fortitude DC 10 + attacker's level to lose 1/4, 1/3 or
/// 1/2 remaining HP; plot creatures take 0; Min1HP stops at 100 (1 HP).
fn assassin_protocols() -> (&'static str, Result<String, String>) {
    let weak = Sheet {
        saves: [-20; 3],
        ..soldier(&[])
    };
    let tough = Sheet {
        saves: [40; 3],
        ..soldier(&[])
    };
    let plot = Sheet {
        flags: flags::PLOT,
        saves: [-20; 3],
        ..soldier(&[])
    };
    let min_one = Sheet {
        flags: flags::MIN_ONE_HP,
        saves: [-20; 3],
        ..soldier(&[])
    };
    let att_rank = |rank: usize| Sheet {
        level: 10,
        ..with(&[feats::ASSASSIN_PROTOCOLS[rank]], [None; 2])
    };
    let first_loss = |att: &Sheet, tgt: &Sheet, rem: i32| {
        let mut rng = SimRng::new(19, 5);
        (0..200)
            .find_map(|_| {
                let l = gear::assassin_protocol_loss(att, tgt, rem, 1000, &mut rng);
                (l > 0).then_some(l)
            })
            .unwrap_or(0)
    };
    let mut tough_rng = SimRng::new(23, 7);
    let tough_hits = (0..200)
        .filter(|_| {
            gear::assassin_protocol_loss(&att_rank(2), &tough, 4000, 1000, &mut tough_rng) > 0
        })
        .count();
    let fractions_ok = first_loss(&att_rank(0), &weak, 4000) == 1000
        && first_loss(&att_rank(1), &weak, 3000) == 1000
        && first_loss(&att_rank(2), &weak, 4000) == 2000
        && tough_hits <= 5
        && first_loss(&att_rank(2), &plot, 4000) == 0
        && first_loss(&att_rank(2), &min_one, 150) == 50;

    let hk = att_rank(2);
    let mut rng_slow = SimRng::new(31, 9);
    let mut rng_fast = SimRng::new(31, 9);
    let fast_share = gear::round_share(200, 1000);
    let slow_triggers = (0..3000)
        .filter(|_| gear::assassin_protocol_loss(&hk, &weak, 4000, 1000, &mut rng_slow) > 0)
        .count();
    let fast_triggers = (0..45_000)
        .filter(|_| gear::assassin_protocol_loss(&hk, &weak, 4000, fast_share, &mut rng_fast) > 0)
        .count();
    let rates_ok = (500..=700).contains(&slow_triggers) && (500..=700).contains(&fast_triggers);
    (
        "assassin_protocols",
        check(
            fractions_ok && rates_ok,
            format!(
                "fractions {fractions_ok}, slow {slow_triggers}/3000, fast {fast_triggers}/45000"
            ),
        ),
    )
}

/// Shield Breaker: offered in bar & wheel for melee/unarmed (not blaster),
/// toggled by Action::Feat (both avatar and companion AI against shielded foe),
/// collapses active energy shield on hit, and clears after one strike.
fn shield_breaker() -> (&'static str, Result<String, String>) {
    let blade = weapon(5, feats::PROFICIENCY_MELEE);
    let pistol = weapon(12, feats::PROFICIENCY_BLASTER);
    let unarmed_sb = with(&[feats::SHIELD_BREAKER], [None; 2]);
    let melee_sb = with(&[feats::SHIELD_BREAKER], [Some(blade), None]);
    let gun_sb = with(&[feats::SHIELD_BREAKER], [Some(pistol), None]);
    let ui_ok = Rules::with(Game::Tsl, None, (false, &[]), |rules| {
        let on_bar = bar::assignable(&unarmed_sb, rules)
            .contains(&Content::Feat(FeatLine::ShieldBreaker))
            && bar::assignable(&melee_sb, rules).contains(&Content::Feat(FeatLine::ShieldBreaker));
        let on_wheel_melee = bar::wheel(&melee_sb, rules, 0, &|_| false)
            .contains(&Content::Feat(FeatLine::ShieldBreaker));
        let on_wheel_unarmed = bar::wheel(&unarmed_sb, rules, 0, &|_| false)
            .contains(&Content::Feat(FeatLine::ShieldBreaker));
        let off_gun = !bar::wheel(&gun_sb, rules, 0, &|_| false)
            .contains(&Content::Feat(FeatLine::ShieldBreaker));
        on_bar && on_wheel_melee && on_wheel_unarmed && off_gun
    });

    let mut action_ok = false;
    let mut collapse_ok = false;
    let mut ai_ok = false;
    let ground = crate::determinism::proving_ground();
    if let Some(module) = ground.module() {
        let mut data = (**module).clone();
        data.repute = crate::module::Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
        let foe_sheet = Sheet {
            faction: factions::HOSTILE_1,
            max_hp: 200,
            weapons: [None; 2],
            ..soldier(&[])
        };
        let baodur_sheet = Sheet {
            faction: factions::PLAYER,
            level: 6,
            bab: 6,
            max_hp: 200,
            weapons: [None; 2],
            ..soldier(&[feats::SHIELD_BREAKER])
        };
        data.placements
            .push(Placement::Own(crate::module::ObjectData {
                sheet: Some(foe_sheet),
                classes: vec![(0, 6)],
                template: "foe".into(),
                ..crate::module::ObjectData::bare(
                    ObjectKind::Creature,
                    "foe",
                    [
                        data.entry.position[0] + 2.5,
                        data.entry.position[1],
                        data.entry.position[2],
                    ],
                )
            }));
        data.placements
            .push(Placement::Own(crate::module::ObjectData {
                sheet: Some(baodur_sheet),
                classes: vec![(0, 6)],
                template: "baodur".into(),
                ..crate::module::ObjectData::bare(
                    ObjectKind::Creature,
                    "baodur",
                    [
                        data.entry.position[0] + 1.5,
                        data.entry.position[1],
                        data.entry.position[2],
                    ],
                )
            }));
        let level = ground.with_module(data);
        if let Ok(mut world) = SimWorld::new(WorldConfig::one_seat(), level.clone()) {
            let snap = world.snapshot();
            let instances = crate::Instances::in_snapshot(&level, &snap);
            let find_tag = |tag: &str| {
                snap.entities
                    .iter()
                    .find(|e| instances.of_entity(e).is_some_and(|f| f.tag == tag))
                    .map(|e| e.id)
            };
            if let (Some(foe_id), Some(baodur_id)) = (find_tag("foe"), find_tag("baodur")) {
                // Give Seat 0 Shield Breaker and toggle Action::Feat.
                let mut pc_id = None;
                let mut q = world.world.query::<(
                    &Id,
                    Option<&crate::world::Avatar>,
                    &mut crate::world::PlayerSheet,
                    &mut Fighting,
                )>();
                for (id, avatar, mut sheet, mut fighting) in q.iter_mut(&mut world.world) {
                    if avatar.is_some() {
                        pc_id = Some(id.0);
                        sheet.0.weapons = [None; 2];
                        sheet.0.feats = sheet.0.feats.with(feats::SHIELD_BREAKER);
                    } else if id.0 == foe_id {
                        fighting.0.pack.shield = Some(Shielded::item(1, !0, 10_000, 100_000));
                    }
                }
                if let Some(pc_id) = pc_id {
                    let mut input = TickInput::default();
                    input.insert(Seat(0), crate::Command::default());
                    input.act(
                        Seat(0),
                        Action::Feat {
                            hand: 0,
                            line: FeatLine::ShieldBreaker,
                        },
                    );
                    let s1 = crate::step(&mut world, 1, &input, 8, StepReason::Authority);
                    let armed = s1
                        .get(pc_id)
                        .and_then(|e| e.fighter)
                        .is_some_and(|f| f.shield_breaker);
                    let s2 = crate::step(&mut world, 2, &input, 8, StepReason::Authority);
                    let disarmed = s2
                        .get(pc_id)
                        .and_then(|e| e.fighter)
                        .is_some_and(|f| !f.shield_breaker);
                    action_ok = armed && disarmed;

                    // Re-arm and strike the shielded foe in world::harm.
                    let _ = crate::step(&mut world, 3, &input, 8, StepReason::Authority);
                    world
                        .world
                        .resource_mut::<super::Hits>()
                        .0
                        .push(super::Hit {
                            attacker: pc_id,
                            target: foe_id,
                            source: Source::Weapon {
                                weapon: Weapon::UNARMED,
                                cadence_ms: 3000,
                                share: 1000,
                                area: false,
                                second: None,
                                sure: true,
                            },
                            point: None,
                            direction: None,
                        });
                    let s4 = crate::step(
                        &mut world,
                        4,
                        &TickInput::default(),
                        8,
                        StepReason::Authority,
                    );
                    let dropped = s4
                        .get(foe_id)
                        .and_then(|e| e.fighter)
                        .is_some_and(|f| f.pack.shield.is_none())
                        && s4
                            .get(pc_id)
                            .and_then(|e| e.fighter)
                            .is_some_and(|f| !f.shield_breaker);
                    // Put another shield back on foe and hit without re-arming: stays up.
                    let mut q = world.world.query::<(&Id, &mut Fighting)>();
                    for (id, mut fighting) in q.iter_mut(&mut world.world) {
                        if id.0 == foe_id {
                            fighting.0.pack.shield = Some(Shielded::item(1, !0, 10_000, 100_000));
                        }
                    }
                    world
                        .world
                        .resource_mut::<super::Hits>()
                        .0
                        .push(super::Hit {
                            attacker: pc_id,
                            target: foe_id,
                            source: Source::Weapon {
                                weapon: Weapon::UNARMED,
                                cadence_ms: 3000,
                                share: 1000,
                                area: false,
                                second: None,
                                sure: true,
                            },
                            point: None,
                            direction: None,
                        });
                    let s5 = crate::step(
                        &mut world,
                        5,
                        &TickInput::default(),
                        8,
                        StepReason::Authority,
                    );
                    let stayed_up = s5
                        .get(foe_id)
                        .and_then(|e| e.fighter)
                        .is_some_and(|f| f.pack.shield.is_some());
                    collapse_ok = dropped && stayed_up;
                    for tick in 6..=400 {
                        let s = crate::step(
                            &mut world,
                            tick,
                            &TickInput::default(),
                            8,
                            StepReason::Authority,
                        );
                        if s.get(baodur_id)
                            .and_then(|e| e.fighter)
                            .is_some_and(|f| f.shield_breaker)
                        {
                            ai_ok = true;
                            break;
                        }
                    }
                }
            }
        }
    }

    (
        "shield_breaker",
        check(
            ui_ok && action_ok && collapse_ok && ai_ok,
            format!("ui {ui_ok}, action {action_ok}, collapse {collapse_ok}, ai {ai_ok}"),
        ),
    )
}

/// Companion activated abilities (Wookiee Rage I–III, Droid Trick, Scramble
/// Droid): highest Wookiee Rage rank only, offensive grouping for droid
/// abilities, AI usage like Fury, and droid-only target gating.
fn companion_abilities() -> (&'static str, Result<String, String>) {
    let h1 = soldier(&feats::WOOKIEE_RAGE[..1]);
    let h11 = soldier(&feats::WOOKIEE_RAGE[..2]);
    let h17 = soldier(&feats::WOOKIEE_RAGE);
    let r1 = force::choices(&force::known_powers(&h1), None);
    let r11 = force::choices(&force::known_powers(&h11), None);
    let r17 = force::choices(&force::known_powers(&h17), None);
    let wookiee_ranks_ok = r1 == vec![spells::WOOKIEE_RAGE_I]
        && r11 == vec![spells::WOOKIEE_RAGE_II]
        && r17 == vec![spells::WOOKIEE_RAGE_III];
    let wheel_ok = Rules::with(Game::Tsl, None, (false, &[]), |rules| {
        let on_bar = bar::assignable(&h11, rules)
            .contains(&Content::Power(spells::WOOKIEE_RAGE_II))
            && !bar::assignable(&h11, rules).contains(&Content::Power(spells::WOOKIEE_RAGE_I));
        let on_wheel = bar::wheel(&h11, rules, 0, &|_| false)
            .contains(&Content::Power(spells::WOOKIEE_RAGE_II))
            && !bar::wheel(&h11, rules, 0, &|_| false)
                .contains(&Content::Power(spells::WOOKIEE_RAGE_I));
        on_bar && on_wheel
    });

    let healthy = Fighter::fresh(h11.max_hp, h11.max_fp);
    let ai_picks = super::minds::probe_choice(&h11, &healthy, 1000)
        == Some(crate::combat::choose::Choice::Power(
            spells::WOOKIEE_RAGE_II,
        ));
    let mut furious = healthy;
    furious.effects.lasting[0] = Some(Lasting {
        modifies: Modifies::Fury,
        amount: 1,
        of: 0,
        until: 20_000,
        spell: spells::WOOKIEE_RAGE_II,
        by: 0,
        id: 1,
        at: 0,
        third: 0,
        subtype: Default::default(),
    });
    let ai_skips_active = super::minds::probe_choice(&h11, &furious, 1000).is_none();

    let g10 = soldier(&[feats::DROID_TRICK]);
    let g15 = soldier(&[feats::DROID_TRICK, feats::SCRAMBLE_DROID]);
    let droid_choices_ok = force::choices(&force::known_powers(&g10), None)
        == vec![spells::FORCE_POWER_DROID_CONFUSION]
        && force::choices(&force::known_powers(&g15), None)
            == vec![
                spells::FORCE_POWER_DROID_TRICK,
                spells::FORCE_POWER_DROID_CONFUSION,
            ];
    let hostile_ok = Rules::with(Game::Tsl, None, (false, &[]), |rules| {
        rules.hostile(spells::FORCE_POWER_DROID_TRICK)
            && rules.hostile(spells::FORCE_POWER_DROID_CONFUSION)
    });

    let cast_check = |target_flags: u16| -> Option<(bool, bool)> {
        let ground = crate::determinism::proving_ground();
        let module = ground.module()?;
        let mut data = (**module).clone();
        data.entry.yaw = 0.0;
        data.force_costs = vec![0; 300];
        data.repute = crate::module::Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
        let target_sheet = Sheet {
            faction: factions::HOSTILE_1,
            flags: target_flags,
            max_hp: 200,
            weapons: [None; 2],
            ..soldier(&[])
        };
        data.placements
            .push(Placement::Own(crate::module::ObjectData {
                sheet: Some(target_sheet),
                classes: vec![(0, 6)],
                template: "target".into(),
                ..crate::module::ObjectData::bare(
                    ObjectKind::Creature,
                    "target",
                    [
                        data.entry.position[0] + 3.0,
                        data.entry.position[1],
                        data.entry.position[2],
                    ],
                )
            }));
        let level = ground.with_module(data);
        let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).ok()?;
        let start = world.snapshot();
        let instances = crate::Instances::in_snapshot(&level, &start);
        let target_id = start
            .entities
            .iter()
            .find(|e| instances.of_entity(e).is_some_and(|f| f.tag == "target"))
            .map(|e| e.id)?;
        let mut pc_id = None;
        let mut q = world.world.query::<(
            &Id,
            Option<&crate::world::Avatar>,
            &mut crate::world::PlayerSheet,
        )>();
        for (id, avatar, mut sheet) in q.iter_mut(&mut world.world) {
            if avatar.is_some() {
                pc_id = Some(id.0);
                sheet.0.feats = sheet.0.feats.with(feats::DROID_TRICK);
            }
        }
        let pc_id = pc_id?;
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            crate::Command {
                buttons: buttons::FORCE_POWER,
                force: spells::FORCE_POWER_DROID_CONFUSION,
                ..crate::Command::default()
            },
        );
        let snap = crate::step(&mut world, 1, &input, 8, StepReason::Authority);
        let confused = snap
            .get(target_id)
            .and_then(|e| e.fighter)
            .is_some_and(|f| f.force.confused_until > snap.time_ms);
        let hand_out = snap
            .get(pc_id)
            .and_then(|e| e.fighter)
            .is_some_and(|f| f.force.hand.is_some());
        Some((confused, hand_out))
    };
    let organic = cast_check(0);
    let droid = cast_check(flags::DROID);
    let gating_ok = organic == Some((false, false)) && droid == Some((true, true));

    (
        "companion_abilities",
        check(
            wookiee_ranks_ok
                && wheel_ok
                && ai_picks
                && ai_skips_active
                && droid_choices_ok
                && hostile_ok
                && gating_ok,
            format!(
                "wookiee {wookiee_ranks_ok}, wheel {wheel_ok}, ai ({ai_picks}, {ai_skips_active}), \
                 droid ({droid_choices_ok}, {hostile_ok}), gate ({organic:?}, {droid:?})"
            ),
        ),
    )
}

/// Dialogue feats: `GetHasFeat` reads Droid Interface (182) and Implant
/// Switching (203) in the script VM for companions with and without them.
fn dialogue_feats() -> (&'static str, Result<String, String>) {
    const SCRIPT_NAME: &str = "probe_talk_feats";
    const TALK_CATALOG: &str = "// 0\n\
        void SetCustomToken(int nCustomTokenNumber, string sTokenValue);\n\
        // 1\n\
        string IntToString(int nInteger);\n\
        // 2\n\
        int GetHasFeat(int nFeat, object oCreature);\n";
    let mut asm = script_ncs::probes::Asm::default();
    for (token, feat) in [(10, feats::DROID_INTERFACE), (11, feats::IMPLANT_SWITCHING)] {
        asm.op(Op::Const(Const::Object(0)))
            .op(Op::Const(Const::Int(i32::from(feat))))
            .op(Op::Action {
                routine: 2,
                args: 2,
            })
            .op(Op::Action {
                routine: 1,
                args: 1,
            })
            .op(Op::Const(Const::Int(token)))
            .op(Op::Action {
                routine: 0,
                args: 2,
            });
    }
    asm.op(Op::Retn);
    let library = crate::probe::library(TALK_CATALOG, [(SCRIPT_NAME, asm.build())]);

    let run_probe = || -> Option<[(Option<String>, Option<String>); 3]> {
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module()?).clone();
        let base = data.entry.position;
        for (idx, (tag, known)) in [
            ("t3", [feats::DROID_INTERFACE].as_slice()),
            ("mand", [feats::IMPLANT_SWITCHING].as_slice()),
            ("plain", [].as_slice()),
        ]
        .into_iter()
        .enumerate()
        {
            data.placements
                .push(Placement::Own(crate::module::ObjectData {
                    sheet: Some(soldier(known)),
                    classes: vec![(0, 3)],
                    template: tag.into(),
                    ..crate::module::ObjectData::bare(
                        ObjectKind::Creature,
                        tag,
                        [base[0] + 1.5 + idx as f32, base[1], base[2]],
                    )
                }));
        }
        let level = ground.with_module(data).with_scripts(library);
        let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).ok()?;
        let start = world.snapshot();
        let instances = crate::Instances::in_snapshot(&level, &start);
        let id_of = |tag: &str| {
            start
                .entities
                .iter()
                .find(|e| instances.of_entity(e).is_some_and(|f| f.tag == tag))
                .map(|e| e.id.0)
        };
        let mut out = [const { (None, None) }; 3];
        for (slot, tag) in ["t3", "mand", "plain"].into_iter().enumerate() {
            let id = id_of(tag)?;
            let mut state = world.script_state().clone();
            state.pending.push_back(crate::script::Pending::new(
                SCRIPT_NAME,
                script_ncs::vm::ObjectId(id),
            ));
            world.set_script_state(state);
            let snap = crate::step(
                &mut world,
                slot as u64 + 1,
                &TickInput::default(),
                8,
                StepReason::Authority,
            );
            out[slot] = (
                snap.talk.tokens.get(&10).cloned(),
                snap.talk.tokens.get(&11).cloned(),
            );
        }
        Some(out)
    };
    let res = run_probe();
    let ok = res
        == Some([
            (Some("1".into()), Some("0".into())),
            (Some("0".into()), Some("1".into())),
            (Some("0".into()), Some("0".into())),
        ]);
    ("dialogue_feats", check(ok, format!("{res:?}")))
}

/// Alignment mastery: extreme light (100) and extreme dark (0) grant each
/// Jedi or Sith class its mastery bonus dynamically, PC-only in KOTOR 1 and
/// stacked with prestige classes (plus eligible for companions) in KOTOR 2.
fn alignment_mastery() -> (&'static str, Result<String, String>) {
    use crate::combat::Fighter;
    use crate::combat::effects::sheet_now;
    use crate::combat::force::crowd::immunity;
    use crate::combat::sheet::{Ability, flags, mastery};

    let sword = weapon(5, feats::PROFICIENCY_MELEE);
    let make = |tsl: bool, good_evil: u8, classes: &[(u8, u8)], eligible: bool| {
        let mut sheet = Sheet {
            level: 14,
            abilities: [10; 6],
            max_fp: 40,
            good_evil,
            flags: if tsl { flags::TSL } else { 0 },
            mastery: mastery::of_classes(classes, eligible),
            weapons: [Some(sword), None],
            ..Sheet::commoner()
        };
        let fighter = Fighter::of(&sheet);
        sheet = sheet_now(sheet, &fighter, 0);
        sheet
    };

    // K1 Dark Side Guardian (`Orzo Sordana`: Longsword 1d8 + 3 base damage = 1-11 -> 2-19).
    let longsword = Weapon {
        dice: 1,
        die: 8,
        damage_bonus: 3,
        ..sword
    };
    let ds_guardian = Sheet {
        abilities: [10; 6],
        good_evil: 0,
        mastery: mastery::of_classes(&[(1, 5), (3, 9)], true),
        weapons: [Some(longsword), None],
        ..Sheet::commoner()
    };
    let ds_range = damage::damage_range(&ds_guardian, &longsword);
    let off_max = Sheet {
        good_evil: 1,
        ..ds_guardian
    };
    let near_ds_range = damage::damage_range(&off_max, &longsword);

    // K1 Light Side Guardian (+3 STR), K1 DS Sentinel (Poison Immunity), K1 DS Consular (+50 FP).
    let k1_ls_guard = make(false, 100, &[(3, 5)], true);
    let k1_ds_sent = make(false, 0, &[(5, 5)], true);
    let k1_ds_cons = make(false, 0, &[(4, 5)], true);
    let k1_cons_base = make(false, 50, &[(4, 5)], true);
    let k1_comp_ds = make(false, 0, &[(3, 5)], false);

    // K2 stacked base + prestige (Guardian + Weapon Master DS = +2d8, LS = +6 STR; Sentinel DS = +3 DEX; companion eligible).
    let k2_ds_stack = make(true, 0, &[(3, 15), (11, 3)], true);
    let k2_ls_stack = make(true, 100, &[(3, 15), (11, 3)], true);
    let k2_comp_ds_sent = make(true, 0, &[(5, 10)], true);

    let k2_ds_range = damage::damage_range(&k2_ds_stack, &longsword);
    let ds_saber = Weapon {
        delivery: crate::combat::sheet::Delivery::Saber(crate::combat::sheet::SaberShape::Single),
        ..longsword
    };
    let ds_blaster = Weapon {
        delivery: crate::combat::sheet::Delivery::Blaster(crate::combat::sheet::Blaster::Pistol),
        ..longsword
    };
    let ds_saber_range = damage::damage_range(&ds_guardian, &ds_saber);
    let ds_blaster_range = damage::damage_range(&ds_guardian, &ds_blaster);
    let ds_unarmed_range = damage::damage_range(&ds_guardian, &Weapon::UNARMED);
    let poison_ok = k1_ds_sent.gear.immune_to(immunity::POISON);
    let fp_diff = i32::from(k1_ds_cons.force_points()) - i32::from(k1_cons_base.force_points());
    let k1_comp_dice = k1_comp_ds.mastery_damage_dice_with_rules(&rules::DEFAULTS);

    let ok = ds_range == (5, 19)
        && near_ds_range == (4, 11)
        && ds_saber_range == (5, 19)
        && ds_blaster_range == (5, 19)
        && ds_unarmed_range == (1, 3)
        && k1_ls_guard.abilities[Ability::Strength as usize] == 13
        && poison_ok
        && fp_diff == 50
        && k1_comp_dice == 0
        && k2_ds_range == (6, 27)
        && k2_ls_stack.abilities[Ability::Strength as usize] == 16
        && k2_comp_ds_sent.abilities[Ability::Dexterity as usize] == 13;
    (
        "alignment_mastery",
        check(
            ok,
            format!(
                "k1 ds guard {ds_range:?} (at ge=1 {near_ds_range:?}, saber {ds_saber_range:?}, blaster {ds_blaster_range:?}, unarmed {ds_unarmed_range:?}), ls str {}, sent poison {poison_ok}, \
                 cons +fp {fp_diff}, k1 comp dice {k1_comp_dice}, k2 ds stack {k2_ds_range:?}, \
                 k2 ls str {}, k2 comp dex {}",
                k1_ls_guard.abilities[Ability::Strength as usize],
                k2_ls_stack.abilities[Ability::Strength as usize],
                k2_comp_ds_sent.abilities[Ability::Dexterity as usize],
            ),
        ),
    )
}

/// Creating a character in a TSL module preserves `flags::TSL`, and
/// Dueling adds its attack and defense bonuses while unarmed (both on the
/// sheet and in live unarmed combat hits).
fn tsl_created_character_unarmed_dueling() -> (&'static str, Result<String, String>) {
    use crate::combat::sheet::flags;
    use crate::creation::Creation;
    use crate::levels::{Choices, Classes};
    use crate::module::{ObjectData, ObjectKind, Placement, Repute};
    use crate::persona::Persona;
    use crate::{Guests, StepReason, TickInput, WorldConfig};

    let run = || -> Result<String, String> {
        let mut classes = Classes::default();
        classes.classes.push(class(&[feats::DUELING[0]], &[]));
        classes.classes[0].hit_die = 10;
        let library = crate::probe::library("", Vec::<(&str, _)>::new()).with_classes(classes);
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("no ground")?).clone();
        data.game = "tsl".into();
        data.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
        data.entry.position = crate::determinism::ground_point(-4.0, 0.0, 0.0);
        data.placements.push(Placement::Own(ObjectData {
            kind: ObjectKind::Creature,
            tag: "dummy".into(),
            sheet: Some(Sheet {
                faction: factions::HOSTILE_1,
                abilities: [10; 6],
                defence: 10,
                max_hp: 200,
                ..Sheet::commoner()
            }),
            ..ObjectData::unknown(
                "dummy",
                crate::determinism::ground_point(-4.0, 1.0, 0.0),
                180.0,
            )
        }));
        let level = ground.with_module(data).with_scripts(library);
        let mut world = SimWorld::new(
            WorldConfig {
                seed: 1,
                seats: 1,
                wanderers: 0,
                spawn: [0.0; 3],
                yaw: 0.0,
                sheet: Sheet::commoner(),
                guests: Guests::Avatars,
            },
            level,
        )
        .map_err(|e| e.to_string())?;
        world.create(&Creation {
            persona: Persona {
                slot: crate::PcSlot(0),
                appearance: 0,
                gender: 0,
                portrait: 0,
                name: "Exile".into(),
            },
            abilities: [10, 10, 10, 10, 10, 10],
            choices: Choices {
                class: 0,
                feats: vec![feats::DUELING[0]],
                ..Choices::default()
            },
        })?;
        let snap0 = world.snapshot();
        let me = snap0.own(crate::Seat(0)).ok_or("no pc")?;
        let pc = me.sheet.ok_or("no pc sheet")?;
        let has_tsl = pc.flags & flags::TSL != 0;
        let hand_atk = damage::in_hand(&pc, 0).attack_bonus;
        let defence = pc.defence();
        let dummy = snap0
            .entities
            .iter()
            .find(|e| e.id != me.id && e.fighter.is_some())
            .ok_or("no dummy")?;
        let yaw = crate::math::atan2_deg(
            dummy.position[1] - me.position[1],
            dummy.position[0] - me.position[0],
        );
        let cmd = crate::Command {
            angles: [0, crate::math::degrees_to_short(yaw), 0],
            buttons: crate::input::buttons::ATTACK,
            ..crate::Command::default()
        };
        let mut struck = false;
        for tick in 1..=200u64 {
            let mut input = TickInput::default();
            input.insert(crate::Seat(0), cmd);
            let snap = crate::step(&mut world, tick, &input, 8, StepReason::Authority);
            if let Some(d) = snap
                .entities
                .iter()
                .find(|e| e.id == dummy.id)
                .and_then(|e| e.fighter)
                && d.hp < 200 * 100
            {
                struck = true;
                break;
            }
        }
        let detail =
            format!("has_tsl {has_tsl}, hand_atk {hand_atk}, defence {defence}, struck {struck}");
        if has_tsl && hand_atk == 1 && defence == 11 && struck {
            Ok(detail)
        } else {
            Err(detail)
        }
    };
    ("tsl_created_character_unarmed_dueling", run())
}

fn war_veteran() -> (&'static str, Result<String, String>) {
    let mut base = class(&[], &[]);
    base.hit_die = 6;
    base.pc_granted = vec![feats::WAR_VETERAN];
    let classes = classes(vec![base]);
    let created = crate::creation::first_level(
        &classes,
        [10; 6],
        factions::PLAYER,
        &Choices {
            class: 0,
            ..Choices::default()
        },
    );
    let bonus = rules::feats::war_veteran::POINTS;
    let mut edited = soldier(&[]);
    let (before, level) = (edited.max_hp, edited.level);
    passive::learn(&mut edited, feats::WAR_VETERAN, level);
    let after_learn = edited.max_hp;
    passive::unlearn(&mut edited, feats::WAR_VETERAN, level);
    let after_unlearn = edited.max_hp;
    let ok = created.as_ref().is_some_and(|(sheet, ..)| {
        sheet.feats.has(feats::WAR_VETERAN) && sheet.max_hp == 6 + bonus
    }) && after_learn == before + bonus
        && after_unlearn == before;
    (
        "war_veteran",
        check(
            ok,
            format!(
                "created {:?}, learn {before} -> {after_learn} -> {after_unlearn} (bonus {bonus})",
                created.map(|(s, ..)| (s.feats.has(feats::WAR_VETERAN), s.max_hp))
            ),
        ),
    )
}
