//! `cloth-check`: the loose cloth of remade garments on a hero body, played
//! through whole clips without a window, and measured in every frame.
//!
//! The depth of the cloth in the body is measured against the posed triangle
//! mesh, not against anything that the solver uses. With `--pictures`, the
//! worst frames of each clip are drawn from four sides.

mod arms;
mod cast;
mod clips;
mod cost;
mod draw;
mod measure;
mod overlap;
mod replay;
mod seen;
mod settled;
mod sheets;
mod surface;
mod torn;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use clap::Parser;
use glam::Vec3;
use serde_json::json;
use vfs::Game;

use cast::{Cast, Order};
use measure::{Marks, Report, Shot, Stage};

#[derive(Parser)]
#[command(
    name = "cloth-check",
    about = "Measures the loose cloth of remade garments in motion"
)]
struct Cli {
    /// The mod folder with the bodies, the outfits and the slider banks
    #[arg(long = "mod")]
    folder: PathBuf,
    /// female or male
    #[arg(long, default_value = "female")]
    body: String,
    /// The .mdl file of a head. The head then has its shape, and not the usual one.
    #[arg(long)]
    head: Option<PathBuf>,
    /// The name of an outfit's .kjkgear file. Give it again for each outfit
    /// that is worn on top
    #[arg(long, required = true)]
    outfit: Vec<String>,
    /// A slider and its value, such as weight=1
    #[arg(long)]
    slider: Vec<String>,
    /// A file with the list `clips`, such as tools/equipment/cloth_clips.json. The clips in its
    /// list `attacks` play again with the name `<clip> arms=0` when the outfit turns the arms
    #[arg(long)]
    clips: Option<PathBuf>,
    /// A clip by its name. ja: before the name means Jedi Academy
    #[arg(long)]
    clip: Vec<String>,
    /// The frame rates
    #[arg(long, value_delimiter = ',', default_value = "30,60,144")]
    fps: Vec<u32>,
    /// How long the last pose is held, in seconds
    #[arg(long, default_value_t = 3.0)]
    rest: f32,
    /// Write all numbers here
    #[arg(long)]
    json: Option<PathBuf>,
    /// Draw the worst frames of each clip into this folder
    #[arg(long)]
    pictures: Option<PathBuf>,
    /// Draw this many frames of each clip too, evenly over its time
    #[arg(long, default_value_t = 0)]
    frames: usize,
    /// The first and the last time of these frames, in seconds
    #[arg(long, value_delimiter = ',')]
    span: Vec<f32>,
    /// Draw these frames close to a bone, such as lforearm_g
    #[arg(long)]
    look: Option<String>,
    /// The height of each picture in pixels
    #[arg(long, default_value_t = 420)]
    size: u32,
    /// Turn the upper arms outward by this many degrees. Without it, the files of the outfits
    /// decide
    #[arg(long)]
    arms: Option<f32>,
    /// How many clips play at once
    #[arg(long, default_value_t = 4)]
    jobs: usize,
    /// k1 or tsl
    #[arg(long, default_value = "tsl")]
    game: String,
    /// Play a record of the game (KJK_LOOSE_RECORD) in place of the clips, and
    /// tell for each frame how the cloth moves
    #[arg(long)]
    record: Option<PathBuf>,
    /// The game time at which the record stops, in seconds
    #[arg(long, default_value_t = 2.0)]
    until: f64,
    /// A weapon that hangs on the body in the record, as
    /// node:x,y,z,x,y,z,radius with both ends in the space of the node
    #[arg(long)]
    weapon: Vec<String>,
    /// The file that `KJK_STOW_TRACKS=<file> kjk stow-check --cloth` wrote. A weapon on the
    /// back then takes the place of the hilt on the belt
    #[arg(long)]
    back: Option<PathBuf>,
    /// The weapon of this file, by a part of its name, such as dblswrd or vbroswrd
    #[arg(long, default_value = "dblswrd")]
    carry: String,
    /// Values of the cloth to try out, such as drag=0.6,passes=8
    #[arg(long, default_value = "")]
    wool: String,
    /// Find only the time that each clip takes. Everything else in the table is 0
    #[arg(long)]
    time: bool,
    /// Leave out the time that the clips take, which is found for one clip after the
    /// other
    #[arg(long)]
    no_time: bool,
    /// Measure the time on a processor core that no other program uses meanwhile
    #[arg(long)]
    alone: bool,
    /// How many times each clip runs to measure its time
    #[arg(long, default_value_t = 5)]
    runs: usize,
    /// Give the cloth only the poses of the frames, as the game does. Without this, each
    /// step of the cloth gets the pose of its own time
    #[arg(long)]
    mix: bool,
    /// The clip whose first pose the body takes after each clip, within 0.25 seconds, such
    /// as pause1 or g6r1. The game goes from an attack to a stance in this way
    #[arg(long)]
    then: Option<String>,
    /// Let a wind blow from 0.3 to 0.7 seconds after the start of each clip, as x,y,z in
    /// metres per second. 0,0,40 throws a skirt up over the waist
    #[arg(long, value_delimiter = ',', allow_hyphen_values = true)]
    gust: Vec<f32>,
    /// The way that the character faces, in degrees from the front of the model
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    yaw: f32,
    /// Leave out the lit lightsaber in the hand and the hilt on the belt
    #[arg(long)]
    bare: bool,
    /// Find only how the skirts hang, which takes a tenth of the time. The columns after
    /// limb% have the numbers, and the others are 0
    #[arg(long, conflicts_with = "pictures")]
    quick: bool,
    /// Hang another hilt on the belt, as kind:length:radius in metres. The kind is single,
    /// short, double or crossguard
    #[arg(long, value_parser = arms::hilt)]
    hilt: Option<loose_wear::hilt::HiltStowShape>,
    /// Change the weapons every 0.7 seconds, from the hand to the belt and back
    #[arg(long, conflicts_with = "bare")]
    swap: bool,
    /// List the sliders and stop
    #[arg(long)]
    sliders: bool,
}

