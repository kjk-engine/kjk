//! `kjk mod patch`: a small mod with the values that the player chose, for two
//! mods that set the same fields to different values (`M201`).
//!
//! The patch is a mod in My mods. It has the chosen fields in a record file,
//! it needs both mods, and it loads after them. Its `patch.toml` says for each
//! field whose value it has, and what both mods had. So kjk knows which
//! conflicts the patch settles, and it can say when one of the mods has
//! another value now (`M210`).
//!
//! A patch that kjk makes again keeps its ID, because another patch can need
//! it, and its version goes up. Each version has a folder of its own, so that
//! `undo` finds the older one.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use record::differ::{
    Difference, FieldChange, ModChanges, NoChoice, agree, differences, field_name, op_toml,
    records_toml,
};
use record::{FieldOp, FieldValue, ModManifest, ModSource, RecordId};
use serde::Serialize;
use serde_json::{Value, json};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, value};
use vfs::Game;
use vfs::profile::{LayerKind, Profile, ProfileLayer};

use crate::bus::{Service, Target, find_layer};
use crate::fsio::WriteFolder;
use crate::issues::{self, Issue, count};
use crate::mcp::call_hint;
use crate::mod_folder::{self, About};
use crate::text::quote;
use crate::{Error, Paths, Result, Words, fsio, own, store, untrusted};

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
            "# kjk mod patch wrote this file. It lists for each field which mod's value the\n# patch uses, and the values that both mods had when the patch was made. kjk\n# compares them with the mods, and it warns you when the patch no longer fits.\n{doc}"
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

/// `change` as an answer shows it. A field without a value is `null`, and a
/// text without letters is `""`, with the two quotes.
fn shown(change: &FieldChange) -> Value {
    match &change.op {
        None | Some(FieldOp::Clear) => Value::Null,
        Some(FieldOp::Set(FieldValue::Str(text))) if !text.is_empty() => json!(text),
        Some(op) => json!(op_toml(op).to_string()),
    }
}

/// One mod that the game loads.
struct Loaded {
    layer: String,
    manifest: ModManifest,
    source: ModSource,
    patch: Option<PatchFile>,
    /// What [`ModChanges::readable`] says.
    changes: OnceCell<(ModChanges, Vec<String>)>,
}

impl Loaded {
    fn id(&self) -> &str {
        &self.manifest.id
    }

    fn has_id(&self, id: &str) -> bool {
        self.id().eq_ignore_ascii_case(id)
    }

    /// The name of the mod in the profile, for a text.
    fn name(&self) -> String {
        untrusted::clean(&self.layer)
    }

    /// Whether the mod has the name `name` in the profile.
    fn has_name(&self, name: &str) -> bool {
        [&self.layer, &self.name()]
            .iter()
            .any(|own| own.eq_ignore_ascii_case(name))
    }

    /// The title that the mod gives itself, or else its ID.
    fn title(&self) -> String {
        let title = untrusted::clean(&self.manifest.name);
        match title.trim() {
            "" => self.id().to_string(),
            title => title.to_string(),
        }
    }

    fn records(&self) -> &(ModChanges, Vec<String>) {
        (self.changes).get_or_init(|| ModChanges::readable(&self.source))
    }

    /// The fields that the mod's records change.
    fn changes(&self) -> &ModChanges {
        &self.records().0
    }

