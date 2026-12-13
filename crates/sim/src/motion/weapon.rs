//! The weapon step: what a character's weapon does to its movement and
//! what movement does to its weapon.
//!
//! Before the move, the weapon has its say over the command: a saber lock,
//! a back attack, a kick or a stab down holds the body still, a lunge or a
//! kata drives it, and the moves that leap (the jump attacks, the
//! butterflies, the back flip) push and hop it themselves; an attack slows
//! the body (`saber_speed`). After the move comes the weapon step proper:
//! the knockdown's hand state and its get-ups, an attack drawing the weapon
//! and the game putting it away, changes of weapons, and then the blade's
//! own step (`saber.rs`) or the plain step for anything else. The gait asks
//! here which stance and walk a lit blade takes.
//!
//! Hits, blocks, locks and knockdowns are the server's side: they only set
//! state (the saber state's blocked, lock and hand fields) that this step
//! reacts to.

use super::anim::{
    self, Parts, is_flip, is_kata, is_kick, is_knockdown, is_leap, is_special_move, is_spin,
    play_flags,
};
use super::{Anim, Ground, Move, events};
use crate::combat::saber::duel::aim::Turn;
use crate::combat::saber::{
    Block, Blocked, Change, Getup, Hand, Held, Kit, Move as SaberMove, SaberRules, SaberState,
    Style,
};
use crate::combat::{Fighter, Sheath};
use crate::input::{buttons, holds};
use crate::math;
use crate::rng::SimRng;
use crate::world::{BODY, COMBAT_MS};

use Anim::*;
use SaberMove::*;

/// The torso's ready pose with a gun out. A gun held in one hand (any
/// pistol, `Weapon::one_handed`) takes JA's Bryar pistol pose,
/// `TORSO_WEAPONREADY2`. A gun held in both hands takes JA's rifle pose,
/// `TORSO_WEAPONREADY3`.
pub fn gun_ready(one_handed: bool) -> Anim {
    if one_handed {
        TORSO_WEAPONREADY2
    } else {
        TORSO_WEAPONREADY3
    }
}

/// The torso's shot with a gun (`gun_ready`): JA's Bryar pistol shot,
/// `BOTH_ATTACK2`, for a gun held in one hand, and its rifle shot,
/// `BOTH_ATTACK3`, for one held in both.
pub fn gun_shot(one_handed: bool) -> Anim {
    if one_handed {
        BOTH_ATTACK2
    } else {
        BOTH_ATTACK3
    }
}

/// What move_body's weapon step works on: the character's fight (its saber,
/// Force pool, weapon timer and hand), what its sheet gives it, the other
/// characters its moves' checks may meet, and the stream synced rolls draw
/// from.
pub struct Arms<'a> {
    pub fighter: &'a mut Fighter,
    pub kit: &'a Kit,
    /// A player's arms (a few rules differ for players).
    pub player: bool,
    /// A seat's keys act through this body: a player's own character, or
    /// the companion its player leads.
    pub keyed: bool,
    /// Sorted by entity number.
    pub others: &'a [Other],
    /// Whether `entity` (from `others`) is seen as hostile by this actor.
    pub is_hostile: &'a dyn Fn(u32) -> bool,
    pub rng: &'a mut SimRng,
    /// A creature's enemy's eye (units), where its swings from ready aim.
    pub enemy: Option<math::Vec3>,
    /// A conversation has this party member and it fights no one: its blade
    /// goes away and stays away, whatever its 8 s say.
    pub at_rest: bool,
    /// Its player's draw or holster key drew its weapon this step
    /// (`Sheath::Drawn`): a gun is raised as an attack raises one.
    pub drew: bool,
    /// The rules the blades play by (the session's, `world::Rules`).
    pub rules: SaberRules,
    /// Targeted blocks apply to this body (`SaberRules::targeted`): its
    /// perfect block window is longer (`duel::aim::window_ms`), and its
    /// camera turns are kept while it holds block (`track_turn`). The flag
    /// is set for every body, but only a keyed body uses it, because
    /// `duel_block` and `track_turn` act only when `keyed` is set.
    pub targeted: bool,
    /// The body's ID, which the lightsaber move hooks see.
    pub id: crate::snapshot::SimId,
    /// What scales its lightsaber moves (`hooks::MoveSite`).
    pub moves: crate::hooks::MoveSite<'a>,
    /// Optional per-tick motion override produced by `kjk_move_tick` hooks
    /// before `move_body_with_rules` runs (`world::movement`).
    pub motion_out: Option<crate::hooks::MotionOut>,
}

/// Another character, as a saber move's check meets it: its body's entity
/// number in traces and what its legs play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Other {
    pub entity: u32,
    pub legs: Anim,
}

/// Whether a creature's flinch leaves it be: it spins, flips (not a
/// cartwheel or an arial), rolls, lies or gets up, or plays a special.
pub fn shrugs_off_pain(ps: &super::MotionState) -> bool {
    let legs = ps.legs.anim;
    is_spin(legs)
        || anim::is_grapple(legs)
        || is_special_move(ps.torso.anim)
        || (is_knockdown(legs) && ps.legs.timer != 0)
        || anim::is_roll(legs)
        || (is_flip(legs)
            && !matches!(
                legs,
                BOTH_ARIAL_LEFT | BOTH_ARIAL_RIGHT | BOTH_CARTWHEEL_LEFT | BOTH_CARTWHEEL_RIGHT
            ))
}

/// Whether the body turns head over heels as `ps` has it: one of the four
/// rolls while it plays, a flip, or a cartwheel (an arial and the staff's
/// butterfly among them). A view through the body's own eyes stays level
/// while the body turns over round it, so that view draws no body for as
/// long as this holds (`game::first_person`).
pub fn tumbles(ps: &super::MotionState) -> bool {
    let legs = ps.legs.anim;
    anim::roll_playing(ps, legs) || is_flip(legs) || anim::is_cartwheel(legs)
}

/// Whether the gait sets its walk or stand over what the legs play: a
/// saber move that does not spin, the pair's and the staff's spin attacks
/// and the fast kata (only the arms spin), a stance, a landing, or
/// (running) a pain (QUIRKS.md Q-0038, Q-0361).
pub(super) fn gait_overrides(legs: Anim, running: bool) -> bool {
    (anim::is_saber_swing_anim(legs) && !is_spin(legs))
        || matches!(
            legs,
            BOTH_SPINATTACK6
                | BOTH_SPINATTACK7
                | BOTH_A1_SPECIAL
                | BOTH_SABERFAST_STANCE
                | BOTH_SABERSLOW_STANCE
                | BOTH_SABERDESANN_STANCE
                | BOTH_SABERTAVION_STANCE
                | BOTH_SABERDUAL_STANCE
                | BOTH_SABERSTAFF_STANCE
                | BOTH_STAND1
                | BOTH_STAND1TO2
                | BOTH_STAND2
                | BOTH_STAND2TO1
                | BOTH_S1_S6
                | BOTH_S6_S1
                | BOTH_S1_S7
                | BOTH_S7_S1
        )
        || (running && matches!(legs, BOTH_PAIN1 | BOTH_PAIN2 | BOTH_PAIN3))
        || anim::is_landing(legs)
}

/// Whether one of the five moves that fly the body (the pair's jump
/// attack, the staff's two, the butterflies) is still in the air.
fn flying_attack(current: SaberMove) -> bool {
    matches!(
        current,
        JUMPATTACK_DUAL
            | JUMPATTACK_STAFF_LEFT
            | JUMPATTACK_STAFF_RIGHT
            | BUTTERFLY_LEFT
            | BUTTERFLY_RIGHT
    )
}

