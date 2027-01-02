//! The floor material table (`game::surface_ground`): its entries, a ground
//! file's layer that names one and takes its keys, the layer's own keys
//! winning, the files a layer that names a material needs, and the print
//! looks a layer takes.
//!
//! Built only with `--features rig`, as it reads the game's library.

use std::path::{Path, PathBuf};

use kjk_game::ground::Ground;
use kjk_game::surface_ground::{GroundMaterials, PrintLook};

const TABLE: &str = r#"
[[ground]]
name = "dune-sand"
textures = ["LTA_FLR01A"]
picture = "sand/dune.png"
pbr = "sand/dune_pbr.png"
tile_m = 2.4
hex = 0.5
hex_turn = 0.03
soft = 0.9
dust = "sand"
sound = "sand"

[[ground]]
name = "packed-crust"
tile_m = 4
"#;

const AREA: &str = r#"
textures = ["lta_flr01a"]
hex_turn = 0.5
[[layers]]
name = "sand"
kind = "surface"
material = "dune-sand"
map = [0.9, 0.8, 0.5]
when = "1"
"#;

fn table() -> GroundMaterials {
    GroundMaterials::parse(TABLE, Path::new("mod/surface/ground.toml")).unwrap()
}

#[test]
fn reads_the_table() {
    let t = table();
    assert_eq!(t.materials.len(), 2);
    let sand = t.get("dune-sand").unwrap();
    assert_eq!(sand.textures, ["lta_flr01a"]);
    assert_eq!(sand.picture, Some(PathBuf::from("mod/surface/sand/dune.png")));
    assert_eq!(sand.dust, Some(collision::Ground::Sand));
    assert_eq!(t.get("packed-crust").unwrap().soft, None);
}

#[test]
fn a_layer_takes_its_material_s_keys() {
    let g = Ground::parse_with(AREA, Path::new("mod/ground/tat_m18aa.toml"), Some(&table())).unwrap();
    let l = &g.layers[0];
    assert_eq!(l.material.as_deref(), Some("dune-sand"));
    // The material's picture stays next to the table, not the area file.
    assert_eq!(l.picture, Some(PathBuf::from("mod/surface/sand/dune.png")));
    assert_eq!(l.tile_m, 2.4);
    assert_eq!(l.hex, Some(0.5));
    assert_eq!(l.hex_turn, 0.03);
    assert_eq!(l.soft, Some(0.9));
    assert_eq!(l.sound, Some(collision::Ground::Sand));
}

#[test]
fn the_layer_s_own_keys_win() {
    let text = AREA.replace(
        "material = \"dune-sand\"",
        "material = \"dune-sand\"\npicture = \"beach.png\"\ntile_m = 1.2\nhex = 0\nsoft = 0.4\nsound = \"water\"",
    );
    let g = Ground::parse_with(&text, Path::new("mod/ground/x.toml"), Some(&table())).unwrap();
    let l = &g.layers[0];
    assert_eq!(l.picture, Some(PathBuf::from("mod/ground/beach.png")));
    assert_eq!(l.tile_m, 1.2);
    // A hex of 0 in the layer turns the material's hex tiling off.
    assert_eq!(l.hex, None);
    assert_eq!(l.soft, Some(0.4));
    assert_eq!(l.sound, Some(collision::Ground::Water));
    assert_eq!(l.dust, Some(collision::Ground::Sand));
}

#[test]
fn a_material_with_few_keys_leaves_the_file_s_defaults() {
    let text = AREA.replace("dune-sand", "packed-crust");
    let g = Ground::parse_with(&text, Path::new("x.toml"), Some(&table())).unwrap();
    let l = &g.layers[0];
    assert_eq!(l.tile_m, 4.0);
    assert_eq!(l.picture, None);
    assert_eq!(l.hex, None);
    // The file's own hex_turn stands where neither gives one.
    assert_eq!(l.hex_turn, 0.5);
    assert_eq!((l.soft, l.dust, l.sound), (None, None, None));
}

