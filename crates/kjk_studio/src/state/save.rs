//! Project saving, script compilation, play/walk launches, and console commands.

#[allow(unused_imports)]
use super::*;

/// Where the view looks down to the level, and the way the camera faces
/// (degrees from +X): a place for the player to start (`kjk play --at`).
pub(crate) fn view_spot(
    state: &mut EditorState,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Result<([f32; 3], f32), String> {
    let ray = view_centre(cameras)
        .and_then(|centre| ray_at(cameras, centre))
        .ok_or("the view has no camera")?;
    let at = ground(state, ray).ok_or("Camera center is not pointing at a floor.")?;
    // The ray is in the game's space already (`ray_at`). It was turned
    // there a second time, which put the camera's tilt where its sideways
    // part belongs: a camera that looked a little down faced 0 or 180.
    let facing = ray.1.y.atan2(ray.1.x).to_degrees();
    Ok((at, facing))
}

/// A place to start, as `--at` takes it: X,Y,Z,FACING.
pub(super) fn at_value((at, facing): ([f32; 3], f32)) -> String {
    format!("{},{},{},{facing:.0}", at[0], at[1], at[2])
}

/// The `--at` of a place to start, as one argument. Given as `--at` and
/// the place after it, a place whose X is under 0 begins with a minus
/// sign, which kjk read as an option and refused.
pub(super) fn at_arg(spot: ([f32; 3], f32)) -> String {
    format!("--at={}", at_value(spot))
}

/// Returns the configured Ed25519 signing key path when `KJK_SIGNING_KEY` is
/// set or `<kjk>/studio/signing-key.toml` exists.
pub(super) fn configured_signing_key() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("KJK_SIGNING_KEY") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    studio_core::studio_folder(|var| std::env::var(var).ok())
        .map(|dir| dir.join("signing-key.toml"))
        .filter(|path| path.is_file())
}

/// Returns the active unkept bake folder when a fresh bake is previewed and
/// has not yet been saved into `<project>/bakes/<module>/`.
pub(super) fn fresh_bake(state: &EditorState) -> Option<PathBuf> {
    let bake = state.bake.as_ref()?;
    let kept = bake_kept(state);
    if kept.as_deref() == Some(bake.as_path()) {
        return None;
    }
    bake.is_dir().then(|| bake.clone())
}

/// `kjk` with the mods and the lighting of test play. The saves of a test go to
/// a folder of their own.
fn test_play(state: &EditorState) -> Result<std::process::Command, String> {
    let project = &state.editor.project;
    let profile = crate::test_play::write_play_profile(project)?;
    let mut game = std::process::Command::new(&state.setup.program);
    game.args(lighting_args(state));
    game.arg(crate::child::profile_arg(&profile));
    if let Ok(saves) =
        studio_core::launch::test_saves_folder(&project.id, |var| std::env::var(var).ok())
    {
        let _ = std::fs::create_dir_all(&saves);
        game.env("KJK_SAVES", saves);
    }
    Ok(game)
}

/// Starts `kjk play` on the project's module, at its entry or at `spot`.
pub(super) fn play(state: &mut EditorState, spot: Option<([f32; 3], f32)>) -> Result<(), String> {
    let mut play = test_play(state)?;
    if let Some(bake) = fresh_bake(state) {
        play.arg("--bake").arg(bake);
    }
    let module = state.editor.project.module.clone();
    play.arg("play");
    play.arg(format!("--stage={module}"));
    play.args(["--class", "jedi"]);
    if let Some(spot) = spot {
        play.arg(at_arg(spot));
    }
    play.spawn()
        .map_err(|error| format!("kjk play did not start: {error}"))?;
    let at = spot.map_or_else(String::new, |spot| format!(" at {}", at_value(spot)));
    let lit = crate::play_lighting::choice(state.play_lighting).name;
    let mods = crate::test_play::shown(&state.editor.project);
    state.say(format!(
        "kjk play started on {module}{at}. Lighting: {lit}. Mods: {mods}."
    ));
    Ok(())
}

