//! Checks the examples in the documents for people who make mods. Each block of code in them is
//! read, compiled or built by the code that the game uses for the files of a mod.
//!
//! Many blocks show only the lines that matter. Such a block is put into a whole file first: a
//! part of a `mod.toml` into a small manifest, the fields of a record into a record that has them,
//! and lines of a script into a function. The documents are read when the check runs, so a mistake
//! in one is fixed without a new build.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use fmt_odyssey::mdl_write::GameTarget;
use odyssey_mdl::sidecar::Sidecar;
use record::{
    ContentRecords, ModManifest, ModSource, RecordPatch, RecordProblem, mod_record_files_in,
    parse_record_toml,
};
use script_ncs::catalog::Catalog;
use session::interop_probes::Scratch;
use session::mod_scripts::{ScriptMod, checked_script};
use sim::probe::Checks;
use toml_edit::{DocumentMut, Item, Table};

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The folder with the guide, and the documents outside of it that have examples too.
const GUIDE: &str = "docs/modding-sdk";
const OTHERS: [&str; 3] = ["docs/VEHICLES.md", "docs/STAR-SYSTEMS.md", "docs/WASM.md"];

/// The mod that the examples without a name of their own belong to.
const OWN: &str = "my_mod";

/// The languages of blocks that are not checked: commands for a shell, what a program prints, and
/// drawings of folders.
const NOT_CODE: [&str; 4] = ["", "sh", "text", "json"];

/// One block of code of a document.
struct Example {
    /// The document and the line where the block begins.
    place: String,
    page: String,
    language: String,
    text: String,
}

/// Every block of code of `page`.
fn blocks(page: &str, text: &str) -> Vec<Example> {
    let mut found: Vec<Example> = Vec::new();
    let mut inside = false;
    for (nth, line) in text.lines().enumerate() {
        if let Some(language) = line.trim_start().strip_prefix("```") {
            inside = !inside;
            if inside {
                found.push(Example {
                    place: format!("{page}:{}", nth + 1),
                    page: page.to_string(),
                    language: language.trim().to_string(),
                    text: String::new(),
                });
            }
        } else if let Some(block) = found.last_mut().filter(|_| inside) {
            block.text += line;
            block.text += "\n";
        }
    }
    found
}

/// The examples of all documents.
fn examples() -> Result<Vec<Example>, String> {
    let failed = |path: &Path, why: std::io::Error| format!("{}: {why}", path.display());
    let guide = Path::new(REPOSITORY).join(GUIDE);
    let mut pages: Vec<String> = OTHERS.map(str::to_string).to_vec();
    for entry in std::fs::read_dir(&guide).map_err(|why| failed(&guide, why))? {
        let name = entry.map_err(|why| failed(&guide, why))?.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".md") {
            pages.push(format!("{GUIDE}/{name}"));
        }
    }
    pages.sort();
    let mut all = Vec::new();
    for page in pages {
        let path = Path::new(REPOSITORY).join(&page);
        let text = std::fs::read_to_string(&path).map_err(|why| failed(&path, why))?;
        all.extend(blocks(&page, &text));
    }
    Ok(all)
}

/// What a check says at the end: how many examples it read, or everything that is wrong.
fn verdict(read: usize, what: &str, wrong: &[String]) -> Result<String, String> {
    match (read, wrong) {
        (0, _) => Err(format!("the documents have no {what}")),
        (_, []) => Ok(format!("{read} {what}")),
        _ => Err(format!("\n    {}", wrong.join("\n    "))),
    }
}

/// The file of a mod that a block of TOML shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum File {
    Manifest,
    Records,
    Rules,
    Text,
    Powers,
    Styles,
    Area,
    Model,
    Screen,
    Layout,
    Profile,
}

/// The files that one of their keys gives away. A block without such a key is a part of a
/// `mod.toml`.
const BY_KEY: [(&str, File); 17] = [
    ("records", File::Records),
    ("record", File::Records),
    ("fields", File::Records),
    ("outside", File::Records),
    ("mods", File::Rules),
    ("lines", File::Text),
    ("power", File::Powers),
    ("style", File::Styles),
    ("module", File::Area),
    ("shapes", File::Model),
    ("blades", File::Model),
    ("points", File::Model),
    ("screen", File::Screen),
    ("layout", File::Layout),
    ("override", File::Layout),
    ("layers", File::Profile),
    ("mod", File::Manifest),
];

