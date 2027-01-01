//! The loose cloth of the clothes in motion: skirts, coat tails, capes and
//! wide sleeves. `loose_wear` holds the simulation. This file gives it the
//! dressed body, moves it once a frame after the bones have their places, and
//! writes the points into the meshes that the window draws.
//!
//! A script controls the time with `character cloth step <seconds>`. The
//! cloth then keeps its shape until the next step. It follows the bones like
//! any other part of the clothes, also when the clip goes on. In a step the
//! body moves evenly from the pose of the last step to the present one while
//! the cloth moves.
//!
//! A picture of a paused clip shows cloth at rest. The cloth is laid out for
//! the pose before the picture is taken, so the same pose always gives the
//! same picture.

use std::time::Instant;

use asset_odyssey::model::ModelIr;
use bevy::math::{Affine3A, Mat4, Quat, Vec3, Vec3A};
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use character_gen::cloth::{WornGuide, shape_guides};
use character_gen::dressing::{self, to_mat4};
use console::Pictures;
use kjk_game::scene::{PrimaryScene, game_to_bevy};
use kjk_game::viewer::LoadedScene;
use loose::Frame;
use loose::drape::Prop;
use loose_wear::dressed::BodySurface;
use loose_wear::{Model, Wearing};

use super::bank::Bank;
use super::clothes::Dressed;
use super::live::Standing;
use super::{Creator, commands};
use crate::character::CharacterState;
use crate::state::EditorState;

/// The longest part of a step that the body's movement is cut into, in
/// seconds.
const PIECE: f32 = 1.0 / 30.0;

/// The longest step that a command may ask for, in seconds.
const MOST_STEP: f32 = 10.0;

/// How long cloth gets to come to rest after it was laid out for a pose, in
/// seconds.
const REST: f32 = 2.0;

/// An edge of the guide that is this much longer than at rest is drawn red.
const TIGHT: f32 = 0.05;

/// How the simulation runs. These choices stay when the character is spawned
/// again.
#[derive(Debug, Default)]
pub(super) struct Control {
    off: bool,
    /// The cloth moves only with `cloth step`.
    frozen: bool,
    /// The time that a command asked for, in seconds.
    step: Option<f32>,
    reset: bool,
    guide: bool,
    /// How long the last frame took, in milliseconds. The first number is
    /// for the simulation, and the second one for the meshes.
    ms: [f32; 2],
}

impl Control {
    /// Whether a command waits for the next frame. Later commands may change
    /// the pose, so they wait too.
    fn waits(&self) -> bool {
        self.step.is_some() || self.reset
    }
}

/// The pose of a step.
#[derive(Debug, Clone, PartialEq)]
struct Pose {
    /// The place of the model in the space of the game.
    model: Frame,
    /// The place of each node in the space of its parent.
    locals: Vec<Frame>,
}

/// The loose cloth of the clothes that the character wears.
pub(super) struct Loose {
    guides: Vec<WornGuide>,
    surface: BodySurface,
    model: Option<Model>,
    wearing: Option<Wearing>,
    /// The pose of the last step.
    pose: Option<Pose>,
    /// The cloth was laid out for the pose and the shape of this moment.
    laid: bool,
    /// The window shows the cloth away from its place at rest.
    away: bool,
    /// The drawn meshes do not have the cloth of the last step yet.
    unwritten: bool,
    /// How long the last change of the shape took, in milliseconds.
    shape_ms: f32,
    /// The weapons and other objects on the body must be found again.
    stale_props: bool,
}

impl Loose {
    /// Finds the loose cloth of a dressed body. This must come before the
    /// sliders and before any triangle is hidden. None when the clothes have
    /// no loose cloth.
    pub(super) fn of(ir: &ModelIr, dressed: &mut Dressed) -> Result<Option<Self>, String> {
        let guides = std::mem::take(&mut dressed.guides);
        if guides.is_empty() {
            return Ok(None);
        }
        let worn: Vec<_> = dressed.outfits.iter().map(|(_, at)| at.clone()).collect();
        let surface = BodySurface::of(ir, &worn, &guides)
            .map_err(|why| format!("The clothes have no loose cloth, because {why}."))?;
        Ok(Some(Self {
            guides,
            surface,
            model: None,
            wearing: None,
            pose: None,
            laid: false,
            away: false,
            unwritten: true,
            shape_ms: 0.0,
            stale_props: true,
        }))
    }

