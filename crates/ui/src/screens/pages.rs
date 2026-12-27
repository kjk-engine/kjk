//! The in-game menu's pages on what the game has today: the player's own
//! character (its sheet), what it carries, the feedback log (the map's is
//! `map`). Using items waits for the world state, the party for its party
//! table: those controls show greyed. The pages are KOTOR 2's layouts (the
//! skin): the character's portrait, name, class, level and vitality are
//! the bar's.

use fmt_odyssey::gui::{Control, Gui};

use crate::draw::{DrawList, Quad};
use crate::intent::{GameAction, GuiSound, Intent};
use crate::paint::{ControlState, ListView, Look, Painter, Row, bonus_colour, rect_of};
use crate::screen::ListMode;
use crate::screens::copy_beside;
use crate::screens::filter::{self, Filter};
use crate::screens::tab::{Page, disabled, enabled, hidden, image, rows, signed, skin_line, text};
use crate::vm::{CharacterView, Entry, Owned, Preview, SceneView, ViewModel};

/// The member a page shows, or an empty one while none is shown.
///
/// It is lent, not copied. A copy of the member holds every item the party
/// carries, with each item's name and description and its numbers on the
/// equip page. A page has a few dozen controls, and each of them reads the
/// member every frame. The debug arena's player carries one of every item,
/// so copying the member for each control made the menus stutter there.
fn character(vm: &ViewModel) -> &CharacterView {
    static NONE: std::sync::LazyLock<CharacterView> =
        std::sync::LazyLock::new(CharacterView::default);
    vm.character.as_ref().unwrap_or(&NONE)
}

