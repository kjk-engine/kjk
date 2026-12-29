//! Approved tests of PR 2A.2d's enemy tactic hooks (`sim::hooks::AiTactic`):
//! which bids the chooser refuses, the bound on a bid's score, the
//! threshold, the priority of heals, the running power rows a chooser sees,
//! and what the hooks' view lists. They need no game data.

use sim::combat::choose::{
    Choice, Foes, Kind, Mark, Option_, Refusal, RunningSpells, Scene, Target, bid_refusal,
    bid_wins, permille, refusal, renewable, repeats, score_with_rules,
};
use sim::combat::effects::{Effects, Lasting, Modifies};
use sim::hooks::{
    AiTactic, AiView, HookKey, HookList, MOST_BID_PERMILLE, RENEW_WITHIN_MS, TacticBid, TacticBids,
    best_bid, winning_bid,
};

/// A power of `kind` at row `row`.
fn power(row: u16, kind: Kind) -> Option_ {
    Option_ {
        choice: Choice::Power(row),
        kind,
        droids_only: false,
        running: false,
        heals_caster: false,
    }
}

/// A target that stands out of the chooser's reach, is not disabled and is
/// not a droid.
const TARGET: Target = Target {
    in_reach: false,
    disabled: false,
    staggered: false,
    droid: false,
    hostiles_near: 0,
    allies_near: 0,
};

/// A chooser at full health, 1 second into a fight, with `TARGET`.
fn scene() -> Scene {
    Scene {
        now: 1000,
        fight_ms: 1000,
        intense: false,
        companion: false,
        own_health: 1.0,
        lowest_ally_health: 1.0,
        own_droid: false,
        own_blade: true,
        foes: Foes::default(),
        intense_buff: false,
        target: Some(TARGET),
    }
}

/// The first-party rows of the cases: Force Shock deals damage, Cure and
/// Heal heal, Burst of Speed is a buff, Stun disables, and Throw Lightsaber
/// is thrown.
use sim::combat::spells::{
    FORCE_POWER_CURE as HEAL, FORCE_POWER_HEAL as HEAL_TWO, FORCE_POWER_LIGHT_SABER_THROW as THROW,
    FORCE_POWER_SHOCK as DAMAGE, FORCE_POWER_SPEED_BURST as BUFF, FORCE_POWER_STUN as DISABLE,
};

