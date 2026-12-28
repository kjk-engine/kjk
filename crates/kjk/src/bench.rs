//! `kjk bench`: the frame rate of fixed scenes, measured the same way each
//! time. Each scene is a `kjk play` (or `kjk --load`) in a window of a fixed
//! size with v-sync off, its settings from a preset, standing still where
//! it arrives (or a fixed script); after a warm-up its dumps every few
//! seconds give the frames' times (`console`'s vitals), and the mean frame
//! time comes from the frames counted between the first and last dump, so
//! an older `kjk` (`--exe`, a release's) is measured alike. The run folders
//! are deleted once read; each scene's last frame is kept as a picture
//! beside the results, to see that what is drawn did not change.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::scenes::Report;

macro_rules! eight_foes {
    () => {
        concat!(
            "arena spawn g_darkjedi01; arena spawn g_darkjedi03; arena spawn g_sithtroop01; ",
            "arena spawn g_sithtroop05; arena spawn g_darkjedi01; arena spawn g_sithtroop01; ",
            "arena spawn g_mandalor01; arena spawn g_sithtroop05; ",
        )
    };
}

macro_rules! forty_foes {
    () => {
        concat!(eight_foes!(), eight_foes!(), eight_foes!(), eight_foes!(), eight_foes!())
    };
}

/// Ten of TSL's robed Sith, men and women in turn.
macro_rules! ten_robed_foes {
    () => {
        concat!(
            "arena spawn g_dark_jed01m001; arena spawn g_dark_jed01f001; ",
            "arena spawn g_dark_jed01m001; arena spawn g_dark_jed01f001; ",
            "arena spawn g_dark_jed01m001; arena spawn g_dark_jed01f001; ",
            "arena spawn g_dark_jed01m001; arena spawn g_dark_jed01f001; ",
            "arena spawn g_dark_jed01m001; arena spawn g_dark_jed01f001; ",
        )
    };
}

/// One round of the acrobat's moves, about 15 s of game time: a run, a
/// forward flip, a cartwheel to the right, a back flip, a run into a roll
/// and two turns on the spot.
macro_rules! acrobat_round {
    () => {
        "800ms w; 600ms w jump; 2s; 150ms d jump attack; 2.4s; 600ms s jump; 2s; 900ms w; 300ms w crouch; 2s; 1.2s turn 720 w; 1s; "
    };
}

/// The frames waited let the orders reach the sim before the world runs on,
/// so they all land on tick 401.
macro_rules! held_fight {
    ($camera:literal) => {
        concat!("tick 400; arena god; ", forty_foes!(), $camera, "; wait 10f; tick run")
    };
}

macro_rules! held_area_fight {
    ($at:literal, $camera:literal) => {
        concat!("tick 125; arena god; wait 10f; tick ", $at, "; ", $camera, "; tick run")
    };
}

/// How the game is started for the robed acrobat of `robe_acrobatics` and
/// `robe_solo`: the Trayus Academy, a robed player seen from the side, and
/// five rounds of the acrobat's moves.
const ACROBAT: &[&str] = &[
    "play",
    "--stage",
    "arena@903mal",
    "--class",
    "jedi",
    "--body",
    "pmbim",
    "--head",
    "pmha01",
    "--camera",
    "side",
    "--moves",
    concat!(
        "300ms attack; 1s; ",
        acrobat_round!(),
        acrobat_round!(),
        acrobat_round!(),
        acrobat_round!(),
        acrobat_round!(),
    ),
];

/// A scene: its name, how the game is started, and the commands run once
/// the world is up, before the warm-up.
pub struct Scene {
    pub name: &'static str,
    pub why: &'static str,
    pub args: &'static [&'static str],
    pub setup: &'static str,
    pub held_out: bool,
}

