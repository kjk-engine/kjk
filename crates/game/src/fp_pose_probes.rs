//! First-person poses of guns held before the eyes (`kjk sim probes --only
//! "first person poses"`), measured on Carth's body (`p_carthbb`) posed on
//! JA's skeleton through the cast, as the game poses the body the player
//! looks through. The sim steps a soldier holding the gun, and each frame
//! is drawn a little behind the newest step, as the game draws it. The
//! measures are taken in the view the eyes see: how much of the middle of
//! the screen the gun and the arms cover, and where each hand and elbow
//! shows. Skipped without KOTOR 1 and Jedi Academy.
//!
//! With `KJK_FP_DUMP` set to a folder, each case also writes the screen's
//! triangles (the gun's and the body's) to a file there, one triangle a
//! line, for a picture of what the eyes see.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use sim::combat::Weapon;
use sim::combat::sheet::Sheet;
use sim::{Command, Seat, SimId, Snapshot, StepReason, TickInput, WorldConfig};

use crate::aim_pose_probes::Ja;
use crate::cast::{Bodies, BodyRig, Cast, Hitboxes, Rig, rest_of};
use crate::probe_kit::{Checks, check};
use crate::recoil::posed::{Skin, rest_places};
use crate::scene::LiveBlades;
use crate::stance;
use crate::viewer::{LoadedScene, Placed};
use crate::weapons::{Owner, Props};

/// The width of the screen over its height: the Steam Deck's 1280 by 800.
const ASPECT: f32 = 1.6;
/// The coarse screen the triangles are laid on to measure what they cover.
const GRID: (usize, usize) = (64, 40);
/// How long the gun is held before it is measured (ms): long enough for
/// the hold to settle.
const SETTLE_MS: u64 = 1600;
/// One sim step (ms).
const STEP_MS: u64 = 8;

type DrawParams = (
    Query<'static, 'static, &'static mut Transform>,
    Query<'static, 'static, &'static mut Visibility>,
    Query<'static, 'static, &'static ChildOf>,
    Commands<'static, 'static>,
);

/// A gun to hold: its `baseitems.2da` row, its model, whether a pair of it
/// is held, and whether a single pistol is held in both hands (the
/// "Pistol grip" option, `fp_hands::pistol_grip`).
#[derive(Clone, Copy)]
pub(crate) struct Gun {
    pub name: &'static str,
    pub row: u16,
    pub model: &'static str,
    pub pair: bool,
    pub both_hands: bool,
}

pub(crate) const PISTOL: Gun = Gun {
    name: "blaster pistol in one hand",
    row: 12,
    model: "w_blstrpstl_001",
    pair: false,
    both_hands: false,
};
pub(crate) const PISTOL_BOTH: Gun = Gun {
    name: "blaster pistol in both hands",
    both_hands: true,
    ..PISTOL
};
pub(crate) const PAIR: Gun = Gun {
    name: "pair of blaster pistols",
    pair: true,
    ..PISTOL
};
pub(crate) const RIFLE: Gun = Gun {
    name: "blaster rifle",
    row: 77,
    model: "w_blstrrfl_001",
    ..PISTOL
};
pub(crate) const BOWCASTER: Gun = Gun {
    name: "bowcaster",
    row: 19,
    model: "w_bowcstr_001",
    ..PISTOL
};
pub(crate) const REPEATER: Gun = Gun {
    name: "repeating blaster",
    row: 23,
    model: "w_rptnblstr_001",
    ..PISTOL
};
pub(crate) const HEAVY: Gun = Gun {
    name: "heavy repeater",
    row: 24,
    model: "w_hvrptbltr_001",
    ..PISTOL
};

/// What the player does in a case: where it looks (degrees up, under 0
/// looking down), whether it holds [Aim], whether it runs forward, whether
/// it holds [Attack], and whether its gun is ready rather than at ease. A
/// gun at ease was let down with a tap of the draw key
/// (`sim::holds::LOWERED`). A ready gun has the option "Automatic low
/// ready" off, so it stays ready.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Doing {
    pub up_deg: f32,
    pub aimed: bool,
    pub running: bool,
    pub firing: bool,
    pub ready: bool,
}

/// What one frame of a case shows.
#[derive(Debug, Clone, Default)]
pub(crate) struct Seen {
    /// The share (0 to 1) of the middle of the screen (its middle third
    /// across and its middle third up and down) that the guns cover, and
    /// that the body covers.
    pub gun_middle: f32,
    pub body_middle: f32,
    /// The share of the whole screen the guns cover, and the body.
    pub gun_screen: f32,
    pub body_screen: f32,
    /// Each gun's middle on the screen (right, left): across from the
    /// left edge and down from the top, 0 to 1 (outside the screen beyond
    /// them), if it stands before the eyes.
    pub guns: [Option<[f32; 2]>; 2],
    /// The right and left hand on the screen, as `guns` are.
    pub hands: [Option<[f32; 2]>; 2],
    /// The right and left elbow on the screen, as `guns` are.
    pub elbows: [Option<[f32; 2]>; 2],
    /// The time of the frame (sim ms).
    pub ms: f64,
    /// Where the shoulders, elbows, hands and muzzles stand from the eye.
    pub detail: String,
    /// The gun that fired in the step drawn ("right" or "left"), if one did.
    pub shot: Option<&'static str>,
    /// Each gun's muzzle in the view's frame (metres ahead, right and up
    /// from the eye), right first.
    pub muzzles: [Option<Vec3>; 2],
    /// Each gun's muzzle, or the point 0.9 m up each blade, on the screen
    /// as `guns` are.
    pub tips: [Option<[f32; 2]>; 2],
    /// The right and left shoulder, the pelvis, the head, and the point up
    /// each blade, in the game's space (metres).
    pub world: Posed,
    /// Where the camera stands (game space, metres).
    pub eye: Vec3,
}

/// Where a posed body's parts stand in the game's space (metres).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Posed {
    pub shoulders: [Option<Vec3>; 2],
    pub hands: [Option<Vec3>; 2],
    pub pelvis: Option<Vec3>,
    pub head: Option<Vec3>,
    pub tips: [Option<Vec3>; 2],
}

/// The models and skeleton every case loads once.
pub(crate) struct Assets {
    ja: Ja,
    body: asset_odyssey::model::ModelIr,
    rest: Vec<(Option<usize>, Vec3, Quat)>,
    body_rig: Arc<BodyRig>,
    skin: Skin,
    guns: BTreeMap<&'static str, asset_odyssey::model::ModelIr>,
    resolver: vfs::resolver::Resolver,
    /// The node of the body that its head model hangs on, and where that
    /// head (`p_carthh`) has its eyes in its own space
    /// (`first_person::probe_head`). The eye follows them as it follows the
    /// drawn head in the game.
    head: Option<(usize, Vec3)>,
    /// JA's animations and skeleton as the game's levels hold them
    /// (`stage::anims`). The arena's stand-in table leaves the server's copy
    /// of the skeleton unposed, and with it the raise of a gun to the eye.
    anims: Arc<sim::motion::AnimTable>,
}

impl Assets {
    pub(crate) fn load() -> Result<Assets, String> {
        let ja = Ja::load()?;
        // The table with the skeleton the sim poses (`stage::anims`), as the
        // game's levels hold it.
        let anims = Arc::new(crate::stage::anims(&crate::discover()).0);
        if anims.skeleton().is_none() {
            return Err("JA's skeleton did not load".into());
        }
        let index = crate::k1_index().ok_or("no K1 install")?;
        let resolver = crate::k1_open(&index, None)?;
        let body = crate::viewer::model(&resolver, "p_carthbb")?.ok_or("p_carthbb: no model")?;
        let rest = rest_of(&body);
        let body_rig = Arc::new(BodyRig::new(&body, &ja.rig, Vec::new()));
        let skin = Skin::new(body_rig.model(), rest_places(&body_rig.rest));
        let head = crate::viewer::model(&resolver, "p_carthh")?
            .and_then(|head| crate::first_person::probe_head(&body, &head));
        if head.is_none() {
            return Err("p_carthh: no head to look through".into());
        }
        Ok(Assets {
            head,
            ja,
            body,
            rest,
            body_rig,
            skin,
            guns: BTreeMap::new(),
            resolver,
            anims,
        })
    }

    fn gun(&mut self, name: &'static str) -> Result<asset_odyssey::model::ModelIr, String> {
        if let Some(ir) = self.guns.get(name) {
            return Ok(ir.clone());
        }
        let ir = crate::viewer::model(&self.resolver, name)?.ok_or(format!("{name}: no model"))?;
        self.guns.insert(name, ir.clone());
        Ok(ir)
    }
}

/// One case under way: the sim, the cast and the world they draw in.
struct Case {
    world: World,
    draw_state: SystemState<DrawParams>,
    cast: Cast,
    level: sim::Level,
    nodes: Vec<Entity>,
    history: Vec<Arc<Snapshot>>,
    sim: sim::SimWorld,
    id: SimId,
    /// Each gun's root, the points of its meshes' triangles and its muzzle
    /// (its own space).
    guns: Vec<(Entity, Vec<[Vec3; 3]>, Vec3)>,
    /// The eye as the game's first-person camera has it
    /// (`first_person::FirstPerson`): planned before the body is posed, and
    /// following the drawn head from frame to frame.
    first: crate::first_person::FirstPerson,
    /// Where the camera stands this frame (game space, metres).
    eye: Vec3,
    /// Where the drawn head has its eyes this frame (game space, metres).
    head_eyes: Option<Vec3>,
    /// The time of the frame before (sim ms).
    last_ms: f64,
    /// How far the camera turns past the view this frame (degrees: pitch,
    /// with up the smaller, and yaw to the left): the own gun's kick, as
    /// `play_view::camera_turn` has it. The gun turns with it.
    turn: [f32; 2],
    /// The body is seen from outside (third person), not looked through.
    outside: bool,
}

