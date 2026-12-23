//! The areas of the `sim` crate and the references between them
//! (`docs/SIM.md`, section "Areas").
//!
//! `data/sim-areas.json` assigns every file under `crates/sim/src` to one
//! area or to the probes. The counter reads each file with the Rust parser
//! `syn` and removes every item, statement, field, match arm and list
//! element marked `#[cfg(feature = "probes")]`. It then reads the paths of
//! the file, in `use` lines, in code and in the bodies of macros. A path
//! counts when it starts with `crate`, `super` or `self`, with a module of
//! the file's own module, or with a name that the module imports. The
//! counter resolves each path to the module it names, and records the area
//! of that module. A file counts once for each other area it refers to,
//! however many times it does so.
//!
//! A name that a module imports with `use` is followed to the module it
//! comes from. `crate::party::Party` therefore resolves through the line
//! `pub use world::party;` of `lib.rs` to `world/party.rs`. A path that names
//! the crate root and then a name the root neither declares nor imports is
//! an error. Names that arrive through a glob import are not followed, so
//! the counts are a lower bound. `data/sim-area-edges.json` lists the files
//! with a glob import of a module of the crate, so that this hidden part
//! cannot grow.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use quote::ToTokens;
use serde_json::Value;
use syn::punctuated::Punctuated;
use syn::visit_mut::{self, VisitMut};
use syn::{Attribute, Expr, ImplItem, Item, Meta, Stmt, TraitItem, UseTree};

/// The table of areas, relative to the workspace.
pub const AREAS_FILE: &str = "data/sim-areas.json";
/// The pinned counts, relative to the workspace.
pub const EDGES_FILE: &str = "data/sim-area-edges.json";
/// The source folder of `sim`, relative to the workspace.
pub const SIM_SOURCE: &str = "crates/sim/src";
/// The area that every other area may refer to without a pin.
pub const SHARED: &str = "shared";

/// The most imports one path may pass through before the counter calls it
/// a loop.
const MOST_HOPS: usize = 16;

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