/// The `--lighting` that Play passes kjk (`play_lighting`): none when the
/// game's options choose.
pub(super) fn lighting_args(state: &EditorState) -> Vec<&'static str> {
    match state.play_lighting {
        Some(lighting) => vec!["--lighting", lighting],
        None => Vec::new(),
    }
}

/// Starts play's walk mode (`kjk play --walk`) on the project, lit as the
/// view is: its mode, its bake (`--bake`), and ephemeral `--profile`.
pub(crate) fn walk(state: &mut EditorState, spot: Option<([f32; 3], f32)>) -> Result<(), String> {
    use kjk_game::light_mode::Mode;
    let mut walk = test_play(state)?;
    if let (Mode::Baked, Some(bake)) = (state.light_view, &state.bake) {
        walk.arg("--bake").arg(bake);
    }
    let module = state.editor.project.module.clone();
    walk.arg("play");
    walk.arg(format!("--stage={module}"));
    walk.arg("--walk");
    if let Some(spot) = spot {
        walk.arg(at_arg(spot));
    }
    walk.env(
        "KJK_FITTED_LIGHTS",
        match state.light_view {
            Mode::Off => "off",
            Mode::Live => "on",
            Mode::LampsOnly => "lamps",
            Mode::Baked => "baked",
        },
    );
    if let Some(folder) = &state.setup.light_data {
        walk.env("KJK_LIGHT_DATA", folder);
    }
    walk.spawn()
        .map_err(|error| format!("kjk play --walk did not start: {error}"))?;
    state.say(format!("walk mode started on {module}"));
    Ok(())
}

