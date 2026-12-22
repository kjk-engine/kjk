//! The probes of `switch` (`kjk sim probes`).

use super::super::{Benched, Fighting, Id, LEADER_SEAT, SimWorld};
use crate::combat::Sheet;
use crate::input::{Command, Seat, TickInput};
use crate::module::{ObjectData, ObjectKind, Placement};
use crate::probe::check;
use crate::script::Pending;
use crate::snapshot::{EntityState, Kind, SimId, Snapshot};
use crate::{Guests, Level, StepReason, WorldConfig};
use std::sync::Arc;

/// The companions' `NPC_*` numbers: one with no creature in the module
/// (made when switched to), one standing in it.
const MADE: u8 = 2;
const STANDING: u8 = 3;
/// Their templates (and tags).
const TEMPLATES: [(u8, &str); 2] = [(MADE, "probe_switch"), (STANDING, "probe_switch_b")];
/// A number no companion has.
const UNKNOWN: u8 = 7;
/// The custom token `probe_first` sets to `GetTag(GetFirstPC())`.
const FIRST_TOKEN: i32 = 12;
/// The custom token `probe_first` sets to `GetIsObjectValid(GetFirstPC())`.
const FIRST_VALID_TOKEN: i32 = 18;
/// The custom token `probe_first` sets to `GetIsPC` of the standing
/// companion.
const STANDING_IS_PC_TOKEN: i32 = 19;
/// The custom tokens `probe_droid` and `probe_let_go` set (`library`).
const DROID_TOKENS: [i32; 4] = [13, 14, 15, 16];
/// The custom token `probe_rejoin` sets to what `AddPartyMember` returned.
const REJOINED_TOKEN: i32 = 17;
/// The custom tokens `probe_sw_strip` and `probe_sw_return` set to what
/// their switches returned.
const STRIP_TOKENS: [i32; 2] = [20, 21];
/// TSL's one-handed Kreia's `appearance.2da` row (`Party_NPC_Kreia_Gimped`),
/// the body 107PER gives her.
const ONE_HANDED: u16 = 627;

/// The probes' scripts (`script`), each setting custom tokens everyone sees
/// (`Snapshot::talk`):
/// - `probe_sw_to<n>`: 1 `SwitchPlayerCharacter(n)`, then in the same run
///   2 `GetTag(GetFirstPC())`, 3 `GetTag(GetPartyMemberByIndex(0))`, 4
///   `GetIsPC(GetFirstPC())`;
/// - `probe_sw_seen`: 5 `GetTag(GetPCSpeaker())` (no conversation: the
///   first PC), 6 `GetPartyMemberCount()`;
/// - `probe_sw_back`: 7 `SwitchPlayerCharacter(NPC_PLAYER)`, then 8
///   `GetTag(GetFirstPC())` (the main character: no tag), 9
///   `GetIsPC(GetObjectByTag(the made companion))`, 10
///   `SwitchPlayerCharacter(UNKNOWN)`;
/// - `probe_min_one_on` and `probe_min_one_off`: `SetMinOneHP(GetFirstPC(),
///   TRUE)` and `SetMinOneHP(GetFirstPC(), FALSE)`;
/// - `probe_first`: `FIRST_TOKEN` `GetTag(GetFirstPC())`,
///   `FIRST_VALID_TOKEN` `GetIsObjectValid(GetFirstPC())` and
///   `STANDING_IS_PC_TOKEN` `GetIsPC(the standing companion)`.
fn library() -> crate::script::Library {
    use fmt_odyssey::ncs::{Const, Op};
    const CATALOG: &str = r#"
// 0
void SetCustomToken(int nCustomTokenNumber, string sTokenValue);
// 1
string IntToString(int nInteger);
// 2
int SwitchPlayerCharacter(int nNPC);
// 3
string GetTag(object oObject);
// 4
object GetFirstPC();
// 5
object GetPartyMemberByIndex(int nIndex);
// 6
int GetIsPC(object oCreature);
// 7
object GetPCSpeaker();
// 8
int GetPartyMemberCount();
// 9
object GetObjectByTag(string sTag, int nNth=0);
// 10
void SaveNPCState(int nNPC);
// 11
object SpawnAvailableNPC(int nNPC, location lPosition);
// 12
location GetLocation(object oObject);
// 13
void DestroyObject(object oDestroy, float fDelay=0.0f, int bNoFade = FALSE, float fDelayUntilFade = 0.0f, int nHideFeedback = 0);
// 14
void ChangeObjectAppearance(object oObjectToChange, int nAppearance);
// 15
int AddAvailableNPCByObject(int nNPC, object oCreature);
// 16
int RemoveAvailableNPC(int nNPC);
// 17
int AddPartyMember(int nNPC, object oCreature);
// 18
int GetIsObjectValid(object oObject);
// 19
void SetMinOneHP(object oCreature, int nMinOne);
// 20
object GetFirstItemInInventory(object oTarget=OBJECT_SELF);
// 21
void GiveItem(object oItem, object oGiveTo);
"#;
    let call = |routine: u16, args: u8| Op::Action { routine, args };
    let int = |value: i32| Op::Const(Const::Int(value));
    // Token `n` set to what `value` leaves on the stack (`string`, or an
    // int as text).
    let token = |asm: &mut script_ncs::probes::Asm, n: i32, value: &[Op], text: bool| {
        for op in value {
            asm.op(op.clone());
        }
        if !text {
            asm.op(call(1, 1));
        }
        asm.op(int(n)).op(call(0, 2));
    };
    let switch = |npc: i32| [int(npc), call(2, 1)];
    let first_tag = [call(4, 0), call(3, 1)];
    let to = |npc: u8| {
        let mut asm = script_ncs::probes::Asm::default();
        token(&mut asm, 1, &switch(i32::from(npc)), false);
        token(&mut asm, 2, &first_tag, true);
        token(&mut asm, 3, &[int(0), call(5, 1), call(3, 1)], true);
        token(&mut asm, 4, &[call(4, 0), call(6, 1)], false);
        asm.op(Op::Retn);
        (format!("probe_sw_to{npc}"), asm.build())
    };
    let mut seen = script_ncs::probes::Asm::default();
    token(&mut seen, 5, &[call(7, 0), call(3, 1)], true);
    token(&mut seen, 6, &[call(8, 0)], false);
    seen.op(Op::Retn);
    let mut back = script_ncs::probes::Asm::default();
    token(&mut back, 7, &switch(-1), false);
    token(&mut back, 8, &first_tag, true);
    let made = Op::Const(Const::String(TEMPLATES[0].1.as_bytes().to_vec()));
    token(&mut back, 9, &[int(0), made, call(9, 2), call(6, 1)], false);
    token(&mut back, 10, &switch(i32::from(UNKNOWN)), false);
    back.op(Op::Retn);
    // `probe_keep`: `SaveNPCState(STANDING)`; `probe_send`: the standing
    // one destroyed, as the games' scripts send a companion away;
    // `probe_spawn`: that, then 11
    // `GetTag(SpawnAvailableNPC(STANDING, GetLocation(GetFirstPC())))`.
    let mut keep = script_ncs::probes::Asm::default();
    keep.op(int(i32::from(STANDING)))
        .op(call(10, 1))
        .op(Op::Retn);
    // `GetObjectByTag(the standing one's tag)`.
    let standing = [
        int(0),
        Op::Const(Const::String(TEMPLATES[1].1.as_bytes().to_vec())),
        call(9, 2),
    ];
    let send_away: Vec<Op> = [
        int(0),
        Op::Const(Const::Float(0.0)),
        int(0),
        Op::Const(Const::Float(0.0)),
    ]
    .into_iter()
    .chain(standing.clone())
    .chain([call(13, 5)])
    .collect();
    let mut send = script_ncs::probes::Asm::default();
    let mut spawn = script_ncs::probes::Asm::default();
    for op in &send_away {
        send.op(op.clone());
        spawn.op(op.clone());
    }
    send.op(Op::Retn);
    let made_here = [
        call(4, 0),
        call(12, 1),
        int(i32::from(STANDING)),
        call(11, 2),
        call(3, 1),
    ];
    token(&mut spawn, 11, &made_here, true);
    spawn.op(Op::Retn);
    // `probe_spawn_changed`: sent away, then
    // `ChangeObjectAppearance(SpawnAvailableNPC(STANDING, …), ONE_HANDED)`
    // in the same run, as TSL's 107PER makes Kreia one-handed
    // (`a_kreia_cut`).
    let mut changed = script_ncs::probes::Asm::default();
    for op in &send_away {
        changed.op(op.clone());
    }
    changed.op(int(i32::from(ONE_HANDED)));
    for op in &made_here[..4] {
        changed.op(op.clone());
    }
    changed.op(call(14, 2)).op(Op::Retn);
    let mut first = script_ncs::probes::Asm::default();
    token(&mut first, FIRST_TOKEN, &first_tag, true);
    token(
        &mut first,
        FIRST_VALID_TOKEN,
        &[call(4, 0), call(18, 1)],
        false,
    );
    token(
        &mut first,
        STANDING_IS_PC_TOKEN,
        &[
            standing[0].clone(),
            standing[1].clone(),
            standing[2].clone(),
            call(6, 1),
        ],
        false,
    );
    first.op(Op::Retn);
    // `probe_min_one_on` and `probe_min_one_off`, as Taris's duel scripts
    // `k_ptar_duelring` and `k_ptar_duelend` set and clear it.
    let min_one = |on: i32| {
        let mut asm = script_ncs::probes::Asm::default();
        asm.op(int(on)).op(call(4, 0)).op(call(19, 2)).op(Op::Retn);
        asm.build()
    };
    // `probe_droid`, as TSL's Telos makes B-4D4 the player (`a_b4d4control`):
    // 13 `AddAvailableNPCByObject(STANDING, the standing one)`, 14
    // `SwitchPlayerCharacter(STANDING)`, then the standing one destroyed.
    // `probe_let_go`, as it lets him go (`a_czerkapad`): 15
    // `RemoveAvailableNPC(STANDING)`, 16 `SwitchPlayerCharacter(NPC_PLAYER)`.
    let mut droid = script_ncs::probes::Asm::default();
    let by_object: Vec<Op> = (standing.iter().cloned())
        .chain([int(i32::from(STANDING)), call(15, 2)])
        .collect();
    token(&mut droid, DROID_TOKENS[0], &by_object, false);
    token(
        &mut droid,
        DROID_TOKENS[1],
        &switch(i32::from(STANDING)),
        false,
    );
    for op in &send_away {
        droid.op(op.clone());
    }
    droid.op(Op::Retn);
    let mut let_go = script_ncs::probes::Asm::default();
    let removed = [int(i32::from(STANDING)), call(16, 1)];
    token(&mut let_go, DROID_TOKENS[2], &removed, false);
    token(&mut let_go, DROID_TOKENS[3], &switch(-1), false);
    let_go.op(Op::Retn);
    // `probe_rejoin`, as a scene adds the party again after a switch:
    // `REJOINED_TOKEN` `AddPartyMember(STANDING, SpawnAvailableNPC(STANDING,
    // GetLocation(GetFirstPC())))`.
    let mut rejoin = script_ncs::probes::Asm::default();
    let rejoined: Vec<Op> = (made_here[..4].iter().cloned())
        .chain([int(i32::from(STANDING)), call(17, 2)])
        .collect();
    token(&mut rejoin, REJOINED_TOKEN, &rejoined, false);
    rejoin.op(Op::Retn);
    // `probe_sw_strip`, as Brotherhood of Shadow's Taris flashback empties
    // the character switched to (`tem_change`): `SwitchPlayerCharacter(MADE)`,
    // then `GiveItem(GetFirstItemInInventory(GetFirstPC()), the standing
    // one)`. `probe_sw_return`, as it gives the items back (`load_ebon`):
    // `SwitchPlayerCharacter(NPC_PLAYER)`, then
    // `GiveItem(GetFirstItemInInventory(the standing one), GetFirstPC())`.
    let give = |asm: &mut script_ncs::probes::Asm, to: &[Op], from: &[Op]| {
        for op in to.iter().chain(from).chain(&[call(20, 1), call(21, 2)]) {
            asm.op(op.clone());
        }
    };
    let mut strip = script_ncs::probes::Asm::default();
    token(&mut strip, STRIP_TOKENS[0], &switch(i32::from(MADE)), false);
    give(&mut strip, &standing, &[call(4, 0)]);
    strip.op(Op::Retn);
    let mut give_back = script_ncs::probes::Asm::default();
    token(&mut give_back, STRIP_TOKENS[1], &switch(-1), false);
    give(&mut give_back, &[call(4, 0)], &standing);
    give_back.op(Op::Retn);
    let scripts = TEMPLATES.iter().map(|(npc, _)| to(*npc)).chain([
        ("probe_sw_seen".to_string(), seen.build()),
        ("probe_sw_back".to_string(), back.build()),
        ("probe_keep".to_string(), keep.build()),
        ("probe_send".to_string(), send.build()),
        ("probe_spawn".to_string(), spawn.build()),
        ("probe_spawn_changed".to_string(), changed.build()),
        ("probe_first".to_string(), first.build()),
        ("probe_min_one_on".to_string(), min_one(1)),
        ("probe_min_one_off".to_string(), min_one(0)),
        ("probe_droid".to_string(), droid.build()),
        ("probe_let_go".to_string(), let_go.build()),
        ("probe_rejoin".to_string(), rejoin.build()),
        ("probe_sw_strip".to_string(), strip.build()),
        ("probe_sw_return".to_string(), give_back.build()),
    ]);
    let creatures = TEMPLATES
        .iter()
        .map(|(_, template)| {
            (
                template.to_string(),
                Arc::new(companion(template, [0.0; 3])),
            )
        })
        .collect();
    crate::probe::library(CATALOG, scripts).with_creatures(creatures)
}

