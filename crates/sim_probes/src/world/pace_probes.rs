//! The probes of KOTOR's pace out of a fight (`kjk sim probes pace`;
//! `world::move_actors`, `walk::paced`), on the proving ground with K1's
//! `creaturespeed.2da` rows `PLAYER` (3.20 m/s walk, 5.40 run) and
//! `DEFAULT`, and its persona's `appearance.2da` row walking at 1.813
//! (`driveanimwalk`, K1's men), no install. The player runs at 5.40 m/s out
//! of a fight and walks at 1.813, its body's walk as KOTOR drives it; in one
//! (its weapon out) it runs at 5.40 too (`walking.pace.in_combat`; without
//! it at JA's 6.35, easing back to 5.40 over about half a second leaving
//! the fight); a companion following
//! it runs at its own body's run, 5.40. A body with HUGE's rates walks
//! at 5.00 playing the walk and runs at 10.00. Two companions put on one
//! spot part, and following the player each keeps its own side of it
//! (`world::minds::follow_slot`). A companion keeps following a player in
//! the air of a Force jump.

use super::SimWorld;
use crate::combat::Sheet;
use crate::combat::ai::Mind;
use crate::input::{Command, Seat, TickInput, buttons};
use crate::math::{DetFloat as _, fmax};
use crate::module::{Body, ObjectData, ObjectKind, Placement};
use crate::probe::{Checks, check};
use crate::snapshot::{Kind, SimId};
use crate::{Snapshot, StepReason, WorldConfig};

/// A step's milliseconds.
const STEP_MS: u64 = 8;

/// A creature body at `creaturespeed.2da`'s `NORMAL` row.
pub(super) fn body() -> Body {
    Body {
        appearance: 0,
        size: 3,
        movement: 4,
        walk_mps: 1.7,
        run_mps: 5.4,
        head_arc_h: 0.0,
        bag: 0,
        destroy_ms: 0,
        fade_ms: None,
        bulk: None,
    }
}

struct Run {
    world: SimWorld,
    level: crate::Level,
    last: Snapshot,
    host: SimId,
    buddy: SimId,
    buddies: Vec<SimId>,
}

impl Run {
    /// The ground with `player` as the `PLAYER` row's walk and run (m/s).
    fn new(player: (f32, f32)) -> Result<Run, String> {
        Run::driven(player, MAN_WALK)
    }

    /// `new`'s, its persona's body walking at `drive` (m/s).
    fn driven(player: (f32, f32), drive: f32) -> Result<Run, String> {
        Run::with_body(player, (1, drive), body())
    }

    /// `new`'s with `count` companions, all on the one spot.
    fn with(player: (f32, f32), count: usize) -> Result<Run, String> {
        Run::with_body(player, (count, MAN_WALK), body())
    }

    /// `new`'s, the persona's body stepping with `footstepsounds.2da` row
    /// `footstep` and whether its body stays grounded.
    fn grounded(footstep: u8, grounded: bool) -> Result<Run, String> {
        Run::built(((3.2, 5.4), footstep, grounded), (1, MAN_WALK), body())
    }

    /// `with`'s (with the persona's body's walk, `drive`), the companions'
    /// bodies `made`.
    fn with_body(player: (f32, f32), count: (usize, f32), made: Body) -> Result<Run, String> {
        Run::built((player, crate::script::NO_FOOTSTEPS, false), count, made)
    }