    /// Fits the cloth to the body as the sliders have it now. Cloth that is
    /// in motion goes on from where it is.
    pub(super) fn shape(&mut self, bank: &Bank, weights: &[f32], ir: &ModelIr) {
        let start = Instant::now();
        let weight = |name: &str| bank.channels.get(name).map_or(0.0, |&at| weights[at]);
        shape_guides(&mut self.guides, weight);
        self.model = Model::dressed(ir, &self.guides, &self.surface);
        match (&mut self.wearing, &self.model) {
            (Some(wearing), Some(model)) => wearing.reshape(model),
            (wearing, model) => *wearing = model.as_ref().map(Wearing::new),
        }
        self.laid = false;
        self.unwritten = true;
        self.stale_props = true;
        self.shape_ms = start.elapsed().as_secs_f32() * 1000.0;
    }

    /// Moves the cloth for `seconds`, while the body goes from its last pose
    /// to `now`.
    fn advance(&mut self, seconds: f32, now: &Pose, floor: f32) {
        let Some(wearing) = &mut self.wearing else {
            return;
        };
        let was = self
            .pose
            .take()
            .filter(|was| was.locals.len() == now.locals.len());
        let was = was.unwrap_or_else(|| now.clone());
        let pieces = (seconds / PIECE).ceil().max(1.0);
        let nodes: Vec<usize> = (0..now.locals.len()).collect();
        for piece in 1..=pieces as u32 {
            let t = piece as f32 / pieces;
            let ground = (between(was.model, now.model, t), Some(floor), 0.0);
            wearing.step(Some(seconds / pieces), ground, &nodes, |node| {
                Some(between(was.locals[node], now.locals[node], t))
            });
        }
        self.pose = Some(now.clone());
    }

    /// Lays the cloth out for the pose `now` and waits until it is at rest.
    fn lay(&mut self, now: &Pose, floor: f32) {
        let Some(wearing) = &mut self.wearing else {
            return;
        };
        let nodes: Vec<usize> = (0..now.locals.len()).collect();
        let ground = (now.model, Some(floor), 0.0);
        wearing.step(None, ground, &nodes, |node| Some(now.locals[node]));
        for _ in 0..(REST / PIECE) as u32 {
            if wearing.drape().is_none_or(loose::drape::Drape::asleep) {
                break;
            }
            wearing.step(Some(PIECE), ground, &nodes, |node| Some(now.locals[node]));
        }
        self.pose = Some(now.clone());
        self.laid = true;
    }

