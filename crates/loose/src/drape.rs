//! Loose cloth of remade garments: skirts, coat tails, capes and wide
//! sleeves.
//!
//! The solver for KOTOR's own robes (`cloth`) moves the drawn mesh itself and
//! finds the cloth through the robe's bones. A remade garment has thousands
//! of points, so its file brings a guide, a simple sheet of at most 250
//! points. This solver moves the guide, and the fine meshes follow it.
//!
//! - `Dress` is the input: the guides, the fine meshes, the skin of the body
//!   and the garments on it, at rest.
//! - `Cut` is everything that stays the same when a slider moves. It is made
//!   once when the clothes change.
//! - `Pattern` is the cloth on one setting of the sliders. It is quick to
//!   make.
//! - `Drape` is the cloth on one body in motion.
//!
//! The body is not a set of capsules here. About two thousand points of the
//! real skin stand for it, carried by the same bones with the same weights
//! as the drawn skin, and a smooth surface goes through them (`skin::Patch`).
//! A garment below the cloth raises this surface. So the cloth lies on a very
//! heavy body in the same way as on a very slim one, and it follows a bent
//! knee as the drawn mesh does.
//!
//! The solver goes in steps of 1/120 s of game time, whatever the frame rate
//! is. The pose of a step lies between the poses of two frames. The points
//! are drawn at the time of the frame. For the part of a step that is left,
//! they go on in the way that they moved in the last step. So 30, 60 and 144
//! frames per second show the same movement, and cloth at rest does not shake
//! when frames take different times.
//!
//! In each step, about one thousand points of the fine meshes are tested
//! against the body, the floor, weapons and the cloth below. They lie closer
//! to each other than an arm is thick, so no limb slips between two guide
//! points. At the end of a frame, each drawn point that still lies below the
//! surface of the body is moved out.

mod bent;
mod clock;
mod cut;
mod fine;
mod foot;
mod gown;
mod hinge;
mod lead;
mod limb;
mod nearby;
mod pattern;
mod press;
mod relax;
mod skin;
mod solve;
mod tuck;
mod web;

use std::sync::Arc;

use glam::{Affine3A, Mat3A, Quat, Vec3, Vec3A};

pub use clock::Spent;
pub use cut::{Cut, Dress, Fine, Guide, Hangs, Joint, LIMBS, Prop, Skinned};
pub use pattern::{Pattern, Rules};

use crate::Frame;
use crate::air::{Air, Gusts, Puff};
use cut::NONE;
use nearby::Nearby;
use skin::{Field, Found};

/// The length of a step in seconds of game time.
pub const TICK: f32 = 1.0 / 120.0;

/// The most steps in one frame. After a longer frame, the cloth starts from
/// rest in the new pose.
const MOST_TICKS: u32 = 30;

/// How many steps bring the cloth to rest in a new pose. In the first ones,
/// the body moves from the pose of the garment's file to the new pose.
const SETTLE: u32 = 100;
const SETTLE_MOVES: u32 = 50;

/// A joint that jumps farther than this in one frame, against the way that it
/// was going, belongs to a new pose, as after a cut (metres).
const JUMP: f32 = 0.45;
/// The same for long frames: the largest acceleration of a joint (metres per
/// second squared).
const JOLT: f32 = 320.0;
/// The same for an arm, which takes its sleeve along. A hand with a lightsaber
/// swings by 0.6 m from one frame to the next in KOTOR's own clips.
const ARM_JUMP: f32 = 1.2;
const ARM_JOLT: f32 = 1500.0;

/// How the cloth behaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wool {
    /// Gravity in metres per second squared.
    pub gravity: f32,
    /// How much an edge may grow, as a share of its length.
    pub stretch: f32,
    /// How much of a too short edge each pass of the solver repairs. Cloth
    /// gives way when it is pushed together, and makes small folds.
    pub squeeze: f32,
    /// How much of a fold each pass takes back.
    pub fold: f32,
    /// The share of the speed against the body that is lost in each second.
    pub damping: f32,
    /// How much of the difference in speed between neighbours is lost in each
    /// step.
    pub inner: f32,
    /// The drag of the air on the face of the cloth, per metre.
    pub drag: f32,
    /// How well the cloth holds on to the body below it.
    pub grip: f32,
    /// The passes over all edges and contacts in one step.
    pub passes: u32,
    /// How much of the speed that a push of the body gives is lost. Wool
    /// follows a leg, but it does not fly off like a ball.
    pub cool: f32,
    /// Cloth that starts a step inside something comes out at this speed, in
    /// metres per second. A faster push would throw it.
    pub out: f32,
    /// Whether the cloth meets the body, and whether it meets other cloth.
    /// Only a test turns these off.
    pub on_body: bool,
    pub on_cloth: bool,
}

impl Wool {
    /// Changes values by their names, as in `drag=0.6,passes=8`, to try them
    /// out. A name that does not exist is an error.
    pub fn with(mut self, text: &str) -> Result<Wool, String> {
        for part in text.split(',').filter(|part| !part.is_empty()) {
            let (name, value) = part
                .split_once('=')
                .ok_or_else(|| format!("{part}: no value"))?;
            let value: f32 = value.parse().map_err(|why| format!("{part}: {why}"))?;
            match name {
                "gravity" => self.gravity = value,
                "stretch" => self.stretch = value,
                "squeeze" => self.squeeze = value,
                "fold" => self.fold = value,
                "damping" => self.damping = value,
                "inner" => self.inner = value,
                "drag" => self.drag = value,
                "grip" => self.grip = value,
                "passes" => self.passes = value as u32,
                "cool" => self.cool = value,
                "out" => self.out = value,
                "body" => self.on_body = value != 0.0,
                "cloth" => self.on_cloth = value != 0.0,
                _ => return Err(format!("the cloth has no value {name}")),
            }
        }
        Ok(self)
    }
}

