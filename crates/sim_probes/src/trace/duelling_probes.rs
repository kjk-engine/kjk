//! The probes of how fighters pace and spend a fight under the Advanced
//! rules (`kjk sim probes --only duelling`). Special moves use up Stamina,
//! for every character, and a Force user's Force points are left for the
//! Force powers; under Jedi Academy's rules the older bar still pays.

mod late;
mod missed;
mod reach;
pub(super) mod stamina;
pub mod targeted;
mod unguarded;

use super::duels::play;
use crate::Seat;
use crate::combat::Missile;
use crate::combat::pace::{
    Arms, Charge, Dice, Keys, Pace as Pacing, PaceWire as _, Sight, TIP, Tier, Way, guard_delay_ms,
    guard_is_down, hit_lock_ms,
};
use crate::combat::saber::duel::exchange;
use crate::combat::saber::duel::standing::{cap, may_start_special, special_cost};
use crate::combat::saber::duel::{Duel, Pace, swing_speed};
use crate::combat::saber::{Kit, Move, Style};
use crate::combat::sheet::Sheet;
use crate::combat::{Fighter, Outcome};
use crate::math::Vec3;
use crate::module::ObjectKind;
use crate::motion::anim::is_kick;
use crate::motion::move_speed;
use crate::probe::{Checks, check};
use crate::rng::SimRng;
use crate::snapshot::SimId;
use crate::snapshot::{EntityState, Kind, Snapshot};
use crate::wire::{Reader, Versions, Writer};

/// Seat 0's level in the fights below, and so its Stamina maximum.
const LEVEL: u8 = 5;
/// How many ticks make a second.
const TICKS_PER_SECOND: usize = 125;
/// The ticks the fight's lighting and settling take.
const SETTLED: usize = 61;
/// The ticks after that a weapon takes to be drawn and ready.
const READY: usize = 150;
/// A tick safely inside that wait: the last one before a key is pressed.
const READY_AT: usize = SETTLED + READY - 5;
/// The `feat.2da` row of Rapid Shot, whose burst a gunner starts with
/// [Feat attack].
const RAPID_SHOT: u16 = 30;

/// A fight of seat 0 (`kind`, `fp` its Force points) against a medium-style
/// foe standing by, under `rules`, with `then` after the settling.
fn fight(rules: &str, (kind, fp): (&str, u16), more: &str, then: &str) -> String {
    format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 {kind} x=0 defence=2 tiers=2 fp={fp} hp=400\n\
         fighter 1 medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         sheet 0 level={LEVEL}\n{more}\nbegin\ntick 1 b0=attack b1=attack\ntick 60\n{then}\n"
    )
}

/// What a fight of seat 0 left of its meters: at the end of the settling,
/// and the lowest each fell to afterwards.
#[derive(Debug, Clone, Copy)]
struct Spent {
    stamina: i32,
    older: i32,
    /// The most Stamina paid in one tick: Stamina refilling meanwhile does
    /// not hide what a move used up.
    largest_fall: i32,
    lowest_older: i32,
    last_stamina: i32,
}

impl Spent {
    /// What seat 0 spent from the tick `from` on.
    fn of(ticks: &[Snapshot], from: usize) -> Result<Spent, String> {
        let fighters: Vec<Fighter> = ticks
            .iter()
            .filter_map(|tick| tick.own(Seat(0)).and_then(|entity| entity.fighter))
            .collect();
        let start = fighters.get(from).ok_or("no ticks")?;
        let after = &fighters[from..];
        let stamina = |f: &Fighter| i32::from(f.saber.duel.points);
        Ok(Spent {
            stamina: stamina(start),
            older: start.fp,
            largest_fall: after
                .windows(2)
                .map(|pair| stamina(&pair[0]) - stamina(&pair[1]))
                .max()
                .unwrap_or_default()
                .max(0),
            lowest_older: after.iter().map(|f| f.fp).min().unwrap_or_default(),
            last_stamina: after.last().map(stamina).unwrap_or_default(),
        })
    }

    /// Stamina used up.
    fn stamina_used(self) -> i32 {
        self.largest_fall
    }

    /// The older bar used up, in hundredths.
    fn older_used(self) -> i32 {
        self.older - self.lowest_older
    }
}

