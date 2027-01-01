//! One body's solvers between frames, stepped on its animated skeleton.

use glam::Vec3;
use loose::drape::{Drape, Prop, Spent};
use loose::{Cloth, Frame, Gusts, Puff, Settings, Solver, Tress};

use crate::model::{KEYS_FAKE, Model};

/// One body's solvers between frames, in play or in a viewer, and the
/// turns of its loose bones from its last step.
pub struct Wearing {
    pub solver: Option<Solver>,
    pub cloth: Option<Cloth>,
    pub tress: Option<Tress>,
    /// The loose cloth of remade garments.
    drape: Option<Drape>,
    /// The body model's number of nodes, which its solvers read. The
    /// tress also reads the head's after them.
    nodes: usize,
    /// The rest frames of the head model's root and nodes, for a body
    /// listed without them.
    head_rest: Vec<Frame>,
    bones: Vec<(usize, Frame)>,
    hoods: Vec<(usize, Frame)>,
    locals: Vec<Frame>,
    /// Each node's frame as the clips pose it, before the solvers.
    clip: Vec<Frame>,
    turns: Vec<(usize, Frame)>,
    substeps: u32,
    reset: bool,
    wind: Vec3,
    gusts: Gusts,
}

impl Wearing {
    pub fn new(model: &Model) -> Wearing {
        Wearing {
            solver: model.solver.clone(),
            cloth: (model.sheet.as_ref())
                .map(|sheet| Cloth::new(sheet.pattern.clone(), sheet.fabric, Settings::default())),
            tress: (model.hair.as_ref()).map(|hair| {
                let mut tress = Tress::new(hair.tresses.clone());
                for (k, lock) in hair.locks.iter().enumerate() {
                    if matches!(lock.drawn, crate::hair::Drawn::Skinned(_)) {
                        tress.leave_to_skin(k);
                    }
                }
                tress
            }),
            drape: (model.garments.as_ref())
                .map(|garments| Drape::new(garments.pattern.clone(), garments.wool)),
            nodes: model.nodes,
            head_rest: (model.hair.as_ref()).map_or(Vec::new(), |hair| hair.head_rest.clone()),
            bones: model.bones.clone(),
            hoods: model.hoods.clone(),
            locals: Vec::new(),
            clip: Vec::new(),
            turns: Vec::new(),
            substeps: 0,
            reset: false,
            wind: Vec3::ZERO,
            gusts: Gusts::default(),
        }
    }

    /// The times at which the loose cloth of remade garments wants the pose of the body
    /// in the next frame (`Drape::ticks`), in seconds before the end of the frame.
    pub fn ticks(&self, seconds: f32) -> Vec<f32> {
        (self.drape.as_ref()).map_or(Vec::new(), |drape| drape.ticks(seconds).collect())
    }

    /// Gives the loose cloth of remade garments the pose of the body `ago` seconds before
    /// the end of the next frame (`Drape::pose_between`). `step` comes after it.
    pub fn pose_between<N: Copy>(
        &mut self,
        ago: f32,
        model: Frame,
        nodes: &[N],
        local: impl Fn(N) -> Option<Frame>,
    ) {
        self.read(nodes, local);
        let body = &self.locals[..self.nodes.min(self.locals.len())];
        if let Some(drape) = &mut self.drape {
            drape.pose_between(ago, model, body);
        }
    }

    /// One step of `seconds` of game time. With `None`, the points go back
    /// to their target pose instead. `model` is the model's place in the
    /// world, `floor` the floor's height, and `risen` how far the body
    /// stepped up or down stairs since the last step (metres,
    /// `loose::Cloth::rise`). `nodes` are the body's nodes,
    /// such as their entities in play, and `local` reads one's animated
    /// frame. The turns (`turns`) name each node by its place in `nodes`.
    ///
    /// The clips still key the bones the solvers move. Nearly all of those
    /// keys only imitate physics, so the solvers read each moved bone at
    /// its rest frame under its animated parent, which is its target.
    pub fn step<N: Copy>(
        &mut self,
        seconds: Option<f32>,
        (model, floor, risen): (Frame, Option<f32>, f32),
        nodes: &[N],
        local: impl Fn(N) -> Option<Frame>,
    ) {
        self.read(nodes, local);
        self.solve(seconds, (model, floor, risen));
        self.turns.clear();
        let locals = &self.locals;
        self.turns.extend(
            (self.bones.iter())
                .filter(|&&(node, _)| node < nodes.len())
                .filter_map(|&(node, _)| Some((node, *locals.get(node)?))),
        );
    }