/// The scenes, from the testers' reports and the systems each stresses
/// (the saves are the chain's, copied to a folder of the bench's own).
///
/// An arena's foes are called in after its arrival cutscene ends, which
/// takes about 20 seconds from the world's arrival.
pub const SCENES: &[Scene] = &[
    Scene {
        name: "main_menu",
        why: "K1's main menu: Malak in smoke and mist, drawn into a view of its own",
        args: &[],
        setup: "",
        held_out: false,
    },
    Scene {
        name: "peragus_hangar",
        why: "TSL 106per: shadows, see-through windows",
        args: &["--load", "tsl-13"],
        setup: "",
        held_out: false,
    },
    Scene {
        name: "dune_sea",
        why: "K1 tat_m18aa: open terrain, far draw, placeables",
        args: &["play", "--stage", "tat_m18aa"],
        setup: "",
        held_out: false,
    },
    Scene {
        name: "star_map_cave",
        why: "K1 tat_m18ac: the krayt dragon's cave, by the Star Map",
        args: &["play", "--stage", "tat_m18ac", "--arrive", "tat_ambush_spawns"],
        setup: "",
        held_out: false,
    },
    Scene {
        name: "undercity",
        why: "K1 tar_m04aa: many NPCs",
        args: &["play", "--stage", "tar_m04aa"],
        setup: "",
        held_out: false,
    },
    Scene {
        name: "cantina",
        why: "K1 tar_m03ae: crowd and lights",
        args: &["play", "--stage", "tar_m03ae"],
        setup: "",
        held_out: false,
    },
    Scene {
        name: "endar_spire",
        why: "K1 end_m01aa: small interiors",
        args: &["play", "--stage", "end_m01aa"],
        setup: "",
        held_out: false,
    },
    Scene {
        name: "harbinger",
        why: "TSL 151har: corridors, wall lights",
        args: &["--load", "tsl-16"],
        setup: "",
        held_out: false,
    },
    Scene {
        name: "arena_fight",
        why: "arena@end_m01ab, 8 foes: combat lights, blades, particles",
        args: &["play", "--stage", "arena@end_m01ab"],
        setup: concat!("wait 20s; arena god; ", eight_foes!(), "wait 3s"),
        held_out: false,
    },
    Scene {
        name: "dantooine",
        why: "K1 danm14aa: grass, open sky",
        args: &["play", "--stage", "danm14aa"],
        setup: "",
        held_out: false,
    },
    // Not run unless named (`--scenes`): areas a profile-guided build was
    // not trained on, to check its gain holds beyond the scenes above.
    Scene {
        name: "telos",
        why: "TSL 201tel, held out: Citadel Station",
        args: &["--load", "tsl-15"],
        setup: "",
        held_out: true,
    },
    Scene {
        name: "harbinger_hall",
        why: "TSL 152har, held out: a hall of wall lamps, for the fitted lights",
        args: &["play", "--stage", "152har"],
        setup: "camera 22.2 38.5 1.2 90 0 60",
        held_out: true,
    },
    Scene {
        name: "harbinger_medbay",
        why: "TSL 152har, held out: the medical bay's tanks, for the fitted lights",
        args: &["play", "--stage", "152har"],
        setup: "camera 26 -27 1.0 180 -5 70",
        held_out: true,
    },
    Scene {
        name: "spire_hall",
        why: "K1 end_m01aa, held out: a hall of strip lamps under windows, for the fitted lights",
        args: &["play", "--stage", "end_m01aa", "--walk"],
        setup: "camera 12.8 89.1 0.3 -180 0 80",
        held_out: true,
    },
    Scene {
        name: "spire_bridge",
        why: "K1 end_m01aa, held out: the bridge's screens and lamps, for the fitted lights",
        args: &["play", "--stage", "end_m01aa", "--walk"],
        setup: "camera 26.7 148.2 1.6 -11.5 -16 80",
        held_out: true,
    },
    Scene {
        name: "kashyyyk",
        why: "K1 kas_m22aa, held out: the Great Walkway",
        args: &["play", "--stage", "kas_m22aa"],
        setup: "",
        held_out: true,
    },
    Scene {
        name: "upper_city",
        why: "K1 tar_m02af: the first open hub",
        args: &["play", "--stage", "tar_m02af"],
        setup: "",
        held_out: false,
    },
    // The lighting plan's scenes (docs/LIGHTING-PLAN.md) also run only
    // when named. The plan measures them together with `peragus_hangar`.
    Scene {
        name: "ebon_hawk",
        why: "TSL 003ebo, lighting: lamps and characters, no fog",
        args: &["--load", "tsl-14"],
        setup: "",
        held_out: true,
    },
    Scene {
        name: "dark_fight",
        why: "arena@lev_m40ac, 8 foes, lighting: fight lights in a dark hall",
        args: &["play", "--stage", "arena@lev_m40ac"],
        setup: concat!("wait 20s; arena god; ", eight_foes!(), "wait 3s"),
        held_out: true,
    },
    Scene {
        name: "rakata_fight",
        why: "K1 arena@unk_m44aa, 8 foes: lightsaber combat in Rakata Temple (Discord RT report)",
        args: &["play", "--stage", "arena@unk_m44aa", "--class", "jedi"],
        setup: concat!("wait 20s; arena god; ", eight_foes!(), "wait 3s"),
        held_out: false,
    },
    Scene {
        name: "crowd_brawl",
        why: "TSL arena@304nar, held out: Jekk'Jekk Tarr's 82 characters and 40 foes, seen from above",
        args: &[
            "play",
            "--stage",
            "arena@304nar",
            "--class",
            "jedi",
            "--at=-45,58,-0.9,180",
            "--hostile",
            "GandThug",
            "--hostile",
            "TranThug",
            "--hostile",
            "WeeqThug",
            "--hostile",
            "AquaThug",
        ],
        setup: held_fight!("camera -45 30 25 90 -45 60"),
        held_out: true,
    },
    Scene {
        name: "refugee_brawl",
        why: "TSL arena@302nar, held out: the Refugee Quad's 67 characters and 40 foes",
        args: &["play", "--stage", "arena@302nar", "--class", "jedi"],
        setup: held_fight!("camera -50 182 21 349 -28 60"),
        held_out: true,
    },
    Scene {
        name: "anchorhead_brawl",
        why: "K1 arena@tat_m17aa, held out: Anchorhead's 41 characters and 40 foes",
        args: &["play", "--stage", "arena@tat_m17aa", "--class", "jedi"],
        setup: held_fight!("camera 75 160 14 -40 -30 60"),
        held_out: true,
    },
    Scene {
        name: "trayus_academy",
        why: "TSL arena@903mal, held out: 70 Sith, seen from above",
        args: &["play", "--stage", "arena@903mal", "--class", "jedi"],
        setup: held_area_fight!(500, "camera 0 -40 45 90 -50 60"),
        held_out: true,
    },
    Scene {
        name: "robe_acrobatics",
        why: "TSL arena@903mal, held out: a robed player (pmbim) flipping, cartwheeling and rolling among 70 Sith and 40 added robed Sith",
        args: ACROBAT,
        setup: concat!(
            "tick 125; arena god; ",
            ten_robed_foes!(),
            ten_robed_foes!(),
            ten_robed_foes!(),
            ten_robed_foes!(),
            "wait 10f; tick run"
        ),
        held_out: true,
    },
    Scene {
        name: "robe_solo",
        why: "TSL arena@903mal, held out: the robed player of robe_acrobatics among 70 Sith and 4 added robed Sith, about as many robes as play alone shows",
        args: ACROBAT,
        setup: concat!(
            "tick 125; arena god; ",
            "arena spawn g_dark_jed01m001; arena spawn g_dark_jed01f001; ",
            "arena spawn g_dark_jed01m001; arena spawn g_dark_jed01f001; ",
            "wait 10f; tick run"
        ),
        held_out: true,
    },
    Scene {
        name: "proving_grounds",
        why: "TSL arena@906mal, held out: 59 foes at the entry",
        args: &["play", "--stage", "arena@906mal", "--class", "jedi"],
        setup: held_area_fight!(1000, "camera 33 -67 6 30 -10 60"),
        held_out: true,
    },
    Scene {
        name: "upper_cantina",
        why: "K1 tar_m02ae, held out: 41 in the Upper City Cantina, seen from above",
        args: &["play", "--stage", "tar_m02ae"],
        setup: "wait 4s; camera 108 95 18 90 -50 60",
        held_out: true,
    },
    Scene {
        name: "peragus_shields",
        why: "TSL 102per --walk, held out: fixed quiet camera facing the Peragus force fields (isolates fixed GPU/RT cost from crowd scaling)",
        args: &["play", "--stage", "102per", "--walk"],
        setup: "wait 3s; camera -33.6 48.1 2.0 0 10 90",
        held_out: true,
    },
    // The scenes of the drawing targets in space (`TARGETS`). They run when they are named, and
    // with a preset of a target.
    Scene {
        name: "space_fleet",
        why: "64 ships, a station 5 km away and a planet, seen from the cockpit of one of them",
        args: &["play", "--stage", "fleet:grand_ammar@2"],
        setup: "seat pilot; wait 1s; seat camera cockpit; ui look to 0 0",
        held_out: true,
    },
    Scene {
        name: "space_fleet_outside",
        why: "the same from behind the ship, where all 64 ships are in the picture",
        args: &["play", "--stage", "fleet:grand_ammar@2"],
        setup: "camera -120 0 30 0 -3 70",
        held_out: true,
    },
];

/// What a kind of computer has to reach in a scene of [`SPACE_SCENES`]. Each has a preset of its
/// own with the settings and the size of the picture that such a computer uses. docs/VEHICLES.md
/// has the same table ("Drawing targets").
struct Target {
    preset: &'static str,
    /// The value of `KJK_STREAM_TIER`.
    tier: &'static str,
    /// Frames in a second.
    fps: f64,
    /// The time of the graphics card for one frame.
    gpu_ms: f64,
    /// Draw calls in one frame.
    draws: f64,
    /// Video memory that the game holds.
    video_mb: f64,
}

const TARGETS: &[Target] = &[
    Target {
        preset: "space-potato",
        tier: "potato",
        fps: 40.0,
        gpu_ms: 22.0,
        draws: 1_500.0,
        video_mb: 1_536.0,
    },
    Target {
        preset: "space-standard",
        tier: "standard",
        fps: 60.0,
        gpu_ms: 14.0,
        draws: 3_000.0,
        video_mb: 3_072.0,
    },
    Target {
        preset: "space-high",
        tier: "high",
        fps: 120.0,
        gpu_ms: 7.0,
        draws: 6_000.0,
        video_mb: 5_120.0,
    },
];

/// The scenes that a preset of [`TARGETS`] runs when none is named.
const SPACE_SCENES: [&str; 2] = ["space_fleet", "space_fleet_outside"];

impl Target {
    fn of(preset: &str) -> Option<&'static Target> {
        TARGETS.iter().find(|target| target.preset == preset)
    }

    /// Compares what a scene measured with the target. A run without a window keeps to 60 frames in
    /// a second, so its frame rate says nothing.
    fn judge(&self, scene: &str, measured: &Measured, headless: bool, report: &mut Report) {
        if !headless {
            let fps = 1_000.0 / measured.mean_ms();
            report.check(
                fps >= self.fps,
                format!("{scene}: {fps:.1} frames in a second, and {} are wanted", self.fps),
            );
        }
        let limits = [
            (measured.gpu_spans(), self.gpu_ms, "ms of the graphics card for a frame"),
            (measured.draw_calls(), self.draws, "draw calls in a frame"),
            (measured.video_mb(), self.video_mb, "MB of video memory"),
        ];
        for (found, most, what) in limits {
            let is_right = found.is_some_and(|found| found <= most);
            let found = found.map_or("unknown".to_string(), |found| format!("{found:.1}"));
            report.check(is_right, format!("{scene}: {found} {what}, at most {most}"));
        }
    }
}

