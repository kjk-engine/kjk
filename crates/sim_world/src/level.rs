//! Read-only combat view of the active level (`CombatLevel`).
//!
//! `Level` itself stays in `sim`. At world creation and restore time, `sim`
//! inserts a `CombatLevel` resource holding cheap `Arc` clones of collision
//! geometry, `AnimTable`, `NavMesh`, placements, `Repute`, `TrapRow`s,
//! `ModStyles`/`StyleUnlocks`, and precomputed impact-script spell rows so
//! combat stages below `sim` never depend on `Level` or `script::Library`.

use crate::math::DetFloat as _;
use std::collections::BTreeSet;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use collision::nav::NavMesh;
use collision::{CollisionWorld, Contents, Extents, UNIT};

use crate::combat::balance::Balance;
use crate::combat::damage::FriendlyFire;
use crate::combat::passive::Game;
use crate::combat::rounds::Table as RoundsTable;
use crate::math::{Vec3, scale};
use crate::motion::AnimTable;
use crate::object::{Object, ObjectData, ObjectKind, ObjectState, Repute, TrapRow};
use crate::saber::styles::{Bound, StyleUnlocks};

/// Immutable `Arc`-backed view of the level's data read by combat stages.
#[derive(Resource, Clone)]
pub struct CombatLevel {
    pub collision: Arc<dyn CollisionWorld + Send + Sync>,
    pub anims: Arc<AnimTable>,
    pub nav: Option<Arc<NavMesh>>,
    pub placed: Arc<[Arc<ObjectData>]>,
    pub friendly_fire: FriendlyFire,
    pub game: Game,
    pub repute: Option<Repute>,
    pub traps: Arc<[TrapRow]>,
    pub styles: Arc<[Bound]>,
    pub style_unlocks: Arc<StyleUnlocks>,
    pub impact_spells: Arc<BTreeSet<u16>>,
    pub force_items: Arc<[(u8, u8)]>,
    pub force_costs: Arc<[u16]>,
    pub rounds: Option<Arc<RoundsTable>>,
    pub balance: Arc<[Balance]>,
}

impl CombatLevel {
    /// The collision's entity states for `objects`, in the level's order, when
    /// the collision is a built level. Matches `sim::Level::states` bit-for-bit.
    pub fn states<'a>(
        &self,
        objects: impl Iterator<Item = (u32, &'a ObjectState)>,
    ) -> Option<Vec<u8>> {
        let level = self.collision.level()?;
        let mut states = vec![collision::GONE; level.entities().count()];
        for (index, object) in objects {
            let Some(slot) = level.slot(index) else {
                continue;
            };
            let placed = self.placed.get(index as usize);
            let placeable = placed.is_some_and(|facts| facts.kind == ObjectKind::Placeable);
            let blocking =
                !placeable && object.blocking_opening(placed.map_or(0, |facts| facts.open_ms));
            states[slot] = match object.state {
                collision::GONE => collision::GONE,
                _ if placeable || blocking => 0,
                state => state,
            };
        }
        Some(states)
    }

    /// Convenience wrapper over [`Self::states`] for an iterator of `&Object`.
    #[inline]
    pub fn door_states<'a>(&self, objects: impl Iterator<Item = &'a Object>) -> Option<Vec<u8>> {
        self.states(objects.map(|object| (object.index, &object.state)))
    }

    /// Traces through the collision with `states` for the entities, or the
    /// collision as it is. Matches `sim::Level::with` bit-for-bit.
    #[inline]
    pub fn with<R>(&self, states: Option<&[u8]>, run: impl FnOnce(&dyn CollisionWorld) -> R) -> R {
        match (self.collision.level(), states) {
            (Some(level), Some(states)) => run(&level.with_states(states)),
            _ => run(self.collision.as_ref()),
        }
    }

    /// Whether `spells.2da` row `row` has an impact script in this level's
    /// script library.
    #[inline]
    pub fn has_impact_spell(&self, row: u16) -> bool {
        self.impact_spells.contains(&row)
    }

    /// Returns true when equipped item masks `worn` bar casting spell `row`.
    #[inline]
    pub fn power_barred(&self, row: u16, worn: u8) -> bool {
        self.force_items
            .get(usize::from(row))
            .is_some_and(|&(forbid, require)| worn & forbid != 0 || worn & require != require)
    }

    /// Returns the base Force point cost for spell `row`, if present.
    #[inline]
    pub fn force_cost(&self, row: u16) -> Option<u16> {
        self.force_costs.get(usize::from(row)).copied()
    }

    /// Returns the TSL enemy autobalance scaling row for `set` (non-zero index).
    #[inline]
    pub fn balance(&self, set: u8) -> Option<Balance> {
        (set != 0)
            .then(|| self.balance.get(usize::from(set)).copied())
            .flatten()
    }

    /// Traces a point ray in metres through solid geometry with `states`.
    #[inline]
    pub fn line(&self, states: Option<&[u8]>, from: Vec3, to: Vec3) -> collision::Trace {
        self.with(states, |world| {
            world.trace(from, to, &Extents::POINT, Contents::SOLID)
        })
    }

    /// Returns true when the line between `from` and `to` (JA units) is unobstructed.
    #[inline]
    pub fn sees(&self, states: Option<&[u8]>, from: Vec3, to: Vec3) -> bool {
        let trace = self.line(states, scale(from, UNIT), scale(to, UNIT));
        !trace.all_solid && !trace.start_solid && trace.fraction >= 1.0
    }

    /// A trap's middle on this level's floor (metres): `trap_centre`, lifted
    /// onto the walkable mesh and solid floor geometry when a placed trigger's
    /// outline sits slightly beneath it so its `shot_box` never hides under
    /// collision.
    pub fn floor_middle(&self, geometry: &[[f32; 3]], position: [f32; 3]) -> [f32; 3] {
        let mut middle = trap_centre(geometry, position);
        if let Some(floor) = self
            .nav
            .as_ref()
            .and_then(|nav| nav.height(middle, 1.0, 1.0))
        {
            middle[2] = middle[2].fmax(floor);
        }
        let top = [middle[0], middle[1], middle[2] + 1.0].map(|m| m / UNIT);
        let bottom = [middle[0], middle[1], middle[2] - 1.0].map(|m| m / UNIT);
        let solid = self.with(None, |world| {
            world.trace(top, bottom, &Extents::POINT, Contents::SOLID)
        });
        if solid.fraction < 1.0 && !solid.start_solid {
            middle[2] = middle[2].fmax(solid.end[2] * UNIT);
        }
        middle
    }
}

/// A trap's middle (metres): its outline's mean, relative to `position`;
/// `position` for one without an outline (a laid mine).
pub fn trap_centre(geometry: &[[f32; 3]], position: [f32; 3]) -> [f32; 3] {
    if geometry.is_empty() {
        return position;
    }
    let n = geometry.len() as f32;
    let mut sum = [0.0f32; 3];
    for point in geometry {
        for (total, value) in sum.iter_mut().zip(point) {
            *total += value;
        }
    }
    std::array::from_fn(|axis| position[axis] + sum[axis] / n)
}
