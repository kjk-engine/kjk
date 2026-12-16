//! The fight as JA draws it, over `cast`'s characters, from the presented
//! snapshots alone:
//!
//! - Bolts: a bolt in flight is drawn where it is (`Missile::at`, at the
//!   moment drawn), along its velocity, as KOTOR's executable draws its
//!   projectile: its weapon's `ammunitiontypes.2da` row's model (a Power
//!   Blast's `model1`), drawn by `blaster_view`.
//!   The sim's muzzle is JA's, by the eye (`CalcMuzzlePoint`), which on a
//!   KOTOR body is behind the gun held out: a bolt is drawn leaving the gun
//!   as drawn (its model's `bullethook`, `cast::Guns`), off its way by the
//!   difference and flying straight to its way `CONVERGE` units out, where
//!   the barrel aims (QUIRKS.md Q-0085, a fixed divergence; where it hits
//!   is the sim's).
//! - Hits: an event new to a character's ring (by sequence number) struck
//!   by a blaster (the event's weapon) plays KOTOR's blaster impact
//!   (`BOLT_HIT`, drawn by `script_fx`) and the weapon's impact sound
//!   (`impactsound0`, `weapon_sounds`) at the hit. An event names the
//!   location, not the point: the effect goes on the body's node for that
//!   location (`cast::Hitboxes`), or the chest, `SURFACE` units out toward
//!   the attacker. Hits that drew no blood (refused: an ally's stray shot)
//!   have none, nor have parried and deflected ones, powers', blasts', or
//!   unarmed and baton hits.
//! - Bolt hit records: each bolt hit is also written down as a
//!   `bolt_hits::BoltHit`, for the burns, the smoke and the flinch drawn
//!   from it. The record names the line the bolt was drawn along. That line
//!   is the trail of the shooter's recently drawn bolt that passes nearest
//!   the hit location (`bolt_hits::pick_trail`). With no such trail, the
//!   line runs from the attacker's chest to the hit. Each record also
//!   lights the spot where that line meets the body, in the colour of the
//!   gun's flash, for `HIT_LIGHT_MS`. A hit that an own bolt's impact
//!   foretold is written and lit as well, but plays no spark or sound again.
//! - Blade hits: a saber's or a melee blade's plays KOTOR's lightsaber
//!   sparks (`HIT_SPARKS`, drawn by `script_fx`) at the hit as above, and
//!   its hit sound there: a lightsaber's one of JA's three
//!   (`sound/weapons/saber/saberhit1–3`, by the hit's numbers), any other
//!   weapon's KOTOR's for what the struck wears (`weapon_sounds`). Fists',
//!   claws' and batons' hits sound so too, with no effect.
//! - Blocks: an event of a blade parried (a block by state, a clash, a
//!   thrown saber turned) plays KOTOR's parry and clash sparks
//!   (`PARRY_SPARKS`, `CLASH_SPARKS`) where it happened (the event's
//!   point); a clash marks both blades, and plays once. Its sound and the clash flare are `blade_fx`'s. A bolt
//!   turned plays KOTOR's deflection (`BOLT_DEFLECTED`) where it was
//!   turned, and the blaster's parry sound.
//! - Contact sparks (I22 C20): a joined player's own blade meeting a body
//!   as its client draws it (`play_view`, by `sim::seen_cuts`) plays
//!   KOTOR's hit sparks at once, where it met; the authority's hit, when it comes,
//!   plays none again. One that never comes leaves only the sparks: no
//!   flinch, no numbers, those wait for the snapshot.
//! - Muzzle flashes and own bolts (`shots`): each shot's muzzle flash
//!   (the row's `muzzleflash`) on the gun's muzzle as drawn, and its feat's
//!   visual there (`blaster_view::feat_row`), and its weapon's shot sound
//!   (`shotsound0`, a Power Blast's `shotsound1`) in the shooter's weapon
//!   slot, going with it; a joined player's own shots and bolts from its
//!   predictions at once, its bolts handed over to the host's copies.
//! - Death cries: a creature that falls cries its sound set's death line
//!   (`viewer::CreatureView::cry`) on its voice, where it falls (`cries`).
//! - Saber marks: the burns and glows blades leave along walls
//!   (`saber_marks`, cut by `blade_fx`).
//! - Other views' effects (`Bursts`, `Added`) are drawn with the hits.
//!   What effects spawn is settled (`Drawn::take`): their sounds asked for
//!   (`sound::Cues`), their runners' effects played, their decals laid as
//!   marks (`docs/FX-PRIMITIVES.md`); a hit's on a body lays none (JA's
//!   decals go onto the level's faces only).
//!
//! Primitives are drawn as `scene_fx` draws them, one mesh per shader.
//! Their random numbers come from the bolt or the hit and the client frame,
//! so a held shot (`anim`) repeats.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_ja::fx::{self, Rng, Spawned};
use asset_odyssey::texture::TextureIr;
use bevy::prelude::*;
use collision::{Bodies, CollisionWorld as _, Contents, Extents};
use console::DumpFacts;
use sim::combat::specials::Special;
use sim::combat::{Delivery, Event, Missile, Outcome, mind, weapons};
use sim::module::ObjectKind;
use sim::{EntityState, Instances, Kind, SimId, Snapshot};

use crate::blaster_view::{BlasterShots, BoltShown, Flash, Flashed, Pulse};
use crate::bolt_hits::{self, BoltHit, BoltHits, Trail};
use crate::cast::{self, Guns, Hitboxes};
use crate::lifecycle_view::SceneCamera;
use crate::model_fx::SprayStores;
use crate::saber_marks::{self, Cuts, DrawnLevel};
use crate::scene::{SceneContent, game_to_bevy};
use crate::scene_fx::{self, Batch, ShaderMeshes};
use crate::script_fx::{HookVisual, HookVisuals, Place};
use crate::shots::{self, Fate, Handover, OwnBolt, OwnFire, Shot};
use crate::sim_host::{PresentedSnapshot, SceneSwap, view_ms};
use crate::sound::{Cue, Cues};
use crate::viewer::EffectBlend;
use crate::viewer_ja::Files;
use crate::weapon_sounds::{Met, WeaponSounds};

const UNIT: f32 = asset_ja::UNIT;
/// JA's client frames, as the effects are timed (QUIRKS.md Q-0005).
const FRAME_MS: f32 = 1000.0 / 60.0;
/// How far out of a hit location's node its effect plays (units): about a
/// KOTOR body's half depth (tuning; JA plays it on the trace's surface).
const SURFACE: f32 = 6.0;
/// A shot's sound's gain.
const FIRE_GAIN: f32 = 1.0;
/// How far a bolt flies (units) before it is drawn on its own way rather
/// than from the gun (`Path::launch`), and how far along its way the gun is
/// aimed: about 6.5 m, the barrel then a few degrees off the view.
pub const CONVERGE: f32 = 256.0;
/// Each shot's fire sound's playback rate, and its share of `FIRE_GAIN`,
/// drawn from these (a blaster has one fire sound: the same one, unvaried,
/// wears).
const FIRE_RATE: (f32, f32) = (0.92, 1.08);
const FIRE_SHARE: (f32, f32) = (0.8, 1.0);
/// The most impact primitives kept alive; the oldest go first.
const MOST_PRIMITIVES: usize = 4096;
/// Marks laid at once (the renderer's `r_markcount`), and how long one
/// pushed out takes to fade (ms).
const MOST_MARKS: usize = 100;
const MARK_FADE_MS: f32 = 1000.0;
/// The most effects runners start for one settling (a runner that runs
/// itself stops there).
const MOST_RUNS: usize = 64;
/// How deep runners' effects are read.
const RUNNER_DEPTH: usize = 3;

/// KOTOR's sparks (`visualeffects.2da` rows, drawn by `script_fx`), as its
/// executable plays them: a blade's hit on a body `VFX_COM_SPARKS_LIGHTSABER`
/// (`v_spkb_imp`), a parry `VFX_COM_SPARKS_PARRY_METAL` (`v_parrspr_imp`)
/// and a clip's `Clash` that with `VFX_COM_SPARKS_LARGE` (`v_spkr_imp`).
/// They play where the blade met (the executable's at the struck's
/// `impact` node, the parrier's saber hook).
const HIT_SPARKS: u16 = 4004;
const PARRY_SPARKS: u16 = crate::clip_events::CONTACT_SPARKS;
const CLASH_SPARKS: u16 = 4003;
/// KOTOR's blaster impact on a body (`VFX_COM_BLASTER_IMPACT`,
/// `v_blaster_imp`) and a bolt's deflection (`VFX_COM_BLASTER_DEFLECTION`,
/// `v_blastdef_imp`), as its executable plays them.
const BOLT_HIT: u16 = 4024;
const BOLT_DEFLECTED: u16 = 4023;
/// A bolt turned by a blade flashes: a hot light at the blade, this
/// colour and strength, reaching this far (metres), gone in this long (ms).
const DEFLECT_LIGHT: Vec3 = Vec3::new(1.0, 0.75, 0.45);
const DEFLECT_STRENGTH: f32 = 1.5;
const DEFLECT_RADIUS: f32 = 5.0;
const DEFLECT_MS: f64 = 160.0;
/// A bolt's hit on a body flashes: a light at the hit in the colour of the
/// gun's flash, this strong, reaching this far (metres), gone in this long
/// (ms).
const HIT_LIGHT_STRENGTH: f32 = 1.2;
const HIT_LIGHT_RADIUS: f32 = 2.5;
const HIT_LIGHT_MS: f64 = 120.0;
/// A bolt is taken to have left with the shooter's shot nearest the time it
/// was fired, if that shot left within this long of it (ms).
const SHOT_MATCH_MS: f32 = 50.0;
/// How bright a muzzle flash lights what is near when it is not before the
/// eyes (`weapons::EyeFlash::glow` sets those).
const MUZZLE_GLOW: f32 = 0.6;
/// A lightsaber's hit on a body sounds one of these (`EV_SABER_HIT`).
const BLADE_HIT_SOUNDS: [&str; 3] = [
    "sound/weapons/saber/saberhit1.wav",
    "sound/weapons/saber/saberhit2.wav",
    "sound/weapons/saber/saberhit3.wav",
];

/// `weaponsounds.2da`'s rows (by label) for a blow whose striker's row is
/// not known: a melee weapon's blades', the rest's unarmed.
const BLADE_ROW: &str = "Blade";
const UNARMED_ROW: &str = "Unarmed";
/// How long a contact spark answers for the authority's hit it foretold
/// (ms of the view's time): past a round trip and the interpolation delay.
const CONTACT_MATCH_MS: f32 = 1000.0;
/// How long a stopped own bolt is remembered (own ms): the host's copy of
/// it, should one show after all, is not drawn.
const KEEP_ENDED_MS: f64 = 1000.0;

/// A joined player's own blade meeting a body as its client draws it (I22
/// C20): `by` cut `victim` at `point` (units).
pub struct Contact {
    pub by: SimId,
    pub victim: SimId,
    pub point: Vec3,
}

