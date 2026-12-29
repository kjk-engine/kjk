//! The hook lists and the bounds of the hooks' values (`sim::hooks`,
//! `docs/SIM.md`, section "Hooks"). These tests need no game data. The
//! probe group "sith bleed" runs the hooks in a real fight.

use std::sync::Mutex;

use script_ncs::vm::ObjectId;
use sim::combat::Fighter;
use sim::combat::damage::{self, Blow, FriendlyFire, Relation, Source};
use sim::combat::effects::{self, Lasting, Modifies, POISON_ID};
use sim::combat::fighter::Location;
use sim::combat::force::Power;
use sim::combat::items::{Course, NO_EFFECT, Poisoned, Shielded};
use sim::combat::sheet::Sheet;
use sim::combat::spells;
use sim::hooks::{
    AiSeen, AiView, CastCtx, CmdKind, DamageCtx, DamageHook, DamageMod, DamageSite, EffectCmd,
    EffectCmds, HookKey, HookList, Hooks, LastingView, MOST_AI_SEEN, MOST_AI_SPELLS,
    MOST_CAST_TARGETS, MOST_EFFECT_CMDS, MOST_STAT_DELTA, MOST_TACTIC_BIDS, MOST_TEMPORARY_POINTS,
    NO_ID, PowerEffect, StatDelta, StatusBatch, StatusEffect, StatusEntry, StatusRequest,
    TacticBid, TacticBids, Ticked, UNTYPED, put_status, run_power,
};
use sim::script::effects::Effect;
use sim::script::{Cast, State};
use sim::{EffectIds, SimId};

/// A character whose temporary vitality fell below 0 takes a hit without a
/// panic, and the temporary vitality takes none of the hit. A power hook's
/// `AddLasting` of -1 vitality left a character in that state before the
/// fix. (proposed 2026-12-06, awaiting approval)
#[test]
fn negative_vitality_takes_a_hit() {
    approved_tests::init_stage_plugins();
    let mut pack = sim::combat::items::Pack {
        vitality: -100,
        ..Default::default()
    };
    assert_eq!(pack.soak(500), 0);
    assert_eq!(pack.vitality, -100);
}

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
    approved_tests::init_stage_plugins();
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
    approved_tests::init_stage_plugins();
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
    approved_tests::init_stage_plugins();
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
    approved_tests::init_stage_plugins();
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

/// A lasting effect of row 282 that changes `modifies` by `amount`, of
/// `of`, with ID `id`, running until 10 seconds.
fn lasting(modifies: Modifies, amount: i16, of: u8, id: u32) -> Lasting {
    Lasting {
        modifies,
        amount,
        of,
        until: 10_000,
        spell: 282,
        by: 1,
        id,
        at: 0,
        third: 0,
        subtype: Default::default(),
    }
}

/// The kinds of lasting effect a mod asks for, and what each becomes: the
/// amount kept, or `None` when the kind is refused. Faction, State and Fury
/// are refused. Force points and vitality are held between 0 and 100
/// points. A duration of 0 is refused for every kind.
const LASTING_ASKS: [(Modifies, i32, u32, Option<i16>); 9] = [
    (Modifies::Ability, 4, 1000, Some(4)),
    (Modifies::Defence, -40_000, 1000, Some(i16::MIN)),
    (Modifies::Vitality, -1, 1000, Some(0)),
    (Modifies::Vitality, 500, 1000, Some(MOST_TEMPORARY_POINTS)),
    (
        Modifies::ForcePoints,
        30_000,
        1000,
        Some(MOST_TEMPORARY_POINTS),
    ),
    (Modifies::ForcePoints, 50, 0, None),
    (Modifies::Faction, 3, 1000, None),
    (Modifies::State, 1, 1000, None),
    (Modifies::Fury, 1, 1000, None),
];

