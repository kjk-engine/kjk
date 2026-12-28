//! Sky files (`game::sky_file`, `game::sky_now`): a file reads with its
//! mod's presets, a mistyped key is refused, the suns of a sky are the ones
//! a light file's `[bake.sun]` gave with the same numbers, an area without a
//! sky file keeps its bake's suns, a sky file overrules them, a moved sun
//! reaches the surfaces' list, no other code reads the suns an area was
//! loaded with, and a bake says when it no longer fits. A lane puts its
//! ships where its points, times and turns say, and a look file's old
//! `[[traffic]]` entry is a lane on the same ellipse.
//!
//! Proposed 2026-12-22, awaiting approval. Built only with `--features
//! rig`, as it reads the game's library.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::math::Vec3;
use bevy::prelude::*;
use bevy::render::storage::{ShaderBuffer, ShaderBufferData};
use kjk_game::area_data::{AreaData, System};
use kjk_game::level_data::LevelData;
use kjk_game::look_file::TrafficLane;
use kjk_game::scene::{ActiveScenes, set_primary_scene_world};
use kjk_game::sky_file::Sky;
use kjk_game::sky_file::traffic::Path as Way;
use kjk_game::sky_now::{Reader, Record, SceneSky, SkyNow, Sun, Suns, has_moved};
use record::ModSource;

const PRESETS: &str = "[desert]\nshadow_width = 0.01\nsoft_light = [0.9, 0.9, 0.9]\n";

const SKY: &str = r#"
like = "desert"
soft_light = [0.166, 0.137, 0.115]
[[sun]]
toward = [0.444, -0.289, 0.848]
colour = [0.743, 0.662, 0.532]
[[sun]]
toward = [0.547, 0.428, 0.719]
colour = [0.697, 0.585, 0.448]
"#;

const LIGHTS: &str = r#"
[bake]
share = 1.0
[bake.sun]
toward = [0.444, -0.289, 0.848]
colour = [0.743, 0.662, 0.532]
sky = [0.166, 0.137, 0.115]
toward2 = [0.547, 0.428, 0.719]
colour2 = [0.697, 0.585, 0.448]
width = 0.01
"#;

fn sky() -> Sky {
    Sky::parse(SKY, Some(PRESETS)).unwrap()
}

#[test]
fn a_file_fills_in_its_preset_and_its_own_keys_win() {
    let sky = sky();
    assert_eq!(sky.lights.len(), 2);
    assert_eq!(sky.soft_light, Some([0.166, 0.137, 0.115]));
    assert_eq!(sky.shadow_width, Some(0.01));
    assert!(Sky::parse(SKY, None).unwrap_err().contains("presets.toml"));
    assert!(
        Sky::parse("like = \"ice\"", Some(PRESETS))
            .unwrap_err()
            .contains("ice")
    );
}

#[test]
fn a_wrong_file_is_refused_with_what_is_wrong() {
    let refused = |text: &str| Sky::parse(text, None).unwrap_err();
    assert!(refused("sof_light = [1, 1, 1]").contains("sof_light"));
    assert!(refused("[[sun]]\ncolour = [1, 1, 1]").contains("toward"));
    assert!(refused("[[sun]]\ntoward = [0, 0, 0]\ncolour = [1, 1, 1]").contains("toward"));
    assert!(refused("[[sun]]\ntoward = [0, 0, 1]\ncolour = [1, -1, 1]").contains("colour"));
    let sun = "[[sun]]\ntoward = [0, 0, 1]\ncolour = [1, 1, 1]\n";
    let moon = sun.replace("sun", "moon");
    assert!(Sky::parse(&format!("{sun}{moon}"), None).is_ok());
    assert!(refused(&format!("{sun}{sun}{moon}")).contains("3 suns and moons"));
}

