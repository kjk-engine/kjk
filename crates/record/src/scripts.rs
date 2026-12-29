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
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::text::code_page;
use fmt_odyssey::twoda::TwoDa;
use rules::rows::INSTALL_COLUMN;
use script_ncs::Catalog;
use script_ncs::compile::{compile_items, defines_entry, items, lexer, parse};
use vfs::check_time::CheckTime;
use vfs::kjkm::KjkmArchive;
use vfs::resolver::{Layer, Location, Resolver};
use vfs::{DirIndex, Game};

use crate::pkg::ModSource;

/// The start of a constant that names a table's row.
const ROW_PREFIX: &str = "ROW_";

/// One `.nss` file a mod serves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModScript {
    /// The script's name, the file's name without `.nss`.
    pub resref: String,
    /// The file's path inside the mod, in lower case.
    pub rel: String,
    /// Where the file's bytes are.
    pub file: ScriptFile,
}

/// Where the bytes of a mod's script are: a file in a mod folder, or an
/// entry of a packed mod (`.kjkmod`), whose path is the script's `rel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptFile {
    Disk(PathBuf),
    Entry(Arc<KjkmArchive>),
}

impl ModScript {
    /// The script's source.
    pub fn read(&self) -> Result<Vec<u8>, String> {
        match &self.file {
            ScriptFile::Disk(path) => {
                std::fs::read(path).map_err(|err| format!("reading {}: {err}", path.display()))
            }
            ScriptFile::Entry(archive) => archive
                .read_entry_bounded(&self.rel, vfs::kjkm::MAX_ENTRY_UNCOMPRESSED as u64)
                .map_err(|err| format!("reading {}: {err}", self.rel)),
        }
    }

    /// Whether the resolver's copy at `location` is this script's file.
    fn is_at(&self, location: &Location) -> bool {
        match (&self.file, &location.kjkm) {
            (ScriptFile::Disk(path), None) => same_file(path, &location.path),
            (ScriptFile::Entry(archive), Some((other, entry))) => {
                *entry == self.rel && archive.mod_digest() == other.mod_digest()
            }
            _ => false,
        }
    }
}

/// The `.nss` files the mod at `mod_root` serves, a mod folder or a packed
/// mod (`mod_scripts_in`).
pub fn mod_scripts(mod_root: &Path, game: Game) -> Result<Vec<ModScript>, String> {
    let source = ModSource::open(mod_root)
        .map_err(|err| format!("reading the mod {}: {err}", mod_root.display()))?;
    mod_scripts_in(&source, game)
}

/// The `.nss` files the mod `source` serves, one for each script name,
/// sorted by name. The mod serves a script as the resolver serves the mod's
/// other files (`Resolver::base_with_profile`). A file at its top level
/// comes first. A file at the top level of its `override` folder comes
/// next. A KOTOR 2 mod's `override` folder also serves the files one folder
/// further down, as the game's own does, after its top level and the first
/// subfolder in name order first. `nwscript.nss` is not a script.
pub fn mod_scripts_in(source: &ModSource, game: Game) -> Result<Vec<ModScript>, String> {
    let files: Vec<(String, ScriptFile)> = match source {
        ModSource::Dir(root) => DirIndex::of_mod_folder(root)
            .map_err(|err| format!("reading the mod folder {}: {err}", root.display()))?
            .iter()
            .map(|(rel, path)| (rel.to_string(), ScriptFile::Disk(path.to_path_buf())))
            .collect(),
        ModSource::Archive(archive) => archive
            .entries()
            .iter()
            .map(|entry| (entry.path.clone(), ScriptFile::Entry(archive.clone())))
            .collect(),
    };
    let deepest = if game == Game::Kotor2 { 3 } else { 2 };
    let mut found: Vec<(usize, ModScript)> = files
        .into_iter()
        .filter_map(|(rel, file)| {
            let parts: Vec<&str> = rel.split('/').collect();
            let served = parts.len() == 1 || (parts[0] == "override" && parts.len() <= deepest);
            let resref = parts.last()?.strip_suffix(".nss")?;
            (served && resref != "nwscript").then(|| {
                let depth = parts.len();
                let script = ModScript {
                    resref: resref.to_string(),
                    rel: rel.clone(),
                    file,
                };
                (depth, script)
            })
        })
        .collect();
    found.sort_by(|(depth, script), (other, by)| (depth, &script.rel).cmp(&(other, &by.rel)));
    let mut served: BTreeMap<String, ModScript> = BTreeMap::new();
    for (_, script) in found {
        served.entry(script.resref.clone()).or_insert(script);
    }
    Ok(served.into_values().collect())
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
    let items: Vec<(String, parse::Item)> = items
        .into_iter()
        .map(|item| (name.to_string(), item))
        .collect();
    defines_entry(name, &items)
}

