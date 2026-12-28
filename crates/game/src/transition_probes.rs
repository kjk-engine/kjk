//! Residual transition snap measurements (`kjk sim probes --only "transition snaps"`).
//!
//! Exercises the real `cast::Cast` pipeline (`cast`, `follow`, `steer`, `draw`)
//! on K1's humanoid model (`pmbal`) and JA's skeleton across every candidate
//! handoff in Stage 3, measuring max single-frame world-space pelvis/chest
//! rotation jumps (degrees) and pelvis-local joint linear jolt (cm).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_ja::rig::Posed;
use asset_odyssey::model::ModelIr;
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use sim::combat::idle::{Acting, FIRE_AND_FORGET};
use sim::combat::saber::blades::Shown;
use sim::motion::{Anim, UNIT};
use sim::skeleton::{Playback, Played, Sequence};
use sim::{EntityState, Seat, SimId, Snapshot};

use crate::aim_pose_probes::Ja;
use crate::cast::{Bodies, BodyRig, Cast, Hitboxes, Rig, rest_of};
use crate::gait;
use crate::probe_kit::{Checks, check, not_installed};
use crate::scene::LiveBlades;
use crate::stance;
use crate::viewer::{self, LoadedScene, Placed};
use crate::weapons::Props;

const FRAME_MS: f64 = 16.0;
/// Largest single-frame chest/pelvis world rotation jump (degrees) considered smooth.
const ROT_LIMIT_DEG: f32 = 15.0;
/// Largest pelvis-local joint linear jolt `|(p[t] - p[t-1]) - (p[t-1] - p[t-2])|` (cm)
/// considered smooth across 16 ms frames (12 cm ≈ 468 m/s², 3.4x stricter than
/// the tightest 1600 m/s² timeline ceiling while allowing JA's 100 ms stride/jump blends).
const JOLT_LIMIT_CM: f32 = 12.0;

type AssetProbe = fn(&Assets) -> Result<String, String>;

const ASSET_PROBES: [(&str, AssetProbe); 9] = [
    ("1a shown.is_empty gait strafe exit", probe_1a),
    ("1b shown.is_empty fast turn entry", probe_1b),
    ("2 whole fast path entry and exit", probe_2),
    ("3a gait to JA backpedal jump armed", probe_3a),
    ("3b pause1 to acting and back", probe_3b),
    ("4 acting::or_talk gesture to tlknorm", probe_4),
    ("5 conversation start turn and end", probe_5),
    ("6 stale fading clip never resurrects", probe_6),
    ("7 unarmed finisher keeps facing direction", probe_7),
];

pub fn probes() -> Checks {
    let mut checks = vec![
        (
            "gait catch-up wraps ±180 and skips when armed",
            gait_catch_up(),
        ),
        (
            "mid-fade talk clip fades out smoothly without jump",
            mid_fade_talk_end(),
        ),
        (
            "stale fading clip stays gone without assets",
            stale_fading_unit(),
        ),
        (
            "frame-zero clip event fires on replacing clip",
            frame_zero_event(),
        ),
        ("still poses of length 0 are drawn", still_poses_drawn()),
    ];
    let asset_checks: Checks = match Assets::load() {
        Ok(harness_data) => ASSET_PROBES
            .iter()
            .map(|&(name, run)| (name, run(&harness_data)))
            .collect(),
        Err(_) => {
            let why = not_installed(vfs::Game::Kotor1);
            ASSET_PROBES
                .iter()
                .map(|&(name, _)| (name, Ok(why.clone())))
                .collect()
        }
    };
    checks.extend(asset_checks);
    checks
}

struct Assets {
    ja: Ja,
    body: ModelIr,
    head: Option<ModelIr>,
    rest: Vec<(Option<usize>, Vec3, Quat)>,
    body_rig: Arc<BodyRig>,
    gesture: Option<u16>,
    names: Vec<Option<usize>>,
}

const MEASURED: [&str; 6] = [
    "pelvis_g",
    "torsoupr_g",
    "lhand_g",
    "rhand_g",
    "lfoot_g",
    "rfoot_g",
];

impl Assets {
    fn load() -> Result<Assets, String> {
        let ja = Ja::load()?;
        let index = crate::k1_index().ok_or("no K1 install")?;
        let resolver = crate::k1_open(&index, None)?;
        let ir = viewer::model(&resolver, "pmbal")?.ok_or("pmbal: no model")?;
        let head = viewer::model(&resolver, "pmha01")?;
        let mut cache = BTreeMap::new();
        let mut clips = [None, None, None];
        for (clip, name) in clips.iter_mut().zip(gait::NAMES) {
            *clip = viewer::clip(&mut cache, &resolver, &ir, name)?;
        }
        let acted = viewer::scripted_clips(&mut cache, &resolver, false, &ir)?;
        let gesture = [105u16, 108, 107, 104, 106]
            .into_iter()
            .find(|id| acted.iter().any(|(a, _)| a == id))
            .or_else(|| {
                acted
                    .iter()
                    .find(|(a, _)| (FIRE_AND_FORGET..asset_odyssey::creature::LOOPED).contains(a))
                    .map(|(a, _)| *a)
            });
        let gait_clips = gait::GaitClips {
            clips,
            strides: [1.5, 4.0],
        };
        let rest = rest_of(&ir);
        let body_rig = Arc::new(
            BodyRig::new(&ir, &ja.rig, Vec::new())
                .walking(gait_clips)
                .with_acted(acted),
        );
        let names = MEASURED
            .iter()
            .map(|name| {
                ir.nodes
                    .iter()
                    .position(|n| n.name.eq_ignore_ascii_case(name))
            })
            .collect();
        Ok(Assets {
            ja,
            body: ir,
            head,
            rest,
            body_rig,
            gesture,
            names,
        })
    }
}