/// The settings a preset puts over the defaults (`settings.rs` keys).
fn preset(name: &str) -> Option<Value> {
    let common = json!({
        "display.mode": "window",
        "display.size": "1920x1080",
        "display.vsync": "false",
        "display.revision": "1",
        "game.autosave": "false",
        "feedback.tutorials": "false",
    });
    let extra = match name {
        "default" => json!({}),
        "low" => json!({
            "display.msaa": "1",
            "display.shadows": "off",
        }),
        "high" => json!({
            "display.msaa": "4",
            "display.shadows": "high",
        }),
        // The shadow settings alone, over MSAA 4. The lighting plan measures
        // each of its steps against these three.
        "shadows-off" => json!({
            "display.msaa": "4",
            "display.shadows": "off",
        }),
        "shadows-hard" => json!({
            "display.msaa": "4",
            "display.shadows": "low",
        }),
        "shadows-soft" => json!({
            "display.msaa": "4",
            "display.shadows": "high",
        }),
        // Shadows at Ultra, and at High for comparison, both over TAA, as
        // Ultra needs TAA or DLSS. On a card without ray queries Ultra
        // draws as High does.
        "shadows-ultra" => json!({
            "display.msaa": "taa",
            "display.shadows": "ultra",
        }),
        "shadows-high-taa" => json!({
            "display.msaa": "taa",
            "display.shadows": "high",
        }),
        // The Lighting setting alone, over MSAA 4 and Shadows at High. The
        // two pictures are compared with `kjk compare-pictures`.
        "classic" => json!({
            "display.msaa": "4",
            "display.shadows": "high",
            "display.lighting": "classic",
        }),
        "enhanced" => json!({
            "display.msaa": "4",
            "display.shadows": "high",
            "display.lighting": "enhanced",
        }),
        // The Effects Quality setting alone, over MSAA 4 and Shadows at
        // High. The two pictures are compared with `kjk compare-pictures`.
        "effects-high" => json!({
            "display.msaa": "4",
            "display.shadows": "high",
            "display.effects": "high",
        }),
        "effects-low" => json!({
            "display.msaa": "4",
            "display.shadows": "high",
            "display.effects": "low",
        }),
        // The Ambient Occlusion setting alone, over TAA, Enhanced lighting
        // and Shadows at High, as it needs TAA and Enhanced lighting. The
        // two pictures are compared with `kjk compare-pictures`.
        "ao-off" => json!({
            "display.msaa": "taa",
            "display.shadows": "high",
            "display.lighting": "enhanced",
            "display.ambient_occlusion": "off",
        }),
        "ao-on" => json!({
            "display.msaa": "taa",
            "display.shadows": "high",
            "display.lighting": "enhanced",
            "display.ambient_occlusion": "on",
        }),
        // The Cloth Physics setting alone (`game::loose_parts::ClothPhysics`).
        // The robe_acrobatics scene weighs it.
        "cloth-off" => json!({ "display.cloth": "off" }),
        "cloth-low" => json!({ "display.cloth": "low" }),
        "cloth-medium" => json!({ "display.cloth": "medium" }),
        "cloth-high" => json!({ "display.cloth": "high" }),
        // The anti-aliasing setting alone: TAA at the window's size, kjk's
        // upscaler at its four sizes, and DLSS at a half of the side where
        // the build and the card have it. The lighting plan's step 6a
        // compares the opaque pass's time at each size.
        "taa" => json!({ "display.msaa": "taa" }),
        "taa-quality" => json!({ "display.msaa": "taa_quality" }),
        "taa-balanced" => json!({ "display.msaa": "taa_balanced" }),
        "taa-performance" => json!({ "display.msaa": "taa_performance" }),
        "taa-ultra-performance" => json!({ "display.msaa": "taa_ultra_performance" }),
        "dlss-performance" => json!({ "display.msaa": "dlss_performance" }),
        // TAA with the Sharpening setting off, to compare with `taa`, where
        // it is at Medium.
        "taa-sharpen-off" => json!({
            "display.msaa": "taa",
            "display.sharpening": "0",
        }),
        // Paired RT presets matching the Rakata Temple reports (FSR 3.1 Quality,
        // Baked lighting, Ultra vs High shadows, RT GI and RT reflections isolated).
        "rt-control" => json!({
            "display.msaa": "fsr_quality",
            "display.lighting": "baked",
            "display.shadows": "high",
            "display.rt_direct": "off",
            "display.rt_gi": "false",
            "display.rt_reflections": "false",
            "display.ssr": "full",
            "display.volumetrics": "high",
            "display.ambient_occlusion": "high",
            "display.contact_shadows": "true",
            "display.pbr": "true",
        }),
        "rt-shadows" => json!({
            "display.msaa": "fsr_quality",
            "display.lighting": "baked",
            "display.shadows": "ultra",
            "display.rt_direct": "auto",
            "display.rt_gi": "false",
            "display.rt_reflections": "false",
            "display.ssr": "full",
            "display.volumetrics": "high",
            "display.ambient_occlusion": "high",
            "display.contact_shadows": "true",
            "display.pbr": "true",
        }),
        "rt-gi" => json!({
            "display.msaa": "fsr_quality",
            "display.lighting": "baked",
            "display.shadows": "ultra",
            "display.rt_direct": "auto",
            "display.rt_gi": "true",
            "display.rt_reflections": "false",
            "display.ssr": "full",
            "display.volumetrics": "high",
            "display.ambient_occlusion": "high",
            "display.contact_shadows": "true",
            "display.pbr": "true",
        }),
        "rt-full" => json!({
            "display.msaa": "fsr_quality",
            "display.lighting": "baked",
            "display.shadows": "ultra",
            "display.rt_direct": "auto",
            "display.rt_gi": "true",
            "display.rt_reflections": "true",
            "display.ssr": "full",
            "display.volumetrics": "high",
            "display.ambient_occlusion": "high",
            "display.contact_shadows": "true",
            "display.pbr": "true",
        }),
        "rt-full-half-ssr" => json!({
            "display.msaa": "fsr_quality",
            "display.lighting": "baked",
            "display.shadows": "ultra",
            "display.rt_direct": "auto",
            "display.rt_gi": "true",
            "display.rt_reflections": "true",
            "display.ssr": "half",
            "display.volumetrics": "high",
            "display.ambient_occlusion": "high",
            "display.contact_shadows": "true",
            "display.pbr": "true",
        }),
        "rt-native-1080p" => json!({
            "display.size": "1920x1080",
            "display.msaa": "fsr_native",
            "display.lighting": "baked",
            "display.shadows": "ultra",
            "display.rt_direct": "auto",
            "display.rt_gi": "true",
            "display.rt_reflections": "true",
            "display.ssr": "full",
            "display.volumetrics": "high",
            "display.ambient_occlusion": "high",
            "display.contact_shadows": "true",
            "display.pbr": "true",
        }),
        "rt-native-1440p" => json!({
            "display.size": "2560x1440",
            "display.msaa": "fsr_native",
            "display.lighting": "baked",
            "display.shadows": "ultra",
            "display.rt_direct": "auto",
            "display.rt_gi": "true",
            "display.rt_reflections": "true",
            "display.ssr": "full",
            "display.volumetrics": "high",
            "display.ambient_occlusion": "high",
            "display.contact_shadows": "true",
            "display.pbr": "true",
        }),
        "rt-native-4k" => json!({
            "display.size": "3840x2160",
            "display.msaa": "fsr_native",
            "display.lighting": "baked",
            "display.shadows": "ultra",
            "display.rt_direct": "auto",
            "display.rt_gi": "true",
            "display.rt_reflections": "true",
            "display.ssr": "full",
            "display.volumetrics": "high",
            "display.ambient_occlusion": "high",
            "display.contact_shadows": "true",
            "display.pbr": "true",
        }),
        // Steam Deck 1280x800 profiles: in-game Ultra (`rt_direct=auto`) and
        // true max (`rt_direct=all`), with every visual option pinned explicitly.
        // The three computers of the drawing targets in space (`TARGETS`).
        "space-potato" => json!({
            "display.size": "1280x800",
            "display.msaa": "taa_quality",
            "display.shadows": "low",
            "display.pbr": "false",
            "display.contact_shadows": "false",
            "display.ambient_occlusion": "off",
            "display.rt_direct": "off",
            "display.rt_gi": "false",
            "display.rt_reflections": "false",
            "display.ssr": "off",
            "display.volumetrics": "off",
            "display.soft_particles": "false",
            "display.effects": "low",
        }),
        "space-standard" => json!({
            "display.size": "1920x1080",
            "display.msaa": "taa",
            "display.shadows": "high",
            "display.pbr": "true",
            "display.contact_shadows": "true",
            "display.ambient_occlusion": "medium",
            "display.rt_direct": "off",
            "display.rt_gi": "false",
            "display.rt_reflections": "false",
            "display.ssr": "off",
            "display.volumetrics": "low",
            "display.effects": "high",
        }),
        "space-high" => json!({
            "display.size": "2560x1440",
            "display.msaa": "taa",
            "display.shadows": "high",
            "display.pbr": "true",
            "display.contact_shadows": "true",
            "display.ambient_occlusion": "high",
            "display.rt_direct": "off",
            "display.rt_gi": "false",
            "display.rt_reflections": "false",
            "display.ssr": "full",
            "display.volumetrics": "high",
            "display.effects": "high",
        }),
        "deck-ultra" => deck_preset("fsr_native", "auto"),
        "deck-max" => deck_preset("fsr_native", "all"),
        "deck-max-taa" => deck_preset("taa", "all"),
        _ => return None,
    };
    let mut all = common.as_object().cloned().unwrap_or_else(serde_json::Map::new);
    all.extend(extra.as_object().cloned().unwrap_or_else(serde_json::Map::new));
    Some(Value::Object(all))
}

