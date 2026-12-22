//! Tests for milestone M5 of the mod manager: what the game makes of a mod's
//! items and models. They cover the blades of a lightsaber, the numbers of
//! item models and the mistakes that `kjk mod check` finds.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asset_odyssey::model::ModelIr;
use fmt_odyssey::mdl::Model;
use fmt_odyssey::mdl_write::GameTarget;
use fmt_odyssey::twoda::TwoDa;
use kjk::cli_mod::{OutputFormat, exec_check_among};
use kjk::model_numbers::{self, Owner, Taken};
use kjk_game::weapons::kotor_blades;
use mod_manager::Paths;
use odyssey_mdl::mod_source::{self, ModelFiles};
use serde_json::Value;
use vfs::{Discovery, Game};

use crate::mod_manager_m1::game_profiles::discovery;
use crate::mod_manager_m1::{Kjk, Temp, disable, kjk, write_files};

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
    let hilts: [Hilt; 3] = [
        ("a lightsaber", &[(main, None)]),
        (
            "a crossguard",
            &[(main, None), (left, Some(0)), (right, Some(0))],
        ),
        ("a double-bladed one", &[(main, None), (lower, None)]),
    ];
    for game in [GameTarget::Kotor1, GameTarget::Kotor2] {
        for (what, want) in hilts {
            let extra = want.iter().skip(1).enumerate();
            let extra = extra.map(|(n, ((start, dir, length), _))| {
                blade(&format!("blade_{n}"), *start, *dir, *length)
            });
            let sidecar = HILT.to_string() + &extra.collect::<String>();
            let packed = mod_source::model("w_lghtsbr_143", ModelFiles::Shapes(&sidecar), game)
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

/// The game's table of item kinds, with lightsabers in row 1. The made-up
/// installs of these tests have no tables.
fn base_items() -> Vec<u8> {
    let columns = ["itemclass", "itemtype", "bodyvar", "modeltype"];
    let rows = [
        ["w_lngswrd", "2", "", "0"],
        [HILTS, "7", "", "0"],
        ["ia_jedirobe", "36", "I", "1"],
    ];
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
    let check = |strict| exec_check_among(path, OutputFormat::Json, strict, discovery, paths);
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
