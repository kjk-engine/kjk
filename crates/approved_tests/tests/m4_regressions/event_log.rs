//! The log of everything that happened in a recorded game (`sim::event_log`), which
//! `kjk mod audit` writes, and the events that a host keeps (`SimWorld::keep_mod_events`).

use std::sync::Arc;

use sim::event_log::{LogActor, LogEntry, LogFilter, LogPayload};
use sim::hooks::{Hooks, ModHooks};
use sim::probe::mod_game::Game;
use sim::{
    CellId, Command, Level, Recorder, Recording, Seat, SimId, SnapshotHash, StepReason, TickInput,
    Universe, UniverseRecording, WorldConfig,
};
use sim_core::UniverseId;
use sim_core::campaign::{Request, Trade};
use sim_core::cold_cx::ColdCx;
use sim_core::systems::{Cadence, Called, Cursor, System, SystemHook, Work};

const MOD: &str = "quiet.mod";
const TICK_MS: u32 = 8;
const TICKS: u64 = 250;
/// When the mod asks for a trade, and how often it sends an event.
const TRADES_AT: u64 = 20;
const SENDS_EVERY: u64 = 100;

/// A mod that asks for a trade and sends events, and that listens to nothing.
struct Quiet {
    actor: SimId,
}

impl SystemHook for Quiet {
    fn run(&self, _: Work, _: Cursor, _: u64, cx: &mut ColdCx<'_>) -> Called {
        let tick = cx.moment().tick;
        let mut done = Ok(());
        if tick == TRADES_AT {
            done = cx.request(Request::Trade(Trade {
                number: 7,
                actor: self.actor,
                legs: Vec::new(),
            }));
        }
        if tick.is_multiple_of(SENDS_EVERY) {
            let (cell, actors) = (cx.moment().cell, [Some(self.actor), None]);
            let payload = format!("It is \"{tick}\"").into_bytes();
            let sent = cx.emit_event_in(tick, cell, actors, "quiet.mod.time".into(), payload);
            done = done.and(sent);
        }
        Called {
            fuel: 1_000,
            more: done.map(|()| None),
        }
    }
}

struct Profile {
    actor: SimId,
}

impl ModHooks for Profile {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        hooks.mod_ids.insert(0, MOD.to_string());
        hooks.systems.push(System {
            mod_index: 0,
            mod_id: MOD.to_string(),
            cadence: Cadence::EveryTick,
            run_in_dialogue: true,
            on_time_advance: false,
            hook: Arc::new(Quiet { actor: self.actor }),
        });
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x3C; 32]
    }
}

fn game() -> Game {
    let known = Game::with_mods(2, Arc::new(Profile { actor: SimId(0) })).expect("a game");
    let actor = known.players[0];
    Game::with_mods(2, Arc::new(Profile { actor })).expect("a game")
}

/// The same commands in every run.
fn input(tick: u64) -> TickInput {
    let mut input = TickInput::default();
    for seat in 0..2 {
        let forward = if tick % 50 < 25 { 127 } else { 0 };
        let command = Command {
            forward,
            ..Command::default()
        };
        input.insert(Seat(seat), command);
    }
    input
}

/// The hashes of the ticks, what the host kept, and the recording.
fn play(keeps: bool) -> (Vec<SnapshotHash>, Vec<(u64, String)>, Recording, Level) {
    let mut game = game();
    game.world.keep_mod_events(keeps);
    let level = game.world.level().clone();
    let start = game.world.snapshot();
    let mut recorder = Recorder::new(125, start.clone(), &level, 50, game.world.stance_ids())
        .with_script(game.world.script_state().clone());
    let (mut hashes, mut kept, mut last) = (Vec::new(), Vec::new(), start.clone());
    for tick in start.tick + 1..=start.tick + TICKS {
        let input = input(tick);
        last = sim::step(
            &mut game.world,
            tick,
            &input,
            TICK_MS,
            StepReason::Authority,
        );
        recorder.record(TICK_MS, &input, &last);
        hashes.push(last.hash());
        let events = game.world.take_mod_events().into_iter();
        kept.extend(events.map(|event| (event.tick, event.topic)));
    }
    (hashes, kept, recorder.finish(&last), level)
}

fn log(recording: &Recording, level: &Level, filter: &LogFilter) -> Vec<LogEntry> {
    let mut log = Vec::new();
    let rules = Arc::new(sim::RuleBook::defaults());
    let no_module = &mut |_: &sim::Announcement| Err("there is no other module".to_string());
    let end = recording.log_events(level, no_module, &rules, filter, &mut |entry| {
        log.push(entry);
    });
    end.expect("the replay is the same");
    log
}

#[test]
fn a_host_that_keeps_events_changes_nothing() {
    let (without, none, ..) = play(false);
    let (with, kept, ..) = play(true);
    assert!(without == with, "the state of the game is the same");
    assert!(none.is_empty(), "{none:?}");
    let count = |topic: &str| kept.iter().filter(|(_, of)| of.starts_with(topic)).count();
    assert_eq!(count("trade."), 1, "{kept:?}");
    assert_eq!(count("quiet.mod.time"), 2, "{kept:?}");
}

