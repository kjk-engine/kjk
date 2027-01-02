//! The probes of `strikes` (`kjk sim probes`).

use collision::UNIT;

use super::super::covert::probes::Armed;
use super::super::{Fighting, Id, Player, PlayerSheet, StepReason};
use super::*;
use crate::combat::damage::ROUND_MS;
use crate::combat::saber::Move as SaberMove;
use crate::combat::sheet::{Delivery, damage_types};
use crate::combat::{Sheath, Weapon};
use crate::input::buttons;
use crate::math::{self, Vec3};
use crate::module::Strike;
use crate::motion::{self, Anim, AnimTable};
use crate::snapshot::SimId;
use crate::world::COMBAT_MS;
use rules::creatures::beasts;
use sim_world::combat::strikes::{met_round, punch};

/// The probe's routines (`probes`).
const CATALOG: &str = r#"
// 0
void SendMessageToPC(object oPlayer, string szMessage);
// 1
object GetFirstPC();
// 2
object GetObjectByTag(string sTag, int nNth = 0);
// 3
void ActionAttack(object oAttackee, int bPassive = FALSE);
// 4
void SetLightsaberPowered(object oCreature, int bOverride, int bPowered = TRUE, int bShowTransition = FALSE);
"#;

/// The beast's spawn script attacks the dummy (`ActionAttack`, as KOTOR's
/// AI does); its end of round and the dummy's `OnAttacked` tell the player.
/// `probe_round_attack` tells of the round and attacks again, as
/// `k_ai_master`'s round does.
fn library() -> crate::script::Library {
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::probes::Asm;
    let attack = |asm: &mut Asm| {
        asm.op(Op::Const(Const::Int(0)))
            .op(Op::Const(Const::Int(0)))
            .op(Op::Const(Const::String(b"dummy".to_vec())))
            .op(Op::Action {
                routine: 2,
                args: 2,
            })
            .op(Op::Action {
                routine: 3,
                args: 2,
            });
    };
    let tell = |asm: &mut Asm, words: &str| {
        asm.op(Op::Const(Const::String(words.as_bytes().to_vec())))
            .op(Op::Action {
                routine: 1,
                args: 0,
            })
            .op(Op::Action {
                routine: 0,
                args: 2,
            });
    };
    let script = |parts: &dyn Fn(&mut Asm)| {
        let mut asm = Asm::default();
        parts(&mut asm);
        asm.op(Op::Retn);
        asm.build()
    };
    crate::probe::library(
        CATALOG,
        [
            ("probe_attack", script(&|asm| attack(asm))),
            ("probe_round", script(&|asm| tell(asm, "round"))),
            ("probe_attacked", script(&|asm| tell(asm, "attacked"))),
            (
                "probe_round_attack",
                script(&|asm| {
                    tell(asm, "round");
                    attack(asm);
                }),
            ),
            // `SetLightsaberPowered(OBJECT_SELF, TRUE, TRUE)`.
            (
                "probe_saber_held",
                script(&|asm| {
                    asm.op(Op::Const(Const::Int(0)))
                        .op(Op::Const(Const::Int(1)))
                        .op(Op::Const(Const::Int(1)))
                        .op(Op::Const(Const::Object(0)))
                        .op(Op::Action {
                            routine: 4,
                            args: 4,
                        });
                }),
            ),
        ],
    )
}

/// The probe's beast: a katarn's gore (base item 83, 1d6 slashing and
/// piercing), its blow 0.5 s into its attack, a metre past its 1.3 m.
const GORE: Strike = Strike {
    weapon: Some(Weapon {
        base_item: 83,
        delivery: Delivery::Melee,
        dice: 1,
        die: 6,
        damage_types: damage_types::SLASHING | damage_types::PIERCING,
        proficiency: None,
        focus: None,
        specialization: None,
        ..Weapon::UNARMED
    }),
    hit_distance: 1.0,
    hit_ms: 500,
};

/// How long the probe runs: 1500 steps of 8 ms.
const STEPS: u64 = 1500;
const STEP_MS: u64 = 8;

/// How long the beast is held after its first blow in the held run (ms):
/// well past `COMBAT_MS` and four rounds together, and the steps that run
/// covers.
const HOLD_MS: u64 = 30_000;
const HELD_STEPS: u64 = 6000;

/// How much later than a round a blow may land when the beast's pacing
/// between blows took it out of its reach at the round (ms): KOTOR's attack
/// walks to its target until it reaches it, so the attack begins once it
/// has stepped in again. Where the round finds it hangs on its path round
/// the dummy along the ground's off-axis walls: met as the box, they turned
/// it 6 cm sooner and the fourth round found it in reach; met round across,
/// it stood 2.56 m off, just past its reach, and struck 128 ms late.
const PACED_LATE_MS: u64 = 375;

/// What a run saw: when the beast began its attacks and when the dummy
/// took its hits (sim ms), the hits' weapons, what was said, until when
/// the beast was held, the last snapshot.
struct Ran {
    begun: Vec<u64>,
    struck: Vec<u64>,
    weapons: Vec<Option<Delivery>>,
    said: Vec<String>,
    held_until: Option<u64>,
    /// How many of the beast's attacks the dummy's blade turned.
    parried: usize,
    last: crate::Snapshot,
}

/// A creature `tag` on the proving ground, `x` metres along it (3 m across),
/// facing `yaw`, with `sheet` and its event `hooks` (hook, script).
fn creature(
    tag: &str,
    x: f32,
    yaw: f32,
    sheet: crate::combat::Sheet,
    hooks: &[(&str, &str)],
) -> crate::module::ObjectData {
    use crate::module::{ObjectData, ObjectKind};
    ObjectData {
        kind: ObjectKind::Creature,
        tag: tag.into(),
        sheet: Some(sheet),
        scripts: hooks
            .iter()
            .map(|(hook, script)| (hook.to_string(), script.to_string()))
            .collect(),
        ..ObjectData::unknown(tag, crate::determinism::ground_point(x, 3.0, 0.0), yaw)
    }
}

/// The proving ground with `placed` on it (the first's index returned),
/// factions `war` at war with each other, the rest neutral to each other,
/// and the probe's scripts if `scripted` (else the minds pick their own
/// foes); a world on it, one seat playing `sheet`.
fn world_with(
    placed: Vec<crate::module::ObjectData>,
    war: [u8; 2],
    scripted: bool,
    sheet: crate::combat::Sheet,
) -> Result<(super::super::SimWorld, u32), String> {
    use crate::module::{Placement, Repute};
    use crate::{Guests, WorldConfig};

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let first = data.placements.len() as u32;
    data.placements
        .extend(placed.into_iter().map(Placement::Own));
    data.repute = Repute::at_war(war);
    let level = ground.with_module(data);
    let level = if scripted {
        level.with_scripts(library())
    } else {
        level
    };
    let world = super::super::SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet,
            guests: Guests::Avatars,
        },
        level,
    )
    .map_err(|error| error.to_string())?;
    Ok((world, first))
}

/// The fight of the object placed `index`th in `snapshot`.
fn object_fight(snapshot: &crate::Snapshot, index: u32) -> Result<crate::combat::Fighter, String> {
    snapshot
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == index))
        .and_then(|entity| entity.fighter)
        .ok_or_else(|| format!("object {index} has no fight"))
}

/// A beast (`strike`; none: a humanoid with empty hands) and a dummy on the
/// proving ground, of factions at war (a `friend`: the dummy of the beast's
/// own), the beast told to attack the dummy. `held`: its rounds attack
/// again, and its first blow is followed by a hold of `HOLD_MS` (a stun, as
/// Fear holds), the dummy in its reach.
fn scenario(strike: Option<Strike>, held: bool, friend: bool) -> Result<Ran, String> {
    scenario_with(strike, held, friend, false)
}

/// `scenario`, the dummy a Jedi with a lightsaber who faces the beast if
/// `jedi`.
fn scenario_with(
    strike: Option<Strike>,
    held: bool,
    friend: bool,
    jedi: bool,
) -> Result<Ran, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::{FRIENDLY_1, HOSTILE_1};
    use crate::module::ObjectData;
    use crate::notice::Notice;
    use crate::{StepReason, TickInput};

    let beast = ObjectData {
        personal_space: 1.3,
        strike,
        ..creature(
            "beast",
            -4.5,
            0.0,
            Sheet {
                abilities: [16, 10, 10, 4, 6, 5],
                faction: HOSTILE_1,
                ..Sheet::commoner()
            },
            &[
                ("ScriptSpawn", "probe_attack"),
                (
                    "ScriptEndRound",
                    if held {
                        "probe_round_attack"
                    } else {
                        "probe_round"
                    },
                ),
            ],
        )
    };
    let dummy = creature(
        "dummy",
        -2.5,
        if jedi { 180.0 } else { 0.0 },
        Sheet {
            faction: if friend { HOSTILE_1 } else { FRIENDLY_1 },
            max_hp: 500,
            ..if jedi {
                Sheet::dev_jedi()
            } else {
                Sheet::commoner()
            }
        },
        &[("ScriptAttacked", "probe_attacked")],
    );
    let (mut world, beast_at) = world_with(
        vec![beast, dummy],
        [HOSTILE_1, FRIENDLY_1],
        true,
        Sheet::dev_soldier(),
    )?;
    let dummy_at = beast_at + 1;
    let mut ran = Ran {
        begun: Vec::new(),
        struck: Vec::new(),
        weapons: Vec::new(),
        said: Vec::new(),
        held_until: None,
        parried: 0,
        last: world.snapshot(),
    };
    let beast_id = ran
        .last
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == beast_at))
        .map(|entity| entity.id)
        .ok_or("no beast")?;
    let (mut waited, mut hp) = (0, object_fight(&ran.last, dummy_at)?.hp);
    for tick in 1..=if held { HELD_STEPS } else { STEPS } {
        let snapshot = crate::step(
            &mut world,
            tick,
            &TickInput::default(),
            STEP_MS as u32,
            StepReason::Authority,
        );
        let (beast, dummy) = (
            object_fight(&snapshot, beast_at)?,
            object_fight(&snapshot, dummy_at)?,
        );
        if beast.weapon_wait_ms > waited {
            ran.begun.push(snapshot.time_ms);
        }
        if dummy.hp < hp {
            ran.struck.push(snapshot.time_ms);
            ran.weapons
                .push(dummy.newest().next().and_then(|event| event.weapon));
        }
        let turned = dummy.newest().next().is_some_and(|event| {
            event.tick == tick && event.result == crate::combat::Outcome::Parried
        });
        ran.parried += usize::from(turned);
        (waited, hp) = (beast.weapon_wait_ms, dummy.hp);
        if held && ran.held_until.is_none() && !ran.struck.is_empty() {
            let until = snapshot.time_ms + HOLD_MS;
            let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
            for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
                if id.0 == beast_id {
                    fighting.0.force.stunned_until = until;
                }
            }
            ran.held_until = Some(until);
        }
        ran.said.extend(
            world
                .take_notices()
                .into_iter()
                .filter_map(|(_, notice)| match notice {
                    Notice::Said(words) => Some(words),
                    _ => None,
                }),
        );
        ran.last = snapshot;
    }
    Ok(ran)
}

