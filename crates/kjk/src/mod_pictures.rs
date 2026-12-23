//! Small copies of the pictures that `kjk mod preview` and `kjk mod try`
//! take: those in an answer to an AI, and the one beside a mod in the
//! launcher.

use std::path::Path;

use mod_manager::fsio::write_atomic;
use mod_manager::making::Image;
use mod_manager::pictures;
use mod_manager::projects::Project;
use mod_manager::{Result, Service, trials};

use crate::mod_making::Found;
use crate::mod_scene::Picture;

/// The width and height of the picture in the launcher, at most.
const COVER: u32 = 480;

/// The pictures of an answer to an AI, small enough for its client.
pub fn for_answer(pictures: &[Picture]) -> Result<Vec<Image>> {
    pictures::for_answer(
        (pictures.iter()).map(|picture| (Path::new(&picture.file), picture.shows.as_str())),
    )
}

/// Keeps a small copy of `picture` for the launcher, when the mod `found` is
/// in My mods. A trial does not fail when kjk cannot write the copy.
pub fn keep_cover(service: &Service, found: &Found, picture: Option<&String>) {
    let in_my_mods = Project::folder(&service.paths, &found.dir).is_some();
    let Some(picture) = picture.filter(|_| in_my_mods) else {
        return;
    };
    let cover = trials::cover(&service.paths, &found.manifest.id);
    if let Ok(bytes) = pictures::jpeg(Path::new(picture), COVER) {
        // The launcher can read the picture at any time.
        let _ = write_atomic(&cover, &bytes);
    }
}
