//! `--hybrid`: a route played with the built-in Classic KOTOR combat mode,
//! the party's fights alternating between
//! the mod's real time with pause and the action combat, as a player who
//! presses the Switch Combat Mode key between fights.
//!
//! The harness fights as it always does: it aims at a foe and presses
//! attack. While the classic mode is on, this module turns that press into
//! what a classic player does instead. The player clicks the foe, which
//! queues an attack on it (the mod's `queue_push`). The player then keeps
//! the movement keys still until that foe falls, because the mod clears the
//! queue of a leader walked by hand, and the mod's own walk brings the
//! character into reach. A press that aims at no hostile creature is passed
//! on as it is. A locked door or container is not struck with the attack
//! button in the classic mode: the route's bash picks Bash from the target
//! menu instead (`Action::Bash`). When the mod pauses the game by itself (an
//! enemy sighted, a party member down), the player presses the pause key
//! again at once.
//!
//! A click can name a foe the character cannot get to, such as a Sith
//! behind a shut door in the next room, or a spectator in the stands above
//! a pit. The player gives up on that foe when, for `GIVE_UP_MS`, the
//! character has come no closer to it and has made no attack on it, hit or
//! miss. While the character stands within reach of the foe, the player
//! waits `IN_REACH_GIVE_UP_MS` instead. On giving up, the player presses
//! Clear All, which empties the mod's queue and drops the target. The
//! queue holds 4 actions, as KOTOR's does, and ignores a 5th, so a click
//! left behind on such a foe would keep every later click out. The player
//! does not click that foe again for `SHUN_MS`.
//!
//! The mode changes as each fight begins: the first fight of a route is
//! fought in the classic mode, the second in the action combat, and so on.
//! Every fourth fight also switches mode a few seconds after it began, so
//! the live switch in the middle of a fight is played too.

#[cfg(feature = "combat-rtwp")]
use combat_rtwp_types::{ClassicAction, UseConsumable, UsePower};
#[cfg(feature = "combat-rtwp")]
use mod_abi::sim_v7::consumable_kind;
#[cfg(feature = "combat-rtwp")]
use sim::action::Action;
#[cfg(feature = "combat-rtwp")]
use sim::combat::{Outcome, Relation};
#[cfg(feature = "combat-rtwp")]
use sim::module::ObjectKind;
#[cfg(feature = "combat-rtwp")]
use sim::{Command, Seat, buttons};
use sim::{SimId, Snapshot, TickInput};

#[cfg(feature = "combat-rtwp")]
/// How far from the aim line (degrees) a hostile creature counts as the
/// one the harness aims at.
const AIM_DEGREES: f32 = 25.0;
#[cfg(feature = "combat-rtwp")]
/// How near (m) a hostile creature counts as the one the harness aims at,
/// whatever the aim line. The harness fights a foe at arm's length while
/// its walk turns it round a corner.
const NEAR_M: f32 = 3.0;
#[cfg(feature = "combat-rtwp")]
/// How far off (m) a hostile creature may stand and still be clicked.
const CLICK_M: f32 = 45.0;
#[cfg(feature = "combat-rtwp")]
/// How long (ms) after a click on a foe the same foe is clicked again
/// while the harness keeps attacking it: the mod repeats the attack by
/// itself, so a second click is only for a queue something cleared.
const RECLICK_MS: u64 = 6_000;
#[cfg(feature = "combat-rtwp")]
/// How long (ms) a click may go without the character coming closer to its
/// foe or attacking it before the player gives up on that foe. Two of the
/// mod's 3-second rounds.
const GIVE_UP_MS: u64 = 6_000;
#[cfg(feature = "combat-rtwp")]
/// How long (ms) a click may go without the character attacking its foe,
/// while the character stands within `NEAR_M` of it, before the player
/// gives up on that foe. Four of the mod's rounds, so a round taken up by
/// something else (a medpac, a weapon swap, a stagger from a hit) is not
/// mistaken for an attack the character cannot make.
const IN_REACH_GIVE_UP_MS: u64 = 12_000;
#[cfg(feature = "combat-rtwp")]
/// How much closer (m) the character must come to its foe for the walk to
/// count as getting somewhere.
const CLOSER_M: f32 = 0.5;
#[cfg(feature = "combat-rtwp")]
/// How long (ms) the player leaves a foe it gave up on before clicking it
/// again.
const SHUN_MS: u64 = 20_000;
#[cfg(feature = "combat-rtwp")]
/// Every how many fights one switches mode partway through.
const MID_FIGHT_EVERY: u64 = 4;
#[cfg(feature = "combat-rtwp")]
/// How long (ms) into such a fight the mode switches.
const MID_FIGHT_MS: u64 = 4_000;