/// A damage hook's status request goes through the same checks as a power
/// hook's `AddLasting`. An allowed kind is put on the target with its held
/// amount and the next effect ID. A refused kind puts nothing on and takes
/// no ID. (proposed 2026-12-06, awaiting approval)
#[test]
fn put_status_keeps_safe_kinds() {
    approved_tests::init_stage_plugins();
    for (modifies, amount, duration_ms, wanted) in LASTING_ASKS {
        let mut fighter = Fighter::fresh(100, 50);
        let mut next = EffectIds::alone(7);
        let status = StatusRequest {
            duration_ms,
            spell: 282,
            amount: amount.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            modifies: modifies.index(),
            of: 2,
            wanted: 1,
        };
        put_status(&mut fighter, status, SimId(1), &mut next, 500);
        let put: Vec<(Modifies, i16, u32, u64)> = fighter
            .effects
            .lasting
            .iter()
            .flatten()
            .map(|lasting| (lasting.modifies, lasting.amount, lasting.id, lasting.until))
            .collect();
        let expected: Vec<(Modifies, i16, u32, u64)> = wanted
            .map(|kept| (modifies, kept, 7, 500 + u64::from(duration_ms)))
            .into_iter()
            .collect();
        assert_eq!(put, expected, "{modifies:?} {amount}");
        assert_eq!(next.peek(), if wanted.is_some() { 8 } else { 7 });
    }
}

/// A cast of row `row` by character 1 at character 2, which caught
/// character 3.
fn cast(row: u16) -> Cast {
    Cast {
        caster: ObjectId(1),
        row,
        target: ObjectId(2),
        at: [0.0; 3],
        caught: vec![ObjectId(3)],
        rolled: Vec::new(),
        from_item: false,
        area_effect: None,
        delivery: sim::script::CastDelivery::RealTime,
    }
}

/// What `run_power` makes of the hooks `hooks` on the casts of `rows`, of
/// which only 282 is a Force power: the effects applied, each with its
/// target, and the removals.
type Ran = (
    Vec<(u32, Effect, Option<u64>)>,
    Vec<(u32, Option<u32>, u32)>,
);

fn powered(hooks: Vec<Box<dyn PowerEffect>>, rows: &[u16]) -> Ran {
    let mut list: HookList<dyn PowerEffect> = HookList::new();
    for (at, hook) in hooks.into_iter().enumerate() {
        assert!(list.insert(key(0, at as u32, 0), hook).is_ok());
    }
    let casts: Vec<Cast> = rows.iter().map(|row| cast(*row)).collect();
    let mut state = State::default();
    run_power(&list, &casts, |row| row == 282, &mut state, 100);
    let applied = state
        .applied
        .iter()
        .map(|applied| (applied.target.0, applied.effect.clone(), applied.until))
        .collect();
    (applied, state.removed)
}

/// One hook that gives `cmds` on every cast.
fn giving(cmds: Vec<EffectCmd>) -> Box<dyn PowerEffect> {
    Box::new(move |_: &CastCtx, out: &mut EffectCmds| {
        for cmd in &cmds {
            out.push(*cmd);
        }
    })
}

fn lasting_cmd(modifies: Modifies, amount: i32, duration_ms: u32) -> EffectCmd {
    EffectCmd {
        amount,
        duration_ms,
        modifies: modifies.index(),
        ..EffectCmd::new(CmdKind::AddLasting, 2)
    }
}

fn damage_cmd(damage_type: u8) -> EffectCmd {
    EffectCmd {
        amount: 7,
        damage_type,
        ..EffectCmd::new(CmdKind::Damage, 3)
    }
}

/// Each command of a power hook, alone, and what the host makes of it.
/// `AddLasting` keeps only the kinds mods may use, with their held amounts.
/// Damage takes the types 0 to 12 and `UNTYPED`, and refuses 13 to 15.
/// `RemoveLasting` becomes a removal and `Push` a push. A command naming a
/// character the cast does not name is dropped. (proposed 2026-12-06,
/// awaiting approval)
#[test]
fn power_commands_are_checked() {
    approved_tests::init_stage_plugins();
    let modifier = |modifies, amount| {
        let effect = Effect::Modifier {
            modifies,
            amount,
            of: 0,
        };
        vec![(2, effect, Some(1100))]
    };
    let damage = |kind| vec![(3, Effect::Damage { amount: 7, kind }, None)];
    let mut cases: Vec<(EffectCmd, Ran)> = LASTING_ASKS
        .iter()
        .map(|&(modifies, amount, duration_ms, wanted)| {
            let cmd = lasting_cmd(modifies, amount, duration_ms);
            let applied = match (wanted, duration_ms) {
                (Some(kept), 1000) => modifier(modifies, kept),
                _ => Vec::new(),
            };
            (cmd, (applied, Vec::new()))
        })
        .collect();
    cases.extend([
        (damage_cmd(0), (damage(1), Vec::new())),
        (damage_cmd(12), (damage(1 << 12), Vec::new())),
        (damage_cmd(UNTYPED), (damage(0), Vec::new())),
        (damage_cmd(13), (Vec::new(), Vec::new())),
        (damage_cmd(15), (Vec::new(), Vec::new())),
        (
            EffectCmd {
                id: 9,
                ..EffectCmd::new(CmdKind::RemoveLasting, 3)
            },
            (Vec::new(), vec![(3, Some(9), 0)]),
        ),
        (
            EffectCmd::new(CmdKind::Push, 1),
            (vec![(1, Effect::Pushed { from: None }, None)], Vec::new()),
        ),
        (EffectCmd::new(CmdKind::Push, 4), (Vec::new(), Vec::new())),
        (
            EffectCmd {
                kind: 0,
                ..EffectCmd::new(CmdKind::Push, 1)
            },
            (Vec::new(), Vec::new()),
        ),
    ]);
    for (cmd, wanted) in cases {
        assert_eq!(powered(vec![giving(vec![cmd])], &[282]), wanted, "{cmd:?}");
    }
}

