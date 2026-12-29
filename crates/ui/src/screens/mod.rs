//! The game's screens, each a KOTOR layout and what its controls do, and
//! the factory that opens them by name.

pub mod action_bar;
pub mod arena_line;
pub mod arena_panel;
pub mod bark;
pub mod bind_more;
pub mod campaign;
pub mod catalogue_list;
pub mod chargen;
pub mod combat_options;
pub mod companion_places;
pub mod computer;
pub mod console;
pub mod container;
pub mod control_sets;
pub mod credits;
pub mod debug_character;
pub mod dialog;
pub mod feed;
pub mod filter;
pub mod floaty;
pub mod galaxy_map;
pub mod graphics;
pub mod hud;
pub mod join;
pub mod journal;
pub mod keep_settings;
pub mod key_mapping;
pub mod layout_test;
pub mod loading;
pub mod lobby;
pub mod lost;
pub mod main_menu;
pub mod map;
pub mod message;
pub mod new_or_load;
pub mod options;
pub mod options_in_game;
pub mod pad_menu;
pub mod pad_presets;
pub mod pad_unsaved;
pub mod pages;
pub mod party;
pub mod pazaak;
pub mod photo;
pub mod report;
pub mod save_groups;
pub mod save_load;
pub mod section_filter;
pub mod status_summary;
pub mod store;
pub mod tab;
pub mod tabs;
pub mod transition;
pub mod upgrade;
pub mod wheel;
pub mod workbench;

/// The screens drawn in the datapad during play (`components::datapad`).
pub const IN_DATAPAD: [&str; 1] = [graphics::GRAPHICS];
/// The pages a screen drawn in the datapad opens from during play. While
/// one is open, the datapad's body is made ahead and kept.
pub const DATAPAD_FROM: [&str; 1] = ["options_in_game"];

use crate::intent::Intent;
use crate::screen::{Screen, ScreenId};
use crate::vm::ViewModel;

/// What the story stage gives a screen's view model besides the settings and
/// the pad, as play would fill it, from what only the game knows. A
/// screen's entry in `SCREENS` names it, and its module holds it.
pub type StandIn = fn(&mut dyn crate::catalogue::Source, &mut ViewModel) -> Result<(), String>;

/// A screen opened from the words after its name, if any.
type OpensWorded = fn(Option<&str>, &ViewModel) -> Option<Box<dyn Screen>>;

/// How a screen in `SCREENS` opens.
#[derive(Clone, Copy)]
enum Opens {
    /// By its name alone.
    Alone(fn(&ViewModel) -> Option<Box<dyn Screen>>),
    /// As `name:WORDS`, given the words after the colon, or by its name
    /// alone, given `None`.
    Worded(OpensWorded),
    /// As a page of the options (`options::page`), by its name alone.
    Page,
}

/// A screen that `open` opens by name.
pub struct Registered {
    pub name: &'static str,
    opens: Opens,
    /// What the story stage gives its view model.
    pub stand_in: Option<StandIn>,
}

impl Registered {
    /// The same screen, given `stand_in` by the story stage.
    const fn stands_in(self, stand_in: StandIn) -> Registered {
        Registered {
            stand_in: Some(stand_in),
            ..self
        }
    }
}

/// A screen opened by its name alone.
const fn screen(
    name: &'static str,
    opens: fn(&ViewModel) -> Option<Box<dyn Screen>>,
) -> Registered {
    Registered {
        name,
        opens: Opens::Alone(opens),
        stand_in: None,
    }
}

/// A screen opened as `name:WORDS` (`Opens::Worded`).
const fn worded(name: &'static str, opens: OpensWorded) -> Registered {
    Registered {
        name,
        opens: Opens::Worded(opens),
        stand_in: None,
    }
}

/// A page of the options (`Opens::Page`).
const fn page(name: &'static str) -> Registered {
    Registered {
        name,
        opens: Opens::Page,
        stand_in: None,
    }
}

fn boxed(screen: impl Screen + 'static) -> Option<Box<dyn Screen>> {
    Some(Box::new(screen))
}