/// A description shown as the rows of a list fitted to it.
pub fn description(words: &[u8]) -> ControlState {
    ControlState {
        list: Some(ListView {
            rows: vec![Row {
                text: words.to_vec(),
                ..Row::default()
            }],
            fit: true,
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

/// An item's description box: its name, then `lead` (the equip page's
/// preview), then what it says (its stats and description,
/// `Entry::description`); empty for none.
fn described(entry: Option<&Entry>, lead: &[u8]) -> ControlState {
    description(&entry.map_or(Vec::new(), |entry| {
        let mut words = entry.name.clone();
        words.extend_from_slice(b"\n\n");
        words.extend_from_slice(lead);
        words.extend_from_slice(&entry.description);
        words
    }))
}

/// `described`, with `refused` (why the member may not wear it,
/// `Owned::refused`) over it in red: a remaster's line, the games show
/// only the red row.
fn described_refused(entry: Option<&Entry>, lead: &[u8], refused: Option<&[u8]>) -> ControlState {
    let mut state = described(entry, lead);
    if let (Some(list), Some(refused)) = (state.list.as_mut(), refused) {
        let mut line = refused.to_vec();
        line.extend_from_slice(b"\n");
        list.rows.insert(
            0,
            Row {
                text: line,
                look: Look {
                    refused: true,
                    ..Look::default()
                },
                ..Row::default()
            },
        );
    }
    state
}

/// An attack bonus as the equip page writes it ("+2", "0", "-1"), or
/// nothing for a hand that shows no weapon.
fn shown(attack: Option<i32>) -> String {
    attack.map_or(String::new(), signed)
}

/// What putting an item on changes, as the equip page's numbers show it
/// (`Preview`): each that changes, "now -> then", a line each and a blank
/// line after; nothing when none does.
fn preview_lines(me: &CharacterView, then: &Preview) -> Vec<u8> {
    let mut lines = String::new();
    let mut change = |what: &str, now: String, then: String| {
        if now != then {
            lines.push_str(&format!("{what}: {now} -> {then}\n"));
        }
    };
    for (hand, side) in ["", "Off hand "].iter().enumerate() {
        change(
            &format!("{side}Attack"),
            shown(me.attack[hand]),
            shown(then.attack[hand]),
        );
        change(
            &format!("{side}Damage"),
            me.damage[hand].clone(),
            then.damage[hand].clone(),
        );
    }
    change("Defense", me.defence.to_string(), then.defence.to_string());
    if !lines.is_empty() {
        lines.push('\n');
    }
    lines.into_bytes()
}

/// Each weapon set's hands, main and off (`INVENTORY_SLOT_*`).
const HANDS: [[u8; 2]; 2] = [[4, 5], [18, 19]];

/// Why `owned` is red in `slot`'s list: why the member may not wear it
/// (`Owned::refused`), else, in an off hand's (K1's), that it does not go
/// with its main hand's weapon (`Owned::unpaired`), which the games show
/// only by the red row: a remaster's line, so it is not taken for a
/// proficiency the member has.
fn why_red(me: &CharacterView, slot: u8, owned: &Owned) -> Option<Vec<u8>> {
    if let Some(refused) = &owned.refused {
        return Some(refused.clone());
    }
    let [main, _] = unpaired(slot, owned)?;
    let line: &[u8] = if me.worn.iter().any(|(at, _)| *at == main) {
        b"Off hand: only a one-handed weapon of the right hand's kind (melee or ranged)"
    } else {
        b"Off hand: equip a weapon in the right hand first"
    };
    Some(line.to_vec())
}

/// Whether `owned` is red in `slot`'s list (`why_red`), without the words.
fn red(slot: u8, owned: &Owned) -> bool {
    owned.refused.is_some() || unpaired(slot, owned).is_some()
}

/// The hands of the weapon set whose off hand is `slot`, when `owned` does
/// not go there with its main hand's weapon (`Owned::unpaired`).
fn unpaired(slot: u8, owned: &Owned) -> Option<[u8; 2]> {
    let set = HANDS.iter().position(|[_, off]| *off == slot)?;
    owned.unpaired[set].then_some(HANDS[set])
}

fn vitality(me: &CharacterView) -> String {
    format!("{}/{}", me.hp.0, me.hp.1)
}

/// The equip slots: their label, their button, the name of the empty
/// slot's icon, the slot's name for a living character and for a droid,
/// and its `INVENTORY_SLOT_*`. The names are strrefs, the same in both
/// games' talk tables. No layout or table carries them, so the second
/// set's hands are named as the first's.
///
/// Both games show a droid the same slots as a living character, with
/// other icons and names. A droid's empty slot icon is the living
/// character's with a "d" after the first "i" (`idhands`, not `ihands`).
/// A droid's head is its Sensor, its body its Plating, its belt its
/// Shield, its two forearms its Special Weapons, and its hands and implant
/// slots its two Utility slots.
const SLOTS: [(&str, &str, &str, u32, u32, u8); 11] = [
    (
        "LBL_INV_IMPLANT",
        "BTN_INV_IMPLANT",
        "implant",
        31388,
        41811,
        9,
    ),
    ("LBL_INV_HEAD", "BTN_INV_HEAD", "head", 31375, 41810, 0),
    ("LBL_INV_HANDS", "BTN_INV_HANDS", "hands", 31383, 41811, 3),
    (
        "LBL_INV_ARM_L",
        "BTN_INV_ARM_L",
        "forearm_l",
        31376,
        41814,
        7,
    ),
    ("LBL_INV_BODY", "BTN_INV_BODY", "armor", 31380, 41813, 1),
    (
        "LBL_INV_ARM_R",
        "BTN_INV_ARM_R",
        "forearm_r",
        31377,
        41814,
        8,
    ),
    (
        "LBL_INV_WEAP_L",
        "BTN_INV_WEAP_L",
        "weap_l",
        31378,
        31378,
        5,
    ),
    ("LBL_INV_BELT", "BTN_INV_BELT", "belt", 31382, 41812, 10),
    (
        "LBL_INV_WEAP_R",
        "BTN_INV_WEAP_R",
        "weap_r",
        31379,
        31379,
        4,
    ),
    (
        "LBL_INV_WEAP_L2",
        "BTN_INV_WEAP_L2",
        "weap_l",
        31378,
        31378,
        19,
    ),
    (
        "LBL_INV_WEAP_R2",
        "BTN_INV_WEAP_R2",
        "weap_r",
        31379,
        31379,
        18,
    ),
];

/// The tag of the button for the first slot in `slots`, which has one bit for
/// each slot. An item for either hand is in the right one.
pub fn slot_button(slots: u32) -> Option<&'static str> {
    let fits = |slot: &&(_, _, _, _, _, u8)| slots & (1 << slot.5) != 0;
    SLOTS.iter().rev().find(fits).map(|slot| slot.1)
}

/// KOTOR's slashed circle, the icon of a slot's "None" row.
const NONE_ICON: &str = "inone";

/// The icon an empty slot shows for `me`: `i` and the slot's name, with a
/// `d` between them for a droid.
fn empty_icon(me: &CharacterView, name: &str) -> String {
    format!("i{}{name}", if me.droid { "d" } else { "" })
}

/// The name of `slot` (a `SLOTS` button) for `me`, as a strref.
fn slot_name(me: &CharacterView, slot: &str) -> Option<u32> {
    SLOTS
        .iter()
        .find(|(_, button, ..)| *button == slot)
        .map(|(.., living, droid, _)| if me.droid { *droid } else { *living })
}

/// The slot whose `equipableslots` bit a slot's items carry: the second
/// weapon set's hands (18, 19) the first's (4, 5), as TSL's equip screen
/// lists for them (`sim::inventory::slots::rules`).
fn rules(slot: u8) -> u8 {
    match slot {
        18 => 4,
        19 => 5,
        other => other,
    }
}

/// Whether `slot` is one the member's body has locked (`mask`,
/// `CharacterView::locked`; `sim::inventory::slots::locked`): a first-set
/// hand locks its second-set hand too.
fn locked(mask: u32, slot: u8) -> bool {
    let bit = |slot: u8| 1u32.checked_shl(u32::from(slot)).unwrap_or(0);
    mask & (bit(slot) | bit(rules(slot))) != 0
}

/// TSL's "You cannot equip or remove an item from this slot.", its equip
/// screen's answer to a locked slot chosen.
const LOCKED_SLOT: u32 = 125554;

/// Whether the equip page dresses the party member it shows: the
/// player's own, or one the bar marks (`MemberView::dresses`: the host's
/// companions no seat plays, I30 P14).
pub(crate) fn dresses(vm: &ViewModel) -> bool {
    vm.viewed == 0 || vm.party.get(vm.viewed).is_some_and(|member| member.dresses)
}

/// The equip page: a slot chosen lists what the party carries that fits
/// it; Equip wears the chosen one on the member shown, when this player
/// dresses it (what was there goes back to the party). A slot shows what
/// is worn in it, a hand without an item its weapon (a dev sheet's).
/// TSL's second weapon set has its two slots, and the swap button
/// exchanges the sets of the member shown, by the same rule; in both games
/// (KOTOR's own screen has one set: a remaster liberty there). The party's
/// arrows are hidden.
#[derive(Default)]
pub struct Equip {
    /// The slot looked at (its button and number), and the row chosen.
    slot: Option<(&'static str, u8)>,
    chosen: Option<usize>,
    /// The slot whose button last had the focus (under the pointer or the
    /// pad's cursor): while no slot is chosen, its name shows in the bar
    /// above the list and the list shows what it can equip, as KOTOR 2's
    /// equip screen does. It stays when the focus leaves the slots, so the
    /// list can be scrolled.
    looked: Option<(&'static str, u8)>,
    /// The row the list's cursor is on: described while none is chosen.
    pointed: usize,
    /// The headgear eye has the focus: its tip shows.
    eye_focused: bool,
    /// The slot whose list the list's cursor last stood in: each slot's
    /// list (one list control) opens with its cursor at the top.
    cursor_in: Option<u8>,
    /// The controls under the description box (`under_desc_box`), told
    /// before the layout is stretched to the window, by tag and id: the
    /// menu bar's layout under the page has controls of the same tags (its
    /// own `LBL_BACK1`).
    under_desc: Vec<(String, i32)>,
}

/// The eye in the head slot's top right corner (a remaster's, kjk's own
/// button: KOTOR always draws what is worn on the head): it hides or shows
/// the member's headgear (`CharacterView::headgear_setting`), as drawn
/// only. Its icons are drawn here (`icons::eye_icon`), a fraction of the
/// slot wide; its tip shows while it has the focus.
const EYE: &str = "BTN_HEADGEAR";
const HEAD_SLOT: &str = "BTN_INV_HEAD";
const EYE_SHARE: i32 = 3;

impl Equip {
    /// Whether the member shown wears something on its head that the eye
    /// may hide, and whether it is hidden.
    fn eye(vm: &ViewModel) -> Option<(String, bool)> {
        let me = vm.character.as_ref()?;
        let setting = me.headgear_setting.clone()?;
        me.worn.iter().any(|(slot, _)| *slot == 0).then_some(())?;
        let hidden = vm
            .settings
            .get(&setting)
            .is_some_and(|value| value == "true");
        Some((setting, hidden))
    }
}

/// Where TSL's `equip_p` keeps its description box (`LB_DESC`) in its
/// 800 × 600 frame: over the slots, which it hides while a slot's list is
/// open.
const DESC_BOX: [i32; 4] = [410, 134, 313, 336];

/// Whether `control`'s centre lies within the description box (`DESC_BOX`),
/// in the layout as read (`Page::fit_read`, before the stretch).
fn under_desc_box(control: &Control) -> bool {
    let [left, top, width, height] = DESC_BOX;
    let extent = control.extent;
    let (x, y) = (
        extent.left + extent.width / 2,
        extent.top + extent.height / 2,
    );
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

/// A row of a slot's list (`Equip::listed`). It lends the item of the
/// member shown (`CharacterView::owned`, `CharacterView::worn`). The list's
/// controls ask for the rows several times a frame, and a copy of an item
/// holds its description and its previews.
#[derive(Clone, Copy)]
enum Listed<'a> {
    /// "None": takes off what the slot holds.
    Off,
    /// What the slot holds, "(Equipped)": choosing it changes nothing.
    Worn(&'a Owned),
    /// What the party carries that may go in the slot.
    Carried(&'a Owned),
}

/// What a worn row's name ends with.
const EQUIPPED: &[u8] = b"\n(Equipped)";

impl Equip {
    /// The slot looked at's list: when it holds an item, a "None" row (it
    /// takes it off; a hand's weapon without an item, a dev sheet's, cannot
    /// be) and that item marked equipped; then what the party carries that
    /// goes in it and is for the member's race (`Owned::unfit`), as both
    /// games' equip screens list (`CSWGuiInGameEquip`): those it may not
    /// wear among them (`refused`).
    ///
    /// With KOTOR 2's feedback option "Hide Unequippable" on, the items the
    /// member may not wear are left out instead of drawn red.
    fn listed<'a>(
        &self,
        me: &'a CharacterView,
        vm: &ViewModel,
    ) -> impl Iterator<Item = Listed<'a>> + use<'a> {
        self.slot
            .map(|(_, slot)| Equip::fits(slot, me, vm))
            .into_iter()
            .flatten()
    }

    /// The slot whose list and name show: the one chosen, else the one
    /// last looked at.
    fn shown(&self) -> Option<(&'static str, u8)> {
        self.slot.or(self.looked)
    }

    /// `slot`'s list (`listed`).
    fn fits<'a>(
        slot: u8,
        me: &'a CharacterView,
        vm: &ViewModel,
    ) -> impl Iterator<Item = Listed<'a>> + use<'a> {
        let hide = crate::feedback::on(&vm.settings, crate::feedback::HIDE_UNEQUIPPABLE);
        let worn = me.worn.iter().find(|(at, _)| *at == slot);
        let fitting = me.owned.iter().filter(move |owned| {
            owned.slots & 1 << rules(slot) != 0 && !owned.unfit && !(hide && red(slot, owned))
        });
        worn.into_iter()
            .flat_map(|(_, owned)| [Listed::Off, Listed::Worn(owned)])
            .chain(fitting.map(Listed::Carried))
    }

    /// The chosen row, when choosing it changes something: `Some(None)` for
    /// the "None" row, else the item to wear.
    fn choice<'a>(&self, me: &'a CharacterView, vm: &ViewModel) -> Option<Option<&'a Owned>> {
        match self.listed(me, vm).nth(self.chosen?)? {
            Listed::Off => Some(None),
            Listed::Worn(_) => None,
            Listed::Carried(owned) => Some(Some(owned)),
        }
    }
}

impl Page for Equip {
    const NAME: &'static str = "equip";
    const LAYOUT: &'static str = "equip";
    const ITEM_LISTS: &'static [&'static str] = &["LB_ITEMS"];

    /// Escape (a pad's B) with a slot's list open goes back to the slots, as
    /// the page's Back button does, and does not close the menu.
    fn key(&mut self, key: crate::input::Key, _vm: &ViewModel, _out: &mut Vec<Intent>) -> bool {
        if key != crate::input::Key::Back || self.slot.is_none() {
            return false;
        }
        self.slot = None;
        self.chosen = None;
        true
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let me = character(vm);
        let tag = control.tag.as_str();
        if self.slot.is_some() {
            if tag == "LB_DESC" {
                // The "None" row tells what it would take off.
                let row = self.chosen.unwrap_or(self.pointed);
                let worn = |slot| me.worn.iter().find(|(at, _)| *at == slot);
                let listed = self.listed(me, vm).nth(row);
                let item = match listed {
                    Some(Listed::Carried(owned) | Listed::Worn(owned)) => Some(owned),
                    Some(Listed::Off) => self
                        .slot
                        .and_then(|(_, slot)| worn(slot))
                        .map(|(_, owned)| owned),
                    None => None,
                };
                // What it would change: none for what is worn already.
                let lead = item
                    .filter(|_| !matches!(listed, Some(Listed::Worn(_))))
                    .zip(self.slot)
                    .and_then(|(owned, (_, slot))| {
                        owned.previews.iter().find(|preview| preview.slot == slot)
                    })
                    .map_or(Vec::new(), |then| preview_lines(me, then));
                // Why only for a row that would put it on.
                let refused = match (listed, self.slot) {
                    (Some(Listed::Carried(owned)), Some((_, slot))) => why_red(me, slot, owned),
                    _ => item.and_then(|owned| owned.refused.clone()),
                };
                return described_refused(
                    item.map(|owned| &owned.entry),
                    &lead,
                    refused.as_deref(),
                );
            }
            if self
                .under_desc
                .iter()
                .any(|(tag, id)| *tag == control.tag && *id == control.id)
            {
                return hidden();
            }
        }
        if let Some((_, _, empty, .., slot)) = SLOTS.iter().find(|(label, ..)| *label == tag) {
            let worn = me
                .worn
                .iter()
                .find(|(at, _)| at == slot)
                .map(|(_, owned)| &owned.entry);
            let hand = match slot {
                4 => me.weapons[0].as_ref(),
                5 => me.weapons[1].as_ref(),
                _ => None,
            };
            return image(Some(
                worn.or(hand)
                    .and_then(|entry| entry.icon.clone())
                    .unwrap_or_else(|| empty_icon(me, empty)),
            ));
        }
        // A locked slot's button in red, as TSL's equip screen draws it.
        if let Some((.., slot)) = SLOTS.iter().find(|(_, button, ..)| *button == tag) {
            return ControlState {
                look: Look {
                    refused: locked(me.locked, *slot),
                    ..Look::default()
                },
                ..ControlState::default()
            };
        }
        match tag {
            EYE => match Equip::eye(vm).filter(|_| self.slot.is_none()) {
                Some((_, hidden)) => image(Some(crate::icons::eye_texture(!hidden))),
                None => hidden(),
            },
            // The slot chosen or looked at, as KOTOR 2 names the slot under
            // the pointer.
            "LBL_SLOTNAME" => ControlState {
                strref: self.shown().and_then(|(slot, _)| slot_name(me, slot)),
                skin_strref: true,
                text: self.shown().is_none().then(Vec::new),
                ..ControlState::default()
            },
            // The slot's list, also while it is only looked at (none
            // chosen): KOTOR 2 lists what the slot under the pointer can
            // equip, never the whole inventory.
            "LB_ITEMS" => {
                let Some((_, slot)) = self.shown() else {
                    return rows(&[], None);
                };
                // KOTOR's slashed circle beside "None".
                let none = Entry {
                    name: b"None".to_vec(),
                    icon: Some(NONE_ICON.into()),
                    ..Entry::default()
                };
                // The worn item's row, its name marked.
                let worn = me.worn.iter().find(|(at, _)| *at == slot);
                let worn = worn.map_or(Entry::default(), |(_, owned)| Entry {
                    name: [&owned.entry.name, EQUIPPED].concat(),
                    icon: owned.entry.icon.clone(),
                    count: owned.entry.count,
                    ..Entry::default()
                });
                let chosen = self.slot.and(self.chosen);
                let entries = Equip::fits(slot, me, vm).map(|row| match row {
                    Listed::Carried(owned) => &owned.entry,
                    Listed::Worn(_) => &worn,
                    Listed::Off => &none,
                });
                let mut state = rows(entries, chosen);
                if let Some(list) = state.list.as_mut() {
                    // The worn row's mark goes on a line of its own; the
                    // rows are still chosen.
                    list.fit = true;
                    list.pick = true;
                    // In red, as both games' `CSWGuiInGameItemEntry::SetCanUse`
                    // draws one the member may not wear, or (K1's) an off
                    // hand's that does not go with its main hand's weapon.
                    for (row, listed) in list.rows.iter_mut().zip(Equip::fits(slot, me, vm)) {
                        row.look.refused =
                            matches!(listed, Listed::Carried(owned) if red(slot, owned));
                    }
                }
                state
            }
            "LB_DESC" | "LBL_CANTEQUIP" | "BTN_PREVNPC" | "BTN_NEXTNPC" => hidden(),
            "BTN_SWAPWEAPONS" => enabled(dresses(vm)),
            "LBL_DEF" => text(me.defence.to_string()),
            "LBL_ATKR" => text(&me.damage[0]),
            "LBL_ATKL" => text(&me.damage[1]),
            "LBL_TOHITR" => text(shown(me.attack[0])),
            "LBL_TOHITL" => text(shown(me.attack[1])),
            "BTN_EQUIP" => enabled(dresses(vm) && self.choice(me, vm).is_some()),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if tag == EYE {
            if let Some((setting, hidden)) = Equip::eye(vm) {
                out.push(Intent::Setting(setting, (!hidden).to_string()));
            }
        } else if let Some((_, button, .., slot)) =
            SLOTS.iter().find(|(_, button, ..)| *button == tag)
        {
            // A locked slot does not open: TSL says why.
            if locked(character(vm).locked, *slot) {
                out.push(Intent::OpenFor("message_box", LOCKED_SLOT.to_string()));
                return;
            }
            self.slot = Some((button, *slot));
            self.chosen = None;
            self.pointed = 0;
        } else if tag == "BTN_BACK" && self.slot.is_some() {
            // Back from a slot's list to the slots, as TSL's.
            self.slot = None;
            self.chosen = None;
        } else if tag == "BTN_EQUIP" && dresses(vm) {
            let me = character(vm);
            if let (Some((_, slot)), Some(choice)) = (self.slot, self.choice(me, vm)) {
                // K1's equip screen: an item worn, `Inventory_Select`; one
                // taken off, `Inventory_Drop`.
                out.push(Intent::Sound(if choice.is_some() {
                    GuiSound::InventorySelect
                } else {
                    GuiSound::InventoryDrop
                }));
                out.push(Intent::Game(match choice {
                    Some(owned) => GameAction::Equip {
                        who: me.id,
                        item: owned.item,
                        slot,
                    },
                    None => GameAction::Unequip { who: me.id, slot },
                }));
                self.slot = None;
                self.chosen = None;
            }
        } else if tag == "BTN_SWAPWEAPONS" && dresses(vm) {
            out.push(Intent::Game(GameAction::SwitchWeapons {
                who: character(vm).id,
            }));
        } else if tag == "BTN_BACK" {
            out.push(Intent::CloseAll);
        }
    }

    fn row(&mut self, _: &str, index: usize, _: &ViewModel) {
        if self.slot.is_some() {
            self.chosen = Some(index);
        }
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if list == "LB_ITEMS" && self.slot.is_some() {
            ListMode::Select
        } else {
            ListMode::Scroll
        }
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if list == "LB_ITEMS" {
            self.pointed = index;
            if self.slot.is_some() {
                self.chosen = Some(index);
            }
        }
    }

    /// A double click on a slot takes off what is worn in it; on an item of
    /// its list, wears it (`primary`).
    fn double(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        let me = character(vm);
        if SLOTS.iter().any(|(_, button, ..)| *button == tag)
            && matches!(self.listed(me, vm).next(), Some(Listed::Off))
        {
            self.chosen = Some(0);
            self.press("BTN_EQUIP", vm, out);
        }
    }

    fn primary(&self, list: &str) -> Option<&'static str> {
        (list == "LB_ITEMS").then_some("BTN_EQUIP")
    }

    /// In a slot's list, a pad's A wears the item it is on, as X does.
    fn activates_primary(&self, list: &str) -> bool {
        list == "LB_ITEMS" && self.slot.is_some()
    }

    /// On the slots, with no slot's list open, a pad's X switches weapons
    /// (`BTN_SWAPWEAPONS`). In a slot's list X wears the item, as A does.
    fn pad_x(&self) -> Option<&str> {
        self.slot.is_none().then_some("BTN_SWAPWEAPONS")
    }

    /// Each slot's list opens at its top, whether chosen or looked at.
    fn lists_anew(&mut self) -> bool {
        let slot = self.shown().map(|(_, slot)| slot);
        std::mem::replace(&mut self.cursor_in, slot) != slot
    }

    /// The slots, else, while a slot's list is open over them, the list.
    fn first_focus(&self) -> Option<&str> {
        Some(if self.slot.is_some() {
            "LB_ITEMS"
        } else {
            "BTN_INV_BODY"
        })
    }

    fn focused(&mut self, tag: &str, _: &ViewModel) {
        self.eye_focused = tag == EYE;
        if let Some((_, button, .., slot)) = SLOTS.iter().find(|(_, button, ..)| *button == tag) {
            self.looked = Some((button, *slot));
        }
    }

    fn left(&mut self, tag: &str) {
        if tag == EYE {
            self.eye_focused = false;
        }
    }

    /// The eye's tip, over its top right corner while it has the focus.
    /// KOTOR 2's feedback option "Enable Tool Tips" off shows no tip.
    fn quads(&self, gui: &Gui, vm: &ViewModel, painter: &mut Painter) -> Vec<Quad> {
        let tips = crate::feedback::on(&vm.settings, crate::feedback::TOOLTIPS);
        let (Some((_, hidden)), Some(eye), true) =
            (Equip::eye(vm), gui.find(EYE), self.eye_focused && tips)
        else {
            return Vec::new();
        };
        let words: &[u8] = if hidden {
            b"Show headgear"
        } else {
            b"Hide headgear"
        };
        let [l, t, w, _] = rect_of(eye);
        let mut out = DrawList::default();
        painter.tooltip(words, [l + w, t], &mut out);
        out.quads
    }

    /// The eye, a square a share of the head slot wide in its top right
    /// corner, last so the pointer finds it over the slot.
    fn shape(&self, gui: &mut Gui) {
        let Some(slot) = gui.find(HEAD_SLOT).cloned() else {
            return;
        };
        let side = slot.extent.width.min(slot.extent.height) / EYE_SHARE;
        let id = gui
            .controls
            .iter()
            .map(|control| control.id)
            .max()
            .unwrap_or(0)
            + 1;
        let mut eye = Control {
            id,
            tag: EYE.into(),
            border: None,
            hilight: None,
            selected: None,
            hilight_selected: None,
            text: None,
            moveto: None,
            children: Vec::new(),
            ..slot
        };
        eye.extent.left += eye.extent.width - side;
        eye.extent.width = side;
        eye.extent.height = side;
        gui.controls.push(eye);
    }

    fn fit_read(&mut self, gui: &Gui) {
        self.under_desc = gui
            .walk()
            .filter(|control| under_desc_box(control))
            .map(|control| (control.tag.clone(), control.id))
            .collect();
    }
}

/// The inventory page: the party's items, of the kind its filter shows;
/// Use Item uses the chosen one on the member shown (KOTOR's: the items
/// used on oneself, a medpac or a stim), when this player may.
///
/// As in both games, the row the pointer or the cursor comes to is the
/// chosen one (KOTOR 2's lists select the row under the mouse): only it is
/// lit, and its description shows. It stays chosen when the pointer leaves
/// the list.
pub struct Inventory {
    filter: Filter,
    selected: Option<usize>,
    /// The row the list's cursor is on: described while none is chosen.
    pointed: usize,
    /// The item it opened on (`at_datapad`), chosen until the player
    /// chooses another row or filter.
    wanted: Option<u32>,
    /// The list's cursor was put on the wanted item (`cursor_to`).
    placed: bool,
    anew: bool,
}

impl Default for Inventory {
    fn default() -> Inventory {
        Inventory {
            filter: Filter::new(filter::INVENTORY),
            selected: None,
            pointed: 0,
            wanted: None,
            placed: false,
            anew: false,
        }
    }
}

impl Inventory {
    /// The page opened on datapad `item` (a picked-up datapad's box read
    /// with the journal key): the Datapads filter chosen, the datapad
    /// chosen in its list, its words in the description.
    pub fn at_datapad(item: u32) -> Inventory {
        let mut page = Inventory {
            wanted: Some(item),
            ..Inventory::default()
        };
        page.filter.press("BTN_DATAPADS");
        page
    }

    /// The chosen row: the player's, else the item it opened on.
    fn chosen(&self, me: &CharacterView) -> Option<usize> {
        self.selected.or_else(|| {
            let wanted = self.wanted?;
            self.listed(me).position(|owned| owned.item == wanted)
        })
    }

    /// The items the chosen filter shows, in the list's order. They are
    /// lent, not copied, because the page's controls ask for them several
    /// times a frame.
    fn listed<'a>(&self, me: &'a CharacterView) -> impl Iterator<Item = &'a Owned> {
        self.filter.showing(&me.owned, |owned| &owned.entry)
    }

    /// The chosen item, when this player may use it on the member shown.
    fn usable(&self, vm: &ViewModel, me: &CharacterView) -> Option<u32> {
        let owned = self.listed(me).nth(self.chosen(me)?)?;
        (owned.usable && dresses(vm)).then_some(owned.item)
    }
}

