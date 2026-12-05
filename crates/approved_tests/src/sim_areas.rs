//! The areas of the `sim` crate and the references between them
//! (`docs/SIM.md`, section "Areas").
//!
//! `data/sim-areas.json` assigns every file under `crates/sim/src` to one
//! area or to the probes. The counter reads each file as text. It finds the
//! paths that start with `crate::` or `super::`, resolves each one to the
//! file of its module, and records the area of that file. A file counts once
//! for each other area it refers to, however many times it does so.
//!
//! The counter leaves out comments, the inside of string and character
//! literals, and every item marked `#[cfg(feature = "probes")]`. A name that
//! is not a module of the crate root, such as `crate::Command`, is a
//! re-export of `lib.rs` and counts as a reference to the crate root's area.
//! Names that arrive through a glob import or a re-export are not followed,
//! so the counts are a lower bound. `data/sim-area-edges.json` lists the
//! files with `use super::*;` so that this hidden part cannot grow.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

/// The table of areas, relative to the workspace.
pub const AREAS_FILE: &str = "data/sim-areas.json";
/// The pinned counts, relative to the workspace.
pub const EDGES_FILE: &str = "data/sim-area-edges.json";
/// The source folder of `sim`, relative to the workspace.
pub const SIM_SOURCE: &str = "crates/sim/src";
/// The area that every other area may refer to without a pin.
pub const SHARED: &str = "shared";

/// The attribute that marks an item compiled only for the probes, as its
/// tokens. Whitespace may stand between the tokens.
const PROBES_ATTRIBUTE: [&str; 9] = ["#", "[", "cfg", "(", "feature", "=", "\"probes\"", ")", "]"];

const GLOB_IMPORT: &str = "use super::*;";

/// The table of `data/sim-areas.json`.
///
/// An entry that ends with `/` names a module and every module under it,
/// such as `combat/` for `combat/mod.rs` and `combat/saber/duel.rs`. Any
/// other entry names one module, such as `world/locks` for
/// `world/locks.rs`. The crate root `lib.rs` is the entry `lib`. A file is a
/// probe file when a part of its path is `probes` or ends with `_probes`,
/// or when it matches an entry of the `probes` list.
pub struct Areas {
    areas: Vec<(String, Vec<String>)>,
    probes: Vec<String>,
}

fn strings(value: &Value, what: &str) -> Result<Vec<String>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{what} is not a list"))?
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("{what} has an entry that is not text"))
        })
        .collect()
}

fn entry_matches(entry: &str, key: &str) -> bool {
    match entry.strip_suffix('/') {
        Some(folder) => key == folder || key.starts_with(entry),
        None => key == entry || key.strip_suffix("/mod") == Some(entry),
    }
}

/// The key of a file, which is its path under `crates/sim/src` without
/// `.rs`.
fn file_key(path: &str) -> &str {
    path.strip_suffix(".rs").unwrap_or(path)
}

/// The module path of a file key. `lib` is the crate root and `x/mod` is
/// the module `x`.
fn module_of(key: &str) -> Vec<String> {
    if key == "lib" {
        return Vec::new();
    }
    let key = key.strip_suffix("/mod").unwrap_or(key);
    key.split('/').map(str::to_string).collect()
}

impl Areas {
    /// Reads the table from the text of `data/sim-areas.json`.
    pub fn parse(json: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
        let probes = strings(&value["probes"], "probes")?;
        let areas = value["areas"]
            .as_object()
            .ok_or("areas is not an object")?
            .iter()
            .map(|(name, entries)| Ok((name.clone(), strings(entries, name)?)))
            .collect::<Result<Vec<_>, String>>()?;
        if !areas.iter().any(|(name, _)| name == SHARED) {
            return Err(format!("there is no area named {SHARED}"));
        }
        Ok(Self { areas, probes })
    }

