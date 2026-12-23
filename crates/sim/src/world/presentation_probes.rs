//! The probes of the presentation and flow routines (`kjk sim probes
//! presentation`; `script::presentation`), on the proving ground, no
//! install, with the executables' numbers:
//! - the time conversions (a round 3 s, an hour the IFO's 2 minutes, a turn
//!   ten rounds), `AngleToVector`, `GetGameDifficulty` (Normal),
//!   `IsMoviePlaying` (never);
//! - the movie queue: played in order as one run, each with its own skip,
//!   emptied; kept across a module change until played; TSL's ending
//!   counting the game complete;
//! - `NoClicksFor`: placeables and talk refused until its game time is up,
//!   doors not;
//! - barks: `ActionBarkString` queued behind a wait; `BarkString` and it
//!   dropped while a conversation holds the world;
//! - a conversation ending its parties' stealth, unless
//!   `SetKeepStealthInDialog`;
//! - `DisplayFeedBackText`'s `feedbacktext.2da` line over its creature;
//! - `ShowTutorialWindow`: once, not in a conversation, kept in a save;
//! - `DisableMap`, `SetDisableTransit`, `SetReturnStrref` in the snapshot,
//!   the map kept in a save;
//! - an unescapable area's barred return kept by a world made from its
//!   snapshot alone, as a guest's is;
//! - bodies: `ChangeObjectAppearance` (and refused under a disguise),
//!   `DuplicateHeadAppearance`, `PlayOverlayAnimation`;
//! - `YavinHackDoorClose`, `SoundObjectSetPosition`,
//!   `SoundObjectGetPitchVariance`, `DisplayDatapad`;
//! - `EnableRendering`: a creature or a placeable hidden from view and from
//!   targeting, kept by a snapshot, hidden as it is made in the same run,
//!   and left as it was by `ChangeObjectAppearance` in the same run.

use fmt_odyssey::ncs::{Const, Ncs, Op};
use script_ncs::probes::Asm;
use script_ncs::vm::ObjectId;

use super::{Avatar, Fighting, Object, SimWorld};
use crate::action::{Action, Verb};
use crate::input::{Seat, TickInput};
use crate::module::{ObjectData, ObjectKind, Placement};
use crate::notice::{Notice, Screen};
use crate::probe::{Checks, check};
use crate::script::{Pending, Presentation};
use crate::snapshot::Snapshot;
use crate::{Level, StepReason};

const MSEC: u32 = 8;

const CATALOG: &str = r#"
int OBJECT_TYPE_CREATURE = 1;
int OBJECT_TYPE_PLACEABLE = 64;
// 0
void SetCustomToken(int nCustomTokenNumber, string sTokenValue);
// 1
string IntToString(int nInteger);
// 2
string FloatToString(float fFloat, int nWidth=18, int nDecimals=9);
// 3
float RoundsToSeconds(int nRounds);
// 4
float HoursToSeconds(int nHours);
// 5
float TurnsToSeconds(int nTurns);
// 6
vector AngleToVector(float fAngle);
// 7
int GetGameDifficulty();
// 8
int IsMoviePlaying();
// 9
void QueueMovie(string sMovie, int nSkippable = TRUE);
// 10
void PlayMovieQueue(int nAllowSkips = TRUE);
// 11
void NoClicksFor(float fDuration);
// 12
void ActionWait(float fSeconds);
// 13
void ActionBarkString(int strRef);
// 14
void BarkString(object oCreature, int strRef);
// 15
object GetFirstPC();
// 16
void DisplayFeedBackText(object oCreature, int nTextConstant);
// 17
void ShowTutorialWindow(int nWindow);
// 18
void DisableMap(int nFlag = FALSE);
// 19
void SetDisableTransit(int nFlag = FALSE);
// 20
void SetReturnStrref(int bShow, int srStringRef = 0, int srReturnQueryStrRef = 0);
// 21
void ChangeObjectAppearance(object oObjectToChange, int nAppearance);
// 22
int GetAppearanceType(object oCreature);
// 23
void DuplicateHeadAppearance(object oidCreatureToChange, object oidCreatureToMatch);
// 24
void PlayOverlayAnimation(object oTarget, int nAnimation);
// 25
void YavinHackDoorClose(object oCreature);
// 26
object GetObjectByTag(string sTag, int nNth = 0);
// 27
void SoundObjectSetPosition(object oSound, vector vPosition);
// 28
float SoundObjectGetPitchVariance(object oSound);
// 29
void DisplayDatapad(object oDatapad);
// 30
void SetKeepStealthInDialog(int nStealthState);
// 31
int BeginConversation(string sResRef = "", object oObjectToDialog = OBJECT_INVALID);
// 32
int GetLocalBoolean(object oObject, int nIndex);
// 33
int SetGlobalNumber(string sIdentifier, int nValue);
// 34
int GetGlobalNumber(string sIdentifier);
// 35
float VectorToAngle(vector vVector);
// 36
void EnableRendering(object oObject, int bEnable = TRUE);
// 37
object CreateObject(int nObjectType, string sTemplate, location lLocation, int bUseAppearAnimation=FALSE);
// 38
location Location(vector vPosition, float fOrientation);
// 39
vector Vector(float x=0.0f, float y=0.0f, float z=0.0f);
"#;

/// The templates `probe_make_hidden` makes, with their `OBJECT_TYPE_*`
/// numbers and where on the ground it makes them.
const MADE: [(ObjectKind, i32, &str, [f32; 2]); 2] = [
    (ObjectKind::Creature, 1, "made_body", [1.5, 1.5]),
    (ObjectKind::Placeable, 64, "made_box", [1.5, -1.5]),
];

/// The talk-table lines and rows the probes use: Kreia's `ActionBarkString`
/// (101PER's `k_kreia_ud`), TSL's `feedbacktext.2da` (Resisted, Immune,
/// Saved), TSL's Kreia hint (`tutorial.2da` row 51).
const KREIA_BARK: i32 = 49465;
const FEEDBACK: [u32; 3] = [36847, 36848, 36849];
const IMMUNE: i32 = 1;
const KREIA_HINT: u8 = 51;
/// An appearance a script gives (Kreia's final form, 904MAL), and the head
/// table's row the talker's appearance (row 1) names.
const KREIA_FINAL: i32 = 651;
const TALKER_HEAD: i16 = 12;
/// The sound object's UTS pitch variation, the talker's tag.
const PITCH: f32 = 0.25;
const SOUND: &str = "remote_cry";
const TALKER: &str = "talker";
/// The proving ground's door and the objects added after its trigger.
const GATE: u32 = 0;
const PANEL: u32 = 2;
const TALKER_INDEX: u32 = 3;

fn call(routine: u16, args: u8) -> Op {
    Op::Action { routine, args }
}

fn int(value: i32) -> Op {
    Op::Const(Const::Int(value))
}

