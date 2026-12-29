//! The ways from one place to every other over a mesh, found in one search.
//! The view's sound goes by them: a sound behind a wall is heard through the
//! doorway that leads to it. A walk uses `NavMesh::route` and not these.
//! Nothing here makes room for a body: a way turns right at a corner.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

use super::{NavMesh, NavProfile, Span, Vec3, distance, flat_length, lerp};

/// A face that is not reached, or that nothing leads into.
const NONE: u32 = u32::MAX;

/// The ways from one place (`NavMesh::ways`).
#[derive(Debug, Clone)]
pub struct Ways {
    from: Vec3,
    /// How long the way to where each face is entered is (mm), or `NONE`,
    /// and from which face.
    faces: Vec<(u32, u32)>,
    /// Where each face is entered.
    at: Vec<Vec3>,
}

impl Ways {
    /// Where they lead from (metres).
    pub fn from(&self) -> Vec3 {
        self.from
    }

    /// How many faces they reach.
    pub fn reached(&self) -> usize {
        self.faces.iter().filter(|(far, _)| *far != NONE).count()
    }
}

impl NavMesh {
    /// The ways from `from` (metres, on the mesh) up to `most` metres long,
    /// past what stands on the floor (`Face::entity`) where `open` says so.
    /// `None` with no face there.
    pub fn ways(&self, from: Vec3, most: f32, open: &dyn Fn(u32) -> bool) -> Option<Ways> {
        let start = self.locate_profile(from, 1.0, 0.5, NavProfile::Walkmesh)?;
        let millimetres = |metres: f32| (metres * 1000.0).round_ties_even() as u32;
        let most = millimetres(most);
        let mut ways = Ways {
            from,
            faces: vec![(NONE, NONE); self.faces.len()],
            at: vec![from; self.faces.len()],
        };
        ways.faces[start as usize].0 = 0;
        let mut next = BinaryHeap::from([Reverse((0, start))]);
        while let Some(Reverse((far, face))) = next.pop() {
            if far > ways.faces[face as usize].0 {
                continue;
            }
            let here = ways.at[face as usize];
            for portal in &self.faces[face as usize].portals {
                let to = portal.to as usize;
                if self.faces[to].entity.is_some_and(|entity| !open(entity)) {
                    continue;
                }
                let entered = lerp(portal.a, portal.b, 0.5);
                let far = far + millimetres(distance(here, entered));
                if far < ways.faces[to].0 && far <= most {
                    ways.faces[to] = (far, face);
                    ways.at[to] = entered;
                    next.push(Reverse((far, portal.to)));
                }
            }
        }
        Some(ways)
    }

    /// The corners of the way to `to` (metres, on the mesh), pulled tight,
    /// with `to` itself last. `None` where `ways` do not reach.
    pub fn way(&self, ways: &Ways, to: Vec3) -> Option<Vec<Vec3>> {
        let goal = self.locate_profile(to, 1.0, 0.5, NavProfile::Walkmesh)?;
        if ways.faces.get(goal as usize)?.0 == NONE {
            return None;
        }
        let mut faces = vec![goal];
        loop {
            let (_, from) = ways.faces[*faces.last()? as usize];
            if from == NONE {
                break;
            }
            faces.push(from);
        }
        faces.reverse();
        Some(self.pull_profile(ways.from, to, &faces, 0.0, NavProfile::Walkmesh))
    }

    /// The faces within `reach` metres of `at`, seen from above, that `ways`
    /// reach: how long the way to the middle of each is, about, and that middle
    /// (metres).
    pub fn reached_near(&self, ways: &Ways, at: Vec3, reach: f32) -> Vec<(f32, Vec3)> {
        let near: BTreeSet<u32> = self.grid.in_span(Span::round(at, at, reach)).collect();
        near.into_iter()
            .filter_map(|face| {
                let middle = self.faces.get(face as usize)?.centre;
                let long = self.way_length(ways, face as usize)?;
                (flat_length(middle, at) <= reach).then_some((long, middle))
            })
            .collect()
    }

    /// The middles of the faces within `reach` metres of `at`, seen from above.
    pub fn middles_near(&self, at: Vec3, reach: f32) -> Vec<Vec3> {
        let near: BTreeSet<u32> = self.grid.in_span(Span::round(at, at, reach)).collect();
        (near.into_iter())
            .filter_map(|face| Some(self.faces.get(face as usize)?.centre))
            .filter(|middle| flat_length(*middle, at) <= reach)
            .collect()
    }

    /// How long the way to the middle of `face` is, about (metres).
    pub fn way_length(&self, ways: &Ways, face: usize) -> Option<f32> {
        let (far, _) = *ways.faces.get(face)?;
        (far != NONE)
            .then(|| far as f32 / 1000.0 + distance(ways.at[face], self.faces[face].centre))
    }
}
