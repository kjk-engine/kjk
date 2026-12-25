//! What `kjk mod check` says about a mod's own content.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use asset_odyssey::creature::{self, Tables};
use asset_odyssey::item;
use asset_odyssey::module::Source as GameSource;
use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use kjk_game::installs::{self, Install};
use kjk_game::profile::LoadedProfile;
use kjk_game::viewer::{self, ResolverSource};
use kjk_game::weapons::{GunShape, kotor_blades};
use mod_assets::{Failure, Source, Sources};
use odyssey_mdl::mod_source;
use record::{ModManifest, RecordId, RecordPatch};
use vfs::resolver::Resolver;
use vfs::{DirIndex, Discovery};

use crate::mod_names::names_checked;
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

/// The records of the mod `manifest` in `dir`, each with the mod's ID.
pub fn patches_of(
    manifest: &ModManifest,
    dir: &Path,
) -> Result<Vec<(String, RecordPatch)>, String> {
    let records = dir.join("records");
    if !records.is_dir() {
        return Ok(Vec::new());
    }
    let mut patches = Vec::new();
    for (rel, file) in
        record::collect_rec_files(&records, &records).map_err(|error| error.to_string())?
    {
        let shown = format!("{}/records/{rel}", manifest.id);
        let found = record::parse_record_file(&file, &shown)?;
        patches.extend(found.into_iter().map(|patch| (manifest.id.clone(), patch)));
    }
    Ok(patches)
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

/// A mod that kjk opened together with the game and the other mods of a
/// profile.
pub struct Opened {
    manifest: ModManifest,
    dir: PathBuf,
    index: Option<DirIndex>,
    patches: Vec<(String, RecordPatch)>,
    pub install: Arc<Install>,
}

impl Opened {
    /// Opens the mod in `dir`, which is one of the mods of `profile`.
    pub fn open(
        dir: &Path,
        profile: &LoadedProfile,
        discovery: &Discovery,
    ) -> Result<Opened, String> {
        let manifest = ModManifest::from_file(&dir.join("mod.toml"))?;
        let mut indices = assets_checked(&[(&manifest, dir)], &mut Vec::new())?;
        Ok(Opened {
            index: indices.pop().flatten(),
            patches: patches_of(&manifest, dir)?,
            install: installs::open_with_profile(discovery, manifest.game, profile, None)?,
            dir: dir.to_path_buf(),
            manifest,
        })
    }

    pub fn checked(&self) -> Checked<'_> {
        Checked {
            manifest: &self.manifest,
            dir: &self.dir,
            index: self.index.as_ref(),
            patches: &self.patches,
        }
    }
}

/// A template of a mod, such as an item, from a record or a file.
pub(crate) struct ItemUse {
    pub(crate) template: String,
    /// The path in the mod of the file with the item.
    file: String,
    /// The name of the record, when the file is a record file.
    record: Option<String>,
}

