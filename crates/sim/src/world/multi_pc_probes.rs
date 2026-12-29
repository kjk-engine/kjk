//! The multi-PC session's probes (`kjk sim probes --only multi_pc`,
//! `world::co_pcs`). Most cases bind a guest's character to a seat whose
//! number differs from its slot (the player in seat 2 plays slot 1), so a
//! slot read as a seat, or a seat read as a slot, shows.

use super::drivers::probes::{party_on, party_world, poke, run, scripts_of};
use super::*;
use crate::action::Action;
use crate::combat::fighter::FighterSimExt as _;
use crate::combat::sheet::{Delivery, SaberShape, Weapon};
use crate::creation::Creation;
use crate::input::{Seat, TickInput};
use crate::inventory::{Armour, Catalog, ItemFacts, PARTY, slots};
use crate::levels::{Choices, Classes};
use crate::notice::{Notice, PcRefusal};
use crate::persona::Persona;
use crate::probe::check;
use crate::save::Save;
use crate::script::Pending;
use crate::script::dialogue::{Pick, Start, answer};
use crate::script::dialogue_probes::talking;
use crate::snapshot::{Kind, PcDoing, PcEntry, PlayerId, SimId, Snapshot};
use crate::{Guests, SimWorld, StepReason};
use fmt_odyssey::ncs::{Const, Op};
use script_ncs::probes::Asm;
use script_ncs::vm::ObjectId;

/// Every seat of the probes' four-seat sessions, all sending commands.
const SEATS: [u8; 4] = [0, 1, 2, 3];

/// A character a guest made: K1's Soldier (class 0), its scores
/// `abilities`, named `name`.
fn made_as(name: &str, class: u8, abilities: [u8; 6]) -> Creation {
    Creation {
        persona: Persona {
            slot: crate::PcSlot(0),
            portrait: 1,
            appearance: 100,
            gender: 0,
            name: name.to_string(),
        },
        abilities,
        choices: Choices {
            class,
            ability: None,
            skills: [1, 0, 0, 0, 0, 0, 0, 0],
            feats: Vec::new(),
            powers: Vec::new(),
        },
    }
}

fn made(name: &str) -> Creation {
    made_as(name, 0, [14, 12, 12, 12, 12, 12])
}

fn test_classes() -> Classes {
    let base = super::coop_items::classes();
    Classes {
        classes: vec![base.classes[0].clone(); 6],
        ..base
    }
}

/// A four-seat multi-PC session on the ground, its scripts `lib` (with the
/// probes' classes), and the companions' ids.
fn session_with(lib: crate::script::Library) -> Result<(SimWorld, Level, [SimId; 2]), String> {
    let (level, numbers) = super::drivers::probes::ground()?;
    party_on(
        (
            level.with_scripts(lib.with_classes(test_classes())),
            numbers,
        ),
        Guests::PartyPcs,
        4,
    )
}

fn session() -> Result<(SimWorld, Level, [SimId; 2]), String> {
    session_with(super::drivers::probes::library())
}

/// The host says player `player` sits in `seat`.
fn sit(world: &mut SimWorld, seat: u8, player: u64) {
    world.seat_player(
        Seat(seat),
        Some(PlayerId(player)),
        &format!("player {player}"),
        true,
    );
}

/// The host says the player in `seat` left.
fn leave(world: &mut SimWorld, seat: u8) {
    world.seat_player(Seat(seat), None, "", true);
}

/// Player `player`, sitting in `seat`, makes a character.
fn join(world: &mut SimWorld, seat: u8, player: u64) -> Result<SimId, String> {
    sit(world, seat, player);
    world
        .spawn_guest_pc(Some(Seat(seat)), &made(&format!("hero {player}")))
        .map_err(|why| format!("seat {seat}: {why}"))
}

/// `steps` authority steps with every seat of `seats` sending a command,
/// `actions` given in the first.
fn step_with(
    world: &mut SimWorld,
    seats: &[u8],
    actions: Vec<(Seat, Action)>,
    steps: usize,
) -> Snapshot {
    let mut snap = world.snapshot();
    for i in 0..steps {
        let mut input = TickInput::default();
        for &seat in seats {
            input.insert(Seat(seat), crate::input::Command::default());
        }
        if i == 0 {
            for (seat, action) in &actions {
                input.act(*seat, action.clone());
            }
        }
        snap = crate::step(world, snap.tick + 1, &input, 8, StepReason::Authority);
    }
    snap
}

fn steps(world: &mut SimWorld, steps: usize) -> Snapshot {
    step_with(world, &SEATS, Vec::new(), steps)
}

fn entry(snap: &Snapshot, slot: u8) -> Result<PcEntry, String> {
    snap.pc_entry(slot)
        .cloned()
        .ok_or(format!("no roster entry in slot {slot}"))
}

/// The refusals about guests' characters told since the last look, by seat.
fn refusals(world: &mut SimWorld) -> Vec<(Seat, PcRefusal)> {
    world
        .take_notices()
        .into_iter()
        .filter_map(|(seat, notice)| match notice {
            Notice::PcRefused(why) => Some((seat, why)),
            _ => None,
        })
        .collect()
}

/// No seat plays two bodies (`co_pcs::seats_played_once`).
fn played_once(world: &mut SimWorld) -> bool {
    super::co_pcs::seats_played_once(&mut world.world).is_ok()
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// A save of `world` as it stands.
fn save_of(world: &mut SimWorld, level: &Level) -> Save {
    Save {
        hz: 125,
        level: level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: Vec::new(),
        feat_labels: Vec::new(),
        mods: Vec::new(),
    }
}

/// A plot item worn on the head, and a disguise worn on the body.
fn worn_catalog() -> Catalog {
    let mut key = ItemFacts::plain("plot_key");
    key.plot = true;
    key.slots = 1 << slots::HEAD;
    let mut mask = ItemFacts::plain("mask_disguise");
    mask.slots = 1 << slots::BODY;
    mask.armour = Some(Armour::NONE);
    mask.gear.disguise = Some(300);
    Catalog::new([key, mask])
}

fn wear(world: &mut SimWorld, template: &str, who: SimId, slot: u8) -> Result<u32, String> {
    let catalog = worn_catalog();
    scripts_of(world)
        .state
        .make_item(&catalog, template, who.0, 1, Some(slot))
        .map(|id| id.0)
        .ok_or(format!("{template} not made"))
}

/// A script of the probes' catalog's routines `calls` (each a routine's
/// number and its argument count, with the constants pushed before it).
fn script_lib(catalog: &str, scripts: Vec<(&'static str, Asm)>) -> crate::script::Library {
    crate::probe::library(
        catalog,
        scripts.into_iter().map(|(name, asm)| (name, asm.build())),
    )
}

const ROUTINES: &str = r#"
// 0
object GetFirstPC();
// 1
void GiveXPToCreature(object oCreature, int nXpToGive);
// 2
void AdjustAlignment(object oSubject, int nAlignment, int nShift);
// 3
object GetItemInSlot(int nInventorySlot, object oCreature=OBJECT_SELF);
// 4
object GetItemPossessedBy(object oCreature, string sItemTag);
// 5
int GetIsObjectValid(object oObject);
// 6
void SetGlobalNumber(string sIdentifier, int nValue);
// 7
int ChangeObjectAppearance(object oObjectToChange, int nAppearance);
"#;

fn call(routine: u16, args: u8) -> Op {
    Op::Action { routine, args }
}

/// `AdjustAlignment(GetFirstPC(), ALIGNMENT_LIGHT_SIDE, 25)` after
/// `GiveXPToCreature(GetFirstPC(), 1200)`.
fn light_side() -> Asm {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Int(1200)))
        .op(call(0, 0))
        .op(call(1, 2))
        .op(Op::Const(Const::Int(25)))
        .op(Op::Const(Const::Int(2)))
        .op(call(0, 0))
        .op(call(2, 3))
        .op(Op::Retn);
    asm
}

/// `ChangeObjectAppearance(GetFirstPC(), row)`.
fn appearance(row: i32) -> Asm {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Int(row)))
        .op(call(0, 0))
        .op(call(7, 2))
        .op(Op::Retn);
    asm
}

/// The global `name` set to whether the caller's head slot holds an item,
/// and `tagged` to whether the caller possesses `plot_key`.
fn finds_key() -> Asm {
    let mut asm = Asm::default();
    asm.op(Op::Const(Const::Object(0)))
        .op(Op::Const(Const::Int(i32::from(slots::HEAD))))
        .op(call(3, 2))
        .op(call(5, 1))
        .op(Op::Const(Const::String(b"in_slot".to_vec())))
        .op(call(6, 2))
        .op(Op::Const(Const::String(b"plot_key".to_vec())))
        .op(Op::Const(Const::Object(0)))
        .op(call(4, 2))
        .op(call(5, 1))
        .op(Op::Const(Const::String(b"possessed".to_vec())))
        .op(call(6, 2))
        .op(Op::Retn);
    asm
}

fn run_script(world: &mut SimWorld, script: &str, caller: SimId) -> Snapshot {
    scripts_of(world)
        .state
        .pending
        .push(Pending::new(script, ObjectId(caller.0)));
    steps(world, 1)
}

/// A session alone is no multi-PC one and keeps one character.
fn solo_invariance() -> Result<String, String> {
    let (mut world, _, _) = party_world(Guests::Avatars, 1)?;
    let snap = run(&mut world, &[(0, 0)]);
    let avatars = snap
        .entities
        .iter()
        .filter(|e| matches!(e.kind, Kind::Avatar(_)))
        .count();
    check(
        !snap.multi_pc && snap.pc_roster.is_empty() && avatars == 1,
        format!(
            "multi-PC {}, roster {:?}, avatars {avatars}",
            snap.multi_pc, snap.pc_roster
        ),
    )
}

/// The mode flag (A): only a multi-PC session passes the protagonist's
/// alignment to the others. In a session of seats with characters of
/// their own (`Guests::Avatars`) the second seat's alignment stays its
/// own. A session made without the flag refuses a guest's character until
/// the host sets it.
fn mode_flag_gates_mirrors() -> Result<String, String> {
    let lib = || script_lib(ROUTINES, vec![("probe_light", light_side())]);
    let mut lines = Vec::new();
    let mut ok = true;
    for (guests, mirrors) in [(Guests::Avatars, false), (Guests::PartyPcs, true)] {
        let (level, numbers) = super::drivers::probes::ground()?;
        let level = level.with_scripts(lib().with_classes(test_classes()));
        let (mut world, _, _) = party_on((level, numbers), guests, 4)?;
        let other = match guests {
            Guests::PartyPcs => join(&mut world, 2, 21)?,
            _ => {
                world
                    .snapshot()
                    .avatar(crate::PcSlot(1))
                    .ok_or("no second avatar")?
                    .id
            }
        };
        let before = world
            .snapshot()
            .get(other)
            .and_then(|e| e.sheet)
            .map(|s| s.good_evil);
        let after = run_script(&mut world, "probe_light", SimId(0));
        let first = after
            .avatar(crate::PcSlot(0))
            .and_then(|e| e.sheet)
            .map(|s| s.good_evil);
        let theirs = after.get(other).and_then(|e| e.sheet).map(|s| s.good_evil);
        let mirrored = theirs == first && theirs != before;
        ok &= after.multi_pc == mirrors && mirrored == mirrors;
        lines.push(format!(
            "{guests:?}: multi-PC {}, protagonist {first:?}, other {before:?} -> {theirs:?}",
            after.multi_pc
        ));
    }
    let (level, numbers) = super::drivers::probes::ground()?;
    let level = level.with_scripts(lib().with_classes(test_classes()));
    let (mut world, _, _) = party_on((level, numbers), Guests::Companions, 4)?;
    let refused = world.spawn_guest_pc(Some(Seat(2)), &made("late"));
    world.set_multi_pc(true);
    let allowed = world.spawn_guest_pc(Some(Seat(2)), &made("late"));
    ok &= refused == Err(PcRefusal::NotMultiPc) && allowed.is_ok();
    lines.push(format!("before the flag {refused:?}, after {allowed:?}"));
    check(ok, lines.join("; "))
}