    /// Reads the animated frame of each node, and puts the loose bones at rest.
    fn read<N: Copy>(&mut self, nodes: &[N], local: impl Fn(N) -> Option<Frame>) {
        self.locals.clear();
        (self.locals).extend(
            nodes
                .iter()
                .map(|&node| local(node).unwrap_or(Frame::IDENTITY)),
        );
        let listed = self.locals.len().saturating_sub(self.nodes);
        self.locals.truncate(self.nodes + self.head_rest.len());
        (self.locals).extend(self.head_rest.iter().skip(listed).copied());
        self.clip.clone_from(&self.locals);
        at_rest(&self.bones, &mut self.locals);
        let turned = (self.hoods.iter())
            .filter_map(|&(node, rest)| {
                Some(rest.rotation.angle_between(self.clip.get(node)?.rotation))
            })
            .fold(0.0, f32::max)
            .to_degrees();
        let t =
            ((turned - KEYS_FAKE) / (asset_ja::loose::FLOURISH_TURN - KEYS_FAKE)).clamp(0.0, 1.0);
        let keyed = t * t * (3.0 - 2.0 * t);
        for &(node, rest) in &self.hoods {
            if let (Some(local), Some(clip)) = (self.locals.get_mut(node), self.clip.get(node)) {
                *local = Frame::new(
                    rest.translation.lerp(clip.translation, keyed),
                    rest.rotation.slerp(clip.rotation, keyed),
                );
            }
        }
    }

    /// The area's wind at the body after `seconds` more of game time (metres
    /// per second, game space), eased in over `WIND_EASING`. The area's
    /// gusts change from one whole metre to the next, so a running body
    /// would otherwise meet a new gust about five times a second. With
    /// `None`, as after a reset, the body meets `wind` at once. Every solver
    /// of the body starts the step from the body's gusts, so they meet the
    /// same gusts at the same point. After a hitch longer than the solvers'
    /// longest step, the gusts move on only as far as the solvers did.
    pub fn blow(&mut self, wind: Vec3, seconds: Option<f32>) {
        let eased = match seconds {
            Some(seconds) => self
                .wind
                .lerp(wind, 1.0 - (-seconds.max(0.0) / WIND_EASING).exp()),
            None => wind,
        };
        self.set_wind(eased);
        if let Some(solver) = &mut self.solver {
            solver.set_gusts(self.gusts);
        }
        if let Some(cloth) = &mut self.cloth {
            cloth.set_gusts(self.gusts);
        }
        if let Some(tress) = &mut self.tress {
            tress.set_gusts(self.gusts);
        }
        if let Some(drape) = &mut self.drape {
            drape.set_gusts(self.gusts);
        }
        let longest = (self.solver.as_ref().map(Solver::longest))
            .or(self.cloth.as_ref().map(Cloth::longest))
            .or(self.tress.as_ref().map(Tress::longest))
            .or(self.drape.as_ref().map(Drape::longest))
            .unwrap_or(f32::MAX);
        self.gusts
            .advance(eased, seconds.unwrap_or(0.0).clamp(0.0, longest));
    }

    /// Each node's frame in its parent's after the last step: the body
    /// model's, then the head model's root and nodes when its hair is on
    /// them.
    pub fn locals(&self) -> &[Frame] {
        &self.locals
    }

    /// Each of the body model's nodes' frames in its parent's after the last
    /// step, without the head's.
    pub fn body_locals(&self) -> &[Frame] {
        &self.locals[..self.nodes.min(self.locals.len())]
    }

    /// The wind the body meets now, eased (`blow`).
    pub fn wind(&self) -> Vec3 {
        self.wind
    }