impl Default for Wool {
    fn default() -> Self {
        Wool {
            gravity: 9.81,
            stretch: 0.02,
            squeeze: 0.22,
            fold: 0.06,
            damping: 1.1,
            inner: 0.10,
            drag: 0.5,
            grip: 0.35,
            passes: 7,
            cool: 0.6,
            out: 2.4,
            on_body: true,
            on_cloth: true,
        }
    }
}

/// What a step did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrapeStep {
    /// The steps of 1/120 s that were taken.
    pub substeps: u32,
    /// Whether the cloth started from rest in the present pose.
    pub reset: bool,
}

/// The body moved this much farther through the world in one frame than it was
/// going, so the game put it at a new place (metres, and radians for a turn).
const MOVED: f32 = 0.5;
const TURNED: f32 = 1.0;

/// The share of its speed that the cloth keeps in each step while it goes along with
/// the body (`Drape::go_along`).
const KEEPS_ALONG: f32 = 0.92;

/// The skeleton at one moment: the place of the model, each node of
/// `Pattern::nodes` in its parent's space, and for each weapon the frame of its node in
/// the space of `Hung::above`.
#[derive(Debug, Clone, Default)]
struct Pose {
    model: Option<Frame>,
    locals: Vec<Frame>,
    hung: Vec<Frame>,
}

impl Pose {
    /// Takes the pose of the whole skeleton.
    fn read(&mut self, pattern: &Pattern, props: &[Hung], model: Frame, locals: &[Frame]) {
        let get = |node: u32| {
            locals
                .get(node as usize)
                .copied()
                .unwrap_or(Frame::IDENTITY)
        };
        self.model = Some(model);
        self.locals.clear();
        (self.locals).extend(pattern.nodes.iter().map(|&(_, node)| get(node)));
        self.hung.clear();
        self.hung.extend(
            props.iter().map(|hung| {
                (hung.chain.iter()).fold(Frame::IDENTITY, |at, &node| at.then(get(node)))
            }),
        );
    }
}

/// How the cloth feels the movement of the anchor through the world.
#[derive(Debug, Clone, Copy, Default)]
struct Felt {
    speed: Vec3A,
    turn: Vec3A,
    /// No step was taken since the cloth was put to rest.
    fresh: bool,
}

/// A weapon or another stiff object near the cloth.
#[derive(Debug, Clone)]
struct Hung {
    prop: Prop,
    /// It hangs from the belt outside of the skirts, and they do not feel it.
    on_belt: bool,
    /// The place in `Pattern::nodes` of the closest node above it that the
    /// cloth knows, and the nodes from there down to it.
    above: u16,
    chain: Vec<u32>,
    /// Its ends in the space of its node in the last frame. A hilt on a belt swings
    /// against the pelvis.
    before: [Vec3; 2],
}