/// Power hooks run only on the casts of Force powers, not on an item's
/// cast such as a medkit's, a stim's or a grenade's. Each hook starts with
/// an empty command list of its own. A first hook that fills its list does
/// not stop a second hook's command, and the second hook cannot clear the
/// first hook's commands. (proposed 2026-12-06, awaiting approval)
#[test]
fn power_hooks_have_their_own_commands() {
    approved_tests::init_stage_plugins();
    let full = giving(vec![EffectCmd::new(CmdKind::Push, 1); MOST_EFFECT_CMDS + 1]);
    let second: Box<dyn PowerEffect> = Box::new(|_: &CastCtx, out: &mut EffectCmds| {
        assert_eq!(out.len, 0, "the second hook sees the first hook's commands");
        *out = EffectCmds::default();
        out.push(EffectCmd::new(CmdKind::Push, 2));
    });
    let (applied, removed) = powered(vec![full, second], &[100, 282, 101]);
    let targets: Vec<u32> = applied.iter().map(|(who, ..)| *who).collect();
    let mut wanted = vec![1; MOST_EFFECT_CMDS];
    wanted.push(2);
    assert_eq!((targets, removed), (wanted, Vec::new()));
}

/// The damage of a blow from `source` with one damage hook for each of
/// `scales`, run in turn. A hook scales the factor by its percent, or sets
/// the factor to `u32::MAX` when its percent is 0.
fn hooked_damage(source: Source, scales: &[u32]) -> i32 {
    let mut list: HookList<dyn DamageHook> = HookList::new();
    for (at, scale) in scales.iter().copied().enumerate() {
        let hook = move |_: &DamageCtx, _: &[LastingView], acc: &mut DamageMod| match scale {
            0 => acc.scale_permille = u32::MAX,
            percent => acc.scale_percent(percent),
        };
        assert!(list.insert(key(0, at as u32, 0), Box::new(hook)).is_ok());
    }
    let blow = Blow {
        attacker: None,
        relation: Relation::Hostile,
        source,
        location: Location::None,
        direction: None,
        sneak: 0,
        aim: 0,
    };
    let site = DamageSite {
        hooks: &list,
        target: SimId(2),
        effects: None,
        now: 0,
        spell: 0,
        components: None,
        writes: None,
    };
    let soldier = Sheet::dev_soldier();
    let mut rng = sim::SimRng::new(1, 0);
    let book = &rules::DEFAULTS;
    let game = sim::combat::passive::Game::K1;
    damage::assess_with_rules(
        &blow,
        None,
        &soldier,
        FriendlyFire::Off,
        game,
        &mut rng,
        book,
        site,
    )
    .damage
}

/// The damage hooks' factor is held at 4 times after each hook. A first
/// hook that sets it to `u32::MAX` leaves 4 times, so a second hook's 50%
/// makes 2 times. The hooks never run on the story's death, so a hook that
/// sets the factor to 0 leaves the death's blow as it is. (proposed
/// 2026-12-06, awaiting approval)
#[test]
fn damage_hooks_are_bounded_and_skip_death() {
    approved_tests::init_stage_plugins();
    let script = Source::Script {
        damage: 10,
        damage_type: None,
        cast: false,
        shot: None,
        staged: false,
    };
    let plain = hooked_damage(script, &[]);
    let death = hooked_damage(Source::Death, &[]);
    assert_eq!(plain, 1000);
    let cases: [(Source, &[u32], i32); 5] = [
        (script, &[0], 4 * plain),
        (script, &[0, 50], 2 * plain),
        (script, &[50, 0], 4 * plain),
        (script, &[1], plain / 100),
        (Source::Death, &[1], death),
    ];
    for (source, scales, wanted) in cases {
        assert_eq!(
            hooked_damage(source, scales),
            wanted,
            "{source:?} {scales:?}"
        );
    }
}

