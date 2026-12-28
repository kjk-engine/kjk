//! The new character bodies fitted to what they stand on and hold, after
//! every clip, blend and aim has posed them. The program hands in the code
//! that does it (`body_fit`, `body_motion`).
//!
//! - **The driven bones** (`HelperBones`): the skin of the new bodies hangs
//!   on bones at the shoulders, elbows, wrists, hips, knees and fingers that
//!   no clip knows. One system places them from the bones that are posed, on
//!   every model of these bodies in the scene: a character in play, a
//!   ragdoll, a figure in a menu or a model in kjk Studio.
//! - **The feet and the hands** (`Settled`): a planted foot stays where it
//!   stands, a hand closes round its weapon, the left hand takes the weapon
//!   that both hold, and no arm goes into the body. `cast::place` runs the
//!   feet before `foot_plant` lays them on slopes and steps, and the hands
//!   last of all.
//! - Only what is drawn changes. The sim's hits, its blades and its timing
//!   never see it. A body that is not one of the new ones stays as its clips
//!   have it.
//!
//! A body and a weapon are fitted to each other once (`Fit`), on another
//! thread. Until that is done the hands are as the clips have them. A body in
//! clothes is measured without them (`character_gen::undressed`).
//!
//! `KJK_SETTLE=off` leaves the feet and the hands as the clips have them, to
//! compare, `KJK_SETTLE=feet` settles the feet alone and `KJK_SETTLE=hands`
//! the hands alone. `KJK_SETTLE_TIMES=1` logs what each part costs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::{MeshIr, ModelIr};
use bevy::prelude::*;
use bevy::tasks::AsyncComputeTaskPool;
use body_fit::{Body, Bones, Fitting, Floor, Grips, Joint, Manner, Weapon, Wound, bodies};
use character_gen::undressed::undressed;

use crate::transforms::Transforms;

#[cfg(feature = "probes")]
pub(crate) mod probes;

/// From how far (metres) from the camera a body's feet and hands stay as the
/// clips have them.
pub const FAR_M: f32 = 20.0;
/// A longer time between two poses (seconds), or a longer way (metres), is a
/// jump, and the body starts anew.
const JUMP_S: f32 = 0.25;
const JUMP_M: f32 = 1.5;
/// How fast a body that lands or leaves the ground takes it or lets it go
/// (seconds).
const LAND_S: f32 = 0.04;

/// The share of the way that something moves in `step` seconds which takes
/// about `takes` seconds for it.
fn eased(step: f32, takes: f32) -> f32 {
    1.0 - (-step / takes).exp()
}

/// A part of the work, for `KJK_SETTLE` and `KJK_SETTLE_TIMES`.
#[derive(Debug, Clone, Copy)]
enum Work {
    Feet,
    Hands,
    Bones,
}

impl Work {
    fn on(self) -> bool {
        static ONLY: OnceLock<Option<String>> = OnceLock::new();
        let only = ONLY.get_or_init(|| std::env::var("KJK_SETTLE").ok());
        match (self, only.as_deref()) {
            (Work::Bones, _) | (_, None) => true,
            (Work::Feet, Some(only)) => only == "feet",
            (Work::Hands, Some(only)) => only == "hands",
        }
    }

    /// Runs `work`. Every 500 runs of a part log their mean and longest time.
    fn timed<R>(self, work: impl FnOnce() -> R) -> R {
        static WANTED: OnceLock<bool> = OnceLock::new();
        static SPENT: Mutex<[(u32, f32, f32); 3]> = Mutex::new([(0, 0.0, 0.0); 3]);
        if !*WANTED.get_or_init(|| std::env::var("KJK_SETTLE_TIMES").is_ok()) {
            return work();
        }
        let began = std::time::Instant::now();
        let done = work();
        let ms = began.elapsed().as_secs_f32() * 1000.0;
        let mut spent = SPENT.lock().unwrap_or_else(PoisonError::into_inner);
        let (count, sum, most) = &mut spent[self as usize];
        (*count, *sum, *most) = (*count + 1, *sum + ms, most.max(ms));
        if *count == 500 || ms > 50.0 {
            let mean = *sum / *count as f32;
            info!(target: "settled", "{self:?}: {mean:.3} ms a body in the mean of {count}, {most:.3} ms at the most");
            spent[self as usize] = (0, 0.0, 0.0);
        }
        done
    }
}

