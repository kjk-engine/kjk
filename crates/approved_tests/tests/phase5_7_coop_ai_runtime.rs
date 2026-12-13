//! PR 5.7a: the runtime, co-op and AI work of Phase 5.7.
//!
//! - A profile that draws its characters the Odyssey-native way boots
//!   without Jedi Academy (`session::odyssey_anim::JaAssets`).
//! - The cast picks clips for characters that stand still and for
//!   characters that move, plays paired combat clips, and cross-fades both
//!   kinds of character.
//! - A mod's nav move with `FACE_TARGET` turns the body toward its goal on
//!   arrival at the ground-nav turn rate. Neither that turn nor a Force Leap
//!   moves the player's camera heading.
//! - Co-op breaks end on any seat's `Action::Resume`.
//! - The Character Sheet's AI Style reaches the party table that
//!   `GetNPCAIStyle` reads.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use collision::UNIT;
use script_ncs::catalog::Catalog;
use session::odyssey_anim::{
    AnimationRigMode, CROSS_FADE_DURATION_MS, JaAssets, OdysseyActorState, OdysseyAnimRuntime,
    OdysseyClipCatalog, QUAT_IDENTITY,
};
use sim::action::Action;
use sim::combat::sheet::Sheet;
use sim::ground_nav::{CombatExchange, CombatExchangeKind, WeaponGripStyle};
use sim::hooks::{
    CombatStepCtx, CombatTickHook, HookKey, Hooks, ModHooks, SimCmdForceLeap, SimCmdSetNavGoal,
    SimModeSpec, SimV7Host, ValidatedSimCmd, exchange_flags, nav_flags, sim_cmd,
};
use sim::module::{ObjectData, Placement};
use sim::script::party::Npc;
use sim::script::{Library, Talents};
use sim::{
    Command, Level, LocomotionMode, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput,
    WorldConfig, step,
};

const DT_MS: u32 = 16;

fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(world, tick, input, DT_MS, StepReason::Authority)
}

/// A tick's input: each seat's actions, in order.
fn acts(actions: &[(Seat, Action)]) -> TickInput {
    let mut input = TickInput::default();
    for (seat, action) in actions {
        input.act(*seat, action.clone());
    }
    input
}

/// A tick's input in which seat 0 stands still and looks along `yaw_deg`.
fn looking(yaw_deg: f32) -> TickInput {
    let mut input = TickInput::default();
    input.insert(
        Seat(0),
        Command {
            angles: [0, (yaw_deg * (65536.0 / 360.0)).round() as i32 as i16, 0],
            ..Command::default()
        },
    );
    input
}

/// The unsigned shortest angle (degrees) between two yaws.
fn yaw_gap(a_deg: f32, b_deg: f32) -> f32 {
    ((a_deg - b_deg + 540.0).rem_euclid(360.0) - 180.0).abs()
}

/// A body's facing (degrees) and its player's camera heading (degrees).
fn facing_and_heading(snap: &Snapshot, id: SimId) -> (f32, f32) {
    let ps = snap.get(id).and_then(|e| e.player).expect("a body");
    let heading = sim::motion::view_of(ps.command_angles, ps.view_offset)[1];
    (ps.view[1], heading)
}

// ============================================================================
// A `ground_nav` mod that hands the sim its queued commands each combat tick
// ============================================================================

struct NavMod {
    specs: Vec<SimModeSpec>,
    queued: Mutex<Vec<ValidatedSimCmd>>,
}

struct Emitter(Arc<NavMod>);

impl CombatTickHook for Emitter {
    fn combat_tick(&self, _ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
        for cmd in self.0.queued.lock().unwrap().drain(..) {
            let _ = host.emit_sim_cmd(0, cmd);
        }
    }
}

struct Hooked(Arc<NavMod>);

impl ModHooks for Hooked {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            sim_modes: self.0.specs.clone(),
            ..Hooks::default()
        };
        let key = HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        };
        hooks
            .combat_tick
            .insert(key, Box::new(Emitter(Arc::clone(&self.0))))
            .unwrap();
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x57; 32]
    }

    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.0.specs
    }
}

/// An arena world with `seats` seats whose `ground_nav` mode is on from
/// tick 1, its mod, and each seat's body.
fn ground_nav_world(seats: u8) -> (SimWorld, Arc<NavMod>, Vec<SimId>) {
    let nav = Arc::new(NavMod {
        specs: vec![SimModeSpec {
            mod_index: 0,
            caps: sim::hooks::ModeCaps::COMBAT_ACTION | sim::hooks::ModeCaps::COMBAT_AI,
            ground_nav: true,
            switchable: true,
        }],
        queued: Mutex::new(Vec::new()),
    });
    let level = Level::arena().with_mods(Some(Arc::new(Hooked(Arc::clone(&nav)))));
    let config = WorldConfig {
        seats,
        sheet: Sheet::dev_soldier(),
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("a ground_nav world");
    let on = acts(&[(
        Seat(0),
        Action::SetModMode {
            mod_index: 0,
            active: true,
        },
    )]);
    let snap = step_at(&mut world, 1, &on);
    assert_eq!(
        world.active_sim_modes().locomotion_mode(),
        LocomotionMode::GroundNav
    );
    let ids = (0..seats)
        .map(|seat| snap.body(Seat(seat)).expect("a seat's body").id)
        .collect();
    (world, nav, ids)
}

// ============================================================================
// 1. A profile without Jedi Academy
// ============================================================================

/// Jedi Academy installed loads its files for every profile, so both rig
/// modes stay switchable. Without it, an Odyssey-native profile boots on
/// stand-ins and the cast stays in `OdysseyNative`. Any other profile does
/// not boot.
#[test]
fn ja_absent_odyssey_native_profile_boots_on_stand_ins() {
    let plans = [
        (true, false, JaAssets::Installed),
        (true, true, JaAssets::Installed),
        (false, true, JaAssets::StandIn),
        (false, false, JaAssets::Missing),
    ];
    for (installed, odyssey, wanted) in plans {
        let plan = JaAssets::plan(installed, odyssey);
        assert_eq!(plan, wanted, "JA installed {installed}, Odyssey {odyssey}");
        assert_eq!(plan.ja_available(), wanted == JaAssets::Installed);
    }
    let stand_in = JaAssets::StandIn.ja_available();
    for locomotion in [LocomotionMode::JaDefault, LocomotionMode::GroundNav] {
        assert_eq!(
            AnimationRigMode::resolve(locomotion, stand_in, false),
            AnimationRigMode::OdysseyNative,
            "{locomotion:?} without JA"
        );
    }
    assert_eq!(
        AnimationRigMode::resolve(LocomotionMode::JaDefault, true, false),
        AnimationRigMode::JaHybrid,
        "JA installed keeps JaHybrid under JA's movement"
    );
    assert_eq!(
        OdysseyAnimRuntime::new(stand_in, false).mode(),
        AnimationRigMode::OdysseyNative
    );
    // The sim's stand-in table has no skeleton: blades hit nothing, as in
    // every run without JA's data.
    assert!(sim::motion::AnimTable::stand_in().skeleton().is_none());
}

// ============================================================================
// 2. Clips and cross-fades for characters that stand and that move
// ============================================================================

/// A character standing still and a character walking each get a clip of
/// their own. Both cross-fade for 150 ms after a rig mode switch, and the
/// cast poses both in full for exactly that long. A character in a paired
/// exchange plays the exchange's clip, which names the exchange and its
/// start, as the cast's `paired_clip` reads it.
#[test]
fn stationary_and_moving_actors_pick_clips_and_cross_fade() {
    let catalog = OdysseyClipCatalog::humanoid_supermodel(true);
    let (still, walking) = (SimId(1), SimId(2));
    let state = |id: SimId, speed_mps: f32| OdysseyActorState {
        entity_id: id,
        speed_mps,
        ..OdysseyActorState::default()
    };
    let mut runtime = OdysseyAnimRuntime::new(true, false);
    let stand = runtime
        .resolve_actor_clip(&state(still, 0.0), &[], &catalog, &Default::default(), 0)
        .expect("a standing clip");
    let walk = runtime
        .resolve_actor_clip(&state(walking, 1.2), &[], &catalog, &Default::default(), 0)
        .expect("a walking clip");
    assert_ne!(stand.clip, walk.clip, "standing and walking clips differ");
    assert!(stand.exchange_id.is_none() && walk.exchange_id.is_none());

    let pose = vec![([0.0; 3], QUAT_IDENTITY); 4];
    for id in [still, walking] {
        runtime.begin_actor_pose_transition(
            id,
            AnimationRigMode::JaHybrid,
            AnimationRigMode::OdysseyNative,
            1000.0,
            pose.clone(),
        );
        let half = 1000.0 + CROSS_FADE_DURATION_MS / 2.0;
        assert!(runtime.is_cross_fading(id, half), "{id:?} fades");
        let weight = runtime.cross_fade(id).unwrap().blend_weight(half);
        assert!((weight - 0.5).abs() < 0.05, "{id:?} halfway: {weight}");
        let after = 1000.0 + CROSS_FADE_DURATION_MS + 1.0;
        assert!(!runtime.is_cross_fading(id, after), "{id:?} done");
    }

    let exchange = CombatExchange {
        exchange_id: 7,
        attacker: still,
        defender: Some(walking),
        kind: CombatExchangeKind::MeleeStrike,
        attacker_grip: WeaponGripStyle::SingleSaber,
        defender_grip: WeaponGripStyle::SingleSaber,
        swing_row: 1,
        answer_row: 1,
        start_tick: 60,
        start_ms: 960,
        hit_ms: 250,
        duration_ms: 900,
        flags: exchange_flags::ANSWER_HURT,
        bolt_style: 0,
        bolt_color: 0,
    };
    for id in [still, walking] {
        let paired = runtime
            .resolve_actor_clip(
                &state(id, 0.0),
                std::slice::from_ref(&exchange),
                &catalog,
                &Default::default(),
                1200,
            )
            .expect("a paired clip");
        assert_eq!(paired.exchange_id, Some(7), "{id:?}");
        assert_eq!(paired.start_ms, Some(960), "{id:?}");
        assert!(catalog.has(&paired.clip), "{id:?}: {}", paired.clip);
    }
}

// ============================================================================
// 3. FACE_TARGET arrival and the camera heading
// ============================================================================

/// A body that arrives at its nav goal with `FACE_TARGET` turns toward the
/// goal over several ticks, never by more than a quarter turn in one tick.
/// Its player's camera heading does not move at any point.
#[test]
fn face_target_arrival_turns_smoothly_and_keeps_the_camera_heading() {
    let (mut world, nav, ids) = ground_nav_world(1);
    let pc = ids[0];
    let mut snap = step_at(&mut world, 2, &looking(0.0));
    let (facing, heading) = facing_and_heading(&snap, pc);
    // The goal stands half a metre behind the body, inside the arrival
    // radius, so the body arrives at once and must turn round.
    let at = snap.get(pc).unwrap().position;
    let back = (facing + 180.0).to_radians();
    let goal = [at[0] + 0.5 * back.cos(), at[1] + 0.5 * back.sin(), at[2]];
    nav.queued
        .lock()
        .unwrap()
        .push(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
            kind: sim_cmd::SET_NAV_GOAL,
            flags: nav_flags::FACE_TARGET,
            actor: pc.0,
            target: 0,
            point_m: goal,
            range_m: 1.0,
        }));
    let wanted = facing + 180.0;
    let mut last = facing;
    let mut turning_ticks = 0;
    for tick in 3..=180 {
        snap = step_at(&mut world, tick, &looking(0.0));
        let (now, now_heading) = facing_and_heading(&snap, pc);
        assert!(
            yaw_gap(now_heading, heading) < 0.01,
            "tick {tick}: the camera heading moved from {heading} to {now_heading}"
        );
        assert!(
            yaw_gap(now, last) <= 90.0,
            "tick {tick}: the body turned {} degrees at once",
            yaw_gap(now, last)
        );
        if yaw_gap(now, last) > 0.01 {
            turning_ticks += 1;
        }
        last = now;
        if yaw_gap(now, wanted) < 1.0 {
            break;
        }
    }
    assert!(
        yaw_gap(last, wanted) < 1.0,
        "the body faces its goal: {last} for {wanted}"
    );
    assert!(turning_ticks > 1, "the turn takes more than one tick");
}

