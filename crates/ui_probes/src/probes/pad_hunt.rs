//! Bugs found testing the controller menu and Mouse and Keyboard, each
//! checked here so that it stays fixed.

use super::menus::keys;
use super::pad_pending::{pending, saved};
use super::pad_presets::{layouts, top};
use super::pad_sections::{raw, verdict};
use super::paint::Fake;
use super::{Check, check};
use crate::input::{Key, UiInput};
use crate::intent::Intent;
use crate::screen::Stack;
use crate::screens::{pad_menu, pad_presets};
use crate::vm::ViewModel;

/// The stack with `screen` open on `vm`, a frame taken.
fn open(screen: &str, vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(screen, vm);
    stack.step(assets, vm, &keys(&[]));
    stack
}

/// `seconds` of quiet frames, a tenth of a second each.
fn wait(stack: &mut Stack, vm: &ViewModel, assets: &mut Fake, seconds: f32) {
    let mut left = seconds;
    while left > 0.0 {
        stack.step(
            assets,
            vm,
            &UiInput {
                dt: left.min(0.1),
                ..keys(&[])
            },
        );
        left -= 0.1;
    }
}

/// Mouse and Keyboard's Settings tab shows the mouse's sensitivity as the
/// game reads it (`Settings::mouse`): a hand-edited file's "NaN" or
/// "fast" as the default, halfway, and 7 as the most, 1.
pub(super) fn mouse_sensitivity_read() -> Vec<Check> {
    use crate::screens::key_mapping::MOUSE;
    let mut assets = Fake::new();
    super::menus::keymap_layouts(&mut assets);
    let shown: Vec<(String, Option<f32>)> = ["NaN", "fast", "7", "-inf", "0.25"]
        .into_iter()
        .map(|value| {
            let mut vm = ViewModel::default();
            vm.settings.insert("mouse.sensitivity".into(), value.into());
            let stack = open(MOUSE, &vm, &mut assets);
            let slider = stack
                .state_of("SLI_MOUSESEN", &vm)
                .and_then(|state| state.value);
            (value.to_string(), slider)
        })
        .collect();
    let want = [0.5, 0.5, 1.0, 0.0, 0.25];
    let ok = shown
        .iter()
        .zip(want)
        .all(|((_, got), want)| got.is_some_and(|got| (got - want).abs() < 1e-4));
    vec![check(
        "keys_mouse_sensitivity_read",
        verdict(ok, format!("{shown:?}")),
    )]
}

/// The centre of `tag` on the top screen, in the probes' window as the
/// screen is drawn and hit there (a layout of another size is scaled).
fn centre(stack: &Stack, tag: &str) -> Option<[f32; 2]> {
    stack.middle_of(tag, keys(&[]).window)
}

/// A click at `at`, then a quiet frame.
fn click(stack: &mut Stack, vm: &ViewModel, assets: &mut Fake, at: [f32; 2]) -> Vec<Intent> {
    let mut intents = stack
        .step(
            assets,
            vm,
            &UiInput {
                pointer: Some(at),
                moved: true,
                click: true,
                held: true,
                ..keys(&[])
            },
        )
        .intents;
    intents.extend(
        stack
            .step(
                assets,
                vm,
                &UiInput {
                    pointer: Some(at),
                    ..keys(&[])
                },
            )
            .intents,
    );
    intents
}

/// On the Bindings tab a click outside the open section dropdown closes
/// it, as in the Layout tab's picker, and so does a click on its box:
/// a mouse player who opened it by a click can shut it by one.
pub(super) fn dropdown_click_outside() -> Vec<Check> {
    use crate::screens::section_filter;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_sections_click_outside", Err(why))];
    }
    let vm = super::pad_presets::view("default");
    let mut results = Vec::new();
    for spot in ["LST_MATCHES", section_filter::BOX] {
        let mut stack = open(pad_menu::BINDINGS, &vm, &mut assets);
        stack.click_row(section_filter::BOX, 0);
        stack.step(&mut assets, &vm, &keys(&[]));
        let opened = super::pad_sections::filter(&stack, &vm).1;
        let at = centre(&stack, spot);
        let intents = at.map(|at| click(&mut stack, &vm, &mut assets, at));
        let open = super::pad_sections::filter(&stack, &vm).1;
        results.push((
            spot,
            opened,
            at.is_some(),
            open,
            top(&stack),
            intents.map_or(0, |i| i.len()),
        ));
    }
    vec![check(
        "pad_sections_click_outside",
        verdict(
            results.iter().all(|(_, opened, at, open, on, _)| {
                *opened && *at && !*open && *on == pad_menu::BINDINGS
            }),
            format!("{results:?}"),
        ),
    )]
}

/// The picker's soft rule (`pad_presets::pick_rule`): present while the
/// picker is open, under its last row shown and over its words' first
/// line, touching neither, and as wide as its rows; the words still end
/// inside the picker's box.
pub(super) fn picker_rule() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_picker_rule", Err(why))];
    }
    let vm = super::pad_presets::view("default");
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    let closed = stack
        .layout_shown()
        .map(|gui| pad_presets::pick_rules(gui, 1.0))
        .filter(|rules| !rules.is_empty())
        .filter(|_| {
            stack
                .state_of(pad_presets::PICKS, &vm)
                .is_some_and(|state| !state.hidden)
        });
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row("LST_EDIT", 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let Some(gui) = stack.layout_shown() else {
        return vec![check("pad_picker_rule", Err("no layout".into()))];
    };
    let rules = pad_presets::pick_rules(gui, 1.0);
    let (upper, rule) = (rules.first().copied(), rules.get(1).copied());
    let head = gui.find(pad_presets::HEAD).map(|head| head.extent);
    let filter = gui
        .find(crate::screens::section_filter::BOX)
        .map(|filter| filter.extent);
    let upper_ok = match (upper, head, filter) {
        (Some([_, top, _, tall]), Some(head), Some(filter)) => {
            top > (head.top + head.height) as f32 && top + tall < filter.top as f32
        }
        _ => false,
    };
    let list = gui.find(pad_presets::PICKS).map(|list| {
        let proto = list.proto.as_deref().map(|proto| proto.extent);
        (list.extent, proto)
    });
    let note = gui.find(pad_presets::NOTE).map(|note| {
        let down = note
            .proto
            .as_deref()
            .map_or(0, |proto| (proto.extent.top - note.extent.top).max(0));
        (note.extent.top + down, note.extent.top + note.extent.height)
    });
    let panel = gui
        .find("LBL_EDIT_BOX")
        .or_else(|| gui.find("LST_EDIT_BOX"))
        .map(|b| b.extent);
    let ok = match (rule, list, note) {
        (Some([left, top, wide, tall]), Some((list, Some(proto))), Some((words, _))) => {
            let foot = (list.top + list.height) as f32;
            top > foot
                && top + tall < words as f32
                && tall > 0.0
                && left >= proto.left as f32
                && wide > (proto.width as f32) * 0.8
        }
        _ => false,
    };
    vec![check(
        "pad_picker_rule",
        verdict(
            ok && upper_ok && rules.len() == 2 && closed.is_none(),
            format!(
                "upper {upper:?} head {head:?} filter {filter:?}; rule {rule:?}, list {list:?}, note top/bottom {note:?}, panel {panel:?}, closed {closed:?}"
            ),
        ),
    )]
}