fn deck_preset(msaa: &str, rt_direct: &str) -> Value {
    json!({
        "display.size": "1280x800",
        "display.msaa": msaa,
        "display.lighting": "enhanced",
        "display.bloom": "1.00",
        "display.pbr": "true",
        "display.shadows": "ultra",
        "display.contact_shadows": "true",
        "display.ambient_occlusion": "high",
        "display.rt_direct": rt_direct,
        "display.rt_gi": "true",
        "display.rt_reflections": "true",
        "display.water": "enhanced",
        "display.ssr": "full",
        "display.volumetrics": "high",
        "display.soft_particles": "true",
        "display.effects": "high",
        "display.cloth": "high",
        "display.grass": "true",
        "display.anisotropy": "16",
        "display.frame_gen": "off",
        "display.low_latency": "off",
        "display.sharpening": "0.35",
    })
}

/// What one scene measured.
struct Measured {
    frames: u64,
    seconds: f64,
    windows: Vec<Value>,
    pose: Option<PoseMeans>,
    /// The danglymesh sway (`game::dangly`), from a build that times it.
    dangly: Option<Value>,
    /// The robe and cape solver (`game::loose_parts`), from a build that
    /// has it.
    loose: Option<Value>,
    ticks: Option<[u64; 2]>,
    sim: Option<Value>,
    depth_prepass: Option<Value>,
    /// Pipelines compiled after the warm-up while it measured (`None`
    /// from a build that does not count them).
    late_pipelines: Option<u64>,
    /// The log's line for each pipeline compiled after the warm-up in the
    /// whole run, since the bench deletes the run's folder and its log.
    /// They include the pipelines compiled before the bench measured.
    late_lines: Vec<String>,
    /// Frame-generation telemetry (`DumpFacts["frame_gen"]`) from the last dump.
    frame_gen: Option<Value>,
    /// Low-latency telemetry (`DumpFacts["latency"]`) from the last dump.
    latency: Option<Value>,
}

#[derive(Clone, Copy)]
struct PoseMeans {
    ms: f64,
    posed: f64,
}

impl Measured {
    fn mean_ms(&self) -> f64 {
        self.seconds * 1000.0 / self.frames.max(1) as f64
    }

    /// The windows' `key` (`frame_ms`, `main_ms`, …) `stat`, averaged.
    fn average(&self, key: &str, stat: &str) -> Option<f64> {
        let values: Vec<f64> = self
            .windows
            .iter()
            .filter_map(|window| window[key][stat].as_f64())
            .collect();
        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
    }

    /// Each GPU pass's mean per frame (`vitals.gpu`, `--gpu`), averaged
    /// over the windows. `group` is `ms` or `fragments`.
    fn gpu(&self, group: &str) -> serde_json::Map<String, Value> {
        let mut passes: Vec<String> = self
            .windows
            .iter()
            .filter_map(|window| window["gpu"][group].as_object())
            .flat_map(|passes| passes.keys().cloned())
            .collect();
        passes.sort();
        passes.dedup();
        passes
            .into_iter()
            .filter_map(|pass| {
                let values: Vec<f64> = self
                    .windows
                    .iter()
                    .filter_map(|window| window["gpu"][group][&pass]["mean"].as_f64())
                    .collect();
                (!values.is_empty())
                    .then(|| (pass, json!(values.iter().sum::<f64>() / values.len() as f64)))
            })
            .collect()
    }

    /// The draw calls of a frame, with those of the shadows.
    fn draw_calls(&self) -> Option<f64> {
        let passes = ["mask_draws", "prepass_draws", "transparent_draws"];
        let others = passes.map(|pass| self.average(pass, "mean").unwrap_or(0.0));
        let shadows = self.tiles().and_then(|tiles| tiles["calls"].as_f64());
        let opaque = self.average("opaque_draws", "mean")?;
        Some(opaque + others.iter().sum::<f64>() + shadows.unwrap_or(0.0))
    }

    /// The most video memory that the game held at the end of a window, in MB.
    fn video_mb(&self) -> Option<f64> {
        let held = |window: &Value| window["gpu_memory"]["allocated_mb"].as_f64();
        self.windows.iter().filter_map(held).reduce(f64::max)
    }

    /// The GPU ms of every top-level pass timed, added up per frame.
    fn gpu_spans(&self) -> Option<f64> {
        let values: Vec<f64> = self
            .windows
            .iter()
            .filter_map(|window| window["gpu"]["spans_ms"]["mean"].as_f64())
            .collect();
        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
    }

