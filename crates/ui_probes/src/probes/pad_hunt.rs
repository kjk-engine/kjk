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

/// A hold of Y stops when another screen covers the tab: Y held half a
/// second, then Back (its question about the edits opens), Y let go on
/// the question, and the question cancelled. Two seconds later the tab is
/// still on top, with no warning about discarding and no ring: Y is not
/// held any more.
pub(super) fn hold_covered() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_hold_covered", Err(why))];
    }
    let vm = saved();
    let two = vm.pad_customs[1].clone();
    let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
    let mut checks = Vec::new();
    for (name, screen) in [
        ("pad_hold_covered_layout", pad_presets::NAME),
        ("pad_hold_covered_bindings", pad_menu::BINDINGS),
    ] {
        let mut stack = open(screen, &with, &mut assets);
        super::pad_sections::held_for(&mut stack, &with, &mut assets, 0.5, false);
        stack.step(&mut assets, &with, &keys(&[Key::Back]));
        stack.step(&mut assets, &with, &keys(&[]));
        let asked = top(&stack);
        stack.step(&mut assets, &with, &raw(&[pad_menu::Y_UP]));
        stack.step(&mut assets, &with, &keys(&[Key::Back]));
        stack.step(&mut assets, &with, &keys(&[]));
        let back = top(&stack);
        wait(&mut stack, &with, &mut assets, 2.5);
        let after = (top(&stack), stack.held());
        checks.push(check(
            name,
            verdict(
                asked != screen && back == screen && after == (screen, None),
                format!("asked {asked:?}, cancelled to {back:?}, 2.5 s later {after:?}"),
            ),
        ));
    }
    checks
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
/// close, nor the hold of Y, which does nothing while it is open. On the
/// Bindings tab (with edits, so the hold is hinted when shut) and in the
/// picker.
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
                && named(&shut, "Hold")
                && !named(&bindings, "LeftTrigger2")
                && !named(&bindings, "Hold")
                && named(&bindings, "Sections")
                && !named(&picker, "LeftTrigger2")
                && named(&picker, "Sections"),
            format!("shut {shut:?}; open {bindings:?}; picker open {picker:?}"),
        ),
    )]
}

/// The hold of Y is in the hint bar wherever it does something, next to
/// Y's tap: on the Bindings tab and the Layout tab with an edit waiting
/// ("Hold: Discard changes"), and on the modified page's bindings
/// ("Hold: Restore Default"); and nowhere with nothing to undo (the
/// preset in use as it is). In both games, at 800x600 and 1920x1080.
pub(super) fn hold_hinted() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_hold_hinted", Err(why))];
    }
    let mut seen = Vec::new();
    let mut ok = true;
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        for window in [(800.0, 600.0), (1920.0, 1080.0)] {
            let mut vm = saved();
            vm.session.campaign = Some(game);
            let two = vm.pad_customs[1].clone();
            let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
            let mut modified = vm.clone();
            modified.pad_preset = String::new();
            modified.pad_matched = Vec::new();
            modified.pad_base = "default".into();
            for (screen, case, view, hold) in [
                (
                    pad_menu::BINDINGS,
                    "edits",
                    &with,
                    Some("Hold: Discard changes"),
                ),
                (
                    pad_menu::BINDINGS,
                    "modified",
                    &modified,
                    Some("Hold: Restore"),
                ),
                (pad_menu::BINDINGS, "none", &vm, None),
                (
                    pad_presets::NAME,
                    "edits",
                    &with,
                    Some("Hold: Discard changes"),
                ),
                (pad_presets::NAME, "none", &vm, None),
            ] {
                let mut stack = Stack::new(crate::screens::open);
                stack.open(screen, view);
                stack.step(
                    &mut assets,
                    view,
                    &UiInput {
                        window,
                        ..keys(&[])
                    },
                );
                let hints = hinted(&stack, view, &mut assets);
                let held = hints.iter().find(|hint| hint.contains("Hold")).cloned();
                let fine = match hold {
                    Some(words) => held
                        .as_deref()
                        .is_some_and(|hint| hint.starts_with("North: ") && hint.contains(words)),
                    None => held.is_none(),
                };
                ok &= fine;
                if !fine || seen.len() < 5 {
                    seen.push(format!("{game:?} {window:?} {screen} {case}: {hints:?}"));
                }
            }
        }
    }
    vec![check("pad_hold_hinted", verdict(ok, seen.join("; ")))]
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
    modified.pad_base = "default".into();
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

