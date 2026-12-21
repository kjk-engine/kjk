//! The probes of a pistol in each hand (`kjk sim probes --only "dual
//! pistols"`), KOTOR's two pistols (as reone has them), on the proving
//! ground, no install:
//! - the hands take turns: right, left, right, half a refire apart, each
//!   bolt from its own hand's muzzle (`hand_muzzle`);
//! - each hand rolls with its own two-weapon penalty
//!   (`passive::hand_attack`);
//! - each rank of Two-Weapon Fighting and of TSL's Superior Two-Weapon
//!   Fighting leaves the two pistols the penalties the feats' descriptions
//!   give for a balanced off-hand weapon, before the two pistols' aim;
//! - the hand keys take neither gun down (both are out);
//! - a trigger let go banks no shot;
//! - a pair broken mid-fight fires its one gun from the right, at its
//!   refire;
//! - a blade out in the left hand, then taken from it, gives the fight back
//!   to the right hand's gun, at its refire;
//! - the same every run;
//! - the gun feats on [Feat attack]: Rapid Shot alternates (right, left,
//!   right, left; Multi Shot a shot more), and Power Blast and a steadied
//!   Sniper Shot fire both guns at once for one cost; without those feats
//!   [Feat attack] only fires plain shots;
//! - a Power Blast let go before its first charge step counts no charge
//!   time for its damage, only each gun's refire;
//! - a hostile creature with a pistol in each hand fires both, oftener
//!   than with one (`ai.gunners.pair_spacing`);
//! - a pair put away and drawn again fires nothing before the raise ends,
//!   starts again from the right gun, and never finishes a Rapid Shot that
//!   the holster cut short;
//! - a pair's trigger state, mid-burst, comes back whole from a snapshot.

use super::{Fighting, Id, PlayerSheet, SimWorld};
use crate::combat::sheet::feats;
use crate::combat::specials::ShootingWire as _;
use crate::combat::{Fighter, Sheet, passive};
use crate::input::{Command, Seat, TickInput, buttons, holds};
use crate::math;
use crate::probe::{Checks, check};
use crate::snapshot::Snapshot;
use crate::{StepReason, WorldConfig};

const MSEC: u32 = 8;

/// A bolt as it left: when (sim ms), its side of the shooter (+ right),
/// its weapon's to hit and the attack's time its damage counts (ms).
#[derive(Debug, Clone, Copy)]
struct Fired {
    ms: u64,
    side: f32,
    attack: i8,
    cadence: u32,
    /// Its weapon's damage bonus, and whether a Power Blast fired it.
    damage: i8,
    power: bool,
    /// Whether the torso's animation or its flip bit changed from the
    /// snapshot before, which is how a view sees a shot start (its sound
    /// and its muzzle flash, `game::shots`).
    shown: bool,
}

impl Fired {
    fn left(&self) -> bool {
        self.side < 0.0
    }
}

/// The dev soldier with its blaster pistol in each hand.
fn pair() -> Sheet {
    let mut sheet = Sheet::dev_soldier();
    sheet.weapons[1] = sheet.weapons[0];
    sheet
}

/// `pair()` knowing the feat rows `known`.
fn trained(known: &[u16]) -> Sheet {
    let mut sheet = pair();
    sheet.feats = known.iter().fold(sheet.feats, |rows, row| rows.with(*row));
    sheet
}

struct Range {
    world: SimWorld,
    tick: u64,
    fired: Vec<Fired>,
    last: Option<Snapshot>,
}

impl Range {
    fn new(sheet: Sheet) -> Result<Range, String> {
        let level = crate::determinism::proving_ground();
        let config = WorldConfig {
            sheet,
            ..WorldConfig::one_seat()
        };
        let world = SimWorld::new(config, level).map_err(|error| error.to_string())?;
        Ok(Range {
            world,
            tick: 0,
            fired: Vec::new(),
            last: None,
        })
    }

    /// `ms` of steps with `command`, the bolts the player fires kept.
    fn run(&mut self, ms: u32, command: Command) {
        for _ in 0..ms / MSEC {
            self.tick += 1;
            let mut input = TickInput::default();
            input.insert(Seat(0), command);
            let snapshot = crate::step(
                &mut self.world,
                self.tick,
                &input,
                MSEC,
                StepReason::Authority,
            );
            let Some(me) = snapshot.own(Seat(0)) else {
                continue;
            };
            let Some(ps) = me.player else { continue };
            let (_, right, _) = math::angle_vectors(ps.view);
            let eye = crate::combat::mind::eye(&ps);
            let torso = |part: crate::motion::Part| (part.anim, part.flip);
            let shown = self
                .last
                .as_ref()
                .and_then(|last| last.own(Seat(0)))
                .and_then(|was| was.player)
                .is_none_or(|was| torso(was.torso) != torso(ps.torso));
            for missile in snapshot.entities.iter().filter_map(|e| e.missile) {
                if missile.owner == me.id && missile.from_ms == snapshot.time_ms {
                    self.fired.push(Fired {
                        ms: snapshot.time_ms,
                        side: math::dot(math::sub(missile.base, eye), right),
                        attack: missile.weapon.attack_bonus,
                        cadence: missile.cadence_ms,
                        damage: missile.weapon.damage_bonus,
                        power: missile.power,
                        shown,
                    });
                }
            }
            self.last = Some(snapshot);
        }
    }