impl Page for Inventory {
    fn tabs(&self) -> Vec<&'static str> {
        self.filter.tags()
    }

    const NAME: &'static str = "inventory";
    const LAYOUT: &'static str = "inventory";
    const ITEM_LISTS: &'static [&'static str] = &["LB_ITEMS"];

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let me = character(vm);
        let tag = control.tag.as_str();
        if let Some(state) = self.filter.state(tag) {
            return state;
        }
        // Only the list, the description and the Use Item button read the
        // items, so only they go through them, not every control of the
        // page.
        match tag {
            "LB_ITEMS" => rows(self.listed(me).map(|owned| &owned.entry), self.chosen(me)),
            "LB_DESCRIPTION" => {
                let at = self.chosen(me).unwrap_or(self.pointed);
                described(self.listed(me).nth(at).map(|owned| &owned.entry), &[])
            }
            "LBL_CREDITS_VALUE" => text(me.credits),
            "BTN_USEITEM" => enabled(self.usable(vm, me).is_some()),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if self.filter.press(tag) {
            self.selected = None;
            self.wanted = None;
            self.pointed = 0;
            self.anew = true;
        } else if tag == "BTN_USEITEM" {
            let me = character(vm);
            if let Some(item) = self.usable(vm, me) {
                out.push(Intent::Game(GameAction::UseItem { who: me.id, item }));
            }
        }
    }

    fn lists_anew(&mut self) -> bool {
        std::mem::take(&mut self.anew)
    }

    fn row(&mut self, _: &str, index: usize, _: &ViewModel) {
        self.selected = Some(index);
        self.wanted = None;
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if list == "LB_ITEMS" {
            self.pointed = index;
            self.selected = Some(index);
            self.wanted = None;
        }
    }

    fn cursor_to(&mut self, vm: &ViewModel) -> Option<(&'static str, usize)> {
        if self.placed || self.wanted.is_none() {
            return None;
        }
        let row = self.chosen(character(vm))?;
        self.placed = true;
        Some(("LB_ITEMS", row))
    }

    fn primary(&self, list: &str) -> Option<&'static str> {
        (list == "LB_ITEMS").then_some("BTN_USEITEM")
    }

    fn first_focus(&self) -> Option<&str> {
        Some("LB_ITEMS")
    }
}

