//! The special missions of a multi-PC session on the games' own modules
//! (`kjk sim probes --only "multi_pc_missions"`), in a session of four
//! seats: the protagonist in the first seat and three guests' characters.
//!
//! Each row of `MISSIONS` loads a module of K1 or TSL and makes the party
//! table and the globals as the story leaves them before the mission. Then
//! it runs the game's own scripts, and follows the module changes they ask
//! for as the host does, until the story takes over who is played. While
//! the story has taken over, the row checks what the guests' characters do
//! and that the guests' inputs cannot break the mission. Then it runs the
//! game's own scripts that give control back, and checks that every
//! guest's character stands beside the leader, shown, and played by its
//! own seat. After every step it checks that no seat plays two bodies.
//!
//! A row whose moment no script of the module reaches in a headless world
//! goes there the way the host would after the game's own script asked for
//! it (`Beat::Travel`), and its name ends in `by_install`. A row whose
//! give-back no script reaches checks the story taking over only. A row
//! whose name ends in `reduced` reaches its moment by a global set by
//! hand. Each such row says why in its documentation.
//!
//! Further checks are no missions: four characters on the Endar Spire,
//! swapping between a guest's character and a companion on Dxun with a
//! co-op save loaded solo and back, and the powers of both games that work
//! on the whole party (`REACHES`).
//!
//! A game whose install is not found is skipped.

use std::collections::BTreeMap;
use std::sync::Arc;

use sim::action::Action;
use sim::creation::Creation;
use sim::levels::Choices;
use sim::persona::Persona;
use sim::probe::{Checks, check};
use sim::script::dialogue::{Pick, answer};
use sim::script::party::Npc;
use sim::{
    Command, Guests, PcDoing, PcSlot, PlayerId, Save, Seat, SimId, SimWorld, Snapshot, StepReason,
    TickInput, WorldConfig,
};
use vfs::Game;

use crate::lifecycle::Installer;

/// One moment of a mission.
#[derive(Debug, Clone, Copy)]
enum Beat {
    /// The world steps on for this many seconds.
    Wait(u32),
    /// The module's script of this name runs for the protagonist, its
    /// `GetScriptParameter(1)` the number given (TSL's conversations pass
    /// one).
    Run(&'static str, i32),
    /// The host installs this module at this arrival, as a door, or a
    /// script's `StartNewModule` that the row does not reach, would.
    Travel(&'static str, Option<&'static str>),
}

/// What the guests' characters do while the story has taken over.
#[derive(Debug, Clone, Copy)]
enum During {
    /// The story hides them: the first seat plays another character, or a
    /// minigame runs. A hidden character is out of the area and does not
    /// move, whatever its seat presses.
    Hidden,
    /// A formal TSL duel (`SetForfeitConditions`) against the creature
    /// with this tag: the guests' characters stay in the area, and their
    /// shots take nothing from the opponent and do not end the duel.
    Duel(&'static str),
    /// A K1 duel, which sets no forfeit conditions: the whole group stays
    /// in the area and nobody is hidden.
    Group,
}

/// A special mission played on the game's own module.
struct Mission {
    name: &'static str,
    game: Game,
    module: &'static str,
    arrive: Option<&'static str>,
    /// Companions the party table holds as available before the mission,
    /// by `NPC_*` number and template, as the story has recruited them.
    npcs: &'static [(u8, &'static str)],
    /// TSL's puppets the party table holds as available, by `PUP_*`
    /// number and template.
    puppets: &'static [(u8, &'static str)],
    /// Globals as the story has set them before the mission.
    globals: &'static [(&'static str, i32)],
    /// The seat that plays the guest's character in slots 1, 2 and 3.
    seats: [u8; 3],
    take: &'static [Beat],
    during: During,
    /// The game's own beats that give control back; none where no script
    /// of the module reaches the give-back in a headless world (the row
    /// then checks the story taking over only).
    back: Option<&'static [Beat]>,
}

/// What a row leaves out: no arrival, no companions, puppets or globals
/// made, slot n played from seat n, the story hiding the guests'
/// characters, and no give-back reached.
const BASE: Mission = Mission {
    name: "",
    game: Game::Kotor2,
    module: "",
    arrive: None,
    npcs: &[],
    puppets: &[],
    globals: &[],
    seats: [1, 2, 3],
    take: &[],
    during: During::Hidden,
    back: None,
};