    /// The shadow tiles' facts (`game_render::shadow_tiles`), each number
    /// averaged over the windows. `cpu_us` holds each step's CPU time.
    fn tiles(&self) -> Option<Value> {
        let averaged = |path: &[&str]| -> Option<f64> {
            let values: Vec<f64> = self
                .windows
                .iter()
                .filter_map(|window| {
                    let mut value = &window["shadow_tiles"];
                    for key in path {
                        value = &value[*key];
                    }
                    value.as_f64()
                })
                .collect();
            (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
        };
        averaged(&["draws"])?;
        let mut cpu = serde_json::Map::new();
        for step in ["gather", "extract", "prepare", "draw"] {
            cpu.insert(step.into(), json!(averaged(&["cpu_us", step])));
        }
        let summed = |key: &str| -> f64 {
            self.windows
                .iter()
                .filter_map(|window| window["shadow_tiles"][key].as_f64())
                .sum()
        };
        Some(json!({
            "tiles": averaged(&["tiles"]),
            "draws": averaged(&["draws"]),
            "calls": averaged(&["calls"]),
            "remade": summed("remade"),
            "kept_redraws": averaged(&["kept_redraws"]),
            "cpu_us": cpu,
        }))
    }

    /// The ray-tracing acceleration structure counters (`game_render::ray_structures`),
    /// summarized across the measurement windows.
    fn ray_structures(&self) -> Option<Value> {
        let last = self
            .windows
            .iter()
            .rev()
            .find_map(|window| window["ray_structures"].as_object())?;
        let mean = |key: &str| -> Option<f64> {
            let values: Vec<f64> = self
                .windows
                .iter()
                .filter_map(|window| window["ray_structures"][key].as_f64())
                .collect();
            (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
        };
        let sum = |key: &str| -> u64 {
            self.windows
                .iter()
                .filter_map(|window| window["ray_structures"][key].as_u64())
                .sum()
        };
        let max_u64 = |key: &str| -> u64 {
            self.windows
                .iter()
                .filter_map(|window| window["ray_structures"][key].as_u64())
                .max()
                .unwrap_or(0)
        };
        let frames = sum("frames");
        let build_cpu_us = sum("build_cpu_us");
        Some(json!({
            "traced": last.get("traced").and_then(Value::as_bool).unwrap_or(false),
            "instances": mean("instances"),
            "dependencies": mean("dependencies"),
            "character_structures": mean("character_structures"),
            "still_structures": mean("still_structures"),
            "triangles": mean("triangles"),
            "character_triangles": mean("character_triangles"),
            "props_apart": mean("props_apart"),
            "doors_apart": mean("doors_apart"),
            "rigid_meshes": mean("rigid_meshes"),
            "prop_builds": last.get("prop_builds").and_then(Value::as_u64).unwrap_or(0),
            "door_builds": last.get("door_builds").and_then(Value::as_u64).unwrap_or(0),
            "room_builds": last.get("room_builds").and_then(Value::as_u64).unwrap_or(0),
            "frames": frames,
            "character_builds": sum("character_builds"),
            "blas_created": sum("blas_created"),
            "blas_dropped": sum("blas_dropped"),
            "build_cpu_mean_us": (frames > 0).then(|| build_cpu_us as f64 / frames as f64),
            "build_cpu_max_us": max_u64("build_cpu_max_us"),
        }))
    }

    fn worst(&self, key: &str, stat: &str) -> Option<f64> {
        self.windows
            .iter()
            .filter_map(|window| window[key][stat].as_f64())
            .reduce(f64::max)
    }
}

pub struct BenchOptions {
    pub exe: Option<PathBuf>,
    pub preset: String,
    pub scenes: Vec<String>,
    pub warmup: u32,
    pub seconds: u32,
    pub window: u32,
    pub label: String,
    pub out: Option<PathBuf>,
    pub trace: bool,
    pub gpu: bool,
    /// `WIDTHxHEIGHT` in place of the presets' size.
    pub size: Option<String>,
    pub headless: bool,
}

fn script(scene: &Scene, options: &BenchOptions) -> String {
    // A scene with no arguments is the main menu, which has no world to
    // wait for: its warm-up covers its view's loading.
    let mut commands: Vec<String> = (!scene.args.is_empty())
        .then(|| "wait world".to_string())
        .into_iter()
        .collect();
    if !scene.setup.is_empty() {
        commands.push(scene.setup.to_string());
    }
    commands.push(format!("wait {}s", options.warmup));
    let windows = (options.seconds / options.window.max(1)).max(1);
    commands.push("dump bench-0".into());
    for window in 1..=windows {
        commands.push(format!("wait {}s", options.window.max(1)));
        commands.push(format!("dump bench-{window}"));
    }
    commands.push("screenshot bench".into());
    commands.push("quit".into());
    commands.join("; ")
}

/// The saves the scenes load, copied from the player's saves folder to
/// the bench's own (`--load` never touches the player's).
fn saves_folder(root: &Path) -> Result<PathBuf, String> {
    let theirs = saves::folder(|key| std::env::var(key).ok()).ok_or("no saves folder")?;
    let ours = root.join("saves");
    for scene in SCENES {
        if let ["--load", id] = scene.args {
            let from = theirs.join(id);
            let to = ours.join(id);
            if to.is_dir() || !from.is_dir() {
                continue;
            }
            std::fs::create_dir_all(&to).map_err(|error| error.to_string())?;
            for entry in std::fs::read_dir(&from).map_err(|error| error.to_string())? {
                let entry = entry.map_err(|error| error.to_string())?;
                if entry.path().is_file() {
                    std::fs::copy(entry.path(), to.join(entry.file_name()))
                        .map_err(|error| error.to_string())?;
                }
            }
        }
    }
    Ok(ours)
}

/// Runs the game with what `command` says until it ends, or until `limit` is over. The folder of
/// the run, and how the game ended. That is nothing when it had to be stopped.
pub(crate) fn run_game(
    command: &mut Command,
    limit: Duration,
) -> Result<(PathBuf, Option<ExitStatus>), String> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let started = Instant::now();
    // Both pipes read on threads, so a full one never stalls the game.
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let mut stderr = child.stderr.take().ok_or("no stderr")?;
    let out = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stdout, &mut text);
        text
    });
    let err = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut text);
        text
    });
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break Some(status);
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let mut text = out.join().unwrap_or_else(|_| String::new());
    text.push_str(&err.join().unwrap_or_else(|_| String::new()));
    let folder = text
        .lines()
        .find_map(|line| line.strip_prefix("run folder: "))
        .map(|folder| PathBuf::from(folder.trim()))
        .ok_or_else(|| format!("named no run folder (exit {status:?})"))?;
    Ok((folder, status))
}

fn run_scene(
    scene: &Scene,
    options: &BenchOptions,
    exe: &Path,
    settings: &Path,
    saves: &Path,
    pictures: &Path,
) -> Result<Measured, String> {
    let commands = script(scene, options);
    let mut command = Command::new(exe);
    command
        .args(scene.args)
        .args(options.headless.then_some("--headless"))
        // A headless run's frame takes its size from `--size`, a window's
        // from the settings.
        .args(
            options
                .size
                .as_deref()
                .filter(|_| options.headless)
                .map(|size| ["--size", size])
                .into_iter()
                .flatten(),
        )
        .args(["--cmds", &commands])
        .env("KJK_SETTINGS", settings)
        .env("KJK_SAVES", saves)
        .env("KJK_MUTE", "1")
        .env("KJK_MOVIES", "0")
        .env("KJK_UNCAPPED", "1");
    if options.trace {
        command.env("KJK_PERF", "1");
    }
    if options.gpu {
        command.env("KJK_GPU_TIMES", "1");
    }
    if let Some(target) = Target::of(&options.preset) {
        command.env("KJK_STREAM_TIER", target.tier);
    }
    let limit = Duration::from_secs(u64::from(options.warmup + options.seconds) + 240);
    let (folder, status) = run_game(&mut command, limit)?;
    let read = |name: &str| -> Option<Value> {
        let bytes = std::fs::read(folder.join(format!("{name}.json"))).ok()?;
        serde_json::from_slice(&bytes).ok()
    };
    let mut dumps = Vec::new();
    for index in 0.. {
        match read(&format!("bench-{index}")) {
            Some(dump) => dumps.push(dump),
            None => break,
        }
    }
    let picture = folder.join("bench.png");
    if picture.is_file() {
        let _ = std::fs::copy(
            &picture,
            pictures.join(format!("{}-{}.png", scene.name, options.preset)),
        );
    }
    if options.trace {
        let trace = folder.join("trace.json");
        if trace.is_file() {
            let kept = pictures.join(format!("{}-{}.trace.json", scene.name, options.preset));
            let _ = std::fs::rename(&trace, &kept);
        }
    }
    let log = std::fs::read_to_string(folder.join("kjk.log")).unwrap_or_else(|_| String::new());
    let _ = std::fs::remove_dir_all(&folder);
    if dumps.len() < 2 {
        let tail: Vec<&str> = log.lines().rev().take(8).collect();
        return Err(format!(
            "{} dumps (exit {status:?}); log ends: {}",
            dumps.len(),
            tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
        ));
    }
    let (first, last) = (&dumps[0], &dumps[dumps.len() - 1]);
    let tick = |dump: &Value| dump["facts"]["sim"]["tick"].as_u64();
    let ticks = tick(first).zip(tick(last)).map(|(first, last)| [first, last]);
    let frames = last["frame"].as_u64().unwrap_or(0) - first["frame"].as_u64().unwrap_or(0);
    let ms = last["elapsed_ms"].as_u64().unwrap_or(0) - first["elapsed_ms"].as_u64().unwrap_or(0);
    // Each window's vitals, with the shadow tiles' counts and CPU times
    // (`game_render::shadow_tiles`) when it drew any.
    let windows = dumps[1..]
        .iter()
        .map(|dump| {
            let mut window = dump["facts"]["vitals"].clone();
            if let Some(tiles) = dump["facts"].get("shadow_tiles") {
                window["shadow_tiles"] = tiles.clone();
            }
            if let Some(rays) = dump["facts"].get("ray_structures") {
                window["ray_structures"] = rays.clone();
            }
            if let Some(memory) = dump["facts"]["census"].get("gpu_memory") {
                window["gpu_memory"] = memory.clone();
            }
            for key in ["view_particles", "level_particles"] {
                if let Some(particles) = dump["facts"].get(key) {
                    window[key] = particles.clone();
                }
            }
            window
        })
        .collect();
    let totals = |dump: &Value| {
        let characters = &dump["facts"]["characters"];
        Some([
            characters["pose_ms_sum"].as_f64()?,
            characters["posed_sum"].as_f64()?,
            characters["pose_frames"].as_f64()?,
        ])
    };
    let depth_prepass = depth_prepass_between(first, last);
    let sim = sim_between(first, last);
    let late = |dump: &Value| dump["facts"]["late_pipelines"].as_u64();
    let late_pipelines = late(last)
        .zip(late(first))
        .map(|(last, first)| last.saturating_sub(first));
    let pose = totals(first).zip(totals(last)).and_then(|(first, last)| {
        let [ms, posed, frames] = [0, 1, 2].map(|i| last[i] - first[i]);
        (frames > 0.0).then(|| PoseMeans {
            ms: ms / frames,
            posed: posed / frames,
        })
    });
    Ok(Measured {
        frames,
        seconds: ms as f64 / 1000.0,
        windows,
        pose,
        dangly: dangly_between(first, last),
        loose: loose_between(first, last),
        ticks,
        sim,
        depth_prepass,
        late_pipelines,
        late_lines: (log.lines())
            .filter(|line| line.contains(kjk_game::LATE_PIPELINE))
            .map(str::to_string)
            .collect(),
        frame_gen: last["facts"].get("frame_gen").cloned(),
        latency: last["facts"].get("latency").cloned(),
    })
}