/// Saves (which writes and compiles the scripts), then tries `name` for the
/// object tagged `on` (else the player) in the module installed headless.
pub(super) fn try_script(
    state: &mut EditorState,
    name: &str,
    on: Option<&str>,
    debug: bool,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Result<(), String> {
    if state.script_try.is_some() {
        return Err("a script is being tried".into());
    }
    let name = name.to_ascii_lowercase();
    // Before the save, and before the name becomes a file's.
    if let Some(problem) = studio_core::checks::script_problem(&name) {
        return Err(problem);
    }
    command(state, &["save"], cameras)?;
    if let Some(why) = state.script_errors.get(&name) {
        return Err(format!("{name} did not compile: {why}"));
    }
    let project = &state.editor.project;
    let profile = crate::test_play::write_work_profile(project)?;
    let debug_dir = project.folder.join(".kjk-studio").join("debug");
    let plan = crate::script_edit::Plan {
        program: state.setup.program.clone(),
        profile,
        game: project.game.clone(),
        module: project.module.clone(),
        script: name.clone(),
        on: on.map(str::to_string),
        seconds: 3.0,
        debug: (debug.then(|| studio_core::scripts::file(&debug_dir, &name, "ndb"))).flatten(),
        conversation: None,
    };
    state.script_try = Some(crate::script_edit::Try::start(plan));
    state.say(format!("trying {name} for {}", on.unwrap_or("the player")));
    Ok(())
}

/// Compiles the project's scripts (`studio_core::scripts`) from `override/`
/// into `.kjk-studio/debug/` (never writing `.ncs` into `override/`).
pub(super) fn compile_scripts(state: &mut EditorState) {
    let source_folder = state.editor.project.override_dir();
    if studio_core::scripts::sources(&source_folder).is_empty() {
        return;
    }
    let Some(catalog) = state.setup.catalog.clone() else {
        state.say("Compile failed: nwscript.nss not found in game install.");
        return;
    };
    let debug_folder = state
        .editor
        .project
        .folder
        .join(".kjk-studio")
        .join("debug");
    let folder = &state.editor.project.folder;
    if let Err(why) = mod_files::check(folder, &debug_folder, mod_files::To::Change) {
        state.say(format!("kjk Studio did not compile the scripts. {why}."));
        return;
    }
    let resolver = state.setup.resolver.clone();
    let install = |name: &str| resolver.read(name, ResType::NSS);
    let compiled =
        studio_core::scripts::compile_all(&source_folder, &debug_folder, None, &install, &catalog);
    state.script_errors.clear();
    state.script_round = state.script_round.wrapping_add(1);
    let good = compiled.iter().filter(|each| each.outcome.is_ok()).count();
    for each in compiled {
        if let Err(why) = each.outcome {
            state.say(format!("Compile error in {}: {why}", each.name));
            state.script_errors.insert(each.name, why);
        }
    }
    if good > 0 {
        state.say(format!("Compiled {good} project scripts."));
    }
}

/// Copies into the project the cuts of each Jedi Academy level that its
/// map places rooms of and that it does not keep itself (`ja/cuts/<stem>.toml`).
pub(super) fn copy_cuts(state: &mut EditorState) -> Result<(), String> {
    let folder = state.editor.project.folder.clone();
    let levels: std::collections::BTreeSet<String> = (state.editor.project.map.iter())
        .flat_map(|map| &map.rooms)
        .filter_map(|room| match &room.source {
            level_data::map::RoomSource::Ja { level, .. } => Some(level.clone()),
            level_data::map::RoomSource::Kotor { .. } => None,
        })
        .collect();
    for level in levels {
        let own = studio_core::project::cut_path(&folder, &level);
        if own.exists() {
            continue;
        }
        let Some(from) = (state.setup.rooms.iter())
            .filter(|room| room.ja.as_ref().is_some_and(|ja| ja.level == level))
            .find_map(|room| room.ja_from.clone())
        else {
            continue;
        };
        let source = studio_core::project::cut_path(&from, &level);
        if !source.is_file() {
            continue;
        }
        mod_files::write(&folder, &own, &mod_files::read(&from, &source)?)?;
        state.say(format!(
            "Copied Jedi Academy cuts for {level} into {}.",
            own.display()
        ));
    }
    Ok(())
}

/// Writes the scripts. A script that was left alone is an error.
pub(super) fn write_whole_drafts(state: &mut EditorState) -> Result<(), String> {
    studio_core::keep::all_saved(&state.write_drafts()?)
}

/// Saves the project (`save_timed`) and keeps how long the save took
/// (`Timings::save_ms`).
pub(crate) fn save(state: &mut EditorState) -> Result<(), String> {
    let started = std::time::Instant::now();
    let saved = save_timed(state);
    state.timings.save_ms = started.elapsed().as_secs_f32() * 1000.0;
    state.saves += u64::from(saved.is_ok());
    saved
}

/// Saves the mod folder with the script drafts (`Editor::save_with`), compiles
/// scripts, refreshes the opened `Install` so runtime caches pick up the saved
/// files (plan section 5.6), and clears the recovery snapshot. When the save
/// left a file alone, the recovery snapshot stays, the project stays unsaved and
/// the save is an error, although every other file was written.
pub(super) fn save_timed(state: &mut EditorState) -> Result<(), String> {
    let warnings: Vec<String> = state
        .editor
        .project
        .problems()
        .into_iter()
        .map(|problem| problem.message)
        .collect();
    for warning in warnings {
        state.say(warning);
    }
    forget_bake(state);
    state.look.again();
    copy_cuts(state)?;
    let left = state.editor.save_with(&state.scripts_to_write())?;
    state.scripts_written();
    if left.is_empty() {
        crate::recover::clear(state);
        state.say(format!(
            "Saved project to {}.",
            state.editor.project.folder.display()
        ));
    }
    compile_scripts(state);
    // Refresh the opened Install after save so runtime caches pick up edits
    // without restarting the process (plan section 5.6).
    open_install_again(state);
    studio_core::keep::all_saved(&left)
}

/// Opens the game again with the files and the mods that the project has now.
/// The old one stays when that does not work.
pub(super) fn open_install_again(state: &mut EditorState) {
    if state.setup.proving_ground {
        return;
    }
    let discovery = vfs::discover(|var| std::env::var(var).ok());
    if let Ok(install) =
        crate::open_project_install(&discovery, state.setup.game, &state.editor.project)
    {
        state.setup.install = Some(install);
        if state.setup.left_out.take().is_some() {
            state.look.again();
            state.say("kjk can load the project and its mods now. Open the project again to see their textures and models.");
        }
    }
}

/// The kinds of fitting the project changed: each that differs from how
/// the built-in light data holds it.
pub(crate) fn kinds_own(state: &EditorState) -> Vec<studio_core::LightKind> {
    (state.editor.project.kinds.iter())
        .filter(|kind| {
            state
                .kind_originals
                .get(&(kind.texture.to_ascii_lowercase(), kind.on))
                .is_none_or(|original| original.as_ref() != Some(*kind))
        })
        .cloned()
        .collect()
}

/// Whether the level's room levels are the project's own.
pub(crate) fn levels_own(state: &EditorState) -> bool {
    state.editor.project.levels != state.levels_original
}

/// The bake the project keeps of the level being edited, if it keeps one.
pub(crate) fn bake_kept(state: &EditorState) -> Option<PathBuf> {
    bake_facts(state).0
}

/// Whether this mod explicitly replaces an installed level's built-in
/// `fittings.toml` lights (`own_lights = true`, decision D23).
pub(crate) fn lights_own(state: &EditorState) -> bool {
    state.editor.project.map.is_none() && state.editor.project.area_file.own_lights == Some(true)
}

/// A panel waiting for the drawn scene (`EditorState::pending_match`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PanelMatch {
    /// A new panel, placed at this point of the level.
    New([f32; 3]),
    /// The panel at this place among the level's props.
    Of(usize),
}

