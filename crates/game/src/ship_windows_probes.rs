//! Checks of the shutters of ships. They are open while the ship is in space, also for somebody in
//! front of the ship, and each ship has its own ones.

use sim::probe::{Checks, check};
use vehicle_fixtures::Drive;

use super::*;
use crate::scene::CellRenderState;

/// The cell in which the ship is, when it is not the shown one.
const AROUND: CellId = CellId(1);

/// What the player's game has of a courier in space.
struct Courier {
    ship: SimId,
    /// The level with the ship, and that of the room in it.
    outside: Level,
    room: Level,
    /// The snapshot with the ship, and one of a place without crafts.
    space: Arc<Snapshot>,
    empty: Arc<Snapshot>,
    /// The way from the cell with the ship to the room.
    into_room: RigidXform,
}

impl Courier {
    fn new() -> Result<Self, String> {
        let mut drive = Drive::flying()?;
        let body = drive.body()?;
        let space = drive.snapshot()?;
        let room = drive.level().inside_of(body.class);
        let mut empty = space.clone();
        (empty.crafts, empty.entities) = (Vec::new(), Vec::new());
        let to_room = body.body.pos.to_mm().map(|mm| -mm);
        Ok(Self {
            ship: drive.vehicle(),
            outside: drive.level().as_open_space(),
            room: room.ok_or("the ship has no room")?,
            space: Arc::new(space),
            empty: Arc::new(empty),
            into_room: RigidXform::by_mm(to_room),
        })
    }

    /// The view of somebody in the room, or in an area at the port of the ship. The ship is in
    /// another cell, which the client has or does not have.
    fn beside(&self, has_cell: bool) -> OwnView {
        let own = view_from_room(Arc::clone(&self.space), Arc::clone(&self.empty), self.ship);
        let mut own = own.unwrap_or_else(|| view_in_area(Arc::clone(&self.empty), Vec::new()));
        if !has_cell {
            own.others.clear();
        }
        own
    }
}

/// Whether the ship is in space, for somebody in its room, in front of its port and in a seat
/// beside it. The client does not always have the cell around the ship.
fn where_the_ship_is() -> Result<String, String> {
    let courier = Courier::new()?;
    let area = sim::determinism::proving_ground();
    let room = (&courier.room, RigidXform::IDENTITY);
    let ask = |own: &OwnView, shown: &Level, room, is_space: bool| {
        is_in_space((own, shown), room, |cell| {
            (cell == AROUND).then_some(is_space)
        })
    };
    let (with, without) = (courier.beside(true), courier.beside(false));
    // The ship stands in the area, so the room is where the ship is.
    let landed = view_in_area(Arc::clone(&courier.space), Vec::new());
    let on_ground = (&courier.room, courier.into_room.inverse());
    let found = [
        ask(&with, &courier.room, room, true),
        ask(&with, &courier.room, room, false),
        ask(&without, &courier.room, room, true),
        ask(&with, &area, room, true),
        ask(&without, &area, room, true),
        ask(&landed, &area, on_ground, true),
        ask(&landed, &courier.outside, on_ground, true),
    ];
    let wanted = [
        Some(true),
        Some(false),
        None,
        Some(true),
        Some(true),
        Some(false),
        Some(true),
    ];
    check(
        found == wanted,
        format!(
            "in space, for the crew in space, on the ground and without the cell around the ship, for somebody at the port with that cell and without it, for somebody beside the landed ship, and from the cell in which it flies: {found:?}"
        ),
    )
}

/// The shutters of the ship behind a doorway do not matter for the light in the shown room. They
/// open while the player is in front of that ship.
fn each_ship_has_its_own() -> Result<String, String> {
    let courier = Courier::new()?;
    let mut world = World::new();
    let mut scenes = ActiveScenes::default();
    let [shown, other] = [(); 2].map(|()| scenes.allocate_cell(None));
    scenes.replace_primary(shown, None, None, Box::default(), [0; 3]);
    scenes.mount_hidden(other, None, Box::default(), [0; 3]);
    if let Some(entry) = scenes.entry_mut(other) {
        (entry.sim_cell, entry.state) = (Some(CellId(2)), CellRenderState::ResidentHidden);
    }
    world.insert_resource(scenes);
    world.init_resource::<SunlitRooms>();
    world.insert_resource(SceneSwap {
        generation: 0,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level: courier.room.clone(),
        scene: true,
        resolver: None,
        step: None,
    });
    let mut add =
        |cell, visibility: Visibility| world.spawn((CellMember(cell), Shutters, visibility)).id();
    let own = add(shown, Visibility::Hidden);
    let behind = add(other, Visibility::Inherited);
    let mut is_lit = |own_is_open: bool, behind_is_open: bool| -> Result<bool, String> {
        for (shutters, is_open) in [(own, own_is_open), (behind, behind_is_open)] {
            let visibility = match is_open {
                true => Visibility::Hidden,
                false => Visibility::Inherited,
            };
            world.entity_mut(shutters).insert(visibility);
        }
        world.resource_mut::<SunlitRooms>().0 = None;
        let ran = world.run_system_cached(let_in);
        ran.map_err(|error| error.to_string())?;
        Ok(world.resource::<SunlitRooms>().0.is_some())
    };
    let lit = [
        is_lit(true, true)?,
        is_lit(true, false)?,
        is_lit(false, true)?,
    ];
    check(
        lit == [true, true, false],
        format!(
            "the star shines into the shown room while both ships have open shutters, only the shown one and only the other one: {lit:?}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "the shutters of a ship know where it is",
            where_the_ship_is(),
        ),
        ("each ship has its own shutters", each_ship_has_its_own()),
    ]
}
