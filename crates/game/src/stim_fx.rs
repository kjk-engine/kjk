//! The medpac and stim screen effect: a short adrenaline surge drawn over
//! the world the moment a medpac's healing lands on the player or the
//! player's stim takes effect (screen only: no hands, no animation).
//!
//! Its layers are drawn by the composite pass under every screen
//! (`ui_composite.wesl`), so the HUD, the crosshair and the reticles always
//! draw sharp over it, and none of it reaches the middle half of the screen
//! (a box half as wide and half as tall as the screen):
//!
//! - a cyan-blue edge vignette (`#38BDF8` to `#00E5FF`, its inner edge from
//!   55% to the edge of the screen), its inner edge rippled by a moving
//!   organic noise and pulsing inward twice, as a heartbeat;
//! - a red / cyan split of the colour channels and a barrel lens punch
//!   (-0.05 easing out to 0), the split held to the outer fifth of the
//!   screen;
//! - cooler, crisper colours: contrast up 8%, the bright parts lifted for
//!   the first tenth of the run, and the low health vignette cleared while
//!   it shows;
//! - a light radial zoom blur in the corners (outside 65% of the way out).
//!
//! The camera's field of view also kicks out 2.5 degrees at once and eases
//! back (`fov_kick`).
//!
//! Every layer follows one envelope over a normalized run from 0 to 1,
//! `DURATION_S` long (`envelope`): an attack, a sustain with a damped
//! pulse, and a cubic decay. Damage while it runs breaks it off
//! (`StimFx::interrupt_stim_effect`): it fades out over `INTERRUPT_S`.
//!
//! A Force Heal landing on the player (a Heal cast, by the player or a
//! companion, with the player's health rising close to it) draws a calmer
//! effect of the same cyan-blue: one slow swell of the edge vignette over
//! `FORCE_DURATION_S`, its ripple drifting slower, the bright parts softly
//! lifted, and no colour split, lens punch, corner blur or kick of the view
//! (`force_envelope`). A Force power the player casts on itself (Force
//! Speed, Force Valor and the like, not one used on others such as Force
//! Drain) draws the same glow without the sparkles (`buff_envelope`). Both
//! answer to their own toggle, "Force Vignette".
//!
//! The Health Screen Effects page's "Medpac and Stim Effect" turns it off
//! (`ui::draw::stim_effect`). A run's `dump` writes it (`stim_fx`), and a
//! run's commands drive it (`ui stim`, `StimFx::script`).

use bevy::prelude::*;

use crate::sim_host::{OwnSeat, PresentedSnapshot};
use crate::ui_composite::UiComposite;

/// How long the whole effect runs (seconds). The envelope's phases are
/// shares of it, so a longer run keeps its shape.
pub(crate) const DURATION_S: f32 = 0.5;

/// How long the effect takes to fade out once damage breaks it off
/// (seconds).
pub(crate) const INTERRUPT_S: f32 = 0.15;

/// The envelope's phases as shares of the run, from the design's 2.5-second
/// timeline: the attack ends at 0.15 s, the sustain at 1.2 s, and the decay
/// at 2.5 s.
const ATTACK_END: f32 = 0.15 / 2.5;
const SUSTAIN_END: f32 = 1.2 / 2.5;
/// The brightness lift lasts the first 0.25 s of 2.5.
const EXPOSURE_END: f32 = 0.25 / 2.5;
/// The vignette's pulse: 1.8 Hz over the design's 2.5 s, in cycles a run,
/// so it beats inward twice in the sustain however long the run is.
const PULSE_CYCLES: f32 = 1.8 * 2.5;
/// The cyan tint's level through the sustain, as a share of its peak.
const SUSTAIN_TINT: f32 = 0.6;
/// The barrel lens punch on the trigger (it eases out to 0).
const DISTORTION: f32 = -0.05;
/// The contrast boost at full strength (+8%).
const CONTRAST: f32 = 0.08;
/// The field of view's kick on the trigger (degrees).
pub(crate) const FOV_KICK_DEG: f32 = 2.5;

/// Each layer's weight at one point of the run (`envelope`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Weights {
    /// The cyan edge vignette, 0 to 1 (its peak).
    pub tint: f32,
    /// The vignette's pulse, -1 to 1: above 0 its inner edge moves in.
    pub pulse: f32,
    /// The colour split, 0 to 1.
    pub aberration: f32,
    /// The barrel punch: `DISTORTION` to 0.
    pub distortion: f32,
    /// The corners' zoom blur, 0 to 1.
    pub blur: f32,
    /// The contrast boost: 0 to `CONTRAST`.
    pub contrast: f32,
    /// The highlights' lift, 0 to 1.
    pub exposure: f32,
    /// The field of view's kick (degrees).
    pub fov: f32,
    /// The Force Heal's sparkles round the screen's edges, 0 to 1.
    pub sparkle: f32,
}

impl Weights {
    /// Every weight times `share` (a fade).
    fn scaled(self, share: f32) -> Weights {
        Weights {
            tint: self.tint * share,
            pulse: self.pulse * share,
            aberration: self.aberration * share,
            distortion: self.distortion * share,
            blur: self.blur * share,
            contrast: self.contrast * share,
            exposure: self.exposure * share,
            fov: self.fov * share,
            sparkle: self.sparkle * share,
        }
    }

    /// Whether nothing shows.
    #[cfg(feature = "probes")]
    pub(crate) fn none(&self) -> bool {
        *self == Weights::default()
    }

