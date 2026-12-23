//! `kjk mod patch`: a small mod with the values that the player chose, for two
//! mods that set the same fields to different values (`M201`).
//!
//! The patch is a mod in My mods. It has the chosen fields in a record file,
//! it needs both mods, and it loads after them. Its `patch.toml` says for each
//! field whose value it has, and what both mods had. So kjk knows which
//! conflicts the patch settles, and it can say when one of the mods has
//! another value now (`M210`).

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use record::differ::{
    Difference, FieldChange, ModChanges, NoChoice, agree, differences, field_name, op_toml,
    records_toml,
};
use record::{FieldOp, FieldValue, ModSource, RecordId};
use serde::Serialize;
use serde_json::{Value, json};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, value};
use vfs::Game;
use vfs::profile::{Profile, ProfileLayer};

use crate::bus::{Service, Target, find_layer};
use crate::issues::{self, Issue, count};
use crate::mcp::call_hint;
use crate::text::quote;
use crate::{Error, Paths, Result, fsio, store, untrusted};

/// The file in a patch that names its two mods and the chosen values.
pub const PATCH_FILE: &str = "patch.toml";

/// The record file of a patch.
const RECORDS_FILE: &str = "records/patch.rec.toml";

/// The most bytes that kjk reads of a `patch.toml`.
const MOST_BYTES: u64 = 16 * 1024 * 1024;

/// How many fields an answer lists, at most.
pub const FIELDS_SHOWN: usize = 500;

/// One field of a patch.
#[derive(Clone, Debug, PartialEq)]
struct Taken {
    /// The name of the field, such as `k1:2da/baseitems/vibroblade/cost`.
    name: String,
    /// Which of the two mods has the chosen value.
    from: usize,
    /// What the two mods had when kjk made the patch, as TOML.
    values: [String; 2],
}

/// What the `patch.toml` of a mod says.
#[derive(Clone, Debug, PartialEq)]
struct PatchFile {
    /// The IDs of the two mods.
    mods: [String; 2],
    taken: Vec<Taken>,
}

/// The two strings of the list `item`.
fn two(item: Option<&Item>) -> Option<[String; 2]> {
    let list = item?.as_array()?;
    let texts: Option<Vec<String>> = (list.iter())
        .map(|text| Some(text.as_str()?.to_string()))
        .collect();
    texts?.try_into().ok()
}

fn list(texts: &[String; 2]) -> Item {
    value(texts.iter().map(String::as_str).collect::<Array>())
}

impl PatchFile {
    /// The patch in the mod `source`, when it has a `patch.toml` that kjk can
    /// read.
    fn of(source: &ModSource) -> Option<PatchFile> {
        let text = source.read_to_string(PATCH_FILE, MOST_BYTES).ok()?;
        let doc: DocumentMut = text.parse().ok()?;
        let mods = two(doc.get("mods"))?;
        let field = |table: &Table| {
            let from = table.get("take")?.as_str()?;
            Some(Taken {
                name: table.get("field")?.as_str()?.to_string(),
                from: mods.iter().position(|id| id == from)?,
                values: two(table.get("values"))?,
            })
        };
        let taken = match doc.get("fields") {
            Some(fields) => (fields.as_array_of_tables()?.iter())
                .map(field)
                .collect::<Option<_>>()?,
            None => Vec::new(),
        };
        Some(PatchFile { mods, taken })
    }

    fn toml(&self) -> String {
        let mut doc = DocumentMut::new();
        doc.insert("mods", list(&self.mods));
        let fields: ArrayOfTables = (self.taken.iter())
            .map(|taken| {
                let mut table = Table::new();
                table.insert("field", value(&taken.name));
                table.insert("take", value(&self.mods[taken.from]));
                table.insert("values", list(&taken.values));
                table
            })
            .collect();
        doc.insert("fields", Item::ArrayOfTables(fields));
        format!(
            "# kjk mod patch wrote this file. It says for each field which mod's value the\n# patch has, and what the two mods had then. kjk compares them with the mods, and\n# it tells you when the patch no longer fits.\n{doc}"
        )
    }

    /// Whether the patch is for the mods `one` and `other`, in any order.
    fn is_for(&self, one: &str, other: &str) -> bool {
        self.mods == [one, other] || self.mods == [other, one]
    }

