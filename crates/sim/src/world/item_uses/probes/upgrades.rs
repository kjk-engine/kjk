//! The host wields a blue lightsaber that takes three crystals (two at
//! once); the party carries them and a red colour crystal. Step by step:
//!
//! - a crystal fitted: it leaves the party, the saber's attack rises;
//! - a second: its damage rises too;
//! - a third refused while both slots are full;
//! - the third in place of the first: the first back to the party;
//! - the second taken out: back to the party, its damage gone;
//! - the red colour crystal fitted: the saber is the red one, its crystals
//!   kept, the blue colour crystal back to the party;
//! - a crystal not fitted cannot be taken out.
//!
//! Then Edge of Darkness's DupliSaber hilts (`hilts`): a hilt names one
//! lightsaber in all three of its `upcrystals.2da` columns, and fitted
//! into a lightsaber of any kind it makes that one, whatever kind it is.

use super::{Checks, Ran, run, spells, stage};
use crate::SimWorld;
use crate::action::Action;
use crate::combat::Sheet;
use crate::combat::gear::Roll;
use crate::combat::sheet::{Weapon, damage_types, feats};
use crate::input::Seat;
use crate::inventory::properties::OWN_TYPE;
use crate::inventory::{Catalog, ItemFacts, PARTY, Property, SABER_FORCE_ITEM, Upgrade, slots};
use crate::notice::Notice;
use crate::probe::check;
use crate::snapshot::SimId;
use crate::{Snapshot, StepReason, TickInput};

/// The lightsabers' `baseitems.2da` rows: the regular, double-bladed and
/// short ones.
const SABER: u16 = 8;
const DOUBLE_SABER: u16 = 9;
const SHORT_SABER: u16 = 10;

/// The crystals: their `upgrade.2da` rows, templates and what each adds.
const CRYSTALS: [(u8, &str, Property); 3] = [
    (0, "rubat", Property::Attack(1)),
    (
        1,
        "damind",
        Property::Damage {
            row: OWN_TYPE,
            roll: Roll {
                dice: 0,
                die: 0,
                bonus: 2,
            },
        },
    ),
    (2, "eralam", Property::Attack(3)),
];

/// A lightsaber of one colour, of `baseitems.2da` row `base`, taking the
/// three crystals. Either hand takes a regular or short one, and only the
/// main hand a double-bladed one, as `baseitems.2da` has it.
fn saber(template: &str, base: u16) -> ItemFacts {
    let weapon = Some(Weapon::plain(
        base,
        2,
        8,
        (2, 2),
        damage_types::ENERGY,
        [feats::PROFICIENCY_LIGHTSABER; 3],
    ));
    let hands = match base {
        DOUBLE_SABER => 1 << slots::RIGHT_WEAPON,
        _ => 1 << slots::RIGHT_WEAPON | 1 << slots::LEFT_WEAPON,
    };
    ItemFacts {
        base_item: base,
        slots: hands,
        weapon,
        bare: weapon,
        force_item: SABER_FORCE_ITEM,
        upgrades: CRYSTALS
            .iter()
            .map(|(row, template, property)| Upgrade {
                row: *row,
                kind: 0,
                template: template.to_string(),
                properties: vec![property.clone()],
                rows: 0,
            })
            .collect(),
        ..super::super::super::containers::plain(template)
    }
}

/// A colour crystal making the regular lightsaber `long` of a regular
/// hilt, and nothing of a short or double-bladed one.
fn colour(template: &str, long: &str) -> ItemFacts {
    ItemFacts {
        recolours: vec![String::new(), long.to_string(), String::new()],
        ..super::super::super::containers::plain(template)
    }
}

/// A DupliSaber hilt: a colour crystal naming lightsaber `made` in all
/// three columns.
fn hilt(template: &str, made: &str) -> ItemFacts {
    ItemFacts {
        recolours: vec![made.to_string(); 3],
        ..super::super::super::containers::plain(template)
    }
}

