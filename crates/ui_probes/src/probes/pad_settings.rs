//! The controller menu's Settings tab (`screens::options`, the page
//! `options_controller` on KOTOR 2's graphics page's layout).

use std::sync::Arc;

use asset_odyssey::font::{Font, Glyph};
use fmt_odyssey::gui::{Border, Control, Gui, Kind, Text};

use super::menus::{keys, root};
use super::paint::{Fake, button};
use super::{Check, check, expect};
use crate::input::{Key, UiInput};
use crate::intent::Intent;
use crate::screen::Stack;
use crate::screens::options::{
    CONTROLLER_PAIRS, CROUCH_TOGGLE, DEVICE_ROW_PAIRED, HELP_NOTE, INPUT_DEVICES, PAD_TYPE,
    PAD_TYPE_BUTTON,
};
use crate::screens::pad_menu;
use crate::vm::ViewModel;

/// The windows the page is checked at.
const SIZES: [(f32, f32); 4] = [
    (1920.0, 1080.0),
    (1280.0, 800.0),
    (1024.0, 768.0),
    (800.0, 600.0),
];

/// KOTOR 2's graphics page's controls that the Settings tab uses, where
/// KOTOR 2's layout has them (800 × 600).
pub(super) fn layout() -> Gui {
    let words = |tag: &str, kind: Kind, rect: [i32; 4], alignment: i32| Control {
        kind,
        text: Some(Text {
            font: "grid".into(),
            alignment,
            ..Text::default()
        }),
        ..button(tag, rect, b"")
    };
    let framed = |control: Control, dimension: i32| Control {
        border: Some(Border {
            edge: "edge".into(),
            corner: "corner".into(),
            fill: "fill".into(),
            dimension,
            ..Border::default()
        }),
        ..control
    };
    // A check box's mark: a picture with no edges, at its row's left.
    let check_box = |tag: &str, top: i32| Control {
        border: Some(Border {
            fill: "uibit_checkbx".into(),
            ..Border::default()
        }),
        selected: Some(Border {
            fill: "uibit_checkbxon".into(),
            ..Border::default()
        }),
        ..words(tag, Kind::CheckBox, [96, top, 280, 28], 18)
    };
    let mut desc = framed(words("LB_DESC", Kind::ListBox, [410, 134, 313, 364], 9), 16);
    desc.proto = Some(Box::new(button("PROTOITEM", [426, 150, 265, 40], b"")));
    let mut gui = root(
        800,
        600,
        vec![
            framed(words("LBL_BAR4", Kind::Label, [78, 134, 318, 294], 18), 4),
            words("LBL_TITLE", Kind::Label, [76, 56, 648, 28], 18),
            words("SLI_GAMMA", Kind::Slider, [96, 161, 280, 28], 18),
            words("LBL_GAMMA", Kind::Label, [96, 138, 280, 24], 18),
            desc,
            framed(
                words("BTN_RESOLUTION", Kind::Button, [78, 435, 318, 28], 18),
                4,
            ),
            check_box("CB_SHADOWS", 262),
            check_box("CB_GRASS", 295),
            check_box("CB_FORCESPEED", 328),
            framed(
                words("BTN_ADVANCED", Kind::Button, [78, 470, 318, 28], 18),
                4,
            ),
            framed(words("BTN_BACK", Kind::Button, [75, 516, 120, 28], 18), 4),
            framed(
                words("BTN_DEFAULT", Kind::Button, [205, 516, 120, 28], 18),
                4,
            ),
        ],
    );
    // Each its own id, as the layout's are.
    for (id, control) in (1..).zip(&mut gui.controls) {
        control.id = id;
    }
    gui
}

/// A font like the game's at a window `scale` times the layout's: its
/// letters as wide as the game's widest measured ("Toggle crouch" is 133
/// pixels across at every size), the narrow ones (i, l, t, I) half as
/// wide, a space six tenths, and its lines 16 pixels apart.
pub(super) fn font(scale: f32) -> Arc<Font> {
    let letter = 133.0 / 12.1 / scale;
    let mut glyphs = vec![
        Glyph {
            uv: [0.0, 0.0, 1.0, 1.0],
            width: letter,
            height: 14.0 / scale,
        };
        256
    ];
    for narrow in *b"iltI" {
        glyphs[usize::from(narrow)].width = letter / 2.0;
    }
    glyphs[usize::from(b' ')].width = letter * 0.6;
    Arc::new(Font {
        texture: "grid".into(),
        glyphs,
        height: 14.0 / scale,
        spacing_r: 0.0,
        spacing_b: 2.0 / scale,
    })
}