type DrawParams = (
    Query<'static, 'static, &'static mut Transform>,
    Query<'static, 'static, &'static mut Visibility>,
    Query<'static, 'static, &'static ChildOf>,
    Commands<'static, 'static>,
);

struct RigState {
    world: World,
    draw_state: SystemState<DrawParams>,
    cast: Cast,
    level: sim::Level,
    root: Entity,
    nodes: Vec<Entity>,
    history: Vec<Arc<Snapshot>>,
    snap: Snapshot,
    id: SimId,
}

#[derive(Clone, Default)]
struct Peak {
    rot_deg: f32,
    rot_at_ms: f64,
    rot_node: &'static str,
    pos_cm: f32,
    pos_at_ms: f64,
    pos_node: &'static str,
    over: Vec<String>,
}

impl Peak {
    fn note_rot(&mut self, deg: f32, ms: f64, node: &'static str) {
        if deg > self.rot_deg {
            self.rot_deg = deg;
            self.rot_at_ms = ms;
            self.rot_node = node;
        }
        if deg > ROT_LIMIT_DEG && self.over.len() < 8 {
            self.over.push(format!("{node} rot {deg:.1}°@{ms:.0}ms"));
        }
    }

    fn note_pos(&mut self, cm: f32, ms: f64, node: &'static str) {
        if cm > self.pos_cm {
            self.pos_cm = cm;
            self.pos_at_ms = ms;
            self.pos_node = node;
        }
        if cm > JOLT_LIMIT_CM && self.over.len() < 8 {
            self.over.push(format!("{node} jolt {cm:.1}cm@{ms:.0}ms"));
        }
    }

    fn ok(&self) -> bool {
        self.rot_deg <= ROT_LIMIT_DEG && self.pos_cm <= JOLT_LIMIT_CM
    }

    fn report(&self) -> String {
        let base = format!(
            "max rot {:.1}° ({} at {:.0} ms), max rel jolt {:.1} cm ({} at {:.0} ms)",
            self.rot_deg, self.rot_node, self.rot_at_ms, self.pos_cm, self.pos_node, self.pos_at_ms
        );
        if self.over.is_empty() {
            base
        } else {
            format!("{base} [{}]", self.over.join(", "))
        }
    }
}

impl RigState {
    fn new(assets: &Assets) -> Result<RigState, String> {
        let (rig, _) = Self::build(assets, None)?;
        Ok(rig)
    }

    fn new_with_head(
        assets: &Assets,
        head: &ModelIr,
    ) -> Result<(RigState, usize, Entity, Vec<Entity>), String> {
        let (rig, hung) = Self::build(assets, Some(head))?;
        let (hook, head_root, head_nodes) = hung.ok_or("pmbal missing headhook")?;
        Ok((rig, hook, head_root, head_nodes))
    }

    #[allow(clippy::type_complexity)]
    fn build(
        assets: &Assets,
        head: Option<&ModelIr>,
    ) -> Result<(RigState, Option<(usize, Entity, Vec<Entity>)>), String> {
        let mut sim_world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
            .map_err(|e| e.to_string())?;
        let snap = sim_world.snapshot().clone();
        let id = snap.body(Seat(0)).ok_or("no body")?.id;
        let placed = Placed::at(assets.body.clone(), [0.0; 3]);
        let mut world = World::new();
        let root = world
            .spawn((Transform::IDENTITY, Visibility::Inherited))
            .id();
        let nodes: Vec<Entity> = assets
            .rest
            .iter()
            .map(|&(_, t, r)| {
                world
                    .spawn((
                        Transform::from_translation(t).with_rotation(r),
                        Visibility::Inherited,
                    ))
                    .id()
            })
            .collect();
        let mut scene_models = vec![placed];
        let mut models = vec![Some((root, nodes.clone()))];
        let mut hung = None;
        if let Some(head_ir) = head
            && let Some(hook) = assets
                .body
                .nodes
                .iter()
                .position(|n| n.name.eq_ignore_ascii_case("headhook"))
        {
            let head_rest = rest_of(head_ir);
            let head_root = world
                .spawn((Transform::IDENTITY, Visibility::Inherited))
                .id();
            let head_nodes: Vec<Entity> = head_rest
                .iter()
                .map(|&(_, t, r)| {
                    world
                        .spawn((
                            Transform::from_translation(t).with_rotation(r),
                            Visibility::Inherited,
                        ))
                        .id()
                })
                .collect();
            let mut head_placed = Placed::at(head_ir.clone(), [0.0; 3]);
            head_placed.attach = Some([
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ]);
            head_placed.hook = Some((0, hook));
            scene_models.push(head_placed);
            models.push(Some((head_root, head_nodes.clone())));
            hung = Some((hook, head_root, head_nodes));
        }
        let scene = LoadedScene {
            models: scene_models,
            ..LoadedScene::default()
        };
        let bodies = Bodies {
            at: vec![0],
            seats: 1,
            dressed: BTreeMap::new(),
        };
        let rig = Rig {
            gla: assets.ja.rig.gla,
            sequences: assets.ja.rig.sequences.clone(),
            ja_sole: assets.ja.rig.ja_sole,
            quirks: assets.ja.rig.quirks,
            hands: assets.ja.rig.hands.clone(),
            sabers: assets.ja.rig.sabers.clone(),
            events: Arc::clone(&assets.ja.rig.events),
        };
        let mut cast = Cast::new(
            rig,
            bodies,
            vec![Arc::clone(&assets.body_rig)],
            stance::Wields::default(),
        );
        let mut hitboxes = Hitboxes(BTreeMap::new(), BTreeSet::new());
        let mut state: SystemState<Commands> = SystemState::new(&mut world);
        let mut commands = state.get_mut(&mut world).expect("commands");
        cast.cast(
            &snap,
            &sim::Level::arena(),
            &scene,
            &models,
            &mut hitboxes,
            &mut commands,
        );
        state.apply(&mut world);
        let draw_state = SystemState::new(&mut world);
        Ok((
            RigState {
                world,
                draw_state,
                cast,
                level: sim::Level::arena(),
                root,
                nodes,
                history: Vec::new(),
                snap,
                id,
            },
            hung,
        ))
    }

