//! The main shader's soft switches in a look-dev build
//! (docs/MAIN-SHADER.md, "Wide variants").

use bevy_asset::{AssetId, uuid::Uuid};
use bevy_shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal};
use shader_lookdev::{Rewriter, numbers_of};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::shader_lookdev_rewrite::Hook;

/// The switches of a lit room's variant with Enhanced lighting, as a
/// look-dev build of `402dxn` linked it (the shader cache's debug line
/// "processing shader"), without `LOOKDEV`. Its soft switches are the ones
/// `OdysseyKey::widened` gives such a room.
const ROOM: &str = "DEPTH_PREPASS ENHANCED_LIGHTING FITTED_LIGHTS MATERIAL_BIND_GROUP=3 \
    MESH_PIPELINE SS_OPT TILED_LIGHTS VERTEX_COLORS VERTEX_OUTPUT_INSTANCE_INDEX VERTEX_UVS_A \
    VERTEX_UVS_B ALPHA_TEST HAS_DIR_LIGHTMAP_TEX HAS_LIGHTMAP_TEX HAS_PBR_RM_TEX \
    PLAIN_UNLIT_SURFACE ROOM_SURFACE SHADOWED_SURFACE SLOT_TINT";

/// The switches that every module has: those of the pipeline cache
/// (`PipelineCache::new`), for a device with 8 storage buffers a stage, and
/// the constants that Bevy's mesh plugin gives its view types
/// (`MeshRenderPlugin`).
const GLOBAL: &str = "AVAILABLE_STORAGE_BUFFER_BINDINGS=8 AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3 \
    AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6 MAX_DIRECTIONAL_LIGHTS=10 MAX_CASCADES_PER_LIGHT=4 \
    MAX_RECT_LIGHTS=8";

/// The sets of switches the test links: the variants that `402dxn` draws
/// (a lit room, see-through surfaces, a glow, a wound cap, a rock wall and
/// particles), then one set for each other family of hard switches that the
/// game widens, and Classic lighting. Each is written as the switches it
/// adds to `ROOM` and those it takes away from it. A switch with a value
/// is written `NAME=value`.
const SETS: &[(&str, &str, &str)] = &[
    ("lit room", "", ""),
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
    ("rock wall", "GROUND_LAYERS ROCK_WALL VERTEX_TANGENTS", ""),
    (
        "particles",
        "PARTICLE_SURFACE SRC_ALPHA_BLEND",
        "FITTED_LIGHTS TILED_LIGHTS HAS_DIR_LIGHTMAP_TEX HAS_LIGHTMAP_TEX HAS_PBR_RM_TEX \
         PLAIN_UNLIT_SURFACE ROOM_SURFACE SHADOWED_SURFACE",
    ),
    (
        "material maps with a height map",
        "MATERIAL_MAPS VERTEX_TANGENTS HAS_HEIGHT_MAP HAS_EMISSIVE_MAP HAS_PACKED_HEIGHT \
         HAS_PAINT_COAT",
        "",
    ),
    (
        "modern water",
        "WATER_SURFACE MODERN_WATER VIEW_TRANSMISSION_TEXTURE",
        "",
    ),
    ("weather", "MATERIAL_WEATHER WET_SURFACE", ""),
    ("ray queries", "RAY_QUERIES", ""),
    ("two-sided", "TWO_SIDED NEAR_CUT", ""),
    ("alpha to coverage", "ALPHA_TO_COVERAGE", ""),
    (
        "occluded",
        "SCREEN_SPACE_AMBIENT_OCCLUSION OCCLUDED AO_LIGHTMAP_PERMILLE=600 \
         AO_CONTACT_PERMILLE=400",
        "",
    ),
    (
        "classic lighting",
        "",
        "ENHANCED_LIGHTING HAS_DIR_LIGHTMAP_TEX HAS_PBR_RM_TEX",
    ),
];

/// Two spare switches, as `lookdev.toml` may name them.
const SPARE: [&str; 2] = ["LOOKDEV_SPARE_A", "LOOKDEV_SPARE_B"];