fn input(window: (f32, f32)) -> UiInput {
    UiInput {
        window,
        ..keys(&[])
    }
}

/// The page opened at `window` with `font`, after a frame.
fn opened(
    window: (f32, f32),
    font: Arc<Font>,
    vm: &ViewModel,
) -> (Stack, Fake, Option<crate::draw::DrawList>) {
    let mut assets = Fake::new();
    assets.font = font;
    assets.layouts.insert("optgraphics", layout());
    let mut stack = Stack::new(crate::screens::open);
    stack.mark_controls();
    stack.open(pad_menu::SETTINGS, vm);
    stack.step(&mut assets, vm, &input(window));
    let frame = stack.step(&mut assets, vm, &input(window));
    let layer = frame.layers.last().cloned();
    (stack, assets, layer)
}

/// What the page's rows look like at `window`, or what is wrong there.
fn fitted(window: (f32, f32), vm: &ViewModel) -> Result<String, String> {
    // The layout's scale at this window, from a first opening.
    let size = format!("{}x{}", window.0, window.1);
    let (_, _, first) = opened(window, font(1.0), vm);
    let first = first.ok_or(format!("{size}: nothing drawn"))?;
    let scale = window.1 / first.size.1.max(1.0);
    let (_, _, layer) = opened(window, font(scale), vm);
    let layer = layer.ok_or(format!("{size}: nothing drawn"))?;
    let rect = |tag: &str| {
        layer
            .marks
            .iter()
            .find(|mark| mark.tag == tag)
            .map(|mark| mark.rect)
            .ok_or(format!("{size}: no {tag}"))
    };
    let inside = |inner: [f32; 4], outer: [f32; 4]| {
        inner[0] >= outer[0] - 0.5
            && inner[1] >= outer[1] - 0.5
            && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
            && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5
    };
    let boxed = rect("LBL_BAR4")?;
    let mut faults = Vec::new();
    // Look Speed, ADS Look Speed, Look Curve and Stick Dead Zone at the
    // box's top, in turn.
    let mut above = boxed[1];
    for tag in ["SLI_GAMMA", "BTN_ADS", "BTN_CURVE", "BTN_RESOLUTION"] {
        let at = rect(tag)?;
        if !inside(at, boxed) || at[1] < above - 0.5 {
            faults.push(format!(
                "{tag} {at:?} not under the last row ({above}) in the box {boxed:?}"
            ));
        }
        above = at[1] + at[3];
    }
    let mut widths = Vec::new();
    for (left, right) in CONTROLLER_PAIRS {
        let (l, r) = (rect(left)?, rect(right)?);
        widths.push((l[2].round(), r[2].round()));
        if !(inside(l, boxed) && inside(r, boxed)) {
            faults.push(format!(
                "{left} {l:?} or {right} {r:?} outside the box {boxed:?}"
            ));
        }
        if l[1] < above || (l[1] - r[1]).abs() > 0.5 {
            faults.push(format!(
                "{left} {l:?} and {right} {r:?} not a row under the last"
            ));
        }
        above = l[1] + l[3];
        // The gap between the columns, which no words may reach into.
        let gap = r[0] - (l[0] + l[2]);
        for (tag, at, next) in [(left, l, Some(r)), (right, r, None)] {
            let mark = layer.marks.iter().find(|mark| mark.tag == *tag);
            let Some(words) = mark.and_then(|mark| mark.words.first()) else {
                faults.push(format!("{tag}: no words"));
                continue;
            };
            let wide = words.font.measure(&words.bytes);
            let start = words.rect[0] + (words.rect[2] - wide) / 2.0;
            let end = start + wide;
            let mark = at[3] / 2.0 * 0.75;
            let mark_end = at[0] + mark;
            // Clear of its own mark by half the mark, inside its column,
            // and so clear of the next column's mark by the gap.
            let clear = start - mark_end >= mark / 2.0 - 0.5
                && end <= at[0] + at[2] + 0.5
                && next.is_none_or(|next| next[0] - end >= gap - 0.5);
            if !clear || wide > words.rect[2] + 0.5 {
                faults.push(format!(
                    "{tag}: words {start:.1}..{end:.1} in {at:?}, mark to {mark_end:.1}, gap {gap:.1}"
                ));
            }
        }
    }
    // Hold Time under the check boxes, and the controller type the box's
    // last row.
    let hold = rect("BTN_HOLD")?;
    let kind = rect(PAD_TYPE_BUTTON)?;
    // Aim Assist Tuning alone under the box.
    let tuning = rect("BTN_ADVANCED")?;
    if hold[1] < above
        || kind[1] < hold[1] + hold[3]
        || !inside(kind, boxed)
        || tuning[1] < boxed[1] + boxed[3]
    {
        faults.push(format!(
            "the rows end at {above}, Hold Time {hold:?}, the controller type {kind:?}, the box {boxed:?}"
        ));
    }
    // Both rows split alike: evenly at 1024 × 768 and above, unevenly
    // under it.
    let even = widths.iter().all(|(l, r)| (l - r).abs() <= 1.0);
    let alike = widths.windows(2).all(|pair| pair[0] == pair[1]);
    if !alike || even != (window.0 >= 1024.0) {
        faults.push(format!("columns {widths:?}"));
    }
    // The help's line is whole, on at most its two lines, under the help.
    let note = rect(HELP_NOTE)?;
    let help = rect("LB_DESC")?;
    let line = layer
        .marks
        .iter()
        .find(|mark| mark.tag == HELP_NOTE)
        .and_then(|mark| mark.words.first());
    match line {
        Some(words) => {
            let lines = crate::paint::wrap(&words.font, &words.bytes, words.rect[2]);
            let tall = lines.len() as f32 * words.font.line_height();
            if words.bytes != crate::strings::bytes(crate::strings::TAKES_EFFECT_NOW)
                || tall > words.rect[3] + 0.5
                // The help's words end inside its frame's edge (16).
                || note[1] < help[1] + help[3] - 16.0
            {
                faults.push(format!(
                    "the help's line in {} lines over {} in {note:?}, the help {help:?}",
                    lines.len(),
                    words.rect[3]
                ));
            }
        }
        None => faults.push("the help's line has no words".into()),
    }
    if faults.is_empty() {
        Ok(format!("{size} columns {:?}", widths[0]))
    } else {
        Err(format!("{size}: {}", faults.join("; ")))
    }
}