fn float(value: f32) -> Op {
    Op::Const(Const::Float(value))
}

fn text(value: &str) -> Op {
    Op::Const(Const::String(value.as_bytes().to_vec()))
}

const SELF: Op = Op::Const(Const::Object(0));

/// Custom token `n` set to what `value` leaves, an int or (with
/// `decimals`) a float, as a string.
fn token(asm: &mut Asm, n: i32, value: &[Op], decimals: Option<i32>) {
    if let Some(decimals) = decimals {
        asm.op(int(decimals)).op(int(18));
    }
    for op in value {
        asm.op(op.clone());
    }
    match decimals {
        Some(_) => asm.op(call(2, 3)),
        None => asm.op(call(1, 1)),
    };
    asm.op(int(n)).op(call(0, 2));
}

/// A script of `ops` then a return.
fn script(ops: &[Op]) -> Ncs {
    let mut asm = Asm::default();
    for op in ops {
        asm.op(op.clone());
    }
    asm.op(Op::Retn);
    asm.build()
}

/// `probe_numbers`: tokens 1 to 7, `RoundsToSeconds(10)`,
/// `HoursToSeconds(1)`, `TurnsToSeconds(1)`, `AngleToVector(90)`'s x and y,
/// `GetGameDifficulty`, `IsMoviePlaying`.
fn numbers() -> Ncs {
    let mut asm = Asm::default();
    token(&mut asm, 1, &[int(10), call(3, 1)], Some(1));
    token(&mut asm, 2, &[int(1), call(4, 1)], Some(1));
    token(&mut asm, 3, &[int(1), call(5, 1)], Some(1));
    for (n, keep) in [(4, 0), (5, 4)] {
        let component = [
            float(90.0),
            call(6, 1),
            Op::Destruct {
                size: 12,
                offset: keep,
                keep: 4,
            },
        ];
        token(&mut asm, n, &component, Some(2));
    }
    token(&mut asm, 6, &[call(7, 0)], None);
    token(&mut asm, 7, &[call(8, 0)], None);
    for (n, v) in [
        (9, [0.0f32, 1.0, 0.0]),
        (10, [-1.0, 0.0, 0.0]),
        (11, [0.0, -1.0, 0.0]),
        (12, [0.0, 0.0, 0.0]),
    ] {
        token(
            &mut asm,
            n,
            &[float(v[0]), float(v[1]), float(v[2]), call(35, 1)],
            Some(2),
        );
    }
    token(
        &mut asm,
        13,
        &[float(135.0), call(6, 1), call(35, 1)],
        Some(2),
    );
    asm.op(Op::Retn);
    asm.build()
}

/// The probes' library: each script by name, the TSL tables they read,
/// and a conversation to start.
fn library() -> crate::script::Library {
    let pc = || call(15, 0);
    let sound = || [int(0), text(SOUND), call(26, 2)];
    let talker = || [int(0), text(TALKER), call(26, 2)];
    let panel = || [int(0), text("panel"), call(26, 2)];
    // `EnableRendering(who, on)`, `who` the ops that leave the object.
    let render = |who: &[Op], on: i32| {
        let mut ops = vec![int(on)];
        ops.extend(who.iter().cloned());
        ops.push(call(36, 2));
        ops
    };
    // `CreateObject` of a template in `MADE`, which leaves the object made.
    let make = |(_, kind, template, [x, y]): (ObjectKind, i32, &str, [f32; 2])| {
        let [x, y, z] = crate::determinism::ground_point(x, y, 0.0);
        let at = [float(z), float(y), float(x), call(39, 3), call(38, 2)];
        let mut ops = vec![int(0), float(0.0)];
        ops.extend(at);
        ops.extend([text(template), int(kind), call(37, 4)]);
        ops
    };
    // `EnableRendering(talker, on)`, then `ChangeObjectAppearance` on the
    // talker in the same run.
    let render_then_look = |on: i32| {
        let mut ops = render(&talker(), on);
        ops.push(int(KREIA_FINAL));
        ops.extend(talker());
        ops.push(call(21, 2));
        script(&ops)
    };
    let scripts: Vec<(&str, Ncs)> = vec![
        ("probe_numbers", numbers()),
        ("probe_hide_talker", script(&render(&talker(), 0))),
        ("probe_show_talker", script(&render(&talker(), 1))),
        ("probe_hide_panel", script(&render(&panel(), 0))),
        ("probe_show_panel", script(&render(&panel(), 1))),
        (
            "probe_make_hidden",
            script(&MADE.map(|made| render(&make(made), 0)).concat()),
        ),
        ("probe_hide_then_look", render_then_look(0)),
        ("probe_show_then_look", render_then_look(1)),
        (
            "probe_queue",
            script(&[
                int(1),
                text("TelMov02"),
                call(9, 2),
                int(0),
                text("HypMov01"),
                call(9, 2),
            ]),
        ),
        ("probe_play", script(&[int(0), call(10, 1)])),
        (
            "probe_ending",
            script(&[int(1), text("MalMov12"), call(9, 2)]),
        ),
        ("probe_no_clicks", script(&[float(1.0), call(11, 1)])),
        (
            "probe_queued_bark",
            script(&[float(2.0), call(12, 1), int(KREIA_BARK), call(13, 1)]),
        ),
        ("probe_bark", script(&[int(KREIA_BARK), pc(), call(14, 2)])),
        ("probe_feedback", script(&[int(IMMUNE), pc(), call(16, 2)])),
        (
            "probe_tutorial",
            script(&[int(i32::from(KREIA_HINT)), call(17, 1)]),
        ),
        ("probe_jam", script(&[int(1), call(18, 1)])),
        ("probe_unjam", script(&[int(0), call(18, 1)])),
        (
            "probe_transit",
            script(&[
                int(1),
                call(19, 1),
                int(42466),
                int(38477),
                int(1),
                call(20, 3),
            ]),
        ),
        (
            "probe_appearance",
            script(&[int(KREIA_FINAL), pc(), call(21, 2)]),
        ),
        // The player takes the talker's head.
        ("probe_head", {
            let mut ops = talker().to_vec();
            ops.extend([pc(), call(23, 2)]);
            script(&ops)
        }),
        ("probe_overlay", script(&[int(123), pc(), call(24, 2)])),
        (
            "probe_close_door",
            script(&[int(0), text("gate"), call(26, 2), call(25, 1)]),
        ),
        ("probe_sound", {
            let mut ops = vec![float(1.0), float(2.0), float(3.0)];
            ops.extend(sound());
            ops.push(call(27, 2));
            let mut asm = Asm::default();
            for op in &ops {
                asm.op(op.clone());
            }
            token(
                &mut asm,
                8,
                &[
                    sound()[0].clone(),
                    sound()[1].clone(),
                    sound()[2].clone(),
                    call(28, 1),
                ],
                Some(2),
            );
            asm.op(Op::Retn);
            asm.build()
        }),
        ("probe_datapad", script(&[SELF, call(29, 1)])),
        ("probe_keep_stealth", script(&[int(1), call(30, 1)])),
        (
            "probe_talk",
            script(&[pc(), text("probe_dlg"), call(31, 2), Op::MovSp(-4)]),
        ),
    ];
    let dialogues = [(
        "probe_dlg".to_string(),
        crate::script::dialogue_probes::talking(2, ""),
    )]
    .into_iter()
    .collect();
    let mut tutorials = vec![false; 74];
    tutorials[usize::from(KREIA_HINT)] = true;
    let mut heads = vec![-1; 700];
    heads[1] = TALKER_HEAD;
    let templates = |wanted: ObjectKind| {
        (MADE.iter())
            .filter(|(kind, ..)| *kind == wanted)
            .map(|&(kind, _, template, _)| {
                let data = ObjectData {
                    kind,
                    ..ObjectData::unknown(template, [0.0; 3], 0.0)
                };
                (template.to_string(), std::sync::Arc::new(data))
            })
            .collect()
    };
    crate::probe::library(CATALOG, scripts)
        .with_creatures(templates(ObjectKind::Creature))
        .with_placeables(templates(ObjectKind::Placeable))
        .with_dialogues(dialogues, Default::default())
        .with_presentation(Presentation {
            tutorials,
            feedback: FEEDBACK.to_vec(),
            heads,
            locked: Vec::new(),
        })
}

