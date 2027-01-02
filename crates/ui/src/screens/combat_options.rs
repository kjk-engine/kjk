//! The Combat Mode options page (PR 5.3), a list on the feedback page's
//! layout opened from the gameplay page in its unused level-up box's place.
//!
//! The page has these rows:
//!
//! - **Combat Mode.** The player chooses Jedi Academy, Advanced, the
//!   built-in Classic KOTOR mode, or a switchable `[sim]` mode of a mod in
//!   the active profile. Jedi Academy and Advanced are greyed when Jedi
//!   Academy's files are not mounted, and the first other mode is then the
//!   default. While a session runs, Jedi Academy and Advanced keep the
//!   session's saber rules, so only the session's own choice of the two is
//!   offered beside the other modes.
//! - **Controls Preset.** Classic KOTOR (the default) or Modern WASD and
//!   right mouse button.
//! - **Click-to-Move.** On by default.
//! - **Each mod's options.** A mod that declares `[settings.<key>]` tables
//!   in its `mod.toml` (`record::ModManifest::settings`) gets a heading and
//!   one row for each option.
//!
//! Every row is a setting in the player's settings. A mod option is stored
//! as `modset.<mod_id>.<key>`.

use fmt_odyssey::gui::Control;

use crate::input::Key;
use crate::intent::{GuiSound, Intent};
use crate::paint::{ControlState, ListView, Look, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::screens::options::{SABER_RULES_KEY, set_or};
use crate::strings;
use crate::vm::{ModSettingKind, ViewModel};

/// The page's name.
pub const NAME: &str = "options_combat";
/// The setting that holds the chosen combat mode: `ja`, `advanced` or a
/// mod's id.
pub const COMBAT_MODE_KEY: &str = "game.combat_mode";
/// The setting that holds the controls preset (`CONTROLS_PRESETS`).
pub const CONTROLS_PRESET_KEY: &str = "game.controls_preset";
/// The setting that turns click-to-move on and off.
pub const CLICK_TO_MOVE_KEY: &str = "game.click_to_move";
/// The setting that makes a click on empty ground clear the selected target.
pub const CLEAR_TARGET_ON_GROUND_KEY: &str = "game.clear_target_on_ground";
/// The setting that keeps the hovered object while the cursor stays on it.
pub const HOVER_HOLD_KEY: &str = "game.hover_hold";
/// The combat mode value for Jedi Academy's rules.
pub const MODE_JA: &str = "ja";
/// The combat mode value for the Advanced rules.
pub const MODE_ADVANCED: &str = "advanced";
/// The settings prefix of a mod's own options (`modset.<mod_id>.<key>`).
pub const MOD_SETTING_PREFIX: &str = "modset.";

/// The controls presets: KOTOR's own layout (the default), where A and D turn
/// the camera and Z and C strafe, and a modern layout where W/A/S/D move and
/// strafe and the right mouse button turns the camera.
pub const CONTROLS_PRESETS: [(&str, &str); 2] = [
    ("classic", strings::CONTROLS_CLASSIC),
    ("modern", strings::CONTROLS_MODERN),
];

/// A combat mode the player can choose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CombatChoice {
    /// Jedi Academy's own rules.
    JediAcademy,
    /// The Advanced rules.
    Advanced,
    /// A switchable `[sim]` mode, by its mod's id.
    Mod(String),
}

impl CombatChoice {
    /// The value the setting holds for this choice.
    pub fn value(&self) -> &str {
        match self {
            CombatChoice::JediAcademy => MODE_JA,
            CombatChoice::Advanced => MODE_ADVANCED,
            CombatChoice::Mod(mod_id) => mod_id,
        }
    }

    /// The choice a setting value names. Any value other than `ja` and
    /// `advanced` names a mod.
    pub fn parse(value: &str) -> Option<CombatChoice> {
        match value.trim() {
            "" => None,
            MODE_JA => Some(CombatChoice::JediAcademy),
            MODE_ADVANCED => Some(CombatChoice::Advanced),
            mod_id => crate::bus::normalize_mod_id(mod_id).map(CombatChoice::Mod),
        }
    }

