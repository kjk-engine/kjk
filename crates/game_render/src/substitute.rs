//! A creature made in play is drawn at once, even when some of its meshes'
//! own pipelines are still compiling.
//!
//! The pipelines of the opaque pass's surfaces trace rays under Enhanced
//! lighting. On a cold driver cache one of them took 14 seconds on a
//! player's NVIDIA card and 19 seconds on an NVIDIA L4 (issue 1287). A
//! creature that waited out of sight for them stood in a conversation as an
//! empty spot for that long, and an enemy would fight unseen.
//!
//! So a creature waits out of sight for at most 150 milliseconds
//! (`warmup::GRACE`). A mesh whose own pipelines are still compiling then is
//! drawn with a substitute: the same material with another surface,
//! another culling, or without its texture maps or its weather, whichever
//! comes first in `OdysseyMaterial::substitutes` and has all its pipelines
//! compiled already. The mesh keeps its own texture, skin, tint and
//! lighting. A blended opaque head drawn as a cut-out surface differs from
//! its own look only at the soft edges of its eyelashes and hair.
//!
//! The material is changed in place, so every system that holds its
//! handle keeps the handle. Stand-ins meanwhile compile the material's own
//! pipelines (`warmup::show_when_compiled`). Once the main pass of each of
//! them is compiled (`PipelineWatch`), the material gets back what the
//! substitute replaced, and the mesh is drawn with its own pipelines.
//!
//! A motion proxy (`motion_proxy`) follows its mesh's material. A
//! substitute with a blended opaque surface is chosen only when its proxy's
//! pipeline is compiled too. A substitute with any other surface has no
//! proxy, and the mesh's prepass is its own. A mesh with no substitute
//! whose pipelines are compiled keeps its own material. It is then left
//! out of the prepass until its main pass can draw it (`prepass_wait`), so
//! no part of it ever shows as the fog colour.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use bevy::pbr::SpecializedMaterialPipelineCache;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::sync_world::MainEntity;
use bevy::render::view::ExtractedView;
use bevy::render::{Render, RenderApp, RenderSystems};

use crate::material::{OdysseyMaterial, Replaced, Substitute};
use crate::warmup::own_lines;

/// Which of the meshes the main world asks about have their main pass
/// pipelines compiled, in every view that draws them. The main world asks
/// about the stand-ins that compile a creature's pairs, and the render
/// world answers each frame (`report`).
#[derive(Resource, Clone, Default)]
pub(crate) struct PipelineWatch(Arc<Mutex<Watched>>);

#[derive(Default)]
struct Watched {
    asked: HashSet<Entity>,
    compiled: HashSet<Entity>,
}

impl PipelineWatch {
    /// Adds the watch to the main world and to the render world.
    pub(crate) fn add_to(app: &mut App) {
        let watch = PipelineWatch::default();
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .insert_resource(watch.clone())
                .add_systems(Render, report.in_set(RenderSystems::Queue));
        }
        app.insert_resource(watch);
    }

    fn lock(&self) -> MutexGuard<'_, Watched> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn ask(&self, entities: &[Entity]) {
        self.lock().asked.extend(entities.iter().copied());
    }

    pub(crate) fn forget(&self, entities: &[Entity]) {
        let mut watched = self.lock();
        for entity in entities {
            watched.asked.remove(entity);
            watched.compiled.remove(entity);
        }
    }

    /// Whether the main pass pipelines of all of `entities` are compiled.
    pub(crate) fn compiled(&self, entities: &[Entity]) -> bool {
        let watched = self.lock();
        entities
            .iter()
            .all(|entity| watched.compiled.contains(entity))
    }

    /// Marks `entity` compiled, as the render world would.
    #[cfg(feature = "probes")]
    pub(crate) fn mark_compiled_for_probe(&self, entity: Entity) {
        self.lock().compiled.insert(entity);
    }
}

