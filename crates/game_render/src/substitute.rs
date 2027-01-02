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
//! pipelines (`warmup::show_when_compiled`). Once the main pass and prepass
//! pipelines of each of them are compiled (`PipelineWatch`), the material
//! gets back what the substitute replaced, and the mesh is drawn with its
//! own pipelines. A material whose own pipelines fail to compile keeps its
//! substitute.
//!
//! A motion proxy (`motion_proxy`) follows its mesh's material. A
//! substitute with a blended opaque surface is chosen only when its proxy's
//! pipeline is compiled too. A substitute with any other surface has no
//! proxy, and the mesh's prepass is its own. A mesh with no substitute
//! whose pipelines are compiled keeps its own material. It is then left
//! out of the prepass until its main pass can draw it (`prepass_wait`), so
//! no part of it ever shows as the fog colour.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bevy::pbr::{SpecializedMaterialPipelineCache, SpecializedPrepassMaterialPipelineCache};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::render_resource::{CachedPipelineState, CachedRenderPipelineId, PipelineCache};
use bevy::render::sync_world::MainEntity;
use bevy::render::view::{ExtractedView, ExtractedWindow, RetainedViewEntity};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::shader::ShaderCacheError;
use bevy::window::PrimaryWindow;
use kjk_game::pipelines::Compiled;

use crate::material::{OdysseyMaterial, Substitute};
use crate::warmup::own_lines;

/// Which of the stand-ins the main world asks about have all their
/// pipelines compiled, in every view that draws them, and which have a
/// pipeline that failed to compile or is stuck. The main world asks about
/// the stand-ins that compile a creature's pairs, and the render world
/// answers each frame (`report`).
#[derive(Resource, Clone, Default)]
pub(crate) struct PipelineWatch(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// Whether any stand-in is asked about. `report` does not lock
    /// `watched` in a frame when none is.
    asking: AtomicBool,
    watched: Mutex<Watched>,
}

#[derive(Default)]
struct Watched {
    asked: HashSet<Entity>,
    compiled: HashSet<Entity>,
    failed: HashSet<Entity>,
    /// Those of `failed` that were stuck, whose pipelines may still get
    /// compiled.
    stuck: HashSet<Entity>,
}

/// What became of the pipelines of a pair's stand-ins (`PipelineWatch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Some of them are still compiling, or no view draws a stand-in yet.
    Waiting,
    /// All of them are compiled, the main pass and the prepass ones.
    Compiled,
    /// One of them was stuck (`STUCK`). It may still get compiled.
    Stuck,
    /// One of them failed to compile.
    Failed,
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
        self.0
            .watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn note_asking(&self, watched: &Watched) {
        self.0
            .asking
            .store(!watched.asked.is_empty(), Ordering::Relaxed);
    }

    pub(crate) fn ask(&self, entities: &[Entity]) {
        let mut watched = self.lock();
        watched.asked.extend(entities.iter().copied());
        self.note_asking(&watched);
    }

    pub(crate) fn forget(&self, entities: &[Entity]) {
        let mut watched = self.lock();
        for entity in entities {
            watched.asked.remove(entity);
            watched.compiled.remove(entity);
            watched.failed.remove(entity);
            watched.stuck.remove(entity);
        }
        self.note_asking(&watched);
    }

    /// Forgets every stand-in, as when a session ends (`warmup::abort`).
    pub(crate) fn clear(&self) {
        let mut watched = self.lock();
        *watched = Watched::default();
        self.note_asking(&watched);
    }

    /// What became of the pipelines of all of `entities`.
    pub(crate) fn outcome(&self, entities: &[Entity]) -> Outcome {
        let watched = self.lock();
        let mut failed = entities
            .iter()
            .filter(|&entity| watched.failed.contains(entity))
            .peekable();
        if failed.peek().is_some() {
            if failed.all(|entity| watched.stuck.contains(entity)) {
                Outcome::Stuck
            } else {
                Outcome::Failed
            }
        } else if entities
            .iter()
            .all(|entity| watched.compiled.contains(entity))
        {
            Outcome::Compiled
        } else {
            Outcome::Waiting
        }
    }

    /// Marks `entity` as the render world would.
    #[cfg(feature = "probes")]
    pub(crate) fn mark_for_probe(&self, entity: Entity, outcome: Outcome) {
        let mut watched = self.lock();
        let marked = match outcome {
            Outcome::Waiting => return,
            Outcome::Compiled => &mut watched.compiled,
            Outcome::Stuck => {
                watched.stuck.insert(entity);
                &mut watched.failed
            }
            Outcome::Failed => &mut watched.failed,
        };
        marked.insert(entity);
    }
}

