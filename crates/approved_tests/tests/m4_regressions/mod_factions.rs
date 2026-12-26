//! Factions, reputation, groups and agreements of mods (`kjk.faction@1`), in a running area with
//! six players and three guards. The mod here is native code, so that the checks need neither
//! the script engine nor the WASM host.

use std::collections::BTreeMap;
use std::sync::Arc;

use faction_api::FactionCatalog;
use record::parse_record_toml;
use script_ncs::catalog;
use script_ncs::compile::compile;
use sim::buttons;
use sim::combat::sheet::{Sheet, factions};
use sim::combat::{Relation, mind};
use sim::determinism::ground_point;
use sim::mod_probes::Game;
use sim::module::{ObjectData, ObjectKind, Placement, Side, Standing, relation};
use sim::script::{Library, Talents};
use sim::{Command, Level, SimId, Snapshot, WorldConfig};
use sim_core::InternId;
use sim_core::campaign::{Belonging, Owner, Request, SessionRules};
use sim_core::faction::{Agreement, AgreementKind, Ends, FactionRequest};

/// A mod with two factions. Each has three ranks.
const CITY: &str = r#"
schema = 1
[[records]]
record = "city:faction/watch"
[records.fields]
name = "City Watch"
attack_at_infamy = 600
friendly_at_fame = 250
can_pardon = true
[records.fields.ranks.recruit]
rank = 0
title = "Recruit"
[records.fields.ranks.guard]
rank = 1
title = "Guard"
min_fame = 100
[records.fields.ranks.captain]
rank = 2
title = "Captain"
min_fame = 500
max_infamy = 100

[[records]]
record = "city:faction/smugglers"
[records.fields]
name = "Smugglers"
default_relations = { "city:faction/watch" = -800 }
[records.fields.ranks.runner]
rank = 0
title = "Runner"
[records.fields.ranks.pilot]
rank = 1
title = "Pilot"
[records.fields.ranks.boss]
rank = 2
title = "Boss"
"#;

/// Another mod, which changes one rank of the first one.
const REFORM: &str = r#"
schema = 1
[[records]]
record = "city:faction/watch"
[records.fields.ranks.captain]
title = "Commander"
min_fame = 200
"#;

const WATCH: InternId = InternId::of("city:faction/watch");
const SMUGGLERS: InternId = InternId::of("city:faction/smugglers");
const GUARD: &str = "guard";
/// How much vitality a player has.
const VITALITY: u16 = 5_000;
/// The ticks of a second.
const SECOND: u32 = 125;

/// The factions of kjk and of the mods whose record files are `files`.
fn records(files: &[(&str, &str)]) -> FactionCatalog {
    let patches: Vec<_> = (files.iter())
        .map(|(id, text)| {
            let own = parse_record_toml(text, id).expect("the records of a mod are right");
            (id.to_string(), own)
        })
        .collect();
    let records = faction_builtin::records().expect("the records of kjk are right");
    let records = records.with(&patches).expect("the changes fit");
    faction_builtin::catalog(&records).expect("the factions are right")
}

/// The script routines that the guards use.
const ROUTINES: &str = r"
int CREATURE_TYPE_REPUTATION = 3;
int REPUTATION_TYPE_ENEMY = 1;
// 0
void ClearAllActions();
// 1
int GetIsObjectValid(object oObject);
// 2
void ActionAttack(object oAttackee, int bPassive = 0);
// 3
object GetNearestCreature(int nFirstCriteriaType, int nFirstCriteriaValue, object oTarget = OBJECT_SELF, int nNth = 1, int nSecondCriteriaType = -1, int nSecondCriteriaValue = -1, int nThirdCriteriaType = -1, int nThirdCriteriaValue = -1);
";

/// The heartbeat of a guard. In an area with scripts a character attacks nobody by itself. It
/// asks who its nearest enemy is, as the scripts of the games do.
const BEAT: &str = "void main() {
    object oFoe = GetNearestCreature(CREATURE_TYPE_REPUTATION, REPUTATION_TYPE_ENEMY);
    ClearAllActions();
    if (GetIsObjectValid(oFoe)) ActionAttack(oFoe);
}";

