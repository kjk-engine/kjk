//! The walls of the cells behind the doorways, for the player's camera and for what the player can
//! see.
//!
//! The camera follows a few metres behind the character. After a step through a doorway it is
//! still in the cell that the character left. The walls of that cell stop it there, and those of
//! the shown cell stop it up to the doorway.
//!
//! The things in those cells that move, such as the doors, are moved in the scenes of those cells
//! ([`WallsBehind::scenes`]). The snapshot that says how they are is here too.
//!
//! The player can choose somebody behind a doorway as a target. The line to them goes through this
//! cell up to the opening and through the other cell behind it ([`Sights`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use collision::UNIT;
use sim::{Level, Snapshot};

use crate::active_scenes::{ActiveScenes, CellRenderState, CellSceneEntry, RenderCell};
use crate::behind::People;
use crate::doorways::SeenDoorway;
use crate::sim_host::OwnSeat;

/// The character's drawn place can be this far through a doorway, in metres, while the cell on the
/// other side is the one that is shown. The character is drawn between two ticks.
const THROUGH_M: f32 = 1.5;

/// No object has this number. A line to somebody in another cell ends at nothing of that cell.
const NOTHING: u32 = u32::MAX;

/// The walls behind one doorway.
pub struct BehindDoorway {
    doorway: SeenDoorway,
    level: Level,
    doors: Option<Vec<u8>>,
    snapshot: Arc<Snapshot>,
}

impl BehindDoorway {
    pub fn doorway(&self) -> &SeenDoorway {
        &self.doorway
    }

    /// `at` (metres) of the shown cell, seen from the cell behind the doorway.
    pub fn there_metres(&self, at: Vec3) -> [f32; 3] {
        self.doorway.way.inverse().apply_metres(at.to_array())
    }

    /// The snapshot of that cell for this frame. Its places count from the origin of that cell.
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// The level with the states of its doors.
    pub fn walls(&self) -> (&Level, Option<&[u8]>) {
        (&self.level, self.doors.as_deref())
    }

    /// `at` (units) of the shown cell, seen from the cell behind the doorway.
    pub fn there(&self, at: [f32; 3]) -> [f32; 3] {
        self.doorway.way.inverse().apply_units(at)
    }

    /// `at` (units) of the cell behind the doorway, seen from the shown one.
    pub fn here(&self, at: [f32; 3]) -> [f32; 3] {
        self.doorway.way.apply_units(at)
    }
}

impl BehindDoorway {
    /// Whether nothing solid is between `from` and `to` (metres), which are both behind the
    /// doorway.
    fn is_clear(&self, from: Vec3, to: Vec3) -> bool {
        let [from, to] = [from, to].map(|at| self.there_metres(at));
        sim::target::in_sight_near(&self.level, self.doors.as_deref(), from, to, NOTHING)
    }

    /// Whether the line from `here` in the shown cell to `there` in the other one (metres) goes
    /// through the opening and past everything solid. `walls` are those of the shown cell.
    fn is_seen(&self, walls: (&Level, Option<&[u8]>), here: Vec3, there: Vec3) -> bool {
        if self.doorway.has_passed(here, THROUGH_M) {
            return self.is_clear(here, there);
        }
        let Some(along) = self.doorway.crossing(here, there) else {
            return false;
        };
        let opening = here.lerp(there, along);
        let (level, doors) = walls;
        let (from, to) = (here.to_array(), opening.to_array());
        sim::target::in_sight_near(level, doors, from, to, NOTHING) && self.is_clear(opening, there)
    }
}

/// Finds out whom the player sees, also through a doorway.
#[derive(SystemParam)]
pub struct Sights<'w> {
    seat: Option<Res<'w, OwnSeat>>,
    people: Option<Res<'w, People>>,
    walls: Option<Res<'w, WallsBehind>>,
}

impl Sights<'_> {
    /// The portal behind which `who` is, when that is another cell.
    pub fn portal_of(&self, who: sim::SimId) -> Option<u32> {
        self.people.as_ref()?.0.get(&who).copied()
    }

    /// For a character of the shown cell whose head is at `head` (metres).
    pub fn of<'a>(
        &'a self,
        snapshot: &Snapshot,
        (level, doors): (&'a Level, Option<&'a [u8]>),
        head: [f32; 3],
    ) -> Seeing<'a> {
        let people = self.people.iter().flat_map(|people| &people.0);
        let numbered = |(id, portal): (&sim::SimId, &u32)| {
            Some((sim::target::number(snapshot.get(*id)?)?, *portal))
        };
        let me = (self.seat.as_ref()).and_then(|seat| snapshot.body(seat.0));
        Seeing {
            level,
            doors,
            walls: self.walls.as_deref(),
            came_through: me.and_then(|me| self.portal_of(me.id)),
            people: people.filter_map(numbered).collect(),
            head: Vec3::from_array(head),
        }
    }
}

/// What the player sees from one place ([`Sights`]).
pub struct Seeing<'a> {
    level: &'a Level,
    doors: Option<&'a [u8]>,
    walls: Option<&'a WallsBehind>,
    /// The portal through which the player's character just came. The snapshot is a moment old, and
    /// the character is still in the other cell there.
    came_through: Option<u32>,
    /// The object numbers of those behind a doorway, each with the number of its portal.
    people: BTreeMap<u32, u32>,
    head: Vec3,
}