/// The checks of a beast's attack (see the module documentation), on the
/// proving ground: a creature with a strike its script sets on a dummy
/// lands blows of its creature weapon, each its hit moment into an attack,
/// a round apart; its rounds run (`ScriptEndRound`) and the dummy hears it
/// was attacked (`ScriptAttacked`); the same creature without a strike (a
/// humanoid with empty hands) lands its fists' blows instead; set on a
/// dummy of its own faction its attack lands all the same (a script's
/// attack asks no standing; its round's blow, as the fight it keeps after
/// is a foe's alone); two runs end the same.
/// For the approved test `beast_strikes`.
pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let ran = match scenario(Some(GORE), false, false) {
        Ok(ran) => ran,
        Err(why) => return vec![("strike_scenario", Err(why))],
    };
    let again = scenario(Some(GORE), false, false).map(|again| again.last.hash());
    let bare = scenario(None, false, false).map(|bare| bare.weapons);
    let friend = scenario(Some(GORE), false, true).map(|friend| friend.struck);
    let jedi = scenario_with(Some(GORE), false, false, true)
        .map(|jedi| (jedi.parried, jedi.struck.len(), jedi.begun.len()));
    let apart: Vec<u64> = ran
        .struck
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .collect();
    // How long after its attack began each blow landed.
    let into: Vec<u64> = ran
        .struck
        .iter()
        .filter_map(|hit| {
            let begun = ran.begun.iter().rev().find(|begun| *begun < hit)?;
            Some(hit - begun)
        })
        .collect();
    let said = |words: &str| ran.said.iter().filter(|said| *said == words).count();
    let hit_ms = u64::from(GORE.hit_ms);
    // A beast's attacks are `beasts::EVERY_MS` apart, a step either way
    // (the interval is no whole number of steps).
    let every = beasts::EVERY_MS as u64;
    let mut checks = vec![
        (
            "lands_blows",
            check(
                ran.struck.len() >= 3,
                format!("hits at {:?} ms, attacks at {:?}", ran.struck, ran.begun),
            ),
        ),
        (
            "a_round_apart",
            check(
                !apart.is_empty()
                    && apart.iter().any(|gap| gap.abs_diff(every) <= STEP_MS)
                    && apart
                        .iter()
                        .all(|gap| (every - STEP_MS..every + PACED_LATE_MS).contains(gap)),
                format!("{apart:?} ms apart, an attack every {every} ms"),
            ),
        ),
        (
            "at_the_hit_moment",
            check(
                into.len() == ran.struck.len()
                    && into
                        .iter()
                        .all(|ms| (hit_ms - STEP_MS..hit_ms + STEP_MS).contains(ms)),
                format!("{into:?} ms into their attacks"),
            ),
        ),
        (
            "creature_weapon",
            check(
                ran.weapons
                    .iter()
                    .all(|weapon| *weapon == Some(Delivery::Melee)),
                format!("{:?}", ran.weapons),
            ),
        ),
        (
            "rounds_run",
            check(said("round") >= 2, format!("{:?}", ran.said)),
        ),
        (
            "target_hears",
            check(said("attacked") >= 1, format!("{:?}", ran.said)),
        ),
        (
            "attacks_a_friend",
            check(
                friend.as_ref().is_ok_and(|struck| !struck.is_empty()),
                format!("the dummy of its own faction hit at {friend:?} ms"),
            ),
        ),
        (
            "humanoid_punches",
            check(
                bare.as_ref().is_ok_and(|weapons| {
                    !weapons.is_empty()
                        && weapons
                            .iter()
                            .all(|weapon| *weapon == Some(Delivery::Unarmed))
                }),
                format!("its hits' weapons {bare:?}"),
            ),
        ),
        (
            "same_every_run",
            check(
                again.as_ref().is_ok_and(|hash| *hash == ran.last.hash()),
                format!("{again:?}"),
            ),
        ),
        (
            "a_jedi_turns_some",
            check(
                jedi.as_ref().is_ok_and(|(parried, struck, begun)| {
                    *parried >= 1 && *struck >= 1 && parried + struck <= *begun
                }),
                format!("a Jedi's blade (turned, hits taken, attacks begun) {jedi:?}"),
            ),
        ),
    ];
    checks.extend(block_checks());
    checks
}

/// A blade turning a beast's attack (`CombatStageExt::strike_block`), asked
/// directly: a Jedi with a lit lightsaber facing a beast 2 m ahead. Under
/// JA's rules the blade turns an attack KOTOR's roll misses and none it
/// hits, and none from behind. Under the Advanced rules a player holding
/// block loses `beasts::BLOCK` Stamina, more against a stronger beast and
/// `block::CRITICAL_TIMES` times as much for a critical hit; without block
/// held, or with less Stamina than the block takes, nothing is turned and
/// nothing lost.
fn block_checks() -> Vec<(&'static str, Result<String, String>)> {
    use crate::combat::saber::SaberRules;
    use crate::combat::{Fighter, Sheet};
    use rules::duel::block;
    use sim_world::StrikeBlow;

    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let sheet = Sheet::dev_jedi();
    let ps = crate::motion::MotionState::standing([0.0; 3], 0.0);
    let ahead = [2.0 / UNIT, 0.0, 0.0];
    let blow = |from: Vec3, stronger: i32, critical: bool, chance: i64| StrikeBlow {
        from,
        at: math::scale(from, 0.2),
        stronger,
        critical,
        chance,
    };
    // The most Stamina the Jedi's level allows.
    let full = crate::combat::saber::duel::standing::cap(sheet.level);
    let stage_plugins = crate::default_stage_plugins();
    // Whether it was turned and the Stamina it took, for a fighter with
    // `points` of Stamina, block held or not.
    let turned = |rules: SaberRules, (held, points): (bool, u8), blow: StrikeBlow| {
        let mut fighter = Fighter::of(&sheet);
        fighter.saber.on = true;
        fighter.saber.current_move = SaberMove::READY;
        fighter.saber.duel.block_held = held;
        fighter.saber.duel.points = points;
        let mut rng = crate::rng::SimRng::new(7, 0);
        let player = rules.duel();
        let turned = sim_world::combat_stages(&stage_plugins).any(|plugin| {
            plugin.strike_block(
                (rules, player),
                &mut fighter,
                &ps,
                &sheet,
                blow,
                1000,
                &mut rng,
                &rules::DEFAULTS,
            )
        });
        (
            turned,
            i32::from(points) - i32::from(fighter.saber.duel.points),
        )
    };
    let ja = |blow| turned(SaberRules::Ja, (false, full), blow);
    let advanced = |state, blow| turned(SaberRules::DuelAdvanced, state, blow);
    let behind = math::scale(ahead, -1.0);
    let misses = [
        ja(blow(ahead, 0, false, 0)),
        ja(blow(ahead, 0, false, 1000)),
    ];
    let from_behind = ja(blow(behind, 0, false, 0));
    let costs = [
        advanced((true, full), blow(ahead, 0, false, 1000)),
        advanced((true, full), blow(ahead, 8, false, 1000)),
        advanced((true, full), blow(ahead, 8, true, 1000)),
        advanced((true, full), blow(ahead, -3, false, 1000)),
    ];
    let wanted = [
        beasts::BLOCK,
        beasts::BLOCK + 8 * beasts::BLOCK_STRENGTH,
        (beasts::BLOCK + 8 * beasts::BLOCK_STRENGTH) * block::CRITICAL_TIMES,
        beasts::BLOCK,
    ];
    let refused = [
        advanced((false, full), blow(ahead, 0, false, 0)),
        advanced((true, (beasts::BLOCK - 1) as u8), blow(ahead, 0, false, 0)),
        advanced((true, full), blow(behind, 0, false, 0)),
    ];
    vec![
        (
            "blade_turns_a_miss",
            check(
                misses == [(true, 0), (false, 0)] && from_behind == (false, 0),
                format!(
                    "a miss and a hit from ahead {misses:?}, a miss from behind {from_behind:?}"
                ),
            ),
        ),
        (
            "block_takes_stamina",
            check(
                costs.iter().all(|(turned, _)| *turned)
                    && costs.iter().map(|(_, cost)| *cost).eq(wanted),
                format!("turned and Stamina taken {costs:?}, wanted {wanted:?}"),
            ),
        ),
        (
            "no_block_without_the_button_or_stamina",
            check(
                refused.iter().all(|seen| *seen == (false, 0)),
                format!("block not held, too little Stamina, from behind: {refused:?}"),
            ),
        ),
    ]
}

/// The checks of a fight a hold interrupts (docs/EVENTS.md), on the
/// proving ground: a beast its script sets on a dummy, its rounds
/// attacking again as `k_ai_master`'s do, held for `HOLD_MS` after its
/// first blow with the dummy in its reach; its rounds run on through the
/// hold, as its attack's do (KOTOR's attack runs a round, blow or none),
/// and once the hold is over it lands blows again; two runs end the same.
/// For the approved test `fight_through_a_hold`.
pub fn hold_probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let ran = match scenario(Some(GORE), true, false) {
        Ok(ran) => ran,
        Err(why) => return vec![("hold_scenario", Err(why))],
    };
    let unseen = unseen_scenario();
    let again = scenario(Some(GORE), true, false).map(|again| again.last.hash());
    let Some(until) = ran.held_until else {
        return vec![("hold_scenario", Err("no first blow".into()))];
    };
    let after = ran.struck.iter().filter(|hit| **hit > until).count();
    // A round every `ROUND_MS` through the hold at least.
    let rounds = ran.said.iter().filter(|said| *said == "round").count();
    let through = (HOLD_MS / ROUND_MS) as usize;
    vec![
        (
            "rounds_through_the_hold",
            check(
                rounds >= through,
                format!("{rounds} rounds, {through} in the hold"),
            ),
        ),
        (
            "fights_on_after_the_hold",
            check(
                after >= 2,
                format!("held to {until} ms, hits at {:?}", ran.struck),
            ),
        ),
        (
            "attack_keeps_an_unseen_target",
            match unseen {
                Ok((lost, task)) => check(
                    lost == 0 && task == crate::combat::ai::Task::Engage,
                    format!("24 s behind a shut door: {lost} steps without it, task {task:?}"),
                ),
                Err(why) => Err(why),
            },
        ),
        (
            "same_every_run",
            check(
                again.as_ref().is_ok_and(|hash| *hash == ran.last.hash()),
                format!("{again:?}"),
            ),
        ),
    ]
}