/// The names of the form `ROW_<TABLE>_<LABEL>` in `source`, each once.
pub fn row_names(source: &[u8]) -> BTreeSet<String> {
    code_page(source)
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| word.starts_with(ROW_PREFIX) && word.len() > ROW_PREFIX.len())
        .map(str::to_string)
        .collect()
}

/// Whether `a` and `b` are the same file.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// kjk's compiler set up against a resolver: the `nwscript.nss` it serves,
/// its merged tables, which name the rows of `ROW_` constants, and the
/// scripts of the profile's Tier-1 mods.
pub struct Compiler<'a> {
    resolver: &'a Resolver,
    catalog: Catalog,
    tables: RefCell<BTreeMap<String, Option<TwoDa>>>,
    /// Each mod's ID and the scripts its folder serves, in the solved load
    /// order.
    mods: Vec<(String, Vec<ModScript>)>,
}

impl<'a> Compiler<'a> {
    /// A compiler for the scripts `resolver` serves, with the scripts of
    /// the mods `mods` (each a mod's ID and the scripts its folder serves,
    /// `mod_scripts`, in the solved load order). It needs the
    /// `nwscript.nss` the resolver serves.
    pub fn new(
        resolver: &'a Resolver,
        mods: Vec<(String, Vec<ModScript>)>,
    ) -> Result<Self, String> {
        let nwscript = resolver
            .read("nwscript", ResType::NSS)
            .ok_or("the game serves no nwscript.nss, so no script can be compiled")?;
        let catalog = Catalog::parse(&code_page(&nwscript)).map_err(|err| err.to_string())?;
        Ok(Compiler {
            resolver,
            catalog,
            tables: RefCell::default(),
            mods,
        })
    }

    /// The number of the row that the name `ROW_<TABLE>_<LABEL>` names in
    /// the resolver's merged tables, matched ignoring case. A table whose
    /// name contains `_` is tried at each `_` in turn, the shortest table name
    /// first. An empty label names no row. The number is the row's install
    /// number, which a mod's script speaks. A table served in canonical
    /// order (`vfs::rows`) keeps it in `rules::rows::INSTALL_COLUMN`.
    pub fn row(&self, name: &str) -> Option<i32> {
        let rest = name.strip_prefix(ROW_PREFIX)?;
        rest.match_indices('_').find_map(|(at, _)| {
            let (table, label) = (rest[..at].to_ascii_lowercase(), &rest[at + 1..]);
            if label.is_empty() {
                return None;
            }
            let mut tables = self.tables.borrow_mut();
            let table = tables
                .entry(table.clone())
                .or_insert_with(|| self.resolver.two_da(&table))
                .as_ref()?;
            let found = table.find("label", label)?;
            let row = match table.column(INSTALL_COLUMN) {
                Some(_) => table.int(found, INSTALL_COLUMN)?,
                None => i64::try_from(found).ok()?,
            };
            i32::try_from(row).ok()
        })
    }

    /// The source of the include `name`. When the resolver serves a Tier-1
    /// mod's copy, it is the copy of the last mod in the solved load order
    /// that has one. Otherwise it is the copy the resolver serves.
    fn include(&self, name: &str) -> Option<Vec<u8>> {
        let name = name.to_ascii_lowercase();
        let served = self.resolver.find(&name, ResType::NSS)?;
        let copies: Vec<&ModScript> = (self.mods.iter())
            .flat_map(|(_, scripts)| scripts)
            .filter(|script| script.resref == name)
            .collect();
        let a_mods = copies.iter().any(|script| script.is_at(served.location));
        match copies.last() {
            Some(last) if a_mods => last.read().ok(),
            _ => self.resolver.read(&name, ResType::NSS),
        }
    }

