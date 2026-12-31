//! KOTOR's scripted animations on a retargeted body: what a script's
//! `ActionPlayAnimation` plays (`sim::combat::idle::Acting`), drawn as the
//! body's own KOTOR clip over its JA pose.
//!
//! - The clip for an `ANIMATION_…` constant has a name that the scripts' body
//!   models, other than a creature model, play it under, the
//!   table the sim times them by (`clips`); those left unnamed are
//!   not drawn. A droid's or a beast's own clips (`cast::Clips`) take a
//!   creature model's `c…` name first (`viewer::scripted_clips`).
//! - A looping one loops for the script's time, a fire-and-forget one
//!   plays once to its end; either takes over as reone has KOTOR's clips
//!   do, from a quarter second before its transition time, that pose
//!   blended in over the quarter second, then on from there (`BLEND_IN`),
//!   and fades back out over its transition time.
//! - Moving, fighting or dying breaks it off (while a conversation holds
//!   the world only dying does: the sim's queue ends it, S7), and a
//!   script's stopping or replacing it ends it; it fades out from there.
//! - A death in place (`sim::combat::death::in_place`: in a scene, to a
//!   story's blow) plays the body's own dying clip (`die`, a creature
//!   model's `cdie`) where it stands and holds its last frame: the body lies
//!   as it ends, not as a ragdoll (`cast::dying_in_place`).
//! - A round's blow (`sim::script::effects::blows`) draws the
//!   `animations.2da` rows the sim chose (`sim::combat::rounds`, as K1's
//!   executable picks them): the attacker's swing (`c3a2`, `g1a1`), its
//!   target's answer (`c3d2`, `g2r1`), each its row's own clip
//!   (`stance_of`). Such a clip plays to its end whatever the body does,
//!   a fight included, until it crosses the floor (`kept_on`): a gunner a
//!   script runs on draws its legs' run, not its last shot or flinch slid
//!   along, nor the ready stance held between rounds.
//! - Seats' bodies draw what the engine plays on them: KOTOR's animations
//!   for disarming, recovering and setting a mine (`sim::traps::animations`)
//!   and for Security on a door or a container (`sim::locks::animations`).
//! - A grenade's charge and throw draw KOTOR's `throwgren` over the upper
//!   body (`Throw`): the hand drawn back while the button is held, brought
//!   over the head as the grenade leaves, then the clip played out.
//! - A stun baton's swings (`sim::world::strikes::baton_swing`) draw KOTOR's
//!   `g1a1` and `g1a2` over the upper body (`BatonSwings`), each new swing
//!   blended in over the last.
//! - While one `animations.2da` marks `hideequippeditems` plays (an
//!   injection, Security, a mine's), the weapons in hand are not drawn
//!   (`hides_items`, `weapons::armed`), as KOTOR has them.

use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use bevy::prelude::*;
use sim::combat::Fighter;
use sim::combat::death::DIE;
use sim::combat::fighter::Fists;
use sim::combat::idle::{Acting, ActingOrigin, FIRE_AND_FORGET};
use sim::combat::saber::Change;
use sim::script::effects::blows;

use crate::scene::Animator;

/// A wield's ready stance, by wield number added (`ready`); a creature
/// model's own one (`creadyr`) at `READY` itself.
pub const READY: u16 = 4000;
/// `ANIMATION_LOOPING_READY` (a line's `AnimList` 10148, the conversations'
/// `Ready`): no clip of its own, it plays its body's ready stance, as reone
/// names it (by the creature's wield type):
/// `g<wield>r1`, a creature model's `creadyr` (`stance_of`).
pub const LOOPING_READY: u16 = 19;
/// `ANIMATION_LOOPING_TALK_NORMAL` (`tlknorm`): what a conversation's
/// speaker plays standing where nothing else plays on it (`cast::talking`).
pub const LOOPING_TALK_NORMAL: u16 = 5;
/// `ANIMATION_LOOPING_PAUSE` (`pause1`): what a body stands in.
pub const LOOPING_PAUSE: u16 = 0;
/// How long (ms) after an animation begins its body's motion does not
/// break it off: the stop of a run that brought it there.
const SETTLE_MS: f64 = 400.0;

/// The frame a scripted clip's blend is reckoned at (seconds): the engine's
/// blend steps by the frame (`blended_in`), so its speed goes with the frame
/// rate [verify the rate the games were tuned at].
const BLEND_FRAME: f32 = 1.0 / 60.0;

/// What the engine plays on a body that scripts do not, and the clip's
/// name: a skill's use on a mine (`sim::traps::animations`) and on a lock
/// (`sim::locks::animations`), a grenade's throw, and the dying clip of a
/// death in place (`sim::combat::death::in_place`).
const ENGINE_CLIPS: &[(u16, &str)] = &[
    (sim::traps::animations::DISARM, "disablemine"),
    (sim::traps::animations::RECOVER, "disablemine"),
    (sim::traps::animations::SET, "setmine"),
    (sim::locks::animations::DOOR, "unlockdr"),
    (sim::locks::animations::PLACEABLE, "unlockcntr"),
    (THROW, "throwgren"),
    (LAUNCH, "b11a3"),
    (DIE, "die"),
    (WHIRLWIND, "whirlwind"),
    (DAZED, "pausepsn"),
    (ASLEEP, "sleep"),
    (PARALYZED, "paralyzed"),
    (DISABLED, "disabled"),
];

/// The constants a body has a clip for, and the clip's name: the scripts'
/// `ANIMATION_…` constants and the conversations' own clips
/// (`asset_odyssey::creature::scripted_clips`, the table the sim's lengths
/// are read by), the engine's own and a Force power's casting.
pub fn clips() -> impl Iterator<Item = (u16, &'static str)> {
    asset_odyssey::creature::scripted_clips()
        .chain(ENGINE_CLIPS.iter().copied())
        .chain(asset_odyssey::creature::CAST_CLIPS.iter().copied())
}

/// Whether `animation` plays its clip once to its end, whatever its time:
/// a fire-and-forget constant or an engine clip below
/// `creature::LOOPED`, or an animation of a mod that does not loop; the rest
/// loop for their time.
fn plays_once(animation: u16) -> bool {
    (FIRE_AND_FORGET..asset_odyssey::creature::LOOPED).contains(&animation)
        || kjk_anim::plays_once(animation)
}

/// How long (ms) a body shows `acting`, a clip of `length` with its
/// `transition` (`shown`): a once-through to its end, held there for the
/// rest of its time, and half its transition's fade (`plays_once`); a loop
/// its time and its transition's fade. A round's ready stance holds for the
/// blow's time after its clip (`ready`).
pub fn shows_ms(acting: &Acting, length: f32, transition: f32) -> f64 {
    let fade = f64::from(transition) * 1000.0;
    if plays_once(acting.animation) && blows::of(acting.animation).is_none() {
        once_ms(acting, length) + fade / 2.0
    } else {
        f64::from(acting.ms) + fade
    }
}

/// How long (ms) a clip of `length` played once by `acting` stays whole:
/// to its end, and held on its last frame while its action lasts (a
/// conversation line's sink in `101awake` lies at the tank's floor until the
/// line is over, not stood back up), as `Gob::Animate` leaves a clip that
/// does not loop on its last frame until another is set.
fn once_ms(acting: &Acting, length: f32) -> f64 {
    let clip = f64::from(length) * 1000.0;
    if acting.ms == u32::MAX {
        clip
    } else {
        clip.max(f64::from(acting.ms))
    }
}

/// How late (ms) after a looped clip's time is up the same animation may be
/// played again and carry it on rather than begin it anew (`Shows::follow`):
/// a conversation's lines play a participant's loop line after line.
const CARRIED_MS: u64 = 100;

/// What a body shows of `scripted` (what it plays as `cast::drawn_acting`
/// has it) and of `talk` (its talk as a conversation's speaker,
/// `cast::talking`): the talk where nothing plays, or where what plays is
/// played once and has reached its clip's end (of those `bound`, by
/// `wield`), as reone's speaker talks on once a line's gesture is done
/// (`Creature::updateModelAnimation`); else what plays.
pub fn or_talk(
    scripted: Option<Acting>,
    talk: Option<Acting>,
    (bound, wield): (&Bound, u8),
    ms: f64,
) -> Option<Acting> {
    let Some(talk) = talk else {
        return scripted;
    };
    let done = |acting: &Acting| {
        let clip = clip_for(bound, acting.animation, wield);
        plays_once(acting.animation)
            && clip.is_some_and(|animator| {
                ms >= acting.since as f64 + f64::from(animator.length()) * 1000.0
            })
    };
    match scripted {
        Some(acting) if acting.playing(ms as u64) && !done(&acting) => Some(acting),
        _ => Some(talk),
    }
}

/// `ANIMATION_LOOPING_SIT_CHAIR`: how a character sits in a seat whose pose the
/// character's model does not have.
const SIT_CHAIR: u16 = 36;

/// What a character in the seat of a vehicle plays: the clip of `bound` with the
/// name `pose`. The clips are those that scripts can play, those of
/// `animations.2da`, and the animations of mods by their ids.
pub fn riding(bound: &Bound, pose: &str) -> Acting {
    let named = bound
        .iter()
        .find(|(_, clip)| clip.name().eq_ignore_ascii_case(pose));
    Acting {
        animation: named.map_or(SIT_CHAIR, |(animation, _)| *animation),
        since: 0,
        ms: u32::MAX,
        origin: Default::default(),
    }
}

/// What a character in a seat plays at `ms`, which has the animation `playing` and in the seat the
/// animation `seat`. A script's animation shows in the seat too. So does the one of a character that
/// is stunned. The moves of a fight show a character that stands: in KOTOR's mode somebody on a
/// speeder bike stood up when an enemy attacked. They do not show in a seat. The simulation keeps an
/// animation that is over, and it can name one that the body with the clips `bound` and the wield
/// number `wield` does not have. The character sits then.
pub fn in_seat(
    playing: Option<Acting>,
    seat: Acting,
    bound: &Bound,
    (wield, ms): (u8, f64),
) -> Acting {
    let is_shown = |acting: &Acting| {
        let clip = clip_for(bound, acting.animation, wield);
        clip.is_some_and(|clip| {
            let lasts = match plays_once(acting.animation) {
                true => once_ms(acting, clip.length()),
                false => f64::from(acting.ms),
            };
            acting.animation == DIE || ms < acting.since as f64 + lasts
        })
    };
    playing
        .filter(|playing| playing.origin != ActingOrigin::Combat && is_shown(playing))
        .unwrap_or(seat)
}

/// What a character plays that gets into the seat of a vehicle or out of it: the clip of `bound`
/// with the name `name`, which began at `since` and shows for `ms`. The character stays in the
/// last pose of a clip that is shorter. There is nothing for a body without the clip.
pub fn getting(bound: &Bound, name: &str, since: u64, ms: u32) -> Option<Acting> {
    let (animation, _) = (bound.iter()).find(|(_, clip)| clip.name().eq_ignore_ascii_case(name))?;
    Some(Acting {
        animation: *animation,
        since,
        ms,
        origin: Default::default(),
    })
}

/// A whirlwind's victim spinning (`EffectWhirlWind`), `animations.2da`
/// row 75 `whirlwind`, which the table marks looping.
pub const WHIRLWIND: u16 = asset_odyssey::creature::LOOPED + 75;

/// A choked body gagging (`EffectChoke`), `animations.2da` row 72 `choke`
/// looped while the choke holds: `ANIMATION_LOOPING_CHOKE` shares its
/// number (116) with the fire-and-forget one, which plays once.
pub const CHOKED: u16 = asset_odyssey::creature::LOOPED + 72;

/// A stunned body dazed on its feet (states 4, 18, 19), `animations.2da`
/// row 15 `pausepsn`. A creature model has none and keeps its idle, as
/// the executables give it `cpause1`.
pub const DAZED: u16 = asset_odyssey::creature::LOOPED + 15;

/// A sleeping body (state 6), `animations.2da` row 76 `sleep`.
pub const ASLEEP: u16 = asset_odyssey::creature::LOOPED + 76;

/// A paralysed body (state 5), `animations.2da` row 78 `paralyzed`.
pub const PARALYZED: u16 = asset_odyssey::creature::LOOPED + 78;

/// A stunned droid (state 3), `animations.2da` row 270 `disabled`.
pub const DISABLED: u16 = asset_odyssey::creature::LOOPED + 270;

/// A body in TSL's Force Crush (state 15), `animations.2da` row 460
/// `crushdamage`, which the table marks fire-and-forget.
pub const CRUSHED: u16 = asset_odyssey::creature::ONCE + 460;

/// `ANIMATION_LOOPING_HORROR`: the body's own `horror` clip (state 8).
const HORROR: u16 = 18;

/// The clip a KOTOR state plays on its body, as both executables have it
/// (`CSWSCreature::RecomputeAmbientAnimationState` picks by the state and
/// `CSWSCreature::SetAnimation` puts its clip in place of the idle). The
/// states of none leave the idle playing.
pub fn of_state(state: u8) -> Option<u16> {
    use sim::combat::effects::state;
    match state {
        state::DROID_STUN => Some(DISABLED),
        state::STUNNED | state::MIND_TRICK | state::DROID_SCRAMBLE => Some(DAZED),
        state::PARALYZED => Some(PARALYZED),
        state::SLEEP => Some(ASLEEP),
        state::CHOKE => Some(CHOKED),
        state::HORRIFIED => Some(HORROR),
        state::WHIRLWIND => Some(WHIRLWIND),
        state::CRUSH => Some(CRUSHED),
        _ => None,
    }
}

