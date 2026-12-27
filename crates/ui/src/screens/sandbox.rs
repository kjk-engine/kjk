//! Sandbox selectors using KJK's full-screen list and preview layout.

use fmt_odyssey::gui::{Control, Gui, MoveTo};

use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Row};
use crate::sandbox::{Destination, MAPS};
use crate::screen::{Screen, ScreenId};
use crate::screens::tab::{hidden, image, text};
use crate::strings::sandbox as words;
use crate::vm::ViewModel;

const SEARCH: &str = "EDIT_SB_AREA";
const MAP_LIST: &str = "LB_MAPS";
const MODULES: &str = "LB_GAMES";
const CONTINUE: &str = "BTN_SAVELOAD";
const BACK: &str = "BTN_BACK";
const DELETE: &str = "BTN_DELETE";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedCharacter {
    /// The binary save decoded and contained the player.
    pub compatible: bool,
    pub game: vfs::Game,
    pub id: String,
    pub label: String,
    pub from_sandbox: bool,
    pub resume_only: bool,
    pub portrait_row: Option<(u16, u8)>,
    pub portrait: Option<String>,
}

pub struct Page {
    pad_search: super::sandbox::SearchPad,
    search: crate::edit::EditBox,
    filter: String,
    selected_character: Option<(String, bool)>,
    character: Option<&'static Destination>,
    map: usize,
    module: usize,
    game: vfs::Game,
    travel: bool,
}

impl Default for Page {
    fn default() -> Self {
        let map = MAPS
            .iter()
            .position(|(_, entries)| entries.iter().any(|entry| entry.id == "tat_m18aa"))
            .unwrap_or(0);
        let module = MAPS[map]
            .1
            .iter()
            .position(|entry| entry.id == "tat_m18aa")
            .unwrap_or(0);
        Self {
            pad_search: Default::default(),
            search: crate::edit::EditBox::new(40),
            filter: String::new(),
            character: None,
            selected_character: None,
            map,
            module,
            game: vfs::Game::Kotor1,
            travel: false,
        }
    }
}

impl Page {
    pub fn choose(vm: &ViewModel) -> Self {
        let game = vm
            .session
            .campaign
            .or_else(|| vm.campaigns.first().copied())
            .unwrap_or(vfs::Game::Kotor1);
        Self {
            travel: false,
            ..Self::travel(game)
        }
    }

    fn quick_start(&self, vm: &ViewModel) -> bool {
        self.character.is_some() && self.selected(vm).is_none()
    }

    fn available(destination: &Destination, vm: &ViewModel) -> bool {
        let modules = if destination.game == vfs::Game::Kotor2 {
            &vm.sandbox.tsl_modules
        } else {
            &vm.sandbox.k1_modules
        };
        (vm.campaigns.is_empty() || vm.campaigns.contains(&destination.game))
            && modules
                .as_ref()
                .is_some_and(|modules| modules.contains(destination.module))
    }

    fn matches(&self, map: usize, entry: &Destination, vm: &ViewModel) -> bool {
        Self::available(entry, vm)
            && (self.filter.is_empty()
                || [MAPS[map].0, entry.label, entry.module, entry.id]
                    .iter()
                    .any(|word| word.to_lowercase().contains(&self.filter)))
    }

    fn visible_map(&self, vm: &ViewModel) -> Option<usize> {
        MAPS[self.map]
            .1
            .iter()
            .any(|entry| self.matches(self.map, entry, vm))
            .then_some(self.map)
    }