/// What a hybrid run keeps between steps, and what it counts for the
/// run's facts.
#[cfg_attr(not(feature = "combat-rtwp"), allow(dead_code))]
#[derive(Default)]
pub(super) struct Hybrid {
    /// The mod's index among the profile's sim mods, once found.
    mod_index: Option<u16>,
    /// Whether the party was in combat at the last step.
    in_combat: bool,
    /// Fights begun so far in this run.
    fights: u64,
    /// When the fight under way began (ms), and whether it switched mode
    /// partway through already.
    fight_began: u64,
    switched_mid_fight: bool,
    /// The foe last clicked, and when, while it still stands.
    clicked: Option<(SimId, u64)>,
    /// How the clicked foe's fight is going, for giving up on it.
    #[cfg(feature = "combat-rtwp")]
    progress: Option<Progress>,
    /// The foes the player gave up on, each with the time (ms) until which
    /// the player does not click it.
    shunned: Vec<(SimId, u64)>,
    /// The mode the last order asked for, until the world shows it.
    asked: Option<bool>,
    /// Whether the harness's current step is trying to fight (`Goal::Fight` or
    /// `fight_first`). When false and the harness walks without pressing
    /// attack (e.g. `use_fight_over` in an infinite-spawn room), any held
    /// combat click is released so the character walks on.
    fighting: bool,
    /// Rising-edge trackers for consumable keys stripped under `items.combat`.
    medpac_held: bool,
    lay_mine_held: bool,
    // Counts for the facts.
    fights_classic: u64,
    fights_action: u64,
    mid_fight_switches: u64,
    mode_switches: u64,
    clicks: u64,
    given_up: u64,
    resumes: u64,
    passed_presses: u64,
    idle_presses: u64,
    classic_steps: u64,
    action_steps: u64,
}

/// The clicked foe, the nearest (m) the character has come to it, the
/// foe's HP then, the tick of the character's last attack on it, and when
/// (ms) any of these last changed.
#[cfg(feature = "combat-rtwp")]
#[derive(Clone, Copy)]
struct Progress {
    foe: SimId,
    nearest: f32,
    hp: i32,
    attacked: u64,
    since: u64,
}

impl Hybrid {
    /// The mod's index in `world`, or an error when the profile did not
    /// mount it.
    pub(super) fn check(world: &sim::SimWorld) -> Result<(), String> {
        #[cfg(not(feature = "combat-rtwp"))]
        {
            let _ = world;
            return Err(
                "--hybrid: this build was compiled without the combat-rtwp feature".to_string(),
            );
        }
        #[cfg(feature = "combat-rtwp")]
        mod_index(world).map(|_| ()).ok_or_else(|| {
            "--hybrid: no switchable mode provides KOTOR's HUD (\"ui.kotor_hud\")".to_string()
        })
    }

    /// Tells the hybrid driver whether the harness's current step is trying to
    /// fight (`Goal::Fight` or `fight_first`).
    pub(super) fn set_fighting(&mut self, fighting: bool) {
        self.fighting = fighting;
    }

    /// Before a step: the mode for the fight under way, and seat 0's
    /// command turned into the classic player's clicks while the mode is on.
    #[cfg(not(feature = "combat-rtwp"))]
    pub(super) fn drive(&mut self, _world: &sim::SimWorld, _last: &Snapshot, _input: &mut TickInput) {
    }

