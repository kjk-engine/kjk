//! `kjk doorway-pictures`: pictures of doorways through which the player sees another cell.
//!
//! The game takes each picture without a window. It takes it once without the doorway, once with
//! the other cell behind the open doorway, and once with the door shut. The variable `KJK_DOORWAY`
//! makes the doorway (`game_render`'s `doorway_view::by_hand`).
//!
//! Every pixel that the doorway changes has to be inside of the opening. A few pixels around it
//! may change too, because the picture is smoothed.
//!
//! The camera also goes through one doorway while the character stays in front of it. The picture
//! has to be almost the same just before and just behind the opening.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use bevy::math::{Affine3A, Mat4, Vec2, Vec3};
use image::RgbImage;
use kjk_game::doorway_cut::Opening;
use serde_json::{Value, json};

use crate::bench::run_game;
use crate::scenes::Report;

/// How long one run may take, with the time that it needs to load and to compile.
const LONGEST_RUN: Duration = Duration::from_secs(900);

/// A pixel has changed when one of its channels differs by more than this, of 255.
const CHANGED: u8 = 12;
/// Pixels that are so near to the opening belong to it.
const AROUND_PIXELS: i64 = 2;
/// How much of the picture may change outside of the opening. Lamps can blink.
const MOST_OUTSIDE: f64 = 0.0003;
/// The same for a shut door. It is some centimetres thick, and that is beside the opening for a
/// camera that is close to it.
const MOST_BESIDE_DOOR: f64 = 0.03;
/// How much of the picture has to change where the other cell is seen.
const LEAST_SEEN: f64 = 0.01;
/// How much of the picture may change while the camera goes through the opening.
const MOST_ON_THE_WAY: f64 = 0.01;
/// These two pictures are compared by the averages of squares with so many pixels on a side. The
/// camera moves by a centimetre between them, and that shifts the grating of a floor close to it
/// by some pixels.
const SQUARE_ON_THE_WAY: u32 = 8;

/// A stage with a doorway, and the cameras that look at it.
struct Scene {
    name: &'static str,
    stage: &'static str,
    /// What `KJK_DOORWAY` says.
    doorway: &'static str,
    shots: &'static [Shot],
}

/// One camera: the words of the command `camera`.
struct Shot {
    name: &'static str,
    camera: &'static str,
    shows: Shows,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shows {
    /// The other cell is in the picture.
    Other,
    /// The opening is not in the picture, or something is in front of it.
    Nothing,
    /// The camera has just gone through the opening. The picture is like the one before.
    SameAsBefore,
}

const fn shot(name: &'static str, camera: &'static str, shows: Shows) -> Shot {
    Shot {
        name,
        camera,
        shows,
    }
}

/// The port of the courier is at 3, 3, 0.25 and looks to the left side of the ship.
const SCENES: &[Scene] = &[
    Scene {
        name: "ships",
        stage: "rooms:courier",
        doorway: "rooms:freighter;port;port;stand 3,1.5,-1",
        shots: &[
            shot("front", "3 -1.5 0.6 90 0 60", Shows::Other),
            shot("side", "0.8 1.2 0.6 40 0 60", Shows::Other),
            shot("close", "3 2.6 0.6 90 0 75", Shows::Other),
            shot("edge", "2.4 2.8 0.6 60 0 75", Shows::Other),
            shot("window", "0.7 0.5 0.6 90 0 60", Shows::Other),
            shot("behind_a_wall", "-6 1.5 0.6 30 0 60", Shows::Nothing),
            shot("before", "3 2.995 0.6 90 0 75", Shows::Other),
            shot("through", "3 3.005 0.6 90 0 75", Shows::SameAsBefore),
        ],
    },
    Scene {
        name: "back",
        stage: "rooms:courier",
        doorway: "rooms:freighter;port;port;stand 3,1.5,-1",
        shots: &[
            shot("before", "3 2.995 0.6 -90 0 75", Shows::Nothing),
            shot("through", "3 3.005 0.6 -90 0 75", Shows::SameAsBefore),
        ],
    },
    Scene {
        name: "area",
        stage: "rooms:courier",
        doorway: "201tel;port;wp_from_ebonhawk;stand 3,1.5,-1",
        shots: &[
            shot("front", "3 -1.5 0.6 90 0 60", Shows::Other),
            shot("side", "0.8 1.2 0.6 40 0 60", Shows::Other),
            shot("close", "3 2.6 0.6 90 0 75", Shows::Other),
            shot("window", "0.7 0.5 0.6 90 0 60", Shows::Other),
            shot("before", "3 2.995 0.6 90 0 75", Shows::Other),
            shot("through", "3 3.005 0.6 90 0 75", Shows::SameAsBefore),
        ],
    },
];

pub struct Options {
    /// Only the scene with this name.
    pub only: Option<String>,
    pub size: (u32, u32),
}

/// How a run is made.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Without,
    Open,
    Shut,
}

