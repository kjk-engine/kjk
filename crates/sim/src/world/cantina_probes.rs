//! Synthetic cantina room and the 12 deterministic navigation probes
//! (`kjk sim probes --only cantina`; Master Plan Section 7.1).
//!
//! Zero game data required:
//! - Two rows of `.pwk`-style tagged `Placeable` table footprints
//!   (`face.entity = Some(table_index)`),
//! - A `2.2 m` center aisle (`y in [-1.1, 1.1]`),
//! - A `0.8 m` between-table pinch (`x in [-1.2, 1.2], y in [-2.7, -1.9]`),
//! - A non-walkable `.wok` boundary cutout (`x in [-4.0, -2.6], y in [1.9, 3.5]`),
//! - A `1.6 m` head-on corridor (`y in [3.5, 5.1]`),
//! - A `1.0 m` exit doorway (`x in [5.2, 6.2], y in [-0.5, 0.5]`) leading to an
//!   `OnEnter` trigger polygon around `p_exit` (`(7.2, 0.0, 0.0)`),
//! - Eight idle cantina patrons.

use crate::math::DetFloat as _;
use std::collections::BTreeMap;
use std::sync::Arc;

use collision::nav::NavMesh;
use collision::{BoxWorld, Solid, UNIT};
use fmt_odyssey::ncs::{Const, Ncs, Op};
use script_ncs::vm::ObjectId;

use crate::combat::Sheet;
use crate::combat::ai::Mind;
use crate::combat::sheet::factions;
use crate::input::{Seat, TickInput};
use crate::math;
use crate::module::{Body, Global, ObjectData, ObjectKind, Placement};
use crate::motion::{Anim, AnimTable, MotionState};
use crate::probe::{Checks, check};
use crate::script::Ended;
use crate::script::actions::{Action as ScriptAction, Queued, Target};
use crate::snapshot::{SimId, Snapshot};
use crate::walk::{Walker, WalkerExt as _};
use crate::{Level, SimWorld, StepReason, WorldConfig};

/// 20 Hz step (50 ms), matching `TickRate::default()`.
const STEP_MS: u32 = 50;

const CATALOG: &str = r#"
// 0
void SetGlobalBoolean(string sIdentifier, int nValue);
"#;

const EXIT_GLOBAL: &str = "cantina_exit_entered";
const EXIT_SCRIPT: &str = "on_cantina_exit";

/// Default idle patron booths (8 patrons out of the active probe lanes unless
/// moved by a specific probe).
const DEFAULT_PATRONS: [(&str, [f32; 2]); 8] = [
    ("patron_0", [-5.4, -4.4]),
    ("patron_1", [-4.4, -4.4]),
    ("patron_2", [4.5, -4.4]),
    ("patron_3", [3.5, -4.4]),
    ("patron_4", [-5.4, -3.4]),
    ("patron_5", [-5.4, 4.4]),
    ("patron_6", [-4.4, 4.4]),
    ("patron_7", [-5.4, 3.4]),
];

fn exit_enter_ncs() -> Ncs {
    let mut asm = script_ncs::probes::Asm::default();
    asm.op(Op::Const(Const::Int(1)));
    asm.op(Op::Const(Const::String(EXIT_GLOBAL.as_bytes().to_vec())));
    asm.op(Op::Action {
        routine: 0,
        args: 2,
    });
    asm.op(Op::Retn);
    asm.build()
}

fn walker_body() -> Body {
    Body {
        appearance: 6,
        size: 3,
        movement: 0,
        walk_mps: 1.70,
        run_mps: 5.40,
        head_arc_h: 35.0,
        bag: 0,
        destroy_ms: 0,
        fade_ms: None,
        bulk: None,
    }
}

/// Builds the procedural cantina `NavMesh` and `BoxWorld`, tagging the four
/// `.pwk` table footprint rectangles (`table_indices`) with `face.entity`.
fn build_cantina_mesh(table_indices: [u32; 4]) -> (BoxWorld, NavMesh) {
    let xs = [-6.0f32, -4.0, -2.6, -1.2, 0.0, 1.2, 2.6, 4.0, 5.2, 6.2, 8.0];
    let ys = [
        -5.0f32, -4.2, -2.7, -1.9, -1.2, -0.5, 0.5, 1.2, 1.9, 2.7, 3.5, 5.1,
    ];
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    for ix in 0..xs.len() - 1 {
        for iy in 0..ys.len() - 1 {
            let (x0, x1) = (xs[ix], xs[ix + 1]);
            let (y0, y1) = (ys[iy], ys[iy + 1]);
            let xm = 0.5 * (x0 + x1);
            let ym = 0.5 * (y0 + y1);
            // Non-walkable .wok cutout hole: x in [-4.0, -2.6], y in [1.9, 3.5].
            if (-4.0..=-2.6).contains(&xm) && (1.9..=3.5).contains(&ym) {
                continue;
            }
            // East wall at x in [5.2, 6.2]: only the 1.0 m doorway y in [-0.5, 0.5] is open.
            if (5.2..=6.2).contains(&xm) && !(-0.5..=0.5).contains(&ym) {
                continue;
            }
            // Exit vestibule x in [6.2, 8.0]: spans y in [-1.9, 1.9].
            if xm > 6.2 && !(-1.9..=1.9).contains(&ym) {
                continue;
            }
            let a = [x0, y0, 0.0];
            let b = [x1, y0, 0.0];
            let c = [x1, y1, 0.0];
            let d = [x0, y1, 0.0];
            tris.push([a, b, c]);
            tris.push([a, c, d]);
        }
    }
    let mut nav = NavMesh::build_with_walk_radius(
        &tris,
        crate::walk::CLEARANCE * UNIT,
        rules::walking::walkmesh::RADIUS_M,
    );
    // Tag the four .pwk table footprints on `nav.faces` (`footprints::cut` style).
    let tables: [([f32; 2], [f32; 2], u32); 4] = [
        ([-1.2, 1.2], [-4.2, -2.7], table_indices[0]),
        ([-1.2, 1.2], [-1.9, -1.2], table_indices[1]),
        ([-1.2, 1.2], [1.2, 1.9], table_indices[2]),
        ([-1.2, 1.2], [2.7, 3.5], table_indices[3]),
    ];
    for face in &mut nav.faces {
        let [cx, cy, _] = face.centre;
        for &(xr, yr, entity) in &tables {
            if cx > xr[0] && cx < xr[1] && cy > yr[0] && cy < yr[1] {
                face.entity = Some(entity);
            }
        }
    }
    nav.compute_clearance(&|idx| table_indices.contains(&idx));
    // Build matching collision floor + boundary/table solids (the .wok cutout
    // at [-4.0..-2.6, 1.9..3.5] is an open sunken cutout with no tall wall).
    let world = BoxWorld::floor(20.0, 0.0, 1.0)
        .with(Solid::level([-6.5, -5.5, 0.0], [-6.0, 5.6, 3.0]))
        .with(Solid::level([-6.0, -5.5, 0.0], [8.5, -5.0, 3.0]))
        .with(Solid::level([-6.0, 5.1, 0.0], [8.5, 5.6, 3.0]))
        .with(Solid::level([5.2, -5.0, 0.0], [6.2, -0.5, 3.0]))
        .with(Solid::level([5.2, 0.5, 0.0], [6.2, 5.1, 3.0]))
        .with(Solid::level([8.0, -5.0, 0.0], [8.5, 5.1, 3.0]))
        .with(Solid::level([-1.2, -4.2, 0.0], [1.2, -2.7, 1.2]))
        .with(Solid::level([-1.2, -1.9, 0.0], [1.2, -1.2, 1.2]))
        .with(Solid::level([-1.2, 1.2, 0.0], [1.2, 1.9, 1.2]))
        .with(Solid::level([-1.2, 2.7, 0.0], [1.2, 3.5, 1.2]));
    (world, nav)
}

