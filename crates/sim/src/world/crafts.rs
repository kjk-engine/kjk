//! Crafts in a cell: how they get into a snapshot, back out of one, and into
//! the cell at all. What a craft is stands in [`sim_world::craft`].

use bevy_ecs::prelude::{Allow, Component, Or, With};
use bevy_ecs::query::QueryState;
use bevy_ecs::world::EntityWorldMut;
use sim_core::{CraftPos, DetQuat, InternId, PartInstanceId, SimId};
use sim_world::craft::{
    Attached, CraftBody, CraftMissile, CraftPilot, CraftState, CraftStats, CraftSystems, Helm,
    RigidState, Route, Seats, SpaceObject, Tow,
};
use sim_world::travel::{Charts, Travel};

use super::{Away, Id, Level, NextId, SimWorld};
use crate::snapshot::{EntityState, Kind};

/// A craft that is in a level from the start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelCraft {
    /// The vehicle's record.
    pub vehicle: InternId,
    /// Where its middle is, in metres.
    pub at: [f64; 3],
    /// Where it looks, in degrees to the left of the X axis.
    pub yaw_deg: f32,
    /// The record of the AI pilot who flies it, and the pilot's faction.
    pub pilot: Option<(InternId, u8)>,
    /// It is out of action from the start. In space it breaks up as soon as its record says.
    pub is_wreck: bool,
}

impl LevelCraft {
    pub(super) fn digest(&self, hasher: &mut blake3::Hasher) {
        hasher.update(&self.vehicle.0.to_le_bytes());
        for value in self.at {
            hasher.update(&value.to_le_bytes());
        }
        hasher.update(&self.yaw_deg.to_le_bytes());
        if let Some((pilot, faction)) = self.pilot {
            hasher.update(&pilot.0.to_le_bytes());
            hasher.update(&[faction]);
        }
        if self.is_wreck {
            hasher.update(b"wreck");
        }
    }
}

/// The craft components of an entity. An entity with none of them is no row.
pub(super) type CraftRow = Row<'static>;

type Row<'a> = (
    &'a Id,
    Option<&'a CraftBody>,
    Option<&'a Seats>,
    Option<&'a CraftSystems>,
    Option<&'a CraftStats>,
    Option<&'a Attached>,
    Option<&'a CraftPilot>,
    Option<&'a CraftMissile>,
    Option<&'a Helm>,
    Option<&'a Travel>,
    Option<&'a SpaceObject>,
    Option<&'a Charts>,
    Option<&'a Tow>,
    Option<&'a Route>,
);

pub(super) type HasCraft = (
    Or<(
        With<CraftBody>,
        With<Seats>,
        With<CraftSystems>,
        With<CraftStats>,
        With<Attached>,
        With<CraftPilot>,
        With<CraftMissile>,
        With<Helm>,
        With<Travel>,
        With<SpaceObject>,
        With<Charts>,
        With<Tow>,
        With<Route>,
    )>,
    Allow<Away>,
);

pub(super) type CraftRows = QueryState<CraftRow, HasCraft>;

/// The crafts that a new cell of `level` starts with. A vehicle that the level's
/// catalogue does not have is left out.
fn starts(level: &Level) -> impl Iterator<Item = CraftState> {
    let (catalog, (_, medium)) = (level.vehicles(), level.physics());
    level.crafts().iter().filter_map(move |start| {
        let vehicle = catalog.vehicle(start.vehicle)?;
        let at = CraftPos::from_metres(start.at)?;
        let body = RigidState::at(at, vehicle_api::turned([start.yaw_deg, 0.0, 0.0]));
        let mut craft = catalog.new_craft(vehicle, body, medium, PartInstanceId::default);
        craft.pilot = (start.pilot).map(|(skill, faction)| CraftPilot::new(skill, faction));
        if start.is_wreck {
            super::craft_fleets::wear(vehicle, &mut craft, 0);
            if let Some(systems) = &mut craft.systems {
                systems.spent_ms = 0;
            }
        }
        Some(craft)
    })
}

