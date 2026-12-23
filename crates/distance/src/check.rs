//! `kjk distance check`: pictures all the way round from places a player can
//! reach, with the original above the level as a profile's mods draw it.
//!
//! The pictures come from the game itself, run without a window. Each side
//! is one run with photo mode at the eye's height, and one more run for each
//! place that also asks for the game's own camera.

use std::path::{Path, PathBuf};
use std::process::Command;

use bevy::math::Vec3;
use image::{DynamicImage, Rgb, RgbImage, imageops};

use crate::ground::EYE_M;
use crate::map::bearings;
use crate::panorama::{self, Strip, VIEWS};
use crate::places::Place;
use crate::text::Writer;

pub struct Options {
    /// The `kjk` programs that draw the original and the profile's side.
    pub programs: [PathBuf; 2],
    pub game: String,
    pub module: String,
    /// The profile whose mods draw the level.
    pub profile: PathBuf,
    /// The `--lighting` of the original's and of the profile's pictures.
    pub lighting: [String; 2],
    pub out: PathBuf,
    /// Seconds from the level's first frame to the first picture: the fade
    /// from black must have ended.
    pub settle: f32,
    /// Seconds each view is held before its picture.
    pub hold: f32,
}

const SIDES: [&str; 2] = ["original", "ours"];
const VIEW_PX: u32 = 1080;

/// Takes the pictures and gives the paths of the sheets.
pub fn run(options: &Options, places: &[Place]) -> Result<Vec<PathBuf>, String> {
    let out = std::path::absolute(&options.out).map_err(|error| error.to_string())?;
    let views = out.join("views");
    std::fs::create_dir_all(&views).map_err(|error| format!("{}: {error}", views.display()))?;
    let original = out.join("original.profile.toml");
    std::fs::write(
        &original,
        format!(
            "schema_version = 1\nname = \"original\"\ngame = \"{}\"\n\n[[layers]]\nname = \"base\"\nkind = \"install\"\nenabled = true\n",
            options.game
        ),
    )
    .map_err(|error| format!("{}: {error}", original.display()))?;
    let profile = std::path::absolute(&options.profile).map_err(|error| error.to_string())?;
    for (side, profile) in SIDES.iter().zip([&original, &profile]) {
        let run = Run {
            options,
            side,
            profile,
            views: &views,
        };
        run.round(places)?;
        for place in places.iter().filter(|place| place.game_camera) {
            run.game_camera(place)?;
        }
    }
    sheets(places, &views, &out, &options.module)
}

struct Run<'a> {
    options: &'a Options,
    side: &'a str,
    profile: &'a Path,
    views: &'a Path,
}

impl Run<'_> {
    fn round(&self, places: &[Place]) -> Result<(), String> {
        let hold = self.options.hold;
        let mut commands = String::from("ui photo own hide");
        let mut names = Vec::new();
        for place in places {
            let eye = Vec3::from_array(place.at) + Vec3::Z * EYE_M;
            for (n, bearing) in VIEWS.iter().enumerate() {
                let name = format!("{}-{n}", place.name);
                commands += &format!(
                    "; ui photo on {} {} {} 0 {bearing} 90; wait {hold}s; screenshot {name}; ui photo off",
                    eye.x, eye.y, eye.z
                );
                names.push(name);
            }
        }
        // Walk mode runs none of the level's scripts, so nothing interrupts.
        self.play(&["--walk".into()], (VIEW_PX, VIEW_PX), &commands, &names)
    }

    fn game_camera(&self, place: &Place) -> Result<(), String> {
        let [x, y, z] = place.at;
        let mut commands = String::new();
        let mut names = Vec::new();
        for (n, turn) in VIEWS.iter().enumerate() {
            let name = format!("{}-camera-{n}", place.name);
            commands += &format!(
                "ui camera orbit {turn} 0; wait {}s; screenshot {name}; ",
                self.options.hold
            );
            names.push(name);
        }
        let at = format!("--at={x},{y},{z},{}", place.facing);
        self.play(&[at], (1920, 1080), commands.trim_end_matches("; "), &names)
    }

    fn play(
        &self,
        more: &[String],
        (wide, tall): (u32, u32),
        commands: &str,
        names: &[String],
    ) -> Result<(), String> {
        let options = self.options;
        let ours = usize::from(self.side == SIDES[1]);
        let (lighting, program) = (&options.lighting[ours], &options.programs[ours]);
        let script = format!("wait world; wait {}s; {commands}; quit", options.settle);
        println!("distance check: {} takes {} views", self.side, names.len());
        // The game writes its run folder into its current folder.
        let output = Command::new(program)
            .current_dir(self.views)
            .arg("play")
            .arg(format!("--stage={}", options.module))
            .args(["--headless", "--no-splash", "--mute"])
            .arg(format!("--size={wide}x{tall}"))
            .arg(format!("--lighting={lighting}"))
            .arg(format!("--profile={}", self.profile.display()))
            .args(more)
            .arg(format!("--cmds={script}"))
            .output()
            .map_err(|error| format!("{}: {error}", program.display()))?;
        let mut log = String::from_utf8_lossy(&output.stdout).into_owned();
        log += &String::from_utf8_lossy(&output.stderr);
        let log_file = self.views.join(format!("{}-{}.log", self.side, names[0]));
        std::fs::write(&log_file, &log)
            .map_err(|error| format!("{}: {error}", log_file.display()))?;
        let failed = |why: &str| format!("{why}. The run's log is {}", log_file.display());
        let folder = (log.split("run folder: ").nth(1))
            .and_then(|rest| {
                rest.split(|c: char| c.is_whitespace() || c == '\u{1b}')
                    .next()
            })
            .ok_or_else(|| failed("the game named no run folder"))?;
        for name in names {
            let from = self.views.join(folder).join(format!("{name}.png"));
            let to = self.views.join(format!("{}-{name}.png", self.side));
            std::fs::copy(&from, &to)
                .map_err(|_| failed(&format!("the game took no picture {name}")))?;
        }
        if !output.status.success() {
            return Err(failed("the game did not end well"));
        }
        // What the far view costs, as `game_distance` counts it while it loads.
        for line in log.lines().filter_map(|line| line.split_once("far land: ")) {
            println!("distance check: {}: far land: {}", self.side, line.1);
        }
        Ok(())
    }
}