    /// The composite's eight values (`UiComposite::stim`): the tint, the
    /// pulse, the split, the punch; the blur, the contrast, the lift, and
    /// `seconds` into the run (for the noise's motion). Then the sparkles,
    /// `sparkle_seconds` (their own clock, which keeps running while a broken
    /// off run fades), and two unused values.
    pub(crate) fn words(&self, seconds: f32, sparkle_seconds: f32) -> [f32; 12] {
        [
            self.tint,
            self.pulse,
            self.aberration,
            self.distortion,
            self.blur,
            self.contrast,
            self.exposure,
            seconds,
            self.sparkle,
            sparkle_seconds,
            0.0,
            0.0,
        ]
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn ease_out_cubic(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// The weights `t` of the way through a run (0 to 1; outside it none).
///
/// - Attack (to `ATTACK_END`): the vignette snaps in to its peak, the
///   colour split and the corner blur spike, the brightness lifts, and the
///   field of view kicks out 2.5 degrees at once.
/// - Sustain (to `SUSTAIN_END`): the tint settles to 60% of its peak while
///   the vignette pulses inward twice on a damped sine; the split and the
///   blur die away fast, and the field of view eases back to where it was.
/// - Decay (to the end): everything left eases out to 0 on a cubic curve.
///
/// The lens punch starts at `DISTORTION` and eases out to 0 over the
/// attack and the start of the sustain.
pub(crate) fn envelope(t: f32) -> Weights {
    if !(0.0..1.0).contains(&t) {
        return Weights::default();
    }
    // Everything still showing eases out over the decay.
    let decay = if t <= SUSTAIN_END {
        1.0
    } else {
        1.0 - ease_out_cubic((t - SUSTAIN_END) / (1.0 - SUSTAIN_END))
    };
    let attack = smooth(t / ATTACK_END);
    let after = (t - ATTACK_END).max(0.0);
    let sustain_span = SUSTAIN_END - ATTACK_END;
    // The tint: up to its peak, then down to 60% of it early in the sustain.
    let tint = if t < ATTACK_END {
        attack
    } else {
        SUSTAIN_TINT + (1.0 - SUSTAIN_TINT) * (-after / (sustain_span * 0.2)).exp()
    } * decay;
    // The pulse: a damped sine from the end of the attack.
    let pulse = if t < ATTACK_END {
        0.0
    } else {
        (std::f32::consts::TAU * PULSE_CYCLES * after).sin() * (-2.0 * after / sustain_span).exp()
    } * decay;
    // The split and the blur: a spike that dies away within the sustain.
    let spike = if t < ATTACK_END {
        attack
    } else {
        (-after / (sustain_span * 0.15)).exp()
    } * decay;
    let distortion = DISTORTION * (1.0 - ease_out_cubic(t / (ATTACK_END + sustain_span * 0.4)));
    let exposure = if t < ATTACK_END {
        attack
    } else {
        1.0 - smooth((t - ATTACK_END) / (EXPOSURE_END - ATTACK_END))
    };
    let fov = FOV_KICK_DEG * (1.0 - smooth(t / SUSTAIN_END));
    Weights {
        tint,
        pulse,
        aberration: spike,
        distortion,
        blur: spike,
        contrast: CONTRAST * attack * decay,
        exposure,
        fov,
        sparkle: 0.0,
    }
}

/// How long the Force Heal effect runs (seconds): calmer and longer than the
/// medpac's surge.
pub(crate) const FORCE_DURATION_S: f32 = 1.0;

/// How long after a Heal is cast (sim ms) the player's health rising counts
/// as that Heal landing on the player.
const HEAL_WINDOW_MS: u64 = 600;

/// The Force Heal effect's weights `t` of the way through its run (0 to 1;
/// outside it none): the medpac's cyan-blue vignette in one slow swell,
/// up and back down (`sin(πt)^1.5`), its inner edge drawn in as it swells,
/// the bright parts softly lifted. No colour split, no lens punch, no
/// corner blur and no kick of the view: the Force calms, it does not jolt.
/// Small cyan-white sparkles twinkle round the screen's edges with it, as
/// KOTOR's Force Heal sparkles round the one it heals. They come a little
/// sooner and stay a little longer than the glow (`sin(πt)^0.8`).
pub(crate) fn force_envelope(t: f32) -> Weights {
    if !(0.0..1.0).contains(&t) {
        return Weights::default();
    }
    let swell = (std::f32::consts::PI * t).sin().max(0.0).powf(1.5);
    Weights {
        tint: 0.8 * swell,
        pulse: 0.7 * swell,
        exposure: 0.35 * swell,
        sparkle: (std::f32::consts::PI * t).sin().max(0.0).powf(0.8),
        ..Weights::default()
    }
}

/// The weights `t` of the way through the run of a Force power the player
/// casts on itself: the Force Heal's slow cyan-blue swell (`force_envelope`)
/// with no sparkles, since the sparkles belong to healing.
pub(crate) fn buff_envelope(t: f32) -> Weights {
    Weights {
        sparkle: 0.0,
        ..force_envelope(t)
    }
}

/// Which effect a run draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A medpac or a stim: the adrenaline surge (`envelope`).
    #[default]
    Stim,
    /// A Force Heal landing on the player (`force_envelope`).
    ForceHeal,
    /// A Force power the player casts on itself, such as Force Speed or
    /// Force Valor: the Force Heal's glow without its sparkles
    /// (`buff_envelope`).
    ForceBuff,
}

impl Kind {
    fn duration(self) -> f32 {
        match self {
            Kind::Stim => DURATION_S,
            Kind::ForceHeal | Kind::ForceBuff => FORCE_DURATION_S,
        }
    }

    fn weights(self, t: f32) -> Weights {
        match self {
            Kind::Stim => envelope(t),
            Kind::ForceHeal => force_envelope(t),
            Kind::ForceBuff => buff_envelope(t),
        }
    }

    /// How fast the vignette's ripple moves, as a share of its seconds: the
    /// Force Heal's drifts slower.
    fn ripple(self) -> f32 {
        match self {
            Kind::Stim => 1.0,
            Kind::ForceHeal | Kind::ForceBuff => 0.35,
        }
    }
}

/// The effect's state: whether a run is under way and how far it is, and
/// what the player's snapshot showed last (to see a use land and damage
/// come in).
#[derive(Resource, Debug, Default)]
pub(crate) struct StimFx {
    /// Which effect the run draws.
    kind: Kind,
    /// Seconds into the run under way.
    run: Option<f32>,
    /// The run broken off by damage: the weights it had then, and the
    /// seconds since.
    fading: Option<(Weights, f32)>,
    /// A run's command holds the run at this share of it (for pictures).
    held: Option<f32>,
    /// The player's use under way on the last snapshot seen (`Pack::using`),
    /// when it lands (`items::lands_at`) and that snapshot's time.
    using: Option<(u16, u64)>,
    lands: Option<u64>,
    seen_ms: u64,
    /// Last `Pack::last` seen on the current character so Classic consumable
    /// impacts (which stamp `pack.last` without staging `pack.using`) trigger
    /// the screen effect once at their impact moment without firing on load.
    last_use: Option<(u16, u64)>,
    /// The player's hit points and vitality on the last snapshot seen
    /// (hundredths).
    health: Option<i32>,
    /// The character those were seen on. Switched to another, its health is
    /// not compared with the last one's, so a switch to a healthier
    /// companion is not taken as healing.
    who: Option<sim::SimId>,
    /// The session's rule book (`sim_host::LiveRules`), so a use lands as the
    /// simulation lands it (`items::lands_at_with_rules`). `None` reads the
    /// defaults.
    rules: Option<std::sync::Arc<rules::RuleBook>>,
    /// What started the last run, for `dump`.
    cause: Option<&'static str>,
    /// When the player's health last rose (sim ms).
    rose_at: Option<u64>,
    /// The last Heal cast already taken as landing on the player (sim ms),
    /// so one cast starts one run.
    heal_taken: Option<u64>,
    /// The last Force power the player cast on itself that was already shown
    /// (sim ms, `power_fx::HealsCast::buffs`), so one cast starts one run.
    buff_taken: Option<u64>,
    /// How many medpacs, stims and repair kits the player has injected that
    /// landed, whether the screen effect is on or not. The pad shakes on each
    /// new one (`pad::injected`), as its sound plays and its effect starts.
    pub(crate) injections: u32,
    /// Seconds since the last run began, for the sparkles' twinkle. It keeps
    /// running after the run is broken off, so they do not freeze as they
    /// fade.
    sparkle_s: f32,
}

impl StimFx {
    /// Starts the effect of `kind` from the top.
    pub(crate) fn trigger(&mut self, cause: &'static str, kind: Kind) {
        self.kind = kind;
        self.run = Some(0.0);
        self.fading = None;
        self.cause = Some(cause);
        self.sparkle_s = 0.0;
    }

    /// The design's `InterruptStimEffect()`: breaks off the run under way at
    /// once and fades what shows out over `INTERRUPT_S`. Nothing happens
    /// when no run is under way.
    pub(crate) fn interrupt_stim_effect(&mut self) {
        if let Some(run) = self.run.take() {
            let now = self.kind.weights(run / self.kind.duration());
            self.fading = Some((now, 0.0));
        }
    }

    /// The weights showing now.
    pub(crate) fn weights(&self) -> Weights {
        if let Some(share) = self.held {
            return self.kind.weights(share);
        }
        if let Some((from, seconds)) = self.fading {
            let left = 1.0 - smooth(seconds / INTERRUPT_S);
            return from.scaled(left);
        }
        self.run.map_or_else(Weights::default, |run| {
            self.kind.weights(run / self.kind.duration())
        })
    }

    /// The field of view's kick now (degrees).
    pub(crate) fn fov_kick(&self) -> f32 {
        self.weights().fov
    }

    /// Moves the run on by `seconds`, ending it at its end.
    fn advance(&mut self, seconds: f32) {
        self.sparkle_s += seconds;
        let duration = self.kind.duration();
        if let Some(run) = self.run.as_mut() {
            *run += seconds;
            if *run >= duration {
                self.run = None;
            }
        }
        if let Some((_, fade)) = self.fading.as_mut() {
            *fade += seconds;
            if *fade >= INTERRUPT_S {
                self.fading = None;
            }
        }
    }

    /// A run's command (`ui stim ...`): `go` starts the medpac and stim
    /// effect, `force` the Force Heal effect, `buff` the glow of a Force
    /// power cast on oneself, `interrupt` breaks it off,
    /// `hold T` holds the last one started at `T` of the way through (0 to
    /// 1) for a picture, `free` lets it go. False for anything else.
    pub(crate) fn script(&mut self, words: &[&str]) -> bool {
        match words {
            ["go"] => self.trigger("command", Kind::Stim),
            ["force"] => self.trigger("command", Kind::ForceHeal),
            ["buff"] => self.trigger("command", Kind::ForceBuff),
            ["interrupt"] => self.interrupt_stim_effect(),
            ["hold", share] => match share.parse::<f32>() {
                Ok(share) => self.held = Some(share.clamp(0.0, 0.999)),
                Err(_) => return false,
            },
            ["free"] => self.held = None,
            _ => return false,
        }
        true
    }

    /// One snapshot of the player: a medpac's healing or a stim landing
    /// (the time it lands passed since the last snapshot, the use still
    /// under way or ended in its own time, not broken off) starts the effect
    /// when `on`: an injection lands as the hand reaches the thigh
    /// (`items::impact_ms`). A Heal cast (`heal_cast`, sim ms, by anyone:
    /// the player or a companion) with the player's health rising within
    /// `HEAL_WINDOW_MS` after it starts the Force Heal effect when `force_on`;
    /// a medpac or a stim landing at the same moment is the one shown. A
    /// Force power the player casts on itself (`buff_cast`, sim ms) starts
    /// the same glow without sparkles when `force_on`.
    /// Health lost while either runs breaks it off.
    /// `watch` for the character `id`, the one the player plays now. A
    /// switch to another character starts afresh: its health is not compared
    /// with the last one's, so a healthier companion is not taken as healed,
    /// and the last one's use is not taken as its own.
    fn watch_as(
        &mut self,
        id: sim::SimId,
        fighter: &sim::combat::Fighter,
        now_ms: u64,
        on: (bool, bool),
        casts: (Option<u64>, Option<u64>),
    ) {
        if self.who != Some(id) {
            self.who = Some(id);
            self.health = None;
            self.using = None;
            self.lands = None;
            self.rose_at = None;
            self.last_use = None;
        }
        self.watch(fighter, now_ms, on, casts);
    }

    fn watch(
        &mut self,
        fighter: &sim::combat::Fighter,
        now_ms: u64,
        (on, force_on): (bool, bool),
        (heal_cast, buff_cast): (Option<u64>, Option<u64>),
    ) {
        use sim::combat::items::{Use, use_of};
        let landed = self
            .using
            .zip(self.lands)
            .filter(|&((_, until), lands)| {
                self.seen_ms < lands
                    && now_ms >= lands
                    && fighter.alive()
                    && (fighter.pack.using == self.using
                        || (fighter.pack.using.is_none() && until <= now_ms))
            })
            .and_then(|((row, _), _)| use_of(row))
            .or_else(|| {
                let prev = self.last_use?;
                if fighter.alive()
                    && fighter.pack.using.is_none()
                    && fighter.pack.last != prev
                    && fighter.pack.last.1 != 0
                {
                    use_of(fighter.pack.last.0)
                } else {
                    None
                }
            });
        let health = fighter.hp + fighter.pack.vitality.max(0);
        let hurt = self.health.is_some_and(|was| health < was);
        if hurt {
            self.interrupt_stim_effect();
        }
        if self.health.is_some_and(|was| health > was) {
            self.rose_at = Some(now_ms);
        }
        // A Heal heals as it is paid for, or later through its script, so
        // only a rise at or after the cast is the Heal landing. A rise before
        // the cast, such as a medpac's, does not count for a Heal that then
        // leaves the player's health as it was.
        let force_heal = heal_cast
            .filter(|cast| self.heal_taken != Some(*cast))
            .filter(|cast| {
                self.rose_at
                    .is_some_and(|rose| rose >= *cast && rose - *cast <= HEAL_WINDOW_MS)
            });
        if matches!(
            landed,
            Some(Use::Heal { .. } | Use::Squad { .. } | Use::Stim(_))
        ) {
            self.injections = self.injections.wrapping_add(1);
        }
        match landed {
            Some(Use::Heal { .. } | Use::Squad { .. }) if on => {
                self.trigger("medpac", Kind::Stim);
            }
            Some(Use::Stim(_)) if on => self.trigger("stim", Kind::Stim),
            _ => {
                if let Some(cast) = force_heal.filter(|_| force_on) {
                    self.trigger("force heal", Kind::ForceHeal);
                    self.heal_taken = Some(cast);
                }
            }
        }
        if let Some(cast) = force_heal {
            self.heal_taken = Some(cast);
        }
        // A Force power the player cast on itself (`buff_cast`) shows the
        // glow without sparkles. It does not cut short a medpac's, a stim's
        // or a Force Heal's run already under way. A cast from long ago,
        // seen first now, is not shown.
        let buff = buff_cast
            .filter(|cast| self.buff_taken != Some(*cast))
            .filter(|cast| now_ms.saturating_sub(*cast) <= HEAL_WINDOW_MS);
        if let Some(cast) = buff {
            self.buff_taken = Some(cast);
            let busy = self.run.is_some() && self.kind != Kind::ForceBuff;
            if force_on && !busy {
                self.trigger("force power", Kind::ForceBuff);
            }
        }
        self.using = fighter.pack.using;
        self.lands = sim::combat::items::lands_at_with_rules(
            &fighter.pack,
            self.rules.as_deref().unwrap_or(&rules::DEFAULTS),
        );
        self.last_use = Some(fighter.pack.last);
        self.seen_ms = now_ms;
        self.health = Some(health);
    }
}

pub(crate) struct StimFxPlugin;

impl Plugin for StimFxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StimFx>().add_systems(Last, run);
    }
}

