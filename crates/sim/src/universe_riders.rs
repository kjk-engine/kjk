//! A craft that crosses into another cell takes along everybody who is attached
//! to it: who sits in its seats, what is docked at its ports, and who sits in
//! that. Either all of them cross or none does.

use std::collections::BTreeMap;

use sim_core::universe::{CellFrame, FrameMotion, RigidXform, frame_and_parents, frame_xform};
use sim_core::{CellId, SimId};
use sim_world::craft::{AttachSlot, Attached, CraftBody};
use sim_world::{Fighting, Id};

use crate::cell_world::CellWorld;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::universe::Universe;
use crate::world::Module;

/// Who is attached to what in one cell.
pub(crate) struct Riders {
    /// By the number of what they are attached to, and there by their own.
    by_parent: BTreeMap<SimId, Vec<(SimId, Option<Seat>)>>,
}

impl Riders {
    pub fn of(cell: &mut CellWorld) -> Self {
        let world = cell.peek();
        let mut all = world.kept::<(&Id, &Attached, Option<&Fighting>)>();
        let mut list: Vec<_> = (all.iter(world))
            // Who has a seat from a distance stays, and then has it no more.
            .filter(|(_, on, _)| !matches!(on.slot, AttachSlot::Remote(_)))
            .map(|(id, on, fighting)| {
                let leader = fighting.and_then(|fighting| fighting.0.mind.leader);
                (on.parent, (id.0, leader))
            })
            .collect();
        list.sort_unstable_by_key(|(parent, (id, _))| (*parent, *id));
        let mut by_parent: BTreeMap<SimId, Vec<_>> = BTreeMap::new();
        for (parent, rider) in list {
            by_parent.entry(parent).or_default().push(rider);
        }
        Self { by_parent }
    }

    /// Everybody who goes where `craft` goes, with the seat that leads each. A
    /// craft comes before those who are attached to it. `craft` itself is not
    /// in the list.
    pub fn with(&self, craft: SimId) -> Vec<(SimId, Option<Seat>)> {
        let mut found: Vec<(SimId, Option<Seat>)> = Vec::new();
        let mut open = vec![craft];
        while let Some(parent) = open.pop() {
            for rider in self.by_parent.get(&parent).into_iter().flatten() {
                let known = rider.0 == craft || found.iter().any(|(id, _)| *id == rider.0);
                if !known {
                    found.push(*rider);
                    open.push(rider.0);
                }
            }
        }
        found
    }
}

/// Whether the place of `cell` follows from that of one of `all`, as the inside
/// of a ship follows from the ship.
pub(crate) fn is_measured_from(
    frames: &BTreeMap<CellId, CellFrame>,
    cell: CellId,
    all: &[SimId],
) -> bool {
    frame_and_parents(frames, cell).any(|frame| match frame.motion {
        FrameMotion::Anchored { entity, .. } => all.contains(&entity),
        FrameMotion::Fixed => false,
    })
}

impl Universe {
    /// Moves `sim_id` into another cell, together with all who are attached to
    /// it. The result is who went, `sim_id` first. It is empty when they cannot
    /// all go.
    pub(crate) fn rehome_with_riders(
        &mut self,
        sim_id: SimId,
        from: CellId,
        to: CellId,
    ) -> Vec<SimId> {
        self.go_with_riders(sim_id, (from, to), None)
    }

    /// The same along `way`, which the opening says that they go through (`Portal::own_way`).
    /// Without one the frames of the two cells say how they go.
    pub(crate) fn go_with_riders(
        &mut self,
        sim_id: SimId,
        (from, to): (CellId, CellId),
        way: Option<RigidXform>,
    ) -> Vec<SimId> {
        let all = self.with_riders(sim_id, from);
        if is_measured_from(self.frames(), to, &all) || !self.all_have_room(&all, (from, to), way) {
            return Vec::new();
        }
        self.rehome_all(all, (from, to), way)
    }

    /// The same for somebody from whom the cell `to` can be measured. That cell then stays
    /// where it is. The result is whether anybody went.
    pub(crate) fn rehome_anchor_too(
        &mut self,
        sim_id: SimId,
        (from, to): (CellId, CellId),
        way: Option<RigidXform>,
    ) -> bool {
        let all = self.with_riders(sim_id, from);
        self.all_have_room(&all, (from, to), way)
            && !self.rehome_all(all, (from, to), way).is_empty()
    }

    fn rehome_all(
        &mut self,
        mut all: Vec<SimId>,
        (from, to): (CellId, CellId),
        way: Option<RigidXform>,
    ) -> Vec<SimId> {
        for (nth, id) in all.iter().enumerate() {
            if !self.rehome_along(*id, (from, to), way) {
                debug_assert!(nth == 0, "{id:?} could go and did not");
                all.truncate(nth);
                break;
            }
        }
        all
    }

    /// Whether [`Self::rehome_with_riders`] moves anybody.
    pub(crate) fn can_go_with_riders(&mut self, sim_id: SimId, from: CellId, to: CellId) -> bool {
        let all = self.with_riders(sim_id, from);
        self.all_can_go(&all, from, to)
    }

    /// `sim_id`, and after it all who are attached to it.
    pub(crate) fn with_riders(&mut self, sim_id: SimId, cell: CellId) -> Vec<SimId> {
        let riders = self
            .cell_mut(cell)
            .map(|cell| Riders::of(cell).with(sim_id));
        let riders = riders.into_iter().flatten().map(|(id, _)| id);
        std::iter::once(sim_id).chain(riders).collect()
    }

    /// Whether each of `all` has a place in the cell `to`. Nobody goes into a
    /// cell that is measured from one of them, such as a ship into its own
    /// inside.
    fn all_can_go(&mut self, all: &[SimId], from: CellId, to: CellId) -> bool {
        !is_measured_from(self.frames(), to, all) && self.all_have_room(all, (from, to), None)
    }

    fn all_have_room(
        &mut self,
        all: &[SimId],
        (from, to): (CellId, CellId),
        way: Option<RigidXform>,
    ) -> bool {
        let Some(way) = way.or_else(|| frame_xform(self.frames(), from, to)) else {
            return false;
        };
        let room = self.cell(to).is_some_and(|cell| {
            let module = cell.sim().world.resource::<Module>();
            module.instances.has_room_for(all)
        });
        if !room {
            return false;
        }
        let Some(cell) = self.cell_mut(from) else {
            return false;
        };
        let world = cell.peek();
        let mut bodies = world.kept::<(&Id, &CraftBody)>();
        (bodies.iter(world)).all(|(id, body)| !all.contains(&id.0) || body.reaches(way))
    }

    /// Whether `sim_id` is attached to something in its cell. It goes where that
    /// goes and nowhere else.
    pub(crate) fn is_attached(&mut self, sim_id: SimId, cell: CellId) -> bool {
        let Some(cell) = self.cell_mut(cell) else {
            return false;
        };
        let world = cell.peek();
        let mut all = world.kept::<(&Id, &Attached)>();
        all.iter(world).any(|(id, _)| id.0 == sim_id)
    }
}