    fn step(
        &mut self,
        assets: &Assets,
        ms: f64,
        me: Option<SimId>,
        mutate: impl FnOnce(&mut EntityState, &Assets),
    ) -> [Option<Transform>; 6] {
        self.snap.time_ms = ms as u64;
        if let Some(e) = self.snap.entities.iter_mut().find(|e| e.id == self.id) {
            mutate(e, assets);
        }
        self.history.push(Arc::new(self.snap.clone()));
        if self.history.len() > 8 {
            self.history.remove(0);
        }
        self.cast.follow((&self.snap, &self.level), None, None);
        self.cast
            .steer(&self.history, ms, FRAME_MS as f32, &[self.id], None);
        let reach = BTreeMap::new();
        let mut lives = LiveBlades(Vec::new());
        {
            let (mut transforms, mut visibility, parents, mut commands) = self
                .draw_state
                .get_mut(&mut self.world)
                .expect("draw params");
            let mut props = Props {
                visibility: &mut visibility,
                parents: &parents,
                lives: &mut lives,
                commands: &mut commands,
                root: None,
            };
            let _: Option<Posed> = self.cast.draw(
                (&self.history, &self.level),
                ms,
                (&[self.id], &reach),
                me,
                None,
                &mut transforms,
                &mut props,
            );
        }
        self.draw_state.apply(&mut self.world);
        self.worlds(assets)
    }

    fn worlds(&self, assets: &Assets) -> [Option<Transform>; 6] {
        let root_t = self
            .world
            .get::<Transform>(self.root)
            .copied()
            .unwrap_or(Transform::IDENTITY);
        let mut computed: Vec<Option<Transform>> = vec![None; self.nodes.len()];
        for idx in 0..self.nodes.len() {
            let parent = assets.rest[idx]
                .0
                .and_then(|p| computed[p])
                .unwrap_or(root_t);
            let local = self
                .world
                .get::<Transform>(self.nodes[idx])
                .copied()
                .unwrap_or(Transform::IDENTITY);
            computed[idx] = Some(parent.mul_transform(local));
        }
        std::array::from_fn(|i| assets.names[i].and_then(|idx| computed[idx]))
    }

    fn run_frames(
        &mut self,
        assets: &Assets,
        frames: usize,
        start_ms: f64,
        measure_from_ms: f64,
        me: Option<SimId>,
        mut mutate: impl FnMut(f64, &mut EntityState, &mut Cast, &Assets),
    ) -> Peak {
        let mut peak = Peak::default();
        let mut prev: Option<[Option<Transform>; 6]> = None;
        let mut prev_local: Option<[Option<Vec3>; 6]> = None;
        let mut prev_delta: Option<[Option<Vec3>; 6]> = None;
        for f in 0..frames {
            let ms = start_ms + f as f64 * FRAME_MS;
            let mut entity = *self
                .snap
                .entities
                .iter()
                .find(|e| e.id == self.id)
                .expect("entity");
            mutate(ms, &mut entity, &mut self.cast, assets);
            let cur = self.step(assets, ms, me, |e, _| *e = entity);
            let cur_local: Option<[Option<Vec3>; 6]> = cur[0].map(|p| {
                let inv = p.rotation.inverse();
                std::array::from_fn(|i| cur[i].map(|j| inv * (j.translation - p.translation)))
            });
            let cur_delta: Option<[Option<Vec3>; 6]> = cur_local
                .zip(prev_local)
                .map(|(c, p)| std::array::from_fn(|i| c[i].zip(p[i]).map(|(a, b)| a - b)));
            if ms >= measure_from_ms
                && let Some(was) = prev
                && let (Some(pa), Some(pb)) = (was[0], cur[0])
            {
                let pelvis_deg = pa.rotation.angle_between(pb.rotation).to_degrees();
                peak.note_rot(pelvis_deg, ms, "pelvis_g");
                if let (Some(ca), Some(cb)) = (was[1], cur[1]) {
                    peak.note_rot(
                        ca.rotation.angle_between(cb.rotation).to_degrees(),
                        ms,
                        "torsoupr_g",
                    );
                }
                if let (Some(cd), Some(pd)) = (cur_delta, prev_delta) {
                    for (i, &name) in MEASURED.iter().enumerate().skip(1) {
                        if let (Some(a), Some(b)) = (pd[i], cd[i]) {
                            peak.note_pos(a.distance(b) * 100.0, ms, name);
                        }
                    }
                }
            }
            prev = Some(cur);
            prev_local = cur_local;
            prev_delta = cur_delta;
        }
        peak
    }
}

