//! Scene building, geometry raycasting, collision/walkmesh queries, and redraws.

#[allow(unused_imports)]
use super::*;
use crate::run::Job;

/// Template resource type for a GIT object kind.
pub(crate) fn kind_restype(kind: Kind) -> ResType {
    match kind {
        Kind::Creature => ResType::UTC,
        Kind::Door => ResType::UTD,
        Kind::Placeable => ResType::UTP,
        Kind::Trigger => ResType::UTT,
        Kind::Waypoint => ResType::UTW,
        Kind::Sound => ResType::UTS,
        Kind::Encounter => ResType::UTE,
        Kind::Store => ResType::UTM,
    }
}

/// Returns the project's kept bake directory (`<project>/bakes/<module>`) if it
/// contains at least one baked lightmap file. A bake with a link to a place
/// outside the mod is not shown, because the game's code reads its files.
pub(crate) fn kept_bake_dir(folder: &Path, module: &str) -> Option<PathBuf> {
    let dir = studio_core::project::kept_bake_path(folder, module);
    let files = mod_files::list(folder, &dir);
    let inside = |file: &PathBuf| mod_files::check(folder, file, mod_files::To::Read).is_ok();
    let lit = files.iter().any(|file| {
        let name = file.file_name().and_then(|name| name.to_str());
        file.is_file() && name.is_some_and(level_data::is_baked_lightmap)
    });
    (lit && files.iter().all(inside)).then_some(dir)
}

/// Metadata path storing what a project's kept bake was made from. Kept inside
/// `.kjk-studio/bakes/` so `bakes/<module>/` contains only runtime bake files.
pub(super) fn made_from_path(folder: &Path, module: &str) -> PathBuf {
    folder
        .join(".kjk-studio")
        .join("bakes")
        .join(format!("{}.made-from", module.to_ascii_lowercase()))
}

/// Parses shipped `data/lights/<game>.toml` light kinds once.
pub(super) fn shipped_kinds(game: &str) -> &'static [LightKind] {
    static K1: std::sync::OnceLock<Vec<LightKind>> = std::sync::OnceLock::new();
    static TSL: std::sync::OnceLock<Vec<LightKind>> = std::sync::OnceLock::new();
    let (cell, raw) = if game.eq_ignore_ascii_case("tsl") {
        (&TSL, SHIPPED_TSL_KINDS)
    } else {
        (&K1, SHIPPED_K1_KINDS)
    };
    cell.get_or_init(|| {
        let with_header = format!("schema_version = 1\n{raw}");
        level_data::kinds::KindsFile::parse(&with_header).map_or_else(|_| Vec::new(), |kf| kf.kinds)
    })
}

/// Looks up a built-in light kind for `game`, `texture`, and `on`.
pub(crate) fn shipped_kind_for(game: &str, texture: &str, on: Fixture) -> Option<LightKind> {
    shipped_kinds(game)
        .iter()
        .find(|kind| kind.texture.eq_ignore_ascii_case(texture) && kind.on == on)
        .cloned()
}

/// Local triangles of a `CollisionBox` centred at `[0.0; 3]` with `yaw = 0.0`.
pub(super) fn box_triangles(shape: &CollisionBox) -> Vec<[[f32; 3]; 3]> {
    let [hx, hy, hz] = [
        shape.size[0] * 0.5,
        shape.size[1] * 0.5,
        shape.size[2] * 0.5,
    ];
    let c = [
        [-hx, -hy, -hz],
        [hx, -hy, -hz],
        [hx, hy, -hz],
        [-hx, hy, -hz],
        [-hx, -hy, hz],
        [hx, -hy, hz],
        [hx, hy, hz],
        [-hx, hy, hz],
    ];
    vec![
        [c[0], c[2], c[1]],
        [c[0], c[3], c[2]],
        [c[4], c[5], c[6]],
        [c[4], c[6], c[7]],
        [c[0], c[1], c[5]],
        [c[0], c[5], c[4]],
        [c[2], c[3], c[7]],
        [c[2], c[7], c[6]],
        [c[0], c[4], c[7]],
        [c[0], c[7], c[3]],
        [c[1], c[2], c[6]],
        [c[1], c[6], c[5]],
    ]
}

/// Top walkable triangles of a `CollisionBox` in world space.
pub(super) fn box_top_triangles(shape: &CollisionBox) -> [[[f32; 3]; 3]; 2] {
    let [hx, hy, hz] = [
        shape.size[0] * 0.5,
        shape.size[1] * 0.5,
        shape.size[2] * 0.5,
    ];
    let (sin, cos) = collision::trig::sin_cos_deg(shape.yaw);
    let corner = |dx: f32, dy: f32| {
        [
            shape.centre[0] + dx * cos - dy * sin,
            shape.centre[1] + dx * sin + dy * cos,
            shape.centre[2] + hz,
        ]
    };
    let a = corner(-hx, -hy);
    let b = corner(hx, -hy);
    let c = corner(hx, hy);
    let d = corner(-hx, hy);
    [[a, b, c], [a, c, d]]
}

/// Converts a game runtime fitted `Light` into a `studio_core::Light` for
/// inspector display.
pub(super) fn from_game_light(light: &game_render::fitted_lights::Light) -> Light {
    Light {
        name: String::new(),
        at: light.at.to_array(),
        colour: light.colour.to_array(),
        radius: light.radius,
        aim: light.aim.to_array(),
        cone: light.cone,
        way: light.way.to_array(),
        half: light.half,
        texture: String::new(),
        reason: String::new(),
    }
}

/// Builds a live `LevelData` combining the project's lower-mod layers with its
/// current unsaved edits (leaving own props/panels/effects for Studio's direct
/// preview pass so Studio retains exact model indices).
pub(super) fn live_level_data(
    state: &EditorState,
) -> (std::sync::Arc<kjk_game::level_data::LevelData>, usize) {
    let module = state.editor.project.module.to_ascii_lowercase();
    let mut data = state
        .setup
        .install
        .as_ref()
        .map_or_else(kjk_game::level_data::LevelData::default, |inst| {
            (**inst.level_data()).clone()
        });
    let mut area = state.editor.project.effective_area();
    // Remember how many lower-mod lamps precede the project's own lamps in the
    // merged `area.lamps` so `Target::Lamp(i)` maps to the right `scene.lamps`
    // slot.
    let own_lamp_names: std::collections::HashSet<String> = state
        .editor
        .project
        .area_file
        .lamps
        .iter()
        .map(|l| l.name.to_ascii_lowercase())
        .collect();
    let lower_lamp_count = area
        .lamps
        .iter()
        .filter(|l| !own_lamp_names.contains(&l.name.to_ascii_lowercase()))
        .count();
    // Keep only lower-mod props/panels in `level_data` (own props/panels are
    // placed directly via `project_props::add` below so `drawn.things` has
    // exact model indices for selection/gizmos).
    let own_prop_names: std::collections::HashSet<String> = state
        .editor
        .project
        .area_file
        .props
        .iter()
        .map(|p| p.name.to_ascii_lowercase())
        .collect();
    let own_panel_names: std::collections::HashSet<String> = state
        .editor
        .project
        .area_file
        .panels
        .iter()
        .map(|p| p.name.to_ascii_lowercase())
        .collect();
    area.props
        .retain(|p| !own_prop_names.contains(&p.name.to_ascii_lowercase()));
    area.panels
        .retain(|p| !own_panel_names.contains(&p.name.to_ascii_lowercase()));
    area.effects.clear();
    data.areas.insert(module.clone(), area);

    // Merge current project's kind overrides onto lower-mod kinds.
    for own in &state.editor.project.kinds {
        if let Some(existing) = data
            .kinds
            .iter_mut()
            .find(|k| k.texture.eq_ignore_ascii_case(&own.texture) && k.on == own.on)
        {
            *existing = own.clone();
        } else {
            data.kinds.push(own.clone());
        }
    }
    if let Some(map) = &state.editor.project.map {
        data.maps.insert(module.clone(), map.clone());
    }
    if state.light_view != kjk_game::light_mode::Mode::Baked {
        data.bakes.remove(&module);
    }
    (std::sync::Arc::new(data), lower_lamp_count)
}

/// Builds a lightweight proving-ground `LoadedScene` (`course`) so `kjk-studio`
/// can edit and run the CI short demo without any game install on disk.
pub(super) fn proving_ground_scene(
    module: &str,
    game: Game,
    level_data: std::sync::Arc<kjk_game::level_data::LevelData>,
    lighting_mode: kjk_game::light_mode::Mode,
) -> LoadedScene {
    let world = kjk_game::course::course();
    let (ir, course_textures) = kjk_game::course::model(&world);
    let models = vec![Placed {
        is_static: true,
        ..Placed::at(ir, [0.0; 3])
    }];
    LoadedScene {
        loose: None,
        name: module.to_string(),
        game: Some(game),
        models,
        textures: course_textures.into_iter().collect(),
        images: Default::default(),
        missing: Vec::new(),
        missing_body_textures: Vec::new(),
        default_envmap: None,
        camera_styles: Default::default(),
        probes: std::sync::Arc::new(kjk_game::light_probes::AreaProbes::default()),
        sky: kjk_game::sky_now::SceneSky::default(),
        lightmaps: false,
        baked: false,
        lighting_mode,
        level_data,
        area_data: Default::default(),
        area_source: None,
        dark_unlit: false,
        indirect_bake: false,
        stored_lightmaps: BTreeMap::new(),
        relight: None,
        unlit_lightmaps: Default::default(),
        unlit_room_meshes: BTreeMap::new(),
        water_sdf: None,
        surroundings: None,
        ground: None,
        creature_files: Default::default(),
        walls: None,
        floor_shapes: None,
        hanging: None,
        look: None,
        builds: Default::default(),
        entry: Some(([0.0, 0.0, 0.0], [0.0, 1.0])),
        missing_models: Vec::new(),
        rooms: Vec::new(),
        acoustics: Vec::new(),
        own_fx: Vec::new(),
        instances: 0,
        creatures: 0,
        creature_refusals: Vec::new(),
        missing_clips: Vec::new(),
        creature_notes: Vec::new(),
        weapons: 0,
        ambient: [0.35, 0.35, 0.38],
        fog: None,
        cameras: Vec::new(),
        pull_backs: Vec::new(),
        map: None,
        cutscene_models: BTreeMap::new(),
        stunt_placeables: Default::default(),
        lit: true,
        blades: Vec::new(),
        shown: Vec::new(),
        effects: kjk_game::viewer::Effects::default(),
        doors: Vec::new(),
        instance_models: BTreeMap::new(),
        lamps: Vec::new(),
        sun: None,
        windowed: false,
        sky_at: None,
        creature_views: Vec::new(),
        arms: BTreeMap::new(),
        sound: None,
        grass: None,
        weather: kjk_game::viewer::SceneWeather::default(),
        ambient_effects: Vec::new(),
    }
}

