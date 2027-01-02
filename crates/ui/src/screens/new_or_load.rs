//! A new game or a saved one (`saveload`), alone or hosted: the list's
//! first row is a new game, the saves under it; hosted, the seats cycle
//! from one to three (KOTOR's party, I30 P1) and the port is typed. Start
//! makes the character (`chargen`) for the new game (asking first which
//! campaign it begins when both games are installed, `campaign`) or loads
//! the save
//! pointed at (hosted for the seats chosen: its guests take its
//! companions, I31); alone, Delete deletes it. Back closes. The list shows
//! one character's saves at a time, and a save can be bookmarked. Playing
//! alone, several saves can be picked and deleted together
//! (`save_groups`).
//!
//! A guest in a game whose guests play characters of their own chooses the
//! character here too, where the project lets it come from another world.
//! The first row is a new character, and a save brings its main character.

use fmt_odyssey::gui::{Control, Gui};

use crate::edit::EditBox;
use crate::input::Key;
use crate::intent::SessionIntent;
use crate::intent::{DEFAULT_PORT, GuestCharacter, Intent};
use crate::paint::ControlState;
use crate::screen::{RowClick, Screen, ScreenId};
use crate::screens::campaign;
use crate::screens::main_menu::SEATS;
use crate::screens::save_groups::planet_and_area;
use crate::screens::save_groups::{self, Browse};
use crate::screens::save_load::{pc_name, save_picture, screenshot, time_played};
use crate::screens::tab::{enabled, hidden, text};
use crate::strings;
use crate::vm::{SaveView, ViewModel};

/// Seats a hosted game may have here.
const MOST_SEATS: u8 = 3;

pub struct NewOrLoad {
    host: bool,
    /// A guest chooses a character for the running game.
    brings: bool,
    seats: u8,
    port: EditBox,
    /// The port typed was refused, and has not changed since.
    refused: Option<Vec<u8>>,
    /// The row pointed at: 0 a new game, then the saves.
    pointed: usize,
    browse: Browse,
}

impl NewOrLoad {
    pub fn solo() -> NewOrLoad {
        NewOrLoad {
            host: false,
            brings: false,
            seats: 1,
            port: EditBox::new(5),
            refused: None,
            pointed: 0,
            browse: Browse::default(),
        }
    }

    pub fn bring() -> NewOrLoad {
        NewOrLoad {
            brings: true,
            ..NewOrLoad::solo()
        }
    }

    pub fn host() -> NewOrLoad {
        NewOrLoad {
            host: true,
            brings: false,
            seats: SEATS,
            port: EditBox::with(&DEFAULT_PORT.to_string(), 5),
            refused: None,
            pointed: 0,
            browse: Browse::default(),
        }
    }

    fn port(&self) -> Option<u16> {
        self.port
            .as_str()
            .parse::<u16>()
            .ok()
            .filter(|port| *port > 0)
    }

    /// The save pointed at, if a save is, among the saves of the character
    /// shown.
    fn save<'v>(&self, vm: &'v ViewModel) -> Option<&'v SaveView> {
        let shown = self.browse.shown(vm);
        let index = self.pointed.min(shown.len()).checked_sub(1)?;
        shown.get(index).copied()
    }

    /// Whether the saves cannot be changed here.
    fn keeps_saves(&self) -> bool {
        self.host || self.brings
    }

    /// The area's name of the save pointed at, or of a new game's first
    /// area.
    fn area<'v>(&self, vm: &'v ViewModel) -> &'v str {
        self.save(vm)
            .map_or(vm.new_game.area.as_str(), |save| save.area.as_str())
    }

    /// A new game's character made (of the campaign picked when both
    /// games are installed, else of the one that is), or the save pointed
    /// at loaded.
    fn start(&mut self, vm: &ViewModel, out: &mut Vec<Intent>) {
        let save = self.save(vm).map(|save| save.id.clone());
        if self.brings {
            match save {
                Some(save) => out.extend([
                    Intent::CloseAll,
                    Intent::Character(GuestCharacter::Saved(save)),
                ]),
                None => out.push(Intent::OpenFor("chargen", "guest".into())),
            }
            return;
        }
        let new_game = |then: String, out: &mut Vec<Intent>| {
            if let Some(active) = vm.session.campaign {
                out.extend(campaign::begin(active, &then));
                return;
            }
            match vm.campaigns[..] {
                [] => out.push(Intent::OpenFor("chargen", then)),
                [only] => out.extend(campaign::begin(only, &then)),
                _ => out.push(Intent::OpenFor("campaign", then)),
            }
        };
        if !self.host {
            match save {
                Some(save) => out.push(Intent::Session(SessionIntent::Solo {
                    save: Some(save),
                    character: None,
                    campaign: None,
                })),
                None => new_game("solo".into(), out),
            }
            return;
        }
        let Some(port) = self.port() else {
            self.refused = Some(self.port.text.clone());
            return;
        };
        match save {
            Some(save) => out.push(Intent::Session(SessionIntent::Host {
                save: Some(save),
                seats: self.seats,
                port,
                character: None,
                campaign: None,
            })),
            None => new_game(format!("host:{}:{port}", self.seats), out),
        }
    }
}