/// The cloth of one body in motion.
#[derive(Debug, Clone)]
pub struct Drape {
    pattern: Arc<Pattern>,
    wool: Wool,
    air: Air,
    props: Vec<Hung>,
    /// The poses of the last frame and of this one.
    was: Pose,
    now: Pose,
    /// Poses between the two, the oldest first, each with its time before the present
    /// frame in seconds. Only the first `given` of them count.
    between: Vec<(f32, Pose)>,
    given: usize,
    /// The place of each node against the anchor in the last frame, and its
    /// speed.
    joints: Vec<(Vec3, Vec3)>,
    /// The time since the last step.
    left: f32,
    /// The cloth starts from rest in the next step.
    fresh: bool,
    risen: f32,
    /// The cloth goes along with the body in the next step.
    goes_along: bool,
    // The body at the time of the last step.
    world: Vec<Frame>,
    bones: Vec<Affine3A>,
    wide: Vec<skin::Wide>,
    anchor: Frame,
    skin: Field,
    /// How far each point of the skin moved in the last step.
    slid: Vec<Vec3A>,
    /// In which step each group of the skin was worked out last.
    awake: Vec<u32>,
    nearby: Nearby,
    clock: u32,
    capsules: Vec<solve::Capsule>,
    /// The line through the middle of each arm and leg.
    axes: [Vec<Vec3A>; LIMBS - 1],
    /// The pieces of these lines and how they moved in this step.
    lines: [Vec<limb::Piece>; LIMBS - 1],
    /// What each sample knows about the skin between the legs.
    near_web: Vec<web::Near>,
    /// The inner sides of the two elbows.
    creases: [limb::Crease; 2],
    // The guide points.
    place: Vec<Vec3A>,
    speed: Vec<Vec3A>,
    start: Vec<Vec3A>,
    /// Where the body alone would carry each point, now and in the last step,
    /// and the speed of the body there.
    target: Vec<Vec3A>,
    before: Vec<Vec3A>,
    own: Vec<Vec3A>,
    /// How the body turns each guide point.
    borne: Vec<Quat>,
    normal: Vec<Vec3A>,
    turn: Vec<Quat>,
    /// The turns as matrices, and what they do to the place at rest.
    spin: Vec<(Mat3A, Vec3A)>,
    /// How far the bones carry each seam point from the place that the guides give
    /// it.
    seams: Vec<Vec3A>,
    /// The length of each edge in this step, in the order of `Cut::fours`.
    short: Vec<wide::f32x4>,
    felt: Felt,
    // The samples.
    /// For each guide point and limb, the group of the skin next to it.
    beside: Vec<[u16; LIMBS]>,
    /// How far each limb is from the cloth around each guide point.
    room: Vec<[nearby::Room; LIMBS]>,
    /// For each sample and limb, the point of the skin next to it.
    seeds: Vec<[u16; LIMBS]>,
    /// The way out of each limb in the last step.
    ways: Vec<[Vec3; LIMBS]>,
    /// How far each sample may lie inside each limb, because another limb presses the
    /// cloth into it.
    ceded: Vec<[f32; LIMBS]>,
    /// The way by which surfaces gave way at each sample in this step, because another part of
    /// the body presses the cloth into them.
    gave: Vec<Vec3A>,
    /// The middle of each group of the skin.
    middles: Vec<Vec3A>,
    /// The middles and the turns of the groups in the step before.
    lay: (Vec<Vec3A>, Vec<Mat3A>),
    /// Whether `Field::bent` holds what they did until this step.
    bent: bool,
    /// How far the cloth around each guide point is below the roof at least, in metres.
    below_roof: Vec<f32>,
    best: Vec<[solve::Beside; LIMBS]>,
    /// The guide points in groups of four, as their x, y and z.
    rows: Vec<[wide::f32x4; 4]>,
    /// For each sample and each guide below it, the sample next to it.
    below: Vec<u16>,
    /// The way of each guide point in the last step.
    gone: Vec<Vec3A>,
    /// How the whole body moved in the last step, and how far each guide point went
    /// besides that.
    ride: solve::Ride,
    strayed: Vec<Vec3A>,
    /// How each triangle of the present guide moves before the passes, and the limbs that
    /// it may meet.
    moves: Vec<limb::Moves>,
    /// The way of each guide point in the present step besides the way of the whole body.
    goes: Vec<Vec3A>,
    /// How the limbs moved in the last step, and how they move in this one.
    swings: [limb::Swing; 2],
    /// For each sample and each weapon, the way out in the last step.
    aside: Vec<Vec3>,
    cloth: Field,
    sample_slid: Vec<Vec3A>,
    /// Where each sample is before the passes of a step.
    sample_free: Vec<Vec3A>,
    /// How far from a limb each sample may be and still be tested against it, in metres.
    slack: Vec<f32>,
    /// The part of each sample's place that its guide points do not move in
    /// a step.
    offsets: Vec<Vec3A>,
    /// The surface of each limb that each sample found, and the surface of each guide
    /// below it.
    found: Vec<[Found; LIMBS]>,
    /// The same for the skin of the other half of a bent arm.
    found_beyond: Vec<Found>,
    /// Whether a flip or a fall has turned each skirt over the waist.
    turned: Vec<bool>,
    /// For each sample and each weapon, 1 when the cloth there lies over the weapon, -1 when it
    /// lies between the weapon and the body, and 0 when the weapon is not near. And for each guide
    /// and each weapon, whether any of its cloth lies over the weapon.
    over: Vec<i8>,
    under: Vec<bool>,
    /// The corners of the feet next to each guide.
    feet: Vec<foot::Feet>,
    /// The cloth as the feet meet it in this step.
    ahead: Field,
    /// How far each guide point of a skirt can go toward the body in this step, in metres.
    /// It is not a number until something asks for it.
    behind: Vec<f32>,
    found_below: Vec<Found>,
    /// For each guide, what the samples below it found of it above them.
    found_above: Vec<Found>,
    /// Whether each of these samples was below the other cloth.
    beneath: Vec<bool>,
    contacts: Vec<solve::Contact>,
    /// Where cloth lay on other cloth in the last step.
    layers: Vec<fine::Layer>,
    presses: Vec<relax::Press>,
    /// Those of them that are close to their sample.
    close_presses: Vec<relax::Press>,
    /// The guide points while the passes move them, with two more points at the end.
    work: Vec<Vec3A>,
    cores: Vec<limb::Core>,
    /// What each garment had in it after its last search.
    kept_cores: Vec<Vec<limb::Core>>,
    /// The arms that the last search found beside each skirt.
    kept_arms: Vec<Vec<solve::Arm>>,
    /// The least distance between each triangle of the guides and each limb beyond the
    /// one that matters, where it is known.
    core_clear: Vec<[f32; LIMBS - 1]>,
    /// For each triangle of the guides and each piece of the lines through the limbs, the
    /// side of the cloth that the piece lies on.
    sides: Vec<limb::Sides>,
    /// For each guide and each limb, whether the line was on the wrong side of the cloth
    /// somewhere in the last step.
    astray: Vec<[bool; LIMBS - 1]>,
    /// Whether the lines through the arms counted for each guide in the last step.
    lined: Vec<[bool; LIMBS - 1]>,
    /// How far the contacts pushed each guide point in this step.
    pushed: Vec<Vec3A>,
    /// How far each guide point came out of the body in this step without any speed.
    eased: Vec<Vec3A>,
    /// How each guide goes back to its pose, when it is a skirt that was folded up.
    back: Vec<solve::Back>,
    /// For how long each guide point has been folded up, in seconds.
    folded: Vec<f32>,
    /// How much faster than usual the cloth comes out of the body.
    haste: f32,
    /// 1 while the body moves. It goes to 0 while the body stands still, and the cloth
    /// comes to rest with it.
    stirred: f32,
    /// Whether the body or the air moved in the last step.
    stirs: bool,
    /// How long the body has stood still, in seconds.
    caught: f32,
    /// How long nothing has moved, in seconds.
    calm: f32,
    /// The largest speed of the cloth against the body in the last step.
    fastest: f32,
    /// How much the drawn points show the cloth. At 0 they show where the bones
    /// alone would carry it.
    weight: f32,
    // The drawn points.
    shown: fine::Shown,
    watch: clock::Clock,
}

