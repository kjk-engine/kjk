//! A Tier-1 mod's scripts: the NWScript sources (`.nss`) that its folder
//! serves, compiled with kjk's compiler when the profile is loaded.
//!
//! A script may name a row of a table by its label, through a constant of
//! the form `ROW_<TABLE>_<LABEL>`, for example `ROW_POISON_SITH_BLEED` for
//! the `poison.2da` row labelled `SITH_BLEED`. The compiler writes the
//! row's number in the merged table in its place. The games' own script
//! functions have no lookup of a row by its label (`Get2DAString` reads a
//! cell of a row whose number the script already knows).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use fmt_odyssey::text::code_page;
use fmt_odyssey::twoda::TwoDa;
use script_ncs::Catalog;
use script_ncs::catalog::{Constant, Value};
use script_ncs::compile::{compile, lexer, parse};
use vfs::resolver::Resolver;
use vfs::{DirIndex, Game};

/// The start of a constant that names a table's row.
const ROW_PREFIX: &str = "ROW_";

/// One `.nss` file a mod folder serves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModScript {
    /// The script's name, the file's name without `.nss`.
    pub resref: String,
    /// The file's path inside the mod folder, in lower case.
    pub rel: String,
    pub path: PathBuf,
}

/// The `.nss` files the mod folder `mod_dir` serves, sorted by their path:
/// those at its top level and those in its `override` folder. A KOTOR 2
/// mod's `override` folder also serves the files one folder further down,
/// as the game's own does. `nwscript.nss` is not a script.
pub fn mod_scripts(mod_dir: &Path, game: Game) -> Result<Vec<ModScript>, String> {
    let index = DirIndex::build(mod_dir)
        .map_err(|err| format!("reading the mod folder {}: {err}", mod_dir.display()))?;
    let deepest = if game == Game::Kotor2 { 3 } else { 2 };
    Ok(index
        .iter()
        .filter_map(|(rel, path)| {
            let parts: Vec<&str> = rel.split('/').collect();
            let served = parts.len() == 1 || (parts[0] == "override" && parts.len() <= deepest);
            let resref = parts.last()?.strip_suffix(".nss")?;
            (served && resref != "nwscript").then(|| ModScript {
                resref: resref.to_string(),
                rel: rel.to_string(),
                path: path.to_path_buf(),
            })
        })
        .collect())
}

/// Whether `source` defines `main` or `StartingConditional`. A file
/// without either is an include, which other scripts read in and which is
/// not compiled by itself. A file that does not parse counts as a script,
/// so that its compile names the mistake.
pub fn is_entry(name: &str, source: &[u8]) -> bool {
    let Ok(tokens) = lexer::lex(source, name) else {
        return true;
    };
    let Ok(items) = parse::parse(&tokens, name) else {
        return true;
    };
    items.iter().any(|item| {
        matches!(item, parse::Item::Function(function)
            if function.body.is_some() && matches!(function.name.as_str(), "main" | "StartingConditional"))
    })
}

/// The names of the form `ROW_<TABLE>_<LABEL>` in `source`, each once.
pub fn row_names(source: &[u8]) -> BTreeSet<String> {
    code_page(source)
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| word.starts_with(ROW_PREFIX) && word.len() > ROW_PREFIX.len())
        .map(str::to_string)
        .collect()
}

/// kjk's compiler set up against a resolver: the `nwscript.nss` it serves
/// and its merged tables, which name the rows of `ROW_` constants.
pub struct Compiler<'a> {
    resolver: &'a Resolver,
    catalog: Catalog,
    tables: RefCell<BTreeMap<String, Option<TwoDa>>>,
}

