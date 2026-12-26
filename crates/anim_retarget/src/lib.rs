//! Turns clips made for other skeletons into KOTOR clips: Unreal's mannequin,
//! Mixamo's, Unity's names and motion capture, from `.glb` and `.bvh` files.
//! The body's bones keep KOTOR's names, so such a clip plays on every KOTOR
//! body, old or new.

pub mod bvh;
pub mod fit;
pub mod glb;
pub mod human;
pub mod list;
pub mod motion;
pub mod plant;
pub mod write;

pub use fit::{Clip, How, Target};
pub use motion::Motion;

/// The clip that a line of a list asks for, on `target`. `open` reads a file
/// that the line names.
pub fn make(
    entry: &list::Entry,
    open: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    target: &Target,
) -> Result<Clip, String> {
    let mut motion = read(&entry.file, &open(&entry.file)?, entry.clip.as_deref())?;
    if let Some(rest) = &entry.rest {
        motion.rest_as(&read(rest, &open(rest)?, None)?);
    }
    if let Some((from, to)) = entry.part() {
        motion = motion.cut(from, to);
    }
    if entry.has("mirror") {
        let human = human::Human::of(&motion).map_err(|e| format!("{}: {e}", entry.file))?;
        motion = motion.mirrored(human.upright.inverse() * glam::Vec3::X);
    }
    let ready = target.ready.iter().find(|r| r.held == entry.held);
    let how = How {
        rate: None,
        in_place: entry.has("in_place"),
        looped: entry.has("loop"),
        ready,
    };
    let clip = fit::fit(&motion, target, &how).map_err(|e| format!("{}: {e}", entry.file))?;
    Ok(Clip {
        name: entry.name.clone(),
        ..clip
    })
}

/// How often a `.glb` file is sampled (times each second).
const RATE: f32 = 60.0;

/// The names of the clips in a file. `file` is its name.
pub fn clips(file: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    if is_bvh(file) {
        Ok(vec![stem(file)])
    } else {
        glb::clips(bytes)
    }
}

/// The clip `wanted` of a file, or its first.
pub fn read(file: &str, bytes: &[u8], wanted: Option<&str>) -> Result<Motion, String> {
    if is_bvh(file) {
        bvh::read(&stem(file), &String::from_utf8_lossy(bytes))
    } else {
        glb::read(bytes, wanted, RATE)
    }
}

fn is_bvh(file: &str) -> bool {
    file.to_ascii_lowercase().ends_with(".bvh")
}

fn stem(file: &str) -> String {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem).into()
}