/// A companion of the probes made from `template`, standing at `at`
/// (metres) as the dev soldier.
fn companion(template: &str, at: [f32; 3]) -> ObjectData {
    ObjectData::creature(template, template, at, Sheet::dev_soldier())
}

/// The proving ground with the standing companion 3 m ahead of its entry
/// and `library`, as `game`'s module where one is named: the level and that
/// companion's object number.
fn ground(game: Option<&str>) -> Result<(Level, u32), String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    if let Some(game) = game {
        data.game = game.into();
    }
    let entry = data.entry;
    let (sin, cos) = crate::math::sin_cos_deg(entry.yaw);
    let [x, y, z] = entry.position;
    let number = u32::try_from(data.placements.len()).map_err(|error| error.to_string())?;
    let at = [x + 3.0 * cos, y + 3.0 * sin, z];
    data.placements.push(Placement::Own(ObjectData {
        yaw: entry.yaw,
        ..companion(TEMPLATES[1].1, at)
    }));
    Ok((ground.with_module(data).with_scripts(library()), number))
}

/// A world of `seats` on the ground (guests driving companions), both
/// companions available, the standing one on its creature (and in the
/// party, following the first seat, with `member`): the world, its level
/// and the standing companion's id.
fn switch_world(seats: u8, member: bool) -> Result<(SimWorld, Level, SimId), String> {
    switch_world_in(None, seats, member)
}

/// `switch_world` on `game`'s ground (`ground`).
fn switch_world_in(
    game: Option<&str>,
    seats: u8,
    member: bool,
) -> Result<(SimWorld, Level, SimId), String> {
    let (level, number) = ground(game)?;
    switch_world_on(level, number, seats, member)
}

/// `switch_world` on `level`, a ground (`ground`) whose standing companion
/// is object `number`.
fn switch_world_on(
    level: Level,
    number: u32,
    seats: u8,
    member: bool,
) -> Result<(SimWorld, Level, SimId), String> {
    let config = WorldConfig {
        seats,
        guests: Guests::Companions,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level.clone()).map_err(|error| error.to_string())?;
    let standing = world
        .snapshot()
        .entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Creature, number))
        .map(|entity| entity.id)
        .ok_or("no standing companion")?;
    let mut state = world.script_state().clone();
    for (npc, template) in TEMPLATES {
        let object = (npc == STANDING).then_some(standing.0);
        let slot = crate::script::party::Npc {
            template: template.to_string(),
            object,
            kept: None,
            template_data: None,
        };
        state.party.available.insert(npc, slot);
    }
    if member {
        state.party.join(STANDING, standing.0);
        let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
        for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
            if id.0 == standing {
                super::super::scripts::join(&mut fighting.0, true);
            }
        }
    }
    world.set_script_state(state);
    Ok((world, level, standing))
}

/// Seat 0 standing, or running forward; the seats past it standing.
fn run(world: &mut SimWorld, seats: u8, forward: i8) -> Snapshot {
    run_as(world, seats, forward, StepReason::Authority)
}

fn run_as(world: &mut SimWorld, seats: u8, forward: i8, reason: StepReason) -> Snapshot {
    let mut input = TickInput::default();
    for seat in 0..seats {
        let command = Command {
            angles: crate::moves::view_angles(0.0, 0.0),
            forward: if seat == 0 { forward } else { 0 },
            ..Command::default()
        };
        input.insert(Seat(seat), command);
    }
    let tick = world.tick() + 1;
    crate::step(world, tick, &input, 8, reason)
}

/// `script` run for the module before the next step.
fn queue(world: &mut SimWorld, script: &str) {
    let mut scripts = world.world.resource_mut::<super::super::scripts::Scripts>();
    let pending = Pending::new(script, crate::script::MODULE);
    scripts.state.pending.push(pending);
}

/// The custom tokens `numbers` set, in order ("" for one not set).
fn tokens(snapshot: &Snapshot, numbers: std::ops::RangeInclusive<i32>) -> Vec<String> {
    numbers
        .map(|n| {
            snapshot
                .talk
                .tokens
                .get(&n)
                .cloned()
                .unwrap_or_else(String::new)
        })
        .collect()
}

/// How far `id` moved across the floor from `from` to `to` (metres).
fn moved(from: &Snapshot, to: &Snapshot, id: SimId) -> f32 {
    apart(from.get(id), to.get(id))
}

/// How far apart two entities stand across the floor (metres).
fn apart(a: Option<&EntityState>, b: Option<&EntityState>) -> f32 {
    match (a, b) {
        (Some(a), Some(b)) => (b.position[0] - a.position[0]).hypot(b.position[1] - a.position[1]),
        _ => f32::MAX,
    }
}

/// What `scenario` saw, by moment.
struct Ran {
    level: Level,
    /// The original player and the companion made for the switch.
    own: SimId,
    made: Option<SimId>,
    /// After the switching script's step, the step after it (switched),
    /// seat 0's run on it, the scripts seeing it, the switching back's
    /// step, the step after, and seat 0's run then.
    switching: Snapshot,
    switched: Snapshot,
    walked: Snapshot,
    /// The scripts' state with `walked` (the switch in the party table).
    script: crate::script::State,
    seen: Snapshot,
    back: Snapshot,
    returned: Snapshot,
    walked_back: Snapshot,
}

/// Steps of seat 0's runs, and of standing still for a body let go to
/// come to rest.
const RUN_STEPS: usize = 30;
const REST_STEPS: usize = 60;

/// One seat on the ground: `probe_sw_to2` switches it to the companion with
/// no creature here (made beside the player), it runs `RUN_STEPS` steps,
/// `probe_sw_seen` reads the PC, `probe_sw_back` switches back, and it runs
/// again once the companion let go has come to rest.
fn scenario() -> Result<Ran, String> {
    let (mut world, level, _) = switch_world(1, false)?;
    let start = run(&mut world, 1, 0);
    let own = start.own(Seat(0)).map(|e| e.id).ok_or("no player")?;
    queue(&mut world, &format!("probe_sw_to{MADE}"));
    let switching = run(&mut world, 1, 0);
    let switched = run(&mut world, 1, 0);
    let made = world
        .script_state()
        .party
        .switched_body()
        .map(SimId)
        .filter(|id| switched.get(*id).is_some());
    let mut walked = switched.clone();
    for _ in 0..RUN_STEPS {
        walked = run(&mut world, 1, 127);
    }
    let script = world.script_state().clone();
    queue(&mut world, "probe_sw_seen");
    let seen = run(&mut world, 1, 0);
    queue(&mut world, "probe_sw_back");
    let back = run(&mut world, 1, 0);
    let mut returned = run(&mut world, 1, 0);
    for _ in 0..REST_STEPS {
        returned = run(&mut world, 1, 0);
    }
    let mut walked_back = returned.clone();
    for _ in 0..RUN_STEPS {
        walked_back = run(&mut world, 1, 127);
    }
    Ok(Ran {
        level,
        own,
        made,
        switching,
        switched,
        walked,
        script,
        seen,
        back,
        returned,
        walked_back,
    })
}

