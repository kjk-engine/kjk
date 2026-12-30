//! Tests for milestone M5 of the mod manager: what the game makes of a mod's
//! items and models. They cover the blades of a lightsaber, the numbers of
//! item models and the mistakes that `kjk mod check` finds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asset_odyssey::model::ModelIr;
use fmt_odyssey::mdl::Model;
use fmt_odyssey::mdl_write::GameTarget;
use fmt_odyssey::tlk::{TEXT_PRESENT, Tlk, TlkEntry};
use fmt_odyssey::twoda::TwoDa;
use fmt_odyssey::{ResType, rim};
use kjk::cli_mod::{Among, OutputFormat, exec_check_among, exec_check_with_discovery};
use kjk::cli_mod_wasm::never;
use kjk::model_numbers::{self, Owner, Taken};
use kjk_game::character;
use kjk_game::weapons::kotor_blades;
use mod_manager::Paths;
use odyssey_mdl::mod_source::ModelFiles;
use serde_json::Value;
use ui::assets::GuiAssets;
use vfs::{Discovery, Game};

use crate::mod_manager_m1::game_profiles::discovery;
use crate::mod_manager_m1::{Kjk, Temp, disable, kjk, write_files};
use crate::mod_manager_m5_models::{model_of, png, tpc_of};

/// A grip with the blade that every lightsaber has.
const HILT: &str = r#"
[[shapes]]
name = "grip"
kind = "cylinder"
from = [0.0, 0.0, -0.12]
to = [0.0, 0.0, 0.12]
radius = 0.018
texture = "w_lghtsbr_001"

[[blades]]
name = "main"
start = [0.0, 0.0, 0.11]
length = 1.0
texture = "w_lsabrered01"
"#;

/// One more blade of a hilt.
fn blade(name: &str, start: [f32; 3], direction: [f32; 3], length: f32) -> String {
    format!(
        "\n[[blades]]\nname = {name:?}\nstart = {start:?}\ndirection = {direction:?}\nlength = {length:?}\ntexture = \"w_lsabrered01\"\n"
    )
}

/// A blade: where it starts, where it points and how long it is, in metres.
type Blade = ([f32; 3], [f32; 3], f32);

/// A hilt's name in a message, its blades, and the main blade that each side
/// blade is lit with.
type Hilt<'a> = (&'a str, &'a [(Blade, Option<usize>)]);

