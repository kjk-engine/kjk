//! `kjk sim probes --only "tsl workbench"`: TSL's prologue's workbench on
//! the game's own data. In the Ebon Hawk (001EBO) as a new game starts it,
//! the party given blasters, the game's own `k_workbench_tut` (what the
//! garage workbench's tutorial runs) opens the bench: item creation on
//! `tutitemcreate.2da`, upgrading disabled, the player's skills. Blasters
//! are broken down until the components reach a repair kit's price
//! (`G_I_DRDREPEQP001`, the "Repair Kit" the tutorial asks for), which is
//! then made: the components spent, the kit carried. A second check makes
//! sure T3-M4 starts the prologue with nothing in his hands, on his sheet
//! as well as among his items. In a third check Bao-Dur leads the party
//! and uses the Ebon Hawk's workbench (003ebo), answering its conversation
//! as a player would. The main character keeps the game's own rank in
//! Awareness, which is 1. Bao-Dur must be the bench's maker, as
//! TSL's panel reads the character the player controls. He must then make
//! the upgrade `u_r_targ_01`, which needs 4 ranks of Awareness, more than
//! the main character has and no more than Bao-Dur has. Skipped without
//! TSL.

use std::sync::Arc;

use sim::action::{Action, Workbench};
use sim::combat::sheet::skills::AWARENESS;
use sim::notice::{Bench, Notice, Screen};
use sim::probe::{Checks, check};
use sim::script::actions::{self, Queued, Target};
use sim::script::dialogue::{Pick, answer};
use vfs::Game;

use crate::dialogue_verbs::{Run, play};
use crate::lifecycle::Installer;

const BLASTER: &str = "w_blaste_03";
const KIT: &str = "g_i_drdrepeqp001";
/// The upgrade Bao-Dur makes in the third check, and the ranks of
/// Awareness it needs.
const UPGRADE: &str = "u_r_targ_01";
const UPGRADE_RANKS: u8 = 4;
/// The replies of the workbench's conversation (`workbnch`) that open the
/// bench to create items: "[Use the workbench to create or breakdown
/// items.]". The conversation shows one of the two.
const CREATE_REPLIES: [u32; 2] = [1, 2];

pub fn probes() -> Checks {
    let discovery = crate::discover();
    if discovery.get(Game::Kotor2).is_none() {
        return Vec::new();
    }
    vec![
        ("tsl: the prologue's workbench breaks down and makes a repair kit", run(&discovery)),
        ("tsl: T3-M4 starts the prologue with empty hands", t3_unarmed(&discovery)),
        ("tsl: the workbench uses the leading companion's skills", leader_makes(&discovery)),
        ("tsl: 232tel Czerka salvager follows and triggers escape", czerka_escape(&discovery)),
    ]
}

/// TSL's prologue makes T3-M4 from `p_t3m4`, whose template puts a mining
/// laser in his right hand, and `a_bet3m4` destroys that laser in the same
/// step (Discord, 2026-11-17: the equip page showed a blaster in his hand
/// that was no item and could not be taken off). His sheet must be unarmed,
/// as no item is in his hands.
fn t3_unarmed(discovery: &vfs::Discovery) -> Result<String, String> {
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let installer = Installer::new(discovery, Game::Kotor2, anims)?;
    let mut world = play(&installer, "001ebo", &Run { seconds: 1, ..Run::default() })?.world;
    let snapshot = world.snapshot();
    let state = world.script_state();
    let t3 = state.party.switched_body().ok_or("the prologue plays no companion")?;
    let in_hands: Vec<&str> = state
        .items
        .values()
        .filter(|item| item.holder == t3 && matches!(item.slot, Some(4 | 5)))
        .map(|item| item.template.as_str())
        .collect();
    let sheet = snapshot
        .get(sim::SimId(t3))
        .and_then(|entity| entity.sheet)
        .ok_or("T3-M4 has no sheet")?;
    let armed = sheet.weapons.map(|weapon| weapon.is_some());
    check(
        in_hands.is_empty() && armed == [false, false],
        format!("items in his hands {in_hands:?}, sheet armed in each hand {armed:?}"),
    )
}

