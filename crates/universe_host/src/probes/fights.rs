//! Fights with creatures, in which the players' clients have the most to predict
//! and the host has the most to send.

use net::netem::Conditions;
use net::probes::Probes;
use net::session::ClientConfig;
use net::session::probes::conditions;
use sim::buttons;

use super::Session;
use super::ahead::own;
use super::corrections::{Corrections, Sorted};
use super::drawn::{Own, Seen};
use super::modules::FOES;
use super::player::Player;
use super::players::{cross, seen, wait_ready, watch_others};
use super::rig::Rig;
use super::sessions::{A, B, DOOR};
use super::ship::{clear, module_and_ship};
use super::times::times;

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[
    ("a fight on a slow link", on_a_slow_link),
    ("crossings in a fight", crossings),
    ("a fight with the threads of the game", on_threads),
];

const PLAYERS: u8 = 4;

/// Four players in the module with 12 creatures that attack them.
fn gather(link: Conditions, config: &ClientConfig) -> Rig {
    let mut rig = Rig::new(module_and_ship(PLAYERS, link, FOES), |_| {});
    rig.gather_players(PLAYERS.into(), config);
    for seat in 0..PLAYERS {
        wait_ready(&mut rig, seat, &[A, B]);
    }
    for player in &mut rig.players {
        player.corrections = Corrections::default();
        player.log = Some(Vec::new());
        player.held.buttons = buttons::ATTACK;
    }
    rig
}

/// The players run to and fro in the module and fight for `seconds`. Returns how
/// old the host's newest snapshot was that each of them had, in milliseconds, in
/// the median and in the worst 1% of the time.
fn fight(rig: &mut Rig, seconds: usize) -> Vec<[f64; 2]> {
    let ends = [1.1, 1.6].map(|far| DOOR + far * clear(A));
    let mut late = vec![Vec::new(); PLAYERS.into()];
    for tick in 0..seconds * 125 {
        for (at, player) in rig.players.iter_mut().enumerate() {
            player.goal = Some(ends[(tick / 250 + at) % 2]);
        }
        rig.run(0.008);
        let now = rig.host.tick();
        for (late, player) in late.iter_mut().zip(&rig.players) {
            let newest = player.client.authority().map_or(0, |newest| newest.tick);
            late.push((now - newest) as f64 * 8.0);
        }
    }
    late.into_iter().map(times).collect()
}

fn on_a_slow_link(probes: &mut Probes) {
    /// How old the picture may be in the worst 1% of the time, in milliseconds.
    const OLDEST_MS: f64 = 300.0;
    let slow = Conditions {
        rate_bps: Some(1_000_000),
        ..conditions(60, 5, 1, 1)
    };
    let mut rig = gather(slow, &Player::config());
    let late = fight(&mut rig, 40);
    let plays: Vec<String> = rig.players.iter().map(Player::mismatches).collect();
    rig.end(
        probes,
        "a fight on a slow link",
        "with 1 Mbit/s for each player the newest snapshot is at most 300 ms old in 99% of the time",
        late.iter().all(|[_, worst]| *worst <= OLDEST_MS),
        &format!("its age in ms in the median and in the worst 1%: {late:.0?}; predictions that differ: {plays:?}"),
    );
}

fn crossings(probes: &mut Probes) {
    /// How far a character may go in one frame, in metres. A character that
    /// runs goes 4 cm. The client hides a correction of a metre in several
    /// frames.
    const STEP_M: f64 = 0.25;
    let mut rig = gather(conditions(60, 5, 1, 1), &Player::config());
    watch_others(&mut rig);
    cross(&mut rig, 4, |_| {});
    let begun = rig.crossings;
    drop((own(&mut rig), seen(&mut rig)));
    cross(&mut rig, begun + 80, |_| {});
    let (own, others) = (own(&mut rig), seen(&mut rig));
    let crossings = rig.crossings - begun;
    let struck: u32 = (0..rig.players.len())
        .map(|at| Sorted::of(&rig, at).struck.times)
        .sum();
    let is_smooth = |own: &Own| own.frames > 1000 && own.step_m < STEP_M;
    rig.end(
        probes,
        "crossings in a fight",
        "nothing jumps when creatures strike the players on their way through a doorway",
        crossings >= 80
            && struck > 0
            && own.iter().all(is_smooth)
            && others.iter().all(Seen::is_smooth),
        &format!("{crossings} crossings and {struck} corrections after a blow; the own characters: {own:.3?}; the others: {others:.3?}"),
    );
}

fn on_threads(probes: &mut Probes) {
    /// Where the players walk to behind the doorway. `cross` alone would stop
    /// them 40 units behind it. A creature can stand 162 units from there, and
    /// an enemy within 200 units keeps a character in the first cell
    /// (`Band::keeps`), so the players could wait there forever. An attack
    /// keeps a character up to 160 units from the doorway. At this place
    /// nothing keeps them, and they still go through (`Portal::passed`).
    const FAR: f32 = DOOR + 220.0;
    let mut rig = gather(conditions(125, 30, 8, 3), &Player::on_threads());
    fight(&mut rig, 10);
    let begun = rig.crossings;
    cross(&mut rig, begun + 20, |players| {
        for player in players {
            player.goal = player.goal.map(|goal| if goal > DOOR { FAR } else { goal });
        }
    });
    let crossings = rig.crossings - begun;
    let stays = rig.players.iter().all(|player| player.ended.is_none());
    let lost = rig
        .players
        .iter()
        .any(|player| player.client.threads_lost());
    let plays: Vec<String> = rig.players.iter().map(Player::mismatches).collect();
    rig.end(
        probes,
        "a fight with the threads of the game",
        "on a bad connection nobody is removed, no thread dies, and every snapshot has the check that the host sent with it",
        stays && !lost && crossings >= 20,
        &format!("{crossings} crossings; predictions that differ: {plays:?}"),
    );
}