    /// Before a step: the mode for the fight under way, and seat 0's
    /// command turned into the classic player's clicks while the mode is on.
    #[cfg(feature = "combat-rtwp")]
    pub(super) fn drive(&mut self, world: &sim::SimWorld, last: &Snapshot, input: &mut TickInput) {
        let Some(index) = self.mod_index.or_else(|| mod_index(world)) else {
            return;
        };
        self.mod_index = Some(index);
        let switchable = world
            .hooks()
            .sim_modes
            .iter()
            .find(|spec| spec.mod_index == index)
            .is_some_and(|spec| spec.switchable);
        let active = is_active(world, last, index);
        if self.asked == Some(active) {
            self.asked = None;
        }
        if active {
            self.classic_steps += 1;
        } else {
            self.action_steps += 1;
        }
        let now = last.time_ms;
        let began = last.in_combat && !self.in_combat;
        self.in_combat = last.in_combat;
        if began {
            self.fights += 1;
            self.fight_began = now;
            self.switched_mid_fight = false;
            self.clicked = None;
            if switchable {
                // Odd fights classic, even fights action.
                let classic = self.fights % 2 == 1;
                if classic {
                    self.fights_classic += 1;
                } else {
                    self.fights_action += 1;
                }
                self.ask(input, index, active, classic);
            } else {
                self.fights_classic += 1;
            }
        } else if switchable
            && last.in_combat
            && !self.switched_mid_fight
            && self.fights.is_multiple_of(MID_FIGHT_EVERY)
            && now >= self.fight_began + MID_FIGHT_MS
        {
            self.switched_mid_fight = true;
            self.mid_fight_switches += 1;
            self.ask(input, index, active, !active);
        }
        if !active {
            self.clicked = None;
            self.medpac_held = false;
            self.lay_mine_held = false;
            return;
        }
        // The mod paused the game by itself: the player resumes it through the engine.
        if last.paused_by.is_some() {
            self.resumes += 1;
            input.act(Seat(0), Action::Resume);
        }
        // While `force.cast` is replaced by the Classic mode, raw `Action::Cast`
        // from `Goal::Cast`/`Goal::Heal` is refused by the engine (`seats.rs`);
        // translate it into the Classic HUD's `use_power` input.
        let casts: Vec<(Seat, u16, u32)> = input
            .actions()
            .iter()
            .filter_map(|(seat, action)| match *action {
                Action::Cast { row, target } => Some((*seat, row, target)),
                _ => None,
            })
            .collect();
        for (seat, row, target) in casts {
            let point = last.get(SimId(target)).map_or([0.0; 3], |e| e.position);
            input.act(
                seat,
                classic_mod_action(
                    index,
                    ClassicAction::UsePower(UsePower {
                        row,
                        target,
                        point,
                        actor: mod_abi::NO_ID,
                    }),
                ),
            );
        }
        let Some(command) = input.get(Seat(0)).copied() else {
            return;
        };
        // The envirosuit and the space suit allow no attack (the player
        // restrict mode), so the player clicks no foe and walks on. A
        // minigame (the Peragus hangar's turret, a swoop race) fires with the
        // attack button itself, and its foes are no one the player clicks.
        if world.script_state().party.restrict || last.minigame.is_some() {
            self.clicked = None;
            self.medpac_held = false;
            self.lay_mine_held = false;
            return;
        }
        // While `items.combat` is replaced by the Classic mode, `MEDPAC` and
        // `LAY_MINE` keys are stripped by the engine (`modes::strip_command`);
        // translate rising edges into the Classic HUD's `use_consumable` input.
        let medpac_now = command.buttons & buttons::MEDPAC != 0;
        if medpac_now && !self.medpac_held {
            input.act(
                Seat(0),
                classic_mod_action(
                    index,
                    ClassicAction::UseConsumable(UseConsumable {
                        kind: consumable_kind::MEDPAC,
                        flags: 0,
                        target: mod_abi::NO_ID,
                        item_id: 0,
                        actor: mod_abi::NO_ID,
                    }),
                ),
            );
        }
        self.medpac_held = medpac_now;
        let lay_mine_now = command.buttons & buttons::LAY_MINE != 0;
        if lay_mine_now && !self.lay_mine_held {
            input.act(
                Seat(0),
                classic_mod_action(
                    index,
                    ClassicAction::UseConsumable(UseConsumable {
                        kind: consumable_kind::MINE,
                        flags: 0,
                        target: mod_abi::NO_ID,
                        item_id: 0,
                        actor: mod_abi::NO_ID,
                    }),
                ),
            );
        }
        self.lay_mine_held = lay_mine_now;
        // When the harness has stopped fighting (e.g. `use_fight_over` in an
        // infinite-spawn room) and is deliberately walking without attacking,
        // drop any held combat click and clear the queue so the player walks on.
        if self.clicked.is_some()
            && !self.fighting
            && command.buttons & buttons::ATTACK == 0
            && (command.forward != 0 || command.right != 0)
        {
            self.clicked = None;
            self.progress = None;
            input.act(
                Seat(0),
                classic_mod_action(
                    index,
                    ClassicAction::QueueClear {
                        actor: mod_abi::NO_ID,
                    },
                ),
            );
            return;
        }
        // A click lets go of the keys until its foe falls, or for one
        // re-click's time when no fight has begun.
        if let Some((foe, at)) = self.clicked
            && (!stands(world, last, foe) || (!last.in_combat && now >= at + RECLICK_MS))
        {
            self.clicked = None;
        }
        // A click that gets nowhere: the player gives up on its foe and
        // presses Clear All.
        self.shunned.retain(|(_, until)| now < *until);
        if let Some((foe, _)) = self.clicked
            && self.stuck(last, foe, now)
        {
            self.clicked = None;
            self.given_up += 1;
            self.shunned.push((foe, now + SHUN_MS));
            input.act(
                Seat(0),
                classic_mod_action(
                    index,
                    ClassicAction::QueueClear {
                        actor: mod_abi::NO_ID,
                    },
                ),
            );
        }
        let mut foe = self.clicked.map(|(foe, _)| foe);
        if command.buttons & buttons::ATTACK != 0 {
            let shunned: Vec<SimId> = self.shunned.iter().map(|(foe, _)| *foe).collect();
            match aimed_foe(world, last, &command, &shunned) {
                Some(aimed) => foe = Some(aimed),
                None if last.in_combat => self.passed_presses += 1,
                None => self.idle_presses += 1,
            }
        }
        let Some(foe) = foe else {
            return;
        };
        let fresh = self
            .clicked
            .is_none_or(|(was, at)| was != foe || now >= at + RECLICK_MS);
        if fresh {
            self.clicked = Some((foe, now));
            self.clicks += 1;
            input.act(Seat(0), classic_mod_action(index, ClassicAction::attack(foe.0)));
        }
        // The click, not the keys, fights the foe. The character stands
        // still, and the mod walks it into reach.
        input.insert(
            Seat(0),
            Command {
                buttons: command.buttons & !buttons::ATTACK,
                forward: 0,
                right: 0,
                up: 0,
                ..command
            },
        );
    }