/// Every screen that opens by name, in one place. A new screen is a module
/// above and one entry here.
pub const SCREENS: &[Registered] = &[
    worded("catalogue_list", |then, vm| {
        boxed(catalogue_list::CatalogueList::new(then.unwrap_or(""), vm))
    })
    .stands_in(catalogue_list::stand_in),
    worded("campaign", |then, _| boxed(campaign::Campaign::new(then?))),
    worded("chargen", |then, _| boxed(chargen::Chargen::new(then?)?)).stands_in(chargen::stand_in),
    worded("story_restore", |then, vm| {
        boxed(message::Restore::new(then?, vm))
    }),
    worded("message_box", |then, _| {
        boxed(message::Message::told(then?)?)
    }),
    worded("pages", |then, vm| {
        boxed(message::Pages::new(then.unwrap_or("0"), vm)?)
    }),
    worded("upgrade", |then, _| boxed(upgrade::Upgrade::new(then?)?)).stands_in(upgrade::stand_in),
    worded(container::HOW_MANY, |then, _| {
        boxed(container::HowMany::new(then?)?)
    }),
    worded("store_confirm", |then, _| {
        boxed(store::Confirm::new(then?)?)
    }),
    worded("return_confirm", |then, _| {
        boxed(map::ReturnConfirm::new(then?)?)
    }),
    worded("quit_confirm", |then, _| {
        boxed(options_in_game::Quit::new(then?)?)
    }),
    worded(options_in_game::LOAD_ASK, |then, _| {
        boxed(options_in_game::QuickLoad::new(then?))
    }),
    worded("save_overwrite", |then, _| {
        boxed(save_load::Overwrite::new(then?))
    }),
    worded("save_name", |then, _| {
        boxed(save_load::SaveName::new(then?))
    }),
    worded("save_delete", |then, _| {
        boxed(save_groups::DeleteSaves::new(then?))
    }),
    worded("save_rename", |then, _| {
        boxed(save_groups::RenameBox::new(then?)?)
    }),
    worded("inventory", |then, _| match then {
        Some(item) => boxed(tab::Tab::new(pages::Inventory::at_datapad(
            item.parse().ok()?,
        ))),
        None => boxed(tab::Tab::new(pages::Inventory::default())),
    }),
    worded("key_entry", |then, vm| {
        boxed(key_mapping::KeyEntry::new(then?, vm))
    }),
    worded(bind_more::ASK, |then, _| boxed(bind_more::Ask::new(then?)?)),
    worded(bind_more::CHOOSE, |then, vm| {
        boxed(bind_more::Choose::new(then?, vm)?)
    }),
    screen(combat_options::NAME, |_| {
        boxed(combat_options::CombatOptions::default())
    }),
    screen(key_mapping::NAME, |vm| {
        boxed(key_mapping::KeyMapping::new(vm))
    }),
    screen(key_mapping::MOUSE, |vm| {
        boxed(key_mapping::KeyMapping::mouse(vm))
    }),
    // The controller menu's Bindings and Layout tabs, by their names
    // alone, or showing an action the other tab showed (`pad_menu::show`).
    worded(pad_menu::BINDINGS, |then, vm| {
        boxed(key_mapping::KeyMapping::pad_showing(vm, then))
    }),
    worded(pad_presets::NAME, |then, vm| {
        boxed(pad_presets::PadPresets::showing(vm, then))
    }),
    worded(pad_presets::CONFIRM, |then, vm| {
        boxed(pad_presets::Confirm::new(then?, vm)?)
    }),
    // The box Save as new preset opens while every slot is full.
    screen(pad_presets::FULL_BOX, |_| {
        boxed(message::Message::new(pad_presets::FULL_WORDS))
    }),
    worded(pad_presets::RENAME, |then, vm| {
        boxed(pad_presets::Rename::new(then?, vm)?)
    }),
    worded(pad_unsaved::REPLACE_YOURS, |then, _| {
        boxed(pad_unsaved::ReplaceYours::new(then.unwrap_or("")))
    }),
    screen(graphics::GRAPHICS, |vm| boxed(graphics::Graphics::new(vm)))
        .stands_in(graphics::stand_in),
    screen(keep_settings::KEEP_SETTINGS, |vm| {
        boxed(keep_settings::KeepSettings::new(vm))
    })
    .stands_in(keep_settings::keep_stand_in),
    screen("main_menu", |_| boxed(main_menu::MainMenu)),
    screen("layout_test", |_| boxed(layout_test::LayoutTest::new())),
    screen("join", |_| boxed(join::Join::new())),
    screen("container", |_| boxed(container::Container::default())),
    screen("computer", |_| boxed(computer::Computer)),
    screen("debug_character", |_| {
        boxed(debug_character::DebugCharacter::default())
    }),
    screen("options_in_game", |_| {
        boxed(tab::Tab::new(options_in_game::OptionsInGame))
    }),
    screen("equip", |_| boxed(tab::Tab::new(pages::Equip::default()))),
    screen("character", |_| {
        boxed(tab::Tab::new(pages::Character::default()))
    })
    .stands_in(pages::character_stand_in),
    screen("abilities", |_| {
        boxed(tab::Tab::new(pages::Abilities::default()))
    }),
    screen("action_bar", |vm| {
        boxed(tab::Tab::new(action_bar::ActionBar::new(vm)))
    }),
    screen("messages", |_| {
        boxed(tab::Tab::new(pages::Messages::default()))
    }),
    screen("map", |_| boxed(tab::Tab::new(map::Map::default()))),
    screen("journal", |_| {
        boxed(tab::Tab::new(journal::Journal::default()))
    }),
    screen("store", |_| boxed(store::Store::default())),
    screen("upgrade_select", |_| {
        boxed(upgrade::UpgradeSelect::default())
    }),
    screen("workbench", |_| boxed(workbench::Workbench::new(false))).stands_in(workbench::stand_in),
    screen("chemical", |_| boxed(workbench::Workbench::new(true)))
        .stands_in(workbench::lab_stand_in),
    screen("levelup", |vm| boxed(chargen::Chargen::level_up(vm)?)).stands_in(chargen::stand_in),
    screen("death", |_| {
        boxed(message::Message::new(crate::strings::FALLEN))
    }),
    screen("lost", |vm| boxed(lost::Lost::new(vm))).stands_in(lost::stand_in),
    screen("party", |vm| boxed(party::Party::new(vm))).stands_in(party::stand_in),
    screen("galaxymap", |vm| boxed(galaxy_map::GalaxyMap::new(vm)?)),
    screen("credits", |_| boxed(credits::Credits::default())).stands_in(credits::stand_in),
    screen("pazaak_wager", |_| boxed(pazaak::Wager::default())),
    screen("pazaak_setup", |_| boxed(pazaak::Setup::default())),
    screen("pazaak_game", |_| boxed(pazaak::Game::default())).stands_in(pazaak::stand_in),
    screen("solo", |_| boxed(new_or_load::NewOrLoad::solo())),
    screen("save", |_| boxed(save_load::SaveLoad::saving())),
    screen("load", |_| boxed(save_load::SaveLoad::loading())),
    screen("host", |_| boxed(new_or_load::NewOrLoad::host())),
    screen("loading", |_| boxed(loading::Loading)).stands_in(loading::stand_in),
    screen("lobby", |vm| boxed(lobby::Lobby::new(vm))).stands_in(lobby::stand_in),
    screen("report", |_| boxed(report::Report::default())),
    // The box that says which controller actions an update left without a
    // button (`pad_menu::UNBOUND_NOTICE`), over the controller menu.
    // The box that says once, over the main menu, that an update made the
    // controller's bindings Default (`pad_menu::ORIGINAL_NOTICE`).
    screen(pad_menu::ORIGINAL_BOX, |_| {
        boxed(pad_menu::Original::default())
    }),
    screen(pad_menu::UNBOUND_BOX, |vm| {
        boxed(message::Message::new(&pad_menu::unbound_words(
            &pad_menu::unbound_labels(vm),
        )))
    }),
    screen("message", |vm| {
        boxed(message::Message::new(
            vm.session.error.as_deref().unwrap_or(""),
        ))
    }),
    page("options"),
    page("options_gameplay"),
    page("options_controller"),
    page("options_aim_assist"),
    page("options_aim_hip"),
    page("options_aim_ads"),
    page("options_interface"),
    page("options_sabers"),
    page("options_sound"),
    page("options_sound_advanced"),
    page("options_camera"),
    page("options_camera_default"),
    page("options_camera_melee"),
    page("options_camera_guns"),
    page("options_reticle"),
    page("options_health_fx"),
    page(crate::feedback::PAGE),
];