const MISSIONS: &[Mission] = &[
    // The prologue: the module's own OnEnter switches the first seat to
    // T3-M4, and its last script (`a_end_001`) switches back and starts
    // Peragus.
    Mission {
        name: "tsl_001ebo_t3m4_prologue",
        game: Game::Kotor2,
        module: "001ebo",
        take: &[Beat::Wait(1)],
        back: Some(&[Beat::Run("a_end_001", 0), Beat::Wait(4)]),
        ..BASE
    },
    // Nar Shaddaa: T3-M4 goes alone into the warehouse
    // (`a_startwarehouse`). The story then hands the first seat to Atton
    // in the cantina (`a_fadeto_301`), not back to the player, so no
    // script of this module gives control back.
    Mission {
        name: "tsl_303nar_t3m4_warehouse",
        game: Game::Kotor2,
        module: "303nar",
        npcs: &[(8, "p_t3m4")],
        seats: [2, 3, 1],
        take: &[Beat::Run("a_startwarehouse", 0), Beat::Wait(3)],
        ..BASE
    },
    // The Jekk'Jekk Tarr: Mira goes in alone (`a_305switch` with 0), and
    // the same script with 2 gives the player back.
    Mission {
        name: "tsl_305nar_mira",
        game: Game::Kotor2,
        module: "305nar",
        npcs: &[(7, "p_mira")],
        seats: [3, 2, 1],
        take: &[Beat::Run("a_305switch", 0), Beat::Wait(3)],
        back: Some(&[Beat::Run("a_305switch", 2), Beat::Wait(4)]),
        ..BASE
    },
    // Dxun's tomb: the module's OnEnter switches the first seat to the
    // companion `403DXN_PARTY2_NPC1` names, with the two others beside
    // it. Leaving the tomb's inner module (`a_leave_411`) switches back.
    Mission {
        name: "tsl_410dxn_tomb_split",
        game: Game::Kotor2,
        module: "410dxn",
        npcs: &[(2, "p_mand"), (0, "p_atton"), (1, "p_baodur")],
        globals: &[
            ("403DXN_PARTY2_NPC1", 2),
            ("403DXN_PARTY2_NPC2", 0),
            ("403DXN_PARTY2_NPC3", 1),
            ("411DXN_Complete", 1),
        ],
        seats: [3, 1, 2],
        take: &[Beat::Wait(2)],
        back: Some(&[
            Beat::Travel("411dxn", None),
            Beat::Run("a_leave_411", 0),
            Beat::Wait(4),
        ]),
        ..BASE
    },
    // Malachor: Mira goes ahead alone to face Hanharr (`a_flank_cs` with
    // 5). Hanharr's handler gives the player back once he is beaten, and
    // he is not in the area headless, so no give-back is reached.
    Mission {
        name: "tsl_902mal_mira_against_hanharr",
        game: Game::Kotor2,
        module: "902mal",
        npcs: &[(7, "p_mira"), (1, "p_baodur")],
        seats: [1, 3, 2],
        take: &[Beat::Run("a_flank_cs", 5), Beat::Wait(8)],
        ..BASE
    },
    // Malachor: arriving at the remote's start with
    // `MAL_TURNINTO_REMOTE` set, the module's OnEnter makes Bao-Dur's
    // remote available and switches the first seat to it.
    Mission {
        name: "tsl_901mal_remote",
        game: Game::Kotor2,
        module: "901mal",
        arrive: Some("wp_remote_start"),
        npcs: &[(1, "p_baodur")],
        puppets: &[(0, "p_remote")],
        globals: &[("MAL_TURNINTO_REMOTE", 1)],
        seats: [2, 3, 1],
        take: &[Beat::Wait(2)],
        ..BASE
    },
    // The Handmaiden's sister in the academy's dojo: `a_set_forfeit` sets
    // the duel's forfeit conditions. The scripts that clear them (the
    // sister's handler, `a_reset_forfeit`) are not reached headless.
    Mission {
        name: "tsl_262tel_sister_duel",
        game: Game::Kotor2,
        module: "262tel",
        seats: [2, 1, 3],
        take: &[Beat::Run("a_set_forfeit", 1), Beat::Wait(1)],
        during: During::Duel("sister1"),
        ..BASE
    },
    // Dxun's battle circle: `a_set_forfeit` sets the circle's conditions
    // and `a_forfeit_reset` clears them. `403DXN_Camp_Visited = 1` skips the
    // first-visit Mandalore welcome cutscene (`a_meetmand_cs`), whose blackout
    // fade otherwise blocks `Action::Equip` during `volley`.
    Mission {
        name: "tsl_403dxn_battle_circle",
        game: Game::Kotor2,
        module: "403dxn",
        globals: &[("403DXN_Camp_Visited", 1)],
        take: &[Beat::Run("a_set_forfeit", 0), Beat::Wait(1)],
        during: During::Duel("circlemandalorian"),
        back: Some(&[Beat::Run("a_forfeit_reset", 0), Beat::Wait(2)]),
        ..BASE
    },
    // The Leviathan: the companion `Lev_Escape` names (1 is Mission)
    // escapes alone (`k_plev_transform`), and frees the others
    // (`k_plev_freeparty`).
    Mission {
        name: "k1_lev_m40aa_escape",
        game: Game::Kotor1,
        module: "lev_m40aa",
        npcs: &[(6, "p_mission"), (2, "p_carth")],
        globals: &[("Lev_Escape", 1)],
        seats: [3, 2, 1],
        take: &[Beat::Run("k_plev_transform", 0), Beat::Wait(2)],
        back: Some(&[Beat::Run("k_plev_freeparty", 0), Beat::Wait(4)]),
        ..BASE
    },
    // The swoop tracks and the Peragus turret: the conversations whose
    // `StartNewModule` starts them are not run here, so the host installs
    // the minigame's module and the module it returns to, as it does for
    // that call.
    Mission {
        name: "k1_tar_m03mg_swoop_race_by_install",
        game: Game::Kotor1,
        module: "tar_m03ae",
        seats: [2, 3, 1],
        take: &[Beat::Travel("tar_m03mg", None), Beat::Wait(2)],
        back: Some(&[Beat::Travel("tar_m03ae", None), Beat::Wait(2)]),
        ..BASE
    },
    Mission {
        name: "k1_manm26mg_swoop_race_by_install",
        game: Game::Kotor1,
        module: "manm26aa",
        take: &[Beat::Travel("manm26mg", None), Beat::Wait(2)],
        back: Some(&[Beat::Travel("manm26aa", None), Beat::Wait(2)]),
        ..BASE
    },
    Mission {
        name: "k1_tat_m17mg_swoop_race_by_install",
        game: Game::Kotor1,
        module: "tat_m17aa",
        seats: [3, 1, 2],
        take: &[Beat::Travel("tat_m17mg", None), Beat::Wait(2)],
        back: Some(&[Beat::Travel("tat_m17aa", None), Beat::Wait(2)]),
        ..BASE
    },
    Mission {
        name: "tsl_107per_turret_by_install",
        game: Game::Kotor2,
        module: "106per",
        seats: [2, 1, 3],
        take: &[Beat::Travel("107per", None), Beat::Wait(2)],
        back: Some(&[Beat::Travel("106per", None), Beat::Wait(2)]),
        ..BASE
    },
    // The Taris dueling ring, reduced: Ajuur's conversation that starts a
    // bout reaches no script of the cantina's module, so the row sets the
    // global a bout sets (`Tar_Duel`) and checks that K1 sets no forfeit
    // conditions and hides nobody.
    Mission {
        name: "k1_tar_m02ac_duel_ring_reduced",
        game: Game::Kotor1,
        module: "tar_m02ac",
        globals: &[("Tar_Duel", 6)],
        take: &[Beat::Wait(1)],
        during: During::Group,
        back: Some(&[Beat::Wait(1)]),
        ..BASE
    },
];