    /// `with_body`'s, the persona's body stepping with `footstepsounds.2da`
    /// row `footstep` and whether it stays grounded.
    fn built(
        (player, footstep, grounded): ((f32, f32), u8, bool),
        (count, drive): (usize, f32),
        made: Body,
    ) -> Result<Run, String> {
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
        // 3 m behind the player, who arrives at (-4, 0) in the room's
        // frame and runs off the other way.
        let at = crate::determinism::ground_point(-4.0, -3.0, 0.0);
        for _ in 0..count {
            data.placements.push(Placement::Own(ObjectData {
                sheet: Some(Sheet::dev_soldier()),
                body: Some(made),
                ..ObjectData::bare(ObjectKind::Creature, "buddy", at)
            }));
        }
        let rates = crate::script::MoveRates {
            player: Some(player),
            default: Some((1.7, 5.4)),
        };
        let library = crate::probe::library("", Vec::<(String, _)>::new())
            .with_move_rates(rates)
            .with_drive_walks(
                (0..=PLAYER_APPEARANCE)
                    .map(|row| if row == PLAYER_APPEARANCE { drive } else { 0.0 })
                    .collect(),
            )
            .with_footsteps(
                (0..=PLAYER_APPEARANCE)
                    .map(|row| match row {
                        PLAYER_APPEARANCE => footstep,
                        _ => crate::script::NO_FOOTSTEPS,
                    })
                    .collect(),
            )
            .with_grounded(
                (0..=PLAYER_APPEARANCE)
                    .map(|row| row == PLAYER_APPEARANCE && grounded)
                    .collect(),
            );
        // The navigation mesh over the half the player arrives in.
        let [a, b, c, d] = [[-7.5, -5.5], [-0.5, -5.5], [-0.5, 5.5], [-7.5, 5.5]]
            .map(|[x, y]| crate::determinism::ground_point(x, y, 0.0));
        let mut nav = collision::nav::NavMesh::build(
            &[[a, b, c], [a, c, d]],
            crate::walk::CLEARANCE * collision::UNIT,
        );
        if let Some(level) = ground.collision().level() {
            nav.mark(level);
        }
        let level = ground.with_module(data).with_scripts(library).with_nav(nav);
        let mut world =
            SimWorld::new(WorldConfig::one_seat(), level.clone()).map_err(|e| e.to_string())?;
        world.set_persona(crate::persona::Persona {
            slot: crate::PcSlot(0),
            appearance: PLAYER_APPEARANCE,
            gender: crate::persona::MALE,
            portrait: 0,
            name: String::new(),
        });
        let mut start = world.snapshot();
        let host = start.body(Seat(0)).ok_or("no host")?.id;
        let buddies: Vec<SimId> = start
            .entities
            .iter()
            .filter(|entity| {
                entity.fighter.is_some() && entity.kind != Kind::Avatar(crate::PcSlot(0))
            })
            .map(|entity| entity.id)
            .collect();
        let buddy = *buddies.first().ok_or("no buddy")?;
        for entity in &mut start.entities {
            if buddies.contains(&entity.id)
                && let Some(fighter) = entity.fighter.as_mut()
            {
                fighter.mind = Mind::companion(Seat(0));
            }
        }
        let world = SimWorld::from_snapshot(&start, level.clone()).map_err(|e| e.to_string())?;
        Ok(Run {
            world,
            level,
            last: start,
            host,
            buddy,
            buddies,
        })
    }

    /// `ms` of the host sending `command`.
    fn hold(&mut self, command: Command, ms: u64) {
        for _ in 0..ms / STEP_MS {
            let mut input = TickInput::default();
            input.insert(Seat(0), command);
            let tick = self.last.tick + 1;
            self.last = crate::step(
                &mut self.world,
                tick,
                &input,
                STEP_MS as u32,
                StepReason::Authority,
            );
        }
    }

    /// The host's fight until `ms` from now (0: none), as a blow sets it.
    fn fight_for(&mut self, ms: u64) -> Result<(), String> {
        let mut snapshot = self.last.clone();
        let now = snapshot.time_ms;
        // The companion, measured, keeps out of the player's way.
        snapshot.entities.retain(|entity| entity.id != self.buddy);
        for entity in &mut snapshot.entities {
            if entity.id == self.host
                && let Some(fighter) = entity.fighter.as_mut()
            {
                fighter.combat_until = now + ms;
            }
        }
        self.world =
            SimWorld::from_snapshot(&snapshot, self.level.clone()).map_err(|e| e.to_string())?;
        self.last = snapshot;
        Ok(())
    }

    /// `who`'s legs' animation.
    fn legs(&self, who: SimId) -> Option<crate::motion::Anim> {
        self.last
            .entities
            .iter()
            .find(|entity| entity.id == who)
            .and_then(|entity| entity.player)
            .map(|ps| ps.legs.anim)
    }

    /// `who`'s origin (units).
    fn origin(&self, who: SimId) -> Option<crate::math::Vec3> {
        let entity = self.last.entities.iter().find(|entity| entity.id == who)?;
        entity.player.map(|ps| ps.origin)
    }

    /// `who`'s ground speed (m/s).
    fn speed(&self, who: SimId) -> f32 {
        self.last
            .entities
            .iter()
            .find(|entity| entity.id == who)
            .map_or(0.0, |entity| crate::math::flat_length(entity.velocity))
    }
}