/// How long the stand-ins wait while no pipeline at all gets compiled,
/// outside the time the window is minimized, before a stand-in with a
/// pipeline still compiling counts as stuck. It is the time after which
/// the game counts a compiling pipeline as stuck too
/// (`pipelines::STUCK_COMPILING`). A pipeline that compiles for long while
/// others are compiled meanwhile, as on a cold driver cache, is not stuck.
const STUCK: Duration = Duration::from_secs(30);

/// Where a pipeline is on its way to being compiled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// It waits in the queue for its turn, as a pipeline of the background
    /// lane does while urgent ones start (`lanes`).
    Queued,
    /// It is being compiled, or its shader is still loading.
    Compiling,
    Ready,
    /// It failed to compile.
    Failed,
}

/// The stage of a pipeline in `state`. Bevy tries a pipeline whose shader
/// is not loaded yet again, and so does kjk one whose link an edit
/// overtook, so those errors count as compiling.
fn stage(state: &CachedPipelineState) -> Stage {
    match state {
        CachedPipelineState::Queued => Stage::Queued,
        CachedPipelineState::Creating(_)
        | CachedPipelineState::Err(
            ShaderCacheError::ShaderNotLoaded(_)
            | ShaderCacheError::ShaderImportNotYetAvailable
            | ShaderCacheError::LinkOvertaken,
        ) => Stage::Compiling,
        CachedPipelineState::Ok(_) => Stage::Ready,
        CachedPipelineState::Err(_) => Stage::Failed,
    }
}

/// Where a stand-in is, from the stages of its pipelines in every view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Progress {
    /// No view draws it, so nothing is known of its pipelines. The main
    /// menu's pre-warm leaves such stand-ins behind for the first scene.
    Unseen,
    /// One of its pipelines is compiling.
    Compiling,
    /// Its pipelines that are not ready wait in the queue for their turn.
    Queued,
    Ready,
    Failed,
}

fn progress(stages: impl IntoIterator<Item = Stage>) -> Progress {
    let (mut any, mut compiling, mut queued) = (false, false, false);
    for stage in stages {
        any = true;
        match stage {
            Stage::Failed => return Progress::Failed,
            Stage::Compiling => compiling = true,
            Stage::Queued => queued = true,
            Stage::Ready => {}
        }
    }
    if !any {
        Progress::Unseen
    } else if compiling {
        Progress::Compiling
    } else if queued {
        Progress::Queued
    } else {
        Progress::Ready
    }
}

/// The main pass and prepass pipelines that `views` draw `entity` with. A
/// motion proxy's main pass draws nothing, and its prepass pipeline is the
/// one that writes its depth and motion (`OdysseyMaterial::motion_only`),
/// so both count. A blended surface has no prepass pipeline.
fn pipelines_of<'a>(
    entity: MainEntity,
    views: &'a [RetainedViewEntity],
    (main, prepass): (
        Option<&'a SpecializedMaterialPipelineCache>,
        Option<&'a SpecializedPrepassMaterialPipelineCache>,
    ),
) -> impl Iterator<Item = CachedRenderPipelineId> + 'a {
    views.iter().flat_map(move |view| {
        let main = main.and_then(|main| main.get(view)?.get(&entity).copied());
        let prepass =
            prepass.and_then(|prepass| prepass.get(view)?.get(&entity).map(|&(_, id, _)| id));
        main.into_iter().chain(prepass)
    })
}

/// The time the stand-ins have waited while no pipeline got compiled
/// (`STUCK`), and what tells that one did: the count of compiled urgent
/// pipelines (`Compiled::ready`), and the stand-ins' pipelines not ready
/// the frame before.
#[derive(Default)]
struct Stall {
    waited: Duration,
    last: Option<Instant>,
    ready: usize,
    pending: HashSet<CachedRenderPipelineId>,
}