/// Whether `id` in `snapshot` is a creature driven by the first seat.
fn driven(snapshot: &Snapshot, id: SimId) -> bool {
    snapshot.get(id).is_some_and(|entity| {
        matches!(entity.kind, Kind::Object(ObjectKind::Creature, _))
            && entity
                .fighter
                .is_some_and(|f| f.mind.driver == Some(LEADER_SEAT))
    })
}

/// The checks (`kjk sim probes`; see each).
pub fn probes() -> crate::probe::Checks {
    let mut checks = match scenario() {
        Ok(ran) => scenario_checks(&ran),
        Err(why) => vec![("switch_scenario", Err(why))],
    };
    checks.push(("standing_creature_taken", standing_taken()));
    checks.push(("back_where_its_game_puts_it", back_where_its_game_puts_it()));
    checks.push(("played_made_from_the_object", played_made_from_the_object()));
    checks.push(("played_crosses_modules", played_crosses_modules()));
    checks.push(("carried_keeps_its_portrait", carried_keeps_its_portrait()));
    checks.push(("tsl_switch_sends_party_to_base", party_sent_to_base()));
    checks.push(("guest_drives_its_companion_again", guest_back_after_base()));
    checks.push(("party_table_keeps_a_companion", kept()));
    checks.push(("switch_makes_the_kept_companion", switch_makes_kept()));
    checks.push(("body_changed_as_it_is_made", changed_as_made()));
    checks.push(("taken_armour_not_doubled", taken_not_doubled()));
    checks.push(("kept_leaving_a_module", kept_leaving_module()));
    checks.push((
        "locals_go_with_the_companion",
        locals_go_with_the_companion(),
    ));
    checks.push(("hidden_member_arrives_drawn", hidden_member_arrives_drawn()));
    checks.push(("guest_gives_way", guest_gives_way()));
    checks.push((
        "other_seat_keeps_its_companion_through_a_switch",
        other_seat_keeps_its_companion(),
    ));
    checks.push(("leads_a_companion_while_switched", leads_while_switched()));
    checks.push(("install_after_switching_back", install_after_back()));
    checks.push(("led_companion_throws_punches", led_punches()));
    checks.push(("led_companion_has_its_players_aids", led_aids()));
    checks.push(("first_pc_is_the_main_character_while_led", led_first_pc()));
    checks.push((
        "min_one_hp_set_while_led_stays_on_the_main_character",
        led_min_one_hp(),
    ));
    checks.push(("led_companion_faces_the_arrival", led_faces_arrival()));
    checks.push(("xp_gained_while_switched_stays_behind", xp_stays_behind()));
    checks.push(("object_switch_keeps_own_xp", object_switch_keeps_own_xp()));
    checks.push((
        "unjoined_switch_cannot_level_up_even_with_high_xp",
        unjoined_switch_cannot_level_up_even_with_high_xp(),
    ));
    checks.push(("items_follow_a_switch_in_its_script", items_follow_switch()));
    checks
}

/// A script that switches seat 0 and then reads or fills `GetFirstPC()`'s
/// inventory in the same run works on the party's inventory, as
/// `GetFirstPC` already answers the creature switched to. Switched back
/// in a run, `GetFirstPC()` is the seat's own character again, and what
/// the script gives it goes into the party's inventory. Brotherhood of
/// Shadow's Taris flashback empties the party's inventory into a container
/// this way, and later fills it again from that container.
fn items_follow_switch() -> Result<String, String> {
    use crate::inventory::{Item, PARTY};
    let (mut world, _, standing) = switch_world(1, false)?;
    let item = |holder: u32| Item {
        template: "probe_item".into(),
        holder,
        slot: None,
        stack: 1,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    };
    // The standing companion's own item sorts first, so the switch back
    // gives that one to the player.
    const ITS_OWN: u32 = 0x7C00_F000;
    const THE_PARTYS: u32 = ITS_OWN + 1;
    let mut state = world.script_state().clone();
    state.items.insert(ITS_OWN, item(standing.0));
    state.items.insert(THE_PARTYS, item(PARTY));
    world.set_script_state(state);
    run(&mut world, 1, 0);
    let holder = |world: &SimWorld, id: u32| world.script_state().items.get(&id).map(|i| i.holder);
    queue(&mut world, "probe_sw_strip");
    run(&mut world, 1, 0);
    let stripped = holder(&world, THE_PARTYS);
    queue(&mut world, "probe_sw_return");
    let back = run(&mut world, 1, 0);
    let returned = holder(&world, ITS_OWN);
    let switches = tokens(&back, STRIP_TOKENS[0]..=STRIP_TOKENS[1]);
    check(
        stripped == Some(standing.0) && returned == Some(PARTY) && switches == ["1", "1"],
        format!(
            "the party's item given away by the switched script is held by {stripped:?} (the standing companion is {}); the item given back is held by {returned:?} (the party is {PARTY}); the switches returned {switches:?}",
            standing.0
        ),
    )
}

/// The experience the party gains while seat 0 plays a companion does not
/// reach seat 0's own character. Switched back, the party's XP is what it
/// was at the switch, as both executables give experience only to the
/// party's members and the character played (TSL's prologue: T3-M4's
/// experience is not the Exile's on Peragus).
fn xp_stays_behind() -> Result<String, String> {
    use crate::inventory::PARTY;
    let (mut world, ..) = switch_world(1, false)?;
    let mut state = world.script_state().clone();
    state.set_xp(PARTY, 1000);
    world.set_script_state(state);
    run(&mut world, 1, 0);
    queue(&mut world, &format!("probe_sw_to{MADE}"));
    run(&mut world, 1, 0);
    run(&mut world, 1, 0);
    let mut state = world.script_state().clone();
    state.give_xp(PARTY, 750);
    let during = state.xp(PARTY);
    world.set_script_state(state);
    queue(&mut world, "probe_sw_back");
    run(&mut world, 1, 0);
    let after = world.script_state().xp(PARTY);
    check(
        during == 1750 && after == 1000,
        format!(
            "the party's XP while switched {during}, switched back {after} (1000 at the switch)"
        ),
    )
}

/// A creature added to the party table by `AddAvailableNPCByObject` without
/// joining the party (`AddPartyMember`) keeps its own XP when switched to,
/// rather than inheriting the party's XP pool (TSL's B-4D4 on Telos and
/// Bao-Dur's Remote on Malachor V). While switched, it cannot level up off
/// the Exile's XP; once removed and switched back, the Exile's XP returns.
fn object_switch_keeps_own_xp() -> Result<String, String> {
    use crate::inventory::PARTY;
    use crate::levels::{Choices, Class, Classes, SKILLS};

    let (base_level, number) = ground(Some("tsl"))?;
    let class = Class {
        hit_die: 8,
        skill_points: 2,
        bab: (0..20).collect(),
        saves: vec![[1, 1, 1]; 20],
        defence: vec![0; 20],
        feat_picks: vec![0; 20],
        power_picks: vec![0; 20],
        skill_order: (0..SKILLS as u8).collect(),
        ..Class::default()
    };
    let classes = Classes {
        classes: vec![class],
        levels: vec![0, 1000, 3000],
        ..Classes::default()
    };
    let level = base_level.with_scripts(library().with_classes(classes));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).map_err(|e| e.to_string())?;
    let standing = world
        .snapshot()
        .entities
        .iter()
        .find(|entity| entity.kind == Kind::Object(ObjectKind::Creature, number))
        .map(|entity| entity.id)
        .ok_or("no standing companion")?;
    let mut state = world.script_state().clone();
    state.party.available.remove(&STANDING);
    state.set_xp(PARTY, 15_000);
    world.set_script_state(state);
    run(&mut world, 1, 0);

    queue(&mut world, "probe_droid");
    run(&mut world, 1, 0);
    let switched = run(&mut world, 1, 0);
    let droid_id = switched
        .body(Seat(0))
        .map(|e| e.id)
        .ok_or("no switched body")?;
    let level_before = switched
        .get(droid_id)
        .and_then(|e| e.sheet)
        .map_or(0, |s| s.level);
    let during_xp = world.script_state().xp(PARTY);

    // Attempt to level up the switched droid; must be refused (0 XP).
    let mut input = TickInput::default();
    input.insert(Seat(0), Command::default());
    input.act(Seat(0), crate::action::Action::LevelUp(Choices::default()));
    let tick = world.tick() + 1;
    let after_try = crate::step(&mut world, tick, &input, 8, StepReason::Authority);
    let level_after = after_try
        .get(droid_id)
        .and_then(|e| e.sheet)
        .map_or(0, |s| s.level);

    queue(&mut world, "probe_let_go");
    run(&mut world, 1, 0);
    let back = run(&mut world, 1, 0);
    let returned_xp = world.script_state().xp(PARTY);

    check(
        droid_id != standing
            && during_xp == 0
            && switched.progress.xp == 0
            && level_before == level_after
            && returned_xp == 15_000
            && back.progress.xp == 15_000,
        format!(
            "while switched: state xp {during_xp}, progress xp {}, level {level_before}->{level_after}; back: state xp {returned_xp}, progress xp {}",
            switched.progress.xp, back.progress.xp
        ),
    )
}