    /// Writes the cloth into the meshes that the window draws. A drawn mesh
    /// is moved by its bones, so each point gets the place that its bones
    /// bring to the place of the cloth.
    fn write(
        &self,
        ir: &ModelIr,
        on: &Standing,
        places: &Query<&GlobalTransform>,
        meshes: &mut Assets<Mesh>,
    ) -> Option<()> {
        let garments = self.model.as_ref()?.garments.as_ref()?;
        let drape = self.wearing.as_ref()?.drape()?;
        let space = Affine3A::from_quat(game_to_bevy());
        for (k, cloth) in garments.meshes.iter().enumerate() {
            let Some(Some(drawn)) = on.parts.get(cloth.mesh) else {
                continue;
            };
            let Some(skin) = &ir.meshes[cloth.mesh].skin else {
                continue;
            };
            let moves: Vec<Affine3A> = (skin.joints.iter().zip(&skin.inverse_binds))
                .map(|(joint, bind)| {
                    let place = places.get(*on.nodes.get(*joint)?).ok()?;
                    Some(place.affine() * Affine3A::from_mat4(to_mat4(bind)))
                })
                .collect::<Option<_>>()?;
            // The matrix that takes a place in the game to the place that
            // the drawn mesh must have.
            let back: Vec<Affine3A> = (cloth.points.iter())
                .map(|&point| {
                    let point = point as usize;
                    let ids = skin.vertex_joints.get(point);
                    let Some((ids, weights)) = ids.zip(skin.vertex_weights.get(point)) else {
                        return Affine3A::IDENTITY;
                    };
                    blend(&moves, *ids, *weights).inverse() * space
                })
                .collect();
            let Some(mut mesh) = meshes.get_mut(&drawn.mesh) else {
                continue;
            };
            let shown = drape.drawn(k);
            if let Some(VertexAttributeValues::Float32x3(out)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                && out.len() == cloth.count
            {
                for ((&point, back), (place, _)) in cloth.points.iter().zip(&back).zip(shown) {
                    if let Some(out) = out.get_mut(point as usize) {
                        *out = back.transform_point3(*place).to_array();
                    }
                }
            }
            if let Some(VertexAttributeValues::Float32x3(out)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
                && out.len() == cloth.count
            {
                for ((&point, back), (_, normal)) in cloth.points.iter().zip(&back).zip(shown) {
                    if let Some(out) = out.get_mut(point as usize) {
                        // The window turns a normal with the inverse of the
                        // transposed matrix of its bones.
                        let on_mesh = back.matrix3.inverse().transpose() * Vec3A::from(*normal);
                        *out = on_mesh.normalize_or(Vec3A::Z).to_array();
                    }
                }
            }
        }
        Some(())
    }

    /// Gives the drawn meshes the points of the model again.
    fn put_back(&mut self, ir: &ModelIr, on: &Standing, meshes: &mut Assets<Mesh>) {
        self.away = false;
        self.pose = None;
        let garments = self
            .model
            .as_ref()
            .and_then(|model| model.garments.as_ref());
        for cloth in garments.into_iter().flat_map(|garments| &garments.meshes) {
            let drawn = on.parts.get(cloth.mesh).and_then(Option::as_ref);
            let Some(mut mesh) = drawn.and_then(|drawn| meshes.get_mut(&drawn.mesh)) else {
                continue;
            };
            let own = &ir.meshes[cloth.mesh];
            for (attribute, values) in [
                (Mesh::ATTRIBUTE_POSITION, &own.positions),
                (Mesh::ATTRIBUTE_NORMAL, &own.normals),
            ] {
                if let Some(VertexAttributeValues::Float32x3(out)) = mesh.attribute_mut(attribute)
                    && out.len() == values.len()
                {
                    out.copy_from_slice(values);
                }
            }
        }
    }
}

/// The frame between two others, `t` of the way from the first one.
fn between(a: Frame, b: Frame, t: f32) -> Frame {
    if t >= 1.0 {
        return b;
    }
    Frame::new(
        a.translation.lerp(b.translation, t),
        a.rotation.slerp(b.rotation, t),
    )
}

/// The matrix that moves a point with these bones.
fn blend(moves: &[Affine3A], ids: [u16; 4], weights: [f32; 4]) -> Affine3A {
    let sum: f32 = weights.iter().sum();
    let mut out = Affine3A::ZERO;
    for (id, weight) in ids.into_iter().zip(weights) {
        if weight > 0.0
            && let Some(own) = moves.get(usize::from(id))
        {
            let weight = weight / sum;
            out.matrix3 += own.matrix3 * weight;
            out.translation += own.translation * weight;
        }
    }
    out
}

/// The objects on the slots of the body, as capsules that the cloth keeps
/// off.
fn props(dressed: &Dressed, body: usize, scene: &LoadedScene, ir: &ModelIr) -> Vec<Prop> {
    let find = |name: &str| (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name));
    (dressed.gear.iter())
        .filter_map(|gear| {
            let node = find(dressed.bone_of(gear)?)?;
            let place = dressed.place_of(gear, |_| Mat4::IDENTITY)?;
            let to_node = to_mat4(&ir.nodes[node].world).inverse() * place;
            let own = &scene.models.get(body + gear.after)?.ir;
            let points = dressing::points(own);
            let mut low = Vec3::MAX;
            let mut high = Vec3::MIN;
            for p in points {
                low = low.min(p);
                high = high.max(p);
            }
            if low.x > high.x {
                return None;
            }
            // The capsule lies along the longest side of the object's box.
            let size = high - low;
            let long = (0..3).max_by(|a, b| size[*a].total_cmp(&size[*b]))?;
            let radius = (0..3)
                .filter(|side| *side != long)
                .map(|side| size[side] / 2.0)
                .fold(0.0, f32::max);
            let middle = (low + high) / 2.0;
            let mut along = Vec3::ZERO;
            along[long] = (size[long] / 2.0 - radius).max(0.0);
            Some(Prop {
                node,
                ends: [middle - along, middle + along].map(|p| to_node.transform_point3(p)),
                radius,
            })
        })
        .collect()
}

/// System: moves the loose cloth of the clothes. It runs after the bones and
/// the soft parts have their places for the frame.
#[allow(clippy::too_many_arguments)]
pub(crate) fn move_cloth(
    time: Res<Time>,
    state: Res<EditorState>,
    pictures: Option<Res<Pictures>>,
    mut cs: ResMut<CharacterState>,
    primary: PrimaryScene,
    transforms: Query<&Transform>,
    places: Query<&GlobalTransform>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let cs = &mut *cs;
    let paused = (!cs.clip_playing || cs.clip_speed <= 0.0) && cs.impulse.is_none();
    let creator = &mut cs.creator;
    let control = &mut creator.cloth;
    let parts = (creator.rig.as_mut())
        .and_then(|rig| Some((rig.loose.as_mut()?, rig.parts.as_ref()?, &rig.dressed)));
    let (Some((loose, parts, dressed)), Some(scene)) = (parts, primary.get()) else {
        (control.step, control.reset) = (None, false);
        return;
    };
    let on = &parts.body;
    let Some(ir) = scene.models.get(on.index).map(|placed| &placed.ir) else {
        return;
    };
    if control.off || !cs.physics_enabled {
        (control.step, control.reset) = (None, false);
        if loose.away {
            loose.put_back(ir, on, &mut meshes);
        }
        return;
    }
    let Ok(root) = places.get(on.root()) else {
        return;
    };
    // A model that was spawned in this frame has no place yet.
    if *root == GlobalTransform::IDENTITY {
        return;
    }
    let started = Instant::now();
    let turned = game_to_bevy().inverse();
    let now = Pose {
        model: Frame::new(
            turned * root.translation(),
            (turned * root.rotation()).normalize(),
        ),
        locals: (on.nodes.iter())
            .map(|node| {
                (transforms.get(*node))
                    .map_or(Frame::IDENTITY, |t| Frame::new(t.translation, t.rotation))
            })
            .collect(),
    };
    if std::mem::take(&mut loose.stale_props)
        && let Some(wearing) = &mut loose.wearing
    {
        wearing.set_props(&props(dressed, on.index, scene, ir));
    }
    let floor = cs.at[2];
    let wind = Vec3::new(cs.wind_x, 0.0, 0.0);
    let same = loose.pose.as_ref() == Some(&now);
    loose.laid &= same;
    let seconds = if paused || !cs.clip_playing {
        time.delta_secs()
    } else {
        time.delta_secs() * cs.clip_speed
    };
    // A picture is about to be taken.
    let wanted = !state.pictures_asked.is_empty()
        || pictures.is_some_and(|pictures| pictures.next().is_some());
    let step = control.step.take();
    if let Some(wearing) = &mut loose.wearing {
        wearing.blow(wind, step.or((!control.frozen).then_some(seconds)));
    }
    // Frozen cloth has the shape of its last pose. After a change of the
    // body it can only be written for that same pose.
    let lost = control.frozen && step.is_none() && loose.unwritten && !same;
    if std::mem::take(&mut control.reset) || loose.pose.is_none() || lost {
        loose.lay(&now, floor);
        loose.unwritten = true;
    }
    if let Some(step) = step {
        loose.advance(step, &now, floor);
        loose.unwritten = true;
    } else if !control.frozen && !loose.laid {
        let resting = same
            && (loose.wearing.as_ref())
                .and_then(Wearing::drape)
                .is_some_and(loose::drape::Drape::asleep);
        if wanted && (paused || same) && !resting {
            loose.lay(&now, floor);
        } else {
            loose.advance(seconds, &now, floor);
        }
    }
    control.ms[0] = started.elapsed().as_secs_f32() * 1000.0;
    let started = Instant::now();
    // The points of a drawn mesh follow the bones. Without a step they need
    // no change, and frozen cloth then keeps its shape on a moving body.
    if !control.frozen || std::mem::take(&mut loose.unwritten) {
        loose.away = true;
        loose.write(ir, on, &places, &mut meshes);
    }
    control.ms[1] = started.elapsed().as_secs_f32() * 1000.0;
}

/// System: draws the guide of the cloth, the simple sheet that the
/// simulation moves. An edge turns from blue to red as it is stretched, and
/// a point that the body holds is orange.
pub(crate) fn draw_guide(cs: Res<CharacterState>, mut gizmos: Gizmos) {
    let creator = &cs.creator;
    if !creator.cloth.guide {
        return;
    }
    let drape =
        (creator.rig.as_ref()).and_then(|rig| rig.loose.as_ref()?.wearing.as_ref()?.drape());
    let Some(drape) = drape else { return };
    let space = game_to_bevy();
    let points: Vec<Vec3> = drape.points().map(|p| space * p).collect();
    let pattern = drape.pattern();
    for ([a, b], rest) in pattern.edges() {
        let (a, b) = (points[usize::from(a)], points[usize::from(b)]);
        let tight = ((a.distance(b) / rest - 1.0) / TIGHT).clamp(0.0, 1.0);
        gizmos.line(
            a,
            b,
            Color::srgb(0.1 + 0.9 * tight, 0.7 * (1.0 - tight), 1.0 - tight),
        );
    }
    for (point, held) in points.iter().zip(pattern.held()) {
        if *held > 0.0 {
            gizmos.sphere(
                Isometry3d::new(*point, Quat::IDENTITY),
                0.004,
                Color::srgb(1.0, 0.5, 0.0),
            );
        }
    }
}

impl Creator {
    /// Whether a command moves the cloth in the next frame. The commands
    /// after it wait until it has moved.
    pub(crate) fn cloth_waits(&self) -> bool {
        self.cloth.waits()
    }