/// The contacts found since the last frame (`play_view` adds, this draws).
#[derive(Resource, Default)]
pub struct Contacts(pub Vec<Contact>);

/// An effect another view asks for: by name (one `load` was given, under
/// `effects/`), where (units), facing, at which moment (the view's ms),
/// played how many times at once.
pub struct Burst {
    pub effect: &'static str,
    pub at: Vec3,
    pub normal: Vec3,
    pub ms: f32,
    pub times: u32,
    /// Its whole axis (forward, left, up) where its roll matters (a
    /// power's, along the caster's aim); else one made from `normal`.
    pub axis: Option<[Vec3; 3]>,
}

/// The effects asked for since the last frame.
#[derive(Resource, Default)]
pub struct Bursts(pub Vec<Burst>);

/// Primitives other views made themselves since the last frame (a beam),
/// drawn with the impacts.
#[derive(Resource, Default)]
pub struct Added(pub Vec<Spawned>);

/// The fight's drawing: views that ask for effects run before it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct FightDrawn;

/// Every sound the fight asks for itself (`sound::load`; the effects' own
/// are `Setup::sounds`).
pub fn sounds() -> impl Iterator<Item = String> {
    BLADE_HIT_SOUNDS.into_iter().map(String::from)
}

/// The fight's effects, read from JA's files, with their shaders' textures
/// and blends.
pub struct Setup {
    /// The effects other views ask for by name (`Bursts`).
    named: BTreeMap<&'static str, fx::Effect>,
    /// The effects runners play, by name.
    runners: BTreeMap<String, fx::Effect>,
    textures: BTreeMap<String, TextureIr>,
    blends: BTreeMap<String, EffectBlend>,
}

impl Setup {
    /// Merges another loaded effect set (such as mod ambient effects) into this one.
    pub fn extend(&mut self, other: Setup) {
        self.named.extend(other.named);
        self.runners.extend(other.runners);
        self.textures.extend(other.textures);
        self.blends.extend(other.blends);
    }
}