/// An unjoined object-added switched character (TSL's B-4D4 or Remote) cannot
/// level up even when the XP pool is high enough (for instance from an older
/// save or gained while switched), and exposes `progress.unjoined_switch = true`
/// so the Character screen hides Level Up. An unjoined template-added switch
/// (like T3-M4 in TSL's prologue) leaves `unjoined_switch = false` and can
/// still level up.
fn unjoined_switch_cannot_level_up_even_with_high_xp() -> Result<String, String> {
    use crate::inventory::PARTY;
    use crate::levels::{Choices, Class, Classes, SKILLS};

    let (base_level, _) = ground(Some("tsl"))?;
    let class = Class {
        hit_die: 8,
        skill_points: 2,
        bab: (0..20).collect(),
        saves: vec![[1, 1, 1]; 20],
        defence: vec![0; 20],
        feat_picks: vec![0; 20],
        power_picks: vec![0; 20],
        skill_order: (0..SKILLS as u8).collect(),
        ..Class::default()
    };
    let classes = Classes {
        classes: vec![class],
        levels: vec![0, 1000, 3000],
        ..Classes::default()
    };
    let level = base_level.with_scripts(library().with_classes(classes));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).map_err(|e| e.to_string())?;
    let mut state = world.script_state().clone();
    state.party.available.remove(&STANDING);
    state.set_xp(PARTY, 15_000);
    world.set_script_state(state);
    run(&mut world, 1, 0);

    queue(&mut world, "probe_droid");
    run(&mut world, 1, 0);
    let switched = run(&mut world, 1, 0);
    let droid_id = switched
        .body(Seat(0))
        .map(|e| e.id)
        .ok_or("no switched body")?;
    let level_before = switched
        .get(droid_id)
        .and_then(|e| e.sheet)
        .map_or(0, |s| s.level);

    // Force high XP in the switched pool to simulate an older save or XP gain
    // while controlling B-4D4.
    let mut state = world.script_state().clone();
    state.set_xp(PARTY, 15_000);
    world.set_script_state(state);

    let mut input = TickInput::default();
    input.insert(Seat(0), Command::default());
    input.act(Seat(0), crate::action::Action::LevelUp(Choices::default()));
    let tick = world.tick() + 1;
    let after_try = crate::step(&mut world, tick, &input, 8, StepReason::Authority);
    let level_after = after_try
        .get(droid_id)
        .and_then(|e| e.sheet)
        .map_or(0, |s| s.level);

    queue(&mut world, "probe_let_go");
    run(&mut world, 1, 0);
    let back = run(&mut world, 1, 0);

    // Now switch to an unjoined template-added NPC (like T3-M4 in TSL's prologue).
    queue(&mut world, "probe_sw_to2");
    run(&mut world, 1, 0);
    let tpl_switched = run(&mut world, 1, 0);
    let tpl_id = tpl_switched
        .body(Seat(0))
        .map(|e| e.id)
        .ok_or("no template-switched body")?;
    let tpl_before = tpl_switched
        .get(tpl_id)
        .and_then(|e| e.sheet)
        .map_or(0, |s| s.level);
    let mut tpl_input = TickInput::default();
    tpl_input.insert(Seat(0), Command::default());
    tpl_input.act(Seat(0), crate::action::Action::LevelUp(Choices::default()));
    let tpl_tick = world.tick() + 1;
    let tpl_after = crate::step(&mut world, tpl_tick, &tpl_input, 8, StepReason::Authority);
    let tpl_after_level = tpl_after
        .get(tpl_id)
        .and_then(|e| e.sheet)
        .map_or(0, |s| s.level);

    check(
        switched.progress.unjoined_switch
            && after_try.progress.unjoined_switch
            && !back.progress.unjoined_switch
            && level_before == level_after
            && !tpl_switched.progress.unjoined_switch
            && tpl_after_level == tpl_before + 1,
        format!(
            "object unjoined_switch {}->{}/{}, level {level_before}->{level_after}; template unjoined_switch {}, level {tpl_before}->{tpl_after_level}",
            switched.progress.unjoined_switch,
            after_try.progress.unjoined_switch,
            back.progress.unjoined_switch,
            tpl_switched.progress.unjoined_switch,
        ),
    )
}

/// Seat 0 leading `body` (the portrait click, `Action::Lead`): the step.
fn lead(world: &mut SimWorld, body: SimId) -> Snapshot {
    let mut input = TickInput::default();
    input.insert(Seat(0), Command::default());
    input.act(Seat(0), crate::action::Action::Lead(body));
    let tick = world.tick() + 1;
    crate::step(world, tick, &input, 8, StepReason::Authority)
}

/// `GetFirstPC()` is the main character, whoever leads the party, as in
/// the original (TSL's Goto's yacht: the command centre's trigger asks
/// for `GetFirstPC()`, and Mira at the head of the party does not fire it
/// when she enters). A main character is the character the story is about.
/// `GetIsPC` is true for the companion the first seat leads, because the
/// original reads it from the character a player controls.
fn led_first_pc() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(1, true)?;
    let start = run(&mut world, 1, 0);
    let main = start
        .own(Seat(0))
        .map(|e| e.id)
        .ok_or("no main character")?;
    let first = |world: &mut SimWorld, body: SimId| {
        lead(world, body);
        queue(world, "probe_first");
        let snapshot = run(world, 1, 0);
        tokens(&snapshot, FIRST_TOKEN..=FIRST_TOKEN)
            .into_iter()
            .chain(tokens(&snapshot, FIRST_VALID_TOKEN..=STANDING_IS_PC_TOKEN))
            .collect::<Vec<_>>()
    };
    let (led, back) = (first(&mut world, standing), first(&mut world, main));
    check(
        led == ["", "1", "1"] && back == ["", "1", "0"],
        format!(
            "GetFirstPC()'s tag, its validity and GetIsPC(the companion) with the companion leading {led:?}, with the main character leading {back:?}"
        ),
    )
}

/// A script that sets `SetMinOneHP(GetFirstPC(), TRUE)` while a companion
/// leads, and clears it with `FALSE` after the main character leads again,
/// as Taris's duel scripts do (`k_ptar_duelring` and `k_ptar_duelend`),
/// leaves the flag on the main character and then off it. The companion
/// never gets the flag.
fn led_min_one_hp() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(1, true)?;
    let start = run(&mut world, 1, 0);
    let main = start
        .own(Seat(0))
        .map(|e| e.id)
        .ok_or("no main character")?;
    let kept = |snapshot: &Snapshot, id: SimId| {
        let sheet = snapshot.get(id).and_then(|entity| entity.sheet);
        sheet.is_some_and(|sheet| sheet.flags & crate::combat::sheet::flags::MIN_ONE_HP != 0)
    };
    lead(&mut world, standing);
    queue(&mut world, "probe_min_one_on");
    let during = run(&mut world, 1, 0);
    lead(&mut world, main);
    queue(&mut world, "probe_min_one_off");
    let after = run(&mut world, 1, 0);
    let seen = (
        kept(&during, main),
        kept(&during, standing),
        kept(&after, main),
        kept(&after, standing),
    );
    check(
        seen == (true, false, false, false),
        format!(
            "kept at 1 HP, as (main character, companion) while the companion leads {:?} and after the main character leads again {:?}",
            (seen.0, seen.1),
            (seen.2, seen.3)
        ),
    )
}

/// Seat 0 switched to the made companion leads through the standing one
/// (the portrait click, `Action::Lead`): the standing one runs on seat 0's
/// commands, the one switched to stands (TSL's prologue: 3C-FD led to the
/// security console, T3-M4 waiting in the airlock); clicking the one
/// switched to takes the lead back.
fn leads_while_switched() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(1, true)?;
    run(&mut world, 1, 0);
    queue(&mut world, &format!("probe_sw_to{MADE}"));
    run(&mut world, 1, 0);
    let switched = run(&mut world, 1, 0);
    let made = world
        .script_state()
        .party
        .switched_body()
        .map(SimId)
        .ok_or("nothing switched to")?;
    lead(&mut world, standing);
    let mut walked = switched.clone();
    for _ in 0..RUN_STEPS {
        walked = run(&mut world, 1, 127);
    }
    let (ran, stood) = (
        moved(&switched, &walked, standing),
        moved(&switched, &walked, made),
    );
    lead(&mut world, made);
    let leader = world.script_state().party.leader;
    let back = run(&mut world, 1, 0);
    // The body the view follows and lists the party from (`Snapshot::body`)
    // is the one seat 0 moves: the one led, then the one switched to.
    let seen = |snapshot: &Snapshot| snapshot.body(Seat(0)).map(|body| body.id);
    let (seen_led, seen_back) = (seen(&walked), seen(&back));
    check(
        ran > 0.2
            && stood < 0.05
            && leader.is_none()
            && seen_led == Some(standing)
            && seen_back == Some(made),
        format!(
            "the one led ran {ran:.2} m, the one switched to moved {stood:.2} m; its portrait clicked, the leader {leader:?}; seat 0's body {seen_led:?} led, {seen_back:?} back"
        ),
    )
}

/// The companion led (`Action::Lead`) has its player's test aids: with the
/// player's own sheet immortal (`--god`), a blow that would kill the one
/// led leaves it standing at its last hit point (TSL's Bao-Dur led through
/// the old military base's force fields while its droids shot at him).
fn led_aids() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(1, true)?;
    world.add_player_flags(crate::combat::sheet::flags::IMMORTAL);
    run(&mut world, 1, 0);
    lead(&mut world, standing);
    let player = world
        .snapshot()
        .own(Seat(0))
        .map(|own| own.id)
        .ok_or("no player")?;
    world
        .world
        .resource_mut::<super::super::Hits>()
        .0
        .push(super::super::Hit {
            attacker: player,
            target: standing,
            source: crate::combat::damage::Source::Script {
                damage: u16::MAX,
                damage_type: None,
                cast: false,
                shot: None,
                staged: false,
            },
            point: None,
            direction: None,
        });
    let after = run(&mut world, 1, 0);
    let fighter = after.get(standing).and_then(|entity| entity.fighter);
    check(
        fighter.is_some_and(|f| f.alive() && f.hp > 0),
        format!(
            "the one led after a killing blow: {:?}",
            fighter.map(|f| (f.life, f.hp))
        ),
    )
}