/// Scripts whose conversation `probe_dlg` starts on a condition that writes
/// what it reads of the first PC (its skill, its strength) and of the PCs
/// after it to globals.
fn asking_lib() -> crate::script::Library {
    const CATALOG: &str = r#"
// 0
object GetFirstPC();
// 1
object GetNextPC();
// 2
int GetIsObjectValid(object oObject);
// 3
int GetSkillRank(int nSkill, object oTarget=OBJECT_INVALID);
// 4
int GetAbilityScore(object oCreature, int nAbilityType);
// 5
void SetGlobalNumber(string sIdentifier, int nValue);
"#;
    let mut cond = Asm::default();
    cond.op(Op::Rsadd(fmt_odyssey::ncs::Ty::Int))
        .op(call(0, 0))
        .op(Op::Const(Const::Int(0)))
        .op(call(3, 2))
        .op(Op::Const(Const::String(b"init_skill".to_vec())))
        .op(call(5, 2))
        .op(Op::Const(Const::Int(0)))
        .op(call(0, 0))
        .op(call(4, 2))
        .op(Op::Const(Const::String(b"init_str".to_vec())))
        .op(call(5, 2))
        .op(call(1, 0))
        .op(call(2, 1))
        .op(Op::Const(Const::String(b"next_1".to_vec())))
        .op(call(5, 2))
        .op(call(1, 0))
        .op(call(2, 1))
        .op(Op::Const(Const::String(b"next_2".to_vec())))
        .op(call(5, 2))
        .op(call(1, 0))
        .op(call(2, 1))
        .op(Op::Const(Const::String(b"next_valid".to_vec())))
        .op(call(5, 2))
        .op(Op::Const(Const::Int(1)))
        .op(Op::Retn);
    let mut dlg = talking(0, "");
    dlg.starts[0].active.script = "probe_init".into();
    talk_lib(
        crate::probe::library(CATALOG, [("probe_init", cond.build())]),
        dlg,
    )
}

/// `lib` with the conversation `dlg`, named `probe_dlg`.
fn talk_lib(lib: crate::script::Library, dlg: fmt_odyssey::dlg::Dlg) -> crate::script::Library {
    lib.with_dialogues(
        std::collections::BTreeMap::from([("probe_dlg".to_string(), dlg)]),
        std::collections::BTreeMap::new(),
    )
}

/// Scripts whose conversation `probe_dlg` is one line with two replies, so
/// it waits for its player.
fn waiting_lib() -> crate::script::Library {
    talk_lib(super::drivers::probes::library(), talking(2, ""))
}

/// A script asks for the conversation `probe_dlg` of `owner` with `asker`
/// (`ObjectId::INVALID` for one of the whole party).
fn start_talk(world: &mut SimWorld, owner: SimId, asker: ObjectId) {
    scripts_of(world).state.talk.asked.push(Start {
        dialog: "probe_dlg".to_string(),
        owner: ObjectId(owner.0),
        pc: ObjectId(0),
        asker,
        partner: ObjectId::INVALID,
        cue: None,
        bark: false,
        after_talk: None,
    });
}

/// The first seat's player skips the line and takes the second reply, which
/// ends the conversation (`talking`), until none holds the world, for at
/// most 500 answers. The world steps twice more after that.
fn answer_out(world: &mut SimWorld) -> Snapshot {
    let mut reply = 0;
    for pick in [Pick::Skip, Pick::Reply(1)].into_iter().cycle().take(500) {
        let snap = world.snapshot();
        if !snap.holds_world() {
            break;
        }
        reply = answer(reply, pick);
        let mut input = TickInput::default();
        for seat in SEATS {
            let reply = if seat == 0 { reply } else { 0 };
            let command = crate::input::Command {
                reply,
                ..Default::default()
            };
            input.insert(Seat(seat), command);
        }
        crate::step(world, snap.tick + 1, &input, 8, StepReason::Authority);
    }
    steps(world, 2)
}

/// `GetFirstPC()` stays the protagonist and `GetNextPC()` walks only the
/// two party companions (never the guest's character), while the
/// conversation a guest's character started reads its own skill and
/// strength.
fn dialogue_protagonist_and_initiator() -> Result<String, String> {
    let (mut world, _, [comp_a, _]) = session_with(asking_lib())?;
    sit(&mut world, 2, 21);
    let scout = Creation {
        choices: Choices {
            skills: [4, 0, 0, 0, 0, 0, 0, 0],
            ..made("scout").choices
        },
        ..made_as("scout", 0, [18, 10, 10, 10, 10, 10])
    };
    let guest = world
        .spawn_guest_pc(Some(Seat(2)), &scout)
        .map_err(|why| why.to_string())?;
    start_talk(&mut world, comp_a, ObjectId(guest.0));
    steps(&mut world, 1);
    let st = world.script_state();
    let number = |name: &str| st.numbers.get(name).copied().unwrap_or(-1);
    let (next_1, next_2, next_valid, skill, strength) = (
        number("next_1"),
        number("next_2"),
        number("next_valid"),
        number("init_skill"),
        number("init_str"),
    );
    check(
        next_1 == 1 && next_2 == 1 && next_valid == 0 && skill >= 4 && strength == 18,
        format!(
            "next_1 {next_1}, next_2 {next_2}, next_valid {next_valid}, init_skill {skill}, init_str {strength}"
        ),
    )
}

/// Hot swap (C): the player in seat 2 (slot 1) takes a companion, and its
/// character follows the party on its own mind; it takes its character
/// back, then takes the companion again and goes back to its character
/// when the companion dies. No seat ever plays two bodies.
fn hotswap_copc_stays_active_follower() -> Result<String, String> {
    let (mut world, _, [comp_a, _]) = session()?;
    let own = join(&mut world, 2, 21)?;
    let play = |body| vec![(Seat(2), Action::Play(body))];
    let mut once = true;
    let s1 = step_with(&mut world, &SEATS, play(comp_a), 2);
    once &= played_once(&mut world);
    let mine = s1.avatar(crate::PcSlot(1)).ok_or("the character is gone")?;
    let follows = !s1.away(mine)
        && mine.fighter.and_then(|f| f.mind.leader) == Some(Seat(0))
        && entry(&s1, 1)?.doing == PcDoing::Following;
    let took = s1.body(Seat(2)).map(|e| e.id);
    let s2 = step_with(&mut world, &SEATS, play(own), 2);
    once &= played_once(&mut world);
    let back = s2.body(Seat(2)).map(|e| e.id);
    step_with(&mut world, &SEATS, play(comp_a), 2);
    poke(&mut world, comp_a, |fighter, _| {
        fighter.hp = 0;
        fighter.life = crate::combat::fighter::Life::Dead;
    });
    let s3 = steps(&mut world, 3);
    once &= played_once(&mut world);
    let auto_back = s3.body(Seat(2)).map(|e| e.id);
    check(
        took == Some(comp_a)
            && follows
            && back == Some(own)
            && auto_back == Some(own)
            && entry(&s3, 1)?.doing == PcDoing::Played
            && once,
        format!(
            "took {took:?}, follows {follows}, back {back:?}, auto back {auto_back:?}, \
             one body a seat {once}"
        ),
    )
}

/// The story hides the guests' characters only where it should (1):
/// `SwitchPlayerCharacter` takes them out of the area and gives them back
/// beside the first seat; KOTOR's solo mode, which only stops companions
/// following, leaves them in play.
fn story_hides_only_for_a_switch() -> Result<String, String> {
    type Toggle = fn(&mut crate::script::State, bool);
    let cases: [(&str, Toggle, bool); 2] = [
        (
            "SwitchPlayerCharacter",
            |state, on| state.party.switched = on.then_some(0),
            true,
        ),
        ("solo mode", |state, on| state.party.solo = on, false),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, set, hides) in cases {
        let (mut world, _, _) = session()?;
        let own = join(&mut world, 2, 21)?;
        set(&mut scripts_of(&mut world).state, true);
        let during = steps(&mut world, 1);
        let out = during
            .avatar(crate::PcSlot(1))
            .is_none_or(|e| during.away(e));
        set(&mut scripts_of(&mut world).state, false);
        let after = steps(&mut world, 1);
        let back = after.body(Seat(2)).is_some_and(|b| b.id == own);
        ok &= out == hides && back;
        lines.push(format!(
            "{name}: out of the area {out}, played again {back}"
        ));
    }
    check(ok, lines.join("; "))
}

/// Three guests' characters, each made in a seat other than its slot:
/// players 21, 22 and 23 sit in seats 3, 1 and 2 and get slots 1, 2 and 3.
fn three_guests() -> Result<(SimWorld, Level, [SimId; 3]), String> {
    let (mut world, level, _) = session()?;
    let ids = [
        join(&mut world, 3, 21)?,
        join(&mut world, 1, 22)?,
        join(&mut world, 2, 23)?,
    ];
    Ok((world, level, ids))
}

/// A co-op save loaded alone (2): one seat, the protagonist and the party
/// only, every guest's character parked with no seat and its worn plot item
/// still on it. Loaded for four, the player of slot 2 sits in seat 3 and is
/// given slot 2 at once (B).
fn solo_load_parks_and_identity_rebinds() -> Result<String, String> {
    let (mut world, level, ids) = three_guests()?;
    let key = wear(&mut world, "plot_key", ids[0], slots::HEAD)?;
    let save = save_of(&mut world, &level);
    let seats_alone = save.seats_for(1);
    let mut alone = save.world(&level, 1, None)?;
    let s = steps(&mut alone, 1);
    let parked = s.pc_roster.len() == 3
        && s.pc_roster
            .iter()
            .all(|e| e.doing == PcDoing::Parked && e.seat.is_none())
        && s.seat_players.is_empty();
    let first = s.body(Seat(0)).map(|e| e.id) == Some(SimId(0));
    let kept = alone
        .script_state()
        .items
        .get(&key)
        .is_some_and(|item| item.holder == ids[0].0 && item.slot == Some(slots::HEAD));
    let mut four = save.world(&level, 4, None)?;
    sit(&mut four, 3, 22);
    let s4 = steps(&mut four, 1);
    let rebound = s4.body(Seat(3)).map(|e| e.id) == Some(ids[1])
        && entry(&s4, 2)?.seat == Some(Seat(3))
        && s4.pc_roster.iter().filter(|e| e.seat.is_some()).count() == 1;
    check(
        seats_alone == 1 && s.seats_held == 1 && parked && first && kept && rebound,
        format!(
            "seats alone {seats_alone} (held {}), parked {parked}, protagonist played \
             {first}, plot item kept {kept}, slot 2 back in seat 3 {rebound}",
            s.seats_held
        ),
    )
}

/// A player leaving (3), by the host's word or by its seat no longer held:
/// its character follows the party with no seat, the next area change
/// parks it, and the player sitting down again in another seat plays it.
fn leaving_player_follows_then_parks() -> Result<String, String> {
    type Leave = fn(&mut SimWorld);
    let cases: [(&str, Leave); 2] = [
        ("the host's word", |world| leave(world, 3)),
        ("seat no longer held", |world| world.set_seats_held(3)),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, leave) in cases {
        let (mut world, level, _) = session()?;
        let own = join(&mut world, 3, 31)?;
        leave(&mut world);
        let s = steps(&mut world, 1);
        let following = entry(&s, 1)?.doing == PcDoing::Following
            && entry(&s, 1)?.seat.is_none()
            && s.avatar(crate::PcSlot(1)).is_some_and(|e| !s.away(e))
            && s.body(Seat(3)).is_none();
        let (moved, _, _) = crate::install::assemble(
            &s,
            &level,
            None,
            Some(&level),
            &[],
            &world.script_state().items,
            None,
            &Default::default(),
        )
        .map_err(|e| e.to_string())?;
        let parked = entry(&moved, 1)?.doing == PcDoing::Parked;
        let mut there =
            SimWorld::from_snapshot(&moved, level.clone()).map_err(|e| e.to_string())?;
        there.set_script_state(world.script_state().clone());
        there.set_seats_held(4);
        sit(&mut there, 1, 31);
        let back = steps(&mut there, 1).body(Seat(1)).map(|e| e.id) == Some(own);
        ok &= following && parked && back;
        lines.push(format!(
            "{name}: follows {following}, parked by the area change {parked}, back in seat 1 {back}"
        ));
    }
    check(ok, lines.join("; "))
}