    /// The player's second bar now (hundredths).
    fn pool(&self) -> i32 {
        self.last
            .as_ref()
            .and_then(|snapshot| snapshot.own(Seat(0)))
            .and_then(|me| me.fighter)
            .map_or(i32::MIN, |fighter| fighter.fp)
    }

    /// The sides of the bolts fired since the `from`th, left true.
    fn sides(&self, from: usize) -> Vec<bool> {
        self.fired[from..].iter().map(Fired::left).collect()
    }

    fn fighter(&mut self, change: impl Fn(&mut Fighter, &mut Sheet)) {
        let mut query = self
            .world
            .world
            .query::<(&Id, &mut Fighting, &mut PlayerSheet)>();
        for (_, mut fighting, mut sheet) in query.iter_mut(&mut self.world.world) {
            change(&mut fighting.0, &mut sheet.0);
        }
    }
}

fn firing() -> Command {
    Command {
        angles: crate::moves::view_angles(2.0, 0.0),
        buttons: buttons::ATTACK,
        ..Command::default()
    }
}

/// [Feat attack] held.
fn feat() -> Command {
    Command {
        buttons: 0,
        holds: holds::FEAT,
        ..firing()
    }
}

fn idle() -> Command {
    Command {
        buttons: 0,
        ..firing()
    }
}

fn refire() -> u64 {
    u64::from(rules::weapons::pistol::REFIRE_MS)
}

/// The gaps between consecutive bolts (ms).
fn gaps(fired: &[Fired]) -> Vec<u64> {
    fired.windows(2).map(|w| w[1].ms - w[0].ms).collect()
}