/// Whether the rules' own cost of a special move is the table asked for.
fn special_cost_table() -> Result<String, String> {
    let rows = [(25, 100, 25), (25, 62, 15), (1, 60, 1)];
    let got = rows.map(|(percent, cap, _)| special_cost(percent, cap));
    let want = rows.map(|(.., cost)| cost);
    check(
        got == want,
        format!("special_cost for {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// A tired fighter, or one without the points, starts no special move.
fn tired_starts_no_special() -> Result<String, String> {
    let rows = [(20, 5, false), (21, 21, true), (30, 31, false)];
    let got = rows.map(|(points, cost, _)| may_start_special(points, cost));
    let want = rows.map(|(.., may)| may);
    check(
        got == want,
        format!("may_start_special for {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// Seat 0 holding `kind` with `fp` Force points starts a kata and then
/// stands still, under `rules`.
fn kata(rules: &str, kind: (&str, u16)) -> Result<Spent, String> {
    let then = format!("tick {READY}\ntick 3 b0=attack+alt\ntick 40");
    Spent::of(&play(&fight(rules, kind, "", &then))?, READY_AT)
}

/// Under the Advanced rules a kata uses up its percentage of the fighter's
/// maximum Stamina and no Force points, for a Jedi and for a soldier with a
/// vibroblade alike.
fn kata_uses_stamina() -> Result<String, String> {
    let want = special_cost(i32::from(rules::saber_moves::costs::KATA), cap(LEVEL));
    let mut right = true;
    let mut said = Vec::new();
    for (who, kind) in [
        ("a Jedi", ("medium", 100)),
        ("a soldier", ("vibroblade", 0)),
    ] {
        let spent = kata("advanced", kind)?;
        right &= spent.stamina_used() == want && spent.older_used() <= 0;
        said.push(format!(
            "{who} used up {} Stamina and {} hundredths of the older bar",
            spent.stamina_used(),
            spent.older_used()
        ));
    }
    check(
        right,
        format!(
            "advanced: {}; the rules ask {want} Stamina",
            said.join("; ")
        ),
    )
}

/// Under Jedi Academy's rules the same kata uses up the older bar, a
/// percentage of the pool (a Force pool counted as at most
/// `saber_moves.costs.force_pool_cap` points, `Kit::charged_pool`), and no
/// Stamina.
fn kata_uses_force_under_ja() -> Result<String, String> {
    let mut right = true;
    let mut said = Vec::new();
    for (who, kind) in [
        ("a Jedi", ("medium", 100)),
        ("a soldier", ("vibroblade", 0)),
    ] {
        let mut sheet = Sheet::commoner();
        sheet.max_fp = kind.1;
        let pool = crate::combat::saber::Kit::of(&sheet).charged_pool();
        let want = i32::from(pool) * i32::from(rules::saber_moves::costs::KATA);
        let spent = kata("ja", kind)?;
        right &= spent.older_used() == want && spent.stamina_used() == 0;
        said.push(format!(
            "{who} used up {} hundredths of the older bar (the rules ask {want}) and {} Stamina",
            spent.older_used(),
            spent.stamina_used()
        ));
    }
    check(right, format!("ja: {}", said.join("; ")))
}

/// Seat 0 holding a pistol with `fp` Force points and Rapid Shot presses
/// [Feat attack], after `before`, under `rules`.
fn burst(rules: &str, fp: u16, before: &str) -> Result<Spent, String> {
    let more = format!("sheet 0 feats={RAPID_SHOT}");
    let then = format!("tick {READY}\n{before}\ntick 3 b0=feat\ntick 80\ntick 3 b0=feat\ntick 20");
    Spent::of(
        &play(&fight(rules, ("pistol", fp), &more, &then))?,
        SETTLED + READY,
    )
}

/// Under the Advanced rules a feat special uses up its percentage of the
/// fighter's maximum Stamina and no Force points, for a gunner with and
/// without the Force. Under Jedi Academy's rules a gunner without the Force
/// uses up its stamina, which is its older bar. A Force user has no stamina
/// under those rules, so its special uses up nothing, and never Force points.
fn feat_special_uses_stamina() -> Result<String, String> {
    let want = special_cost(i32::from(rules::feats::specials::COST_PERCENT), cap(LEVEL));
    let mut right = true;
    let mut said = Vec::new();
    for (who, fp) in [("a Force user", 100), ("a gunner without the Force", 0)] {
        let advanced = burst("advanced", fp, "")?;
        let ja = burst("ja", fp, "")?;
        let ja_older_right = if fp > 0 {
            ja.older_used() <= 0
        } else {
            ja.older_used() > 0
        };
        right &= advanced.stamina_used() == want
            && advanced.older_used() <= 0
            && ja_older_right
            && ja.stamina_used() == 0;
        said.push(format!(
            "{who}: advanced {} Stamina and {} older, ja {} Stamina and {} older",
            advanced.stamina_used(),
            advanced.older_used(),
            ja.stamina_used(),
            ja.older_used()
        ));
    }
    check(
        right,
        format!(
            "{}; the rules ask {want} Stamina when advanced",
            said.join("; ")
        ),
    )
}

/// A tired gunner's [Feat attack] starts no special: its Stamina is not
/// used up, and it pays no Force points.
fn tired_gunner_starts_no_special() -> Result<String, String> {
    // A little under the tired mark, which Stamina refilling in the few ticks
    // before the key is read would otherwise cross.
    let tired = rules::duel::meters::TIRED - 5;
    let spent = burst("advanced", 100, &format!("duel 0 points={tired}"))?;
    check(
        // A plain shot may cost a point; a special would cost ten.
        spent.last_stamina + 2 >= tired && spent.older_used() <= 0,
        format!(
            "advanced: a gunner with {tired} Stamina ended with {} and used up {} older bar",
            spent.last_stamina,
            spent.older_used()
        ),
    )
}

/// Every character has Stamina under the Advanced rules, whatever it holds:
/// it starts at its maximum, never over it, and refills from a low bar.
fn every_holder_has_stamina() -> Result<String, String> {
    let mut right = true;
    let mut said = Vec::new();
    for kind in ["medium", "vibroblade", "pistol", "fists"] {
        let held = |points: Option<u8>| -> Result<(i32, i32), String> {
            let set = points.map_or(String::new(), |points| format!("duel 0 points={points}\n"));
            let then = format!("{set}tick 600");
            let spent = Spent::of(&play(&fight("advanced", (kind, 0), "", &then))?, SETTLED)?;
            Ok((spent.stamina, spent.last_stamina))
        };
        let (full, _) = held(None)?;
        let (_, refilled) = held(Some(10))?;
        let most = i32::from(cap(LEVEL));
        right &= full == most && refilled > 10;
        said.push(format!(
            "{kind}: starts at {full}, from 10 it rests to {refilled}"
        ));
    }
    check(
        right,
        format!(
            "advanced: {}; the maximum is {}",
            said.join("; "),
            cap(LEVEL)
        ),
    )
}

/// The moves that start or make up a swing (a kick is not one), in order,
/// each with the milliseconds its torso animation was held for on the tick it
/// began, for one fighter of a played scenario (`who` finds it in a snapshot).
fn swing_holds(
    text: &str,
    who: impl Fn(&Snapshot) -> Option<&EntityState>,
) -> Result<Vec<(Move, i32)>, String> {
    let mut holds = Vec::new();
    let mut last = None;
    for tick in &play(text)? {
        let Some(entity) = who(tick) else { continue };
        let (Some(fighter), Some(motion)) = (entity.fighter, entity.player) else {
            continue;
        };
        let current = fighter.saber.current_move;
        if last != Some(current) && (current.start() || current.attack()) && !current.kick() {
            holds.push((current, motion.torso.timer));
        }
        last = Some(current);
    }
    Ok(holds)
}

/// Seat 0, a medium-style fighter, swings once at a foe standing by.
fn player_swing_holds(rules: &str) -> Result<Vec<(Move, i32)>, String> {
    let then = format!("tick {READY}\ntick 3 b0=attack\ntick 100");
    swing_holds(&fight(rules, ("medium", 100), "", &then), |tick| {
        tick.own(Seat(0))
    })
}

/// A creature with a vibroblade fights seat 0, who holds block for a second
/// and a half and then lets it go.
fn creature_swing_holds(rules: &str) -> Result<Vec<(Move, i32)>, String> {
    let text = format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
         creature vibroblade x=45 yaw=180 defence=2 tiers=2 hp=400\n\
         begin\ntick 1\ntick 60\ntick 150 h0=block c0=0\ntick 650 c0=0\n"
    );
    swing_holds(&text, |tick| {
        tick.entities
            .iter()
            .find(|e| e.kind == Kind::Object(ObjectKind::Creature, 0))
    })
}

/// The first move that both lists hold, with each list's hold of it.
fn first_shared(advanced: &[(Move, i32)], ja: &[(Move, i32)]) -> Option<(Move, i32, i32)> {
    advanced.iter().find_map(|&(swing, held)| {
        ja.iter()
            .find(|&&(other, _)| other == swing)
            .map(|&(_, base)| (swing, held, base))
    })
}

/// The hold of a medium-style player's wind-up under Jedi Academy's rules,
/// measured on c169ad51, before the Advanced rules slowed their swings, in
/// milliseconds.
const JA_WIND_UP_HELD: i32 = 449;

/// Each style swings at its own speed, and a weapon that is not a
/// lightsaber at the medium one.
fn swing_speeds() -> Result<String, String> {
    let rows = [
        (Some(Style::Fast), 0.80),
        (Some(Style::Medium), 0.85),
        (Some(Style::Strong), 0.90),
        (Some(Style::Dual), 0.85),
        (Some(Style::Staff), 0.85),
        (None, 0.85),
    ];
    let got = rows.map(|(style, _)| swing_speed(style));
    let want = rows.map(|(_, speed)| speed);
    check(
        got == want,
        format!("swing_speed for {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// A real fighter's swing holds each of its moves longer under the Advanced
/// rules than under Jedi Academy's, for a player with a lightsaber and for
/// a creature with a melee weapon.
fn swings_last_longer() -> Result<String, String> {
    let mut right = true;
    let mut said = Vec::new();
    for (who, advanced, ja) in [
        (
            "a player",
            player_swing_holds("advanced")?,
            player_swing_holds("ja")?,
        ),
        (
            "a creature",
            creature_swing_holds("advanced")?,
            creature_swing_holds("ja")?,
        ),
    ] {
        match first_shared(&advanced, &ja) {
            Some((swing, held, base)) => {
                right &= held > base;
                said.push(format!(
                    "{who}: {} held {held} ms advanced, {base} ms ja",
                    swing.name()
                ));
            }
            None => {
                right = false;
                said.push(format!(
                    "{who}: no move in common, advanced {advanced:?}, ja {ja:?}"
                ));
            }
        }
    }
    check(right, said.join("; "))
}

/// Under Jedi Academy's rules a player's wind-up holds its move for the
/// milliseconds measured before the Advanced rules changed swings.
fn ja_swing_unchanged() -> Result<String, String> {
    let held = player_swing_holds("ja")?
        .first()
        .map_or(0, |&(_, held)| held);
    check(
        held == JA_WIND_UP_HELD,
        format!("ja: the first move of a swing held {held} ms; c169ad51 held {JA_WIND_UP_HELD} ms"),
    )
}

/// The pace a move plays at through the real `move_speed`, for each cause
/// of it: a bounce at its pace's speed, a swing's start and attack at the
/// style's speed, a tired swing slower again, and a riposte quicker than
/// the swing it replaces.
fn speed_by_cause() -> Result<String, String> {
    use rules::duel::{meters, perfect, speed};
    let tired = meters::TIRED as u8;
    let rows: [(&str, Duel, Move, f32); 8] = [
        (
            "blocked",
            Duel {
                pace: Pace::Blocked,
                ..Duel::FRESH
            },
            Move::B1_BR,
            speed::BOUNCES[0],
        ),
        (
            "parried",
            Duel {
                pace: Pace::Parried,
                ..Duel::FRESH
            },
            Move::B1_BR,
            speed::BOUNCES[1],
        ),
        (
            "staggered",
            Duel {
                pace: Pace::Staggered,
                ..Duel::FRESH
            },
            Move::B1_BR,
            speed::BOUNCES[2],
        ),
        (
            "perfect",
            Duel {
                pace: Pace::Perfect,
                ..Duel::FRESH
            },
            Move::B1_BR,
            speed::BOUNCES[3],
        ),
        ("start", Duel::FRESH, Move::S_TL2BR, speed::STYLES[1]),
        ("attack", Duel::FRESH, Move::A_TL2BR, speed::STYLES[1]),
        (
            "tired",
            Duel {
                points: tired,
                ..Duel::FRESH
            },
            Move::A_TL2BR,
            speed::TIRED * speed::STYLES[1],
        ),
        (
            "riposte",
            Duel {
                riposte_until: 10,
                ..Duel::FRESH
            },
            Move::A_TL2BR,
            speed::STYLES[1] / perfect::RIPOSTE_TIME,
        ),
    ];
    let mut wrong = Vec::new();
    for (cause, duel, next, want) in rows {
        let got = move_speed(
            Some(&duel),
            &Kit::default(),
            Some(Style::Medium),
            next.data().anim,
            next,
            0,
        );
        if (got - want).abs() > 1e-6 {
            wrong.push(format!("{cause}: {got}, the rules ask {want}"));
        }
    }
    check(
        wrong.is_empty(),
        format!(
            "advanced: {} causes play at their speeds; wrong: {wrong:?}",
            rows.len()
        ),
    )
}

/// Flurry's attack speed through the real `move_speed`, under Jedi
/// Academy's rules, at each rank: two blades and a double-bladed one
/// carrying Flurry play a swing's start, the transition after it and the
/// return at `styles::FLURRY_SPEED` of their pace; the swing itself and a
/// bounce play at their own. A single blade in the fast style, a staff
/// carrying another line and one with no Flurry play as they are.
fn flurry_speed_by_rank() -> Result<String, String> {
    use crate::combat::picks::Melee;
    use rules::saber_moves::styles::FLURRY_SPEED;
    let kit = |flurry: u8, line: Melee| Kit {
        flurry,
        picks: [line; 2],
        ..Kit::default()
    };
    let ranks = [1u8, 2, 3];
    let sped = [Move::S_TL2BR, Move::T1_TL_BR, Move::R_TL2BR];
    let mut wrong = Vec::new();
    let mut expect = |what: &str, kit: &Kit, style: Style, next: Move, want: f32| {
        let got = move_speed(None, kit, Some(style), next.data().anim, next, 0);
        if (got - want).abs() > 1e-6 {
            wrong.push(format!(
                "{what} {} {}: {got}, wanted {want}",
                style.name(),
                next.name()
            ));
        }
    };
    for (rank, flurry) in ranks.into_iter().enumerate() {
        let carrying = kit(flurry, Melee::Flurry);
        let want = f32::from(FLURRY_SPEED[rank]) / 1000.0;
        let what = format!("rank {rank}");
        for style in [Style::Dual, Style::Staff] {
            for next in sped {
                expect(&what, &carrying, style, next, want);
            }
            for next in [Move::A_TL2BR, Move::B1_BR] {
                expect(&what, &carrying, style, next, 1.0);
            }
        }
        expect(&what, &carrying, Style::Fast, Move::S_TL2BR, 1.0);
    }
    expect(
        "Power Attack",
        &kit(3, Melee::Power),
        Style::Staff,
        Move::S_TL2BR,
        1.0,
    );
    expect(
        "no Flurry",
        &kit(0, Melee::Flurry),
        Style::Staff,
        Move::S_TL2BR,
        1.0,
    );
    check(
        wrong.is_empty(),
        format!("ja: the moves around Flurry's swings play at {FLURRY_SPEED:?}; wrong: {wrong:?}"),
    )
}

/// A melee target `apart` units away (centre to centre) that does not
/// move, seen by a creature that holds its place.
pub(crate) fn duel_sight(apart: f32) -> Sight {
    Sight {
        foe: SimId(2),
        gap: apart - TIP,
        in_view: true,
        closing: None,
        arms: Arms::Saber { lit: true },
        swinging: false,
        grounded: true,
        moving: false,
        coming: 0.0,
        facing: 1.0,
        busy: false,
        ally: false,
        duel: true,
        ranged: false,
        receding: false,
        blocking: false,
        tired: false,
        reeling: false,
        facing_away: false,
        special: false,
        foe_bounced: false,
        own_points: 100,
        tier: Tier::Ordinary,
        own_lock: false,
        own_ducked: false,
        own_ready: true,
        own_free: true,
        own_kicking: false,
        style: None,
        kata_cost: Some(25),
        lunge_cost: 25,
        knows_push: false,
        push_reach: 0.0,
        aware: true,
        own_swinging: false,
        other_charging: false,
        deflects: false,
        shot_at: 0,
        bolt_incoming: false,
        health: 100.0,
        saber_move: 0,
        bounced: false,
        broken: false,
        parried: false,
        pain_until: 0,
        veteran: false,
        restrained: false,
        older: 0,
        pool: 0,
        side_cost: 10,
        can_jump: true,
        grenade: None,
        own_running: false,
        own_rolling: false,
        own_drawn: true,
        foe_away: 0.0,
        foe_around: 0.0,
        foe_disabled: false,
        foe_hit_at: 0,
    }
}

/// The pacing fields are saved and read back, and a pace saved before them
/// reads as zeros.
fn pacing_is_saved() -> Result<String, String> {
    let held = Pacing {
        receding_since: 4_100,
        receding_last: 4_400,
        last_look: 4_500,
        sidestep_until: 5_200,
        sidestep_side: -1,
        decided_until: 6_300,
        decided_way: 1,
        block_since: 7_000,
        lock_won_at: 7_500,
        locked: true,
        backing_off: true,
        rested: true,
        keys: Keys {
            up: -1,
            alt: true,
            kick: true,
            ..Keys::default()
        },
        kick_tries: 2,
        kick_last: 7_700,
        kick_wait: 7_800,
        charge: Charge::Run,
        charge_until: 8_000,
        charge_foe: 3,
        charge_lunge: true,
        again_at: 9_000,
        forced: Some(Tier::Skilled),
        tier: Tier::Boss,
        chain_limit: 3,
        rest_until: 9_500,
        swung: true,
        special: 2,
        special_since: 9_600,
        last_special: 5,
        special_after: 9_700,
        power_at: 9_800,
        push_then_charge: true,
        off_floor_since: 10_000,
        floor_since: 10_500,
        jump_tries: 1,
        jump_at: 11_000,
        run_up: true,
        hide_at: Some([1.0, 2.0, 3.0]),
        look_at: 11_500,
        swapped: true,
        ..Pacing::default()
    };
    let mut out = Writer::default();
    held.encode_as(&mut out, true);
    let bytes = out.0;
    let again = Pacing::decode(&mut Reader::new("pace", &bytes)).map_err(|e| e.to_string())?;
    let old = bytes.len() - 177;
    let before = crate::since::snapshot::FEAT_ADVANCED_PACING.1 - 1;
    let versions = Versions {
        snapshot: before,
        ..Versions::THIS_BUILD
    };
    let mut read = Reader::new("pace", &bytes[..old]).with_versions(versions);
    let older = Pacing::decode(&mut read).map_err(|e| e.to_string())?;
    check(
        again == held && older == Pacing::default(),
        format!("read back {again:?}; from snapshot version {before} {older:?}"),
    )
}

/// Seat 0 holds block for `ticks` ticks in front of a hostile creature of
/// `kind` (a vibroblade or a lit lightsaber style), under `rules`. The tick
/// the creature first kicked, and seat 0's Stamina at the end.
fn block_held_before(rules: &str, kind: &str, ticks: u32) -> Result<(Option<usize>, i32), String> {
    let (kicked, _, stamina) = block_held_by(rules, kind, ticks)?;
    Ok((kicked, stamina))
}

/// The same, for a `kind` that may carry keys after it (`vibroblade
/// powers=23`): also the tick the creature first started a Force power.
fn block_held_by(
    rules: &str,
    kind: &str,
    ticks: u32,
) -> Result<(Option<usize>, Option<usize>, i32), String> {
    let text = format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
         creature {kind} x=45 yaw=180 defence=2 tiers=2 hp=400\n\
         begin\ntick 1\ntick 60\ntick {ticks} h0=block c0=0\n"
    );
    let ticks = play(&text)?;
    let pushed = first_power(&ticks);
    let kicked = ticks.iter().position(|tick| {
        tick.entities.iter().any(|entity| {
            entity.kind == Kind::Object(ObjectKind::Creature, 0)
                && entity
                    .player
                    .is_some_and(|ps| is_kick(ps.legs.anim) || is_kick(ps.torso.anim))
        })
    });
    let stamina = ticks
        .last()
        .and_then(|tick| tick.own(Seat(0)))
        .and_then(|entity| entity.fighter)
        .map(|f| i32::from(f.saber.duel.points))
        .ok_or("no fighter")?;
    Ok((kicked, pushed, stamina))
}

/// The first tick the first creature started a Force push or pull.
fn first_power(ticks: &[Snapshot]) -> Option<usize> {
    ticks.iter().position(|tick| {
        creature_fighter(tick, 0).is_ok_and(|fighter| fighter.force.push_pull_ready > 0)
    })
}

fn block_held_before_a_creature(rules: &str) -> Result<(Option<usize>, i32), String> {
    block_held_before(rules, "vibroblade", 400)
}

/// A creature with a vibroblade, or with a lit lightsaber that first has to
/// finish the swing it began, kicks a target that has held block for 2
/// seconds, and the kick leaves the target with more than 20 Stamina.
fn kick_breaks_a_long_block() -> Result<String, String> {
    let rows = [("vibroblade", 400, 4), ("medium", 800, 8)];
    let mut bad = Vec::new();
    for (kind, ticks, latest_second) in rows {
        let (kicked, stamina) = block_held_before("advanced", kind, ticks)?;
        let window = SETTLED + TICKS_PER_SECOND * 2..=SETTLED + TICKS_PER_SECOND * latest_second;
        if !(kicked.is_some_and(|tick| window.contains(&tick)) && !exchange::tired(stamina)) {
            bad.push(format!(
                "{kind}: first kick on tick {kicked:?} (asked for {window:?}), {stamina} Stamina"
            ));
        }
    }
    check(bad.is_empty(), format!("kicks that were not made: {bad:?}"))
}

/// Under Jedi Academy's rules the same creature starts no kick.
fn no_kick_under_ja() -> Result<String, String> {
    let (kicked, _) = block_held_before_a_creature("ja")?;
    check(
        kicked.is_none(),
        format!("under JA the creature kicked on tick {kicked:?}"),
    )
}

/// A player's character holds a block at its last hit point as at any
/// other. The Endar Spire keeps the player at 1 HP or more, so a level 1
/// character there often stands at exactly 1 HP. A companion that was
/// knocked out gets up with 1 HP. Seat 0 is a level 1 fighter with a
/// vibroblade and no saber feats. It is set to 1 HP, and in a second bout
/// to 2 HP, and holds block for one second each time.
fn block_held_at_last_hit_point() -> Result<String, String> {
    let held = |hundredths: i32| -> Result<bool, String> {
        let text = format!(
            "scenario probe\nrules advanced\nseed 7\n\
             fighter 0 vibroblade x=0 level=1 tiers=0 defence=0 hp=10\n\
             begin\ntick 1\nstat 0 hp {hundredths}\ntick 60\ntick 120 h0=block\n"
        );
        let ticks = play(&text)?;
        let fighter = ticks
            .last()
            .and_then(|tick| tick.own(Seat(0)))
            .and_then(|entity| entity.fighter)
            .ok_or("no fighter")?;
        Ok(fighter.saber.duel.block_held)
    };
    let mut refused = Vec::new();
    for hundredths in [100, 200] {
        if !held(hundredths)? {
            refused.push(hundredths);
        }
    }
    check(
        refused.is_empty(),
        format!("no block held at these hundredths of a hit point: {refused:?}"),
    )
}

/// The pace and keys of `count` thinks of a Skilled fighter whose sight is
/// `sight(look)` and whose `way_clear` returns `clear_way`.
fn charging_looks(
    sight: impl Fn(u64) -> Sight,
    count: u64,
    clear_way: bool,
) -> Result<Vec<(Pacing, Keys)>, String> {
    let stage_plugins = crate::default_stage_plugins();
    let action_mind = sim_world::combat_stages(&stage_plugins)
        .find_map(|plugin| plugin.action_mind_probes())
        .ok_or("no ActionMindProbes stage plugin registered")?;
    let mut pace = Pacing::default();
    let id = SimId(1);
    Ok((0..count)
        .map(|look| {
            let now = 1000 + look * 100;
            let mut seen = sight(look);
            seen.tier = Tier::Skilled;
            let mut dice = Dice::new(now, id);
            let clear = |_: i8, _: i8| clear_way;
            let (way, reaction) =
                action_mind.pace_decide(&mut pace, &seen, now, &mut dice, &clear, &rules::DEFAULTS);
            let keys = Keys {
                forward: match way {
                    Way::Advance => 127,
                    Way::Retreat => -127,
                    Way::Hold => 0,
                },
                ..Keys::default()
            };
            let keys = action_mind.pace_finish(
                &mut pace,
                keys,
                &seen,
                reaction,
                now,
                &mut dice,
                &clear,
                0.0,
                1.0,
                &rules::DEFAULTS,
            );
            (pace, keys)
        })
        .collect())
}

/// A charge stands still for 600 ms and then runs: seat 0 stands 250 units
/// from a Skilled creature, which first holds its ready pose (the marks on its
/// duel), and then moves.
fn windup_before_the_run() -> Result<String, String> {
    let ticks = charge_fight("medium", "tick 700")?;
    let at = first_windup(&ticks).ok_or("the creature never wound up a charge")?;
    let until = creature_duel(&ticks[at])?.windup_until;
    let started = ticks[at].time_ms;
    let held: Vec<f32> = ticks[at..]
        .iter()
        .filter(|tick| tick.time_ms >= started + 200 && tick.time_ms < until)
        .filter_map(creature_origin)
        .map(|origin| origin[1])
        .collect();
    let (low, high) = held.iter().fold((f32::MAX, f32::MIN), |(low, high), &x| {
        (low.min(x), high.max(x))
    });
    let later = ticks
        .iter()
        .find(|tick| tick.time_ms >= until + 400)
        .and_then(creature_origin)
        .map(|origin| origin[1]);
    check(
        until - started >= 580
            && until - started <= 700
            && !held.is_empty()
            && high - low < 2.0
            && later.is_some_and(|x| x < low - 20.0),
        format!(
            "wound up from {started} ms to {until} ms; y while it held the pose {low:.1} to {high:.1}; y 400 ms after it {later:?}"
        ),
    )
}

/// A tired blocker holding block cannot block the running swing that ends a
/// charge: its blade is struck, it is staggered and the swing bounces off. A
/// blocker with Stamina left is not staggered.
fn tired_cannot_block_a_charge() -> Result<String, String> {
    let outcome = |points: i32| -> Result<(bool, bool), String> {
        let ticks = charge_fight(
            "medium",
            &format!("duel 0 points={points}\ntick 700 h0=block c0=0"),
        )?;
        let moves = |tick: &Snapshot| {
            let move_of = |entity: Option<&crate::EntityState>| {
                entity.and_then(|e| e.fighter).map(|f| f.saber.current_move)
            };
            let creature = tick
                .entities
                .iter()
                .find(|e| e.kind == Kind::Object(ObjectKind::Creature, 0));
            (move_of(tick.own(Seat(0))), move_of(creature))
        };
        let charging = ticks
            .iter()
            .filter(|tick| creature_duel(tick).is_ok_and(|duel| duel.charging));
        let (staggered, bounced) = charging.fold((false, false), |(staggered, bounced), tick| {
            let (blocker, creature) = moves(tick);
            (
                staggered || blocker.is_some_and(Move::reeling),
                bounced || creature.is_some_and(Move::bounce),
            )
        });
        Ok((staggered, bounced))
    };
    let (tired, fresh) = (outcome(15)?, outcome(100)?);
    check(
        tired == (true, true) && !fresh.0,
        format!(
            "with 15 Stamina the blocker was staggered and the swing bounced during the charge: {tired:?}; with 100 Stamina {fresh:?}"
        ),
    )
}

/// The charge's marks clear when the ending attack is over, when its target
/// is taken away during the wind-up, and when its target is replaced.
fn charge_mark_clears() -> Result<String, String> {
    let ticks = charge_fight("medium", "tick 700")?;
    let marked = |tick: &Snapshot| {
        creature_duel(tick).is_ok_and(|duel| duel.charging || duel.windup_until > 0)
    };
    let charged = ticks
        .iter()
        .any(|tick| creature_duel(tick).is_ok_and(|d| d.charging));
    let after_ending = ticks.last().is_some_and(|tick| !marked(tick));
    let wound = first_windup(&ticks).ok_or("the creature never wound up a charge")?;
    let removed = charge_fight(
        "medium",
        &format!(
            "tick {}\nstat 0 dead 1\ntick 30",
            wound.saturating_sub(SETTLED) + 20
        ),
    )?;
    let after_removal = removed.last().is_some_and(|tick| !marked(tick));
    let replaced = charging_looks(
        |look| Sight {
            foe: SimId(if look < 3 { 2 } else { 3 }),
            ..duel_sight(250.0)
        },
        5,
        true,
    )?;
    let (before, now) = (replaced[2].0, replaced[4].0);
    check(
        charged
            && after_ending
            && after_removal
            && before.charge == Charge::Windup
            && now.charge == Charge::None
            && now.again_at > 1400,
        format!(
            "charged {charged}; marks clear after the ending {after_ending}, after its target was killed {after_removal}; replaced target: {:?} then {:?}",
            before.charge, now.charge
        ),
    )
}

/// A charger that dies in its wind-up lets go of its mark: its marks clear
/// and another creature may charge at the same target.
fn dead_charger_does_not_block_others() -> Result<String, String> {
    let creatures = ["medium x=0 y=200", "medium x=100 y=200"];
    let ticks = charge_scene(&creatures, "tick 700")?;
    let first = (0..2u32)
        .filter_map(|n| {
            let at = ticks.iter().position(|tick| {
                creature_fighter(tick, n).is_ok_and(|f| f.saber.duel.windup_until > 0)
            })?;
            Some((at, n))
        })
        .min()
        .ok_or("no creature wound up a charge")?;
    let (at, charger) = first;
    let other = 1 - charger;
    let killed = charge_scene(
        &creatures,
        &format!(
            "tick {}\nstat c{charger} dead 1\ntick 700",
            at.saturating_sub(SETTLED) + 20
        ),
    )?;
    let marked = |tick: &Snapshot, n: u32| {
        creature_fighter(tick, n)
            .is_ok_and(|f| f.saber.duel.charging || f.saber.duel.windup_until > 0)
    };
    let corpse_clear = killed.last().is_some_and(|tick| !marked(tick, charger));
    let other_charged = killed[at + 20..].iter().any(|tick| marked(tick, other));
    check(
        corpse_clear && other_charged,
        format!(
            "creature {charger} wound up first and was killed 160 ms in: its marks clear {corpse_clear}; creature {other} charged afterwards {other_charged}"
        ),
    )
}

/// A charger that is stunned (as pain and confusion do) ends its charge at
/// once, plays no strike and waits before charging again.
fn stunned_charger_ends_its_charge() -> Result<String, String> {
    let ticks = charge_fight("medium", "tick 700")?;
    let run = ticks
        .iter()
        .position(|tick| creature_duel(tick).is_ok_and(|duel| duel.charging))
        .ok_or("the creature never charged")?;
    let stunned = charge_fight(
        "medium",
        &format!(
            "tick {}\nforce c0 stunned=1500\ntick 500",
            run.saturating_sub(SETTLED) + 5
        ),
    )?;
    let after = &stunned[run + 8..];
    let marked = after
        .iter()
        .any(|tick| creature_duel(tick).is_ok_and(|duel| duel.charging || duel.windup_until > 0));
    let struck = after.iter().any(|tick| {
        creature_fighter(tick, 0)
            .is_ok_and(|f| f.saber.current_move.attack() || f.saber.current_move.start())
    });
    let waits = stunned
        .last()
        .and_then(|tick| creature_fighter(tick, 0).ok())
        .is_some_and(|f| f.mind.pace.again_at > stunned[run + 5].time_ms);
    check(
        !marked && !struck && waits,
        format!("after the stun: marks on {marked}, struck {struck}, wait set {waits}"),
    )
}

/// Of two creatures in charge distance of one target, only one winds up or
/// charges at a time.
fn one_charge_at_a_time() -> Result<String, String> {
    let ticks = charge_scene(&["medium x=0 y=200", "medium x=100 y=200"], "tick 900")?;
    let marks = |tick: &Snapshot| {
        (0..2)
            .filter(|&n| {
                tick.entities
                    .iter()
                    .find(|e| e.kind == Kind::Object(ObjectKind::Creature, n))
                    .and_then(|e| e.fighter)
                    .is_some_and(|f| f.saber.duel.charging || f.saber.duel.windup_until > 0)
            })
            .count()
    };
    let counts: Vec<usize> = ticks.iter().map(marks).collect();
    let most = counts.iter().copied().max().unwrap_or_default();
    check(
        most == 1,
        format!("the most creatures winding up or charging at once: {most}"),
    )
}

/// A charge of a creature in the fast style ends with the lunge, which
/// hits the target; the marks are clear once it is over.
fn fast_charge_ends_with_a_lunge() -> Result<String, String> {
    let ticks = charge_fight("fast", "saber c0 style=fast\ntick 700")?;
    let lunged = ticks.iter().any(|tick| {
        tick.entities
            .iter()
            .find(|entity| entity.kind == Kind::Object(ObjectKind::Creature, 0))
            .and_then(|entity| entity.fighter)
            .is_some_and(|fighter| fighter.saber.current_move == Move::A_LUNGE)
    });
    let hp = |tick: &Snapshot| tick.own(Seat(0)).and_then(|e| e.fighter).map(|f| f.hp);
    let hit = ticks.last().and_then(hp) < ticks.first().and_then(hp);
    let clear = ticks
        .last()
        .is_some_and(|tick| creature_duel(tick).is_ok_and(|d| !d.charging && d.windup_until == 0));
    check(
        lunged && hit && clear,
        format!(
            "the fast creature lunged: {lunged}; hit its target: {hit}; marks clear at the end: {clear}"
        ),
    )
}

/// The ticks of seat 0 standing at the origin with a creature at each of
/// `creatures` (a kind and a place, facing seat 0) under the Advanced rules:
/// the settling, then `then`.
fn charge_scene(creatures: &[&str], then: &str) -> Result<Vec<Snapshot>, String> {
    let creatures: String = creatures
        .iter()
        .map(|creature| format!("creature {creature} yaw=270 defence=2 tiers=2 hp=400\n"))
        .collect();
    play(&format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
         {creatures}begin\ntick 1\ntick 60\n{then}\n"
    ))
}

/// The ticks of a creature holding `kind` 200 units from seat 0: the
/// settling, then `then`.
fn charge_fight(kind: &str, then: &str) -> Result<Vec<Snapshot>, String> {
    charge_scene(&[&format!("{kind} x=0 y=200")], then)
}

/// The fighter of creature `n` on a tick.
fn creature_fighter(tick: &Snapshot, n: u32) -> Result<Fighter, String> {
    tick.entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Creature, n))
        .and_then(|entity| entity.fighter)
        .ok_or_else(|| format!("no creature {n}"))
}

/// The first creature's duel on a tick.
fn creature_duel(tick: &Snapshot) -> Result<Duel, String> {
    creature_fighter(tick, 0).map(|fighter| fighter.saber.duel)
}

/// Where the creature stands on a tick.
fn creature_origin(tick: &Snapshot) -> Option<Vec3> {
    tick.entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Creature, 0))
        .and_then(|entity| entity.player)
        .map(|ps| ps.origin)
}

/// The first tick the creature winds up a charge.
fn first_windup(ticks: &[Snapshot]) -> Option<usize> {
    ticks
        .iter()
        .position(|tick| creature_duel(tick).is_ok_and(|duel| duel.windup_until > 0))
}

/// The ticks of a rifle creature at (0, 600) firing at seat 0, a medium-style
/// fighter at the origin, under `rules`, after the settling.
fn gun_scene(rules: &str, ticks: usize) -> Result<Vec<Snapshot>, String> {
    play(&format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=4000\n\
         creature rifle x=0 y=600 yaw=270 hp=400\n\
         begin\ntick 1\ntick 60\ntick {ticks}\n"
    ))
}

/// A creature that shoots stamps the time of its shot under the Advanced rules
/// and not under JA's, and a bolt of its is headed at its target while it
/// flies and no longer after it has hit; the same bolt, if nothing could turn it,
/// is not.
fn creature_shots_are_seen() -> Result<String, String> {
    let stage_plugins = crate::default_stage_plugins();
    let action_mind = sim_world::combat_stages(&stage_plugins)
        .find_map(|plugin| plugin.action_mind_probes())
        .ok_or("no ActionMindProbes stage plugin registered")?;
    let fired_at = |rules: &str| -> Result<u64, String> {
        let ticks = gun_scene(rules, 400)?;
        let last = ticks.last().ok_or("no ticks")?;
        creature_fighter(last, 0).map(|fighter| fighter.shooting.fired_at)
    };
    let (advanced, ja) = (fired_at("advanced")?, fired_at("ja")?);
    let ticks = gun_scene("advanced", 400)?;
    let creature = ticks
        .iter()
        .flat_map(|tick| tick.entities.iter())
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Creature, 0))
        .map(|entity| entity.id)
        .ok_or("no creature")?;
    let headed: Vec<bool> = ticks
        .iter()
        .filter_map(|tick| {
            let at = tick.own(Seat(0)).and_then(|entity| entity.player)?.origin;
            let missiles: Vec<Missile> = tick
                .entities
                .iter()
                .filter_map(|entity| entity.missile)
                .collect();
            Some(action_mind.bolt_headed_at(
                &missiles,
                creature,
                tick.time_ms,
                at,
                &rules::DEFAULTS,
            ))
        })
        .collect();
    let first = headed.iter().position(|&headed| headed);
    let undeflectable = ticks.iter().any(|tick| {
        let at = tick
            .own(Seat(0))
            .and_then(|entity| entity.player)
            .map(|ps| ps.origin);
        let missiles: Vec<Missile> = tick
            .entities
            .iter()
            .filter_map(|entity| entity.missile)
            .map(|missile| Missile {
                blockable: false,
                ..missile
            })
            .collect();
        at.is_some_and(|at| {
            action_mind.bolt_headed_at(&missiles, creature, tick.time_ms, at, &rules::DEFAULTS)
        })
    });
    let after = first.is_some_and(|first| headed[first..].iter().any(|&headed| !headed));
    check(
        advanced > 0 && ja == 0 && first.is_some() && after && !undeflectable,
        format!(
            "fired_at: Advanced {advanced}, JA {ja}; a bolt headed at seat 0 from tick {first:?}, and later none: {after}; headed if undeflectable: {undeflectable}"
        ),
    )
}

