//! The doorways through which the player sees another cell.
//!
//! A cell is drawn as a whole when the player's character is in it. The rooms of a ship that is
//! docked and the area behind the port of a station are other cells. While a doorway leads into
//! one of them, the player sees that part of it which is behind the opening.
//!
//! The three parts of this meet here.
//!
//! - The session says in each frame which doorways there are ([`SeenDoorways`]). It knows them
//!   from the portals and the frames that the host told.
//! - The renderer draws the scene of the cell behind a doorway at the place that
//!   [`SeenDoorway::way`] gives. It leaves out every point that the camera does not see through
//!   the opening. So the other cell can be larger than the hull around it, and it is seen neither
//!   beside the doorway nor through a window.
//!   The shown cell can have walls, doors and people behind the opening too, because an area of the
//!   game goes on there. They are left out where the camera sees them through the opening.
//! - Whatever else is drawn for that cell has [`Behind`], such as its people, their weapons and
//!   their shots. The renderer cuts it in the same way.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bevy::math::Affine3A;
use bevy::prelude::*;
use sim::{CellId, Opening, RigidXform};

/// A doorway from the shown cell into another one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeenDoorway {
    /// The number of its portal. It stays the same as long as the doorway is there.
    pub portal: u32,
    /// The cell behind it.
    pub cell: CellId,
    /// The way from the places of that cell to those of the shown one.
    pub way: RigidXform,
    /// The way from the opening to the shown cell, in metres of the game (+Z is up). The origin
    /// is the middle of the opening. The first axis goes through the doorway into the other
    /// cell, the second one goes to the side, and the third one goes up.
    pub at: Affine3A,
    /// Half the width and half the height of the opening, in metres.
    pub half: Vec2,
}

/// `way` in metres of the game.
pub fn affine(way: RigidXform) -> Affine3A {
    let turn = way.rotation().unit().map(|part| part as f32);
    Affine3A::from_rotation_translation(
        Quat::from_array(turn).normalize(),
        Vec3::from_array(way.apply_metres([0.0; 3])),
    )
}

impl SeenDoorway {
    /// The same doorway, as somebody in the cell behind it sees it. The other side is `cell`.
    pub fn from_behind(&self, cell: CellId) -> SeenDoorway {
        let way = self.way.inverse();
        let half_turn = Affine3A::from_rotation_z(std::f32::consts::PI);
        SeenDoorway {
            portal: self.portal,
            cell,
            way,
            at: affine(way) * self.at * half_turn,
            half: self.half,
        }
    }

    /// How far along the way from `from` to `to` (metres) the line goes through the opening into
    /// the other cell, from 0 to 1.
    pub fn crossing(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let opening = self.at.inverse();
        let [from, to] = [from, to].map(|at| opening.transform_point3(at));
        if from.x > 0.0 || to.x <= 0.0 {
            return None;
        }
        let along = -from.x / (to.x - from.x);
        let at = from.lerp(to, along);
        self.is_inside(at.yz()).then_some(along)
    }

    /// Whether `at` (metres) is behind the opening and no further than `most` metres away from it.
    pub fn has_passed(&self, at: Vec3, most: f32) -> bool {
        let at = self.at.inverse().transform_point3(at);
        at.x > 0.0 && at.x <= most && self.is_inside(at.yz())
    }

    /// Whether `at` (metres) is on the other side of the plane of the opening.
    pub fn is_beyond(&self, at: Vec3) -> bool {
        self.at.inverse().transform_point3(at).x > 0.0
    }