fn document(text: &str) -> Result<DocumentMut, String> {
    text.parse().map_err(|why| format!("{why}"))
}

fn file_of(document: &DocumentMut) -> File {
    let known = BY_KEY.iter().find(|(key, _)| document.contains_key(key));
    known.map_or(File::Manifest, |(_, file)| *file)
}

/// The blocks of TOML, each with the file that it shows.
fn files(all: &[Example]) -> Result<Vec<(&Example, DocumentMut, File)>, String> {
    let toml = all.iter().filter(|example| example.language == "toml");
    toml.map(|example| {
        let document =
            document(&example.text).map_err(|why| format!("{}: {why}", example.place))?;
        let file = file_of(&document);
        Ok((example, document, file))
    })
    .collect()
}

/// What a section of a manifest needs besides, which a document may leave out.
const BESIDES: [(&str, &str); 9] = [
    (
        "mod",
        "[mod]\nid = \"my_mod\"\nname = \"My Mod\"\nversion = \"1.0.0\"\ngame = \"tsl\"\nengine_api = \"0.4\"\n",
    ),
    (
        "wasm",
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"my_mod.wasm\"\n",
    ),
    (
        "view_wasm",
        "[capabilities]\nview_wasm = true\n[view_wasm]\nmodule = \"my_view.wasm\"\n",
    ),
    ("components", "[capabilities]\ncomponents = true\n"),
    ("inputs", "[capabilities]\ninputs = true\n"),
    ("kv", "[capabilities]\nkv = true\n"),
    ("scripts", WITH_A_SCRIPT),
    ("tables", WITH_A_SCRIPT),
    ("encounters", WITH_A_SCRIPT),
];

const WITH_A_SCRIPT: &str = "[capabilities]\nscripts = true\n[scripts]\nentry = \"main.rhai\"\n";

/// Puts the entries of `from` into `into`. What `from` says replaces what is there.
fn merge(into: &mut Table, from: &Table) {
    for (key, item) in from {
        if let Some(from) = item.as_table()
            && let Some(into) = into.get_mut(key).and_then(Item::as_table_mut)
        {
            merge(into, from);
            continue;
        }
        into.insert(key, item.clone());
    }
}

/// The manifest that has the sections of `part`.
fn manifest(part: &DocumentMut) -> Result<ModManifest, String> {
    let is_whole = part.get("mod").is_some_and(|own| own.get("id").is_some());
    if is_whole {
        return ModManifest::from_toml(&part.to_string());
    }
    let mut whole = DocumentMut::new();
    for (section, besides) in BESIDES {
        if section == "mod" || part.contains_key(section) {
            merge(&mut whole, document(besides)?.as_table());
        }
    }
    merge(&mut whole, part);
    ModManifest::from_toml(&whole.to_string())
}

/// The parts of a block that shows the manifests of two mods, each under a comment that says so.
fn manifests_in(text: &str) -> Vec<&str> {
    const EACH: &str = "# In the mod that";
    let starts: Vec<usize> = text.match_indices(EACH).map(|(at, _)| at).collect();
    if starts.is_empty() {
        return vec![text];
    }
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    let parts = starts.iter().zip(ends);
    parts.map(|(from, to)| &text[*from..to]).collect()
}

fn manifests(all: &[Example]) -> Result<String, String> {
    let (mut read, mut wrong) = (0, Vec::new());
    for (example, _, file) in files(all)? {
        if file != File::Manifest {
            continue;
        }
        for part in manifests_in(&example.text) {
            read += 1;
            if let Err(why) = document(part).and_then(|part| manifest(&part)) {
                wrong.push(format!("{}: {why}", example.place));
            }
        }
    }
    verdict(read, "examples of a manifest", &wrong)
}

/// The records that the fields of an example without a record are put into, by the first field.
const FIELDS_OF: [(&str, &str); 11] = [
    ("outside", EXAMPLE_SHIP),
    ("collision", EXAMPLE_SHIP),
    ("inside", EXAMPLE_SHIP),
    ("hardpoints", EXAMPLE_SHIP),
    ("seats", EXAMPLE_SHIP),
    ("parts", "kjk.vehicles:loadout/freighter_gunship"),
    ("audio", "kjk.vehicles:part/ion_engine"),
    ("glow", "kjk.vehicles:part/ion_engine"),
    ("rolled", "kjk.vehicles:part/ion_engine"),
    ("groups", EXAMPLE_FIGHT),
    ("objects", "my_mod:poi/example"),
];