/// The character page: the sheet, and kjk's own Stance and AI Style under
/// the member (`STANCE`, `AI_STYLE`), each with its tip while it has the
/// focus.
#[derive(Default)]
pub struct Character {
    /// The one of Stance and AI Style that has the focus.
    focused: Option<&'static str>,
    /// How far the member's figure is turned from facing the camera, in
    /// radians, and which member (`ViewModel::viewed`) it is turned for.
    /// Another member shown starts facing the camera again.
    turn: (f32, usize),
    /// AI Style is shown (a companion's page): Stance has half the row,
    /// and AI Style the other half. Without it Stance has the whole row,
    /// where its words fit (`shape`). As the member shown changes between
    /// the two, the layout is shaped again (`reshapes`).
    style_shown: bool,
    /// `style_shown` as the layout was last shaped with it (`shape`): 0
    /// before it is shaped, 1 without AI Style and 2 with it.
    shaped: std::sync::atomic::AtomicU8,
    /// A drag that turns the figure: the button held down after a press on
    /// the figure's view, and where the pointer was across the view last
    /// frame (none while it is off the view).
    dragging: Option<Option<f32>>,
    /// The figure's view (`LBL_3DCHAR`) as drawn, in the layout's pixels.
    view: Option<fmt_odyssey::gui::Rect>,
}