    /// Whether the click on `foe` has got nowhere. The click gets somewhere
    /// while the character comes `CLOSER_M` closer to its foe, hurts it, or
    /// makes an attack on it that misses or is parried, as the combat log
    /// shows a player. The player gives up after `GIVE_UP_MS` without that,
    /// or after `IN_REACH_GIVE_UP_MS` while the character stands within
    /// `NEAR_M` of its foe.
    #[cfg(feature = "combat-rtwp")]
    fn stuck(&mut self, last: &Snapshot, foe: SimId, now: u64) -> bool {
        let (Some(me), Some(them)) = (last.body(Seat(0)), last.get(foe)) else {
            return false;
        };
        let distance = (them.position[0] - me.position[0]).hypot(them.position[1] - me.position[1]);
        let hp = them.fighter.map_or(0, |fighter| fighter.hp);
        let attacked = them.fighter.map_or(0, |fighter| last_attack(&fighter, me.id));
        match self.progress {
            Some(was)
                if was.foe == foe
                    && distance > was.nearest - CLOSER_M
                    && hp >= was.hp
                    && attacked <= was.attacked =>
            {
                let wait = if distance <= NEAR_M {
                    IN_REACH_GIVE_UP_MS
                } else {
                    GIVE_UP_MS
                };
                now >= was.since + wait
            }
            _ => {
                self.progress = Some(Progress {
                    foe,
                    nearest: distance,
                    hp,
                    attacked,
                    since: now,
                });
                false
            }
        }
    }

    /// Orders the mode on (`classic`) or off, unless it already is or an
    /// order for it is under way.
    #[cfg(feature = "combat-rtwp")]
    fn ask(&mut self, input: &mut TickInput, index: u16, active: bool, classic: bool) {
        if active == classic || self.asked == Some(classic) {
            return;
        }
        self.asked = Some(classic);
        self.mode_switches += 1;
        input.act(
            Seat(0),
            Action::SetModMode {
                mod_index: index,
                active: classic,
            },
        );
    }

    /// What the run did, for `facts.json`'s `hybrid` (summed by `kjk
    /// chain --hybrid`).
    pub(super) fn facts(&self) -> serde_json::Value {
        serde_json::json!({
            "fights": self.fights,
            "fights_classic": self.fights_classic,
            "fights_action": self.fights_action,
            "mid_fight_switches": self.mid_fight_switches,
            "mode_switches": self.mode_switches,
            "classic_clicks": self.clicks,
            "classic_clicks_given_up": self.given_up,
            "classic_resumes": self.resumes,
            "classic_presses_passed": self.passed_presses,
            "classic_presses_idle": self.idle_presses,
            "classic_steps": self.classic_steps,
            "action_steps": self.action_steps,
        })
    }
}

