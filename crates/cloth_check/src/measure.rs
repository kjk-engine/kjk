//! Plays one clip at one frame rate and measures the cloth in every frame.

use std::collections::BTreeSet;

use character_gen::cloth::Kind;
use glam::{Affine3A, Vec3};
use image::RgbImage;
use loose::Frame;
use loose::drape::{Prop, TICK};
use loose_wear::Wearing;
use loose_wear::hilt::lift::Under;

use crate::arms::{Arms, Hanging};
use crate::cast::Cast;
use crate::clips::Clip;
use crate::cost::{Costs, Watch};
use crate::draw::Piece;
use crate::seen::{BRIEF, DOT, Eyes, LIMIT, Look, Paper, Weapon};
use crate::surface::{Skin, Surface};
use crate::torn::Copies;

/// The clothes and the body that the measurements need, worked out once.
pub struct Stage<'a> {
    pub cast: &'a Cast,
    /// The meshes that are drawn, or that a point can lie in.
    skins: Vec<Skin>,
    body: Surface,
    lower: Surface,
    /// The outer side of the capes. See `Surface::over`.
    cape: Surface,
    /// Which of the fine meshes a cape lies on.
    under: Vec<bool>,
    /// The meshes of the garments that follow the body alone.
    pub suit: Vec<usize>,
    /// For each fine mesh, the triangles that the cloth moves.
    moved: Vec<Vec<[u32; 3]>>,
    /// For each fine mesh, its edges between points that the cloth moves, by
    /// their places in the list of drawn points, with their lengths at rest.
    edges: Vec<Vec<([u32; 2], f32)>>,
    /// How deep each drawn point lies in the body and in the lower garments
    /// at rest.
    rest: Vec<Vec<[f32; 2]>>,
    /// How much the guides carry each drawn point.
    share: Vec<Vec<f32>>,
    /// The bone in the middle of the asked pictures.
    pub look: Option<usize>,
    /// The weapons that the body carries, if any.
    pub arms: Option<Arms>,
    /// The cloth gets only the poses of the frames, as in the game.
    pub mixes: bool,
    /// The wind that blows for a moment near the start of each clip.
    pub gust: Vec3,
    /// Only how the skirts hang is found.
    pub quick: bool,
    eyes: Eyes,
    copies: Copies,
    names: Vec<String>,
}

/// Counts of numbers in fine steps, for the 99.9% values.
#[derive(Default, Clone)]
struct Counts {
    steps: Vec<u64>,
    all: u64,
    most: f32,
}

impl Counts {
    const STEP: f32 = 0.0005;

    fn add(&mut self, x: f32) {
        self.most = self.most.max(x);
        self.all += 1;
        let at = (x.max(0.0) / Self::STEP) as usize;
        if at >= self.steps.len() {
            self.steps.resize(at.min(100_000) + 1, 0);
        }
        self.steps[at.min(100_000)] += 1;
    }

    fn at(&self, share: f64) -> f32 {
        let mut left = (self.all as f64 * (1.0 - share)) as i64;
        for (at, count) in self.steps.iter().enumerate().rev() {
            left -= *count as i64;
            if left < 0 {
                return ((at + 1) as f32 * Self::STEP).min(self.most);
            }
        }
        0.0
    }
}

/// How the points of the cloth lie in one surface.
#[derive(Default, Clone, serde::Serialize)]
pub struct Sunk {
    /// The deepest point in all frames, in millimetres.
    pub deepest_mm: f32,
    /// The same for points between two limbs that are pressed into each
    /// other.
    pub folded_mm: f32,
    /// The mean and the largest share of points of a frame that lie more
    /// than 1 mm inside.
    pub share: f32,
    pub worst_share: f32,
    /// The time of the deepest point.
    pub time: f32,
    /// The guide of the deepest point.
    pub guide: String,
}

/// What a player sees of the faults (`seen`).
#[derive(Default, Clone, serde::Serialize)]
pub struct Seen {
    /// The largest and the mean share of the garment's picture that shows something
    /// from below, in percent.
    pub worst: f32,
    pub mean: f32,
    /// The largest connected spot, in dots and in square centimetres.
    pub spot: usize,
    pub spot_cm2: f32,
    /// The share of the frames over the limit, in percent, and the longest time over
    /// it, in seconds.
    pub frames: f32,
    pub longest_s: f32,
    /// The time and the view of the worst frame, and what shows there.
    pub time: f32,
    pub view: usize,
    pub what: String,
    /// The two numbers that decide: the worst fault that lasts `seen::BRIEF` or longer, and the
    /// worst shorter one. They leave out the places where the body of the clip overlaps itself
    /// (`overlap`).
    pub long: Fault,
    pub brief: Fault,
    /// The mean number of dots with a fault in a frame, by what shows there and by how
    /// deep it lies (`seen::Sorts`).
    pub sorts: [[f32; 5]; 6],
    /// The largest share, the frames over the limit in percent and the longest time over it
    /// in seconds, when the skin below the floor is left out.
    pub worst_above_floor: f32,
    pub frames_above_floor: f32,
    pub longest_above_floor_s: f32,
    /// The largest share and the frames over the limit in percent when the body beyond the upper
    /// edge of a skirt counts as an arm does (`Look::second`). They do not decide anything.
    pub second: f32,
    pub second_frames: f32,
    /// The largest share of cloth over a belt in percent, its time, and the frames over the limit
    /// in percent (`Look::over_belt`). They do not decide anything.
    pub belt: f32,
    pub belt_time: f32,
    pub belt_frames: f32,
    /// The largest share of cloth that comes through itself in percent, its time, the frames over
    /// the limit in percent and the longest time over it in seconds (`Look::folds`). They do not
    /// decide anything.
    pub folds: f32,
    pub folds_time: f32,
    pub folds_frames: f32,
    pub folds_longest_s: f32,
}