impl Stall {
    /// Adds `elapsed` to the time waited, unless the window is minimized,
    /// or starts it again when a pipeline got compiled (`compiled`) or no
    /// view waits for one. Returns whether the stand-ins have waited `STUCK`
    /// or longer.
    fn wait(&mut self, elapsed: Duration, compiled: bool, minimized: bool) -> bool {
        if compiled || self.pending.is_empty() {
            self.waited = Duration::ZERO;
        } else if !minimized {
            self.waited += elapsed;
        }
        self.waited >= STUCK
    }
}

impl Watched {
    /// Marks each stand-in asked about whose pipelines (`pipelines`) are
    /// all compiled, and each with a pipeline that failed. A stand-in with
    /// a pipeline still compiling counts as failed when the stand-ins are
    /// `stuck`. Returns the stand-ins' pipelines not ready yet.
    fn answer<I: Iterator<Item = CachedRenderPipelineId>>(
        &mut self,
        pipelines: impl Fn(MainEntity) -> I,
        stage_of: impl Fn(CachedRenderPipelineId) -> Stage,
        stuck: bool,
    ) -> HashSet<CachedRenderPipelineId> {
        let Watched {
            asked,
            compiled,
            failed,
            stuck: given_up,
        } = self;
        let mut pending = HashSet::new();
        for &entity in asked.iter() {
            if compiled.contains(&entity) || failed.contains(&entity) {
                continue;
            }
            let ids: Vec<CachedRenderPipelineId> = pipelines(MainEntity::from(entity)).collect();
            let stages: Vec<Stage> = ids.iter().map(|&id| stage_of(id)).collect();
            match progress(stages.iter().copied()) {
                Progress::Ready => {
                    compiled.insert(entity);
                }
                Progress::Failed => {
                    warn!(
                        target: "pipelines",
                        "a stand-in's pipeline failed to compile, so its pair does not count as compiled"
                    );
                    failed.insert(entity);
                }
                Progress::Compiling if stuck => {
                    warn!(
                        target: "pipelines",
                        "a stand-in's pipeline is stuck, so its pair does not count as compiled"
                    );
                    failed.insert(entity);
                    given_up.insert(entity);
                }
                Progress::Unseen => {}
                Progress::Compiling | Progress::Queued => pending.extend(
                    ids.iter()
                        .zip(&stages)
                        .filter(|&(_, &stage)| stage != Stage::Ready)
                        .map(|(&id, _)| id),
                ),
            }
        }
        pending
    }
}