/// Keeps the weapon in hand out until `COMBAT_MS` after `now`, and takes it
/// out of the holster. An attack does this, and so does a duel mode's held
/// block (`Move::duel_block`), which lights the saber for itself. Without
/// it the game's put-away (`Move::sheathes`) turned the held block's saber
/// off every step and the block lit it again, so its put-away flourish
/// played over and over.
pub(super) fn keep_out(fighter: &mut Fighter, now: u64) {
    fighter.saber.out_until = now + COMBAT_MS;
    if matches!(fighter.sheath, Sheath::Holstered | Sheath::Holstering) {
        fighter.sheath = Sheath::Fight;
    }
}

impl Move<'_, '_> {
    /// The saber state, when the step has arms.
    fn saber(&self) -> Option<&SaberState> {
        self.arms.as_deref().map(|arms| &arms.fighter.saber)
    }

    /// Down or getting up, by the saber state's hand.
    pub(super) fn floored(&self) -> bool {
        self.saber().is_some_and(SaberState::floored)
    }

    /// The legs lie or get up and their timer still runs.
    pub(super) fn floor_anim_held(&self) -> bool {
        is_knockdown(self.ps.legs.anim) && self.ps.legs.timer != 0
    }

    fn still(&mut self) {
        self.cmd.forward = 0;
        self.cmd.right = 0;
        self.cmd.up = 0;
    }

    /// The weapon's say over the keys before the move: whether the view is
    /// held where it is.
    pub(super) fn weapon_keys(&mut self) -> bool {
        let Some(arms) = self.arms.as_deref() else {
            return false;
        };
        let saber = arms.fighter.saber;
        let gripped = arms.fighter.force.gripped_by.is_some();
        let current = saber.current_move;
        let bare = arms.kit.bare;
        let (legs, torso) = (self.ps.legs, self.ps.torso);

        if gripped {
            self.cmd.buttons &= !(buttons::ATTACK | buttons::ALT_ATTACK);
        }

        let mut still = false;
        let mut hold_view = false;
        // A grab: still while it reaches or misses, and held whole, the view
        // too, while a finisher plays (JA holds a grappler's view, bg_pangles.cpp:829).
        let grappled = arms.fighter.grapple.is_some();
        if grappled || matches!(torso.anim, BOTH_KYLE_GRAB | BOTH_KYLE_MISS) {
            still = true;
            hold_view = grappled;
            self.cmd.buttons = 0;
            self.cmd.holds = 0;
        } else if saber.lock_until >= self.time_ms {
            // At or after: a kept quirk against the blade step's strict
            // test (COMMON.md).
            still = true;
            hold_view = true;
        } else if matches!(
            current,
            A_BACK | A_BACK_CR | A_BACKSTAB | A_FLIP_STAB | A_FLIP_SLASH | A_JUMP_T__B_
        ) || matches!(current, DUAL_FB | DUAL_LR)
        {
            still = true;
            let moves = &self.rules.weapons_in_hand.moves;
            let turning = moves.flip_turn[0] < legs.timer && legs.timer < moves.flip_turn[1];
            if matches!(legs.anim, BOTH_JUMPFLIPSTABDOWN | BOTH_JUMPFLIPSLASHDOWN1) && turning {
                self.ps.view[1] += self.seconds * moves.flip_turn_rate;
                hold_view = true;
            }
        } else if matches!(
            legs.anim,
            BOTH_A2_STABBACK1
                | BOTH_ATTACK_BACK
                | BOTH_CROUCHATTACKBACK1
                | BOTH_FORCELEAP2_T__B_
                | BOTH_JUMPFLIPSLASHDOWN1
                | BOTH_JUMPFLIPSTABDOWN
        ) {
            still = true;
        } else if legs.anim == BOTH_ROLL_STAB {
            still = true;
            hold_view = true;
        } else if current.kick() || is_kick(legs.anim) {
            still = true;
            // A bare-handed split kick hops as the squat springs into the
            // split, three quarters of the way to its striking window, so the
            // top of the hop comes as both legs stretch out. A split kick
            // with a weapon stays on the ground, as Jedi Academy's does.
            if legs.anim == BOTH_A7_KICK_RL && bare && self.ps.ground.is_some() {
                let pct = crate::combat::saber::kick::split_pct(
                    self.animator.table,
                    legs.timer,
                    self.rules,
                );
                let start = self.rules.duel.kicks.split_window_pct[0];
                let hop_at = (start * 3 / 4).max(1);
                if pct >= hop_at && pct < start {
                    self.ps.velocity[0] = 0.0;
                    self.ps.velocity[1] = 0.0;
                    self.hop(self.rules.duel.kicks.split_lift);
                    self.ps.ground = None;
                }
            }
        } else if matches!(current, STABDOWN | STABDOWN_DUAL | STABDOWN_STAFF) {
            let moves = &self.rules.weapons_in_hand.moves;
            if legs.timer < moves.stab_down_still {
                still = true;
                hold_view = true;
            } else {
                // Creeping onto the one lying there.
                self.cmd.right = 0;
                self.cmd.up = 0;
                self.cmd.forward = moves.creep;
            }
        } else if matches!(current, PULL_ATTACK_STAB | PULL_ATTACK_SWING) {
            still = true;
        } else if current.kata() || is_kata(torso.anim) || is_kata(legs.anim) {
            self.kata_keys(current);
        }

        match current {
            A_LUNGE => {
                self.cmd.right = 0;
                self.cmd.up = 0;
                self.cmd.forward =
                    if self.ps.legs.timer > self.rules.weapons_in_hand.moves.lunge_drive {
                        127
                    } else {
                        0
                    };
            }
            A_JUMP_T__B_ => {
                if self.ps.ground.is_some() {
                    self.cmd.forward = 0;
                }
                self.cmd.right = 0;
                self.cmd.up = 0;
            }
            _ => {}
        }
        if still {
            self.still();
        }
        hold_view
            || matches!(
                current,
                A_BACK | A_BACK_CR | A_BACKSTAB | A_JUMP_T__B_ | A_LUNGE
            )
    }

    /// A kata's keys: its steps forward (and the staff's roll and hop),
    /// nothing else; the fast kata's alone are left be, its legs walking
    /// while the arms play on (JA single player; QUIRKS.md Q-0361).
    fn kata_keys(&mut self, current: SaberMove) {
        if current == A1_SPECIAL {
            return;
        }
        let moves = &self.rules.weapons_in_hand.moves;
        let t = self.ps.legs.timer;
        let inside = |(low, high): (i32, i32)| low < t && t < high;
        match self.ps.legs.anim {
            BOTH_A7_SOULCAL if current == STAFF_SOULCAL => {
                self.cmd.up = 0;
                self.cmd.right = 0;
                if inside((moves.soulcal_roll[0], moves.soulcal_roll[1])) {
                    self.cmd.up = -127;
                    self.cmd.forward = self.cmd.forward.max(0);
                } else if t >= moves.soulcal_creep {
                    self.cmd.forward = moves.creep;
                } else {
                    self.cmd.forward = 0;
                }
                let hop = moves.soulcal_hop[0] <= t && t < moves.soulcal_hop[1];
                if hop && self.ps.ground.is_some() {
                    self.hop(moves.hop);
                }
            }
            BOTH_A2_SPECIAL => {
                let steps = moves.medium_kata_steps;
                let stepping = inside((steps[0], steps[1])) || inside((steps[2], steps[3]));
                self.cmd.right = 0;
                self.cmd.up = 0;
                self.cmd.forward = if stepping { 127 } else { 0 };
            }
            BOTH_A3_SPECIAL => {
                let step = moves.strong_kata_step;
                self.cmd.right = 0;
                self.cmd.up = 0;
                self.cmd.forward = if inside((step[0], step[1])) { 127 } else { 0 };
            }
            _ => self.still(),
        }
    }