impl Seeing<'_> {
    /// Whether the line from `from` to `to` (metres) gets to the object `index`.
    pub fn sees(&self, from: [f32; 3], to: [f32; 3], index: u32) -> bool {
        self.elsewhere(from, to, index)
            .unwrap_or_else(|| sim::target::in_sight_near(self.level, self.doors, from, to, index))
    }

    /// The same for a line that begins or ends in another cell. None for one that stays in the
    /// shown cell. The camera can be behind the doorway through which the character just came.
    pub fn elsewhere(&self, from: [f32; 3], to: [f32; 3], index: u32) -> Option<bool> {
        let walls = self.walls.filter(|walls| !walls.0.is_empty());
        let portal = self.people.get(&index);
        if walls.is_none() && portal.is_none() {
            return None;
        }
        let [from, to] = [from, to].map(Vec3::from_array);
        let own = (self.level, self.doors);
        let seer = walls.and_then(|walls| match self.came_through {
            Some(portal) => walls.get(portal),
            None => walls.around(self.head, from),
        });
        match (seer, portal) {
            (None, None) => None,
            (Some(seer), None) => Some(seer.is_seen(own, to, from)),
            (None, Some(portal)) => {
                let behind = walls.and_then(|walls| walls.get(*portal));
                Some(behind.is_some_and(|behind| behind.is_seen(own, from, to)))
            }
            (Some(seer), Some(portal)) => {
                Some(seer.doorway.portal == *portal && seer.is_clear(from, to))
            }
        }
    }
}

/// A line that goes through a doorway.
pub struct Through<'a> {
    /// How far along the line it goes through the opening, from 0 to 1. It is 1 for a line that
    /// begins behind the doorway and stays there.
    pub along: f32,
    /// Whether the line begins behind the doorway.
    pub begins_there: bool,
    pub behind: &'a BehindDoorway,
}

/// The walls behind the open doorways of the shown cell in this frame.
#[derive(Resource, Clone, Default)]
pub struct WallsBehind(Vec<Arc<BehindDoorway>>);

impl WallsBehind {
    /// These are the doorways in this frame, each with the level behind it and its snapshot.
    pub fn show<'a>(
        &mut self,
        doorways: impl IntoIterator<Item = (SeenDoorway, &'a Level, Arc<Snapshot>)>,
    ) {
        let before = std::mem::take(&mut self.0);
        for (doorway, level, snapshot) in doorways {
            // The states of the doors take time in an area with many of them.
            let kept = before.iter().find(|had| {
                had.doorway.cell == doorway.cell && Arc::ptr_eq(&had.snapshot, &snapshot)
            });
            let behind = match kept {
                Some(kept) if kept.doorway == doorway => Arc::clone(kept),
                Some(kept) => Arc::new(BehindDoorway {
                    doorway,
                    level: kept.level.clone(),
                    doors: kept.doors.clone(),
                    snapshot,
                }),
                None => Arc::new(BehindDoorway {
                    doorway,
                    level: level.clone(),
                    doors: level.states_in(&snapshot),
                    snapshot,
                }),
            };
            self.0.push(behind);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Whether the player sees no other cell.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The cell in which the camera at `eye` (metres) is, when that is not the shown one, for a
    /// character with its head at `head`.
    pub fn around(&self, head: Vec3, eye: Vec3) -> Option<&BehindDoorway> {
        self.iter().find(|behind| {
            let doorway = &behind.doorway;
            doorway.crossing(head, eye).is_some()
                || (doorway.has_passed(head, THROUGH_M) && doorway.is_beyond(eye))
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = &BehindDoorway> {
        self.0.iter().map(Arc::as_ref)
    }

    /// The hidden scenes of the cells behind the open doorways, each with the root of the scene.
    /// A view that moves something in the shown scene moves the same things in these. A cell behind
    /// two doorways is there once.
    pub fn scenes<'a>(
        &'a self,
        scenes: &'a ActiveScenes,
    ) -> impl Iterator<Item = (&'a CellSceneEntry, Entity, &'a BehindDoorway)> {
        let is_first = |(at, behind): &(usize, &'a BehindDoorway)| {
            let mut before = self.0[..*at].iter();
            before.all(|other| other.doorway.cell != behind.doorway.cell)
        };
        (self.iter().enumerate())
            .filter(is_first)
            .filter_map(|(_, behind)| {
                let is_it = |(_, entry): &(&RenderCell, &CellSceneEntry)| {
                    entry.sim_cell == Some(behind.doorway.cell)
                        && entry.state == CellRenderState::ResidentHidden
                };
                let (_, entry) = scenes.iter().find(is_it)?;
                Some((entry, entry.root?, behind))
            })
    }

    /// The walls behind the doorway `portal`. None when it is shut.
    pub fn get(&self, portal: u32) -> Option<&BehindDoorway> {
        self.iter().find(|behind| behind.doorway.portal == portal)
    }

    /// The first doorway that the line from `from` to `to` (units) goes through. Somebody who is
    /// drawn a little behind the doorway already is in the other cell. A line from there can come
    /// back through the opening, as the one to a camera behind the character does.
    pub fn through(&self, from: [f32; 3], to: [f32; 3]) -> Option<Through<'_>> {
        let [from, to] = [from, to].map(|at| Vec3::from_array(at) * UNIT);
        // A line that begins behind a doorway goes through that one first.
        let first = |found: &Through<'_>| match found.begins_there {
            true => 0.0,
            false => found.along,
        };
        let lines = self.iter().filter_map(|behind| {
            let doorway = &behind.doorway;
            let begins_there = doorway.has_passed(from, THROUGH_M);
            let along = if begins_there {
                doorway.crossing(to, from).map_or(1.0, |back| 1.0 - back)
            } else {
                doorway.crossing(from, to)?
            };
            Some(Through {
                along,
                begins_there,
                behind,
            })
        });
        lines.min_by(|a, b| first(a).total_cmp(&first(b)))
    }
}
