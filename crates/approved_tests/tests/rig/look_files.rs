//! An area's look file (`game::look_file::Look`) gives the area air and
//! weather only through the keys of `docs/WEATHER-AND-FOG.md`. A look file
//! that tunes only texture maps leaves the area's fog, weather and
//! materials alone. A `[rain]` table without drops has no rain, wets
//! nothing and gives the area no weather. No key defaults to a value made for one area, such as the
//! Refugee Landing Pad's deck height.
//!
//! Proposed 2026-12-13, awaiting approval. Built only with `--features rig`,
//! as it reads the game's library.

use kjk_game::look_file::Look;

fn look(text: &str) -> Look {
    Look::parse(text).expect("a look file that parses")
}

#[test]
fn texture_map_keys_alone_give_no_weather() {
    approved_tests::init_stage_plugins();
    let maps_only =
        look("emissive_strength = 1.2\nparallax_depth = 0.03\nclear_coat_highlight = 4.0\n");
    assert!(maps_only.area.is_none(), "{:?}", maps_only.area);
    assert_eq!(maps_only.view_far, None);
    let with_fog = look("parallax_depth = 0.03\nfog_near = 20.0\n");
    assert!(with_fog.area.is_some());
}

#[test]
fn rain_without_drops_wets_nothing() {
    approved_tests::init_stage_plugins();
    let dry = look("[rain]\ncount = 0\n");
    assert!(dry.area.is_none(), "{:?}", dry.area);
    let foggy_dry = look("fog_near = 20.0\n[rain]\ncount = 0\n");
    let area = foggy_dry.area.expect("fog");
    assert!(area.rain.is_none());
    assert_eq!(area.wet.x, 0.0, "no rain, so nothing is wet");
    let wet = look("[rain]\ncount = 100\n");
    let area = wet.area.expect("rain");
    assert!(area.rain.is_some());
    assert!(area.wet.x > 0.0);
}

#[test]
fn no_default_is_made_for_one_area() {
    approved_tests::init_stage_plugins();
    let area = look("height_fog_density = 0.4\nwater_amount = 0.5\n")
        .area
        .expect("weather keys");
    assert_eq!(area.height_fog_floor_y, 0.0);
    assert_eq!(
        area.sky_fog.to_array(),
        [0.0; 3],
        "no thinner fog over the sky"
    );
    assert_eq!(area.puddle_band, 0.0, "puddles at any height");
    assert_eq!(
        area.dry_floor_roughness, 0.0,
        "every floor keeps its roughness"
    );
}

#[test]
fn both_spellings_of_colour_are_read() {
    approved_tests::init_stage_plugins();
    let british = look("fog_colour = [0.1, 0.2, 0.3]\n").area.expect("fog");
    let american = look("fog_color = [0.1, 0.2, 0.3]\n").area.expect("fog");
    assert_eq!(british.fog_color, Some([0.1, 0.2, 0.3]));
    assert_eq!(american.fog_color, british.fog_color);
}

#[test]
fn rain_light_comes_from_the_look_file() {
    approved_tests::init_stage_plugins();
    let screen = look("[rain]\ncount = 100\nlight = \"screen\"\n[fog_grid]\n")
        .area
        .expect("rain");
    assert!(!screen.rain.expect("rain").lit.from_grid);
    assert!(!screen.fog_grid.expect("grid").drops);
    let grid = look("[rain]\ncount = 100\n[fog_grid]\n")
        .area
        .expect("rain");
    assert!(grid.rain.expect("rain").lit.from_grid);
    assert!(grid.fog_grid.expect("grid").drops);
    let no_rain = look("[fog_grid]\n").area.expect("grid");
    assert!(!no_rain.fog_grid.expect("grid").drops, "no drops to light");
}

#[test]
fn far_plane_is_the_look_files() {
    approved_tests::init_stage_plugins();
    assert_eq!(look("view_far = 3000.0\n").view_far, Some(3000.0));
    assert_eq!(look("view_far = 5\n").view_far, Some(100.0));
}

/// Traced light passes through a room without a floor, unless the look file
/// names the room (`shadow_rooms`). Approved by David on 2026-12-25.
#[test]
fn only_named_rooms_stop_the_light_without_a_floor() {
    approved_tests::init_stage_plugins();
    let named = look("shadow_rooms = [\"M18AC_02A\"]\n");
    assert!(named.casts_without_floor("m18ac_02a"));
    assert!(named.casts_without_floor("M18AC_02A"));
    for other in ["m18ac_01a", "m18ac_03a", "m18ac_04a", "m18ac_02"] {
        assert!(!named.casts_without_floor(other), "{other}");
    }
    let without = look("view_far = 3000.0\n");
    assert!(!without.casts_without_floor("m18ac_02a"));
}

/// A weather profile's value is exactly the look file's own at the
/// profile's rain, its clear value in clear weather and its downpour value
/// at rain 1, on straight lines between them (`weather_air::Curve`). Ported
/// from the Nar Shaddaa slice, as David asked on 2026-12-13.
#[test]
fn curve_is_exact_at_the_profile_rain() {
    approved_tests::init_stage_plugins();
    let curve = game_render::weather_air::Curve {
        clear: 0.004_f32,
        at_rain: 0.012,
        downpour: 0.02,
    };
    assert_eq!(curve.at(0.8, 0.8), 0.012);
    assert_eq!(curve.at(0.0, 0.8), 0.004);
    assert!((curve.at(1.0, 0.8) - 0.02).abs() < 1e-7);
    assert!((curve.at(0.4, 0.8) - 0.008).abs() < 1e-7);
    assert!((curve.at(0.9, 0.8) - 0.016).abs() < 1e-6);
}