/// The standing companion led (`Action::Lead`), empty-handed, throws a
/// punch at seat 0's attack press as its own body would, with no target
/// of its own (TSL's Bao-Dur led to strike a force field open).
fn led_punches() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(1, true)?;
    run(&mut world, 1, 0);
    lead(&mut world, standing);
    {
        let mut ids = world.world.query::<(bevy_ecs::entity::Entity, &Id)>();
        let body = ids
            .iter(&world.world)
            .find(|(_, id)| id.0 == standing)
            .map(|(entity, _)| entity);
        if let Some(body) = body {
            let bare = Sheet {
                weapons: [None; 2],
                ..Sheet::dev_soldier()
            };
            world
                .world
                .entity_mut(body)
                .insert(super::super::PlayerSheet(bare));
        }
    }
    let mut attack = TickInput::default();
    attack.insert(
        Seat(0),
        Command {
            buttons: crate::buttons::ATTACK,
            ..Command::default()
        },
    );
    let mut last = None;
    for _ in 0..RUN_STEPS {
        let tick = world.tick() + 1;
        last = Some(crate::step(
            &mut world,
            tick,
            &attack,
            8,
            StepReason::Authority,
        ));
    }
    let fighting = last
        .as_ref()
        .and_then(|snapshot| snapshot.entities.iter().find(|e| e.id == standing))
        .and_then(|entity| entity.fighter)
        .map(|fighter| fighter.combat_until > 0);
    check(
        fighting == Some(true),
        format!("the one led in a fight of its own press: {fighting:?}"),
    )
}

/// A module installed in the step whose script switched back carries the
/// seat's own character, and the companion given back, no member, is no
/// companion carried in (TSL's prologue ends so and starts Peragus at
/// once).
fn install_after_back() -> Result<String, String> {
    let (mut world, level, _) = switch_world(1, false)?;
    let start = run(&mut world, 1, 0);
    let own = start.own(Seat(0)).map(|e| e.id).ok_or("no player")?;
    queue(&mut world, &format!("probe_sw_to{MADE}"));
    run(&mut world, 1, 0);
    run(&mut world, 1, 0);
    let made = world
        .script_state()
        .party
        .switched_body()
        .map(SimId)
        .ok_or("nothing switched to")?;
    queue(&mut world, "probe_sw_back");
    run(&mut world, 1, 0);
    let after = world
        .install(level, None)
        .map_err(|error| error.to_string())?;
    // The same module installed again: the one given back is where the
    // module was left, on its own, not a companion carried in.
    let body = after.body(Seat(0)).map(|e| e.id);
    let follows = after
        .get(made)
        .and_then(|e| e.fighter)
        .map(|f| (f.mind.leader, f.mind.driver));
    check(
        body == Some(own) && follows.is_some_and(|f| f == (None, None)),
        format!(
            "seat 0's body {body:?} (its own {own:?}), the one given back's leader and driver {follows:?}"
        ),
    )
}

/// Seat 0 turned a quarter away from the ground's entry, leading the
/// standing companion. The same module installed: once the seat's next
/// commands, still turned the same way, move it, the companion faces the
/// arrival's way, as the player's own body does (issue 412: Bastila
/// leading arrived in the Sith base's last room facing the elevator).
fn led_faces_arrival() -> Result<String, String> {
    let (mut world, level, standing) = switch_world(1, true)?;
    let entry = level.module().ok_or("the ground has no module")?.entry.yaw;
    lead(&mut world, standing);
    let turned = |world: &mut SimWorld| {
        let mut input = TickInput::default();
        let command = Command {
            angles: crate::moves::view_angles(0.0, entry + 90.0),
            ..Command::default()
        };
        input.insert(Seat(0), command);
        let tick = world.tick() + 1;
        crate::step(world, tick, &input, 8, StepReason::Authority)
    };
    turned(&mut world);
    world
        .install(level, None)
        .map_err(|error| error.to_string())?;
    let after = turned(&mut world);
    let yaw = after
        .get(standing)
        .and_then(|entity| entity.player)
        .map(|player| player.view[1])
        .ok_or("the companion is not there")?;
    let off = (yaw - entry).rem_euclid(360.0);
    check(
        off.min(360.0 - off) < 1.0,
        format!("the companion faces {yaw:.1} degrees, the arrival {entry:.1}"),
    )
}

/// A companion standing in a module the party leaves, not in the party, is
/// kept by the party table as it stands, its body too (TSL's executable at a
/// module change: 107PER's one-handed Kreia, spawned on the Ebon Hawk); one
/// made from the table then has that body. A script hid it in the module
/// left (`EnableRendering`), and the one made from the table is drawn: the
/// table keeps its body, not that flag.
fn kept_leaving_module() -> Result<String, String> {
    let (mut world, level, standing) = switch_world(1, false)?;
    let one_handed = crate::combat::Look {
        appearance: Some(ONE_HANDED),
        head: None,
    };
    hide_as(&mut world, standing, Some(one_handed));
    run(&mut world, 1, 0);
    world
        .install(level, None)
        .map_err(|error| error.to_string())?;
    let kept = (world.script_state().party.available.get(&STANDING))
        .and_then(|slot| slot.kept)
        .map(|kept| (kept.from, kept.look));
    queue(&mut world, "probe_spawn");
    run(&mut world, 1, 0);
    let after = run(&mut world, 1, 0);
    let made = (world.script_state().party.available.get(&STANDING))
        .and_then(|slot| slot.object)
        .and_then(|id| after.get(SimId(id)))
        .and_then(|entity| entity.fighter)
        .map(|fighter| (fighter.look, fighter.hidden));
    check(
        kept == Some((standing.0, one_handed)) && made == Some((one_handed, false)),
        format!(
            "kept {kept:?} (from #{}), made from it (look, hidden) {made:?}",
            standing.0
        ),
    )
}

/// A companion's local booleans and numbers go with it through the party
/// table, as KOTOR's table keeps the whole creature with its var tables. A
/// companion out of the party has a local boolean and a local number set,
/// as its conversations set them. The party leaves the module, so the table
/// keeps the companion as it stands. A script destroys the companion and
/// makes it again from the table (`SpawnAvailableNPC`), as TSL's Ebon Hawk
/// spawns the companions left aboard. The creature made has both locals.
/// It is given one more boolean, then made again with no keep between, and
/// that creature has all three. The creature the table first kept still has
/// its own locals. TSL's Bao-Dur greeted the player as a stranger after every
/// area change, because each creature made of him started with no locals.
fn locals_go_with_the_companion() -> Result<String, String> {
    const SAID: i32 = 5;
    const SAID_LATER: i32 = 6;
    const COUNT: i32 = 3;
    const COUNTED: i32 = 42;
    let (mut world, level, standing) = switch_world(1, false)?;
    let mut state = world.script_state().clone();
    state
        .locals
        .insert((crate::LocalOwnerKey::Entity(standing.0), 0, SAID), 1);
    state.locals.insert(
        (crate::LocalOwnerKey::Entity(standing.0), 1, COUNT),
        COUNTED,
    );
    world.set_script_state(state);
    run(&mut world, 1, 0);
    world
        .install(level, None)
        .map_err(|error| error.to_string())?;
    // The companion destroyed and made again from the table: its creature.
    let remake = |world: &mut SimWorld, was: u32| {
        queue(world, "probe_spawn");
        run(world, 1, 0);
        run(world, 1, 0);
        (world.script_state().party.available.get(&STANDING))
            .and_then(|slot| slot.object)
            .filter(|id| *id != was)
    };
    let locals = |world: &SimWorld, of: u32| -> Vec<(u8, i32, i32)> {
        world.script_state().locals_of(of).collect()
    };
    let made = remake(&mut world, standing.0).ok_or("no companion made")?;
    let made_has = locals(&world, made);
    let mut state = world.script_state().clone();
    state
        .locals
        .insert((crate::LocalOwnerKey::Entity(made), 0, SAID_LATER), 1);
    world.set_script_state(state);
    let again = remake(&mut world, made).ok_or("no companion made again")?;
    let first = vec![(0, SAID, 1), (1, COUNT, COUNTED)];
    let all = vec![(0, SAID, 1), (0, SAID_LATER, 1), (1, COUNT, COUNTED)];
    let (kept, again_has) = (locals(&world, standing.0), locals(&world, again));
    check(
        kept == first && made_has == first && again_has == all,
        format!(
            "locals (kind, index, value): kept #{} {kept:?}, made #{made} {made_has:?}, made again #{again} {again_has:?}",
            standing.0
        ),
    )
}

/// Creature `who` hidden as a script's `EnableRendering(who, FALSE)` hides
/// it, and given `look` when there is one.
fn hide_as(world: &mut SimWorld, who: SimId, look: Option<crate::combat::Look>) {
    let mut fighters = world.world.query::<(&Id, &mut Fighting)>();
    for (id, mut fighting) in fighters.iter_mut(&mut world.world) {
        if id.0 == who {
            fighting.0.hidden = true;
            fighting.0.look = look.unwrap_or(fighting.0.look);
        }
    }
}

/// A companion in the party that a script hid is drawn in the module the
/// party goes to: the flag stays with the module left.
fn hidden_member_arrives_drawn() -> Result<String, String> {
    let (mut world, level, standing) = switch_world(1, true)?;
    hide_as(&mut world, standing, None);
    run(&mut world, 1, 0);
    world
        .install(level, None)
        .map_err(|error| error.to_string())?;
    let after = run(&mut world, 1, 0);
    let hidden = (after.get(standing))
        .and_then(|entity| entity.fighter)
        .map(|fighter| fighter.hidden);
    check(
        hidden == Some(false),
        format!("the companion #{} arrives hidden: {hidden:?}", standing.0),
    )
}