    /// The names of the areas in alphabetical order, with `shared` last.
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.areas.iter().map(|(name, _)| name.as_str()).collect();
        names.sort_by_key(|&name| (name == SHARED, name));
        names
    }

    fn is_probe(&self, key: &str) -> bool {
        key.split('/')
            .any(|part| part == "probes" || part.ends_with("_probes"))
            || self.probes.iter().any(|entry| entry_matches(entry, key))
    }

    /// The area of a file key. It is `None` for a probe file, and an error
    /// when no entry or more than one entry matches the file.
    fn area_of(&self, key: &str) -> Result<Option<&str>, String> {
        if self.is_probe(key) {
            return Ok(None);
        }
        let matches: Vec<(&str, &str)> = self
            .areas
            .iter()
            .flat_map(|(name, entries)| entries.iter().map(move |entry| (name, entry)))
            .filter(|(_, entry)| entry_matches(entry, key))
            .map(|(name, entry)| (name.as_str(), entry.as_str()))
            .collect();
        match matches.as_slice() {
            [(name, _)] => Ok(Some(name)),
            [] => Err(format!(
                "{key}.rs has no area. Add it to an area in {AREAS_FILE}."
            )),
            _ => Err(format!(
                "{key}.rs matches more than one entry of {AREAS_FILE}: {matches:?}."
            )),
        }
    }

    /// The entries that match none of the files.
    fn unused_entries<'a>(&'a self, keys: &'a [&str]) -> impl Iterator<Item = &'a str> + 'a {
        self.areas
            .iter()
            .flat_map(|(_, entries)| entries)
            .chain(&self.probes)
            .filter(|entry| !keys.iter().any(|key| entry_matches(entry, key)))
            .map(String::as_str)
    }
}

/// What the counter found in the files of the crate.
#[derive(Debug, Default)]
pub struct Census {
    /// The area of each file that is not a probe file.
    pub area: BTreeMap<String, String>,
    /// For each file, the other areas it refers to and the modules of each
    /// of those areas that it names.
    pub refers: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    /// The files that contain `use super::*;`.
    pub globs: BTreeSet<String>,
}

/// The key of an edge in `data/sim-area-edges.json`.
fn edge_key(from: &str, to: &str) -> String {
    format!("{from} -> {to}")
}

impl Census {
    /// The files of area `from` that refer to area `to`.
    pub fn edge(&self, from: &str, to: &str) -> Vec<&str> {
        self.refers
            .iter()
            .filter(|(file, areas)| areas.contains_key(to) && self.area[*file] == from)
            .map(|(file, _)| file.as_str())
            .collect()
    }