    /// Whether the guide of the cloth is drawn. It is drawn over the clothes.
    pub(crate) fn shows_cloth_guide(&self) -> bool {
        self.cloth.guide
    }

    /// The command `character cloth`.
    pub(super) fn cloth_command(&mut self, how: &[&str], enabled: bool) -> Result<String, String> {
        let control = &mut self.cloth;
        match how {
            ["on"] => {
                (control.off, control.frozen) = (false, false);
                control.reset = true;
            }
            ["off"] => control.off = true,
            ["live"] => control.frozen = false,
            ["freeze"] => control.frozen = true,
            ["reset"] => control.reset = true,
            ["step", seconds] => {
                let seconds = commands::number(seconds)?;
                if !(0.0..=MOST_STEP).contains(&seconds) {
                    return Err(format!("A step has 0 to {MOST_STEP} seconds."));
                }
                control.frozen = true;
                control.step = Some(control.step.unwrap_or(0.0) + seconds);
            }
            ["guide", on] => control.guide = commands::toggled(on)?,
            ["status"] => return Ok(self.cloth_status(enabled)),
            _ => return Err(commands::usage("cloth")),
        }
        Ok(format!("cloth {}", how.join(" ")))
    }

    /// The state of the cloth in one line.
    fn cloth_status(&self, enabled: bool) -> String {
        let control = &self.cloth;
        let how = match (control.off, enabled, control.frozen) {
            (true, ..) => "off",
            (_, false, _) => "off, because `physics off` was used",
            (.., true) => "frozen",
            _ => "live",
        };
        let loose = self.rig.as_ref().and_then(|rig| rig.loose.as_ref());
        let drape = loose.and_then(|loose| Some((loose, loose.wearing.as_ref()?.drape()?)));
        let Some((loose, drape)) = drape else {
            return format!("the cloth is {how}; the clothes have no loose cloth");
        };
        let points: Vec<Vec3> = drape.points().collect();
        // The body alone moves an edge between two held points.
        let held = drape.pattern().held();
        let most = (drape.pattern().edges())
            .filter(|([a, b], _)| held[usize::from(*a)] < 1.0 || held[usize::from(*b)] < 1.0)
            .map(|([a, b], rest)| points[usize::from(a)].distance(points[usize::from(b)]) / rest)
            .fold(1.0, f32::max);
        let garments = loose
            .model
            .as_ref()
            .and_then(|model| model.garments.as_ref());
        let fine: usize = (garments.into_iter())
            .flat_map(|garments| &garments.meshes)
            .map(|cloth| cloth.points.len())
            .sum();
        format!(
            "the cloth is {how}; {} guide points move {fine} points; it is {}; the longest edge is \
             stretched by {:.1}%; the last frame took {:.2} ms for the movement and {:.2} ms for \
             the meshes; the last change of the shape took {:.1} ms",
            points.len(),
            if loose.laid || drape.asleep() {
                "at rest"
            } else {
                "in motion"
            },
            (most - 1.0) * 100.0,
            control.ms[0],
            control.ms[1],
            loose.shape_ms
        )
    }
}