/// What the scenario shows (see each check's words).
fn scenario_checks(ran: &Ran) -> crate::probe::Checks {
    let (own, made) = (ran.own, ran.made.unwrap_or(SimId(u32::MAX)));
    let tag = TEMPLATES[0].1;
    let body = |snapshot: &Snapshot| snapshot.body(Seat(0)).map(|entity| entity.id);
    let in_step = tokens(&ran.switching, 1..=4);
    let seen = tokens(&ran.seen, 5..=6);
    let back = tokens(&ran.back, 7..=10);
    let own_kind = ran.switched.get(own).map(|entity| entity.kind);
    let released = ran
        .returned
        .get(made)
        .and_then(|entity| entity.fighter)
        .map(|fighter| (fighter.mind.driver, fighter.mind.leader));
    let again = scenario().map(|again| again.walked_back.hash());
    vec![
        (
            "made_from_template",
            check(
                ran.made.is_some() && ran.switching.spawned.len() == 1,
                format!(
                    "the companion's creature {:?}, made in play {:?}",
                    ran.made, ran.switching.spawned
                ),
            ),
        ),
        (
            "scripts_see_it_at_once",
            check(
                in_step == ["1", tag, tag, "1"],
                format!(
                    "Switch, GetFirstPC's tag, member 0's tag, GetIsPC(GetFirstPC): {in_step:?}"
                ),
            ),
        ),
        (
            "seat_moves_it",
            check(
                body(&ran.switched) == Some(made)
                    && driven(&ran.switched, made)
                    && own_kind == Some(Kind::Avatar(Seat(0))),
                format!(
                    "seat 0's body {:?} (the companion {made:?}), the player's own still {own_kind:?}",
                    body(&ran.switched)
                ),
            ),
        ),
        ("seat_walks_it", {
            let (ran_m, stood_m) = (
                moved(&ran.switched, &ran.walked, made),
                moved(&ran.switched, &ran.walked, own),
            );
            check(
                ran_m >= 0.4 && stood_m < 0.1,
                format!("the companion ran {ran_m:.2} m, the player's own moved {stood_m:.2} m"),
            )
        }),
        (
            "pc_speaker_and_party",
            check(
                seen == [tag, "1"],
                format!("GetPCSpeaker's tag, GetPartyMemberCount: {seen:?}"),
            ),
        ),
        (
            "switched_back",
            check(
                back == ["1", "", "0", "0"]
                    && body(&ran.returned) == Some(own)
                    && released.is_none(),
                format!(
                    "Switch(NPC_PLAYER), GetFirstPC's tag, GetIsPC(companion), Switch(unknown): {back:?}; seat 0's body {:?}; the companion's creature, gone as the exe's `KillNPCObject` takes it: {released:?}",
                    body(&ran.returned)
                ),
            ),
        ),
        ("seat_walks_its_own_again", {
            let ran_m = moved(&ran.returned, &ran.walked_back, own);
            check(ran_m >= 0.4, format!("the player ran {ran_m:.2} m"))
        }),
        ("kept_in_snapshots", restored(ran, made)),
        ("kept_in_saves", saved(ran)),
        ("predicts_as_authority", predicted(ran, made)),
        (
            "same_every_run",
            check(
                again
                    .as_ref()
                    .is_ok_and(|hash| *hash == ran.walked_back.hash()),
                format!("{} then {again:?}", ran.walked_back.hash().short()),
            ),
        ),
    ]
}

/// A switched snapshot encodes and decodes, and a world made from it is the
/// same world: the companion seat 0's body, the player's own benched (still
/// its avatar in the snapshot).
fn restored(ran: &Ran, made: SimId) -> Result<String, String> {
    let start = &ran.walked;
    let decoded = Snapshot::decode(&start.encode()).is_ok_and(|decoded| decoded == *start);
    let mut world =
        SimWorld::from_snapshot(start, ran.level.clone()).map_err(|error| error.to_string())?;
    let again = world.snapshot();
    let benched = world
        .world
        .query::<(&Id, &Benched)>()
        .iter(&world.world)
        .map(|(id, _)| id.0)
        .collect::<Vec<_>>();
    check(
        decoded && again == *start && benched == [ran.own] && driven(&again, made),
        format!(
            "decoded {decoded}, restored the same {}, benched {benched:?}",
            again == *start
        ),
    )
}

/// A game saved while switched and loaded goes on as the saved one does,
/// every step for 200, seat 0 running: the party table's switch rides in
/// the save.
fn saved(ran: &Ran) -> Result<String, String> {
    let (mut world, ..) = switch_world(1, false)?;
    run(&mut world, 1, 0);
    queue(&mut world, &format!("probe_sw_to{MADE}"));
    for _ in 0..3 {
        run(&mut world, 1, 0);
    }
    let save = crate::Save {
        hz: crate::TICK_HZ,
        level: ran.level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let loaded = crate::Save::decode(&save.encode()).map_err(|error| error.to_string())?;
    let mut again = loaded.world(&ran.level, 1, None)?;
    let switched = again.script_state().party.switched;
    for step in 0..200 {
        let (a, b) = (run(&mut world, 1, 127), run(&mut again, 1, 127));
        if a.hash() != b.hash() {
            return Err(format!("apart at step {step} after loading"));
        }
    }
    check(
        loaded == save && switched == Some(MADE),
        format!("the save read back the same, switched to {switched:?}, alike for 200 steps"),
    )
}

/// A client's prediction from a switched snapshot (no scripts' state, so
/// no switch in a party table, no minds) moves the companion as the
/// authority (with its scripts' state) does: the snapshot's driver is all
/// it needs.
fn predicted(ran: &Ran, made: SimId) -> Result<String, String> {
    let start = &ran.walked;
    let stepped = |reason: StepReason| -> Result<Option<Vec<u8>>, String> {
        let mut world =
            SimWorld::from_snapshot(start, ran.level.clone()).map_err(|error| error.to_string())?;
        if reason == StepReason::Authority {
            world.set_script_state(ran.script.clone());
        }
        let next = run_as(&mut world, 1, 127, reason);
        Ok(next.get(made).map(Snapshot::record))
    };
    let (authority, predicted) = (
        stepped(StepReason::Authority)?,
        stepped(StepReason::Predict)?,
    );
    check(
        authority.is_some() && authority == predicted,
        format!(
            "the companion predicted as the authority moves it: {}",
            authority == predicted
        ),
    )
}

/// The companion standing in the module is switched to on its own
/// creature: nothing is made.
fn standing_taken() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(1, false)?;
    run(&mut world, 1, 0);
    queue(&mut world, &format!("probe_sw_to{STANDING}"));
    run(&mut world, 1, 0);
    let after = run(&mut world, 1, 0);
    let body = after.body(Seat(0)).map(|entity| entity.id);
    check(
        body == Some(standing) && after.spawned.is_empty(),
        format!(
            "seat 0's body {body:?} (the standing companion {standing:?}), made {:?}",
            after.spawned
        ),
    )
}

/// Seat 0 switched to the standing companion, no member, runs it on and
/// switches back: in TSL its own character is away meanwhile and comes back
/// where the companion stood (Nar Shaddaa: the Exile made at Mira's place
/// by the vent door, outside Visquis's ring), in K1 it stays where it stood
/// (the Leviathan's cage); in both the companion's creature is gone.
fn back_where_its_game_puts_it() -> Result<String, String> {
    let mut seen = Vec::new();
    let mut held = true;
    for game in ["k1", "tsl"] {
        let (mut world, _, standing) = switch_world_in(Some(game), 1, false)?;
        let start = run(&mut world, 1, 0);
        let own = start.own(Seat(0)).map(|e| e.id).ok_or("no player")?;
        queue(&mut world, &format!("probe_sw_to{STANDING}"));
        run(&mut world, 1, 0);
        let mut walked = run(&mut world, 1, 0);
        let away = walked.get(own).is_some_and(|e| walked.away(e));
        for _ in 0..RUN_STEPS {
            walked = run(&mut world, 1, 127);
        }
        queue(&mut world, "probe_sw_back");
        run(&mut world, 1, 0);
        let back = run(&mut world, 1, 0);
        let leaves = super::leaves_area(crate::combat::passive::Game::named(game));
        let (from, there, whose) = if leaves {
            (&walked, standing, "the companion")
        } else {
            (&start, own, "it")
        };
        let off = apart(from.get(there), back.get(own));
        let gone = back.get(standing).is_none();
        held &= away == leaves && off < 0.1 && gone;
        seen.push(format!(
            "{game}: away {away}, back {off:.2} m from where {whose} stood, the companion gone {gone}"
        ));
    }
    check(held, seen.join("; "))
}

/// TSL's switch sends the party to base (Goto's yacht, `a_gotocut1_clean`).
/// The standing companion is in the party. Switched to the other one, seat
/// 0 plays a companion made beside it, and the standing one leaves the
/// party and its creature goes. Switched to the standing one itself, it
/// leaves the party all the same and is made anew beside the player, not
/// where it stood (Q-0470). K1 keeps the party and plays the standing one
/// where it stands.
fn party_sent_to_base() -> Result<String, String> {
    let mut seen = Vec::new();
    let mut held = true;
    for (game, to) in [("tsl", MADE), ("tsl", STANDING), ("k1", STANDING)] {
        let (mut world, _, standing) = switch_world_in(Some(game), 1, true)?;
        let start = run(&mut world, 1, 0);
        let own = start.own(Seat(0)).map(|e| e.id).ok_or("no player")?;
        queue(&mut world, &format!("probe_sw_to{to}"));
        run(&mut world, 1, 0);
        let after = run(&mut world, 1, 0);
        let body = after.body(Seat(0)).map(|e| e.id);
        let members = world.script_state().party.members.clone();
        let standing_gone = after.get(standing).is_none();
        let from_player = body.map_or(f32::MAX, |body| apart(start.get(own), after.get(body)));
        let ok = if game == "tsl" {
            standing_gone
                && members.is_empty()
                && body.is_some_and(|body| body != standing)
                && from_player < 2.0
        } else {
            body == Some(standing) && members == [STANDING]
        };
        held &= ok;
        seen.push(format!(
            "{game} to {to}: body {body:?} {from_player:.2} m from the player, the standing one {standing:?} gone {standing_gone}, members {members:?}"
        ));
    }
    check(held, seen.join("; "))
}

/// In co-op TSL, seat 1 drives the standing companion, a member. Seat 0's
/// switch to the other companion sends it to base, and seat 1 has no body
/// meanwhile. When a scene adds it to the party again (`probe_rejoin`),
/// seat 1 drives the new creature.
fn guest_back_after_base() -> Result<String, String> {
    let (mut world, _, standing) = switch_world_in(Some("tsl"), 2, true)?;
    let start = run(&mut world, 2, 0);
    let before = start.body(Seat(1)).map(|e| e.id);
    queue(&mut world, &format!("probe_sw_to{MADE}"));
    run(&mut world, 2, 0);
    let sent = run(&mut world, 2, 0);
    let between = sent.body(Seat(1)).map(|e| e.id);
    queue(&mut world, "probe_rejoin");
    run(&mut world, 2, 0);
    let mut back = run(&mut world, 2, 0);
    for _ in 0..REST_STEPS {
        back = run(&mut world, 2, 0);
    }
    let after = back.body(Seat(1)).map(|e| e.id);
    let joined = tokens(&back, REJOINED_TOKEN..=REJOINED_TOKEN);
    let made = world.script_state().party.available[&STANDING]
        .object
        .map(SimId);
    check(
        before == Some(standing)
            && between.is_none()
            && after.is_some()
            && after == made
            && after != Some(standing)
            && joined == ["1"],
        format!(
            "seat 1 drove {before:?} (the standing one {standing:?}), then {between:?}, then {after:?} (made again {made:?}), rejoined {joined:?}"
        ),
    )
}