/// The entry of `SCREENS` that opens the screen named `name`, if one does:
/// the entry named as `name` is, or as its words before a colon.
pub fn registered(name: &str) -> Option<&'static Registered> {
    let base = name.split_once(':').map_or(name, |(base, _)| base);
    SCREENS.iter().find(|screen| screen.name == base)
}

/// The screen named `name`, if there is one.
pub fn open(name: &str, vm: &ViewModel) -> Option<Box<dyn Screen>> {
    let then = name.split_once(':').map(|(_, then)| then);
    match (registered(name)?.opens, then) {
        (Opens::Alone(opens), None) => opens(vm),
        (Opens::Alone(_) | Opens::Page, Some(_)) => None,
        (Opens::Page, None) => options::page(name, vm),
        (Opens::Worded(opens), then) => opens(then, vm),
    }
}

/// `vm` given what the story stage gives the screen `name`: its stand-ins
/// (`Registered::stand_in`), and for a page of the in-game menu a game
/// played alone, with a party of three, where the player may save and load.
pub fn stand_in(
    name: &str,
    source: &mut dyn crate::catalogue::Source,
    vm: &mut ViewModel,
) -> Result<(), String> {
    if let Some(stand_in) = registered(name).and_then(|screen| screen.stand_in) {
        stand_in(source, vm)?;
    }
    if tabs::under_tabs(name) {
        vm.here = Some(crate::vm::SaveView::default());
        vm.load_in_play = true;
        vm.party = vec![crate::vm::MemberView::default(); 3];
    }
    Ok(())
}