/// How long the shut-door attack runs: 3000 steps of 8 ms, past four
/// rounds (the attack's old cap while it closed in).
const UNSEEN_STEPS: u64 = 3000;

/// A beast told to attack a dummy it cannot see, the ground's door shut
/// between them (the beast 3 m before it, the dummy 3 m past it): the
/// steps after its first 2 s its mind held another target than the dummy,
/// or none, and its task at the end. KOTOR's attack keeps its target, seen
/// or not, until it reaches it.
fn unseen_scenario() -> Result<(usize, crate::combat::ai::Task), String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::{FRIENDLY_1, HOSTILE_1};
    use crate::module::ObjectData;
    use crate::{StepReason, TickInput};

    let at = |x: f32| crate::determinism::ground_point(x, 0.0, 0.0);
    let beast = ObjectData {
        strike: Some(GORE),
        position: at(-3.0),
        ..creature(
            "beast",
            -3.0,
            0.0,
            Sheet {
                faction: HOSTILE_1,
                ..Sheet::commoner()
            },
            &[("ScriptSpawn", "probe_attack")],
        )
    };
    let dummy = ObjectData {
        position: at(3.0),
        ..creature(
            "dummy",
            3.0,
            0.0,
            Sheet {
                faction: FRIENDLY_1,
                ..Sheet::commoner()
            },
            &[],
        )
    };
    let (mut world, beast_at) = world_with(
        vec![beast, dummy],
        [HOSTILE_1, FRIENDLY_1],
        true,
        Sheet::dev_soldier(),
    )?;
    let mut last = world.snapshot();
    let dummy = last
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == beast_at + 1))
        .map(|entity| entity.id)
        .ok_or("no dummy")?;
    let mut lost = 0;
    for tick in 1..=UNSEEN_STEPS {
        last = crate::step(
            &mut world,
            tick,
            &TickInput::default(),
            STEP_MS as u32,
            StepReason::Authority,
        );
        if last.time_ms > 2000 && object_fight(&last, beast_at)?.target != Some(dummy) {
            lost += 1;
        }
    }
    Ok((lost, object_fight(&last, beast_at)?.mind.task))
}

/// How long the brawl runs: 6000 steps of 8 ms.
const BRAWL_STEPS: u64 = 6000;

/// A blow taken: when, from whom, with what.
type Taken = (u64, Option<SimId>, Option<Delivery>);

/// What a brawl saw: the attacks each side began (when, what its torso
/// showed in the snapshot, its chain after it, and its punch chain), the
/// blows each took (when, from whom, with what), when the foe died, the
/// last snapshot.
struct Brawl {
    thrown: [Vec<(u64, Anim)>; 2],
    chains: [Vec<u8>; 2],
    fists: [Vec<crate::combat::fighter::Fists>; 2],
    taken: [Vec<Taken>; 2],
    ids: [SimId; 2],
    died: Option<u64>,
    last: crate::Snapshot,
}

/// The player, bare-handed, `apart` metres from `foe` on the proving
/// ground, facing it. The player's faction and `HOSTILE_1` are at war, and
/// the probe's scripts run if `scripted`. The world, and the player's and
/// the foe's ids.
fn facing_off(
    foe: crate::module::ObjectData,
    apart: f32,
    scripted: bool,
) -> Result<(super::super::SimWorld, [SimId; 2]), String> {
    facing_off_holding(foe, apart, scripted, None)
}

/// `facing_off`, the player holding `weapon` (none: bare-handed).
fn facing_off_holding(
    foe: crate::module::ObjectData,
    apart: f32,
    scripted: bool,
    weapon: Option<Weapon>,
) -> Result<(super::super::SimWorld, [SimId; 2]), String> {
    facing_off_weapons(foe, apart, scripted, [weapon, None])
}

/// `facing_off`, the player holding `weapons` (`[main, off]`).
fn facing_off_weapons(
    foe: crate::module::ObjectData,
    apart: f32,
    scripted: bool,
    weapons: [Option<Weapon>; 2],
) -> Result<(super::super::SimWorld, [SimId; 2]), String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};

    let player_sheet = Sheet {
        max_hp: 200,
        weapons,
        ..Sheet::dev_soldier()
    };
    let (mut world, foe_at) = world_with(vec![foe], [PLAYER, HOSTILE_1], scripted, player_sheet)?;
    let first = world.snapshot();
    let foe_id = first
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == foe_at))
        .map(|entity| entity.id)
        .ok_or("no foe")?;
    let player_id = first
        .body(crate::Seat(0))
        .map(|body| body.id)
        .ok_or("no player")?;
    // The player on the foe's floor, `apart` back along the ground's x.
    let back = math::sub(
        crate::determinism::ground_point(0.0, 0.0, 0.0),
        crate::determinism::ground_point(apart, 0.0, 0.0),
    );
    let mut players = world.world.query::<(&Id, &mut Player)>();
    let foe_origin = players
        .iter(&world.world)
        .find(|(id, _)| id.0 == foe_id)
        .map(|(_, player)| player.0.origin)
        .ok_or("the foe has no body")?;
    for (id, mut player) in players.iter_mut(&mut world.world) {
        if id.0 == player_id {
            player.0.origin = math::mad(foe_origin, 1.0 / UNIT, back);
            player.0.view_offset = [0; 3];
            player.0.view = [0.0, crate::determinism::TURN_DEGREES, 0.0];
        }
    }
    Ok((world, [player_id, foe_id]))
}

/// One step of the player holding attack, facing the foe where both stood
/// in `before` (the player first).
fn attack_step(
    world: &mut super::super::SimWorld,
    tick: u64,
    before: [Option<Vec3>; 2],
) -> crate::Snapshot {
    let yaw = match before {
        [Some(me), Some(foe)] => math::atan2_deg(foe[1] - me[1], foe[0] - me[0]),
        _ => crate::determinism::TURN_DEGREES,
    };
    let mut input = crate::TickInput::default();
    input.insert(
        crate::Seat(0),
        crate::Command {
            angles: crate::moves::view_angles(0.0, yaw),
            buttons: buttons::ATTACK,
            ..crate::Command::default()
        },
    );
    crate::step(
        world,
        tick,
        &input,
        STEP_MS as u32,
        crate::StepReason::Authority,
    )
}

/// The player, bare-handed, 1.5 m from a bare-handed foe of a faction at
/// war with it on the proving ground (no scripts: the foe's mind picks the
/// player), facing it and holding attack.
fn brawl() -> Result<Brawl, String> {
    brawl_holding(None, 20)
}

/// `brawl`, both sides holding `weapon` (none: bare-handed), the foe with
/// `foe_hp` hit points.
fn brawl_holding(weapon: Option<Weapon>, foe_hp: u16) -> Result<Brawl, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::HOSTILE_1;

    let foe = creature(
        "brawler",
        -2.5,
        crate::determinism::TURN_DEGREES + 180.0,
        Sheet {
            faction: HOSTILE_1,
            max_hp: foe_hp,
            weapons: [weapon, None],
            ..Sheet::commoner()
        },
        &[],
    );
    let (mut world, ids) = facing_off_holding(foe, 1.5, false, weapon)?;
    let mut seen = Brawl {
        thrown: [Vec::new(), Vec::new()],
        chains: [Vec::new(), Vec::new()],
        fists: [Vec::new(), Vec::new()],
        taken: [Vec::new(), Vec::new()],
        ids,
        died: None,
        last: world.snapshot(),
    };
    let fights = |snapshot: &crate::Snapshot| {
        ids.map(|id| {
            snapshot
                .get(id)
                .and_then(|entity| Some((entity.fighter?, entity.player?, entity.position)))
        })
    };
    let mut before = fights(&seen.last);
    for tick in 1..=BRAWL_STEPS {
        // Facing the foe wherever it stands, attack held.
        let at = before.map(|fight| fight.map(|(.., at)| at));
        let snapshot = attack_step(&mut world, tick, at);
        let now = fights(&snapshot);
        for side in 0..2 {
            let (Some((was, ..)), Some((fighter, ps, _))) = (before[side], now[side]) else {
                return Err(format!("{:?} gone at {}", ids[side], snapshot.time_ms));
            };
            if fighter.weapon_wait_ms > was.weapon_wait_ms {
                seen.thrown[side].push((snapshot.time_ms, ps.torso.anim));
                seen.chains[side].push(fighter.saber.chain);
                seen.fists[side].push(fighter.fists);
            }
            if fighter.hp < was.hp {
                let event = fighter.newest().next();
                seen.taken[side].push((
                    snapshot.time_ms,
                    event.and_then(|event| event.by),
                    event.and_then(|event| event.weapon),
                ));
            }
            if side == 1 && was.alive() && !fighter.alive() {
                seen.died = Some(snapshot.time_ms);
            }
        }
        before = now;
        seen.last = snapshot;
    }
    Ok(seen)
}