/// TSL's Telos plays B-4D4 so (`probe_droid`): the standing creature is
/// made a companion, switched to, and destroyed by the same script. Made
/// available by object, the table saves the creature and names none, as
/// both executables do, so the switch makes a new one from the table at
/// the player's place, and seat 0 plays that one while the standing one is
/// destroyed. Letting it go (`probe_let_go`) takes it off the table before
/// switching back: seat 0 has its own character again and the creature is
/// gone. In both games. The companion number is not yet available, as
/// Bao-Dur's is not when Telos plays B-4D4: a number already available is
/// not made available again (`tsl_probes`' `available_again_refused`).
fn played_made_from_the_object() -> Result<String, String> {
    let mut seen = Vec::new();
    let mut held = true;
    for game in ["k1", "tsl"] {
        let (mut world, _, standing) = switch_world_in(Some(game), 1, false)?;
        let mut state = world.script_state().clone();
        state.party.available.remove(&STANDING);
        world.set_script_state(state);
        let start = run(&mut world, 1, 0);
        let own = start.own(Seat(0)).map(|e| e.id).ok_or("no player")?;
        queue(&mut world, "probe_droid");
        run(&mut world, 1, 0);
        let mut played = run(&mut world, 1, 0);
        for _ in 0..RUN_STEPS {
            played = run(&mut world, 1, 127);
        }
        let body = played.body(Seat(0)).map(|e| e.id);
        queue(&mut world, "probe_let_go");
        run(&mut world, 1, 0);
        let back = run(&mut world, 1, 0);
        let returned = back.body(Seat(0)).map(|e| e.id);
        let available = world.script_state().party.available.contains_key(&STANDING);
        let calls = tokens(&back, DROID_TOKENS[0]..=DROID_TOKENS[3]);
        let made_gone = body.is_some_and(|made| back.get(made).is_none());
        let ok = body.is_some()
            && body != Some(standing)
            && played.get(standing).is_none()
            && made_gone
            && returned == Some(own)
            && !available
            && calls.iter().all(|call| call == "1");
        held &= ok;
        seen.push(format!(
            "{game}: played {body:?} (the standing one {standing:?}, destroyed {}), then {returned:?} (its own {own:?}), the one played gone {made_gone}, still available {available}, calls {calls:?}",
            played.get(standing).is_none()
        ));
    }
    check(held, seen.join("; "))
}

/// TSL's Telos takes B-4D4 so, through the docks to the Czerka offices
/// (`probe_droid`, then two module changes): the standing creature is made
/// a companion by object and switched to, and the creature the switch makes
/// of it is taken through two modules whose libraries lack its template, as
/// the docks (201TEL) lack the droid's. Seat 0 still plays that one in the
/// second module, and the creature has its facts in both (the portrait at
/// the bottom left is read from them).
fn played_crosses_modules() -> Result<String, String> {
    let (mut world, _, standing) = switch_world_in(Some("tsl"), 1, false)?;
    let mut state = world.script_state().clone();
    state.party.available.remove(&STANDING);
    world.set_script_state(state);
    queue(&mut world, "probe_droid");
    run(&mut world, 1, 0);
    let played = run(&mut world, 1, 0).body(Seat(0)).map(|entity| entity.id);
    let mut seen = vec![format!("plays {played:?} (the droid {standing:?})")];
    let mut held = played.is_some() && played != Some(standing);
    for name in ["probe_docks", "probe_offices"] {
        let (level, _) = ground(Some("tsl"))?;
        let mut data = (**level.module().ok_or("the ground has no module")?).clone();
        data.name = name.into();
        data.placements.pop();
        let made = TEMPLATES[..1]
            .iter()
            .map(|(_, template)| {
                let facts = Arc::new(companion(template, [0.0; 3]));
                (template.to_string(), facts)
            })
            .collect();
        let level = level
            .with_module(data)
            .with_scripts(library().with_creatures(made));
        world
            .install(level, None)
            .map_err(|error| error.to_string())?;
        let after = run(&mut world, 1, 0);
        let body = after.body(Seat(0));
        // The facts as the world's level has them: the one installed, with
        // the templates the party table kept.
        let instances = crate::Instances::in_snapshot(world.level(), &after);
        let facts = body
            .and_then(|entity| instances.of_entity(entity))
            .map(|facts| facts.tag.clone());
        let ok = body.map(|entity| entity.id) == played && facts.is_some();
        held &= ok;
        seen.push(format!(
            "{name}: seat 0 plays {:?}, its facts' tag {facts:?}",
            body.map(|entity| entity.id)
        ));
    }
    check(held, seen.join("; "))
}

/// TSL's Telos plays B-4D4 from 204TEL, whose `n_b4d4` names the droid's
/// portrait. 203TEL and 209TEL ship their own `n_b4d4`, whose portrait row
/// is empty, and the docks (201TEL) ship none. The droid played
/// (`probe_droid`) is carried into a module whose library ships a template
/// of its name with the empty row, then into one that ships none, then into
/// one whose template names its portrait again. In each module the creature
/// seat 0 plays has the portrait of the creature the party table kept (the
/// HUD's portrait is read from it), as the original game loads the whole
/// kept creature. Where the module ships the template, every other fact is
/// the module's own template's.
fn carried_keeps_its_portrait() -> Result<String, String> {
    /// B-4D4's `portraits.2da` row in TSL.
    const KEPT: u16 = 61;
    /// The empty row that 203TEL's and 209TEL's `n_b4d4` name.
    const EMPTY: u16 = 0;
    let droid = TEMPLATES[1].1;
    let with_portrait = |row: u16| ObjectData {
        portrait: Some(row),
        ..companion(droid, [0.0; 3])
    };
    // The ground with the droid's template naming `row`, or none, and the
    // standing droid gone unless `standing`.
    let ground_with = |name: &str, row: Option<u16>, standing: bool| {
        let (level, number) = ground(Some("tsl"))?;
        let mut data = (**level.module().ok_or("the ground has no module")?).clone();
        data.name = name.into();
        if standing {
            let Some(Placement::Own(facts)) = data.placements.last_mut() else {
                return Err("the ground has no standing droid".to_string());
            };
            facts.portrait = row;
        } else {
            data.placements.pop();
        }
        let mut creatures: std::collections::BTreeMap<String, Arc<ObjectData>> = TEMPLATES[..1]
            .iter()
            .map(|(_, template)| {
                (
                    template.to_string(),
                    Arc::new(companion(template, [0.0; 3])),
                )
            })
            .collect();
        if let Some(row) = row {
            creatures.insert(droid.to_string(), Arc::new(with_portrait(row)));
        }
        let library = library().with_creatures(creatures);
        Ok::<_, String>((level.with_module(data).with_scripts(library), number))
    };
    let (level, number) = ground_with("probe_west", Some(KEPT), true)?;
    let (mut world, _, standing) = switch_world_on(level, number, 1, false)?;
    let mut state = world.script_state().clone();
    state.party.available.remove(&STANDING);
    world.set_script_state(state);
    queue(&mut world, "probe_droid");
    run(&mut world, 1, 0);
    let played = run(&mut world, 1, 0).body(Seat(0)).map(|entity| entity.id);
    let mut seen = vec![format!("plays {played:?} (the droid {standing:?})")];
    let mut held = played.is_some() && played != Some(standing);
    for (name, row) in [
        ("probe_east", Some(EMPTY)),
        ("probe_docks", None),
        ("probe_west", Some(KEPT)),
    ] {
        let (level, _) = ground_with(name, row, false)?;
        world
            .install(level, None)
            .map_err(|error| error.to_string())?;
        let after = run(&mut world, 1, 0);
        let body = after.body(Seat(0));
        let instances = crate::Instances::in_snapshot(world.level(), &after);
        let portrait = body
            .and_then(|entity| instances.of_entity(entity))
            .map(|facts| facts.portrait);
        // Where the module ships the template, every fact but the portrait
        // is that template's.
        let made = world.level().template(ObjectKind::Creature, droid);
        let as_own = row.is_none() || made.as_deref() == Some(&with_portrait(KEPT));
        let ok = body.map(|entity| entity.id) == played && portrait == Some(Some(KEPT)) && as_own;
        held &= ok;
        seen.push(format!(
            "{name} (its template's portrait {row:?}): seat 0 plays {:?}, its portrait {portrait:?}, the module's own facts but the portrait {as_own}",
            body.map(|entity| entity.id)
        ));
    }
    check(held, seen.join("; "))
}

/// A guest drives the standing companion, in the party; the first seat
/// switched to it takes it, the guest watches (no other free), and it
/// drives it again once the first seat switches back.
fn guest_gives_way() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(2, true)?;
    let bodies = |snapshot: &Snapshot| [0, 1].map(|seat| snapshot.body(Seat(seat)).map(|e| e.id));
    let before = bodies(&run(&mut world, 2, 0));
    queue(&mut world, &format!("probe_sw_to{STANDING}"));
    run(&mut world, 2, 0);
    let switched = run(&mut world, 2, 0);
    queue(&mut world, "probe_sw_back");
    run(&mut world, 2, 0);
    run(&mut world, 2, 0);
    let after = run(&mut world, 2, 0);
    let own = switched.own(Seat(0)).map(|e| e.id);
    let wanted = [
        [own, Some(standing)],
        [Some(standing), None],
        [own, Some(standing)],
    ];
    let seen = [before, bodies(&switched), bodies(&after)];
    check(
        seen == wanted,
        format!("seats 0 and 1 drive {seen:?} (wanted {wanted:?})"),
    )
}

