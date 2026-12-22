//! `kjk distance inspect` and `kjk distance check` (`distance`, the crate).

use std::path::PathBuf;
use std::process::ExitCode;

use distance::{area, check, inspect, places};
use kjk_game::profile::LoadedProfile;

#[derive(clap::Subcommand)]
pub enum Verb {
    /// Report what a module draws beyond its playable ground: every model,
    /// painted wall and flying thing with its distance, height, triangles and
    /// texture, how far the drawn ground goes on beyond the edge, and where
    /// its end can be seen. Writes `inspect.md`, `inspect.json` and
    /// `inspect.png`, a picture from above. It reads the original, or the
    /// module with the mods of `--profile`. Opens no window.
    Inspect {
        /// Module, e.g. tat_m18aa
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "k1")]
        game: String,
        /// The folder to write into
        #[arg(long)]
        out: PathBuf,
    },
    /// Take pictures all the way round from places a player can reach, the
    /// original above the module with the mods of `--profile`. The places
    /// are chosen the first time and written to `places.toml` in `--out`,
    /// which may be edited. Writes `check.jpg` with every place, and
    /// `check-<place>.jpg` for each. Opens no window.
    Check {
        /// Module, e.g. tat_m18aa
        module: String,
        /// k1 or tsl
        #[arg(long, default_value = "k1")]
        game: String,
        /// The folder to write into
        #[arg(long)]
        out: PathBuf,
        /// A places file to use in place of `places.toml` in `--out`
        #[arg(long)]
        places: Option<PathBuf>,
        /// Only these places, by name, with commas between them
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// The lighting of the original's pictures
        #[arg(long, default_value = "classic")]
        original_lighting: String,
        /// The lighting of the profile's pictures
        #[arg(long, default_value = "baked")]
        our_lighting: String,
        /// Another build of kjk for the profile's pictures, such as one with
        /// a system that this build lacks
        #[arg(long)]
        our_program: Option<PathBuf>,
        /// Seconds from the level's first frame to the first picture
        #[arg(long, default_value_t = 8.0)]
        settle: f32,
        /// Seconds each view is held before its picture
        #[arg(long, default_value_t = 2.0)]
        hold: f32,
        /// Choose and write the places, and take no pictures
        #[arg(long)]
        choose_only: bool,
        /// Make the sheets again from the pictures already in `--out`
        #[arg(long)]
        sheets_only: bool,
    },
}

pub fn run(
    discovery: &vfs::Discovery,
    verb: Verb,
    profile: Option<&LoadedProfile>,
    profile_path: Option<PathBuf>,
) -> ExitCode {
    match made(discovery, verb, profile, profile_path) {
        Ok(paths) => {
            for path in paths {
                println!("distance: wrote {}", path.display());
            }
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("distance: {why}");
            ExitCode::FAILURE
        }
    }
}

fn made(
    discovery: &vfs::Discovery,
    verb: Verb,
    profile: Option<&LoadedProfile>,
    profile_path: Option<PathBuf>,
) -> Result<Vec<PathBuf>, String> {
    match verb {
        Verb::Inspect { module, game, out } => {
            let area = area::load(discovery, (&game, &module), profile)?;
            inspect::run(&inspect::Survey::of(&area)?, &out)
        }
        Verb::Check {
            module,
            game,
            out,
            places: file,
            only,
            original_lighting,
            our_lighting,
            our_program,
            settle,
            hold,
            choose_only,
            sheets_only,
        } => {
            let file = file.unwrap_or_else(|| out.join("places.toml"));
            if !file.is_file() {
                std::fs::create_dir_all(&out)
                    .map_err(|error| format!("{}: {error}", out.display()))?;
                let area = area::load(discovery, (&game, &module), profile)?;
                let ground = distance::ground::Ground::of(&area)?;
                places::write(&file, &module, &places::choose(&area, &ground))?;
            }
            let mut places = places::read(&file, &module)?;
            if let Some(unknown) = only
                .iter()
                .find(|name| places.iter().all(|p| p.name != **name))
            {
                return Err(format!("{} has no place {unknown}", file.display()));
            }
            places.retain(|place| only.is_empty() || only.contains(&place.name));
            if choose_only {
                return Ok(vec![file]);
            }
            if sheets_only {
                return check::sheets(&places, &out.join("views"), &out, &module);
            }
            let program = std::env::current_exe().map_err(|error| error.to_string())?;
            let options = check::Options {
                programs: [program.clone(), our_program.unwrap_or(program)],
                game,
                module,
                profile: profile_path.ok_or("give the level's mods with --profile")?,
                lighting: [original_lighting, our_lighting],
                out,
                settle,
                hold,
            };
            check::run(&options, &places)
        }
    }
}