/// KOTOR's grenade throw (`spells.2da` rows 87–95: `conjanim` and
/// `castanim` `throw`), `animations.2da` row 57 `throwgren`, 1.5 s: drawn
/// over the upper body as a grenade is charged and thrown (`Throw`).
pub const THROW: u16 = 10_057;
/// The node the throw is drawn under: the arms, the head and the upper
/// spine; the legs and the torso's aim stay JA's.
const THROW_ROOT: &str = "torsoupr_g";
/// In `throwgren` (s): the hand drawn back, held while the charge lasts,
/// and the hand coming over the head, where the grenade leaves it.
const THROW_HELD: f32 = 0.55;
/// In `throwgren` (s): the pose a readied grenade is held in, the grenade
/// in hand before the charge draws it back.
const READY_AT: f32 = 0.0;
const THROW_RELEASE: f32 = 0.82;
/// TSL's wrist launch (`animations.2da` row 536 `b11a3`, "Wrist_Launch":
/// the executable's server animation 10417), played in place of the throw
/// by one wearing a wrist launcher (only TSL's female bodies have it:
/// `S_Female02`'s, Mira's through her supermodels); and the moment in it
/// the shot leaves (s: the executable fires it 950 ms in).
pub const LAUNCH: u16 = 10_536;
const LAUNCH_FIRE: f32 = 0.95;
/// How long the charge takes to draw the hand back, and the release to
/// bring it over (ms; the clip's own pace is 550 and 270): the sim throws
/// on the button's release, so the arm comes over as the grenade leaves.
const WIND_UP_MS: f64 = 450.0;
const WHIP_MS: f64 = 90.0;
/// How quickly the throw takes over the pose (ms).
const THROW_FADE_IN_MS: f64 = 100.0;

/// The ready stances (`READY` + wield number, `g<wield>r1`): reone's
/// in-combat pause of each wield; with `creature` (a creature model's own
/// names, `creature::creature_model`), its own `creadyr` at `READY`.
pub fn ready_names(creature: bool) -> impl Iterator<Item = (u16, String)> {
    let own = creature.then(|| (READY, "creadyr".to_string()));
    own.into_iter()
        .chain((1..=9).map(|wield| (READY + wield, format!("g{wield}r1"))))
}

/// A wield's draw (`DRAW` + wield number, `g<wield>w1`, the exe's
/// animation 10246 by its table of wield types: rows 91, 132, 173, 214,
/// 222, 236, 244).
pub const DRAW: u16 = 4100;

/// The draws (`DRAW` + wield number, `g<wield>w1`).
pub fn draw_names() -> impl Iterator<Item = (u16, String)> {
    (1..=9).map(|wield| (DRAW + wield, format!("g{wield}w1")))
}

/// A body's flinch from damage that comes with no weapon (a script's
/// `EffectDamage`, a power's, a blast's): the exe's damage handler plays
/// the damage clip of the body's wield (`FLINCH` + wield number,
/// `g<wield>d1`), a creature model's own `cdamages` (`FLINCH` itself),
/// as a weapon's attack plays its own answer instead (its round's). Its
/// spasm for electrical and dark-side damage is not drawn: a hit's event
/// does not say its damage's type.
pub const FLINCH: u16 = 4200;

/// The flinches (`FLINCH` + wield number, `g<wield>d1`); with `creature`,
/// a creature model's own `cdamages` at `FLINCH`.
pub fn flinch_names(creature: bool) -> impl Iterator<Item = (u16, String)> {
    let own = creature.then(|| (FLINCH, "cdamages".to_string()));
    own.into_iter()
        .chain((1..=9).map(|wield| (FLINCH + wield, format!("g{wield}d1"))))
}

/// A clip the engine plays once over a body's pose as something befalls
/// it, the sim not waiting for it:
///
/// - **a draw**, as its weapons change in its hands: the exe's equip
///   handler, as a weapon slot's item changes (a script's
///   `ActionEquipItem`, the AI's pick), sets the slot (the weapon hangs in
///   the hand at once) and plays the new wield's draw where the body has
///   one (`DRAW`); an unarmed body has none;
/// - **a flinch** from damage with no weapon (`FLINCH`, `Flinch`).
#[derive(Default, Clone, Copy)]
pub struct Once {
    /// Begun, not yet shown; and when (sim ms) it was first shown.
    pending: bool,
    from: Option<f64>,
    /// When (sim ms) an interruption began fading the clip out early.
    fade_out_from: Option<f64>,
}

/// Duration (seconds) over which an interrupted draw/flourish fades out.
const CANCEL_FADE_S: f32 = 0.15;

impl Once {
    /// The clip plays from the next frame shown.
    pub fn begin(&mut self) {
        self.pending = true;
        self.fade_out_from = None;
    }

    /// Interrupts the clip cleanly: drops an unstarted clip or fades out a
    /// playing one over `CANCEL_FADE_S` on subsequent `shown` calls.
    pub fn cancel(&mut self) {
        self.pending = false;
        if self.from.is_some() && self.fade_out_from.is_none() {
            // Sentinel `f64::NEG_INFINITY` tells `shown` to latch `ms` on the
            // next rendered frame so callers need not pass `ms` here.
            self.fade_out_from = Some(f64::NEG_INFINITY);
        }
    }

    /// The clip at `ms` (sim ms), the first of `clips` the body has: how
    /// far in and how much over the pose; none once it has played.
    pub fn shown<'a>(
        &mut self,
        bound: &'a Bound,
        ms: f64,
        clips: impl IntoIterator<Item = u16>,
    ) -> Option<(&'a Animator, f32, f32)> {
        if !self.pending && self.from.is_none() {
            return None;
        }
        let clip = clips.into_iter().find_map(|wanted| clip_of(bound, wanted));
        self.shown_clip(clip, ms)
    }

    /// Evaluates an already-resolved clip at `ms` (sim ms).
    fn shown_clip<'a>(
        &mut self,
        clip: Option<&'a Animator>,
        ms: f64,
    ) -> Option<(&'a Animator, f32, f32)> {
        if std::mem::take(&mut self.pending) {
            self.from = Some(ms);
            self.fade_out_from = None;
        }
        let from = self.from?;
        let Some(clip) = clip else {
            self.from = None;
            self.fade_out_from = None;
            return None;
        };
        let at = ((ms - from) / 1000.0).max(0.0) as f32;
        let length = clip.length();
        if at >= length {
            self.from = None;
            self.fade_out_from = None;
            return None;
        }
        let fade = clip.transition().max(f32::EPSILON);
        let mut linear = (at / fade).min((length - at) / fade).clamp(0.0, 1.0);
        if let Some(cancel_start) = self.fade_out_from {
            let start = if cancel_start.is_finite() {
                cancel_start
            } else {
                self.fade_out_from = Some(ms);
                ms
            };
            let elapsed = ((ms - start) / 1000.0).max(0.0) as f32;
            if elapsed >= CANCEL_FADE_S {
                self.from = None;
                self.fade_out_from = None;
                return None;
            }
            linear *= (1.0 - elapsed / CANCEL_FADE_S).clamp(0.0, 1.0);
        }
        let weight = linear * linear * (3.0 - 2.0 * linear);
        (weight > 0.0).then_some((clip, at, weight))
    }
}

/// The clips a body of wield number `wield` draws or flourishes with
/// (`Once::shown`), falling back to `g2w1` for K1 double-bladed / dual
/// wields (`3`, `4`) when a male supermodel omits `g3w1` / `g4w1`.
pub fn draw_of(wield: u8) -> [u16; 2] {
    let primary = DRAW + u16::from(wield);
    let fallback = if matches!(wield, 3 | 4) {
        DRAW + 2
    } else {
        primary
    };
    [primary, fallback]
}

fn flinch_of(wield: u8) -> [u16; 2] {
    [FLINCH + u16::from(wield), FLINCH]
}

/// A body's flinches (`FLINCH`): the hits it took last seen (its fighter's
/// next event), and the clip.
#[derive(Default, Clone, Copy)]
pub struct Flinch {
    seen: Option<u16>,
    once: Once,
    /// How many it has begun, for dumps.
    pub count: u16,
}

impl Flinch {
    /// Follows `fighter` (as its later snapshot has it): a hit new since it
    /// was last followed (none the first time) with no weapon that it takes
    /// damage from, standing, flinches it, unless JA's own pain plays on
    /// it already (`pained`: the sim's flinch, drawn on a JA pose). With
    /// `weapons` (a creature model, which has no JA pain) a weapon's hit
    /// flinches it too: its damage clip, as reone's attack plays on its target.
    pub fn follow(&mut self, fighter: Option<&sim::combat::Fighter>, pained: bool, weapons: bool) {
        use sim::combat::Outcome;
        let Some(fighter) = fighter else {
            self.seen = None;
            return;
        };
        let Some(last) = self.seen.replace(fighter.next_event) else {
            return;
        };
        let fresh = fighter.next_event.wrapping_sub(last);
        let hit = fresh <= u16::MAX / 2
            && fighter.alive()
            && fighter.hp > 0
            && fighter.newest().take(usize::from(fresh)).any(|event| {
                (weapons || event.weapon.is_none())
                    && event.damage > 0
                    && matches!(
                        event.result,
                        Outcome::Hit | Outcome::Critical | Outcome::Automatic
                    )
            });
        if hit && !pained {
            self.count = self.count.wrapping_add(1);
            self.once.begin();
        }
    }

    /// The flinch's clip at `ms` (sim ms) for wield number `wield`.
    pub fn shown<'a>(
        &mut self,
        bound: &'a Bound,
        ms: f64,
        wield: u8,
    ) -> Option<(&'a Animator, f32, f32)> {
        self.once.shown(bound, ms, flinch_of(wield))
    }
}

/// The attacks of a body on its own clips, as reone names them
/// (`Creature::getAnimationName`, outside a scene's round), at `ATTACK` +
/// 10 × the wield number + 1 to + 3: a swing (+ 1 and + 2) and a gun's
/// shot (+ 3). A creature model (types S and L) has its own set, wield 0:
/// its swing, bite or gore `g0a1` and `g0a2`, its gun's shot `b0a1`. Any
/// other body (type F: HK-47, T3-M4) plays its wield's, as a player body's
/// are named: `g<wield>a1` and `g<wield>a2`, a gun's (`gun`) `b<wield>a1`.
pub const ATTACK: u16 = 4300;

/// An attack drawn on the upper body only (`UPPER` past its `ATTACK` id):
/// a body on its own clips that shoots or swings while it walks or runs
/// keeps its legs in its walk or run. The attack clips are drawn standing
/// (KOTOR's characters stop to attack), so drawn whole they froze HK-47's
/// legs in a standing shot while he glided across the floor.
const UPPER: u16 = 300;

/// A body's walk and run with a rifle held up (`animations.2da` rows 340
/// `walkRF` and 342 `runRF`), at `RIFLE_GAIT` and the next: what a body on
/// its own clips (HK-47) walks and runs with in a fight, its rifle readied,
/// in place of its plain walk and run, which swing the arms with the rifle
/// hanging from one hand.
pub const RIFLE_GAIT: u16 = 4500;
/// The wield number of a rifle (`g7r1`, `b7a1`).
pub const RIFLE_WIELD: u8 = 7;

/// The rifle walk and run (`RIFLE_GAIT`).
pub fn rifle_gait_names() -> impl Iterator<Item = (u16, String)> {
    [(RIFLE_GAIT, "walkrf"), (RIFLE_GAIT + 1, "runrf")]
        .into_iter()
        .map(|(animation, name)| (animation, name.to_string()))
}

/// A body on its own clips that is not a creature model (HK-47) has no
/// crouch of its own in KOTOR, which has no crouching. It crouches with the
/// kneel of its own mine-laying clip (`setmine`), held at the moment the
/// body is lowest (`kneel`), on its legs alone, its upper body upright and
/// holding or firing its gun as it stands. It walks crouched with its own
/// stealth walk (`stealth`, at `CROUCH` + 1). Without this, such a body
/// would stand upright while the sim has it crouched.
pub const CROUCH: u16 = 4600;

/// The clips a body on its own clips crouches with (`CROUCH`).
pub fn crouch_names() -> impl Iterator<Item = (u16, String)> {
    [(CROUCH, "setmine"), (CROUCH + 1, "stealth")]
        .into_iter()
        .map(|(animation, name)| (animation, name.to_string()))
}