impl Drape {
    pub fn new(pattern: Arc<Pattern>, wool: Wool) -> Drape {
        let count = pattern.points();
        let samples = pattern.cut.samples.len();
        let mut below = Vec::new();
        for sample in &pattern.cut.samples {
            let guides = &pattern.cut.over[usize::from(sample.guide)];
            below.extend(guides.iter().map(|_| NONE));
        }
        let shown = fine::Shown::new(&pattern);
        let above = (0..pattern.cut.hangs.len())
            .map(|g| pattern.cut.under(g))
            .sum();
        Drape {
            wool,
            air: Air::default(),
            props: Vec::new(),
            was: Pose::default(),
            now: Pose::default(),
            between: Vec::new(),
            given: 0,
            joints: Vec::new(),
            left: 0.0,
            fresh: true,
            risen: 0.0,
            goes_along: false,
            world: Vec::new(),
            bones: Vec::new(),
            wide: Vec::new(),
            anchor: Frame::IDENTITY,
            skin: pattern.skin.clone(),
            slid: vec![Vec3A::ZERO; pattern.skin.place.len()],
            awake: vec![0; pattern.cut.skin.groups.len()],
            nearby: Nearby::new(&pattern.cut.skin, &pattern.skin.place),
            clock: 1,
            capsules: Vec::new(),
            axes: Default::default(),
            lines: Default::default(),
            near_web: vec![web::Near::NOTHING; samples],
            creases: Default::default(),
            place: pattern.guide.clone(),
            speed: vec![Vec3A::ZERO; count],
            start: pattern.guide.clone(),
            target: pattern.guide.clone(),
            before: pattern.guide.clone(),
            own: vec![Vec3A::ZERO; count],
            borne: vec![Quat::IDENTITY; count],
            normal: pattern.guide_normal.clone(),
            turn: vec![Quat::IDENTITY; count],
            spin: vec![(Mat3A::IDENTITY, Vec3A::ZERO); count],
            seams: Vec::new(),
            short: Vec::new(),
            felt: Felt::default(),
            beside: vec![[NONE; LIMBS]; count],
            room: vec![[nearby::Room::default(); LIMBS]; count],
            seeds: vec![[NONE; LIMBS]; samples],
            ways: vec![[Vec3::ZERO; LIMBS]; samples],
            ceded: vec![[0.0; LIMBS]; samples],
            gave: vec![Vec3A::ZERO; samples],
            middles: vec![Vec3A::ZERO; pattern.cut.skin.groups.len()],
            lay: Default::default(),
            bent: false,
            below_roof: Vec::new(),
            best: Vec::new(),
            rows: Vec::new(),
            found: vec![[Found::NOTHING; LIMBS]; samples],
            found_beyond: vec![Found::NOTHING; samples],
            turned: vec![false; pattern.cut.hangs.len()],
            over: Vec::new(),
            under: Vec::new(),
            feet: vec![foot::Feet::default(); pattern.cut.hangs.len()],
            ahead: Field::default(),
            behind: Vec::new(),
            found_below: vec![Found::NOTHING; below.len()],
            found_above: vec![Found::NOTHING; above],
            beneath: vec![false; above],
            gone: vec![Vec3A::ZERO; count],
            ride: solve::Ride::default(),
            strayed: vec![Vec3A::ZERO; count],
            moves: Vec::new(),
            goes: Vec::new(),
            swings: Default::default(),
            below,
            aside: Vec::new(),
            cloth: Field {
                place: vec![Vec3A::ZERO; samples],
                normal: vec![Vec3A::Z; samples],
                group: Vec::new(),
                back: vec![Mat3A::IDENTITY],
                bent: vec![[0.0; 2]],
            },
            sample_slid: vec![Vec3A::ZERO; samples],
            sample_free: vec![Vec3A::ZERO; samples],
            slack: vec![solve::SLACK; samples],
            offsets: vec![Vec3A::ZERO; samples],
            contacts: Vec::new(),
            layers: Vec::new(),
            presses: Vec::new(),
            close_presses: Vec::new(),
            work: Vec::new(),
            cores: Vec::new(),
            kept_cores: vec![Vec::new(); pattern.cut.hangs.len()],
            kept_arms: vec![Vec::new(); pattern.cut.hangs.len()],
            core_clear: vec![[0.0; LIMBS - 1]; pattern.cut.triangles.len()],
            sides: vec![limb::BELOW; pattern.cut.triangles.len()],
            astray: vec![[false; LIMBS - 1]; pattern.cut.hangs.len()],
            lined: vec![[false; LIMBS - 1]; pattern.cut.hangs.len()],
            pushed: vec![Vec3A::ZERO; count],
            eased: vec![Vec3A::ZERO; count],
            back: vec![solve::Back::default(); pattern.cut.hangs.len()],
            folded: vec![0.0; count],
            haste: 1.0,
            stirred: 1.0,
            stirs: true,
            caught: 0.0,
            calm: 0.0,
            fastest: 0.0,
            weight: 1.0,
            shown,
            watch: clock::Clock::default(),
            pattern,
        }
    }

    pub fn pattern(&self) -> &Arc<Pattern> {
        &self.pattern
    }

    /// Gives the cloth a new pattern of the same cut, as after a move of a
    /// slider. The cloth goes on from where it is, so it does not jump.
    pub fn reshape(&mut self, pattern: Arc<Pattern>) {
        if Arc::ptr_eq(&pattern, &self.pattern) {
            return;
        }
        if Arc::ptr_eq(&pattern.cut, &self.pattern.cut)
            && pattern.nodes == self.pattern.nodes
            && !self.fresh
        {
            // Each point keeps its way from the place where the body alone
            // would carry it.
            self.skin.normal.clone_from(&pattern.skin.normal);
            self.core_clear.fill([0.0; LIMBS - 1]);
            self.forget();
            self.pattern = pattern;
            let was = self.target.clone();
            self.pattern
                .aim(&self.bones, &mut self.target, &mut self.borne);
            for (k, was) in was.into_iter().enumerate() {
                self.place[k] += self.target[k] - was;
            }
            self.calm = 0.0;
        } else {
            let mut new = Drape::new(pattern, self.wool);
            new.air = self.air.clone();
            let [props, belt] = [false, true].map(|on_belt| -> Vec<Prop> {
                (self.props.iter().filter(|hung| hung.on_belt == on_belt))
                    .map(|hung| hung.prop)
                    .collect()
            });
            new.set_weapons(&props, &belt);
            *self = new;
        }
    }

    /// Puts the cloth to rest in the pose of the next step.
    pub fn reset(&mut self) {
        self.fresh = true;
    }

    /// The body stepped this far up or down on stairs since the last step
    /// (metres). The cloth goes along, because feet that jump to the next
    /// stair are no real movement.
    pub fn rise(&mut self, risen: f32) {
        self.risen += risen;
    }

    /// Lets the cloth go along with the body in the next step. Every point moves
    /// and turns with the bones that it is sewn to, and gets no speed from that. A
    /// body that has just appeared may turn and twist at once to where it has to
    /// look, and that must not throw its cloth.
    pub fn go_along(&mut self) {
        self.goes_along = true;
    }