pub fn probes() -> Checks {
    let discovery = crate::discover();
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let mut checks = Vec::new();
    for game in [Game::Kotor1, Game::Kotor2] {
        if discovery.get(game).is_none() {
            eprintln!("multi_pc_missions: no {game:?} install found, its missions are skipped");
            continue;
        }
        let inst = match Installer::new(&discovery, game, anims.clone()) {
            Ok(inst) => inst,
            Err(why) => {
                checks.push(("install_open", Err(why)));
                continue;
            }
        };
        for mission in MISSIONS.iter().filter(|mission| mission.game == game) {
            checks.push((mission.name, play(&inst, mission)));
        }
        match game {
            Game::Kotor1 => checks.push(("k1_end_m01aa_four_pcs", end_m01aa_four_pcs(&inst))),
            _ => checks.push(("tsl_401dxn_hotswap_and_save", dxn_hotswap_and_save(&inst))),
        }
        for reach in REACHES.iter().filter(|reach| reach.game == game) {
            checks.push((reach.name, party_powers(&inst, reach)));
        }
    }
    checks
}

/// A character a guest made, of `class` with the class's recommended
/// scores, named `name`.
fn creation(level: &sim::Level, name: &str, class: u8) -> Creation {
    let abilities = level
        .scripts()
        .and_then(|lib| lib.classes().classes.get(usize::from(class)))
        .map(|c| c.recommended)
        .filter(|scores| *scores != [0; 6])
        .unwrap_or([14, 12, 12, 12, 10, 10]);
    Creation {
        persona: Persona {
            slot: PcSlot::PROTAGONIST,
            appearance: 100,
            gender: 0,
            portrait: 1,
            name: name.to_string(),
        },
        abilities,
        choices: Choices {
            class,
            ability: None,
            skills: [0; 8],
            feats: Vec::new(),
            powers: Vec::new(),
        },
    }
}

/// A class each game's creation screen offers: K1's Soldier, TSL's
/// Guardian.
fn starting_class(game: Game) -> u8 {
    match game {
        Game::Kotor1 => 0,
        _ => 3,
    }
}

/// A four-seat multi-PC session on `module`, the guest's character in slot
/// `n + 1` made by a player sitting in `seats[n]`.
fn session(
    inst: &Installer,
    game: Game,
    module: &str,
    arrive: Option<&str>,
    seats: [u8; 3],
) -> Result<(SimWorld, sim::Level), String> {
    let prepared = inst.prepare(&inst.request(module, arrive, 4), false)?;
    let level = prepared.plan.level;
    let config = WorldConfig {
        seats: 4,
        guests: Guests::PartyPcs,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level.clone()).map_err(|e| e.to_string())?;
    for (n, seat) in seats.into_iter().enumerate() {
        let player = 100 + u64::from(seat);
        world.seat_player(Seat(seat), Some(PlayerId(player)), &format!("player {player}"), true);
        let made = creation(&level, &format!("guest {}", n + 1), starting_class(game));
        world
            .spawn_guest_pc(Some(Seat(seat)), &made)
            .map_err(|why| format!("seat {seat}: {why}"))?;
    }
    Ok((world, level))
}

/// A world stepped as its host steps it. Every seat sends a command. The
/// first seat answers each line of a conversation with its first reply,
/// or skips a line that offers none, and answers again each second the
/// line goes on. Every module change the scripts ask for is installed.
/// After every step it checks that no seat plays two bodies.
struct Host<'a> {
    inst: &'a Installer,
    world: SimWorld,
    snap: Snapshot,
    reply: u8,
    answered: BTreeMap<(u32, u64), u64>,
    twice: Vec<String>,
    travels: Vec<String>,
}

impl<'a> Host<'a> {
    fn new(inst: &'a Installer, mut world: SimWorld) -> Host<'a> {
        let snap = world.snapshot();
        Host {
            inst,
            world,
            snap,
            reply: 0,
            answered: BTreeMap::new(),
            twice: Vec::new(),
            travels: Vec::new(),
        }
    }

    /// One step, each guest seat sending what `guest` gives it. A line
    /// with no replies is skipped once, as a player clicks through it.
    fn step(&mut self, guest: &dyn Fn(Seat) -> Command) -> Result<(), String> {
        let (answered, now) = (&mut self.answered, self.snap.time_ms);
        let pick = self.snap.talk.conversations.iter().find_map(|c| {
            let waits = c.until_ms == u64::MAX && !c.replies.is_empty();
            let line = c.replies.is_empty();
            let due = answered
                .get(&(c.id, c.shown_ms))
                .is_none_or(|&at| now >= at + ANSWER_AGAIN_MS);
            ((waits || line) && due).then(|| {
                answered.insert((c.id, c.shown_ms), now);
                if line { Pick::Skip } else { Pick::Reply(0) }
            })
        });
        if let Some(pick) = pick {
            self.reply = answer(self.reply, pick);
        }
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            Command {
                reply: self.reply,
                ..Command::default()
            },
        );
        for seat in 1..4 {
            input.insert(Seat(seat), guest(Seat(seat)));
        }
        let tick = self.snap.tick + 1;
        self.snap = sim::step(&mut self.world, tick, &input, 8, StepReason::Authority);
        if let Err(why) = self.world.seats_played_once() {
            self.twice.push(format!("tick {tick}: {why}"));
        }
        if let Some(transition) = self.snap.transition.clone() {
            let arrive = Some(transition.tag.as_str()).filter(|tag| !tag.is_empty());
            self.travel(&transition.module, arrive)?;
        }
        Ok(())
    }

    fn wait(&mut self, seconds: u32, guest: &dyn Fn(Seat) -> Command) -> Result<(), String> {
        for _ in 0..seconds * sim::TICK_HZ {
            self.step(guest)?;
        }
        Ok(())
    }

    /// `module` installed at `arrive`, as the host installs a module change.
    fn travel(&mut self, module: &str, arrive: Option<&str>) -> Result<(), String> {
        let request = self.inst.request_from(&self.snap, module, arrive);
        let prepared = self.inst.prepare(&request, false)?;
        prepared
            .plan
            .commit(&mut self.world)
            .map_err(|e| format!("install {module}: {e}"))?;
        self.snap = self.world.snapshot();
        self.travels.push(module.to_ascii_lowercase());
        Ok(())
    }