    /// What is wrong with the record files that kjk cannot read.
    fn broken(&self) -> &[String] {
        &self.records().1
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
                manifest: each.manifest.clone(),
                patch: PatchFile::of(&source),
                source,
                changes: OnceCell::new(),
            })
        });
        Mods(loaded.collect())
    }

    fn by_id(&self, id: &str) -> Option<&Loaded> {
        self.0.iter().find(|each| each.id() == id)
    }

    /// Whether a mod that the game loads needs the mod `id`.
    fn needs(&self, id: &str) -> bool {
        (self.0.iter()).any(|each| {
            each.manifest
                .requires_mods
                .iter()
                .any(|needed| needed == id)
        })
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
            (its.patch.as_ref())
                .is_some_and(|patch| patch.mods.iter().any(|id| id == each.id()) && takes(patch))
        });
        let settled = own || (self.patches(earlier, later)).any(|(_, patch)| takes(patch));
        !settled && !agree(one.changes(), other.changes(), record, field)
    }

    /// Whether a patch can choose a value of the mods `one` and `other`.
    pub(crate) fn can_patch(&self, one: &str, other: &str) -> bool {
        match (self.by_id(one), self.by_id(other)) {
            (Some(one), Some(other)) => {
                one.broken().is_empty()
                    && other.broken().is_empty()
                    && (differences(one.changes(), other.changes()).iter())
                        .any(|difference| difference.no_choice.is_none())
            }
            _ => false,
        }
    }

    /// The warnings about patches that no longer fit their mods (`M210`). A
    /// patch with a missing mod has none, because kjk pauses it. Neither has a
    /// patch of a mod with a record file that kjk cannot read.
    pub(crate) fn unfitting(&self) -> Vec<Issue> {
        (self.0.iter())
            .filter_map(|each| {
                let patch = each.patch.as_ref()?;
                let [one, other] = patch.mods.each_ref().map(|id| self.by_id(id));
                let mods = [one?, other?];
                if mods.iter().any(|each| !each.broken().is_empty()) {
                    return None;
                }
                let now: BTreeMap<String, Difference> =
                    (differences(mods[0].changes(), mods[1].changes()).into_iter())
                        .map(|difference| (difference.name(), difference))
                        .collect();
                let fits = |taken: &&Taken| {
                    let now = now.get(&taken.name);
                    now.is_some_and(|now| now.sets.each_ref().map(written) == taken.values)
                };
                let changed = patch.taken.len() - patch.taken.iter().filter(fits).count();
                let choice = |taken: &Taken| {
                    (now.get(&taken.name)).is_some_and(|now| now.no_choice.is_none())
                };
                let needed = self.needs(each.id());
                let last = self.patches(mods[0].id(), mods[1].id()).last();
                let use_ = if last.is_some_and(|(last, _)| last.id() != each.id()) {
                    Use::Replaced { needed }
                } else if needed || patch.taken.iter().any(choice) {
                    Use::Again
                } else {
                    Use::Nothing
                };
                (changed > 0).then(|| unfitting(each, mods, changed, use_))
            })
            .collect()
    }

    /// The mod `name` of `profile`, which the game must load. The README of a
    /// patch names its two mods by their IDs, because each profile can have
    /// another name for a mod. So `name` can be an ID too.
    fn loaded(&self, profile: &Profile, name: &str) -> Result<&Loaded> {
        let by_id = || {
            let found = self.0.iter().find(|each| each.has_id(name))?;
            (profile.layers.iter()).position(|layer| layer.name == found.layer)
        };
        let place = find_layer(profile, name).or_else(|error| by_id().ok_or(error))?;
        let layer = &profile.layers[place];
        let name = untrusted::clean(&layer.name);
        if layer.kind.is_foundation() {
            return Err(Error::bad(own!(
                "{name} is part of the game, and a patch is for two mods."
            )));
        }
        if let Some(found) = self.0.iter().find(|each| each.layer == layer.name) {
            if found.broken().is_empty() {
                return Ok(found);
            }
            return Err(Error::bad(own!(
                "kjk cannot read every record file of {name}, so it cannot make a patch with the mod."
            ))
            .quoting(found.broken().join(" ")));
        }
        Err(if layer.enabled {
            Error::bad(own!(
                "The game loads no records of {name}. The mod has no mod.toml, or it is paused, or kjk cannot read its mod.toml. A patch works only with the .rec.toml files of mods that the game loads."
            ))
            .hints("kjk mod issues", call_hint("issues", &[]))
        } else {
            Error::bad(own!(
                "{name} is off, and a patch is for two mods that the game loads."
            ))
            .hints(
                own!("kjk mod enable {}", quote(&name)),
                call_hint("enable", &[("name", json!(name))]),
            )
        })
    }

    /// The two mods `names` of `profile`, in the order in which they load.
    fn pair(&self, profile: &Profile, names: &[String; 2]) -> Result<Pair<'_>> {
        let [one, other] = names.each_ref().map(|name| self.loaded(profile, name));
        let mut mods = [one?, other?];
        if mods[0].id() == mods[1].id() {
            return Err(Error::bad("A patch needs two different mods."));
        }
        let place = |id: &str| self.0.iter().position(|each| each.id() == id);
        mods.sort_by_key(|each| place(each.id()));
        let differences = differences(mods[0].changes(), mods[1].changes());
        Ok(Pair {
            all: self,
            mods,
            differences,
        })
    }

    /// The name of the last mod that changes the field of `difference` or
    /// removes its record. The game uses what that mod does.
    fn last_with(&self, difference: &Difference) -> Option<String> {
        (self.0.iter().rev())
            .find(|each| (each.changes()).touches(&difference.record, &difference.field))
            .map(Loaded::name)
    }
}

