//! Virtual-time co-op sessions (`--coop` 2-seat companions, `--multi-pc` 4-seat
//! party Co-PCs) and turn-taking harness.
//!
//! Runs the authoritative `sim::SimWorld` host through `net::session::Server`
//! and simulated guest `net::session::Client`s over `net::io::SimNet` with
//! `net::netem::Conditions` latency/jitter/packet-loss while seats take turns
//! executing playthrough goals.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use net::handshake::Credentials;
use net::io::SimNet;
use net::link::Config as LinkConfig;
use net::netem::Conditions;
use net::session::client::{REBASE_EVERY_US, RebaseOn};
use net::session::clock::Margins;
use net::session::{
    Client, ClientConfig, ClientEvent, InstallRequest, LevelRequest, Server, ServerConfig,
};
use net::{NetTime, Peer};
use serde_json::json;
use session::portraits::Portraits;
use sim::action::Action;
use sim::combat::{mind, passive::Game as SimGame, sheet::skills};
use sim::creation::Creation;
use sim::levels::Choices;
use sim::math::flat_distance as flat;
use sim::walk::Walker;
use sim::{
    Announcement, Command, Kind, Level, PlayerId, Seat, SimId, Snapshot, SnapshotHash, TickInput,
    TickRate, buttons,
};

use super::here::{Ahead, Here, aiming, braking, exit_ahead, find_any, hostiles, me_for};
use super::{Goal, Target};
use crate::lifecycle::Installer;

/// Default WAN emulation between host and guests under `--coop` / `--multi-pc`.
pub const DEFAULT_NETEM: &str = "delay=50ms,jitter=5ms,loss=2%,burst=3";

/// Number of seats in `--multi-pc` mode (1 host + 3 guests).
pub const MULTI_PC_SEATS: u8 = 4;
/// Maximum seat count handled by the co-op playthrough harness.
pub const MAX_COOP_SEATS: usize = MULTI_PC_SEATS as usize;

/// Guest presentation/input polling cadence (60 Hz).
const GUEST_FRAME_US: u64 = 16_667;
/// Virtual-time timeout for each guest handshake and first snapshot.
const HANDSHAKE_LIMIT_US: u64 = 15_000_000;
/// Virtual-time timeout waiting for guest level installs after a module change.
const INSTALL_LIMIT_US: u64 = 30_000_000;
/// How many times `ensure_party_pcs` sends the guests' `CreateCharacter`
/// orders when a module change in its steps may have dropped them.
const SETUP_TRIES: usize = 3;
/// Virtual-time tail flush before collecting final co-op audit counts.
const FINISH_FLUSH_US: u64 = 500_000;
/// Virtual time the end of a route waits for save copies still on their
/// way. A save made in the route's last step has only just been sent.
const COPIES_LIMIT_US: u64 = 300_000_000;
/// Minimum interval (sim ms) between repeated `Action::Request` answers.
const TALK_REQUEST_COOLDOWN_MS: u64 = 100;
/// Distance (m) past which a non-acting seat follows the active actor.
const HELPER_FOLLOW_START_M: f32 = 5.0;
/// Distance (m) at which a non-acting seat stops following.
const HELPER_FOLLOW_STOP_M: f32 = 3.5;
/// Maximum distance (m) for remote droid target acquisition.
const DROID_SIGHT_M: f32 = 30.0;

/// Deterministic install secret for seat `seat` (`1..=4`).
pub(crate) fn seat_secret(seat: u8) -> u64 {
    u64::from(seat) + 1
}

/// Deterministic `PlayerId` corresponding to `seat_secret(seat)`.
pub(crate) fn seat_player_id(seat: u8) -> PlayerId {
    PlayerId::of_install(seat_secret(seat))
}

/// Whether the player of guest seat `seat` owns a character in `snapshot`'s
/// roster.
fn owns_pc(snapshot: &Snapshot, seat: u8) -> bool {
    let player = seat_player_id(seat);
    snapshot.pc_roster.iter().any(|entry| entry.player == player)
}

/// Deterministic player display name for seat `seat`.
pub(crate) fn seat_player_name(seat: u8) -> String {
    format!("P{}", seat + 1)
}

/// Tracks seat rotation and per-seat goal statistics across a run.
pub(super) struct TurnTracker {
    seats: u8,
    preferred: Seat,
    previous_eligible: Option<Seat>,
    current: Seat,
    pub(super) pinned_leader: Option<Seat>,
    pub(super) seat_goals: [u64; MAX_COOP_SEATS],
    pub(super) turn_switches: u64,
    /// The seats that could not do the goal under way (`hand_over`).
    tried: Vec<Seat>,
    /// The seat that takes the goal over at its next start.
    handed: Option<Seat>,
    /// How many times a seat took over a goal from another one.
    pub(super) handovers: u64,
}

impl TurnTracker {
    pub(super) fn new(seats: u8) -> Self {
        Self {
            seats: seats.clamp(2, MULTI_PC_SEATS),
            // Start preferring Seat(1) so as soon as a guest body is ready, a
            // guest executes the first eligible goal and seats rotate cleanly.
            preferred: Seat(1),
            previous_eligible: None,
            current: Seat(0),
            pinned_leader: None,
            seat_goals: [0; MAX_COOP_SEATS],
            turn_switches: 0,
            tried: Vec::new(),
            handed: None,
            handovers: 0,
        }
    }

    /// Whether `goal` is a spatial/interaction goal suitable for rotating
    /// across seats.
    pub(super) fn is_eligible(goal: &Goal) -> bool {
        matches!(
            goal,
            Goal::To(_)
                | Goal::Use(_)
                | Goal::Fight(_)
                | Goal::Unlock(..)
                | Goal::Bash(_)
                | Goal::Exit(_)
                | Goal::Disarm(..)
                | Goal::Put(..)
                | Goal::Cast(_)
                | Goal::Equip(_)
                | Goal::UseItem(_)
                | Goal::Stealth(_)
                | Goal::Lay
        )
    }

    fn is_pinned_goal(goal: &Goal) -> bool {
        Self::is_eligible(goal) || matches!(goal, Goal::Mine(_) | Goal::Shoot(_) | Goal::Heal(_))
    }

    /// Whether `goal` can leave its seat's body at a new spot. A positional
    /// goal after it (`fight`, `item`, `lay`, `disarm`) stays with that seat.
    /// Healing, casting a power, equipping and using an item happen where the
    /// body stands, so they keep the seat of the walk before them. In the
    /// Korriban tomb's minefield vision, a guest walked beside a mine, the
    /// protagonist healed, and the `disarm` then went to the protagonist, who
    /// stood 6.5 m back and was out of reach.
    fn moves_body(goal: &Goal) -> bool {
        !matches!(goal, Goal::Heal(_) | Goal::Cast(_) | Goal::Equip(_) | Goal::UseItem(_))
    }

    /// The seats in the order they are asked to do a goal. The preferred seat
    /// comes first. The guests after it follow in rotation order, and the
    /// protagonist comes last unless they are the preferred seat.
    pub(super) fn in_turn(&self) -> impl Iterator<Item = Seat> + use<> {
        let guests = self.seats.saturating_sub(1);
        let first = self.preferred.0.saturating_sub(1);
        let protagonist = |here: bool| here.then_some(Seat(0));
        protagonist(self.preferred == Seat(0))
            .into_iter()
            .chain((0..guests).map(move |offset| Seat(1 + (first + offset) % guests)))
            .chain(protagonist(self.preferred != Seat(0)))
    }

    /// Whether `seat` keeps its place during `goal`, which another seat does.
    /// The seat of the last walk does so while a goal that moves no body runs
    /// (`moves_body`), because the goal after it may need that place. In the
    /// Korriban tomb's minefield vision, a guest walked beside a mine and the
    /// protagonist then healed. The guest followed the protagonist 2.4 m back,
    /// and the `disarm` after the heal was out of the guest's reach.
    pub(super) fn keeps_place(&self, seat: Seat, goal: &Goal) -> bool {
        seat != self.current && !Self::moves_body(goal) && self.previous_eligible == Some(seat)
    }