impl Way {
    fn name(self) -> &'static str {
        match self {
            Way::Without => "without",
            Way::Open => "open",
            Way::Shut => "shut",
        }
    }
}

/// A picture, and what the dump beside it says.
struct Taken {
    picture: RgbImage,
    facts: Value,
    path: PathBuf,
}

/// Takes all pictures of `scene`.
fn take(
    exe: &Path,
    out: &Path,
    (scene, way): (&Scene, Way),
    size: (u32, u32),
) -> Result<BTreeMap<&'static str, Taken>, String> {
    let settings = json!({
        "display.mode": "window",
        "display.vsync": "false",
        "display.msaa": "4",
        "display.shadows": "high",
        "display.frame_gen": "off",
        "display.rt_direct": "off",
        "display.rt_gi": "false",
        "display.rt_reflections": "false",
        "game.autosave": "false",
        "feedback.tutorials": "false",
    });
    let file = out.join("settings.json");
    let saves = out.join("saves");
    std::fs::create_dir_all(&saves)
        .and_then(|()| std::fs::write(&file, settings.to_string()))
        .map_err(|error| format!("{}: {error}", file.display()))?;
    // Nobody moves, so that the pictures of the three runs can be compared. The stage still fades in
    // from black at that moment. So a doorway that changes the fade is found too.
    let mut commands = String::from("wait world; tick 100; anim 5; wait 2s; ");
    if way == Way::Open {
        commands += "await /doorway_by_hand/is_open == true 600s; wait 2s; ";
    }
    for shot in scene.shots {
        let (name, camera) = (shot.name, shot.camera);
        commands += &format!("camera {camera}; wait 2s; screenshot {name}; dump {name}; ");
    }
    commands += "quit";
    let mut command = Command::new(exe);
    command
        .args(["play", "--stage", scene.stage, "--headless"])
        .args(["--size", &format!("{}x{}", size.0, size.1)])
        .args(["--cmds", &commands])
        .env("KJK_SETTINGS", &file)
        .env("KJK_SAVES", &saves)
        .env("KJK_MUTE", "1")
        .env("KJK_MOVIES", "0");
    match way {
        Way::Without => command.env_remove("KJK_DOORWAY"),
        Way::Open => command.env("KJK_DOORWAY", scene.doorway),
        Way::Shut => command.env("KJK_DOORWAY", format!("{};shut", scene.doorway)),
    };
    let (folder, status) = run_game(&mut command, LONGEST_RUN)?;
    if !status.is_some_and(|status| status.success()) {
        return Err(format!(
            "the game ended with {status:?}. Its log is in {}",
            folder.display()
        ));
    }
    let mut all = BTreeMap::new();
    for shot in scene.shots {
        let from = folder.join(format!("{}.png", shot.name));
        let name = format!("{}-{}-{}.png", scene.name, shot.name, way.name());
        let path = out.join(name);
        let failed = |error: &dyn std::fmt::Display| format!("{}: {error}", from.display());
        std::fs::copy(&from, &path).map_err(|error| failed(&error))?;
        let picture = image::open(&path).map_err(|error| failed(&error))?;
        let dump = folder.join(format!("{}.json", shot.name));
        let bytes = std::fs::read(&dump).map_err(|error| failed(&error))?;
        let dump: Value = serde_json::from_slice(&bytes).map_err(|error| failed(&error))?;
        let taken = Taken {
            picture: picture.to_rgb8(),
            facts: dump["facts"]["doorway_by_hand"].clone(),
            path,
        };
        all.insert(shot.name, taken);
    }
    let _ = std::fs::remove_dir_all(&folder);
    Ok(all)
}

