//! Small copies of pictures: those in an answer to an AI, and the one beside a
//! mod in the launcher.

use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};

use crate::making::{Image, PICTURE_BYTES};
use crate::{Error, Result};

/// The most pictures in one answer.
pub const MOST: usize = 16;

/// The grey behind the things in kjk's previews, from 0 to 1.
pub const BACKGROUND: [f32; 3] = [0.29, 0.30, 0.32];

/// The widths and heights that a picture in an answer may have at most,
/// largest first. kjk uses the first one with which all pictures fit into the
/// answer.
const SIDES: [u32; 5] = [960, 720, 560, 420, 320];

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
            let grey = BACKGROUND[at] * 255.0;
            (grey + (f32::from(over[at]) - grey) * part).round() as u8
        });
    }
    laid.into()
}

/// The picture in the file `path` as a JPEG, at most `side` pixels wide and
/// high.
pub fn jpeg(path: &Path, side: u32) -> Result<Vec<u8>> {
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

/// The first [`MOST`] of `pictures` for an answer to an AI, small enough for
/// its client. Each is a file and what it shows.
pub fn for_answer<'a>(
    pictures: impl IntoIterator<Item = (&'a Path, &'a str)>,
) -> Result<Vec<Image>> {
    let pictures: Vec<_> = pictures.into_iter().take(MOST).collect();
    let mut fitting = Vec::new();
    for side in SIDES {
        fitting = (pictures.iter())
            .map(|(path, shows)| {
                Ok(Image {
                    shows: (*shows).to_string(),
                    mime: "image/jpeg",
                    bytes: jpeg(path, side)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        if fitting.iter().map(|one| one.bytes.len()).sum::<usize>() <= PICTURE_BYTES {
            break;
        }
    }
    Ok(fitting)
}
