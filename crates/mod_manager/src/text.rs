//! Text commands, such as `move k1cp after k1r` (plan section 9.2). The fixes
//! of an issue, `kjk mod batch` and the `run` message of `kjk mod serve` use
//! them. A word in double quotes may have spaces. Inside quotes, `\"` stands
//! for a quote and `\\` for a backslash.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::bus::{At, ModCommand, Part, Place};
use crate::{Error, Result};

/// The words of `line`.
pub fn tokens(line: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut word = String::new();
        if c == '"' {
            chars.next();
            loop {
                match chars.next() {
                    Some('"') => break,
                    Some('\\') => match chars.next() {
                        Some(escaped @ ('"' | '\\')) => word.push(escaped),
                        Some(other) => {
                            word.push('\\');
                            word.push(other);
                        }
                        None => return Err(Error::bad("the line ends inside quotes")),
                    },
                    Some(other) => word.push(other),
                    None => return Err(Error::bad("the line ends inside quotes")),
                }
            }
        } else {
            while let Some(&c) = chars.peek().filter(|c| !c.is_whitespace()) {
                word.push(c);
                chars.next();
            }
        }
        words.push(word);
    }
    Ok(words)
}

/// The command of one text line.
pub fn parse(line: &str) -> Result<ModCommand> {
    parse_words(&tokens(line)?)
}

/// `word` as one word of a text command. A word with spaces, quotes or
/// backslashes goes in double quotes, so that [`tokens`] reads it back.
pub fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && !word
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '\\');
    if plain {
        return word.to_string();
    }
    let mut quoted = String::from("\"");
    for c in word.chars() {
        if c == '"' || c == '\\' {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// The flags that take a value.
const VALUE_FLAGS: [&str; 4] = ["--option", "--at", "--game", "--from"];
/// The flags that stand alone.
const SWITCHES: [&str; 1] = ["--off"];

/// The words of a command line, with the flags taken out.
struct Line {
    args: Vec<String>,
    flags: BTreeMap<String, Option<String>>,
}

impl Line {
    fn split(words: &[String]) -> Result<Line> {
        let mut args = Vec::new();
        let mut flags = BTreeMap::new();
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if VALUE_FLAGS.contains(&word.as_str()) {
                let value = words
                    .next()
                    .ok_or_else(|| Error::bad(format!("{word} needs a value")))?;
                flags.insert(word.clone(), Some(value.clone()));
            } else if SWITCHES.contains(&word.as_str()) {
                flags.insert(word.clone(), None);
            } else if word.starts_with("--") {
                return Err(Error::bad(format!("kjk does not know the flag {word}")));
            } else {
                args.push(word.clone());
            }
        }
        Ok(Line { args, flags })
    }

    /// The word at `n`, or an empty word.
    fn word(&self, n: usize) -> &str {
        self.args.get(n).map_or("", String::as_str)
    }

    /// The words after the first `skip` words. There must be one word for
    /// each entry of `names`, which say what each word is.
    fn fixed<const N: usize>(&self, skip: usize, names: [&str; N]) -> Result<[String; N]> {
        let command = self.args[..skip.min(self.args.len())].join(" ");
        let given = self.args.get(skip..).unwrap_or(&[]);
        if let Some(missing) = names.get(given.len()) {
            return Err(Error::bad(format!("{command} needs {missing}")));
        }
        if given.len() > N {
            return Err(Error::bad(format!(
                "{command} takes {N} words, and the line has {}. A name with spaces goes in double quotes.",
                given.len()
            )));
        }
        Ok(std::array::from_fn(|n| given[n].clone()))
    }

    /// Refuses each flag that the command does not take.
    fn only(&self, allowed: &[&str]) -> Result<()> {
        match self
            .flags
            .keys()
            .find(|flag| !allowed.contains(&flag.as_str()))
        {
            Some(flag) => Err(Error::bad(format!("{} does not take {flag}", self.word(0)))),
            None => Ok(()),
        }
    }

    fn flag(&self, flag: &str) -> Option<String> {
        self.flags.get(flag).cloned().flatten()
    }

    fn switch(&self, flag: &str) -> bool {
        self.flags.contains_key(flag)
    }
}

fn on_off(word: &str) -> Result<bool> {
    match word {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(Error::bad("write on or off")),
    }
}

const MOD: &str = "a mod name";
const PROFILE: &str = "a profile";
const NAME: &str = "a name";

/// The words `<mod> before <mod>` or `<mod> after <mod>` after the command
/// word, as the first mod and its place beside the other mod. A line with
/// another second word answers `None`.
fn beside(line: &Line) -> Result<Option<(String, Place)>> {
    let place: fn(String) -> Place = match line.word(2) {
        "before" => Place::Before,
        "after" => Place::After,
        _ => return Ok(None),
    };
    let [name, _, other] = line.fixed(1, [MOD, "before or after", "a second mod name"])?;
    Ok(Some((name, place(other))))
}

/// The commands of a batch: one command per line. Empty lines, lines that
/// start with `#`, and the lines `begin` and `end` are skipped. The batch
/// applies as one revision, all of its commands or none of them.
pub fn parse_batch<'a>(lines: impl IntoIterator<Item = &'a str>) -> Result<Vec<ModCommand>> {
    let commands: Vec<ModCommand> = lines
        .into_iter()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty() && !line.starts_with('#') && !matches!(*line, "begin" | "end")
        })
        .map(|line| parse(line).map_err(|error| Error::bad(format!("{line}: {}", error.message))))
        .collect::<Result<_>>()?;
    if commands.is_empty() {
        return Err(Error::bad("the batch has no commands"));
    }
    Ok(commands)
}

