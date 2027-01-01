//! The `face` commands of Character Preview, and speech on heads that have a
//! face file (docs/FACE.md).

use std::sync::Arc;

use asset_odyssey::face::{FaceFile, Life};
use bevy::prelude::*;
use kjk_game::face_rig::file::{CONTROLS, control_name};
use kjk_game::face_rig::{Emotion, FaceCost, FaceRig, Fade, Look, Take};
use kjk_game::scene::{ActiveScenes, SceneModel};
use kjk_game::viewer::LoadedScene;

use crate::character::CharacterState;
use crate::state::EditorState;

const HELP: &str = "face takes: control NAME 0..1 [SECONDS] | emotion NAME [0..1] [SECONDS] | \
                    clear | look viewer|off|X Y Z [HEAD 0..1] | step SECONDS | run | take NAME.json|off | life on|off | blink RATE | saccades SIZE | lids AMOUNT | list | status";

/// How long (seconds) `face clear` takes for controls that were set.
const CLEAR_S: f32 = 0.35;

/// Something a command asks of the face.
#[derive(Debug, Clone, PartialEq)]
enum Order {
    Control(String, f32, Fade),
    Emotion(Emotion, f32, Fade),
    Clear,
    /// What the eyes rest on, and how much of the way the head turns there.
    Look(Option<Look>, f32),
    /// Moves the face's time on by hand (seconds), and None lets it run.
    Step(Option<f32>),
    /// Plays a performance, and None ends the one that plays.
    Take(Option<Arc<Take>>),
}

/// The face of the previewed head: what commands asked of it, and what it
/// does.
#[derive(Debug, Default)]
pub(crate) struct FaceDesk {
    /// Orders not yet given to the head.
    queued: Vec<Order>,
    /// Orders without an end, given again to a head that takes the place of
    /// this one.
    kept: Vec<Order>,
    awake: Option<bool>,
    /// What `face blink`, `face saccades` and `face lids` set, in place of
    /// the head's own settings.
    life: [Option<f32>; 3],
    /// What `face look` set. A face looks at the viewer until then.
    look: Option<(Option<Look>, f32)>,
    /// The head the orders were last given to.
    head: Option<Entity>,
    /// The face file or the settings beside it changed on disk.
    pub(crate) reload: bool,
    /// What the face does, for `face status` and `live.json`.
    pub(crate) report: serde_json::Value,
}

impl FaceDesk {
    /// Moves the face's time on by `seconds` in this frame, or starts it at 0
    /// again for None.
    pub(crate) fn step(&mut self, seconds: Option<f32>) {
        if seconds.is_none() {
            self.queued.push(Order::Step(None));
        }
        self.queued.push(Order::Step(Some(seconds.unwrap_or(0.0))));
    }

    /// The strength that a control was set to without an end.
    pub(crate) fn control(&self, name: &str) -> f32 {
        let found = self.kept.iter().find_map(|kept| match kept {
            Order::Control(of, amount, _) if of == name => Some(*amount),
            _ => None,
        });
        found.unwrap_or(0.0)
    }

    /// The controls that were set without an end.
    pub(crate) fn controls(&self) -> impl Iterator<Item = (&str, f32)> {
        self.kept.iter().filter_map(|kept| match kept {
            Order::Control(of, amount, _) => Some((of.as_str(), *amount)),
            _ => None,
        })
    }

    /// The expression that is shown without an end.
    pub(crate) fn emotion(&self) -> Option<(Emotion, f32)> {
        self.kept.iter().find_map(|kept| match kept {
            Order::Emotion(emotion, amount, _) => Some((*emotion, *amount)),
            _ => None,
        })
    }

    /// Whether the face blinks and moves its eyes by itself.
    pub(crate) fn awake(&self) -> bool {
        self.awake.unwrap_or(true)
    }
}

/// The scene model whose face speaks: the head, else the body.
fn face_model(cs: &CharacterState) -> Option<usize> {
    cs.head_model_idx.or(cs.body_model_idx)
}

/// Answers `face …`. The orders reach the head later in the same frame.
pub(crate) fn command(
    words: &[&str],
    cs: &mut CharacterState,
    scene: Option<&LoadedScene>,
) -> String {
    let file = face_model(cs)
        .zip(scene)
        .and_then(|(index, scene)| scene.models.get(index)?.ir.face.as_ref())
        .map(|face| Arc::clone(&face.file));
    order(words, cs, file.as_deref())
}

