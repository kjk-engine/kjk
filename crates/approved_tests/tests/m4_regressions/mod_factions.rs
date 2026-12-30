//! Factions, reputation, groups and agreements of mods (`kjk.faction@1`), in a running area with
//! six players and three guards. The mod here is native code, so that the checks need neither
//! the script engine nor the WASM host.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use faction_api::FactionCatalog;
use record::parse_record_toml;
use script_ncs::catalog;
use script_ncs::compile::compile;
use sim::action::Action;
use sim::buttons;
use sim::combat::items::Carried;
use sim::combat::sheet::{Sheet, factions};
use sim::combat::{Relation, mind};
use sim::determinism::ground_point;
use sim::hooks::{
    CombatStepCtx, CombatTickHook, HookKey, Hooks, ModHooks, ModeCaps, SimCmdStartCastPower,
    SimModeSpec, SimV7Host, ValidatedSimCmd, cast_flags, sim_cmd,
};
use sim::module::{ObjectData, ObjectKind, Placement, Side, Standing, relation};
use sim::probe::mod_game::Game;
use sim::script::factions::{FactionLedger, Running};
use sim::script::{Library, Talent, Talents};
use sim::{Command, Level, SimId, Snapshot, WorldConfig};
use sim_core::InternId;
use sim_core::campaign::{Belonging, HelperRule, Owner, Request, SessionRules};
use sim_core::faction::{Agreement, AgreementKind, Ends, FactionRequest, Regard};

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
    let floor = sim::probe::ground_nav(&level);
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

/// The rules of a session in which a mod starts a duel without a question to the players.
fn free() -> SessionRules {
    SessionRules {
        reputation: Belonging::Character,
        needs_consent: false,
        ..SessionRules::default()
    }
}

impl City {
    fn new(files: &[(&str, &str)]) -> Self {
        Self::with(files, free())
    }

    /// A city in which each player is in a group of its own.
    fn of_strangers(files: &[(&str, &str)], session: SessionRules) -> Self {
        let mut city = Self::with(files, session);
        for (group, who) in (1..).zip(city.game.players.clone()) {
            city.ask(FactionRequest::Group { who, group });
        }
        city.game.steps(3);
        city.game.heard();
        city
    }

