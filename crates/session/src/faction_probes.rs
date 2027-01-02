//! Checks of the functions of `kjk.faction@1`: a WebAssembly module and a script use each of
//! them in a running world with two players, and both have to get the same answers.

use std::path::PathBuf;
use std::sync::Arc;

use fmt_odyssey::dlg::Dlg;
use fmt_odyssey::gff::{GffField, GffStruct, GffValue, LocString};
use record::parse_record_toml;
use script_ncs::vm::ObjectId;
use sim::module::{ObjectData, ObjectKind, Placement};
use sim::probe::mod_game::Game;
use sim::probe::{Checks, check};
use sim::script::dialogue::Start;
use sim::script::factions::FactionLedger;
use sim_core::cold_cx::{KvSync, KvValue};

use crate::interop_probes::{Modules, Scratch, opened};

/// The factions of a city.
const CITY: &str = r#"
schema = 1
[[records]]
record = "city:faction/watch"
[records.fields]
name = "City Watch"
can_pardon = true
[records.fields.ranks.recruit]
rank = 0
title = "Recruit"
[records.fields.ranks.guard]
rank = 1
title = "Guard"
min_fame = 100
max_infamy = 10
[records.fields.ranks.captain]
rank = 2
title = "Captain"
min_fame = 500

[[records]]
record = "city:faction/smugglers"
[records.fields]
name = "Smugglers"
default_relations = { "city:faction/watch" = -800 }
[records.fields.ranks.runner]
rank = 0
title = "Runner"
"#;

/// What both mods declare. Players in different groups leave each other alone, and each has a
/// reputation of their own. A duel starts without a question to the players.
const SECTIONS: &str = r#"
[session]
players = "neutral"
agreements = "free"
[session.belongs_to]
reputation = "character"
[events.subscribe]
"test.*" = true
"faction.*" = true
"relation.*" = true
"change.refused" = true
"#;

/// The same uses as those of the guest `arbiter`, as a script.
const SCRIPT: &str = r#"
const WATCH = "city:faction/watch";
const SMUGGLERS = "city:faction/smugglers";
const GUILD = "judge:faction/guild";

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

fn has(who, fame, infamy) {
    let found = faction_reputation(who, WATCH);
    found.fame == fame && found.infamy == infamy
}