/// A turn toward a yaw keeps the camera heading when asked to, and moves it
/// with the body otherwise.
#[test]
fn turn_body_toward_keeps_or_moves_the_heading() {
    let (mut world, _, ids) = ground_nav_world(1);
    let snap = step_at(&mut world, 2, &looking(0.0));
    let ps = snap.get(ids[0]).unwrap().player.unwrap();
    for keeps_heading in [true, false] {
        let mut turned = ps;
        let heading = sim::motion::view_of(turned.command_angles, turned.view_offset)[1];
        let target = turned.view[1] + 120.0;
        let mut done = false;
        for _ in 0..200 {
            done = sim::ground_nav::turn_body_toward(&mut turned, target, DT_MS, keeps_heading);
            if done {
                break;
            }
        }
        assert!(done, "the turn ends");
        let now = sim::motion::view_of(turned.command_angles, turned.view_offset)[1];
        assert_eq!(
            yaw_gap(now, heading) < 0.01,
            keeps_heading,
            "keeps_heading {keeps_heading}: heading {heading} -> {now}"
        );
    }
}

/// A Force Leap turns the leaper's body toward its target and leaves its
/// player's camera heading where the player put it.
#[test]
fn force_leap_keeps_the_camera_heading() {
    let (mut world, nav, ids) = ground_nav_world(2);
    let (a, b) = (ids[0], ids[1]);
    let mut snap = world.snapshot();
    for (id, x_m) in [(a, -4.0), (b, 4.0)] {
        let body = snap.entities.iter_mut().find(|e| e.id == id).unwrap();
        body.position[0] = x_m;
        body.position[1] = 0.0;
        if let Some(ps) = body.player.as_mut() {
            ps.origin[0] = x_m / UNIT;
            ps.origin[1] = 0.0;
        }
    }
    let mut world = SimWorld::from_snapshot(&snap, world.level().clone()).expect("restored");
    for tick in 2..=4 {
        snap = step_at(&mut world, tick, &looking(90.0));
    }
    let (_, heading) = facing_and_heading(&snap, a);
    nav.queued
        .lock()
        .unwrap()
        .push(ValidatedSimCmd::ForceLeap(SimCmdForceLeap {
            kind: sim_cmd::FORCE_LEAP,
            flags: 0,
            actor: a.0,
            target: b.0,
            range_m: 15.0,
        }));
    let mut leapt = false;
    for tick in 5..=60 {
        snap = step_at(&mut world, tick, &looking(90.0));
        let (facing, now) = facing_and_heading(&snap, a);
        assert!(
            yaw_gap(now, heading) < 0.01,
            "tick {tick}: the camera heading moved from {heading} to {now}"
        );
        if snap.force_leaps.iter().any(|leap| leap.actor == a) {
            leapt = true;
            assert!(yaw_gap(facing, 0.0) < 1.0, "the leaper faces its target");
        }
    }
    assert!(leapt, "the leap started");
}

// ============================================================================
// 4. Co-op unpause rules
// ============================================================================

/// One step of the co-op world, with the actions given.
fn party_step(world: &mut SimWorld, tick: &mut u64, actions: &[(Seat, Action)]) -> Snapshot {
    *tick += 1;
    step_at(world, *tick, &acts(actions))
}

fn three_seats() -> SimWorld {
    let config = WorldConfig {
        seats: 3,
        ..WorldConfig::one_seat()
    };
    SimWorld::new(config, Level::arena()).expect("a three-seat world")
}

/// Any seat may resume any pause: a pause called by a guest ends on the host's
/// Resume or another guest's Resume, a pause called by the host ends on a
/// guest's Resume, and a guest's Resume ends a pause that a mod asked for.
/// Time stands still while a break holds.
#[test]
fn any_seat_resumes() {
    use sim::hooks::SimCmdRequestPause;

    let (host, one, two) = (Seat(0), Seat(1), Seat(2));
    let mut world = three_seats();
    let mut tick = 0;
    let snap = party_step(&mut world, &mut tick, &[]);
    assert_eq!(snap.seats(), 3);

    // Guest 1 pauses -> host ends it.
    let snap = party_step(&mut world, &mut tick, &[(one, Action::Break)]);
    assert_eq!(snap.paused_by, Some(one));
    let paused_at = snap.time_ms;
    let still = party_step(&mut world, &mut tick, &[]);
    assert_eq!(still.time_ms, paused_at, "time stands still");
    let snap = party_step(&mut world, &mut tick, &[(host, Action::Resume)]);
    assert_eq!(snap.paused_by, None, "host ends guest pause");

    // Host pauses -> guest 1 ends it.
    let snap = party_step(&mut world, &mut tick, &[(host, Action::Break)]);
    assert_eq!(snap.paused_by, Some(host));
    let snap = party_step(&mut world, &mut tick, &[(one, Action::Resume)]);
    assert_eq!(snap.paused_by, None, "guest ends host pause");

    // Guest 1 pauses -> guest 2 ends it.
    let snap = party_step(&mut world, &mut tick, &[(one, Action::Break)]);
    assert_eq!(snap.paused_by, Some(one));
    let snap = party_step(&mut world, &mut tick, &[(two, Action::Resume)]);
    assert_eq!(snap.paused_by, None, "another guest ends guest pause");

    // A mod asks for an automatic pause -> guest 2 ends it and clears mod_pause.
    struct AutoPauseMod;
    impl ModHooks for AutoPauseMod {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks::default();
            hooks.sim_modes.push(SimModeSpec {
                mod_index: 0,
                caps: sim::hooks::ModeCaps::COMBAT_ACTION,
                ground_nav: false,
                switchable: false,
            });
            hooks
                .combat_tick
                .insert(
                    HookKey {
                        priority: 0,
                        mod_index: 0,
                        entry: 0,
                    },
                    Box::new(|ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                        if ctx.tick == 1 {
                            let _ = host.emit_sim_cmd(
                                0,
                                ValidatedSimCmd::RequestPause(SimCmdRequestPause {
                                    kind: sim_cmd::REQUEST_PAUSE,
                                    flags: 0,
                                    reason_tag: 1,
                                    caller_seat: 0,
                                    pad: 0,
                                }),
                            );
                        }
                    }),
                )
                .unwrap();
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0x59; 32]
        }
    }
    let mut mod_world = SimWorld::new(
        WorldConfig {
            seats: 3,
            ..WorldConfig::one_seat()
        },
        Level::arena().with_mods(Some(Arc::new(AutoPauseMod))),
    )
    .expect("three-seat mod world");
    let mut mtick = 0;
    let paused = party_step(&mut mod_world, &mut mtick, &[]);
    assert_eq!(paused.paused_by, Some(host));
    assert_eq!(
        paused.mod_pause,
        Some(sim::ModPause {
            owner_mod: 0,
            reason_tag: 1,
        })
    );
    let resumed = party_step(&mut mod_world, &mut mtick, &[(two, Action::Resume)]);
    assert_eq!(resumed.paused_by, None, "guest ends mod pause");
    assert_eq!(resumed.mod_pause, None, "resuming clears mod_pause");
}

/// `Action::AiStyle` and `Snapshot::ai_styles` round-trip cleanly and stay out
/// of `first_party_hash()`.
#[test]
fn ai_style_wire_round_trip() {
    let action = Action::AiStyle {
        who: SimId(42),
        style: 12,
    };
    let back = Action::from_bytes(&action.to_bytes()).expect("decodes");
    assert_eq!(back, action);
    // Retired Action::Unpause tag (83) is rejected on the live wire.
    assert!(Action::from_bytes(&[83, 1]).is_err());

    let mut world = three_seats();
    let plain = step_at(&mut world, 1, &TickInput::default());
    let mut changed = plain.clone();
    changed.ai_styles = vec![(SimId(5), 4), (SimId(9), 12)];
    let back = Snapshot::decode(&changed.encode()).expect("decodes");
    assert_eq!(back.ai_styles, changed.ai_styles);
    assert_eq!(changed.first_party_hash(), plain.first_party_hash());
}

