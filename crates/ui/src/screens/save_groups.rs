//! What the save screens (`save_load`, `new_or_load`) share beyond KOTOR's
//! own list: the saves of one character at a time, a bookmark on a save,
//! and a select mode in which several saves are picked and deleted at once.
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
//! - **Bookmarks.** Bookmark (`BTN_BOOKMARK`) marks the pointed save as one
//!   to keep, or takes its mark away. A bookmarked save's row starts with a
//!   star.
//! - **Select mode.** Select (`BTN_SELECT`) turns select mode on, and the
//!   same button, then reading Cancel, turns it off. In select mode a row
//!   clicked is picked or let go, and a picked row is drawn in red. Select
//!   All (`BTN_SELECTALL`) picks every save shown that is not bookmarked.
//!   Delete then asks once whether to delete the saves picked
//!   (`DeleteSaves`), and deletes them all. A bookmarked save can still be
//!   picked by hand. Back leaves select mode before it closes the screen.
//!
//! KOTOR 2's layout (`saveload_p`, drawn for both games) has no bookmark
//! or select buttons. `shape` adds them as copies of the Delete button, in
//! a row over the list, which it moves down to make room. It adds Switch
//! Characters to that row where a layout has none.

use std::collections::BTreeSet;

use fmt_odyssey::gui::{Control, Gui};

use crate::draw::Textures;
use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Look, Row};
use crate::screen::{Screen, ScreenId};
use crate::screens::message::Message;
use crate::screens::tab::text;
use crate::skin::Source;
use crate::strings;
use crate::vm::{SaveView, ViewModel};

/// Switch Characters: KOTOR 2's button.
pub(crate) const SWITCH: &str = "BTN_FILTER";
/// The buttons kjk adds over the list.
pub(crate) const BOOKMARK: &str = "BTN_BOOKMARK";
pub(crate) const SELECT: &str = "BTN_SELECT";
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

    /// Switch Characters: the next character's saves, back to the first
    /// after the last. Select mode ends, and nothing stays picked.
    pub fn switch(&mut self, vm: &ViewModel) {
        let groups = Browse::groups(vm);
        if groups.len() < 2 {
            return;
        }
        let at = self
            .group(vm)
            .and_then(|group| groups.iter().position(|of| *of == group))
            .map_or(0, |at| (at + 1) % groups.len());
        self.chosen = Some(groups[at].clone());
        self.selecting = false;
        self.picked.clear();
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
    /// save's row starts with a star, a copy of another player's save says
    /// whose it is, and a picked save's row is red. With no rows, one dimmed
    /// row says there are no saves. The row `pointed` is lit.
    pub fn list(&self, first: Option<&str>, vm: &ViewModel, pointed: usize) -> ControlState {
        let row = |words: String, dimmed: bool, refused: bool| Row {
            text: strings::bytes(&words),
            look: Look {
                dimmed,
                refused,
                ..Look::default()
            },
            ..Row::default()
        };
        let mut rows: Vec<Row> = first
            .map(|first| row(first.to_string(), false, false))
            .into_iter()
            .collect();
        rows.extend(self.shown(vm).into_iter().map(|save| {
            let star = if save.bookmarked { "* " } else { "" };
            let words = match &save.from {
                Some(from) => format!("{star}{} (from {from})", save.name),
                None => format!("{star}{}", save.name),
            };
            row(
                words,
                false,
                self.selecting && self.picked.contains(&save.id),
            )
        }));
        if rows.is_empty() {
            rows.push(row(strings::NO_SAVES.to_string(), true, false));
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
    /// fit shows the shorter words given with them.
    pub fn state(
        &self,
        tag: &str,
        vm: &ViewModel,
        pointed: Option<&SaveView>,
    ) -> Option<ControlState> {
        let button = |words: &str, shorter: &[&str], enabled: bool| ControlState {
            text: Some(strings::bytes(words)),
            shorter: shorter.iter().map(|words| strings::bytes(words)).collect(),
            disabled: !enabled,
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
            SELECT if self.selecting => button(strings::CANCEL, &[], true),
            SELECT => button(strings::SELECT, &[], any),
            SELECT_ALL => ControlState {
                hidden: !self.selecting,
                ..button(strings::SELECT_ALL, &[strings::ALL], any)
            },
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
}

/// Switch Characters, Bookmark, Select or Select All pressed (`tag`), for
/// `save` (the save pointed at). It returns the row the pointer goes to
/// when it moves: the first row, once the list shows another character's
/// saves.
pub(crate) fn press(
    browse: &mut Browse,
    tag: &str,
    save: Option<&SaveView>,
    vm: &ViewModel,
    out: &mut Vec<Intent>,
) -> Option<usize> {
    match tag {
        SWITCH => {
            browse.switch(vm);
            return Some(0);
        }
        BOOKMARK => {
            if let Some(save) = save {
                out.push(Intent::BookmarkSave(save.id.clone(), !save.bookmarked));
            }
        }
        SELECT => browse.toggle_selecting(),
        SELECT_ALL => browse.pick_all(vm),
        _ => {}
    }
    None
}

/// The buttons the save screens add, in a row over the list of `gui`. The
/// row holds Switch Characters where the layout has none, then Bookmark,
/// Select and Select All. They are copies of the layout's Delete button,
/// as tall as it, and share the list's width. The list starts lower by a
/// button's height and a gap, and is shorter by as much.
pub(crate) fn shape(gui: &mut Gui) {
    let (Some(list), Some(template)) = (gui.find(LIST).cloned(), gui.find(TEMPLATE).cloned())
    else {
        return;
    };
    if gui.find(BOOKMARK).is_some() {
        return;
    }
    let height = template.extent.height;
    let strip = height + GAP;
    // A list too short to give up a strip keeps its size, and the screen
    // gets no added buttons.
    if list.extent.height <= strip * 3 {
        return;
    }
    let mut tags = Vec::new();
    if gui.find(SWITCH).is_none() {
        tags.push(SWITCH);
    }
    tags.extend([BOOKMARK, SELECT, SELECT_ALL]);
    if let Some(shown) = gui.controls.iter_mut().find(|control| control.tag == LIST) {
        lower(shown, strip);
    }
    let count = tags.len() as i32;
    let width = (list.extent.width - (count - 1) * GAP) / count;
    let first_id = gui.walk().map(|control| control.id).max().unwrap_or(0) + 1;
    for (at, tag) in tags.into_iter().enumerate() {
        let mut button = template.clone();
        button.tag = tag.to_string();
        button.id = first_id + at as i32;
        // The focus reaches the button, and leaves it, by where it stands.
        button.moveto = None;
        button.extent.left = list.extent.left + at as i32 * (width + GAP);
        button.extent.top = list.extent.top;
        button.extent.width = width;
        gui.controls.push(button);
    }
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