/// How fast the right stick pushed all the way turns the character page's
/// figure: half a turn a second.
const STICK_TURN: f32 = std::f32::consts::PI;

/// How far a drag across the character page's figure turns it, for each
/// pixel of the layout: a whole turn across 480 pixels, about the view's
/// width twice over.
const DRAG_TURN: f32 = std::f32::consts::TAU / 480.0;

/// The character page's Stance: the stance set the member stands in or
/// waits for (`CharacterView::stance`). A press steps the member's saved
/// pick (`CharacterView::stance_setting`) through its row's set and every
/// skeleton offered (`ViewModel::stances`), and the game sends the pick to
/// the host. It is greyed, a press doing nothing, unless the session plays
/// by MDA and its level has stance sets.
const STANCE: &str = "BTN_STANCE";

/// The gap between Close and Stance, and between Stance and AI Style.
/// The two share the row from Close to the member's view's right edge.
const STANCE_GAP: i32 = 10;
/// The widest line of Stance's and AI Style's tips, in layout pixels.
const TIP_WIDEST: f32 = 360.0;

/// The character page's AI Style: how a companion fights while no player
/// controls it (`CharacterView::ai_style`). A press steps the companion
/// through the five styles offered (`AI_STYLES`), and the game sends the
/// next style to the host (`GameAction::AiStyle`). It is hidden for a
/// player's own character, and for a companion this player may not set.
const AI_STYLE: &str = "BTN_AISTYLE";

/// The AI styles AI Style offers, in the order a press steps through them,
/// with the words each shows. They are the scripts' `NPC_AISTYLE_*`
/// numbers: Default Attack (0), Grenadier (4), Jedi Support (5), Ranged (1)
/// and KOTOR 2's party Stationary (12).
pub const AI_STYLES: [(u8, &str); 5] = [
    (0, crate::strings::AI_STYLE_DEFAULT),
    (4, crate::strings::AI_STYLE_GRENADIER),
    (5, crate::strings::AI_STYLE_JEDI_SUPPORT),
    (1, crate::strings::AI_STYLE_RANGED),
    (12, crate::strings::AI_STYLE_STATIONARY),
];

impl Character {
    /// Turns the figure by `by` radians, after facing it to the camera if
    /// another member is shown now.
    fn turn_by(&mut self, by: f32, vm: &ViewModel) {
        self.follow(vm);
        self.turn.0 = (self.turn.0 + by).rem_euclid(std::f32::consts::TAU);
    }

    /// Faces the figure to the camera again once another member is shown,
    /// so that a member shown again, after another, faces the camera too.
    fn follow(&mut self, vm: &ViewModel) {
        if self.turn.1 != vm.viewed {
            self.turn = (0.0, vm.viewed);
        }
    }

    /// Whether stances may be picked: the session plays by the Advanced rules, and its
    /// level offers stance sets.
    fn stances_on(vm: &ViewModel) -> bool {
        vm.session_rules.as_deref() == Some(crate::vm::DUEL_RULES) && !vm.stances.is_empty()
    }