#[test]
fn a_layer_without_a_material_reads_as_before() {
    let text = AREA.replace("material = \"dune-sand\"\n", "");
    let g = Ground::parse_with(&text, Path::new("x.toml"), Some(&table())).unwrap();
    let l = &g.layers[0];
    assert_eq!(l.tile_m, 2.0);
    assert_eq!((l.material.as_deref(), l.picture.as_ref(), l.soft), (None, None, None));
    // No table is needed either.
    assert!(Ground::parse(&text, Path::new("x.toml")).is_ok());
}

#[test]
fn refuses_a_missing_table_or_material_and_a_bad_entry() {
    assert!(Ground::parse(AREA, Path::new("x.toml")).is_err());
    let unknown = AREA.replace("dune-sand", "beach-sand");
    assert!(Ground::parse_with(&unknown, Path::new("x.toml"), Some(&table())).is_err());
    let bad_sound = TABLE.replace("sound = \"sand\"", "sound = \"crunchy\"");
    assert!(GroundMaterials::parse(&bad_sound, Path::new("x.toml")).is_err());
    let twice = format!("{TABLE}\n[[ground]]\nname = \"dune-sand\"\n");
    assert!(GroundMaterials::parse(&twice, Path::new("x.toml")).is_err());
    let unknown_key = TABLE.replace("soft = 0.9", "soft = 0.9\nwet = 0.5");
    assert!(GroundMaterials::parse(&unknown_key, Path::new("x.toml")).is_err());
}

const LOOKS: &str = r#"
[print.loose]
press = 2.0
rim_m = 0.02
tread = 0
fill = 0

[[ground]]
name = "dune-sand"
print = "loose"

[[ground]]
name = "track-mud"
"#;

#[test]
fn a_print_look_keeps_mud_s_numbers_where_it_gives_none() {
    let t = GroundMaterials::parse(LOOKS, Path::new("x.toml")).unwrap();
    let loose = t.print("loose").unwrap();
    assert_eq!((loose.press, loose.rim_m, loose.tread, loose.fill), (2.0, 0.02, 0.0, 0.0));
    let mud = PrintLook::MUD;
    assert_eq!((loose.walk, loose.run, loose.rise_s, loose.bed), (mud.walk, mud.run, mud.rise_s, mud.bed));
    assert_eq!(t.print("mud"), Some(PrintLook::MUD));
    // The numbers every print had before the table.
    assert_eq!((mud.press, mud.deepest, mud.rim_m, mud.tread), (1.41, 1.2, 0.014, 0.75));
    assert_eq!((mud.walk, mud.run, mud.fill, mud.rise_s, mud.pool_m), (0.6, 0.8, 0.85, 4.0, 0.02));
    assert_eq!((mud.flatten, mud.roughness, mud.bed), (0.85, 0.56, [0.68, 0.61, 0.53]));
}

#[test]
fn layers_take_their_print_look() {
    let t = GroundMaterials::parse(LOOKS, Path::new("x.toml")).unwrap();
    let text = r#"
textures = ["a"]
[[layers]]
name = "sand"
kind = "surface"
material = "dune-sand"
map = [0, 0, 0]
when = "1"
[[layers]]
name = "mud"
kind = "surface"
material = "track-mud"
map = [0, 0, 0]
when = "1"
[[layers]]
name = "packed"
kind = "surface"
material = "dune-sand"
print = "mud"
map = [0, 0, 0]
when = "1"
"#;
    let g = Ground::parse_with(text, Path::new("x.toml"), Some(&t)).unwrap();
    assert_eq!(g.prints.len(), 2);
    assert_eq!(g.prints[0].0, "mud");
    assert_eq!(g.prints[1].0, "loose");
    assert_eq!(g.layers.iter().map(|l| l.print).collect::<Vec<_>>(), [1, 0, 0]);
    // A file with no material uses mud alone.
    let plain = Ground::parse(&text.replace("material = \"dune-sand\"\n", "").replace("material = \"track-mud\"\n", ""), Path::new("x.toml")).unwrap();
    assert_eq!(plain.prints, vec![("mud".to_string(), PrintLook::MUD)]);
}