/// Any layout, shown as it is: nothing it holds does anything, Back
/// closes it (`ui show <layout>`).
pub struct Layout(pub String);

impl Screen for Layout {
    fn id(&self) -> ScreenId {
        ScreenId("layout")
    }

    fn layout(&self) -> &str {
        &self.0
    }

    fn press(&mut self, _: &str, _: &ViewModel, _: &mut Vec<Intent>) {}
}

/// A copy of `gui`'s control `from`, tagged `tag`, one row's pitch below it
/// (the gap above it, from the control over it in its column), its focus
/// threaded between `from` and what `from` led down to. Nothing without
/// `from`.
pub(crate) fn copy_below(gui: &mut fmt_odyssey::gui::Gui, from: &str, tag: &str) {
    let Some(original) = gui.find(from).cloned() else {
        return;
    };
    let above = gui
        .controls
        .iter()
        .filter(|control| control.extent.left == original.extent.left)
        .map(|control| control.extent.top)
        .filter(|top| *top < original.extent.top)
        .max();
    let pitch = above.map_or(original.extent.height, |top| original.extent.top - top);
    let id = gui
        .controls
        .iter()
        .map(|control| control.id)
        .max()
        .unwrap_or(0)
        + 1;
    let mut copy = fmt_odyssey::gui::Control {
        id,
        tag: tag.into(),
        ..original.clone()
    };
    copy.extent.top += pitch;
    if let Some(links) = copy.moveto.as_mut() {
        links.up = original.id;
    }
    for control in &mut gui.controls {
        let Some(links) = control.moveto.as_mut() else {
            continue;
        };
        if control.id == original.id {
            links.down = id;
        } else if links.up == original.id {
            links.up = id;
        }
    }
    let at = gui
        .controls
        .iter()
        .position(|control| control.tag == original.tag);
    gui.controls
        .insert(at.map_or(gui.controls.len(), |at| at + 1), copy);
}

/// Copies of `gui`'s control `style`, tagged `tags`, stacked under the
/// control `after` with `gap` between them and as wide as it, focus
/// threaded from `after` through them to what `after` led down to.
/// Nothing without both.
pub(crate) fn stack_under(
    gui: &mut fmt_odyssey::gui::Gui,
    (style, after): (&str, &str),
    tags: &[&str],
    gap: i32,
) {
    let (Some(style), Some(after)) = (gui.find(style).cloned(), gui.find(after).cloned()) else {
        return;
    };
    let below = after.moveto.as_ref().map(|links| links.down);
    let first = gui
        .controls
        .iter()
        .map(|control| control.id)
        .max()
        .unwrap_or(0)
        + 1;
    let mut top = after.extent.top + after.extent.height + gap;
    let mut up = after.id;
    for (n, tag) in tags.iter().enumerate() {
        let id = first + n as i32;
        let mut copy = fmt_odyssey::gui::Control {
            id,
            tag: (*tag).into(),
            ..style.clone()
        };
        copy.extent.top = top;
        copy.extent.left = after.extent.left;
        copy.extent.width = after.extent.width;
        if let Some(links) = copy.moveto.as_mut() {
            links.up = up;
            links.down = if n + 1 < tags.len() {
                id + 1
            } else {
                below.unwrap_or(id)
            };
        }
        top += style.extent.height + gap;
        up = id;
        gui.controls.push(copy);
    }
    let last = up;
    for control in &mut gui.controls {
        let Some(links) = control.moveto.as_mut() else {
            continue;
        };
        if control.id == after.id {
            links.down = first;
        } else if below == Some(control.id) && links.up == after.id {
            links.up = last;
        }
    }
}