/// Answers `face …` for a head with the face file `file`.
pub(crate) fn order(words: &[&str], cs: &mut CharacterState, file: Option<&FaceFile>) -> String {
    if words.is_empty() || words == ["help"] {
        return HELP.into();
    }
    let Some(file) = file else {
        return "this head has no face file (models/<head>.kjkface)".into();
    };
    let number = |word: Option<&&str>, else_: f32| match word {
        None => Some(else_),
        Some(word) => (word.parse::<f32>().ok()).filter(|n| n.is_finite() && *n >= 0.0),
    };
    let fade = |usual: Fade, word: Option<&&str>| match word {
        None => Some(usual),
        some => number(some, 0.0).map(|hold| Fade { hold, ..usual }),
    };
    let amount = |word: Option<&&str>| number(word, 1.0).filter(|n| *n <= 1.0);
    match words {
        ["control", name, rest @ ..] if (1..=2).contains(&rest.len()) => {
            let name = control_name(name);
            if file.control_named(&name).is_none() {
                let known = CONTROLS.contains(&name.as_str());
                return if known {
                    format!("this head's face file does not have the control {name}")
                } else {
                    format!("there is no control {name}, `face list` names them all")
                };
            }
            let fade = fade(Fade::default(), rest.get(1));
            let (Some(amount), Some(fade)) = (amount(rest.first()), fade) else {
                return "face control takes NAME, a number from 0 to 1, and seconds".into();
            };
            let desk = &mut cs.face;
            (desk.kept).retain(|kept| !matches!(kept, Order::Control(of, ..) if *of == name));
            let answer = format!("ok: face control {name} {amount:.2}");
            let order = Order::Control(name, amount, fade);
            if amount > 0.0 && fade.hold.is_infinite() {
                desk.kept.push(order.clone());
            }
            desk.queued.push(order);
            answer
        }
        ["emotion", name, rest @ ..] if rest.len() <= 2 => {
            let Some(emotion) = Emotion::named(name) else {
                let names = Emotion::ALL.map(Emotion::name).join(", ");
                return format!("face emotion takes one of {names}");
            };
            let fade = fade(emotion.fade(), rest.get(1));
            let (Some(amount), Some(fade)) = (amount(rest.first()), fade) else {
                return "face emotion takes NAME, a number from 0 to 1, and seconds".into();
            };
            let desk = &mut cs.face;
            desk.kept.retain(|kept| !matches!(kept, Order::Emotion(..)));
            let order = Order::Emotion(emotion, amount, fade);
            if amount > 0.0 && fade.hold.is_infinite() {
                desk.kept.push(order.clone());
            }
            desk.queued.push(order);
            format!("ok: face emotion {} {amount:.2}", emotion.name())
        }
        ["clear"] => {
            cs.face.kept.clear();
            cs.face.queued.push(Order::Clear);
            "ok: face clear".into()
        }
        ["look", rest @ ..] => {
            let (what, share) = match rest {
                ["off"] => (Some(None), None),
                ["viewer", share @ ..] if share.len() <= 1 => {
                    (Some(Some(Look::Viewer)), share.first())
                }
                [x, y, z, share @ ..] if share.len() <= 1 => {
                    let at = [x, y, z].map(|n| n.parse::<f32>().ok().filter(|n| n.is_finite()));
                    let at = match at {
                        [Some(x), Some(y), Some(z)] => Some(Some(Look::Point(Vec3::new(x, y, z)))),
                        _ => None,
                    };
                    (at, share.first())
                }
                _ => (None, None),
            };
            let (Some(what), Some(share)) = (what, number(share, 0.0).filter(|n| *n <= 1.0)) else {
                return "face look takes viewer, off or X Y Z, and how much of the way the head turns (0 to 1)".into();
            };
            cs.face.look = Some((what, share));
            cs.face.queued.push(Order::Look(what, share));
            format!("ok: face look {}", rest.join(" "))
        }
        ["step", seconds] => {
            let Some(seconds) = number(Some(seconds), 0.0).filter(|n| *n <= 60.0) else {
                return "face step takes a number of seconds from 0 to 60".into();
            };
            cs.face.queued.push(Order::Step(Some(seconds)));
            format!("ok: face step {seconds:.4}")
        }
        ["run"] => {
            cs.face.queued.push(Order::Step(None));
            "ok: face run".into()
        }
        ["take", "off"] => {
            cs.face.queued.push(Order::Take(None));
            "ok: face take off".into()
        }
        // A file of the agent link's folder.
        ["take", name] => {
            let path = crate::film::link_file(name).ok_or("not a file of the link's folder");
            let read = path
                .map_err(str::to_string)
                .and_then(|path| std::fs::read_to_string(path).map_err(|error| error.to_string()));
            match read.and_then(|text| Take::parse(&text)) {
                Ok(take) => {
                    let answer = format!("ok: face take of {:.2} s", take.length());
                    cs.face.queued.push(Order::Take(Some(Arc::new(take))));
                    answer
                }
                Err(why) => format!("{name}: {why}"),
            }
        }
        ["life", toggle @ ("on" | "off")] => {
            cs.face.awake = Some(*toggle == "on");
            format!("ok: face life {toggle}")
        }
        [what @ ("blink" | "saccades" | "lids"), amount] => {
            let Some(amount) = number(Some(amount), 1.0).filter(|n| *n <= 4.0) else {
                return format!("face {what} takes a number from 0 to 4");
            };
            let at = ["blink", "saccades", "lids"]
                .iter()
                .position(|name| name == what);
            if let Some(life) = at.and_then(|at| cs.face.life.get_mut(at)) {
                *life = Some(amount);
            }
            format!("ok: face {what} {amount:.2}")
        }
        ["list"] => format!(
            "ok: controls {}; emotions {}",
            file.controls.join(" "),
            Emotion::ALL.map(Emotion::name).join(" ")
        ),
        ["status"] => format!("ok: {}", cs.face.report),
        _ => HELP.into(),
    }
}