/// The player's persona's `appearance.2da` row, its `driveanimwalk` set,
/// the rows before it blank; K1's men's walk (m/s).
const PLAYER_APPEARANCE: u16 = 2;
const MAN_WALK: f32 = 1.813;

/// Facing `yaw`, the keys at `forward`, walking or not.
fn keys(yaw: f32, forward: i8, walk: bool) -> Command {
    Command {
        angles: [0, crate::math::degrees_to_short(yaw), 0],
        forward,
        buttons: if walk { buttons::WALKING } else { 0 },
        ..Command::default()
    }
}

/// Within 0.06 m/s of `want`.
fn near(speed: f32, want: f32) -> bool {
    (speed - want).abs() < 0.06
}

pub fn probes() -> Checks {
    let mut run = match Run::new((3.2, 5.4)) {
        Ok(run) => run,
        Err(error) => return vec![("pace_ground", Err(error))],
    };
    let mut checks: Checks = Vec::new();
    let mut put = |name: &'static str, ok: bool, what: String| checks.push((name, check(ok, what)));
    // A body its appearance gives no movement (`moverate` NOMOVE: a
    // turret), its mind following the player, in a fight and out: it moves
    // not at all (Telos's hidden turrets ran at JA's pace in a fight).
    let immobile = Body {
        movement: 1,
        walk_mps: 0.0,
        run_mps: 0.0,
        ..body()
    };
    match Run::with_body((3.2, 5.4), (1, MAN_WALK), immobile) {
        Ok(mut still) => {
            let from = still.origin(still.buddy);
            still.hold(keys(90.0, 127, false), 704);
            let calm = still.origin(still.buddy);
            // Both in a fight now (JA's pace), the player running back.
            let mut snapshot = still.last.clone();
            let now = snapshot.time_ms;
            for entity in &mut snapshot.entities {
                if let Some(fighter) = entity.fighter.as_mut() {
                    fighter.combat_until = now + 60_000;
                }
            }
            let fought = SimWorld::from_snapshot(&snapshot, still.level.clone())
                .map_err(|e| e.to_string())
                .map(|world| {
                    still.world = world;
                    still.last = snapshot;
                    still.hold(keys(270.0, 127, false), 704);
                    still.origin(still.buddy)
                });
            let moved = |at: Option<crate::math::Vec3>| {
                from.zip(at).map(|(a, b)| crate::math::flat_distance(a, b))
            };
            let (calm, fought) = (moved(calm), fought.map(moved));
            // A unit or two: the step's settling where it stands.
            let still_enough = |d: Option<f32>| d.is_some_and(|d| d < 4.0);
            put(
                "immobile_body_never_moves",
                still_enough(calm) && fought.as_ref().is_ok_and(|d| still_enough(*d)),
                format!("moved {calm:?} units out of a fight, {fought:?} in one"),
            );
        }
        Err(error) => put("immobile_ground", false, error),
    }
    // Along the room's half, 12 m across (`determinism::proving_ground`):
    // away from the companion, then back. The keys' yaw turns from where
    // the player arrives facing, along the room.
    let (away, back) = (90.0, 270.0);
    run.hold(keys(away, 127, false), 704);
    let calm = run.speed(run.host);
    put(
        "player_runs_at_kotor_pace_out_of_a_fight",
        near(calm, 5.4),
        format!("{calm:.2} m/s, KOTOR's PLAYER run 5.40"),
    );
    let buddy = run.speed(run.buddy);
    put(
        "companion_follows_at_its_own_run",
        (buddy - 5.4).abs() < 0.1,
        format!("{buddy:.2} m/s, its body's run 5.40"),
    );
    run.hold(keys(back, 64, true), 504);
    let walk = run.speed(run.host);
    put(
        "player_walks_at_kotor_pace_out_of_a_fight",
        near(walk, MAN_WALK),
        format!("{walk:.2} m/s, its body's driveanimwalk 1.813, not the PLAYER row's 3.20"),
    );
    if let Err(error) = run.fight_for(60_000) {
        put("pace_fight", false, error);
    }
    run.hold(keys(back, 127, false), 304);
    let fighting = run.speed(run.host);
    let want = combat_run(5.4);
    put(
        "player_runs_at_combat_pace_in_a_fight",
        near(fighting, want),
        format!("{fighting:.2} m/s, the combat run {want:.2}"),
    );
    if let Err(error) = run.fight_for(0) {
        put("pace_calm", false, error);
    }
    run.hold(keys(back, 127, false), 104);
    let easing = run.speed(run.host);
    run.hold(keys(back, 127, false), 448);
    let eased = run.speed(run.host);
    // With the same pace in a fight there is nothing to ease down from.
    let eases = if rules::walking::pace::IN_COMBAT {
        near(easing, 5.4)
    } else {
        easing > 5.6 && easing < 6.35
    };
    put(
        "player_eases_to_kotor_pace_leaving_a_fight",
        eases && near(eased, 5.4),
        format!("{easing:.2} m/s 0.1 s after, {eased:.2} m/s 0.55 s after"),
    );
    // A body as fast as `creaturespeed.2da`'s HUGE row (5.00 walk, 10.00
    // run), its own walk as fast: its walk plays the walk however long its
    // keys, and its run is not held to JA's.
    let mut huge = match Run::driven((5.0, 10.0), 5.0) {
        Ok(run) => run,
        Err(error) => return vec![("pace_huge_ground", Err(error))],
    };
    huge.hold(keys(away, 64, true), 504);
    let (walk, legs) = (huge.speed(huge.host), huge.legs(huge.host));
    put(
        "fast_walk_plays_the_walk",
        near(walk, 5.0) && legs == Some(crate::motion::Anim::BOTH_WALK1),
        format!("{walk:.2} m/s, legs {legs:?}; KOTOR's walk 5.00"),
    );
    huge.hold(keys(back, 127, false), 504);
    let (run, legs) = (huge.speed(huge.host), huge.legs(huge.host));
    put(
        "fast_run_beyond_ja_run",
        near(run, 10.0) && legs == Some(crate::motion::Anim::BOTH_RUN1),
        format!("{run:.2} m/s, legs {legs:?}; KOTOR's run 10.00"),
    );
    formation(&mut put);
    speed_power(&mut put);
    keeps_pace(&mut put);
    follows_through_force_jump(&mut put);
    legless(&mut put);
    checks
}