/// The name of a module path in messages, `lib` for the crate root.
fn module_name(module: &[String]) -> String {
    match module.is_empty() {
        true => "lib".to_string(),
        false => module.join("::"),
    }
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

    /// Whether the file at `path`, under `crates/sim/src`, is a probe file.
    pub fn is_probe_file(&self, path: &str) -> bool {
        let key = file_key(path);
        key.split('/')
            .any(|part| part == "probes" || part.ends_with("_probes"))
            || self.probes.iter().any(|entry| entry_matches(entry, key))
    }

    /// The area of a file key. It is `None` for a probe file, and an error
    /// when no entry or more than one entry matches the file.
    fn area_of(&self, key: &str) -> Result<Option<&str>, String> {
        if self.is_probe_file(key) {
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
    /// The files with a glob import of a module of the crate.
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
    /// edge above its pin, an edge below its pin, a new file with a glob
    /// import and a listed file without one are each a problem.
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
                let named: Vec<String> = files
                    .iter()
                    .map(|file| {
                        let modules = &self.refers[*file][to];
                        let modules: Vec<&str> = modules.iter().map(String::as_str).collect();
                        format!("{file} (names {})", modules.join(", "))
                    })
                    .collect();
                problems.push(format!(
                    "{count} files of {from} now refer to {to}, more than the {pin} that \
                     {EDGES_FILE} allows. The files are: {}. A new reference from one area \
                     to another needs a reason in the pull request description. Remove the \
                     reference, or raise the number for \"{key}\" and give the reason.",
                    named.join(", ")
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
                "{file} has a glob import of a module of the crate, such as `use super::*;`. \
                 Import the names it uses one by one. A glob import hides which areas a \
                 file refers to."
            ));
        }
        for file in listed.iter().filter(|&&file| !self.globs.contains(file)) {
            problems.push(format!(
                "{file} no longer has a glob import of a module of the crate. Remove it from \
                 glob_imports in {EDGES_FILE}."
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
/// `/` between their parts, sorted. A file for which `skip` is true is
/// listed with no text and is not read.
pub fn read_tree(
    root: &Path,
    skip: impl Fn(&str) -> bool,
) -> std::io::Result<Vec<(String, String)>> {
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
                let relative = parts.join("/");
                let text = match skip(&relative) {
                    true => String::new(),
                    false => std::fs::read_to_string(&path)?,
                };
                files.push((relative, text));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// What a module declares: the names its `use` lines import, with the path
/// each one names, and the names of its own items.
#[derive(Debug, Default)]
struct Declared {
    imports: BTreeMap<String, Vec<String>>,
    names: BTreeSet<String>,
}

/// A module of the crate, which is a file or an inline `mod x { .. }`.
#[derive(Debug, Default)]
struct Module {
    /// The area, or `None` in a probe file.
    area: Option<String>,
    declared: Declared,
}

/// A path that one file names.
struct Reference {
    line: usize,
    /// The module in which the path stands.
    here: Vec<String>,
    path: Vec<String>,
    /// Whether the path ends a `use` line with `*`.
    glob: bool,
}

/// Where a path leads.
struct Located {
    module: Vec<String>,
    /// Whether the path names the module itself rather than a name in it.
    whole: bool,
}

/// Counts the references between areas in `files`, which are pairs of a
/// path under `crates/sim/src` and its text. The errors name each file
/// without an area, each entry that matches no file, each file that does
/// not parse, and each path that cannot be resolved.
pub fn census(areas: &Areas, files: &[(String, String)]) -> Result<Census, Vec<String>> {
    let mut problems = Vec::new();
    let keys: Vec<&str> = files.iter().map(|(path, _)| file_key(path)).collect();
    problems.extend(
        areas
            .unused_entries(&keys)
            .map(|entry| format!("The entry {entry} of {AREAS_FILE} matches no file.")),
    );
    let mut modules: BTreeMap<Vec<String>, Module> = BTreeMap::new();
    let mut read = Vec::new();
    for ((path, source), key) in files.iter().zip(&keys) {
        let area = match areas.area_of(key) {
            Ok(area) => area.map(str::to_string),
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        let module = module_of(key);
        modules.insert(
            module.clone(),
            Module {
                area: area.clone(),
                ..Module::default()
            },
        );
        let Some(area) = area else {
            continue;
        };
        match outline(source, &module) {
            Ok((declared, references)) => {
                for (inner, declared) in declared {
                    let area = Some(area.clone());
                    modules.insert(inner, Module { area, declared });
                }
                read.push((path, area, references));
            }
            Err(lines) => problems.extend(lines.into_iter().map(|line| format!("{path}:{line}"))),
        }
    }
    let mut census = Census::default();
    for (path, from, references) in read {
        census.area.insert(path.clone(), from.clone());
        let refers = census.refers.entry(path.clone()).or_default();
        for reference in references {
            let mut through = Vec::new();
            match locate(&modules, &reference.here, &reference.path, &mut through) {
                Ok(Some(located)) => {
                    if reference.glob && located.whole {
                        census.globs.insert(path.clone());
                    }
                    through.push(located.module);
                }
                Ok(None) => {}
                Err(problem) => {
                    problems.push(format!("{path}:{}: {problem}", reference.line));
                    continue;
                }
            }
            for module in through {
                if let Some(to) = modules[&module].area.as_ref().filter(|&to| *to != from) {
                    refers
                        .entry(to.clone())
                        .or_default()
                        .insert(module_name(&module));
                }
            }
        }
    }
    match problems.is_empty() {
        true => Ok(census),
        false => Err(problems),
    }
}

/// The module that `path`, standing in module `here`, leads to. It is
/// `None` for a path into another crate or to an item of a function. Each
/// module whose import the path passes through is added to `through`, so
/// that `crate::motion::HALF_WIDTH` counts as a reference to `motion` even
/// though `motion` imports the constant from another crate.
fn locate(
    modules: &BTreeMap<Vec<String>, Module>,
    here: &[String],
    path: &[String],
    through: &mut Vec<Vec<String>>,
) -> Result<Option<Located>, String> {
    let shown = path.join("::");
    if through.len() > MOST_HOPS {
        return Err(format!(
            "the path {shown} passes through more than {MOST_HOPS} imports."
        ));
    }
    let Some(first) = path.first() else {
        return Ok(None);
    };
    let declared = |module: &[String]| modules.get(module).map(|module| &module.declared);
    let mut whole: Vec<String> = match first.as_str() {
        "crate" => Vec::new(),
        "super" | "self" => here.to_vec(),
        name => {
            let child = [here, std::slice::from_ref(first)].concat();
            if modules.contains_key(&child) {
                here.to_vec()
            } else if let Some(import) = declared(here).and_then(|d| d.imports.get(name)) {
                let path = [import.as_slice(), &path[1..]].concat();
                through.push(here.to_vec());
                return locate(modules, here, &path, through);
            } else {
                return Ok(None);
            }
        }
    };
    let skip = usize::from(first == "crate");
    for segment in &path[skip..] {
        match segment.as_str() {
            "self" => {}
            "super" => {
                if whole.pop().is_none() {
                    return Err(format!("the path {shown} goes above the crate root."));
                }
            }
            name => whole.push(name.to_string()),
        }
    }
    let len = (0..=whole.len())
        .rev()
        .find(|&len| modules.contains_key(&whole[..len]))
        .ok_or_else(|| format!("the path {shown} starts outside the crate's modules."))?;
    let module = &whole[..len];
    if let Some(next) = whole.get(len) {
        let declared = declared(module).expect("the module was found above");
        if let Some(import) = declared.imports.get(next) {
            let path = [import.as_slice(), &whole[len + 1..]].concat();
            through.push(module.to_vec());
            return locate(modules, module, &path, through);
        }
        if module.is_empty() && !declared.names.contains(next) {
            return Err(format!(
                "the path {shown} names {next}, which the crate root neither declares nor \
                 imports."
            ));
        }
    }
    Ok(Some(Located {
        module: module.to_vec(),
        whole: len == whole.len(),
    }))
}

/// What one file declares, for itself and for each of its inline modules
/// with the module path of each, and the paths the file names.
type Outline = (Vec<(Vec<String>, Declared)>, Vec<Reference>);

/// Reads one file of module `module`. It returns what the file and each of
/// its inline modules declare, with the module path of each, and the paths
/// the file names. The error lists `line: message` for a file that does not
/// parse and for a probe item that the counter cannot remove.
fn outline(source: &str, module: &[String]) -> Result<Outline, Vec<String>> {
    let file = parse_without_probes(source).map_err(|error| vec![error])?;
    let mut declared = Vec::new();
    declare(&file.items, &mut module.to_vec(), &mut declared);
    let mut scan = Scan::default();
    scan.stream(file.into_token_stream(), &mut module.to_vec());
    match scan.problems.is_empty() {
        true => Ok((declared, scan.references)),
        false => Err(scan.problems),
    }
}

/// Reads the text of a file as Rust and removes what is marked for the probes.
/// The error is `line: message`.
pub fn parse_without_probes(source: &str) -> Result<syn::File, String> {
    let mut file = syn::parse_file(source).map_err(|error| {
        let line = error.span().start().line;
        format!("{line}: the file cannot be read as Rust: {error}.")
    })?;
    if is_probes(&file.attrs) {
        file.items.clear();
    }
    DropProbes.visit_file_mut(&mut file);
    Ok(file)
}

/// Whether an attribute list holds `#[cfg(feature = "probes")]`.
fn is_probes(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| is_probes_meta(&attr.meta))
}

fn is_probes_meta(meta: &Meta) -> bool {
    let Meta::List(list) = meta else {
        return false;
    };
    let is_probes_value = |value: syn::MetaNameValue| {
        let Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(text),
            ..
        }) = &value.value
        else {
            return false;
        };
        value.path.is_ident("feature") && text.value() == "probes"
    };
    list.path.is_ident("cfg") && list.parse_args().is_ok_and(is_probes_value)
}

/// The attributes of a node of one of the `syn` enums, or none for a kind
/// that has no attributes.
macro_rules! attributes {
    ($node:expr, $kind:ident: $($variant:ident),*) => {
        match $node {
            $($kind::$variant(node) => node.attrs.as_slice(),)*
            _ => &[],
        }
    };
}

fn item_attrs(item: &Item) -> &[Attribute] {
    attributes!(item, Item: Const, Enum, ExternCrate, Fn, ForeignMod, Impl, Macro, Mod, Static,
        Struct, Trait, TraitAlias, Type, Union, Use)
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    attributes!(item, ImplItem: Const, Fn, Type, Macro)
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    attributes!(item, TraitItem: Const, Fn, Type, Macro)
}

fn expr_attrs(expr: &Expr) -> &[Attribute] {
    attributes!(expr, Expr: Array, Assign, Async, Await, Binary, Block, Break, Call, Cast,
        Closure, Const, Continue, Field, ForLoop, Group, If, Index, Infer, Let, Lit, Loop, Macro,
        Match, MethodCall, Paren, Path, Range, RawAddr, Reference, Repeat, Return, Struct, Try,
        TryBlock, Tuple, Unary, Unsafe, While, Yield)
}

fn stmt_attrs(stmt: &Stmt) -> &[Attribute] {
    match stmt {
        Stmt::Local(local) => &local.attrs,
        Stmt::Item(item) => item_attrs(item),
        Stmt::Expr(expr, _) => expr_attrs(expr),
        Stmt::Macro(mac) => &mac.attrs,
    }
}

fn field_attrs(field: &syn::Field) -> &[Attribute] {
    &field.attrs
}

/// A list of nodes from which the nodes marked for the probes can be
/// removed.
trait Nodes<T> {
    fn drop_probes(&mut self, attrs: fn(&T) -> &[Attribute]);
}

impl<T> Nodes<T> for Vec<T> {
    fn drop_probes(&mut self, attrs: fn(&T) -> &[Attribute]) {
        self.retain(|node| !is_probes(attrs(node)));
    }
}

impl<T, P> Nodes<T> for Punctuated<T, P> {
    fn drop_probes(&mut self, attrs: fn(&T) -> &[Attribute]) {
        *self = std::mem::take(self)
            .into_pairs()
            .filter(|pair| !is_probes(attrs(pair.value())))
            .collect();
    }
}

/// Removes every node marked `#[cfg(feature = "probes")]` from a parsed
/// file.
struct DropProbes;

/// Each method removes the marked nodes of one list and then visits what is
/// left.
macro_rules! drop_probes {
    ($($visit:ident($node:ty) $($list:ident).+ by $attrs:expr;)*) => {
        $(fn $visit(&mut self, node: &mut $node) {
            node.$($list).+.drop_probes($attrs);
            visit_mut::$visit(self, node);
        })*
    };
}

impl VisitMut for DropProbes {
    drop_probes! {
        visit_file_mut(syn::File) items by item_attrs;
        visit_item_impl_mut(syn::ItemImpl) items by impl_item_attrs;
        visit_item_trait_mut(syn::ItemTrait) items by trait_item_attrs;
        visit_item_enum_mut(syn::ItemEnum) variants by |variant| &variant.attrs;
        visit_fields_named_mut(syn::FieldsNamed) named by field_attrs;
        visit_fields_unnamed_mut(syn::FieldsUnnamed) unnamed by field_attrs;
        visit_block_mut(syn::Block) stmts by stmt_attrs;
        visit_expr_match_mut(syn::ExprMatch) arms by |arm| &arm.attrs;
        visit_expr_struct_mut(syn::ExprStruct) fields by |field| &field.attrs;
        visit_expr_array_mut(syn::ExprArray) elems by expr_attrs;
        visit_expr_tuple_mut(syn::ExprTuple) elems by expr_attrs;
        visit_expr_call_mut(syn::ExprCall) args by expr_attrs;
        visit_expr_method_call_mut(syn::ExprMethodCall) args by expr_attrs;
    }

    fn visit_item_mod_mut(&mut self, node: &mut syn::ItemMod) {
        if let Some((_, items)) = &mut node.content {
            items.drop_probes(item_attrs);
        }
        visit_mut::visit_item_mod_mut(self, node);
    }
}

/// Records what the items of `module` declare, and what its inline
/// modules declare, into `out`.
fn declare(items: &[Item], module: &mut Vec<String>, out: &mut Vec<(Vec<String>, Declared)>) {
    let mut declared = Declared::default();
    for item in items {
        let name = match item {
            Item::Use(item) => {
                imports(&item.tree, Vec::new(), &mut declared.imports);
                None
            }
            Item::Mod(item) => {
                if let Some((_, inner)) = &item.content {
                    module.push(item.ident.to_string());
                    declare(inner, module, out);
                    module.pop();
                }
                Some(&item.ident)
            }
            Item::Const(item) => Some(&item.ident),
            Item::Enum(item) => Some(&item.ident),
            Item::ExternCrate(item) => Some(item.rename.as_ref().map_or(&item.ident, |r| &r.1)),
            Item::Fn(item) => Some(&item.sig.ident),
            Item::Macro(item) => item.ident.as_ref(),
            Item::Static(item) => Some(&item.ident),
            Item::Struct(item) => Some(&item.ident),
            Item::Trait(item) => Some(&item.ident),
            Item::TraitAlias(item) => Some(&item.ident),
            Item::Type(item) => Some(&item.ident),
            Item::Union(item) => Some(&item.ident),
            _ => None,
        };
        declared.names.extend(name.map(ToString::to_string));
    }
    out.push((module.clone(), declared));
}

/// Adds the names that a `use` tree imports, with the path of each, to
/// `out`. A glob imports no name the counter can see.
pub fn imports(tree: &UseTree, mut prefix: Vec<String>, out: &mut BTreeMap<String, Vec<String>>) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            imports(&path.tree, prefix, out);
        }
        UseTree::Name(name) => import(&name.ident, None, prefix, out),
        UseTree::Rename(rename) => import(&rename.ident, Some(&rename.rename), prefix, out),
        UseTree::Glob(_) => {}
        UseTree::Group(group) => {
            for tree in &group.items {
                imports(tree, prefix.clone(), out);
            }
        }
    }
}

/// Adds the name that `ident` of a `use` tree imports, or `rename` when the
/// tree renames it, to `out`. `self` in a braced list imports the module
/// that the list is in.
fn import(
    ident: &syn::Ident,
    rename: Option<&syn::Ident>,
    mut prefix: Vec<String>,
    out: &mut BTreeMap<String, Vec<String>>,
) {
    if ident != "self" {
        prefix.push(ident.to_string());
    }
    let name = match rename {
        Some(rename) => Some(rename.to_string()),
        None => prefix.last().cloned(),
    };
    if let Some(name) = name.filter(|name| name != "_") {
        out.insert(name, prefix);
    }
}

/// Reads the paths of a token stream.
#[derive(Default)]
struct Scan {
    references: Vec<Reference>,
    problems: Vec<String>,
}

fn is_punct(token: Option<&TokenTree>, c: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == c)
}

