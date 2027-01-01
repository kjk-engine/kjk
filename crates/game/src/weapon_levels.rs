//! The smaller models of a weapon or a mask, which the game shows when it is
//! small on the screen.
//!
//! The settings file `models/<weapon>.toml` of a mod names up to two of them
//! in its table `[lod]` (`model_file::LodNames`). They hang on the nodes of
//! the full model, so the clips of the full model move them, and only their
//! meshes and textures are used. The blades, the muzzle, the place in the
//! hand and the place on the belt always come from the full model.
//!
//! Every weapon in play gets its textures from `viewer::textures`, which
//! calls `note` here. The spawner then finds the models with `of`
//! (`game_render::weapon_levels`). A weapon without a settings file has no
//! entry here, and nothing about it changes. A mask that hangs on a head
//! (`viewer::hang_headgear`) works in the same way.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use asset_odyssey::model::{MADE, ModelIr};
use bevy::log::warn;
use vfs::resolver::Resolver;

use crate::remade::Kept;

/// The smaller models of each weapon by its lowercase name, the larger one
/// first. The last load of a weapon decides, because the next game or the
/// next set of mods may have other models under the same name.
static SMALLER: Mutex<BTreeMap<String, Arc<[ModelIr]>>> = Mutex::new(BTreeMap::new());

/// The same for the masks whose band was moved to a head (`mask_fit`). Each head
/// gives such a mask another name (`MADE`), so only the last ones are kept.
static ON_HEADS: Kept<Arc<[ModelIr]>> = Kept::new(24);

/// How far apart the same node of two models may be, in metres.
const SAME_PLACE: f32 = 1e-4;

/// Whether the model `name` is one that can have smaller models here: a weapon
/// or a mask. The items of both games name their masks `i_mask_` and a number.
fn can_have_smaller(name: &str) -> bool {
    let is_mask = (name.get(..7)).is_some_and(|start| start.eq_ignore_ascii_case("i_mask_"));
    is_mask || crate::surface::is_weapon_model(name)
}

/// Reads the smaller models of the weapon `ir` and keeps them for `of`.
/// Returns the textures that only they use. Any other model has none.
pub(crate) fn note(resolver: &Resolver, ir: &ModelIr) -> Vec<String> {
    if !can_have_smaller(&ir.name) {
        return Vec::new();
    }
    let own: BTreeSet<&str> = textures(ir).collect();
    let others = |smaller: &[ModelIr]| -> Vec<String> {
        let others: BTreeSet<&str> = (smaller.iter().flat_map(textures))
            .filter(|name| !own.contains(name))
            .collect();
        others.into_iter().map(str::to_string).collect()
    };
    let name = ir.name.to_ascii_lowercase();
    if name.contains(MADE) {
        let smaller = ON_HEADS.get(name, || Ok(read(resolver, ir).into()));
        return smaller.map_or(Vec::new(), |smaller| others(&smaller));
    }
    let smaller = read(resolver, ir);
    let others = others(&smaller);
    let mut all = SMALLER.lock().unwrap_or_else(PoisonError::into_inner);
    match smaller.is_empty() {
        true => all.remove(&name),
        false => all.insert(name, smaller.into()),
    };
    others
}

/// The smaller models of the weapon `ir`, the larger one first. None for a
/// model with other nodes, such as a hilt of Jedi Academy that stands in for
/// the weapon under its name.
pub fn of(ir: &ModelIr) -> Option<Arc<[ModelIr]>> {
    if !can_have_smaller(&ir.name) {
        return None;
    }
    let name = ir.name.to_ascii_lowercase();
    if name.contains(MADE) {
        let found = ON_HEADS.find(&name).filter(|found| !found.is_empty())?;
        return Some(Arc::clone(&found));
    }
    let all = SMALLER.lock().unwrap_or_else(PoisonError::into_inner);
    let found = all.get(&name)?;
    (found.iter().all(|smaller| fits(ir, smaller))).then(|| Arc::clone(found))
}

fn textures(ir: &ModelIr) -> impl Iterator<Item = &str> {
    ir.meshes.iter().filter_map(|mesh| mesh.texture.as_deref())
}

fn read(resolver: &Resolver, ir: &ModelIr) -> Vec<ModelIr> {
    let names = crate::model_file::load_lod_names(resolver, &ir.name);
    let mut found = Vec::new();
    for name in [names.lod1, names.lod2].into_iter().flatten() {
        let smaller = match crate::viewer::model_arc(resolver, &name) {
            Ok(Some(smaller)) => smaller,
            Ok(None) => {
                warn!(target: "viewer", "{}: no smaller model {name}", ir.name);
                continue;
            }
            Err(why) => {
                warn!(target: "viewer", "{}: the smaller model {name}: {why}", ir.name);
                continue;
            }
        };
        if !fits(ir, &smaller) {
            warn!(target: "viewer", "{}: the smaller model {name} has other nodes", ir.name);
            continue;
        }
        let mut smaller = without_blades(ir, (*smaller).clone());
        if !crate::mask_fit::same_shape(&ir.name, &mut smaller) {
            warn!(target: "viewer", "{}: the smaller model {name} did not get the shape of the mask", ir.name);
            continue;
        }
        found.push(smaller);
    }
    found
}