const EXAMPLE_SHIP: &str = "my_mod:vehicle/example";
const EXAMPLE_FIGHT: &str = "my_mod:encounter/example";

/// The records behind the examples that show only some fields. The ship has a ramp, because the
/// example of an area as the inside of a ship has the way in through one.
const BEHIND: &str = r#"
schema = 1

[[records]]
record = "my_mod:vehicle/example"
[records.fields]
name = "Example"
mass_kg = 40000
hull = [{ at = [0.0, 0.0, 0.0], half = [9.0, 4.0, 2.0] }]
tuning = { vacuum = "kjk.vehicles:handling/freighter_space" }
[records.fields.seats.pilot]
kind = "pilot"
at = [6.0, 0.0, 0.0]
channels = ["flight"]
[records.fields.hardpoints.ramp]
kinds = ["ramp"]
at = [3.0, 4.2, -0.9]
turn_deg = [90.0, 0.0, 0.0]
half = [0.5, 0.8, 1.25]
door_at = [3.0, 3.0, 0.25]

[[records]]
record = "my_mod:encounter/example"
[records.fields.groups.first]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"

[[records]]
record = "my_mod:poi/example"
[records.fields]
name = "Example"
parent = "kjk.space:body/halvane_prime"
at_km = [90000.0, 0.0, 0.0]
"#;

/// What the examples name and no document shows: other records and files of the mod, and what its
/// module does.
const NOT_SHOWN: [&str; 11] = [
    "city:faction/smugglers",
    "cloak:stealth",
    "my_mod:careful",
    "my_mod:climb",
    "my_mod:collision/station",
    "my_mod:hatch",
    "my_mod:hunter",
    "my_mod:part/racing_booster",
    "my_mod:vehicle/carrier",
    "my_mod:vehicle/fighter",
    "podracer:twin_engine",
];

/// The text of a record file with the records of `example`, and whether the example shows only
/// some fields of one.
fn record_file(example: &Example, document: &DocumentMut) -> Result<(String, bool), String> {
    let is_whole = document.contains_key("record")
        || (document.get("records")).is_some_and(Item::is_array_of_tables);
    if is_whole {
        let schema = match document.contains_key("schema") {
            true => "",
            false => "schema = 1\n",
        };
        return Ok((format!("{schema}{}", example.text), false));
    }
    let text = example.text.replace("records.fields", "fields");
    let text = match self::document(&text)?.contains_key("fields") {
        true => text,
        false => format!("[fields]\n{text}"),
    };
    let whole = self::document(&text)?;
    let first = (whole.get("fields").and_then(Item::as_table))
        .and_then(|fields| fields.iter().next().map(|(name, _)| name.to_string()))
        .ok_or("it has no fields")?;
    let record = (FIELDS_OF.iter().find(|(field, _)| *field == first))
        .map(|(_, record)| *record)
        .ok_or_else(|| format!("no record is known for the field `{first}` (`FIELDS_OF`)"))?;
    Ok((format!("schema = 1\nrecord = \"{record}\"\n{text}"), true))
}

/// The records of the sample project Settlers. One example changes its bantha.
fn settlers() -> Result<Vec<RecordPatch>, String> {
    let source = Path::new(REPOSITORY).join("samples/projects/settlers/mod");
    let source = ModSource::open(&source)?;
    let mut all = Vec::new();
    for (name, text) in mod_record_files_in(&source)? {
        all.extend(parse_record_toml(&text, &name)?);
    }
    Ok(all)
}

/// The records of kjk with those of `patches`, and everything that is wrong with them.
fn problems(patches: Vec<RecordPatch>) -> Result<Vec<String>, String> {
    let mut records: ContentRecords = vehicle_builtin::records()?;
    records.add(space_builtin::records()?)?;
    records.add(space_kotor::records(vfs::Game::Kotor1)?)?;
    records.add(faction_builtin::records()?)?;
    let records = records.with(&[
        ("settlers".to_string(), settlers()?),
        (OWN.to_string(), patches),
    ])?;
    let plugins = crate::mods::plugins(&[])?;
    let mut found: Vec<RecordProblem> = Vec::new();
    match vehicle_builtin::catalog(&records, &plugins.vehicles) {
        Err(problems) => found.extend(problems),
        Ok(vehicles) => {
            let kept = space_api::GeneratedGalaxies::default();
            let universe = space_builtin::catalog(&records, &vehicles, &plugins.space, &kept);
            found.extend(universe.err().into_iter().flatten());
        }
    }
    found.extend(
        faction_builtin::catalog(&records)
            .err()
            .into_iter()
            .flatten(),
    );
    found.extend(record::animations(&records).err().into_iter().flatten());
    let known = |problem: &String| NOT_SHOWN.iter().any(|name| problem.contains(name));
    let found = found.iter().map(ToString::to_string);
    Ok(found.filter(|problem| !known(problem)).collect())
}