/// The proving ground with a panel, a creature that talks and a sound
/// object added, and the probes' library; its player stealthy (ranks and
/// a stealth unit), at the panel.
fn world() -> Result<(SimWorld, Level), String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let at = |x, y| crate::determinism::ground_point(x, y, 0.0);
    let thing = |kind, tag: &str, place| ObjectData {
        kind,
        tag: tag.into(),
        useable: true,
        ..ObjectData::unknown(tag, place, 0.0)
    };
    data.placements.extend(
        [
            thing(ObjectKind::Placeable, "panel", at(-1.2, -1.0)),
            ObjectData {
                body: Some(crate::module::Body {
                    appearance: 1,
                    size: 3,
                    movement: 0,
                    walk_mps: 1.0,
                    run_mps: 3.0,
                    head_arc_h: 0.0,
                    bag: 0,
                    destroy_ms: 0,
                    fade_ms: None,
                    bulk: None,
                }),
                scripts: vec![("ScriptDialogue".into(), "probe_numbers".into())],
                ..thing(ObjectKind::Creature, TALKER, at(-1.6, 1.0))
            },
            ObjectData {
                pitch_variation: PITCH,
                ..thing(ObjectKind::Sound, SOUND, at(-3.0, 0.0))
            },
        ]
        .map(Placement::Own),
    );
    let level = ground.with_module(data).with_scripts(library());
    let mut sheet = crate::combat::Sheet::dev_soldier();
    sheet.flags |= crate::combat::sheet::flags::STEALTH_UNIT;
    sheet.skills[crate::combat::sheet::skills::STEALTH] = 4;
    let world = SimWorld::new(
        crate::WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet,
            guests: crate::Guests::Avatars,
        },
        level.clone(),
    )
    .map_err(|error| error.to_string())?;
    let mut world = world;
    stand(&mut world, [-1.2, 0.0]);
    Ok((world, level))
}

/// Seat 0's player put at `[x, y]` on the ground's own axes.
fn stand(world: &mut SimWorld, [x, y]: [f32; 2]) {
    let at = crate::determinism::ground_point(x, y, 0.0);
    let mut players = world.world.query::<(&Avatar, &mut super::Player)>();
    for (_, mut player) in players.iter_mut(&mut world.world) {
        player.0.origin[0] = at[0] / collision::UNIT;
        player.0.origin[1] = at[1] / collision::UNIT;
    }
}

/// A step with seat 0's `actions`: the snapshot and the notices.
fn step_with(world: &mut SimWorld, actions: &[Action]) -> (Snapshot, Vec<Notice>) {
    let mut input = TickInput::default();
    input.insert(Seat(0), crate::input::Command::default());
    for action in actions {
        input.act(Seat(0), action.clone());
    }
    let tick = world.tick() + 1;
    let snapshot = crate::step(world, tick, &input, MSEC, StepReason::Authority);
    let notices = world
        .take_notices()
        .into_iter()
        .map(|(_, notice)| notice)
        .collect();
    (snapshot, notices)
}

fn step(world: &mut SimWorld) -> (Snapshot, Vec<Notice>) {
    step_with(world, &[])
}

/// `script` run for `caller` in the next step: that step's snapshot and
/// notices.
fn run_for(world: &mut SimWorld, script: &str, caller: ObjectId) -> (Snapshot, Vec<Notice>) {
    let mut state = world.script_state().clone();
    state.pending.push_back(Pending::new(script, caller));
    world.set_script_state(state);
    step(world)
}

fn run(world: &mut SimWorld, script: &str) -> (Snapshot, Vec<Notice>) {
    run_for(world, script, crate::script::MODULE)
}

fn tokens(snapshot: &Snapshot, numbers: std::ops::RangeInclusive<i32>) -> Vec<String> {
    numbers
        .map(|n| {
            let told = snapshot.talk.tokens.get(&n);
            told.map_or_else(|| "(unset)".into(), |t| t.trim().to_string())
        })
        .collect()
}

/// The player's entity.
fn player(snapshot: &Snapshot) -> Option<&crate::EntityState> {
    snapshot.body(Seat(0))
}

/// The talker's entity.
fn talker_of(snapshot: &Snapshot) -> Option<&crate::EntityState> {
    (snapshot.entities.iter())
        .find(|e| matches!(e.kind, crate::Kind::Object(ObjectKind::Creature, _)))
}

/// The movies `notices` show: resref, skippable, run.
fn movies(notices: &[Notice]) -> Vec<(String, bool, u16)> {
    notices
        .iter()
        .filter_map(|notice| match notice {
            Notice::Show(screen @ Screen::Movie { skippable, run, .. }) => {
                Some((screen.movie_name()?, *skippable, *run))
            }
            _ => None,
        })
        .collect()
}

/// The state round-tripped through a save's encoding.
fn saved(state: &crate::script::State) -> Result<crate::script::State, String> {
    let mut out = crate::wire::Writer::default();
    state.encode(&mut out);
    let mut input = crate::wire::Reader::new("state", &out.0);
    crate::script::State::decode(&mut input).map_err(|error| error.to_string())
}