/// The hints as "Buttons: words".
pub(super) fn hinted(stack: &Stack, vm: &ViewModel, assets: &mut Fake) -> Vec<String> {
    stack
        .hints(assets, vm)
        .iter()
        .map(|hint| {
            format!(
                "{}: {}",
                hint.buttons.join("+"),
                String::from_utf8_lossy(&hint.words)
            )
        })
        .collect()
}

/// While the section filter's dropdown is open the hints name only what
/// works there: not the triggers' section jumps, which wait for it to
/// close. On the Bindings tab (with edits) and in the picker.
pub(super) fn dropdown_hints() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_sections_open_hints", Err(why))];
    }
    let vm = saved();
    let two = vm.pad_customs[1].clone();
    let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
    let mut stack = open(pad_menu::BINDINGS, &with, &mut assets);
    let shut = hinted(&stack, &with, &mut assets);
    super::pad_sections::tap(&mut stack, &with, &mut assets);
    let bindings = hinted(&stack, &with, &mut assets);
    let plain = super::pad_presets::view("default");
    let mut stack = open(pad_presets::NAME, &plain, &mut assets);
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &plain, &keys(&[]));
    stack.click_row("LST_EDIT", 0);
    stack.step(&mut assets, &plain, &keys(&[]));
    super::pad_sections::tap(&mut stack, &plain, &mut assets);
    let picker = hinted(&stack, &plain, &mut assets);
    let named = |hints: &[String], words: &str| hints.iter().any(|hint| hint.contains(words));
    vec![check(
        "pad_sections_open_hints",
        verdict(
            named(&shut, "Section")
                && !named(&bindings, "LeftTrigger2")
                && named(&bindings, "Sections")
                && !named(&picker, "LeftTrigger2")
                && named(&picker, "Sections"),
            format!("shut {shut:?}; open {bindings:?}; picker open {picker:?}"),
        ),
    )]
}

/// A control the pointer rests on that hides while a box stands over it
/// (the Bindings tab's Restore, once the question restored the preset)
/// never takes the focus back when a key is pressed: the focus moves
/// from a control that shows.
pub(super) fn hover_hidden() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_hover_hidden", Err(why))];
    }
    let vm = saved();
    let mut modified = vm.clone();
    modified.pad_preset = String::new();
    modified.pad_matched = Vec::new();
    // From LT Block: Custom bindings from Default have no Restore beside
    // Default (review T11).
    modified.pad_base = "lt_block".into();
    let mut stack = open(pad_menu::BINDINGS, &modified, &mut assets);
    let Some(at) = stack.middle_of("BTN_Discard", (800.0, 600.0)) else {
        return vec![check("pad_hover_hidden", Err("no Discard".into()))];
    };
    stack.step(
        &mut assets,
        &modified,
        &UiInput {
            pointer: Some(at),
            moved: true,
            ..keys(&[])
        },
    );
    let hovered = stack.focused().map(str::to_string);
    // The pointer on Restore, and a click on it.
    stack.step(
        &mut assets,
        &modified,
        &UiInput {
            pointer: Some(at),
            click: true,
            held: true,
            ..keys(&[])
        },
    );
    stack.step(
        &mut assets,
        &modified,
        &UiInput {
            pointer: Some(at),
            ..keys(&[])
        },
    );
    let asked = top(&stack);
    // Yes: the preset is restored, and the bindings match it again.
    stack.press("BTN_OK");
    stack.step(
        &mut assets,
        &modified,
        &UiInput {
            pointer: Some(at),
            ..keys(&[])
        },
    );
    let restored = vm.clone();
    stack.step(
        &mut assets,
        &restored,
        &UiInput {
            pointer: Some(at),
            ..keys(&[])
        },
    );
    let rest = stack.focused().map(str::to_string);
    let rest_hidden = rest
        .as_deref()
        .is_some_and(|tag| stack.hidden(tag, &restored));
    let mut seen = vec![(rest.or_else(|| Some("none".into())), rest_hidden)];
    for key in [Key::Down, Key::Up, Key::Down] {
        stack.step(
            &mut assets,
            &restored,
            &UiInput {
                pointer: Some(at),
                ..keys(&[key])
            },
        );
        let focus = stack.focused().map(str::to_string);
        let hidden = focus
            .as_deref()
            .is_some_and(|tag| stack.hidden(tag, &restored));
        seen.push((focus, hidden));
    }
    vec![check(
        "pad_hover_hidden",
        verdict(
            hovered.as_deref() == Some("BTN_Discard")
                && asked == pad_presets::CONFIRM
                && seen
                    .iter()
                    .all(|(focus, hidden)| focus.is_some() && !hidden),
            format!("hovered {hovered:?} at {at:?}, asked {asked:?}, then {seen:?}"),
        ),
    )]
}

