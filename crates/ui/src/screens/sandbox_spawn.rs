//! Sandbox NPC roster, using KJK's native controls and character preview.

use fmt_odyssey::gui::{Control, Gui};

use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{Screen, ScreenId};
use crate::screens::tab::{enabled, hidden, text};
use crate::vm::{SceneView, ViewModel};

const ROSTER_TAB: &str = "BTN_NPC_ROSTER";
const CUSTOM_TAB: &str = "BTN_NPC_CUSTOM";
const HP_DOWN: &str = "BTN_NPC_HP_DOWN";
const HP_UP: &str = "BTN_NPC_HP_UP";
const FP_DOWN: &str = "BTN_NPC_FP_DOWN";
const FP_UP: &str = "BTN_NPC_FP_UP";
const FEAT: &str = "LB_NPC_FEATS";
const ADDED: &str = "LB_NPC_ADDED_FEATS";
const ADD: &str = "BTN_NPC_ADD_FEAT";
const REMOVE: &str = "BTN_NPC_REMOVE_FEAT";
const ABILITY_MODE: &str = "BTN_NPC_ABILITY_MODE";
const CLEAR: &str = "BTN_CLEAR_SANDBOX_NPCS";
const DELETE: &str = "BTN_DELETE_SANDBOX_NPC";
const HOSTILITY: &str = "BTN_EDIT_HOSTILITY";
const WEAPON: &str = "LB_NPC_WEAPONS";
const OFF: &str = "LB_NPC_OFF_HAND";
const ABILITY_LIST_HEIGHT: i32 = 125;
const SINGLE: &str = "BTN_NPC_WEAPON_SINGLE";
const MODE: &str = "BTN_NPC_WEAPON_MODE";
const CLEAR_PANEL: &str = "LBL_NPC_CLEAR_PANEL";
// Previous, label, next. Single, dual main hand, dual off hand.
const COLOUR_CONTROLS: [[&str; 3]; 3] = [
    [
        "BTN_NPC_SINGLE_COLOUR_PREV",
        "LBL_NPC_SINGLE_COLOUR",
        "BTN_NPC_SINGLE_COLOUR_NEXT",
    ],
    [
        "BTN_NPC_MAIN_COLOUR_PREV",
        "LBL_NPC_MAIN_COLOUR",
        "BTN_NPC_MAIN_COLOUR_NEXT",
    ],
    [
        "BTN_NPC_OFF_COLOUR_PREV",
        "LBL_NPC_OFF_COLOUR",
        "BTN_NPC_OFF_COLOUR_NEXT",
    ],
];
const ACTION_ROW: i32 = 250 + ABILITY_LIST_HEIGHT;
const WEAPON_LIST_TOP: i32 = 184;
const WEAPON_LIST_HEIGHT: i32 = ACTION_ROW - WEAPON_LIST_TOP - 3;

fn colour_control(tag: &str) -> Option<(usize, usize)> {
    COLOUR_CONTROLS
        .iter()
        .enumerate()
        .find_map(|(group, tags)| {
            tags.iter()
                .position(|name| *name == tag)
                .map(|index| (group, index))
        })
}
const CLEAR_PROMPT: &str = "LBL_NPC_CLEAR_PROMPT";
const YES: &str = "BTN_NPC_CLEAR_YES";
const NO: &str = "BTN_NPC_CLEAR_NO";

