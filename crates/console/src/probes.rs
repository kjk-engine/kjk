//! The probes of a film's writer (`kjk sim probes`, group "film").

use bevy::asset::RenderAssetUsages;
use bevy::render::render_resource::{TextureDimension, TextureFormat};

use super::*;

/// The frames a film counts as written (`Recording::new`), which the film
/// waits for and fails when they fall short (`run_queue`):
/// - into a file, of three frames the second cannot be made RGB (its
///   pixels are 32-bit floats), so only the first counts, and the file
///   holds that frame alone: none after a failed frame is written;
/// - on Linux, into `/dev/full`, where every write fails, no frame counts,
///   though the first was made RGB and its size kept;
/// - on Linux, into `/dev/null`, where every write succeeds and the sync at
///   the end fails, both frames count, yet the film's end
///   (`Recording::finished`) fails it, with the sync's error.
pub fn film_probes() -> Vec<(&'static str, Result<String, String>)> {
    let path = std::env::temp_dir().join(format!("kjk-film-{}.rgb", std::process::id()));
    let mut checks = vec![("film_counts_frames_written", frames_written(&path))];
    let _ = std::fs::remove_file(&path);
    #[cfg(target_os = "linux")]
    checks.push(("film_counts_no_failed_write", failed_writes()));
    #[cfg(target_os = "linux")]
    checks.push(("film_fails_on_failed_sync", failed_sync()));
    checks
}

fn frames_written(path: &std::path::Path) -> Result<String, String> {
    let rgb = frame(TextureFormat::Rgba8UnormSrgb);
    let float = frame(TextureFormat::Rgba32Float);
    let (written, size) = film(path.to_path_buf(), [rgb.clone(), float, rgb])?;
    let bytes = std::fs::metadata(path).map_or(0, |file| file.len());
    let what = format!("{written} of 3 frames counted, {bytes} bytes in the file, size {size:?}");
    if written == 1 && bytes == 2 * 2 * 3 && size == Some(UVec2::new(2, 2)) {
        Ok(what)
    } else {
        Err(what)
    }
}

#[cfg(target_os = "linux")]
fn failed_writes() -> Result<String, String> {
    let rgb = frame(TextureFormat::Rgba8UnormSrgb);
    let (written, size) = film(PathBuf::from("/dev/full"), [rgb.clone(), rgb])?;
    let what = format!("{written} of 2 frames counted, size {size:?}");
    if written == 0 && size == Some(UVec2::new(2, 2)) {
        Ok(what)
    } else {
        Err(what)
    }
}

/// A film of 2 frames into `/dev/null`, its end asked for as `run_queue`
/// asks, until it comes (10 s at most).
#[cfg(target_os = "linux")]
fn failed_sync() -> Result<String, String> {
    let rgb = frame(TextureFormat::Rgba8UnormSrgb);
    let mut recording = Recording::new(PathBuf::from("/dev/null"), 0);
    for image in [rgb.clone(), rgb] {
        let at = recording.started.elapsed().as_millis();
        recording.times.push(at);
        recording
            .frames
            .send(image)
            .map_err(|_| "the writer ended early".to_string())?;
    }
    let started = Instant::now();
    let end = loop {
        if let Some(end) = recording.finished() {
            break end;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err("the film did not end within 10 s".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let written = recording.written.load(Ordering::Acquire);
    let what = match &end {
        Ok(()) => format!("{written} of 2 frames counted, the film passed"),
        Err(error) => format!("{written} of 2 frames counted, the film failed: {error}"),
    };
    if written == 2 && end.is_err_and(|error| error.starts_with("/dev/null: ")) {
        Ok(what)
    } else {
        Err(what)
    }
}

/// A frame of 2 by 2 pixels in `format`.
fn frame(format: TextureFormat) -> Image {
    let size = Extent3d {
        width: 2,
        height: 2,
        depth_or_array_layers: 1,
    };
    let pixel = vec![128; format.block_copy_size(None).unwrap_or(4) as usize];
    Image::new_fill(
        size,
        TextureDimension::D2,
        &pixel,
        format,
        RenderAssetUsages::default(),
    )
}

/// The frames counted and the size kept once a film's writer has had
/// `frames` and ended.
fn film<const N: usize>(
    path: PathBuf,
    frames: [Image; N],
) -> Result<(usize, Option<UVec2>), String> {
    let Recording {
        frames: queue,
        written,
        size,
        ..
    } = Recording::new(path, 0);
    for image in frames {
        queue
            .send(image)
            .map_err(|_| "the writer ended early".to_string())?;
    }
    // The writer ends when the queue has gone, and drops its share of the
    // count as it does.
    drop(queue);
    let started = Instant::now();
    while Arc::strong_count(&written) > 1 {
        if started.elapsed() > Duration::from_secs(10) {
            return Err("the writer did not end within 10 s".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let size = *size
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok((written.load(Ordering::Acquire), size))
}