/// The checks of a bare-handed brawl (see the module documentation), on
/// the proving ground: the player, its hands empty and attack held, throws
/// the left punch, then the right, in turn, each shown on its torso in the
/// snapshot. Every third punch is a finisher (`duel::fists::CHAIN`), and
/// each punch lasts as long as its chain and style play it
/// (`punch_timing_of`). Its blows land when its punches strike, and punch
/// the foe to death, every one its fists'; the foe, its hands
/// empty, closes in and punches the player, its fists' blows from its own
/// punches, which its snapshot shows; two runs end the same. For the
/// approved test `fists_brawl`.
pub fn fist_probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let seen = match brawl() {
        Ok(seen) => seen,
        Err(why) => return vec![("brawl_scenario", Err(why))],
    };
    let again = brawl().map(|again| again.last.hash());
    let [player, foe] = &seen.thrown;
    let [player_took, foe_took] = &seen.taken;
    let [player_id, foe_id] = seen.ids;
    let alternate = |thrown: &[(u64, Anim)]| {
        thrown.len() >= 2
            && thrown
                .iter()
                .enumerate()
                .all(|(n, (_, anim))| *anim == punch(n as u8))
    };
    // How long the player's punch `n` lasts and when it strikes, as its
    // chain and style throw it.
    let timing = |n: usize| {
        let (fists, chain) = (seen.fists[0][n], seen.chains[0][n]);
        punch_timing_of(
            fists,
            chain.wrapping_add(1),
            &AnimTable::stand_in(),
            &rules::DEFAULTS,
        )
    };
    // How far each gap between the player's punches is from the length of
    // the punch it follows.
    let off_pace: Vec<u64> = (player.windows(2).enumerate())
        .map(|(n, pair)| (pair[1].0 - pair[0].0).abs_diff(timing(n).0 as u64))
        .collect();
    let finishers = seen.fists[0]
        .iter()
        .filter(|fists| fists.finishing())
        .count();
    let chain = rules::duel::fists::CHAIN as usize + 1;
    // How long after the player's punch struck each of its blows landed.
    let into: Vec<u64> = foe_took
        .iter()
        .filter_map(|(hit, ..)| {
            let n = player.iter().rposition(|(begun, _)| begun < hit)?;
            (hit - player[n].0).checked_sub(u64::from(timing(n).1))
        })
        .collect();
    let fists_of = |took: &[Taken], by: SimId| {
        !took.is_empty()
            && took
                .iter()
                .all(|(_, from, weapon)| *from == Some(by) && *weapon == Some(Delivery::Unarmed))
    };
    vec![
        (
            "player_punches_in_turn",
            check(
                alternate(player),
                format!("the player's punches {player:?}"),
            ),
        ),
        (
            "punches_paced_by_their_chain",
            check(
                !off_pace.is_empty()
                    && off_pace.iter().all(|ms| *ms < STEP_MS)
                    && finishers == player.len() / chain,
                format!(
                    "{off_pace:?} ms off pace, {finishers} finishers in {}",
                    player.len()
                ),
            ),
        ),
        (
            "on_the_punch_strike",
            check(
                !into.is_empty()
                    && into.len() == foe_took.len()
                    && into.iter().all(|ms| *ms < STEP_MS),
                format!("{into:?} ms past the punches' strikes"),
            ),
        ),
        (
            "punched_to_death",
            check(
                seen.died.is_some() && fists_of(foe_took, player_id),
                format!("dead at {:?}, blows {foe_took:?}", seen.died),
            ),
        ),
        (
            "foe_punches_back",
            check(
                fists_of(player_took, foe_id) && alternate(foe),
                format!("blows {player_took:?}, punches {foe:?}"),
            ),
        ),
        (
            "same_every_run",
            check(
                again.as_ref().is_ok_and(|hash| *hash == seen.last.hash()),
                format!("{again:?}"),
            ),
        ),
        ("punch_reaches_a_bulky_body", bulky_punch()),
    ]
}

/// A player holding a stun baton, not attacking, whose weapon timer rises as
/// a grenade's throw raises it (800 ms, `firing`), with a foe in reach: no
/// baton blow lands, for no swing began.
fn baton_timer_alone() -> Result<String, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::HOSTILE_1;

    let foe = creature(
        "bystander",
        -2.5,
        crate::determinism::TURN_DEGREES + 180.0,
        Sheet {
            faction: HOSTILE_1,
            max_hp: 200,
            ..Sheet::commoner()
        },
        &[],
    );
    let (mut world, [player_id, foe_id]) = facing_off_holding(foe, 0.8, true, Some(stun_baton()))?;
    let hp = |world: &mut super::super::SimWorld, who: SimId| {
        world
            .snapshot()
            .get(who)
            .and_then(|e| e.fighter)
            .map(|f| f.hp)
    };
    let before = hp(&mut world, foe_id);
    let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
    for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
        if id.0 == player_id {
            fighting.0.weapon_wait_ms = 800;
        }
    }
    for tick in 1..=150 {
        crate::step(
            &mut world,
            tick,
            &crate::TickInput::default(),
            STEP_MS as u32,
            StepReason::Authority,
        );
    }
    let after = hp(&mut world, foe_id);
    crate::probe::check(
        before.is_some() && before == after,
        format!("the foe's hit points {before:?} then {after:?}"),
    )
}

/// A plain stun baton (`baseitems.2da` row 1): 1d6 bludgeoning.
fn stun_baton() -> Weapon {
    use crate::combat::sheet::feats::PROFICIENCY_MELEE;
    Weapon::plain(
        1,
        1,
        6,
        (1, 2),
        damage_types::BLUDGEONING,
        [PROFICIENCY_MELEE; 3],
    )
}

/// The checks of a brawl with stun batons (see `fist_probes`): the player,
/// attack held, swings KOTOR's two baton swings in turn, each starting
/// `BatonSwing::interval_ms` after the last, each hitting at its swing's hit
/// moment, paced by that interval, never a punch on the torso; the foe
/// swings back the same way; two runs end the same. For the approved test
/// `baton_swings`.
pub fn baton_probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    // The foe lasts long enough to swing back several times (at 20 hit
    // points the player's swings, four a round, fell it in about three
    // seconds).
    let brawled = || brawl_holding(Some(stun_baton()), 60);
    let seen = match brawled() {
        Ok(seen) => seen,
        Err(why) => return vec![("baton_brawl_scenario", Err(why))],
    };
    let again = brawled().map(|again| again.last.hash());
    let [player, foe] = &seen.thrown;
    let [player_chains, foe_chains] = &seen.chains;
    let [player_took, foe_took] = &seen.taken;
    let [player_id, foe_id] = seen.ids;
    // The swing each attack began with: the chain before it.
    let swings = |chains: &[u8]| -> Vec<BatonSwing> {
        chains.iter().map(|after| baton_swing(after ^ 1)).collect()
    };
    let in_turn = |chains: &[u8]| {
        let clips: Vec<&str> = swings(chains).iter().map(|swing| swing.clip).collect();
        clips.len() >= 3
            && clips
                .iter()
                .enumerate()
                .all(|(n, clip)| *clip == ["g1a1", "g1a2"][n % 2])
    };
    // Each swing begins its interval after the last, to the step (the timer
    // carries its overrun, so the steps never add up).
    let paced = |thrown: &[(u64, Anim)], chains: &[u8]| {
        let swung = swings(chains);
        let first = thrown.first().map_or(0, |(at, _)| *at);
        let mut due = first;
        thrown.len() >= 3
            && thrown.iter().zip(&swung).all(|((at, _), swing)| {
                let on_time = at.abs_diff(due) < STEP_MS;
                due += u64::from(swing.interval_ms);
                on_time
            })
    };
    // How long after its swing's hit moment each blow on the foe landed.
    let late: Vec<i64> = foe_took
        .iter()
        .filter_map(|(hit, ..)| {
            let at = player.iter().rposition(|(begun, _)| begun < hit)?;
            let swing = baton_swing(player_chains[at] ^ 1);
            Some(*hit as i64 - player[at].0 as i64 - i64::from(swing.hit_ms))
        })
        .collect();
    let batons_of = |took: &[Taken], by: SimId| {
        !took.is_empty()
            && took
                .iter()
                .all(|(_, from, weapon)| *from == Some(by) && *weapon == Some(Delivery::Baton))
    };
    let punched = |thrown: &[(u64, Anim)]| {
        thrown
            .iter()
            .any(|(_, anim)| matches!(anim, Anim::BOTH_MELEE1 | Anim::BOTH_MELEE2))
    };
    vec![
        (
            "baton_swings_in_turn",
            check(in_turn(player_chains), format!("chains {player_chains:?}")),
        ),
        (
            "baton_swing_interval",
            check(
                paced(player, player_chains),
                format!("swings began at {player:?}"),
            ),
        ),
        (
            "baton_hits_at_clip_hit",
            check(
                !late.is_empty()
                    && late.len() == foe_took.len()
                    && late.iter().all(|ms| ms.unsigned_abs() < STEP_MS),
                format!("{late:?} ms past the swings' hit moments"),
            ),
        ),
        (
            "baton_torso_not_punching",
            check(
                !punched(player) && !punched(foe),
                format!("torsos {player:?} and {foe:?}"),
            ),
        ),
        (
            "foe_swings_baton_back",
            check(
                batons_of(player_took, foe_id)
                    && batons_of(foe_took, player_id)
                    && in_turn(foe_chains),
                format!("blows {player_took:?}, chains {foe_chains:?}"),
            ),
        ),
        ("no_baton_hit_without_swing", baton_timer_alone()),
        (
            "baton_same_every_run",
            check(
                again.as_ref().is_ok_and(|hash| *hash == seen.last.hash()),
                format!("{again:?}"),
            ),
        ),
    ]
}

/// How long the player strikes at a creature in `struck_at`: 1500 steps of
/// 8 ms, which is four of its punches.
const STRUCK_STEPS: u64 = 1500;

/// What the player's blows on a creature did: the ticks of the blows it
/// met, whether it lost hit points, when it was first in combat, and how
/// often its end-of-round script ran.
struct Struck {
    blows: std::collections::BTreeSet<u64>,
    hurt: bool,
    in_combat_at: Option<u64>,
    rounds: usize,
}

/// The player, bare-handed, holding attack at a bare-handed creature of
/// `faction` 1 m away on the proving ground, within a punch's reach (the
/// creature's mind is the probe's scripts, so it never steps in). The
/// creature's end-of-round script says "round".
fn struck_at(faction: u8) -> Result<Struck, String> {
    use crate::combat::Sheet;
    use crate::notice::Notice;

    let target = creature(
        "struck",
        -2.5,
        crate::determinism::TURN_DEGREES + 180.0,
        Sheet {
            faction,
            max_hp: 200,
            ..Sheet::commoner()
        },
        &[("ScriptEndRound", "probe_round")],
    );
    let (mut world, ids) = facing_off(target, 1.0, true)?;
    let [player_id, target_id] = ids;
    let fight = |snapshot: &crate::Snapshot| {
        snapshot
            .get(target_id)
            .and_then(|entity| entity.fighter)
            .ok_or("the creature has no fight")
    };
    let mut last = world.snapshot();
    let full = fight(&last)?.hp;
    let mut struck = Struck {
        blows: Default::default(),
        hurt: false,
        in_combat_at: None,
        rounds: 0,
    };
    for tick in 1..=STRUCK_STEPS {
        let at = ids.map(|id| last.get(id).map(|entity| entity.position));
        last = attack_step(&mut world, tick, at);
        let fighter = fight(&last)?;
        let by_player = fighter.newest().filter(|event| event.by == Some(player_id));
        struck.blows.extend(by_player.map(|event| event.tick));
        struck.hurt |= fighter.hp < full;
        if fighter.in_combat(last.time_ms) {
            struck.in_combat_at.get_or_insert(last.time_ms);
        }
        let round = Notice::Said("round".into());
        struck.rounds += world
            .take_notices()
            .iter()
            .filter(|(_, notice)| *notice == round)
            .count();
    }
    Ok(struck)
}