fn guard_scripts() -> Library {
    let routines = catalog::Catalog::parse(ROUTINES).expect("the routines parse");
    let beat = compile("guard_beat", BEAT.as_bytes(), &|_| None, &routines);
    let scripts = BTreeMap::from([(
        "guard_beat".to_string(),
        beat.expect("the script of the guards compiles"),
    )]);
    Library::new(routines, scripts, Talents::default())
}

/// The street of a city: three guards stand 2.5 metres or more behind the first player. The
/// factions of the game are against nobody.
fn street(level: Level, files: &[(&str, &str)]) -> Level {
    let mut data = (**level.module().expect("the ground has a module")).clone();
    let floor = sim::party_fights_probes::ground_nav(&level);
    for nth in 0..3_u8 {
        let sheet = Sheet {
            faction: factions::NEUTRAL,
            max_hp: 500,
            items: Default::default(),
            ..Sheet::dev_soldier()
        };
        let place = ground_point(-6.5, 1.5 * f32::from(nth) - 1.5, 0.0);
        data.placements.push(Placement::Own(ObjectData {
            sheet: Some(sheet),
            faction: factions::NEUTRAL,
            scripts: vec![("ScriptHeartbeat".into(), "guard_beat".into())],
            ..ObjectData::bare(ObjectKind::Creature, GUARD, place)
        }));
    }
    level
        .with_module(data)
        .with_nav(floor)
        .with_scripts(guard_scripts())
        .with_stage_plugins(combat_builtin::stage_plugins())
        .with_combat_modes(combat_builtin::combat_modes())
        .with_faction_records(Arc::new(records(files)))
}

struct City {
    game: Game,
    guards: Vec<SimId>,
}

impl City {
    fn new(files: &[(&str, &str)]) -> Self {
        let config = WorldConfig {
            seats: 6,
            sheet: Sheet {
                max_hp: VITALITY,
                ..Sheet::dev_soldier()
            },
            ..WorldConfig::one_seat()
        };
        let session = SessionRules {
            reputation: Belonging::Character,
            ..SessionRules::default()
        };
        let on = |level| street(level, files);
        let game = Game::asking(config, session, on).expect("the game begins");
        let objects = sim::Instances::in_snapshot(game.world.level(), &game.last);
        let is_guard = |entity: &&sim::EntityState| {
            (objects.of_entity(entity)).is_some_and(|data| data.tag == GUARD)
        };
        let guards: Vec<SimId> = (game.last.entities.iter().filter(is_guard))
            .map(|entity| entity.id)
            .collect();
        assert_eq!(guards.len(), 3);
        let city = Self { game, guards };
        for guard in &city.guards {
            city.ask(FactionRequest::Join {
                who: *guard,
                faction: WATCH,
                rank: 0,
            });
        }
        city
    }

    fn ask(&self, request: FactionRequest) {
        self.game.ask(Request::Faction(request));
    }

    /// Asks for something, and gives the answers of the next ticks.
    fn asks(&mut self, request: FactionRequest) -> Vec<String> {
        self.game.heard();
        self.ask(request);
        self.game.steps(3);
        let heard = self.game.heard().into_iter();
        heard
            .map(|(topic, facts)| format!("{topic} {facts}"))
            .collect()
    }

    fn vitality(&self) -> Vec<i32> {
        let of = |who: &SimId| {
            let body = self.game.last.get(*who).expect("the player is there");
            body.fighter.expect("a player can fight").hp
        };
        self.game.players.iter().map(of).collect()
    }

    /// Lets some seconds pass, and gives the players whom guards aimed at and the vitality that
    /// each player lost.
    fn wait(&mut self, seconds: u32) -> (Vec<usize>, Vec<i32>) {
        let before = self.vitality();
        let mut aimed = Vec::new();
        for _ in 0..seconds * SECOND {
            self.game.step([]);
            for guard in &self.guards {
                let guard = self.game.last.get(*guard).expect("the guard is there");
                let target = guard.fighter.and_then(|fighter| fighter.target);
                let player = target
                    .and_then(|who| self.game.players.iter().position(|player| *player == who));
                aimed.extend(player);
            }
        }
        aimed.sort_unstable();
        aimed.dedup();
        let lost = before.iter().zip(self.vitality());
        (aimed, lost.map(|(before, now)| before - now).collect())
    }

