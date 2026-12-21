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

/// A path as a word of a line, or why it cannot be one.
fn path_word(path: &Path) -> Result<&str, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("the path {} is not UTF-8 text", path.display()))?;
    if text.is_empty() || text.contains(['\t', '\n', '\r']) {
        return Err(format!(
            "the path {text:?} is empty or holds a tab or a line break"
        ));
    }
    Ok(text)
}

impl Request {
    /// The request's line, with its line break.
    pub fn line(&self) -> Result<String, String> {
        Ok(match self {
            Request::Quit => "quit\n".to_string(),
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

    /// The request a line holds, or why it holds none.
    pub fn parse(line: &str) -> Result<Request, String> {
        let words: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
        match words.as_slice() {
            ["quit"] => Ok(Request::Quit),
            ["bake", lights, out, kind, rest @ ..] => {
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
    /// its log.
    pub fn parse(line: &str) -> Option<Answer> {
        let rest = line
            .trim_end_matches(['\r', '\n'])
            .strip_prefix(TAG)?
            .strip_prefix('\t')?;
        let (word, rest) = rest.split_once('\t').unwrap_or((rest, ""));
        match word {
            "ready" => Some(Answer::Ready),
            "baked" => Some(Answer::Baked(rest.parse().unwrap_or(0.0))),
            "failed" => Some(Answer::Failed(rest.to_string())),
            _ => Some(Answer::Failed(format!(
                "an answer that is not understood: {rest}"
            ))),
        }
    }
}

/// The text of an area file (`areas/<module>.toml` in a mod) as a bake
/// that stays open compares it, without its placed lights (`[[light]]`).
/// The bake takes the lights from each request's dump of them, so a lamp's
/// edit needs nothing else made again. It is empty where the file holds
/// nothing else but its schema and its module, as a file that kjk Studio
/// writes for a first lamp does. `None` where the text is not TOML.
pub fn area_file_print(text: &str) -> Option<String> {
    let mut document = text.parse::<toml_edit::DocumentMut>().ok()?;
    document.remove("light");
    let holds_more = (document.iter()).any(|(key, _)| key != "schema_version" && key != "module");
    Some(match holds_more {
        true => document.to_string(),
        false => String::new(),
    })
}

/// The text of a mod's `mod.toml` as a bake that stays open compares it,
/// without its `[capabilities]` table. kjk Studio sets the capabilities
/// from the files the mod holds, such as `areas` with its first area file,
/// and a mod whose capabilities do not match its files is refused when it
/// loads. The files themselves are compared, so the table adds nothing.
/// `None` where the text is not TOML.
pub fn manifest_print(text: &str) -> Option<String> {
    let mut document = text.parse::<toml_edit::DocumentMut>().ok()?;
    document.remove("capabilities");
    Some(document.to_string())
}