pub fn probes() -> Checks {
    vec![
        ("time_and_angles", numbers_check()),
        ("movie_queue", queue_check()),
        ("movie_queue_kept", kept_queue_check()),
        ("game_complete", ending_check()),
        ("no_clicks", no_clicks_check()),
        ("queued_bark", queued_bark_check()),
        ("barks_in_conversation", conversation_barks_check()),
        ("conversation_ends_stealth", stealth_check(false)),
        ("keep_stealth_in_dialog", stealth_check(true)),
        ("feedback_text", feedback_check()),
        ("tutorial_window", tutorial_check()),
        ("map_and_transit", map_check()),
        ("unescapable_rebuilt", unescapable_rebuilt_check()),
        ("bodies", bodies_check()),
        ("appearance_refused_disguised", disguised_check()),
        ("door_sound_datapad", objects_check()),
        ("enable_rendering", enable_rendering_check()),
        ("enable_rendering_as_made", made_hidden_check()),
        ("will_not_render_starts_hidden", will_not_render_check()),
        ("invisible_sneak_attack", invisible_sneak_attack_check()),
        ("enable_rendering_then_appearance", render_then_look_check()),
        ("pc_heartbeat_applies_feat_bonus", pc_heartbeat_check()),
    ]
}

fn numbers_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let (after, _) = run(&mut world, "probe_numbers");
    let mut seen = tokens(&after, 1..=7);
    // cos 90° comes out a hair either side of 0.
    if seen[3] == "-0.00" {
        seen[3] = "0.00".into();
    }
    let want = ["30.0", "120.0", "30.0", "0.00", "1.00", "1", "0"];
    let angles = tokens(&after, 9..=13);
    let want_angles = ["90.00", "180.00", "270.00", "0.00", "135.00"];
    check(
        seen == want && angles == want_angles,
        format!(
            "rounds, hours, turns, x, y, difficulty, playing: {seen:?}; VectorToAngle: {angles:?}"
        ),
    )
}

fn queue_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let (_, queued) = run(&mut world, "probe_queue");
    let held = world.script_state().movies.len();
    let (_, played) = run(&mut world, "probe_play");
    let shown = movies(&played);
    let run = shown.first().map_or(0, |(_, _, run)| *run);
    let want = vec![
        ("telmov02".to_string(), true, run),
        ("hypmov01".to_string(), false, run),
    ];
    check(
        movies(&queued).is_empty()
            && held == 2
            && run != 0
            && shown == want
            && world.script_state().movies.is_empty(),
        format!("held {held} till played; played {shown:?}"),
    )
}

/// Queued in one module, played in the next.
fn kept_queue_check() -> Result<String, String> {
    let (mut world, level) = world()?;
    step(&mut world);
    run(&mut world, "probe_queue");
    let mut elsewhere = (**level.module().ok_or("no module")?).clone();
    elsewhere.name = "elsewhere".into();
    let other = level.clone().with_module(elsewhere);
    world
        .install(other, None)
        .map_err(|error| error.to_string())?;
    step(&mut world);
    let (_, played) = run(&mut world, "probe_play");
    let shown: Vec<String> = movies(&played).into_iter().map(|(name, ..)| name).collect();
    check(
        shown == ["telmov02", "hypmov01"],
        format!("played in the next module: {shown:?}"),
    )
}

fn ending_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    run(&mut world, "probe_ending");
    let count = world
        .script_state()
        .numbers
        .get("GBL_GAME_COMPLETE")
        .copied();
    check(count == Some(1), format!("GBL_GAME_COMPLETE {count:?}"))
}

/// What a Use of `object` came to, `ms` after `NoClicksFor(1.0)`.
fn no_clicks_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let (called, _) = run(&mut world, "probe_no_clicks");
    let mut now = called.time_ms;
    let mut outcomes = Vec::new();
    for (after_ms, object, verb) in [
        (500, PANEL, Verb::Use),
        (500, TALKER_INDEX, Verb::Talk),
        (500, GATE, Verb::Open),
        (1100, PANEL, Verb::Use),
    ] {
        while now + u64::from(MSEC) < called.time_ms + after_ms {
            now = step(&mut world).0.time_ms;
        }
        now = step_with(&mut world, &[Action::Use { object, verb }])
            .0
            .time_ms;
        outcomes.push(!world.uses_heard().is_empty());
    }
    check(
        outcomes == [false, false, true, true],
        format!("panel, talk at 0.5 s, door at 0.5 s, panel at 1.1 s: {outcomes:?}"),
    )
}

/// Kreia's bark waits for her wait: none at once, one after 2 s.
fn queued_bark_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let pc = player(&step(&mut world).0)
        .map(|e| ObjectId(e.id.0))
        .ok_or("no player")?;
    run_for(&mut world, "probe_queued_bark", pc);
    let barked = |world: &SimWorld| !world.script_state().talk.barks.is_empty();
    let at_once = barked(&world);
    for _ in 0..(2100 / MSEC) {
        step(&mut world);
    }
    let later = barked(&world);
    check(
        !at_once && later,
        format!("at once {at_once}, after 2 s {later}"),
    )
}

/// Neither bark while a conversation holds the world.
fn conversation_barks_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let pc = player(&step(&mut world).0)
        .map(|e| ObjectId(e.id.0))
        .ok_or("no player")?;
    let mut state = world.script_state().clone();
    state
        .talk
        .conversations
        .push(crate::script::dialogue::Conversation {
            party: true,
            ..Default::default()
        });
    state
        .pending
        .push_back(Pending::new("probe_bark", crate::script::MODULE));
    state
        .pending
        .push_back(Pending::new("probe_queued_bark", pc));
    world.set_script_state(state);
    let mut barks = 0;
    for _ in 0..(2100 / MSEC) {
        step(&mut world);
        barks += world.script_state().talk.barks.len();
    }
    check(barks == 0, format!("barks seen {barks}"))
}

/// A stealthy player talked to: out of stealth, unless kept.
fn stealth_check(keep: bool) -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let mut bodies = world.world.query::<(&Avatar, &mut Fighting)>();
    for (_, mut fighting) in bodies.iter_mut(&mut world.world) {
        fighting.0.covert.stealth = true;
    }
    if keep {
        run(&mut world, "probe_keep_stealth");
    }
    // The talker starts a conversation with the player.
    let (before, _) = step(&mut world);
    let talker = talker_of(&before)
        .map(|e| ObjectId(e.id.0))
        .ok_or("no talker")?;
    run_for(&mut world, "probe_talk", talker);
    let (after, _) = step(&mut world);
    let talking = !world.script_state().talk.conversations.is_empty();
    let stealth = player(&after)
        .and_then(|e| e.fighter)
        .is_some_and(|f| f.covert.stealth);
    check(
        talking && stealth == keep,
        format!("talking {talking}, still in stealth {stealth}"),
    )
}

