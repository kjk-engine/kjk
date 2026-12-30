//! A trace of the scene camera, frame by frame, for finding snaps and
//! jitters by hand. With `KJK_CAMERA_CSV` set to a path, every frame
//! writes a row `t,dt,x,y,z,fx,fy,fz,fov,bx,by,bz,scene` to that file: the
//! game's seconds and the frame's, the camera's place (units), its forward
//! direction, its vertical field of view (degrees), the place of the player's
//! own body as it is drawn, and the number of the shown scene. A frame without
//! a body leaves its three columns empty. Without the variable, nothing runs.

use std::io::Write as _;

use bevy::prelude::*;

use crate::cast::BodyRoots;
use crate::sim_host::{OwnSeat, PresentedSnapshot, SceneSwap};

/// The open trace file.
#[derive(Resource)]
struct Trace(std::io::BufWriter<std::fs::File>);

/// Adds the trace when `KJK_CAMERA_CSV` names a file that can be created.
pub(crate) fn add(app: &mut App) {
    let Some(path) = std::env::var_os("KJK_CAMERA_CSV") else {
        return;
    };
    let mut file = match std::fs::File::create(&path) {
        Ok(file) => std::io::BufWriter::new(file),
        Err(error) => {
            warn!(
                "KJK_CAMERA_CSV: cannot create {}: {error}",
                std::path::Path::new(&path).display()
            );
            return;
        }
    };
    let _ = writeln!(file, "t,dt,x,y,z,fx,fy,fz,fov,bx,by,bz,scene");
    app.insert_resource(Trace(file)).add_systems(
        PostUpdate,
        write.after(bevy::transform::TransformSystems::Propagate),
    );
}

/// Writes this frame's scene camera to the trace.
#[allow(clippy::type_complexity)]
fn write(
    mut trace: ResMut<Trace>,
    time: Res<Time>,
    cameras: Query<(&GlobalTransform, &Projection), crate::scene_view::SceneCamera>,
    (presented, seat, roots, swap): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<BodyRoots>>,
        Option<Res<SceneSwap>>,
    ),
    places: Query<&GlobalTransform>,
) {
    let Some((place, projection)) = cameras.iter().next() else {
        return;
    };
    let at = place.translation();
    let forward = place.forward();
    let fov = match projection {
        Projection::Perspective(perspective) => perspective.fov.to_degrees(),
        _ => 0.0,
    };
    let body = (presented.zip(seat).zip(roots)).and_then(|((presented, seat), roots)| {
        let id = presented.0.current().body(seat.0)?.id;
        Some(places.get(*roots.0.get(&id)?).ok()?.translation())
    });
    let body = body.map_or(",,".into(), |at| {
        format!("{:.3},{:.3},{:.3}", at.x, at.y, at.z)
    });
    let scene = swap.map_or(0, |swap| swap.generation);
    let file = &mut trace.0;
    let _ = writeln!(
        file,
        "{:.4},{:.4},{:.3},{:.3},{:.3},{:.5},{:.5},{:.5},{:.3},{body},{scene}",
        time.elapsed_secs(),
        time.delta_secs(),
        at.x,
        at.y,
        at.z,
        forward.x,
        forward.y,
        forward.z,
        fov
    );
    let _ = file.flush();
}
