//! The steps a story takes, as its story file writes them. A step is one
//! entry of `STEPS`: the form that reads and writes it, and what it does to
//! a staged screen. What only the game knows, such as a stand-in lobby, the
//! step asks of the stage's `Source`.

use super::stage::{Banner, Lobby, Source, Stage};
use crate::input::UiInput;
use crate::vm::ViewModel;

/// One step of a story, as a story file and `kjk gui screen --step` write
/// it: one of `STEPS`, and the words that fill its form's places. A step is
/// read when its story file is, so a story file with a step that does not
/// read fails with no game data.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// Its entry in `STEPS`.
    form: usize,
    /// What fills each place and each choice of the form, in turn.
    words: Vec<String>,
}

/// What a step sets in the view model before the screen opens.
type Before = fn(&Step, &mut dyn Source, &mut ViewModel) -> Result<(), String>;

/// A kind of step: its form, and what it does.
pub struct Form {
    /// As a story file writes it. A word in capitals is a place the step
    /// fills (`place_reads`), and `a|b` is one of the words between the
    /// bars.
    pub form: &'static str,
    /// What the step does to the staged screen, and the input it feeds the
    /// stack on a frame of its own, if any.
    take: fn(&Step, &mut Stage<'_>) -> Result<Option<UiInput>, String>,
    /// What it sets in the view model before the screen opens, if
    /// anything.
    before: Option<Before>,
}

impl Form {
    const fn new(
        form: &'static str,
        take: fn(&Step, &mut Stage<'_>) -> Result<Option<UiInput>, String>,
    ) -> Form {
        Form {
            form,
            take,
            before: None,
        }
    }
}

/// Whether `word` fills the place `place` of a form. `N` and `CLASS` are
/// whole numbers, `X`, `Y` and `NOTCHES` numbers, `SECONDS` a number not
/// below 0, `TEXT` any words or none, and any other place some words.
fn place_reads(place: &str, word: &str) -> bool {
    match place {
        "N" | "CLASS" => word.parse::<usize>().is_ok(),
        "X" | "Y" | "NOTCHES" => word.parse::<f32>().is_ok(),
        "SECONDS" => word.parse::<f32>().is_ok_and(|seconds| seconds >= 0.0),
        "TEXT" => true,
        _ => !word.is_empty(),
    }
}

fn is_place(token: &str) -> bool {
    token.chars().all(|ch| ch.is_ascii_uppercase())
}

/// The blaster families by the names a `reticle` step gives them.
const FAMILIES: [(&str, crate::screens::hud::Family); 6] = {
    use crate::screens::hud::Family::*;
    [
        ("cross", Cross),
        ("prongs", Prongs),
        ("brackets", Brackets),
        ("lines", Lines),
        ("ring", Ring),
        ("dashes", Dashes),
    ]
};

/// The hit marks by the names a `hit` step gives them.
const HITS: [(&str, crate::screens::hud::HitMark); 5] = {
    use crate::screens::hud::HitMark::*;
    [
        ("turned", Turned),
        ("hit", Hit),
        ("strong", Strong),
        ("kill", Kill { strong: false }),
        ("strong-kill", Kill { strong: true }),
    ]
};

/// The screen moves of the step `key`, by their names.
pub const MOVES: [(&str, crate::input::Key); 16] = {
    use crate::input::Key::*;
    [
        ("Up", Up),
        ("Down", Down),
        ("Left", Left),
        ("Right", Right),
        ("Activate", Activate),
        ("Back", Back),
        ("Primary", Primary),
        ("Second", Second),
        ("Third", Third),
        ("Accept", Accept),
        ("NextTab", NextTab),
        ("PrevTab", PrevTab),
        ("NextPage", NextPage),
        ("PrevPage", PrevPage),
        ("ScrollUp", ScrollUp),
        ("ScrollDown", ScrollDown),
    ]
};

/// The form of the step `key`, a screen move of `MOVES`.
const KEY: &str = "key Up|Down|Left|Right|Activate|Back|Primary|Second|Third|Accept|NextTab|PrevTab|NextPage|PrevPage|ScrollUp|ScrollDown";

/// The form of the step `pad`.
const PAD: &str = "pad xbox|playstation|ps4|nintendo|deck|steam";

/// The quiet frame, fed on a frame of its own.
fn quiet(stage: &Stage<'_>) -> Option<UiInput> {
    Some(stage.quiet.clone())
}

fn lobby(stage: &mut Stage<'_>, lobby: Lobby) -> Result<Option<UiInput>, String> {
    stage.vm.lobby = Some(stage.source.lobby(&lobby)?);
    Ok(quiet(stage))
}

fn banner(stage: &mut Stage<'_>, banner: Banner) {
    stage.vm.calls.banner = Some(stage.source.banner(banner));
}

/// Every step, in the order a step's words are tried. A new step is an
/// entry here.
pub const STEPS: &[Form] = &[
    // The control of this tag pressed.
    Form::new("press TAG", |step, stage| {
        stage.stack.press(step.word(0));
        Ok(None)
    }),
    // A click on the row of this number, from 0, of the list of this tag.
    Form::new("row TAG N", |step, stage| {
        stage.stack.click_row(step.word(0), step.number(1)?);
        Ok(None)
    }),
    // A setting, as `display.grass true`.
    Form::new("set KEY VALUE", |step, stage| {
        (stage.vm.settings).insert(step.word(0).to_string(), step.word(1).to_string());
        *stage.settings += 1;
        // The controller type names the pad's buttons as the game does.
        if step.word(0) == crate::screens::options::PAD_TYPE {
            let detected = stage.vm.pad_detected.clone();
            pad_as(stage, &detected)?;
        }
        Ok(quiet(stage))
    }),
    // A session running under these rules, `ja` or `mda`.
    Form::new("session RULES", |step, stage| {
        stage.vm.session_rules = Some(step.word(0).to_string());
        Ok(quiet(stage))
    }),
    Form::new("lobby guest", |_, stage| lobby(stage, Lobby::Guest)),
    Form::new("lobby hero", |_, stage| lobby(stage, Lobby::Hero)),
    Form::new("lobby hero guest", |_, stage| {
        lobby(stage, Lobby::HeroGuest)
    }),
    Form::new("lobby all", |_, stage| lobby(stage, Lobby::All)),
    Form::new("lobby droid", |_, stage| lobby(stage, Lobby::Droid)),
    Form::new("lobby save ID", |step, stage| {
        lobby(stage, Lobby::Save(step.word(0).to_string()))
    }),
    Form::new("lobby checkpoint PATH", |step, stage| {
        lobby(stage, Lobby::Checkpoint(step.word(0).to_string()))
    }),
    // The line under a player who is down and watches another, its next side
    // lit as N hundredths of a press (`FollowSide::pressed`).
    Form::new("watching N", |step, stage| {
        let lit = step.number::<u16>(0)? as f32 / 100.0;
        let playing = stage.vm.pad_playing;
        let side = |button: &str, key: &str, pressed: f32| crate::vm::FollowSide {
            buttons: playing.then(|| button.to_string()).into_iter().collect(),
            key: if playing {
                Vec::new()
            } else {
                crate::strings::bytes(key)
            },
            pressed,
            held: false,
        };
        stage.vm.follow_prompt = Some(crate::vm::FollowPromptView {
            name: b"Carth Onasi".to_vec(),
            sides: [side("DPadLeft", ",", 0.0), side("DPadRight", "N", lit)],
        });
        Ok(quiet(stage))
    }),
    // The party selection with every companion of KOTOR 2 available.
    Form::new("party all", |_, stage| {
        stage.vm.party_selection = Some(stage.source.party(true));
        Ok(quiet(stage))
    }),
    // Whose turn it is on `pazaak_game`, 0 the main character's, or no
    // one's.
    Form::new("pazaak turn N", |step, stage| {
        let whose = step.number(0)?;
        pazaak(stage)?.turn = Some(whose);
        Ok(quiet(stage))
    }),
    Form::new("pazaak turn none", |_, stage| {
        pazaak(stage)?.turn = None;
        Ok(quiet(stage))
    }),
    // The main character's hand card at this place played away.
    Form::new("pazaak played N", |step, stage| {
        let nth: usize = step.number(0)?;
        if let Some(held) = pazaak(stage)?.sides[0].hand.get_mut(nth) {
            *held = None;
        }
        Ok(quiet(stage))
    }),
    // The power wheel's entry of this number, from 0, highlighted.
    Form::new("wheel at N", |step, stage| {
        wheel_to(stage.vm, step.number(0)?)?;
        Ok(None)
    }),
    // The power wheel's first entry whose name holds these words
    // highlighted.
    Form::new("wheel pick NAME", |step, stage| {
        let name = step.word(0).to_lowercase();
        let closed = "wheel: no wheel is open (a capture taken with it open has one)";
        let at = (stage.vm.wheel.as_ref().ok_or(closed)?.entries.iter())
            .position(|entry| {
                String::from_utf8_lossy(&entry.name)
                    .to_lowercase()
                    .contains(&name)
            })
            .ok_or(format!("wheel pick {name}: no entry is so named"))?;
        wheel_to(stage.vm, at)?;
        Ok(None)
    }),
    // The power wheel's entry on the ring nearest this bearing (degrees
    // clockwise from straight up) highlighted.
    Form::new("wheel toward DEGREES", |step, stage| {
        use crate::screens::wheel::Ring;
        let closed = "wheel: no wheel is open (a capture taken with it open has one)";
        let wheel = stage.vm.wheel.as_ref().ok_or(closed)?;
        let groups: Vec<u8> = wheel.entries.iter().map(|entry| entry.group).collect();
        let ring = Ring::shown(&groups, wheel.first);
        let slot = ring
            .nearest(step.number(0)?)
            .ok_or("wheel: the ring is empty")?;
        let at = (wheel.first + slot) % wheel.entries.len();
        wheel_to(stage.vm, at)?;
        Ok(None)
    }),
    // An arc of this many items beyond the highlighted entry, copies of the
    // wheel's entries in turn, the middle one focused.
    Form::new("wheel arc N", |step, stage| {
        let count: usize = step.number(0)?;
        let wheel = (stage.vm.wheel.as_mut()).ok_or("wheel arc: no wheel is open")?;
        if wheel.at.is_none() || wheel.entries.is_empty() {
            return Err("wheel arc: no entry is highlighted".into());
        }
        let entries = wheel.entries.clone();
        wheel.arc = (0..count)
            .map(|n| entries[n % entries.len()].clone())
            .collect();
        wheel.arc_at = (count > 0).then_some(count / 2);
        Ok(None)
    }),
    // The chords of Previous power and Next power, as the settings name
    // them (`DPadDown`, `LB+DPadUp`, `RightTrigger2:Hold`, `none`), as the
    // wheel shows them on the stage's pad.
    Form::new("wheel ends PREVIOUS NEXT", |step, stage| {
        let kind = stage.vm.pad_kind.clone();
        let wheel = (stage.vm.wheel.as_mut()).ok_or("wheel ends: no wheel is open")?;
        if kind.is_empty() {
            return Err("wheel ends: the stage plays no pad".into());
        }
        let mut bumpers = [String::new(), String::new()];
        for (nth, chord) in [step.word(0), step.word(1)].into_iter().enumerate() {
            let (buttons, held) = match chord.strip_suffix(":Hold") {
                Some(buttons) => (buttons, true),
                None => (chord, false),
            };
            wheel.bumpers_held[nth] = held;
            if buttons != "none" {
                bumpers[nth] = crate::icons::pad_texture(&kind, buttons);
            }
        }
        wheel.bumpers = Some(bumpers);
        Ok(None)
    }),
    Form::new("wheel close", |_, stage| {
        stage.vm.wheel = None;
        Ok(None)
    }),
    // A terminal's camera feed over play, as the game turns it on while a
    // computer conversation shows a camera.
    Form::new("feed on", |_, stage| {
        stage.vm.camera_feed = true;
        Ok(None)
    }),
    // The "Keep these settings?" box over the graphics menu, with 12
    // seconds left, as the game opens it after a change that slows the
    // world down.
    Form::new("keep asks", |_, stage| {
        stage.vm.keep_graphics = Some(12.0);
        stage
            .stack
            .open(crate::screens::keep_settings::KEEP_SETTINGS, stage.vm);
        Ok(None)
    }),
    // This many custom controller presets saved, each with the bindings of
    // one of the built-in presets after the default, in turn.
    Form::new("presets saved N", |step, stage| {
        let count: usize = step.number(0)?;
        let most = crate::screens::key_mapping::PAD_CUSTOM_MAX;
        if count > most {
            return Err(format!("{step}: at most {most} presets are saved"));
        }
        let built_in: Vec<&Vec<crate::vm::KeyRow>> =
            (stage.vm.pad_presets.iter().skip(1).map(|(_, rows)| rows)).collect();
        if built_in.is_empty() {
            return Err(format!("{step}: the stage has no presets to save"));
        }
        stage.vm.pad_customs = (0..count)
            .map(|at| built_in[at % built_in.len()].clone())
            .collect();
        Ok(None)
    }),
    // The saved custom preset N (from 1) named NAME by the player, as the
    // box that renames it names it.
    Form::new("presets named N NAME", |step, stage| {
        let number: usize = step.number(0)?;
        if number == 0 || number > crate::screens::key_mapping::PAD_CUSTOM_MAX {
            return Err(format!("{step}: no such custom preset"));
        }
        let names = &mut stage.vm.pad_custom_names;
        if names.len() < number {
            names.resize(number, String::new());
        }
        names[number - 1] = step.word(1).to_string();
        Ok(None)
    }),
    // The controller's bindings the player's own, matching no preset: the
    // default's with Jump and Crouch on each other's buttons.
    Form::new("presets own", |_, stage| {
        let key = |rows: &[crate::vm::KeyRow], action: &str| {
            (rows.iter().find(|row| row.action == action)).map(|row| row.key.clone())
        };
        let (Some(jump), Some(crouch)) = (
            key(&stage.vm.pad_keys, "jump"),
            key(&stage.vm.pad_keys, "crouch"),
        ) else {
            return Err("presets own: the stage has no controller bindings".into());
        };
        for row in &mut stage.vm.pad_keys {
            match row.action.as_str() {
                "jump" => row.key.clone_from(&crouch),
                "crouch" => row.key.clone_from(&jump),
                _ => {}
            }
        }
        stage.vm.pad_preset = String::new();
        // From Default, which they change: "Based on Default (2 changes)".
        stage.vm.pad_base = crate::screens::key_mapping::PAD_PRESETS[0].0.to_string();
        stage.vm.pad_unsaved = true;
        Ok(None)
    }),
    // Two sets of controls to pick between, Jedi Academy's and one of a
    // mode named NAME, which leaves out Jump and zooms with the right stick:
    // the Mode box shows with two or more (`control_sets`).
    Form::new("sets with NAME", |step, stage| {
        let set = |id: &str, name: &str| crate::vm::PadSet {
            id: id.to_string(),
            name: name.to_string(),
            binds: true,
            ..crate::vm::PadSet::default()
        };
        let mut other = set("other", step.word(0));
        other.off = vec!["jump".to_string()];
        other.notes = vec![crate::vm::PadNote {
            on: "RightThumb".to_string(),
            words: "With {with}, stick up/down: Zoom".to_string(),
            chorded: true,
        }];
        stage.vm.pad_sets = vec![set("ja", crate::strings::SABER_RULES_JA), other];
        Ok(None)
    }),
    // The preset the bindings come from (`ViewModel::pad_base`), by its
    // settings name: `default`, `lt_block`, `custom_1`.
    Form::new("presets base NAME", |step, stage| {
        stage.vm.pad_base = step.word(0).to_string();
        Ok(None)
    }),
    // The bindings in use the preset NAME's (`custom_1`), as applying it
    // makes them: in use, and the base of later changes.
    Form::new("presets active NAME", |step, stage| {
        let name = step.word(0).to_string();
        stage.vm.pad_preset.clone_from(&name);
        stage.vm.pad_matched = vec![name.clone()];
        stage.vm.pad_base = name;
        Ok(None)
    }),
    // The chord modifier moved to this button (`LeftTrigger2`), as the
    // settings move it: every chord of LB onto it, Block onto it alone,
    // and what it had alone onto LB. The bindings then match no preset,
    // from Default.
    Form::new("presets modifier BUTTON", |step, stage| {
        let button = step.word(0).to_string();
        if stage.vm.pad_keys.is_empty() {
            return Err("presets modifier: the stage has no controller bindings".into());
        }
        for row in &mut stage.vm.pad_keys {
            if let Some(rest) = row.key.strip_prefix("LB+") {
                row.key = format!("{button}+{rest}");
            } else if row.key == "LeftTrigger" {
                row.key.clone_from(&button);
            } else if row.key == button {
                row.key = "LeftTrigger".into();
            }
        }
        stage.vm.pad_preset = String::new();
        stage.vm.pad_matched = Vec::new();
        stage.vm.pad_base = "default".into();
        stage.vm.pad_unsaved = true;
        Ok(None)
    }),
    // Photo mode on, its corner lines as it first shows them.
    Form::new("photo on", |_, stage| {
        let pad = stage.playing();
        *stage.photo = Some(stage.source.photo_lines(pad));
        Ok(None)
    }),
    // A blaster of this family held, its reticle about the crosshair.
    Form::new(
        "reticle cross|prongs|brackets|lines|ring|dashes",
        |step, stage| {
            stage.vm.reticle = Some(crate::vm::ReticleView {
                family: named(&FAMILIES, step.word(0))?,
                cone: 2.0,
                fov: 55.0,
            });
            Ok(None)
        },
    ),
    // A blaster shot landed this moment, its mark about the crosshair.
    Form::new("hit turned|hit|strong|kill|strong-kill", |step, stage| {
        stage.vm.hitmark = Some((named(&HITS, step.word(0))?, 0.0));
        Ok(None)
    }),
    // The main character blocking with targeted blocks on, a swing coming
    // from the left and the camera turned to it.
    Form::new("block arcs", |_, stage| {
        use crate::vm::{Side, Swing};
        stage.vm.block_reticle = Some(crate::vm::BlockReticleView {
            aim: Some(270.0),
            turned: Some(Side::Left),
            swing: Some(Swing::Side(Side::Left)),
            marked: stage.vm.perfect_mark,
            unguarded: false,
        });
        Ok(None)
    }),
    // The perfect block mark on: a ring, or the arcs in the confirm colour
    // while they show.
    Form::new("perfect block", |_, stage| {
        stage.vm.perfect_mark = true;
        if let Some(arcs) = stage.vm.block_reticle.as_mut() {
            arcs.marked = true;
        }
        Ok(None)
    }),
    // The health and Stamina bars over the heads of two enemies.
    Form::new("duel bars", |_, stage| {
        stage.vm.overhead = stage.source.duel_bars();
        Ok(None)
    }),
    // The host's request card: a guest asking the host into a conversation.
    Form::new("request card", |_, stage| {
        let pad = stage.playing();
        stage.vm.requests = Some(stage.source.requests(pad));
        Ok(None)
    }),
    // The conversation's reply of this number, from 1, focused, as the
    // arrows or the pad focus it.
    Form::new("reply N", |step, stage| {
        let nth: usize = step.number(0)?;
        let talk = (stage.vm.dialog.as_mut()).ok_or("reply: no conversation is up")?;
        let offered = talk.replies.len();
        if nth == 0 {
            return Err("reply 0: the replies count from 1".into());
        }
        if nth > offered {
            return Err(format!("reply {nth}: the line offers {offered} replies"));
        }
        talk.focus = u8::try_from(nth - 1).map_err(|_| format!("{step}: too many replies"))?;
        Ok(None)
    }),
    // A break the second player called.
    Form::new("banner break", |_, stage| {
        banner(stage, Banner::Break);
        Ok(None)
    }),
    // A ready check the second player asked for, the third not ready.
    Form::new("banner ready", |_, stage| {
        banner(stage, Banner::Ready);
        Ok(None)
    }),
    // The member a character of this `classes.2da` row and level, with the
    // experience for the next level, so `levelup` opens on the level after.
    // It is set before the screen opens.
    Form {
        form: "level CLASS N",
        take: |_, _| Ok(None),
        before: Some(|step, source, vm| source.level(vm, step.number(0)?, step.number(1)?)),
    },
    // The character page's member standing in the stance set of this
    // skeleton's folder, as `_humanoid_obi`.
    Form::new("stands FOLDER", |step, stage| {
        let title = stage.source.stance_title(step.word(0));
        if let Some(me) = stage.vm.character.as_mut() {
            me.stance = Some(title);
        }
        Ok(quiet(stage))
    }),
    Form::new("type TEXT", |step, stage| {
        Ok(Some(UiInput {
            text: step.word(0).to_string(),
            ..stage.quiet.clone()
        }))
    }),
    // A key, a mouse button or a pad chord pressed: `KeyZ`, `MouseBack`,
    // `Pad:LB+South`.
    Form::new("raw NAME", |step, stage| {
        Ok(Some(UiInput {
            raw: vec![step.word(0).to_string()],
            ..stage.quiet.clone()
        }))
    }),
    // The pad played with, its hints shown. The pad glyphs the view model
    // names are renamed for it (`repad`).
    Form::new(PAD, |step, stage| {
        let kind = crate::icons::Kind::named(step.word(0)).ok_or(format!("{step}: no such pad"))?;
        pad_as(stage, kind.key())?;
        stage.vm.pad_playing = true;
        Ok(None)
    }),
    // A screen move, after which the focus is printed.
    Form::new(KEY, |step, stage| {
        Ok(Some(UiInput {
            keys: vec![named(&MOVES, step.word(0))?],
            ..stage.quiet.clone()
        }))
    }),
    // The pointer moved to this pixel of the frame, which hovers what is
    // there.
    Form::new("point X Y", |step, stage| {
        *stage.pointer = [step.number(0)?, step.number(1)?];
        Ok(Some(UiInput {
            pointer: Some(*stage.pointer),
            moved: true,
            ..stage.quiet.clone()
        }))
    }),
    // The pointer moved onto the middle of the top screen's control of this
    // tag.
    Form::new("hover TAG", |step, stage| {
        let tag = step.word(0);
        let frame = (stage.stack).step(stage.source.assets(), stage.vm, stage.quiet);
        let list = (frame.layers.last()).ok_or(format!("{step}: no screen is open"))?;
        let mark = (list.marks.iter().rev())
            .find(|mark| mark.tag == tag)
            .ok_or(format!("{step}: the top screen has no control {tag}"))?;
        let (scale, [x, y]) = list.placed(stage.quiet.window);
        let [left, top, width, height] = mark.rect;
        *stage.pointer = [
            x + (left + width / 2.0) * scale,
            y + (top + height / 2.0) * scale,
        ];
        Ok(Some(UiInput {
            pointer: Some(*stage.pointer),
            moved: true,
            ..stage.quiet.clone()
        }))
    }),
    // Wheel notches down where the pointer is, the window's middle at
    // first.
    Form::new("scroll NOTCHES", |step, stage| {
        let notches: f32 = step.number(0)?;
        Ok(Some(UiInput {
            pointer: Some(*stage.pointer),
            moved: true,
            wheel: -notches,
            ..stage.quiet.clone()
        }))
    }),
    // Seconds of the screens' clock gone by in one frame, as for the
    // credits rising.
    Form::new("wait SECONDS", |step, stage| {
        Ok(Some(UiInput {
            dt: step.number(0)?,
            ..stage.quiet.clone()
        }))
    }),
];

/// The thing `table` names `name`.
fn named<T: Copy>(table: &[(&str, T)], name: &str) -> Result<T, String> {
    (table.iter())
        .find(|(known, _)| *known == name)
        .map(|(_, thing)| *thing)
        .ok_or(format!("{name}: not known"))
}

fn pazaak<'a>(stage: &'a mut Stage<'_>) -> Result<&'a mut crate::vm::PazaakView, String> {
    (stage.vm.pazaak.as_mut()).ok_or("pazaak: on pazaak_game only".into())
}

/// The power wheel's entry `at` highlighted. The pointer goes to it, the
/// ring turns to show it, and the arc of the entry highlighted before goes
/// away, as only the game knows an entry's arc.
fn wheel_to(vm: &mut ViewModel, at: usize) -> Result<(), String> {
    use crate::screens::wheel::{Ring, ring_slot};
    let wheel = (vm.wheel.as_mut())
        .ok_or("wheel: no wheel is open (a capture taken with it open has one)")?;
    let entries = wheel.entries.len();
    if at >= entries {
        return Err(format!("wheel at {at}: the wheel has {entries} entries"));
    }
    if ring_slot(at, wheel.first, entries).is_none() {
        wheel.first = at;
    }
    let groups: Vec<u8> = wheel.entries.iter().map(|entry| entry.group).collect();
    let ring = Ring::shown(&groups, wheel.first);
    let slot = ring_slot(at, wheel.first, entries).ok_or("wheel: the entry is not on the ring")?;
    let angle = ring.angles[slot].to_radians();
    wheel.at = Some(at);
    wheel.pointer = [angle.sin() * ring.radius, angle.cos() * ring.radius];
    wheel.arc.clear();
    wheel.arc_at = None;
    Ok(())
}

/// The pad of the kind `detected` played with (`xbox` where it is empty),
/// named as the controller type setting chooses, as the game names it
/// (`game::pad::pad_names`).
fn pad_as(stage: &mut Stage<'_>, detected: &str) -> Result<(), String> {
    use crate::screens::options::{PAD_TYPES, pad_type_at};
    let detected = crate::icons::Kind::named(detected).unwrap_or(crate::icons::Kind::Xbox);
    let chosen = PAD_TYPES[pad_type_at(&*stage.vm)].1;
    let kind = crate::icons::Kind::named(chosen).unwrap_or(detected);
    let names = stage.source.pad_names(kind)?;
    repad(stage.vm, kind.key())?;
    stage.vm.pad_kind = kind.key().to_string();
    stage.vm.pad_detected = detected.key().to_string();
    stage.vm.pad_names = names;
    *stage.pad = kind;
    Ok(())
}

/// The pad glyphs a view model names (`crate::icons::pad_texture`, as a
/// capture taken with a pad holds them on its action bar) renamed for the
/// pad `kind`, so that a capture taken with one pad shows another's
/// buttons. A view model naming no glyph of its pad is left as it is.
fn repad(vm: &mut ViewModel, kind: &str) -> Result<(), String> {
    let was = format!("\"{}{}_", crate::icons::PREFIX, vm.pad_kind);
    if vm.pad_kind == kind {
        return Ok(());
    }
    let text = serde_json::to_string(&*vm).map_err(|error| error.to_string())?;
    if !text.contains(&was) {
        return Ok(());
    }
    let text = text.replace(&was, &format!("\"{}{kind}_", crate::icons::PREFIX));
    *vm = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    Ok(())
}

impl Step {
    /// The step of the form `form` with `words` in its places, for a step
    /// made in code.
    fn made(form: &str, words: Vec<String>) -> Step {
        let form = (STEPS.iter())
            .position(|known| known.form == form)
            .expect("a form of STEPS");
        Step { form, words }
    }