#[derive(Debug, Clone, PartialEq)]
pub struct WeaponChoice {
    pub template: String,
    pub name: String,
    pub icon: String,
    pub dual: Option<bool>,
    pub off: bool,
    pub colours: Vec<(String, String)>,
}
const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const NPC: &str = "LB_GAMES";
const VARIANT: &str = "LBL_NPC_VARIANT";
const VAR_PREV: &str = "BTN_VARIANT_PREV";
const VAR_NEXT: &str = "BTN_VARIANT_NEXT";
const APPEARANCE: &str = "LBL_NPC_APPEARANCE";
const LOOK_PREV: &str = "BTN_LOOK_PREV";
const LOOK_NEXT: &str = "BTN_LOOK_NEXT";
const GLOW: &str = "LBL_NPC_GLOW";
const PREVIEW: &str = "LBL_SCREENSHOT";
const LEVEL_HEALTH: &str = "LBL_NPC_LEVEL_HEALTH";
const FORCE_FEATS: &str = "LBL_NPC_FORCE_FEATS";
const COPY: &str = "BTN_COPY_TO_TOOL";
const SPAWN: &str = "BTN_SAVELOAD";
const FACTION: &str = "BTN_NPC_FACTION";
const AI: &str = "BTN_NPC_AI";
const TARGET: &str = "BTN_NPC_TARGET";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Category {
    Named,
    ForceUsers,
    Droids,
    Creatures,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    pub template: String,
    pub faction: &'static str,
    pub loadout: String,
    pub combat_key: String,
    pub level: u8,
    pub health: u16,
    pub force: u16,
    pub feats: Vec<u16>,
    pub name: String,
    pub weapons: String,
    pub category: Category,
    pub portrait: Option<SceneView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbilityChoice {
    pub row: u16,
    pub name: String,
    pub icon: Option<String>,
}

struct Group {
    label: String,
    variants: Vec<usize>,
    appearances: Vec<usize>,
}

pub struct Menu {
    group: usize,
    variant: usize,
    appearance: usize,
    groups: Vec<Group>,
    letters: [Option<usize>; 26],
    hostile: bool,
    ai: bool,
    target: bool,
    recalled: bool,
    customize: bool,
    hp: u16,
    fp: u16,
    feats: Vec<u16>,
    powers: Vec<u16>,
    power_mode: bool,
    hostility: u8,
    feat_choice: usize,
    feat_remove: usize,
    weapons: [Option<usize>; 2],
    colours: [usize; 2],
    dual: bool,
    confirm_clear: bool,
}

impl Menu {
    pub fn new(vm: &ViewModel) -> Self {
        let mut groups = std::collections::BTreeMap::<(String, &str), Group>::new();
        for (index, npc) in vm.sandbox_npcs.iter().enumerate() {
            let label = if npc.weapons.is_empty() {
                npc.name.clone()
            } else {
                format!("{} ({})", npc.name, npc.weapons)
            };
            // Equipment names can differ between module templates of the same
            // weapon type. Keep those builds together under the shortest label.
            let weapon_types = if npc.weapons.is_empty() {
                ""
            } else {
                &npc.loadout
            };
            let group = groups
                .entry((npc.name.to_lowercase(), weapon_types))
                .or_insert_with(|| Group {
                    label: label.clone(),
                    variants: Vec::new(),
                    appearances: Vec::new(),
                });
            if label.len() < group.label.len() {
                group.label = label;
            }
            if !group
                .variants
                .iter()
                .any(|&i| vm.sandbox_npcs[i].combat_key == npc.combat_key)
            {
                group.variants.push(index);
            }
            if npc.portrait.is_some()
                && !group
                    .appearances
                    .iter()
                    .any(|&i| vm.sandbox_npcs[i].portrait == npc.portrait)
            {
                group.appearances.push(index);
            }
        }
        let mut groups: Vec<_> = groups
            .into_values()
            .map(|group| (group.label.to_lowercase(), group))
            .collect();
        groups.sort_by(|a, b| a.0.cmp(&b.0));
        let mut letters = [None; 26];
        for (index, (name, _)) in groups.iter().enumerate() {
            if let Some(first @ b'a'..=b'z') = name.bytes().next() {
                letters[usize::from(first - b'a')].get_or_insert(index);
            }
        }
        Self {
            group: 0,
            variant: 0,
            appearance: 0,
            groups: groups.into_iter().map(|(_, group)| group).collect(),
            letters,
            hostile: true,
            ai: true,
            target: true,
            recalled: false,
            customize: false,
            hp: 100,
            fp: 0,
            feats: Vec::new(),
            powers: Vec::new(),
            power_mode: false,
            hostility: 0,
            feat_choice: 0,
            feat_remove: 0,
            weapons: [None; 2],
            colours: [0; 2],
            dual: false,
            confirm_clear: false,
        }
    }

    fn choices<'a>(&self, vm: &'a ViewModel) -> &'a [AbilityChoice] {
        if self.power_mode {
            &vm.sandbox_powers
        } else {
            &vm.sandbox_feats
        }
    }

    fn abilities(&self) -> &[u16] {
        if self.power_mode {
            &self.powers
        } else {
            &self.feats
        }
    }

    fn abilities_mut(&mut self) -> &mut Vec<u16> {
        if self.power_mode {
            &mut self.powers
        } else {
            &mut self.feats
        }
    }

    fn letter_row(&self, letter: &str) -> Option<usize> {
        let index = ALPHABET.find(letter)?;
        self.letters.get(index).copied().flatten()
    }

    fn group(&self) -> Option<&Group> {
        self.groups.get(self.group)
    }

    fn appearance<'a>(&self, vm: &'a ViewModel) -> Option<&'a Npc> {
        vm.sandbox_npcs
            .get(*self.group()?.appearances.get(self.appearance)?)
    }

    fn npc<'a>(&self, vm: &'a ViewModel) -> Option<&'a Npc> {
        vm.sandbox_npcs
            .get(*self.group()?.variants.get(self.variant)?)
    }
}