fn set_pose(
    e: &mut EntityState,
    assets: &Assets,
    legs: Anim,
    torso: Anim,
    now_ms: u64,
    looping: bool,
) {
    let apply = |slot: &mut Option<Shown>, anim: Anim| {
        if slot.is_some_and(|s| s.anim == anim) {
            return;
        }
        let s = assets.ja.rig.sequences.get(anim.name());
        let (first, count, fps) = s.map_or((0, 1, 20.0), |s| {
            (
                s.first_frame,
                s.frame_count,
                s.frames_per_second.max(1) as f32,
            )
        });
        let seq = Sequence {
            first_frame: first,
            frames: count,
            frame_lerp: (1000.0 / fps).round() as i32,
            looping,
        };
        let old = slot.map(|s| s.playback);
        let blend_ms = if now_ms == 0 {
            0
        } else {
            rules::sabers::blades::BLEND_MS
        };
        let playback = Playback::set(old.as_ref(), &seq, 1.0, now_ms as i64, blend_ms, None);
        *slot = Some(Shown {
            anim,
            flip: false,
            playback,
            plays: Played::OWN,
        });
    };
    if let Some(p) = &mut e.player {
        p.legs.anim = legs;
        p.torso.anim = torso;
    }
    if let Some(f) = &mut e.fighter {
        apply(&mut f.pose.legs, legs);
        apply(&mut f.pose.torso, torso);
    }
}

/// 1a: Sideways run, then backpedal exit while `gait.facing` catches up to JA's `legs_yaw`.
fn probe_1a(assets: &Assets) -> Result<String, String> {
    let mut rig = RigState::new(assets)?;
    let me = Some(rig.id);
    let peak = rig.run_frames(assets, 60, 0.0, 48.0, me, |ms, e, _, assets| {
        if let Some(p) = &mut e.player {
            p.view = [0.0, 0.0, 0.0];
        }
        if ms < 112.0 {
            e.velocity = [0.0, 200.0 * UNIT, 0.0];
            if let Some(p) = &mut e.player {
                p.velocity = [0.0, 200.0, 0.0];
                p.push_dir = 2;
            }
            set_pose(e, assets, Anim::BOTH_RUN1, Anim::BOTH_RUN1, ms as u64, true);
        } else {
            e.velocity = [-200.0 * UNIT, 0.0, 0.0];
            if let Some(p) = &mut e.player {
                p.velocity = [-200.0, 0.0, 0.0];
                p.push_dir = 4;
            }
            set_pose(
                e,
                assets,
                Anim::BOTH_RUNBACK1,
                Anim::BOTH_RUNBACK1,
                ms as u64,
                true,
            );
        }
    });
    check(peak.ok(), peak.report())
}

/// 1b: Rapid JA `legs_yaw` turn while backpedaling, then entering `gait` (`BOTH_STAND1`).
fn probe_1b(assets: &Assets) -> Result<String, String> {
    let mut rig = RigState::new(assets)?;
    let me = Some(rig.id);
    let peak = rig.run_frames(assets, 60, 0.0, 48.0, me, |ms, e, _, assets| {
        let yaw = ((ms - 16.0) / 144.0).clamp(0.0, 1.0) as f32 * 90.0;
        if let Some(p) = &mut e.player {
            p.view = [0.0, yaw, 0.0];
        }
        if ms < 160.0 {
            e.velocity = [-200.0 * UNIT, 0.0, 0.0];
            if let Some(p) = &mut e.player {
                p.velocity = [-200.0, 0.0, 0.0];
            }
            set_pose(
                e,
                assets,
                Anim::BOTH_RUNBACK1,
                Anim::BOTH_RUNBACK1,
                ms as u64,
                true,
            );
        } else {
            e.velocity = [0.0; 3];
            if let Some(p) = &mut e.player {
                p.velocity = [0.0; 3];
            }
            set_pose(
                e,
                assets,
                Anim::BOTH_STAND1,
                Anim::BOTH_STAND1,
                ms as u64,
                true,
            );
        }
    });
    check(peak.ok(), peak.report())
}

/// 2: Out-of-combat NPC on `whole` fast path (`!own`) -> combat/hit full path -> back to `whole`.
fn probe_2(assets: &Assets) -> Result<String, String> {
    let mut rig = RigState::new(assets)?;
    let peak = rig.run_frames(assets, 90, 0.0, 48.0, None, |ms, e, _, assets| {
        set_pose(
            e,
            assets,
            Anim::BOTH_STAND1,
            Anim::BOTH_STAND1,
            ms as u64,
            true,
        );
        if let Some(f) = &mut e.fighter {
            if (400.0..900.0).contains(&ms) {
                f.combat_until = 900;
            } else {
                f.combat_until = 0;
            }
        }
    });
    check(peak.ok(), peak.report())
}