/// The Settings tab's box: at 1920 × 1080, 1280 × 800, 1024 × 768 and
/// 800 × 600, with a font as wide as the game's there:
/// - the box's rows are, from the top: Look Speed, ADS Look Speed, Look
///   Curve, Stick Dead Zone, the check boxes, Hold Time and last the
///   controller type, and Aim Assist Tuning stands under the box;
/// - the four check boxes stand two to a row, inside the
///   box, both rows split alike: in halves at 1024 × 768 and above, and
///   with the left column wider at 800 × 600, where "Toggle crouch" does
///   not fit in half. Every check box's words stay half its mark clear of
///   it, and end inside their column, so the next column's mark is the
///   gap between the columns clear of them;
/// - the help's last line, "Changes take effect immediately.", is whole
///   under the help.
///
/// And at 1280 × 800: Left and Right go between the two check boxes of a
/// row, Up and Down from row to row; the focus starts on Look Speed, and
/// seven presses of Down bring it to the controller type, whose help is
/// then in the help's box and whose Left and Right step it back and on,
/// stopping at the ends; a check box pressed turns over; and
/// Default puts back the page (the controller type among it).
///
/// And at every size, every row's help shows whole lines only
/// (`help_lines`).
pub(super) fn settings_tab() -> Vec<Check> {
    let vm = ViewModel::default();
    let mut fits = Vec::new();
    let mut faults = Vec::new();
    for window in SIZES {
        match fitted(window, &vm) {
            Ok(fit) => fits.push(fit),
            Err(why) => faults.push(why),
        }
    }
    let layout = expect(&faults.join(" | "), faults.is_empty()).map(|()| fits.join(", "));
    vec![
        check("pad_settings_fit", layout),
        check("pad_settings_moves", moves(&vm)),
        check("pad_settings_off_grid", off_grid()),
        check("pad_settings_help_lines", help_lines(&vm)),
        check("pad_settings_device_row", device_row()),
        check("pad_unbound_notice", unbound_notice()),
    ]
}