    fn takes(&self, name: &str) -> Option<&Taken> {
        self.taken.iter().find(|taken| taken.name == name)
    }
}

/// `change` as TOML, for the comparison with a later version of the mod.
fn written(change: &FieldChange) -> String {
    (change.op.as_ref()).map_or_else(String::new, |op| op_toml(op).to_string())
}

/// `change` as an answer shows it. A field without a value is `null`.
fn shown(change: &FieldChange) -> Value {
    match &change.op {
        None | Some(FieldOp::Clear) => Value::Null,
        Some(FieldOp::Set(FieldValue::Str(text))) if text.is_empty() => Value::Null,
        Some(FieldOp::Set(FieldValue::Str(text))) => json!(text),
        Some(op) => json!(op_toml(op).to_string()),
    }
}

/// One mod that the game loads.
struct Loaded {
    layer: String,
    id: String,
    redistributable: bool,
    source: ModSource,
    patch: Option<PatchFile>,
    changes: OnceCell<ModChanges>,
}

impl Loaded {
    /// The fields that the mod's records change.
    fn changes(&self) -> &ModChanges {
        self.changes
            .get_or_init(|| ModChanges::of(&self.source).unwrap_or_else(|_| ModChanges::default()))
    }
}

/// The mods that the game loads with a profile, in their order.
pub(crate) struct Mods(Vec<Loaded>);

impl Mods {
    /// The mods `solved`. `sources` are their files, and `named` is the name
    /// that the profile has for a mod's ID.
    pub(crate) fn of(
        solved: &[record::SolvedMod],
        sources: &record::ModSources,
        named: &dyn Fn(&str) -> String,
    ) -> Mods {
        let loaded = solved.iter().filter_map(|each| {
            let source = sources.get(&each.root).ok()?;
            Some(Loaded {
                layer: named(&each.manifest.id),
                id: each.manifest.id.clone(),
                redistributable: each.manifest.redistributable,
                patch: PatchFile::of(&source),
                source,
                changes: OnceCell::new(),
            })
        });
        Mods(loaded.collect())
    }

    fn by_id(&self, id: &str) -> Option<&Loaded> {
        self.0.iter().find(|each| each.id == id)
    }

    /// The patches of the mods `one` and `other`, by ID.
    fn patches(&self, one: &str, other: &str) -> impl Iterator<Item = (&Loaded, &PatchFile)> {
        (self.0.iter())
            .filter_map(|each| Some((each, each.patch.as_ref()?)))
            .filter(move |(_, patch)| patch.is_for(one, other))
    }

    /// Whether `later` changes `field` of `record` in a way that the player
    /// has to know, after `earlier` changed it. Two mods with the same value
    /// do not differ. A patch settles the fields that it has a value for,
    /// between its two mods and between each of them and the patch.
    pub(crate) fn differ(
        &self,
        earlier: &str,
        later: &str,
        record: &RecordId,
        field: &str,
    ) -> bool {
        let (Some(one), Some(other)) = (self.by_id(earlier), self.by_id(later)) else {
            return true;
        };
        let name = field_name(record, field);
        let takes = |patch: &PatchFile| patch.takes(&name).is_some();
        let own = [(one, other), (other, one)].into_iter().any(|(each, its)| {
            (its.patch.as_ref()).is_some_and(|patch| patch.mods.contains(&each.id) && takes(patch))
        });
        let settled = own || (self.patches(earlier, later)).any(|(_, patch)| takes(patch));
        !settled && !agree(one.changes(), other.changes(), record, field)
    }

    /// Whether a patch can choose a value of the mods `one` and `other`.
    pub(crate) fn can_patch(&self, one: &str, other: &str) -> bool {
        match (self.by_id(one), self.by_id(other)) {
            (Some(one), Some(other)) => (differences(one.changes(), other.changes()).iter())
                .any(|difference| difference.no_choice.is_none()),
            _ => false,
        }
    }

