//! What the save screens (`save_load`, `new_or_load`) share beyond KOTOR's
//! own list: the saves of one character at a time, a bookmark on a save, a
//! save's new name, and a select mode in which several saves are picked and
//! deleted at once.
//!
//! - **Characters.** The list shows one character's saves at a time, as
//!   KOTOR 2's does. A character is told apart by the number given to it
//!   as its new game started (`CharacterDesc::id`). A character made before
//!   kjk gave out these numbers is told apart by the rest of what was made
//!   (`saves::character_key`). A character is never told apart by its name
//!   alone. Switch Characters (`BTN_FILTER`) shows the next character's
//!   saves, the characters in the order of their latest saves. A screen
//!   opens on the saves of the character played, else on those of the
//!   latest save's character. The saves that recorded no character form one
//!   group of their own ("Old Save Game"). The character's name stands over
//!   the save's picture (`LBL_PCNAME`).
//! - **Bookmarks.** Bookmark (`BTN_BOOKMARK`), a right click on a save's
//!   row, or the pad's X marks the save as one to keep, or takes its mark
//!   away. A bookmarked save's row shows a small bookmark at its left end,
//!   in the interface's colour.
//! - **Rename.** Rename (`BTN_RENAME`) or the pad's View button opens a box
//!   with the save's name in it, on KOTOR's save name box (`RenameBox`). Its
//!   OK gives the save the name typed. While a pad plays, the pad's keyboard
//!   stands under the box (`keyboard`).
//! - **Select mode.** Select (`BTN_SELECT`) or the pad's Y turns select mode
//!   on. In select mode Select reads Cancel, and Select All
//!   (`BTN_SELECTALL`) stands where Rename stood. A row clicked, or a row
//!   the pad's A is pressed on, is picked or let go, and a picked row is
//!   drawn in red. Select All, or the pad's Y, picks every save shown that
//!   is not bookmarked. Delete then asks once whether to delete the saves
//!   picked (`DeleteSaves`), and deletes them all. A bookmarked save can
//!   still be picked by hand. Cancel, Back or the pad's B leaves select
//!   mode before Back closes the screen.
//!
//! KOTOR 2's layout (`saveload_p`, drawn for both games) has no bookmark,
//! rename or select buttons. While the mouse and the keys play, `shape`
//! adds them as copies of the Delete button, in a row over the list, which
//! it moves down to make room. While a pad plays, the row is left out and
//! the list keeps its whole height, because the pad's buttons do what the
//! row's do (`Screen::pad_hints` names them).

use std::collections::BTreeSet;

use fmt_odyssey::gui::{Control, Gui, Rect};

use crate::draw::Textures;
use crate::edit::EditBox;
use crate::input::Key;
use crate::intent::{GuiSound, Intent};
use crate::keyboard::{self, Keyboard, Pressed, ShapedFor};
use crate::paint::{ControlState, ListView, Look, Row};
use crate::screen::{Screen, ScreenId};
use crate::screens::message::Message;
use crate::screens::tab::{image, text};
use crate::skin::Source;
use crate::strings;
use crate::vm::{SaveView, ViewModel};

/// Switch Characters: KOTOR 2's button.
pub(crate) const SWITCH: &str = "BTN_FILTER";
/// The buttons kjk adds over the list.
pub(crate) const BOOKMARK: &str = "BTN_BOOKMARK";
pub(crate) const SELECT: &str = "BTN_SELECT";
pub(crate) const RENAME: &str = "BTN_RENAME";
pub(crate) const SELECT_ALL: &str = "BTN_SELECTALL";
/// The list of saves.
pub(crate) const LIST: &str = "LB_GAMES";
/// The button the added buttons copy.
const TEMPLATE: &str = "BTN_DELETE";
/// The gap between the added buttons and the list, and between the added
/// buttons, in layout pixels.
const GAP: i32 = 6;
/// The box that asks before the saves picked are deleted.
pub const DELETE_SCREEN: &str = "save_delete";
/// The box that renames a save.
pub const RENAME_SCREEN: &str = "save_rename";
/// The longest name typed.
const NAME_LONGEST: usize = 32;