#[test]
fn a_calculated_sky_takes_a_few_keys_and_keeps_the_rest() {
    let read = |text: &str| Sky::parse(text, None);
    assert!(!sky().calculated);
    let own = "draw = \"calculated\"\nreplaces = [\"m18aa_05a\"]\n[air]\ndust = 4\n[top]\ncolour = [0, 0, 1]\n";
    let sky = read(own).unwrap();
    assert!(sky.calculated);
    assert_eq!(sky.replaces, ["m18aa_05a"]);
    assert_eq!((sky.air.dust, sky.air.gas), (4.0, 1.0));
    assert_eq!((sky.top.colour, sky.top.strength), ([0.0, 0.0, 1.0], 0.0));
    assert!(
        read("[zenith]\nfrom_deg = 60\nfull_deg = 20")
            .unwrap_err()
            .contains("full_deg")
    );
    // A disc keeps the brightness of its light whatever its own colour is.
    let sun = "[[sun]]\ntoward = [0, 0, 1]\ncolour = [0.7, 0.6, 0.5]\nbrightness = 2\n";
    let luma = |text: &str| {
        let light = &read(text).unwrap().lights[0];
        light
            .disc(light.linear())
            .dot(Vec3::new(0.2126, 0.7152, 0.0722))
    };
    let own = format!("{sun}disc_colour = [0.2, 0.2, 1.0]\n");
    assert!((luma(sun) - luma(&own)).abs() < 1e-4);
    assert!(read("draw = \"painted\"").unwrap_err().contains("draw"));
    assert!(
        read("[air]\ndust = -1")
            .unwrap_err()
            .contains("[air] `dust`")
    );
    assert!(read("[air]\nsmog = 1").unwrap_err().contains("smog"));
    assert!(
        read("[air]\ndust_colour = [1, 1, 2]")
            .unwrap_err()
            .contains("over 1")
    );
    // A file's table is filled in from its preset key by key.
    let preset = "[desert.air]\ndust = 3\nozone = 2\n";
    let filled = Sky::parse("like = \"desert\"\n[air]\ndust = 5\n", Some(preset)).unwrap();
    assert_eq!((filled.air.dust, filled.air.ozone), (5.0, 2.0));
}

#[test]
fn the_bake_gets_the_numbers_a_light_file_gave_it() {
    let light_file = studio_core::levels::light_file_entry(LIGHTS).unwrap();
    assert_eq!(sky().bake_args(), light_file.sun_args);
    let table = format!("[bake.sun]\n{}", sky().bake_table().unwrap());
    let again = studio_core::levels::light_file_entry(&table).unwrap();
    assert_eq!(again.sun_args, light_file.sun_args);
    assert_eq!(Sky::parse("", None).unwrap().bake_args(), None);
}

/// Any number of moons that are only seen leave the lights, the bake's numbers
/// and the bake's record as they were.
#[test]
fn bodies_that_are_only_seen_change_no_light() {
    let moon = "[[body]]\ntoward = [-0.6, 0.55, 0.58]\nsize_deg = 3\n";
    let with = Sky::parse(&format!("{SKY}{}", moon.repeat(5)), Some(PRESETS)).unwrap();
    assert_eq!(with.bodies.len(), 5);
    assert_eq!(with.lights, sky().lights);
    assert_eq!(with.bake_args(), sky().bake_args());
    assert_eq!(Record::of(&sky()).misfit(&with), None);

    // The first sun lights a body, unless the file says from where.
    let body = &with.bodies[0];
    assert_eq!(body.light_way(Some(Vec3::Y)), Vec3::Y);
    assert_eq!(body.light_way(None), -body.way());
    let turned = Sky::parse(&format!("{moon}lit_from = [0, 0, 2]\n"), None).unwrap();
    assert_eq!(turned.bodies[0].light_way(Some(Vec3::X)), Vec3::Y);

    let refused = |text: &str| Sky::parse(text, None).unwrap_err();
    assert!(refused("[[body]]\nsize_deg = 3").contains("toward"));
    assert!(refused(&format!("{moon}lit_from = [0, 0, 0]")).contains("lit_from"));
    assert!(refused(&format!("{moon}glow = 1")).contains("glow"));
}