fn sim_between(first: &Value, last: &Value) -> Option<Value> {
    let a = first["facts"].get("sim")?;
    let b = last["facts"].get("sim")?;
    if !b.is_object() {
        return None;
    }
    let delta_u64 = |key: &str| {
        b.get(key)
            .and_then(Value::as_u64)
            .zip(a.get(key).and_then(Value::as_u64))
            .map(|(end, start)| end.saturating_sub(start))
    };
    let delta_f64 = |key: &str| {
        b.get(key)
            .and_then(Value::as_f64)
            .zip(a.get(key).and_then(Value::as_f64))
            .map(|(end, start)| (end - start).max(0.0))
    };
    Some(json!({
        "step_async": b.get("step_async").and_then(Value::as_bool),
        "ticks_on_main_thread": delta_u64("ticks_on_main_thread"),
        "ticks_on_step_thread": delta_u64("ticks_on_step_thread"),
        "frames": delta_u64("frames"),
        "frames_without_tick": delta_u64("frames_without_tick"),
        "frames_without_new_tick_while_due": delta_u64("frames_without_new_tick_while_due"),
        "view_held_frames": delta_u64("view_held_frames"),
        "wait_frames": delta_u64("wait_frames"),
        "wait_ms_total": delta_f64("wait_ms_total"),
        "wait_ms_max": b.get("wait_ms_max").and_then(Value::as_f64),
        "max_queue_depth": b.get("max_queue_depth").and_then(Value::as_u64),
        "cap_hits": delta_u64("cap_hits"),
        "dropped_ms": delta_u64("dropped_ms"),
        "picture_age_ms_mean": b.get("picture_age_ms_mean").and_then(Value::as_f64),
        "picture_age_ms_max": b.get("picture_age_ms_max").and_then(Value::as_f64),
        "step_busy_share": b.get("step_busy_share").and_then(Value::as_f64),
    }))
}

/// The sway's mean time and work per frame between two dumps, and the
/// danglymeshes in the world at the last.
fn dangly_between(first: &Value, last: &Value) -> Option<Value> {
    let between = |key: &str| {
        Some(last["facts"]["dangly"][key].as_f64()? - first["facts"]["dangly"][key].as_f64()?)
    };
    let frames = between("sway_frames").filter(|frames| *frames > 0.0)?;
    let fact = &last["facts"]["dangly"];
    Some(json!({
        "sway_ms": between("sway_ms_sum")? / frames,
        "stepped": between("stepped_sum")? / frames,
        "stepped_vertices": between("stepped_vertices_sum")? / frames,
        "meshes": fact["meshes"],
        "vertices": fact["vertices"],
    }))
}

/// The robe and cape solver's mean time and work per frame between two
/// dumps, whether it was on, and its Cloth Physics level. A build from
/// before the level has no `level`, and its counts of bodies by tier are
/// left out.
fn loose_between(first: &Value, last: &Value) -> Option<Value> {
    let between = |key: &str| {
        Some(last["facts"]["loose"][key].as_f64()? - first["facts"]["loose"][key].as_f64()?)
    };
    let frames = between("frames").filter(|frames| *frames > 0.0)?;
    let mut loose = json!({
        "on": last["facts"]["loose"]["on"],
        "level": last["facts"]["loose"]["level"],
        "solve_ms": between("ms_sum")? / frames,
        "bodies": between("bodies_sum")? / frames,
        "points": between("points_sum")? / frames,
        "substeps": between("substeps_sum")? / frames,
        "resets": between("resets_sum")? / frames,
    });
    for key in ["reduced", "blending", "animated"] {
        if let Some(count) = between(&format!("{key}_sum")) {
            loose[key] = json!(count / frames);
        }
    }
    Some(loose)
}

fn depth_prepass_between(first: &Value, last: &Value) -> Option<Value> {
    let fact = |dump: &Value| dump["facts"]["depth_prepass"].clone();
    let (first, last) = (fact(first), fact(last));
    let count = |fact: &Value, key: &str| fact["frames"][key].as_u64();
    // A build from before 2026-11-19 also counts frames at a rooms
    // coverage. They are counted when the dumps hold them.
    let keys = ["none", "rooms", "full"];
    let frames: Vec<(&str, u64)> = keys
        .iter()
        .filter_map(|key| {
            let frames = match (count(&last, key), count(&first, key)) {
                (Some(last), Some(first)) => Some(last.checked_sub(first)),
                (None, None) if *key == "rooms" => None,
                _ => Some(None),
            }?;
            Some(frames.map(|frames| (*key, frames)))
        })
        .collect::<Option<_>>()?;
    let total = frames.iter().map(|(_, frames)| frames).sum::<u64>().max(1) as f64;
    let mut shares = serde_json::Map::new();
    for (key, frames) in &frames {
        shares.insert((*key).into(), json!(*frames as f64 / total));
    }
    let between = |key: &str| Some(last[key].as_f64()? - first[key].as_f64()?);
    let windows = between("windows").filter(|windows| *windows > 0.0);
    let mean = |key: &str| Some(between(key)? / windows?);
    let lost = |key: &str| Some(last["lost"][key].as_f64()? - first["lost"][key].as_f64()?);
    let lost: serde_json::Map<String, Value> = ["unstamped", "stale", "impossible", "too_long"]
        .into_iter()
        .filter_map(|key| Some((key.to_string(), json!(lost(key)?))))
        .collect();
    Some(json!({
        "shares": shares,
        "switches": last["switches"].as_u64()?.checked_sub(first["switches"].as_u64()?)?,
        "last": last["coverage"],
        "why": last["why"],
        "gpu_timed": windows.is_some(),
        "windows": windows,
        "untimed_windows": between("untimed_windows"),
        "lost": (!lost.is_empty()).then_some(lost),
        "gpu_ms": mean("gpu_ms_sum"),
        "render_ms": mean("render_ms_sum"),
    }))
}