/// A status hook that writes the order it saw each entry in, as
/// (bearer, effect ID), and asks for -1 point per entry.
struct Recorder(Mutex<Vec<(u32, u32)>>);

impl StatusEffect for Recorder {
    fn tick(&self, entry: &mut StatusEntry, _now_ms: u64, _dt_ms: u32, out: &mut StatDelta) {
        self.0
            .lock()
            .expect("recorder")
            .push((entry.bearer, entry.slot.id));
        out.vitality = -100;
    }
}

/// A batched status hook written by hand: one call for the whole step.
/// It drains `per_entry` hundredths per entry and tries to set every
/// slot's `of` to 99 and its amount to 500.
struct Batched {
    per_entry: i32,
    calls: Mutex<u32>,
}

impl StatusEffect for Batched {
    fn tick_all(&self, _: u64, _: u32, entries: &mut [StatusEntry], out: &mut [StatDelta]) {
        *self.calls.lock().expect("calls") += 1;
        for (entry, out) in entries.iter_mut().zip(out) {
            entry.slot.of = 99;
            entry.slot.amount = 500;
            out.vitality = self.per_entry;
            out.force_points = self.per_entry;
        }
    }
}

/// Three fighters: a living one with an Ability, a Faction and a
/// ForcePoints effect, a dead one with an effect, and a living one with an
/// effect that ended at 50 ms and a running Defence effect.
fn bearers() -> Vec<(SimId, Fighter)> {
    let mut first = Fighter::fresh(100, 50);
    first.effects.lasting[0] = Some(lasting(Modifies::Ability, 2, 1, 10));
    first.effects.lasting[3] = Some(lasting(Modifies::Faction, 4, 5, 11));
    first.effects.lasting[5] = Some(lasting(Modifies::ForcePoints, 20, 0, 12));
    let mut dead = Fighter::fresh(100, 50);
    dead.hp = 0;
    dead.life = sim::combat::fighter::Life::Dead;
    dead.effects.lasting[0] = Some(lasting(Modifies::Ability, 2, 1, 20));
    let mut third = Fighter::fresh(100, 50);
    third.effects.lasting[1] = Some(Lasting {
        until: 50,
        ..lasting(Modifies::Ability, 2, 1, 30)
    });
    third.effects.lasting[2] = Some(lasting(Modifies::Defence, 2, 0, 31));
    vec![(SimId(5), first), (SimId(6), dead), (SimId(9), third)]
}

/// Gathers `fighters` at 100 ms, runs `hooks` on them and settles each
/// bearer with a most of 100 vitality and 50 Force points. Returns what
/// each bearer received.
fn ticked(hooks: &HookList<dyn StatusEffect>, fighters: &mut [(SimId, Fighter)]) -> Vec<Ticked> {
    let mut batch = StatusBatch::default();
    for (at, (id, fighter)) in fighters.iter().enumerate() {
        batch.gather(at, *id, fighter, 100);
    }
    let ticked = batch.run(hooks, 100, 8);
    for one in &ticked {
        batch.settle(one, &mut fighters[one.bearer].1, (100, 50));
    }
    ticked
}

