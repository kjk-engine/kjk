//! The Combat Mode options page (PR 5.3), a list on the feedback page's
//! layout opened from the gameplay page in its unused level-up box's place.
//!
//! The page has these rows:
//!
//! - **Combat Mode.** The player chooses Jedi Academy, Advanced, or one of
//!   the switchable `[sim]` modes of the active profile, such as a mod's
//!   Classic KOTOR mode. Jedi Academy and Advanced are greyed when Jedi
//!   Academy's files are not mounted, and the first mod mode is then the
//!   default. While a session runs, Jedi Academy and Advanced keep the
//!   session's saber rules, so only the session's own choice of the two is
//!   offered beside the mod modes.
//! - **Controls Preset.** Classic KOTOR (the default) or Modern WASD and
//!   right mouse button.
//! - **Click-to-Move.** On by default.
//! - **Co-op Unpause Mode.** Caller or Host (the default) or Ready Vote.
//! - **Each mod's options.** A mod that declares `[settings.<key>]` tables
//!   in its `mod.toml` gets a heading and one row for each option
//!   (`parse_mod_settings`). The page reads them from the view model, so it
//!   works whether or not the manifest reader knows `[settings]`.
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
use crate::vm::{ModSettingKind, ModSettingView, ViewModel};

/// The page's name.
pub const NAME: &str = "options_combat";
/// The setting that holds the chosen combat mode: `ja`, `advanced` or a
/// mod's id.
pub const COMBAT_MODE_KEY: &str = "game.combat_mode";
/// The setting that holds the controls preset (`CONTROLS_PRESETS`).
pub const CONTROLS_PRESET_KEY: &str = "game.controls_preset";
/// The setting that turns click-to-move on and off.
pub const CLICK_TO_MOVE_KEY: &str = "game.click_to_move";
/// The setting that holds how co-op players unpause (`COOP_UNPAUSE`).
pub const COOP_UNPAUSE_KEY: &str = "game.coop_unpause";
/// The combat mode value for Jedi Academy's rules.
pub const MODE_JA: &str = "ja";
/// The combat mode value for the Advanced rules.
pub const MODE_ADVANCED: &str = "advanced";
/// The settings prefix of a mod's own options (`modset.<mod_id>.<key>`).
pub const MOD_SETTING_PREFIX: &str = "modset.";

/// The controls presets: KOTOR's own layout, where A and D turn the camera,
/// and a modern layout, where A and D strafe and the right mouse button
/// turns the camera. The first is the default.
pub const CONTROLS_PRESETS: [(&str, &str); 2] = [
    ("classic", strings::CONTROLS_CLASSIC),
    ("modern", strings::CONTROLS_MODERN),
];

/// Who may unpause a co-op game: the player who paused it or the host
/// (the default), or every player by a ready vote.
pub const COOP_UNPAUSE: [(&str, &str); 2] = [
    ("caller_or_host", strings::UNPAUSE_CALLER_OR_HOST),
    ("ready_vote", strings::UNPAUSE_READY_VOTE),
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
    let mut choices = vec![
        (
            CombatChoice::JediAcademy,
            strings::SABER_RULES_JA.to_string(),
            rules_allowed(MODE_JA),
        ),
        (
            CombatChoice::Advanced,
            strings::SABER_RULES_ADVANCED.to_string(),
            rules_allowed(MODE_ADVANCED),
        ),
    ];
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

/// The controls preset in force: `classic` (the default) or `modern`.
pub fn controls_preset(vm: &ViewModel) -> &'static str {
    picked(vm, CONTROLS_PRESET_KEY, &CONTROLS_PRESETS)
}

/// Whether click-to-move is on. It is on by default.
pub fn click_to_move(vm: &ViewModel) -> bool {
    set_or(vm, CLICK_TO_MOVE_KEY, true)
}

/// How co-op players unpause: `caller_or_host` (the default) or
/// `ready_vote`.
pub fn coop_unpause(vm: &ViewModel) -> &'static str {
    picked(vm, COOP_UNPAUSE_KEY, &COOP_UNPAUSE)
}

/// The settings key of a mod's own option.
pub fn mod_setting_key(mod_id: &str, key: &str) -> String {
    format!("{MOD_SETTING_PREFIX}{}.{key}", mod_id.to_ascii_lowercase())
}

/// The most options one mod may declare in `[settings]`.
pub const MAX_MOD_SETTINGS: usize = 32;