pub fn bench(mut options: BenchOptions) -> ExitCode {
    let mut report = Report::default();
    let target = Target::of(&options.preset);
    if target.is_some() {
        options.gpu = true;
        if options.scenes.is_empty() {
            options.scenes = SPACE_SCENES.map(str::to_string).to_vec();
        }
    }
    let Some(mut settings_values) = preset(&options.preset) else {
        report.check(
            false,
            format!(
                "{}: a preset (default, low, high, shadows-off, shadows-hard, shadows-soft, shadows-ultra, shadows-high-taa, classic, enhanced, effects-high, effects-low, ao-off, ao-on, cloth-off, cloth-low, cloth-medium, cloth-high, taa, taa-quality, taa-balanced, taa-performance, taa-ultra-performance, dlss-performance, taa-sharpen-off, space-potato, space-standard, space-high)",
                options.preset
            ),
        );
        return report.finish(json!({}));
    };
    if let Some(size) = &options.size {
        settings_values["display.size"] = json!(size);
    }
    let exe = match &options.exe {
        Some(exe) => exe.clone(),
        None => match std::env::current_exe() {
            Ok(exe) => exe,
            Err(error) => {
                report.check(false, error.to_string());
                return report.finish(json!({}));
            }
        },
    };
    let root = PathBuf::from("kjk-artifacts").join("bench");
    let out_folder = root.join(&options.label);
    let prepared = std::fs::create_dir_all(&out_folder)
        .map_err(|error| error.to_string())
        .and_then(|()| saves_folder(&root));
    let saves = match prepared {
        Ok(saves) => saves,
        Err(error) => {
            report.check(false, error);
            return report.finish(json!({}));
        }
    };
    let settings = std::env::temp_dir().join(format!("kjk-bench-{}.json", std::process::id()));
    if let Err(error) = std::fs::write(&settings, settings_values.to_string()) {
        report.check(false, format!("{}: {error}", settings.display()));
        return report.finish(json!({}));
    }
    let chosen: Vec<&Scene> = SCENES
        .iter()
        .filter(|scene| match options.scenes.is_empty() {
            true => !scene.held_out,
            false => options.scenes.iter().any(|name| name == scene.name),
        })
        .collect();
    let out = options
        .out
        .clone()
        .unwrap_or_else(|| out_folder.join("results.jsonl"));
    outln!(
        "{} on {} ({} preset), {} s after {} s warm-up:",
        options.label,
        exe.display(),
        options.preset,
        options.seconds,
        options.warmup
    );
    outln!(
        "  {:<16} {:>7} {:>8} {:>7} {:>7} {:>7} {:>8} {:>8} {:>7} {:>6} {:>9} {:>8} {:>6}",
        "scene",
        "fps",
        "mean ms",
        "p50",
        "p95",
        "p99",
        "main ms",
        "rend ms",
        "graph",
        "views",
        "draws o/t",
        "pose ms",
        "posed"
    );
    let mut rows = Vec::new();
    for scene in chosen {
        let measured = run_scene(
            scene,
            &options,
            &exe,
            &settings,
            &saves,
            &out_folder,
        );
        let row = match measured {
            Ok(measured) => {
                let mean = measured.mean_ms();
                let digits = |value: Option<f64>, digits: usize| {
                    value.map_or("-".to_string(), |v| format!("{v:.digits$}"))
                };
                let fmt = |value: Option<f64>| digits(value, 2);
                outln!(
                    "  {:<16} {:>7.1} {:>8.2} {:>7} {:>7} {:>7} {:>8} {:>8} {:>7} {:>6} {:>9} {:>8} {:>6}",
                    scene.name,
                    1000.0 / mean,
                    mean,
                    fmt(measured.average("frame_ms", "p50")),
                    fmt(measured.average("frame_ms", "p95")),
                    fmt(measured.worst("frame_ms", "p99")),
                    fmt(measured.average("main_ms", "mean")),
                    fmt(measured.average("render_ms", "mean")),
                    fmt(measured.average("graph_ms", "mean")),
                    fmt(measured.average("views", "mean")),
                    format!(
                        "{:.0}/{:.0}",
                        measured.average("opaque_draws", "mean").unwrap_or(0.0),
                        measured.average("transparent_draws", "mean").unwrap_or(0.0)
                    ),
                    digits(measured.pose.map(|pose| pose.ms), 3),
                    digits(measured.pose.map(|pose| pose.posed), 1),
                );
                if let Some(depth) = &measured.depth_prepass {
                    let share = |key: &str| 100.0 * depth["shares"][key].as_f64().unwrap_or(0.0);
                    let rooms = depth["shares"]["rooms"]
                        .as_f64()
                        .map_or(String::new(), |_| {
                            format!(", rooms {:.0}%", share("rooms"))
                        });
                    let gpu = depth["gpu_ms"]
                        .as_f64()
                        .zip(depth["render_ms"].as_f64())
                        .map_or(String::new(), |(gpu, render)| {
                            format!("; GPU {gpu:.2} ms of a {render:.2} ms render frame (the GPU's median in each window, averaged)")
                        });
                    let windows = depth["untimed_windows"].as_f64().map_or(String::new(), |untimed| {
                        let timed = depth["windows"].as_f64().unwrap_or(0.0);
                        format!("; {timed:.0} windows with a GPU reading, {untimed:.0} without")
                    });
                    let lost = [
                        ("unstamped", "not stamped"),
                        ("stale", "stale"),
                        ("impossible", "longer than their wall time"),
                        ("too_long", "longer than two render frames"),
                    ]
                    .into_iter()
                    .filter_map(|(key, what)| {
                        let frames = depth["lost"][key].as_f64().filter(|frames| *frames > 0.0)?;
                        Some(format!("{frames:.0} {what}"))
                    })
                    .collect::<Vec<_>>();
                    let lost = match lost.is_empty() {
                        true => String::new(),
                        false => format!("; frames without a GPU reading: {}", lost.join(", ")),
                    };
                    outln!(
                        "  {:<16} depth prepass: none {:.0}%{rooms}, full {:.0}% of the frames, {} changes{gpu}{windows}{lost}; {:.0} prepass draws, {:.0} mask draws",
                        "",
                        share("none"),
                        share("full"),
                        depth["switches"],
                        measured.average("prepass_draws", "mean").unwrap_or(0.0),
                        measured.average("mask_draws", "mean").unwrap_or(0.0),
                    );
                }
                if let Some(late) = measured.late_pipelines.filter(|late| *late > 0) {
                    outln!(
                        "  {:<16} {late} pipelines compiled after the warm-up while measuring",
                        ""
                    );
                }
                for line in &measured.late_lines {
                    outln!("  {:<16} {line}", "");
                }
                let gpu_ms = measured.gpu("ms");
                if options.gpu {
                    // A pass that also draws the screens records its time
                    // under its name with `_ui` added (`rolloff`, `sharpen`).
                    // Both names count as the pass.
                    let ms = |pass: &str| {
                        let times = [pass.to_string(), format!("{pass}_ui")]
                            .iter()
                            .filter_map(|name| gpu_ms.get(name).and_then(Value::as_f64))
                            .collect::<Vec<_>>();
                        if times.is_empty() {
                            "-".to_string()
                        } else {
                            format!("{:.2}", times.iter().sum::<f64>())
                        }
                    };
                    outln!(
                        "  {:<16} gpu ms: shadows {}, opaque {}, transparent {}, roll-off {}, all spans {}",
                        "",
                        ms("shadows"),
                        ms("main_opaque_pass_3d"),
                        ms("main_transparent_pass_3d"),
                        ms("roll_off"),
                        measured
                            .gpu_spans()
                            .map_or("-".to_string(), |v| format!("{v:.2}")),
                    );
                    if gpu_ms.contains_key("ambient_occlusion") {
                        outln!(
                            "  {:<16} gpu ms: ambient occlusion {}, early prepass {}",
                            "",
                            ms("ambient_occlusion"),
                            ms("early prepass"),
                        );
                    }
                    if ["taa_upscale", "sharpen", "sharpen_ui"]
                        .iter()
                        .any(|pass| gpu_ms.contains_key(*pass))
                    {
                        outln!(
                            "  {:<16} gpu ms: upscale {}, sharpen {}",
                            "",
                            ms("taa_upscale"),
                            ms("sharpen"),
                        );
                    }
                }
                let ray_structures = measured.ray_structures();
                if let Some(ray) = &ray_structures
                    && ray["traced"].as_bool() == Some(true)
                {
                    outln!(
                        "  {:<16} ray_structures: instances {:.0}, chars {:.0}, blas +{}/-{}, char_builds {}/{}, prop/door builds {}/{}, cpu {:.0} us (max {} us)",
                        "",
                        ray["instances"].as_f64().unwrap_or(0.0),
                        ray["character_structures"].as_f64().unwrap_or(0.0),
                        ray["blas_created"].as_u64().unwrap_or(0),
                        ray["blas_dropped"].as_u64().unwrap_or(0),
                        ray["character_builds"].as_u64().unwrap_or(0),
                        ray["frames"].as_u64().unwrap_or(0),
                        ray["prop_builds"].as_u64().unwrap_or(0),
                        ray["door_builds"].as_u64().unwrap_or(0),
                        ray["build_cpu_mean_us"].as_f64().unwrap_or(0.0),
                        ray["build_cpu_max_us"].as_u64().unwrap_or(0),
                    );
                }
                let tiles = measured.tiles();
                if let Some(tiles) = &tiles {
                    let us = |step: &str| {
                        tiles["cpu_us"][step]
                            .as_f64()
                            .map_or("-".to_string(), |v| format!("{v:.0}"))
                    };
                    let count = |key: &str| {
                        tiles[key]
                            .as_f64()
                            .map_or("-".to_string(), |v| format!("{v:.0}"))
                    };
                    outln!(
                        "  {:<16} tiles {}, draws {}, calls {}; cpu us: gather {}, extract {}, prepare {}, draw {}",
                        "",
                        count("tiles"),
                        count("draws"),
                        count("calls"),
                        us("gather"),
                        us("extract"),
                        us("prepare"),
                        us("draw"),
                    );
                }
                // The particles of the screens' 3D views (`gui_scene`'s
                // `view_particles`) and of the level (`effects_quality`'s
                // `level_particles`), in the last window.
                let last_window = |key: &str| {
                    measured
                        .windows
                        .last()
                        .and_then(|window| window[key].as_array().cloned())
                        .unwrap_or_else(Vec::new)
                };
                let (particles, level_particles) =
                    (last_window("view_particles"), last_window("level_particles"));
                for (name, views) in [("view", &particles), ("level", &level_particles)] {
                    for view in views {
                        outln!(
                            "  {:<16} {} particles: {} quads cover {} pixels of {} ({:.1} layers deep), {} samples a pixel; effects {}, {} pixels shaded",
                            "",
                            name,
                            view["quads"],
                            view["pixels"],
                            view["view_pixels"],
                            view["pixels"].as_f64().unwrap_or(0.0)
                                / view["view_pixels"].as_f64().unwrap_or(1.0).max(1.0),
                            view["samples"],
                            view["effects"].as_str().unwrap_or("high"),
                            view["shaded"]
                                .as_f64()
                                .unwrap_or(view["pixels"].as_f64().unwrap_or(0.0)),
                        );
                    }
                }
                if let Some(target) = target {
                    target.judge(scene.name, &measured, options.headless, &mut report);
                }
                let mut row = json!({
                    "label": options.label,
                    "view_particles": particles,
                    "level_particles": level_particles,
                    "preset": options.preset,
                    "scene": scene.name,
                    "why": scene.why,
                    "size": options.size,
                    "headless": options.headless,
                    "shadow_tiles": tiles,
                    "ray_structures": ray_structures,
                    "frames": measured.frames,
                    "seconds": measured.seconds,
                    "fps": 1000.0 / mean,
                    "mean_ms": mean,
                    "p50_ms": measured.average("frame_ms", "p50"),
                    "p95_ms": measured.average("frame_ms", "p95"),
                    "p99_ms": measured.worst("frame_ms", "p99"),
                    "max_ms": measured.worst("frame_ms", "max"),
                    "main_ms": measured.average("main_ms", "mean"),
                    "main_p95_ms": measured.average("main_ms", "p95"),
                    "render_ms": measured.average("render_ms", "mean"),
                    "render_p95_ms": measured.average("render_ms", "p95"),
                    "graph_ms": measured.average("graph_ms", "mean"),
                    "views": measured.average("views", "mean"),
                    "ticks": measured.ticks,
                    "sim": measured.sim.clone(),
                    "pose_ms": measured.pose.map(|pose| pose.ms),
                    "posed": measured.pose.map(|pose| pose.posed),
                    "dangly": measured.dangly.clone(),
                    "loose": measured.loose.clone(),
                    "opaque_draws": measured.average("opaque_draws", "mean"),
                    "mask_draws": measured.average("mask_draws", "mean"),
                    "prepass_draws": measured.average("prepass_draws", "mean"),
                    "depth_prepass": measured.depth_prepass.clone(),
                    "late_pipelines": measured.late_pipelines,
                    "late_pipeline_lines": measured.late_lines,
                    "transparent_draws": measured.average("transparent_draws", "mean"),
                    "gpu_spans_ms": measured.gpu_spans(),
                    "gpu_ms": gpu_ms,
                    "gpu_fragments": measured.gpu("fragments"),
                    "cameras": measured.windows.last().map(|window| window["cameras"].clone()),
                });
                row["draw_calls"] = json!(measured.draw_calls());
                row["video_mb"] = json!(measured.video_mb());
                row["frame_gen"] = json!(measured.frame_gen);
                row["latency"] = json!(measured.latency);
                row
            }
            Err(error) => {
                outln!("  {:<16} failed: {error}", scene.name);
                report.check(false, format!("{}: {error}", scene.name));
                json!({ "label": options.label, "preset": options.preset, "scene": scene.name, "error": error })
            }
        };
        let line = row.to_string() + "\n";
        let appended = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&out)
            .and_then(|mut file| std::io::Write::write_all(&mut file, line.as_bytes()));
        if let Err(error) = appended {
            outln!("  {}: {error}", out.display());
        }
        rows.push(row);
    }
    let _ = std::fs::remove_file(&settings);
    report.finish(json!({ "label": options.label, "preset": options.preset, "rows": rows }))
}