/// Whether `::` starts at `at`.
fn path_sep(tokens: &[TokenTree], at: usize) -> bool {
    matches!(tokens.get(at), Some(TokenTree::Punct(p)) if p.as_char() == ':' && p.spacing() == Spacing::Joint)
        && is_punct(tokens.get(at + 1), ':')
}

fn ident(token: Option<&TokenTree>) -> Option<String> {
    match token {
        Some(TokenTree::Ident(ident)) => Some(ident.to_string()),
        _ => None,
    }
}

impl Scan {
    /// Reads the paths of `stream`, which stands in module `here`.
    fn stream(&mut self, stream: TokenStream, here: &mut Vec<String>) {
        let tokens: Vec<TokenTree> = stream.into_iter().collect();
        let mut at = 0;
        while at < tokens.len() {
            let token = &tokens[at];
            let line = token.span().start().line;
            match (token, tokens.get(at + 1), tokens.get(at + 2)) {
                (TokenTree::Group(group), ..) => {
                    self.stream(group.stream(), here);
                    at += 1;
                }
                (TokenTree::Punct(punct), Some(TokenTree::Group(attr)), _)
                    if punct.as_char() == '#' && attr.delimiter() == Delimiter::Bracket =>
                {
                    if syn::parse2::<Meta>(attr.stream()).is_ok_and(|meta| is_probes_meta(&meta)) {
                        self.problems.push(format!(
                            "{line}: the counter cannot remove the item marked \
                             #[cfg(feature = \"probes\")] here. Move the mark to an item, a \
                             statement, a field, a match arm or a list element."
                        ));
                    }
                    self.stream(attr.stream(), here);
                    at += 2;
                }
                (
                    TokenTree::Ident(word),
                    Some(TokenTree::Ident(name)),
                    Some(TokenTree::Group(body)),
                ) if word == "mod" && body.delimiter() == Delimiter::Brace => {
                    here.push(name.to_string());
                    self.stream(body.stream(), here);
                    here.pop();
                    at += 3;
                }
                (TokenTree::Ident(word), Some(TokenTree::Group(group)), _)
                    if word == "pub" && group.delimiter() == Delimiter::Parenthesis =>
                {
                    at += 2;
                }
                (TokenTree::Ident(word), ..) if word == "use" => {
                    at += 1;
                    if path_sep(&tokens, at) {
                        at += 2;
                    }
                    let mut paths = Vec::new();
                    use_tree(&tokens, &mut at, Vec::new(), &mut paths);
                    for (path, glob) in paths {
                        self.push(line, here, path, glob);
                    }
                }
                (TokenTree::Ident(word), ..)
                    if path_sep(&tokens, at + 1) && !(at >= 2 && path_sep(&tokens, at - 2)) =>
                {
                    let mut path = vec![word.to_string()];
                    at += 1;
                    while path_sep(&tokens, at) {
                        let Some(segment) = ident(tokens.get(at + 2)) else {
                            break;
                        };
                        path.push(segment);
                        at += 3;
                    }
                    self.push(line, here, path, false);
                }
                _ => at += 1,
            }
        }
    }