/// A hold of Y run to its end hands the game what its end's pulse needs
/// (`pad::hold_rumble_menu`): the frame before the warning is on top, the
/// hold is still told (`Stack::held`), at its end, so that the game sees
/// the hold go and the warning come together. On the Layout tab and the
/// Bindings tab.
pub(super) fn hold_end_told() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_hold_end_told", Err(why))];
    }
    let vm = saved();
    let two = vm.pad_customs[1].clone();
    let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
    let mut checks = Vec::new();
    for (name, screen) in [
        ("pad_hold_end_told_layout", pad_presets::NAME),
        ("pad_hold_end_told_bindings", pad_menu::BINDINGS),
    ] {
        let mut stack = open(screen, &with, &mut assets);
        stack.step(&mut assets, &with, &raw(&[pad_menu::Y_DOWN]));
        let mut frames: Vec<(Option<f32>, &'static str)> = Vec::new();
        for _ in 0..30 {
            stack.step(
                &mut assets,
                &with,
                &UiInput {
                    dt: 0.1,
                    ..keys(&[])
                },
            );
            frames.push((stack.held(), top(&stack)));
        }
        let warned_at = frames
            .iter()
            .position(|(_, on)| *on == pad_presets::CONFIRM);
        let before = warned_at
            .and_then(|at| at.checked_sub(1))
            .and_then(|at| frames[at].0);
        checks.push(check(
            name,
            verdict(
                before.is_some_and(|progress| progress >= 0.9),
                format!(
                    "warned at frame {warned_at:?}, held the frame before {before:?}; {frames:?}"
                ),
            ),
        ));
    }
    checks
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
/// - An edit waiting for Save shows on both: the drawing's page and the
///   list both say "(modified)", and the list draws the edited row in the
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
                && layout_words.3.contains("(modified)")
                && bindings_words.3.contains("(modified)")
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
/// - A built-in preset's edits have one save button, Save as new, which
///   saves them into the first empty slot (a gap before a saved slot
///   first) and applies it.
/// - With every slot full it opens the save box, headed so; Cancel there
///   saves nothing.
/// - A custom preset's edits have Save, into it, and Save as new beside it.
/// - Once saved, both tabs show the slot: its page, Preset active, and
///   "Matches:" its name.
pub(super) fn save_flow() -> Vec<Check> {
    use crate::screens::key_mapping::{PAD_PENDING_SAVE, PAD_PRESET, matches_row};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_save_flow", Err(why))];
    }
    let words = super::pad_presets::words;
    let base = saved();
    let default_rows = base.pad_presets[0].1.clone();
    let saves = |slot: &str| {
        vec![
            (PAD_PENDING_SAVE.to_string(), slot.to_string()),
            (PAD_PRESET.to_string(), slot.to_string()),
        ]
    };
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
    // A gap: #1 empty, #2 taken.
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
                && gap_sets == saves("custom_1"),
            format!(
                "Layout {layout_words:?} sets {layout_sets:?}; Bindings {bindings_words:?} sets {bindings_sets:?}; with #1 empty {gap_sets:?}"
            ),
        ),
    ));
    // Every slot full: the save box, headed so; Cancel saves nothing.
    let mut full = with.clone();
    full.pad_customs = vec![default_rows.clone(); crate::screens::key_mapping::PAD_CUSTOM_MAX];
    let mut tabs = Vec::new();
    for (screen, button) in [
        (pad_presets::NAME, "BTN_APPLY"),
        (pad_menu::BINDINGS, "BTN_Accept"),
    ] {
        let mut stack = open(screen, &full, &mut assets);
        let label = words(&stack, button, &full);
        stack.press(button);
        stack.step(&mut assets, &full, &keys(&[]));
        let asked = top(&stack);
        let heading = stack
            .state_of("LB_MESSAGE", &full)
            .and_then(|state| state.list)
            .and_then(|list| {
                list.rows
                    .first()
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
            })
            .unwrap_or_else(String::new);
        stack.press("BTN_CANCEL");
        let cancelled = sets(&mut stack, &full, &mut assets, &[]);
        tabs.push((label, asked, heading, cancelled, top(&stack)));
    }
    out.push(check(
        "pad_save_flow_full",
        verdict(
            tabs.iter()
                .all(|(label, asked, heading, cancelled, after)| {
                    label == "Save as new preset"
                        && *asked == crate::screens::pad_unsaved::SAVE_AS
                        && heading == crate::screens::pad_unsaved::FULL_TITLE
                        && cancelled.is_empty()
                        && *after != crate::screens::pad_unsaved::SAVE_AS
                }),
            format!("{tabs:?}"),
        ),
    ));
    // Custom #1's edits: Save into it, and Save as new into #3.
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
        let into = pressed_sets(&mut stack, &custom, &mut assets, save);
        let mut stack = open(screen, &custom, &mut assets);
        let as_new = pressed_sets(&mut stack, &custom, &mut assets, save_new);
        seen.push((labels, into, as_new));
    }
    out.push(check(
        "pad_save_flow_custom",
        verdict(
            seen.iter()
                .all(|((save, (shown, new_words)), into, as_new)| {
                    save == "Save"
                        && *shown
                        && new_words == "Save as new preset"
                        && *into == vec![(PAD_PENDING_SAVE.to_string(), "custom_1".to_string())]
                        && *as_new == saves("custom_3")
                }),
            format!("{seen:?}"),
        ),
    ));
    // Saved as Custom #3: both tabs show it.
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
            shown.0 == "Custom #3"
                && shown.1 == "Preset active"
                && shown.2 == "Preset active"
                && shown.3 == "Matches: Custom #3",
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
        "Saved as Custom #3. Press Y to rename.",
        "Saved as new: Custom #3.",
        "Saved to \"Duel\".",
        "Saved over Custom #2.",
        "Saved as Custom #3. Rename it on the Layout tab.",
        "Saved as new: Custom #3.",
        "Saved to \"Duel\".",
        "Saved over Custom #2.",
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
    out
}