impl Checked<'_> {
    /// Why kjk cannot open the game with only this mod to look at what the
    /// mod does there.
    fn not_alone(&self, discovery: &Discovery) -> Option<&'static str> {
        let mod_toml = self.manifest;
        let sim = mod_toml.wasm.iter().map(|wasm| &wasm.module);
        let view = mod_toml.view_wasm.iter().map(|wasm| &wasm.module);
        let built = |module: &String| self.dir.join(module).is_file();
        if !mod_toml.requires_mods.is_empty() {
            Some(
                "The mod needs other mods, so kjk did not check its items, models and names. Try the mod together with the mods that it needs.",
            )
        } else if discovery.get(mod_toml.game).is_none() {
            Some(
                "No install of the mod's game was found, so kjk did not check the mod's items, models and names.",
            )
        } else if !sim.chain(view).all(built) {
            Some(
                "The mod's WASM module is not built yet, so kjk did not check the mod's items, models and names. Run kjk mod build and check again.",
            )
        } else {
            None
        }
    }

    /// The paths of the mod's game files.
    fn files(&self) -> impl Iterator<Item = &str> {
        self.index
            .into_iter()
            .flat_map(DirIndex::iter)
            .map(|(rel, _)| rel)
    }

    /// Whether the mod has the game file `name`, with its ending, in one of
    /// its folders.
    pub(crate) fn has_file(&self, name: &str) -> bool {
        self.files()
            .any(|rel| rel.rsplit('/').next().is_some_and(|file| file == name))
    }

    /// Whether the mod has a game file with the ending `ending`.
    pub(crate) fn has_type(&self, ending: &str) -> bool {
        self.files().any(|rel| {
            let file = rel.rsplit_once('.');
            file.is_some_and(|(_, own)| own == ending)
        })
    }

    /// The files in the mod's folder `areas`, each with the name of its
    /// module.
    pub(crate) fn area_files(&self) -> Vec<(String, level_data::AreaFile)> {
        let source = record::ModSource::Dir(self.dir.to_path_buf());
        let texts = source.texts("areas", ".toml", false);
        (texts.into_iter().flatten())
            .filter_map(|(_, text)| level_data::AreaFile::parse(&text).ok())
            .map(|area| (area.module.to_ascii_lowercase(), area))
            .collect()
    }

    /// The path in the mod of a record file, whose name in a message starts
    /// with the mod's ID.
    pub(crate) fn own_path<'p>(&self, path: &'p str) -> &'p str {
        let own = path.strip_prefix(&self.manifest.id);
        own.and_then(|rest| rest.strip_prefix('/')).unwrap_or(path)
    }

    /// The mod's templates of the type `wanted`, such as `.uti` for items: the
    /// records and the files.
    pub(crate) fn templates(&self, wanted: ResType) -> Vec<ItemUse> {
        let ending = ending(wanted);
        let records = self.patches.iter().filter_map(|(_, patch)| {
            let RecordId::OverrideGff { kind, resref, .. } = &patch.record else {
                return None;
            };
            (*kind == wanted && !patch.deleted).then(|| ItemUse {
                template: resref.clone(),
                file: self.own_path(&patch.source_file).to_string(),
                record: Some(patch.record.to_string()),
            })
        });
        let files = self.files().filter_map(|rel| {
            let name = rel.rsplit('/').next()?.strip_suffix(ending.as_str())?;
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
    pub(crate) fn models(&self) -> BTreeMap<String, String> {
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

    /// The names of the mod's own textures.
    pub(crate) fn textures(&self) -> BTreeSet<String> {
        let endings = [ResType::TPC, ResType::TGA].map(ending);
        let named = |rel: &str| {
            let file = rel.rsplit('/').next()?;
            let stem = endings
                .iter()
                .find_map(|ending| file.strip_suffix(ending.as_str()));
            stem.map(str::to_string)
        };
        self.files().filter_map(named).collect()
    }

    /// The first line of the record `record` in the mod's record file `file`
    /// for which `is` answers yes. Without such a line it is the line with the
    /// record's name.
    pub(crate) fn line(
        &self,
        file: &str,
        record: &str,
        is: &dyn Fn(&str) -> bool,
    ) -> Option<usize> {
        let text = std::fs::read_to_string(self.dir.join(file)).ok()?;
        let mut lines = lines_of(&text);
        let name = format!("{record:?}");
        let names_it = |value: &str| value.to_ascii_lowercase().starts_with(&name);
        let (start, _) = lines.find(|(_, line)| value_of(line, "record").is_some_and(names_it))?;
        let found = lines
            .take_while(|(_, line)| !line.starts_with("[["))
            .find(|(_, line)| is(line));
        Some(found.map_or(start, |(line, _)| line))
    }

    /// The line on which `item` sets `field`, or else the line with the
    /// record's name.
    fn item_line(&self, item: &ItemUse, field: &str) -> Option<usize> {
        self.line(&item.file, item.record.as_ref()?, &|line| {
            value_of(line, field).is_some()
        })
    }
}

/// The mod's sound and music files that the game cannot play.
fn sounds_checked(checked: &Checked) -> Vec<Failure> {
    let files = checked.index.into_iter().flat_map(DirIndex::iter);
    let sounds = files.filter(|(rel, _)| rel.ends_with(".wav") || rel.ends_with(".mp3"));
    let unread = sounds.filter_map(|(rel, path)| {
        let bytes = std::fs::read(path).map_err(|error| error.to_string());
        let why = bytes
            .and_then(|bytes| kjk_game::sound::check_kotor_file(&bytes))
            .err()?;
        Some(Failure {
            file: rel.to_string(),
            line: None,
            why: format!("the game cannot play this file ({why}). Use a WAV file or an MP3 file"),
        })
    });
    unread.collect()
}

/// The ending of the names of files of the type `kind`, such as `.uti`.
fn ending(kind: ResType) -> String {
    format!(".{}", kind.extension().unwrap_or("bin"))
}

/// The lines of a text file with their numbers, without the comments.
pub(crate) fn lines_of(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let lines = text.lines().enumerate();
    lines
        .map(|(n, line)| (n + 1, line.trim()))
        .filter(|(_, line)| !line.starts_with('#'))
}

/// The value that a line of a TOML file sets `key` to.
pub(crate) fn value_of<'l>(line: &'l str, key: &str) -> Option<&'l str> {
    let after = line.strip_prefix(key)?.trim_start();
    Some(after.strip_prefix('=')?.trim())
}

/// What the game makes of the sounds, texts, items, models and names of a mod
/// folder.
/// It adds a warning for each mistake. `taken` finds who else has which model, and it
/// runs only for a mod with a model that has a number. The result says why
/// nothing was checked, when that is so.
pub fn content_checked(
    checked: &Checked,
    discovery: &Discovery,
    taken: &dyn Fn() -> Taken,
    warnings: &mut Vec<String>,
) -> Option<&'static str> {
    let (items, models) = (checked.templates(ResType::UTI), checked.models());
    let id = &checked.manifest.id;
    let said = |failure: &Failure| format!("{id}/{failure}");
    warnings.extend(sounds_checked(checked).iter().map(said));
    let letters = crate::mod_letters::letters_checked(checked, discovery);
    warnings.extend(letters.iter().map(said));
    let nothing = items.is_empty() && models.is_empty() && checked.patches.is_empty();
    if nothing {
        return None;
    }
    if let Some(why) = checked.not_alone(discovery) {
        return Some(why);
    }
    let install = play(checked, discovery);
    let opened = install.as_ref().map_err(Clone::clone);
    let resolver = match opened.and_then(|install| install.base()) {
        Ok(resolver) => resolver,
        Err(why) => {
            warnings.push(format!(
                "{id}: the game does not start with this mod: {why}"
            ));
            return None;
        }
    };
    let source = ResolverSource(resolver);
    let mut tables = Tables::default();
    let mut found = Vec::new();
    // The items that use each model of the mod.
    let mut used: BTreeMap<String, &ItemUse> = BTreeMap::new();
    let (mut hilts, mut blasters) = (BTreeSet::new(), BTreeSet::new());
    for item in &items {
        let Some(look) = ItemLook::of(&source, &item.template, &mut tables) else {
            if tables.get(&source, "baseitems").is_some() {
                found.push(Failure {
                    file: item.file.clone(),
                    line: checked.item_line(item, "BaseItem"),
                    why: format!(
                        "the game cannot make the item {}. BaseItem must be the number of a row of baseitems.2da",
                        item.template
                    ),
                });
            }
            continue;
        };
        if creature::lightsaber(&source, &item.template, &mut tables) == Some(true) {
            hilts.insert(look.model.clone());
        }
        if look.shoots {
            blasters.insert(look.model.clone());
        }
        found.extend(item_checked(checked, resolver, item, &look));
        used.insert(look.model, item);
    }
    for (name, file) in &models {
        let kind = if hilts.contains(name) || mod_source::is_hilt(name) {
            ModelKind::Hilt
        } else if blasters.contains(name) {
            ModelKind::Blaster
        } else {
            ModelKind::Other
        };
        found.extend(model_checked(checked, resolver, name, file, kind));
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
    found.extend(names_checked(checked, resolver, discovery));
    warnings.extend(found.iter().map(said));
    None
}

/// The files that the game shows for an item.
pub(crate) struct ItemLook {
    /// The model, which is also the name of a model on the floor.
    pub(crate) model: String,
    /// Whether a character has the item in a hand. The game shows any other
    /// item on the floor with a model of its kind when it has no own model.
    pub(crate) in_hand: bool,
    pub(crate) on_body: bool,
    pub(crate) on_head: bool,
    /// The slots of a character that the item fits in, as bits.
    pub(crate) slots: u32,
    /// Whether only creatures have the item, such as claws.
    pub(crate) of_creature: bool,
    /// Whether it is a weapon that shoots.
    shoots: bool,
    /// Whether only droids can use the item.
    pub(crate) for_droids: bool,
    /// The picture in the inventory, unless only creatures have the item.
    pub(crate) icon: Option<String>,
    /// The pictures of the player's bodies with the item on.
    bodies: Vec<String>,
}

impl ItemLook {
    /// The look of the item template `template`. An item that the game cannot
    /// read, or whose kind the game does not have, has none.
    pub(crate) fn of(
        source: &dyn GameSource,
        template: &str,
        tables: &mut Tables,
    ) -> Option<ItemLook> {
        let uti = Gff::parse(&source.read(template, ResType::UTI)?).ok()?;
        let number = |field| uti.root.int(field).unwrap_or(0);
        let kinds = tables.get(source, "baseitems")?;
        let kind = usize::try_from(uti.root.int("BaseItem")?).ok()?;
        let class = kinds.resref(kind, "itemclass")?;
        let slots = kinds.hex(kind, "equipableslots").unwrap_or(0);
        let on_body = slots & item::BODY_SLOT != 0;
        let of_creature = slots & item::CREATURE_SLOTS != 0;
        let paint = number("TextureVar");
        let icon = item::icon_name(&class, on_body, number("ModelVariation"), paint);
        let letter = kinds.text(kind, "bodyvar");
        let letter = letter.filter(|cell| on_body && paint > 0 && cell.len() == 1);
        let bodies = letter.map(|letter| player_bodies(source, &letter, tables));
        Some(ItemLook {
            model: creature::item_model_with(source, template, tables)?,
            in_hand: slots & item::HAND_SLOTS != 0 && !of_creature,
            on_body,
            on_head: slots & item::HEAD_SLOT != 0,
            slots,
            of_creature,
            shoots: kinds.int(kind, "rangedweapon").is_some_and(|it| it != 0),
            for_droids: kinds.int(kind, "droidorhuman") == Some(2),
            icon: (!of_creature).then_some(icon),
            bodies: (bodies.into_iter().flatten())
                .map(|body| format!("{body}{paint:02}"))
                .collect(),
        })
    }

    /// Whether a character can have this item in one hand and `other` in the
    /// other hand. Both are weapons for one hand, and both shoot or neither
    /// does.
    pub(crate) fn pairs_with(&self, other: &ItemLook) -> bool {
        let both = item::HAND_SLOTS;
        let one_hand = |look: &ItemLook| look.in_hand && look.slots & both == both;
        one_hand(self) && one_hand(other) && self.shoots == other.shoots
    }
}

/// The names of the pictures on the bodies that a player can choose, for
/// clothes with the letter `letter`, without the number at the end.
fn player_bodies(source: &dyn GameSource, letter: &str, tables: &mut Tables) -> BTreeSet<String> {
    let rows = player_rows(source, tables);
    let Some(looks) = tables.get(source, "appearance") else {
        return BTreeSet::new();
    };
    let column = format!("tex{}", letter.to_ascii_lowercase());
    (rows.into_iter())
        .filter_map(|row| looks.resref(row, &column))
        .collect()
}

/// The rows of `appearance.2da` that a player can choose for the character.
pub(crate) fn player_rows(source: &dyn GameSource, tables: &mut Tables) -> Vec<usize> {
    let Some(portraits) = tables.get(source, "portraits") else {
        return Vec::new();
    };
    (0..portraits.cells.len())
        .filter(|row| portraits.int(*row, "forpc") == Some(1))
        .filter_map(|row| usize::try_from(portraits.int(row, "appearancenumber")?).ok())
        .collect()
}

/// The mistakes in what the game shows for `item`: a model or a picture that
/// neither the mod nor the game has.
fn item_checked(
    checked: &Checked,
    resolver: &Resolver,
    item: &ItemUse,
    look: &ItemLook,
) -> Vec<Failure> {
    let failure = |field, why| Failure {
        file: item.file.clone(),
        line: checked.item_line(item, field),
        why,
    };
    let drawn = |name: &str| viewer::texture_arc(resolver, name).is_some();
    let ItemLook {
        model,
        in_hand,
        icon,
        bodies,
        ..
    } = look;
    let mut found = Vec::new();
    if *in_hand && resolver.find(model, ResType::MDL).is_none() {
        let why = format!(
            "the item {} uses the model {model}, which neither the mod nor the game has. Add models/{model}.glb, or use the ModelVariation of another model",
            item.template
        );
        found.push(failure("ModelVariation", why));
    }
    let number = if bodies.is_empty() {
        "ModelVariation"
    } else {
        "TextureVar"
    };
    if let Some(icon) = icon.as_ref().filter(|icon| !drawn(icon)) {
        let why = format!(
            "the item {} has no icon in the inventory. Add the picture textures/{icon}.png",
            item.template
        );
        found.push(failure(number, why));
    }
    let missing: Vec<String> = (bodies.iter())
        .filter(|body| !drawn(body))
        .map(|body| format!("textures/{body}.png"))
        .collect();
    if !missing.is_empty() {
        let why = format!(
            "the game shows the clothes {} with their default picture, because no picture has this TextureVar number. Add {}",
            item.template,
            missing.join(" and ")
        );
        found.push(failure(number, why));
    }
    found
}

/// What a model of a mod is.
#[derive(Clone, Copy, PartialEq)]
enum ModelKind {
    Hilt,
    Blaster,
    Other,
}

/// The mistakes in the mod's model `name`, which comes from `file`: a file
/// that the game cannot read, a texture that neither the mod nor the game
/// has, a lightsaber's hilt without a blade, and a blaster without the end of
/// its barrel.
fn model_checked(
    checked: &Checked,
    resolver: &Resolver,
    name: &str,
    file: &str,
    kind: ModelKind,
) -> Vec<Failure> {
    let failure = |why| Failure {
        file: file.to_string(),
        line: None,
        why,
    };
    let model = match viewer::model(resolver, name) {
        Ok(Some(model)) => model,
        Ok(None) => return Vec::new(),
        Err(why) => return vec![failure(format!("the game cannot read the model: {why}"))],
    };
    let sidecar = sidecar_of(file);
    let mut found = Vec::new();
    let placed = viewer::Placed::at(model.clone(), [0.0; 3]);
    let (_, missing) = viewer::textures(resolver, [&placed]);
    for texture in missing {
        let quoted = format!("{texture:?}");
        let text = std::fs::read_to_string(checked.dir.join(&sidecar));
        let line = text.ok().and_then(|text| {
            let mut lines = lines_of(&text);
            lines
                .find(|(_, line)| line.to_ascii_lowercase().contains(&quoted))
                .map(|(line, _)| line)
        });
        found.push(Failure {
            file: line.map_or(file, |_| &sidecar).to_string(),
            line,
            why: format!(
                "the model {name} uses the texture {texture}, which neither the mod nor the game has. Add the picture textures/{texture}.png, or use the name of another texture"
            ),
        });
    }
    let has_muzzle = GunShape::has_muzzle(&model);
    let lacks = match kind {
        ModelKind::Hilt if kotor_blades(model).is_none() => Some(format!(
            "the hilt {name} has no blade, so nothing lights up when a character draws it. Add a [[blades]] table to {sidecar}, which says where the blade starts and how long it is"
        )),
        ModelKind::Blaster if !has_muzzle => Some(format!(
            "the blaster {name} does not say where its barrel ends, so its shots start at the height of the hand. Add a [[points]] table to {sidecar} with the name \"bullethook\" and the place of the barrel's end"
        )),
        _ => None,
    };
    if let Some(why) = lacks {
        let mut lack = failure(why);
        if checked.dir.join(&sidecar).is_file() {
            lack.file = sidecar;
        }
        found.push(lack);
    }
    found
}

/// The path of the text file that describes the model in `file`.
fn sidecar_of(file: &str) -> String {
    let stem = [".kjkmdl.toml", ".glb", ".mdl"]
        .iter()
        .find_map(|ending| file.strip_suffix(ending));
    format!("{}.kjkmdl.toml", stem.unwrap_or(file))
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
        line: item.and_then(|item| checked.item_line(item, "ModelVariation")),
        why: format!("the model {name} has a number that is taken: {who}{advice}"),
    })
}