/// The kneel of `clip` (`CROUCH`) on a body `ir` whose upper body hangs
/// from the node `upper` (`throw_root`): the clip's pose at its lowest
/// moment (the key at which a node's position drops furthest), held, for
/// every node but those of the upper body. The upper body's parent is
/// turned back so the upper body stands as upright as the body's rest pose
/// stands it, whatever the kneel does to the hips and the root below it.
fn kneel(
    clip: &AnimationIr,
    ir: &asset_odyssey::model::ModelIr,
    upper: Option<&str>,
) -> AnimationIr {
    use asset_odyssey::anim::{NodeTrack, sample_position};
    let low = (clip.tracks.iter())
        .flat_map(|track| track.positions.iter())
        .min_by(|a, b| a.1[2].total_cmp(&b.1[2]))
        .map_or(0.0, |&(at, _)| at);
    let named = |name: &str| (ir.nodes.iter()).position(|n| n.name.eq_ignore_ascii_case(name));
    let track = |node: usize| {
        (clip.tracks.iter()).find(|t| t.node.eq_ignore_ascii_case(&ir.nodes[node].name))
    };
    let rest = |node: usize| Quat::from_array(ir.nodes[node].rotation).normalize();
    let knelt = |node: usize| {
        track(node)
            .and_then(|track| sample_rotation(&track.orientations, low))
            .map_or_else(|| rest(node), |q| Quat::from_array(q).normalize())
    };
    let up = upper.and_then(named);
    let in_upper = |mut node: usize| loop {
        if Some(node) == up {
            return true;
        }
        match ir.nodes.get(node).and_then(|n| n.parent) {
            Some(parent) => node = parent,
            None => return false,
        }
    };
    let held = |track: &NodeTrack| NodeTrack {
        node: track.node.clone(),
        positions: sample_position(&track.positions, low).map_or_else(Vec::new, |p| vec![(0.0, p)]),
        orientations: sample_rotation(&track.orientations, low)
            .map_or_else(Vec::new, |q| vec![(0.0, q)]),
    };
    let mut tracks: Vec<NodeTrack> = (clip.tracks.iter())
        .filter(|track| named(&track.node).is_some_and(|node| !in_upper(node)))
        .map(held)
        .collect();
    if let Some(parent) = up.and_then(|up| ir.nodes[up].parent) {
        let mut chain = Vec::new();
        let mut at = ir.nodes[parent].parent;
        while let Some(node) = at {
            chain.push(node);
            at = ir.nodes[node].parent;
        }
        chain.reverse();
        let above_knelt = chain
            .iter()
            .fold(Quat::IDENTITY, |turn, &node| turn * knelt(node));
        let above_rest = chain
            .iter()
            .fold(Quat::IDENTITY, |turn, &node| turn * rest(node));
        let upright = (above_knelt.inverse() * above_rest * rest(parent)).normalize();
        let name = ir.nodes[parent].name.clone();
        match tracks
            .iter_mut()
            .find(|t| t.node.eq_ignore_ascii_case(&name))
        {
            Some(track) => track.orientations = vec![(0.0, upright.to_array())],
            None => tracks.push(NodeTrack {
                node: name,
                positions: Vec::new(),
                orientations: vec![(0.0, upright.to_array())],
            }),
        }
    }
    AnimationIr {
        name: format!("{}_kneel", clip.name),
        tracks,
        settings: Vec::new(),
        events: Vec::new(),
        ..clip.clone()
    }
}

/// Whether wield number `wield` is a gun's (a pistol, two, a rifle, a heavy
/// weapon), whose attack is a shot.
fn gun(wield: u8) -> bool {
    matches!(wield, 5 | 6 | 7 | 9)
}

/// The attacks a body binds: a creature model's own set (`creature`),
/// else every wield's (`ATTACK`).
pub fn attack_names(creature: bool) -> impl Iterator<Item = (u16, String)> {
    let wields = if creature { 0..=0 } else { 1..=9 };
    wields.flat_map(move |wield| {
        let base = ATTACK + 10 * u16::from(wield);
        [(1, 'g', 1), (2, 'g', 2), (3, 'b', 1)]
            .into_iter()
            .filter(move |&(_, set, _)| creature || (set == 'b') == gun(wield))
            .map(move |(n, set, variant)| (base + n, format!("{set}{wield}a{variant}")))
    })
}

/// The attack clips a body of wield number `wield` plays for its `count`th
/// attack, the first bound one shown: its wield's, else a creature
/// model's; of each set a gun's shot, else its two swings in turn
/// [verify: reone always swings the first; the exe's choice between them],
/// else the first.
fn attack_of(wield: u8, count: u8) -> [u16; 4] {
    let set = |base: u16| match gun(wield) {
        true => [base + 3, base + 1],
        false => [base + 1 + u16::from(count.wrapping_add(1) % 2), base + 1],
    };
    let [own, own_first] = set(ATTACK + 10 * u16::from(wield));
    let [creature, creature_first] = set(ATTACK);
    [own, own_first, creature, creature_first]
}

/// An attack of a body on its own clips (droids, beasts: no JA swing or aim
/// draws it): a rise of its weapon timer (`Fighter::weapon_wait_ms`) is an attack the sim
/// began (a beast's strike, `sim::world::strikes`, a gun's shot, a blade's
/// move), and plays its attack clip (`attack_of`) once over its pose.
///
/// A gun fires far faster under the action rules than a KOTOR round, so a
/// body on its own clips often shoots again while its shot clip still
/// plays. A shot that comes then does not start the clip over. The clip
/// plays on, and while shots keep coming it goes back from the end of its
/// aimed part to the start of it (`AIMED_FROM`, `aimed_until`), so the body
/// holds its gun up and aimed through the whole burst. Once the shots stop,
/// the clip plays out and lowers the gun to the body's ready stance.
///
/// If each shot started the clip over from the ready stance with no
/// weight, HK-47 would never raise his gun in a burst past the first tenth
/// of a second of his own shot (`b5a1`). His gun would point up as his
/// ready stance holds it, and his body would flick between the stance and
/// the start of the shot. Any other attack begun while the last still
/// plays starts it over, as before.
#[derive(Default, Clone, Copy)]
pub struct Attack {
    timer: Option<i32>,
    off_timer: Option<i32>,
    /// How many it has begun (its clip's turn; for dumps).
    pub count: u8,
    once: Once,
    /// An attack begun since the clip was last shown (`shown` decides
    /// whether it starts the clip over or keeps a gun's shot aimed).
    again: bool,
    /// A shot came while the shot clip played, so its aimed part plays
    /// again when it reaches the end of it.
    firing: bool,
}

/// How far into a gun's shot clip (seconds) its body has brought the gun
/// up and aimed: KOTOR's shots raise the gun from the ready stance in the
/// first 0.1 to 0.2 s, and a clip fades in over its transition time
/// (0.25 s in HK-47's and the player bodies' shots), so the aimed part
/// starts at the later of the two.
const AIMED_FROM: f32 = 0.25;

/// Where the aimed part of a gun's shot clip of `length` and `transition`
/// (seconds) ends: before the clip lowers the gun and fades out, two
/// transition times before its end. KOTOR's shots (1.47 s, HK-47's `b5a1`
/// to `b9a4`) lower the gun in their last 0.25 to 0.35 s.
fn aimed_until(length: f32, transition: f32) -> f32 {
    (length - 2.0 * transition.max(f32::EPSILON)).max(AIMED_FROM)
}

impl Attack {
    /// Follows `fighter` (as its later snapshot has it). A character that gets
    /// up from the floor raises its weapon again, and its timer rises for that
    /// too. In the `classic` mode this is no attack.
    pub fn follow(&mut self, fighter: Option<&sim::combat::Fighter>, classic: bool) {
        let Some(fighter) = fighter else {
            self.timer = None;
            self.off_timer = None;
            return;
        };
        let before = self.timer.replace(fighter.weapon_wait_ms);
        let off_before = self.off_timer.replace(fighter.shooting.off_ms);
        let begun = before.is_some_and(|before| fighter.weapon_wait_ms > before)
            || off_before.is_some_and(|before| fighter.shooting.off_ms > before);
        let raises = classic && fighter.saber.change == Change::Raising;
        if begun && fighter.alive() && !raises {
            self.count = self.count.wrapping_add(1);
            self.again = true;
        }
    }

    /// The attack's clip at `ms` (sim ms) for wield number `wield`. A body
    /// that is `moving` or crouched (`upper`) shows it on its upper body
    /// (`UPPER`) where it has one, so its legs keep walking or crouching.
    pub fn shown<'a>(
        &mut self,
        bound: &'a Bound,
        ms: f64,
        (wield, upper): (u8, bool),
    ) -> Option<(&'a Animator, f32, f32)> {
        if !self.again && !self.once.pending && self.once.from.is_none() {
            return None;
        }
        let whole = attack_of(wield, self.count);
        let upper = upper.then(|| whole.map(|clip| clip + UPPER));
        let clip = upper
            .into_iter()
            .flatten()
            .chain(whole)
            .find_map(|wanted| clip_of(bound, wanted));
        // How far into the clip it plays now (seconds), while it plays.
        let playing = self.once.from.zip(clip).and_then(|(from, clip)| {
            let at = ((ms - from) / 1000.0).max(0.0) as f32;
            (at < clip.length()).then_some(at)
        });
        if std::mem::take(&mut self.again) {
            if gun(wield) && playing.is_some() {
                self.firing = true;
            } else {
                self.once.begin();
                self.firing = false;
            }
        }
        if let (Some(at), Some(clip), true) = (playing, clip, self.firing)
            && at >= aimed_until(clip.length(), clip.transition())
        {
            self.once.from = Some(ms - f64::from(AIMED_FROM) * 1000.0);
            self.firing = false;
        }
        self.once.shown_clip(clip, ms)
    }
}

/// A stun baton's two swings, `g1a1` at `BATON` and `g1a2` at the next,
/// drawn on the upper body (`throw_root`) of a retargeted body.
pub const BATON: u16 = 4800;

/// A stun baton's swings (`BATON`).
pub fn baton_names() -> impl Iterator<Item = (u16, String)> {
    [(BATON, "g1a1"), (BATON + 1, "g1a2")]
        .into_iter()
        .map(|(animation, name)| (animation, name.to_string()))
}

/// KOTOR's unarmed clips, from `UNARMED`. KOTOR 2's finishers come first,
/// three for each style: fast (`g10a1`, `g10a2`, `c10a4`), medium, from the
/// Echani unarmed complex (`c10a1`, `c10a2`, `c10a3`), and strong
/// (`f10a3b`, `f10a3a`, `f10a3c`), in the order of
/// `rules::duel::fists::FINISHER_HIT_MS`. KOTOR's own two unarmed strikes
/// (`g8a1`, `g8a2`, `UNARMED_FALLBACK`) stand in where a game lacks them.
/// KOTOR 2's unarmed wind-up (`g10w1`, `UNARMED_CHARGE`) is the pose a
/// charging kick draws its arms back to.
pub const UNARMED: u16 = 4810;
const UNARMED_FALLBACK: u16 = UNARMED + 9;
const UNARMED_CHARGE: u16 = UNARMED + 11;
const UNARMED_COUNT: u16 = 12;

/// How far into the wind-up clip a full kick charge holds the arms (a part
/// of the clip's length).
const CHARGE_POSE: f32 = 0.45;
/// How fast the wind-up plays on while a released kick fades it out.
const CHARGE_RELEASE_SPEED: f32 = 0.35;
/// How long the wind-up fades out over the kick once it is released
/// (seconds).
const CHARGE_RELEASE_BLEND: f32 = 0.30;
/// The slowest and the fastest a finisher's clip plays, so that its fist
/// meets the target when the sim's finisher strikes.
const FINISHER_SPEEDS: [f32; 2] = [0.7, 1.4];
/// The shortest fade into a finisher, and the shortest out of it (seconds).
const FINISHER_FADES: [f32; 2] = [0.08, 0.18];

/// KOTOR's unarmed clips (`UNARMED`).
pub fn unarmed_names() -> impl Iterator<Item = (u16, String)> {
    [
        "g10a1", "g10a2", "c10a4", "c10a1", "c10a2", "c10a3", "f10a3b", "f10a3a", "f10a3c", "g8a1",
        "g8a2", "g10w1",
    ]
    .into_iter()
    .zip(UNARMED..UNARMED + UNARMED_COUNT)
    .map(|(name, animation)| (animation, name.to_string()))
}

/// A finisher the sim threw (`Fists::finisher`): its clip, when it began
/// (sim ms, `Fighter::punched_at`), how long the sim's finisher lasts and
/// when it strikes (ms into it, `strikes::finisher_timing`).
#[derive(Clone, Copy)]
struct Finisher {
    clip: u16,
    from: f64,
    length_ms: i32,
    hit_ms: u16,
}

/// A retargeted body's bare hands, drawn over its JA pose. The first
/// punches of a chain are JA's jab and cross, which the pose plays. The
/// finisher the sim throws after them (`rules::duel::fists`) plays one of
/// KOTOR 2's three finishers for its style, picked by when it began, so a
/// replay draws the same one. The clip plays at the speed that brings its
/// fist to the target when the sim's blow strikes, and fades out to the
/// pose as the sim's finisher ends. Pain, a fall, a stun or a kick cut it
/// off, and it fades out over `BATON_BLEND`. A body that starts or stops
/// moving moves the finisher from its whole body to its upper body, or
/// back, over the same time.
///
/// A charging kick (`Unarmed::kick_charge_ms`) draws the arms back into
/// KOTOR 2's wind-up, further the longer it charges. The wind-up fades in
/// over the quick kick's window, and fades out over the kick once it is
/// released (`CHARGE_RELEASE_BLEND`).
#[derive(Default, Clone, Copy)]
pub struct UnarmedSwings {
    /// The punch last seen begin (`Fighter::punched_at`).
    punched_at: u64,
    current: Option<Finisher>,
    /// When (sim ms) the finisher was cut off.
    cut: Option<f64>,
    /// The kick charge last seen (ms), none while pain, a fall or a stun
    /// holds it up.
    charge_ms: u16,
    /// When (sim ms) a charged kick was released, and how long it had
    /// charged (ms).
    charge_release: Option<(f64, u16)>,
    /// Whether it moves, and since when (sim ms).
    moving: (bool, f64),
}