    /// The names of the fields of the patch `patch` for which one of its mods
    /// has another value now. A patch with a missing mod has none, because
    /// kjk pauses it.
    fn outdated<'a>(&self, patch: &'a PatchFile) -> Vec<&'a str> {
        let [Some(one), Some(other)] = patch.mods.each_ref().map(|id| self.by_id(id)) else {
            return Vec::new();
        };
        let now: BTreeMap<String, [String; 2]> = differences(one.changes(), other.changes())
            .into_iter()
            .map(|each| (each.name(), each.sets.each_ref().map(written)))
            .collect();
        (patch.taken.iter())
            .filter(|taken| now.get(&taken.name) != Some(&taken.values))
            .map(|taken| taken.name.as_str())
            .collect()
    }

    /// The warnings about patches that no longer fit their mods (`M210`).
    pub(crate) fn unfitting(&self) -> Vec<Issue> {
        (self.0.iter())
            .filter_map(|each| {
                let patch = each.patch.as_ref()?;
                let changed = self.outdated(patch).len();
                let mods = patch.mods.each_ref().map(|id| {
                    self.by_id(id)
                        .map_or_else(|| id.clone(), |found| found.layer.clone())
                });
                (changed > 0).then(|| unfitting(&each.layer, &mods, changed))
            })
            .collect()
    }

    /// The mod `name` of `profile`, which the game must load.
    fn loaded(&self, profile: &Profile, name: &str) -> Result<&Loaded> {
        let layer = &profile.layers[find_layer(profile, name)?];
        if layer.kind.is_foundation() {
            return Err(Error::bad(format!(
                "{} is part of the game, and a patch is for two mods.",
                layer.name
            )));
        }
        if let Some(found) = self.0.iter().find(|each| each.layer == layer.name) {
            return Ok(found);
        }
        Err(if layer.enabled {
            Error::bad(format!(
                "The game loads no records of {}. The mod has no mod.toml, or kjk pauses the mod, or kjk cannot read its mod.toml. A patch works only with the .rec.toml files of mods that the game loads.",
                layer.name
            ))
            .hints("kjk mod issues", call_hint("issues", &[]))
        } else {
            Error::bad(format!(
                "{} is off, and a patch is for two mods that the game loads.",
                layer.name
            ))
            .hints(
                format!("kjk mod enable {}", quote(&layer.name)),
                call_hint("enable", &[("name", json!(layer.name))]),
            )
        })
    }

    /// The two mods `names` of `profile`, in the order in which they load.
    fn pair(&self, profile: &Profile, names: &[String; 2]) -> Result<Pair<'_>> {
        let [one, other] = names.each_ref().map(|name| self.loaded(profile, name));
        let mut mods = [one?, other?];
        if mods[0].id == mods[1].id {
            return Err(Error::bad("A patch needs two different mods."));
        }
        let place = |id: &str| self.0.iter().position(|each| each.id == id);
        mods.sort_by_key(|each| place(&each.id));
        let differences = differences(mods[0].changes(), mods[1].changes());
        Ok(Pair {
            all: self,
            mods,
            differences,
        })
    }

    /// The name of the last mod that changes the field of `difference`. The
    /// game uses its value.
    fn last_with(&self, difference: &Difference) -> Option<&str> {
        let names = difference
            .sets
            .each_ref()
            .map(|set| set.name.to_ascii_lowercase());
        (self.0.iter().rev())
            .find(|each| {
                (names.iter()).any(|name| each.changes().get(&difference.record, name).is_some())
            })
            .map(|each| each.layer.as_str())
    }
}

/// The warning that the patch `patch` no longer fits `mods`, because they have
/// `changed` other values now.
fn unfitting(patch: &str, mods: &[String; 2], changed: usize) -> Issue {
    let [one, other] = mods;
    let words = [one, other].map(|name| quote(name));
    Issue::new(
        "M210",
        format!("{patch} no longer fits {one} and {other}."),
        vec![patch.to_string(), one.clone(), other.clone()],
    )
    .with_body(format!(
        "{one} or {other} changed after kjk made the patch, and {} of the patch no longer {} them. The game still uses the values of the patch.",
        count(changed, "value"),
        if changed == 1 { "matches" } else { "match" },
    ))
    .fix(
        "Make the patch again with the same choices",
        &[format!("patch {} {} --again", words[0], words[1])],
    )
    .fix("Remove the patch", &[format!("remove {}", quote(patch))])
}

/// Two mods and the fields that they set to different values.
struct Pair<'a> {
    all: &'a Mods,
    /// The two mods, the one that loads first at the front.
    mods: [&'a Loaded; 2],
    differences: Vec<Difference>,
}