/// What a patch that no longer fits its mods is good for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// kjk can make it again, because a value is left to choose or another mod
    /// needs the patch.
    Again,
    /// Nothing, because no value is left to choose.
    Nothing,
    /// The profile has a later patch of the same two mods. `needed` says
    /// whether another mod needs this one all the same.
    Replaced { needed: bool },
}

/// The warning that the patch `patch` no longer fits `mods`, because they have
/// `changed` other values now. Its first fix must work, and it must not pause
/// another mod.
fn unfitting(patch: &Loaded, mods: [&Loaded; 2], changed: usize, use_: Use) -> Issue {
    let [one, other] = mods.map(Loaded::name);
    let (matches, values) = match changed {
        1 => ("matches", "value"),
        _ => ("match", "values"),
    };
    let mut body = format!(
        "{one} or {other} changed after kjk made the patch, and {} of the patch no longer {matches} them. The game still uses the patch's {values}.",
        count(changed, "value"),
    );
    body.push_str(match use_ {
        Use::Again => "",
        Use::Nothing => {
            " The two mods no longer conflict on any field of the patch, so the patch is not needed."
        }
        Use::Replaced { needed: false } => " The profile has a newer patch for the two mods.",
        Use::Replaced { needed: true } => {
            " The profile has a newer patch for the two mods, and another mod still needs this older patch. Update or remove that mod before you remove this patch."
        }
    });
    let layers = [patch, mods[0], mods[1]].map(|each| each.layer.clone());
    let mut issue = Issue::new(
        "M210",
        format!("{} no longer fits {one} and {other}.", patch.name()),
        layers.to_vec(),
    )
    .with_body(body);
    if use_ == Use::Again {
        issue = issue.fix(
            "Make the patch again",
            &[format!("patch {} {} --again", quote(&one), quote(&other))],
        );
    }
    if use_ == (Use::Replaced { needed: true }) {
        return issue;
    }
    issue.fix(
        "Remove the patch",
        &[format!("remove {}", quote(&patch.name()))],
    )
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

impl PatchView {
    /// The fields as text for a terminal.
    pub fn text(&self) -> String {
        let [one, other] = self.mods.each_ref().map(String::as_str);
        if self.count == 0 {
            return format!("{one} and {other} set no field to different values.");
        }
        let mut lines = vec![format!(
            "{one} and {other} set {} to different values.",
            count(self.count, "field")
        )];
        let fields = self.untrusted_metadata["fields"].as_array();
        for field in fields.into_iter().flatten() {
            // A name such as `(row)` means the whole record, which one of the
            // two mods removes.
            let whole = (field["name"].as_str()).is_some_and(|name| name.starts_with('('));
            let value = |value: &Value| match value {
                Value::Null if whole => "removes the record".to_string(),
                Value::Null => "cleared".to_string(),
                _ if whole => "changes the record".to_string(),
                value => (value.as_str()).map_or_else(|| value.to_string(), str::to_string),
            };
            let used = field["used"].as_str();
            lines.push(field["field"].as_str().unwrap_or("").to_string());
            for (name, set) in [one, other].into_iter().zip([0, 1]) {
                let wins = match used == Some(name) {
                    true => " (the game uses it)",
                    false => "",
                };
                lines.push(format!(
                    "    {name}: {}{wins}",
                    value(&field["values"][set])
                ));
            }
            if let Some(from) = field["taken"].as_str() {
                lines.push(match field["old_value"].as_str() {
                    Some(old) => format!(
                        "    The patch uses the older value {old} of {from}. Add --again to update the patch."
                    ),
                    None => format!("    The patch uses {from}'s value."),
                });
            }
            let known = [Some(one), Some(other), self.patch.as_deref()];
            if let Some(third) = used.filter(|_| !known.contains(&used)) {
                lines.push(format!(
                    "    {third} also changes this field and loads later, so the game uses {third}'s change."
                ));
            }
            if let Some(why) = field["why_not"].as_str() {
                lines.push(format!("    {why}"));
            }
        }
        if self.count > FIELDS_SHOWN {
            lines.push(format!(
                "The list has only the first {FIELDS_SHOWN} fields."
            ));
        }
        let mut fields = fields.into_iter().flatten();
        lines.push(match fields.any(|field| field["can_choose"] == true) {
            true => format!(
                "Run kjk mod patch {} {} --take <field>=<mod> --profile {} to choose a value.",
                quote(one),
                quote(other),
                self.profile
            ),
            false => "A patch cannot choose between these values. Change the load order of the two mods with kjk mod move instead.".to_string(),
        });
        lines.join("\n")
    }
}

impl Pair<'_> {
    fn ids(&self) -> [String; 2] {
        self.mods.map(|each| each.id().to_string())
    }

    /// The names of the two mods in the profile, for a text.
    fn names(&self) -> [String; 2] {
        self.mods.map(Loaded::name)
    }

    /// The newest patch of the two mods.
    fn patch(&self) -> Option<(&Loaded, &PatchFile)> {
        let [one, other] = self.mods;
        self.all.patches(one.id(), other.id()).last()
    }

    /// The fields as an answer shows them. `values` and `files` have what each
    /// of the two mods has, in the order of the mods. `old_value` is the value
    /// of the patch when the mod that it came from has another one now.
    fn fields(&self) -> Value {
        let patch = self.patch();
        let row = |each: &Difference| {
            let name = each.name();
            let taken = patch.and_then(|(_, patch)| {
                let taken = patch.takes(&name)?;
                let from = self.place(&patch.mods[taken.from])?;
                let had = &taken.values[taken.from];
                let old = (*had != written(&each.sets[from])).then_some(match had.as_str() {
                    "" => "(none)",
                    had => had,
                });
                Some((self.mods[from].name(), old))
            });
            let (taken, old_value) = taken.unzip();
            json!({
                "field": name,
                "record": each.record.to_string(),
                "name": each.field,
                "values": each.sets.each_ref().map(shown),
                "files": each.sets.each_ref().map(|set| set.file.as_str()),
                "used": self.all.last_with(each),
                "taken": taken,
                "old_value": old_value.flatten(),
                "can_choose": each.no_choice.is_none(),
                "why_not": each.no_choice.map(NoChoice::text),
            })
        };
        (self.differences.iter())
            .take(FIELDS_SHOWN)
            .map(row)
            .collect()
    }

    /// Which of the two mods has the ID `id`.
    fn place(&self, id: &str) -> Option<usize> {
        self.mods.iter().position(|each| each.id() == id)
    }

    /// The two mods as the command `patch` names them.
    fn command(&self) -> Words {
        let [one, other] = self.names();
        own!("kjk mod patch {} {}", quote(&one), quote(&other))
    }

    fn values_hint(&self) -> [Words; 2] {
        let [one, other] = self.names();
        [
            self.command(),
            call_hint("patch_values", &[("mods", json!([one, other]))]),
        ]
    }

    /// The places in `differences` that `name` names, and in which way.
    fn named(&self, name: &str) -> Result<(Named, Vec<usize>)> {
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
        type Fits<'a> = &'a dyn Fn(&str) -> bool;
        let ways: [(Named, Fits); 2] = [(Named::Field, &whole), (Named::Record, &inside)];
        for (way, fits) in ways {
            let found = places(fits);
            if !found.is_empty() {
                return Ok((way, found));
            }
        }
        match places(&end).as_slice() {
            [one] => Ok((Named::End, vec![*one])),
            [] => Err(Error::bad(own!(
                "The two mods set no field {} to different values.",
                quote(&untrusted::clean(name))
            ))
            .hints(cli, mcp)),
            several => Err(Error::bad(own!(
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
                let from = taken.and_then(|taken| self.place(&patch.mods[taken.from]));
                chosen.extend(from.map(|from| (place, from)));
            }
        }
        let mut wishes = Vec::new();
        for (name, from) in take {
            let from = (self.mods.iter())
                .position(|each| each.has_name(from))
                .or_else(|| self.mods.iter().position(|each| each.has_id(from)))
                .ok_or_else(|| {
                    let [one, other] = self.names();
                    Error::bad(own!(
                        "A patch for {one} and {other} cannot take a value from {}.",
                        quote(&untrusted::clean(from))
                    ))
                })?;
            wishes.push((self.named(name)?, from));
        }
        // The choice for one field counts more than the one for its record.
        wishes.sort_by_key(|((way, _), _)| *way);
        for ((way, places), from) in wishes {
            let one = way != Named::Record || places.len() == 1;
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

    /// The files of the version `nth` of the patch `id` with the values that
    /// `chosen` names.
    fn files(&self, id: &str, nth: u64, game: Game, chosen: &BTreeMap<usize, usize>) -> Files {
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
        let mut files = vec![
            ("mod.toml", self.manifest(id, nth, game, chosen.is_empty())),
            (PATCH_FILE, patch.toml()),
        ];
        if !chosen.is_empty() {
            files.push((RECORDS_FILE, records));
        }
        Files(files)
    }

    /// The `mod.toml` of the version `nth` of the patch `id`. `empty` says that
    /// the patch has no value.
    fn manifest(&self, id: &str, nth: u64, game: Game, empty: bool) -> String {
        let [one, other] = self.mods.map(Loaded::title);
        let description = match empty {
            false => format!(
                "{one} and {other} set the same fields to different values. This patch sets the values that its maker chose."
            ),
            true => format!(
                "{one} and {other} no longer set the same fields to different values. This patch changes nothing. It is still here because another mod needs it."
            ),
        };
        // The values are the work of the two mods, so the patch may go to
        // other players only when both mods may.
        let redistributable = (self.mods.iter()).all(|each| each.manifest.redistributable);
        let mut about = Table::new();
        about.insert("id", value(id));
        about.insert("name", value(format!("Patch for {one} and {other}")));
        about.insert("version", value(format!("{nth}.0.0")));
        about.insert("game", value(game.key()));
        about.insert("engine_api", value(record::SUPPORTED_ENGINE_API));
        about.insert("description", value(description));
        about.insert("redistributable", value(redistributable));
        let of = |key: &str| {
            let mut table = Table::new();
            table.insert(key, list(&self.ids()));
            Item::Table(table)
        };
        let mut capabilities = Table::new();
        capabilities.insert("records", value(!empty));
        let mut doc = DocumentMut::new();
        doc.insert("mod", Item::Table(about));
        doc.insert("requires", of("mods"));
        doc.insert("order", of("after"));
        doc.insert("capabilities", Item::Table(capabilities));
        doc.to_string()
    }
}

/// In which way a player or an AI names a field. The later one counts more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Named {
    /// The name of its record, which names each of its fields.
    Record,
    /// The end of its name, which no other field has.
    End,
    /// Its whole name.
    Field,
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

    /// Whether the folder `folder` has exactly these texts and no other file.
    /// The player can write anything into the README and the changelog. A
    /// hidden file, such as `.DS_Store`, is no part of a mod.
    fn are_in(&self, folder: &Path) -> bool {
        let same = (self.0.iter()).all(|(file, text)| {
            std::fs::read_to_string(folder.join(file)).is_ok_and(|there| there == *text)
        });
        let shown = |file: &&String| {
            !file.split('/').any(|part| part.starts_with('.')) && !mod_folder::is_document(file)
        };
        same && (ModSource::Dir(folder.to_path_buf()).list_subdir("", ""))
            .is_ok_and(|files| files.iter().filter(shown).count() == self.0.len())
    }
}

/// A patch that kjk made and whose folder in My mods does not exist yet. The
/// check of the profile reads its files in a staging folder.
pub(crate) struct NewPatch {
    folder: PathBuf,
    /// The folder of the version before this one.
    older: Option<PathBuf>,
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
        let written = (self.files.write(&self.folder)).and_then(|()| self.complete());
        if written.is_err() {
            self.take_back();
        }
        written
    }

    /// Adds what the folder of every mod has ([`mod_folder::complete`]). What
    /// the player wrote about the version before stays. Each version has a
    /// folder of its own, so kjk starts no git repository.
    fn complete(&self) -> Result<()> {
        let folder = WriteFolder::at(&self.folder)
            .map_err(|error| Error::io(self.folder.display(), error))?;
        let about = about(&self.folder)?;
        if let Some(older) = &self.older
            && let Ok(before) = self::about(older)
        {
            mod_folder::carry_documents(older, &before, &folder, &about)?;
        }
        mod_folder::complete(&folder, &about, false).map(|_| ())
    }

    /// Deletes the folder in My mods that [`NewPatch::keep`] made.
    pub(crate) fn take_back(&self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// What the documents of the patch in `folder` say.
fn about(folder: &Path) -> Result<About> {
    let mut about = About::at(folder)?;
    let Some(patch) = PatchFile::of(&ModSource::Dir(folder.to_path_buf())) else {
        return Ok(about);
    };
    let [one, other] = &patch.mods;
    (about.made, about.first) = match patch.taken.is_empty() {
        false => (
            "Two mods set the same fields to different values. The maker of this patch chose the value of each field.".into(),
            "Chose the value of each field.",
        ),
        true => (
            "The two mods no longer set the same fields to different values, so this patch changes nothing. It is still here because another mod needs it.".into(),
            "Removed every value, because the two mods no longer conflict. Another mod still needs this patch.",
        ),
    };
    about.install = format!(
        "This patch needs the mods `{one}` and `{other}`. Add both of them to the same profile."
    );
    // The command needs the game when both games have an active profile.
    let game = about.game.key();
    about.change = Some(format!(
        "Do not change the values by hand, because `{PATCH_FILE}` must agree with them. Add both mods and this patch to a profile of kjk, and use the command `kjk mod patch`:

```sh
kjk mod patch {one} {other} --game {game}
kjk mod patch {one} {other} --game {game} --take <field>=<mod>
kjk mod patch {one} {other} --game {game} --again
```

The first command shows the fields and their values. `--take` uses the value of one mod for a field, such as `--take <field>={one}`. `--again` makes the patch again with the same choices and the values that the two mods have now. After `--take` and `--again`, the new version of the patch is in a new folder in My mods, and the profile uses it. These commands run in that folder:

```sh
kjk mod check .
kjk mod try . --in-profile
```

`check` finds mistakes. `try` starts a test game with the mods of the profile and takes pictures. Write each change into `CHANGELOG.md`."
    ));
    let what = "The two mods, and whose value each field has.";
    about.files.push((PATCH_FILE.into(), what.into()));
    Ok(about)
}

impl Drop for NewPatch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.staged);
    }
}

/// What `patch` does to a profile.
pub(crate) struct Made {
    /// The name of the patch in the profile. A new patch has its ID as name.
    pub layer: String,
    /// The folder of the patch in My mods.
    pub folder: PathBuf,
    /// The later one of the two mods. The patch loads after it.
    pub after: String,
    /// The other patches of the two mods, which leave the profile.
    pub replaces: Vec<String>,
    /// How many values the patch has.
    pub values: usize,
    /// The files of the patch, when My mods does not have it yet.
    pub new: Option<NewPatch>,
}

/// `base` for the first of something, and else `base` with the number `nth`.
fn numbered(base: &str, nth: u64) -> String {
    match nth {
        1 => base.to_string(),
        nth => crate::slug::with_suffix(base, &nth.to_string()),
    }
}

/// The number of the version of a patch: 2 for `2.0.0`.
pub(crate) fn version(manifest: &ModManifest) -> u64 {
    let first = manifest.version.split('.').next();
    (first.and_then(|number| number.parse().ok())).unwrap_or(1)
}

/// The patch of two mods that a profile has already.
struct There {
    /// Its name in the profile.
    layer: String,
    manifest: ModManifest,
    folder: PathBuf,
}

/// The patch of the mods `ids` in `profile`: the one that the game loads, or
/// else the last one that is off or paused.
fn there(paths: &Paths, profile: &Profile, ids: &[String; 2], on: Option<&str>) -> Option<There> {
    let read = |layer: &ProfileLayer| {
        let folder = crate::paths::clean(&paths.profiles().join(layer.path.as_ref()?));
        let source = ModSource::open(&folder).ok()?;
        let patch = PatchFile::of(&source)?;
        patch.is_for(&ids[0], &ids[1]).then_some(())?;
        Some(There {
            layer: layer.name.clone(),
            manifest: source.manifest().ok()?,
            folder,
        })
    };
    let mods = |layer: &&ProfileLayer| {
        matches!(layer.kind, LayerKind::ModFolder | LayerKind::KjkMod)
            && on.is_none_or(|name| layer.name == name)
    };
    profile.layers.iter().rev().filter(mods).find_map(read)
}

/// An ID for the first patch of the mods `ids`, which no other mod has.
fn free_id(paths: &Paths, profile: &Profile, ids: &[String; 2]) -> String {
    let base = crate::slug::slug(&format!("patch-{}-{}", ids[0], ids[1]), "patch");
    let library = crate::library::entries(paths).unwrap_or_else(|_| Vec::new());
    let taken = |id: &String| {
        // Another profile can have a patch of the same two mods.
        let other_mod = |folder: PathBuf| {
            let patch = PatchFile::of(&ModSource::Dir(folder.clone()));
            folder.exists() && !patch.is_some_and(|patch| patch.is_for(&ids[0], &ids[1]))
        };
        find_layer(profile, id).is_ok()
            || library
                .iter()
                .any(|entry| entry.id.eq_ignore_ascii_case(id))
            || other_mod(paths.projects.join(id))
    };
    (1..)
        .map(|nth| numbered(&base, nth))
        .find(|id| !taken(id))
        .unwrap_or(base)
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
            cli.then(", then add --take <field>=<mod>"),
            mcp.then(", then call the tool patch with \"take\""),
        ));
    }
    let [one, other] = pair.names();
    let older = pair.patch().map(|(patch, _)| patch);
    if again && older.is_none() {
        return Err(Error::bad(own!(
            "The profile has no patch of {one} and {other} that kjk could make again."
        ))
        .hints(cli, mcp));
    }
    let chosen = pair.choices(take)?;
    // A patch that another mod needs stays in the profile without a value.
    let needed = |patch: &Loaded| again && loaded.needs(patch.id());
    if chosen.is_empty() && !older.is_some_and(needed) {
        let error = Error::bad(own!(
            "{one} and {other} no longer conflict on any field of the patch, so the patch is not needed."
        ));
        let Some(patch) = older else {
            return Err(error);
        };
        return Err(error.hints(
            own!("kjk mod remove {}", quote(&patch.name())),
            call_hint("remove", &[("name", json!(patch.name()))]),
        ));
    }
    let ids = pair.ids();
    let own = there(
        paths,
        profile,
        &ids,
        older.map(|patch| patch.layer.as_str()),
    );
    let id = match &own {
        Some(own) => own.manifest.id.clone(),
        None => free_id(paths, profile, &ids),
    };
    let files = |nth| pair.files(&id, nth, profile.game, &chosen);
    let current = own.as_ref().map_or(0, |own| version(&own.manifest));
    let unchanged = (own.as_ref()).filter(|own| files(current).are_in(&own.folder));
    let (folder, files) = match unchanged {
        Some(own) => (own.folder.clone(), None),
        None => {
            let name = crate::slug::slug(&id, "patch");
            let mut nth = current + 1;
            loop {
                let folder = paths.projects.join(numbered(&name, nth));
                let files = files(nth);
                // The same version can be there already, for example after an
                // undo.
                if files.are_in(&folder) {
                    break (folder, None);
                }
                if folder.symlink_metadata().is_err() {
                    break (folder, Some(files));
                }
                nth += 1;
            }
        }
    };
    let new = files
        .map(|files| -> Result<NewPatch> {
            let new = NewPatch {
                folder: folder.clone(),
                older: own.as_ref().map(|own| own.folder.clone()),
                staged: paths.staging().join(fsio::unique_name("patch-")),
                files,
            };
            new.files.write(&new.staged)?;
            Ok(new)
        })
        .transpose()?;
    let place = |mod_: &&Loaded| (profile.layers.iter()).position(|layer| layer.name == mod_.layer);
    let [first, second] = pair.mods;
    let after = if place(&first) > place(&second) {
        first
    } else {
        second
    };
    let layer = own.map_or(id, |own| own.layer);
    let replaces = (loaded.patches(&ids[0], &ids[1]))
        .filter(|(patch, _)| patch.layer != layer && !loaded.needs(patch.id()))
        .map(|(patch, _)| patch.layer.clone())
        .collect();
    Ok(Made {
        layer,
        folder,
        after: after.layer.clone(),
        replaces,
        values: chosen.len(),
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
        mods: pair.names(),
        patch: pair.patch().map(|(patch, _)| patch.name()),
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
            let mut said = format!("In the profile {slug}: {} {}", issue.title, issue.body);
            if let Some(command) = issue.fixes.first().and_then(|fix| fix.commands.first()) {
                said.push_str(&format!(" Run kjk mod {command} --profile {slug}."));
            }
            Some(untrusted::clean(&said))
        })
        .collect()
}

/// The two names in `mods`.
pub(crate) fn two_mods(mods: Vec<String>) -> Result<[String; 2]> {
    mods.try_into()
        .map_err(|_| Error::bad("A patch needs the names of two mods."))
}
