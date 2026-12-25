//! A trace of the scene camera, frame by frame, for finding snaps and
//! jitters by hand. With `KJK_CAMERA_CSV` set to a path, every frame
//! writes a row `t,dt,x,y,z,fx,fy,fz,fov` to that file: the game's seconds
//! and the frame's, the camera's place (units), its forward direction and
//! its vertical field of view (degrees). Without it, nothing runs.

use std::io::Write as _;

use bevy::prelude::*;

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
    let _ = writeln!(file, "t,dt,x,y,z,fx,fy,fz,fov");
    app.insert_resource(Trace(file)).add_systems(
        PostUpdate,
        write.after(bevy::transform::TransformSystems::Propagate),
    );
}

/// Writes this frame's scene camera to the trace.
fn write(
    mut trace: ResMut<Trace>,
    time: Res<Time>,
    cameras: Query<(&GlobalTransform, &Projection), crate::scene_view::SceneCamera>,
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
    let file = &mut trace.0;
    let _ = writeln!(
        file,
        "{:.4},{:.4},{:.3},{:.3},{:.3},{:.5},{:.5},{:.5},{:.3}",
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