impl Menu {
    fn weapon_choices<'a>(
        &self,
        vm: &'a ViewModel,
        hand: usize,
    ) -> impl Iterator<Item = (usize, &'a WeaponChoice)> {
        let dual = self.dual;
        let main = self.weapons[0]
            .and_then(|index| vm.sandbox_weapons.get(index))
            .and_then(|weapon| weapon.dual);
        vm.sandbox_weapons
            .iter()
            .enumerate()
            .filter(move |(_, weapon)| {
                !dual
                    || (weapon.dual.is_some()
                        && (hand == 0
                            || (weapon.off
                                && main.is_none_or(|ranged| weapon.dual == Some(ranged)))))
            })
    }

    fn weapon_row(&self, vm: &ViewModel, hand: usize) -> ControlState {
        let selected = self
            .weapon_choices(vm, hand)
            .position(|(index, _)| self.weapons[hand] == Some(index));
        let default = if !self.dual { "NPC Default" } else { "None" };
        ability_options(
            std::iter::once(Row {
                text: crate::strings::bytes(default),
                ..Row::default()
            })
            .chain(self.weapon_choices(vm, hand).map(|(_, weapon)| Row {
                text: crate::strings::bytes(&weapon.name),
                icon: Some(weapon.icon.clone()),
                ..Row::default()
            })),
            selected.map_or(0, |index| index + 1),
        )
    }

    fn colour_choices<'a>(&self, vm: &'a ViewModel, hand: usize) -> &'a [(String, String)] {
        self.weapons[hand]
            .and_then(|index| vm.sandbox_weapons.get(index))
            .map_or(&[], |weapon| weapon.colours.as_slice())
    }

    fn template<'a>(&self, vm: &'a ViewModel, hand: usize) -> &'a str {
        self.weapons[hand]
            .and_then(|index| vm.sandbox_weapons.get(index))
            .map_or("", |weapon| {
                self.colours[hand]
                    .checked_sub(1)
                    .and_then(|index| weapon.colours.get(index))
                    .map_or(weapon.template.as_str(), |(template, _)| template.as_str())
            })
    }
}