/// The triangles of a weapon's model in its own space (metres).
#[derive(Debug, Default)]
pub struct Shape {
    name: String,
    triangles: Vec<[Vec3; 3]>,
}

impl Shape {
    pub fn of(ir: &ModelIr) -> Arc<Shape> {
        Arc::new(Shape {
            name: ir.name.clone(),
            triangles: body_fit::triangles(ir),
        })
    }
}

/// A weapon as it hangs from a hand's weapon node.
#[derive(Debug, Clone)]
pub struct InHand {
    pub shape: Arc<Shape>,
    /// Its model under the weapon node.
    pub local: Transform,
    /// It is held by a gun's grip.
    pub gun: bool,
}

/// What two weapons that are held alike have in common.
type Alike = (usize, [u32; 10], bool);

impl InHand {
    fn alike(&self) -> Alike {
        let ([a, b, c], [d, e, f, g], [h, i, j]) = (
            self.local.translation.to_array(),
            self.local.rotation.to_array(),
            self.local.scale.to_array(),
        );
        (
            Arc::as_ptr(&self.shape) as usize,
            [a, b, c, d, e, f, g, h, i, j].map(f32::to_bits),
            self.gun,
        )
    }

    fn weapon(&self) -> Weapon {
        let triangles: Vec<[Vec3; 3]> = (self.shape.triangles.iter())
            .map(|t| t.map(|p| self.local.transform_point(p)))
            .collect();
        Weapon {
            triangles,
            gun: self.gun,
        }
    }
}

/// What a character holds, left and right.
pub type InHands = [Option<InHand>; 2];

/// A body's hands closed round what they hold.
struct Fitted {
    /// Kept, so that no other shape gets the place in memory that `Alike`
    /// names.
    _held: InHands,
    /// Each hand round its own weapon, before the left hand has its place on
    /// the right hand's weapon.
    soon: OnceLock<Grips>,
    grips: OnceLock<Grips>,
}

impl Fitted {
    fn grips(&self) -> Option<&Grips> {
        self.grips.get().or_else(|| self.soon.get())
    }
}

/// How a body holds weapons: the ready stance's number, and both weapons.
type Holds = (u8, [Option<Alike>; 2]);

/// One of the new bodies with its ready stances, and its hands on every
/// weapon it has held so far.
pub struct Fit {
    body: OnceLock<Option<Arc<dyn Body>>>,
    grips: Mutex<HashMap<Holds, Arc<Fitted>>>,
}

/// Runs `work` on another thread where there is one.
fn later(work: impl FnOnce() + Send + 'static) {
    match AsyncComputeTaskPool::try_get() {
        Some(pool) => pool.spawn(async move { work() }).detach(),
        None => work(),
    }
}

impl Fit {
    /// `None` for a body that is not one of the new ones. `ready` has KOTOR's
    /// ready stances by their numbers.
    ///
    /// A body in clothes is measured on its whole skin. The game knows the skin
    /// of the bodies that it dressed itself (`crate::remade`). `skin` is the
    /// skin of a body that kjk Studio dressed.
    pub fn new(
        ir: impl std::ops::Deref<Target = ModelIr> + Send + 'static,
        skin: Option<Vec<MeshIr>>,
        ready: HashMap<u8, Arc<AnimationIr>>,
    ) -> Option<Arc<Fit>> {
        let bodies = bodies().filter(|bodies| bodies.knows(&ir))?;
        let dressed = crate::remade::of(&ir.name);
        let fit = Arc::new(Fit {
            body: OnceLock::new(),
            grips: Mutex::default(),
        });
        let made = fit.clone();
        later(move || {
            made.body.get_or_init(|| {
                let whole = match (&dressed, &skin) {
                    (Some(dressed), _) => dressed.undressed(),
                    (None, Some(skin)) => Some(undressed(&ir, skin)),
                    (None, None) => None,
                };
                let ir = whole.as_ref().unwrap_or(&ir);
                bodies.body(ir, &|number| ready.get(&number).cloned())
            });
        });
        Some(fit)
    }