/// 3a: `gait` (`run`) -> `BOTH_RUNBACK1` -> `BOTH_RUN1` -> `BOTH_FORCEJUMP1` (armed) -> `BOTH_STAND1`.
fn probe_3a(assets: &Assets) -> Result<String, String> {
    let mut rig = RigState::new(assets)?;
    let me = Some(rig.id);
    let peak = rig.run_frames(assets, 130, 0.0, 48.0, me, |ms, e, _, assets| {
        if let Some(f) = &mut e.fighter {
            f.combat_until = if ms >= 800.0 { 2200 } else { 0 };
        }
        if ms < 400.0 {
            e.velocity = [200.0 * UNIT, 0.0, 0.0];
            if let Some(p) = &mut e.player {
                p.velocity = [200.0, 0.0, 0.0];
            }
            set_pose(e, assets, Anim::BOTH_RUN1, Anim::BOTH_RUN1, ms as u64, true);
        } else if ms < 800.0 {
            e.velocity = [-200.0 * UNIT, 0.0, 0.0];
            if let Some(p) = &mut e.player {
                p.velocity = [-200.0, 0.0, 0.0];
            }
            set_pose(
                e,
                assets,
                Anim::BOTH_RUNBACK1,
                Anim::BOTH_RUNBACK1,
                ms as u64,
                true,
            );
        } else if ms < 1200.0 {
            e.velocity = [200.0 * UNIT, 0.0, 0.0];
            if let Some(p) = &mut e.player {
                p.velocity = [200.0, 0.0, 0.0];
            }
            set_pose(e, assets, Anim::BOTH_RUN1, Anim::BOTH_RUN1, ms as u64, true);
        } else if ms < 1600.0 {
            e.velocity = [200.0 * UNIT, 0.0, 120.0 * UNIT];
            if let Some(p) = &mut e.player {
                p.velocity = [200.0, 0.0, 120.0];
            }
            set_pose(
                e,
                assets,
                Anim::BOTH_FORCEJUMP1,
                Anim::BOTH_FORCEJUMP1,
                ms as u64,
                false,
            );
        } else {
            e.velocity = [0.0; 3];
            if let Some(p) = &mut e.player {
                p.velocity = [0.0; 3];
            }
            set_pose(
                e,
                assets,
                Anim::BOTH_STAND1,
                Anim::BOTH_STAND1,
                ms as u64,
                true,
            );
        }
    });
    check(peak.ok(), peak.report())
}

/// 3b: `gait::pause1` <-> `acting` (`tlknorm`) handoff without JA base posture bounce.
fn probe_3b(assets: &Assets) -> Result<String, String> {
    let mut rig = RigState::new(assets)?;
    let id = rig.id;
    let me = Some(id);
    let peak = rig.run_frames(assets, 140, 0.0, 48.0, me, |ms, e, cast, assets| {
        set_pose(
            e,
            assets,
            Anim::BOTH_STAND1,
            Anim::BOTH_STAND1,
            ms as u64,
            true,
        );
        if (400.0..1200.0).contains(&ms) {
            cast.probe_talk(vec![(1, id, 400)]);
        } else {
            cast.probe_talk(Vec::new());
        }
    });
    check(peak.ok(), peak.report())
}

/// 4: `acting::or_talk` switching from a finished one-shot gesture to `tlknorm` mid-line (`whole` path).
fn probe_4(assets: &Assets) -> Result<String, String> {
    let gesture = assets
        .gesture
        .ok_or("pmbal has no fire-and-forget gesture")?;
    let mut rig = RigState::new(assets)?;
    let id = rig.id;
    let peak = rig.run_frames(assets, 220, 0.0, 48.0, None, |ms, e, cast, assets| {
        set_pose(
            e,
            assets,
            Anim::BOTH_STAND1,
            Anim::BOTH_STAND1,
            ms as u64,
            true,
        );
        if ms >= 160.0 {
            cast.probe_talk(vec![(1, id, 160)]);
            if let Some(f) = &mut e.fighter {
                f.acting = Some(Acting {
                    animation: gesture,
                    since: 160,
                    ms: 4000,
                    origin: Default::default(),
                });
            }
        }
    });
    check(peak.ok(), peak.report())
}

/// 5: Conversation start (`Change::Face` 90°), speaker turn (90°), and end back to `pause1`.
fn probe_5(assets: &Assets) -> Result<String, String> {
    let mut rig = RigState::new(assets)?;
    let id = rig.id;
    let peak = rig.run_frames(assets, 150, 0.0, 48.0, None, |ms, e, cast, assets| {
        let yaw = if ms < 400.0 {
            0.0
        } else if ms < 1100.0 {
            90.0
        } else {
            180.0
        };
        if let Some(p) = &mut e.player {
            p.view = [0.0, yaw, 0.0];
        }
        set_pose(
            e,
            assets,
            Anim::BOTH_STAND1,
            Anim::BOTH_STAND1,
            ms as u64,
            true,
        );
        if (400.0..1800.0).contains(&ms) {
            cast.probe_talk(vec![(1, id, 400)]);
        } else {
            cast.probe_talk(Vec::new());
        }
    });
    check(peak.ok(), peak.report())
}