/// The triangles of a square bar up +Z from `from` to `to` (metres), `half`
/// wide from its middle to each side.
fn bar(from: f32, to: f32, half: f32) -> Vec<[Vec3; 3]> {
    let corner = |k: usize, z: f32| {
        let (x, y) = [(-half, -half), (half, -half), (half, half), (-half, half)][k % 4];
        Vec3::new(x, y, z)
    };
    (0..4)
        .flat_map(|k| {
            let (a, b, c, d) = (
                corner(k, from),
                corner(k + 1, from),
                corner(k + 1, to),
                corner(k, to),
            );
            [[a, b, c], [a, c, d]]
        })
        .collect()
}

/// The triangles of `ir`'s meshes in its own space.
fn triangles(ir: &asset_odyssey::model::ModelIr) -> Vec<[Vec3; 3]> {
    let mut out = Vec::new();
    for mesh in &ir.meshes {
        let place = crate::scene::to_mat4(&ir.nodes[mesh.node].world);
        let at = |i: u32| {
            mesh.positions
                .get(i as usize)
                .map(|p| place.transform_point3(Vec3::from_array(*p)))
        };
        for corners in mesh.indices.as_chunks::<3>().0 {
            if let [Some(a), Some(b), Some(c)] = corners.map(at) {
                out.push([a, b, c]);
            }
        }
    }
    out
}

impl Case {
    /// A case on the probes' flat floor (`course::ring`).
    fn new(assets: &mut Assets, gun: Gun) -> Result<Case, String> {
        Case::on(assets, gun, crate::course::ring())
    }

    /// A case on the floor `ground`.
    fn on(assets: &mut Assets, gun: Gun, ground: collision::BrushWorld) -> Result<Case, String> {
        // `KJK_FP_EYE` tries other numbers for the eye: how much of the
        // head's quick sway it leaves out with a blade in hand, over how
        // many seconds the head's slow part is taken, how far the eye
        // leans back looking up with a gun, and how much further it leans
        // out looking down with one (`first_person::probe_tune`), split by
        // commas. A part left empty keeps its value.
        if let Ok(text) = std::env::var("KJK_FP_EYE") {
            let mut parts = text.split(',').map(|part| part.trim().parse().ok());
            crate::first_person::probe_tune(std::array::from_fn(|_| parts.next().flatten()));
        }
        let mut sheet = Sheet::dev_soldier();
        let weapon = sheet.weapons[0].ok_or("the soldier has no gun")?;
        // The gun's own row decides how it shoots and how it is held. A
        // rifle given the soldier's pistol's delivery and build would be
        // held in one hand as a pistol.
        let held = Weapon {
            base_item: gun.row,
            delivery: sim::combat::Delivery::of_base_item(gun.row).unwrap_or(weapon.delivery),
            build: Weapon::build_of(gun.row),
            reach_m: Weapon::reach_of(gun.row),
            ..weapon
        };
        sheet.weapons = [Some(held), gun.pair.then_some(held)];
        let config = WorldConfig {
            sheet,
            ..WorldConfig::one_seat()
        };
        // The probes' own floor is flat, 40 m square, with no walls and no
        // steps (`course::ring`). The arena has steps 4 m ahead of the
        // body, and a body that stopped on them took JA's stance for one
        // foot up.
        let level = sim::Level::new("ring", Arc::new(ground), Arc::clone(&assets.anims));
        let mut sim = sim::SimWorld::new(config, level.clone()).map_err(|e| e.to_string())?;
        let snap = sim.snapshot().clone();
        let id = snap.body(Seat(0)).ok_or("no body")?.id;
        let mut world = World::new();
        let root = world
            .spawn((Transform::IDENTITY, Visibility::Inherited))
            .id();
        let nodes: Vec<Entity> = (assets.rest.iter())
            .map(|&(_, t, r)| {
                world
                    .spawn((
                        Transform::from_translation(t).with_rotation(r),
                        Visibility::Inherited,
                    ))
                    .id()
            })
            .collect();
        for (node, &(parent, ..)) in assets.rest.iter().enumerate() {
            let above = parent.map_or(root, |parent| nodes[parent]);
            world.entity_mut(nodes[node]).insert(ChildOf(above));
        }
        // The guns, each a model of its own in the scene after the body.
        let gun_ir = assets.gun(gun.model)?;
        let count = if gun.pair { 2 } else { 1 };
        let mut placed: Vec<Placed> = (0..count)
            .map(|_| Placed::at(gun_ir.clone(), [0.0; 3]))
            .collect();
        let slots = [Some(0), gun.pair.then_some(1)];
        let arms = crate::weapons::arm(
            &mut placed,
            &mut Vec::new(),
            slots,
            [None, None],
            &assets.ja.rig.sabers,
            &mut Vec::new(),
        );
        let mut guns = Vec::new();
        let mut armed = [None, None];
        for (slot, held) in arms.iter().enumerate() {
            let Some(held) = held else { continue };
            let gun_root = world
                .spawn((Transform::IDENTITY, Visibility::Inherited))
                .id();
            armed[slot] = Some(held.spawned((gun_root, &[]), 0));
            // A gun's muzzle, or the point 0.9 m up a lightsaber's blade. The
            // lightsaber's stand-in is drawn as a bar 3 cm wide from 12 cm
            // below the hand to that point, up the weapon node's +Z, where a
            // blade with no ends of its own runs (`Wielded::blades_in`).
            let (tris, muzzle) = if gun.row == SABER.row {
                (bar(-0.12, 0.9, 0.015), Vec3::Z * 0.9)
            } else {
                let muzzle = held.gun.as_ref().map_or(Vec3::ZERO, |gun| gun.muzzle);
                (triangles(&gun_ir), muzzle)
            };
            guns.push((gun_root, tris, muzzle));
        }
        let scene = LoadedScene {
            models: vec![Placed::at(assets.body.clone(), [0.0; 3])],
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
        let models = vec![Some((root, nodes.clone()))];
        let mut hitboxes = Hitboxes(BTreeMap::new(), BTreeSet::new());
        let mut state: SystemState<Commands> = SystemState::new(&mut world);
        {
            let mut commands = state.get_mut(&mut world).map_err(|e| e.to_string())?;
            cast.cast(&snap, &level, &scene, &models, &mut hitboxes, &mut commands);
        }
        state.apply(&mut world);
        let sheet = snap
            .body(Seat(0))
            .and_then(|body| body.sheet)
            .ok_or("the body has no sheet")?;
        {
            let mut commands = state.get_mut(&mut world).map_err(|e| e.to_string())?;
            cast.rearm((Owner::Seat(0), Some(id)), &sheet, armed, &mut commands);
        }
        state.apply(&mut world);
        let tall = (crate::play_view::FOV_DEGREES / 2.0).to_radians().tan();
        cast.eye_view = [tall, tall * ASPECT];
        let draw_state = SystemState::new(&mut world);
        Ok(Case {
            world,
            draw_state,
            cast,
            level,
            nodes,
            history: vec![Arc::new(snap)],
            sim,
            id,
            guns,
            first: crate::first_person::FirstPerson::default(),
            eye: Vec3::ZERO,
            head_eyes: None,
            last_ms: 0.0,
            turn: [0.0; 2],
            outside: false,
        })
    }

    /// One sim step with `command`. The first step also presses the draw
    /// key (`Action::Holster`), which draws the weapon for good
    /// (`Sheath::Drawn`): a gun can then be raised to aim, and a blade is
    /// lit.
    fn step(&mut self, command: Command) {
        let mut input = TickInput::default();
        let command = Command {
            holds: command.holds | sim::holds::EYES,
            ..command
        };
        input.insert(Seat(0), command);
        if self.sim.tick() == 0 {
            input.act(Seat(0), sim::action::Action::Holster);
        }
        let tick = self.sim.tick() + 1;
        let snap = sim::step(
            &mut self.sim,
            tick,
            &input,
            STEP_MS as u32,
            StepReason::Authority,
        );
        self.history.push(Arc::new(snap));
        if self.history.len() > 8 {
            self.history.remove(0);
        }
        let newest = self.history.last().cloned().expect("a snapshot");
        self.cast.follow((&newest, &self.level), None, None);
    }

    /// The gun that fired in the newest step: a shot starts the torso's
    /// shot again (its animation or its flip changes), and the hands it
    /// left say which gun fired (`Shooting::hands`).
    fn shot(&self) -> Option<&'static str> {
        let [.., was, now] = self.history.as_slice() else {
            return None;
        };
        let body = |snap: &Snapshot| snap.body(Seat(0)).copied();
        let (was, now) = (body(was)?, body(now)?);
        let torso = |e: &sim::EntityState| e.player.map(|p| (p.torso.anim, p.torso.flip));
        let shooting = now.fighter?.shooting;
        let started = torso(&was) != torso(&now)
            && now.player.is_some_and(|p| {
                matches!(
                    p.torso.anim,
                    sim::motion::Anim::BOTH_ATTACK2 | sim::motion::Anim::BOTH_ATTACK3
                )
            });
        started.then_some(if shooting.hands & 2 != 0 {
            "left"
        } else {
            "right"
        })
    }

