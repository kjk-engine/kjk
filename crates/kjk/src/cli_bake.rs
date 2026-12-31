//! `kjk bake`: files that a game needs and that are made once, from a model. Opens
//! no window.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asset_odyssey::model::ModelIr;
use collision::BoxTree;
use collision::box_tree::{EXTENSION, MOST_BOXES};
use fmt_odyssey::mdl::Model;
use kjk_game::model_glb;
use kjk_game::viewer;
use vehicle_api::model_place;
use vfs::Game;

/// How far a baked shape may stand out from the model, in metres. The command takes
/// the first of these with a file of [`COMMON_BOXES`] or less when it names none.
const ERRORS_M: [f32; 7] = [0.05, 0.1, 0.2, 0.4, 0.8, 1.6, 3.2];
/// The boxes of a file that is large enough for a battlecruiser. They take about
/// 2 MB.
const COMMON_BOXES: usize = 160_000;

type Triangle = [[f32; 3]; 3];

#[derive(clap::Subcommand)]
pub enum BakeCommand {
    /// Make the shape of a large ship or a station from its model, for shots and
    /// for other ships. The record of the vehicle names the file in `collision`.
    Collision(CollisionArgs),
}

#[derive(clap::Args)]
pub struct CollisionArgs {
    /// The model: an `.mdl` file with its `.mdx` beside it, a `.glb` file that
    /// `kjk export-model` wrote or that Blender made from one, or with `--game` the
    /// name of a model of that game.
    model: String,
    /// The file to write, such as `my_mod/collision/station.kjkcol`.
    #[arg(long)]
    out: PathBuf,
    /// Take the model from an installed game (`k1` or `tsl`).
    #[arg(long)]
    game: Option<String>,
    /// The area whose files are looked through too. It needs `--game`.
    #[arg(long, requires = "game")]
    module: Option<String>,
    /// How far the shape may stand out from the model, in metres. A smaller number
    /// makes a larger file. Without it the command takes the smallest of 0.05, 0.1,
    /// 0.2, 0.4, 0.8, 1.6 and 3.2 m that makes a file of 2 MB or less.
    #[arg(long, value_name = "METRES")]
    error: Option<f32>,
    /// The `model_at` of the vehicle's record.
    #[arg(long, value_name = "X,Y,Z", value_parser = three, allow_hyphen_values = true, default_value = "0,0,0")]
    at: Three,
    /// The `model_turn_deg` of the vehicle's record.
    #[arg(long, value_name = "YAW,PITCH,ROLL", value_parser = three, allow_hyphen_values = true, default_value = "0,0,0")]
    turn: Three,
    /// Print one JSON object.
    #[arg(long)]
    json: bool,
}

/// Three numbers with commas between them.
#[derive(Clone, Copy, Debug)]
struct Three([f32; 3]);

fn three(text: &str) -> Result<Three, String> {
    let numbers: Vec<f32> = (text.split(','))
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("{text:?} is not three numbers with commas between them"))?;
    let numbers = <[f32; 3]>::try_from(numbers)
        .map_err(|found| format!("three numbers are needed, and there are {}", found.len()))?;
    Ok(Three(numbers))
}