/// The records of each document are checked together, as those of one mod. An example with only
/// some fields of a record is checked alone.
fn records(all: &[Example]) -> Result<String, String> {
    let (mut read, mut wrong) = (0, Vec::new());
    let mut pages: BTreeMap<&str, Vec<RecordPatch>> = BTreeMap::new();
    let mut parts: Vec<Vec<RecordPatch>> = Vec::new();
    for (example, document, file) in files(all)? {
        if file != File::Records {
            continue;
        }
        read += 1;
        let patches = record_file(example, &document).and_then(|(text, is_part)| {
            let patches = parse_record_toml(&text, &example.place)?;
            patches
                .iter()
                .try_for_each(record::validate_patch_offline)?;
            Ok((patches, is_part))
        });
        match patches {
            Err(why) => wrong.push(format!("{}: {why}", example.place)),
            Ok((patches, false)) => pages.entry(&example.page).or_default().extend(patches),
            Ok((patches, true)) => {
                let mut whole = parse_record_toml(BEHIND, "the record behind the example")?;
                whole.extend(patches);
                parts.push(whole);
            }
        }
    }
    for patches in pages.into_values().chain(parts) {
        wrong.extend(problems(patches)?);
    }
    verdict(read, "examples of records", &wrong)
}

/// The other files of a mod in TOML, and the layer of a profile.
fn other_files(all: &[Example]) -> Result<String, String> {
    let tokens = ui::layout_files::Tokens::read()?;
    let (mut read, mut wrong) = (0, Vec::new());
    for (example, _, file) in files(all)? {
        let (text, place) = (example.text.as_str(), example.place.as_str());
        let result = match file {
            File::Manifest | File::Records => continue,
            File::Rules => {
                // The section of a mod's own numbers names the mod.
                let owner = text
                    .split_once("[mods.")
                    .and_then(|(_, rest)| rest.split_once(']'));
                let owner = owner.map_or(OWN, |(owner, _)| owner);
                let mut book = rules::RuleBook::defaults();
                book.apply_mod_toml(text, owner).map(drop)
            }
            File::Text => record::parse_text_toml(text, place, OWN).map(drop),
            File::Powers => record::parse_power_toml(text, place, OWN).map(drop),
            File::Styles => record::parse_style_toml(text, place, OWN).map(drop),
            File::Area => level_data::AreaFile::parse(text).map(drop),
            File::Model => Sidecar::for_mod(text, "example", GameTarget::Kotor2)
                .map(drop)
                .map_err(|why| why.to_string()),
            File::Screen => {
                ui::screen_files::parse((OWN, "example"), place, text, &tokens).map(drop)
            }
            File::Layout => ui::layout_files::parse(place, text, &tokens).map(drop),
            File::Profile => {
                let whole = format!("name = \"example\"\ngame = \"tsl\"\n{text}");
                vfs::profile::Profile::from_toml(&whole).map(drop)
            }
        };
        read += 1;
        if let Err(why) = result {
            wrong.push(format!("{place}: {file:?}: {why}"));
        }
    }
    verdict(read, "examples of other files", &wrong)
}

/// Functions of the language Rhai itself that the examples call.
const OF_RHAI: [&str; 1] = ["min"];

/// `script` without its comments and its texts.
fn bare(script: &str) -> String {
    let lines = script.lines();
    let code: Vec<&str> = lines
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .collect();
    code.join("\n").split('"').step_by(2).collect()
}

/// The names in `code` that stand directly before `mark`.
fn names_before(code: &str, mark: char) -> BTreeSet<&str> {
    let is_name = |letter: char| letter.is_ascii_alphanumeric() || letter == '_';
    let before = code.match_indices(mark).map(|(at, _)| &code[..at]);
    before
        .filter_map(|before| before.rsplit(|letter| !is_name(letter)).next())
        .filter(|name| !name.is_empty())
        .collect()
}

