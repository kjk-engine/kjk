//! The draw or holster key (H) from the player's side. In play, with no
//! screen, conversation or movie up, a tap of the key and a hold of it do
//! different things (`Key`).
//! - With the weapon in hand away, a press of the key draws it into the low
//!   ready at once (`Action::Holster`, `sim::combat::Sheath::Drawn`). A
//!   lightsaber comes out unlit, with no flourish. Holding the key on does
//!   nothing more.
//! - With the weapon out, a tap of the key puts it in the low ready, and
//!   another tap takes it out of the low ready, which lights a lightsaber.
//!   A tap is a press let go within `HOLD_S`. A tap also takes a gun out of
//!   the low ready that it went to by itself (`tapped`).
//! - With the weapon out, holding the key down for `HOLD_S` puts the weapon
//!   away (`Action::Holster`, `sim::combat::Sheath::Holstering`).
//!
//! The low ready (`LowReady`) lasts until the player aims, attacks, blocks
//! or makes a feat attack, until the weapon is put away, or until the next
//! tap. Meanwhile the view holds `sim::holds::LOWERED` in every command of
//! the player's own (`sim_host::CameraAim`). A gun is held low before the
//! body (`cast::gun_aim`). A blade stays in hand unlit: a lightsaber turns
//! off, and an attack lights it at once (`sim::motion::weapon`).
//!
//! Out of a fight, the view also lowers the player's gun by itself once it
//! has been quiet for the time that the Combat option "Automatic low ready"
//! says (`cast::lowers_by_itself`). That low ready is the view's alone and
//! holds no command bit. The view notes when it shows it
//! (`note_lowered_by_itself`), so that a tap raises the gun instead of
//! putting it in the player's own low ready. A tap that raises the weapon
//! starts the option's wait again (`raised_ms`).
//!
//! The console's `ui holster` sends `Action::Holster` as it is.

use std::sync::atomic::{AtomicU64, Ordering};

use bevy::prelude::*;
use sim::action::Action;

use crate::leader_view::{Busy, busy};
use crate::loot::Outgoing;
use crate::sim_host::{CameraAim, OwnSeat, PresentedSnapshot};

/// System set for `holster_view::holster`, running in `PreUpdate` before
/// `sim_host::advance` and `net_join::advance` read `CameraAim.1`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Holstered;

pub struct HolsterViewPlugin;

impl Plugin for HolsterViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LowReady>().add_systems(
            PreUpdate,
            holster
                .in_set(Holstered)
                .after(crate::pad::Sampled)
                .after(crate::hud_api::BarUsed),
        );
    }
}

/// How long the draw or holster key must be held down to put the weapon
/// away (seconds). A press let go sooner is a tap.
pub const HOLD_S: f32 = 0.4;

/// The player's own low ready, and the press of the key under way.
#[derive(Resource, Default, Debug)]
pub struct LowReady {
    /// Whether the weapon in hand is held low.
    pub on: bool,
    /// The controlled body this low-ready state belongs to; switching party
    /// leader resets low-ready state so the new leader isn't forced low.
    owner: Option<sim::SimId>,
    key: Key,
    /// How much longer (seconds) a draw into the low ready may take before
    /// the shown world has the weapon out. Meanwhile the weapon still shows
    /// away, and the low ready is kept for the draw.
    drawing_s: f32,
    /// Controlled actor whose weapon was just raised/activated by tapping the
    /// holster key; consumed by `play_view` in `OdysseyNative` mode to play
    /// the classic weapon flourish (`g#w1`).
    pub flourish: Option<sim::SimId>,
    /// Controlled actor whose weapon was just lowered or holstered; consumed
    /// by `play_view` to smoothly fade out any active flourish clip.
    pub cancel_flourish: Option<sim::SimId>,
}

/// How long (seconds) a draw into the low ready keeps the low ready while
/// the shown world still has the weapon away.
const DRAW_GRACE_S: f32 = 1.0;

/// When (sim ms) the view last showed the player's own gun in the low ready
/// by itself (`cast::lowers_by_itself`), and when a tap of the key last took
/// the player's weapon out of the low ready. `NEVER` means never.
static LOWERED_BY_ITSELF_MS: AtomicU64 = AtomicU64::new(NEVER);
static RAISED_MS: AtomicU64 = AtomicU64::new(NEVER);
const NEVER: u64 = u64::MAX;