/// The items made, in this order: the saber, the three crystals.
const SABERS: usize = 0;
const RUBAT: usize = 1;
const DAMIND: usize = 2;
const ERALAM: usize = 3;
const RED: usize = 4;

/// The steps after which each was done.
const FIRST: usize = 0;
const SECOND: usize = 1;
const FULL: usize = 2;
const REPLACED: usize = 3;
const TAKEN_OUT: usize = 4;
const RECOLOURED: usize = 5;
const NOT_THERE: usize = 6;

/// The stage with the host wielding the blue saber and the party carrying
/// the crystals: the world, the host's id and the items made (`SABERS`…).
fn armed() -> Result<(SimWorld, u32, Vec<u32>), String> {
    let mut items = vec![
        saber("saber_blue", SABER),
        saber("saber_red", SABER),
        colour("crystal_blue", "saber_blue"),
        colour("crystal_red", "saber_red"),
    ];
    items.extend(CRYSTALS.iter().map(|(row, template, _)| ItemFacts {
        upgrade: Some((u16::from(*row), 0)),
        ..super::super::super::containers::plain(template)
    }));
    let catalog = Catalog::new(items);
    let (mut world, host, _) = stage(
        Sheet::dev_soldier(),
        catalog.clone(),
        spells(0, |_| false, 0),
        &[],
        &[],
    )?;
    let mut state = world.script_state().clone();
    let made = [
        ("saber_blue", host, Some(slots::RIGHT_WEAPON)),
        ("rubat", PARTY, None),
        ("damind", PARTY, None),
        ("eralam", PARTY, None),
        ("crystal_red", PARTY, None),
    ]
    .iter()
    .map(|(template, holder, slot)| {
        state
            .make_item(&catalog, template, *holder, 1, *slot)
            .map(|id| id.0)
            .ok_or(format!("no {template}"))
    })
    .collect::<Result<Vec<u32>, String>>()?;
    world.set_script_state(state);
    Ok((world, host, made))
}

/// A `Fit` of the crystal `made[at]` into the saber, in place of the one
/// in slot `replace`.
fn fit(made: &[u32], at: usize, replace: Option<u8>) -> Action {
    Action::Fit {
        item: made[SABERS],
        upgrade: made[at],
        replace,
    }
}

pub(super) fn scenario() -> Result<Ran, String> {
    let (world, host, made) = armed()?;
    let saber_id = made[SABERS];
    let fit = |at: usize, replace: Option<u8>| fit(&made, at, replace);
    let steps = [
        fit(RUBAT, None),
        fit(DAMIND, None),
        fit(ERALAM, None),
        fit(ERALAM, Some(0)),
        Action::Unfit {
            item: saber_id,
            row: 1,
        },
        fit(RED, None),
        Action::Unfit {
            item: saber_id,
            row: 1,
        },
    ]
    .into_iter()
    .map(|action| (0, vec![action]))
    .collect();
    let mut ran = run(world, host, steps);
    ran.items = made;
    Ok(ran)
}