    fn body(&self) -> Option<&Arc<dyn Body>> {
        self.body.get()?.as_ref()
    }

    /// The hands round `held` in the ready stance `wield`. `None` until they
    /// have been fitted.
    fn fitted(self: &Arc<Self>, wield: u8, held: &InHands) -> Option<Arc<Fitted>> {
        self.body()?;
        let holds = (
            wield,
            held.each_ref().map(|h| h.as_ref().map(InHand::alike)),
        );
        let mut grips = self.grips.lock().unwrap_or_else(PoisonError::into_inner);
        let found = grips.get(&holds).cloned();
        let fitted = found.unwrap_or_else(|| {
            let fitted = Arc::new(Fitted {
                _held: held.clone(),
                soon: OnceLock::new(),
                grips: OnceLock::new(),
            });
            grips.insert(holds, fitted.clone());
            let (fit, held, to) = (self.clone(), held.clone(), fitted.clone());
            later(move || {
                if let Some(body) = fit.body() {
                    let began = std::time::Instant::now();
                    let names = held.each_ref().map(|h| h.as_ref().map(|h| h.shape.name.clone()));
                    let weapons = held.map(|h| h.map(|h| h.weapon()));
                    let first = std::cell::Cell::new(0);
                    let soon = |grips| {
                        to.soon.get_or_init(|| grips);
                        first.set(began.elapsed().as_millis());
                    };
                    to.grips.get_or_init(|| body.grips(wield, weapons, &soon));
                    let (first, ms) = (first.get(), began.elapsed().as_millis());
                    info!(target: "settled", "hands closed round {names:?} in stance {wield} in {ms} ms, each round its own weapon after {first} ms");
                }
            });
            fitted
        });
        fitted.grips().is_some().then_some(fitted)
    }
}

/// Where a body is, for its feet and its hands.
#[derive(Debug, Clone, Copy)]
pub struct Moment {
    /// View time (ms).
    pub ms: f64,
    /// Whether it is on the ground, at the height of its root. `None` leaves
    /// its feet as its clips have them.
    pub grounded: Option<bool>,
    /// How the ground runs under it (metres each second), where it walks in
    /// one place.
    pub runs: Vec3,
    /// How much the pose was made for this body's own legs (0 to 1), as
    /// `Holding::own`.
    pub own: f32,
    /// The soles of Jedi Academy's body in such a pose
    /// (`asset_ja::rig::Posed::ja_soles`).
    pub soles: Option<body_fit::Soles>,
}

/// What a body holds and how its pose was made, for its hands.
#[derive(Debug, Clone, Copy)]
pub struct Holding<'a> {
    pub held: &'a InHands,
    /// The number of its ready stance (`Sheet::wield_number`).
    pub wield: u8,
    /// How much of the pose is Jedi Academy's (0 to 1).
    pub own: f32,
    /// It is seen through its own eyes.
    pub eyes: bool,
    /// Its lit blades are where the sim's are, and its feet do not move them.
    pub hits: bool,
    /// How much Jedi Academy's body has both hands on the hilt in such a pose
    /// (`asset_ja::rig::Posed::ja_second`).
    pub second: Option<f32>,
    /// How far Jedi Academy's own fingers bend in such a pose
    /// (`asset_ja::rig::Posed::ja_fingers`).
    pub fingers: Option<asset_ja::rig::Fingers>,
}

/// One body's feet and hands from frame to frame.
#[derive(Default)]
pub struct Settled {
    /// Its feet and hands, and the body (by its place in memory) that they
    /// belong to.
    fitting: Option<(usize, Box<dyn Fitting>)>,
    /// When and where it was last posed.
    last: Option<(f64, Transform)>,
    /// Seconds since then.
    step: f32,
    /// How much it is on the ground.
    grounded: f32,
    /// It is near enough to the camera (`FAR_M`).
    near: bool,
    /// The clips of a staged cutscene put it on its marks.
    pub staged: bool,
    /// The nodes that were changed, as the clips had them.
    before: Vec<(Entity, Transform)>,
}

impl Settled {
    /// How far from the camera it is (metres), and whether it plays in a
    /// staged cutscene. Before it is posed.
    pub fn seen(&mut self, far: f32, staged: bool) {
        self.near = far < FAR_M;
        self.staged = staged;
    }