fn ability_options(rows: impl Iterator<Item = Row>, selected: usize) -> ControlState {
    ControlState {
        list: Some(ListView {
            rows: rows.collect(),
            selected: Some(selected),
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

fn ability_row(choice: &AbilityChoice) -> Row {
    Row {
        text: crate::strings::bytes(&choice.name),
        icon: choice.icon.clone(),
        ..Row::default()
    }
}

fn options<T: AsRef<str>>(rows: impl Iterator<Item = T>, selected: usize) -> ControlState {
    ControlState {
        list: Some(ListView {
            rows: rows
                .map(|word| Row {
                    text: crate::strings::bytes(word.as_ref()),
                    ..Row::default()
                })
                .collect(),
            selected: Some(selected),
            fit: true,
            pick: true,
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

impl Screen for Menu {
    fn id(&self) -> ScreenId {
        ScreenId("sandbox_spawn")
    }
    fn live_overlay(&self) -> bool {
        true
    }

    fn layout(&self) -> &str {
        "saveload"
    }
    fn remembered_scroll(&self) -> Option<&'static str> {
        Some(NPC)
    }

    fn first_focus(&self) -> Option<&str> {
        Some(if self.confirm_clear { NO } else { NPC })
    }

    fn state(&self, c: &Control, vm: &ViewModel) -> ControlState {
        let tag = c.tag.as_str();
        if matches!(tag, CLEAR_PANEL | CLEAR_PROMPT | YES | NO) {
            return if self.confirm_clear {
                match tag {
                    CLEAR_PROMPT => text("Are you sure? This will delete all spawned NPCs"),
                    YES => text("Yes"),
                    NO => text("No"),
                    _ => text(""),
                }
            } else {
                hidden()
            };
        }
        if let Some((group, index)) = colour_control(tag) {
            let hand = usize::from(group == 2);
            let choices = self.colour_choices(vm, hand);
            if !self.customize || self.dual != (group != 0) || choices.is_empty() {
                return hidden();
            }
            let label = match index {
                0 => "<",
                2 => ">",
                _ => self.colours[hand]
                    .checked_sub(1)
                    .and_then(|index| choices.get(index))
                    .map_or("Default", |(_, name)| name.as_str()),
            };
            let mut state = text(label);
            state.disabled = self.confirm_clear;
            return state;
        }
        let ordinary = || {
            let npc = self.npc(vm);
            if let Some(letter) = tag.strip_prefix("BTN_LETTER_") {
                if self.customize {
                    return hidden();
                }
                return ControlState {
                    text: Some(crate::strings::bytes(letter)),
                    ..enabled(self.letter_row(letter).is_some())
                };
            }
            if self.customize
                && matches!(
                    tag,
                    NPC | VARIANT
                        | VAR_PREV
                        | VAR_NEXT
                        | APPEARANCE
                        | LOOK_PREV
                        | LOOK_NEXT
                        | SPAWN
                        | PREVIEW
                        | GLOW
                        | FACTION
                        | LEVEL_HEALTH
                        | FORCE_FEATS
                        | "LBL_PLANETNAME"
                )
            {
                return hidden();
            }
            if !self.customize
                && matches!(
                    tag,
                    HP_DOWN
                        | HP_UP
                        | FP_DOWN
                        | FP_UP
                        | FEAT
                        | ADDED
                        | ADD
                        | REMOVE
                        | WEAPON
                        | OFF
                        | MODE
                        | SINGLE
                        | "LB_NPC_MAIN_HAND"
                        | "LBL_NPC_MAIN_HAND"
                        | "LBL_NPC_OFF_HAND"
                        | ABILITY_MODE
                        | HOSTILITY
                        | DELETE
                        | "LBL_EDIT_HP"
                        | "LBL_EDIT_FP"
                        | "LBL_EDIT_FEAT"
                        | "LBL_EDIT_ADDED"
                )
            {
                return hidden();
            }
            match tag {
                ROSTER_TAB | CUSTOM_TAB => ControlState {
                    selected: self.customize == (tag == CUSTOM_TAB),
                    ..text(if tag == CUSTOM_TAB {
                        "Customize NPCs"
                    } else {
                        "NPCs"
                    })
                },
                "LBL_EDIT_HP" => text(format!("HP {}", self.hp)),
                "LBL_EDIT_FP" => text(format!("FP {}", self.fp)),
                CLEAR => text("Clear All NPCs"),
                DELETE => text("Delete NPC"),
                ABILITY_MODE => text(if self.power_mode {
                    "Force Powers"
                } else {
                    "Feats"
                }),
                HOSTILITY => text(match self.hostility {
                    1 => "Hostility: Friendly",
                    2 => "Hostility: Hostile",
                    _ => "Hostility: Keep Current",
                }),
                "LBL_EDIT_FEAT" => text(if self.power_mode {
                    "Select Force Power"
                } else {
                    "Select Feat"
                }),
                "LBL_EDIT_ADDED" => text(if self.power_mode {
                    "NPC Force Powers"
                } else {
                    "NPC Feats"
                }),
                SINGLE | MODE => ControlState {
                    selected: self.dual == (tag == MODE),
                    ..text(if tag == MODE {
                        "Dual Wield"
                    } else {
                        "Single/Two-Hands"
                    })
                },
                "LBL_NPC_MAIN_HAND" if self.dual => text("Main Hand"),
                "LBL_NPC_OFF_HAND" if self.dual => text("Off Hand"),
                HP_DOWN | FP_DOWN => text("<"),
                HP_UP | FP_UP => text(">"),
                FEAT => ability_options(self.choices(vm).iter().map(ability_row), self.feat_choice),
                ADDED => ability_options(
                    self.abilities().iter().map(|row| {
                        self.choices(vm)
                            .iter()
                            .find(|choice| choice.row == *row)
                            .map_or_else(
                                || Row {
                                    text: crate::strings::bytes(&format!("Row {row}")),
                                    ..Row::default()
                                },
                                ability_row,
                            )
                    }),
                    self.feat_remove,
                ),
                ADD => text(if self.power_mode {
                    "Add Power"
                } else {
                    "Add Feat"
                }),
                REMOVE => text(if self.power_mode {
                    "Remove Power"
                } else {
                    "Remove Feat"
                }),
                WEAPON if !self.dual => self.weapon_row(vm, 0),
                "LB_NPC_MAIN_HAND" if self.dual => self.weapon_row(vm, 0),
                OFF if self.dual => self.weapon_row(vm, 1),
                NPC => options(self.groups.iter().map(|group| &group.label), self.group),
                VARIANT => text(format!(
                    "Variant {}/{}",
                    self.variant + 1,
                    self.group().map_or(0, |group| group.variants.len())
                )),
                APPEARANCE => text(format!(
                    "Look {}/{}",
                    self.appearance + 1,
                    self.group().map_or(0, |group| group.appearances.len())
                )),
                VAR_PREV | VAR_NEXT => ControlState {
                    text: Some(crate::strings::bytes(if c.tag == VAR_PREV {
                        "<"
                    } else {
                        ">"
                    })),
                    ..enabled(self.group().is_some_and(|group| group.variants.len() > 1))
                },
                LOOK_PREV | LOOK_NEXT => ControlState {
                    text: Some(crate::strings::bytes(if c.tag == LOOK_PREV {
                        "<"
                    } else {
                        ">"
                    })),
                    ..enabled(
                        self.group()
                            .is_some_and(|group| group.appearances.len() > 1),
                    )
                },
                GLOW => ControlState {
                    fill: Some(
                        if self.hostile {
                            "sandbox-glow-red"
                        } else {
                            "sandbox-glow-blue"
                        }
                        .into(),
                    ),
                    ..ControlState::default()
                },
                PREVIEW => ControlState {
                    fill: Some(String::new()),
                    scene: self.appearance(vm).or(npc).and_then(|npc| {
                        match npc.portrait.as_ref()? {
                            SceneView::Dressed {
                                appearance,
                                armour,
                                good_evil,
                            } => Some(SceneView::SandboxNpc {
                                appearance: *appearance,
                                armour: armour.clone(),
                                good_evil: *good_evil,
                            }),
                            _ => None,
                        }
                    }),
                    ..ControlState::default()
                },
                "LBL_PLANETNAME" => text(npc.map_or("No NPC selected", |npc| &npc.name)),
                LEVEL_HEALTH => npc.map_or_else(hidden, |npc| {
                    text(format!("Level {}    Health {}", npc.level, npc.health))
                }),
                FORCE_FEATS => npc.map_or_else(hidden, |npc| {
                    text(format!("FP {}    Feats {}", npc.force, npc.feats.len()))
                }),
                COPY => ControlState {
                    text: Some(crate::strings::bytes("Copy to Tool Blaster")),
                    ..enabled(self.customize || npc.is_some())
                },
                SPAWN => ControlState {
                    text: Some(crate::strings::bytes("Spawn")),
                    ..enabled(npc.is_some())
                },
                FACTION => text(if self.hostile { "Hostile" } else { "Friendly" }),
                AI | TARGET => {
                    let label = match (c.tag.as_str(), self.ai, self.target) {
                        (AI, true, _) => "AI: On",
                        (AI, false, _) => "AI: Off",
                        (_, _, true) => "Target Player: On",
                        (_, _, false) => "Target Player: Off",
                    };
                    text(label)
                }
                _ => hidden(),
            }
        };
        let mut control = ordinary();
        control.disabled |= self.confirm_clear;
        control
    }

    fn select(&mut self, list: &str, index: usize, vm: &ViewModel) {
        if self.confirm_clear {
            return;
        }
        match list {
            NPC if index < self.groups.len() && index != self.group => {
                self.group = index;
                self.variant = 0;
                self.appearance = 0;
            }
            FEAT if index < self.choices(vm).len() => self.feat_choice = index,
            ADDED if index < self.abilities().len() => self.feat_remove = index,
            WEAPON | "LB_NPC_MAIN_HAND" | OFF => {
                let hand = usize::from(list == OFF);
                let chosen = index
                    .checked_sub(1)
                    .and_then(|index| self.weapon_choices(vm, hand).nth(index))
                    .map(|(index, _)| index);
                if self.weapons[hand] != chosen {
                    self.weapons[hand] = chosen;
                    self.colours[hand] = 0;
                }
                if hand == 0
                    && self.dual
                    && self.weapons[1].is_some_and(|off| {
                        !self.weapon_choices(vm, 1).any(|(index, _)| index == off)
                    })
                {
                    self.weapons[1] = None;
                    self.colours[1] = 0;
                }
            }
            _ => {}
        }
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, _: &mut Vec<Intent>) {
        self.select(list, index, vm);
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if self.confirm_clear {
            if tag == YES {
                out.push(Intent::SandboxClearNpcs);
            }
            if matches!(tag, YES | NO) {
                self.confirm_clear = false;
            }
            return;
        }
        if let Some((group, arrow)) = colour_control(tag) {
            let hand = usize::from(group == 2);
            let count = self.colour_choices(vm, hand).len();
            if self.customize && self.dual == (group != 0) && count > 0 && arrow != 1 {
                let step = if arrow == 0 { count } else { 1 };
                self.colours[hand] = (self.colours[hand] + step) % (count + 1);
            }
            return;
        }
        if let Some(letter) = tag.strip_prefix("BTN_LETTER_") {
            if let Some(first) = self.letter_row(letter) {
                out.push(Intent::ScrollTo(NPC, first));
            }
            return;
        }
        match tag {
            ROSTER_TAB => self.customize = false,
            CUSTOM_TAB => self.customize = true,
            HP_DOWN => self.hp = self.hp.saturating_sub(10).max(1),
            HP_UP => self.hp = self.hp.saturating_add(10),
            FP_DOWN => self.fp = self.fp.saturating_sub(10),
            FP_UP => self.fp = self.fp.saturating_add(10),
            ABILITY_MODE => {
                self.power_mode = !self.power_mode;
                self.feat_choice = 0;
                self.feat_remove = 0;
            }
            HOSTILITY => self.hostility = (self.hostility + 1) % 3,
            ADD => {
                if let Some(row) = self
                    .choices(vm)
                    .get(self.feat_choice)
                    .map(|choice| choice.row)
                    && !self.abilities().contains(&row)
                {
                    self.abilities_mut().push(row);
                    self.feat_remove = self.abilities().len() - 1;
                }
            }
            REMOVE if self.feat_remove < self.abilities().len() => {
                let index = self.feat_remove;
                self.abilities_mut().remove(index);
                self.feat_remove = index.min(self.abilities().len().saturating_sub(1));
            }
            VAR_PREV | VAR_NEXT => {
                if let Some(count) = self
                    .group()
                    .map(|group| group.variants.len())
                    .filter(|count| *count > 0)
                {
                    self.variant =
                        (self.variant + if tag == VAR_PREV { count - 1 } else { 1 }) % count;
                }
            }
            LOOK_PREV | LOOK_NEXT => {
                if let Some(count) = self
                    .group()
                    .map(|group| group.appearances.len())
                    .filter(|count| *count > 0)
                {
                    self.appearance =
                        (self.appearance + if tag == LOOK_PREV { count - 1 } else { 1 }) % count;
                }
            }
            FACTION => self.hostile = !self.hostile,
            AI | TARGET => {
                if tag == AI {
                    self.ai = !self.ai;
                } else {
                    self.target = !self.target;
                }
                out.push(Intent::SandboxNpcSettings {
                    ai: self.ai,
                    target_player: self.target,
                });
            }
            CLEAR => self.confirm_clear = true,
            SINGLE | MODE if self.dual != (tag == MODE) => {
                self.dual = tag == MODE;
                self.weapons[1] = None;
                self.colours[1] = 0;
                if self.dual
                    && self.weapons[0].is_some_and(|index| vm.sandbox_weapons[index].dual.is_none())
                {
                    self.weapons[0] = None;
                    self.colours[0] = 0;
                }
            }
            DELETE if self.customize => out.push(Intent::SandboxSpawn {
                copy_to_tool: true,
                template: "\tdelete".into(),
                hostile: self.hostile,
                ai: self.ai,
                target_player: self.target,
            }),
            COPY if self.customize => {
                let feats = self
                    .feats
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let main = self.template(vm, 0);
                let weapon = if self.dual {
                    format!("{main},{}", self.template(vm, 1))
                } else {
                    main.to_string()
                };
                out.push(Intent::SandboxSpawn {
                    copy_to_tool: true,
                    template: format!(
                        "\t{}:{}:{}:{}:{}:{}",
                        self.hp,
                        self.fp,
                        feats,
                        weapon,
                        self.powers
                            .iter()
                            .map(u16::to_string)
                            .collect::<Vec<_>>()
                            .join(","),
                        self.hostility
                    ),
                    hostile: self.hostile,
                    ai: self.ai,
                    target_player: self.target,
                });
            }
            SPAWN | COPY => {
                if let Some(npc) = self.npc(vm) {
                    let template = self
                        .appearance(vm)
                        .filter(|look| look.template != npc.template && npc.portrait.is_some())
                        .map_or_else(
                            || npc.template.clone(),
                            |look| format!("{}|{}", npc.template, look.template),
                        );
                    out.push(Intent::SandboxSpawn {
                        copy_to_tool: tag == COPY,
                        template,
                        hostile: self.hostile,
                        ai: self.ai,
                        target_player: self.target,
                    });
                }
            }
            _ => {}
        }
    }

    fn recall(&mut self, visit: &crate::screen::Visit) {
        if self.recalled {
            return;
        }
        self.recalled = true;
        let Some(saved) = visit.tab("sandbox_spawn_alphabetical").checked_sub(1) else {
            return;
        };
        self.group = (saved & 65535).min(self.groups.len().saturating_sub(1));
        if let Some(group) = self.group() {
            let (variants, appearances) = (group.variants.len(), group.appearances.len());
            self.variant = ((saved >> 16) & 63).min(variants.saturating_sub(1));
            self.appearance = ((saved >> 22) & 63).min(appearances.saturating_sub(1));
        }
        self.hostile = saved & (1 << 28) != 0;
        self.ai = saved & (1 << 29) != 0;
        self.target = saved & (1 << 30) != 0;
    }

    fn advance(&mut self, _: f32, out: &mut Vec<Intent>) {
        let saved = self.group.min(65535)
            | (self.variant.min(63) << 16)
            | (self.appearance.min(63) << 22)
            | (usize::from(self.hostile) << 28)
            | (usize::from(self.ai) << 29)
            | (usize::from(self.target) << 30);
        out.push(Intent::Remember(crate::screen::Remembered {
            screen: "sandbox_spawn_alphabetical",
            page: false,
            tab: saved + 1,
        }));
    }

    fn shape(&self, gui: &mut Gui) {
        let (Some(list), Some(button), Some(preview), Some(name)) = (
            gui.find(NPC),
            gui.find(SPAWN),
            gui.find(PREVIEW),
            gui.find("LBL_PLANETNAME"),
        ) else {
            return;
        };
        let Some(row) = list.proto.as_deref() else {
            return;
        };
        let mut row_button = button.clone();
        row_button.border.clone_from(&row.border);
        row_button.hilight.clone_from(&row.hilight);
        row_button.text.clone_from(&row.text);
        row_button.own.text_size = Some(0.86);
        let mut stats = name.clone();
        stats.own.text_size = Some(0.82);
        let mut next = 30;
        let mut control = |original: &Control, tag: &str, left, top, width, height| {
            let mut c = original.clone();
            c.id = next;
            next += 1;
            c.parent = -1;
            c.tag = tag.into();
            let x = left - c.extent.left;
            let y = top - c.extent.top;
            let w = width - c.extent.width;
            let h = height - c.extent.height;
            c.extent.left = left;
            c.extent.top = top;
            c.extent.width = width;
            c.extent.height = height;
            c.moveto = None;
            c.padding = 3;
            if let Some(proto) = c.proto.as_deref_mut() {
                proto.extent.left = left + 5;
                proto.extent.top = top + 10;
                proto.extent.width = width - 25;
                if let Some(border) = proto.border.as_mut() {
                    border.inner_offset = 4;
                }
                proto.extent.height = 23;
            }
            if let Some(bar) = c.scrollbar.as_deref_mut() {
                bar.extent.left += x + w;
                bar.extent.top += y;
                bar.extent.height += h;
            }
            c
        };
        let mut controls = vec![
            control(&row_button, ROSTER_TAB, 32, 127, 171, 29),
            control(list, NPC, 92, 162, 421, 306),
            control(&row_button, AI, 32, 481, 230, 29),
            control(&row_button, TARGET, 276, 481, 230, 29),
            control(preview, GLOW, 520, 123, 214, 172),
            control(preview, PREVIEW, 520, 123, 214, 172),
            control(name, "LBL_PLANETNAME", 520, 297, 214, 24),
            control(name, VARIANT, 555, 365, 144, 26),
            control(&row_button, VAR_PREV, 520, 365, 33, 26),
            control(&row_button, VAR_NEXT, 701, 365, 33, 26),
            control(name, APPEARANCE, 555, 397, 144, 26),
            control(&row_button, LOOK_PREV, 520, 397, 33, 26),
            control(&row_button, LOOK_NEXT, 701, 397, 33, 26),
            control(button, FACTION, 520, 433, 214, 30),
            control(&row_button, SPAWN, 520, 500, 214, 29),
            control(&stats, LEVEL_HEALTH, 520, 321, 214, 22),
            control(&stats, FORCE_FEATS, 520, 343, 214, 22),
            control(&row_button, COPY, 520, 467, 214, 29),
            control(&row_button, CUSTOM_TAB, 208, 127, 171, 29),
            control(&stats, "LBL_EDIT_HP", 67, 164, 100, 26),
            control(&row_button, HP_DOWN, 32, 164, 33, 26),
            control(&row_button, HP_UP, 170, 164, 33, 26),
            control(&stats, "LBL_EDIT_FP", 244, 164, 98, 26),
            control(&row_button, FP_DOWN, 208, 164, 33, 26),
            control(&row_button, FP_UP, 346, 164, 33, 26),
            control(&stats, "LBL_EDIT_FEAT", 32, 228, 169, 21),
            control(&stats, "LBL_EDIT_ADDED", 208, 228, 171, 21),
            control(list, FEAT, 32, 250, 169, ABILITY_LIST_HEIGHT),
            control(list, ADDED, 208, 250, 171, ABILITY_LIST_HEIGHT),
            control(&row_button, ADD, 32, ACTION_ROW, 169, 24),
            control(&row_button, REMOVE, 208, ACTION_ROW, 171, 24),
            control(&row_button, SINGLE, 388, 127, 167, 29),
            control(&row_button, MODE, 564, 127, 170, 29),
            control(&stats, "LBL_NPC_MAIN_HAND", 388, 159, 167, 23),
            control(&stats, "LBL_NPC_OFF_HAND", 564, 159, 170, 23),
            control(list, WEAPON, 388, WEAPON_LIST_TOP, 346, WEAPON_LIST_HEIGHT),
            control(
                list,
                "LB_NPC_MAIN_HAND",
                388,
                WEAPON_LIST_TOP,
                167,
                WEAPON_LIST_HEIGHT,
            ),
            control(list, OFF, 564, WEAPON_LIST_TOP, 170, WEAPON_LIST_HEIGHT),
            control(&row_button, ABILITY_MODE, 32, 196, 169, 26),
            control(&row_button, HOSTILITY, 208, 196, 171, 26),
            control(&row_button, CLEAR, 276, 513, 230, 26),
            control(&row_button, DELETE, 520, 433, 214, 30),
        ];
        for (index, letter) in ALPHABET.chars().enumerate() {
            controls.push(control(
                &row_button,
                &format!("BTN_LETTER_{letter}"),
                32 + (index / 13) as i32 * 27,
                162 + (index % 13) as i32 * 23,
                24,
                21,
            ));
        }
        for ([prev, label, next], (left, width)) in
            COLOUR_CONTROLS
                .into_iter()
                .zip([(388, 346), (388, 167), (564, 170)])
        {
            controls.extend([
                control(&row_button, prev, left, ACTION_ROW, 28, 24),
                control(&stats, label, left + 31, ACTION_ROW, width - 62, 24),
                control(&row_button, next, left + width - 28, ACTION_ROW, 28, 24),
            ]);
        }
        controls.extend([
            control(&stats, CLEAR_PANEL, 128, 278, 544, 110),
            control(&stats, CLEAR_PROMPT, 140, 291, 520, 42),
            control(&row_button, YES, 253, 341, 140, 33),
            control(&row_button, NO, 407, 341, 140, 33),
        ]);
        let flat = |control: &mut Control| {
            for frame in [&mut control.border, &mut control.hilight]
                .into_iter()
                .flatten()
            {
                // Keep the skin's colors, including focus, with a uniform fill.
                frame.corner.clear();
                frame.edge.clear();
                frame.fill = "sandbox-flat-row".into();
            }
        };
        for panel in &mut controls {
            if matches!(panel.tag.as_str(), GLOW | PREVIEW) {
                continue;
            }
            if let Some(row) = panel.proto.as_deref_mut() {
                flat(row);
                if matches!(panel.tag.as_str(), FEAT | ADDED) {
                    row.extent.height = 17;
                    row.own.text_size = Some(0.72);
                }
            } else {
                flat(panel);
            }
        }
        if let Some(row) = controls[1].proto.as_deref_mut() {
            row.own.text_size = Some(0.86);
        }
        // The art behind the preview has no focus or border.
        controls[4].border = None;
        gui.border = None;
        gui.controls = controls;
    }
}
