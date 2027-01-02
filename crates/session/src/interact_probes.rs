//! Checks of the functions of `kjk.interact@1`: a WebAssembly module and a script use each of
//! them in a running world with two players, and both have to get the same answers.

use std::path::PathBuf;
use std::sync::Arc;

use sim::probe::mod_game::Game;
use sim::probe::{Checks, check};
use sim_core::cold_cx::{KvSync, KvValue};

use crate::interop_probes::{Modules, Scratch, opened};

const SUBSCRIBES: &str = r#"
[events.subscribe]
"test.*" = true
"actor.*" = true
"change.refused" = true
"#;

/// The same uses as those of the guest `warden`, as a script. A script has no function that runs
/// in every tick for its characters, so the two events of a move are what it goes by.
const SCRIPT: &str = r#"
const FLAGS = ["lock_move", "lock_turn", "invulnerable"];

fn add(key) {
    let before = kv_get(key);
    kv_set(key, if before == () { 1 } else { before + 1 });
}

fn count(checks) {
    let good = 0;
    for (is_good, nth) in checks {
        if is_good { good += 1; } else { kv_set("wrong", nth + 1); }
    }
    good
}

fn paired(actor, target) {
    #{
        actor: actor,
        target: target,
        forward: -0.9,
        facing: "same_way",
        duration_ms: 400,
        actor_animation: "ja:BOTH_KYLE_PA_1",
        target_animation: "ja:BOTH_PLAYER_PA_1",
        flags: FLAGS,
    }
}

fn square(a, b) {
    let x = a.x - b.x;
    let y = a.y - b.y;
    let z = a.z - b.z;
    x * x + y * y + z * z
}

fn first(a, b) {
    let one = read_actor_state(a);
    let other = read_actor_state(b);
    let checks = [
        read_actor_hold(a) == (),
        read_actor_hold(999999) == (),
        read_actor_state(999999) == (),
        one.alive && one.vitality == one.most_vitality,
        square(one, other) < 9.0 && square(one, other) > 0.0 && one.vitality > 1,
        list_near(a, 3) == [b],
        list_near(a, 0.1).len() == 0,
        has_noticed(a, b) && !has_noticed(a, 999999),
    ];
    // These are refused: an animation that does not exist, a move of one character with itself,
    // a character that is awake, stealth without a stealth unit, and a blow against a friend.
    let unknown = paired(a, b);
    unknown.actor_animation = "ja:BOTH_NOTHING";
    begin_paired_action(unknown);
    begin_paired_action(paired(a, a));
    wake_actor(a);
    set_stealth(b, true, false);
    deal_blow(a, b, 1, true);
    begin_paired_action(paired(a, b));
    count(checks)
}

fn is_held_with(hold, partner) {
    hold.held && hold.partner == partner && hold.is_mine && !hold.unconscious
        && hold.hold_left_ms >= 300 && hold.hold_left_ms < 400
        && hold.unconscious_left_ms == () && hold.flags == FLAGS
}

fn second(a, b) {
    let one = read_actor_state(a);
    let turned = one.yaw - read_actor_state(b).yaw;
    let checks = [
        is_held_with(read_actor_hold(a), b),
        is_held_with(read_actor_hold(b), a),
        one.held && turned > -1.0 && turned < 1.0,
    ];
    cancel_actor_lock(b);
    set_stealth(a, true, true);
    emit_noise(a, 0, 0, 0, 5);
    count(checks)
}

fn third(a, b) {
    let checks = [
        read_actor_hold(a) == (),
        read_actor_hold(b) == (),
    ];
    set_stealth(a, false, false);
    set_unconscious(b, 5000, true);
    count(checks)
}

fn fourth(b) {
    let hold = read_actor_hold(b);
    let left = hold.unconscious_left_ms;
    let state = read_actor_state(b);
    let checks = [
        hold.unconscious && !hold.held && !hold.is_mine && hold.partner == ()
            && left >= 4900 && left < 5000 && hold.flags.len() == 0,
        state.unconscious && !state.alive && !state.held && !state.stealth,
    ];
    wake_actor(b);
    count(checks)
}

fn on_event(ctx) {
    let a = ctx.actors[0];
    let b = ctx.actors[1];
    switch ctx.topic {
        "test.first" => kv_set(ctx.topic, first(a, b)),
        "test.second" => kv_set(ctx.topic, second(a, b)),
        "test.third" => kv_set(ctx.topic, third(a, b)),
        "test.fourth" => kv_set(ctx.topic, fourth(b)),
        "test.fifth" => kv_set(ctx.topic, count([read_actor_hold(b) == ()])),
        "change.refused" => add(ctx.data.reason),
        _ => add(ctx.topic),
    }
}
"#;