    /// The body drawn at `ms` (between the two newest steps, as the game
    /// draws it), `frame_ms` after the last frame, in the game's own order
    /// (`play_view`). The eye is planned before the body is posed
    /// (`FirstPerson::plan`), from the head as it was drawn on the frame
    /// before. The hands reach for the sim's blades
    /// (`sim_blades::in_hands`). The camera turns with the own gun's kick.
    /// Once the body is posed, the camera takes the planned eye, and the
    /// drawn head's eyes are kept for the next frame's plan.
    fn draw(&mut self, assets: &Assets, ms: f64, frame_ms: f32) {
        let at = crate::cast::blended(&self.history, self.id, ms);
        let figure = self.cast.figure(self.id);
        let planning = at.as_ref().map(|at| crate::first_person::Planning {
            eye_height: (Vec3::from_array(at.origin) + Vec3::Z * at.state.eye_height)
                * collision::UNIT,
            over_origin: at.state.eye_height * collision::UNIT,
            angles: at.view,
            blade: figure.is_some_and(crate::cast::Figure::blade),
            stepped: crate::first_person::stepped(&self.history, self.id, (self.last_ms, ms)),
            dt: frame_ms / 1000.0,
            tumbling: at.alive && sim::motion::tumbles(&at.state),
            sighted: figure.map_or(0.0, crate::cast::Figure::sighted),
            gun: figure.is_some_and(crate::cast::Figure::gun),
        });
        self.last_ms = ms;
        let planned = planning
            .as_ref()
            .filter(|_| !self.outside)
            .and_then(|planning| self.first.plan(planning));
        self.cast.eye = planned;
        // The view looked through: the game's field of view up and down,
        // wider with a blade in hand (`FirstPerson::widening`).
        let tall = (crate::play_view::FOV_DEGREES * self.first.widening() / 2.0)
            .to_radians()
            .tan();
        self.cast.eye_view = [tall, tall * ASPECT];
        // The camera turns past the view with the own gun's kick as the
        // game turns it, and the gun with it (`Cast::eye_turn`).
        let shown = (self.history.iter().rev())
            .find(|snap| snap.time_ms as f64 <= ms)
            .or(self.history.first());
        self.turn = shown
            .and_then(|snap| snap.body(Seat(0)))
            .and_then(|body| body.fighter)
            .map_or([0.0; 2], |fighter| {
                sim::combat::bloom::kick_at(&fighter.shooting, ms.max(0.0) as u64)
            });
        if self.outside {
            self.turn = [0.0; 2];
        }
        self.cast.eye_turn = self.turn;
        self.cast
            .steer(&self.history, ms, frame_ms, &[self.id], None);
        // Where the sim's blades are, for the hands that grip them to reach.
        let block = (self.cast.figure(self.id)).and_then(crate::cast::Figure::block_reach);
        let blades =
            crate::sim_blades::in_hands(&self.level, (&self.history, ms), self.id, None, block);
        let mut reach = crate::cast::Reaching::new();
        if !blades.is_empty() {
            reach.insert(self.id, blades);
        }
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
            let _ = self.cast.draw(
                (&self.history, &self.level),
                ms,
                (&[self.id], &reach),
                Some(self.id),
                None,
                &mut transforms,
                &mut props,
            );
        }
        self.draw_state.apply(&mut self.world);
        // The camera's eye, and the drawn head's eyes for the next frame.
        let eyes = assets.head.and_then(|(hook, at)| {
            let node = *self.nodes.get(hook)?;
            Some(self.global(node).transform_point(at))
        });
        self.head_eyes = eyes;
        if let Some(planning) = &planning {
            self.eye = if self.outside {
                planning.eye_height
            } else {
                let under = self.cast.drawn_under(self.id);
                self.first.probe_seen(planning, eyes, under)
            };
        }
    }

    /// `entity`'s place in the game's space: its transform under each of
    /// its parents'.
    fn global(&self, entity: Entity) -> Transform {
        let mut at = self
            .world
            .get::<Transform>(entity)
            .copied()
            .unwrap_or(Transform::IDENTITY);
        let mut parent = self.world.get::<ChildOf>(entity).map(ChildOf::parent);
        while let Some(above) = parent {
            let local = self
                .world
                .get::<Transform>(above)
                .copied()
                .unwrap_or(Transform::IDENTITY);
            at = local.mul_transform(at);
            parent = self.world.get::<ChildOf>(above).map(ChildOf::parent);
        }
        at
    }

    /// What the eyes see now: the camera at the eyes, turned as the view
    /// and past it by the kick (`turn`).
    fn seen(&self, assets: &Assets, ms: f64, dump: Option<&mut String>) -> Seen {
        let Some(at) = crate::cast::blended(&self.history, self.id, ms) else {
            return Seen::default();
        };
        // Seen from outside, the camera stands 2.6 m behind the eye height
        // and 0.35 m over it, looking the way the body looks.
        let eye = if self.outside {
            let (ahead, _, _) = collision::trig::angle_vectors([0.0, at.view[1], 0.0]);
            self.eye - Vec3::from_array(ahead) * 2.6 + Vec3::Z * 0.35
        } else {
            self.eye
        };
        let view = [
            at.view[0] + self.turn[0],
            at.view[1] + self.turn[1],
            at.view[2],
        ];
        let (forward, right, up) = collision::trig::angle_vectors(view);
        let [forward, right, up] = [forward, right, up].map(Vec3::from_array);
        let [tall, wide] = self.cast.eye_view;
        // A point on the screen: across from the left edge and down from
        // the top (0 to 1 on the screen), and how far ahead of the eye.
        let screen = |p: Vec3| {
            let d = p - eye;
            let ahead = d.dot(forward);
            let x = d.dot(right) / ahead.max(1e-4) / wide;
            let y = d.dot(up) / ahead.max(1e-4) / tall;
            ([(x + 1.0) / 2.0, (1.0 - y) / 2.0], ahead)
        };
        let globals: Vec<(Vec3, Quat)> = (self.nodes.iter())
            .map(|&node| {
                let t = self.global(node);
                (t.translation, t.rotation)
            })
            .collect();
        let body_points = assets.skin.posed(&globals);
        // The game's near plane through the own eyes (`fp_tune::Tune::near`).
        let near = self.first.near();
        let mut grid_gun = vec![false; GRID.0 * GRID.1];
        let mut grid_body = vec![false; GRID.0 * GRID.1];
        let mut lines = String::new();
        let mut lay = |corners: [Vec3; 3], grid: &mut Vec<bool>, kind: &str| {
            // The shaders cut the own body near the eye
            // (`first_person::NEAR_CUT_TAG`): all of it within 13 cm, and
            // within 22 cm what stands more than 55° off the way the eye
            // looks. Here a triangle goes by its middle.
            if kind == "body" && !self.outside {
                let middle = (corners[0] + corners[1] + corners[2]) / 3.0 - eye;
                let far = middle.length();
                let off = middle
                    .normalize_or_zero()
                    .dot(forward)
                    .clamp(-1.0, 1.0)
                    .acos();
                if far < 0.13 || (far < 0.22 && off > 55f32.to_radians()) {
                    return;
                }
            }
            let seen = corners.map(screen);
            if seen.iter().any(|(_, ahead)| *ahead < near) {
                return;
            }
            let [a, b, c] = seen.map(|(p, _)| p);
            use std::fmt::Write;
            let _ = writeln!(
                lines,
                "{kind} {:.4} {:.4} {:.4} {:.4} {:.4} {:.4} {:.3}",
                a[0],
                a[1],
                b[0],
                b[1],
                c[0],
                c[1],
                (seen[0].1 + seen[1].1 + seen[2].1) / 3.0
            );
            let (lo_x, hi_x) = (a[0].min(b[0]).min(c[0]), a[0].max(b[0]).max(c[0]));
            let (lo_y, hi_y) = (a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]));
            let cell = |v: f32, n: usize| ((v * n as f32).floor().max(0.0) as usize).min(n);
            let edge = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
                (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
            };
            for gy in cell(lo_y, GRID.1)..cell(hi_y, GRID.1).min(GRID.1 - 1) + 1 {
                for gx in cell(lo_x, GRID.0)..cell(hi_x, GRID.0).min(GRID.0 - 1) + 1 {
                    let p = [
                        (gx as f32 + 0.5) / GRID.0 as f32,
                        (gy as f32 + 0.5) / GRID.1 as f32,
                    ];
                    let (e0, e1, e2) = (edge(a, b, p), edge(b, c, p), edge(c, a, p));
                    let inside = (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0)
                        || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0);
                    if inside {
                        grid[gy * GRID.0 + gx] = true;
                    }
                }
            }
        };
        let mut guns = [None, None];
        let mut muzzles = [None, None];
        for (k, (root, tris, muzzle)) in self.guns.iter().enumerate() {
            let place = self.global(*root);
            let shown = self
                .world
                .get::<Visibility>(*root)
                .is_none_or(|v| *v != Visibility::Hidden);
            if !shown {
                continue;
            }
            let mut middle = Vec3::ZERO;
            for tri in tris {
                let corners = tri.map(|p| place.transform_point(p));
                middle += (corners[0] + corners[1] + corners[2]) / 3.0;
                lay(corners, &mut grid_gun, "gun");
            }
            let middle = middle / tris.len().max(1) as f32;
            let (p, ahead) = screen(middle);
            guns[k.min(1)] = (ahead > near).then_some(p);
            muzzles[k.min(1)] = Some(place.transform_point(*muzzle));
        }
        for tri in &assets.skin.triangles {
            let corners = tri.map(|i| body_points[i].0);
            lay(corners, &mut grid_body, "body");
        }
        let share = |grid: &[bool], middle: bool| {
            let (mut on, mut all) = (0, 0);
            for gy in 0..GRID.1 {
                for gx in 0..GRID.0 {
                    let inner = (GRID.0 / 3..2 * GRID.0 / 3).contains(&gx)
                        && (GRID.1 / 3..2 * GRID.1 / 3).contains(&gy);
                    if middle && !inner {
                        continue;
                    }
                    all += 1;
                    on += usize::from(grid[gy * GRID.0 + gx]);
                }
            }
            on as f32 / all.max(1) as f32
        };
        let node_seen = |name: &str| {
            let node = (assets.body_rig.model().nodes.iter())
                .position(|n| n.name.eq_ignore_ascii_case(name))?;
            let (p, ahead) = screen(globals[node].0);
            (ahead > near).then_some(p)
        };
        if let Some(dump) = dump {
            dump.push_str(&lines);
        }
        let in_view = |p: Vec3| {
            let d = p - eye;
            format!(
                "({:.2} {:.2} {:.2})",
                d.dot(forward),
                d.dot(right),
                d.dot(up)
            )
        };
        let node_at = |name: &str| {
            (assets.body_rig.model().nodes.iter())
                .position(|n| n.name.eq_ignore_ascii_case(name))
                .map_or("none".to_string(), |node| in_view(globals[node].0))
        };
        let body = self.history.last().and_then(|snap| snap.body(Seat(0)));
        let fighter = body.and_then(|body| body.fighter);
        let torso = body.and_then(|body| body.player).map(|p| p.torso.anim);
        let sighted = self.cast.figure(self.id).map_or(-1.0, |f| f.sighted());
        let raise = self
            .cast
            .figure(self.id)
            .map_or(-1.0, |f| f.raise_share(ms));
        let posed = fighter.is_some_and(|f| f.pose.legs.is_some() && f.pose.torso.is_some());
        let state = fighter.map_or(String::new(), |f| {
            format!(
                "sheath {:?}, aim {}, aiming {}, torso {torso:?}, posed {posed}, raise {raise:.2}, sighted {sighted:.2}, kick {:.2} {:.2}; ",
                f.sheath, f.shooting.aim, f.shooting.aiming, self.turn[0], self.turn[1]
            )
        });
        let detail = format!(
            "{state}in the view's frame (ahead, right, up): right shoulder {}, right elbow {}, right hand {}, left shoulder {}, left elbow {}, left hand {}, muzzles {} and {}",
            node_at("rbicep_g"),
            node_at("rforearm_g"),
            node_at("rhand_g"),
            node_at("lbicep_g"),
            node_at("lforearm_g"),
            node_at("lhand_g"),
            muzzles[0].map_or("none".into(), in_view),
            muzzles[1].map_or("none".into(), in_view),
        );
        let at_node = |name: &str| {
            let node = (assets.body_rig.model().nodes.iter())
                .position(|n| n.name.eq_ignore_ascii_case(name))?;
            Some(globals[node].0)
        };
        let world = Posed {
            shoulders: [at_node("rbicep_g"), at_node("lbicep_g")],
            hands: [at_node("rhand_g"), at_node("lhand_g")],
            pelvis: at_node("pelvis_g").or_else(|| at_node("torso_g")),
            head: at_node("head_g").or_else(|| at_node("headhook")),
            tips: muzzles,
        };
        let tips = muzzles.map(|tip| {
            let (p, ahead) = screen(tip?);
            (ahead > near).then_some(p)
        });
        let muzzles_in_view = muzzles.map(|muzzle| {
            muzzle.map(|p: Vec3| {
                let d = p - eye;
                Vec3::new(d.dot(forward), d.dot(right), d.dot(up))
            })
        });
        Seen {
            detail,
            shot: None,
            muzzles: muzzles_in_view,
            tips,
            world,
            eye,
            gun_middle: share(&grid_gun, true),
            body_middle: share(&grid_body, true),
            gun_screen: share(&grid_gun, false),
            body_screen: share(&grid_body, false),
            guns,
            hands: [node_seen("rhand_g"), node_seen("lhand_g")],
            elbows: [node_seen("rforearm_g"), node_seen("lforearm_g")],
            ms,
        }
    }
}

