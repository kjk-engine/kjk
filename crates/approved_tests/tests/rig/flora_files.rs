//! An area's flora file (`game::flora`): its layers' densities at each Grass
//! Density setting, the plant each layer picks for a tuft, the shading and
//! the sway each kind of plant takes from its kind, the file or the default,
//! and the mistakes a file can hold.
//!
//! Moved 2026-12-15 from the unit tests inside the game, awaiting approval.
//! Built only with `--features rig`, as it reads the game's library.

use std::path::{Path, PathBuf};

use kjk_game::flora::{Flora, NONE, Place, Shading, Sway};
use kjk_game::flora_rules::MEASURES;

const FILE: &str = r#"
sheet = "grass/test/flora.png"
vars = ["pathy = 1 - smooth(0.4, 2.2, path)"]

[[kinds]]
name = "grass"
cell = 0
carpet = true

[[kinds]]
name = "trampled"
cell = 6

[[kinds]]
name = "fern"
cell = 2
scale = 1.6

[[layers]]
name = "base"
height = "feet"
density = { normal = 1.5 }
pick = "first"
grow = [
  { kind = "trampled", when = "pathy" },
  { kind = "grass", when = "1" },
]

[[layers]]
name = "mid"
height = "head"
density = { normal = 0.5, dense = 0.75 }
pick = "strongest"
cover = "strongest * (1 - pathy)"
grow = [{ kind = "fern", when = "1 - smooth(0.2, 0.5, light)" }]
clear_m = 2
"#;

fn flora(density: f32) -> Flora {
    Flora::parse(
        Path::new("/r"),
        PathBuf::from("/r/flora/x.toml"),
        FILE,
        density,
    )
    .unwrap()
}

fn place(path: f32, light: f32, i: usize) -> Place {
    let mut measures = [12.0; MEASURES.len()];
    measures[2] = path;
    measures[3] = 1.0;
    measures[4] = light;
    Place {
        measures,
        at: [(i % 100) as f32 * 0.37, (i / 100) as f32 * 0.41, 0.0],
        covered: 0.0,
        green: 0.0,
        barred: false,
    }
}

#[test]
fn a_file_reads_with_its_densities() {
    let f = flora(1.0);
    assert_eq!(f.sheet, PathBuf::from("/r/grass/test/flora.png"));
    assert_eq!(f.layers[0].count, 1.5);
    assert_eq!(f.layers[1].count, 0.5);
    assert_eq!(flora(2.0).layers[0].count, 3.0);
    assert_eq!(flora(2.0).layers[1].count, 0.75);
    assert_eq!(flora(4.0).layers[1].count, 2.0);
}

#[test]
fn puddle_depth_is_optional_and_specific_to_a_layer() {
    let text = FILE.replace(
        "clear_m = 2",
        "clear_m = 2\nmax_puddle_m = 0.0015\npuddle_clearance_m = 0.35",
    );
    let plants = Flora::parse(
        Path::new("/r"),
        PathBuf::from("/r/flora/x.toml"),
        &text,
        1.0,
    )
    .unwrap();
    assert_eq!(plants.layers[0].max_puddle_m, None);
    assert_eq!(plants.layers[1].max_puddle_m, Some(0.0015));
    assert_eq!(plants.layers[0].puddle_clearance_m, 0.0);
    assert_eq!(plants.layers[1].puddle_clearance_m, 0.35);
}

#[test]
fn a_dry_root_can_reach_water_between_its_centre_and_rim() {
    use kjk_game::floor_bake::{Water, WaterPlace};
    let water = Water {
        place: WaterPlace {
            min: [-1.0, -1.0],
            cell_m: 1.0,
            width: 3,
            height: 3,
            step_m: 0.01,
        },
        depth: vec![0, 0, 0, 0, 2, 0, 0, 0, 0],
    };
    let p = glam::Vec2::new(-0.5, -0.5);
    assert!(!water.flooded(p, 0.0, 0.0));
    assert!(!water.flooded(p, 0.7, 0.0));
    assert!(water.flooded(p, 0.72, 0.0));
    assert!(water.flooded(p, 3.0, 0.01));
    assert!(!water.flooded(p, 3.0, 0.02));
}

#[test]
fn first_pick_takes_paths_then_grass() {
    let f = flora(1.0);
    let base = &f.layers[0];
    assert!((0..1000).all(|i| base.choose(&place(12.0, 0.5, i)) == 0));
    assert!((0..1000).all(|i| base.choose(&place(0.0, 0.5, i)) == 1));
}