fn baked() -> Suns {
    Suns {
        first: Some(Sun {
            way: Vec3::Y,
            colour: Vec3::ONE,
        }),
        second: None,
        curve: Some(Vec3::ONE),
    }
}

#[test]
fn a_sky_file_overrules_the_bakes_suns_and_an_area_without_one_keeps_them() {
    let without = SceneSky {
        baked: baked(),
        ..Default::default()
    };
    assert_eq!(without.suns(), baked());
    let with = SceneSky {
        file: Some(Arc::new(sky())),
        ..without
    };
    let suns = with.suns();
    let first = suns.first.unwrap();
    // Game space's Z is up, and Bevy's is Y.
    assert!(
        first
            .way
            .distance(Vec3::new(0.444, 0.848, 0.289).normalize())
            < 1e-6
    );
    assert!((first.colour.x - 0.743_f32.powf(2.2)).abs() < 1e-6);
    assert!(suns.second.is_some());
    // A sky without suns has none, even over a bake that has.
    let dark = SceneSky {
        file: Some(Arc::new(Sky::default())),
        baked: baked(),
        record: None,
        parts: None,
    };
    assert!(dark.suns().first.is_none());
}

/// A folder of mods, removed when dropped.
struct Mods(PathBuf);

impl Mods {
    fn new(name: &str) -> Mods {
        let dir = std::env::temp_dir().join(format!("kjk-sky-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Mods(dir)
    }

    fn put(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    // LevelData has private fields, so it cannot be built with `..Default::default()`.
    #[allow(clippy::field_reassign_with_default)]
    fn load(&self, mods: &[&str]) -> AreaData {
        let mut level_data = LevelData::default();
        level_data.mods = mods
            .iter()
            .map(|name| ModSource::Dir(self.0.join(name)))
            .collect();
        AreaData::load(&level_data, "TAT_M18AA")
    }
}

impl Drop for Mods {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_area_that_names_suns_twice_says_so_and_a_broken_file_keeps_the_last_sky() {
    let mods = Mods::new("conflict");
    mods.put("shared/lights/tat_m18aa.toml", LIGHTS);
    assert!(mods.load(&["shared"]).sky().is_none());
    mods.put("own/sky/tat_m18aa.toml", SKY);
    mods.put("own/sky/presets.toml", PRESETS);
    let mut data = mods.load(&["shared", "own"]);
    assert_eq!(data.sky().as_deref(), Some(&sky()));
    assert!(data.sky_conflict().unwrap().contains("[bake.sun]"));

    mods.put("own/sky/tat_m18aa.toml", "[[sun]]\ntoward = [0, 0");
    let changed = data.reload();
    assert!(!changed.has(System::Sky));
    assert_eq!(changed.refused().len(), 1);
    assert_eq!(data.sky().as_deref(), Some(&sky()));

    mods.put("own/sky/tat_m18aa.toml", SKY);
    mods.put("shared/lights/tat_m18aa.toml", "[bake]\nshare = 1.0\n");
    assert!(data.reload().has(System::Lights));
    assert_eq!(data.sky_conflict(), None);
}

#[test]
fn a_bake_says_what_of_the_sky_it_was_not_made_for() {
    let record = Record::parse(&Record::of(&sky()).text()).unwrap();
    assert_eq!(record.misfit(&sky()), None);
    let lower = SKY.replace("0.848]", "0.4]");
    let moved = Sky::parse(&lower, Some(PRESETS)).unwrap();
    let why = record.misfit(&moved).unwrap();
    assert!(
        why.contains("sun 1 stands") && !why.contains("sun 2"),
        "{why}"
    );
    let softer = Sky::parse(&SKY.replace("0.166", "0.3"), Some(PRESETS)).unwrap();
    assert!(record.misfit(&softer).unwrap().contains("soft light"));
    assert!(record.misfit(&Sky::default()).unwrap().contains("2 suns"));
    // A bake older than sky files has no record, and nothing is said of it.
    let old = SceneSky {
        file: Some(Arc::new(sky())),
        ..Default::default()
    };
    assert_eq!(old.misfit(), None);
}

/// An app that shows an area with `sky` and runs the reader that hands the
/// suns to the main shader, the grass and the water.
fn app(sky: SceneSky) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<ShaderBuffer>()
        .init_resource::<kjk_game::scene::Culling>()
        .init_resource::<kjk_game::scene::SceneLights>()
        .init_resource::<kjk_game::lights::AreaLights>()
        .init_resource::<console::DumpFacts>()
        .add_plugins(kjk_game::light_probes::LightProbesPlugin);
    set_primary_scene_world(
        app.world_mut(),
        Box::new(kjk_game::viewer::LoadedScene {
            name: "tat_m18aa".into(),
            sky,
            ..Default::default()
        }),
    );
    app
}

/// Whether the surfaces' list holds the numbers of `sun`.
fn on_surfaces(app: &App, sun: Sun) -> bool {
    let list = app
        .world()
        .resource::<Assets<ShaderBuffer>>()
        .get(&kjk_game::light_probes::AREA_PROBES)
        .unwrap();
    let ShaderBufferData::Initialized { data: bytes, .. } = &list.data else {
        return false;
    };
    // `ProbeList`: two numbers and their padding, then the first sun.
    let (numbers, _) = bytes[16..].as_chunks::<4>();
    let held = numbers.iter().map(|number| f32::from_le_bytes(*number));
    let wanted = (sun.way.to_array().into_iter())
        .chain([1.0])
        .chain(sun.colour.to_array());
    // The way is made a unit vector again, so its last digit may differ.
    held.zip(wanted)
        .all(|(held, wanted)| (held - wanted).abs() < 1e-5)
}

#[test]
fn a_moved_sun_reaches_the_surfaces_in_the_same_frame() {
    let file = SceneSky {
        file: Some(Arc::new(sky())),
        baked: baked(),
        record: None,
        parts: None,
    };
    let mut app = app(file.clone());
    app.update();
    assert!(on_surfaces(&app, file.suns().first.unwrap()));

    let mut suns = file.suns();
    for degrees in [1.0_f32, 2.0, 40.0] {
        let first = suns.first.as_mut().unwrap();
        first.way = Quat::from_rotation_z(degrees.to_radians()) * first.way;
        app.world_mut().resource_mut::<SkyNow>().set_suns(suns);
        app.update();
        assert!(
            on_surfaces(&app, suns.first.unwrap()),
            "after {degrees} degrees"
        );
    }
    let sky = app.world().resource::<SkyNow>();
    assert!(
        sky.readers()
            .any(|(reader, current)| reader == Reader::Surfaces && current)
    );

    // A changed file moves the suns too, without another area.
    let lower = Sky::parse(&SKY.replace("0.848]", "0.4]"), Some(PRESETS)).unwrap();
    let mut scenes = app.world_mut().resource_mut::<ActiveScenes>();
    let scene = scenes.primary_mut().unwrap();
    scene.sky.file = Some(Arc::new(lower));
    let wanted = scene.sky.suns().first.unwrap();
    app.update();
    assert!(on_surfaces(&app, wanted));
}

#[test]
fn what_is_stored_for_a_sun_is_made_again_once_it_moved_far_enough() {
    let turned = |degrees: f32| Some(Quat::from_rotation_z(degrees.to_radians()) * Vec3::Y);
    assert!(!has_moved(turned(0.0), turned(0.4), 0.5));
    assert!(has_moved(turned(0.0), turned(0.6), 0.5));
    assert!(has_moved(None, turned(0.0), 0.5));
    assert!(!has_moved(None, None, 0.5));
}

/// The files that may name the suns an area was loaded with (`SceneSky`):
/// the owner itself, the load, and work done while an area loads.
///
/// The heat and the blown and falling sand work out once, at the load, where
/// the suns reach. Once a sun moves while an area is shown, they have to work
/// it out again, as `fog_beams` does.
const MAY_NAME_THE_LOADED_SUNS: [&str; 7] = [
    "crates/game/src/sky_now.rs",
    "crates/game/src/viewer.rs",
    "crates/game_render/src/fog_beams.rs",
    "crates/game_heat/src/lib.rs",
    "crates/game_blown_sand/src/lib.rs",
    "crates/game_blown_sand/src/falls.rs",
    "crates/approved_tests/tests/rig/sky_files.rs",
];

/// The files that may name the parts of a split bake (`split_light::Index`):
/// the owner, the load, and the system that adds them up again.
const MAY_NAME_THE_PARTS: [&str; 4] = [
    "crates/game/src/sky_now.rs",
    "crates/game/src/split_light.rs",
    "crates/game/src/viewer.rs",
    "crates/game_render/src/split_light.rs",
];

fn rust_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ending| ending == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn every_other_reader_takes_the_suns_from_their_owner() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            rust_files(&src, &mut files);
        }
    }
    assert!(files.len() > 100);
    for file in files {
        let rel = file
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&file).unwrap();
        if !MAY_NAME_THE_PARTS.contains(&rel.as_str()) {
            for held in ["sky.parts", ".made_for()", "split_light::{", "relight.made("] {
                assert!(
                    !text.contains(held),
                    "{rel} reads `{held}` and not `SkyNow::baked_light`"
                );
            }
        }
        if MAY_NAME_THE_LOADED_SUNS.contains(&rel.as_str()) {
            continue;
        }
        for held in ["sky.suns()", "sky.baked", "probes.sun"] {
            assert!(
                !text.contains(held),
                "{rel} reads `{held}` and not `SkyNow::suns`"
            );
        }
    }
}

