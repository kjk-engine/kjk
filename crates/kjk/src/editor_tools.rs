//! The two checking verbs the level editor runs (`docs/LEVEL-EDIT.md`):
//! `kjk detail-bake`, which its Bake buttons run, and `kjk collision
//! audit`, which its Audit button runs. They are built with the
//! `editor_tools` feature. A release builds the `kjk` of the SDK's
//! package with it, so that the editor of a release bakes and audits as a
//! build from source does (`xtask dist --sdk`). The player's
//! `kjk` is built without it. The `probes` feature, which builds every
//! checking verb, takes them in too, and then `verbs` lists them among the
//! others.
//!
//! The feature also builds the two commands the editor's Try buttons run,
//! `kjk try-script` (`script_try`) and `kjk try-conversation`
//! (`talk_run`).

use std::process::ExitCode;

use crate::{collision_audit, collision_verbs, detail_bake, discover};

/// Which module a collision verb builds, and its clip brushes.
#[derive(clap::Args, Clone)]
pub(crate) struct CollisionModule {
    /// k1 or tsl
    pub(crate) game: String,
    /// Module, e.g. end_m01aa (its entry area is built); for `build`,
    /// `all` builds every module
    pub(crate) module: String,
    /// Clip brushes from this file instead of the built-in one
    #[arg(long)]
    clip: Option<std::path::PathBuf>,
    /// No clip brushes at all
    #[arg(long, conflicts_with = "clip")]
    no_clip: bool,
}

impl CollisionModule {
    pub(crate) fn clip(&self) -> collision_verbs::ClipChoice<'_> {
        match (&self.clip, self.no_clip) {
            (_, true) => collision_verbs::ClipChoice::None,
            (Some(path), _) => collision_verbs::ClipChoice::File(path),
            (None, false) => collision_verbs::ClipChoice::BuiltIn,
        }
    }
}


/// The doors a collision verb opens, by the word for them.
pub(crate) fn doors_of(text: &str) -> Option<collision_verbs::Doors> {
    Some(match text {
        "openable" => collision_verbs::Doors::Openable,
        "closed" => collision_verbs::Doors::Closed,
        "all" => collision_verbs::Doors::All,
        _ => return None,
    })
}

/// A zoom's place and radius, `x,y,radius` in metres.
pub(crate) fn parse_zoom(text: &str) -> Result<[f32; 3], String> {
    let numbers: Vec<f32> = text
        .split(',')
        .map(|part| {
            part.trim()
                .parse::<f32>()
                .map_err(|_| format!("{part}: a number"))
        })
        .collect::<Result<_, _>>()?;
    match numbers.as_slice() {
        &[x, y, r] if r > 0.0 => Ok([x, y, r]),
        _ => Err("use x,y,radius in metres".into()),
    }
}