    /// Whether it was near enough to the camera when it was last posed.
    pub fn near(&self) -> bool {
        self.near
    }

    /// Gives every node back to the clips. A clip does not move every node,
    /// and one that it leaves alone would be changed again and again.
    pub fn undo(&mut self, transforms: &mut impl Transforms) {
        // A node may have been changed twice, first by the feet.
        for (entity, was) in self.before.drain(..).rev() {
            transforms.set(entity, |_| was);
        }
    }

    fn read(rest: &[Joint], nodes: &[Entity], transforms: &impl Transforms) -> Vec<Joint> {
        (rest.iter().enumerate())
            .map(|(n, rest)| {
                (nodes.get(n))
                    .and_then(|&node| transforms.read(node))
                    .map_or(*rest, |t| Joint {
                        at: t.translation,
                        turn: t.rotation,
                    })
            })
            .collect()
    }

    fn write(
        &mut self,
        nodes: &[Entity],
        (was, now): (&[Joint], &[Joint]),
        transforms: &mut impl Transforms,
    ) {
        for ((&node, was), now) in nodes.iter().zip(was).zip(now) {
            if was == now {
                continue;
            }
            if let Some(&before) = transforms.read(node) {
                self.before.push((node, before));
                transforms.set(node, |t| Transform {
                    translation: now.at,
                    rotation: now.turn,
                    ..*t
                });
            }
        }
    }

    /// Starts a frame: how long it is since the last one, and how the ground
    /// has moved under the model since then.
    fn begin(&mut self, root: Transform, ms: f64) -> Joint {
        let last = self.last.replace((ms, root));
        let place = |t: &Transform| Joint {
            at: t.translation,
            turn: t.rotation,
        };
        let moved = last.map(|(was, then)| {
            let mut moved = place(&root).inverse().then(place(&then));
            moved.at.z = 0.0;
            (((ms - was) / 1000.0) as f32, moved)
        });
        match moved {
            Some((step, moved)) if (0.0..JUMP_S).contains(&step) && moved.at.length() < JUMP_M => {
                self.step = step;
                moved
            }
            _ => {
                self.fitting = None;
                self.step = 0.0;
                self.grounded = 0.0;
                Joint::IDENTITY
            }
        }
    }

    fn fitting(&mut self, body: &Arc<dyn Body>) -> &mut dyn Fitting {
        let place = Arc::as_ptr(body).cast::<()>() as usize;
        if self.fitting.as_ref().is_none_or(|(of, _)| *of != place) {
            self.fitting = Some((place, body.clone().starts()));
        }
        let (_, fitting) = self.fitting.as_mut().expect("made above");
        fitting.as_mut()
    }

    /// Plants the feet of the body whose model's root is `root` and whose
    /// nodes are `nodes`. Once each frame, before `hands`.
    pub fn stand(
        &mut self,
        fit: &Fit,
        (root, nodes): (Entity, &[Entity]),
        at: Moment,
        transforms: &mut impl Transforms,
    ) {
        let (Some(body), Some(&root)) = (fit.body().filter(|_| self.near), transforms.read(root))
        else {
            self.last = None;
            return;
        };
        let first = self.last.is_none();
        let mut moved = self.begin(root, at.ms);
        moved.at += at.runs * self.step;
        let Some(on_ground) = at.grounded.filter(|_| Work::Feet.on()) else {
            let was = Settled::read(body.rest(), nodes, transforms);
            let mut now = was.clone();
            if self.staged && Work::Feet.on() {
                let fitting = self.fitting(body);
                Work::Feet.timed(|| fitting.marks(&mut now));
                self.write(nodes, (&was, &now), transforms);
            } else {
                self.fitting(body).lift(&mut now);
            }
            return;
        };
        let wanted = if on_ground { 1.0 } else { 0.0 };
        self.grounded = if first || self.step <= 0.0 && self.grounded == 0.0 {
            wanted
        } else {
            self.grounded + (wanted - self.grounded) * eased(self.step, LAND_S)
        };
        let was = Settled::read(body.rest(), nodes, transforms);
        let mut now = was.clone();
        let floor = Floor {
            step: self.step,
            moved,
            share: self.grounded,
            own: at.own,
            soles: at.soles,
        };
        let fitting = self.fitting(body);
        Work::Feet.timed(|| fitting.stand(&mut now, floor));
        self.write(nodes, (&was, &now), transforms);
    }

