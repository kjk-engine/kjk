//! A doorway that is made by hand, to look at how it is drawn.
//!
//! In a build with the checks, the variable `KJK_DOORWAY` puts the scene of
//! a second stage behind an opening of the stage that is played. It has
//! three parts with a `;` between them.
//!
//! - The name of the second stage, as `kjk play --stage` takes it.
//! - The place of the opening in the stage that is played.
//! - The place of the same opening in the second stage.
//!
//! A place is `port` for the first dock port of the ship whose rooms the
//! stage shows. Or it is `X,Y,Z,YAW` in metres and degrees. The yaw is the
//! direction out of that stage, into the other one. Two more numbers behind
//! it are half the width and half the height of the opening. Any other word
//! is the tag of a door or a waypoint in an area, and the opening is behind
//! somebody who arrives there.
//!
//! Two more parts may follow. With `shut`, the second scene is not made, so
//! the door in the opening stays shut. With `stand X,Y,Z`, the picture is
//! made as if the feet of the character were there.
//!
//! A dump has what a tool needs to find the opening in a picture
//! (`facts.doorway_by_hand`). `kjk doorway-pictures` uses all of this.

use std::sync::Arc;

use bevy::prelude::*;

use kjk_game::doorway_cut::Opening;
use kjk_game::doorways::{DrawnOpen, SeenDoorway, SeenDoorways};
use kjk_game::scene::{ActiveScenes, ControlledAt, FlyCamera, RenderCell, RenderOrigin};
use kjk_game::sim_host::SceneSwap;
use kjk_game::stage::Stage;
use sim::craft::RigidState;
use sim::{CellId, CraftPos, DetQuat, Level, RigidXform};

const VARIABLE: &str = "KJK_DOORWAY";

/// The number of the second cell. The session of a stage has no such cell.
const CELL: CellId = CellId(9_001);

/// The number of the portal.
const PORTAL: u32 = 9_001;

/// Half the width and half the height of an opening without a size.
const HALF_M: [f32; 2] = [0.8, 1.25];

/// The way back into a ship begins this far behind the place where people
/// come out, in metres.
const BEHIND_ARRIVAL_M: f32 = 0.6;

pub(super) fn add(app: &mut App) {
    if let Ok(text) = std::env::var(VARIABLE) {
        app.insert_resource(Wanted(text))
            .add_systems(
                PostUpdate,
                open.after(kjk_game::play_view::Drawn)
                    .before(super::ready::read)
                    .run_if(resource_exists::<SceneSwap>),
            )
            .add_systems(Last, facts);
    }
}

#[derive(Resource)]
struct Wanted(String);

/// The doorway and the scene behind it.
struct Made {
    /// None for a door that stays shut.
    render: Option<RenderCell>,
    doorway: SeenDoorway,
    stands: Option<Vec3>,
}

/// Opens the doorway when the stage is there, and keeps it open.
fn open(
    (wanted, swap): (Res<Wanted>, Res<SceneSwap>),
    mut scenes: ResMut<ActiveScenes>,
    mut doorways: ResMut<SeenDoorways>,
    character: Option<ResMut<ControlledAt>>,
    mut made: Local<Option<Result<Made, ()>>>,
) {
    if scenes.primary_root().is_none() {
        return;
    }
    let made = made.get_or_insert_with(|| {
        let made = make(&wanted.0, &swap.level, &mut scenes);
        made.map_err(|why| error!("{VARIABLE}: {why}"))
    });
    let Ok(made) = made else {
        return;
    };
    if made.render.is_none_or(|render| scenes.contains(render)) {
        doorways.set_if_neq(SeenDoorways(vec![made.doorway]));
    }
    if let (Some(stands), Some(mut character)) = (made.stands, character) {
        character.0 = Some(stands);
    }
}

/// Where the opening is, where the camera is, and how the camera makes its
/// picture. The numbers of a matrix are its columns.
fn facts(
    (doorways, open): (Res<SeenDoorways>, Res<DrawnOpen>),
    origin: Option<Res<RenderOrigin>>,
    cameras: Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
    mut facts: ResMut<console::DumpFacts>,
) {
    let wants = facts.wanted();
    let (Some(doorway), Ok((camera, at)), true) = (doorways.0.first(), cameras.single(), wants)
    else {
        return;
    };
    let opening = Opening::of(doorway, origin.as_deref());
    let world_from_clip = at.to_matrix() * camera.clip_from_view().inverse();
    facts.0.insert(
        "doorway_by_hand".into(),
        serde_json::json!({
            "from_world": opening.from_world.to_cols_array(),
            "half": opening.half.to_array(),
            "eye": at.translation().to_array(),
            "world_from_clip": world_from_clip.to_cols_array(),
            "is_open": open.contains(PORTAL),
        }),
    );
}