    fn visible_modules<'a>(
        &'a self,
        vm: &'a ViewModel,
    ) -> impl Iterator<Item = (usize, &'static Destination)> + 'a {
        let mut modules: Vec<_> = self
            .visible_map(vm)
            .into_iter()
            .flat_map(|map| MAPS[map].1.iter())
            .enumerate()
            .filter(|(_, entry)| self.matches(self.map, entry, vm))
            .collect();
        modules.sort_by_cached_key(|(_, entry)| entry.label.to_ascii_lowercase());
        modules.into_iter()
    }

    pub fn travel(game: vfs::Game) -> Self {
        let mut page = Self {
            game,
            travel: true,
            ..Self::default()
        };
        if game == vfs::Game::Kotor2 {
            page.focus_module("101per");
        }
        page
    }

    fn focus_module(&mut self, module: &str) {
        for (map, (_, entries)) in MAPS.iter().enumerate() {
            if let Some(index) = entries
                .iter()
                .position(|entry| entry.module.eq_ignore_ascii_case(module))
            {
                self.map = map;
                self.module = index;
                break;
            }
        }
    }

    pub fn travel_from(game: vfs::Game, vm: &ViewModel) -> Self {
        let mut page = Self::travel(game);
        if let Some(here) = &vm.here {
            page.focus_module(&here.module);
        }
        page
    }

    fn visible_maps<'a>(
        &'a self,
        vm: &'a ViewModel,
    ) -> impl Iterator<Item = (usize, &'static str)> + 'a {
        let mut maps: Vec<_> = MAPS
            .iter()
            .enumerate()
            .filter_map(|(index, (name, modules))| {
                modules
                    .iter()
                    .any(|entry| self.matches(index, entry, vm))
                    .then_some((index, *name))
            })
            .collect();
        maps.sort_by_cached_key(|(_, name)| name.to_ascii_lowercase());
        maps.into_iter()
    }

    pub fn character(id: &str, game: vfs::Game) -> Option<Self> {
        let destination = crate::sandbox::destination_by_id(id)?;
        Some(Self {
            character: Some(destination),
            game,
            ..Self::default()
        })
    }

    fn saved_characters<'a>(&self, vm: &'a ViewModel) -> impl Iterator<Item = &'a SavedCharacter> {
        let game = self.game;
        vm.sandbox
            .characters
            .iter()
            .filter(move |save| save.game == game)
    }

    fn selected<'a>(&self, vm: &'a ViewModel) -> Option<(usize, &'a SavedCharacter)> {
        let (id, sandbox) = self.selected_character.as_ref()?;
        self.saved_characters(vm)
            .enumerate()
            .find(|(_, save)| save.id == *id && save.from_sandbox == *sandbox)
    }

    fn destination(&self, vm: &ViewModel) -> Option<&'static Destination> {
        let map = self.visible_map(vm)?;
        MAPS[map]
            .1
            .get(self.module)
            .filter(|entry| self.matches(map, entry, vm))
    }
}

fn list<'a>(names: impl Iterator<Item = &'a str>, selected: Option<usize>) -> ControlState {
    selection(
        names.map(|name| Row {
            text: crate::strings::bytes(name),
            ..Row::default()
        }),
        selected,
        false,
    )
}

