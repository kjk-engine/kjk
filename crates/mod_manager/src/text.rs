//! Text commands, such as `move k1cp after k1r` (plan section 9.2). The fixes
//! of an issue, `kjk mod batch` and the `run` message of `kjk mod serve` use
//! them. A word in double quotes may have spaces. Inside quotes, `\"` stands
//! for a quote and `\\` for a backslash.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::bus::{At, ModCommand, Part, Place};
use crate::{Error, Result, own};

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

/// A number of bytes as a person reads it, such as `300 bytes`, `2.1 KB` or
/// `128 MB`. A KB has 1,024 bytes.
pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} {}", if bytes == 1 { "byte" } else { "bytes" });
    }
    let (mut size, mut unit) = (bytes as f64 / 1024.0, "KB");
    for larger in ["MB", "GB"] {
        // 1,023.96 KB would become "1024.0 KB".
        if size >= 1023.95 {
            (size, unit) = (size / 1024.0, larger);
        }
    }
    let size = format!("{size:.1}");
    format!("{} {unit}", size.strip_suffix(".0").unwrap_or(&size))
}

/// The flags that take a value.
const VALUE_FLAGS: [&str; 8] = [
    "--option", "--at", "--game", "--from", "--name", "--before", "--after", "--take",
];
/// The flags that stand alone.
const SWITCHES: [&str; 2] = ["--off", "--again"];

/// The words of a command line, with the flags taken out.
struct Line {
    args: Vec<String>,
    /// Each flag with its values. A flag that stands alone has none.
    flags: BTreeMap<String, Vec<String>>,
}

impl Line {
    fn split(words: &[String]) -> Result<Line> {
        let mut args = Vec::new();
        let mut flags: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if VALUE_FLAGS.contains(&word.as_str()) {
                let value = words
                    .next()
                    .ok_or_else(|| Error::bad(own!("{word} needs a value")))?;
                flags.entry(word.clone()).or_default().push(value.clone());
            } else if SWITCHES.contains(&word.as_str()) {
                flags.entry(word.clone()).or_default();
            } else if word.starts_with("--") {
                return Err(Error::bad(own!("kjk does not know the flag {word}")));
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
            return Err(Error::bad(
                own!("{command} needs {missing}"; &command, missing),
            ));
        }
        if given.len() > N {
            return Err(Error::bad(own!(
                "{command} takes {N} words, and the line has {}. A name with spaces goes in double quotes.",
                given.len();
                &command
            )));
        }
        Ok(std::array::from_fn(|n| given[n].clone()))
    }

    /// The words after the first `skip` words, at least one of them. `what`
    /// says what each word is.
    fn rest(&self, skip: usize, what: &str) -> Result<Vec<String>> {
        let given = self.args.get(skip..).unwrap_or(&[]);
        if given.is_empty() {
            let command = self.args[..skip.min(self.args.len())].join(" ");
            return Err(Error::bad(own!("{command} needs {what}"; &command, what)));
        }
        Ok(given.to_vec())
    }

    /// Refuses each flag that the command does not take.
    fn only(&self, allowed: &[&str]) -> Result<()> {
        match self
            .flags
            .keys()
            .find(|flag| !allowed.contains(&flag.as_str()))
        {
            Some(flag) => Err(Error::bad(own!("{} does not take {flag}", self.word(0)))),
            None => Ok(()),
        }
    }

    fn flag(&self, flag: &str) -> Option<String> {
        self.flags.get(flag)?.last().cloned()
    }

    /// Every value of `flag`, which can be on the line more than once.
    fn values(&self, flag: &str) -> &[String] {
        self.flags.get(flag).map_or(&[], Vec::as_slice)
    }

    fn switch(&self, flag: &str) -> bool {
        self.flags.contains_key(flag)
    }
}

/// `on` or `off` as a switch.
pub fn on_off(word: &str) -> Result<bool> {
    match word {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(Error::bad("write on or off")),
    }
}

/// Where `move` puts a mod: `before` or `after` the mod `other`, or `top` or
/// `bottom` without another mod.
pub fn place(word: &str, other: Option<String>) -> Result<Place> {
    match (word, other) {
        ("before", Some(other)) => Ok(Place::Before(other)),
        ("after", Some(other)) => Ok(Place::After(other)),
        ("top", None) => Ok(Place::Top),
        ("bottom", None) => Ok(Place::Bottom),
        _ => Err(Error::bad(MOVE_NEEDS)),
    }
}