/// The tab's focus, steps and presses at 1280 × 800 (`settings_tab`).
fn moves(vm: &ViewModel) -> Result<String, String> {
    let window = (1280.0, 800.0);
    let (mut stack, mut assets, _) = opened(window, font(1.0), vm);
    let links = stack.focus_links(vm);
    let to = |from: &str, key: usize| {
        links
            .iter()
            .find(|(tag, _)| tag == from)
            .and_then(|(_, to)| to[key].clone())
            .unwrap_or(String::new())
    };
    // Up, down, left, right.
    let common = [
        ("CB_CROUCH", 3, "CB_SHADOWS"),
        ("CB_SHADOWS", 2, "CB_CROUCH"),
        ("CB_GRASS", 3, "CB_FORCESPEED"),
        ("CB_FORCESPEED", 2, "CB_GRASS"),
        ("CB_CROUCH", 1, "CB_GRASS"),
        ("CB_SHADOWS", 1, "CB_FORCESPEED"),
        ("CB_GRASS", 0, "CB_CROUCH"),
        ("CB_FORCESPEED", 0, "CB_SHADOWS"),
        ("CB_CROUCH", 0, "BTN_RESOLUTION"),
        ("CB_SHADOWS", 0, "BTN_RESOLUTION"),
        ("BTN_ADS", 1, "BTN_CURVE"),
        ("BTN_CURVE", 1, "BTN_RESOLUTION"),
        ("BTN_RESOLUTION", 1, "CB_CROUCH"),
        ("BTN_HOLD", 0, "CB_GRASS"),
        ("CB_GRASS", 1, "BTN_HOLD"),
        ("CB_FORCESPEED", 1, "BTN_HOLD"),
        ("BTN_HOLD", 1, PAD_TYPE_BUTTON),
        (PAD_TYPE_BUTTON, 0, "BTN_HOLD"),
        ("BTN_INPUT", 1, "BTN_ADVANCED"),
        ("SLI_GAMMA", 1, "BTN_ADS"),
    ];
    // The input devices beside the type (`DEVICE_ROW_PAIRED`), or under it.
    let device: &[(&str, usize, &str)] = if DEVICE_ROW_PAIRED {
        &[
            (PAD_TYPE_BUTTON, 3, "BTN_INPUT"),
            ("BTN_INPUT", 2, PAD_TYPE_BUTTON),
            ("BTN_INPUT", 0, "BTN_HOLD"),
            (PAD_TYPE_BUTTON, 1, "BTN_ADVANCED"),
            ("BTN_ADVANCED", 0, PAD_TYPE_BUTTON),
        ]
    } else {
        &[
            (PAD_TYPE_BUTTON, 1, "BTN_INPUT"),
            ("BTN_INPUT", 0, PAD_TYPE_BUTTON),
        ]
    };
    let found: Vec<_> = (common.iter().chain(device))
        .map(|&(from, key, want)| (from, to(from, key), want))
        .collect();
    let wrong: Vec<_> = found.iter().filter(|(_, got, want)| got != want).collect();
    let first = stack.focused().map(str::to_string);
    // The rows Down goes through, one press at a time.
    let mut path = Vec::new();
    for _ in 0..7 {
        stack.step(
            &mut assets,
            vm,
            &UiInput {
                window,
                ..keys(&[Key::Down])
            },
        );
        stack.step(&mut assets, vm, &input(window));
        path.push(stack.focused().unwrap_or("").to_string());
    }
    let down = path.last().cloned();
    let help = stack
        .state_of("LB_DESC", vm)
        .and_then(|state| state.text)
        .is_some_and(|text| text == crate::strings::bytes(crate::strings::PAD_TYPE_HELP));
    let set = |intents: &[Intent]| -> Vec<(String, String)> {
        intents
            .iter()
            .filter_map(|intent| match intent {
                Intent::Setting(key, value) => Some((key.clone(), value.clone())),
                _ => None,
            })
            .collect()
    };
    let pair = |key: &str, value: &str| vec![(key.to_string(), value.to_string())];
    let step = |stack: &mut Stack, assets: &mut Fake, key: Key| {
        let pressed = UiInput {
            window,
            ..keys(&[key])
        };
        set(&stack.step(assets, vm, &pressed).intents)
    };
    // Right and Left step the type, or beside the input devices go to them
    // and back, and A steps the type on.
    let right = step(&mut stack, &mut assets, Key::Right);
    let beside = stack.focused().map(str::to_string);
    let left = step(&mut stack, &mut assets, Key::Left);
    let back = stack.focused().map(str::to_string);
    let pressed = if DEVICE_ROW_PAIRED {
        stack.press(PAD_TYPE_BUTTON);
        set(&stack.step(&mut assets, vm, &input(window)).intents)
    } else {
        right.clone()
    };
    let (want_beside, want_right) = if DEVICE_ROW_PAIRED {
        ("BTN_INPUT", Vec::new())
    } else {
        (PAD_TYPE_BUTTON, pair(PAD_TYPE, "xbox"))
    };
    stack.press("CB_CROUCH");
    let crouch = set(&stack.step(&mut assets, vm, &input(window)).intents);
    stack.press("BTN_DEFAULT");
    let reset = set(&stack.step(&mut assets, vm, &input(window)).intents);
    expect(
        &format!(
            "wrong moves {wrong:?}; first {first:?}, Down through {path:?}, its help {help}; Right {right:?} to {beside:?}, Left {left:?} to {back:?}, pressed {pressed:?}; the crouch box {crouch:?}; Default {reset:?}"
        ),
        wrong.is_empty()
            && first.as_deref() == Some("SLI_GAMMA")
            && down.as_deref() == Some(PAD_TYPE_BUTTON)
            && help
            && right == want_right
            && beside.as_deref() == Some(want_beside)
            && back.as_deref() == Some(PAD_TYPE_BUTTON)
            && pressed == pair(PAD_TYPE, "xbox")
            && left.is_empty()
            && crouch == pair(CROUCH_TOGGLE, "true")
            && reset == pair("reset", pad_menu::SETTINGS),
    )
    .map(|()| "pairs side by side, rows up and down, the type stepped, a box turned, Default".into())
}

