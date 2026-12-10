//! The project's own scripts: each `NAME.nss` at the top of the project's
//! folder that has a body (`main` or `StartingConditional`) compiled to
//! `NAME.ncs` beside it (`script_ncs::compile`), which the game then runs
//! over the install's script of that name, as the folder is the highest
//! layer of the install's files, and its debug notes to `NAME.ndb`
//! (`script_ncs::compile::Debug`, which `kjk try-script --debug` reads).
//! A file of functions alone is an include,
//! read by the scripts that include it and compiled with them.

use std::path::{Path, PathBuf};

use script_ncs::Catalog;

/// The longest name a KOTOR resource has.
const NAME_LENGTH: usize = 16;

/// One script of the project, compiled or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiled {
    /// The script's name, lowercase, without `.nss`.
    pub name: String,
    /// The `.ncs` written, or why there is none: a mistake with its file
    /// and line, or a write that failed. A script that does not compile
    /// keeps the `.ncs` it had.
    pub outcome: Result<PathBuf, String>,
}

/// The file of the script `name` in `folder`: its source (`nss`), its
/// compiled form (`ncs`) or its debug notes (`ndb`), by `extension`. `None`
/// for a name that is no script's name (`checks::script_problem`).
///
/// A script's name reaches the editor from a command, and from the
/// templates and conversations of a project or a mod that another person
/// may have made. A name of 16 characters is enough for `..\..\x`. The
/// editor makes every script's path with this, so such a name reads and
/// writes no file outside the folder.
pub fn file(folder: &Path, name: &str, extension: &str) -> Option<PathBuf> {
    (crate::checks::script_problem(name).is_none())
        .then(|| folder.join(format!("{name}.{extension}")))
}

/// The `.nss` files at the top of `folder`, by lowercase name.
pub fn sources(folder: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter_map(|path| {
            let extension = path.extension()?.to_str()?.to_ascii_lowercase();
            let name = path.file_stem()?.to_str()?.to_ascii_lowercase();
            (extension == "nss").then_some((name, path))
        })
        .collect();
    found.sort();
    found
}

/// Checks whether `source` has a `main` or `StartingConditional` entry,
/// surfacing lexer errors instead of silently treating broken files as
/// includes (finding 32).
fn check_has_entry(name: &str, source: &[u8]) -> Result<bool, String> {
    let tokens = script_ncs::compile::lexer::lex(source, name).map_err(|err| err.to_string())?;
    Ok(tokens.windows(2).any(|pair| {
        matches!(
            &pair[0].tok,
            script_ncs::compile::lexer::Tok::Name(ident)
                if ident == "main" || ident == "StartingConditional"
        ) && matches!(pair[1].tok, script_ncs::compile::lexer::Tok::Mark("("))
    }))
}

/// Compiles every script of `folder` that has a body, reporting lexer
/// errors as failed outcomes instead of silently skipping them (finding 32).
/// An include is read from the folder first, then from `install` (the
/// game's own includes).
pub fn compile_all(
    folder: &Path,
    install: &dyn Fn(&str) -> Option<Vec<u8>>,
    catalog: &Catalog,
) -> Vec<Compiled> {
    let own = sources(folder);
    let read = |name: &str| {
        let name = name.to_ascii_lowercase();
        own.iter()
            .find(|(own_name, _)| *own_name == name)
            .and_then(|(_, path)| std::fs::read(path).ok())
            .or_else(|| install(&name))
    };
    let mut compiled = Vec::new();
    for (name, path) in &own {
        let source = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) => {
                compiled.push(Compiled {
                    name: name.clone(),
                    outcome: Err(format!("{}: {err}", path.display())),
                });
                continue;
            }
        };
        match check_has_entry(name, &source) {
            Ok(false) => continue,
            Err(err) => {
                compiled.push(Compiled {
                    name: name.clone(),
                    outcome: Err(err),
                });
                continue;
            }
            Ok(true) => {}
        }
        let outcome = if name.len() > NAME_LENGTH || !crate::resource_name(name) {
            Err(format!(
                "{name}.nss: a script's name must be 1–{NAME_LENGTH} valid resource characters"
            ))
        } else {
            script_ncs::compile::compile_debug(name, &source, &read, catalog)
                .map_err(|error| error.to_string())
                .and_then(|(ncs, debug)| {
                    let notes = folder.join(format!("{name}.ndb"));
                    let out = folder.join(format!("{name}.ncs"));
                    let put = |path: &Path, bytes: &[u8]| {
                        let fresh = path.with_extension("new");
                        std::fs::write(&fresh, bytes)
                            .and_then(|()| std::fs::rename(&fresh, path))
                            .map_err(|error| format!("{}: {error}", path.display()))
                    };
                    put(&notes, debug.write().as_bytes())?;
                    put(&out, &ncs.write())?;
                    Ok(out)
                })
        };
        compiled.push(Compiled {
            name: name.clone(),
            outcome,
        });
    }
    compiled
}
