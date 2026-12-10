//! The verbs that check and measure rather than play (`kjk sim`,
//! `kjk collision`, `kjk combat`, `kjk script`, ...): the `probes`
//! feature, on by default. A build without it (`--no-default-features`)
//! is the game alone.

use std::process::ExitCode;

use clap::Subcommand;
use vfs::Game;

use crate::*;

#[derive(Subcommand)]
pub(crate) enum Verb {
    /// Read every archive of an install and report what failed to parse.
    Check {
        /// k1, tsl or ja
        game: String,
    },
    /// Parse every copy of every data file and check write-back where supported.
    Formats {
        /// k1 or tsl
        game: String,
    },
    /// Render a tour of viewpoints headless into a contact sheet and compare
    /// with its previous run (default size 800x600).
    Tour {
        /// The tour file, e.g. tours/showcase.tour
        file: std::path::PathBuf,
        /// Only the stop, or the module, with this name
        #[arg(long)]
        only: Option<String>,
    },
    /// The whole-game check: every module of K1 and TSL (or one game)
    /// built, its scripts stepped headless, a frame rendered from its entry
    /// and its containment audited; a gallery page ranked worst first, bug
    /// lists, contact sheets and facts.json in one run folder (default
    /// frame size 640x360).
    Sweep {
        /// k1, tsl or all
        #[arg(default_value = "all")]
        game: String,
        /// Seconds of scripts stepped in each module
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        /// Only the modules whose names start so
        #[arg(long)]
        only: Option<String>,
        /// Modules built, rendered and audited at once
        #[arg(long, default_value_t = 4)]
        jobs: usize,
        /// Stages to leave out, comma-separated: scripts, render, audit
        #[arg(long, default_value = "")]
        skip: String,
    },
    /// Which basic clips every creature finds through its supermodel chain.
    Clips {
        /// k1 or tsl
        game: String,
    },
    /// How every module's rooms, doors and placeables would be drawn:
    /// surface kinds, lighting paths, env maps, and what is not handled.
    Materials {
        /// k1 or tsl
        game: String,
    },
    /// The rooms' own light in every area: the lamps by kind, the surfaces
    /// that glow, and the lightmap layouts (docs/LIGHTING-PLAN.md, step 7).
    /// Writes room-lights.json and room-lights.txt.
    RoomLights {
        /// k1, tsl or all
        #[arg(default_value = "all")]
        game: String,
        /// The folder the files are written to
        #[arg(long, default_value_os_t = room_lights::default_out())]
        out: std::path::PathBuf,
    },
    /// The kinds of light in every area: each glowing texture and each
    /// lamp model, how often it is used, what the files give it and where
    /// to look at it. Writes light-kinds.json, light-kinds.txt and a
    /// picture of each texture.
    LightKinds {
        /// k1, tsl or all
        #[arg(default_value = "all")]
        game: String,
        /// The folder the files are written to
        #[arg(long, default_value_os_t = light_kinds::default_out())]
        out: std::path::PathBuf,
    },
    /// Lights fitted to one area's lightmaps: the lamps and the glowing
    /// panels as candidates, their strengths solved to match the bake
    /// (docs/LIGHTING-PLAN.md, step 7c). Writes a JSON file, a text file
    /// and two pictures for each area of the module.
    RoomLightFit {
        /// The module, for example tar_m03ae
        module: String,
        /// k1 or tsl; both are searched when left out
        #[arg(long)]
        game: Option<String>,
        /// Take every glowing mesh of a room or a placeable as a panel, not
        /// only those that look like a light
        #[arg(long)]
        every_glow: bool,
        /// The folder the files are written to
        #[arg(long, default_value_os_t = room_light_fit::default_out())]
        out: std::path::PathBuf,
        /// Also try this many places for lights the files do not list
        #[arg(long, default_value_t = 0)]
        free: usize,
        /// How many of the free lights to keep
        #[arg(long, default_value_t = 80)]
        free_keep: usize,
        /// How much more a dark texel's error counts in the free lights'
        /// solve: its squared error over its light to this power
        #[arg(long, default_value_t = 0.0)]
        free_dark: f32,
        /// Find the area's lights for the game with the settings the
        /// cantina was judged with: 1000 places, 200 kept, dark power 1.
        /// Writes `<area>-game-lights.json` for KJK_FOUND_LIGHTS
        #[arg(long)]
        found: bool,
    },
    /// An area's lightmaps baked anew from the game's fitted lights, at
    /// four times their stored size, on the graphics card. Writes one PNG
    /// for each lightmap into two sets: a, the live look with shadows and
    /// bounced light, and b, the lamps alone, which the lighting download
    /// ships. The game shows b with KJK_FITTED_LIGHTS=baked
    DetailBake {
        /// The module, for example tar_m03ae
        module: String,
        /// k1 or tsl; both are searched when left out
        #[arg(long)]
        game: Option<String>,
        /// The fitted lights to bake from: a file the game writes when
        /// KJK_FITTED_DUMP names it. Every bake needs it
        #[arg(long, required_unless_present_any = ["fingerprint", "stamp"])]
        lights: Option<std::path::PathBuf>,
        /// The bake always runs on the graphics card. The flag is still
        /// taken, so older command lines keep working
        #[arg(long)]
        gpu: bool,
        /// Print what the texels near a place see of each
        /// light: "x y z radius" in metres
        #[arg(long)]
        probe: Option<String>,
        /// The levels the lamps-alone set b aims at: a file
        /// with one line for each room, its name and its mean stored level
        #[arg(long)]
        levels: Option<std::path::PathBuf>,
        /// The area's sun and sky for set b, nine numbers:
        /// the way to the sun "x y z", the stored level a surface facing
        /// the sun shows of it "r g b", and the same under the whole sky.
        /// Six more numbers give a second sun: its way and its colour.
        /// One last number is half the suns' width in radians, for sharp
        /// shadows
        #[arg(long, allow_hyphen_values = true)]
        sun: Option<String>,
        /// Print the ways to the sun that fit the stored
        /// lightmaps best
        #[arg(long)]
        sun_fit: bool,
        /// A room's level is its level where the game lights
        /// it today: each texel counts by its stored level
        #[arg(long)]
        weigh: bool,
        /// No room takes the even light: a room its lamps and
        /// the sun cannot bring to its level stays darker
        #[arg(long)]
        no_even: bool,
        /// A room its lamps cannot bring to its level takes its
        /// own stored light for the rest, and not an even light
        #[arg(long)]
        fill_stored: bool,
        /// Each texel of the lamps' set shows at least this
        /// share of its stored linear light in the game (`floor.txt`)
        #[arg(long)]
        floor: Option<f32>,
        /// Every room with a lightmapped mesh is baked, not
        /// only the rooms with a walkable face, as under a sun
        #[arg(long)]
        every_room: bool,
        /// A room with no walkable face shows its stored light in
        /// the lamps' set, and not twice it
        #[arg(long)]
        stored_backdrop: bool,
        /// The least a room's lamps are scaled by (0.5 when
        /// left out)
        #[arg(long)]
        least: Option<f32>,
        /// The most a room's lamps are scaled by (6 when left
        /// out)
        #[arg(long)]
        most: Option<f32>,
        /// With --sun, the meshes that send the sun's and the sky's light
        /// down into their room, by their node's name, with spaces between
        #[arg(long)]
        skylights: Option<String>,
        /// The placeables block the rays where they rest, so they
        /// cast their shadows into the lightmaps. Skinned and dangling meshes
        /// do not
        #[arg(long)]
        placeables: bool,
        /// Each vertex of a placeable's mesh that is not skinned
        /// and does not dangle is lit as a texel is, into placeables.txt of
        /// the lamps' set. It implies --placeables
        #[arg(long)]
        placeable_light: bool,
        /// Minimum linear radiance floor in deep crevices for set `b` `.klm`
        /// lightmaps (0.0 leaves areas dark where 3-bounce GI reaches zero)
        #[arg(long, default_value_t = 0.0)]
        ambient_floor: f32,
        /// Bake nothing. Print the fingerprint of each of the module's
        /// areas in the game files as they are now: the format, and the
        /// digests of the rooms and of the placeables. The game compares it
        /// with fingerprint.txt in a bake's folder
        #[arg(long)]
        fingerprint: bool,
        /// Bake nothing. Write fingerprint.txt into this folder of
        /// lightmaps baked earlier, from the game files as they are now.
        /// This is right only when the game files are still the ones the
        /// bake was made from. Over other files the game would then show a
        /// bake that does not fit them
        #[arg(long)]
        stamp: Option<std::path::PathBuf>,
        /// The folder the files are written to
        #[arg(long, default_value_os_t = detail_bake::default_out())]
        out: std::path::PathBuf,
    },
    /// KOTOR's screens without a window: the UI's probes, one layout
    /// drawn to a PNG, a sweep of every layout, a contact sheet.
    Gui {
        #[command(subcommand)]
        verb: GuiVerb,
    },
    /// The sim funnel: determinism, record and replay, saves, tick
    /// rates, and a live view that reads snapshots only.
    Sim {
        #[command(subcommand)]
        verb: SimVerb,
    },
    /// A module's collision: what it is built from, trace probes,
    /// and the containment audit.
    Collision {
        #[command(subcommand)]
        verb: CollisionVerb,
    },
    /// Player movement: JA's movement on the collision contract,
    /// measured and walked without a window.
    Move {
        #[command(subcommand)]
        verb: MoveVerb,
    },
    /// Module installs: plans, commits, announcements, and runs that
    /// go between modules and count what is left behind.
    Lifecycle {
        #[command(subcommand)]
        verb: LifecycleVerb,
    },
    /// Combat: a module's creatures as combat reads them, and a
    /// fight stepped without a window.
    Combat {
        #[command(subcommand)]
        verb: CombatVerb,
    },
    /// The network layer: its probes and the snapshot codec's
    /// measures.
    Net {
        #[command(subcommand)]
        verb: NetVerb,
    },
    /// A module played headless goal by goal: walking to what a goal
    /// names, using it, answering, fighting, on into the next module; a
    /// goal not met in time is a blocker (`playthrough.rs`)
    Playthrough {
        /// k1 or tsl
        game: String,
        module: String,
        /// The goals, `;` or new lines between them, or a file of them
        route: String,
        /// Arrive at this door or waypoint (by tag)
        #[arg(long)]
        arrive: Option<String>,
        /// The player's sheet, as `kjk play --class`
        #[arg(long, default_value = "soldier")]
        class: String,
        /// A script global set before the first step, NAME=NUMBER;
        /// repeatable
        #[arg(long = "global", value_parser = by_hand::parse_global)]
        globals: Vec<(String, i32)>,
        /// A script of the first module run for the player at the end of
        /// the first step, as `kjk play --run`; repeatable
        #[arg(long = "run")]
        scripts: Vec<String>,
        /// The first module's creatures with this tag in the party, as
        /// `kjk play --follow`; repeatable
        #[arg(long = "follow")]
        followers: Vec<String>,
        /// How long each goal may take (seconds of play)
        #[arg(long, default_value_t = 90)]
        goal_seconds: u64,
        /// The player never drops below 1 HP (the sheet's immortal flag): a
        /// walk that tests what the scripts do, not the fights' balance
        #[arg(long)]
        god: bool,
        /// The player's blows count ten times over, in KOTOR 2 each with the
        /// greatest chance to hit: a playtest's fights end quickly (a test
        /// aid, as `--god`)
        #[arg(long)]
        mighty: bool,
        /// The player's blows count once, though the checkpoint was made
        /// with `--mighty`: a run that measures the fights (`facts.json`'s
        /// `fights`, each beside KOTOR's forecast for it)
        #[arg(long, conflicts_with = "mighty")]
        fair: bool,
        /// From a checkpoint: the player's character made again by
        /// `--build`'s creation, wearing the build's `wear` items for its
        /// level, and its levels taken again by the build's plan before
        /// the first goal (the balance bench's reference character; the
        /// story's state is the checkpoint's)
        #[arg(long, requires = "build")]
        remake: bool,
        /// Starts from a checkpoint made with other level data than this
        /// build's (a dev aid while the chain is remade: the checkpoint's
        /// module takes this build's data, the other modules it left are
        /// met anew; not the run the chain would have made)
        #[arg(long)]
        stale: bool,
        /// Every conversation line heard out (by default the player clicks
        /// past each, as a player skips dialogue)
        #[arg(long)]
        listen: bool,
        /// This conversation's lines heard out, the others clicked past
        /// (a route's own bot presses on through a long `--listen`);
        /// repeatable
        #[arg(long = "listen-to")]
        listen_to: Vec<String>,
        /// The player's rank in a skill, NAME=RANK, as `kjk play --skill`;
        /// repeatable
        #[arg(long = "skill", value_parser = by_hand::parse_skill)]
        skills: Vec<(usize, u8)>,
        #[command(flatten)]
        blocks: Blocks,
        /// The folder the route's `save` goals write their checkpoints to
        /// (default kjk-artifacts/checkpoints/GAME)
        #[arg(long)]
        save_to: Option<std::path::PathBuf>,
        /// `chaos`: two phantom guests fly remote droids at random, every
        /// button of their kit pressed; the story kept as a plain run's
        #[arg(long, value_parser = ["chaos"])]
        droids: Option<String>,
        /// A build file (`playthrough::build`): the character a new game
        /// makes through character creation, and the plan its level-ups
        /// follow
        #[arg(long)]
        build: Option<std::path::PathBuf>,
        /// Play the route in a 2-seat co-op session over simulated network
        /// conditions (`playthrough::coop`), Seat 0 and Seat 1 taking turns
        #[arg(long, conflicts_with = "droids")]
        coop: bool,
        /// Network conditions between host and guest under `--coop`
        #[arg(long, default_value = crate::playthrough::coop::DEFAULT_NETEM)]
        coop_netem: String,
        /// Play with the Classic KOTOR combat mod loaded
        /// (`profiles/classic-GAME.toml`). The player's party fights every
        /// other fight in classic real time with pause and the rest in the
        /// action combat, and a few fights switch mode halfway through
        /// (`playthrough::hybrid`). Checkpoints are kept under
        /// `kjk-artifacts/checkpoints/<game>-hybrid/`
        #[arg(long, conflicts_with_all = ["droids", "coop"])]
        hybrid: bool,
    },
    /// A game's routes (`data/routes/<game>/`) played through as the chain
    /// they make, each from the checkpoint its header names, the branches
    /// beside the main way (`chain.rs`); logs, checkpoints and facts.json in
    /// one run folder, the checkpoints of each route met kept for the next
    /// run, an identical route's rerun taken from the cache
    Chain {
        /// k1 or tsl
        game: String,
        /// Routes by file name, each with every route after it; none, all
        routes: Vec<String>,
        /// The routes named (none: all) each alone, from the checkpoint kept
        /// for it (the last met run of the route before it saved it), all at
        /// once as the jobs allow; `--quick` with none named: every route
        /// so, a signal in minutes (the serial chain stays the merge gate)
        #[arg(long, visible_alias = "quick")]
        alone: bool,
        /// Playthroughs at once (default: half the cores)
        #[arg(long)]
        jobs: Option<usize>,
        #[command(flatten)]
        blocks: Blocks,
        /// How long each goal may take (default: the playthrough's)
        #[arg(long)]
        goal_seconds: Option<u64>,
        /// Every route with `--mighty`, beside its header's flags
        #[arg(long)]
        mighty: bool,
        /// Every route with this skill rank, NAME=RANK, as `playthrough
        /// --skill`; repeatable
        #[arg(long = "skill")]
        skills: Vec<String>,
        /// Without the game's chain flags (`data/routes/GAME/chain.flags`,
        /// k1's `--mighty --skill security=2`): each route with its
        /// header's flags and those given here only
        #[arg(long)]
        bare: bool,
        /// Every route played, none taken from the cache of identical runs
        /// (same binary, game data, start checkpoint, route and flags)
        #[arg(long)]
        no_cache: bool,
        /// Each route's command and whether the cache has its outcome;
        /// nothing played
        #[arg(long)]
        dry_run: bool,
        /// The checkpoints `data/routes/GAME/saves.list` names written as
        /// saves (k1-01, k1-02, ...) from a worktree too; the main checkout
        /// always writes them
        #[arg(long)]
        saves: bool,
        /// `chaos`: every route alone, from the plain chain's checkpoint,
        /// with two chaos droids; its story changes at every module left,
        /// against the last plain chain's, listed for review
        #[arg(long, value_parser = ["chaos"])]
        droids: Option<String>,
        /// Play every route in a 2-seat co-op session (`--coop-netem`),
        /// keeping checkpoints under `kjk-artifacts/checkpoints/<game>-coop/`
        #[arg(long, conflicts_with = "droids")]
        coop: bool,
        /// Network conditions between host and guest under `--coop`
        #[arg(long, default_value = crate::playthrough::coop::DEFAULT_NETEM)]
        coop_netem: String,
        /// Every route played with `--hybrid`: the Classic KOTOR combat mod
        /// loaded, and the party's fights alternating between classic
        /// real time with pause and the action combat. Checkpoints are kept
        /// under `kjk-artifacts/checkpoints/<game>-hybrid/`
        #[arg(long, conflicts_with_all = ["droids", "coop"])]
        hybrid: bool,
    },
    /// Conversations: a module's DLGs, and conversations run headless
    Dialogue {
        #[command(subcommand)]
        verb: DialogueVerb,
    },
    /// Starts the original KOTOR 1 or KOTOR 2 with `kjk play`'s start
    /// options, to see whether a bug seen in kjk is in the original game
    /// too. The game is the one whose modules hold --stage. The game goes
    /// from its main menu to the module by itself, with its default player.
    /// The tool writes scripts into a copy of the game. It turns the cheat
    /// console on and runs the game in a window. Only the Mac ports on macOS
    /// and the Windows builds on Windows are handled. A run on Linux, or
    /// under Wine, is not
    Original {
        #[command(flatten)]
        start: Box<crate::cli_play::Start>,
        #[command(flatten)]
        run: OriginalRun,
    },
    /// Scripts: the games' compiled scripts and the routines they call
    Script {
        #[command(subcommand)]
        verb: ScriptVerb,
    },
    /// The co-op remote droid: its duel census (every module's scripted
    /// rounds and whether a protection the droid's gate reads covers each)
    Remote {
        #[command(subcommand)]
        verb: RemoteVerb,
    },
    /// The frame rate of fixed scenes (`bench::SCENES`) in a 1920x1080
    /// window with v-sync off, a settings preset over the defaults: mean,
    /// p50, p95, p99 frame time, the main and render schedules' CPU and
    /// the views per frame, a line of JSON per scene in
    /// `kjk-artifacts/bench/LABEL/results.jsonl` beside each scene's last
    /// frame
    Bench {
        /// Another `kjk` to measure (a release's), run from here
        #[arg(long)]
        exe: Option<std::path::PathBuf>,
        /// `default`, `low` (no MSAA, no shadows) or `high`. Also
        /// `shadows-off`, `shadows-hard` and `shadows-soft`, then
        /// `shadows-ultra` and `shadows-high-taa` over TAA, and `classic`
        /// and `enhanced` for the Lighting setting. `effects-high` and
        /// `effects-low` set the Effects Quality setting alone. `ao-off`
        /// and `ao-on` set Ambient Occlusion alone, over TAA and Enhanced
        /// lighting. `cloth-off`, `cloth-low`, `cloth-medium` and
        /// `cloth-high` set Cloth Physics alone. `taa`,
        /// `taa-quality`, `taa-balanced`, `taa-performance`,
        /// `taa-ultra-performance` and `dlss-performance` set the
        /// anti-aliasing alone. `taa-sharpen-off` is `taa` with the
        /// Sharpening setting off
        #[arg(long, default_value = "default")]
        preset: String,
        /// Only these scenes (a comma list); all but the held-out ones
        /// (`Scene::held_out`) by default
        #[arg(long, value_delimiter = ',')]
        scenes: Vec<String>,
        /// Seconds after the world is up before measuring
        #[arg(long, default_value_t = 5)]
        warmup: u32,
        /// Seconds measured
        #[arg(long, default_value_t = 20)]
        seconds: u32,
        /// Seconds a dump's window covers
        #[arg(long, default_value_t = 5)]
        window: u32,
        /// The results' folder name
        #[arg(long, default_value = "bench")]
        label: String,
        /// Append the results' lines here instead
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Keep each scene's Perfetto trace (`KJK_PERF=1`) beside its results
        #[arg(long)]
        trace: bool,
        /// Time the render passes on the GPU (`KJK_GPU_TIMES=1`): the
        /// shadow maps and main passes, in the table and the results
        #[arg(long)]
        gpu: bool,
        /// Run each scene with no window. Its frames are not paced, so it
        /// measures the frame rate as a run in a window does
        #[arg(long)]
        headless: bool,
    },
    /// How far two pictures of one size differ: the largest and the mean
    /// difference of a channel, and the share of pixels that changed. Two
    /// pictures of one scene under two settings are compared this way
    ComparePictures {
        first: std::path::PathBuf,
        second: std::path::PathBuf,
        /// A second picture taken the same way as the first. Only the
        /// pixels that are exactly the same in both are compared. This
        /// leaves out whatever moved between the two runs
        #[arg(long)]
        still: Option<std::path::PathBuf>,
        /// Compare only the channels whose value in the first picture is
        /// at most this, of 255
        #[arg(long, default_value_t = 255)]
        up_to: u8,
        /// Write a picture of the differences here
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Launches `kjk play` headless a few times and tables where each
    /// launch's time went (its loading phases, and when it was loaded, built,
    /// spawned and warmed), for finding and watching load costs
    LaunchReport {
        /// The stage, as `play --stage` takes it
        #[arg(long, default_value = "end_m01aa")]
        stage: String,
        /// How many launches
        #[arg(long, default_value_t = 3)]
        runs: usize,
    },
    /// A sim package driven through its public API, one record a step,
    /// floats as bits (`docs/EQUIVALENCE.md`): from scenario files (or folders
    /// of them), or `random`, the package's seeded generator
    Trace {
        /// m1 movement, m2 saber move table, m3 weapon step (m4, m5 to come)
        pkg: String,
        /// Scenario files or folders, or `random`
        #[arg(required = true)]
        source: Vec<std::path::PathBuf>,
        /// The first seed of `random`
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Seeds of `random` in a row from `--seed`
        #[arg(long, default_value_t = 1)]
        seeds: u64,
        /// Steps (queries) per seed of `random`
        #[arg(long, default_value_t = 10_000)]
        n: u64,
        /// The trace file written
        #[arg(long)]
        out: std::path::PathBuf,
        /// Also write the scenarios run as a scenario file (a random
        /// divergence kept as a named scenario)
        #[arg(long)]
        emit: Option<std::path::PathBuf>,
    },
    /// The first difference between two traces (expected, actual): its
    /// scenario, step, field and the ten records before it; fails on any
    TraceDiff {
        expected: std::path::PathBuf,
        actual: std::path::PathBuf,
    },
}

/// Where a run stops: at its first blocked goal, by default (each goal
/// after it would spend `--goal-seconds`, and in a chain no route starts
/// after it), or not.
#[derive(clap::Args)]
pub(crate) struct Blocks {
    /// Play on past a blocked goal: every goal after it tried, and in a
    /// chain every route whose checkpoint was saved (by default a run stops
    /// at its first block)
    #[arg(long, overrides_with = "fail_fast")]
    keep_going: bool,
    /// The default (kept so older command lines run); undoes an earlier
    /// `--keep-going`
    #[arg(long, hide = true, overrides_with = "keep_going")]
    fail_fast: bool,
}

impl Blocks {
    pub(crate) fn fail_fast(&self) -> bool {
        self.fail_fast || !self.keep_going
    }
}

pub(crate) fn run(verb: Verb, size: Option<(u32, u32)>) -> ExitCode {
    match verb {
        Verb::Trace {
            pkg,
            source,
            seed,
            seeds,
            n,
            out,
            emit,
        } => {
            let options = sim::trace::Options {
                seed,
                seeds,
                n,
                emit,
            };
            trace_verbs::trace(&pkg, &source, &options, &out)
        }
        Verb::TraceDiff { expected, actual } => trace_verbs::diff(&expected, &actual),
        Verb::Check { game } => check::run(&discover(), &game),
        Verb::Formats { game } => formats::run(&discover(), &game),
        Verb::Materials { game } => materials::run(&discover(), &game),
        Verb::RoomLights { game, out } => room_lights::run(&discover(), &game, &out),
        Verb::LightKinds { game, out } => light_kinds::run(&discover(), &game, &out),
        Verb::RoomLightFit {
            module,
            game,
            every_glow,
            out,
            free,
            free_keep,
            free_dark,
            found,
        } => room_light_fit::run(
            &discover(),
            &module,
            game.as_deref(),
            every_glow,
            &out,
            if found && free == 0 {
                (1000, 200, 1.0)
            } else {
                (free, free_keep, free_dark)
            },
        ),
        Verb::DetailBake {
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
            skylights,
            placeables,
            placeable_light,
            ambient_floor,
            fingerprint,
            stamp,
            out,
        } => {
            if fingerprint || stamp.is_some() {
                return detail_bake::fingerprint(&discover(), &module, game.as_deref(), stamp.as_deref());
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
            let sun = match sun.as_deref().map(|text| {
                text.split_whitespace()
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<f32>, _>>()
            }) {
                None => None,
                Some(Ok(v)) if matches!(v.len(), 9 | 10 | 15 | 16) => {
                    let three = |at: usize| bevy::math::Vec3::new(v[at], v[at + 1], v[at + 2]);
                    // A last number on its own is half the suns' width.
                    let width = (v.len() % 3 == 1).then(|| v[v.len() - 1]);
                    let v = &v[..v.len() - usize::from(width.is_some())];
                    Some(detail_bake::Sun {
                        toward: three(0).normalize_or_zero(),
                        colour: three(3),
                        sky: three(6),
                        second: (v.len() == 15).then(|| (three(9).normalize_or_zero(), three(12))),
                        width,
                    })
                }
                Some(_) => {
                    eprintln!("--sun: give nine numbers, the way to the sun, its colour and the sky's, six more for a second sun, and one last for half the suns' width");
                    return ExitCode::from(2);
                }
            };
            let Some(lights) = lights else {
                eprintln!("detail-bake: give the fitted lights with --lights");
                return ExitCode::from(2);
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
                skylights: (skylights.iter())
                    .flat_map(|names| names.split_whitespace())
                    .map(str::to_string)
                    .collect(),
                placeables: placeables || placeable_light,
                placeable_light,
                ambient_floor,
            };
            detail_bake::run(&discover(), &module, game.as_deref(), &lights, &options, &out)
        }
        Verb::Clips { game } => clips::run(&discover(), &game),
        Verb::Sweep {
            game,
            seconds,
            only,
            jobs,
            skip,
        } => {
            let games = match game.as_str() {
                "all" => vec![Game::Kotor1, Game::Kotor2],
                key => match Game::from_key(key).filter(|game| *game != Game::JediAcademy) {
                    Some(game) => vec![game],
                    None => {
                        eprintln!("{key}: use k1, tsl or all");
                        return ExitCode::from(2);
                    }
                },
            };
            let skip: Vec<&str> = skip.split(',').map(str::trim).collect();
            if let Some(stage) = skip
                .iter()
                .find(|stage| !["", "scripts", "render", "audit"].contains(stage))
            {
                eprintln!("--skip {stage}: use scripts, render or audit");
                return ExitCode::from(2);
            }
            game_sweep::sweep(
                &discover(),
                &game_sweep::Options {
                    games,
                    seconds,
                    only,
                    size: size.unwrap_or((640, 360)),
                    jobs,
                    scripts: !skip.contains(&"scripts"),
                    render: !skip.contains(&"render"),
                    audit: !skip.contains(&"audit"),
                },
            )
        }
        Verb::Tour { file, only } => tour::run(
            &discover(),
            &file,
            size.unwrap_or((800, 600)),
            only.as_deref(),
        ),
        Verb::Gui { verb } => match verb {
            GuiVerb::Probes => gui_verbs::probes(),
            GuiVerb::Render {
                game,
                name,
                out,
                skinned,
            } => gui_verbs::render(
                &discover(),
                &game,
                &name,
                skinned,
                size.unwrap_or((1280, 960)),
                out,
            ),
            GuiVerb::Screen {
                game,
                name,
                steps,
                out,
                file,
                error,
            } => gui_verbs::screen(
                &discover(),
                (&game, &name),
                (&steps, error),
                size.unwrap_or((1280, 960)),
                (out, file.as_deref()),
            ),
            GuiVerb::Sweep { game, out } => gui_verbs::sweep(&discover(), game.as_deref(), out),
            GuiVerb::Sheet { game, out } => gui_verbs::sheet(&discover(), &game, out),
            GuiVerb::Monkey {
                game,
                first,
                seeds,
                steps,
            } => gui_monkey::monkey(&discover(), &game, first, seeds, steps),
            GuiVerb::Catalogue {
                story,
                at,
                game,
                cmds,
                headless,
            } => match gui_catalogue::start(story.as_deref(), &at, game.as_deref()) {
                Ok(start) => play(
                    cmds.as_deref().unwrap_or(""),
                    headless,
                    size.unwrap_or(scene::HEADLESS_SIZE),
                    runtime::Scene::Catalogue(Box::new(start)),
                ),
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::from(2)
                }
            },
            GuiVerb::Census { out } => gui_catalogue::census(&discover(), out),
            GuiVerb::Captures { rewrite } => gui_catalogue::captures(&discover(), rewrite),
            GuiVerb::Fonts { game } => gui_catalogue::fonts(&discover(), game.as_deref()),
            GuiVerb::LayoutText { game, name } => {
                gui_catalogue::layout_text(&discover(), &game, &name)
            }
            GuiVerb::List { json } => gui_catalogue::list(json),
            GuiVerb::Show { module } => gui_catalogue::show(&module),
            GuiVerb::Story {
                module,
                story,
                at,
                input,
                game,
                out,
                watch,
            } => gui_catalogue::story(
                &discover(),
                &gui_catalogue::Choice {
                    module: &module,
                    story: story.as_deref(),
                    size: at,
                    input,
                    game,
                },
                out,
                watch,
            ),
        },
        Verb::Sim { verb } => sim(verb, size.unwrap_or(scene::HEADLESS_SIZE)),
        Verb::Playthrough {
            game,
            module,
            route,
            arrive,
            class,
            globals,
            scripts,
            followers,
            goal_seconds,
            god,
            mighty,
            fair,
            remake,
            stale,
            listen,
            listen_to,
            skills,
            blocks,
            save_to,
            droids,
            build,
            coop,
            coop_netem,
            hybrid,
        } => {
            if coop && let Err(error) = net::netem::Conditions::parse(&coop_netem) {
                eprintln!("--coop-netem: {error}");
                return ExitCode::from(2);
            }
            let build = match build.as_deref().map(std::fs::read_to_string).transpose() {
                Ok(build) => build,
                Err(error) => {
                    eprintln!("--build: {error}");
                    return ExitCode::from(2);
                }
            };
            // A file of goals, or the goals themselves.
            let path = std::path::Path::new(&route);
            let route = match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) if route.contains('/') || route.ends_with(".txt") => {
                    eprintln!("{route}: {error}");
                    return ExitCode::from(2);
                }
                Err(_) => route,
            };
            let god = if god {
                sim::combat::sheet::flags::IMMORTAL
            } else {
                0
            } | if mighty {
                sim::combat::sheet::flags::MIGHTY
            } else {
                0
            };
            match player_sheet(&class).map(|sheet| sim::combat::Sheet {
                flags: sheet.flags | god,
                ..by_hand::with_skills(sheet, &skills)
            }) {
                Ok(sheet) => playthrough::run(
                    &discover(),
                    &playthrough::Options {
                        game,
                        module,
                        arrive,
                        route,
                        sheet,
                        globals,
                        scripts,
                        followers,
                        goal_seconds,
                        fair,
                        remake,
                        stale,
                        listen,
                        listen_to,
                        fail_fast: blocks.fail_fast(),
                        save_to,
                        droids: droids.is_some(),
                        build,
                        coop,
                        coop_netem,
                        hybrid,
                    },
                ),
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::from(2)
                }
            }
        }
        Verb::Chain {
            game,
            routes,
            alone,
            jobs,
            blocks,
            goal_seconds,
            mighty,
            skills,
            bare,
            no_cache,
            dry_run,
            saves,
            droids,
            coop,
            coop_netem,
            hybrid,
        } => {
            if coop && let Err(error) = net::netem::Conditions::parse(&coop_netem) {
                eprintln!("--coop-netem: {error}");
                return ExitCode::from(2);
            }
            chain::run(
                &discover(),
                &chain::Options {
                    game,
                    routes,
                    alone,
                    jobs: jobs.unwrap_or_else(|| {
                        std::thread::available_parallelism().map_or(2, |cores| cores.get() / 2)
                    }),
                    fail_fast: blocks.fail_fast(),
                    goal_seconds,
                    mighty,
                    skills,
                    bare,
                    cache: !no_cache,
                    dry_run,
                    saves,
                    droids: droids.is_some(),
                    coop,
                    coop_netem,
                    hybrid,
                },
            )
        }
        Verb::Dialogue { verb } => match verb {
            DialogueVerb::Show {
                game,
                module,
                dialog,
            } => dialogue_verbs::show(&discover(), &game, &module, dialog.as_deref()),
            DialogueVerb::Run {
                game,
                module,
                seconds,
                picks,
                arrive,
                globals,
                made,
                by_hand,
            } => {
                let ByHand {
                    skills,
                    feats: _,
                    powers: _,
                    force_points: _,
                    items,
                    talk,
                    dialog,
                    party,
                } = *by_hand;
                dialogue_verbs::run(
                    &discover(),
                    &game,
                    &module,
                    &dialogue_verbs::Run {
                        seconds,
                        picks,
                        arrive,
                        globals,
                        talk: by_hand::talk(talk, dialog),
                        skills,
                        items,
                        made,
                        party,
                        read_ms: 0,
                        placed_party: Vec::new(),
                    },
                )
            }
            DialogueVerb::Sweep { game, module } => {
                scene_sweep::sweep(&discover(), &game, &module, size)
            }
            DialogueVerb::Motion { game, modules } => {
                crate::motion::sweep(&discover(), &game, &modules)
            }
            DialogueVerb::Moves { game, modules } => {
                crate::nav_scorecard::moves(&discover(), &game, &modules)
            }
            DialogueVerb::Check {
                game,
                modules,
                jobs,
                positions,
                scorecard,
                compare,
                report,
            } => scene_check::check(
                &discover(),
                &game,
                &modules,
                jobs.unwrap_or_else(|| {
                    std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).max(1))
                }),
                positions,
                scorecard.as_deref(),
                compare.as_deref(),
                report.as_deref(),
            ),
        },
        Verb::Remote {
            verb: RemoteVerb::Census { game },
        } => remote_census::census(&discover(), &game),
        Verb::Bench {
            exe,
            preset,
            scenes,
            warmup,
            seconds,
            window,
            label,
            out,
            trace,
            gpu,
            headless,
        } => bench::bench(bench::BenchOptions {
            exe,
            preset,
            scenes,
            warmup,
            seconds,
            window,
            label,
            out,
            trace,
            gpu,
            // The frame's size from `--size`, in place of the presets'
            // 1920x1080.
            size: size.map(|(width, height)| format!("{width}x{height}")),
            headless,
        }),
        Verb::ComparePictures {
            first,
            second,
            still,
            up_to,
            out,
        } => bench::compare_pictures(
            &first,
            &second,
            &bench::CompareOptions { still, up_to, out },
        ),
        Verb::LaunchReport { stage, runs } => launch_report::launch_report(&stage, runs),
        Verb::Original { start, run } => {
            original_verbs::original(&discover(), *start, &run.options())
        }
        Verb::Script { verb } => match verb {
            ScriptVerb::Dis {
                game,
                script,
                module,
            } => script_verbs::dis(&discover(), &game, &script, module.as_deref()),
            ScriptVerb::Check { game, unbound } => {
                script_verbs::check(&discover(), &game, unbound)
            }
            ScriptVerb::Probes => script_verbs::probes(),
            ScriptVerb::Effects { game, module } => {
                effects_verbs::effects(&discover(), &game, &module)
            }
            ScriptVerb::Items { game, module } => {
                inventory_verbs::items(&discover(), &game, &module)
            }
            ScriptVerb::Loot { game, module } => loot_verbs::loot(&discover(), &game, &module),
            ScriptVerb::Party { game, module } => party_verbs::party(&discover(), &game, &module),
            ScriptVerb::Equip {
                game,
                module,
                container,
            } => equip_verbs::equip(&discover(), &game, &module, &container),
            ScriptVerb::Security {
                game,
                module,
                door,
                ranks,
            } => security_verbs::security(&discover(), &game, &module, door.as_deref(), ranks),
            ScriptVerb::Traps { game, module } => traps_verbs::traps(&discover(), &game, &module),
            ScriptVerb::Locks { game } => lock_census::census(&discover(), &game),
            ScriptVerb::Mines { game } => traps_verbs::mine_census(&discover(), &game),
            ScriptVerb::Stores {
                game,
                module,
                opens,
            } => merchant_verbs::stores(&discover(), &game, &module, &opens),
            ScriptVerb::Journal { game, module } => {
                journal_verbs::journal(&discover(), &game, &module)
            }
            ScriptVerb::Levels { game, module } => {
                levels_verbs::levels(&discover(), &game, &module)
            }
            ScriptVerb::Xp { game, module } => xp_verbs::xp(&discover(), &game, &module),
            ScriptVerb::Routines { game, module } => {
                routines_verbs::routines(&discover(), &game, &module)
            }
            ScriptVerb::Fighting { game, module } => {
                fight_routines_verbs::fighting(&discover(), &game, &module)
            }
            ScriptVerb::Sweep {
                game,
                seconds,
                only,
            } => sweep_verbs::sweep(&discover(), &game, seconds, only.as_deref()),
            ScriptVerb::Impacts {
                game,
                levels,
                modifiers,
            } => {
                let casters: Vec<impact_verbs::Caster> = levels
                    .iter()
                    .zip(&modifiers)
                    .map(|(&level, &modifier)| impact_verbs::Caster { level, modifier })
                    .collect();
                impact_verbs::impacts(&discover(), &game, &casters)
            }
            ScriptVerb::Coverage {
                game,
                module,
                seconds,
                trace,
                walk,
                frames,
                jedi,
            } => {
                let walk = match walk.as_deref() {
                    None => None,
                    Some(&[x, y]) => Some([x, y]),
                    Some(_) => {
                        eprintln!("--walk takes x,y");
                        return ExitCode::FAILURE;
                    }
                };
                let options = script_verbs::Coverage {
                    seconds,
                    trace,
                    walk,
                    frames,
                    jedi,
                };
                script_verbs::coverage(&discover(), &game, &module, &options)
            }
            ScriptVerb::Run { game, only } => {
                script_verbs::run(&discover(), &game, only.as_deref())
            }
        },
        Verb::Move { verb } => match verb {
            MoveVerb::Run {
                stage,
                arrive,
                moves,
            } => {
                let discovery = discover();
                let (table, note) = stage::anims(&discovery);
                match stage::Stage::named(
                    &discovery,
                    &stage,
                    arrive.as_deref(),
                    std::sync::Arc::new(table),
                    false,
                    1,
                    1,
                ) {
                    Ok(stage) => move_verbs::run(&stage, &note, &moves),
                    Err(error) => {
                        eprintln!("{error}");
                        ExitCode::from(2)
                    }
                }
            }
            MoveVerb::Measure => move_verbs::measure(stage::anims(&discover())),
            MoveVerb::Trig => move_verbs::trig(),
            MoveVerb::Pace {
                game,
                only,
                seconds,
                follow,
            } => pace_verbs::pace(&discover(), &game, seconds, only.as_deref(), &follow),
        },
        Verb::Collision { verb } => collision(verb),
        Verb::Combat { verb } => match verb {
            CombatVerb::Roster { game, module } => {
                combat_verbs::roster(&discover(), &game, &module)
            }
            CombatVerb::Bodies { game } => combat_verbs::bodies(&discover(), &game),
            CombatVerb::Feats { game, module } => {
                feats_verbs::feats(&discover(), &game, &module)
            }
            CombatVerb::Fight {
                game,
                module,
                arrive,
                seconds,
                hostile,
                ally,
                scripts,
            } => combat_verbs::fight(
                &discover(),
                &game,
                &module,
                arrive.as_deref(),
                seconds,
                (&hostile, &ally),
                &scripts,
            ),
            CombatVerb::Coop {
                game,
                module,
                arrive,
                seconds,
                hostile,
                follow,
            } => coop_fight_verbs::coop(
                &discover(),
                &game,
                &module,
                arrive.as_deref(),
                seconds,
                (&hostile, &follow),
            ),
            CombatVerb::Brawls {
                game,
                modules,
                seconds,
            } => brawl_verbs::brawls(&discover(), &game, &modules, seconds),
            CombatVerb::Force {
                game,
                module,
                target,
                drained,
            } => force_verbs::force(&discover(), &game, &module, &target, &drained),
            CombatVerb::Damage { game, module } => {
                damage_verbs::damage(&discover(), &game, &module)
            }
            CombatVerb::Grenades {
                game,
                module,
                target,
            } => grenades_verbs::grenades(&discover(), &game, &module, &target),
            CombatVerb::Items {
                game,
                module,
                target,
            } => items_verbs::items(&discover(), &game, &module, &target),
            CombatVerb::Worked => worked_verbs::worked(&discover()),
            CombatVerb::Stealth { game, module } => {
                stealth_verbs::stealth(&discover(), &game, &module)
            }
            CombatVerb::Specials {
                game,
                module,
                target,
            } => specials_verbs::specials(&discover(), &game, &module, &target),
            CombatVerb::Lag {
                game,
                module,
                arrive,
                runner,
            } => lag_verbs::lag(&discover(), &game, &module, Some(&arrive), &runner),
            CombatVerb::Encounters {
                game,
                module,
                players,
            } => encounter_verbs::encounters(&discover(), &game, &module, players),
            CombatVerb::Ai {
                game,
                module,
                arrive,
                seconds,
                hostile,
                companion,
            } => ai_verbs::ai(
                &discover(),
                &game,
                &module,
                arrive.as_deref(),
                seconds,
                &hostile,
                &companion,
            ),
            CombatVerb::Saber => saber_verbs::saber_moves(&discover()),
            CombatVerb::Duel { only } => duel_verbs::duel(&discover(), &only),
            CombatVerb::DuelLag { seconds, seeds } => {
                duel_lag_verbs::duel_lag(&discover(), seconds, seeds)
            }
            CombatVerb::Balance(options) => balance_verbs::balance(&discover(), &options),
            CombatVerb::Bosses { verb } => boss_verbs::bosses(&discover(), &verb),
        },
        Verb::Net { verb } => match verb {
            NetVerb::Probes => net_verbs::probes(),
            NetVerb::Feel { host, player } => net_feel_verb::feel_verb(&host, &player),
            NetVerb::Margins { seconds, rtt, only } => {
                net_margins_verb::margins(seconds, &rtt, only.as_deref())
            }
            NetVerb::Codec => net_codec_verb::codec(&discover()),
            NetVerb::Bandwidth {
                recording,
                every,
                back,
                sample,
            } => net_bandwidth_verb::bandwidth(&discover(), &recording, (every, &back, sample)),
            NetVerb::Session { only, soak_minutes } => {
                net_session_verb::session(&discover(), only.as_deref(), soak_minutes)
            }
        },
        Verb::Lifecycle { verb } => match verb {
            LifecycleVerb::Plan {
                game,
                module,
                arrive,
            } => lifecycle_verbs::plan_verb(&discover(), &game, &module, arrive.as_deref()),
            LifecycleVerb::Cycle {
                game,
                a,
                b,
                times,
                ticks,
            } => lifecycle_verbs::cycle_verb(&discover(), &game, &a, &b, times, ticks),
        },
    }
}

