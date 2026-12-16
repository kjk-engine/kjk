//! Headless probes showing the three TSL feats handled by KOTOR 2's own
//! scripts without engine rules (`k_sp1_generic` and `a_attonspirit`):
//! Force Chain (`205`), Evasion (`125`) and Spirit (`204` and `236`, or
//! `237` on its third rank).

use sim::combat::effects::Modifies;
use sim::combat::sheet::{Feats, Powers, factions, flags};
use sim::combat::spells::{FORCE_POWER_FORCE_PUSH, FORCE_POWER_RESIST_FORCE};
use sim::combat::{Life, Sheet};
use sim::module::ObjectKind;
use sim::probe::check;
use sim::script::party::Npc;
use sim::{Kind, Seat, Snapshot, buttons};

use crate::scenes::{Stage, fighter, seat0};

const FORCE_CHAIN: u16 = 205;
const EVASION: u16 = 125;
const SPIRIT: u16 = 204;
const IMPROVED_SPIRIT: u16 = 236;

fn with_script(stage: &Stage, script: sim::ScriptVmState) -> Stage {
    Stage {
        level: stage.level.clone(),
        start: stage.start.clone(),
        script,
        rate: stage.rate,
    }
}

/// Checks Force Chain, Evasion and Spirit through TSL's own scripts, or
/// skips all three checks when no TSL install is present on this machine.
pub fn probes() -> sim::probe::Checks {
    let hostile = ["guard".to_string()];
    let stage = match Stage::new(&kjk_game::discover(), "tsl", "202tel", &hostile) {
        Ok(stage) => stage,
        Err(error) => {
            if kjk_game::installs::open(&kjk_game::discover(), vfs::Game::Kotor2).is_err() {
                return [
                    ("force chain", "no TSL install: skipped"),
                    ("evasion", "no TSL install: skipped"),
                    ("spirit", "no TSL install: skipped"),
                ]
                .into_iter()
                .map(|(name, note)| (name, Ok(note.into())))
                .collect();
            }
            return vec![
                ("force chain", Err(error.clone())),
                ("evasion", Err(error.clone())),
                ("spirit", Err(error)),
            ];
        }
    };
    vec![
        ("force chain", force_chain(&stage)),
        ("evasion", evasion(&stage)),
        ("spirit", spirit(&stage)),
    ]
}

/// First non-player, non-target creature entity index in `snapshot`.
fn companion_slot(snapshot: &Snapshot, target: usize, player: usize) -> Result<usize, String> {
    (0..snapshot.entities.len())
        .find(|&at| {
            at != target
                && at != player
                && matches!(snapshot.entities[at].kind, Kind::Object(ObjectKind::Creature, _))
                && snapshot.entities[at].fighter.is_some()
        })
        .ok_or_else(|| "no companion slot creature in 202tel".into())
}

/// Adds `companion` as a party member in `PLAYER` faction led by `Seat(0)`.
fn enlist(
    stage: &Stage,
    snapshot: &mut Snapshot,
    companion: usize,
    sheet: Sheet,
    fp: i32,
) -> Stage {
    let entity = &mut snapshot.entities[companion];
    entity.sheet = Some(sheet);
    if let Some(body) = entity.fighter.as_mut() {
        body.mind.leader = Some(Seat(0));
        body.hp = i32::from(sheet.max_hp) * 100;
        body.fp = fp;
        body.life = Life::Alive;
    }
    if let Some(player) = entity.player.as_mut() {
        player.flags &= !sim::motion::motion_flags::DEAD;
    }
    let mut script = stage.script.clone();
    script.party.available.clear();
    script.party.members.clear();
    script.party.leader = None;
    script.party.available.insert(
        0,
        Npc {
            template: String::new(),
            object: Some(snapshot.entities[companion].id.0),
            kept: None,
            template_data: None,
        },
    );
    script.party.members.push(0);
    with_script(stage, script)
}

/// Counts active lasting effects matching `predicate` on `who` at the end
/// of a run.
fn count_effect(snapshot: &Snapshot, who: usize, modifies: Modifies) -> usize {
    fighter(snapshot, who)
        .effects
        .lasting
        .iter()
        .flatten()
        .filter(|effect| effect.modifies == modifies)
        .count()
}

