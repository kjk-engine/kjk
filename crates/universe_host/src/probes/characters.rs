//! Guests who bring characters of their own (`Action::MakeCharacter`) into a
//! session in which the players are in different places.

use net::probes::Probes;
use sim::action::Action;
use sim::creation::Creation;
use sim::probe::character::{character, classes};
use sim::{Level, Seat, Snapshot, persona};

use super::Session;
use super::rig::{Rig, Setup};
use super::sessions::{A, B, bad_link};

pub const SESSIONS: &[Session] = &[("guests with characters of their own", own)];

/// The hit points of a character at the first level of the checks' class.
const FIRST_HP: i32 = 10;

/// What a player's character is in a snapshot: its name, its level and its most
/// hit points.
fn who(world: &Snapshot, seat: u8) -> Option<(String, u8, i32)> {
    let sheet = world.body(Seat(seat))?.sheet?;
    let name = persona::of(&world.personas, Seat(seat)).map(|own| own.name.clone());
    Some((
        name.unwrap_or_else(String::new),
        sheet.level,
        sheet.max_hp.into(),
    ))
}

fn own(probes: &mut Probes) {
    let mut setup = Setup::row(4, bad_link(), &[(4, 0), (4, 0)]);
    // Scripts run only in a level that comes from a module. This one is empty,
    // and its players begin where the other sessions begin.
    let ground = sim::determinism::proving_ground();
    let module = ground.module().expect("the proving ground has a module");
    let module = sim::module::ModuleData {
        entry: sim::module::Spot {
            position: super::rig::SPAWN,
            yaw: 0.0,
        },
        placements: Vec::new(),
        module_scripts: Vec::new(),
        area_scripts: Vec::new(),
        ..(**module).clone()
    };
    for planned in &mut setup.cells {
        let library = sim::probe::library_of([], Default::default()).with_classes(classes());
        planned.level = Level::arena()
            .with_module(module.clone())
            .with_scripts(library);
    }
    let mut rig = Rig::new(setup, |_| {});
    rig.gather(4);
    for seat in 0..4 {
        rig.wait_live(seat, B);
    }
    // The players of a module begin in a formation, so each one walks into its
    // lane first.
    for guest in &mut rig.guests {
        guest.goal = Some(-100.0);
    }
    rig.run(3.0);
    let begun = rig.world(A).and_then(|world| who(world, 1));
    let ask = |rig: &mut Rig, seat: usize, creation: Creation| {
        let action = Action::MakeCharacter(Box::new(creation));
        rig.guests[seat].client.act(action);
        rig.run(1.0);
    };
    // The second player asks for scores that nobody can buy, and then for a
    // character that can be made. It cannot make another one after that.
    let mut cheat = character("Cheat");
    cheat.abilities = [18; 6];
    ask(&mut rig, 1, cheat);
    let refused = rig.world(A).and_then(|world| who(world, 1)) == begun;
    ask(&mut rig, 1, character("Mira"));
    ask(&mut rig, 1, character("Again"));
    // The first player's character is the host's.
    ask(&mut rig, 0, character("Nobody"));
    // The third one does it in the other cell, and the fourth one never does.
    rig.walk(2, B);
    ask(&mut rig, 2, character(&"Long name ".repeat(9)));
    rig.walk(1, B);
    rig.walk(2, A);
    rig.run(1.0);
    let found: Vec<_> = [(0, A), (1, B), (2, A), (3, A)]
        .into_iter()
        .map(|(seat, cell)| rig.world(cell).and_then(|world| who(world, seat)))
        .collect();
    // Every cell knows every name.
    let known = [A, B].map(|cell| {
        let world = rig.world(cell);
        world.map_or(Vec::new(), |world| {
            let names = world.personas.iter().map(|own| own.name.clone());
            names.collect::<Vec<_>>()
        })
    });
    let long: String = "Long name ".repeat(9).chars().take(32).collect();
    let is_made = |at: usize, name: &str| found[at] == Some((name.into(), 1, FIRST_HP));
    let is_as_begun = |at: usize| found[at].as_ref().map(|own| (own.1, own.2));
    let plain = begun.as_ref().map(|own| (own.1, own.2));
    let names = known[0] == ["Mira".to_string(), long.clone()] && known[0] == known[1];
    rig.end(
        probes,
        "guests with characters of their own",
        "a guest makes one character by the rules of a new game, and keeps it in every cell",
        refused
            && is_made(1, "Mira")
            && is_made(2, &long)
            && is_as_begun(0) == plain
            && is_as_begun(3) == plain
            && names,
        &format!("scores that nobody can buy were refused: {refused}; the characters are {found:?}; the cells know {known:?}"),
    );
}