/// A snapshot written under `PHASE5_7A_RUNTIME_COOP_AI`..`< PHASE5_9D_COOP_CLASSIC`
/// with the retired ready-vote rule byte and ready mask loads cleanly, holds a
/// plain pause that any seat's Resume ends, and refuses an invalid rule byte (2).
#[test]
fn old_unpause_snapshot_loads() {
    let mut world = three_seats();
    let mut tick = 0;
    let paused = party_step(&mut world, &mut tick, &[(Seat(0), Action::Break)]);
    assert_eq!(paused.paused_by, Some(Seat(0)));
    assert!(paused.ai_styles.is_empty());
    assert!(paused.mod_nav_goals.is_empty());
    assert!(paused.mod_facing_goals.is_empty());
    assert!(paused.mod_pause.is_none());

    // Build a pre-Phase-D snapshot (PHASE5_9C_MODE_SWITCH, which sits between
    // PHASE5_7A_RUNTIME_COOP_AI and PHASE5_9D_COOP_CLASSIC):
    // 1. Strip Phase G (`pending_cast` 29 B, `sheet` tail 5 B) and Phase H
    //    (`spawn_player_level` 1 B) from each entity using differential probes.
    // 2. Insert retired [rule_byte, ready_mask_u64_le] right before `ai_styles`,
    //    and drop Phase D's trailing `mod_pause` (1 byte) + `world_conversations` (4 bytes).
    let current = paused.encode();
    let mut probe = paused.clone();
    probe.ai_styles = vec![(SimId(0x1122_3344), 0x55)];
    let probe_bytes = probe.encode();
    let ai_styles_at = current
        .iter()
        .zip(&probe_bytes)
        .position(|(a, b)| a != b)
        .expect("ai_styles offset");
    let phase_d_tail_at = ai_styles_at + 1 + 2 + 2;
    assert_eq!(&current[phase_d_tail_at..phase_d_tail_at + 5], &[0; 5]);

    // Locate per-entity Phase G & Phase H trailing byte spans to strip for PHASE5_9C.
    let mut strip_ranges: Vec<(usize, usize)> = Vec::new();
    for idx in 0..paused.entities.len() {
        if paused.entities[idx].fighter.is_some() {
            let mut p = paused.clone();
            p.entities[idx].fighter.as_mut().unwrap().force.pending_cast =
                Some(sim::combat::force::PendingCast {
                    spell_row: 1,
                    flags: 0,
                    target: SimId(0),
                    at_bits: [0; 3],
                    due_ms: 1,
                });
            let pos = current
                .iter()
                .zip(&p.encode())
                .position(|(a, b)| a != b)
                .expect("pending_cast offset");
            strip_ranges.push((pos, pos + 29));

            let mut p2 = paused.clone();
            p2.entities[idx]
                .fighter
                .as_mut()
                .unwrap()
                .spawn_player_level = 7;
            let pos2 = current
                .iter()
                .zip(&p2.encode())
                .position(|(a, b)| a != b)
                .expect("spawn_player_level offset");
            strip_ranges.push((pos2, pos2 + 1));

            // Strip the high byte of `last_command.holds` (widened from u8 to u16
            // in `HELD_FLAGS_WIDE`).
            let mut p3 = paused.clone();
            p3.entities[idx]
                .fighter
                .as_mut()
                .unwrap()
                .last_command
                .holds ^= 0x0100;
            let pos3 = current
                .iter()
                .zip(&p3.encode())
                .position(|(a, b)| a != b)
                .expect("last_command.holds high byte offset");
            strip_ranges.push((pos3, pos3 + 1));
        }
        if paused.entities[idx].sheet.is_some() {
            let mut p = paused.clone();
            p.entities[idx].sheet.as_mut().unwrap().force_levels = [1, 0, 0, 0];
            let pos = current
                .iter()
                .zip(&p.encode())
                .position(|(a, b)| a != b)
                .expect("sheet force_levels offset");
            strip_ranges.push((pos, pos + 5));
        }
    }
    strip_ranges.sort_by_key(|&(start, _)| start);

    let make_old = |rule_byte: u8, ready_mask: u64| -> Vec<u8> {
        let mut out = Vec::with_capacity(current.len());
        let mut cursor = 0usize;
        for &(start, end) in &strip_ranges {
            out.extend_from_slice(&current[cursor..start]);
            cursor = end;
        }
        out.extend_from_slice(&current[cursor..ai_styles_at]);
        // The snapshot version (bytes 4..8) is named, not counted down from
        // the current one, so a later snapshot bump leaves it right.
        out[4..8].copy_from_slice(&sim::since::snapshot::PHASE5_9C_MODE_SWITCH.1.to_le_bytes());
        // Insert retired 9-byte unpause field.
        out.push(rule_byte);
        out.extend_from_slice(&ready_mask.to_le_bytes());
        // Copy ai_styles + mod_nav_goals + mod_facing_goals, skip Phase D's 5 bytes
        // plus M3's 2-byte empty `link_crossings` length, copy remaining cold/mod sections.
        out.extend_from_slice(&current[ai_styles_at..phase_d_tail_at]);
        out.extend_from_slice(&current[phase_d_tail_at + 7..]);
        out
    };

    // Valid old snapshot with ReadyVote (rule = 1) and seat 1 ready mask loads cleanly.
    let old_valid = make_old(1, 1u64 << 1);
    let loaded = Snapshot::decode_any(&old_valid).expect("old vote snapshot loads");
    assert_eq!(loaded.paused_by, Some(Seat(0)));
    assert_eq!(loaded.mod_pause, None);

    // Stepping from the loaded snapshot: any seat's Resume (Seat 2) ends the pause.
    let mut restored = SimWorld::from_snapshot(&loaded, Level::arena()).expect("restores");
    let after = step_at(
        &mut restored,
        loaded.tick + 1,
        &acts(&[(Seat(2), Action::Resume)]),
    );
    assert_eq!(
        after.paused_by, None,
        "any seat's Resume ends pause loaded from an old vote snapshot"
    );

    // Invalid rule byte (2) is still refused.
    let old_bad = make_old(2, 0);
    assert!(
        Snapshot::decode_any(&old_bad).is_err(),
        "rule byte 2 must be refused"
    );
}

// ============================================================================
// 5. The Character Sheet's AI Style
// ============================================================================

/// The Character Sheet's AI Style offers the styles the sim accepts, in the
/// same order. Each press's style reaches the party table that
/// `GetNPCAIStyle` reads, in a running game and during a break. A style the
/// selector does not offer, and a guest's choice for a companion no one
/// drives, change nothing.
#[test]
fn ai_style_selector_reaches_get_npc_ai_style() {
    let offered: Vec<u8> = ui::screens::pages::AI_STYLES
        .iter()
        .map(|(style, _)| *style)
        .collect();
    assert_eq!(offered, sim::script::party::OFFERED_AI_STYLES.to_vec());

    // The proving ground with scripts and one ally placed beside the player.
    // The scripts' step, which takes the party's orders while the game runs,
    // only runs in a level with scripts.
    let proving = sim::determinism::proving_ground();
    let mut data = (**proving.module().expect("the proving ground's module")).clone();
    let mut ally = ObjectData::unknown("probe_ally", [1.5, 0.0, 0.0], 0.0);
    ally.sheet = Some(Sheet::commoner());
    data.placements.push(Placement::Own(ally));
    let library = Library::new(Catalog::default(), BTreeMap::new(), Talents::default());
    let level = proving.with_module(data).with_scripts(library);
    let config = WorldConfig {
        seats: 2,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).expect("a world");
    let companion = world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.fighter.is_some() && !matches!(e.kind, sim::Kind::Avatar(_)))
        .expect("the ally")
        .id;
    let mut state = world.script_state().clone();
    state.party.available.insert(
        0,
        Npc {
            template: "probe_ally".into(),
            object: Some(companion.0),
            kept: None,
            template_data: None,
        },
    );
    world.set_script_state(state);
    let mut tick = world.snapshot().tick;
    let snap = party_step(&mut world, &mut tick, &[]);
    assert_eq!(
        snap.ai_styles,
        vec![(companion, sim::script::party::NPC_AISTYLE_DEFAULT_ATTACK)],
        "a companion with no style set shows Default Attack"
    );

    let style_of = |world: &SimWorld| {
        world
            .script_state()
            .party
            .ai_styles
            .get(&companion.0)
            .copied()
    };
    let set = |style: u8| Action::AiStyle {
        who: companion,
        style,
    };
    for (at, (style, _)) in ui::screens::pages::AI_STYLES.iter().enumerate() {
        // Every other press comes during a break.
        let breaks = at % 2 == 1;
        if breaks {
            party_step(&mut world, &mut tick, &[(Seat(0), Action::Break)]);
        }
        let snap = party_step(&mut world, &mut tick, &[(Seat(0), set(*style))]);
        assert_eq!(style_of(&world), Some(i32::from(*style)), "style {style}");
        assert_eq!(snap.ai_styles, vec![(companion, *style)], "style {style}");
        if breaks {
            assert!(snap.paused_by.is_some(), "set during the break");
            party_step(&mut world, &mut tick, &[(Seat(0), Action::Resume)]);
        }
    }
    let last = style_of(&world);
    party_step(&mut world, &mut tick, &[(Seat(0), set(2))]);
    assert_eq!(
        style_of(&world),
        last,
        "a style not offered changes nothing"
    );
    party_step(&mut world, &mut tick, &[(Seat(1), set(4))]);
    assert_eq!(style_of(&world), last, "a guest cannot set it");
}

// ============================================================================
// 6. ModNavGoals persistence, manned avatar steering & same-tick resume guard
// ============================================================================

/// `ModNavGoals` round-trips through `Snapshot::encode` / `decode` (gated under
/// `PHASE5_7A_RUNTIME_COOP_AI`), leaves `Snapshot::first_party_hash()`
/// untouched, and resumes steering after `SimWorld::from_snapshot` without the
/// mod re-emitting `SetNavGoal`.
#[test]
fn mod_nav_goals_persist_in_snapshot_and_keep_first_party_hash() {
    let (mut world, nav, ids) = ground_nav_world(1);
    let pc = ids[0];
    let start_snap = step_at(&mut world, 2, &TickInput::default());
    let start_pos = start_snap.get(pc).unwrap().position;
    let goal_m = [start_pos[0] + 6.0, start_pos[1], start_pos[2]];

    nav.queued
        .lock()
        .unwrap()
        .push(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
            kind: sim_cmd::SET_NAV_GOAL,
            flags: nav_flags::RUN | nav_flags::FACE_TARGET,
            actor: pc.0,
            target: 0,
            point_m: goal_m,
            range_m: 0.5,
        }));
    let with_goal = step_at(&mut world, 3, &TickInput::default());
    assert_eq!(
        with_goal.mod_nav_goals.len(),
        1,
        "snapshot must carry active ModNavGoals"
    );
    assert_eq!(with_goal.mod_nav_goals[0].0, pc);
    assert!(with_goal.mod_nav_goals[0].1.goal.run);
    assert!(with_goal.mod_nav_goals[0].1.face_target);

    // Wire round-trip preserves mod_nav_goals and leaves first_party_hash invariant.
    let decoded = Snapshot::decode(&with_goal.encode()).expect("snapshot decodes");
    assert_eq!(decoded.mod_nav_goals, with_goal.mod_nav_goals);
    let mut cleared = with_goal.clone();
    cleared.mod_nav_goals.clear();
    assert_eq!(
        with_goal.first_party_hash(),
        cleared.first_party_hash(),
        "mod_nav_goals must stay outside first_party_hash()"
    );

    // Restore from the decoded snapshot and step with NO further SetNavGoal:
    // the avatar must keep steering toward goal_m from the persisted entry.
    let mut restored =
        SimWorld::from_snapshot(&decoded, world.level().clone()).expect("restored world");
    let before_x = decoded.get(pc).unwrap().position[0];
    let mut after_snap = decoded;
    for tick in 4..=45 {
        after_snap = step_at(&mut restored, tick, &TickInput::default());
    }
    let after_x = after_snap.get(pc).unwrap().position[0];
    assert!(
        after_x > before_x + 0.5,
        "restored avatar must steer toward persisted ModNavGoal ({before_x} -> {after_x})"
    );
}