/// The orders the sim refuses (4), each told to the seat that gave it, and
/// one body a seat throughout. Players 21 and 22 sit in seats 1 and 2.
fn guest_orders_are_checked() -> Result<String, String> {
    type Setup = fn(&mut SimWorld) -> Result<(), String>;
    let one: Setup = |world| join(world, 1, 21).map(|_| ());
    // Player 21 made a character and left: it follows the party with no
    // seat, and may be lent.
    let parked: Setup = |world| {
        join(world, 1, 21)?;
        leave(world, 1);
        Ok(())
    };
    // Player 21 plays a spare character, so their own one has no seat
    // while they are in the game.
    let elsewhere: Setup = |world| {
        join(world, 1, 21)?;
        world
            .spawn_guest_pc(None, &made("spare"))
            .map_err(|why| why.to_string())?;
        world.claim_pc(2, Seat(1)).map_err(|why| why.to_string())
    };
    let full: Setup = |world| {
        for name in ["a", "b", "c"] {
            world
                .spawn_guest_pc(None, &made(name))
                .map_err(|why| why.to_string())?;
        }
        Ok(())
    };
    let none: Setup = |_| Ok(());
    let create = |creation: Creation| Action::CreateCharacter {
        creation: Box::new(creation),
    };
    let long = "n".repeat(crate::creation::NAME_BYTES + 1);
    let cases: Vec<(&str, Setup, u8, Action, Option<PcRefusal>)> = vec![
        (
            "a character another seat plays",
            one,
            2,
            Action::ClaimPc { slot: 1 },
            Some(PcRefusal::Taken { by: Seat(1) }),
        ),
        (
            "another player's parked character, lent",
            parked,
            2,
            Action::ClaimPc { slot: 1 },
            None,
        ),
        (
            "the character of a player in the game who plays another",
            elsewhere,
            2,
            Action::ClaimPc { slot: 1 },
            Some(PcRefusal::OwnerHere),
        ),
        (
            "a second character of one's own",
            one,
            1,
            create(made("again")),
            Some(PcRefusal::HasOne),
        ),
        (
            "a fourth character",
            full,
            2,
            create(made("fourth")),
            Some(PcRefusal::NoSlot),
        ),
        (
            "the first seat claiming",
            parked,
            0,
            Action::ClaimPc { slot: 1 },
            Some(PcRefusal::FirstSeat),
        ),
        (
            "an empty slot",
            none,
            2,
            Action::ClaimPc { slot: 2 },
            Some(PcRefusal::NoSuchCharacter),
        ),
        (
            "a class the creation screen does not offer",
            none,
            2,
            create(made_as("guardian", 3, [14, 12, 12, 12, 12, 12])),
            Some(PcRefusal::Creation),
        ),
        (
            "scores no creation buys",
            none,
            2,
            create(made_as("strong", 0, [18; 6])),
            Some(PcRefusal::Creation),
        ),
        (
            "a name too long",
            none,
            2,
            create(made(&long)),
            Some(PcRefusal::Creation),
        ),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, setup, seat, order, want) in cases {
        let (mut world, _, _) = session()?;
        sit(&mut world, 1, 21);
        sit(&mut world, 2, 22);
        setup(&mut world)?;
        refusals(&mut world);
        let before = world.pc_roster().to_vec();
        let s = step_with(&mut world, &SEATS, vec![(Seat(seat), order)], 1);
        let got = refusals(&mut world);
        let told = match want {
            Some(why) => got == vec![(Seat(seat), why)] && s.pc_roster == before,
            None => got.is_empty(),
        };
        let once = played_once(&mut world);
        ok &= told && once;
        lines.push(format!("{name}: told {got:?}, one body a seat {once}"));
    }
    // The loan keeps the character its player's.
    let (mut world, _, _) = session()?;
    sit(&mut world, 2, 22);
    parked(&mut world)?;
    let s = step_with(
        &mut world,
        &SEATS,
        vec![(Seat(2), Action::ClaimPc { slot: 1 })],
        1,
    );
    let lent = entry(&s, 1)?;
    let loan = lent.player == PlayerId(21) && lent.seat == Some(Seat(2));
    ok &= loan;
    lines.push(format!("the loan stays player 21's {loan}"));
    check(ok, lines.join("; "))
}

/// A seat that plays a character and claims another lets the first go
/// (4): the first follows the party with no seat, and the seat plays the
/// second alone. The second, which no player owned, stays no player's,
/// because its claimer owns the first: a player owns at most one character.
fn claim_lets_the_old_body_go() -> Result<String, String> {
    let (mut world, _, _) = session()?;
    let first = join(&mut world, 2, 21)?;
    let second = world
        .spawn_guest_pc(None, &made("spare"))
        .map_err(|why| why.to_string())?;
    let s = step_with(
        &mut world,
        &SEATS,
        vec![(Seat(2), Action::ClaimPc { slot: 2 })],
        1,
    );
    let old = entry(&s, 1)?;
    let let_go = old.seat.is_none() && old.doing == PcDoing::Following;
    let plays = s.body(Seat(2)).map(|e| e.id) == Some(second);
    let once = played_once(&mut world);
    let lent = entry(&s, 2)?.player.is_none() && entry(&s, 1)?.player == PlayerId(21);
    check(
        let_go && plays && once && lent && s.get(first).is_some(),
        format!(
            "first let go {let_go}, plays the second {plays}, one body a seat {once}, \
             the second a loan {lent}"
        ),
    )
}

/// A guest's second class (4): refused with no unlock left; with one, one
/// pick only, even two asked in one step, and no XP given.
fn multiclass_one_pick_per_unlock() -> Result<String, String> {
    let mut lines = Vec::new();
    let mut ok = true;
    for tier in [0u8, 1] {
        let (mut world, _, _) = session()?;
        let own = join(&mut world, 2, 21)?;
        for entry in &mut world.world.resource_mut::<super::PcRoster>().entries {
            entry.pending_tier = tier;
        }
        scripts_of(&mut world).state.xp.insert(PARTY, 2000);
        refusals(&mut world);
        let pick = |class| (Seat(2), Action::PickMulticlass { who: own, class });
        let s = step_with(&mut world, &SEATS, vec![pick(3), pick(4)], 1);
        let later = step_with(&mut world, &SEATS, vec![pick(5)], 1);
        let career = world
            .script_state()
            .careers
            .get(&own.0)
            .cloned()
            .unwrap_or_default();
        let jedi: Vec<u8> = career
            .iter()
            .map(|&(row, _)| row)
            .filter(|row| *row >= 3)
            .collect();
        let told = refusals(&mut world).len();
        let xp = world.script_state().xp(PARTY);
        let want_jedi = if tier == 0 { Vec::new() } else { vec![3] };
        let want_told = if tier == 0 { 3 } else { 2 };
        let left = entry(&later, 1)?.pending_tier;
        ok &= jedi == want_jedi && told == want_told && left == 0 && xp == 2000;
        lines.push(format!(
            "unlocks {tier}: second classes {jedi:?}, refused {told}, left {left} (after the \
             first step {}), party XP {xp}",
            entry(&s, 1)?.pending_tier
        ));
    }
    check(ok, lines.join("; "))
}

/// How a probe's attack reaches the duelist in `formal_duel_spares_the_opponent`.
enum Attack {
    /// A hit pushed as the blows and the impact scripts push them.
    Hit(crate::combat::damage::Source),
    /// Damage applied as an impact script applies it, naming the power it
    /// came from or none (`u16::MAX`, as a delayed command's damage does),
    /// so it takes the scripts' effects in `harm`.
    Applied(u16),
    /// Force Storm cast from the guest's seat by holding the Force
    /// Lightning button, learned by the route a script grants a power
    /// (`GrantSpell` on the protagonist, which every guest's character
    /// learns too), so it takes the powers' targeting (`world::powers`).
    Storm,
}

/// A TSL formal duel (5): only the first seat's body fights the duelist. A
/// guest's blow, a guest's Force power's impact, damage a guest applied
/// (naming its power or not), and Force Storm a guest casts from its seat
/// take nothing from it. The protagonist's Force power and a scene's own
/// damage do. Each row is played three times from the same start: outside a
/// duel and in the duel of a session that is not a multi-PC one, where
/// every attack must land, and in a multi-PC session's duel.
fn formal_duel_spares_the_opponent() -> Result<String, String> {
    use crate::combat::damage::Source;
    let saber = Weapon {
        base_item: 8,
        delivery: Delivery::Saber(SaberShape::Single),
        dice: 10,
        die: 10,
        bonus_dice: 0,
        bonus_die: 0,
        crit_threat: 2,
        crit_mult: 2,
        damage_types: crate::combat::sheet::damage_types::ENERGY,
        attack_bonus: 20,
        damage_bonus: 20,
        deflect: 0,
        proficiency: None,
        focus: None,
        specialization: None,
        versus: None,
        extras: [None; crate::combat::sheet::EXTRAS],
        massive: crate::combat::gear::Roll::default(),
        on_hit: [None; crate::combat::sheet::ON_HITS],
        mighty: None,
        enhancement: 0,
        traits: 0,
        reach_m: 0,
        build: crate::combat::sheet::build::ONE_HANDED,
    };
    let script = |cast: bool| Source::Script {
        damage: 30,
        damage_type: None,
        cast,
        shot: None,
        staged: !cast,
    };
    let blow = Source::Weapon {
        weapon: saber,
        cadence_ms: 400,
        share: 1000,
        area: false,
        second: None,
        sure: true,
    };
    let cases = [
        ("a guest's blow", false, Attack::Hit(blow), false),
        (
            "a guest's Force power",
            false,
            Attack::Hit(script(true)),
            false,
        ),
        (
            "the protagonist's Force power",
            true,
            Attack::Hit(script(true)),
            true,
        ),
        ("a scene's damage", false, Attack::Hit(script(false)), true),
        (
            "a guest's applied cast",
            false,
            Attack::Applied(crate::combat::spells::FORCE_POWER_LIGHTNING),
            false,
        ),
        (
            "a guest's delayed damage",
            false,
            Attack::Applied(u16::MAX),
            false,
        ),
        ("a guest's Force Storm", false, Attack::Storm, false),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, first, attack, lands) in cases {
        let mut landed = [false; 3];
        for (at, landed) in [Bout::None, Bout::Companions, Bout::MultiPc]
            .into_iter()
            .zip(&mut landed)
        {
            *landed = duel_attack(first, &attack, at)?;
        }
        ok &= landed == [true, true, lands];
        lines.push(format!(
            "{name}: landed outside a duel {}, in one of companions {}, in a multi-PC one {}",
            landed[0], landed[1], landed[2]
        ));
    }
    check(ok, lines.join("; "))
}

/// Which formal duel an attack is made in.
#[derive(Clone, Copy, PartialEq)]
enum Bout {
    None,
    /// In a session that is not a multi-PC one.
    Companions,
    MultiPc,
}