fn first(a, b) {
    let checks = [
        has(a, 0, 0),
        faction_relation(WATCH, SMUGGLERS) == -800,
        faction_relation(WATCH, "city:faction/none") == (),
        faction_rank(a, WATCH) == (),
        list_actor_factions(a).len() == 0,
        relation_of(a, b) == "friend",
        relation_of(a, a) == "itself",
        may_hurt(a, b) == false && may_hurt(a, 999999) == (),
        list_agreements(a).len() == 0,
        read_wanted(b, WATCH) == (),
        read_group(a) == 0 && read_group(999999) == (),
    ];
    add_faction_membership(a, WATCH, 0);
    add_reputation(a, WATCH, 100, 0);
    add_fame(a, WATCH, 200);
    add_infamy(a, WATCH, 20);
    set_faction_relation(WATCH, SMUGGLERS, 600);
    start_agreement(1, "duel", a, b, #{ seconds: 3600, metres: 500, health_percent: 10 });
    set_wanted(b, WATCH, 500);
    set_group(b, 3);
    create_faction(GUILD, "Guild", SMUGGLERS);
    // These are refused: too little fame, a rank that does not exist, no member, an agreement
    // that does not exist, and a faction that the script did not make.
    add_faction_membership(b, WATCH, 2);
    add_faction_membership(b, WATCH, 9);
    set_faction_rank(b, WATCH, 0);
    end_agreement(9);
    remove_faction(WATCH);
    count(checks)
}

fn second(a, b) {
    let members = list_actor_factions(a);
    let agreements = list_agreements(a);
    let one = agreements[0];
    let checks = [
        has(a, 300, 20),
        has(b, 0, 0),
        faction_relation(WATCH, SMUGGLERS) == 600,
        faction_rank(a, WATCH) == 0,
        members.len() == 1 && members[0].faction == WATCH && members[0].rank == 0,
        relation_of(a, b) == "enemy",
        may_hurt(a, b) == true,
        agreements.len() == 1 && one.side_a == a && one.side_b == b && one.number == 1,
        one.seconds == 3600 && one.metres == 500 && one.health_percent == 10,
        one.kind == "duel" && one.by == "judge",
        read_wanted(b, WATCH) == 500,
        read_group(b) == 3,
        faction_relation(GUILD, WATCH) == -800,
    ];
    pardon(a, WATCH);
    set_faction_rank(a, WATCH, 1);
    end_agreement(1);
    clear_wanted(b, WATCH);
    set_safe_zone(a, 5);
    set_protected(b, true);
    set_disguise(a, SMUGGLERS);
    add_faction_membership(a, GUILD, 0);
    count(checks)
}

fn third(a, b) {
    let members = list_actor_factions(a);
    let checks = [
        has(a, 300, 0),
        faction_rank(a, WATCH) == 1,
        list_agreements(a).len() == 0,
        read_wanted(b, WATCH) == (),
        relation_of(a, b) == "neutral",
        may_hurt(a, b) == false,
        members.len() == 2,
        members.some(|own| own.faction == GUILD),
    ];
    remove_faction(GUILD);
    remove_faction_membership(a, WATCH);
    set_safe_zone(a, 0);
    set_protected(b, false);
    clear_disguise(a);
    set_group(b, 0);
    count(checks)
}

fn fourth(a, b) {
    count([
        list_actor_factions(a).len() == 0,
        relation_of(a, b) == "friend",
        faction_relation(GUILD, WATCH) == (),
    ])
}

fn on_event(ctx) {
    let a = ctx.actors[0];
    let b = ctx.actors[1];
    switch ctx.topic {
        "test.first" => kv_set(ctx.topic, first(a, b)),
        "test.second" => kv_set(ctx.topic, second(a, b)),
        "test.third" => kv_set(ctx.topic, third(a, b)),
        "test.fourth" => kv_set(ctx.topic, fourth(a, b)),
        "change.refused" => add(ctx.data.reason),
        _ => add(ctx.topic),
    }
}
"#;

const TESTS: [&str; 4] = ["test.first", "test.second", "test.third", "test.fourth"];
/// How many answers of each test have to be right.
const WANTED: [i64; 4] = [11, 13, 8, 3];

/// What the mods hear, and how often.
const HEARD: [(&str, i64); 18] = [
    ("faction.membership.changed", 4),
    ("faction.reputation.changed", 4),
    ("faction.rank.changed", 1),
    ("faction.relation.changed", 1),
    ("faction.created", 1),
    ("faction.removed", 1),
    ("faction.disguise.changed", 2),
    ("relation.agreement.started", 1),
    ("relation.agreement.ended", 1),
    ("relation.wanted.changed", 2),
    ("relation.group.changed", 2),
    ("relation.safe_zone.changed", 2),
    ("relation.protected.changed", 2),
    ("reputation", 1),
    ("rank", 1),
    ("member", 1),
    ("number", 1),
    ("name", 1),
];

/// Gives a level the factions of the games and those of the city.
fn city() -> Result<impl Fn(sim::Level) -> sim::Level, String> {
    let records = parse_record_toml(CITY, "city")?;
    let records = faction_builtin::records()?.with(&[("city".to_string(), records)])?;
    let catalog =
        faction_builtin::catalog(&records).map_err(|problems| record::list_problems(&problems))?;
    let catalog = Arc::new(catalog);
    Ok(move |level: sim::Level| level.with_faction_records(Arc::clone(&catalog)))
}

/// Uses all functions with the mod `id`, and gives what came of it.
fn uses(id: &str, root: PathBuf) -> Result<(bool, String), String> {
    let on = city()?;
    let mods = Arc::new(opened(&[root])?);
    let mut game = Game::with_mods_on(2, mods, on)?;
    let (a, b) = (game.players[0], game.players[1]);
    game.steps(2);
    for topic in TESTS {
        game.tell(topic, &[], [Some(a), Some(b)]);
        game.steps(3);
    }
    let int = |key: &str| match game.world.mod_kv().get(id, KvSync::AuthorityOnly, key) {
        Some(KvValue::Int(value)) => *value,
        _ => 0,
    };
    let good = TESTS.map(int);
    let heard = HEARD.map(|(what, _)| (what, int(what)));
    let ledger: &FactionLedger = &game.world.script_state().mods.factions;
    // What is left is the fame, and what the watch and the smugglers think of each other.
    let left = (
        ledger.reputations.len(),
        ledger.relations.len(),
        ledger.members.len() + ledger.wanted.len() + ledger.agreements.len(),
        ledger.groups.len()
            + ledger.made.len()
            + ledger.safe_zones.len()
            + ledger.protected.len()
            + ledger.disguises.len(),
    );
    let costs = game.world.mod_costs();
    let cost = costs.into_iter().find(|cost| cost.mod_id == id);
    let fault = cost.and_then(|cost| cost.events.last_fault);
    let heard_text = heard
        .map(|(what, times)| format!("{what} {times}"))
        .join(", ");
    let said = format!(
        "{good:?} of {WANTED:?} answers are right (the last wrong one is {}). It heard {heard_text}. {left:?} rows are left. The last fault is {}.",
        int("wrong"),
        fault.as_deref().unwrap_or("none")
    );
    Ok((
        good == WANTED && heard == HEARD && left == (1, 1, 0, 0),
        said,
    ))
}

fn module(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let bytes = std::fs::read(&modules.arbiter)
        .map_err(|why| format!("{}: {why}", modules.arbiter.display()))?;
    let manifest = format!(
        r#"tier = 1
[requires]
interfaces = ["kjk.store@1", "kjk.interop@1", "kjk.faction@1"]
[capabilities]
wasm = true
kv = true
[kv]
max_bytes = 2048
max_keys = 32
all_peers_max_bytes = 256
{SECTIONS}
[wasm]
module = "arbiter.wasm"
[wasm.hooks]
kjk_on_event = 0
"#
    );
    uses(
        "arbiter",
        scratch.with("arbiter", &manifest, &[("arbiter.wasm", &bytes)])?,
    )
}

fn script(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = |interfaces: &str| {
        format!(
            "[requires]\ninterfaces = [{interfaces}]\n[scripts]\nentry = \"main.rhai\"\n{SECTIONS}"
        )
    };
    let all = manifest(r#""kjk.store@1", "kjk.faction@1""#);
    let (is_right, said) = uses("judge", scratch.script("judge", &all, SCRIPT)?)?;
    let without = manifest(r#""kjk.store@1""#);
    let (_, refused) = uses("silent", scratch.script("silent", &without, SCRIPT)?)?;
    let fault = refused.split("The last fault is").nth(1).unwrap_or("none");
    Ok((
        is_right && fault.contains("kjk.faction@1"),
        format!("{said} A script that does not name the interface gets this fault:{fault}"),
    ))
}

/// A script that lets the first player join the watch and answers a condition of a conversation.
const GREETER: &str = r#"
const WATCH = "city:faction/watch";

fn on_event(ctx) {
    add_faction_membership(ctx.actors[0], WATCH, 0);
    add_fame(ctx.actors[0], WATCH, 300);
}

fn on_dialog_cond(ctx) {
    ctx.speaker != ctx.listener
        && faction_rank(ctx.listener, WATCH) == 0
        && faction_reputation(ctx.listener, WATCH).fame == 300
}
"#;

/// A conversation that begins with the line 0 when the condition `is_watch` holds, and else with
/// the line 1. The player can answer both. A line without an answer is only spoken, and no
/// conversation opens.
fn greeting() -> Dlg {
    let of = |fields: Vec<(&str, GffValue)>| GffStruct {
        id: 0,
        fields: (fields.into_iter())
            .map(|(label, value)| GffField {
                label: label.as_bytes().to_vec(),
                value,
            })
            .collect(),
    };
    let text = |text: &str| {
        let text = LocString {
            strref: u32::MAX,
            strings: vec![(0, text.as_bytes().to_vec())],
        };
        ("Text", GffValue::LocString(text))
    };
    let link = |index: u32, condition: &str| {
        of(vec![
            ("Index", GffValue::Dword(index)),
            ("Active", GffValue::ResRef(condition.as_bytes().to_vec())),
        ])
    };
    let line = |line: &str| {
        let replies = GffValue::List(vec![link(0, "")]);
        of(vec![text(line), ("RepliesList", replies)])
    };
    let lines = ["Welcome back, recruit.", "Who are you?"].map(line);
    let reply = of(vec![text("Goodbye.")]);
    Dlg::read(&of(vec![
        ("EntryList", GffValue::List(lines.to_vec())),
        ("ReplyList", GffValue::List(vec![reply])),
        (
            "StartingList",
            GffValue::List(vec![link(0, "is_watch"), link(1, "")]),
        ),
    ]))
}

/// A clerk greets a member of the watch in another way than somebody else. The script of a mod
/// answers the condition of the conversation with the rank and the fame of the player who talks.
fn greets(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = "[requires]\ninterfaces = [\"kjk.faction@1\"]\n[scripts]\nentry = \"main.rhai\"\nconditions = [\"is_watch\"]\n[session.belongs_to]\nreputation = \"character\"\n[events.subscribe]\n\"test.join\" = true\n";
    let root = scratch.script("greeter", manifest, GREETER)?;
    let with_city = city()?;
    let mut lines = Vec::new();
    for seat in 0..2 {
        let mods = Arc::new(opened(std::slice::from_ref(&root))?);
        let mut clerk = 0;
        let on = |level: sim::Level| {
            let level = with_city(level);
            let (Some(module), Some(scripts)) = (level.module(), level.scripts()) else {
                return level;
            };
            let mut module = (**module).clone();
            let scripts = (**scripts).clone().with_dialogue("greeting", greeting());
            let at = module.entry.position;
            clerk = module.placements.len() as u32;
            module.placements.push(Placement::Own(ObjectData {
                sheet: Some(sim::combat::Sheet::dev_soldier()),
                ..ObjectData::bare(ObjectKind::Creature, "clerk", [at[0], at[1] + 2.0, at[2]])
            }));
            level.with_module(module).with_scripts(scripts)
        };
        let mut game = Game::with_mods_on(2, mods, on)?;
        game.steps(2);
        game.tell("test.join", &[], [Some(game.players[0]), None]);
        game.steps(3);
        let place = sim::Kind::Object(ObjectKind::Creature, clerk);
        let clerk = game.last.entities.iter().find(|one| one.kind == place);
        let clerk = ObjectId(clerk.ok_or("the clerk is not there")?.id.0);
        let player = ObjectId(game.players[seat].0);
        let mut state = game.world.script_state().clone();
        state.talk.asked.push(Start {
            owner: clerk,
            pc: player,
            asker: player,
            partner: ObjectId::INVALID,
            dialog: "greeting".to_string(),
            bark: false,
            cue: None,
            after_talk: None,
        });
        game.world.set_script_state(state);
        game.steps(2);
        let talks = &game.world.script_state().talk.conversations;
        lines.push(talks.first().map(|talk| (talk.entry, talk.pc == player)));
    }
    Ok((
        lines == [Some((0, true)), Some((1, true))],
        format!(
            "the first line for a member and for somebody else, and whether that player talks: {lines:?}"
        ),
    ))
}

/// A check that needs a folder for its mods. It says whether everything is right and what it saw.
type Uses<'a> = dyn Fn(&Scratch) -> Result<(bool, String), String> + 'a;

/// The checks of the group "mod factions".
pub fn probes(modules: &Modules) -> Checks {
    let of = |uses: &Uses<'_>| {
        let scratch = Scratch::new("factions")?;
        let (is_good, said) = uses(&scratch)?;
        check(is_good, said)
    };
    vec![
        (
            "what a module does with factions",
            of(&|scratch| module(scratch, modules)),
        ),
        ("what a script does with factions", of(&script)),
        ("a conversation that knows the ranks", of(&greets)),
    ]
}