pub(super) fn cases(ran: &Ran) -> Checks {
    let saber = ran.items[SABERS];
    // The saber's template and upgrades, the host's weapon's to hit and
    // damage bonuses, and the party's carried templates, after a step.
    let seen = |step: usize| {
        let state = &ran.states[step];
        let held = state.items.get(&saber);
        let weapon = ran
            .host(step)
            .and_then(|host| host.sheet)
            .and_then(|sheet| sheet.weapons[0]);
        let mut party: Vec<String> = state
            .carried(PARTY)
            .iter()
            .filter_map(|id| Some(state.items.get(&id.0)?.template.clone()))
            .collect();
        party.sort();
        (
            held.map(|item| (item.template.clone(), item.upgrades)),
            weapon.map(|weapon| (weapon.attack_bonus, weapon.damage_bonus)),
            party,
        )
    };
    let shown = |step: usize| format!("{:?}, notices {:?}", seen(step), ran.notices);
    let saber_is = |step: usize, template: &str, upgrades: u32, bonuses: (i8, i8)| {
        let (held, weapon, _) = seen(step);
        held == Some((template.to_string(), upgrades)) && weapon == Some(bonuses)
    };
    let carries = |step: usize, templates: &[&str]| seen(step).2 == templates;
    vec![
        (
            "crystal_fitted",
            check(
                saber_is(FIRST, "saber_blue", 0b1, (1, 0))
                    && carries(FIRST, &["crystal_red", "damind", "eralam"])
                    && ran.quiet(FIRST),
                shown(FIRST),
            ),
        ),
        (
            "second_crystal_fitted",
            check(saber_is(SECOND, "saber_blue", 0b11, (1, 2)), shown(SECOND)),
        ),
        (
            "full_slots_refuse",
            check(
                ran.told(FULL, &Notice::CannotUpgrade)
                    && saber_is(FULL, "saber_blue", 0b11, (1, 2)),
                shown(FULL),
            ),
        ),
        (
            "crystal_replaced",
            check(
                saber_is(REPLACED, "saber_blue", 0b110, (3, 2))
                    && carries(REPLACED, &["crystal_red", "rubat"]),
                shown(REPLACED),
            ),
        ),
        (
            "crystal_taken_out",
            check(
                saber_is(TAKEN_OUT, "saber_blue", 0b100, (3, 0))
                    && carries(TAKEN_OUT, &["crystal_red", "damind", "rubat"]),
                shown(TAKEN_OUT),
            ),
        ),
        (
            "colour_crystal_recolours",
            check(
                saber_is(RECOLOURED, "saber_red", 0b100, (3, 0))
                    && carries(RECOLOURED, &["crystal_blue", "damind", "rubat"]),
                shown(RECOLOURED),
            ),
        ),
        (
            "not_fitted_not_taken_out",
            check(
                ran.told(NOT_THERE, &Notice::CannotUpgrade)
                    && saber_is(NOT_THERE, "saber_red", 0b100, (3, 0)),
                shown(NOT_THERE),
            ),
        ),
        (
            "fit_round_trip",
            check(
                [
                    Action::Fit {
                        item: saber,
                        upgrade: 7,
                        replace: Some(2),
                    },
                    Action::Unfit {
                        item: saber,
                        row: 1,
                    },
                ]
                .iter()
                .all(|action| Action::from_bytes(&action.to_bytes()).ok().as_ref() == Some(action)),
                "Fit and Unfit through their bytes".into(),
            ),
        ),
    ]
}