/// The frames in a row in which more than the limit shows through the cloth.
#[derive(Default, Clone, serde::Serialize)]
pub struct Fault {
    /// The largest share of the garment's picture in percent, and what shows there.
    pub worst: f32,
    pub what: String,
    /// Its first frame and how long it lasts, in seconds.
    pub from: f32,
    pub lasts: f32,
}

impl Seen {
    /// Takes the share of the next frame. `now` is the fault that goes on, with its number of
    /// frames.
    fn next(&mut self, now: &mut Option<(usize, Fault)>, (share, what): (f32, String), time: f64) {
        let (frames, fault) = now.get_or_insert_with(|| {
            let from = time as f32;
            (
                0,
                Fault {
                    from,
                    ..Fault::default()
                },
            )
        });
        *frames += 1;
        if share * 100.0 > fault.worst {
            (fault.worst, fault.what) = (share * 100.0, what);
        }
    }

    /// Ends the fault that goes on.
    fn end(&mut self, now: &mut Option<(usize, Fault)>, fps: u32) {
        let Some((frames, mut fault)) = now.take() else {
            return;
        };
        let lasts = frames as f64 / f64::from(fps);
        fault.lasts = lasts as f32;
        // A small rest keeps three frames of 1/30 s at 0.1 s.
        let kind = match lasts > BRIEF - 1e-6 {
            true => &mut self.long,
            false => &mut self.brief,
        };
        if fault.worst > kind.worst {
            *kind = fault;
        }
    }
}

/// The layers of the garment that come through each other (`sheets`), in percent of the
/// garment's picture.
#[derive(Default, Clone, serde::Serialize)]
pub struct Layers {
    /// The largest and the mean share where the inner side lies outside of the outer side.
    pub inner: f32,
    pub inner_mean: f32,
    /// The same together with the places where nobody sees it (`sheets::SHADES`).
    pub any_inner: f32,
    pub any_inner_mean: f32,
    /// The same where a sheet comes through the sheet that covers it.
    pub sheets: f32,
    pub sheets_mean: f32,
    /// The largest share of these faults and the faults in `Seen` together, and the share of
    /// the frames over the limit with all of them.
    pub all: f32,
    pub frames: f32,
    /// The time of the worst frame.
    pub time: f32,
}

#[derive(Default, Clone, serde::Serialize)]
pub struct Report {
    pub clip: String,
    pub fps: u32,
    pub frames: usize,
    pub resets: u32,
    /// In percent of the length at rest.
    pub guide_stretch: f32,
    pub guide_stretch_999: f32,
    /// The same for edges between two points that the body holds.
    pub held_stretch: f32,
    pub fine_stretch: f32,
    pub fine_stretch_999: f32,
    pub stretch_time: f32,
    pub body: Sunk,
    pub lower: Sunk,
    /// The points of a skirt or of coat tails that came through the cape above them.
    pub cape: Sunk,
    pub floor_mm: f32,
    pub seen: Seen,
    pub layers: Layers,
    /// The largest distance between two copies of one point of the cloth in millimetres, and its
    /// time (`Copies`). It does not decide anything.
    pub torn_mm: f32,
    pub torn_time: f32,
    /// The share of the frames in which the line through the bones of an arm
    /// or a leg goes through the cloth, in percent, and the time of the
    /// first one.
    pub pierced: f32,
    pub pierced_time: f32,
    /// The share of the frames in which a loose point of a skirt lies more than 2 cm above
    /// the waist, in percent. Only frames count in which the body stands upright.
    pub raised: f32,
    /// The share of the loose points of the skirts that still lie there in the last frame,
    /// in percent.
    pub stays_up: f32,
    /// How much higher a loose point lies in the last frame than in cloth that is put on
    /// fresh in the same pose, as the greatest value and the mean in millimetres.
    pub too_high_mm: [f32; 2],
    /// How much higher the loose points of a skirt lie than the bones alone would put them,
    /// as a mean of these frames in millimetres.
    pub climbs_mm: f32,
    /// The largest speed of a guide point against the pelvis, in metres per
    /// second.
    pub speed: f32,
    /// How long the cloth moves after the end of the clip, in seconds.
    pub rest_s: f32,
    /// How far a point still moves in 1/30 s at the very end, in millimetres.
    pub shake_mm: f32,
}

/// The cloth at the times that all frame rates share.
pub type Marks = Vec<Vec<Vec3>>;

/// A frame that is worth a picture.
pub struct Shot {
    pub label: String,
    pub time: f32,
    pub pieces: Vec<Piece>,
    pub sunk: Vec<(Vec3, [u8; 3])>,
    /// The middle of the picture and its height, in metres.
    pub middle: Vec3,
    pub height: f32,
    /// All views of `seen` with the faults in red, in place of the pieces.
    pub seen: Option<RgbImage>,
}

/// The time between two marks, in seconds. 30, 60 and 144 frames per second
/// all have a frame there.
const MARK: f64 = 1.0 / 6.0;

/// The time in a clip in which the gust of `--gust` blows, in seconds.
const GUST: std::ops::Range<f64> = 0.3..0.7;

/// A point counts as moving when it goes farther than this in 1/30 s, in
/// metres.
const MOVES: f32 = 0.00025;