/// How near (sim ms) to the shown world's time the view must have shown the
/// gun lowered by itself for a tap to raise it. The view poses the gun on
/// every frame, so an older note is from a gun that is no longer shown so,
/// such as one put away or swapped for a lightsaber.
const FRESH_MS: u64 = 500;

/// Says that the view shows the player's own gun in the low ready by itself
/// at `ms` (sim ms).
pub fn note_lowered_by_itself(ms: u64) {
    LOWERED_BY_ITSELF_MS.store(ms, Ordering::Relaxed);
}

/// Whether the view showed the player's own gun in the low ready by itself
/// within `FRESH_MS` of `now` (sim ms).
fn lowered_by_itself(now: u64) -> bool {
    let at = LOWERED_BY_ITSELF_MS.load(Ordering::Relaxed);
    at != NEVER && now.abs_diff(at) <= FRESH_MS
}

/// When (sim ms) a tap of the key last took the player's weapon out of the
/// low ready, if it ever did. The gun then waits the whole time of the
/// "Automatic low ready" option again before it goes to the low ready by
/// itself (`cast::lowers_by_itself`).
pub fn raised_ms() -> Option<u64> {
    Some(RAISED_MS.load(Ordering::Relaxed)).filter(|&ms| ms != NEVER)
}

/// What a tap of the key with the weapon out does (`Asked::Toggle`): whether
/// the player's low ready is on after it, and whether the tap raised the
/// weapon. A tap takes the weapon out of the low ready when the player put
/// it there (`on`) or when the gun went there by itself (`by_itself`).
/// Otherwise the tap puts the weapon in the player's own low ready.
fn tapped(on: bool, by_itself: bool) -> (bool, bool) {
    if on || by_itself {
        (false, true)
    } else {
        (true, false)
    }
}

/// A press of the draw or holster key under way: how long it has been down
/// (seconds), and whether it has done its work, a draw at the press or a
/// holster once it was held for `HOLD_S`.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Key {
    down_s: Option<f32>,
    done: bool,
}

/// What a frame of the key asks for (`Key::step`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asked {
    /// Put the weapon away (`Action::Holster`).
    Holster,
    /// Draw the weapon into the low ready (`Action::Holster`).
    DrawLow,
    /// Put the weapon in the low ready, or take it out.
    Toggle,
}

impl Key {
    /// A press that is a hold already (a held pad chord's,
    /// `pad::Actions::holster_hold`): with the weapon out, the next step puts
    /// it away, however soon the key is let go. With it away, the press
    /// draws it as any press does.
    fn held_press(&mut self, away: bool) {
        if !away && self.down_s.is_none() {
            *self = Key {
                down_s: Some(HOLD_S),
                done: false,
            };
        }
    }

    /// Steps the key by `dt` seconds. `pressed` is a press this frame,
    /// `down` whether the key is down now, and `away` whether the weapon is
    /// put away now.
    fn step(&mut self, (pressed, down): (bool, bool), away: bool, dt: f32) -> Option<Asked> {
        let mut asked = None;
        if pressed && self.down_s.is_none() {
            self.down_s = Some(0.0);
            self.done = false;
            if away {
                self.done = true;
                asked = Some(Asked::DrawLow);
            }
        }
        let held = self.down_s?;
        if down {
            let held = held + dt;
            self.down_s = Some(held);
            if held >= HOLD_S && !self.done {
                self.done = true;
                asked = Some(Asked::Holster);
            }
        } else {
            if !self.done {
                asked = Some(Asked::Toggle);
            }
            self.down_s = None;
        }
        asked
    }
}