/// One character's saves at a time, the bookmarks and the picks of a save
/// screen.
#[derive(Debug, Default)]
pub(crate) struct Browse {
    /// The character whose saves are shown: its key (`SaveView::character`).
    /// None while the player has not switched: the screen shows the
    /// character played, else the latest save's. `Some(None)`: the saves
    /// that recorded no character.
    chosen: Option<Option<String>>,
    /// Select mode is on.
    pub selecting: bool,
    /// The saves picked in select mode, by id.
    picked: BTreeSet<String>,
    /// A pad plays (`ViewModel::pad_playing`), as last told (`window`).
    pad: bool,
    /// Whom the layout was last shaped for.
    shaped: ShapedFor,
}

impl Browse {
    /// The characters with saves, each once, in the order of their latest
    /// saves (`vm.saves` is the latest first). The character played comes
    /// first when it has no save yet.
    pub fn groups(vm: &ViewModel) -> Vec<Option<String>> {
        let mut groups: Vec<Option<String>> = Vec::new();
        if let Some(here) = &vm.here
            && here.character.is_some()
            && !vm.saves.iter().any(|save| save.character == here.character)
        {
            groups.push(here.character.clone());
        }
        for save in &vm.saves {
            if !groups.contains(&save.character) {
                groups.push(save.character.clone());
            }
        }
        groups
    }

    /// The character whose saves are shown: the one switched to while it
    /// still has saves, else the character played, else the latest save's.
    /// None when there are no saves and no character is played.
    pub fn group(&self, vm: &ViewModel) -> Option<Option<String>> {
        if let Some(chosen) = &self.chosen
            && Browse::groups(vm).contains(chosen)
        {
            return Some(chosen.clone());
        }
        if let Some(here) = vm.here.as_ref().filter(|here| here.character.is_some()) {
            return Some(here.character.clone());
        }
        vm.saves.first().map(|save| save.character.clone())
    }