impl UnarmedSwings {
    /// Follows `fighter` (as its later snapshot has it), its hands `bare`
    /// or not, `moving` or not, its legs kicking or not, at `ms` (sim ms).
    pub fn follow(
        &mut self,
        fighter: Option<&sim::combat::Fighter>,
        bare: bool,
        (moving, kicking): (bool, bool),
        ms: f64,
    ) {
        let Some(fighter) = fighter.filter(|f| f.alive() && bare) else {
            *self = UnarmedSwings::default();
            return;
        };
        if moving != self.moving.0 {
            self.moving = (moving, ms);
        }
        let held_up = fighter.pain_until as f64 > ms
            || fighter.saber.floored()
            || fighter.force.stunned(ms as u64);
        if kicking && self.charge_ms > 0 {
            self.charge_release = Some((ms, self.charge_ms));
        } else if !kicking {
            self.charge_release = None;
        }
        self.charge_ms = match kicking || held_up {
            true => 0,
            false => fighter.unarmed.kick_charge_ms,
        };
        if fighter.punched_at != 0 && fighter.punched_at != self.punched_at {
            self.punched_at = fighter.punched_at;
            let fists = fighter.fists;
            if fists.finishing() {
                let (length_ms, hit_ms) = sim::strikes::finisher_timing(fists, &rules::DEFAULTS);
                let per_style = Fists::FINISHERS;
                let clip = UNARMED
                    + u16::from(fists.style.min(Fists::STYLES - 1) * per_style)
                    + u16::from(fists.finisher.min(per_style) - 1);
                let from = fighter.punched_at as f64;
                self.current = Some(Finisher {
                    clip,
                    from,
                    length_ms,
                    hit_ms,
                });
                self.cut = None;
            }
        }
        let interrupted = kicking || held_up || self.charge_ms > 0 || !fighter.fists.finishing();
        if interrupted && self.current.is_some() && self.cut.is_none() {
            self.cut = Some(ms);
        }
    }

    /// The finisher's or the wind-up's clips at `ms` (sim ms), laid in
    /// order over the pose.
    pub fn shown<'a>(&self, bound: &'a Bound, ms: f64) -> [Option<(&'a Animator, f32, f32)>; 2] {
        let find = |wanted: u16| clip_of(bound, wanted);
        let since = |from: f64| ((ms - from) / 1000.0).max(0.0) as f32;
        if self.charge_ms > 0
            && let Some(anim) = find(UNARMED_CHARGE)
        {
            let (at, weight) = wind_up(anim, self.charge_ms);
            return self.layers(bound, UNARMED_CHARGE, at, weight, ms);
        }
        if let Some((released, charge_ms)) = self.charge_release
            && since(released) < CHARGE_RELEASE_BLEND
            && let Some(anim) = find(UNARMED_CHARGE)
        {
            let elapsed = since(released);
            let (at, weight) = wind_up(anim, charge_ms);
            let at = at + elapsed * CHARGE_RELEASE_SPEED;
            let weight = weight * (1.0 - elapsed / CHARGE_RELEASE_BLEND);
            // The legs kick, so the wind-up stays on the upper body.
            let at = at.min(anim.length());
            return match find(UNARMED_CHARGE + UPPER) {
                Some(upper) => [None, Some((upper, at, weight))],
                None => [Some((anim, at, weight)), None],
            };
        }
        let Some(finisher) = self.current else {
            return [None, None];
        };
        let fallback = UNARMED_FALLBACK + (finisher.clip - UNARMED) % 2;
        let clip = match find(finisher.clip) {
            Some(_) => finisher.clip,
            None => fallback,
        };
        let Some(anim) = find(clip) else {
            return [None, None];
        };
        let length = finisher.length_ms as f32 / 1000.0;
        let hit = f32::from(finisher.hit_ms) / 1000.0;
        let clip_hit = (anim.clip().events.iter())
            .find(|(_, name)| name.eq_ignore_ascii_case("hit"))
            .map(|(at, _)| *at)
            .filter(|_| hit > 0.0);
        let speed = match clip_hit {
            Some(clip_hit) => clip_hit / hit,
            None => anim.length() / length.max(f32::EPSILON),
        };
        let speed = speed.clamp(FINISHER_SPEEDS[0], FINISHER_SPEEDS[1]);
        let elapsed = since(finisher.from);
        let end = length.min(anim.length() / speed);
        if elapsed >= end {
            return [None, None];
        }
        let [least_in, least_out] = FINISHER_FADES;
        let fade_in = anim.transition().clamp(least_in, BATON_BLEND.max(least_in));
        let fade_out = anim.transition().max(least_out);
        let mut weight = (elapsed / fade_in).min(1.0) * ((end - elapsed) / fade_out).min(1.0);
        if let Some(cut) = self.cut {
            weight *= 1.0 - (since(cut) / BATON_BLEND).min(1.0);
        }
        self.layers(bound, clip, elapsed * speed, weight, ms)
    }

    /// Clip `wanted` at `at` (seconds) and `weight` over the pose: on the
    /// whole body while it stands, on the upper body (`UPPER`) while it
    /// moves, and both while it changes from one to the other. The upper
    /// body stays at `weight` throughout, and the legs fade between the
    /// clip's and the pose's.
    fn layers<'a>(
        &self,
        bound: &'a Bound,
        wanted: u16,
        at: f32,
        weight: f32,
        ms: f64,
    ) -> [Option<(&'a Animator, f32, f32)>; 2] {
        let find = |wanted: u16| clip_of(bound, wanted);
        let (moving, since) = self.moving;
        let changed = (((ms - since) / 1000.0) as f32 / BATON_BLEND).clamp(0.0, 1.0);
        let upper = find(wanted + UPPER);
        let upper_share = match (upper, moving) {
            (None, _) => 0.0,
            (Some(_), true) => changed,
            (Some(_), false) => 1.0 - changed,
        };
        let (whole, over) = layer_weights(weight, upper_share);
        let layer = |clip: Option<&'a Animator>, weight: f32| {
            clip.filter(|_| weight > 0.0).map(|clip| (clip, at, weight))
        };
        [layer(find(wanted), whole), layer(upper, over)]
    }
}

/// A clip laid at `weight`, `upper_share` of it on the upper body alone:
/// the weights of the whole clip and of the upper clip laid over it. The
/// legs take the whole clip's weight, and the upper body, under both,
/// takes `weight`.
fn layer_weights(weight: f32, upper_share: f32) -> (f32, f32) {
    let whole = weight * (1.0 - upper_share);
    let over = match whole < 1.0 {
        true => 1.0 - (1.0 - weight) / (1.0 - whole),
        false => 0.0,
    };
    (whole, over)
}

/// The wind-up a kick charge of `charge_ms` draws (`duel::kicks::CHARGE_MS`):
/// how far into `anim` (seconds), further the longer it charges, and how
/// much over the pose, fading in over the quick kick's window.
fn wind_up(anim: &Animator, charge_ms: u16) -> (f32, f32) {
    let [tap_ms, full_ms] = rules::duel::kicks::CHARGE_MS;
    let share = (f32::from(charge_ms) / f32::from(full_ms.max(1))).clamp(0.0, 1.0);
    let weight = (f32::from(charge_ms) / f32::from(tap_ms.max(1))).min(1.0);
    (anim.length() * CHARGE_POSE * share, weight)
}

/// A baton swing as drawn over the JA pose: KOTOR's clip on the torso and
/// the swinging right arm only. KOTOR's swing also throws the head and the
/// free left arm about, which the next swing, beginning before the last
/// ends, set flailing; those stay in the JA pose under it.
///
/// Two corrections follow. KOTOR's swings strike about 30 degrees right of
/// where the character faces, so the torso turns left by `BATON_AIM_TURN`.
/// After the hit every key is pulled back toward the pose at the hit, so
/// the arm moves on only `BATON_FOLLOW_THROUGH` as far; KOTOR's second
/// swing otherwise wraps the baton around the head to the left shoulder.
fn swing_tracks(clip: &AnimationIr) -> AnimationIr {
    let hit = (clip.events.iter())
        .find(|(_, name)| name.eq_ignore_ascii_case("hit"))
        .map_or(BATON_HIT_FALLBACK, |(at, _)| *at);
    let turn = Quat::from_rotation_z(BATON_AIM_TURN);
    let tracks = (clip.tracks.iter())
        .filter_map(|track| {
            let node = track.node.to_ascii_lowercase();
            // The upper torso: KOTOR's swings leave `torso_g` unkeyed.
            let torso = node == "torsoupr_g";
            (node.starts_with("torso") || node.starts_with('r')).then(|| {
                let quat = |q: [f32; 4]| Quat::from_array(q).normalize();
                let at_hit = sample_rotation(&track.orientations, hit).map(quat);
                let mut track = track.clone();
                for (at, q) in &mut track.orientations {
                    let mut rotation = quat(*q);
                    if let Some(at_hit) = at_hit.filter(|_| *at > hit) {
                        rotation = at_hit.slerp(rotation, BATON_FOLLOW_THROUGH);
                    }
                    if torso {
                        rotation = turn * rotation;
                    }
                    *q = rotation.to_array();
                }
                track
            })
        })
        .collect();
    AnimationIr {
        tracks,
        ..clip.clone()
    }
}

/// A track's rotation `at` seconds in, between its keys.
fn sample_rotation(keys: &[(f32, [f32; 4])], at: f32) -> Option<[f32; 4]> {
    let after = keys.iter().position(|(time, _)| *time >= at);
    let (a, b) = match after {
        Some(0) => return keys.first().map(|(_, q)| *q),
        Some(i) => (keys[i - 1], keys[i]),
        None => return keys.last().map(|(_, q)| *q),
    };
    let span = (b.0 - a.0).max(f32::EPSILON);
    let rotation = Quat::from_array(a.1)
        .normalize()
        .slerp(Quat::from_array(b.1).normalize(), (at - a.0) / span);
    Some(rotation.to_array())
}

/// When a swing's clip has no Hit event, it is taken to hit at the first
/// swing's time (seconds).
const BATON_HIT_FALLBACK: f32 = rules::weapons::baton::G1A1_HIT_MS as f32 / 1000.0;
/// How far the torso turns left during a baton swing (radians).
const BATON_AIM_TURN: f32 = (rules::weapons::baton::AIM_TURN_DEG as f32).to_radians();
/// How far a baton swing moves on after its hit, as a fraction of KOTOR's.
const BATON_FOLLOW_THROUGH: f32 = rules::weapons::baton::FOLLOW_THROUGH_PCT as f32 / 100.0;

/// How long one baton swing fades into the next (seconds).
const BATON_BLEND: f32 = rules::weapons::baton::BLEND_MS as f32 / 1000.0;

/// A retargeted body's stun baton swings (KOTOR's own, `BATON`) over its
/// JA pose: a rise of its weapon timer (`Fighter::weapon_wait_ms`) with a
/// baton in hand is a swing the sim began (`sim::world::strikes`), its
/// clip by the chain the swing left (`baton_swing`). A new swing fades in
/// over the last for `BATON_BLEND`, the last still drawn under it, so the
/// arm flows from one into the other; a swing with none before it fades in
/// from the pose over its own transition time, and the last fades out to
/// the pose as it ends.
#[derive(Default, Clone, Copy)]
pub struct BatonSwings {
    /// The weapon timer and the chain last seen: a swing raises the one and
    /// turns the other (a grenade's throw raises the timer alone).
    timer: Option<(i32, u8)>,
    /// The swing playing, and when (sim ms) it began.
    current: Option<(u16, f64)>,
    /// The swing it took over from, and when that one began.
    before: Option<(u16, f64)>,
    /// When (sim ms) pain, a fall or a stun cut the swings off: they fade
    /// out over the blend from then.
    cut: Option<f64>,
}

impl BatonSwings {
    /// Follows `fighter` (as its later snapshot has it), a `baton` in its
    /// hand or not, at `ms` (sim ms).
    pub fn follow(&mut self, fighter: Option<&sim::combat::Fighter>, baton: bool, ms: f64) {
        let Some(fighter) = fighter.filter(|f| f.alive() && baton) else {
            *self = BatonSwings::default();
            return;
        };
        let chain = fighter.saber.chain;
        let before = self.timer.replace((fighter.weapon_wait_ms, chain));
        let swung = before.is_some_and(|(wait, was)| fighter.weapon_wait_ms > wait && chain != was);
        if swung {
            let swing = sim::strikes::baton_swing(chain ^ 1);
            let clip = BATON + u16::from(swing.clip == "g1a2");
            self.before = self.current.replace((clip, ms));
            self.cut = None;
        }
        let held_up = fighter.pain_until as f64 > ms
            || fighter.saber.floored()
            || fighter.force.stunned(ms as u64);
        if held_up && self.current.is_some() && self.cut.is_none() {
            self.cut = Some(ms);
        }
    }