/// Marks each stand-in asked about whose main pass and prepass pipelines
/// are compiled in every view that has one for it, and each with a
/// pipeline that failed or is stuck (`STUCK`). A stand-in no view has a
/// pipeline for yet is not marked.
#[allow(clippy::type_complexity)]
fn report(
    watch: Res<PipelineWatch>,
    views: Query<&ExtractedView>,
    (main, prepass): (
        Option<Res<SpecializedMaterialPipelineCache>>,
        Option<Res<SpecializedPrepassMaterialPipelineCache>>,
    ),
    (cache, compiled): (Res<PipelineCache>, Option<Res<Compiled>>),
    windows: Query<&ExtractedWindow, With<PrimaryWindow>>,
    (mut stall, mut retained): (Local<Stall>, Local<Vec<RetainedViewEntity>>),
) {
    let now = Instant::now();
    let elapsed = stall
        .last
        .replace(now)
        .map_or(Duration::ZERO, |then| now - then);
    if !watch.0.asking.load(Ordering::Relaxed) {
        stall.waited = Duration::ZERO;
        stall.pending.clear();
        return;
    }
    let ready = compiled.as_deref().map_or(0, Compiled::ready);
    let got_compiled = ready != stall.ready
        || stall
            .pending
            .iter()
            .any(|&id| stage(cache.get_render_pipeline_state(id)) == Stage::Ready);
    stall.ready = ready;
    let minimized = windows
        .iter()
        .any(|window| window.physical_width == 0 || window.physical_height == 0);
    let stuck = stall.wait(elapsed, got_compiled, minimized);
    retained.clear();
    retained.extend(views.iter().map(|view| view.retained_view_entity));
    let caches = (main.as_deref(), prepass.as_deref());
    let mut watched = watch.lock();
    stall.pending = watched.answer(
        |entity| pipelines_of(entity, &retained, caches),
        |id| stage(cache.get_render_pipeline_state(id)),
        stuck,
    );
    if stuck {
        stall.waited = Duration::ZERO;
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

/// A material drawn as a substitute: the material's own pairs it waits
/// for, and since when. The material keeps what the substitute replaced
/// (`OdysseyMaterial::substitute`).
struct Substituted {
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
        materials.get_mut(id)?.substitute(chosen);
        self.0.insert(
            id,
            Substituted {
                lines,
                since: Instant::now(),
            },
        );
        Some(chosen)
    }

    /// Gives each material drawn as a substitute back what the substitute
    /// replaced, once its own pairs are compiled (`warm`). A material that
    /// is gone is forgotten. So is a material that another system has made
    /// anew meanwhile, such as the switch between Classic and Enhanced
    /// lighting, or that has its own look back already, such as from a
    /// fade (`OdysseyMaterial::show_look`). It keeps what that system gave
    /// it.
    pub(crate) fn put_back(
        &mut self,
        materials: &mut Assets<OdysseyMaterial>,
        warm: impl Fn(&str) -> bool,
    ) {
        self.0.retain(|&id, substituted| {
            if !materials
                .get(id)
                .is_some_and(OdysseyMaterial::is_substituted)
            {
                return false;
            }
            if !substituted.lines.iter().all(|line| warm(line)) {
                return true;
            }
            if let Some(mut material) = materials.get_mut(id) {
                material.put_back();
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

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Forgets every material drawn as a substitute, as when a session ends
    /// (`warmup::abort`). The session's materials go with its scene.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

/// The pair line of a head like Mira's in TSL: a skinned, culled, blended
/// opaque surface that tests its alpha, with a roughness and metalness map,
/// lit by the area's lights and shadowed.
#[cfg(feature = "probes")]
const HEAD: &str = "odyssey opaque_alpha 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints";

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

/// The material of a head like Mira's (`HEAD`), and the plain cut-out
/// substitute it is drawn with in the probes below.
#[cfg(feature = "probes")]
fn probe_head(line: &str) -> Result<(OdysseyMaterial, Substitute), String> {
    let (spec, _) =
        crate::warmup::parse_odyssey_pair(line).ok_or("the head's line does not read")?;
    let cutout = Substitute {
        surface: kjk_game::surface::Surface::Cutout,
        culled: true,
        plain: true,
        dry: false,
    };
    Ok((OdysseyMaterial::warmup_stand_in(spec), cutout))
}

/// A head drawn as a substitute is not drawn anew by its clip's keyed
/// alpha while its own look is the one the clip wants. A fade that does
/// change the look gives the head its own look back first, so that the
/// substitute is not put back over the fade later.
#[cfg(feature = "probes")]
pub(crate) fn keyed_look_probe() -> Result<String, String> {
    let (mut head, cutout) = probe_head(HEAD)?;
    let looks = head.keyed_looks().ok_or("the head has no keyed looks")?;
    head.substitute(cutout);
    if head.wants_look(&looks, true) {
        return Err("the keyed alpha at 1 draws the substituted head anew".into());
    }
    if !head.wants_look(&looks, false) {
        return Err("a fade does not change the substituted head's look".into());
    }
    head.show_look(&looks, false);
    if head.is_substituted() || head.surface != kjk_game::surface::Surface::Blend {
        return Err("a fade left the head drawn as its substitute".into());
    }
    Ok("the substitute stays while the look is the head's own, and a fade ends it".into())
}

/// A head drawn as a substitute that is then drawn from both sides keeps
/// both sides once the substitute is put back.
#[cfg(feature = "probes")]
pub(crate) fn both_sides_probe() -> Result<String, String> {
    let (mut head, cutout) = probe_head(HEAD)?;
    head.substitute(cutout);
    head.draw_both_sides();
    head.put_back();
    if head.culled || !head.sided {
        return Err("putting back the substitute culled the two-sided head again".into());
    }
    Ok("the head is still drawn from both sides after its substitute".into())
}

/// A lasting copy of a head drawn as a substitute, such as the copy a
/// fading creature or a cut body takes, has the head's own look.
#[cfg(feature = "probes")]
pub(crate) fn copy_probe() -> Result<String, String> {
    use kjk_game::view_material::ViewMaterial;

    let (own, cutout) = probe_head(HEAD)?;
    let mut head = own.clone();
    head.substitute(cutout);
    let faded = head.fadeable();
    if faded.is_substituted()
        || faded.warmup_spec() != own.fadeable().warmup_spec()
        || faded.pbr_rm != own.pbr_rm
    {
        return Err("the fading copy of a substituted head is not its own look".into());
    }
    if head.own_look().warmup_spec() != own.warmup_spec() {
        return Err("the own look of a substituted head is not the head's".into());
    }
    Ok("a copy of a substituted head has the head's own look".into())
}

/// A material that another system makes anew while it is drawn as a
/// substitute, as the switch between Classic and Enhanced lighting does,
/// keeps what that system gave it. The substitute is forgotten at once,
/// also while its own pairs are not compiled yet.
#[cfg(feature = "probes")]
pub(crate) fn made_anew_probe() -> Result<String, String> {
    let (head, _) = probe_head(HEAD)?;
    let shape = crate::warmup::parse_odyssey_pair(HEAD)
        .map(|(_, shape)| shape.join(" "))
        .ok_or("the head's line does not read")?;
    let mut assets = Assets::<OdysseyMaterial>::default();
    let handle = assets.add(head.clone());
    let mut substitutes = Substitutes::default();
    let drawn = substitutes.draw(
        &mut assets,
        handle.id(),
        (std::slice::from_ref(&shape), own_lines(&head, &shape)),
        |_| true,
    );
    if drawn.is_none() {
        return Err("no substitute was drawn".into());
    }
    let anew = head.clone().as_surface(kjk_game::surface::Surface::Opaque);
    if let Some(mut material) = assets.get_mut(&handle) {
        *material = anew.clone();
    }
    substitutes.put_back(&mut assets, |_| false);
    let surface = assets.get(&handle).map(|material| material.surface);
    if surface != Some(anew.surface) {
        return Err(format!(
            "the material made anew is drawn as {surface:?}, not as it was made"
        ));
    }
    if !substitutes.0.is_empty() {
        return Err("the substitute of the material made anew is still remembered".into());
    }
    Ok("the material made anew keeps its new look, and its substitute is forgotten".into())
}

/// A plain substitute of a creature's surface that rain wets through its
/// roughness and metalness map is dry, as a creature without that map is.
/// The warm-up's creature pairs are dry (`warmup::creature_basis`), so the
/// substitute can be one of them.
#[cfg(feature = "probes")]
pub(crate) fn wet_plain_probe() -> Result<String, String> {
    const WET_HEAD: &str = "odyssey opaque_alpha 1 0 0 0 0 0 0 0 0 0 0 1 1 0 0 0 1 1 1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 triangles skinned position,normal,uv0,uv1,colour,weights,joints";
    let (head, cutout) = probe_head(WET_HEAD)?;
    if !head.warmup_spec().wet {
        return Err("the wet head's stand-in is not wet".into());
    }
    let plain = head.substituted(Substitute {
        surface: head.surface,
        ..cutout
    });
    let spec = plain.warmup_spec();
    if !spec.weather || spec.wet || spec.has_pbr_rm {
        return Err(format!(
            "the plain substitute has weather {}, wet {}, a roughness map {}",
            spec.weather, spec.wet, spec.has_pbr_rm
        ));
    }
    Ok("the plain substitute of a wet head keeps the weather and is dry".into())
}

/// A stand-in counts as compiled only once its prepass pipeline is
/// compiled too, as a motion proxy's must be, whose main pass draws
/// nothing (`pipelines_of`). A blended stand-in has no prepass pipeline. A
/// stand-in with a pipeline that failed counts as failed, and one whose
/// shader is still loading waits. The stand-ins count as stuck only after
/// 30 seconds without any pipeline compiled. The time the window is
/// minimized does not count, and neither does the time no view draws them.
#[cfg(feature = "probes")]
pub(crate) fn watch_probe() -> Result<String, String> {
    use bevy::pbr::{
        SpecializedMaterialViewPipelineCache, SpecializedPrepassMaterialViewPipelineCache,
    };
    use bevy::render::render_phase::DrawFunctionId;

    let entity = |n: u32| Entity::from_raw_u32(n).ok_or(format!("entity {n}"));
    let [proxy, body, camera] = [entity(1)?, entity(2)?, entity(3)?];
    let id = CachedRenderPipelineId::new;
    let view = RetainedViewEntity::new(MainEntity::from(camera), None, 0);
    let mut main = SpecializedMaterialPipelineCache::default();
    let mut main_view = SpecializedMaterialViewPipelineCache::default();
    main_view.insert(MainEntity::from(proxy), id(1));
    main_view.insert(MainEntity::from(body), id(3));
    main.insert(view, main_view);
    let mut prepass = SpecializedPrepassMaterialPipelineCache::default();
    let mut prepass_view = SpecializedPrepassMaterialViewPipelineCache::default();
    prepass_view.insert(
        MainEntity::from(proxy),
        (Default::default(), id(2), DrawFunctionId(0)),
    );
    prepass.insert(view, prepass_view);
    let views = [view];
    let caches = (Some(&main), Some(&prepass));
    let answer = |watched: &mut Watched, stages: &HashMap<CachedRenderPipelineId, Stage>| {
        watched.answer(
            |entity| pipelines_of(entity, &views, caches),
            |pipeline| stages.get(&pipeline).copied().unwrap_or(Stage::Queued),
            false,
        )
    };
    let mut watched = Watched::default();
    watched.asked.extend([proxy, body]);
    let mut stages: HashMap<CachedRenderPipelineId, Stage> = [
        (id(1), Stage::Ready),
        (id(2), Stage::Compiling),
        (id(3), Stage::Ready),
    ]
    .into_iter()
    .collect();
    let pending = answer(&mut watched, &stages);
    if watched.compiled.contains(&proxy) || !watched.compiled.contains(&body) {
        return Err(
            "the motion proxy counts as compiled while its prepass pipeline compiles, or the blended body does not count".into(),
        );
    }
    if !pending.contains(&id(2)) {
        return Err("the proxy's prepass pipeline is not among the pipelines waited for".into());
    }
    let loading = [
        ShaderCacheError::LinkOvertaken,
        ShaderCacheError::ShaderImportNotYetAvailable,
    ];
    if loading
        .into_iter()
        .any(|error| stage(&CachedPipelineState::Err(error)) != Stage::Compiling)
        || stage(&CachedPipelineState::Queued) != Stage::Queued
    {
        return Err("a pipeline tried again or queued has the wrong stage".into());
    }
    let refused = CachedPipelineState::Err(ShaderCacheError::CreatePipeline("refused".into()));
    stages.insert(id(2), stage(&refused));
    answer(&mut watched, &stages);
    if !watched.failed.contains(&proxy) || watched.compiled.contains(&proxy) {
        return Err(
            "the proxy whose prepass pipeline the driver refused does not count as failed".into(),
        );
    }
    // The camera goes, as the main menu's pre-warm's does, and comes back.
    let mut unseen = Watched::default();
    unseen.asked.insert(proxy);
    stages.insert(id(2), Stage::Compiling);
    let mut look = |views: &[RetainedViewEntity], stuck: bool| {
        let pending = unseen.answer(
            |entity| pipelines_of(entity, views, caches),
            |pipeline| stages.get(&pipeline).copied().unwrap_or(Stage::Queued),
            stuck,
        );
        (unseen.failed.contains(&proxy), pending)
    };
    let (failed, pending) = look(&[], true);
    if failed || !pending.is_empty() {
        return Err("a stand-in that no view draws counts as stuck".into());
    }
    if !look(&views, true).0 {
        return Err("a stand-in that a view draws does not count as stuck".into());
    }
    let second = Duration::from_secs;
    let mut stall = Stall::default();
    if stall.wait(second(60), false, false) || stall.waited > Duration::ZERO {
        return Err("the time counts while no view waits for a pipeline".into());
    }
    stall.pending.insert(id(2));
    let waits = [
        (
            "a minute minimized",
            stall.wait(second(60), false, true),
            false,
        ),
        ("20 seconds", stall.wait(second(20), false, false), false),
        (
            "20 seconds with a pipeline compiled",
            stall.wait(second(20), true, false),
            false,
        ),
        (
            "31 seconds more",
            stall.wait(second(31), false, false),
            true,
        ),
    ];
    for (what, stuck, want) in waits {
        if stuck != want {
            return Err(format!("after {what}, stuck is {stuck}, not {want}"));
        }
    }
    Ok("the proxy waits for its prepass pipeline and fails with it, the blended body counts as compiled, and the stand-ins are stuck only after 30 seconds without a pipeline compiled".into())
}