    /// Closes the hands round what they hold and takes the arms out of the
    /// body. Last of all, after `stand` in the same frame.
    pub fn hands(
        &mut self,
        fit: &Arc<Fit>,
        nodes: &[Entity],
        holding: Holding,
        transforms: &mut impl Transforms,
    ) {
        let Some(body) = fit
            .body()
            .filter(|_| self.last.is_some() && Work::Hands.on())
        else {
            return;
        };
        let armed = holding.held.iter().any(Option::is_some);
        let fitted = armed
            .then(|| fit.fitted(holding.wield, holding.held))
            .flatten();
        let grips = fitted.as_ref().and_then(|f| f.grips());
        let was = Settled::read(body.rest(), nodes, transforms);
        let mut now = was.clone();
        let step = self.step;
        let how = Manner {
            own: holding.own,
            eyes: holding.eyes,
            hits: holding.hits,
            second: holding.second,
            fingers: holding.fingers,
        };
        let fitting = self.fitting(body);
        Work::Hands.timed(|| fitting.hands(&mut now, step, grips, how));
        self.write(nodes, (&was, &now), transforms);
    }

    /// Whether the left hand holds the right hand's weapon.
    pub fn second(&self) -> bool {
        self.fitting.as_ref().is_some_and(|(_, f)| f.second())
    }

    /// How much each foot is planted (0 to 1), left and right.
    pub fn planted(&self) -> [f32; 2] {
        self.fitting.as_ref().map_or([0.0; 2], |(_, f)| f.planted())
    }
}

/// The side of a weapon node.
pub fn side(node: &str) -> Option<usize> {
    body_fit::side(node)
}

/// The bones of one of the new bodies that no clip moves, on the
/// root of its model.
#[derive(Component)]
pub struct HelperBones {
    bones: Arc<dyn Bones>,
    nodes: Vec<Entity>,
    wound: Wound,
}

impl HelperBones {
    /// `None` for a model without driven bones. `nodes` are its nodes in the
    /// scene, in the model's order.
    pub fn bind(ir: &ModelIr, nodes: &[Entity]) -> Option<HelperBones> {
        let bodies = bodies().filter(|bodies| bodies.knows(ir))?;
        Some(HelperBones {
            bones: bodies.bones(ir)?,
            nodes: nodes.to_vec(),
            wound: Wound::default(),
        })
    }

    fn place(&mut self, transforms: &mut impl Transforms) {
        let was = Settled::read(self.bones.rest(), &self.nodes, transforms);
        let mut posed = was.clone();
        Work::Bones.timed(|| self.bones.drive(&mut posed, &mut self.wound));
        for ((&node, was), now) in self.nodes.iter().zip(&was).zip(&posed) {
            if was != now {
                transforms.set(node, |t| Transform {
                    translation: now.at,
                    rotation: now.turn,
                    ..*t
                });
            }
        }
    }
}

/// Places the driven bones of every new body in the scene, after everything
/// that poses its other bones.
fn drive_bones(mut bodies: Query<&mut HelperBones>, mut transforms: Query<&mut Transform>) {
    for mut body in &mut bodies {
        body.place(&mut transforms);
    }
}

/// One of the new bodies that plays a single clip over and over, as in kjk
/// Studio. `settle_loops` fits it as `cast` fits a body in play.
#[derive(Component)]
pub struct Looping {
    fit: Arc<Fit>,
    nodes: Vec<Entity>,
    clip: Arc<AnimationIr>,
    held: InHands,
    wield: u8,
    /// How much of the clip is Jedi Academy's (0 to 1).
    own: f32,
    /// What its body does at every key.
    keys: OwnKeys,
    /// The clip's poses, until the ground's speed is known.
    poses: Vec<Vec<Joint>>,
    /// How the ground runs under it (metres each second).
    runs: Option<Vec3>,
    settled: Settled,
}

/// What Jedi Academy's body does at every key of one of its clips.
pub type OwnKeys = Option<Arc<Vec<asset_ja::rig::OwnKey>>>;