/// The sim mod index of the mode that provides KOTOR's HUD
/// (`ui.kotor_hud`), such as the Classic mode, among `world`'s sim mods.
/// The harness queues that mode's round actions.
pub(super) fn mod_index(world: &sim::SimWorld) -> Option<u16> {
    (world.hooks().sim_modes.iter())
        .find(|spec| spec.caps.contains(sim::hooks::ModeCaps::KOTOR_HUD))
        .map(|spec| spec.mod_index)
}

/// Returns whether the combat mode `index` is active in `world` and `last`,
/// counting non-switchable modes as always active.
pub(super) fn is_active(world: &sim::SimWorld, last: &Snapshot, index: u16) -> bool {
    world
        .hooks()
        .sim_modes
        .iter()
        .find(|spec| spec.mod_index == index)
        .is_some_and(|spec| {
            !spec.switchable
                || session::combat_mode::mode_active(
                    index,
                    &world.hooks().sim_modes,
                    &last.active_sim_modes,
                )
        })
}

#[cfg(feature = "combat-rtwp")]
fn classic_mod_action(mod_index: u16, action: ClassicAction) -> Action {
    let (tag, payload) = action.encode();
    Action::Mod {
        mod_index,
        tag,
        payload,
    }
}

/// The living hostile creatures within `CLICK_M` of seat 0's body, each
/// with its offset from the player (m, east and north).
#[cfg(feature = "combat-rtwp")]
fn foes<'a>(
    world: &'a sim::SimWorld,
    last: &'a Snapshot,
) -> impl Iterator<Item = (SimId, f32, f32)> + 'a {
    let me = last.body(Seat(0));
    last.entities
        .iter()
        .filter(|entity| matches!(entity.kind, sim::Kind::Object(ObjectKind::Creature, _)))
        .filter(|entity| entity.fighter.is_some_and(|fighter| fighter.alive()))
        .filter_map(move |entity| {
            let me = me?;
            let hostile = world.relation(entity.id, me.id) == Some(Relation::Hostile);
            let dx = entity.position[0] - me.position[0];
            let dy = entity.position[1] - me.position[1];
            (hostile && dx.hypot(dy) <= CLICK_M).then_some((entity.id, dx, dy))
        })
}

/// The tick of the last attack `attacker` made on `fighter` that its
/// events still show, 0 for none. A hit, a miss, a parry and a dodge all
/// count. A blow the game refused (a plot creature, a neutral) does not.
#[cfg(feature = "combat-rtwp")]
fn last_attack(fighter: &sim::combat::Fighter, attacker: SimId) -> u64 {
    fighter
        .events
        .iter()
        .flatten()
        .filter(|event| event.by == Some(attacker))
        .filter(|event| !matches!(event.result, Outcome::Refused | Outcome::Visual))
        .map(|event| event.tick)
        .max()
        .unwrap_or(0)
}

/// Whether `foe` still stands as a hostile creature within `CLICK_M`.
#[cfg(feature = "combat-rtwp")]
fn stands(world: &sim::SimWorld, last: &Snapshot, foe: SimId) -> bool {
    foes(world, last).any(|(id, ..)| id == foe)
}

/// The foe seat 0's `command` aims at: the nearest one within
/// `AIM_DEGREES` of the aim line or `NEAR_M` of the player, leaving out the
/// `shunned` ones. The harness presses attack when its own foe is in reach,
/// so a farther foe on the same line (one in the next room) is not it.
#[cfg(feature = "combat-rtwp")]
fn aimed_foe(
    world: &sim::SimWorld,
    last: &Snapshot,
    command: &Command,
    shunned: &[SimId],
) -> Option<SimId> {
    // The way the body looks: the command's angles turned by the body's
    // view offset. A body the player was switched into (Canderous on the
    // Leviathan) has an offset of its own.
    let offset = last
        .body(Seat(0))
        .and_then(|me| last.get(me.id))
        .and_then(|entity| entity.player)
        .map_or([0; 3], |player| player.view_offset);
    let yaw = sim::motion::view_of(command.angles, offset)[1];
    foes(world, last)
        .filter(|(id, ..)| !shunned.contains(id))
        .filter_map(|(id, dx, dy)| {
            let bearing = dy.atan2(dx).to_degrees();
            let off = (bearing - yaw + 540.0).rem_euclid(360.0) - 180.0;
            let distance = dx.hypot(dy);
            (off.abs() <= AIM_DEGREES || distance < NEAR_M).then_some((distance, id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}