    /// The place in the opening (metres) that is nearest to the straight line from `from` in the
    /// shown cell to `to` in the other one, and how far beside the opening that line goes through
    /// its plane.
    pub fn nearest_in_opening(&self, from: Vec3, to: Vec3) -> (Vec3, f32) {
        let opening = self.at.inverse();
        let [from, to] = [from, to].map(|at| opening.transform_point3(at));
        let long = to.x - from.x;
        let along = if long > f32::EPSILON {
            (-from.x / long).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let line = from.lerp(to, along).yz();
        let inside = line.clamp(-self.half, self.half);
        let at = self.at.transform_point3(Vec3::new(0.0, inside.x, inside.y));
        (at, line.distance(inside))
    }

    /// Whether a place in the plane of the opening is in the opening.
    fn is_inside(&self, at: Vec2) -> bool {
        at.abs().cmple(self.half).all()
    }
}

/// The doorways of the shown cell in this frame, by rising number of their portals. Only those
/// are here through which somebody can look now. A door that is shut is not among them.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct SeenDoorways(pub Vec<SeenDoorway>);

impl From<&Opening> for SeenDoorway {
    fn from(opening: &Opening) -> SeenDoorway {
        let rot = opening.at.rotation().unit().map(|part| part as f32);
        let middle = Vec3::from_array(opening.at.apply_metres([0.0; 3]));
        SeenDoorway {
            portal: opening.portal,
            cell: opening.cell,
            way: opening.way,
            at: Affine3A::from_rotation_translation(Quat::from_array(rot).normalize(), middle),
            half: Vec2::from_array(opening.half),
        }
    }
}

/// Puts the doorways of the session in this frame into the two lists.
pub(crate) fn show(
    (seen, open): (&mut SeenDoorways, &[Opening]),
    (closed, shut): (&mut ShutDoorways, &[Opening]),
) {
    for (all, openings) in [(&mut seen.0, open), (&mut closed.0, shut)] {
        all.clear();
        all.extend(openings.iter().map(SeenDoorway::from));
    }
}

impl SeenDoorways {
    /// The doorway with the number `portal`.
    pub fn get(&self, portal: u32) -> Option<&SeenDoorway> {
        self.0.iter().find(|doorway| doorway.portal == portal)
    }
}

/// The numbers of the doorways through which the last picture showed the other cell. The renderer
/// fills this list in each frame (`game_render::doorway_view`). Every other doorway of
/// [`SeenDoorways`] has a shut door in the picture, for example while the scene behind it is still
/// loading. The door is among the open ones while it slides.
///
/// A program without a renderer does not have this resource. All doorways are open there.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawnOpen(pub BTreeSet<u32>);

impl DrawnOpen {
    /// Whether the player could look through the doorway with the number `portal`.
    pub fn contains(&self, portal: u32) -> bool {
        self.0.contains(&portal)
    }
}

/// The doorways of the shown cell whose door is shut while the cell behind it is there. The player
/// sees nothing of that cell and hears it through the door. The session fills this list in the same
/// way as [`SeenDoorways`], and no doorway is in both of them.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ShutDoorways(pub Vec<SeenDoorway>);

/// The player's character went through a doorway, and the cell behind it is the one that is shown
/// from now on. `SceneSwap::step` has it. A view that keeps something of the scene asks there whether
/// it goes on (`SceneSwap::step_since`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// The `SceneSwap::generation` of the scene that was shown until now.
    pub before: u32,
    /// The number of the portal.
    pub portal: u32,
    /// The cell that was shown until now.
    pub from: CellId,
    /// The way from the places of that cell to those of the one that is shown now.
    pub way: RigidXform,
}

impl Step {
    /// Where `at` (metres) of the cell before is in the one that is shown now.
    pub fn place(&self, at: Vec3) -> Vec3 {
        Vec3::from_array(self.way.apply_metres(at.to_array()))
    }

    /// The same for a place in units.
    pub fn place_units(&self, at: Vec3) -> Vec3 {
        Vec3::from_array(self.way.apply_units(at.to_array()))
    }

    /// The direction `along` of the cell before, as it is in the one that is shown now.
    pub fn turn(&self, along: Vec3) -> Vec3 {
        Vec3::from_array(self.way.turn(along.to_array()))
    }
}

/// After a step through a doorway, everybody is drawn by the body that they have in the scene of the
/// cell that is shown now. This list has the entities of the bodies in the scene before, each with
/// the entity in its place. A view that hung something on a body hangs it on the new one.
#[derive(Resource, Debug, Default)]
pub struct Twins {
    /// The `SceneSwap::generation` of the scene that is shown now.
    pub generation: u32,
    nodes: HashMap<Entity, Entity>,
    /// The same for the numbers of the blades in `LiveBlades`.
    blades: BTreeMap<usize, usize>,
}

impl Twins {
    pub fn new(generation: u32) -> Self {
        Self {
            generation,
            ..Self::default()
        }
    }

    /// Adds `new`, which is empty then. Another scene starts another list.
    pub fn take(&mut self, new: &mut Twins) {
        if new.nodes.is_empty() && new.blades.is_empty() {
            return;
        }
        let generation = new.generation;
        let new = std::mem::replace(new, Twins::new(generation));
        if self.generation != generation {
            *self = new;
            return;
        }
        self.nodes.extend(new.nodes);
        self.blades.extend(new.blades);
    }

    /// The entity in the place of `was`.
    pub fn of(&self, was: Entity) -> Option<Entity> {
        self.nodes.get(&was).copied()
    }

    /// The blade in the place of `was`.
    pub fn blade(&self, was: usize) -> Option<usize> {
        self.blades.get(&was).copied()
    }

    /// The entities `is` are in the places of `was`, one for one.
    pub fn pair(
        &mut self,
        was: impl IntoIterator<Item = Entity>,
        is: impl IntoIterator<Item = Entity>,
    ) {
        self.nodes.extend(was.into_iter().zip(is));
    }

    /// The blades `is` are in the places of `was`, one for one.
    pub fn pair_blades(&mut self, was: &[usize], is: &[usize]) {
        self.blades
            .extend(was.iter().copied().zip(is.iter().copied()));
    }
}

/// This mesh has things of the shown cell and of the cells behind its doorways, such as the marks
/// and the sparks of a whole fight. The renderer draws it without a cut.
#[derive(Component, Clone, Copy, Debug)]
pub struct OnBothSides;

/// This entity and all below it are the hulls of ships. The port of a ship is in its hull, so the
/// hull ends in the plane of an opening, and a part of it can stand out there. The renderer leaves
/// it out in the whole opening, and not only behind it.
#[derive(Component, Clone, Copy, Debug)]
pub struct Hulls;

/// This entity belongs to that one without being below it, as a blade belongs to its hilt. It is
/// behind a doorway when that one is.
#[derive(Component, Clone, Copy, Debug)]
pub struct GoesWith(pub Entity);

/// This entity and all below it are drawn only where the camera sees them through the doorway
/// with this number. They are not drawn at all when there is no such doorway any more.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Behind(pub u32);