/// The tiers, in order.
const TIERS: [Tier; 3] = [Tier::Ordinary, Tier::Skilled, Tier::Boss];

/// What `chain_limit` asks of each tier, and the longest chain of swings a
/// creature of each tier makes against a tired target.
fn chain_limits() -> Result<String, String> {
    let stage_plugins = crate::default_stage_plugins();
    let action_mind = sim_world::combat_stages(&stage_plugins)
        .find_map(|plugin| plugin.action_mind_probes())
        .ok_or("no ActionMindProbes stage plugin registered")?;
    let pressed = TIERS.map(|tier| action_mind.chain_limit(tier, true, &rules::DEFAULTS));
    let plain = TIERS.map(|tier| action_mind.chain_limit(tier, false, &rules::DEFAULTS));
    let longest = TIERS.map(longest_chain);
    let longest: Vec<u8> = longest.into_iter().collect::<Result<_, _>>()?;
    check(
        pressed == [2, 3, 5] && plain == [2, 2, 3] && longest[..] == pressed[..],
        format!(
            "limits against a tired target {pressed:?}, otherwise {plain:?}; longest chains a staff fighter of each tier made against a tired target {longest:?}"
        ),
    )
}

/// The longest chain of swings that a creature of `tier` with a staff makes
/// against a tired target. A chain ends where a swing ends at the bottom, so
/// a chain seldom runs long by itself: the scenario puts the creature
/// 2 swings short of its tier's limit, in a swing that ends at its side,
/// 12 times in 40 seconds, and the chain it then makes runs to the limit and
/// no further.
fn longest_chain(tier: Tier) -> Result<u8, String> {
    let stage_plugins = crate::default_stage_plugins();
    let action_mind = sim_world::combat_stages(&stage_plugins)
        .find_map(|plugin| plugin.action_mind_probes())
        .ok_or("no ActionMindProbes stage plugin registered")?;
    let name = format!("{tier:?}").to_lowercase();
    let start = action_mind.chain_limit(tier, true, &rules::DEFAULTS) - 2;
    let tired = "duel 0 points=5\ntick 100\n".repeat(3);
    let attempt = format!("duel 0 points=5\nsaber c0 move=A_L2R chain={start}\ntick 100\n{tired}");
    let ticks = play(&format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=40000\n\
         creature medium x=45 yaw=180 defence=2 tiers=2 hp=400\n\
         begin\ntick 1 b0=attack\ntick 60\nsaber c0 style=staff\nduel c0 tier={name}\n{}",
        attempt.repeat(12)
    ))?;
    Ok(ticks
        .iter()
        .filter_map(|tick| creature_fighter(tick, 0).ok())
        .map(|fighter| fighter.saber.chain)
        .max()
        .unwrap_or(0))
}