/// A player driving a droid that rolls (T3-M4, `footstepsounds.2da` row 8),
/// floats (a probe droid, row 9), or walks as a creature-model droid (B-4D4,
/// row 2 with `grounded`) presses jump, then crouch: it never leaves the
/// ground and never crouches, so it cannot roll either
/// (`movement.body.legless_footsteps`, `movement.body.grounded_droid_footsteps`).
/// A player driving a full-body droid that walks on legs (HK-47, row 2 with
/// `grounded = false`) jumps and crouches as a man does. The Discord report
/// "T3 can jump" (Peragus): T3-M4 jumped at the jump key.
fn legless(put: &mut impl FnMut(&'static str, bool, String)) {
    const BODIES: [(&str, u8, bool, bool); 4] = [
        ("rolling_droid_stays_down", 8, false, false),
        ("floating_droid_stays_down", 9, false, false),
        ("grounded_droid_stays_down", 2, true, false),
        ("walking_droid_jumps", 2, false, true),
    ];
    for (name, footstep, grounded, legs) in BODIES {
        let mut run = match Run::grounded(footstep, grounded) {
            Ok(run) => run,
            Err(error) => return put(name, false, error),
        };
        run.hold(keys(0.0, 0, false), 304);
        let ground = run.origin(run.host).map_or(0.0, |at| at[2]);
        let (mut highest, mut crouched) = (ground, false);
        let up = |up| Command {
            up,
            ..keys(0.0, 0, false)
        };
        for (command, ms) in [(up(127), 600), (up(0), 600), (up(-127), 400)] {
            for _ in 0..ms / STEP_MS {
                run.hold(command, STEP_MS);
                let ps = run
                    .last
                    .entities
                    .iter()
                    .find(|entity| entity.id == run.host);
                let ps = ps.and_then(|entity| entity.player);
                highest = highest.fmax(ps.map_or(ground, |ps| ps.origin[2]));
                crouched |= ps.is_some_and(|ps| ps.ducked());
            }
        }
        let rise = highest - ground;
        put(
            name,
            (rise > 8.0) == legs && crouched == legs,
            format!(
                "footsteps row {footstep} (grounded {grounded}): rose {rise:.1} units at the jump key, crouched {crouched}; wanted both {legs}"
            ),
        );
    }
}

/// Burst of Speed on the player as K1's `k_sp1_generic` leaves it: JA's
/// speed toggle running and the power's own +99 % movement effect. Out of
/// a fight it runs at KOTOR's 5.40 m/s run times the fastest movement
/// (`walking.pace.most_multiplier`), as the executables hold +99 % to it;
/// in one at the combat run (`combat_run`) times JA's speed
/// (`force.speed.scale`). Issue 194:
/// out of a fight it ran at JA's speed over KOTOR's run, hardly faster.
fn speed_power(put: &mut impl FnMut(&'static str, bool, String)) {
    let mut run = match Run::new((3.2, 5.4)) {
        Ok(run) => run,
        Err(error) => return put("speed_power_ground", false, error),
    };
    let mut snapshot = run.last.clone();
    let now = snapshot.time_ms;
    for entity in &mut snapshot.entities {
        if entity.id == run.host
            && let Some(fighter) = entity.fighter.as_mut()
        {
            fighter.force.speed_until = now + 60_000;
            fighter.force.speed_level = 1;
            fighter.effects.lasting[0] = Some(crate::combat::effects::Lasting {
                modifies: crate::combat::effects::Modifies::Speed,
                amount: 99,
                of: 0,
                until: now + 60_000,
                spell: crate::combat::spells::FORCE_POWER_SPEED_BURST,
                by: run.host.0,
                id: 1,
                at: now,
                third: 0,
                subtype: Default::default(),
            });
        }
    }
    match SimWorld::from_snapshot(&snapshot, run.level.clone()) {
        Ok(world) => (run.world, run.last) = (world, snapshot),
        Err(error) => return put("speed_power_world", false, error.to_string()),
    }
    run.hold(keys(90.0, 127, false), 704);
    let calm = run.speed(run.host);
    let want = 5.4 * rules::walking::pace::MOST_MULTIPLIER;
    put(
        "speed_power_runs_at_kotor_speed_out_of_a_fight",
        near(calm, want),
        format!("{calm:.2} m/s, KOTOR's run 5.40 × its fastest: {want:.2}"),
    );
    if let Err(error) = run.fight_for(60_000) {
        return put("speed_power_fight", false, error);
    }
    run.hold(keys(270.0, 127, false), 304);
    let fighting = run.speed(run.host);
    let want = combat_run(5.4) * crate::combat::force::ja::SPEED_SCALE;
    put(
        "speed_power_runs_at_combat_speed_in_a_fight",
        near(fighting, want),
        format!("{fighting:.2} m/s, the combat run × its speed: {want:.2}"),
    );
}

/// The run (m/s) in a fight of a body whose own run is `run`: that run with
/// `walking.pace.in_combat`, JA's 6.35 without.
fn combat_run(run: f32) -> f32 {
    if rules::walking::pace::IN_COMBAT {
        run
    } else {
        rules::movement::ground::BASE_SPEED * collision::UNIT
    }
}

/// The player walks off from its companion, 3 m behind: the companion
/// walks after it at its walk (`minds::leader_pace`), never running ahead
/// and stopping, as K1's party keeps a walking leader's pace.
fn keeps_pace(put: &mut impl FnMut(&'static str, bool, String)) {
    let mut run = match Run::new((3.2, 5.4)) {
        Ok(run) => run,
        Err(error) => return put("keeps_pace_ground", false, error),
    };
    let speeds: Vec<f32> = (0..28)
        .map(|_| {
            run.hold(keys(90.0, 64, true), 96);
            run.speed(run.buddy)
        })
        .collect();
    let fastest = speeds.iter().copied().fold(0.0, fmax);
    let late = &speeds[speeds.len() / 2..];
    let pace = late.iter().sum::<f32>() / late.len() as f32;
    put(
        "companion_keeps_a_walking_leaders_pace",
        fastest < 0.6 * 5.4 && (pace - MAN_WALK).abs() < 0.25,
        format!(
            "at most {fastest:.2} m/s, {pace:.2} m/s on average once going; the player's walk 1.813"
        ),
    );
}

/// The player, with a Force pool (a rank 1 Force jump), runs off and
/// stands with its companion behind it, then Force jumps back past it. The
/// companion keeps moving while the player is higher than the drop a walk
/// allows (`walk::stands`).
fn follows_through_force_jump(put: &mut impl FnMut(&'static str, bool, String)) {
    let mut run = match Run::new((3.2, 5.4)) {
        Ok(run) => run,
        Err(error) => return put("force_jump_world", false, error),
    };
    let mut snapshot = run.last.clone();
    for entity in &mut snapshot.entities {
        if entity.id == run.host
            && let (Some(sheet), Some(fighter)) = (entity.sheet.as_mut(), entity.fighter.as_mut())
        {
            sheet.max_fp = 20;
            fighter.fp = 100;
        }
    }
    match SimWorld::from_snapshot(&snapshot, run.level.clone()) {
        Ok(world) => (run.world, run.last) = (world, snapshot),
        Err(error) => return put("force_jump_world", false, error.to_string()),
    }
    // Where the player arrives the room's ceiling holds a Force jump down.
    run.hold(keys(90.0, 127, false), 704);
    run.hold(keys(90.0, 0, false), 2000);
    let drop = rules::walking::route::DROP_STEPS * crate::motion::STEP_HEIGHT + 1.0;
    let floor = run.origin(run.host).map_or(0.0, |at| at[2]);
    let mut jump = keys(270.0, 127, false);
    jump.up = 127;
    let (mut peak, mut moved) = (0.0_f32, 0.0_f32);
    for _ in 0..1200 / STEP_MS {
        let was = run.origin(run.buddy);
        run.hold(jump, STEP_MS);
        let height = run.origin(run.host).map_or(0.0, |at| at[2] - floor);
        peak = peak.fmax(height);
        if height > drop
            && let (Some(was), Some(now)) = (was, run.origin(run.buddy))
        {
            moved += crate::math::flat_distance(was, now) * collision::UNIT;
        }
    }
    put(
        "companion_follows_through_a_force_jump",
        peak > drop && moved > 1.0,
        format!(
            "the companion moved {moved:.2} m while the player was over {drop:.0} units up, {peak:.0} at the top"
        ),
    );
}

/// Two companions put on one spot behind the standing player: they part.
/// The player runs off and stands: they follow and stand behind it, one on
/// each side of the way it ran, apart.
fn formation(put: &mut impl FnMut(&'static str, bool, String)) {
    let mut run = match Run::with((3.2, 5.4), 2) {
        Ok(run) => run,
        Err(error) => return put("formation_ground", false, error),
    };
    let away = 90.0;
    // Where each stands from the player, along and across `heading`
    // (metres), and how far apart they are.
    let places = |run: &Run, heading: crate::math::Vec3| {
        let host = run.origin(run.host)?;
        let [a, b] = [run.buddies[0], run.buddies[1]].map(|id| run.origin(id));
        let (a, b) = (a?, b?);
        let left = [-heading[1], heading[0], 0.0];
        let from = |at: crate::math::Vec3| {
            let d = crate::math::sub(at, host);
            let m = |v: crate::math::Vec3| crate::math::dot(d, v) * collision::UNIT;
            (m(heading), m(left))
        };
        let apart = crate::math::flat_distance(a, b) * collision::UNIT;
        Some((from(a), from(b), apart))
    };
    let apart_least = rules::minds::tasks::FOLLOW_APART * collision::UNIT;
    run.hold(keys(away, 0, false), 2000);
    let parted = places(&run, [0.0, 1.0, 0.0]).map(|(.., apart)| apart);
    put(
        "companions_on_one_spot_part",
        parted.is_some_and(|apart| apart > apart_least),
        format!("{parted:?} m apart, more than {apart_least:.2}"),
    );
    let start = run.origin(run.host);
    run.hold(keys(away, 127, false), 800);
    let heading = start.zip(run.origin(run.host)).map(|(from, to)| {
        let d = crate::math::sub(to, from);
        let length = crate::math::flat_length(d);
        [d[0] / length, d[1] / length, 0.0]
    });
    run.hold(keys(away, 0, false), 3000);
    let kept = heading.and_then(|heading| places(&run, heading));
    // Its place, within a stride: `FOLLOW_BACK` behind, `FOLLOW_SIDE` aside.
    let [back, side] = [
        rules::minds::tasks::FOLLOW_BACK,
        rules::minds::tasks::FOLLOW_SIDE,
    ]
    .map(|units| units * collision::UNIT);
    let placed = |(along, across): (f32, f32)| {
        (along + back).abs() < apart_least / 2.0 && (across.abs() - side).abs() < apart_least / 2.0
    };
    put(
        "companions_follow_on_either_side",
        kept.is_some_and(|(a, b, apart)| {
            placed(a) && placed(b) && a.1 * b.1 < 0.0 && apart > apart_least
        }),
        format!(
            "(along, across) of each from the player, metres apart: {kept:?}; places {back:.2} behind, {side:.2} aside"
        ),
    );
}