/// The `group` command `verb` with `words`: the name of the group, and
/// after it the new name or the mods. A word is never a flag, so the name of
/// a group can start with `--`.
pub fn group(verb: &str, words: Vec<String>) -> Result<ModCommand> {
    let mut args = vec!["group".to_string(), verb.to_string()];
    args.extend(words);
    group_of(&Line {
        args,
        flags: BTreeMap::new(),
    })
}

fn group_of(line: &Line) -> Result<ModCommand> {
    match line.word(1) {
        "new" => {
            let [name] = line.fixed(2, [GROUP])?;
            Ok(ModCommand::GroupNew { name })
        }
        "rename" => {
            let [name, to] = line.fixed(2, [GROUP, "a new name"])?;
            Ok(ModCommand::GroupRename { name, to })
        }
        "remove" => {
            let [name] = line.fixed(2, [GROUP])?;
            Ok(ModCommand::GroupRemove { name })
        }
        "add" => {
            let name = (line.args.get(2).cloned())
                .ok_or_else(|| Error::bad("group add needs a group, then one or more mods"))?;
            let mods = line.rest(3, "one or more mods")?;
            Ok(ModCommand::GroupAdd { name, mods })
        }
        _ => Err(Error::bad("group needs new, rename, remove or add")),
    }
}

const MOVE_NEEDS: &str = "move needs a mod name, then before <mod>, after <mod>, top or bottom";

/// The `keep` command that keeps the mod `name` before or after the mod
/// `other`, as `word` says.
pub fn keep(name: String, word: &str, other: String) -> Result<ModCommand> {
    match word {
        "before" => Ok(ModCommand::Keep {
            first: name,
            then: other,
        }),
        "after" => Ok(ModCommand::Keep {
            first: other,
            then: name,
        }),
        _ => Err(Error::bad(
            "keep needs a mod name, then before <mod> or after <mod>",
        )),
    }
}

/// The `patch` command for the two mods `mods`. Each word of `take` is
/// `<field>=<mod>`. The name of a mod can contain `=`.
pub fn patch(mods: Vec<String>, take: &[String], again: bool) -> Result<ModCommand> {
    let take = (take.iter())
        .map(|word| {
            // The longest name counts, because one name can be the end of the
            // other one.
            let by_name = (mods.iter())
                .filter_map(|name| {
                    let at = word.len().checked_sub(name.len())?;
                    let (field, from) = (word.get(..at)?, word.get(at..)?);
                    from.eq_ignore_ascii_case(name).then_some(())?;
                    Some((field.strip_suffix('=')?, from))
                })
                .max_by_key(|(_, from)| from.len());
            let (field, from) = (by_name.or_else(|| word.rsplit_once('=')))
                .filter(|(field, from)| !field.is_empty() && !from.is_empty())
                .ok_or_else(|| {
                    Error::bad(own!("--take expects <field>=<mod>, not {}.", quote(word)))
                })?;
            Ok((field.to_string(), from.to_string()))
        })
        .collect::<Result<_>>()?;
    Ok(ModCommand::Patch {
        mods: crate::patch::two_mods(mods)?,
        take,
        again,
    })
}

/// The part of the game that `foundation` names: `ja`, `override` or
/// `workshop`.
pub fn part(word: &str) -> Result<Part> {
    match word {
        "ja" => Ok(Part::Ja),
        "override" => Ok(Part::Override),
        "workshop" => Ok(Part::Workshop),
        _ => Err(Error::bad("foundation needs ja, override or workshop")),
    }
}

/// The word that `combat-mode` takes for a profile without a combat mode of
/// its own, so that the game plays the mode of its settings.
pub const FROM_SETTINGS: &str = "settings";

/// The `combat-mode` command with the mode `word`, or the one that removes
/// the profile's mode for [`FROM_SETTINGS`].
pub fn combat_mode(word: String) -> ModCommand {
    ModCommand::CombatMode {
        mode: (word != FROM_SETTINGS).then_some(word),
    }
}

/// Where `workshop move` puts an item: before or after another item.
pub fn workshop_place(before: Option<String>, after: Option<String>) -> Result<Place> {
    match (before, after) {
        (Some(other), None) => Ok(Place::Before(other)),
        (None, Some(other)) => Ok(Place::After(other)),
        _ => Err(Error::bad(
            "workshop move needs an item, then --before <item> or --after <item>",
        )),
    }
}