pub const COLOURS: [[f32; 3]; 5] = [
    [176.0, 112.0, 62.0],
    [120.0, 140.0, 90.0],
    [120.0, 140.0, 90.0],
    [96.0, 120.0, 170.0],
    [170.0, 90.0, 90.0],
];

fn worlds(cast: &Cast, place: Frame, locals: &[Frame]) -> (Vec<Affine3A>, Vec<Frame>) {
    let mut out: Vec<Frame> = Vec::with_capacity(locals.len());
    for (node, local) in cast.ir.nodes.iter().zip(locals) {
        let above = node.parent.map_or(place, |parent| out[parent]);
        out.push(above.then(*local));
    }
    let all = (out.iter())
        .map(|frame| Affine3A::from_rotation_translation(frame.rotation, frame.translation))
        .collect();
    (all, out)
}

/// Whether the line from `a` to `b` goes through a triangle (Möller and
/// Trumbore, 1997).
fn crosses([a, b]: [Vec3; 2], [p, q, r]: [Vec3; 3]) -> Option<f32> {
    let (way, u, v) = (b - a, q - p, r - p);
    let h = way.cross(v);
    let det = u.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = a - p;
    let x = s.dot(h) / det;
    let c = s.cross(u);
    let y = way.dot(c) / det;
    let t = v.dot(c) / det;
    (x >= 0.0 && y >= 0.0 && x + y <= 1.0 && (0.0..=1.0).contains(&t)).then_some(t)
}

impl<'a> Stage<'a> {
    /// The number of sheets of the loose cloth, and of triangles that another sheet covers.
    pub fn sheets(&self) -> (usize, usize) {
        self.eyes.sheets.count()
    }

    pub fn new(cast: &'a Cast) -> Result<Stage<'a>, String> {
        let ir = &cast.ir;
        let garments = cast.model.garments.as_ref().ok_or("no loose cloth")?;
        let name = |mesh: usize| ir.nodes[ir.meshes[mesh].node].name.to_ascii_lowercase();
        let worn = |mesh: usize| cast.outfits.iter().any(|at| at.contains(&mesh));
        let fine: Vec<usize> = garments.meshes.iter().map(|cloth| cloth.mesh).collect();
        let body: Vec<usize> = (0..ir.meshes.len())
            .filter(|&m| {
                !worn(m) && (name(m).contains("body_clothed") || name(m).contains("underwear"))
            })
            .collect();
        let suit: Vec<usize> = (0..ir.meshes.len())
            .filter(|&m| worn(m) && !fine.contains(&m))
            .collect();
        let used: BTreeSet<usize> = body.iter().chain(&suit).chain(&fine).copied().collect();
        let skins = used
            .iter()
            .filter_map(|&mesh| Skin::new(ir, mesh))
            .collect();
        // One mesh may hold the cloth, the trousers below it and the belt on top of it.
        let is = |mesh: usize, t: &[u32; 3], right: fn(f32) -> bool| {
            (cast.guides.iter().filter_map(|guide| guide.share_of(mesh)))
                .all(|share| t.iter().all(|&k| right(share[k as usize])))
        };
        let below: Vec<usize> = suit.iter().chain(&fine).copied().collect();
        let lower = Surface::of(ir, &below, |mesh, t| is(mesh, t, |share| share == 0.0));
        let body = Surface::new(ir, &body);
        let moved = (fine.iter())
            .map(|&mesh| {
                (ir.meshes[mesh].indices.as_chunks::<3>().0.iter())
                    .filter(|t| !is(mesh, t, |share| share <= 0.0))
                    .copied()
                    .collect()
            })
            .collect();
        let all: Vec<usize> = used.iter().copied().collect();
        let eyes = Eyes::new(cast, &all, worn).ok_or("no loose cloth")?;
        let mut stage = Stage {
            cast,
            eyes,
            copies: Copies::new(cast),
            arms: None,
            mixes: false,
            gust: Vec3::ZERO,
            quick: false,
            names: cast.guides.iter().map(|g| g.guide.name.clone()).collect(),
            skins,
            body,
            lower,
            cape: Surface::new(ir, &[]),
            under: Vec::new(),
            suit,
            moved,
            edges: Vec::new(),
            rest: Vec::new(),
            share: Vec::new(),
            look: None,
        };
        let at_rest: Vec<Vec<(Vec3, Vec3)>> = (ir.meshes.iter())
            .map(|mesh| {
                (mesh.positions.iter().zip(&mesh.normals))
                    .map(|(p, n)| (Vec3::from_array(*p), Vec3::from_array(*n)))
                    .collect()
            })
            .collect();
        let kind = |mesh: usize| {
            cast.guides
                .iter()
                .find(|g| g.meshes.iter().any(|own| own.mesh == mesh))
                .map(|g| g.guide.kind)
        };
        let capes: Vec<usize> = fine
            .iter()
            .copied()
            .filter(|&m| kind(m) == Some(Kind::Cape))
            .collect();
        // The cape hangs behind this place.
        stage.cape = Surface::over(ir, &capes, &at_rest, Vec3::new(0.0, 0.1, 0.0));
        stage.under = fine.iter().map(|&m| kind(m) == Some(Kind::Skirt)).collect();
        let shapes = [stage.body.shape(&at_rest), stage.lower.shape(&at_rest)];
        for cloth in &garments.meshes {
            let mut slot = vec![u32::MAX; cloth.count];
            for (at, &point) in cloth.points.iter().enumerate() {
                slot[point as usize] = at as u32;
            }
            let mesh = &ir.meshes[cloth.mesh];
            let mut edges = BTreeSet::new();
            for t in mesh.indices.as_chunks::<3>().0 {
                let t = t.map(|k| slot[k as usize]);
                for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    if a != u32::MAX && b != u32::MAX && a != b {
                        edges.insert([a.min(b), a.max(b)]);
                    }
                }
            }
            let place = |at: u32| at_rest[cloth.mesh][cloth.points[at as usize] as usize].0;
            stage.edges.push(
                (edges.into_iter())
                    .map(|[a, b]| ([a, b], place(a).distance(place(b))))
                    .filter(|x| x.1 > 0.002)
                    .collect(),
            );
            stage.rest.push(
                (0..cloth.points.len() as u32)
                    .map(|at| {
                        [0, 1].map(|k| shapes[k].depth(place(at)).map_or(0.0, |x| x.deep.max(0.0)))
                    })
                    .collect(),
            );
            let mut share = vec![0.0f32; cloth.count];
            for own in cast
                .guides
                .iter()
                .flat_map(|g| &g.meshes)
                .filter(|own| own.mesh == cloth.mesh)
            {
                share
                    .iter_mut()
                    .zip(&own.share)
                    .for_each(|(a, b)| *a = a.max(*b));
            }
            stage
                .share
                .push(cloth.points.iter().map(|&k| share[k as usize]).collect());
        }
        drop(shapes);
        Ok(stage)
    }