    /// The wind blowing through the world for the next steps (metres per
    /// second, game space), as `loose::Cloth::set_wind`.
    pub fn set_wind(&mut self, wind: Vec3) {
        self.wind = wind;
        if let Some(solver) = &mut self.solver {
            solver.set_wind(wind);
        }
        if let Some(cloth) = &mut self.cloth {
            cloth.set_wind(wind);
        }
        if let Some(tress) = &mut self.tress {
            tress.set_wind(wind);
        }
        if let Some(drape) = &mut self.drape {
            drape.set_wind(wind);
        }
    }

    /// The puffs of air near the body for the next steps (game space), as
    /// `loose::Cloth::set_puffs`.
    pub fn set_puffs(&mut self, puffs: &[Puff]) {
        if let Some(solver) = &mut self.solver {
            solver.set_puffs(puffs);
        }
        if let Some(cloth) = &mut self.cloth {
            cloth.set_puffs(puffs);
        }
        if let Some(tress) = &mut self.tress {
            tress.set_puffs(puffs);
        }
        if let Some(drape) = &mut self.drape {
            drape.set_puffs(puffs);
        }
    }

    /// Steps both solvers on `self.locals`.
    fn solve(&mut self, seconds: Option<f32>, (model, floor, risen): (Frame, Option<f32>, f32)) {
        self.substeps = 0;
        self.reset = false;
        if let Some(solver) = &mut self.solver {
            if seconds.is_none() {
                solver.reset();
            }
            solver.rise(risen);
            let body = &self.locals[..self.nodes.min(self.locals.len())];
            let step = solver.step(seconds.unwrap_or(0.0), model, body, floor);
            self.substeps = step.substeps;
            self.reset = step.reset;
            for &(node, turn) in step.turns {
                if let Some(local) = self.locals.get_mut(node) {
                    local.rotation = turn;
                }
            }
        }
        if let Some(cloth) = &mut self.cloth {
            if seconds.is_none() {
                cloth.reset();
            }
            cloth.rise(risen);
            let body = &self.locals[..self.nodes.min(self.locals.len())];
            let step = cloth.step(seconds.unwrap_or(0.0), model, body, floor);
            self.substeps = self.substeps.max(step.substeps);
            self.reset |= step.reset;
        }
        if let Some(tress) = &mut self.tress {
            if seconds.is_none() {
                tress.reset();
            }
            tress.rise(risen);
            let (substeps, reset) = tress.step(seconds.unwrap_or(0.0), model, &self.locals, floor);
            self.substeps = self.substeps.max(substeps);
            self.reset |= reset;
        }
        if let Some(drape) = &mut self.drape {
            if seconds.is_none() {
                drape.reset();
            }
            drape.rise(risen);
            let body = &self.locals[..self.nodes.min(self.locals.len())];
            let step = drape.step(seconds.unwrap_or(0.0), model, body, floor);
            self.substeps = self.substeps.max(step.substeps);
            self.reset |= step.reset;
        }
    }

    /// The loose cloth of remade garments after the last step. It has the
    /// places and the normals of the drawn points in the world, in the order
    /// of `dressed::ClothMesh::points`.
    pub fn drape(&self) -> Option<&Drape> {
        self.drape.as_ref()
    }

    /// Starts to measure how long each part of the work on the cloth takes.
    pub fn watch(&mut self) {
        if let Some(drape) = &mut self.drape {
            drape.watch(true);
        }
    }

    /// How long each part of the work on the cloth took since `watch`.
    pub fn spent(&self) -> Spent {
        self.drape
            .as_ref()
            .map(Drape::spent)
            .unwrap_or_else(Spent::default)
    }

    /// The weapons and other stiff objects that the loose cloth of remade
    /// garments keeps off.
    pub fn set_props(&mut self, props: &[Prop]) {
        self.set_weapons(props, &[]);
    }

    /// The same with the hilts on the belt in `belt`. A skirt does not feel them, because they
    /// lie on it (`hilt::lift`).
    pub fn set_weapons(&mut self, props: &[Prop], belt: &[Prop]) {
        if let Some(drape) = &mut self.drape {
            drape.set_weapons(props, belt);
        }
    }