/// The status hooks see every running effect of every living character in
/// one batch. The batch lists the characters in the sim's order, then the
/// effects in slot order, and leaves out the dead and the effects that
/// ended. A hook written per entry gets the same entries in the same order
/// as one call per entry would. The points of all of one bearer's entries
/// and all hooks add up to one change, held to 100 points. A hook's change
/// of `of` and of the amount stays only on the kinds mods may use, with
/// the amount held as `mod_amount` holds it. (proposed 2026-12-06, awaiting
/// approval)
#[test]
fn status_hooks_run_in_one_batch() {
    approved_tests::init_stage_plugins();
    let recorder = Recorder(Mutex::new(Vec::new()));
    let mut hooks: HookList<dyn StatusEffect> = HookList::new();
    let recorded: &'static Recorder = Box::leak(Box::new(recorder));
    struct Shared(&'static Recorder);
    impl StatusEffect for Shared {
        fn tick(&self, entry: &mut StatusEntry, now: u64, dt: u32, out: &mut StatDelta) {
            self.0.tick(entry, now, dt, out)
        }
    }
    assert!(
        hooks
            .insert(key(0, 0, 0), Box::new(Shared(recorded)))
            .is_ok()
    );
    let batched: &'static Batched = Box::leak(Box::new(Batched {
        per_entry: -6_000,
        calls: Mutex::new(0),
    }));
    struct SharedBatch(&'static Batched);
    impl StatusEffect for SharedBatch {
        fn tick_all(&self, now: u64, dt: u32, entries: &mut [StatusEntry], out: &mut [StatDelta]) {
            self.0.tick_all(now, dt, entries, out)
        }
    }
    assert!(
        hooks
            .insert(key(0, 1, 0), Box::new(SharedBatch(batched)))
            .is_ok()
    );
    let mut fighters = bearers();
    let ticked = ticked(&hooks, &mut fighters);
    let seen = recorded.0.lock().expect("recorder").clone();
    assert_eq!(seen, [(5, 10), (5, 11), (5, 12), (9, 31)]);
    assert_eq!(*batched.calls.lock().expect("calls"), 1);
    let deltas: Vec<(usize, StatDelta)> =
        ticked.iter().map(|one| (one.bearer, one.delta)).collect();
    let held = StatDelta {
        vitality: -MOST_STAT_DELTA,
        force_points: -MOST_STAT_DELTA,
    };
    let one_entry = StatDelta {
        vitality: -6_100,
        force_points: -6_000,
    };
    assert_eq!(deltas, [(0, held), (2, one_entry)]);
    let slots = |fighter: &Fighter| -> Vec<(Modifies, i16, u8)> {
        fighter
            .effects
            .lasting
            .iter()
            .flatten()
            .map(|lasting| (lasting.modifies, lasting.amount, lasting.of))
            .collect()
    };
    assert_eq!(
        slots(&fighters[0].1),
        [
            (Modifies::Ability, 500, 99),
            (Modifies::Faction, 4, 5),
            (Modifies::ForcePoints, MOST_TEMPORARY_POINTS, 99),
        ]
    );
    assert_eq!(slots(&fighters[1].1), [(Modifies::Ability, 2, 1)]);
    assert_eq!((fighters[0].1.hp, fighters[0].1.fp), (100, 0));
    assert_eq!((fighters[2].1.hp, fighters[2].1.fp), (10_000 - 6_100, 0));
}

/// A hook written as a closure over one slot and a hook written over the
/// whole batch, doing the same thing, leave the same fighters and the same
/// changes. A status hook adds no more than the bearer's most, and never
/// takes it below 1 vitality point. (proposed 2026-12-06, awaiting approval)
#[test]
fn per_entry_and_batched_hooks_agree() {
    approved_tests::init_stage_plugins();
    let mut per_entry: HookList<dyn StatusEffect> = HookList::new();
    let closure = |slot: &mut LastingView, dt_ms: u32, out: &mut StatDelta| {
        slot.third = slot.third.wrapping_add(dt_ms);
        out.vitality = 50_000;
        out.force_points = -50_000;
    };
    assert!(per_entry.insert(key(0, 0, 0), Box::new(closure)).is_ok());
    struct Whole;
    impl StatusEffect for Whole {
        fn tick_all(&self, _: u64, dt: u32, entries: &mut [StatusEntry], out: &mut [StatDelta]) {
            for (entry, out) in entries.iter_mut().zip(out) {
                entry.slot.third = entry.slot.third.wrapping_add(dt);
                *out = StatDelta {
                    vitality: 50_000,
                    force_points: -50_000,
                };
            }
        }
    }
    let mut whole: HookList<dyn StatusEffect> = HookList::new();
    assert!(whole.insert(key(0, 0, 0), Box::new(Whole)).is_ok());
    let (mut one, mut other) = (bearers(), bearers());
    for (_, fighter) in one.iter_mut().chain(other.iter_mut()) {
        fighter.hp = 5_000;
    }
    assert_eq!(ticked(&per_entry, &mut one), ticked(&whole, &mut other));
    assert_eq!(one, other);
    assert_eq!((one[0].1.hp, one[0].1.fp), (10_000, 0));
    assert_eq!(one[0].1.effects.lasting[0].map(|slot| slot.third), Some(8));
}