    /// The saber rules a Jedi Academy or Advanced choice plays by.
    pub fn saber_rules(&self) -> Option<&'static str> {
        match self {
            CombatChoice::JediAcademy => Some(MODE_JA),
            CombatChoice::Advanced => Some(MODE_ADVANCED),
            CombatChoice::Mod(_) => None,
        }
    }
}

/// Every combat mode the page lists, with its words and whether the player
/// may choose it now. Jedi Academy and Advanced come first, then each mod
/// mode in load order.
pub fn combat_choices(vm: &ViewModel) -> Vec<(CombatChoice, String, bool)> {
    let ja = !vm.combat.ja_missing;
    let session = vm.session_rules.as_deref();
    let rules_allowed = |rules: &str| ja && session.is_none_or(|kept| kept == rules);
    let mut choices = Vec::new();
    if !vm.combat.action_combat_missing {
        choices.push((
            CombatChoice::JediAcademy,
            strings::SABER_RULES_JA.to_string(),
            rules_allowed(MODE_JA),
        ));
        choices.push((
            CombatChoice::Advanced,
            strings::SABER_RULES_ADVANCED.to_string(),
            rules_allowed(MODE_ADVANCED),
        ));
    }
    choices.extend((vm.combat.modes.iter()).map(|mode| {
        (
            CombatChoice::Mod(mode.mod_id.clone()),
            mode.title.clone(),
            true,
        )
    }));
    choices
}

/// The combat mode in force. A setting that names a mode the page cannot
/// offer now falls back to the default. The default is the saber rules'
/// choice of Jedi Academy or Advanced. When Jedi Academy is not mounted, it
/// is the first mod mode instead.
pub fn combat_choice(vm: &ViewModel) -> CombatChoice {
    let choices = combat_choices(vm);
    let allowed = |wanted: &CombatChoice| {
        (choices.iter()).any(|(choice, _, enabled)| choice == wanted && *enabled)
    };
    let set = vm
        .settings
        .get(COMBAT_MODE_KEY)
        .and_then(|value| CombatChoice::parse(value));
    if let Some(set) = set.filter(|set| allowed(set)) {
        return set;
    }
    let rules =
        (vm.session_rules.as_deref()).or(vm.settings.get(SABER_RULES_KEY).map(String::as_str));
    let rules = if rules == Some(MODE_ADVANCED) {
        CombatChoice::Advanced
    } else {
        CombatChoice::JediAcademy
    };
    if allowed(&rules) {
        return rules;
    }
    (choices.into_iter())
        .find(|(_, _, enabled)| *enabled)
        .map_or(CombatChoice::JediAcademy, |(choice, _, _)| choice)
}

/// The settings a step of the Combat Mode row to `choice` writes. A Jedi
/// Academy or Advanced choice also sets the saber rules while no session
/// keeps them.
pub fn combat_choice_settings(vm: &ViewModel, choice: &CombatChoice) -> Vec<(String, String)> {
    let mut out = vec![(COMBAT_MODE_KEY.to_string(), choice.value().to_string())];
    if let Some(rules) = choice.saber_rules()
        && vm.session_rules.is_none()
    {
        out.push((SABER_RULES_KEY.to_string(), rules.to_string()));
    }
    out
}