/// 6: An expired faded clip (`bow`) never resurrects at weight 1.0 when a later clip (`tlknorm`) starts.
fn probe_6(assets: &Assets) -> Result<String, String> {
    let gesture = assets
        .gesture
        .ok_or("pmbal has no fire-and-forget gesture")?;
    let mut rig = RigState::new(assets)?;
    let id = rig.id;
    let peak = rig.run_frames(assets, 240, 0.0, 48.0, None, |ms, e, cast, assets| {
        set_pose(
            e,
            assets,
            Anim::BOTH_STAND1,
            Anim::BOTH_STAND1,
            ms as u64,
            true,
        );
        if let Some(f) = &mut e.fighter {
            f.acting = if (160.0..500.0).contains(&ms) {
                Some(Acting {
                    animation: gesture,
                    since: 160,
                    ms: 340,
                    origin: Default::default(),
                })
            } else {
                None
            };
        }
        if ms >= 2600.0 {
            cast.probe_talk(vec![(1, id, 2600)]);
        } else {
            cast.probe_talk(Vec::new());
        }
    });
    check(peak.ok(), peak.report())
}

/// 7: A standing unarmed finisher turns `body.root` to the character's facing
/// direction and yields `HeadBone::level` to the KOTOR finisher clip, so the
/// body rotates with the attacker and the hung head is not wrenched toward JA's
/// background melee pose.
fn probe_7(assets: &Assets) -> Result<String, String> {
    let head_ir = assets.head.as_ref().ok_or("pmha01: no head model")?;
    let head_rest = rest_of(head_ir);
    let head_idx = ["hturn_g", "head_g", "head"]
        .iter()
        .find_map(|name| {
            head_ir
                .nodes
                .iter()
                .position(|n| n.name.eq_ignore_ascii_case(name))
        })
        .ok_or("pmha01 missing head turn node")?;
    let run = |target_yaw_deg: f32, bg_anim: Anim| -> Result<(Quat, Quat, Quat, Quat), String> {
        let (mut rig, hook, head_root, head_nodes) = RigState::new_with_head(assets, head_ir)?;
        let me = Some(rig.id);
        let mut captured = None;
        for frame in 0..40 {
            let ms = f64::from(frame) * FRAME_MS;
            let worlds = rig.step(assets, ms, me, |e, assets| {
                e.velocity = [0.0; 3];
                if let Some(p) = &mut e.player {
                    p.view = [0.0, target_yaw_deg, 0.0];
                    p.velocity = [0.0; 3];
                }
                if let Some(s) = &mut e.sheet {
                    s.weapons = [None, None];
                }
                set_pose(e, assets, bg_anim, bg_anim, ms as u64, true);
                if let Some(f) = &mut e.fighter
                    && ms >= 160.0
                {
                    f.punched_at = 160;
                    f.fists.style = 0;
                    f.fists.finisher = 1;
                }
            });
            if (ms - 320.0).abs() < 1.0 {
                let root = rig
                    .world
                    .get::<Transform>(rig.root)
                    .copied()
                    .ok_or("missing root transform")?
                    .rotation;
                let pelvis = worlds[0].ok_or("missing pelvis_g transform")?.rotation;
                let chest = worlds[1].ok_or("missing torsoupr_g transform")?.rotation;
                let mut body_chain = Vec::new();
                let mut cur = Some(hook);
                while let Some(idx) = cur {
                    body_chain.push(idx);
                    cur = assets.rest[idx].0;
                }
                let mut head_chain = Vec::new();
                let mut cur = Some(head_idx);
                while let Some(idx) = cur {
                    head_chain.push(idx);
                    cur = head_rest[idx].0;
                }
                let mut head_world = rig
                    .world
                    .get::<Transform>(rig.root)
                    .copied()
                    .unwrap_or(Transform::IDENTITY);
                for &idx in body_chain.iter().rev() {
                    let local = rig
                        .world
                        .get::<Transform>(rig.nodes[idx])
                        .copied()
                        .unwrap_or(Transform::IDENTITY);
                    head_world = head_world.mul_transform(local);
                }
                head_world = head_world.mul_transform(
                    rig.world
                        .get::<Transform>(head_root)
                        .copied()
                        .unwrap_or(Transform::IDENTITY),
                );
                for &idx in head_chain.iter().rev() {
                    let local = rig
                        .world
                        .get::<Transform>(head_nodes[idx])
                        .copied()
                        .unwrap_or(Transform::IDENTITY);
                    head_world = head_world.mul_transform(local);
                }
                captured = Some((root, pelvis, chest, head_world.rotation));
            }
        }
        captured.ok_or_else(|| "never reached finisher peak".to_string())
    };
    let delta_deg: f32 = 135.0;
    let delta = Quat::from_rotation_z(delta_deg.to_radians());
    let (root_0, pelvis_0, chest_0, head_0) = run(0.0, Anim::BOTH_MELEE1)?;
    let (root_135, pelvis_135, chest_135, head_135) = run(delta_deg, Anim::BOTH_MELEE1)?;
    let (_, _, _, head_stand_0) = run(0.0, Anim::BOTH_STAND1)?;
    let root_err = (delta * root_0).angle_between(root_135).to_degrees();
    let pelvis_err = (delta * pelvis_0).angle_between(pelvis_135).to_degrees();
    let chest_err = (delta * chest_0).angle_between(chest_135).to_degrees();
    let head_rot_err = (delta * head_0).angle_between(head_135).to_degrees();
    let head_bg_err = head_0.angle_between(head_stand_0).to_degrees();
    check(
        root_err < 1.0
            && pelvis_err < 1.0
            && chest_err < 1.0
            && head_rot_err < 1.0
            && head_bg_err < 1.0,
        format!(
            "root_err={root_err:.2}°, pelvis_err={pelvis_err:.2}°, chest_err={chest_err:.2}°, head_rot_err={head_rot_err:.2}°, head_bg_err={head_bg_err:.2}°"
        ),
    )
}