    /// The saves of the character shown, the latest first.
    pub fn shown<'v>(&self, vm: &'v ViewModel) -> Vec<&'v SaveView> {
        let group = self.group(vm);
        vm.saves
            .iter()
            .filter(|save| group.as_ref().is_none_or(|group| &save.character == group))
            .collect()
    }

    /// The name of the character shown, for `LBL_PCNAME`. It is the name in
    /// that character's saves, else the name of the character played. The
    /// saves that recorded no character are named "Old Save Game".
    pub fn name(&self, vm: &ViewModel) -> String {
        match self.group(vm) {
            Some(None) => strings::OLD_SAVES.to_string(),
            Some(Some(key)) => vm
                .saves
                .iter()
                .chain(vm.here.iter())
                .find(|save| save.character.as_ref() == Some(&key) && !save.pc.is_empty())
                .map_or_else(String::new, |save| save.pc.clone()),
            None => String::new(),
        }
    }

    /// Switch Characters: the next character's saves (`forward`), back to
    /// the first after the last, or the previous character's, back to the
    /// last before the first. Select mode ends, and nothing stays picked.
    /// False when there is only one character, and nothing changes.
    pub fn switch(&mut self, vm: &ViewModel, forward: bool) -> bool {
        let groups = Browse::groups(vm);
        if groups.len() < 2 {
            return false;
        }
        let step = if forward { 1 } else { groups.len() - 1 };
        let at = self
            .group(vm)
            .and_then(|group| groups.iter().position(|of| *of == group))
            .map_or(0, |at| (at + step) % groups.len());
        self.chosen = Some(groups[at].clone());
        self.selecting = false;
        self.picked.clear();
        true
    }

    /// The pad's bumpers: LB shows the previous character's saves, and RB
    /// the next character's, with a click. True when the list switched,
    /// and the screen then points at its first row.
    pub fn switch_key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let forward = match key {
            Key::NextTab => true,
            Key::PrevTab => false,
            _ => return false,
        };
        if !self.switch(vm, forward) {
            return false;
        }
        out.push(Intent::Sound(GuiSound::Clicked));
        true
    }

    /// Select mode turned on, or off. Turned off, nothing stays picked.
    pub fn toggle_selecting(&mut self) {
        self.selecting = !self.selecting;
        self.picked.clear();
    }

    /// The save `id` picked, or let go when it was picked.
    pub fn pick(&mut self, id: &str) {
        if !self.picked.remove(id) {
            self.picked.insert(id.to_string());
        }
    }

    /// Select All: every save shown that is not bookmarked is picked. When
    /// all of them are picked already, they are all let go.
    pub fn pick_all(&mut self, vm: &ViewModel) {
        let all: Vec<String> = (self.shown(vm).into_iter())
            .filter(|save| !save.bookmarked)
            .map(|save| save.id.clone())
            .collect();
        if !all.is_empty() && all.iter().all(|id| self.picked.contains(id)) {
            self.picked.clear();
        } else {
            self.picked.extend(all);
        }
    }

    /// The saves picked that are still shown, by id, in the list's order.
    pub fn picked(&self, vm: &ViewModel) -> Vec<String> {
        (self.shown(vm).into_iter())
            .filter(|save| self.picked.contains(&save.id))
            .map(|save| save.id.clone())
            .collect()
    }

    /// The list's rows. The first row is `first` (a new game, or a new
    /// save) when there is one. Then come the shown saves. A bookmarked
    /// save's row shows a small bookmark at its left end, and its name stays
    /// centred in the row. A copy of another player's save says whose it
    /// is, and a picked save's row is drawn in red. With no rows, one dimmed
    /// row says there are no saves. The row `pointed` is lit.
    pub fn list(&self, first: Option<&str>, vm: &ViewModel, pointed: usize) -> ControlState {
        let row = |words: String, mark: Option<String>, dimmed: bool, refused: bool| Row {
            text: strings::bytes(&words),
            mark,
            look: Look {
                dimmed,
                refused,
                ..Look::default()
            },
            ..Row::default()
        };
        let mut rows: Vec<Row> = first
            .map(|first| row(first.to_string(), None, false, false))
            .into_iter()
            .collect();
        rows.extend(self.shown(vm).into_iter().map(|save| {
            let words = match &save.from {
                Some(from) => format!("{} (from {from})", save.name),
                None => save.name.clone(),
            };
            // When it was saved, on a line under its name, as KOTOR 2's
            // rows show it.
            let words = match save.when.as_str() {
                "" => words,
                when => format!("{words}\n{when}"),
            };
            let mark = save.bookmarked.then(|| crate::icons::BOOKMARK.to_string());
            let picked = self.selecting && self.picked.contains(&save.id);
            row(words, mark, false, picked)
        }));
        if rows.is_empty() {
            rows.push(row(strings::NO_SAVES.to_string(), None, true, false));
        }
        ControlState {
            list: Some(ListView {
                selected: Some(pointed.min(rows.len() - 1)),
                rows,
                ..ListView::default()
            }),
            ..ControlState::default()
        }
    }

    /// The states of the added buttons and of Switch Characters, for
    /// `pointed` (the save the pointer is on). A button whose words do not
    /// fit shows the shorter words given with them. `host`: the Host screen,
    /// which has no select mode, because its Delete chooses the seats.
    pub fn state(
        &self,
        tag: &str,
        vm: &ViewModel,
        pointed: Option<&SaveView>,
        host: bool,
    ) -> Option<ControlState> {
        let button = |words: &str, shorter: &[&str], enabled: bool| ControlState {
            text: Some(strings::bytes(words)),
            shorter: shorter.iter().map(|words| strings::bytes(words)).collect(),
            disabled: !enabled,
            ..ControlState::default()
        };
        let hidden = || ControlState {
            hidden: true,
            ..ControlState::default()
        };
        let any = !self.shown(vm).is_empty();
        Some(match tag {
            SWITCH => button(
                strings::SWITCH_CHARACTERS,
                &[strings::CHARACTERS],
                Browse::groups(vm).len() > 1,
            ),
            BOOKMARK => match pointed {
                Some(save) if save.bookmarked => {
                    button(strings::REMOVE_BOOKMARK, &[strings::UNBOOKMARK], true)
                }
                Some(_) => button(strings::BOOKMARK, &[], true),
                None => button(strings::BOOKMARK, &[], false),
            },
            SELECT | SELECT_ALL if host => hidden(),
            SELECT if self.selecting => button(strings::CANCEL, &[], true),
            SELECT => button(strings::SELECT, &[], any),
            SELECT_ALL if self.selecting => button(strings::SELECT_ALL, &[strings::ALL], any),
            SELECT_ALL => hidden(),
            RENAME if self.selecting => hidden(),
            RENAME => button(strings::RENAME, &[], pointed.is_some()),
            _ => return None,
        })
    }

    /// Delete in select mode. Its words say how many saves it deletes, and
    /// it is usable once a save is picked.
    pub fn delete_state(&self, vm: &ViewModel) -> ControlState {
        let count = self.picked(vm).len();
        ControlState {
            text: Some(strings::bytes(&format!("{} ({count})", strings::DELETE))),
            shorter: vec![strings::bytes(strings::DELETE)],
            disabled: count == 0,
            ..ControlState::default()
        }
    }

    /// Delete pressed in select mode: the box that asks before the picked
    /// saves are deleted opens for them.
    pub fn delete_picked(&self, vm: &ViewModel, out: &mut Vec<Intent>) {
        let picked = self.picked(vm);
        if !picked.is_empty() {
            out.push(Intent::OpenFor(DELETE_SCREEN, picked.join("\n")));
        }
    }

    /// Whether a pad plays, as the stack tells it each frame
    /// (`Screen::window`).
    pub fn window(&mut self, vm: &ViewModel) {
        self.pad = vm.pad_playing;
    }

    /// Whether the layout must be shaped again, because a pad now plays
    /// where the mouse did, or the other way round (`Screen::reshapes`).
    pub fn reshapes(&mut self) -> bool {
        self.shaped.stale(self.pad)
    }

    /// The buttons the save screens add, in a row over the list of `gui`,
    /// while the mouse and the keys play: Bookmark, Select, and Rename,
    /// whose place Select All takes in select mode. They are copies of the
    /// layout's Delete button, as tall as it, and share the list's width.
    /// The list starts lower by a button's height and a gap, and is shorter
    /// by as much. While a pad plays, the layout is left as it is.
    pub fn shape(&self, gui: &mut Gui) {
        self.shaped.set(self.pad);
        Browse::pulse_rows(gui);
        if self.pad {
            return;
        }
        let (Some(list), Some(template)) = (gui.find(LIST).cloned(), gui.find(TEMPLATE).cloned())
        else {
            return;
        };
        if gui.find(BOOKMARK).is_some() {
            return;
        }
        let height = template.extent.height;
        let strip = height + GAP;
        // A list too short to give up a strip keeps its size, and the
        // screen gets no added buttons.
        if list.extent.height <= strip * 3 {
            return;
        }
        if let Some(shown) = gui.controls.iter_mut().find(|control| control.tag == LIST) {
            lower(shown, strip);
        }
        let width = (list.extent.width - 2 * GAP) / 3;
        let first_id = gui.walk().map(|control| control.id).max().unwrap_or(0) + 1;
        // Rename and Select All share the third place: one of them shows.
        let places = [(BOOKMARK, 0), (SELECT, 1), (RENAME, 2), (SELECT_ALL, 2)];
        for (at, (tag, place)) in places.into_iter().enumerate() {
            let mut button = template.clone();
            button.tag = tag.to_string();
            button.id = first_id + at as i32;
            // The focus reaches the button, and leaves it, by where it
            // stands.
            button.moveto = None;
            button.extent.left = list.extent.left + place * (width + GAP);
            button.extent.top = list.extent.top;
            button.extent.width = width;
            gui.controls.push(button);
        }
    }

    /// A button of the save screens pressed (`tag`), for `save` (the save
    /// pointed at). It returns the row the pointer goes to when it moves:
    /// the first row, once the list shows another character's saves.
    pub fn press(
        &mut self,
        tag: &str,
        save: Option<&SaveView>,
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) -> Option<usize> {
        match tag {
            SWITCH => {
                self.switch(vm, true);
                return Some(0);
            }
            BOOKMARK => {
                if let Some(save) = save {
                    out.push(Intent::BookmarkSave(save.id.clone(), !save.bookmarked));
                }
            }
            SELECT => self.toggle_selecting(),
            SELECT_ALL => self.pick_all(vm),
            RENAME => {
                if let Some(save) = save {
                    out.push(Intent::OpenFor(
                        RENAME_SCREEN,
                        renamed(&save.id, &save.name),
                    ));
                }
            }
            _ => {}
        }
        None
    }

    /// The pad's own buttons on a save screen, before the stack hears them.
    /// X bookmarks `save` (the save pointed at), or takes its bookmark away.
    /// Y turns select mode on, and then picks every save that is not
    /// bookmarked. The View button renames `save`. B leaves select mode. X
    /// never loads a save. `host`: the Host screen, which has no select
    /// mode. True when the key was taken.
    pub fn key(
        &mut self,
        key: Key,
        save: Option<&SaveView>,
        vm: &ViewModel,
        host: bool,
        out: &mut Vec<Intent>,
    ) -> bool {
        let clicked = |out: &mut Vec<Intent>| out.push(Intent::Sound(GuiSound::Clicked));
        match key {
            Key::Primary => {
                if let Some(save) = save {
                    clicked(out);
                    out.push(Intent::BookmarkSave(save.id.clone(), !save.bookmarked));
                }
            }
            Key::Second if host => return false,
            Key::Second if self.selecting => {
                clicked(out);
                self.pick_all(vm);
            }
            Key::Second => {
                if !self.shown(vm).is_empty() {
                    clicked(out);
                    self.toggle_selecting();
                }
            }
            Key::Third => {
                if let Some(save) = save.filter(|_| !self.selecting) {
                    clicked(out);
                    out.push(Intent::OpenFor(
                        RENAME_SCREEN,
                        renamed(&save.id, &save.name),
                    ));
                }
            }
            Key::Back if self.selecting => {
                clicked(out);
                self.toggle_selecting();
            }
            _ => return false,
        }
        true
    }

    /// The pad's hints for its own buttons (`key`): X's bookmark, Y's
    /// select mode, and the View button's rename, each only where it does
    /// something.
    pub fn pad_hints(
        &self,
        save: Option<&SaveView>,
        vm: &ViewModel,
        host: bool,
    ) -> Vec<(&'static [&'static str], Vec<u8>)> {
        let mut hints: Vec<(&'static [&'static str], Vec<u8>)> = Vec::new();
        if let Some(save) = save {
            let words = if save.bookmarked {
                strings::REMOVE_BOOKMARK
            } else {
                strings::BOOKMARK
            };
            hints.push((&["West"], strings::bytes(words)));
        }
        if !host && !self.shown(vm).is_empty() {
            // "Select Saves", not "Select", so that Y's hint never reads
            // the same as A's.
            let words = if self.selecting {
                strings::SELECT_ALL
            } else {
                strings::SELECT_SAVES
            };
            hints.push((&["North"], strings::bytes(words)));
        }
        if save.is_some() && !self.selecting {
            hints.push((&["Select"], strings::bytes(strings::RENAME)));
        }
        if Browse::groups(vm).len() > 1 {
            hints.push((
                &["LeftTrigger", "RightTrigger"],
                strings::bytes(strings::SWITCH_CHARACTERS),
            ));
        }
        hints
    }

    /// A right click on a save's row: the save bookmarked, or its bookmark
    /// taken away. True when the row was a save's.
    pub fn alt_row(&self, save: Option<&SaveView>, out: &mut Vec<Intent>) -> bool {
        let Some(save) = save else {
            return false;
        };
        out.push(Intent::Sound(GuiSound::Clicked));
        out.push(Intent::BookmarkSave(save.id.clone(), !save.bookmarked));
        true
    }

    /// The row the pad's focus is on lights as it comes to the list: its
    /// words pulse, though the row's frame has highlight art
    /// (`Own::pulse`).
    fn pulse_rows(gui: &mut Gui) {
        if let Some(list) = gui.controls.iter_mut().find(|control| control.tag == LIST)
            && let Some(proto) = list.proto.as_deref_mut()
        {
            proto.own.pulse = Some(true);
        }
    }
}