/// The time between two poses of `Looping::poses` (seconds).
const POSES_S: f32 = 1.0 / 60.0;
/// A clip under which the ground runs slower than this stands (metres each
/// second).
const STANDS: f32 = 0.6;

impl Looping {
    /// The model `ir` with its node entities, playing `clip`. `held` is what
    /// it holds in the ready stance `wield`.
    pub fn new(
        (fit, ir, nodes): (Arc<Fit>, &ModelIr, &[Entity]),
        clip: Arc<AnimationIr>,
        (held, wield, own, keys): (InHands, u8, f32, OwnKeys),
    ) -> Looping {
        let bound = clip.bind(ir);
        let count = (clip.length / POSES_S).ceil().max(1.0) as usize;
        let poses = (0..=count)
            .map(|i| body_fit::locals(ir, &clip, &bound, i as f32 * clip.length / count as f32))
            .collect();
        Looping {
            fit,
            nodes: nodes.to_vec(),
            clip,
            held,
            wield,
            own,
            keys,
            poses,
            runs: None,
            settled: Settled::default(),
        }
    }

    /// Whether it still shows `clip` with `held` in its hands.
    pub fn shows(&self, clip: &Arc<AnimationIr>, held: &InHands, nodes: &[Entity]) -> bool {
        let alike = |h: &InHands| h.each_ref().map(|h| h.as_ref().map(InHand::alike));
        Arc::ptr_eq(&self.clip, clip) && alike(&self.held) == alike(held) && self.nodes == nodes
    }

    /// Gives its nodes back to the clip.
    pub fn undo(&mut self, transforms: &mut impl Transforms) {
        self.settled.undo(transforms);
    }
}

/// Before the clips pose the models again.
pub fn undo_loops(mut bodies: Query<&mut Looping>, mut transforms: Query<&mut Transform>) {
    for mut body in &mut bodies {
        body.undo(&mut transforms);
    }
}

/// After the clips have posed the models.
pub fn settle_loops(
    time: Res<Time>,
    held: Res<console::AnimationTime>,
    mut bodies: Query<(Entity, &mut Looping)>,
    mut transforms: Query<&mut Transform>,
) {
    let seconds = f64::from(crate::scene::animation_seconds(&time, &held));
    for (root, mut body) in &mut bodies {
        let body = &mut *body;
        let Some(fitted) = body.fit.body() else {
            continue;
        };
        let runs = *body.runs.get_or_insert_with(|| {
            let poses = std::mem::take(&mut body.poses);
            let step = body.clip.length / (poses.len().max(2) - 1) as f32;
            let runs = fitted.runs_under(&poses, step);
            if runs.length() < STANDS {
                Vec3::ZERO
            } else {
                runs
            }
        });
        // A clip that stands starts anew at its end, because its last pose
        // may be another one than its first.
        let at = if runs == Vec3::ZERO {
            seconds % f64::from(body.clip.length.max(1e-3))
        } else {
            seconds
        };
        body.settled.seen(0.0, false);
        let key = body.keys.as_ref().and_then(|keys| {
            let now = (seconds % f64::from(body.clip.length.max(1e-3))) as f32;
            let next = keys.partition_point(|key| key.time < now);
            keys.get(next.min(keys.len().checked_sub(1)?)).copied()
        });
        let stands = Moment {
            ms: at * 1000.0,
            grounded: Some(true),
            runs,
            own: body.own,
            soles: key.map(|key| key.soles),
        };
        let holding = Holding {
            held: &body.held,
            wield: body.wield,
            own: body.own,
            eyes: false,
            hits: false,
            second: key.and_then(|key| key.second),
            fingers: key.and_then(|key| key.fingers),
        };
        (body.settled).stand(&body.fit, (root, &body.nodes), stands, &mut transforms);
        (body.settled).hands(&body.fit, &body.nodes, holding, &mut transforms);
    }
}

/// The driven bones have their places for this frame.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BonesDriven;

pub struct SettledPlugin;

impl Plugin for SettledPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            drive_bones
                .in_set(BonesDriven)
                .after(crate::play_view::Drawn)
                .after(crate::scene::OwnFxDrawn)
                .after(crate::loose_parts::PosesBones)
                .before(TransformSystems::Propagate),
        );
    }
}