/// Each frame: watches the player's snapshot (`StimFx::watch`), moves the
/// run on, and hands the weights to the composite (`UiComposite::stim`).
/// A photo mode shot leaves it out.
#[allow(clippy::too_many_arguments)]
fn run(
    time: Res<Time>,
    presented: Option<Res<PresentedSnapshot>>,
    seat: Option<Res<OwnSeat>>,
    (ui, photo): (
        Option<Res<crate::ui_view::Ui>>,
        Option<Res<crate::photo_mode::PhotoMode>>,
    ),
    (mut fx, heals): (ResMut<StimFx>, Option<Res<crate::power_fx::HealsCast>>),
    live: Option<Res<crate::sim_host::LiveRules>>,
    mut composites: Query<&mut UiComposite>,
    (mut facts, dump_due): (ResMut<console::DumpFacts>, Res<console::DumpDue>),
) {
    let on = ui
        .as_deref()
        .is_none_or(|ui| ui::draw::stim_effect(&ui.vm.settings));
    let force_on = ui
        .as_deref()
        .is_none_or(|ui| ui::draw::force_vignette(&ui.vm.settings));
    let heal_cast = heals.as_deref().and_then(|heals| heals.last);
    let snapshot = presented.as_deref().map(|presented| presented.0.current());
    let fighter = snapshot.zip(seat.as_deref()).and_then(|(snapshot, seat)| {
        let me = snapshot.standing(seat.0)?;
        let buff_cast = heals
            .as_deref()
            .and_then(|heals| heals.buffs.get(&me.id).copied());
        Some((me.fighter?, snapshot.time_ms, buff_cast, me.id))
    });
    fx.rules = live.map(|live| std::sync::Arc::clone(&live.0));
    match fighter {
        Some((fighter, now_ms, buff_cast, id)) => {
            fx.watch_as(id, &fighter, now_ms, (on, force_on), (heal_cast, buff_cast))
        }
        None => {
            fx.using = None;
            fx.health = None;
        }
    }
    let kind_on = match fx.kind {
        Kind::Stim => on,
        Kind::ForceHeal | Kind::ForceBuff => force_on,
    };
    if !kind_on {
        fx.run = None;
        fx.fading = None;
    }
    let seconds = fx.run.unwrap_or(0.0) * fx.kind.ripple();
    // A held picture twinkles as the run would at that point.
    let sparkle_seconds = fx
        .held
        .map_or(fx.sparkle_s, |share| share * fx.kind.duration());
    let weights = fx.weights();
    fx.advance(time.delta_secs());
    let photo_on = photo
        .as_deref()
        .is_some_and(crate::photo_mode::PhotoMode::is_on);
    let words = if photo_on {
        [0.0; 12]
    } else {
        weights.words(seconds, sparkle_seconds)
    };
    for mut composite in &mut composites {
        if composite.stim != words {
            composite.stim = words;
        }
    }
    if dump_due.0 {
        facts.0.insert(
            "stim_fx".into(),
            serde_json::json!({
                "on": on,
                "running": fx.run.is_some(),
                "fading": fx.fading.is_some(),
                "held": fx.held,
                "seconds": fx.run,
                "cause": fx.cause,
                "kind": format!("{:?}", fx.kind),
                "heal_cast": heal_cast,
                "rose_at": fx.rose_at,
                "weights": {
                    "tint": weights.tint,
                    "pulse": weights.pulse,
                    "aberration": weights.aberration,
                    "distortion": weights.distortion,
                    "blur": weights.blur,
                    "contrast": weights.contrast,
                    "exposure": weights.exposure,
                    "fov": weights.fov,
                },
            }),
        );
    }
}

