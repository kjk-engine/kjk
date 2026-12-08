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
        }
    }

    /// Whether nothing shows.
    #[cfg(feature = "probes")]
    pub(crate) fn none(&self) -> bool {
        *self == Weights::default()
    }

    /// The composite's eight values (`UiComposite::stim`): the tint, the
    /// pulse, the split, the punch; the blur, the contrast, the lift, and
    /// `seconds` into the run (for the noise's motion).
    pub(crate) fn words(&self, seconds: f32) -> [f32; 8] {
        [
            self.tint,
            self.pulse,
            self.aberration,
            self.distortion,
            self.blur,
            self.contrast,
            self.exposure,
            seconds,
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
    }
}

/// The effect's state: whether a run is under way and how far it is, and
/// what the player's snapshot showed last (to see a use land and damage
/// come in).
#[derive(Resource, Debug, Default)]
pub(crate) struct StimFx {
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
    /// The player's hit points and vitality on the last snapshot seen
    /// (hundredths).
    health: Option<i32>,
    /// What started the last run, for `dump`.
    cause: Option<&'static str>,
}

impl StimFx {
    /// Starts the effect from the top.
    pub(crate) fn trigger(&mut self, cause: &'static str) {
        self.run = Some(0.0);
        self.fading = None;
        self.cause = Some(cause);
    }

    /// The design's `InterruptStimEffect()`: breaks off the run under way at
    /// once and fades what shows out over `INTERRUPT_S`. Nothing happens
    /// when no run is under way.
    pub(crate) fn interrupt_stim_effect(&mut self) {
        if let Some(run) = self.run.take() {
            let now = envelope(run / DURATION_S);
            self.fading = Some((now, 0.0));
        }
    }

    /// The weights showing now.
    pub(crate) fn weights(&self) -> Weights {
        if let Some(share) = self.held {
            return envelope(share);
        }
        if let Some((from, seconds)) = self.fading {
            let left = 1.0 - smooth(seconds / INTERRUPT_S);
            return from.scaled(left);
        }
        self.run
            .map_or_else(Weights::default, |run| envelope(run / DURATION_S))
    }

    /// The field of view's kick now (degrees).
    pub(crate) fn fov_kick(&self) -> f32 {
        self.weights().fov
    }

    /// Moves the run on by `seconds`, ending it at its end.
    fn advance(&mut self, seconds: f32) {
        if let Some(run) = self.run.as_mut() {
            *run += seconds;
            if *run >= DURATION_S {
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

    /// A run's command (`ui stim ...`): `go` starts the effect, `interrupt`
    /// breaks it off, `hold T` holds it at `T` of the way through (0 to 1)
    /// for a picture, `free` lets it go. False for anything else.
    pub(crate) fn script(&mut self, words: &[&str]) -> bool {
        match words {
            ["go"] => self.trigger("command"),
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
    /// (`items::impact_ms`). Health lost while it runs breaks it off.
    fn watch(&mut self, fighter: &sim::combat::Fighter, now_ms: u64, on: bool) {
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
            .and_then(|((row, _), _)| use_of(row));
        let health = fighter.hp + fighter.pack.vitality.max(0);
        let hurt = self.health.is_some_and(|was| health < was);
        if hurt {
            self.interrupt_stim_effect();
        }
        match landed {
            Some(Use::Heal { .. } | Use::Squad { .. }) if on => self.trigger("medpac"),
            Some(Use::Stim(_)) if on => self.trigger("stim"),
            _ => {}
        }
        self.using = fighter.pack.using;
        self.lands = sim::combat::items::lands_at(&fighter.pack);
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
    mut fx: ResMut<StimFx>,
    mut composites: Query<&mut UiComposite>,
    (mut facts, dump_due): (ResMut<console::DumpFacts>, Res<console::DumpDue>),
) {
    let on = ui
        .as_deref()
        .is_none_or(|ui| ui::draw::stim_effect(&ui.vm.settings));
    let snapshot = presented.as_deref().map(|presented| presented.0.current());
    let fighter = snapshot.zip(seat.as_deref()).and_then(|(snapshot, seat)| {
        let me = snapshot.standing(seat.0)?;
        Some((me.fighter?, snapshot.time_ms))
    });
    match fighter {
        Some((fighter, now_ms)) => fx.watch(&fighter, now_ms, on),
        None => {
            fx.using = None;
            fx.health = None;
        }
    }
    if !on {
        fx.run = None;
        fx.fading = None;
    }
    let seconds = fx.run.unwrap_or(0.0);
    let weights = fx.weights();
    fx.advance(time.delta_secs());
    let photo_on = photo
        .as_deref()
        .is_some_and(crate::photo_mode::PhotoMode::is_on);
    let words = if photo_on {
        [0.0; 8]
    } else {
        weights.words(seconds)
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
    fx.trigger("probe");
    fx.advance(DURATION_S * 0.3);
    let before = fx.weights();
    fx.interrupt_stim_effect();
    let just_after = fx.weights();
    fx.advance(INTERRUPT_S * 0.5);
    let halfway = fx.weights();
    fx.advance(INTERRUPT_S * 0.6);
    let gone = fx.weights();
    let mut ran = StimFx::default();
    ran.trigger("probe");
    ran.advance(DURATION_S + 0.01);
    let landings = landings();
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
        fx.watch(&fighter, 500, on);
        if broken {
            fighter.pack.using = None;
            fx.watch(&fighter, 600, on);
        }
        fx.watch(&fighter, 700, on);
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
    hurt.watch(&fighter, 500, true);
    hurt.watch(&fighter, 700, true);
    hurt.advance(0.1);
    fighter.hp -= 500;
    hurt.watch(&fighter, 800, true);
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