/// The second built-in preset's page, LT Block: its name, which names the
/// left trigger as the pad does ("L2 Block" on a PlayStation pad), after
/// Default's page, and its description.
pub(super) fn alt_preset() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_alt_preset", Err(why))];
    }
    let page_of = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = open(pad_presets::NAME, vm, assets);
        stack.step(assets, vm, &keys(&[Key::NextPage]));
        stack.step(assets, vm, &keys(&[]));
        let words = super::pad_presets::words;
        (words(&stack, "LBL_NAME", vm), words(&stack, "LBL_DESC", vm))
    };
    let vm = super::pad_presets::view("default");
    let page = page_of(&vm, &mut assets);
    let mut ps = vm.clone();
    for (button, name) in [
        ("LeftTrigger", "L1"),
        ("LeftTrigger2", "L2"),
        ("RightTrigger2", "R2"),
    ] {
        if let Some(named) = ps.pad_names.iter_mut().find(|(named, _)| named == button) {
            named.1 = name.to_string();
        }
    }
    let ps_page = page_of(&ps, &mut assets);
    vec![
        check(
            "pad_alt_preset",
            verdict(
                page.0 == "LT Block"
                    && page.1
                        == "For players who block with a trigger. Hold LT to block, and press RT while blocking for a perfect block. You can jump and roll while blocking. Press LB + LT to throw your saber, or LB + RT for a kata. LB is only the chord button."
                    && ps_page.0 == "L2 Block"
                    && ps_page.1.starts_with(
                        "For players who block with a trigger. Hold L2 to block, and press R2",
                    ),
                format!("{page:?}; on a PlayStation pad {ps_page:?}"),
            ),
        ),
        {
            // The Bindings tab's matches row at 800x600: "Matches: " goes
            // first.
            let shorter: Vec<String> =
                crate::screens::key_mapping::matches_shorter("Matches: LT Block (modified)")
                    .iter()
                    .map(|words| String::from_utf8_lossy(words).into_owned())
                    .collect();
            check(
                "pad_matches_shorter",
                verdict(shorter == ["LT Block (modified)"], format!("{shorter:?}")),
            )
        },
    ]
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
/// and a press again restarts the light. A preset step the unsaved
/// question stops lights nothing.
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

    // A step the unsaved question stops lights nothing.
    let saved_vm = saved();
    let two = saved_vm.pad_customs[1].clone();
    let with = pending(&saved_vm, "custom_2", &two, &[("jump", "")]);
    let mut stack = open(pad_presets::NAME, &with, &mut assets);
    stack.step(&mut assets, &with, &keys(&[Key::NextPage]));
    stack.step(&mut assets, &with, &keys(&[]));
    let asked = top(&stack);
    stack.step(&mut assets, &with, &keys(&[Key::Back]));
    stack.step(&mut assets, &with, &keys(&[]));
    let back = (
        top(&stack),
        lit(&stack, &with, "BTN_NEXT"),
        lit(&stack, &with, "LBL_PROMPT_NEXT"),
    );
    checks.push(check(
        "pad_pager_pressed_asked",
        verdict(
            asked != pad_presets::NAME && back == (pad_presets::NAME, 0.0, 0.0),
            format!("asked on {asked:?}, cancelled to {back:?}"),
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