/// The probes (`kjk sim probes`, group "stim effect").
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    let at = |t: f32| envelope(t);
    let attack_peak = at(ATTACK_END);
    let mid_sustain = at((ATTACK_END + SUSTAIN_END) / 2.0);
    let before_decay = at(SUSTAIN_END - 0.001);
    let late = at(0.98);
    // The pulse's inward beats (crossings from out to in) in the sustain.
    let mut beats = 0;
    let mut was = 0.0;
    for step in 0..=1000 {
        let t = ATTACK_END + (SUSTAIN_END - ATTACK_END) * step as f32 / 1000.0;
        let now = at(t).pulse;
        if was <= 0.0 && now > 0.0 && step > 0 {
            beats += 1;
        }
        was = now;
    }
    let mut fx = StimFx::default();
    fx.trigger("probe", Kind::Stim);
    fx.advance(DURATION_S * 0.3);
    let before = fx.weights();
    fx.interrupt_stim_effect();
    let just_after = fx.weights();
    fx.advance(INTERRUPT_S * 0.5);
    let halfway = fx.weights();
    fx.advance(INTERRUPT_S * 0.6);
    let gone = fx.weights();
    let mut ran = StimFx::default();
    ran.trigger("probe", Kind::Stim);
    ran.advance(DURATION_S + 0.01);
    let landings = landings();
    let injected = injections();
    let healed = force_heals();
    let switched = switches();
    let buffed = force_buffs();
    let swell_mid = force_envelope(0.5);
    vec![
        (
            "envelope",
            check(
                at(-0.1).none()
                    && at(1.0).none()
                    && (attack_peak.tint - 1.0).abs() < 1e-3
                    && (at(0.0).fov - FOV_KICK_DEG).abs() < 1e-3
                    && (at(0.0).distortion - DISTORTION).abs() < 1e-3
                    && attack_peak.aberration > 0.99
                    && (mid_sustain.tint - SUSTAIN_TINT).abs() < 0.05
                    && mid_sustain.aberration < 0.1
                    && before_decay.fov.abs() < 1e-3
                    && at(EXPOSURE_END + 0.01).exposure < 1e-3
                    && late.tint < 0.01
                    && late.contrast < 0.01,
                format!(
                    "attack peak {attack_peak:?}, mid sustain {mid_sustain:?}, before the decay {before_decay:?}, late {late:?}"
                ),
            ),
        ),
        (
            "two inward pulses",
            check(beats == 2, format!("{beats} inward beats in the sustain")),
        ),
        (
            "interrupt fades in 0.15 s",
            check(
                just_after == before
                    && halfway.tint < before.tint
                    && halfway.tint > 0.0
                    && gone.none()
                    && fx.run.is_none(),
                format!("before {before:?}, half way {halfway:?}, after {gone:?}"),
            ),
        ),
        (
            "medpac and stim landings",
            check(
                landings == ["medpac", "stim", "none", "none", "none", "interrupted"],
                format!("{landings:?}"),
            ),
        ),
        (
            "medpac and stim injections counted for the pad",
            check(injected == [1, 1, 0, 0, 1, 1], format!("{injected:?}")),
        ),
        (
            "only the player's own injections shake the pad",
            own_injections_only(),
        ),
        (
            "force heal: one calm swell",
            check(
                force_envelope(-0.1).none()
                    && force_envelope(1.0).none()
                    && (swell_mid.tint - 0.8).abs() < 1e-3
                    && swell_mid.aberration == 0.0
                    && swell_mid.distortion == 0.0
                    && swell_mid.blur == 0.0
                    && swell_mid.fov == 0.0
                    && force_envelope(0.25).tint < swell_mid.tint
                    && force_envelope(0.75).tint < swell_mid.tint,
                format!("{swell_mid:?}"),
            ),
        ),
        (
            "force heal landings",
            check(
                healed == ["force heal", "none", "none", "medpac", "medpac", "none"],
                format!("{healed:?}"),
            ),
        ),
        (
            "a switch to a healthier companion is not healing",
            check(
                switched == ["none", "force heal", "none"],
                format!("{switched:?}"),
            ),
        ),
        (
            "a companion's Heal is heard",
            crate::power_fx::heals_heard().map(|heard| format!("{heard:?}")),
        ),
        (
            "the powers cast on oneself are heard, and Drain is not",
            crate::power_fx::buffs_heard().map(|heard| format!("{heard:?}")),
        ),
        (
            "a power cast on oneself shows the glow without sparkles",
            check(
                buffed == ["force power", "none", "force heal", "none"]
                    && buff_envelope(0.5).tint > 0.0
                    && buff_envelope(0.5).sparkle == 0.0,
                format!("{buffed:?}"),
            ),
        ),
        (
            "ends after its duration",
            check(
                ran.run.is_none() && ran.weights().none(),
                format!("{:?}", ran.run),
            ),
        ),
    ]
}