fn workshop_of(line: &Line) -> Result<ModCommand> {
    match line.word(1) {
        word @ ("on" | "off") => {
            let on = on_off(word)?;
            let [item] = line.fixed(2, [ITEM])?;
            line.only(&[])?;
            Ok(ModCommand::WorkshopItem { item, on })
        }
        "move" => {
            let [item] = line.fixed(2, [ITEM])?;
            let to = workshop_place(line.flag("--before"), line.flag("--after"))?;
            Ok(ModCommand::WorkshopMove { item, to })
        }
        _ => Err(Error::bad("workshop needs on, off or move")),
    }
}

/// Where `add` puts a mod: `suggested`, which is also the default, or `end`.
pub fn at(word: Option<&str>) -> Result<At> {
    match word {
        None | Some("suggested") => Ok(At::Suggested),
        Some("end") => Ok(At::End),
        Some(other) => Err(Error::bad(own!(
            "--at {} is not suggested or end",
            quote(other)
        ))),
    }
}

const MOD: &str = "a mod name";
const PROFILE: &str = "a profile";
const NAME: &str = "a name";
const GROUP: &str = "a group";
const ITEM: &str = "the ID of a Steam Workshop item";
const BEFORE_OR_AFTER: [&str; 3] = [MOD, "before or after", "a second mod name"];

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
        .map(|line| parse(line).map_err(|error| Error::bad(own!("{line}: {}", error.message))))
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
            let cmd = ModCommand::Add {
                path: PathBuf::from(path),
                option: line.flag("--option"),
                off: line.switch("--off"),
                at: at(line.flag("--at").as_deref())?,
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
            let (name, to) = match line.word(2) {
                "before" | "after" => {
                    let [name, word, other] = line.fixed(1, BEFORE_OR_AFTER)?;
                    (name, place(&word, Some(other))?)
                }
                "top" | "bottom" => {
                    let [name, word] = line.fixed(1, [MOD, "top or bottom"])?;
                    (name, place(&word, None)?)
                }
                _ => return Err(Error::bad(MOVE_NEEDS)),
            };
            (ModCommand::Move { name, to }, &[])
        }
        "keep" => {
            let [name, word, other] = line.fixed(1, BEFORE_OR_AFTER)?;
            (keep(name, &word, other)?, &[])
        }
        verb @ ("ignore" | "unignore") => {
            let code = line.args.get(1).cloned().ok_or_else(|| {
                Error::bad(own!("{verb} needs a warning code and one or more mods"))
            })?;
            let mods = line.rest(2, "one or more mods")?;
            let cmd = if verb == "ignore" {
                ModCommand::Ignore { code, mods }
            } else {
                ModCommand::Unignore { code, mods }
            };
            (cmd, &[])
        }
        "option" => {
            let [name, key, value] = line.fixed(1, [MOD, "an option name", "a value"])?;
            (ModCommand::Option { name, key, value }, &[])
        }
        "prefer" => {
            let [name, file] = line.fixed(1, [MOD, "a file name"])?;
            (ModCommand::Prefer { name, file }, &[])
        }
        "patch" => {
            let mods = line.fixed(1, [MOD, "a second mod name"])?;
            let cmd = patch(mods.to_vec(), line.values("--take"), line.switch("--again"))?;
            (cmd, &["--take", "--again"])
        }
        "foundation" => {
            let [word, on] = line.fixed(1, ["ja, override or workshop", "on or off"])?;
            let cmd = ModCommand::Foundation {
                part: part(&word)?,
                on: on_off(&on)?,
            };
            (cmd, &[])
        }
        "combat-mode" => {
            let [word] = line.fixed(1, ["ja, advanced, classic, a mod ID or settings"])?;
            (combat_mode(word), &[])
        }
        "workshop" => (workshop_of(&line)?, &["--before", "--after"]),
        "group" => (group_of(&line)?, &[]),
        "ungroup" => {
            let mods = line.rest(1, "one or more mods")?;
            (ModCommand::Ungroup { mods }, &[])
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
            "import" => {
                let [path] = line.fixed(2, ["a profile file"])?;
                (
                    ModCommand::ProfileImport {
                        path: PathBuf::from(path),
                        name: line.flag("--name"),
                    },
                    &["--name"],
                )
            }
            _ => {
                return Err(Error::bad(
                    "profile needs new, copy, use, rename, delete or import",
                ));
            }
        },
        "" => return Err(Error::bad("the line has no command")),
        other => return Err(Error::bad(own!("{} is not a mod command", quote(other)))),
    };
    line.only(flags)?;
    Ok(cmd)
}
