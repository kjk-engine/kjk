//! The lines that kjk Studio and a bake that stays open for its area (`kjk
//! detail-bake --serve`) send each other. Studio writes one request a line
//! on the bake's input. The bake answers each request with one line on its
//! output, among the lines of its log. Both sides read and write the lines
//! here, so they cannot drift apart.
//!
//! A line's words are separated by tabs. A path is written as its text,
//! which must be UTF-8 and hold no tab and no line break. A path that is
//! not is refused before anything is sent (`Request::line`).

use std::path::{Path, PathBuf};

/// The first word of each line the bake answers with. The bake's other
/// lines are its log.
pub const TAG: &str = "detail-bake-serve";

/// What a request does with the rooms' levels.
#[derive(Debug, Clone, PartialEq)]
pub enum RequestLevels {
    /// The levels come from the bake's own options.
    FromOptions,
    /// The rooms are held to the levels of this file (`--levels`).
    File(PathBuf),
    /// The bake works out the levels itself (`--levels-of`) and writes them
    /// to this file (`--levels-out`).
    WorkOutInto(PathBuf),
}

/// A request to a bake that stays open.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// Bake from the lights' dump `lights` into the folder `out`.
    Bake {
        lights: PathBuf,
        out: PathBuf,
        levels: RequestLevels,
    },
    /// Light the bakes after this with other suns and another soft light than
    /// the bake's own `--sun`, given in the same numbers. The bake answers
    /// nothing to it, and refuses the next bake when it cannot read the
    /// numbers. kjk Studio sends it
    /// before each bake of an area with suns, so the bake stays open while a
    /// sun moves.
    Suns(String),
    /// End the bake that stays open.
    Quit,
}

/// A bake's answer to a request, or the line it writes once it is ready.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// The bake is open and reads requests.
    Ready,
    /// The request was baked, in this many seconds.
    Baked(f64),
    /// The request failed, or the bake could not open, for this reason.
    Failed(String),
}

/// Why a path's text cannot be a word of a line, or `None` where it can.
fn unfit_path(text: &str) -> Option<String> {
    (text.is_empty() || text.contains(['\t', '\n', '\r']))
        .then(|| format!("the path {text:?} is empty or holds a tab or a line break"))
}

/// A path as a word of a line, or why it cannot be one.
fn path_word(path: &Path) -> Result<&str, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("the path {} is not UTF-8 text", path.display()))?;
    match unfit_path(text) {
        Some(why) => Err(why),
        None => Ok(text),
    }
}

impl Request {
    /// The request's line, with its line break.
    pub fn line(&self) -> Result<String, String> {
        Ok(match self {
            Request::Quit => "quit\n".to_string(),
            Request::Suns(numbers) => {
                if numbers.is_empty() || numbers.contains(['\t', '\n', '\r']) {
                    return Err(format!("the suns {numbers:?} are not numbers"));
                }
                format!("suns\t{numbers}\n")
            }
            Request::Bake {
                lights,
                out,
                levels,
            } => {
                let (kind, path) = match levels {
                    RequestLevels::FromOptions => ("options", None),
                    RequestLevels::File(path) => ("file", Some(path)),
                    RequestLevels::WorkOutInto(path) => ("work-out", Some(path)),
                };
                let mut words = vec!["bake", path_word(lights)?, path_word(out)?, kind];
                if let Some(path) = path {
                    words.push(path_word(path)?);
                }
                format!("{}\n", words.join("\t"))
            }
        })
    }

    /// The request a line holds, or why it holds none. A path must be one
    /// that `Request::line` writes.
    pub fn parse(line: &str) -> Result<Request, String> {
        let words: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
        match words.as_slice() {
            ["quit"] => Ok(Request::Quit),
            ["suns", numbers] if !numbers.is_empty() => Ok(Request::Suns(numbers.to_string())),
            ["bake", lights, out, kind, rest @ ..] => {
                if let Some(why) = [lights, out]
                    .into_iter()
                    .chain(rest)
                    .find_map(|path| unfit_path(path))
                {
                    return Err(format!("the request's {why}: {line}"));
                }
                let levels = match (*kind, rest) {
                    ("options", []) => RequestLevels::FromOptions,
                    ("file", [path]) => RequestLevels::File(PathBuf::from(path)),
                    ("work-out", [path]) => RequestLevels::WorkOutInto(PathBuf::from(path)),
                    _ => return Err(format!("the request's levels are not understood: {line}")),
                };
                Ok(Request::Bake {
                    lights: PathBuf::from(lights),
                    out: PathBuf::from(out),
                    levels,
                })
            }
            _ => Err(format!("the line is not a request: {line}")),
        }
    }
}

impl Answer {
    /// The answer's line, with its line break. A reason's tabs and line
    /// breaks become spaces.
    pub fn line(&self) -> String {
        match self {
            Answer::Ready => format!("{TAG}\tready\n"),
            Answer::Baked(seconds) => format!("{TAG}\tbaked\t{seconds:.3}\n"),
            Answer::Failed(why) => {
                format!("{TAG}\tfailed\t{}\n", why.replace(['\t', '\n', '\r'], " "))
            }
        }
    }

    /// The answer a line of the bake's output holds. `None` for a line of
    /// its log. A line that starts with `TAG` but is not an answer that
    /// `Answer::line` writes gives the reason it is not understood.
    pub fn parse(line: &str) -> Option<Result<Answer, String>> {
        let rest = line
            .trim_end_matches(['\r', '\n'])
            .strip_prefix(TAG)?
            .strip_prefix('\t')?;
        let words: Vec<&str> = rest.splitn(2, '\t').collect();
        let seconds = |text: &str| {
            text.parse::<f64>()
                .ok()
                .filter(|s| s.is_finite() && *s >= 0.0)
        };
        Some(match words.as_slice() {
            ["ready"] => Ok(Answer::Ready),
            ["baked", time] => match seconds(time) {
                Some(seconds) => Ok(Answer::Baked(seconds)),
                None => Err(format!(
                    "the bake's time {time:?} is not a number of seconds"
                )),
            },
            ["failed", why] => Ok(Answer::Failed(why.to_string())),
            _ => Err(format!("the answer {rest:?} is not understood")),
        })
    }
}