/// An area's lightmaps baked anew from the game's fitted lights, at four
/// times their stored size, on the graphics card. Writes one PNG for each
/// lightmap into two sets: a, the live look with shadows and bounced light,
/// and b, the lamps alone, which the lighting download ships. The game
/// shows b with KJK_FITTED_LIGHTS=baked.
#[derive(clap::Args)]
pub(crate) struct DetailBakeArgs {
    /// The module, for example tar_m03ae
    pub(crate) module: String,
    /// k1 or tsl; both are searched when left out
    #[arg(long)]
    pub(crate) game: Option<String>,
    /// The fitted lights to bake from: a file the game writes when
    /// KJK_FITTED_DUMP names it. Every bake needs it, and a bake that
    /// stays open (--serve) takes it with each request
    #[arg(long, required_unless_present_any = ["fingerprint", "stamp", "serve", "bake_settings"])]
    pub(crate) lights: Option<std::path::PathBuf>,
    /// The bake always runs on the graphics card. The flag is still
    /// taken, so older command lines keep working
    #[arg(long)]
    pub(crate) gpu: bool,
    /// Print what the texels near a place see of each
    /// light: "x y z radius" in metres
    #[arg(long)]
    pub(crate) probe: Option<String>,
    /// The levels the lamps-alone set b aims at: a file
    /// with one line for each room, its name and its mean stored level
    #[arg(long)]
    pub(crate) levels: Option<std::path::PathBuf>,
    /// The area's sun and sky for set b, nine numbers:
    /// the way to the sun "x y z", the stored level a surface facing
    /// the sun shows of it "r g b", and the same under the whole sky.
    /// Six more numbers give a second sun: its way and its colour.
    /// One last number is half the suns' width in radians, for sharp
    /// shadows
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) sun: Option<String>,
    /// Print the ways to the sun that fit the stored
    /// lightmaps best
    #[arg(long)]
    pub(crate) sun_fit: bool,
    /// A room's level is its level where the game lights
    /// it today: each texel counts by its stored level
    #[arg(long)]
    pub(crate) weigh: bool,
    /// No room takes the even light: a room its lamps and
    /// the sun cannot bring to its level stays darker
    #[arg(long)]
    pub(crate) no_even: bool,
    /// A room its lamps cannot bring to its level takes its
    /// own stored light for the rest, and not an even light
    #[arg(long)]
    pub(crate) fill_stored: bool,
    /// Each texel of the lamps' set shows at least this
    /// share of its stored linear light in the game (`floor.txt`)
    #[arg(long)]
    pub(crate) floor: Option<f32>,
    /// Every room with a lightmapped mesh is baked, not
    /// only the rooms with a walkable face, as under a sun
    #[arg(long)]
    pub(crate) every_room: bool,
    /// A room with no walkable face shows its stored light in
    /// the lamps' set, and not twice it
    #[arg(long)]
    pub(crate) stored_backdrop: bool,
    /// The least a room's lamps are scaled by (0.5 when
    /// left out)
    #[arg(long)]
    pub(crate) least: Option<f32>,
    /// The most a room's lamps are scaled by (6 when left
    /// out)
    #[arg(long)]
    pub(crate) most: Option<f32>,
    /// The most a room's lamps are scaled by in the light that characters,
    /// doors and placeables take (the room's own scale when left out)
    #[arg(long)]
    pub(crate) models_most: Option<f32>,
    /// With --sun, the meshes that send the sun's and the sky's light
    /// down into their room, by their node's name, with spaces between
    #[arg(long)]
    pub(crate) skylights: Option<String>,
    /// The placeables block the rays where they rest, so they
    /// cast their shadows into the lightmaps. Skinned and dangling meshes
    /// do not
    #[arg(long)]
    pub(crate) placeables: bool,
    /// Each vertex of a placeable's mesh that is not skinned
    /// and does not dangle is lit as a texel is, into placeables.txt of
    /// the lamps' set. It implies --placeables
    #[arg(long)]
    pub(crate) placeable_light: bool,
    /// Minimum linear radiance floor in deep crevices for set `b` `.klm`
    /// lightmaps (0.0 leaves areas dark where 3-bounce GI reaches zero)
    #[arg(long, default_value_t = 0.0)]
    pub(crate) ambient_floor: f32,
    /// With --sun, the sky's brightness at the horizon over its
    /// brightness straight up. It is 1 when left out, and the sky then has
    /// one brightness. The standard overcast sky is 0.33. Over 1, the low
    /// sky is the brightest
    #[arg(long, default_value_t = 1.0)]
    pub(crate) sky_horizon: f32,
    /// With --sun, the reach of the lit mist in metres. A sky ray that
    /// meets a surface far away still brings the light of the mist on its
    /// way. It is 0 when left out, and there is then no mist
    #[arg(long, default_value_t = 0.0)]
    pub(crate) sky_mist: f32,
    /// With --sun, the least share of the sky's light that a sky ray
    /// brings to a floor when it meets a surface. It is at most 2, and 0
    /// when left out. Walls and roofs take the share --sky-least-walls of
    /// it
    #[arg(long, default_value_t = 0.0)]
    pub(crate) sky_least: f32,
    /// With --sun, the share of --sky-least that a wall or a roof takes.
    /// It is 0 when left out, and walls and roofs then take none
    #[arg(long, default_value_t = 0.0)]
    pub(crate) sky_least_walls: f32,
    /// With --sun and --sky-mist, how bright the lit mist is against the
    /// sky. It is 1 when left out, and the mist is then as bright as the
    /// sky
    #[arg(long, default_value_t = 1.0)]
    pub(crate) sky_mist_gain: f32,
    /// With --sun and --sky-least, the least share lights a texel but adds
    /// nothing to its main light's direction in the directional lightmaps
    #[arg(long)]
    pub(crate) sky_least_undirected: bool,
    /// With --sun, no room counts as under a roof. A floor that sees
    /// little sky then takes only that sky and the light that bounces in
    #[arg(long)]
    pub(crate) open_sky: bool,
    /// The rooms that are the area's sky, by their model's name, with
    /// commas or spaces between. They are not baked and block no ray
    #[arg(long)]
    pub(crate) sky_rooms: Option<String>,
    /// With --sun, how many times the sun's and the sky's light bounces,
    /// at least 1. It is 3 when left out
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) sky_bounces: Option<u32>,
    /// With --sun, what each bounce of the sun's and the sky's light
    /// keeps over what the surfaces' colours keep. It is 1 when left out
    #[arg(long, default_value_t = 1.0)]
    pub(crate) sky_bounce_gain: f32,
    /// Bake nothing. Print the fingerprint of each of the module's
    /// areas in the game files as they are now: the format, and the
    /// digests of the rooms and of the placeables. The game compares it
    /// with fingerprint.txt in a bake's folder
    #[arg(long)]
    pub(crate) fingerprint: bool,
    /// Bake nothing. Write fingerprint.txt into this folder of
    /// lightmaps baked earlier, from the game files as they are now.
    /// This is right only when the game files are still the ones the
    /// bake was made from. Over other files the game would then show a
    /// bake that does not fit them
    #[arg(long)]
    pub(crate) stamp: Option<std::path::PathBuf>,
    /// Hold each room to a share of its own level, which this bake works
    /// out from the stored lightmaps as a first bake reports it: original,
    /// lit or live. It takes the place of a first bake and --levels
    #[arg(long)]
    pub(crate) levels_of: Option<String>,
    /// With --levels-of, the share of each room's level the bake aims at.
    /// It is 1 when left out
    #[arg(long, default_value_t = 1.0)]
    pub(crate) share: f32,
    /// With --levels-of, the most any room aims at. When it is left out,
    /// there is no most
    #[arg(long)]
    pub(crate) ceiling: Option<f32>,
    /// With --levels-of, the file the rooms' aims are written to, as a
    /// levels file for --levels
    #[arg(long)]
    pub(crate) levels_out: Option<std::path::PathBuf>,
    /// Accepted for older commands. The bounces' light always stays on the
    /// graphics card from one bounce to the next
    #[arg(long)]
    pub(crate) gpu_fields: bool,
    /// Bake set b alone, as the editor shows it. The bake then writes no
    /// set a and no probes as text, and it compresses its files the
    /// fastest way. Set b holds the same texels as a whole bake's
    #[arg(long)]
    pub(crate) b_only: bool,
    /// Bake lightmaps of half the size on each side, to try something out
    /// quickly. Shadow edges come out softer. The report in
    /// `detail-bake.txt` starts by naming the bake a draft. Leave the option
    /// out for the light that goes into the game
    #[arg(long)]
    pub(crate) draft: bool,
    /// Leave the suns' direct light out of the lightmaps and keep the rest:
    /// the sky, the bounces and the lamps. The set holds `indirect.txt`, and
    /// the game draws the suns over it live
    #[arg(long)]
    pub(crate) indirect_sun: bool,
    /// With --sun and --gpu-fields, also bake the parts of the light of a
    /// whole day, each into a set of its own in the folder day: the suns'
    /// bounces for each moment of this file, the high and the low part of
    /// the sky, and the lamps. A moment is a [[moment]] table with a name
    /// and a [[moment.sun]] for each sun or moon, whose toward and colour
    /// are those of a sky file. A file without a moment is right for an
    /// area without a sun
    #[arg(long, value_name = "DAY_TOML", requires = "sun")]
    pub(crate) day: Option<std::path::PathBuf>,
    /// Bake nothing. Print the module's bake settings as kjk Studio reads
    /// them, one setting a line. They come from the [bake] table of the
    /// area's light file, in a mod of the profile, or else from the
    /// module's entry in this file, data/lights/bake.toml.
    /// tools/light-kinds/bake.sh reads them
    #[arg(long, value_name = "BAKE_TOML")]
    pub(crate) bake_settings: Option<std::path::PathBuf>,
    /// Stay open for the module and bake once for each request on the
    /// input, reusing what did not change. --lights, --out, --levels and
    /// --levels-out come with each request (`detail_bake::serve`)
    #[arg(long)]
    pub(crate) serve: bool,
    /// The folder the files are written to
    #[arg(long, default_value_os_t = detail_bake::default_out())]
    pub(crate) out: std::path::PathBuf,
}