fn feedback_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let (after, _) = run(&mut world, "probe_feedback");
    let pc = player(&after).map(|e| e.id.0);
    let seen: Vec<(u32, u32)> = (after.progress.feedback.iter())
        .map(|f| (f.over, f.strref))
        .collect();
    // Gone once its five seconds are up.
    for _ in 0..(5100 / MSEC) {
        step(&mut world);
    }
    let (later, _) = step(&mut world);
    check(
        pc.is_some_and(|pc| seen == [(pc, FEEDBACK[1])]) && later.progress.feedback.is_empty(),
        format!(
            "over the player {seen:?}; after 5 s {:?}",
            later.progress.feedback
        ),
    )
}

fn tutorial_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    // In a conversation: nothing, the row not marked.
    let mut state = world.script_state().clone();
    state
        .talk
        .conversations
        .push(crate::script::dialogue::Conversation {
            party: true,
            ..Default::default()
        });
    world.set_script_state(state);
    let (_, talking) = run(&mut world, "probe_tutorial");
    let marked_talking = world.script_state().party.tutorials.shown(KREIA_HINT);
    let mut state = world.script_state().clone();
    state.talk.conversations.clear();
    world.set_script_state(state);
    let (_, first) = run(&mut world, "probe_tutorial");
    let (_, second) = run(&mut world, "probe_tutorial");
    let windows = |notices: &[Notice]| {
        let shown = |notice: &&Notice| matches!(notice, Notice::Show(Screen::Tutorial { .. }));
        notices.iter().filter(shown).count()
    };
    let kept = saved(world.script_state())?
        .party
        .tutorials
        .shown(KREIA_HINT);
    let told = [windows(&talking), windows(&first), windows(&second)];
    check(
        told == [0, 1, 0] && !marked_talking && kept,
        format!(
            "windows in talk, first, second {told:?}; marked in talk {marked_talking}; kept in a save {kept}"
        ),
    )
}

fn map_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let (jammed, _) = run(&mut world, "probe_jam");
    let kept = saved(world.script_state())?.party.no_map;
    let (transit, _) = run(&mut world, "probe_transit");
    let (freed, _) = run(&mut world, "probe_unjam");
    let screens = transit.screens;
    let want = crate::snapshot::Transit {
        show: true,
        label: 38477,
        query: 42466,
        disabled: true,
        // The area's transit disabled refuses the return to the Ebon Hawk.
        refused: crate::snapshot::transit::BARRED,
    };
    check(
        jammed.screens.map_disabled
            && kept
            && screens.transit == want
            && !freed.screens.map_disabled,
        format!(
            "jammed {}, kept {kept}, transit {:?}, freed {}",
            jammed.screens.map_disabled, screens.transit, !freed.screens.map_disabled
        ),
    )
}

/// A world made from a snapshot alone, as a guest's is, in an area made
/// unescapable snapshots as the world it came from: the return to the Ebon
/// Hawk refused as barred in both, so a guest installs the next module as
/// the host does (`end_m01aa`'s ARE makes it unescapable).
fn unescapable_rebuilt_check() -> Result<String, String> {
    let (mut world, level) = world()?;
    let module = level.module().ok_or("the ground has no module")?;
    let mut state = world.script_state().clone();
    state.unescapable.insert(crate::script::key(&module.name));
    world.set_script_state(state);
    let (host, _) = step(&mut world);
    let rebuilt = SimWorld::from_snapshot(&host, level.clone())
        .map_err(|error| error.to_string())?
        .snapshot();
    let (here, there) = (
        host.screens.transit.refused,
        rebuilt.screens.transit.refused,
    );
    check(
        here == crate::snapshot::transit::BARRED && rebuilt.hash() == host.hash(),
        format!(
            "refused here {here}, rebuilt {there}; same hash {}",
            rebuilt.hash() == host.hash()
        ),
    )
}

fn bodies_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    // The player takes the talker's head (its appearance's), then its new
    // appearance, the head kept.
    let (headed, _) = run(&mut world, "probe_head");
    let headed_look = player(&headed).and_then(|e| e.fighter).map(|f| f.look);
    let (changed, _) = run(&mut world, "probe_appearance");
    let look = player(&changed).and_then(|e| e.fighter).map(|f| f.look);
    let (overlaid, _) = run(&mut world, "probe_overlay");
    let acting = player(&overlaid)
        .and_then(|e| e.fighter)
        .and_then(|f| f.acting)
        .map(|a| a.animation);
    // Kept in the snapshot a save holds.
    let reloaded = Snapshot::decode(&overlaid.encode()).map_err(|error| error.to_string())?;
    let kept = player(&reloaded).and_then(|e| e.fighter).map(|f| f.look);
    let changed_to = Some(KREIA_FINAL as u16);
    check(
        look.is_some_and(|look| {
            look.appearance == changed_to && look.head == Some(TALKER_HEAD as u8)
        }) && headed_look.is_some_and(|look| look.head == Some(TALKER_HEAD as u8))
            && acting == Some(123)
            && kept.is_some_and(|look| look.appearance == changed_to),
        format!(
            "headed {headed_look:?}, changed {look:?}, acting {acting:?}, after a save {kept:?}"
        ),
    )
}

/// A player in a disguise keeps its appearance.
fn disguised_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let mut bodies = world.world.query::<(&Avatar, &mut super::PlayerSheet)>();
    for (_, mut sheet) in bodies.iter_mut(&mut world.world) {
        sheet.0.gear.disguise = Some(28);
    }
    let (after, _) = run(&mut world, "probe_appearance");
    let look = player(&after).and_then(|e| e.fighter).map(|f| f.look);
    check(
        look.is_some_and(|look| look.appearance.is_none()),
        format!("disguised: {look:?}"),
    )
}

fn objects_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    // The gate open, then shut by the hack.
    let mut objects = world.world.query::<&mut Object>();
    for mut object in objects.iter_mut(&mut world.world) {
        if object.index == GATE {
            object.state.state = 1;
        }
    }
    run(&mut world, "probe_close_door");
    let (after, _) = step(&mut world);
    let gate = (after.entities.iter())
        .find(|e| matches!(e.kind, crate::Kind::Object(ObjectKind::Door, GATE)))
        .and_then(|e| e.object)
        .map(|o| o.state);
    run(&mut world, "probe_sound");
    let (moved, _) = step(&mut world);
    let sound = (moved.entities.iter())
        .find(|e| matches!(e.kind, crate::Kind::Object(ObjectKind::Sound, _)))
        .map(|e| e.position);
    let pitch = tokens(&moved, 8..=8);
    // A datapad item read.
    let id = crate::inventory::FIRST_ITEM + 900;
    let mut state = world.script_state().clone();
    state.items.insert(
        id,
        crate::inventory::Item {
            template: "qu_fakewill".into(),
            holder: crate::inventory::PARTY,
            slot: None,
            stack: 1,
            charges: 0,
            droppable: true,
            plot: true,
            identified: true,
            infinite: false,
            non_equippable: false,
            upgrades: 0,
            fitted: Vec::new(),
        },
    );
    world.set_script_state(state);
    let (_, read) = run_for(&mut world, "probe_datapad", ObjectId(id));
    let shown = read.iter().any(|notice| {
        matches!(notice, Notice::Show(Screen::Datapad { template }) if template == "qu_fakewill")
    });
    let marked = world
        .script_state()
        .locals
        .get(&(crate::LocalOwnerKey::Entity(id), 0, 94))
        == Some(&1);
    check(
        gate == Some(0) && sound == Some([1.0, 2.0, 3.0]) && pitch == ["0.25"] && shown && marked,
        format!(
            "gate {gate:?}, sound at {sound:?}, pitch {pitch:?}, datapad shown {shown} and read {marked}"
        ),
    )
}