    /// The module's script `script` run for the protagonist at the end of
    /// the next step, its first script parameter `param`. The protagonist
    /// is also the object entering or leaving, for a trigger's script.
    fn run(&mut self, script: &str, param: i32) -> Result<(), String> {
        let library = self.world.level().scripts().ok_or("the module has no scripts")?;
        library
            .program(script)
            .ok_or(format!("{script}: not among the module's scripts"))?;
        let me = self.snap.body(Seat(0)).ok_or("no protagonist")?.id;
        let me = script_ncs::vm::ObjectId(me.0);
        let mut pending = sim::script::Pending::new(script, me);
        pending.entering = Some(me);
        pending.params = Some(Arc::new(fmt_odyssey::dlg::Call {
            script: script.to_string(),
            ints: [param, 0, 0, 0, 0],
            string: Vec::new(),
        }));
        let mut state = self.world.script_state().clone();
        state.pending.push_back(pending);
        self.world.set_script_state(state);
        self.step(&idle)
    }

    fn play(&mut self, beats: &[Beat]) -> Result<(), String> {
        for beat in beats {
            match *beat {
                Beat::Wait(seconds) => self.wait(seconds, &idle)?,
                Beat::Run(script, param) => self.run(script, param)?,
                Beat::Travel(module, arrive) => self.travel(module, arrive)?,
            }
        }
        Ok(())
    }

    /// The first entity tagged `tag` in the area.
    fn tagged(&self, tag: &str) -> Option<SimId> {
        let objects = sim::Instances::in_snapshot(self.world.level(), &self.snap);
        self.snap
            .entities
            .iter()
            .find(|entity| {
                objects
                    .of_entity(entity)
                    .is_some_and(|object| object.tag.eq_ignore_ascii_case(tag))
            })
            .map(|entity| entity.id)
    }

    fn module(&self) -> String {
        self.snap
            .place
            .as_ref()
            .map_or_else(String::new, |place| place.module.to_ascii_lowercase())
    }
}

/// A seat that sends nothing.
fn idle(_: Seat) -> Command {
    Command::default()
}

/// A seat that runs forward and presses attack.
fn pushing(_: Seat) -> Command {
    Command {
        forward: 127,
        buttons: sim::buttons::ATTACK,
        ..Command::default()
    }
}

fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The guest's characters' bodies, slots 1 to 3, as `snap` has them.
fn guests(snap: &Snapshot) -> Vec<Option<&sim::EntityState>> {
    (1..=3).map(|slot| snap.avatar(PcSlot(slot))).collect()
}

/// How long the first seat waits before it answers a line again that its
/// answer did not end (ms).
const ANSWER_AGAIN_MS: u64 = 1000;

/// How far a guest's character may stand from the leader once the story
/// gives control back: a party arrival's spots are within a few metres.
const BESIDE_M: f32 = 8.0;

fn play(inst: &Installer, mission: &Mission) -> Result<String, String> {
    let (mut world, level) = session(
        inst,
        mission.game,
        mission.module,
        mission.arrive,
        mission.seats,
    )?;
    let mut state = world.script_state().clone();
    for &(npc, template) in mission.npcs {
        state.party.available.insert(
            npc,
            Npc {
                template: template.to_string(),
                object: None,
                kept: None,
                template_data: None,
            },
        );
    }
    for &(pup, template) in mission.puppets {
        state.party.puppets.insert(
            pup,
            sim::script::party::Puppet {
                template: template.to_string(),
                object: None,
                owner: None,
                joined: false,
            },
        );
    }
    world.set_script_state(state);
    let globals: Vec<(String, i32)> = mission
        .globals
        .iter()
        .map(|&(name, value)| (name.to_string(), value))
        .collect();
    crate::by_hand::set_globals(&mut world, &globals);
    drop(level);
    let mut host = Host::new(inst, world);
    host.play(mission.take)?;
    let mut lines = vec![format!("taken over in {}", host.module())];
    let mut ok = match mission.during {
        During::Hidden => hidden(&mut host, &mut lines)?,
        During::Duel(tag) => duel(&mut host, tag, &mut lines)?,
        During::Group => group(&host, &mut lines),
    };
    match mission.back {
        Some(back) => {
            host.play(back)?;
            ok &= given_back(&mut host, mission, &mut lines)?;
        }
        None => lines.push("the give-back is not reached headless".into()),
    }
    if !host.twice.is_empty() {
        ok = false;
        lines.push(format!("a seat played two bodies: {:?}", host.twice));
    }
    if !host.travels.is_empty() {
        lines.push(format!("modules installed {:?}", host.travels));
    }
    check(ok, lines.join("; "))
}

/// The story hides every guest's character: each is out of the area, and
/// stays where it is while its seat runs forward and presses attack.
fn hidden(host: &mut Host, lines: &mut Vec<String>) -> Result<bool, String> {
    let switched = host.world.script_state().party.switched;
    let minigame = host.snap.minigame.is_some();
    let before: Vec<Option<[f32; 3]>> = guests(&host.snap)
        .iter()
        .map(|body| body.map(|e| e.position))
        .collect();
    host.wait(2, &pushing)?;
    let snap = &host.snap;
    let mut ok = switched.is_some() || minigame;
    lines.push(format!("switched to {switched:?}, minigame {minigame}"));
    for (n, body) in guests(snap).into_iter().enumerate() {
        let slot = n as u8 + 1;
        let entry = snap.pc_entry(slot).ok_or(format!("no entry in slot {slot}"))?;
        let away = body.is_some_and(|e| snap.away(e));
        let still = match (before[n], body) {
            (Some(was), Some(e)) => flat(was, e.position) < 0.01,
            _ => false,
        };
        ok &= entry.hidden && away && still;
        lines.push(format!(
            "slot {slot}: hidden {}, away {away}, still while its seat pressed {still}",
            entry.hidden
        ));
    }
    Ok(ok)
}