    /// Selects the acting seat at the start of `goal`.
    pub(super) fn begin_goal(
        &mut self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        goal: &Goal,
        host_only: bool,
    ) -> Seat {
        if let Some(next) = self.handed.take() {
            self.current = next;
        } else if let Some(pinned) = self.pinned_leader
            && pinned != Seat(0)
            && Self::is_pinned_goal(goal)
            && seat_standing_raw(world, snapshot, pinned)
        {
            self.current = pinned;
        } else if !host_only && Self::is_eligible(goal) {
            if matches!(
                goal,
                Goal::Fight(_) | Goal::UseItem(_) | Goal::Lay | Goal::Disarm(..) | Goal::Shoot(..)
            )
                && let Some(prev) = self.previous_eligible
                && seat_standing(world, snapshot, prev)
                && seat_can_do(world, snapshot, prev, goal)
            {
                // Keep the seat that just completed the previous spatial goal
                // (`to`/`use`), even across intervening `talk`/`say`/`save`
                // goals and the goals that leave the body where it stands
                // (`moves_body`), so positional actions (`fight`, `item`, `lay`,
                // `disarm`, `shoot`) happen at that spot rather than rotating
                // to a trailing seat behind it.
                self.current = prev;
            } else {
                self.current = seat_for(
                    self.in_turn(),
                    |s| seat_able(world, snapshot, s, goal),
                    |s| way_there(world, snapshot, s, goal) != Some(false),
                );
            }
        } else {
            self.current = Seat(0);
        }

        if Self::is_eligible(goal)
            && let Some(prev) = self.previous_eligible
            && prev != self.current
        {
            self.turn_switches += 1;
        }
        self.current
    }

    /// Keeps `current` valid mid-goal. It falls back to `Seat(0)` if the
    /// acting guest loses its standing body. It also falls back when solo mode
    /// or a TSL formal duel begins during the goal (`seat_standing`), unless
    /// the guest is the pinned leader. On Telos a guest used the sister to ask
    /// for a sparring bout, so the next `fight` stayed with that guest. The
    /// duel began during the fight, the guest's blows did no damage, and the
    /// Exile lost the bout.
    pub(super) fn active_seat(&mut self, world: &sim::SimWorld, snapshot: &Snapshot) -> Seat {
        let standing = if self.pinned_leader == Some(self.current) {
            seat_standing_raw(world, snapshot, self.current)
        } else {
            seat_standing(world, snapshot, self.current)
        };
        if self.current != Seat(0) && !standing {
            self.current = Seat(0);
        }
        self.current
    }

    /// Switches the active seat for the current goal to `seat` if different.
    pub(super) fn switch_to(&mut self, seat: Seat) {
        if self.current != seat {
            self.current = seat;
            self.turn_switches += 1;
        }
    }

    /// The seat that takes over `goal` from the current one, which could not
    /// do it. The seat must be able to do the goal and have a way to it. Four
    /// people play this way too. On Malachor, a guest's walk wedged at the foot
    /// of a rock while another guest stood past it.
    pub(super) fn hand_over(&mut self, world: &sim::SimWorld, snapshot: &Snapshot, goal: &Goal) -> Option<Seat> {
        if self.pinned_leader.is_some() || !Self::is_eligible(goal) {
            return None;
        }
        self.hand_over_to(|seat| {
            seat_able(world, snapshot, seat, goal) && way_there(world, snapshot, seat, goal) == Some(true)
        })
    }

    /// The first seat in turn that `can` do the goal and has not tried it. It
    /// does the goal at its next start. None when no such seat is left, and
    /// the goal is then blocked. Each handover is printed and counted, so a
    /// body that gets stuck still shows in the log.
    pub(super) fn hand_over_to(&mut self, can: impl Fn(Seat) -> bool) -> Option<Seat> {
        self.tried.push(self.current);
        self.handed = self.in_turn().find(|s| !self.tried.contains(s) && can(*s));
        self.handovers += u64::from(self.handed.is_some());
        self.handed
    }

    /// The seat that did the last goal able to move its body (`moves_body`).
    pub(super) fn last_mover(&self) -> Option<Seat> {
        self.previous_eligible
    }

    /// Whether switching the current goal mid-way to `to` is allowed.
    pub(super) fn can_switch(
        &self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        goal: &Goal,
        to: Seat,
    ) -> bool {
        if self.pinned_leader.is_some() || to == self.current || to.0 >= self.seats {
            return false;
        }
        to == Seat(0) || (Self::is_eligible(goal) && seat_able(world, snapshot, to, goal))
    }

    /// Records the finished `goal` and advances `preferred` round-robin across
    /// `0..self.seats`.
    pub(super) fn finish_goal(&mut self, goal: &Goal, met: bool) {
        self.tried.clear();
        if !Self::is_pinned_goal(goal) {
            return;
        }
        let idx = usize::from(self.current.0);
        if idx < self.seat_goals.len() {
            self.seat_goals[idx] += 1;
        }
        if Self::moves_body(goal) {
            self.previous_eligible = Some(self.current);
        }
        if met && self.pinned_leader.is_none() && Self::is_eligible(goal) {
            self.preferred = Seat((self.current.0 + 1) % self.seats);
        }
    }
}

/// The seat that does a goal, from the seats in `turn`. It is the first seat
/// that can do the goal (`able`) and has a way to it (`reaches`). When no seat
/// has a way yet, it is the first seat that can do the goal.
pub(super) fn seat_for(
    turn: impl Iterator<Item = Seat>,
    able: impl Fn(Seat) -> bool,
    reaches: impl Fn(Seat) -> bool,
) -> Seat {
    let able: Vec<Seat> = turn.filter(|&seat| able(seat)).collect();
    let near = able.iter().find(|&&seat| reaches(seat));
    near.or(able.first()).copied().unwrap_or(Seat(0))
}

/// Whether `seat` (`> 0`) currently holds a living, non-switched, non-droid body.
fn seat_standing_raw(world: &sim::SimWorld, snapshot: &Snapshot, seat: Seat) -> bool {
    if seat == Seat(0) {
        return true;
    }
    let party = &world.script_state().party;
    if sim::lent(party).is_some() || snapshot.remote(seat).is_some() {
        return false;
    }
    snapshot
        .body(seat)
        .is_some_and(|e| e.player.is_some() && e.fighter.is_none_or(|f| f.alive()))
}

/// Whether `seat` (`> 0`) currently holds a living body and neither solo mode
/// nor a TSL formal 1v1 duel (`party.forfeit`) restricts acting to Seat 0.
fn seat_standing(world: &sim::SimWorld, snapshot: &Snapshot, seat: Seat) -> bool {
    let party = &world.script_state().party;
    !party.solo && party.forfeit == 0 && seat_standing_raw(world, snapshot, seat)
}

/// Whether `seat` may do `goal` now. The protagonist always may.
fn seat_able(world: &sim::SimWorld, snapshot: &Snapshot, seat: Seat, goal: &Goal) -> bool {
    seat == Seat(0) || (seat_standing(world, snapshot, seat) && seat_can_do(world, snapshot, seat, goal))
}