#[test]
fn strongest_pick_grows_in_shade_and_not_on_paths() {
    let f = flora(1.0);
    let mid = &f.layers[1];
    assert!((0..1000).all(|i| mid.choose(&place(12.0, 0.9, i)) == NONE));
    assert!((0..1000).all(|i| mid.choose(&place(12.0, 0.0, i)) == 2));
    assert!((0..1000).all(|i| mid.choose(&place(0.0, 0.0, i)) == NONE));
    let mut barred = place(12.0, 0.0, 0);
    barred.barred = true;
    assert_eq!(mid.choose(&barred), NONE);
}

#[test]
fn shading_comes_from_the_kind_then_the_file_then_the_default() {
    let text = FILE
        .replace(
            "vars = [\"pathy",
            "shading = { occlusion = 0.7, tips = 0.3 }\nvars = [\"pathy",
        )
        .replace(
            "scale = 1.6\n",
            "scale = 1.6\nshading = { tips = 0.05, round = 0.9 }\n",
        );
    let f = Flora::parse(
        Path::new("/r"),
        PathBuf::from("/r/flora/test.toml"),
        &text,
        1.0,
    )
    .unwrap();
    let grass = f.kinds[0].shading;
    assert_eq!(grass.occlusion, 0.7);
    assert_eq!(grass.tips, 0.3);
    assert_eq!(grass.round, Shading::default().round);
    let fern = f.kinds[2].shading;
    assert_eq!(fern.occlusion, 0.7);
    assert_eq!(fern.tips, 0.05);
    assert_eq!(fern.round, 0.9);
    assert_eq!(flora(1.0).kinds[0].shading, Shading::default());
}

#[test]
fn sway_comes_from_the_kind_then_the_file_then_the_default() {
    let text = FILE
        .replace(
            "vars = [\"pathy",
            "sway = { bend = 0.2, flutter = 0.03 }\nvars = [\"pathy",
        )
        .replace(
            "scale = 1.6\n",
            "scale = 1.6\nsway = { flutter = 0.01, speed = 9.0 }\n",
        );
    let f = Flora::parse(
        Path::new("/r"),
        PathBuf::from("/r/flora/test.toml"),
        &text,
        1.0,
    )
    .unwrap();
    let grass = f.kinds[0].sway;
    assert_eq!(grass.bend, 0.2);
    assert_eq!(grass.flutter, 0.03);
    assert_eq!(grass.lean, Sway::default().lean);
    let fern = f.kinds[2].sway;
    assert_eq!(fern.bend, 0.2);
    assert_eq!(fern.flutter, 0.01);
    assert_eq!(fern.speed, 4.0, "a speed past 4 a second is cut to 4");
    assert_eq!(flora(1.0).kinds[0].sway, Sway::default());
}

#[test]
fn mistakes_in_a_file_are_named() {
    let bad = FILE.replace("kind = \"fern\"", "kind = \"palm\"");
    let err = Flora::parse(Path::new("/r"), PathBuf::new(), &bad, 1.0).unwrap_err();
    assert!(err.contains("palm"), "{err}");
}

/// A flora file's `[wind]` table (`flora::Wind`): left out, each plant's
/// own motion fades from 10 m to 20 m and the far plants lean fully. Set,
/// its values are kept. Values out of range are brought into it: the fade
/// ends at most 200 m away and at least 0.1 m past its start, and the far
/// lean is between 0 and 2. A value that is not a number takes the
/// default's, and no value makes the file fail to load.
/// (proposed 2026-12-17)
#[test]
fn the_wind_table_is_read_and_kept_in_range() {
    let with = |wind: &str| {
        Flora::parse(
            Path::new("/r"),
            PathBuf::from("/r/flora/x.toml"),
            &format!("{FILE}\n[wind]\n{wind}\n"),
            1.0,
        )
        .unwrap()
        .wind
    };
    assert_eq!(flora(1.0).wind.own_fade_m, (10.0, 20.0));
    assert_eq!(flora(1.0).wind.far_lean, 1.0);
    let set = with("own_fade_m = [8, 30]\nfar_lean = 0.5");
    assert_eq!(set.own_fade_m, (8.0, 30.0));
    assert_eq!(set.far_lean, 0.5);
    let far = with("own_fade_m = [250, 300]\nfar_lean = 9");
    assert_eq!(far.own_fade_m, (199.9, 200.0));
    assert_eq!(far.far_lean, 2.0);
    let reversed = with("own_fade_m = [20, 10]");
    assert_eq!(reversed.own_fade_m.0, 20.0);
    assert!((reversed.own_fade_m.1 - 20.1).abs() < 1e-4);
    let not_numbers = with("own_fade_m = [nan, inf]\nfar_lean = nan");
    assert_eq!(not_numbers.own_fade_m, (10.0, 20.0));
    assert_eq!(not_numbers.far_lean, 1.0);
}