/// A manned companion avatar (`Avatar(Seat(1))` + `Object`, not cutscene
/// steered) in a module world steers along `ModNavGoals` and immediately
/// cancels the goal when Seat 1 presses manual movement.
#[test]
fn manned_companion_avatar_steers_with_mod_nav_goals_and_cancels_on_manual_input() {
    let nav = Arc::new(NavMod {
        specs: vec![SimModeSpec {
            mod_index: 0,
            caps: sim::hooks::ModeCaps::COMBAT_ACTION | sim::hooks::ModeCaps::COMBAT_AI,
            ground_nav: true,
            switchable: true,
        }],
        queued: Mutex::new(Vec::new()),
    });
    let (base_level, mut snap) = sim::timing::crowd(6, false, 0);
    let level = base_level.with_mods(Some(Arc::new(Hooked(Arc::clone(&nav)))));
    // Keep only Seat(0)'s own Avatar so Seat(1) drives the placed companion
    // (real co-op companion layout: `Kind::Object(Creature, ..)` with
    // `mind.leader = Some(Seat(0))`, `mind.driver = Some(Seat(1))`,
    // `mind.steered = false`; `SimWorld::from_snapshot` derives `Avatar(Seat(1))`).
    snap.seats_held = 2;
    snap.entities
        .retain(|e| !matches!(e.kind, sim::Kind::Avatar(s) if s != Seat(0)));
    let companion = snap
        .entities
        .iter()
        .find(|e| e.fighter.is_some() && e.object.is_some())
        .expect("placed companion")
        .id;
    if let Some(comp) = snap.entities.iter_mut().find(|e| e.id == companion)
        && let Some(f) = comp.fighter.as_mut()
    {
        f.mind.leader = Some(Seat(0));
        f.mind.driver = Some(Seat(1));
        f.mind.steered = false;
    }
    let mut world = SimWorld::from_snapshot(&snap, level).expect("restored");
    let mut sstate = world.script_state().clone();
    sstate.party.available.insert(
        0,
        Npc {
            template: "crowd".into(),
            object: Some(companion.0),
            kept: None,
            template_data: None,
        },
    );
    sstate.party.members.push(0);
    world.set_script_state(sstate);
    let mut tick = snap.tick;
    let mut on = acts(&[(
        Seat(0),
        Action::SetModMode {
            mod_index: 0,
            active: true,
        },
    )]);
    on.insert(Seat(1), Command::default());
    tick += 1;
    snap = step_at(&mut world, tick, &on);
    assert_eq!(
        snap.get(companion).unwrap().fighter.unwrap().mind.driver,
        Some(Seat(1)),
        "Seat 1 must directly drive the placed companion"
    );
    let start_pos = snap.get(companion).unwrap().position;
    // Aim toward the open middle of the proving ground so walkmesh stays clear.
    let goal_m = [start_pos[0] + 2.5, start_pos[1], start_pos[2]];

    nav.queued
        .lock()
        .unwrap()
        .push(ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
            kind: sim_cmd::SET_NAV_GOAL,
            flags: nav_flags::RUN | nav_flags::FACE_TARGET,
            actor: companion.0,
            target: 0,
            point_m: goal_m,
            range_m: 0.4,
        }));
    let mut seat1_idle = TickInput::default();
    seat1_idle.insert(Seat(1), Command::default());
    for _ in 0..30 {
        tick += 1;
        snap = step_at(&mut world, tick, &seat1_idle);
    }
    let moved_pos = snap.get(companion).unwrap().position;
    let dist_moved =
        ((moved_pos[0] - start_pos[0]).powi(2) + (moved_pos[1] - start_pos[1]).powi(2)).sqrt();
    assert!(
        dist_moved > 0.35,
        "manned companion avatar must steer along ModNavGoals (moved {dist_moved:.3} m)"
    );
    assert!(
        snap.mod_nav_goals.iter().any(|(id, _)| *id == companion),
        "nav goal must remain active while companion is still en route"
    );

    // Seat 1 presses manual movement -> nav goal must cancel immediately.
    let mut manual = TickInput::default();
    manual.insert(
        Seat(1),
        Command {
            forward: 127,
            ..Command::default()
        },
    );
    tick += 1;
    snap = step_at(&mut world, tick, &manual);
    assert!(
        !snap.mod_nav_goals.iter().any(|(id, _)| *id == companion),
        "manual movement from Seat 1 must cancel manned companion's ModNavGoal"
    );
}

/// `pause_policy = "resume"` (`mod_input_actions`): a guest's press ends a
/// pause that the host called.
#[test]
fn pause_policy_resume_from_any_seat() {
    use record::ActionPausePolicy;
    use session::mod_hooks::mod_input_actions;

    let mut world = SimWorld::new(
        WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        },
        Level::arena(),
    )
    .expect("two-seat world");
    let mut tick = 0;
    let paused = party_step(&mut world, &mut tick, &[(Seat(0), Action::Break)]);
    assert_eq!(paused.paused_by, Some(Seat(0)));

    // Guest presses a pause_policy = "resume" mod action -> emits [Resume, Mod]
    // and immediately ends the host's pause.
    let guest_actions: Vec<(Seat, Action)> =
        mod_input_actions((0, 9, ActionPausePolicy::ResumeAndStep), vec![1], true)
            .into_iter()
            .map(|a| (Seat(1), a))
            .collect();
    assert_eq!(guest_actions[0].1, Action::Resume);
    let after_guest = party_step(&mut world, &mut tick, &guest_actions);
    assert_eq!(
        after_guest.paused_by, None,
        "guest's pause_policy = \"resume\" mod action ends host's pause"
    );
}

// ============================================================================
// 7. Real K1 & TSL stock cursor texture fallback + HUD layout & manifest audit
// ============================================================================

/// Verifies against the mounted KOTOR 1 and KOTOR 2 (TSL) installs that:
/// - Every `mod_abi::view::cursor_icon::ALL` cursor (and its pressed `d` form)
///   resolves directly or through `cursor_icon::fallback` to a real readable
///   texture in BOTH K1 and TSL (including `gui_mp_attacku` -> `gui_mp_killu`
///   in TSL, and `gui_mp_mineu` / `gui_mp_trapu` -> `gui_mp_dismineu`).
/// - Both `mods/kotor-classic-rtwp` (TSL) and `mods/kotor-classic-rtwp-k1` (K1)
///   manifests carry the aligned spec §3.2 gamepad defaults and their HUD
///   layers apply cleanly to stock `mipc28x6` / `mipc28x6_p`.
#[test]
fn real_k1_and_tsl_stock_cursors_and_layouts() {
    use mod_abi::view::cursor_icon;
    use record::ModManifest;
    use vfs::Game;

    let root = approved_tests::workspace();
    let tsl_root = root.join("mods/kotor-classic-rtwp");
    let k1_root = root.join("mods/kotor-classic-rtwp-k1");

    // Verify aligned gamepad bindings & action-bar layouts in both manifests.
    for (manifest_path, is_tsl) in [
        (tsl_root.join("mod.toml"), true),
        (k1_root.join("mod.toml"), false),
    ] {
        let manifest = ModManifest::from_file(&manifest_path).expect("manifest parses");
        let pad_of = |id: &str| {
            manifest
                .inputs
                .iter()
                .find(|i| i.id == id)
                .and_then(|i| i.default_gamepad.as_deref())
        };
        assert_eq!(pad_of("pad_target_prev"), Some("LT"));
        assert_eq!(pad_of("pad_target_next"), Some("RT"));
        assert_eq!(pad_of("toggle_pause"), None);
        assert_eq!(pad_of("pad_slot_left"), None);
        assert_eq!(pad_of("pad_slot_right"), None);
        assert_eq!(pad_of("pad_slot_up"), None);
        assert_eq!(pad_of("pad_slot_down"), None);
        assert_eq!(pad_of("pad_queue"), None);
        assert_eq!(pad_of("pad_cancel"), Some("B"));
        assert_eq!(pad_of("queue_clear"), Some("X"));
        assert_eq!(pad_of("swap_weapons"), is_tsl.then_some("Y"));
        assert_eq!(
            manifest.client_hud_slots.as_slice(),
            if is_tsl {
                record::HudSlotKind::TSL_DEFAULT
            } else {
                record::HudSlotKind::K1_DEFAULT
            }
        );
    }

    let discovery = approved_tests::discovery();
    let mut ui_tokens = (**ui::tokens::UiTokens::embedded()).clone();
    ui_tokens
        .apply_override_json(
            "kjk.kotor.classic_rtwp",
            &std::fs::read_to_string(tsl_root.join("ui/tokens.json")).expect("tokens"),
            &mut BTreeMap::new(),
            &mut Vec::new(),
        )
        .expect("tokens apply");

    let mut checked_games = 0usize;
    for (game, layout_resref, layer_path) in [
        (Game::Kotor1, "mipc28x6", k1_root.join("ui/mipc28x6.toml")),
        (
            Game::Kotor2,
            "mipc28x6_p",
            tsl_root.join("ui/mipc28x6.toml"),
        ),
    ] {
        if discovery.get(game).is_none() {
            continue;
        }
        checked_games += 1;
        let assets = ui::assets::GuiAssets::open(&discovery, game).expect("open install");
        let resolver = assets.resolver();

        // Every cursor icon in cursor_icon::ALL (and its pressed `d` variant)
        // must resolve directly or via cursor_icon::fallback to a real texture!
        for &name in &cursor_icon::ALL {
            let candidates = if let Some(prefix) = name.strip_suffix('u') {
                vec![name.to_string(), format!("{prefix}d")]
            } else {
                vec![name.to_string()]
            };
            for candidate in candidates {
                let resolved = resolver
                    .read_texture(&candidate)
                    .or_else(|| {
                        cursor_icon::fallback(&candidate).and_then(|alt| resolver.read_texture(alt))
                    })
                    .unwrap_or_else(|| {
                        panic!(
                            "{}: cursor `{candidate}` (fallback {:?}) missing from stock install",
                            game.key(),
                            cursor_icon::fallback(&candidate)
                        )
                    })
                    .unwrap_or_else(|e| {
                        panic!("{}: cursor `{candidate}` failed to decode: {e}", game.key())
                    });
                assert!(
                    resolved.width() > 0 && resolved.height() > 0,
                    "{}: cursor `{candidate}` has zero dimensions",
                    game.key()
                );
            }
        }
        // TSL specifically ships `gui_mp_killu` (not `gui_mp_attacku`); K1 ships both.
        assert!(
            resolver.read_texture(cursor_icon::KILL).is_some(),
            "{}: gui_mp_killu must exist",
            game.key()
        );
        assert!(
            resolver.read_texture(cursor_icon::DISMINE).is_some(),
            "{}: gui_mp_dismineu must exist",
            game.key()
        );
        if game == Game::Kotor1 {
            assert!(
                resolver.read_texture(cursor_icon::ATTACK).is_some(),
                "K1 must have gui_mp_attacku"
            );
        } else {
            assert_eq!(
                cursor_icon::fallback(cursor_icon::ATTACK),
                Some(cursor_icon::KILL),
                "TSL must map gui_mp_attacku -> gui_mp_killu"
            );
        }

        // Verify HUD layout applies cleanly to stock mipc28x6 / mipc28x6_p.
        let mut stock_gui = assets.layout(layout_resref).expect("stock layout");
        let (conflicts, errors) = ui::layout_files::apply_mod_layers(
            &mut stock_gui,
            "mipc28x6",
            &[("kjk.kotor.classic_rtwp", layer_path.as_path())],
            &ui_tokens.as_layout_tokens(),
            &mut |name| Err(format!("no part {name}")),
        );
        assert!(conflicts.is_empty(), "{}: {conflicts:?}", game.key());
        assert!(errors.is_empty(), "{}: {errors:?}", game.key());
    }
    if checked_games == 0 {
        eprintln!("skipped stock cursor/layout check: neither K1 nor TSL install found");
    }
}