/// Y let go in the picker opens its section filter only where Y went down
/// in the picker: Y held on the page, a callout's panel and its picker
/// opened meanwhile (A, or the mouse), and Y let go then opens nothing.
/// A tap of Y in the picker still opens it.
pub(super) fn picker_y_from_page() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_sections_y_from_page", Err(why))];
    }
    let vm = super::pad_presets::view("default");
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    stack.step(&mut assets, &vm, &raw(&[pad_menu::Y_DOWN]));
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row("LST_EDIT", 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    let picking = stack
        .state_of(pad_presets::PICKS, &vm)
        .is_some_and(|state| !state.hidden);
    stack.step(&mut assets, &vm, &raw(&[pad_menu::Y_UP]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_release = super::pad_sections::filter(&stack, &vm).1;
    super::pad_sections::tap(&mut stack, &vm, &mut assets);
    let after_tap = super::pad_sections::filter(&stack, &vm).1;
    vec![check(
        "pad_sections_y_from_page",
        verdict(
            picking && !after_release && after_tap,
            format!(
                "picker open {picking}; Y let go there: dropdown {after_release}; a tap: {after_tap}"
            ),
        ),
    )]
}

/// The words of the Bindings tab's list row whose words are `label`, and
/// its colour.
fn binding_row(stack: &Stack, vm: &ViewModel, label: &str) -> Option<Option<[f32; 3]>> {
    let state = stack.state_of("LST_EventList", vm)?;
    let rows = state.list?.rows;
    rows.into_iter()
        .find(|row| row.text == label.as_bytes())
        .map(|row| row.tint)
}

/// Every setting set by a frame of `stack` (with keys `pressed`), and the
/// next quiet one.
fn sets(
    stack: &mut Stack,
    vm: &ViewModel,
    assets: &mut Fake,
    pressed: &[Key],
) -> Vec<(String, String)> {
    let mut intents = stack.step(assets, vm, &keys(pressed)).intents;
    intents.extend(stack.step(assets, vm, &keys(&[])).intents);
    (intents.into_iter())
        .filter_map(|intent| match intent {
            Intent::Setting(key, value) => Some((key, value)),
            _ => None,
        })
        .collect()
}

/// The Layout tab and the controller's Bindings tab are one editor: the
/// edits not yet saved, the preset shown, the buttons and what leaving
/// asks are the same on both.
/// - An edit shows on both: the drawing's page is the Custom bindings',
///   and the list's first line says "Using: Custom bindings (based on ...)", and the list draws the edited row in the
///   accent colour, as the drawing does its callout.
/// - Save, Discard changes and Default read the same on both tabs, and the
///   Layout tab has Default too.
/// - A step of the Layout tab's pages tells the game the page shown
///   (`PAD_PAGE`), and the Bindings tab shows that preset: its name, its
///   bindings (in the presets' colour where they differ from Default's)
///   and Apply, which applies it.
/// - The Layout tab opens again on that page.
/// - Back asks the one question on both tabs: about the edits waiting for
///   Save, and about bindings that match no preset.
pub(super) fn connected() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_tabs_connected", Err(why))];
    }
    let words = super::pad_presets::words;
    let vm = saved();
    let default_rows = vm.pad_presets[0].1.clone();
    let with = pending(&vm, "default", &default_rows, &[("jump", "")]);
    let jump_label = with
        .pad_keys
        .iter()
        .find(|row| row.action == "jump")
        .map(|row| row.label.clone())
        .unwrap_or_else(String::new);
    let mut out = Vec::new();

    // One edit waiting for Save, seen on both tabs.
    let mut layout = open(pad_presets::NAME, &with, &mut assets);
    let layout_words = (
        words(&layout, "BTN_APPLY", &with),
        shown_named(&layout, "BTN_DEFAULT", &with),
        words(&layout, "BTN_DELETE", &with),
        words(&layout, "LBL_NAME", &with),
    );
    let mut bindings = open(pad_menu::BINDINGS, &with, &mut assets);
    let bindings_words = (
        words(&bindings, "BTN_Accept", &with),
        shown_named(&bindings, "BTN_Default", &with),
        words(&bindings, "BTN_Discard", &with),
        crate::screens::key_mapping::matches_row(&with),
    );
    let jump = binding_row(&bindings, &with, &jump_label);
    out.push(check(
        "pad_tabs_connected_edit",
        verdict(
            layout_words.0 == bindings_words.0
                && layout_words.1.0
                && bindings_words.1.0
                && layout_words.2 == bindings_words.2
                && layout_words.3 == "Custom bindings"
                && bindings_words.3 == "Custom bindings (based on Default)"
                && jump == Some(Some(crate::paint::accent())),
            format!(
                "Layout {layout_words:?}, Bindings {bindings_words:?}, Jump ({jump_label:?}) drawn {jump:?}"
            ),
        ),
    ));

    // Back: the one question, the same on both.
    layout.press("BTN_BACK");
    layout.step(&mut assets, &with, &keys(&[]));
    bindings.press("BTN_Cancel");
    bindings.step(&mut assets, &with, &keys(&[]));
    let modified = ViewModel {
        pad_matched: Vec::new(),
        pad_preset: String::new(),
        pad_base: "default".into(),
        pad_unsaved: true,
        ..vm.clone()
    };
    let mut layout_mod = open(pad_presets::NAME, &modified, &mut assets);
    let mut bindings_mod = open(pad_menu::BINDINGS, &modified, &mut assets);
    layout_mod.press("BTN_BACK");
    layout_mod.step(&mut assets, &modified, &keys(&[]));
    bindings_mod.press("BTN_Cancel");
    bindings_mod.step(&mut assets, &modified, &keys(&[]));
    let asked = [
        top(&layout),
        top(&bindings),
        top(&layout_mod),
        top(&bindings_mod),
    ];
    out.push(check(
        "pad_tabs_connected_back",
        verdict(
            asked[0] == asked[1]
                && asked[2] == asked[3]
                && asked[0] != pad_presets::NAME
                && asked[2] != pad_presets::NAME,
            format!("Back with edits: Layout {}, Bindings {}; with bindings of no preset: Layout {}, Bindings {}", asked[0], asked[1], asked[2], asked[3]),
        ),
    ));

    // Default on the Layout tab asks, as on the Bindings tab, on a page
    // whose bindings are not Default's already (Default greys there).
    let other = ViewModel {
        pad_preset: "lt_block".into(),
        pad_matched: vec!["lt_block".into()],
        ..vm.clone()
    };
    let mut layout = open(pad_presets::NAME, &other, &mut assets);
    layout.press("BTN_DEFAULT");
    layout.step(&mut assets, &other, &keys(&[]));
    let mut bindings = open(pad_menu::BINDINGS, &other, &mut assets);
    bindings.press("BTN_Default");
    bindings.step(&mut assets, &other, &keys(&[]));
    out.push(check(
        "pad_tabs_connected_default",
        verdict(
            top(&layout) == pad_presets::CONFIRM && top(&bindings) == pad_presets::CONFIRM,
            format!(
                "Default: Layout {}, Bindings {}",
                top(&layout),
                top(&bindings)
            ),
        ),
    ));

    // A step of the Layout tab's pages, told to the game; the Bindings tab
    // shows that preset, and the Layout tab opens on it again.
    let mut layout = open(pad_presets::NAME, &vm, &mut assets);
    let mut told = sets(&mut layout, &vm, &mut assets, &[]);
    for _ in 0..3 {
        told.extend(sets(&mut layout, &vm, &mut assets, &[Key::NextPage]));
    }
    let pages: Vec<&String> = (told.iter())
        .filter(|(key, _)| key == crate::screens::key_mapping::PAD_PAGE)
        .map(|(_, value)| value)
        .collect();
    let browsed = ViewModel {
        pad_page: "custom_2".into(),
        ..vm.clone()
    };
    let mut bindings = open(pad_menu::BINDINGS, &browsed, &mut assets);
    let shown = (
        crate::screens::key_mapping::matches_row(&browsed),
        words(&bindings, "BTN_Accept", &browsed),
    );
    let crouch_label = browsed
        .pad_keys
        .iter()
        .find(|row| row.action == "crouch")
        .map(|row| row.label.clone())
        .unwrap_or_else(String::new);
    let crouch = binding_row(&bindings, &browsed, &crouch_label);
    bindings.press("BTN_Accept");
    let applied =
        super::pad_presets::set(&bindings.step(&mut assets, &browsed, &keys(&[])).intents);
    let reopened = open(pad_presets::NAME, &browsed, &mut assets);
    let reopened_name = words(&reopened, "LBL_NAME", &browsed);
    let two_title =
        crate::screens::key_mapping::preset_title(&browsed, "custom_2").unwrap_or_else(String::new);
    out.push(check(
        "pad_tabs_connected_page",
        verdict(
            pages.last().map(|page| page.as_str()) == Some("custom_2")
                && shown.0.contains(&two_title)
                && !shown.0.contains("(modified)")
                && shown.1 == "Apply"
                && crouch == Some(Some(pad_presets::preset_tint(&browsed)))
                && applied.contains(&("pad.preset".to_string(), "custom_2".to_string()))
                && reopened_name.contains(&two_title),
            format!(
                "told {pages:?}; Bindings on custom_2: {shown:?}, Crouch drawn {crouch:?}, A sets {applied:?}; Layout opens on {reopened_name:?} ({two_title})"
            ),
        ),
    ));
    out
}