    /// The body springs up at `speed` (units/s) from where it stands.
    fn hop(&mut self, speed: f32) {
        self.ps.velocity[2] = speed;
        self.set_jump_start(self.ps.origin[2]);
        self.ps.events |= events::JUMP;
    }

    /// The moves that drive the body themselves (the flying attacks, the
    /// back flip, the spins) take its keys: whether the view is held.
    pub(super) fn special_move_keys(&mut self) -> bool {
        let Some(arms) = self.arms.as_deref() else {
            return false;
        };
        let current = arms.fighter.saber.current_move;
        let legs = self.ps.legs.anim;
        let t = self.ps.legs.timer;
        let table = self.animator.table;
        let played = |anim: Anim| table.get(anim).length_ms() - t;
        let moves = &self.rules.weapons_in_hand.moves;

        if flying_attack(current) && legs == current.data().anim {
            self.still();
            let grounded = self.ps.ground.is_some();
            if legs == BOTH_JUMPATTACK6 {
                let p = played(BOTH_JUMPATTACK6);
                if t >= moves.jump_attack_push[0] && p >= moves.jump_attack_push[1] {
                    self.cmd.forward = 127;
                }
                let w = moves.dual_hop_windows;
                let window = (t >= w[0] && p >= w[1]) || (t >= w[2] && p >= w[3]);
                let on_someone = matches!(self.ps.ground, Some(Ground::Entity(n)) if n & BODY != 0);
                if window && grounded && !on_someone {
                    self.hop(moves.hop);
                }
            } else {
                match legs {
                    BOTH_BUTTERFLY_LEFT | BOTH_BUTTERFLY_RIGHT => {
                        if t > moves.butterfly_push {
                            self.cmd.right = if legs == BOTH_BUTTERFLY_LEFT {
                                -127
                            } else {
                                127
                            };
                        }
                    }
                    _ => {
                        let pushing = t >= moves.jump_attack_push[0]
                            && played(legs) >= moves.jump_attack_push[1];
                        if pushing {
                            self.cmd.forward = 127;
                        }
                    }
                }
                let hops = moves.butterfly_hops;
                let left = legs == BOTH_BUTTERFLY_LEFT;
                let (from, until) = if left {
                    (hops[0], hops[1])
                } else {
                    (hops[2], hops[3])
                };
                if from <= t && t < until && grounded {
                    self.hop(if left {
                        moves.butterfly_left_hop
                    } else {
                        moves.hop
                    });
                }
            }
            return !grounded;
        }

        match current {
            A_BACKFLIP_ATK if legs == BOTH_JUMPATTACK7 => {
                let springs = t > moves.backflip[0]
                    && played(BOTH_JUMPATTACK7) >= moves.backflip[1]
                    && self.ps.ground.is_some();
                if springs {
                    let (back, _, _) = math::angle_vectors([0.0, self.ps.view[1] + 180.0, 0.0]);
                    self.ps.velocity = math::scale(back, moves.backflip_back);
                    self.hop(moves.backflip_hop);
                }
                self.still();
                false
            }
            // The spins leave the keys be: the legs walk under the spinning
            // arms (JA single player; QUIRKS.md Q-0361).
            _ => false,
        }
    }

    /// The speed the body moves at while its weapon fights.
    pub(super) fn saber_speed(&self, speed: f32) -> f32 {
        let Some(arms) = self.arms.as_deref() else {
            return speed;
        };
        let saber_speed = &self.rules.weapons_in_hand.saber_speed;
        let saber = &arms.fighter.saber;
        let current = saber.current_move;
        let blade = arms.kit.blade(arms.fighter.hand).is_some();
        let backing = self.cmd.forward < 0;
        let factor = match saber.style {
            style if current.attack() && backing => match style {
                Some(Style::Fast | Style::Tavion) => saber_speed.backing_off[0],
                Some(Style::Medium | Style::Dual | Style::Staff) => saber_speed.backing_off[1],
                Some(Style::Strong | Style::Desann) => saber_speed.backing_off[2],
                None => 1.0,
            },
            Some(Style::Strong | Style::Desann) if is_spin(self.ps.legs.anim) => {
                saber_speed.spinning[1]
            }
            _ if is_spin(self.ps.legs.anim) => saber_speed.spinning[0],
            style if blade && current.attack() => match style {
                Some(Style::Medium | Style::Dual | Style::Staff) => saber_speed.attacking[0],
                Some(Style::Strong | Style::Desann) => saber_speed.attacking[1],
                Some(Style::Fast | Style::Tavion) | None => 1.0,
            },
            Some(Style::Strong) if blade && current.transition() => {
                saber_speed.strong_transition[usize::from(backing)]
            }
            _ => 1.0,
        };
        speed * factor
    }

    /// The saber state and whether it is a pair, when the hand holds a lit
    /// blade.
    fn lit(&self) -> Option<(&SaberState, bool)> {
        let arms = self.arms.as_deref()?;
        let hand = arms.fighter.hand;
        let saber = &arms.fighter.saber;
        (arms.kit.blade(hand).is_some() && saber.on)
            .then(|| (saber, arms.kit.forced_style(hand) == Some(Style::Dual)))
    }

    /// The stance a blade stands in: unlit the plain stand, a pair with
    /// both blades on the pair's, else the style's.
    pub(super) fn blade_stance(saber: &SaberState, pair: bool) -> Anim {
        if !saber.on {
            return BOTH_STAND1;
        }
        if pair && !saber.second_off {
            return BOTH_SABERDUAL_STANCE;
        }
        match saber.style {
            Some(style) => style.ready_stance(),
            None => BOTH_STAND2,
        }
    }

    /// The stance a lit blade in hand stands in.
    pub(super) fn saber_stand(&self) -> Option<Anim> {
        self.lit()
            .map(|(saber, pair)| Self::blade_stance(saber, pair))
    }

    /// The walk or run a lit blade in hand takes, by its style.
    pub(super) fn saber_gait(&self, walking: bool, backward: bool) -> Option<Anim> {
        let (saber, _) = self.lit()?;
        let style = saber.style?;
        if backward && !walking {
            return Some(BOTH_RUNBACK2);
        }
        let (run, walk, walk_back) = match style {
            Style::Staff => (BOTH_RUN_STAFF, BOTH_WALK_STAFF, BOTH_WALKBACK_STAFF),
            Style::Dual => (BOTH_RUN_DUAL, BOTH_WALK_DUAL, BOTH_WALKBACK_DUAL),
            Style::Fast | Style::Medium | Style::Strong | Style::Desann | Style::Tavion => {
                (BOTH_RUN2, BOTH_WALK2, BOTH_WALKBACK2)
            }
        };
        Some(match (walking, backward) {
            (false, _) => run,
            (true, false) => walk,
            (true, true) => walk_back,
        })
    }

    /// The staff's spin attack plays.
    pub(super) fn spinning_attack(&self) -> bool {
        self.saber()
            .is_some_and(|saber| saber.current_move == SPINATTACK)
    }

    /// The weapon step after the move. The arms are taken out of the step
    /// state while it runs, and put back at its end.
    pub(super) fn weapon_step(&mut self) {
        let Some(arms) = self.arms.take() else {
            self.torso_follows_legs();
            return;
        };
        self.armed_step(arms);
        self.track_turn(arms);
        self.arms = Some(arms);
    }