const TESTS: [&str; 5] = [
    "test.first",
    "test.second",
    "test.third",
    "test.fourth",
    "test.fifth",
];
/// How many answers of each test have to be right.
const WANTED: [i64; 5] = [8, 3, 2, 2, 1];

/// What the mods hear, and how often. The last three are the reasons of the changes that are
/// refused.
const HEARD: [(&str, i64); 8] = [
    ("actor.held", 1),
    ("actor.released", 1),
    ("actor.unconscious", 1),
    ("actor.woke", 1),
    ("actor.stealth.changed", 2),
    ("not_now", 3),
    ("animation", 1),
    ("rules", 1),
];

/// What came of the uses of one mod.
struct Used {
    is_right: bool,
    /// How often `kjk_actor_tick` ran for the character, and how often a move held it then.
    ticks: [i64; 2],
    said: String,
    fault: String,
}

/// Uses all functions with the mod `id`, and gives what came of it.
fn uses(id: &str, root: PathBuf) -> Result<Used, String> {
    let mods = Arc::new(opened(&[root])?);
    let mut game = Game::with_mods_on(2, mods, |level| level)?;
    let (a, b) = (game.players[0], game.players[1]);
    game.steps(2);
    for topic in TESTS {
        game.tell(topic, &[], [Some(a), Some(b)]);
        game.steps(5);
    }
    let int = |key: &str| match game.world.mod_kv().get(id, KvSync::AuthorityOnly, key) {
        Some(KvValue::Int(value)) => *value,
        _ => 0,
    };
    let good = TESTS.map(int);
    let heard = HEARD.map(|(what, _)| (what, int(what)));
    let costs = game.world.mod_costs();
    let cost = costs.into_iter().find(|cost| cost.mod_id == id);
    let fault = cost.and_then(|cost| cost.events.last_fault);
    let fault = fault.as_deref().unwrap_or("none").to_string();
    let texts = heard.map(|(what, times)| format!("{what} {times}"));
    Ok(Used {
        is_right: good == WANTED && heard == HEARD,
        ticks: ["ticks", "held ticks"].map(int),
        said: format!(
            "{good:?} of {WANTED:?} answers are right (the last wrong one is {}). It heard {}. The last fault is {fault}.",
            int("wrong"),
            texts.join(", ")
        ),
        fault,
    })
}

fn module(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let bytes = std::fs::read(&modules.warden)
        .map_err(|why| format!("{}: {why}", modules.warden.display()))?;
    let manifest = format!(
        r#"tier = 1
[requires]
interfaces = ["kjk.store@1", "kjk.interop@1", "kjk.interact@1"]
[capabilities]
wasm = true
kv = true
components = true
[kv]
max_bytes = 2048
max_keys = 32
all_peers_max_bytes = 256
[components.mark]
size = 4
sync = "authority_only"
{SUBSCRIBES}
[wasm]
module = "warden.wasm"
[wasm.hooks]
kjk_on_event = 0
kjk_actor_tick = 0
[wasm.actors]
components = ["mark"]
"#
    );
    let root = scratch.with("warden", &manifest, &[("warden.wasm", &bytes)])?;
    let used = uses("warden", root)?;
    let [ticks, held] = used.ticks;
    Ok((
        used.is_right && ticks == 18 && held == 6,
        format!(
            "{} `kjk_actor_tick` ran {ticks} times for the character with the component of the mod, and a move held the character in {held} of those ticks.",
            used.said
        ),
    ))
}

fn script(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = |interfaces: &str| {
        format!(
            "[requires]\ninterfaces = [{interfaces}]\n[scripts]\nentry = \"main.rhai\"\n{SUBSCRIBES}"
        )
    };
    let all = manifest(r#""kjk.store@1", "kjk.interact@1""#);
    let used = uses("jailer", scratch.script("jailer", &all, SCRIPT)?)?;
    let without = manifest(r#""kjk.store@1""#);
    let fault = uses("silent", scratch.script("silent", &without, SCRIPT)?)?.fault;
    Ok((
        used.is_right && fault.contains("kjk.interact@1"),
        format!(
            "{} A script that does not name the interface gets this fault: {fault}",
            used.said
        ),
    ))
}

/// A check that needs a folder for its mods. It says whether everything is right and what it saw.
type Uses<'a> = dyn Fn(&Scratch) -> Result<(bool, String), String> + 'a;

/// The checks of the group "mod interactions".
pub fn probes(modules: &Modules) -> Checks {
    let of = |uses: &Uses<'_>| {
        let scratch = Scratch::new("interactions")?;
        let (is_good, said) = uses(&scratch)?;
        check(is_good, said)
    };
    vec![
        (
            "what a module does to characters",
            of(&|scratch| module(scratch, modules)),
        ),
        ("what a script does to characters", of(&script)),
    ]
}