/// Reads `named` for the other views' `Bursts`, with `shaders` no effect
/// names; what is missing or not
/// supported goes to the notes.
pub fn load(
    files: &Files,
    named: &[&'static str],
    shaders: &[&str],
    notes: &mut Vec<String>,
) -> Setup {
    let named: BTreeMap<&'static str, fx::Effect> = named
        .iter()
        .map(|&name| {
            let effect =
                crate::viewer_ja::effect_file(files, &format!("effects/{name}.efx"), notes);
            (name, effect)
        })
        .collect();
    // The effects runners play, read as deep as `RUNNER_DEPTH`.
    let mut runners: BTreeMap<String, fx::Effect> = BTreeMap::new();
    let mut wanted: BTreeSet<String> = named.values().flat_map(runs_of).collect();
    for _ in 0..RUNNER_DEPTH {
        for name in std::mem::take(&mut wanted) {
            if runners.contains_key(&name) {
                continue;
            }
            let effect =
                crate::viewer_ja::effect_file(files, &format!("effects/{name}.efx"), notes);
            wanted.extend(runs_of(&effect));
            runners.insert(name, effect);
        }
    }
    let mut shaders: Vec<String> = named
        .values()
        .chain(runners.values())
        .flat_map(|effect| &effect.templates)
        .flat_map(|template| &template.shaders)
        .map(String::as_str)
        .chain(shaders.iter().copied())
        .map(str::to_ascii_lowercase)
        .collect();
    shaders.sort();
    shaders.dedup();
    let (textures, missing) = crate::viewer_ja::textures(files, &shaders);
    if !missing.is_empty() {
        notes.push(format!(
            "combat effects: no texture for {}",
            missing.join(", ")
        ));
    }
    let blends = crate::viewer_ja::effect_blends(files, shaders, notes);
    Setup {
        named,
        runners,
        textures,
        blends,
    }
}

/// The effects `effect`'s runners play.
fn runs_of(effect: &fx::Effect) -> Vec<String> {
    effect
        .templates
        .iter()
        .filter(|t| t.kind == fx::Kind::Runner)
        .flat_map(|t| t.play.iter().cloned())
        .collect()
}

impl Setup {
    /// Every sound its effects may play.
    pub fn sounds(&self) -> impl Iterator<Item = &str> {
        self.named
            .values()
            .chain(self.runners.values())
            .flat_map(|effect| &effect.templates)
            .flat_map(|template| &template.sounds)
            .map(String::as_str)
    }
}

/// Its systems; a session comes in with `install`.
pub struct CombatFxPlugin;

/// A session's effects, put into `app`: their meshes are made on the next
/// frame.
pub fn install(app: &mut World, setup: Setup) {
    app.insert_resource(Pending(Some(setup)));
}

/// The effects and the meshes they are drawn into, and what the hits left.
#[derive(Resource)]
struct Drawn {
    named: BTreeMap<&'static str, fx::Effect>,
    runners: BTreeMap<String, fx::Effect>,
    /// The marks laid, oldest first, each with when it began to fade.
    marks: std::collections::VecDeque<(Spawned, Option<f32>)>,
    /// The blades' burns and glows along walls.
    saber_marks: saber_marks::Marks,
    /// The blocks played: a clash marks both blades, and plays once (by
    /// its tick and point).
    blocked: Vec<(u64, [i32; 3])>,
    /// Blocks played: a blade's, a bolt's.
    blocks_seen: [usize; 2],
    /// The contact sparks and own bolts' impacts shown, awaiting the hits
    /// they foretold: by whom, on whom, when (the view's ms).
    shown: Vec<(SimId, SimId, f32)>,
    /// A joined player's own bolts (`shots`), the host's copies that took
    /// over from them, and those of own bolts that had stopped (not drawn).
    own_bolts: Vec<OwnBolt>,
    handovers: BTreeMap<SimId, Handover>,
    hidden: BTreeSet<SimId>,
    /// The last snapshot the view had, to find the shots in the next.
    last: Option<Arc<Snapshot>>,
    /// Muzzle flashes waiting for their shot's moment (the view's ms).
    flashing: Vec<(Shot, f32)>,
    /// Deflections' lights to hand `blaster_view` this frame.
    pulses: Vec<Pulse>,
    /// Each bolt's launch (`Path::launch`), by shooter and when it was
    /// fired: taken once, when the view reaches the shot, so the arm's kick
    /// after does not shake it; kept while the bolt flies.
    launches: BTreeMap<(SimId, u64), Vec3>,
    /// Each bolt as drawn, by the key it is drawn under (`BoltShown::key`),
    /// kept for `bolt_hits::TRAIL_MS` after it was last drawn: the bolts the
    /// hits are matched to.
    trails: Trails,
    /// The shots of the last `bolt_hits::TRAIL_MS`, each with when it left
    /// the gun (the view's ms): a bolt's trail takes its shot's special.
    fired: Vec<(Shot, f32)>,
    shaders: ShaderMeshes,
    /// The hits' primitives, oldest first (the oldest go past
    /// `MOST_PRIMITIVES`).
    impacts: Vec<Spawned>,
    /// Each character's next event number, as far as the view has seen.
    seen: BTreeMap<SimId, u16>,
    /// The Classic mode's ranged exchanges' bolts whose sounds were asked
    /// for: the exchange, the bolt's place among the round's shots, and
    /// whether it is the impact sound (true) or the shot sound (false).
    seen_exchanges: BTreeSet<(u32, u8, bool)>,
    /// The scene swap the view was built for.
    generation: u32,
    /// The hits played: a blaster's, a blade's.
    hits: [usize; 2],
    contacts: Tally,
    /// Muzzle flashes played: own (predicted), others'.
    flashes: [usize; 2],
    /// Physics particles' traces through the level (`fx::Spawned::collide`):
    /// in all, the most in one frame, and the longest frame of them (ms).
    physics: (usize, usize, f64),
    /// Own bolts: drawn from the predictions, handed over to the host's
    /// copy, stopped on a body, faded unfired, stopped otherwise (a wall).
    own: [usize; 5],
}

/// The contact sparks shown, and of them those the authority's hit
/// confirmed and those none confirmed in `CONTACT_MATCH_MS`.
#[derive(Default)]
struct Tally {
    shown: usize,
    confirmed: usize,
    unconfirmed: usize,
}

/// The bolts as drawn, by the key each is drawn under (`BoltShown::key`).
type Trails = BTreeMap<(u32, u64), Trail>;

/// The setup until the first frame builds the meshes.
#[derive(Resource)]
struct Pending(Option<Setup>);

/// Tears down combat effects, despawns their persistent shader meshes, and
/// resets death-cry tracking when returning to the main menu.
pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<Pending>();
    if let Some(drawn) = world.remove_resource::<Drawn>() {
        drawn.shaders.despawn(world);
    }
    if let Some(mut r) = world.get_resource_mut::<Contacts>() {
        *r = Contacts::default();
    }
    if let Some(mut r) = world.get_resource_mut::<OwnFire>() {
        *r = OwnFire::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Bursts>() {
        *r = Bursts::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Added>() {
        *r = Added::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Cuts>() {
        *r = Cuts::default();
    }
    if let Some(mut r) = world.get_resource_mut::<BoltHits>() {
        *r = BoltHits::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Cried>() {
        *r = Cried::default();
    }
    crate::body_marks::uninstall(world);
}

impl Plugin for CombatFxPlugin {
    fn build(&self, app: &mut App) {
        // Empty until a session is installed; the blades' and shots'
        // effects read them meanwhile.
        app.init_resource::<Contacts>()
            .init_resource::<OwnFire>()
            .init_resource::<Cues>()
            .init_resource::<Bursts>()
            .init_resource::<Added>()
            .init_resource::<Cuts>()
            .init_resource::<BoltHits>()
            .init_resource::<Cried>()
            .add_systems(PreUpdate, spawn.run_if(resource_exists::<Pending>))
            .add_systems(
                PostUpdate,
                // Before the meshes' changes are sent on (`scene_fx`).
                draw.run_if(resource_exists::<Drawn>)
                    .in_set(FightDrawn)
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::asset::AssetEventSystems),
            )
            .add_systems(PostUpdate, cries.in_set(FightDrawn));
    }
}

/// The creatures alive in the last snapshot seen (in the scene swap
/// `generation`), and the death lines put in the sound bank.
#[derive(Resource, Default)]
struct Cried {
    generation: u32,
    alive: BTreeSet<SimId>,
    banked: BTreeSet<String>,
}

/// A creature alive in one snapshot and dead in the next cries its death
/// line there, on its voice, going with it.
fn cries(
    presented: Option<Res<PresentedSnapshot>>,
    swap: Option<Res<SceneSwap>>,
    scene: Option<Res<SceneContent>>,
    mut cried: ResMut<Cried>,
    mut cues: ResMut<Cues>,
    mut bank: ResMut<crate::sound::Added>,
) {
    let (Some(presented), Some(swap), Some(scene)) = (presented, swap, scene) else {
        return;
    };
    if cried.generation != swap.generation {
        cried.generation = swap.generation;
        cried.alive.clear();
    }
    for snapshot in &presented.1 {
        for entity in &snapshot.entities {
            let (Kind::Object(ObjectKind::Creature, index), Some(fighter)) =
                (entity.kind, entity.fighter)
            else {
                continue;
            };
            if fighter.alive() {
                cried.alive.insert(entity.id);
                continue;
            }
            if !cried.alive.remove(&entity.id) {
                continue;
            }
            let Some((name, clip)) = scene
                .0
                .creature_views
                .iter()
                .find(|view| view.object == index)
                .and_then(|view| view.cry.as_ref())
            else {
                continue;
            };
            let cue = format!("cry/{name}");
            if cried.banked.insert(name.clone()) {
                bank.0.push((cue.clone(), clip.clone()));
            }
            cues.0.push(Cue {
                entity: Some(entity.id),
                channel: audio::Channel::Voice,
                follows: true,
                ..Cue::at(
                    cue,
                    Vec3::from_array(entity.position) / UNIT,
                    snapshot.time_ms as f32,
                )
            });
        }
    }
}

/// A mesh and a material per shader; they outlive the scenes.
fn spawn(
    mut commands: Commands,
    mut pending: ResMut<Pending>,
    mut images: ResMut<Assets<Image>>,
    mut stores: SprayStores,
) {
    let Some(setup) = pending.0.take() else {
        return;
    };
    crate::body_marks::install(&mut commands, &setup.textures, &mut images);
    let shaders = ShaderMeshes::spawn(
        &mut commands,
        (&setup.blends, &setup.textures),
        &mut images,
        stores.assets(),
    );
    commands.insert_resource(Drawn {
        named: setup.named,
        runners: setup.runners,
        marks: std::collections::VecDeque::new(),
        saber_marks: saber_marks::Marks::default(),
        blocked: Vec::new(),
        blocks_seen: [0; 2],
        shown: Vec::new(),
        own_bolts: Vec::new(),
        handovers: BTreeMap::new(),
        hidden: BTreeSet::new(),
        last: None,
        flashing: Vec::new(),
        pulses: Vec::new(),
        launches: BTreeMap::new(),
        trails: BTreeMap::new(),
        fired: Vec::new(),
        shaders,
        impacts: Vec::new(),
        seen: BTreeMap::new(),
        seen_exchanges: BTreeSet::new(),
        generation: 0,
        hits: [0; 2],
        contacts: Tally::default(),
        flashes: [0; 2],
        physics: (0, 0, 0.0),
        own: [0; 5],
    });
    commands.remove_resource::<Pending>();
}

impl Drawn {
    /// Whether contact sparks already showed `by`'s hit on `victim` (in
    /// the last `CONTACT_MATCH_MS`); the one that did answers for it.
    fn foretold(&mut self, by: Option<SimId>, victim: SimId) -> bool {
        let found = self
            .shown
            .iter()
            .position(|&(who, whom, _)| Some(who) == by && whom == victim);
        let Some(at) = found else {
            return false;
        };
        self.shown.remove(at);
        self.contacts.confirmed += 1;
        true
    }

    /// `by`'s blow or shot on `victim` was turned: a contact or impact shown
    /// for it foretold wrong.
    fn refuted(&mut self, by: Option<SimId>, victim: SimId) {
        if let Some(at) = self
            .shown
            .iter()
            .position(|&(who, whom, _)| Some(who) == by && whom == victim)
        {
            self.shown.remove(at);
            self.contacts.unconfirmed += 1;
        }
    }

    /// Settles what effects spawned: their sounds asked for where they
    /// are (nobody's, in no slot, as the game plays an effect's), their
    /// runners' effects played in their place (settled in turn), their
    /// decals laid as marks, the rest drawn. An effect played on a body
    /// (`on_body`, a hit's) lays no decal: JA projects one onto the level's
    /// faces only, never onto a model, so the scorch a
    /// bolt's hit carries is a wall's.
    fn take(&mut self, spawned: Vec<Spawned>, cues: &mut Vec<Cue>, on_body: bool) {
        let mut queue: std::collections::VecDeque<Spawned> = spawned.into();
        let mut runs = 0;
        while let Some(spawned) = queue.pop_front() {
            match spawned.kind {
                fx::Kind::Sound => {
                    cues.push(Cue::at(spawned.shader, spawned.origin, spawned.start_ms))
                }
                fx::Kind::Runner if runs < MOST_RUNS => {
                    let Some(effect) = self.runners.get(&spawned.shader) else {
                        continue;
                    };
                    let mut rng = seed(spawned.seed as u32, spawned.start_ms as u32);
                    let axis = fx::axis(spawned.normal);
                    let at = (spawned.origin, spawned.start_ms);
                    queue.extend(fx::play(effect, at.0, axis, at.1, &mut rng, &|_, to| to));
                    runs += 1;
                }
                fx::Kind::Runner => {}
                fx::Kind::Decal if on_body => {}
                fx::Kind::Decal => self.lay(spawned),
                _ => self.impacts.push(spawned),
            }
        }
    }

    /// A mark laid; past `MOST_MARKS` the oldest begins to fade.
    fn lay(&mut self, mark: Spawned) {
        let at = mark.start_ms;
        self.marks.push_back((mark, None));
        let laid = self
            .marks
            .iter()
            .filter(|(_, fading)| fading.is_none())
            .count();
        if laid > MOST_MARKS
            && let Some(oldest) = self.marks.iter_mut().find(|(_, fading)| fading.is_none())
        {
            oldest.1 = Some(at);
        }
    }

    /// The oldest impacts go past `MOST_PRIMITIVES`.
    fn trim(&mut self) {
        let over = self.impacts.len().saturating_sub(MOST_PRIMITIVES);
        self.impacts.drain(..over);
    }
}

/// A repeatable seed from two numbers.
fn seed(a: u32, b: u32) -> Rng {
    crate::view_rng::ja_seed(a, b.wrapping_mul(0x85eb_ca6b))
}

#[allow(clippy::too_many_arguments)]
fn draw(
    presented: Res<PresentedSnapshot>,
    swap: Res<SceneSwap>,
    (hitboxes, guns, eyes): (Res<Hitboxes>, Res<Guns>, Res<crate::first_person::Eyes>),
    drawn: Option<ResMut<Drawn>>,
    (mut contacts, mut fire, mut records): (ResMut<Contacts>, ResMut<OwnFire>, ResMut<BoltHits>),
    (mut cues, mut asked, mut added, mut cuts): (
        ResMut<Cues>,
        ResMut<Bursts>,
        ResMut<Added>,
        ResMut<Cuts>,
    ),
    places: Query<&GlobalTransform>,
    cameras: Query<&GlobalTransform, SceneCamera>,
    (mut stores, room_light, mut shader_vis): (
        SprayStores,
        crate::particle_light::ParticleLight,
        Query<(
            &mut Visibility,
            &mut bevy::camera::primitives::Aabb,
            &mut crate::legacy_blend::DynamicLegacyBounds,
        )>,
    ),
    mut facts: ResMut<DumpFacts>,
    (kotor, visuals, mut blasters): (
        Option<Res<WeaponSounds>>,
        Option<ResMut<HookVisuals>>,
        ResMut<BlasterShots>,
    ),
    (rooms, mut level, doors): (
        Option<Res<crate::shadows::RoomSurfaces>>,
        Local<DrawnLevel>,
        Res<crate::sim_host::PresentedDoors>,
    ),
) {
    let Some(mut drawn) = drawn else { return };
    // KOTOR's sparks are drawn by `script_fx`; none without it.
    let mut sparked = Vec::new();
    let kotor = kotor.as_deref();
    let drawn = &mut *drawn;
    let cues = &mut cues.0;
    if swap.generation != drawn.generation {
        drawn.generation = swap.generation;
        drawn.impacts.clear();
        drawn.seen.clear();
        drawn.seen_exchanges.clear();
        drawn.marks.clear();
        drawn.saber_marks.clear();
        cuts.0.clear();
        asked.0.clear();
        added.0.clear();
        drawn.shown.clear();
        drawn.own_bolts.clear();
        drawn.handovers.clear();
        drawn.hidden.clear();
        drawn.last = None;
        drawn.flashing.clear();
        drawn.pulses.clear();
        drawn.launches.clear();
        drawn.trails.clear();
        drawn.fired.clear();
        records.0.clear();
        contacts.0.clear();
        fire.shots.clear();
        fire.bolts.clear();
    }
    let current = presented.0.current();
    let now = view_ms(&presented.0) as f32;
    records
        .0
        .retain(|hit| now - hit.ms as f32 <= bolt_hits::KEPT_MS as f32);
    let shown = drawn.shown.len();
    drawn.shown.retain(|&(.., at)| now - at <= CONTACT_MATCH_MS);
    drawn.contacts.unconfirmed += shown - drawn.shown.len();
    let catalog = swap.level.scripts().map(|library| library.items());
    let met = (
        current,
        &Instances::in_snapshot(&swap.level, current),
        catalog,
    );
    sparks(
        drawn,
        std::mem::take(&mut contacts.0),
        (now, met, kotor),
        (cues, &mut sparked),
    );
    // An effect's end traced from it (`org2fromTrace`) stops at the level.
    let states = doors.of(&presented.0, &swap);
    let line = |from: Vec3, to: Vec3| {
        swap.level.with_unremembered(states.as_deref(), |world| {
            world.trace(
                (from * UNIT).to_array(),
                (to * UNIT).to_array(),
                &Extents::POINT,
                Contents::SOLID,
            )
        })
    };
    let trace = |from: Vec3, to: Vec3| Vec3::from_array(line(from, to).end) / UNIT;
    for burst in asked.0.drain(..) {
        let Some(effect) = drawn.named.get(burst.effect) else {
            continue;
        };
        let mut rng = seed(burst.at.x.to_bits() ^ burst.at.y.to_bits(), burst.ms as u32);
        let axis = burst.axis.unwrap_or_else(|| fx::axis(burst.normal));
        let spawned: Vec<Spawned> = (0..burst.times)
            .flat_map(|_| fx::play(effect, burst.at, axis, burst.ms, &mut rng, &trace))
            .collect();
        drawn.take(spawned, cues, false);
    }
    drawn.impacts.append(&mut added.0);
    drawn.trim();
    // The level's own faces, for the saber marks (units).
    let faces = |min: Vec3, max: Vec3| -> Vec<[Vec3; 3]> {
        let Some(built) = swap.level.collision().level() else {
            return Vec::new();
        };
        let bounds = ((min * UNIT).to_array(), (max * UNIT).to_array());
        built
            .faces_in(bounds, Contents::SOLID, states.as_deref())
            .into_iter()
            .filter(|&(brush, _)| {
                built
                    .brush(brush as usize)
                    .is_some_and(|brush| brush.tag.entity.is_none())
            })
            .map(|(_, corners)| corners.map(|p| Vec3::from_array(p) / UNIT))
            .collect()
    };
    // A KOTOR level's marks lie on its walls as drawn, moved there from the
    // blade's contact with the collision (none where no drawn wall is near:
    // an open doorway the collision closes); a level without drawn rooms
    // (JA's stages) lays them on the collision's faces.
    if rooms.as_ref().is_none_or(|rooms| rooms.is_changed()) {
        let to_game = crate::scene::game_to_bevy().inverse();
        let triangles = rooms.iter().flat_map(|rooms| rooms.0.iter().flatten());
        *level =
            DrawnLevel::new(triangles.map(|surface| surface.corners.map(|p| to_game * p / UNIT)));
    }
    let _span = (!cuts.0.is_empty()).then(|| bevy::log::info_span!("saber_marks.lay").entered());
    let level = (!level.is_empty()).then_some(&*level);
    for cut in cuts.0.drain(..) {
        match level {
            Some(level) => {
                if let Some(moved) = level.onto(&cut) {
                    drawn
                        .saber_marks
                        .lay(&moved, &|least, most| level.faces(least, most));
                }
            }
            None => drawn.saber_marks.lay(&cut, &faces),
        }
    }
    // Own time: where the own character is drawn, ahead of the view's.
    let me = fire.me;
    let own_now = fire.shift.map(|shift| f64::from(now) + shift);
    for shot in std::mem::take(&mut fire.shots) {
        if let Some(shift) = fire.shift {
            flash(drawn, &shot, (shot.ms - shift) as f32, 0, (cues, kotor));
        }
    }
    for (tick, missile) in std::mem::take(&mut fire.bolts) {
        let known = |b: &OwnBolt| b.tick == tick && b.is(&missile, 0.0);
        if let (Some(me), Some(_)) = (me, own_now)
            && !drawn.own_bolts.iter().any(known)
        {
            let converge = own_bolt_converge(
                Vec3::from_array(missile.base),
                Vec3::from_array(missile.velocity),
                me,
                &swap.level,
                states.as_deref(),
                &fire.bodies,
            );
            if let Some(bolt) = OwnBolt::new(tick, &missile, converge) {
                drawn.own_bolts.push(bolt);
                drawn.own[0] += 1;
            }
        }
    }
    for snapshot in &presented.1 {
        if let Some(last) = drawn.last.take() {
            for shot in shots::shots(&last, snapshot, &swap.level, me) {
                flash(drawn, &shot, shot.ms as f32, 1, (cues, kotor));
            }
        }
        drawn.last = Some(snapshot.clone());
        if let (Some(me), Some(own_now)) = (me, own_now) {
            let lead = own_now - f64::from(now);
            for bolt in &mut drawn.own_bolts {
                if bolt.judge(snapshot, me, (own_now, lead)) {
                    drawn.own[3] += 1;
                }
            }
        }
        hits(
            (drawn, &mut records),
            snapshot,
            (&swap.level, kotor),
            &hitboxes,
            &places,
            (cues, &mut sparked),
        );
    }
    if let (Some(me), Some(own_now)) = (me, own_now) {
        fly(
            drawn,
            (me, own_now, now),
            (&swap.level, states.as_deref(), kotor),
            &fire.bodies,
            (cues, &mut sparked),
        );
    }
    place_flashes(
        drawn,
        (now, kotor),
        (&guns, eyes.0),
        &places,
        &mut blasters.flashes,
    );
    blasters.pulses.append(&mut drawn.pulses);
    drawn.impacts.retain(|p| p.end_ms + FRAME_MS >= now);
    // Physics particles bounce off the level, a trace a frame each.
    let started = std::time::Instant::now();
    let meets = |from: Vec3, to: Vec3| {
        let met = line(from, to);
        (met.fraction < 1.0 && !met.start_solid).then(|| {
            (
                Vec3::from_array(met.end) / UNIT,
                Vec3::from_array(met.plane.normal),
            )
        })
    };
    let traces: usize = drawn
        .impacts
        .iter_mut()
        .map(|primitive| primitive.collide(now, FRAME_MS, &meets))
        .sum();
    let physics = &mut drawn.physics;
    *physics = (
        physics.0 + traces,
        physics.1.max(traces),
        physics.2.max(started.elapsed().as_secs_f64() * 1000.0),
    );
    // Each bolt leaves the gun as drawn when the view reaches its shot;
    // a launch goes with its bolt.
    let mut flying = BTreeSet::new();
    for missile in current.entities.iter().filter_map(|e| e.missile) {
        if missile.lob.is_none() {
            let shot = (missile.owner, missile.from_ms);
            flying.insert(shot);
            if now >= missile.from_ms as f32 {
                let base = Vec3::from_array(missile.base);
                launch(&mut drawn.launches, (&guns, &places), shot, base);
            }
        }
    }
    if let (Some(me), Some(own_now)) = (me, own_now) {
        for own in &drawn.own_bolts {
            let shot = (me, own.fired as u64);
            flying.insert(shot);
            if own_now >= own.fired {
                launch(&mut drawn.launches, (&guns, &places), shot, own.base);
            }
        }
    }
    drawn.launches.retain(|shot, _| flying.contains(shot));
    drawn
        .trails
        .retain(|_, trail| now - trail.last_ms <= bolt_hits::TRAIL_MS);
    drawn
        .fired
        .retain(|(_, start)| now - start <= bolt_hits::TRAIL_MS);
    let Some(camera) = cameras.iter().next() else {
        return;
    };
    let eye = scene_fx::eye_of(camera);
    let to_bevy = |p: Vec3| game_to_bevy() * (p * UNIT);
    // The host's copies of own bolts: each drawn as far off as the own bolt
    // was when it took over, closing; none for one that stopped.
    let mut offsets: BTreeMap<SimId, Option<Vec3>> = BTreeMap::new();
    if let (Some(me), Some(own_now)) = (me, own_now) {
        for entity in &current.entities {
            let Some(missile) = entity
                .missile
                .filter(|m| m.owner == me && m.lob.is_none() && m.held.is_none())
            else {
                continue;
            };
            let offset = match drawn.handovers.get(&entity.id) {
                Some(handover) => Some(handover.left(now)),
                None if drawn.hidden.contains(&entity.id) => None,
                None => take_over(drawn, entity.id, &missile, (own_now, now)),
            };
            if offset.is_none() {
                drawn.hidden.insert(entity.id);
            }
            offsets.insert(entity.id, offset);
        }
    }
    let mut batches: BTreeMap<String, Batch> = BTreeMap::new();
    let shaders = &drawn.shaders;
    let mut add = |spawned: &Spawned, rng: &mut Rng, at: f32| {
        let shader = spawned.shader.to_ascii_lowercase();
        if let Some(look) = shaders.look(&shader) {
            let batch = batches.entry(shader).or_default();
            scene_fx::primitive(batch, spawned, look, (at, FRAME_MS), rng, &eye, to_bevy);
        }
    };
    let mut bolts = 0;
    for entity in &current.entities {
        let Some(missile) = entity.missile else {
            continue;
        };
        // A grenade is drawn by `grenade_view`.
        if missile.lob.is_some() {
            continue;
        }
        let Delivery::Blaster(_) = missile.weapon.delivery else {
            continue;
        };
        // A bolt held on a body for its grace has met it: not drawn.
        if missile.held.is_some() {
            continue;
        }
        let offset = match offsets.get(&entity.id) {
            Some(None) => continue,
            Some(Some(offset)) => *offset,
            None => Vec3::ZERO,
        };
        let Some(model) = bolt_model(kotor, &missile.weapon, missile.power) else {
            continue;
        };
        let path = Path {
            base: Vec3::from_array(missile.base) + offset,
            velocity: Vec3::from_array(missile.velocity),
            fired: missile.from_ms as f32,
            until: f32::INFINITY,
            launch: launched(drawn, missile.owner, missile.from_ms),
            converge: drawn
                .handovers
                .get(&entity.id)
                .map_or(CONVERGE, |handover| handover.converge),
        };
        let key = host_key(entity.id);
        if let Some(shown) = path.shown(key, model, now) {
            blasters.bolts.push(shown);
            bolts += 1;
            let bolt = (missile.owner, missile.weapon, missile.power);
            keep_trail(
                (&mut drawn.trails, &drawn.fired),
                key,
                (&path, 0.0),
                bolt,
                now,
            );
        }
    }
    // The own bolts not yet handed over, at own time.
    if let (Some(own_now), Some(me)) = (own_now, me) {
        for own in &drawn.own_bolts {
            let Some(model) = bolt_model(kotor, &own.weapon, own.power) else {
                continue;
            };
            let path = Path {
                base: own.base,
                velocity: own.velocity,
                fired: own.fired as f32,
                until: match own.fate {
                    Fate::Ended(end) => end as f32,
                    Fate::Handed(_) => continue,
                    _ => f32::INFINITY,
                },
                launch: launched(drawn, me, own.fired as u64),
                converge: own.converge,
            };
            let key = own_key(me, own.tick);
            if let Some(shown) = path.shown(key, model, own_now as f32) {
                blasters.bolts.push(shown);
                // Its trail is kept in the view's time, as the hits come.
                let lead = (own_now - f64::from(now)) as f32;
                let bolt = (me, own.weapon, own.power);
                keep_trail(
                    (&mut drawn.trails, &drawn.fired),
                    key,
                    (&path, lead),
                    bolt,
                    now,
                );
            }
        }
    }
    // Classic KOTOR RTwP ranged exchanges (`BlasterFire` / `BlasterDeflect`):
    // render authentic KOTOR blaster bolts, muzzle flashes, and BBD deflection
    // bolts synced to each exchange's deterministic `hit_ms`.
    // The exchanges' shots that left their guns this frame. They are
    // flashed once the effects below no longer borrow `drawn`.
    let mut exchange_shots: Vec<Shot> = Vec::new();
    drawn.seen_exchanges.retain(|(id, ..)| {
        current
            .combat_exchanges
            .iter()
            .any(|ex| ex.exchange_id == *id)
    });
    for ex in &current.combat_exchanges {
        if !matches!(
            ex.kind,
            sim::CombatExchangeKind::BlasterFire | sim::CombatExchangeKind::BlasterDeflect
        ) {
            continue;
        }
        let Some(att) = current.entities.iter().find(|e| e.id == ex.attacker) else {
            continue;
        };
        let Some(def_id) = ex.defender else {
            continue;
        };
        let Some(def) = current.entities.iter().find(|e| e.id == def_id) else {
            continue;
        };
        let from_u = gun_muzzle(&guns, &places, (ex.attacker, 0))
            .unwrap_or_else(|| Vec3::from_array(att.position) / UNIT + Vec3::new(0.0, 0.0, 42.0));
        let to_u = Vec3::from_array(def.position) / UNIT + Vec3::new(0.0, 0.0, 42.0);
        let delta = to_u - from_u;
        let dist_u = delta.length();
        if dist_u < 1.0 {
            continue;
        }
        let dist_m = dist_u * UNIT;
        let flight_ms = (dist_m / 36.0 * 1000.0).clamp(60.0, 450.0);
        let main_weapon = att.sheet.map(|s| s.main_weapon());
        let model_and_tint = main_weapon
            .as_ref()
            .and_then(|w| bolt_model(kotor, w, false))
            .or_else(|| {
                let ammo = kotor?.ammo(12)?;
                let model = ammo.models[0].clone()?;
                Some((model, Vec3::new(1.0, 0.25, 0.15)))
            });
        let Some((model, tint)) = model_and_tint else {
            continue;
        };
        let base_item = main_weapon.map_or(12, |w| w.base_item);
        let blaster = main_weapon
            .and_then(|w| match w.delivery {
                Delivery::Blaster(b) => Some(b),
                _ => None,
            })
            .unwrap_or(sim::combat::sheet::Blaster::Pistol);
        // The swing's shots (`weapondischarge.2da`), by the shooter's body:
        // a droid's own row first, then the row every body shares.
        let look = att
            .fighter
            .map_or(sim::combat::Look::default(), |fighter| fighter.look);
        let appearance = sim::script::body_row(look, met.1.of_entity(att), None);
        let shots = (swap.level.scripts()).and_then(|lib| lib.discharge(appearance, ex.swing_row));
        let quiet_carrier = carrier_heard_elsewhere(ex);
        let mut carrier = None;
        for bolt in exchange_bolts(ex, shots.as_ref(), flight_ms) {
            let shot = Shot {
                by: ex.attacker,
                hand: 0,
                base_item,
                blaster,
                special: None,
                ms: f64::from(bolt.fired),
                muzzle: from_u,
                forward: delta / dist_u,
            };
            // Each shot's muzzle flash and shot sound, once, as it leaves.
            if now >= bolt.fired
                && drawn
                    .seen_exchanges
                    .insert((ex.exchange_id, bolt.index, false))
            {
                exchange_shots.push(shot);
            }
            // The bolt from the shooter's muzzle to the target's chest.
            if now >= bolt.fired && now <= bolt.until {
                let travel_ms = bolt.until - bolt.fired;
                let path = Path {
                    base: from_u,
                    velocity: delta / (travel_ms / 1000.0),
                    fired: bolt.fired,
                    until: bolt.until,
                    launch: Vec3::ZERO,
                    converge: CONVERGE,
                };
                let shot_key = u64::from(ex.exchange_id) << 8 | u64::from(bolt.index);
                let key = (0x8000_0000 | ex.attacker.0, shot_key);
                if let Some(shown) = path.shown(key, (model.clone(), tint), now) {
                    blasters.bolts.push(shown);
                    bolts += 1;
                }
            }
            // Its impact sound, once, where its flight ends.
            if now >= bolt.until
                && drawn
                    .seen_exchanges
                    .insert((ex.exchange_id, bolt.index, true))
                && let Some(cue) = bolt_end_cue(&bolt, quiet_carrier, base_item, to_u, kotor)
            {
                cues.push(cue);
            }
            if bolt.carries {
                carrier = Some(bolt);
            }
        }
        // A deflected bolt leaves the target's lightsaber as the carrier bolt
        // arrives: a reflected shot flies straight back into the shooter's
        // chest (matching the delayed reflected impact), while a harmless
        // deflection ricochets off at a sideways/upward angle.
        let Some(carrier) = carrier else {
            continue;
        };
        let (hit_ms, travel_ms) = (carrier.until, carrier.until - carrier.fired);
        if ex.kind == sim::CombatExchangeKind::BlasterDeflect
            && now >= hit_ms
            && now <= hit_ms + travel_ms
        {
            let reflected = ex.flags & sim::ground_nav::EXCHANGE_FLAG_REFLECTED != 0;
            let back = if reflected {
                from_u - to_u
            } else {
                let raw = from_u - to_u;
                let side = if ex.exchange_id & 1 == 0 { 1.0 } else { -1.0 };
                let yaw = side * 0.65_f32;
                let (s, c) = yaw.sin_cos();
                Vec3::new(
                    raw.x * c - raw.y * s,
                    raw.x * s + raw.y * c,
                    raw.z + raw.length() * 0.42,
                )
            };
            let velocity = back / (travel_ms / 1000.0);
            let path = Path {
                base: to_u,
                velocity,
                fired: hit_ms,
                until: hit_ms + travel_ms,
                launch: Vec3::ZERO,
                converge: CONVERGE,
            };
            let key = (0xC000_0000 | ex.attacker.0, u64::from(ex.exchange_id));
            if let Some(shown) = path.shown(key, (model, tint), now) {
                blasters.bolts.push(shown);
                bolts += 1;
            }
        }
    }
    for spawned in drawn.impacts.iter().filter(|spawned| spawned.alive(now)) {
        let mut rng = seed(spawned.seed as u32, (now / FRAME_MS) as u32);
        add(spawned, &mut rng, now);
    }
    for shot in exchange_shots {
        flash(drawn, &shot, shot.ms as f32, 1, (cues, kotor));
    }
    // The marks: their start colour and alpha, fading once pushed out.
    drawn
        .marks
        .retain(|(_, fading)| fading.is_none_or(|from| now < from + MARK_FADE_MS));
    for (mark, fading) in &drawn.marks {
        let shader = mark.shader.to_ascii_lowercase();
        let Some(blend) = drawn.shaders.blend(&shader) else {
            continue;
        };
        if now < mark.start_ms {
            continue;
        }
        let fade = fading.map_or(1.0, |from| 1.0 - (now - from) / MARK_FADE_MS);
        let darken = if matches!(blend, EffectBlend::Add) {
            fade
        } else {
            1.0
        };
        let byte = |v: f32| (v * 255.0).clamp(0.0, 255.0) as u8;
        let rgb = mark.rgb_start * darken;
        let rgba = [
            byte(rgb.x),
            byte(rgb.y),
            byte(rgb.z),
            byte(mark.alpha[0] * fade),
        ];
        batches.entry(shader).or_default().quad(
            fx::mark(mark),
            scene_fx::vertex_colour(rgba, blend),
            to_bevy,
        );
    }
    drawn
        .saber_marks
        .draw(now, &drawn.shaders, &mut batches, to_bevy);
    drawn.shaders.fill(
        batches,
        &mut room_light.sprites(),
        stores.assets(),
        &mut shader_vis,
    );
    let flying: BTreeSet<SimId> = current.entities.iter().map(|e| e.id).collect();
    drawn.handovers.retain(|id, _| flying.contains(id));
    drawn.hidden.retain(|id| flying.contains(id));
    if let Some(own_now) = own_now {
        drawn.own_bolts.retain(|own| match own.fate {
            Fate::Handed(_) => false,
            // Kept a while: a host's copy that shows late is not drawn.
            Fate::Ended(end) => own_now - end < KEEP_ENDED_MS,
            _ => own_now - own.fired < weapons::BOLT_LIFE_MS as f64,
        });
    } else {
        drawn.own_bolts.clear();
    }
    if let Some(mut visuals) = visuals {
        visuals.0.extend(sparked);
    }
    if facts.wanted() {
        facts.0.insert(
            "combat_fx".into(),
            serde_json::json!({
                "bolts_drawn": bolts,
                "impact_primitives": drawn.impacts.len(),
                "marks": drawn.marks.len(),
                "saber_marks": drawn.saber_marks.len(),
                "physics_traces": drawn.physics.0,
                "physics_traces_most_in_a_frame": drawn.physics.1,
                "physics_ms_worst_frame": drawn.physics.2,
                "bolt_hits_seen": drawn.hits[0],
                "blade_hits_seen": drawn.hits[1],
                "contacts_shown": drawn.contacts.shown,
                "contacts_confirmed": drawn.contacts.confirmed,
                "contacts_unconfirmed": drawn.contacts.unconfirmed,
                "flashes_own": drawn.flashes[0],
                "flashes_others": drawn.flashes[1],
                "own_bolts": drawn.own[0],
                "own_bolts_handed": drawn.own[1],
                "own_bolts_met": drawn.own[2],
                "own_bolts_unfired": drawn.own[3],
                "own_bolts_stopped": drawn.own[4],
                "blade_blocks_seen": drawn.blocks_seen[0],
                "bolt_blocks_seen": drawn.blocks_seen[1],
            }),
        );
    }
}

/// A bolt's way: from `base` (units) at `fired` (ms) at `velocity`
/// (units per second), stopped at `until`; drawn leaving the gun, `launch`
/// off its way at first, closing over `converge` units.
struct Path {
    base: Vec3,
    velocity: Vec3,
    fired: f32,
    until: f32,
    launch: Vec3,
    converge: f32,
}

/// Where a bolt from `base` (units) at `velocity` (units per second),
/// leaving the gun `launch` off its way, is drawn `t` ms after it was
/// fired, and its way as drawn there (a unit vector, toward where it will be
/// a frame on). It is drawn off its way by all of `launch` at first and by
/// none once `converge` units out, in step with the way flown.
fn drawn_line_over(
    (base, velocity, launch): (Vec3, Vec3, Vec3),
    converge: f32,
    t: f32,
) -> (Vec3, Vec3) {
    let at = |t: f32| {
        let off =
            launch * (1.0 - velocity.length() * t / 1000.0 / converge.max(1.0)).clamp(0.0, 1.0);
        base + velocity * (t / 1000.0) + off
    };
    let (here, next) = (at(t), at(t + FRAME_MS));
    (
        here,
        (next - here).normalize_or(velocity.normalize_or(Vec3::Y)),
    )
}

/// [`drawn_line_over`] closing over the default `CONVERGE` units.
pub(crate) fn drawn_line((base, velocity, launch): (Vec3, Vec3, Vec3), t: f32) -> (Vec3, Vec3) {
    drawn_line_over((base, velocity, launch), CONVERGE, t)
}

impl Path {
    /// The bolt `key` in `model` as drawn at `now`: none before it was
    /// fired, nor once it stopped (KOTOR's bolt goes as it arrives).
    fn shown(&self, key: (u32, u64), (model, tint): (String, Vec3), now: f32) -> Option<BoltShown> {
        if now < self.fired || now > self.until {
            return None;
        }
        let t = now - self.fired;
        let (at, way) = drawn_line_over((self.base, self.velocity, self.launch), self.converge, t);
        let speed = self.velocity.length() * UNIT / 1000.0;
        Some(BoltShown {
            key,
            model,
            at: at * UNIT,
            way,
            tint,
            flown: speed * t,
            left: speed * (self.until - now),
        })
    }
}

/// The model a bolt fired with `weapon` is drawn as: its row's `model0`,
/// a Power Blast's `model1` (`power`, as the sim marked the bolt); and its
/// colour, its gun's flash's (`weapons::Handling::flash_tint`).
fn bolt_model(
    kotor: Option<&WeaponSounds>,
    weapon: &sim::combat::sheet::Weapon,
    power: bool,
) -> Option<(String, Vec3)> {
    let ammo = kotor?.ammo(weapon.base_item)?;
    let model = ammo.models[usize::from(power)]
        .clone()
        .or_else(|| ammo.models[0].clone())?;
    let tint = match weapon.delivery {
        Delivery::Blaster(blaster) => crate::weapons::handling(blaster).flash_tint,
        _ => Vec3::ONE,
    };
    Some((model, tint))
}

/// Where `who`'s gun in `hand` (`Guns`) as drawn lets its shots out
/// (units), if it holds one with a muzzle.
pub fn gun_muzzle(
    guns: &Guns,
    places: &Query<&GlobalTransform>,
    (who, hand): (SimId, u8),
) -> Option<Vec3> {
    let guns = guns.0.get(&who)?;
    let (root, muzzle) = guns[usize::from(hand.min(1))].or(guns[0])?;
    let place = places.get(root).ok()?;
    Some(game_to_bevy().inverse() * place.transform_point(muzzle) / UNIT)
}

/// The muzzle of `who`'s guns as drawn nearest `near` (units): the one a
/// bolt that left the sim's muzzle there was fired from.
pub(crate) fn nearest_muzzle(
    guns: &Guns,
    places: &Query<&GlobalTransform>,
    who: SimId,
    near: Vec3,
) -> Option<Vec3> {
    [0, 1]
        .into_iter()
        .filter_map(|hand| gun_muzzle(guns, places, (who, hand)))
        .min_by(|a, b| {
            a.distance_squared(near)
                .total_cmp(&b.distance_squared(near))
        })
}

/// Takes the launch of `who`'s bolt fired at `fired` from the sim's muzzle
/// `base` (units), once: from where the gun is drawn to `base`; none
/// without a gun to leave.
fn launch(
    launches: &mut BTreeMap<(SimId, u64), Vec3>,
    (guns, places): (&Guns, &Query<&GlobalTransform>),
    (who, fired): (SimId, u64),
    base: Vec3,
) {
    launches.entry((who, fired)).or_insert_with(|| {
        nearest_muzzle(guns, places, who, base).map_or(Vec3::ZERO, |gun| gun - base)
    });
}

/// The launch taken for `who`'s bolt fired at `fired` (`launch`).
fn launched(drawn: &Drawn, who: SimId, fired: u64) -> Vec3 {
    drawn
        .launches
        .get(&(who, fired))
        .copied()
        .unwrap_or(Vec3::ZERO)
}

/// The key a host bolt (the missile `id`) is drawn and its trail kept under.
fn host_key(id: SimId) -> (u32, u64) {
    (id.0, 0)
}

/// The key an own bolt of `me`, fired at `tick`, is drawn and its trail kept
/// under.
fn own_key(me: SimId, tick: u64) -> (u32, u64) {
    (u32::MAX - me.0, tick)
}

/// Keeps the trail of the bolt drawn under `key` at `now` (the view's ms)
/// along `path`, which is `lead` ms ahead of the view's time (an own bolt's,
/// drawn at own time). `owner` fired it with `weapon`, and `power` marks a
/// Power Blast's bolt. The trail is a Sniper Shot's once the shot it left
/// with is found among `fired` (`sniper_shot`).
fn keep_trail(
    (trails, fired): (&mut Trails, &[(Shot, f32)]),
    key: (u32, u64),
    (path, lead): (&Path, f32),
    (owner, weapon, power): (SimId, sim::combat::sheet::Weapon, bool),
    now: f32,
) {
    let fired_at = path.fired - lead;
    let sniper =
        trails.get(&key).is_some_and(|trail| trail.sniper) || sniper_shot(fired, owner, fired_at);
    trails.insert(
        key,
        Trail {
            owner,
            base: path.base,
            velocity: path.velocity,
            launch: path.launch,
            fired: fired_at,
            last_ms: now,
            weapon,
            power,
            sniper,
        },
    );
}

/// Whether the shot of `owner` that left the gun nearest `fired_at` (the
/// view's ms), within `SHOT_MATCH_MS`, was a Sniper Shot.
fn sniper_shot(fired: &[(Shot, f32)], owner: SimId, fired_at: f32) -> bool {
    fired
        .iter()
        .filter(|(shot, start)| shot.by == owner && (start - fired_at).abs() <= SHOT_MATCH_MS)
        .min_by(|a, b| (a.1 - fired_at).abs().total_cmp(&(b.1 - fired_at).abs()))
        .is_some_and(|(shot, _)| matches!(shot.special, Some(Special::SniperShot(_))))
}

/// A muzzle flash for `shot` at `start` (the view's ms), and its shot
/// sound then, each shot's a little higher or lower and louder or softer
/// than the last (`FIRE_GAIN`, `FIRE_RATE`, `FIRE_SHARE`); `whose` 0 for the
/// own, 1 for the others'. The flash waits for its moment to be placed on
/// the gun as drawn then.
fn flash(
    drawn: &mut Drawn,
    shot: &Shot,
    start: f32,
    whose: usize,
    (cues, kotor): (&mut Vec<Cue>, Option<&WeaponSounds>),
) {
    cues.extend(shot_cue(shot, start, kotor));
    drawn.flashing.push((*shot, start));
    drawn.fired.push((*shot, start));
    drawn.flashes[whose] += 1;
}

/// The shot sound of `shot` at `start` (the view's ms), on the weapon
/// channel: its ammunition's `shotsound0`, or `shotsound1` for a Power
/// Blast. Each shot is a little higher or lower and louder or softer than
/// the last (`FIRE_GAIN`, `FIRE_RATE`, `FIRE_SHARE`).
fn shot_cue(shot: &Shot, start: f32, kotor: Option<&WeaponSounds>) -> Option<Cue> {
    let power = matches!(shot.special, Some(Special::PowerBlast(_)));
    let sound = kotor?.shot(shot.base_item, power)?;
    let mut rng = seed(shot.by.0, start.to_bits());
    Some(Cue {
        entity: Some(shot.by),
        channel: audio::Channel::Weapon,
        follows: true,
        rate: f64::from(rng.range(FIRE_RATE.0, FIRE_RATE.1)),
        gain: FIRE_GAIN * rng.range(FIRE_SHARE.0, FIRE_SHARE.1),
        ..Cue::at(sound, shot.muzzle, start)
    })
}

/// One bolt of a Classic mode exchange (`exchange_bolts`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ExchangeBolt {
    /// Its place among the round's shots, counted from 0.
    index: u8,
    /// When it leaves the gun (the view's ms).
    fired: f32,
    /// When its flight ends (the view's ms).
    until: f32,
    /// Whether it carries the round's blow. The last shot carries it.
    carries: bool,
}

/// The bolts of the Classic mode's exchange `ex`, each flying for
/// `flight_ms`.
///
/// KOTOR fires one bolt for each shot in the swing's row of
/// `weapondischarge.2da` (`shots`). Each bolt leaves the gun at its shot's
/// time after the clip begins, and each plays its own shot sound then. A
/// round of `b7a1` fires three bolts. In kjk the last shot carries the
/// round's blow.
///
/// A swing that has no row in the table fires one bolt, timed to arrive as
/// the blow lands (`hit_ms`). Every flight ends by the time the exchange
/// ends, because the view draws an exchange's bolts only while the snapshot
/// still has the exchange.
fn exchange_bolts(
    ex: &sim::CombatExchange,
    shots: Option<&sim::script::effects::Discharge>,
    flight_ms: f32,
) -> Vec<ExchangeBolt> {
    let start = ex.start_ms as f32;
    let hit = start + f32::from(ex.hit_ms);
    let end = start + f32::from(ex.duration_ms.max(1));
    let times = shots.map_or(&[][..], |shots| shots.times());
    let Some(last) = times.len().checked_sub(1) else {
        let fired = (hit - flight_ms).max(start);
        let until = hit.max(fired + 1.0);
        let carries = true;
        return vec![ExchangeBolt {
            index: 0,
            fired,
            until,
            carries,
        }];
    };
    (times.iter().enumerate())
        .map(|(index, &at)| {
            let fired = start + f32::from(at);
            ExchangeBolt {
                index: index as u8,
                fired,
                until: (fired + flight_ms).min(end).max(fired + 1.0),
                carries: index == last,
            }
        })
        .collect()
}

/// Whether the impact sound of the bolt that carries exchange `ex`'s blow
/// is played by another path. A hit's impact sound plays at the struck body
/// when the hit reaches the snapshot (`hits`). A deflected bolt plays the
/// parry sound instead (`block`).
fn carrier_heard_elsewhere(ex: &sim::CombatExchange) -> bool {
    let hurt = ex.flags & mod_abi::sim_v7::exchange_flags::ANSWER_HURT != 0;
    hurt || ex.kind == sim::CombatExchangeKind::BlasterDeflect
}

/// The impact sound of an exchange's `bolt` where its flight ends (`at`),
/// as KOTOR plays one for every bolt, a miss's too. It is the ammunition's
/// `impactsound0` for a weapon of `base_item`. There is none for the bolt
/// that carries the blow when another path plays that bolt's sound
/// (`quiet_carrier`).
fn bolt_end_cue(
    bolt: &ExchangeBolt,
    quiet_carrier: bool,
    base_item: u16,
    at: Vec3,
    kotor: Option<&WeaponSounds>,
) -> Option<Cue> {
    if bolt.carries && quiet_carrier {
        return None;
    }
    let sound = kotor?.bolt_hit(base_item, false)?;
    Some(Cue::at(sound, at, bolt.until))
}

/// The Classic mode's blaster exchange probes (`PARITY-FIXES.md`, R20). A
/// Sith soldier fires a round of `b7a1` at the player with a blaster whose
/// shot sound is `cb_sh_blast1`.
/// - Each of the clip's three shots asks for `cb_sh_blast1` on the weapon
///   channel at its time after the clip begins.
/// - A missed round asks for the impact sound `cb_ht_blastleth1` where each
///   of its three bolts ends. A hit round asks for it for the first two
///   bolts only, because the struck body plays the third.
/// - A swing with no discharge row fires one bolt that arrives as the blow
///   lands.
#[cfg(feature = "probes")]
pub fn exchange_shot_probes() -> sim::probe::Checks {
    use sim::probe::check;
    use sim::script::effects::Discharge;
    const BASE_ITEM: u16 = 77;
    const START_MS: u64 = 10_000;
    const SHOTS_MS: [u16; 3] = [176, 616, 1176];
    const FLIGHT_MS: f32 = 200.0;
    let kotor = WeaponSounds::one_blaster(BASE_ITEM, "cb_sh_blast1", "cb_ht_blastleth1");
    let exchange = |flags: u16| sim::CombatExchange {
        exchange_id: 6,
        kind: sim::CombatExchangeKind::BlasterFire,
        attacker: SimId(2),
        defender: Some(SimId(1)),
        swing_row: 0,
        answer_row: 0,
        attacker_grip: sim::WeaponGripStyle::SinglePistol,
        defender_grip: sim::WeaponGripStyle::SingleMelee,
        start_tick: 0,
        start_ms: START_MS,
        hit_ms: 1176,
        duration_ms: 1500,
        flags,
        bolt_style: 0,
        bolt_color: 0,
    };
    let shots = Discharge::new(&SHOTS_MS);
    let shot_at = |ms: f32| Shot {
        by: SimId(2),
        hand: 0,
        base_item: BASE_ITEM,
        blaster: sim::combat::sheet::Blaster::Pistol,
        special: None,
        ms: f64::from(ms),
        muzzle: Vec3::ZERO,
        forward: Vec3::X,
    };
    let miss = exchange(0);
    let bolts = exchange_bolts(&miss, Some(&shots), FLIGHT_MS);
    let sounds: Vec<(String, f32, bool)> = (bolts.iter())
        .filter_map(|bolt| shot_cue(&shot_at(bolt.fired), bolt.fired, Some(&kotor)))
        .map(|cue| (cue.name, cue.ms, cue.channel == audio::Channel::Weapon))
        .collect();
    let wanted: Vec<(String, f32, bool)> = (SHOTS_MS.iter())
        .map(|&at| {
            (
                "k1/cb_sh_blast1".to_string(),
                (START_MS + u64::from(at)) as f32,
                true,
            )
        })
        .collect();
    let impacts = |ex: &sim::CombatExchange| -> Vec<f32> {
        let quiet = carrier_heard_elsewhere(ex);
        (bolts.iter())
            .filter_map(|bolt| bolt_end_cue(bolt, quiet, BASE_ITEM, Vec3::ZERO, Some(&kotor)))
            .filter(|cue| cue.name == "k1/cb_ht_blastleth1")
            .map(|cue| cue.ms)
            .collect()
    };
    let missed = impacts(&miss);
    let hurt = impacts(&exchange(mod_abi::sim_v7::exchange_flags::ANSWER_HURT));
    let ends: Vec<f32> = bolts.iter().map(|bolt| bolt.until).collect();
    let single = exchange_bolts(&miss, None, FLIGHT_MS);
    let lands = (START_MS + 1176) as f32;
    let one_bolt = matches!(single.as_slice(), [bolt] if bolt.until == lands && bolt.fired == lands - FLIGHT_MS);
    vec![
        (
            "each discharge shot sounds",
            check(
                sounds == wanted,
                format!("asked for {sounds:?}, wanted {wanted:?}"),
            ),
        ),
        (
            "a miss sounds where each bolt ends",
            check(
                missed == ends,
                format!("impacts at {missed:?}, bolts end at {ends:?}"),
            ),
        ),
        (
            "a hit's last bolt sounds at the body",
            check(
                hurt == ends[..2],
                format!("impacts at {hurt:?}, bolts end at {ends:?}"),
            ),
        ),
        (
            "no discharge row fires one bolt",
            check(one_bolt, format!("{single:?}")),
        ),
    ]
}

/// The muzzle flashes whose moment came, asked of `blaster_view` from this
/// frame: the row's muzzle flash and the shot's feat's visual, on the
/// shooter's gun's muzzle as drawn (where the executable hangs them, on
/// its `bullethook`); for a gun not drawn, at the sim's muzzle, where its
/// bolt leaves. A flash before the eyes the
/// camera looks through (`eyes`) plays as its gun has it (`weapons::EyeFlash`).
fn place_flashes(
    drawn: &mut Drawn,
    (now, kotor): (f32, Option<&WeaponSounds>),
    (guns, eyes): (&Guns, Option<SimId>),
    places: &Query<&GlobalTransform>,
    out: &mut Vec<Flash>,
) {
    let due: Vec<(Shot, f32)> = drawn
        .flashing
        .extract_if(.., |(_, start)| *start <= now)
        .collect();
    for (shot, start) in due {
        // Where its bolt leaves (`launch`): a droid's built-in gun flashes
        // at its body's own muzzle node (`cast::Guns`). A body with neither
        // that node nor a gun drawn flashes at the sim's muzzle, as its bolt.
        let at = gun_muzzle(guns, places, (shot.by, shot.hand)).unwrap_or(shot.muzzle);
        let handling = crate::weapons::handling(shot.blaster);
        let eye_flash = handling.eye_flash;
        let (scale, glow, lasts) = if eyes == Some(shot.by) {
            (eye_flash.scale, eye_flash.glow, eye_flash.lasts_ms)
        } else {
            (1.0, MUZZLE_GLOW, None)
        };
        let muzzle = kotor
            .and_then(|kotor| kotor.ammo(shot.base_item))
            .and_then(|ammo| ammo.muzzle_flash.clone())
            .map(Flashed::Model);
        // A Power Blast's visual is its charge-up, which is on the gun
        // already (`aim_fx`). A Sniper Shot plays none either. Its sight
        // belongs to the steadying (`aim_fx`) and goes when the shot leaves.
        // The Improved and Master rows also hold KOTOR's holographic scope
        // (two meshes over the gun). KOTOR plays that as the attack begins,
        // so played here it would stand over the gun for 2.3 s after the shot.
        let feat = shot
            .special
            .filter(|special| !matches!(special, Special::PowerBlast(_) | Special::SniperShot(_)))
            .and_then(crate::blaster_view::feat_row)
            .map(Flashed::Row);
        let ms = f64::from(start.max(now));
        // A Rapid Shot's flames are its round's, KOTOR's longer than a
        // burst here: they stop a burst's gap after the shot, the next shot's
        // going on, so they end when the burst does.
        let rapid = matches!(shot.special, Some(Special::RapidShot(_)))
            .then(|| ms + f64::from(sim::combat::specials::BURST_GAP_MS));
        let feat = feat.map(|shows| (shows, rapid));
        let shown = |shows, until, glow, lasts, tint| Flash {
            by: shot.by,
            hand: shot.hand,
            shows,
            clip: crate::blaster_view::IMPACT,
            at: at * UNIT,
            way: shot.forward,
            ms,
            scale,
            until,
            glow,
            lasts,
            tint,
        };
        out.extend(
            muzzle
                .map(|shows| shown(shows, None, glow, lasts, handling.flash_tint))
                .into_iter()
                .chain(feat.map(|(shows, until)| shown(shows, until, 0.0, None, Vec3::ONE))),
        );
    }
}

/// The host's copy (`id`) of an own bolt takes over from it, if it is one:
/// the offset between them now (own time, the view's); `None` when the own
/// bolt has stopped (the copy is not drawn).
fn take_over(
    drawn: &mut Drawn,
    id: SimId,
    missile: &Missile,
    (own_now, now): (f64, f32),
) -> Option<Vec3> {
    let Some(own) = drawn.own_bolts.iter_mut().find(|own| {
        !matches!(own.fate, Fate::Handed(_)) && own.is(missile, own_now - f64::from(now))
    }) else {
        return Some(Vec3::ZERO);
    };
    if matches!(own.fate, Fate::Ended(_)) {
        return None;
    }
    let host = Vec3::from_array(missile.base)
        + Vec3::from_array(missile.velocity) * ((now - missile.from_ms as f32) / 1000.0);
    let handover = Handover {
        offset: own.at(own_now) - host,
        since: now,
        converge: own.converge,
    };
    // The copy leaves the gun as the own bolt did.
    if let Some(&launch) = drawn.launches.get(&(missile.owner, own.fired as u64)) {
        drawn
            .launches
            .insert((missile.owner, missile.from_ms), launch);
    }
    // The copy keeps the own bolt's Sniper Shot mark, even when the host
    // fired it too far from the own shot to match that shot itself.
    if let Some(trail) = drawn
        .trails
        .get(&own_key(missile.owner, own.tick))
        .filter(|trail| trail.sniper)
        .copied()
    {
        drawn.trails.insert(host_key(id), trail);
    }
    own.fate = Fate::Handed(id);
    drawn.handovers.insert(id, handover);
    drawn.own[1] += 1;
    Some(handover.offset)
}

/// Distance over which a newly fired own bolt converges onto its true flight
/// line (units): clamped to the first hit along its path so close-range shots
/// meet their target smoothly without jumping mid-flight.
fn own_bolt_converge(
    base: Vec3,
    velocity: Vec3,
    me: SimId,
    level: &sim::Level,
    doors: Option<&[u8]>,
    bodies: &[collision::Body],
) -> f32 {
    let Some(way) = velocity.try_normalize() else {
        return CONVERGE;
    };
    let to = base + way * CONVERGE;
    let trace = level.with_unremembered(doors, |world| {
        Bodies::new(world, bodies).skipping(me.0 | sim::BODY).trace(
            (base * UNIT).to_array(),
            (to * UNIT).to_array(),
            &Extents::POINT,
            sim::SHOT,
        )
    });
    (trace.fraction * CONVERGE).clamp(1.0, CONVERGE)
}

/// The own bolts fly to own time: each stops at the first wall or body it
/// meets as drawn, a body's impact playing at once (foretelling the
/// authority's hit, as contact sparks do).
fn fly(
    drawn: &mut Drawn,
    (me, own_now, now): (SimId, f64, f32),
    (level, doors, kotor): (&sim::Level, Option<&[u8]>, Option<&WeaponSounds>),
    bodies: &[collision::Body],
    (cues, sparked): (&mut Vec<Cue>, &mut Vec<HookVisual>),
) {
    let mut met = Vec::new();
    for own in &mut drawn.own_bolts {
        let flying = !matches!(own.fate, Fate::Ended(_) | Fate::Handed(_));
        match own.fly(own_now, (level, doors), bodies, me) {
            Some((victim, point)) => met.push((own.weapon.base_item, victim, point, -own.velocity)),
            None if flying && matches!(own.fate, Fate::Ended(_)) => drawn.own[4] += 1,
            None => {}
        }
    }
    for (base_item, victim, point, back) in met {
        drawn.own[2] += 1;
        let at = point + back.normalize_or(Vec3::Z) * SURFACE;
        bolt_hit((cues, sparked), kotor, base_item, (at, now));
        drawn.shown.push((me, victim, now));
        drawn.contacts.shown += 1;
    }
}

/// KOTOR's blaster impact at `at` (units) at `ms`, and the bolt's impact
/// sound there (a weapon of `base_item`).
fn bolt_hit(
    (cues, sparked): (&mut Vec<Cue>, &mut Vec<HookVisual>),
    kotor: Option<&WeaponSounds>,
    base_item: u16,
    (at, ms): (Vec3, f32),
) {
    sparked.push(spark(BOLT_HIT, at));
    if let Some(sound) = kotor.and_then(|kotor| kotor.bolt_hit(base_item, false)) {
        cues.push(Cue::at(sound, at, ms));
    }
}

/// The impacts of the events new in `snapshot`: at the hit location's node
/// (as the bodies stand this frame) or the chest, out toward the attacker.
/// Each bolt hit is also written to `records` as a `BoltHit` and lights the
/// spot it met. A bolt hit that an own bolt's impact foretold is written and
/// lit too, but plays no spark or sound again.
fn hits(
    (drawn, records): (&mut Drawn, &mut BoltHits),
    snapshot: &Snapshot,
    (level, kotor): (&sim::Level, Option<&WeaponSounds>),
    hitboxes: &Hitboxes,
    places: &Query<&GlobalTransform>,
    (cues, sparked): (&mut Vec<Cue>, &mut Vec<HookVisual>),
) {
    let to_game = game_to_bevy().inverse();
    let objects = Instances::in_snapshot(level, snapshot);
    let catalog = level.scripts().map(|library| library.items());
    let mut trails: Option<Vec<Trail>> = None;
    for entity in &snapshot.entities {
        let (Some(fighter), Some(player)) = (entity.fighter, entity.player) else {
            continue;
        };
        // A character first seen has seen its ring already.
        let seen = *drawn.seen.entry(entity.id).or_insert(fighter.next_event);
        let fresh = cast::events_since(fighter.next_event, seen);
        drawn.seen.insert(entity.id, fighter.next_event);
        for event in fighter.events.iter().flatten() {
            if event.sequence.wrapping_sub(seen) >= fresh {
                continue;
            }
            if let (Outcome::Parried | Outcome::Deflected, Some(at)) = (event.result, event.at) {
                drawn.refuted(event.by, entity.id);
                let ms = snapshot.time_ms as f32;
                block(drawn, (event, at, ms), kotor, (cues, sparked));
                continue;
            }
            let struck = matches!(
                event.result,
                Outcome::Hit | Outcome::Critical | Outcome::Automatic
            );
            if !struck {
                continue;
            }
            let attacker = event.by.and_then(|by| cast::entity(snapshot, by));
            let struck_by = (event.weapon, attacker, entity);
            let bolt = match event.weapon {
                Some(Delivery::Saber(_) | Delivery::Melee) => {
                    if drawn.foretold(event.by, entity.id) {
                        continue;
                    }
                    None
                }
                Some(Delivery::Blaster(blaster)) => {
                    Some((blaster, drawn.foretold(event.by, entity.id)))
                }
                // Fists, claws and batons sound, with no effect.
                Some(Delivery::Unarmed | Delivery::Baton) => {
                    let at = Vec3::from_array(mind::chest(&player));
                    let mut rng = seed(entity.id.0, u32::from(event.sequence));
                    let met = (snapshot, &objects, catalog);
                    let ms = snapshot.time_ms as f32;
                    cues.extend(hit_sound(kotor, struck_by, met, (at, ms), &mut rng));
                    continue;
                }
                _ => continue,
            };
            let node = hitboxes
                .0
                .get(&entity.id)
                .and_then(|spots| spots[event.location as usize])
                .and_then(|node| places.get(node).ok())
                .map(|place| to_game * place.translation() / UNIT);
            let point = node.unwrap_or_else(|| Vec3::from_array(mind::chest(&player)));
            let toward = attacker
                .and_then(|a| a.player)
                .map(|a| Vec3::from_array(mind::chest(&a)) - point)
                .and_then(Vec3::try_normalize)
                .unwrap_or_else(|| Vec3::from_array(sim::math::angle_vectors(player.view).0));
            let mut rng = seed(entity.id.0, u32::from(event.sequence));
            let at = point + toward * SURFACE;
            let ms = snapshot.time_ms as f32;
            if let Some((blaster, foretold)) = bolt {
                let gun = attacker.map(|by| cast::weapon(by, &objects));
                // A hit foretold played its spark and sound already.
                if !foretold {
                    let base_item = gun.map_or(0, |gun| gun.base_item);
                    bolt_hit((cues, sparked), kotor, base_item, (at, ms));
                    drawn.hits[0] += 1;
                }
                // The trails are copied once, when a snapshot's first bolt
                // hit is met.
                let trails = trails.get_or_insert_with(|| drawn.trails.values().copied().collect());
                let trail = event
                    .by
                    .and_then(|by| bolt_hits::pick_trail(trails, by, ms, point));
                // With no trail, the line runs from the attacker's chest
                // (or the effect's place) to the hit.
                let (from, way) = trail.map_or_else(
                    || {
                        let chest = attacker.and_then(|a| a.player).map(|a| mind::chest(&a));
                        (chest.map_or(at, Vec3::from_array), -toward)
                    },
                    |trail| bolt_hits::line_of(trail, ms),
                );
                let record = BoltHit {
                    victim: entity.id,
                    by: event.by,
                    sequence: event.sequence,
                    ms: snapshot.time_ms,
                    location: event.location,
                    critical: event.result == Outcome::Critical,
                    power_blast: trail.is_some_and(|trail| trail.power),
                    sniper_shot: trail.is_some_and(|trail| trail.sniper),
                    killing: fighter.hp <= 0,
                    damage: event.damage,
                    max_hp: cast::sheet(entity, &objects).max_hp,
                    one_handed: trail
                        .map(|trail| trail.weapon)
                        .or(gun)
                        .is_none_or(|gun| gun.one_handed()),
                    from: from * UNIT,
                    way,
                    node: node.map(|node| node * UNIT),
                    tint: crate::weapons::handling(blaster).flash_tint,
                    armoured_head: hitboxes.1.contains(&entity.id),
                };
                // The light shows where the line passes the hit location.
                let spot = bolt_hits::nearest_on_line((from, way), point);
                drawn.pulses.push(Pulse {
                    at: spot * UNIT,
                    colour: record.tint,
                    strength: HIT_LIGHT_STRENGTH,
                    radius: HIT_LIGHT_RADIUS,
                    ms: snapshot.time_ms as f64,
                    lasts: HIT_LIGHT_MS,
                });
                records.0.push(record);
                continue;
            }
            let met = (snapshot, &objects, catalog);
            let round = round_hit(kotor, (attacker, entity), met, (at, ms), &mut rng);
            cues.extend(round.or_else(|| hit_sound(kotor, struck_by, met, (at, ms), &mut rng)));
            sparked.push(spark(HIT_SPARKS, at));
            drawn.hits[1] += 1;
        }
    }
    drawn
        .blocked
        .retain(|&(tick, _)| tick + 125 >= snapshot.tick);
    drawn.trim();
}

/// A block's effects at `at` (units): a blade's block, once a clash (both
/// its blades mark it), or a bolt's deflection, each facing whoever's blow
/// or shot it turned.
fn block(
    drawn: &mut Drawn,
    (event, at, ms): (&Event, [i32; 3], f32),
    kotor: Option<&WeaponSounds>,
    (cues, sparked): (&mut Vec<Cue>, &mut Vec<HookVisual>),
) {
    let point = Vec3::from_array(at.map(|v| v as f32));
    if event.result == Outcome::Deflected {
        sparked.push(spark(BOLT_DEFLECTED, point));
        drawn.pulses.push(Pulse {
            at: point * UNIT,
            colour: DEFLECT_LIGHT,
            strength: DEFLECT_STRENGTH,
            radius: DEFLECT_RADIUS,
            ms: f64::from(ms),
            lasts: DEFLECT_MS,
        });
        if let Some(kotor) = kotor {
            cues.push(Cue::at(kotor.deflected(), point, ms));
        }
        drawn.blocks_seen[1] += 1;
        return;
    }
    if drawn.blocked.contains(&(event.tick, at)) {
        return;
    }
    drawn.blocked.push((event.tick, at));
    sparked.extend([PARRY_SPARKS, CLASH_SPARKS].map(|row| spark(row, point)));
    drawn.blocks_seen[0] += 1;
}

/// KOTOR's sparks of `row` at `at` (units).
fn spark(row: u16, at: Vec3) -> HookVisual {
    HookVisual {
        row,
        place: Place::At(at * UNIT),
    }
}

/// The contact sparks of the own blades (I22 C20) at `now`, each kept to
/// answer for the authority's hit it foretells.
fn sparks(
    drawn: &mut Drawn,
    contacts: Vec<Contact>,
    (now, met, kotor): (f32, Met, Option<&WeaponSounds>),
    (cues, sparked): (&mut Vec<Cue>, &mut Vec<HookVisual>),
) {
    for contact in contacts {
        let mut rng = seed(contact.victim.0, (now / FRAME_MS) as u32);
        sparked.push(spark(HIT_SPARKS, contact.point));
        let (current, objects, _) = met;
        let by = cast::entity(current, contact.by);
        if let Some(victim) = cast::entity(current, contact.victim) {
            let delivery = by.map(|by| cast::sheet(by, objects).main_weapon().delivery);
            let struck_by = (delivery, by, victim);
            cues.extend(hit_sound(
                kotor,
                struck_by,
                met,
                (contact.point, now),
                &mut rng,
            ));
        }
        drawn.shown.push((contact.by, contact.victim, now));
        drawn.contacts.shown += 1;
    }
    drawn.trim();
}

/// A scene's melee blow's hit sound (one of the two fighting a round: its
/// clip, `blows`, begun within the round): KOTOR's, its attacker's row in
/// hand (`WeaponSounds::in_hand`, a lightsaber's too) for what `struck`
/// wears, as KOTOR's clips sound every weapon; none for any other blow.
fn round_hit(
    kotor: Option<&WeaponSounds>,
    (by, struck): (Option<&EntityState>, &EntityState),
    met: Met,
    (at, ms): (Vec3, f32),
    rng: &mut Rng,
) -> Option<Cue> {
    use sim::script::effects::blows;
    let (snapshot, objects, _) = met;
    let (kotor, by) = (kotor?, by?);
    let in_round = |entity: &EntityState| {
        entity.fighter.and_then(|f| f.acting).is_some_and(|acting| {
            blows::of(acting.animation).is_some()
                && snapshot.time_ms < acting.since + sim::combat::ROUND_MS
        })
    };
    if !in_round(by) && !in_round(struck) {
        return None;
    }
    let name = kotor.hit(kotor.in_hand(by, objects), struck, met, rng)?;
    Some(Cue::at(name, at, ms))
}

/// A blow's hit sound on `struck` at `at` (`docs/COMBAT.md`, "Sounds"): a
/// lightsaber's one of JA's three; any other weapon's (fists and claws
/// too) its `weaponsounds.2da` row's for what the struck wears
/// (`weapon_sounds`), the row by what `by` holds (else by the blow's
/// delivery: a melee weapon's `Blade`, the rest `Unarmed`, a saber
/// wielder's kick too).
fn hit_sound(
    kotor: Option<&WeaponSounds>,
    (delivery, by, struck): (Option<Delivery>, Option<&EntityState>, &EntityState),
    met: Met,
    (at, ms): (Vec3, f32),
    rng: &mut Rng,
) -> Option<Cue> {
    let (snapshot, objects, _) = met;
    let row = match delivery {
        Some(Delivery::Saber(_)) => None,
        _ => {
            let held = by.and_then(|by| kotor?.row(by, snapshot, objects));
            let delivered = if delivery == Some(Delivery::Melee) {
                BLADE_ROW
            } else {
                UNARMED_ROW
            };
            Some(held.or_else(|| kotor?.labelled(delivered)).unwrap_or(0))
        }
    };
    let name = match (row, kotor) {
        (Some(row), Some(kotor)) => kotor.hit(row, struck, met, rng)?,
        (Some(_), None) => return None,
        (None, _) => {
            let pick = (rng.random() * BLADE_HIT_SOUNDS.len() as f32) as usize;
            BLADE_HIT_SOUNDS[pick].to_string()
        }
    };
    Some(Cue::at(name, at, ms))
}