/// The command for `doing`, its gun kept out.
fn command(doing: Doing) -> Command {
    Command {
        angles: sim::moves::view_angles(-doing.up_deg, 0.0),
        forward: if doing.running { 127 } else { 0 },
        buttons: if doing.firing {
            sim::buttons::ATTACK
        } else {
            0
        },
        holds: sim::holds::KEEP_OUT
            | if doing.aimed { sim::holds::AIM } else { 0 }
            | if doing.ready { 0 } else { sim::holds::LOWERED },
        ..Command::default()
    }
}

/// `gun` held as `doing` says for `SETTLE_MS`, then for `span_ms` more,
/// each frame drawn 4 ms behind the newest step: what the eyes see in
/// each frame of the span. `dump` names the case's file of triangles.
pub(crate) fn case(
    assets: &mut Assets,
    gun: Gun,
    doing: Doing,
    span_ms: u64,
    dump: Option<&str>,
) -> Result<Vec<Seen>, String> {
    crate::fp_hands::set_pistol_grip(gun.both_hands);
    crate::fp_hands::set_low_ready_after(None);
    let mut case = Case::new(assets, gun)?;
    let mut seen = Vec::new();
    let mut last_draw = 0.0;
    let mut written = String::new();
    let steps = (SETTLE_MS + span_ms) / STEP_MS;
    for step in 0..steps {
        case.step(command(doing));
        let newest = case.history.last().map_or(0, |s| s.time_ms) as f64;
        let ms = newest - 4.0;
        case.draw(assets, ms, (ms - last_draw) as f32);
        last_draw = ms;
        if step * STEP_MS >= SETTLE_MS {
            let last = step + 1 == steps;
            let file = if last && dump.is_some() {
                Some(&mut written)
            } else {
                None
            };
            let mut frame = case.seen(assets, ms, file);
            frame.shot = case.shot();
            seen.push(frame);
        }
    }
    if let (Some(name), Ok(folder)) = (dump, std::env::var("KJK_FP_DUMP")) {
        let _ = std::fs::create_dir_all(&folder);
        let _ = std::fs::write(
            std::path::Path::new(&folder).join(format!("{name}.txt")),
            written,
        );
    }
    Ok(seen)
}

/// A place on the screen as percentages, or "behind" for none.
fn shown(p: Option<[f32; 2]>) -> String {
    p.map_or("behind".into(), |[x, y]| {
        format!("{:.0}%,{:.0}%", x * 100.0, y * 100.0)
    })
}

/// A line about the last frame of a case.
fn summary(seen: &Seen) -> String {
    format!(
        "gun covers {:.0}% of the middle, {:.0}% of the screen; body {:.0}% and {:.0}%; guns at {} and {}; hands at {} and {}; elbows at {} and {}",
        seen.gun_middle * 100.0,
        seen.gun_screen * 100.0,
        seen.body_middle * 100.0,
        seen.body_screen * 100.0,
        shown(seen.guns[0]),
        shown(seen.guns[1]),
        shown(seen.hands[0]),
        shown(seen.hands[1]),
        shown(seen.elbows[0]),
        shown(seen.elbows[1]),
    )
}

/// Restores process-global first-person toggles mutated by pose probes on drop.
struct RestoreGlobals {
    pistol_grip: bool,
    low_ready_after: Option<u32>,
}

impl RestoreGlobals {
    fn save() -> Self {
        Self {
            pistol_grip: crate::fp_hands::pistol_grip(),
            low_ready_after: crate::fp_hands::low_ready_after_ms().map(|ms| ms as u32),
        }
    }
}

impl Drop for RestoreGlobals {
    fn drop(&mut self) {
        crate::fp_hands::set_pistol_grip(self.pistol_grip);
        crate::fp_hands::set_low_ready_after(self.low_ready_after);
    }
}

/// The probes of this module.
pub fn probes() -> Checks {
    let _restore = RestoreGlobals::save();
    let names = ["first_person_survey", "first_person_blade_moves"];
    let mut assets = match Assets::load() {
        Ok(assets) => assets,
        Err(why) => {
            return names
                .map(|name| (name, Ok(format!("skipped: {why}"))))
                .into();
        }
    };
    vec![
        (names[0], survey(&mut assets)),
        (names[1], blade_moves(&mut assets)),
    ]
}

/// A lightsaber in the right hand: a lightsaber's row with a stand-in model
/// that is neither a gun nor a hilt (a woman's head, `pfha01`), because the
/// hilt's own model is not among the files this probe has. The hands reach
/// for the sim's blades as they do in the game, and the blade is drawn as a
/// bar up the weapon node (`bar`).
const SABER: Gun = Gun {
    name: "lightsaber",
    row: 8,
    model: "pfha01",
    ..PISTOL
};

