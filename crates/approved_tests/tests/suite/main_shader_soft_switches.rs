//! The main shader's soft switches in a look-dev build
//! (docs/MAIN-SHADER.md, "Wide variants").

use bevy_asset::{AssetId, uuid::Uuid};
use bevy_shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal};
use shader_lookdev::{Feature, Features, ModulePath, Rewriter, numbers_of};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::shader_lookdev_rewrite::Hook;

/// The switches of a lit room's variant with Enhanced lighting, as a
/// look-dev build of `402dxn` linked it (the shader cache's debug line
/// "processing shader"), without `LOOKDEV`. Its soft switches are the ones
/// `OdysseyKey::widened` gives such a room. The sets below follow
/// `widened` by hand: nothing ties them to it.
const ROOM: &str = "DEPTH_PREPASS ENHANCED_LIGHTING FITTED_LIGHTS MATERIAL_BIND_GROUP=3 \
    MESH_PIPELINE SS_OPT TILED_LIGHTS VERTEX_COLORS VERTEX_OUTPUT_INSTANCE_INDEX VERTEX_UVS_A \
    VERTEX_UVS_B HAS_DIR_LIGHTMAP_TEX HAS_LIGHTMAP_TEX HAS_PBR_RM_TEX PLAIN_UNLIT_SURFACE \
    ROOM_SURFACE SHADOWED_SURFACE SLOT_TINT";

/// The switches that every module has: those of the pipeline cache
/// (`PipelineCache::new`), for a device with 8 storage buffers a stage, and
/// the constants that Bevy's mesh plugin gives its view types
/// (`MeshRenderPlugin`).
const GLOBAL: &str = "AVAILABLE_STORAGE_BUFFER_BINDINGS=8 AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3 \
    AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6 MAX_DIRECTIONAL_LIGHTS=10 MAX_CASCADES_PER_LIGHT=4 \
    MAX_RECT_LIGHTS=8";