/// Verifies `seat`'s body satisfies any skill/power/item requirement needed by
/// `goal`, otherwise letting Seat 0 handle it.
pub(super) fn seat_can_do(world: &sim::SimWorld, snapshot: &Snapshot, seat: Seat, goal: &Goal) -> bool {
    let Some(guest) = snapshot.body(seat) else {
        return false;
    };
    let Some(guest_sheet) = guest.sheet else {
        return true;
    };
    let host_sheet = me_for(world, snapshot, Seat(0)).and_then(|e| e.sheet);
    match goal {
        Goal::Unlock(_, spike) => {
            let host_sec = host_sheet.map_or(0, |s| s.skills[skills::SECURITY]);
            guest_sheet.skills[skills::SECURITY] > 0
                && (guest_sheet.skills[skills::SECURITY] >= host_sec || spike.is_some())
        }
        Goal::Use(super::Target::Tag(tag, nth)) => {
            let host_comp = host_sheet.map_or(0, |s| s.skills[skills::COMPUTER_USE]);
            let guest_comp = guest_sheet.skills[skills::COMPUTER_USE];
            if host_comp > guest_comp {
                let level = world.level();
                let empty = BTreeSet::new();
                let here = Here::new(level, snapshot, &empty);
                let is_console = super::here::find(&here, tag, *nth)
                    .and_then(|(index, _)| here.facts(index))
                    .is_some_and(|data| {
                        data.kind == sim::module::ObjectKind::Placeable
                            && !data.conversation.is_empty()
                    });
                if is_console {
                    return false;
                }
            }
            true
        }
        Goal::Disarm(..) => {
            let host_demo = host_sheet.map_or(0, |s| s.skills[skills::DEMOLITIONS]);
            guest_sheet.skills[skills::DEMOLITIONS] > 0
                && guest_sheet.skills[skills::DEMOLITIONS] >= host_demo
        }
        Goal::Lay => guest_sheet.skills[skills::DEMOLITIONS] > 0,
        Goal::Stealth(true) => guest_sheet.skills[skills::STEALTH] > 0,
        Goal::Stealth(false) => guest.fighter.is_some_and(|f| f.covert.stealth),
        Goal::Cast(row) => guest_sheet.powers.has(*row),
        // Keep gear/disguise equips on Seat 0 so companions or guests do not
        // wear away protagonist gear expected by later routes (e.g. disguises,
        // spacesuit, Sith armor, armbands).
        Goal::Equip(_) => false,
        _ => true,
    }
}

/// Whether a way leads from the body of `seat` to what `goal` names. None when
/// the goal names no place, or an object that is not there now.
///
/// In Korriban's Sith Academy, the training room locks its door for the
/// training. The protagonist stood inside it and the next `use` of the room's
/// computer went to a guest outside, who had no way to it.
fn way_there(world: &sim::SimWorld, snapshot: &Snapshot, seat: Seat, goal: &Goal) -> Option<bool> {
    let (Goal::To(target)
    | Goal::Use(target)
    | Goal::Exit(target)
    | Goal::Unlock(target, _)
    | Goal::Bash(target)
    | Goal::Put(_, target)) = goal
    else {
        return None;
    };
    let me = me_for(world, snapshot, seat)?;
    let player = me.player?;
    let refused = BTreeSet::new();
    let here = Here::new(world.level(), snapshot, &refused);
    let at = match target {
        Target::Tag(tag, nth) => {
            let (index, at) = find_any(&here, tag, *nth, &player)?;
            Here::use_point(me.position, at, here.facts(index).as_deref())
        }
        Target::Place([x, y]) => [*x, *y, me.position[2]],
        Target::Holding(_) => return None,
    };
    let from = sim::walk::back_on(here.level, player.origin).unwrap_or(player.origin);
    Some(here.leads(from, here.approach(&player, at).goal))
}

/// The routines a trigger's enter script calls to check who stepped in. The
/// game's scripts see only the protagonist as the player, so such a script
/// does nothing for a guest's character.
const LEADER_CHECKS: [&str; 4] = ["GetPartyLeader", "GetFirstPC", "GetIsPC", "GetPartyMemberByIndex"];

/// The triggers that hold body `body` but not the party leader's body
/// `leader`, whose enter script calls one of `LEADER_CHECKS`. Exits and traps
/// are left out. At Citadel Station's Czerka office, `tr_killers` starts the
/// escaped criminals' scene only for the party leader. A guest who walked
/// through it to talk to Jana Lorso left the scene for later, and it started
/// during B-4D4's mission instead.
pub(super) fn leader_gates(
    world: &sim::SimWorld,
    here: &Here,
    snapshot: &Snapshot,
    body: u32,
    leader: u32,
) -> BTreeSet<u32> {
    let Some(library) = world.level().scripts() else {
        return BTreeSet::new();
    };
    world
        .script_state()
        .occupants
        .iter()
        .filter(|(_, inside)| inside.contains(&body) && !inside.contains(&leader))
        .filter(|(trigger, _)| {
            snapshot
                .get(SimId(**trigger))
                .filter(|e| matches!(e.kind, Kind::Object(sim::module::ObjectKind::Trigger, _)))
                .and_then(|e| here.facts_of(e))
                .is_some_and(|data| {
                    data.exit().is_none()
                        && data.trap.is_none()
                        && data.scripts.iter().any(|(hook, script)| {
                            hook.eq_ignore_ascii_case("ScriptOnEnter")
                                && !script.is_empty()
                                && library.may_call(script, &LEADER_CHECKS)
                        })
                })
        })
        .map(|(trigger, _)| *trigger)
        .collect()
}

/// Equips an unarmed Guest Co-PC with a spare non-plot lightsaber from party
/// inventory once mirrored lightsabers have been unlocked (`pc_saber_mirrored`),
/// leaving at least one spare in inventory if Seat 0 is not holding a weapon.
pub(super) fn guest_equip_due(
    world: &sim::SimWorld,
    snapshot: &Snapshot,
    seat: Seat,
    claimed: &BTreeSet<u32>,
) -> Option<Action> {
    if snapshot.in_combat || snapshot.lost.is_some() {
        return None;
    }
    let state = world.script_state();
    if !state.pc_saber_mirrored {
        return None;
    }
    let guest = snapshot.body(seat)?;
    let sheet = guest.sheet?;
    let hand = sim::inventory::slots::RIGHT_WEAPON;
    if state
        .items
        .held_by(guest.id.0)
        .any(|(_, item)| item.slot == Some(hand))
    {
        return None;
    }
    let catalog = world.level().scripts()?.items();
    let host_armed = snapshot.own(Seat(0)).is_some_and(|host| {
        state
            .items
            .held_by(host.id.0)
            .any(|(_, item)| item.slot == Some(hand))
    });
    let mut sabers = state
        .items
        .held_by(sim::inventory::PARTY)
        .filter(|(id, item)| item.slot.is_none() && !claimed.contains(id))
        .filter_map(|(id, item)| {
            let facts = state.item_facts(catalog, &item.template)?;
            let weapon = facts.weapon?;
            if facts.plot || !matches!(weapon.delivery, sim::combat::sheet::Delivery::Saber(_)) {
                return None;
            }
            if facts.slots & (1 << hand) == 0 {
                return None;
            }
            if !sim::combat::passive::may_equip(&sheet.feats, &facts.needs)
                || !super::gear::feat_limits_met(&sheet.feats, &facts.limits)
            {
                return None;
            }
            Some(id)
        });
    let first = sabers.next()?;
    if !host_armed && sabers.next().is_none() {
        return None;
    }
    Some(Action::Equip {
        item: first,
        slot: hand,
    })
}

/// Selects a class and auto-level choices for `seat`'s driven body (companion
/// or Guest Co-PC) if party XP permits.
pub(super) fn guest_level_due(
    world: &sim::SimWorld,
    snapshot: &Snapshot,
    seat: Seat,
) -> Option<sim::levels::Choices> {
    let guest = snapshot.body(seat)?;
    let library = world.level().scripts()?;
    let state = world.script_state();
    let xp = state.xp(sim::inventory::PARTY);

    // Guest Co-PCs (`Kind::Avatar(slot)`) are not placed module objects, so
    // read their sheet and career directly from snapshot/state.
    let (sheet, career) = match guest.kind {
        Kind::Avatar(_) => {
            let sheet = guest.sheet?;
            if !library.classes().may_level(sheet.level, xp) {
                return None;
            }
            let career = state.careers.get(&guest.id.0)?.clone();
            (sheet, career)
        }
        _ => {
            let instances = sim::Instances::in_snapshot(world.level(), snapshot);
            let data = instances.of_entity(guest)?;
            let sheet = guest.sheet.or(data.sheet)?;
            if !library.classes().may_level(sheet.level, xp) {
                return None;
            }
            let career = match state.careers.get(&guest.id.0) {
                Some(career) => career.clone(),
                None if data.classes.is_empty() => return None,
                None => sim::levels::untaken(&data.classes, sheet.level, 0),
            };
            (sheet, career)
        }
    };
    let &(class, _) = career.last()?;
    let banked = state.unspent.get(&guest.id.0).copied().unwrap_or(0);
    library.classes().auto(&sheet, &career, class, banked)
}