/// Each row's help, the focus brought to it from the top (`walk`), shows
/// whole lines only at every size: no letter is cut through at the help's
/// foot, over "Changes take effect immediately.", however long the help
/// is (`ListView::whole_lines`). Each size reports the rows whose help
/// scrolls, so it is seen to be checked where it matters.
fn help_lines(vm: &ViewModel) -> Result<String, String> {
    let mut faults = Vec::new();
    let mut seen = Vec::new();
    for window in SIZES {
        let size = format!("{}x{}", window.0, window.1);
        let (_, _, first) = opened(window, font(1.0), vm);
        let Some(first) = first else {
            faults.push(format!("{size}: nothing drawn"));
            continue;
        };
        let scale = window.1 / first.size.1.max(1.0);
        let (mut stack, mut assets, layer) = opened(window, font(scale), vm);
        let mut layer = layer;
        let mut long = 0;
        // Down to the controller type, Right to the input devices beside it
        // (`DEVICE_ROW_PAIRED`; on a row each, Right steps the type), and
        // Down on under the box.
        let walk = [[Key::Down; 7].as_slice(), &[Key::Right], &[Key::Down; 4]].concat();
        for &key in &walk {
            let Some(drawn) = layer.as_ref() else { break };
            let help = drawn.marks.iter().find(|mark| mark.tag == "LB_DESC");
            let Some(help) = help.map(|mark| mark.rect) else {
                faults.push(format!("{size}: no help"));
                break;
            };
            let inside = |rect: [f32; 4]| {
                rect[0] >= help[0] - 0.5
                    && rect[0] + rect[2] <= help[0] + help[2] + 0.5
                    && rect[1] < help[1] + help[3]
            };
            let mut cut = 0;
            let mut clipped = false;
            for quad in drawn.quads.iter().filter(|quad| inside(quad.rect)) {
                let Some(clip) = quad.clip else { continue };
                let (top, bottom, end) =
                    (quad.rect[1], quad.rect[1] + quad.rect[3], clip[1] + clip[3]);
                clipped |= bottom > end + 0.01;
                if top < end - 0.01 && bottom > end + 0.01 {
                    cut += 1;
                }
            }
            long += usize::from(clipped);
            if cut > 0 {
                faults.push(format!(
                    "{size}: {cut} letters cut through on {:?}'s help",
                    stack.focused()
                ));
            }
            stack.step(
                &mut assets,
                vm,
                &UiInput {
                    window,
                    ..keys(&[key])
                },
            );
            layer = stack
                .step(&mut assets, vm, &input(window))
                .layers
                .last()
                .cloned();
        }
        seen.push(format!("{size} {long} long"));
    }
    let long = seen.iter().any(|seen| !seen.ends_with(" 0 long"));
    expect(
        &format!("{} ({})", faults.join("; "), seen.join(", ")),
        faults.is_empty() && long,
    )
    .map(|()| format!("whole lines ({})", seen.join(", ")))
}