// ============================================================================
// 8. End-to-End WASM Mod Stacking + 2-Player Co-op RTwP Soak & LAN Bandwidth
// ============================================================================

#[cfg(all(feature = "wasm", feature = "script-mods"))]
mod wasm_soak {
    use super::*;
    use mod_abi::view::{
        ViewEntity, ViewFrameInfo, ViewPointerState, ViewScreenPoint, WorldPickResult, cursor_icon,
        entity_flags, frame_flags, pick_flags, pick_kind, pick_object_kind, pointer_flags,
        screen_flags,
    };
    use net::handshake::Credentials;
    use net::link::Config as LinkConfig;
    use net::session::{Client, ClientConfig, ClientEvent, LevelRequest, Server, ServerConfig};
    use net::{NetTime, Peer};
    use record::{ModManifest, SolvedMod};
    use session::mod_hooks;
    use sim::TickRate;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use wasm_host::Host;
    use wasm_host::view::{
        CompiledView, ViewBusValue, ViewFrameInput, ViewGuest, ViewGuestConfig, ViewStepResult,
        validate_view,
    };

    const RTWP_ID: &str = "kjk.kotor.classic_rtwp";
    const BLEED_ID: &str = "sith-bleed";
    const BLEED_HUD_ID: &str = "sith-bleed-hud";
    const BLEED_SPELL_ROW: u16 = 310;

    struct BuiltStack {
        rtwp_root: PathBuf,
        bleed_root: PathBuf,
        rtwp_view_wasm: Vec<u8>,
        bleed_hud_wasm: Vec<u8>,
    }

