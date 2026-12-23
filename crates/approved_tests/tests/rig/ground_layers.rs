//! An area's ground file (`game::ground`): its layers and their weights, the
//! most layers a file may have, the far fade's distances and each layer's
//! hex turn, a ground file and a stamps file of 2026-12-20 that must still
//! read, the first with that day's values, the mask over a square of walkmesh, and the distance from each
//! cell to the nearest plant.
//!
//! Moved 2026-12-15 from the unit tests inside the game, awaiting approval.
//! Built only with `--features rig`, as it reads the game's library.

use std::path::Path;

use glam::Vec2;
use kjk_game::flora_rules::MEASURES;
use kjk_game::ground::{Ground, GroundMask, Kind, MARGIN_CELLS, PLANTS_FAR_M, distance_to};

const FILE: &str = r#"
textures = ["DXN_GRS6"]
vars = ["worn = 1 - smooth(0.4, 1.2, track)"]
[[layers]]
name = "track"
kind = "surface"
map = [1, 1, 1]
when = "1.2 * worn"
[[layers]]
name = "leaves"
kind = "cover"
map = [1, 0.5, 0]
when = "0.5"
shade = [0.1, 0.3]
"#;

#[test]
fn reads_a_file_and_weighs_its_layers() {
    let ground = Ground::parse(FILE, Path::new("402dxn.toml")).unwrap();
    assert_eq!(ground.textures, ["dxn_grs6"]);
    assert_eq!(ground.layers.len(), 2);
    assert_eq!(ground.layers[1].kind, Kind::Cover);
    // On the track's middle line (track 0) the track weighs 1.2.
    let w = ground.weights(
        [12.0, 12.0, 12.0, 1.0, 1.0, 0.0, 12.0, 0.0, 0.0, 12.0, 16.0],
        Vec2::ZERO,
    );
    assert!(
        (w[0] - 1.2).abs() < 1e-5 && (w[1] - 0.5).abs() < 1e-5,
        "{w:?}"
    );
}

#[test]
fn reads_the_green_edge_and_weighs_layers_by_it() {
    let text = FILE
        .replace(
            "vars = [",
            "green = \"smooth(0.5, 1.5, track)\"\nvars = [\"lush = 2 * green\", ",
        )
        .replace("when = \"0.5\"", "when = \"lush\"");
    let ground = Ground::parse(&text, Path::new("402dxn.toml")).unwrap();
    let green = ground.green.as_ref().unwrap();
    let mut measures = [12.0, 12.0, 12.0, 1.0, 1.0, 0.0, 12.0, 0.0, 0.0, 12.0];
    assert_eq!(green.at(&measures, Vec2::ZERO), 0.0);
    measures[7] = 1.0;
    assert!((green.at(&measures, Vec2::ZERO) - 0.5).abs() < 1e-5);
    // At 2 m from the track's middle line the ground is fully green, and
    // the cover layer reads it through `lush`.
    let w = ground.weights(
        [12.0, 12.0, 12.0, 1.0, 1.0, 0.0, 12.0, 2.0, 0.5, 12.0, 16.0],
        Vec2::ZERO,
    );
    assert!((w[1] - 2.0).abs() < 1e-5, "{w:?}");
}

#[test]
fn the_green_edge_reads_neither_plants_nor_light_nor_vars() {
    for green in ["plants", "light", "worn"] {
        let text = FILE.replace("vars = [", &format!("green = \"{green}\"\nvars = ["));
        assert!(
            Ground::parse(&text, Path::new("x.toml")).is_err(),
            "{green}"
        );
    }
}

#[test]
fn refuses_too_many_layers() {
    let mut text = String::from("textures = [\"a\"]\n");
    for i in 0..5 {
        text += &format!(
            "[[layers]]\nname = \"l{i}\"\nkind = \"surface\"\nmap = [0, 0, 0]\nwhen = \"1\"\n"
        );
    }
    assert!(Ground::parse(&text, Path::new("x.toml")).is_err());
}

/// A file with every key of 2026-12-20, before the floor material table.
const FILE_2026_12_20: &str = include_str!("data/ground-2026-12-20.toml");

#[test]
fn a_file_of_2026_12_20_keeps_that_days_values() {
    let ground = Ground::parse(FILE_2026_12_20, Path::new("402dxn.toml")).unwrap();
    assert_eq!(ground.far_fade, 1.0);
    assert_eq!(ground.far_fade_m, [6.0, 15.0]);
    assert_eq!(ground.variation_large, 0.0);
    assert_eq!(ground.sand_wind, [0.0; 2]);
    assert_eq!(ground.hex_turn, 0.8);
    // A layer with no turn of its own takes the file's.
    assert_eq!(ground.layers[0].hex_turn, 0.8);
    assert_eq!(ground.layers[0].hex, Some(0.5));
    assert_eq!(ground.layers[1].kind, Kind::Cover);
}

#[test]
fn sand_wind_needs_two_finite_speeds() {
    let parse = |wind: &str| {
        Ground::parse(&format!("sand_wind = {wind}\n{FILE}"), Path::new("x.toml"))
    };
    assert_eq!(parse("[-3.0, 1.0]").unwrap().sand_wind, [-3.0, 1.0]);
    assert!(parse("[0.0]").is_err());
    assert!(parse("[0.0, nan]").is_err());
}