/// The fields that two mods set to different values.
#[derive(Clone, Debug, Serialize)]
pub struct PatchView {
    pub ok: bool,
    /// The slug of the profile.
    pub profile: String,
    /// The two mods, in the order in which they load.
    pub mods: [String; 2],
    /// The patch of the two mods that the profile has, if any.
    pub patch: Option<String>,
    /// How many fields the two mods set to different values.
    pub count: usize,
    /// `fields`, at most [`FIELDS_SHOWN`] of them.
    pub untrusted_metadata: Value,
}

impl Pair<'_> {
    fn ids(&self) -> [String; 2] {
        self.mods.map(|each| each.id.clone())
    }

    fn layers(&self) -> [String; 2] {
        self.mods.map(|each| each.layer.clone())
    }

    /// The newest patch of the two mods.
    fn patch(&self) -> Option<(&Loaded, &PatchFile)> {
        let [one, other] = self.mods;
        self.all.patches(&one.id, &other.id).last()
    }

    /// The fields as an answer shows them. `values` and `files` have what each
    /// of the two mods has, in the order of the mods.
    fn fields(&self) -> Value {
        let patch = self.patch();
        let row = |each: &Difference| {
            let name = each.name();
            let taken = patch.and_then(|(_, patch)| {
                let from = &patch.mods[patch.takes(&name)?.from];
                Some(self.all.by_id(from)?.layer.as_str())
            });
            json!({
                "field": name,
                "record": each.record.to_string(),
                "name": each.field,
                "values": each.sets.each_ref().map(shown),
                "files": each.sets.each_ref().map(|set| set.file.as_str()),
                "used": self.all.last_with(each),
                "taken": taken,
                "can_choose": each.no_choice.is_none(),
                "why_not": each.no_choice.map(NoChoice::text),
            })
        };
        (self.differences.iter())
            .take(FIELDS_SHOWN)
            .map(row)
            .collect()
    }

    /// The two mods as the command `patch` names them.
    fn command(&self) -> String {
        let [one, other] = self.layers();
        format!("kjk mod patch {} {}", quote(&one), quote(&other))
    }

    fn values_hint(&self) -> [String; 2] {
        let [one, other] = self.layers();
        [
            self.command(),
            call_hint("patch_values", &[("mods", json!([one, other]))]),
        ]
    }

    /// The places in `differences` that `name` names: a field, every field of
    /// a record, or the end of a field's name when only one field has it.
    fn named(&self, name: &str) -> Result<Vec<usize>> {
        let names: Vec<String> = self.differences.iter().map(Difference::name).collect();
        let places = |fits: &dyn Fn(&str) -> bool| -> Vec<usize> {
            (names.iter().enumerate())
                .filter(|(_, each)| fits(each))
                .map(|(place, _)| place)
                .collect()
        };
        let wanted = name.trim_matches('/').to_ascii_lowercase();
        let whole = |each: &str| each.eq_ignore_ascii_case(&wanted);
        let inside = |each: &str| {
            let each = each.to_ascii_lowercase();
            (each.strip_prefix(&wanted)).is_some_and(|rest| rest.starts_with('/'))
        };
        let end = |each: &str| {
            let each = each.to_ascii_lowercase();
            (each.strip_suffix(&wanted)).is_some_and(|rest| rest.ends_with('/'))
        };
        let [cli, mcp] = self.values_hint();
        for fits in [&whole as &dyn Fn(&str) -> bool, &inside] {
            let found = places(fits);
            if !found.is_empty() {
                return Ok(found);
            }
        }
        match places(&end).as_slice() {
            [one] => Ok(vec![*one]),
            [] => Err(Error::bad(format!(
                "The two mods set no field {} to different values.",
                quote(&untrusted::clean(name))
            ))
            .hints(cli, mcp)),
            several => Err(Error::bad(format!(
                "{} fields end with {}, so kjk needs the whole name of the field.",
                several.len(),
                quote(&untrusted::clean(name))
            ))
            .hints(cli, mcp)),
        }
    }

    /// Whose value the patch has for each field, by its place in
    /// `differences`: the choices of the older patch, and `take` over them.
    fn choices(&self, take: &BTreeMap<String, String>) -> Result<BTreeMap<usize, usize>> {
        let mut chosen = BTreeMap::new();
        if let Some((_, patch)) = self.patch() {
            for (place, each) in self.differences.iter().enumerate() {
                let taken = patch
                    .takes(&each.name())
                    .filter(|_| each.no_choice.is_none());
                let from = taken.and_then(|taken| {
                    (self.mods.iter()).position(|each| each.id == patch.mods[taken.from])
                });
                chosen.extend(from.map(|from| (place, from)));
            }
        }
        let mut wishes = Vec::new();
        for (name, from) in take {
            let from = (self.mods.iter())
                .position(|each| each.layer.eq_ignore_ascii_case(from))
                .ok_or_else(|| {
                    let [one, other] = self.layers();
                    Error::bad(format!(
                        "A patch of {one} and {other} cannot take a value of {}.",
                        quote(&untrusted::clean(from))
                    ))
                })?;
            wishes.push((self.named(name)?, from));
        }
        // The choice for one field counts more than the one for its record.
        wishes.sort_by_key(|(places, _)| std::cmp::Reverse(places.len()));
        for (places, from) in wishes {
            let one = places.len() == 1;
            for place in places {
                match self.differences[place].no_choice {
                    None => {
                        chosen.insert(place, from);
                    }
                    Some(why) if one => return Err(Error::bad(why.text())),
                    Some(_) => {}
                }
            }
        }
        Ok(chosen)
    }

    /// The files of the patch `id` with the values that `chosen` names.
    fn files(&self, id: &str, game: Game, chosen: &BTreeMap<usize, usize>) -> Files {
        let taken = |(place, from): (&usize, &usize)| {
            let each = &self.differences[*place];
            Taken {
                name: each.name(),
                from: *from,
                values: each.sets.each_ref().map(written),
            }
        };
        let patch = PatchFile {
            mods: self.ids(),
            taken: chosen.iter().map(taken).collect(),
        };
        let records = records_toml(chosen.iter().filter_map(|(place, from)| {
            let each = &self.differences[*place];
            let set = &each.sets[*from];
            Some((&each.record, set.name.as_str(), set.op.as_ref()?))
        }));
        // The values are the work of the two mods, so the patch may go to
        // other players only when both mods may.
        let redistributable = self.mods.iter().all(|each| each.redistributable);
        Files(vec![
            (
                "mod.toml",
                manifest(id, game, &patch.mods, &self.layers(), redistributable),
            ),
            (PATCH_FILE, patch.toml()),
            (RECORDS_FILE, records),
        ])
    }
}