/// Whether `tag` shows on the top screen, and its words.
fn shown_named(stack: &Stack, tag: &str, vm: &ViewModel) -> (bool, String) {
    let shown = stack.state_of(tag, vm).is_some_and(|state| !state.hidden);
    (shown, super::pad_presets::words(stack, tag, vm))
}

/// The settings a press of `tag` sets, the frame it is pressed and the next.
fn pressed_sets(
    stack: &mut Stack,
    vm: &ViewModel,
    assets: &mut Fake,
    tag: &str,
) -> Vec<(String, String)> {
    stack.press(tag);
    sets(stack, vm, assets, &[])
        .into_iter()
        .filter(|(key, _)| key != crate::screens::key_mapping::PAD_PAGE)
        .collect()
}

/// The save flow, the same on the Layout and Bindings tabs:
/// - A built-in preset's modified page has one save button, Save as new,
///   which saves the bindings into the first empty slot (a gap before a
///   saved slot first), which they then match.
/// - With every slot full Save as new preset is not greyed, and a press
///   of it saves nothing and opens the box saying to delete a preset
///   (`pad_presets::FULL_BOX`), on both tabs; its OK closes it.
/// - Custom bindings from a saved preset have Update, which asks before it
///   replaces that preset, and Save as new beside it.
/// - Once saved, both tabs show the slot: its page, Active, and "Using:"
///   its name.
pub(super) fn save_flow() -> Vec<Check> {
    use crate::screens::key_mapping::{PAD_PRESET_SAVE, matches_row};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_save_flow", Err(why))];
    }
    let words = super::pad_presets::words;
    let base = saved();
    let default_rows = base.pad_presets[0].1.clone();
    let saves = |slot: &str| vec![(PAD_PRESET_SAVE.to_string(), slot.to_string())];
    let mut out = Vec::new();
    // Built-in, slots #1 and #2 taken: Save as new into #3, on both tabs.
    let with = pending(&base, "default", &default_rows, &[("jump", "")]);
    let mut layout = open(pad_presets::NAME, &with, &mut assets);
    let layout_words = (
        words(&layout, "BTN_APPLY", &with),
        shown_named(&layout, "BTN_SAVENEW", &with).0,
    );
    let layout_sets = pressed_sets(&mut layout, &with, &mut assets, "BTN_APPLY");
    let mut bindings = open(pad_menu::BINDINGS, &with, &mut assets);
    let bindings_words = (
        words(&bindings, "BTN_Accept", &with),
        shown_named(&bindings, "BTN_SaveNew", &with).0,
    );
    let bindings_sets = pressed_sets(&mut bindings, &with, &mut assets, "BTN_Accept");
    // A gap, #1 empty and #2 taken: still after the last.
    let mut gap = with.clone();
    gap.pad_customs[0] = Vec::new();
    let mut gapped = open(pad_presets::NAME, &gap, &mut assets);
    let gap_sets = pressed_sets(&mut gapped, &gap, &mut assets, "BTN_APPLY");
    out.push(check(
        "pad_save_flow_built_in",
        verdict(
            layout_words == ("Save as new preset".to_string(), false)
                && bindings_words == layout_words
                && layout_sets == saves("custom_3")
                && bindings_sets == saves("custom_3")
                && gap_sets == saves("custom_3"),
            format!(
                "Layout {layout_words:?} sets {layout_sets:?}; Bindings {bindings_words:?} sets {bindings_sets:?}; with #1 empty {gap_sets:?}"
            ),
        ),
    ));
    // Every slot full: Save as new opens the box, saving nothing.
    let mut full = with.clone();
    full.pad_customs = vec![default_rows.clone(); crate::screens::key_mapping::PAD_CUSTOM_MAX];
    let mut tabs = Vec::new();
    for (screen, button) in [
        (pad_presets::NAME, "BTN_APPLY"),
        (pad_menu::BINDINGS, "BTN_Accept"),
    ] {
        let mut stack = open(screen, &full, &mut assets);
        let label = words(&stack, button, &full);
        let greyed = stack
            .state_of(button, &full)
            .is_some_and(|state| state.look.greyed);
        let pressed = pressed_sets(&mut stack, &full, &mut assets, button);
        stack.step(&mut assets, &full, &keys(&[]));
        let boxed = top(&stack);
        let told = super::pad_presets::message(&stack, &full) + &words(&stack, "LB_MESSAGE", &full);
        let sets = pressed_sets(&mut stack, &full, &mut assets, "BTN_OK");
        stack.step(&mut assets, &full, &keys(&[]));
        tabs.push((
            screen,
            label,
            greyed,
            pressed,
            boxed,
            told,
            sets,
            top(&stack),
        ));
    }
    out.push(check(
        "pad_save_flow_full",
        verdict(
            tabs.iter().all(
                |(screen, label, greyed, pressed, boxed, told, sets, after)| {
                    label == "Save as new preset"
                        && !*greyed
                        && pressed.is_empty()
                        && *boxed == "message"
                        && told.contains("Delete an old preset")
                        && sets.is_empty()
                        && after == screen
                },
            ),
            format!("{tabs:?}"),
        ),
    ));
    // Edits from Preset #1: Update it, and Save as new into #3.
    let one = base.pad_customs[0].clone();
    let custom = pending(&base, "custom_1", &one, &[("jump", "")]);
    let mut seen = Vec::new();
    for (screen, save, save_new) in [
        (pad_presets::NAME, "BTN_APPLY", "BTN_SAVENEW"),
        (pad_menu::BINDINGS, "BTN_Accept", "BTN_SaveNew"),
    ] {
        let mut stack = open(screen, &custom, &mut assets);
        let labels = (
            words(&stack, save, &custom),
            shown_named(&stack, save_new, &custom),
        );
        let into = (
            pressed_sets(&mut stack, &custom, &mut assets, save),
            top(&stack),
        );
        let mut stack = open(screen, &custom, &mut assets);
        let as_new = pressed_sets(&mut stack, &custom, &mut assets, save_new);
        seen.push((labels, into, as_new));
    }
    out.push(check(
        "pad_save_flow_custom",
        verdict(
            seen.iter()
                .all(|((save, (shown, new_words)), into, as_new)| {
                    save == "Update Preset #1"
                        && *shown
                        && new_words == "Save as new preset"
                        && into.0.is_empty()
                        && into.1 == pad_presets::CONFIRM
                        && *as_new == saves("custom_3")
                }),
            format!("{seen:?}"),
        ),
    ));
    // Saved as Preset #3: both tabs show it.
    let mut after = base.clone();
    after.pad_customs.push(default_rows.clone());
    after.pad_preset = "custom_3".into();
    after.pad_matched = vec!["custom_3".into()];
    after.pad_page = "custom_3".into();
    after.pad_saved = Some((1, crate::vm::PadSaved::As, "custom_3".into()));
    let layout = open(pad_presets::NAME, &after, &mut assets);
    let bindings = open(pad_menu::BINDINGS, &after, &mut assets);
    let shown = (
        words(&layout, "LBL_NAME", &after),
        words(&layout, "BTN_APPLY", &after),
        words(&bindings, "BTN_Accept", &after),
        matches_row(&after),
    );
    out.push(check(
        "pad_save_flow_switches",
        verdict(
            shown.0 == "Preset #3"
                && shown.1 == "Active"
                && shown.2 == "Active"
                && shown.3 == "Preset #3",
            format!("{shown:?}"),
        ),
    ));
    // The note and the light: a save seen on each tab.
    let mut notes = Vec::new();
    for (screen, button) in [
        (pad_presets::NAME, "BTN_APPLY"),
        (pad_menu::BINDINGS, "BTN_Accept"),
    ] {
        for (how, preset) in [
            (crate::vm::PadSaved::As, "custom_3"),
            (crate::vm::PadSaved::New, "custom_3"),
            (crate::vm::PadSaved::To, "custom_1"),
            (crate::vm::PadSaved::Over, "custom_2"),
        ] {
            let before = ViewModel {
                pad_saved: None,
                ..after.clone()
            };
            let mut stack = open(screen, &before, &mut assets);
            let mut named = after.clone();
            named.pad_custom_names = vec!["Duel".into()];
            named.pad_saved = Some((1, how, preset.into()));
            stack.step(&mut assets, &named, &keys(&[]));
            // One saved as new opens the box that names it, over the tab: its
            // note shows once that is closed.
            if matches!(how, crate::vm::PadSaved::As | crate::vm::PadSaved::New) {
                stack.step(&mut assets, &named, &keys(&[Key::Back]));
                stack.step(&mut assets, &named, &keys(&[]));
            }
            let note = stack
                .hint_note()
                .map(|(words, _)| String::from_utf8_lossy(&words).into_owned());
            let lit = stack
                .state_of(button, &named)
                .is_some_and(|state| state.focused);
            wait(&mut stack, &named, &mut assets, 0.5);
            let unlit = stack
                .state_of(button, &named)
                .is_some_and(|state| !state.focused);
            wait(&mut stack, &named, &mut assets, 3.0);
            let gone = stack.hint_note().is_none();
            notes.push((screen, how, note, lit, unlit, gone));
        }
    }
    let wanted = [
        "Saved as Preset #3. Press X to rename.",
        "Saved as Preset #3.",
        "Saved to \"Duel\".",
        "Saved over Preset #2.",
        "Saved as Preset #3. Rename it on the Layout tab.",
        "Saved as Preset #3.",
        "Saved to \"Duel\".",
        "Saved over Preset #2.",
    ];
    out.push(check(
        "pad_save_notes",
        verdict(
            notes.len() == wanted.len()
                && notes
                    .iter()
                    .zip(wanted)
                    .all(|((_, _, note, lit, unlit, gone), want)| {
                        note.as_deref() == Some(want) && *lit && *unlit && *gone
                    }),
            format!("{notes:?}"),
        ),
    ));
    // The first edit's note (`CUSTOM_NOTE`), once in a settings file: on
    // both tabs, told to the game, kept through a press while it is read,
    // ended by a press after (it holds the hints' room); not shown again
    // once told. Another preset applied ends it at once, as its words are
    // of bindings in use.
    let note = |stack: &Stack| {
        (stack.hint_note()).map(|(words, _)| String::from_utf8_lossy(&words).into_owned())
    };
    let mut firsts = Vec::new();
    for screen in [pad_presets::NAME, pad_menu::BINDINGS] {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(screen, &with);
        let mut intents = stack.step(&mut assets, &with, &keys(&[])).intents;
        intents.extend(stack.step(&mut assets, &with, &keys(&[])).intents);
        let told = (intents.iter()).any(|intent| {
            matches!(intent, Intent::Setting(key, value)
                if key == pad_presets::CUSTOM_TOLD && value == "true")
        });
        let shown = note(&stack).as_deref() == Some(pad_presets::CUSTOM_NOTE);
        wait(&mut stack, &with, &mut assets, 1.0);
        stack.step(&mut assets, &with, &keys(&[Key::Down]));
        let kept = note(&stack).as_deref() == Some(pad_presets::CUSTOM_NOTE);
        wait(&mut stack, &with, &mut assets, 4.0);
        stack.step(&mut assets, &with, &keys(&[Key::Down]));
        let ended = note(&stack).is_none();
        let mut again = with.clone();
        (again.settings).insert(pad_presets::CUSTOM_TOLD.into(), "true".into());
        let quiet = open(screen, &again, &mut assets).hint_note().is_none();
        let mut stack = open(screen, &with, &mut assets);
        let before = note(&stack).as_deref() == Some(pad_presets::CUSTOM_NOTE);
        let applied = ViewModel {
            pad_unsaved: false,
            pad_saved: None,
            ..after.clone()
        };
        stack.step(&mut assets, &applied, &keys(&[]));
        let left = before && note(&stack).is_none();
        firsts.push((screen, told, shown, kept, ended, quiet, left));
    }
    out.push(check(
        "pad_custom_note",
        verdict(
            (firsts.iter()).all(|(_, told, shown, kept, ended, quiet, left)| {
                *told && *shown && *kept && *ended && *quiet && *left
            }),
            format!("{firsts:?}"),
        ),
    ));
    out
}