/// A world keeps its hooks when it is rebuilt from a snapshot in place
/// (`SimWorld::restore_from`), on the same level and on another. Loading a
/// level (`SimWorld::install`) and building a world fresh from a snapshot
/// leave it with none, until the host sets them again. (proposed 2026-12-06, awaiting
/// approval)
#[test]
fn hooks_survive_restore_from() {
    approved_tests::init_stage_plugins();
    let setup = sim::determinism::Setup::pinned();
    let arena = approved_tests::arena();
    let proving = approved_tests::proving_ground();
    let mut world = sim::SimWorld::new(setup.world, arena.clone()).expect("arena world");
    let hooks = || {
        let mut hooks = Hooks::default();
        let hook = |_: &DamageCtx, _: &[LastingView], _: &mut DamageMod| {};
        assert!(hooks.damage.insert(key(3, 1, 2), Box::new(hook)).is_ok());
        hooks
    };
    world.set_hooks(hooks());
    let in_arena = world.snapshot();
    let in_proving = world
        .install(proving.clone(), None)
        .expect("proving ground");
    assert!(world.hooks().is_empty());
    world.set_hooks(hooks());
    let cases = [
        (&in_proving, &proving),
        (&in_arena, &arena),
        (&in_arena, &arena),
    ];
    for (snapshot, level) in cases {
        world.restore_from(snapshot, level).expect("restore");
        let keys: Vec<HookKey> = world.hooks().damage.keys().collect();
        assert_eq!(keys, [key(3, 1, 2)]);
    }
    let fresh = sim::SimWorld::from_snapshot(&in_arena, arena).expect("fresh");
    assert!(fresh.hooks().is_empty());
}

/// A damage hook status request whose spell row is a first-party Speed,
/// Protect or Absorb toggle is refused. It adds no lasting effect, starts no
/// Force toggle, takes no effect ID and does not mark an active Protect
/// toggle as scripted. (proposed 2026-12-06, awaiting approval)
#[test]
fn put_status_refuses_force_toggles() {
    approved_tests::init_stage_plugins();
    let toggle_rows = [
        spells::FORCE_POWER_SPEED_BURST,
        spells::FORCE_POWER_KNIGHT_SPEED,
        spells::FORCE_POWER_SPEED_MASTERY,
        spells::FORCE_POWER_FORCE_AURA,
        spells::FORCE_POWER_FORCE_SHIELD,
        spells::FORCE_POWER_FORCE_ARMOR,
        spells::FORCE_POWER_RESIST_FORCE,
        spells::FORCE_POWER_FORCE_IMMUNITY,
    ];
    for spell in toggle_rows {
        let mut fighter = Fighter::fresh(100, 50);
        let mut next = EffectIds::alone(7);
        let status = StatusRequest {
            duration_ms: 5_000,
            spell,
            amount: 2,
            modifies: Modifies::Defence.index(),
            of: 0,
            wanted: 1,
        };
        put_status(&mut fighter, status, SimId(1), &mut next, 500);
        assert_eq!(
            fighter.effects.lasting.iter().flatten().count(),
            0,
            "{spell}"
        );
        assert_eq!(
            (
                fighter.force.speed_until,
                fighter.force.speed_level,
                fighter.force.protect_until,
                fighter.force.protect_level,
                fighter.force.absorb_until,
                fighter.force.absorb_level,
            ),
            (0, 0, 0, 0, 0, 0),
            "{spell}"
        );
        assert_eq!(next.peek(), 7, "{spell}");
    }

    let mut protected = Fighter::fresh(100, 50);
    protected.force.protect_until = 5_000;
    protected.force.protect_level = 2;
    let mut next = EffectIds::alone(7);
    put_status(
        &mut protected,
        StatusRequest {
            duration_ms: 5_000,
            spell: spells::FORCE_POWER_FORCE_AURA,
            amount: 2,
            modifies: Modifies::Defence.index(),
            of: 0,
            wanted: 1,
        },
        SimId(1),
        &mut next,
        500,
    );
    assert!(!protected.effects.scripted(Power::Protect, 500));
    assert_eq!(protected.effects.lasting.iter().flatten().count(), 0);
    assert_eq!(next.peek(), 7);

    let mut plain = Fighter::fresh(100, 50);
    put_status(
        &mut plain,
        StatusRequest {
            duration_ms: 5_000,
            spell: 282,
            amount: 2,
            modifies: Modifies::Defence.index(),
            of: 0,
            wanted: 1,
        },
        SimId(1),
        &mut next,
        500,
    );
    assert_eq!(plain.effects.lasting.iter().flatten().count(), 1);
    assert_eq!(next.peek(), 8);
}