    /// The swings at `ms` (sim ms), each clip's length and transition time
    /// (seconds) from `timing`: which clip, how far in (seconds) and how
    /// much over the pose, the one being taken over first.
    fn swings_at(
        &self,
        ms: f64,
        timing: impl Fn(u16) -> Option<(f32, f32)>,
    ) -> Vec<(u16, f32, f32)> {
        let Some((clip, from)) = self.current else {
            return Vec::new();
        };
        let into = |from: f64| ((ms - from) / 1000.0).max(0.0) as f32;
        let at = into(from);
        let ending = |at: f32, (length, fade): (f32, f32)| {
            ((length - at) / fade.max(f32::EPSILON)).clamp(0.0, 1.0)
        };
        let mut shown = Vec::new();
        let under = self
            .before
            .filter(|_| at < BATON_BLEND)
            .and_then(|(clip, from)| {
                let at = into(from);
                let timing = timing(clip).filter(|(length, _)| at < *length)?;
                Some((clip, at, ending(at, timing)))
            });
        if let Some(under) = under {
            shown.push(under);
        }
        let Some((length, fade)) = timing(clip).filter(|(length, _)| at < *length) else {
            return shown;
        };
        // A swing that took over from another fades in over the blend; one
        // from the pose, over its own transition time.
        let fade_in = if self.before.is_some() {
            BATON_BLEND
        } else {
            fade
        };
        let weight = (at / fade_in.max(f32::EPSILON)).min(1.0) * ending(at, (length, fade));
        shown.push((clip, at, weight));
        // Cut off, they fade out to the pose (pain's, a fall's) over the
        // blend.
        if let Some(cut) = self.cut {
            let left = 1.0 - (into(cut) / BATON_BLEND.max(f32::EPSILON)).min(1.0);
            shown.retain_mut(|(_, _, weight)| {
                *weight *= left;
                *weight > 0.0
            });
        }
        shown
    }

    /// The swings' clips at `ms` (sim ms), laid in order over the pose.
    pub fn shown<'a>(&self, bound: &'a Bound, ms: f64) -> Vec<(&'a Animator, f32, f32)> {
        let clip = |wanted: u16| clip_of(bound, wanted);
        self.swings_at(ms, |wanted| {
            clip(wanted).map(|clip| (clip.length(), clip.transition()))
        })
        .into_iter()
        .filter_map(|(wanted, at, weight)| Some((clip(wanted)?, at, weight)))
        .collect()
    }
}

/// The bare hands' probes (`kjk sim probes --only "unarmed swing view"`):
/// a plain punch draws no finisher. A finisher plays the clip of the
/// finisher the sim picked for its style (`Fists::finisher`), in the order
/// of `rules::duel::fists::FINISHER_HIT_MS`. A kick cuts the finisher off.
/// While a body changes between standing and moving, its upper body keeps
/// the clip's weight.
#[cfg(feature = "probes")]
pub fn unarmed_swing_probes() -> sim::probe::Checks {
    use sim::combat::Fighter;
    use sim::probe::check;
    // The sim begins a punch at `at` (sim ms), finisher `finisher` of
    // `style` (0 for a plain punch), and the view follows it.
    let punch = |at: u64, finisher: u8, style: u8| {
        let mut fighter = Fighter::fresh(10, 0);
        fighter.punched_at = at;
        fighter.fists.finisher = finisher;
        fighter.fists.style = style;
        let mut swings = UnarmedSwings::default();
        swings.follow(Some(&fighter), true, (false, false), at as f64);
        (swings, fighter)
    };
    let (plain, _) = punch(1000, 0, 1);
    let (strong, fighter) = punch(2000, 3, 2);
    // The clip each style's finishers play: fast, medium and strong.
    let names: std::collections::HashMap<u16, String> = unarmed_names().collect();
    let played = |finisher: u8, style: u8| {
        let clip = punch(2000, finisher, style).0.current.map(|f| f.clip);
        clip.and_then(|clip| names.get(&clip).cloned())
    };
    let picked = [(1, 0), (3, 0), (2, 1), (1, 2), (3, 2)].map(|(n, style)| played(n, style));
    let wanted = ["g10a1", "c10a4", "c10a2", "f10a3b", "f10a3c"].map(|name| Some(name.into()));
    // A kick 300 ms in cuts the finisher off.
    let mut kicked = strong;
    kicked.follow(Some(&fighter), true, (false, true), 2300.0);
    let weight = 0.8;
    let weights = [0.0, 0.5, 1.0].map(|share| layer_weights(weight, share));
    // The upper body takes both layers, one laid over the other.
    let upper = |(whole, over): (f32, f32)| 1.0 - (1.0 - whole) * (1.0 - over);
    vec![
        (
            "plain_punch_draws_no_finisher",
            check(
                plain.current.is_none(),
                format!(
                    "a plain punch: finisher {:?}",
                    plain.current.map(|f| f.clip)
                ),
            ),
        ),
        (
            "finisher_plays_the_picked_clip",
            check(
                picked == wanted,
                format!("finishers play {picked:?}, want {wanted:?}"),
            ),
        ),
        (
            "kick_cuts_finisher",
            check(
                kicked.cut == Some(2300.0),
                format!("a kick 300 ms in: cut at {:?}", kicked.cut),
            ),
        ),
        (
            "upper_body_keeps_weight",
            check(
                weights
                    .iter()
                    .all(|layers| (upper(*layers) - weight).abs() < 1e-4)
                    && weights[0] == (weight, 0.0)
                    && weights[2].0 == 0.0,
                format!("(whole, upper) at 0, half and all on the upper body: {weights:?}"),
            ),
        ),
    ]
}

/// The baton swings' probes (`kjk sim probes --only "baton swing view"`):
/// a rise of the weapon timer with a baton in hand begins a swing, its clip
/// by the chain; a new swing fades in over the last for `BATON_BLEND`,
/// the last drawn whole under it, and after that alone; nothing shows
/// without a baton or a rise.
#[cfg(feature = "probes")]
pub fn baton_swing_probes() -> sim::probe::Checks {
    use sim::combat::Fighter;
    use sim::probe::check;
    // KOTOR's baton swings: 1.467 s, a quarter second's transition.
    let timing = |_: u16| Some((1.467, 0.25));
    let mut fighter = Fighter::fresh(10, 0);
    let mut swings = BatonSwings::default();
    // The sim begins a swing: its timer rises and its chain turns.
    let mut swing = |swings: &mut BatonSwings, baton: bool, ms: f64| {
        fighter.weapon_wait_ms = 0;
        swings.follow(Some(&fighter), baton, ms - 8.0);
        fighter.weapon_wait_ms = 783;
        fighter.saber.chain ^= 1;
        swings.follow(Some(&fighter), baton, ms);
    };
    swing(&mut swings, true, 1000.0);
    let first = swings.swings_at(1100.0, timing);
    swing(&mut swings, true, 1783.0);
    let blend_ms = f64::from(BATON_BLEND) * 1000.0;
    let blending = swings.swings_at(1783.0 + blend_ms / 2.0, timing);
    let after = swings.swings_at(1783.0 + blend_ms + 8.0, timing);
    let mut unarmed = BatonSwings::default();
    swing(&mut unarmed, false, 1000.0);
    let mut idle = BatonSwings::default();
    idle.follow(Some(&fighter), true, 1000.0);
    idle.follow(Some(&fighter), true, 1100.0);
    // A grenade's throw raises the timer with no swing: the chain stays.
    let mut thrown = BatonSwings::default();
    let mut throwing = Fighter::fresh(10, 0);
    thrown.follow(Some(&throwing), true, 1000.0);
    throwing.weapon_wait_ms = 800;
    thrown.follow(Some(&throwing), true, 1008.0);
    // Struck 200 ms into a swing, the swing fades out over the blend.
    let mut struck = BatonSwings::default();
    let mut hurt = Fighter::fresh(10, 0);
    struck.follow(Some(&hurt), true, 992.0);
    hurt.weapon_wait_ms = 783;
    hurt.saber.chain ^= 1;
    struck.follow(Some(&hurt), true, 1000.0);
    hurt.weapon_wait_ms = 0;
    hurt.pain_until = 1700;
    struck.follow(Some(&hurt), true, 1200.0);
    let fading = struck.swings_at(1200.0 + blend_ms / 2.0, timing);
    let faded = struck.swings_at(1200.0 + blend_ms + 8.0, timing);
    let track = |node: &str| asset_odyssey::anim::NodeTrack {
        node: node.to_string(),
        positions: Vec::new(),
        orientations: Vec::new(),
    };
    let whole = AnimationIr {
        name: "g1a1".to_string(),
        length: 1.467,
        transition: 0.25,
        root: None,
        tracks: [
            "torso_g",
            "torsoupr_g",
            "neck_g",
            "head_g",
            "lbicep_g",
            "lforearm_g",
            "lhand_g",
            "rbicep_g",
            "rforearm_g",
            "rhand_g",
        ]
        .map(track)
        .to_vec(),
        settings: Vec::new(),
        events: Vec::new(),
    };
    let kept: Vec<String> = swing_tracks(&whole)
        .tracks
        .into_iter()
        .map(|t| t.node)
        .collect();
    vec![
        (
            "swing_moves_torso_and_right_arm",
            check(
                kept == ["torso_g", "torsoupr_g", "rbicep_g", "rforearm_g", "rhand_g"],
                format!("the swing moves {kept:?}"),
            ),
        ),
        (
            "no_swing_from_other_rise",
            check(
                thrown.swings_at(1100.0, timing).is_empty(),
                "a grenade's timer draws no baton swing".to_string(),
            ),
        ),
        (
            "pain_fades_swing",
            check(
                fading.len() == 1 && (fading[0].2 - 0.5).abs() < 0.02 && faded.is_empty(),
                format!("halfway {fading:?}, after {faded:?}"),
            ),
        ),
        (
            "clip_by_chain",
            check(
                first.len() == 1
                    && first[0].0 == BATON
                    && blending.last().is_some_and(|(clip, ..)| *clip == BATON + 1),
                format!("first {first:?}, then {blending:?}"),
            ),
        ),
        (
            "crossfade_over_blend",
            check(
                blending.len() == 2
                    && blending[0].0 == BATON
                    && (blending[0].2 - 1.0).abs() < 0.001
                    && (blending[1].2 - 0.5).abs() < 0.02,
                format!("halfway through the blend {blending:?}"),
            ),
        ),
        (
            "outgoing_gone_after_blend",
            check(
                after.len() == 1 && after[0].0 == BATON + 1 && (after[0].2 - 1.0).abs() < 0.001,
                format!("after the blend {after:?}"),
            ),
        ),
        (
            "no_swing_without_baton",
            check(
                unarmed.swings_at(1100.0, timing).is_empty(),
                "fists draw no baton swing".to_string(),
            ),
        ),
        (
            "no_swing_without_rise",
            check(
                idle.swings_at(1100.0, timing).is_empty(),
                "a steady timer draws nothing".to_string(),
            ),
        ),
        aimed_swing_check(),
    ]
}

/// A swing that hits at 0.5 s and turns its hand 90 degrees after the hit:
/// drawn, the upper torso turns left by `BATON_AIM_TURN` and the hand moves
/// on only `BATON_FOLLOW_THROUGH` of the way.
#[cfg(feature = "probes")]
fn aimed_swing_check() -> (&'static str, Result<String, String>) {
    let keys = |turned: f32| {
        [0.0, 0.5, 1.0].map(|at| {
            let rotation = Quat::from_rotation_z(if at > 0.5 { turned } else { 0.0 });
            (at, rotation.to_array())
        })
    };
    let track = |node: &str, turned: f32| asset_odyssey::anim::NodeTrack {
        node: node.to_string(),
        positions: Vec::new(),
        orientations: keys(turned).to_vec(),
    };
    let clip = AnimationIr {
        name: "g1a2".to_string(),
        length: 1.0,
        transition: 0.25,
        root: None,
        tracks: vec![
            track("torsoUpr_g", 0.0),
            track("rhand_g", 90f32.to_radians()),
        ],
        settings: Vec::new(),
        events: vec![(0.5, "Hit".to_string())],
    };
    let drawn = swing_tracks(&clip);
    let yaw = |node: &str, at: usize| {
        let track = drawn.tracks.iter().find(|t| t.node == node);
        track.map_or(f32::NAN, |t| {
            let (axis, angle) = Quat::from_array(t.orientations[at].1).to_axis_angle();
            angle * axis.z.signum()
        })
    };
    let (torso, hand) = (
        yaw("torsoUpr_g", 0).to_degrees(),
        yaw("rhand_g", 2).to_degrees(),
    );
    let wanted_hand = 90.0 * BATON_FOLLOW_THROUGH;
    (
        "swing_aimed_and_cut_short",
        sim::probe::check(
            (torso - BATON_AIM_TURN.to_degrees()).abs() < 0.5 && (hand - wanted_hand).abs() < 0.5,
            format!(
                "the upper torso turns {torso:.1} degrees and the hand moves on {hand:.1} of 90 degrees after the hit"
            ),
        ),
    )
}

