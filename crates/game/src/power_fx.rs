//! The Force powers' and the items' sounds, from the presented snapshots:
//! JA's for the powers JA's rules drive, KOTOR's for KOTOR's own powers,
//! items, shields and grenades (`docs/COMBAT.md`, "Sounds"). Each is read
//! off what changed in a character between two snapshots:
//!
//! - Push and pull: a throw's wait starting with its hand out: KOTOR's
//!   Force Push sounds for both (KOTOR has no pull), its cast `v_useforce`
//!   and its push `v_imp_frcpush` in the body slot.
//! - Toggles (speed, protect, absorb, rage, sight, the mind trick) starting:
//!   JA's `speed`, `protect`, `absorb`, `rage`, `see`, `distract`; while one
//!   runs its loop is held at the character (`speedloop`, `protectloop`,
//!   `absorbloop`, `rageloop`, `seeloop`; the mind trick has none).
//!   Force Speed makes neither sound while a conversation is under way.
//! - Channels starting: lightning's `lightning`, drain's `drain` (body
//!   slot). Each hit lightning lands sounds one of `lightninghit1–3` one
//!   time in three on the struck; each drain, `drained` there. A gripped
//!   character sounds `grip` where it is every second it is held.
//! - A hit on a protected character: `protecthit`. A Force jump's start:
//!   `jump`. A heal (the power button pressed with Cure or Heal selected,
//!   paid): `heal` in the item slot.
//! - KOTOR's powers JA has no shape for (stun, Valor, Energy Resistance,
//!   Slow, Supress / Breach), cast with their hand out: KOTOR's cast sound
//!   (`spells.2da` `castsound`, `v_useforce`). A hold's own visual and
//!   its sound (a stun's `VFX_DUR_STUN`) are the script effects' view's
//!   (`script_fx`), as the state it stands for shows it.
//! - Items used: medpacs, antidotes and stims KOTOR's `gui_inject`, repair
//!   kits `gui_upgrade` (`castsound`), heard as the use lands: a medpac's
//!   or a stim's as the injector reaches the thigh, with its healing. A shield its script applied
//!   (`EffectForceShield`) sounds as its look (`script_fx`); one an item
//!   put up with no script its visual effect's on sound, its loop while it
//!   lasts, its off sound when it ends (red for the Sith and Mandalorian
//!   shields, blue for the rest).
//! - Grenades, thrown as JA's thermal detonator: JA's sounds for what JA's
//!   physics does and KOTOR has none for (`spells.2da` names no cast or
//!   projectile sound for them): `charge` as the grenade is primed (the
//!   arming click, `EV_WEAPON_CHARGE`) and the throw `fire` in the thrower's
//!   weapon slot; the readying of one (`Pack::readied`) `select`, JA's
//!   switch to the thermal detonator; while it lives `thermloop` held where it is, and
//!   `warning` half a second before it bursts. Each bounce and its landing:
//!   KOTOR's `grenadesnd.2da` sound for the surface met
//!   (`weapon_sounds::grenade_land`). Its burst: its visual effect's sound
//!   (`cb_gr_fragment`, …).
//!
//! KOTOR's sounds are named `k1/<resref>` (`sound::load_kotor`).

use std::collections::BTreeMap;

use audio::Channel;
use bevy::prelude::*;
use collision::{Contents, Extents};
use sim::buttons;
use sim::combat::force::{ForceState, Gesture, Power, Shapes};
use sim::combat::{Missile, Outcome, grenades};
use sim::{EntityState, Rebase, SimId, Snapshot};

use crate::fight_effects::FightDrawn;
use crate::grenade_view;
use crate::sim_host::{PresentedSnapshot, SceneSwap};
use crate::sound::{Cue, Cues, Hold, Loops};
use crate::weapon_sounds::WeaponSounds;