/// Force Chain (`205`): casting Force Resistance (`41`) shares one Force
/// resistance effect with the other party member whether the Exile casts or
/// the companion leads and casts.
fn force_chain(stage: &Stage) -> Result<String, String> {
    let target = stage.creature("guard").ok_or("no guard")?;
    let mut exile_sheet = Sheet::dev_jedi();
    exile_sheet.powers = Powers::default().with(FORCE_POWER_RESIST_FORCE);
    exile_sheet.feats = Feats::default().with(FORCE_CHAIN);
    exile_sheet.flags |= flags::IMMORTAL;

    let mut kreia_sheet = exile_sheet;
    kreia_sheet.faction = factions::PLAYER;

    let mut start = stage
        .scene(target, 160.0, exile_sheet)
        .ok_or("no scene near guard")?;
    let me = seat0(&start);
    if let Some(mine) = start.entities[me].fighter.as_mut() {
        mine.hp = 100_000;
        mine.fp = 10_000;
    }
    let kreia = companion_slot(&start, target, me)?;
    if let Some(exile_player) = start.entities[me].player {
        let near = [
            exile_player.origin[0],
            exile_player.origin[1] + 150.0,
            exile_player.origin[2],
        ];
        if let Some(kreia_player) = start.entities[kreia].player.as_mut() {
            kreia_player.origin = near;
        }
        start.entities[kreia].position = near;
    }

    let stage_exile = enlist(stage, &mut start, kreia, kreia_sheet, 10_000);
    let held = buttons::FORCE_POWER;
    let run_exile = stage_exile.run(&start, target, 2500, &mut |ms| {
        (if ms < 1000 { held } else { 0 }, FORCE_POWER_RESIST_FORCE, 0)
    });
    let last_exile = run_exile.snapshots.last().ok_or("no exile cast snapshots")?;
    let exile_got = (
        count_effect(last_exile, me, Modifies::ForceResistance),
        count_effect(last_exile, kreia, Modifies::ForceResistance),
    );

    let mut kreia_leads = stage_exile.script.clone();
    kreia_leads.party.leader = Some(0);
    let stage_kreia = with_script(&stage_exile, kreia_leads);
    let run_kreia = stage_kreia.run(&start, target, 2500, &mut |ms| {
        (if ms < 1000 { held } else { 0 }, FORCE_POWER_RESIST_FORCE, 0)
    });
    let last_kreia = run_kreia.snapshots.last().ok_or("no kreia cast snapshots")?;
    let kreia_got = (
        count_effect(last_kreia, me, Modifies::ForceResistance),
        count_effect(last_kreia, kreia, Modifies::ForceResistance),
    );

    check(
        exile_got == (1, 1) && kreia_got == (1, 1) && run_exile.replayed && run_kreia.replayed,
        format!(
            "exile cast -> {exile_got:?} (replayed {}), kreia cast -> {kreia_got:?} (replayed {})",
            run_exile.replayed, run_kreia.replayed
        ),
    )
}

/// Evasion (`125`): a target making its Reflex save against Force Push
/// (`23`) takes half damage without Evasion and 0 damage with Evasion. TSL's
/// Force Push passes the target creature to `GetHasFeat(125, target)` after
/// its Reflex save, whereas Force Wave's script checks the invalid
/// `GetSpellTargetObject()` on a self-centered AoE.
fn evasion(stage: &Stage) -> Result<String, String> {
    let target = stage.creature("guard").ok_or("no guard")?;
    let mut caster = Sheet::dev_jedi();
    caster.level = 15;
    caster.powers = Powers::default().with(FORCE_POWER_FORCE_PUSH);
    caster.flags |= flags::IMMORTAL;

    let cast_push = |has_evasion: bool| -> Result<(i32, i32, bool), String> {
        let objects = sim::Instances::in_snapshot(&stage.level, &stage.start);
        let mut target_sheet = crate::cast::sheet(&stage.start.entities[target], &objects);
        target_sheet.saves = [0, 50, 0];
        target_sheet.max_hp = 500;
        if has_evasion {
            target_sheet.feats = target_sheet.feats.with(EVASION);
        }
        let stage_for = stage
            .with_creature_sheet(target, target_sheet)
            .ok_or("failed to update guard sheet")?;
        let mut start = stage_for
            .scene(target, 160.0, caster)
            .ok_or("no scene near guard")?;
        let me = seat0(&start);
        if let Some(mine) = start.entities[me].fighter.as_mut() {
            mine.fp = 10_000;
        }
        start.entities[target].sheet = Some(target_sheet);
        if let Some(guard) = start.entities[target].fighter.as_mut() {
            guard.hp = 50_000;
        }
        let start_hp = fighter(&start, target).hp;
        let run = stage_for.run(&start, target, 2500, &mut |ms| {
            (
                if ms < 1000 { buttons::FORCE_POWER } else { 0 },
                FORCE_POWER_FORCE_PUSH,
                0,
            )
        });
        let last = run.snapshots.last().ok_or("no push snapshots")?;
        Ok((start_hp - fighter(last, target).hp, start_hp, run.replayed))
    };

    let (without_dmg, _, without_rep) = cast_push(false)?;
    let (with_dmg, _, with_rep) = cast_push(true)?;
    check(
        without_dmg > 0 && with_dmg == 0 && without_rep && with_rep,
        format!(
            "without evasion damage {without_dmg} (replayed {without_rep}), with evasion damage {with_dmg} (replayed {with_rep})"
        ),
    )
}

