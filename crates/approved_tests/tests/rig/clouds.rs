//! The clouds of a sky file (`game::sky_file::clouds`): a kind gives every
//! number a start, a preset of the mod fills in what a file leaves out, a
//! mistyped key is refused, clouds change nothing of the suns or of the bake,
//! where they stand follows from the seconds alone, and only a calculated sky
//! whose clouds shade the land asks the shaders for that shade.
//!
//! Proposed 2026-12-28, awaiting approval. Built only with `--features rig`,
//! as it reads the game's library.

use std::sync::Arc;

use bevy::math::Vec3;
use kjk_game::sky_file::Sky;
use kjk_game::sky_file::clouds::{Clouds, Kind, MOST_BANKS};
use kjk_game::sky_now::{self, SceneSky, SkyNow};

const SUN: &str = "[[sun]]\ntoward = [0.4, -0.3, 0.8]\ncolour = [0.7, 0.6, 0.5]\n";
const BANK: &str = "[[clouds.bank]]\nbearing_deg = -119\ndistance_m = 11200\n";

fn clouds(text: &str) -> Clouds {
    Sky::parse(text, None).unwrap().clouds.unwrap()
}

#[test]
fn a_kind_is_enough_and_every_number_can_be_changed() {
    let heaps = clouds("[clouds]\nkind = \"heaps\"\n");
    assert_eq!((heaps.kind, heaps.detail), (Kind::Heaps, 1.15));
    assert!(heaps.thin.is_none() && heaps.banks.is_empty());
    let own = clouds(
        "[clouds]\nkind = \"heaps\"\nbase_m = 900\ndensity = 2\nwind = [3, -4.5]\n\
         [clouds.thin]\nstreak_deg = -95\n",
    );
    assert_eq!((own.base_m, own.height_m), (900.0, heaps.height_m));
    assert_eq!(own.wind, [3.0, -4.5]);
    assert!((own.thickness() - 2.0 * heaps.thickness()).abs() < 1e-9);
    assert_eq!(own.thin.unwrap().streak_deg, -95.0);
    let banks = clouds(&format!("[clouds]\nkind = \"banks\"\n{}", BANK.repeat(2)));
    assert_eq!((banks.banks.len(), banks.banks[1].bearing_deg), (2, -119.0));
}

#[test]
fn a_preset_of_the_mod_fills_in_the_clouds() {
    let presets = "[wet.clouds]\nkind = \"blanket\"\nbase_m = 700\ncover = 0.8\n";
    let own = "like = \"wet\"\n[clouds]\ncover = 0.5\n";
    let own = Sky::parse(own, Some(presets)).unwrap().clouds.unwrap();
    assert_eq!(
        (own.kind, own.base_m, own.cover),
        (Kind::Blanket, 700.0, 0.5)
    );
}

#[test]
fn wrong_clouds_are_refused_with_what_is_wrong() {
    let refused = |text: &str| Sky::parse(text, None).unwrap_err();
    assert!(refused("[clouds]\nbase_m = 900\n").contains("kind"));
    assert!(refused("[clouds]\nkind = \"sheep\"\n").contains("kind"));
    let heaps = "[clouds]\nkind = \"heaps\"\n";
    assert!(refused(&format!("{heaps}covr = 0.5\n")).contains("covr"));
    assert!(refused(&format!("{heaps}cover = 2\n")).contains("cover"));
    assert!(refused(&format!("{heaps}wind = [1]\n")).contains("wind"));
    assert!(refused(&format!("{heaps}[clouds.thin]\nheigth_m = 7000\n")).contains("heigth_m"));
    assert!(refused(&format!("{heaps}{BANK}")).contains("banks"));
    let banks = "[clouds]\nkind = \"banks\"\n";
    assert!(refused(&format!("{banks}cover = 0.5\n")).contains("cover"));
    assert!(refused(&format!("{banks}[[clouds.bank]]\nbearing_deg = 3\n")).contains("distance_m"));
    let most = format!("{banks}{}", BANK.repeat(MOST_BANKS));
    assert!(Sky::parse(&most, None).is_ok());
    assert!(refused(&format!("{most}{BANK}")).contains("at most"));
}

#[test]
fn clouds_change_nothing_of_the_suns_or_of_the_bake() {
    let clear = Sky::parse(SUN, None).unwrap();
    let cloudy = Sky::parse(&format!("{SUN}[clouds]\nkind = \"storm\"\n"), None).unwrap();
    assert!(clear.clouds.is_none());
    assert_eq!(clear.lights, cloudy.lights);
    assert_eq!(clear.bake_args(), cloudy.bake_args());
    let record = sky_now::Record::of(&clear);
    assert_eq!(record.misfit(&cloudy), None);
}

/// Two players at the same second see the same sky, and after a hundred hours
/// a frame still moves the clouds by a frame's way.
#[test]
fn the_seconds_alone_say_where_the_clouds_are() {
    let own = clouds("[clouds]\nkind = \"heaps\"\nwind = [10, -20]\n[clouds.thin]\n");
    assert_eq!(own.drift(1234.5), own.drift(1234.5));
    let start = own.drift(0.0);
    assert_eq!((start.map_km.x, start.thin.x), (0.0, 0.0));
    let moved = own.drift(100.0);
    assert!((moved.map_km.x - 1.0).abs() < 1e-5);
    assert!((moved.map_km.y - (own.repeat_m as f32 / 1000.0 - 2.0)).abs() < 1e-4);
    let late = 360_000.0;
    let (one, two) = (own.drift(late), own.drift(late + 1.0));
    assert!((two.map_km.x - one.map_km.x - 0.01).abs() < 1e-4);
    for part in [one.bumps, one.fine, one.thin] {
        assert!(part.min_element() >= 0.0 && part.max_element() <= 1.0);
    }
}

#[test]
fn a_sun_keeps_its_brightness_in_the_hue_of_the_clouds() {
    let own = clouds("[clouds]\nkind = \"heaps\"\nbrightness = 0.5\nsun_colour = [1, 0.5, 0.2]\n");
    let luma = |colour: Vec3| colour.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let light = Vec3::new(1.5, 1.2, 0.8);
    assert!((luma(own.sunlight(light, true)) - 0.5 * luma(light)).abs() < 1e-5);
    // A second sun keeps its own hue.
    assert!(own.sunlight(light, false).distance(light * 0.5) < 1e-6);
}

#[test]
fn only_a_calculated_sky_with_shading_clouds_shades_the_land() {
    let shades = |text: &str| {
        SceneSky {
            file: Some(Arc::new(Sky::parse(text, None).unwrap())),
            ..Default::default()
        }
        .cloud_shade()
    };
    let calculated = "draw = \"calculated\"\n";
    let heaps = "[clouds]\nkind = \"heaps\"\n";
    assert!(!SceneSky::default().cloud_shade());
    assert!(!shades(calculated));
    assert!(!shades(heaps));
    assert!(shades(&format!("{calculated}{heaps}")));
    assert!(!shades(&format!("{calculated}{heaps}shade = 0\n")));
    // Another area starts with nothing taken away.
    let mut now = SkyNow::default();
    now.set_clouds(sky_now::Clouds {
        bounced: 0.3,
        ..Default::default()
    });
    now.take(&SceneSky::default());
    assert_eq!(now.clouds(), sky_now::Clouds::default());
}