    /// The member's pick among `""` (its row's) and the skeletons offered:
    /// where it is, and the choices.
    fn picks<'v>(vm: &'v ViewModel, key: &str) -> (usize, Vec<&'v str>) {
        let choices: Vec<&str> = std::iter::once("")
            .chain(vm.stances.iter().map(|(folder, _)| folder.as_str()))
            .collect();
        let set = vm.settings.get(key).map_or("", String::as_str);
        let at = choices
            .iter()
            .position(|folder| *folder == set)
            .unwrap_or(0);
        (at, choices)
    }

    /// Stance's words: the name of the set the member stands in or waits
    /// for, or `STANCE_OWN` while it stands in none.
    fn stance(me: &CharacterView) -> String {
        format!("{}: {}", crate::strings::STANCE, Character::stance_name(me))
    }

    /// The name of the stance set the member stands in or waits for, or
    /// `STANCE_OWN` while it stands in none.
    fn stance_name(me: &CharacterView) -> &str {
        me.stance.as_deref().unwrap_or(crate::strings::STANCE_OWN)
    }

    /// Where `style` is among `AI_STYLES`. A style the list does not offer
    /// (one a script set) counts as the first.
    fn ai_style_at(style: u8) -> usize {
        AI_STYLES
            .iter()
            .position(|(offered, _)| *offered == style)
            .unwrap_or(0)
    }

    /// AI Style's words: the name of the style the companion fights in. A
    /// style the list does not offer shows its number.
    fn ai_style(style: u8) -> String {
        format!(
            "{}: {}",
            crate::strings::AI_STYLE,
            Character::ai_style_name(style)
        )
    }

    /// The name of the style the companion fights in, or its number where
    /// the list does not offer it.
    fn ai_style_name(style: u8) -> String {
        AI_STYLES
            .iter()
            .find(|(offered, _)| *offered == style)
            .map_or_else(|| style.to_string(), |(_, name)| (*name).to_string())
    }
}

/// The skills page's row names, which KOTOR 2's code sets on its layout's
/// labels: "Skill Rank", "Bonus" and "Total Rank".
const SKILL_RANK: u32 = 1579;
const SKILL_BONUS: u32 = 32129;
const SKILL_TOTAL: u32 = 41904;

/// The six scores' labels, in the sheet's order.
const SCORES: [(&str, &str); 6] = [
    ("LBL_STR", "LBL_STR_MOD"),
    ("LBL_DEX", "LBL_DEX_MOD"),
    ("LBL_CON", "LBL_CON_MOD"),
    ("LBL_INT", "LBL_INT_MOD"),
    ("LBL_WIS", "LBL_WIS_MOD"),
    ("LBL_CHA", "LBL_CHA_MOD"),
];

impl Page for Character {
    const NAME: &'static str = "character";
    const LAYOUT: &'static str = "character";