/// The `mod.toml` of the patch `id` for `mods`, which the profile calls
/// `layers`.
fn manifest(
    id: &str,
    game: Game,
    mods: &[String; 2],
    layers: &[String; 2],
    redistributable: bool,
) -> String {
    let [one, other] = layers;
    let mut about = Table::new();
    about.insert("id", value(id));
    about.insert("name", value(format!("Patch for {one} and {other}")));
    about.insert("version", value("1.0.0"));
    about.insert("game", value(game.key()));
    about.insert("engine_api", value(record::SUPPORTED_ENGINE_API));
    about.insert(
        "description",
        value(format!(
            "{one} and {other} set the same fields to different values. This mod has the values that you chose."
        )),
    );
    about.insert("redistributable", value(redistributable));
    let of = |key: &str| {
        let mut table = Table::new();
        table.insert(key, list(mods));
        Item::Table(table)
    };
    let mut capabilities = Table::new();
    capabilities.insert("records", value(true));
    let mut doc = DocumentMut::new();
    doc.insert("mod", Item::Table(about));
    doc.insert("requires", of("mods"));
    doc.insert("order", of("after"));
    doc.insert("capabilities", Item::Table(capabilities));
    doc.to_string()
}

/// The files of a patch, each with its path in the mod.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Files(Vec<(&'static str, String)>);

impl Files {
    fn write(&self, folder: &Path) -> Result<()> {
        let written = self
            .0
            .iter()
            .try_for_each(|(file, text)| fsio::write_atomic(&folder.join(file), text.as_bytes()));
        written.map_err(|error| Error::io(folder.display(), error))
    }

