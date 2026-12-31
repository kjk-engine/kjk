//! The records of new content, such as vehicles, star systems, factions and animations, for the
//! commands of `kjk mod`: their check and the schema that editors read.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use record::{
    ContentFiles, ContentRecords, ModManifest, ModSource, RECORD_SCHEMA, RecordPatch,
    RecordProblem, collect_rec_files, list_problems, mod_files_in, parse_record_file,
};
use record_types::{Shape, listed};
use serde_json::{Map, Value, json};
use session::mod_plugins::Plugins;
use space_api::{GeneratedGalaxies, SpacePlugins, UniverseCatalog};
use vehicle_api::VehicleCatalog;
use vfs::Game;

/// The file that `kjk mod schemas` writes.
const SCHEMA_FILE: &str = "kjk-records.schema.json";

/// The kinds of records of new content, each with its schema.
fn kinds() -> Vec<(&'static str, Shape)> {
    let vehicles = vehicle_api::records::schemas();
    vehicles
        .into_iter()
        .chain(space_api::records::schemas())
        .chain(faction_api::records::schemas())
        .chain(kjk_anim::records::schemas())
        .collect()
}

/// The records of this program for `game` with the changes in `patches` on top, and
/// the `files` that they name.
pub(crate) fn with(
    game: Game,
    patches: &[(String, Vec<RecordPatch>)],
    files: ContentFiles,
) -> Result<ContentRecords, String> {
    let own = content_catalog::records_of(crate::engine(), game)?;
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

/// The ways to drive and to fly and the rules of space that kjk has, with those that the modules
/// of `mods` add.
pub(crate) fn plugins(
    mods: &[record::SolvedMod],
    rules: &rules::RuleBook,
) -> Result<Plugins, String> {
    Plugins::of(crate::engine()).with_mods(mods, rules)
}

/// The records of kjk and of a mod.
pub(crate) struct OfMod {
    pub records: ContentRecords,
    pub plugins: Plugins,
    /// The ids of the records that the mod adds or changes.
    pub changed: BTreeSet<String>,
}

/// The records of kjk with those of the mod in the folder `dir` on top. Without a folder
/// they are the ones of kjk.
pub(crate) fn of_mod(dir: Option<&Path>) -> Result<OfMod, String> {
    let mut book = rules::RuleBook::defaults();
    let Some(dir) = dir else {
        return Ok(OfMod {
            records: with(Game::Kotor1, &[], ContentFiles::new())?,
            plugins: plugins(&[], &book)?,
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
    let records = with(manifest.game, &[(manifest.id.clone(), patches)], named)?;
    let source = ModSource::Dir(dir.to_path_buf());
    kjk_game::profile::apply_rule_files(&source, dir, Some(&manifest.id), &mut book)?;
    let solved = record::SolvedMod {
        manifest,
        root: dir.to_path_buf(),
        profile_index: None,
    };
    Ok(OfMod {
        records,
        plugins: plugins(&[solved], &book)?,
        changed,
    })
}

/// The name of a record without its owner and its kind.
pub(crate) fn short(id: &str) -> &str {
    id.rsplit_once('/').map_or(id, |(_, name)| name)
}

/// The vehicles in `records`. The error has a line for each wrong field.
pub(crate) fn vehicles(
    records: &ContentRecords,
    plugins: &Plugins,
) -> Result<VehicleCatalog, String> {
    content_catalog::vehicles(records, &plugins.vehicles)
        .map_err(|problems| list_problems(&problems))
}

fn universe(
    records: &ContentRecords,
    vehicles: &VehicleCatalog,
    plugins: &Plugins,
) -> Result<UniverseCatalog, String> {
    let made = |kept: &GeneratedGalaxies| {
        content_catalog::universe(records, vehicles, &plugins.space, kept)
            .map_err(|problems| list_problems(&problems))
    };
    let mut kept = GeneratedGalaxies::default();
    let universe = made(&kept)?;
    // The generators of the program have checks of their own.
    let own = SpacePlugins::of(crate::engine()).generators;
    for (galaxy, generator) in universe.generated_galaxies() {
        if own.versions(generator).is_empty() {
            for nth in 0..TRIED_SECTORS.pow(3) {
                let along = |axis: u32| nth / TRIED_SECTORS.pow(axis) % TRIED_SECTORS;
                let sector = [0, 1, 2].map(|axis| along(axis) as i32 - 1);
                kept.sectors.insert((galaxy.id, sector));
            }
        }
    }
    if kept.sectors.is_empty() {
        return Ok(universe);
    }
    made(&kept)
}

/// So many sectors along each side of a cube around the middle of a galaxy are made for the check
/// of a generator.
const TRIED_SECTORS: u32 = 3;

/// Checks the records of new content in `patches` and the `files` that they name,
/// together with those of kjk and what the modules of `mods` work out, which is in `plugins`. The
/// error has a line for each wrong field. What works but is probably not wanted comes back as
/// warnings. The vehicles of a mod whose module works for vehicles fight for a moment, with the
/// numbers of `rules`.
pub(crate) fn check(
    game: Game,
    patches: &[(String, RecordPatch)],
    files: ContentFiles,
    (mods, plugins): (&[record::SolvedMod], &Plugins),
    rules: &rules::RuleBook,
) -> Result<Vec<String>, String> {
    let content: Vec<(String, Vec<RecordPatch>)> = (patches.iter())
        .filter(|(_, patch)| patch.record.is_content())
        .map(|(mod_id, patch)| (mod_id.clone(), vec![patch.clone()]))
        .collect();
    let has_space = mods.iter().any(|own| !own.manifest.space.is_empty());
    let has_channels =
        (mods.iter().flat_map(|own| &own.manifest.inputs)).any(|input| input.channel.is_some());
    if content.is_empty() && files.is_empty() && !has_space && !has_channels {
        return Ok(Vec::new());
    }
    let kinds = kinds();
    let known: Vec<&str> = kinds.iter().map(|(kind, _)| *kind).collect();
    for (_, patches) in &content {
        for patch in patches {
            let kind = patch.record.content_kind().unwrap_or("");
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
    let vehicles = vehicles(&records, plugins)?;
    let universe = universe(&records, &vehicles, plugins)?;
    let factions =
        faction_builtin::catalog(&records).map_err(|problems| list_problems(&problems))?;
    let animations = record::animations(&records).map_err(|problems| list_problems(&problems))?;
    let mut unknown = vehicles.unknown_factions(|faction, rank| factions.has(faction, rank));
    unknown.extend(vehicles.unknown_animations(|name| animations.get(name).is_some()));
    if !unknown.is_empty() {
        let problems = (unknown.into_iter()).map(|error| RecordProblem::new(&records, error));
        return Err(list_problems(&problems.collect::<Vec<_>>()));
    }
    for cost in &plugins.vehicles.costs {
        let faults = cost.meter.read().faults;
        if faults > 0 {
            return Err(format!(
                "a function of a mod's module failed {faults} times while the star systems were made. The lines before this one name the first faults"
            ));
        }
    }
    let own: Vec<String> = (content.iter().flat_map(|(_, patches)| patches))
        .map(|patch| patch.record.to_string())
        .collect();
    let mut warnings = vehicles.warnings(|id| own.iter().any(|own| own == id));
    for own in mods {
        let loose = session::mod_space::loose_claims(&own.manifest.space, &vehicles, &universe);
        warnings.extend(loose);
    }
    warnings.extend(loose_channels(mods, &vehicles));
    warnings.extend(vehicles_tried(mods, vehicles, &own, rules)?);
    Ok(warnings)
}

/// The functions that a fight between vehicles calls.
const OF_VEHICLES: [&str; 9] = [
    mod_abi::vehicle::EXPORT_HANDLING,
    mod_abi::vehicle::EXPORT_CRAFT_DAMAGE,
    mod_abi::vehicle::EXPORT_PART_TICK,
    mod_abi::pilots::EXPORT_PILOT_PLAN,
    mod_abi::pilots::EXPORT_PILOT_DECIDE,
    mod_abi::pilots::EXPORT_TURRET_CHOOSE,
    mod_abi::pilots::EXPORT_MISSILE_GUIDE,
    mod_abi::providers::EXPORT_SPACE_SENSORS,
    mod_abi::providers::EXPORT_SPACE_DETAIL,
];

/// A warning for each function for vehicles that uses more than half of its fuel in a short fight.
/// Nothing is tried while a module is not built or while a mod is missing that `mods` need.
fn vehicles_tried(
    mods: &[record::SolvedMod],
    vehicles: VehicleCatalog,
    own: &[String],
    rules: &rules::RuleBook,
) -> Result<Vec<String>, String> {
    let of_vehicles = |of: &record::SolvedMod| {
        let mut hooks = of.manifest.wasm.iter().flat_map(|wasm| &wasm.hooks);
        hooks.any(|(hook, _)| OF_VEHICLES.contains(&hook.as_str()))
    };
    let listed: Vec<(&ModManifest, &Path)> = (mods.iter())
        .map(|of| (&of.manifest, of.root.as_path()))
        .collect();
    // A profile has the mods that its mods need. A mod that is checked alone may lack them.
    let is_whole = mods.len() > 1 || mods.iter().all(|of| of.manifest.requires_mods.is_empty());
    let missing = crate::cli_mod_wasm::missing(&listed, &crate::cli_mod_wasm::never);
    if !is_whole || !mods.iter().any(of_vehicles) || !missing.is_empty() {
        return Ok(Vec::new());
    }
    let roots: Vec<PathBuf> = mods.iter().map(|of| of.root.clone()).collect();
    let mounted = Arc::new(session::mod_hooks::opened(&roots, rules)?);
    let is_own = |name: &str| own.iter().any(|own| own == name);
    session::mod_trials::vehicles_tried(&mounted, &Arc::new(vehicles), is_own)
}

/// The keys of `mods` that belong to a channel which no seat has, and the seats with a channel of
/// one of these mods that no key belongs to.
fn loose_channels(mods: &[record::SolvedMod], vehicles: &VehicleCatalog) -> Vec<String> {
    let keys = || {
        (mods.iter()).flat_map(|own| {
            let inputs = own.manifest.inputs.iter();
            inputs.filter_map(|input| Some((&own.manifest.id, &input.id, input.channel.as_ref()?)))
        })
    };
    let has = |channel: &str| {
        let mut seats = vehicles.with_seats().flat_map(|vehicle| &vehicle.seats);
        seats.any(|seat| seat.controls(channel))
    };
    let mut loose: Vec<String> = keys()
        .filter(|(_, _, channel)| !has(channel))
        .map(|(id, input, channel)| {
            format!(
                "{id}: no vehicle and no mount has a seat with the channel `{channel}`, so the key `[inputs.{input}]` never does anything"
            )
        })
        .collect();
    for vehicle in vehicles.with_seats() {
        for seat in &vehicle.seats {
            for channel in seat.channels() {
                let owner = channel.split_once(':').map(|(owner, _)| owner);
                let is_here = mods.iter().any(|own| Some(&*own.manifest.id) == owner);
                if is_here && !keys().any(|(_, _, key)| key == channel) {
                    loose.push(format!(
                        "`{}`: the seat `{}` has the channel `{channel}`, but no key belongs to it",
                        vehicle.name, seat.name
                    ));
                }
            }
        }
    }
    loose
}

/// Writes the schema of the record files into `dir`, and says how an editor
/// finds it.
pub(crate) fn write_schemas(dir: &Path, as_json: bool) -> Result<String, String> {
    let path: PathBuf = dir.join(SCHEMA_FILE);
    let text = serde_json::to_string_pretty(&file_schema()).map_err(|error| error.to_string())?;
    (std::fs::create_dir_all(dir))
        .and_then(|()| std::fs::write(&path, text + "\n"))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let kinds = kinds();
    let kinds: Vec<&str> = kinds.iter().map(|(kind, _)| *kind).collect();
    let note = format!(
        "An editor that reads JSON schemas for TOML, such as VS Code with the extension \
         Even Better TOML, shows the fields when a record file starts with this line:\n\
         #:schema ../{SCHEMA_FILE}\n\
         The path leads from the record file to the schema."
    );
    if as_json {
        let answer = json!({ "status": "ok", "path": path, "records": kinds, "note": note });
        return Ok(answer.to_string());
    }
    Ok(format!(
        "Wrote {} with the fields of the records {}.\n{note}",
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
        "title": "Records of vehicles, star systems, factions and animations for kjk",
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