/// How lit `tag` is just after a press (`paint::PRESSED`), 0 when not.
fn lit(stack: &Stack, vm: &ViewModel, tag: &str) -> f32 {
    stack
        .state_of(tag, vm)
        .and_then(|state| state.value_named(crate::paint::PRESSED))
        .unwrap_or(0.0)
}

/// `count` presses of `key`, a frame each.
fn presses(stack: &mut Stack, vm: &ViewModel, assets: &mut Fake, key: Key, count: usize) {
    for _ in 0..count {
        stack.step(assets, vm, &keys(&[key]));
    }
}

/// A pager's side lights for a moment as a step lands, on all three
/// pagers: the Layout tab's preset pager, the picker's sections and the
/// Bindings tab's sections. A trigger lights its arrow and its picture,
/// the other side stays dark, and the light is gone after
/// `section_filter::PRESS_SECONDS`. A click on an arrow lights it too. A
/// press at a section pager's end, where nothing moves, lights nothing,
/// and a press again restarts the light.
pub(super) fn pager_pressed() -> Vec<Check> {
    use crate::screens::section_filter::{NEXT_ARROW, NEXT_PROMPT, PREV_ARROW, PREV_PROMPT};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_pager_pressed", Err(why))];
    }
    let mut checks = Vec::new();

    // The Layout tab's preset pager.
    let vm = super::pad_presets::view("default");
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
    let stepped = [
        lit(&stack, &vm, "BTN_NEXT"),
        lit(&stack, &vm, "LBL_PROMPT_NEXT"),
        lit(&stack, &vm, "BTN_PREV"),
    ];
    wait(&mut stack, &vm, &mut assets, 0.3);
    let after = lit(&stack, &vm, "BTN_NEXT");
    if let Some(at) = centre(&stack, "BTN_PREV") {
        click(&mut stack, &vm, &mut assets, at);
    }
    let clicked = (lit(&stack, &vm, "BTN_PREV"), lit(&stack, &vm, "BTN_NEXT"));
    checks.push(check(
        "pad_pager_pressed_layout",
        verdict(
            stepped[0] > 0.5
                && stepped[1] > 0.5
                && stepped[2] == 0.0
                && after == 0.0
                && clicked.0 > 0.5
                && clicked.1 == 0.0,
            format!("stepped {stepped:?}, 0.3 s on {after}, clicked back {clicked:?}"),
        ),
    ));

    // The section pagers: the picker's and the Bindings tab's.
    for (name, screen) in [
        ("pad_pager_pressed_picker", pad_presets::NAME),
        ("pad_pager_pressed_bindings", pad_menu::BINDINGS),
    ] {
        let mut stack = open(screen, &vm, &mut assets);
        if screen == pad_presets::NAME {
            stack.press("BTN_PAD_South");
            stack.step(&mut assets, &vm, &keys(&[]));
            stack.click_row("LST_EDIT", 0);
            stack.step(&mut assets, &vm, &keys(&[]));
            stack.step(&mut assets, &vm, &keys(&[]));
        }
        // To the first section, then once more where nothing moves.
        presses(&mut stack, &vm, &mut assets, Key::PrevPage, 12);
        wait(&mut stack, &vm, &mut assets, 0.3);
        stack.step(&mut assets, &vm, &keys(&[Key::PrevPage]));
        let at_end = lit(&stack, &vm, PREV_PROMPT);
        stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
        let stepped = (lit(&stack, &vm, NEXT_PROMPT), lit(&stack, &vm, PREV_PROMPT));
        // Again a tenth of a second on: lit afresh.
        wait(&mut stack, &vm, &mut assets, 0.1);
        let fading = lit(&stack, &vm, NEXT_PROMPT);
        stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
        let again = lit(&stack, &vm, NEXT_PROMPT);
        wait(&mut stack, &vm, &mut assets, 0.3);
        let after = lit(&stack, &vm, NEXT_PROMPT);
        let mut moved = Vec::new();
        let clicks: Vec<f32> = [NEXT_ARROW, PREV_ARROW]
            .iter()
            .map(|arrow| {
                let from = super::pad_sections::filter(&stack, &vm).0;
                let at = centre(&stack, arrow);
                if let Some(at) = at {
                    click(&mut stack, &vm, &mut assets, at);
                }
                moved.push((at, from, super::pad_sections::filter(&stack, &vm).0));
                let side = if *arrow == NEXT_ARROW {
                    NEXT_PROMPT
                } else {
                    PREV_PROMPT
                };
                let shown = lit(&stack, &vm, side);
                wait(&mut stack, &vm, &mut assets, 0.3);
                shown
            })
            .collect();
        checks.push(check(
            name,
            verdict(
                at_end == 0.0
                    && stepped.0 > 0.5
                    && stepped.1 == 0.0
                    && fading < again
                    && again > 0.5
                    && after == 0.0
                    && clicks.iter().all(|shown| *shown > 0.5),
                format!(
                    "at the end {at_end}, stepped {stepped:?}, {fading} then again {again}, 0.3 s on {after}, clicks {clicks:?} {moved:?}"
                ),
            ),
        ));
    }
    checks
}