/// Reads the `[settings.<key>]` tables of a mod's `mod.toml` text. Each
/// table has a `type` of `bool`, `enum` or `int`, and may have a `title`
/// and a `help`.
///
/// - A `bool` option has a `default` of true or false. It is false when
///   left out.
/// - An `enum` option lists its `values`, each a text, or a table with a
///   `value` and a `title`. Its `default` is one of them, or the first.
/// - An `int` option has a `min`, a `max`, an optional `step` of at least 1
///   and an optional `default` between them.
///
/// A mod without a `[settings]` table has no options. A table that breaks
/// these rules is refused with a message that names it.
pub fn parse_mod_settings(text: &str) -> Result<Vec<ModSettingView>, String> {
    let document: toml_edit::DocumentMut =
        text.parse().map_err(|error| format!("mod.toml: {error}"))?;
    let Some(table) = document.get("settings") else {
        return Ok(Vec::new());
    };
    let table = table
        .as_table_like()
        .ok_or("mod.toml: `[settings]` is not a table")?;
    let mut out = Vec::new();
    for (key, item) in table.iter() {
        if out.len() == MAX_MOD_SETTINGS {
            return Err(format!(
                "mod.toml: `[settings]` has more than {MAX_MOD_SETTINGS} options"
            ));
        }
        out.push(parse_mod_setting(key, item)?);
    }
    Ok(out)
}

fn parse_mod_setting(key: &str, item: &toml_edit::Item) -> Result<ModSettingView, String> {
    let fail = |why: &str| format!("mod.toml: `[settings.{key}]` {why}");
    if !crate::bus::is_valid_mod_id(key) || key != key.to_ascii_lowercase() {
        return Err(fail(
            "has a name that is not lowercase letters, digits, `.`, `_` or `-`",
        ));
    }
    let table = item.as_table_like().ok_or_else(|| fail("is not a table"))?;
    let text = |name: &str| {
        table
            .get(name)
            .and_then(|item| item.as_str())
            .map(str::to_string)
    };
    let int = |name: &str| table.get(name).and_then(|item| item.as_integer());
    let kind = match text("type").as_deref() {
        Some("bool") => ModSettingKind::Bool {
            default: table
                .get("default")
                .and_then(|item| item.as_bool())
                .unwrap_or(false),
        },
        Some("enum") => {
            let list = table
                .get("values")
                .and_then(|item| item.as_array())
                .ok_or_else(|| fail("has `type = \"enum\"` but no `values` list"))?;
            let mut values = Vec::new();
            for value in list.iter() {
                let pair = match (value.as_str(), value.as_inline_table()) {
                    (Some(value), _) => (value.to_string(), value.to_string()),
                    (_, Some(entry)) => {
                        let value = (entry.get("value").and_then(|v| v.as_str()))
                            .ok_or_else(|| fail("has a value with no `value` text"))?;
                        let title = entry.get("title").and_then(|v| v.as_str()).unwrap_or(value);
                        (value.to_string(), title.to_string())
                    }
                    _ => return Err(fail("has a value that is neither text nor a table")),
                };
                values.push(pair);
            }
            let first = values
                .first()
                .map(|(value, _)| value.clone())
                .ok_or_else(|| fail("has an empty `values` list"))?;
            let default = text("default").unwrap_or(first);
            if !values.iter().any(|(value, _)| *value == default) {
                return Err(fail("has a `default` that is not one of its `values`"));
            }
            ModSettingKind::Enum { values, default }
        }
        Some("int") => {
            let (Some(min), Some(max)) = (int("min"), int("max")) else {
                return Err(fail("has `type = \"int\"` but no `min` and `max`"));
            };
            let step = int("step").unwrap_or(1);
            if min > max || step < 1 {
                return Err(fail("needs `min` at most `max` and a `step` of at least 1"));
            }
            let default = int("default").unwrap_or(min);
            if !(min..=max).contains(&default) {
                return Err(fail("has a `default` outside `min` and `max`"));
            }
            ModSettingKind::Int {
                min,
                max,
                step,
                default,
            }
        }
        _ => return Err(fail("needs a `type` of \"bool\", \"enum\" or \"int\"")),
    };
    Ok(ModSettingView {
        key: key.to_string(),
        title: text("title").unwrap_or_else(|| key.to_string()),
        help: text("help").unwrap_or_else(String::new),
        kind,
    })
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
    let mut lines = vec![
        Line {
            name: strings::COMBAT_MODE.into(),
            help: strings::COMBAT_MODE_HELP.into(),
            kind: Kind::Combat,
        },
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
                default: true,
            },
        },
        Line {
            name: strings::COOP_UNPAUSE.into(),
            help: strings::COOP_UNPAUSE_HELP.into(),
            kind: Kind::Step {
                key: COOP_UNPAUSE_KEY.into(),
                values: listed(&COOP_UNPAUSE),
                default: COOP_UNPAUSE[0].0.into(),
            },
        },
    ];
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
                } => Kind::Step {
                    key,
                    values: (*min..=*max)
                        .step_by(*step as usize)
                        .map(|n| (n.to_string(), n.to_string()))
                        .collect(),
                    default: default.to_string(),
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
            Kind::Check { key, default } if !back => {
                let now = set_or(vm, &key, default);
                vec![(key, (!now).to_string())]
            }
            Kind::Check { .. } | Kind::Heading => return false,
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
