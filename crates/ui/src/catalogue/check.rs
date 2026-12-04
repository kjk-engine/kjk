//! The rules of a valid catalogue.

use super::capture::{Capture, capture_file, read_capture};
use super::talk::StandInTalk;
use std::path::Path;

use super::{PLAY, Stories, Story, read_all};

/// A rule of a valid catalogue that the story files or the captures break.
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// The story files do not read.
    Unread(String),
    /// A screen module with no story file.
    NoStories(String),
    /// A story file of no screen module.
    Stray(String),
    /// A story whose screen does not open on an empty view model, or on
    /// one of its captures.
    Unopened {
        module: String,
        story: String,
        screen: String,
    },
    /// A capture that a story names but that is missing, does not read,
    /// reads otherwise once written again, or was taken in another game or
    /// with another input than it is named for.
    Capture {
        module: String,
        story: String,
        why: String,
    },
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Unread(why) => write!(f, "the story files do not read: {why}"),
            Problem::NoStories(module) => write!(f, "{module}: a screen module with no story file"),
            Problem::Stray(module) => write!(f, "{module}: a story file of no screen module"),
            Problem::Unopened {
                module,
                story,
                screen,
            } => write!(f, "{module}: {story} ({screen}): its screen does not open"),
            Problem::Capture { module, story, why } => write!(f, "{module}: {story}: {why}"),
        }
    }
}

/// What breaks the rules of a valid catalogue (docs/UI-CATALOGUE.md, "UI
/// catalogue"), for the story files in `stories`, the captures in
/// `captures` and the screen modules `modules`. Every screen module has a
/// story file, and every story file is a module's. Each file reads, with its
/// status and steps. Each story opens its screen on an empty view model,
/// or on each of its captures, or names the screen over play (`PLAY`). Each capture of
/// play a story names is in `captures`, reads, reads the same once written
/// again, was taken in the game it is named for, and was taken with its
/// input: the mouse for `capture`, a pad for `pad_capture`. A story with
/// captures has one for each game it is drawn on, with each input. It needs
/// no game data: the lines of the talk table a capture names are read as
/// stand-in words (`StandInTalk`).
pub fn check(stories: &Path, captures: &Path, modules: &[&str]) -> Vec<Problem> {
    let files = match read_all(stories) {
        Ok(files) => files,
        Err(why) => return vec![Problem::Unread(why)],
    };
    let modules: std::collections::BTreeSet<&str> = modules.iter().copied().collect();
    let covered: std::collections::BTreeSet<&str> =
        files.iter().map(|file| file.module.as_str()).collect();
    let mut problems: Vec<Problem> = (modules.difference(&covered))
        .map(|module| Problem::NoStories(module.to_string()))
        .chain((covered.difference(&modules)).map(|module| Problem::Stray(module.to_string())))
        .collect();
    let talk = StandInTalk;
    let read = read_captures(&files, captures, &talk);
    let empty = crate::vm::ViewModel::default();
    for file in &files {
        for story in &file.stories {
            let mut views: Vec<&crate::vm::ViewModel> = (story.capture.values())
                .chain(story.pad_capture.values())
                .filter_map(|name| read.get(name)?.as_ref().ok())
                .map(|read| &read.capture.view)
                .collect();
            if views.is_empty() {
                views.push(&empty);
            }
            if story.screen != PLAY
                && (views.iter()).any(|view| crate::screens::open(&story.screen, view).is_none())
            {
                problems.push(Problem::Unopened {
                    module: file.module.clone(),
                    story: story.name.clone(),
                    screen: story.screen.clone(),
                });
            }
        }
    }
    for file in &files {
        for story in &file.stories {
            for why in captures_problems(story, &read) {
                problems.push(Problem::Capture {
                    module: file.module.clone(),
                    story: story.name.clone(),
                    why,
                });
            }
        }
    }
    problems
}

/// Each capture the stories of `files` name, read with `talk`, and whether
/// it reads the same once written again. A capture several stories name is
/// read once, and the captures are read on every core.
fn read_captures(
    files: &[Stories],
    folder: &Path,
    talk: &StandInTalk,
) -> std::collections::BTreeMap<String, Result<Read, String>> {
    let names: std::collections::BTreeSet<&String> = (files.iter())
        .flat_map(|file| &file.stories)
        .flat_map(|story| story.capture.values().chain(story.pad_capture.values()))
        .collect();
    // The largest first, each to the next free core.
    let mut names: Vec<&String> = names.into_iter().collect();
    names.sort_by_key(|name| {
        std::cmp::Reverse(
            std::fs::metadata(capture_file(folder, name)).map_or(0, |file| file.len()),
        )
    });
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        let reading: Vec<_> = (0..threads)
            .map(|_| {
                let (names, next) = (&names, &next);
                scope.spawn(move || {
                    let mut read = Vec::new();
                    while let Some(name) =
                        names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                    {
                        let capture = read_capture(folder, name, talk).map(|capture| {
                            let again =
                                (capture.text(talk)).and_then(|text| Capture::read(&text, talk));
                            let same = again.as_ref() == Ok(&capture);
                            Read { capture, same }
                        });
                        read.push(((*name).clone(), capture));
                    }
                    read
                })
            })
            .collect();
        (reading.into_iter())
            .flat_map(|thread| thread.join().expect("a capture's reading"))
            .collect()
    })
}

/// A capture as `read_captures` read it.
struct Read {
    capture: Capture,
    /// It reads the same once written again.
    same: bool,
}

/// What is wrong with the captures `story` names (`read_captures`).
fn captures_problems(
    story: &Story,
    read: &std::collections::BTreeMap<String, Result<Read, String>>,
) -> Vec<String> {
    let mut problems = Vec::new();
    if story.capture.is_empty() && story.pad_capture.is_empty() {
        return problems;
    }
    for &game in &story.games {
        for (captures_of, pad) in [(&story.capture, false), (&story.pad_capture, true)] {
            let input = if pad { "a pad" } else { "the mouse" };
            let Some(name) = captures_of.get(&game) else {
                problems.push(format!("no capture on {} with {input}", game.key()));
                continue;
            };
            let why = match read.get(name).expect("every story's captures are read") {
                Err(why) => Some(why.clone()),
                Ok(Read { capture, .. }) if capture.game != game => Some(format!(
                    "taken in {}, named for {}",
                    capture.game.key(),
                    game.key()
                )),
                Ok(Read { capture, .. }) if capture.view.pad_playing != pad => Some(format!(
                    "taken with the {}",
                    if pad { "mouse" } else { "pad" }
                )),
                Ok(Read { same, .. }) => {
                    (!same).then(|| "reads otherwise once written".to_string())
                }
            };
            if let Some(why) = why {
                problems.push(format!("{name}: {why}"));
            }
        }
    }
    problems
}