/// The controller type and the input devices on one row, half of it each
/// (`DEVICE_ROW_PAIRED`), at every size: inside the box, side by side on
/// the type's row, the gap of the check boxes' columns apart, and every
/// value of both shown whole on one line in one of its forms (its words
/// or a shorter form, none cut). Reports each value's words at 800 × 600.
fn device_row() -> Result<String, String> {
    if !DEVICE_ROW_PAIRED {
        return Ok("on a row each".into());
    }
    let mut faults = Vec::new();
    let mut small = Vec::new();
    let types = ["auto", "xbox", "ps5", "ps4", "deck", "steam", "nintendo"];
    let inputs = ["auto", "pad", "keys"];
    let values = (types
        .iter()
        .map(|value| (PAD_TYPE, PAD_TYPE_BUTTON, *value)))
    .chain(
        inputs
            .iter()
            .map(|value| (INPUT_DEVICES, "BTN_INPUT", *value)),
    );
    let values: Vec<_> = values.collect();
    for window in SIZES {
        let size = format!("{}x{}", window.0, window.1);
        let (_, _, first) = opened(window, font(1.0), &ViewModel::default());
        let Some(first) = first else {
            faults.push(format!("{size}: nothing drawn"));
            continue;
        };
        let scale = window.1 / first.size.1.max(1.0);
        for &(key, tag, value) in &values {
            let mut vm = ViewModel::default();
            vm.settings.insert(key.into(), value.into());
            let (stack, _, layer) = opened(window, font(scale), &vm);
            let Some(layer) = layer else {
                faults.push(format!("{size}: nothing drawn"));
                continue;
            };
            let mark = |tag: &str| layer.marks.iter().find(|mark| mark.tag == tag);
            let (Some(kind), Some(input), Some(boxed), Some(hold)) = (
                mark(PAD_TYPE_BUTTON),
                mark("BTN_INPUT"),
                mark("LBL_BAR4"),
                mark("BTN_HOLD"),
            ) else {
                faults.push(format!("{size}: a row missing"));
                continue;
            };
            let (k, i, b) = (kind.rect, input.rect, boxed.rect);
            let gap = i[0] - (k[0] + k[2]);
            let row = (k[1] - i[1]).abs() <= 0.5
                && k[1] >= hold.rect[1] + hold.rect[3]
                && k[0] >= b[0]
                && i[0] + i[2] <= b[0] + b[2] + 0.5
                && (k[2] - i[2]).abs() <= 2.5
                && gap > 0.0
                && k[1] + k[3] <= b[1] + b[3] + 0.5;
            if !row {
                faults.push(format!(
                    "{size}: the type {k:?} and the devices {i:?} in {b:?}"
                ));
            }
            let at = mark(tag).unwrap_or(kind);
            // Its words, if on one line in its box.
            let shown = (at.words.first())
                .filter(|words| words.font.measure(&words.bytes) <= words.rect[2] + 0.5)
                .map(|words| words.bytes.clone());
            let forms = stack.state_of(tag, &vm).map(|state| {
                let mut forms = state.shorter.clone();
                forms.extend(state.text);
                forms
            });
            let whole = shown.as_ref().zip(forms.as_ref());
            match whole {
                Some((shown, forms)) if forms.contains(shown) => {
                    if window == (800.0, 600.0) {
                        small.push(String::from_utf8_lossy(shown).into_owned());
                    }
                }
                _ => faults.push(format!(
                    "{size}: {tag} at {value} shows {:?}",
                    shown.map(|shown| String::from_utf8_lossy(&shown).into_owned())
                )),
            }
        }
    }
    expect(&faults.join("; "), faults.is_empty())
        .map(|()| format!("side by side, whole; at 800x600 {small:?}"))
}