    /// The camera turn of targeted blocks (`Turn`). It is kept while
    /// targeted blocks apply to a body the player controls and the player
    /// holds the block button (`holds::BLOCK` in the command as it came), and
    /// cleared otherwise. Whether the body can guard does not matter, so a
    /// parry, a bounce or a stagger with the button down keeps the aim. A
    /// body whose button has just gone down starts with no aim, and so does
    /// a body that the player has just taken over. The change of the
    /// command's angles on the first step of a takeover is no turn, because
    /// the angles before it were another mind's. The turn is read from the
    /// command's angles alone, so a view the game turns by itself
    /// (`MotionState::set_view`) is no turn. The blade does not matter
    /// either. An aim kept while the blade is away or out of the hand changes
    /// nothing, because no guard is held then, and the arcs do not show.
    fn track_turn(&self, arms: &mut Arms) {
        let saber = &mut arms.fighter.saber;
        if !(arms.targeted && arms.keyed) {
            saber.turn = Turn::NONE;
        } else if self.raw.holds & holds::BLOCK == 0 {
            saber.turn = Turn::KEYED;
        } else {
            let counts = saber.turn.keyed;
            if !saber.turn.held {
                saber.turn = Turn::HELD;
            }
            if counts {
                let (from, to) = (self.angles_before, self.raw.angles);
                saber.turn.step(self.time_ms, from, to);
            }
        }
    }

    fn armed_step(&mut self, arms: &mut Arms) {
        let now = self.time_ms;
        // A left hand emptied some other way than a change of hands (its
        // weapon taken off in the equip screen, a script's unequip) gives
        // the fight back to the right hand. Left out, the right hand's gun
        // fired from the empty hand: with no shot played and its timer run
        // down twice a step, both here and by the trigger (issue 356).
        if arms.fighter.hand == 1 && arms.kit.held(1) == Held::Nothing {
            arms.fighter.hand = 0;
        }
        let hand = arms.fighter.hand;
        let held = arms.kit.held(hand);
        let gun = matches!(held, Held::Blaster(_));

        if arms.fighter.force.gripped_by.is_some()
            && arms.kit.blade(hand).is_some_and(|blade| blade.saber)
        {
            arms.fighter.saber.on = false;
        }
        // Held only while the blade's step finds it may be
        // (`saber::duel_block`); never under JA, whose rules may have
        // replaced a duel mode's since.
        let state = &mut arms.fighter.saber.duel;
        state.block_held = false;
        if arms.fighter.force.hand_out(now) || self.hand_state(arms) {
            // The keys still count while the hands are busy: a kick or an
            // aimed block wants a fresh press once they are free.
            // Under JA's rules the duel state is never touched.
            let kick = (arms.rules.duel_kicks() && self.cmd.holds & holds::KICK != 0)
                || (arms.kit.bare
                    && (self.cmd.holds & holds::KICK != 0
                        || self.cmd.buttons & buttons::ALT_ATTACK != 0));
            let attack = self.attack_held();
            arms.fighter.unarmed.kick_held = kick;
            // A charge does not wait out a knockdown or a Force power: the
            // kick it built is dropped, and a new one wants a fresh press.
            arms.fighter.unarmed.kick_charge_ms = 0;
            if arms.rules.duel_kicks() {
                arms.fighter.saber.duel.aimed &= attack;
            }
            return;
        }
        if (arms.rules.duel_kicks() || arms.kit.bare)
            && (self.duel_kick(arms) || self.duel_grab(arms))
        {
            return;
        }

        // An attack draws the weapon and keeps it out. A gun put away is
        // raised first, and so is one its player's key drew this step. A
        // weapon its player drew stays `Sheath::Drawn`. With a gun,
        // [Feat attack] is an attack too.
        let feat = gun && self.cmd.holds & holds::FEAT != 0;
        let attack = feat
            || self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) != 0
            || self.cmd.holds & holds::GRAB != 0
            || self.power_throw(arms);
        if gun && (arms.drew || (attack && arms.fighter.weapon_away(now))) {
            self.animator.play(
                self.ps,
                Parts::UPPER,
                TORSO_RAISEWEAP1,
                play_flags::OVER_ANY,
            );
            crate::combat::pair::raise(arms.fighter, self.rules.weapons_in_hand.change.raise_ms);
            // The gun was down, so a Sniper Shot that was steadying is
            // dropped.
            arms.fighter.shooting.lower();
        }
        if attack {
            keep_out(arms.fighter, now);
        }

        // The game lowers a gun once the fight has been over for a step.
        let until = arms.fighter.combat_until.max(arms.fighter.saber.out_until);
        let lapsed = until > 0 && until <= now && until + self.ms as u64 > now;
        if gun && arms.fighter.sheath == Sheath::Fight && arms.fighter.target.is_none() && lapsed {
            self.lower_gun(arms);
        }

        // Holstering what is not a lit blade is done at once.
        let lit_blade = arms.kit.blade(hand).is_some() && arms.fighter.saber.on;
        if arms.fighter.sheath == Sheath::Holstering && !lit_blade {
            if gun {
                self.lower_gun(arms);
            }
            arms.fighter.sheath = Sheath::Holstered;
        }

        let legs = self.ps.legs.anim;
        if is_leap(legs) || anim::roll_playing(self.ps, legs) || anim::roll_spent(self.ps, legs) {
            arms.fighter.weapon_wait_ms = arms.fighter.weapon_wait_ms.max(self.ps.legs.timer);
        }