/// Seat 0 stepped once with `action`, if any: what it was told.
fn step(world: &mut sim::SimWorld, action: Option<Action>) -> Vec<Notice> {
    step_with_reply(world, 0, action).1
}

/// Seat 0 stepped once with `reply` held and `action`, if any: the world
/// after the step, and what seat 0 was told.
fn step_with_reply(
    world: &mut sim::SimWorld,
    reply: u8,
    action: Option<Action>,
) -> (sim::Snapshot, Vec<Notice>) {
    let mut input = sim::TickInput::default();
    input.insert(
        sim::Seat(0),
        sim::Command {
            reply,
            ..sim::Command::default()
        },
    );
    if let Some(action) = action {
        input.act(sim::Seat(0), action);
    }
    let tick = world.tick() + 1;
    let rate = sim::TickRate::default();
    let snapshot = sim::step(world, tick, &input, rate.msec(tick), sim::StepReason::Authority);
    let told = world
        .take_notices()
        .into_iter()
        .map(|(_, notice)| notice)
        .collect();
    (snapshot, told)
}

/// Seat 0's character uses the area's workbench, as a player's click does,
/// and answers its conversation (`workbnch`) with the reply that opens the
/// bench to create items. It gives the screen shown and the conversation's
/// listener.
fn use_bench(world: &mut sim::SimWorld) -> Result<(Bench, Option<u32>), String> {
    let snapshot = world.snapshot();
    let objects = sim::Instances::in_snapshot(world.level(), &snapshot);
    let (object, there) = snapshot
        .entities
        .iter()
        .find_map(|entity| {
            let sim::Kind::Object(_, index) = entity.kind else {
                return None;
            };
            let object = objects.of_entity(entity)?;
            object
                .conversation
                .eq_ignore_ascii_case("workbnch")
                .then_some((index, object.position))
        })
        .ok_or("no workbench in the area")?;
    let me = crate::cast::me(&snapshot, sim::Seat(0)).ok_or("no character for seat 0")?;
    let here = snapshot
        .get(sim::SimId(me.0))
        .ok_or("no body for seat 0")?
        .position;
    let (dx, dy) = (here[0] - there[0], here[1] - there[1]);
    let apart = dx.hypot(dy).max(f32::EPSILON);
    let stand = [there[0] + dx / apart, there[1] + dy / apart, there[2]];
    let facing = (there[1] - stand[1])
        .atan2(there[0] - stand[0])
        .to_degrees();
    let mut state = world.script_state().clone();
    state.actions.entry(me.0).or_default().push(Queued {
        action: actions::Action::Jump {
            to: Target::Point(stand, facing),
        },
        started_ms: None,
    });
    world.set_script_state(state);
    step(world, None);
    step(world, None);
    let mut action = Some(Action::Use {
        object,
        verb: sim::action::Verb::Use,
    });
    let (mut reply, mut listener) = (0, None);
    for _ in 0..30 * sim::TICK_HZ {
        let (snapshot, told) = step_with_reply(world, reply, action.take());
        let shown = told.into_iter().find_map(|notice| match notice {
            Notice::Show(Screen::Workbench(bench)) => Some(bench),
            _ => None,
        });
        if let Some(opened) = shown {
            return Ok((opened, listener));
        }
        let offered = snapshot.talk.conversations.iter().find_map(|talk| {
            let nth = talk
                .replies
                .iter()
                .position(|reply| CREATE_REPLIES.contains(reply))?;
            (talk.until_ms == u64::MAX).then_some((talk.listener.0, nth))
        });
        if let Some((by, nth)) = offered.filter(|_| listener.is_none()) {
            listener = Some(by);
            reply = answer(reply, Pick::Reply(nth as u8));
        }
    }
    Err("using the workbench opened no bench".into())
}