/// Marks each mesh asked about whose main pass pipeline is compiled in
/// every view that has one for it. A mesh no view has a pipeline for yet
/// is not marked.
fn report(
    watch: Res<PipelineWatch>,
    views: Query<&ExtractedView>,
    main: Option<Res<SpecializedMaterialPipelineCache>>,
    cache: Res<PipelineCache>,
) {
    let Some(main) = main else {
        return;
    };
    let mut watched = watch.lock();
    let Watched { asked, compiled } = &mut *watched;
    for &entity in asked.iter() {
        if compiled.contains(&entity) {
            continue;
        }
        let key = MainEntity::from(entity);
        let mut pipelines = views
            .iter()
            .filter_map(|view| main.get(&view.retained_view_entity)?.get(&key).copied())
            .peekable();
        if pipelines.peek().is_some() && pipelines.all(|id| cache.get_render_pipeline(id).is_some())
        {
            compiled.insert(entity);
        }
    }
}

/// The first of `material`'s substitutes (`OdysseyMaterial::substitutes`)
/// whose pairs are all compiled (`warm`), for a mesh of each shape in
/// `shapes`.
pub(crate) fn choose(
    material: &OdysseyMaterial,
    shapes: &[String],
    warm: impl Fn(&str) -> bool,
) -> Option<Substitute> {
    material.substitutes().into_iter().find(|&substitute| {
        let drawn = material.substituted(substitute);
        shapes
            .iter()
            .all(|shape| own_lines(&drawn, shape).iter().all(|line| warm(line)))
    })
}

/// A material drawn as a substitute: what the substitute replaced, the
/// material's own pairs it waits for, and since when.
struct Substituted {
    replaced: Replaced,
    lines: Vec<String>,
    since: Instant,
}

/// The materials drawn as substitutes now, by their assets.
#[derive(Resource, Default)]
pub(crate) struct Substitutes(HashMap<AssetId<OdysseyMaterial>, Substituted>);

impl Substitutes {
    /// Draws the material `id` as its first substitute whose pairs are
    /// compiled for a mesh of each shape in `shapes` (`choose`), until its
    /// own pairs, `lines`, are compiled. Returns the substitute, or `None`
    /// when the material is drawn as one already or none is compiled.
    pub(crate) fn draw(
        &mut self,
        materials: &mut Assets<OdysseyMaterial>,
        id: AssetId<OdysseyMaterial>,
        (shapes, lines): (&[String], Vec<String>),
        warm: impl Fn(&str) -> bool,
    ) -> Option<Substitute> {
        if self.0.contains_key(&id) {
            return None;
        }
        let chosen = choose(materials.get(id)?, shapes, warm)?;
        let replaced = materials.get_mut(id)?.substitute(chosen);
        self.0.insert(
            id,
            Substituted {
                replaced,
                lines,
                since: Instant::now(),
            },
        );
        Some(chosen)
    }

    /// Gives each material drawn as a substitute back what the substitute
    /// replaced, once its own pairs are compiled (`warm`). A material that
    /// is gone is forgotten.
    pub(crate) fn put_back(
        &mut self,
        materials: &mut Assets<OdysseyMaterial>,
        warm: impl Fn(&str) -> bool,
    ) {
        self.0.retain(|&id, substituted| {
            if materials.get(id).is_none() {
                return false;
            }
            if !substituted.lines.iter().all(|line| warm(line)) {
                return true;
            }
            if let Some(mut material) = materials.get_mut(id) {
                material.put_back(substituted.replaced.clone());
            }
            info!(
                target: "pipelines",
                "a mesh made in play is drawn with its own material after {} ms with a substitute",
                substituted.since.elapsed().as_millis()
            );
            false
        });
    }

    /// The pairs the materials drawn as substitutes wait for.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = &String> {
        self.0.values().flat_map(|substituted| &substituted.lines)
    }
}

/// The pair line of a head like Mira's in TSL: a skinned, culled, blended
/// opaque surface that tests its alpha, with a roughness and metalness map,
/// lit by the area's lights and shadowed.
#[cfg(feature = "probes")]
const HEAD: &str = "odyssey opaque_alpha 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints";

