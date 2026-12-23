//! A trace of the scene camera, frame by frame, for finding snaps and
//! jitters by hand. With `KJK_CAMERA_CSV` set to a path, every frame
//! writes the frame's seconds, the camera's place (units), its forward
//! direction and its vertical field of view (degrees) to that file. Without
//! it, nothing is written.

use std::io::Write as _;

use bevy::prelude::*;

/// The open trace file, if `KJK_CAMERA_CSV` names one.
#[derive(Default)]
pub(crate) struct Trace {
    opened: bool,
    file: Option<std::io::BufWriter<std::fs::File>>,
}

/// Writes this frame's scene camera to the trace.
pub(crate) fn write(
    mut trace: Local<Trace>,
    time: Res<Time>,
    cameras: Query<(&GlobalTransform, &Projection), crate::scene_view::SceneCamera>,
) {
    if !trace.opened {
        trace.opened = true;
        trace.file = std::env::var_os("KJK_CAMERA_CSV")
            .and_then(|path| std::fs::File::create(path).ok())
            .map(std::io::BufWriter::new);
        if let Some(file) = &mut trace.file {
            let _ = writeln!(file, "t,dt,x,y,z,fx,fy,fz,fov");
        }
    }
    let Some(file) = &mut trace.file else {
        return;
    };
    let Some((place, projection)) = cameras.iter().next() else {
        return;
    };
    let at = place.translation();
    let forward = place.forward();
    let fov = match projection {
        Projection::Perspective(perspective) => perspective.fov.to_degrees(),
        _ => 0.0,
    };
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