/// The moves of `blade_moves`: each (ms, forward, right, buttons). The body
/// stands, runs, stops, turns back, walks, steps to each side, swings
/// standing and swings at a run.
const BLADE_MOVES: [(u64, i8, i8, u16); 19] = [
    (800, 0, 0, 0),
    (700, 127, 0, 0),
    (700, 0, 0, 0),
    (500, -127, 0, 0),
    (500, 127, 0, 0),
    (700, 0, 0, 0),
    (900, -127, 0, sim::buttons::WALKING),
    (700, 0, 0, 0),
    (500, 0, 127, 0),
    (500, 0, -127, 0),
    (800, 0, 0, 0),
    (96, 0, 0, sim::buttons::ATTACK),
    (1100, 0, 0, 0),
    (400, -127, 0, 0),
    (600, 0, 0, 0),
    (400, 127, 0, 0),
    (96, 127, 0, sim::buttons::ATTACK),
    (700, 127, 0, 0),
    (700, 0, 0, 0),
];
/// The moves in which a blade swings (`BLADE_MOVES`' numbers).
const SWINGS: [usize; 4] = [11, 12, 16, 17];

/// The frames of a case written as screens' triangles, by the move's number
/// and the frame's time, and the times (ms) whose frames are written.
type Dumps<'a> = (Option<&'a mut Vec<(usize, f64, String)>>, &'a [f64]);

/// Where each blade's tip shows on the screen at a frame: the frame's time,
/// the move's number, and each hand's tip.
type Tips = Vec<(f64, usize, [Option<[f32; 2]>; 2])>;

/// A body with `gun` taken through `moves`, looking 15° down, each frame
/// drawn 4 ms behind the newest step: `each` gets the move's number, the
/// frame's time, what the frame shows and the case. With `dumps`, the last
/// frame of each move also leaves its screen's triangles there, by the
/// move's number.
fn through_moves(
    assets: &mut Assets,
    (gun, outside): (Gun, bool),
    moves: &[(u64, i8, i8, u16)],
    dumps: Dumps,
    each: impl FnMut(usize, f64, &Seen, &Case),
) -> Result<(), String> {
    // `KJK_FP_LOOK` names another look (degrees down) than 15.
    let look_down: f32 = std::env::var("KJK_FP_LOOK")
        .ok()
        .and_then(|look| look.trim().parse().ok())
        .unwrap_or(15.0);
    let ground = (crate::course::ring(), look_down, (0, 0.0));
    through_moves_on(assets, (gun, outside), ground, moves, dumps, each)
}

/// `through_moves` on the floor `ground`, looking `look_down` degrees down.
/// From the move numbered `turned.0` on, the body looks `turned.1` degrees
/// to the left of where it looked at first.
fn through_moves_on(
    assets: &mut Assets,
    (gun, outside): (Gun, bool),
    (ground, look_down, turned): (collision::BrushWorld, f32, (usize, f32)),
    moves: &[(u64, i8, i8, u16)],
    (mut dumps, shots): Dumps,
    mut each: impl FnMut(usize, f64, &Seen, &Case),
) -> Result<(), String> {
    crate::fp_hands::set_pistol_grip(false);
    crate::fp_hands::set_low_ready_after(None);
    let mut case = Case::on(assets, gun, ground)?;
    case.outside = outside;
    let mut last = 0.0;
    for (number, &(span, forward, right, buttons)) in moves.iter().enumerate() {
        let steps = span / STEP_MS;
        for step in 0..steps {
            let yaw = if number >= turned.0 { turned.1 } else { 0.0 };
            let mut command = Command {
                angles: sim::moves::view_angles(look_down, yaw),
                forward,
                right,
                buttons,
                ..Command::default()
            };
            // A walk's command has its axes cut to the walk's own
            // (`Command::walk`). With fuller axes the body runs.
            if buttons & sim::buttons::WALKING != 0 {
                command.walk();
            }
            case.step(command);
            let newest = case.history.last().map_or(0, |s| s.time_ms) as f64;
            let ms = newest - 4.0;
            case.draw(assets, ms, (ms - last) as f32);
            last = ms;
            let mut text = String::new();
            let shot = (shots.iter()).any(|&at| (ms - at).abs() < STEP_MS as f64 / 2.0);
            let dump = dumps
                .as_ref()
                .filter(|_| step + 1 == steps || shot)
                .map(|_| &mut text);
            let seen = case.seen(assets, ms, dump);
            if let Some(dumps) = dumps.as_mut()
                && !text.is_empty()
            {
                dumps.push((if shot { usize::MAX } else { number }, ms, text));
            }
            each(number, ms, &seen, &case);
        }
    }
    Ok(())
}

/// A pair firing seen from outside (third person), looking up and level,
/// raised to aim and not: where each muzzle stands from the eyes in the
/// view's frame (centimetres ahead, right and up) every third frame for
/// 0.8 seconds, and which gun fired since the frame before.
fn pair_outside(assets: &mut Assets, lines: &mut Vec<String>) -> Result<(), String> {
    let only = std::env::var("KJK_FP_ONLY").unwrap_or(String::new());
    for (up_deg, aimed) in [(70.0, true), (70.0, false), (0.0, true), (0.0, false)] {
        let name = format!(
            "pair outside firing {up_deg}° up{}",
            if aimed { " aimed" } else { "" }
        );
        if !only.is_empty() && !name.contains(only.as_str()) {
            continue;
        }
        crate::fp_hands::set_pistol_grip(false);
        crate::fp_hands::set_low_ready_after(None);
        let mut case = Case::new(assets, PAIR)?;
        case.outside = true;
        let doing = Doing {
            up_deg,
            aimed,
            running: false,
            firing: true,
            ready: true,
        };
        let mut last_draw = 0.0;
        let mut fired: Vec<&'static str> = Vec::new();
        let steps = (SETTLE_MS + 800) / STEP_MS;
        let cm = |p: Option<Vec3>| {
            p.map_or("none".to_string(), |p| {
                format!("({:.1} {:.1} {:.1})", p.x * 100.0, p.y * 100.0, p.z * 100.0)
            })
        };
        for step in 0..steps {
            case.step(command(doing));
            let newest = case.history.last().map_or(0, |s| s.time_ms) as f64;
            let ms = newest - 4.0;
            case.draw(assets, ms, (ms - last_draw) as f32);
            last_draw = ms;
            fired.extend(case.shot());
            if step * STEP_MS >= SETTLE_MS && step % 3 == 0 {
                let frame = case.seen(assets, ms, None);
                lines.push(format!(
                    "{name} at {ms:.0} ms: muzzles at {} and {}{}",
                    cm(frame.muzzles[0]),
                    cm(frame.muzzles[1]),
                    if fired.is_empty() {
                        String::new()
                    } else {
                        format!("; the {} gun fired", fired.join(" and "))
                    }
                ));
                fired.clear();
            }
        }
    }
    Ok(())
}