/// The guard delay of each tier over 200 draws.
fn guard_delay_by_tier() -> Result<String, String> {
    let mut rng = SimRng::new(7, 1);
    let draws: Vec<Vec<u64>> = TIERS
        .map(|tier| (0..200).map(|_| guard_delay_ms(tier, &mut rng)).collect())
        .into();
    let within =
        |at: usize, low: u64, high: u64| draws[at].iter().all(|ms| (low..=high).contains(ms));
    let both = [100, 200].iter().all(|ms| draws[2].contains(ms));
    check(
        within(0, 200, 600)
            && within(1, 200, 400)
            && draws[2].iter().all(|&ms| ms == 200 || ms == 100)
            && both,
        format!(
            "least and most by tier: {:?}; a boss drew both 100 and 200: {both}",
            draws
                .iter()
                .map(|d| (d.iter().min(), d.iter().max()))
                .collect::<Vec<_>>()
        ),
    )
}

/// The lockout after a hit by tier, and a swing that reaches a creature 300 ms
/// after it was hit.
fn hit_lock_by_tier() -> Result<String, String> {
    let locks = TIERS.map(hit_lock_ms);
    let down = TIERS.map(|tier| guard_is_down(tier, Some(300), Some((500, 200))));
    check(
        locks == [400, 200, 100] && down == [true, false, false],
        format!("lockouts {locks:?}; guard down 300 ms after a hit: {down:?}"),
    )
}