pub fn probes() -> Checks {
    type Case = fn() -> Result<String, String>;
    let cases: [(&'static str, Case); 21] = [
        ("pair_hands_alternate", alternate),
        ("pair_hands_to_hit", to_hit),
        ("pair_two_weapon_ranks", ranks),
        ("pair_keys_do_nothing", keys),
        ("pair_release_banks_nothing", release),
        ("pair_broken_fires_right", broken),
        ("left_blade_taken_fires_right", left_blade_taken),
        ("pair_same_every_run", same),
        ("pair_rapid_shot_order", rapid),
        ("pair_power_blast_both", power),
        ("pair_power_blast_marked", power_marked),
        ("pair_power_blast_tap", tap),
        ("pair_sniper_both", sniper),
        ("pair_sniper_early_and_double_press", pair_sniper_feel),
        ("pair_no_feats_fire_plain", untrained),
        ("pair_creature_fires_both", creature),
        ("pair_holster_draw_plain", holster_draw),
        ("pair_holster_draw_burst", holster_burst),
        ("pair_state_round_trip", round_trip),
        ("repeater_rapid_and_sniper_shot_scaling", repeater_specials),
        (
            "pair_offhand_keeps_attack_torso",
            offhand_keeps_attack_torso,
        ),
    ];
    cases.into_iter().map(|(name, run)| (name, run())).collect()
}

/// Held 3 s: right, left, right…, half a refire apart (a tick either way).
fn alternate() -> Result<String, String> {
    let mut range = Range::new(pair())?;
    range.run(3000, firing());
    let fired = &range.fired;
    let turns = fired
        .iter()
        .enumerate()
        .all(|(at, shot)| shot.left() == (at % 2 == 1));
    let half = refire() / 2;
    let even = gaps(fired)
        .iter()
        .all(|gap| gap.abs_diff(half) <= u64::from(MSEC));
    let sides: Vec<bool> = fired.iter().map(Fired::left).collect();
    check(
        fired.len() >= 6 && turns && even,
        format!(
            "{} bolts, left: {sides:?}, gaps {:?}",
            fired.len(),
            gaps(fired)
        ),
    )
}

/// Each hand's bolts carry its own two-weapon penalty: the main hand's
/// to hit is the off hand's plus the difference `hand_attack` gives.
fn to_hit() -> Result<String, String> {
    let mut range = Range::new(pair())?;
    range.run(2000, firing());
    let of = |left: bool| {
        range
            .fired
            .iter()
            .filter(|shot| shot.left() == left)
            .map(|shot| shot.attack)
            .collect::<Vec<_>>()
    };
    let (right, left) = (of(false), of(true));
    let sheet = pair();
    let wanted = passive::hand_attack(&sheet, 0) - passive::hand_attack(&sheet, 1);
    let same = |hits: &[i8]| hits.windows(2).all(|w| w[0] == w[1]);
    let apart = match (right.first(), left.first()) {
        (Some(r), Some(l)) => i32::from(*r) - i32::from(*l),
        _ => i32::MIN,
    };
    check(
        same(&right) && same(&left) && apart == wanted && wanted > 0,
        format!("right {right:?}, left {left:?}: apart {apart}, wanted {wanted}"),
    )
}

/// The two pistols' to hit in each hand by the two-weapon feats a sheet
/// knows: `pair_aim` offsets two-weapon penalties up to 0 (never becoming a
/// positive attack bonus over a single pistol), while non-pistol dual-wielding
/// keeps the games' raw totals. A pistol is small, so both games' executables
/// count it as balanced.
fn ranks() -> Result<String, String> {
    let twf = &feats::TWO_WEAPON_FIGHTING;
    let superior = &feats::SUPERIOR_TWO_WEAPON;
    let pair_aim = rules::weapons::pistol::PAIR_AIM;
    let cases: [(&[u16], &[u16], [i32; 2]); 7] = [
        (&[], &[], [-4, -10]),
        (&twf[..1], &[], [-4, -6]),
        (&twf[..2], &[], [-2, -4]),
        (twf, &[], [0, -2]),
        (twf, &superior[..1], [1, -2]),
        (twf, &superior[..2], [2, -2]),
        (twf, superior, [2, -1]),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(lines, more, games)| {
            let sheet = trained(&[*lines, *more].concat());
            let got = [0, 1].map(|hand| passive::hand_attack(&sheet, hand));
            let want_pair = games.map(|m| (m + pair_aim).min(0));
            let non_pistol = [0u8, 1].map(|hand| {
                combat_rules::combat_feats::two_weapon_mod_realtime_with_rules(
                    &sheet.feats,
                    true,
                    false,
                    hand,
                    &rules::DEFAULTS,
                )
            });
            (got != want_pair || non_pistol != *games).then(|| {
                format!(
                    "feats {lines:?} {more:?}: pair {got:?} (want {want_pair:?}), non-pistol {non_pistol:?} (want {games:?})"
                )
            })
        })
        .collect();
    check(
        wrong.is_empty(),
        if wrong.is_empty() {
            format!(
                "{} ranks capped at 0 for dual pistols and unchanged for melee",
                cases.len()
            )
        } else {
            wrong.join("; ")
        },
    )
}

/// The left hand's key with a pair out: the hand stays the right, no
/// weapon goes down, and the guns go on taking turns.
fn keys() -> Result<String, String> {
    let mut range = Range::new(pair())?;
    range.run(500, firing());
    range.run(
        1500,
        Command {
            weapon: 1,
            ..firing()
        },
    );
    let fighter = range
        .last
        .as_ref()
        .and_then(|snapshot| snapshot.own(Seat(0)))
        .and_then(|me| me.fighter)
        .ok_or("no fighter")?;
    let half = refire() / 2;
    let even = gaps(&range.fired)
        .iter()
        .all(|gap| gap.abs_diff(half) <= u64::from(MSEC));
    check(
        fighter.hand == 0 && even && range.fired.len() >= 4,
        format!(
            "hand {}, {} bolts, gaps {:?}",
            fighter.hand,
            range.fired.len(),
            gaps(&range.fired)
        ),
    )
}

/// Held 2 s, let go 3 s, pressed again: the first two bolts after are half
/// a refire apart, not one on the other.
fn release() -> Result<String, String> {
    let mut range = Range::new(pair())?;
    range.run(2000, firing());
    range.run(3000, idle());
    let before = range.fired.len();
    let pressed = range.fired.last().map_or(0, |shot| shot.ms) + 3000;
    range.run(1000, firing());
    let after = &range.fired[before..];
    let first = after.first().map(|shot| shot.ms.saturating_sub(pressed));
    let gap = gaps(after).first().copied();
    check(
        first.is_some_and(|ms| ms <= 3000)
            && gap.is_some_and(|gap| gap + u64::from(MSEC) >= refire() / 2),
        format!("first bolt {first:?} ms after the let-go began, then {gap:?} ms"),
    )
}

/// The left pistol taken from the hand mid-fight: every bolt after leaves
/// the right, a whole refire apart.
fn broken() -> Result<String, String> {
    let mut range = Range::new(pair())?;
    range.run(1500, firing());
    range.fighter(|_, sheet| sheet.weapons[1] = None);
    let before = range.fired.len();
    range.run(3000, firing());
    let after = &range.fired[before..];
    let right = after.iter().all(|shot| !shot.left());
    let whole = gaps(after)
        .iter()
        .all(|gap| gap.abs_diff(refire()) <= u64::from(MSEC));
    check(
        after.len() >= 3 && right && whole,
        format!(
            "{} bolts after, left: {:?}, gaps {:?}",
            after.len(),
            after.iter().map(Fired::left).collect::<Vec<_>>(),
            gaps(after)
        ),
    )
}

/// The left hand's blade out, then taken from the hand while its key
/// stays pressed (the equip screen's change, issue 356): the right hand's
/// gun comes out again and fires at its own refire, not twice as fast.
fn left_blade_taken() -> Result<String, String> {
    let left = Command {
        weapon: 1,
        ..firing()
    };
    let mut range = Range::new(Sheet::dev_soldier())?;
    range.run(1500, Command { buttons: 0, ..left });
    range.fighter(|_, sheet| sheet.weapons[1] = None);
    range.run(1000, Command { buttons: 0, ..left });
    let before = range.fired.len();
    range.run(3000, left);
    let after = &range.fired[before..];
    let hand = range
        .last
        .as_ref()
        .and_then(|snapshot| snapshot.own(Seat(0)))
        .and_then(|me| me.fighter)
        .map(|fighter| fighter.hand);
    let whole = gaps(after)
        .iter()
        .all(|gap| gap.abs_diff(refire()) <= u64::from(MSEC));
    check(
        hand == Some(0) && after.len() >= 3 && whole,
        format!(
            "hand {hand:?}, {} bolts after, gaps {:?}",
            after.len(),
            gaps(after)
        ),
    )
}

/// Two runs of the same fire end on the same snapshot.
fn same() -> Result<String, String> {
    let run = || -> Result<_, String> {
        let mut range = Range::new(pair())?;
        range.run(3000, firing());
        Ok(range.last.map(|snapshot| snapshot.hash()))
    };
    let (one, two) = (run()?, run()?);
    check(one.is_some() && one == two, format!("{one:?} and {two:?}"))
}

/// One press of the alternate with Rapid Shot: right, left, right, left; with
/// Multi Shot (its third tier) a shot more. The trigger then goes on from the
/// gun whose turn it is.
fn rapid() -> Result<String, String> {
    let burst = |known: &[u16]| -> Result<Vec<bool>, String> {
        let mut range = Range::new(trained(known))?;
        range.run(200, idle());
        range.run(1000, feat());
        Ok(range.sides(0))
    };
    let rapid = burst(&feats::RAPID_SHOT[..1])?;
    let multi = burst(&feats::RAPID_SHOT)?;
    check(
        rapid == [false, true, false, true] && multi == [false, true, false, true, false],
        format!("Rapid Shot, left: {rapid:?}; Multi Shot: {multi:?}"),
    )
}

/// A Power Blast charged and let go: a bolt from each gun on the same
/// step, each counting the charge, the bar down by what one gun's blast
/// takes (one special's cost, the bar refilling meanwhile alike).
fn power() -> Result<String, String> {
    let (fired, spent) = blast(trained(&feats::POWER_BLAST[..1]), 600)?;
    let mut one = trained(&feats::POWER_BLAST[..1]);
    one.weapons[1] = None;
    let (_, alone) = blast(one, 600)?;
    let together = matches!(&fired[..], [a, b] if a.ms == b.ms && a.left() != b.left());
    let charged = fired.iter().all(|shot| u64::from(shot.cadence) > refire());
    check(
        together && charged && spent == alone && spent > 0,
        format!(
            "left: {:?}, cadences {:?}; spent {spent}, one gun's {alone}",
            fired.iter().map(Fired::left).collect::<Vec<_>>(),
            fired.iter().map(|shot| shot.cadence).collect::<Vec<_>>()
        ),
    )
}

/// A pair whose left gun deals more bonus damage than the right one (a
/// heavy pistol in the off hand), firing plain shots and then a Power
/// Blast: only the blast's bolts are marked as a Power Blast's. A left bolt
/// of a plain shot carries more damage bonus than the right gun, which is
/// what the view once took for a Power Blast.
fn power_marked() -> Result<String, String> {
    let mut sheet = trained(&feats::POWER_BLAST[..1]);
    let right = sheet.weapons[0].ok_or("no right gun")?.damage_bonus;
    if let Some(left) = sheet.weapons[1].as_mut() {
        left.damage_bonus = right + 2;
    }
    let mut range = Range::new(sheet)?;
    range.run(1600, firing());
    range.run(400, idle());
    let plain = range.fired.len();
    range.run(600, feat());
    range.run(200, idle());
    let (shots, blast) = range.fired.split_at(plain);
    let marked = shots.iter().filter(|shot| shot.power).count();
    let outdone = shots.iter().filter(|shot| shot.damage > right).count();
    let blasted = blast.iter().filter(|shot| shot.power).count();
    check(
        plain > 2 && marked == 0 && outdone > 0 && blast.len() == 2 && blasted == 2,
        format!(
            "{plain} plain bolts, {marked} marked as a Power Blast's \
             ({outdone} with more damage bonus than the right gun); \
             {blasted} of the blast's {} marked",
            blast.len()
        ),
    )
}

/// A Power Blast charged for `held_ms` and let go: the bolts fired, and
/// what the bar lost.
fn blast(sheet: Sheet, held_ms: u32) -> Result<(Vec<Fired>, i32), String> {
    let mut range = Range::new(sheet)?;
    range.run(200, idle());
    let before = range.pool();
    range.run(held_ms, feat());
    range.run(200, idle());
    Ok((range.fired.clone(), before - range.pool()))
}

/// A Power Blast let go before its first charge step, once a first blast
/// has raised the guns: each bolt counts its gun's refire alone, with no
/// charge time it did not spend.
fn tap() -> Result<String, String> {
    let mut range = Range::new(trained(&feats::POWER_BLAST[..1]))?;
    range.run(200, idle());
    range.run(600, feat());
    range.run(1000, idle());
    let raised = range.fired.len();
    range.run(3 * MSEC, feat());
    range.run(200, idle());
    let fired = &range.fired[raised..];
    let cadences: Vec<u32> = fired.iter().map(|shot| shot.cadence).collect();
    check(
        fired.len() == 2 && cadences.iter().all(|c| u64::from(*c) == refire()),
        format!("cadences {cadences:?}, refire {}", refire()),
    )
}

/// A Sniper Shot steadied and let go, the guns already out: `sheet`'s
/// bolts, and what the bar lost.
fn steadied(sheet: Sheet) -> Result<(Vec<Fired>, i32), String> {
    let steady = rules::feats::specials::sniper_shot::STEADY_MS[0] as u32;
    let mut range = Range::new(sheet)?;
    range.fighter(|fighter, _| fighter.sheath = crate::combat::Sheath::Drawn);
    range.run(200, idle());
    let before = range.pool();
    range.run(steady.next_multiple_of(MSEC) + 2 * MSEC, feat());
    range.run(200, idle());
    Ok((range.fired.clone(), before - range.pool()))
}

/// Dual pistols with Sniper Shot: releasing early while ready fires one plain
/// right-hand shot at zero stamina cost, and two rapid presses across refire
/// produce two paired Sniper Shots (4 bolts total).
fn pair_sniper_feel() -> Result<String, String> {
    let sheet = trained(&[feats::SNIPER_SHOT[0]]);
    let steady = rules::feats::specials::sniper_shot::STEADY_MS[0] as u32;
    let hold_steady = steady.next_multiple_of(MSEC) + 2 * MSEC;

    // 1. Early release while ready -> 1 plain right-hand shot, 0 stamina spent.
    let mut early = Range::new(sheet)?;
    early.fighter(|fighter, _| fighter.sheath = crate::combat::Sheath::Drawn);
    early.run(200, idle());
    let fp_before = early.pool();
    early.run(steady / 2, feat());
    early.run(MSEC, idle());
    let fp_after = early.pool();
    let early_ok = early.fired.len() == 1 && !early.fired[0].left() && fp_after == fp_before;

    // 2. Plain shot to start cooldown, then 2 rapid steady presses -> 2 paired Sniper Shots (4 bolts).
    let mut dbl = Range::new(sheet)?;
    dbl.fighter(|fighter, _| fighter.sheath = crate::combat::Sheath::Drawn);
    dbl.run(200, idle());
    dbl.run(MSEC, firing());
    let after_plain = dbl.fired.len();
    dbl.run(hold_steady, feat());
    dbl.run(MSEC, idle());
    dbl.run(hold_steady, feat());
    dbl.run(1200, idle());
    let extra = dbl.fired.len() - after_plain;

    check(
        early_ok && extra == 4,
        format!(
            "early: {} bolts (fp {fp_before}->{fp_after}); double press: {extra} bolts after plain",
            early.fired.len()
        ),
    )
}

/// A Sniper Shot steadied and let go: a bolt from each gun on the same
/// step, the bar down by what one gun's Sniper Shot takes. The step of the
/// shot starts the torso's shot as a view sees it, so the shot is heard
/// (issue 556).
fn sniper() -> Result<String, String> {
    let (fired, spent) = steadied(trained(&feats::SNIPER_SHOT[..1]))?;
    let mut one = trained(&feats::SNIPER_SHOT[..1]);
    one.weapons[1] = None;
    let (alone, alone_spent) = steadied(one)?;
    let together = matches!(&fired[..], [a, b] if a.ms == b.ms && a.left() != b.left());
    let shown = fired.iter().chain(&alone).all(|shot| shot.shown);
    check(
        together && shown && alone.len() == 1 && spent == alone_spent && spent > 0,
        format!(
            "left: {:?}, at {:?}, seen by a view: {:?}; spent {spent}, one gun's {alone_spent} for {} bolts",
            fired.iter().map(Fired::left).collect::<Vec<_>>(),
            fired.iter().map(|shot| shot.ms).collect::<Vec<_>>(),
            fired.iter().map(|shot| shot.shown).collect::<Vec<_>>(),
            alone.len()
        ),
    )
}

/// A gunner knowing none of the gun feats has no special on any gun.
/// [Feat attack] held fires as [Attack] does, the guns taking turns half a
/// refire apart. Nothing aims, charges or bursts, and the bar is untouched.
fn untrained() -> Result<String, String> {
    use crate::combat::sheet::Blaster;
    use crate::combat::specials::Special;
    let sheet = pair();
    let none = [Blaster::Pistol, Blaster::Rifle, Blaster::Disruptor]
        .iter()
        .all(|blaster| Special::of(&sheet, *blaster).is_none());
    let mut range = Range::new(sheet)?;
    range.run(200, idle());
    let before = range.pool();
    range.run(3000, feat());
    let shooting = range
        .last
        .as_ref()
        .and_then(|snapshot| snapshot.own(Seat(0)))
        .and_then(|me| me.fighter)
        .ok_or("no fighter")?
        .shooting;
    let turns = range
        .sides(0)
        .iter()
        .enumerate()
        .all(|(at, left)| *left == (at % 2 == 1));
    let even = gaps(&range.fired)
        .iter()
        .all(|gap| gap.abs_diff(refire() / 2) <= u64::from(MSEC));
    let plain = !shooting.aiming && shooting.charging_from.is_none() && shooting.burst == 0;
    check(
        none && range.fired.len() >= 6 && turns && even && plain && range.pool() == before,
        format!(
            "{} bolts, gaps {:?}; bar {before} then {}; {shooting:?}",
            range.fired.len(),
            gaps(&range.fired),
            range.pool()
        ),
    )
}

/// The bolts (sim ms, left) a hostile with `sheet` standing 5 m from the
/// player fires at it over 6 s.
fn creature_fire(sheet: Sheet) -> Result<Vec<(u64, bool)>, String> {
    use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};
    use crate::module::{ObjectData, ObjectKind, Placement, Repute};
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Creature,
        tag: "pair_gunner".into(),
        // The gunner carries no items, so that raising a shield or throwing
        // a grenade of its own choice never stops its fire.
        sheet: Some(Sheet {
            faction: HOSTILE_1,
            max_hp: 500,
            items: Default::default(),
            ..sheet
        }),
        ..ObjectData::unknown(
            "pair_gunner",
            crate::determinism::ground_point(-4.0, 3.0, 0.0),
            0.0,
        )
    }));
    data.repute = Repute::at_war([PLAYER, HOSTILE_1]);
    let config = WorldConfig {
        sheet: Sheet {
            max_hp: 5000,
            ..Sheet::dev_soldier()
        },
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, ground.with_module(data)).map_err(|e| e.to_string())?;
    let mut fired = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for tick in 1..=6000 / u64::from(MSEC) {
        let mut input = TickInput::default();
        input.insert(Seat(0), Command::default());
        let snapshot = crate::step(&mut world, tick, &input, MSEC, StepReason::Authority);
        let me = snapshot.own(Seat(0)).map(|me| me.id);
        for entity in &snapshot.entities {
            let Some(missile) = entity.missile else {
                continue;
            };
            let Some(shooter) = snapshot.get(missile.owner).and_then(|e| e.player) else {
                continue;
            };
            if Some(missile.owner) == me || !seen.insert(entity.id) {
                continue;
            }
            let (_, right, _) = math::angle_vectors(shooter.view);
            let off = math::sub(missile.base, crate::combat::mind::eye(&shooter));
            fired.push((missile.from_ms, math::dot(off, right) < 0.0));
        }
    }
    Ok(fired)
}