/// A synthetic clip: its id, its name, its length and its transition time
/// (seconds), and its events (seconds in, event name).
pub(crate) type ClipSpec<'a> = (u16, &'a str, f32, f32, &'a [(f32, &'a str)]);

/// Each clip of `specs` bound to a body of one animated node.
pub(crate) fn synthetic_bound(specs: &[ClipSpec<'_>]) -> crate::acting::Bound {
    let mut world = World::new();
    let mut ir = crate::course::model_of("body", Vec::new());
    ir.nodes[0].animated = true;
    let entity = world.spawn(Transform::IDENTITY).id();
    let node = ir.nodes[0].name.clone();
    let clips: Vec<_> = specs
        .iter()
        .map(|&(id, name, length, transition, events)| {
            let clip = Arc::new(asset_odyssey::anim::AnimationIr {
                name: name.into(),
                length,
                transition,
                root: None,
                tracks: vec![asset_odyssey::anim::NodeTrack {
                    node: node.clone(),
                    positions: Vec::new(),
                    orientations: vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (length, [0.0, 0.0, 0.0, 1.0])],
                }],
                settings: Vec::new(),
                events: events
                    .iter()
                    .map(|&(at, event)| (at, event.to_string()))
                    .collect(),
            });
            (id, clip)
        })
        .collect();
    crate::acting::unbound(&ir, &clips).bind(&Arc::from([entity]))
}

fn gait_catch_up() -> Result<String, String> {
    let bound = synthetic_bound(&[(0, "run", 1.0, 0.25, &[])]);
    let run = bound.into_iter().next().map(|(_, anim)| anim);
    let mut gait = gait::Gait::new([None, None, run], [1.5, 4.0]);
    let mut heard = Vec::new();
    for step in 0..=20 {
        let ms = f64::from(step) * FRAME_MS;
        gait.follow(
            Some(2),
            gait::Motion {
                speed: 4.0,
                travel: 170.0,
                legs: -170.0,
            },
            true,
            ms,
            &mut heard,
        );
    }
    let at_entry = gait.facing();
    let mut wrapped_short = at_entry.is_some_and(|f| (f - 170.0).abs() < 2.0);
    let mut min_abs = 180.0f32;
    let mut exited_at = None;
    for step in 21..=60 {
        let ms = f64::from(step) * FRAME_MS;
        gait.follow(
            None,
            gait::Motion {
                speed: 0.0,
                travel: 0.0,
                legs: -170.0,
            },
            true,
            ms,
            &mut heard,
        );
        if let Some(f) = gait.facing() {
            min_abs = min_abs.min(f.abs());
            wrapped_short &= f.abs() > 160.0;
        } else {
            exited_at = Some(ms);
            break;
        }
    }
    // Armed skip: once weights reach 0, armed characters hand straight back to JA.
    let bound2 = synthetic_bound(&[(0, "run", 1.0, 0.25, &[])]);
    let run2 = bound2.into_iter().next().map(|(_, anim)| anim);
    let mut armed = gait::Gait::new([None, None, run2], [1.5, 4.0]);
    for step in 0..=20 {
        armed.follow(
            Some(2),
            gait::Motion {
                speed: 4.0,
                travel: 170.0,
                legs: -170.0,
            },
            true,
            f64::from(step) * FRAME_MS,
            &mut heard,
        );
    }
    for step in 21..=40 {
        armed.follow(
            None,
            gait::Motion {
                speed: 0.0,
                travel: 0.0,
                legs: -170.0,
            },
            false,
            f64::from(step) * FRAME_MS,
            &mut heard,
        );
    }
    let armed_immediate = armed.facing().is_none() && armed.shown().is_empty();
    check(
        wrapped_short && exited_at.is_some() && armed_immediate,
        format!(
            "entry={at_entry:?}, min_abs={min_abs:.1}, exited_at={exited_at:?}, armed_immediate={armed_immediate}"
        ),
    )
}