fn open(path: &Path) -> Result<RgbImage, String> {
    (image::open(path).map(DynamicImage::into_rgb8))
        .map_err(|error| format!("{}: {error}", path.display()))
}

const PAPER: Rgb<u8> = Rgb([18, 18, 18]);
const INK: [u8; 3] = [235, 235, 235];
const LINE: u32 = 40;

/// Pictures under one another, each with a line of text over it.
fn stack(rows: &[(String, RgbImage)], writer: &Writer) -> RgbImage {
    let wide = rows
        .iter()
        .map(|(_, picture)| picture.width())
        .max()
        .unwrap_or(1);
    let tall = rows
        .iter()
        .map(|(_, picture)| picture.height() + LINE)
        .sum();
    let mut all = RgbImage::from_pixel(wide, tall, PAPER);
    let mut y = 0;
    for (text, picture) in rows {
        writer.write(&mut all, (12.0, y as f32 + 6.0), 28.0, INK, text);
        imageops::replace(&mut all, picture, 0, i64::from(y + LINE));
        y += picture.height() + LINE;
    }
    all
}

/// Makes the sheets again from the views in `views`: one for each place,
/// one for each place's game camera, and one with every place.
pub fn sheets(
    places: &[Place],
    views: &Path,
    out: &Path,
    module: &str,
) -> Result<Vec<PathBuf>, String> {
    let writer = Writer::new();
    let large = Strip {
        px_per_degree: 10.0,
        low: -16.0,
        high: 20.0,
    };
    let small = Strip {
        px_per_degree: 7.0,
        low: -8.0,
        high: 12.0,
    };
    let titles = ["the original", "ours"];
    let mut made = Vec::new();
    let mut save = |picture: &RgbImage, name: String| {
        let path = out.join(name);
        (picture.save(&path)).map_err(|error| format!("{}: {error}", path.display()))?;
        made.push(path);
        Ok::<(), String>(())
    };
    let mut every = Vec::new();
    for place in places {
        let mut halves: [Vec<(String, RgbImage)>; 2] = [Vec::new(), Vec::new()];
        for (side, title) in SIDES.iter().zip(titles) {
            let mut four = Vec::new();
            for n in 0..VIEWS.len() {
                four.push(open(&views.join(format!("{side}-{}-{n}.png", place.name)))?);
            }
            let four: [RgbImage; 4] = four.try_into().map_err(|_| "four views")?;
            let mut strip = panorama::join(&four, large);
            bearings(&mut strip, large, &writer);
            let half = strip.width() / 2;
            for (n, name) in ["north half", "south half"].into_iter().enumerate() {
                let part =
                    imageops::crop_imm(&strip, n as u32 * half, 0, half, strip.height()).to_image();
                halves[n].push((format!("{module} {}: {title}, {name}", place.name), part));
            }
            let mut strip = panorama::join(&four, small);
            bearings(&mut strip, small, &writer);
            every.push((format!("{}: {title}", place.name), strip));
        }
        let [mut rows, south] = halves;
        rows.extend(south);
        save(&stack(&rows, &writer), format!("check-{}.jpg", place.name))?;
        if place.game_camera {
            let mut rows = Vec::new();
            for (side, title) in SIDES.iter().zip(titles) {
                let mut pair = RgbImage::from_pixel(960 * 4, 540, PAPER);
                for n in 0..VIEWS.len() {
                    let view = open(&views.join(format!("{side}-{}-camera-{n}.png", place.name)))?;
                    let view = imageops::resize(&view, 960, 540, imageops::FilterType::Triangle);
                    imageops::replace(&mut pair, &view, n as i64 * 960, 0);
                }
                rows.push((format!("{module} {}: {title}, the game's own camera, facing {:.0} and then turned by 90 degrees each time", place.name, place.facing), pair));
            }
            save(
                &stack(&rows, &writer),
                format!("check-{}-camera.jpg", place.name),
            )?;
        }
    }
    save(&stack(&every, &writer), "check.jpg".into())?;
    Ok(made)
}