    /// Close, which a press of A only does as B does. Stance changes the
    /// member's stance, so the player steers to it: its tip shows only
    /// then. Close is also where the focus goes when AI Style it was on
    /// hides (the player's own character shown).
    fn first_focuses(&self, _: &ViewModel) -> Vec<String> {
        vec!["BTN_EXIT".to_string()]
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let me = character(vm);
        let tag = control.tag.as_str();
        // Each score as items and effects leave it, and its modifier, both
        // coloured by how far they moved the character's own score, as
        // KOTOR 2's character screen does (`bonus_colour`).
        for (at, (score, modifier)) in SCORES.iter().enumerate() {
            let value = i32::from(me.abilities[at]);
            let shown = if tag == *score {
                value.to_string()
            } else if tag == *modifier {
                signed((value - 10).div_euclid(2))
            } else {
                continue;
            };
            return ControlState {
                tint: Some(bonus_colour(value - i32::from(me.own_abilities[at]))),
                ..text(shown)
            };
        }
        match tag {
            "SLD_ALIGN" => ControlState {
                value: Some(f32::from(me.alignment.min(100)) / 100.0),
                ..ControlState::default()
            },
            "BTN_LEVELUP" if me.may_level => ControlState::default(),
            "BTN_AUTO" if me.auto_level.is_some() => ControlState::default(),
            "LBL_NEEDED_XP" | "LBL_NEXT_LEVEL" => match me.next_xp {
                Some(xp) if tag == "LBL_NEEDED_XP" => text(xp.to_string()),
                Some(_) => ControlState::default(),
                None => hidden(),
            },
            "LBL_FORCEMASTERY" => me.mastery.as_deref().map(text).unwrap_or_else(hidden),
            "BTN_LEVELUP" | "BTN_AUTO" | "BTN_3DCHAR" => hidden(),
            "LBL_3DCHAR" => ControlState {
                scene: Some(SceneView::Member {
                    nth: vm.viewed,
                    alignment: me.alignment,
                }),
                scene_turn: Some(if self.turn.1 == vm.viewed {
                    self.turn.0
                } else {
                    0.0
                }),
                ..ControlState::default()
            },
            STANCE => match &me.stance_setting {
                Some(_) => ControlState {
                    look: Look {
                        greyed: !Character::stances_on(vm),
                        ..Look::default()
                    },
                    // The name alone where "Stance: name" does not fit in
                    // half the row (beside AI Style).
                    shorter: vec![Character::stance_name(me).as_bytes().to_vec()],
                    ..text(Character::stance(me))
                },
                None => hidden(),
            },
            AI_STYLE => me.ai_style.map_or_else(hidden, |style| ControlState {
                // The style's name alone where "AI: name" does not fit.
                shorter: vec![Character::ai_style_name(style).into_bytes()],
                ..text(Character::ai_style(style))
            }),
            "LBL_VITALITY_STAT" => text(vitality(me)),
            "LBL_DEFENSE_STAT" => text(me.defence.to_string()),
            "LBL_FORCE_STAT" => text(format!("{}/{}", me.fp.0, me.fp.1)),
            "LBL_FORTITUDE_STAT" => text(signed(me.saves[0])),
            "LBL_REFLEX_STAT" => text(signed(me.saves[1])),
            "LBL_WILL_STAT" => text(signed(me.saves[2])),
            "LBL_EXPERIENCE_STAT" => text(me.xp.to_string()),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if tag == "BTN_LEVELUP" && character(vm).may_level {
            out.push(Intent::Open("levelup"));
        }
        if tag == STANCE
            && Character::stances_on(vm)
            && let Some(key) = character(vm).stance_setting.clone()
        {
            let (at, choices) = Character::picks(vm, &key);
            let next = choices[(at + 1) % choices.len()];
            out.push(Intent::Setting(key, next.to_string()));
        }
        if tag == AI_STYLE
            && let me = character(vm)
            && let Some(style) = me.ai_style
        {
            let (next, _) = AI_STYLES[(Character::ai_style_at(style) + 1) % AI_STYLES.len()];
            out.push(Intent::Game(GameAction::AiStyle {
                who: me.id,
                style: next,
            }));
        }
        if tag == "BTN_AUTO"
            && let me = character(vm)
            && let Some(auto) = me.auto_level.clone()
        {
            out.push(Intent::Game(GameAction::LevelUp {
                who: me.id,
                class: auto.class,
                ability: auto.ability,
                skills: auto.skills,
                feats: auto.feats,
                powers: auto.powers,
            }));
        }
    }

    fn focused(&mut self, tag: &str, _: &ViewModel) {
        self.focused = [STANCE, AI_STYLE].into_iter().find(|tip| *tip == tag);
    }

    /// Notes whether the member shown has AI Style, before the stack
    /// loads the layout, which is shaped for it (`shape`).
    fn ahead(&mut self, vm: &ViewModel) {
        self.style_shown = character(vm).ai_style.is_some();
    }

    /// Another member shown keeps the focus where it was: the row's
    /// buttons are where they were.
    fn reshape_keeps_focus(&self) -> bool {
        true
    }

    fn reshapes(&mut self) -> bool {
        {
            let shaped = self.shaped.load(std::sync::atomic::Ordering::Relaxed);
            shaped != 0 && shaped != 1 + u8::from(self.style_shown)
        }
    }

    /// The alignment bar only shows the member's alignment: the pad and the
    /// keys pass it by (it draws no highlight), and the pointer does not
    /// take it.
    fn takes_focus(&self, tag: &str, _: &ViewModel) -> bool {
        tag != "SLD_ALIGN"
    }

    fn left(&mut self, tag: &str) {
        if self.focused == Some(tag) {
            self.focused = None;
        }
    }

    /// The tip of Stance or AI Style over its top right corner while it has
    /// the focus. Stance's tip says what it is, or what it needs. AI
    /// Style's says what each style does.
    fn quads(&self, gui: &Gui, vm: &ViewModel, painter: &mut Painter) -> Vec<Quad> {
        let me = character(vm);
        let words = match self.focused {
            Some(STANCE) if me.stance_setting.is_some() && Character::stances_on(vm) => {
                crate::strings::STANCE_HELP
            }
            Some(STANCE) if me.stance_setting.is_some() => crate::strings::STANCE_NEEDS,
            Some(AI_STYLE) if me.ai_style.is_some() => crate::strings::AI_STYLE_HELP,
            _ => return Vec::new(),
        };
        let Some(control) = self.focused.and_then(|tag| gui.find(tag)) else {
            return Vec::new();
        };
        let [l, t, w, _] = rect_of(control);
        let extent = gui.extent;
        let page = [extent.left, extent.top, extent.width, extent.height].map(|at| at as f32);
        let mut out = DrawList::default();
        // Long words wrap, and the tip stays on the page: AI Style, and
        // Stance with the whole row, end at the row's right edge.
        painter.tooltip_within(words.as_bytes(), [l + w, t], TIP_WIDEST, page, &mut out);
        out.quads
    }

    /// Notes where the figure's view is drawn, for a drag on it.
    fn fit_drawn(&mut self, gui: &mut Gui) {
        self.view = gui.find("LBL_3DCHAR").map(|view| view.extent);
    }

    /// A press on the figure's view, then the pointer moved with the
    /// button held, turns the figure: a drag to the right turns its front
    /// to the right. Only a move over the view turns it. The pointer
    /// dragged out past the view's edge (over the stats) turns it no more,
    /// and brought back in, still held, turns it from where it came in.
    fn pointer(
        &mut self,
        pointer: crate::screen::Pointer<'_>,
        vm: &ViewModel,
        _: &mut Vec<Intent>,
    ) {
        let Some([x, y]) = pointer.at else {
            self.dragging = None;
            return;
        };
        let on_view = self.view.is_some_and(|view| {
            x >= view.left as f32
                && x <= (view.left + view.width) as f32
                && y >= view.top as f32
                && y <= (view.top + view.height) as f32
        });
        self.dragging = match self.dragging {
            _ if pointer.press && on_view => Some(Some(x)),
            Some(from) if pointer.held => {
                if let (Some(from), true) = (from, on_view) {
                    self.turn_by((x - from) * DRAG_TURN, vm);
                }
                Some(on_view.then_some(x))
            }
            _ => None,
        };
    }

    /// The right stick pushed to the right turns the figure's front to the
    /// right, as a drag does. Called each frame, it also notices another
    /// member shown (`follow`), turned or not.
    fn stick(&mut self, turn: f32, dt: f32, vm: &ViewModel) {
        self.follow(vm);
        if turn != 0.0 {
            self.turn_by(turn * STICK_TURN * dt, vm);
        }
    }

    /// Stance and AI Style: copies of Close beside it, which share the row
    /// to the member's view's right edge. The focus goes from Close to
    /// Stance to AI Style and back to Close.
    fn shape(&self, gui: &mut Gui) {
        let Some(view) = gui.find("LBL_3DCHAR") else {
            return;
        };
        let right = view.extent.left + view.extent.width;
        let Some(stance) = copy_beside(gui, "BTN_EXIT", STANCE, STANCE_GAP) else {
            return;
        };
        let shaped = 1 + u8::from(self.style_shown);
        self.shaped
            .store(shaped, std::sync::atomic::Ordering::Relaxed);
        // Half the row beside AI Style, else the whole row.
        stance.extent.width = if self.style_shown {
            (right - stance.extent.left - STANCE_GAP) / 2
        } else {
            right - stance.extent.left
        };
        if let Some(style) = copy_beside(gui, STANCE, AI_STYLE, STANCE_GAP) {
            // None left of the row where Stance has it all (AI Style hidden).
            style.extent.width = (right - style.extent.left).max(0);
        }
        let [Some(close), Some(stance), Some(style)] =
            ["BTN_EXIT", STANCE, AI_STYLE].map(|tag| gui.find(tag).map(|control| control.id))
        else {
            return;
        };
        for (id, left, right) in [
            (close, style, stance),
            (stance, close, style),
            (style, stance, close),
        ] {
            let control = gui.controls.iter_mut().find(|control| control.id == id);
            if let Some(links) = control.and_then(|control| control.moveto.as_mut()) {
                (links.left, links.right) = (left, right);
            }
        }
    }
}

/// What the abilities page lists.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Kind {
    #[default]
    Skills,
    Powers,
    Feats,
}

#[derive(Default)]
pub struct Abilities {
    kind: Kind,
    selected: Option<usize>,
    anew: bool,
    /// Another control than the list has the focus (Action bar, where the
    /// page opens): the chosen row is drawn unlit, so that one control at a
    /// time is lit. Its description still shows.
    away: bool,
    /// The list has had the focus since the page opened. Until it has, the
    /// right side (the chosen row's name, description and ranks) is empty:
    /// the page opens on Action bar, with no row chosen by the player yet.
    shown: bool,
}

impl Abilities {
    fn entries(&self, me: &CharacterView) -> Vec<Entry> {
        match self.kind {
            Kind::Skills => me.skills.clone(),
            Kind::Powers => me.powers.clone(),
            Kind::Feats => me.feats.clone(),
        }
    }
}