/// Whether `attack`, from the protagonist (`first`) or from player 21's
/// character in seat 2, takes hit points from the opponent, with the duel's
/// forfeit conditions set or not (`bout`).
fn duel_attack(first: bool, attack: &Attack, bout: Bout) -> Result<bool, String> {
    let (mut world, _, [opp, _]) = duel_session()?;
    let guest = join(&mut world, 2, 21)?;
    if bout != Bout::None {
        scripts_of(&mut world).state.party.forfeit = crate::script::party::forfeit::FORCE_POWERS;
    }
    poke(&mut world, opp, |fighter, _| {
        fighter.hp = 100_000;
        fighter.mind.leader = None;
        fighter.faction = Some(crate::combat::sheet::factions::HOSTILE_1);
    });
    // The hit points as the step leaves them before the attack (the
    // sheet's most).
    let before = steps(&mut world, 1)
        .get(opp)
        .and_then(|e| e.fighter)
        .map_or(0, |f| f.hp);
    let attacker = if first { SimId(0) } else { guest };
    // Force Storm is granted first, which only a multi-PC session mirrors.
    if bout == Bout::Companions && !matches!(attack, Attack::Storm) {
        world.set_multi_pc(false);
    }
    let s = match attack {
        Attack::Hit(source) => {
            world
                .world
                .resource_mut::<super::Hits>()
                .0
                .push(super::Hit {
                    attacker,
                    target: opp,
                    source: *source,
                    point: None,
                    direction: None,
                });
            steps(&mut world, 1)
        }
        Attack::Applied(spell) => {
            scripts_of(&mut world)
                .state
                .applied
                .push(crate::script::effects::Applied {
                    target: ObjectId(opp.0),
                    by: ObjectId(attacker.0),
                    effect: crate::script::effects::Effect::Damage {
                        amount: 30,
                        kind: crate::combat::sheet::damage_types::ENERGY,
                    },
                    until: None,
                    spell: *spell,
                    id: 1,
                    at: None,
                    save: None,
                    laid: false,
                });
            steps(&mut world, 1)
        }
        Attack::Storm => storm(&mut world, attacker, opp, bout)?,
    };
    let hp = s.get(opp).and_then(|e| e.fighter).map_or(0, |f| f.hp);
    Ok(hp < before)
}

/// A four-seat multi-PC session on the ground whose factions put the party
/// at war with `HOSTILE_1`, so a blow or a power aimed at a creature of
/// that faction lands, and whose scripts know the routines a queued grant
/// of a power calls (`GRANTS`).
fn duel_session() -> Result<(SimWorld, Level, [SimId; 2]), String> {
    use crate::combat::sheet::factions;
    let (level, numbers) = super::drivers::probes::ground()?;
    let mut data = (**level.module().ok_or("the ground has no module")?).clone();
    data.repute = crate::module::Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    // Every power costs 10 Force points, so Force Storm can be cast.
    let rows = usize::from(crate::combat::spells::FORCE_POWER_FORCE_STORM) + 1;
    data.force_costs = vec![10; rows.max(data.force_costs.len())];
    let lib = script_lib(GRANTS, Vec::new()).with_classes(test_classes());
    party_on(
        (level.with_module(data).with_scripts(lib), numbers),
        Guests::PartyPcs,
        4,
    )
}

/// The routines a queued grant of a power calls.
const GRANTS: &str = r#"
// 0
object GetFirstPC();
// 1
void GrantSpell(int nSpell, object oCreature);
"#;

/// The protagonist granted Force Storm by a queued `GrantSpell`, as a
/// script grants a power, which every guest's character learns too. Then
/// `caster` (a guest's character, played from seat 2) stands two metres
/// from `target`, faces it, and holds the Force Lightning button for a
/// second, which casts the best lightning it knows. The snapshot after.
fn storm(
    world: &mut SimWorld,
    caster: SimId,
    target: SimId,
    bout: Bout,
) -> Result<Snapshot, String> {
    use crate::script::calls::{Call, int};
    let row = crate::combat::spells::FORCE_POWER_FORCE_STORM;
    let grant = crate::script::calls::queued(&[vec![
        Call::Routine("GetFirstPC", 0),
        int(i32::from(row)),
        Call::Routine("GrantSpell", 2),
    ]])?;
    scripts_of(world)
        .state
        .pending
        .push(Pending::new(&grant, crate::script::MODULE));
    let s = steps(world, 1);
    let learned = s
        .get(caster)
        .and_then(|e| e.sheet)
        .is_some_and(|sheet| sheet.powers.has(row));
    let protagonist = s
        .get(SimId(0))
        .and_then(|e| e.sheet)
        .is_some_and(|sheet| sheet.powers.has(row));
    if !learned {
        return Err(format!(
            "the guest's character did not learn Force Storm (the protagonist did: {protagonist})"
        ));
    }
    if bout == Bout::Companions {
        world.set_multi_pc(false);
    }
    let there = s.get(target).map(|e| e.position).ok_or("no target")?;
    let yaw = 180.0f32;
    // The probes' guest is a soldier, with no Force pool: it is given the
    // pool a Jedi's levels give, and the points to fill it.
    for (id, mut sheet) in (world.world)
        .query::<(&Id, &mut super::PlayerSheet)>()
        .iter_mut(&mut world.world)
    {
        if id.0 == caster {
            sheet.0.max_fp = 100;
        }
    }
    poke(world, caster, |fighter, ps| {
        fighter.fp = 100 * 100;
        ps.origin = crate::math::scale([there[0] + 2.0, there[1], there[2]], 1.0 / collision::UNIT);
        ps.view = [0.0, yaw, 0.0];
    });
    let mut snap = world.snapshot();
    for _ in 0..125 {
        let mut input = TickInput::default();
        for &seat in &SEATS {
            input.insert(Seat(seat), crate::input::Command::default());
        }
        input.insert(
            Seat(2),
            crate::input::Command {
                angles: crate::moves::view_angles(0.0, yaw),
                buttons: crate::input::buttons::FORCE_LIGHTNING,
                ..crate::input::Command::default()
            },
        );
        snap = crate::step(world, snap.tick + 1, &input, 8, StepReason::Authority);
    }
    Ok(snap)
}

/// A key or mask check (6) finds a plot item a guest's character lacks on
/// the protagonist, and one the protagonist lacks on a guest's character.
/// The item is found where it is worn: none is made.
fn worn_items_are_found_both_ways() -> Result<String, String> {
    let lib = || script_lib(ROUTINES, vec![("probe_key", finds_key())]).with_items(worn_catalog());
    let mut lines = Vec::new();
    let mut ok = true;
    for (wearer_first, name) in [
        (true, "worn by the protagonist"),
        (false, "worn by the guest"),
    ] {
        let (mut world, _, _) = session_with(lib())?;
        let guest = join(&mut world, 2, 21)?;
        let (wearer, asker) = if wearer_first {
            (SimId(0), guest)
        } else {
            (guest, SimId(0))
        };
        wear(&mut world, "plot_key", wearer, slots::HEAD)?;
        run_script(&mut world, "probe_key", asker);
        let st = world.script_state();
        let number = |name: &str| st.numbers.get(name).copied().unwrap_or(-1);
        let keys = st
            .items
            .values()
            .filter(|item| item.template == "plot_key")
            .count();
        let found = number("in_slot") == 1 && number("possessed") == 1 && keys == 1;
        ok &= found;
        lines.push(format!(
            "{name}: in the slot {}, possessed {}, keys {keys}",
            number("in_slot"),
            number("possessed")
        ));
    }
    check(ok, lines.join("; "))
}

/// The protagonist's appearance (7) reaches a guest's character, but one
/// wearing a disguise item of its own keeps its look, as
/// `ChangeObjectAppearance` leaves a disguised creature. The protagonist's
/// own appearance back gives the guest its own back.
fn appearance_spares_a_disguise() -> Result<String, String> {
    let lib = script_lib(
        ROUTINES,
        vec![
            ("probe_suit", appearance(200)),
            ("probe_own", appearance(50)),
        ],
    )
    .with_items(worn_catalog());
    let (mut world, _, _) = session_with(lib)?;
    world.set_persona(Persona {
        slot: crate::PcSlot(0),
        portrait: 1,
        appearance: 50,
        gender: 0,
        name: "protagonist".into(),
    });
    let plain = join(&mut world, 2, 21)?;
    let masked = join(&mut world, 3, 31)?;
    wear(&mut world, "mask_disguise", masked, slots::BODY)?;
    // Its sheet as wearing it leaves it (`Change::Sheet`): disguised.
    let mut sheets = world.world.query::<(&Id, &mut PlayerSheet)>();
    for (id, mut sheet) in sheets.iter_mut(&mut world.world) {
        if id.0 == masked {
            sheet.0.gear.disguise = Some(300);
        }
    }
    let look = |snap: &Snapshot, id| {
        snap.get(id)
            .and_then(|e| e.fighter)
            .and_then(|f| f.look.appearance)
    };
    let suited = run_script(&mut world, "probe_suit", SimId(0));
    let own = run_script(&mut world, "probe_own", SimId(0));
    let (plain_suit, masked_suit, plain_own) = (
        look(&suited, plain),
        look(&suited, masked),
        look(&own, plain),
    );
    check(
        plain_suit == Some(200) && masked_suit.is_none() && plain_own.is_none(),
        format!("plain guest {plain_suit:?} then {plain_own:?}, disguised guest {masked_suit:?}"),
    )
}

/// The roster's decoder (8) refuses a slot outside 1 to 3, a slot twice,
/// more than three entries, a seat past the last, the first seat bound to a
/// guest's slot, two entries bound to one seat, two entries of one player,
/// and names too long, and reads a good roster back as it was.
fn roster_decoder_bounds() -> Result<String, String> {
    let (mut world, _, _) = three_guests()?;
    let good = world.snapshot();
    let back = Snapshot::decode(&good.encode()).map_err(|e| e.to_string())?;
    let long = "n".repeat(crate::snapshot::PLAYER_NAME_BYTES + 1);
    type Spoil = Box<dyn Fn(&mut Snapshot)>;
    let cases: Vec<(&str, Spoil)> = vec![
        ("slot 0", Box::new(|s| s.pc_roster[0].slot = 0)),
        ("slot 4", Box::new(|s| s.pc_roster[2].slot = 4)),
        ("a slot twice", Box::new(|s| s.pc_roster[1].slot = 1)),
        (
            "four entries",
            Box::new(|s| {
                let extra = PcEntry {
                    slot: 3,
                    ..s.pc_roster[2].clone()
                };
                s.pc_roster.push(extra);
            }),
        ),
        (
            "seat 64",
            Box::new(|s| s.pc_roster[0].seat = Some(Seat(crate::MAX_SEATS))),
        ),
        (
            "the first seat",
            Box::new(|s| s.pc_roster[0].seat = Some(Seat(0))),
        ),
        (
            "two entries bound to one seat",
            Box::new(|s| s.pc_roster[1].seat = s.pc_roster[0].seat),
        ),
        (
            "two entries of one player",
            Box::new(|s| s.pc_roster[1].player = s.pc_roster[0].player),
        ),
        (
            "a long name",
            Box::new(move |s| s.pc_roster[0].name = long.clone()),
        ),
        (
            "a seat's player past the seats",
            Box::new(|s| s.seat_players[0].seat = Seat(crate::MAX_SEATS)),
        ),
    ];
    let mut refused = Vec::new();
    for (name, spoil) in cases {
        let mut bad = good.clone();
        spoil(&mut bad);
        if Snapshot::decode(&bad.encode()).is_ok() {
            refused.push(name);
        }
    }
    check(
        back.pc_roster == good.pc_roster
            && back.seat_players == good.seat_players
            && back.multi_pc
            && refused.is_empty(),
        format!(
            "read back {}, read though bad: {refused:?}",
            back.pc_roster == good.pc_roster
        ),
    )
}

/// A parked character retired (9): its worn plot item goes to the party,
/// its body and entry are gone, its slot is free again. One that is played
/// cannot be retired.
fn retire_frees_the_slot() -> Result<String, String> {
    let (mut world, level, _) = session()?;
    let own = join(&mut world, 2, 21)?;
    let key = wear(&mut world, "plot_key", own, slots::HEAD)?;
    let played = world.retire_pc(1);
    // A load parks every guest's character.
    let mut world = save_of(&mut world, &level).world(&level, 4, None)?;
    let retired = world.retire_pc(1);
    let s = steps(&mut world, 1);
    let to_party = world
        .script_state()
        .items
        .get(&key)
        .is_some_and(|item| item.holder == PARTY && item.slot.is_none());
    let gone = s.get(own).is_none() && s.pc_roster.is_empty();
    let again = join(&mut world, 3, 31)?;
    let slot_free = entry(&world.snapshot(), 1)?.player == PlayerId(31);
    check(
        played == Err(PcRefusal::NotParked)
            && retired.is_ok()
            && to_party
            && gone
            && slot_free
            && again != own,
        format!(
            "played {played:?}, parked {retired:?}, key to the party {to_party}, gone {gone}, \
             slot 1 made again {slot_free}"
        ),
    )
}