        let Some(blade) = arms.kit.blade(hand) else {
            self.plain_step(arms);
            return;
        };
        if !matches!(arms.fighter.saber.current_move, READY | NONE) {
            // No change of weapons mid-move.
            self.cmd.weapon = hand;
        }
        if self.goes_dark(arms, blade.saber) {
            // The blade goes off, and the hilt stays in hand. It counts as
            // the player's draw only on a body a seat's keys act through. On
            // any other body, such as a creature a script put in Stealth
            // Mode, it stays a fight's. A lightsaber its player holds low
            // plays the put-away flourish that the holster key's put-away
            // plays, but stays in hand. In Stealth Mode it goes off with no
            // flourish.
            let flourish = blade.saber && !self.dark(arms);
            arms.fighter.saber.on = false;
            if arms.keyed {
                arms.fighter.sheath = Sheath::Drawn;
            }
            if flourish {
                self.begin_saber_move(arms, PUTAWAY);
                if arms.fighter.saber.current_move == PUTAWAY {
                    arms.fighter.weapon_wait_ms =
                        arms.fighter.weapon_wait_ms.max(self.ps.torso.timer);
                }
            }
        }
        if self.sheathes(arms) {
            self.put_away(arms);
        }
        if self.draws(arms, blade.saber) {
            // The attack that ends Stealth Mode swings at once. So does an
            // attack or a block that ends a player's low ready, so that the
            // swing or the block is not late. A lightsaber its player takes
            // out of the low ready with the key plays its draw flourish as
            // it lights (`light`).
            let pressed = self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) != 0
                || self.cmd.holds & holds::BLOCK != 0;
            let drawn = arms.fighter.sheath == Sheath::Drawn;
            if drawn && (!blade.saber || arms.fighter.covert.stealth || (arms.keyed && pressed)) {
                // A put-away flourish still playing is cut short, as an
                // attack cuts it on an unlit blade (`unlit_step`).
                if pressed {
                    self.cut_put_away(arms);
                }
                self.ignite(arms);
            } else {
                self.light(arms);
            }
        }
        self.saber_step(arms, blade);
    }

    /// The duel modes' kick key (`holds::KICK`, `docs/SABER-RULES.md` 9.2):
    /// on a press, standing free on the ground, a kick the way the keys
    /// point (ahead without one), with any weapon in hand: a lit blade
    /// kicks as its move, anything else plays the kick on the whole body.
    /// A fighter with too little Stamina does not kick (`meter::can_kick`).
    /// Whether it kicked.
    fn duel_kick(&mut self, arms: &mut Arms) -> bool {
        use crate::combat::saber::duel::{meter, standing};
        let held = self.cmd.holds & holds::KICK != 0
            || (arms.kit.bare && self.cmd.buttons & buttons::ALT_ATTACK != 0);
        // Kick just after a punch's hit spins, the punch's round still
        // running.
        let spin = self.spin_combo(arms);
        let airborne = self.ps.ground.is_none();
        let pressed = held && !arms.fighter.unarmed.kick_held;
        arms.fighter.unarmed.kick_held = held;
        // A bare-handed kick on the ground charges while its key is held: a
        // tap throws the quick kick, a hold the heavy one. The spin kick, the
        // split kick and the air kicks start on the press.
        let instant_split = arms.kit.bare
            && !spin
            && !airborne
            && arms.fighter.unarmed.kick_charge_ms == 0
            && pressed
            && self.kick_choice(arms) == SaberMove::KICK_RL;
        let (kick, special, power_ms) = if arms.kit.bare && !spin && !airborne && !instant_split {
            match self.bare_kick_charge(arms, held, pressed) {
                KickCharge::Fire(kick, special, power) => (kick, special, power),
                KickCharge::Held(kicked) => return kicked,
            }
        } else {
            arms.fighter.unarmed.kick_charge_ms = 0;
            let special = arms.kit.bare && (spin || instant_split);
            if !pressed || !self.kick_can_start(arms, special, spin, airborne) {
                return false;
            }
            let kick = if airborne {
                let Some(kick) =
                    self.bare_airborne_kick(side_kick(self.cmd.forward, self.cmd.right))
                else {
                    return false;
                };
                kick
            } else if spin {
                SaberMove::KICK_S
            } else {
                self.kick_choice(arms)
            };
            let full_ms = self.rules.duel.kicks.charge_ms[1];
            (kick, special || kick == SaberMove::KICK_RL, full_ms)
        };

        arms.fighter.unarmed.kick_power_ms = power_ms;
        let wait = arms.fighter.weapon_wait_ms;
        let lit = arms.kit.blade(arms.fighter.hand).is_some() && arms.fighter.saber.on;
        if lit {
            self.begin_saber_move(arms, kick);
            self.slow_kick(kick.data().anim);
            arms.fighter.weapon_wait_ms = self.ps.torso.timer;
        } else {
            let set = play_flags::OVER_ANY | play_flags::HOLD_FULL;
            self.animator
                .play(self.ps, Parts::WHOLE, kick.data().anim, set);
            self.slow_kick(kick.data().anim);
            // After a spin kick out of a punch, the next punch waits for
            // whichever ends later, the kick or the punch's round (which
            // stays below the punch's hit mark, so `strikes` deals no
            // second blow).
            arms.fighter.weapon_wait_ms = self.ps.legs.timer.max(wait);
            // A lit blade's kick loses its Stamina as its move begins
            // (`meter::started`). Any other kick loses it here under Advanced rules.
            if arms.rules.block_points() {
                let cap = standing::cap_with_rules(arms.kit.level, self.rules);
                if arms.kit.bare {
                    meter::bare_kicked_with_rules(arms.fighter, special, cap, self.rules);
                } else {
                    meter::kicked_with_rules(arms.fighter, cap, self.rules);
                }
            }
        }
        if !airborne {
            self.still();
        }
        true
    }

    /// The kick the keys ask for under the Advanced rules: to a side, ahead
    /// or behind. A kick to a side with someone standing on each side is
    /// the split kick, which strikes both, as the dual sabers' sideways
    /// swing turns two-sided (`saber::Move::DUAL_LR`, the same reach).
    fn kick_choice(&self, arms: &Arms) -> SaberMove {
        self.kick_choice_dir(arms, self.cmd.forward, self.cmd.right)
    }

    fn kick_choice_dir(&self, arms: &Arms, forward: i8, right: i8) -> SaberMove {
        use super::saber::Way;
        let specials = &self.rules.saber_moves.specials;
        let side = side_kick(forward, right);
        if !matches!(side, SaberMove::KICK_R | SaberMove::KICK_L) {
            return side;
        }
        let half = [specials.mirror_box; 3];
        let beside = |way| {
            self.someone(arms, way, specials.mirror_reach, half)
                .is_some()
        };
        match beside(Way::Right) && beside(Way::Left) {
            true => SaberMove::KICK_RL,
            false => side,
        }
    }

    /// Whether a kick may start now: on its feet (or in the air with bare
    /// hands), not kicking, locked or down, its weapon timer out (unless it
    /// is the `spin` kick out of a punch), and, under the Advanced rules,
    /// with Stamina enough for it (`meter::can_kick`, or
    /// `meter::can_bare_kick` with a `special` kick's own).
    fn kick_can_start(&self, arms: &Arms, special: bool, spin: bool, airborne: bool) -> bool {
        use crate::combat::saber::duel::meter;
        let saber = &arms.fighter.saber;
        let points = i32::from(saber.duel.points);
        let affordable = !arms.rules.block_points()
            || match arms.kit.bare {
                true => meter::can_bare_kick_with_rules(points, special, self.rules),
                false => meter::can_kick_with_rules(points, self.rules),
            };
        affordable
            && !((arms.fighter.weapon_wait_ms > 0 && !spin)
                || is_kick(self.ps.legs.anim)
                || is_kick(self.ps.torso.anim)
                || saber.lock_until > self.time_ms
                || saber.floored()
                || (airborne && !arms.kit.bare))
    }

    /// A bare-handed kick key on the ground this step (`duel_kick`): a
    /// press begins a charge, holding it charges on (standing still once
    /// past the tap, `duel::kicks::CHARGE_MS`), and letting go, or a full
    /// charge, throws the kick the keys pointed at, the last held direction
    /// when none is held now.
    fn bare_kick_charge(&mut self, arms: &mut Arms, held: bool, pressed: bool) -> KickCharge {
        use crate::combat::saber::duel::meter;
        let [tap_ms, full_ms] = self.rules.duel.kicks.charge_ms;
        let full_ms = full_ms.max(tap_ms.saturating_add(1));
        let charging = arms.fighter.unarmed.kick_charge_ms;
        let step = self.ms.max(1) as u16;
        if charging == 0 {
            if !pressed || !self.kick_can_start(arms, false, false, false) {
                return KickCharge::Held(false);
            }
            arms.fighter.unarmed.kick_dir = kick_dir_code(self.cmd.forward, self.cmd.right);
            arms.fighter.unarmed.kick_charge_ms = step;
            return KickCharge::Held(true);
        }
        if !self.kick_can_start(arms, false, false, false) {
            arms.fighter.unarmed.kick_charge_ms = 0;
            return KickCharge::Held(false);
        }
        let next = charging.saturating_add(step).min(full_ms);
        if held {
            self.drain_charge(arms, charging, next);
        }
        if held && next < full_ms {
            if self.cmd.forward != 0 || self.cmd.right != 0 {
                arms.fighter.unarmed.kick_dir = kick_dir_code(self.cmd.forward, self.cmd.right);
            }
            arms.fighter.unarmed.kick_charge_ms = next;
            if next >= tap_ms {
                self.still();
            }
            return KickCharge::Held(true);
        }
        arms.fighter.unarmed.kick_charge_ms = 0;
        let (forward, right) = match (self.cmd.forward, self.cmd.right) {
            (0, 0) => kick_dir_axes(arms.fighter.unarmed.kick_dir),
            keys => keys,
        };
        let mut kick = self.kick_choice_dir(arms, forward, right);
        // The split kick uses the special kicks' Stamina. A kicker short of
        // it kicks to the side alone.
        let points = i32::from(arms.fighter.saber.duel.points);
        if kick == SaberMove::KICK_RL
            && arms.rules.block_points()
            && !meter::can_bare_kick_with_rules(points, true, self.rules)
        {
            kick = side_kick(0, right);
        }
        let split = kick == SaberMove::KICK_RL;
        let power = match (split, next < tap_ms) {
            (true, _) => full_ms,
            (false, true) => 0,
            (false, false) => next,
        };
        KickCharge::Fire(kick, split, power)
    }

    /// Under the Advanced rules, a held kick's charge from `from` to `to` ms
    /// drains Stamina: `duel::kicks::CHARGE_MAX_USES` over a full charge
    /// past the tap. It never drains the Stamina the kick itself uses
    /// (`duel::kicks::BARE_USES`).
    fn drain_charge(&self, arms: &mut Arms, from: u16, to: u16) {
        use crate::combat::saber::duel::{meter, standing};
        if !arms.rules.block_points() {
            return;
        }
        let kicks = &self.rules.duel.kicks;
        let [tap_ms, full_ms] = kicks.charge_ms;
        let span = i32::from(full_ms.saturating_sub(tap_ms).max(1));
        let drained = |ms: u16| i32::from(ms.saturating_sub(tap_ms)) * kicks.charge_max_uses / span;
        let drain = drained(to) - drained(from);
        let spare = (i32::from(arms.fighter.saber.duel.points) - kicks.bare_uses).max(0);
        if drain > 0 {
            let cap = standing::cap_with_rules(arms.kit.level, self.rules);
            meter::spend(arms.fighter, drain.min(spare), cap);
        }
    }

    /// Whether a kick now is the spin kick out of a punch: the hands
    /// empty, a punch begun (`Fighter::punched_at`), and now between its
    /// blow and `kicks::SPIN_WINDOW_MS` past its end, as its style plays it
    /// (`strikes::punch_timing_of`).
    pub(super) fn spin_combo(&self, arms: &Arms) -> bool {
        let fighter = &*arms.fighter;
        if fighter.punched_at == 0 || arms.kit.blade(fighter.hand).is_some() {
            return false;
        }
        // The punch thrown last: the chain has turned past it.
        let chain = fighter.saber.chain ^ 1;
        let table = self.animator.table;
        let (length, hit) =
            crate::world::strikes::punch_timing_of(fighter.fists, chain, table, self.rules);
        let hit = i64::from(hit);
        let end = i64::from(length) + i64::from(self.rules.duel.kicks.spin_window_ms);
        let since = self.time_ms as i64 - fighter.punched_at as i64;
        (hit..=end).contains(&since)
    }

    /// A kick that plays slower than JA's (`clip_speed`, the split kick) is
    /// held that much longer on the legs and the torso.
    fn slow_kick(&mut self, anim: Anim) {
        let speed = super::anim::clip_speed_with_rules(anim, self.rules);
        if speed < 1.0 {
            for part in [&mut self.ps.legs, &mut self.ps.torso] {
                if part.anim == anim && part.timer > 0 {
                    part.timer = (part.timer as f32 / speed).round() as i32;
                }
            }
        }
    }

    /// The grab under either rule set (`world::grapples`): with bare hands
    /// and the grab held (`holds::GRAB`), standing free on the ground with
    /// the weapon timer out (and under the Advanced rules Stamina enough),
    /// the grab plays on the whole body (`BOTH_KYLE_GRAB`), held
    /// `grab::REACH_LEFT_MS[0]` past its end as JA holds it
    /// (bg_pmove.cpp:11323). Under the Advanced rules the grabber loses
    /// `grab::MISS_USES` Stamina now, and `grab::HOLD_USES` more if it
    /// holds. The world reaches for the victim near its end. Whether it
    /// grabbed.
    fn duel_grab(&mut self, arms: &mut Arms) -> bool {
        use crate::combat::saber::duel::{meter, standing};
        let fighter = &*arms.fighter;
        let saber = &fighter.saber;
        let (legs, torso) = (self.ps.legs.anim, self.ps.torso.anim);
        let free = arms.kit.bare
            && fighter.hand == 0
            && fighter.weapon_wait_ms <= 0
            && fighter.grapple.is_none()
            && !(is_kick(legs) || is_kick(torso) || anim::is_grapple(torso))
            && saber.lock_until <= self.time_ms
            && !saber.floored()
            && self.ps.ground.is_some()
            && (!arms.rules.block_points()
                || meter::can_grab_with_rules(i32::from(saber.duel.points), self.rules));
        if self.cmd.holds & holds::GRAB == 0 || !free {
            return false;
        }
        let set = play_flags::OVER_ANY | play_flags::HOLD_FULL | play_flags::ANEW;
        self.animator
            .play(self.ps, Parts::WHOLE, BOTH_KYLE_GRAB, set);
        if self.ps.torso.anim != BOTH_KYLE_GRAB {
            return false;
        }
        let held = self.rules.duel.grab.reach_left_ms[0];
        self.ps.legs.timer += held;
        self.ps.torso.timer += held;
        self.ps.velocity[0] = 0.0;
        self.ps.velocity[1] = 0.0;
        arms.fighter.weapon_wait_ms = self.ps.torso.timer;
        // The movement key held now picks the finisher if none is held as
        // the grab reaches (`world::grapples::finisher`).
        arms.fighter.grab_pick =
            crate::world::grapples::keyed_finisher(self.cmd.forward, self.cmd.right).unwrap_or(0);
        if arms.rules.block_points() {
            meter::grabbed_with_rules(
                arms.fighter,
                standing::cap_with_rules(arms.kit.level, self.rules),
                self.rules,
            );
        }
        self.still();
        true
    }

    /// The gun goes down: its lowering played and held.
    fn lower_gun(&mut self, arms: &mut Arms) {
        self.animator.play(
            self.ps,
            Parts::UPPER,
            TORSO_DROPWEAP1,
            play_flags::OVER_ANY | play_flags::HOLD_FULL,
        );
        let drop = self.rules.weapons_in_hand.change.drop_ms;
        arms.fighter.weapon_wait_ms = arms.fighter.weapon_wait_ms.max(drop);
    }

    /// Whether the command asks to throw the lightsaber in hand via the
    /// Force power button (`throw::by_power`).
    pub(super) fn power_throw(&self, arms: &Arms) -> bool {
        arms.kit.blade(arms.fighter.hand).is_some_and(|b| b.saber)
            && arms.kit.throw.is_some_and(|known| {
                crate::combat::saber::throw::by_power(&self.cmd) && self.cmd.force == known.row
            })
    }

    /// Whether the blade in hand goes away, a sword or vibroblade to its
    /// sheath, a lightsaber out: KOTOR holds a weapon out only in a fight
    /// and puts it away 8 s after the last blow (`COMBAT_MS`) unless it
    /// fights someone, here also 8 s after its own last attack at no one
    /// (`SaberState::out_until`); its player puts it away at once
    /// (`Sheath::Holstered`), a script may hold a saber lit
    /// (`Sheath::Lit`), and a conversation puts a party member's away
    /// (`Arms::at_rest`). Not while it swings or is asked to, changes
    /// weapons, throws its saber, or is down. [verify] JA has no
    /// sheathing; the unlit state is the one a melee weapon starts in.
    fn sheathes(&self, arms: &Arms) -> bool {
        let fighter = &*arms.fighter;
        let swinging = !matches!(fighter.saber.current_move, READY | NONE)
            || self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) != 0
            || self.power_throw(arms);
        fighter.saber.on
            && fighter.saber.change == Change::None
            && fighter.saber.thrown.is_none()
            && !swinging
            && (arms.at_rest || fighter.weapon_away(self.time_ms))
    }

    /// The blade in hand goes away (`sheathes`): a lightsaber out, the
    /// style's put-away flourish played as the saber turns off, nothing new
    /// until it is done.
    fn put_away(&mut self, arms: &mut Arms) {
        if arms.fighter.sheath == Sheath::Holstering {
            arms.fighter.sheath = Sheath::Holstered;
        }
        arms.fighter.saber.on = false;
        self.begin_saber_move(arms, PUTAWAY);
        if arms.fighter.saber.current_move == PUTAWAY {
            arms.fighter.weapon_wait_ms = arms.fighter.weapon_wait_ms.max(self.ps.torso.timer);
        }
    }

    /// Whether the blade in hand (a lightsaber when `saber`) comes out
    /// without an attack. KOTOR draws weapons as a fight begins, so a
    /// lightsaber in combat or fighting someone (`Sheath::Fight`) comes up
    /// lit before its first swing (an AI closing in under fire turns bolts),
    /// as one in TSL's fake combat does (a scene's staging, a flourish:
    /// `Fighter::fake_until`), unless its player put it away. Any blade its
    /// player drew (`Sheath::Drawn`) comes out at once. Not while it changes
    /// weapons, throws its saber, or is gripped, a lightsaber not while it
    /// is kept unlit in Stealth Mode (`dark`), and no blade while its player
    /// holds it low (`lowered`).
    fn draws(&self, arms: &Arms, saber: bool) -> bool {
        let fighter = &*arms.fighter;
        let wanted = match fighter.sheath {
            Sheath::Fight => saber && (fighter.target.is_some() || fighter.in_combat(self.time_ms)),
            Sheath::Drawn => true,
            Sheath::Holstered | Sheath::Holstering | Sheath::Lit => false,
        };
        !arms.at_rest
            && !(saber && self.dark(arms))
            && !self.lowered(arms)
            && !fighter.saber.on
            && wanted
            && fighter.saber.change == Change::None
            && fighter.saber.thrown.is_none()
            && fighter.force.gripped_by.is_none()
    }

    /// Whether a lightsaber in hand is kept unlit: the fighter is in Stealth
    /// Mode, neither attack button is down this step, and its saber stands
    /// ready or plays its draw or put-away (a weapon taken in hand by a
    /// change of weapons plays the draw). A swing that has begun keeps its
    /// blade lit.
    pub(super) fn dark(&self, arms: &Arms) -> bool {
        arms.fighter.covert.stealth
            && self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) == 0
            && matches!(
                arms.fighter.saber.current_move,
                READY | NONE | DRAW | PUTAWAY
            )
    }

    /// Whether a blade in hand is held low (`holds::LOWERED`, the low
    /// ready): its player asks for it, neither attack button nor the block
    /// is down this step, and the blade stands ready or plays its draw or
    /// put-away. An attack lights it, as in Stealth Mode (`dark`). A
    /// lightsaber goes off into the low ready with the put-away flourish,
    /// and one drawn from away while its player asks for the low ready
    /// comes out unlit, with no flourish.
    fn lowered(&self, arms: &Arms) -> bool {
        self.cmd.holds & holds::LOWERED != 0
            && self.cmd.holds & holds::BLOCK == 0
            && self.cmd.buttons & (buttons::ATTACK | buttons::ALT_ATTACK) == 0
            && matches!(
                arms.fighter.saber.current_move,
                READY | NONE | DRAW | PUTAWAY
            )
    }

    /// Whether a lit blade in hand goes off: a lightsaber (`saber`) as its
    /// fighter is in Stealth Mode (`dark`), and any blade as its player holds
    /// it low (`lowered`). A blade lit for a fight or by its player's draw
    /// goes off. One a script holds lit (`Sheath::Lit`), one thrown, and one
    /// that changes weapons do not.
    fn goes_dark(&self, arms: &Arms, saber: bool) -> bool {
        let state = &arms.fighter.saber;
        state.on
            && matches!(arms.fighter.sheath, Sheath::Fight | Sheath::Drawn)
            && state.change == Change::None
            && state.thrown.is_none()
            && ((saber && self.dark(arms)) || self.lowered(arms))
    }

    /// The knockdown's hand state: lying, getting up, and the weapon raised
    /// once up. Whether the rest of the weapon step is skipped (still down).
    fn hand_state(&mut self, arms: &mut Arms) -> bool {
        let now = self.time_ms;
        let saber = &mut arms.fighter.saber;
        match saber.hand {
            Hand::Knockdown if saber.hand_until >= now => {
                saber.current_move = NONE;
                saber.blocking = Block::No;
                saber.blocked = Blocked::None;
                saber.change = Change::None;
                arms.fighter.weapon_wait_ms = 0;
            }
            Hand::Knockdown if saber.getup == Getup::Down => {
                self.get_up(arms);
                arms.fighter.saber.quicker = false;
            }
            Hand::Knockdown | Hand::Risen if saber.hand_until < now => {
                saber.hand = Hand::Risen;
            }
            _ => {}
        }

        let saber = &mut arms.fighter.saber;
        match saber.hand {
            Hand::None => false,
            Hand::Risen => {
                saber.change = Change::Raising;
                saber.hand = Hand::None;
                arms.fighter.weapon_wait_ms += self.rules.weapons_in_hand.change.raise_ms;
                false
            }
            Hand::Knockdown => {
                // A grapple finisher's victim lies as the finisher left it:
                // knocked into `BOTH_KNOCKDOWN2`, or landed from the third's
                // flight (`world::grapples`).
                let thrown = matches!(self.ps.legs.anim, BOTH_KNOCKDOWN2 | BOTH_PLAYER_PA_3_FLY);
                let anim = match saber.getup {
                    Getup::Down if thrown => self.ps.legs.anim,
                    Getup::Down => BOTH_KNOCKDOWN1,
                    Getup::Plain => BOTH_GETUP1,
                    Getup::Force => BOTH_FORCE_GETUP_B1,
                    Getup::Quick => BOTH_FORCE_GETUP_B3,
                };
                let set = play_flags::OVER_ANY | play_flags::HOLD_FULL;
                self.animator.play(self.ps, Parts::UPPER, anim, set);
                self.ps.torso.timer = 1;
                self.animator.play(self.ps, Parts::LOWER, anim, set);
                self.ps.legs.timer = 1;
                true
            }
        }
    }

    /// Lying past the knockdown: how it gets up, by the keys as they came.
    /// From jump tier 2 the jump's get-up is the acrobatic one (QUIRKS.md
    /// Q-0043).
    fn get_up(&mut self, arms: &mut Arms) {
        let now = self.time_ms;
        let keys = self.raw;
        // Under the Advanced rules a tired player cannot use the Force
        // get-up or the acrobatic get-up (`rules::duel::meters::TIRED`).
        // A tired player can still roll away from the ground.
        let weary = arms.rules.block_points() && arms.keyed && arms.fighter.saber.duel.tired();
        let knockdown = &self.rules.weapons_in_hand.knockdown;
        let saber = &mut arms.fighter.saber;
        let acrobatic = |saber: &mut SaberState, ps: &mut super::MotionState| {
            saber.getup = Getup::Quick;
            saber.hand_until = now + knockdown.force_getup_ms;
            ps.velocity[2] = knockdown.getup_lift;
        };
        if (keys.forward != 0) != (keys.right != 0) {
            let roll = match (keys.forward, keys.right) {
                (f, _) if f > 0 => BOTH_GETUP_BROLL_F,
                (f, _) if f < 0 => BOTH_GETUP_BROLL_B,
                (_, r) if r > 0 => BOTH_GETUP_BROLL_R,
                _ => BOTH_GETUP_BROLL_L,
            };
            self.animator.play(
                self.ps,
                Parts::WHOLE,
                roll,
                play_flags::OVER_ANY | play_flags::HOLD_FULL,
            );
            saber.hand = Hand::None;
        } else if !weary && keys.up != 0 && arms.kit.force_jump > 1 {
            acrobatic(saber, self.ps);
        } else if !weary && keys.up != 0 {
            saber.getup = Getup::Force;
            saber.hand_until = now + knockdown.force_getup_ms;
        } else if now - saber.hand_until > knockdown.lie_ms {
            if saber.quicker {
                acrobatic(saber, self.ps);
            } else {
                saber.getup = Getup::Plain;
                saber.hand_until = now + knockdown.plain_getup_ms;
            }
        }
    }

    /// A weapon that is not a blade (a blaster's cadence is `fire`'s): its
    /// changes of hands, whose timer runs here, and the torso when no change
    /// plays: a blaster's held up ready once its timer
    /// is out, left as it is while the timer runs (a shot plays on); fists'
    /// and a stun baton's following the legs once a punch held on it has
    /// played (`world::strikes`; JA holds its baton ready too, but `Held`
    /// does not tell a baton from fists yet).
    fn plain_step(&mut self, arms: &mut Arms) {
        // A blade taken from the hand some other way than a change of
        // hands (a script's `ActionUnequipItem`, an item given away) leaves
        // nothing lit and no move of its to finish: its put-away flourish
        // ends with it, as `raise_weapon` leaves a hand without a blade.
        let saber = &mut arms.fighter.saber;
        if saber.on || !matches!(saber.current_move, READY | NONE) {
            saber.on = false;
            saber.current_move = NONE;
            saber.blocking = Block::No;
            saber.chain = 0;
        }
        // A gun put away, by its player or the game, is not held up, and its
        // timer runs here (the trigger's runs only for a gun out).
        let ready = match arms.kit.held(arms.fighter.hand) {
            _ if arms.fighter.weapon_away(self.time_ms) => None,
            Held::Blaster(gun) => Some(gun_ready(gun.one_handed)),
            _ => None,
        };
        let changing = arms.fighter.saber.change != Change::None;
        let timed_here = changing || ready.is_none();
        if timed_here {
            if arms.fighter.weapon_wait_ms > 0 {
                arms.fighter.weapon_wait_ms -= self.ms;
            }
            if arms.fighter.shooting.off_ms > 0 {
                arms.fighter.shooting.off_ms = (arms.fighter.shooting.off_ms - self.ms).max(0);
            }
        }
        if arms.fighter.weapon_wait_ms <= 0 || changing {
            self.lower_weapon(arms);
        }
        let change = arms.fighter.saber.change;
        if arms.fighter.weapon_wait_ms > 0 || arms.fighter.shooting.off_ms > 0 {
            if change == Change::None && ready.is_none() {
                self.torso_follows_legs();
            }
            return;
        }
        match (change, ready) {
            (Change::Dropping, _) => self.raise_weapon(arms),
            (Change::Raising, Some(ready)) => {
                arms.fighter.saber.change = Change::None;
                self.ps.begin_torso(ready, self.animator.sent_torso);
            }
            (Change::None, Some(ready)) => {
                self.animator
                    .play(self.ps, Parts::UPPER, ready, play_flags::WHEN_FREE);
            }
            (Change::Raising, None) => {
                arms.fighter.saber.change = Change::None;
                self.torso_follows_legs();
            }
            (Change::None, None) => self.torso_follows_legs(),
        }
    }

    /// A change to the command's weapon starts: the one in hand is lowered.
    /// Not to the hand already held or an empty one, not while a pair of
    /// pistols is out, not twice, and not while an item is used
    /// (`Pack::busy`: it starts once the use is over).
    pub(super) fn lower_weapon(&mut self, arms: &mut Arms) {
        let wanted = self.cmd.weapon;
        let kit = arms.kit;
        let co_wielded = matches!(
            (kit.held(0), kit.held(1)),
            (Held::Blaster(_), Held::Blaster(_))
        ) || (self.rules.weapons.pistol.allow_saber_blaster
            && matches!(
                (kit.held(0), kit.held(1)),
                (Held::Blade(_), Held::Blaster(_))
            ));
        if co_wielded
            || arms.fighter.pack.busy()
            || wanted == arms.fighter.hand
            || kit.held(wanted) == Held::Nothing
            || arms.fighter.saber.change == Change::Dropping
        {
            return;
        }
        arms.fighter.saber.change = Change::Dropping;
        arms.fighter.weapon_wait_ms += self.rules.weapons_in_hand.change.drop_ms;
        self.animator
            .play(self.ps, Parts::UPPER, TORSO_DROPWEAP1, play_flags::OVER_ANY);
    }

    /// The lowered weapon is gone: the wanted one comes up. A blade takes
    /// up its style and is drawn (a lightsaber lights on its first
    /// attack); anything else is raised. A weapon its player drew
    /// (`Sheath::Drawn`) stays drawn, so the new one is in hand.
    pub(super) fn raise_weapon(&mut self, arms: &mut Arms) {
        let wanted = self.cmd.weapon;
        if arms.fighter.sheath != Sheath::Drawn {
            arms.fighter.sheath = Sheath::Fight;
        }
        if arms.kit.held(wanted) != Held::Nothing {
            arms.fighter.hand = wanted;
        }
        let hand = arms.fighter.hand;
        let saber = &mut arms.fighter.saber;
        saber.current_move = NONE;
        saber.blocking = Block::No;
        saber.chain = 0;
        if let Some(blade) = arms.kit.blade(hand) {
            saber.style = arms.kit.style_for(hand, saber.style);
            saber.on = !blade.saber;
            self.begin_saber_move(arms, DRAW);
        } else {
            saber.on = false;
            self.animator.play(
                self.ps,
                Parts::UPPER,
                TORSO_RAISEWEAP1,
                play_flags::OVER_ANY,
            );
        }
        arms.fighter.saber.change = Change::Raising;
        arms.fighter.weapon_wait_ms += self.rules.weapons_in_hand.change.raise_ms;
    }
}