/// The checks of the player's blows on a creature that is not its foe
/// (issue #341), on the proving ground. The player, bare-handed, holds
/// attack at a neutral creature for 12 s. Its punches meet the creature,
/// which loses no hit points, is never in combat, and never runs its
/// end-of-round script. A foe struck the same way is in combat and its
/// end-of-round script runs. For the approved test `blows_on_a_bystander`.
pub fn bystander_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::combat::sheet::factions::{HOSTILE_1, NEUTRAL};
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let (neutral, foe) = match (struck_at(NEUTRAL), struck_at(HOSTILE_1)) {
        (Ok(neutral), Ok(foe)) => (neutral, foe),
        (Err(why), _) | (_, Err(why)) => return vec![("bystander_scenario", Err(why))],
    };
    let told = |struck: &Struck| {
        format!(
            "{} blows met, hurt {}, in combat at {:?} ms, {} rounds",
            struck.blows.len(),
            struck.hurt,
            struck.in_combat_at,
            struck.rounds
        )
    };
    vec![
        (
            "bystander_met_unharmed",
            check(neutral.blows.len() >= 2 && !neutral.hurt, told(&neutral)),
        ),
        (
            "bystander_out_of_combat",
            check(
                neutral.in_combat_at.is_none() && neutral.rounds == 0,
                told(&neutral),
            ),
        ),
        (
            "foe_in_combat",
            check(
                foe.blows.len() >= 2 && foe.in_combat_at.is_some() && foe.rounds >= 1,
                told(&foe),
            ),
        ),
    ]
}

/// A body met where its model is drawn (`module::Bulk`), wider than a
/// humanoid's and its middle 1.3 m before its origin, as a boma's: the
/// player, bare-handed, standing against its round (where a walk up to it
/// stops) and punching at its middle, lands its blows (`met_round`), though
/// its origin lies past a punch's reach (`player_punch_reach_m`).
fn bulky_punch() -> Result<String, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};
    use crate::module::{Body, Bulk};
    use crate::{StepReason, TickInput};

    let bulk = Bulk {
        min: [-1.0, 0.3, 0.0],
        max: [1.0, 2.3, 1.2],
    };
    let foe = crate::module::ObjectData {
        body: Some(Body {
            appearance: 0,
            size: 3,
            movement: 0,
            walk_mps: 0.0,
            run_mps: 0.0,
            head_arc_h: 0.0,
            bag: 0,
            destroy_ms: 0,
            fade_ms: None,
            bulk: Some(bulk),
        }),
        ..creature(
            "boma",
            -2.5,
            crate::determinism::TURN_DEGREES + 180.0,
            Sheet {
                faction: HOSTILE_1,
                max_hp: 500,
                ..Sheet::commoner()
            },
            &[],
        )
    };
    let player_sheet = Sheet {
        max_hp: 200,
        weapons: [None; 2],
        ..Sheet::dev_soldier()
    };
    let (mut world, foe_at) = world_with(vec![foe], [PLAYER, HOSTILE_1], false, player_sheet)?;
    let first = world.snapshot();
    let foe = first
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == foe_at))
        .ok_or("no foe")?;
    let (foe_id, foe_ps) = (foe.id, foe.player.ok_or("the foe has no body")?);
    let player_id = first
        .body(crate::Seat(0))
        .map(|body| body.id)
        .ok_or("no player")?;
    // Against its round, on the side its body reaches out to.
    let ([cx, cy], wider) = met_round(foe_id, &foe_ps, Some(&bulk));
    let mut out = [cx - foe_ps.origin[0], cy - foe_ps.origin[1], 0.0];
    math::normalize(&mut out);
    let touch = (wider + 2.0 * motion::HALF_WIDTH) * 1.02;
    let at = [cx + out[0] * touch, cy + out[1] * touch, foe_ps.origin[2]];
    let yaw = math::atan2_deg(-out[1], -out[0]);
    let mut players = world.world.query::<(&Id, &mut Player)>();
    for (id, mut player) in players.iter_mut(&mut world.world) {
        if id.0 == player_id {
            player.0.origin = at;
            player.0.view_offset = [0; 3];
            player.0.view = [0.0, yaw, 0.0];
        }
    }
    // Held where it stands (stunned, as Fear holds), so it never steps in.
    let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
    for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
        if id.0 == foe_id {
            fighting.0.force.stunned_until = u64::MAX;
        }
    }
    let to_origin = math::flat_length(math::sub(foe_ps.origin, at)) * UNIT;
    let mut blows = 0;
    let mut hp = foe.fighter.map_or(0, |f| f.hp);
    for tick in 1..=steps_of(4 * ROUND_MS) {
        let mut input = TickInput::default();
        input.insert(
            crate::Seat(0),
            crate::Command {
                angles: crate::moves::view_angles(0.0, yaw),
                buttons: buttons::ATTACK,
                ..crate::Command::default()
            },
        );
        let snapshot = crate::step(
            &mut world,
            tick,
            &input,
            STEP_MS as u32,
            StepReason::Authority,
        );
        let now = snapshot
            .get(foe_id)
            .and_then(|e| e.fighter)
            .map_or(hp, |f| f.hp);
        if now < hp {
            blows += 1;
        }
        hp = now;
    }
    let reach = player_punch_reach_m();
    let detail = format!(
        "{blows} blows in four rounds, standing {to_origin:.2} m from its origin (a punch reaches \
         {reach:.2} m), {:.2} m from its body as met",
        player_punch_apart_m(at, &foe_ps, Some(&bulk))
    );
    if blows > 0 && to_origin > reach {
        Ok(detail)
    } else {
        Err(detail)
    }
}

/// How many steps of `STEP_MS` last `ms`.
fn steps_of(ms: u64) -> u64 {
    ms / STEP_MS
}

/// How long the sheathing run lasts: 2700 steps of 8 ms.
const SHEATH_STEPS: u64 = 2700;

/// The sheathing run's presses of attack (sim ms, from and to): a click
/// draws (the first during the 8 s rule's put-away), the last, held, draws
/// and swings.
const CLICKS: [(u64, u64); 3] = [(1000, 1100), (10_000, 10_100), (15_000, 16_000)];

/// When the sheathing run's player holsters: idle, its 8 s still running,
/// then mid-swing; and when it takes its left hand's weapon (a blaster)
/// out (sim ms).
const HOLSTER_MS: [u64; 2] = [14_000, 16_400];
const HAND_MS: u64 = 20_000;

/// What the player presses in the sheathing run at `ms`.
fn sheath_input(ms: u64, yaw: f32) -> crate::TickInput {
    let attack = CLICKS.iter().any(|(from, to)| (*from..*to).contains(&ms));
    let mut input = crate::TickInput::default();
    input.insert(
        crate::Seat(0),
        crate::Command {
            angles: crate::moves::view_angles(0.0, yaw),
            buttons: if attack { buttons::ATTACK } else { 0 },
            weapon: u8::from(ms >= HAND_MS),
            ..crate::Command::default()
        },
    );
    if HOLSTER_MS.contains(&ms) {
        input.act(crate::Seat(0), crate::action::Action::Holster);
    }
    input
}

/// A step of the sheathing run: its time, a fighter's sheath, its saber lit,
/// and its saber move.
type SheathStep = (u64, Sheath, bool, SaberMove);

/// A move that swings: not ready, nor a draw or put-away flourish.
fn swings(saber_move: SaberMove) -> bool {
    !matches!(
        saber_move,
        SaberMove::READY | SaberMove::NONE | SaberMove::DRAW | SaberMove::PUTAWAY
    )
}

/// What the sheathing run saw, the player's steps and the scripted Jedi's,
/// and the last snapshot.
struct Sheathing {
    player: Vec<SheathStep>,
    held: Vec<SheathStep>,
    last: crate::Snapshot,
}

/// The player, a Jedi with its saber in hand, alone on the proving ground
/// beside a neutral Jedi whose spawn script holds its saber lit
/// (`SetLightsaberPowered` with the override), pressing `sheath_input`.
fn sheathing() -> Result<Sheathing, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::{HOSTILE_1, NEUTRAL, PLAYER};

    let jedi = creature(
        "held",
        4.0,
        crate::determinism::TURN_DEGREES,
        Sheet {
            faction: NEUTRAL,
            ..Sheet::dev_jedi()
        },
        &[("ScriptSpawn", "probe_saber_held")],
    );
    let (mut world, jedi_at) =
        world_with(vec![jedi], [PLAYER, HOSTILE_1], true, Sheet::dev_jedi())?;
    let first = world.snapshot();
    let jedi_id = first
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == jedi_at))
        .map(|entity| entity.id)
        .ok_or("no Jedi")?;
    let player_id = first
        .body(crate::Seat(0))
        .map(|body| body.id)
        .ok_or("no player")?;
    let mut seen = Sheathing {
        player: Vec::new(),
        held: Vec::new(),
        last: first,
    };
    for tick in 1..=SHEATH_STEPS {
        let input = sheath_input(seen.last.time_ms, crate::determinism::TURN_DEGREES);
        seen.last = crate::step(
            &mut world,
            tick,
            &input,
            STEP_MS as u32,
            crate::StepReason::Authority,
        );
        for (id, into) in [(player_id, &mut seen.player), (jedi_id, &mut seen.held)] {
            let fighter = seen
                .last
                .get(id)
                .and_then(|entity| entity.fighter)
                .ok_or(format!("{id:?} gone at {}", seen.last.time_ms))?;
            into.push((
                seen.last.time_ms,
                fighter.sheath,
                fighter.saber.on,
                fighter.saber.current_move,
            ));
        }
    }
    Ok(seen)
}

/// A hostile Jedi's charge: when its saber lit, how far from the player
/// against where it started, and whether it swung then.
struct Charge {
    lit_at: Option<(f32, bool)>,
    start: f32,
}