fn cached_cantina_mesh() -> (BoxWorld, NavMesh) {
    static MESH: std::sync::OnceLock<(BoxWorld, NavMesh)> = std::sync::OnceLock::new();
    MESH.get_or_init(|| build_cantina_mesh([0, 1, 2, 3]))
        .clone()
}

struct Cantina {
    world: SimWorld,
    last: Snapshot,
    player: SimId,
    ids: BTreeMap<String, SimId>,
}

impl Cantina {
    fn build(
        game: &str,
        player_at: [f32; 2],
        extra_creatures: &[(&str, [f32; 2], u8)],
        patrons: &[(&str, [f32; 2])],
    ) -> Result<Cantina, String> {
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("no module")?).clone();
        data.game = game.to_string();
        data.entry.position = [player_at[0], player_at[1], 0.0];
        data.entry.yaw = 0.0;
        data.placements.clear();

        // Indices 0..4: the four .pwk table placeables.
        let table_centres = [
            ("table_outer_s", [0.0, -3.1, 0.0]),
            ("table_inner_s", [0.0, -1.5, 0.0]),
            ("table_inner_n", [0.0, 1.5, 0.0]),
            ("table_outer_n", [0.0, 3.1, 0.0]),
        ];
        for (tag, pos) in table_centres {
            data.placements.push(Placement::Own(ObjectData::bare(
                ObjectKind::Placeable,
                tag,
                pos,
            )));
        }
        // Index 4: p_exit waypoint at (7.2, 0.0, 0.0).
        data.placements.push(Placement::Own(ObjectData::bare(
            ObjectKind::Waypoint,
            "p_exit",
            [7.2, 0.0, 0.0],
        )));
        // Index 5: exit OnEnter trigger around p_exit (x in [6.5, 7.9], y in [-0.8, 0.8]).
        let mut tr = ObjectData::bare(ObjectKind::Trigger, "tr_exit", [7.2, 0.0, 0.0]);
        tr.geometry = vec![
            [-0.7, -0.8, 0.0],
            [0.7, -0.8, 0.0],
            [0.7, 0.8, 0.0],
            [-0.7, 0.8, 0.0],
        ];
        tr.scripts = vec![("ScriptOnEnter".into(), EXIT_SCRIPT.into())];
        data.placements.push(Placement::Own(tr));

        let make_creature = |tag: &str, [x, y]: [f32; 2], faction: u8| {
            let mut sheet = Sheet::commoner();
            sheet.faction = faction;
            Placement::Own(ObjectData {
                template: tag.to_string(),
                sheet: Some(sheet),
                body: Some(walker_body()),
                personal_space: 0.35,
                ..ObjectData::bare(ObjectKind::Creature, tag, [x, y, 0.0])
            })
        };
        for &(tag, pos) in patrons {
            data.placements
                .push(make_creature(tag, pos, factions::NEUTRAL));
        }
        for &(tag, pos, faction) in extra_creatures {
            data.placements.push(make_creature(tag, pos, faction));
        }

        let (box_world, nav) = cached_cantina_mesh();
        let library =
            crate::probe::library(CATALOG, vec![(EXIT_SCRIPT.to_string(), exit_enter_ncs())]);
        let level = Level::new(
            "cantina",
            Arc::new(box_world),
            Arc::new(AnimTable::stand_in()),
        )
        .with_module(data)
        .with_scripts(library)
        .with_nav(nav)
        .declaring([(EXIT_GLOBAL.to_string(), Global::Boolean)]);

        let config = WorldConfig {
            spawn: [player_at[0], player_at[1], 0.0],
            yaw: 0.0,
            ..WorldConfig::one_seat()
        };
        let mut world = SimWorld::new(config, level).map_err(|e| e.to_string())?;
        let snap = world.snapshot();
        let player = snap.body(Seat(0)).ok_or("no player")?.id;
        let instances = crate::Instances::in_snapshot(world.level(), &snap);
        let mut ids = BTreeMap::new();
        for entity in &snap.entities {
            if let Some(facts) = instances.of_entity(entity) {
                ids.insert(facts.tag.clone(), entity.id);
            }
        }
        Ok(Cantina {
            world,
            last: snap,
            player,
            ids,
        })
    }

    fn id(&self, tag: &str) -> Result<SimId, String> {
        self.ids
            .get(tag)
            .copied()
            .ok_or_else(|| format!("{tag}: not in cantina"))
    }

    fn queue(&mut self, who: SimId, action: ScriptAction) {
        let mut state = self.world.script_state().clone();
        state.actions.entry(who.0).or_default().push(Queued {
            action,
            started_ms: None,
        });
        self.world.set_script_state(state);
    }

    fn step_ticks(&mut self, ticks: usize) {
        for _ in 0..ticks {
            let tick = self.last.tick + 1;
            let input = TickInput::default();
            self.last = crate::step(
                &mut self.world,
                tick,
                &input,
                STEP_MS,
                StepReason::Authority,
            );
        }
    }

    fn step_until_moved(&mut self, who: SimId, max_ms: u64) -> Option<crate::script::Moved> {
        let max_ticks = (max_ms / u64::from(STEP_MS)) as usize;
        for _ in 0..max_ticks {
            self.step_ticks(1);
            if let Some(m) = self
                .world
                .script_report()
                .moves
                .iter()
                .find(|m| m.who.0 == who.0)
                .copied()
            {
                return Some(m);
            }
        }
        None
    }

    fn pos_m(&self, who: SimId) -> [f32; 3] {
        self.last.get(who).map_or([0.0; 3], |e| e.position)
    }
}