    /// Whether the folder `folder` has exactly these texts.
    fn are_in(&self, folder: &Path) -> bool {
        (self.0.iter()).all(|(file, text)| {
            std::fs::read_to_string(folder.join(file)).is_ok_and(|there| there == *text)
        })
    }
}

/// A patch that kjk made and whose folder in My mods does not exist yet. The
/// check of the profile reads its files in a staging folder.
pub(crate) struct NewPatch {
    folder: PathBuf,
    staged: PathBuf,
    files: Files,
}

impl NewPatch {
    /// The path that the profile has for the patch, and the staging folder.
    pub(crate) fn staged(&self, paths: &Paths) -> (PathBuf, PathBuf) {
        (
            paths.relative_to_profiles(&self.folder),
            self.staged.clone(),
        )
    }

    /// The digest of the files. A plan keeps it, so that the approval is
    /// refused when one of the mods has another value since.
    pub(crate) fn stamp(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        for (file, text) in &self.files.0 {
            hasher.update(file.as_bytes());
            hasher.update(&[0]);
            hasher.update(text.as_bytes());
            hasher.update(&[0]);
        }
        hasher.finalize().to_hex().to_string()
    }

    /// Writes the patch into a new folder in My mods.
    pub(crate) fn keep(&self) -> Result<()> {
        let made = std::fs::create_dir_all(self.folder.parent().unwrap_or(&self.folder))
            .and_then(|()| std::fs::create_dir(&self.folder));
        made.map_err(|error| Error::io(self.folder.display(), error))?;
        let written = self.files.write(&self.folder);
        if written.is_err() {
            self.take_back();
        }
        written
    }

    /// Deletes the folder in My mods that [`NewPatch::keep`] made.
    pub(crate) fn take_back(&self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Drop for NewPatch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.staged);
    }
}

/// What `patch` does to a profile.
pub(crate) struct Made {
    /// The ID of the patch.
    pub id: String,
    /// The folder of the patch in My mods.
    pub folder: PathBuf,
    /// The mod after which the patch loads.
    pub after: String,
    /// The older patches of the two mods, which leave the profile.
    pub replaces: Vec<String>,
    /// How many values the patch has.
    pub values: usize,
    /// The files of the patch, when My mods does not have it yet.
    pub new: Option<NewPatch>,
}

/// The name of a patch of the mods `ids`, for the attempt `nth`, which starts
/// at 1.
fn patch_id(ids: &[String; 2], nth: usize) -> String {
    let base = crate::slug::slug(&format!("patch-{}-{}", ids[0], ids[1]), "patch");
    match nth {
        1 => base,
        nth => crate::slug::with_suffix(&base, &nth.to_string()),
    }
}