/// The attack's probes (`kjk sim probes --only creature_attack`): a rise of the
/// weapon timer begins one, the first look and a fall do not; a creature
/// model's gun shoots `b0a1`, its bare hands alternate `g0a1` and `g0a2`;
/// another body's rifle shoots `b7a1` (HK-47's), its blade swings `g2a1`
/// and `g2a2`, and a creature model's set is tried after its wield's. In the
/// Classic mode a creature that raises its weapon again begins none.
#[cfg(feature = "probes")]
pub fn attack_probes() -> sim::probe::Checks {
    use sim::combat::Fighter;
    use sim::probe::check;
    let mut attack = Attack::default();
    let mut fighter = Fighter::fresh(10, 0);
    // The pending begun after each look at a timer.
    let mut look = |timer: i32| {
        fighter.weapon_wait_ms = timer;
        attack.follow(Some(&fighter), false);
        std::mem::take(&mut attack.once.pending)
    };
    let looks = [look(1500), look(900), look(2400)];
    let names: Vec<(u16, String)> = attack_names(true).collect();
    let own: Vec<(u16, String)> = attack_names(false).collect();
    let named = |at: u16| {
        own.iter()
            .find(|(n, _)| *n == at)
            .map(|(_, name)| name.as_str())
    };
    let rifle = ATTACK + 70;
    let blade = ATTACK + 20;
    let rapid_retrigger = {
        let mut rapid = Attack::default();
        let mut f = Fighter::fresh(10, 0);
        f.weapon_wait_ms = 1200;
        rapid.follow(Some(&f), false);
        f.weapon_wait_ms = 1800;
        rapid.follow(Some(&f), false);
        let first_pending = std::mem::take(&mut rapid.once.pending);
        rapid.once.from = Some(100.0);
        // Simulate rapid next shot while previous clip is still playing (`once.busy()`).
        f.weapon_wait_ms = 2400;
        rapid.follow(Some(&f), false);
        let second_pending = std::mem::take(&mut rapid.once.pending);
        f.shooting.off_ms = 800;
        rapid.follow(Some(&f), false);
        let off_pending = std::mem::take(&mut rapid.once.pending);
        first_pending && second_pending && off_pending && rapid.count == 3
    };
    // How many attacks the Classic mode counts when the timer rises while the
    // weapon does `change`.
    let classic = |change| {
        let mut attack = Attack::default();
        let mut fighter = Fighter::fresh(10, 0);
        fighter.saber.change = change;
        for wait_ms in [0, 250] {
            fighter.weapon_wait_ms = wait_ms;
            attack.follow(Some(&fighter), true);
        }
        attack.count
    };
    let begun = [Change::Raising, Change::None].map(classic);
    vec![
        (
            "a rising weapon timer begins an attack, not the first look or a fall",
            check(looks == [false, false, true], format!("{looks:?}")),
        ),
        (
            "rapid main or offhand shots re-trigger Attack even while the prior clip plays",
            check(
                rapid_retrigger,
                format!("rapid_retrigger={rapid_retrigger}"),
            ),
        ),
        (
            "in the Classic mode, one who raises its weapon after a fall begins no attack",
            check(
                begun == [0, 1],
                format!("attacks as it raises its weapon and as it strikes: {begun:?}"),
            ),
        ),
        (
            "a creature model's attacks: g0a1 and g0a2 in turn, a gun's b0a1",
            check(
                names
                    == [
                        (ATTACK + 1, "g0a1".to_string()),
                        (ATTACK + 2, "g0a2".to_string()),
                        (ATTACK + 3, "b0a1".to_string()),
                    ]
                    && attack_of(8, 1)[2..] == [ATTACK + 1, ATTACK + 1]
                    && attack_of(8, 2)[2..] == [ATTACK + 2, ATTACK + 1]
                    && attack_of(7, 1)[2..] == [ATTACK + 3, ATTACK + 1],
                format!("{names:?}"),
            ),
        ),
        (
            "another body's: its wield's shot b<w>a1 or swings g<w>a1 and g<w>a2, first",
            check(
                named(rifle + 3) == Some("b7a1")
                    && named(rifle + 1).is_none()
                    && named(blade + 1) == Some("g2a1")
                    && named(blade + 2) == Some("g2a2")
                    && named(blade + 3).is_none()
                    && attack_of(7, 1)[0] == rifle + 3
                    && attack_of(2, 1)[0] == blade + 1
                    && attack_of(2, 2)[0] == blade + 2,
                format!("{own:?}"),
            ),
        ),
    ]
}

/// What a body keeps drawing as it moves (`kjk sim probes --only "kept on"`,
/// `kept_on`), 100 ms into each clip, alive: a round's flinch (2243, TSL's
/// Mandalorians answering shots on the Ravager as their script runs them
/// on) and swing (1239) stop as the body crosses the floor, in a held scene
/// or out of one, and go on while it stands; a script's animation in a held
/// scene goes on as it is walked; out of one it stops once settled (after
/// 400 ms), not before; a dying clip always plays.
#[cfg(feature = "probes")]
pub fn kept_probes() -> sim::probe::Checks {
    // Whether `animation` is kept `in_ms` after it began on a body walked or
    // standing, in a held scene or not.
    let at = |animation: u16, walked: bool, held: bool, in_ms: f64| {
        let acting = Acting {
            animation,
            since: 1000,
            ms: 1500,
            origin: Default::default(),
        };
        kept_on(&acting, (!walked, walked, true, held), 1000.0 + in_ms)
    };
    let cases = [
        ("flinch, walked, held", at(2243, true, true, 100.0), false),
        ("flinch, walked", at(2243, true, false, 100.0), false),
        ("flinch, standing", at(2243, false, false, 100.0), true),
        ("swing, walked", at(1239, true, false, 100.0), false),
        ("swing, standing, held", at(1239, false, true, 100.0), true),
        ("script's, walked, held", at(115, true, true, 100.0), true),
        (
            "script's, walked, settling",
            at(115, true, false, 100.0),
            true,
        ),
        (
            "script's, walked, settled",
            at(115, true, false, 500.0),
            false,
        ),
        ("dying, walked", at(DIE, true, false, 500.0), true),
    ];
    let wrong: Vec<&str> = cases
        .iter()
        .filter(|(_, got, want)| got != want)
        .map(|(name, ..)| *name)
        .collect();
    vec![(
        "a round's clip gives way to the body's walk, a held scene's script animation does not",
        sim::probe::check(wrong.is_empty(), format!("wrong: {wrong:?}")),
    )]
}

/// The flinch's probes (`kjk sim probes --only flinch`): a hit with no weapon
/// flinches a body that stands, once, and a weapon's a creature model; a
/// weapon's on a humanoid, a refused one, the first look, JA's own pain and a
/// death do not.
#[cfg(feature = "probes")]
pub fn flinch_probes() -> sim::probe::Checks {
    use sim::combat::{Delivery, Event, Fighter, Location, Outcome};
    use sim::probe::check;
    let event = |weapon, result, damage| Event {
        sequence: 0,
        tick: 0,
        by: None,
        result,
        location: Location::None,
        damage,
        weapon,
        at: None,
        visual: None,
        wild: false,
    };
    // Whether the hit `event` brings flinches, after a first look; on a
    // creature model with `weapons`.
    let flinches = |event: Event, pained: bool, hp: i32, weapons: bool| {
        let mut fighter = Fighter::fresh(10, 0);
        let mut flinch = Flinch::default();
        flinch.follow(Some(&fighter), false, weapons);
        fighter.record(event);
        fighter.hp = hp;
        flinch.follow(Some(&fighter), pained, weapons);
        let begun = flinch.once.pending;
        flinch.follow(Some(&fighter), false, weapons);
        (begun, flinch.once.pending)
    };
    let script = event(None, Outcome::Hit, 300);
    let blade = event(Some(Delivery::Melee), Outcome::Hit, 300);
    let cases = [
        ("script", flinches(script, false, 700, false), (true, true)),
        ("blade", flinches(blade, false, 700, false), (false, false)),
        (
            "blade on a beast",
            flinches(blade, false, 700, true),
            (true, true),
        ),
        (
            "refused",
            flinches(event(None, Outcome::Refused, 0), false, 1000, true),
            (false, false),
        ),
        ("pained", flinches(script, true, 700, false), (false, false)),
        ("killed", flinches(script, false, 0, true), (false, false)),
    ];
    let mut first = Flinch::default();
    let mut fighter = Fighter::fresh(10, 0);
    fighter.record(script);
    first.follow(Some(&fighter), false, false);
    let names: Vec<(u16, String)> = flinch_names(true).take(3).collect();
    vec![
        (
            "a hit with no weapon flinches a standing body, once",
            check(
                cases.iter().all(|(_, got, want)| got == want) && !first.once.pending,
                format!(
                    "{:?}; first look {}",
                    cases.map(|(name, got, _)| (name, got)),
                    first.once.pending
                ),
            ),
        ),
        (
            "the wield's damage clip, a creature model's own",
            check(
                names
                    == [
                        (FLINCH, "cdamages".to_string()),
                        (FLINCH + 1, "g1d1".to_string()),
                        (FLINCH + 2, "g2d1".to_string()),
                    ]
                    && flinch_of(4) == [FLINCH + 4, FLINCH],
                format!("{names:?}"),
            ),
        ),
    ]
}

/// The bound clips `animation` plays on a body of wield number `wield`
/// (`stance::wield`), the first bound one shown: `LOOPING_READY` the
/// wield's ready stance, else a creature model's own; any other its own.
pub fn stance_of(animation: u16, wield: u8) -> [Option<u16>; 2] {
    use asset_odyssey::creature::row_animation;
    match (animation, blows::of(animation)) {
        (LOOPING_READY, _) => [Some(READY + u16::from(wield)), Some(READY)],
        (_, Some((_, row))) => [
            Some(row_animation(row, false)),
            Some(row_animation(row, true)),
        ],
        _ => [Some(animation), None],
    }
}

/// The clips among `clips` a character's equipped items are hidden for
/// while it plays them: those `animations.2da` marks `hideequippeditems`
/// (the same in K1 and TSL; `kjk script security` checks the table).
pub const HIDES_ITEMS: &[&str] = &["inject", "unlockdr", "unlockcntr", "disablemine", "setmine"];

/// Whether `acting` hides its character's equipped items at `ms` (sim ms):
/// it plays one of `HIDES_ITEMS`.
pub fn hides_items(acting: &Acting, ms: f64) -> bool {
    acting.playing(ms as u64)
        && clips()
            .any(|(animation, name)| animation == acting.animation && HIDES_ITEMS.contains(&name))
}

/// How long after the grenade leaves its weapons stay hidden (ms): the
/// rest of `throwgren` after its release (1.5 s from `THROW_RELEASE`), as
/// long as the launch's after its shot.
const THROW_HIDES_MS: u64 = 700;

/// Whether `actor` is playing a Classic `CombatExchangeKind::ItemUse` whose
/// clip (`inject`) hides equipped items in KOTOR's `animations.2da`.
pub fn exchange_hides_weapons(
    exchanges: &[sim::CombatExchange],
    actor: sim::SimId,
    now_ms: u64,
) -> bool {
    use sim::combat::items::{Use, use_of};
    exchanges.iter().any(|ex| {
        ex.is_active_at(now_ms)
            && ex.attacker == actor
            && ex.kind == sim::CombatExchangeKind::ItemUse
            && !matches!(
                use_of(ex.swing_row),
                Some(Use::Shield { .. } | Use::Activated | Use::Squad { .. })
            )
    })
}

/// Whether `actor` is playing a Classic `CombatExchangeKind::GrenadeThrow`
/// (whose `throwgren` / `throwgren1` rows do not set `hideequippeditems`).
pub fn exchange_is_grenade_throw(
    exchanges: &[sim::CombatExchange],
    actor: sim::SimId,
    now_ms: u64,
) -> bool {
    exchanges.iter().any(|ex| {
        ex.is_active_at(now_ms)
            && ex.attacker == actor
            && ex.kind == sim::CombatExchangeKind::GrenadeThrow
    })
}

/// Whether `fighter`'s weapons are hidden at `ms` (sim ms) in `OdysseyNative`
/// mode: a scripted clip in `HIDES_ITEMS` or an active `inject` `ItemUse`
/// exchange hides equipped items, while Classic grenade throws (`throwgren` /
/// `throwgren1`) do not.
pub fn hides_weapons_odyssey(
    fighter: &sim::combat::Fighter,
    ms: f64,
    exchanges: &[sim::CombatExchange],
    actor: sim::SimId,
    now_ms: u64,
) -> bool {
    fighter
        .acting
        .is_some_and(|acting| hides_items(&acting, ms))
        || exchange_hides_weapons(exchanges, actor, now_ms)
}

/// Whether `fighter`'s weapons are hidden at `ms` (sim ms): a clip that
/// hides its equipped items plays (`hides_items`), or it charges or has just
/// thrown a grenade, its hand on the grenade, not the weapon (`Throw`).
pub fn hides_weapons(fighter: &sim::combat::Fighter, ms: f64) -> bool {
    let (row, at) = fighter.pack.last;
    let thrown = at > 0
        && sim::combat::grenades::is_grenade(row)
        && (at..at + THROW_HIDES_MS).contains(&(ms as u64));
    fighter
        .acting
        .is_some_and(|acting| hides_items(&acting, ms))
        || fighter.pack.charging_from.is_some()
        || fighter.pack.readied == sim::combat::items::Readied::On
        || thrown
}

