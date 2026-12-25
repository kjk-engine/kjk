//! The depth pass draws a solid surface without its material
//! (`game_render/src/prepass_material.rs`). `OdysseyMaterial::specialize`
//! leaves the material out unless one of four switches is on. This test links
//! the depth pass's fragment shader with every set of its switches and checks
//! that it reads the material's group exactly when one of the four is on.
//!
//! Proposed and approved 2026-12-24.

use bevy_asset::{AssetId, uuid::Uuid};
use bevy_shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal};
use std::path::{Path, PathBuf};

const MATERIAL_GROUP: u32 = 3;
const ROOT: &str = "embedded://kjk/odyssey_prepass.wesl";

/// The switches that every prepass pipeline of a room's mesh has here.
const ALWAYS: &[&str] = &[
    "PREPASS_PIPELINE",
    "PREPASS_FRAGMENT",
    "DEPTH_PREPASS",
    "NORMAL_PREPASS",
    "NORMAL_PREPASS_OR_DEFERRED_PREPASS",
    "MOTION_VECTOR_PREPASS",
    "VERTEX_NORMALS",
    "VERTEX_UVS",
    "VERTEX_UVS_A",
    "VERTEX_COLORS",
    "VERTEX_OUTPUT_INSTANCE_INDEX",
];

/// The switches with which `specialize` keeps the material
/// (`fragment_reads`).
const READING: &[&str] = &[
    "MOTION_PROXY",
    "CUT_ZERO_ALPHA",
    "TWO_SIDED",
    "COMPUTE_SHADOW_RAYS",
];

/// The switches that alone must not make the shader read the material.
const OTHERS: &[&str] = &["NEAR_CUT", "A2C_PREPASS"];

#[test]
fn the_depth_pass_reads_a_material_only_where_it_is_set() {
    let files = files();
    let root = files
        .iter()
        .position(|(path, _)| path == ROOT)
        .expect("odyssey_prepass.wesl");
    let mut cache: ShaderCache<String, ()> = ShaderCache::new((), |_, source, _| match source {
        ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
        ShaderCacheSource::SpirV(_) => panic!("the shaders are WESL"),
    });
    for (index, (path, text)) in files.iter().enumerate() {
        let mut shader = Shader::from_wesl(text.clone(), path.clone());
        shader.shader_defs = vec![
            ShaderDefVal::UInt("AVAILABLE_STORAGE_BUFFER_BINDINGS".into(), 8),
            ShaderDefVal::Bool("AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3".into(), true),
            ShaderDefVal::Bool("AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6".into(), true),
            ShaderDefVal::UInt("MAX_DIRECTIONAL_LIGHTS".into(), 10),
            ShaderDefVal::UInt("MAX_CASCADES_PER_LIGHT".into(), 4),
            ShaderDefVal::UInt("MAX_RECT_LIGHTS".into(), 8),
        ];
        cache.set_shader(id(index), shader);
    }

    let switches: Vec<&str> = READING.iter().chain(OTHERS).copied().collect();
    let mut wrong = Vec::new();
    for set in 0..1usize << switches.len() {
        let on: Vec<&str> = switches
            .iter()
            .enumerate()
            .filter(|(bit, _)| set & (1 << bit) != 0)
            .map(|(_, name)| *name)
            .collect();
        let mut defs: Vec<ShaderDefVal> = ALWAYS
            .iter()
            .chain(&on)
            .map(|name| ShaderDefVal::Bool((*name).to_owned().into(), true))
            .collect();
        defs.push(ShaderDefVal::UInt(
            "MATERIAL_BIND_GROUP".into(),
            MATERIAL_GROUP,
        ));
        defs.push(ShaderDefVal::UInt("PROXY_SOLID_PERMILLE".into(), 500));
        let linked = cache
            .get(set, id(root), &defs)
            .unwrap_or_else(|error| panic!("{on:?}: {error}"));
        let kept = on.iter().any(|name| READING.contains(name));
        let reads = reads_material(&linked);
        if reads != kept {
            wrong.push(format!(
                "{on:?}: reads it: {reads}, set for the draw: {kept}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Whether the entry point of `linked` uses a binding of the material's group.
fn reads_material(linked: &str) -> bool {
    let module = naga::front::wgsl::parse_str(linked)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(linked)));
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(linked)));
    assert_eq!(module.entry_points.len(), 1, "one fragment shader");
    let entry = info.get_entry_point(0);
    module.global_variables.iter().any(|(handle, global)| {
        global
            .binding
            .as_ref()
            .is_some_and(|binding| binding.group == MATERIAL_GROUP)
            && !entry[handle].is_empty()
    })
}

/// kjk's shaders and Bevy's, by the path that the shader cache knows them by.
fn files() -> Vec<(String, String)> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for (package, root) in [
        ("kjk", here.join("../game_render/src")),
        (
            "bevy_render",
            here.join("../../third_party/bevy_render/src"),
        ),
        ("bevy_pbr", here.join("tests/bevy_shaders/bevy_pbr")),
    ] {
        for path in wesl_files(&root) {
            let name = path
                .strip_prefix(&root)
                .expect("under its root")
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            files.push((
                format!("embedded://{package}/{name}"),
                std::fs::read_to_string(&path).expect("a shader"),
            ));
        }
    }
    files
}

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

fn id(index: usize) -> AssetId<Shader> {
    AssetId::Uuid {
        uuid: Uuid::from_u128(index as u128 + 1),
    }
}