/// How far from a panel a surface may be for the panel to match it, in
/// metres.
pub(super) const MATCH_REACH: f32 = 3.0;

/// The point of the triangle `a` `b` `c` nearest to `p` (Ericson,
/// "Real-Time Collision Detection", 5.1.5).
pub(super) fn nearest_on_triangle(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denominator = 1.0 / (va + vb + vc);
    a + ab * (vb * denominator) + ac * (vc * denominator)
}

/// The textured surface of the level's rooms nearest to `at`, within
/// `MATCH_REACH`: its texture, how many metres its texture takes to repeat
/// there, and the way the surface faces.
pub(crate) fn surface_near(scene: &LoadedScene, at: [f32; 3]) -> Option<(String, f32, Vec3)> {
    let at = Vec3::from_array(at);
    let mut best: Option<(f32, String, f32, Vec3)> = None;
    for room in &scene.rooms {
        let Some(placed) = room.model.and_then(|model| scene.models.get(model)) else {
            continue;
        };
        let frame = kjk_game::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            let Some(texture) = mesh.texture.as_ref().filter(|name| !name.is_empty()) else {
                continue;
            };
            if mesh.uv1.len() != mesh.positions.len() {
                continue;
            }
            let Some(node) = placed.ir.nodes.get(mesh.node) else {
                continue;
            };
            let node = frame * kjk_game::scene::to_mat4(&node.world);
            let points: Vec<Vec3> = (mesh.positions.iter())
                .map(|point| node.transform_point3(Vec3::from_array(*point)))
                .collect();
            for face in mesh.indices.as_chunks::<3>().0 {
                let [i, j, k] = face.map(|corner| corner as usize);
                let (Some(a), Some(b), Some(c)) = (points.get(i), points.get(j), points.get(k))
                else {
                    continue;
                };
                let away = nearest_on_triangle(at, [*a, *b, *c]).distance(at);
                if away > MATCH_REACH || best.as_ref().is_some_and(|(nearest, ..)| away >= *nearest)
                {
                    continue;
                }
                let across = (*b - *a).cross(*c - *a);
                let [ua, ub, uc] = [i, j, k].map(|corner| Vec2::from_array(mesh.uv1[corner]));
                let mapped = (ub - ua).perp_dot(uc - ua).abs();
                if across.length() < 1e-6 || mapped < 1e-9 {
                    continue;
                }
                let tile = (across.length() / mapped).sqrt();
                best = Some((away, texture.to_ascii_lowercase(), tile, across.normalize()));
            }
        }
    }
    best.map(|(_, texture, tile, facing)| (texture, tile, facing))
}