/// The key and the low ready, each frame.
#[allow(clippy::too_many_arguments)]
fn holster(
    actions: Option<Res<crate::pad::Actions>>,
    bar_use: Option<Res<crate::hud_api::BarUse>>,
    mode_caps: Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
    taken: Busy,
    (outgoing, aim, time): (
        Option<ResMut<Outgoing>>,
        Option<ResMut<CameraAim>>,
        Res<Time>,
    ),
    mut low: ResMut<LowReady>,
    (presented, own): (Option<Res<PresentedSnapshot>>, Option<Res<OwnSeat>>),
) {
    if mode_caps
        .as_deref()
        .is_some_and(|caps| caps.has(sim::hooks::ModeCaps::COMBAT_ACTION))
    {
        low.on = false;
        low.drawing_s = 0.0;
        low.key = Key::default();
        LOWERED_BY_ITSELF_MS.store(NEVER, Ordering::Relaxed);
        RAISED_MS.store(NEVER, Ordering::Relaxed);
        if let Some(mut aim) = aim {
            aim.1 &= !sim::holds::LOWERED;
        }
        return;
    }
    let busy = busy(taken);
    // Whether the own character's weapon is away now, as the newest shown
    // world has it. With no character of the player's, it counts as away.
    let body = presented
        .as_ref()
        .zip(own.as_ref())
        .and_then(|(presented, own)| {
            let current = presented.0.current();
            let entity = current.body(own.0)?;
            let away = entity
                .fighter
                .as_ref()
                .is_none_or(|fighter| fighter.weapon_away(current.time_ms));
            let thrown = entity
                .fighter
                .as_ref()
                .is_some_and(|fighter| fighter.saber.thrown.is_some());
            Some((entity.id, away, thrown))
        });
    let owner = body.map(|(id, _, _)| id);
    if owner != low.owner {
        low.owner = owner;
        low.on = false;
        low.drawing_s = 0.0;
        low.key = Key::default();
        low.flourish = None;
        low.cancel_flourish = None;
        LOWERED_BY_ITSELF_MS.store(NEVER, Ordering::Relaxed);
        RAISED_MS.store(NEVER, Ordering::Relaxed);
    }
    let away = body.is_none_or(|(_, away, _)| away);
    let thrown = body.is_some_and(|(_, _, thrown)| thrown);
    // The shown world's time (sim ms).
    let now = presented
        .as_ref()
        .map_or(0, |presented| presented.0.current().time_ms);
    if let Some(actions) = actions.as_deref() {
        use crate::settings::Action as Key;
        // Aiming, an attack, a block, a feat attack, or an action-bar attack
        // ends the low ready. (Throw Lightsaber ends low ready once the sim
        // actually launches it via `fighter.saber.thrown.is_some()`, so a
        // failed throw with insufficient FP or armor restriction never drops
        // `LOWERED` and ignites the saber.)
        let bar_attacks = bar_use.as_deref().is_some_and(|bar| {
            bar.buttons & (sim::buttons::ATTACK | sim::buttons::ALT_ATTACK) != 0
                || bar.holds & (sim::holds::AIM | sim::holds::BLOCK | sim::holds::FEAT) != 0
        });
        let ends = bar_attacks
            || [
                Key::Attack,
                Key::AltAttack,
                Key::Aim,
                Key::Block,
                Key::DuelAltAttack,
                Key::Kata,
            ]
            .into_iter()
            .any(|key| actions.held(key) || actions.pressed(key));
        // A draw into the low ready keeps it while the shown world still
        // has the weapon away, for at most `DRAW_GRACE_S`.
        low.drawing_s = if away {
            (low.drawing_s - time.delta_secs()).max(0.0)
        } else {
            0.0
        };
        // A fight alone does not end the low ready, so a tap of the key right
        // after a shot puts the gun in the low ready. Before, the low ready
        // ended for as long as the sim counted the character as in combat,
        // which is 8 seconds after its last shot or blow, or while it has a
        // target. The tap then put the gun in the low ready for one frame
        // and took it out again. That rule was for the Classic mode, which
        // no longer comes here (`COMBAT_ACTION` above).
        if ends || thrown || (away && low.drawing_s <= 0.0) {
            low.on = false;
        }
        // A screen, a conversation or a movie takes the key for itself:
        // cancel any hold under way so the timer never ticks while busy.
        if busy {
            low.key = self::Key::default();
        } else {
            let keys = (actions.pressed(Key::Holster), actions.held(Key::Holster));
            // A press from a held pad chord is a hold already
            // (`Actions::holster_hold`): with the weapon out, it puts it away
            // this frame. With it away, the press draws it, as any does.
            if actions.holster_hold {
                low.key.held_press(away);
            }
            match low.key.step(keys, away, time.delta_secs()) {
                Some(Asked::Holster) => {
                    info!(target: "weapons", "holster");
                    low.on = false;
                    low.flourish = None;
                    low.cancel_flourish = owner;
                    if let Some(mut outgoing) = outgoing {
                        outgoing.0.push(Action::Holster);
                    }
                }
                Some(Asked::DrawLow) if low.drawing_s <= 0.0 => {
                    info!(target: "weapons", "draw into the low ready");
                    low.on = true;
                    low.drawing_s = DRAW_GRACE_S;
                    low.flourish = None;
                    if let Some(mut outgoing) = outgoing {
                        outgoing.0.push(Action::Holster);
                    }
                }
                Some(Asked::Toggle) if !away => {
                    let (on, raised) = tapped(low.on, lowered_by_itself(now));
                    low.on = on;
                    if raised {
                        // The gun is up from now, so a quick second tap puts it
                        // in the low ready rather than raising it again.
                        RAISED_MS.store(now, Ordering::Relaxed);
                        LOWERED_BY_ITSELF_MS.store(NEVER, Ordering::Relaxed);
                        low.flourish = owner;
                        low.cancel_flourish = None;
                    } else {
                        low.flourish = None;
                        low.cancel_flourish = owner;
                    }
                    info!(target: "weapons", "low ready {}", low.on);
                }
                _ => {}
            }
        }
    }
    // Every own command holds the low ready while it lasts. The play view
    // keeps its own bits in the same place (`play_view`).
    if let Some(mut aim) = aim {
        let lowered = if low.on { sim::holds::LOWERED } else { 0 };
        aim.1 = (aim.1 & !sim::holds::LOWERED) | lowered;
    }
}