pub(super) fn selection(
    rows: impl Iterator<Item = Row>,
    selected: Option<usize>,
    pick: bool,
) -> ControlState {
    ControlState {
        list: Some(ListView {
            rows: rows.collect(),
            selected,
            fit: pick,
            pick,
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

fn inset_list(list: &mut Control, top: i32, height: i32, row_height: i32) {
    list.extent.top += top;
    list.extent.height = height;
    list.padding = 2;
    if let Some(row) = list.proto.as_deref_mut() {
        row.extent.top = list.extent.top + row_height / 3;
        row.extent.height = row_height;
    }
    if let Some(scrollbar) = list.scrollbar.as_deref_mut() {
        scrollbar.extent.top += top;
        scrollbar.extent.height = height;
    }
}

impl Screen for Page {
    fn id(&self) -> ScreenId {
        ScreenId(if self.character.is_some() {
            "sandbox_character"
        } else if self.travel {
            "sandbox_travel"
        } else {
            "sandbox_destination"
        })
    }

    fn layout(&self) -> &str {
        "saveload"
    }

    fn reshapes(&mut self) -> bool {
        std::mem::take(&mut self.pad_search.changed)
    }
    fn pad_hints(&self, _: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        self.pad_search
            .field
            .map(|_| crate::keyboard::Keyboard::hints())
    }
    fn key(&mut self, key: crate::input::Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        let Some(field) = self.pad_search.field else {
            return false;
        };
        let mut keys = self.pad_search.keys;
        let used = self.edit(field).is_some_and(|edit| keys.key(key, edit));
        self.pad_search.keys = keys;
        used
    }
    fn search_results(&self, tag: &str) -> Option<&'static str> {
        (tag == SEARCH).then_some(MODULES)
    }
    fn edit(&mut self, tag: &str) -> Option<&mut crate::edit::EditBox> {
        (self.character.is_none() && tag == SEARCH).then_some(&mut self.search)
    }

    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        if !vm.pad_playing
            && let Some(field) = self.pad_search.field
        {
            self.pad_search.dismiss(Some(field));
        }
        if self.character.is_some() || self.search.untouched() {
            return;
        }
        let query = self.search.as_str().trim().to_lowercase();
        if self.filter == query {
            return;
        }
        self.filter = query;
        if self.visible_map(vm).is_none() {
            let first = self.visible_maps(vm).next().map(|(map, _)| map);
            if let Some(map) = first {
                self.map = map;
            }
        }
        if self.destination(vm).is_none() {
            let first = self.visible_modules(vm).next().map(|(module, _)| module);
            if let Some(module) = first {
                self.module = module;
            }
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        if self.pad_search.field.is_some()
            && let Some(state) = self.pad_search.keys.state(&control.tag, true)
        {
            return state;
        }
        match control.tag.as_str() {
            "LBL_PANELNAME" => {
                let title = if self.character.is_some() {
                    words::PICK_A_CHARACTER
                } else {
                    words::SANDBOX_DESTINATION
                };
                let game = if self.game == vfs::Game::Kotor2 {
                    crate::strings::KOTOR_2
                } else {
                    crate::strings::KOTOR_1
                };
                if self.character.is_some() {
                    text(format!("{title} ({game})"))
                } else {
                    text(title)
                }
            }
            SEARCH => text(words::SEARCH_AREA),
            MAP_LIST => list(
                self.visible_maps(vm).map(|(_, name)| name),
                self.visible_maps(vm).position(|(map, _)| map == self.map),
            ),
            MODULES if self.character.is_some() => ControlState {
                list: Some(ListView {
                    rows: std::iter::once(Row {
                        text: crate::strings::bytes(words::NEW_CHARACTER),
                        ..Row::default()
                    })
                    .chain(self.saved_characters(vm).map(|save| Row {
                        text: if save.compatible {
                            crate::strings::bytes(&save.label)
                        } else {
                            crate::strings::bytes(&format!("{} (incompatible save)", save.label))
                        },
                        badge: save.portrait.clone(),
                        ..Row::default()
                    }))
                    .collect(),
                    selected: Some(self.selected(vm).map_or(0, |(index, _)| index + 1)),
                    ..ListView::default()
                }),
                ..ControlState::default()
            },
            MODULES => list(
                self.visible_modules(vm).map(|(_, entry)| entry.label),
                self.visible_modules(vm).position(|(module, _)| {
                    self.visible_map(vm) == Some(self.map) && module == self.module
                }),
            ),
            "LBL_SANDBOX_MAP" => text(words::MAP),
            "LBL_SANDBOX_MODULE" => text(words::MODULE),
            "LBL_PLANETNAME" if self.character.is_none() => {
                text(self.destination(vm).map_or("", |entry| entry.label))
            }
            "LBL_SCREENSHOT" if self.character.is_none() => {
                let Some(destination) = self.destination(vm) else {
                    return image(None);
                };
                image(
                    (!destination.preview.is_empty())
                        .then(|| crate::assets::preview(destination.game, destination.preview)),
                )
            }
            CONTINUE if self.character.is_none() && self.destination(vm).is_none() => {
                crate::screens::tab::enabled(false)
            }
            CONTINUE if self.selected(vm).is_some_and(|(_, save)| save.resume_only) => hidden(),
            CONTINUE => ControlState {
                disabled: self.selected(vm).is_some_and(|(_, save)| !save.compatible),
                ..text(if self.character.is_some() {
                    if self.selected(vm).is_none() {
                        words::CREATE_CHARACTER
                    } else {
                        words::USE_CHARACTER
                    }
                } else if self.travel {
                    words::CHANGE_MAP
                } else {
                    words::CONTINUE
                })
            },
            "LBL_BAR4" if self.character.is_some() => hidden(),
            "BTN_RESUME" if self.quick_start(vm) => text(if self.game == vfs::Game::Kotor2 {
                words::QUICK_START_TSL
            } else {
                words::QUICK_START
            }),
            "BTN_RESUME"
                if self
                    .selected(vm)
                    .is_some_and(|(_, save)| save.from_sandbox && save.compatible) =>
            {
                text(words::RESUME)
            }
            "BTN_RESUME" => hidden(),
            DELETE
                if self
                    .selected(vm)
                    .is_some_and(|(_, save)| save.from_sandbox && !save.resume_only) =>
            {
                text(words::DELETE)
            }
            BACK => text(words::BACK),
            "LBL_PLANETNAME" | "LBL_SCREENSHOT" | "LBL_AREANAME" | "LBL_TIMEPLAYED" | "LBL_PM1"
            | "LBL_PM2" | "LBL_PM3" | "LBL_PCNAME" | "CB_CLOUDSAVE" | "BTN_FILTER"
            | "BTN_DELETE" => hidden(),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if let Some(field) = self.pad_search.field {
            let mut keys = self.pad_search.keys;
            let pressed = self.edit(field).and_then(|edit| keys.press(tag, edit));
            self.pad_search.keys = keys;
            if matches!(pressed, Some(crate::keyboard::Pressed::Done)) {
                self.pad_search.dismiss(self.search_results(field));
            }
            return;
        }
        if vm.pad_playing
            && let Some(field) = [SEARCH].into_iter().find(|field| *field == tag)
        {
            self.pad_search.show(field);
            return;
        }

        match tag {
            "BTN_RESUME" if self.quick_start(vm) => out.push(Intent::Session(
                crate::intent::SessionIntent::SandboxQuickStart(self.game),
            )),
            "BTN_RESUME" if !self.selected(vm).is_some_and(|(_, save)| save.from_sandbox) => {}
            CONTINUE if self.selected(vm).is_some_and(|(_, save)| save.resume_only) => {}
            CONTINUE | "BTN_RESUME"
                if self.selected(vm).is_some_and(|(_, save)| !save.compatible) => {}
            CONTINUE | "BTN_RESUME" => match self.character {
                Some(destination) if self.selected(vm).is_some() => {
                    if let Some((_, save)) = self.selected(vm) {
                        out.push(Intent::Session(
                            crate::intent::SessionIntent::SandboxSaved {
                                resume: tag == "BTN_RESUME",
                                game: self.game,
                                destination: destination.id,
                                id: save.id.clone(),
                                from_sandbox: save.from_sandbox,
                            },
                        ));
                    }
                }
                Some(destination) => out.push(Intent::OpenFor(
                    "chargen",
                    format!("sandbox:{}:{}", destination.id, self.game.key()),
                )),
                None => {
                    if let Some(destination) = self.destination(vm) {
                        if self.travel {
                            out.push(Intent::SandboxTravel(destination.id));
                        } else {
                            out.push(Intent::OpenFor(
                                "sandbox_character",
                                format!("{}:{}", destination.id, self.game.key()),
                            ));
                        }
                    }
                }
            },
            DELETE => {
                if let Some((_, save)) = self
                    .selected(vm)
                    .filter(|(_, save)| save.from_sandbox && !save.resume_only)
                {
                    out.push(Intent::OpenFor(
                        "sandbox_delete",
                        format!("{}:{}", save.game.key(), save.id),
                    ));
                }
            }
            BACK => out.push(Intent::Close),
            _ => {}
        }
    }

    fn select(&mut self, list: &str, index: usize, vm: &ViewModel) {
        if self.character.is_some() {
            if list == MODULES {
                self.selected_character = index.checked_sub(1).and_then(|index| {
                    self.saved_characters(vm)
                        .nth(index)
                        .map(|save| (save.id.clone(), save.from_sandbox))
                });
            }
            return;
        }
        match list {
            MAP_LIST => {
                let map = self.visible_maps(vm).nth(index).map(|(map, _)| map);
                if let Some(map) = map.filter(|map| *map != self.map) {
                    self.map = map;
                    let first = self.visible_modules(vm).next().map(|(module, _)| module);
                    self.module = first.unwrap_or(0);
                }
            }
            MODULES => {
                let module = self
                    .visible_modules(vm)
                    .nth(index)
                    .map(|(module, _)| module);
                if let Some(module) = module {
                    self.map = self.visible_map(vm).unwrap_or(self.map);
                    self.module = module;
                }
            }
            _ => {}
        }
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, _: &mut Vec<Intent>) {
        self.select(list, index, vm);
    }

    fn primary(&self, list: &str) -> Option<&'static str> {
        (list == MODULES).then_some(
            if self.character.is_some()
                && self
                    .selected_character
                    .as_ref()
                    .is_some_and(|(_, sandbox)| *sandbox)
            {
                "BTN_RESUME"
            } else {
                CONTINUE
            },
        )
    }

    fn activates_primary(&self, list: &str) -> bool {
        self.primary(list).is_some()
    }

    fn shape(&self, gui: &mut Gui) {
        let (Some(list), Some(title)) = (gui.find(MODULES), gui.find("LBL_PLANETNAME")) else {
            return;
        };
        let mut maps = list.clone();
        let title = title.clone();
        let list_id = list.id;
        let picker_width = gui.find("LBL_BAR4").map_or(0, |panel| {
            (panel.extent.left + panel.extent.width - list.extent.left - list.extent.width).max(0)
        });
        let id = |tag| gui.find(tag).map_or(-1, |control| control.id);
        let (next, back, delete) = (id(CONTINUE), id(BACK), id(DELETE));
        let maps_id = gui
            .controls
            .iter()
            .map(|control| control.id)
            .max()
            .unwrap_or(0)
            + 1;
        let moves = |up, down, left, right| {
            Some(MoveTo {
                up,
                down,
                left,
                right,
            })
        };
        let maps_height = gui
            .find(CONTINUE)
            .map_or(0, |control| control.extent.height);
        if self.character.is_none() {
            let heading = title.extent.height.max(1);
            let mut map_label = title.clone();
            map_label.tag = "LBL_SANDBOX_MAP".into();
            map_label.id = maps_id + 1;
            map_label.extent.left = maps.extent.left;
            map_label.extent.top = maps.extent.top;
            map_label.extent.width = maps.extent.width;
            let mut module_label = map_label.clone();
            module_label.tag = "LBL_SANDBOX_MODULE".into();
            module_label.id += 1;
            maps.tag = MAP_LIST.into();
            maps.id = maps_id;
            maps.moveto = moves(-1, list_id, -1, list_id);
            let half = maps.extent.height / 2;
            inset_list(&mut maps, heading, half - heading, heading);
            module_label.extent.top = map_label.extent.top + half;
            for control in &mut gui.controls {
                if control.tag == MODULES {
                    let height = control.extent.height - half - heading;
                    inset_list(control, half + heading, height, heading);
                }
            }
            if let Some(mut search) = gui.find(CONTINUE).cloned() {
                search.tag = SEARCH.into();
                search.own.hint = Some(crate::strings::bytes(words::SEARCH_AREA));
                search.id = maps_id + 3;
                search.extent = map_label.extent;
                map_label.extent.width /= 3;
                search.extent.left += map_label.extent.width;
                search.extent.width -= map_label.extent.width;
                search.moveto = moves(-1, maps_id, -1, -1);
                maps.moveto = moves(search.id, list_id, -1, list_id);
                gui.controls.push(search);
            }
            gui.controls.extend([maps, map_label, module_label]);
        } else if let Some(mut resume) = gui.find(CONTINUE).cloned() {
            resume.id = maps_id;
            resume.tag = "BTN_RESUME".into();
            resume.extent.left = maps.extent.left;
            resume.extent.top = maps.extent.top + maps.extent.height - resume.extent.height;
            resume.extent.width = maps.extent.width + picker_width;
            resume.moveto = moves(list_id, next, back, delete);
            gui.controls.push(resume);
        }
        for control in &mut gui.controls {
            match control.tag.as_str() {
                MODULES => {
                    if self.character.is_some() {
                        control.extent.height -= maps_height + 4;
                        control.extent.width += picker_width;
                        if let Some(row) = control.proto.as_mut() {
                            row.extent.width += picker_width;
                            if let Some(text) = row.text.as_mut() {
                                text.alignment =
                                    fmt_odyssey::gui::align::LEFT | fmt_odyssey::gui::align::MIDDLE;
                            }
                        }
                        if let Some(scrollbar) = control.scrollbar.as_mut() {
                            scrollbar.extent.left += picker_width;
                            scrollbar.extent.height = control.extent.height;
                        }
                    }
                    control.moveto = moves(
                        if self.character.is_some() {
                            -1
                        } else {
                            maps_id
                        },
                        next,
                        -1,
                        next,
                    )
                }
                CONTINUE => {
                    let right = if self.character.is_some() {
                        delete
                    } else {
                        back
                    };
                    control.moveto = moves(
                        if self.character.is_some() {
                            maps_id
                        } else {
                            list_id
                        },
                        -1,
                        back,
                        right,
                    );
                }
                BACK => control.moveto = moves(list_id, -1, next, next),
                DELETE if self.character.is_some() => {
                    control.moveto = moves(list_id, -1, back, next)
                }
                _ => {}
            }
        }
        self.pad_search.shape(gui);
    }

    fn focus_to(&mut self, _: &ViewModel) -> Option<String> {
        self.pad_search.focus.take().map(str::to_string)
    }
    fn back(&mut self, out: &mut Vec<Intent>) {
        if let Some(field) = self.pad_search.field {
            self.pad_search.dismiss(Some(field));
        } else {
            out.push(Intent::Close);
        }
    }
    fn first_focus(&self) -> Option<&str> {
        Some(if self.character.is_some() {
            MODULES
        } else {
            MAP_LIST
        })
    }
}

pub struct Delete {
    game: vfs::Game,
    id: Option<String>,
    message: crate::screens::message::Message,
}

impl Delete {
    pub fn new(args: &str, vm: &ViewModel) -> Option<Self> {
        // Catalogue previews have no slot and cannot issue a deletion.
        let mut parts = args.splitn(2, ':');
        let game = vfs::Game::from_key(parts.next()?)?;
        let save = match parts.next() {
            Some(id) => Some(vm.sandbox.characters.iter().find(|save| {
                save.from_sandbox && !save.resume_only && save.game == game && save.id == id
            })?),
            None => None,
        };
        Some(Self {
            game,
            id: save.map(|slot| slot.id.clone()),
            message: crate::screens::message::Message::new(&words::delete_character(
                save.map_or("Sandbox", |slot| &slot.label),
            )),
        })
    }
}

impl Screen for Delete {
    fn id(&self) -> ScreenId {
        ScreenId("sandbox_delete")
    }
    fn layout(&self) -> &str {
        "confirm"
    }
    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LB_MESSAGE" => self.message.state(control, vm),
            "BTN_OK" => text(words::DELETE),
            "BTN_CANCEL" => text(words::CANCEL),
            _ => ControlState::default(),
        }
    }
    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if tag == "BTN_OK"
            && let Some(id) = &self.id
        {
            out.push(Intent::DeleteSandboxCharacter {
                game: self.game,
                id: id.clone(),
            });
        }
        if matches!(tag, "BTN_OK" | "BTN_CANCEL") {
            out.push(Intent::Close);
        }
    }
    fn first_focus(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }
    fn fit_drawn(
        &mut self,
        gui: &mut Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        self.message.fit_drawn(gui, textures, source);
    }
}