/// What this test checks, for each set of switches in `SETS`:
///
/// - The variant links without the rewrite, as a players' build links it,
///   and naga validates its text as wgpu does. This proves the test's own
///   setup, so that a failure below is the rewrite's.
/// - The same variant, with `LOOKDEV` and two spare switches, links through
///   the look-dev rewrite (`shader_lookdev`), with its soft switches tested
///   at run time and the numbers of every function of the main shader read
///   from the table. Its text reads the table and a soft switch's bit, and
///   naga validates it.
///
/// The modules are linked with Bevy's own shader modules, read from the
/// packages cargo builds the workspace with. No stock scene of the game
/// draws a height map, a packed height, an emissive map, a paint coat or a
/// wound cap, so this test is the only check of those variants. It draws
/// no picture: that a wide variant draws what the specialised one draws is
/// checked in the engine (docs/MAIN-SHADER.md, "Wide variants").
///
/// Proposed 2026-12-16, awaiting approval.
#[test]
fn every_soft_switch_becomes_a_run_time_test() {
    let shaders = Shaders::read();
    let mut failed = Vec::new();
    for (name, add, take) in SETS {
        let take: Vec<&str> = take.split_whitespace().collect();
        let players: Vec<&str> = ROOM
            .split_whitespace()
            .chain(add.split_whitespace())
            .filter(|switch| !take.contains(switch))
            .collect();
        if let Err(why) = shaders.link(None, &players) {
            panic!(
                "the players' variant \"{name}\" does not validate, so the test's setup is wrong:\n{why}"
            );
        }
        let wide: Vec<&str> = players
            .iter()
            .copied()
            .chain(SPARE)
            .chain([main_shader::LOOKDEV])
            .collect();
        if let Err(why) = shaders.link(Some(&shaders.rewriter), &wide) {
            failed.push(format!("{name}:\n{why}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// The switches `text` names (`NAME` or `NAME=value`).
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

/// The main shader's files and Bevy's shader modules, with a rewrite that
/// has every function of the main shader armed.
struct Shaders {
    files: Vec<(String, String)>,
    rewriter: Arc<Rewriter>,
}

impl Shaders {
    fn read() -> Self {
        let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../game/src");
        let mut files = Vec::new();
        // kjk's shaders that the main shader imports, by the name the game
        // registers them under.
        for entry in std::fs::read_dir(&game)
            .expect("the game's sources")
            .flatten()
        {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file.ends_with(".wesl") {
                let text = std::fs::read_to_string(entry.path()).expect("a shader");
                files.push((format!("embedded://kjk/{file}"), text));
            }
        }
        for package in ["bevy_render", "bevy_pbr", "bevy_core_pipeline"] {
            let root = package_src(package);
            for path in wesl_files(&root) {
                let relative = path.strip_prefix(&root).expect("under its root");
                let text = std::fs::read_to_string(&path).expect("a Bevy shader");
                files.push((
                    format!("embedded://{package}/{}", relative.to_string_lossy()),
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

    /// Links the main shader with the switches `on`, through `rewriter`
    /// when given, and validates the linked text with naga.
    fn link(&self, rewriter: Option<&Arc<Rewriter>>, on: &[&str]) -> Result<(), String> {
        let mut cache: ShaderCache<String, ()> =
            ShaderCache::new((), |_, source, _| match source {
                ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
                ShaderCacheSource::SpirV(_) => panic!("the shaders are WESL"),
            });
        if let Some(rewriter) = rewriter {
            cache.set_source_hook(Arc::new(Hook(rewriter.clone())));
        }
        let mut root = None;
        for (index, (path, text)) in self.files.iter().enumerate() {
            let id = AssetId::Uuid {
                uuid: Uuid::from_u128(index as u128 + 1),
            };
            let mut shader = Shader::from_wesl(text.clone(), path.clone());
            if path == "embedded://kjk/odyssey.wesl" {
                root = Some(id);
            }
            shader.shader_defs = defs(GLOBAL.split_whitespace());
            cache.set_shader(id, shader);
        }
        let root = root.expect("odyssey.wesl");
        let linked = cache
            .get(0, root, &defs(on.iter().copied()))
            .map_err(|error| format!("{error}"))?;
        if rewriter.is_some() {
            // The wide variant reads its numbers from the table, and tests
            // a soft switch at run time.
            for read in ["lookdev_values[", "params.switches &"] {
                if !linked.contains(read) {
                    return Err(format!("the linked text never reads `{read}`"));
                }
            }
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
}

/// The `src` folder of the package `name` that cargo builds the workspace
/// with: its copy in `third_party`, or else its folder in cargo's registry
/// at the version that `Cargo.lock` names.
fn package_src(name: &str) -> PathBuf {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let copy = repo.join("third_party").join(name).join("src");
    if copy.is_dir() {
        return copy;
    }
    let lock = std::fs::read_to_string(repo.join("Cargo.lock")).expect("Cargo.lock");
    let version = lock
        .split("[[package]]")
        .find_map(|entry| {
            let mut lines = entry.lines().map(str::trim);
            (lines.find(|line| line.starts_with("name = "))? == format!("name = \"{name}\""))
                .then(|| {
                    lines
                        .find_map(|line| line.strip_prefix("version = "))
                        .map(|version| version.trim_matches('"').to_owned())
                })
                .flatten()
        })
        .unwrap_or_else(|| panic!("Cargo.lock names no package {name}"));
    let cargo_home = std::env::var_os("CARGO_HOME").map_or_else(
        || Path::new(&std::env::var_os("HOME").expect("a home folder")).join(".cargo"),
        PathBuf::from,
    );
    let registry = cargo_home.join("registry/src");
    std::fs::read_dir(&registry)
        .unwrap_or_else(|error| panic!("{}: {error}", registry.display()))
        .flatten()
        .map(|index| index.path().join(format!("{name}-{version}/src")))
        .find(|src| src.is_dir())
        .unwrap_or_else(|| {
            panic!(
                "{name} {version} is not unpacked in {}: `cargo fetch` unpacks every package of \
                 Cargo.lock without building it",
                registry.display()
            )
        })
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