const SHIPS: &str = r#"
[[ship]]
name = "freighter"
model = "m18aa_05a/ship1+ship2"
trail_length = 45.0
[[ship]]
name = "glow"
streak_colour = [1.0, 0.8, 0.5]
"#;

fn with_lane(lane: &str) -> Result<Sky, String> {
    Sky::parse(&format!("{SHIPS}[[lane]]\n{lane}"), None)
}

#[test]
fn a_lane_puts_its_ships_where_its_points_times_and_turns_say() {
    let sky = with_lane(
        "ships = [\"freighter\"]\npoints = [[0, 0, 100], [100, 0, 100], [100, 100, 140]]\n\
         times = [0, 10, 40]\nturns = [[0, 0, 0, 1], [0, 0, 0, 1], [0, 0, 1, 0]]\n",
    )
    .unwrap();
    let lane = &sky.traffic.lanes[0];
    assert_eq!((lane.round_s(), lane.closes()), (40.0, false));
    // A quarter of the time is the second point, though not of the length.
    assert!(lane.place(0.25).at.distance(Vec3::new(100.0, 0.0, 100.0)) < 1e-3);
    assert!(lane.place(0.625).at.distance(Vec3::new(100.0, 50.0, 120.0)) < 1e-3);
    assert!(lane.place(0.1).turn.angle_between(Quat::IDENTITY) < 1e-3);
}