/// Matches a panel to the level's surface nearest to it (`surface_near`).
/// A new panel takes that surface's texture and how often it repeats, and
/// lies along the surface: flat on a floor or under a ceiling, upright
/// against a wall, with its middle at the point. A panel the level has
/// takes the texture and how often it repeats, and stays as it lies. The answer
/// says what the panel matches.
pub(crate) fn match_surface(
    state: &mut EditorState,
    scene: &LoadedScene,
    wanted: PanelMatch,
) -> Result<String, String> {
    let none = || format!("No textured surface within {MATCH_REACH} m to match.");
    let tiles = studio_core::area::TILES;
    state.refused = None;
    let (texture, tile) = match wanted {
        PanelMatch::New(at) => {
            let (texture, tile, facing) = surface_near(scene, at).ok_or_else(none)?;
            let name = free_area_name(
                &state.editor.project,
                studio_core::EntryKind::Panel,
                "panel",
            );
            let ([wide, thick, tall], _) = studio_core::area::NEW_PANEL;
            let tile = tile.clamp(tiles.0, tiles.1);
            let mut panel = level_data::area::Panel {
                name,
                texture: texture.clone(),
                position: at,
                size: [wide, thick, tall],
                yaw: 0.0,
                scale: 1.0,
                tile,
                offset: [0.0; 2],
                solid: true,
            };
            if facing.z.abs() > 0.7 {
                panel.size = [wide, tall, thick];
            } else {
                panel.yaw = (-facing.x).atan2(facing.y).to_degrees();
                panel.position[2] -= tall * 0.5;
            }
            state.apply(Edit::AddPanel(panel));
            (texture, tile)
        }
        PanelMatch::Of(index) => {
            let mut panel = (state.editor.project.area_file.panels.get(index).cloned())
                .ok_or("The panel to match is gone.")?;
            let mut middle = panel.position;
            middle[2] += panel.size[2] * panel.scale * 0.5;
            let (texture, tile, _) = surface_near(scene, middle).ok_or_else(none)?;
            let tile = tile.clamp(tiles.0, tiles.1);
            panel.texture = texture.clone();
            panel.tile = tile;
            state.apply(Edit::SetPanel(index, panel));
            (texture, tile)
        }
    };
    match state.refused.take() {
        Some(why) => Err(why),
        None => Ok(format!(
            "Panel matched to {texture}, repeating every {tile:.2} m."
        )),
    }
}

/// The selected panel: its index and a clone of the panel.
pub(super) fn selected_panel(
    state: &EditorState,
) -> Result<(usize, level_data::area::Panel), String> {
    let Target::Panel(at) = selected(state)? else {
        return Err("select a panel first".into());
    };
    let panel =
        (state.editor.project.area_file.panels.get(at).cloned()).ok_or("select a panel first")?;
    Ok((at, panel))
}

/// `texture` in lowercase if the game has a texture of that name.
pub(super) fn known_texture(state: &EditorState, texture: &str) -> Result<String, String> {
    let texture = texture.to_ascii_lowercase();
    match kjk_game::viewer::texture(&state.setup.resolver, &texture) {
        Some(_) => Ok(texture),
        None => Err(format!("The game has no texture {texture}.")),
    }
}

/// Places the game's model `model` as a prop, solid as the box round it.
pub(crate) fn add_kotor_prop(
    state: &mut EditorState,
    model: &str,
    position: [f32; 3],
    scale: f32,
) -> Result<(), String> {
    let mut prop = Prop {
        name: free_area_name(&state.editor.project, studio_core::EntryKind::Prop, "prop"),
        source: level_data::area::Source::Kotor,
        model: model.to_ascii_lowercase(),
        position,
        yaw: 0.0,
        scale,
        solid: true,
        bounds: None,
    };
    let key = prop.key();
    if !state.prop_models.contains_key(&key) {
        let read = project_props::kotor_model(&state.setup.resolver, &prop.model);
        state.prop_models.insert(key.clone(), read);
    }
    let read = state.prop_models[&key].as_ref().map_err(String::clone)?;
    let (low, high) = project_props::bounds(read)
        .ok_or_else(|| format!("the model {} has no mesh to draw", prop.model))?;
    prop.bounds = Some((low, high));
    state.apply(Edit::AddProp(prop));
    Ok(())
}