/// `WarpToLeader` (10) stands the guest's body beside the first seat's,
/// and is refused for a downed body and while a conversation holds the
/// world.
fn warp_beside_the_leader() -> Result<String, String> {
    type Setup = fn(&mut SimWorld, SimId);
    let away: Setup = |world, own| {
        poke(world, own, |_, ps| ps.origin[0] += 2000.0);
    };
    let downed: Setup = |world, own| {
        poke(world, own, |fighter, _| {
            fighter.hp = 0;
            fighter.life = crate::combat::fighter::Life::Downed;
        });
    };
    let held: Setup = |world, own| {
        poke(world, own, |_, ps| ps.origin[0] += 2000.0);
        world.world.resource_mut::<super::scene::Held>().world = true;
    };
    let cases: [(&str, Setup, Option<PcRefusal>); 3] = [
        ("far away", away, None),
        ("downed", downed, Some(PcRefusal::Downed)),
        (
            "a conversation holds the world",
            held,
            Some(PcRefusal::NotNow),
        ),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, setup, want) in cases {
        let (mut world, _, _) = session()?;
        let own = join(&mut world, 2, 21)?;
        setup(&mut world, own);
        refusals(&mut world);
        let s = step_with(&mut world, &SEATS, vec![(Seat(2), Action::WarpToLeader)], 1);
        let got = refusals(&mut world);
        let near = match (s.get(own), s.get(SimId(0))) {
            (Some(a), Some(b)) => distance(a.position, b.position),
            _ => f32::MAX,
        };
        let fine = match want {
            Some(why) => got == vec![(Seat(2), why)],
            None => got.is_empty() && near < 5.0 && near > 0.1,
        };
        ok &= fine;
        lines.push(format!("{name}: told {got:?}, {near:.2} m from the leader"));
    }
    check(ok, lines.join("; "))
}

/// A character made while a conversation holds the world (11) waits out of
/// the area, then comes in beside the first seat, not on top of it.
fn new_character_waits_then_stands_beside() -> Result<String, String> {
    let (mut world, _, _) = session()?;
    world.world.resource_mut::<super::scene::Held>().world = true;
    let own = join(&mut world, 2, 21)?;
    let made = world.snapshot();
    let waits =
        entry(&made, 1)?.hidden && made.avatar(crate::PcSlot(1)).is_some_and(|e| made.away(e));
    let s = steps(&mut world, 2);
    let near = match (s.get(own), s.get(SimId(0))) {
        (Some(a), Some(b)) => distance(a.position, b.position),
        _ => f32::MAX,
    };
    let in_area = s.avatar(crate::PcSlot(1)).is_some_and(|e| !s.away(e))
        && s.body(Seat(2)).map(|e| e.id) == Some(own);
    check(
        waits && in_area && near > 0.1 && near < 5.0,
        format!("waited {waits}, in the area {in_area}, {near:.2} m from the leader"),
    )
}

/// An area change (`install::assemble`) carries a played character in and
/// a parked one along out of the area.
fn module_transition_carries_played_and_parked() -> Result<String, String> {
    let (mut world, level, _) = session()?;
    join(&mut world, 2, 21)?;
    join(&mut world, 3, 31)?;
    // Player 31 left: their character follows with no seat, and the area
    // change parks it.
    leave(&mut world, 3);
    let snap = world.snapshot();
    let (after, _, _) = crate::install::assemble(
        &snap,
        &level,
        None,
        Some(&level),
        &[],
        &world.script_state().items,
        None,
        &Default::default(),
    )
    .map_err(|e| e.to_string())?;
    let played = after
        .avatar(crate::PcSlot(1))
        .is_some_and(|e| !after.away(e));
    let parked = after
        .avatar(crate::PcSlot(2))
        .is_some_and(|e| after.away(e));
    check(
        after.pc_roster.len() == 2 && played && parked,
        format!(
            "roster {}, played {played}, parked {parked}",
            after.pc_roster.len()
        ),
    )
}

/// A character made in play takes the protagonist's alignment.
fn drop_in_takes_the_alignment() -> Result<String, String> {
    let (mut world, _, _) = session()?;
    let mut snap = world.snapshot();
    if let Some(sheet) = snap
        .entities
        .iter_mut()
        .find(|e| e.id == SimId(0))
        .and_then(|e| e.sheet.as_mut())
    {
        sheet.good_evil = 80;
    }
    let mut world =
        SimWorld::from_snapshot(&snap, world.level().clone()).map_err(|e| e.to_string())?;
    sit(&mut world, 2, 21);
    let s = step_with(
        &mut world,
        &SEATS,
        vec![(
            Seat(2),
            Action::CreateCharacter {
                creation: Box::new(made("drop in")),
            },
        )],
        1,
    );
    let good_evil = s
        .avatar(crate::PcSlot(1))
        .and_then(|e| e.sheet)
        .map(|sheet| sheet.good_evil);
    check(good_evil == Some(80), format!("alignment {good_evil:?}"))
}

/// The first non-plot lightsaber and Jedi robe are given once for each
/// guest's character, and a plot item is never copied.
fn first_saber_and_robe_mirroring() -> Result<String, String> {
    let saber_weapon = Weapon {
        base_item: 8,
        delivery: Delivery::Saber(SaberShape::Single),
        dice: 2,
        die: 8,
        bonus_dice: 0,
        bonus_die: 0,
        crit_threat: 2,
        crit_mult: 2,
        damage_types: crate::combat::sheet::damage_types::ENERGY,
        attack_bonus: 0,
        damage_bonus: 0,
        deflect: 0,
        proficiency: None,
        focus: None,
        specialization: None,
        versus: None,
        extras: [None; crate::combat::sheet::EXTRAS],
        massive: crate::combat::gear::Roll::default(),
        on_hit: [None; crate::combat::sheet::ON_HITS],
        mighty: None,
        enhancement: 0,
        traits: 0,
        reach_m: 0,
        build: crate::combat::sheet::build::ONE_HANDED,
    };
    let mut plot_saber = ItemFacts::plain("plot_saber");
    plot_saber.plot = true;
    plot_saber.slots = 1 << slots::RIGHT_WEAPON;
    plot_saber.weapon = Some(saber_weapon);
    let mut saber = ItemFacts::plain("g_w_lghtsbr01");
    saber.slots = 1 << slots::RIGHT_WEAPON;
    saber.weapon = Some(saber_weapon);
    let mut robe = ItemFacts::plain("g_a_jedirobe01");
    robe.slots = 1 << slots::BODY;
    robe.armour = Some(Armour::NONE);
    let catalog = Catalog::new([plot_saber, saber, robe]);
    let mut state = crate::script::State::default();
    state.make_item(&catalog, "plot_saber", PARTY, 1, None);
    crate::script::items::grant_mirrored_pc_gear(&mut state, &catalog, false, false, 3);
    let count_of = |st: &crate::script::State, tpl: &str| {
        st.items
            .held_by(PARTY)
            .filter(|(_, item)| item.template == tpl)
            .count()
    };
    let plot_count = count_of(&state, "plot_saber");
    crate::script::items::grant_mirrored_pc_gear(&mut state, &catalog, true, true, 3);
    let saber_count = count_of(&state, "g_w_lghtsbr01");
    let robe_count = count_of(&state, "g_a_jedirobe01");
    check(
        plot_count == 1 && saber_count == 3 && robe_count == 3,
        format!("plot {plot_count}, sabers {saber_count}, robes {robe_count}"),
    )
}

/// The host's order that `player` sits in `seat` (0: nobody does), playing
/// their own character.
fn sit_order(seat: u8, player: u64) -> (Seat, Action) {
    let order = crate::action::HostOrder::SeatPlayer {
        seat: Seat(seat),
        player: PlayerId(player),
        name: format!("player {player}"),
        own: true,
    };
    (Seat(0), Action::Host(order))
}

/// A player's character taken back by its own player (2, 7). Player 21
/// made the character in slot 1 and left. Player 22, in seat 2, borrowed
/// it. Player 21 comes back to seat 1, either by sitting down or by
/// claiming it after sitting down to play something else. Seat 1 then
/// plays slot 1 again. Seat 2 plays its own player's character when it has
/// one (made in slot 2 before the loan). Otherwise it is told, and takes a
/// body by the usual rule: a free companion.
fn owner_takes_back() -> Result<String, String> {
    type Back = fn(&mut SimWorld) -> Snapshot;
    let by_sitting: Back = |world| step_with(world, &SEATS, vec![sit_order(1, 21)], 1);
    let by_claiming: Back = |world| {
        world.seat_player(Seat(1), Some(PlayerId(21)), "player 21", false);
        step_with(
            world,
            &SEATS,
            vec![(Seat(1), Action::ClaimPc { slot: 1 })],
            1,
        )
    };
    let cases: [(&str, Back, bool); 4] = [
        ("by sitting, borrower with one", by_sitting, true),
        ("by sitting, borrower with none", by_sitting, false),
        ("by claiming, borrower with one", by_claiming, true),
        ("by claiming, borrower with none", by_claiming, false),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, back, borrower_owns) in cases {
        let (mut world, _, _) = session()?;
        let lent = join(&mut world, 1, 21)?;
        let borrowers = if borrower_owns {
            Some(join(&mut world, 2, 22)?)
        } else {
            sit(&mut world, 2, 22);
            None
        };
        leave(&mut world, 1);
        world.claim_pc(1, Seat(2)).map_err(|why| why.to_string())?;
        world.take_notices();
        let s = back(&mut world);
        let notices = world.take_notices();
        let told = notices.contains(&(Seat(2), Notice::PcTakenBack));
        let owner = s.body(Seat(1)).map(|e| e.id) == Some(lent);
        let borrower = s.body(Seat(2)).map(|e| e.id);
        let once = played_once(&mut world);
        let fine = owner
            && once
            && match borrowers {
                Some(own) => borrower == Some(own) && !told,
                None => borrower != Some(lent) && s.pc_of_seat(Seat(2)).is_none() && told,
            };
        ok &= fine;
        lines.push(format!(
            "{name}: owner back {owner}, seat 2 plays {borrower:?} (its own {borrowers:?}), \
             told {told}, one body a seat {once}"
        ));
    }
    check(ok, lines.join("; "))
}

/// A player seated to play something else (4) keeps their own character
/// parked: after a load, player 21 sits down without their own character,
/// as a lobby's companion choice seats them, and slot 1 stays parked with
/// no seat. Their claim of it later binds it to their seat.
fn seated_elsewhere_keeps_own_parked() -> Result<String, String> {
    let (mut world, level, _) = session()?;
    let own = join(&mut world, 1, 21)?;
    let mut loaded = save_of(&mut world, &level).world(&level, 4, None)?;
    loaded.seat_player(Seat(1), Some(PlayerId(21)), "player 21", false);
    let s = steps(&mut loaded, 1);
    let parked = entry(&s, 1)?.doing == PcDoing::Parked && entry(&s, 1)?.seat.is_none();
    let s = step_with(
        &mut loaded,
        &SEATS,
        vec![(Seat(1), Action::ClaimPc { slot: 1 })],
        1,
    );
    let claimed = s.body(Seat(1)).map(|e| e.id) == Some(own);
    check(
        parked && claimed,
        format!("parked while elsewhere {parked}, claimed later {claimed}"),
    )
}