fn run(discovery: &vfs::Discovery) -> Result<String, String> {
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let installer = Installer::new(discovery, Game::Kotor2, anims)?;
    let run = Run {
        seconds: 1,
        items: vec![(BLASTER.into(), 12)],
        ..Run::default()
    };
    let mut world = play(&installer, "001ebo", &run)?.world;
    crate::by_hand::queue_scripts(&mut world, &["k_workbench_tut".into()])?;
    let opened = (0..4)
        .flat_map(|_| step(&mut world, None))
        .find_map(|notice| match notice {
            Notice::Show(Screen::Workbench(bench)) => Some(bench),
            _ => None,
        })
        .ok_or("k_workbench_tut opened no workbench")?;
    let bench = Workbench::from(&opened);
    let library = world.level().scripts().cloned().ok_or("no scripts")?;
    let shop = library.workshop();
    let row = shop
        .table(&bench.list)
        .and_then(|table| table.iter().position(|recipe| recipe.template == KIT))
        .ok_or(format!("{KIT}: not in {}", bench.list))?;
    let kit = library.items().get(KIT).ok_or(format!("{KIT}: no template"))?;
    let price = i32::try_from(shop.price(kit.into())).unwrap_or(i32::MAX);
    let mut yields = Vec::new();
    while world.script_state().components < price {
        let state = world.script_state();
        let Some(blaster) = state
            .items
            .iter()
            .find(|(_, item)| item.template == BLASTER && item.holder == sim::inventory::PARTY)
            .map(|(id, _)| *id)
        else {
            break;
        };
        let before = state.components;
        let told = step(
            &mut world,
            Some(Action::Breakdown {
                bench: bench.clone(),
                item: blaster,
            }),
        );
        yields.push(world.script_state().components - before);
        if world.script_state().components == before {
            return Err(format!("a breakdown came to nothing: {told:?}"));
        }
    }
    let before = world.script_state().components;
    let told = step(
        &mut world,
        Some(Action::Create {
            bench: bench.clone(),
            row: row as u16,
        }),
    );
    let state = world.script_state();
    let kits: Vec<&str> = state
        .items
        .values()
        .filter(|item| item.template == KIT && item.holder == sim::inventory::PARTY)
        .filter_map(|item| Some(library.items().get(&item.template)?.written_tag()))
        .collect();
    let left = state.components;
    check(
        opened.list == "tutitemcreate"
            && !opened.upgrade
            && !yields.is_empty()
            && left == before - price
            && kits == ["G_I_DRDREPEQP001"],
        format!(
            "bench {opened:?}; blasters broken down for {yields:?} components; the kit's price \
             {price} of {before}, {left} left, kits carried {kits:?}, told {told:?}"
        ),
    )
}

/// A party member's total in skill `skill` as the bench reads it.
fn rank(
    snapshot: &sim::Snapshot,
    library: &sim::script::Library,
    id: sim::SimId,
    skill: u8,
) -> Option<u8> {
    let entity = snapshot.get(id)?;
    let (sheet, fighter) = (entity.sheet?, entity.fighter.as_ref()?);
    let now = sim::combat::effects::sheet_now(sheet, fighter, snapshot.time_ms);
    Some(sim::script::workbench::total(
        Some(library),
        &sheet,
        &now,
        skill,
    ))
}

