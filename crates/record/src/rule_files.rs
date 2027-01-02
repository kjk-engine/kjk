//! The rule files of the mods in a profile. The game and `kjk-server` read them in the same way.

use std::path::{Path, PathBuf};

use rules::RuleBook;

use crate::{ModSource, ModSources, SolvedMod};

/// The rule book of a profile, before the changes of the profile itself.
#[derive(Clone, Debug)]
pub struct ModRules {
    pub book: RuleBook,
    /// The rule files, in the order in which they count.
    pub files: Vec<PathBuf>,
    /// How many rules they set.
    pub changed: usize,
}

/// Reads the rule files of `mods`, which are in their load order. `plain` has the folders
/// without a `mod.toml`, each with its place in the profile. They keep their place between the
/// mods.
pub fn rules_of(
    mods: &[SolvedMod],
    plain: Vec<(usize, PathBuf)>,
    sources: &ModSources,
) -> Result<ModRules, String> {
    let mut plain = plain.into_iter().peekable();
    let mut folders: Vec<(PathBuf, Option<&str>)> = Vec::new();
    for solved in mods {
        let place = solved.profile_index.unwrap_or(usize::MAX);
        while let Some((_, folder)) = plain.next_if(|(before, _)| *before < place) {
            folders.push((folder, None));
        }
        // Under its ID a mod can define numbers of its own (`mods.<id>.*`).
        folders.push((solved.root.clone(), Some(solved.manifest.id.as_str())));
    }
    folders.extend(plain.map(|(_, folder)| (folder, None)));

    let mut rules = ModRules {
        book: RuleBook::defaults(),
        files: Vec::new(),
        changed: 0,
    };
    for (folder, owner) in folders {
        if !folder.is_file() && !folder.join("rules").is_dir() {
            continue;
        }
        let source = sources.get(&folder)?;
        let (files, changed) = apply_rule_files(&source, &folder, owner, &mut rules.book)?;
        rules.files.extend(files.iter().map(|rel| folder.join(rel)));
        rules.changed += changed;
    }
    Ok(rules)
}

/// Applies the rule files of the mod or of the plain folder at `root`, which
/// `source` reads, to `book`. A mod folder and a packed mod both have the
/// `.toml` files at the top of `rules/`, in path order. Files in folders below
/// `rules/` are not rule files (`docs/modding-sdk/tier1-spec.md`, section 3).
/// `owner` is the mod's ID. Returns the paths of the files inside the mod and
/// how many rules they set. The error names every file that kjk cannot use.
pub fn apply_rule_files(
    source: &ModSource,
    root: &Path,
    owner: Option<&str>,
    book: &mut RuleBook,
) -> Result<(Vec<String>, usize), String> {
    let mut changed = 0;
    let files = source.parsed("rules", ".toml", false, |rel, text| {
        let applied = match owner {
            Some(id) => book.apply_mod_toml(text, id),
            None => book.apply_toml(text),
        };
        changed += applied.map_err(|err| match source {
            ModSource::Dir(_) => format!("{}: {err}", root.join(rel).display()),
            ModSource::Archive(_) => format!("{}::{rel}: {err}", root.display()),
        })?;
        Ok(rel.to_string())
    })?;
    Ok((files, changed))
}
