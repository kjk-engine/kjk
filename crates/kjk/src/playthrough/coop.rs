//! Virtual-time two-seat co-op session (`--coop`) and turn-taking harness.
//!
//! Runs the authoritative `sim::SimWorld` host through `net::session::Server`
//! and a simulated guest `net::session::Client` over `net::io::SimNet` with
//! `net::netem::Conditions` latency/jitter/packet-loss while Seat 0 and Seat 1
//! take turns executing playthrough goals.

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
use sim::action::Action;
use sim::combat::{mind, sheet::skills};
use sim::math::flat_distance as flat;
use sim::walk::Walker;
use sim::{Announcement, Command, Level, Seat, Snapshot, SnapshotHash, TickInput, TickRate, buttons};

use super::here::{Ahead, Here, aiming, braking, exit_ahead, hostiles, me_for};
use super::Goal;
use crate::lifecycle::Installer;

/// Default WAN emulation between host and guest under `--coop`.
pub const DEFAULT_NETEM: &str = "delay=50ms,jitter=5ms,loss=2%,burst=3";

/// Guest presentation/input polling cadence (60 Hz).
const GUEST_FRAME_US: u64 = 16_667;
/// Virtual-time timeout for the initial Seat 1 handshake and first snapshot.
const HANDSHAKE_LIMIT_US: u64 = 15_000_000;
/// Virtual-time timeout waiting for guest level install after a module change.
const INSTALL_LIMIT_US: u64 = 30_000_000;
/// Virtual-time tail flush before collecting final co-op audit counts.
const FINISH_FLUSH_US: u64 = 500_000;
/// Minimum interval (sim ms) between repeated `Action::Request` answers.
const TALK_REQUEST_COOLDOWN_MS: u64 = 100;
/// Distance (m) past which the non-acting seat follows the active actor.
const HELPER_FOLLOW_START_M: f32 = 5.0;
/// Distance (m) at which the non-acting seat stops following.
const HELPER_FOLLOW_STOP_M: f32 = 3.5;
/// Maximum distance (m) for remote droid target acquisition.
const DROID_SIGHT_M: f32 = 30.0;

/// Tracks seat alternation and per-seat goal statistics across a run.
pub(super) struct TurnTracker {
    preferred: Seat,
    previous_eligible: Option<Seat>,
    current: Seat,
    pub(super) pinned_leader: Option<Seat>,
    pub(super) seat0_goals: u64,
    pub(super) seat1_goals: u64,
    pub(super) turn_switches: u64,
}

impl Default for TurnTracker {
    fn default() -> Self {
        Self {
            // Start preferring Seat(1) so as soon as a companion joins, the
            // guest executes the first eligible goal and alternates thereafter.
            preferred: Seat(1),
            previous_eligible: None,
            current: Seat(0),
            pinned_leader: None,
            seat0_goals: 0,
            seat1_goals: 0,
            turn_switches: 0,
        }
    }
}

impl TurnTracker {
    /// Whether `goal` is a spatial/interaction goal suitable for alternating
    /// between Seat 0 and a guest companion on Seat 1.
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

    /// Selects the acting seat at the start of `goal`.
    pub(super) fn begin_goal(
        &mut self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        goal: &Goal,
        host_only: bool,
    ) -> Seat {
        let pinned = self.pinned_leader == Some(Seat(1))
            && Self::is_pinned_goal(goal)
            && guest_standing_raw(world, snapshot);
        let can_guest = pinned
            || (!host_only
                && Self::is_eligible(goal)
                && self.preferred == Seat(1)
                && guest_standing(world, snapshot)
                && guest_can_do(world, snapshot, goal));
        self.current = if can_guest { Seat(1) } else { Seat(0) };
        if Self::is_eligible(goal)
            && let Some(prev) = self.previous_eligible
            && prev != self.current
        {
            self.turn_switches += 1;
        }
        self.current
    }

