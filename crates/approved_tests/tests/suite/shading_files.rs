//! The numbers that mods give the engine's shaders (`kjk_game::shading_file`).

use asset_odyssey::texture::TextureFacts;
use bevy::math::Vec4;
use fmt_odyssey::txi::Txi;
use kjk_game::shading_file::{
    FlyingSandLook, HangLook, HideLook, SandLook, WallLook, hide_look, read,
};

fn file(text: &str) -> (String, Result<String, String>) {
    ("a file".into(), Ok(text.into()))
}

#[test]
fn a_later_shading_file_goes_over_an_earlier_one_number_by_number() {
    let texts = [
        file(
            "[walls]\nstain = [0.5, 0.4, 0.3]\nroot_wet = [0.1, 0.2, 0.3]\n[hanging]\nleaf_grey = 0.17",
        ),
        file("[walls]\nstain = [1, 0.8, 0.6]"),
    ];
    let (walls, wrong) = read::<WallLook>(&texts);
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(walls.stain, Vec4::new(1.0, 0.8, 0.6, 0.0));
    assert_eq!(walls.root_wet, Vec4::new(0.1, 0.2, 0.3, 0.0));
    assert_eq!(walls.lichen, WallLook::default().lichen);
    assert_eq!(read::<HangLook>(&texts).0.leaf_grey.x, 0.17);
}

#[test]
fn a_wrong_number_is_named_and_the_others_are_kept() {
    let texts = [
        file("[walls]\nstian = [1, 1, 1]\nlichen = [1, 2]\nstain = [0.1, 0.2, 0.3]"),
        file("[walls"),
    ];
    let (walls, wrong) = read::<WallLook>(&texts);
    assert_eq!(wrong.len(), 3, "{wrong:?}");
    assert_eq!(walls.stain, Vec4::new(0.1, 0.2, 0.3, 0.0));
    assert_eq!(walls.lichen, WallLook::default().lichen);
}

#[test]
fn a_hide_takes_its_numbers_from_its_txi() {
    let facts = |text: &[u8]| TextureFacts::from_txi(&Txi::parse(text), false);
    assert_eq!(
        hide_look(&facts(b"kjkskin 1\nkjkfolds 1").hide),
        (HideLook::default(), vec![])
    );
    let (look, wrong) = hide_look(&facts(b"kjkhide_oil 0.92 0.96 0.78\nkjkhide_mouth 1.4 x").hide);
    assert_eq!(look.oil, Vec4::new(0.92, 0.96, 0.78, 0.0));
    assert_eq!(look.mouth, HideLook::default().mouth);
    assert_eq!(wrong.len(), 1);
}

/// The shader's struct `name` has the fields of `debug` in the same order.
#[test]
fn the_shaders_structs_have_the_tables_numbers_in_order() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for (file, name, debug) in [
        (
            "game_render/src/ground_compose.wesl",
            "SandLook",
            format!("{:?}", SandLook::default()),
        ),
        (
            "game_blown_sand/src/crest_sand.wesl",
            "FlyingSandLook",
            format!("{:?}", FlyingSandLook::default()),
        ),
        (
            "game_blown_sand/src/sand_rush.wesl",
            "FlyingSandLook",
            format!("{:?}", FlyingSandLook::default()),
        ),
        (
            "game_render/src/odyssey_hide.wesl",
            "HideLook",
            format!("{:?}", HideLook::default()),
        ),
        (
            "game_render/src/odyssey_rock_wall.wesl",
            "WallLook",
            format!("{:?}", WallLook::default()),
        ),
        (
            "game_grass/src/grass.wesl",
            "HangLook",
            format!("{:?}", HangLook::default()),
        ),
    ] {
        let text = std::fs::read_to_string(root.join(file)).expect("the shader");
        let body = text
            .split(&format!("struct {name} {{"))
            .nth(1)
            .expect("the struct");
        let body = body.split('}').next().expect("its end");
        let shader: Vec<&str> = body
            .lines()
            .filter_map(|l| l.trim().strip_suffix(": vec4<f32>,"))
            .collect();
        let table: Vec<&str> = debug
            .split(": Vec4(")
            .filter_map(|p| p.rsplit([' ', '{']).next())
            .take(shader.len().max(1))
            .collect();
        assert_eq!(debug.matches(": Vec4(").count(), shader.len(), "{name}");
        assert_eq!(shader, table, "{name}");
    }
}