/// How many of 20 swings that reach a creature's guard 350 ms after they
/// began find it down, for a creature of `tier` (one guard delay each).
fn swings_getting_past(tier: Tier) -> usize {
    let mut rng = SimRng::new(11, 1);
    (0..20)
        .filter(|_| guard_is_down(tier, None, Some((350, guard_delay_ms(tier, &mut rng)))))
        .count()
}

/// A swing that reaches the guard 350 ms after it began gets past an Ordinary
/// creature's guard more often than past a Skilled one's, and never past a
/// boss's.
fn second_swing_beats_ordinary() -> Result<String, String> {
    let past = TIERS.map(swings_getting_past);
    check(
        past[0] > past[1] && past[1] > past[2] && past[2] == 0,
        format!("of 20 swings, past an Ordinary, a Skilled and a Boss guard: {past:?}"),
    )
}

/// The ticks a creature takes to draw its saber.
const DRAW_TICKS: u32 = 200;

/// The moves a creature of `tier` and `style` plays in `seconds` against a
/// target with plenty of health, with the lines `then` run after it has drawn
/// its saber.
fn creature_moves(
    tier: Tier,
    style: &str,
    seconds: usize,
    then: &str,
) -> Result<Vec<Move>, String> {
    let name = format!("{tier:?}").to_lowercase();
    let ticks = play(&format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=40000\n\
         creature {style} x=45 yaw=180 defence=2 tiers=2 hp=400\n\
         sheet c0 level=12\n\
         begin\ntick 1 b0=attack\ntick 60\nsaber c0 style={style}\n\
         duel c0 tier={name}\ntick {DRAW_TICKS}\n{then}tick {}\n",
        seconds * 125
    ))?;
    let mut moves: Vec<Move> = ticks
        .iter()
        .filter_map(|tick| creature_fighter(tick, 0).ok())
        .map(|fighter| fighter.saber.current_move)
        .collect();
    moves.dedup();
    Ok(moves)
}