#[test]
fn the_log_of_a_recording_has_every_event() {
    // The host kept its events while it recorded, and also when it did not.
    let (_, kept, recording, level) = play(true);
    let everything = log(&recording, &level, &LogFilter::default());
    let said: Vec<(u64, String)> = (everything.iter())
        .map(|entry| (entry.tick, entry.topic.clone()))
        .collect();
    assert_eq!(said, kept);
    let (_, _, recording, level) = play(false);
    assert_eq!(log(&recording, &level, &LogFilter::default()), everything);

    let of_mod = LogFilter {
        sender: Some(MOD.to_string()),
        ..LogFilter::default()
    };
    let sent = log(&recording, &level, &of_mod);
    let [first, second] = sent.as_slice() else {
        panic!("{sent:?}");
    };
    let actor = game().players[0];
    assert_eq!((first.tick, second.tick), (100, 200));
    assert_eq!((first.cell, first.sender.as_str()), (CellId::ROOT, MOD));
    assert_eq!(first.payload, LogPayload::Text("It is \"100\"".to_string()));
    let who = LogActor {
        id: UniverseId::of(actor),
        name: "player 1".to_string(),
    };
    assert_eq!(first.actors, [Some(who), None]);

    let filters = [
        ("trade.*", None, 0..=u64::MAX, 1),
        ("trade.*", None, TRADES_AT + 5..=u64::MAX, 0),
        ("*", Some("Player 1"), 101..=u64::MAX, 1),
        ("quiet.mod.time", Some("nobody"), 0..=u64::MAX, 0),
    ];
    for (topic, actor, ticks, count) in filters {
        let filter = LogFilter {
            topics: vec![topic.to_string()],
            actor: actor.map(str::to_string),
            sender: None,
            ticks,
        };
        assert_eq!(log(&recording, &level, &filter).len(), count, "{filter:?}");
    }
}

#[test]
fn a_changed_recording_is_no_log() {
    let (_, _, mut recording, level) = play(false);
    recording.ticks[60].input = input(30);
    let rules = Arc::new(sim::RuleBook::defaults());
    let no_module = &mut |_: &sim::Announcement| Err("there is no other module".to_string());
    let end = recording.log_events(
        &level,
        no_module,
        &rules,
        &LogFilter::default(),
        &mut |_| {},
    );
    let broken = end.expect_err("the game went another way");
    assert!((60..=110).contains(&broken.tick), "{}", broken.tick);
}

#[test]
fn a_line_of_the_log_reads_well() {
    let entry = LogEntry {
        tick: 1_250,
        time_ms: 10_040,
        cell: CellId(3),
        topic: "character.died".to_string(),
        sender: "engine".to_string(),
        actors: [
            Some(LogActor {
                id: UniverseId(12),
                name: "n_rodian01".to_string(),
            }),
            Some(LogActor {
                id: UniverseId(9),
                name: String::new(),
            }),
        ],
        payload: LogPayload::Facts(vec![("tag".to_string(), "n_rodian01".to_string())]),
    };
    assert_eq!(
        entry.to_string(),
        "10.040 s  tick 1250  cell 3  character.died  actor n_rodian01 #12  other #9  \
         tag=n_rodian01"
    );
    assert_eq!(
        entry.json(),
        r#"{"tick":1250,"time_ms":10040,"cell":3,"topic":"character.died","sender":"engine","actors":[{"id":"12","name":"n_rodian01"},{"id":"9","name":""}],"facts":{"tag":"n_rodian01"}}"#
    );
    let bytes = LogEntry {
        payload: LogPayload::Bytes(vec![0, 255]),
        actors: [None, None],
        sender: "a\"b".to_string(),
        ..entry
    };
    assert!(bytes.to_string().ends_with("from a\"b  bytes 00ff"));
    assert!(
        bytes
            .json()
            .contains(r#""sender":"a\"b","actors":[null,null],"bytes":"00ff"}"#)
    );
}

#[test]
fn the_log_of_a_universe_has_the_events_of_its_cells() {
    let game = game();
    let level = game.world.level().clone();
    let config = WorldConfig {
        seats: 2,
        ..WorldConfig::one_seat()
    };
    let mut universe = Universe::new_single_cell(config, level.clone()).expect("a universe");
    let mut recording = UniverseRecording::start(&mut universe);
    let first = recording.initial_head.tick + 1;
    for tick in first..first + TICKS {
        let input = input(tick);
        let step = universe.step(tick, &input, TICK_MS, StepReason::Authority);
        recording.push_tick(tick, TICK_MS, input, Vec::new(), &step);
    }
    let mut log = Vec::new();
    let filter = LogFilter::default();
    recording
        .log_events(|_| level.clone(), &filter, &mut |entry| log.push(entry))
        .expect("the replay is the same");
    let count = |topic: &str| {
        let of_topic = |entry: &&LogEntry| entry.topic.starts_with(topic);
        log.iter().filter(of_topic).count()
    };
    assert_eq!(
        (count("trade."), count("quiet.mod.time")),
        (1, 2),
        "{log:?}"
    );
}