/// A formal TSL duel: the forfeit conditions are set and the guests'
/// characters stay in the area. Each guest, armed with a blaster and
/// standing four metres from the opponent, fires at it for three seconds,
/// then casts Force Storm at it from its seat for three seconds, having
/// learned the power as a script grants one. The opponent loses no hit
/// points and the duel goes on. The opponent is first made hostile to the
/// party, as a script turns a duelist on the player
/// (`ChangeToStandardFaction`). The control is a copy of the world with the
/// forfeit cleared, where the same volley and the same power are made from
/// the same places, and the line says what they took there. On these
/// modules, played headless, neither takes hit points even outside the
/// duel, so this row shows only that nothing gets through in the duel. The
/// sim's probe `formal_duel_spares_the_opponent` proves the sparing itself,
/// each attack with a control that lands.
fn duel(host: &mut Host, tag: &str, lines: &mut Vec<String>) -> Result<bool, String> {
    let forfeit = host.world.script_state().party.forfeit;
    let opponent = host.tagged(tag).ok_or(format!("no creature tagged {tag}"))?;
    let snap = &host.snap;
    let present = guests(snap)
        .iter()
        .all(|body| body.is_some_and(|e| !snap.away(e)));
    let mut ok = forfeit != 0 && present;
    lines.push(format!("forfeit {forfeit:#x}, guests in the area {present}"));
    hostile(host, tag)?;
    let mut control = Host::new(host.inst, copy(host)?);
    let mut state = control.world.script_state().clone();
    state.party.forfeit = 0;
    control.world.set_script_state(state);
    type Attack = fn(&mut Host, SimId) -> Result<bool, String>;
    let attacks: [(&str, Attack); 2] = [("fired", volley), ("cast Force Storm", storm)];
    for (what, attack) in attacks {
        let outside = took(&mut control, opponent, attack)?;
        let inside = took(host, opponent, attack)?;
        let still = host.world.script_state().party.forfeit;
        ok &= outside.1 && inside.0 == 0 && inside.1 && still == forfeit;
        lines.push(format!(
            "the guests {what} at {tag} for 3 s: it lost {} hit points outside the duel and {} in it \
             (every guest able: {}, {}), forfeit after {still:#x}",
            outside.0, inside.0, outside.1, inside.1
        ));
    }
    Ok(ok)
}

/// The creature tagged `tag` made hostile to the party by a queued
/// `ChangeToStandardFaction`, as the games' scripts make a creature
/// hostile.
fn hostile(host: &mut Host, tag: &str) -> Result<(), String> {
    use sim::script::calls::{Call, by_tag, int};
    let faction = i32::from(sim::combat::sheet::factions::HOSTILE_1);
    let change = sim::script::calls::queued(&[
        vec![int(faction)],
        by_tag(tag, 0),
        vec![Call::Routine("ChangeToStandardFaction", 2)],
    ])?;
    let mut state = host.world.script_state().clone();
    state
        .pending
        .push_back(sim::script::Pending::new(&change, sim::script::MODULE));
    host.world.set_script_state(state);
    host.step(&idle)
}

/// A copy of `host`'s world as its last step left it, its scripts' state
/// too.
fn copy(host: &Host) -> Result<SimWorld, String> {
    let mut copy = SimWorld::from_snapshot(&host.snap, host.world.level().clone())
        .map_err(|e| e.to_string())?;
    copy.set_script_state(host.world.script_state().clone());
    Ok(copy)
}

/// The hit points `attack` takes from `target` in `host`, and whether every
/// guest's character could make the attack.
fn took(host: &mut Host, target: SimId, attack: fn(&mut Host, SimId) -> Result<bool, String>) -> Result<(i32, bool), String> {
    let hp = |host: &Host| {
        host.snap
            .get(target)
            .and_then(|e| e.fighter)
            .map_or(0, |f| f.hp)
    };
    let before = hp(host);
    let able = attack(host, target)?;
    Ok((before - hp(host), able))
}

/// Each guest's character stood four metres from `target`, facing it,
/// queued as a script's jump. The yaw each seat faces it with, by seat.
fn surround(host: &mut Host, target: SimId) -> Result<[f32; 4], String> {
    let there = host
        .snap
        .get(target)
        .map(|e| e.position)
        .ok_or("the opponent is gone")?;
    let mut state = host.world.script_state().clone();
    let mut yaws = [0.0f32; 4];
    for (n, body) in guests(&host.snap).into_iter().enumerate() {
        let body = body.ok_or("a guest's character has no body")?;
        let bearing = (n as f32) * 2.1;
        let stand = [
            there[0] + 4.0 * bearing.cos(),
            there[1] + 4.0 * bearing.sin(),
            there[2],
        ];
        let facing = (there[1] - stand[1])
            .atan2(there[0] - stand[0])
            .to_degrees();
        yaws[usize::from(seat_of(host, n)?.0)] = facing;
        state
            .actions
            .entry(body.id.0)
            .or_default()
            .push(sim::script::actions::Queued {
                action: sim::script::actions::Action::Jump {
                    to: sim::script::actions::Target::Point(stand, facing),
                },
                started_ms: None,
            });
    }
    host.world.set_script_state(state);
    Ok(yaws)
}