    fn copy_tree(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).expect("mkdir");
        for entry in std::fs::read_dir(src).expect("read_dir") {
            let entry = entry.expect("entry");
            let name = entry.file_name();
            if matches!(name.to_str(), Some("target" | "wasm" | "view_wasm")) {
                continue;
            }
            let from = entry.path();
            let to = dst.join(&name);
            if from.is_dir() {
                copy_tree(&from, &to);
            } else {
                std::fs::copy(&from, &to).expect("copy file");
            }
        }
    }

    fn build_stack() -> Option<&'static BuiltStack> {
        static BUILT: OnceLock<Option<BuiltStack>> = OnceLock::new();
        BUILT
            .get_or_init(|| {
                let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("phase5-7-stack");
                let ws = approved_tests::workspace();

                let rtwp_sim_dir = approved_tests::build_wasm(
                    &ws.join("mods/kotor-classic-rtwp/wasm"),
                    &scratch.join("target-rtwp-sim"),
                )?;
                let rtwp_view_dir = approved_tests::build_wasm(
                    &ws.join("mods/kotor-classic-rtwp/view_wasm"),
                    &scratch.join("target-rtwp-view"),
                )?;
                let bleed_sim = approved_tests::sith_bleed_module(env!("CARGO_TARGET_TMPDIR"))?;
                let bleed_hud = approved_tests::sith_bleed_hud_module(env!("CARGO_TARGET_TMPDIR"))?;

                let rtwp_root = scratch.join("mod-rtwp");
                copy_tree(&ws.join("mods/kotor-classic-rtwp"), &rtwp_root);
                std::fs::copy(
                    rtwp_sim_dir.join("kotor_classic_rtwp.wasm"),
                    rtwp_root.join("kotor_classic_rtwp.wasm"),
                )
                .expect("copy rtwp sim wasm");
                let rtwp_view_wasm =
                    std::fs::read(rtwp_view_dir.join("kotor_classic_rtwp_view.wasm"))
                        .expect("read rtwp view wasm");
                std::fs::write(
                    rtwp_root.join("kotor_classic_rtwp_view.wasm"),
                    &rtwp_view_wasm,
                )
                .expect("write rtwp view wasm");

                let bleed_root = scratch.join("mod-sith-bleed");
                copy_tree(&ws.join("samples/mods/sith-bleed"), &bleed_root);
                std::fs::write(bleed_root.join("sith_bleed.wasm"), &bleed_sim)
                    .expect("write bleed sim wasm");

                Some(BuiltStack {
                    rtwp_root,
                    bleed_root,
                    rtwp_view_wasm,
                    bleed_hud_wasm: bleed_hud,
                })
            })
            .as_ref()
    }

    fn attack_payload(target: u32) -> Vec<u8> {
        let mut payload = vec![0u8; 20];
        payload[0] = 1; // kind::ATTACK
        payload[4..8].copy_from_slice(&target.to_le_bytes());
        payload
    }

    /// Loads `mods/kotor-classic-rtwp` TOGETHER with `samples/mods/sith-bleed`
    /// (and steps both `kotor_classic_rtwp_view.wasm` and `sith_bleed_hud.wasm`):
    /// - Zero stage, component, input, or UI bus conflicts.
    /// - `sith-bleed`'s `kjk_on_damage` scales RTwP lightsaber `DealCombatBlow`
    ///   hits on bleeding targets AND `kjk_component_tick` deterministically
    ///   ticks 4 HP/sec bleed damage alongside RTwP 3-second combat rounds.
    /// - View WASM emits `gui_mp_killu` in TSL and `gui_mp_attacku` in K1 for
    ///   both hovered hostile cursor and `reticle_icon`, and `gui_mp_dismineu`
    ///   for mines.
    #[test]
    fn mod_stacking_classic_rtwp_with_sith_bleed_and_hud() {
        let Some(stack) = build_stack() else {
            return;
        };

        let solved = vec![
            SolvedMod {
                manifest: ModManifest::from_file(&stack.rtwp_root.join("mod.toml"))
                    .expect("rtwp manifest"),
                root: stack.rtwp_root.clone(),
                profile_index: None,
            },
            SolvedMod {
                manifest: ModManifest::from_file(&stack.bleed_root.join("mod.toml"))
                    .expect("bleed manifest"),
                root: stack.bleed_root.clone(),
                profile_index: None,
            },
        ];
        let indices = record::sim_mod_indices(&solved);
        assert_eq!(indices.len(), 2, "both mods get distinct sim mod indices");
        let inputs = mod_hooks::resolve_inputs_with_indices(&solved, &indices)
            .expect("inputs stack cleanly");
        let components = mod_hooks::resolve_components_with_indices(&solved, &indices)
            .expect("components stack cleanly");
        let modules = mod_hooks::wasm_mods_with_indices(&solved, &indices)
            .expect("wasm modules stack cleanly");
        let kv = mod_hooks::resolve_kv_specs(&solved, &indices).expect("kv specs");

        let mut book = rules::RuleBook::defaults();
        book.apply_mod_toml(
            &std::fs::read_to_string(stack.rtwp_root.join("rules/rtwp.toml")).expect("rtwp rules"),
            RTWP_ID,
        )
        .expect("rtwp rules");
        book.apply_mod_toml(
            &std::fs::read_to_string(stack.bleed_root.join("rules/balance.toml"))
                .expect("bleed rules"),
            BLEED_ID,
        )
        .expect("bleed rules");

        let hooks = mod_hooks::hooks_of_full(
            &book,
            &modules,
            &|table, row| (table == "spells" && row == "SITH_BLEED").then_some(BLEED_SPELL_ROW),
            [0x57; 32],
            &inputs,
            &components,
        )
        .expect("stacked hooks compile with zero stage/component conflicts")
        .with_state_metadata(kv, Vec::new())
        .with_mod_settings(mod_hooks::resolve_settings_with_indices(&solved, &indices));
        let hooks: Arc<dyn ModHooks> = Arc::new(hooks);

        // Find the bleed component table index dynamically.
        let bleed_table = components
            .iter()
            .position(|c| c.mod_id == BLEED_ID && c.component_id == "bleed")
            .expect("bleed component registered");

        let (level, start) = sim::timing::crowd(6, true, 0);
        let mut world =
            SimWorld::from_snapshot(&start, level.clone().with_mods(Some(Arc::clone(&hooks))))
                .expect("stacked world");
        let mut tick = start.tick;

        // Pick Seat 0 (PC) and a living hostile target.
        let pc = start.body(Seat(0)).expect("pc").id;
        let foe = start
            .entities
            .iter()
            .find(|e| {
                e.id != pc
                    && !matches!(e.kind, sim::Kind::Avatar(_))
                    && e.fighter.as_ref().is_some_and(|f| f.alive())
            })
            .expect("living hostile")
            .id;

        // Turn on Classic KOTOR RTwP mode (mod_index 0).
        let mut on = TickInput::default();
        on.act(
            Seat(0),
            Action::SetModMode {
                mod_index: 0,
                active: true,
            },
        );
        tick += 1;
        let snap = step_at(&mut world, tick, &on);
        assert!(snap.active_sim_modes.contains(&0));

        // 1. Attach `[components.bleed]` via `sith-bleed`'s `kjk_on_damage` hook
        //    (simulating the Force Bleed impact script hit) and verify that a
        //    subsequent RTwP `DealCombatBlow` (`PreResolved`, Lightsaber) flows
        //    through `kjk_on_damage` and receives `sith-bleed`'s saber bonus!
        let end_ms = snap.time_ms.saturating_add(12_000);
        let apply_bleed = |w: &mut SimWorld| {
            let mut snap_with_bleed = w.snapshot();
            if let Some(sec) = snap_with_bleed
                .mod_components
                .iter_mut()
                .find(|s| s.mod_id == BLEED_ID && s.component_id == "bleed")
            {
                sec.rows.push((foe, end_ms.to_le_bytes().to_vec()));
            } else {
                snap_with_bleed
                    .mod_components
                    .push(sim::components::ComponentSection {
                        mod_id: BLEED_ID.into(),
                        component_id: "bleed".into(),
                        size: sim::hooks::ComponentSize::Fixed(8),
                        rows: vec![(foe, end_ms.to_le_bytes().to_vec())],
                    });
            }
            *w = SimWorld::from_snapshot(&snap_with_bleed, w.level().clone())
                .expect("restore with bleed component");
        };
        apply_bleed(&mut world);
        assert!(
            world.mod_components().get(bleed_table, foe).is_some(),
            "bleed component row is present"
        );

        // Queue a 10 HP Lightsaber PreResolved blow (exact DealCombatBlow path)
        // AND a Classic KOTOR RTwP attack on `foe`, resuming any Enemy Sighted
        // autopause so Stage::HitHurt processes the blow on this tick!
        let saber_blow = sim::combat::PreResolved {
            damage: 10, // 10 whole HP (1000 hundredths) before sith-bleed's saber_bonus
            damage_type: None,
            delivery: Some(sim::combat::Delivery::Saber(
                sim::combat::sheet::SaberShape::Single,
            )),
            outcome: sim::combat::Outcome::Hit,
            weapon_like: true,
            triggers_shields: false,
            stages_death: false,
            scales_difficulty: false,
            mitigated: true,
            shield_drain: 0,
            first_attack: false,
            off_hand: false,
        };
        let hp_before_blow = world.snapshot().get(foe).unwrap().fighter.unwrap().hp;
        world.queue_pre_resolved(pc, foe, saber_blow);
        let mut q = TickInput::default();
        if snap.paused_by.is_some() {
            q.act(Seat(0), Action::Resume);
        }
        q.act(
            Seat(0),
            Action::Mod {
                mod_index: 0,
                tag: 1, // queue_push
                payload: attack_payload(foe.0),
            },
        );
        tick += 1;
        let mut snap = step_at(&mut world, tick, &q);
        let hp_after_blow = snap.get(foe).unwrap().fighter.unwrap().hp;
        // `sith-bleed` rules/balance.toml sets `saber_bonus` (> 0%), so the
        // 10 HP (1000 hundredths) DealCombatBlow must deal strictly MORE than 1000 hundredths!
        assert!(
            hp_before_blow - hp_after_blow > 1000,
            "DealCombatBlow must flow through sith-bleed kjk_on_damage (delta = {})",
            hp_before_blow - hp_after_blow
        );

        // 2. Step 1.5 s (~100 ticks), unpausing any RTwP autopause, and verify:
        //    - bleed ticks deterministically (foe HP decreases by at least 4 HP from bleed)
        //    - RTwP combat rounds also advance cleanly with zero stage/component conflicts!
        for _ in 0..100 {
            tick += 1;
            let mut inp = TickInput::default();
            if snap.paused_by.is_some() {
                inp.act(Seat(0), Action::Resume);
            }
            snap = step_at(&mut world, tick, &inp);
        }
        let hp_after_soak = snap.get(foe).unwrap().fighter.unwrap().hp;
        assert!(
            hp_after_soak <= hp_after_blow - 400,
            "stacked sith-bleed kjk_component_tick + RTwP must tick bleed damage ({hp_after_blow} -> {hp_after_soak})"
        );
        assert!(
            world.mod_components().get(bleed_table, foe).is_some(),
            "bleed component remains active within its 12 s window"
        );

        // 3. Re-run the exact same sequence on a second world -> bit-exact authority_hash!
        let mut world2 =
            SimWorld::from_snapshot(&start, level.with_mods(Some(hooks))).expect("world2");
        let mut tick2 = start.tick;
        tick2 += 1;
        step_at(&mut world2, tick2, &on);
        apply_bleed(&mut world2);
        world2.queue_pre_resolved(pc, foe, saber_blow);
        tick2 += 1;
        let mut snap2 = step_at(&mut world2, tick2, &q);
        for _ in 0..100 {
            tick2 += 1;
            let mut inp = TickInput::default();
            if snap2.paused_by.is_some() {
                inp.act(Seat(0), Action::Resume);
            }
            snap2 = step_at(&mut world2, tick2, &inp);
        }
        assert_eq!(
            snap.authority_hash(),
            snap2.authority_hash(),
            "stacked RTwP + sith-bleed must be bit-exact deterministic"
        );

        // 4. Step BOTH view WASMs (`kotor_classic_rtwp_view` + `sith_bleed_hud`)
        //    and check zero bus key collisions AND K1 vs TSL hostile cursor icons!
        let wasm_host = Host::with_cache(None).expect("wasm host");
        let rtwp_val = validate_view(RTWP_ID, &stack.rtwp_view_wasm).expect("valid rtwp view");
        let rtwp_compiled =
            CompiledView::compile(&wasm_host, &rtwp_val).expect("compile rtwp view");
        let mut rtwp_view = ViewGuest::new(
            rtwp_compiled,
            ViewGuestConfig {
                mod_id: RTWP_ID.into(),
                components: vec![format!("{RTWP_ID}:rtwp_hud_sync")],
                targets: vec![RTWP_ID.into()],
                notices: vec![RTWP_ID.into()],
                ..ViewGuestConfig::default()
            },
        )
        .expect("rtwp view guest");
        let bleed_val =
            validate_view(BLEED_HUD_ID, &stack.bleed_hud_wasm).expect("valid bleed hud view");
        let bleed_compiled =
            CompiledView::compile(&wasm_host, &bleed_val).expect("compile bleed hud view");
        let mut bleed_view = ViewGuest::new(
            bleed_compiled,
            ViewGuestConfig {
                mod_id: BLEED_HUD_ID.into(),
                components: vec![format!("{BLEED_ID}:bleed")],
                ..ViewGuestConfig::default()
            },
        )
        .expect("bleed hud view guest");

        for (is_tsl, expected_hostile_cursor) in
            [(true, cursor_icon::KILL), (false, cursor_icon::ATTACK)]
        {
            let mut hud_row = vec![0u8; 32];
            hud_row[0] = 1;
            hud_row[1] = 1 | (u8::from(is_tsl) << 2);
            let mut bleed_row = vec![0u8; 8];
            bleed_row.copy_from_slice(&15_000u64.to_le_bytes());

            let frame_input = Arc::new(ViewFrameInput {
                sim_tick: 10,
                info: ViewFrameInfo {
                    view_ms: 2000,
                    own_entity: 1,
                    target_entity: 20,
                    entity_count: 2,
                    flags: frame_flags::MODE_ACTIVE | if is_tsl { frame_flags::TSL } else { 0 },
                    ..Default::default()
                },
                entities: vec![
                    ViewEntity {
                        id: 1,
                        flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::PARTY,
                        ..Default::default()
                    },
                    ViewEntity {
                        id: 20,
                        flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::HOSTILE,
                        pos: [5.0, 0.0, 0.0],
                        ..Default::default()
                    },
                ],
                components: BTreeMap::from([
                    (format!("{RTWP_ID}:rtwp_hud_sync"), vec![(1, hud_row)]),
                    (format!("{BLEED_ID}:bleed"), vec![(20, bleed_row)]),
                ]),
                pointer: ViewPointerState {
                    cursor_x: 300.0,
                    cursor_y: 200.0,
                    flags: pointer_flags::IN_WINDOW,
                    ..Default::default()
                },
                world_picker: Some(Arc::new(|_, _, _| WorldPickResult {
                    hit_kind: pick_kind::ACTOR,
                    entity_id: 20,
                    object_kind: pick_object_kind::CREATURE,
                    flags: pick_flags::HOSTILE,
                    ..Default::default()
                })),
                projector: Some(Arc::new(|_| {
                    Some(ViewScreenPoint {
                        x: 300.0,
                        y: 200.0,
                        depth: 5.0,
                        nx: 0.0,
                        ny: 0.0,
                        // The game's projector marks a point inside the
                        // window as on the screen, and the view module draws
                        // a reticle only there.
                        flags: screen_flags::IN_FRONT | screen_flags::ON_SCREEN,
                    })
                })),
                mode_active_mods: BTreeSet::from([RTWP_ID.to_string()]),
                ..Default::default()
            });

            let rtwp_out = match rtwp_view.step(Arc::clone(&frame_input)) {
                ViewStepResult::Ok(o) => o,
                other => panic!("rtwp view failed: {other:?}"),
            };
            let bleed_out = match bleed_view.step(frame_input) {
                ViewStepResult::Ok(o) => o,
                other => panic!("bleed hud view failed: {other:?}"),
            };
            assert_eq!(
                rtwp_out.cursor.as_ref().and_then(|c| c.icon.as_deref()),
                Some(expected_hostile_cursor),
                "is_tsl={is_tsl}: hostile cursor"
            );
            assert_eq!(
                rtwp_out.bus_writes.get("reticle_icon"),
                Some(&ViewBusValue::Icon(Some("hostilereticle".to_string()))),
                "is_tsl={is_tsl}: reticle_icon"
            );
            // Both view mods live in their own mod namespaces with zero key collisions.
            assert!(!rtwp_out.bus_writes.is_empty());
            assert!(!bleed_out.bus_writes.is_empty());
        }
    }

    /// 2-Player Co-op RTwP Full Session Soak:
    /// - Host (Seat 0, `net::Server`) + Guest (Seat 1, `net::Client`) running
    ///   the real compiled `mods/kotor-classic-rtwp` WASM module.
    /// - Pause replicated via `Message::Hold`, Guest queues zero-dt paused
    ///   combat actions, Guest's Resume ends Host's pause, and Host's Resume
    ///   ends Guest's pause.
    /// - Multi-round d20 combat soak (2+ full 3-second KOTOR combat rounds).
    /// - Live mid-combat switch `RTwP -> JA -> RTwP`.
    /// - Bit-exact Host/Guest `authority_hash` equality AND `rtwp_hud_sync`
    ///   (32 B/entity) + wire delta bandwidth well within LAN budget.
    #[test]
    fn coop_rtwp_two_player_soak_pause_mode_switch_and_bandwidth() {
        let Some(stack) = build_stack() else {
            return;
        };

        let solved = vec![SolvedMod {
            manifest: ModManifest::from_file(&stack.rtwp_root.join("mod.toml"))
                .expect("rtwp manifest"),
            root: stack.rtwp_root.clone(),
            profile_index: None,
        }];
        let indices = record::sim_mod_indices(&solved);
        let inputs = mod_hooks::resolve_inputs_with_indices(&solved, &indices).expect("inputs");
        let components =
            mod_hooks::resolve_components_with_indices(&solved, &indices).expect("components");
        let modules = mod_hooks::wasm_mods_with_indices(&solved, &indices).expect("modules");
        let kv = mod_hooks::resolve_kv_specs(&solved, &indices).expect("kv");
        let mut book = rules::RuleBook::defaults();
        book.apply_mod_toml(
            &std::fs::read_to_string(stack.rtwp_root.join("rules/rtwp.toml")).expect("rules"),
            RTWP_ID,
        )
        .expect("rules");
        let hooks: Arc<dyn ModHooks> = Arc::new(
            mod_hooks::hooks_of_full(
                &book,
                &modules,
                &|_, _| None,
                [0x77; 32],
                &inputs,
                &components,
            )
            .expect("rtwp hooks")
            .with_state_metadata(kv, Vec::new())
            .with_mod_settings(mod_hooks::resolve_settings_with_indices(&solved, &indices)),
        );
        let hud_sync_table = components
            .iter()
            .position(|c| c.mod_id == RTWP_ID && c.component_id == "rtwp_hud_sync")
            .expect("rtwp_hud_sync table");

        // Build a 2-seat fight from the crowd scenario (keeping Seat 0, Seat 1, and hostiles).
        let (base_level, mut start) = sim::timing::crowd(6, true, 0);
        start.seats_held = 2;
        let level = base_level.with_mods(Some(Arc::clone(&hooks)));
        let mut host_world = SimWorld::from_snapshot(&start, level.clone()).expect("host world");
        let mut mirror_world =
            SimWorld::from_snapshot(&start, level.clone()).expect("guest mirror world");

        let host_pc = start.body(Seat(0)).expect("seat 0").id;
        let guest_pc = start.body(Seat(1)).expect("seat 1").id;
        let foe = start
            .entities
            .iter()
            .find(|e| {
                !matches!(e.kind, sim::Kind::Avatar(_))
                    && e.fighter.as_ref().is_some_and(|f| f.alive())
            })
            .expect("hostile")
            .id;

        // Wire up a real sans-IO net::Server (Host) + net::Client (Guest) pair.
        const HOST_PEER: Peer = Peer::Local(0);
        const GUEST_PEER: Peer = Peer::Local(1);
        let mk_creds = |name: &str| Credentials {
            build: "phase5-7-soak".to_string(),
            rules_edition: 0,
            sync_capable: false,
            games: Vec::new(),
            name: name.to_string(),
            reconnect: None,
            client_mods: net::wire::ClientModsSummary::default(),
        };
        let mut server = Server::new(
            ServerConfig {
                seats: 2,
                rate: TickRate::default(),
                every: 2,
                link: LinkConfig::default(),
                load_wait_us: 1_000_000,
                secret: [0x57; 32],
                join_key: None,
                credentials: mk_creds("host"),
                stances: Vec::new(),
                collision: 1,
                quorum_percent: 100,
            },
            LevelRequest::Stage(level.id()),
        );
        let mut now = NetTime(1_000);
        let mut tick = start.tick;
        server.stepped_shared(now, &TickInput::default(), Arc::new(start.clone()));

        let mut client = Client::connect(
            mk_creds("guest"),
            HOST_PEER,
            77,
            now,
            ClientConfig::default(),
        )
        .expect("client connects");
        client.in_process();

        let pump = |server: &mut Server,
                    client: &mut Client,
                    now: &mut NetTime,
                    level: &Level,
                    held_events: &mut usize| {
            for _ in 0..8 {
                let mut moved = false;
                while let Some((_, bytes)) = server.poll_transmit(*now) {
                    client.receive(*now, HOST_PEER, &bytes);
                    moved = true;
                }
                while let Some(ev) = client.poll_event() {
                    if matches!(ev, ClientEvent::Held { .. }) {
                        *held_events += 1;
                    }
                }
                if client.awaits_level() {
                    client.provide_level(*now, Ok(level.clone()));
                }
                while let Some((_, bytes)) = client.poll_transmit(*now) {
                    server.receive(*now, GUEST_PEER, &bytes);
                    moved = true;
                }
                if !moved {
                    break;
                }
                *now = now.plus(2_000);
            }
        };

        let mut held_events = 0usize;
        pump(&mut server, &mut client, &mut now, &level, &mut held_events);
        assert!(client.seat().is_some(), "guest joined and received seat");

        // Helper: step Host + mirror world identically, feed snapshot into Server,
        // pump packets to Guest, and assert bit-exact authority_hash parity.
        let mut last_snap;
        let step_both = |host_world: &mut SimWorld,
                         mirror_world: &mut SimWorld,
                         server: &mut Server,
                         client: &mut Client,
                         now: &mut NetTime,
                         tick: &mut u64,
                         input: &TickInput,
                         held_events: &mut usize|
         -> Snapshot {
            *tick += 1;
            let dt = TickRate::default().msec(*tick);
            *now = now.plus(u64::from(dt) * 1000);
            let h = step(host_world, *tick, input, dt, StepReason::Authority);
            let m = step(mirror_world, *tick, input, dt, StepReason::Authority);
            assert_eq!(
                h.authority_hash(),
                m.authority_hash(),
                "tick {}: host and guest mirror diverged",
                *tick
            );
            server.stepped_shared(*now, input, Arc::new(h.clone()));
            pump(server, client, now, &level, held_events);
            h
        };

        // 1. Activate Classic KOTOR RTwP.
        let init_in = acts(&[(
            Seat(0),
            Action::SetModMode {
                mod_index: 0,
                active: true,
            },
        )]);
        last_snap = step_both(
            &mut host_world,
            &mut mirror_world,
            &mut server,
            &mut client,
            &mut now,
            &mut tick,
            &init_in,
            &mut held_events,
        );
        assert!(last_snap.active_sim_modes.contains(&0));

        // 2. Host pauses -> Replicate pause with `server.hold()` (Message::Hold) ->
        //    Guest queues zero-dt attack while paused -> Guest's Resume ends it!
        last_snap = step_both(
            &mut host_world,
            &mut mirror_world,
            &mut server,
            &mut client,
            &mut now,
            &mut tick,
            &acts(&[(Seat(0), Action::Break)]),
            &mut held_events,
        );
        assert!(last_snap.paused_by.is_some());
        server.hold();
        pump(&mut server, &mut client, &mut now, &level, &mut held_events);
        assert!(held_events >= 1, "guest must receive Message::Hold");
        assert!(!client.running(), "client pauses prediction while held");
        assert_eq!(
            client.authority().expect("held snapshot").hash(),
            last_snap.hash(),
            "guest wire snapshot hash must match host bit-for-bit on Message::Hold"
        );
        assert!(
            client
                .authority()
                .expect("held snapshot")
                .authority_components
                .is_empty(),
            "authority_only rtwp_actor must never leak over the wire to clients"
        );

        // Zero-dt paused queue edit by Guest (Seat 1) & Host (Seat 0) replicated via Hold.
        let paused_edits = acts(&[
            (
                Seat(0),
                Action::Mod {
                    mod_index: 0,
                    tag: 1,
                    payload: attack_payload(foe.0),
                },
            ),
            (
                Seat(1),
                Action::Mod {
                    mod_index: 0,
                    tag: 1,
                    payload: attack_payload(foe.0),
                },
            ),
        ]);
        let paused_t = last_snap.time_ms;
        // Release briefly to admit the zero-dt step into Server's ring, then hold again
        // (matching solo::Hosted zero-dt paused step replication).
        server.release(now);
        last_snap = step_both(
            &mut host_world,
            &mut mirror_world,
            &mut server,
            &mut client,
            &mut now,
            &mut tick,
            &paused_edits,
            &mut held_events,
        );
        assert_eq!(last_snap.time_ms, paused_t, "paused edit is zero-dt");
        server.hold();
        pump(&mut server, &mut client, &mut now, &level, &mut held_events);
        assert_eq!(
            client.authority().expect("post-edit held snapshot").hash(),
            last_snap.hash(),
            "zero-dt paused queue edits must replicate bit-identically via Message::Hold"
        );

        // Verify rtwp_hud_sync payload is strictly 32 bytes per entity!
        for actor in [host_pc, guest_pc] {
            if let Some(row) = host_world.mod_components().get(hud_sync_table, actor) {
                assert_eq!(row.len(), 32, "rtwp_hud_sync must stay 32 bytes");
            }
        }

        // Guest's Resume ends the host's pause immediately!
        server.release(now);
        last_snap = step_both(
            &mut host_world,
            &mut mirror_world,
            &mut server,
            &mut client,
            &mut now,
            &mut tick,
            &acts(&[(Seat(1), Action::Resume)]),
            &mut held_events,
        );
        assert_eq!(last_snap.paused_by, None, "guest's Resume ends host pause");

        // Second pause by Guest -> Host's Resume ends it.
        last_snap = step_both(
            &mut host_world,
            &mut mirror_world,
            &mut server,
            &mut client,
            &mut now,
            &mut tick,
            &acts(&[(Seat(1), Action::Break)]),
            &mut held_events,
        );
        assert!(last_snap.paused_by.is_some());
        last_snap = step_both(
            &mut host_world,
            &mut mirror_world,
            &mut server,
            &mut client,
            &mut now,
            &mut tick,
            &acts(&[(Seat(0), Action::Resume)]),
            &mut held_events,
        );
        assert_eq!(last_snap.paused_by, None, "host's Resume ends guest pause");

        // 3. Multi-round d20 combat soak (~6.4 seconds at 125 Hz across 2+ full 3s KOTOR rounds),
        //    measuring wire bytes sent to Guest!
        let bytes_before = server
            .stats()
            .connections
            .first()
            .map_or(0, |c| c.link.bytes_sent);
        let soak_start_ms = last_snap.time_ms;
        for _ in 0..800 {
            let inp = if last_snap.paused_by.is_some() {
                acts(&[(Seat(0), Action::Resume)])
            } else {
                TickInput::default()
            };
            last_snap = step_both(
                &mut host_world,
                &mut mirror_world,
                &mut server,
                &mut client,
                &mut now,
                &mut tick,
                &inp,
                &mut held_events,
            );
        }
        let elapsed_s = ((last_snap.time_ms - soak_start_ms) as f64 / 1000.0).max(0.1);
        assert!(
            elapsed_s >= 6.0,
            "soak must span at least 2 full 3-second KOTOR rounds ({elapsed_s:.2} s)"
        );
        let bytes_after = server
            .stats()
            .connections
            .first()
            .map_or(0, |c| c.link.bytes_sent);
        let bytes_per_sec = (bytes_after.saturating_sub(bytes_before)) as f64 / elapsed_s;
        // LAN bandwidth budget: delta snapshots + 32 B rtwp_hud_sync must stay
        // comfortably under 256 KB/s (typically ~15-60 KB/s on LAN).
        assert!(
            bytes_per_sec < 256.0 * 1024.0,
            "co-op RTwP bandwidth exceeded LAN budget: {bytes_per_sec:.0} B/s"
        );

        // 4. Mid-combat live switch: RTwP -> JA/Advanced -> RTwP!
        last_snap = step_both(
            &mut host_world,
            &mut mirror_world,
            &mut server,
            &mut client,
            &mut now,
            &mut tick,
            &acts(&[(
                Seat(0),
                Action::SetModMode {
                    mod_index: 0,
                    active: false,
                },
            )]),
            &mut held_events,
        );
        assert!(last_snap.active_sim_modes.is_empty(), "switched to JA mode");
        for _ in 0..30 {
            let inp = if last_snap.paused_by.is_some() {
                acts(&[(Seat(0), Action::Resume)])
            } else {
                TickInput::default()
            };
            last_snap = step_both(
                &mut host_world,
                &mut mirror_world,
                &mut server,
                &mut client,
                &mut now,
                &mut tick,
                &inp,
                &mut held_events,
            );
        }
        last_snap = step_both(
            &mut host_world,
            &mut mirror_world,
            &mut server,
            &mut client,
            &mut now,
            &mut tick,
            &acts(&[(
                Seat(0),
                Action::SetModMode {
                    mod_index: 0,
                    active: true,
                },
            )]),
            &mut held_events,
        );
        assert!(
            last_snap.active_sim_modes.contains(&0),
            "switched back to Classic KOTOR RTwP mid-combat"
        );
        for _ in 0..30 {
            let inp = if last_snap.paused_by.is_some() {
                acts(&[(Seat(0), Action::Resume)])
            } else {
                TickInput::default()
            };
            last_snap = step_both(
                &mut host_world,
                &mut mirror_world,
                &mut server,
                &mut client,
                &mut now,
                &mut tick,
                &inp,
                &mut held_events,
            );
        }

        // 5. Final Hold flush + bit-exact authority hash equality over the wire!
        server.hold();
        pump(&mut server, &mut client, &mut now, &level, &mut held_events);
        let guest_auth = client.authority().expect("guest received final snapshot");
        assert_eq!(
            guest_auth.active_sim_modes, last_snap.active_sim_modes,
            "guest synced active_sim_modes"
        );
        assert_eq!(
            guest_auth.hash(),
            last_snap.hash(),
            "guest wire snapshot hash must match host bit-for-bit after full soak & mode switch"
        );
        assert_eq!(
            host_world.snapshot().authority_hash(),
            mirror_world.snapshot().authority_hash(),
            "host and guest mirror authority_hash must match bit-for-bit"
        );
        assert!(
            held_events >= 3,
            "expected at least 3 replicated Message::Hold events ({held_events})"
        );
    }
}