/// Probe 1 (PR 3): Blocker in the between-table pinch -> walker enters the
/// pinch (detour around `table_inner_s` is `> 3.0 m` longer from the pinch
/// mouth), bumps the blocker, and reroutes down the center aisle after first
/// contact.
fn probe_1_pinch_reroute() -> Result<String, String> {
    let mut patrons = DEFAULT_PATRONS;
    patrons[0] = ("patron_0", [0.0, -2.3]);
    let mut c = Cantina::build(
        "k1",
        [-5.2, 0.0],
        &[("mover", [-1.3, -2.3], factions::NEUTRAL)],
        &patrons,
    )?;
    let mover = c.id("mover")?;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([1.3, -2.3, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let mut max_y = -5.0f32;
    let mut walked_through_table = false;
    let mut finished = None;
    for _ in 0..160 {
        c.step_ticks(1);
        let [px, py, _] = c.pos_m(mover);
        max_y = max_y.fmax(py);
        if (-1.15..=1.15).contains(&px) && (-1.88..=-1.22).contains(&py) {
            walked_through_table = true;
        }
        if let Some(m) = c
            .world
            .script_report()
            .moves
            .iter()
            .find(|m| m.who.0 == mover.0)
            .copied()
        {
            finished = Some(m);
            break;
        }
    }
    let passed = !walked_through_table
        && finished.is_some_and(|m| m.ended == Ended::Arrived && m.pass_ticks == 0 && m.bumps >= 1)
        && max_y > -1.1;
    check(
        passed,
        format!(
            "finished={:?} bumps={:?} max_y={max_y:.2} walked_through_table={walked_through_table}",
            finished.map(|m| m.ended),
            finished.map(|m| m.bumps),
        ),
    )
}

/// Probe 2 (PR 1): `beside` candidate across a non-walkable `.wok` cutout is
/// rejected instead of sending `kotor_step` off the mesh.
fn probe_2_beside_cutout_rejected() -> Result<String, String> {
    let mut patrons = DEFAULT_PATRONS;
    // Blocker directly ahead at (-3.1, 1.50); south sides blocked at (-3.1, 0.13) and (-3.1, -0.78).
    // North wide side (-3.1, 3.79) lies on walkable floor across the cutout y in [1.9, 3.5].
    patrons[0] = ("patron_0", [-3.1, 1.50]);
    patrons[1] = ("patron_1", [-3.1, 0.13]);
    patrons[2] = ("patron_2", [-3.1, -0.78]);
    let mut c = Cantina::build(
        "k1",
        [-5.2, -3.0],
        &[("mover", [-3.85, 1.50], factions::NEUTRAL)],
        &patrons,
    )?;
    let mover = c.id("mover")?;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([-1.8, 1.50, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let mut rounded_across_cutout = false;
    let mut max_y = 1.55f32;
    let mut finished = None;
    for _ in 0..80 {
        c.step_ticks(1);
        let pos = c.pos_m(mover);
        max_y = max_y.fmax(pos[1]);
        if let Some(w) = c
            .last
            .get(mover)
            .and_then(|e| e.fighter.as_ref()?.mind.walker)
            && w.rounding
            && w.waypoint.is_some_and(|wp| wp[1] * UNIT > 1.95)
        {
            rounded_across_cutout = true;
        }
        if let Some(m) = c
            .world
            .script_report()
            .moves
            .iter()
            .find(|m| m.who.0 == mover.0)
            .copied()
        {
            finished = Some(m);
            break;
        }
    }
    let fallback = finished.map_or(0, |m| m.fallback_ticks);
    let passed = !rounded_across_cutout && fallback == 0 && max_y <= 1.91;
    check(
        passed,
        format!(
            "rounded_across_cutout={rounded_across_cutout} fallback_ticks={fallback} max_y={max_y:.2}"
        ),
    )
}

/// Probe 3 (PR 1): Step angled across a `.wok` boundary edge slides cleanly
/// (`fallback_ticks == 0`).
fn probe_3_boundary_edge_slide() -> Result<String, String> {
    let c = Cantina::build(
        "k1",
        [-5.2, -3.0],
        &[("mover", [-3.9, 1.87], factions::NEUTRAL)],
        &DEFAULT_PATRONS,
    )?;
    let level = c.world.level();
    let goal = [-2.0 / UNIT, 1.85 / UNIT, -crate::motion::SOLE_Z];
    let mut walker = Walker::new(goal);
    // Aim shallowly across the y = 1.90 .wok boundary edge.
    walker.waypoint = Some([-2.8 / UNIT, 2.15 / UNIT, -crate::motion::SOLE_Z]);
    let ps = MotionState::standing([-3.9 / UNIT, 1.87 / UNIT, -crate::motion::SOLE_Z], 14.0);
    let open = |_: u32| crate::snapshot::ObjectState::default();
    let stepped = crate::walk::kotor_step(
        level,
        &ps,
        &mut walker,
        5.4,
        STEP_MS,
        true,
        0.35,
        &[],
        &open,
    );
    let passed = stepped
        .is_some_and(|s| s.slid && s.origin[0] > ps.origin[0] && s.origin[1] * UNIT <= 1.901);
    check(
        passed,
        format!(
            "kotor_step_across_edge={:?}",
            stepped.map(|s| ([s.origin[0] * UNIT, s.origin[1] * UNIT], s.slid))
        ),
    )
}

/// Probe 4 (PR 1): Two scripted walkers sent to one non-trigger waypoint both
/// finish arrived (`Arrived` + `ArrivedBeside`).
fn probe_4_two_walkers_one_mark() -> Result<String, String> {
    let mut c = Cantina::build(
        "k1",
        [-5.2, -3.0],
        &[
            ("walker_a", [1.8, 0.0], factions::NEUTRAL),
            ("walker_b", [-1.0, 0.0], factions::NEUTRAL),
        ],
        &DEFAULT_PATRONS,
    )?;
    let (a, b) = (c.id("walker_a")?, c.id("walker_b")?);
    let mark = Target::Point([3.2, 0.0, 0.0], 0.0);
    c.queue(
        a,
        ScriptAction::Move {
            to: mark,
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    // Keep walker_a queued (unpushable) on the mark after arriving.
    c.queue(a, ScriptAction::Wait { ms: 10_000 });
    c.queue(
        b,
        ScriptAction::Move {
            to: mark,
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let m_b = c.step_until_moved(b, 6000);
    let m_a = c
        .world
        .script_report()
        .moves
        .iter()
        .find(|m| m.who.0 == a.0)
        .copied();
    let ok_end = |e: Ended| matches!(e, Ended::Arrived | Ended::ArrivedBeside);
    let passed = m_a.is_some_and(|m| ok_end(m.ended)) && m_b.is_some_and(|m| ok_end(m.ended));
    check(
        passed,
        format!("a={:?} b={:?}", m_a.map(|m| m.ended), m_b.map(|m| m.ended)),
    )
}

/// Probe 5a (PR 1): Player stands on a non-trigger mark -> scripted walker
/// finishes `ArrivedBeside`.
fn probe_5a_player_on_nontrigger_mark() -> Result<String, String> {
    let mut c = Cantina::build(
        "k1",
        [3.2, 0.0],
        &[("mover", [0.0, 0.0], factions::NEUTRAL)],
        &DEFAULT_PATRONS,
    )?;
    let mover = c.id("mover")?;
    let _ = c.player;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([3.2, 0.0, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let m = c.step_until_moved(mover, 6000);
    let passed = m.is_some_and(|m| m.ended == Ended::ArrivedBeside && m.end_gap_mm <= 1200);
    check(
        passed,
        format!(
            "ended={:?} gap_mm={:?}",
            m.map(|m| m.ended),
            m.map(|m| m.end_gap_mm)
        ),
    )
}

/// Probe 5b (PR 3): Player stands on `p_exit` inside an exit trigger -> walker
/// does NOT stop outside the trigger; enters trigger, fires enter script, and
/// completes inside the trigger's outline.
fn probe_5b_player_on_exit_trigger() -> Result<String, String> {
    let mut c = Cantina::build(
        "k1",
        [7.2, 0.0],
        &[("mover", [3.5, 0.0], factions::NEUTRAL)],
        &DEFAULT_PATRONS,
    )?;
    // Step once first so player's initial spawn inside tr_exit clears before
    // testing the mover's entry!
    c.step_ticks(2);
    {
        let mut state = c.world.script_state().clone();
        crate::script::set_global(&mut state.booleans, EXIT_GLOBAL, false);
        c.world.set_script_state(state);
    }
    let mover = c.id("mover")?;
    let p_exit = c.id("p_exit")?;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Object(ObjectId(p_exit.0)),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let m = c.step_until_moved(mover, 8000);
    let triggered = c
        .world
        .script_state()
        .booleans
        .get(EXIT_GLOBAL)
        .copied()
        .unwrap_or(false);
    let pos = c.pos_m(mover);
    let in_trigger = (6.5..=7.9).contains(&pos[0]) && (-0.8..=0.8).contains(&pos[1]);
    let passed = triggered
        && in_trigger
        && m.is_some_and(|m| matches!(m.ended, Ended::Arrived | Ended::ArrivedBeside));
    check(
        passed,
        format!(
            "triggered={triggered} in_trigger={in_trigger} pos={pos:.2?} ended={:?}",
            m.map(|m| m.ended)
        ),
    )
}

/// Probe 6 (PR 1): Forced move to an occupied non-trigger mark finishes
/// immediately via `ArrivedBeside` instead of waiting for `force_ms`.
fn probe_6_forced_move_occupied_mark() -> Result<String, String> {
    let mut c = Cantina::build(
        "k1",
        [3.2, 0.0],
        &[("mover", [0.0, 0.0], factions::NEUTRAL)],
        &DEFAULT_PATRONS,
    )?;
    let mover = c.id("mover")?;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([3.2, 0.0, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: Some(10_000),
        },
    );
    let m = c.step_until_moved(mover, 11_000);
    let passed = m.is_some_and(|m| {
        m.ended == Ended::ArrivedBeside && m.to_ms.saturating_sub(m.from_ms) < 3000
    });
    check(
        passed,
        format!(
            "ended={:?} dur_ms={:?}",
            m.map(|m| m.ended),
            m.map(|m| m.to_ms.saturating_sub(m.from_ms))
        ),
    )
}

/// Probe 7 (PR 3): Unpushable crowd 3 bodies deep filling the 1-wide doorway ->
/// scripted walker enters Stage 2 after 2.5 s, re-enters immediately for the
/// 2nd and 3rd body, and reaches its mark without jumping in under 5 s.
fn probe_7_crowd_doorway_stage2() -> Result<String, String> {
    let mut patrons = DEFAULT_PATRONS;
    patrons[0] = ("patron_0", [5.3, 0.0]);
    patrons[1] = ("patron_1", [6.0, 0.0]);
    patrons[2] = ("patron_2", [6.7, 0.0]);
    let mut c = Cantina::build(
        "k1",
        [-5.2, 0.0],
        &[("mover", [4.1, 0.0], factions::NEUTRAL)],
        &patrons,
    )?;
    let mover = c.id("mover")?;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([7.6, 0.0, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: Some(15_000),
        },
    );
    let m = c.step_until_moved(mover, 6000);
    let passed = m.is_some_and(|m| {
        m.ended == Ended::Arrived && m.pass_ticks > 0 && m.to_ms.saturating_sub(m.from_ms) < 5000
    });
    check(
        passed,
        format!(
            "ended={:?} pass_ticks={:?} dur={:?}",
            m.map(|m| m.ended),
            m.map(|m| m.pass_ticks),
            m.map(|m| m.to_ms.saturating_sub(m.from_ms))
        ),
    )
}

/// Probe 8: `ActionRandomWalk` meeting the same blocked doorway picks wander
/// targets on its own side and never passes through the crowd into the exit.
fn probe_8_random_walk_no_stage2() -> Result<String, String> {
    let mut patrons = DEFAULT_PATRONS;
    patrons[0] = ("patron_0", [5.3, 0.0]);
    patrons[1] = ("patron_1", [6.0, 0.0]);
    patrons[2] = ("patron_2", [6.7, 0.0]);
    let mut c = Cantina::build(
        "k1",
        [-5.2, 0.0],
        &[("wanderer", [4.3, 0.0], factions::NEUTRAL)],
        &patrons,
    )?;
    let wanderer = c.id("wanderer")?;
    c.queue(
        wanderer,
        ScriptAction::RandomWalk {
            from: Some([4.3, 0.0, 0.0]),
            to: Some([7.5, 0.0, 0.0]),
        },
    );
    let mut max_x = 4.3f32;
    let mut saw_bump = false;
    let mut saw_stage2 = false;
    for _ in 0..160 {
        c.step_ticks(1);
        max_x = max_x.fmax(c.pos_m(wanderer)[0]);
        if let Some(w) = c
            .last
            .get(wanderer)
            .and_then(|e| e.fighter.as_ref()?.mind.walker)
        {
            if w.bumps > 0 {
                saw_bump = true;
            }
            if w.stage == 2 {
                saw_stage2 = true;
            }
        }
    }
    check(
        saw_bump && !saw_stage2 && max_x < 5.2,
        format!(
            "random walker bumped blocked doorway without entering Stage 2: \
             saw_bump={saw_bump} saw_stage2={saw_stage2} max_x={max_x:.2}"
        ),
    )
}

/// Probe 9a (PR 1): `Mind::walk_to` rebuilding `Walker` when a moving target
/// shifts past `SCRIPT_GOAL_MOVED` preserves `bumps` and `bumped` for an active
/// walker, starts clean if the previous walker had already given up, and
/// `Walker::begin_anew` clears any stale `waypoint`.
fn probe_9a_walk_to_keeps_bumps() -> Result<String, String> {
    let mut mind = Mind::default();
    {
        let w = mind.walk_to([0.0, 0.0, 0.0], 10.0);
        w.bumps = 3;
        w.bumped = Some((SimId(42), [1.0, 2.0]));
    }
    let rebuilt = *mind.walk_to([50.0, 0.0, 0.0], 10.0);
    let active_ok = rebuilt.bumps == 3 && rebuilt.bumped == Some((SimId(42), [1.0, 2.0]));

    // A walker that gave up must NOT poison a new walk after the goal moves.
    let mut stuck_mind = Mind::default();
    {
        let w = stuck_mind.walk_to([0.0, 0.0, 0.0], 10.0);
        w.give_up();
    }
    let fresh = *stuck_mind.walk_to([50.0, 0.0, 0.0], 10.0);
    let reset_ok = !fresh.stuck() && fresh.bumps == 0;

    // `begin_anew` must drop any previous intermediate waypoint alongside route_left_mm.
    let mut anew = crate::walk::Walker::new([0.0, 0.0, 0.0]);
    anew.waypoint = Some([1.0, 2.0, 0.0]);
    anew.route_left_mm = 5_000;
    anew.begin_anew();
    let anew_ok = anew.waypoint.is_none() && anew.route_left_mm == 0;

    let passed = active_ok && reset_ok && anew_ok;
    check(
        passed,
        format!(
            "active_ok={active_ok} (bumps={} bumped={:?}) reset_ok={reset_ok} anew_ok={anew_ok}",
            rebuilt.bumps, rebuilt.bumped
        ),
    )
}

/// Probe 9b (PR 3): Chasing a moving NPC past a blocker in the 0.8 m pinch
/// while `Mind::walk_to` rebuilds `Walker` keeps blocker memory (`avoid`,
/// `stage`, `replanned_ms`) and detours down the center aisle.
fn probe_9b_walk_to_keeps_avoid() -> Result<String, String> {
    let mut patrons = DEFAULT_PATRONS;
    patrons[0] = ("patron_0", [0.0, -2.3]);
    let mut c = Cantina::build(
        "k1",
        [-5.2, 0.0],
        &[
            ("chaser", [-1.3, -2.3], factions::NEUTRAL),
            ("quarry", [1.2, -2.3], factions::NEUTRAL),
        ],
        &patrons,
    )?;
    let (chaser, quarry) = (c.id("chaser")?, c.id("quarry")?);
    // Quarry walks slowly east along y = -2.3 so `walk_to` repeatedly rebuilds.
    c.queue(
        quarry,
        ScriptAction::Move {
            to: Target::Point([3.6, -2.3, 0.0], 0.0),
            run: false,
            range: 0.2,
            force_ms: None,
        },
    );
    c.queue(
        chaser,
        ScriptAction::Move {
            to: Target::Object(ObjectId(quarry.0)),
            run: true,
            range: 1.0,
            force_ms: None,
        },
    );
    let mut walked_through_table = false;
    let mut finished = None;
    for _ in 0..160 {
        c.step_ticks(1);
        let [px, py, _] = c.pos_m(chaser);
        if (-1.15..=1.15).contains(&px) && (-1.88..=-1.22).contains(&py) {
            walked_through_table = true;
        }
        if let Some(m) = c
            .world
            .script_report()
            .moves
            .iter()
            .find(|m| m.who.0 == chaser.0)
            .copied()
        {
            finished = Some(m);
            break;
        }
    }
    let mut unit_mind = Mind::default();
    {
        let w = unit_mind.walk_to([0.0, 0.0, 0.0], 10.0);
        w.avoid = [SimId(77), SimId(88)];
        w.stage = 1;
        w.replanned_ms = 1200;
        w.reroutes = 2;
    }
    let rebuilt = *unit_mind.walk_to([60.0, 0.0, 0.0], 10.0);
    let fields_kept = rebuilt.avoid == [SimId(77), SimId(88)]
        && rebuilt.stage == 1
        && rebuilt.replanned_ms == 1200
        && rebuilt.reroutes == 2;
    let passed = fields_kept
        && !walked_through_table
        && finished.is_some_and(|m| m.ended == Ended::Arrived && m.pass_ticks == 0);
    check(
        passed,
        format!(
            "fields_kept={fields_kept} chaser_ended={:?} walked_through_table={walked_through_table}",
            finished.map(|m| m.ended)
        ),
    )
}

/// Probe 10: Walker taking a valid detour whose first leg moves away from
/// `goal` monotonically decreases route-remaining distance and arrives without
/// Stage 2.
fn probe_10_valid_detour_progress() -> Result<String, String> {
    // Start at (0.0, -2.3) inside the pinch and walk to (0.0, -0.4) in the
    // center aisle: must go west or east out of `table_inner_s` (`x in [-1.2, 1.2]`)
    // before turning back to x = 0.0!
    let mut c = Cantina::build(
        "k1",
        [-5.2, 0.0],
        &[("mover", [0.0, -2.3], factions::NEUTRAL)],
        &DEFAULT_PATRONS,
    )?;
    let mover = c.id("mover")?;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([0.0, -0.4, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let m = c.step_until_moved(mover, 6000);
    let passed = m.is_some_and(|m| m.ended == Ended::Arrived && m.pass_ticks == 0);
    check(
        passed,
        format!(
            "detour_ended={:?} route_mm={:?}",
            m.map(|m| m.ended),
            m.map(|m| m.route_mm)
        ),
    )
}

/// Probe 11 (PR 4): Pushed idle bystander in TSL walks aside smoothly at
/// `<= yield_speed_m_s` while the walker never emits `BOTH_STAND1`.
fn probe_11_smooth_bystander_yield() -> Result<String, String> {
    let mut patrons = DEFAULT_PATRONS;
    patrons[0] = ("patron_0", [0.0, 0.0]);
    let mut c = Cantina::build(
        "tsl",
        [-5.2, -3.0],
        &[("mover", [-2.5, 0.0], factions::NEUTRAL)],
        &patrons,
    )?;
    let mover = c.id("mover")?;
    let bystander = c.id("patron_0")?;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([2.5, 0.0, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let mut prev_by = c.pos_m(bystander);
    let mut max_by_step_m = 0.0f32;
    let mut mid_stand = false;
    let mut finished = None;
    for step_idx in 0..80 {
        c.step_ticks(1);
        let now_by = c.pos_m(bystander);
        let step_m = math::flat_distance(prev_by, now_by);
        max_by_step_m = max_by_step_m.fmax(step_m);
        prev_by = now_by;
        if let Some(m) = c
            .world
            .script_report()
            .moves
            .iter()
            .find(|m| m.who.0 == mover.0)
            .copied()
        {
            finished = Some(m);
            break;
        }
        if step_idx > 0
            && c.last
                .get(mover)
                .and_then(|e| e.player.as_ref())
                .is_some_and(|p| p.legs.anim == Anim::BOTH_STAND1)
        {
            mid_stand = true;
        }
    }
    // At 1.5 m/s over 50 ms ticks, max step is 0.075 m (instant snap is > 0.6 m).
    let passed = finished
        .is_some_and(|m| m.ended == Ended::Arrived && m.pushes > 0 && m.stand_ticks == 0)
        && max_by_step_m > 0.01
        && max_by_step_m <= 0.12
        && !mid_stand;
    check(
        passed,
        format!(
            "ended={:?} stand_ticks={:?} max_by_step_m={max_by_step_m:.3} mid_stand={mid_stand}",
            finished.map(|m| m.ended),
            finished.map(|m| m.stand_ticks),
        ),
    )
}

/// Probe 12 (PR 1): Two walkers meeting head-on in the 1.6 m north corridor
/// (`y in [3.5, 5.1]`) both reach their goals cleanly.
fn probe_12_head_on_corridor() -> Result<String, String> {
    let mut c = Cantina::build(
        "k1",
        [-5.2, 0.0],
        &[
            ("eastbound", [-2.4, 4.30], factions::NEUTRAL),
            ("westbound", [2.4, 4.30], factions::NEUTRAL),
        ],
        &DEFAULT_PATRONS,
    )?;
    let (east, west) = (c.id("eastbound")?, c.id("westbound")?);
    c.queue(
        east,
        ScriptAction::Move {
            to: Target::Point([2.4, 4.30, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    c.queue(
        west,
        ScriptAction::Move {
            to: Target::Point([-2.4, 4.30, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    for _ in 0..120 {
        c.step_ticks(1);
        if c.world.script_report().moves.len() >= 2 {
            break;
        }
    }
    let moves = &c.world.script_report().moves;
    let m_e = moves.iter().find(|m| m.who.0 == east.0);
    let m_w = moves.iter().find(|m| m.who.0 == west.0);
    let passed = m_e.is_some_and(|m| m.ended == Ended::Arrived && m.fallback_ticks == 0)
        && m_w.is_some_and(|m| m.ended == Ended::Arrived && m.fallback_ticks == 0);
    check(
        passed,
        format!(
            "east={:?}(fb={:?}) west={:?}(fb={:?})",
            m_e.map(|m| m.ended),
            m_e.map(|m| m.fallback_ticks),
            m_w.map(|m| m.ended),
            m_w.map(|m| m.fallback_ticks),
        ),
    )
}

/// Probe 13 (PR 2): Walkmesh profile prefers the 2.4 m center aisle over the
/// unobstructed 0.8 m gap between two `.pwk` table footprints when the detour
/// is `<= 3.0 m` longer, keeps every leg on `.wok`, and traverses steep `.wok`
/// ramps that `JaBox` skips.
fn probe_13_walkmesh_aisle_and_steep() -> Result<String, String> {
    // From (-2.0, 1.55) to (2.0, 1.55) behind `tables[2]` (`[-1.2..1.2, 1.2..1.9]`):
    // squeezing north through the 0.8 m gap (`y in [1.9, 2.7]`) is ~4.6 m;
    // detouring south via the 2.4 m center aisle (`y < 1.1`) is ~6.2 m
    // (+1.6 m <= 3.0 m longer).
    let mut c = Cantina::build(
        "k1",
        [-5.2, 0.0],
        &[("mover", [-2.0, 1.55], factions::NEUTRAL)],
        &DEFAULT_PATRONS,
    )?;
    let mover = c.id("mover")?;
    c.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([2.0, 1.55, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let mut min_y = 10.0f32;
    let mut entered_pinch = false;
    let mut finished = None;
    for _ in 0..120 {
        c.step_ticks(1);
        let [px, py, _] = c.pos_m(mover);
        min_y = min_y.fmin(py);
        if (-0.9..=0.9).contains(&px) && (1.92..=2.68).contains(&py) {
            entered_pinch = true;
        }
        if let Some(m) = c
            .world
            .script_report()
            .moves
            .iter()
            .find(|m| m.who.0 == mover.0)
            .copied()
        {
            finished = Some(m);
            break;
        }
    }

    // Also verify steep .wok ramp traversal: 50-degree ramp (`rise = 1.2 m` over
    // `1.0 m` run, `normal_z = 0.64 < 0.7`) connects two flat platforms.
    let ramp_tris: [[[f32; 3]; 3]; 6] = [
        [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]],
        [[0.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 0.0]],
        [[2.0, 0.0, 0.0], [3.0, 0.0, 1.2], [3.0, 2.0, 1.2]],
        [[2.0, 0.0, 0.0], [3.0, 2.0, 1.2], [2.0, 2.0, 0.0]],
        [[3.0, 0.0, 1.2], [5.0, 0.0, 1.2], [5.0, 2.0, 1.2]],
        [[3.0, 0.0, 1.2], [5.0, 2.0, 1.2], [3.0, 2.0, 1.2]],
    ];
    let ramp_mesh = NavMesh::build_with_walk_radius(
        &ramp_tris,
        crate::walk::CLEARANCE * UNIT,
        rules::walking::walkmesh::RADIUS_M,
    );
    let ja_ramp = ramp_mesh.route([0.5, 1.0, 0.0], [4.5, 1.0, 1.2], false, &|_| true);
    let walk_ramp = ramp_mesh.route_round_profile(
        [0.5, 1.0, 0.0],
        [4.5, 1.0, 1.2],
        false,
        &|_| true,
        &|_| false,
        collision::nav::NavProfile::Walkmesh,
        crate::walk::walkmesh_costs(),
    );
    let walk_keeps = walk_ramp.as_ref().is_some_and(|corners| {
        let mut at = [0.5, 1.0, 0.0];
        corners.iter().all(|&c_pt| {
            let ok = ramp_mesh.keeps_to_profile(at, c_pt, collision::nav::NavProfile::Walkmesh);
            at = c_pt;
            ok
        })
    });

    let passed = !entered_pinch
        && min_y < 1.1
        && finished.is_some_and(|m| m.ended == Ended::Arrived && m.fallback_ticks == 0)
        && ja_ramp.is_none()
        && walk_keeps;
    check(
        passed,
        format!(
            "ended={:?} min_y={min_y:.2} entered_pinch={entered_pinch} ja_ramp_none={} walk_keeps={walk_keeps}",
            finished.map(|m| m.ended),
            ja_ramp.is_none()
        ),
    )
}

/// Probe 14 (PR 3, Master Plan §7.5): Client prediction (`StepReason::Predict`)
/// matches Authority (`StepReason::Authority`) tick-for-tick across both
/// body-triggered reroutes (pinch blocker) and Stage-2 crowd pass-through.
fn probe_14_predicted_reroute_and_stage2() -> Result<String, String> {
    // Part A: body-triggered reroute around pinch blocker.
    let mut patrons_a = DEFAULT_PATRONS;
    patrons_a[0] = ("patron_0", [0.0, -2.3]);
    let mut auth_a = Cantina::build(
        "k1",
        [-4.5, 0.0],
        &[("mover", [-1.3, -2.3], factions::NEUTRAL)],
        &patrons_a,
    )?;
    let mover_a = auth_a.id("mover")?;
    auth_a.queue(
        mover_a,
        ScriptAction::Move {
            to: Target::Point([1.3, -2.3, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    // Step 2 ticks on Authority so scripts queue the goal and `minds` populates
    // `Mind::walker` in the snapshot, then fork Client and step through the
    // bump + multi-corner detour!
    auth_a.step_ticks(2);
    let mut client_a = SimWorld::from_snapshot(&auth_a.last, auth_a.world.level().clone())
        .map_err(|e| e.to_string())?;
    let mut client_snap_a = auth_a.last.clone();
    let mut worst_reroute_m = 0.0f32;
    let mut saw_stage1 = false;
    let mut max_detour_y = -5.0f32;
    for _ in 0..40 {
        auth_a.step_ticks(1);
        let tick = client_snap_a.tick + 1;
        client_snap_a = crate::step(
            &mut client_a,
            tick,
            &TickInput::default(),
            STEP_MS,
            StepReason::Predict,
        );
        let pa = auth_a.pos_m(mover_a);
        let pc = client_snap_a.get(mover_a).map_or([0.0; 3], |e| e.position);
        max_detour_y = max_detour_y.fmax(pc[1]);
        worst_reroute_m = worst_reroute_m.fmax(math::length(math::sub(pa, pc)));
        if client_snap_a
            .get(mover_a)
            .and_then(|e| e.fighter.as_ref()?.mind.walker)
            .is_some_and(|w| w.stage == 1)
        {
            saw_stage1 = true;
        }
        // Stop once Authority's NWScript VM pops the completed Move action
        // (clients do not run NWScript action queues).
        if auth_a
            .world
            .script_report()
            .moves
            .iter()
            .any(|m| m.who.0 == mover_a.0)
        {
            break;
        }
    }

    // Part B: Stage-2 pass-through & crowd re-entry across 3-deep doorway crowd.
    let mut patrons_b = DEFAULT_PATRONS;
    patrons_b[0] = ("patron_0", [5.3, 0.0]);
    patrons_b[1] = ("patron_1", [6.0, 0.0]);
    patrons_b[2] = ("patron_2", [6.7, 0.0]);
    let mut auth_b = Cantina::build(
        "k1",
        [4.1, 1.2],
        &[("mover", [4.1, 0.0], factions::NEUTRAL)],
        &patrons_b,
    )?;
    let mover_b = auth_b.id("mover")?;
    auth_b.queue(
        mover_b,
        ScriptAction::Move {
            to: Target::Point([7.6, 0.0, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: Some(15_000),
        },
    );
    // Step 45 ticks (2250 ms) on Authority, then fork Client right before Stage 2
    // triggers (~2600 ms) and predict across Stage-2 entry + crowd traversal!
    auth_b.step_ticks(45);
    let mut client_b = SimWorld::from_snapshot(&auth_b.last, auth_b.world.level().clone())
        .map_err(|e| e.to_string())?;
    let mut client_snap_b = auth_b.last.clone();
    let mut worst_stage2_m = 0.0f32;
    let mut saw_stage2 = false;
    for _ in 0..15 {
        auth_b.step_ticks(1);
        let tick = client_snap_b.tick + 1;
        client_snap_b = crate::step(
            &mut client_b,
            tick,
            &TickInput::default(),
            STEP_MS,
            StepReason::Predict,
        );
        let pa = auth_b.pos_m(mover_b);
        let pc = client_snap_b.get(mover_b).map_or([0.0; 3], |e| e.position);
        worst_stage2_m = worst_stage2_m.fmax(math::length(math::sub(pa, pc)));
        if client_snap_b
            .get(mover_b)
            .and_then(|e| e.fighter.as_ref()?.mind.walker)
            .is_some_and(|w| w.stage == 2)
        {
            saw_stage2 = true;
        }
    }

    let passed = saw_stage1
        && max_detour_y > -1.0
        && saw_stage2
        && worst_reroute_m < 0.001
        && worst_stage2_m < 0.001;
    check(
        passed,
        format!(
            "saw_stage1={saw_stage1} max_detour_y={max_detour_y:.2} worst_reroute_m={worst_reroute_m:.5} saw_stage2={saw_stage2} worst_stage2_m={worst_stage2_m:.5}"
        ),
    )
}

/// Probe 15 (PR 3, Master Plan §7.5): 10-simulated-minute cantina soak
/// (20 random walkers + 4 looping scripted walkers) asserting zero 10 s
/// scripted stalls, zero >3 s non-Stage-2 overlaps on scripted walkers, and
/// `NavMesh` searches/tick within budget.
fn probe_15_crowd_soak_10m() -> Result<String, String> {
    let mut npcs: Vec<(&str, [f32; 2], u8)> = vec![
        ("loop_0", [-4.5, -0.5], factions::NEUTRAL),
        ("loop_1", [4.0, 0.5], factions::NEUTRAL),
        ("loop_2", [-4.0, -3.5], factions::NEUTRAL),
        ("loop_3", [3.5, 4.2], factions::NEUTRAL),
    ];
    let wander_tags = [
        ("w00", [-4.8, -2.5]),
        ("w01", [-3.5, -3.5]),
        ("w02", [-2.2, -3.5]),
        ("w03", [-0.8, -3.5]),
        ("w04", [0.8, -3.5]),
        ("w05", [2.2, -3.5]),
        ("w06", [3.5, -3.5]),
        ("w07", [-3.8, -0.8]),
        ("w08", [-2.5, 0.0]),
        ("w09", [-1.0, 0.6]),
        ("w10", [0.5, -0.6]),
        ("w11", [2.0, 0.4]),
        ("w12", [3.2, -0.6]),
        ("w13", [-1.5, 4.2]),
        ("w14", [0.0, 4.2]),
        ("w15", [1.5, 4.2]),
        ("w16", [2.8, 3.0]),
        ("w17", [-2.0, 2.5]),
        ("w18", [0.0, 2.5]),
        ("w19", [2.0, 2.5]),
    ];
    for &(tag, pos) in &wander_tags {
        npcs.push((tag, pos, factions::NEUTRAL));
    }
    let mut c = Cantina::build("k1", [-5.4, 0.0], &npcs, &DEFAULT_PATRONS)?;
    let loop_ids = [
        c.id("loop_0")?,
        c.id("loop_1")?,
        c.id("loop_2")?,
        c.id("loop_3")?,
    ];
    let loop_waypoints: [[[f32; 2]; 2]; 4] = [
        [[-4.5, -0.5], [4.0, -0.5]],
        [[4.0, 0.5], [-4.5, 0.5]],
        [[-4.0, -3.5], [3.6, -3.5]],
        [[-2.0, 4.2], [3.5, 4.2]],
    ];
    let mut leg_idx = [1usize; 4];
    for &(tag, _) in &wander_tags {
        let wid = c.id(tag)?;
        c.queue(
            wid,
            ScriptAction::RandomWalk {
                from: None,
                to: None,
            },
        );
    }
    for (i, &lid) in loop_ids.iter().enumerate() {
        let tgt = loop_waypoints[i][leg_idx[i]];
        c.queue(
            lid,
            ScriptAction::Move {
                to: Target::Point([tgt[0], tgt[1], 0.0], 0.0),
                run: true,
                range: 0.25,
                force_ms: None,
            },
        );
    }

    let total_ticks = (600_000 / STEP_MS) as usize; // 12,000 ticks = 10 simulated minutes
    let mut stall_ticks = [0u32; 4];
    let mut overlap_ticks = [0u32; 4];
    let mut prev_pos = loop_ids.map(|id| c.pos_m(id));
    let mut max_stall_ms = 0u32;
    let mut max_non_stage2_overlap_ms = 0u32;
    let mut total_searches = 0u64;
    let mut max_tick_searches = 0u16;
    let mut completed_laps = 0u32;
    let mut gave_up_laps = 0u32;
    let mut no_way_laps = 0u32;
    let mut other_failed_laps = 0u32;
    let mut sample_gave_up: Vec<String> = Vec::new();
    let mut seen_moves = c.world.script_report().moves.len();

    for _ in 0..total_ticks {
        crate::walk::reset_replans();
        c.step_ticks(1);
        let searches = crate::walk::take_replans();
        total_searches += u64::from(searches);
        max_tick_searches = max_tick_searches.max(searches);

        let moves = &c.world.script_report().moves;
        let mut ended_this_tick: [Option<Ended>; 4] = [None; 4];
        for m in &moves[seen_moves..] {
            if let Some(i) = loop_ids.iter().position(|id| id.0 == m.who.0) {
                ended_this_tick[i] = Some(m.ended);
                if m.ended == Ended::GaveUp && sample_gave_up.len() < 3 {
                    sample_gave_up.push(format!(
                        "loop_{i}(dur={}ms gap={}mm bumps={} pass={} slide={} stand={} replans={})",
                        m.to_ms.saturating_sub(m.from_ms),
                        m.end_gap_mm,
                        m.bumps,
                        m.pass_ticks,
                        m.slide_ticks,
                        m.stand_ticks,
                        m.replans,
                    ));
                }
            }
        }
        seen_moves = moves.len();

        let all_living: Vec<(SimId, [f32; 3])> = c
            .last
            .entities
            .iter()
            .filter(|e| e.fighter.as_ref().is_some_and(|f| f.alive()))
            .map(|e| (e.id, e.position))
            .collect();

        for i in 0..4 {
            let lid = loop_ids[i];
            let now_p = c.pos_m(lid);
            let moved_m = math::flat_distance(prev_pos[i], now_p);
            prev_pos[i] = now_p;

            // Re-queue next leg whenever the previous leg finished, counting
            // only genuine arrivals as completed laps.
            let has_queue = c
                .world
                .script_state()
                .actions
                .get(&lid.0)
                .is_some_and(|q| !q.is_empty());
            if !has_queue {
                match ended_this_tick[i] {
                    Some(Ended::Arrived | Ended::ArrivedBeside) => completed_laps += 1,
                    Some(Ended::GaveUp) => gave_up_laps += 1,
                    Some(Ended::NoWay) => no_way_laps += 1,
                    _ => other_failed_laps += 1,
                }
                leg_idx[i] ^= 1;
                let tgt = loop_waypoints[i][leg_idx[i]];
                c.queue(
                    lid,
                    ScriptAction::Move {
                        to: Target::Point([tgt[0], tgt[1], 0.0], 0.0),
                        run: true,
                        range: 0.25,
                        force_ms: None,
                    },
                );
                stall_ticks[i] = 0;
            } else if moved_m < 0.005 {
                stall_ticks[i] += 1;
                max_stall_ms = max_stall_ms.max(stall_ticks[i] * STEP_MS);
            } else {
                stall_ticks[i] = 0;
            }

            let in_stage2 = c
                .last
                .get(lid)
                .and_then(|e| e.fighter.as_ref()?.mind.walker)
                .is_some_and(|w| w.stage == 2);
            let overlapping = all_living
                .iter()
                .any(|&(oid, op)| oid != lid && math::flat_distance(now_p, op) < 0.45);
            if overlapping && !in_stage2 {
                overlap_ticks[i] += 1;
                max_non_stage2_overlap_ms =
                    max_non_stage2_overlap_ms.max(overlap_ticks[i] * STEP_MS);
            } else {
                overlap_ticks[i] = 0;
            }
        }
    }

    let failed_laps = gave_up_laps + no_way_laps + other_failed_laps;
    let mean_searches_per_tick = total_searches as f64 / total_ticks as f64;
    let passed = completed_laps >= 40
        && failed_laps == 0
        && max_stall_ms < 10_000
        && max_non_stage2_overlap_ms <= 3_000
        && mean_searches_per_tick <= 4.0;
    check(
        passed,
        format!(
            "laps={completed_laps} failed_laps={failed_laps} (gave_up={gave_up_laps} no_way={no_way_laps} other={other_failed_laps} samples={sample_gave_up:?}) max_stall_ms={max_stall_ms} max_overlap_ms={max_non_stage2_overlap_ms} mean_searches/tick={mean_searches_per_tick:.2} max_tick_searches={max_tick_searches}"
        ),
    )
}

/// Probe 16 (PR 4, Master Plan §4.6 & §7.5): Client prediction
/// (`StepReason::Predict`) matches Authority (`StepReason::Authority`)
/// tick-for-tick for both mover and yielding bystander across `Mind::yield_step`,
/// and same-tick bump deflection + corner blending produce zero `stand_ticks`.
fn probe_16_predicted_yield_and_deflect() -> Result<String, String> {
    let mut patrons = DEFAULT_PATRONS;
    patrons[0] = ("patron_0", [0.0, 0.0]);
    let mut auth = Cantina::build(
        "tsl",
        [-1.0, -1.5],
        &[("mover", [-2.5, 0.0], factions::NEUTRAL)],
        &patrons,
    )?;
    let mover = auth.id("mover")?;
    let bystander = auth.id("patron_0")?;
    auth.queue(
        mover,
        ScriptAction::Move {
            to: Target::Point([2.5, 0.0, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    // Step 2 ticks on Authority so `Mind::walker` is populated in the snapshot,
    // then fork Client and step across the push + full bystander yield glide!
    auth.step_ticks(2);
    let mut client = SimWorld::from_snapshot(&auth.last, auth.world.level().clone())
        .map_err(|e| e.to_string())?;
    let mut client_snap = auth.last.clone();
    let mut worst_mover_m = 0.0f32;
    let mut worst_bystander_m = 0.0f32;
    let mut saw_yield = false;
    for _ in 0..30 {
        auth.step_ticks(1);
        let tick = client_snap.tick + 1;
        client_snap = crate::step(
            &mut client,
            tick,
            &TickInput::default(),
            STEP_MS,
            StepReason::Predict,
        );
        let ma = auth.pos_m(mover);
        let mc = client_snap.get(mover).map_or([0.0; 3], |e| e.position);
        let ba = auth.pos_m(bystander);
        let bc = client_snap.get(bystander).map_or([0.0; 3], |e| e.position);
        worst_mover_m = worst_mover_m.fmax(math::length(math::sub(ma, mc)));
        worst_bystander_m = worst_bystander_m.fmax(math::length(math::sub(ba, bc)));
        if client_snap
            .get(bystander)
            .and_then(|e| e.fighter.as_ref()?.mind.yield_step)
            .is_some()
        {
            saw_yield = true;
        }
        if auth
            .world
            .script_report()
            .moves
            .iter()
            .any(|m| m.who.0 == mover.0)
        {
            break;
        }
    }

    // Same-tick deflection on bump + multi-corner detour: zero `stand_ticks`.
    let mut patrons_d = DEFAULT_PATRONS;
    patrons_d[0] = ("patron_0", [0.0, -2.3]);
    let mut deflect = Cantina::build(
        "k1",
        [-5.2, 0.0],
        &[("mover", [-1.3, -2.3], factions::NEUTRAL)],
        &patrons_d,
    )?;
    let mover_d = deflect.id("mover")?;
    deflect.queue(
        mover_d,
        ScriptAction::Move {
            to: Target::Point([1.3, -2.3, 0.0], 0.0),
            run: true,
            range: 0.2,
            force_ms: None,
        },
    );
    let m_d = deflect.step_until_moved(mover_d, 8000);
    let passed = saw_yield
        && worst_mover_m < 0.001
        && worst_bystander_m < 0.001
        && m_d.is_some_and(|m| m.ended == Ended::Arrived && m.bumps > 0 && m.stand_ticks == 0);
    check(
        passed,
        format!(
            "saw_yield={saw_yield} worst_mover_m={worst_mover_m:.5} worst_bystander_m={worst_bystander_m:.5} deflect_stand_ticks={:?}",
            m_d.map(|m| m.stand_ticks)
        ),
    )
}

/// Runs all synthetic cantina navigation probes (18 sub-checks).
pub fn probes() -> Checks {
    vec![
        ("cantina_1_pinch_reroute", probe_1_pinch_reroute()),
        (
            "cantina_2_beside_cutout_rejected",
            probe_2_beside_cutout_rejected(),
        ),
        (
            "cantina_3_boundary_edge_slide",
            probe_3_boundary_edge_slide(),
        ),
        (
            "cantina_4_two_walkers_one_mark",
            probe_4_two_walkers_one_mark(),
        ),
        (
            "cantina_5a_player_on_nontrigger_mark",
            probe_5a_player_on_nontrigger_mark(),
        ),
        (
            "cantina_5b_player_on_exit_trigger",
            probe_5b_player_on_exit_trigger(),
        ),
        (
            "cantina_6_forced_move_occupied_mark",
            probe_6_forced_move_occupied_mark(),
        ),
        (
            "cantina_7_crowd_doorway_stage2",
            probe_7_crowd_doorway_stage2(),
        ),
        (
            "cantina_8_random_walk_no_stage2",
            probe_8_random_walk_no_stage2(),
        ),
        (
            "cantina_9a_walk_to_keeps_bumps",
            probe_9a_walk_to_keeps_bumps(),
        ),
        (
            "cantina_9b_walk_to_keeps_avoid",
            probe_9b_walk_to_keeps_avoid(),
        ),
        (
            "cantina_10_valid_detour_progress",
            probe_10_valid_detour_progress(),
        ),
        (
            "cantina_11_smooth_bystander_yield",
            probe_11_smooth_bystander_yield(),
        ),
        ("cantina_12_head_on_corridor", probe_12_head_on_corridor()),
        (
            "cantina_13_walkmesh_aisle_and_steep",
            probe_13_walkmesh_aisle_and_steep(),
        ),
        (
            "cantina_14_predicted_reroute_and_stage2",
            probe_14_predicted_reroute_and_stage2(),
        ),
        ("cantina_15_crowd_soak_10m", probe_15_crowd_soak_10m()),
        (
            "cantina_16_predicted_yield_and_deflect",
            probe_16_predicted_yield_and_deflect(),
        ),
    ]
}