/// `gui`'s controls `tags` moved up or down together, so that the first of
/// them starts where the control `to` starts. Nothing without both.
pub(crate) fn raise_to(gui: &mut fmt_odyssey::gui::Gui, tags: &[&str], to: &str) {
    let (Some(first), Some(to)) = (tags.first().and_then(|tag| gui.find(tag)), gui.find(to)) else {
        return;
    };
    let by = to.extent.top - first.extent.top;
    shift(gui, tags, by);
}

/// `gui`'s controls `tags` moved down by the height of the control `like`
/// and `gap`: room for one more such control above them. Nothing without
/// `like`.
pub(crate) fn lower_by(gui: &mut fmt_odyssey::gui::Gui, tags: &[&str], like: &str, gap: i32) {
    let Some(like) = gui.find(like) else {
        return;
    };
    let by = like.extent.height + gap;
    shift(gui, tags, by);
}

/// `gui`'s controls `tags` made as tall as the control `like`, each keeping
/// its top: check boxes as tall as a button, so more fit. Nothing without
/// `like`.
pub(crate) fn as_tall(gui: &mut fmt_odyssey::gui::Gui, tags: &[&str], like: &str) {
    let Some(height) = gui.find(like).map(|like| like.extent.height) else {
        return;
    };
    for control in &mut gui.controls {
        if tags.contains(&control.tag.as_str()) {
            control.extent.height = height;
        }
    }
}

/// `gui`'s controls `pairs` two to a row (left, right) between the
/// controls `after` and `before`: each row as wide as `after`, its two
/// controls `gap` apart, and each as tall as it was. The rows share the
/// room from `gap` under `after` to `gap` over `before`, each in the
/// middle of its share. Nothing without both.
pub(crate) fn pairs_between(
    gui: &mut fmt_odyssey::gui::Gui,
    pairs: &[(&str, &str)],
    (after, before): (&str, &str),
    gap: i32,
) {
    let (Some(after), Some(before)) = (
        gui.find(after).map(|after| after.extent),
        gui.find(before).map(|before| before.extent),
    ) else {
        return;
    };
    let start = after.top + after.height + gap;
    let foot = before.top - gap;
    let rows = pairs.len().max(1) as i32;
    let share = (foot - start + gap) / rows;
    let half = (after.width - gap) / 2;
    for (row, (left, right)) in (0..).zip(pairs) {
        for (tag, at) in [(left, after.left), (right, after.left + half + gap)] {
            if let Some(control) = gui.controls.iter_mut().find(|control| control.tag == *tag) {
                let height = control.extent.height;
                control.extent.top = start + row * share + (share - gap - height).max(0) / 2;
                control.extent.left = at;
                control.extent.width = half;
            }
        }
    }
}

/// `gui`'s control `tag` made taller or shorter, its top kept, so that its
/// foot stands `gap` over the top of the control `to`: a box grown down to
/// the control under it. Nothing without both.
pub(crate) fn reach_to(gui: &mut fmt_odyssey::gui::Gui, (tag, to): (&str, &str), gap: i32) {
    let Some(to) = gui.find(to).map(|to| to.extent.top) else {
        return;
    };
    if let Some(control) = gui.controls.iter_mut().find(|control| control.tag == tag) {
        control.extent.height = to - gap - control.extent.top;
    }
}

/// `gui`'s controls `tags` moved up or down together, so that the last of
/// them ends at the foot of the box `within`, as far above it as the
/// box's first control `top` is under its top. Nothing without them.
pub(crate) fn to_foot(gui: &mut fmt_odyssey::gui::Gui, tags: &[&str], (within, top): (&str, &str)) {
    let (Some(last), Some(within), Some(top)) = (
        tags.last()
            .and_then(|tag| gui.find(tag))
            .map(|last| last.extent),
        gui.find(within).map(|within| within.extent),
        gui.find(top).map(|top| top.extent),
    ) else {
        return;
    };
    let margin = top.top - within.top;
    let by = within.top + within.height - margin - (last.top + last.height);
    shift(gui, tags, by);
}

/// `gui`'s controls `tags` moved `by` pixels down (up below 0).
fn shift(gui: &mut fmt_odyssey::gui::Gui, tags: &[&str], by: i32) {
    for control in &mut gui.controls {
        if tags.contains(&control.tag.as_str()) {
            control.extent.top += by;
        }
    }
}

