//! Sandbox NPC roster, using KJK's native controls and character preview.

use fmt_odyssey::gui::{Control, Gui};

use crate::intent::Intent;
use crate::paint::{ControlState, Row};
use crate::screen::{Screen, ScreenId};
use crate::screens::tab::{enabled, hidden, text};
use crate::strings::sandbox as words;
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
    /// One-handed weapons carry their melee or ranged pairing group.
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

#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    pub template: String,
    pub loadout: String,
    pub combat_key: String,
    pub level: u8,
    pub health: u16,
    pub force: u16,
    pub feats: Vec<u16>,
    pub name: String,
    pub weapons: String,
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

/// The NPC picker selections retained during a Sandbox session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    variant: Option<String>,
    appearance: Option<String>,
    hostile: bool,
    customize: bool,
    hp: u16,
    fp: u16,
    feats: Vec<u16>,
    powers: Vec<u16>,
    power_mode: bool,
    hostility: u8,
    feat_choice: usize,
    feat_remove: usize,
    weapons: [Option<String>; 2],
    colours: [usize; 2],
    dual: bool,
}

/// The live NPC picker. Only the open view uses catalogue indices.
pub struct Menu {
    revision: u64,
    templates: Vec<String>,
    weapon_templates: Vec<String>,
    previous: Option<Preferences>,
    restore_selection: bool,
    dirty: bool,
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
    focus_next: Option<&'static str>,
}

fn letter_for(tag: &str) -> Option<&'static str> {
    let tag = tag.strip_prefix("BTN_LETTER_")?;
    let column = match tag.as_bytes().first()? {
        b'A' => 0,
        b'N' => 13,
        _ => return None,
    };
    let row = tag
        .get(1..)?
        .parse::<usize>()
        .ok()
        .filter(|row| *row < 13)?;
    ALPHABET.get(column + row..column + row + 1)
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
            revision: vm.sandbox_catalogue_revision,
            templates: vm
                .sandbox_npcs
                .iter()
                .map(|npc| npc.template.clone())
                .collect(),
            weapon_templates: vm
                .sandbox_weapons
                .iter()
                .map(|weapon| weapon.template.clone())
                .collect(),
            previous: None,
            restore_selection: false,
            dirty: true,
            group: 0,
            variant: 0,
            appearance: 0,
            groups: groups.into_iter().map(|(_, group)| group).collect(),
            letters,
            hostile: true,
            ai: vm.sandbox_settings.unwrap_or((true, true)).0,
            target: vm.sandbox_settings.unwrap_or((true, true)).1,
            recalled: false,
            customize: false,
            hp: 0,
            fp: u16::MAX,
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
            focus_next: None,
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
        let default = if !self.dual {
            words::CREATURE_DEFAULT
        } else {
            words::NONE
        };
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
    super::sandbox::selection(rows, Some(selected), false)
}

