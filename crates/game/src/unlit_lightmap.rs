//! Runtime loading and validation of synthesized lightmaps for room meshes
//! that ship without a lightmap (`unlit_maps.txt`).
//!
//! The pure-Rust unwrapper, atlas packer, eligibility predicate, digest, and
//! manifest codec live in [`asset_odyssey::unlit_lightmap`] and are re-exported
//! here. This module reads `unlit_maps.txt` from accepted bake sources,
//! recomputes each listed room's deterministic layout, verifies its digest and
//! baked image dimensions, and prepares unwelded room meshes for the renderer.
//! Any room whose digest or texture does not match is left alone and falls
//! back to the existing unlit lighting path.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_odyssey::model::MeshIr;
use asset_odyssey::texture::TextureIr;
use bevy::log::{info, warn};

pub use asset_odyssey::unlit_lightmap::*;

use crate::area_data::AreaData;
use crate::level_data::BakeSource;
use crate::project_props::decode_baked_lightmap;
use crate::viewer::{DIR_LIGHTMAP_SUFFIX, Placed, RoomView, load_dir_lightmap};
use crate::vram_pool::TextureProvenance;

/// Synthesized unlit room lightmaps and patched room meshes loaded for one
/// area scene.
#[derive(Default)]
pub(crate) struct LoadedUnlit {
    /// Lowercase names of synthesized lightmaps inserted into `textures`.
    pub lightmaps: BTreeSet<String>,
    /// Patched drawn meshes per room model index in `LoadedScene::models`.
    pub room_meshes: BTreeMap<usize, Arc<Vec<MeshIr>>>,
}

/// Loads and verifies `unlit_maps.txt` entries from accepted bake `sources`,
/// inserting matching `.klm`/`.png` and optional `.dir.png` lightmaps into
/// `textures` and returning the corresponding patched room meshes.
///
/// When `takes_maps` is false (the area is not baked, or its bake asks for
/// surfaces with no lightmap to be dark) or no source carries a valid manifest, nothing
/// is modified and an empty [`LoadedUnlit`] is returned.
#[allow(clippy::too_many_arguments)]
pub(crate) fn load_for_scene(
    takes_maps: bool,
    sources: &[BakeSource],
    area_data: &AreaData,
    rooms: &[RoomView],
    models: &[Placed],
    existing_lightmaps: &BTreeSet<String>,
    textures: &mut BTreeMap<String, TextureIr>,
    tex_provenance: &mut BTreeMap<String, TextureProvenance>,
) -> LoadedUnlit {
    let mut loaded = LoadedUnlit::default();
    if !takes_maps || sources.is_empty() {
        return loaded;
    }

    let mut handled_rooms = BTreeSet::new();
    for source in sources.iter().rev() {
        let Some(text) = source.read_text(MANIFEST_FILE) else {
            continue;
        };
        let Some(entries) = parse_manifest(&text) else {
            warn!(
                "{}/{MANIFEST_FILE} does not read, so unlit room lightmaps in this bake are skipped",
                source.label()
            );
            continue;
        };
        for entry in entries {
            if !handled_rooms.insert(entry.room.clone()) {
                continue;
            }
            if !crate::replacement::safe_map_name(&entry.lightmap)
                || existing_lightmaps.contains(&entry.lightmap)
                || loaded.lightmaps.contains(&entry.lightmap)
                || textures
                    .keys()
                    .any(|name| name.eq_ignore_ascii_case(&entry.lightmap))
            {
                warn!(
                    "{}/{MANIFEST_FILE}: lightmap {} for room {} collides with an existing texture and is skipped",
                    source.label(),
                    entry.lightmap,
                    entry.room
                );
                continue;
            }
            let Some(model_index) = rooms
                .iter()
                .find(|room| room.name.eq_ignore_ascii_case(&entry.room))
                .and_then(|room| room.model)
            else {
                continue;
            };
            let Some(placed) = models.get(model_index) else {
                continue;
            };
            let replaced = area_data
                .has_replacements()
                .then(|| crate::replacement::draw_meshes(area_data, &placed.ir, true))
                .flatten();
            let base_meshes: &[MeshIr] = replaced
                .as_deref()
                .map_or(placed.ir.meshes.as_slice(), Vec::as_slice);

            let parts_valid = entry.parts.iter().all(|&part_idx| {
                let Some(part) = base_meshes.get(part_idx) else {
                    return false;
                };
                let diffuse = part
                    .texture
                    .as_deref()
                    .and_then(|name| {
                        textures.get(name).or_else(|| {
                            textures
                                .iter()
                                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                                .map(|(_, tex)| tex)
                        })
                    })
                    .map(DiffuseInfo::from_texture)
                    .unwrap_or(DiffuseInfo {
                        facts: None,
                        coverage: None,
                    });
                eligible_mesh(&placed.ir, part, diffuse, false)
            });
            if !parts_valid {
                warn!(
                    "{}/{MANIFEST_FILE}: room {} has changed or ineligible meshes, so it keeps its fallback lighting",
                    source.label(),
                    entry.room
                );
                continue;
            }

            let Some(layout) = lay_out_room_with_name(
                &entry.room,
                &placed.ir,
                base_meshes,
                &entry.parts,
                &entry.lightmap,
            ) else {
                continue;
            };
            if layout.manifest != entry {
                warn!(
                    "{}/{MANIFEST_FILE}: room {} digest or size does not match the game's files, so it keeps its fallback lighting",
                    source.label(),
                    entry.room
                );
                continue;
            }

            let Some(mut baked) = decode_baked_lightmap(source, &entry.lightmap, true) else {
                warn!(
                    "{}/{MANIFEST_FILE}: baked lightmap {} for room {} is missing or unreadable",
                    source.label(),
                    entry.lightmap,
                    entry.room
                );
                continue;
            };
            if baked.width != entry.width || baked.height != entry.height {
                warn!(
                    "{}/{MANIFEST_FILE}: baked lightmap {} is {}x{}, expected {}x{}, so room {} keeps its fallback lighting",
                    source.label(),
                    entry.lightmap,
                    baked.width,
                    baked.height,
                    entry.width,
                    entry.height,
                    entry.room
                );
                continue;
            }
            baked.facts.clamp = true;
            let baked = crate::scene::fit_to_gpu(&baked, Some(&entry.lightmap)).unwrap_or(baked);
            let dir_file = format!("{}.dir.png", entry.lightmap);
            if let Some(dir_ir) = load_dir_lightmap(source, &dir_file) {
                let dir_ir = crate::scene::fit_to_gpu(&dir_ir, None).unwrap_or(dir_ir);
                textures.insert(format!("{}{DIR_LIGHTMAP_SUFFIX}", entry.lightmap), dir_ir);
            }
            tex_provenance.remove(&entry.lightmap);
            textures.insert(entry.lightmap.clone(), baked);

            let mut patched = base_meshes.to_vec();
            layout.apply(&mut patched);
            loaded.lightmaps.insert(entry.lightmap);
            loaded.room_meshes.insert(model_index, Arc::new(patched));
        }
    }

    if !loaded.lightmaps.is_empty() {
        info!(
            "loaded {} synthesized unlit room lightmap(s) from {MANIFEST_FILE}",
            loaded.lightmaps.len()
        );
    }
    loaded
}