/// A special move a boss of a saber style is made to try, by the keys the
/// mind presses for it, and what plays: a style, the move's name in a
/// scenario, and the move that must play.
const STYLE_SPECIALS: [(&str, &str, Move); 13] = [
    ("fast", "lunge", Move::A_LUNGE),
    ("fast", "kata", Move::A1_SPECIAL),
    ("medium", "kata", Move::A2_SPECIAL),
    ("medium", "flip_slash", Move::A_FLIP_SLASH),
    ("medium", "leap", Move::A_FLIP_SLASH),
    ("strong", "kata", Move::A3_SPECIAL),
    ("strong", "leap", Move::A_JUMP_T__B_),
    ("dual", "kata", Move::DUAL_SPIN_PROTECT),
    ("dual", "jump_attack", Move::JUMPATTACK_DUAL),
    ("dual", "spin", Move::SPINATTACK_DUAL),
    ("staff", "jump_attack", Move::JUMPATTACK_STAFF_RIGHT),
    ("staff", "spin", Move::SPINATTACK),
    ("staff", "kata", Move::STAFF_SOULCAL),
];

/// A creature that is mid-swing gives up the keys of a special move at once,
/// so the scenario asks for it again every `NUDGE_TICKS` ticks, `NUDGES`
/// times, and the creature starts it in a pause between its chains.
const NUDGE_TICKS: u32 = 20;
const NUDGES: usize = 40;