/// Each guest's character given 100 more Force points at most by a queued
/// `AddBonusForcePoints`, as a script raises them, and then its full Force
/// points by the console's heal from its own seat, once the host lets
/// every player cheat. A new character's few Force points pay for no
/// Force Storm.
fn empowered(host: &mut Host) -> Result<(), String> {
    use fmt_odyssey::ncs::{Const, Op};
    use sim::action::CheatOrder;
    use sim::script::calls::{Call, int};
    let bodies: Vec<u32> = (guests(&host.snap).iter())
        .filter_map(|body| body.map(|e| e.id.0))
        .collect();
    let calls: Vec<Vec<Call>> = (bodies.iter())
        .map(|id| {
            vec![
                int(100),
                Call::Op(Op::Const(Const::Object(*id as i32))),
                Call::Routine("AddBonusForcePoints", 2),
            ]
        })
        .collect();
    let raise = sim::script::calls::queued(&calls)?;
    let mut state = host.world.script_state().clone();
    state
        .pending
        .push_back(sim::script::Pending::new(&raise, sim::script::MODULE));
    host.world.set_script_state(state);
    host.step(&idle)?;
    let mut input = TickInput::default();
    input.insert(Seat(0), Command::default());
    input.act(Seat(0), Action::Cheat(CheatOrder::Policy(sim::cheats::Rule::All)));
    let tick = host.snap.tick + 1;
    host.snap = sim::step(&mut host.world, tick, &input, 8, StepReason::Authority);
    let mut input = TickInput::default();
    input.insert(Seat(0), Command::default());
    for n in 0..bodies.len() {
        let seat = seat_of(host, n)?;
        input.insert(seat, Command::default());
        input.act(seat, Action::Cheat(CheatOrder::Heal { who: None }));
    }
    let tick = host.snap.tick + 1;
    host.snap = sim::step(&mut host.world, tick, &input, 8, StepReason::Authority);
    Ok(())
}

/// The seat that plays the guest's character in slot `n + 1`.
fn seat_of(host: &Host, n: usize) -> Result<Seat, String> {
    host.snap
        .pc_entry(n as u8 + 1)
        .and_then(|entry| entry.seat)
        .ok_or("a guest's character has no seat".into())
}

/// Each seat holding `buttons` towards the yaw `yaws` gives it, for
/// `seconds`.
fn hold(host: &mut Host, yaws: [f32; 4], buttons: u16, seconds: u32) -> Result<(), String> {
    let press = move |seat: Seat| Command {
        angles: sim::moves::view_angles(0.0, yaws[usize::from(seat.0)]),
        buttons,
        ..Command::default()
    };
    host.wait(seconds, &press)
}

/// Each guest's character armed with a blaster pistol from the party's
/// inventory (`Action::Equip` from its own seat), stood four metres from
/// `target` facing it, firing for three seconds. Whether every guest's
/// character held the blaster.
fn volley(host: &mut Host, target: SimId) -> Result<bool, String> {
    let library = host
        .world
        .level()
        .scripts()
        .cloned()
        .ok_or("the module has no scripts")?;
    let blaster = (0..200)
        .find_map(|row| library.gun_of_row(row))
        .ok_or("the module's items hold no gun")?
        .to_string();
    let mut state = host.world.script_state().clone();
    let mut items = Vec::new();
    for _ in 1..=3 {
        let item = state
            .make_item(library.items(), &blaster, sim::inventory::PARTY, 1, None)
            .ok_or(format!("{blaster}: no such item template"))?;
        items.push(item.0);
    }
    host.world.set_script_state(state);
    let yaws = surround(host, target)?;
    let mut input = TickInput::default();
    input.insert(Seat(0), Command::default());
    for (n, item) in items.iter().enumerate() {
        let seat = seat_of(host, n)?;
        input.insert(seat, Command::default());
        input.act(
            seat,
            Action::Equip {
                item: *item,
                slot: sim::inventory::slots::RIGHT_WEAPON,
            },
        );
    }
    let tick = host.snap.tick + 1;
    host.snap = sim::step(&mut host.world, tick, &input, 8, StepReason::Authority);
    host.wait(1, &idle)?;
    let armed = items.iter().all(|item| {
        host.world
            .script_state()
            .items
            .get(item)
            .is_some_and(|it| it.slot == Some(sim::inventory::slots::RIGHT_WEAPON))
    });
    hold(host, yaws, sim::buttons::ATTACK, 3)?;
    Ok(armed)
}

/// Force Storm granted to the protagonist by a queued `GrantSpell`, as the
/// games' scripts grant a power, which every guest's character learns too.
/// Then each guest's character, stood four metres from `target` facing it,
/// holds the Force Lightning button for three seconds, which casts the best
/// lightning it knows. Whether every guest's character learned the power.
fn storm(host: &mut Host, target: SimId) -> Result<bool, String> {
    use sim::script::calls::{Call, int};
    let row = sim::combat::spells::FORCE_POWER_FORCE_STORM;
    let grant = sim::script::calls::queued(&[vec![
        Call::Routine("GetFirstPC", 0),
        int(i32::from(row)),
        Call::Routine("GrantSpell", 2),
    ]])?;
    let mut state = host.world.script_state().clone();
    state
        .pending
        .push_back(sim::script::Pending::new(&grant, sim::script::MODULE));
    host.world.set_script_state(state);
    host.step(&idle)?;
    let learned = guests(&host.snap).iter().all(|body| {
        body.and_then(|e| e.sheet)
            .is_some_and(|sheet| sheet.powers.has(row))
    });
    empowered(host)?;
    let yaws = surround(host, target)?;
    host.wait(1, &idle)?;
    hold(host, yaws, sim::buttons::FORCE_LIGHTNING, 3)?;
    Ok(learned)
}

/// A K1 duel: no forfeit conditions, and every guest's character stays in
/// the area, shown.
fn group(host: &Host, lines: &mut Vec<String>) -> bool {
    let forfeit = host.world.script_state().party.forfeit;
    let snap = &host.snap;
    let present = (1..=3).all(|slot| {
        snap.pc_entry(slot).is_some_and(|entry| !entry.hidden)
            && snap.avatar(PcSlot(slot)).is_some_and(|e| !snap.away(e))
    });
    lines.push(format!("forfeit {forfeit:#x}, guests in the area {present}"));
    forfeit == 0 && present
}