#[test]
fn a_stamps_file_of_2026_12_20_still_reads() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rig/data/stamps-2026-12-20.stamps.toml");
    let stamps = kjk_game::ground_stamps::Stamps::read(&file).unwrap();
    assert_eq!(stamps.rest_m, 0.014);
    assert_eq!(stamps.scatter.len(), 1);
    assert_eq!(stamps.sow.len(), 1);
    assert_eq!(stamps.along.len(), 1);
    assert_eq!(stamps.trails.len(), 1);
}

#[test]
fn reads_the_far_fade_and_a_layer_s_own_hex_turn() {
    let text = FILE
        .replace(
            "vars = [",
            "far_fade = 1\nfar_fade_m = [20, 80]\nvariation_large = 0.1\nvariation_large_m = 120\nvars = [",
        )
        .replace("when = \"1.2 * worn\"", "when = \"1.2 * worn\"\nhex = 0.5\nhex_turn = 0.03");
    let ground = Ground::parse(&text, Path::new("tat_m18aa.toml")).unwrap();
    assert_eq!(ground.far_fade_m, [20.0, 80.0]);
    assert_eq!(ground.variation_large, 0.1);
    assert_eq!(ground.variation_large_m, 120.0);
    assert_eq!(ground.layers[0].hex_turn, 0.03);
    // A file with no `hex_turn` turns its hexagons by a full turn.
    let plain = Ground::parse(FILE, Path::new("x.toml")).unwrap();
    assert_eq!(plain.layers[0].hex_turn, 1.0);
}

#[test]
fn refuses_a_far_fade_that_ends_before_it_starts_and_a_turned_cover() {
    let reversed = FILE.replace("vars = [", "far_fade_m = [15, 6]\nvars = [");
    assert!(Ground::parse(&reversed, Path::new("x.toml")).is_err());
    let turned = FILE.replace("when = \"0.5\"", "when = \"0.5\"\nhex_turn = 0.2");
    assert!(Ground::parse(&turned, Path::new("x.toml")).is_err());
}

#[test]
fn masks_a_square_of_walkmesh() {
    let ground = Ground::parse(FILE, Path::new("402dxn.toml")).unwrap();
    let faces = vec![
        (1u32, [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]]),
        (1u32, [[0.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]]),
    ];
    let mask = GroundMask::build(&ground, &faces, &[], None, &[], &[]).unwrap();
    assert_eq!(mask.cell, 0.5);
    assert_eq!(mask.width, 8 + 2 * MARGIN_CELLS as usize);
    // The cover layer's 0.5 is a quarter of MAX_WEIGHT in every cell.
    let middle = (mask.height / 2 * mask.width + mask.width / 2) * 4;
    assert_eq!(mask.data[middle + 1], 64);
}

#[test]
fn measures_the_distance_to_plants() {
    let d = distance_to(&[Vec2::new(1.25, 1.25)], Vec2::ZERO, 0.5, 20, 10);
    assert_eq!(d[2 * 20 + 2], 0.0);
    assert!((d[2 * 20 + 12] - 5.0).abs() < 0.01);
    assert!((d[9 * 20 + 9] - 7.0f32.hypot(7.0) * 0.5).abs() < 0.4);
    let none = distance_to(&[], Vec2::ZERO, 0.5, 4, 4);
    assert!(none.iter().all(|v| *v == PLANTS_FAR_M));
}

#[test]
fn covers_faces_nobody_walks_on() {
    let ground = Ground::parse(FILE, Path::new("tat_m18aa.toml")).unwrap();
    let walk = vec![
        (1u32, [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]]),
        (1u32, [[0.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]]),
    ];
    // A backdrop dune from 20 to 30 m along X, far past the walkmesh.
    let drawn = vec![
        [[20.0, 0.0, 2.0], [30.0, 0.0, 2.0], [30.0, 4.0, 2.0]],
        [[20.0, 0.0, 2.0], [30.0, 4.0, 2.0], [20.0, 4.0, 2.0]],
    ];
    let mask = GroundMask::build(&ground, &walk, &drawn, None, &[], &[]).unwrap();
    let cell = |x: f32, y: f32| {
        let c = ((Vec2::new(x, y) - mask.min) / mask.cell).floor();
        c.y as usize * mask.width + c.x as usize
    };
    let dune = cell(25.0, 2.0);
    // The dune's cell has the rules' weights, but nobody walks there.
    assert_eq!(mask.data[dune * 4 + 1], 64);
    assert!(!mask.walkable[dune]);
    assert!(mask.walkable[cell(2.0, 2.0)]);
    // Between the walkmesh's margin and the dune, nothing is drawn.
    let gap = cell(12.0, 2.0);
    assert_eq!(&mask.data[gap * 4..gap * 4 + 4], &[0, 0, 0, 0]);
    // Without drawn faces the mask is the walkmesh's alone, as before.
    let before = GroundMask::build(&ground, &walk, &[], None, &[], &[]).unwrap();
    assert_eq!(before.width, 8 + 2 * MARGIN_CELLS as usize);
}