/// The scripts in Rhai compile. Rhai looks for a function only when a script calls it, so the names
/// of functions and of the entries of maps are looked up in the source of the host too.
fn scripts(all: &[Example]) -> Result<String, String> {
    let folder = Path::new(REPOSITORY).join("crates/script_host/src");
    let mut host = String::new();
    for entry in std::fs::read_dir(&folder).map_err(|why| why.to_string())? {
        let path = entry.map_err(|why| why.to_string())?.path();
        host += &std::fs::read_to_string(&path).map_err(|why| why.to_string())?;
    }
    let part = document("[scripts]\nentry = \"main.rhai\"\n")?;
    let section = manifest(&part)?.scripts.ok_or("no section `[scripts]`")?;
    let (mut read, mut wrong) = (0, Vec::new());
    for example in all.iter().filter(|example| example.language == "rhai") {
        read += 1;
        let code = bare(&example.text);
        let source = match code.contains("fn ") {
            true => example.text.clone(),
            false => format!("fn example(ctx) {{\n{}\n}}\n", example.text),
        };
        let script = ScriptMod {
            id: OWN.to_string(),
            load_index: 0,
            section: section.clone(),
            has_kv: true,
            requires_interfaces: Vec::new(),
            digest: *blake3::hash(source.as_bytes()).as_bytes(),
            source: Arc::from(source),
        };
        if let Err(why) = checked_script(&script) {
            wrong.push(format!("{}: {why}", example.place));
        }
        let mut names = names_before(&code, '(');
        names.extend(names_before(&code, ':'));
        for name in names {
            let is_known = OF_RHAI.contains(&name)
                || code.contains(&format!("fn {name}("))
                || host.contains(&format!("\"{name}\""));
            if !is_known {
                wrong.push(format!("{}: kjk has no `{name}`", example.place));
            }
        }
    }
    verdict(read, "scripts in Rhai", &wrong)
}

/// The routines of the games that the examples in NWScript call. The games have them in
/// `nwscript.nss`, which is not a part of kjk.
const GAME: &str = r#"
#define ENGINE_STRUCTURE_0 effect
#define ENGINE_STRUCTURE_1 location
int TRUE = 1;
int FALSE = 0;
int OBJECT_TYPE_STORE = 128;
int DURATION_TYPE_INSTANT = 0;
int DURATION_TYPE_PERMANENT = 2;
int STANDARD_FACTION_HOSTILE_1 = 1;
int VFX_PRO_AFFLICT = 1;
// 0
object GetObjectByTag(string sTag, int nNth = 0);
// 1
int GetIsObjectValid(object oObject);
// 2
object CreateObject(int nObjectType, string sTemplate, location lLocation, int bUseAppearAnimation = FALSE);
// 3
location GetLocation(object oObject);
// 4
void OpenStore(object oStore, object oPC, int nBonusMarkUp = 0, int nBonusMarkDown = 0);
// 5
object GetPCSpeaker();
// 6
object GetSpellTargetObject();
// 7
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0);
// 8
effect EffectForcePushed();
// 9
vector GetPosition(object oTarget);
// 10
vector VectorNormalize(vector vVector);
// 11
location Location(vector vPosition, float fOrientation);
// 12
effect EffectForcePushTargeted(location lCentre, int nIgnoreTestDirectLine = 0);
// 13
effect EffectForceJump(object oTarget, int nAdvanced = 0);
// 14
effect EffectPoison(int nPoisonType);
// 15
effect SetEffectIcon(effect eEffect, int nIcon);
// 16
effect EffectVisualEffect(int nVisualEffectId, int nMissEffect = FALSE);
// 17
object GetFirstPC();
// 18
vector Vector(float x = 0.0, float y = 0.0, float z = 0.0);
// 19
object GetLastKiller();
// 20
void GiveGoldToCreature(object oCreature, int nGP);
// 21
object GetItemPossessedBy(object oCreature, string sItemTag);
// 22
object GetEnteringObject();
// 23
object GetWaypointByTag(string sWaypointTag);
"#;

/// The numbers of the rows of the example Sith Bleed. kjk makes such constants from the tables of
/// the mods in a profile.
const ROWS: &str = "int ROW_POISON_SITH_BLEED = 1;\nint ROW_EFFECTICON_SITH_BLEED = 1;\n";

