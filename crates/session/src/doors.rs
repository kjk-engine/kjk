//! Which ways each door opens (`sim::module::Ways`, QUIRKS.md Q-0025):
//! both when its two open walkmeshes (`<model>1.dwk`, `<model>2.dwk`, in
//! its own frame) stand on opposite sides of its closed one (`<model>0`),
//! each its middle at least `SIDE_M` off it, and its model has a second
//! opening to show it (`opening2`, its own or a supermodel's). K1's and
//! TSL's door models all slide or vanish in place, both openings the same:
//! every shipped door opens one way.
//!
//! And each placeable's and door's action points (`ObjectData::use_points`):
//! the two use positions its walkmesh keeps (`<model>.pwk`, a door's closed
//! `<model>0.dwk`). And each placeable's drawn meshes, as boxes
//! (`ObjectData::drawn`). And how long each door takes to open before a
//! body can pass it (`ObjectData::open_ms`, `door_open_ms`).

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::module::{AreaIr, Kind, Source};
use fmt_odyssey::ResType;
use fmt_odyssey::bwm::Walkmesh;
use fmt_odyssey::mdl::{Model, Timing};
use sim::module::{Bulk, ModuleData, Placement, Ways};

use crate::sim_bounds::SimBoundsCtx;

/// How far off its closed doorway an open walkmesh's middle must stand to
/// open to a side (metres): a swung leaf's is half its width out.
const SIDE_M: f32 = 0.25;

/// How deep a model's supermodels are looked through for its clip.
const SUPERMODELS: usize = 4;

/// Sets the ways of `data`'s doors, placed as `area` places them (the
/// placements in its instances' order).
pub(crate) fn fill(
    source: &dyn Source,
    data: &mut ModuleData,
    area: &AreaIr,
    bounds: Option<SimBoundsCtx<'_>>,
) {
    let mut known: BTreeMap<&str, Ways> = BTreeMap::new();
    let mut points: BTreeMap<&str, Vec<[f32; 3]>> = BTreeMap::new();
    let mut door_points: BTreeMap<&str, Vec<[f32; 3]>> = BTreeMap::new();
    let mut open_ms: BTreeMap<&str, u16> = BTreeMap::new();
    let mut clips: BTreeMap<&str, Vec<(u16, u32)>> = BTreeMap::new();
    let mut drawn: BTreeMap<&str, Arc<[Bulk]>> = BTreeMap::new();
    for (placement, instance) in data.placements.iter_mut().zip(&area.instances) {
        let (Placement::Own(facts), Some(model)) = (placement, &instance.model) else {
            continue;
        };
        match instance.kind {
            Kind::Door => {
                facts.ways = *known
                    .entry(model)
                    .or_insert_with(|| ways(source, model, bounds));
                facts.use_points = door_points
                    .entry(model)
                    .or_insert_with(|| door_use_points(source, model))
                    .clone();
                facts.open_ms = *open_ms.entry(model).or_insert_with(|| match bounds {
                    Some(ctx) => {
                        ctx.door_open_ms(model, || door_open_ms(&model_clips(source, model)))
                    }
                    None => door_open_ms(&model_clips(source, model)),
                });
            }
            Kind::Placeable => {
                facts.use_points = points
                    .entry(model)
                    .or_insert_with(|| use_points(source, model))
                    .clone();
                facts.drawn = drawn
                    .entry(model)
                    .or_insert_with(|| drawn_boxes_cached(source, model, bounds))
                    .clone();
                facts.transitions = clips
                    .entry(model)
                    .or_insert_with(|| transitions_cached(source, model, bounds))
                    .clone();
            }
            _ => {}
        }
    }
}

pub(crate) fn drawn_boxes_cached(
    source: &dyn Source,
    model: &str,
    bounds: Option<SimBoundsCtx<'_>>,
) -> Arc<[Bulk]> {
    match bounds {
        Some(ctx) => ctx.drawn_boxes(model, || drawn_boxes(source, model)),
        None => drawn_boxes(source, model),
    }
}

pub(crate) fn transitions_cached(
    source: &dyn Source,
    model: &str,
    bounds: Option<SimBoundsCtx<'_>>,
) -> Vec<(u16, u32)> {
    match bounds {
        Some(ctx) => ctx.transitions(model, || transitions(source, model)),
        None => transitions(source, model),
    }
}

/// A placeable model's action points: its walkmesh's two relative use
/// positions (the header's first two), the second only when it is not the
/// origin, none when the first is (TSL's
/// `CSWSPlaceable::GetNearestActionPoint` then takes the placeable's
/// position) [verify in K1's exe].
pub(crate) fn use_points(source: &dyn Source, model: &str) -> Vec<[f32; 3]> {
    walkmesh_use_points(source, &model.to_ascii_lowercase(), ResType::PWK)
}

/// A placeable model's drawn meshes, each as the box round it at rest
/// (`ObjectData::drawn`); none for a model that does not read.
pub(crate) fn drawn_boxes(source: &dyn Source, model: &str) -> Arc<[Bulk]> {
    let model = model.to_ascii_lowercase();
    let Some(mdl) = source.read(&model, ResType::MDL) else {
        return Arc::from([]);
    };
    let mdx = source.read(&model, ResType::MDX).unwrap_or_else(Vec::new);
    let Ok(parsed) = Model::parse(&mdl, &mdx) else {
        return Arc::from([]);
    };
    asset_odyssey::model::ModelIr::from_model(&parsed)
        .rest_mesh_bounds()
        .into_iter()
        .map(Bulk::from)
        .collect()
}