/// An area's name split as KOTOR 2's save screens show it. The part before
/// the first " - " is the planet, shown over the bottom of the save's
/// picture. The rest is the area, shown under the picture. A name with no
/// " - " is shown whole as the planet, and the area is left empty.
pub fn planet_and_area(name: &str) -> (&str, &str) {
    [" - ", " \u{2013} ", " \u{2022} "]
        .iter()
        .find_map(|between| name.split_once(between))
        .map_or((name.trim(), ""), |(planet, area)| {
            (planet.trim(), area.trim())
        })
}

/// A party box under the save's picture (`LBL_PM1`, `LBL_PM2` or
/// `LBL_PM3`), for `party`: the portraits of the party members, the
/// leader's first. `LBL_PM1` shows the leader, as KOTOR 2's save screens
/// do, and the other two show the companions. A box with no member stays
/// empty, its frame drawn.
pub fn party_box(tag: &str, party: &[String]) -> ControlState {
    let at = match tag {
        "LBL_PM1" => 0,
        "LBL_PM2" => 1,
        _ => 2,
    };
    image(party.get(at).cloned())
}

/// The portraits of the party playing now, the leader's first, as the
/// save screens show them for a save about to be made.
pub fn party_now(vm: &ViewModel) -> Vec<String> {
    vm.party
        .iter()
        .filter_map(|member| member.portrait.clone())
        .collect()
}