/// The command of a line's words.
pub fn parse_words(words: &[String]) -> Result<ModCommand> {
    let line = Line::split(words)?;
    let (cmd, flags): (ModCommand, &[&str]) = match line.word(0) {
        "add" => {
            let [path] = line.fixed(1, ["a path"])?;
            let at = match line.flag("--at").as_deref() {
                None | Some("suggested") => At::Suggested,
                Some("end") => At::End,
                Some(other) => {
                    return Err(Error::bad(format!("--at {other} is not suggested or end")));
                }
            };
            let cmd = ModCommand::Add {
                path: PathBuf::from(path),
                option: line.flag("--option"),
                off: line.switch("--off"),
                at,
            };
            (cmd, &["--option", "--off", "--at"])
        }
        verb @ ("enable" | "disable" | "remove" | "pin" | "unpin") => {
            let [name] = line.fixed(1, [MOD])?;
            let cmd = match verb {
                "enable" => ModCommand::Enable { name },
                "disable" => ModCommand::Disable { name },
                "remove" => ModCommand::Remove { name },
                "pin" => ModCommand::Pin { name },
                _ => ModCommand::Unpin { name },
            };
            (cmd, &[])
        }
        "move" => {
            let (name, to) = match (beside(&line)?, line.word(2)) {
                (Some(found), _) => found,
                (None, "top" | "bottom") => {
                    let [name, to] = line.fixed(1, [MOD, "top or bottom"])?;
                    let to = if to == "top" {
                        Place::Top
                    } else {
                        Place::Bottom
                    };
                    (name, to)
                }
                _ => {
                    return Err(Error::bad(
                        "move needs a mod name, then before <mod>, after <mod>, top or bottom",
                    ));
                }
            };
            (ModCommand::Move { name, to }, &[])
        }
        "keep" => {
            let (first, then) = match beside(&line)? {
                Some((name, Place::Before(other))) => (name, other),
                Some((name, Place::After(other))) => (other, name),
                _ => {
                    return Err(Error::bad(
                        "keep needs a mod name, then before <mod> or after <mod>",
                    ));
                }
            };
            (ModCommand::Keep { first, then }, &[])
        }
        "option" => {
            let [name, key, value] = line.fixed(1, [MOD, "an option name", "a value"])?;
            (ModCommand::Option { name, key, value }, &[])
        }
        "prefer" => {
            let [name, file] = line.fixed(1, [MOD, "a file name"])?;
            (ModCommand::Prefer { name, file }, &[])
        }
        "foundation" => {
            let [part, on] = line.fixed(1, ["ja, override or workshop", "on or off"])?;
            let part = match part.as_str() {
                "ja" => Part::Ja,
                "override" => Part::Override,
                "workshop" => Part::Workshop,
                _ => return Err(Error::bad("foundation needs ja, override or workshop")),
            };
            let on = on_off(&on)?;
            (ModCommand::Foundation { part, on }, &[])
        }
        verb @ ("lock" | "unlock" | "undo" | "redo") => {
            let [] = line.fixed(1, [])?;
            let cmd = match verb {
                "lock" => ModCommand::Lock { on: true },
                "unlock" => ModCommand::Lock { on: false },
                "undo" => ModCommand::Undo,
                _ => ModCommand::Redo,
            };
            (cmd, &[])
        }
        "restore" => {
            let [rev] = line.fixed(1, ["a revision number"])?;
            let rev = rev
                .parse()
                .map_err(|_| Error::bad("restore needs a revision number"))?;
            (ModCommand::Restore { rev }, &[])
        }
        "library" if line.word(1) == "delete" => {
            let [key] = line.fixed(2, ["a library entry"])?;
            (ModCommand::LibraryDelete { key }, &[])
        }
        "profile" => match line.word(1) {
            "new" => {
                let [name] = line.fixed(2, [NAME])?;
                let game = line
                    .flag("--game")
                    .ok_or_else(|| Error::bad("profile new needs --game k1 or --game tsl"))?;
                let from = line.flag("--from");
                (
                    ModCommand::ProfileNew { name, game, from },
                    &["--game", "--from"],
                )
            }
            "copy" => {
                let [from, name] = line.fixed(2, ["the profile to copy", NAME])?;
                (ModCommand::ProfileCopy { from, name }, &[])
            }
            "use" => {
                let [slug] = line.fixed(2, [PROFILE])?;
                (ModCommand::ProfileUse { slug }, &[])
            }
            "rename" => {
                let [slug, name] = line.fixed(2, [PROFILE, NAME])?;
                (ModCommand::ProfileRename { slug, name }, &[])
            }
            "delete" => {
                let [slug] = line.fixed(2, [PROFILE])?;
                (ModCommand::ProfileDelete { slug }, &[])
            }
            _ => return Err(Error::bad("profile needs new, copy, use, rename or delete")),
        },
        "" => return Err(Error::bad("the line has no command")),
        other => return Err(Error::bad(format!("{} is not a mod command", quote(other)))),
    };
    line.only(flags)?;
    Ok(cmd)
}