/// A channel of a pixel differing by more than this many steps of 255
/// counts as changed. Two runs of one build differ by a step or two where
/// a blend rounds.
const CHANGED_STEPS: u8 = 2;

/// What `kjk compare-pictures` leaves out of its count.
pub struct CompareOptions {
    /// A second picture taken the same way as the first. Only the pixels
    /// that are exactly the same in both are compared. Those are the
    /// pixels where nothing moved between the two runs.
    pub still: Option<PathBuf>,
    /// Only the channels whose value in the first picture is at most this
    /// are compared.
    pub up_to: u8,
    /// Where the difference picture is written.
    pub out: Option<PathBuf>,
}

/// `kjk compare-pictures`: how far two pictures of one size differ. It
/// prints the largest and the mean difference of a channel, in steps of
/// 255, and the share of pixels that changed. The difference picture shows
/// each pixel's largest channel difference in grey, 16 times as bright, so
/// one step is visible. A pixel left out of the count is black in it.
pub fn compare_pictures(first: &Path, second: &Path, options: &CompareOptions) -> ExitCode {
    let mut report = Report::default();
    let open = |path: &Path| {
        image::open(path)
            .map(|picture| picture.to_rgb8())
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    let still = options.still.as_deref().map(open).transpose();
    let (a, b, still) = match (open(first), open(second), still) {
        (Ok(a), Ok(b), Ok(still)) => (a, b, still),
        (Err(error), ..) | (_, Err(error), _) | (.., Err(error)) => {
            report.check(false, error);
            return report.finish(json!({}));
        }
    };
    let sizes_differ = a.dimensions() != b.dimensions()
        || still.as_ref().is_some_and(|still| still.dimensions() != a.dimensions());
    if sizes_differ {
        report.check(false, "the pictures differ in size".to_string());
        return report.finish(json!({}));
    }
    let (width, height) = a.dimensions();
    let mut shown = image::GrayImage::new(width, height);
    let mut largest = 0u8;
    let mut largest_at = (0, 0);
    let (mut sum, mut channels) = (0u64, 0u64);
    let (mut changed, mut compared) = (0u64, 0u64);
    for (x, y, pixel) in a.enumerate_pixels() {
        if still.as_ref().is_some_and(|still| still.get_pixel(x, y) != pixel) {
            continue;
        }
        compared += 1;
        let other = b.get_pixel(x, y);
        let mut worst = 0u8;
        for channel in 0..3 {
            if pixel[channel] > options.up_to {
                continue;
            }
            let difference = pixel[channel].abs_diff(other[channel]);
            sum += u64::from(difference);
            channels += 1;
            worst = worst.max(difference);
        }
        if worst > largest {
            largest = worst;
            largest_at = (x, y);
        }
        if worst > CHANGED_STEPS {
            changed += 1;
        }
        shown.put_pixel(x, y, image::Luma([worst.saturating_mul(16)]));
    }
    let pixels = u64::from(width) * u64::from(height);
    let mean = sum as f64 / channels.max(1) as f64;
    let share = changed as f64 / compared.max(1) as f64;
    outln!("{} against {}:", first.display(), second.display());
    if still.is_some() {
        outln!(
            "  pixels where nothing moved: {compared} of {pixels} ({:.1}%)",
            compared as f64 / pixels as f64 * 100.0
        );
    }
    if options.up_to < u8::MAX {
        outln!("  only channels at or below {} of 255 are compared", options.up_to);
    }
    outln!(
        "  largest difference: {largest} of 255, at pixel {}, {}",
        largest_at.0,
        largest_at.1
    );
    outln!("  mean difference: {mean:.3} of 255");
    outln!(
        "  pixels differing by more than {CHANGED_STEPS}: {changed} of {compared} ({:.3}%)",
        share * 100.0
    );
    if let Some(out) = &options.out {
        match shown.save(out) {
            Ok(()) => outln!("  difference picture: {}", out.display()),
            Err(error) => report.check(false, format!("{}: {error}", out.display())),
        }
    }
    report.finish(json!({
        "largest": largest,
        "largest_at": [largest_at.0, largest_at.1],
        "mean": mean,
        "changed": changed,
        "compared": compared,
        "pixels": pixels,
    }))
}