/// A Jedi of a faction at war with the player 3 m from it on the proving
/// ground, its saber unlit (no scripts: its mind picks the player and
/// closes in), the player standing still with a blaster.
fn charge() -> Result<Charge, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};

    let foe = creature(
        "charger",
        -1.0,
        crate::determinism::TURN_DEGREES + 180.0,
        Sheet {
            faction: HOSTILE_1,
            ..Sheet::dev_jedi()
        },
        &[],
    );
    let (mut world, foe_at) = world_with(
        vec![foe],
        [PLAYER, HOSTILE_1],
        false,
        crate::combat::Sheet::dev_soldier(),
    )?;
    let first = world.snapshot();
    let foe_id = first
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == foe_at))
        .map(|entity| entity.id)
        .ok_or("no foe")?;
    let player_id = first
        .body(crate::Seat(0))
        .map(|body| body.id)
        .ok_or("no player")?;
    // The player on the foe's floor, 3 m back along the ground's x, where
    // the brawl's player stands (the ground hides it from farther along).
    let back = math::sub(
        crate::determinism::ground_point(0.0, 0.0, 0.0),
        crate::determinism::ground_point(3.0, 0.0, 0.0),
    );
    let mut players = world.world.query::<(&Id, &mut Player)>();
    let foe_origin = players
        .iter(&world.world)
        .find(|(id, _)| id.0 == foe_id)
        .map(|(_, player)| player.0.origin)
        .ok_or("the foe has no body")?;
    for (id, mut player) in players.iter_mut(&mut world.world) {
        if id.0 == player_id {
            player.0.origin = math::mad(foe_origin, 1.0 / UNIT, back);
        }
    }
    let mut last = world.snapshot();
    let apart = |snapshot: &crate::Snapshot| -> Option<f32> {
        let at = |id| snapshot.get(id).map(|entity| entity.position);
        Some(math::length(math::sub(at(foe_id)?, at(player_id)?)))
    };
    let start = apart(&last).ok_or("no bodies")?;
    for tick in 1..=STEPS {
        let mut input = crate::TickInput::default();
        input.insert(crate::Seat(0), crate::Command::default());
        last = crate::step(
            &mut world,
            tick,
            &input,
            STEP_MS as u32,
            crate::StepReason::Authority,
        );
        let fighter = last
            .get(foe_id)
            .and_then(|entity| entity.fighter)
            .ok_or("the foe is gone")?;
        if fighter.saber.on {
            return Ok(Charge {
                lit_at: apart(&last).map(|apart| (apart, swings(fighter.saber.current_move))),
                start,
            });
        }
    }
    Ok(Charge {
        lit_at: None,
        start,
    })
}

/// When a gun's first bolt left (sim ms): the player alone on the proving
/// ground with a blaster (base item 12), away as the game has it out of a
/// fight, holding attack from `GUN_PRESS_MS`.
fn first_bolt() -> Result<Option<u64>, String> {
    use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};
    let (mut world, _) = world_with(
        Vec::new(),
        [PLAYER, HOSTILE_1],
        false,
        crate::combat::Sheet::dev_soldier(),
    )?;
    for tick in 1..=GUN_STEPS {
        let now = tick * STEP_MS;
        let mut input = crate::TickInput::default();
        input.insert(
            crate::Seat(0),
            crate::Command {
                buttons: if now >= GUN_PRESS_MS {
                    buttons::ATTACK
                } else {
                    0
                },
                ..crate::Command::default()
            },
        );
        let snapshot = crate::step(
            &mut world,
            tick,
            &input,
            STEP_MS as u32,
            crate::StepReason::Authority,
        );
        if snapshot
            .entities
            .iter()
            .any(|entity| entity.kind == crate::Kind::Missile)
        {
            return Ok(Some(snapshot.time_ms));
        }
    }
    Ok(None)
}

/// The blade-taken runs: the click that lights the saber, when the holster
/// key starts its put-away flourish, how long they run (steps).
const TAKEN_CLICK: (u64, u64) = (1000, 1100);
const TAKEN_HOLSTER_MS: u64 = 3000;
const TAKEN_STEPS: u64 = 1500;

/// The player, a Jedi alone on the proving ground, lights its saber with a
/// click; when `holstered`, the holster key starts the put-away flourish
/// at `TAKEN_HOLSTER_MS`. A step later its blades are taken from its hands
/// as a script's `ActionUnequipItem` takes them (its sheet replaced, as
/// `Change::Sheet` does). Each step after: its time, sheath, saber lit,
/// saber move; and whether its weapon is away at the end.
fn blade_taken(holstered: bool) -> Result<(Vec<SheathStep>, bool), String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};

    let (mut world, _) = world_with(Vec::new(), [PLAYER, HOSTILE_1], false, Sheet::dev_jedi())?;
    let player_id = world
        .snapshot()
        .body(crate::Seat(0))
        .map(|body| body.id)
        .ok_or("no player")?;
    let take_ms = TAKEN_HOLSTER_MS + STEP_MS;
    let mut steps = Vec::new();
    let mut away = false;
    for tick in 1..=TAKEN_STEPS {
        let now = (tick - 1) * STEP_MS;
        if now == take_ms {
            let mut sheets = world.world.query::<(&Id, &mut PlayerSheet)>();
            for (id, mut sheet) in sheets.iter_mut(&mut world.world) {
                if id.0 == player_id {
                    sheet.0.weapons = [None, None];
                }
            }
        }
        let mut input = crate::TickInput::default();
        input.insert(
            crate::Seat(0),
            crate::Command {
                buttons: if (TAKEN_CLICK.0..TAKEN_CLICK.1).contains(&now) {
                    buttons::ATTACK
                } else {
                    0
                },
                ..crate::Command::default()
            },
        );
        if holstered && now == TAKEN_HOLSTER_MS {
            input.act(crate::Seat(0), crate::action::Action::Holster);
        }
        let snapshot = crate::step(
            &mut world,
            tick,
            &input,
            STEP_MS as u32,
            crate::StepReason::Authority,
        );
        let fighter = snapshot
            .get(player_id)
            .and_then(|entity| entity.fighter)
            .ok_or("the player has no fight")?;
        if snapshot.time_ms > take_ms {
            steps.push((
                snapshot.time_ms,
                fighter.sheath,
                fighter.saber.on,
                fighter.saber.current_move,
            ));
        }
        away = fighter.weapon_away(snapshot.time_ms);
    }
    Ok((steps, away))
}

/// A blade taken from the hand some other way than a change of hands (a
/// script's `ActionUnequipItem`: K1's Duros after the Taris raid): taken
/// in its put-away flourish, the flourish ends with it; taken lit, it goes
/// out; either way, a second on, nothing is lit or under way, and once its
/// 8 s are out its weapon is away (`weapons::armed`: not held).
pub fn blade_taken_probes() -> Vec<(&'static str, Result<String, String>)> {
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let settled = |steps: &[SheathStep]| {
        let after = steps.first().map_or(0, |step| step.0) + 1000;
        steps
            .iter()
            .filter(|step| step.0 >= after)
            .all(|&(_, _, on, saber_move)| {
                !on && matches!(saber_move, SaberMove::READY | SaberMove::NONE)
            })
    };
    [("taken_in_its_put_away", true), ("taken_lit", false)]
        .into_iter()
        .map(|(name, holstered)| {
            let result = match blade_taken(holstered) {
                Ok((steps, away)) => check(
                    settled(&steps) && away && !steps.is_empty(),
                    format!(
                        "first {:?}, last {:?}, away at the end {away}",
                        steps.first(),
                        steps.last()
                    ),
                ),
                Err(why) => Err(why),
            };
            (name, result)
        })
        .collect()
}

/// When the gun run's attack is pressed, and how long it runs (steps).
const GUN_PRESS_MS: u64 = 1000;
const GUN_STEPS: u64 = 250;

/// The checks of putting weapons away (docs/COMBAT.md, "Weapons out and
/// away"), on the proving ground: a saber a click lit stays lit 8 s after
/// the click (`COMBAT_MS`) and goes out; the holster key puts it out at
/// once, though its 8 s still run, and mid-swing as the swing ends; an
/// attack lights it again; a weapon taken out is out whatever held the
/// last; a saber a script holds lit stays lit long past 8 s; a foe's
/// saber is lit once it spots the player, out of a swing's reach; a gun
/// away is raised before its first bolt; the action's
/// bytes read back; two runs end the same. For the approved test
/// `holster_weapon`.
pub fn sheath_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::action::Action;
    let check = |ok: bool, what: String| if ok { Ok(what) } else { Err(what) };
    let seen = match sheathing() {
        Ok(seen) => seen,
        Err(why) => return vec![("sheath_scenario", Err(why))],
    };
    let again = sheathing().map(|again| again.last.hash());
    let player = &seen.player;
    // When the saber lit and went out, from step to step.
    let turned = |on: bool| -> Vec<u64> {
        player
            .windows(2)
            .filter(|pair| pair[0].2 != on && pair[1].2 == on)
            .map(|pair| pair[1].0)
            .collect()
    };
    let (lit, out) = (turned(true), turned(false));
    let lit_in = |(from, to): (u64, u64)| lit.iter().any(|ms| (from..=to).contains(ms));
    let out_in = |from: u64, to: u64| out.iter().copied().find(|ms| (from..=to).contains(ms));
    let at = |ms: u64| player.iter().find(|(time, ..)| *time >= ms).copied();
    let [idle, mid_swing] = HOLSTER_MS;
    let first_off = CLICKS[0].1 + COMBAT_MS;
    let swing_ends = player
        .iter()
        .find(|(ms, .., saber_move)| *ms > mid_swing && !swings(*saber_move))
        .map(|(ms, ..)| *ms);
    let held_long = seen
        .held
        .iter()
        .filter(|(ms, ..)| *ms > COMBAT_MS + 2000)
        .all(|(_, sheath, on, _)| *on && *sheath == Sheath::Lit);
    let bytes = Action::from_bytes(&Action::Holster.to_bytes());
    let charge = charge();
    let bolt = first_bolt();
    let mut rows = vec![
        (
            "lit_by_a_click",
            check(
                CLICKS.iter().all(|click| lit_in(*click)),
                format!("lit at {lit:?}"),
            ),
        ),
        (
            "out_8_s_after_the_click",
            check(
                out_in(CLICKS[0].0, first_off + 2 * STEP_MS).is_some_and(|ms| ms >= first_off),
                format!("out at {out:?}, 8 s after the click at {first_off}"),
            ),
        ),
        (
            "holstered_at_once",
            check(
                out_in(idle, idle + STEP_MS).is_some()
                    && at(idle + STEP_MS)
                        .is_some_and(|(_, sheath, on, _)| sheath == Sheath::Holstered && !on),
                format!("out at {out:?}, then {:?}", at(idle + STEP_MS)),
            ),
        ),
        (
            "flourishes",
            check(
                at(idle + STEP_MS).is_some_and(|step| step.3 == SaberMove::PUTAWAY)
                    && at(CLICKS[1].0 + STEP_MS).is_some_and(|step| step.3 == SaberMove::DRAW),
                format!(
                    "holstered {:?}, clicked {:?}",
                    at(idle + STEP_MS),
                    at(CLICKS[1].0 + STEP_MS)
                ),
            ),
        ),
        (
            "an_attack_draws_it",
            check(
                at(CLICKS[2].1).is_some_and(|(_, sheath, on, _)| sheath == Sheath::Fight && on),
                format!("{:?}", at(CLICKS[2].1)),
            ),
        ),
        (
            "mid_swing_as_the_swing_ends",
            check(
                at(mid_swing + STEP_MS).is_some_and(|(_, sheath, on, saber_move)| {
                    sheath == Sheath::Holstering && on && swings(saber_move)
                }) && swing_ends.is_some_and(|ends| out_in(ends, ends + STEP_MS).is_some()),
                format!(
                    "{:?}, the swing over at {swing_ends:?}, out at {out:?}",
                    at(mid_swing + STEP_MS)
                ),
            ),
        ),
        (
            "a_weapon_taken_out_is_out",
            check(
                at(HAND_MS + 1000).is_some_and(|(_, sheath, ..)| sheath == Sheath::Fight),
                format!("the left hand out {:?}", at(HAND_MS + 1000)),
            ),
        ),
        (
            "a_script_holds_it_lit",
            check(
                held_long && seen.held.last().is_some_and(|(ms, ..)| *ms > COMBAT_MS * 2),
                format!("the held Jedi's last {:?}", seen.held.last()),
            ),
        ),
        (
            "a_foe_comes_lit",
            match charge {
                Ok(Charge {
                    lit_at: Some((apart, false)),
                    start,
                }) if apart > crate::combat::mind::STRIKE * UNIT => Ok(format!(
                    "lit {apart:.2} m from the player of {start:.2}, out of a swing's reach"
                )),
                other => Err(format!(
                    "{:?}",
                    other.map(|charge| (charge.lit_at, charge.start))
                )),
            },
        ),
        (
            "a_gun_rises_before_it_fires",
            check(
                bolt.as_ref()
                    .is_ok_and(|bolt| bolt.is_some_and(|ms| ms + STEP_MS >= GUN_PRESS_MS + 250)),
                format!("the first bolt at {bolt:?}, attack from {GUN_PRESS_MS}"),
            ),
        ),
        (
            "action_bytes",
            check(bytes == Ok(Action::Holster), format!("{bytes:?}")),
        ),
        (
            "same_every_run",
            check(
                again.as_ref().is_ok_and(|hash| *hash == seen.last.hash()),
                format!("{again:?}"),
            ),
        ),
    ];
    rows.extend(draw_probes());
    rows.push(("draws_never_slide", draws_never_slide()));
    rows
}