/// A lit blade looked through the own eyes, the body taken through
/// `BLADE_MOVES`. For each hand, the most the point up its blade moves on
/// the screen within 48 ms (6 frames at 125 frames a second), outside the
/// swings, and when. A change of gait that moves the blade faster than a
/// run's own sway shows here. Also how far the eye sways from the eye
/// height while the body runs and while it swings (centimetres: ahead,
/// across, and up and down).
///
/// `KJK_FP_TRACE` takes two times (ms): each frame between them is listed
/// with what the body plays and where its hands and blades show.
fn blade_moves(assets: &mut Assets) -> Result<String, String> {
    let mut lines = Vec::new();
    let trace: Option<(f64, f64)> = std::env::var("KJK_FP_TRACE").ok().and_then(|v| {
        let (a, b) = v.split_once(',')?;
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    });
    {
        let gun = SABER;
        const WINDOW: usize = 6;
        let mut tips: Tips = Vec::new();
        let mut plays: Vec<(f64, String)> = Vec::new();
        // The eye's sway by kind of move: standing, running or walking, and
        // swinging. Each keeps the least and the most of each axis.
        let mut sway = [[(f32::MAX, f32::MIN); 3]; 3];
        // How much of the screen the own body covers at most, by kind of
        // move: of its middle, and of all of it.
        let mut covered = [[0.0_f32; 2]; 3];
        // The eye's quick sway by kind of move: the most each axis moves
        // within any 0.4 seconds. `recent` holds those seconds' places.
        let mut quick = [[0.0_f32; 3]; 3];
        // How far the eye stands from the drawn head's eyes at most, by
        // kind of move: behind them and above them (metres).
        let mut apart = [[0.0_f32; 2]; 3];
        let mut recent: std::collections::VecDeque<(f64, usize, [f32; 3])> = Default::default();
        // When the own body covered the most of the screen, by kind of
        // move.
        let mut covered_at = [0.0_f64; 3];
        let mut traced = Vec::new();
        // `KJK_FP_SHOTS` lists times (ms) whose frames are written to the
        // `KJK_FP_DUMP` folder as `inside_<gun>_<ms>.txt`.
        let shots: Vec<f64> = std::env::var("KJK_FP_SHOTS")
            .map(|v| {
                v.split(',')
                    .filter_map(|at| at.trim().parse().ok())
                    .collect()
            })
            .unwrap_or(Vec::new());
        let mut dumps = Vec::new();
        through_moves(
            assets,
            (gun, false),
            &BLADE_MOVES,
            ((!shots.is_empty()).then_some(&mut dumps), &shots),
            |number, ms, seen, case| {
                tips.push((ms, number, seen.tips));
                let body = case.history.last().and_then(|snap| snap.body(Seat(0)));
                let parts = body
                    .and_then(|body| body.player)
                    .map(|p| format!("{:?}/{:?}", p.legs.anim, p.torso.anim))
                    .unwrap_or(String::new());
                if plays.last().is_none_or(|(_, was)| *was != parts) {
                    plays.push((ms, parts.clone()));
                }
                if let Some(at) = crate::cast::blended(&case.history, case.id, ms) {
                    let height = (Vec3::from_array(at.origin) + Vec3::Z * at.state.eye_height)
                        * collision::UNIT;
                    let (forward, right, up) =
                        collision::trig::angle_vectors([0.0, at.view[1], 0.0]);
                    let off = seen.eye - height;
                    let off = [forward, right, up].map(|axis| off.dot(Vec3::from_array(axis)));
                    let (_, forward_cmd, right_cmd, _) = BLADE_MOVES[number];
                    let kind = if SWINGS.contains(&number) {
                        2
                    } else if forward_cmd != 0 || right_cmd != 0 {
                        1
                    } else {
                        0
                    };
                    if let Some(head) = case.head_eyes.filter(|_| ms > 1000.0) {
                        let from_head = seen.eye - head;
                        let behind = -from_head.dot(Vec3::from_array(forward));
                        apart[kind][0] = apart[kind][0].max(behind);
                        apart[kind][1] = apart[kind][1].max(from_head.z);
                    }
                    recent.push_back((ms, kind, off));
                    while recent.front().is_some_and(|(at, ..)| ms - at > 400.0) {
                        recent.pop_front();
                    }
                    if ms > 1000.0 && recent.iter().all(|(_, was, _)| *was == kind) {
                        for axis in 0..3 {
                            let (least, most) = recent.iter().fold(
                                (f32::MAX, f32::MIN),
                                |(least, most), (_, _, at)| {
                                    (least.min(at[axis]), most.max(at[axis]))
                                },
                            );
                            quick[kind][axis] = quick[kind][axis].max(most - least);
                        }
                    }
                    if ms > 600.0 {
                        for (range, now) in sway[kind].iter_mut().zip(off) {
                            *range = (range.0.min(now), range.1.max(now));
                        }
                        covered[kind][0] = covered[kind][0].max(seen.body_middle);
                        if seen.body_screen > covered[kind][1] {
                            covered[kind][1] = seen.body_screen;
                            covered_at[kind] = ms;
                        }
                    }
                }
                if trace.is_some_and(|(from, to)| (from..=to).contains(&ms)) {
                    let at = |p: Option<[f32; 2]>| shown(p);
                    traced.push(format!(
                    "trace {} at {ms:.0} ms: {parts}; hands {} and {}; blades {} and {}; eye ({:.3} {:.3} {:.3})",
                    gun.name,
                    at(seen.hands[0]),
                    at(seen.hands[1]),
                    at(seen.tips[0]),
                    at(seen.tips[1]),
                    seen.eye.x,
                    seen.eye.y,
                    seen.eye.z,
                ));
                }
            },
        )?;
        if let Ok(folder) = std::env::var("KJK_FP_DUMP") {
            let _ = std::fs::create_dir_all(&folder);
            for (_, ms, text) in dumps.iter().filter(|(number, ..)| *number == usize::MAX) {
                let name = format!("inside_{}_{ms:05.0}.txt", gun.name.replace(' ', "-"));
                let _ = std::fs::write(std::path::Path::new(&folder).join(name), text);
            }
        }
        for (hand, side) in ["right", "left"].into_iter().enumerate() {
            if gun.pair || hand == 0 {
                // The largest moves within the window, outside the swings,
                // at least 150 ms apart.
                let mut moves: Vec<(f32, f64)> = Vec::new();
                for k in WINDOW..tips.len() {
                    let ((ms, number, now), (_, _, was)) = (tips[k], tips[k - WINDOW]);
                    if ms < 600.0 || SWINGS.contains(&number) {
                        continue;
                    }
                    if let (Some(a), Some(b)) = (was[hand], now[hand]) {
                        let moved = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
                        moves.push((moved, ms));
                    }
                }
                moves.sort_by(|a, b| b.0.total_cmp(&a.0));
                let mut top: Vec<(f32, f64)> = Vec::new();
                for (moved, ms) in moves {
                    if top.iter().all(|(_, at)| (at - ms).abs() > 150.0) {
                        top.push((moved, ms));
                    }
                    if top.len() == 6 {
                        break;
                    }
                }
                let listed: Vec<String> = top
                    .iter()
                    .map(|(moved, ms)| format!("{:.1}% at {ms:.0} ms", moved * 100.0))
                    .collect();
                lines.push(format!(
                    "{} {side} blade: the most it moves on the screen within 48 ms, outside the swings: {}",
                    gun.name,
                    listed.join(", ")
                ));
            }
        }
        let kinds = ["standing", "moving", "swinging"];
        for (kind, [behind, above]) in kinds.iter().zip(apart) {
            lines.push(format!(
                "{} eye while {kind}: it stands at most {:.1} cm behind the drawn head's eyes and {:.1} cm above them",
                gun.name,
                behind * 100.0,
                above * 100.0
            ));
        }
        for (kind, [ahead, across, up]) in kinds.iter().zip(quick) {
            lines.push(format!(
                "{} eye while {kind}: within any 0.4 seconds it moves at most {:.1} cm ahead and back, {:.1} cm across, {:.1} cm up and down",
                gun.name,
                ahead * 100.0,
                across * 100.0,
                up * 100.0
            ));
        }
        for (((kind, ranges), [middle, screen]), at) in
            kinds.iter().zip(sway).zip(covered).zip(covered_at)
        {
            let [ahead, across, up] = ranges.map(|(least, most)| (most - least).max(0.0) * 100.0);
            lines.push(format!(
                "{} eye while {kind}: sways {ahead:.1} cm ahead and back, {across:.1} cm across, {up:.1} cm up and down; the body covers at most {:.0}% of the middle of the screen and {:.0}% of the screen (at {at:.0} ms)",
                gun.name,
                middle * 100.0,
                screen * 100.0
            ));
        }
        let listed: Vec<String> = plays
            .iter()
            .map(|(ms, parts)| format!("{ms:.0} {parts}"))
            .collect();
        lines.push(format!("{} plays: {}", gun.name, listed.join("; ")));
        lines.extend(traced);
    }
    lines.extend(upright_outside(assets)?);
    let (level, sloped) = slope_eye(assets)?;
    lines.extend(sloped);
    check(level, lines.join("\n    "))
}

/// The moves of `upright_outside`: standing, a walk forward and a run
/// forward. The body stands for 2 seconds first. A lightsaber takes about
/// 0.8 seconds to light, and the stance must have settled before it is
/// measured.
const UPRIGHT_MOVES: [(u64, i8, i8, u16); 3] = [
    (2000, 0, 0, 0),
    (2900, 127, 0, sim::buttons::WALKING),
    (1500, 127, 0, 0),
];

/// How much of the end of each of `UPRIGHT_MOVES` is measured (ms): half a
/// second of standing, one stride of the plain walk (26 frames at 20 a
/// second) and one stride of the run (26 frames at 40 a second).
const UPRIGHT_SPANS: [f64; 3] = [500.0, 1300.0, 650.0];

/// Times in the walk and in the run of `UPRIGHT_MOVES` (ms) whose frames
/// are written out as well: each a quarter of a stride after the one
/// before, so the walk and the run are each seen at four steps.
const UPRIGHT_SHOTS: [f64; 8] = [
    3700.0, 4028.0, 4348.0, 4676.0, 5804.0, 5964.0, 6124.0, 6292.0,
];

/// What `upright_outside` adds up over the measured end of one move.
#[derive(Clone, Copy)]
struct Carried {
    /// The line from the pelvis to the head, summed.
    spine: Vec3,
    /// How much higher the left shoulder stands than the right one (cm),
    /// summed.
    shoulders: f32,
    /// The line from the right shoulder to the left one, summed.
    across: Vec3,
    /// Each blade's line from its hand, summed.
    blades: [Vec3; 2],
    /// The least and the most each hand stands ahead of the pelvis
    /// (metres).
    ahead: [(f32, f32); 2],
    /// The least and the most each blade leans forward (degrees).
    tilts: [(f32, f32); 2],
    /// The least and the most the left shoulder stands ahead of the right
    /// one (degrees).
    turn: (f32, f32),
    frames: f32,
}