/// The first seat switches to the companion no creature stands for (made
/// beside the player), while the second seat drives the standing one: the
/// first seat follows the switch, and the second keeps its companion. The
/// world cannot tell which machine sits in which seat, so this holds as
/// well when a guest plays the main character and the host a companion.
fn other_seat_keeps_its_companion() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(2, true)?;
    let bodies = |snapshot: &Snapshot| [0, 1].map(|seat| snapshot.body(Seat(seat)).map(|e| e.id));
    let before = bodies(&run(&mut world, 2, 0));
    queue(&mut world, &format!("probe_sw_to{MADE}"));
    run(&mut world, 2, 0);
    let switched = run(&mut world, 2, 0);
    let made = world.script_state().party.switched_body().map(SimId);
    let own = switched.own(Seat(0)).map(|e| e.id);
    let wanted = [[own, Some(standing)], [made, Some(standing)]];
    let seen = [before, bodies(&switched)];
    check(
        made.is_some() && made != own && seen == wanted,
        format!("seats 0 and 1 drive {seen:?} (wanted {wanted:?})"),
    )
}

/// The party table keeps a companion as it stood (`SaveNPCState`) and makes
/// it so again (`SpawnAvailableNPC`): hurt, its sheet its own, an item worn,
/// one-handed (TSL's Kreia), the creature made has the same hit points,
/// sheet, item and body (KOTOR's companions sent away keep their gear,
/// levels and looks); a save carries what the table kept.
fn kept() -> Result<String, String> {
    use crate::inventory::{FIRST_ITEM, Item};
    let (mut world, _, standing) = switch_world(1, true)?;
    let entity = world
        .world
        .query::<(bevy_ecs::entity::Entity, &Id)>()
        .iter(&world.world)
        .find(|(_, id)| id.0 == standing)
        .map(|(entity, _)| entity)
        .ok_or("no standing companion")?;
    let mut sheet = Sheet::dev_soldier();
    sheet.good_evil = 7;
    let mut found = world.world.entity_mut(entity);
    found.insert(super::super::PlayerSheet(sheet));
    let one_handed = crate::combat::Look {
        appearance: Some(ONE_HANDED),
        head: None,
    };
    if let Some(mut fighting) = found.get_mut::<Fighting>() {
        fighting.0.hp = 300;
        fighting.0.look = one_handed;
    }
    let mut state = world.script_state().clone();
    let item = FIRST_ITEM + state.next_item;
    state.next_item += 1;
    state.items.insert(
        item,
        Item {
            template: "probe_blade".into(),
            holder: standing.0,
            slot: Some(4),
            stack: 1,
            charges: 0,
            droppable: true,
            plot: false,
            identified: true,
            infinite: false,
            non_equippable: false,
            upgrades: 0,
            fitted: Vec::new(),
        },
    );
    world.set_script_state(state);
    run(&mut world, 1, 0);
    queue(&mut world, "probe_keep");
    run(&mut world, 1, 0);
    queue(&mut world, "probe_spawn");
    run(&mut world, 1, 0);
    let after = run(&mut world, 1, 0);
    let state = world.script_state();
    let made = state
        .party
        .available
        .get(&STANDING)
        .and_then(|slot| slot.object)
        .map(SimId)
        .filter(|id| *id != standing)
        .ok_or("no companion made")?;
    let body = after
        .get(made)
        .ok_or("the made companion is not in the world")?;
    let hp = body.fighter.map_or(0, |f| f.hp);
    let look = body.fighter.map(|f| f.look);
    let good_evil = body.sheet.map_or(0, |sheet| sheet.good_evil);
    let holder = state.items.get(&item).map_or(0, |item| item.holder);
    // Made, destroyed and made again with no save between (Dantooine's
    // Bastila, between the Padawan scene and the Council): the item goes on
    // to the newest creature; and a scene's strip of the creature it destroys
    // (`k_pdan_cut01`) is not the table's: it is worn again.
    let mut stripped = world.script_state().clone();
    if let Some(mut held) = stripped.items.get_mut(&item) {
        held.slot = None;
    }
    world.set_script_state(stripped);
    queue(&mut world, "probe_spawn");
    run(&mut world, 1, 0);
    run(&mut world, 1, 0);
    let state = world.script_state();
    let again = state
        .party
        .available
        .get(&STANDING)
        .and_then(|slot| slot.object)
        .filter(|id| *id != made.0)
        .ok_or("no companion made again")?;
    let holder_again = state.items.get(&item).map_or(0, |item| item.holder);
    let slot_again = state.items.get(&item).and_then(|item| item.slot);
    let mut out = crate::wire::Writer::default();
    state.encode(&mut out);
    let bytes = out.0;
    let back = crate::script::State::decode(&mut crate::wire::Reader::new("state", &bytes))
        .map_err(|error| error.to_string())?;
    check(
        hp == 300
            && look == Some(one_handed)
            && good_evil == 7
            && holder == made.0
            && holder_again == again
            && slot_again == Some(4)
            && back.party == state.party,
        format!(
            "made #{}: {hp} hundredths of HP, body {look:?}, good/evil {good_evil}, the item with #{holder}; made again #{again}, the item with #{holder_again} in slot {slot_again:?}; the table {}",
            made.0,
            if back.party == state.party {
                "round-trips"
            } else {
                "differs after a round trip"
            }
        ),
    )
}

/// A companion made from the table, its armour then taken into the party's
/// inventory by the player, destroyed and made again with no keep between:
/// the party owns the one armour, and the new companion does not wear a copy
/// of it (the table's copy goes back only to what a creature outside the
/// party was given, `Engine::keep_lent`).
fn taken_not_doubled() -> Result<String, String> {
    use crate::inventory::{FIRST_ITEM, Item, PARTY};
    const ARMOUR: &str = "probe_armour";
    let (mut world, _, standing) = switch_world(1, true)?;
    let mut state = world.script_state().clone();
    let item = FIRST_ITEM + state.next_item;
    state.next_item += 1;
    state.items.insert(
        item,
        Item {
            template: ARMOUR.into(),
            holder: standing.0,
            slot: Some(crate::inventory::slots::BODY),
            stack: 1,
            charges: 0,
            droppable: true,
            plot: false,
            identified: true,
            infinite: false,
            non_equippable: false,
            upgrades: 0,
            fitted: Vec::new(),
        },
    );
    world.set_script_state(state);
    run(&mut world, 1, 0);
    queue(&mut world, "probe_keep");
    run(&mut world, 1, 0);
    queue(&mut world, "probe_spawn");
    run(&mut world, 1, 0);
    run(&mut world, 1, 0);
    let mut taken = world.script_state().clone();
    if let Some(mut held) = taken.items.get_mut(&item) {
        (held.holder, held.slot) = (PARTY, None);
    }
    world.set_script_state(taken);
    queue(&mut world, "probe_spawn");
    run(&mut world, 1, 0);
    run(&mut world, 1, 0);
    let state = world.script_state();
    let again = (state.party.available.get(&STANDING)).and_then(|slot| slot.object);
    let armours: Vec<(u32, Option<u8>)> = (state.items.iter())
        .filter(|(_, held)| held.template == ARMOUR)
        .map(|(_, held)| (held.holder, held.slot))
        .collect();
    check(
        armours == [(PARTY, None)],
        format!("made again #{again:?}; the armours (holder, slot): {armours:?}"),
    )
}

/// A companion made from the table and given another body in the same run
/// (TSL's 107PER Kreia, `a_kreia_cut`: `SpawnAvailableNPC` then
/// `ChangeObjectAppearance`) stands in that body; the table keeps it
/// (`SaveNPCState`), so the next one made of it has it too.
fn changed_as_made() -> Result<String, String> {
    let (mut world, _, standing) = switch_world(1, true)?;
    let body_of = |snapshot: &Snapshot, world: &SimWorld| {
        let made = world
            .script_state()
            .party
            .available
            .get(&STANDING)?
            .object?;
        let look = snapshot.get(SimId(made))?.fighter?.look;
        Some((made, look.appearance))
    };
    queue(&mut world, "probe_spawn_changed");
    run(&mut world, 1, 0);
    let after = run(&mut world, 1, 0);
    let first = body_of(&after, &world).filter(|(made, _)| *made != standing.0);
    queue(&mut world, "probe_keep");
    run(&mut world, 1, 0);
    queue(&mut world, "probe_spawn");
    run(&mut world, 1, 0);
    let again = run(&mut world, 1, 0);
    let second = body_of(&again, &world).filter(|(made, _)| Some(*made) != first.map(|(id, _)| id));
    let wanted = Some(ONE_HANDED);
    check(
        first.is_some_and(|(_, row)| row == wanted) && second.is_some_and(|(_, row)| row == wanted),
        format!(
            "made changed {first:?}, made again from the table {second:?} (wanted row {ONE_HANDED})"
        ),
    )
}

/// A companion the table kept (levelled past its template: its sheet and
/// career), sent away, then switched to with no creature here: the one
/// made is the table's, as the party selection screen makes it (issue 89),
/// not its template anew.
fn switch_makes_kept() -> Result<String, String> {
    const LEVEL: u8 = 9;
    let (mut world, _, standing) = switch_world(1, true)?;
    let entity = world
        .world
        .query::<(bevy_ecs::entity::Entity, &Id)>()
        .iter(&world.world)
        .find(|(_, id)| id.0 == standing)
        .map(|(entity, _)| entity)
        .ok_or("no standing companion")?;
    let sheet = Sheet {
        level: LEVEL,
        ..Sheet::dev_soldier()
    };
    world
        .world
        .entity_mut(entity)
        .insert(super::super::PlayerSheet(sheet));
    let career = vec![(0, LEVEL)];
    let mut state = world.script_state().clone();
    state.careers.insert(standing.0, career.clone());
    world.set_script_state(state);
    for script in ["probe_keep", "probe_send", "probe_sw_to3"] {
        run(&mut world, 1, 0);
        queue(&mut world, script);
    }
    run(&mut world, 1, 0);
    let after = run(&mut world, 1, 0);
    let state = world.script_state();
    let made = state
        .party
        .available
        .get(&STANDING)
        .and_then(|slot| slot.object)
        .map(SimId)
        .filter(|id| *id != standing)
        .ok_or("no companion made")?;
    let level = after
        .get(made)
        .and_then(|body| body.sheet)
        .map_or(0, |sheet| sheet.level);
    let made_career = state.careers.get(&made.0);
    check(
        level == LEVEL && made_career == Some(&career),
        format!("made #{}: level {level}, career {made_career:?}", made.0),
    )
}