/// The controller menu opened from the options after an update left
/// actions without a button (`pad_menu::UNBOUND_NOTICE`): the box that says
/// so opens over it, naming them as the Bindings list does, and the
/// setting is emptied, so it shows once. With nothing listed the menu
/// opens alone; with only names the list does not have, no box opens but
/// the setting is emptied all the same.
fn unbound_notice() -> Result<String, String> {
    use crate::screens::pad_menu::{
        LAYOUT, UNBOUND_BOX, UNBOUND_NOTICE, open_with_notice, unbound_labels,
    };
    let row = |action: &str, label: &str| crate::vm::KeyRow {
        action: action.into(),
        label: label.into(),
        ..crate::vm::KeyRow::default()
    };
    let with = |listed: &str| {
        let mut vm = ViewModel {
            // A mod's row may have no settings name: an emptied list names
            // none.
            pad_keys: vec![
                row("next_feat", "Next feat attack"),
                row("map", "Map"),
                row("", "A mod's action"),
            ],
            ..ViewModel::default()
        };
        vm.settings.insert(UNBOUND_NOTICE.into(), listed.into());
        vm
    };
    let cleared = Intent::Setting(UNBOUND_NOTICE.into(), String::new());
    let listed = with("next_feat,map");
    let both = open_with_notice(LAYOUT, &listed);
    let none = open_with_notice(LAYOUT, &with(""));
    let unknown = open_with_notice(LAYOUT, &with("gone"));
    let words = crate::screens::open(UNBOUND_BOX, &listed)
        .map(|screen| {
            let control = super::paint::button("LB_MESSAGE", [0, 0, 100, 100], b"");
            screen.state(&control, &listed)
        })
        .and_then(|state| {
            state
                .text
                .or_else(|| state.list.map(|list| list.rows[0].text.clone()))
        })
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let want =
        "After the update, Next feat attack and Map have no button. Bind them on the Bindings tab.";
    expect(
        &format!("opened {both:?}, with none {none:?}, with an unknown {unknown:?}; labels {:?}; words {words:?}", unbound_labels(&listed)),
        both == [Intent::Open(LAYOUT), Intent::Open(UNBOUND_BOX), cleared.clone()]
            && none == [Intent::Open(LAYOUT)]
            && unknown == [Intent::Open(LAYOUT), cleared]
            && words.as_deref() == Some(want),
    )
    .map(|()| format!("the box over the menu once: {want:?}"))
}

/// A number the rows do not list, as a hand-edited file or an older build
/// writes it, shows as the row nearest it, as the game plays it, and not
/// as the row's default: `0.50` is ADS Look Speed's 50%, `0.10` the dead
/// zone's 10%, `212` Hold Time's 200 ms and `9000` its 500 ms (the game
/// holds it there). A word that is no number shows the default.
fn off_grid() -> Result<String, String> {
    let shown = |key: &str, value: &str, tag: &str| {
        let mut vm = ViewModel::default();
        vm.settings.insert(key.into(), value.into());
        let (stack, _, _) = opened((1280.0, 800.0), font(1.0), &vm);
        super::pad_presets::words(&stack, tag, &vm)
    };
    let got = [
        shown(crate::screens::options::ADS_SENSITIVITY, "0.50", "BTN_ADS"),
        shown("pad.deadzone", "0.10", "BTN_RESOLUTION"),
        shown(crate::screens::options::HOLD_TIME, "212", "BTN_HOLD"),
        shown(crate::screens::options::HOLD_TIME, "9000", "BTN_HOLD"),
        shown(crate::screens::options::HOLD_TIME, "soon", "BTN_HOLD"),
    ];
    let ends = |words: &str, end: &str| words.ends_with(end);
    expect(
        &format!("rows {got:?}"),
        ends(&got[0], "50%")
            && ends(&got[1], "10%")
            && ends(&got[2], "200 ms")
            && ends(&got[3], "500 ms")
            && ends(&got[4], "200 ms"),
    )
    .map(|()| format!("rows {got:?}"))
}