/// The pad keyboard temporarily replaces a picker while its filter is edited.
#[derive(Default)]
pub(super) struct SearchPad {
    pub field: Option<&'static str>,
    pub focus: Option<&'static str>,
    pub keys: crate::keyboard::Keyboard,
    pub changed: bool,
}
impl SearchPad {
    pub fn show(&mut self, field: &'static str) {
        self.field = Some(field);
        self.focus = Some(crate::keyboard::first_key());
        self.changed = true;
    }
    pub fn dismiss(&mut self, focus: Option<&'static str>) {
        self.focus = focus;
        self.field = None;
        self.changed = true;
    }
    pub fn shape(&self, gui: &mut Gui) {
        let Some(field) = self.field else { return };
        let (w, h) = gui.frame();
        gui.controls.retain(|control| control.tag == field);
        if let Some(search) = gui.controls.first_mut() {
            search.extent = fmt_odyssey::gui::Rect {
                left: w / 4,
                top: h / 5,
                width: w / 2,
                height: 34,
            };
            search.moveto = None;
        }
        crate::keyboard::shape(
            gui,
            field,
            fmt_odyssey::gui::Rect {
                left: w / 5,
                top: h / 5 + 44,
                width: w * 3 / 5,
                height: h / 2,
            },
        );
    }
}

/// A modal over the live picker. Back and the default selection both cancel.
pub struct Clear(crate::screens::message::Message);
impl Clear {
    pub fn new() -> Self {
        Self(crate::screens::message::Message::new(words::CONFIRM_CLEAR))
    }
}
impl Screen for Clear {
    fn id(&self) -> ScreenId {
        ScreenId("sandbox_clear")
    }
    fn layout(&self) -> &str {
        "confirm"
    }
    fn live_overlay(&self) -> bool {
        true
    }
    fn first_focus(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }
    fn state(&self, c: &Control, vm: &ViewModel) -> ControlState {
        match c.tag.as_str() {
            "LB_MESSAGE" => self.0.state(c, vm),
            "BTN_OK" => text(words::YES),
            "BTN_CANCEL" => text(words::NO),
            _ => ControlState::default(),
        }
    }
    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if tag == "BTN_OK" {
            out.push(Intent::SandboxClearNpcs);
        }
        if matches!(tag, "BTN_CANCEL" | "BTN_OK") {
            out.push(Intent::Close);
        }
    }
    fn fit_drawn(
        &mut self,
        gui: &mut Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        self.0.fit_drawn(gui, textures, source);
    }
}