/// A save of a session in which each guest played a body of their own
/// (`Guests::Avatars`) made a multi-PC one (5): the guest's body becomes a
/// parked entry of no player in its own slot, a character made next goes
/// in the next slot, no seat plays two bodies, and the player who claims
/// the old body owns it.
fn avatars_save_turns_multi_pc() -> Result<String, String> {
    let (ground, numbers) = super::drivers::probes::ground()?;
    let lib = super::drivers::probes::library().with_classes(test_classes());
    let (mut avatars, level, _) =
        party_on((ground.with_scripts(lib), numbers), Guests::Avatars, 2)?;
    steps(&mut avatars, 1);
    let old = avatars
        .snapshot()
        .avatar(crate::PcSlot(1))
        .map(|e| e.id)
        .ok_or("no guest body in the avatars session")?;
    let mut world = save_of(&mut avatars, &level).world(&level, 4, None)?;
    world.set_multi_pc(true);
    let adopted = (world.pc_roster().first())
        .is_some_and(|e| e.slot == 1 && e.player.is_none() && e.doing == PcDoing::Parked);
    let made = join(&mut world, 2, 22)?;
    let next_slot = entry(&world.snapshot(), 2)?.player == PlayerId(22);
    sit(&mut world, 3, 23);
    let s = step_with(
        &mut world,
        &SEATS,
        vec![(Seat(3), Action::ClaimPc { slot: 1 })],
        2,
    );
    let claimed = s.body(Seat(3)).map(|e| e.id) == Some(old)
        && entry(&s, 1)?.player == PlayerId(23)
        && s.body(Seat(2)).map(|e| e.id) == Some(made);
    let once = played_once(&mut world);
    check(
        adopted && next_slot && claimed && once,
        format!(
            "adopted {adopted}, new one in slot 2 {next_slot}, claimed and owned {claimed}, \
             one body a seat {once}"
        ),
    )
}

/// The host of a multi-PC session loads a save of a game they played alone.
/// The save knows nothing of guests, so its world has no roster until the
/// host turns the mode on (`SimWorld::set_multi_pc`), which the game's host
/// does before it seats the players again. Each guest can then make a
/// character, and a save of that game keeps the mode and gives every player
/// their own character back, here in each other's seats.
fn solo_save_joins_a_live_session() -> Result<String, String> {
    let (ground, numbers) = super::drivers::probes::ground()?;
    let lib = super::drivers::probes::library().with_classes(test_classes());
    let (mut alone, level, _) = party_on((ground.with_scripts(lib), numbers), Guests::Avatars, 1)?;
    steps(&mut alone, 1);
    let create = |seat: u8, player: u64| {
        (
            Seat(seat),
            Action::CreateCharacter {
                creation: Box::new(made(&format!("hero {player}"))),
            },
        )
    };
    let guests = [(1u8, 21u64), (2, 22)];
    let mut made_with = Vec::new();
    for on in [false, true] {
        let mut world = save_of(&mut alone, &level).world(&level, 4, Some(500))?;
        if on {
            world.set_multi_pc(true);
        }
        let orders = [(0, 20)].into_iter().chain(guests);
        let mut actions: Vec<_> = orders
            .map(|(seat, player)| sit_order(seat, player))
            .collect();
        actions.extend(guests.map(|(seat, player)| create(seat, player)));
        let s = step_with(&mut world, &SEATS, actions, 1);
        let own = (guests.iter())
            .filter(|(seat, player)| {
                (s.pc_of_seat(Seat(*seat))).is_some_and(|entry| entry.player == PlayerId(*player))
            })
            .count();
        made_with.push((s.multi_pc, own, world));
    }
    let [(false, 0, _), (true, 2, world)] = &mut made_with[..] else {
        let seen: Vec<_> = made_with.iter().map(|(on, own, _)| (on, own)).collect();
        return Err(format!("the mode and the guests' characters: {seen:?}"));
    };
    let host = world.snapshot().body(Seat(0)).map(|e| e.id) == Some(SimId(0));
    let once = played_once(world);
    let mut again = save_of(world, &level).world(&level, 4, None)?;
    let swapped = vec![sit_order(0, 20), sit_order(2, 21), sit_order(1, 22)];
    let s = step_with(&mut again, &SEATS, swapped, 1);
    let back = s.multi_pc
        && [(2, 21), (1, 22)].iter().all(|(seat, player)| {
            (s.pc_of_seat(Seat(*seat))).is_some_and(|entry| entry.player == PlayerId(*player))
        });
    check(
        host && once && back,
        format!(
            "host plays the protagonist {host}, one body a seat {once}, saved and loaded again {back}"
        ),
    )
}

/// The host's orders (3) go through the ticks: a guest's order is refused
/// and changes nothing, and a recording of a session with a join, a leave
/// and a rejoin in another seat replays to the same state, its file read
/// back first.
fn host_orders_replay() -> Result<String, String> {
    let (mut world, level, _) = session()?;
    let start = world.snapshot();
    let mut recorder = crate::Recorder::new(125, start.clone(), &level, 1, world.stance_ids())
        .with_script(world.script_state().clone());
    let create = Action::CreateCharacter {
        creation: Box::new(made("hero 21")),
    };
    let forged = (Seat(2), sit_order(2, 99).1);
    let script: Vec<Vec<(Seat, Action)>> = vec![
        vec![sit_order(1, 21), (Seat(1), create)],
        vec![forged],
        Vec::new(),
        vec![sit_order(1, 0)],
        Vec::new(),
        vec![sit_order(2, 21)],
        Vec::new(),
    ];
    let mut snap = start;
    let mut forged_refused = false;
    for actions in script {
        let mut input = TickInput::default();
        for &seat in &SEATS {
            input.insert(Seat(seat), crate::input::Command::default());
        }
        for (seat, action) in actions {
            input.act(seat, action);
        }
        snap = crate::step(&mut world, snap.tick + 1, &input, 8, StepReason::Authority);
        recorder.record(8, &input, &snap);
        forged_refused |= refusals(&mut world).contains(&(Seat(2), PcRefusal::HostOnly));
    }
    let rejoined = snap
        .body(Seat(2))
        .is_some_and(|e| e.kind == Kind::Avatar(crate::PcSlot(1)))
        && snap.player_of(Seat(1)).is_none()
        && !snap
            .seat_players
            .iter()
            .any(|sat| sat.player == PlayerId(99));
    let file = recorder.finish(&snap).encode();
    let recording = crate::replay::Recording::decode(&file).map_err(|e| e.to_string())?;
    let replayed = recording.play(&level).map(|end| end.hash() == snap.hash());
    check(
        forged_refused && rejoined && replayed == Ok(true),
        format!(
            "a guest's order refused {forged_refused}, rejoined in seat 2 {rejoined}, \
             replayed {:?}",
            replayed.map_err(|d| format!("diverged at tick {}: {:?}", d.tick, d.reason))
        ),
    )
}

/// Scripted jumps and party-conversation walks of the protagonist mirror to
/// active Guest Co-PCs, standing them beside (not stacked on) the protagonist,
/// except during a TSL formal duel (`party.forfeit != 0`).
fn cutscene_move_and_jump_mirror_to_guests() -> Result<String, String> {
    use crate::script::actions::{Action as ScriptAction, Queued, Target};
    use crate::script::dialogue::Conversation;

    // 1. Protagonist Action::Jump mirrors to guest beside protagonist (not stacked).
    let (mut world, _, _) = session()?;
    let own = join(&mut world, 2, 21)?;
    let start = world
        .snapshot()
        .get(SimId(0))
        .ok_or("no protagonist")?
        .position;
    let far = [start[0] + 10.0, start[1], start[2]];
    scripts_of(&mut world)
        .state
        .actions
        .entry(0)
        .or_default()
        .push(Queued {
            action: ScriptAction::Jump {
                to: Target::Point(far, 0.0),
            },
            started_ms: None,
        });
    let after_jump = steps(&mut world, 3);
    let jump_gap = match (after_jump.get(own), after_jump.get(SimId(0))) {
        (Some(g), Some(p)) => distance(g.position, p.position),
        _ => f32::MAX,
    };
    let jump_moved = jump_gap > 0.1 && jump_gap < 5.0;

    // 2. Protagonist Action::Move during a party conversation mirrors to guest
    // on arrival, but NOT while a TSL formal duel (`party.forfeit != 0`) is on.
    let (mut world2, _, _) = session()?;
    let own2 = join(&mut world2, 2, 21)?;
    let start2 = world2
        .snapshot()
        .get(SimId(0))
        .ok_or("no protagonist")?
        .position;
    let dest2 = [start2[0] + 8.0, start2[1], start2[2]];
    {
        let mut scripts = scripts_of(&mut world2);
        scripts.state.talk.conversations.push(Conversation {
            id: 1,
            dialog: "cutscene".to_string(),
            owner: ObjectId(0),
            pc: ObjectId(0),
            listener: ObjectId(0),
            party: true,
            locked: true,
            until_ms: u64::MAX,
            ..Conversation::default()
        });
        scripts.state.actions.entry(0).or_default().push(Queued {
            action: ScriptAction::Move {
                to: Target::Point(dest2, 0.0),
                run: true,
                range: 0.5,
                force_ms: None,
            },
            started_ms: None,
        });
    }
    let after_move = steps(&mut world2, 400);
    let move_gap = match (after_move.get(own2), after_move.get(SimId(0))) {
        (Some(g), Some(p)) => distance(g.position, p.position),
        _ => f32::MAX,
    };
    let move_mirrored = move_gap > 0.1 && move_gap < 5.0;

    // 3. During a TSL formal duel (`party.forfeit != 0`), protagonist jump does
    // not pull the guest into the ring.
    let (mut world3, _, _) = session()?;
    let own3 = join(&mut world3, 2, 21)?;
    let start3 = world3
        .snapshot()
        .get(SimId(0))
        .ok_or("no protagonist")?
        .position;
    let duel_dest = [start3[0] + 10.0, start3[1], start3[2]];
    {
        let mut scripts = scripts_of(&mut world3);
        scripts.state.party.forfeit = crate::script::party::forfeit::FORCE_POWERS;
        scripts.state.actions.entry(0).or_default().push(Queued {
            action: ScriptAction::Jump {
                to: Target::Point(duel_dest, 0.0),
            },
            started_ms: None,
        });
    }
    let after_duel = steps(&mut world3, 3);
    let duel_gap = match (after_duel.get(own3), after_duel.get(SimId(0))) {
        (Some(g), Some(p)) => distance(g.position, p.position),
        _ => 0.0,
    };
    let duel_stayed = duel_gap > 6.0;

    check(
        jump_moved && move_mirrored && duel_stayed,
        format!(
            "jump gap {jump_gap:.2}m (ok {jump_moved}), cutscene move gap {move_gap:.2}m (ok {move_mirrored}), duel gap {duel_gap:.2}m (stayed {duel_stayed})"
        ),
    )
}