/// The camera of a picture and the opening that it looks at.
struct Look {
    opening: Opening,
    eye: Vec3,
    world_from_clip: Mat4,
    size: Vec2,
}

impl Look {
    fn of(taken: &Taken) -> Option<Look> {
        fn all<const N: usize>(value: &Value) -> Option<[f32; N]> {
            let numbers = value.as_array()?.iter();
            let numbers: Option<Vec<f32>> = numbers.map(|n| Some(n.as_f64()? as f32)).collect();
            numbers?.try_into().ok()
        }
        let facts = &taken.facts;
        let (width, height) = taken.picture.dimensions();
        Some(Look {
            opening: Opening {
                from_world: Affine3A::from_cols_array(&all(&facts["from_world"])?),
                half: Vec2::from_array(all(&facts["half"])?),
            },
            eye: Vec3::from_array(all(&facts["eye"])?),
            world_from_clip: Mat4::from_cols_array(&all(&facts["world_from_clip"])?),
            size: Vec2::new(width as f32, height as f32),
        })
    }

    /// Whether the camera sees the opening at the pixel `x`, `y`.
    fn is_inside(&self, x: i64, y: i64) -> bool {
        let at = (Vec2::new(x as f32, y as f32) + 0.5) / self.size;
        let clip = Vec3::new(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.5);
        let on = self.world_from_clip.project_point3(clip);
        let far = self.eye + (on - self.eye).normalize_or_zero() * 1_000.0;
        self.opening.is_crossed(self.eye, far)
    }

    /// The same, or a pixel close by.
    fn is_near(&self, x: i64, y: i64) -> bool {
        let around = [-AROUND_PIXELS, 0, AROUND_PIXELS];
        (around.iter()).any(|dx| around.iter().any(|dy| self.is_inside(x + dx, y + dy)))
    }
}

/// How much of a picture changed.
#[derive(Clone, Copy, Debug, Default)]
struct Changed {
    inside: f64,
    outside: f64,
}

/// How much of the picture `now` differs from `before`. `look` says what is inside of the
/// opening. A picture with the pixels that differ outside of it is written to `out`.
fn changed(before: &RgbImage, now: &RgbImage, look: Option<&Look>, out: &Path) -> Changed {
    let (mut inside, mut outside) = (0_u64, 0_u64);
    let mut shown = image::GrayImage::new(now.width(), now.height());
    for (x, y, pixel) in now.enumerate_pixels() {
        let was = before.get_pixel(x, y);
        let most = (0..3)
            .map(|channel| pixel[channel].abs_diff(was[channel]))
            .max();
        let most = most.unwrap_or(0);
        if most <= CHANGED {
            continue;
        }
        if look.is_some_and(|look| look.is_near(i64::from(x), i64::from(y))) {
            inside += 1;
            shown.put_pixel(x, y, image::Luma([60]));
        } else {
            outside += 1;
            shown.put_pixel(x, y, image::Luma([255]));
        }
    }
    let _ = shown.save(out);
    let all = f64::from(now.width()) * f64::from(now.height());
    Changed {
        inside: inside as f64 / all,
        outside: outside as f64 / all,
    }
}

fn percent(part: f64) -> String {
    format!("{:.3}%", part * 100.0)
}

