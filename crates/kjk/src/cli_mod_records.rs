//! The records of new content, such as vehicles and star systems, for the
//! commands of `kjk mod`: their check and the schema that editors read.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use record::{
    ContentFiles, ContentRecords, ModManifest, ModSource, RECORD_SCHEMA, RecordPatch,
    collect_rec_files, list_problems, mod_files_in, parse_record_file,
};
use record_types::{Shape, listed};
use serde_json::{Map, Value, json};
use space_api::{GeneratedGalaxies, SpacePlugins, UniverseCatalog};
use vehicle_api::{VehicleCatalog, VehicleModels};
use vfs::Game;

/// The file that `kjk mod schemas` writes.
const SCHEMA_FILE: &str = "kjk-records.schema.json";

/// The kinds of records of new content, each with its schema.
fn kinds() -> Vec<(&'static str, Shape)> {
    let vehicles = vehicle_api::records::schemas();
    vehicles
        .into_iter()
        .chain(space_api::records::schemas())
        .collect()
}

/// The records of this program for `game` with the changes in `patches` on top, and
/// the `files` that they name.
pub(crate) fn with(
    game: Game,
    patches: &[(String, Vec<RecordPatch>)],
    files: ContentFiles,
) -> Result<ContentRecords, String> {
    let own = crate::engine().registry::<ContentRecords>();
    let mut own = own.cloned().unwrap_or_default();
    own.add(space_kotor::records(game)?)?;
    Ok(own.with(patches)?.with_files(files))
}

/// The files of `mods` that their records can name. Each mod is its manifest and its
/// folder or packed archive.
pub(crate) fn files(mods: &[(&ModManifest, &Path)]) -> Result<ContentFiles, String> {
    let mut files = ContentFiles::new();
    for (manifest, root) in mods {
        files.extend(mod_files_in(&ModSource::open(root)?, &manifest.id)?);
    }
    Ok(files)
}

/// The records of kjk and of a mod.
pub(crate) struct OfMod {
    pub records: ContentRecords,
    /// The ids of the records that the mod adds or changes.
    pub changed: BTreeSet<String>,
}

/// The records of kjk with those of the mod in the folder `dir` on top. Without a folder
/// they are the ones of kjk.
pub(crate) fn of_mod(dir: Option<&Path>) -> Result<OfMod, String> {
    let Some(dir) = dir else {
        return Ok(OfMod {
            records: with(Game::Kotor1, &[], ContentFiles::new())?,
            changed: BTreeSet::new(),
        });
    };
    let manifest = ModManifest::from_file(&dir.join("mod.toml"))?;
    let folder = dir.join("records");
    let mut patches = Vec::new();
    if folder.is_dir() {
        let files = collect_rec_files(&folder, &folder).map_err(|error| error.to_string())?;
        for (name, path) in &files {
            let shown = format!("{}/records/{name}", manifest.id);
            patches.extend(parse_record_file(path, &shown)?);
        }
    }
    patches.retain(|patch| patch.record.is_content());
    let changed = patches.iter().map(|patch| patch.record.to_string());
    let changed = changed.collect();
    let named = files(&[(&manifest, dir)])?;
    let records = with(manifest.game, &[(manifest.id, patches)], named)?;
    Ok(OfMod { records, changed })
}

/// The name of a record without its owner and its kind.
pub(crate) fn short(id: &str) -> &str {
    id.rsplit_once('/').map_or(id, |(_, name)| name)
}

/// The vehicles in `records`. The error has a line for each wrong field.
pub(crate) fn vehicles(records: &ContentRecords) -> Result<VehicleCatalog, String> {
    let models = crate::engine().registry::<VehicleModels>();
    vehicle_builtin::catalog(records, &models.cloned().unwrap_or_default())
        .map_err(|problems| list_problems(&problems))
}

fn universe(
    records: &ContentRecords,
    vehicles: &VehicleCatalog,
) -> Result<UniverseCatalog, String> {
    space_builtin::catalog(
        records,
        vehicles,
        &SpacePlugins::of(crate::engine()),
        &GeneratedGalaxies::default(),
    )
    .map_err(|problems| list_problems(&problems))
}