#[test]
fn a_ship_flies_nose_first_in_turns_as_wide_as_its_speed_asks_for() {
    let sky = with_lane(
        "ships = [\"freighter\"]\npoints = [[0, 0, 500], [8000, 0, 500], [8000, 9000, 900]]\n\
         speed = 150\nend_speed = 100\nbank_deg = 30\nrest_s = 40\nfade_m = 1000\nfade_end_m = 0\n",
    )
    .unwrap();
    let lane = &sky.traffic.lanes[0];
    let flight = lane.flight.as_ref().unwrap();
    assert!(flight.tight.is_empty());
    let step = 0.25f32;
    let mut most_bank = 0.0f32;
    let mut at = 0.0f32;
    while at + step < flight.seconds() {
        let (a, b) = (flight.at(at), flight.at(at + step));
        let way = (b.at - a.at).normalize();
        assert!((a.turn * Vec3::Y).dot(way) > 0.999, "the nose at {at} s");
        let speed = a.at.distance(b.at) / step;
        assert!((99.0..=151.0).contains(&speed), "{speed} m/s at {at} s");
        let up = a.turn * Vec3::Z;
        most_bank = most_bank.max(up.z.acos().to_degrees());
        // It leans into the turn, which goes to the left, north.
        assert!(up.y > -1e-3 || way.y > 0.5);
        at += step;
    }
    assert!((25.0..=32.0).contains(&most_bank), "{most_bank} degrees");
    // It comes out of the haze, is whole up to its end, and then rests.
    assert_eq!(lane.place(0.0).there, 0.0);
    let round = lane.round_s();
    assert!((round - f64::from(flight.seconds()) - 40.0).abs() < 1e-3);
    assert_eq!(lane.place((lane.flight_s() - 1.0) / round).there, 1.0);
    assert_eq!(lane.place((lane.flight_s() + 1.0) / round).there, 0.0);

    // A turn that does not fit says so.
    let short = with_lane(
        "ships = [\"freighter\"]\npoints = [[0, 0, 0], [500, 0, 0], [500, 500, 0]]\nspeed = 200\n",
    )
    .unwrap();
    let tight = &short.traffic.lanes[0].flight.as_ref().unwrap().tight;
    assert_eq!((tight.len(), tight[0].point), (1, 1));
    assert!(tight[0].got_m < 500.0 && tight[0].wanted_m > 7000.0);
}