fn make(text: &str, here: &Level, scenes: &mut ActiveScenes) -> Result<Made, String> {
    let mut parts = text.split(';').map(str::trim);
    let mut part = || parts.next().filter(|part| !part.is_empty());
    let (Some(stage), Some(at), Some(there)) = (part(), part(), part()) else {
        return Err(format!("`{text}` has not three parts"));
    };
    let (mut is_shut, mut stands) = (false, None);
    for option in parts {
        match option.strip_prefix("stand ").map(numbers) {
            Some(Ok(place)) => stands = Some(Vec3::from_array(place)),
            None if option == "shut" => is_shut = true,
            _ => return Err(format!("`{option}` is neither `shut` nor `stand X,Y,Z`")),
        }
    }
    let discovery = kjk_game::discover();
    let anims = Arc::new(kjk_game::stage::anims(&discovery).0);
    let mut stage = Stage::named(&discovery, stage, None, anims, true, 1, 1)?;
    let scene = stage.scene.take().ok_or("the second stage has no scene")?;
    let (at, half) = opening(at, here)?;
    let (there, _) = opening(there, &stage.level)?;
    let render = (!is_shut).then(|| {
        let render = scenes.allocate_cell(None);
        scenes.mount_hidden(render, None, scene, [0; 3]);
        if let Some(entry) = scenes.entry_mut(render) {
            entry.sim_cell = Some(CELL);
        }
        render
    });
    let doorway = SeenDoorway {
        portal: PORTAL,
        cell: CELL,
        way: way(&at, &there).ok_or("the two places are too far apart")?,
        at: kjk_game::ship_rooms::of_port(&at),
        half: Vec2::from_array(half),
    };
    info!("{VARIABLE}: {doorway:?}");
    Ok(Made {
        render,
        doorway,
        stands,
    })
}

/// The way from the second stage to the first one. The openings `at` and
/// `there` are at the same place and look at each other.
fn way(at: &RigidState, there: &RigidState) -> Option<RigidXform> {
    let about = DetQuat::about([0.0, 0.0, 1.0], 1.0, 0.0);
    let rot = (at.rot.after(about)).after(there.rot.inverse());
    let back = rot.turn(there.pos.metres()).map(|part| -part);
    Some(RigidXform {
        delta_mm: at.pos.past(back)?.to_mm(),
        delta_um: [0; 3],
        from: rot,
        to: DetQuat::IDENTITY,
    })
}

/// The opening that `text` names in `level`, with half of its size.
fn opening(text: &str, level: &Level) -> Result<(RigidState, [f32; 2]), String> {
    if text == "port" {
        let ship = level.ship_around().ok_or("this stage is no ship")?;
        let vehicle = level.vehicles().vehicle(ship).ok_or("there is no ship")?;
        let port = vehicle.docks().find(|port| !port.is_breach);
        let port = port.ok_or("the ship has no dock port")?;
        return Ok((port.at, [port.half[1], port.half[2]]));
    }
    let is_tag = !text.contains(',');
    let (place, half) = if is_tag {
        let module = level.module().ok_or("this stage is no area")?;
        let (spot, found) = module.entry_for(Some(text));
        found.ok_or_else(|| format!("the area has no door or waypoint `{text}`"))?;
        let [x, y, z] = spot.position;
        let (sin, cos) = spot.yaw.sin_cos();
        let back = [x - cos * BEHIND_ARRIVAL_M, y - sin * BEHIND_ARRIVAL_M];
        let yaw = spot.yaw.to_degrees() + 180.0;
        ([back[0], back[1], z + HALF_M[1], yaw], HALF_M)
    } else if let Ok([x, y, z, yaw, width, height]) = numbers(text) {
        ([x, y, z, yaw], [width, height])
    } else {
        (numbers(text)?, HALF_M)
    };
    let [x, y, z, yaw] = place;
    let (sin, cos) = (yaw.to_radians() / 2.0).sin_cos();
    let rot = DetQuat::about([0.0, 0.0, 1.0], sin.into(), cos.into());
    let pos = CraftPos::from_metres([x, y, z].map(f64::from));
    let pos = pos.ok_or_else(|| format!("`{text}` is too far away"))?;
    Ok((RigidState::at(pos, rot), half))
}

/// The numbers in `text`, with a comma between them.
fn numbers<const N: usize>(text: &str) -> Result<[f32; N], String> {
    let all: Result<Vec<f32>, _> = text.split(',').map(|part| part.trim().parse()).collect();
    (all.ok().and_then(|all| all.try_into().ok()))
        .ok_or_else(|| format!("`{text}` has not {N} numbers"))
}