    /// Keeps `current` valid mid-goal, falling back to `Seat(0)` if Seat 1
    /// loses its standing companion body.
    pub(super) fn active_seat(&mut self, world: &sim::SimWorld, snapshot: &Snapshot) -> Seat {
        if self.current == Seat(1) && !guest_standing_raw(world, snapshot) {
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

    /// Whether switching the current goal mid-way to `to` is allowed.
    pub(super) fn can_switch(
        &self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        goal: &Goal,
        to: Seat,
    ) -> bool {
        if self.pinned_leader.is_some() || to == self.current {
            return false;
        }
        match to {
            Seat(0) => true,
            Seat(1) => {
                Self::is_eligible(goal)
                    && guest_standing(world, snapshot)
                    && guest_can_do(world, snapshot, goal)
            }
            _ => false,
        }
    }

    /// Records the finished `goal` and toggles `preferred` after a met
    /// guest-eligible goal so Seat 0 and Seat 1 take turns cleanly.
    pub(super) fn finish_goal(&mut self, goal: &Goal, met: bool) {
        if !Self::is_pinned_goal(goal) {
            return;
        }
        if self.current == Seat(1) {
            self.seat1_goals += 1;
        } else {
            self.seat0_goals += 1;
        }
        self.previous_eligible = Some(self.current);
        if met && self.pinned_leader.is_none() && Self::is_eligible(goal) {
            self.preferred = if self.current == Seat(1) {
                Seat(0)
            } else {
                Seat(1)
            };
        }
    }
}

/// Whether Seat 1 currently holds a living, non-switched, non-droid companion.
fn guest_standing_raw(world: &sim::SimWorld, snapshot: &Snapshot) -> bool {
    let party = &world.script_state().party;
    if sim::lent(party).is_some() || snapshot.remote(Seat(1)).is_some() {
        return false;
    }
    snapshot
        .body(Seat(1))
        .is_some_and(|e| e.player.is_some() && e.fighter.is_none_or(|f| f.alive()))
}

/// Whether Seat 1 currently holds a living companion and solo mode is off.
fn guest_standing(world: &sim::SimWorld, snapshot: &Snapshot) -> bool {
    !world.script_state().party.solo && guest_standing_raw(world, snapshot)
}

/// Verifies Seat 1's driven companion satisfies any skill/power/item requirement
/// needed by `goal`, otherwise letting Seat 0 handle it.
fn guest_can_do(world: &sim::SimWorld, snapshot: &Snapshot, goal: &Goal) -> bool {
    let Some(guest) = snapshot.body(Seat(1)) else {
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
        Goal::Disarm(..) | Goal::Lay => guest_sheet.skills[skills::DEMOLITIONS] > 0,
        Goal::Stealth(true) => guest_sheet.skills[skills::STEALTH] > 0,
        Goal::Stealth(false) => guest.fighter.is_some_and(|f| f.covert.stealth),
        Goal::Cast(row) => guest_sheet.powers.has(*row),
        // Keep gear/disguise equips on Seat 0 so companions that later leave the
        // party (e.g. Atton after `telos_081`'s TSF lockers) do not wear away
        // protagonist gear expected by later routes (`telos_academy`).
        Goal::Equip(_) => false,
        _ => true,
    }
}

/// Selects a class and auto-level choices for Seat 1's driven companion if XP permits.
pub(super) fn guest_level_due(
    world: &sim::SimWorld,
    snapshot: &Snapshot,
) -> Option<sim::levels::Choices> {
    let guest = snapshot.body(Seat(1))?;
    let library = world.level().scripts()?;
    let instances = sim::Instances::in_snapshot(world.level(), snapshot);
    let data = instances.of_entity(guest)?;
    let sheet = guest.sheet.or(data.sheet)?;
    let state = world.script_state();
    let xp = state.xp(sim::inventory::PARTY);
    if !library.classes().may_level(sheet.level, xp) {
        return None;
    }
    let career = match state.careers.get(&guest.id.0) {
        Some(career) => career.clone(),
        None if data.classes.is_empty() => return None,
        None => sim::levels::untaken(&data.classes, sheet.level, 0),
    };
    let &(class, _) = career.last()?;
    let banked = state.unspent.get(&guest.id.0).copied().unwrap_or(0);
    library.classes().auto(&sheet, &career, class, banked)
}

/// Tracks per-ready-check and per-talk-request state for host/guest sync.
#[derive(Default)]
pub(super) struct SyncState {
    ready_host_ms: Option<u64>,
    ready_guest_ms: Option<u64>,
    last_request_ms: BTreeMap<u32, u64>,
    talk_requests_sent: BTreeSet<u32>,
}

/// Computes the non-acting seat's helper movement / combat command when not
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
    if helper == Seat(1)
        && let Some(remote) = snapshot.remote(Seat(1))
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
    if in_talk {
        *walker = None;
        return mind::looking(&player, player.view[0], player.view[1]);
    }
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
        cmd
    };
    let now = snapshot.time_ms;
    // Assist in active combat (except while stealth is requested or active).
    let leader_stealth = me_for(world, snapshot, actor)
        .and_then(|e| e.fighter)
        .is_some_and(|f| f.covert.stealth);
    if snapshot.in_combat && !matches!(goal, Goal::Stealth(true)) && !leader_stealth {
        let foes = hostiles(here, world, me.position, 25.0);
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
            let w = (!world.script_state().party.solo)
                .then(|| {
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

/// Sans-IO host (`Server`) + guest (`Client`) running over virtual-time `SimNet`.
pub(crate) struct CoopSession {
    net: SimNet,
    host_peer: Peer,
    guest_peer: Peer,
    server: Server,
    client: Client,
    now: NetTime,
    next_frame: NetTime,
    last_guest_cmd: Command,
    host_hashes: BTreeMap<(u16, u64), SnapshotHash>,
    level_cache: HashMap<(String, u8, u8), Level>,
    checked_hashes: u64,
    wrong_hashes: u64,
    guest_ended: Option<String>,
    guest_companion_steps: u64,
    guest_droid_steps: u64,
    pub(super) ready_checks_accepted: u64,
    pub(super) talk_requests_accepted: u64,
    save_copies_sent: u64,
    save_copies_received: u64,
    pub(super) turns: TurnTracker,
    pub(super) sync: SyncState,
    pub(super) helper_walker: Option<Walker>,
}

impl CoopSession {
    /// Connects a guest `Client` to a fresh `Server` over `SimNet` configured
    /// with `netem` and pumps virtual time until Seat 1 joins and builds `initial`'s level.
    pub(crate) fn new(
        installer: &Installer,
        world: &sim::SimWorld,
        initial: &Snapshot,
        arrival: Option<&str>,
        rate: TickRate,
        netem: &str,
    ) -> Result<Self, String> {
        let conditions = Conditions::parse(netem).map_err(|e| format!("--coop-netem: {e}"))?;
        let announcement = Announcement::new(world.level(), arrival, initial)
            .ok_or("co-op playthrough requires a module level")?;

        let mut net = SimNet::new(1);
        let host_peer = net.endpoint();
        let host_reserved = net.endpoint();
        let guest_peer = net.endpoint();
        net.set_link(host_peer, guest_peer, conditions);

        let mut server = Server::new(
            ServerConfig {
                seats: 2,
                rate,
                every: 2,
                link: LinkConfig::default(),
                load_wait_us: 30_000_000,
                secret: [0x5a; 32],
                join_key: None,
                credentials: Credentials {
                    build: "coop-playthrough".into(),
                    rules_edition: 0,
                    combat_modes: world.level().combat_modes().mode_versions(),
                    sync_capable: false,
                    games: Vec::new(),
                    name: "host".into(),
                    reconnect: None,
                    client_mods: net::handshake::ClientModsSummary::default(),
                    target: Default::default(),
                },
                stances: world.stance_ids(),
                collision: ::session::collision().code(),
                quorum_percent: 100,
            },
            LevelRequest::Module(announcement),
        );
        // Reserve Seat 0 on Server so guest_peer is assigned Seat 1 cleanly.
        server.in_process(host_reserved);

        let mut host_hashes = BTreeMap::new();
        host_hashes.insert((server.epoch(), initial.tick), initial.hash());
        server.stepped(NetTime(0), &TickInput::default(), initial);

        let client = Client::connect(
            Credentials {
                build: "coop-playthrough".into(),
                rules_edition: 0,
                combat_modes: world.level().combat_modes().mode_versions(),
                sync_capable: false,
                games: Vec::new(),
                name: "guest".into(),
                reconnect: None,
                client_mods: net::handshake::ClientModsSummary::default(),
                target: Default::default(),
            },
            host_peer,
            0x4242,
            NetTime(0),
            ClientConfig {
                link: LinkConfig::default(),
                audit: true,
                keep: false,
                margins: Margins::DESIGN,
                rejoin_us: 30_000_000,
                rebase_on: RebaseOn::Caller,
                rebase_every_us: REBASE_EVERY_US,
                key: None,
                nonce_key: [7; 32],
                rebuild_beside: false,
                ..ClientConfig::default()
            },
        )
        .map_err(|e| format!("coop guest connect: {e:?}"))?;

        let mut session = Self {
            net,
            host_peer,
            guest_peer,
            server,
            client,
            now: NetTime(0),
            next_frame: NetTime(0),
            last_guest_cmd: Command::default(),
            host_hashes,
            level_cache: HashMap::new(),
            checked_hashes: 0,
            wrong_hashes: 0,
            guest_ended: None,
            guest_companion_steps: 0,
            guest_droid_steps: 0,
            ready_checks_accepted: 0,
            talk_requests_accepted: 0,
            save_copies_sent: 0,
            save_copies_received: 0,
            turns: TurnTracker::default(),
            sync: SyncState::default(),
            helper_walker: None,
        };

        let deadline = NetTime(HANDSHAKE_LIMIT_US);
        session.pump_until(installer, deadline, |s| {
            s.client.seat() == Some(Seat(1))
                && s.client.predicted().is_some()
                && s.server.can_step(s.now)
        })?;
        if let Some(why) = &session.guest_ended {
            return Err(format!("coop guest ended during handshake: {why}"));
        }
        if session.client.seat() != Some(Seat(1)) || session.client.predicted().is_none() {
            return Err("coop guest did not finish joining within handshake window".into());
        }
        Ok(session)
    }

    /// Advances virtual network time by one host tick, feeds Seat 1's inputs
    /// over `Client` -> `SimNet` -> `Server`, merges Seat 0's local inputs, and
    /// steps the authority world.
    pub(crate) fn step(
        &mut self,
        world: &mut sim::SimWorld,
        installer: &Installer,
        tick: &mut u64,
        rate: TickRate,
        (host_cmd, host_actions): (Command, Vec<Action>),
        (guest_cmd, guest_actions): (Command, Vec<Action>),
    ) -> Result<(TickInput, Snapshot), String> {
        let next_tick = *tick + 1;
        for action in guest_actions {
            self.client.act(action);
        }
        self.last_guest_cmd = guest_cmd;

        let step_us = u64::from(rate.msec(next_tick)) * 1000;
        let target = NetTime(self.now.0 + step_us);
        self.advance_to(installer, target)?;

        let mut input = self.server.commands_for(next_tick);
        for (seat, action) in self.server.actions() {
            input.act(seat, action);
        }
        input.insert(Seat(0), host_cmd);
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

        if snapshot.body(Seat(1)).is_some() {
            self.guest_companion_steps += 1;
        }
        if snapshot.remote(Seat(1)).is_some() {
            self.guest_droid_steps += 1;
        }
        Ok((input, snapshot))
    }

    /// Synchronizes a module install across host `Server` and guest `Client`.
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
                "coop guest failed to finish installing {}",
                request.module
            ));
        }
        self.helper_walker = None;
        Ok((announcement, after))
    }