#[test]
fn a_closed_flight_goes_on_at_its_end_without_a_jump() {
    let sky = with_lane(
        "ships = [\"glow\"]\nclosed = true\nspeed = 60\ncount = 2\nwing = 3\n\
         points = [[0, 0, 100], [6000, 0, 100], [6000, 6000, 100], [0, 6000, 100]]\n",
    )
    .unwrap();
    let lane = &sky.traffic.lanes[0];
    assert_eq!((lane.ships(), lane.closes()), (6, true));
    let off = with_lane("ships = [\"glow\"]\npoints = [[0, 0, 100], [6000, 0, 100]]\non = false\n");
    assert_eq!(off.unwrap().traffic.lanes[0].ships(), 0);
    let (end, start) = (lane.place(0.99999), lane.place(0.0));
    assert!(end.at.distance(start.at) < 2.0 && end.there == 1.0);
    assert!(end.turn.angle_between(start.turn) < 1e-2);
}

#[test]
fn a_wrong_lane_is_refused_with_what_is_wrong() {
    let ships = "ships = [\"freighter\"]\n";
    for (lane, said) in [
        (
            "ships = [\"tug\"]\npoints = [[0,0,0],[1,0,0]]\n".to_string(),
            "tug",
        ),
        (format!("{ships}points = [[0,0,0]]\n"), "fewer than 2"),
        (
            format!("{ships}points = [[0,0,0],[1,0,0]]\ntimes = [0, 0]\n"),
            "times",
        ),
        (
            format!("{ships}points = [[0,0,0],[1,0,0]]\nturns = [[0,0,0,1]]\n"),
            "turns",
        ),
        (
            format!("{ships}centre = [0,0,0]\npoints = [[0,0,0],[1,0,0]]\n"),
            "either",
        ),
        (format!("{ships}centre = [0,0,0]\nspeeed = 4\n"), "speeed"),
        ("points = [[0,0,0],[1,0,0]]\n".to_string(), "names no ship"),
    ] {
        let why = with_lane(&lane).unwrap_err();
        assert!(why.contains(said), "{lane}: {why}");
    }
    let nothing = Sky::parse("[[ship]]\nname = \"x\"\n", None).unwrap_err();
    assert!(nothing.contains("nothing of it can be drawn"), "{nothing}");
}