/// Control given back: once no conversation holds the world (at most 30
/// seconds on), the first seat plays the protagonist again, no forfeit
/// conditions hold, and every guest's character is shown and played by
/// the seat its player sits in. One the story hid stands within
/// `BESIDE_M` of the leader; one that stayed in the area for a duel
/// stands where it walked.
fn given_back(host: &mut Host, mission: &Mission, lines: &mut Vec<String>) -> Result<bool, String> {
    let settled = |host: &Host| {
        !host.snap.holds_world() && (1..=3).all(|slot| host.snap.pc_entry(slot).is_some_and(|e| !e.hidden))
    };
    for _ in 0..30 * sim::TICK_HZ {
        if settled(host) {
            break;
        }
        host.step(&idle)?;
    }
    let state = host.world.script_state();
    let (switched, forfeit) = (state.party.switched, state.party.forfeit);
    let snap = &host.snap;
    let leader = snap.body(Seat(0)).ok_or("no leader")?;
    let mut ok = switched.is_none() && forfeit == 0 && leader.kind == sim::Kind::Avatar(PcSlot::PROTAGONIST);
    lines.push(format!(
        "given back in {}: switched {switched:?}, forfeit {forfeit:#x}, conversation holds the world {} {:?}",
        host.module(),
        snap.holds_world(),
        snap.talk
            .conversations
            .iter()
            .map(|c| c.dialog.clone())
            .collect::<Vec<_>>()
    ));
    for (n, seat) in mission.seats.into_iter().enumerate() {
        let slot = n as u8 + 1;
        let entry = snap.pc_entry(slot).ok_or(format!("no entry in slot {slot}"))?;
        let body = snap.avatar(PcSlot(slot)).ok_or(format!("slot {slot} has no body"))?;
        let played = entry.doing == PcDoing::Played
            && entry.seat == Some(Seat(seat))
            && snap.body(Seat(seat)).is_some_and(|b| b.id == body.id);
        let apart = flat(body.position, leader.position);
        let shown = !entry.hidden && !snap.away(body);
        let beside = apart <= BESIDE_M || !matches!(mission.during, During::Hidden);
        ok &= played && shown && beside;
        lines.push(format!(
            "slot {slot}: shown {shown}, played by seat {seat} {played}, {apart:.1} m from the leader"
        ));
    }
    Ok(ok)
}

/// Four characters spawn on the Endar Spire and stay alive and in the area.
fn end_m01aa_four_pcs(inst: &Installer) -> Result<String, String> {
    let (world, _) = session(inst, Game::Kotor1, "end_m01aa", None, [1, 2, 3])?;
    let mut host = Host::new(inst, world);
    host.wait(1, &idle)?;
    let snap = &host.snap;
    let all_alive = (0..=3u8).all(|slot| {
        snap.avatar(PcSlot(slot))
            .is_some_and(|e| !snap.away(e) && e.fighter.is_some_and(|f| f.alive()))
    });
    check(
        all_alive && snap.pc_roster.len() == 3 && host.twice.is_empty(),
        format!(
            "four characters alive in the area {all_alive}, roster {}, a seat playing two bodies {:?}",
            snap.pc_roster.len(),
            host.twice
        ),
    )
}

/// On Dxun a guest's seat plays a companion and then its own character
/// again, its character following the party meanwhile. The co-op save
/// loaded alone parks every guest's character, and loaded for four seats
/// gives the character back to the seat that claims it.
fn dxn_hotswap_and_save(inst: &Installer) -> Result<String, String> {
    let (mut world, level) = session(inst, Game::Kotor2, "401dxn", None, [1, 2, 3])?;
    let library = level.scripts().cloned().ok_or("the module has no scripts")?;
    library
        .creature("p_atton")
        .ok_or("p_atton: no such creature template")?;
    crate::by_hand::party(&mut world, &["p_atton".to_string()], Some(inst))?;
    let mut host = Host::new(inst, world);
    host.wait(1, &idle)?;
    let atton = host
        .world
        .script_state()
        .party
        .available
        .get(&0)
        .and_then(|npc| npc.object)
        .map(SimId)
        .ok_or("Atton did not join")?;
    let own = host.snap.avatar(PcSlot(1)).ok_or("slot 1 has no body")?.id;
    let act = |host: &mut Host, action: Action| -> Result<(), String> {
        let mut input = TickInput::default();
        for seat in 0..4 {
            input.insert(Seat(seat), Command::default());
        }
        input.act(Seat(1), action);
        let tick = host.snap.tick + 1;
        host.snap = sim::step(&mut host.world, tick, &input, 8, StepReason::Authority);
        host.wait(1, &idle)
    };
    act(&mut host, Action::Play(atton))?;
    let swapped = host.snap.body(Seat(1)).is_some_and(|b| b.id == atton)
        && host
            .snap
            .pc_entry(1)
            .is_some_and(|e| e.doing == PcDoing::Following);
    act(&mut host, Action::Play(own))?;
    let returned = host.snap.body(Seat(1)).is_some_and(|b| b.id == own);
    let save = Save {
        hz: sim::TICK_HZ,
        level: level.id(),
        snapshot: host.world.snapshot(),
        script: host.world.script_state().clone(),
        stances: host.world.stance_ids(),
        power_labels: Vec::new(),
        feat_labels: Vec::new(),
        mods: Vec::new(),
    };
    let solo = save.world(&level, 1, None)?.snapshot();
    let parked = (1..=3u8).all(|slot| solo.avatar(PcSlot(slot)).is_none_or(|e| solo.away(e)));
    let mut coop = save.world(&level, 4, None)?;
    coop.claim_pc(1, Seat(1)).map_err(|why| why.to_string())?;
    let back = coop.snapshot();
    let reclaimed = back.avatar(PcSlot(1)).is_some_and(|e| !back.away(e));
    check(
        swapped && returned && parked && reclaimed && host.twice.is_empty(),
        format!(
            "seat 1 played Atton {swapped}, its own character again {returned}; loaded alone every guest's character parked {parked}; loaded for four, slot 1 claimed {reclaimed}; a seat playing two bodies {:?}",
            host.twice
        ),
    )
}

/// The powers of a game that work on the whole party, cast in a session
/// with two companions and three guests' characters.
struct Reach {
    name: &'static str,
    game: Game,
    module: &'static str,
    companions: [&'static str; 2],
    /// The `spells.2da` rows, each with its name for the report and its Force
    /// points for a caster who is neither light nor dark.
    powers: &'static [(u16, &'static str, i32)],
}