    /// Whether Seat 1 currently drives companion `npc`.
    pub(super) fn guest_drives_npc(
        &self,
        world: &sim::SimWorld,
        snapshot: &Snapshot,
        npc: u8,
    ) -> bool {
        if npc == u8::MAX {
            return false;
        }
        let Some(guest) = snapshot.body(Seat(1)) else {
            return false;
        };
        world
            .script_state()
            .party
            .available
            .get(&npc)
            .and_then(|slot| slot.object)
            .is_some_and(|obj| obj == guest.id.0)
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
        if self.guest_drives_npc(world, snapshot, npc) {
            self.turns.pinned_leader = Some(Seat(1));
            return world
                .script_state()
                .party
                .leader
                .map(|_| super::here::lead_to(world, snapshot, u8::MAX));
        }
        self.turns.pinned_leader = None;
        Some(super::here::lead_to(world, snapshot, npc))
    }

    /// Sends a checkpoint save copy to Seat 1 over the reliable channel.
    pub(crate) fn send_save_copy(&mut self, bytes: &[u8]) {
        if let Ok(sent) = self.server.save_copy(bytes, None)
            && !sent.to.is_empty()
        {
            self.save_copies_sent += 1;
        }
        self.flush_transmits();
    }

    /// Collects host/guest ready-check and talk-request actions for this step.
    pub(super) fn collect_sync(
        &mut self,
        snapshot: &Snapshot,
        allow_ready: bool,
        acts: &mut Vec<(Seat, Action)>,
    ) {
        if let Some(ready) = &snapshot.ready {
            if allow_ready {
                if ready.ready & (1 << 0) == 0 && self.sync.ready_host_ms != Some(ready.since_ms) {
                    self.sync.ready_host_ms = Some(ready.since_ms);
                    acts.push((Seat(0), Action::Ready));
                    self.ready_checks_accepted += 1;
                }
                if ready.ready & (1 << 1) == 0 && self.sync.ready_guest_ms != Some(ready.since_ms) {
                    self.sync.ready_guest_ms = Some(ready.since_ms);
                    acts.push((Seat(1), Action::Ready));
                    self.ready_checks_accepted += 1;
                }
            }
        } else {
            self.sync.ready_host_ms = None;
            self.sync.ready_guest_ms = None;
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
    }

    /// Returns whether snapshot audit mismatches or unexpected disconnects failed verification.
    pub(crate) fn integrity_ok(&self) -> bool {
        self.wrong_hashes == 0 && self.guest_ended.is_none()
    }

    /// Flushes trailing network packets/audits and serializes the `"coop"` report.
    pub(crate) fn finish(&mut self, installer: &Installer) -> serde_json::Value {
        let min_end = NetTime(self.now.0 + FINISH_FLUSH_US);
        let max_end = NetTime(self.now.0 + 60_000_000);
        let _ = self.pump_until(installer, max_end, |s| {
            s.now >= min_end && s.save_copies_received >= s.save_copies_sent
        });
        let rebuilt = self.client.stats().rebuilt;
        json!({
            "seat0_goals": self.turns.seat0_goals,
            "seat1_goals": self.turns.seat1_goals,
            "turn_switches": self.turns.turn_switches,
            "guest_companion_steps": self.guest_companion_steps,
            "guest_droid_steps": self.guest_droid_steps,
            "rebuilt_snapshots": rebuilt,
            "checked_hashes": self.checked_hashes,
            "wrong_hashes": self.wrong_hashes,
            "ready_checks_accepted": self.ready_checks_accepted,
            "talk_requests_accepted": self.talk_requests_accepted,
            "save_copies_sent": self.save_copies_sent,
            "save_copies_received": self.save_copies_received,
            "guest_ended": self.guest_ended,
        })
    }

    fn flush_transmits(&mut self) {
        while let Some((to, bytes)) = self.server.poll_transmit(self.now) {
            self.net.send(self.host_peer, to, &bytes);
        }
        while let Some((to, bytes)) = self.client.poll_transmit(self.now) {
            self.net.send(self.guest_peer, to, &bytes);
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
        while !done(self) && self.now < limit && self.guest_ended.is_none() {
            let mut next = limit;
            for candidate in [
                self.net.next_arrival(),
                self.server.next_deadline(),
                self.client.next_deadline(),
                Some(self.next_frame),
            ]
            .into_iter()
            .flatten()
            {
                next = next.min(candidate);
            }
            self.now = next.max(NetTime(self.now.0 + 1)).min(limit);
            self.net.advance_to(self.now);

            while let Some(datagram) = self.net.recv(self.host_peer) {
                self.server
                    .receive(datagram.at, datagram.from, &datagram.bytes);
            }
            while let Some(datagram) = self.net.recv(self.guest_peer) {
                self.client
                    .receive(datagram.at, datagram.from, &datagram.bytes);
            }
            self.drain_events(installer)?;
            if self.now >= self.next_frame {
                self.client.frame(self.now, self.last_guest_cmd);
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
        while let Some(event) = self.client.poll_event() {
            match event {
                ClientEvent::NeedLevel(request) => {
                    let level = self.resolve_level_request(installer, &request);
                    self.client.provide_level(self.now, level);
                }
                ClientEvent::Installing(request) => {
                    let level = self.resolve_install_request(installer, &request);
                    self.client.provide_level(self.now, level);
                }
                ClientEvent::SaveCopy(_) => {
                    self.save_copies_received += 1;
                }
                ClientEvent::Ended(refusal) => {
                    self.guest_ended = Some(format!("{refusal:?}"));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn drain_audits(&mut self) {
        for (epoch, tick, hash) in self.client.take_audit() {
            self.checked_hashes += 1;
            if self.host_hashes.get(&(epoch, tick)) != Some(&hash) {
                self.wrong_hashes += 1;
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