    /// The player `from` shoots at the player `at` for two seconds. The answer is what each
    /// player lost.
    fn shoots(&mut self, from: usize, at: usize) -> Vec<i32> {
        let before = self.vitality();
        let body = |nth: usize| {
            let body = self.game.last.get(self.game.players[nth]);
            body.and_then(|body| body.player)
                .expect("the player is there")
        };
        let own = body(from);
        // The line of the crosshair passes above the head of the player, so it has to point down.
        let (pitch, yaw) = mind::aim(mind::crosshair(&own), mind::chest(&body(at)));
        let fires = Command {
            angles: mind::looking(&own, pitch, yaw).angles,
            buttons: buttons::ATTACK,
            ..Command::default()
        };
        for _ in 0..2 * SECOND {
            let command = |seat: u8| match usize::from(seat) == from {
                true => fires,
                false => Command::default(),
            };
            self.game.step_with([], command);
        }
        // The last shots arrive.
        self.game.steps(SECOND);
        let lost = before.iter().zip(self.vitality());
        lost.map(|(before, now)| before - now).collect()
    }
}

/// How everybody in `who` stands to everybody else, as somebody with this snapshot knows it.
fn relations(level: &Level, snapshot: &Snapshot, who: &[SimId]) -> Vec<Relation> {
    let module = level.module().expect("the street has a module");
    pairs(snapshot.standings(module), snapshot, who)
}

fn pairs(standing: Standing<'_>, snapshot: &Snapshot, who: &[SimId]) -> Vec<Relation> {
    let side = |who: &SimId| {
        let body = snapshot.get(*who).expect("everybody is there");
        let faction = body.fighter.and_then(|fighter| fighter.faction);
        Side {
            id: who.0,
            faction: faction
                .or(body.sheet.map(|sheet| sheet.faction))
                .unwrap_or(factions::NEUTRAL),
            party: sim::party_member(body),
        }
    };
    let all: Vec<Side> = who.iter().map(side).collect();
    let mut found = Vec::new();
    for a in &all {
        found.extend(all.iter().map(|b| relation(Some(standing), *a, *b)));
    }
    found
}

fn holder(who: SimId) -> Owner {
    Owner::Holder(who)
}

fn wanted(of: SimId, bounty: Option<u32>) -> FactionRequest {
    FactionRequest::Wanted {
        of: holder(of),
        faction: WATCH,
        bounty,
    }
}

fn reputation(of: SimId, fame: i32, infamy: i32) -> FactionRequest {
    FactionRequest::Reputation {
        of: holder(of),
        faction: WATCH,
        fame,
        infamy,
    }
}

/// The guards of a city attack the player whom their faction wants, and nobody else. The same
/// goes for a player with much infamy. They stop when the mark is gone.
#[test]
fn guards_attack_only_the_wanted_player() {
    let mut city = City::new(&[("city", CITY)]);
    let quiet = city.wait(3);
    assert_eq!(quiet, (Vec::new(), vec![0; 6]), "nobody has done anything");

    let second = city.game.players[1];
    let said = city.asks(wanted(second, Some(500)));
    assert_eq!(
        said,
        [
            "relation.wanted.changed owner=character faction=city:faction/watch bounty=500 \
             wanted=true reason=probe.trader"
        ]
    );
    let (aimed, lost) = city.wait(6);
    assert_eq!(aimed, [1], "the guards aim only at the wanted player");
    assert!(lost[1] > 0, "the wanted player is hit: {lost:?}");

    city.asks(wanted(second, None));
    city.wait(4);
    let (aimed, lost) = city.wait(3);
    assert_eq!((aimed, lost), (Vec::new(), vec![0; 6]), "the mark is gone");

    let fifth = city.game.players[4];
    city.asks(reputation(fifth, 700, 650));
    let (aimed, _) = city.wait(3);
    assert!(aimed.is_empty(), "the fame is higher than the infamy");
    city.asks(reputation(fifth, 0, 100));
    let (aimed, _) = city.wait(6);
    assert_eq!(aimed, [4], "infamy counts for one character");
    let pardon = FactionRequest::Pardon {
        of: holder(fifth),
        faction: WATCH,
    };
    city.asks(pardon);
    city.wait(4);
    assert_eq!(city.wait(3).0, Vec::<usize>::new(), "the watch forgave it");
}