/// The value of a two-choice setting, or its first choice while it holds
/// none of them.
fn picked(vm: &ViewModel, key: &str, choices: &[(&'static str, &str)]) -> &'static str {
    let value = vm.settings.get(key).map(String::as_str);
    (choices.iter())
        .find(|(choice, _)| Some(*choice) == value)
        .unwrap_or(&choices[0])
        .0
}

/// The controls preset in force: `modern` (the default) or `classic`.
pub fn controls_preset(vm: &ViewModel) -> &'static str {
    picked(vm, CONTROLS_PRESET_KEY, &CONTROLS_PRESETS)
}

/// Whether click-to-move is on. Off by default (original KOTOR has no
/// click-to-move on empty ground).
pub fn click_to_move(vm: &ViewModel) -> bool {
    set_or(vm, CLICK_TO_MOVE_KEY, false)
}

/// Whether a click on empty ground clears the selected target. Off by
/// default, because the original game keeps the target.
pub fn clear_target_on_ground(vm: &ViewModel) -> bool {
    set_or(vm, CLEAR_TARGET_ON_GROUND_KEY, false)
}

/// Whether the hovered object stays hovered while the cursor is still on
/// it. Off by default, because the original game has no such rule.
pub fn hover_hold(vm: &ViewModel) -> bool {
    set_or(vm, HOVER_HOLD_KEY, false)
}

/// The settings key of a mod's own option.
pub fn mod_setting_key(mod_id: &str, key: &str) -> String {
    format!("{MOD_SETTING_PREFIX}{}.{key}", mod_id.to_ascii_lowercase())
}

/// What one row of the page is and does.
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// The Combat Mode row.
    Combat,
    /// A setting stepped through its values, each with its words.
    Step {
        key: String,
        values: Vec<(String, String)>,
        default: String,
    },
    /// A whole-number setting stepped by `step`, clamped to `[min, max]`.
    Int {
        key: String,
        min: i64,
        max: i64,
        step: i64,
        default: i64,
    },
    /// A decimal setting stepped by `step`.
    Float {
        key: String,
        step: f32,
        default: f32,
    },
    /// A text setting shown read-only in the list.
    Text { key: String, default: String },
    /// A check box.
    Check { key: String, default: bool },
    /// A mod's heading, which does nothing.
    Heading,
}

#[derive(Debug, Clone, PartialEq)]
struct Line {
    name: String,
    help: String,
    kind: Kind,
}

fn listed(choices: &[(&str, &str)]) -> Vec<(String, String)> {
    (choices.iter())
        .map(|(value, words)| (value.to_string(), words.to_string()))
        .collect()
}

/// The page's rows as `vm` has them now.
fn lines(vm: &ViewModel) -> Vec<Line> {
    let mut lines = Vec::new();
    if !vm.combat.combat_mode_fixed {
        lines.push(Line {
            name: strings::COMBAT_MODE.into(),
            help: strings::COMBAT_MODE_HELP.into(),
            kind: Kind::Combat,
        });
    }
    lines.extend([
        Line {
            name: strings::CONTROLS_PRESET.into(),
            help: strings::CONTROLS_PRESET_HELP.into(),
            kind: Kind::Step {
                key: CONTROLS_PRESET_KEY.into(),
                values: listed(&CONTROLS_PRESETS),
                default: CONTROLS_PRESETS[0].0.into(),
            },
        },
        Line {
            name: strings::CLICK_TO_MOVE.into(),
            help: strings::CLICK_TO_MOVE_HELP.into(),
            kind: Kind::Check {
                key: CLICK_TO_MOVE_KEY.into(),
                default: false,
            },
        },
        Line {
            name: strings::CLEAR_TARGET_ON_GROUND.into(),
            help: strings::CLEAR_TARGET_ON_GROUND_HELP.into(),
            kind: Kind::Check {
                key: CLEAR_TARGET_ON_GROUND_KEY.into(),
                default: false,
            },
        },
        Line {
            name: strings::HOVER_HOLD.into(),
            help: strings::HOVER_HOLD_HELP.into(),
            kind: Kind::Check {
                key: HOVER_HOLD_KEY.into(),
                default: false,
            },
        },
    ]);
    for group in &vm.combat.mod_settings {
        lines.push(Line {
            name: group.title.clone(),
            help: String::new(),
            kind: Kind::Heading,
        });
        for setting in &group.settings {
            let key = mod_setting_key(&group.mod_id, &setting.key);
            let kind = match &setting.kind {
                ModSettingKind::Bool { default } => Kind::Check {
                    key,
                    default: *default,
                },
                ModSettingKind::Enum { values, default } => Kind::Step {
                    key,
                    values: values.clone(),
                    default: default.clone(),
                },
                ModSettingKind::Int {
                    min,
                    max,
                    step,
                    default,
                } => Kind::Int {
                    key,
                    min: *min,
                    max: *max,
                    step: (*step).max(1),
                    default: *default,
                },
                ModSettingKind::Float { default, step } => Kind::Float {
                    key,
                    step: if step.is_finite() && *step > 0.0 {
                        *step
                    } else {
                        0.25
                    },
                    default: if default.is_finite() { *default } else { 0.0 },
                },
                ModSettingKind::Text { default } => Kind::Text {
                    key,
                    default: default.clone(),
                },
            };
            lines.push(Line {
                name: setting.title.clone(),
                help: setting.help.clone(),
                kind,
            });
        }
    }
    lines
}

/// Where a stepped row's value is among its values (its default's place
/// while the setting holds none of them).
fn step_at(vm: &ViewModel, key: &str, values: &[(String, String)], default: &str) -> usize {
    let at = |wanted: &str| values.iter().position(|(value, _)| value == wanted);
    (vm.settings.get(key).and_then(|value| at(value)))
        .or_else(|| at(default))
        .unwrap_or(0)
}

/// The current integer value of a mod int setting, clamped to `[min, max]`.
fn int_value(vm: &ViewModel, key: &str, min: i64, max: i64, default: i64) -> i64 {
    vm.settings
        .get(key)
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(default)
        .clamp(min, max)
}

/// The current finite float value of a mod float setting.
fn float_value(vm: &ViewModel, key: &str, default: f32) -> f32 {
    vm.settings
        .get(key)
        .and_then(|value| value.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or(default)
}

/// The Combat Mode options page.
#[derive(Default)]
pub struct CombatOptions {
    focus: Option<String>,
    /// The row last pointed at, whose help the description box shows.
    row: usize,
    /// The part of that row the pointer was last on (`paint::ROW_MINUS`).
    part: usize,
}

const LIST: &str = "LB_OPTIONS";

impl CombatOptions {
    /// What activating row `index` writes, stepping `back` or on. A greyed
    /// choice is passed over. Returns whether the row did something.
    fn act(&self, index: usize, back: bool, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let Some(line) = lines(vm).into_iter().nth(index) else {
            return false;
        };
        let settings = match line.kind {
            Kind::Combat => {
                let choices = combat_choices(vm);
                let now = combat_choice(vm);
                let at = (choices.iter())
                    .position(|(choice, _, _)| *choice == now)
                    .unwrap_or(0);
                let count = choices.len();
                let by = if back { count - 1 } else { 1 };
                let Some(next) = (1..count)
                    .map(|steps| (at + steps * by) % count)
                    .find(|next| choices[*next].2)
                else {
                    return false;
                };
                combat_choice_settings(vm, &choices[next].0)
            }
            Kind::Step {
                key,
                values,
                default,
            } => {
                let count = values.len();
                if count < 2 {
                    return false;
                }
                let at = step_at(vm, &key, &values, &default);
                let next = if back {
                    (at + count - 1) % count
                } else {
                    (at + 1) % count
                };
                vec![(key, values[next].0.clone())]
            }
            Kind::Int {
                key,
                min,
                max,
                step,
                default,
            } => {
                let now = int_value(vm, &key, min, max, default);
                let next = if back {
                    now.saturating_sub(step)
                } else {
                    now.saturating_add(step)
                }
                .clamp(min, max);
                if next == now {
                    return false;
                }
                vec![(key, next.to_string())]
            }
            Kind::Float { key, step, default } => {
                let now = float_value(vm, &key, default);
                let next = if back { now - step } else { now + step };
                if !next.is_finite() {
                    return false;
                }
                let rounded = (next * 100.0).round() / 100.0;
                vec![(key, format!("{rounded:.2}"))]
            }
            Kind::Check { key, default } if !back => {
                let now = set_or(vm, &key, default);
                vec![(key, (!now).to_string())]
            }
            Kind::Check { .. } | Kind::Text { .. } | Kind::Heading => return false,
        };
        out.push(Intent::Sound(GuiSound::Clicked));
        out.extend((settings.into_iter()).map(|(key, value)| Intent::Setting(key, value)));
        true
    }
}

/// The page's rows as the list shows them.
fn list_rows(vm: &ViewModel) -> ListView {
    let row = |line: &Line| match &line.kind {
        Kind::Combat => {
            let now = combat_choice(vm);
            let words = (combat_choices(vm).into_iter())
                .find(|(choice, _, _)| *choice == now)
                .map_or(String::new(), |(_, words, _)| words);
            let alone = combat_choices(vm).iter().filter(|(_, _, on)| *on).count() < 2;
            Row {
                text: strings::option(&line.name, &words),
                look: Look {
                    unmarked: true,
                    greyed: alone,
                    ..Look::default()
                },
                arrows: true,
                ..Row::default()
            }
        }
        Kind::Step {
            key,
            values,
            default,
        } => Row {
            text: strings::option(&line.name, &values[step_at(vm, key, values, default)].1),
            look: Look {
                unmarked: true,
                ..Look::default()
            },
            arrows: true,
            ..Row::default()
        },
        Kind::Int {
            key,
            min,
            max,
            default,
            ..
        } => Row {
            text: strings::option(
                &line.name,
                &int_value(vm, key, *min, *max, *default).to_string(),
            ),
            look: Look {
                unmarked: true,
                ..Look::default()
            },
            arrows: true,
            ..Row::default()
        },
        Kind::Float { key, default, .. } => Row {
            text: strings::option(
                &line.name,
                &format!("{:.2}", float_value(vm, key, *default)),
            ),
            look: Look {
                unmarked: true,
                ..Look::default()
            },
            arrows: true,
            ..Row::default()
        },
        Kind::Text { key, default } => {
            let value = vm.settings.get(key).unwrap_or(default);
            Row {
                text: strings::option(&line.name, value),
                look: Look {
                    unmarked: true,
                    greyed: true,
                    ..Look::default()
                },
                ..Row::default()
            }
        }
        Kind::Check { key, default } => Row {
            text: strings::bytes(&line.name),
            checked: set_or(vm, key, *default),
            ..Row::default()
        },
        Kind::Heading => Row {
            text: strings::bytes(&line.name),
            section: true,
            ..Row::default()
        },
    };
    ListView {
        rows: lines(vm).iter().map(row).collect(),
        ..ListView::default()
    }
}

impl Screen for CombatOptions {
    fn still(&self) -> bool {
        true
    }

    fn accept(&self) -> Option<&str> {
        Some("BTN_BACK")
    }

    fn id(&self) -> ScreenId {
        ScreenId(NAME)
    }

    fn layout(&self) -> &str {
        "optfeedback"
    }

    fn focused(&mut self, tag: &str, _vm: &ViewModel) {
        self.focus = Some(tag.to_string());
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LB_DESC" => ControlState {
                text: Some(strings::bytes(
                    &(lines(vm).get(self.row)).map_or(String::new(), |line| line.help.clone()),
                )),
                ..ControlState::default()
            },
            "LBL_TITLE" => ControlState {
                text: Some(strings::bytes(strings::COMBAT_OPTIONS)),
                ..ControlState::default()
            },
            LIST => ControlState {
                list: Some(list_rows(vm)),
                ..ControlState::default()
            },
            "BTN_DEFAULT" => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _vm: &ViewModel, out: &mut Vec<Intent>) {
        if tag == "BTN_BACK" {
            out.push(Intent::Close);
        }
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        if list == LIST {
            let back = self.part == crate::paint::ROW_MINUS;
            self.act(index, back, vm, out);
        }
    }

    fn select_cell(&mut self, list: &str, _index: usize, part: usize, _vm: &ViewModel) {
        if list == LIST {
            self.part = part;
        }
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if list == LIST {
            ListMode::Instant
        } else {
            ListMode::Select
        }
    }

    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let back = match key {
            Key::Left => true,
            Key::Right => false,
            _ => return false,
        };
        self.focus.as_deref() == Some(LIST) && self.act(self.row, back, vm, out)
    }

    fn scrolls(&self) -> Option<&str> {
        Some("LB_DESC")
    }

    fn select(&mut self, list: &str, index: usize, _vm: &ViewModel) {
        if list == LIST {
            self.row = index;
        }
    }

    fn fit_read(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn crate::draw::Textures,
        _: crate::skin::Source,
    ) {
        crate::screens::options::fit_rows(gui, textures, LIST);
    }

    fn first_focus(&self) -> Option<&str> {
        Some(LIST)
    }
}