/// A head like Mira's is drawn as the nearest substitute whose pairs are
/// all compiled. A blended opaque substitute counts only when its motion
/// proxy's pair is compiled too, because the proxy draws the head's depth.
/// A cut-out substitute has no proxy. With no substitute compiled, the head
/// keeps its own material. Once its own pairs are compiled, the material
/// gets back what the substitute replaced, and a fade made meanwhile stays.
#[cfg(feature = "probes")]
pub(crate) fn substitute_probe() -> Result<String, String> {
    use kjk_game::surface::Surface;

    let (spec, shape) =
        crate::warmup::parse_odyssey_pair(HEAD).ok_or("the head's line does not read")?;
    let shape = shape.join(" ");
    let shapes = [shape.clone()];
    let head = OdysseyMaterial::warmup_stand_in(spec);
    let plain = |surface: Surface| Substitute {
        surface,
        culled: true,
        plain: true,
        dry: false,
    };
    let (blended, cutout) = (plain(Surface::OpaqueAlpha), plain(Surface::Cutout));
    let lines_of = |substitute: Substitute| own_lines(&head.substituted(substitute), &shape);
    let mut warm: Vec<String> = lines_of(cutout);
    let mut seen = Vec::new();
    let mut expect = |what: &str, warm: &[String], want: Option<Substitute>| {
        let got = choose(&head, &shapes, |pair| warm.iter().any(|line| line == pair));
        seen.push(format!("{what}: {got:?}"));
        if got == want {
            Ok(())
        } else {
            Err(format!("{what}: {got:?}, should be {want:?}"))
        }
    };
    expect("nothing compiled", &[], None)?;
    expect("the cut-out pair compiled", &warm, Some(cutout))?;
    warm.push(lines_of(blended)[0].clone());
    expect(
        "the plain blended pair compiled without its proxy's",
        &warm,
        Some(cutout),
    )?;
    warm.extend(lines_of(blended));
    expect(
        "the plain blended pair and its proxy's compiled",
        &warm,
        Some(blended),
    )?;
    if head.substituted(cutout).wants_proxy() || !head.substituted(blended).wants_proxy() {
        return Err("a cut-out substitute wants a proxy, or a blended one does not".into());
    }

    let mut assets = Assets::<OdysseyMaterial>::default();
    let handle = assets.add(head.clone());
    let own = own_lines(&head, &shape);
    let mut substitutes = Substitutes::default();
    fn is_warm(warm: &[String]) -> impl Fn(&str) -> bool + '_ {
        move |pair| warm.iter().any(|line| line == pair)
    }
    let drawn = substitutes.draw(
        &mut assets,
        handle.id(),
        (&shapes, own.clone()),
        is_warm(&warm),
    );
    let spec_now = |assets: &Assets<OdysseyMaterial>| assets.get(&handle).map(|m| m.warmup_spec());
    if drawn != Some(blended) || spec_now(&assets) != Some(head.substituted(blended).warmup_spec())
    {
        return Err(format!(
            "the head is drawn as {drawn:?}, not the plain blended substitute"
        ));
    }
    if let Some(mut material) = assets.get_mut(&handle) {
        material.params.tint.w = 0.5;
    }
    substitutes.put_back(&mut assets, is_warm(&warm));
    if spec_now(&assets) == Some(head.warmup_spec()) {
        return Err("the head got its own material back before its own pairs were compiled".into());
    }
    warm.extend(own);
    substitutes.put_back(&mut assets, is_warm(&warm));
    let faded = assets.get(&handle).map(|m| m.params.tint.w);
    if spec_now(&assets) != Some(head.warmup_spec())
        || faded != Some(0.5)
        || !substitutes.0.is_empty()
    {
        return Err(format!(
            "after its own pairs were compiled the head's spec is {}, its tint's alpha {faded:?}",
            if spec_now(&assets) == Some(head.warmup_spec()) {
                "its own"
            } else {
                "not its own"
            }
        ));
    }
    seen.push("drawn as the plain blended substitute, then as itself with its fade".into());
    Ok(seen.join("; "))
}