    /// The ordered pairs of different areas that are pinned. An edge into
    /// `shared` is not pinned, and neither is an edge out of it.
    pub fn pinned_pairs<'a>(names: &[&'a str]) -> Vec<(&'a str, &'a str)> {
        let names: Vec<&str> = names
            .iter()
            .copied()
            .filter(|&name| name != SHARED)
            .collect();
        names
            .iter()
            .flat_map(|&from| names.iter().map(move |&to| (from, to)))
            .filter(|(from, to)| from != to)
            .collect()
    }

    /// The text of `data/sim-area-edges.json` that matches this census.
    pub fn pins_json(&self, names: &[&str]) -> String {
        let edges: serde_json::Map<String, Value> = Self::pinned_pairs(names)
            .into_iter()
            .map(|(from, to)| (edge_key(from, to), Value::from(self.edge(from, to).len())))
            .collect();
        let pins = serde_json::json!({ "edges": edges, "glob_imports": self.globs });
        serde_json::to_string_pretty(&pins).expect("the pins are plain JSON") + "\n"
    }

    /// Compares this census with the text of `data/sim-area-edges.json`. An
    /// edge above its pin, an edge below its pin, a new file with
    /// `use super::*;` and a listed file without it are each a problem.
    pub fn check(&self, names: &[&str], pins_json: &str) -> Vec<String> {
        let pins: Value = match serde_json::from_str(pins_json) {
            Ok(pins) => pins,
            Err(error) => return vec![format!("{EDGES_FILE} is not JSON: {error}")],
        };
        let mut problems = Vec::new();
        let pairs = Self::pinned_pairs(names);
        let Some(pinned) = pins["edges"].as_object() else {
            return vec![format!("{EDGES_FILE} has no object named edges.")];
        };
        for key in pinned.keys() {
            if !pairs.iter().any(|(from, to)| edge_key(from, to) == *key) {
                problems.push(format!(
                    "{EDGES_FILE} pins {key}, which is not a pair of areas."
                ));
            }
        }
        for (from, to) in pairs {
            let key = edge_key(from, to);
            let files = self.edge(from, to);
            let Some(pin) = pinned.get(&key).and_then(Value::as_u64) else {
                problems.push(format!("{EDGES_FILE} has no number for {key}."));
                continue;
            };
            let count = files.len() as u64;
            if count > pin {
                problems.push(format!(
                    "{count} files of {from} now refer to {to}, more than the {pin} that \
                     {EDGES_FILE} allows. The files are: {}. A new reference from one area \
                     to another needs a reason in the pull request description. Remove the \
                     reference, or raise the number for \"{key}\" and give the reason.",
                    files.join(", ")
                ));
            } else if count < pin {
                problems.push(format!(
                    "Only {count} files of {from} now refer to {to}, fewer than the {pin} in \
                     {EDGES_FILE}. Lower the number for \"{key}\" to {count}, so that it \
                     stays equal to the real count."
                ));
            }
        }
        let listed: BTreeSet<&str> = pins["glob_imports"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        for file in self
            .globs
            .iter()
            .filter(|file| !listed.contains(file.as_str()))
        {
            problems.push(format!(
                "{file} contains `{GLOB_IMPORT}`. Import the names it uses one by one. A glob \
                 import hides which areas a file refers to."
            ));
        }
        for file in listed.iter().filter(|&&file| !self.globs.contains(file)) {
            problems.push(format!(
                "{file} no longer contains `{GLOB_IMPORT}`. Remove it from glob_imports in \
                 {EDGES_FILE}."
            ));
        }
        problems
    }

    /// The table of edge counts as Markdown, one row for each area that
    /// refers and one column for each area referred to.
    pub fn table(&self, names: &[&str]) -> String {
        let mut table = format!("| From \\ to | {} |\n", names.join(" | "));
        table += &format!("|---|{}\n", "---|".repeat(names.len()));
        for from in names {
            let counts: Vec<String> = names
                .iter()
                .map(|to| match from == to {
                    true => "-".to_string(),
                    false => self.edge(from, to).len().to_string(),
                })
                .collect();
            table += &format!("| {from} | {} |\n", counts.join(" | "));
        }
        table
    }
}

/// Reads every `.rs` file under `root`, as paths relative to `root` with
/// `/` between their parts, sorted.
pub fn read_tree(root: &Path) -> std::io::Result<Vec<(String, String)>> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let relative = path.strip_prefix(root).expect("the walk stays under root");
                let parts: Vec<_> = relative.iter().map(|part| part.to_string_lossy()).collect();
                files.push((parts.join("/"), std::fs::read_to_string(&path)?));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Counts the references between areas in `files`, which are pairs of a
/// path under `crates/sim/src` and its text. The errors name each file
/// without an area, each entry that matches no file, and each path that
/// cannot be resolved.
pub fn census(areas: &Areas, files: &[(String, String)]) -> Result<Census, Vec<String>> {
    let mut problems = Vec::new();
    let keys: Vec<&str> = files.iter().map(|(path, _)| file_key(path)).collect();
    problems.extend(
        areas
            .unused_entries(&keys)
            .map(|entry| format!("The entry {entry} of {AREAS_FILE} matches no file.")),
    );
    let mut area_of = BTreeMap::new();
    for key in &keys {
        match areas.area_of(key) {
            Ok(area) => {
                area_of.insert(module_of(key), area);
            }
            Err(problem) => problems.push(problem),
        }
    }
    let mut census = Census::default();
    for ((path, source), key) in files.iter().zip(&keys) {
        let Some(Some(from)) = area_of.get(&module_of(key)).copied() else {
            continue;
        };
        census.area.insert(path.clone(), from.to_string());
        let refers = census.refers.entry(path.clone()).or_default();
        let found = match references(source, &module_of(key)) {
            Ok(found) => found,
            Err(lines) => {
                problems.extend(lines.into_iter().map(|line| format!("{path}:{line}")));
                continue;
            }
        };
        if found.glob {
            census.globs.insert(path.clone());
        }
        for (line, target) in found.targets {
            let Some(len) = (0..=target.len())
                .rev()
                .find(|&len| area_of.contains_key(&target[..len]))
            else {
                problems.push(format!(
                    "{path}:{line}: the path {} names no file of the crate.",
                    target.join("::")
                ));
                continue;
            };
            let Some(to) = area_of[&target[..len]] else {
                continue;
            };
            if to != from {
                let module = match len {
                    0 => "lib".to_string(),
                    _ => target[..len].join("::"),
                };
                refers.entry(to.to_string()).or_default().insert(module);
            }
        }
    }
    match problems.is_empty() {
        true => Ok(census),
        false => Err(problems),
    }
}