/// Two groups of three players are at war. A player hurts the other group and not the own one.
/// After the war the shots do nothing again. A duel in one group concerns only two players.
#[test]
fn groups_and_duels() {
    let mut city = City::new(&[("city", CITY)]);
    let players = city.game.players.clone();
    assert_eq!(city.shoots(2, 3), [0; 6], "all six are one party");
    for (nth, who) in players.iter().enumerate() {
        city.ask(FactionRequest::Group {
            who: *who,
            group: if nth < 3 { 1 } else { 2 },
        });
    }
    city.game.steps(3);
    assert_eq!(city.shoots(2, 3), [0; 6], "two groups are friends at first");
    let war = Agreement {
        number: 1,
        kind: AgreementKind::War,
        sides: [Owner::Group(1), Owner::Group(2)],
        ends: Ends::default(),
    };
    let said = city.asks(FactionRequest::Start(war));
    assert!(
        said[0].starts_with("relation.agreement.started kind=war number=1"),
        "{said:?}"
    );
    let lost = city.shoots(2, 3);
    assert!(lost[3] > 0, "the war lets them hurt each other: {lost:?}");
    assert_eq!(lost[..3], [0; 3], "nobody of the own group is hurt");
    let lost = city.shoots(2, 1);
    assert_eq!(lost, [0; 6], "the own group is safe");
    let said = city.asks(FactionRequest::End { number: 1 });
    assert!(said[0].starts_with("relation.agreement.ended"), "{said:?}");
    assert_eq!(city.shoots(2, 3), [0; 6], "the war is over");

    let duel = Agreement {
        number: 2,
        kind: AgreementKind::Duel,
        sides: [holder(players[0]), holder(players[1])],
        ends: Ends {
            seconds: Some(20),
            ..Ends::default()
        },
    };
    city.asks(FactionRequest::Start(duel));
    let lost = city.shoots(0, 1);
    assert!(lost[1] > 0, "the two fight: {lost:?}");
    let others = [0, 2, 3, 4, 5].map(|nth| lost[nth]);
    assert_eq!(others, [0; 5], "it is only their fight");
    assert_eq!(
        city.shoots(1, 2),
        [0; 6],
        "the third one of the group is safe"
    );
    city.game.heard();
    city.wait(20);
    let ended = city.game.heard();
    let ended: Vec<_> = (ended.iter())
        .filter(|(topic, _)| topic == "relation.agreement.ended")
        .collect();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert!(ended[0].1.contains("reason=time"), "{ended:?}");
    assert_eq!(city.shoots(0, 1), [0; 6], "the duel is over");
}

/// A rank needs its fame. Another mod can change one rank and leave the others alone.
#[test]
fn a_mod_changes_a_rank_of_another_one() {
    let promoted = |files: &[(&str, &str)]| {
        let mut city = City::new(files);
        let first = city.game.players[0];
        city.asks(FactionRequest::Join {
            who: first,
            faction: WATCH,
            rank: 0,
        });
        city.asks(reputation(first, 250, 0));
        let rank = |rank| FactionRequest::Rank {
            who: first,
            faction: WATCH,
            rank,
        };
        [1, 2].map(|nth| city.asks(rank(nth)).join(" "))
    };
    let [guard, captain] = promoted(&[("city", CITY)]);
    assert!(guard.starts_with("faction.rank.changed") && guard.contains("rank=1 old_rank=0"));
    assert!(captain.starts_with("change.refused"), "{captain}");
    assert!(captain.contains("reason=reputation"), "{captain}");
    let [guard, captain] = promoted(&[("city", CITY), ("reform", REFORM)]);
    assert!(guard.starts_with("faction.rank.changed"), "{guard}");
    assert!(captain.contains("rank=2 old_rank=1"), "{captain}");
    let changed = records(&[("city", CITY), ("reform", REFORM)]);
    let watch = changed.get(WATCH).expect("the watch is there");
    let titles: Vec<String> = (watch.record.ranks.values())
        .map(|rank| format!("{:?}", rank.title))
        .collect();
    assert_eq!(titles.len(), 3);
    assert!(
        titles[0].contains("Commander") && titles[1].contains("Guard"),
        "{titles:?}"
    );
}