fn ability_row(choice: &AbilityChoice) -> Row {
    Row {
        text: crate::strings::bytes(&choice.name),
        icon: choice.icon.clone(),
        ..Row::default()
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
        "kjk:sandbox_spawn"
    }
    fn remembered_scroll(&self) -> Option<&'static str> {
        Some(NPC)
    }

    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        if self.revision != vm.sandbox_catalogue_revision
            || self.templates.len() != vm.sandbox_npcs.len()
            || self.weapon_templates.len() != vm.sandbox_weapons.len()
        {
            let fresh = Self::new(vm);
            self.revision = fresh.revision;
            self.groups = fresh.groups;
            self.letters = fresh.letters;
            self.templates = fresh.templates;
            self.weapon_templates = fresh.weapon_templates;
            self.restore_selection = true;
        }
        if !self.restore_selection || vm.sandbox_catalogue_loading {
            return;
        }
        self.restore_selection = false;
        let Some(saved) = &self.previous else { return };
        let matches = |i: &usize, key: &Option<String>| self.templates.get(*i) == key.as_ref();
        if let Some((group, variant)) = self.groups.iter().enumerate().find_map(|(g, group)| {
            group
                .variants
                .iter()
                .position(|i| matches(i, &saved.variant))
                .map(|v| (g, v))
        }) {
            self.group = group;
            self.variant = variant;
            self.appearance = self.groups[group]
                .appearances
                .iter()
                .position(|i| matches(i, &saved.appearance))
                .unwrap_or(0);
        } else {
            self.group = 0;
            self.variant = 0;
            self.appearance = 0;
        }
        self.weapons = std::array::from_fn(|hand| {
            let key = saved.weapons[hand].as_ref()?;
            self.weapon_templates
                .iter()
                .position(|template| template == key)
        });
    }

    fn focus_to(&mut self, _: &ViewModel) -> Option<String> {
        self.focus_next.take().map(str::to_string)
    }

    fn back(&mut self, out: &mut Vec<Intent>) {
        if self.confirm_clear {
            self.confirm_clear = false;
            self.focus_next = Some(CLEAR);
        } else {
            out.push(Intent::Close);
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some(if self.confirm_clear { NO } else { NPC })
    }

    fn state(&self, c: &Control, vm: &ViewModel) -> ControlState {
        let tag = c.tag.as_str();
        if matches!(tag, CLEAR_PANEL | CLEAR_PROMPT | YES | NO) {
            return if self.confirm_clear {
                match tag {
                    CLEAR_PROMPT => text(words::CONFIRM_CLEAR),
                    YES => text(words::YES),
                    NO => text(words::NO),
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
                    .map_or(words::DEFAULT, |(_, name)| name.as_str()),
            };
            let mut state = text(label);
            state.disabled = self.confirm_clear;
            return state;
        }
        let ordinary = || {
            let npc = self.npc(vm);
            if let Some(letter) = letter_for(tag) {
                if self.customize {
                    return hidden();
                }
                return ControlState {
                    text: Some(crate::strings::bytes(letter)),
                    ..enabled(self.letter_row(letter).is_some())
                };
            }
            // Shared actions and the roster are explicit. All editor controls
            // belong to Customize by default, including newly added ones.
            let visible = match tag {
                ROSTER_TAB | CUSTOM_TAB | COPY | AI | TARGET | CLEAR | "BTN_SB_GOD"
                | "BTN_SB_FLY" | "BTN_SB_MAP" => true,
                NPC | VARIANT | VAR_PREV | VAR_NEXT | APPEARANCE | LOOK_PREV | LOOK_NEXT
                | SPAWN | PREVIEW | GLOW | FACTION | LEVEL_HEALTH | FORCE_FEATS
                | "LBL_PLANETNAME" => !self.customize,
                _ => self.customize,
            };
            if !visible {
                return hidden();
            }
            match tag {
                "BTN_SB_GOD" => text(if vm.sandbox_god == Some(true) {
                    words::GOD_ON
                } else {
                    words::GOD_OFF
                }),
                "BTN_SB_FLY" => text(if vm.sandbox_noclip {
                    "Noclip: On"
                } else {
                    "Noclip: Off"
                }),
                "BTN_SB_MAP" => text(words::CHANGE_MAP),
                ROSTER_TAB | CUSTOM_TAB => ControlState {
                    selected: self.customize == (tag == CUSTOM_TAB),
                    ..text(if tag == CUSTOM_TAB {
                        words::CUSTOMIZE_NPCS
                    } else {
                        words::NPCS
                    })
                },
                "LBL_EDIT_HP" => text(words::hp(self.hp)),
                "LBL_EDIT_FP" => text(words::fp(self.fp)),
                CLEAR => text(words::CLEAR_ALL_NPCS),
                DELETE => text(words::DELETE_NPC),
                ABILITY_MODE => text(if self.power_mode {
                    words::FORCE_POWERS
                } else {
                    words::FEATS
                }),
                HOSTILITY => text(match self.hostility {
                    1 => words::HOSTILITY_FRIENDLY,
                    2 => words::HOSTILITY_HOSTILE,
                    _ => words::HOSTILITY_KEEP_CURRENT,
                }),
                "LBL_EDIT_FEAT" => text(if self.power_mode {
                    words::SELECT_FORCE_POWER
                } else {
                    words::SELECT_FEAT
                }),
                "LBL_EDIT_ADDED" => text(if self.power_mode {
                    words::CREATURE_FORCE_POWERS
                } else {
                    words::CREATURE_FEATS
                }),
                SINGLE | MODE => ControlState {
                    selected: self.dual == (tag == MODE),
                    ..text(if tag == MODE {
                        words::DUAL_WIELD
                    } else {
                        words::SINGLE_TWO_HANDS
                    })
                },
                "LBL_NPC_MAIN_HAND" if self.dual => text(words::MAIN_HAND),
                "LBL_NPC_OFF_HAND" if self.dual => text(words::OFF_HAND),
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
                                    text: crate::strings::bytes(&words::row(*row)),
                                    ..Row::default()
                                },
                                ability_row,
                            )
                    }),
                    self.feat_remove,
                ),
                ADD => text(if self.power_mode {
                    words::ADD_POWER
                } else {
                    words::ADD_FEAT
                }),
                REMOVE => text(if self.power_mode {
                    words::REMOVE_POWER
                } else {
                    words::REMOVE_FEAT
                }),
                WEAPON if !self.dual => self.weapon_row(vm, 0),
                "LB_NPC_MAIN_HAND" if self.dual => self.weapon_row(vm, 0),
                OFF if self.dual => self.weapon_row(vm, 1),
                NPC => super::sandbox::selection(
                    self.groups.iter().map(|group| Row {
                        text: crate::strings::bytes(&group.label),
                        ..Row::default()
                    }),
                    Some(self.group),
                    true,
                ),
                VARIANT => text(words::variant(
                    self.variant + 1,
                    self.group().map_or(0, |group| group.variants.len()),
                )),
                APPEARANCE => text(words::look(
                    self.appearance + 1,
                    self.group().map_or(0, |group| group.appearances.len()),
                )),
                VAR_PREV | VAR_NEXT if self.group().is_none_or(|g| g.variants.len() < 2) => {
                    hidden()
                }
                LOOK_PREV | LOOK_NEXT if self.group().is_none_or(|g| g.appearances.len() < 2) => {
                    hidden()
                }
                VAR_PREV | VAR_NEXT | LOOK_PREV | LOOK_NEXT => ControlState {
                    text: Some(crate::strings::bytes(
                        if matches!(tag, VAR_PREV | LOOK_PREV) {
                            "<"
                        } else {
                            ">"
                        },
                    )),
                    ..ControlState::default()
                },
                GLOW => ControlState {
                    fill: Some(
                        if self.hostile {
                            "preview-glow-red"
                        } else {
                            "preview-glow-blue"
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
                "LBL_PLANETNAME" => text(npc.map_or(
                    if vm.sandbox_catalogue_loading {
                        words::LOADING_NPC_CATALOGUE
                    } else if self.groups.is_empty() {
                        words::NO_NPC_TEMPLATES_AVAILABLE
                    } else {
                        words::NO_NPC_SELECTED
                    },
                    |npc| &npc.name,
                )),
                LEVEL_HEALTH => {
                    npc.map_or_else(hidden, |npc| text(words::health(npc.level, npc.health)))
                }
                FORCE_FEATS => {
                    npc.map_or_else(hidden, |npc| text(words::feats(npc.force, npc.feats.len())))
                }
                COPY => ControlState {
                    text: Some(crate::strings::bytes(words::COPY_TO_TOOL_BLASTER)),
                    ..enabled(self.customize || npc.is_some())
                },
                SPAWN => ControlState {
                    text: Some(crate::strings::bytes(words::SPAWN)),
                    ..enabled(npc.is_some())
                },
                FACTION => text(if self.hostile {
                    words::HOSTILE
                } else {
                    words::FRIENDLY
                }),
                AI | TARGET => {
                    let label = match (c.tag.as_str(), self.ai, self.target) {
                        (AI, true, _) => words::AI_ON,
                        (AI, false, _) => words::AI_OFF,
                        (_, _, true) => words::TARGET_PLAYER_ON,
                        (_, _, false) => words::TARGET_PLAYER_OFF,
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
        self.dirty = true;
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

    fn primary(&self, list: &str) -> Option<&'static str> {
        (list == NPC && !self.customize && !self.confirm_clear).then_some(SPAWN)
    }

    fn activates_primary(&self, list: &str) -> bool {
        self.primary(list).is_some()
    }

    fn tabs(&self) -> Vec<&'static str> {
        if self.confirm_clear {
            Vec::new()
        } else {
            vec![ROSTER_TAB, CUSTOM_TAB]
        }
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, _: &mut Vec<Intent>) {
        self.select(list, index, vm);
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        self.dirty = true;
        if self.confirm_clear {
            if tag == YES {
                out.push(Intent::SandboxClearNpcs);
            }
            if matches!(tag, YES | NO) {
                self.confirm_clear = false;
                self.focus_next = Some(CLEAR);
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
        if let Some(letter) = letter_for(tag) {
            if let Some(first) = self.letter_row(letter) {
                self.select(NPC, first, vm);
                out.push(Intent::ScrollTo(NPC, first));
            }
            return;
        }
        match tag {
            "BTN_SB_GOD" => out.push(Intent::SandboxToggleGod),
            "BTN_SB_FLY" => out.push(Intent::SandboxToggleFlight),
            "BTN_SB_MAP" => {
                if let Some(game) = vm.sandbox_game {
                    out.push(Intent::OpenFor("sandbox_travel", game.key().into()));
                }
            }
            ROSTER_TAB => self.customize = false,
            CUSTOM_TAB => self.customize = true,
            HP_DOWN => self.hp = self.hp.saturating_sub(10),
            HP_UP => self.hp = self.hp.saturating_add(10),
            FP_DOWN => {
                self.fp = if self.fp == 0 {
                    u16::MAX
                } else {
                    self.fp.saturating_sub(10).min(1000)
                }
            }
            FP_UP => {
                self.fp = if self.fp == u16::MAX {
                    0
                } else {
                    self.fp.saturating_add(10)
                }
            }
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
            CLEAR => {
                self.confirm_clear = true;
                self.focus_next = Some(NO);
            }
            SINGLE | MODE if self.dual != (tag == MODE) => {
                self.dual = tag == MODE;
                self.weapons[1] = None;
                self.colours[1] = 0;
                if self.dual
                    && self.weapons[0].is_some_and(|index| {
                        vm.sandbox_weapons
                            .get(index)
                            .is_none_or(|weapon| weapon.dual.is_none())
                    })
                {
                    self.weapons[0] = None;
                    self.colours[0] = 0;
                }
            }
            DELETE if self.customize => out.push(Intent::SandboxDelete),
            COPY if self.customize => {
                let selected = |hand| {
                    let template = self.template(vm, hand);
                    (!template.is_empty()).then(|| template.to_string())
                };
                out.push(Intent::SandboxCustomize(crate::sandbox::Customization {
                    hp: self.hp,
                    fp: self.fp,
                    feats: self.feats.clone(),
                    powers: self.powers.clone(),
                    main: selected(0),
                    off: self.dual.then(|| selected(1)).flatten(),
                    dual: self.dual,
                    hostility: match self.hostility {
                        1 => crate::sandbox::Hostility::Friendly,
                        2 => crate::sandbox::Hostility::Hostile,
                        _ => crate::sandbox::Hostility::Keep,
                    },
                }));
            }
            SPAWN | COPY => {
                if let Some(npc) = self.npc(vm) {
                    let appearance = self
                        .appearance(vm)
                        .filter(|look| look.template != npc.template && npc.portrait.is_some())
                        .map(|look| look.template.clone());
                    out.push(Intent::SandboxSpawn {
                        copy_to_tool: tag == COPY,
                        template: npc.template.clone(),
                        appearance,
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
        let Some(saved) = visit.sandbox_picker.as_ref() else {
            return;
        };
        self.previous = Some(saved.clone());
        self.restore_selection = true;
        self.dirty = false;
        self.hostile = saved.hostile;

        self.customize = saved.customize;
        self.hp = saved.hp;
        self.fp = saved.fp;
        self.feats = saved.feats.clone();
        self.powers = saved.powers.clone();
        self.power_mode = saved.power_mode;
        self.hostility = saved.hostility;
        self.feat_choice = saved.feat_choice;
        self.feat_remove = saved.feat_remove;
        self.colours = saved.colours;
        self.dual = saved.dual;
    }

    fn advance(&mut self, _: f32, out: &mut Vec<Intent>) {
        if self.restore_selection || !std::mem::take(&mut self.dirty) {
            return;
        }
        let template = |index: Option<&usize>| index.and_then(|i| self.templates.get(*i)).cloned();
        let saved = Preferences {
            variant: template(self.group().and_then(|g| g.variants.get(self.variant))),
            appearance: template(
                self.group()
                    .and_then(|g| g.appearances.get(self.appearance)),
            ),
            hostile: self.hostile,
            customize: self.customize,
            hp: self.hp,
            fp: self.fp,
            feats: self.feats.clone(),
            powers: self.powers.clone(),
            power_mode: self.power_mode,
            hostility: self.hostility,
            feat_choice: self.feat_choice,
            feat_remove: self.feat_remove,
            weapons: self
                .weapons
                .map(|slot| slot.and_then(|i| self.weapon_templates.get(i).cloned())),
            colours: self.colours,
            dual: self.dual,
        };
        if self.previous.as_ref() != Some(&saved) {
            self.previous = Some(saved.clone());
            out.push(Intent::RememberSandbox(saved));
        }
    }

    fn shape(&self, gui: &mut Gui) {
        for panel in &mut gui.controls {
            if panel.tag == GLOW {
                panel.border = None;
                continue;
            }
            if panel.tag == PREVIEW {
                continue;
            }
            panel.moveto = None;
            if let Some(row) = panel.proto.as_deref_mut() {
                row.extent.left = panel.extent.left + 5;
                row.extent.top = panel.extent.top + 10;
                row.extent.width = panel.extent.width - 25;
                if let Some(border) = row.border.as_mut() {
                    border.inner_offset = 4;
                }
                if matches!(panel.tag.as_str(), FEAT | ADDED) {
                    row.own.text_size = Some(0.72);
                } else if panel.tag == NPC {
                    row.own.text_size = Some(0.86);
                }
            }
        }
    }
}