/// A real module's placed-object indices exceed `collision::Level::entities().count()`
/// because non-brush placeables and trigger/non-brush doors occupy indices too.
/// `sim_v7::collect_door_states` must map objects via `Level::states` (never raw
/// `object.index`) so activating a `ground_nav` mod or emitting `ForceLeap`
/// / `has_los` never panics in `collision::Level::with_states`.
#[test]
fn sim_v7_door_states_match_collision_slots_on_sparse_module() {
    use sim::module::{ModuleData, ObjectKind, Opens, Spot};

    struct ProbeState {
        a: u32,
        b: u32,
        emit_leap: bool,
        los: Option<bool>,
        leap_cmd: Option<Result<(), i32>>,
    }
    struct ProbeHook(Arc<Mutex<ProbeState>>);
    impl CombatTickHook for ProbeHook {
        fn combat_tick(&self, _ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
            let (a, b, emit_leap) = {
                let st = self.0.lock().unwrap();
                (st.a, st.b, st.emit_leap)
            };
            let los = host.has_los(a, b);
            let leap_cmd = if emit_leap {
                Some(host.emit_sim_cmd(
                    0,
                    ValidatedSimCmd::ForceLeap(SimCmdForceLeap {
                        kind: sim_cmd::FORCE_LEAP,
                        flags: 0,
                        actor: a,
                        target: b,
                        range_m: 15.0,
                    }),
                ))
            } else {
                None
            };
            let mut st = self.0.lock().unwrap();
            st.los = los;
            if leap_cmd.is_some() {
                st.leap_cmd = leap_cmd;
                st.emit_leap = false;
            }
        }
    }
    struct ProbeMods {
        specs: Vec<SimModeSpec>,
        state: Arc<Mutex<ProbeState>>,
    }
    impl ModHooks for ProbeMods {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks {
                sim_modes: self.specs.clone(),
                ..Hooks::default()
            };
            hooks
                .combat_tick
                .insert(
                    HookKey {
                        priority: 0,
                        mod_index: 0,
                        entry: 0,
                    },
                    Box::new(ProbeHook(Arc::clone(&self.state))),
                )
                .unwrap();
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0x59; 32]
        }
        fn sim_modes(&self) -> &[SimModeSpec] {
            &self.specs
        }
    }

    let mut builder = collision::LevelBuilder::new();
    builder.aabb(
        [-10.0, -10.0, -1.0],
        [10.0, 10.0, 0.0],
        collision::Tag::level(collision::Contents::SOLID, 1),
    );
    builder.aabb(
        [-0.25, -4.0, 0.0],
        [0.25, 4.0, 3.0],
        collision::Tag {
            contents: collision::Contents::SOLID,
            surface: collision::Surface::default(),
            entity: Some(2),
            states: 1 << 0,
        },
    );
    let col_level = Arc::new(builder.build());
    assert_eq!(
        col_level.entities().collect::<Vec<_>>(),
        vec![2],
        "only placed object index 2 owns a collision brush"
    );

    let placeable = |tag: &str, pos: [f32; 3]| ObjectData {
        kind: ObjectKind::Placeable,
        tag: tag.to_string(),
        ..ObjectData::unknown(tag, pos, 0.0)
    };
    let door = |tag: &str, pos: [f32; 3]| ObjectData {
        kind: ObjectKind::Door,
        tag: tag.to_string(),
        opens: Opens::Yes,
        ..ObjectData::unknown(tag, pos, 0.0)
    };
    let mut foe = ObjectData::creature("foe", "foe", [3.0, 0.0, 0.0], Sheet::dev_soldier());
    foe.faction = 1;

    let module = ModuleData {
        minutes_per_hour: 0,
        game: "kjk".to_string(),
        name: "sparse_doors".to_string(),
        title: String::new(),
        area: "sparse_doors".to_string(),
        area_title: String::new(),
        area_tag: String::new(),
        entry: Spot {
            position: [-3.0, 0.0, 0.0],
            yaw: 0.0,
        },
        placements: vec![
            Placement::Own(placeable("p0", [-6.0, -6.0, 0.0])),
            Placement::Own(placeable("p1", [-6.0, 6.0, 0.0])),
            Placement::Own(door("brush_door", [0.0, 0.0, 0.0])),
            Placement::Own(placeable("p3", [6.0, -6.0, 0.0])),
            Placement::Own(placeable("p4", [6.0, 6.0, 0.0])),
            Placement::Own(door("nonbrush_door", [8.0, 8.0, 0.0])),
            Placement::Own(foe),
        ],
        templates: Default::default(),
        repute: Default::default(),
        force_costs: Vec::new(),
        force_items: Vec::new(),
        globals: BTreeMap::new(),
        module_scripts: Vec::new(),
        area_scripts: Vec::new(),
        players: 1,
        map: None,
        traps: Vec::new(),
        bags: Vec::new(),
        area_stealth: Default::default(),
        ranges: Default::default(),
        force: Default::default(),
        disable_transit: false,
        unescapable: false,
        encounter_tables: Default::default(),
    };

    let state = Arc::new(Mutex::new(ProbeState {
        a: 0,
        b: 0,
        emit_leap: false,
        los: None,
        leap_cmd: None,
    }));
    let hooks = Arc::new(ProbeMods {
        specs: vec![SimModeSpec {
            mod_index: 0,
            caps: sim::hooks::ModeCaps::COMBAT_ACTION,
            ground_nav: true,
            switchable: true,
        }],
        state: Arc::clone(&state),
    });
    let level = Level::new(
        "sparse_doors",
        col_level,
        Arc::new(sim::motion::AnimTable::stand_in()),
    )
    .with_module(module)
    .with_mods(Some(hooks));

    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("sparse world");
    let snap = world.snapshot();
    let pc = snap.body(Seat(0)).expect("pc").id;
    let foe_id = snap
        .entities
        .iter()
        .find(|e| !matches!(e.kind, sim::Kind::Avatar(_)) && e.fighter.is_some())
        .expect("foe")
        .id;
    {
        let mut st = state.lock().unwrap();
        st.a = pc.0;
        st.b = foe_id.0;
    }

    // Closed door at placed index 2 (non-brush door at index 5 pushes max index to 5):
    // activating the mode (`F7` -> SetModMode) and stepping combat_tick must not panic,
    // and closed door brush blocks LOS.
    let on = acts(&[(
        Seat(0),
        Action::SetModMode {
            mod_index: 0,
            active: true,
        },
    )]);
    step_at(&mut world, 1, &on);
    step_at(&mut world, 2, &TickInput::default());
    assert_eq!(
        state.lock().unwrap().los,
        Some(false),
        "closed brush door at index 2 must block LOS"
    );

    // Open door (state 1): LOS clears and `SimCmdForceLeap` (`ground_nav` door lookup) runs without panicking.
    let mut open_snap = world.snapshot();
    let door_obj = open_snap
        .entities
        .iter_mut()
        .find(|e| matches!(e.kind, sim::Kind::Object(ObjectKind::Door, 2)))
        .and_then(|e| e.object.as_mut())
        .expect("brush door entity in snapshot");
    door_obj.state = 1;
    door_obj.opening_ms = 0;

    let mut open_world = SimWorld::from_snapshot(&open_snap, level).expect("open door world");
    {
        let mut st = state.lock().unwrap();
        st.los = None;
        st.emit_leap = true;
    }
    let after_snap = step_at(&mut open_world, open_snap.tick + 1, &TickInput::default());
    let st = state.lock().unwrap();
    assert_eq!(st.los, Some(true), "open door at index 2 must allow LOS");
    assert_eq!(st.leap_cmd, Some(Ok(())), "ForceLeap command accepted");
    assert!(
        !after_snap.force_leaps.is_empty(),
        "ForceLeap arc started through open doorway"
    );
}