/// Y opens the presets' dropdown under the page's name, from its left
/// edge, at least as wide as the name, with the picker shut, as it always is when Y opens it. Its place
/// was set only while a picker was open, so it opened in the window's top
/// left corner.
pub(super) fn presets_dropdown_placed() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_dropdown_placed", Err(why))];
    }
    let vm = super::pad_presets::view("default");
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    stack.step(&mut assets, &vm, &keys(&[Key::Third]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let state = stack.state_of("LST_PRESETS", &vm);
    let shown = state.as_ref().is_some_and(|state| !state.hidden);
    let count = (state.and_then(|state| state.list)).map_or(0, |list| list.rows.len());
    let Some(gui) = stack.layout_shown() else {
        return vec![check(
            "pad_presets_dropdown_placed",
            Err("no layout".into()),
        )];
    };
    let name = gui.find("LBL_NAME").map(|label| label.extent);
    let list = gui.find("LST_PRESETS").map(|list| list.extent);
    let step = gui
        .find("LST_PRESETS")
        .map(|list| list.proto.as_deref().map_or(0, |proto| proto.extent.height) + list.padding);
    let bottom = gui.find("BTN_APPLY").map(|button| button.extent.top);
    // Every row as the painter steps them (its height and the padding),
    // as many as there are where there is room down to the buttons.
    let tall = match (name, step, bottom) {
        (Some(name), Some(step), Some(bottom)) if step > 0 => {
            let room = ((bottom - name.top - name.height) / step).max(1) as usize;
            Some(step * count.clamp(1, room) as i32)
        }
        _ => None,
    };
    let placed = match (name, list) {
        (Some(name), Some(list)) => {
            list.left == name.left
                && list.top == name.top + name.height
                && list.width >= name.width
                && Some(list.height) == tall
        }
        _ => false,
    };
    vec![check(
        "pad_presets_dropdown_placed",
        verdict(
            shown && placed,
            format!("shown {shown}; {count} rows, {tall:?} tall; name {name:?}; dropdown {list:?}"),
        ),
    )]
}

/// The preset name's box (`LST_PRESET_NAME`): a click on it opens the
/// presets' dropdown, and a click elsewhere (the description) closes it,
/// as the section box's does. It takes the keys' focus (Up from the row of
/// buttons reaches it in the game's layout), and Enter or a click on it opens
/// the dropdown, whose rows then have the focus.
pub(super) fn presets_name_box() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_name_box", Err(why))];
    }
    // The mouse, not a pad, which never stops on the box.
    let mut vm = super::pad_presets::view("default");
    vm.pad_playing = false;
    let shown = |stack: &Stack| {
        stack
            .state_of("LST_PRESETS", &vm)
            .is_some_and(|state| !state.hidden)
    };
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    let on_box = centre(&stack, "LST_PRESET_NAME");
    if let Some(at) = on_box {
        click(&mut stack, &vm, &mut assets, at);
    }
    let opened = shown(&stack);
    let focus_open = stack.focused().unwrap_or("").to_string();
    let elsewhere = centre(&stack, "LBL_DESC");
    if let Some(at) = elsewhere {
        click(&mut stack, &vm, &mut assets, at);
    }
    let closed = !shown(&stack);
    vec![check(
        "pad_presets_name_box",
        verdict(
            on_box.is_some()
                && elsewhere.is_some()
                && opened
                && focus_open == "LST_PRESETS"
                && closed,
            format!("box at {on_box:?}: opened {opened}, focus {focus_open}, closed {closed}"),
        ),
    )]
}