/// A boss of each saber style that presses the keys of each special move of
/// its style plays that move; an Ordinary creature plays none, and a boss
/// left to itself starts a special move.
fn boss_starts_specials_in_the_world() -> Result<String, String> {
    let mut missing = Vec::new();
    for (style, special, wanted) in STYLE_SPECIALS {
        let nudges = format!("duel c0 points=70 rest=1500 special={special}\ntick {NUDGE_TICKS}\n")
            .repeat(NUDGES);
        let played = creature_moves(Tier::Boss, style, 1, &nudges)?;
        if !played.contains(&wanted) {
            missing.push(format!("{style} {special}: {wanted:?}"));
        }
    }
    let alone = creature_moves(Tier::Boss, "fast", 60, "")?;
    let ordinary = creature_moves(Tier::Ordinary, "fast", 60, "")?;
    let started = |moves: &[Move]| moves.iter().filter(|mv| mv.special()).count();
    check(
        missing.is_empty() && started(&alone) > 0 && started(&ordinary) == 0,
        format!(
            "moves that did not play when their keys were pressed: {missing:?}; a boss left alone started {} special moves, an Ordinary creature {}",
            started(&alone),
            started(&ordinary)
        ),
    )
}

/// The blows `fighter`'s events recorded as `outcome`, over `ticks`, counted
/// once each and kept by `keep` (a blow's attacker).
fn counted_events(
    ticks: &[Snapshot],
    fighter_of: impl Fn(&Snapshot) -> Option<Fighter>,
    outcome: Outcome,
    keep: impl Fn(Option<SimId>) -> bool,
) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    for fighter in ticks.iter().filter_map(fighter_of) {
        for event in fighter.events.iter().flatten() {
            if event.result == outcome && keep(event.by) {
                seen.insert(event.sequence);
            }
        }
    }
    seen.len()
}

/// Seat 0 swings at a creature of `tier` that the world hits (`duel c0
/// hit=1`) `before` ticks after the swing's key (`keys` is what seat 0
/// presses, `kind` its style). The creature does not attack.
fn swing_at_hit_ticks(
    tier: Tier,
    (kind, keys): (&str, &str),
    before: usize,
) -> Result<Vec<Snapshot>, String> {
    let name = format!("{tier:?}").to_lowercase();
    play(&format!(
        "scenario probe\nrules advanced\nseed 7\n\
         fighter 0 {kind} x=0 defence=2 tiers=2 fp=100 hp=40000\n\
         creature medium x=45 yaw=180 defence=2 tiers=2 hp=40000\n\
         begin\ntick 1 b0=attack\ntick 60\nduel c0 tier={name} rest=100000\ntick 250\n\
         {keys}tick {before}\nduel c0 hit=1\ntick 125\n"
    ))
}

/// The ticks of the creature's first event of `outcome`.
fn first_event_tick(ticks: &[Snapshot], outcome: Outcome) -> Option<u64> {
    ticks
        .iter()
        .filter_map(|tick| creature_fighter(tick, 0).ok())
        .flat_map(|f| f.events.into_iter().flatten())
        .filter(|event| event.result == outcome)
        .map(|event| event.tick)
        .min()
}

/// How many blows a swing of seat 0 landed on the creature and how many the
/// creature turned (see `swing_at_hit_ticks`). A hit that happened before the
/// swing is counted as one of the blows landed.
fn swing_at_hit_creature(
    tier: Tier,
    swing: (&str, &str),
    before: usize,
) -> Result<(usize, usize), String> {
    let ticks = swing_at_hit_ticks(tier, swing, before)?;
    let of_creature = |tick: &Snapshot| creature_fighter(tick, 0).ok();
    Ok((
        counted_events(&ticks, of_creature, Outcome::Hit, |_| true),
        counted_events(&ticks, of_creature, Outcome::Parried, |_| true),
    ))
}

/// A swing that reaches a creature just after it was hit meets its guard
/// only once its lockout is over: 100 ms after the hit for a Boss, 400 ms for
/// an Ordinary creature.
fn hit_lock_in_the_world() -> Result<String, String> {
    let swing = ("medium", "tick 1 b0=attack\n");
    let [ordinary, boss] =
        [Tier::Ordinary, Tier::Boss].map(|tier| swing_at_hit_ticks(tier, swing, HIT_AT_TICKS));
    let (ordinary, boss) = (ordinary?, boss?);
    let tick_ms = 8;
    let hit = first_event_tick(&ordinary, Outcome::Hit);
    let turned = |ticks: &[Snapshot]| first_event_tick(ticks, Outcome::Parried);
    let (ordinary_turned, boss_turned) = (turned(&ordinary), turned(&boss));
    let after = |turned: Option<u64>| Some((turned? - hit?) * tick_ms);
    let (ordinary_after, boss_after) = (after(ordinary_turned), after(boss_turned));
    check(
        ordinary_after.is_some_and(|ms| ms >= 400) && boss_after.is_some_and(|ms| ms < 400),
        format!(
            "ms from the world's hit to the first blow the creature turned: Ordinary {ordinary_after:?} (asked for 400 or more), Boss {boss_after:?} (asked for under 400)"
        ),
    )
}

/// Ticks after the swing's key is pressed that the world hits the creature
/// in `hit_lock_in_the_world`: a little before the swing reaches it.
const HIT_AT_TICKS: usize = 52;

/// A swing that hurt a creature while its guard was down is a hit: it is not
/// turned later when the guard is up. A spin of the staff reaches the
/// creature several times.
fn hurt_swing_is_not_turned_after() -> Result<String, String> {
    let spin = ("staff", "tick 12 u0=-1\ntick 1 u0=-1 f0=127 b0=attack\n");
    let (hits, turned) = swing_at_hit_creature(Tier::Skilled, spin, 40)?;
    check(
        hits >= 2 && turned == 0,
        format!(
            "a spin hit a Skilled creature {hits} times counting the one before it, and was turned {turned} times"
        ),
    )
}

/// A player's block holds as before: a creature's swing at seat 0, who holds
/// block while the world hits it every 80 ms, is turned and never hits, for
/// any tier of its own; without block it hits.
fn player_block_is_unchanged() -> Result<String, String> {
    let rows: Vec<(&str, usize, usize)> =
        [("Ordinary", "h0=block"), ("Boss", "h0=block"), ("Boss", "")]
            .iter()
            .map(|&(tier, hold)| {
                let blows = format!("duel 0 tier={tier} hit=1\ntick 10 {hold}\n").repeat(75);
                let ticks = play(&format!(
                    "scenario probe\nrules advanced\nseed 7\n\
                 fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=40000\n\
                 creature medium x=45 yaw=180 defence=2 tiers=2 hp=40000\n\
                 begin\ntick 1 b0=attack\ntick 60\nduel c0 tier=boss\ntick 250\n{blows}"
                ))?;
                let of_player =
                    |tick: &Snapshot| tick.own(Seat(0)).and_then(|entity| entity.fighter);
                let by_creature = |by: Option<SimId>| by.is_some();
                Ok((
                    tier,
                    counted_events(&ticks, of_player, Outcome::Hit, by_creature),
                    counted_events(&ticks, of_player, Outcome::Parried, by_creature),
                ))
            })
            .collect::<Result<_, String>>()?;
    check(
        rows[0].1 == 0 && rows[0].2 > 0 && rows[1].1 == 0 && rows[1].2 > 0 && rows[2].1 > 0,
        format!(
            "(own tier, blows by the creature that hit, that were turned): with block held {:?}, {:?}; without block {:?}",
            rows[0], rows[1], rows[2]
        ),
    )
}