/// Members of two factions that are at war fight each other, and a mod can end that. The clients
/// give the same answers as the host, and a save keeps all of it.
#[test]
fn clients_and_saves_know_the_same() {
    let mut city = City::new(&[("city", CITY)]);
    let players = city.game.players.clone();
    let everybody: Vec<SimId> = players.iter().chain(&city.guards).copied().collect();
    let plain = relations(city.game.world.level(), &city.game.last, &everybody);
    city.ask(FactionRequest::Join {
        who: players[5],
        faction: SMUGGLERS,
        rank: 2,
    });
    city.ask(wanted(players[0], Some(100)));
    city.ask(FactionRequest::Group {
        who: players[2],
        group: 7,
    });
    city.ask(FactionRequest::Start(Agreement {
        number: 3,
        kind: AgreementKind::Hunt,
        sides: [Owner::Group(7), holder(players[1])],
        ends: Ends::default(),
    }));
    city.game.steps(4);
    let level = city.game.world.level().clone();
    let known = |snapshot: &Snapshot| relations(&level, snapshot, &everybody);
    let host = {
        let module = level.module().expect("the street has a module");
        let changed = &city.game.world.script_state().reputation;
        pairs(module.repute.with(changed), &city.game.last, &everybody)
    };
    assert_ne!(host, plain);
    let at = |a: usize, b: usize| host[a * everybody.len() + b];
    assert_eq!(
        at(6, 5),
        Relation::Hostile,
        "the watch is against smugglers"
    );
    assert_eq!(
        at(6, 0),
        Relation::Hostile,
        "the watch wants the first player"
    );
    assert_eq!(at(2, 1), Relation::Hostile, "one hunts the other");
    assert_eq!(at(0, 1), Relation::Party, "the others stay together");
    assert_ne!(at(6, 3), Relation::Hostile, "the fourth player did nothing");
    let sent = city.game.last.encode();
    let received = Snapshot::decode(&sent).expect("a client reads the snapshot");
    assert_eq!(known(&received), host);

    let ledger = city.game.world.script_state().mods.factions.clone();
    city.game.reload().expect("the save is good");
    city.game.step([]);
    assert_eq!(city.game.world.script_state().mods.factions, ledger);
    assert_eq!(known(&city.game.last), host);

    let peace = FactionRequest::Relation {
        factions: [WATCH, SMUGGLERS],
        to: 600,
    };
    let said = city.asks(peace);
    assert!(said[0].starts_with("faction.relation.changed"), "{said:?}");
    let now = known(&city.game.last);
    assert_eq!(now[6 * everybody.len() + 5], Relation::Party);
}

/// A game in which no mod has said anything about factions sends the same bytes as one without
/// the records.
#[test]
fn nothing_is_added_without_a_change() {
    let bytes = |with_records: bool| {
        let on = |level: Level| match with_records {
            true => level.with_faction_records(Arc::new(records(&[("city", CITY)]))),
            false => level,
        };
        let config = WorldConfig {
            seats: 2,
            ..WorldConfig::one_seat()
        };
        let mut game = Game::asking(config, SessionRules::default(), on).expect("the game begins");
        game.steps(50);
        let save = game.saved().expect("the save is good");
        (game.last.encode(), save.encode())
    };
    assert_eq!(bytes(true), bytes(false));
}