/// What `StimFx::watch` makes of a use in turn, each begun at 0 and due to
/// end at 1.5 s, seen at 0.5 s and then at 0.7 s (past the injection's
/// impact, 0.64 s): a medpac (K1's row 64), an adrenal stim (row 69), a
/// medpac broken off at 0.6 s (before its impact), a grenade's use, a
/// medpac with the effect turned off, and damage taken while a run is
/// under way. The injections land at their impact, not at their use's end.
#[cfg(feature = "probes")]
fn landings() -> Vec<&'static str> {
    let begun = |row: u16| {
        let mut fighter = sim::combat::Fighter::fresh(100, 0);
        fighter.pack.using = Some((row, 1500));
        fighter.pack.last = (row, 0);
        fighter
    };
    let outcome = |row: u16, broken: bool, on: bool| {
        let mut fx = StimFx::default();
        let mut fighter = begun(row);
        fx.watch(&fighter, 500, (on, true), (None, None));
        if broken {
            fighter.pack.using = None;
            fx.watch(&fighter, 600, (on, true), (None, None));
        }
        fx.watch(&fighter, 700, (on, true), (None, None));
        if fx.run.is_some() {
            fx.cause.unwrap_or("?")
        } else {
            "none"
        }
    };
    let grenade = (0..400u16)
        .find(|row| sim::combat::items::use_of(*row).is_some_and(|kind| kind.thrown()))
        .unwrap_or(0);
    let mut hurt = StimFx::default();
    let mut fighter = begun(64);
    hurt.watch(&fighter, 500, (true, true), (None, None));
    hurt.watch(&fighter, 700, (true, true), (None, None));
    hurt.advance(0.1);
    fighter.hp -= 500;
    hurt.watch(&fighter, 800, (true, true), (None, None));
    let interrupted = if hurt.run.is_none() && hurt.fading.is_some() {
        "interrupted"
    } else {
        "still running"
    };
    vec![
        outcome(64, false, true),
        outcome(69, false, true),
        outcome(64, true, true),
        outcome(grenade, false, true),
        outcome(64, false, false),
        interrupted,
    ]
}