/// A hostile with a pistol in each hand fires from both, its shots closer
/// together than the same gunner's with one pistol.
fn creature() -> Result<String, String> {
    let both = creature_fire(pair())?;
    let one = creature_fire(Sheet {
        weapons: [Sheet::dev_soldier().weapons[0], None],
        ..Sheet::dev_soldier()
    })?;
    let mean = |fired: &[(u64, bool)]| {
        let gaps: Vec<u64> = fired.windows(2).map(|w| w[1].0 - w[0].0).collect();
        gaps.iter().sum::<u64>() as f32 / gaps.len().max(1) as f32
    };
    let hands = |left: bool| both.iter().filter(|(_, l)| *l == left).count();
    check(
        hands(false) >= 2 && hands(true) >= 2 && mean(&both) < mean(&one) * 0.75,
        format!(
            "pair: {} right, {} left, every {:.0} ms; one pistol: {} bolts, every {:.0} ms",
            hands(false),
            hands(true),
            mean(&both),
            one.len(),
            mean(&one)
        ),
    )
}

/// `Shooting` with every pair field set (the left's timer, its turn, the
/// hands of the last shot, a Rapid Shot's left shot still to fire), written
/// and read back: the same.
fn round_trip() -> Result<String, String> {
    use crate::combat::specials::Shooting;
    use crate::wire::{Reader, Writer};
    let sent = Shooting {
        burst: 1,
        off_ms: 75,
        next_off: true,
        hands: 1,
        off_burst: true,
        ..Shooting::default()
    };
    let mut out = Writer::default();
    sent.encode(&mut out);
    let got =
        Shooting::decode(&mut Reader::new("shooting", &out.0)).map_err(|e| format!("{e:?}"))?;
    check(got == sent, format!("sent {sent:?}, read {got:?}"))
}

