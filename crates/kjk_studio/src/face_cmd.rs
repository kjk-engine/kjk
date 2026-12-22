//! The `face` commands of Character Preview, and speech on heads that have a
//! face file (docs/FACE.md).

use std::sync::Arc;

use asset_odyssey::face::{FaceFile, Life};
use bevy::prelude::*;
use kjk_game::face_rig::file::{CONTROLS, control_name};
use kjk_game::face_rig::{Emotion, FaceCost, FaceRig, Fade};
use kjk_game::scene::{SceneContent, SceneModel};

use crate::character::CharacterState;
use crate::state::EditorState;

const HELP: &str = "face takes: control NAME 0..1 [SECONDS] | emotion NAME [0..1] [SECONDS] | \
                    clear | life on|off | blink RATE | saccades SIZE | lids AMOUNT | list | status";

/// How long (seconds) `face clear` takes.
const CLEAR_S: f32 = 0.35;

/// Something a command asks of the face.
#[derive(Debug, Clone, PartialEq)]
enum Order {
    Control(String, f32, Fade),
    Emotion(Emotion, f32, Fade),
    Clear,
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
    /// The head the orders were last given to.
    head: Option<Entity>,
    /// The face file or the settings beside it changed on disk.
    pub(crate) reload: bool,
    /// What the face does, for `face status` and `live.json`.
    pub(crate) report: serde_json::Value,
}

impl FaceDesk {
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
    scene: Option<&SceneContent>,
) -> String {
    let file = face_model(cs)
        .zip(scene)
        .and_then(|(index, scene)| scene.0.models.get(index)?.ir.face.as_ref())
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
    let fade = |word: Option<&&str>| match word {
        None => Some(Fade::default()),
        some => number(some, 0.0).map(Fade::held),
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
            let (Some(amount), Some(fade)) = (amount(rest.first()), fade(rest.get(1))) else {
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
            let (Some(amount), Some(fade)) = (amount(rest.first()), fade(rest.get(1))) else {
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
        let (amount, fade) = (amount.clamp(0.0, 1.0), Fade::default());
        let order = match Emotion::named(name) {
            Some(emotion) => Order::Emotion(emotion, amount, fade),
            None => Order::Control(control_name(name), amount, fade),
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
    mut content: Option<ResMut<SceneContent>>,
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
        && let Some(content) = &mut content
        && let Some(placed) = (content.bypass_change_detection().0.models).get_mut(model.index)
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

    if let Some(speech) = &cs.speech {
        rig.say(&speech.lip, speech.time, speech.envelope.as_ref());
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
        Order::Clear => rig.clear(CLEAR_S),
    }
}
