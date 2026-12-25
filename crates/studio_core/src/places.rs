//! Where a problem of the project is.
//!
//! A message of `kjk mod check` names a file of the mod, and often a line or a
//! thing in it, such as `my-mod/areas/danm13.toml: the box "box-1": ...`.
//! Studio goes to that place when the player clicks on the problem.

use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};

use level_data::area::{self, Entry};

use crate::editor::Target;
use crate::keep::on_disk;
use crate::project::Project;

/// A place that Studio can go to.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// A thing of the open level.
    Thing(Target),
    /// A script of the project by its name, and a line that counts from 1.
    Script(String, Option<usize>),
    /// Another file of the project, and a line that counts from 1.
    File(PathBuf, Option<usize>),
}

impl Place {
    /// The place that `text` names, when it names a file that `project` has.
    pub fn of(project: &Project, text: &str) -> Option<Place> {
        let (file, line) = file_in(project, text)?;
        let level = format!("{}.toml", project.module);
        let of_level = ["areas", "maps"].map(|folder| Path::new(folder).join(&level));
        if of_level.contains(&file)
            && let Some(target) = thing_in(project, text)
        {
            return Some(Place::Thing(target));
        }
        let script = (file.extension()).is_some_and(|ending| ending.eq_ignore_ascii_case("nss"));
        Some(match file.file_stem() {
            Some(name) if script => {
                Place::Script(name.to_string_lossy().to_ascii_lowercase(), line)
            }
            _ => Place::File(project.folder.join(file), line),
        })
    }

    /// The place of the mistake `why` in the script `name`. The mistake can be
    /// in another script, which `name` includes.
    pub fn of_script(project: &Project, name: &str, why: &str) -> Place {
        match Place::of(project, why) {
            Some(place @ Place::Script(..)) => place,
            _ => Place::Script(name.to_string(), line_after(why)),
        }
    }
}

/// The first file of the project that `text` names, from the project's folder,
/// and its line.
fn file_in(project: &Project, text: &str) -> Option<(PathBuf, Option<usize>)> {
    // The path of the project's folder can have spaces, and a `:` on Windows.
    let folder = format!("{}{MAIN_SEPARATOR}", project.folder.display());
    let short = text.replace(&folder, "");
    short.split_whitespace().find_map(|word| {
        let word = word.trim_matches(|c: char| "\"'`(),;.".contains(c));
        let mut parts = word.split(':');
        let path = Path::new(parts.next()?);
        let path = path.strip_prefix(&project.id).unwrap_or(path);
        let plain = (path.components()).all(|part| matches!(part, Component::Normal(_)));
        if !plain || path.extension().is_none() {
            return None;
        }
        // A script is named by its file alone.
        let file = [path.to_path_buf(), Path::new("override").join(path)]
            .into_iter()
            .find_map(|file| on_disk(&project.folder, &file))?;
        let file = file.strip_prefix(&project.folder).ok()?.to_path_buf();
        let line = parts.next().and_then(|line| line.parse().ok());
        Some((file, line.or_else(|| line_after(text))))
    })
}

/// The number after the word `line` in `text`.
fn line_after(text: &str) -> Option<usize> {
    let mut words = text.split_whitespace();
    words.find(|word| *word == "line")?;
    (words.next()?.trim_end_matches([':', ',', '.']))
        .parse()
        .ok()
}

/// The thing of the open level that `text` names.
fn thing_in(project: &Project, text: &str) -> Option<Target> {
    fn at<T: Entry>(text: &str, list: &[T], target: fn(usize) -> Target) -> Option<Target> {
        let named = |entry: &T| text.contains(&area::owner(T::KIND, entry.name()));
        list.iter().position(named).map(target)
    }
    let level = &project.area_file;
    at(text, &level.props, Target::Prop)
        .or_else(|| at(text, &level.panels, Target::Panel))
        .or_else(|| at(text, &level.boxes, Target::Box))
        .or_else(|| at(text, &level.effects, Target::Effect))
        .or_else(|| at(text, &level.lights, Target::Light))
        .or_else(|| at(text, &level.lamps, Target::Lamp))
}