/// Checks the records of new content in `patches` and the `files` that they name,
/// together with those of kjk. The error has a line for each wrong field. What works
/// but is probably not wanted comes back as warnings.
pub(crate) fn check(
    game: Game,
    patches: &[(String, RecordPatch)],
    files: ContentFiles,
) -> Result<Vec<String>, String> {
    let content: Vec<(String, Vec<RecordPatch>)> = (patches.iter())
        .filter(|(_, patch)| patch.record.is_content())
        .map(|(mod_id, patch)| (mod_id.clone(), vec![patch.clone()]))
        .collect();
    if content.is_empty() && files.is_empty() {
        return Ok(Vec::new());
    }
    let kinds = kinds();
    let known: Vec<&str> = kinds.iter().map(|(kind, _)| *kind).collect();
    for (_, patches) in &content {
        for patch in patches {
            let kind = patch.record.content_kind().unwrap_or_default();
            if !known.contains(&kind) {
                return Err(format!(
                    "{} ({}): there is no kind of record `{kind}`. The kinds are {}",
                    patch.source_file,
                    patch.record,
                    listed(&known)
                ));
            }
        }
    }
    let records = with(game, &content, files)?;
    let vehicles = vehicles(&records)?;
    universe(&records, &vehicles)?;
    let own: Vec<String> = (content.iter().flat_map(|(_, patches)| patches))
        .map(|patch| patch.record.to_string())
        .collect();
    Ok(vehicles.power_warnings(|id| own.iter().any(|own| own == id)))
}

/// Writes the schema of the record files into `dir`, and says how an editor
/// finds it.
pub(crate) fn write_schemas(dir: &Path) -> Result<String, String> {
    let path: PathBuf = dir.join(SCHEMA_FILE);
    let text = serde_json::to_string_pretty(&file_schema()).map_err(|error| error.to_string())?;
    (std::fs::create_dir_all(dir))
        .and_then(|()| std::fs::write(&path, text + "\n"))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let kinds = kinds();
    let kinds: Vec<&str> = kinds.iter().map(|(kind, _)| *kind).collect();
    Ok(format!(
        "Wrote {} with the fields of the records {}.\n\
         An editor that reads JSON schemas for TOML, such as VS Code with the extension \
         Even Better TOML, shows the fields when a record file starts with this line:\n\
         #:schema ../{SCHEMA_FILE}\n\
         The path leads from the record file to the schema.",
        path.display(),
        listed(&kinds)
    ))
}

/// The schema of a file with records of new content.
fn file_schema() -> Value {
    let kinds = kinds();
    let choices: Vec<Value> = (kinds.iter())
        .map(|(kind, shape)| {
            json!({
                "if": { "properties": { "record": { "pattern": format!("^[^:]+:{kind}/") } } },
                "then": { "properties": { "fields": change(shape) } },
            })
        })
        .collect();
    let record = json!({
        "type": "object",
        "properties": {
            "record": {
                "type": "string",
                "description": "The id of the record, such as `my_mod:vehicle/my_speeder`.",
                "pattern": "^[^:]+:[a-z0-9_-]+/[a-z0-9_-]+$",
            },
            "deleted": {
                "type": "boolean",
                "description": "Takes the record of another mod or of kjk out of the game.",
            },
            "fields": { "type": "object" },
        },
        "required": ["record"],
        "allOf": choices,
    });
    let mut one = record.clone();
    let version = json!({
        "const": RECORD_SCHEMA,
        "description": "The version of the record format.",
    });
    if let Some(properties) = one["properties"].as_object_mut() {
        properties.insert("schema".into(), version.clone());
    }
    json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "title": "Records of vehicles and star systems for kjk",
        "anyOf": [
            one,
            {
                "type": "object",
                "properties": {
                    "schema": version,
                    "records": { "type": "array", "items": record },
                },
                "required": ["records"],
            },
        ],
    })
}

/// The schema of `shape` in a file that can also change a record of another
/// mod. No field has to be there, a list can get and lose items, and every field
/// can be cleared.
fn change(shape: &Shape) -> Value {
    let value = match shape {
        Shape::Fields { summary, fields } => {
            let properties: Map<String, Value> = (fields.iter())
                .map(|field| {
                    let mut schema = change(&field.shape);
                    if let Value::Object(schema) = &mut schema {
                        schema.insert("description".into(), field.summary.into());
                    }
                    (field.name.to_string(), schema)
                })
                .collect();
            return json!({
                "type": "object",
                "description": summary,
                "properties": properties,
                "additionalProperties": false,
            });
        }
        Shape::Named(item) => {
            return json!({ "type": "object", "additionalProperties": change(item) });
        }
        Shape::List(_) => {
            let list = shape.json_schema();
            json!({ "anyOf": [
                list,
                {
                    "type": "object",
                    "properties": { "add": list, "remove": list },
                    "additionalProperties": false,
                },
            ] })
        }
        other => other.json_schema(),
    };
    json!({ "anyOf": [
        value,
        {
            "type": "object",
            "properties": { "clear": { "const": true } },
            "required": ["clear"],
            "additionalProperties": false,
        },
    ] })
}