    pub fn press(tag: &str) -> Step {
        Step::made("press TAG", vec![tag.into()])
    }

    pub fn row(tag: &str, row: usize) -> Step {
        Step::made("row TAG N", vec![tag.into(), row.to_string()])
    }

    pub fn typed(text: &str) -> Step {
        Step::made("type TEXT", vec![text.into()])
    }

    pub fn raw(name: &str) -> Step {
        Step::made("raw NAME", vec![name.into()])
    }

    pub fn hover(tag: &str) -> Step {
        Step::made("hover TAG", vec![tag.into()])
    }

    pub fn scroll(notches: f32) -> Step {
        Step::made("scroll NOTCHES", vec![notches.to_string()])
    }

    /// The screen move `key`, if it is one of `MOVES`.
    pub fn key(key: crate::input::Key) -> Option<Step> {
        let (name, _) = MOVES.iter().find(|(_, known)| *known == key)?;
        Some(Step::made(KEY, vec![(*name).into()]))
    }

    pub fn pad(kind: crate::icons::Kind) -> Step {
        Step::made(PAD, vec![kind.key().into()])
    }

    /// The form's first word, such as `press`.
    pub fn verb(&self) -> &'static str {
        let form = STEPS[self.form].form;
        form.split_once(' ').map_or(form, |(verb, _)| verb)
    }