/// The entity of the object of `kind` at placement `index` in `snapshot`.
fn object_at(snapshot: &Snapshot, kind: ObjectKind, index: u32) -> Option<&crate::EntityState> {
    (snapshot.entities.iter())
        .find(|e| matches!(e.kind, crate::Kind::Object(of, at) if of == kind && at == index))
}

/// Whether a script hid the object of `kind` at placement `index`: a
/// creature keeps the flag on its fighter, a door or a placeable on its
/// object state. `None` when the object is not there.
fn hidden_in(snapshot: &Snapshot, kind: ObjectKind, index: u32) -> Option<bool> {
    let entity = object_at(snapshot, kind, index)?;
    Some(match entity.fighter {
        Some(fighter) => fighter.hidden,
        None => entity.object.is_some_and(|object| object.hidden),
    })
}

/// Whether the player can target the object of `kind` at placement `index`.
fn targetable(level: &Level, snapshot: &Snapshot, kind: ObjectKind, index: u32) -> bool {
    let pc = player(snapshot).map(|e| e.id);
    (crate::target::candidates(level, snapshot, pc).iter())
        .any(|candidate| candidate.kind == kind && candidate.index == index)
}

/// `EnableRendering` hides the talker and the panel from view and from
/// targeting, a snapshot keeps that, and `EnableRendering(TRUE)` shows them
/// again.
fn enable_rendering_check() -> Result<String, String> {
    const RENDERED: [(ObjectKind, u32); 2] = [
        (ObjectKind::Creature, TALKER_INDEX),
        (ObjectKind::Placeable, PANEL),
    ];
    let (mut world, level) = world()?;
    let seen = |snapshot: &Snapshot| {
        RENDERED.map(|(kind, index)| {
            (
                hidden_in(snapshot, kind, index),
                targetable(&level, snapshot, kind, index),
            )
        })
    };
    let before = seen(&step(&mut world).0);
    run(&mut world, "probe_hide_talker");
    let (hidden, _) = run(&mut world, "probe_hide_panel");
    let gaps = world.script_report().gaps.clone();
    let during = seen(&hidden);
    let decoded = seen(&Snapshot::decode(&hidden.encode()).map_err(|error| error.to_string())?);
    run(&mut world, "probe_show_talker");
    let after = seen(&run(&mut world, "probe_show_panel").0);
    let (drawn, gone) = ([(Some(false), true); 2], [(Some(true), false); 2]);
    check(
        before == drawn
            && during == gone
            && decoded == gone
            && after == drawn
            && !gaps.contains_key("EnableRendering (off)"),
        format!(
            "(hidden, targetable) of the talker and the panel: before {before:?}, hidden {during:?}, decoded {decoded:?}, shown {after:?}, gaps {gaps:?}"
        ),
    )
}

/// A creature and a placeable that a script makes and hides in one run
/// start hidden. Both are put in the world after the step's changes.
fn made_hidden_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    run(&mut world, "probe_make_hidden");
    let (after, _) = step(&mut world);
    let placed = [TALKER_INDEX, PANEL];
    let made = MADE.map(|(kind, _, template, _)| {
        let index = (after.entities.iter()).find_map(|entity| match entity.kind {
            crate::Kind::Object(of, at) if of == kind && !placed.contains(&at) => Some(at),
            _ => None,
        });
        (template, index.and_then(|at| hidden_in(&after, kind, at)))
    });
    check(
        made.iter().all(|(_, hidden)| *hidden == Some(true)),
        format!("hidden as made: {made:?}"),
    )
}

/// A creature whose template sets `WillNotRender` starts hidden and
/// untargetable, both when placed in the module and when spawned via
/// `CreateObject`, and `EnableRendering(TRUE)` reveals it.
fn will_not_render_check() -> Result<String, String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let at = |x, y| crate::determinism::ground_point(x, y, 0.0);
    let mut placed_assassin = ObjectData::unknown("placed_ass", at(3.0, 0.0), 0.0);
    placed_assassin.tag = "placed_ass".into();
    placed_assassin.will_not_render = true;
    data.placements.push(Placement::Own(placed_assassin));

    let mut made_tpl = ObjectData::unknown("made_ass", [0.0; 3], 0.0);
    made_tpl.tag = "made_ass".into();
    made_tpl.will_not_render = true;

    let cat = r#"
int OBJECT_TYPE_CREATURE = 1;
object GetObjectByTag(string sTag, int nNth=0);
location Location(vector vPosition, float fOrientation);
vector Vector(float x=0.0f, float y=0.0f, float z=0.0f);
object CreateObject(int nObjectType, string sTemplate, location lLocation, int bUseAppearAnimation=0);
void EnableRendering(object oObject, int bEnable=1);
"#;
    let spawn = {
        let mut asm = Asm::default();
        asm.op(int(0));
        asm.op(float(0.0));
        asm.op(float(0.0))
            .op(float(2.0))
            .op(float(3.0))
            .op(call(2, 3));
        asm.op(call(1, 2));
        asm.op(text("made_ass"));
        asm.op(int(1));
        asm.op(call(3, 4)).op(Op::MovSp(-4)).op(Op::Retn);
        asm.build()
    };
    let reveal = {
        let mut asm = Asm::default();
        asm.op(int(1));
        asm.op(int(0)).op(text("placed_ass")).op(call(0, 2));
        asm.op(call(4, 2));
        asm.op(int(1));
        asm.op(int(0)).op(text("made_ass")).op(call(0, 2));
        asm.op(call(4, 2)).op(Op::Retn);
        asm.build()
    };
    let lib = crate::probe::library(cat, vec![("spawn_ass", spawn), ("reveal_ass", reveal)])
        .with_creatures(std::collections::BTreeMap::from([(
            "made_ass".to_string(),
            std::sync::Arc::new(made_tpl),
        )]));
    let level = ground.with_module(data).with_scripts(lib);
    let mut world = SimWorld::new(
        crate::WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet: crate::combat::Sheet::dev_soldier(),
            guests: crate::Guests::Avatars,
        },
        level.clone(),
    )
    .map_err(|error| error.to_string())?;
    let (s0, _) = step(&mut world);
    let placed_idx = s0
        .entities
        .iter()
        .find_map(|e| match e.kind {
            crate::Kind::Object(ObjectKind::Creature, idx) => Some(idx),
            _ => None,
        })
        .ok_or("no placed assassin")?;
    let placed_start = (
        hidden_in(&s0, ObjectKind::Creature, placed_idx),
        targetable(&level, &s0, ObjectKind::Creature, placed_idx),
    );
    run(&mut world, "spawn_ass");
    let (s1, _) = step(&mut world);
    let made_idx = s1
        .entities
        .iter()
        .find_map(|e| match e.kind {
            crate::Kind::Object(ObjectKind::Creature, idx) if idx != placed_idx => Some(idx),
            _ => None,
        })
        .ok_or("no made assassin")?;
    let made_start = (
        hidden_in(&s1, ObjectKind::Creature, made_idx),
        targetable(&level, &s1, ObjectKind::Creature, made_idx),
    );
    let (s2, _) = run(&mut world, "reveal_ass");
    let placed_after = (
        hidden_in(&s2, ObjectKind::Creature, placed_idx),
        targetable(&level, &s2, ObjectKind::Creature, placed_idx),
    );
    let made_after = (
        hidden_in(&s2, ObjectKind::Creature, made_idx),
        targetable(&level, &s2, ObjectKind::Creature, made_idx),
    );
    check(
        placed_start == (Some(true), false)
            && made_start == (Some(true), false)
            && placed_after == (Some(false), true)
            && made_after == (Some(false), true),
        format!("placed {placed_start:?}->{placed_after:?}, made {made_start:?}->{made_after:?}"),
    )
}