    /// Takes the cloth of the same garments on a changed body, as after a
    /// move of a slider. The cloth goes on from where it is.
    pub fn reshape(&mut self, model: &Model) {
        self.nodes = model.nodes;
        match (&mut self.drape, &model.garments) {
            (Some(drape), Some(garments)) => drape.reshape(garments.pattern.clone()),
            (drape, garments) => {
                *drape = (garments.as_ref())
                    .map(|garments| Drape::new(garments.pattern.clone(), garments.wool));
            }
        }
    }

    /// One step as `step`, on `locals` already read, for the replay. The
    /// moved bones of `locals` take their solved frames.
    pub fn step_locals(
        &mut self,
        seconds: Option<f32>,
        ground: (Frame, Option<f32>, f32),
        locals: &mut Vec<Frame>,
    ) {
        std::mem::swap(&mut self.locals, locals);
        at_rest(&self.bones, &mut self.locals);
        self.solve(seconds, ground);
        std::mem::swap(&mut self.locals, locals);
    }

    /// Lets the loose cloth of remade garments go along with the body in the next
    /// step (`Drape::go_along`).
    pub fn go_along(&mut self) {
        if let Some(drape) = &mut self.drape {
            drape.go_along();
        }
    }

    /// How much the next step shows the loose cloth of remade garments, from 0
    /// for the shape that the bones alone give it to 1 for the cloth.
    pub fn set_weight(&mut self, weight: f32) {
        if let Some(drape) = &mut self.drape {
            drape.set_weight(weight);
        }
    }

    /// The sheet's drawn vertices `weight` of the way from the clips' skin
    /// to the cloth, for a body that blends between them.
    ///
    /// The loose cloth of remade garments takes its weight before the step
    /// (`set_weight`).
    pub fn blend_drawn(&mut self, model: Frame, weight: f32) {
        if let Some(cloth) = &mut self.cloth {
            cloth.blend_drawn(model, &self.clip[..self.nodes.min(self.clip.len())], weight);
        }
    }

    /// Each loose bone's node and its new local frame: its solved turn, or
    /// its target when the strand solver does not turn it, and its rest
    /// frame when a sheet carries it.
    pub fn turns(&self) -> &[(usize, Frame)] {
        &self.turns
    }

    pub fn points(&self) -> usize {
        self.solver.as_ref().map_or(0, Solver::len)
            + self.tress.as_ref().map_or(0, Tress::len)
            + self
                .cloth
                .as_ref()
                .map_or(0, |cloth| cloth.pattern().particles())
            + self
                .drape
                .as_ref()
                .map_or(0, |drape| drape.pattern().points())
    }

    pub fn substeps(&self) -> u32 {
        self.substeps
    }

    pub fn reset(&self) -> bool {
        self.reset
    }

    pub fn rate(&self) -> f32 {
        (self.solver.as_ref().map(Solver::rate))
            .or(self.cloth.as_ref().map(Cloth::rate))
            .or(self.tress.as_ref().map(Tress::rate))
            .unwrap_or(FULL_RATE)
    }

    pub fn set_rate(&mut self, rate: f32) {
        if let Some(solver) = &mut self.solver {
            solver.set_rate(rate);
        }
        if let Some(cloth) = &mut self.cloth {
            cloth.set_rate(rate);
        }
        if let Some(tress) = &mut self.tress {
            tress.set_rate(rate);
        }
    }
}

/// Each bone the solver moves, of `bones`, set to its rest frame in
/// `locals`, each node's animated frame in its parent's. The clips still
/// key those bones, and nearly all of their keys only imitate physics.
pub fn at_rest(bones: &[(usize, Frame)], locals: &mut [Frame]) {
    for &(node, rest) in bones {
        if let Some(local) = locals.get_mut(node) {
            *local = rest;
        }
    }
}

/// The solver's full substeps per second (`loose::Settings::rate`).
pub const FULL_RATE: f32 = 240.0;

/// How long a body takes to meet most of a change in the area's wind
/// (seconds, `Wearing::blow`).
const WIND_EASING: f32 = 0.4;