/// A flat colour as a 4 by 4 texture.
pub(super) fn colour_texture(rgba: [u8; 4]) -> TextureIr {
    TextureIr {
        width: 4,
        height: 4,
        encoding: Encoding::Rgba8,
        mips: vec![rgba.repeat(16)],
        cube: false,
        frames: 1,
        facts: TextureFacts {
            alpha: rgba[3] < 255,
            two_sided: true,
            ..TextureFacts::default()
        },
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

/// `texture` for a see-through layer on the floor. It is drawn before the
/// triggers', which lie over it and would hide it otherwise.
fn on_the_floor(mut texture: TextureIr) -> TextureIr {
    texture.facts.sort_key = Some(asset_odyssey::texture::ON_THE_FLOOR);
    texture
}

/// A model of one node and one mesh of `triangles` in its own space,
/// coloured by `texture`.
pub(super) fn flat_model(
    name: &str,
    triangles: &[[[f32; 3]; 3]],
    texture: &str,
    glow: bool,
) -> ModelIr {
    let mut positions = Vec::with_capacity(triangles.len() * 3);
    let mut normals = Vec::with_capacity(triangles.len() * 3);
    for [a, b, c] in triangles {
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = Vec3::from_array([
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ])
        .normalize_or(Vec3::Z)
        .to_array();
        positions.extend([*a, *b, *c]);
        normals.extend([n; 3]);
    }
    let count = positions.len();
    ModelIr {
        id: 0,
        name: name.to_string(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: name.to_string(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: false,
        }],
        meshes: vec![MeshIr {
            node: 0,
            positions,
            normals,
            uv1: vec![[0.5, 0.5]; count],
            uv2: Vec::new(),
            indices: (0..count as u32).collect(),
            texture: Some(texture.to_string()),
            lightmap: None,
            transparency_hint: 0,
            skinned: false,
            shadow: false,
            self_illum: if glow { [1.0; 3] } else { [0.0; 3] },
            alpha: 1.0,
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            uv_scroll: None,
            skin: None,
            dangly: None,
            referenced: false,
        }],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

/// A light's marker texture: its name and its colour, the colour scaled so
/// its strongest channel is full.
pub(crate) fn light_texture(colour: [f32; 3]) -> (String, [u8; 4]) {
    let most = colour.iter().fold(0.0f32, |a, b| a.max(*b)).max(1e-3);
    let [r, g, b] = colour.map(|value| ((value / most).clamp(0.0, 1.0) * 255.0) as u8);
    (
        format!("kjk-editor-light-{r:02x}{g:02x}{b:02x}"),
        [r, g, b, 255],
    )
}

/// The marker colour of each kind.
pub(crate) fn kind_colour(kind: Kind) -> (&'static str, [u8; 4]) {
    match kind {
        Kind::Creature => ("kjk-editor-creature", [255, 80, 80, 255]),
        Kind::Door => ("kjk-editor-door", [170, 120, 255, 255]),
        Kind::Placeable => ("kjk-editor-placeable", [255, 190, 60, 255]),
        Kind::Trigger => ("kjk-editor-trigger", [80, 220, 255, 255]),
        Kind::Waypoint => ("kjk-editor-waypoint", [90, 255, 120, 255]),
        Kind::Sound => ("kjk-editor-sound", [255, 120, 220, 255]),
        Kind::Encounter => ("kjk-editor-encounter", [255, 255, 255, 255]),
        Kind::Store => ("kjk-editor-store", [255, 255, 120, 255]),
    }
}

pub(crate) const PROP_MARKER: (&str, [u8; 4]) = ("kjk-editor-prop", [120, 200, 255, 255]);
/// A lamp placed by hand: warm yellow.
pub(crate) const LAMP_MARKER: (&str, [u8; 4]) = ("kjk-editor-lamp", [255, 210, 90, 255]);
pub(crate) const EFFECT_MARKER: (&str, [u8; 4]) = ("kjk-editor-effect", [255, 140, 70, 255]);
pub(crate) const ENTRY_MARKER: (&str, [u8; 4]) = ("kjk-editor-entry", [255, 230, 60, 255]);
/// The flat grey of the clay view (`clay`), opaque.
pub(super) const CLAY: (&str, [u8; 4]) = ("kjk-editor-clay", [150, 150, 150, 255]);

/// The clay view (`clay on`): every creature's body and head, and the
/// models hung on them, drawn with one flat grey texture and no env map.
/// A body or head is a model the scene gives an env map choice
/// (`Placed::envmap`). A texture's companion maps go with its name, so the
/// meshes are lit by their own normals only. Lightmaps are left as they
/// are, since a creature has none.
pub(super) fn clay(scene: &mut LoadedScene) {
    let creatures: std::collections::HashSet<usize> = (scene.models.iter().enumerate())
        .filter(|(_, placed)| placed.envmap.is_some())
        .map(|(at, _)| at)
        .collect();
    for (at, placed) in scene.models.iter_mut().enumerate() {
        let hung = placed
            .hook
            .is_some_and(|(body, _)| creatures.contains(&body));
        if !creatures.contains(&at) && !hung {
            continue;
        }
        if placed.envmap.is_some() {
            placed.envmap = Some(kjk_game::viewer::WornEnvMap(None));
        }
        for mesh in &mut placed.ir.meshes {
            if mesh.texture.is_some() {
                mesh.texture = Some(CLAY.0.to_string());
            }
        }
    }
}

/// Every creature's body loops clip `name` (`pose <clip>`), found in its
/// supermodel chain, and every head hung on it loops the clip of that name
/// that its own chain gives (`kjk_game::viewer::placed_clip`). A head's own
/// clips come first, as Bastila's own `talk` and `tlknorm` do. A model
/// whose chain has no such clip keeps its own, and each such model is
/// named in the answer.
pub(super) fn pose(
    scene: &mut LoadedScene,
    resolver: &vfs::resolver::Resolver,
    name: &str,
) -> Vec<String> {
    let creatures: Vec<usize> = (scene.models.iter().enumerate())
        .filter(|(_, placed)| placed.envmap.is_some())
        .map(|(at, _)| at)
        .collect();
    let mut cache = std::collections::BTreeMap::new();
    let mut notes = Vec::new();
    for at in creatures {
        match kjk_game::viewer::placed_clip(&mut cache, resolver, (&scene.models, at), name) {
            Ok(Some(clip)) => scene.models[at].clip = Some(clip),
            Ok(None) => notes.push(format!(
                "{} has no clip {name}, so it keeps its own",
                scene.models[at].ir.name
            )),
            Err(why) => notes.push(format!("{}: {why}", scene.models[at].ir.name)),
        }
    }
    notes
}

/// Hands the animation time the agent link asked for (`anim`) to the
/// game's clock of clips (`console::AnimationTime`).
pub(crate) fn forward_anim(
    mut state: ResMut<EditorState>,
    time: Option<ResMut<console::AnimationTime>>,
) {
    let Some(asked) = state.anim_asked.take() else {
        return;
    };
    match time {
        Some(mut time) => time.0 = asked,
        None => state.say("This Studio has no animation clock, so anim does nothing."),
    }
}

pub(super) const BOX_FILL: (&str, [u8; 4]) = ("kjk-editor-box", [60, 230, 255, 110]);
pub(super) const TRIGGER_FILL: (&str, [u8; 4]) = ("kjk-editor-trigger-fill", [80, 220, 255, 70]);
pub(super) const ENCOUNTER_FILL: (&str, [u8; 4]) =
    ("kjk-editor-encounter-fill", [255, 255, 255, 60]);
pub(super) const WALK_FILL: (&str, [u8; 4]) = ("kjk-editor-walkable", [60, 255, 90, 90]);
pub(super) const WALKABLE_BOX: (&str, [u8; 4]) = ("kjk-editor-walkable-box", [80, 255, 170, 110]);
pub(super) const NAV_BLOCK_BOX: (&str, [u8; 4]) = ("kjk-editor-nav-block", [255, 60, 60, 90]);
pub(super) const NAV_FLOOR_BOX: (&str, [u8; 4]) = ("kjk-editor-nav-floor", [120, 255, 60, 90]);
/// The navigation mesh's islands, each its own colour in turn.
pub(super) const NAV_ISLANDS: [(&str, [u8; 4]); 6] = [
    ("kjk-editor-nav-0", [70, 200, 255, 120]),
    ("kjk-editor-nav-1", [255, 210, 60, 120]),
    ("kjk-editor-nav-2", [190, 110, 255, 120]),
    ("kjk-editor-nav-3", [60, 255, 160, 120]),
    ("kjk-editor-nav-4", [255, 140, 200, 120]),
    ("kjk-editor-nav-5", [255, 255, 255, 120]),
];
/// A face under furniture, and one under a door or a placeable.
pub(super) const NAV_COVERED: (&str, [u8; 4]) = ("kjk-editor-nav-covered", [200, 30, 30, 150]);
pub(super) const NAV_HELD: (&str, [u8; 4]) = ("kjk-editor-nav-held", [130, 40, 160, 150]);
/// A room's floor in the colour of the kind of room it is
/// (`kjk_game::sound::room::KINDS`): browns and yellows for rooms, blues and
/// purples for halls, greens for open country.
pub(crate) const ECHO_FILLS: [(&str, [u8; 4]); 24] = [
    ("kjk-editor-echo-00", [190, 190, 190, 140]),
    ("kjk-editor-echo-01", [110, 70, 60, 140]),
    ("kjk-editor-echo-02", [235, 185, 125, 140]),
    ("kjk-editor-echo-03", [120, 240, 230, 140]),
    ("kjk-editor-echo-04", [205, 115, 85, 140]),
    ("kjk-editor-echo-05", [165, 155, 95, 140]),
    ("kjk-editor-echo-06", [215, 100, 215, 140]),
    ("kjk-editor-echo-07", [150, 60, 230, 140]),
    ("kjk-editor-echo-08", [140, 85, 20, 140]),
    ("kjk-editor-echo-09", [255, 50, 120, 140]),
    ("kjk-editor-echo-10", [50, 100, 255, 140]),
    ("kjk-editor-echo-11", [255, 155, 180, 140]),
    ("kjk-editor-echo-12", [255, 220, 60, 140]),
    ("kjk-editor-echo-13", [215, 145, 15, 140]),
    ("kjk-editor-echo-14", [100, 120, 145, 140]),
    ("kjk-editor-echo-15", [25, 140, 50, 140]),
    ("kjk-editor-echo-16", [150, 200, 255, 140]),
    ("kjk-editor-echo-17", [245, 245, 255, 140]),
    ("kjk-editor-echo-18", [255, 115, 35, 140]),
    ("kjk-editor-echo-19", [150, 235, 70, 140]),
    ("kjk-editor-echo-20", [75, 70, 100, 140]),
    ("kjk-editor-echo-21", [95, 130, 0, 140]),
    ("kjk-editor-echo-22", [0, 165, 185, 140]),
    ("kjk-editor-echo-23", [25, 25, 25, 140]),
];
/// How loud a sound is on the floor, from the loudest
/// (`crate::hearing::CARRY_STEPS`).
pub(crate) const CARRY_COLOURS: [[u8; 3]; 5] = [
    [255, 235, 90],
    [255, 160, 40],
    [230, 70, 80],
    [150, 50, 160],
    [50, 60, 170],
];
const CARRY_ALPHA: f32 = 160.0;
/// The texture that has these colours side by side.
const CARRY_STRIP: &str = "kjk-editor-carry";
/// How wide it is, and how many of its texels each colour has. After the last
/// colour there is as much of nothing.
const CARRY_WIDE: u32 = CARRY_EACH * (CARRY_COLOURS.len() as u32 + 1);
const CARRY_EACH: u32 = 64;
/// How far on either side of its edge a colour goes over into the next, as a
/// share of its width.
const CARRY_SOFT: f32 = 0.15;

/// The sound map's colours from left to right, each going over into the next.
fn carry_strip() -> TextureIr {
    let last = CARRY_COLOURS.len() - 1;
    let colour = |step: usize| {
        let [r, g, b] = CARRY_COLOURS[step.min(last)].map(f32::from);
        [r, g, b, if step > last { 0.0 } else { CARRY_ALPHA }]
    };
    let texel = |at: u32| {
        let place = (at as f32 + 0.5) / CARRY_EACH as f32;
        // The edge nearest to it, and how far past that edge it is.
        let edge = place.round();
        let past = (((place - edge) / CARRY_SOFT + 1.0) * 0.5).clamp(0.0, 1.0);
        let (from, to) = (
            colour((edge as usize).saturating_sub(1)),
            colour(edge as usize),
        );
        std::array::from_fn::<u8, 4, _>(|part| {
            (from[part] + (to[part] - from[part]) * past).round() as u8
        })
    };
    let mut strip = colour_texture([0; 4]);
    strip.width = CARRY_WIDE;
    strip.height = 1;
    strip.mips = vec![(0..CARRY_WIDE).flat_map(texel).collect()];
    strip.facts.clamp = true;
    strip
}
pub(super) const SOLID_FILL: (&str, [u8; 4]) = ("kjk-editor-solid", [255, 130, 60, 60]);
pub(super) const WALL_FILL: (&str, [u8; 4]) = ("kjk-editor-wall", [90, 120, 255, 80]);

/// The scene of the project as it is now.
pub(super) fn draw(state: &mut EditorState) -> Result<LoadedScene, String> {
    let started = std::time::Instant::now();
    let module = state.editor.project.module.clone();
    let (live_data, lower_lamp_count) = live_level_data(state);
    let bake_override = (state.light_view == kjk_game::light_mode::Mode::Baked)
        .then(|| state.bake.clone())
        .flatten();
    let entries = state.editor.entries();
    let (mut scene, models_of) = if state.setup.proving_ground {
        let scene = proving_ground_scene(
            &module,
            state.setup.game,
            std::sync::Arc::clone(&live_data),
            state.light_view,
        );
        (scene, vec![Vec::new(); entries.len()])
    } else {
        let resolver = state.resolver();
        let ir = ModuleIr::build(&module, &ResolverSource(&resolver))
            .map_err(|refusal| format!("{module}: {refusal:?}"))?;
        let area = EditorState::area_index(&ir, &state.editor.project.area).ok_or(format!(
            "{module} has no area {}",
            state.editor.project.area
        ))?;
        let mut scene = kjk_game::viewer::module_scene_with(
            &resolver,
            state.setup.game,
            &ir,
            area,
            std::sync::Arc::clone(&live_data),
            bake_override.as_deref(),
        )?;
        scene.lighting_mode = state.light_view;
        scene.baked = state.light_view == kjk_game::light_mode::Mode::Baked
            && (bake_override.is_some() || live_data.bake(&module).is_some());
        kjk_game::light_mode::note_scene_mode(state.light_view);
        if kjk_game::light_mode::wanted_in_rt_mode(scene.lighting_mode, scene.baked) {
            if scene
                .builds
                .get::<game_render::fitted_lights::Prebuilt>()
                .is_none()
            {
                let prebuilt =
                    game_render::fitted_lights::build_for_scene(&scene, state.setup.game.key());
                scene.builds.insert(std::sync::Arc::new(prebuilt));
            }
        } else {
            scene
                .builds
                .remove::<game_render::fitted_lights::Prebuilt>();
        }
        let instances = &ir.areas[area].instances;
        let mut models_of: Vec<Vec<usize>> = vec![Vec::new(); entries.len()];
        let mut next = 0usize;
        for (object, instance) in instances.iter().enumerate() {
            let found = (next..entries.len()).find(|&at| {
                entries[at].kind == instance.kind
                    && entries[at]
                        .template
                        .eq_ignore_ascii_case(&instance.template)
            });
            let Some(at) = found else { continue };
            next = at + 1;
            if let Some(model) = scene.instance_models.get(&(object as u32)) {
                models_of[at].push(*model);
            }
            for view in scene
                .creature_views
                .iter()
                .filter(|view| view.object == object as u32)
            {
                models_of[at].push(view.body);
            }
        }
        (scene, models_of)
    };
    // The game's sun (`kjk_game::sun::found`) and the middle of the level's
    // floors, which the sun is turned round (`Target::Sun`).
    state.editor.game_sun = kjk_game::sun::found(&scene.models);
    let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for corner in scene
        .rooms
        .iter()
        .flat_map(|room| room.floor.iter().flatten())
    {
        for axis in 0..3 {
            low[axis] = low[axis].min(corner[axis]);
            high[axis] = high[axis].max(corner[axis]);
        }
    }
    if low.iter().chain(&high).all(|value| value.is_finite()) {
        state.editor.level_middle = std::array::from_fn(|axis| (low[axis] + high[axis]) * 0.5);
    }
    let mut drawn = Drawn::default();

    // Props and panels: Jedi Academy props from its archives, and KOTOR props
    // and panels from the level's own game.
    let files = state
        .setup
        .ja
        .as_ref()
        .map(kjk_game::viewer_ja::Files::base);
    let props = state.editor.project.area_file.props.clone();
    let panels = state.editor.project.area_file.panels.clone();
    let scene_props: Vec<project_props::SceneProp<'_>> = props
        .iter()
        .map(project_props::SceneProp::Prop)
        .chain(panels.iter().map(project_props::SceneProp::Panel))
        .collect();
    let sources = project_props::Sources {
        ja: files.as_ref(),
        game: (!state.setup.proving_ground).then_some(&state.setup.resolver),
    };
    let mut bake_sources = Vec::new();
    if let Some(dir) = &bake_override {
        bake_sources.push(kjk_game::level_data::BakeSource::Dir(dir.clone()));
    } else if let Some(src) = live_data.bake(&module) {
        bake_sources.push(src.clone());
    }
    let grid_light = live_data
        .map_provider()
        .map(|provider| (provider.as_ref(), module.as_str()));
    let (prop_models, mut notes) = project_props::add(
        &mut scene,
        sources,
        &bake_sources,
        grid_light,
        &mut state.prop_models,
        &scene_props,
    );
    // Jedi Academy's ambient effects, played round a loop (`ambient_fx`).
    if let Some(files) = files.as_ref() {
        let effects = state.editor.project.area_file.effects.clone();
        kjk_game::ambient_fx::preview(files, &effects, &mut scene, &mut notes);
    }
    drop(files);
    for note in notes {
        state.say(note);
    }
    // Whether the rock walls are drawn from their bake (`wall_bake`), and
    // why not: a stale or missing bake draws them unshaped.
    if let Some(shapes) = scene.walls.as_ref().and_then(|walls| walls.shapes.as_ref()) {
        state.say(shapes.note.clone());
    }

    // Boxes and outlines. The markers are icons over the view (`markers`).
    if let Some(name) = state.pose.clone()
        && !state.setup.proving_ground
    {
        let resolver = state.resolver();
        for note in pose(&mut scene, &resolver, &name) {
            state.say(note);
        }
    }
    if state.clay {
        clay(&mut scene);
    }
    let mut textures: Vec<(&str, [u8; 4])> = vec![
        CLAY,
        BOX_FILL,
        WALKABLE_BOX,
        NAV_BLOCK_BOX,
        NAV_FLOOR_BOX,
        TRIGGER_FILL,
        ENCOUNTER_FILL,
    ];
    for (entry, models) in entries.iter().zip(models_of) {
        drawn
            .things
            .push((Target::Object(entry.kind, entry.index), models));
    }
    // A trigger's and an encounter's outline: a see-through floor of its
    // shape, a few centimetres up, moved with the object.
    for (entry_at, entry) in entries.iter().enumerate() {
        if state.viewer || !matches!(entry.kind, Kind::Trigger | Kind::Encounter) {
            continue;
        }
        let outline = studio_core::git::outline(&state.editor.project.git, entry.kind, entry.index);
        if outline.len() < 3 {
            continue;
        }
        let lift = |p: [f32; 3]| [p[0], p[1], p[2] + 0.05];
        let fan: Vec<[[f32; 3]; 3]> = (1..outline.len() - 1)
            .map(|at| [lift(outline[0]), lift(outline[at]), lift(outline[at + 1])])
            .collect();
        let texture = if entry.kind == Kind::Trigger {
            TRIGGER_FILL.0
        } else {
            ENCOUNTER_FILL.0
        };
        let model = scene.models.len();
        scene.models.push(Placed::at(
            flat_model("outline", &fan, texture, true),
            entry.position,
        ));
        if let Some((_, models)) = drawn.things.get_mut(entry_at) {
            models.push(model);
        }
    }
    let prop_count = props.len();
    for (at, model) in prop_models.into_iter().enumerate() {
        let target = if at < prop_count {
            Target::Prop(at)
        } else {
            Target::Panel(at - prop_count)
        };
        drawn.things.push((target, model.into_iter().collect()));
    }
    // The lamps placed by hand: the scene drew their models
    // (`kjk_game::lamps`), after any lower-mod lamps.
    let lamps = state.editor.project.area_file.lamps.clone();
    for (at, lamp) in lamps.iter().enumerate() {
        let models = scene
            .lamps
            .get(lower_lamp_count + at)
            .and_then(|(model, _)| *model);
        if models.is_none() {
            state.say(format!(
                "Lamp {at} ({}) hidden: failed to load model.",
                lamp.name
            ));
        }
        drawn
            .things
            .push((Target::Lamp(at), models.into_iter().collect()));
    }
    for (at, shape) in state.editor.project.area_file.boxes.iter().enumerate() {
        if state.viewer {
            drawn.things.push((Target::Box(at), Vec::new()));
            continue;
        }
        let local = CollisionBox {
            centre: [0.0; 3],
            yaw: 0.0,
            ..shape.clone()
        };
        let fill = match shape.role {
            BoxRole::Solid => BOX_FILL.0,
            BoxRole::Walkable => WALKABLE_BOX.0,
            BoxRole::Block => NAV_BLOCK_BOX.0,
            BoxRole::Floor => NAV_FLOOR_BOX.0,
        };
        let model = scene.models.len();
        scene.models.push(Placed {
            facing: shape.yaw.to_radians(),
            ..Placed::at(
                flat_model("box", &box_triangles(&local), fill, true),
                shape.centre,
            )
        });
        drawn.things.push((Target::Box(at), vec![model]));
    }

    // A new map's rooms, in the layout's order, and its entry.
    if let Some(map) = &state.editor.project.map {
        for at in 0..map.rooms.len() {
            let models = scene
                .rooms
                .get(at)
                .and_then(|room| room.model)
                .into_iter()
                .collect();
            drawn.things.push((Target::Room(at), models));
            drawn.room_yaws.push(map.rooms[at].yaw);
        }
    }

    // The collision overlay.
    if state.show_collision && !state.viewer {
        textures.extend([WALK_FILL, SOLID_FILL, WALL_FILL]);
        if let Some(built) = state.collision() {
            let mut walk = Vec::new();
            let mut solid = Vec::new();
            let mut walls = Vec::new();
            let lift = |t: &[[f32; 3]; 3]| t.map(|[x, y, z]| [x, y, z + 0.02]);
            for triangle in &built.collision.triangles {
                match triangle.origin {
                    collision_odyssey::Origin::Walkmesh
                        if built.surfaces.walkable(triangle.material) =>
                    {
                        walk.push(lift(&triangle.corners));
                    }
                    collision_odyssey::Origin::EdgeWall => walls.push(triangle.corners),
                    _ => solid.push(triangle.corners),
                }
            }
            let mut overlay = flat_model("collision", &walk, WALK_FILL.0, true);
            for (triangles, texture) in [(solid, SOLID_FILL.0), (walls, WALL_FILL.0)] {
                let mut part = flat_model("collision", &triangles, texture, true);
                overlay.meshes.append(&mut part.meshes);
            }
            drawn.overlay = Some(scene.models.len());
            scene.models.push(Placed::at(overlay, [0.0; 3]));
        }
    }
    // How the rooms echo: each room's floor in the colour of its kind.
    state.room_echoes = (scene.rooms.iter().zip(&scene.acoustics))
        .map(|(room, kind)| (room.name.clone(), *kind))
        .collect();
    if state.show_echo && !state.viewer {
        for (name, rgba) in ECHO_FILLS {
            (scene.textures).insert(name.to_string(), on_the_floor(colour_texture(rgba)));
        }
        let mut floors: BTreeMap<u8, Vec<[[f32; 3]; 3]>> = BTreeMap::new();
        for (room, kind) in scene.rooms.iter().zip(&scene.acoustics) {
            let lifted = |t: &[[f32; 3]; 3]| t.map(|[x, y, z]| [x, y, z + 0.03]);
            (floors.entry(*kind).or_default()).extend(room.floor.iter().map(lifted));
        }
        let mut overlay = flat_model("echo", &[], ECHO_FILLS[0].0, true);
        overlay.meshes.clear();
        for (kind, triangles) in floors {
            let Some((texture, _)) = ECHO_FILLS.get(usize::from(kind)) else {
                continue;
            };
            let mut part = flat_model("echo", &triangles, texture, true);
            overlay.meshes.append(&mut part.meshes);
        }
        scene.models.push(Placed::at(overlay, [0.0; 3]));
    }
    // How far the selected sound carries.
    state.shown_carry = crate::hearing::carry_wanted(state);
    if state.shown_carry.is_some() && !state.viewer {
        let pieces = crate::hearing::carries(state);
        let lifted = |(corner, _): &(Vec3, f32)| (*corner + Vec3::Z * 0.03).to_array();
        let triangles: Vec<_> = (pieces.iter())
            .map(|piece| std::array::from_fn(|n| lifted(&piece[n])))
            .collect();
        let mut overlay = flat_model("carry", &triangles, CARRY_STRIP, true);
        let whole = CARRY_COLOURS.len() as f32 + 1.0;
        overlay.meshes[0].uv1 = (pieces.iter().flatten())
            .map(|(_, place)| [place / whole, 0.5])
            .collect();
        (scene.textures).insert(CARRY_STRIP.to_string(), on_the_floor(carry_strip()));
        scene.models.push(Placed::at(overlay, [0.0; 3]));
    }
    // A bake asked for starts from the scene's lights, before the editor's
    // markers join the scene.
    if let Some(label) = state.bake_request.take() {
        begin_bake(state, &scene, label);
    }

    // Each room's level, measured once, from the stored lightmaps.
    if state.show_levels
        && state.room_measures.is_none()
        && state.light_view != kjk_game::light_mode::Mode::Baked
    {
        state.room_measures = Some(measure_rooms(&scene));
    }

    // The lights the game places itself, read from the scene as play
    // places them (`fitted_lights::explained`). Each light's marker is an
    // icon over the view (`markers`), and the selected one's reach is drawn
    // there too (`ui::reach_in_view`).
    state.editor.seen_lights.clear();
    state.editor.seen_on_placeable.clear();
    if state.show_lights {
        let found = game_render::fitted_lights::explained(&scene);
        let fitted: Vec<_> = found
            .iter()
            .filter(|(_, source, _)| source != "placed")
            .collect();
        state.editor.seen_lights = fitted
            .iter()
            .map(|(light, source, _)| (from_game_light(light), source.clone()))
            .collect();
        state.editor.seen_on_placeable = fitted.iter().map(|(_, _, on)| *on).collect();
    }
    // A fitted light is selected by its place in the list. Once the list
    // no longer has that place (the lights are no longer shown), nothing
    // is selected.
    if let Some(Target::Fitted(at)) = state.editor.selected
        && at >= state.editor.seen_lights.len()
    {
        state.editor.select(None, false);
    }
    state.shown_lights = (state.light_view, state.bake.clone(), state.show_lights);
    state.creature_talks = crate::markers::creature_talks(state);
    state.talks_stale = false;

    // The navigation mesh, as play bakes it with the project's changes
    // (`studio_core::nav`).
    state.nav_facts = None;
    if state.show_nav && !state.viewer {
        textures.extend(NAV_ISLANDS);
        textures.extend([NAV_COVERED, NAV_HELD]);
        let links = state.editor.project.area_file.links.clone();
        let entry = state.editor.project.map.as_ref().map(|map| map.entry);
        let nav = state.floor_mesh();
        if let (Some(nav), Some(built)) = (nav, state.collision()) {
            let mut checks: Vec<Result<studio_core::nav::LinkCheck, String>> =
                Vec::with_capacity(links.len());
            let mut valid_edges: Vec<(u32, u32, bool)> = Vec::new();
            for link in &links {
                match studio_core::nav::check_link(&nav, &built.collision.level, link) {
                    Ok(info) => {
                        let from_island = nav
                            .locate_profile(
                                link.from,
                                0.5,
                                0.5,
                                collision::nav::NavProfile::Walkmesh,
                            )
                            .map(|face| nav.faces[face as usize].island);
                        let to_island = nav
                            .locate_profile(link.to, 0.5, 0.5, collision::nav::NavProfile::Walkmesh)
                            .map(|face| nav.faces[face as usize].island);
                        if let (Some(a), Some(b)) = (from_island, to_island) {
                            valid_edges.push((a, b, info.reverse_min_speed_mps.is_some()));
                        }
                        checks.push(Ok(info));
                    }
                    Err(why) => checks.push(Err(why)),
                }
            }
            let mut sizes = vec![0usize; nav.islands];
            for face in &nav.faces {
                sizes[face.island as usize] += 1;
            }
            let largest = (0..sizes.len()).max_by_key(|&island| sizes[island]);
            let at_entry = entry
                .and_then(|entry| nav.locate(entry, 1.0, 1.0))
                .map(|face| nav.faces[face as usize].island);
            let entry_off = entry.is_some() && at_entry.is_none();
            let (main, from) = match at_entry {
                Some(island) => (Some(island), "the entry"),
                None => (largest.map(|island| island as u32), "the largest island"),
            };
            let mut groups: BTreeMap<&str, Vec<[[f32; 3]; 3]>> = BTreeMap::new();
            for face in &nav.faces {
                let texture = if face.covered {
                    NAV_COVERED.0
                } else if face.entity.is_some() {
                    NAV_HELD.0
                } else {
                    NAV_ISLANDS[face.island as usize % NAV_ISLANDS.len()].0
                };
                groups.entry(texture).or_default().push(
                    face.corners
                        .map(|corner| [corner[0], corner[1], corner[2] + 0.04]),
                );
            }
            let mut overlay = flat_model("nav", &[], NAV_ISLANDS[0].0, true);
            overlay.meshes.clear();
            for (texture, triangles) in groups {
                let mut part = flat_model("nav", &triangles, texture, true);
                overlay.meshes.append(&mut part.meshes);
            }
            scene.models.push(Placed::at(overlay, [0.0; 3]));
            // The islands the links lead to from the main one.
            let mut reached: std::collections::BTreeSet<u32> = main.into_iter().collect();
            loop {
                let mut added = false;
                for &(a, b, two_way) in &valid_edges {
                    if reached.contains(&a) && reached.insert(b) {
                        added = true;
                    }
                    if two_way && reached.contains(&b) && reached.insert(a) {
                        added = true;
                    }
                }
                if !added {
                    break;
                }
            }
            let apart_of = |counted: &dyn Fn(u32) -> bool| {
                nav.faces
                    .iter()
                    .filter(|face| !counted(face.island))
                    .count()
            };
            let apart = apart_of(&|island| Some(island) == main);
            state.nav_facts = Some(NavFacts {
                faces: nav.faces.len(),
                islands: nav.islands,
                portals: nav.portals(),
                from,
                apart,
                entry_off,
                links: checks,
                by_links: apart - apart_of(&|island| reached.contains(&island)),
            });
        }
    }
    for (name, rgba) in textures {
        scene
            .textures
            .insert(name.to_string(), colour_texture(rgba));
    }
    // Finding 53: evict cached prop models no longer referenced by the area so
    // editing/browsing never grows RAM unboundedly.
    let active_keys: std::collections::HashSet<String> =
        scene_props.iter().map(|p| p.key()).collect();
    state.prop_models.retain(|key, _| active_keys.contains(key));
    state.drawn = drawn;
    state.built = state.editor.changes();
    state.followed = u64::MAX;
    state.drawn_exact = true;
    state.shown_collision = state.show_collision;
    state.shown_viewer = state.viewer;
    state.shown_nav = state.show_nav;
    state.shown_echo = state.show_echo;
    state.redraws += 1;
    state.timings.redraw_ms = started.elapsed().as_secs_f32() * 1000.0;
    info!(
        target: "editor",
        "drew {module} in {:.0} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(scene)
}

/// The scene drawn again once the edits have stopped for a moment.
/// How many frames a drawing waits after letting go of the drawn scene, so
/// that the graphics card's copy of it is freed before the new one is
/// handed over (`redraw`).
pub(crate) const RELEASE_FRAMES: u8 = 6;

pub(crate) fn redraw(
    mut commands: Commands,
    mut state: ResMut<EditorState>,
    time: Option<Res<Time>>,
    primary: PrimaryScene,
) {
    let shown = primary.get();
    if let Some(time) = time {
        state.timings.frame(time.delta_secs() * 1000.0);
    }
    state.quiet = state.quiet.saturating_add(1);
    crate::recover::tick(&mut state);
    // A bake that ended is shown.
    let ended = state.bake_job.as_mut().and_then(crate::bake::BakeJob::poll);
    if let Some(ended) = ended {
        let job = state.bake_job.take().expect("polled above");
        let seconds = job.started.elapsed().as_secs();
        match ended {
            Ok(bake) => {
                // What the bake was made from, for telling a stale one.
                if let Some(from) = state.bake_from.take() {
                    note_made_from(&state, &from);
                }
                forget_bake(&state);
                state.setup.bakes.retain(|had| *had != bake);
                state.setup.bakes.insert(0, bake.clone());
                state.bake = Some(bake);
                state.light_view = kjk_game::light_mode::Mode::Baked;
                state.end(
                    Job::Bake,
                    Ok(format!(
                        "Bake \"{}\" finished in {seconds} s ({}).",
                        job.label, job.status
                    )),
                );
                if std::mem::take(&mut state.bake_renew)
                    && let Err(why) = keep_shown_bake(&mut state)
                {
                    let why = format!("Failed to save bake to project: {why}");
                    state.end(Job::Bake, Err(why));
                }
            }
            Err(why) => {
                state.bake_renew = false;
                let why = format!("Bake \"{}\" failed after {seconds} s: {why}", job.label);
                state.end(Job::Bake, Err(why));
            }
        }
    }
    // An audit that ended is shown. Its thread writes the result and then
    // lets go of its hold on the place for it. When only the editor's hold
    // is left and the place is empty, the thread is gone without a
    // result, and the audit is over. It was waited for without end, and
    // every later audit was refused as "an audit is running".
    let audited = (state.audit_job.as_ref()).and_then(|(_, result)| {
        let gone = std::sync::Arc::strong_count(result) == 1;
        let ended = (result.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        ended.or_else(|| gone.then(|| Err("Audit exited unexpectedly.".into())))
    });
    if let Some(audited) = audited {
        let seconds =
            (state.audit_job.take()).map_or(0, |(started, _)| started.elapsed().as_secs());
        match audited {
            Ok(output) => finish_audit(&mut state, &output, seconds),
            Err(why) => state.end(Job::Audit, Err(why)),
        }
    }
    crate::distance::poll(&mut state);
    // A try that ended is shown.
    let tried = state
        .script_try
        .as_ref()
        .and_then(crate::script_edit::Try::poll);
    if let Some(tried) = tried {
        state.script_try = None;
        match tried {
            Ok(outcome) => {
                let how = if outcome.ok {
                    "ran"
                } else {
                    "finished with errors"
                };
                let says = format!("{} {how}", outcome.script);
                state.tried = Some(outcome);
                state.end(Job::Script, Ok(says));
            }
            Err(why) => state.end(Job::Script, Err(why)),
        }
    }
    if state.character_mode {
        // Character Preview Mode manages its own ultra-fast incremental reload
        // in `character::tick_hot_reload` and never runs level-editor `redraw`.
        return;
    }
    crate::problems::follow(&mut state);
    // A bake asked for while the shown scene is drawn from the project as it
    // is starts from that scene's lights. Drawing the area again first would
    // give the same lights, and took 0.8 seconds on tat_m18aa.
    if state.bake_request.is_some()
        && !state.force_redraw
        && !state.reload_asked
        && state.released.is_none()
        && state.quiet >= SETTLE_FRAMES
        && !state.dragging
        && let Some(shown) = shown
        && shown.name == state.editor.project.module
        && !shown.models.is_empty()
        && state.draw_failed.is_none()
        && state.built == state.editor.changes()
        && state.drawn_exact
        && state.shown_collision == state.show_collision
        && state.shown_viewer == state.viewer
        && state.shown_nav == state.show_nav
        && state.shown_echo == state.show_echo
        && state.shown_carry == crate::hearing::carry_wanted(&state)
        && state.shown_lights == (state.light_view, state.bake.clone(), state.show_lights)
    {
        let label = state.bake_request.take().expect("checked above");
        begin_bake(&mut state, shown, label);
    }
    let asked = state.bake_request.is_some();
    // The Room levels window measures the rooms when a scene is drawn.
    let measure = state.show_levels
        && state.room_measures.is_none()
        && state.light_view != kjk_game::light_mode::Mode::Baked;
    let forced = state.force_redraw;
    let stale = forced
        || measure
        || asked
        || state.reload_asked
        || state.built != state.editor.changes()
        || state.shown_collision != state.show_collision
        || state.shown_viewer != state.viewer
        || state.shown_nav != state.show_nav
        || state.shown_echo != state.show_echo
        || state.shown_carry != crate::hearing::carry_wanted(&state)
        || state.shown_lights != (state.light_view, state.bake.clone(), state.show_lights);
    if !stale || (!forced && (state.quiet < SETTLE_FRAMES || state.dragging)) {
        return;
    }
    state.force_redraw = false;
    // Only moved or turned things since the drawing, which `follow` has put
    // where they are: the scene stays, and letting go of a drag does not
    // stop the editor while the whole area is drawn again.
    let others_stale = forced
        || measure
        || asked
        || state.reload_asked
        || state.shown_collision != state.show_collision
        || state.shown_viewer != state.viewer
        || state.shown_nav != state.show_nav
        || state.shown_echo != state.show_echo
        || state.shown_carry != crate::hearing::carry_wanted(&state)
        || state.shown_lights != (state.light_view, state.bake.clone(), state.show_lights);
    if !others_stale && state.followed == state.editor.changes() {
        state.drawn_exact = false;
        state.built = state.editor.changes();
        state.followed = u64::MAX;
        // A conversation's lines changed: a creature's marker may now say
        // that its conversation updates the journal.
        if std::mem::take(&mut state.talks_stale) {
            state.creature_talks = crate::markers::creature_talks(&state);
        }
        return;
    }
    // A drawing that failed is tried again once what it shows changes, or
    // a bake is asked for.
    //
    // Only the edits counted as drawn after a failure. A bake asked for
    // stayed asked for, so every later bake was refused. A view choice
    // changed (the collision, the navigation mesh, the lighting, the Room
    // levels window opened) stayed not drawn, so the drawing was tried,
    // and its failure said, in every frame.
    let wanted: DrawWanted = (
        state.editor.changes(),
        state.show_collision,
        (
            state.show_nav,
            state.show_echo,
            crate::hearing::carry_wanted(&state),
        ),
        (state.light_view, state.bake.clone(), state.show_lights),
        measure,
        state.viewer,
    );
    if !asked && state.draw_failed.as_ref() == Some(&wanted) {
        return;
    }
    // A new bake of the shown scene, and nothing else changed: the scene is
    // drawn, and its light put in place of the shown light without spawning
    // the scene again (`game_render::bake_swap`). When that cannot be, it is
    // spawned as a new scene.
    let baked = kjk_game::light_mode::Mode::Baked;
    let bake_only = shown.is_some()
        && state.released.is_none()
        && !others_stale_but_lights(&state, forced, measure, asked)
        && state.built == state.editor.changes()
        && state.shown_lights.0 == baked
        && state.light_view == baked
        && state.shown_lights.2 == state.show_lights
        && state.shown_lights.1.is_some()
        && state.shown_lights.1 != state.bake;
    if bake_only {
        match draw(&mut state) {
            Ok(scene) => {
                state.draw_failed = None;
                state.area_data = Some(std::sync::Arc::clone(&scene.area_data));
                commands.queue(move |world: &mut bevy::prelude::World| {
                    if let Err((why, scene)) =
                        game_render::bake_swap::swap_baked_light(world, scene)
                    {
                        bevy::log::info!(
                            "the new bake is shown by spawning the scene again: {why}"
                        );
                        set_primary_scene_world(world, scene);
                    }
                });
            }
            Err(why) => {
                state.say(format!("Failed to render area: {why}"));
                state.built = state.editor.changes();
                state.draw_failed = Some(wanted);
            }
        }
        return;
    }
    // The drawn scene is let go of first, and the drawing waits a few
    // frames for the graphics card's copy of it to be freed. Otherwise the
    // old scene stayed whole, in main memory and on the graphics card,
    // while the new one was made and handed over: in 402dxn on 2026-12-20
    // Studio's footprint reached 28.3 GB in the drawing that the baked
    // light asked for, against 21.9 GB in the first drawing. The view
    // shows nothing for those frames, and the drawing blocks the editor
    // anyway.
    if shown.is_some() {
        match state.released {
            None => {
                let empty = kjk_game::viewer::LoadedScene {
                    name: state.editor.project.module.clone(),
                    game: Some(state.setup.game),
                    ..Default::default()
                };
                set_primary_scene_commands(&mut commands, Box::new(empty));
                state.released = Some(0);
                return;
            }
            Some(frames) if frames < RELEASE_FRAMES => {
                state.released = Some(frames + 1);
                return;
            }
            Some(_) => {}
        }
    }
    state.released = None;
    match draw(&mut state) {
        Ok(scene) => {
            state.draw_failed = None;
            state.reload_asked = false;
            state.flora_asked = false;
            state.area_data = Some(std::sync::Arc::clone(&scene.area_data));
            set_primary_scene_commands(&mut commands, Box::new(scene));
        }
        Err(why) => {
            state.reload_asked = false;
            state.say(format!("Failed to render area: {why}"));
            state.built = state.editor.changes();
            state.draw_failed = Some(wanted);
            // The bake that waited for this drawing goes with it.
            if state.bake_request.take().is_some() {
                state.bake_from = None;
                state.bake_renew = false;
                let why = "Failed to start bake: area failed to render.";
                state.end(Job::Bake, Err(why.into()));
            }
        }
    }
}

/// Whether something other than the light asks for the scene to be drawn
/// again: a forced drawing, a measure of the rooms, a drawing asked for, a
/// reload, or another view of the collision, the navigation mesh or the editor's
/// viewer.
fn others_stale_but_lights(state: &EditorState, forced: bool, measure: bool, asked: bool) -> bool {
    forced
        || measure
        || asked
        || state.reload_asked
        || state.shown_collision != state.show_collision
        || state.shown_viewer != state.viewer
        || state.shown_nav != state.show_nav
        || state.shown_echo != state.show_echo
        || state.shown_carry != crate::hearing::carry_wanted(state)
}

/// Each drawn thing's models and marker moved to where the project has it
/// now: an edit shows before the scene is drawn again. Gated on `(changes,
/// redraws)` so idle frames do zero work (finding 60).
/// The agent link's `reload`: the drawn area's remaster data read again
/// from the project and the profile's mods (`kjk_game::area_data`). A
/// change of the flora alone places its plants again without drawing the
/// area again (`apply_flora`). Any other change draws the area again.
/// Answers which systems changed.
pub(crate) fn reload_area_data(state: &mut EditorState) -> Result<String, String> {
    let Some(held) = state.area_data.as_ref() else {
        return Err("no area is drawn yet".into());
    };
    let mut data = (**held).clone();
    let changed = data.reload();
    Ok(apply_reload(state, data, &changed))
}

/// Puts the area data a reload read (`data`, with what it found changed)
/// in place, and asks for what shows the change. The flora's plants are
/// placed again (`apply_flora`). A change of the look, the light file, the
/// rock or the ground is applied in the drawn scene by the redo paths
/// (`apply_area_change`). A changed replacement of a room or a model, a
/// changed water file, a changed picture of the area's surroundings, or a
/// changed model or texture file in a mod's `override/` folder, draws the
/// area again. A changed wear map of a building
/// (`kjk_game::material_maps::WEAR_SUFFIX`) only asks a redo of the
/// materials. For the other files of `override/`, the resolver first serves the mods' model
/// files as they are now, and the caches forget what was read from the
/// changed files (`kjk_game::viewer::forget`), so a character's
/// model and its textures are read again. Answers what it did, as `reload`
/// answers.
fn apply_reload(
    state: &mut EditorState,
    data: kjk_game::area_data::AreaData,
    changed: &kjk_game::area_data::Changed,
) -> String {
    use kjk_game::area_data::System;
    let surroundings = |data: Option<&kjk_game::area_data::AreaData>| {
        data.and_then(kjk_game::area_data::AreaData::surroundings_file)
            .map(|file| (file.label(), file.revision()))
    };
    let surroundings_moved = surroundings(state.area_data.as_deref()) != surroundings(Some(&data));
    let mut wear_alone = false;
    if changed.has(System::ModelFiles) {
        let paths = data.model_files_changed(state.area_data.as_deref());
        wear_alone = (paths.iter()).all(|path| kjk_game::viewer::wear_light(path).is_some());
        let forgotten: Vec<_> = paths.iter().cloned().collect();
        kjk_game::viewer::forget(&forgotten);
        state.setup.resolver = data.with_model_files(&state.setup.resolver);
    }
    // A sky file changed on disk takes the place of what the Sky window has.
    // `sky::show_draft` hands the new one to the scene.
    if changed.has(System::Sky) {
        state.sky_draft = None;
    }
    // Kept whatever changed, as it holds which broken files were reported.
    state.area_data = Some(std::sync::Arc::new(data));
    let mut answer = if changed.is_empty() {
        "ok: nothing changed".to_string()
    } else if changed.has(System::Replacements)
        || changed.has(System::Water)
        || (changed.has(System::ModelFiles) && !wear_alone)
        || surroundings_moved
    {
        state.reload_asked = true;
        state.quiet = SETTLE_FRAMES;
        format!("ok: changed {}; the area is drawn again", changed.names())
    } else {
        let mut how = Vec::new();
        if changed.has(System::Flora) {
            state.flora_asked = true;
            how.push("the plants are placed again");
        }
        if changed.has(System::Look) || changed.has(System::Lights) {
            how.push("the area is spawned again (redo scene)");
        }
        if changed.has(System::Sky) {
            how.push("the sky is taken up at once");
        }
        if changed.has(System::Walls) {
            how.push(
                "the rock is made again (redo materials, and redo walls when its shape changed)",
            );
        }
        if wear_alone {
            how.push("the buildings' wear maps are read again (redo materials)");
        }
        if changed.has(System::Ground) {
            how.push("the ground is made again (redo ground)");
        }
        if changed
            .systems()
            .iter()
            .any(|system| *system != System::Flora)
        {
            state.area_change = Some(changed.clone());
        }
        format!(
            "ok: changed {}; {}, without drawing the area again. live.json's redos say when each is drawn",
            changed.names(),
            how.join("; ")
        )
    };
    let refused = (state.area_data.as_deref()).map(kjk_game::area_data::AreaData::refused);
    for (system, why) in refused.iter().flatten() {
        answer.push_str(&format!(
            "; the {} files do not parse ({why}), so their last good state is kept",
            system.name()
        ));
    }
    if (changed.has(System::Sky) || changed.has(System::Lights))
        && let Some(why) = state
            .area_data
            .as_deref()
            .and_then(|data| data.sky_conflict())
    {
        let why = format!("Error: {why}.");
        answer.push_str(&format!("; {why}"));
        state.say(why);
    }
    for (system, why) in changed.refused() {
        state.say(format!(
            "The {} files do not parse, so their last good state is kept: {why}",
            system.name()
        ));
    }
    answer
}

/// The rock's shape numbers, which its walls' shaping reads.
fn shape_numbers(rock: &kjk_game::surface_walls::Rock) -> [f32; 6] {
    [
        rock.shape_depth_m,
        rock.shape_size_m,
        rock.shape_layer_m,
        rock.shape_step_m,
        rock.bank_width_m,
        rock.bank_height_m,
    ]
}

/// Applies a change of the area's look, light, rock or ground files in the
/// drawn scene (`apply_reload`), through the redo paths
/// (`kjk_game::redo`). The scene takes the new area data. A new look file
/// or light file is put in the scene, whose fitted lights are made again,
/// and the scene is spawned again. A changed rock file asks a redo of the
/// materials, and a redo of the walls when its shape numbers or its
/// textures differ from the drawn rock's. A changed ground file asks a redo
/// of the ground, and a redo of the walls when its textures changed, as the
/// walls' foot blends into them. A rock file new to an area without rock
/// walls draws the area again, as only a draw reads the rock's pictures. A
/// changed wear map asks a redo of the materials.
pub(crate) fn apply_area_change(
    mut state: ResMut<EditorState>,
    scenes: Option<ResMut<ActiveScenes>>,
    mut redos: ResMut<kjk_game::redo::Redos>,
) {
    use kjk_game::area_data::System;
    use kjk_game::redo::RedoKind;
    if state.area_change.is_none() {
        return;
    }
    let changed = state.area_change.take().expect("checked above");
    let (Some(data), Some(mut scenes)) = (state.area_data.clone(), scenes) else {
        return;
    };
    // Not a change of the scene: what spawns it again is a redo.
    let Some(loaded) = scenes.bypass_change_detection().primary_mut() else {
        return;
    };
    if changed.has(System::ModelFiles) {
        // Files named as wear maps (`apply_reload`). When one belongs to no
        // light picture of the area it is another texture, which only a draw
        // reads.
        let paths = data.model_files_changed(Some(&loaded.area_data));
        let wear = loaded.builds.get::<kjk_game::viewer::WearMaps>();
        if wear.is_some_and(|wear| wear.hold(&paths)) {
            redos.ask(RedoKind::Materials);
        } else {
            state.reload_asked = true;
            state.quiet = SETTLE_FRAMES;
        }
    }
    loaded.area_data = std::sync::Arc::clone(&data);
    let mut walls = false;
    if changed.has(System::Look) || changed.has(System::Lights) {
        if changed.has(System::Look) {
            loaded.look =
                kjk_game::look_file::Look::drawn(data.look(), kjk_game::light_mode::classic());
        }
        if changed.has(System::Lights)
            && (loaded.builds)
                .get::<game_render::fitted_lights::Prebuilt>()
                .is_some()
            && let Some(game) = loaded.game
        {
            let lights = game_render::fitted_lights::build_for_scene(loaded, game.key());
            loaded.builds.insert(std::sync::Arc::new(lights));
        }
        redos.ask(RedoKind::Scene);
    }
    if changed.has(System::Walls) {
        let rock = data.rock().ok().flatten();
        match (loaded.walls.as_ref(), rock) {
            (None, Some(_)) => {
                state.reload_asked = true;
                state.quiet = SETTLE_FRAMES;
            }
            (Some(drawn), Some(rock)) => {
                redos.ask(RedoKind::Materials);
                walls |= shape_numbers(&drawn.rock) != shape_numbers(&rock)
                    || drawn.rock.textures != rock.textures
                    || drawn.rock.except != rock.except;
            }
            (_, None) => {
                redos.ask(RedoKind::Materials);
            }
        }
    }
    if changed.has(System::Ground) {
        redos.ask(RedoKind::Ground);
        let drawn = (loaded.ground.as_ref()).map(|ground| ground.ground.textures.clone());
        let fresh = data.ground().map(|ground| ground.textures);
        walls |= loaded.walls.is_some() && drawn != fresh;
    }
    if walls {
        redos.ask(RedoKind::Walls);
    }
}

/// Keeps what of the sky file the shown bake was not made for, for the
/// Problems panel, and says it once when the bake stops fitting.
pub(crate) fn watch_bake_sky(
    mut state: ResMut<EditorState>,
    primary: PrimaryScene,
    sky: Res<kjk_game::sky_now::SkyNow>,
    swapped: Res<kjk_game::light_probes::ProbesSwapped>,
) {
    let Some(scene) = primary.get() else { return };
    if !(primary.is_changed() || sky.is_changed() || swapped.is_changed()) {
        return;
    }
    let misfit = scene.sky.misfit();
    if state.bake_misfit == misfit {
        return;
    }
    if let (Some(why), None) = (&misfit, &state.bake_misfit) {
        state.say(format!(
            "The bake no longer fits the area's sky: {why}. Bake the lighting again."
        ));
    }
    state.bake_misfit = misfit;
}

/// How often the watcher reads the drawn area's remaster files again
/// (`watch_area`).
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// A read of the area's remaster files in the background: the area data it
/// started from, and the task, which gives the data read and what changed.
pub(crate) struct WatchTask {
    from: std::sync::Arc<kjk_game::area_data::AreaData>,
    task: bevy::tasks::Task<(kjk_game::area_data::AreaData, kjk_game::area_data::Changed)>,
}

/// The watcher of the drawn area's remaster files. Every `WATCH_EVERY` of
/// real time, while `watch` is on, a task reads the files again
/// (`AreaData::reload`) on a copy of the area data, off the main thread. A
/// change it finds is applied as the agent link's `reload` applies it
/// (`apply_reload`), unless a reload or a drawing replaced the area data
/// meanwhile. One read runs at a time, and none while a drawing that a
/// change asked for waits.
pub(crate) fn watch_area(
    mut state: ResMut<EditorState>,
    mut running: Local<Option<WatchTask>>,
    mut next: Local<Option<std::time::Instant>>,
) {
    if let Some(watch) = running.as_mut() {
        let Some((data, changed)) = bevy::tasks::block_on(
            bevy::tasks::futures_lite::future::poll_once(&mut watch.task),
        ) else {
            return;
        };
        let from = running.take().expect("polled above").from;
        let current =
            (state.area_data.as_ref()).is_some_and(|held| std::sync::Arc::ptr_eq(held, &from));
        let refusals_moved = data.refused() != from.refused();
        if current && (!changed.is_empty() || !changed.refused().is_empty() || refusals_moved) {
            let answer = apply_reload(&mut state, data, &changed);
            if !changed.is_empty() {
                state.watched += 1;
                let said = answer.strip_prefix("ok: ").unwrap_or(&answer).to_string();
                state.say(format!("The area's files changed: {said}"));
            }
        }
        return;
    }
    if !state.watch {
        return;
    }
    let now = std::time::Instant::now();
    if next.is_some_and(|at| now < at) {
        return;
    }
    *next = Some(now + WATCH_EVERY);
    if state.reload_asked || state.flora_asked {
        return;
    }
    let Some(from) = state.area_data.clone() else {
        return;
    };
    let mut data = (*from).clone();
    let task = bevy::tasks::IoTaskPool::get().spawn(async move {
        let changed = data.reload();
        (data, changed)
    });
    *running = Some(WatchTask { from, task });
}

/// Hands the redos the agent link asked to the game (`kjk_game::redo`),
/// and keeps what `live.json` shows of them.
pub(crate) fn forward_redos(
    mut state: ResMut<EditorState>,
    mut redos: ResMut<kjk_game::redo::Redos>,
) {
    for kind in std::mem::take(&mut state.redos_asked) {
        redos.ask(kind);
    }
    if redos.is_changed() || state.redos.0.is_null() {
        let counts = kjk_game::redo::KINDS
            .into_iter()
            .map(|kind| (kind, redos.asked(kind)))
            .collect();
        state.redos = (redos.report(), counts);
    }
}

/// In a development build (`disk-shaders`), the rock walls of a drawn area
/// whose wall bake is stale or missing are shaped in the running Studio
/// (`kjk_game::redo::RedoKind::Walls`). They draw unshaped until the
/// shaping is done. A player's build never shapes as an area loads. Walls
/// shaped by a redo count as baked, so the redo's own spawn asks nothing.
pub(crate) fn shape_stale_walls(
    mut state: ResMut<EditorState>,
    primary: PrimaryScene,
    mut redos: ResMut<kjk_game::redo::Redos>,
) {
    if !cfg!(feature = "disk-shaders") {
        return;
    }
    let Some(scene) = primary.get().filter(|_| primary.is_changed()) else {
        return;
    };
    let unbaked = (scene.walls.as_ref())
        .and_then(|walls| walls.shapes.as_ref())
        .is_some_and(|shapes| !shapes.baked());
    if unbaked {
        let number = redos.ask(kjk_game::redo::RedoKind::Walls);
        state.say(format!(
            "The wall bake is stale or missing, so Studio shapes the rock walls itself (redo {number} of the walls). They draw unshaped until it is done."
        ));
    }
}

/// The flora's placing in the background: the reload's area data, the
/// number of redraws it started at, when it started, and the task.
pub(crate) struct FloraTask {
    data: std::sync::Arc<kjk_game::area_data::AreaData>,
    redraws: u32,
    started: std::time::Instant,
    task: bevy::tasks::Task<Option<kjk_game::viewer::SceneGrass>>,
}

/// The flora's fast path and its view. The plants of the drawn area are
/// placed again from the reloaded flora file on another thread
/// (`kjk_game::viewer::FloraJob`), while the scene keeps drawing the old
/// plants. When the new ones are ready they replace the old ones in one
/// frame. A second reload asked for before the first is done replaces it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_flora(
    mut state: ResMut<EditorState>,
    scenes: Option<ResMut<ActiveScenes>>,
    mut redraw: ResMut<kjk_game::grass_load::FloraRedraw>,
    mut view: ResMut<kjk_game::grass_load::FloraView>,
    mut ground_view: ResMut<kjk_game::ground::GroundView>,
    mut hanging_view: ResMut<kjk_game::hanging::HangingView>,
    mut running: Local<Option<FloraTask>>,
    mut redos: ResMut<kjk_game::redo::Redos>,
) {
    view.set_if_neq(state.flora_view);
    ground_view.set_if_neq(state.ground_view);
    hanging_view.set_if_neq(state.hanging_view);
    let Some(mut scenes) = scenes else {
        return;
    };
    let Some(loaded) = scenes.bypass_change_detection().primary_mut() else {
        return;
    };
    if state.flora_asked {
        state.flora_asked = false;
        if let Some(data) = state.area_data.clone() {
            // The job copies the textures it needs, and the plants are
            // placed on a thread of the compute pool.
            let started = std::time::Instant::now();
            match kjk_game::viewer::FloraJob::new(loaded, data.clone()) {
                Ok(job) => {
                    *running = Some(FloraTask {
                        data,
                        redraws: state.redraws,
                        started,
                        task: bevy::tasks::AsyncComputeTaskPool::get()
                            .spawn(async move { job.run() }),
                    });
                    bevy::log::info!(
                        "flora timing: job started after {} ms on the main thread",
                        started.elapsed().as_millis()
                    );
                }
                Err(why) => state.say(format!("Failed to place the flora again: {why}")),
            }
        }
    }
    let Some(FloraTask { redraws, .. }) = running.as_ref() else {
        return;
    };
    if *redraws != state.redraws {
        // The area was drawn again meanwhile, so these plants are for a
        // scene that is gone.
        *running = None;
        return;
    }
    let Some(done) = running.as_mut().and_then(|r| {
        bevy::tasks::block_on(bevy::tasks::futures_lite::future::poll_once(&mut r.task))
    }) else {
        return;
    };
    let FloraTask { data, started, .. } = running.take().expect("checked above");
    let swap = std::time::Instant::now();
    // The ground's mask reads where the plants stand, so it is made again
    // for the new ones.
    if data.has_ground() {
        redos.ask(kjk_game::redo::RedoKind::Ground);
    }
    loaded.area_data = data;
    loaded.grass = done;
    redraw.0 += 1;
    state.say(format!(
        "Flora placed again in {} ms",
        started.elapsed().as_millis()
    ));
    bevy::log::info!(
        "flora timing: swap took {} ms on the main thread",
        swap.elapsed().as_millis()
    );
}

pub(crate) fn follow(
    state: Res<EditorState>,
    primary: PrimaryScene,
    mut roots: Query<(&SceneModel, &mut Transform)>,
    mut last: Local<Option<(u64, u64)>>,
) {
    let Some(scene) = primary.get() else { return };
    let key = (state.editor.changes(), state.redraws as u64);
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let mut wanted: BTreeMap<usize, Mat4> = BTreeMap::new();
    for (target, models) in &state.drawn.things {
        let Some((position, facing)) = state.editor.placement(*target) else {
            continue;
        };
        // A room's copy was drawn turned already: it turns by what it has
        // turned since.
        // A creature's model faces +Y, so the game turns it by its facing
        // minus 90 degrees (`kjk_game::viewer`, as xoreos and reone read a
        // GIT's direction).
        let facing = match target {
            Target::Room(at) => facing - state.drawn.room_yaws.get(*at).copied().unwrap_or(facing),
            Target::Object(Kind::Creature, _) => facing - 90.0,
            _ => facing,
        };
        // A lamp's pitch and roll as it has them now, not as it was drawn.
        let tilt = match target {
            Target::Lamp(at) => Some(
                state
                    .editor
                    .project
                    .area_file
                    .lamps
                    .get(*at)
                    .and_then(kjk_game::lamps::tilt),
            ),
            _ => None,
        };
        for &model in models {
            let Some(placed) = scene.models.get(model) else {
                continue;
            };
            if placed.hook.is_some() {
                continue;
            }
            let frame = match &tilt {
                Some(attach) => root_attached(attach, position, facing),
                None => root(placed, position, facing),
            };
            wanted.insert(model, frame);
        }
    }
    for (model, mut transform) in &mut roots {
        if let Some(matrix) = wanted.get(&model.index) {
            let next = Transform::from_matrix(*matrix);
            if *transform != next {
                *transform = next;
            }
        }
    }
}

/// Where a placed model's root sits when its object stands at `position`
/// facing `facing` degrees: as `scene::placement` places it.
pub(crate) fn root(placed: &Placed, position: [f32; 3], facing: f32) -> Mat4 {
    root_attached(&placed.attach, position, facing)
}

/// `root` for a model attached by `attach`, whatever the model is.
pub(super) fn root_attached(
    attach: &Option<asset_odyssey::model::Matrix>,
    position: [f32; 3],
    facing: f32,
) -> Mat4 {
    let frame = Mat4::from_rotation_translation(
        Quat::from_rotation_z(facing.to_radians()),
        Vec3::from_array(position),
    );
    match attach {
        Some(attach) => frame * kjk_game::scene::to_mat4(attach),
        None => frame,
    }
}

/// A ray from the camera through a point of its view (pixels), in game
/// space.
/// Where the camera's eye is, in game space.
pub(crate) fn eye_in_game(
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Option<Vec3> {
    let (_, transform) = cameras.iter().next()?;
    Some(game_to_bevy().inverse() * transform.translation())
}

/// `point` moved along the line from the camera's eye `eye` through it, to
/// `share` times as far from the eye as it is. On the screen it stays
/// where it was.
pub(crate) fn along_view(
    eye: bevy::math::DVec3,
    point: bevy::math::DVec3,
    share: f64,
) -> bevy::math::DVec3 {
    eye + (point - eye) * share
}

pub(crate) fn ray_at(
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
    point: Vec2,
) -> Option<(Vec3, Vec3)> {
    let (camera, transform) = cameras.iter().next()?;
    let ray = camera.viewport_to_world(transform, point).ok()?;
    let to_game = game_to_bevy().inverse();
    Some((to_game * ray.origin, to_game * Vec3::from(ray.direction)))
}

/// The centre of the camera's view, pixels.
pub(crate) fn view_centre(
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Option<Vec2> {
    let (camera, _) = cameras.iter().next()?;
    camera.logical_viewport_size().map(|size| size / 2.0)
}

/// Where a ray first meets the level, if within 200 m.
pub(crate) fn ground(
    state: &mut EditorState,
    (origin, direction): (Vec3, Vec3),
) -> Option<[f32; 3]> {
    use collision::CollisionWorld;
    let end = origin + direction.normalize_or_zero() * 200.0;
    let built = state.collision()?;
    let trace = built.collision.level.trace(
        origin.to_array(),
        end.to_array(),
        &collision::Extents::POINT,
        collision::Contents::PLAYER_SOLID,
    );
    (trace.fraction < 1.0 && !trace.start_solid).then_some(trace.end)
}

/// How high each surface of the level is at `x` `y` (metres), from the top
/// down: a roof, then the floors under it. At most 16 are found, within
/// 200 m above and below the level's middle. `None` when the collision
/// does not build.
pub(crate) fn surfaces_at(state: &mut EditorState, x: f32, y: f32) -> Option<Vec<f32>> {
    use collision::CollisionWorld;
    let middle = state.editor.level_middle[2];
    let (top, bottom) = (middle + 200.0, middle - 200.0);
    let built = state.collision()?;
    let mut found: Vec<f32> = Vec::new();
    let mut from = top;
    while from > bottom && found.len() < 16 {
        let trace = built.collision.level.trace(
            [x, y, from],
            [x, y, bottom],
            &collision::Extents::POINT,
            collision::Contents::PLAYER_SOLID,
        );
        // Inside something solid: on down until the point is free.
        if trace.start_solid {
            from -= 0.25;
            continue;
        }
        if trace.fraction >= 1.0 {
            break;
        }
        let z = trace.end[2];
        if found.last().is_none_or(|last| (last - z).abs() > 0.05) {
            found.push(z);
        }
        from = z - 0.05;
    }
    Some(found)
}

/// How high the walkable floor is at `x` `y` (metres), from the top down:
/// each walkable face of the rooms' walkmeshes there, and the top of each
/// of the project's boxes that are walked on (but the box `but`, which is
/// the one being dropped). Furniture, walls and roofs are left out.
pub(crate) fn walkable_at(state: &mut EditorState, x: f32, y: f32, but: Option<usize>) -> Vec<f32> {
    let faces = walkable_faces(state, but);
    let mut found: Vec<f32> = Vec::new();
    for [a, b, c] in faces {
        if let Some(z) = height_in(&[a, b, c], x, y) {
            found.push(z);
        }
    }
    found.sort_by(|a, b| b.total_cmp(a));
    found.dedup_by(|a, b| (*a - *b).abs() < 0.02);
    found
}

/// The height of the face under the point `x`, `y`, seen from above; `None`
/// where the point is outside it.
pub(super) fn height_in([a, b, c]: &[[f32; 3]; 3], x: f32, y: f32) -> Option<f32> {
    let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if d.abs() < 1e-9 {
        return None;
    }
    let u = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (y - c[1])) / d;
    let v = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (y - c[1])) / d;
    let w = 1.0 - u - v;
    (u >= -1e-4 && v >= -1e-4 && w >= -1e-4).then(|| u * a[2] + v * b[2] + w * c[2])
}

/// How near a doorway a door must be added or let go to stand in it,
/// metres.
pub(crate) const DOOR_REACH: f32 = 1.5;

/// How near another thing's line a thing must be let go to take it,
/// metres.
pub(crate) const ALIGN_REACH: f32 = 0.25;

/// The doorways of the level: where its layout says a door hangs, and the
/// way the door faces (degrees from +X). A layout (`.lyt`) names them as
/// door hooks, each of one room. A new map's rooms bring the hooks of the
/// areas they are from, moved and turned as the map places the rooms.
pub(crate) fn doorways(state: &EditorState) -> Vec<([f32; 3], f32)> {
    let resolver = &state.setup.resolver;
    // A hook's line is its room, its name, a 0, its place and a quaternion
    // as W X Y Z. `fmt_odyssey::lyt` keeps the eight numbers in order.
    let hooks = |area: &str| -> Vec<(String, [f32; 3], f32)> {
        (resolver.read(area, ResType::LYT))
            .and_then(|bytes| fmt_odyssey::lyt::Layout::parse(&bytes).ok())
            .map_or_else(Vec::new, |layout| {
                (layout.door_hooks.into_iter())
                    .map(|hook| {
                        let at = [hook.position[1], hook.position[2], hook.extra[0]];
                        // From -180 to 180, as the games' own doors face.
                        let turn = 2.0 * hook.extra[4].atan2(hook.extra[1]).to_degrees();
                        let facing = (turn + 180.0).rem_euclid(360.0) - 180.0;
                        (hook.room, at, facing)
                    })
                    .collect()
            })
    };
    let project = &state.editor.project;
    let Some(map) = &project.map else {
        return (hooks(&project.area).into_iter())
            .map(|(_, at, facing)| (at, facing))
            .collect();
    };
    let mut read: BTreeMap<String, Vec<(String, [f32; 3], f32)>> = BTreeMap::new();
    let mut found = Vec::new();
    for room in &map.rooms {
        let level_data::map::RoomSource::Kotor { model: room_model } = &room.source else {
            continue;
        };
        let Some(library) = (state.setup.rooms.iter())
            .find(|library| library.model.eq_ignore_ascii_case(room_model))
        else {
            continue;
        };
        let of_area = (read.entry(library.area.clone())).or_insert_with(|| hooks(&library.area));
        let (sin, cos) = collision::trig::sin_cos_deg(room.yaw);
        for (_, at, facing) in of_area
            .iter()
            .filter(|(name, ..)| name.eq_ignore_ascii_case(room_model))
        {
            let (x, y) = (at[0] - room.from[0], at[1] - room.from[1]);
            found.push((
                [
                    room.position[0] + x * cos - y * sin,
                    room.position[1] + x * sin + y * cos,
                    room.position[2] + at[2] - room.from[2],
                ],
                facing + room.yaw,
            ));
        }
    }
    found
}

/// Puts the door `target` in the nearest doorway of the layout within
/// `reach` metres, facing as the doorway does: where it now stands, or
/// `None` when no doorway is that near. `joining` joins the edit before
/// it (the door's add, or its drag).
pub(crate) fn snap_door(
    state: &mut EditorState,
    target: Target,
    reach: f32,
    joining: bool,
) -> Result<Option<[f32; 3]>, String> {
    if !matches!(target, Target::Object(Kind::Door, _)) {
        return Err("Only doors can snap to doorways.".into());
    }
    let (at, _) = (state.editor.placement(target)).ok_or("the door has no place")?;
    let distance = |hook: &[f32; 3]| {
        ((hook[0] - at[0]).powi(2) + (hook[1] - at[1]).powi(2) + (hook[2] - at[2]).powi(2)).sqrt()
    };
    let nearest = (doorways(state).into_iter())
        .map(|(hook, facing)| (distance(&hook), hook, facing))
        .filter(|(far, ..)| *far <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, hook, facing)) = nearest else {
        return Ok(None);
    };
    let edits = vec![Edit::Move(target, hook), Edit::Turn(target, facing)];
    if joining {
        state.apply_many_continuing(edits);
    } else {
        state.apply_many(edits);
    }
    Ok(Some(hook))
}

/// Lines the selected thing up with a thing near it: it takes the X of
/// the nearest thing whose X is within `reach` metres of its own, and the Y
/// likewise, so a row of crates or a pair of statues stands straight.
/// Whether it moved. `joining` joins the edit before it (a drag).
pub(crate) fn align_selected(
    state: &mut EditorState,
    reach: f32,
    joining: bool,
) -> Result<bool, String> {
    let target = selected(state)?;
    if matches!(target, Target::Sun | Target::Fitted(_) | Target::Room(_))
        || state.editor.selection().len() > 1
    {
        return Ok(false);
    }
    let (at, _) = (state.editor.placement(target)).ok_or("the selection has no place")?;
    let project = &state.editor.project;
    let others: Vec<Target> = (state.editor.entries().into_iter())
        .map(|entry| Target::Object(entry.kind, entry.index))
        .chain((0..project.area_file.props.len()).map(Target::Prop))
        .chain((0..project.area_file.boxes.len()).map(Target::Box))
        .chain((0..project.area_file.lamps.len()).map(Target::Lamp))
        .chain((0..project.area_file.lights.len()).map(Target::Light))
        .filter(|other| *other != target)
        .collect();
    // Only things on the same floor and close by are lined up with.
    let places: Vec<[f32; 3]> = (others.into_iter())
        .filter_map(|other| state.editor.placement(other))
        .map(|(place, _)| place)
        .filter(|place| {
            (place[2] - at[2]).abs() < 3.0
                && (place[0] - at[0]).abs() < 30.0
                && (place[1] - at[1]).abs() < 30.0
        })
        .collect();
    let mut to = at;
    for axis in 0..2 {
        let nearest = (places.iter())
            .map(|place| place[axis])
            .filter(|line| (line - at[axis]).abs() <= reach && (line - at[axis]).abs() > 1e-4)
            .min_by(|a, b| (a - at[axis]).abs().total_cmp(&(b - at[axis]).abs()));
        if let Some(line) = nearest {
            to[axis] = line;
        }
    }
    if to == at {
        return Ok(false);
    }
    let edit = Edit::Move(target, to);
    if joining {
        state.apply_continuing(edit);
    } else {
        state.apply(edit);
    }
    state.say(format!(
        "Aligned to nearby object ({:.2}, {:.2}).",
        to[0], to[1]
    ));
    Ok(true)
}

/// The place `words` name: three numbers, or a thing as `select` names it.
pub(super) fn place_named(
    state: &mut EditorState,
    words: &[&str],
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Result<[f32; 3], String> {
    if words.len() == 3 && words.iter().all(|word| word.parse::<f32>().is_ok()) {
        return point(words);
    }
    if words.is_empty() {
        return Err("measure takes two things or places: measure A to B".into());
    }
    let kept = state.editor.kept_selection();
    let mut select = vec!["select"];
    select.extend(words.iter().copied());
    let found = command(state, &select, cameras)
        .and_then(|()| {
            state
                .editor
                .selected
                .ok_or("nothing is named so".to_string())
        })
        .and_then(|target| {
            (state.editor.placement(target))
                .map(|(at, _)| at)
                .ok_or("that has no place".to_string())
        });
    state.editor.set_selection(kept);
    found
}

/// A digest of what a bake of the level is made from: its lights and lamps
/// placed by hand, its sun, the kinds of fitting and room levels the
/// project changed, and a new map's rooms.
pub(crate) fn light_digest(state: &EditorState) -> String {
    let project = &state.editor.project;
    let lit = level_data::area::AreaFile {
        module: project.module.clone(),
        lights: project.area_file.lights.clone(),
        lamps: project.area_file.lamps.clone(),
        sun: project.area_file.sun.clone(),
        own_lights: project.area_file.own_lights,
        ..level_data::area::AreaFile::default()
    };
    let mut hasher = blake3::Hasher::new();
    for part in [
        lit.write(),
        format!("{:?}", project.kinds),
        format!("{:?}", project.levels),
        project
            .map
            .as_ref()
            .map_or_else(String::new, level_data::map::MapFile::write),
    ] {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

/// The tag of a file that another mod brings: `override` when the game
/// reads it from an override folder, `mod` when it reads it from the
/// level's mod file. None for the game's own files, for the project's, for
/// a room kjk made in memory and for a file the edited level does not have.
pub(crate) fn mod_tag(state: &EditorState, name: &str, restype: ResType) -> Option<&'static str> {
    let found = state.setup.resolver.find(name, restype)?;
    if !found.is_mod()
        || found
            .location
            .path
            .starts_with(&state.editor.project.folder)
    {
        return None;
    }
    match found.layer.rank {
        vfs::resolver::Rank::Directory => Some("override"),
        vfs::resolver::Rank::Erf1 | vfs::resolver::Rank::Erf2 | vfs::resolver::Rank::Rim => {
            Some("mod")
        }
        _ => None,
    }
}

/// Whether the bake the project keeps of this level is stale.
pub(crate) fn bake_stale(state: &EditorState) -> bool {
    bake_facts(state).1
}

/// How long the kept bake's facts are trusted (`bake_facts`) before the
/// project's folder is looked at again.
pub(super) const BAKE_SEEN: std::time::Duration = std::time::Duration::from_secs(2);

/// The bake the project keeps of the level being edited, and whether it is
/// stale.
pub(super) fn bake_facts(state: &EditorState) -> (Option<PathBuf>, bool) {
    let changes = state.editor.changes();
    let mut seen = state.bake_seen.lock().ok();
    if let Some((at, of, kept, stale)) = seen.as_deref().and_then(Option::as_ref)
        && *of == changes
        && at.elapsed() < BAKE_SEEN
    {
        return (kept.clone(), *stale);
    }
    let project = &state.editor.project;
    let kept = kept_bake_dir(&project.folder, &project.module);
    let stale = kept.as_ref().is_some_and(|bake| {
        let markers = [
            made_from_path(&project.folder, &project.module),
            bake.join(".made-from"),
        ];
        (markers.iter())
            .find_map(|marker| mod_files::read_text(&project.folder, marker).ok())
            .is_some_and(|from| from.trim() != light_digest(state))
    });
    if let Some(seen) = seen.as_deref_mut() {
        *seen = Some((std::time::Instant::now(), changes, kept.clone(), stale));
    }
    (kept, stale)
}

/// Forgets what `bake_facts` keeps: the editor kept a bake, took one out,
/// finished one or saved, so the answer is found again.
pub(super) fn forget_bake(state: &EditorState) {
    if let Ok(mut seen) = state.bake_seen.lock() {
        *seen = None;
    }
}

/// Notes what the bake of the edited level was made from.
fn note_made_from(state: &EditorState, from: &str) {
    let project = &state.editor.project;
    let note = made_from_path(&project.folder, &project.module);
    let _ = mod_files::write(&project.folder, &note, from.as_bytes());
}

/// Copies the bake that is shown into `<project>/bakes/<module>/`, in place
/// of the bake kept there before (`studio_core::project::keep_bake`).
pub(super) fn keep_shown_bake(state: &mut EditorState) -> Result<(), String> {
    let shown = (state.bake.clone())
        .ok_or("No bake previewed. Run a bake or choose one in Lighting first.")?;
    let project = &state.editor.project;
    let (kept, count) = studio_core::project::keep_bake(&shown, &project.folder, &project.module)?;
    note_made_from(state, &light_digest(state));
    forget_bake(state);
    state.setup.bakes.retain(|had| *had != kept);
    state.setup.bakes.insert(0, kept.clone());
    state.bake = Some(kept.clone());
    state.say(format!(
        "Saved {count} baked lightmaps to {}.",
        kept.display()
    ));
    Ok(())
}

/// The most places `floor_map` lists.
pub(super) const FLOOR_PLACES: usize = 60_000;
/// The most grid points `floor_map` tests against the floor's faces, all
/// faces together: 20 million.
pub(super) const FLOOR_TESTS: f64 = 20_000_000.0;
/// How far from the origin a grid point of `floor_map` may lie, in grid
/// steps. The steps are counted in `i32`.
pub(super) const FLOOR_REACH: f64 = 1_000_000_000.0;

/// The level's walkable floor as places `cell` metres apart, for the agent
/// link's `floor.json`: each place's X, Y and height, the floor's bounds,
/// and for a new map each room's bounds. A place is one the editor would
/// drop a thing on: `walkable_at` finds its height there.
pub(crate) fn floor_map(state: &mut EditorState, cell: f32) -> Result<serde_json::Value, String> {
    if !(0.25..=20.0).contains(&cell) {
        return Err("the places are 0.25 to 20 metres apart".into());
    }
    let faces = walkable_faces(state, None);
    if faces.is_empty() {
        return Err("the level has no walkable floor".into());
    }
    let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
    for corner in faces.iter().flatten() {
        for axis in 0..3 {
            low[axis] = low[axis].min(corner[axis]);
            high[axis] = high[axis].max(corner[axis]);
        }
    }
    // The places stand on whole multiples of `cell`, so two maps of one
    // level name the same places.
    let at = |index: i32| index as f32 * cell;
    let mut places: BTreeMap<(i32, i32), Vec<f32>> = BTreeMap::new();
    // A face's grid points are counted before they are tested, and the
    // places are counted as each is found.
    //
    // The places were counted after a whole face, and the grid points not
    // at all. One very large face, the top of a walkable box 10 km across,
    // was tested point by point and its places kept, which took minutes
    // and all the memory, before the count refused the map.
    let mut tests = 0.0_f64;
    for face in &faces {
        let span = |axis: usize| {
            let (least, most) = face
                .iter()
                .fold((f32::MAX, f32::MIN), |(least, most), corner| {
                    (least.min(corner[axis]), most.max(corner[axis]))
                });
            let cell = f64::from(cell);
            (
                (f64::from(least) / cell).ceil(),
                (f64::from(most) / cell).floor(),
            )
        };
        let ((x0, x1), (y0, y1)) = (span(0), span(1));
        if [x0, x1, y0, y1].iter().any(|step| step.abs() > FLOOR_REACH) {
            return Err(format!(
                "Floor extends too far for a {cell} m grid. Use a larger spacing."
            ));
        }
        tests += (x1 - x0 + 1.0).max(0.0) * (y1 - y0 + 1.0).max(0.0);
        if tests > FLOOR_TESTS {
            return Err(format!(
                "Floor spans more than 20 million grid points at {cell} m spacing. Use a larger \
                 spacing."
            ));
        }
        // Within `FLOOR_REACH`, so each is a whole `i32`.
        let (x0, x1, y0, y1) = (x0 as i32, x1 as i32, y0 as i32, y1 as i32);
        for i in x0..=x1 {
            for j in y0..=y1 {
                if let Some(z) = height_in(face, at(i), at(j)) {
                    let heights = places.entry((i, j)).or_default();
                    if !heights.iter().any(|had| (had - z).abs() < 0.05) {
                        heights.push(z);
                    }
                    if places.len() > FLOOR_PLACES {
                        return Err(format!(
                            "the floor has more than {FLOOR_PLACES} places {cell} m apart: ask for places further apart"
                        ));
                    }
                }
            }
        }
    }
    let round = |value: f32| (f64::from(value) * 100.0).round() / 100.0;
    let listed: Vec<[f64; 3]> = places
        .iter()
        .flat_map(|((i, j), heights)| {
            heights
                .iter()
                .map(move |z| [round(at(*i)), round(at(*j)), round(*z)])
        })
        .collect();
    // A new map's rooms, each by the bounds of its own walkable floor.
    let mut rooms = Vec::new();
    if let Some(map) = &state.editor.project.map {
        let module = state.editor.project.module.clone();
        for (index, room) in map.rooms.iter().enumerate() {
            let model_name = map_build::kotor::source_model(&room.source);
            let walkmesh = (state.setup.resolver.read(&model_name, ResType::WOK))
                .and_then(|bytes| fmt_odyssey::bwm::Walkmesh::parse(&bytes).ok())
                .map(|walkmesh| map_build::kotor::placed_walkmesh(room, &walkmesh));
            let bounds = walkmesh
                .filter(|walkmesh| !walkmesh.vertices.is_empty())
                .map(|walkmesh| {
                    let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
                    for corner in &walkmesh.vertices {
                        for axis in 0..3 {
                            low[axis] = low[axis].min(corner[axis]);
                            high[axis] = high[axis].max(corner[axis]);
                        }
                    }
                    (low.map(round), high.map(round))
                });
            rooms.push(serde_json::json!({
                "index": index,
                "name": map_build::kotor::room_name(&module, index),
                "model": model_name,
                "least": bounds.map(|(low, _)| low),
                "most": bounds.map(|(_, high)| high),
            }));
        }
    }
    Ok(serde_json::json!({
        "note": "Each place is [X, Y, Z] in metres: a point of the walkable floor, where a thing can stand. A place with two heights is listed twice, one for each floor. A room's least and most are the corners of its walkmesh's box. A doorway is where the layout hangs a door, with the way the door faces: a door added within 1.5 m of one stands in it.",
        "metres_apart": cell,
        "least": low.map(round),
        "most": high.map(round),
        "places": listed,
        "rooms": rooms,
        "doorways": doorways(state)
            .into_iter()
            .map(|(at, facing)| serde_json::json!({
                "at": at.map(round),
                "facing_degrees": round(facing),
            }))
            .collect::<Vec<_>>(),
    }))
}

/// The faces of the floor that can be walked on: the walkmesh's walkable
/// faces, the doorways' floors and the tops of the project's walkable
/// boxes, but for the box `but`.
pub(super) fn walkable_faces(state: &mut EditorState, but: Option<usize>) -> Vec<[[f32; 3]; 3]> {
    let mut faces: Vec<[[f32; 3]; 3]> = Vec::new();
    for (at, shape) in state.editor.project.area_file.boxes.iter().enumerate() {
        if Some(at) != but && matches!(shape.role, BoxRole::Walkable | BoxRole::Floor) {
            faces.extend(box_top_triangles(shape));
        }
    }
    // The walkmesh's walkable faces and the doorways' floors, as the
    // navigation mesh takes them (`AreaCollision::nav_faces`), before
    // furniture is cut out of them: a thing may be dropped beside a crate.
    if let Some(built) = state.collision() {
        faces.extend(built.collision.walkable.iter().map(|(corners, _)| *corners));
        faces.extend(built.collision.doorways.iter().copied());
    }
    faces
}

/// Puts everything selected on the walkable floor under it, as one edit:
/// each thing goes straight down to the highest floor at or under it, or,
/// with none under it, up to the lowest above. A box rests its underside
/// on the floor. The sun, the game's own lights and a new map's rooms stay.
pub(super) fn drop_to_floor(state: &mut EditorState) -> Result<(), String> {
    let selection = state.editor.selection();
    if selection.is_empty() {
        return Err("nothing is selected".into());
    }
    let mut edits = Vec::new();
    let mut floorless = 0;
    for target in selection {
        if matches!(target, Target::Sun | Target::Fitted(_) | Target::Room(_)) {
            continue;
        }
        let Some((at, _)) = state.editor.placement(target) else {
            continue;
        };
        let (lift, own) = match target {
            Target::Box(n) => (
                (state.editor.project.area_file.boxes.get(n))
                    .map_or(0.0, |shape| shape.size[2] * 0.5),
                Some(n),
            ),
            _ => (0.0, None),
        };
        let floors = walkable_at(state, at[0], at[1], own);
        let under = at[2] - lift + 0.5;
        let floor = (floors.iter().copied().find(|z| *z <= under)).or(floors.last().copied());
        match floor {
            Some(floor) if (floor + lift - at[2]).abs() > 1e-3 => {
                edits.push(Edit::Move(target, [at[0], at[1], floor + lift]));
            }
            Some(_) => {}
            None => floorless += 1,
        }
    }
    // Nothing to move is no mistake when everything stands on its floor.
    // It is one when a thing has no floor to go to.
    if edits.is_empty() {
        if floorless > 0 {
            return Err(format!(
                "No walkable floor beneath {floorless} of the selected objects."
            ));
        }
        state.say("Selection is already on the floor.".to_string());
        return Ok(());
    }
    if floorless > 0 {
        state.say(format!(
            "Dropped selection ({floorless} skipped — no floor beneath)."
        ));
    }
    state.apply_many(edits);
    Ok(())
}

/// Where a new thing goes: the level under the screen's centre, else a
/// few metres ahead of the camera.
pub(crate) fn place_point(
    state: &mut EditorState,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> [f32; 3] {
    let Some(ray) = view_centre(cameras).and_then(|centre| ray_at(cameras, centre)) else {
        return [0.0; 3];
    };
    ground(state, ray)
        .unwrap_or_else(|| (ray.0 + ray.1.normalize_or_zero() * PLACE_AHEAD_M).to_array())
}

/// The nearest drawn thing a ray passes through: its model's bounds. A
/// marker is picked on the screen before this (`markers::under`). A new map's room is picked last, when nothing else is: the room
/// whose model holds `floor`, where the ray meets the level, and of those
/// the smallest.
pub(crate) fn pick(
    state: &EditorState,
    scene: &LoadedScene,
    (origin, direction): (Vec3, Vec3),
    floor: Option<[f32; 3]>,
) -> Option<Target> {
    let direction = direction.normalize_or_zero();
    let mut best: Option<(f32, Target)> = None;
    let mut offer = |distance: f32, target: Target| {
        if best.is_none_or(|(nearest, _)| distance < nearest) {
            best = Some((distance, target));
        }
    };
    for (target, models) in &state.drawn.things {
        let Some((position, facing)) = state.editor.placement(*target) else {
            continue;
        };
        if let Target::Room(_) = target {
            continue;
        }
        for &model in models {
            let Some((low, high)) = scene
                .models
                .get(model)
                .and_then(kjk_game::scene::local_bounds)
            else {
                continue;
            };
            // The ray in the model's own space.
            let frame = Mat4::from_rotation_translation(
                Quat::from_rotation_z(facing.to_radians()),
                Vec3::from_array(position),
            )
            .inverse();
            let o = frame.transform_point3(origin);
            let d = frame.transform_vector3(direction);
            let mut near = 0.0f32;
            let mut far = f32::INFINITY;
            let mut hit = true;
            for axis in 0..3 {
                if d[axis].abs() < 1e-6 {
                    if o[axis] < low[axis] || o[axis] > high[axis] {
                        hit = false;
                    }
                    continue;
                }
                let a = (low[axis] - o[axis]) / d[axis];
                let b = (high[axis] - o[axis]) / d[axis];
                near = near.max(a.min(b));
                far = far.min(a.max(b));
            }
            if hit && near <= far && far > 0.0 {
                offer(near, *target);
            }
        }
    }
    if best.is_none()
        && let Some(floor) = floor
    {
        let floor = Vec3::from_array(floor);
        let mut smallest: Option<(f32, Target)> = None;
        for (target, models) in &state.drawn.things {
            let (Target::Room(at), Some((position, facing))) =
                (target, state.editor.placement(*target))
            else {
                continue;
            };
            // The room's model was drawn turned (`Drawn::room_yaws`), and
            // `follow` turns it on by what the room has turned since,
            // without the level being drawn again. The point is turned
            // back by as much before it is held against the model's box.
            // It was not, so a click found a turned room where it had
            // stood before the turn.
            let turned = facing - state.drawn.room_yaws.get(*at).copied().unwrap_or(facing);
            let back = Quat::from_rotation_z(-turned.to_radians());
            for &model in models {
                let Some((low, high)) = scene
                    .models
                    .get(model)
                    .and_then(kjk_game::scene::local_bounds)
                else {
                    continue;
                };
                let local = back * (floor - Vec3::from_array(position));
                let slack = Vec3::splat(0.05);
                if local.cmpge(low - slack).all() && local.cmple(high + slack).all() {
                    let size = (high - low).x * (high - low).y;
                    if smallest.is_none_or(|(least, _)| size < least) {
                        smallest = Some((size, *target));
                    }
                }
            }
        }
        return smallest.map(|(_, target)| target);
    }
    best.map(|(_, target)| target)
}

/// Starts the bake `label` from `scene`'s lights (`start_bake`). A bake that
/// fails to start takes its notes with it, which would otherwise stay until
/// the next bake wrote over them.
fn begin_bake(state: &mut EditorState, scene: &LoadedScene, label: String) {
    match start_bake(state, scene, label) {
        Ok(job) => state.bake_job = Some(job),
        Err(why) => {
            state.bake_from = None;
            state.bake_renew = false;
            state.end(Job::Bake, Err(format!("Failed to start bake: {why}")));
        }
    }
}