#[test]
fn refuses_an_unknown_print_look_and_a_second_mud() {
    let unknown = LOOKS.replace("print = \"loose\"", "print = \"soaked\"");
    assert!(GroundMaterials::parse(&unknown, Path::new("x.toml")).is_err());
    let mud = format!("[print.mud]\npress = 1\n{LOOKS}");
    assert!(GroundMaterials::parse(&mud, Path::new("x.toml")).is_err());
    let bad = LOOKS.replace("fill = 0", "fill = 3");
    assert!(GroundMaterials::parse(&bad, Path::new("x.toml")).is_err());
    let alone = "textures = [\"a\"]\n[[layers]]\nname = \"s\"\nkind = \"surface\"\nprint = \"loose\"\nmap = [0, 0, 0]\nwhen = \"1\"\n";
    assert!(Ground::parse(alone, Path::new("x.toml")).is_err());
}

#[test]
fn a_surface_s_picture_uses_the_whole_relief_range_unless_it_says() {
    let whole = Ground::parse_with(&AREA.replace("hex_turn = 0.5", "relief_m = 0.05"), Path::new("x.toml"), Some(&table())).unwrap();
    assert_eq!(whole.layers[0].height_m, 0.05);
    let part = TABLE.replace("soft = 0.9", "soft = 0.9\nheight_m = 0.02");
    let part = GroundMaterials::parse(&part, Path::new("x.toml")).unwrap();
    let g = Ground::parse_with(&AREA.replace("hex_turn = 0.5", "relief_m = 0.05"), Path::new("x.toml"), Some(&part)).unwrap();
    assert_eq!(g.layers[0].height_m, 0.02);
    // A layer's own height_m wins, and never passes the range.
    let own = AREA.replace("hex_turn = 0.5", "relief_m = 0.05").replace("when = \"1\"", "when = \"1\"\nheight_m = 0.3");
    let g = Ground::parse_with(&own, Path::new("x.toml"), Some(&part)).unwrap();
    assert_eq!(g.layers[0].height_m, 0.05);
}

#[test]
fn a_layer_is_loose_sand_when_its_material_says_so() {
    let table = "[[ground]]\nname = \"drift\"\nloose = true\n\n[[ground]]\nname = \"clay\"\n";
    let table = GroundMaterials::parse(table, Path::new("x.toml")).unwrap();
    let layer = |material: &str, more: &str| {
        format!(
            "[[layers]]\nname = \"{material}\"\nkind = \"surface\"\nmaterial = \"{material}\"\nmap = [0, 0, 0]\nwhen = \"1\"\n{more}"
        )
    };
    let loose = |head: &str, layers: &str| {
        let text = format!("textures = [\"a\"]\n{head}\n{layers}");
        Ground::parse_with(&text, Path::new("x.toml"), Some(&table)).map(|g| g.loose_layers())
    };
    let wind = "sand_wind = [-3.76, 1.37]";
    let both = layer("clay", "") + layer("drift", "").as_str();
    // Only the marked layer is loose sand, with a wind or without one.
    assert_eq!(loose("", &both).unwrap(), [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(loose(wind, &both).unwrap(), [0.0, 1.0, 0.0, 0.0]);
    // The layer's own key wins over its material's.
    let own = layer("clay", "loose = true\n") + layer("drift", "loose = false\n").as_str();
    assert_eq!(loose("", &own).unwrap(), [1.0, 0.0, 0.0, 0.0]);
    // No layer is marked: a wind makes all of it loose sand, as before.
    assert_eq!(loose(wind, &layer("clay", "")).unwrap(), [1.0; 4]);
    assert_eq!(loose("", &layer("clay", "")).unwrap(), [0.0; 4]);
    let cover = layer("clay", "") + "[[layers]]\nname = \"leaves\"\nkind = \"cover\"\nloose = true\nmap = [0, 0, 0]\nwhen = \"1\"\n";
    assert!(loose("", &cover).unwrap_err().contains("only a surface is `loose`"));
}