/// Makes the patch of the mods `mods` of `profile` with the values `take` and
/// the values of the older patch. `again` says that the older choices are
/// enough.
pub(crate) fn make(
    paths: &Paths,
    profile: &Profile,
    mods: &[String; 2],
    take: &BTreeMap<String, String>,
    again: bool,
) -> Result<Made> {
    let loaded = issues::loaded(profile, paths);
    let pair = loaded.pair(profile, mods)?;
    let [cli, mcp] = pair.values_hint();
    if take.is_empty() && !again {
        return Err(Error::bad(
            "A patch needs to know whose value it takes for at least one field.",
        )
        .hints(
            format!("{cli}, then add --take <field>=<mod>"),
            format!("{mcp}, then call the tool patch with \"take\""),
        ));
    }
    let [one, other] = pair.layers();
    let older = pair.patch();
    if again && older.is_none() {
        return Err(Error::bad(format!(
            "The profile has no patch of {one} and {other} that kjk could make again."
        ))
        .hints(cli, mcp));
    }
    let chosen = pair.choices(take)?;
    if chosen.is_empty() {
        let error = Error::bad(format!(
            "{one} and {other} have the same values now for every field of the patch, so the patch is not needed."
        ));
        let Some((patch, _)) = older else {
            return Err(error);
        };
        return Err(error.hints(
            format!("kjk mod remove {}", quote(&patch.layer)),
            call_hint("remove", &[("name", json!(patch.layer))]),
        ));
    }
    let ids = pair.ids();
    let replaces: Vec<&str> = (loaded.patches(&ids[0], &ids[1]))
        .map(|(patch, _)| patch.layer.as_str())
        .collect();
    let taken = |id: &str| {
        profile.layers.iter().any(|layer| layer.name == id)
            || crate::library::entries(paths)
                .is_ok_and(|entries| entries.iter().any(|entry| entry.id == id))
    };
    let mut nth = 1;
    let (id, folder, files) = loop {
        let id = patch_id(&ids, nth);
        let folder = paths.projects.join(&id);
        let files = pair.files(&id, profile.game, &chosen);
        // The same patch can be there already, for example after an undo.
        let same = files.are_in(&folder);
        if same || (!folder.exists() && !taken(&id)) {
            break (id, folder, (!same).then_some(files));
        }
        nth += 1;
    };
    let new = files
        .map(|files| -> Result<NewPatch> {
            let new = NewPatch {
                folder: folder.clone(),
                staged: paths.staging().join(fsio::unique_name("patch-")),
                files,
            };
            new.files.write(&new.staged)?;
            Ok(new)
        })
        .transpose()?;
    // A new patch goes to the place of the older one, when that is after both
    // mods.
    let place = |name: &str| profile.layers.iter().position(|layer| layer.name == name);
    let later = if place(&one) > place(&other) {
        &one
    } else {
        &other
    };
    let after = (replaces.iter().copied())
        .filter(|name| place(name) > place(later))
        .max_by_key(|name| place(name))
        .unwrap_or(later);
    Ok(Made {
        after: after.to_string(),
        replaces: (replaces.iter())
            .filter(|name| **name != id)
            .map(|name| name.to_string())
            .collect(),
        values: chosen.len(),
        id,
        folder,
        new,
    })
}

/// The fields that the mods `mods` of the profile `target` set to different
/// values. It changes nothing.
pub fn view(service: &Service, target: &Target, mods: &[String]) -> Result<PatchView> {
    let mods = two_mods(mods.to_vec())?;
    let slug = service.resolve(target)?;
    let profile = store::read_profile(&service.paths, &slug)?;
    let loaded = issues::loaded(&profile, &service.paths);
    let pair = loaded.pair(&profile, &mods)?;
    Ok(PatchView {
        ok: true,
        profile: slug,
        mods: pair.layers(),
        patch: pair.patch().map(|(patch, _)| patch.layer.clone()),
        count: pair.differences.len(),
        untrusted_metadata: untrusted::metadata([("fields", pair.fields())]),
    })
}

/// The fields of the issue `issue` of `profile`, for `explain`: `null` for an
/// issue that is not about the values of two mods.
pub(crate) fn fields_of(paths: &Paths, profile: &Profile, issue: &Issue) -> Value {
    let mods = match (issue.code, issue.mods.as_slice()) {
        ("M201", [one, other]) | ("M210", [_, one, other]) => [one.clone(), other.clone()],
        _ => return Value::Null,
    };
    (issues::loaded(profile, paths).pair(profile, &mods)).map_or(Value::Null, |pair| pair.fields())
}

/// The sentences for `kjk mod check` of the patch in `folder`: one for each
/// profile whose mods no longer have the values that the patch chose between.
pub fn unfitting_in_profiles(paths: &Paths, folder: &Path) -> Vec<String> {
    if !folder.join(PATCH_FILE).is_file() {
        return Vec::new();
    }
    let base = paths.profiles();
    let uses = |layer: &&ProfileLayer| {
        let path = layer.path.as_ref().filter(|_| layer.enabled);
        path.is_some_and(|path| crate::query::points_into(&base, path, folder))
    };
    (store::profile_slugs(paths).into_iter())
        .filter_map(|slug| {
            let profile = store::read_profile(paths, &slug).ok()?;
            let layer = profile.layers.iter().find(uses)?;
            let found = issues::loaded(&profile, paths).unfitting();
            let issue = (found.iter()).find(|issue| issue.mods.first() == Some(&layer.name))?;
            Some(format!(
                "In the profile {slug}, {} {}",
                issue.title, issue.body
            ))
        })
        .collect()
}

/// The two names in `mods`.
pub(crate) fn two_mods(mods: Vec<String>) -> Result<[String; 2]> {
    mods.try_into()
        .map_err(|_| Error::bad("A patch needs the names of two mods."))
}