/// An invisible attacker is untargetable by a player without True Seeing. A
/// neutral creature under the same invisibility stays targetable, so the
/// player can still talk to it. Under a normal invisibility
/// (`INVISIBILITY_TYPE_NORMAL`), the attacker's opening hit is a sneak attack,
/// even against a player-controlled character, and the attack ends the
/// invisibility. Under an improved invisibility (`INVISIBILITY_TYPE_IMPROVED`),
/// the attack does not end the invisibility, and the hit is not a sneak
/// attack.
fn invisible_sneak_attack_check() -> Result<String, String> {
    use crate::combat::effects::INVISIBLE_NORMAL;
    /// KOTOR's `INVISIBILITY_TYPE_IMPROVED`.
    const INVISIBLE_IMPROVED: i16 = 4;
    // Bare hands (1d4 at Strength 10) deal 1 to 4 HP, at most 800
    // hundredths even on a critical hit. The 10d6 of Sneak Attack add 10 to
    // 60 HP (1000 to 6000 hundredths), so a sneak attack takes at least 1100.
    const SNEAK_AT_LEAST: i32 = 1100;
    let normal = invisible_ambush(INVISIBLE_NORMAL)?;
    let improved = invisible_ambush(INVISIBLE_IMPROVED)?;
    let each_hid_and_hit = [normal, improved]
        .iter()
        .all(|seen| seen.untargetable && seen.bystander_targetable && seen.hit_drop > 0);
    check(
        each_hid_and_hit
            && !normal.invisible_after
            && normal.targetable_after
            && normal.hit_drop >= SNEAK_AT_LEAST
            && improved.invisible_after
            && !improved.targetable_after
            && improved.hit_drop < SNEAK_AT_LEAST,
        format!("normal {normal:?}, improved {improved:?}"),
    )
}

/// What `invisible_ambush` saw.
#[derive(Debug, Clone, Copy)]
struct Ambush {
    /// The player could not target the invisible attacker.
    untargetable: bool,
    /// The player could target the invisible neutral bystander.
    bystander_targetable: bool,
    /// The HP (hundredths) the attacker's first hit took from the player.
    hit_drop: i32,
    /// The attacker was still invisible after its first hit.
    invisible_after: bool,
    /// The player could target the attacker after its first hit.
    targetable_after: bool,
}

/// A hostile attacker with the Sneak Attack feats and a neutral bystander
/// both get an invisibility of type `kind`. Then the attacker attacks the
/// player once.
fn invisible_ambush(kind: i16) -> Result<Ambush, String> {
    use crate::combat::Sheet;
    use crate::combat::sheet::{factions, feats};

    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let at = |x, y| crate::determinism::ground_point(x, y, 0.0);
    let mut assassin = Sheet::dev_soldier();
    assassin.faction = factions::HOSTILE_1;
    assassin.bab = 20;
    assassin.abilities = [10, 14, 14, 10, 10, 10];
    assassin.feats = feats::SNEAK_ATTACK
        .iter()
        .fold(assassin.feats, |all, &row| all.with(row));
    assassin.weapons = [None; 2];
    let mut placed = ObjectData::creature("ambusher", "ambusher", at(-2.0, 0.0), assassin);
    placed.senses = Some(crate::module::Senses {
        sight: 20.0,
        hearing: 10.0,
    });
    let mut onlooker = Sheet::commoner();
    onlooker.faction = factions::NEUTRAL;
    let bystander = ObjectData::creature("bystander", "bystander", at(-3.2, 3.0), onlooker);
    data.entry.position = at(-3.2, 0.0);
    data.placements.push(Placement::Own(placed));
    data.placements.push(Placement::Own(bystander));
    data.repute = crate::module::Repute::at_war([factions::HOSTILE_1, factions::PLAYER]);

    let cat = r#"
int INVISIBILITY_TYPE_NORMAL = 1;
int INVISIBILITY_TYPE_IMPROVED = 4;
object GetObjectByTag(string sTag, int nNth=0);
effect EffectInvisibility(int nInvisibilityType);
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration=0.0f);
object GetFirstPC();
void ActionAttack(object oAttackee, int bPassive=0);
"#;
    let cloak = {
        let mut asm = Asm::default();
        for tag in ["ambusher", "bystander"] {
            asm.op(float(0.0));
            asm.op(int(0)).op(text(tag)).op(call(0, 2));
            asm.op(int(i32::from(kind))).op(call(1, 1));
            asm.op(int(2));
            asm.op(call(2, 4));
        }
        asm.op(Op::Retn);
        asm.build()
    };
    let attack = {
        let mut asm = Asm::default();
        asm.op(int(0));
        asm.op(call(3, 0));
        asm.op(call(4, 2)).op(Op::Retn);
        asm.build()
    };
    let lib = crate::probe::library(cat, vec![("cloak", cloak), ("attack", attack)]);
    let level = ground.with_module(data).with_scripts(lib);
    let mut pc_sheet = Sheet::dev_soldier();
    pc_sheet.faction = factions::PLAYER;
    pc_sheet.max_hp = 500;
    pc_sheet.defence = 0;
    pc_sheet.abilities = [10, 10, 10, 10, 10, 10];
    let mut world = SimWorld::new(
        crate::WorldConfig {
            seed: 7,
            seats: 1,
            wanderers: 0,
            spawn: at(-3.2, 0.0),
            yaw: 0.0,
            sheet: pc_sheet,
            guests: crate::Guests::Avatars,
        },
        level.clone(),
    )
    .map_err(|error| error.to_string())?;
    step(&mut world);
    run(&mut world, "cloak");
    let (cloaked, _) = step(&mut world);
    // The ambusher was placed first, so its placement index is the lower.
    let mut creatures: Vec<(crate::SimId, u32)> = (cloaked.entities.iter())
        .filter_map(|e| match e.kind {
            crate::Kind::Object(ObjectKind::Creature, idx) => Some((e.id, idx)),
            _ => None,
        })
        .collect();
    creatures.sort_by_key(|&(_, idx)| idx);
    let [(ambusher_id, idx), (_, bystander_idx)] = creatures[..] else {
        return Err(format!("expected two creatures, found {creatures:?}"));
    };
    let untargetable = !targetable(&level, &cloaked, ObjectKind::Creature, idx);
    let bystander_targetable = targetable(&level, &cloaked, ObjectKind::Creature, bystander_idx);
    let pc_before = player(&cloaked).and_then(|e| e.fighter).map_or(0, |f| f.hp);
    run_for(&mut world, "attack", ObjectId(ambusher_id.0));
    let mut snap = cloaked;
    let mut hit_drop = 0i32;
    for _ in 0..400 {
        snap = step(&mut world).0;
        let hp = player(&snap).and_then(|e| e.fighter).map_or(0, |f| f.hp);
        if hp < pc_before {
            hit_drop = pc_before - hp;
            break;
        }
    }
    let invisible_after = object_at(&snap, ObjectKind::Creature, idx)
        .and_then(|e| e.fighter)
        .is_some_and(|f| f.effects.invisible(snap.time_ms).0);
    Ok(Ambush {
        untargetable,
        bystander_targetable,
        hit_drop,
        invisible_after,
        targetable_after: targetable(&level, &snap, ObjectKind::Creature, idx),
    })
}