#[derive(Subcommand)]
pub(crate) enum GuiVerb {
    /// The UI's checks on layouts, fonts and screens built here.
    Probes,
    /// Random input to the graphics menu on a game's own data, from fixed
    /// seeds, with the rules of its flow checked after every step
    Monkey {
        /// k1 or tsl
        game: String,
        /// The first seed
        #[arg(long, default_value_t = 1)]
        first: u64,
        /// How many seeds, one run each
        #[arg(long, default_value_t = 1)]
        seeds: u64,
        /// Steps in each run
        #[arg(long, default_value_t = 1000)]
        steps: usize,
    },
    /// Draw a layout as the game would, every control at rest.
    Render {
        /// k1 or tsl
        game: String,
        /// The layout, without `.gui`
        name: String,
        /// Output folder; defaults to kjk-artifacts/gui/<game>
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// The layout the game's screen draws: KOTOR 2's in its place.
        #[arg(long)]
        skinned: bool,
    },
    /// Draw a screen as play opens it on the game's own data (character
    /// creation's choices from its tables), after the steps given
    Screen {
        /// k1 or tsl
        game: String,
        /// The screen, as play opens it (`chargen:solo`, `options`, ...)
        name: String,
        /// Steps in turn, each `press TAG`, `row TAG N` (a click on row N of a list, from 0), `set KEY VALUE` (a setting, as `display.grass true`), `type TEXT`, `scroll N` (wheel notches down where the pointer is, the window middle at first), `point X Y` (the pointer moved to that pixel of the frame, which hovers what is there), `hover TAG` (the pointer moved onto the middle of that control), `key MOVE` (`Down`, `Activate`, `NextTab`: a screen move, after which the focus is printed), `raw NAME` (a key, mouse button or pad chord pressed: `KeyZ`, `MouseBack`, `Pad:LB+South`), `pad KIND` (`xbox`, `playstation`, `nintendo`, `deck`), `session RULES` (a session running under `ja` or `mda`), `stands FOLDER` (the character page's member standing in that skeleton's stance set, as `_humanoid_obi`), `pazaak turn N` or `pazaak played N` (on `pazaak_game`: whose turn it is, 0 the main character's, or a hand card played away), `level CLASS N` (the member a level N character of that classes.2da row with the experience for the next level, so `levelup` opens on level N + 1), or one of the others a wrong step lists
        #[arg(long = "step")]
        steps: Vec<ui::catalogue::Step>,
        /// Output folder; defaults to kjk-artifacts/gui/<game>
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// The PNG's name; the screen's by default
        #[arg(long)]
        file: Option<String>,
        /// Why a session did not start, as `message` shows it
        #[arg(long)]
        error: Option<String>,
    },
    /// Parse and paint every layout of each install (or one) and count
    /// what does not resolve.
    Sweep {
        /// k1 or tsl; both by default
        game: Option<String>,
        /// Also draw every layout at rest into this folder, one PNG and one
        /// control tree (JSON) each, under a folder for each game
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// The UI catalogue: every screen module, its status and its stories
    /// (data/ui/stories)
    List {
        /// The modules, stories, sizes and inputs as JSON
        #[arg(long)]
        json: bool,
    },
    /// One module's notes and its stories with their steps
    Show {
        /// The screen module, as `options` or `pages`
        module: String,
    },
    /// Draw a module's stories, a PNG and a control tree each, at the
    /// catalogue's sizes and inputs
    Story {
        /// The screen module, as `options` or `pages`
        module: String,
        /// One story, by name or slug; all by default
        story: Option<String>,
        /// One size (`deck`, `1080p`, `4k`, `4x3`,
        /// `ultrawide`); all five by default. It is not called `size`, which
        /// is the headless frame size every verb takes.
        #[arg(long)]
        at: Option<ui::catalogue::Size>,
        /// `pad` or `mouse`; both by default
        #[arg(long)]
        input: Option<ui::catalogue::Input>,
        /// k1 or tsl; each the story names by default
        #[arg(long, value_parser = ui::catalogue::game)]
        game: Option<Game>,
        /// Output folder; defaults to kjk-artifacts/gui/catalogue
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Keep running, and draw the stories again each time their story
        /// file, a layout file, a capture or the design tokens change
        #[arg(long)]
        watch: bool,
    },
    /// Check that no capture of play (data/ui/captures) holds the game's
    /// words, against the talk table of each game installed
    Captures {
        /// Write each capture again first, keeping only what a capture
        /// keeps today and naming its game's lines
        #[arg(long)]
        rewrite: bool,
    },
    /// The UI catalogue in the game: a story's screen opened live on a
    /// virtual screen of one of the five sizes
    Catalogue {
        /// The story, as `options/At rest`: its screen module, a slash, and
        /// its name or slug. The first story by default
        #[arg(long)]
        story: Option<String>,
        /// The size it opens at (`deck`, `1080p`, `4k`, `4x3`, `ultrawide`)
        #[arg(long, default_value = "1080p")]
        at: String,
        /// k1 or tsl; the first game the story names by default
        #[arg(long)]
        game: Option<String>,
        /// Commands to run, e.g. 'wait 30f; screenshot first; quit'
        #[arg(long)]
        cmds: Option<String>,
        /// Run without a window, rendering into an off-screen image
        #[arg(long)]
        headless: bool,
    },
    /// Count what the layouts of each install use (fonts, colours, border
    /// textures, control kinds) into data/ui/census.json
    Census {
        /// Output file; defaults to the repository's data/ui/census.json
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Every font of each install (or one): its sheets, their glyphs'
    /// height, the design tokens and layouts that use it, and whether it
    /// draws
    Fonts {
        /// k1 or tsl; both by default
        game: Option<String>,
    },
    /// Write a KOTOR layout out as the text of a kjk layout file, to copy
    /// its controls from (docs/UI-LAYOUTS.md, "Layout files")
    LayoutText {
        /// k1 or tsl
        game: String,
        /// The layout, without `.gui`, as a screen names it (`optionsmain`)
        name: String,
    },
    /// Every layout of an install on one contact sheet.
    Sheet {
        /// k1 or tsl
        game: String,
        /// Output folder; defaults to kjk-artifacts/gui/<game>
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
}

/// The placeholder world a sim verb starts from, and its scripted commands.
#[derive(clap::Args, Clone, Copy)]
pub(crate) struct SimWorldArgs {
    /// Seeds the world's random streams
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Seeds the scripted commands
    #[arg(long, default_value_t = 7)]
    pilot: u64,
    /// Seats (avatars), each driven by scripted commands (at most 64)
    #[arg(long, default_value_t = 4, value_parser = parse_seats)]
    seats: u8,
    /// Wanderers at the start
    #[arg(long, default_value_t = 32)]
    wanderers: u32,
    /// Ticks per second (default: sim::TICK_HZ)
    #[arg(long, default_value_t = sim::TICK_HZ, value_parser = parse_hz)]
    hz: u32,
}

impl SimWorldArgs {
    fn setup(self) -> sim::determinism::Setup {
        sim::determinism::Setup {
            world: sim::WorldConfig {
                seed: self.seed,
                seats: self.seats,
                wanderers: self.wanderers,
                spawn: [0.0; 3],
                yaw: 90.0,
                sheet: sim::combat::Sheet::dev_soldier(),
                guests: sim::Guests::Avatars,
            },
            rate: sim::TickRate::new(self.hz).expect("checked by parse_hz"),
            pilot: self.pilot,
        }
    }
}

/// Which module a collision verb builds, and its clip brushes.
#[derive(clap::Args, Clone)]
pub(crate) struct CollisionModule {
    /// k1 or tsl
    game: String,
    /// Module, e.g. end_m01aa (its entry area is built); for `build`,
    /// `all` builds every module
    module: String,
    /// Clip brushes from this file instead of the built-in one
    #[arg(long)]
    clip: Option<std::path::PathBuf>,
    /// No clip brushes at all
    #[arg(long, conflicts_with = "clip")]
    no_clip: bool,
}

impl CollisionModule {
    fn clip(&self) -> collision_verbs::ClipChoice<'_> {
        match (&self.clip, self.no_clip) {
            (_, true) => collision_verbs::ClipChoice::None,
            (Some(path), _) => collision_verbs::ClipChoice::File(path),
            (None, false) => collision_verbs::ClipChoice::BuiltIn,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum CollisionVerb {
    /// Build the level and report what went into it.
    Build {
        #[command(flatten)]
        module: CollisionModule,
    },
    /// A Jedi Academy level's collision and floor, tested against the
    /// level's own start points and waypoints.
    Ja {
        /// A level, e.g. t1_sour or mp/ffa3, or `all` for every level
        level: String,
    },
    /// Walk routes of the navigation mesh for real: a player steered
    /// by `sim::walk` through move_body, from a drawn face to another
    Walk {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        module: String,
        /// How many walks
        #[arg(long, default_value_t = 50)]
        routes: usize,
        /// The draw's seed
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// One walk from here (the feet, metres: X,Y,Z) in place of drawn
        /// ones
        #[arg(long, value_delimiter = ',', requires = "to")]
        from: Option<Vec<f32>>,
        /// Where that walk goes (the feet, metres: X,Y,Z)
        #[arg(long, value_delimiter = ',', requires = "from")]
        to: Option<Vec<f32>>,
    },
    /// The navigation mesh: bake it from the walkable faces, route
    /// between drawn points of its largest island and check every route.
    Nav {
        #[command(flatten)]
        module: CollisionModule,
        /// How many routes
        #[arg(long, default_value_t = 500)]
        routes: usize,
        /// The draw's seed
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
    /// The containment audit: where a player gets off the walkmesh by
    /// walking and by each jump level; writes facts.json and audit.png.
    Audit {
        #[command(flatten)]
        module: CollisionModule,
        /// Grid cell, metres
        #[arg(long, default_value_t = 0.5)]
        cell: f32,
        /// Which doors are open: `openable` (not static, not a module
        /// transition), `closed` or `all`
        #[arg(long, default_value = "openable")]
        doors: String,
        /// Regions to print
        #[arg(long, default_value_t = 40)]
        show: usize,
        /// Also draw zoom.png around x,y,radius (metres)
        #[arg(long, value_parser = parse_zoom)]
        zoom: Option<[f32; 3]>,
        /// Where the flood starts: `starts` (the module's entry and
        /// waypoints) or `walkmesh` (every in-bounds spot: stricter)
        #[arg(long, default_value = "starts")]
        seeds: String,
    },
    /// One trace through the module's collision.
    Trace {
        #[command(flatten)]
        module: CollisionModule,
        /// Start, x,y,z metres (the traced shape's origin)
        #[arg(value_parser = parse_point)]
        from: [f32; 3],
        /// End, x,y,z metres
        #[arg(value_parser = parse_point)]
        to: [f32; 3],
        /// point, player (JA's standing box), body (that box round across, as a body moves), crouch or capsule
        #[arg(long, default_value = "player")]
        shape: String,
        /// Which doors are open: openable, closed or all
        #[arg(long, default_value = "closed")]
        doors: String,
        /// Trace again N times with both ends moved by dx,dy,dz each time:
        /// dx,dy,dz,N
        #[arg(long, value_parser = parse_repeat)]
        repeat: Option<([f32; 3], u32)>,
        /// Trace what stops a body walking a planned route (the walls
        /// round placeables' footprints in place of their drawn shapes),
        /// not what stops the player moved by their keys
        #[arg(long)]
        routed: bool,
    },
    /// Probes with known answers: the clip on made-up levels (and against
    /// BoxWorld), then, given a module, traces through its collision.
    Probes {
        /// k1 or tsl
        game: Option<String>,
        /// Module, e.g. end_m01aa
        module: Option<String>,
        /// Clip brushes from this file instead of the built-in one
        #[arg(long)]
        clip: Option<std::path::PathBuf>,
        /// No clip brushes at all
        #[arg(long, conflicts_with = "clip")]
        no_clip: bool,
    },
}

fn doors_of(text: &str) -> Option<collision_verbs::Doors> {
    Some(match text {
        "openable" => collision_verbs::Doors::Openable,
        "closed" => collision_verbs::Doors::Closed,
        "all" => collision_verbs::Doors::All,
        _ => return None,
    })
}

#[derive(Subcommand)]
pub(crate) enum CombatVerb {
    /// Every creature of a module: sheet, faction, weapons, hostility.
    Roster {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        module: String,
    },
    /// Every appearance.2da row's body as shots, blades and the crosshair
    /// meet it: JA's box for a humanoid, else its model's box at rest, beside
    /// the model's drawn box.
    Bodies {
        /// k1 or tsl
        game: String,
    },
    /// Passive feats on the game's own characters: the party templates'
    /// HP, saves, skills, to hit in each hand, defence and what they may
    /// equip, and levels taken with Toughness.
    Feats {
        /// k1 or tsl
        game: String,
        /// Module whose plan is read, e.g. end_m01aa
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// Install a module for one player and let it fight: the player's seat
    /// shoots back at whoever targets it; tally the hits and deaths, and
    /// replay the recording.
    Fight {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        module: String,
        /// Door or waypoint tag to arrive at
        #[arg(long)]
        arrive: Option<String>,
        /// Sim seconds to step
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        /// Turn the creatures with this tag hostile first (repeatable)
        #[arg(long)]
        hostile: Vec<String>,
        /// Turn the creatures with this tag to the player's side (repeatable)
        #[arg(long)]
        ally: Vec<String>,
        /// A script of the module run for the player at the end of the first
        /// step, as `kjk play --run` (a trigger's script that starts a
        /// fight); repeatable
        #[arg(long = "run")]
        scripts: Vec<String>,
    },
    /// A host and a guest fighting in a module: the guest's seat drives the
    /// first companion that follows, looking up and down all fight long;
    /// fails when the companion leaves its player's hands
    Coop {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        module: String,
        /// Door or waypoint tag to arrive at
        #[arg(long)]
        arrive: Option<String>,
        /// Sim seconds to step
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        /// Turn the creatures with this tag hostile first (repeatable)
        #[arg(long)]
        hostile: Vec<String>,
        /// Put the creatures with this tag in the party (repeatable)
        #[arg(long)]
        follow: Vec<String>,
    },
    /// The fights the games stage between creatures outside the party
    /// (enemies placed near each other, or turned so by a module's script),
    /// each played with the player arriving near it: the blows they land on
    /// each other, idle ones marked
    Brawls {
        /// k1 or tsl
        game: String,
        /// Only these modules (default: every module)
        modules: Vec<String>,
        /// Sim seconds to step each fight
        #[arg(long, default_value_t = 30)]
        seconds: u64,
    },
    /// Lag compensation: a player shoots at a runner, aiming where it
    /// was L ms before, with and without its view lag in the input
    Lag {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        #[arg(default_value = "end_m01aa")]
        module: String,
        /// Door or waypoint tag to arrive at
        #[arg(long, default_value = "wp_end_weld01_02")]
        arrive: String,
        /// The creature that runs (a neutral one)
        #[arg(long, default_value = "end_bridgerep1")]
        runner: String,
    },
    /// Encounter overrides: a module's creatures before and with its
    /// overrides for one to four players
    Encounters {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01ab
        module: String,
        /// Up to how many players
        #[arg(long, default_value_t = 4)]
        players: u8,
    },
    /// Minds: a player walks toward the hostiles with companions;
    /// every mind's decisions are logged and checked
    Ai {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        #[arg(default_value = "end_m01aa")]
        module: String,
        /// Door or waypoint tag to arrive at
        #[arg(long)]
        arrive: Option<String>,
        /// Sim seconds to step
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        /// Turn the creatures with this tag hostile (repeatable)
        #[arg(long)]
        hostile: Vec<String>,
        /// Make the creatures with this tag the player's companions
        /// (repeatable)
        #[arg(long)]
        companion: Vec<String>,
    },
    /// The Force: a dev Jedi casts each power at a creature turned
    /// hostile, one recorded scene per power, checked against the rules
    Force {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        #[arg(default_value = "end_m01aa")]
        module: String,
        /// The creature the powers are cast at
        #[arg(long, default_value = "sithsoldier")]
        target: String,
        /// A Force user to drain
        #[arg(long, default_value = "end_darkjedi01")]
        drained: String,
    },
    /// The damage pipeline's type step: immunity,
    /// vulnerability and resistance by damage type, bonuses against a
    /// race, measured over seeded rolls and on a module's guarded creatures
    Damage {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01ab
        #[arg(default_value = "end_m01ab")]
        module: String,
    },
    /// Grenades: KOTOR's kinds thrown as JA's thermal
    /// detonator, their blasts, saves and secondary effects, one recorded
    /// scene each against a creature turned hostile
    Grenades {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        #[arg(default_value = "end_m01aa")]
        module: String,
        /// The creature the grenades are thrown at
        #[arg(long, default_value = "sithsoldier")]
        target: String,
    },
    /// Stealth and Awareness against a module's own creature: seen plain
    /// at 10 m, unseen in stealth mode (Stealth 8, a stealth unit worn),
    /// KOTOR's perception cadence, the opener's sneak attack
    Stealth {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "tar_m09aa")]
        module: String,
    },
    /// KOTOR's consumables: medpacs and repair kits,
    /// antidotes, squad stims, energy shields, stims, in the arena and
    /// against a creature turned hostile
    Items {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        #[arg(default_value = "end_m01aa")]
        module: String,
        /// A gunner to shoot at the shield, and to use a medpac
        #[arg(long, default_value = "end_gensith")]
        target: String,
    },
    /// The design's worked Endar Spire fights recomputed through the
    /// pipeline from the modules' own creatures
    Worked,
    /// The second bar (stamina) and the feat specials:
    /// Power Blast, Rapid and Multi Shot, Sniper Shot and sneak attack,
    /// one recorded scene each against a creature turned hostile
    Specials {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01aa
        #[arg(default_value = "end_m01aa")]
        module: String,
        /// The creature shot at
        #[arg(long, default_value = "sithsoldier")]
        target: String,
    },
    /// Sabers: a character per style driven through JA's saber moves
    /// (attack held each way, the rig's combos, every special,
    /// knockdowns, weapon changes, style cycling), checked against the
    /// rulebook and the rig's timelines
    Saber,
    /// Blades: two players' duels on a floor (cuts and their
    /// budget, blocks at each defence level, bolts deflected and reflected,
    /// clashes, locks, throws, kicks) checked against the rules, and the
    /// blades' cost per tick in end_m01aa with 2, 8 and 26 sword users.
    /// Writes the bouts it keeps as `*.kjkr` beside its facts (`kjk play
    /// --replay` draws them)
    Duel {
        /// Only these sections (e.g. `blocks,blade_bolts`); all without
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
    },
    /// Duels under latency: a remote player's swings as its client
    /// showed them against the authority's verdicts, the blows held
    /// for its grace and the rewinds, at 0, 80 and 150 ms
    DuelLag {
        /// Sim seconds each duel lasts
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        /// Duels from this many seeds at each lag, each way
        #[arg(long, default_value_t = 4)]
        seeds: u64,
    },
    /// Saber duel balance: many fights of two fighters on the arena's
    /// floor, stepped headless under each saber rule set, side a played by
    /// the creature AI or a bot with a player's controls; win rates, time
    /// to kill, swings, hits, blocks by kind, reactions, kicks, locks and
    /// meters per matchup and rules, and every fight in `facts.json`
    Balance(balance_verbs::Options),
    /// The boss fight benchmarks (`data/benchmarks/bosses`): the document
    /// of their parties, each boss staged against its party, and the Force
    /// measurement of the rebalance plan's step 0
    Bosses {
        #[command(subcommand)]
        verb: boss_verbs::BossVerb,
    },
}

#[derive(Subcommand)]
pub(crate) enum NetVerb {
    /// The network core's probes: reliable delivery under loss, RTT, the
    /// handshake and its refusals, decoders against corrupt bytes.
    Probes,
    /// The snapshot codec over recorded runs: every snapshot rebuilt from
    /// every baseline, delta sizes, and corrupt frames.
    Codec,
    /// Whole sessions in virtual time: a host and clients over a lossy
    /// virtual network, prediction, installs, a join, a soak, and a KOTOR
    /// module when installed.
    Session {
        /// Only the sessions whose name contains this
        #[arg(long)]
        only: Option<String>,
        /// Virtual minutes of the soak
        #[arg(long, default_value_t = 10)]
        soak_minutes: u64,
    },
    /// What the clocks' margins buy: sessions in virtual time at each round
    /// trip, jitter and loss, with each set of margins
    Margins {
        /// Virtual seconds each session lasts
        #[arg(long, default_value_t = 60)]
        seconds: u64,
        /// Round trips, ms
        #[arg(long, value_delimiter = ',', default_value = "100,200")]
        rtt: Vec<u64>,
        /// Only the margins whose name contains this
        #[arg(long)]
        only: Option<String>,
    },
    /// The net-feel report (markdown) of a host's and a player's
    /// `net.json`
    Feel {
        host: std::path::PathBuf,
        player: std::path::PathBuf,
    },
    /// What a host's snapshots cost a client, from one of its recordings:
    /// KB/s by baseline age, by entity kind and by record field group
    Bandwidth {
        /// A host's `inputs.kjkr`
        recording: std::path::PathBuf,
        /// A snapshot every this many ticks
        #[arg(long, default_value_t = 2)]
        every: u64,
        /// Baselines this many ticks back (the client's confirmation's age)
        #[arg(long, value_delimiter = ',', default_value = "2,10,20")]
        back: Vec<u64>,
        /// Split the cost on every this many sent snapshots
        #[arg(long, default_value_t = 10)]
        sample: u64,
    },
}

#[derive(Subcommand)]
pub(crate) enum DialogueVerb {
    /// The conversations a module's level carries, or one as a tree with
    /// its text
    Show {
        /// k1 or tsl
        game: String,
        module: String,
        /// A DLG's resref, e.g. end_trask01
        dialog: Option<String>,
    },
    /// A module stepped headless for one player, its conversations
    /// running; the player answers each offer once its line has played.
    /// The transcript goes to the run folder
    Run {
        /// k1 or tsl
        game: String,
        module: String,
        #[arg(long, default_value_t = 120)]
        seconds: u64,
        /// The replies to take, by place among those offered (from 1), in
        /// order; the first when the list runs out
        #[arg(long, value_delimiter = ',')]
        picks: Vec<u8>,
        /// Arrive at this door or waypoint (by tag)
        #[arg(long)]
        arrive: Option<String>,
        /// A script global set before the first step, NAME=NUMBER;
        /// repeatable
        #[arg(long = "global", value_parser = by_hand::parse_global)]
        globals: Vec<(String, i32)>,
        /// The player made by quick creation, CLASS:PORTRAIT[:NAME], as
        /// `kjk play --made`
        #[arg(long, value_parser = parse_made)]
        made: Option<(u8, String, String)>,
        #[command(flatten)]
        by_hand: Box<ByHand>,
    },
    /// Every conversation holding the world that a K1 module's headless
    /// runs start (one run from its entry, or one for each line
    /// `data/dialogue/k1.sweep` gives it), each filmed by `kjk play` from
    /// its first line until three lines after its first reply set (12 to
    /// 60 s), on one page (`index.html` in the run folder) with its DLG and
    /// first words
    Sweep {
        /// k1
        game: String,
        module: String,
    },
    /// Every scripted move the sweep's runs of each module make (all the
    /// game's modules when none is named), watched step by step: a body
    /// crossing the floor without a moving clip (a slide) or turning back
    /// and forth, stopping and starting (a jitter); `motion.txt` in the
    /// run folder
    Motion {
        /// k1 or tsl
        game: String,
        modules: Vec<String>,
    },
    /// Static inventory of scripted move (`ActionMoveTo*`,
    /// `ActionForceMoveTo*`) and jump (`ActionJumpTo*`, `JumpTo*`) call sites
    /// across module scripts and dialogues
    Moves {
        /// k1 or tsl
        game: String,
        modules: Vec<String>,
    },
    /// Every conversation of a game's modules (K1's or TSL's) played headless (the sweep's
    /// runs, then one for each object's conversation they did not reach),
    /// each line checked: animations resolve, voices are heard, shots
    /// frame someone, blows give feedback, weapons have models, the dead
    /// stay down, jumps land, conversations end, bodies stand on the
    /// floor, and the census gaps reached; `report.json` and `SUMMARY.md`
    /// in the run folder
    Check {
        /// k1
        game: String,
        /// The modules; every module of the install when none
        modules: Vec<String>,
        /// Modules checked at once (each in its own kjk); half the cores
        /// by default
        #[arg(long)]
        jobs: Option<usize>,
        /// Replay each conversation from N deterministic party start positions
        /// (1 = default start only)
        #[arg(long, default_value_t = 1)]
        positions: usize,
        /// Write the per-module navigation scorecard JSON to this path
        #[arg(long)]
        scorecard: Option<std::path::PathBuf>,
        /// Compare the navigation scorecard against a previous scorecard JSON
        #[arg(long)]
        compare: Option<std::path::PathBuf>,
        /// Check the one module here and write its JSON to this file (the
        /// children's part)
        #[arg(long, hide = true)]
        report: Option<std::path::PathBuf>,
    },
}

#[derive(Subcommand)]
pub(crate) enum RemoteVerb {
    /// Every module's own scripts read for a scripted round (a creature
    /// turned hostile, the fight ended by script), and whether the module
    /// protects its fighter as the droid's gate reads it (Min1HP, plot);
    /// the rest listed [verify]
    Census {
        /// k1 or tsl
        game: String,
    },
}

/// How a run of the original game goes, besides its start (`kjk original`,
/// `kjk report original`).
#[derive(clap::Args)]
pub(crate) struct OriginalRun {
    /// Writes the copy and its scripts, and prints them, without starting
    /// the game
    #[arg(long)]
    no_launch: bool,
    /// Plays as a character made by the player, from the kept start save,
    /// in place of the game's default player. The first run with it starts
    /// a new game to make that save. While the game runs, the player's own
    /// autosave folder is renamed with ".kjk-aside" added to its name. When
    /// the game quits, kjk copies the new autosave into its own folder,
    /// deletes that autosave from the game's saves, and renames the
    /// player's autosave back. Later runs add the kept save to the game's
    /// saves as "900000 - kjk start" for the player to load, and delete it
    /// when the game quits. kjk deletes or overwrites none of the player's
    /// own saves. It has been tried only for KOTOR 1 on the Mac. It has not
    /// been tried for KOTOR 2 or on Windows
    #[arg(long)]
    created: bool,
    /// Forgets the kept start save, so that the next new game makes it
    /// again. It goes with --created
    #[arg(long, requires = "created")]
    new_start: bool,
}

impl OriginalRun {
    pub(crate) fn options(&self) -> original_verbs::Options {
        original_verbs::Options {
            launch: !self.no_launch,
            route: if self.created {
                original_verbs::Route::Created
            } else {
                original_verbs::Route::Warp
            },
            new_start: self.new_start,
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum ScriptVerb {
    /// The listing of one compiled script, its routines named
    Dis {
        /// k1 or tsl
        game: String,
        /// The script's resref, e.g. k_sp1_generic
        script: String,
        #[arg(long)]
        module: Option<String>,
    },
    /// Decode every compiled script of an install, write each back, and
    /// check every routine call against the game's nwscript.nss
    Check {
        /// k1 or tsl
        game: String,
        /// Also list every routine of the catalog left unbound, called or
        /// not (docs/SCRIPTS.md's list)
        #[arg(long)]
        unbound: bool,
    },
    /// A module installed headless for one player and stepped, its scripts
    /// running: what ran, the routines called (bound and gaps), faults, the
    /// trace
    Coverage {
        /// k1 or tsl
        game: String,
        module: String,
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        /// The whole trace, not its first lines
        #[arg(long)]
        trace: bool,
        /// The player walks to this point (metres, game space: x,y)
        #[arg(long, value_delimiter = ',')]
        walk: Option<Vec<f32>>,
        /// Write who perceives whom every 200 ms to DIR/frames.json
        #[arg(long)]
        frames: Option<std::path::PathBuf>,
        /// The player is the dev Jedi, not the soldier
        #[arg(long)]
        jedi: bool,
    },
    /// The VM's probes: programs written here, checked (what the approved
    /// test script_vm asserts)
    Probes,
    /// The effects engine checked end to end: two scripts made here apply
    /// effects to the player in a module, and its fighter is read
    Effects {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// Items checked end to end: the first visit's stock, the party's
    /// inventory and gold, a creature equipping, destroying, a save
    Items {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// What a module's creatures leave in their remains: a listed item
    /// only when its list marks it `Dropable`, what their spawn scripts
    /// made (the games' random treasure) always
    Loot {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// Taking and equipping checked end to end: a container emptied into
    /// the party's items, a body item and a weapon worn by the player's
    /// actions, what `GetItemInSlot` then finds, taken off, a save
    Equip {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
        /// The container taken from, by tag
        #[arg(long, default_value = "end_locker01")]
        container: String,
    },
    /// Locks and Security checked end to end on a module's own locked
    /// door: used shut, Security refused without ranks, taking 20 out of
    /// combat (a spike's bonus when 20 is not enough), the door opening,
    /// locked again by a script, a d20 in combat; a lock only its key
    /// opens, a key, a locked container, where the module has them; a save
    Security {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
        /// The locked door tried, by tag (default: the module's first a
        /// key is not required for)
        #[arg(long)]
        door: Option<String>,
        /// The player's ranks in Security
        #[arg(long, default_value_t = 4)]
        ranks: u8,
    },
    /// Traps and Demolitions checked end to end on a module's own mines
    /// with its own scripts: a mine's facts, found with Awareness,
    /// disarmed, recovered into its kit, sprung by the player and not by
    /// its own faction, the kit laid, a save with it, a Sith springing it
    Traps {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "tar_m09aa")]
        module: String,
    },
    /// The lock census: every module's own locked door and placeable
    /// templates whose difficulty in play differs from the DC written on
    /// the lock (KOTOR 2's difficulty classes), and a count of every step
    Locks {
        /// k1 or tsl
        game: String,
    },
    /// The mine census: every module's own trap trigger templates with the
    /// `traps.2da` row, the trigger's own trap script, its key, how many
    /// times the module places it, and whether a player's bolt can set it
    /// off once the party has found it
    Mines {
        /// k1 or tsl
        game: String,
    },
    /// Stores checked end to end: their terms and stock, the game's own
    /// script opening one, buying and selling with the party's gold,
    /// leaving, a save
    Stores {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "tar_m02aa")]
        module: String,
        /// The module's script that opens a store (`OpenStore`)
        #[arg(long, default_value = "k_ptar_larrimsto")]
        opens: String,
    },
    /// The party table checked end to end: companions made available,
    /// joining (the party is three), leaving, a save
    Party {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// The journal checked end to end: the install's quests read, a quest
    /// set forward, refused going back, allowed back, another set and
    /// removed, a save
    Journal {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// Levels checked end to end: the classes read, the game's XP boost,
    /// a companion's level waiting then asked, the player's level asked (picks
    /// refused, then taken), a save
    Levels {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// Experience checked end to end: the XP tables read, XP given, set,
    /// kept apart outside the party, plot and quest XP, a hostile
    /// creature's death, the notices, a save
    Xp {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// The routines the whole-game sweep found most reached, checked end
    /// to end: globals raised and lowered, names, personal space, a
    /// talk-table line, the party leader, a creature made hostile, kept at
    /// one HP, its heartbeat taken away and its combat cancelled, a save
    Routines {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// The routines the combat AI calls most, checked end to end: the most
    /// damaging weapons equipped, the last attack action, no power's
    /// target, following the leader (none outside the party), fleeing,
    /// the damage dealt
    Fighting {
        /// k1 or tsl
        game: String,
        #[arg(default_value = "end_m01aa")]
        module: String,
    },
    /// Every module installed and stepped with its scripts running: the
    /// gaps ranked by how many modules reach them, the faults, the modules
    /// that do not install
    Sweep {
        /// k1 or tsl
        game: String,
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        /// Only the modules whose names start so
        #[arg(long)]
        only: Option<String>,
    },
    /// What each Force power does to a target, read off the game's impact
    /// script (`k_sp1_generic`) run per power on a recording host, for
    /// each caster level and ability modifier given
    Impacts {
        /// k1 or tsl
        game: String,
        #[arg(long, value_delimiter = ',', default_values_t = [5, 15])]
        levels: Vec<i32>,
        #[arg(long, value_delimiter = ',', default_values_t = [1, 4])]
        modifiers: Vec<i32>,
    },
    /// Run every compiled script of an install with stand-in routines (each
    /// returns nothing), and the code it defers: the VM's faults counted
    Run {
        /// k1 or tsl
        game: String,
        /// Only scripts whose name contains this
        #[arg(long)]
        only: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum LifecycleVerb {
    /// Plan a module, commit it as a host, and install it again as a
    /// client from the host's announcement alone.
    Plan {
        /// k1 or tsl
        game: String,
        /// Module, e.g. end_m01ab
        module: String,
        /// Arrive at this door or waypoint (by tag)
        #[arg(long)]
        arrive: Option<String>,
    },
    /// Install two modules in turn, a player walking about in each, and
    /// check nothing is left over: entity counts per visit, the whole run
    /// again, its replay, a save loaded from its module alone.
    Cycle {
        /// k1 or tsl
        game: String,
        a: String,
        b: String,
        /// How many times to go to `b` and back
        #[arg(long, default_value_t = 5)]
        times: u32,
        /// Ticks stepped in each module
        #[arg(long, default_value_t = 250)]
        ticks: u64,
    },
}

#[derive(Subcommand)]
pub(crate) enum MoveVerb {
    /// Walk a stage with scripted input and write the track; a door or
    /// trigger that leads out loads its module and the walk goes on there.
    Run {
        /// The stage: `course`, `duel` (two players facing off), or a KOTOR 1
        /// module such as `end_m01aa`
        #[arg(long, default_value = "course")]
        stage: String,
        /// On a module stage: arrive at this door or waypoint (by tag)
        #[arg(long)]
        arrive: Option<String>,
        /// Scripted input (see `moves.rs`), or a named script: `course`
        #[arg(long, default_value = "course")]
        moves: String,
    },
    /// Speeds, jumps, steps, slopes, crouching, rolls and drops, measured.
    Measure,
    /// The sim's sine and cosine against f64 over every command angle.
    Trig,
    /// How fast every module's creatures walk and run out of a fight,
    /// beside KOTOR's speeds for them (`creaturespeed.2da`): each module
    /// stepped headless with its scripts running, its windows off KOTOR's
    /// counted
    Pace {
        /// k1 or tsl
        game: String,
        /// Only the modules starting so, e.g. tar_m02
        #[arg(long)]
        only: Option<String>,
        /// Seconds each module is stepped
        #[arg(long, default_value_t = 30)]
        seconds: u64,
        /// The creatures with this tag follow the player as companions
        /// (`kjk play --follow`): their follow measured; repeatable
        #[arg(long)]
        follow: Vec<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum SimVerb {
    /// Step the same inputs several ways (fresh world, reordered input, a
    /// save and load, a replay, rollbacks) and compare snapshot hashes.
    Determinism {
        #[arg(long, default_value_t = 10_000)]
        ticks: u64,
        /// The final hash this machine must reach (hex, or a prefix of it):
        /// the same run on every platform pins one value
        #[arg(long)]
        expect: Option<String>,
        #[command(flatten)]
        world: SimWorldArgs,
    },
    /// Step scripted commands and write them as a recording.
    Record {
        file: std::path::PathBuf,
        #[arg(long, default_value_t = 10_000)]
        ticks: u64,
        #[command(flatten)]
        world: SimWorldArgs,
    },
    /// Play a recording back and check it reaches the hashes it recorded.
    Replay {
        file: std::path::PathBuf,
        /// The mod profile (`profiles/<name>.toml`) the recording was made
        /// with. A recording made with a profile replays only with a profile
        /// of the same digest.
        #[arg(long)]
        profile: Option<std::path::PathBuf>,
        /// Write the snapshot's bytes at every checkpoint, after every module
        /// install, and at the end into this folder, for the converted replay
        /// corpus check (`docs/EQUIVALENCE.md`).
        #[arg(long)]
        keep_checkpoints: Option<std::path::PathBuf>,
        /// With `--keep-checkpoints`, keep every Nth periodic tick checkpoint
        /// (module installs and the end are always kept).
        #[arg(long, default_value_t = 1)]
        keep_every: usize,
        /// Decode an older recording with the converting reader and compare
        /// `Snapshot::first_party_hash` against converted checkpoint snapshots
        /// in this folder (`docs/EQUIVALENCE.md`).
        #[arg(long)]
        converted: Option<std::path::PathBuf>,
    },
    /// Step scripted commands, save, and print the hash a load must reach.
    Save {
        file: std::path::PathBuf,
        #[arg(long, default_value_t = 5_000)]
        ticks: u64,
        /// Ticks to step after saving
        #[arg(long, default_value_t = 5_000)]
        then: u64,
        #[command(flatten)]
        world: SimWorldArgs,
    },
    /// Load a save, check it encodes back to the same bytes, and step on.
    Load {
        file: std::path::PathBuf,
        /// Ticks to step after loading
        #[arg(long, default_value_t = 5_000)]
        then: u64,
        /// Seeds the scripted commands (as when saving)
        #[arg(long, default_value_t = 7)]
        pilot: u64,
        #[arg(long, default_value_t = 4, value_parser = parse_seats)]
        seats: u8,
    },
    /// The sim's probes with known answers, group by group (`sim_probes`),
    /// no install needed, each check printed; fails when any does:
    /// containers, drivers (seats to bodies), coop talk, co-op items,
    /// scaling, encounter count, falls (falling, reviving, losing), party
    /// (the party's calls)
    Probes {
        /// Only these groups or cases, comma-separated
        #[arg(long)]
        only: Option<String>,
    },
    /// Time candidate tick rates: step cost, milliseconds per tick, and
    /// ticks per display frame.
    Rates {
        /// Rates to compare, comma-separated
        #[arg(long, default_value = "20,30,40,50,60,125")]
        hz: String,
        /// Entity counts, comma-separated
        #[arg(long, default_value = "8,256,2048")]
        entities: String,
        /// Sim time per measurement, seconds
        #[arg(long, default_value_t = 10)]
        seconds: u64,
        /// Measurements of each cell, each with a fresh world; the table
        /// shows the median of each figure
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..))]
        rounds: u32,
        /// Also time Sith Bleed's lightsaber scene with no hooks, the
        /// native hook and the mod's WASM module, in this many runs of at
        /// least 1 (needs a KOTOR 2 install and the Rust target
        /// wasm32-unknown-unknown)
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        sith_bleed: Option<u32>,
    },
    /// The sim's skeleton against the renderer's Ghoul2 player over saber
    /// moves (hand bolt, blade tip), its determinism hash, and a bolt's
    /// cost (use --release).
    Skeleton {
        /// The saber in the right hand (a `.sab` name)
        #[arg(long, default_value = "single_1")]
        saber: String,
        /// Milliseconds between samples
        #[arg(long, default_value_t = 1)]
        step: u32,
    },
    /// Run the sim live and draw it: the host steps a fixed tick from wall
    /// time; the view reads the presented snapshots only. WASD moves seat
    /// 0, space scatters it. Writes the session to inputs.kjkr.
    View {
        /// Play this recording instead of live input
        #[arg(long)]
        replay: Option<std::path::PathBuf>,
        /// The mod profile (`profiles/<name>.toml`) the recording or session
        /// uses. A recording made with a profile replays only with a profile
        /// of the same digest.
        #[arg(long)]
        profile: Option<std::path::PathBuf>,
        #[command(flatten)]
        world: SimWorldArgs,
        /// Commands to run, e.g. 'wait 5s; dump; screenshot; quit'
        #[arg(long)]
        cmds: Option<String>,
        #[arg(long)]
        headless: bool,
    },
}

fn collision(verb: CollisionVerb) -> ExitCode {
    match verb {
        CollisionVerb::Build { module } => {
            collision_verbs::build(&discover(), &module.game, &module.module, module.clip())
        }
        CollisionVerb::Ja { level } => collision_ja::run(&discover(), &level),
        CollisionVerb::Walk {
            game,
            module,
            routes,
            seed,
            from,
            to,
        } => {
            let point = |values: &[f32]| (values.len() == 3).then(|| [values[0], values[1], values[2]]);
            let pair = match from.zip(to) {
                Some((from, to)) => match (point(&from), point(&to)) {
                    (Some(from), Some(to)) => Some((from, to)),
                    _ => {
                        eprintln!("--from and --to each take three numbers: X,Y,Z");
                        return ExitCode::FAILURE;
                    }
                },
                None => None,
            };
            nav_verbs::walk(&discover(), &game, &module, (routes, seed), pair)
        }
        CollisionVerb::Nav {
            module,
            routes,
            seed,
        } => nav_verbs::nav(
            &discover(),
            &module.game,
            &module.module,
            module.clip(),
            routes,
            seed,
        ),
        CollisionVerb::Audit {
            module,
            cell,
            doors,
            show,
            zoom,
            seeds,
        } => {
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
            collision_audit::run(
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
            )
        }
        CollisionVerb::Trace {
            module,
            from,
            to,
            shape,
            doors,
            repeat,
            routed,
        } => {
            let Some(doors) = doors_of(&doors) else {
                eprintln!("--doors {doors}: use openable, closed or all");
                return ExitCode::from(2);
            };
            collision_probes::trace(
                &discover(),
                &module.game,
                &module.module,
                module.clip(),
                &collision_probes::TraceArgs {
                    from,
                    to,
                    shape: &shape,
                    doors,
                    repeat,
                    routed,
                },
            )
        }
        CollisionVerb::Probes {
            game,
            module,
            clip,
            no_clip,
        } => {
            let choice = match (&clip, no_clip) {
                (_, true) => collision_verbs::ClipChoice::None,
                (Some(path), _) => collision_verbs::ClipChoice::File(path),
                (None, false) => collision_verbs::ClipChoice::BuiltIn,
            };
            let target = match (&game, &module) {
                (Some(game), Some(module)) => Some((game.as_str(), module.as_str())),
                (None, None) => None,
                _ => {
                    eprintln!("probes: give both a game and a module, or neither");
                    return ExitCode::from(2);
                }
            };
            collision_probes::probes(&discover(), target, choice)
        }
    }
}

fn sim(verb: SimVerb, size: (u32, u32)) -> ExitCode {
    match verb {
        SimVerb::Determinism {
            ticks,
            expect,
            world,
        } => sim_verbs::determinism(&world.setup(), ticks, expect.as_deref()),
        SimVerb::Record { file, ticks, world } => sim_verbs::record(&world.setup(), ticks, &file),
        SimVerb::Replay {
            file,
            profile,
            keep_checkpoints,
            keep_every,
            converted,
        } => match crate::cli_profile::load_flag(profile.as_deref()) {
            Ok(profile) => sim_verbs::replay(
                &discover(),
                &file,
                profile,
                keep_checkpoints.as_deref(),
                keep_every,
                converted.as_deref(),
            ),
            Err(code) => code,
        },
        SimVerb::Save {
            file,
            ticks,
            then,
            world,
        } => sim_verbs::save(&world.setup(), ticks, then, &file),
        SimVerb::Load {
            file,
            then,
            pilot,
            seats,
        } => sim_verbs::load(&discover(), &file, then, pilot, seats),
        SimVerb::Rates {
            hz,
            entities,
            seconds,
            rounds,
            sith_bleed,
        } => {
            let rates: Option<Vec<sim::TickRate>> = hz
                .split(',')
                .map(|part| part.trim().parse().ok().and_then(sim::TickRate::new))
                .collect();
            let counts: Option<Vec<u32>> = entities
                .split(',')
                .map(|part| part.trim().parse().ok())
                .collect();
            let code = match (rates, counts) {
                (Some(rates), Some(counts)) => sim_verbs::rates(
                    &rates,
                    &counts,
                    sim_verbs::Measure {
                        seconds,
                        rounds,
                        pilot_seed: 7,
                    },
                ),
                _ => {
                    eprintln!("--hz and --entities take comma-separated numbers");
                    return ExitCode::from(2);
                }
            };
            match sith_bleed.map(|runs| sith_bleed_probes::timing(runs as usize)) {
                None => code,
                Some(Ok(table)) => {
                    println!("{table}");
                    code
                }
                Some(Err(why)) => {
                    eprintln!("{why}");
                    ExitCode::FAILURE
                }
            }
        }
        SimVerb::Probes { only } => sim_probes::probes(only.as_deref()),
        SimVerb::Skeleton { saber, step } => skeleton_probe::skeleton(&discover(), &saber, step),
        SimVerb::View {
            replay,
            profile,
            world,
            cmds,
            headless,
        } => {
            let profile = match crate::cli_profile::load_flag(profile.as_deref()) {
                Ok(profile) => profile,
                Err(code) => return code,
            };
            let rules = profile.as_ref().map_or_else(
                || std::sync::Arc::new(rules::RuleBook::defaults()),
                |loaded| std::sync::Arc::clone(&loaded.rules),
            );
            let recording = match replay.as_deref().map(|path| {
                std::fs::read(path)
                    .map_err(|error| error.to_string())
                    .and_then(|bytes| {
                        sim::Recording::from_file(&bytes).map_err(|error| error.to_string())
                    })
                    .map_err(|error| format!("{}: {error}", path.display()))
            }) {
                Some(Err(error)) => {
                    eprintln!("{error}");
                    return ExitCode::FAILURE;
                }
                Some(Ok(recording)) => Some(recording),
                None => None,
            };
            // A recording replays in its own level, and through the modules
            // it installed.
            let (level, start, lifecycle) = match &recording {
                Some(recording) => match sim_verbs::replay_setup(&discover(), recording, profile) {
                    Ok((level, start, lifecycle)) => (level, Some(start), lifecycle),
                    Err(error) => {
                        eprintln!("replay refused: {error}");
                        return ExitCode::FAILURE;
                    }
                },
                None => (sim::Level::arena(), None, None),
            };
            play(
                cmds.as_deref().unwrap_or(""),
                headless,
                size,
                runtime::Scene::Sim(Box::new(sim_host::SimSetup {
                    setup: world.setup(),
                    level,
                    driver: sim_host::Driver::Pilot,
                    aim: None,
                    recording,
                    world: start,
                    lifecycle,
                    net: sim_host::Net::Solo,
                    seat: sim::Seat(0),
                    step_policy: sim_host::StepPolicy::from_env(),
                    rules,
                    mod_inputs: session::mod_hooks::ModInputs::default(),
                    view_profile: None,
                })),
            )
        }
    }
}

fn parse_repeat(text: &str) -> Result<([f32; 3], u32), String> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    let [x, y, z, n] = parts.as_slice() else {
        return Err("use dx,dy,dz,N".into());
    };
    let number = |part: &str| part.parse::<f32>().map_err(|_| format!("{part}: a number"));
    let n = n
        .parse::<u32>()
        .ok()
        .filter(|n| *n <= 10_000)
        .ok_or(format!("{n}: a count up to 10000"))?;
    Ok(([number(x)?, number(y)?, number(z)?], n))
}

fn parse_point(text: &str) -> Result<[f32; 3], String> {
    let numbers: Vec<f32> = text
        .split(',')
        .map(|part| {
            part.trim()
                .parse::<f32>()
                .map_err(|_| format!("{part}: a number"))
        })
        .collect::<Result<_, _>>()?;
    match numbers.as_slice() {
        &[x, y, z] => Ok([x, y, z]),
        _ => Err("use x,y,z in metres".into()),
    }
}

fn parse_zoom(text: &str) -> Result<[f32; 3], String> {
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

fn parse_hz(text: &str) -> Result<u32, String> {
    text.parse::<u32>()
        .ok()
        .filter(|hz| sim::TickRate::new(*hz).is_some())
        .ok_or(format!("{text}: ticks per second from 1 to 1000"))
}