/// Clears the face and then holds the expressions and controls in `face`, by
/// their names.
pub(crate) fn hold(cs: &mut CharacterState, face: &std::collections::BTreeMap<String, f32>) {
    let desk = &mut cs.face;
    if !desk.kept.is_empty() {
        desk.kept.clear();
        desk.queued.push(Order::Clear);
    }
    for (name, amount) in face {
        let amount = amount.clamp(0.0, 1.0);
        let order = match Emotion::named(name) {
            Some(emotion) => Order::Emotion(emotion, amount, emotion.fade()),
            None => Order::Control(control_name(name), amount, Fade::default()),
        };
        desk.kept.push(order.clone());
        desk.queued.push(order);
    }
}

/// Gives the head its orders and lets it speak the previewed line. It also
/// takes over a face file that changed on disk without spawning the head
/// again.
pub(crate) fn tick(
    mut state: ResMut<EditorState>,
    mut cs: ResMut<CharacterState>,
    mut scenes: Option<ResMut<ActiveScenes>>,
    scene_models: Query<(Entity, &SceneModel)>,
    mut rigs: Query<&mut FaceRig>,
    cost: Res<FaceCost>,
) {
    let cs = &mut *cs;
    let found = face_model(cs).and_then(|index| {
        let (root, model) = scene_models
            .iter()
            .find(|(_, model)| model.index == index)?;
        rigs.contains(root).then_some((root, model))
    });
    let Some((root, model)) = found else {
        cs.face.head = None;
        cs.face.reload = false;
        cs.face.report = serde_json::Value::Null;
        return;
    };
    let Ok(mut rig) = rigs.get_mut(root) else {
        return;
    };

    if std::mem::take(&mut cs.face.reload)
        && let Some(scene) = scenes.as_deref_mut().and_then(ActiveScenes::primary_mut)
        && let Some(placed) = scene.models.get_mut(model.index)
    {
        let mut fresh = placed.ir.clone();
        fresh.face = None;
        let name = fresh.name.clone();
        kjk_game::face_rig::attach(&state.setup.resolver, &name, &mut fresh);
        match FaceRig::bind(&fresh, &model.nodes, model.index) {
            Some(mut new) => {
                new.take_over(&rig);
                *rig = new;
                placed.ir.face = fresh.face;
                cs.face.head = None;
            }
            None => {
                let why = format!("{name}.kjkface does not read, the head keeps the one it had");
                state.reload_error = Some(why.clone());
                state.say(why);
            }
        }
    }

    let desk = &mut cs.face;
    if desk.head != Some(root) {
        // A new head takes the lasting orders at once.
        desk.head = Some(root);
        let at_once = Fade {
            rise: 0.0,
            ..Fade::default()
        };
        let (what, share) = desk.look.unwrap_or((Some(Look::Viewer), 0.0));
        rig.look_at(what, share);
        let kept = desk.kept.clone();
        for order in kept {
            give(&mut rig, order, Some(at_once));
        }
    }
    for order in desk.queued.drain(..) {
        give(&mut rig, order, None);
    }
    if let Some(awake) = desk.awake {
        rig.set_awake(awake);
    }
    let own = rig.life();
    let [blink, saccades, lid_follow] = desk.life;
    rig.set_life(Life {
        blink: blink.unwrap_or(own.blink),
        saccades: saccades.unwrap_or(own.saccades),
        lid_follow: lid_follow.unwrap_or(own.lid_follow),
    });

    match &cs.speech {
        Some(speech) if speech.take.is_some() => {
            if let Some(take) = &speech.take {
                rig.follow(take, speech.time + take.lead);
            }
        }
        Some(speech) => rig.say(&speech.lip, speech.time, speech.envelope.as_ref()),
        None => {}
    }

    let mut report = rig.facts();
    report["cost"] = serde_json::json!({
        "heads": cost.heads,
        "posed": cost.posed,
        "micros": cost.micros,
    });
    cs.face.report = report;
}

fn give(rig: &mut FaceRig, order: Order, fade: Option<Fade>) {
    match order {
        Order::Control(name, amount, own) => {
            rig.set_control(&name, amount, fade.unwrap_or(own));
        }
        Order::Emotion(emotion, amount, own) => rig.show(emotion, amount, fade.unwrap_or(own)),
        Order::Clear => {
            // A take that begins with this order begins on a resting face.
            rig.perform(None, 0.0);
            rig.relax(CLEAR_S);
        }
        Order::Look(what, share) => rig.look_at(what, share),
        Order::Step(Some(seconds)) => rig.step(seconds),
        Order::Step(None) => rig.run(),
        Order::Take(take) => rig.perform(take, 0.0),
    }
}