/// Every focus link of `gui`'s controls cleared, so the arrows and the pad
/// move the focus to the nearest control in the direction pressed. A page
/// whose controls were moved around uses this, as its layout's links no
/// longer match where the controls stand.
pub(crate) fn unlink(gui: &mut fmt_odyssey::gui::Gui) {
    for control in &mut gui.controls {
        control.moveto = None;
    }
}

/// The id after the highest id of `gui`'s controls, for a control a screen
/// adds to its layout.
pub(crate) fn next_id(gui: &fmt_odyssey::gui::Gui) -> i32 {
    gui.controls
        .iter()
        .map(|control| control.id)
        .max()
        .unwrap_or(0)
        + 1
}

/// Adds a copy of `gui`'s control `from`, tagged `tag`, `gap` right of it
/// and as wide as it. The focus goes left and right between the two.
/// Returns the copy, which the caller may resize. Nothing happens without
/// `from`.
pub(crate) fn copy_beside<'g>(
    gui: &'g mut fmt_odyssey::gui::Gui,
    from: &str,
    tag: &str,
    gap: i32,
) -> Option<&'g mut fmt_odyssey::gui::Control> {
    let original = gui.find(from).cloned()?;
    let id = next_id(gui);
    let mut copy = fmt_odyssey::gui::Control {
        id,
        tag: tag.into(),
        ..original.clone()
    };
    copy.extent.left = original.extent.left + original.extent.width + gap;
    if let Some(links) = copy.moveto.as_mut() {
        links.left = original.id;
        links.right = original.id;
    }
    if let Some(links) = gui
        .controls
        .iter_mut()
        .find(|control| control.id == original.id)
        .and_then(|control| control.moveto.as_mut())
    {
        links.right = id;
        links.left = id;
    }
    gui.controls.push(copy);
    gui.controls.last_mut()
}

/// `gui`'s control `tag` moved under the control `after`, `gap` below it and
/// as wide as it (its focus links kept). Nothing without both.
pub(crate) fn move_under(gui: &mut fmt_odyssey::gui::Gui, (tag, after): (&str, &str), gap: i32) {
    let Some(after) = gui.find(after).map(|after| after.extent) else {
        return;
    };
    if let Some(control) = gui.controls.iter_mut().find(|control| control.tag == tag) {
        control.extent.top = after.top + after.height + gap;
        control.extent.left = after.left;
        control.extent.width = after.width;
    }
}

/// `gui`'s control `tag` drawn as the control `like` is (its kind, borders
/// and text style), kept where it is, as it is named and linked: a check
/// box made a button. Nothing without both.
pub(crate) fn look_like(gui: &mut fmt_odyssey::gui::Gui, (tag, like): (&str, &str)) {
    let Some(like) = gui.find(like).cloned() else {
        return;
    };
    if let Some(control) = gui.controls.iter_mut().find(|control| control.tag == tag) {
        *control = fmt_odyssey::gui::Control {
            id: control.id,
            tag: std::mem::take(&mut control.tag),
            parent: control.parent,
            extent: control.extent,
            moveto: control.moveto.take(),
            ..like
        };
    }
}

/// How tall the rows of the item lists are drawn, as a share of the height
/// their layout gives them: seven ninths. Five ninths (the share measured
/// on KOTOR 2's save list) made them too short, and the full height too
/// tall, so the share is halfway between. kjk's save list keeps the row
/// height its layout gives it.
pub(crate) const ITEM_ROW_SHARE: f32 = 7.0 / 9.0;

/// Makes the rows of the item lists named `tags` in `gui`
/// `ITEM_ROW_SHARE` of the height their layout gives them.
/// The icon beside each row's words is as tall as its row, so it shrinks
/// with it. A KOTOR 1 item row (`ProtoItem`) keeps its height.
pub fn fit_item_rows(gui: &mut fmt_odyssey::gui::Gui, tags: &[&str]) {
    use fmt_odyssey::gui::{Control, Kind};
    fn find<'a>(controls: &'a mut [Control], tag: &str) -> Option<&'a mut Control> {
        for control in controls {
            if control.tag == tag {
                return Some(control);
            }
            if let Some(found) = find(&mut control.children, tag) {
                return Some(found);
            }
        }
        None
    }
    for tag in tags {
        let Some(proto) = find(&mut gui.controls, tag).and_then(|list| list.proto.as_deref_mut())
        else {
            continue;
        };
        if proto.kind == Kind::ProtoItem {
            continue;
        }
        let tall = (proto.extent.height as f32 * ITEM_ROW_SHARE).round() as i32;
        if tall > 0 {
            proto.extent.height = tall;
        }
    }
}
