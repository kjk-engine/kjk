//! Small copies of the pictures that `kjk mod preview` and `kjk mod try`
//! take: those in an answer to an AI, and the one beside a mod in the
//! launcher.

use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};
use mod_manager::fsio::write_atomic;
use mod_manager::making::{Image, PICTURE_BYTES};
use mod_manager::projects::Project;
use mod_manager::{Error, Result, Service, trials};

use crate::mod_making::Found;
use crate::mod_scene::{self, Picture};

/// The most pictures in one answer.
pub const MOST: usize = 16;

/// The widths and heights that a picture in an answer may have at most,
/// largest first. kjk uses the first one with which all pictures fit into the
/// answer.
const SIDES: [u32; 5] = [960, 720, 560, 420, 320];

/// The width and height of the picture in the launcher, at most.
const COVER: u32 = 480;

const QUALITY: u8 = 82;

/// `picture` without its see-through parts. The grey of the previews shows
/// through them. A JPEG has no see-through parts, and without this they would
/// have the colours that the file has there, which nobody sees in the game.
fn over_grey(picture: DynamicImage) -> DynamicImage {
    if !picture.color().has_alpha() {
        return picture;
    }
    let seen = picture.to_rgba8();
    let mut laid = RgbImage::new(seen.width(), seen.height());
    for (under, over) in laid.pixels_mut().zip(seen.pixels()) {
        let part = f32::from(over[3]) / 255.0;
        under.0 = std::array::from_fn(|at| {
            let grey = mod_scene::BACKGROUND[at] * 255.0;
            (grey + (f32::from(over[at]) - grey) * part).round() as u8
        });
    }
    laid.into()
}

/// The picture in the file `path` as a JPEG, at most `side` pixels wide and
/// high.
fn jpeg(path: &Path, side: u32) -> Result<Vec<u8>> {
    let failed = |why: image::ImageError| Error::io(path.display(), std::io::Error::other(why));
    let mut picture = over_grey(image::open(path).map_err(failed)?);
    if picture.width().max(picture.height()) > side {
        picture = picture.resize(side, side, FilterType::Triangle);
    }
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, QUALITY)
        .encode_image(&picture.to_rgb8())
        .map_err(failed)?;
    Ok(bytes)
}

/// The first [`MOST`] of `pictures` for an answer, together at most `most`
/// bytes when that is possible.
fn fitting(pictures: &[Picture], most: usize) -> Result<Vec<Image>> {
    let pictures = &pictures[..pictures.len().min(MOST)];
    let mut fitting = Vec::new();
    for side in SIDES {
        fitting = (pictures.iter())
            .map(|picture| {
                Ok(Image {
                    shows: picture.shows.clone(),
                    mime: "image/jpeg",
                    bytes: jpeg(Path::new(&picture.file), side)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        if fitting.iter().map(|one| one.bytes.len()).sum::<usize>() <= most {
            break;
        }
    }
    Ok(fitting)
}

/// The pictures of an answer to an AI, small enough for its client.
pub fn for_answer(pictures: &[Picture]) -> Result<Vec<Image>> {
    fitting(pictures, PICTURE_BYTES)
}

/// Keeps a small copy of `picture` for the launcher, when the mod `found` is
/// in My mods. A trial does not fail when kjk cannot write the copy.
pub fn keep_cover(service: &Service, found: &Found, picture: Option<&String>) {
    let in_my_mods = Project::folder(&service.paths, &found.dir).is_some();
    let Some(picture) = picture.filter(|_| in_my_mods) else {
        return;
    };
    let cover = trials::cover(&service.paths, &found.manifest.id);
    if let Ok(bytes) = jpeg(Path::new(picture), COVER) {
        // The launcher can read the picture at any time.
        let _ = write_atomic(&cover, &bytes);
    }
}