type BidCase = (&'static str, Option_, Scene, u32, Option<Refusal>);

/// Every reason a bid is refused, each with a case that is accepted.
fn bid_cases() -> Vec<BidCase> {
    let book = &rules::DEFAULTS;
    let least = permille(book.ai.choices.threshold);
    let with_target = |change: fn(&mut Target)| {
        let mut target = TARGET;
        change(&mut target);
        Scene {
            target: Some(target),
            ..scene()
        }
    };
    let droids_only = Option_ {
        droids_only: true,
        ..power(DAMAGE, Kind::Damage)
    };
    let running_buff = Option_ {
        running: true,
        ..power(BUFF, Kind::Buff)
    };
    let hurt = Scene {
        lowest_ally_health: 0.4,
        ..scene()
    };
    vec![
        (
            "a damage power at a target",
            power(DAMAGE, Kind::Damage),
            scene(),
            least,
            None,
        ),
        (
            "a damage power with no target",
            power(DAMAGE, Kind::Damage),
            Scene {
                target: None,
                ..scene()
            },
            least,
            Some(Refusal::NoTarget),
        ),
        (
            "a bid below the threshold",
            power(DAMAGE, Kind::Damage),
            scene(),
            least - 1,
            Some(Refusal::BelowThreshold),
        ),
        (
            "a droids-only power at a living target",
            droids_only,
            scene(),
            least,
            Some(Refusal::OnlyDroids),
        ),
        (
            "a droids-only power at a droid",
            droids_only,
            with_target(|t| t.droid = true),
            least,
            None,
        ),
        (
            "a disable at a droid",
            power(DISABLE, Kind::Disable),
            with_target(|t| t.droid = true),
            least,
            Some(Refusal::NotOnDroids),
        ),
        (
            "a disable at a disabled target",
            power(DISABLE, Kind::Disable),
            with_target(|t| t.disabled = true),
            least,
            Some(Refusal::Disabled),
        ),
        (
            "a disable at a free living target",
            power(DISABLE, Kind::Disable),
            scene(),
            least,
            None,
        ),
        (
            "a throw within reach",
            power(THROW, Kind::Damage),
            with_target(|t| t.in_reach = true),
            least,
            Some(Refusal::ThrowInReach),
        ),
        (
            "a throw out of reach",
            power(THROW, Kind::Damage),
            scene(),
            least,
            None,
        ),
        (
            "a buff that already runs",
            running_buff,
            scene(),
            least,
            Some(Refusal::Running),
        ),
        (
            "a buff that does not run",
            power(BUFF, Kind::Buff),
            scene(),
            least,
            None,
        ),
        (
            "a heal with nobody hurt",
            power(HEAL, Kind::Heal),
            scene(),
            least,
            Some(Refusal::NobodyHurt),
        ),
        (
            "a heal with an ally hurt",
            power(HEAL, Kind::Heal),
            hurt,
            least,
            None,
        ),
        (
            "a droids-only heal for a living chooser",
            Option_ {
                droids_only: true,
                ..power(HEAL, Kind::Heal)
            },
            hurt,
            least,
            Some(Refusal::WrongBody),
        ),
    ]
}

/// Each bid case is refused for its reason, or accepted. Whatever the
/// engine refuses for a reason of its own (`refusal`), its own scoring
/// scores 0, so a bid is never let through where the engine's own choice
/// would not be.
#[test]
fn bid_refusals() {
    approved_tests::init_stage_plugins();
    let book = &rules::DEFAULTS;
    let wrong: Vec<_> = bid_cases()
        .into_iter()
        .filter_map(|(name, option, scene, bid, wanted)| {
            let got = bid_refusal(&option, &scene, bid, book);
            let engine = refusal(&option, &scene);
            let scored = score_with_rules(&option, &scene, book);
            let consistent = engine.is_none() || scored == 0.0;
            (got != wanted || !consistent).then_some((name, got, engine, scored))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "wrong (case, refusal, engine's refusal, engine's score): {wrong:?}"
    );
}

/// Whether a choice heals, and its score in thousandths.
type Side = (bool, u32);

/// A heal comes first. A bid that is not a heal never replaces a heal the
/// engine chose, whatever its score. A heal bid replaces any choice that is
/// not a heal. Between two of the same kind, only a higher score wins.
#[test]
fn heal_priority() {
    approved_tests::init_stage_plugins();
    let cases: [(Side, Option<Side>, bool); 7] = [
        ((false, 1000), Some((true, 520)), false),
        ((false, MOST_BID_PERMILLE), Some((true, 501)), false),
        ((true, 520), Some((false, 900)), true),
        ((true, 600), Some((true, 520)), true),
        ((true, 520), Some((true, 520)), false),
        ((false, 700), Some((false, 650)), true),
        ((false, 501), None, true),
    ];
    let wrong: Vec<_> = (cases.iter())
        .filter(|(bid, own, wins)| bid_wins(*bid, *own) != *wins)
        .collect();
    assert!(
        wrong.is_empty(),
        "wrong (bid, engine's choice, wins): {wrong:?}"
    );
}

/// One mod's hook: its load index, and its bids as (row, score).
type ModBids = (u32, &'static [(u16, u32)]);

/// A case of `bid_scores_are_bounded`: the hooks, the bids the caller
/// accepts, and the winner as (row, score).
type BoundCase<'a> = (
    &'a [ModBids],
    &'a dyn Fn(&TacticBid) -> bool,
    Option<(u16, u32)>,
);

/// A hook list of one hook per entry of `hooks`.
fn tactics(hooks: &[ModBids]) -> HookList<dyn AiTactic> {
    let mut list: HookList<dyn AiTactic> = HookList::default();
    for (entry, &(mod_index, bids)) in hooks.iter().enumerate() {
        let hook = move |_: &AiView, out: &mut TacticBids| {
            for (tag, &(row, score_permille)) in bids.iter().enumerate() {
                out.push(TacticBid {
                    score_permille,
                    row,
                    tag: tag as u16,
                });
            }
        };
        let key = HookKey {
            priority: 0,
            mod_index,
            entry: entry as u32,
        };
        assert!(list.insert(key, Box::new(hook)).is_ok());
    }
    list
}

/// A score above `MOST_BID_PERMILLE` counts as `MOST_BID_PERMILLE` before
/// the caller sees it. So a bid of `u32::MAX` from a mod loaded later ties
/// with a bid of 1000 from a mod loaded earlier, and the earlier mod wins.
/// A bid the caller refuses never wins, and with every bid refused there
/// is no winner.
#[test]
fn bid_scores_are_bounded() {
    approved_tests::init_stage_plugins();
    let view = AiView::default();
    let any = |_: &TacticBid| true;
    let not_row_2 = |bid: &TacticBid| bid.row != 2;
    let cases: [BoundCase; 4] = [
        (
            &[(1, &[(1, u32::MAX)]), (0, &[(2, 1000)])],
            &any,
            Some((2, 1000)),
        ),
        (&[(0, &[(1, 2000), (2, 999)])], &any, Some((1, 1000))),
        (
            &[(0, &[(2, u32::MAX), (1, 600)])],
            &not_row_2,
            Some((1, 600)),
        ),
        (&[(0, &[(2, 600)])], &not_row_2, None),
    ];
    let highest = std::cell::Cell::new(0);
    let wrong: Vec<_> = (cases.iter().enumerate())
        .filter_map(|(at, (hooks, accepts, wanted))| {
            let seen = |bid: &TacticBid| {
                highest.set(highest.get().max(bid.score_permille));
                accepts(bid)
            };
            let got =
                best_bid(&tactics(hooks), &view, &seen).map(|bid| (bid.row, bid.score_permille));
            (got != *wanted).then_some((at, got))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "wrong (case, winner as (row, score)): {wrong:?}"
    );
    assert_eq!(
        highest.get(),
        MOST_BID_PERMILLE,
        "the highest score the caller saw"
    );
}

/// Only bids that would replace the engine's own choice compete to win.
/// When the engine chose a heal at 600, a damage bid at 1000 is filtered
/// out before ranking, so a heal bid at 800 wins. Among qualifying heal
/// bids of the same score, the mod with the lower load index still wins.
/// When the engine chose a non-heal at 600, both Damage 1000 and Heal 800
/// qualify, and the higher score (Damage 1000) wins because `best_bid` does
/// not rank heals ahead of other qualifying bids. When the engine chose a
/// non-heal at 900, Damage 850 cannot replace it, so Heal 800 wins. When
/// the engine chose a heal at 600 and a mod bids Damage 1000 and Heal 600,
/// neither qualifies and no bid wins.
#[test]
fn non_heal_bid_does_not_block_heal_bid() {
    approved_tests::init_stage_plugins();
    let book = &rules::DEFAULTS;
    let view = AiView::default();
    let hurt = Scene {
        lowest_ally_health: 0.4,
        ..scene()
    };
    let options = [
        power(DAMAGE, Kind::Damage),
        power(HEAL, Kind::Heal),
        power(HEAL_TWO, Kind::Heal),
    ];
    let option = |row: u16| {
        options
            .iter()
            .find(|option| option.choice == Choice::Power(row))
    };
    type Case = (
        &'static str,
        &'static [ModBids],
        Option<Side>,
        Option<(u16, u32)>,
    );
    let cases: [Case; 5] = [
        (
            "damage 1000 does not block heal 800 against engine heal 600",
            &[(0, &[(DAMAGE, 1000), (HEAL, 800)])],
            Some((true, 600)),
            Some((HEAL, 800)),
        ),
        (
            "lower mod index still wins among tied qualifying heals",
            &[(1, &[(DAMAGE, 1000), (HEAL, 800)]), (0, &[(HEAL_TWO, 800)])],
            Some((true, 600)),
            Some((HEAL_TWO, 800)),
        ),
        (
            "highest score wins when both damage and heal replace engine non-heal",
            &[(0, &[(DAMAGE, 1000), (HEAL, 800)])],
            Some((false, 600)),
            Some((DAMAGE, 1000)),
        ),
        (
            "lower damage bid does not block heal bid against high engine non-heal",
            &[(0, &[(DAMAGE, 850), (HEAL, 800)])],
            Some((false, 900)),
            Some((HEAL, 800)),
        ),
        (
            "tied heal bid does not beat engine heal 600 even beside damage 1000",
            &[(0, &[(DAMAGE, 1000), (HEAL, 600)])],
            Some((true, 600)),
            None,
        ),
    ];
    let wrong: Vec<_> = cases
        .iter()
        .filter_map(|(name, hooks, own, wanted)| {
            let got = winning_bid(&tactics(hooks), &view, &option, &hurt, *own, book)
                .map(|bid| (bid.row, bid.score_permille));
            (got != *wanted).then_some((*name, got, *wanted))
        })
        .collect();
    assert!(wrong.is_empty(), "wrong (case, got, wanted): {wrong:?}");
}

/// Lasting effects of `(row, until)` in slot order.
fn effects(slots: &[(u16, u64)]) -> Effects {
    let mut effects = Effects::default();
    for (slot, &(spell, until)) in effects.lasting.iter_mut().zip(slots) {
        *slot = Some(Lasting {
            modifies: Modifies::Visual,
            amount: 0,
            of: 0,
            until,
            spell,
            by: 0,
            id: 0,
            at: 0,
            third: 0,
            subtype: Default::default(),
        });
    }
    effects
}

/// Three lasting effects of row 282 and one of row 9 list rows 282 and 9
/// once each, with the end of the latest effect of each. An effect that no
/// power applied and an effect that has ended are left out. Twenty-four
/// effects of one row fill one entry.
#[test]
fn running_rows_are_listed_once() {
    approved_tests::init_stage_plugins();
    let now = 10_000;
    let mixed = effects(&[
        (282, 12_000),
        (9, 11_000),
        (282, 13_000),
        (u16::MAX, 20_000),
        (282, 12_500),
        (5, 9_000),
    ]);
    let running = RunningSpells::of(&mixed, now);
    assert_eq!(
        (running.rows(), running.ends()),
        (&[282, 9][..], &[13_000, 11_000][..])
    );
    let full = effects(&[(282, 12_000); 24]);
    assert_eq!(RunningSpells::of(&full, now).rows(), &[282]);
}

/// The engine's own choice treats a power as repeated while any lasting
/// effect of its row runs on the target. A bid may renew it once every
/// effect of the row ends within `RENEW_WITHIN_MS`, and not before.
#[test]
fn a_bid_renews_only_an_ending_effect() {
    approved_tests::init_stage_plugins();
    let now = 10_000;
    let cases: [(&[(u16, u64)], bool); 4] = [
        (&[(282, now + RENEW_WITHIN_MS + 1)], false),
        (&[(282, now + RENEW_WITHIN_MS)], true),
        (&[(282, now + 1), (282, now + 5_000)], false),
        (&[(282, now + 1), (9, now + 5_000)], true),
    ];
    let wrong: Vec<_> = (cases.iter().enumerate())
        .filter_map(|(at, (slots, renews))| {
            let mark = Mark {
                running: RunningSpells::of(&effects(slots), now),
                ..Mark::default()
            };
            let engine_repeats = repeats(282, &mark);
            let bid_repeats = repeats(282, &renewable(mark, now));
            (!engine_repeats || bid_repeats == *renews).then_some((at, engine_repeats, bid_repeats))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "wrong (case, engine repeats, bid repeats): {wrong:?}"
    );
}

/// The view of the enemy tactic hooks lists the chooser itself and the
/// living foes and allies it sees by its sight range, its line of sight and
/// stealth, nearest first, with each running row once
/// (`sim_probes::tactic_probes`).
#[test]
fn tactic_view() {
    approved_tests::init_stage_plugins();
    let checks = sim_probes::tactic_probes();
    for (name, result) in &checks {
        println!("{name}: {result:?}");
    }
    assert_eq!(checks.len(), 2, "tactic view probes went missing");
    let failed: Vec<_> = checks
        .iter()
        .filter(|(_, result)| result.is_err())
        .collect();
    assert!(failed.is_empty(), "tactic view probes failed: {failed:?}");
}