/// The probes of the key (`kjk sim probes --only "holster key"`). A tap of
/// the key with the weapon out asks for the low ready, and asks nothing
/// else. A hold of `HOLD_S` asks once to put the weapon away, and its let
/// go asks nothing. With the weapon away, a press asks at once to draw it
/// into the low ready, and holding it on asks nothing more. A tap raises a
/// weapon in the player's low ready or a gun lowered by itself, and puts
/// any other weapon in the low ready (`tapped`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    let dt = 1.0 / 60.0;
    let run = |frames: &[(bool, bool)], away: bool| {
        let mut key = Key::default();
        frames
            .iter()
            .filter_map(|&keys| key.step(keys, away, dt))
            .collect::<Vec<_>>()
    };
    let press = (true, true);
    let down = (false, true);
    let up = (false, false);
    let frames = |held: usize| {
        let mut frames = vec![press];
        frames.extend(std::iter::repeat_n(down, held));
        frames.push(up);
        frames
    };
    let tap = run(&frames(10), false);
    let hold = run(&frames(40), false);
    let draw = run(&frames(10), true);
    let draw_low = run(&frames(40), true);
    // A press let go in the same frame is a tap too.
    let quick = run(&[(true, false)], false);
    // A held chord's press puts the weapon away at once, let go the next
    // frame; with the weapon away it draws.
    let chord = |away: bool| {
        let mut key = Key::default();
        key.held_press(away);
        [press, up]
            .iter()
            .filter_map(|&keys| key.step(keys, away, dt))
            .collect::<Vec<_>>()
    };
    let (chord_out, chord_away) = (chord(false), chord(true));
    // What a tap does with the player's low ready on, with the gun lowered
    // by itself, and with neither: the low ready after it, and whether it
    // raised the weapon.
    let taps = [
        tapped(true, false),
        tapped(false, true),
        tapped(false, false),
    ];
    let keys_ok = tap == [Asked::Toggle]
        && hold == [Asked::Holster]
        && draw == [Asked::DrawLow]
        && draw_low == [Asked::DrawLow]
        && quick == [Asked::Toggle]
        && chord_out == [Asked::Holster]
        && chord_away == [Asked::DrawLow]
        && taps == [(false, true), (false, true), (true, false)];
    let keys = (
        "holster key",
        check(
            keys_ok,
            format!(
                "a tap {tap:?}; a hold of {HOLD_S} s {hold:?}; with the weapon away a tap \
                 {draw:?} and a hold {draw_low:?}; a press let go at once {quick:?}; a tap \
                 in the low ready, lowered by itself and up {taps:?}; a held chord's press with the \
                 weapon out {chord_out:?} and away {chord_away:?}"
            ),
        ),
    );
    vec![keys, ("holster key in a fight", in_a_fight())]
}

