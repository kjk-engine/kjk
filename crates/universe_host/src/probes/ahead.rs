//! What a player sees of its own character. The game's client moves it ahead of
//! the host, also through a doorway, and corrects it when the host disagrees.

use net::probes::Probes;
use net::session::probes::conditions;
use sim::combat::sheet::Sheet;
use sim::interest::AddedInterest;
use sim::{Seat, buttons};

use super::Session;
use super::drawn::Own;
use super::player::Player;
use super::players::{cross, wait_ready};
use super::rig::{Rig, Setup};
use super::sessions::{A, B, DOOR};

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[
    ("200 crossings of the own character", crossings),
    ("a fight at a doorway", fights),
];

/// A character that runs goes less than 4 cm in a frame. The rest is for a
/// correction that the client hides, and for a clock that catches up.
const STEP_M: f64 = 0.1;
/// The largest correction that is allowed, in metres.
const CORRECTION_M: f64 = 0.25;

/// Two cells with a doorway, and a link with a round trip of 250 ms.
fn far_away(seats: u8, wanderers: u32) -> Setup {
    let cells = [(wanderers, 500); 2];
    Setup::row(seats, conditions(125, 10, 1, 1), &cells)
}

/// What the players saw of their own characters since the last call.
fn own(rig: &mut Rig) -> Vec<Own> {
    let players = rig.players.iter_mut();
    players
        .map(|player| std::mem::take(&mut player.drawn.own))
        .collect()
}

fn crossings(probes: &mut Probes) {
    let mut rig = Rig::new(far_away(2, 4), |_| {});
    rig.gather_players(2, &Player::config());
    for seat in 0..2 {
        wait_ready(&mut rig, seat, &[A, B]);
    }
    // At first the players are in each other's way.
    cross(&mut rig, 4, |_| {});
    own(&mut rig);
    cross(&mut rig, 404, |_| {});
    let seen = own(&mut rig);
    let crossings = rig.crossings;
    let smooth =
        |own: &Own| own.step_m < STEP_M && own.correction_m < CORRECTION_M && own.frames > 1000;
    let snapped = |player: &Player| player.client.stats().snapped;
    let snapped: Vec<u64> = rig.players.iter().map(snapped).collect();
    let plays: Vec<String> = rig.players.iter().map(Player::mismatches).collect();
    rig.end(
        probes,
        "200 crossings of the own character",
        "with a round trip of 250 ms every frame has the character, it never jumps, and no correction is larger than 25 cm",
        crossings >= 404 && seen.iter().all(smooth) && snapped == [0, 0],
        &format!("{crossings} crossings of 2 players; {seen:.3?}; predictions that differ: {plays:?}"),
    );
}

/// A player attacks an enemy with a lightsaber for 20 seconds. The enemy stands
/// behind a doorway, and the player goes into the doorway and out of it all the
/// time. If it is not `open`, it is the same fight without a way through.
/// Returns the corrections, and what the player saw.
fn fight(open: bool, probes: &mut Probes) -> (u64, Own) {
    const ENEMY: [f32; 3] = [DOOR + 30.0, 0.0, 40.0];
    const ROUNDS: usize = 10;
    let mut setup = far_away(1, 2);
    setup.sheet = Sheet::dev_jedi();
    setup.portals[0].open = open;
    // The client has both cells in both fights.
    setup.added = AddedInterest {
        windows: [(Seat(0), vec![A, B])].into(),
        ..AddedInterest::default()
    };
    let mut rig = Rig::new(setup, |universe| {
        let enemy = universe.spawn_npc_in_cell(A, "ENEMY", "n_enemy", ENEMY, 400, 1);
        enemy.expect("the cell has ids left");
    });
    rig.gather_players(1, &Player::config());
    wait_ready(&mut rig, 0, &[A, B]);
    rig.players[0].held.buttons = buttons::ATTACK;
    rig.players[0].goal = Some(DOOR - 40.0);
    rig.run(3.0);
    own(&mut rig);
    let before = rig.players[0].client.stats().corrections;
    let mut attacks = 0;
    for round in 0..ROUNDS {
        rig.players[0].goal = Some(DOOR + [10.0, -40.0][round % 2]);
        rig.run(2.0);
        let world = rig.world(A).expect("the cell runs");
        let fighter = world.body(Seat(0)).and_then(|body| body.fighter);
        attacks += usize::from(fighter.is_some_and(|one| !one.saber.current_move.idle()));
    }
    let corrections = rig.players[0].client.stats().corrections - before;
    let seen = own(&mut rig).remove(0);
    let crossings = rig.crossings;
    let plays = rig.players[0].mismatches();
    rig.end(
        probes,
        if open {
            "a fight at a doorway"
        } else {
            "a fight at a closed doorway"
        },
        "the character stays in its cell while it attacks",
        crossings == 0 && attacks == ROUNDS && seen.frames > 1000,
        &format!("{corrections} corrections; {seen:.3?}; {crossings} crossings; it attacked at the end of {attacks} of {ROUNDS} walks; predictions that differ: {plays}"),
    );
    (corrections, seen)
}

fn fights(probes: &mut Probes) {
    let [(there, seen), (elsewhere, _)] = [true, false].map(|open| fight(open, probes));
    probes.check(
        "sessions with cells: corrections in a fight at a doorway",
        "not more than in the same fight without a way through",
        there <= elsewhere && seen.correction_m < CORRECTION_M,
        format!("{there} corrections, and {elsewhere} without a way through"),
    );
}