/// `ChangeObjectAppearance` in the run that called `EnableRendering` on the
/// same creature leaves the creature as `EnableRendering` left it.
fn render_then_look_check() -> Result<String, String> {
    let (mut world, _) = world()?;
    step(&mut world);
    let mut seen = Vec::new();
    for script in ["probe_hide_then_look", "probe_show_then_look"] {
        let (after, _) = run(&mut world, script);
        let talker = object_at(&after, ObjectKind::Creature, TALKER_INDEX).and_then(|e| e.fighter);
        seen.push(talker.map(|f| (f.hidden, f.look.appearance)));
    }
    let appearance = u16::try_from(KREIA_FINAL).ok();
    check(
        seen == [Some((true, appearance)), Some((false, appearance))],
        format!("(hidden, appearance) after hiding, then after showing: {seen:?}"),
    )
}

/// The player-controlled character runs `k_hen_heartbt01` on the heartbeat
/// clock so modded feat bonuses apply to the PC, while own-AI actions queued by
/// that heartbeat are ignored on driven party members.
fn pc_heartbeat_check() -> Result<String, String> {
    let hb_catalog = r#"
void SetCustomToken(int nCustomTokenNumber, string sTokenValue);
string IntToString(int nInteger);
int GetHasFeat(int nFeat, object oCreature=OBJECT_INVALID);
effect EffectAttackIncrease(int nBonus, int nModifierType=0, int nRacialType=28);
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration=0.0f);
void ActionAttack(object oAttackee, int bPassive=FALSE);
object GetObjectByTag(string sTag, int nNth=0);
"#;
    let hb = {
        let mut asm = Asm::default();
        // Set token 50 = IntToString(GetHasFeat(PROFICIENCY_BLASTER, SELF))
        let feat = i32::from(crate::combat::sheet::feats::PROFICIENCY_BLASTER);
        asm.op(SELF).op(int(feat)).op(call(2, 2));
        asm.op(call(1, 1)).op(int(50)).op(call(0, 2));
        // ApplyEffectToObject(1 /* TEMP */, EffectAttackIncrease(3, 0, 28), SELF, 2.0)
        asm.op(float(2.0));
        asm.op(SELF);
        asm.op(int(28)).op(int(0)).op(int(3)).op(call(3, 3));
        asm.op(int(1));
        asm.op(call(4, 4));
        // ActionAttack(GetObjectByTag("talker", 0), 0) — must be dropped on driven PC
        asm.op(int(0));
        asm.op(int(0)).op(text(TALKER)).op(call(6, 2));
        asm.op(call(5, 2));
        asm.op(Op::Retn);
        asm.build()
    };
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let at = |x, y| crate::determinism::ground_point(x, y, 0.0);
    data.placements.push(Placement::Own(ObjectData {
        body: Some(crate::module::Body {
            appearance: 1,
            size: 3,
            movement: 0,
            walk_mps: 1.0,
            run_mps: 3.0,
            head_arc_h: 0.0,
            bag: 0,
            destroy_ms: 0,
            fade_ms: None,
            bulk: None,
        }),
        ..ObjectData::unknown(TALKER, at(3.0, 0.0), 0.0)
    }));
    let lib = crate::probe::library(
        hb_catalog,
        vec![(crate::script::presentation::PC_HEARTBEAT, hb)],
    );
    let level = ground.with_module(data).with_scripts(lib);
    let mut world = SimWorld::new(
        crate::WorldConfig {
            seed: 1,
            seats: 1,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet: crate::combat::Sheet::dev_soldier(),
            guests: crate::Guests::Avatars,
        },
        level,
    )
    .map_err(|error| error.to_string())?;
    let mut snap = step(&mut world).0;
    for _ in 0..765 {
        snap = step(&mut world).0;
    }
    let pc_ent = player(&snap).ok_or("no player")?;
    let talker_ent = talker_of(&snap).ok_or("no talker")?;
    let tok = tokens(&snap, 50..=50);
    let pc_bonus = pc_ent.fighter.map_or(0, |f| {
        f.effects
            .sum(crate::combat::effects::Modifies::Attack, snap.time_ms)
    });
    let talker_bonus = talker_ent.fighter.map_or(0, |f| {
        f.effects
            .sum(crate::combat::effects::Modifies::Attack, snap.time_ms)
    });
    let pc_queued = world
        .script_state()
        .actions
        .get(&pc_ent.id.0)
        .is_some_and(|q| !q.is_empty());
    let gaps = world.script_report().gaps.clone();
    check(
        tok == ["1"] && pc_bonus == 3 && talker_bonus == 0 && !pc_queued && gaps.is_empty(),
        format!(
            "token {tok:?}, pc_bonus {pc_bonus}, talker_bonus {talker_bonus}, pc_queued {pc_queued}, gaps {gaps:?}"
        ),
    )
}