/// A body's scripted clips, bound to its nodes, by constant.
pub type Bound = Vec<(u16, Animator)>;

/// Clip `wanted` of a body's `bound` clips, if it has it.
fn clip_of(bound: &Bound, wanted: u16) -> Option<&Animator> {
    bound
        .iter()
        .find(|(a, _)| *a == wanted)
        .map(|(_, clip)| clip)
}

/// The node a body's throw is drawn under (`THROW_ROOT`): a model without
/// it (a droid's: HK-47's `Fore_body`) the lowest node over both its hand
/// hooks; one without hands (T3-M4) none, its whole `throwgren` drawn.
fn throw_root(ir: &asset_odyssey::model::ModelIr) -> Option<String> {
    let named = |name: &str| {
        ir.nodes
            .iter()
            .position(|n| n.name.eq_ignore_ascii_case(name))
    };
    if named(THROW_ROOT).is_some() {
        return Some(THROW_ROOT.to_string());
    }
    let over = |mut at: Option<usize>| {
        std::iter::from_fn(move || {
            let node = at?;
            at = ir.nodes[node].parent;
            Some(node)
        })
    };
    let left: Vec<usize> = over(named("lhand")).collect();
    over(named("rhand"))
        .find(|node| left.contains(node))
        .map(|node| ir.nodes[node].name.clone())
}

/// A body model's scripted clips matched to node indices (`scene::Unbound`),
/// reusable across every spawned creature that shares that model and clip set.
pub struct UnboundActs(Vec<(u16, Arc<crate::scene::Unbound>)>);

impl UnboundActs {
    /// Binds every clip to `nodes`, sharing the single `Arc<[Entity]>` and each
    /// `Arc<Unbound>` with zero per-clip heap allocations.
    pub fn bind(&self, nodes: &Arc<[Entity]>) -> Bound {
        let mut out = Vec::with_capacity(self.0.len());
        for (animation, unbound) in &self.0 {
            if let Some(animator) = unbound.bind_shared(nodes) {
                out.push((*animation, animator));
            }
        }
        out
    }
}

/// Matches a body model's loaded clips to its node indices (`scene::unbound_under`).
/// Upper-body variants restrict binding to `throw_root` without cloning the
/// `AnimationIr` tracks.
pub fn unbound(
    ir: &asset_odyssey::model::ModelIr,
    clips: &[(u16, Arc<AnimationIr>)],
) -> UnboundActs {
    let root = throw_root(ir);
    let attack = ATTACK..ATTACK + 100;
    let unarmed = UNARMED..UNARMED + UNARMED_COUNT;
    let mut out = Vec::with_capacity(clips.len());
    for (animation, clip) in clips {
        let swing = (BATON..=BATON + 1).contains(animation);
        let upper_only = matches!(*animation, THROW | LAUNCH) || swing;
        let clip = match (swing, *animation == CROUCH) {
            (true, _) => Arc::new(swing_tracks(clip)),
            (false, true) => Arc::new(kneel(clip, ir, root.as_deref())),
            (false, false) => Arc::clone(clip),
        };
        let root_override = if upper_only { root.as_deref() } else { None };
        if let Some(bound) = crate::scene::unbound_under(ir, &clip, root_override) {
            out.push((*animation, Arc::new(bound)));
        }
    }
    if let Some(root) = root.as_deref() {
        for (animation, clip) in clips {
            if !(attack.contains(animation) || unarmed.contains(animation)) {
                continue;
            }
            if let Some(bound) = crate::scene::unbound_under(ir, clip, Some(root)) {
                out.push((animation + UPPER, Arc::new(bound)));
            }
        }
    }
    UnboundActs(out)
}

/// Signature of a model's node hierarchy and rest poses for [`BindCache`].
fn ir_bind_signature(ir: &asset_odyssey::model::ModelIr) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(&mut h, &ir.animation_scale.to_bits().to_le_bytes());
    mix(&mut h, &(ir.nodes.len() as u64).to_le_bytes());
    for node in &ir.nodes {
        mix(&mut h, node.name.as_bytes());
        mix(&mut h, &[0xff, u8::from(node.animated)]);
        let parent = node.parent.map_or(u32::MAX, |p| p as u32);
        mix(&mut h, &parent.to_le_bytes());
        for f in node.translation {
            mix(&mut h, &f.to_bits().to_le_bytes());
        }
        for f in node.rotation {
            mix(&mut h, &f.to_bits().to_le_bytes());
        }
    }
    h
}

struct BindCacheEntry {
    source_clips: Vec<(u16, Arc<AnimationIr>)>,
    unbound: Arc<UnboundActs>,
}

/// Per-scene cache of [`UnboundActs`] keyed by model skeleton signature and
/// exact source clip `Arc` identity, so repeated creatures share their bound
/// track tables instead of duplicating them.
#[derive(Default)]
pub struct BindCache {
    entries: std::collections::BTreeMap<(String, u64), Vec<BindCacheEntry>>,
}

impl BindCache {
    /// The cache key for `ir`, paired with exact clip identity matching.
    pub fn key(ir: &asset_odyssey::model::ModelIr) -> (String, u64) {
        (ir.name.to_ascii_lowercase(), ir_bind_signature(ir))
    }

    fn lookup(
        &self,
        key: &(String, u64),
        clips: &[(u16, Arc<AnimationIr>)],
    ) -> Option<Arc<UnboundActs>> {
        let bucket = self.entries.get(key)?;
        bucket.iter().find_map(|entry| {
            let same = entry.source_clips.len() == clips.len()
                && entry
                    .source_clips
                    .iter()
                    .zip(clips)
                    .all(|((a1, c1), (a2, c2))| a1 == a2 && Arc::ptr_eq(c1, c2));
            same.then(|| Arc::clone(&entry.unbound))
        })
    }

    /// Binds `clips` to `placed`'s spawned `nodes`, reusing the cached
    /// [`UnboundActs`] for matching models.
    pub fn bind(
        &mut self,
        placed: &crate::viewer::Placed,
        clips: &[(u16, Arc<AnimationIr>)],
        nodes: &[Entity],
    ) -> Bound {
        let key = Self::key(&placed.ir);
        let acts = match self.lookup(&key, clips) {
            Some(found) => found,
            None => {
                let built = Arc::new(unbound(&placed.ir, clips));
                self.entries.entry(key).or_default().push(BindCacheEntry {
                    source_clips: clips.to_vec(),
                    unbound: Arc::clone(&built),
                });
                built
            }
        };
        let shared_nodes: Arc<[Entity]> = Arc::from(nodes);
        acts.bind(&shared_nodes)
    }

    /// Drops the entries whose clips no body uses any more, so that the clips
    /// of scenes that are gone do not stay for the rest of the session.
    pub fn forget_unused(&mut self) {
        self.entries.retain(|_, bucket| {
            bucket.retain(|entry| {
                (entry.unbound.0.iter()).any(|(_, acts)| Arc::strong_count(acts) > 1)
            });
            !bucket.is_empty()
        });
    }
}

/// The loaded clips bound to a body's nodes (`scene::animator`); the throw
/// and the baton's swings to its upper body only (`throw_root`). Each attack is bound twice: whole,
/// and on the upper body at `UPPER` past its id, for a body that attacks
/// while it moves.
pub fn bind(
    placed: &crate::viewer::Placed,
    clips: &[(u16, Arc<AnimationIr>)],
    nodes: &[Entity],
) -> Bound {
    let shared_nodes: Arc<[Entity]> = Arc::from(nodes);
    unbound(&placed.ir, clips).bind(&shared_nodes)
}

/// A character's grenade throw as its body shows it (`THROW`), from its
/// snapshots: the charge (`Pack::charging_from`) draws the hand back and
/// holds it there; the throw (`Pack::last`, a grenade's row and when)
/// brings it over the head as the grenade leaves, and the clip plays out.
/// One wearing a wrist launcher raises its arm and fires (`LAUNCH`) where
/// its body has the clip.
#[derive(Default, Clone, Copy)]
pub struct Throw {
    /// The charge last seen begin (sim ms), and whether it still runs.
    from: Option<u64>,
    charging: bool,
    /// The throw last seen (sim ms).
    thrown: Option<u64>,
    /// Whether it wears a wrist launcher (`gear::traits::WRIST_LAUNCHER`).
    launcher: bool,
    /// It has a grenade readied (`Pack::readied`): the throw's first pose is
    /// held, the grenade in hand, until the charge draws the hand back.
    readied: bool,
}

impl Throw {
    /// Follows `fighter` (as its later snapshot has it), wearing a wrist
    /// `launcher` or not; a fallen one throws nothing.
    pub fn follow(&mut self, fighter: Option<&sim::combat::Fighter>, launcher: bool) {
        let Some(fighter) = fighter.filter(|f| f.alive()) else {
            *self = Throw::default();
            return;
        };
        self.launcher = launcher;
        let pack = &fighter.pack;
        self.readied = pack.readied == sim::combat::items::Readied::On;
        self.charging = pack.charging_from.is_some();
        if pack.charging_from.is_some() {
            self.from = pack.charging_from;
        }
        let (row, at) = pack.last;
        if at > 0 && sim::combat::grenades::is_grenade(row) {
            self.thrown = Some(at);
        }
    }

    /// The throw's clip (`bound`'s `THROW`, or its `LAUNCH` with a launcher)
    /// at `ms` (sim ms): how far in and how much over the pose. A launch's
    /// charge raises the arm to its shot, and the shot plays out from there.
    pub fn shown<'a>(&self, bound: &'a Bound, ms: f64) -> Option<(&'a Animator, f32, f32)> {
        let clip = |wanted: u16| clip_of(bound, wanted);
        let launch = clip(LAUNCH).filter(|_| self.launcher);
        let (clip, held_at, release) = match launch {
            Some(launch) => (launch, LAUNCH_FIRE, LAUNCH_FIRE),
            None => (clip(THROW)?, THROW_HELD, THROW_RELEASE),
        };
        let held = |charged: f64| held_at * (charged / WIND_UP_MS).clamp(0.0, 1.0) as f32;
        // A readied grenade holds the clip's first pose (`READY_AT`), and the
        // charge goes on from it with no fade.
        let ready = self.readied.then_some((clip, READY_AT, 1.0));
        let thrown = self
            .thrown
            .filter(|&at| self.from.is_none_or(|from| at >= from) && ms >= at as f64);
        let (from, at) = match (thrown, self.from) {
            (Some(at), from) => {
                let from = from.unwrap_or(at) as f64;
                let since = ms - at as f64;
                let reached = held(at as f64 - from);
                let at = if since < WHIP_MS {
                    reached + (release - reached) * (since / WHIP_MS) as f32
                } else {
                    release + ((since - WHIP_MS) / 1000.0) as f32
                };
                (from, at)
            }
            (None, Some(from)) if self.charging && ms >= from as f64 => {
                (from as f64, held(ms - from as f64))
            }
            _ => return ready,
        };
        let length = clip.length();
        let fade_in = if self.readied {
            1.0
        } else {
            ((ms - from) / THROW_FADE_IN_MS).clamp(0.0, 1.0) as f32
        };
        let fade_out = ((length - at) / clip.transition()).clamp(0.0, 1.0);
        let weight = fade_in.min(fade_out);
        (weight > 0.0)
            .then_some((clip, at.min(length), weight))
            .or(ready)
    }
}

/// What a body shows of scripts' animations: the one its character plays,
/// and the one that played before, fading out; each with when (sim ms)
/// it was broken off, if it was.
#[derive(Default)]
pub struct Shows {
    playing: Option<(Acting, Option<f64>)>,
    /// When (sim ms) a newly swapped clip began showing in place of a
    /// previous one, so it blends in smoothly even if its `Acting::since`
    /// predates the switch (e.g. `or_talk` resuming after a gesture).
    shown_since: Option<f64>,
    /// When (sim ms) the loop `playing` carries on began: the same looped
    /// animation played again as its time ran out goes on from there
    /// (`CARRIED_MS`), not from its start.
    carried_from: Option<u64>,
    /// The replaced or broken-off clip still fading out: its `Acting`,
    /// when it broke off (sim ms), and when it had started showing if it
    /// itself had replaced an earlier clip (`shown_since`).
    fading: Option<(Acting, f64, Option<f64>)>,
    /// The round's clip it last finished, whole: the ready stance it holds
    /// until the next round (`shown`).
    last_round: Option<Acting>,
    /// The one playing when its events were last read, and how long it had
    /// played then (seconds, a loop's rounds counted; `passed`).
    heard: Option<(Acting, f32)>,
    /// When (sim ms) the body was first followed: a clip begun before it
    /// (a save loaded mid-clip) is heard from there on, not from its start.
    first: Option<f64>,
    /// Whether it crossed the floor when last followed: it holds no ready
    /// stance then (`shown`), its legs' run or walk shows.
    moving: bool,
}