/// Play's effect and pad systems (`run`, `pad::injected`) over the arena's
/// snapshot, with a second character beside the player: a creature
/// injecting a medpac shakes nothing, while the player is idle and while
/// the player's own medpac is still on its way; the player's own medpac
/// shakes the pad once, as it lands (`pad::INJECTED`), and not again on the
/// frames after.
#[cfg(feature = "probes")]
fn own_injections_only() -> Result<String, String> {
    use sim::probe::check;
    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .cloned()
        .ok_or("no player in the arena")?;
    let other_id = sim::SimId(start.entities.iter().map(|e| e.id.0).max().unwrap_or(0) + 1);
    // A medpac (row 64) under way: begun at `from`, ending 1.5 s later.
    let medpac = |fighter: &mut sim::combat::Fighter, from: u64| {
        fighter.pack.using = Some((64, from + 1500));
        fighter.pack.last = (64, from);
    };
    // The frame's snapshot: whose medpac is under way, at `ms`.
    let frame = |ms: u64, other_from: Option<u64>, own_from: Option<u64>| {
        let mut snapshot = start.clone();
        snapshot.time_ms = ms;
        let mut other = me;
        other.id = other_id;
        other.kind = sim::Kind::Object(sim::module::ObjectKind::Creature, 0);
        if let (Some(from), Some(fighter)) = (other_from, other.fighter.as_mut()) {
            medpac(fighter, from);
        }
        snapshot.entities.push(other);
        if let Some(from) = own_from
            && let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id)
            && let Some(fighter) = own.fighter.as_mut()
        {
            medpac(fighter, from);
        }
        PresentedSnapshot(sim::Presented::new(snapshot), Vec::new())
    };
    let mut app = App::new();
    app.add_plugins(bevy::time::TimePlugin)
        .add_message::<crate::pad::Rumble>()
        .init_resource::<StimFx>()
        .init_resource::<console::DumpFacts>()
        .init_resource::<console::DumpDue>()
        .insert_resource(crate::sim_host::OwnSeat(sim::Seat(0)))
        .add_systems(Update, (run, crate::pad::injected).chain());
    let shakes = |app: &mut App, presented: PresentedSnapshot| {
        app.insert_resource(presented);
        app.update();
        let mut messages = app
            .world_mut()
            .resource_mut::<Messages<crate::pad::Rumble>>();
        messages.drain().count()
    };
    let mut log = Vec::new();
    // The creature's medpac, begun at 0 ms, lands at its impact (640 ms).
    for ms in [0, 300, 700, 1000] {
        log.push(("creature", ms, shakes(&mut app, frame(ms, Some(0), None))));
    }
    // The player's own, begun at 2000 ms, with the creature injecting again.
    for ms in [2000, 2300, 2700, 3000, 3600] {
        let own = (ms < 3500).then_some(2000);
        log.push(("own", ms, shakes(&mut app, frame(ms, Some(2000), own))));
    }
    let felt: Vec<_> = log.iter().filter(|(_, _, n)| *n > 0).collect();
    check(
        felt.len() == 1 && felt[0].0 == "own" && felt[0].1 == 2700 && felt[0].2 == 1,
        format!("shakes {log:?}"),
    )
}