    /// The words that fill the form's place or choice `at`.
    fn word(&self, at: usize) -> &str {
        &self.words[at]
    }

    /// The number in the form's place `at`.
    fn number<T: std::str::FromStr>(&self, at: usize) -> Result<T, String> {
        (self.word(at).parse()).map_err(|_| format!("{self}: {} is out of range", self.word(at)))
    }

    /// What the step does to `stage`, and the input it feeds the stack on a
    /// frame of its own, if any.
    pub fn take(&self, stage: &mut Stage<'_>) -> Result<Option<UiInput>, String> {
        (STEPS[self.form].take)(self, stage)
    }

    /// What the step sets in `vm` before the screen opens, if anything.
    pub fn before(&self, source: &mut dyn Source, vm: &mut ViewModel) -> Result<(), String> {
        match STEPS[self.form].before {
            Some(before) => before(self, source, vm),
            None => Ok(()),
        }
    }

    /// `text` read with `form`, if it reads. A form's last place or choice
    /// takes the rest of the words. Each other takes one word.
    fn read(form: usize, text: &str) -> Option<Step> {
        let tokens: Vec<&str> = STEPS[form].form.split(' ').collect();
        let mut rest = text;
        let mut words = Vec::new();
        for (at, token) in tokens.iter().enumerate() {
            let word = if at + 1 == tokens.len() {
                std::mem::take(&mut rest)
            } else {
                let (word, after) = rest.split_once(' ').unwrap_or((rest, ""));
                rest = after;
                word
            };
            let reads = if token.contains('|') {
                token.split('|').any(|choice| choice == word)
            } else if is_place(token) {
                place_reads(token, word)
            } else {
                *token == word
            };
            if !reads {
                return None;
            }
            if token.contains('|') || is_place(token) {
                words.push(word.to_string());
            }
        }
        Some(Step { form, words })
    }
}

impl std::str::FromStr for Step {
    type Err = String;

    fn from_str(text: &str) -> Result<Step, String> {
        let verb = text.split_once(' ').map_or(text, |(verb, _)| verb);
        let forms: Vec<usize> = (0..STEPS.len())
            .filter(|&form| STEPS[form].form.split(' ').next() == Some(verb))
            .collect();
        if let Some(step) = forms.iter().find_map(|&form| Step::read(form, text)) {
            return Ok(step);
        }
        let named = |forms: &mut dyn Iterator<Item = &str>| {
            forms
                .map(|form| format!("`{form}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        Err(if forms.is_empty() {
            format!(
                "{text:?}: not a step, which is one of {}",
                named(&mut STEPS.iter().map(|form| form.form))
            )
        } else {
            format!(
                "{text:?}: not {}",
                named(&mut forms.iter().map(|&form| STEPS[form].form))
            )
        })
    }
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut words = self.words.iter();
        let tokens = (STEPS[self.form].form.split(' ')).map(|token| {
            if token.contains('|') || is_place(token) {
                words.next().map_or("", String::as_str)
            } else {
                token
            }
        });
        f.write_str(&tokens.collect::<Vec<_>>().join(" "))
    }
}
