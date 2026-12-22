//! What `kjk mod check` says about a mod's own content.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use fmt_odyssey::ResType;
use kjk_game::installs::{self, Install};
use kjk_game::profile::LoadedProfile;
use kjk_game::viewer::ResolverSource;
use mod_assets::{Failure, Source, Sources};
use record::{ModManifest, RecordId, RecordPatch};
use vfs::{DirIndex, Discovery};

use crate::model_numbers::{self, Owner, Taken};

/// Converts the models and pictures of `mods`, each a manifest and its
/// folder. Returns the files of each mod folder together with the files that
/// kjk made for it, and `None` for a packed mod, which has no sources. The
/// error names each file that kjk cannot convert, one on a line.
pub fn assets_checked(
    mods: &[(&ModManifest, &Path)],
    warnings: &mut Vec<String>,
) -> Result<Vec<Option<DirIndex>>, String> {
    let store = kjk_game::installs::mod_store();
    let mut failures = Vec::new();
    let mut indices = Vec::new();
    for (manifest, dir) in mods {
        if !dir.is_dir() {
            indices.push(None);
            continue;
        }
        let id = &manifest.id;
        let unreadable = |error: std::io::Error| format!("{id}: reading the mod's folder: {error}");
        let index = DirIndex::of_mod_folder(dir).map_err(unreadable)?;
        let sources = mod_assets::Sources::of(&index);
        let done = mod_assets::convert(&sources, manifest.game, &store);
        failures.extend(
            done.failures
                .iter()
                .map(|failure| format!("{id}/{failure}")),
        );
        warnings.extend(sources.unused.iter().map(|unused| format!("{id}/{unused}")));
        warnings.extend(sources.replaced.iter().map(|(source, ready)| {
            format!(
                "{id}/{}: the mod also has {ready}, so the game uses that file and not this one",
                source.file
            )
        }));
        let files = done.files.iter();
        let index = index
            .with_files(files.map(|(rel, path)| (rel.as_str(), path.as_path())))
            .map_err(unreadable)?;
        indices.push(Some(index));
    }
    if failures.is_empty() {
        Ok(indices)
    } else {
        Err(failures.join("\n"))
    }
}

/// A mod folder that `kjk mod check` looks at.
pub struct Checked<'a> {
    pub manifest: &'a ModManifest,
    pub dir: &'a Path,
    /// The game files of the folder, for a mod that has some.
    pub index: Option<&'a DirIndex>,
    /// The mod's records, each with the mod's ID.
    pub patches: &'a [(String, RecordPatch)],
}

/// An item of a mod, from a record or an item file.
struct ItemUse {
    template: String,
    /// The path in the mod of the file with the item.
    file: String,
    /// The name of the record, when the file is a record file.
    record: Option<String>,
}

impl Checked<'_> {
    /// The paths of the mod's game files.
    fn files(&self) -> impl Iterator<Item = &str> {
        self.index
            .into_iter()
            .flat_map(DirIndex::iter)
            .map(|(rel, _)| rel)
    }

    /// The mod's items: the records of item templates, and the `.uti` files.
    fn items(&self) -> Vec<ItemUse> {
        let records = self.patches.iter().filter_map(|(_, patch)| {
            let RecordId::OverrideGff { kind, resref, .. } = &patch.record else {
                return None;
            };
            let own = format!("{}/", self.manifest.id);
            let file = patch.source_file.strip_prefix(&own);
            (*kind == ResType::UTI && !patch.deleted).then(|| ItemUse {
                template: resref.clone(),
                file: file.unwrap_or(&patch.source_file).to_string(),
                record: Some(patch.record.to_string()),
            })
        });
        let files = self.files().filter_map(|rel| {
            let name = rel.rsplit('/').next()?.strip_suffix(".uti")?;
            Some(ItemUse {
                template: name.to_string(),
                file: rel.to_string(),
                record: None,
            })
        });
        records.chain(files).collect()
    }

    /// The mod's own models, each with the file of the mod that it comes
    /// from.
    fn models(&self) -> BTreeMap<String, String> {
        let named = |rel: &str| Some(rel.rsplit('/').next()?.strip_suffix(".mdl")?.to_string());
        let mut models: BTreeMap<String, String> = (self.files())
            .filter_map(|rel| Some((named(rel)?, rel.to_string())))
            .collect();
        // `index` has the converted files. The folder has their sources.
        let sources = DirIndex::of_mod_folder(self.dir).map(|folder| Sources::of(&folder).convert);
        for Source { name, file, .. } in sources.into_iter().flatten() {
            models.entry(name).and_modify(|from| *from = file);
        }
        models
    }

    /// The line of `item`'s file on which the item sets `field`, or else the
    /// line with the record's name.
    fn line(&self, item: &ItemUse, field: &str) -> Option<usize> {
        let record = item.record.as_ref()?;
        let text = std::fs::read_to_string(self.dir.join(&item.file)).ok()?;
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(n, line)| (n + 1, line.trim()));
        let (start, _) = lines.find(|(_, line)| {
            let value = line.strip_prefix("record").map(str::trim_start);
            value.is_some_and(|value| value.starts_with('=') && value.contains(record))
        })?;
        let set = lines
            .take_while(|(_, line)| !line.starts_with("[["))
            .find(|(_, line)| {
                let value = line.strip_prefix(field).map(str::trim_start);
                value.is_some_and(|value| value.starts_with('='))
            });
        Some(set.map_or(start, |(line, _)| line))
    }
}