/// Multi-PC trigger deduplication and jump trigger-avoidance:
/// 1. When a guest Co-PC occupies a non-trap `ScriptOnEnter` trigger, a second
///    guest Co-PC entering it is suppressed, while the party leader (`Seat(0)`)
///    is never suppressed (so `GetEnteringObject() == GetPartyMemberByIndex(0)`
///    triggers still fire if a guest arrived first).
/// 2. When the leader occupies the trigger first, a guest Co-PC entering it is
///    suppressed (preventing doorway toggle triggers from double-firing).
/// 3. Jumping the protagonist beside (outside) a `ScriptOnEnter` trigger places
///    mirrored guest Co-PCs clear of that trigger.
fn trigger_dedup_and_jump_avoids_trigger() -> Result<String, String> {
    use crate::module::{ObjectData, ObjectKind, Placement};
    use crate::script::actions::{Action as ScriptAction, Queued, Target};

    const PAD: [f32; 2] = [6.0, 0.0];
    const AWAY: [f32; 2] = [-4.0, 0.0];
    const BESIDE_PAD: [f32; 2] = [6.0, 1.45];

    let (level, numbers) = super::drivers::probes::ground()?;
    let mut data = (**level.module().ok_or("the ground has no module")?).clone();
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Trigger,
        tag: "probe_pad".into(),
        geometry: vec![
            [-0.75, -0.75, 0.0],
            [0.75, -0.75, 0.0],
            [0.75, 0.75, 0.0],
            [-0.75, 0.75, 0.0],
        ],
        scripts: vec![("ScriptOnEnter".into(), "probe_came".into())],
        ..ObjectData::unknown(
            "",
            crate::determinism::ground_point(PAD[0], PAD[1], 0.0),
            0.0,
        )
    }));
    let lib = super::drivers::probes::library().with_classes(test_classes());
    let (mut world, _, _) = party_on(
        (level.with_module(data).with_scripts(lib), numbers),
        Guests::PartyPcs,
        4,
    )?;
    let own1 = join(&mut world, 1, 21)?;
    let own2 = join(&mut world, 2, 22)?;
    let move_to = |world: &mut SimWorld, id: SimId, [x, y]: [f32; 2]| {
        let at = crate::determinism::ground_point(x, y, 0.0);
        poke(world, id, |_, ps| {
            ps.origin[0] = at[0] / collision::UNIT;
            ps.origin[1] = at[1] / collision::UNIT;
        });
    };
    let read_came =
        |world: &mut SimWorld| scripts_of(world).state.numbers.get("probe_came").copied();
    let clear_came = |world: &mut SimWorld| {
        scripts_of(world).state.numbers.remove("probe_came");
    };

    // Start everyone clear of the pad.
    for id in [SimId(0), own1, own2] {
        move_to(&mut world, id, AWAY);
    }
    steps(&mut world, 2);

    // 1. Guest 1 enters -> fires (1); Guest 2 enters while Guest 1 inside -> suppressed (None);
    //    Leader enters while guests inside -> still fires (3).
    clear_came(&mut world);
    move_to(&mut world, own1, PAD);
    steps(&mut world, 2);
    let g1_first = read_came(&mut world);

    clear_came(&mut world);
    move_to(&mut world, own2, PAD);
    steps(&mut world, 2);
    let g2_suppressed = read_came(&mut world);

    clear_came(&mut world);
    move_to(&mut world, SimId(0), PAD);
    steps(&mut world, 2);
    let leader_after_guests = read_came(&mut world);

    // 2. Leader enters first -> fires (3); Guest 1 enters while leader inside -> suppressed (None).
    for id in [SimId(0), own1, own2] {
        move_to(&mut world, id, AWAY);
    }
    steps(&mut world, 2);
    clear_came(&mut world);
    move_to(&mut world, SimId(0), PAD);
    steps(&mut world, 2);
    let leader_first = read_came(&mut world);

    clear_came(&mut world);
    move_to(&mut world, own1, PAD);
    steps(&mut world, 2);
    let g1_after_leader = read_came(&mut world);

    // 3. Jump protagonist beside (outside) the pad: mirrored guests land near leader, clear of pad.
    for id in [SimId(0), own1, own2] {
        move_to(&mut world, id, AWAY);
    }
    steps(&mut world, 2);
    clear_came(&mut world);
    let dest = crate::determinism::ground_point(BESIDE_PAD[0], BESIDE_PAD[1], 0.0);
    scripts_of(&mut world)
        .state
        .actions
        .entry(0)
        .or_default()
        .push(Queued {
            action: ScriptAction::Jump {
                to: Target::Point(dest, 0.0),
            },
            started_ms: None,
        });
    let after_jump = steps(&mut world, 3);
    let jump_triggered = read_came(&mut world);
    let g1_gap = match (after_jump.get(own1), after_jump.get(SimId(0))) {
        (Some(g), Some(p)) => distance(g.position, p.position),
        _ => f32::MAX,
    };
    let g2_gap = match (after_jump.get(own2), after_jump.get(SimId(0))) {
        (Some(g), Some(p)) => distance(g.position, p.position),
        _ => f32::MAX,
    };
    let jump_clear =
        jump_triggered.is_none() && g1_gap > 0.1 && g1_gap < 5.0 && g2_gap > 0.1 && g2_gap < 5.0;

    check(
        g1_first == Some(1)
            && g2_suppressed.is_none()
            && leader_after_guests == Some(3)
            && leader_first == Some(3)
            && g1_after_leader.is_none()
            && jump_clear,
        format!(
            "g1_first {g1_first:?}, g2_suppressed {g2_suppressed:?}, leader_after_guests {leader_after_guests:?}, \
             leader_first {leader_first:?}, g1_after_leader {g1_after_leader:?}, \
             jump_triggered {jump_triggered:?}, gaps ({g1_gap:.2}m, {g2_gap:.2}m)"
        ),
    )
}

/// One seat plays one character, whatever the story does meanwhile. Player
/// 22, in seat 1, claims slot 1, whose player left, while the guests'
/// characters are in play and while the story hides them
/// (`SwitchPlayerCharacter`). The claim binds seat 1 to slot 1 alone, and
/// the snapshot, the save and the next area still read back.
fn a_claim_leaves_one_character_a_seat() -> Result<String, String> {
    let mut lines = Vec::new();
    let mut ok = true;
    for hidden in [false, true] {
        let (mut world, level, _) = three_guests()?;
        leave(&mut world, 3);
        steps(&mut world, 1);
        scripts_of(&mut world).state.party.switched = hidden.then_some(0);
        steps(&mut world, 1);
        let s = step_with(
            &mut world,
            &SEATS,
            vec![(Seat(1), Action::ClaimPc { slot: 1 })],
            1,
        );
        let refused = refusals(&mut world);
        let bound: Vec<u8> = (s.pc_roster.iter())
            .filter(|entry| entry.seat == Some(Seat(1)))
            .map(|entry| entry.slot)
            .collect();
        let (next, ..) = crate::install::assemble(
            &s,
            &level,
            None,
            Some(&level),
            &[],
            &world.script_state().items,
            None,
            &Default::default(),
        )
        .map_err(|why| why.to_string())?;
        let reads = [&s, &next].map(|snap| Snapshot::decode(&snap.encode()).is_ok());
        let saved = Save::decode(&save_of(&mut world, &level).encode()).is_ok();
        scripts_of(&mut world).state.party.switched = None;
        let after = steps(&mut world, 1);
        let plays = after.body(Seat(1)).map(|e| e.kind);
        ok &= bound == [1]
            && refused.is_empty()
            && reads == [true; 2]
            && saved
            && plays == Some(Kind::Avatar(crate::PcSlot(1)))
            && played_once(&mut world);
        lines.push(format!(
            "hidden {hidden}: seat 1 is bound to slots {bound:?}, refused {refused:?}, the \
             snapshot and the next area read back {reads:?}, the save {saved}, plays {plays:?}"
        ));
    }
    check(ok, lines.join("; "))
}

/// The host's own player sits in the first seat and always plays the
/// protagonist, so a guest's character of theirs, from a session they
/// joined as a guest, may be borrowed.
fn the_hosts_guest_character_may_be_borrowed() -> Result<String, String> {
    let (mut world, _, _) = session()?;
    let lent = join(&mut world, 1, 21)?;
    leave(&mut world, 1);
    sit(&mut world, 0, 21);
    sit(&mut world, 2, 22);
    let s = step_with(
        &mut world,
        &SEATS,
        vec![(Seat(2), Action::ClaimPc { slot: 1 })],
        1,
    );
    let refused = refusals(&mut world);
    let took = s.body(Seat(2)).map(|e| e.id) == Some(lent);
    let host = s.body(Seat(0)).map(|e| e.kind);
    check(
        took && refused.is_empty() && host == Some(Kind::Avatar(crate::PcSlot::PROTAGONIST)),
        format!("borrowed {took}, refused {refused:?}, the first seat plays {host:?}"),
    )
}

/// A guest who leaves in the middle of a conversation lets it go: it ends,
/// and another guest can talk to the same character.
fn leaving_ends_the_guests_conversation() -> Result<String, String> {
    let (mut world, _, [comp_a, _]) = session_with(waiting_lib())?;
    let own = join(&mut world, 2, 21)?;
    let other = join(&mut world, 1, 22)?;
    steps(&mut world, 1);
    start_talk(&mut world, comp_a, ObjectId(own.0));
    let begun = steps(&mut world, 2).talk.conversations.len();
    leave(&mut world, 2);
    let left = steps(&mut world, 2).talk.conversations.len();
    start_talk(&mut world, comp_a, ObjectId(other.0));
    let heard = (steps(&mut world, 2).talk.conversations.iter())
        .any(|talk| talk.listener == ObjectId(other.0));
    check(
        begun == 1 && left == 0 && heard,
        format!(
            "conversations {begun}, after the guest left {left}, another guest is heard {heard}"
        ),
    )
}

/// A game the protagonist played on alone, turned into a multi-PC session:
/// a guest's new character may pick as many later classes as the
/// protagonist has.
fn a_jedi_save_unlocks_later_classes() -> Result<String, String> {
    let mut lines = Vec::new();
    let mut ok = true;
    for (career, unlocked) in [
        (vec![(0, 5)], 0),
        (vec![(0, 5), (3, 1)], 1),
        (vec![(0, 5), (3, 10), (5, 1)], 2),
    ] {
        let (level, numbers) = super::drivers::probes::ground()?;
        let lib = super::drivers::probes::library().with_classes(test_classes());
        let ground = (level.with_scripts(lib), numbers);
        let (mut world, _, _) = party_on(ground, Guests::Companions, 4)?;
        let classes = career.len();
        scripts_of(&mut world).state.careers.insert(0, career);
        steps(&mut world, 1);
        world.set_multi_pc(true);
        join(&mut world, 2, 21)?;
        let tier = entry(&steps(&mut world, 1), 1)?.pending_tier;
        ok &= tier == unlocked;
        lines.push(format!(
            "the protagonist has {classes} classes, the new character may pick {tier} later ones"
        ));
    }
    check(ok, lines.join("; "))
}

/// Outside a multi-PC session a script that asks for the protagonist's
/// strength reads the protagonist's, though a companion leads the party and
/// started the conversation, as in KOTOR.
fn solo_checks_read_the_protagonist() -> Result<String, String> {
    const STRENGTH: u8 = 23;
    let (level, numbers) = super::drivers::probes::ground()?;
    let level = level.with_scripts(asking_lib().with_classes(test_classes()));
    let (mut world, level, [comp_a, _]) = party_on((level, numbers), Guests::Companions, 1)?;
    let mut snap = world.snapshot();
    let script = world.script_state().clone();
    (snap.entities.iter_mut())
        .find(|e| e.id == SimId(0))
        .and_then(|e| e.sheet.as_mut())
        .ok_or("the protagonist has no sheet")?
        .abilities[0] = STRENGTH;
    let mut world = SimWorld::from_snapshot(&snap, level).map_err(|why| why.to_string())?;
    world.set_script_state(script);
    let led = step_with(&mut world, &[0], vec![(Seat(0), Action::Lead(comp_a))], 2);
    let leads = led.body(Seat(0)).map(|e| e.id) == Some(comp_a);
    start_talk(&mut world, SimId(0), ObjectId(comp_a.0));
    step_with(&mut world, &[0], Vec::new(), 1);
    let strength = world.script_state().numbers.get("init_str").copied();
    check(
        leads && strength == Some(i32::from(STRENGTH)),
        format!(
            "a companion leads {leads}, the protagonist's strength is {STRENGTH}, read {strength:?}"
        ),
    )
}

/// A character claimed while a conversation holds the whole party waits
/// outside the area, as the other guests' characters do, and comes in when
/// it ends.
fn claimed_mid_scene_waits() -> Result<String, String> {
    let (mut world, _, [comp_a, _]) = session_with(waiting_lib())?;
    sit(&mut world, 2, 21);
    world
        .spawn_guest_pc(None, &made("spare"))
        .map_err(|why| why.to_string())?;
    start_talk(&mut world, comp_a, ObjectId::INVALID);
    let held = steps(&mut world, 2).holds_world();
    let s = step_with(
        &mut world,
        &SEATS,
        vec![(Seat(2), Action::ClaimPc { slot: 1 })],
        1,
    );
    let own = crate::PcSlot(1);
    let waits = s.avatar(own).is_some_and(|e| s.away(e));
    let s = answer_out(&mut world);
    let plays = s.body(Seat(2)).is_some_and(|e| e.kind == Kind::Avatar(own));
    check(
        held && waits && plays,
        format!("the talk holds the party {held}, waits outside {waits}, plays after {plays}"),
    )
}