    /// Gives the cloth the poses at the times of its steps in the frame that ends at
    /// `time`.
    fn between(
        &self,
        wearing: &mut Wearing,
        clip: &Clip,
        step: Option<f32>,
        time: f64,
        nodes: &[usize],
    ) {
        if self.mixes {
            return;
        }
        for ago in step.map_or(Vec::new(), |step| wearing.ticks(step)) {
            // The steps lie at whole multiples of their length. Rounding would give each
            // frame rate slightly different poses.
            let tick = f64::from(TICK);
            let at = (((time - f64::from(ago)) / tick).round() * tick) as f32;
            let locals = clip.pose(&self.cast.ir, at);
            wearing.pose_between(ago, clip.place(at), nodes, |n| Some(locals[n]));
        }
    }

    /// Compares the cloth after a clip with cloth that is put on fresh in the last pose.
    fn too_high(&self, wearing: &Wearing, clip: &Clip, nodes: &[usize]) -> [f32; 2] {
        let time = clip.length();
        let (place, locals) = (clip.place(time), clip.pose(&self.cast.ir, time));
        let mut fresh = Wearing::new(&self.cast.model);
        for frame in 0..180 {
            let step = (frame > 0).then_some(1.0 / 60.0);
            fresh.step(step, (place, Some(0.0), 0.0), nodes, |n| Some(locals[n]));
        }
        let (Some(own), Some(fresh)) = (wearing.drape(), fresh.drape()) else {
            return [0.0; 2];
        };
        let held = own.pattern().held();
        let up: Vec<f32> = (own.points().zip(fresh.points()).zip(held))
            .filter(|(_, held)| **held < 1.0)
            .map(|((own, fresh), _)| (own.z - fresh.z) * 1000.0)
            .collect();
        let mean = up.iter().sum::<f32>() / up.len().max(1) as f32;
        [up.iter().copied().fold(0.0, f32::max), mean]
    }

    /// Hangs the weapons on the body before the step of the cloth that ends at `time`. Returns
    /// those in the hand and on the back.
    fn hang(
        &self,
        hanging: &mut Hanging,
        wearing: &mut Wearing,
        poses: (&[Frame], &[Frame]),
        (clip, time): (&str, f64),
    ) -> Vec<Prop> {
        let Some(arms) = &self.arms else {
            return Vec::new();
        };
        let held = arms.held(clip, time);
        arms.hang(hanging, poses, time);
        // The cloth knows the hilt on the belt where it lay in the last frame.
        let belt = arms.belt(hanging);
        wearing.set_weapons(&held, belt.as_slice());
        held
    }

    /// Lays the hilt on the belt on the cloth after its step of `seconds`, with the model at
    /// `model`.
    fn lay(&self, hanging: &mut Hanging, wearing: &Wearing, model: Frame, seconds: Option<f32>) {
        let garments = self.cast.model.garments.as_ref();
        if let Some((arms, garments)) = self.arms.as_ref().zip(garments) {
            let under = Under {
                garments,
                wearing,
                model,
                floor: Some(0.0),
            };
            arms.lay(hanging, under, seconds.filter(|_| !wearing.reset()));
        }
    }

    /// The name of the guide that moves a fine mesh.
    fn guide_of(&self, mesh: usize) -> &str {
        (self.cast.guides.iter())
            .find(|guide| guide.meshes.iter().any(|own| own.mesh == mesh))
            .map_or("", |guide| &guide.guide.name)
    }