/// The paths one file names, and whether it has a glob import of its
/// parent.
struct Found {
    /// The line and the resolved module path of each reference.
    targets: Vec<(usize, Vec<String>)>,
    glob: bool,
}

/// Finds the paths that start with `crate::` or `super::` in a file whose
/// module path is `module`. The error lists `line: message` for each
/// `super::` that goes above the crate root.
fn references(source: &str, module: &[String]) -> Result<Found, Vec<String>> {
    let mut text = clean(source);
    drop_probe_items(&mut text);
    let glob = String::from_iter(&text).contains(GLOB_IMPORT);
    let mut scan = Scan { text: &text, at: 0 };
    let mut targets = Vec::new();
    let mut problems = Vec::new();
    // Each inline module is its name and the brace depth inside it.
    let mut inline: Vec<(String, usize)> = Vec::new();
    let mut depth = 0;
    while scan.at < text.len() {
        let start = scan.at;
        match text[start] {
            '{' => depth += 1,
            '}' => {
                if inline.last().is_some_and(|(_, inside)| *inside == depth) {
                    inline.pop();
                }
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        if !scan.word_starts() {
            scan.at += 1;
            continue;
        }
        let word = scan.ident().expect("a word starts here");
        if word == "mod" {
            if let Some(name) = scan.ident_after_space() {
                scan.skip_space();
                if scan.peek() == Some('{') {
                    inline.push((name, depth + 1));
                }
            }
            continue;
        }
        let path_start = (word == "crate" || word == "super")
            && start
                .checked_sub(1)
                .is_none_or(|before| text[before] != ':')
            && !scan.visibility_before(start);
        if !path_start || !scan.eat("::") {
            continue;
        }
        let here: Vec<String> = module
            .iter()
            .cloned()
            .chain(inline.iter().map(|(name, _)| name.clone()))
            .collect();
        let mut paths = Vec::new();
        scan.tree(vec![word], &mut paths);
        let line = 1 + text[..start].iter().filter(|&&c| c == '\n').count();
        for path in paths {
            match resolve(&path, &here) {
                Some(target) => targets.push((line, target)),
                None => problems.push(format!(
                    "{line}: the path {} goes above the crate root.",
                    path.join("::")
                )),
            }
        }
    }
    match problems.is_empty() {
        true => Ok(Found { targets, glob }),
        false => Err(problems),
    }
}

/// The module path that `path` names from module `here`, or `None` when a
/// `super` goes above the crate root.
fn resolve(path: &[String], here: &[String]) -> Option<Vec<String>> {
    let mut resolved = match path.first().map(String::as_str) {
        Some("super") => here.to_vec(),
        _ => Vec::new(),
    };
    for segment in path {
        match segment.as_str() {
            "crate" | "self" => {}
            "super" => {
                resolved.pop()?;
            }
            name => resolved.push(name.to_string()),
        }
    }
    Some(resolved)
}

/// The source with its comments blanked and its literals emptied. A newline
/// stays a newline, so lines keep their numbers. Inside a string literal,
/// letters, digits, `_` and spaces stay, so that `"probes"` can still be
/// read, and every other character becomes a space. A character literal
/// becomes spaces between its quotes.
fn clean(source: &str) -> Vec<char> {
    let mut text: Vec<char> = source.chars().collect();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with(&['/', '/']) {
            let end = rest
                .iter()
                .position(|&c| c == '\n')
                .map_or(text.len(), |n| at + n);
            blank(&mut text, at, end);
            at = end;
        } else if rest.starts_with(&['/', '*']) {
            let (mut nesting, mut end) = (0, at);
            while end < text.len() {
                if text[end..].starts_with(&['/', '*']) {
                    nesting += 1;
                    end += 2;
                } else if text[end..].starts_with(&['*', '/']) {
                    nesting -= 1;
                    end += 2;
                    if nesting == 0 {
                        break;
                    }
                } else {
                    end += 1;
                }
            }
            blank(&mut text, at, end);
            at = end;
        } else if let Some(hashes) = string_start(&text, at) {
            let open = at + hashes.map_or(0, |n| n + 1);
            let mut end = open + 1;
            while end < text.len() {
                match (text[end], hashes) {
                    ('\\', None) => end += 1,
                    ('"', None) => break,
                    ('"', Some(n))
                        if text[end + 1..]
                            .iter()
                            .take(n)
                            .filter(|&&c| c == '#')
                            .count()
                            == n =>
                    {
                        break;
                    }
                    _ => {}
                }
                end += 1;
            }
            let len = text.len();
            for c in &mut text[open + 1..end.min(len)] {
                if !is_ident(*c) && *c != ' ' && *c != '\n' {
                    *c = ' ';
                }
            }
            at = end + 1 + hashes.unwrap_or(0);
        } else if text[at] == '\'' {
            let close = match text.get(at + 1) {
                Some('\\') => text
                    .get(at + 3..)
                    .and_then(|rest| rest.iter().position(|&c| c == '\''))
                    .map(|n| at + 3 + n),
                _ => (text.get(at + 2) == Some(&'\'')).then_some(at + 2),
            };
            match close {
                Some(close) => {
                    blank(&mut text, at + 1, close);
                    at = close + 1;
                }
                None => at += 1,
            }
        } else if is_ident(text[at]) {
            while at < text.len() && is_ident(text[at]) {
                at += 1;
            }
        } else {
            at += 1;
        }
    }
    text
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether a string literal starts at `at`. It is `Some(None)` for a plain
/// string and `Some(Some(n))` for a raw string with `n` times `#`. `clean`
/// asks this only where a word starts, so an `r` here is never inside a
/// word.
fn string_start(text: &[char], at: usize) -> Option<Option<usize>> {
    match text[at] {
        '"' => Some(None),
        'r' => {
            let hashes = text[at + 1..].iter().take_while(|&&c| c == '#').count();
            (text.get(at + 1 + hashes) == Some(&'"')).then_some(Some(hashes))
        }
        _ => None,
    }
}

/// Blanks every item marked `#[cfg(feature = "probes")]`, with its other
/// attributes. An item ends at a `;` or, outside angle brackets, a `,` that
/// is not inside brackets of the item. An item with a body ends at the
/// brace that closes it, unless the code goes on after the brace, as in
/// `Foo { .. };` or `if a { .. } else { .. }`. An item also ends where the
/// block around it closes.
fn drop_probe_items(text: &mut [char]) {
    let mut at = 0;
    while at < text.len() {
        let Some(after) = probes_attribute(text, at) else {
            at += 1;
            continue;
        };
        let mut scan = Scan { text, at: after };
        loop {
            scan.skip_space();
            if !(scan.peek() == Some('#') && text.get(scan.at + 1) == Some(&'[')) {
                break;
            }
            scan.at = scan
                .closing(scan.at + 1)
                .map_or(text.len(), |close| close + 1);
        }
        let end = item_end(text, scan.at);
        blank(text, at, end);
        at = end;
    }
}

/// Turns every character from `from` up to `to` into a space, except the
/// newlines.
fn blank(text: &mut [char], from: usize, to: usize) {
    let to = to.min(text.len());
    for c in &mut text[from..to] {
        if *c != '\n' {
            *c = ' ';
        }
    }
}

/// The end of `#[cfg(feature = "probes")]` when it starts at `at`.
fn probes_attribute(text: &[char], at: usize) -> Option<usize> {
    let mut scan = Scan { text, at };
    PROBES_ATTRIBUTE
        .iter()
        .all(|token| scan.eat(token))
        .then_some(scan.at)
}

fn item_end(text: &[char], start: usize) -> usize {
    let (mut depth, mut angle) = (0usize, 0usize);
    let mut at = start;
    while at < text.len() {
        let c = text[at];
        let before = at.checked_sub(1).map(|n| text[n]);
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return at,
            ')' | ']' => depth -= 1,
            '}' => {
                depth -= 1;
                if depth == 0 && !goes_on(text, at + 1) {
                    return at + 1;
                }
            }
            ';' if depth == 0 => return at + 1,
            ',' if depth == 0 && angle == 0 => return at + 1,
            '<' if before.is_some_and(|b| is_ident(b) || b == ':')
                && text.get(at + 1).is_some_and(|&n| n != '=' && n != ' ') =>
            {
                angle += 1
            }
            '>' if angle > 0 && before.is_some_and(|b| b != '-' && b != '=') => angle -= 1,
            _ => {}
        }
        at += 1;
    }
    text.len()
}

/// Whether the expression goes on after a closing brace that ends just
/// before `at`.
fn goes_on(text: &[char], at: usize) -> bool {
    let mut scan = Scan { text, at };
    scan.skip_space();
    matches!(scan.peek(), Some('.' | '?' | ';' | ',' | ')'))
        || scan.ident().as_deref() == Some("else")
}

/// A cursor over cleaned source text.
struct Scan<'a> {
    text: &'a [char],
    at: usize,
}