/// The presets' dropdown opens with its cursor, and its lit row, on the
/// page shown, from every page, whether Y opens it or a click on the
/// name's box: rows Built-in, Default, LT Block, Saved, Preset #1, so the
/// pages Default, LT Block and the empty slot are rows 1, 2 and 4.
pub(super) fn presets_drop_on_shown() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_drop_on_shown", Err(why))];
    }
    let vm = super::pad_presets::view("default");
    let mut seen = Vec::new();
    for (steps, row) in [(0, 1), (1, 2), (2, 4)] {
        for by_click in [false, true] {
            let mut vm = vm.clone();
            vm.pad_playing = !by_click;
            let mut stack = open(pad_presets::NAME, &vm, &mut assets);
            for _ in 0..steps {
                stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
                stack.step(&mut assets, &vm, &keys(&[]));
            }
            if by_click {
                if let Some(at) = centre(&stack, "LST_PRESET_NAME") {
                    click(&mut stack, &vm, &mut assets, at);
                }
            } else {
                stack.step(&mut assets, &vm, &keys(&[Key::Third]));
            }
            stack.step(&mut assets, &vm, &keys(&[]));
            let cursor = stack.list_at("LST_PRESETS").map(|(_, row)| row);
            let lit = (stack.state_of("LST_PRESETS", &vm))
                .and_then(|state| state.list)
                .and_then(|list| list.rows.iter().position(|row| row.tint.is_some()));
            seen.push((steps, by_click, row, cursor, lit));
        }
    }
    vec![check(
        "pad_presets_drop_on_shown",
        verdict(
            seen.iter()
                .all(|(_, _, row, cursor, lit)| *cursor == Some(*row) && *lit == Some(*row)),
            format!("(pages stepped, by a click, row, cursor, lit): {seen:?}"),
        ),
    )]
}

/// The Bindings tab's presets' dropdown (`LST_BIND_PRESETS`), opened by
/// the pad's View, as on the Layout tab (`pad_menu::PRESETS_BUTTON`):
/// - Left from the list's first button stays on the row: neither
///   dropdown's box takes the focus while a pad plays;
/// - nothing is held: no hint is ringed;
/// - View opens the dropdown at once, its cursor on the preset in use
///   (rows Built-in, Default, LT Block: Default is row 1), and the
///   sections stay shut;
/// - a preset picked there is shown (`PAD_PAGE`), not put in use (no
///   `pad.preset`), as the Layout tab's list shows it: the dropdown closes
///   and the focus is on Apply;
/// - a tap of Y opens the section filter, not the presets;
/// - View again closes the dropdown, and so does B, applying nothing:
///   either way the cursor is back on the list's row it was on.
pub(super) fn bindings_presets_box() -> Vec<Check> {
    use crate::screens::key_mapping::{PAD_PAGE, PAD_PRESET};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_bindings_presets_box", Err(why))];
    }
    let vm = super::pad_presets::view("default");
    let shown =
        |stack: &Stack, tag: &str| stack.state_of(tag, &vm).is_some_and(|state| !state.hidden);
    let press = |stack: &mut Stack, assets: &mut Fake, key: Key| {
        let intents = stack.step(assets, &vm, &keys(&[key])).intents;
        let mut sets = super::pad_presets::set(&intents);
        sets.extend(super::pad_presets::set(
            &stack.step(assets, &vm, &keys(&[])).intents,
        ));
        (sets, stack.focused().unwrap_or("").to_string())
    };
    let at = |stack: &Stack| {
        (
            stack.focused().unwrap_or("").to_string(),
            stack.list_at("LST_EventList").map(|(_, row)| row),
        )
    };
    let mut stack = open(pad_menu::BINDINGS, &vm, &mut assets);
    let start = stack.list_at("LST_EventList").map(|(_, row)| row);
    let (_, left) = press(&mut stack, &mut assets, Key::Left);
    let left_row = stack.list_at("LST_EventList").map(|(_, row)| row);
    let ring = stack.held();
    press(&mut stack, &mut assets, Key::Third);
    let opened = shown(&stack, "LST_BIND_PRESETS");
    let sections_shut = !shown(&stack, "LST_SECTIONS");
    let lit = stack.list_at("LST_BIND_PRESETS").map(|(_, row)| row);
    press(&mut stack, &mut assets, Key::Down);
    // Every setting the pick sends, the page shown among them (`set`
    // leaves that out).
    let mut intents = stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents;
    intents.extend(stack.step(&mut assets, &vm, &keys(&[])).intents);
    let applied: Vec<(String, String)> = (intents.iter())
        .filter_map(|intent| match intent {
            Intent::Setting(key, value) => Some((key.clone(), value.clone())),
            _ => None,
        })
        .collect();
    let after = stack.focused().unwrap_or("").to_string();
    let closed = !shown(&stack, "LST_BIND_PRESETS");
    // A tap opens the sections, not the presets.
    stack.step(&mut assets, &vm, &raw(&[pad_menu::Y_DOWN]));
    stack.step(&mut assets, &vm, &raw(&[pad_menu::Y_UP]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let tapped = (
        shown(&stack, "LST_SECTIONS"),
        shown(&stack, "LST_BIND_PRESETS"),
    );
    press(&mut stack, &mut assets, Key::Back);
    // From a row further down: View opens and View closes, then View
    // opens and B closes, the cursor back on that row each time.
    for _ in 0..4 {
        press(&mut stack, &mut assets, Key::Down);
    }
    let was = at(&stack);
    press(&mut stack, &mut assets, Key::Third);
    let reopened = shown(&stack, "LST_BIND_PRESETS");
    press(&mut stack, &mut assets, Key::Third);
    let view_closed = !shown(&stack, "LST_BIND_PRESETS");
    let after_view = at(&stack);
    press(&mut stack, &mut assets, Key::Third);
    let (backed, _) = press(&mut stack, &mut assets, Key::Back);
    let back_closed = !shown(&stack, "LST_BIND_PRESETS") && top(&stack) == pad_menu::BINDINGS;
    let after_back = at(&stack);
    let lt_block = crate::screens::key_mapping::PAD_PRESETS[1].0;
    let good = left == "LST_EventList"
        && left_row == start
        && ring.is_none()
        && opened
        && sections_shut
        && lit == Some(1)
        && applied
            .iter()
            .any(|(key, value)| key == PAD_PAGE && value == lt_block)
        && !applied.iter().any(|(key, _)| key == PAD_PRESET)
        && closed
        && after == "BTN_Accept"
        && tapped == (true, false)
        && was.0 == "LST_EventList"
        && reopened
        && view_closed
        && after_view == was
        && backed.is_empty()
        && back_closed
        && after_back == was;
    vec![check(
        "pad_bindings_presets_box",
        verdict(
            good,
            format!(
                "Left {left} row {left_row:?} (was {start:?}); ring {ring:?}; View opens {opened} (sections shut {sections_shut}) on row {lit:?}; picked sets {applied:?}, closed {closed}, focus {after}; a tap (sections, presets) {tapped:?}; at {was:?}: View reopens {reopened}, View closes {view_closed} back at {after_view:?}; B sets {backed:?}, closed {back_closed} back at {after_back:?}"
            ),
        ),
    )]
}

/// Closing a dropdown with nothing picked puts the cursor back where it
/// was before it opened:
/// - on the Layout tab, the presets' dropdown opened by View from a
///   callout, closed by View or by B: that callout has the focus again;
/// - on the Bindings tab, the section filter opened by Y from a row down
///   the list, closed by Y or by B: the list has the focus on that row.
pub(super) fn dropdowns_close_in_place() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_dropdowns_close_in_place", Err(why))];
    }
    let vm = super::pad_presets::view("default");
    let step = |stack: &mut Stack, assets: &mut Fake, input: &UiInput| {
        stack.step(assets, &vm, input);
        stack.step(assets, &vm, &keys(&[]));
    };
    let focus = |stack: &Stack| stack.focused().unwrap_or("").to_string();
    // The Layout tab: from a callout, Kick's, which the right stick's
    // click on its Bindings row lights (`pad_show_links`).
    let mut layout = Stack::new(crate::screens::open);
    layout.open(&format!("{}:kick", pad_menu::BINDINGS), &vm);
    for _ in 0..3 {
        step(&mut layout, &mut assets, &keys(&[]));
    }
    step(&mut layout, &mut assets, &raw(&[pad_menu::SHOW_DOWN]));
    step(&mut layout, &mut assets, &keys(&[]));
    let from = focus(&layout);
    let mut seen = Vec::new();
    for close in [Key::Third, Key::Back] {
        step(&mut layout, &mut assets, &keys(&[Key::Third]));
        let opened = layout
            .state_of("LST_PRESETS", &vm)
            .is_some_and(|state| !state.hidden);
        step(&mut layout, &mut assets, &keys(&[close]));
        step(&mut layout, &mut assets, &keys(&[]));
        seen.push((close, opened, focus(&layout), top(&layout).to_string()));
    }
    let layout_good = from == "BTN_PAD_RightTrigger"
        && seen
            .iter()
            .all(|(_, opened, at, page)| *opened && *at == from && page == pad_presets::NAME);
    // The Bindings tab: from a row down the list.
    let mut bindings = open(pad_menu::BINDINGS, &vm, &mut assets);
    for _ in 0..5 {
        step(&mut bindings, &mut assets, &keys(&[Key::Down]));
    }
    let at = |stack: &Stack| {
        (
            focus(stack),
            stack.list_at("LST_EventList").map(|(_, row)| row),
        )
    };
    let was = at(&bindings);
    let mut rows = Vec::new();
    for by_y in [true, false] {
        step(
            &mut bindings,
            &mut assets,
            &raw(&[pad_menu::Y_DOWN, pad_menu::Y_UP]),
        );
        let opened = bindings
            .state_of("LST_SECTIONS", &vm)
            .is_some_and(|state| !state.hidden);
        if by_y {
            step(
                &mut bindings,
                &mut assets,
                &raw(&[pad_menu::Y_DOWN, pad_menu::Y_UP]),
            );
        } else {
            step(&mut bindings, &mut assets, &keys(&[Key::Back]));
        }
        step(&mut bindings, &mut assets, &keys(&[]));
        rows.push((by_y, opened, at(&bindings), top(&bindings).to_string()));
    }
    let bindings_good = was.0 == "LST_EventList"
        && was.1.is_some_and(|row| row > 1)
        && rows
            .iter()
            .all(|(_, opened, back, page)| *opened && *back == was && page == pad_menu::BINDINGS);
    vec![check(
        "pad_dropdowns_close_in_place",
        verdict(
            layout_good && bindings_good,
            format!(
                "Layout from {from}: (closed by, opened, focus after, page) {seen:?}; Bindings from {was:?}: (by Y, opened, back at, page) {rows:?}"
            ),
        ),
    )]
}