/// Selects a valid Jedi/Prestige multiclass pick for a Guest Co-PC in `seat`
/// when `PcEntry::pending_tier > 0`.
pub(super) fn guest_multiclass_due(
    world: &sim::SimWorld,
    snapshot: &Snapshot,
    seat: Seat,
) -> Option<(SimId, u8)> {
    let entry = snapshot.pc_of_seat(seat)?;
    if entry.pending_tier == 0 {
        return None;
    }
    let body = snapshot.body(seat)?;
    let library = world.level().scripts()?;
    let classes = library.classes();
    let career = world.script_state().careers.get(&body.id.0)?;
    let taken: Vec<u8> = career.iter().map(|&(row, _)| row).collect();
    // Pick the first valid second class from any class already in the career
    // that this character hasn't taken yet, preferring variety by slot.
    let mut candidates = Vec::new();
    for &first in &taken {
        for second in classes.second_classes(first) {
            if !taken.contains(&second) && !candidates.contains(&second) {
                candidates.push(second);
            }
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let pick = candidates[usize::from(entry.slot.saturating_sub(1)) % candidates.len()];
    Some((body.id, pick))
}

/// Builds a valid level-1 `Creation` for guest slot `slot` (`1..=3`) using the
/// active game's `classes.2da` and `portraits.2da`.
fn make_guest_creation(
    world: &sim::SimWorld,
    installer: &Installer,
    slot: u8,
) -> Result<Creation, String> {
    let library = world
        .level()
        .scripts()
        .ok_or("multi-pc: level has no scripts/classes")?;
    let classes = library.classes();
    let is_tsl = world.level().game() == SimGame::Tsl;

    // Distinct classes and sexes across Seats 1, 2, 3:
    // K1:  slot 1 = Soldier (0, M), slot 2 = Scout (1, F), slot 3 = Scoundrel (2, M)
    // TSL: slot 1 = Guardian (3, M), slot 2 = Sentinel (5, F), slot 3 = Consular (4, M)
    let (class_row, female, name) = match (is_tsl, slot) {
        (false, 1) => (0u8, false, "Vex Korr"),
        (false, 2) => (1u8, true, "Lyra Sol"),
        (false, _) => (2u8, false, "Dax Fenn"),
        (true, 1) => (3u8, false, "Kael Ordo"),
        (true, 2) => (5u8, true, "Mirael Shan"),
        (true, _) => (4u8, false, "Toren Voss"),
    };
    let class = if classes.may_start(class_row) {
        class_row
    } else {
        (0..classes.classes.len() as u8)
            .find(|&r| classes.may_start(r))
            .ok_or("multi-pc: no starting class in classes.2da")?
    };

    let portraits_table = installer
        .base_resolver()?
        .two_da("portraits")
        .ok_or("multi-pc: portraits.2da not read")?;
    let portraits = Portraits::of(&portraits_table);
    let offer = portraits
        .of_gender(female)
        .nth(usize::from(slot))
        .or_else(|| portraits.of_gender(female).next())
        .or_else(|| portraits.all().first())
        .ok_or("multi-pc: no playable portrait in portraits.2da")?;

    let persona = portraits
        .persona(sim::PcSlot(slot), &offer.texture, class, name)
        .ok_or("multi-pc: could not build persona from portrait")?;
    let abilities = classes
        .classes
        .get(usize::from(class))
        .map_or([12, 12, 12, 12, 12, 12], |c| c.recommended);
    let choices = Choices {
        class,
        ..Choices::default()
    };
    Ok(Creation {
        persona,
        abilities,
        choices,
    })
}

/// Tracks per-ready-check and per-talk-request state for host/guest sync.
#[derive(Default)]
pub(super) struct SyncState {
    ready_ms: [Option<u64>; MAX_COOP_SEATS],
    last_request_ms: BTreeMap<u32, u64>,
    talk_requests_sent: BTreeSet<u32>,
}

/// Computes a non-acting seat's helper movement / combat command when not
/// in dialogue or a minigame.
pub(super) fn helper_command(
    world: &sim::SimWorld,
    here: &Here,
    snapshot: &Snapshot,
    goal: &Goal,
    (actor, helper): (Seat, Seat),
    walker: &mut Option<Walker>,
    target_spot: Option<[f32; 3]>,
) -> Command {
    if snapshot.minigame.is_some() {
        *walker = None;
        return Command::default();
    }
    if helper != Seat(0)
        && let Some(remote) = snapshot.remote(helper)
    {
        *walker = None;
        return remote_droid_command(snapshot, remote.at);
    }
    let Some(me) = me_for(world, snapshot, helper) else {
        *walker = None;
        return Command::default();
    };
    let Some(player) = me.player else {
        *walker = None;
        return Command::default();
    };
    let in_talk = snapshot.talk_for(helper).is_some() || snapshot.talk.party().is_some();
    if in_talk
        || (helper != Seat(0) && world.script_state().party.forfeit != 0)
        || matches!(goal, Goal::Disarm(..) | Goal::Shoot(..))
    {
        *walker = None;
        return mind::looking(&player, player.view[0], player.view[1]);
    }
    let story_trigger_at = |point: [f32; 2]| {
        let level = here.level;
        here.objects().iter().any(|(_, data)| {
            data.kind == sim::module::ObjectKind::Trigger
                && data.exit().is_none()
                && data.trap.is_none()
                && data
                    .scripts
                    .iter()
                    .any(|(h, s)| h.eq_ignore_ascii_case("ScriptOnEnter") && !s.is_empty())
                && !level.in_trigger(data, me.position)
                && level.in_trigger(data, [point[0], point[1], me.position[2]])
        })
    };
    let apply_exit_brake = |mut cmd: Command| {
        if let Some(ahead) =
            exit_ahead(here, me.position, player.velocity, player.view[1], &cmd, None)
        {
            (cmd.forward, cmd.right) = match ahead {
                Ahead::Command { slides: false } => (0, 0),
                Ahead::Command { slides: true } | Ahead::Slides => {
                    braking(player.velocity, player.view[1])
                }
            };
        }
        // Never let a non-acting helper step ahead into a story `ScriptOnEnter`
        // trigger before the acting seat reaches it (e.g. Onderon Palace throne
        // room triggers `tr_royal_battle` / `tr_kavar_enter`).
        let (f, r) = (f32::from(cmd.forward), f32::from(cmd.right));
        if f != 0.0 || r != 0.0 {
            let (s, c) = player.view[1].to_radians().sin_cos();
            let way = [f * c + r * s, f * s - r * c];
            let len = way[0].hypot(way[1]);
            if len > 0.0 {
                let dir = [way[0] / len, way[1] / len];
                if [0.6_f32, 1.4].iter().any(|&step| {
                    story_trigger_at([me.position[0] + dir[0] * step, me.position[1] + dir[1] * step])
                }) {
                    (cmd.forward, cmd.right) = (0, 0);
                }
            }
        }
        cmd
    };
    let now = snapshot.time_ms;
    // Assist in active combat near the acting seat (except while stealth is
    // requested or active). Leashing helpers around the acting seat prevents
    // helpers from chaining aggro down corridors into future rooms/triggers or
    // chasing infinite-spawn waves backwards.
    let actor_pos = me_for(world, snapshot, actor).map(|e| e.position);
    let leader_stealth = me_for(world, snapshot, actor)
        .and_then(|e| e.fighter)
        .is_some_and(|f| f.covert.stealth);
    let leashed = actor_pos.is_some_and(|ap| flat(me.position, ap) > 12.0);
    if snapshot.in_combat
        && !matches!(goal, Goal::Stealth(true))
        && !leader_stealth
        && !leashed
    {
        let (search_origin, search_radius) = (actor_pos.unwrap_or(me.position), 10.0);
        let foes = hostiles(here, world, search_origin, search_radius);
        if let Some((foe_id, foe_at)) = foes.first().copied() {
            let range = if me.sheet.is_some_and(|s| s.main_weapon().delivery.ranged()) {
                22.0
            } else {
                2.0
            };
            let dist = flat(foe_at, me.position);
            if dist <= range && here.sees(&player, foe_id) {
                *walker = None;
                let chest = [foe_at[0], foe_at[1], foe_at[2] + 1.0];
                return apply_exit_brake(Command {
                    buttons: buttons::ATTACK,
                    ..aiming(&player, me, chest)
                });
            }
            let w = (!world.script_state().party.solo).then(|| {
                walker
                    .take()
                    .filter(|w| flat(w.goal.map(|v| v * collision::UNIT), foe_at) < 3.5)
                    .unwrap_or_else(|| here.approach(&player, foe_at))
            });
            if let Some(mut w) = w
                && here.leads(player.origin, w.goal)
            {
                let cmd = here.step(&mut w, &player, now);
                *walker = Some(w);
                return apply_exit_brake(cmd);
            }
        }
    }
    // Otherwise stay within support distance of the active seat when not solo.
    if !world.script_state().party.solo
        && let Some(actor_body) = me_for(world, snapshot, actor)
    {
        let follow_at = target_spot
            .filter(|_| actor_body.position == me.position)
            .unwrap_or(actor_body.position);
        let dist = flat(me.position, follow_at);
        if dist > HELPER_FOLLOW_START_M
            || (walker.is_some() && dist > HELPER_FOLLOW_STOP_M)
        {
            let mut w = walker
                .take()
                .filter(|w| flat(w.goal.map(|v| v * collision::UNIT), follow_at) < 3.0)
                .unwrap_or_else(|| here.approach(&player, follow_at));
            if here.leads(player.origin, w.goal) {
                let cmd = here.step(&mut w, &player, now);
                *walker = Some(w);
                return apply_exit_brake(cmd);
            }
        }
    }
    *walker = None;
    apply_exit_brake(mind::looking(&player, player.view[0], player.view[1]))
}

fn remote_droid_command(snapshot: &Snapshot, from: [f32; 3]) -> Command {
    let away = |at: [f32; 3]| sim::math::length(sim::math::sub(at, from));
    let angles = snapshot
        .entities
        .iter()
        .filter(|e| e.fighter.is_some_and(|f| f.alive()))
        .filter(|e| !snapshot.in_party(e))
        .map(|e| [e.position[0], e.position[1], e.position[2] + 1.0])
        .filter(|at| away(*at) <= DROID_SIGHT_M)
        .min_by(|a, b| away(*a).total_cmp(&away(*b)))
        .map_or([0; 3], |chest| {
            let (pitch, yaw) = mind::aim(from, chest);
            sim::moves::view_angles(pitch, yaw)
        });
    let attack = if snapshot.in_combat {
        buttons::ATTACK | buttons::ALT_ATTACK | buttons::MEDPAC
    } else {
        0
    };
    Command {
        angles,
        buttons: attack,
        ..Command::default()
    }
}

/// One simulated guest client in `CoopSession`.
struct GuestPeer {
    seat: Seat,
    peer: Peer,
    client: Client,
    last_cmd: Command,
    ended: Option<String>,
    save_copies_received: u64,
}

/// Sans-IO host (`Server`) + 1..=3 guest `Client`s running over virtual-time `SimNet`.
pub(crate) struct CoopSession {
    seats: u8,
    multi_pc: bool,
    net: SimNet,
    host_peer: Peer,
    guests: Vec<GuestPeer>,
    now: NetTime,
    next_frame: NetTime,
    server: Server,
    host_hashes: BTreeMap<(u16, u64), SnapshotHash>,
    level_cache: HashMap<(String, u8, u8), Level>,
    checked_hashes: u64,
    wrong_hashes: u64,
    guest_companion_steps: u64,
    guest_droid_steps: u64,
    guest_pc_steps: u64,
    guest_hidden_steps: u64,
    guest_level_ups: u64,
    multiclasses_picked: u64,
    roster_created: bool,
    prev_switched: bool,
    prev_minigame: bool,
    roster_violations: Vec<String>,
    pub(super) ready_checks_accepted: u64,
    pub(super) talk_requests_accepted: u64,
    save_copies_sent: u64,
    /// The bytes the host sent the guests, and the guests sent the host.
    host_bytes: u64,
    guest_bytes: u64,
    pub(super) turns: TurnTracker,
    pub(super) sync: SyncState,
    pub(super) helper_walkers: [Option<Walker>; MAX_COOP_SEATS],
    multiclass_sent: [Option<u8>; MAX_COOP_SEATS],
}

impl CoopSession {
    /// Connects 1 guest (`--coop`) or 3 guests (`--multi-pc`) to a fresh
    /// `Server` over `SimNet` configured with `netem` and pumps virtual time
    /// until every guest joins and builds `initial`'s level.
    pub(crate) fn new(
        installer: &Installer,
        world: &sim::SimWorld,
        initial: &Snapshot,
        arrival: Option<&str>,
        rate: TickRate,
        netem: &str,
        multi_pc: bool,
    ) -> Result<Self, String> {
        let seats = if multi_pc { MULTI_PC_SEATS } else { 2 };
        let conditions = Conditions::parse(netem).map_err(|e| format!("--coop-netem: {e}"))?;
        let announcement = Announcement::new(world.level(), arrival, initial)
            .ok_or("co-op playthrough requires a module level")?;

        let combat_modes = world.level().combat_modes().mode_versions();
        let mut net = SimNet::new(1);
        let host_peer = net.endpoint();
        let host_reserved = net.endpoint();

        let mut server = Server::new(
            ServerConfig {
                seats,
                rate,
                every: 2,
                link: LinkConfig::default(),
                load_wait_us: 30_000_000,
                secret: [0x5a; 32],
                join_key: None,
                credentials: Credentials {
                    build: "coop-playthrough".into(),
                    rules_edition: 0,
                    combat_modes: combat_modes.clone(),
                    sync_capable: false,
                    games: Vec::new(),
                    name: if multi_pc {
                        seat_player_name(0)
                    } else {
                        "host".into()
                    },
                    reconnect: None,
                    client_mods: net::handshake::ClientModsSummary::default(),
                    target: Default::default(),
                    player: if multi_pc { seat_secret(0) } else { 0 },
                },
                stances: world.stance_ids(),
                collision: ::session::collision().code(),
                quorum_percent: 100,
            },
            LevelRequest::Module(announcement),
        );
        // Reserve Seat 0 on Server so guests are assigned Seats 1..seats cleanly.
        server.in_process(host_reserved);

        let mut host_hashes = BTreeMap::new();
        host_hashes.insert((server.epoch(), initial.tick), initial.hash());
        server.stepped(NetTime(0), &TickInput::default(), initial);

        let mut session = Self {
            seats,
            multi_pc,
            net,
            host_peer,
            guests: Vec::with_capacity(usize::from(seats - 1)),
            now: NetTime(0),
            next_frame: NetTime(0),
            server,
            host_hashes,
            level_cache: HashMap::new(),
            checked_hashes: 0,
            wrong_hashes: 0,
            guest_companion_steps: 0,
            guest_droid_steps: 0,
            guest_pc_steps: 0,
            guest_hidden_steps: 0,
            guest_level_ups: 0,
            multiclasses_picked: 0,
            roster_created: multi_pc && initial.pc_roster.len() >= usize::from(seats - 1),
            prev_switched: false,
            prev_minigame: false,
            roster_violations: Vec::new(),
            ready_checks_accepted: 0,
            talk_requests_accepted: 0,
            save_copies_sent: 0,
            host_bytes: 0,
            guest_bytes: 0,
            turns: TurnTracker::new(seats),
            sync: SyncState::default(),
            helper_walkers: [None, None, None, None],
            multiclass_sent: [None; MAX_COOP_SEATS],
        };

        // Connect each guest sequentially so Seat(1)..Seat(seats-1) match
        // guests[0..seats-1] deterministically.
        for s in 1..seats {
            let seat = Seat(s);
            let guest_peer = session.net.endpoint();
            session.net.set_link(host_peer, guest_peer, conditions);
            let client = Client::connect(
                Credentials {
                    build: "coop-playthrough".into(),
                    rules_edition: 0,
                    combat_modes: combat_modes.clone(),
                    sync_capable: false,
                    games: Vec::new(),
                    name: if multi_pc {
                        seat_player_name(s)
                    } else {
                        "guest".into()
                    },
                    reconnect: None,
                    client_mods: net::handshake::ClientModsSummary::default(),
                    target: Default::default(),
                    player: if multi_pc { seat_secret(s) } else { 0 },
                },
                host_peer,
                0x4242u64 + u64::from(s),
                session.now,
                ClientConfig {
                    link: LinkConfig::default(),
                    audit: true,
                    keep: false,
                    margins: Margins::DESIGN,
                    rejoin_us: 30_000_000,
                    rebase_on: RebaseOn::Caller,
                    rebase_every_us: REBASE_EVERY_US,
                    key: None,
                    nonce_key: [7u8.wrapping_add(s); 32],
                    rebuild_beside: false,
                    ..ClientConfig::default()
                },
            )
            .map_err(|e| format!("coop guest seat {s} connect: {e:?}"))?;

            session.guests.push(GuestPeer {
                seat,
                peer: guest_peer,
                client,
                last_cmd: Command::default(),
                ended: None,
                save_copies_received: 0,
            });

            let deadline = NetTime(session.now.0 + HANDSHAKE_LIMIT_US);
            let idx = usize::from(s - 1);
            session.pump_until(installer, deadline, |sess| {
                sess.guests[idx].client.seat() == Some(seat)
                    && sess.guests[idx].client.predicted().is_some()
                    && sess.server.can_step(sess.now)
            })?;
            if let Some(why) = &session.guests[idx].ended {
                return Err(format!("coop guest seat {s} ended during handshake: {why}"));
            }
            if session.guests[idx].client.seat() != Some(seat)
                || session.guests[idx].client.predicted().is_none()
            {
                return Err(format!(
                    "coop guest seat {s} did not finish joining within handshake window"
                ));
            }
        }

        Ok(session)
    }

    pub(crate) fn seats(&self) -> u8 {
        self.seats
    }

    pub(crate) fn multi_pc(&self) -> bool {
        self.multi_pc
    }

    /// In `--multi-pc`, sends `Action::CreateCharacter` for any guest seat
    /// (`1..=3`) whose player does not yet own a character in `pc_roster`,
    /// pumping enough ticks for the host to process all creations over `SimNet`.
    /// A module change in these steps (`setup_step`) can drop the orders, so
    /// they are sent again for the seats still without a character, at most
    /// `SETUP_TRIES` times.
    pub(crate) fn ensure_party_pcs(
        &mut self,
        world: &mut sim::SimWorld,
        installer: &Installer,
        tick: &mut u64,
        rate: TickRate,
    ) -> Result<Snapshot, String> {
        let mut last = world.snapshot();
        if !self.multi_pc {
            return Ok(last);
        }
        let mut creations = Vec::new();
        for s in 1..self.seats {
            if !owns_pc(&last, s) {
                creations.push((Seat(s), make_guest_creation(world, installer, s)?));
            }
        }
        if creations.is_empty() {
            self.roster_created = last.pc_roster.len() >= usize::from(self.seats - 1);
            return Ok(last);
        }
        let cmds = [Command::default(); MAX_COOP_SEATS];
        let want = usize::from(self.seats - 1);
        for _ in 0..SETUP_TRIES {
            let mut moved = false;
            // Wait for all guest seats' command streams to reach the host server
            // (`inputs.get(seat).is_some()`) before sending reliable CreateCharacter
            // actions, since `co_pcs::act` ignores actions from seats not yet active
            // in the tick's command buffer. A step that changed module does not
            // count: the guests load the new module first.
            for _ in 0..80 {
                let (input, snap, step_moved) =
                    self.setup_step(world, installer, tick, rate, cmds, Vec::new())?;
                last = snap;
                moved |= step_moved;
                if !step_moved && (1..self.seats).all(|s| input.get(Seat(s)).is_some()) {
                    break;
                }
            }
            let acts: Vec<(Seat, Action)> = (creations.iter())
                .filter(|(seat, _)| !owns_pc(&last, seat.0))
                .map(|(seat, creation)| {
                    let creation = Box::new(creation.clone());
                    (*seat, Action::CreateCharacter { creation })
                })
                .collect();
            let (_, snap, step_moved) = self.setup_step(world, installer, tick, rate, cmds, acts)?;
            last = snap;
            moved |= step_moved;
            // Pump up to 120 ticks (~960 ms sim time) so WAN-delayed reliable
            // CreateCharacter actions arrive at the host and spawn all 3 Co-PCs.
            for _ in 0..120 {
                if last.pc_roster.len() >= want {
                    break;
                }
                let (_, snap, step_moved) =
                    self.setup_step(world, installer, tick, rate, cmds, Vec::new())?;
                last = snap;
                moved |= step_moved;
            }
            if last.pc_roster.len() >= want || !moved {
                break;
            }
        }
        if last.pc_roster.len() < want {
            let notices = world.take_notices();
            return Err(format!(
                "multi-pc: expected {want} guest Co-PCs after creation, found {} (multi_pc={}, seat_players={:?}, notices={notices:?})",
                last.pc_roster.len(),
                last.multi_pc,
                last.seat_players,
            ));
        }
        self.roster_created = true;
        Ok(last)
    }

    /// One step of `ensure_party_pcs`, and whether it changed module. A
    /// script's request for a new module lasts one step, and the
    /// playthrough's own loop, which carries out such requests, has not
    /// started yet. So a module a script starts in one of these steps is
    /// installed here, as the playthrough installs it, and the guests'
    /// characters are made in the new module. A save made just before a
    /// script's `StartNewModule` needs this: the K1 Leviathan route starts
    /// from the Ebon Hawk as the Sith take it, and its first step sends the
    /// party to the prison block.
    fn setup_step(
        &mut self,
        world: &mut sim::SimWorld,
        installer: &Installer,
        tick: &mut u64,
        rate: TickRate,
        seat_cmds: [Command; MAX_COOP_SEATS],
        acts: Vec<(Seat, Action)>,
    ) -> Result<(TickInput, Snapshot, bool), String> {
        let (input, snap) = self.step(world, installer, tick, rate, seat_cmds, acts)?;
        let Some(transition) = snap.transition.clone() else {
            return Ok((input, snap, false));
        };
        let request = installer.request_from(&snap, &transition.module, Some(&transition.tag));
        let (_, after) = self.install(world, installer, &request)?;
        Ok((input, after, true))
    }

    /// Advances virtual network time by one host tick, feeds every guest's
    /// inputs over `Client` -> `SimNet` -> `Server`, merges Seat 0's local
    /// inputs, steps the authority world, and audits Multi-PC invariants.
    pub(crate) fn step(
        &mut self,
        world: &mut sim::SimWorld,
        installer: &Installer,
        tick: &mut u64,
        rate: TickRate,
        seat_cmds: [Command; MAX_COOP_SEATS],
        acts: Vec<(Seat, Action)>,
    ) -> Result<(TickInput, Snapshot), String> {
        let next_tick = *tick + 1;
        let mut host_actions = Vec::new();
        for (seat, action) in acts {
            if seat == Seat(0) {
                host_actions.push(action);
            } else if let Some(guest) = self.guests.iter_mut().find(|g| g.seat == seat) {
                guest.client.act(action);
            }
        }
        for guest in &mut self.guests {
            guest.last_cmd = seat_cmds[usize::from(guest.seat.0)];
        }

        let step_us = u64::from(rate.msec(next_tick)) * 1000;
        let target = NetTime(self.now.0 + step_us);
        self.advance_to(installer, target)?;

        let mut input = self.server.commands_for(next_tick);
        for (seat, action) in self.server.actions() {
            input.act(seat, action);
        }
        input.insert(Seat(0), seat_cmds[0]);
        for action in host_actions {
            input.act(Seat(0), action);
        }

        *tick = next_tick;
        let snapshot = sim::step(
            world,
            *tick,
            &input,
            rate.msec(*tick),
            sim::StepReason::Authority,
        );
        self.host_hashes
            .insert((self.server.epoch(), snapshot.tick), snapshot.hash());
        self.server.stepped(self.now, &input, &snapshot);
        self.flush_transmits();

        for s in 1..self.seats {
            let seat = Seat(s);
            if snapshot.body(seat).is_some() {
                if self.multi_pc {
                    self.guest_pc_steps += 1;
                } else {
                    self.guest_companion_steps += 1;
                }
            }
            if snapshot.remote(seat).is_some() {
                self.guest_droid_steps += 1;
            }
        }
        if self.multi_pc {
            self.audit_multi_pc(world, &snapshot);
        }
        Ok((input, snapshot))
    }

    /// Audits Multi-PC invariants on every stepped authority snapshot.
    fn audit_multi_pc(&mut self, world: &sim::SimWorld, snapshot: &Snapshot) {
        let want = usize::from(self.seats - 1);
        if self.roster_created && snapshot.pc_roster.len() < want {
            self.record_violation(format!(
                "tick {}: pc_roster shrank to {} (expected {want})",
                snapshot.tick,
                snapshot.pc_roster.len()
            ));
        }
        let switched = world.script_state().party.switched.is_some();
        let minigame = snapshot.minigame.is_some();
        // `switch::sync` runs at the start of the authority step (before scripts
        // execute `SwitchPlayerCharacter`), so a switch triggered mid-tick hides
        // Co-PCs on the very next tick (T+1). Require hidden once both T-1 and T
        // are in the switched/minigame state.
        let must_hide = (self.prev_switched && switched) || (self.prev_minigame && minigame);
        for entry in &snapshot.pc_roster {
            if entry.hidden {
                self.guest_hidden_steps += 1;
            }
            if must_hide && !entry.hidden {
                self.record_violation(format!(
                    "tick {}: Co-PC slot {} not hidden during switched={switched} minigame={minigame}",
                    snapshot.tick, entry.slot
                ));
            }
        }
        self.prev_switched = switched;
        self.prev_minigame = minigame;
        // No guest seat may drive two bodies simultaneously.
        let mut seen = [0u8; MAX_COOP_SEATS];
        for entity in &snapshot.entities {
            if let Some(seat) = snapshot.seat_of(entity)
                && seat.0 > 0
                && usize::from(seat.0) < seen.len()
            {
                seen[usize::from(seat.0)] += 1;
                if seen[usize::from(seat.0)] > 1 {
                    self.record_violation(format!(
                        "tick {}: seat {} drives multiple bodies",
                        snapshot.tick, seat.0
                    ));
                }
            }
        }
        // Reset multiclass_sent once pending_tier decreases.
        for s in 1..self.seats {
            let pending = snapshot.pc_of_seat(Seat(s)).map(|e| e.pending_tier);
            if pending == Some(0) || pending != self.multiclass_sent[usize::from(s)] {
                self.multiclass_sent[usize::from(s)] = None;
            }
        }
    }

    fn record_violation(&mut self, msg: String) {
        if self.roster_violations.len() < 16 {
            self.roster_violations.push(msg);
        }
    }

    /// Synchronizes a module install across host `Server` and all guest `Client`s.
    pub(crate) fn install(
        &mut self,
        world: &mut sim::SimWorld,
        installer: &Installer,
        request: &::session::Request,
    ) -> Result<(Announcement, Snapshot), String> {
        let wire_req = InstallRequest {
            game: request.game.clone(),
            module: request.module.clone(),
            arrival: request.arrival.clone().unwrap_or_else(String::new),
            seats: request.seats,
            players: request.players,
        };
        self.server.installing(wire_req);
        self.flush_transmits();

        let prepared = installer.prepare(request, false)?;
        let announcement = prepared
            .plan
            .commit(world)
            .map_err(|e| e.to_string())?;
        let after = world.snapshot();

        self.server
            .installed(self.now, announcement.clone(), &after);
        self.host_hashes
            .insert((self.server.epoch(), after.tick), after.hash());
        self.flush_transmits();

        let deadline = NetTime(self.now.0 + INSTALL_LIMIT_US);
        self.pump_until(installer, deadline, |s| s.server.can_step(s.now))?;
        if !self.server.can_step(self.now) {
            return Err(format!(
                "coop guests failed to finish installing {}",
                request.module
            ));
        }
        self.helper_walkers = [None, None, None, None];
        self.prev_switched = false;
        self.prev_minigame = false;
        Ok((announcement, after))
    }

    /// Which guest seat currently drives companion `npc`, if any.
    pub(super) fn seat_driving_npc(
        &self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        npc: u8,
    ) -> Option<Seat> {
        if npc == u8::MAX {
            return None;
        }
        let obj = world
            .script_state()
            .party
            .available
            .get(&npc)
            .and_then(|slot| slot.object)?;
        (1..self.seats)
            .map(Seat)
            .find(|&seat| snapshot.body(seat).is_some_and(|body| body.id.0 == obj))
    }

    /// Whether any guest seat currently drives companion `npc`.
    pub(super) fn guest_drives_npc(
        &self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        npc: u8,
    ) -> bool {
        self.seat_driving_npc(world, snapshot, npc).is_some()
    }

    /// Updates pinned guest leadership for `Goal::Leader(npc)` and returns any
    /// `Seat(0)` lead action to emit.
    pub(super) fn apply_leader(
        &mut self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        npc: u8,
    ) -> Option<Action> {
        if npc == u8::MAX {
            self.turns.pinned_leader = None;
            return world
                .script_state()
                .party
                .leader
                .map(|_| super::here::lead_to(world, snapshot, u8::MAX));
        }
        if let Some(seat) = self.seat_driving_npc(world, snapshot, npc) {
            self.turns.pinned_leader = Some(seat);
            return world
                .script_state()
                .party
                .leader
                .map(|_| super::here::lead_to(world, snapshot, u8::MAX));
        }
        self.turns.pinned_leader = None;
        Some(super::here::lead_to(world, snapshot, npc))
    }

    /// Sends a checkpoint save copy to all guests over the reliable channel,
    /// its world in LZ4 as in the game's own copies (`saves::copies::pack`).
    pub(crate) fn send_save_copy(&mut self, bytes: &[u8]) {
        let copy = lz4_flex::compress_prepend_size(bytes);
        if let Ok(sent) = self.server.save_copy(&copy, None)
            && !sent.to.is_empty()
        {
            self.save_copies_sent += sent.to.len() as u64;
        }
        self.flush_transmits();
    }

    /// Collects host/guest ready-check, talk-request, multiclass, and level-up
    /// actions for this step.
    pub(super) fn collect_sync(
        &mut self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        allow_ready: bool,
        acts: &mut Vec<(Seat, Action)>,
    ) {
        if let Some(ready) = &snapshot.ready {
            if allow_ready {
                for s in 0..self.seats {
                    let idx = usize::from(s);
                    if ready.ready & (1 << s) == 0 && self.sync.ready_ms[idx] != Some(ready.since_ms)
                    {
                        self.sync.ready_ms[idx] = Some(ready.since_ms);
                        acts.push((Seat(s), Action::Ready));
                        self.ready_checks_accepted += 1;
                    }
                }
            }
        } else {
            self.sync.ready_ms = [None; MAX_COOP_SEATS];
        }
        if !snapshot.in_combat {
            let now = snapshot.time_ms;
            for conv in &snapshot.talk.conversations {
                if conv.asking != script_ncs::vm::ObjectId::INVALID {
                    let prev = self.sync.last_request_ms.get(&conv.id).copied();
                    if prev.is_none_or(|t| now >= t + TALK_REQUEST_COOLDOWN_MS) {
                        self.sync.last_request_ms.insert(conv.id, now);
                        acts.push((
                            Seat(0),
                            Action::Request {
                                talk: conv.id,
                                accept: true,
                            },
                        ));
                        if self.sync.talk_requests_sent.insert(conv.id) {
                            self.talk_requests_accepted += 1;
                        }
                    }
                }
            }
        }
        // In multi-PC mode, pick unlocked Jedi/Prestige classes for Co-PCs
        // before auto-leveling so their new class levels cleanly.
        if self.multi_pc {
            for s in 1..self.seats {
                let seat = Seat(s);
                let pending = snapshot.pc_of_seat(seat).map(|e| e.pending_tier);
                if self.multiclass_sent[usize::from(s)] != pending
                    && let Some((who, class)) = guest_multiclass_due(world, snapshot, seat)
                {
                    self.multiclass_sent[usize::from(s)] = pending;
                    acts.push((seat, Action::PickMulticlass { who, class }));
                    self.multiclasses_picked += 1;
                }
            }
        }
    }

    pub(super) fn note_guest_level_up(&mut self) {
        self.guest_level_ups += 1;
    }

    /// Whether the guests' games kept up with the host's: their states were
    /// compared and none differed, no guest was disconnected, every save
    /// copy sent arrived, and the roster was never found wrong.
    pub(crate) fn integrity_ok(&self) -> bool {
        self.checked_hashes > 0
            && self.wrong_hashes == 0
            && self.total_save_copies_received() == self.save_copies_sent
            && self.guests.iter().all(|g| g.ended.is_none())
            && self.roster_violations.is_empty()
    }

    fn total_save_copies_received(&self) -> u64 {
        self.guests.iter().map(|g| g.save_copies_received).sum()
    }

    fn any_guest_ended(&self) -> bool {
        self.guests.iter().any(|g| g.ended.is_some())
    }

    /// Flushes trailing network packets/audits and serializes the `"coop"` report.
    pub(crate) fn finish(&mut self, installer: &Installer) -> serde_json::Value {
        let min_end = NetTime(self.now.0 + FINISH_FLUSH_US);
        let max_end = NetTime(self.now.0 + COPIES_LIMIT_US);
        let _ = self.pump_until(installer, max_end, |s| {
            s.now >= min_end && s.total_save_copies_received() >= s.save_copies_sent
        });
        let rebuilt: u64 = self.guests.iter().map(|g| g.client.stats().rebuilt).sum();
        let ended: Option<String> = self
            .guests
            .iter()
            .filter_map(|g| g.ended.as_ref().map(|why| format!("seat {}: {why}", g.seat.0)))
            .reduce(|a, b| format!("{a}; {b}"));
        // The mean for one guest over the whole session, save copies and all.
        let guest_seconds = self.now.0 as f64 / 1e6 * self.guests.len().max(1) as f64;
        let rate = |bytes: u64| (bytes as f64 / guest_seconds.max(1.0)).round();
        let mut obj = json!({
            "seats": self.seats,
            "multi_pc": self.multi_pc,
            "seat0_goals": self.turns.seat_goals[0],
            "seat1_goals": self.turns.seat_goals[1],
            "seat2_goals": self.turns.seat_goals[2],
            "seat3_goals": self.turns.seat_goals[3],
            "turn_switches": self.turns.turn_switches,
            "handovers": self.turns.handovers,
            "guest_companion_steps": self.guest_companion_steps,
            "guest_pc_steps": self.guest_pc_steps,
            "guest_hidden_steps": self.guest_hidden_steps,
            "guest_droid_steps": self.guest_droid_steps,
            "guest_level_ups": self.guest_level_ups,
            "multiclasses_picked": self.multiclasses_picked,
            "rebuilt_snapshots": rebuilt,
            "checked_hashes": self.checked_hashes,
            "wrong_hashes": self.wrong_hashes,
            "ready_checks_accepted": self.ready_checks_accepted,
            "talk_requests_accepted": self.talk_requests_accepted,
            "save_copies_sent": self.save_copies_sent,
            "save_copies_received": self.total_save_copies_received(),
            "bytes_per_s_to_a_guest": rate(self.host_bytes),
            "bytes_per_s_from_a_guest": rate(self.guest_bytes),
            "guest_ended": ended,
        });
        if !self.roster_violations.is_empty() {
            obj["roster_violations"] = json!(self.roster_violations);
        }
        obj
    }

    fn flush_transmits(&mut self) {
        while let Some((to, bytes)) = self.server.poll_transmit(self.now) {
            self.host_bytes += bytes.len() as u64;
            self.net.send(self.host_peer, to, &bytes);
        }
        for guest in &mut self.guests {
            while let Some((to, bytes)) = guest.client.poll_transmit(self.now) {
                self.guest_bytes += bytes.len() as u64;
                self.net.send(guest.peer, to, &bytes);
            }
        }
    }

    fn advance_to(&mut self, installer: &Installer, limit: NetTime) -> Result<(), String> {
        self.pump_until(installer, limit, |s| s.now >= limit)
    }

    fn pump_until(
        &mut self,
        installer: &Installer,
        limit: NetTime,
        mut done: impl FnMut(&mut Self) -> bool,
    ) -> Result<(), String> {
        self.flush_transmits();
        self.drain_events(installer)?;
        while !done(self) && self.now < limit && !self.any_guest_ended() {
            let mut next = limit;
            for candidate in [
                self.net.next_arrival(),
                self.server.next_deadline(),
                Some(self.next_frame),
            ]
            .into_iter()
            .flatten()
            {
                next = next.min(candidate);
            }
            for guest in &self.guests {
                if let Some(deadline) = guest.client.next_deadline() {
                    next = next.min(deadline);
                }
            }
            self.now = next.max(NetTime(self.now.0 + 1)).min(limit);
            self.net.advance_to(self.now);

            while let Some(datagram) = self.net.recv(self.host_peer) {
                self.server
                    .receive(datagram.at, datagram.from, &datagram.bytes);
            }
            for guest in &mut self.guests {
                while let Some(datagram) = self.net.recv(guest.peer) {
                    guest
                        .client
                        .receive(datagram.at, datagram.from, &datagram.bytes);
                }
            }
            self.drain_events(installer)?;
            if self.now >= self.next_frame {
                for guest in &mut self.guests {
                    guest.client.frame(self.now, guest.last_cmd);
                }
                self.next_frame = NetTime(self.now.0 + GUEST_FRAME_US);
                self.drain_audits();
            }
            self.flush_transmits();
        }
        Ok(())
    }

    fn drain_events(&mut self, installer: &Installer) -> Result<(), String> {
        while let Some(_event) = self.server.poll_event() {}
        self.drain_audits();
        for idx in 0..self.guests.len() {
            while let Some(event) = self.guests[idx].client.poll_event() {
                match event {
                    ClientEvent::NeedLevel(request) => {
                        let level = self.resolve_level_request(installer, &request);
                        self.guests[idx].client.provide_level(self.now, level);
                    }
                    ClientEvent::Installing(request) => {
                        let level = self.resolve_install_request(installer, &request);
                        self.guests[idx].client.provide_level(self.now, level);
                    }
                    ClientEvent::SaveCopy(_) => {
                        self.guests[idx].save_copies_received += 1;
                    }
                    ClientEvent::Ended(refusal) => {
                        self.guests[idx].ended = Some(format!("{refusal:?}"));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn drain_audits(&mut self) {
        for guest in &mut self.guests {
            for (epoch, tick, hash) in guest.client.take_audit() {
                self.checked_hashes += 1;
                if self.host_hashes.get(&(epoch, tick)) != Some(&hash) {
                    self.wrong_hashes += 1;
                }
            }
        }
    }

    fn resolve_level_request(
        &mut self,
        installer: &Installer,
        request: &LevelRequest,
    ) -> Result<Level, String> {
        match request {
            LevelRequest::Stage(id) => Err(format!("unexpected stage level request: {}", id.name)),
            LevelRequest::Module(ann) => {
                self.resolve_install_request(installer, &InstallRequest::of(ann))
            }
        }
    }

    fn resolve_install_request(
        &mut self,
        installer: &Installer,
        request: &InstallRequest,
    ) -> Result<Level, String> {
        let key = (request.module.to_ascii_lowercase(), request.seats, request.players);
        if let Some(level) = self.level_cache.get(&key) {
            return Ok(level.clone());
        }
        let sreq = crate::net_join::planned(request);
        let level = installer.prepare(&sreq, false)?.plan.level;
        self.level_cache.insert(key, level.clone());
        Ok(level)
    }
}