impl Page for Abilities {
    fn tabs(&self) -> Vec<&'static str> {
        vec!["BTN_SKILLS", "BTN_POWERS", "BTN_FEATS"]
    }

    const NAME: &'static str = "abilities";
    const LAYOUT: &'static str = "abilities";

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let me = character(vm);
        let entries = self.entries(me);
        let chosen = (self.selected.filter(|_| self.shown)).and_then(|at| entries.get(at));
        // The chosen skill's own ranks and its total (the skills list is in
        // `skills.2da` order), as KOTOR 2's skills page shows them with the
        // bonus between (`CSWGuiInGameAbilities::OnEnterSkill`).
        let rank = self
            .selected
            .filter(|_| self.kind == Kind::Skills && chosen.is_some())
            .and_then(|at| Some((*me.own_skills.get(at)?, *me.skill_totals.get(at)?)));
        let feats = self.kind == Kind::Feats;
        let told = || description(&chosen.map_or(Vec::new(), |entry| entry.description.clone()));
        let pick = |kind: Kind| ControlState {
            selected: self.kind == kind,
            look: Look {
                tab: true,
                ..Look::default()
            },
            ..ControlState::default()
        };
        match control.tag.as_str() {
            "LB_ABILITY" => rows(&entries, self.selected.filter(|_| !self.away)),
            "LBL_NAME" => ControlState {
                text: Some(chosen.map_or(Vec::new(), |entry| entry.name.clone())),
                ..ControlState::default()
            },
            // Feats' descriptions have the taller box; skills' the ranks under.
            "LB_DESC" if !feats => told(),
            "LB_DESC_FEATS" if feats => told(),
            "LB_DESC" | "LB_DESC_FEATS" => hidden(),
            "LBL_INFOBG" if rank.is_none() => hidden(),
            "LBL_RANKVAL" | "LBL_BONUSVAL" | "LBL_TOTALVAL" => match rank {
                Some((rank, _)) if control.tag == "LBL_RANKVAL" => text(rank.to_string()),
                Some((rank, total)) if control.tag == "LBL_BONUSVAL" => {
                    let bonus = total - i32::from(rank);
                    ControlState {
                        tint: Some(bonus_colour(bonus)),
                        ..text(signed(bonus))
                    }
                }
                Some((_, total)) => text(total.to_string()),
                None => hidden(),
            },
            "LBL_SKILLRANK" | "LBL_BONUS" | "LBL_TOTAL" if rank.is_none() => hidden(),
            // KOTOR 2's layout has its powers' words here ("Base Cost",
            // "Dark Side"). Its code names the skills' rows itself.
            "LBL_SKILLRANK" => skin_line(SKILL_RANK),
            "LBL_BONUS" => skin_line(SKILL_BONUS),
            "LBL_TOTAL" => skin_line(SKILL_TOTAL),
            "BTN_SKILLS" => pick(Kind::Skills),
            "BTN_POWERS" => pick(Kind::Powers),
            "BTN_FEATS" => pick(Kind::Feats),
            // A game built on kjk that leaves the action bar setup out hides
            // the button that opens it.
            BAR_SETUP if vm.shut(<crate::screens::action_bar::ActionBar as Page>::NAME) => hidden(),
            BAR_SETUP => text(BAR_SETUP_WORDS),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        let kind = match tag {
            "BTN_SKILLS" => Kind::Skills,
            "BTN_POWERS" => Kind::Powers,
            "BTN_FEATS" => Kind::Feats,
            BAR_SETUP => {
                out.push(Intent::Swap(
                    <crate::screens::action_bar::ActionBar as Page>::NAME,
                ));
                return;
            }
            _ => return,
        };
        if kind != self.kind {
            self.kind = kind;
            self.selected = None;
            self.anew = true;
        }
    }

    fn lists_anew(&mut self) -> bool {
        std::mem::take(&mut self.anew)
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel) {
        self.select(list, index, vm);
    }

    fn focused(&mut self, tag: &str, _: &ViewModel) {
        self.away = tag != "LB_ABILITY";
        self.shown |= !self.away;
    }

    /// From Action bar, Up goes to the list's last row and Down round to
    /// its first, whichever row was last chosen.
    fn list_entry(&self, from: &str, key: crate::input::Key) -> Option<(&'static str, bool)> {
        use crate::input::Key;
        match key {
            Key::Up if from == BAR_SETUP => Some(("LB_ABILITY", true)),
            Key::Down if from == BAR_SETUP => Some(("LB_ABILITY", false)),
            _ => None,
        }
    }

    fn left(&mut self, tag: &str) {
        if tag != "LB_ABILITY" {
            self.away = false;
        }
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if list == "LB_ABILITY" {
            self.selected = Some(index);
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some("LB_ABILITY")
    }

    /// Action bar, else the list's first row.
    fn first_focuses(&self, _: &ViewModel) -> Vec<String> {
        [BAR_SETUP, "LB_ABILITY"].map(str::to_string).to_vec()
    }

    /// A controller's X opens the action bar setup page from any of the
    /// three lists. The hints at the bottom of the screen show X with the
    /// button's words.
    fn pad_x(&self) -> Option<&str> {
        Some(BAR_SETUP)
    }

    /// The button that opens the action bar setup page, beside Close.
    fn shape(&self, gui: &mut Gui) {
        copy_beside(gui, "BTN_EXIT", BAR_SETUP, BAR_SETUP_GAP);
    }
}

/// The abilities page's button that opens the action bar setup page, its
/// words, and its gap from Close beside it (layout pixels). The button shows
/// no key, so a player who left the setup page's key unbound sees no empty
/// key box.
const BAR_SETUP: &str = "BTN_ACTIONBAR";
const BAR_SETUP_WORDS: &str = "Action bar";
const BAR_SETUP_GAP: i32 = 10;

/// What the messages page lists.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Log {
    #[default]
    Feedback,
    Dialog,
    Combat,
}

/// Each tab of the messages page: its button, its list, what it lists.
const LOGS: [(&str, &str, Log); 3] = [
    ("BTN_FEEDBACK", "LB_MESSAGES", Log::Feedback),
    ("BTN_DIALOG", "LB_DIALOG", Log::Dialog),
    ("BTN_COMBAT", "LB_COMBAT", Log::Combat),
];

/// The feedback, dialogue and combat logs, one tab each; each shows its
/// newest lines until scrolled. The effects tab waits for the party's
/// effects.
#[derive(Default)]
pub struct Messages {
    log: Log,
}

impl Page for Messages {
    fn tabs(&self) -> Vec<&'static str> {
        LOGS.iter().map(|(tag, ..)| *tag).collect()
    }

    const NAME: &'static str = "messages";
    const LAYOUT: &'static str = "messages";

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let tag = control.tag.as_str();
        if let Some((_, _, log)) = LOGS.iter().find(|(button, ..)| *button == tag) {
            return ControlState {
                selected: *log == self.log,
                look: Look {
                    tab: true,
                    ..Look::default()
                },
                ..ControlState::default()
            };
        }
        if let Some((_, _, log)) = LOGS.iter().find(|(_, list, _)| *list == tag) {
            if *log != self.log {
                return hidden();
            }
            let lines = match log {
                Log::Feedback => &vm.feedback,
                Log::Dialog => &vm.dialog_log,
                Log::Combat => &vm.combat_log,
            };
            return ControlState {
                list: Some(ListView {
                    rows: lines
                        .iter()
                        .map(|line| Row {
                            text: crate::strings::bytes(line),
                            ..Row::default()
                        })
                        .collect(),
                    fit: true,
                    pick: true,
                    follow: true,
                    ..ListView::default()
                }),
                ..ControlState::default()
            };
        }
        match tag {
            "LB_EFFECTS_GOOD" | "LB_EFFECTS_BAD" | "LBL_EFFECTS_GOOD" | "LBL_EFFECTS_BAD" => {
                hidden()
            }
            "BTN_EFFECTS" => disabled(),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, _: &mut Vec<Intent>) {
        if let Some((_, _, log)) = LOGS.iter().find(|(button, ..)| *button == tag) {
            self.log = *log;
        }
    }

    fn list_mode(&self, _list: &str) -> ListMode {
        ListMode::Scroll
    }

    fn first_focus(&self) -> Option<&str> {
        Some("LB_MESSAGES")
    }
}

/// The character page's member and the stance sets offered.
pub fn character_stand_in(
    source: &mut dyn crate::catalogue::Source,
    vm: &mut crate::vm::ViewModel,
) -> Result<(), String> {
    vm.character = Some(source.member());
    vm.stances = source.stances();
    Ok(())
}