/// How many injections `StimFx::watch` counts for the pad's shake: a medpac
/// and a stim that land (one each), a medpac broken off before its impact
/// and a grenade (none), a medpac with the screen effect turned off (one:
/// the shake follows the Vibration setting, not the effect's), and a medpac
/// watched on after it landed (still one).
#[cfg(feature = "probes")]
fn injections() -> Vec<u32> {
    let count = |row: u16, broken: bool, on: bool, extra: bool| {
        let mut fx = StimFx::default();
        let mut fighter = sim::combat::Fighter::fresh(100, 0);
        fighter.pack.using = Some((row, 1500));
        fighter.pack.last = (row, 0);
        fx.watch(&fighter, 500, (on, true), (None, None));
        if broken {
            fighter.pack.using = None;
            fx.watch(&fighter, 600, (on, true), (None, None));
        }
        fx.watch(&fighter, 700, (on, true), (None, None));
        if extra {
            fx.watch(&fighter, 800, (on, true), (None, None));
            fighter.pack.using = None;
            fx.watch(&fighter, 1600, (on, true), (None, None));
        }
        fx.injections
    };
    let grenade = (0..400u16)
        .find(|row| sim::combat::items::use_of(*row).is_some_and(|kind| kind.thrown()))
        .unwrap_or(0);
    vec![
        count(64, false, true, false),
        count(69, false, true, false),
        count(64, true, true, false),
        count(grenade, false, true, false),
        count(64, false, false, false),
        count(64, false, true, true),
    ]
}

