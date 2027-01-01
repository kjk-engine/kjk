//! The places of the bones at rest. The points of a garment are tied to the
//! places that the bones have in the garment's own file. A bone at another
//! place on the dressed body takes its points along, as the bone `neck_g` once
//! did with the collars of the woman.

use character_gen::dressing::{REST_LIMIT, bones_in_use, rest_apart};
use serde_json::{Map, Value, json};

use super::Shop;
use crate::remade::{Remade, is_garment};

/// The endings of the names of the three detail levels.
const LEVELS: [&str; 3] = ["", "_lod1", "_lod2"];

/// Compares each bone that a garment uses with the same bone in the file of
/// the garment, at every detail level. Returns the facts and the faults. The
/// person must not have moved sliders.
pub(super) fn check(
    shop: &Shop,
    body: &Remade,
) -> Result<(Map<String, Value>, Vec<String>), String> {
    let (mut facts, mut wrong) = (Map::new(), Vec::new());
    for worn in &body.worn {
        let info = &worn.garment.file.info;
        for (level, (dressed, ending)) in body.levels.iter().zip(LEVELS).enumerate() {
            let name = format!("{}{ending}", info.model);
            let file = crate::viewer::model(shop.resolver, &name)?
                .ok_or_else(|| format!("the model {name} was not found"))?;
            let mut bones: Vec<usize> = (file.meshes.iter())
                .filter(|mesh| is_garment(&file.nodes[mesh.node].name))
                .flat_map(|mesh| bones_in_use(&file, mesh))
                .collect();
            bones.sort_unstable();
            bones.dedup();
            if bones.is_empty() {
                wrong.push(format!("no bone holds the garment {name}"));
            }
            let mut most = (0.0, "");
            for &bone in &bones {
                let own = &file.nodes[bone];
                // The place of a helper joint comes from the bones that it
                // follows, and `joints` checks it.
                if (info.joints.iter()).any(|joint| joint.node.eq_ignore_ascii_case(&own.name)) {
                    continue;
                }
                let Some(at) = dressed.ir.node_index(&own.name) else {
                    wrong.push(format!("the body has no bone {} for {name}", own.name));
                    continue;
                };
                let apart = rest_apart(&own.world, &dressed.ir.nodes[at].world);
                if apart > REST_LIMIT {
                    wrong.push(format!(
                        "the bone {} rests {:.2} mm away from its place in {name}",
                        own.name,
                        apart * 1e3
                    ));
                }
                if apart > most.0 {
                    most = (apart, own.name.as_str());
                }
            }
            let own = json!({
                "bones": bones.len(),
                "farthest": most.1,
                "off mm": (f64::from(most.0) * 1e6).round() / 1e3,
            });
            facts.insert(format!("{} level {level}", info.name), own);
        }
    }
    Ok((facts, wrong))
}