    /// Plays the clip and measures every frame. `wanted` are times at which
    /// pictures are made. With `worst`, the worst frames are kept too.
    pub fn play(
        &self,
        clip: &Clip,
        fps: u32,
        rest: f32,
        wanted: &[f32],
        worst: bool,
    ) -> (Report, Marks, Vec<Shot>) {
        let cast = self.cast;
        let garments = cast.model.garments.as_ref().expect("the stage has cloth");
        let mut wearing = Wearing::new(&cast.model);
        let mut hanging = Hanging::default();
        let nodes: Vec<usize> = (0..cast.ir.nodes.len()).collect();
        let length = clip.length();
        let frames = ((length + rest) * fps as f32).ceil() as usize;
        let mut report = Report {
            clip: clip.name.clone(),
            fps,
            frames,
            ..Report::default()
        };
        let (mut guide, mut fine) = (Counts::default(), Counts::default());
        let mut marks = Marks::new();
        let mut shots: Vec<Shot> = Vec::new();
        let mut worst_shots: [Option<Shot>; 7] = Default::default();
        let mut deepest = [0.0f32; 2];
        // Where the worst points of this frame are.
        let mut spots = [Vec3::ZERO; 5];
        let mut shares = [0.0f64; 3];
        let mut wanted = wanted.iter().peekable();
        let edges: Vec<([u16; 2], f32)> = garments.pattern.edges().collect();
        let held = garments.pattern.held();
        let mut window: Option<(f64, Vec<Vec3>)> = None;
        let mut before: Option<(Vec<Vec3>, Frame)> = None;
        let pelvis = cast
            .ir
            .node_index(asset_odyssey::hooks::PELVIS)
            .unwrap_or(0);
        // The bones that run through the arms and the legs.
        let bones: Vec<[usize; 2]> = [
            ["bicep_g", "forearm_g"],
            ["forearm_g", "hand_g"],
            ["thigh_g", "shin_g"],
            ["shin_g", "foot_g"],
        ]
        .iter()
        .flat_map(|pair| {
            ["l", "r"].map(|side| pair.map(|name| cast.ir.node_index(&format!("{side}{name}"))))
        })
        .filter_map(|[a, b]| Some([a?, b?]))
        .collect();
        let mut pierced = 0usize;
        let mut raised = (0usize, 0.0f32, 0usize);
        let mut paper = Paper::new(self.names.len());
        let mut folds_run = 0.0f32;
        let (mut seen_sum, mut over, mut over_since) = (0.0f64, 0usize, None::<f64>);
        let (mut fault, mut largest) = (None, 0.0f32);
        let (mut over_above, mut above_since) = (0usize, None::<f64>);
        for frame in 0..=frames {
            let time = frame as f64 / f64::from(fps);
            let locals = clip.pose(&cast.ir, time as f32);
            let place = clip.place(time as f32);
            let step = (frame > 0).then_some(1.0 / fps as f32);
            let (world, frames_of) = worlds(cast, place, &locals);
            let mut posed: Vec<Vec<(Vec3, Vec3)>> = vec![Vec::new(); cast.ir.meshes.len()];
            for skin in &self.skins {
                posed[skin.mesh] = skin.posed(&world);
            }
            posed.extend(cast.head.iter().map(|head| head.posed(&world)));
            let poses = (frames_of.as_slice(), locals.as_slice());
            let carried = self.hang(&mut hanging, &mut wearing, poses, (&clip.name, time));
            wearing.set_wind(if GUST.contains(&time) {
                self.gust
            } else {
                Vec3::ZERO
            });
            self.between(&mut wearing, clip, step, time, &nodes);
            wearing.step(step, (place, Some(0.0), 0.0), &nodes, |n| Some(locals[n]));
            if frame > 0 && wearing.reset() {
                report.resets += 1;
            }
            self.lay(&mut hanging, &wearing, place, step);
            let belt = self.arms.as_ref().and_then(|arms| arms.belt(&hanging));
            let drape = wearing.drape().expect("the stage has cloth");
            let points: Vec<Vec3> = drape.points().collect();
            if let Some([up, above, _]) = drape.raised() {
                report.stays_up = above * 100.0;
                raised = (
                    raised.0 + usize::from(above > 0.0),
                    raised.1 + up,
                    raised.2 + 1,
                );
            }
            if self.quick {
                continue;
            }
            // The stretch of the guides and of the fine meshes.
            let mut longest = 0.0f32;
            for ([a, b], rest) in &edges {
                if longest * 100.0 > report.guide_stretch {
                    spots[2] = points[usize::from(*a)];
                }
                let x = points[usize::from(*a)].distance(points[usize::from(*b)]) / rest - 1.0;
                // The body alone moves an edge between two held points.
                if held[usize::from(*a)] >= 1.0 && held[usize::from(*b)] >= 1.0 {
                    report.held_stretch = report.held_stretch.max(x * 100.0);
                    continue;
                }
                guide.add(x);
                longest = longest.max(x);
            }
            if longest * 100.0 > report.guide_stretch {
                report.guide_stretch = longest * 100.0;
                report.stretch_time = time as f32;
            }
            let mut new_fine = false;
            for (k, edges) in self.edges.iter().enumerate() {
                let drawn = drape.drawn(k);
                for ([a, b], rest) in edges {
                    let x = drawn[*a as usize].0.distance(drawn[*b as usize].0) / rest - 1.0;
                    if x > fine.most {
                        spots[3] = drawn[*a as usize].0;
                        new_fine = true;
                    }
                    fine.add(x);
                }
            }
            // The place in the body, the lower garments and the floor.
            for (k, cloth) in garments.meshes.iter().enumerate() {
                for (&point, drawn) in cloth.points.iter().zip(drape.drawn(k)) {
                    posed[cloth.mesh][point as usize] = *drawn;
                }
            }
            let mut sunk = Vec::new();
            let mut new_worst = [false; 2];
            for (which, surface) in [&self.body, &self.lower].into_iter().enumerate() {
                if surface.is_empty() {
                    continue;
                }
                let shape = surface.shape(&posed);
                let (mut inside, mut all) = (0usize, 0usize);
                let out = if which == 0 {
                    &mut report.body
                } else {
                    &mut report.lower
                };
                for (k, cloth) in garments.meshes.iter().enumerate() {
                    for (at, (p, _)) in drape.drawn(k).iter().enumerate() {
                        if self.share[k][at] < 0.5 {
                            continue;
                        }
                        all += 1;
                        let rest = self.rest[k][at][which];
                        let Some(found) = shape.depth(*p).filter(|x| x.deep > rest + 0.001) else {
                            continue;
                        };
                        let depth = found.deep;
                        if found.folded {
                            out.folded_mm = out.folded_mm.max(depth * 1000.0);
                            continue;
                        }
                        inside += 1;
                        if which == 0 {
                            sunk.push((*p, [230, 20, 20]));
                        }
                        if depth * 1000.0 > out.deepest_mm {
                            out.deepest_mm = depth * 1000.0;
                            spots[which] = *p;
                            out.time = time as f32;
                            out.guide = self.guide_of(cloth.mesh).into();
                        }
                    }
                }
                let share = inside as f32 / all.max(1) as f32;
                shares[which] += f64::from(share);
                out.worst_share = out.worst_share.max(share);
                if out.deepest_mm > deepest[which] {
                    deepest[which] = out.deepest_mm;
                    new_worst[which] = true;
                }
            }
            // The skirt and the coat tails below the cape.
            let mut new_cape = false;
            if !self.cape.is_empty() {
                let shape = self.cape.shape(&posed);
                let (mut inside, mut all) = (0usize, 0usize);
                for (k, _) in self.under.iter().enumerate().filter(|x| *x.1) {
                    for (p, _) in drape.drawn(k) {
                        all += 1;
                        if let Some(found) = shape.depth(*p).filter(|x| x.deep > 0.001) {
                            inside += 1;
                            spots[4] = *p;
                            if found.deep * 1000.0 > report.cape.deepest_mm {
                                report.cape.deepest_mm = found.deep * 1000.0;
                                report.cape.time = time as f32;
                            }
                        }
                    }
                }
                let share = inside as f32 / all.max(1) as f32;
                shares[2] += f64::from(share);
                if share > report.cape.worst_share {
                    report.cape.worst_share = share;
                    new_cape = true;
                }
            }
            // In a few jumps, the clip puts the body itself below the floor. The floor
            // then counts from the lowest point of the skin.
            let floor = (self.skins.iter())
                .filter(|skin| !cast.outfits.iter().any(|at| at.contains(&skin.mesh)))
                .flat_map(|skin| &posed[skin.mesh])
                .fold(0.0f32, |low, (p, _)| low.min(p.z));
            for k in 0..garments.meshes.len() {
                for (p, _) in drape.drawn(k) {
                    report.floor_mm = report.floor_mm.max((floor - p.z) * 1000.0);
                }
            }
            let torn = self.copies.apart(&posed) * 1000.0;
            if torn > report.torn_mm {
                (report.torn_mm, report.torn_time) = (torn, time as f32);
            }
            // What a player sees.
            let weapons: Vec<Weapon> = (carried.iter().chain(&belt))
                .map(|prop| Weapon::at(prop, world[prop.node]))
                .collect();
            let from = (frames_of[pelvis].translation, floor);
            let look: Look = self
                .eyes
                .look(&mut paper, &posed, &weapons, from, &self.names);
            let share = look.share();
            // Only a frame above the limit can be a fault, and the search for overlaps takes time.
            let counted = (share > LIMIT)
                .then(|| self.eyes.without_overlaps(&look, &posed, &self.names))
                .filter(|(share, _)| *share > LIMIT);
            let now = counted.as_ref().map_or(0.0, |(share, _)| *share);
            let new_fault = now > largest;
            largest = largest.max(now);
            match counted {
                Some(counted) => report.seen.next(&mut fault, counted, time),
                None => report.seen.end(&mut fault, fps),
            }
            seen_sum += f64::from(share);
            if share > LIMIT {
                over += 1;
                let since = *over_since.get_or_insert(time);
                let long = (time - since) as f32 + 1.0 / fps as f32;
                report.seen.longest_s = report.seen.longest_s.max(long);
            } else {
                over_since = None;
            }
            let second = look.second();
            report.seen.second = report.seen.second.max(second * 100.0);
            report.seen.second_frames += f32::from(second > LIMIT);
            let belt = look.over_belt();
            if belt * 100.0 > report.seen.belt {
                (report.seen.belt, report.seen.belt_time) = (belt * 100.0, time as f32);
            }
            report.seen.belt_frames += f32::from(belt > LIMIT);
            let folds = look.folds();
            if folds * 100.0 > report.seen.folds {
                (report.seen.folds, report.seen.folds_time) = (folds * 100.0, time as f32);
            }
            if folds > LIMIT {
                report.seen.folds_frames += 1.0;
                folds_run += 1.0 / fps as f32;
                report.seen.folds_longest_s = report.seen.folds_longest_s.max(folds_run);
            } else {
                folds_run = 0.0;
            }
            let above = look.share_above_floor();
            report.seen.worst_above_floor = report.seen.worst_above_floor.max(above * 100.0);
            if above > LIMIT {
                over_above += 1;
                let long = (time - *above_since.get_or_insert(time)) as f32 + 1.0 / fps as f32;
                report.seen.longest_above_floor_s = report.seen.longest_above_floor_s.max(long);
            } else {
                above_since = None;
            }
            report.seen.spot = report.seen.spot.max(look.spot);
            for (all, own) in report.seen.sorts.iter_mut().zip(look.sorts) {
                all.iter_mut().zip(own).for_each(|(a, b)| *a += b as f32);
            }
            let [inner, sheets, all, any] = look.layers();
            let layers = &mut report.layers;
            layers.inner = layers.inner.max(inner * 100.0);
            layers.inner_mean += inner * 100.0;
            layers.any_inner = layers.any_inner.max(any * 100.0);
            layers.any_inner_mean += any * 100.0;
            layers.sheets = layers.sheets.max(sheets * 100.0);
            layers.sheets_mean += sheets * 100.0;
            layers.frames += f32::from(all > LIMIT);
            let new_layers = all * 100.0 > layers.all;
            if new_layers {
                (layers.all, layers.time) = (all * 100.0, time as f32);
            }
            let new_seen = share * 100.0 > report.seen.worst;
            if new_seen {
                report.seen.worst = share * 100.0;
                report.seen.time = time as f32;
                report.seen.view = look.view;
                report.seen.what = look.what;
            }
            let lines: Vec<[Vec3; 2]> = (bones.iter())
                .map(|pair| pair.map(|node| frames_of[node].translation))
                .collect();
            let hit = garments
                .meshes
                .iter()
                .zip(&self.moved)
                .any(|(cloth, moved)| {
                    let place = &posed[cloth.mesh];
                    let guide = self.guide_of(cloth.mesh);
                    (moved.iter()).any(|t| {
                        let t = t.map(|k| place[k as usize].0);
                        let (low, high) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                        lines.iter().enumerate().any(|(line, [a, b])| {
                            let near = a.min(*b).cmple(high).all() && a.max(*b).cmpge(low).all();
                            // The straight line of an upper arm may touch the rim where the
                            // sleeve is held.
                            let rim = guide.starts_with("sleeve") && line < 2;
                            let hit =
                                crosses([*a, *b], t).filter(|&at| near && !(rim && at < 0.75));
                            hit.is_some()
                        })
                    })
                });
            if hit {
                pierced += 1;
                if pierced == 1 {
                    report.pierced_time = time as f32;
                }
            }
            // The speed against the pelvis.
            let hip = frames_of[pelvis];
            if let Some((was, old)) = &before {
                for (p, q) in points.iter().zip(was) {
                    let speed =
                        hip.inverse().point(*p).distance(old.inverse().point(*q)) * fps as f32;
                    report.speed = report.speed.max(speed);
                }
            }
            before = Some((points.clone(), hip));
            let drawn = || -> Vec<Vec3> {
                (0..garments.meshes.len())
                    .flat_map(|k| drape.drawn(k).iter().map(|x| x.0))
                    .collect()
            };
            // Whether the cloth still moves after the end.
            if time >= f64::from(length) {
                let done = window
                    .as_ref()
                    .is_none_or(|(since, _)| time - since > 1.0 / 30.0 - 1e-4);
                if done {
                    let now = drawn();
                    if let Some((_, was)) = &window {
                        let far = now
                            .iter()
                            .zip(was)
                            .map(|(a, b)| a.distance(*b))
                            .fold(0.0, f32::max);
                        if far > MOVES {
                            report.rest_s = time as f32 - length;
                        }
                        if time > f64::from(length + rest) - 0.5 {
                            report.shake_mm = report.shake_mm.max(far * 1000.0);
                        }
                    }
                    window = Some((time, now));
                }
            }
            if (time / MARK - (time / MARK).round()).abs() < 1e-6 {
                marks.push(drawn());
            }
            // Pictures.
            let asked = wanted.next_if(|at| time as f32 >= **at - 1e-4).is_some();
            let stretched = report.stretch_time == time as f32 && longest > 0.05;
            if asked
                || (worst
                    && (new_worst[0]
                        || new_worst[1]
                        || stretched
                        || new_fine
                        || new_cape
                        || new_seen
                        || new_fault
                        || new_layers))
            {
                let shot = |label: String, spot: Option<Vec3>| Shot {
                    label,
                    time: time as f32,
                    pieces: self.pieces(&posed),
                    sunk: sunk.clone(),
                    middle: spot.unwrap_or(hip.translation),
                    height: if spot.is_some() { 0.7 } else { 2.3 },
                    seen: None,
                };
                // The worst frame that counts, or the worst frame of all when none counts.
                if worst && (new_fault || new_seen && largest == 0.0) {
                    let picture = self.eyes.picture(&mut paper, &posed, &weapons, from);
                    let what = (fault.as_ref()).map_or(&report.seen.what, |(_, own)| &own.what);
                    worst_shots[5] = Some(Shot {
                        seen: Some(picture),
                        ..shot(format!("seen {:.2}% {what}", share * 100.0), None)
                    });
                }
                if worst && new_layers {
                    let picture = self.eyes.picture(&mut paper, &posed, &weapons, from);
                    worst_shots[6] = Some(Shot {
                        seen: Some(picture),
                        ..shot(format!("layers {:.2}%", report.layers.all), None)
                    });
                }
                if asked {
                    shots.push(shot(
                        format!("{:.2}", time),
                        self.look.map(|node| frames_of[node].translation),
                    ));
                }
                if worst && new_worst[0] {
                    worst_shots[0] = Some(shot(
                        format!("body {:.1} mm", report.body.deepest_mm),
                        Some(spots[0]),
                    ));
                }
                if worst && new_worst[1] {
                    worst_shots[1] = Some(shot(
                        format!("lower {:.1} mm", report.lower.deepest_mm),
                        Some(spots[1]),
                    ));
                }
                if worst && stretched {
                    worst_shots[2] = Some(shot(
                        format!("stretch {:.1}", report.guide_stretch),
                        Some(spots[2]),
                    ));
                }
                if worst && new_cape {
                    worst_shots[4] = Some(shot(
                        format!("cape {:.1}%", report.cape.worst_share * 100.0),
                        Some(spots[4]),
                    ));
                }
                if worst && new_fine {
                    worst_shots[3] = Some(shot(
                        format!("fine stretch {:.0}", fine.most * 100.0),
                        Some(spots[3]),
                    ));
                }
            }
        }
        report.pierced = pierced as f32 / (frames + 1) as f32 * 100.0;
        report.too_high_mm = self.too_high(&wearing, clip, &nodes);
        report.raised = raised.0 as f32 / raised.2.max(1) as f32 * 100.0;
        report.climbs_mm = raised.1 / raised.2.max(1) as f32 * 1000.0;
        let layers = &mut report.layers;
        for sum in [
            &mut layers.inner_mean,
            &mut layers.sheets_mean,
            &mut layers.any_inner_mean,
        ] {
            *sum /= (frames + 1) as f32;
        }
        layers.frames *= 100.0 / (frames + 1) as f32;
        report.seen.end(&mut fault, fps);
        report.seen.mean = (seen_sum / (frames + 1) as f64) as f32 * 100.0;
        report.seen.frames = over as f32 / (frames + 1) as f32 * 100.0;
        report.seen.frames_above_floor = over_above as f32 / (frames + 1) as f32 * 100.0;
        report.seen.second_frames *= 100.0 / (frames + 1) as f32;
        report.seen.belt_frames *= 100.0 / (frames + 1) as f32;
        report.seen.folds_frames *= 100.0 / (frames + 1) as f32;
        for all in report.seen.sorts.iter_mut().flatten() {
            *all /= (frames + 1) as f32;
        }
        report.seen.spot_cm2 = report.seen.spot as f32 * DOT * DOT * 1e4;
        report.guide_stretch_999 = guide.at(0.999) * 100.0;
        report.fine_stretch = fine.most * 100.0;
        report.fine_stretch_999 = fine.at(0.999) * 100.0;
        report.body.share = (shares[0] / (frames + 1) as f64) as f32;
        report.cape.share = (shares[2] / (frames + 1) as f64) as f32;
        report.lower.share = (shares[1] / (frames + 1) as f64) as f32;
        shots.extend(worst_shots.into_iter().flatten());
        (report, marks, shots)
    }