const UNIT: f32 = asset_ja::UNIT;
const FORCE: &str = "sound/weapons/force/";
/// JA's thermal detonator's sounds.
const CHARGE: &str = "sound/weapons/thermal/charge.wav";
const THROW: &str = "sound/weapons/thermal/fire.wav";
const FUSE_LOOP: &str = "sound/weapons/thermal/thermloop.wav";
const WARNING: &str = "sound/weapons/thermal/warning.wav";
/// JA's switch to the thermal detonator, played as a grenade is readied.
/// An install without it plays JA's switch to any weapon in its place
/// (`sound::Bank::stand_in`).
pub const SELECT: &str = "sound/weapons/thermal/select.wav";
pub const CHANGE: &str = "sound/weapons/change.wav";
/// KOTOR's Force Push: the cast (`spells.2da` `castsound`) and the push
/// (`VFX_IMP_FORCE_PUSH`'s `SoundImpact`).
const PUSH_CAST: &str = "v_useforce";
const PUSH: &str = "v_imp_frcpush";
/// How often a gripped character sounds the grip (ms).
const GRIP_EVERY_MS: u64 = 1000;

fn ja(name: &str) -> String {
    format!("{FORCE}{name}")
}

fn kotor(resref: &str) -> String {
    format!("k1/{resref}")
}

/// JA's Force sounds this plays.
pub fn sounds() -> Vec<String> {
    let mut names: Vec<String> = [
        "speed.wav",
        "protect.mp3",
        "absorb.mp3",
        "rage.wav",
        "see.wav",
        "distract.wav",
        "speedloop.wav",
        "protectloop.wav",
        "absorbloop.wav",
        "rageloop.wav",
        "seeloop.wav",
        "lightning.wav",
        "drain.wav",
        "drained.mp3",
        "grip.mp3",
        "protecthit.mp3",
        "jump.mp3",
        "heal.wav",
    ]
    .map(ja)
    .to_vec();
    names.extend((1..=3).map(|n| ja(&format!("lightninghit{n}.wav"))));
    names.extend([CHARGE, THROW, FUSE_LOOP, WARNING, SELECT, CHANGE].map(String::from));
    names
}

/// KOTOR's sounds this plays (resrefs).
pub fn kotor_sounds() -> Vec<&'static str> {
    let mut resrefs = vec![
        PUSH_CAST,
        PUSH,
        "gui_inject",
        "gui_upgrade",
        "gen_shieldbluon",
        "v_dur_shldblue",
        "gen_shieldbluoff",
        "gen_shieldredon",
        "v_dur_shldred",
        "gen_shieldredoff",
    ];
    resrefs.extend(GRENADES.iter().map(|&(_, sound)| sound));
    resrefs
}

/// Each grenade's burst (`spells.2da` row → its visual effect's sound).
const GRENADES: [(u16, &str); 9] = [
    (87, "cb_gr_fragment"),
    (88, "cb_gr_stun"),
    (89, "cb_gr_thermal"),
    (90, "cb_gr_poison"),
    (91, "cb_gr_sonic"),
    (92, "cb_gr_sticky"),
    (93, "cb_gr_cryoban"),
    (94, "cb_gr_plasma"),
    (95, "cb_gr_ion"),
];