/// The file of `--clips`.
#[derive(serde::Deserialize)]
struct ClipList {
    clips: Vec<String>,
    /// The attacks and kicks among them. When an outfit turns the arms outward, they are played
    /// a second time without this turn, because the game takes it back during an attack.
    #[serde(default)]
    attacks: Vec<String>,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("cloth-check: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<(), String> {
    let mut sliders = BTreeMap::new();
    for text in &cli.slider {
        let (id, value) = text
            .split_once('=')
            .ok_or_else(|| format!("{text}: write it as id=value"))?;
        sliders.insert(
            id.to_string(),
            value
                .parse::<f32>()
                .map_err(|why| format!("{text}: {why}"))?,
        );
    }
    if cli.sliders {
        sliders.insert("?".into(), 0.0);
    }
    let mut cast = Cast::new(&Order {
        folder: &cli.folder,
        body: &cli.body,
        outfits: &cli.outfit,
        head: cli.head.as_deref(),
        sliders: &sliders,
    })?;
    if let Some(garments) = &mut cast.model.garments {
        garments.wool = garments.wool.with(&cli.wool)?;
    }
    let garments = cast.model.garments.as_ref().ok_or("no loose cloth")?;
    let pattern = &garments.pattern;
    let fine: usize = garments.meshes.iter().map(|cloth| cloth.points.len()).sum();
    let (samples, skin) = pattern.tested();
    println!(
        "{} guide points, {fine} fine points ({} on their own), {samples} tested against {skin} skin points. \
         The cut took {:.1} ms and a pattern takes {:.2} ms.",
        pattern.points(),
        pattern.primes(),
        cast.cut_ms,
        cast.pattern_ms,
    );
    if let Some(path) = &cli.record {
        return replay::play(&cast, path, cli.until, &cli.weapon);
    }
    let degrees = cli.arms.unwrap_or(cast.arms_out);
    // The clips that play a second time without the turn of the arms.
    let mut attacks = Vec::new();
    let mut names = match (&cli.clips, cli.clip.is_empty()) {
        (_, false) => cli.clip.clone(),
        (Some(path), _) => {
            let text = std::fs::read_to_string(path)
                .map_err(|why| format!("{}: {why}", path.display()))?;
            let list: ClipList = serde_json::from_str(&text).map_err(|why| why.to_string())?;
            if cli.arms.is_none() && degrees > 0.0 && !cli.time {
                attacks = list.attacks;
            }
            list.clips
        }
        _ => return Err("give --clips or --clip".into()),
    };
    let game = match cli.game.as_str() {
        "tsl" | "k2" => Game::Kotor2,
        _ => Game::Kotor1,
    };
    let usual = names.len();
    names.append(&mut attacks);
    let mut clips = clips::load(&cast, &names, game)?;
    if let Some(name) = &cli.then {
        let last = clips::load(&cast, std::slice::from_ref(name), game)?;
        let pose = last.first().map(|clip| clip.pose(&cast.ir, 0.0));
        clips
            .iter_mut()
            .for_each(|clip| clip.then.clone_from(&pose));
    }
    for (at, clip) in clips.iter_mut().enumerate() {
        clip.yaw = cli.yaw.to_radians();
        let degrees = if at < usual { degrees } else { 0.0 };
        clip.turn_arms(&cast.ir, degrees, !cli.bare);
        if at >= usual {
            clip.name.push_str(clips::ARMS_DOWN);
        }
    }
    let mut stage = Stage::new(&cast)?;
    let (sheets, covered) = stage.sheets();
    println!("{sheets} sheets of loose cloth, {covered} triangles below another sheet.");
    if !cli.bare {
        let back = (cli.back.as_ref())
            .map(|path| arms::Back::read(path, &cli.carry, &cast.ir))
            .transpose()?;
        let mut arms = arms::Arms::new(&cast.ir, cli.hilt.unwrap_or_else(arms::regular), cli.swap);
        arms.back = back;
        stage.arms = Some(arms);
    }
    stage.mixes = cli.mix;
    stage.quick = cli.quick;
    if !cli.gust.is_empty() {
        stage.gust = (cli.gust.as_slice().try_into().map(Vec3::from_array))
            .map_err(|_| "--gust needs three numbers")?;
    }
    if let Some(bone) = &cli.look {
        stage.look = Some(
            cast.ir
                .node_index(bone)
                .ok_or_else(|| format!("the body has no bone {bone}"))?,
        );
    }
    if let Some(folder) = &cli.pictures {
        std::fs::create_dir_all(folder).map_err(|why| why.to_string())?;
    }

    // Every clip at every frame rate, a few at once.
    let tasks: Vec<(usize, u32)> = (0..clips.len())
        .flat_map(|c| cli.fps.iter().map(move |&f| (c, f)))
        .collect();
    let pictures_at = cli
        .fps
        .iter()
        .copied()
        .find(|&f| f == 60)
        .unwrap_or(cli.fps[0]);
    let done: Mutex<BTreeMap<(usize, u32), (Report, Marks)>> = Mutex::default();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..cli.jobs.clamp(1, 8) {
            scope.spawn(|| {
                while let Some(&(c, fps)) = tasks.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let clip = &clips[c];
                    let draws = cli.pictures.is_some() && fps == pictures_at;
                    let wanted: Vec<f32> = match draws {
                        true => (0..cli.frames)
                            .map(|k| {
                                let (from, to) = match cli.span[..] {
                                    [from, to] => (from, to),
                                    _ => (0.0, clip.length()),
                                };
                                from + (to - from) * k as f32 / (cli.frames.max(2) - 1) as f32
                            })
                            .collect(),
                        false => Vec::new(),
                    };
                    let (report, marks, shots) = if cli.time {
                        (
                            Report {
                                clip: clip.name.clone(),
                                fps,
                                ..Default::default()
                            },
                            Vec::new(),
                            Vec::new(),
                        )
                    } else {
                        stage.play(clip, fps, cli.rest, &wanted, draws)
                    };
                    if let Some(folder) = cli.pictures.as_ref().filter(|_| draws) {
                        let name = clip.name.replace(':', "_");
                        if let Err(why) =
                            album(&shots, cli.size).save(folder.join(format!("{name}.png")))
                        {
                            eprintln!("{name}: {why}");
                        }
                        for (row, shot) in shots.iter().enumerate() {
                            eprintln!("{name}.png row {row}: {} at {:.3} s", shot.label, shot.time);
                        }
                    }
                    if let Ok(mut done) = done.lock() {
                        done.insert((c, fps), (report, marks));
                    }
                }
            });
        }
    });
    let done = done.into_inner().map_err(|why| why.to_string())?;

    // The time that the cloth takes, without anything beside it.
    let mut times: BTreeMap<u32, Vec<f32>> = BTreeMap::new();
    let mut parts: BTreeMap<u32, [f32; 5]> = BTreeMap::new();
    // The slowest clip: its usual frame, its slowest frame, and its name.
    let mut slow: BTreeMap<u32, (f32, f32, &str)> = BTreeMap::new();
    let mut rows = Vec::new();
    println!(
        "{:<28}{:>4} | {:>5} {:>5} {:>6} | {:>6} {:>6} {:>5} {:>5} {:>5} | {:>6} {:>6} | {:>6} {:>6} | {:>6} {:>6} {:>6} | {:>6} {:>6} | {:>5} | {:>5} | {:>6} {:>5} {:>6} {:>5} {:>5} | {:>5} {:>6} | {:>5} | {:>6} {:>6} | {:>5} {:>5} | {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6} | {:>6} {:>6} | {:>6} {:>5}",
        "clip",
        "fps",
        "long%",
        "for s",
        "brief%",
        "seen%",
        "mean",
        "cm2",
        "over%",
        "for s",
        "guide%",
        "99.9",
        "fine%",
        "99.9",
        "body",
        "share%",
        "worst%",
        "lower",
        "share%",
        "floor",
        "limb%",
        "waist%",
        "end%",
        "up",
        "high",
        "mean",
        "rest",
        "shake",
        "speed",
        "differ",
        "most",
        "ms",
        "p99",
        "cape",
        "share%",
        "worst%",
        "inner%",
        "mean",
        "any%",
        "sheet%",
        "mean",
        "all%",
        "over%"
    );
    let alone = (cli.alone && !cli.no_time).then(cost::Alone::new);
    for (&(c, fps), (report, marks)) in &done {
        let costs = match cli.no_time {
            true => cost::Costs {
                clock: vec![0.0],
                runs: Vec::new(),
                parts: [0.0; 5],
            },
            false => stage.time(&clips[c], fps, cli.runs),
        };
        let half = costs.middle(|run| run[run.len() / 2]);
        let slowest = costs.middle(|run| run[run.len() - 1]);
        let own = slow.entry(fps).or_insert((0.0, 0.0, ""));
        if half > own.0 {
            *own = (half, slowest, &report.clip);
        }
        let mut took = costs.clock;
        (parts.entry(fps).or_default().iter_mut().zip(costs.parts))
            .for_each(|(sum, own)| *sum += own);
        times.entry(fps).or_default().extend(&took);
        took.sort_by(f32::total_cmp);
        let at = |share: f32| {
            took.get(((took.len() as f32 * share) as usize).min(took.len() - 1))
                .copied()
                .unwrap_or(0.0)
        };
        // The difference to the highest frame rate at the times that both
        // have.
        let most = cli.fps.iter().max().copied().unwrap_or(fps);
        let (mut mean, mut far) = (0.0f64, 0.0f32);
        if let Some((_, other)) = done.get(&(c, most)).filter(|_| fps != most) {
            let mut count = 0usize;
            for (a, b) in marks.iter().zip(other) {
                for (p, q) in a.iter().zip(b) {
                    let d = p.distance(*q);
                    mean += f64::from(d);
                    far = far.max(d);
                    count += 1;
                }
            }
            mean /= count.max(1) as f64;
        }
        println!(
            "{:<28}{:>4} | {:>5.2} {:>5.2} {:>6.2} | {:>6.2} {:>6.3} {:>5.1} {:>5.1} {:>5.2} | {:>6.1} {:>6.1} | {:>6.1} {:>6.1} | {:>6.1} {:>6.2} {:>6.2} | {:>6.1} {:>6.2} | {:>5.1} | {:>5.1} | {:>6.1} {:>5.1} {:>6.1} {:>5.0} {:>5.0} | {:>5.2} {:>6.3} | {:>5.1} | {:>6.1} {:>6.1} | {:>5.2} {:>5.2} | {:>6.1} {:>6.2} {:>6.2} | {:>6.2} {:>6.3} {:>6.2} | {:>6.2} {:>6.3} | {:>6.2} {:>5.1}{}",
            report.clip,
            fps,
            report.seen.long.worst,
            report.seen.long.lasts,
            report.seen.brief.worst,
            report.seen.worst,
            report.seen.mean,
            report.seen.spot_cm2,
            report.seen.frames,
            report.seen.longest_s,
            report.guide_stretch,
            report.guide_stretch_999,
            report.fine_stretch,
            report.fine_stretch_999,
            report.body.deepest_mm,
            report.body.share * 100.0,
            report.body.worst_share * 100.0,
            report.lower.deepest_mm,
            report.lower.share * 100.0,
            report.floor_mm,
            report.pierced,
            report.raised,
            report.stays_up,
            report.climbs_mm,
            report.too_high_mm[0],
            report.too_high_mm[1],
            report.rest_s,
            report.shake_mm,
            report.speed,
            mean * 1e3,
            far * 1e3,
            at(0.5),
            at(0.99),
            report.cape.deepest_mm,
            report.cape.share * 100.0,
            report.cape.worst_share * 100.0,
            report.layers.inner,
            report.layers.inner_mean,
            report.layers.any_inner,
            report.layers.sheets,
            report.layers.sheets_mean,
            report.layers.all,
            report.layers.frames,
            if report.resets > 0 {
                format!("  {} resets", report.resets)
            } else {
                String::new()
            } + &[&report.seen.long, &report.seen.brief]
                .into_iter()
                .filter(|fault| fault.worst > 0.0)
                .map(|fault| {
                    format!(
                        "  {} from {:.2} s, {:.2}% for {:.2} s;",
                        fault.what, fault.from, fault.worst, fault.lasts
                    )
                })
                .collect::<String>()
                + &if report.seen.worst > 100.0 * seen::LIMIT {
                    format!(
                        "  with overlaps of the body: {} at {:.2} s, {:.2} without the skin below the \
                     floor, {:.2} when the body above a skirt counts like an arm",
                        report.seen.what,
                        report.seen.time,
                        report.seen.worst_above_floor,
                        report.seen.second
                    )
                } else {
                    String::new()
                }
                + &if report.seen.belt > 100.0 * seen::LIMIT {
                    format!(
                        "  not counted: {:.2} of cloth over a belt at {:.2} s",
                        report.seen.belt, report.seen.belt_time
                    )
                } else {
                    String::new()
                }
                + &if report.seen.folds > 100.0 * seen::LIMIT {
                    format!(
                        "  not counted: {:.2} of holes in the cloth at {:.2} s, for {:.2} s",
                        report.seen.folds, report.seen.folds_time, report.seen.folds_longest_s
                    )
                } else {
                    String::new()
                }
                + &format!(
                    "  torn {:.1} mm at {:.2} s",
                    report.torn_mm, report.torn_time
                ),
        );
        let mut row = serde_json::to_value(report).map_err(|why| why.to_string())?;
        row["difference_mean_mm"] = json!(mean * 1e3);
        row["difference_most_mm"] = json!(far * 1e3);
        row["ms_median"] = json!(at(0.5));
        row["ms_99"] = json!(at(0.99));
        row["ms_most"] = json!(at(1.0));
        // The time on the processor, without the pauses that other programs cause.
        row["cpu_median"] = json!(half);
        row["cpu_most"] = json!(slowest);
        rows.push(row);
    }
    drop(alone);
    // What showed through the cloth, in all frames.
    println!("dots with a fault in a frame, by depth: 5 mm, 10 mm, 20 mm, 45 mm, more");
    for (what, name) in seen::SORTS.iter().enumerate() {
        let mean: Vec<String> = (0..5)
            .map(|deep| {
                let sum: f32 = done.values().map(|x| x.0.seen.sorts[what][deep]).sum();
                format!("{:>7.2}", sum / done.len().max(1) as f32)
            })
            .collect();
        println!("{name:<8}{}", mean.join(""));
    }
    let mut speed = BTreeMap::new();
    for (fps, mut list) in times {
        let parts = parts[&fps].map(|sum| sum / list.len().max(1) as f32);
        list.sort_by(f32::total_cmp);
        let mean = list.iter().sum::<f32>() / list.len().max(1) as f32;
        let at = |share: f32| list[((list.len() as f32 * share) as usize).min(list.len() - 1)];
        println!(
            "{fps} fps: {mean:.2} ms per frame, half below {:.2}, 99% below {:.2}, most {:.2}",
            at(0.5),
            at(0.99),
            at(1.0)
        );
        let [pose, skin, contacts, passes, drawing] = parts;
        println!(
            "        pose {pose:.3}, skin {skin:.3}, contacts {contacts:.3}, passes {passes:.3}, drawing {drawing:.3}"
        );
        let (half, slowest, clip) = slow[&fps];
        println!(
            "        on the processor: {half:.2} ms in {clip}, its slowest frame {slowest:.2}"
        );
        speed.insert(
            fps,
            json!({
                "slowest_clip": clip, "slowest_clip_ms": half, "slowest_frame_ms": slowest,
                "mean": mean, "median": at(0.5), "p99": at(0.99), "most": at(1.0),
                "pose": parts[0], "skin": parts[1], "contacts": parts[2],
                "passes": parts[3], "drawing": parts[4],
            }),
        );
    }
    if let Some(path) = &cli.json {
        let all = json!({
            "body": cli.body, "outfits": cli.outfit, "sliders": sliders,
            "guide_points": pattern.points(), "fine_points": fine, "tested_points": samples,
            "skin_points": skin, "cut_ms": cast.cut_ms, "pattern_ms": cast.pattern_ms,
            "ms_per_frame": speed, "clips": rows,
        });
        let text = serde_json::to_string_pretty(&all).map_err(|why| why.to_string())?;
        std::fs::write(path, text).map_err(|why| format!("{}: {why}", path.display()))?;
    }
    Ok(())
}

/// The pictures of a clip, one below the other.
fn album(shots: &[Shot], size: u32) -> image::RgbImage {
    let rows: Vec<image::RgbImage> = (shots.iter())
        .map(|shot| match &shot.seen {
            Some(picture) => picture.clone(),
            None => draw::draw(&shot.pieces, shot.middle, shot.height, size, &shot.sunk),
        })
        .collect();
    let wide = rows.iter().map(image::RgbImage::width).max().unwrap_or(1);
    let high: u32 = rows.iter().map(image::RgbImage::height).sum();
    let mut out = image::RgbImage::new(wide, high.max(1));
    let mut top = 0;
    for row in &rows {
        image::imageops::replace(&mut out, row, 0, i64::from(top));
        top += row.height();
    }
    out
}
