//! Saving and loading in play (`saveload`, from the in-game options' Save
//! and Load), as KOTOR's. A click points at a row; a double click or the
//! Save (Load) button acts on it. Saving, the list's first row is a
//! new save and the saves under it are overwritten: an old one is first
//! confirmed (`confirm`, "Are you sure you want to overwrite the save
//! game?"), then the name is typed in KOTOR's box (`savename`; the area's
//! for a new save, the old save's own over it), whose OK saves. Loading,
//! the saves. Delete deletes the save pointed at. The pointed save's area,
//! when it was saved, and its module's loading image show beside the list.
//! The list shows one character's saves at a time, and a save can be
//! bookmarked, or picked with others and deleted with them
//! (`save_groups`).

use fmt_odyssey::gui::{Control, Gui};

use crate::draw::Textures;
use crate::edit::EditBox;
use crate::input::Key;
use crate::intent::{Intent, SessionIntent};
use crate::keyboard::Pressed;
use crate::paint::ControlState;
use crate::screen::{RowClick, Screen, ScreenId};
use crate::screens::message::Message;
use crate::screens::save_groups::{self, Browse, NameBox, planet_and_area};
use crate::screens::tab::{enabled, hidden, image, text};
use crate::skin::Source;
use crate::strings;
use crate::vm::{SaveView, ViewModel};

/// "Are you sure you want to overwrite the save game?"
const OVERWRITE: u32 = 1591;

/// KOTOR 2's time played label: the save's time played in whole hours and
/// minutes, "Time: 1H 43M", as KOTOR 2 shows it. A save from before saves
/// recorded their time played shows when it was saved there instead.
/// "Cheats used" follows either for a save that a console command changed.
pub(crate) fn time_played(save: Option<&SaveView>) -> ControlState {
    let Some(save) = save else {
        return hidden();
    };
    let time = match save.played {
        Some(seconds) => format!(
            "{} {}H {}M",
            strings::TIME_PLAYED,
            seconds / 3600,
            seconds / 60 % 60
        ),
        None => save.when.clone(),
    };
    text(match (save.cheats, time.is_empty()) {
        (false, _) => time,
        (true, true) => strings::CHEATS_USED.to_string(),
        (true, false) => format!("{time}, {}", strings::CHEATS_USED),
    })
}

/// A module's loading image, where the save's screenshot would be.
pub(crate) fn screenshot(module: Option<&str>) -> ControlState {
    image(module.map(|module| format!("load_{module}")))
}

/// The save's picture: its screenshot, else its area's loading image (an
/// autosave's, and an older save's).
pub(crate) fn save_picture(save: &SaveView) -> ControlState {
    match &save.shot {
        Some(shot) => image(Some(shot.clone())),
        None => screenshot(Some(&save.module)),
    }
}

pub struct SaveLoad {
    saving: bool,
    pointed: usize,
    browse: Browse,
}

impl SaveLoad {
    pub fn saving() -> SaveLoad {
        SaveLoad {
            saving: true,
            pointed: 0,
            browse: Browse::default(),
        }
    }

    pub fn loading() -> SaveLoad {
        SaveLoad {
            saving: false,
            pointed: 0,
            browse: Browse::default(),
        }
    }

    /// The save the pointed row is (saving, the first row is a new one),
    /// among the saves of the character shown.
    fn save<'v>(&self, vm: &'v ViewModel) -> Option<&'v SaveView> {
        let shown = self.browse.shown(vm);
        let index = if self.saving {
            self.pointed.min(shown.len()).checked_sub(1)?
        } else {
            if shown.is_empty() {
                return None;
            }
            self.pointed.min(shown.len() - 1)
        };
        shown.get(index).copied()
    }

    /// The area's name of the save pointed at, or of the place played for a
    /// new save.
    fn area<'v>(&self, vm: &'v ViewModel) -> &'v str {
        self.save(vm)
            .or(vm.here.as_ref().filter(|_| self.saving))
            .map_or("", |save| save.area.as_str())
    }

    fn act(&mut self, vm: &ViewModel, out: &mut Vec<Intent>) {
        let save = self.save(vm);
        if !self.saving {
            if let Some(save) = save {
                out.push(Intent::Session(SessionIntent::Solo {
                    save: Some(save.id.clone()),
                    character: None,
                    campaign: None,
                }));
            }
            return;
        }
        out.push(match save {
            Some(save) => Intent::OpenFor(OVERWRITE_SCREEN, asked(Some(&save.id), &save.name)),
            None => Intent::OpenFor(
                NAME_SCREEN,
                asked(None, vm.here.as_ref().map_or("", |here| here.name.as_str())),
            ),
        });
    }
}