/// The module doc's third check. The bench's conversation opens the screen
/// with `k_workbench_bd` or `k_workbench_bdm`, which pass `GetFirstPC()`,
/// the main character.
fn leader_makes(discovery: &vfs::Discovery) -> Result<String, String> {
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let installer = Installer::new(discovery, Game::Kotor2, anims)?;
    let run = Run {
        seconds: 1,
        party: vec!["p_baodur".into()],
        ..Run::default()
    };
    let mut world = play(&installer, "003ebo", &run)?.world;
    let main = crate::cast::me(&world.snapshot(), sim::Seat(0)).ok_or("no main character")?;
    // The module's enter script runs in the step that `--party` picks him
    // in, and it takes the party apart. He is picked again after it.
    let npc = *world
        .script_state()
        .party
        .available
        .keys()
        .next()
        .ok_or("Bao-Dur is not available")?;
    let mut state = world.script_state().clone();
    state.party.selection = Some(sim::script::party::Selection::in_play());
    world.set_script_state(state);
    step(&mut world, Some(Action::ChooseParty(Some([npc, u8::MAX]))));
    let bao_dur = world
        .script_state()
        .party
        .creatures()
        .next()
        .ok_or("Bao-Dur did not join")?;
    step(&mut world, Some(Action::Lead(sim::SimId(bao_dur))));
    let mut state = world.script_state().clone();
    state.components = 5000;
    world.set_script_state(state);
    let (opened, listener) = use_bench(&mut world)?;
    let library = world.level().scripts().cloned().ok_or("no scripts")?;
    let snapshot = world.snapshot();
    let (row, recipe) = library
        .workshop()
        .table(&opened.list)
        .ok_or(format!("{}: no such table", opened.list))?
        .iter()
        .enumerate()
        .find(|(_, recipe)| recipe.template.eq_ignore_ascii_case(UPGRADE))
        .ok_or(format!("{UPGRADE}: not in {}", opened.list))?;
    let skill = recipe.base_skill;
    let ranks = |id: u32| {
        rank(&snapshot, &library, sim::SimId(id), skill).ok_or(format!("no ranks for {id}"))
    };
    let (main_rank, his_rank) = (ranks(main.0)?, ranks(bao_dur)?);
    let held = |world: &sim::SimWorld| {
        world
            .script_state()
            .items
            .values()
            .filter(|item| item.template == recipe.template && item.holder == sim::inventory::PARTY)
            .count()
    };
    let before = held(&world);
    let told = step(
        &mut world,
        Some(Action::Create {
            bench: Workbench::from(&opened),
            row: row as u16,
        }),
    );
    let made = held(&world) - before;
    check(
        opened.maker == bao_dur
            && listener == Some(bao_dur)
            && usize::from(skill) == AWARENESS
            && recipe.skill == UPGRADE_RANKS
            && main_rank < UPGRADE_RANKS
            && his_rank >= UPGRADE_RANKS
            && made == 1,
        format!(
            "bench {opened:?} opened in a conversation with {listener:?}, with Bao-Dur {bao_dur} \
             leading and the main character {}. {UPGRADE} needs {} in skill {skill}. The main \
             character has {main_rank} and Bao-Dur {his_rank}. Made {made}, told {told:?}",
            main.0, recipe.skill
        ),
    )
}