/// An item's use (`spells.2da` row): its cast sound, or a shield's on,
/// loop and off sounds.
enum ItemSound {
    Cast(&'static str),
    Shield([&'static str; 3]),
    None,
}

fn item_sound(row: u16) -> ItemSound {
    const BLUE: [&str; 3] = ["gen_shieldbluon", "v_dur_shldblue", "gen_shieldbluoff"];
    const RED: [&str; 3] = ["gen_shieldredon", "v_dur_shldred", "gen_shieldredoff"];
    match row {
        64..=67 | 69..=77 | 129 => ItemSound::Cast("gui_inject"),
        84 | 127 | 128 => ItemSound::Cast("gui_upgrade"),
        // The Sith and Mandalorian shields (100, 104) are red.
        100 | 104 => ItemSound::Shield(RED),
        99..=107 => ItemSound::Shield(BLUE),
        _ => ItemSound::None,
    }
}

pub struct PowerFxPlugin;

pub(crate) fn uninstall(world: &mut World) {
    if let Some(mut powers) = world.get_resource_mut::<Powers>() {
        *powers = Powers::default();
    }
}

/// What a character's Force and pack were at its last snapshot.
#[derive(Clone, Copy)]
struct Seen {
    force: ForceState,
    fp: i32,
    last_use: (u16, u64),
    /// A grenade primed: its button held for the priming time
    /// (`sim::combat::grenades::primed`).
    primed: bool,
    /// The use under way (`Pack::using`): its row and when it ends.
    using: Option<(u16, u64)>,
    /// When that use lands (`items::lands_at`), and the snapshot's time.
    lands: Option<u64>,
    at: u64,
    /// A grenade readied (`Pack::readied`).
    readied: bool,
    shield: Option<u16>,
    next_event: u16,
    /// When a grip on it last sounded.
    grip_sounded: u64,
}

/// The latest Heal cast heard (sim ms), by anyone: the screen's Force
/// vignette starts when the player's health rises close to it
/// (`stim_fx::StimFx`).
#[derive(Resource, Default, Debug)]
pub(crate) struct HealsCast {
    pub last: Option<u64>,
    /// When each character last cast a Force power on itself (sim ms). That
    /// is a toggled power started (Force Speed, Force Aura and its line,
    /// Resist Force and its line, Fury, Force Sight), or one of these paid
    /// for: Force Valor, Energy Resistance, or a power from its own menu that
    /// only a script casts (Battle Meditation, the barriers, Breath Control,
    /// Revitalize). The screen's Force vignette shows when the player casts
    /// one (`stim_fx::StimFx`).
    pub buffs: BTreeMap<SimId, u64>,
}

/// The characters that cast a Force power in the snapshots presented this
/// frame, as `changes` heard each cast: the pad shakes as the player's own
/// character casts (`pad::forced`). It holds only the latest frame's.
#[derive(Resource, Default)]
pub struct ForceCasts(pub Vec<SimId>);

#[derive(Resource, Default)]
struct Powers {
    seen: BTreeMap<SimId, Seen>,
    /// A Heal cast heard this frame (sim ms), for `HealsCast`.
    heal_cast: Option<u64>,
    /// The powers cast on themselves heard this frame, for
    /// `HealsCast::buffs`.
    buffs: BTreeMap<SimId, u64>,
    /// The characters that cast a Force power this frame, for `ForceCasts`.
    casts: Vec<SimId>,
    /// Grenades in flight as last seen, and when.
    lobs: BTreeMap<SimId, Missile>,
    lobs_ms: u64,
    generation: u32,
    /// The session's rule book (`sim_host::LiveRules`), so a use sounds as
    /// the simulation lands it (`items::lands_at_with_rules`). `None` reads
    /// the defaults.
    rules: Option<std::sync::Arc<rules::RuleBook>>,
}

impl Plugin for PowerFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Powers>()
            .init_resource::<HealsCast>()
            .init_resource::<ForceCasts>()
            .add_systems(
                PostUpdate,
                sound
                // Only in a session (the menu waits without one).
                .run_if(resource_exists::<crate::sim_host::PresentedSnapshot>)
                .after(bevy::transform::TransformSystems::Propagate)
                .before(FightDrawn),
            );
    }
}

fn sound(
    presented: Res<PresentedSnapshot>,
    swap: Res<SceneSwap>,
    mut powers: ResMut<Powers>,
    live: Option<Res<crate::sim_host::LiveRules>>,
    (mut cues, mut loops, mut heals): (ResMut<Cues>, ResMut<Loops>, ResMut<HealsCast>),
    mut casts: ResMut<ForceCasts>,
    tables: Option<Res<WeaponSounds>>,
) {
    let powers = &mut *powers;
    if swap.generation != powers.generation {
        match swap.step_since(powers.generation) {
            Some(step) => {
                for missile in powers.lobs.values_mut() {
                    missile.rebase(step.way);
                }
            }
            None => {
                *powers = Powers::default();
                heals.last = None;
                heals.buffs.clear();
            }
        }
        powers.generation = swap.generation;
    }
    powers.rules = live.map(|live| std::sync::Arc::clone(&live.0));
    for snapshot in &presented.1 {
        let channels: BTreeMap<SimId, Power> = snapshot
            .entities
            .iter()
            .filter_map(|e| Some((e.id, e.fighter.as_ref()?.force.channel?.power)))
            .collect();
        let library = swap.level.scripts().map(|library| &**library);
        let shapes = Shapes::of(library);
        for entity in &snapshot.entities {
            changes(
                powers,
                entity,
                (snapshot, shapes, library),
                &channels,
                &mut cues.0,
            );
        }
        grenades(
            powers,
            snapshot,
            (&swap.level, tables.as_deref()),
            &mut cues.0,
        );
    }
    if let Some(cast) = powers.heal_cast.take() {
        heals.last = Some(cast);
    }
    heals.buffs.append(&mut powers.buffs);
    casts.0 = std::mem::take(&mut powers.casts);
    let current = presented.0.current();
    for entity in &current.entities {
        if let Some(missile) = entity.missile.filter(|m| m.lob.is_some()) {
            let at = Vec3::from_array(missile.at(current.time_ms));
            loops.0.push(Hold {
                who: Some(u64::from(entity.id.0)),
                ..Hold::at(FUSE_LOOP.to_string(), at)
            });
        }
    }
    // Borrowed, not copied: a fighter is large, and every entity is looked
    // at each frame.
    let talking = current.talk.here().next().is_some();
    for entity in &current.entities {
        let Some(f) = entity.fighter.as_ref().filter(|f| f.alive()) else {
            continue;
        };
        let at = place(entity);
        let now = current.time_ms;
        let force = &f.force;
        let running = [
            (force.speed_until, "speedloop.wav"),
            (force.protect_until, "protectloop.wav"),
            (force.absorb_until, "absorbloop.wav"),
            (force.rage_until, "rageloop.wav"),
            (force.sight_until, "seeloop.wav"),
        ];
        for (until, name) in running {
            if until > now && !(talking && name == "speedloop.wav") {
                loops.0.push(Hold {
                    who: Some(u64::from(entity.id.0)),
                    ..Hold::at(ja(name), at)
                });
            }
        }
        if let Some(shield) = f.pack.shield.filter(|s| s.until > now)
            && let ItemSound::Shield([_, hum, _]) = item_sound(shield.row)
        {
            loops.0.push(Hold {
                who: Some(u64::from(entity.id.0)),
                ..Hold::at(kotor(hum), at)
            });
        }
    }
}

fn place(entity: &EntityState) -> Vec3 {
    Vec3::from_array(entity.position) / UNIT
}

/// A sound of `entity`'s in `channel`, going with it.
fn on(entity: &EntityState, name: String, channel: Channel, ms: f32) -> Cue {
    Cue {
        entity: Some(entity.id),
        channel,
        follows: true,
        ..Cue::at(name, place(entity), ms)
    }
}

/// A sound where `entity` is now, as the game's predefined sounds (`G_PreDefSound`).
fn at(entity: &EntityState, name: String, ms: f32) -> Cue {
    Cue {
        entity: Some(entity.id),
        ..Cue::at(name, place(entity), ms)
    }
}

/// Whether a push (`false`) or a pull (`true`) was cast between `was` and
/// `now`: the throws' wait starting, with its hand out.
pub fn thrown(was: &ForceState, now: &ForceState) -> Option<bool> {
    match now.hand {
        Some((gesture @ (Gesture::Push | Gesture::Pull), _))
            if now.push_pull_ready > was.push_pull_ready =>
        {
            Some(gesture == Gesture::Pull)
        }
        _ => None,
    }
}

fn started(until: u64, before: u64, now: u64) -> bool {
    until > now && before <= now && until != before
}

/// What changed for one character since its last snapshot. `shapes` are
/// the level's mod power shapes, so that a mod's heal sounds as Heal does.
fn changes(
    powers: &mut Powers,
    entity: &EntityState,
    (snapshot, shapes, library): (&Snapshot, &Shapes, Option<&sim::script::Library>),
    channels: &BTreeMap<SimId, Power>,
    cues: &mut Vec<Cue>,
) {
    let Some(f) = entity.fighter.as_ref() else {
        return;
    };
    let now = snapshot.time_ms;
    let ms = now as f32;
    let force = f.force;
    let rules = powers.rules.as_deref().unwrap_or(&rules::DEFAULTS);
    let mut seen = Seen {
        force,
        fp: f.fp,
        last_use: f.pack.last,
        primed: (f.pack.charging_from).is_some_and(|from| {
            sim::combat::grenades::primed_with_rules(now.saturating_sub(from), rules)
        }),
        using: f.pack.using,
        lands: sim::combat::items::lands_at_with_rules(&f.pack, rules),
        at: now,
        readied: f.pack.readied == sim::combat::items::Readied::On,
        shield: f.pack.shield.filter(|s| s.until > now).map(|s| s.row),
        next_event: f.next_event,
        grip_sounded: 0,
    };
    let Some(before) = powers.seen.get(&entity.id).copied() else {
        powers.seen.insert(entity.id, seen);
        return;
    };
    seen.grip_sounded = before.grip_sounded;
    let was = before.force;
    let mut rng = crate::view_rng::ja_seed(entity.id.0, snapshot.tick as u32);
    let mut cast = false;

    // Push and pull: KOTOR's Force Push cast and its push, for both (KOTOR
    // has no pull).
    if thrown(&was, &force).is_some() {
        cues.push(on(entity, kotor(PUSH_CAST), Channel::Auto, ms));
        cues.push(on(entity, kotor(PUSH), Channel::Body, ms));
        cast = true;
    }
    // Toggles.
    let toggles = [
        (
            force.speed_until,
            was.speed_until,
            "speed.wav",
            Channel::Body,
        ),
        (force.sight_until, was.sight_until, "see.wav", Channel::Auto),
        (
            force.trick_until,
            was.trick_until,
            "distract.wav",
            Channel::Auto,
        ),
        (force.rage_until, was.rage_until, "rage.wav", Channel::Auto),
    ];
    // Force Speed makes no sound in a conversation.
    let talking = snapshot.talk.here().next().is_some();
    for (until, before_until, name, channel) in toggles {
        if started(until, before_until, now) && !(talking && name == "speed.wav") {
            cues.push(on(entity, ja(name), channel, ms));
            cast = true;
        }
    }
    for (until, before_until, name) in [
        (force.protect_until, was.protect_until, "protect.mp3"),
        (force.absorb_until, was.absorb_until, "absorb.mp3"),
    ] {
        if started(until, before_until, now) {
            cues.push(at(entity, ja(name), ms));
            cast = true;
        }
    }
    // Channels.
    let channel = force.channel.map(|c| (c.power, c.from));
    if let Some((power, from)) = channel
        && was.channel.map(|c| (c.power, c.from)) != Some((power, from))
    {
        let name = match power {
            Power::Lightning => Some("lightning.wav"),
            Power::Drain => Some("drain.wav"),
            _ => None,
        };
        if let Some(name) = name {
            cues.push(on(entity, ja(name), Channel::Body, ms));
        }
        cast = true;
    }
    // Gripped.
    if force.gripped_by.is_some() && now >= seen.grip_sounded + GRIP_EVERY_MS {
        cues.push(at(entity, ja("grip.mp3"), ms));
        seen.grip_sounded = now;
    }
    // A Force jump.
    if force.jumping && !was.jumping {
        cues.push(at(entity, ja("jump.mp3"), ms));
    }
    // KOTOR's own powers: a hand out, paid for, with nothing else to show
    // for it (a counter's hand is not paid).
    let hand_new = force.hand.map(|(_, until)| until) != was.hand.map(|(_, until)| until)
        && force.hand.is_some_and(|(_, until)| until > now);
    if hand_new && !cast && f.fp < before.fp {
        cues.push(on(entity, kotor(PUSH_CAST), Channel::Auto, ms));
        cast = true;
    }
    // A heal: the power button pressed with a heal selected, paid. The
    // bar pays for more than powers (a saber's or a blaster's special, a
    // throw, protect's absorbing), so its fall alone is no heal.
    let pressed = force.held & !was.held & buttons::FORCE_POWER != 0;
    let healing = shapes
        .of_row(f.last_command.force)
        .is_some_and(|(power, _)| power == Power::Heal);
    if f.fp < before.fp && pressed && healing && !cast {
        cues.push(on(entity, ja("heal.wav"), Channel::Item, ms));
        cast = true;
    }
    // A Heal cast, for the screen's Force Heal effect (`HealsCast`): paid
    // with a heal selected, as its hand goes out or its button is pressed.
    // Taken whichever sound it made: a Heal puts its hand out, so the
    // KOTOR cast above usually claims it first. Only the party's Heal can
    // land on the player: an enemy healing itself is not taken.
    if f.fp < before.fp && healing && (hand_new || pressed) && sim::party_member(entity) {
        powers.heal_cast = Some(now);
    }
    // A power cast on itself, for the screen's Force vignette
    // (`HealsCast::buffs`). A toggled power counts as it starts, or as it is
    // cast again at another rank, but not as it is turned off. Force Valor,
    // Energy Resistance and a power from its own menu that only a script
    // casts count once paid for, as a Heal does. Mind Trick is left out,
    // because it works on others.
    let raised = |until: u64, before: u64| until > now && until > before;
    let toggled = raised(force.speed_until, was.speed_until)
        || raised(force.protect_until, was.protect_until)
        || raised(force.absorb_until, was.absorb_until)
        || raised(force.rage_until, was.rage_until)
        || raised(force.sight_until, was.sight_until);
    let row = f.last_command.force;
    let blessing = match shapes.of_row(row) {
        Some((power, _)) => matches!(power, Power::Valor | Power::Resist),
        None => library.is_some_and(|library| library.offered(row) == sim::script::Menu::Friendly),
    };
    if toggled || (f.fp < before.fp && blessing && (hand_new || pressed)) {
        powers.buffs.insert(entity.id, now);
        cast = true;
    }
    // Hits on it: lightning, drain, protect.
    let fresh = f.next_event.wrapping_sub(before.next_event);
    for event in f.events.iter().flatten() {
        let struck = matches!(
            event.result,
            Outcome::Hit | Outcome::Critical | Outcome::Automatic
        );
        if event.sequence.wrapping_sub(before.next_event) >= fresh || !struck {
            continue;
        }
        match event.by.and_then(|by| channels.get(&by)) {
            Some(Power::Lightning) if event.weapon.is_none() => {
                if rng.roll_between(0, 2) == 0 {
                    let name = format!("lightninghit{}.wav", rng.roll_between(1, 3));
                    cues.push(on(entity, ja(&name), Channel::Body, ms));
                }
            }
            Some(Power::Drain) if event.weapon.is_none() => {
                cues.push(at(entity, ja("drained.mp3"), ms));
            }
            _ => {}
        }
        if force.protect_until > now {
            cues.push(at(entity, ja("protecthit.mp3"), ms));
        }
    }
    // A grenade readied: JA's switch to the thermal detonator.
    if seen.readied && !before.readied {
        cues.push(on(entity, SELECT.to_string(), Channel::Weapon, ms));
    }
    // A grenade's arming click, as the thumb flicks its switch on: the
    // moment the grenade is primed.
    if seen.primed && !before.primed {
        cues.push(on(entity, CHARGE.to_string(), Channel::Weapon, ms));
    }
    // Items.
    if seen.last_use != before.last_use && seen.last_use.1 != 0 {
        // A wrist launcher's shot makes no sound of its own (TSL's: the
        // projectile's model and its burst are heard).
        let row = seen.last_use.0;
        if grenades::is_grenade(row) && !grenades::homing(row) {
            cues.push(on(entity, THROW.to_string(), Channel::Weapon, ms));
        }
        match item_sound(row) {
            ItemSound::Shield([on_sound, ..]) => {
                cues.push(on(entity, kotor(on_sound), Channel::Item, ms));
            }
            // Classic consumable uses stamp `pack.last` at their impact
            // threshold (or immediately for inventory instant uses) without
            // staging `pack.using`, so play their cast sound (`gui_inject` for
            // medpacs and stims, `gui_upgrade` for repair kits) when
            // `pack.last` advances.
            ItemSound::Cast(resref) if seen.using.is_none() => {
                cues.push(on(entity, kotor(resref), Channel::Item, ms));
            }
            _ => {}
        }
    }
    // An injection or a repair kit sounds as it lands, not as it begins: a
    // medpac's or a stim's as the hand drives the injector into the thigh
    // (`sim::combat::items::impact_ms`), with its healing or its effect. A
    // use broken off before then is not heard.
    if let Some((row, until)) = before.using
        && let Some(lands) = before.lands
        && before.at < lands
        && now >= lands
        && f.alive()
        && (seen.using == before.using || (seen.using.is_none() && until <= now))
        && let ItemSound::Cast(resref) = item_sound(row)
    {
        cues.push(on(entity, kotor(resref), Channel::Item, ms));
    }
    if let Some(row) = before.shield
        && seen.shield.is_none()
        && let ItemSound::Shield([.., off]) = item_sound(row)
    {
        cues.push(on(entity, kotor(off), Channel::Item, ms));
    }
    if cast {
        powers.casts.push(entity.id);
    }
    powers.seen.insert(entity.id, seen);
}

/// The grenades in `snapshot`: one that bounced or came to rest since
/// the last lands there, one whose warning came sounds it, and one gone
/// burst where it was last seen.
fn grenades(
    powers: &mut Powers,
    snapshot: &Snapshot,
    (level, tables): (&sim::Level, Option<&WeaponSounds>),
    cues: &mut Vec<Cue>,
) {
    let now = snapshot.time_ms;
    let ms = now as f32;
    let flying: BTreeMap<SimId, Missile> = snapshot
        .entities
        .iter()
        .filter_map(|e| Some((e.id, e.missile.filter(|m| m.lob.is_some())?)))
        .collect();
    for (id, missile) in &flying {
        let at = Vec3::from_array(missile.at(now));
        let warning = missile.until_ms.saturating_sub(grenade_view::WARNING_MS);
        if (powers.lobs_ms..now).contains(&warning) {
            cues.push(Cue::at(WARNING.to_string(), at, ms));
        }
        let Some(was) = powers.lobs.get(id) else {
            continue;
        };
        if was.from_ms == missile.from_ms {
            continue;
        }
        // The surface met: along the way it came in, through where it
        // bounced.
        let base = Vec3::from_array(missile.base);
        let way = Vec3::from_array(was.velocity_at(missile.from_ms)).normalize_or(Vec3::NEG_Z);
        let states = level.states_in(snapshot);
        let met = level.with_unremembered(states.as_deref(), |world| {
            world.trace(
                ((base - way * 2.0) * UNIT).to_array(),
                ((base + way * 2.0 * grenades::HALF_SIZE) * UNIT).to_array(),
                &Extents::POINT,
                Contents::SOLID,
            )
        });
        let material = if met.fraction < 1.0 {
            met.surface.material
        } else {
            0
        };
        if let Some(name) = tables.and_then(|tables| tables.grenade_land(material)) {
            cues.push(Cue::at(name, base, ms));
        }
    }
    for (id, missile) in &powers.lobs {
        if flying.contains_key(id) {
            continue;
        }
        let row = missile.lob.map_or(0, |lob| lob.row);
        if let Some(&(_, sound)) = GRENADES.iter().find(|(r, _)| *r == row) {
            let at = Vec3::from_array(missile.at(powers.lobs_ms));
            cues.push(Cue::at(kotor(sound), at, ms));
        }
    }
    powers.lobs = flying;
    powers.lobs_ms = now;
}

/// Which Heal casts the screen's Force Heal effect hears (`HealsCast`),
/// one case each, as (case, heard). A companion's Heal must be heard as
/// the player's own is, because a party member's Heal also heals the
/// player. The companion here is the arena's body under another id,
/// casting the way its mind casts (`world::minds::cast_into`): the power
/// button pressed with Heal's row chosen, its Force points paid. A Force
/// point fall with another power chosen, and a press of Heal that is not
/// paid, are not heard. Neither is an enemy's Heal, which heals only the
/// enemy: the same body cast as an area's creature led by no one.
#[cfg(feature = "probes")]
pub(crate) fn heals_heard() -> Result<Vec<(&'static str, bool)>, String> {
    use sim::combat::spells::FORCE_POWER_HEAL;
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|error| error.to_string())?;
    let first = world.snapshot();
    let body = *first.body(sim::Seat(0)).ok_or("the arena has no body")?;
    // The body as an area's creature, not a seat's player: led by the
    // player's seat it is a companion, and led by no one an enemy.
    let mut creature = body;
    creature.id = SimId(body.id.0 + 1000);
    creature.player = None;
    creature.kind = sim::Kind::Object(sim::module::ObjectKind::Creature, 0);
    let mut fighter = creature.fighter.ok_or("the arena's body is no fighter")?;
    fighter.fp = 5000;
    fighter.force.held = 0;
    fighter.last_command = sim::Command::default();
    // (case, row, Force points paid, a companion, heard)
    let cases: [(&'static str, u16, i32, bool, bool); 4] = [
        ("companion casts Heal", FORCE_POWER_HEAL, 1000, true, true),
        ("companion pays for another power", 0, 1000, true, false),
        (
            "companion presses Heal, unpaid",
            FORCE_POWER_HEAL,
            0,
            true,
            false,
        ),
        (
            "enemy casts Heal on itself",
            FORCE_POWER_HEAL,
            1000,
            false,
            false,
        ),
    ];
    let shapes = Shapes::of(None);
    let mut heard = Vec::new();
    for (case, row, paid, party, _) in cases {
        let mut powers = Powers::default();
        let mut cues = Vec::new();
        let channels = BTreeMap::new();
        let mut snapshot = first.clone();
        let mut fighter = fighter;
        fighter.mind.leader = party.then_some(sim::Seat(0));
        let mut before = creature;
        before.fighter = Some(fighter);
        snapshot.entities = vec![before];
        changes(
            &mut powers,
            &before,
            (&snapshot, shapes, None),
            &channels,
            &mut cues,
        );
        let mut after = before;
        let mut cast = fighter;
        cast.fp -= paid;
        cast.force.held = buttons::FORCE_POWER;
        cast.last_command.force = row;
        cast.last_command.buttons |= buttons::FORCE_POWER;
        after.fighter = Some(cast);
        snapshot.time_ms += 50;
        snapshot.entities = vec![after];
        changes(
            &mut powers,
            &after,
            (&snapshot, shapes, None),
            &channels,
            &mut cues,
        );
        heard.push((case, powers.heal_cast.is_some()));
    }
    let wanted: Vec<_> = cases
        .iter()
        .map(|(case, .., heard)| (*case, *heard))
        .collect();
    if heard == wanted {
        Ok(heard)
    } else {
        Err(format!("heard {heard:?}, wanted {wanted:?}"))
    }
}

/// Which casts the screen's Force Vignette hears as a Force power cast on
/// oneself (`HealsCast::buffs`), one case each, as (case, heard). Force
/// Speed started and Force Valor paid for are heard. Force Speed turned
/// off, Drain Life paid for (it works on the one drained, though it heals
/// the caster) and a Heal (heard as a Heal instead) are not.
#[cfg(feature = "probes")]
pub(crate) fn buffs_heard() -> Result<Vec<(&'static str, bool)>, String> {
    use sim::combat::spells::{FORCE_POWER_DRAIN_LIFE, FORCE_POWER_FORCE_VALOR, FORCE_POWER_HEAL};
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|error| error.to_string())?;
    let first = world.snapshot();
    let body = *first.body(sim::Seat(0)).ok_or("the arena has no body")?;
    let mut fighter = body.fighter.ok_or("the arena's body is no fighter")?;
    fighter.fp = 5000;
    fighter.force.held = 0;
    fighter.force.speed_until = 0;
    fighter.last_command = sim::Command::default();
    let now = first.time_ms + 50;
    // (case, row, Force points paid, Force Speed's end before and after,
    // heard)
    type Case = (&'static str, u16, i32, (u64, u64), bool);
    let cases: [Case; 5] = [
        ("Force Speed started", 0, 0, (0, now + 5000), true),
        ("Force Speed turned off", 0, 0, (now + 5000, 0), false),
        (
            "Force Valor paid for",
            FORCE_POWER_FORCE_VALOR,
            1000,
            (0, 0),
            true,
        ),
        (
            "Drain Life paid for",
            FORCE_POWER_DRAIN_LIFE,
            1000,
            (0, 0),
            false,
        ),
        ("Heal paid for", FORCE_POWER_HEAL, 1000, (0, 0), false),
    ];
    let shapes = Shapes::of(None);
    let mut heard = Vec::new();
    for (case, row, paid, (speed_before, speed_after), _) in cases {
        let mut powers = Powers::default();
        let mut cues = Vec::new();
        let channels = BTreeMap::new();
        let mut snapshot = first.clone();
        let mut before = body;
        let mut was = fighter;
        was.force.speed_until = speed_before;
        before.fighter = Some(was);
        snapshot.entities = vec![before];
        changes(
            &mut powers,
            &before,
            (&snapshot, shapes, None),
            &channels,
            &mut cues,
        );
        let mut after = before;
        let mut cast = was;
        cast.fp -= paid;
        cast.force.speed_until = speed_after;
        if row != 0 {
            cast.force.held = buttons::FORCE_POWER;
            cast.last_command.force = row;
            cast.last_command.buttons |= buttons::FORCE_POWER;
        }
        after.fighter = Some(cast);
        snapshot.time_ms = now;
        snapshot.entities = vec![after];
        changes(
            &mut powers,
            &after,
            (&snapshot, shapes, None),
            &channels,
            &mut cues,
        );
        heard.push((case, powers.buffs.contains_key(&body.id)));
    }
    let wanted: Vec<_> = cases
        .iter()
        .map(|(case, .., heard)| (*case, *heard))
        .collect();
    if heard == wanted {
        Ok(heard)
    } else {
        Err(format!("heard {heard:?}, wanted {wanted:?}"))
    }
}