pub fn run(cmd: BakeCommand) -> ExitCode {
    let BakeCommand::Collision(args) = cmd;
    match collision(&args) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn collision(args: &CollisionArgs) -> Result<String, String> {
    if args.out.extension().is_none_or(|it| it != EXTENSION) {
        return Err(format!(
            "{}: the name of the file has to end in .{}, because a game looks for no other files",
            args.out.display(),
            EXTENSION
        ));
    }
    let mut triangles = match &args.game {
        Some(game) => of_game(game, args.module.as_deref(), &args.model)?,
        None => of_file(Path::new(&args.model))?,
    };
    let place = model_place(args.at.0, args.turn.0);
    for corner in triangles.iter_mut().flatten() {
        *corner = place.of(*corner);
    }
    let (tree, error_m) = baked(&triangles, args.error)?;
    let file = tree.write();
    if let Some(folder) = args
        .out
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    odyssey_mdl::write_file_atomic(&args.out, &file)?;
    let (least, most) = tree.bounds();
    if args.json {
        let found = serde_json::json!({
            "file": args.out.display().to_string(),
            "triangles": triangles.len(),
            "boxes": tree.len(),
            "bytes": file.len(),
            "error_m": error_m,
            "least_m": least,
            "most_m": most,
        });
        return Ok(found.to_string());
    }
    let long: [f32; 3] = std::array::from_fn(|axis| most[axis] - least[axis]);
    Ok(format!(
        "Wrote {}. It has {} boxes for {} triangles and takes {} bytes.\n\
         The shape is {:.1} m long, {:.1} m wide and {:.1} m high. It stands out from the \
         model by {error_m} m at most.\n\
         It goes {:.1} m to the front of the vehicle's middle and {:.1} m to the back.",
        args.out.display(),
        tree.len(),
        triangles.len(),
        file.len(),
        long[0],
        long[1],
        long[2],
        most[0],
        -least[0],
    ))
}

/// The shape and its error in metres.
fn baked(triangles: &[Triangle], error: Option<f32>) -> Result<(BoxTree, f32), String> {
    if let Some(error) = error {
        return Ok((BoxTree::bake(triangles, error, MOST_BOXES)?, error));
    }
    let mut refused = String::new();
    for error in ERRORS_M {
        match BoxTree::bake(triangles, error, COMMON_BOXES) {
            Ok(tree) => return Ok((tree, error)),
            Err(says) => refused = says,
        }
    }
    Err(refused)
}

/// The triangles of the model `name` of an installed game.
fn of_game(game: &str, module: Option<&str>, name: &str) -> Result<Vec<Triangle>, String> {
    let game = (Game::from_key(game))
        .filter(|game| *game != Game::JediAcademy)
        .ok_or("use k1 or tsl")?;
    let resolver = viewer::resolver(&crate::discover(), game, module)?;
    let model =
        viewer::model(&resolver, name)?.ok_or_else(|| format!("the game has no model {name:?}"))?;
    Ok(of_model(&model))
}

fn of_file(path: &Path) -> Result<Vec<Triangle>, String> {
    let wrong = |error: String| format!("{}: {error}", path.display());
    let ending = (path.extension()).map(|it| it.to_string_lossy().to_ascii_lowercase());
    match ending.as_deref() {
        Some("mdl") => {
            let (mdl, mdx) = odyssey_mdl::read_mdl_mdx(path)?;
            let model = Model::parse(&mdl, &mdx).map_err(|error| wrong(error.to_string()))?;
            Ok(of_model(&ModelIr::from_model(&model)))
        }
        Some("glb") => {
            let bytes = std::fs::read(path).map_err(|error| wrong(error.to_string()))?;
            let mut found = Vec::new();
            for mesh in model_glb::read_glb(&bytes).map_err(wrong)? {
                add(&mut found, &mesh.positions, &mesh.indices, |at| at);
            }
            Ok(found)
        }
        _ => Err(wrong(
            "a model is an .mdl or a .glb file. Add --game k1 or --game tsl for the name of a \
             model of a game"
                .to_string(),
        )),
    }
}

/// The triangles that are drawn of a model at rest.
fn of_model(model: &ModelIr) -> Vec<Triangle> {
    let mut found = Vec::new();
    for mesh in &model.meshes {
        let world = &model.nodes[mesh.node].world;
        add(&mut found, &mesh.positions, &mesh.indices, |at| {
            model_glb::transform_point(world, at)
        });
    }
    found
}

fn add(
    found: &mut Vec<Triangle>,
    corners: &[[f32; 3]],
    indices: &[u32],
    place: impl Fn([f32; 3]) -> [f32; 3],
) {
    let (triangles, _) = indices.as_chunks::<3>();
    found.extend(triangles.iter().filter_map(|triangle| {
        let corner = |index: u32| corners.get(index as usize).map(|at| place(*at));
        Some([
            corner(triangle[0])?,
            corner(triangle[1])?,
            corner(triangle[2])?,
        ])
    }));
}