/// The scripts in NWScript compile with the compiler of kjk.
fn game_scripts(all: &[Example]) -> Result<String, String> {
    let catalog = Catalog::parse(GAME).map_err(|why| why.to_string())?;
    let (mut read, mut wrong) = (0, Vec::new());
    for example in all.iter().filter(|example| example.language == "c") {
        read += 1;
        let text = &example.text;
        let is_whole = text.contains("void main()") || text.contains("int StartingConditional()");
        let source = match is_whole {
            true => text.clone(),
            false => format!(
                "{ROWS}void main()\n{{\nobject oTarget = GetSpellTargetObject();\n{text}\n}}\n"
            ),
        };
        let compiled =
            script_ncs::compile::compile("example", source.as_bytes(), &|_| None, &catalog);
        if let Err(why) = compiled {
            wrong.push(format!("{}: {why}", example.place));
        }
    }
    verdict(read, "scripts of the games", &wrong)
}

/// What the author of a module writes and the documents only name.
const LEFT_OUT: &str = r#"
fn move_places_on(_: usize) -> Result<Option<usize>, i32> { Ok(None) }
fn write_system(_: &mut mod_abi::providers::Sector, _: u8) -> Result<(), i32> { Ok(()) }
"#;

/// The functions of WASM modules build for WebAssembly against `crates/mod_abi`, each example in a
/// module of its own.
fn modules(all: &[Example]) -> Result<String, String> {
    let scratch = Scratch::new("guide")?;
    let source = scratch.folder().join("src");
    std::fs::create_dir_all(&source).map_err(|why| why.to_string())?;
    let abi = Path::new(REPOSITORY).join("crates/mod_abi");
    let mut whole = String::from("#![allow(dead_code, unused)]\n");
    let mut files: Vec<(PathBuf, String)> = vec![(
        scratch.folder().join("Cargo.toml"),
        format!(
            "[package]\nname = \"guide\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n[dependencies]\nmod_abi = {{ path = {:?} }}\n[workspace]\n",
            abi.display().to_string()
        ),
    )];
    let rust = all.iter().filter(|example| example.language == "rust");
    let mut read = 0;
    for example in rust {
        read += 1;
        // The name of the module says where the example is when it does not build.
        let name = example
            .place
            .replace(|letter: char| !letter.is_ascii_alphanumeric(), "_");
        whole += &format!("mod {name};\n");
        files.push((
            source.join(format!("{name}.rs")),
            format!("{}{LEFT_OUT}", example.text),
        ));
    }
    files.push((source.join("lib.rs"), whole));
    for (path, text) in files {
        std::fs::write(&path, text).map_err(|why| format!("{}: {why}", path.display()))?;
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    // The folder of the repository says which version of Rust is used.
    let built = Command::new(cargo)
        .args(["check", "--quiet", "--offline", "--manifest-path"])
        .arg(scratch.folder().join("Cargo.toml"))
        .args(["--target", "wasm32-unknown-unknown"])
        .env_remove("RUSTFLAGS")
        .env("CARGO_TARGET_DIR", scratch.folder().join("target"))
        .current_dir(REPOSITORY)
        .output()
        .map_err(|why| format!("cargo does not start: {why}"))?;
    let wrong = match built.status.success() {
        true => Vec::new(),
        false => vec![String::from_utf8_lossy(&built.stderr).into_owned()],
    };
    verdict(read, "functions of WASM modules", &wrong)
}

/// Every block has a language that one of the checks reads.
fn languages(all: &[Example]) -> Result<String, String> {
    let read = ["toml", "rhai", "c", "rust"];
    let wrong: Vec<String> = (all.iter())
        .filter(|example| !NOT_CODE.contains(&example.language.as_str()))
        .filter(|example| !read.contains(&example.language.as_str()))
        .map(|example| format!("{}: nothing reads `{}`", example.place, example.language))
        .collect();
    verdict(all.len(), "blocks", &wrong)
}

pub fn probes() -> Checks {
    let all = match examples() {
        Ok(all) => all,
        Err(why) => return vec![("the documents", Err(why))],
    };
    vec![
        ("the languages", languages(&all)),
        ("the manifests", manifests(&all)),
        ("the records", records(&all)),
        ("the other files", other_files(&all)),
        ("the scripts of mods", scripts(&all)),
        ("the scripts of the games", game_scripts(&all)),
        ("the modules", modules(&all)),
    ]
}