/// Spirit (`204`, `236`): Atton's `a_attonspirit` death script revives him
/// after 8 s to 10% (`204`) or 20% (`236`) HP while another party member
/// remains alive in combat, and leaves him downed if none is.
fn spirit(stage: &Stage) -> Result<String, String> {
    let target = stage.creature("guard").ok_or("no guard")?;
    let player_start = seat0(&stage.start);
    let atton = companion_slot(&stage.start, target, player_start)?;
    let Kind::Object(_, obj_index) = stage.start.entities[atton].kind else {
        return Err("atton slot is not a placed creature".into());
    };
    let Some(module) = stage.level.module() else {
        return Err("202tel has no module data".into());
    };
    let mut data = module.as_ref().clone();
    data.change_each(
        |_| true,
        |idx, object| {
            if idx == usize::try_from(obj_index).unwrap_or(usize::MAX) {
                object.tag = "atton".to_string();
                object.scripts.retain(|(hook, _)| hook != "ScriptDeath");
                object
                    .scripts
                    .push(("ScriptDeath".to_string(), "a_attonspirit".to_string()));
            } else if object.tag == "atton" {
                object.tag = "atton_other".to_string();
            }
        },
    );
    let stage = Stage {
        level: stage.level.clone().with_module(data),
        start: stage.start.clone(),
        script: stage.script.clone(),
        rate: stage.rate,
    };

    let objects = sim::Instances::in_snapshot(&stage.level, &stage.start);
    let mut guard_sheet = crate::cast::sheet(&stage.start.entities[target], &objects);
    guard_sheet.abilities[0] = 30;
    guard_sheet.attack = 40;
    guard_sheet.max_hp = 1000;
    let stage = stage
        .with_creature_sheet(target, guard_sheet)
        .ok_or("failed to strengthen guard")?;

    let mut exile_sheet = Sheet::dev_jedi();
    exile_sheet.flags |= flags::IMMORTAL;
    exile_sheet.max_hp = 200;

    let run_case =
        |spirit_feat: u16, exile_alive: bool| -> Result<(bool, Option<i32>, Life, Life, bool), String> {
            let mut case_exile_sheet = exile_sheet;
            if !exile_alive {
                case_exile_sheet.flags &= !flags::IMMORTAL;
                case_exile_sheet.defence = 1;
                case_exile_sheet.max_hp = 100;
            }
            let mut start = stage
                .scene(target, 160.0, case_exile_sheet)
                .ok_or("no spirit scene")?;
            let me = seat0(&start);
            start.entities[target].sheet = Some(guard_sheet);
            if let Some(guard) = start.entities[target].fighter.as_mut() {
                guard.hp = 100_000;
            }
            if let (Some(guard_player), Some(exile_player)) =
                (start.entities[target].player, start.entities[me].player)
            {
                let mid = [
                    (guard_player.origin[0] + exile_player.origin[0]) * 0.5,
                    (guard_player.origin[1] + exile_player.origin[1]) * 0.5,
                    exile_player.origin[2],
                ];
                if let Some(atton_player) = start.entities[atton].player.as_mut() {
                    atton_player.origin = mid;
                }
                start.entities[atton].position = mid;
            }

            let mut atton_sheet = crate::cast::sheet(&start.entities[atton], &objects);
            atton_sheet.faction = factions::PLAYER;
            atton_sheet.max_hp = 100;
            atton_sheet.defence = 1;
            atton_sheet.saves = [-20; 3];
            atton_sheet.feats = Feats::default().with(spirit_feat);

            let stage_case = enlist(&stage, &mut start, atton, atton_sheet, 0);
            if let Some(body) = start.entities[atton].fighter.as_mut() {
                body.hp = 100;
            }
            if !exile_alive && let Some(mine) = start.entities[me].fighter.as_mut() {
                mine.hp = 100;
            }
            let run = stage_case.run(&start, target, 11_500, &mut |ms| {
                (
                    if ms % 2000 < 500 {
                        buttons::ATTACK
                    } else {
                        0
                    },
                    0,
                    0,
                )
            });
            let mut saw_downed = false;
            let mut revived_hp = None;
            for snap in &run.snapshots {
                let body = fighter(snap, atton);
                if body.life == Life::Downed {
                    saw_downed = true;
                } else if saw_downed && revived_hp.is_none() && body.life == Life::Alive {
                    revived_hp = Some(body.hp);
                }
            }
            let last = run.snapshots.last().ok_or("no spirit snapshots")?;
            let final_life = fighter(last, atton).life;
            let exile_final_life = fighter(last, me).life;
            Ok((
                saw_downed,
                revived_hp,
                final_life,
                exile_final_life,
                run.replayed,
            ))
        };

    let (down1, hp1, life1, _, rep1) = run_case(SPIRIT, true)?;
    let (down2, hp2, life2, _, rep2) = run_case(IMPROVED_SPIRIT, true)?;
    let (down3, hp3, life3, exile_life3, rep3) = run_case(SPIRIT, false)?;

    let ok = down1
        && hp1 == Some(1000)
        && rep1
        && down2
        && hp2 == Some(2000)
        && rep2
        && down3
        && exile_life3 == Life::Downed
        && hp3.is_none()
        && life3 == Life::Downed
        && rep3;
    check(
        ok,
        format!(
            "spirit(204) -> downed {down1} revived {hp1:?} final {life1:?} (rep {rep1}); \
             improved(236) -> downed {down2} revived {hp2:?} final {life2:?} (rep {rep2}); \
             solo/downed -> downed {down3} revived {hp3:?} final {life3:?} (rep {rep3})"
        ),
    )
}