    pub fn set_wind(&mut self, wind: Vec3) {
        self.air.set_wind(wind);
    }

    pub fn set_puffs(&mut self, puffs: &[Puff]) {
        self.air.set_puffs(puffs);
    }

    pub fn set_gusts(&mut self, gusts: Gusts) {
        self.air.set_gusts(gusts);
    }

    /// How much the drawn points show the cloth from the next step on. At 1 they show the
    /// cloth, and at 0 they show where the bones alone would carry it. A body that starts to
    /// simulate its cloth goes from one to the other in a short time.
    pub fn set_weight(&mut self, weight: f32) {
        if weight != self.weight {
            self.weight = weight;
            self.calm = 0.0;
        }
    }

    /// The stiff objects that hang on the body or lie in its hands.
    ///
    /// The ends of a weapon may move against its node from one step to the next.
    pub fn set_props(&mut self, props: &[Prop]) {
        self.set_weapons(props, &[]);
    }

    /// The same with the hilts on the belt in `belt`. They lie on the skirts, so the skirts do
    /// not feel them. Sleeves and capes do.
    pub fn set_weapons(&mut self, props: &[Prop], belt: &[Prop]) {
        let all = || {
            let on_belt = belt.iter().map(|prop| (prop, true));
            props.iter().map(|prop| (prop, false)).chain(on_belt)
        };
        let kind = |(prop, on_belt): (&Prop, bool)| (prop.node, prop.radius, on_belt);
        let known = self.props.iter().map(|hung| (&hung.prop, hung.on_belt));
        if known.map(kind).eq(all().map(kind)) {
            for (hung, (prop, _)) in self.props.iter_mut().zip(all()) {
                hung.prop = *prop;
            }
            return;
        }
        let pattern = &self.pattern;
        self.props = all()
            .filter_map(|(prop, on_belt)| {
                let mut chain = Vec::new();
                let mut at = prop.node;
                loop {
                    let known = |&(_, node): &(u16, u32)| node as usize == at;
                    if let Some(above) = pattern.nodes.iter().position(known) {
                        chain.reverse();
                        let above = above as u16;
                        return Some(Hung {
                            prop: *prop,
                            on_belt,
                            above,
                            chain,
                            before: prop.ends,
                        });
                    }
                    chain.push(at as u32);
                    at = (*pattern.parents.get(at)?)?;
                    if chain.len() > pattern.parents.len() {
                        return None;
                    }
                }
            })
            .collect();
        self.capsules.clear();
        self.now.hung.clear();
        self.calm = 0.0;
    }

    /// The times of the steps in the next frame, which is `seconds` long. Each time
    /// counts back from the end of the frame, in seconds.
    ///
    /// The cloth takes its steps at whole multiples of 1/120 s, whatever the frame rate
    /// is. When it gets the poses of the body at exactly these times (`pose_between`), it
    /// moves in the same way at every frame rate. Without them it mixes the poses of the
    /// two frames around a step.
    pub fn ticks(&self, seconds: f32) -> impl Iterator<Item = f32> + use<> {
        let (left, whole) = (self.left, self.left + seconds.max(0.0));
        let ticks = if self.fresh || seconds > self.longest() {
            0
        } else {
            ticks(whole)
        };
        (1..=ticks).map(move |tick| (left + seconds - tick as f32 * TICK).max(0.0))
    }

    /// Gives the pose of the body `ago` seconds before the end of the next frame. The
    /// poses come in the order of time, before `step`.
    pub fn pose_between(&mut self, ago: f32, model: Frame, locals: &[Frame]) {
        if self.given == self.between.len() {
            self.between.push(Default::default());
        }
        let (time, pose) = &mut self.between[self.given];
        *time = ago;
        pose.read(&self.pattern, &self.props, model, locals);
        self.given += 1;
    }

    /// The longest frame that the cloth takes, in seconds.
    pub fn longest(&self) -> f32 {
        MOST_TICKS as f32 * TICK
    }