/// The overwrite box's and the name box's screens, opened for a save asked
/// for (`asked`).
const OVERWRITE_SCREEN: &str = "save_overwrite";
const NAME_SCREEN: &str = "save_name";

/// A save asked for, as the boxes are opened for it: the slot (empty for a
/// new save) and the name offered, a line apart.
fn asked(slot: Option<&str>, name: &str) -> String {
    format!("{}\n{name}", slot.unwrap_or(""))
}

/// `asked`'s slot and name.
fn parted(asked: &str) -> (Option<String>, &str) {
    let (slot, name) = asked.split_once('\n').unwrap_or(("", asked));
    ((!slot.is_empty()).then(|| slot.to_string()), name)
}

impl Screen for SaveLoad {
    fn id(&self) -> ScreenId {
        ScreenId(if self.saving { "save" } else { "load" })
    }

    fn layout(&self) -> &str {
        "saveload"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let save = self.save(vm);
        match control.tag.as_str() {
            "LBL_PANELNAME" if self.saving => text(strings::SAVE_TITLE),
            "LBL_PANELNAME" => text(strings::LOAD_TITLE),
            "LB_GAMES" => self.browse.list(
                if self.saving {
                    &[strings::NEW_SAVE]
                } else {
                    &[]
                },
                vm,
                self.pointed,
            ),
            "LBL_PLANETNAME" => text(planet_and_area(self.area(vm)).0),
            "LBL_AREANAME" => text(planet_and_area(self.area(vm)).1),
            "LBL_TIMEPLAYED" => time_played(save),
            "LBL_PCNAME" => text(pc_name(&self.browse, save, vm)),
            // The party in the save pointed at, or the party now for a new
            // save.
            tag @ ("LBL_PM1" | "LBL_PM2" | "LBL_PM3") => match save {
                Some(save) => save_groups::party_box(tag, &save.party),
                None if self.saving && vm.here.is_some() => {
                    save_groups::party_box(tag, &save_groups::party_now(vm))
                }
                None => save_groups::party_box(tag, &[]),
            },
            "CB_CLOUDSAVE" => hidden(),
            // The save's screenshot. A new save shows the screenshot taken
            // as the screens opened, else its area's loading image.
            "LBL_SCREENSHOT" => match (save, vm.here.as_ref().filter(|_| self.saving)) {
                (Some(save), _) => save_picture(save),
                (None, Some(here)) => vm
                    .shot_now
                    .clone()
                    .map_or_else(|| screenshot(Some(&here.module)), |shot| image(Some(shot))),
                (None, None) => screenshot(None),
            },
            "BTN_DELETE" if self.browse.selecting => self.browse.delete_state(vm),
            "BTN_DELETE" => ControlState {
                text: Some(strings::bytes(strings::DELETE)),
                ..enabled(save.is_some())
            },
            "BTN_SAVELOAD" if self.saving => ControlState {
                text: Some(strings::bytes(strings::SAVE)),
                ..enabled(vm.here.is_some() && !self.browse.selecting)
            },
            "BTN_SAVELOAD" => ControlState {
                text: Some(strings::bytes(strings::LOAD)),
                ..enabled(save.is_some() && !self.browse.selecting)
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
            "BTN_SAVELOAD" => self.act(vm, out),
            "BTN_DELETE" if self.browse.selecting => self.browse.delete_picked(vm, out),
            "BTN_DELETE" => {
                if let Some(save) = self.save(vm) {
                    out.push(Intent::DeleteSave(save.id.clone()));
                    self.pointed = 0;
                }
            }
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
        self.browse.key(key, save, vm, false, out)
    }

    fn pad_hints(&self, vm: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        Some(self.browse.pad_hints(self.save(vm), vm, false))
    }

    fn mouse_hints(&self, vm: &ViewModel) -> Option<Vec<(&'static str, Vec<u8>)>> {
        Some(self.browse.mouse_hints(self.save(vm), vm, false))
    }

    /// A right click on a save's row bookmarks it, a middle click renames
    /// it, and a Ctrl+click picks it in select mode (`Browse::other_click`).
    /// Saving, the first row is the new save, which takes none of these.
    fn other_click(
        &mut self,
        _: &str,
        index: usize,
        click: RowClick,
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) -> bool {
        let index = if self.saving {
            index.checked_sub(1)
        } else {
            Some(index)
        };
        let save = index.and_then(|index| self.browse.shown(vm).get(index).copied());
        let taken = self.browse.other_click(save, click, false, out);
        if taken && click == RowClick::CtrlLeft {
            self.pointed = index.map_or(0, |at| at + usize::from(self.saving));
        }
        taken
    }

    fn shows_cursor(&self, list: &str) -> bool {
        list == LIST
    }

    /// In select mode, the pad's hint for B reads Cancel.
    fn cancels(&self) -> bool {
        self.browse.selecting
    }

    /// A row clicked is selected; Save (Load), or a double click
    /// (`primary`), acts on it. In select mode a save's row clicked is
    /// picked, or let go.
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

    /// Loading, a save is chosen as the cursor comes to it: A loads it.
    /// Saving, A only chooses the slot (Save writes, asking first). In
    /// select mode A picks the save.
    fn activates_primary(&self, list: &str) -> bool {
        !self.saving && self.primary(list).is_some()
    }

    fn primary(&self, list: &str) -> Option<&'static str> {
        (list == LIST && !self.browse.selecting).then_some("BTN_SAVELOAD")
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

    fn first_focus(&self) -> Option<&str> {
        Some(LIST)
    }

    fn rewind(&mut self) {
        self.pointed = 0;
        self.browse.exit_selecting();
    }

    fn reset_lists(&mut self) -> bool {
        self.browse.take_reset_list()
    }
}

const LIST: &str = save_groups::LIST;

/// The name over the save's picture: the pointed save's character's, else
/// the name of the character whose saves are shown.
pub(crate) fn pc_name(browse: &Browse, save: Option<&SaveView>, vm: &ViewModel) -> String {
    save.map(|save| save.pc.clone())
        .filter(|pc| !pc.is_empty())
        .unwrap_or_else(|| browse.name(vm))
}

/// KOTOR's "overwrite the save game?" (`confirm`) for a save asked for over
/// an old one: OK goes on to its name (`SaveName`), Cancel back to the list.
pub struct Overwrite {
    asked: String,
    question: Message,
}

impl Overwrite {
    pub fn new(asked: &str) -> Overwrite {
        Overwrite {
            asked: asked.to_string(),
            question: Message::strref(OVERWRITE, Vec::new()),
        }
    }
}

impl Screen for Overwrite {
    fn id(&self) -> ScreenId {
        ScreenId(OVERWRITE_SCREEN)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LB_MESSAGE" => self.question.state(control, vm),
            "BTN_OK" => text(strings::OK),
            "BTN_CANCEL" => text(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_OK" => {
                out.push(Intent::Close);
                out.push(Intent::OpenFor(NAME_SCREEN, self.asked.clone()));
            }
            "BTN_CANCEL" => out.push(Intent::Close),
            _ => {}
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some("BTN_OK")
    }

    fn fit_drawn(&mut self, gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
        self.question.fit_drawn(gui, textures, source);
    }
}

/// KOTOR's box for a save's name (`savename`): the name offered, typed
/// over; OK saves (an empty name is the area's), Cancel goes back to the
/// list. The game closes the screens once it is saved, or says why not
/// over them.
pub struct SaveName {
    slot: Option<String>,
    named: NameBox,
}

impl SaveName {
    pub fn new(asked: &str) -> SaveName {
        let (slot, name) = parted(asked);
        SaveName {
            slot,
            named: NameBox::with(name),
        }
    }

    fn save(&self, out: &mut Vec<Intent>) {
        out.push(Intent::Save {
            slot: self.slot.clone(),
            name: self.named.name.as_str(),
        });
    }
}

impl Screen for SaveName {
    fn id(&self) -> ScreenId {
        ScreenId(NAME_SCREEN)
    }

    fn layout(&self) -> &str {
        "savename"
    }

    fn state(&self, control: &Control, _: &ViewModel) -> ControlState {
        if let Some(state) = self.named.state(&control.tag, true) {
            return state;
        }
        match control.tag.as_str() {
            "BTN_OK" => text(strings::OK),
            "BTN_CANCEL" => text(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match self.named.press(tag) {
            Some(Pressed::Done) => return self.save(out),
            Some(Pressed::Typed) => return,
            None => {}
        }
        match tag {
            "BTN_OK" => self.save(out),
            "BTN_CANCEL" => out.push(Intent::Close),
            _ => {}
        }
    }

    /// While a pad plays, its X takes away a letter and its Y types a
    /// space (`keyboard`).
    fn key(&mut self, key: Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        self.named.key(key)
    }

    fn pad_hints(&self, _: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        self.named.pad_hints()
    }

    fn accept(&self) -> Option<&str> {
        Some("BTN_OK")
    }

    fn edit(&mut self, tag: &str) -> Option<&mut EditBox> {
        (tag == save_groups::EDIT).then_some(&mut self.named.name)
    }

    fn typing(&self) -> Option<&str> {
        Some(save_groups::EDIT)
    }

    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        self.named.window(vm);
    }

    fn reshapes(&mut self) -> bool {
        self.named.reshapes()
    }

    fn shape(&self, gui: &mut Gui) {
        self.named.shape(gui);
    }

    fn first_focus(&self) -> Option<&str> {
        Some(self.named.first_focus("BTN_OK"))
    }
}