fn compare(
    (scene, out): (&Scene, &Path),
    [without, open, shut]: &[BTreeMap<&'static str, Taken>; 3],
    report: &mut Report,
) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut before: Option<&Taken> = None;
    for shot in scene.shots {
        let name = format!("{} {}", scene.name, shot.name);
        let (plain, seen) = (&without[shot.name], &open[shot.name]);
        let file = |of: &str| out.join(format!("{}-{}-{of}.png", scene.name, shot.name));
        let look = Look::of(seen);
        if look.is_none() {
            report.check(false, format!("{name}: the dump does not name the doorway"));
        }
        if shot.shows == Shows::SameAsBefore {
            if let Some(before) = before {
                let [was, is] = [before, seen].map(|taken| {
                    let (width, height) = taken.picture.dimensions();
                    let [width, height] = [width, height].map(|n| (n / SQUARE_ON_THE_WAY).max(1));
                    image::imageops::thumbnail(&taken.picture, width, height)
                });
                let moved = changed(&was, &is, None, &file("difference"));
                report.check(
                    moved.outside <= MOST_ON_THE_WAY,
                    format!(
                        "{name}: {} of the picture changes on the way through the opening",
                        percent(moved.outside)
                    ),
                );
                rows.push(json!({ "shot": name, "on_the_way": moved.outside }));
            }
            continue;
        }
        before = Some(seen);
        for (way, taken) in [(Way::Open, seen), (Way::Shut, &shut[shot.name])] {
            let difference = file(&format!("{}-difference", way.name()));
            let found = changed(&plain.picture, &taken.picture, look.as_ref(), &difference);
            let is_seen = match shot.shows {
                Shows::Nothing => found.inside <= MOST_OUTSIDE,
                _ => found.inside >= LEAST_SEEN,
            };
            let most_outside = match way {
                Way::Shut => MOST_BESIDE_DOOR,
                _ => MOST_OUTSIDE,
            };
            report.check(
                found.outside <= most_outside && is_seen,
                format!(
                    "{name}, {}: {} of the picture changes in the opening and {} beside it ({})",
                    way.name(),
                    percent(found.inside),
                    percent(found.outside),
                    taken.path.display()
                ),
            );
            rows.push(json!({
                "shot": name,
                "way": way.name(),
                "inside": found.inside,
                "outside": found.outside,
            }));
        }
    }
    rows
}

pub fn run(options: &Options) -> ExitCode {
    let mut report = Report::default();
    let out = kjk_game::run_files::artifacts().join("doorway-pictures");
    let exe = match std::fs::create_dir_all(&out).and_then(|()| std::env::current_exe()) {
        Ok(exe) => exe,
        Err(error) => {
            report.check(false, error.to_string());
            return report.finish(json!({}));
        }
    };
    let is_asked = |scene: &&Scene| {
        let only = options.only.as_deref();
        only.is_none_or(|only| only == scene.name)
    };
    let scenes: Vec<&Scene> = SCENES.iter().filter(is_asked).collect();
    if scenes.is_empty() {
        let names: Vec<&str> = SCENES.iter().map(|scene| scene.name).collect();
        report.check(false, format!("use one of {}", names.join(", ")));
    }
    let mut rows = Vec::new();
    for scene in scenes {
        outln!(
            "  {} ({} behind {})",
            scene.name,
            scene.doorway,
            scene.stage
        );
        let all: Result<Vec<_>, String> = [Way::Without, Way::Open, Way::Shut]
            .into_iter()
            .map(|way| take(&exe, &out, (scene, way), options.size))
            .collect();
        match all.map(<[_; 3]>::try_from) {
            Ok(Ok(all)) => rows.extend(compare((scene, &out), &all, &mut report)),
            Ok(Err(_)) => report.check(false, "a run is missing".to_string()),
            Err(error) => report.check(false, format!("{}: {error}", scene.name)),
        }
    }
    outln!("  pictures: {}", out.display());
    report.finish(json!({ "shots": rows }))
}