/// Underground Base (`232tel`): rescuing `Salvage` sets local bool 30 so his
/// heartbeat (`k_userdef_czerka`) moves him toward the party leader; bringing
/// him into `tr_czerka_escape` (`newgeneric002`) fires his thank-you line
/// (`czerka` E12) and, when TSLRCM's `a_special_influence` is present with
/// Bao-Dur in the party, sets `000_React = 2` and opens Bao-Dur's `000react`.
fn czerka_escape(discovery: &vfs::Discovery) -> Result<String, String> {
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let installer = Installer::new(discovery, Game::Kotor2, anims)?;
    let run = Run {
        seconds: 30,
        talk: Some(crate::by_hand::Talk {
            tag: "Salvage".into(),
            dialog: None,
        }),
        party: vec!["p_baodur".into()],
        picks: vec![1, 1],
        ..Run::default()
    };
    let mut world = play(&installer, "232tel", &run)?.world;
    let snapshot = world.snapshot();
    let objects = sim::Instances::in_snapshot(world.level(), &snapshot);
    let pc = snapshot
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
        .ok_or("no player")?
        .id
        .0;
    let salvage = snapshot
        .entities
        .iter()
        .find(|e| {
            objects
                .of_entity(e)
                .is_some_and(|o| o.tag.eq_ignore_ascii_case("Salvage"))
        })
        .ok_or("no Salvage")?;
    let salvage_id = salvage.id.0;
    let salvage_start = salvage.position;
    let bool30 = world
        .script_state()
        .locals
        .get(&(sim::LocalOwnerKey::Entity(salvage_id), 0, 30))
        .copied()
        .unwrap_or(0)
        != 0;

    // Move the player ~6m south of Salvage and step 7s so k_def_heartbt01 ->
    // k_userdef_czerka runs at least once.
    let mut state = world.script_state().clone();
    state.actions.entry(pc).or_default().push(Queued {
        action: actions::Action::Jump {
            to: Target::Point(
                [salvage_start[0], salvage_start[1] - 6.0, salvage_start[2]],
                0.0,
            ),
        },
        started_ms: None,
    });
    world.set_script_state(state);
    for _ in 0..7 * sim::TICK_HZ {
        step(&mut world, None);
    }
    let after_follow = world
        .snapshot()
        .get(sim::SimId(salvage_id))
        .map(|e| e.position)
        .ok_or("Salvage gone during follow")?;
    let moved_m = (after_follow[0] - salvage_start[0]).hypot(after_follow[1] - salvage_start[1]);

    // Move player & Bao-Dur near the entrance and Salvage into tr_czerka_escape
    // (`newgeneric002`: X -7.54..-2.06, Y 6.73..8.17, Z 6.88).
    let baodur_id = world.snapshot().entities.iter().find_map(|e| {
        let obj = objects.of_entity(e)?;
        obj.tag.eq_ignore_ascii_case("BaoDur").then_some(e.id.0)
    });
    let mut state = world.script_state().clone();
    state.actions.entry(pc).or_default().push(Queued {
        action: actions::Action::Jump {
            to: Target::Point([-4.8, 5.2, 6.88], 90.0),
        },
        started_ms: None,
    });
    if let Some(bd) = baodur_id {
        state.actions.entry(bd).or_default().push(Queued {
            action: actions::Action::Jump {
                to: Target::Point([-3.8, 5.2, 6.88], 90.0),
            },
            started_ms: None,
        });
    }
    state.actions.entry(salvage_id).or_default().push(Queued {
        action: actions::Action::Jump {
            to: Target::Point([-4.8, 7.4, 6.88], 270.0),
        },
        started_ms: None,
    });
    world.set_script_state(state);

    let mut saw_e12_bark = false;
    let mut saw_000react = None;
    let mut saw_bool40 = false;
    for _ in 0..5 * sim::TICK_HZ {
        step(&mut world, None);
        let snap = world.snapshot();
        if world
            .script_state()
            .locals
            .get(&(sim::LocalOwnerKey::Entity(salvage_id), 0, 40))
            .copied()
            .unwrap_or(0)
            != 0
        {
            saw_bool40 = true;
        }
        if snap.talk.barks.iter().any(|b| {
            matches!(
                &b.text,
                sim::script::dialogue::Said::Entry { dialog, entry }
                    if dialog.eq_ignore_ascii_case("czerka") && *entry == 12
            )
        }) {
            saw_e12_bark = true;
        }
        if let Some(talk) = snap
            .talk
            .conversations
            .iter()
            .find(|c| c.dialog.eq_ignore_ascii_case("000react"))
        {
            saw_000react = Some((talk.owner.0, talk.entry));
            break;
        }
    }
    let has_tslrcm_react = world
        .level()
        .scripts()
        .is_some_and(|lib| lib.program("a_special_influence").is_some());
    check(
        bool30
            && moved_m > 1.0
            && saw_bool40
            && saw_e12_bark
            && (!has_tslrcm_react || saw_000react == baodur_id.map(|id| (id, 8))),
        format!(
            "bool30={bool30}, moved_m={moved_m:.2}, bool40={saw_bool40}, e12_bark={saw_e12_bark}, \
             tslrcm_react={has_tslrcm_react}, 000react={saw_000react:?}, baodur={baodur_id:?}"
        ),
    )
}