/// When the draw runs' player presses the draw or holster key, how long
/// after it the weapon is looked at (past the 8 s rule twice), and when the
/// runs that put it away press the key again (sim ms).
const DRAW_MS: u64 = 1000;
const DRAWN_FOR_MS: u64 = 20_000;
const PUT_AWAY_MS: u64 = 23_000;
/// How long a run goes on after its last press before it is looked at.
const SETTLE_MS: u64 = 2000;

/// What a draw run saw of the player on one step.
#[derive(Debug, Clone, Copy)]
struct Drawing {
    ms: u64,
    sheath: Sheath,
    /// The blade in hand is out (`SaberState::on`).
    on: bool,
    /// `Fighter::weapon_away`.
    away: bool,
    stealth: bool,
    legs: crate::motion::Anim,
    torso: crate::motion::Anim,
}

/// A draw run: each step's `Drawing` and the last snapshot.
struct DrawRun {
    steps: Vec<Drawing>,
    last: crate::Snapshot,
}

impl DrawRun {
    /// The first step at or after `ms`.
    fn at(&self, ms: u64) -> Option<Drawing> {
        self.steps.iter().find(|step| step.ms >= ms).copied()
    }
}

/// Seat 0 presses the draw or holster key in the next step.
fn draw_key() -> crate::TickInput {
    let mut input = crate::TickInput::default();
    input.insert(crate::Seat(0), crate::Command::default());
    input.act(crate::Seat(0), crate::action::Action::Holster);
    input
}

/// The player alone on the proving ground, a sneak (`covert::probes::sneak`)
/// holding `armed` in its right hand, in Stealth Mode when `stealth`, in the
/// player restrict mode when `restricted`, pressing the draw or holster key
/// at each of `presses` (sim ms) and standing still until `until`.
fn draw_run(
    armed: Armed,
    flags: (bool, bool),
    presses: &[u64],
    until: u64,
) -> Result<DrawRun, String> {
    let still = |_| crate::Command::default();
    draw_run_with([armed.weapon(), None], flags, presses, until, still)
}

/// `draw_run` with `weapons` in the player's hands and `keys` pressed at each
/// moment (sim ms).
fn draw_run_with(
    weapons: [Option<Weapon>; 2],
    (stealth, restricted): (bool, bool),
    presses: &[u64],
    until: u64,
    keys: impl Fn(u64) -> crate::Command,
) -> Result<DrawRun, String> {
    use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};
    let mut sheet = super::super::covert::probes::sneak(8, true);
    sheet.weapons = weapons;
    let (mut world, _) = world_with(Vec::new(), [PLAYER, HOSTILE_1], false, sheet)?;
    let player_id = world
        .snapshot()
        .body(crate::Seat(0))
        .map(|body| body.id)
        .ok_or("no player")?;
    if restricted {
        let mut state = world.script_state().clone();
        state.party.restrict = true;
        world.set_script_state(state);
    }
    super::super::drivers::probes::poke(&mut world, player_id, |fighter, _| {
        fighter.covert.stealth = stealth;
    });
    let mut run = DrawRun {
        steps: Vec::new(),
        last: world.snapshot(),
    };
    for tick in 1..=until / STEP_MS {
        let now = run.last.time_ms;
        let mut input = crate::TickInput::default();
        input.insert(crate::Seat(0), keys(now));
        if presses.contains(&now) {
            input.act(crate::Seat(0), crate::action::Action::Holster);
        }
        run.last = crate::step(
            &mut world,
            tick,
            &input,
            STEP_MS as u32,
            crate::StepReason::Authority,
        );
        let entity = run.last.get(player_id).ok_or("the player is gone")?;
        let fighter = entity.fighter.ok_or("the player has no fight")?;
        let ps = entity.player.ok_or("the player has no body")?;
        run.steps.push(Drawing {
            ms: run.last.time_ms,
            sheath: fighter.sheath,
            on: fighter.saber.on,
            away: fighter.weapon_away(run.last.time_ms),
            stealth: fighter.covert.stealth,
            legs: ps.legs.anim,
            torso: ps.torso.anim,
        });
    }
    Ok(run)
}

/// Whether `step` holds `armed` in hand by the player's draw: its sheath
/// `Sheath::Drawn`, its weapon not away, and a blade out.
fn drawn_in_hand(armed: Armed, step: Option<Drawing>) -> bool {
    step.is_some_and(|step| {
        step.sheath == Sheath::Drawn && !step.away && (armed == Armed::Blaster || step.on)
    })
}

/// Whether `step` has its weapon put away by the player.
fn put_away(step: Option<Drawing>) -> bool {
    step.is_some_and(|step| step.sheath == Sheath::Holstered && step.away && !step.on)
}

/// The draw or holster key (`Action::Holster`): a lightsaber, a vibroblade
/// and a blaster put away are drawn by a press and still out 20 s later,
/// past the 8 s rule; a second press puts each away. A gun drawn so is
/// raised as an attack raises it. In the player restrict mode the key
/// draws nothing. In Stealth Mode the key draws the weapon and Stealth Mode
/// holds. A snapshot with a drawn weapon reads back (`Sheath::Drawn` is
/// byte 4). The first seat's key draws the weapon of the companion leading
/// the party, not its own character's.
pub fn draw_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::probe::{check, failed};
    let looked = DRAW_MS + DRAWN_FOR_MS;
    let mut rows: Vec<(&'static str, Result<String, String>)> = Vec::new();
    for (armed, out, again) in [
        (
            Armed::Saber,
            "drawn_saber_stays_out",
            "drawn_saber_put_away",
        ),
        (
            Armed::Vibroblade,
            "drawn_vibroblade_stays_out",
            "drawn_vibroblade_put_away",
        ),
        (
            Armed::Blaster,
            "drawn_blaster_stays_out",
            "drawn_blaster_put_away",
        ),
    ] {
        match draw_run(
            armed,
            (false, false),
            &[DRAW_MS, PUT_AWAY_MS],
            PUT_AWAY_MS + SETTLE_MS,
        ) {
            Ok(run) => {
                let raised = armed != Armed::Blaster
                    || run
                        .at(DRAW_MS + STEP_MS)
                        .is_some_and(|step| step.torso == crate::motion::Anim::TORSO_RAISEWEAP1);
                rows.push((
                    out,
                    check(
                        drawn_in_hand(armed, run.at(looked)) && raised,
                        format!(
                            "after the press {:?}; 20 s later {:?}",
                            run.at(DRAW_MS + STEP_MS),
                            run.at(looked)
                        ),
                    ),
                ));
                let later = run.at(PUT_AWAY_MS + SETTLE_MS);
                rows.push((again, check(put_away(later), format!("{later:?}"))));
            }
            Err(why) => rows.extend(failed([out, again], why)),
        }
    }
    let settled = DRAW_MS + SETTLE_MS;
    // A blaster's run tells whether the key itself draws nothing: a draw
    // that the restrict mode puts away on the same step still plays the
    // gun's raise or put-away clip on the press's step.
    let restricted = [Armed::Saber, Armed::Blaster].map(|armed| {
        draw_run(armed, (false, true), &[DRAW_MS], settled)
            .map(|run| (run.at(DRAW_MS + STEP_MS), run.at(settled)))
    });
    let refused = restricted.iter().all(|run| {
        use crate::motion::Anim;
        run.as_ref().is_ok_and(|(pressed, later)| {
            pressed.is_some_and(|step| {
                step.sheath != Sheath::Drawn
                    && ![Anim::TORSO_RAISEWEAP1, Anim::TORSO_DROPWEAP1].contains(&step.torso)
            }) && later.is_some_and(|step| step.sheath != Sheath::Drawn && step.away)
        })
    });
    rows.push((
        "restricted_cannot_draw",
        check(
            refused,
            format!("the lightsaber, then the blaster, at the press and 2 s later {restricted:?}"),
        ),
    ));
    // A lightsaber drawn in Stealth Mode stays unlit on every step.
    match draw_run(Armed::Saber, (true, false), &[DRAW_MS], settled) {
        Ok(run) => {
            let before = run.at(STEP_MS);
            let after = run.at(settled);
            let held = |step: Option<Drawing>| step.is_some_and(|step| step.stealth);
            let drawn = after.is_some_and(|step| step.sheath == Sheath::Drawn && !step.away);
            let unlit = run.steps.iter().all(|step| !step.on);
            rows.push((
                "draw_in_stealth_mode",
                check(
                    held(before) && held(after) && drawn && unlit,
                    format!("before the press {before:?}; 2 s after {after:?}; unlit {unlit}"),
                ),
            ));
            let decoded = crate::Snapshot::decode(&run.last.encode());
            let kept = decoded.as_ref().is_ok_and(|decoded| *decoded == run.last);
            let sheath = decoded.as_ref().ok().and_then(|decoded| {
                decoded
                    .body(crate::Seat(0))
                    .and_then(|body| body.fighter)
                    .map(|fighter| fighter.sheath)
            });
            rows.push((
                "drawn_snapshot_reads_back",
                check(
                    kept && sheath == Some(Sheath::Drawn) && Sheath::Drawn as u8 == 4,
                    format!(
                        "read back the same {kept}, sheath {sheath:?}, byte {}",
                        Sheath::Drawn as u8
                    ),
                ),
            ));
        }
        Err(why) => rows.extend(failed(
            ["draw_in_stealth_mode", "drawn_snapshot_reads_back"],
            why,
        )),
    }
    match leader_draws() {
        Ok([draws, switched]) => rows.extend([
            ("leader_companion_draws", draws),
            ("switched_companion_puts_it_away", switched),
        ]),
        Err(why) => rows.extend(failed(
            ["leader_companion_draws", "switched_companion_puts_it_away"],
            why,
        )),
    }
    rows
}