#[test]
fn an_old_traffic_entry_is_a_lane_on_the_same_ellipse() {
    let entry = TrafficLane {
        center: [-30.0, 20.0, 28.0],
        radius_x: 240.0,
        radius_y: 215.0,
        count: 14,
        speed: 62.0,
        length: 22.0,
        width: 1.45,
        tint: [1.0, 0.82, 0.48],
        alpha: 1.35,
    };
    let (ship, lane) = entry.as_lane(3);
    let streak = ship.streak.unwrap();
    assert!(ship.model.is_none() && (streak.length, streak.alpha) == (22.0, f64::from(1.35f32)));
    assert_eq!((lane.kinds.as_slice(), lane.count), (&[3][..], 14));
    assert!(matches!(lane.path, Way::Ellipse { .. }));
    // The entries circled clockwise, seen from above, at their speed on the
    // mean radius.
    let quarter = lane.place(0.25).at;
    assert!(quarter.distance(Vec3::new(-30.0, 20.0 - 215.0, 28.0)) < 1e-2);
    let round = std::f64::consts::TAU * 227.5 / 62.0;
    assert!((lane.round_s() - round).abs() < 1e-6);
}

#[test]
fn a_ship_that_stays_in_the_light_flashes_once_and_briefly() {
    use kjk_game::sky_file::flash::Flash;
    let step = 1.0 / 60.0;
    let run = |lit: &dyn Fn(f64) -> f32| {
        let mut flash = Flash::default();
        (0..60 * 20)
            .map(|frame| f64::from(frame) * step)
            .map(|seconds| flash.at(seconds, lit(seconds)))
            .collect::<Vec<f32>>()
    };
    // Out of the light for a second, then in it for 19.
    let held = run(&|seconds| if seconds < 1.0 { 0.0 } else { 40.0 });
    let seen = held.iter().filter(|bright| **bright > 0.0).count() as f64 * step;
    assert!((0.4..1.0).contains(&seen), "{seen} s");
    assert!(held.iter().copied().fold(0.0, f32::max) > 0.9);
    // It rises once and falls once.
    let turns = (held.windows(3))
        .filter(|three| three[1] > three[0] && three[1] >= three[2])
        .count();
    assert_eq!(turns, 1);
    // In the light from the start there is no way to know when it began.
    assert!(run(&|_| 40.0).iter().all(|bright| *bright == 0.0));
    // Light that trembles around the limit does not flicker.
    let trembling = run(&|seconds| {
        1.0 + 0.5 * (seconds * 40.0).sin() as f32 - 1.0 / (1.0 + 9.0 * seconds as f32)
    });
    let starts = (trembling.windows(2)).filter(|two| two[0] == 0.0 && two[1] > 0.0);
    assert!(starts.count() <= 1);
}

#[test]
fn a_mods_own_ship_reads_with_its_lighter_version_and_a_broken_one_says_why() {
    use kjk_game::model_glb::{GlbMesh, write_glb};
    use kjk_game::sky_file::ship_model::ShipModel;
    let mesh = |name: &str, extras: serde_json::Value| GlbMesh {
        name: name.into(),
        material: "My_Ship|".into(),
        extras,
        positions: vec![[0.0, 8.0, 0.0], [-3.0, -7.0, 0.0], [3.0, -7.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.5, 0.5]; 3],
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        rise_m: Vec::new(),
    };
    let none = serde_json::json!({});
    let far = serde_json::json!({ "far": true });
    let file = write_glb(
        &[mesh("hull", none.clone()), mesh("small", far.clone())],
        none.clone(),
    );
    let ship = ShipModel::read(&file).unwrap();
    assert_eq!((ship.near.len(), ship.far.len()), (1, 1));
    // The nose stays +Y.
    assert_eq!(ship.near[0].positions[0], [0.0, 8.0, 0.0]);
    assert!(ship.textures().all(|name| name == "my_ship"));

    let only_far = ShipModel::read(&write_glb(&[mesh("small", far)], none)).unwrap_err();
    assert!(only_far.contains("without `far`"), "{only_far}");
    assert!(ShipModel::read(b"not a model").is_err());
}