impl Shows {
    /// Follows the character at `ms`: what it plays now, and whether it
    /// stands still out of a fight, alive (else what plays breaks off; a
    /// round's clip, a blow or its answer, is broken off only by its
    /// character dying, `alive`, or crossing the floor, `moving`, so a
    /// gunner a script runs on draws its run, not its last shot or flinch
    /// slid over the floor; anything else, while a conversation holds the
    /// world, `held`, only by dying, the sim's queue ending it, S7). One
    /// that is replaced or stopped fades out from then; a loop played again
    /// as its time runs out carries on (`carried_from`).
    pub fn follow(
        &mut self,
        acting: Option<Acting>,
        (still, moving, alive, held): (bool, bool, bool, bool),
        ms: f64,
    ) {
        self.first.get_or_insert(ms);
        self.moving = moving;
        if self.playing.map(|(was, _)| was) != acting {
            let replacing = self.playing.is_some() || self.fading.is_some();
            let carried = match (self.playing, acting) {
                (Some((was, None)), Some(now)) => carries_on(&was, &now),
                _ => false,
            };
            if carried {
                let was = self.playing.map(|(was, _)| was.since);
                self.carried_from = self.carried_from.or(was);
            } else {
                self.carried_from = None;
                let was_shown_since = self.shown_since;
                self.shown_since = (replacing && acting.is_some()).then_some(ms);
                if let Some((was, broke)) = self.playing.take() {
                    self.fading = Some((
                        was,
                        broke.map_or(ms, |broke| broke.min(ms)),
                        was_shown_since,
                    ));
                    self.last_round =
                        (broke.is_none() && blows::of(was.animation).is_some()).then_some(was);
                }
            }
            self.playing = acting.map(|acting| (acting, None));
        }
        // A body that arrives from a run as it begins (a walk to a mine
        // ends in its skill's use) settles first.
        if let Some((acting, broke @ None)) = &mut self.playing
            && !kept_on(acting, (still, moving, alive, held), ms)
        {
            *broke = Some(ms);
        }
    }

    /// Clears the cached combat-round ready stance (`last_round`), e.g. when
    /// switching out of Classic RTwP back to Real-Time JA mode so JA swings
    /// never snap back to KOTOR's `g<wield>r1` pose between moves.
    pub fn clear_last_round(&mut self) {
        self.last_round = None;
    }

    /// The events (its MDL's, by name) the clip of the animation it plays
    /// (by the character's wield number `wield`) passed since they were
    /// last read, at `ms`: from its start for one begun since (`heard_from`),
    /// none once it is no longer shown. The time heard is how long the clip
    /// has played, a loop's rounds counted, so a loop wraps only when that
    /// time runs past its end. A view's time that goes back (a joined
    /// player's own character, whose time runs ahead of the others') plays
    /// nothing again (issue 415).
    pub fn passed<'a>(&mut self, bound: &'a Bound, ms: f64, wield: u8) -> Vec<&'a str> {
        let shown = self.run().and_then(|(acting, broke)| {
            let animator = clip_for(bound, acting.animation, wield)?;
            (clip_end(&acting, animator, broke).0 > ms).then_some((acting, animator))
        });
        let Some((acting, animator)) = shown else {
            self.heard = None;
            return Vec::new();
        };
        let once = plays_once(acting.animation);
        let played = ((ms - acting.since as f64) / 1000.0).max(0.0) as f32;
        let at = if once {
            played.min(animator.length())
        } else {
            played
        };
        let first = self
            .first
            .into_iter()
            .chain(self.shown_since)
            .reduce(f64::max);
        let from = heard_from(self.heard, (acting, at), first);
        self.heard = Some((acting, at.max(from)));
        crate::model_fx::passed_since(animator.clip(), (from, at), !once)
    }

    /// The clips shown at `ms` (`shown`, by the character's wield number
    /// `wield`), the one fading out first; in a fight (`combat`: its own
    /// melee wield number) a character whose last clip was a round's holds
    /// its wield's ready stance once that clip ends (`ready`), under it as
    /// it fades, and on between rounds. The one replaced stays whole under
    /// the one blending in, as `Gob::Animate` moves each node from the pose
    /// it holds toward the new clip: what is under them both never shows
    /// between two clips.
    pub fn shown<'a>(
        &self,
        bound: &'a Bound,
        ms: f64,
        (wield, combat): (u8, Option<u8>),
    ) -> impl Iterator<Item = (&'a Animator, f32, f32)> {
        let run = self.run();
        let ready = combat.filter(|_| !self.moving).and_then(|wield| {
            let (acting, broke) = run.or(self.last_round.map(|round| (round, None)))?;
            ready(bound, (&acting, broke), wield, ms)
        });
        let playing = run.and_then(|(acting, broke)| {
            shown(bound, (&acting, wield), ms, (broke, None, self.shown_since))
        });
        let hold_at = run.and_then(|(acting, broke)| {
            if broke.is_some() {
                return None;
            }
            let starting = self.shown_since.is_some_and(|since| {
                ms <= since
                    && clip_for(bound, acting.animation, wield)
                        .is_some_and(|clip| clip_end(&acting, clip, None).0 > ms)
            });
            let blending = starting
                || playing.is_some_and(|(clip, _, _)| rising(clip, &acting, self.shown_since, ms));
            blending.then(|| self.shown_since.unwrap_or(acting.since as f64))
        });
        let fading = self.fading.and_then(|(acting, broke, shown_since)| {
            shown(
                bound,
                (&acting, wield),
                ms,
                (Some(broke), hold_at, shown_since),
            )
        });
        ready.into_iter().chain(fading).chain(playing)
    }

    /// What plays, as it is drawn: a loop carried on (`carried_from`) from
    /// when it began, for its time then and since.
    fn run(&self) -> Option<(Acting, Option<f64>)> {
        let (acting, broke) = self.playing?;
        let Some(from) = self.carried_from else {
            return Some((acting, broke));
        };
        let ms = if acting.ms == u32::MAX {
            u32::MAX
        } else {
            let end = acting.since.saturating_add(u64::from(acting.ms));
            u32::try_from(end.saturating_sub(from)).unwrap_or(u32::MAX)
        };
        let carried = Acting {
            since: from,
            ms,
            ..acting
        };
        Some((carried, broke))
    }
}

/// Whether `now`, played as `was` was playing unbroken, carries it on: the
/// same looped animation, begun again as `was`'s time ran out
/// (`CARRIED_MS`).
fn carries_on(was: &Acting, now: &Acting) -> bool {
    was.animation == now.animation
        && !plays_once(now.animation)
        && was.ms != u32::MAX
        && now.since >= was.since
        && now.since <= was.since + u64::from(was.ms) + CARRIED_MS
}

/// Whether `clip`, shown for `acting`, is still blending in at `ms`
/// (`blended_in`).
fn rising(clip: &Animator, acting: &Acting, shown_since: Option<f64>, ms: f64) -> bool {
    let from = shown_since.unwrap_or(acting.since as f64);
    ((ms - from) / 1000.0) < f64::from(clip.transition())
}

/// Whether a body stands, alive and out of a fight, so that the script's
/// animation it plays (`acting`) goes on (`kept_on`). A weapon in its hand
/// does not matter, as in the original game: a duelist who gives up falls to
/// the ground with the sword still in the hand. An item's use
/// (`sim::combat::items::clips`), such as a shield's, goes on in a fight
/// too, and so does an animation that hides the equipped items
/// (`hides_items`), such as Security.
pub fn undisturbed(fighter: &Fighter, acting: Option<&Acting>, moving: bool, ms: f64) -> bool {
    !moving
        && fighter.alive()
        && (!fighter.fighting(ms as u64)
            || fighter.pack.using.is_some()
            || acting.is_some_and(|acting| hides_items(acting, ms)))
}

/// Whether `acting`, playing on a body at `ms`, goes on being drawn
/// (`Shows::follow`): a dying clip always; a round's clip, a blow or its
/// answer, while its character lives and does not cross the floor
/// (`moving`); anything else while a conversation holds the world (`held`)
/// while it lives, out of one while it stands `still` or has not yet
/// settled from the run that brought it there. `kjk playthrough`'s and
/// `kjk dialogue check`'s motion checks judge slides by it.
pub fn kept_on(
    acting: &Acting,
    (still, moving, alive, held): (bool, bool, bool, bool),
    ms: f64,
) -> bool {
    let round = blows::of(acting.animation).is_some();
    acting.animation == DIE
        || if round {
            alive && !moving
        } else if held {
            alive
        } else {
            still || ms <= acting.since as f64 + SETTLE_MS
        }
}

/// Where (seconds in) the events of `acting`'s clip, now `at` in, are heard
/// from, the clip `heard` last as it was: from there for the same one (the
/// same animation from the same start, a loop carried on longer too), from
/// its start for one begun since the body was `first` followed (sim ms),
/// else from `at`: a clip already playing when the body was first seen (a
/// save loaded in the middle of it) cues only what comes after.
pub fn heard_from(
    heard: Option<(Acting, f32)>,
    (acting, at): (Acting, f32),
    first: Option<f64>,
) -> f32 {
    match heard {
        Some((was, from)) if (was.animation, was.since) == (acting.animation, acting.since) => from,
        _ if first.is_some_and(|first| (acting.since as f64) < first) => at,
        _ => 0.0,
    }
}

/// The clip of `animation` bound for `wield` in `bound`.
fn clip_for(bound: &Bound, animation: u16, wield: u8) -> Option<&Animator> {
    stance_of(animation, wield)
        .into_iter()
        .flatten()
        .find_map(|wanted| bound.iter().find(|(a, _)| *a == wanted))
        .map(|(_, animator)| animator)
}

/// When (sim ms) `acting` finishes fading out and the duration of its fade
/// (`out`, ms).
fn clip_end(acting: &Acting, animator: &Animator, broke: Option<f64>) -> (f64, f64) {
    let since = acting.since as f64;
    let fade = f64::from(animator.transition()) * 1000.0;
    let once = plays_once(acting.animation);
    let end = if acting.animation == DIE {
        f64::INFINITY
    } else if once {
        since + once_ms(acting, animator.length()) + fade / 2.0
    } else {
        since + f64::from(acting.ms) + fade
    };
    let out = if once && broke.is_none() {
        fade / 2.0
    } else {
        fade
    };
    (broke.map_or(end, |broke| end.min(broke + fade)), out)
}

/// What a body of wield number `wield` shows of a scripted animation at
/// `ms` (sim ms): its clip (`stance_of`), how far in (seconds), and how
/// much of it over the JA pose (0 to 1). `broke`: when (sim ms) it was
/// broken off, if it was: it fades out from then, unless `hold_at` holds
/// it frozen at `ms.min(at)` while the next clip blends in over it (so it
/// stays at its weight when replaced and never resurrects once faded).
fn shown<'a>(
    bound: &'a Bound,
    (acting, wield): (&Acting, u8),
    ms: f64,
    (broke, hold_at, shown_since): (Option<f64>, Option<f64>, Option<f64>),
) -> Option<(&'a Animator, f32, f32)> {
    let animator = clip_for(bound, acting.animation, wield)?;
    let since = acting.since as f64;
    let length = animator.length();
    let transition = animator.transition();
    let clip_at = ((ms - since) / 1000.0).max(0.0) as f32;
    let at_ms = match hold_at {
        Some(at) => ms.min(at),
        None => ms,
    };
    let fade_in_ms = broke.map_or(at_ms, |broke| at_ms.min(broke));
    let fade_in = ((fade_in_ms - shown_since.unwrap_or(since)) / 1000.0).max(0.0) as f32;
    let (end, out) = clip_end(acting, animator, broke);
    let left = ((end - at_ms) / out).clamp(0.0, 1.0) as f32;
    let weight = blended_in(fade_in, transition) * left;
    let at = if plays_once(acting.animation) {
        clip_at.min(length)
    } else {
        animator.looped(clip_at)
    };
    (weight > 0.0).then_some((animator, at, weight))
}

/// How much of a scripted clip shows `seconds` after it began, of
/// `transition` seconds, as the games' `Gob::Animate` has it: from the clip's
/// start, each node moves each frame by a weight toward the clip, a weight
/// that grows by the frame's share of `transition` until it reaches 1. What
/// is left of the pose before is the product of `1 - weight`, so it is
/// mostly gone in about a quarter of a second, whatever the transition.
pub(crate) fn blended_in(seconds: f32, transition: f32) -> f32 {
    if seconds >= transition {
        return 1.0;
    }
    1.0 - (-seconds * seconds / (2.0 * transition * BLEND_FRAME)).exp()
}

/// The ready stance (`g<wield>r1`, the pause pose reone holds in combat)
/// a character holds after a round's clip (`blows`): its own wield's. It
/// fades in over its
/// transition time before the clip ends and loops from there; none once
/// the clip is broken off (the character died). Its clips are `READY` plus
/// the wield number.
fn ready<'a>(
    bound: &'a Bound,
    (acting, broke): (&Acting, Option<f64>),
    wield: u8,
    ms: f64,
) -> Option<(&'a Animator, f32, f32)> {
    if broke.is_some() {
        return None;
    }
    blows::of(acting.animation)?;
    let clip = clip_for(bound, acting.animation, wield)?;
    let (_, stance) = bound.iter().find(|(a, _)| *a == READY + u16::from(wield))?;
    let end = acting.since as f64 + f64::from(clip.length()) * 1000.0;
    let fade = f64::from(stance.transition()) * 1000.0;
    let weight = ((ms - (end - fade)) / fade).clamp(0.0, 1.0) as f32;
    let at = stance.looped(((ms - end).max(0.0) / 1000.0) as f32);
    (weight > 0.0).then_some((stance, at, weight))
}