/// A save made before an item's bonuses added up (issue 483): the host's
/// saber holds Rubat (+1 to hit) and Eralam (+3), and its sheet says +3,
/// as only the best bonus counted then. Loaded, the saber is made again
/// from its item, at +4.
pub(super) fn remade_on_load() -> Result<String, String> {
    let (mut world, host, made) = armed()?;
    for (at, crystal) in [RUBAT, ERALAM].into_iter().enumerate() {
        let mut input = TickInput::default();
        input.act(Seat(0), fit(&made, crystal, None));
        crate::step(
            &mut world,
            at as u64 + 1,
            &input,
            1600,
            StepReason::Authority,
        );
    }
    let attack = |snapshot: &Snapshot| {
        snapshot
            .get(SimId(host))
            .and_then(|host| host.sheet)
            .and_then(|sheet| sheet.weapons[0])
            .map(|weapon| weapon.attack_bonus)
    };
    let mut old = world.snapshot();
    let now = attack(&old);
    let body = old
        .entities
        .iter_mut()
        .find(|entity| entity.id == SimId(host))
        .and_then(|entity| entity.sheet.as_mut())
        .and_then(|sheet| sheet.weapons[0].as_mut())
        .ok_or("the host holds no weapon")?;
    body.attack_bonus = 3;
    let save = crate::Save {
        hz: crate::TICK_HZ,
        level: world.level().id(),
        snapshot: old,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let loaded = attack(&save.world(world.level(), 1, None)?.snapshot());
    let shown = format!("fitted {now:?} to hit, saved as +3, loaded {loaded:?}");
    if now == Some(4) && loaded == Some(4) {
        Ok(shown)
    } else {
        Err(shown)
    }
}

/// Where an item is: its template, holder and slot. `None` once it is
/// gone.
type Placed = Option<(String, u32, Option<u8>)>;

/// The host has a regular lightsaber in the main hand and a short one in
/// the off hand, and fits a DupliSaber hilt that makes a double-bladed
/// lightsaber into the one in `hand`. The host's id; then the regular
/// lightsaber, the short one and the hilt after (`Placed`).
fn hilt_fitted(hand: u8) -> Result<(u32, [Placed; 3]), String> {
    let catalog = Catalog::new([
        saber("saber_long", SABER),
        saber("saber_short", SHORT_SABER),
        saber("saber_double", DOUBLE_SABER),
        hilt("hilt_double", "saber_double"),
    ]);
    let (mut world, host, _) = stage(
        Sheet::dev_soldier(),
        catalog.clone(),
        spells(0, |_| false, 0),
        &[],
        &[],
    )?;
    let mut state = world.script_state().clone();
    let made = [
        ("saber_long", host, Some(slots::RIGHT_WEAPON)),
        ("saber_short", host, Some(slots::LEFT_WEAPON)),
        ("hilt_double", PARTY, None),
    ]
    .iter()
    .map(|(template, holder, slot)| {
        state
            .make_item(&catalog, template, *holder, 1, *slot)
            .map(|id| id.0)
            .ok_or(format!("no {template}"))
    })
    .collect::<Result<Vec<u32>, String>>()?;
    world.set_script_state(state);
    let fit = Action::Fit {
        item: made[usize::from(hand == slots::LEFT_WEAPON)],
        upgrade: made[2],
        replace: None,
    };
    let ran = run(world, host, vec![(0, vec![fit])]);
    let state = ran.states.last().ok_or("no step ran")?;
    let after = |id: u32| {
        let item = state.items.get(&id)?;
        Some((item.template.clone(), item.holder, item.slot))
    };
    Ok((host, [after(made[0]), after(made[1]), after(made[2])]))
}

/// Edge of Darkness's DupliSaber hilts, from the main hand and the off
/// hand (`hilt_fitted`):
///
/// - Fitted into the main hand's regular lightsaber, the hilt makes it the
///   double-bladed one, still held. The short lightsaber no longer goes
///   with it, so it goes back to the party.
/// - Fitted into the off hand's short lightsaber, the hilt makes it the
///   double-bladed one, which only the main hand takes, so it goes back
///   to the party. The main hand keeps its regular lightsaber.
pub(super) fn hilts() -> Checks {
    let case =
        |hand: u8, long: (&str, Option<u8>), short: (&str, Option<u8>)| -> Result<String, String> {
            let (host, [long_after, short_after, hilt_after]) = hilt_fitted(hand)?;
            let at = |(template, slot): (&str, Option<u8>)| {
                let holder = if slot.is_some() { host } else { PARTY };
                Some((template.to_string(), holder, slot))
            };
            check(
                long_after == at(long) && short_after == at(short) && hilt_after.is_none(),
                format!("{long_after:?} {short_after:?} {hilt_after:?}"),
            )
        };
    vec![
        (
            "hilt_makes_double_in_main_hand",
            case(
                slots::RIGHT_WEAPON,
                ("saber_double", Some(slots::RIGHT_WEAPON)),
                ("saber_short", None),
            ),
        ),
        (
            "hilt_double_leaves_off_hand",
            case(
                slots::LEFT_WEAPON,
                ("saber_long", Some(slots::RIGHT_WEAPON)),
                ("saber_double", None),
            ),
        ),
    ]
}