/// Whether `smaller` has the nodes of `full` in the same order and at the
/// same places. Its meshes can then hang on the nodes of `full`.
fn fits(full: &ModelIr, smaller: &ModelIr) -> bool {
    let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < SAME_PLACE);
    full.nodes.len() == smaller.nodes.len()
        && full.nodes.iter().zip(&smaller.nodes).all(|(a, b)| {
            a.name.eq_ignore_ascii_case(&b.name)
                && a.parent == b.parent
                && near(&a.translation, &b.translation)
                && near(&a.rotation, &b.rotation)
        })
}

/// `smaller` under the name of the full model, without the planes of a blade.
/// The blade of the full model is the only one that is drawn.
fn without_blades(full: &ModelIr, mut smaller: ModelIr) -> ModelIr {
    let blades: BTreeSet<String> = smaller.saber_textures().map(str::to_string).collect();
    let folded: BTreeSet<usize> = smaller.folded.iter().map(|mesh| mesh.node).collect();
    smaller.meshes.retain(|mesh| {
        !folded.contains(&mesh.node)
            && !(mesh.texture.as_ref()).is_some_and(|texture| blades.contains(texture))
    });
    smaller.folded.clear();
    smaller.name.clone_from(&full.name);
    smaller.id = asset_odyssey::model::fresh_id();
    smaller
}

/// Checks of which smaller models a weapon takes, with models made here.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let model = |name: &str, texture: &str, blade: [f32; 3]| {
        let positions = vec![[0.0, 0.0, 0.0], [0.02, 0.0, 0.0], [0.0, 0.0, 0.1]];
        let face = fmt_odyssey::mdl::Face {
            normal: [0.0, 1.0, 0.0],
            distance: 0.0,
            material: 0,
            adjacent: [u16::MAX; 3],
            vertices: [0, 1, 2],
        };
        let mesh = |texture: &str| fmt_odyssey::mdl::Mesh {
            normals: vec![[0.0, 1.0, 0.0]; 3],
            uv1: vec![[0.0; 2]; 3],
            faces: vec![face],
            indices: vec![0, 1, 2],
            positions: positions.clone(),
            ..crate::weapons::probe_mesh(texture, false)
        };
        let saber = crate::weapons::probe_mesh("w_lsabrered01", true);
        let nodes = [
            ("hilt", [0.0; 3], mesh(texture)),
            ("plane", blade, mesh("w_lsabrered01")),
            ("blade", blade, saber),
        ];
        let mut root = crate::weapons::probe_node(name, [0.0; 3], None);
        for (name, at, mesh) in nodes {
            (root.children).push(crate::weapons::probe_node(name, at, Some(mesh)));
        }
        ModelIr::from_model(&crate::weapons::probe_model(root))
    };
    const BLADE: [f32; 3] = [0.0, 0.0, 0.1];
    let mut full = model("w_probelevels", "full", BLADE);
    // The root of a graft has the name of the original.
    let mut medium = model("w_probelevels", "medium", BLADE);
    medium.name = "probelevelsm".into();
    let moved = model("w_probelevels", "medium", [0.0, 0.0, 0.11]);
    let same_nodes = fits(&full, &medium) && !fits(&full, &moved);

    let medium = without_blades(&full, medium);
    let left: Vec<String> = textures(&medium).map(str::to_string).collect();
    let one_blade = left == ["medium"] && medium.name == full.name;

    let before = of(&full).is_none();
    let keep = |models: Vec<ModelIr>| {
        let mut all = SMALLER.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert("w_probelevels".into(), models.into());
    };
    keep(vec![medium]);
    full.name = "W_ProbeLevels".into();
    let found = of(&full).map_or(0, |models| models.len());
    let stand_in = of(&model("w_probelevels", "ja", [0.0; 3])).is_none();
    let mut other = full.clone();
    other.name = "p_probelevels".into();
    let other = of(&other).is_none();
    let mut all = SMALLER.lock().unwrap_or_else(PoisonError::into_inner);
    all.remove("w_probelevels");
    vec![
        (
            "a_smaller_weapon_has_the_nodes_of_the_full_one",
            check(same_nodes, "a moved node refuses the model".into()),
        ),
        (
            "a_smaller_weapon_brings_no_second_blade",
            check(one_blade, format!("textures left {left:?}")),
        ),
        (
            "only_a_weapon_with_smaller_models_finds_them",
            check(
                before && found == 1 && stand_in && other,
                format!(
                    "before {before}, found {found}, another model under the name {stand_in}, no weapon {other}"
                ),
            ),
        ),
    ]
}