/// The game lights every blade that a hilt's sidecar names. Each blade starts
/// where the sidecar says, points where it says and has the length that it
/// says. The two side blades of a crossguard are lit with its main blade.
#[test]
fn the_game_finds_every_blade_of_a_hilt() {
    let main: Blade = ([0.0, 0.0, 0.11], [0.0, 0.0, 1.0], 1.0);
    let left: Blade = ([0.0, 0.055, 0.1], [0.0, 1.0, 0.0], 0.18);
    let right: Blade = ([0.0, -0.055, 0.1], [0.0, -1.0, 0.0], 0.18);
    let lower: Blade = ([0.0, 0.0, -0.11], [0.0, 0.0, -1.0], 1.0);
    // A blade that leans 19 degrees back, as on a curved hilt.
    let tilted: Blade = ([0.0, -0.018, 0.13], [0.0, -0.325_57, 0.945_52], 1.0);
    let tilted_down: Blade = ([0.01, 0.0, -0.12], [0.5, 0.0, -0.866_03], 0.9);
    let hilts: [Hilt; 5] = [
        ("a lightsaber", &[(main, None)]),
        ("a curved one", &[(tilted, None)]),
        (
            "a double-bladed one with tilted blades",
            &[(tilted, None), (tilted_down, None)],
        ),
        (
            "a crossguard",
            &[(main, None), (left, Some(0)), (right, Some(0))],
        ),
        ("a double-bladed one", &[(main, None), (lower, None)]),
    ];
    for game in [GameTarget::Kotor1, GameTarget::Kotor2] {
        for (what, want) in hilts {
            let blades = want.iter().enumerate();
            let blades = blades.map(|(n, ((start, dir, length), _))| {
                blade(&format!("blade_{n}"), *start, *dir, *length)
            });
            let grip = HILT.split_once("[[blades]]").expect("a blade").0;
            let sidecar = [grip, &blades.collect::<String>()].concat();
            let packed = model_of("w_lghtsbr_143", ModelFiles::Shapes(&sidecar), game)
                .expect("converts the hilt")
                .expect("a whole model");
            let model = Model::parse(&packed.mdl, &packed.mdx).expect("reads the model");
            // The game lights the hilt in the same way as its own models.
            for mesh in model.nodes().iter().filter_map(|node| node.mesh.as_ref()) {
                assert_eq!((mesh.ambient, mesh.diffuse), ([1.0; 3], [1.0; 3]));
            }
            let (_, blades) =
                kotor_blades(ModelIr::from_model(&model)).expect("a hilt with blades");
            assert_eq!(blades.len(), want.len(), "{what} in {game:?}");
            for (((start, dir, length), follows), found) in want.iter().zip(&blades) {
                let near = |a: [f32; 3], b: [f32; 3], limit: f32| {
                    a.iter().zip(b).all(|(a, b)| (a - b).abs() < limit)
                };
                let found_length = found.length * asset_ja::UNIT;
                assert!(
                    near(found.origin, *start, 0.02)
                        && near(found.dir, *dir, 1e-3)
                        && (found_length - length).abs() < 0.02
                        && found.follows == *follows,
                    "{what} in {game:?}: {:?} along {:?}, {found_length} m, lit with {:?}",
                    found.origin,
                    found.dir,
                    found.follows,
                );
            }
        }
    }
}

const HILTS: &str = "w_lghtsbr";

fn names(number: u16) -> Vec<String> {
    model_numbers::model_and_icon(HILTS, number)
}

/// A `mod.toml` of a mod with items and models for KOTOR II.
fn mod_toml(id: &str) -> String {
    format!(
        "[mod]\nid = {id:?}\nname = {id:?}\nversion = \"1.0.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n[capabilities]\nassets = true\nrecords = true\n"
    )
}

/// The bytes of a table of the game with rows from 0.
pub(crate) fn table<const N: usize>(columns: [&str; N], rows: &[[&str; N]]) -> Vec<u8> {
    let bytes = |cell: &str| cell.as_bytes().to_vec();
    TwoDa {
        columns: columns.map(bytes).to_vec(),
        row_labels: (0..rows.len()).map(|row| bytes(&row.to_string())).collect(),
        cells: (rows.iter()).map(|row| row.map(bytes).to_vec()).collect(),
        column_separator: b'\t',
        row_separator: b'\t',
    }
    .write()
}

/// The game's table of item kinds, with lightsabers in row 1 and blasters in
/// row 3. The made-up installs of these tests have no tables.
fn base_items() -> Vec<u8> {
    table(
        [
            "itemclass",
            "itemtype",
            "bodyvar",
            "equipableslots",
            "rangedweapon",
        ],
        &[
            ["w_lngswrd", "2", "", "0x00030", ""],
            [HILTS, "39", "", "0x00030", ""],
            ["a_jedirobe", "36", "I", "0x00002", ""],
            ["w_blstrpstl", "43", "", "0x00030", "1"],
        ],
    )
}

/// A record file with the lightsaber `template`, which has the model number
/// `number` on line 9.
fn saber_item(template: &str, number: u16) -> String {
    format!(
        "[[records]]\nrecord = \"tsl:override/uti/{template}\"\n[records.fields]\nTemplateResRef = {template:?}\nTag = {template:?}\nBaseItem = 1\nLocalizedName = {{ text = \"Saber\" }}\nCost = 100\nModelVariation = {number}\n"
    )
}

