//! The hook lists and the bounds of the hooks' values (`sim::hooks`,
//! `docs/SIM.md`, section "Hooks"). These tests need no game data. The
//! probe group "sith bleed" runs the hooks in a real fight.

use sim::hooks::{
    AiSeen, AiView, CastCtx, CmdKind, DamageMod, EffectCmd, EffectCmds, HookKey, HookList, Hooks,
    MOST_AI_SEEN, MOST_AI_SPELLS, MOST_CAST_TARGETS, MOST_EFFECT_CMDS, MOST_TACTIC_BIDS, NO_ID,
    StatDelta, TacticBid, TacticBids,
};

fn key(priority: i32, mod_index: u32, entry: u32) -> HookKey {
    HookKey {
        priority,
        mod_index,
        entry,
    }
}

/// A list runs its hooks by priority, then by the mod's load index, then by
/// the entry ID, whatever order they were added in. A second hook at a key
/// the list already has is refused. (proposed 2026-12-05, awaiting
/// approval)
#[test]
fn hooks_run_in_key_order() {
    let added = [
        key(1, 0, 0),
        key(0, 2, 0),
        key(0, 1, 5),
        key(-1, 9, 9),
        key(0, 1, 2),
    ];
    let mut list: HookList<dyn Fn() -> HookKey + Send + Sync> = HookList::new();
    for at in added {
        assert_eq!(list.insert(at, Box::new(move || at)), Ok(()));
    }
    assert_eq!(
        list.insert(key(0, 1, 2), Box::new(|| key(0, 0, 0))),
        Err(key(0, 1, 2))
    );
    let ran: Vec<HookKey> = list.iter().map(|hook| hook()).collect();
    let wanted = [
        key(-1, 9, 9),
        key(0, 1, 2),
        key(0, 1, 5),
        key(0, 2, 0),
        key(1, 0, 0),
    ];
    assert_eq!(ran, wanted);
    assert_eq!(list.keys().collect::<Vec<_>>(), wanted);
    assert!(Hooks::default().is_empty());
}

/// The damage hooks' factor composes in order and is held between 0 and 4
/// times. A status hook's change is held to 100 points each way. (proposed
/// 2026-12-05, awaiting approval)
#[test]
fn damage_and_status_bounds() {
    let cases: [(&[u32], i32, i32); 5] = [
        (&[], 1000, 1000),
        (&[110], 1000, 1100),
        (&[110, 200], 1000, 2200),
        (&[1000], 1000, 4000),
        (&[0, 300], 1000, 0),
    ];
    for (percents, damage, wanted) in cases {
        let mut acc = DamageMod::default();
        for percent in percents {
            acc.scale_percent(*percent);
        }
        assert_eq!(acc.scaled(damage), wanted, "{percents:?}");
        assert_eq!(acc.status(), None);
    }
    let held = StatDelta {
        vitality: -1_000_000,
        force_points: 25,
    }
    .bounded();
    assert_eq!((held.vitality, held.force_points), (-10_000, 25));
}

/// A power hook's command list keeps at most `MOST_EFFECT_CMDS` commands,
/// an unknown kind is refused, and a cast names only its caster, its
/// target and the characters it caught. (proposed 2026-12-05, awaiting
/// approval)
#[test]
fn power_commands_are_bounded() {
    let mut out = EffectCmds::default();
    let pushed = (0..MOST_EFFECT_CMDS + 2)
        .filter(|at| out.push(EffectCmd::new(CmdKind::Push, *at as u32)))
        .count();
    assert_eq!(
        (pushed, out.given().len()),
        (MOST_EFFECT_CMDS, MOST_EFFECT_CMDS)
    );
    assert_eq!(CmdKind::of(0), None);
    assert_eq!(
        CmdKind::of(CmdKind::RemoveLasting as u8),
        Some(CmdKind::RemoveLasting)
    );
    let mut caught = [NO_ID; MOST_CAST_TARGETS];
    caught[0] = 7;
    let ctx = CastCtx {
        now_ms: 0,
        at: [0.0; 3],
        caster: 1,
        target: 2,
        caught,
        row: 0,
        caught_count: 1,
    };
    let named: Vec<u32> = [1, 2, 7, 8, NO_ID]
        .into_iter()
        .filter(|who| ctx.names(*who))
        .collect();
    assert_eq!(named, [1, 2, 7]);
}

/// An enemy tactic hook's bid list keeps at most `MOST_TACTIC_BIDS` bids.
/// The view's lists of characters and of running power rows never read past
/// their arrays, whatever count a value says. (proposed 2026-12-05,
/// awaiting approval)
#[test]
fn tactic_values_are_bounded() {
    let mut out = TacticBids::default();
    let pushed = (0..MOST_TACTIC_BIDS + 2)
        .filter(|at| {
            out.push(TacticBid {
                score_permille: 1000,
                row: *at as u16,
                tag: 0,
            })
        })
        .count();
    assert_eq!(
        (pushed, out.given().len()),
        (MOST_TACTIC_BIDS, MOST_TACTIC_BIDS)
    );
    let seen = AiSeen {
        spell_count: u16::MAX,
        ..AiSeen::default()
    };
    assert_eq!(seen.spells().len(), MOST_AI_SPELLS);
    let view = AiView {
        seen_count: u32::MAX,
        ..AiView::default()
    };
    assert_eq!(view.seen().len(), MOST_AI_SEEN);
}