impl Screen for NewOrLoad {
    fn id(&self) -> ScreenId {
        ScreenId(match (self.host, self.brings) {
            (true, _) => "host",
            (false, true) => "bring",
            (false, false) => "solo",
        })
    }

    fn layout(&self) -> &str {
        "saveload"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LBL_PANELNAME" if self.host => text(strings::HOST_TITLE),
            "LBL_PANELNAME" if self.brings => text(strings::OWN_CHARACTER_TITLE),
            "LBL_PANELNAME" => text(strings::SOLO_TITLE),
            "LB_GAMES" => {
                let first = match self.brings {
                    true => strings::NEW_CHARACTER,
                    false => strings::NEW_GAME,
                };
                self.browse.list(Some(first), vm, self.pointed)
            }
            "LBL_PLANETNAME" | "LBL_AREANAME" if self.brings && self.save(vm).is_none() => hidden(),
            "LBL_PLANETNAME" if self.host => ControlState {
                disabled: self.refused.as_ref() == Some(&self.port.text),
                ..ControlState::default()
            },
            "LBL_PLANETNAME" => text(planet_and_area(self.area(vm)).0),
            "LBL_AREANAME" if self.host => text(strings::PORT_HINT),
            "LBL_AREANAME" => text(planet_and_area(self.area(vm)).1),
            "LBL_SCREENSHOT" => match self.save(vm) {
                Some(save) => save_picture(save),
                None if self.brings => hidden(),
                None => screenshot(Some(&vm.new_game.module)),
            },
            "LBL_TIMEPLAYED" => time_played(self.save(vm)),
            "LBL_PCNAME" => text(pc_name(&self.browse, self.save(vm), vm)),
            // The party in the save pointed at. A new game has none yet.
            tag @ ("LBL_PM1" | "LBL_PM2" | "LBL_PM3") => save_groups::party_box(
                tag,
                self.save(vm).map_or(&[][..], |save| save.party.as_slice()),
            ),
            "CB_CLOUDSAVE" => hidden(),
            "BTN_DELETE" if self.brings => hidden(),
            "BTN_DELETE" if self.host => text(format!("{} {}", strings::SEATS, self.seats)),
            "BTN_DELETE" if self.browse.selecting => self.browse.delete_state(vm),
            "BTN_DELETE" => ControlState {
                text: Some(strings::bytes(strings::DELETE)),
                ..enabled(self.save(vm).is_some())
            },
            "BTN_SAVELOAD" => ControlState {
                text: Some(strings::bytes(strings::START)),
                ..enabled(!self.browse.selecting)
            },
            // In select mode, Back reads Cancel and leaves select mode.
            "BTN_BACK" if self.browse.selecting => text(strings::CANCEL),
            "BTN_BACK" => text(strings::BACK),
            tag => self
                .browse
                .state(tag, vm)
                .unwrap_or_else(ControlState::default),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_DELETE" if self.brings => {}
            "BTN_DELETE" if self.host => self.seats = self.seats % MOST_SEATS + 1,
            "BTN_DELETE" if self.browse.selecting => self.browse.delete_picked(vm, out),
            "BTN_DELETE" => {
                if let Some(save) = self.save(vm) {
                    out.push(Intent::DeleteSave(save.id.clone()));
                    self.pointed = 0;
                }
            }
            "BTN_SAVELOAD" => self.start(vm, out),
            "BTN_BACK" => self.back(out),
            tag => {
                if let Some(row) = self.browse.press(tag, vm) {
                    self.pointed = row;
                }
            }
        }
    }

    /// The pad's X, Y, View and B (`Browse::key`), and its bumpers, which
    /// switch characters (`Browse::switch_key`).
    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        if self.browse.switch_key(key, vm, out) {
            self.pointed = 0;
            return true;
        }
        let save = self.save(vm);
        self.browse.key(key, save, vm, self.keeps_saves(), out)
    }

    fn pad_hints(&self, vm: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        Some(self.browse.pad_hints(self.save(vm), vm, self.keeps_saves()))
    }

    fn mouse_hints(&self, vm: &ViewModel) -> Option<Vec<(&'static str, Vec<u8>)>> {
        Some(
            self.browse
                .mouse_hints(self.save(vm), vm, self.keeps_saves()),
        )
    }

    /// A right click on a save's row bookmarks it, a middle click renames
    /// it, and a Ctrl+click picks it in select mode (`Browse::other_click`).
    /// The first row is the new game, which takes none of these.
    fn other_click(
        &mut self,
        _: &str,
        index: usize,
        click: RowClick,
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) -> bool {
        let save = index
            .checked_sub(1)
            .and_then(|index| self.browse.shown(vm).get(index).copied());
        let taken = self
            .browse
            .other_click(save, click, self.keeps_saves(), out);
        if taken && click == RowClick::CtrlLeft {
            self.pointed = index;
        }
        taken
    }

    fn shows_cursor(&self, list: &str) -> bool {
        list == save_groups::LIST
    }

    /// In select mode, the pad's hint for B reads Cancel.
    fn cancels(&self) -> bool {
        self.browse.selecting
    }

    /// A row clicked is selected; Start, or a double click (`primary`),
    /// starts it. In select mode a save's row clicked is picked, or let
    /// go.
    fn row(&mut self, _: &str, index: usize, vm: &ViewModel, _: &mut Vec<Intent>) {
        self.pointed = index;
        if self.browse.selecting
            && let Some(save) = self.save(vm)
        {
            let id = save.id.clone();
            self.browse.pick(&id);
        }
    }

    fn select(&mut self, _: &str, index: usize, _: &ViewModel) {
        self.pointed = index;
    }

    /// A save (or New Game) is chosen as the cursor comes to it: A starts it.
    fn activates_primary(&self, list: &str) -> bool {
        self.primary(list).is_some()
    }

    fn primary(&self, list: &str) -> Option<&'static str> {
        (list == save_groups::LIST && !self.browse.selecting).then_some("BTN_SAVELOAD")
    }

    /// Back leaves select mode first.
    fn back(&mut self, out: &mut Vec<Intent>) {
        if self.browse.selecting {
            self.browse.toggle_selecting();
        } else {
            out.push(Intent::Close);
        }
    }

    fn shape(&self, gui: &mut Gui) {
        self.browse.shape(gui);
    }

    fn rewind(&mut self) {
        self.pointed = 0;
        self.browse.exit_selecting();
    }

    fn reset_lists(&mut self) -> bool {
        self.browse.take_reset_list()
    }

    fn edit(&mut self, tag: &str) -> Option<&mut EditBox> {
        (self.host && tag == "LBL_PLANETNAME").then_some(&mut self.port)
    }

    fn typing(&self) -> Option<&str> {
        self.host.then_some("LBL_PLANETNAME")
    }

    fn first_focus(&self) -> Option<&str> {
        Some("BTN_SAVELOAD")
    }
}