/// Writes the mod `id` with a hilt that has the number `number` into `dir`,
/// and with an item that uses it when `item` is true.
fn saber_mod(dir: &Path, id: &str, number: u16, item: bool) -> PathBuf {
    let root = dir.join(id);
    let model = format!("models/{HILTS}_{number}.kjkmdl.toml");
    let mut files = vec![
        ("mod.toml", mod_toml(id).into_bytes()),
        (model.as_str(), HILT.as_bytes().to_vec()),
        ("override/baseitems.2da", base_items()),
    ];
    if item {
        let record = saber_item("test_saber", number).into_bytes();
        files.push(("records/items.rec.toml", record));
    }
    let files: Vec<(&str, &[u8])> = (files.iter())
        .map(|(rel, bytes)| (*rel, bytes.as_slice()))
        .collect();
    write_files(&root, &files);
    root
}

/// Where another mod is that has a number.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    On,
    Off,
    MyMods,
}

/// Puts the mod `id` with the hilt `number` at `place`.
fn put(kjk: &Kjk, place: Place, id: &str, number: u16) {
    if place == Place::MyMods {
        saber_mod(&kjk.paths().projects, id, number, false);
        return;
    }
    saber_mod(&kjk.temp.0.join("downloads"), id, number, false);
    kjk.add(id);
    if place == Place::Off {
        kjk.run(vec![disable(id)]);
    }
}

/// `kjk mod new` picks a number that neither the game nor another mod uses.
/// The other mod can be on or off in the active profile, or lie in My mods.
/// The number stays the same for the same mod, and the mod's own files do not
/// count.
#[test]
fn a_new_model_gets_a_number_that_nobody_has() {
    let own = Temp::new("numbers-game");
    let hilt = |number| format!("Override/{HILTS}_{number}.mdl");
    let empty = discovery(&own);
    let read = |discovery: &Discovery, kjk: &Kjk| {
        Taken::read(discovery, Some(kjk.paths()), Game::Kotor2, "new-saber")
    };
    let free = |taken: &Taken| {
        let free = taken.free(model_numbers::MODELS, "new-saber", &names);
        free.expect("a free number")
    };
    let clean = kjk("numbers-clean");
    let first = free(&read(&empty, &clean));
    assert!(model_numbers::MODELS.contains(&first));

    // The mod itself is no obstacle.
    saber_mod(&clean.paths().projects, "new-saber", first, false);
    assert_eq!(free(&read(&empty, &clean)), first);

    for place in [Place::On, Place::Off, Place::MyMods] {
        let kjk = kjk(&format!("numbers-{place:?}"));
        put(&kjk, place, "other", first);
        let taken = read(&empty, &kjk);
        assert_eq!(taken.mods(&names(first)[0]), ["other"], "{place:?}");
        assert_ne!(free(&taken), first, "{place:?}");
    }

    // A number is taken when the game has only an icon with it.
    let game = Temp::new("numbers-own");
    let icon = format!("Override/{}.tga", names(first)[1]);
    write_files(&game.0.join("tsl"), &[(icon.as_str(), b"icon")]);
    let taken = read(&discovery(&game), &clean);
    let owners: Vec<&Owner> = taken.owners(&names(first)[1]).collect();
    assert_eq!(owners, [&Owner::Game]);
    assert_ne!(free(&taken), first);

    // Every number has an owner at last.
    let full = Temp::new("numbers-full");
    let files: Vec<String> = model_numbers::MODELS.map(hilt).collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|rel| (rel.as_str(), &b""[..])).collect();
    write_files(&full.0.join("tsl"), &files);
    let taken = read(&discovery(&full), &clean);
    assert_eq!(taken.free(model_numbers::MODELS, "new-saber", &names), None);
}