/// The party is lost only when everyone in the area is down: the
/// protagonist, the companions and every guest's character. One guest's
/// character still standing keeps the game going. A character parked out
/// of the area does not.
fn everyone_down_loses_the_party() -> Result<String, String> {
    let (mut world, _, companions) = session()?;
    let mut party = vec![SimId(0)];
    party.extend(companions);
    for (seat, player) in [(1, 11), (2, 21)] {
        party.push(join(&mut world, seat, player)?);
    }
    world
        .spawn_guest_pc(None, &made("parked"))
        .map_err(|why| why.to_string())?;
    steps(&mut world, 1);
    let mut lost = Vec::new();
    let last = party.len() - 1;
    for bodies in [&party[..last], &party[last..]] {
        for id in bodies {
            let now = world.snapshot().time_ms;
            poke(&mut world, *id, |fighter, _| fighter.fall(now));
        }
        lost.push(steps(&mut world, 3).lost.is_some());
    }
    check(
        lost == [false, true],
        format!(
            "lost with one guest standing {}, with everyone down {}",
            lost[0], lost[1]
        ),
    )
}

/// The routines of `REACH_SCRIPTS`.
const REACH_ROUTINES: &str = r#"
// 0
object GetPartyMemberByIndex(int nIndex);
// 1
int IsObjectPartyMember(object oCreature);
// 2
int GetPartyMemberCount();
// 3
effect EffectHeal(int nDamageToHeal);
// 4
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration=0.0f);
// 5
void DelayCommand(float fSeconds, action aActionToDelay);
// 6
object GetSpellTargetObject();
// 7
int GetIsObjectValid(object oObject);
// 8
void SetGlobalNumber(string sIdentifier, int nValue);
"#;

/// The impact scripts of `party_powers_reach_everyone_once`, by
/// `spells.2da` row from 1 on, each with the hit points it is to heal of
/// the caster, of its target and of everyone else. They have the shapes the
/// games' own have:
///
/// - `walks`: K1's Heal. Whether the caster is in the party decides between
///   the party and the caster alone, the first member is asked for before
///   the loop, and what the loop defers heals 2 more. After the loop the
///   caster is healed 1 more, to show that the script ran once.
/// - `rounds`: K1's Energy Resistance, whose loop asks for its member
///   first. The member in the middle of the loop is asked for again by a
///   fixed number, as K1's Burst of Speed asks for the leader.
/// - `numbered`: K1's cold serum, whose loop ends at the party's size.
/// - `single`: a power for one target that asks about the party without
///   going over it.
const REACH_SCRIPTS: [(&str, &str, [i32; 3]); 4] = [
    (
        "walks",
        r#"
void main() {
    int nCnt = 0;
    object oParty = OBJECT_SELF;
    if (IsObjectPartyMember(OBJECT_SELF)) oParty = GetPartyMemberByIndex(nCnt);
    while (nCnt < 3) {
        if (GetIsObjectValid(oParty)) {
            ApplyEffectToObject(0, EffectHeal(5), oParty);
            DelayCommand(0.1, ApplyEffectToObject(0, EffectHeal(2), oParty));
        }
        nCnt++;
        if (IsObjectPartyMember(OBJECT_SELF)) oParty = GetPartyMemberByIndex(nCnt);
        else oParty = OBJECT_INVALID;
    }
    ApplyEffectToObject(0, EffectHeal(1), OBJECT_SELF);
}"#,
        [8, 7, 7],
    ),
    (
        "rounds",
        r#"
void main() {
    int nCnt;
    for (nCnt = 0; nCnt < 3; nCnt++) {
        object oParty = GetPartyMemberByIndex(nCnt);
        if (GetIsObjectValid(oParty) && GetIsObjectValid(GetPartyMemberByIndex(0)))
            ApplyEffectToObject(0, EffectHeal(5), oParty);
    }
}"#,
        [5, 5, 5],
    ),
    (
        "numbered",
        r#"
void main() {
    int i;
    for (i = 0; i < GetPartyMemberCount(); i++)
        ApplyEffectToObject(0, EffectHeal(5), GetPartyMemberByIndex(i));
}"#,
        [5, 5, 5],
    ),
    (
        "single",
        r#"
void main() {
    if (IsObjectPartyMember(OBJECT_SELF) && GetIsObjectValid(GetPartyMemberByIndex(0)))
        ApplyEffectToObject(0, EffectHeal(5), GetSpellTargetObject());
}"#,
        [0, 5, 0],
    ),
];

/// A story script that goes over the party as `REACH_SCRIPTS` do, and
/// leaves how many members it met and how many the party has in globals.
const STORY_WALK: &str = r#"
void main() {
    int nMet = 0;
    int i;
    for (i = 0; i < 3; i++)
        if (GetIsObjectValid(GetPartyMemberByIndex(i))) nMet++;
    SetGlobalNumber("met", nMet);
    SetGlobalNumber("count", GetPartyMemberCount());
}"#;

/// The scripts above, `REACH_SCRIPTS` as the impacts of rows 1 to 4.
fn reach_lib() -> Result<crate::script::Library, String> {
    let catalog =
        script_ncs::catalog::Catalog::parse(REACH_ROUTINES).map_err(|why| why.to_string())?;
    let sources = REACH_SCRIPTS.map(|(name, source, _)| (name, source));
    let scripts = (sources.into_iter())
        .chain([("story", STORY_WALK)])
        .map(|(name, source)| {
            script_ncs::compile::compile(name, source.as_bytes(), &|_| None, &catalog)
                .map(|ncs| (name, ncs))
                .map_err(|why| format!("{name}: {why}"))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let impacts: Vec<String> = std::iter::once(String::new())
        .chain(sources.map(|(name, _)| name.to_string()))
        .collect();
    let talents = crate::script::Talents {
        spells: vec![crate::script::Talent::default(); impacts.len()],
        impacts,
        ..crate::script::Talents::default()
    };
    Ok(crate::probe::library_with(REACH_ROUTINES, scripts, talents))
}

/// A power or an item that works on the whole party reaches the protagonist,
/// both companions and both guests' characters once each. That is so for
/// each script of `REACH_SCRIPTS`, whether the host's character, a companion
/// or a guest's character uses it. A power for one target, here the second
/// companion, reaches nobody else. A script of the story still meets KOTOR's
/// party of three.
fn party_powers_reach_everyone_once() -> Result<String, String> {
    let (mut world, _, members) = session_with(reach_lib()?)?;
    let guests = [join(&mut world, 3, 21)?, join(&mut world, 1, 22)?];
    steps(&mut world, 2);
    let all = [SimId(0), members[0], members[1], guests[0], guests[1]];
    let mut wrong = Vec::new();
    for (row, (name, _, [own, aimed, other])) in (1u16..).zip(REACH_SCRIPTS) {
        for (who, caster) in [("host", all[0]), ("companion", all[1]), ("guest", all[3])] {
            for id in all {
                poke(&mut world, id, |fighter, _| fighter.hp = 300);
            }
            let target = crate::script::actions::Target::Object(ObjectId(members[1].0));
            let queued = crate::script::actions::Queued {
                action: crate::script::actions::Action::Cast {
                    row,
                    target,
                    fake: false,
                    cheat: true,
                },
                started_ms: None,
            };
            let queues = &mut scripts_of(&mut world).state.actions;
            queues.entry(caster.0).or_default().push(queued);
            let snap = steps(&mut world, 30);
            let healed = all.map(|id| {
                let hp = snap.get(id).and_then(|e| e.fighter).map_or(0, |f| f.hp);
                (hp - 300) / 100
            });
            let wanted = all.map(|id| match id {
                id if id == caster => own,
                id if id == members[1] => aimed,
                _ => other,
            });
            if healed != wanted {
                wrong.push(format!("{name} by the {who}: {healed:?}, not {wanted:?}"));
            }
        }
    }
    run_script(&mut world, "story", SimId(0));
    let numbers = &world.script_state().numbers;
    let story = ["met", "count"].map(|name| numbers.get(name).copied().unwrap_or(-1));
    if story != [3, 3] {
        wrong.push(format!(
            "the story's script met and counted {story:?}, not 3"
        ));
    }
    check(
        wrong.is_empty(),
        format!(
            "healed host, two companions, two guests in {} casts; wrong: {}",
            REACH_SCRIPTS.len() * 3,
            wrong.join("; ")
        ),
    )
}

pub fn probes() -> crate::probe::Checks {
    vec![
        (
            "party_powers_reach_everyone_once",
            party_powers_reach_everyone_once(),
        ),
        (
            "everyone_down_loses_the_party",
            everyone_down_loses_the_party(),
        ),
        (
            "a_claim_leaves_one_character_a_seat",
            a_claim_leaves_one_character_a_seat(),
        ),
        (
            "the_hosts_guest_character_may_be_borrowed",
            the_hosts_guest_character_may_be_borrowed(),
        ),
        (
            "leaving_ends_the_guests_conversation",
            leaving_ends_the_guests_conversation(),
        ),
        (
            "a_jedi_save_unlocks_later_classes",
            a_jedi_save_unlocks_later_classes(),
        ),
        (
            "solo_checks_read_the_protagonist",
            solo_checks_read_the_protagonist(),
        ),
        ("claimed_mid_scene_waits", claimed_mid_scene_waits()),
        ("owner_takes_back", owner_takes_back()),
        (
            "seated_elsewhere_keeps_own_parked",
            seated_elsewhere_keeps_own_parked(),
        ),
        ("avatars_save_turns_multi_pc", avatars_save_turns_multi_pc()),
        (
            "solo_save_joins_a_live_session",
            solo_save_joins_a_live_session(),
        ),
        ("host_orders_replay", host_orders_replay()),
        ("solo_invariance", solo_invariance()),
        ("mode_flag_gates_mirrors", mode_flag_gates_mirrors()),
        (
            "dialogue_protagonist_and_initiator",
            dialogue_protagonist_and_initiator(),
        ),
        (
            "hotswap_copc_stays_active_follower",
            hotswap_copc_stays_active_follower(),
        ),
        (
            "story_hides_only_for_a_switch",
            story_hides_only_for_a_switch(),
        ),
        (
            "solo_load_parks_and_identity_rebinds",
            solo_load_parks_and_identity_rebinds(),
        ),
        (
            "leaving_player_follows_then_parks",
            leaving_player_follows_then_parks(),
        ),
        ("guest_orders_are_checked", guest_orders_are_checked()),
        ("claim_lets_the_old_body_go", claim_lets_the_old_body_go()),
        (
            "multiclass_one_pick_per_unlock",
            multiclass_one_pick_per_unlock(),
        ),
        (
            "formal_duel_spares_the_opponent",
            formal_duel_spares_the_opponent(),
        ),
        (
            "worn_items_are_found_both_ways",
            worn_items_are_found_both_ways(),
        ),
        (
            "appearance_spares_a_disguise",
            appearance_spares_a_disguise(),
        ),
        ("roster_decoder_bounds", roster_decoder_bounds()),
        ("retire_frees_the_slot", retire_frees_the_slot()),
        ("warp_beside_the_leader", warp_beside_the_leader()),
        (
            "new_character_waits_then_stands_beside",
            new_character_waits_then_stands_beside(),
        ),
        (
            "module_transition_carries_played_and_parked",
            module_transition_carries_played_and_parked(),
        ),
        ("drop_in_takes_the_alignment", drop_in_takes_the_alignment()),
        (
            "first_saber_and_robe_mirroring",
            first_saber_and_robe_mirroring(),
        ),
        (
            "cutscene_move_and_jump_mirror_to_guests",
            cutscene_move_and_jump_mirror_to_guests(),
        ),
        (
            "trigger_dedup_and_jump_avoids_trigger",
            trigger_dedup_and_jump_avoids_trigger(),
        ),
    ]
}