impl<'a> Compiler<'a> {
    /// A compiler for the scripts `resolver` serves. It needs the
    /// `nwscript.nss` the resolver serves.
    pub fn new(resolver: &'a Resolver) -> Result<Self, String> {
        let nwscript = resolver
            .read("nwscript", ResType::NSS)
            .ok_or("the game serves no nwscript.nss, so no script can be compiled")?;
        let catalog = Catalog::parse(&code_page(&nwscript)).map_err(|err| err.to_string())?;
        Ok(Compiler {
            resolver,
            catalog,
            tables: RefCell::default(),
        })
    }

    /// The number of the row that the name `ROW_<TABLE>_<LABEL>` names in
    /// the resolver's merged tables, matched ignoring case. A table whose
    /// name contains `_` is tried at each `_` in turn, the shortest table name
    /// first.
    pub fn row(&self, name: &str) -> Option<i32> {
        let rest = name.strip_prefix(ROW_PREFIX)?;
        rest.match_indices('_').find_map(|(at, _)| {
            let (table, label) = (rest[..at].to_ascii_lowercase(), &rest[at + 1..]);
            let mut tables = self.tables.borrow_mut();
            let table = tables
                .entry(table.clone())
                .or_insert_with(|| self.resolver.two_da(&table))
                .as_ref()?;
            i32::try_from(table.find("label", label)?).ok()
        })
    }

    /// The compiled bytes of the mod's script `script`, or `None` when it is
    /// an include. Every `ROW_` name the script uses that names a row is a
    /// constant with the row's number. Includes are read from the
    /// resolver. A script that does not compile is an error that names the
    /// mod `by`, the file and the line.
    pub fn compile(&self, script: &ModScript, by: &str) -> Result<Option<Vec<u8>>, String> {
        let source = std::fs::read(&script.path)
            .map_err(|err| format!("reading {}: {err}", script.path.display()))?;
        if !is_entry(&script.resref, &source) {
            return Ok(None);
        }
        let read = |include: &str| self.resolver.read(include, ResType::NSS);
        // The `ROW_` names of the script and of every file it includes.
        let mut names = BTreeSet::new();
        let mut seen = BTreeSet::from([script.resref.clone()]);
        let mut reading = vec![source.clone()];
        while let Some(text) = reading.pop() {
            names.extend(row_names(&text));
            for include in included(&script.resref, &text) {
                if seen.insert(include.to_ascii_lowercase())
                    && let Some(bytes) = read(&include)
                {
                    reading.push(bytes);
                }
            }
        }
        let mut catalog = self.catalog.clone();
        catalog
            .constants
            .extend(names.into_iter().filter_map(|name| {
                let row = self.row(&name)?;
                Some(Constant {
                    name,
                    value: Value::Int(row),
                })
            }));
        compile(&script.resref, &source, &read, &catalog)
            .map(|ncs| Some(ncs.write()))
            .map_err(|err| format!("mod {by:?} ({}): {err}", script.rel))
    }
}

/// The names of the files `source` includes.
fn included(name: &str, source: &[u8]) -> Vec<String> {
    let Ok(tokens) = lexer::lex(source, name) else {
        return Vec::new();
    };
    let Ok(items) = parse::parse(&tokens, name) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|item| match item {
            parse::Item::Include(_, include) if include != "nwscript" => Some(include),
            _ => None,
        })
        .collect()
}

/// Compiles the scripts of `mods`, each a mod's ID and folder, in load
/// order, against `resolver`. Returns the compiled bytes by script name. A
/// later mod's script of the same name replaces an earlier one's.
pub fn compile_mod_scripts(
    resolver: &Resolver,
    game: Game,
    mods: &[(&str, &Path)],
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut compiled = BTreeMap::new();
    let mut compiler: Option<Compiler<'_>> = None;
    for (by, dir) in mods {
        for script in mod_scripts(dir, game)? {
            let compiler = match &compiler {
                Some(compiler) => compiler,
                None => compiler.insert(Compiler::new(resolver)?),
            };
            if let Some(bytes) = compiler.compile(&script, by)? {
                compiled.insert(script.resref, bytes);
            }
        }
    }
    Ok(compiled)
}