/// `list` moved down by `by` layout pixels and made shorter by as much,
/// its row and its scroll bar with it.
fn lower(list: &mut Control, by: i32) {
    list.extent.top += by;
    list.extent.height -= by;
    if let Some(proto) = list.proto.as_deref_mut() {
        proto.extent.top += by;
    }
    if let Some(bar) = list.scrollbar.as_deref_mut() {
        bar.extent.top += by;
        bar.extent.height = (bar.extent.height - by).max(1);
    }
}

/// The rename box's words: the save's id and its name, a line apart.
fn renamed(id: &str, name: &str) -> String {
    format!("{id}\n{name}")
}

/// The box that asks before the saves picked in select mode are deleted
/// (`DELETE_SCREEN`). OK deletes them all, and Cancel goes back to the
/// list.
pub struct DeleteSaves {
    ids: Vec<String>,
    question: Message,
}

impl DeleteSaves {
    /// For the saves `ids`, one id on each line.
    pub fn new(ids: &str) -> DeleteSaves {
        let ids: Vec<String> = ids
            .lines()
            .filter(|id| !id.is_empty())
            .map(String::from)
            .collect();
        let question = Message::new(&match ids.len() {
            1 => strings::DELETE_ONE_SAVE.to_string(),
            count => strings::DELETE_SAVES.replace("{count}", &count.to_string()),
        });
        DeleteSaves { ids, question }
    }
}