fn holster(range: &mut Range) {
    range.fighter(|fighter, _| fighter.sheath = crate::combat::Sheath::Holstering);
}

fn raise_ms() -> u64 {
    rules::DEFAULTS.weapons_in_hand.change.raise_ms as u64
}

/// One right-gun shot, then the pair put away and drawn again by [Attack].
/// A tap fires no bolt before the raise ends. Held through the raise, the
/// first bolt is the right gun's and leaves after the raise.
fn holster_draw() -> Result<String, String> {
    let mut out = String::new();
    let mut failed = false;
    for held in [false, true] {
        let mut range = Range::new(pair())?;
        range.run(200, idle());
        while range.fired.is_empty() {
            range.run(MSEC, firing());
        }
        range.run(1000, idle());
        holster(&mut range);
        range.run(500, idle());
        let before = range.fired.len();
        let pressed = range.tick * u64::from(MSEC);
        if held {
            range.run(2000, firing());
        } else {
            range.run(MSEC, firing());
            range.run(2000, idle());
        }
        let sides = range.sides(before);
        let first = range.fired.get(before).map(|bolt| bolt.ms);
        let early = first.is_some_and(|ms| ms < pressed + raise_ms());
        failed |= early || sides.first() == Some(&true) || (held && sides.is_empty());
        out += &format!(
            "held {held}: drawn at {pressed} ms, raise {} ms, first bolt at {first:?}, sides {sides:?}; ",
            raise_ms()
        );
    }
    check(!failed, out)
}

