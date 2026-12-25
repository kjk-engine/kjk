//! The clothes of a dressed body as they are posed in one frame (`Clothes`).
//!
//! Only the outermost points on one part of the body are kept, a few hundred of
//! them. Each point moves with up to four nodes, as the skin does. The weapons
//! on the back (`super::Follow`) and the hilts on the belt (`super::StandOff`)
//! are kept outside of them.

use bevy::prelude::*;

use crate::hilt_stow::Bound;

/// The nodes that move one part of the body, with every node above them, are at
/// most this many. A body with more keeps its weapons at the laid place.
const MOST_NODES: usize = 32;

/// A node of the list of some `Clothes`: which node of the body it is, and where
/// in the list its parent stands. Parents come first.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Link {
    node: usize,
    parent: Option<usize>,
}

/// A part of the body, in the space of its map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Part {
    /// The way out of the body, and the way across it. The third way is up.
    pub out: Vec3,
    pub across: Vec3,
    /// How far the part reaches to both sides, down and up, in metres.
    pub size: (f32, f32, f32),
    /// The side of the cells that thin out the points, in metres. The outermost
    /// point of each cell stays.
    pub cell: f32,
    /// Below the first height, points all around the body are kept too, one for
    /// each cube with sides of the second length, in metres. The legs turn so far
    /// against the trunk that their sides and their soles can come out behind it.
    pub around: Option<(f32, f32)>,
}

/// The outermost points of the clothes on a part of the body, and the nodes that
/// move them.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Clothes {
    links: Vec<Link>,
    /// Where the node that carries the weapon stands in `links`.
    on: usize,
    /// Takes the space of that node into the space of the map.
    pub into: Mat4,
    pub out: Vec3,
    pub across: Vec3,
    /// Each point in the rest pose, and what moves it. The nodes are places in
    /// `links`.
    pub points: Vec<(Vec3, Bound)>,
}

impl Clothes {
    /// `points` are the points of the clothes in the space of the model. None
    /// when too many nodes move them.
    pub fn new(
        parents: &[Option<usize>],
        points: &[(Vec3, Bound)],
        on: usize,
        (to_map, into): (Mat4, Mat4),
        part: Part,
    ) -> Option<Self> {
        let (out, across, (side, down, up)) = (part.out, part.across, part.size);
        let mut outermost = std::collections::BTreeMap::<(bool, [i32; 3]), (Vec3, Bound)>::new();
        for &(at, bound) in points {
            let at = to_map.transform_point3(at);
            let beside = at.dot(across);
            if beside.abs() > side || at.z < -down || at.z > up {
                continue;
            }
            let far = at.dot(out);
            let cell = (far > 0.0).then_some((false, [beside, at.z, 0.0], part.cell));
            let cube = (part.around).filter(|(below, _)| at.z < *below);
            let cube = cube.map(|(_, cube)| (true, [beside, at.z, far], cube));
            for (is_cube, place, size) in [cell, cube].into_iter().flatten() {
                let place = place.map(|x| (x / size).floor() as i32);
                let most = outermost.entry((is_cube, place)).or_insert((at, bound));
                if far > most.0.dot(out) {
                    *most = (at, bound);
                }
            }
        }
        let mut points: Vec<(Vec3, Bound)> = outermost.into_values().collect();
        // The nodes that move them, and every node above.
        let mut used = vec![false; parents.len()];
        let moving = (points.iter()).flat_map(|(_, bound)| bound.by);
        let moving = moving.filter(|(_, share, _)| *share > 0.0).map(|x| x.0);
        for node in moving.chain([on]) {
            let mut at = Some(node);
            while let Some(node) = at.filter(|&node| !used[node]) {
                used[node] = true;
                at = parents[node];
            }
        }
        let nodes: Vec<usize> = (0..parents.len()).filter(|&node| used[node]).collect();
        if nodes.len() > MOST_NODES {
            return None;
        }
        let place = |node: usize| nodes.iter().position(|&other| other == node);
        for (_, bound) in &mut points {
            for (node, share, _) in &mut bound.by {
                *node = if *share > 0.0 { place(*node)? } else { 0 };
            }
        }
        let links = (nodes.iter())
            .map(|&node| Link {
                node,
                parent: parents[node].and_then(place),
            })
            .collect();
        Some(Self {
            links,
            on: place(on)?,
            into,
            out,
            across,
            points,
        })
    }
}

/// The body's own entities for the nodes of some `Clothes`.
#[derive(Debug, Clone, Copy)]
pub struct ClothesMount {
    pub(super) clothes: &'static Clothes,
    entities: [Entity; MOST_NODES],
}

impl ClothesMount {
    /// The mount on a body whose nodes are `nodes`, by the numbers of the model.
    pub(super) fn of(clothes: &'static Clothes, nodes: &[Entity]) -> Option<Self> {
        let mut entities = [Entity::PLACEHOLDER; MOST_NODES];
        for (link, entity) in clothes.links.iter().zip(&mut entities) {
            *entity = *nodes.get(link.node)?;
        }
        Some(Self { clothes, entities })
    }

    /// Where the points `near` of the clothes are now, in the space of the map,
    /// with the body posed as `local` says. `local` gives the place under its
    /// parent for a node, by its entity and its number in the model. None when a
    /// node is gone.
    pub(super) fn posed<'a>(
        &self,
        near: &'a [u16],
        local: impl Fn(Entity, usize) -> Option<Transform>,
    ) -> Option<impl Iterator<Item = Vec3> + 'a> {
        let clothes = self.clothes;
        let mut worlds = [Mat4::IDENTITY; MOST_NODES];
        for (at, link) in clothes.links.iter().enumerate() {
            let own = local(self.entities[at], link.node)?.to_matrix();
            worlds[at] = link.parent.map_or(own, |parent| worlds[parent] * own);
        }
        let to_map = clothes.into * worlds[clothes.on].inverse();
        for world in &mut worlds[..clothes.links.len()] {
            *world = to_map * *world;
        }
        Some(near.iter().map(move |&near| {
            let (_, bound) = &clothes.points[usize::from(near)];
            (bound.by.iter())
                .filter(|(_, share, _)| *share > 0.0)
                .map(|(node, share, at)| worlds[*node].transform_point3(*at) * *share)
                .sum()
        }))
    }
}