/// How a body with a lightsaber carries itself standing, walking and
/// running, seen from outside. Each is taken over the end of
/// its move (`UPRIGHT_SPANS`). The spine's lean is the angle of the line
/// from the pelvis to the head from straight up, and how much of it is to
/// the body's left. The shoulders' tilt is how much higher the left
/// shoulder stands than the right one (centimetres). The chest's turn is
/// how far the left shoulder stands ahead of the right one (degrees), on
/// average and from its least to its most. Each blade's lean is its angle
/// from straight up, and how much of it is to the body's left. Each hand's
/// swing is how far it moves forward and back against the pelvis
/// (centimetres). Each blade's tip is how far its lean forward changes
/// (degrees).
fn upright_outside(assets: &mut Assets) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    {
        let gun = SABER;
        let empty = Carried {
            spine: Vec3::ZERO,
            shoulders: 0.0,
            across: Vec3::ZERO,
            blades: [Vec3::ZERO; 2],
            ahead: [(f32::MAX, f32::MIN); 2],
            tilts: [(f32::MAX, f32::MIN); 2],
            turn: (f32::MAX, f32::MIN),
            frames: 0.0,
        };
        let mut sums = [empty; 3];
        let ends: Vec<f64> = UPRIGHT_MOVES
            .iter()
            .scan(0.0, |total, &(span, ..)| {
                *total += span as f64;
                Some(*total)
            })
            .collect();
        let mut dumps = Vec::new();
        let mut plays = [const { String::new() }; 3];
        through_moves(
            assets,
            (gun, true),
            &UPRIGHT_MOVES,
            (Some(&mut dumps), &UPRIGHT_SHOTS),
            |number, ms, seen, case| {
                if ms < ends[number] - UPRIGHT_SPANS[number] {
                    return;
                }
                let body = case.history.last().and_then(|snap| snap.body(Seat(0)));
                plays[number] = body
                    .and_then(|body| Some((body.player?, body.fighter?)))
                    .map(|(p, f)| {
                        format!(
                            "{:?} over {:?}, sheath {:?}",
                            p.torso.anim, p.legs.anim, f.sheath
                        )
                    })
                    .unwrap_or(String::new());
                let posed = seen.world;
                let (Some(pelvis), Some(head)) = (posed.pelvis, posed.head) else {
                    return;
                };
                let sum = &mut sums[number];
                sum.spine += (head - pelvis).normalize_or_zero();
                if let [Some(right), Some(left)] = posed.shoulders {
                    sum.shoulders += (left.z - right.z) * 100.0;
                    let across = (left - right).normalize_or_zero();
                    sum.across += across;
                    // The body looks along +X, so its left is +Y.
                    let turn = across.x.atan2(across.y).to_degrees();
                    sum.turn = (sum.turn.0.min(turn), sum.turn.1.max(turn));
                }
                for hand in 0..2 {
                    if let (Some(tip), Some(at)) = (posed.tips[hand], posed.hands[hand]) {
                        let way = (tip - at).normalize_or_zero();
                        sum.blades[hand] += way;
                        let ahead = at.x - pelvis.x;
                        let (least, most) = sum.ahead[hand];
                        sum.ahead[hand] = (least.min(ahead), most.max(ahead));
                        let tilt = way.x.atan2(way.z).to_degrees();
                        let (least, most) = sum.tilts[hand];
                        sum.tilts[hand] = (least.min(tilt), most.max(tilt));
                    }
                }
                sum.frames += 1.0;
            },
        )?;
        // The body looks along +X, so its left is +Y.
        let lean = |v: Vec3| {
            let v = v.normalize_or_zero();
            (
                v.z.clamp(-1.0, 1.0).acos().to_degrees(),
                v.y.clamp(-1.0, 1.0).asin().to_degrees(),
            )
        };
        let names = ["1-standing", "2-walking", "3-running"];
        if let Ok(folder) = std::env::var("KJK_FP_DUMP") {
            let _ = std::fs::create_dir_all(&folder);
            for (number, ms, text) in &dumps {
                let phase = match names.get(*number) {
                    Some(phase) => (*phase).to_string(),
                    None => {
                        let during = ends.iter().position(|end| ms < end).unwrap_or(2);
                        format!("{}-at-{ms:.0}", names[during])
                    }
                };
                let name = format!("outside_{}_{phase}.txt", gun.name.replace(' ', "-"));
                let _ = std::fs::write(std::path::Path::new(&folder).join(name), text);
            }
        }
        for ((name, sum), plays) in ["standing", "walking", "running"]
            .iter()
            .zip(sums)
            .zip(&plays)
        {
            let frames = sum.frames.max(1.0);
            let (spine_lean, spine_left) = lean(sum.spine / frames);
            let turn = sum.across.x.atan2(sum.across.y).to_degrees();
            let hands = if gun.pair { 2 } else { 1 };
            let blades: Vec<String> = (0..hands)
                .map(|hand| {
                    let (lean, left) = lean(sum.blades[hand] / frames);
                    format!("{lean:.0}° ({left:.0}° to the left)")
                })
                .collect();
            let swings = sum
                .ahead
                .map(|(least, most)| ((most - least).max(0.0)) * 100.0);
            let swung: Vec<String> = (0..hands)
                .map(|hand| format!("{:.0} cm", swings[hand]))
                .collect();
            let tilts = sum.tilts.map(|(least, most)| (most - least).max(0.0));
            let tilted: Vec<String> = (0..hands)
                .map(|hand| format!("{:.0}°", tilts[hand]))
                .collect();
            lines.push(format!(
                "{} seen from outside, {name} ({plays}): the spine leans {spine_lean:.1}° ({spine_left:.1}° to the left), the left shoulder stands {:.1} cm higher than the right and {turn:.0}° ahead of it ({:.0}° to {:.0}°), the blades lean {}, the hands swing {}, the blades tip {} forward and back",
                gun.name,
                sum.shoulders / frames,
                sum.turn.0,
                sum.turn.1,
                blades.join(" and "),
                swung.join(" and "),
                tilted.join(" and ")
            ));
        }
    }
    Ok(lines)
}

/// The moves of `slope_eye`: the body stands while its lightsaber lights,
/// runs forward, stands, and walks forward.
const SLOPE_MOVES: [(u64, i8, i8, u16); 4] = [
    (1200, 0, 0, 0),
    (1100, 127, 0, 0),
    (1600, 0, 0, 0),
    (1600, 127, 0, sim::buttons::WALKING),
];

/// The slope of `slope_eye`'s ramp (degrees), and how far down the body
/// looks on it (degrees).
const SLOPE_DEG: f32 = 25.0;
const SLOPE_LOOK_DEG: f32 = 60.0;

/// The flat floor of the probes with a ramp on it. The ramp starts 1 m
/// ahead of where the body starts, rises `slope` degrees along the way
/// the body looks, and is 16 m long and 12 m wide.
fn sloped(slope: f32) -> collision::BrushWorld {
    let rise = 16.0 * crate::course::tan_deg(slope);
    crate::course::ring().with(collision::Brush::ramp(
        [1.0, -6.0, 0.0],
        [17.0, 6.0, rise],
        0,
        false,
    ))
}

/// What `slope_eye` adds up over the measured end of one move.
#[derive(Clone, Copy, Default)]
struct Sloped {
    /// The eye from the drawn head's eyes: up, and ahead along the view's
    /// level line (metres).
    eye: [f32; 2],
    /// The drawn head's eyes from the eye height lowered as the body is
    /// drawn: up and ahead (metres).
    head: [f32; 2],
    /// How far the body is drawn below where its box stands (metres).
    under: f32,
    /// The share of the screen the own body covers.
    body: f32,
    /// How high the box stands over the floor it started on (metres).
    height: f32,
    /// How high the hips stand over the box's soles (metres).
    hips: f32,
    frames: f32,
}

/// Where the eye stands against the drawn head's eyes on a slope and on
/// level ground, looking 60° down: with a lightsaber and with a blaster
/// rifle. The body runs onto the ramp, stands there and then walks
/// up it (`SLOPE_MOVES`). The last half second of the stand and of the walk
/// are measured: how far the eye stands above the head's eyes and ahead of
/// them (centimetres, averaged), where the head's eyes stand from the eye
/// height lowered as the body is drawn, how far the body is drawn below
/// where its box stands (`Cast::drawn_under`), and how much of the screen
/// the own body covers.
///
/// On a slope the eye stands within 2 cm of where it stands on level ground,
/// above the head's eyes and ahead of them.
///
/// `KJK_FP_SLOPE` names another look (degrees down), a turn to the left
/// that the body makes once it stands on the ramp (degrees) and another
/// slope (degrees), split by commas. `KJK_FP_SHOTS` lists times (ms) whose
/// frames are written to the `KJK_FP_DUMP` folder as well.
fn slope_eye(assets: &mut Assets) -> Result<(bool, Vec<String>), String> {
    let mut asked = std::env::var("KJK_FP_SLOPE").unwrap_or(String::new());
    asked.push_str(",,");
    let mut asked = asked.split(',').map(|part| part.trim().parse::<f32>().ok());
    let mut next = |otherwise: f32| asked.next().flatten().unwrap_or(otherwise);
    let (look, turn, slope) = (next(SLOPE_LOOK_DEG), next(0.0), next(SLOPE_DEG));
    let shots: Vec<f64> = std::env::var("KJK_FP_SHOTS")
        .map(|v| {
            v.split(',')
                .filter_map(|at| at.trim().parse().ok())
                .collect()
        })
        .unwrap_or(Vec::new());
    let mut lines = Vec::new();
    let mut level = true;
    let ends: Vec<f64> = SLOPE_MOVES
        .iter()
        .scan(0.0, |total, &(span, ..)| {
            *total += span as f64;
            Some(*total)
        })
        .collect();
    for gun in [SABER, RIFLE] {
        // By ground (level, sloped) and by move (standing, walking).
        let mut sums = [[Sloped::default(); 2]; 2];
        let mut plays = [const { String::new() }; 2];
        for (ground, sloping) in [(crate::course::ring(), false), (sloped(slope), true)] {
            let mut dumps = Vec::new();
            through_moves_on(
                assets,
                (gun, false),
                (ground, look, (2, turn)),
                &SLOPE_MOVES,
                (Some(&mut dumps), &shots),
                |number, ms, seen, case| {
                    let kind = match number {
                        2 => 0,
                        3 => 1,
                        _ => return,
                    };
                    if ms < ends[number] - 500.0 {
                        return;
                    }
                    let (Some(head), Some(at)) = (
                        case.head_eyes,
                        crate::cast::blended(&case.history, case.id, ms),
                    ) else {
                        return;
                    };
                    if sloping {
                        plays[kind] =
                            format!("{:?} over {:?}", at.state.torso.anim, at.state.legs.anim);
                    }
                    let (forward, _, _) = collision::trig::angle_vectors([0.0, at.view[1], 0.0]);
                    let forward = Vec3::from_array(forward);
                    let under = case.cast.drawn_under(case.id);
                    let base = (Vec3::from_array(at.origin) + Vec3::Z * at.state.eye_height)
                        * collision::UNIT
                        - Vec3::Z * under;
                    let (from_head, from_base) = (seen.eye - head, head - base);
                    let sum = &mut sums[usize::from(sloping)][kind];
                    sum.eye[0] += from_head.z;
                    sum.eye[1] += from_head.dot(forward);
                    sum.head[0] += from_base.z;
                    sum.head[1] += from_base.dot(forward);
                    sum.under += under;
                    sum.body += seen.body_screen;
                    sum.height += at.origin[2] * collision::UNIT;
                    if let Some(pelvis) = seen.world.pelvis {
                        sum.hips += pelvis.z - crate::cast::soles(at.origin).z;
                    }
                    sum.frames += 1.0;
                },
            )?;
            if let Ok(folder) = std::env::var("KJK_FP_DUMP") {
                let _ = std::fs::create_dir_all(&folder);
                for (number, ms, text) in &dumps {
                    let when = match *number {
                        2 => "standing".to_string(),
                        3 => "walking".to_string(),
                        usize::MAX => format!("at-{ms:05.0}"),
                        _ => continue,
                    };
                    let name = format!(
                        "slope_{}_{}_{when}.txt",
                        gun.name.replace(' ', "-"),
                        if sloping { "sloped" } else { "level" },
                    );
                    let _ = std::fs::write(std::path::Path::new(&folder).join(name), text);
                }
            }
        }
        for (kind, name) in ["standing", "walking"].into_iter().enumerate() {
            let [flat, ramp] = [0, 1].map(|ground| {
                let sum = sums[ground][kind];
                let frames = sum.frames.max(1.0);
                let cm = |v: f32| v / frames * 100.0;
                (
                    sum.eye.map(cm),
                    sum.head.map(cm),
                    cm(sum.under),
                    cm(sum.body),
                    sum.height / frames,
                    cm(sum.hips),
                )
            });
            lines.push(format!(
                "{} eye {name} on a {slope}° slope ({}), looking {look}° down: {:.1} cm above the drawn head's eyes and {:.1} cm ahead of them ({:.1} cm and {:.1} cm on level ground); the head's eyes stand {:.1} cm above the lowered eye height and {:.1} cm ahead of it ({:.1} cm and {:.1} cm on level ground); the body is drawn {:.1} cm below its box, its hips stand {:.1} cm over the box's soles ({:.1} cm on level ground), and it covers {:.0}% of the screen ({:.0}% on level ground); the box stands {:.2} m up the ramp",
                gun.name,
                plays[kind],
                ramp.0[0],
                ramp.0[1],
                flat.0[0],
                flat.0[1],
                ramp.1[0],
                ramp.1[1],
                flat.1[0],
                flat.1[1],
                ramp.2,
                ramp.5,
                flat.5,
                ramp.3,
                flat.3,
                ramp.4
            ));
            // The body must have stood on the ramp.
            level &= ramp.4 > 0.3
                && (ramp.0[0] - flat.0[0]).abs() <= 2.0
                && (ramp.0[1] - flat.0[1]).abs() <= 2.0;
        }
    }
    Ok((level, lines))
}