/// A Rapid Shot cut short by the holster fires no more bolts. Drawn again
/// with the Draw key it fires nothing, and drawn with [Attack] it is a new
/// attack from the right gun.
fn holster_burst() -> Result<String, String> {
    let mut out = String::new();
    let mut failed = false;
    for key in [true, false] {
        let mut range = Range::new(trained(&feats::RAPID_SHOT[..1]))?;
        range.run(200, idle());
        while range.fired.is_empty() {
            range.run(MSEC, feat());
        }
        holster(&mut range);
        range.run(2000, idle());
        let away = range.fired.len();
        if key {
            range.fighter(|fighter, _| fighter.sheath = crate::combat::Sheath::Drawn);
        }
        let pressed = range.tick * u64::from(MSEC);
        range.run(2000, if key { idle() } else { firing() });
        let sides = range.sides(away);
        let first = range.fired.get(away).map(|bolt| bolt.ms);
        let bad = if key {
            !sides.is_empty()
        } else {
            sides.first() != Some(&false) || first.is_some_and(|ms| ms < pressed + raise_ms())
        };
        failed |= bad || away != 1;
        out += &format!(
            "Draw key {key}: {away} bolt(s) before the holster ended, then {sides:?} from {first:?}, pressed at {pressed}; "
        );
    }
    check(!failed, out)
}