/// The key pressed by a player in a fight (`holster` run frame by frame on a
/// character with a lightsaber out). The character counts as in combat the
/// whole time, first by the 8 seconds after a blow and then by a target.
/// - A tap puts the weapon in the low ready, and it stays there for a whole
///   second of frames. The next tap takes it out, and it stays out.
/// - Holding the key puts the weapon away with one `Action::Holster`.
/// - With the weapon away, a press draws it with one `Action::Holster`, and
///   the low ready stays on once the weapon is out.
/// - An attack still ends the low ready.
///
/// The low ready had ended on every frame of a fight, so a tap lasted one
/// frame. A player's lightsaber then neither turned off nor stayed off.
#[cfg(feature = "probes")]
fn in_a_fight() -> Result<String, String> {
    use crate::pad::Actions;
    use crate::settings::Action as Bound;
    use sim::combat::Sheath;

    /// A second of frames.
    const FRAMES: u64 = 60;

    let start = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
        .map_err(|why| format!("{why:?}"))?
        .snapshot();
    let me = start
        .standing(sim::Seat(0))
        .copied()
        .ok_or("no player in the arena")?;
    let foe = sim::SimId(start.entities.iter().map(|e| e.id.0).max().unwrap_or(0) + 1);

    let run = |by_target: bool| -> Result<String, String> {
        let mut app = App::new();
        app.insert_resource(OwnSeat(sim::Seat(0)))
            .insert_resource(CameraAim([0; 3], 0))
            .init_resource::<Outgoing>()
            .init_resource::<LowReady>()
            .init_resource::<Time>()
            .add_systems(Update, holster);
        let mut now = 1000;
        // One frame of play with `bound` pressed or held, and whether the
        // player's command then holds the low ready.
        let mut frame = |bound: Option<(Bound, bool)>, sheath: Sheath| -> bool {
            now += 1000 / FRAMES;
            let mut player = me;
            if let Some(fighter) = player.fighter.as_mut() {
                fighter.sheath = sheath;
                fighter.combat_until = if by_target { 0 } else { now + 8000 };
                fighter.target = by_target.then_some(foe);
            }
            let mut snapshot = start.clone();
            snapshot.time_ms = now;
            if let Some(own) = snapshot.entities.iter_mut().find(|e| e.id == me.id) {
                *own = player;
            }
            let mut actions = Actions::default();
            if let Some((action, pressed)) = bound {
                actions.set_held(action, true);
                if pressed {
                    actions.set_pressed(action);
                }
            }
            app.insert_resource(PresentedSnapshot(sim::Presented::new(snapshot), Vec::new()))
                .insert_resource(actions);
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(std::time::Duration::from_millis(1000 / FRAMES));
            app.update();
            app.world().resource::<CameraAim>().1 & sim::holds::LOWERED != 0
        };
        // `bound` pressed and held for `held` frames, then let go for a
        // second. How many frames of that second had the low ready.
        let mut press = |bound: Bound, held: u64, before: Sheath, after: Sheath| -> u64 {
            for at in 0..held {
                frame(Some((bound, at == 0)), before);
            }
            (0..FRAMES).filter(|_| frame(None, after)).count() as u64
        };
        let (out, away) = (Sheath::Fight, Sheath::Holstered);
        let lowered = press(Bound::Holster, 5, out, out);
        let raised = press(Bound::Holster, 5, out, out);
        let held = press(Bound::Holster, FRAMES, out, away);
        let drawn = press(Bound::Holster, 5, away, Sheath::Drawn);
        let attacked = press(Bound::Attack, 5, Sheath::Drawn, out);
        let sent = &app.world().resource::<Outgoing>().0;
        sim::probe::check(
            (lowered, raised, held, drawn, attacked) == (FRAMES, 0, 0, FRAMES, 0)
                && sent[..] == [Action::Holster, Action::Holster],
            format!(
                "of {FRAMES} frames, the low ready is on for {lowered} after a tap, {raised} \
                 after the next, {held} after a hold, {drawn} after a draw and {attacked} \
                 after an attack; asked {sent:?}"
            ),
        )
    };
    let blow = run(false).map_err(|why| format!("after a blow: {why}"))?;
    let target = run(true).map_err(|why| format!("with a target: {why}"))?;
    Ok(format!("after a blow: {blow}; with a target: {target}"))
}