/// A layer's rules may read `covered`, how much the plants of the layers
/// that stand taller than it hide the soil at a tuft
/// (`flora::Place::covered`). A plant of
/// the layer with `keep = "1 - covered"` stays on every tuft where the soil
/// shows, on none where it is hidden, and on about half where it is half
/// hidden. The layer's other plant, which has
/// no `keep`, grows on exactly the same tufts either way. A layer whose rules
/// read `covered` only through one of its values is marked, and the layers
/// that do not read it are not. A kind hides the soil about its point as
/// far as its `covers_m` times the tuft's size (`Flora::covers`), and none
/// when the file leaves it out.
/// (proposed 2026-12-17)
#[test]
fn a_layer_can_grow_only_where_the_soil_shows() {
    let text = FILE.replace("scale = 1.6", "scale = 1.6\ncovers_m = 0.8")
        + r#"
[[layers]]
name = "litter"
height = "feet"
density = { normal = 6.0 }
pick = "strongest"
power = 1
vars = ["open = 1 - covered"]
cover = "1"
grow = [
  { kind = "trampled", when = "1", keep = "open" },
  { kind = "fern", when = "0.3" },
]
"#;
    let f = Flora::parse(
        Path::new("/r"),
        PathBuf::from("/r/flora/x.toml"),
        &text,
        1.0,
    )
    .unwrap();
    let litter = &f.layers[2];
    assert!(litter.reads_covered);
    assert!(!f.layers[0].reads_covered && !f.layers[1].reads_covered);
    let kind = |name: &str| f.kinds.iter().position(|k| k.name == name).unwrap() as u8;
    let (trampled, fern) = (kind("trampled"), kind("fern"));
    let (mut shown, mut hidden, mut ferns_moved, mut ferns) = (0, 0, 0, 0);
    for i in 0..400 {
        let mut open = place(12.0, 0.5, i);
        open.covered = 0.0;
        let mut under = place(12.0, 0.5, i);
        under.covered = 1.0;
        let (a, b) = (litter.choose(&open), litter.choose(&under));
        shown += usize::from(a == trampled);
        hidden += usize::from(b == trampled);
        ferns += usize::from(a == fern);
        ferns_moved += usize::from((a == fern) != (b == fern));
        assert!(a == trampled || a == fern);
    }
    assert!(
        shown > 250 && ferns > 50,
        "{shown} pieces and {ferns} ferns"
    );
    assert_eq!((hidden, ferns_moved), (0, 0));
    // Half hidden, about half the pieces stay: the chance does not follow
    // the dice that chose the piece.
    let mut half = 0;
    for i in 0..400 {
        let mut p = place(12.0, 0.5, i);
        p.covered = 0.5;
        half += usize::from(litter.choose(&p) == trampled);
    }
    let share = half as f32 / shown as f32;
    assert!(
        (0.4..0.6).contains(&share),
        "{half} of {shown} pieces stay half hidden"
    );
    assert!((f.covers(fern, 1.5) - 1.2).abs() < 1e-5);
    assert_eq!(f.covers(trampled, 1.0), 0.0);
}

/// A layer that reads the ground's green edge (`flora::Flora::green`) grows
/// nothing on the bare mud and everywhere where the ground is fully green.
#[test]
fn a_rule_reads_the_green_edge() {
    let text = FILE.replace(
        r#"grow = [{ kind = "fern", when = "1 - smooth(0.2, 0.5, light)" }]"#,
        r#"grow = [{ kind = "fern", when = "green" }]"#,
    );
    let f = Flora::parse(
        Path::new("/r"),
        PathBuf::from("/r/flora/x.toml"),
        &text,
        1.0,
    )
    .unwrap();
    assert!(f.reads_green);
    assert!(!flora(1.0).reads_green);
    let grows = |green: f32| {
        (0..500)
            .filter(|&i| {
                let mut p = place(12.0, 1.0, i);
                p.green = green;
                f.layers[1].choose(&p) != NONE
            })
            .count()
    };
    assert_eq!(grows(0.0), 0);
    assert_eq!(grows(1.0), 500);
}

#[test]
fn distance_xy_uses_game_metres_and_ignores_height() {
    use kjk_game::flora_rules::{Expr, Names};
    let names = Names::new();
    let distance = Expr::parse("distance_xy(2, -3)", &names).unwrap();
    let p = glam::Vec2::new(5.0, 1.0);
    assert_eq!(distance.eval(&[], p), 5.0);
    assert_eq!(distance.eval_3d(&[], p.extend(100.0)), 5.0);
    assert!(Expr::parse("distance_xy(2)", &names).is_err());
}