    fn push(&mut self, line: usize, here: &[String], path: Vec<String>, glob: bool) {
        if !path.is_empty() {
            let here = here.to_vec();
            self.references.push(Reference {
                line,
                here,
                path,
                glob,
            });
        }
    }
}

/// Reads a `use` tree from `at` and adds each path in it to `paths`, with
/// whether the path ends in `*`. A braced list adds one path for each of
/// its parts.
fn use_tree(
    tokens: &[TokenTree],
    at: &mut usize,
    mut prefix: Vec<String>,
    paths: &mut Vec<(Vec<String>, bool)>,
) {
    loop {
        match tokens.get(*at) {
            Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
                *at += 1;
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                let mut inside = 0;
                while inside < inner.len() {
                    let before = inside;
                    use_tree(&inner, &mut inside, prefix.clone(), paths);
                    inside += usize::from(is_punct(inner.get(inside), ',') || inside == before);
                }
                return;
            }
            Some(token) if is_punct(Some(token), '*') => {
                *at += 1;
                paths.push((prefix, true));
                return;
            }
            Some(TokenTree::Ident(segment)) => {
                prefix.push(segment.to_string());
                *at += 1;
                if !path_sep(tokens, *at) {
                    break;
                }
                *at += 2;
            }
            _ => break,
        }
    }
    if ident(tokens.get(*at)).as_deref() == Some("as") {
        *at += 2;
    }
    paths.push((prefix, false));
}