impl Scan<'_> {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    /// Skips spaces and then `token`, or moves nowhere when `token` does
    /// not come next.
    fn eat(&mut self, token: &str) -> bool {
        let start = self.at;
        self.skip_space();
        let chars: Vec<char> = token.chars().collect();
        if self.text[self.at.min(self.text.len())..].starts_with(&chars) {
            self.at += chars.len();
            true
        } else {
            self.at = start;
            false
        }
    }

    /// Whether an identifier starts at the cursor.
    fn word_starts(&self) -> bool {
        self.peek().is_some_and(|c| c.is_alphabetic() || c == '_')
            && self
                .at
                .checked_sub(1)
                .is_none_or(|before| !is_ident(self.text[before]))
    }

    fn ident(&mut self) -> Option<String> {
        if !self.word_starts() {
            return None;
        }
        let start = self.at;
        while self.peek().is_some_and(is_ident) {
            self.at += 1;
        }
        Some(String::from_iter(&self.text[start..self.at]))
    }

    fn ident_after_space(&mut self) -> Option<String> {
        self.skip_space();
        self.ident()
    }

    /// Whether the word at `start` follows `(in`, as in `pub(in crate::world)`.
    fn visibility_before(&self, start: usize) -> bool {
        let before: String = self.text[..start]
            .iter()
            .rev()
            .filter(|c| !c.is_whitespace())
            .take(3)
            .collect();
        before == "ni("
    }

    /// The index of the bracket that closes the one at `open`.
    fn closing(&self, open: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (at, &c) in self.text.iter().enumerate().skip(open) {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Reads a use tree after `prefix` and its `::`, and adds each path in
    /// it to `paths`. A braced list adds one path for each of its parts.
    fn tree(&mut self, mut prefix: Vec<String>, paths: &mut Vec<Vec<String>>) {
        loop {
            if self.eat("{") {
                while self.at < self.text.len() && !self.eat("}") {
                    let before = self.at;
                    self.tree(prefix.clone(), paths);
                    self.eat(",");
                    if self.at == before {
                        self.at += 1;
                    }
                }
                return;
            }
            if self.eat("*") {
                break;
            }
            match self.ident_after_space() {
                Some(segment) => prefix.push(segment),
                None => break,
            }
            if !self.eat("::") {
                break;
            }
        }
        let before_alias = self.at;
        match self.ident_after_space().as_deref() {
            Some("as") => {
                self.ident_after_space();
            }
            _ => self.at = before_alias,
        }
        paths.push(prefix);
    }
}