fn mid_fade_talk_end() -> Result<String, String> {
    const GESTURE: u16 = FIRE_AND_FORGET + 5;
    const TALK: u16 = asset_odyssey::creature::LOOPED + 29;
    let bound = synthetic_bound(&[
        (GESTURE, "gesture", 0.3, 0.25, &[]),
        (TALK, "tlknorm", 1.0, 0.25, &[]),
    ]);
    let mut shows = crate::acting::Shows::default();
    let talk = Acting {
        animation: TALK,
        since: 0,
        ms: 5000,
        origin: Default::default(),
    };
    let gesture = Acting {
        animation: GESTURE,
        since: 200,
        ms: 300,
        origin: Default::default(),
    };
    shows.follow(Some(talk), (true, false, true, true), 0.0);
    shows.follow(Some(gesture), (true, false, true, true), 200.0);
    shows.follow(Some(talk), (true, false, true, true), 500.0);
    let weight_of = |shows: &crate::acting::Shows, ms: f64, name: &str| -> f32 {
        shows
            .shown(&bound, ms, (0, None))
            .find(|(clip, _, _)| clip.clip().name == name)
            .map_or(0.0, |(_, _, weight)| weight)
    };
    let before = weight_of(&shows, 580.0, "tlknorm");
    shows.follow(None, (true, false, true, true), 580.0);
    let after = weight_of(&shows, 580.0, "tlknorm");
    let mut prev = after;
    let mut monotonic = (after - before).abs() < 1e-4 && after > 0.1 && after < 0.9;
    for step in 1..=20 {
        let ms = 580.0 + f64::from(step) * FRAME_MS;
        shows.follow(None, (true, false, true, true), ms);
        let now = weight_of(&shows, ms, "tlknorm");
        monotonic &= now <= prev + 1e-5;
        prev = now;
    }
    check(
        monotonic && prev == 0.0,
        format!("before={before:.3}, at_break={after:.3}, end={prev:.3}, monotonic={monotonic}"),
    )
}

fn stale_fading_unit() -> Result<String, String> {
    const BOW: u16 = FIRE_AND_FORGET + 5;
    const TALK: u16 = asset_odyssey::creature::LOOPED + 29;
    let bound = synthetic_bound(&[
        (BOW, "bow", 0.34, 0.25, &[]),
        (TALK, "tlknorm", 1.0, 0.25, &[]),
    ]);
    let mut shows = crate::acting::Shows::default();
    let bow = Acting {
        animation: BOW,
        since: 160,
        ms: 340,
        origin: Default::default(),
    };
    shows.follow(Some(bow), (true, false, true, true), 160.0);
    shows.follow(None, (true, false, true, true), 500.0);
    let talk = Acting {
        animation: TALK,
        since: 2600,
        ms: 5000,
        origin: Default::default(),
    };
    shows.follow(Some(talk), (true, false, true, true), 2600.0);
    let mut resurrected = false;
    for step in 0..25 {
        let ms = 2600.0 + f64::from(step) * FRAME_MS;
        shows.follow(Some(talk), (true, false, true, true), ms);
        if shows
            .shown(&bound, ms, (0, None))
            .any(|(clip, _, _)| clip.clip().name == "bow")
        {
            resurrected = true;
        }
    }
    check(!resurrected, format!("resurrected={resurrected}"))
}

/// A clip of length 0 is one still pose. A character shows it while a script's
/// looping animation or the engine's hold plays it. Darth Malak's own model
/// has such a `dead`, and he stood up at his death. Beasts such as the rancor
/// have such a `paralyzed`.
fn still_poses_drawn() -> Result<String, String> {
    const KNEEL: u16 = 32;
    let stills = [(26, "dead"), (crate::acting::PARALYZED, "paralyzed")];
    let mut seen = Vec::new();
    for (still, name) in stills {
        let bound = synthetic_bound(&[
            (KNEEL, "kdtlksad", 4.0, 0.25, &[]),
            (still, name, 0.0, 0.25, &[]),
        ]);
        let mut shows = crate::acting::Shows::default();
        let play = |animation, since| Acting {
            animation,
            since,
            ms: u32::MAX,
            origin: Default::default(),
        };
        shows.follow(Some(play(KNEEL, 0)), (true, false, true, true), 0.0);
        for ms in [1000.0, 1016.0, 6000.0] {
            shows.follow(Some(play(still, 1000)), (true, false, true, true), ms);
        }
        let shown: Vec<_> = shows
            .shown(&bound, 6000.0, (0, None))
            .map(|(clip, at, weight)| (clip.clip().name.clone(), at, weight))
            .collect();
        seen.push((shown == [(name.to_string(), 0.0, 1.0)], shown));
    }
    check(seen.iter().all(|(whole, _)| *whole), format!("{seen:?}"))
}

fn frame_zero_event() -> Result<String, String> {
    const BOW: u16 = FIRE_AND_FORGET + 5;
    const TALK: u16 = asset_odyssey::creature::LOOPED + 29;
    let bound = synthetic_bound(&[
        (BOW, "bow", 0.5, 0.25, &[]),
        (
            TALK,
            "tlknorm",
            1.0,
            0.25,
            &[(0.03, "snd_early"), (0.5, "snd_later")],
        ),
    ]);
    let mut shows = crate::acting::Shows::default();
    let bow = Acting {
        animation: BOW,
        since: 0,
        ms: 500,
        origin: Default::default(),
    };
    shows.follow(Some(bow), (true, false, true, true), 0.0);
    let _ = shows.passed(&bound, 0.0, 0);
    let talk = Acting {
        animation: TALK,
        since: 480,
        ms: 5000,
        origin: Default::default(),
    };
    shows.follow(Some(talk), (true, false, true, true), 500.0);
    let at_500 = shows.passed(&bound, 500.0, 0).len();
    shows.follow(Some(talk), (true, false, true, true), 516.0);
    let at_516: Vec<String> = shows
        .passed(&bound, 516.0, 0)
        .into_iter()
        .map(str::to_string)
        .collect();
    check(
        at_500 == 0 && at_516 == ["snd_early"],
        format!("at_500={at_500}, at_516={at_516:?}"),
    )
}