    /// Whether the resolver serves the compiled `script` in place of a
    /// compiled script of its name. It does when it serves this file as
    /// the script's source, and no layer above the file's serves a
    /// compiled script of the name. A compiled script in the file's own
    /// layer gives way to the source.
    fn serves(&self, script: &ModScript) -> bool {
        let Some(source) = self.resolver.find(&script.resref, ResType::NSS) else {
            return false;
        };
        if !script.is_at(source.location) {
            return false;
        }
        let at = |layer: &Layer| {
            (self.resolver.layers.iter()).rposition(|other| std::ptr::eq(other.as_ref(), layer))
        };
        self.resolver
            .find(&script.resref, ResType::NCS)
            .is_none_or(|compiled| at(compiled.layer) <= at(source.layer))
    }

    /// The compiled bytes of the mod's script `script`, or `None` when it is
    /// an include. Every `ROW_` name the script uses that names a row is a
    /// constant with the row's number. A script that does not compile is an
    /// error that names the mod `by`, the file and the line. The script and
    /// each file it includes are read and parsed once.
    pub fn compile(&self, script: &ModScript, by: &str) -> Result<Option<Vec<u8>>, String> {
        let source = script.read()?;
        let names = RefCell::new(row_names(&source));
        let read = |include: &str| {
            let bytes = self.include(include)?;
            names.borrow_mut().extend(row_names(&bytes));
            Some(bytes)
        };
        let wrong = |err: script_ncs::compile::Error| format!("mod {by:?} ({}): {err}", script.rel);
        let items = match items(&script.resref, &source, &read) {
            Ok(items) if defines_entry(&script.resref, &items) => items,
            Ok(_) => return Ok(None),
            // An include whose own includes are missing is not compiled.
            Err(_) if !is_entry(&script.resref, &source) => return Ok(None),
            Err(err) => return Err(wrong(err)),
        };
        let constants: Vec<(String, i32)> = names
            .into_inner()
            .into_iter()
            .filter_map(|name| Some((name.clone(), self.row(&name)?)))
            .collect();
        compile_items(&script.resref, &items, &self.catalog, &constants)
            .map(|ncs| Some(ncs.write()))
            .map_err(wrong)
    }
}

/// Compiles the scripts of `mods`, each a mod's ID and folder, in the
/// solved load order, against `resolver`. Returns the compiled bytes by
/// script name. A script is compiled only where the resolver serves its
/// source and no compiled script of its name from a higher layer, so the
/// compiled scripts follow the order the resolver serves every other file
/// in (`Compiler::serves`).
pub fn compile_mod_scripts(
    resolver: &Resolver,
    game: Game,
    mods: &[(&str, &Path)],
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let sources = mods
        .iter()
        .map(|(by, dir)| Ok((*by, ModSource::open(dir)?)))
        .collect::<Result<Vec<_>, String>>()?;
    compile_mod_scripts_in(resolver, game, &sources)
}

/// Like [`compile_mod_scripts`], with each mod's opened source in place of
/// its folder.
pub fn compile_mod_scripts_in(
    resolver: &Resolver,
    game: Game,
    mods: &[(&str, ModSource)],
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut compiled = BTreeMap::new();
    let scripts = mods
        .iter()
        .map(|(by, source)| Ok((by.to_string(), mod_scripts_in(source, game)?)))
        .collect::<Result<Vec<_>, String>>()?;
    if scripts.iter().all(|(_, scripts)| scripts.is_empty()) {
        return Ok(compiled);
    }
    let compiler = Compiler::new(resolver, scripts)?;
    let served: Vec<(&String, &ModScript)> = (compiler.mods.iter())
        .flat_map(|(by, scripts)| scripts.iter().map(move |script| (by, script)))
        .filter(|(_, script)| compiler.serves(script))
        .collect();
    // A check that has no time left leaves the other scripts out.
    let time = CheckTime::now();
    for (at, (by, script)) in served.iter().enumerate() {
        if time.leaves_out(&script.rel) {
            continue;
        }
        if let Some(bytes) = compiler.compile(script, by)? {
            compiled.insert(script.resref.clone(), bytes);
        }
        time.done(at + 1, served.len(), "scripts");
    }
    Ok(compiled)
}