const LINE_MAP: &str = r#"
[line_map]
picture = "lines.png"
corner = [100, 40]
size_m = [162, 165]
reach_m = 0.32
far_m = 2.55
width_m = 0.04
depth = 0.5
fill = 0.4
floor = [0.2, 0.12, 0.06]
band_m = 0.4
band = [1.1, 1.1, 1.15]
middle_m = 0.6
middle = [1.0, 1.0, 1.0]
dust_layer = "leaves"
"#;

#[test]
fn reads_a_line_map_and_says_what_is_wrong_with_one() {
    let dir = std::env::temp_dir().join(format!("kjk-line-map-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbaImage::from_pixel(4, 2, image::Rgba([128, 128, 255, 0]))
        .save(dir.join("lines.png"))
        .unwrap();
    let parse =
        |table: &str| Ground::parse(&format!("{FILE}{table}"), &dir.join("tat_m17aa.toml"));

    let map = parse(LINE_MAP).unwrap().line_map.unwrap();
    let rows = map.rows();
    assert_eq!(rows[0].to_array(), [100.0, 40.0, 1.0 / 162.0, 1.0 / 165.0]);
    assert_eq!(rows[1].to_array(), [0.04, 0.5, 0.4, 0.4]);
    // No `lift` leaves the relief as it is, and the dusty layer is the second.
    assert_eq!(rows[5].to_array(), [1.0, 2.0, 0.0, 0.0]);
    let picture = map.image();
    assert_eq!((picture.width(), picture.height()), (4, 2));

    let why = |from: &str, to: &str| parse(&LINE_MAP.replace(from, to)).unwrap_err();
    assert!(why("lines.png", "gone.png").contains("gone.png"));
    assert!(why("depth = 0.5", "depth = 1.5").contains("`depth` is from 0 to 1"));
    assert!(why("width_m = 0.04", "width_m = 0").contains("`width_m` is over 0"));
    assert!(why("\"leaves\"", "\"snow\"").contains("no layer is named `snow`"));

    // Without the table the shaders' rows stay 0, which turns the map off.
    assert!(parse("").unwrap().line_map.is_none());
    let none = kjk_game::ground::GroundParams::default().lines;
    assert!(none.iter().all(|row| row.to_array() == [0.0; 4]));
    std::fs::remove_dir_all(&dir).unwrap();
}

const DRAWN_MAP: &str = r#"
textures = ["lta_wall00"]
vars = ["path = smooth(0.2, 0.8, ways)"]
[[layers]]
name = "clay"
kind = "surface"
map = [1, 1, 1]
when = "1 - path"
[[layers]]
name = "sand"
kind = "surface"
map = [1, 0.5, 0]
when = "lee"
[drawn_map]
picture = "ways.png"
corner = [10, 20]
size_m = [4, 2]
names = ["ways", "lee"]
"#;

#[test]
fn a_drawn_map_gives_the_rules_its_values_by_name() {
    let dir = std::env::temp_dir().join(format!("kjk-drawn-map-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Two texels of 2 m: a way on the left, the lee of a wall on the right.
    let mut picture = image::RgbaImage::new(2, 1);
    picture.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
    picture.put_pixel(1, 0, image::Rgba([0, 255, 0, 255]));
    picture.save(dir.join("ways.png")).unwrap();
    let parse = |text: &str| Ground::parse(text, &dir.join("tat_m17aa.toml"));

    let ground = parse(DRAWN_MAP).unwrap();
    let at = |x: f32, y: f32| {
        let w = ground.weights([0.0; MEASURES.len() + 1], Vec2::new(x, y));
        [w[0], w[1]]
    };
    assert_eq!(at(11.0, 21.0), [0.0, 0.0]);
    assert_eq!(at(13.0, 21.0), [1.0, 1.0]);
    // Halfway between the texels both values are a half.
    assert!((at(12.0, 21.0)[0] - 0.5).abs() < 1e-5);
    assert!((at(12.0, 21.0)[1] - 0.5).abs() < 1e-5);
    // Outside the picture both are 0.
    assert_eq!(at(9.9, 21.0), [1.0, 0.0]);
    assert_eq!(at(13.0, 22.1), [1.0, 0.0]);

    let why = |from: &str, to: &str| parse(&DRAWN_MAP.replace(from, to)).unwrap_err();
    assert!(why("ways.png", "gone.png").contains("gone.png"));
    assert!(why("size_m = [4, 2]", "size_m = [4, 0]").contains("`size_m` is over 0"));
    assert!(why("\"ways\", \"lee\"", "\"track\", \"lee\"").contains("`track` is taken"));
    assert!(why("\"ways\", \"lee\"", "\"my ways\"").contains("`my ways` is not a name"));
    // Without the table its names are unknown, and a file that uses none
    // reads as before.
    assert!(parse(DRAWN_MAP.split("[drawn_map]").next().unwrap()).is_err());
    assert!(parse(FILE).unwrap().drawn_map.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}