/// The same with their entities, as an area has them that is entered for the
/// first time.
pub(crate) fn level_crafts(level: &Level, ids: &mut NextId) -> Vec<(EntityState, CraftState)> {
    starts(level)
        .filter_map(|craft| {
            let entity = craft_entity(ids.take()?, &craft.body?);
            Some((entity, craft))
        })
        .collect()
}

/// The craft `id` as an entity of a snapshot.
pub(crate) fn craft_entity(id: SimId, craft: &CraftBody) -> EntityState {
    EntityState {
        id,
        kind: Kind::Craft,
        position: craft.body.pos.metres_f32(),
        velocity: craft.body.vel,
        player: None,
        retarget_ms: 0,
        life_ms: None,
        going: None,
        object: None,
        fighter: None,
        sheet: None,
        missile: None,
    }
}

/// All crafts of the cell and all who ride in one, by rising number.
pub(super) fn listed(
    rows: &mut CraftRows,
    world: &bevy_ecs::world::World,
) -> Vec<(SimId, CraftState)> {
    let mut list: Vec<_> = (rows.iter(world))
        .map(|row| (row.0.0, state_of(row)))
        .collect();
    list.sort_unstable_by_key(|(id, _)| *id);
    list
}

fn state_of(
    (
        _,
        body,
        seats,
        systems,
        stats,
        attached,
        pilot,
        missile,
        helm,
        travel,
        object,
        charts,
        tow,
        route,
    ): Row<'_>,
) -> CraftState {
    CraftState {
        body: body.copied(),
        seats: seats.cloned(),
        systems: systems.cloned(),
        stats: stats.copied(),
        attached: attached.copied(),
        pilot: pilot.copied(),
        missile: missile.copied(),
        helm: helm.copied(),
        travel: travel.copied(),
        object: object.copied(),
        charts: charts.cloned(),
        tow: tow.copied(),
        route: route.cloned(),
    }
}

/// Gives an entity the craft components of `state`, and takes away those that
/// it does not have.
pub(crate) fn put(em: &mut EntityWorldMut<'_>, state: Option<&CraftState>) {
    fn one<T: Component>(em: &mut EntityWorldMut<'_>, value: Option<T>) {
        if let Some(value) = value {
            em.insert(value);
        } else if em.contains::<T>() {
            em.remove::<T>();
        }
    }
    one(em, state.and_then(|state| state.body));
    one(em, state.and_then(|state| state.seats.clone()));
    one(em, state.and_then(|state| state.systems.clone()));
    one(em, state.and_then(|state| state.stats));
    one(em, state.and_then(|state| state.attached));
    one(em, state.and_then(|state| state.pilot));
    one(em, state.and_then(|state| state.missile));
    one(em, state.and_then(|state| state.helm));
    one(em, state.and_then(|state| state.travel));
    one(em, state.and_then(|state| state.object));
    one(em, state.and_then(|state| state.charts.clone()));
    one(em, state.and_then(|state| state.tow));
    one(em, state.and_then(|state| state.route.clone()));
}

/// The craft components of the entity `id` in `list`.
pub(super) fn of(list: &[(SimId, CraftState)], id: SimId) -> Option<&CraftState> {
    let at = list.binary_search_by_key(&id, |(id, _)| *id).ok()?;
    Some(&list[at].1)
}

/// A body for a craft of which only the place is known. A client can get such a
/// craft from a host that keeps the rest to itself.
pub(super) fn bare(position: [f32; 3], velocity: [f32; 3]) -> CraftBody {
    let pos = CraftPos::from_metres(position.map(f64::from)).unwrap_or(CraftPos::ORIGIN);
    let body = RigidState {
        vel: velocity,
        ..RigidState::at(pos, DetQuat::IDENTITY)
    };
    CraftBody::new(InternId::NONE, InternId::NONE, body)
}