/// A damage hook status request that adds temporary vitality or temporary
/// Force points grants those points on the target as well as adding the
/// lasting effect, held between 0 and `MOST_TEMPORARY_POINTS`. (proposed
/// 2026-12-06, awaiting approval)
#[test]
fn put_status_adds_temporary_points() {
    approved_tests::init_stage_plugins();
    let mut fighter = Fighter::fresh(100, 50);
    let mut next = EffectIds::alone(1);
    let request = |modifies: Modifies, amount: i16| StatusRequest {
        duration_ms: 5_000,
        spell: 282,
        amount,
        modifies: modifies.index(),
        of: 0,
        wanted: 1,
    };

    put_status(
        &mut fighter,
        request(Modifies::Vitality, 25),
        SimId(1),
        &mut next,
        500,
    );
    assert_eq!(fighter.pack.vitality, 2_500);
    assert_eq!(fighter.effects.sum(Modifies::Vitality, 500), 25);
    assert_eq!(fighter.fp, 5_000);

    put_status(
        &mut fighter,
        request(Modifies::ForcePoints, 30),
        SimId(1),
        &mut next,
        500,
    );
    assert_eq!(fighter.fp, 8_000);
    assert_eq!(fighter.effects.sum(Modifies::ForcePoints, 500), 30);
    assert_eq!(fighter.pack.vitality, 2_500);

    let max_centi = i32::from(MOST_TEMPORARY_POINTS) * 100;
    put_status(
        &mut fighter,
        request(Modifies::Vitality, 500),
        SimId(1),
        &mut next,
        500,
    );
    assert_eq!(fighter.pack.vitality, 2_500 + max_centi);
    put_status(
        &mut fighter,
        request(Modifies::Vitality, -10),
        SimId(1),
        &mut next,
        500,
    );
    assert_eq!(fighter.pack.vitality, 2_500 + max_centi);

    put_status(
        &mut fighter,
        request(Modifies::ForcePoints, 500),
        SimId(1),
        &mut next,
        500,
    );
    assert_eq!(fighter.fp, 8_000 + max_centi);
    put_status(
        &mut fighter,
        request(Modifies::ForcePoints, -10),
        SimId(1),
        &mut next,
        500,
    );
    assert_eq!(fighter.fp, 8_000 + max_centi);
}

/// A power hook removal command that names the poison ID or an item energy
/// shield's ID is dropped and does not remove them from the target, while a
/// normal lasting effect ID is still removed. (proposed 2026-12-06, awaiting
/// approval)
#[test]
fn power_hooks_cannot_remove_poison_or_item_shields() {
    approved_tests::init_stage_plugins();
    let mut fighter = Fighter::fresh(100, 50);
    let course = Course {
        points: 2,
        drains: [0; 6],
        every_ms: 3_000,
        for_ms: 9_000,
        dc: 15,
    };
    fighter.pack.poison = Some(Poisoned::new(SimId(1), course, 100, None));
    fighter.pack.shield = Some(Shielded::item(10, 1, 40, 10_000));
    fighter.effects.lasting[0] = Some(lasting(Modifies::Defence, 2, 0, 9));

    let cmds = vec![
        EffectCmd {
            id: POISON_ID,
            ..EffectCmd::new(CmdKind::RemoveLasting, 2)
        },
        EffectCmd {
            id: NO_EFFECT,
            ..EffectCmd::new(CmdKind::RemoveLasting, 2)
        },
        EffectCmd {
            id: 9,
            ..EffectCmd::new(CmdKind::RemoveLasting, 2)
        },
    ];
    let (applied, removed) = powered(vec![giving(cmds)], &[282]);
    assert!(applied.is_empty());
    assert_eq!(removed, vec![(2, Some(9), 0)]);

    for (_, id, _) in removed {
        effects::remove(&mut fighter, id, 100);
    }
    assert!(fighter.pack.poison.is_some());
    assert!(fighter.pack.shield.is_some());
    assert!(fighter.effects.lasting[0].is_none());
}