/// The second companion leading the party, seat 0 presses the draw or
/// holster key: 2 s later the companion's weapon is drawn by its player
/// and the player's own character's is not. Then the player leads its own
/// character again: 8 s and 2 s after that, the companion, under its AI,
/// has its weapon away and back under the game's rule.
fn leader_draws() -> Result<[Result<String, String>; 2], String> {
    use super::super::drivers::probes::{party_world, run, scripts_of};
    let (mut world, _, [_, led]) = party_world(crate::Guests::Avatars, 1)?;
    scripts_of(&mut world).state.party.leader = Some(1);
    let first = run(&mut world, &[(0, 0)]);
    let own = first
        .own(crate::Seat(0))
        .map(|own| own.id)
        .ok_or("no own character")?;
    let tick = world.tick() + 1;
    crate::step(
        &mut world,
        tick,
        &draw_key(),
        STEP_MS as u32,
        crate::StepReason::Authority,
    );
    let idle = |world: &mut super::super::SimWorld, ms: u64| {
        let mut last = run(world, &[(0, 0)]);
        for _ in 1..ms / STEP_MS {
            last = run(world, &[(0, 0)]);
        }
        last
    };
    let fight = |snapshot: &crate::Snapshot, id| {
        snapshot
            .get(id)
            .and_then(|entity| entity.fighter)
            .map(|fighter| (fighter.sheath, fighter.weapon_away(snapshot.time_ms)))
    };
    let drawn = idle(&mut world, SETTLE_MS);
    let (led_drawn, own_drawn) = (fight(&drawn, led), fight(&drawn, own));
    let draws = crate::probe::check(
        led_drawn == Some((Sheath::Drawn, false))
            && own_drawn.is_some_and(|(sheath, _)| sheath != Sheath::Drawn),
        format!("the leader {led_drawn:?}, the player's own character {own_drawn:?}"),
    );
    scripts_of(&mut world).state.party.leader = None;
    let later = idle(&mut world, COMBAT_MS + SETTLE_MS);
    let led_later = fight(&later, led);
    let switched = crate::probe::check(
        led_later == Some((Sheath::Fight, true)),
        format!("the companion no longer led, 10 s on: {led_later:?}"),
    );
    Ok([draws, switched])
}

/// An off-hand stun baton paired with a main-hand stun baton or melee blade
/// delivers its off-hand `damage::Second` attack on swings (`G1`).
pub fn dual_wield_baton_probes() -> Vec<(&'static str, Result<String, String>)> {
    use crate::combat::Sheet;
    use crate::combat::sheet::feats::PROFICIENCY_MELEE;

    let strong_off_baton = Weapon::plain(
        1,
        20,
        6,
        (1, 2),
        damage_types::BLUDGEONING,
        [PROFICIENCY_MELEE; 3],
    );
    let main_blade = Weapon::plain(
        5,
        1,
        4,
        (1, 2),
        damage_types::SLASHING,
        [PROFICIENCY_MELEE; 3],
    );

    let run_pair = |weapons: [Option<Weapon>; 2]| -> Result<String, String> {
        use crate::combat::sheet::factions::{HOSTILE_1, PLAYER};
        use crate::module::{Placement, Repute};
        use crate::{Guests, WorldConfig};

        let foe = creature(
            "punching_bag",
            -2.5,
            crate::determinism::TURN_DEGREES + 180.0,
            Sheet {
                faction: HOSTILE_1,
                max_hp: 500,
                ..Sheet::commoner()
            },
            &[],
        );
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
        let foe_at = data.placements.len() as u32;
        data.placements.push(Placement::Own(foe));
        data.repute = Repute::at_war([PLAYER, HOSTILE_1]);
        let anims = crate::trace::duels::duel_anims_full()?;
        let level = crate::Level::new("proving_ground", ground.collision().clone(), anims)
            .with_module(data);
        let player_sheet = Sheet {
            max_hp: 200,
            weapons,
            ..Sheet::dev_soldier()
        };
        let mut world = super::super::SimWorld::new(
            WorldConfig {
                seed: 1,
                seats: 1,
                wanderers: 0,
                spawn: [0.0; 3],
                yaw: 0.0,
                sheet: player_sheet,
                guests: Guests::Avatars,
            },
            level,
        )
        .map_err(|error| error.to_string())?;
        let first = world.snapshot();
        let foe_id = first
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, crate::Kind::Object(_, i) if i == foe_at))
            .map(|entity| entity.id)
            .ok_or("no foe")?;
        let player_id = first
            .body(crate::Seat(0))
            .map(|body| body.id)
            .ok_or("no player")?;
        let back = math::sub(
            crate::determinism::ground_point(0.0, 0.0, 0.0),
            crate::determinism::ground_point(1.0, 0.0, 0.0),
        );
        let mut players = world.world.query::<(&Id, &mut Player)>();
        let foe_origin = players
            .iter(&world.world)
            .find(|(id, _)| id.0 == foe_id)
            .map(|(_, player)| player.0.origin)
            .ok_or("the foe has no body")?;
        for (id, mut player) in players.iter_mut(&mut world.world) {
            if id.0 == player_id {
                player.0.origin = math::mad(foe_origin, 1.0 / UNIT, back);
                player.0.view_offset = [0; 3];
                player.0.view = [0.0, crate::determinism::TURN_DEGREES, 0.0];
            }
        }
        let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
        for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
            if id.0 == player_id {
                fighting.0.saber.on = true;
            }
        }
        let hp_and_pos = |snap: &crate::Snapshot| {
            let foe_hp = snap.get(foe_id).and_then(|e| e.fighter).map(|f| f.hp);
            let positions = [
                snap.get(player_id).map(|e| e.position),
                snap.get(foe_id).map(|e| e.position),
            ];
            (foe_hp, positions)
        };
        let mut last = world.snapshot();
        let (mut prev_hp, mut positions) = hp_and_pos(&last);
        let mut max_drop = 0i32;
        for tick in 1..=600u64 {
            last = if tick % 20 == 0 {
                crate::step(
                    &mut world,
                    tick,
                    &crate::TickInput::default(),
                    STEP_MS as u32,
                    crate::StepReason::Authority,
                )
            } else {
                attack_step(&mut world, tick, positions)
            };
            let (hp, next_pos) = hp_and_pos(&last);
            if let (Some(before), Some(now)) = (prev_hp, hp) {
                max_drop = max_drop.max(before.saturating_sub(now));
            }
            prev_hp = hp;
            positions = next_pos;
            if max_drop >= 1000 {
                break;
            }
        }
        crate::probe::check(
            max_drop >= 1000,
            format!(
                "max single-swing HP drop on foe = {max_drop} (expect >= 1000 from 20d6 off-hand baton)"
            ),
        )
    };

    vec![
        (
            "baton_plus_baton_offhand_hits",
            run_pair([Some(stun_baton()), Some(strong_off_baton)]),
        ),
        (
            "blade_plus_baton_offhand_hits",
            run_pair([Some(main_blade), Some(strong_off_baton)]),
        ),
    ]
}

/// Whether the legs carry the body over the floor in `anim`: a walk or a
/// run, forwards or backwards.
fn steps(anim: Anim) -> bool {
    motion::anim::is_run(anim) || anim.name().starts_with("BOTH_WALK")
}

/// A character who starts to run while a weapon is drawn or put
/// away moves its legs. Every kind of weapon is drawn and put away with the
/// draw or holster key by a character standing still, who then moves a step,
/// 0.1 s or 0.3 s later, forwards or backwards. Once the run has begun, no
/// step may show legs that stand.
fn draws_never_slide() -> Result<String, String> {
    use crate::combat::sheet::SaberShape;
    /// How long a run may take to move the legs (ms), and how long each run
    /// is watched after the key.
    const START_MS: u64 = 3 * STEP_MS;
    const WATCHED_MS: u64 = 900;
    const PUT_AWAY_MS: u64 = DRAW_MS + SETTLE_MS;
    let [vibroblade, saber, pistol] =
        [Armed::Vibroblade, Armed::Saber, Armed::Blaster].map(Armed::weapon);
    let staff = saber.map(|saber| Weapon {
        delivery: Delivery::Saber(SaberShape::Staff),
        ..saber
    });
    let arms = [
        ("vibroblade", [vibroblade, None]),
        ("two vibroblades", [vibroblade; 2]),
        ("lightsaber", [saber, None]),
        ("two lightsabers", [saber; 2]),
        ("double-bladed lightsaber", [staff, None]),
        ("pistol", [pistol, None]),
        ("two pistols", [pistol; 2]),
    ];
    let mut slid = Vec::new();
    let mut runs = 0;
    for (name, weapons) in arms {
        for (way, forward) in [("forwards", 127), ("backwards", -127)] {
            for (press, key) in [(DRAW_MS, "draw"), (PUT_AWAY_MS, "put away")] {
                for wait in [STEP_MS, 100, 300] {
                    runs += 1;
                    let from = (press + wait).next_multiple_of(STEP_MS);
                    let keys = |now: u64| crate::Command {
                        forward: if now >= from { forward } else { 0 },
                        ..crate::Command::default()
                    };
                    let presses = &[DRAW_MS, PUT_AWAY_MS][..if key == "draw" { 1 } else { 2 }];
                    let until = press + WATCHED_MS;
                    let run = draw_run_with(weapons, (false, false), presses, until, keys)?;
                    let still = run
                        .steps
                        .iter()
                        .find(|step| step.ms > from + START_MS && !steps(step.legs));
                    if let Some(step) = still {
                        slid.push(format!(
                            "{name}, {key}, moving {way} {wait} ms later: {step:?}"
                        ));
                    }
                }
            }
        }
    }
    crate::probe::check(
        slid.is_empty(),
        if slid.is_empty() {
            format!("{runs} runs, the legs step in each")
        } else {
            slid.join("; ")
        },
    )
}