/// Every clip on `model` or its supermodels, the model's own first, each
/// named in lowercase.
fn model_clips(source: &dyn Source, model: &str) -> Vec<Timing> {
    let mut clips: Vec<Timing> = Vec::new();
    let mut next = Some(model.to_ascii_lowercase());
    for _ in 0..=SUPERMODELS {
        let Some(at) = next.take() else {
            break;
        };
        let Some((supermodel, own)) = source
            .read(&at, ResType::MDL)
            .and_then(|mdl| Model::timings(&mdl).ok())
        else {
            break;
        };
        clips.extend(own.into_iter().map(|clip| Timing {
            name: clip.name.to_ascii_lowercase(),
            ..clip
        }));
        next = supermodel
            .map(|name| name.trim().to_ascii_lowercase())
            .filter(|name| !name.is_empty() && name != "null" && *name != at);
    }
    clips
}

/// How long a door takes to open before a body can pass it, in ms
/// (`ObjectData::open_ms`). `clips` are the clips of the door's model and
/// its supermodels, the model's own first. The time runs from the start of
/// the first clip named `opening1` to its first event that swaps the door's
/// walkmesh, or to the clip's end when it has no such event. A door with no
/// `opening1` clip opens at once (0).
///
/// Both games keep a door's closed walkmesh while it opens. They put in the
/// open walkmesh when the door's model sends an event named `door`, or an
/// event named `done` followed by the name of an opening or closing clip.
/// The engine sends that second event when a clip ends. Manaan's heavy
/// doors (`dor_lma01`) play a 4.1 s clip whose `door` event comes at 0.9 s,
/// so a body passes them 0.9 s after they start to open.
pub fn door_open_ms(clips: &[Timing]) -> u16 {
    let Some(opening) = clips
        .iter()
        .find(|clip| clip.name.eq_ignore_ascii_case("opening1"))
    else {
        return 0;
    };
    let seconds = opening
        .events
        .iter()
        .filter(|(_, event)| swaps_walkmesh(event))
        .map(|&(at, _)| at)
        .fold(opening.length, sim::math::fmin);
    (seconds * 1000.0).round().clamp(0.0, f32::from(u16::MAX)) as u16
}

/// Whether a model event named `event` swaps a door's walkmesh: `door`, or
/// `done` followed by the name of an opening or closing clip, in any case.
fn swaps_walkmesh(event: &str) -> bool {
    let event = event.to_ascii_lowercase();
    event == "door"
        || event
            .strip_prefix("done")
            .is_some_and(|clip| clip.starts_with("opening") || clip.starts_with("closing"))
}

/// The transition clips a placeable model has (`ObjectData::transitions`),
/// found in the model or its supermodels, each with its length in ms.
pub(crate) fn transitions(source: &dyn Source, model: &str) -> Vec<(u16, u32)> {
    let clips = model_clips(source, model);
    sim::look::TRANSITIONS
        .iter()
        .filter_map(|(animation, name)| {
            let clip = clips.iter().find(|clip| clip.name == *name)?;
            Some((*animation, (clip.length * 1000.0).round() as u32))
        })
        .collect()
}

/// A door model's action points: its closed walkmesh's (`<model>0.dwk`),
/// as above; the exes' `CSWSDoor::GetActionPoint` reads the use positions
/// of the walkmesh of the state asked for, and a use asks the closed one
/// (`CSWSCreature::GetUseRange`).
fn door_use_points(source: &dyn Source, model: &str) -> Vec<[f32; 3]> {
    walkmesh_use_points(
        source,
        &format!("{}0", model.to_ascii_lowercase()),
        ResType::DWK,
    )
}

fn walkmesh_use_points(source: &dyn Source, name: &str, kind: ResType) -> Vec<[f32; 3]> {
    let Some(walkmesh) = source
        .read(name, kind)
        .and_then(|bytes| Walkmesh::parse(&bytes).ok())
    else {
        return Vec::new();
    };
    let [first, second, ..] = walkmesh.use_positions;
    match (first == [0.0; 3], second == [0.0; 3]) {
        (true, _) => Vec::new(),
        (false, true) => vec![first],
        (false, false) => vec![first, second],
    }
}

fn ways(source: &dyn Source, model: &str, bounds: Option<SimBoundsCtx<'_>>) -> Ways {
    let walkmesh = |state: u8| {
        let bytes = source.read(&format!("{model}{state}"), ResType::DWK)?;
        Walkmesh::parse(&bytes).ok()
    };
    let middle = |walkmesh: &Walkmesh| {
        let count = walkmesh.vertices.len().max(1) as f32;
        walkmesh.vertices.iter().map(|v| v[1]).sum::<f32>() / count
    };
    let (Some(first), Some(second)) = (walkmesh(1), walkmesh(2)) else {
        return Ways::One;
    };
    let doorway = walkmesh(0).map_or(0.0, |closed| middle(&closed));
    let (first, second) = (middle(&first) - doorway, middle(&second) - doorway);
    let sides = first.abs() >= SIDE_M && second.abs() >= SIDE_M && (first > 0.0) != (second > 0.0);
    let opens_twice = || {
        let compute = || {
            model_clips(source, model)
                .iter()
                .any(|clip| clip.name == "opening2")
        };
        match bounds {
            Some(ctx) => ctx.door_opens_twice(model, compute),
            None => compute(),
        }
    };
    match sides && opens_twice() {
        false => Ways::One,
        true if first > 0.0 => Ways::FirstToFront,
        true => Ways::FirstToBack,
    }
}