    /// The meshes of a frame, ready to draw.
    fn pieces(&self, posed: &[Vec<(Vec3, Vec3)>]) -> Vec<Piece> {
        let ir = &self.cast.ir;
        (self.skins.iter())
            .map(|skin| {
                let guide = (self.cast.guides.iter())
                    .position(|guide| guide.meshes.iter().any(|own| own.mesh == skin.mesh));
                let colour = match guide {
                    Some(guide) => COLOURS[guide % COLOURS.len()],
                    None if self.suit.contains(&skin.mesh) => [92.0, 92.0, 104.0],
                    None => [214.0, 160.0, 134.0],
                };
                Piece {
                    points: posed[skin.mesh].clone(),
                    triangles: ir.meshes[skin.mesh].indices.as_chunks::<3>().0.to_vec(),
                    colour,
                }
            })
            .collect()
    }

    /// Steps the cloth through the clip several times without any measurement, and tells how
    /// long that took.
    pub fn time(&self, clip: &Clip, fps: u32, runs: usize) -> Costs {
        let least = |a: &mut [f32], b: &[f32]| {
            a.iter_mut().zip(b).for_each(|(a, b)| *a = a.min(*b));
        };
        let mut out: Option<Costs> = None;
        for _ in 0..runs.max(1) {
            let (took, parts) = self.run(clip, fps);
            let [clock, own] = [0, 1].map(|k| took.iter().map(|took| took[k]).collect::<Vec<_>>());
            let all = out.get_or_insert_with(|| Costs {
                clock: clock.clone(),
                runs: Vec::new(),
                parts,
            });
            least(&mut all.clock, &clock);
            least(&mut all.parts, &parts);
            all.runs.push(own);
        }
        out.expect("the clip ran")
    }