impl Screen for DeleteSaves {
    fn id(&self) -> ScreenId {
        ScreenId(DELETE_SCREEN)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LB_MESSAGE" => self.question.state(control, vm),
            "BTN_OK" => text(strings::DELETE),
            "BTN_CANCEL" => text(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_OK" => {
                out.push(Intent::Close);
                out.extend(self.ids.iter().cloned().map(Intent::DeleteSave));
            }
            "BTN_CANCEL" => out.push(Intent::Close),
            _ => {}
        }
    }

    /// The focus starts on Cancel, so a stray press deletes nothing.
    fn first_focus(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }

    fn fit_drawn(&mut self, gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
        self.question.fit_drawn(gui, textures, source);
    }
}

/// A name being typed in KOTOR's save name box (`savename`), with the
/// pad's keyboard under the box while a pad plays (`keyboard`). The save's
/// new name (`RenameBox`) and the new save's name (`save_load::SaveName`)
/// both use it.
#[derive(Debug, Default)]
pub(crate) struct NameBox {
    pub name: EditBox,
    keys: Keyboard,
    /// A pad plays, as last told (`window`).
    pad: bool,
    /// Whom the layout was last shaped for.
    shaped: ShapedFor,
}

/// The name box's edit box (`savename`).
pub(crate) const EDIT: &str = "EDITBOX";

impl NameBox {
    /// A box offering `name`, which the first key typed replaces, as KOTOR's
    /// save name box offers a name.
    pub fn with(name: &str) -> NameBox {
        NameBox {
            name: EditBox::with(name, NAME_LONGEST),
            ..NameBox::default()
        }
    }

    /// A box holding `name` to change: a key typed goes after it, and
    /// Delete takes away its last letter.
    pub fn holding(name: &str) -> NameBox {
        let mut name_box = NameBox {
            name: EditBox::new(NAME_LONGEST),
            ..NameBox::default()
        };
        name_box.name.set(name);
        name_box
    }

    /// The keyboard's keys' states.
    pub fn state(&self, tag: &str) -> Option<ControlState> {
        self.keys.state(tag)
    }