/// The sets of switches the test links: the variants that `402dxn` draws
/// (a lit room, see-through surfaces, a glow, a wound cap and particles),
/// then one set for each other family of hard switches that the game
/// widens, a debug view, and Classic lighting. Each is written as the
/// switches it adds to `ROOM` and those it takes away from it. A switch
/// with a value is written `NAME=value`.
const SETS: &[(&str, &str, &str)] = &[
    ("lit room", "", ""),
    ("alpha-tested", "ALPHA_TEST", ""),
    (
        "transparent",
        "SRC_ALPHA_BLEND TRANSPARENT_SURFACE",
        "ROOM_SURFACE",
    ),
    (
        "legacy blend",
        "SRC_ALPHA_BLEND TRANSPARENT_SURFACE LEGACY_BLEND",
        "ROOM_SURFACE",
    ),
    (
        "additive glow",
        "ADDITIVE_BLEND SRC_ALPHA_BLEND TRANSPARENT_SURFACE HDR_GLOW",
        "ROOM_SURFACE VERTEX_UVS_B",
    ),
    ("wound cap", "WOUND_CAP", "VERTEX_UVS_B PLAIN_UNLIT_SURFACE"),
    (
        "particles",
        "PARTICLE_SURFACE SRC_ALPHA_BLEND",
        "FITTED_LIGHTS TILED_LIGHTS HAS_DIR_LIGHTMAP_TEX HAS_LIGHTMAP_TEX HAS_PBR_RM_TEX \
         PLAIN_UNLIT_SURFACE ROOM_SURFACE SHADOWED_SURFACE",
    ),
    (
        "material maps",
        "MATERIAL_MAPS VERTEX_TANGENTS HAS_EMISSIVE_MAP HAS_PAINT_COAT",
        "",
    ),
    (
        "skin material",
        "MATERIAL_MAPS VERTEX_TANGENTS HAS_PAINT_COAT HAS_PBR_RM_TEX ENHANCED_LIGHTING",
        "",
    ),
    (
        "material maps with a height map",
        "MATERIAL_MAPS VERTEX_TANGENTS HAS_HEIGHT_MAP HAS_EMISSIVE_MAP HAS_PACKED_HEIGHT \
         HAS_PAINT_COAT",
        "",
    ),
    ("weather", "MATERIAL_WEATHER WET_SURFACE", ""),
    (
        "weather with material maps",
        "MATERIAL_WEATHER WET_SURFACE MATERIAL_MAPS VERTEX_TANGENTS HAS_EMISSIVE_MAP \
         HAS_PAINT_COAT",
        "",
    ),
    (
        "modern water",
        "WATER_SURFACE MODERN_WATER VIEW_TRANSMISSION_TEXTURE",
        "",
    ),
    ("ray queries", "RAY_QUERIES", ""),
    ("detail normal", "DETAIL_NORMAL", ""),
    ("two-sided", "TWO_SIDED NEAR_CUT", ""),
    ("alpha to coverage", "ALPHA_TEST ALPHA_TO_COVERAGE", ""),
    (
        "occluded",
        "SCREEN_SPACE_AMBIENT_OCCLUSION OCCLUDED AO_LIGHTMAP_PERMILLE=600 \
         AO_CONTACT_PERMILLE=400",
        "",
    ),
    (
        "multisampled and occluded",
        "MULTISAMPLED SCREEN_SPACE_AMBIENT_OCCLUSION OCCLUDED AO_LIGHTMAP_PERMILLE=600 \
         AO_CONTACT_PERMILLE=400",
        "",
    ),
    ("overdraw view", "OVERDRAW_DEBUG OVERDRAW_SCALE=32", ""),
    (
        "classic lighting",
        "",
        "ENHANCED_LIGHTING HAS_DIR_LIGHTMAP_TEX HAS_PBR_RM_TEX",
    ),
    // The surface kinds (`material_maps::SurfaceKind`), each under Enhanced
    // and under Classic lighting.
    (
        "eye",
        "EYE_SURFACE MATERIAL_MAPS VERTEX_TANGENTS HAS_PAINT_COAT",
        "ROOM_SURFACE",
    ),
    (
        "eye with ray queries",
        "EYE_SURFACE MATERIAL_MAPS VERTEX_TANGENTS RAY_QUERIES",
        "ROOM_SURFACE",
    ),
    (
        "eye under Classic lighting",
        "EYE_SURFACE MATERIAL_MAPS VERTEX_TANGENTS",
        "ROOM_SURFACE ENHANCED_LIGHTING HAS_DIR_LIGHTMAP_TEX HAS_PBR_RM_TEX",
    ),
    (
        "wet line",
        "WET_LINE MATERIAL_MAPS VERTEX_TANGENTS SRC_ALPHA_BLEND TRANSPARENT_SURFACE LEGACY_BLEND",
        "ROOM_SURFACE",
    ),
    (
        "wet line under Classic lighting",
        "WET_LINE MATERIAL_MAPS VERTEX_TANGENTS SRC_ALPHA_BLEND TRANSPARENT_SURFACE",
        "ROOM_SURFACE ENHANCED_LIGHTING HAS_DIR_LIGHTMAP_TEX HAS_PBR_RM_TEX",
    ),
    (
        "hair",
        "HAIR_SURFACE MATERIAL_MAPS VERTEX_TANGENTS ALPHA_TEST",
        "ROOM_SURFACE",
    ),
    (
        "hair with alpha to coverage",
        "HAIR_SURFACE MATERIAL_MAPS VERTEX_TANGENTS ALPHA_TEST ALPHA_TO_COVERAGE MULTISAMPLED",
        "ROOM_SURFACE",
    ),
    (
        "hair with ray queries",
        "HAIR_SURFACE MATERIAL_MAPS VERTEX_TANGENTS ALPHA_TEST RAY_QUERIES",
        "ROOM_SURFACE",
    ),
    (
        "hair under Classic lighting",
        "HAIR_SURFACE MATERIAL_MAPS VERTEX_TANGENTS ALPHA_TEST",
        "ROOM_SURFACE ENHANCED_LIGHTING HAS_DIR_LIGHTMAP_TEX HAS_PBR_RM_TEX",
    ),
];

/// Two spare switches, as `lookdev.toml` may name them.
const SPARE: [&str; 2] = ["LOOKDEV_SPARE_A", "LOOKDEV_SPARE_B"];