/// What `StimFx::watch` makes of a Heal in turn: health rising 0.2 s after
/// a Heal was cast (its effect shown), the same cast seen again on the next
/// snapshot (one run a cast), health rising with no Heal cast (Drain Life,
/// regeneration: nothing), a medpac landing as a Heal lands (the medpac's
/// effect shown), a medpac landing before a Heal that does not heal the
/// player (the medpac's effect kept), and a Heal with its effect turned
/// off.
#[cfg(feature = "probes")]
fn force_heals() -> Vec<&'static str> {
    let shown = |fx: &StimFx| {
        if fx.run.is_some() {
            fx.cause.unwrap_or("?")
        } else {
            "none"
        }
    };
    let healed = |fighter: &mut sim::combat::Fighter| fighter.hp += 2000;
    let mut out = Vec::new();
    // A Heal cast at 1000, the health up at 1200.
    let mut fx = StimFx::default();
    let mut fighter = sim::combat::Fighter::fresh(100, 0);
    fighter.hp = 3000;
    fx.watch(&fighter, 1000, (true, true), (Some(1000), None));
    healed(&mut fighter);
    fx.watch(&fighter, 1200, (true, true), (Some(1000), None));
    out.push(shown(&fx));
    // The same cast again: no new run.
    fx.run = None;
    fx.watch(&fighter, 1300, (true, true), (Some(1000), None));
    out.push(shown(&fx));
    // Health up with no Heal cast.
    let mut fx = StimFx::default();
    let mut fighter = sim::combat::Fighter::fresh(100, 0);
    fighter.hp = 3000;
    fx.watch(&fighter, 1000, (true, true), (None, None));
    healed(&mut fighter);
    fx.watch(&fighter, 1200, (true, true), (None, None));
    out.push(shown(&fx));
    // A medpac landing (begun at 560, so it lands at 1200) as a Heal lands.
    let mut fx = StimFx::default();
    let mut fighter = sim::combat::Fighter::fresh(100, 0);
    fighter.hp = 3000;
    fighter.pack.using = Some((64, 2060));
    fighter.pack.last = (64, 560);
    fx.watch(&fighter, 1000, (true, true), (Some(1000), None));
    healed(&mut fighter);
    fx.watch(&fighter, 1200, (true, true), (Some(1000), None));
    out.push(shown(&fx));
    // A medpac landing at 1200, then a party Heal cast at 1500 that leaves
    // the player's health as it was: the medpac's run goes on.
    let mut fx = StimFx::default();
    let mut fighter = sim::combat::Fighter::fresh(100, 0);
    fighter.hp = 3000;
    fighter.pack.using = Some((64, 2060));
    fighter.pack.last = (64, 560);
    fx.watch(&fighter, 1000, (true, true), (None, None));
    healed(&mut fighter);
    fx.watch(&fighter, 1200, (true, true), (None, None));
    fx.watch(&fighter, 1500, (true, true), (Some(1500), None));
    fx.watch(&fighter, 1600, (true, true), (Some(1500), None));
    out.push(shown(&fx));
    // The effect turned off.
    let mut fx = StimFx::default();
    let mut fighter = sim::combat::Fighter::fresh(100, 0);
    fighter.hp = 3000;
    fx.watch(&fighter, 1000, (true, false), (Some(1000), None));
    healed(&mut fighter);
    fx.watch(&fighter, 1200, (true, false), (Some(1000), None));
    out.push(shown(&fx));
    out
}

/// What `StimFx::watch` makes of a Force power the player casts on itself,
/// in turn: one cast (its glow shown), the same cast seen again on the next
/// snapshot (one run a cast), one cast during a Force Heal's run (the Force
/// Heal's run kept), and one cast with the Force Vignette turned off.
#[cfg(feature = "probes")]
fn force_buffs() -> Vec<&'static str> {
    let shown = |fx: &StimFx| {
        if fx.run.is_some() {
            fx.cause.unwrap_or("?")
        } else {
            "none"
        }
    };
    let mut out = Vec::new();
    let fighter = sim::combat::Fighter::fresh(100, 0);
    // Cast at 1000, seen at 1050.
    let mut fx = StimFx::default();
    fx.watch(&fighter, 1000, (true, true), (None, None));
    fx.watch(&fighter, 1050, (true, true), (None, Some(1000)));
    out.push(shown(&fx));
    // The same cast again: no new run.
    fx.run = None;
    fx.watch(&fighter, 1100, (true, true), (None, Some(1000)));
    out.push(shown(&fx));
    // Cast while a Force Heal runs: the heal's run goes on.
    let mut fx = StimFx::default();
    fx.trigger("force heal", Kind::ForceHeal);
    fx.watch(&fighter, 1000, (true, true), (None, None));
    fx.watch(&fighter, 1050, (true, true), (None, Some(1000)));
    out.push(shown(&fx));
    // The Force Vignette turned off.
    let mut fx = StimFx::default();
    fx.watch(&fighter, 1000, (true, false), (None, None));
    fx.watch(&fighter, 1050, (true, false), (None, Some(1000)));
    out.push(shown(&fx));
    out
}

/// What `StimFx::watch_as` makes of a party Heal cast at 1000 while the
/// player stands at 3000 hit points, seen again at 1200, in turn: after a
/// switch to a companion at 5000 (the Heal still in its window), on the
/// same character healed to 5000, and after a switch to a companion with a
/// medpac in use that lands at 1200 for the one switched from.
#[cfg(feature = "probes")]
fn switches() -> Vec<&'static str> {
    let shown = |fx: &StimFx| {
        if fx.run.is_some() {
            fx.cause.unwrap_or("?")
        } else {
            "none"
        }
    };
    let at = |hp: i32| {
        let mut fighter = sim::combat::Fighter::fresh(100, 0);
        fighter.hp = hp;
        fighter
    };
    let (me, companion) = (sim::SimId(1), sim::SimId(2));
    let heal = (Some(1000), None);
    let mut out = Vec::new();
    let mut fx = StimFx::default();
    fx.watch_as(me, &at(3000), 1000, (true, true), heal);
    fx.watch_as(companion, &at(5000), 1200, (true, true), heal);
    out.push(shown(&fx));
    let mut fx = StimFx::default();
    fx.watch_as(me, &at(3000), 1000, (true, true), heal);
    fx.watch_as(me, &at(5000), 1200, (true, true), heal);
    out.push(shown(&fx));
    let mut fx = StimFx::default();
    let mut using = at(3000);
    using.pack.using = Some((64, 2060));
    using.pack.last = (64, 560);
    fx.watch_as(me, &using, 1000, (true, true), (None, None));
    let mut other = at(5000);
    other.pack.using = Some((64, 2060));
    other.pack.last = (64, 560);
    fx.watch_as(companion, &other, 1200, (true, true), (None, None));
    out.push(shown(&fx));
    out
}