    /// A press on the keyboard's key `tag`, if it is one.
    pub fn press(&mut self, tag: &str) -> Option<Pressed> {
        self.keys.press(tag, &mut self.name)
    }

    /// The pad's X and Y while a pad plays: a letter taken away, or a space
    /// typed.
    pub fn key(&mut self, key: Key) -> bool {
        self.pad && self.keys.key(key, &mut self.name)
    }

    /// The pad's hints for X and Y while a pad plays.
    pub fn pad_hints(&self) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        self.pad.then(Keyboard::hints)
    }

    pub fn window(&mut self, vm: &ViewModel) {
        self.pad = vm.pad_playing;
    }

    pub fn reshapes(&mut self) -> bool {
        self.shaped.stale(self.pad)
    }

    /// The keyboard under the box while a pad plays. The stack centres the
    /// box in its frame, so the keys stand in the room between the box's
    /// foot and the frame's, as copies of its OK button. They are half as
    /// wide again as the box, but never wider than the frame.
    pub fn shape(&self, gui: &mut Gui) {
        self.shaped.set(self.pad);
        if !self.pad {
            return;
        }
        let (width, height) = gui.frame();
        let root = gui.extent;
        let wide = (width - 4 * GAP).min(root.width * 3 / 2);
        let area = Rect {
            left: (root.width - wide) / 2,
            top: root.height + GAP,
            width: wide,
            height: (height - root.height) / 2 - 2 * GAP,
        };
        keyboard::shape(gui, "BTN_OK", area);
    }

    /// The control the focus starts on: the first letter key while a pad
    /// plays, else `usual`.
    pub fn first_focus<'a>(&self, usual: &'a str) -> &'a str {
        if self.pad {
            keyboard::first_key()
        } else {
            usual
        }
    }
}

/// The box that gives a save a new name (`RENAME_SCREEN`), on KOTOR's save
/// name box (`savename`), its title "Rename" and its edit box holding the
/// save's name. A key typed goes after the name, so a name is changed
/// rather than typed anew. OK renames the save to the name typed, unless the
/// name is empty. Cancel goes back to the list.
pub struct RenameBox {
    id: String,
    named: NameBox,
}

impl RenameBox {
    /// For the save and its name, a line apart (`renamed`).
    pub fn new(asked: &str) -> Option<RenameBox> {
        let (id, name) = asked.split_once('\n')?;
        Some(RenameBox {
            id: id.to_string(),
            named: NameBox::holding(name),
        })
    }

    fn rename(&self, out: &mut Vec<Intent>) {
        let name = self.named.name.as_str();
        if name.trim().is_empty() {
            return;
        }
        out.push(Intent::Close);
        out.push(Intent::RenameSave(self.id.clone(), name.trim().to_string()));
    }
}

impl Screen for RenameBox {
    fn id(&self) -> ScreenId {
        ScreenId(RENAME_SCREEN)
    }

    fn layout(&self) -> &str {
        "savename"
    }

    fn state(&self, control: &Control, _: &ViewModel) -> ControlState {
        if let Some(state) = self.named.state(&control.tag) {
            return state;
        }
        match control.tag.as_str() {
            "LBL_TITLE" => text(strings::RENAME),
            "BTN_OK" => ControlState {
                disabled: self.named.name.as_str().trim().is_empty(),
                ..text(strings::OK)
            },
            "BTN_CANCEL" => text(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match self.named.press(tag) {
            Some(Pressed::Done) => return self.rename(out),
            Some(Pressed::Typed) => return,
            None => {}
        }
        match tag {
            "BTN_OK" => self.rename(out),
            "BTN_CANCEL" => out.push(Intent::Close),
            _ => {}
        }
    }

    fn key(&mut self, key: Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        self.named.key(key)
    }

    fn pad_hints(&self, _: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        self.named.pad_hints()
    }

    fn accept(&self) -> Option<&str> {
        Some("BTN_OK")
    }

    fn cancels(&self) -> bool {
        true
    }

    fn edit(&mut self, tag: &str) -> Option<&mut EditBox> {
        (tag == EDIT).then_some(&mut self.named.name)
    }

    fn typing(&self) -> Option<&str> {
        Some(EDIT)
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