/// A module that names the spare switches, as a shader being tuned in a
/// look-dev build may. A shipped shader may not name them, so the test adds
/// this one to the link, and `sanitize_hdr`, which every variant calls,
/// calls it (`SPARE_CALL`).
const SPARE_PROBE: &str = "fn probe(colour: vec3<f32>) -> vec3<f32> {
    var out = colour;
    @if(LOOKDEV_SPARE_A) {
        out = out * 0.5;
    }
    @if(LOOKDEV_SPARE_B) {
        let lift = 0.25;
    } @else {
        let lift = 0.0;
    }
    return out + vec3<f32>(lift);
}
";

/// The line of `odyssey_helpers.wesl` that the test changes so that
/// `sanitize_hdr` calls `SPARE_PROBE`, and what it becomes. The new text
/// stays on one line, so every line keeps its number.
const SPARE_CALL: (&str, &str) = (
    "fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {",
    "fn sanitize_hdr(c_in: vec3<f32>) -> vec3<f32> { let c = kjk::spare_probe::probe(c_in);",
);

/// What this test checks, for each set of switches in `SETS`:
///
/// - The variant links without the rewrite, as a players' build links it,
///   and naga validates its text. This proves the test's own setup, so that
///   a failure below is the rewrite's.
/// - The same variant, with `LOOKDEV` and the two spare switches, links
///   through the look-dev rewrite (`shader_lookdev`), with its soft
///   switches tested at run time and the numbers of every function of the
///   main shader read from the table. Its text reads the table, a soft
///   switch's bit and both spare switches' values, and naga validates it.
/// - Each module of the main shader, rewritten for that variant, keeps the
///   number of lines of its file, so an error still names its line.
///
/// naga validates with every capability it knows, so this checks that the
/// text is valid WGSL, not that a given graphics card takes it. The modules
/// are linked with `bevy_render`'s modules from `third_party` and with
/// `bevy_pbr`'s from `tests/bevy_shaders`, which are its own files, kept
/// there so that the test builds no Bevy rendering crate. No stock scene of
/// the game draws a height map, a packed height, an emissive map, a paint
/// coat or a wound cap, so this test is the only check of those variants.
/// It draws no picture: that a wide variant draws what the specialised one
/// draws is checked in the engine (docs/MAIN-SHADER.md, "Wide variants").
///
/// Proposed 2026-12-16, awaiting approval.
#[test]
fn every_soft_switch_becomes_a_run_time_test() {
    let shaders = Shaders::read();
    let mut players = shaders.cache(None);
    let mut wide = shaders.cache(Some(&shaders.rewriter));
    let mut failed = Vec::new();
    for (index, (name, add, take)) in SETS.iter().enumerate() {
        let take: Vec<&str> = take.split_whitespace().collect();
        let specialised = switches(add, &take);
        if let Err(why) = shaders.link(&mut players, index, &specialised, &[]) {
            panic!(
                "the players' variant \"{name}\" does not validate, so the test's setup is wrong:\n{why}"
            );
        }
        let widened: Vec<&str> = specialised
            .iter()
            .copied()
            .chain(SPARE)
            .chain([main_shader::LOOKDEV])
            .collect();
        let reads: Vec<String> = ["params.switches &".to_owned()]
            .into_iter()
            .chain(
                (0..SPARE.len())
                    .map(|index| format!("lookdev_values[{}]", main_shader::SWITCHES_AT + index)),
            )
            .collect();
        if let Err(why) = shaders.link(&mut wide, index, &widened, &reads) {
            failed.push(format!("{name}:\n{why}"));
        }
        failed.extend(
            shaders
                .lines_kept(&widened)
                .map(|why| format!("{name}: {why}")),
        );
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// `ROOM`'s switches with those of `add` and without those of `take`.
fn switches(add: &'static str, take: &[&str]) -> Vec<&'static str> {
    ROOM.split_whitespace()
        .chain(add.split_whitespace())
        .filter(|switch| !take.contains(switch))
        .collect()
}

/// The functions of `odyssey_fight_lights.wesl` that add up a fight's lights,
/// and the variables they add them up in.
const FIGHT_SUMS: [&str; 3] = [
    "combat_lights_fused",
    "fight_highlights_pbr",
    "fight_highlights",
];
const FIGHT_VARIABLES: [&str; 5] = ["sum", "lit_sum", "spec_sum", "lit_raw", "spec_add"];

/// The light of a blade, a bolt, a Force power or a grenade has no edge. It
/// fades to nothing at the light's radius. A shader that leaves such a light
/// out where it is fainter than some small number draws a ring there instead,
/// because the highlights are linear light and a very small amount of it shows
/// on dark ground. This happened round lightsabers on Dxun at night.
///
/// The test links the main shader for each set of switches in `SETS`, without
/// `PLAIN_UNLIT_SURFACE`, under which no light falls on a surface. It then
/// reads the functions that add up a fight's lights. No test against a number
/// between 0.0003 and 0.1 may decide whether a light is added. Such a test may
/// still decide whether a light's shadow is traced.
///
/// Proposed 2026-12-28, approved 2026-12-29.
#[test]
fn a_fights_light_is_never_left_out_where_it_is_faint() {
    let shaders = Shaders::read();
    let mut cache = shaders.cache(None);
    let mut read = std::collections::BTreeSet::new();
    let mut edges = Vec::new();
    for (index, (name, add, take)) in SETS.iter().enumerate() {
        let take: Vec<&str> = take
            .split_whitespace()
            .chain(["PLAIN_UNLIT_SURFACE"])
            .collect();
        let linked = shaders
            .linked(&mut cache, index, &switches(add, &take))
            .expect("a variant that links");
        let module = naga::front::wgsl::parse_str(&linked).expect("a variant that parses");
        for (_, function) in module.functions.iter() {
            let Some(sums) = function.name.as_deref().and_then(|called| {
                FIGHT_SUMS
                    .iter()
                    .find(|sums| is_fight_function(called, sums))
            }) else {
                continue;
            };
            read.insert(*sums);
            if leaves_out(&module, function, &function.body) {
                edges.push(format!("{name}: {sums}"));
            }
        }
    }
    assert_eq!(read.len(), FIGHT_SUMS.len(), "only {read:?} were read");
    assert!(edges.is_empty(), "a faint light is left out in {edges:#?}");
}

/// Whether the linker's name `linked` is the function `name` of
/// `odyssey_fight_lights.wesl`. The linker writes a module's path before a
/// name, and the number of underscores in the name between the two.
fn is_fight_function(linked: &str, name: &str) -> bool {
    let underscores = name.matches('_').count();
    linked.ends_with(&format!("odyssey_fight_lights__{underscores}{name}"))
}

/// Whether a comparison with a small number decides in `block` if a light is
/// added, either round the sum or by going on to the next light.
fn leaves_out(module: &naga::Module, function: &naga::Function, block: &naga::Block) -> bool {
    use naga::Statement::*;
    block.iter().any(|statement| match statement {
        If {
            condition,
            accept,
            reject,
        } => {
            (against_faint(module, function, *condition)
                && (adds(function, accept) || adds(function, reject)))
                || leaves_out(module, function, accept)
                || leaves_out(module, function, reject)
        }
        Block(inner) => leaves_out(module, function, inner),
        Loop {
            body, continuing, ..
        } => leaves_out(module, function, body) || leaves_out(module, function, continuing),
        _ => false,
    })
}

/// Whether `block` writes one of `FIGHT_VARIABLES` or skips the light.
fn adds(function: &naga::Function, block: &naga::Block) -> bool {
    use naga::Statement::*;
    block.iter().any(|statement| match statement {
        Store { pointer, .. } => match function.expressions[*pointer] {
            naga::Expression::LocalVariable(variable) => function.local_variables[variable]
                .name
                .as_deref()
                .is_some_and(|name| FIGHT_VARIABLES.contains(&name)),
            _ => false,
        },
        Continue => true,
        If { accept, reject, .. } => adds(function, accept) || adds(function, reject),
        Block(inner) => adds(function, inner),
        _ => false,
    })
}

/// Whether `condition` compares something with a number between 0.0003 and
/// 0.1.
fn against_faint(
    module: &naga::Module,
    function: &naga::Function,
    condition: naga::Handle<naga::Expression>,
) -> bool {
    use naga::{BinaryOperator as Is, Expression, Literal};
    let faint = |side: naga::Handle<Expression>| {
        let literal = match &function.expressions[side] {
            Expression::Literal(literal) => literal,
            Expression::Constant(constant) => {
                match &module.global_expressions[module.constants[*constant].init] {
                    Expression::Literal(literal) => literal,
                    _ => return false,
                }
            }
            _ => return false,
        };
        matches!(literal, Literal::F32(value) if (0.0003..0.1).contains(value))
    };
    match &function.expressions[condition] {
        Expression::Binary {
            op: Is::Less | Is::LessEqual | Is::Greater | Is::GreaterEqual,
            left,
            right,
        } => faint(*left) || faint(*right),
        Expression::Binary { left, right, .. } => [left, right]
            .into_iter()
            .any(|side| against_faint(module, function, *side)),
        Expression::Unary { expr, .. } => against_faint(module, function, *expr),
        _ => false,
    }
}

/// The switches `names` gives (`NAME` or `NAME=value`).
fn defs<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<ShaderDefVal> {
    names
        .into_iter()
        .map(|name| match name.split_once('=') {
            Some((name, value)) => ShaderDefVal::UInt(
                name.to_owned().into(),
                value.parse().expect("a switch's value"),
            ),
            None => ShaderDefVal::Bool(name.to_owned().into(), true),
        })
        .collect()
}

/// The shader files of the link, by the path the shader cache knows them
/// by, and a rewrite that has every function of the main shader armed.
struct Shaders {
    files: Vec<(String, String)>,
    rewriter: Arc<Rewriter>,
}

impl Shaders {
    fn read() -> Self {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let game = here.join("../game_render/src");
        let mut files = Vec::new();
        // kjk's shaders, by the name the game registers them under.
        for entry in std::fs::read_dir(&game)
            .expect("the game's sources")
            .flatten()
        {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file.ends_with(".wesl") {
                let mut text = std::fs::read_to_string(entry.path()).expect("a shader");
                if file == "odyssey_helpers.wesl" {
                    assert!(
                        text.contains(SPARE_CALL.0),
                        "odyssey_helpers.wesl no longer has `{}`, which the test changes to \
                         call a module that names the spare switches",
                        SPARE_CALL.0
                    );
                    text = text.replace(SPARE_CALL.0, SPARE_CALL.1);
                }
                files.push((format!("embedded://kjk/{file}"), text));
            }
        }
        // The game's `kjk::tone`, which the main shader imports.
        files.push((
            "embedded://kjk/tone.wesl".to_owned(),
            std::fs::read_to_string(here.join("../game/src/tone.wesl")).expect("tone.wesl"),
        ));
        files.push((
            "embedded://kjk/spare_probe.wesl".to_owned(),
            SPARE_PROBE.to_owned(),
        ));
        let bevy_pbr = here.join("tests/bevy_shaders/bevy_pbr");
        let lock = std::fs::read_to_string(here.join("../../Cargo.lock")).expect("Cargo.lock");
        let mut lines = lock.lines().map(str::trim);
        let pbr = lines
            .find(|line| *line == "name = \"bevy_pbr\"")
            .and_then(|_| lines.next());
        assert!(
            pbr == Some("version = \"0.20.1\""),
            "the workspace builds another bevy_pbr than 0.20.1: copy its shader files over \
             tests/bevy_shaders (its README)"
        );
        for (package, root) in [
            (
                "bevy_render",
                here.join("../../third_party/bevy_render/src"),
            ),
            ("bevy_pbr", bevy_pbr),
        ] {
            for path in wesl_files(&root) {
                let text = std::fs::read_to_string(&path).expect("a Bevy shader");
                files.push((
                    format!("embedded://{package}/{}", relative(&root, &path)),
                    text,
                ));
            }
        }
        let rewriter = Arc::new(Rewriter::new());
        rewriter.set(Some(main_shader::lookdev(true, SPARE)));
        let mut armed = 0;
        for file in
            std::iter::once(main_shader::ROOT_FILE).chain(main_shader::MODULES.iter().copied())
        {
            let text =
                std::fs::read_to_string(game.join(file)).expect("a module of the main shader");
            let module = main_shader::module_path(file);
            for function in numbers_of(&text).expect("a module that parses") {
                if !function.values.is_empty() {
                    assert!(
                        rewriter.arm(&module, &function.key, &function.values),
                        "the table has room for every number of the main shader"
                    );
                    armed += 1;
                }
            }
        }
        assert!(
            armed > 100,
            "only {armed} functions of the main shader have numbers"
        );
        Self { files, rewriter }
    }

    /// A shader cache that holds every file, and links through `rewriter`
    /// when given. Each file is parsed once for all the sets.
    fn cache(&self, rewriter: Option<&Arc<Rewriter>>) -> ShaderCache<String, ()> {
        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => panic!("the shaders are WESL"),
            });
        if let Some(rewriter) = rewriter {
            cache.set_source_hook(Arc::new(Hook(rewriter.clone())));
        }
        for (index, (path, text)) in self.files.iter().enumerate() {
            let mut shader = Shader::from_wesl(text.clone(), path.clone());
            shader.shader_defs = defs(GLOBAL.split_whitespace());
            cache.set_shader(id(index), shader);
        }
        cache
    }

    /// The text of the main shader linked with the switches `on` as the
    /// pipeline `pipeline`.
    fn linked(
        &self,
        cache: &mut ShaderCache<String, ()>,
        pipeline: usize,
        on: &[&str],
    ) -> Result<Arc<String>, String> {
        let root = self
            .files
            .iter()
            .position(|(path, _)| path == "embedded://kjk/odyssey.wesl")
            .expect("odyssey.wesl");
        cache
            .get(pipeline, id(root), &defs(on.iter().copied()))
            .map_err(|error| format!("{error}"))
    }

    /// Links the main shader with the switches `on` as the pipeline
    /// `pipeline`, checks that the linked text holds each of `reads`, and
    /// validates it with naga.
    fn link(
        &self,
        cache: &mut ShaderCache<String, ()>,
        pipeline: usize,
        on: &[&str],
        reads: &[String],
    ) -> Result<(), String> {
        let linked = self.linked(cache, pipeline, on)?;
        for read in reads {
            if !linked.contains(read.as_str()) {
                return Err(format!("the linked text never reads `{read}`"));
            }
        }
        if !reads.is_empty() && !reads_table(&linked) {
            return Err("the linked text reads no number from the table".to_owned());
        }
        let module =
            naga::front::wgsl::parse_str(&linked).map_err(|error| error.emit_to_string(&linked))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .map_err(|error| error.emit_to_string(&linked))?;
        Ok(())
    }

    /// The modules of the main shader that do not keep their number of
    /// lines when rewritten for a variant with the switches `on`.
    fn lines_kept<'a>(&'a self, on: &[&str]) -> impl Iterator<Item = String> + 'a {
        let mut features = Features::default();
        for name in on {
            let name = name.split_once('=').map_or(*name, |(name, _)| name);
            features.flags.insert(name.to_owned(), Feature::Enable);
        }
        let root: ModulePath = main_shader::ROOT.parse().expect("the root's path");
        std::iter::once(main_shader::ROOT_FILE)
            .chain(main_shader::MODULES.iter().copied())
            .filter_map(move |file| {
                let (_, text) = self
                    .files
                    .iter()
                    .find(|(path, _)| path.ends_with(&format!("/{file}")))?;
                let module: ModulePath = main_shader::module_path(file).parse().ok()?;
                match self.rewriter.rewrite(&root, &module, text, &features) {
                    Ok(Some(rewritten)) if rewritten.lines().count() != text.lines().count() => {
                        Some(format!(
                            "{file} has {} lines rewritten and {} in its file",
                            rewritten.lines().count(),
                            text.lines().count()
                        ))
                    }
                    Ok(_) => None,
                    Err(why) => Some(format!("{file}: {why}")),
                }
            })
    }
}

/// Whether `linked` reads a number of the armed functions from the table:
/// an index of the look-dev values from `main_shader::NUMBERS_AT` on.
fn reads_table(linked: &str) -> bool {
    linked.split("lookdev_values[").skip(1).any(|rest| {
        rest.split(']')
            .next()
            .and_then(|index| index.trim().parse::<usize>().ok())
            .is_some_and(|index| index >= main_shader::NUMBERS_AT)
    })
}

fn id(index: usize) -> AssetId<Shader> {
    AssetId::Uuid {
        uuid: Uuid::from_u128(index as u128 + 1),
    }
}

/// `path` from `root`, with `/` between its parts on every system, as the
/// shader cache splits an `embedded://` path.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .expect("under its root")
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// The WESL files under `root`.
fn wesl_files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "wesl") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}