    /// The places of the guide points in the world.
    pub fn points(&self) -> impl ExactSizeIterator<Item = Vec3> + '_ {
        self.shown.guide.iter().map(|p| Vec3::from(*p))
    }

    /// The places and the normals of the points of a fine mesh in the world,
    /// in the order of `Pattern::drawn`.
    pub fn drawn(&self, mesh: usize) -> &[(Vec3, Vec3)] {
        &self.shown.drawn[mesh]
    }

    /// How the skirts hang: how much higher their loose points lie than the bones alone
    /// would put them, as a mean in metres, and the share of the points that lie more than
    /// 2 cm above the waist. The third number is the share of the points that are folded up.
    /// None without a skirt, and for a body that does not stand upright.
    pub fn raised(&self) -> Option<[f32; 3]> {
        let cut = &self.pattern.cut;
        let (mut up, mut above, mut folded, mut count) = (0.0, 0.0, 0.0, 0.0f32);
        for g in 0..cut.hangs.len() {
            let Some((waist, axis)) = self.waist(&self.pattern, g) else {
                continue;
            };
            let own = usize::from(cut.first[g])..usize::from(cut.first[g + 1]);
            for k in own.filter(|&k| cut.held[k] < 1.0) {
                let p = self.shown.guide[k];
                up += p.z - self.target[k].z;
                above += f32::from(u8::from((p - waist).dot(axis) > 0.02));
                folded += f32::from(u8::from(self.folded[k] > 0.0));
                count += 1.0;
            }
        }
        (count > 0.0).then(|| [up, above, folded].map(|sum| sum / count))
    }

    /// Starts to measure how long each part of the work takes, or stops it.
    pub fn watch(&mut self, on: bool) {
        self.watch.watch(on);
    }

    /// How long each part of the work took since `watch`.
    pub fn spent(&self) -> Spent {
        self.watch.spent()
    }

    /// Whether the cloth and the body lie still.
    pub fn asleep(&self) -> bool {
        self.calm >= solve::ASLEEP
    }

    /// Moves the cloth on by `seconds` of game time to the pose `locals` of
    /// the skeleton, each node in its parent's space, on the model at `model`
    /// in the world. `floor` is the height of the floor.
    pub fn step(
        &mut self,
        seconds: f32,
        model: Frame,
        locals: &[Frame],
        floor: Option<f32>,
    ) -> DrapeStep {
        let pattern = self.pattern.clone();
        std::mem::swap(&mut self.was, &mut self.now);
        (self.now).read(&pattern, &self.props, model, locals);
        if self.was.hung.len() != self.now.hung.len() {
            self.was.hung.clone_from(&self.now.hung);
        }
        let given = std::mem::take(&mut self.given);
        let floor = floor.unwrap_or(f32::NEG_INFINITY);
        if self.risen != 0.0 {
            let up = Vec3::new(0.0, 0.0, std::mem::take(&mut self.risen));
            self.bring(Frame::new(up, Quat::IDENTITY));
        }
        let along = std::mem::take(&mut self.goes_along);
        let time = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        let broken = !self.place.iter().all(|p| p.is_finite());
        let jumped = self.jumped(&pattern, time);
        if self.fresh || broken || jumped || self.was.model.is_none() || time > self.longest() {
            self.settle(&pattern, floor);
            self.show(&pattern, 0.0, floor);
            self.stop_props();
            return DrapeStep {
                substeps: SETTLE,
                reset: true,
            };
        }
        let same = self.same();
        if along && !same {
            self.go(&pattern);
        } else {
            self.follow(&pattern, time);
        }
        if self.rests(same, time) {
            return DrapeStep::default();
        }
        let keep = if along { KEEPS_ALONG } else { 1.0 };
        let whole = self.left + time;
        let ticks = ticks(whole).min(MOST_TICKS);
        let given = if along { 0 } else { given };
        self.watch.skip();
        for tick in 1..=ticks {
            let ago = (whole - tick as f32 * TICK).max(0.0);
            self.pose(&pattern, (ago, time), given);
            self.tick(&pattern, floor, keep);
        }
        self.left = (whole - ticks as f32 * TICK).max(0.0);
        self.felt.fresh |= along;
        self.watch.skip();
        self.show(&pattern, self.left, floor);
        self.watch.lap(|spent| &mut spent.drawing);
        self.stop_props();
        DrapeStep {
            substeps: ticks,
            reset: false,
        }
    }

    /// Whether the skeleton is in the same pose as in the last frame.
    fn same(&self) -> bool {
        let close = |a: &Frame, b: &Frame| {
            a.translation.distance_squared(b.translation) < 1e-10
                && a.rotation.dot(b.rotation).abs() > 1.0 - 1e-6
        };
        let still = |a: &Option<Frame>, b: &Option<Frame>| match (a, b) {
            (Some(a), Some(b)) => close(a, b),
            _ => false,
        };
        still(&self.was.model, &self.now.model)
            && self
                .was
                .locals
                .iter()
                .zip(&self.now.locals)
                .all(|(a, b)| close(a, b))
            && (self.was.hung.iter().zip(&self.now.hung)).all(|(a, b)| close(a, b))
            && self.props.iter().all(|hung| {
                (hung.before.iter().zip(&hung.prop.ends))
                    .all(|(a, b)| a.distance_squared(*b) < 1e-10)
            })
    }

    /// The weapons have reached their places in this frame.
    fn stop_props(&mut self) {
        for hung in &mut self.props {
            hung.before = hung.prop.ends;
        }
    }

    /// Brings the cloth along when the game puts the body at a new place.
    fn follow(&mut self, pattern: &Pattern, time: f32) {
        let anchor = |pose: &Pose| {
            let mut chain = Vec::new();
            let mut at = pattern.anchor;
            while at != NONE {
                chain.push(pose.locals[usize::from(at)]);
                at = pattern.nodes[usize::from(at)].0;
            }
            let model = pose.model.unwrap_or(Frame::IDENTITY);
            chain.iter().rev().fold(model, |at, local| at.then(*local))
        };
        let (was, now) = (anchor(&self.was), anchor(&self.now));
        let way = now.translation - was.translation - Vec3::from(self.felt.speed) * time;
        let turn = was.rotation.angle_between(now.rotation);
        let turning = self.felt.turn.length() * time;
        if way.length() > MOVED || turn > TURNED + 2.0 * turning {
            self.bring(now.then(was.inverse()));
        }
    }

    /// Moves the cloth and the last pose of the body through the world as one
    /// stiff thing.
    fn bring(&mut self, way: Frame) {
        let move_all = |list: &mut [Vec3A]| {
            for p in list {
                if p.x < 0.5 * solve::AWAY {
                    *p = way.point((*p).into()).into();
                }
            }
        };
        let turn_all = |list: &mut [Vec3A]| list.iter_mut().for_each(|v| *v = way.rotation * *v);
        move_all(&mut self.place);
        move_all(&mut self.start);
        move_all(&mut self.target);
        move_all(&mut self.before);
        move_all(&mut self.skin.place);
        move_all(&mut self.cloth.place);
        move_all(&mut self.middles);
        self.nearby.bring(way);
        self.axes.iter_mut().for_each(|line| move_all(line));
        turn_all(&mut self.speed);
        turn_all(&mut self.gone);
        turn_all(&mut self.strayed);
        turn_all(&mut self.sample_slid);
        turn_all(&mut self.own);
        turn_all(&mut self.normal);
        turn_all(&mut self.skin.normal);
        turn_all(&mut self.cloth.normal);
        for past in self.sides.iter_mut().flatten().flatten() {
            past.way = way.rotation * past.way;
        }
        for capsule in &mut self.capsules {
            move_all(&mut capsule.was);
            move_all(&mut capsule.now);
            move_all(&mut capsule.at);
        }
        self.turn.iter_mut().for_each(|q| *q = way.rotation * *q);
        self.forget();
        for v in self.ways.iter_mut().flatten().chain(&mut self.aside) {
            *v = way.rotation * *v;
        }
        turn_all(std::slice::from_mut(&mut self.felt.speed));
        turn_all(std::slice::from_mut(&mut self.felt.turn));
        self.anchor = way.then(self.anchor);
        if let Some(model) = &mut self.was.model {
            *model = way.then(*model);
        }
        self.calm = 0.0;
    }

    /// Puts the body into the pose of this step at once. Each guide point keeps its
    /// place against the bones that carry it.
    fn go(&mut self, pattern: &Pattern) {
        let (bones, old) = (self.bones.clone(), self.target.clone());
        self.stand(pattern);
        pattern.aim(&self.bones, &mut self.target, &mut self.borne);
        let turned: Vec<Quat> = (0..self.place.len())
            .map(|k| {
                let turn = |bones: &[Affine3A]| {
                    Quat::from_mat3a(&orthogonal(pattern.guide_load.matrix(k, bones).matrix3))
                };
                turn(&self.bones) * turn(&bones).inverse()
            })
            .collect();
        for (k, turn) in turned.iter().enumerate() {
            self.place[k] = self.target[k] + *turn * (self.place[k] - old[k]);
            self.speed[k] = *turn * self.speed[k];
            self.turn[k] = *turn * self.turn[k];
        }
        for (ways, sample) in self.ways.iter_mut().zip(&pattern.cut.samples) {
            for way in ways {
                *way = turned[usize::from(sample.main)] * *way;
            }
        }
        self.start.clone_from(&self.place);
        self.core_clear.fill([0.0; LIMBS - 1]);
        self.lie(pattern);
        self.calm = 0.0;
    }

    /// Puts the body and what hangs on it into the pose of this step, with no
    /// movement that leads there.
    fn stand(&mut self, pattern: &Pattern) {
        self.stop_props();
        self.capsules.clear();
        self.was.model = self.now.model;
        self.was.locals.clone_from(&self.now.locals);
        self.was.hung.clone_from(&self.now.hung);
        self.pose(pattern, (0.0, 0.0), 0);
        self.anchor = self.world[usize::from(pattern.anchor)];
        self.felt = Felt::default();
        self.own.fill(Vec3A::ZERO);
    }

    /// Works out everything that the next step needs of the cloth as it lies now.
    fn lie(&mut self, pattern: &Pattern) {
        self.forget();
        self.gone.fill(Vec3A::ZERO);
        self.strayed.fill(Vec3A::ZERO);
        self.back.fill(solve::Back::default());
        self.folded.fill(0.0);
        self.before.clone_from(&self.target);
        self.axes.iter_mut().for_each(Vec::clear);
        self.awake.fill(0);
        self.nearby.clear();
        self.skin.place.fill(Vec3A::splat(solve::AWAY));
        self.slid.fill(Vec3A::ZERO);
        self.turns(pattern);
        for s in 0..self.offsets.len() {
            let (offset, normal) = self.hold(pattern, s);
            self.offsets[s] = offset;
            self.cloth.normal[s] = normal.normalize_or(Vec3A::Z) * pattern.cut.samples[s].outer;
        }
        for part in &pattern.cut.parts {
            self.leave(pattern, part);
        }
        self.sample_slid.fill(Vec3A::ZERO);
    }

    /// Lets every sample look for the surfaces around it again, in the next step.
    fn forget(&mut self) {
        self.clock = self.clock - self.clock % solve::EVERY + solve::EVERY - 2;
        self.found.fill([Found::NOTHING; LIMBS]);
        self.found_beyond.fill(Found::NOTHING);
        self.turned.fill(false);
        self.over.fill(0);
        self.under.fill(false);
        self.feet.iter_mut().for_each(foot::Feet::forget);
        self.kept_cores.iter_mut().for_each(Vec::clear);
        self.kept_arms.iter_mut().for_each(Vec::clear);
        self.found_below.fill(Found::NOTHING);
        self.found_above.fill(Found::NOTHING);
        self.beneath.fill(false);
        self.near_web.fill(web::Near::NOTHING);
        self.layers.clear();
        self.shown.forget();
    }

    /// Whether the skeleton is in a new pose that no movement leads to, as
    /// after a cut or a change of the clip.
    fn jumped(&mut self, pattern: &Pattern, time: f32) -> bool {
        let mut world: Vec<Frame> = Vec::with_capacity(pattern.nodes.len());
        for (&(parent, _), local) in pattern.nodes.iter().zip(&self.now.locals) {
            world.push(match world.get(usize::from(parent)) {
                Some(above) => above.then(*local),
                None => *local,
            });
        }
        let back = world[usize::from(pattern.anchor)].inverse();
        let first = self.joints.len() != world.len();
        let most = [
            JUMP.max(JOLT * time * time),
            ARM_JUMP.max(ARM_JOLT * time * time),
        ];
        let mut jumped = false;
        let mut next = Vec::with_capacity(world.len());
        // The nodes above the pelvis are no parts of the body. In a lunge, the
        // pelvis runs away from them.
        let mut above = vec![false; world.len()];
        let mut at = pattern.nodes[usize::from(pattern.anchor)].0;
        while at != NONE {
            above[usize::from(at)] = true;
            at = pattern.nodes[usize::from(at)].0;
        }
        for (at, frame) in world.iter().enumerate() {
            let place = back.point(frame.translation);
            let mut speed = Vec3::ZERO;
            if let Some(&(was, went)) = self.joints.get(at).filter(|_| !first && !above[at]) {
                let arm = matches!(pattern.limbs[at], 1 | 2);
                if (place - was - went * time).length() > most[usize::from(arm)] {
                    jumped = true;
                }
                if time > 1e-5 {
                    speed = (place - was) / time;
                }
            }
            next.push((place, speed));
        }
        if jumped {
            next.iter_mut().for_each(|(_, speed)| *speed = Vec3::ZERO);
        }
        self.joints = next;
        jumped
    }

    /// Works out where the bones and the weapons are, `ago` seconds before the end of a
    /// frame that is `time` seconds long. The pose lies between the two closest ones that
    /// are known, among the first `given` poses of `between`.
    fn pose(&mut self, pattern: &Pattern, (ago, time): (f32, f32), given: usize) {
        /// Two times closer than this are the same, in seconds.
        const SAME: f32 = 2e-5;
        let (mut from, mut to) = ((time, &self.was), (0.0, &self.now));
        for (at, pose) in &self.between[..given] {
            if *at >= ago - SAME && *at <= from.0 {
                from = (*at, pose);
            }
            if *at <= ago + SAME && *at > to.0 {
                to = (*at, pose);
            }
        }
        let long = from.0 - to.0;
        let share = if ago <= to.0 + SAME || long <= SAME {
            1.0
        } else {
            ((from.0 - ago) / long).clamp(0.0, 1.0)
        };
        let (was, now) = (from.1, to.1);
        let mix = |a: Frame, b: Frame| {
            if share >= 1.0 {
                b
            } else {
                Frame::new(
                    a.translation.lerp(b.translation, share),
                    a.rotation.slerp(b.rotation, share),
                )
            }
        };
        let model = match (was.model, now.model) {
            (Some(a), Some(b)) => mix(a, b),
            (_, b) => b.unwrap_or(Frame::IDENTITY),
        };
        let local = |k: usize| match was.locals.get(k) {
            Some(was) => mix(*was, now.locals[k]),
            None => now.locals[k],
        };
        pattern.bend(model, local, (&mut self.world, &mut self.bones));
        // The weapons.
        let known = self.capsules.len() == self.props.len();
        if !known {
            self.capsules.clear();
            self.aside = vec![Vec3::ZERO; self.props.len() * self.seeds.len()];
            self.over = vec![0; self.props.len() * self.seeds.len()];
            self.under = vec![false; self.props.len() * self.turned.len()];
        }
        let done = if time > 0.0 { 1.0 - ago / time } else { 1.0 };
        for (k, hung) in self.props.iter().enumerate() {
            let own = mix(was.hung[k], now.hung[k]);
            let frame = self.world[usize::from(hung.above)].then(own);
            let ends = [0, 1].map(|end| hung.before[end].lerp(hung.prop.ends[end], done));
            let at = solve::ends(frame, ends);
            let radius = hung.prop.radius;
            match self.capsules.get_mut(k) {
                Some(capsule) => {
                    let now = if hung.on_belt { at } else { capsule.ahead(at) };
                    (capsule.was, capsule.now, capsule.at) = (capsule.now, now, at);
                    capsule.radius = radius;
                }
                None => self.capsules.push(solve::Capsule {
                    was: at,
                    now: at,
                    at,
                    radius,
                }),
            }
        }
    }

    /// Puts the bones `at` of the way from the pose of the garment's file to
    /// the present pose. No garment cuts into the body in the first of them.
    fn unbend(&mut self, pattern: &Pattern, at: f32) {
        let own =
            |frame: Frame| Affine3A::from_rotation_translation(frame.rotation, frame.translation);
        let Some((_, hold)) = pattern
            .bones
            .iter()
            .find(|(node, _)| *node == pattern.anchor)
        else {
            return;
        };
        let rest = own(self.world[usize::from(pattern.anchor)]) * *hold;
        for (bone, (node, bind)) in self.bones.iter_mut().zip(&pattern.bones) {
            let start = rest * bind.inverse();
            let now = self.world[usize::from(*node)];
            let turn = Quat::from_mat3a(&orthogonal(start.matrix3)).slerp(now.rotation, at);
            let place = Vec3::from(start.translation).lerp(now.translation, at);
            *bone = own(Frame::new(place, turn)) * *bind;
        }
    }

    /// Lets the cloth hang until it rests in the present pose.
    fn settle(&mut self, pattern: &Pattern, floor: f32) {
        self.stand(pattern);
        self.left = 0.0;
        self.fresh = false;
        self.calm = 0.0;
        self.unbend(pattern, 0.0);
        pattern.aim(&self.bones, &mut self.target, &mut self.borne);
        self.place.clone_from(&self.target);
        self.speed.fill(Vec3A::ZERO);
        for (k, turn) in self.turn.iter_mut().enumerate() {
            let carry = pattern.guide_load.matrix(k, &self.bones);
            *turn = Quat::from_mat3a(&orthogonal(carry.matrix3));
        }
        self.seeds.fill([NONE; LIMBS]);
        self.beside.fill([NONE; LIMBS]);
        self.below.fill(NONE);
        self.ways.fill([Vec3::ZERO; LIMBS]);
        self.core_clear.fill([0.0; LIMBS - 1]);
        self.sides.fill(limb::BELOW);
        self.astray.fill([false; LIMBS - 1]);
        self.lie(pattern);
        self.haste = 6.0;
        for tick in 0..SETTLE {
            self.stirred = 1.0;
            self.pose(pattern, (0.0, 0.0), 0);
            if tick < SETTLE_MOVES {
                self.unbend(pattern, tick as f32 / SETTLE_MOVES as f32);
            }
            // The first steps lose most of their speed, so that nothing swings
            // when the cloth is shown.
            let keep = if tick < SETTLE / 2 { 0.86 } else { 0.92 };
            self.tick(pattern, floor, keep);
        }
        self.haste = 1.0;
        // The cloth hangs already.
        self.stirred = 0.5;
        self.speed.fill(Vec3A::ZERO);
        self.gone.fill(Vec3A::ZERO);
        self.strayed.fill(Vec3A::ZERO);
        self.before.clone_from(&self.target);
        self.own.fill(Vec3A::ZERO);
        self.felt.fresh = true;
    }
}

/// How many steps end in `whole` seconds.
fn ticks(whole: f32) -> u32 {
    (whole / TICK + 1e-3) as u32
}

/// The turn in a matrix that also bends or grows a little.
fn orthogonal(m: Mat3A) -> Mat3A {
    let x = m.x_axis.normalize_or(Vec3A::X);
    let y = (m.y_axis - x * x.dot(m.y_axis)).normalize_or(x.any_orthonormal_vector());
    Mat3A::from_cols(x, y, x.cross(y))
}