const PUSH: u16 = crate::combat::spells::FORCE_POWER_FORCE_PUSH;

/// A creature of `kind` (keys may follow its kind) `x` units from seat 0,
/// whose script chooses the talent `row` against seat 0 from the end of the
/// settling on, for `ticks` ticks under `rules`. Its ticks.
fn scripted(
    rules: &str,
    (kind, x): (&str, u32),
    row: u16,
    ticks: u32,
) -> Result<Vec<Snapshot>, String> {
    play(&format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
         creature {kind} x={x} yaw=180 defence=2 tiers=2 hp=400\n\
         begin\ntick 1\ntick 60\nduel c0 tier=skilled\ntalent c0 {row}\ntick {ticks}\n"
    ))
}

/// A grenade its script chooses is queued on the same tick under the Advanced
/// rules as under Jedi Academy's, with the target in reach and the creature
/// mid-swing, where a Force power would wait.
fn items_are_not_delayed() -> Result<String, String> {
    let queued = |rules: &str| -> Result<Option<usize>, String> {
        let row = crate::combat::spells::ITEM_ABILITY_GRENADE_FRAGMENTATION;
        let ticks = play(&format!(
            "scenario probe\nrules {rules}\nseed 7\n\
             fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
             creature medium x=45 yaw=180 defence=2 tiers=2 hp=400\n\
             sheet c0 grenades=3\n\
             begin\ntick 1\ntick 60\nduel c0 tier=skilled\ntalent c0 {row}\ntick 500\n"
        ))?;
        Ok(ticks.iter().position(|tick| {
            creature_fighter(tick, 0).is_ok_and(|f| f.pack.queued.is_some() || f.pack.used[0] > 0)
        }))
    };
    let (advanced, ja) = (queued("advanced")?, queued("ja")?);
    check(
        advanced.is_some() && advanced == ja,
        format!(
            "grenade queued on tick {advanced:?} under the Advanced rules, {ja:?} under Jedi Academy's"
        ),
    )
}

/// A Skilled creature that knows Force Push pushes a target that has held
/// block for 2.5 seconds, and kicks no more; one that does not know it kicks.
fn push_breaks_a_block() -> Result<String, String> {
    let (kicked, pushed, _) = block_held_by("advanced", &format!("vibroblade powers={PUSH}"), 400)?;
    let (plain_kick, plain_push, _) = block_held_by("advanced", "vibroblade", 400)?;
    let window = SETTLED + TICKS_PER_SECOND * 2..=SETTLED + TICKS_PER_SECOND * 4;
    check(
        pushed.is_some_and(|tick| window.contains(&tick))
            && kicked.is_none()
            && plain_push.is_none()
            && plain_kick.is_some_and(|tick| window.contains(&tick)),
        format!(
            "with Force Push: pushed on tick {pushed:?}, kicked on {kicked:?} (asked for a push in {window:?} and no kick); without it: pushed {plain_push:?}, kicked {plain_kick:?}"
        ),
    )
}

/// A Boss that knows Force Push and may charge starts a push and then the
/// wind-up of its charge within a second; a Skilled creature charges with no
/// push.
fn boss_push_then_charge() -> Result<String, String> {
    let seen = |tier: &str| -> Result<(Option<u64>, Option<u64>), String> {
        let ticks = charge_fight(
            &format!("medium powers={PUSH}"),
            &format!("duel c0 tier={tier}\ntick 400\n"),
        )?;
        let at = |tick: Option<usize>| tick.map(|at| ticks[at].time_ms);
        Ok((at(first_power(&ticks)), at(first_windup(&ticks))))
    };
    let (boss_push, boss_windup) = seen("boss")?;
    let (skilled_push, skilled_windup) = seen("skilled")?;
    check(
        boss_push
            .zip(boss_windup)
            .is_some_and(|(push, windup)| (push..=push + 1000).contains(&windup))
            && skilled_push.is_none()
            && skilled_windup.is_some(),
        format!(
            "a Boss pushed at {boss_push:?} ms and wound up at {boss_windup:?} ms; a Skilled creature pushed at {skilled_push:?} ms and wound up at {skilled_windup:?} ms"
        ),
    )
}

/// The ticks, in ms, on which a creature's push or pull started.
fn power_starts(ticks: &[Snapshot]) -> Vec<u64> {
    let ready: Vec<u64> = ticks
        .iter()
        .filter_map(|tick| creature_fighter(tick, 0).ok())
        .map(|fighter| fighter.force.push_pull_ready)
        .collect();
    let mut starts = Vec::new();
    for (tick, pair) in ticks.windows(2).zip(ready.windows(2)) {
        if pair[1] != pair[0] {
            starts.push(tick[1].time_ms);
        }
    }
    starts
}

/// A Force power its script chooses starts in the round it is chosen under Jedi
/// Academy's rules, even with the target in reach. Under the Advanced rules it
/// waits for the target to be out of reach, and then the next waits at least 6
/// seconds.
fn ja_powers_unchanged() -> Result<String, String> {
    let ja = power_starts(&scripted("ja", ("medium powers=23", 45), PUSH, 500)?);
    let near = power_starts(&scripted("advanced", ("medium powers=23", 45), PUSH, 500)?);
    let far = power_starts(&scripted(
        "advanced",
        ("medium powers=23", 200),
        PUSH,
        2500,
    )?);
    let spaced = far.windows(2).all(|pair| pair[1] - pair[0] >= 6000);
    check(
        !ja.is_empty() && near.is_empty() && !far.is_empty() && spaced,
        format!(
            "starts within a second under Jedi Academy's rules {ja:?}; in reach under the Advanced rules {near:?}; out of reach {far:?}"
        ),
    )
}

pub fn probes() -> Checks {
    let mut all = vec![
        ("chain_limits", chain_limits()),
        ("guard_delay_by_tier", guard_delay_by_tier()),
        ("hit_lock_by_tier", hit_lock_by_tier()),
        ("second_swing_beats_ordinary", second_swing_beats_ordinary()),
        (
            "boss_starts_specials_in_the_world",
            boss_starts_specials_in_the_world(),
        ),
        ("items_are_not_delayed", items_are_not_delayed()),
        ("push_breaks_a_block", push_breaks_a_block()),
        ("boss_push_then_charge", boss_push_then_charge()),
        ("ja_powers_unchanged", ja_powers_unchanged()),
        ("hit_lock_in_the_world", hit_lock_in_the_world()),
        (
            "hurt_swing_is_not_turned_after",
            hurt_swing_is_not_turned_after(),
        ),
        ("player_block_is_unchanged", player_block_is_unchanged()),
        ("creature_shots_are_seen", creature_shots_are_seen()),
        ("windup_before_the_run", windup_before_the_run()),
        ("tired_cannot_block_a_charge", tired_cannot_block_a_charge()),
        ("charge_mark_clears", charge_mark_clears()),
        (
            "fast_charge_ends_with_a_lunge",
            fast_charge_ends_with_a_lunge(),
        ),
        ("one_charge_at_a_time", one_charge_at_a_time()),
        (
            "dead_charger_does_not_block_others",
            dead_charger_does_not_block_others(),
        ),
        (
            "stunned_charger_ends_its_charge",
            stunned_charger_ends_its_charge(),
        ),
        ("kick_breaks_a_long_block", kick_breaks_a_long_block()),
        ("no_kick_under_ja", no_kick_under_ja()),
        (
            "block_held_at_last_hit_point",
            block_held_at_last_hit_point(),
        ),
        ("pacing_is_saved", pacing_is_saved()),
        ("special_cost_table", special_cost_table()),
        ("tired_starts_no_special", tired_starts_no_special()),
        ("kata_uses_stamina", kata_uses_stamina()),
        ("kata_uses_force_under_ja", kata_uses_force_under_ja()),
        ("feat_special_uses_stamina", feat_special_uses_stamina()),
        (
            "tired_gunner_starts_no_special",
            tired_gunner_starts_no_special(),
        ),
        ("every_holder_has_stamina", every_holder_has_stamina()),
        ("swing_speeds", swing_speeds()),
        ("swings_last_longer", swings_last_longer()),
        ("ja_swing_unchanged", ja_swing_unchanged()),
        ("speed_by_cause", speed_by_cause()),
        ("flurry_speed_by_rank", flurry_speed_by_rank()),
    ];
    all.extend(stamina::probes());
    all.extend(reach::probes());
    all.extend(unguarded::probes());
    all.extend(late::probes());
    all.extend(missed::probes());
    all
}