/// What the game makes of the items and models of a mod folder. It adds a
/// warning for each mistake. `taken` finds who else has which model, and it
/// runs only for a mod with a model that has a number. Without an install of
/// the game nothing is checked.
pub fn content_checked(
    checked: &Checked,
    discovery: &Discovery,
    taken: &dyn Fn() -> Taken,
    warnings: &mut Vec<String>,
) {
    let (items, models) = (checked.items(), checked.models());
    let ModManifest { id, game, .. } = checked.manifest;
    if (items.is_empty() && models.is_empty()) || discovery.get(*game).is_none() {
        return;
    }
    let install = play(checked, discovery);
    let opened = install.as_ref().map_err(Clone::clone);
    let resolver = match opened.and_then(|install| install.base()) {
        Ok(resolver) => resolver,
        Err(why) => {
            warnings.push(format!(
                "{id}: the game does not start with this mod: {why}"
            ));
            return;
        }
    };
    let source = ResolverSource(resolver);
    let mut found = Vec::new();
    // The items that use each model of the mod.
    let mut used: BTreeMap<String, &ItemUse> = BTreeMap::new();
    for item in &items {
        if let Some(model) = asset_odyssey::creature::item_model(&source, &item.template) {
            used.insert(model, item);
        }
    }
    let numbered: Vec<&String> = models
        .keys()
        .filter(|name| number_of(name).is_some())
        .collect();
    if !numbered.is_empty() {
        let taken = taken();
        for name in numbered {
            found.extend(number_checked(
                checked,
                name,
                &models[name],
                used.get(name),
                &taken,
            ));
        }
    }
    warnings.extend(found.iter().map(|failure| format!("{id}/{failure}")));
}

/// Opens the game with only the mod of `checked` over it.
fn play(checked: &Checked, discovery: &Discovery) -> Result<Arc<Install>, String> {
    let ModManifest { id, game, .. } = checked.manifest;
    let profile = crate::cli_mod::clean_profile(*game, id, &[(id, checked.dir)]);
    let loaded = LoadedProfile::from_profile(profile, None)?;
    installs::open_with_profile(discovery, *game, &loaded, None)
}

/// The item class and the number in the name of an item's model, such as
/// `w_lghtsbr` and 143 in `w_lghtsbr_143`.
fn number_of(model: &str) -> Option<(&str, u16)> {
    let (class, number) = model.rsplit_once('_')?;
    let digits = number.len() == 3 && number.bytes().all(|byte| byte.is_ascii_digit());
    (digits && !class.is_empty()).then_some((class, number.parse().ok()?))
}

/// The mistake that the number of the mod's model `name` is taken. Another
/// mod with the same model is always a mistake. The game's own model is one
/// only when `item` is a new item of the mod, because a mod may replace the
/// look of the game's own items.
fn number_checked(
    checked: &Checked,
    name: &str,
    file: &str,
    item: Option<&&ItemUse>,
    taken: &Taken,
) -> Option<Failure> {
    let (class, _) = number_of(name)?;
    let mods = taken.mods(name);
    let who = match mods.as_slice() {
        [] if item.is_some() && taken.owners(name).any(|owner| *owner == Owner::Game) => {
            "the game has a model with this name too, so the item and the game's own items look the same".to_string()
        }
        [] => return None,
        [one] => format!("the mod {one} has a model with this name too, so the game uses only one of the two"),
        more => format!("the mods {} have a model with this name too, so the game uses only one of them", more.join(", ")),
    };
    let named = |number| model_numbers::model_and_icon(class, number);
    let free = taken.free(model_numbers::MODELS, &checked.manifest.id, &named);
    let advice = free.map_or_else(String::new, |number| {
        format!(". The number {number} is free. Use it for ModelVariation and in the names of the model and its icon")
    });
    Some(Failure {
        file: item.map_or(file, |item| &item.file).to_string(),
        line: item.and_then(|item| checked.line(item, "ModelVariation")),
        why: format!("the model {name} has a number that is taken: {who}{advice}"),
    })
}