const REACHES: &[Reach] = &[
    Reach {
        name: "k1_party_powers_reach_guests",
        game: Game::Kotor1,
        module: "tar_m02aa",
        companions: ["p_carth", "p_bastilla"],
        powers: &[
            (10, "Cure", 25),
            (28, "Heal", 25),
            (40, "Energy Resistance", 10),
            (22, "Force Valor", 20),
        ],
    },
    Reach {
        name: "tsl_party_powers_reach_guests",
        game: Game::Kotor2,
        module: "401dxn",
        companions: ["p_atton", "p_handmaiden"],
        powers: &[
            (10, "Cure", 30),
            (28, "Heal", 30),
            (134, "Master Heal", 25),
            (138, "Battle Meditation", 35),
            (140, "Master Battle Meditation", 35),
            (167, "Inspire Followers", 20),
            (22, "Force Valor", 25),
        ],
    },
];

/// Hit points each character has at most, and has left before each cast, so
/// that no cast heals anyone fully.
const MOST_HP: u16 = 500;
const HURT_HP: i32 = 100;
const MORE_FP: u16 = 300;

/// A character's state after a cast.
struct After {
    /// The hundredths of a hit point it gained.
    gained: i32,
    /// How many lasting effects of the power it has.
    lasting: i32,
    /// The fewest hundredths of a Force point it had meanwhile.
    least_fp: i32,
}

/// Each power of `reach` cast by the host's character, by a companion and by
/// a guest's character, with the game's own impact script. The party stands
/// together, within every power's range. Each time the power must do the
/// same for all six characters. A power that did nothing for the caster
/// fails too.
fn party_powers(inst: &Installer, reach: &Reach) -> Result<String, String> {
    let (mut world, _) = session(inst, reach.game, reach.module, None, [1, 2, 3])?;
    let companions = reach.companions.map(str::to_string);
    crate::by_hand::party(&mut world, &companions, Some(inst))?;
    let mut host = Host::new(inst, world);
    host.wait(2, &idle)?;
    let mut party = vec![host.snap.body(Seat(0)).ok_or("no protagonist")?.id];
    for npc in host.world.script_state().party.available.values() {
        party.extend(npc.object.map(SimId));
    }
    party.extend(guests(&host.snap).into_iter().flatten().map(|e| e.id));
    if party.len() != 6 {
        return Err(format!("{} of six characters are here", party.len()));
    }
    prepare(&mut host, &party, reach.powers)?;
    let rested = cast(&host, &party, party[0], None)?;
    let (mut lines, mut wrong) = (Vec::new(), Vec::new());
    for &(row, power, cost) in reach.powers {
        for (who, caster) in [("host", 0), ("companion", 1), ("guest", 3)] {
            let after = cast(&host, &party, party[caster], Some(row))?;
            let spent = (rested[caster].least_fp - after[caster].least_fp) / 100;
            // A lasting effect may change what a character regenerates by its
            // own scores, so only a power without one is judged by what it
            // healed.
            let did: Vec<i32> = (after.iter().zip(&rested))
                .map(|(after, rested)| match after.lasting {
                    0 => (after.gained - rested.gained + 50).div_euclid(100),
                    lasting => lasting,
                })
                .collect();
            let line = format!("{power} by the {who}: {spent} Force points, {did:?}");
            if !(1..=cost).contains(&spent) || did[caster] == 0 || did.iter().any(|d| *d != did[caster]) {
                wrong.push(line.clone());
            }
            lines.push(line);
        }
    }
    check(
        wrong.is_empty() && host.twice.is_empty(),
        format!(
            "hit points healed, or else lasting effects, of the host, two companions and three guests: {}; not the same for all six: {}",
            lines.join("; "),
            wrong.len()
        ),
    )
}

/// Every character of `party` taught `powers`, with `MOST_HP` hit points at
/// most, of which `HURT_HP` are left, and enough Force points for each cast.
fn prepare(host: &mut Host, party: &[SimId], powers: &[(u16, &str, i32)]) -> Result<(), String> {
    for entity in (host.snap.entities.iter_mut()).filter(|e| party.contains(&e.id)) {
        let (Some(sheet), Some(fighter)) = (&mut entity.sheet, &mut entity.fighter) else {
            return Err("a character has no sheet".into());
        };
        sheet.max_hp = MOST_HP;
        // A player's character with a Jedi class has the points of its levels
        // and the bonus, and any other character `max_fp`.
        sheet.max_fp = MORE_FP;
        sheet.bonus_fp = MORE_FP as i16;
        for (row, ..) in powers {
            sheet.powers.insert(*row);
        }
        fighter.hp = HURT_HP * 100;
        fighter.fp = i32::from(sheet.force_points()) * 100;
    }
    Ok(())
}

/// The power of `row`, or none, cast by `caster` in a copy of `host`'s world
/// that then goes on for four seconds. The state of each of `party` after it.
fn cast(
    host: &Host,
    party: &[SimId],
    caster: SimId,
    row: Option<u16>,
) -> Result<Vec<After>, String> {
    use sim::script::actions::{Action as Queue, Queued, Target};
    let fighter = |host: &Host, id: SimId| {
        (host.snap.get(id))
            .and_then(|e| e.fighter)
            .ok_or("a character is gone")
    };
    let mut world = copy(host)?;
    let mut state = world.script_state().clone();
    let queue = state.actions.entry(caster.0).or_default();
    queue.clear();
    queue.extend(row.map(|row| Queued {
        action: Queue::Cast {
            row,
            target: Target::Object(script_ncs::vm::ObjectId(caster.0)),
            fake: false,
            cheat: false,
        },
        started_ms: None,
    }));
    world.set_script_state(state);
    let mut run = Host::new(host.inst, world);
    let mut least = vec![i32::MAX; party.len()];
    for _ in 0..4 * sim::TICK_HZ {
        run.step(&idle)?;
        for (least, &id) in least.iter_mut().zip(party) {
            *least = (*least).min(fighter(&run, id)?.fp);
        }
    }
    (party.iter().zip(least))
        .map(|(&id, least_fp)| {
            let after = fighter(&run, id)?;
            let lasting = (after.effects.lasting.iter().flatten())
                .filter(|effect| Some(effect.spell) == row)
                .count();
            Ok(After {
                gained: after.hp - HURT_HP * 100,
                lasting: lasting as i32,
                least_fp,
            })
        })
        .collect()
}