/// The game's models that the picker offers as KOTOR props: each model a
/// row of `placeables.2da` names that the game has, once, by name.
pub(crate) fn kotor_models(state: &mut EditorState) -> std::sync::Arc<Vec<String>> {
    if let Some(models) = &state.kotor_models {
        return models.clone();
    }
    let resolver = &state.setup.resolver;
    let names: std::collections::BTreeSet<String> = (resolver.two_da("placeables").into_iter())
        .flat_map(|table| {
            (0..table.cells.len())
                .filter_map(|row| table.resref(row, "modelname"))
                .map(|name| name.to_ascii_lowercase())
                .collect::<Vec<_>>()
        })
        .collect();
    let models: Vec<String> = (names.into_iter())
        .filter(|name| resolver.find(name, ResType::MDL).is_some())
        .collect();
    let models = std::sync::Arc::new(models);
    state.kotor_models = Some(models.clone());
    models
}

/// The file or folder `path` that a command names, as the command may use
/// it. A command from the window or the command line is the person's own,
/// and uses any path. A command that an AI sent
/// (`EditorState::from_link`) uses a path only in the folders of its use
/// `of` (`studio_core::agent_link::check`). An agent reads text other people
/// wrote (a mod's files, a project's conversations), and a line it was
/// talked into sending must not write over a file of the person's.
pub(crate) fn link_path(
    state: &EditorState,
    path: &str,
    of: agent_link::Use,
) -> Result<PathBuf, String> {
    if !state.from_link {
        return Ok(PathBuf::from(path));
    }
    let folders = agent_link::Folders {
        link: crate::agent::link_folder(),
        project: Some(state.editor.project.folder.clone()),
        exports: studio_core::studio_folder(|var| std::env::var(var).ok())
            .map(|folder| folder.join("exports")),
        bakes: crate::light_kinds_of(&state.setup.program),
    };
    // Return the canonical path validated by `check_path` so callers never
    // follow a symlink planted under an allowed folder (finding 3).
    agent_link::check_path(std::path::Path::new(path), of, &folders)
}

/// `edit` commands from `--cmds`, in order, routed through `CommandBus`.
pub(crate) fn commands_from_console(
    mut state: ResMut<EditorState>,
    mut requests: ResMut<console::EditRequests>,
    cameras: Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    let state = &mut *state;
    let prev_source = state.active_source;
    state.active_source = studio_core::bus::CommandSource::Script;
    for words in std::mem::take(&mut requests.0) {
        if let ["pick", x, y] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            let (Ok(x), Ok(y)) = (number(x), number(y)) else {
                state.say("edit pick takes a point of the view in pixels");
                continue;
            };
            state.pending_pick = Some(Vec2::new(x, y));
            state.pending_pick_adds = false;
            continue;
        }
        // The window's own state (`ui`): its tool, the picker's tab and
        // search, for scripted screenshots.
        if words.first().is_some_and(|word| word == "ui") {
            state.pending_ui.push(words[1..].to_vec());
            continue;
        }
        const CHAR_VERBS: &[&str] = &[
            "mpfb",
            "char",
            "character",
            "stage",
            "lighting",
            "light_yaw",
            "light_set",
            "repro",
            "lod",
            "clip",
            "talk",
            "speech",
            "eyelids",
            "face",
            "physics",
            "debug",
        ];
        if state.character_mode
            && words
                .first()
                .is_some_and(|word| CHAR_VERBS.iter().any(|v| v.eq_ignore_ascii_case(word)))
        {
            state.pending_char_commands.push(words);
            continue;
        }
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        run(state, &words, &cameras);
    }
    state.active_source = prev_source;
}