/// What a bare-handed kick key does on a step (`Move::bare_kick_charge`).
enum KickCharge {
    /// Nothing to throw yet: whether the key was taken (`duel_kick`'s
    /// answer), as a charge begun or held on.
    Held(bool),
    /// The kick to throw: its move, whether it is a special kick, and its
    /// charge (ms, 0 for a quick kick).
    Fire(SaberMove, bool, u16),
}

/// The kick the keys `forward` and `right` point at, without the split
/// kick: to a side, behind, or ahead.
fn side_kick(forward: i8, right: i8) -> SaberMove {
    match (forward.signum(), right.signum()) {
        (_, 1) => SaberMove::KICK_R,
        (_, -1) => SaberMove::KICK_L,
        (-1, _) => SaberMove::KICK_B,
        _ => SaberMove::KICK_F,
    }
}

/// Encodes directional movement into a 2-bit kick direction code (`0` F, `1` B, `2` L, `3` R).
fn kick_dir_code(forward: i8, right: i8) -> u8 {
    match (forward.signum(), right.signum()) {
        (_, 1) => 3,
        (_, -1) => 2,
        (-1, _) => 1,
        _ => 0,
    }
}

/// Decodes a 2-bit kick direction code back to `(forward, right)`.
fn kick_dir_axes(code: u8) -> (i8, i8) {
    match code {
        1 => (-1, 0),
        2 => (0, -1),
        3 => (0, 1),
        _ => (0, 0),
    }
}