/// Every gun at a few looks, at ease and aimed: a line each, as a report.
fn survey(assets: &mut Assets) -> Result<String, String> {
    let mut lines = Vec::new();
    let mut problems = Vec::new();
    let only = std::env::var("KJK_FP_ONLY").unwrap_or(String::new());
    // `KJK_FP_PITCHES` names other looks (degrees up, split by commas).
    let looks: Vec<f32> = std::env::var("KJK_FP_PITCHES")
        .ok()
        .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![89.0, 70.0, 45.0, 0.0, -45.0, -70.0, -89.0]);
    for gun in [PISTOL, PISTOL_BOTH, PAIR, RIFLE, BOWCASTER, REPEATER, HEAVY] {
        for &up_deg in &looks {
            for (aimed, running, ready) in [
                (false, false, false),
                (false, false, true),
                (true, false, true),
                (false, true, false),
                (false, true, true),
            ] {
                let doing = Doing {
                    up_deg,
                    aimed,
                    running,
                    firing: false,
                    ready,
                };
                let name = format!(
                    "{}_{}{}{}",
                    gun.name.replace(' ', "-"),
                    up_deg as i32,
                    if aimed {
                        "_aimed"
                    } else if ready {
                        "_ready"
                    } else {
                        "_at-ease"
                    },
                    if running { "_running" } else { "" },
                );
                if !name.contains(only.as_str()) {
                    continue;
                }
                let seen = case(assets, gun, doing, 64, Some(&name))?;
                let last = seen.last().cloned().unwrap_or(Seen::default());
                let finite = last.gun_screen.is_finite()
                    && last.body_screen.is_finite()
                    && last.gun_middle.is_finite()
                    && last.body_middle.is_finite();
                if !finite || last.gun_screen >= 0.90 || last.body_screen >= 0.90 {
                    problems.push(format!(
                        "{name}: occlusion/NaN (gun {:.0}%, body {:.0}%)",
                        last.gun_screen * 100.0,
                        last.body_screen * 100.0
                    ));
                }
                lines.push(format!("{name}: {}; {}", summary(&last), last.detail));
            }
        }
    }
    // A pair firing, looking up and level, at the hip and at the sights:
    // where each gun, hand and elbow stands on the screen every third frame
    // for 0.8 seconds, the camera turned by the kick as the game turns it.
    // `KJK_FP_PAIR_UP` names other looks (degrees up, split by commas).
    let looks: Vec<f32> = std::env::var("KJK_FP_PAIR_UP")
        .ok()
        .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![89.0, 70.0, 0.0]);
    let cases: Vec<(f32, bool)> = [false, true]
        .into_iter()
        .flat_map(|aimed| looks.iter().map(move |&up| (up, aimed)))
        .collect();
    for (up_deg, aimed) in cases {
        let name = format!(
            "pair firing {up_deg}° up{}",
            if aimed { " aimed" } else { "" }
        );
        if !only.is_empty() && !name.contains(only.as_str()) {
            continue;
        }
        let doing = Doing {
            up_deg,
            aimed,
            running: false,
            firing: true,
            ready: true,
        };
        let seen = case(assets, PAIR, doing, 800, None)?;
        if !seen.iter().any(|frame| frame.shot.is_some()) {
            problems.push(format!("{name}: no shot fired during 800 ms firing run"));
        }
        for frame in seen.iter().step_by(3) {
            lines.push(format!(
                "{name} at {:.0} ms: guns at {} and {}; hands at {} and {}; elbows at {} and {}{}",
                frame.ms,
                shown(frame.guns[0]),
                shown(frame.guns[1]),
                shown(frame.hands[0]),
                shown(frame.hands[1]),
                shown(frame.elbows[0]),
                shown(frame.elbows[1]),
                frame.shot.map_or(String::new(), |hand| format!(
                    "; the {hand} gun fired in the newest step"
                ))
            ));
        }
        if let Some(last) = seen.last() {
            lines.push(format!("{name}, last frame: {}", last.detail));
        }
    }
    pair_outside(assets, &mut lines)?;
    guns_outside(assets, &mut lines)?;
    let ok = problems.is_empty();
    if !ok {
        lines.insert(0, format!("problems: {}", problems.join("; ")));
    }
    check(ok, lines.join("\n    "))
}

/// An ion rifle, for `guns_outside`.
const ION: Gun = Gun {
    name: "ion rifle",
    row: 18,
    model: "w_ionrfl_001",
    ..PISTOL
};

/// The guns held in both hands seen from outside (third person), looking
/// 15° down: carried at the low ready, and raised to aim. Each case tells
/// where the arms stand from the camera, and leaves its screen's triangles
/// in `KJK_FP_DUMP`.
fn guns_outside(assets: &mut Assets, lines: &mut Vec<String>) -> Result<(), String> {
    let only = std::env::var("KJK_FP_ONLY").unwrap_or(String::new());
    for gun in [RIFLE, ION, BOWCASTER, REPEATER, HEAVY] {
        for (what, aimed) in [("low-ready", false), ("aimed", true)] {
            let name = format!("{}_outside_{what}", gun.name.replace(' ', "-"));
            if !name.contains(only.as_str()) {
                continue;
            }
            crate::fp_hands::set_pistol_grip(false);
            crate::fp_hands::set_low_ready_after(None);
            let mut case = Case::new(assets, gun)?;
            case.outside = true;
            let doing = Doing {
                up_deg: -15.0,
                aimed,
                running: false,
                firing: false,
                ready: aimed,
            };
            let mut last_draw = 0.0;
            let steps = (SETTLE_MS + 400) / STEP_MS;
            let mut text = String::new();
            let mut detail = String::new();
            for step in 0..steps {
                case.step(command(doing));
                let newest = case.history.last().map_or(0, |s| s.time_ms) as f64;
                let ms = newest - 4.0;
                case.draw(assets, ms, (ms - last_draw) as f32);
                last_draw = ms;
                if step + 1 == steps {
                    detail = case.seen(assets, ms, Some(&mut text)).detail;
                }
            }
            if let Ok(folder) = std::env::var("KJK_FP_DUMP") {
                let _ = std::fs::create_dir_all(&folder);
                let _ = std::fs::write(
                    std::path::Path::new(&folder).join(format!("{name}.txt")),
                    text,
                );
            }
            lines.push(format!("{name}: {detail}"));
        }
    }
    Ok(())
}