/// The warnings of `kjk mod check` about the mod at `path`, and whether the
/// check passes with `--strict`.
pub(crate) fn warnings(
    path: &Path,
    discovery: &Discovery,
    paths: Option<&Paths>,
) -> (Vec<String>, bool) {
    let among = Among {
        paths,
        may_build: &never,
        rooms: true,
    };
    let check = |strict| exec_check_among(path, OutputFormat::Json, strict, discovery, &among);
    let (code, text) = check(false);
    let json: Value = serde_json::from_str(&text).unwrap_or_else(|why| panic!("{why}: {text}"));
    assert_eq!(code, ExitCode::SUCCESS, "{text}");
    let warnings = json["warnings"].as_array().expect("a list of warnings");
    let text = |warning: &Value| warning.as_str().expect("a text").to_string();
    let strict = check(true).0 == ExitCode::SUCCESS;
    (warnings.iter().map(text).collect(), strict)
}

/// `kjk mod check` finds a number that is taken. It names the file, the line
/// and the other mod, and it says which number is free.
#[test]
fn a_taken_number_is_found_with_its_line() {
    let game = Temp::new("taken-game");
    let own = format!("Override/{HILTS}_150.mdl");
    write_files(&game.0.join("tsl"), &[(own.as_str(), b"")]);
    let discovery = discovery(&game);
    // The number of our mod, whether it has an item, the other mods with the
    // number, and what the warning says.
    type Case<'a> = (u16, bool, &'a [(Place, &'a str)], Option<&'a str>);
    let cases: [Case; 7] = [
        (143, true, &[], None),
        (143, true, &[(Place::On, "theirs")], Some("the mod theirs")),
        (143, true, &[(Place::Off, "theirs")], Some("the mod theirs")),
        (
            143,
            true,
            &[(Place::On, "one"), (Place::MyMods, "two")],
            Some("the mods one, two"),
        ),
        (143, false, &[(Place::On, "theirs")], Some("the mod theirs")),
        (150, true, &[], Some("the game")),
        // A mod may replace the look of the game's own lightsabers.
        (150, false, &[], None),
    ];
    for (n, (number, item, others, want)) in cases.into_iter().enumerate() {
        let kjk = kjk(&format!("taken-{n}"));
        for (place, id) in others {
            put(&kjk, *place, id, number);
        }
        let ours = saber_mod(&kjk.paths().projects, "ours", number, item);
        let (found, strict) = warnings(&ours, &discovery, Some(kjk.paths()));
        let taken: Vec<&String> = found
            .iter()
            .filter(|text| text.contains("is taken"))
            .collect();
        let Some(want) = want else {
            assert!(taken.is_empty(), "case {n}: {taken:?}");
            continue;
        };
        let [taken] = taken.as_slice() else {
            panic!("case {n}: {found:?}");
        };
        let start = match item {
            true => "ours/records/items.rec.toml: line 9: ".to_string(),
            false => format!("ours/models/{HILTS}_{number}.kjkmdl.toml: "),
        };
        let free = Taken::read(&discovery, Some(kjk.paths()), Game::Kotor2, "ours")
            .free(model_numbers::MODELS, "ours", &names)
            .expect("a free number");
        assert!(taken.starts_with(&start), "case {n}: {taken}");
        assert!(taken.contains(want), "case {n}: {taken}");
        assert!(
            taken.contains(&format!("The number {free} is free")),
            "case {n}: {taken}"
        );
        assert!(!strict, "case {n}: a strict check passes");
        // Without the manager's folders only the game's files are known.
        let (alone, _) = warnings(&ours, &discovery, None);
        let game_has_it = alone.iter().any(|text| text.contains("is taken"));
        assert_eq!(game_has_it, number == 150, "case {n}: {alone:?}");
    }
}

/// A made-up KOTOR II with the tables, the texture of a blade and the script
/// that the mod of `whole_mod` uses.
pub(crate) fn small_game(temp: &Temp) -> Discovery {
    let texture = tpc_of("w_lsabrered01", &png(8, 8, 255), None).expect("a texture");
    let looks = table(
        ["label", "modeltype", "texi"],
        &[
            ["Woman", "B", "PFBI"],
            ["Man", "B", "PMBI"],
            ["Droid", "F", "****"],
        ],
    );
    let portraits = table(
        ["forpc", "appearancenumber"],
        &[["1", "0"], ["1", "1"], ["0", "2"]],
    );
    let spells = table(
        ["label", "iconresref", "impactscript"],
        &[["CURE", "****", "****"]],
    );
    let known = b"NCS V1.0".to_vec();
    let rim = |files: &[(&str, ResType, Vec<u8>)]| {
        let files = files.iter().cloned();
        let files: Vec<_> = files
            .map(|(name, kind, bytes)| (name.into(), kind, bytes))
            .collect();
        rim::write(&files).expect("writes the archive")
    };
    let global = rim(&[
        ("baseitems", ResType::TWO_DA, base_items()),
        ("appearance", ResType::TWO_DA, looks),
        ("portraits", ResType::TWO_DA, portraits),
        ("spells", ResType::TWO_DA, spells),
        ("iw_lngswrd_143", ResType::TPC, texture.clone()),
        ("w_lsabrered01", ResType::TPC, texture),
        ("known", ResType::NCS, known.clone()),
    ]);
    // A mod may name a script that only one module of the game has.
    let module = rim(&[("in_a_module", ResType::NCS, known)]);
    let files = [
        ("rims/global.rim", &global),
        ("modules/002ebo.rim", &module),
    ];
    let files = files.map(|(rel, bytes)| (rel, bytes.as_slice()));
    write_files(&temp.0.join("tsl"), &files);
    discovery(temp)
}

/// The game adds the rulebook's paragraphs for every Force power to the
/// descriptions of its own powers. A mod's power has only the text of the mod.
#[test]
fn the_description_of_a_mods_power_is_its_own() {
    let mods_row = usize::from(rules::rows::spells::K2_ROWS);
    let powers = vec![["POWER", "1", "a_script"]; mods_row + 1];
    let powers = table(["label", "forcehostile", "impactscript"], &powers);
    let temp = Temp::new("m5-power-text");
    write_files(&temp.0.join("tsl"), &[("override/spells.2da", &powers)]);
    let mut assets = GuiAssets::open(&discovery(&temp), Game::Kotor2).expect("opens the game");
    let mut added = |row| character::power(&mut assets, row).description.len();
    assert!(added(mods_row - 1) > 0, "a power of the game");
    assert_eq!(added(mods_row), 0, "a power of a mod");
}

const ITEMS: &str = r#"[[records]]
record = "tsl:override/uti/my_saber"
[records.fields]
BaseItem = 1
ModelVariation = 143

[[records]]
record = "tsl:override/uti/my_robe"
[records.fields]
BaseItem = 2
TextureVar = 12

[[records]]
record = "tsl:override/utp/my_chest"
[records.fields]
ItemList = { add = [{ InventoryRes = "my_saber" }] }
OnOpen = "known"

[[records]]
record = "tsl:2da/spells/MY_POWER"
[records.fields]
iconresref = "my_icon"
"#;

const BLASTER_ITEM: &str = r#"[[records]]
record = "tsl:override/uti/my_blaster"
[records.fields]
BaseItem = 3
ModelVariation = 143
"#;

/// The model of a blaster with a picture of the game.
const BLASTER: &str = r#"[[points]]
name = "bullethook"
at = [0.0, 0.32, 0.08]

[[shapes]]
kind = "box"
center = [0.0, 0.1, 0.08]
size = [0.03, 0.4, 0.05]
texture = "w_lsabrered01"
"#;

const TALK: &str = r#"[[records]]
record = "tsl:override/utc/my_friend"
[records.fields]
# Conversation = "a comment"
Conversation = "my_talk"
ScriptSpawn = "known"

[[records]]
record = "tsl:override/dlg/my_talk"
[records.fields]
EndConversation = ""
EndConverAbort = "in_a_module"
EntryList = { add = [
    { __struct_id = 0, Text = { text = "Hello." }, Script = "known", Quest = "my_quest", QuestEntry = 10 },
] }

[[records]]
record = "tsl:override/jrl/global"
[records.fields.Categories]
add = [
    { Tag = "my_quest", Name = { text = "Quest" }, EntryList = [{ ID = 10, Text = { text = "It starts." }, End = 0 }] },
]
"#;

/// The files of a mod with an item of each kind, a power, a character, a
/// conversation and a quest. `kjk mod check` finds nothing to improve in it.
pub(crate) fn whole_mod() -> BTreeMap<String, Vec<u8>> {
    let hilt = HILT.replace("w_lghtsbr_001", "my_metal");
    let picture = || png(8, 8, 255);
    let files = [
        ("mod.toml", mod_toml("ours").into_bytes()),
        ("models/w_lghtsbr_143.kjkmdl.toml", hilt.into_bytes()),
        ("textures/my_metal.png", picture()),
        ("textures/iw_lghtsbr_143.png", picture()),
        ("textures/ia_jedirobe_012.png", picture()),
        ("textures/pfbi12.png", picture()),
        ("textures/pmbi12.png", picture()),
        ("textures/my_icon.png", picture()),
        ("records/items.rec.toml", ITEMS.into()),
        ("records/talk.rec.toml", TALK.into()),
    ];
    files.map(|(rel, bytes)| (rel.to_string(), bytes)).into()
}

/// The mod of [`whole_mod`] with a blaster besides the lightsaber.
pub(crate) fn mod_with_a_blaster() -> BTreeMap<String, Vec<u8>> {
    let files = [
        ("models/w_blstrpstl_143.kjkmdl.toml", BLASTER.into()),
        ("textures/iw_blstrpstl_143.png", png(8, 8, 255)),
        ("records/blaster.rec.toml", BLASTER_ITEM.into()),
    ];
    let files = files.map(|(rel, bytes)| (rel.to_string(), bytes));
    whole_mod().into_iter().chain(files).collect()
}

/// Writes the files of a mod, such as [`whole_mod`], to `dir`.
pub(crate) fn write_mod(dir: &Path, files: &BTreeMap<String, Vec<u8>>) {
    let files: Vec<(&str, &[u8])> = (files.iter())
        .map(|(rel, bytes)| (rel.as_str(), bytes.as_slice()))
        .collect();
    write_files(dir, &files);
}

/// `kjk mod check` finds each of these mistakes in a mod that is right in all
/// other things. The warning names the file and the line.
#[test]
fn a_mistake_in_the_content_is_found_with_its_line() {
    let game = Temp::new("content-game");
    let discovery = small_game(&game);
    let check = |files: &BTreeMap<String, Vec<u8>>| {
        let temp = Temp::new("content-mod");
        write_mod(&temp.0, files);
        warnings(&temp.0, &discovery, None)
    };
    let (found, strict) = check(&mod_with_a_blaster());
    assert!(found.is_empty() && strict, "{found:?}");

    let hilt = "models/w_lghtsbr_143.kjkmdl.toml";
    let blaster = "models/w_blstrpstl_143.kjkmdl.toml";
    let (items, talk) = ("records/items.rec.toml", "records/talk.rec.toml");
    let blades = HILT.split_once("[[blades]]").expect("a blade").1;
    let blades = format!("[[blades]]{blades}");
    // A file, the words that change in it, what the warning starts with after
    // the mod's ID, and what else it says. Without words the file is removed.
    let cases = [
        (hilt, blades.as_str(), "", hilt.to_string(), "has no blade"),
        (
            blaster,
            "bullethook",
            "barrel",
            blaster.to_string(),
            "[[points]]",
        ),
        (
            hilt,
            "my_metal",
            "my_mtal",
            format!("{hilt}: line 8"),
            "textures/my_mtal.png",
        ),
        (
            "textures/my_metal.png",
            "",
            "",
            format!("{hilt}: line 8"),
            "textures/my_metal.png",
        ),
        (
            items,
            "BaseItem = 1",
            "BaseItem = 77",
            format!("{items}: line 4"),
            "a row of baseitems.2da",
        ),
        (
            items,
            "BaseItem = 1",
            "BaseItem = 0",
            format!("{items}: line 5"),
            "the model w_lngswrd_143",
        ),
        (
            "textures/iw_lghtsbr_143.png",
            "",
            "",
            format!("{items}: line 5"),
            "textures/iw_lghtsbr_143.png",
        ),
        (
            "textures/ia_jedirobe_012.png",
            "",
            "",
            format!("{items}: line 11"),
            "textures/ia_jedirobe_012.png",
        ),
        (
            "textures/pmbi12.png",
            "",
            "",
            format!("{items}: line 11"),
            "Add textures/pmbi12.png",
        ),
        (
            items,
            "\"my_saber\" }",
            "\"my_sabre\" }",
            format!("{items}: line 16"),
            "the item \"my_sabre\"",
        ),
        (
            items,
            "OnOpen = \"known\"",
            "OnOpen = \"unknown\"",
            format!("{items}: line 17"),
            "the script \"unknown\"",
        ),
        (
            "textures/my_icon.png",
            "",
            "",
            format!("{items}: line 22"),
            "textures/my_icon.png",
        ),
        (
            talk,
            "= \"my_talk\"",
            "= \"my_tlak\"",
            format!("{talk}: line 5"),
            "the conversation \"my_tlak\"",
        ),
        (
            talk,
            "ScriptSpawn = \"known\"",
            "ScriptSpawn = \"spawned\"",
            format!("{talk}: line 6"),
            "the script \"spawned\"",
        ),
        (
            talk,
            "EndConversation = \"\"",
            "EndConversation = \"ended\"",
            format!("{talk}: line 11"),
            "the script \"ended\"",
        ),
        (
            talk,
            "Script = \"known\"",
            "Script = \"said\"",
            format!("{talk}: line 14"),
            "the script \"said\"",
        ),
        (
            talk,
            "Quest = \"my_quest\"",
            "Quest = \"quest_two\"",
            format!("{talk}: line 14"),
            "\"quest_two\", which is not in the journal",
        ),
        (
            talk,
            "QuestEntry = 10",
            "QuestEntry = 20",
            format!("{talk}: line 14"),
            "only the entries 10",
        ),
    ];
    for (file, old, new, start, words) in cases {
        let mut files = mod_with_a_blaster();
        if old.is_empty() {
            files.remove(file).expect(file);
        } else {
            let text = files.get_mut(file).expect(file);
            let before = String::from_utf8(text.clone()).expect("a text file");
            assert_eq!(before.matches(old).count(), 1, "{file}: {old}");
            *text = before.replace(old, new).into_bytes();
        }
        let (found, strict) = check(&files);
        let [found] = found.as_slice() else {
            panic!("{file} {old}: {found:?}");
        };
        assert!(
            found.starts_with(&format!("ours/{start}: ")),
            "{file} {old}: {found}"
        );
        assert!(found.contains(words), "{file} {old}: {found}");
        assert!(!strict, "{file} {old}: a strict check passes");
    }
}

/// A talk table with these lines.
pub(crate) fn talk_table(lines: &[&[u8]]) -> Vec<u8> {
    let entries = lines.iter().map(|text| TlkEntry {
        flags: TEXT_PRESENT,
        sound: String::new(),
        volume_variance: 0,
        pitch_variance: 0,
        sound_length: 0,
        text: text.to_vec(),
    });
    let talk = Tlk {
        language: 0,
        entries: entries.collect(),
        lent: BTreeMap::new(),
    };
    talk.write().expect("a talk table")
}

/// `kjk mod check` finds a letter that the game cannot show, with its file and
/// line. The games show dashes, curly quotes and the ellipsis. A Russian letter
/// is right in a Russian game only.
#[test]
fn a_letter_that_the_game_cannot_show_is_found() {
    // A game with this line in its talk table, or with a broken talk table.
    let game = |name: &str, line: Option<&[u8]>| {
        let temp = Temp::new(name);
        let discovery = small_game(&temp);
        if let Some(line) = line {
            write_files(&temp.0.join("tsl"), &[("dialog.tlk", &talk_table(&[line]))]);
        }
        (temp, discovery)
    };
    let english = game("letters-english", Some(b"Yes"));
    let russian = game("letters-russian", Some(b"\xc4\xe0"));
    let silent = game("letters-silent", None);
    let talk = "records/talk.rec.toml";
    let (nowhere, elsewhere) = ("shows a question mark", "has another language");
    // The game, the text of the quest, and what the warning says.
    let cases = [
        (&english, "\"— – ‘a’ “b” … • é Š €\"", None),
        (&english, "\"Go → on.\"", Some(nowhere)),
        (&silent, "\"Go → on.\"", Some(nowhere)),
        (&english, "\"It # ☃.\"", Some(nowhere)),
        (&english, "\"Он.\"", Some(elsewhere)),
        (&russian, "\"Он.\"", None),
        (&russian, "\"Où.\"", Some(elsewhere)),
        (&russian, "\"5 €.\"", Some(elsewhere)),
        (&russian, "\"– “5” …\"", None),
    ];
    for ((_, discovery), text, want) in cases {
        let mut files = whole_mod();
        let (before, after) = TALK.split_once("\"It starts.\"").expect("the quest");
        let file = format!("# A comment may have any letter: →\n{before}{text}{after}");
        files.insert(talk.into(), file.into_bytes());
        let temp = Temp::new("letters-mod");
        write_mod(&temp.0, &files);
        let (found, strict) = warnings(&temp.0, discovery, None);
        assert_eq!(strict, want.is_none(), "{text}: {found:?}");
        match (want, found.as_slice()) {
            (None, []) => {}
            (Some(words), [found]) => {
                let start = format!("ours/{talk}: line 22: the text has the character ");
                assert!(found.starts_with(&start), "{text}: {found}");
                assert!(found.contains(words), "{text}: {found}");
            }
            (want, found) => panic!("{text}: {found:?}, not {want:?}"),
        }
    }
}

/// Some mods do not run alone. `kjk mod check` then says why it did not look
/// at the content, and that is no mistake of the mod.
#[test]
fn a_mod_that_does_not_run_alone_is_not_checked_alone() {
    let game = Temp::new("alone-game");
    let small = small_game(&game);
    let none = Discovery {
        installs: Vec::new(),
        refusals: Vec::new(),
    };
    let cases = [
        ("", &small, None),
        ("", &none, Some("No install")),
        (
            "\n[requires]\nmods = [\"other\"]\n",
            &small,
            Some("needs other mods"),
        ),
    ];
    for (more, discovery, why) in cases {
        let temp = Temp::new("alone-mod");
        let mut files = whole_mod();
        files
            .get_mut("mod.toml")
            .expect("a manifest")
            .extend(more.bytes());
        let items = files.get_mut("records/items.rec.toml").expect("the items");
        *items = ITEMS.replace("BaseItem = 1", "BaseItem = 77").into_bytes();
        write_mod(&temp.0, &files);
        let (_, text) = exec_check_with_discovery(&temp.0, OutputFormat::Json, true, discovery);
        let json: Value = serde_json::from_str(&text).unwrap_or_else(|why| panic!("{why}: {text}"));
        let skipped = json["skipped_checks"].to_string();
        assert_eq!(
            text.contains("baseitems.2da"),
            why.is_none(),
            "{more}: {text}"
        );
        if let Some(why) = why {
            assert!(skipped.contains(why), "{more}: {text}");
        }
    }
}