/// A heavy repeating blaster (`base_item = 24`, `refire_ms = 100`,
/// `pace_ms = 80`) scales its Rapid Shot burst bolts and Sniper Shot to at
/// least `min_cadence_ms` (`350 ms`) instead of leaving them at basic-spray
/// `80 ms`, while a blaster pistol (`800 ms`) is unchanged.
fn repeater_specials() -> Result<String, String> {
    use crate::combat::bar::FeatLine;
    use crate::combat::picks::Picks;
    use crate::combat::sheet::{Blaster, Delivery, Weapon, damage_types};
    let repeater = Weapon {
        delivery: Delivery::Blaster(Blaster::Repeater),
        ..Weapon::plain(
            24,
            2,
            8,
            (1, 2),
            damage_types::ENERGY,
            [
                feats::PROFICIENCY_BLASTER,
                feats::WEAPON_FOCUS_BLASTER,
                feats::WEAPON_SPEC_BLASTER,
            ],
        )
    };
    let mut rapid_sheet = Sheet {
        weapons: [Some(repeater), None],
        feats: feats::RAPID_SHOT
            .iter()
            .fold(Sheet::dev_soldier().feats, |r, f| r.with(*f)),
        ..Sheet::dev_soldier()
    };
    Picks::set(&mut rapid_sheet, 0, FeatLine::RapidShot);
    let mut r_range = Range::new(rapid_sheet)?;
    r_range.run(200, idle());
    r_range.run(MSEC, feat());
    r_range.run(600, idle());
    let rapid_cadences: Vec<u32> = r_range.fired.iter().map(|f| f.cadence).collect();
    let rapid_floor = rules::feats::specials::rapid_shot::MIN_CADENCE_MS;

    let mut sniper_sheet = Sheet {
        weapons: [Some(repeater), None],
        feats: feats::SNIPER_SHOT
            .iter()
            .fold(Sheet::dev_soldier().feats, |r, f| r.with(*f)),
        ..Sheet::dev_soldier()
    };
    Picks::set(&mut sniper_sheet, 0, FeatLine::SniperShot);
    let mut s_range = Range::new(sniper_sheet)?;
    s_range.run(200, idle());
    s_range.run(600, feat());
    s_range.run(200, idle());
    let sniper_cadence = s_range.fired.first().map(|f| f.cadence);
    let sniper_floor = rules::feats::specials::sniper_shot::MIN_CADENCE_MS;

    let mut pistol_sheet = Sheet {
        weapons: [Sheet::dev_soldier().weapons[0], None],
        feats: feats::RAPID_SHOT
            .iter()
            .fold(Sheet::dev_soldier().feats, |r, f| r.with(*f)),
        ..Sheet::dev_soldier()
    };
    Picks::set(&mut pistol_sheet, 0, FeatLine::RapidShot);
    let mut p_range = Range::new(pistol_sheet)?;
    p_range.run(200, idle());
    p_range.run(MSEC, feat());
    p_range.run(600, idle());
    let pistol_cadence = p_range.fired.first().map(|f| f.cadence);

    let ok = rapid_cadences.len() == 4
        && rapid_cadences.iter().all(|&c| c == rapid_floor)
        && sniper_cadence == Some(sniper_floor)
        && pistol_cadence == Some(800);
    check(
        ok,
        format!(
            "repeater rapid {rapid_cadences:?}, sniper {sniper_cadence:?}, pistol {pistol_cadence:?}"
        ),
    )
}

/// While dual pistols wind down after an offhand shot, an active offhand shot
/// timer (`shooting.off_ms > 0`) keeps `BOTH_ATTACK2` instead of prematurely
/// overwriting torso to `TORSO_WEAPONREADY2` when the main-hand timer hits zero first.
fn offhand_keeps_attack_torso() -> Result<String, String> {
    let mut range = Range::new(pair())?;
    range.run(200, idle());
    while range.fired.len() < 2 {
        range.run(MSEC, firing());
    }
    let mut off_ticks = 0u32;
    let mut kept_attack = 0u32;
    for _ in 0..120 {
        range.run(MSEC, idle());
        if let Some(me) = range.last.as_ref().and_then(|s| s.own(Seat(0)))
            && let (Some(f), Some(ps)) = (me.fighter.as_ref(), me.player.as_ref())
            && f.weapon_wait_ms <= 0
            && f.shooting.off_ms > 0
        {
            off_ticks += 1;
            if ps.torso.anim == crate::motion::Anim::BOTH_ATTACK2 {
                kept_attack += 1;
            }
        }
    }
    check(
        off_ticks > 0 && kept_attack == off_ticks,
        format!("off_ticks={off_ticks} kept_attack={kept_attack}"),
    )
}