/// Up and Down on the Layout tab step through each column of callouts in
/// its order (`pad_presets::column_step`), even where one callout's title
/// is long enough to put its middle past the one beyond: Crouch's in the
/// arena, where a mod's action shares its button ("Crouch or Cancel front
/// queued action"), was skipped between Switch leader and Jump. The places
/// are the Xbox Layout's at 1280 × 720, Crouch's as wide as that title made
/// it; the callouts over the controller (Equipment, Menu) are in no column.
pub(super) fn callout_columns_step() -> Vec<Check> {
    use fmt_odyssey::gui::Rect;
    let place = |tag: &str, left, top, width, height| {
        (
            format!("{}{tag}", pad_presets::CALLOUT),
            Rect {
                left,
                top,
                width,
                height,
            },
        )
    };
    let rects = vec![
        place("LeftTrigger2", 191, 235, 191, 42),
        place("LeftTrigger", 167, 286, 215, 42),
        place("LeftThumb", 272, 327, 110, 31),
        place("DPadUp", 164, 357, 218, 64),
        place("DPadLeft", 132, 420, 250, 53),
        place("DPadDown", 162, 472, 221, 64),
        place("DPadRight", 157, 535, 226, 53),
        place("Select", 405, 235, 202, 53),
        place("Start", 673, 235, 194, 42),
        place("RightTrigger2", 897, 235, 173, 42),
        place("RightTrigger", 897, 286, 224, 42),
        place("North", 897, 334, 222, 53),
        place("East", 897, 392, 300, 42),
        place("South", 897, 440, 217, 42),
        place("West", 897, 487, 218, 53),
        place("RightThumb", 897, 546, 189, 42),
    ];
    let columns = [
        [
            "LeftTrigger2",
            "LeftTrigger",
            "LeftThumb",
            "DPadUp",
            "DPadLeft",
            "DPadDown",
            "DPadRight",
        ],
        [
            "RightTrigger2",
            "RightTrigger",
            "North",
            "East",
            "South",
            "West",
            "RightThumb",
        ],
    ];
    let walk = |from: &str, down: bool| {
        let mut went = vec![from.to_string()];
        while let Some(next) = pad_presets::column_step(&rects, went.last().unwrap(), down) {
            if went.contains(&next) {
                break;
            }
            went.push(next);
        }
        went
    };
    let mut wrong = Vec::new();
    for column in columns {
        let order: Vec<String> = (column.iter())
            .map(|tag| format!("{}{tag}", pad_presets::CALLOUT))
            .collect();
        let back: Vec<String> = order.iter().rev().cloned().collect();
        for (want, down) in [(order, true), (back, false)] {
            let went = walk(&want[0], down);
            if went != want {
                wrong.push(format!(
                    "{} went {went:?}",
                    if down { "Down" } else { "Up" }
                ));
            }
        }
    }
    // Over the controller there is no column to step in.
    let over: Vec<_> = ["Select", "Start"]
        .iter()
        .flat_map(|tag| [true, false].map(|down| (tag, down)))
        .filter_map(|(tag, down)| {
            pad_presets::column_step(&rects, &format!("{}{tag}", pad_presets::CALLOUT), down)
        })
        .collect();
    vec![check(
        "pad_callout_columns_step",
        verdict(
            wrong.is_empty() && over.is_empty(),
            format!("{wrong:?}; from over the controller to {over:?}"),
        )
        .map(|_| {
            "Up and Down step through each callout column in order, a long title or not".into()
        }),
    )]
}