impl SimWorld {
    /// Puts a craft into this cell, numbered by the cell. There is none without
    /// a body, because nobody would know where it is, and none when the cell has
    /// no numbers left.
    pub fn spawn_craft(&mut self, state: &CraftState) -> Option<SimId> {
        state.body?;
        let id = self.world.resource_mut::<NextId>().take()?;
        let mut em = self.world.spawn(Id(id));
        put(&mut em, Some(state));
        Some(id)
    }

    /// Puts the crafts of the level into this new world. It is for a level without
    /// a module. A module's crafts come with its other objects
    /// (`install::assemble`).
    pub(super) fn spawn_level_crafts(&mut self) {
        let level = self.world.resource::<super::Static>().0.clone();
        for craft in starts(&level) {
            self.spawn_craft(&craft);
        }
    }

    /// What the cell knows of the craft `id`, or of a character that sits in
    /// one.
    pub fn craft(&mut self, id: SimId) -> Option<CraftState> {
        let row = self
            .craft_rows
            .iter(&self.world)
            .find(|row| row.0.0 == id)?;
        Some(state_of(row))
    }

    /// Changes the craft `id` as a check wants it.
    #[cfg(feature = "probes")]
    pub fn change_craft(&mut self, id: SimId, change: impl FnOnce(&mut CraftState)) {
        let Some(mut state) = self.craft(id) else {
            return;
        };
        change(&mut state);
        let mut all = self.world.query::<(bevy_ecs::prelude::Entity, &Id)>();
        let own = all.iter(&self.world).find(|(_, own)| own.0 == id);
        if let Some(entity) = own.map(|(entity, _)| entity) {
            put(&mut self.world.entity_mut(entity), Some(&state));
        }
    }

    /// Puts the character `id` at `origin`, standing still, as a check wants it. It tells
    /// whether the character is in this world.
    #[cfg(feature = "probes")]
    pub fn put_character(&mut self, id: SimId, origin: sim_core::math::Vec3) -> bool {
        let mut all = self.world.query::<(&Id, &mut sim_world::motion::Player)>();
        let own = all.iter_mut(&mut self.world).find(|(own, _)| own.0 == id);
        let Some((_, mut player)) = own else {
            return false;
        };
        player.0.origin = origin;
        player.0.velocity = [0.0; 3];
        true
    }

    /// Changes this world as a check wants it. A snapshot has the numbers that entities can get,
    /// but only the next number of the items and effects. So those of this world stay as they were.
    #[cfg(feature = "probes")]
    pub fn change(
        &mut self,
        change: impl FnOnce(&mut crate::Snapshot),
    ) -> Result<(), super::InstallError> {
        let before = self.cell_ids();
        let mut snapshot = self.snapshot();
        change(&mut snapshot);
        let level = self.level().clone();
        self.restore_from(&snapshot, &level)?;
        let entity = self.cell_ids().entity;
        self.set_cell_ids(sim_core::CellIds { entity, ..before });
        Ok(())
    }

    /// Knocks the character `id` out for `for_ms`, also in a seat, as a check wants it. It tells
    /// whether the character is in this world.
    #[cfg(feature = "probes")]
    pub fn knock_out(&mut self, id: SimId, for_ms: u64) -> bool {
        let since_ms = self.world.resource::<super::Clock>().time_ms;
        let mut all = self.world.query::<(&Id, &mut super::Fighting)>();
        let own = all.iter_mut(&mut self.world).find(|(own, _)| own.0 == id);
        let Some((_, mut fighting)) = own else {
            return false;
        };
        fighting.0.life = sim_world::combat::fighter::Life::Unconscious;
        fighting.0.faint = Some(sim_world::combat::hold::Faint {
            since_ms,
            until_ms: Some(since_ms + for_ms),
            wakes_on_damage: false,
        });
        true
    }

    /// The body of the craft `id`.
    pub(crate) fn craft_body(&mut self, id: SimId) -> Option<CraftBody> {
        (self.craft_rows.iter(&self.world))
            .find(|row| row.0.0 == id)
            .and_then(|row| row.1.copied())
    }
}