/// Starts the program again with `MallocLargeCache=0`, unless it runs that way
/// already. macOS otherwise keeps large freed blocks for the program and
/// counts them as its memory. A bake of danm14aa then held 2 GB that it had
/// freed. The setting is read when a program starts, so it cannot be changed
/// from within.
#[cfg(target_os = "macos")]
fn free_at_once() {
    use std::os::unix::process::CommandExt as _;
    const SETTING: &str = "MallocLargeCache";
    if std::env::var_os(SETTING).is_some() {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    // `exec` comes back only when it fails. The bake then runs as it is.
    let error = std::process::Command::new(program).args(std::env::args_os().skip(1)).env(SETTING, "0").exec();
    eprintln!("detail-bake: freed memory stays with the program, because it did not start again: {error}");
}

/// Runs `kjk detail-bake`.
pub(crate) fn detail_bake(
    args: DetailBakeArgs,
    profile_path: Option<&std::path::Path>,
) -> ExitCode {
    let profile = match crate::cli_profile::load_flag(profile_path) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let profile = profile.as_deref();
    #[cfg(target_os = "macos")]
    free_at_once();
    let DetailBakeArgs {
        module,
        game,
        lights,
        gpu: _,
        probe,
        levels,
        sun,
        sun_fit,
        weigh,
        no_even,
        fill_stored,
        floor,
        every_room,
        stored_backdrop,
        least,
        most,
        models_most,
        skylights,
        placeables,
        placeable_light,
        ambient_floor,
        sky_horizon,
        sky_mist,
        sky_least,
        sky_least_walls,
        sky_mist_gain,
        sky_least_undirected,
        open_sky,
        sky_rooms,
        sky_bounces,
        sky_bounce_gain,
        fingerprint,
        stamp,
        levels_of,
        share,
        ceiling,
        levels_out,
        gpu_fields: _,
        b_only,
        draft,
        indirect_sun,
        day,
        serve,
        bake_settings,
        out,
    } = args;
    if let Some(bake_toml) = bake_settings {
        return detail_bake::print_bake_settings(
            &discover(),
            &module,
            (game.as_deref(), profile),
            &bake_toml,
        );
    }
    if fingerprint || stamp.is_some() {
        return detail_bake::fingerprint(&discover(), &module, game.as_deref(), profile, stamp.as_deref());
    }
    let probe = match probe.as_deref().map(|text| {
        text.split_whitespace()
            .map(str::parse::<f32>)
            .collect::<Result<Vec<f32>, _>>()
    }) {
        None => None,
        Some(Ok(v)) if v.len() == 4 => {
            Some((bevy::math::Vec3::new(v[0], v[1], v[2]), v[3]))
        }
        Some(_) => {
            eprintln!("--probe: give x y z radius");
            return ExitCode::from(2);
        }
    };
    let shape = detail_bake::Sun {
        toward: bevy::math::Vec3::Z,
        colour: bevy::math::Vec3::ZERO,
        sky: bevy::math::Vec3::ZERO,
        second: None,
        width: None,
        horizon: sky_horizon,
        mist: sky_mist.max(0.0),
        least: sky_least.clamp(0.0, 2.0),
        least_walls: sky_least_walls.clamp(0.0, 1.0),
        mist_gain: sky_mist_gain.clamp(0.0, 8.0),
        least_undirected: sky_least_undirected,
    };
    let sun = match sun.as_deref().map(|text| shape.with_lights(text)) {
        None => None,
        Some(Some(sun)) => Some(sun),
        Some(None) => {
            eprintln!("--sun: give nine numbers, the way to the sun, its colour and the sky's, six more for a second sun, and one last for half the suns' width");
            return ExitCode::from(2);
        }
    };
    let lights = match lights {
        Some(lights) => lights,
        None if serve => std::path::PathBuf::new(),
        None => {
            eprintln!("detail-bake: give the fitted lights with --lights");
            return ExitCode::from(2);
        }
    };
    let levels_of = match levels_of.as_deref().map(|name| (name, detail_bake::LevelKind::named(name))) {
        None => None,
        Some((_, Some(of))) => Some(detail_bake::LevelsOf {
            of,
            share,
            ceiling,
            out: levels_out,
        }),
        Some((other, None)) => {
            eprintln!("--levels-of: give original, lit or live, not {other}");
            return ExitCode::from(2);
        }
    };
    if levels_of.is_some() && levels.is_some() {
        eprintln!("detail-bake: give --levels or --levels-of, not both");
        return ExitCode::from(2);
    }
    let day = match day.as_deref().map(detail_bake::Day::read).transpose() {
        Ok(day) => day,
        Err(error) => {
            eprintln!("--day: {error}");
            return ExitCode::from(2);
        }
    };
    let options = detail_bake::GpuOptions {
        probe,
        levels,
        sun,
        sun_fit,
        weigh,
        no_even,
        fill_stored,
        floor,
        every_room,
        stored_backdrop,
        least,
        most,
        models_most,
        skylights: (skylights.iter())
            .flat_map(|names| names.split_whitespace())
            .map(str::to_string)
            .collect(),
        placeables: placeables || placeable_light,
        placeable_light,
        ambient_floor,
        open_sky,
        sky_rooms: (sky_rooms.iter())
            .flat_map(|names| names.split(|c: char| c == ',' || c.is_whitespace()))
            .filter(|name| !name.is_empty())
            .map(str::to_ascii_lowercase)
            .collect(),
        sky_bounces: sky_bounces.map(|count| count as usize),
        sky_bounce_gain,
        levels_of,
        b_only,
        draft,
        indirect_sun,
        day,
    };
    if serve {
        return detail_bake::serve(
            &discover(),
            &module,
            (game.as_deref(), profile_path),
            &options,
        );
    }
    detail_bake::run(
        &discover(),
        &module,
        game.as_deref(),
        profile,
        &lights,
        &options,
        &out,
    )
}

/// The containment audit: where a player gets off the walkmesh by
/// walking and by each jump level; writes facts.json and audit.png.
#[derive(clap::Args)]
pub(crate) struct AuditArgs {
    #[command(flatten)]
    pub(crate) module: CollisionModule,
    /// Grid cell, metres
    #[arg(long, default_value_t = 0.5)]
    pub(crate) cell: f32,
    /// Which doors are open: `openable` (not static, not a module
    /// transition), `closed` or `all`
    #[arg(long, default_value = "openable")]
    pub(crate) doors: String,
    /// Regions to print
    #[arg(long, default_value_t = 40)]
    pub(crate) show: usize,
    /// Also draw zoom.png around x,y,radius (metres)
    #[arg(long, value_parser = parse_zoom)]
    pub(crate) zoom: Option<[f32; 3]>,
    /// Where the flood starts: `starts` (the module's entry and
    /// waypoints) or `walkmesh` (every in-bounds spot: stricter)
    #[arg(long, default_value = "starts")]
    pub(crate) seeds: String,
}

/// Runs `kjk collision audit`.
pub(crate) fn audit(
    args: AuditArgs,
    profile: Option<&kjk_game::profile::LoadedProfile>,
) -> ExitCode {
    let AuditArgs {
        module,
        cell,
        doors,
        show,
        zoom,
        seeds,
    } = args;
    let from_walkmesh = match seeds.as_str() {
        "starts" => false,
        "walkmesh" => true,
        other => {
            eprintln!("--seeds {other}: use starts or walkmesh");
            return ExitCode::from(2);
        }
    };
    let Some(doors) = doors_of(&doors) else {
        eprintln!("--doors {doors}: use openable, closed or all");
        return ExitCode::from(2);
    };
    collision_audit::run_with_profile(
        &discover(),
        &module.game,
        &module.module,
        module.clip(),
        &collision_audit::Options {
            cell,
            doors,
            show,
            zoom,
            from_walkmesh,
        },
        profile,
    )
}

/// `kjk collision` in a build with the editor's tools alone (no `probes`):
/// the containment audit.
#[derive(clap::Subcommand)]
pub(crate) enum CollisionTools {
    /// The containment audit: where a player gets off the walkmesh by
    /// walking and by each jump level; writes facts.json and audit.png.
    Audit(AuditArgs),
}