    fn with(files: &[(&str, &str)], session: SessionRules) -> Self {
        let mut items = [None; sim::combat::items::KINDS];
        items[0] = Some(Carried {
            row: sim::combat::spells::ITEM_ABILITY_RECOVERY_STIM,
            count: 9,
        });
        let config = WorldConfig {
            seats: 6,
            sheet: Sheet {
                max_hp: VITALITY,
                items,
                ..Sheet::dev_soldier()
            },
            ..WorldConfig::one_seat()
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
        let mut city = Self { game, guards };
        for guard in &city.guards {
            city.ask(FactionRequest::Join {
                who: *guard,
                faction: WATCH,
                rank: 0,
            });
        }
        // A test hears only what comes after this. The mod asks in the first tick and hears of it
        // in the second one.
        city.game.steps(3);
        city.game.heard();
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

    /// How the player `a` stands to the player `b`.
    fn relation(&self, a: usize, b: usize) -> Relation {
        let players = &self.game.players;
        relations(self.game.world.level(), &self.game.last, players)[a * players.len() + b]
    }

    /// The player `from` uses its squad stim. The answer is what each player got back.
    fn heals(&mut self, from: usize) -> Vec<i32> {
        let before = self.vitality();
        let command = |seat: u8| Command {
            buttons: match usize::from(seat) == from {
                true => buttons::MEDPAC,
                false => 0,
            },
            ..Command::default()
        };
        self.game.step_with([], command);
        self.game.steps(3 * SECOND);
        let got = before.iter().zip(self.vitality());
        got.map(|(before, now)| now - before).collect()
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

/// A mod removes the rank of the captain, and another mod clears a number of this rank. The rank
/// does not come back as an empty table, which would keep the game from loading. In the other order
/// it is gone too. (proposed 2026-12-31, awaiting approval)
#[test]
fn a_cleared_field_does_not_bring_a_table_back() {
    const WITHOUT: &str = r#"
schema = 1
[[records]]
record = "city:faction/watch"
[records.fields.ranks]
captain = { clear = true }
"#;
    const FREE: &str = r#"
schema = 1
[[records]]
record = "city:faction/watch"
[records.fields.ranks.captain]
max_infamy = { clear = true }
"#;
    let (without, free) = (("without", WITHOUT), ("free", FREE));
    for mods in [[without, free], [free, without]] {
        let changed = records(&[("city", CITY), mods[0], mods[1]]);
        let watch = changed.get(WATCH).expect("the watch is there");
        let ranks: Vec<&str> = watch.record.ranks.keys().map(|name| &**name).collect();
        assert_eq!(ranks, ["guard", "recruit"], "{:?}", mods.map(|(id, _)| id));
    }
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

fn duel(number: u32, [a, b]: [SimId; 2], ends: Ends) -> FactionRequest {
    FactionRequest::Start(Agreement {
        number,
        kind: AgreementKind::Duel,
        sides: [holder(a), holder(b)],
        ends,
    })
}

/// Rule 1 goes before a war. Nobody can hurt anybody in a safe zone, and nobody can hurt a
/// character that the story protects. That character can hurt nobody either.
#[test]
fn safe_zones_and_the_story_protect() {
    let session = SessionRules {
        players: Regard::Enemy,
        ..free()
    };
    let mut city = City::of_strangers(&[("city", CITY)], session);
    let fourth = city.game.players[3];
    assert!(city.shoots(2, 3)[3] > 0, "the players are enemies");
    let zone = |metres| FactionRequest::SafeZone { at: fourth, metres };
    let said = city.asks(zone(1));
    assert_eq!(
        said,
        ["relation.safe_zone.changed metres=1 reason=probe.trader"]
    );
    assert_eq!(city.shoots(2, 3), [0; 6], "the fourth player is safe");
    city.asks(zone(0));
    assert!(city.shoots(2, 3)[3] > 0, "the safe zone is gone");
    let protect = |on| FactionRequest::Protect { who: fourth, on };
    city.asks(protect(true));
    assert_eq!(city.shoots(2, 3), [0; 6], "the story protects");
    assert_eq!(city.shoots(3, 2), [0; 6], "and it binds the hands");
    assert_eq!(city.relation(2, 3), Relation::Protected);
    assert_eq!(city.relation(2, 4), Relation::Hostile);
    city.game.reload().expect("the save is good");
    city.game.step([]);
    assert_eq!(city.relation(2, 3), Relation::Protected, "a save keeps it");
    city.asks(protect(false));
    assert_eq!(city.relation(2, 3), Relation::Hostile);
}

/// Rule 4. Only the hunter with the contract may attack the target of a bounty, and the target may
/// fight back. Everybody may attack somebody whom a faction looks for, but only in the territory of
/// the faction.
#[test]
fn bounties_and_territory() {
    let mut city = City::of_strangers(&[("city", CITY)], free());
    let players = city.game.players.clone();
    city.asks(FactionRequest::Start(Agreement {
        number: 1,
        kind: AgreementKind::Bounty,
        sides: [holder(players[2]), holder(players[3])],
        ends: Ends::default(),
    }));
    assert_eq!(city.relation(2, 3), Relation::Hostile, "the hunter");
    assert_eq!(city.relation(3, 2), Relation::Open, "the target");
    assert_eq!(city.relation(4, 3), Relation::Party, "somebody else");
    assert!(city.shoots(2, 3)[3] > 0);
    assert!(city.shoots(3, 2)[2] > 0, "the target fights back");

    let area = {
        let module = city.game.world.level().module();
        module.expect("the street has a module").name.clone()
    };
    for (place, stranger) in [(area.as_str(), Relation::Open), ("moon", Relation::Party)] {
        let law = format!(
            "schema = 1\n[[records]]\nrecord = \"city:faction/watch\"\n[records.fields]\nterritory = [\"{place}\"]\n"
        );
        let mut city = City::of_strangers(&[("city", CITY), ("law", &law)], free());
        city.asks(wanted(city.game.players[3], Some(500)));
        assert_eq!(city.relation(2, 3), stranger, "the territory is {place}");
        assert_eq!(city.relation(2, 4), Relation::Party);
    }
}

/// The players of both sides have to accept a duel. A save keeps the question. The duel starts with
/// the last answer, and a player who gives up loses it. Without an answer it does not start.
#[test]
fn a_duel_needs_both_players() {
    let session = SessionRules {
        needs_consent: true,
        ..free()
    };
    let mut city = City::with(&[("city", CITY)], session);
    let sides = [city.game.players[0], city.game.players[1]];
    let answer = |accept| Action::AnswerAgreement {
        number: None,
        accept,
    };
    let topics = |city: &City| -> Vec<String> {
        let heard = city.game.heard().into_iter();
        heard
            .map(|(topic, facts)| format!("{topic} {facts}"))
            .collect()
    };
    let said = city.asks(duel(1, sides, Ends::default()));
    assert!(said[0].starts_with("relation.agreement.asked"), "{said:?}");
    assert_eq!(city.relation(0, 1), Relation::Party, "it waits");
    city.game.reload().expect("the save is good");
    city.game.step([(0, answer(true)), (3, answer(true))]);
    city.game.steps(2);
    let asked = city.game.last.standing.allegiances.as_ref();
    let waits = asked.map(|own| own.asked[0].waits_for.clone());
    assert_eq!(
        waits,
        Some(vec![sides[1].0]),
        "the second one has to answer"
    );
    city.game.step([(1, answer(false))]);
    let said = topics(&city);
    assert!(
        said[0].starts_with("relation.agreement.refused"),
        "{said:?}"
    );
    assert_eq!(city.relation(0, 1), Relation::Party);

    city.asks(duel(2, sides, Ends::default()));
    city.game.step([(0, answer(true)), (1, answer(true))]);
    let said = topics(&city);
    assert!(
        said[0].starts_with("relation.agreement.started"),
        "{said:?}"
    );
    assert!(city.shoots(0, 1)[1] > 0, "they fight");
    city.game.heard();
    city.game.step([(1, Action::GiveUp)]);
    let said = topics(&city);
    assert!(said[0].starts_with("relation.agreement.ended"), "{said:?}");
    assert!(said[0].contains("reason=surrender"), "{said:?}");
    assert!(said[0].contains("loser=side_b"), "{said:?}");

    city.asks(duel(3, sides, Ends::default()));
    let wait_s = rules::world::factions::ANSWER_MS / 1000 + 1;
    city.wait(wait_s as u32);
    let said = topics(&city);
    assert!(
        said[0].starts_with("relation.agreement.refused"),
        "{said:?}"
    );
    assert!(said[0].contains("reason=time"), "{said:?}");
}

/// A third player shoots at one side of a duel. By the rule of the project it joins the other side
/// with that, or it can neither hurt nor heal the two, or the duel does not concern it. A squad stim
/// heals only the own group, so the helper is in one group with a side of the duel for that.
#[test]
fn helpers_of_a_duel() {
    let of = |helpers| {
        let session = SessionRules {
            players: Regard::Neutral,
            helpers,
            ..free()
        };
        let mut city = City::of_strangers(&[("city", CITY)], session);
        let sides = [city.game.players[0], city.game.players[1]];
        let ends = Ends {
            health_percent: Some(20),
            ..Ends::default()
        };
        city.asks(duel(1, sides, ends));
        let lost = city.shoots(2, 1)[1];
        let heard = city.game.heard();
        let joined = heard.iter().any(|(topic, facts)| {
            topic == "relation.agreement.helper" && facts.contains("side=side_a joined=true")
        });
        (city, lost, joined)
    };
    let (mut city, lost, joined) = of(HelperRule::Joins);
    assert!(lost > 0 && joined, "it lost {lost}, joined is {joined}");
    assert_eq!(city.relation(1, 2), Relation::Hostile, "it is in the duel");
    city.game.step([(2, Action::GiveUp)]);
    city.game.steps(2);
    assert_eq!(city.relation(1, 2), Relation::Open, "it left the duel");
    assert_eq!(city.relation(0, 1), Relation::Hostile, "the duel goes on");

    let (mut city, lost, joined) = of(HelperRule::Refused);
    assert_eq!((lost, joined), (0, false), "it cannot hurt one of them");
    assert!(city.shoots(0, 1)[1] > 0);
    assert!(city.shoots(2, 3)[3] > 0);
    for nth in 1..=3 {
        let who = city.game.players[nth];
        city.asks(FactionRequest::Group { who, group: 9 });
    }
    assert_eq!(city.relation(2, 3), Relation::Party);
    let got = city.heals(2);
    assert_eq!(got[1], 0, "it cannot heal one of them");
    assert!(got[3] > 0, "it can heal others: {got:?}");

    let (city, lost, joined) = of(HelperRule::Free);
    assert!(lost > 0 && !joined, "it lost {lost}, joined is {joined}");
    assert_eq!(city.relation(1, 2), Relation::Open);
}

/// Two members of the party who fight a duel are rivals everywhere. The squad stim of one does not
/// heal the other, the rules of combat hold although friendly fire is off, and the snapshot of
/// every player says that they are enemies.
#[test]
fn rivals_inside_the_party() {
    let mut city = City::new(&[("city", CITY)]);
    let sides = [city.game.players[0], city.game.players[1]];
    let shown = |city: &City| city.relation(0, 1) == Relation::Hostile;
    city.shoots(0, 1);
    assert!(!city.game.last.in_combat && !shown(&city), "all is quiet");
    let ends = Ends {
        health_percent: Some(20),
        ..Ends::default()
    };
    city.asks(duel(1, sides, ends));
    assert!(city.shoots(0, 1)[1] > 0);
    assert!(city.game.last.in_combat, "a duel is combat");
    assert!(shown(&city), "each player sees an enemy");
    assert_eq!(city.heals(0)[1], 0, "no heal for a rival");
    city.asks(FactionRequest::End { number: 1 });
    assert!(city.heals(0)[1] > 0, "a heal for a friend");
}

/// The animation of the power that the mod casts.
const CAST_CLIP: u16 = 10_062;

/// Casts a power with the first player as soon as a check names the target.
#[derive(Default)]
struct Caster {
    cast: Mutex<Option<[SimId; 2]>>,
}

struct Casts(Arc<Caster>);

impl CombatTickHook for Casts {
    fn combat_tick(&self, _: &CombatStepCtx, host: &mut dyn SimV7Host) {
        let cast = self.0.cast.lock().expect("no check panicked").take();
        let Some([caster, target]) = cast else {
            return;
        };
        let command = SimCmdStartCastPower {
            kind: sim_cmd::START_CAST_POWER,
            flags: cast_flags::CHEAT_FREE,
            caster: caster.0,
            target: target.0,
            target_pos: [0.0; 3],
            spell_row: 1,
            pad: 0,
        };
        host.emit_sim_cmd(0, ValidatedSimCmd::StartCastPower(command))
            .expect("the cast is accepted");
    }
}

struct CasterMod(Arc<Caster>, [SimModeSpec; 1]);

impl ModHooks for CasterMod {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            sim_modes: self.1.to_vec(),
            ..Hooks::default()
        };
        let key = HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        };
        let added = (hooks.combat_tick).insert(key, Box::new(Casts(Arc::clone(&self.0))));
        assert!(added.is_ok());
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x3C; 32]
    }

    fn sim_modes(&self) -> &[SimModeSpec] {
        &self.1
    }
}

/// A mod lets one player cast a hostile power at another one. Between two members of the party
/// this is no fight. Between two who fight a duel it starts the combat of the caster.
#[test]
fn a_cast_at_a_rival_starts_combat() {
    let fights = |are_rivals: bool| {
        let caster = Arc::new(Caster::default());
        let mode = SimModeSpec {
            mod_index: 0,
            caps: ModeCaps::COMBAT_ACTION | ModeCaps::FORCE_CAST | ModeCaps::RULES_KOTOR,
            ground_nav: false,
            switchable: true,
        };
        let mods = Arc::new(CasterMod(Arc::clone(&caster), [mode]));
        let power = Talent {
            hostile: true,
            cast_ms: 1_000,
            cast_clips: [0, CAST_CLIP],
            ..Talent::default()
        };
        let talents = Talents {
            spells: vec![Talent::default(), power],
            impacts: vec![String::new(); 2],
            ..Talents::default()
        };
        let routines = catalog::Catalog::parse(ROUTINES).expect("the routines parse");
        let library = Library::new(routines, BTreeMap::new(), talents);
        let on = |level: Level| level.with_scripts(library);
        let mut game = Game::with_mods_on(2, mods, on).expect("the game begins");
        let level = game.world.level().clone();
        let mut snapshot = game.world.snapshot();
        snapshot.active_sim_modes = vec![0];
        (game.world.restore_from(&snapshot, &level)).expect("the mode of the mod is on");
        let sides = [game.players[0], game.players[1]];
        if are_rivals {
            let running = Running {
                mod_id: "probe".into(),
                agreement: Agreement {
                    number: 1,
                    kind: AgreementKind::Duel,
                    sides: sides.map(holder),
                    ends: Ends::default(),
                },
                until_ms: None,
                helpers: BTreeMap::new(),
                gave_up: Default::default(),
            };
            let mut state = game.world.script_state().clone();
            state.mods.factions = Arc::new(FactionLedger {
                agreements: BTreeMap::from([(0, running)]),
                next_agreement: 1,
                ..FactionLedger::default()
            });
            game.world.set_script_state(state);
        }
        game.steps(2);
        *caster.cast.lock().expect("no check panicked") = Some(sides);
        game.steps(2);
        let waits = *caster.cast.lock().expect("no check panicked");
        assert_eq!(waits, None, "the hook of the mod ran");
        let body = game.last.get(sides[0]).expect("the caster is there");
        let fighter = body.fighter.expect("a player can fight");
        assert!(fighter.acting.is_some(), "the player casts");
        fighter.combat_until > game.last.time_ms
    };
    assert!(!fights(false), "a friend is no reason for combat");
    assert!(fights(true), "a rival is an enemy");
}

/// An attack between two ships counts only in its own tick. It is no help in a duel that starts
/// later. (proposed 2026-12-31, awaiting approval)
#[test]
fn an_old_attack_is_no_help_in_a_duel() {
    crate::all_pass(vehicle_probes::duels::probes());
}
