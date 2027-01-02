//! A page at rest (`rest`) shows what it would drawn in full.

use super::menus::keys;
use super::pad_presets::{layouts, view};
use super::pad_sections::verdict;
use super::paint::Fake;
use super::{Check, check};
use crate::draw::{DrawList, TextureId};
use crate::input::{Key, UiInput};
use crate::screen::Stack;
use crate::vm::{PadSet, ViewModel};

/// Pages, each with timers, lists or neither.
const PAGES: [&str; 4] = [
    "pad_presets",
    "pad_bindings",
    "options_controller",
    "key_entry:pad.block",
];
const KEYS: [Key; 9] = [
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Activate,
    Key::Back,
    Key::NextPage,
    Key::PrevPage,
    Key::NextTab,
];

/// Each picture of one copy with the other's: they are numbered as each loads
/// them, and what one has measured the other need not.
type Pictures = std::collections::BTreeMap<TextureId, TextureId>;

/// The first difference of two frames' layers past what rounding makes.
fn differs(
    one: &[DrawList],
    other: &[DrawList],
    (there, back): &mut (Pictures, Pictures),
) -> Option<String> {
    if one.len() != other.len() {
        return Some(format!("{} layers, {}", one.len(), other.len()));
    }
    for (one, other) in one.iter().zip(other) {
        if one.quads.len() != other.quads.len() {
            return Some(format!("{} quads, {}", one.quads.len(), other.quads.len()));
        }
        for (one, other) in one.quads.iter().zip(&other.quads) {
            let mut near = *one;
            if *there.entry(one.texture).or_insert(other.texture) == other.texture
                && *back.entry(other.texture).or_insert(one.texture) == one.texture
            {
                near.texture = other.texture;
            }
            if (one.color[3] - other.color[3]).abs() < 0.002 {
                near.color[3] = other.color[3];
            }
            if near != *other {
                return Some(format!("{one:?}, {other:?}"));
            }
        }
    }
    None
}

/// Two copies of a page given the same: one may rest, the other never does, as
/// something that no page shows changes each frame. Through keys, clicks, the
/// pointer, another window and changes of what the menus show (a binding, the
/// preset, the guns' view, the mode, the pad and its device), with pauses long
/// enough to rest between, every frame is the same, and the first copy rests.
pub(super) fn rests_the_same() -> Vec<Check> {
    let mut state = 0x9e37_79b9_u32;
    let mut roll = move |sides: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize % sides
    };
    let mut wrong = Vec::new();
    let mut rested = Vec::new();
    for page in PAGES {
        let mut vm = view("default");
        vm.pad_sets = [("ja", "Jedi Academy"), ("classic", "Classic")]
            .map(|(id, name)| PadSet {
                id: id.into(),
                name: name.into(),
                binds: true,
                ..Default::default()
            })
            .to_vec();
        vm.pad_set = "ja".into();
        let (mut one, mut other) = (
            Stack::new(crate::screens::open),
            Stack::new(crate::screens::open),
        );
        let (mut assets, mut others) = (Fake::new(), Fake::new());
        for assets in [&mut assets, &mut others] {
            if let Err(why) = layouts(assets) {
                wrong.push(why);
            }
        }
        let mut pictures = (Pictures::new(), Pictures::new());
        let mut window = (1280.0, 720.0);
        let mut frames = 0;
        let mut last = String::from("opened");
        for round in 0..150 {
            if !one.is_open() {
                one.open(page, &vm);
                other.open(page, &vm);
            }
            let mut input = keys(&[]);
            match roll(12) {
                0..=4 => {
                    let key = KEYS[roll(KEYS.len())];
                    last = format!("{key:?}");
                    input = keys(&[key]);
                }
                5 | 6 => {
                    let at = [roll(1280) as f32, roll(720) as f32];
                    last = format!("pointer {at:?}");
                    input = UiInput {
                        pointer: Some(at),
                        moved: true,
                        click: roll(2) == 0,
                        ..input
                    };
                }
                7 => window = [(1280.0, 720.0), (1920.0, 1080.0), (800.0, 600.0)][roll(3)],
                8 => {
                    let at = roll(vm.pad_keys.len());
                    vm.pad_keys[at].key = ["South", "LB+East", "", "RightThumb"][roll(4)].into();
                    last = format!("{} rebound", vm.pad_keys[at].action);
                }
                9 => {
                    let at = roll(vm.pad_presets.len());
                    let (name, rows) = vm.pad_presets[at].clone();
                    last = format!("preset {name}");
                    (vm.pad_preset, vm.pad_keys) = (name.clone(), rows);
                    (vm.pad_matched, vm.pad_base) = (vec![name.clone()], name);
                }
                10 => {
                    vm.gun_view = !vm.gun_view;
                    last = "guns' view".into();
                }
                _ => {
                    match roll(3) {
                        0 => vm.pad_set_view = ["ja", "classic"][roll(2)].into(),
                        1 => vm.pad_kind = ["xbox", "ps5"][roll(2)].into(),
                        _ => vm.pad_playing = !vm.pad_playing,
                    }
                    last = format!("{} {} {}", vm.pad_set_view, vm.pad_kind, vm.pad_playing);
                }
            }
            let pause = [1, 5, 40, 150][roll(4)];
            for frame in 0..pause {
                let now = UiInput {
                    window,
                    dt: 0.016,
                    ..if frame == 0 { input.clone() } else { keys(&[]) }
                };
                let awake = ViewModel {
                    players: vec![format!("{round} {frame}")],
                    ..vm.clone()
                };
                // Once at rest, another binding for one frame, and back.
                let blinks = frame == 90;
                let blinked = blinks.then(|| {
                    let mut blinked = vm.clone();
                    blinked.pad_keys[0].key = "Select".into();
                    blinked.gun_view = !vm.gun_view;
                    blinked
                });
                let seen = blinked.as_ref().unwrap_or(&vm);
                let awake = ViewModel {
                    players: awake.players,
                    ..seen.clone()
                };
                let shown = one.step(&mut assets, seen, &now);
                let full = other.step(&mut others, &awake, &now);
                frames += usize::from(one.resting());
                let what = differs(&shown.layers, &full.layers, &mut pictures).or_else(|| {
                    (format!("{:?}", shown.intents) != format!("{:?}", full.intents))
                        .then(|| format!("{:?}, {:?}", shown.intents, full.intents))
                });
                if other.resting() {
                    wrong.push(format!("{page}: the copy kept awake rested"));
                }
                if let Some(what) = what {
                    wrong.push(format!("{page} {round}.{frame} after {last}: {what}"));
                    break;
                }
            }
        }
        if frames < 500 {
            wrong.push(format!("{page} rested {frames} frames alone"));
        }
        rested.push(format!("{page} {frames}"));
    }
    wrong.truncate(4);
    vec![check(
        "pages_rest_the_same",
        verdict(
            wrong.is_empty(),
            format!("frames at rest: {rested:?}; wrong: {wrong:?}"),
        ),
    )]
}