    /// The time of each frame by the clock and on the processor, and the sums of the parts.
    fn run(&self, clip: &Clip, fps: u32) -> (Vec<[f32; 2]>, [f32; 5]) {
        let mut wearing = Wearing::new(&self.cast.model);
        let mut hanging = Hanging::default();
        let nodes: Vec<usize> = (0..self.cast.ir.nodes.len()).collect();
        let frames = (clip.length() * fps as f32).ceil() as usize;
        let took = (0..=frames)
            .filter_map(|frame| {
                let time = frame as f32 / fps as f32;
                let locals = clip.pose(&self.cast.ir, time);
                let place = clip.place(time);
                let step = (frame > 0).then_some(1.0 / fps as f32);
                let (_, frames_of) = worlds(self.cast, place, &locals);
                let poses = (frames_of.as_slice(), locals.as_slice());
                let now = (clip.name.as_str(), f64::from(time));
                self.hang(&mut hanging, &mut wearing, poses, now);
                self.between(&mut wearing, clip, step, f64::from(time), &nodes);
                let watch = Watch::start();
                wearing.step(step, (place, Some(0.0), 0.0), &nodes, |n| Some(locals[n]));
                self.lay(&mut hanging, &wearing, place, step);
                let took = watch.stop();
                if frame == 0 {
                    wearing.watch();
                }
                (frame > 0).then_some(took)
            })
            .collect();
        let s = wearing.spent();
        (took, [s.pose, s.skin, s.contacts, s.passes, s.drawing])
    }
}
