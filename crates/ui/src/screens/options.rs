//! The options pages (`optionsmain`, `optgameplay`, `optsound`,
//! `optsoundadv`, `optfeedback`), each a
//! table of what its controls do: a check box, slider or stepped button
//! bound to a setting, or a button that opens another page. A page can also be a
//! list of option rows (`Line`). The feedback page is such a list. The
//! graphics menu is a screen of its own (`screens::graphics`). The
//! controller's page is ours, on KOTOR 2's graphics page's layout, opened
//! from the gameplay page in its unused difficulty button's place. The
//! Interface page is ours too, a list on the feedback page's layout opened
//! by a button of its own on the main options page. The sabers' page is
//! ours as well, another list on the feedback page's layout, opened from
//! the gameplay page in its unused "reverse" box's place. Its rows are the
//! saber rules a session played here plays by (`docs/SABER-RULES.md`), the
//! duel options, the hilts KOTOR's lightsabers are drawn with, and co-op
//! conversation joining. The main page's unused auto-pause button is Debug:
//! the combat sandbox (only the main menu opens this page; play has its own,
//! `options_in_game`).

use fmt_odyssey::gui::Control;

use crate::draw::{
    CORNER_NOTICES, ENEMY_RETICLE, ENEMY_RETICLE_STYLE, IMAGE_ASPECT, INTERACT_RETICLE,
    INTERACT_RETICLE_STYLE, INTERACTION_STEPPING, LOCK_RETICLE_STYLE, MenuWidth, RETICLE_AWAY,
    RETICLE_BLASTER, RETICLE_BLASTER_ADS, RETICLE_FIRST_PERSON, RETICLE_FORCE, RETICLE_GRENADE,
    RETICLE_MELEE, SmallFonts, TARGET_TOP, TextScale, Textures,
};
use crate::feedback::{self, Choice};
use crate::input::Key;
use crate::intent::{GuiSound, Intent};
use crate::paint::{ControlState, ListView, Look, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::screens::key_mapping;
use crate::skin::Source;
use crate::strings;
use crate::vm::ViewModel;

/// What a control of a page does.
#[derive(Clone, Copy)]
enum Role {
    /// A check box: the setting is `true` or `false`.
    Toggle(&'static str),
    /// The same, labelled ours (KOTOR's label says another thing).
    ToggleAs(&'static str, &'static str),
    /// A check box stepped through its choices (value, label). Its label
    /// names the chosen one, and it is ticked unless that is the first.
    Stepped(&'static str, &'static [(&'static str, &'static str)]),
    /// A slider: the setting is 0 to 1.
    Slider(&'static str),
    /// A setting stepped through its choices (value, label): the button
    /// shows the chosen one's label and steps on.
    Cycle(&'static str, &'static [(&'static str, &'static str)]),
    /// A setting stepped through its choices (value, label) in order, low
    /// to high, with its default value: the button shows the chosen one's
    /// label (the default's when the setting is none of them). Pressed, it
    /// steps on, wrapping; Left and Right step it down and up, stopping at
    /// the ends.
    Dial(
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static str,
    ),
    Open(&'static str),
    /// The same, labelled ours.
    OpenAs(&'static str, &'static str),
    /// A label of the layout's, saying ours.
    Text(&'static str),
    /// A button labelled ours that starts the combat sandbox
    /// (`SessionIntent::Sandbox`).
    Sandbox(&'static str),
    /// The role given, drawn grayed and not usable while the setting
    /// named first is on (reading its default when unset).
    Unless(&'static str, bool, &'static Role),
    Hidden,
    Back,
    /// The page's settings to their defaults (the launcher knows them).
    Defaults,
    /// A list of option rows (`Line`), as KOTOR 2's Feedback page lists
    /// its check boxes. Activating a row turns its check box on or off,
    /// steps its choice on, or opens its page. The description box tells
    /// the row last pointed at.
    List(&'static [Line]),
}

/// One row of a page built as a list.
#[derive(Clone, Copy)]
struct Line {
    /// The row's words, from KOTOR 2's talk table or ours.
    name: Help,
    /// What the description box says while the row is pointed at.
    help: Help,
    kind: LineKind,
}

/// What a list's row is and does.
#[derive(Clone, Copy)]
enum LineKind {
    /// A check box. The setting `key` is `true` or `false`, and `default`
    /// while it holds neither. A row that is not `live` is an option kjk
    /// does not do yet. It is drawn greyed, shows `default`, and does not
    /// change.
    Check {
        key: &'static str,
        default: bool,
        live: bool,
    },
    /// A setting stepped through its values. The row shows the option's
    /// name and the chosen value ("Menu width: Up to 16:9"). Activating
    /// the row steps on and wraps. Left and Right step back and on while
    /// the row is the list's cursor row. A row with `Arrows::Shown` also
    /// has KOTOR 2's minus and plus arrows at its ends, and a click on one
    /// steps back or on.
    Step(&'static str, Values, Arrows),
    /// A row that opens another page (the Aim Assist Tuning page's Hip Fire
    /// and Aim Down Sights rows).
    Open(&'static str),
}

/// Whether a stepped row draws minus and plus arrows at its ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrows {
    None,
    Shown,
}

/// The values a stepped row goes through, in order.
#[derive(Clone, Copy)]
pub(crate) enum Values {
    /// Each value with its words. An unset setting shows the first.
    Named(&'static [(&'static str, &'static str)]),
    /// Each value with its words, and the setting value used when unset
    /// (with numeric/legacy normalization).
    Choice(&'static [(&'static str, &'static str)], &'static str),
    /// Percentages, each shown with a percent sign ("100%"). An unset
    /// setting shows the second field's value.
    Percents(&'static [&'static str], &'static str),
    /// Frame rates, each shown as "60 FPS", and 0 as Off. The row shows the
    /// setting's own rate as the game reads it (`frame_limit`), listed or
    /// not. A rate between two listed ones steps on to the higher and back
    /// to the lower.
    Rates(&'static [&'static str]),
    /// Gamma fraction `0.00`..`1.00` mapped to `50%`..`150%` in 5% steps (`0.50` -> `100%`).
    Gamma,
}

pub(crate) const GAMMA_VALUES: [&str; 21] = [
    "0.00", "0.05", "0.10", "0.15", "0.20", "0.25", "0.30", "0.35", "0.40", "0.45", "0.50", "0.55",
    "0.60", "0.65", "0.70", "0.75", "0.80", "0.85", "0.90", "0.95", "1.00",
];

fn choice_index(vm: &ViewModel, key: &str, choices: &[(&str, &str)], default: &str) -> usize {
    let find_val = |wanted: &str| {
        let trimmed = wanted.trim();
        let exact = choices.iter().position(|(c, _)| *c == trimmed);
        if exact.is_some() {
            return exact;
        }
        if key == AO_KEY && trimmed.eq_ignore_ascii_case("on") {
            return choices.iter().position(|(c, _)| *c == "high");
        }
        if key == ANTIALIAS && trimmed.eq_ignore_ascii_case("off") {
            return choices.iter().position(|(c, _)| *c == "1");
        }
        if let Ok(num) = trimmed.parse::<f32>()
            && num.is_finite()
        {
            return choices.iter().position(|(c, _)| {
                c.parse::<f32>()
                    .is_ok_and(|candidate| (candidate - num).abs() < 1e-4)
            });
        }
        None
    };
    kept_by_session(vm, key)
        .or_else(|| {
            vm.settings
                .get(key)
                .map(String::as_str)
                .filter(|value| movie_duels_offers(vm, key, value))
        })
        .and_then(find_val)
        .or_else(|| find_val(default))
        .unwrap_or(0)
}

impl Values {
    pub(crate) fn count(self) -> usize {
        match self {
            Values::Named(choices) | Values::Choice(choices, _) => choices.len(),
            Values::Percents(percents, _) => percents.len(),
            Values::Rates(rates) => rates.len(),
            Values::Gamma => GAMMA_VALUES.len(),
        }
    }

    /// The value at `index`, as the setting holds it.
    pub(crate) fn value(self, index: usize) -> &'static str {
        match self {
            Values::Named(choices) | Values::Choice(choices, _) => choices[index].0,
            Values::Percents(percents, _) => percents[index],
            Values::Rates(rates) => rates[index],
            Values::Gamma => GAMMA_VALUES[index],
        }
    }

    /// `key`'s value as the row shows it.
    pub(crate) fn shown(self, vm: &ViewModel, key: &str) -> String {
        match self {
            Values::Named(choices) => choices[chosen(vm, key, choices)].1.to_string(),
            Values::Choice(choices, default) => choices[choice_index(vm, key, choices, default)]
                .1
                .to_string(),
            Values::Percents(percents, _) => strings::percent(percents[self.chosen(vm, key).0]),
            Values::Rates(_) => match frame_limit(setting(vm, key)) {
                Some(rate) => strings::fps(&rate.to_string()),
                None => strings::FRAME_LIMIT_OFF.to_string(),
            },
            Values::Gamma => format!("{}%", 50 + self.chosen(vm, key).0 * 5),
        }
    }

    /// The value a step from `key`'s value comes to, `back` or on, wrapping:
    /// the next one offered (`offered`). None when no other value is
    /// offered, as the saber rules have none without Movie Duels. A frame
    /// rate that is not listed sits just above the listed rate below it, so
    /// a step back comes to that listed rate.
    pub(crate) fn stepped(self, vm: &ViewModel, key: &str, back: bool) -> Option<usize> {
        let count = self.count();
        let by = if back { count - 1 } else { 1 };
        let (at, listed) = self.chosen(vm, key);
        let from = if back && !listed {
            (at + 1) % count
        } else {
            at
        };
        (1..count)
            .map(|steps| (from + steps * by) % count)
            .find(|next| offered(vm, key, self.value(*next)))
    }

    /// Where `key`'s value is among these values, and whether it is one of
    /// them. A frame rate that is not listed is placed at the highest listed
    /// rate below it.
    pub(crate) fn chosen(self, vm: &ViewModel, key: &str) -> (usize, bool) {
        match self {
            Values::Named(choices) => (chosen(vm, key, choices), true),
            Values::Choice(choices, default) => (choice_index(vm, key, choices, default), true),
            Values::Percents(percents, unset) => {
                let value = vm.settings.get(key).map_or(unset, String::as_str);
                let at = |wanted: &str| percents.iter().position(|percent| *percent == wanted);
                (at(value).or_else(|| at(unset)).unwrap_or(0), true)
            }
            Values::Rates(rates) => {
                let rate = frame_limit(setting(vm, key)).unwrap_or(0);
                let listed = |value: &str| frame_limit(value).unwrap_or(0);
                let below = rates.iter().rposition(|value| listed(value) <= rate);
                let at = below.unwrap_or(0);
                (at, listed(rates[at]) == rate)
            }
            Values::Gamma => {
                let frac = vm
                    .settings
                    .get(key)
                    .and_then(|v| v.trim().parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.5)
                    .clamp(0.0, 1.0);
                let idx = ((frac * 20.0).round() as usize).min(GAMMA_VALUES.len() - 1);
                (idx, true)
            }
        }
    }
}

impl LineKind {
    /// The setting the row changes.
    fn key(self) -> Option<&'static str> {
        match self {
            LineKind::Check { key, .. } | LineKind::Step(key, ..) => Some(key),
            LineKind::Open(_) => None,
        }
    }

    /// Whether the row does nothing because Movie Duels is not installed
    /// (`JA_OWN`): a check box of its own, or a stepped row with no other
    /// value offered.
    fn needs_movie_duels(self, vm: &ViewModel) -> bool {
        match self {
            LineKind::Check { key, .. } => without_movie_duels(vm, key),
            LineKind::Step(key, values, _) => {
                !vm.movie_duels && values.stepped(vm, key, false).is_none()
            }
            LineKind::Open(_) => false,
        }
    }

    /// Whether the row's setting is kept by the session that runs
    /// (`session_note`).
    fn fixed(self, vm: &ViewModel) -> bool {
        self.key()
            .is_some_and(|key| session_note(vm, key).is_some())
    }
}

/// `key`'s value, empty while it is unset.
pub(crate) fn setting<'a>(vm: &'a ViewModel, key: &str) -> &'a str {
    vm.settings.get(key).map_or("", String::as_str)
}

/// What the description box (`LB_DESC`) says while a control has the
/// focus, as KOTOR 2's pages do.
#[derive(Clone, Copy)]
enum Help {
    /// KOTOR 2's own words: an entry of its talk table.
    Told(u32),
    /// Ours, where the setting is not KOTOR 2's.
    Ours(&'static str),
}

struct Spec {
    name: &'static str,
    layout: &'static str,
    roles: &'static [(&'static str, Role)],
    first: &'static str,
    help: &'static [(&'static str, Help)],
}

pub struct Page {
    spec: &'static Spec,
    /// The control with the focus (`Help`).
    focus: Option<String>,
    /// The row of the page's list last pointed at (`List`). It starts at
    /// the first row, as KOTOR 2 opens the page with it.
    row: usize,
    /// The part of that row the pointer was last on: its minus arrow
    /// (`paint::ROW_MINUS`), its plus arrow, or the rest of it.
    part: usize,
}

use Help::{Ours, Told};
use Role::{
    Back, Cycle, Defaults, Dial, Hidden, List, Open, OpenAs, Sandbox, Slider, Stepped, Text,
    Toggle, ToggleAs, Unless,
};

/// The combat rules (`sim::combat::saber::SaberRules::name`), as the
/// sabers' page names them after "Combat rules".
pub(crate) const SABER_RULES: &[(&str, &str)] = &[
    ("ja", strings::SABER_RULES_JA),
    ("advanced", strings::SABER_RULES_ADVANCED),
];

/// The hilts a single-bladed KOTOR lightsaber may be drawn with (a `.sab`
/// name, `saber.hilt.single`): KOTOR's own, Jedi Academy's, and a few of
/// Movie Duels' (`kjk sabers` lists them all; one the install lacks leaves
/// KOTOR's, the run's notes say). The sabers' page names them after "Hilt".
const HILTS: &[(&str, &str)] = &[
    ("", strings::HILT_KOTOR),
    ("single_1", strings::HILT_JA),
    ("luke_ep6", strings::HILT_LUKE),
    ("obiwan_ep4", strings::HILT_OBI_WAN),
    ("vader", strings::HILT_VADER),
    ("ahsoka", strings::HILT_AHSOKA),
    ("dooku", strings::HILT_DOOKU),
    ("darksaber_reb", strings::HILT_DARKSABER),
];

/// The same for a double-bladed one (`saber.hilt.double`), named after
/// "Double-bladed hilt".
const STAFFS: &[(&str, &str)] = &[
    ("", strings::HILT_KOTOR),
    ("dual_1", strings::HILT_JA),
    ("bastila_staff", strings::STAFF_BASTILA),
    ("dual_maul", strings::STAFF_MAUL),
    ("inquisitor", strings::STAFF_INQUISITOR),
    ("cal_staff", strings::STAFF_CAL),
];

/// The settings that only apply when Jedi Academy is installed (real-time
/// combat rules, duel UI, JA hilts, stance sets, blaster aiming, low-ready).
const NEEDS_JA: &[&str] = &[
    SABER_RULES_KEY,
    "game.duel_bars",
    "game.duel_warning",
    "game.duel_slow_motion",
    "saber.hilt.single",
    "saber.hilt.double",
    "game.stance_sets",
    AIM_SIGHTS,
    LOW_READY_AUTO,
];

/// Whether `key` requires Jedi Academy and it is not installed.
fn without_ja(vm: &ViewModel, key: &str) -> bool {
    vm.combat.ja_missing && NEEDS_JA.contains(&key)
}

/// The settings with choices of Movie Duels' own (its stances and hilts),
/// and the choices offered without it installed beside Jedi Academy
/// (`ViewModel::movie_duels`).
const JA_OWN: &[(&str, &[&str])] = &[
    ("game.stance_sets", &[]),
    ("saber.hilt.single", &["", "single_1"]),
    ("saber.hilt.double", &["", "dual_1"]),
];

/// The settings a running session keeps as it started, each with what the
/// page says of it then. While a session runs, their rows are greyed and
/// change nothing. The combat rules' row shows the session's rules
/// (`ViewModel::session_rules`).
const FIXED_IN_SESSION: [(&str, &str); 2] = [
    (SABER_RULES_KEY, strings::SABER_RULES_FIXED),
    ("game.stance_sets", strings::STANCE_SETS_FIXED),
];

/// What the page says of `key` while a session runs and keeps it.
fn session_note(vm: &ViewModel, key: &str) -> Option<&'static str> {
    vm.session_rules.as_ref()?;
    FIXED_IN_SESSION
        .iter()
        .find(|(fixed, _)| *fixed == key)
        .map(|(_, note)| *note)
}

/// The value a running session keeps for the combat rules.
fn kept_by_session<'a>(vm: &'a ViewModel, key: &str) -> Option<&'a str> {
    let rules = vm.session_rules.as_deref()?;
    (key == SABER_RULES_KEY).then_some(rules)
}

/// Whether `key` has choices of Movie Duels' own (`JA_OWN`) and it is not
/// installed.
fn without_movie_duels(vm: &ViewModel, key: &str) -> bool {
    !vm.movie_duels && JA_OWN.iter().any(|(own, _)| *own == key)
}

/// The anti-aliasing setting (`game::temporal`).
pub(crate) const ANTIALIAS: &str = "display.msaa";

/// The shadows setting, and its value that needs a card that traces rays.
pub(crate) const SHADOWS_KEY: &str = "display.shadows";
pub(crate) const ULTRA: &str = "ultra";
/// The volumetrics setting, whose Ultra needs a card that traces rays and an
/// area with a fog grid.
pub(crate) const VOLUMETRICS_KEY: &str = "display.volumetrics";

/// The lighting setting, its value that needs the lighting download.
pub(crate) const LIGHTING_KEY: &str = "display.lighting";
pub(crate) const BAKED: &str = "baked";

/// The ambient occlusion setting (`game::ambient_occlusion`).
pub(crate) const AO_KEY: &str = "display.ambient_occlusion";

/// The anisotropic filtering setting (`game::scene`).
pub const ANISOTROPY_KEY: &str = "display.anisotropy";
/// The cloth physics setting (`game::loose_parts::ClothPhysics`).
pub const CLOTH_KEY: &str = "display.cloth";

/// Whether `value` of `key` may be chosen as far as Movie Duels goes:
/// every value with Movie Duels installed, and without it only those
/// `JA_OWN` lists. A value held back is shown and played as the first.
fn movie_duels_offers(vm: &ViewModel, key: &str, value: &str) -> bool {
    vm.movie_duels
        || JA_OWN
            .iter()
            .find(|(own, _)| *own == key)
            .is_none_or(|(_, values)| values.contains(&value))
}

/// Whether a step comes to `value` of `key`. An anti-aliasing choice is
/// offered when this machine has it (DLSS needs its card). Shadows at Ultra
/// is offered when the card traces rays (`ViewModel::ultra_shadows`), and
/// Volumetrics at Ultra when it does in an area with a fog grid
/// (`ViewModel::ultra_volumetrics`).
/// Lighting at Enhanced Lightmaps is offered when the lighting download is
/// installed for the game (`ViewModel::baked_lighting`). A
/// choice of Movie Duels' own is offered with Movie Duels installed
/// (`movie_duels_offers`).
pub(crate) fn offered(vm: &ViewModel, key: &str, value: &str) -> bool {
    if key == ANTIALIAS {
        return vm.antialias.is_empty() || vm.antialias.iter().any(|offered| offered == value);
    }
    if key == SHADOWS_KEY && value == ULTRA {
        return vm.ultra_shadows;
    }
    if key == VOLUMETRICS_KEY && value == ULTRA {
        return vm.ultra_volumetrics;
    }
    if key == LIGHTING_KEY && value == BAKED {
        return vm.baked_lighting;
    }
    movie_duels_offers(vm, key, value)
}

/// The anti-aliasing row's words for the setting's value `value`: "TAA
/// Quality" for `taa_quality`. An unknown value shows as it is.
pub fn antialias_label(value: &str) -> &str {
    SAMPLES
        .iter()
        .find(|(own, _)| *own == value)
        .map_or(value, |(_, label)| label)
}

/// Anti-aliasing: the samples a pixel takes, temporal anti-aliasing, kjk's
/// own upscaler at four sizes, or DLSS (offered where the machine has it,
/// `ViewModel::antialias`).
const SAMPLES: &[(&str, &str)] = &[
    ("1", strings::ANTI_ALIASING_OFF),
    ("2", strings::ANTI_ALIASING_2X),
    ("4", strings::ANTI_ALIASING_4X),
    ("taa", strings::ANTI_ALIASING_TAA),
    ("taa_quality", strings::ANTI_ALIASING_TAA_QUALITY),
    ("taa_balanced", strings::ANTI_ALIASING_TAA_BALANCED),
    ("taa_performance", strings::ANTI_ALIASING_TAA_PERFORMANCE),
    (
        "taa_ultra_performance",
        strings::ANTI_ALIASING_TAA_ULTRA_PERFORMANCE,
    ),
    ("dlaa", strings::ANTI_ALIASING_DLAA),
    ("dlss_quality", strings::ANTI_ALIASING_DLSS_QUALITY),
    ("dlss_balanced", strings::ANTI_ALIASING_DLSS_BALANCED),
    ("dlss_performance", strings::ANTI_ALIASING_DLSS_PERFORMANCE),
    (
        "dlss_ultra_performance",
        strings::ANTI_ALIASING_DLSS_ULTRA_PERFORMANCE,
    ),
    ("fsr_native", strings::ANTI_ALIASING_FSR_NATIVE),
    ("fsr_quality", strings::ANTI_ALIASING_FSR_QUALITY),
    ("fsr_balanced", strings::ANTI_ALIASING_FSR_BALANCED),
    ("fsr_performance", strings::ANTI_ALIASING_FSR_PERFORMANCE),
    (
        "fsr_ultra_performance",
        strings::ANTI_ALIASING_FSR_ULTRA_PERFORMANCE,
    ),
];

/// The setting of the controller's ADS look speed: how fast the right
/// stick turns the view with the gun raised to aim down its sights, as a
/// share of the speed that matches the sights' zoom (`game::pad::PadFeel::ads`,
/// 1 by default, `game::pad::ADS`).
pub const ADS_SENSITIVITY: &str = "pad.ads_speed";

/// The ADS look speeds the controller page offers (`ADS_SENSITIVITY`), 0% to
/// 150% in steps of 1%, each a share of the speed that matches the sights'
/// zoom (`game::pad::aimed_turn`): 100%, the default, crosses the screen as
/// fast down the sights as from the hip.
const ADS_SPEEDS: &[(&str, &str)] = &[
    ("0", "ADS Look Speed: 0%"),
    ("0.01", "ADS Look Speed: 1%"),
    ("0.02", "ADS Look Speed: 2%"),
    ("0.03", "ADS Look Speed: 3%"),
    ("0.04", "ADS Look Speed: 4%"),
    ("0.05", "ADS Look Speed: 5%"),
    ("0.06", "ADS Look Speed: 6%"),
    ("0.07", "ADS Look Speed: 7%"),
    ("0.08", "ADS Look Speed: 8%"),
    ("0.09", "ADS Look Speed: 9%"),
    ("0.1", "ADS Look Speed: 10%"),
    ("0.11", "ADS Look Speed: 11%"),
    ("0.12", "ADS Look Speed: 12%"),
    ("0.13", "ADS Look Speed: 13%"),
    ("0.14", "ADS Look Speed: 14%"),
    ("0.15", "ADS Look Speed: 15%"),
    ("0.16", "ADS Look Speed: 16%"),
    ("0.17", "ADS Look Speed: 17%"),
    ("0.18", "ADS Look Speed: 18%"),
    ("0.19", "ADS Look Speed: 19%"),
    ("0.2", "ADS Look Speed: 20%"),
    ("0.21", "ADS Look Speed: 21%"),
    ("0.22", "ADS Look Speed: 22%"),
    ("0.23", "ADS Look Speed: 23%"),
    ("0.24", "ADS Look Speed: 24%"),
    ("0.25", "ADS Look Speed: 25%"),
    ("0.26", "ADS Look Speed: 26%"),
    ("0.27", "ADS Look Speed: 27%"),
    ("0.28", "ADS Look Speed: 28%"),
    ("0.29", "ADS Look Speed: 29%"),
    ("0.3", "ADS Look Speed: 30%"),
    ("0.31", "ADS Look Speed: 31%"),
    ("0.32", "ADS Look Speed: 32%"),
    ("0.33", "ADS Look Speed: 33%"),
    ("0.34", "ADS Look Speed: 34%"),
    ("0.35", "ADS Look Speed: 35%"),
    ("0.36", "ADS Look Speed: 36%"),
    ("0.37", "ADS Look Speed: 37%"),
    ("0.38", "ADS Look Speed: 38%"),
    ("0.39", "ADS Look Speed: 39%"),
    ("0.4", "ADS Look Speed: 40%"),
    ("0.41", "ADS Look Speed: 41%"),
    ("0.42", "ADS Look Speed: 42%"),
    ("0.43", "ADS Look Speed: 43%"),
    ("0.44", "ADS Look Speed: 44%"),
    ("0.45", "ADS Look Speed: 45%"),
    ("0.46", "ADS Look Speed: 46%"),
    ("0.47", "ADS Look Speed: 47%"),
    ("0.48", "ADS Look Speed: 48%"),
    ("0.49", "ADS Look Speed: 49%"),
    ("0.5", "ADS Look Speed: 50%"),
    ("0.51", "ADS Look Speed: 51%"),
    ("0.52", "ADS Look Speed: 52%"),
    ("0.53", "ADS Look Speed: 53%"),
    ("0.54", "ADS Look Speed: 54%"),
    ("0.55", "ADS Look Speed: 55%"),
    ("0.56", "ADS Look Speed: 56%"),
    ("0.57", "ADS Look Speed: 57%"),
    ("0.58", "ADS Look Speed: 58%"),
    ("0.59", "ADS Look Speed: 59%"),
    ("0.6", "ADS Look Speed: 60%"),
    ("0.61", "ADS Look Speed: 61%"),
    ("0.62", "ADS Look Speed: 62%"),
    ("0.63", "ADS Look Speed: 63%"),
    ("0.64", "ADS Look Speed: 64%"),
    ("0.65", "ADS Look Speed: 65%"),
    ("0.66", "ADS Look Speed: 66%"),
    ("0.67", "ADS Look Speed: 67%"),
    ("0.68", "ADS Look Speed: 68%"),
    ("0.69", "ADS Look Speed: 69%"),
    ("0.7", "ADS Look Speed: 70%"),
    ("0.71", "ADS Look Speed: 71%"),
    ("0.72", "ADS Look Speed: 72%"),
    ("0.73", "ADS Look Speed: 73%"),
    ("0.74", "ADS Look Speed: 74%"),
    ("0.75", "ADS Look Speed: 75%"),
    ("0.76", "ADS Look Speed: 76%"),
    ("0.77", "ADS Look Speed: 77%"),
    ("0.78", "ADS Look Speed: 78%"),
    ("0.79", "ADS Look Speed: 79%"),
    ("0.8", "ADS Look Speed: 80%"),
    ("0.81", "ADS Look Speed: 81%"),
    ("0.82", "ADS Look Speed: 82%"),
    ("0.83", "ADS Look Speed: 83%"),
    ("0.84", "ADS Look Speed: 84%"),
    ("0.85", "ADS Look Speed: 85%"),
    ("0.86", "ADS Look Speed: 86%"),
    ("0.87", "ADS Look Speed: 87%"),
    ("0.88", "ADS Look Speed: 88%"),
    ("0.89", "ADS Look Speed: 89%"),
    ("0.9", "ADS Look Speed: 90%"),
    ("0.91", "ADS Look Speed: 91%"),
    ("0.92", "ADS Look Speed: 92%"),
    ("0.93", "ADS Look Speed: 93%"),
    ("0.94", "ADS Look Speed: 94%"),
    ("0.95", "ADS Look Speed: 95%"),
    ("0.96", "ADS Look Speed: 96%"),
    ("0.97", "ADS Look Speed: 97%"),
    ("0.98", "ADS Look Speed: 98%"),
    ("0.99", "ADS Look Speed: 99%"),
    ("1", "ADS Look Speed: 100%"),
    ("1.01", "ADS Look Speed: 101%"),
    ("1.02", "ADS Look Speed: 102%"),
    ("1.03", "ADS Look Speed: 103%"),
    ("1.04", "ADS Look Speed: 104%"),
    ("1.05", "ADS Look Speed: 105%"),
    ("1.06", "ADS Look Speed: 106%"),
    ("1.07", "ADS Look Speed: 107%"),
    ("1.08", "ADS Look Speed: 108%"),
    ("1.09", "ADS Look Speed: 109%"),
    ("1.1", "ADS Look Speed: 110%"),
    ("1.11", "ADS Look Speed: 111%"),
    ("1.12", "ADS Look Speed: 112%"),
    ("1.13", "ADS Look Speed: 113%"),
    ("1.14", "ADS Look Speed: 114%"),
    ("1.15", "ADS Look Speed: 115%"),
    ("1.16", "ADS Look Speed: 116%"),
    ("1.17", "ADS Look Speed: 117%"),
    ("1.18", "ADS Look Speed: 118%"),
    ("1.19", "ADS Look Speed: 119%"),
    ("1.2", "ADS Look Speed: 120%"),
    ("1.21", "ADS Look Speed: 121%"),
    ("1.22", "ADS Look Speed: 122%"),
    ("1.23", "ADS Look Speed: 123%"),
    ("1.24", "ADS Look Speed: 124%"),
    ("1.25", "ADS Look Speed: 125%"),
    ("1.26", "ADS Look Speed: 126%"),
    ("1.27", "ADS Look Speed: 127%"),
    ("1.28", "ADS Look Speed: 128%"),
    ("1.29", "ADS Look Speed: 129%"),
    ("1.3", "ADS Look Speed: 130%"),
    ("1.31", "ADS Look Speed: 131%"),
    ("1.32", "ADS Look Speed: 132%"),
    ("1.33", "ADS Look Speed: 133%"),
    ("1.34", "ADS Look Speed: 134%"),
    ("1.35", "ADS Look Speed: 135%"),
    ("1.36", "ADS Look Speed: 136%"),
    ("1.37", "ADS Look Speed: 137%"),
    ("1.38", "ADS Look Speed: 138%"),
    ("1.39", "ADS Look Speed: 139%"),
    ("1.4", "ADS Look Speed: 140%"),
    ("1.41", "ADS Look Speed: 141%"),
    ("1.42", "ADS Look Speed: 142%"),
    ("1.43", "ADS Look Speed: 143%"),
    ("1.44", "ADS Look Speed: 144%"),
    ("1.45", "ADS Look Speed: 145%"),
    ("1.46", "ADS Look Speed: 146%"),
    ("1.47", "ADS Look Speed: 147%"),
    ("1.48", "ADS Look Speed: 148%"),
    ("1.49", "ADS Look Speed: 149%"),
    ("1.5", "ADS Look Speed: 150%"),
];

/// The setting of how long (ms) a controller button must be held for its
/// hold binding to act (`game::pad::PadMap::hold_ms`): 25 to 500, 200 by
/// default.
pub const HOLD_TIME: &str = "pad.hold_ms";

/// The hold times offered (`HOLD_TIME`), 25 ms to 500 ms in steps of 25 ms.
const HOLD_TIMES: &[(&str, &str)] = &[
    ("25", "Hold Time: 25 ms"),
    ("50", "Hold Time: 50 ms"),
    ("75", "Hold Time: 75 ms"),
    ("100", "Hold Time: 100 ms"),
    ("125", "Hold Time: 125 ms"),
    ("150", "Hold Time: 150 ms"),
    ("175", "Hold Time: 175 ms"),
    ("200", "Hold Time: 200 ms"),
    ("225", "Hold Time: 225 ms"),
    ("250", "Hold Time: 250 ms"),
    ("275", "Hold Time: 275 ms"),
    ("300", "Hold Time: 300 ms"),
    ("325", "Hold Time: 325 ms"),
    ("350", "Hold Time: 350 ms"),
    ("375", "Hold Time: 375 ms"),
    ("400", "Hold Time: 400 ms"),
    ("425", "Hold Time: 425 ms"),
    ("450", "Hold Time: 450 ms"),
    ("475", "Hold Time: 475 ms"),
    ("500", "Hold Time: 500 ms"),
];

/// The setting of how loud a room's echo is (`game::sound::RoomEcho`): `off`,
/// `low` (the default), `medium` or `high`.
pub const ROOM_ECHO: &str = "sound.room_echo";

/// The echoes the Advanced Sound page offers (`ROOM_ECHO`).
const ROOM_ECHOES: &[(&str, &str)] = &[
    ("off", strings::ROOM_ECHO_OFF),
    ("low", strings::ROOM_ECHO_LOW),
    ("medium", strings::ROOM_ECHO_MEDIUM),
    ("high", strings::ROOM_ECHO_HIGH),
];

/// The setting of whether sounds are placed for headphones
/// (`game::sound::Headphones`): `off` (the default), `on`, or `auto` for
/// while the sound device says that it is headphones.
pub const HEADPHONES: &str = "sound.headphones";

/// What the Advanced Sound page offers for `HEADPHONES`.
const HEADPHONE_MODES: &[(&str, &str)] = &[
    ("off", strings::HEADPHONES_OFF),
    ("on", strings::HEADPHONES_ON),
    ("auto", strings::HEADPHONES_AUTO),
];

/// The setting of the controller's look curve (`game::pad::LookCurve`):
/// `linear`, `nonlinear` (the default) or `exponential`.
pub const LOOK_CURVE: &str = "pad.curve";

/// The look curves the controller page offers (`LOOK_CURVE`).
const LOOK_CURVES: &[(&str, &str)] = &[
    ("nonlinear", strings::LOOK_CURVE_NONLINEAR),
    ("linear", strings::LOOK_CURVE_LINEAR),
    ("exponential", strings::LOOK_CURVE_EXPONENTIAL),
];

/// The setting of the controller type (`game::pad::PadFeel::kind`): which
/// controller's buttons every prompt shows and the Layout page draws.
/// `auto` (the default, and a file without it) follows the pad in use, and
/// shows Xbox's where the pad says nothing of itself.
pub const PAD_TYPE: &str = "pad.kind";
pub const PAD_TYPE_AUTO: &str = "auto";

/// The controller types the Settings tab steps through, in order, each
/// with its setting's value, its kind's key (`icons::Kind::key`) and its
/// name. Automatic comes first.
pub const PAD_TYPES: [(&str, &str, &str); 7] = [
    (PAD_TYPE_AUTO, "", "Automatic"),
    ("xbox", "xbox", "Xbox"),
    ("ps5", "playstation", "PlayStation 5"),
    ("ps4", "ps4", "PlayStation 4"),
    ("deck", "deck", "Steam Deck"),
    ("steam", "steam", "Steam Controller"),
    ("nintendo", "nintendo", "Nintendo Pro Controller"),
];

/// The Settings tab's controller type row: a copy of the dead zone's, with
/// its minus and plus arrows, the last row of the page's box.
pub const PAD_TYPE_BUTTON: &str = "BTN_PADTYPE";

/// The controller type's choices as its `Dial` steps them (its words come
/// from `pad_type_words`).
const PAD_TYPE_CHOICES: [(&str, &str); 7] = [
    (PAD_TYPES[0].0, PAD_TYPES[0].2),
    (PAD_TYPES[1].0, PAD_TYPES[1].2),
    (PAD_TYPES[2].0, PAD_TYPES[2].2),
    (PAD_TYPES[3].0, PAD_TYPES[3].2),
    (PAD_TYPES[4].0, PAD_TYPES[4].2),
    (PAD_TYPES[5].0, PAD_TYPES[5].2),
    (PAD_TYPES[6].0, PAD_TYPES[6].2),
];

/// What the controller type's row and the Layout page's prompt start with.
pub const PAD_TYPE_WORDS: &str = "Controller Type";

/// The name of the controller of the kind `key` (`icons::Kind::key`),
/// Xbox's for a key that is none.
pub fn pad_type_name(key: &str) -> &'static str {
    PAD_TYPES
        .iter()
        .skip(1)
        .find(|(_, kind, _)| *kind == key)
        .map_or("Xbox", |(.., name)| *name)
}

/// The controller type setting's place in `PAD_TYPES`: Automatic's for
/// none, or for a value that is no type's.
pub fn pad_type_at(vm: &ViewModel) -> usize {
    let value = vm
        .settings
        .get(PAD_TYPE)
        .map_or(PAD_TYPE_AUTO, String::as_str);
    PAD_TYPES
        .iter()
        .position(|(setting, ..)| *setting == value)
        .unwrap_or(0)
}

/// The controller type as its row and the Layout page name it: the type
/// chosen, or on Automatic the kind of the pad in use and "(automatic)"
/// (`ViewModel::pad_detected`).
pub fn pad_type_words(vm: &ViewModel) -> String {
    match pad_type_at(vm) {
        0 => format!(
            "{PAD_TYPE_WORDS}: {} (automatic)",
            pad_type_name(&vm.pad_detected)
        ),
        at => format!("{PAD_TYPE_WORDS}: {}", PAD_TYPES[at].2),
    }
}

/// The shorter name of each controller type, by its kind's key, for where
/// the longer does not fit (`pad_type_shorter`). A type not here keeps its
/// name.
const PAD_TYPE_SHORT: [(&str, &str); 3] = [
    ("playstation", "PS5"),
    ("ps4", "PS4"),
    ("nintendo", "Nintendo Pro"),
];

/// `pad_type_words` in shorter words, longest first, for a row or a hint
/// too narrow for them (`ControlState::shorter`, `Hint::shorter`): "(auto)"
/// for "(automatic)", then the type's shorter name, then "Type" for
/// "Controller Type", and last the type alone.
pub fn pad_type_shorter(vm: &ViewModel) -> Vec<Vec<u8>> {
    let at = pad_type_at(vm);
    let key = match at {
        0 => vm.pad_detected.as_str(),
        at => PAD_TYPES[at].1,
    };
    let name = pad_type_name(key);
    let short = (PAD_TYPE_SHORT.iter())
        .find(|(kind, _)| *kind == key)
        .map_or(name, |(_, short)| *short);
    let auto = if at == 0 { " (auto)" } else { "" };
    let mut forms: Vec<String> = vec![
        format!("{PAD_TYPE_WORDS}: {name}{auto}"),
        format!("{PAD_TYPE_WORDS}: {short}{auto}"),
        format!("Type: {short}{auto}"),
        format!("{short}{auto}"),
    ];
    let tiny = (PAD_TYPE_TINY.iter())
        .find(|(kind, _)| *kind == key)
        .map_or(short, |(_, tiny)| *tiny);
    forms.push(if at == 0 {
        format!("Auto: {tiny}")
    } else {
        tiny.to_string()
    });
    let full = pad_type_words(vm);
    forms.dedup();
    forms.retain(|form| *form != full);
    forms.iter().map(|form| strings::bytes(form)).collect()
}

/// The setting of the devices the game reads (`game::input_devices`):
/// `auto` (the default), `pad` or `keys`.
pub const INPUT_DEVICES: &str = "input.devices";

/// The input devices the controller page offers (`INPUT_DEVICES`).
const INPUT_DEVICE_CHOICES: &[(&str, &str)] = &[
    ("auto", strings::INPUT_DEVICES_AUTO),
    ("pad", strings::INPUT_DEVICES_PAD),
    ("keys", strings::INPUT_DEVICES_KEYS),
];

/// The shortest name of each controller type, by its kind's key, for the
/// paired row at its narrowest (`pad_type_paired`). A type not here keeps
/// its shorter name (`PAD_TYPE_SHORT`).
const PAD_TYPE_TINY: [(&str, &str); 3] = [
    ("deck", "Deck"),
    ("steam", "Steam Controller"),
    ("nintendo", "Switch Pro"),
];

/// The controller type in the words of the Settings tab's paired row
/// (`DEVICE_ROW_PAIRED`), half a row wide: "Controller: Xbox (automatic)"
/// or "Controller: PlayStation 5", then shorter forms, longest first
/// (`ControlState::shorter`), down to the type in a word or two ("Auto:
/// Xbox", `PAD_TYPE_TINY`).
fn pad_type_paired(vm: &ViewModel) -> (Vec<u8>, Vec<Vec<u8>>) {
    let at = pad_type_at(vm);
    let key = match at {
        0 => vm.pad_detected.as_str(),
        at => PAD_TYPES[at].1,
    };
    let name = pad_type_name(key);
    let short = (PAD_TYPE_SHORT.iter())
        .find(|(kind, _)| *kind == key)
        .map_or(name, |(_, short)| *short);
    let (long, auto) = if at == 0 {
        (" (automatic)", " (auto)")
    } else {
        ("", "")
    };
    let full = format!("Controller: {name}{long}");
    let mut forms = vec![
        format!("Controller: {name}{auto}"),
        format!("Controller: {short}{auto}"),
        format!("{short}{long}"),
        format!("{short}{auto}"),
    ];
    let tiny = (PAD_TYPE_TINY.iter())
        .find(|(kind, _)| *kind == key)
        .map_or(short, |(_, tiny)| *tiny);
    forms.push(if at == 0 {
        format!("Auto: {tiny}")
    } else {
        tiny.to_string()
    });
    forms.dedup();
    forms.retain(|form| *form != full);
    (
        strings::bytes(&full),
        forms.iter().map(|form| strings::bytes(form)).collect(),
    )
}

/// A row of the Settings tab's paired row (`DEVICE_ROW_PAIRED`): its words
/// and their shorter forms, on one line, as two would touch its frame.
fn paired((text, shorter): (Vec<u8>, Vec<Vec<u8>>)) -> ControlState {
    let mut state = ControlState {
        text: Some(text),
        shorter,
        ..ControlState::default()
    };
    state.look.one_line = true;
    state
}

/// The input devices in the words of the Settings tab's paired row
/// (`DEVICE_ROW_PAIRED`), by the setting's value: the row's words, then
/// shorter forms, longest first (`ControlState::shorter`).
const INPUT_DEVICES_PAIRED: &[(&str, &[&str])] = &[
    ("auto", &["Input: Automatic", "Input: Auto", "Automatic"]),
    (
        "pad",
        &[
            "Input: Controller only",
            "Input: Controller",
            "Controller only",
            "Controller only",
        ],
    ),
    (
        "keys",
        &[
            "Input: Keyboard and mouse only",
            "Input: Keyboard and mouse",
            "Input: Keys and mouse",
            "Keyboard and mouse",
            "Keys and mouse",
            "Keys/mouse",
        ],
    ),
];

/// The input devices' words on the paired row: the chosen value's, and
/// its shorter forms (`INPUT_DEVICES_PAIRED`).
fn input_paired(vm: &ViewModel) -> (Vec<u8>, Vec<Vec<u8>>) {
    let value = INPUT_DEVICE_CHOICES[chosen(vm, INPUT_DEVICES, INPUT_DEVICE_CHOICES)].0;
    let forms = (INPUT_DEVICES_PAIRED.iter())
        .find(|(key, _)| *key == value)
        .map_or(&[][..], |(_, forms)| *forms);
    let mut forms = forms.iter().map(|form| strings::bytes(form));
    (forms.next().unwrap_or(Vec::new()), forms.collect())
}

/// The stick dead zones offered (a share of the stick's travel round its
/// middle), 0% to 100% in steps of 1% (at 100% the stick does not move). 13%, the default, is Battlefield
/// 2042's default centre dead zone (13 on its 0 to 99 slider).
const DEAD_ZONES: &[(&str, &str)] = &[
    ("0", "Stick Dead Zone: 0%"),
    ("0.01", "Stick Dead Zone: 1%"),
    ("0.02", "Stick Dead Zone: 2%"),
    ("0.03", "Stick Dead Zone: 3%"),
    ("0.04", "Stick Dead Zone: 4%"),
    ("0.05", "Stick Dead Zone: 5%"),
    ("0.06", "Stick Dead Zone: 6%"),
    ("0.07", "Stick Dead Zone: 7%"),
    ("0.08", "Stick Dead Zone: 8%"),
    ("0.09", "Stick Dead Zone: 9%"),
    ("0.1", "Stick Dead Zone: 10%"),
    ("0.11", "Stick Dead Zone: 11%"),
    ("0.12", "Stick Dead Zone: 12%"),
    ("0.13", "Stick Dead Zone: 13%"),
    ("0.14", "Stick Dead Zone: 14%"),
    ("0.15", "Stick Dead Zone: 15%"),
    ("0.16", "Stick Dead Zone: 16%"),
    ("0.17", "Stick Dead Zone: 17%"),
    ("0.18", "Stick Dead Zone: 18%"),
    ("0.19", "Stick Dead Zone: 19%"),
    ("0.2", "Stick Dead Zone: 20%"),
    ("0.21", "Stick Dead Zone: 21%"),
    ("0.22", "Stick Dead Zone: 22%"),
    ("0.23", "Stick Dead Zone: 23%"),
    ("0.24", "Stick Dead Zone: 24%"),
    ("0.25", "Stick Dead Zone: 25%"),
    ("0.26", "Stick Dead Zone: 26%"),
    ("0.27", "Stick Dead Zone: 27%"),
    ("0.28", "Stick Dead Zone: 28%"),
    ("0.29", "Stick Dead Zone: 29%"),
    ("0.3", "Stick Dead Zone: 30%"),
    ("0.31", "Stick Dead Zone: 31%"),
    ("0.32", "Stick Dead Zone: 32%"),
    ("0.33", "Stick Dead Zone: 33%"),
    ("0.34", "Stick Dead Zone: 34%"),
    ("0.35", "Stick Dead Zone: 35%"),
    ("0.36", "Stick Dead Zone: 36%"),
    ("0.37", "Stick Dead Zone: 37%"),
    ("0.38", "Stick Dead Zone: 38%"),
    ("0.39", "Stick Dead Zone: 39%"),
    ("0.4", "Stick Dead Zone: 40%"),
    ("0.41", "Stick Dead Zone: 41%"),
    ("0.42", "Stick Dead Zone: 42%"),
    ("0.43", "Stick Dead Zone: 43%"),
    ("0.44", "Stick Dead Zone: 44%"),
    ("0.45", "Stick Dead Zone: 45%"),
    ("0.46", "Stick Dead Zone: 46%"),
    ("0.47", "Stick Dead Zone: 47%"),
    ("0.48", "Stick Dead Zone: 48%"),
    ("0.49", "Stick Dead Zone: 49%"),
    ("0.5", "Stick Dead Zone: 50%"),
    ("0.51", "Stick Dead Zone: 51%"),
    ("0.52", "Stick Dead Zone: 52%"),
    ("0.53", "Stick Dead Zone: 53%"),
    ("0.54", "Stick Dead Zone: 54%"),
    ("0.55", "Stick Dead Zone: 55%"),
    ("0.56", "Stick Dead Zone: 56%"),
    ("0.57", "Stick Dead Zone: 57%"),
    ("0.58", "Stick Dead Zone: 58%"),
    ("0.59", "Stick Dead Zone: 59%"),
    ("0.6", "Stick Dead Zone: 60%"),
    ("0.61", "Stick Dead Zone: 61%"),
    ("0.62", "Stick Dead Zone: 62%"),
    ("0.63", "Stick Dead Zone: 63%"),
    ("0.64", "Stick Dead Zone: 64%"),
    ("0.65", "Stick Dead Zone: 65%"),
    ("0.66", "Stick Dead Zone: 66%"),
    ("0.67", "Stick Dead Zone: 67%"),
    ("0.68", "Stick Dead Zone: 68%"),
    ("0.69", "Stick Dead Zone: 69%"),
    ("0.7", "Stick Dead Zone: 70%"),
    ("0.71", "Stick Dead Zone: 71%"),
    ("0.72", "Stick Dead Zone: 72%"),
    ("0.73", "Stick Dead Zone: 73%"),
    ("0.74", "Stick Dead Zone: 74%"),
    ("0.75", "Stick Dead Zone: 75%"),
    ("0.76", "Stick Dead Zone: 76%"),
    ("0.77", "Stick Dead Zone: 77%"),
    ("0.78", "Stick Dead Zone: 78%"),
    ("0.79", "Stick Dead Zone: 79%"),
    ("0.8", "Stick Dead Zone: 80%"),
    ("0.81", "Stick Dead Zone: 81%"),
    ("0.82", "Stick Dead Zone: 82%"),
    ("0.83", "Stick Dead Zone: 83%"),
    ("0.84", "Stick Dead Zone: 84%"),
    ("0.85", "Stick Dead Zone: 85%"),
    ("0.86", "Stick Dead Zone: 86%"),
    ("0.87", "Stick Dead Zone: 87%"),
    ("0.88", "Stick Dead Zone: 88%"),
    ("0.89", "Stick Dead Zone: 89%"),
    ("0.9", "Stick Dead Zone: 90%"),
    ("0.91", "Stick Dead Zone: 91%"),
    ("0.92", "Stick Dead Zone: 92%"),
    ("0.93", "Stick Dead Zone: 93%"),
    ("0.94", "Stick Dead Zone: 94%"),
    ("0.95", "Stick Dead Zone: 95%"),
    ("0.96", "Stick Dead Zone: 96%"),
    ("0.97", "Stick Dead Zone: 97%"),
    ("0.98", "Stick Dead Zone: 98%"),
    ("0.99", "Stick Dead Zone: 99%"),
    ("1", "Stick Dead Zone: 100%"),
];

/// The camera's presets (`camera_tune`): the four sliders at once.
const CAMERA_PRESETS: &[(&str, &str)] = &[
    ("ja", strings::CAMERA_JA),
    ("shoulder", strings::CAMERA_SHOULDER_PRESET),
    ("kotor", strings::CAMERA_KOTOR),
    ("close", strings::CAMERA_CLOSE),
    ("custom", strings::CAMERA_CUSTOM),
];

/// How closely the camera follows: JA's damping, a stiffer one, none.
/// Tight first, since the first choice shows while unset. Pressed, it
/// cycles Tight, Locked, Loose.
const CAMERA_FOLLOW: &[(&str, &str)] = &[
    ("tight", strings::CAMERA_LAG_TIGHT),
    ("off", strings::CAMERA_LAG_OFF),
    ("ja", strings::CAMERA_LAG_JA),
];

/// The setting of Collision (`session::Collision`), on the gameplay page.
pub const COLLISION: &str = "game.collision";

/// The key of Combat rules (`sim::combat::saber::SaberRules::name`). A
/// session keeps the rules it started with.
pub const SABER_RULES_KEY: &str = "game.saber_rules";

/// The keys of Damage taken by party and Damage taken by enemies
/// (`sim::combat::damage::Taken`), in percent, and their default.
pub const DAMAGE_PARTY: &str = "game.damage_party";
pub const DAMAGE_ENEMIES: &str = "game.damage_enemies";
pub const DAMAGE_NORMAL: &str = "100";

/// The damage multipliers offered: steps of 10% up to the normal damage,
/// then steps of 50% up to the rulebook's highest
/// (`rules::combat::damage::TAKEN_MOST`).
const DAMAGE_PERCENTS: [&str; 24] = [
    "10", "20", "30", "40", "50", "60", "70", "80", "90", "100", "150", "200", "250", "300", "350",
    "400", "450", "500", "550", "600", "650", "700", "750", "800",
];

/// The collision modes (`session::Collision::name`), the original game's
/// first.
pub(crate) const COLLISIONS: &[(&str, &str)] = &[
    ("restricted", strings::COLLISION_RESTRICTED),
    ("limited", strings::COLLISION_LIMITED),
];

const ON_OFF: &[(&str, &str)] = &[
    ("true", strings::BODY_FADE_ON),
    ("false", strings::BODY_FADE_OFF),
];

/// How the camera moves between the default, melee and guns cameras
/// (`camera_tune::Glide`), Steady while unset. Pressed, it cycles Steady,
/// On, Off.
const CAMERA_GLIDE: &[(&str, &str)] = &[
    ("steady", strings::CAMERA_GLIDE_STEADY),
    ("true", strings::CAMERA_GLIDE_ON),
    ("false", strings::CAMERA_GLIDE_OFF),
];

/// Whether the camera sways after a turn (`camera_tune::SWAY`), off while
/// unset.
const CAMERA_SWAY: &[(&str, &str)] = &[
    ("false", strings::CAMERA_SWAY_OFF),
    ("true", strings::CAMERA_SWAY_ON),
];

/// Whether the character always faces where the camera looks with its
/// weapons put away (`camera_tune::FACE_FORWARD`), on while unset, or
/// stands still while the camera turns around it until it moves.
const FACE_FORWARD: &str = "camera.face_forward";
const FACE_FORWARD_CHOICES: &[(&str, &str)] = &[
    ("true", strings::FACE_FORWARD_ON),
    ("false", strings::FACE_FORWARD_OFF),
];

/// Whether the melee or guns camera uses the default camera's settings.
const USE_DEFAULT: &[(&str, &str)] = &[
    ("true", strings::USE_DEFAULT_CAMERA_ON),
    ("false", strings::USE_DEFAULT_CAMERA_OFF),
];
const USE_DEFAULT_OFF: &[(&str, &str)] = &[
    ("false", strings::USE_DEFAULT_CAMERA_OFF),
    ("true", strings::USE_DEFAULT_CAMERA_ON),
];

/// The settings that make the melee and guns cameras use the default
/// camera's (`camera_tune::MELEE_SAME`, `camera_tune::GUN_SAME`).
const MELEE_SAME: &str = "camera.melee.same";
const GUN_SAME: &str = "camera.gun.same";

/// The four sliders and their labels on a camera page.
const CAMERA_SLIDER_TAGS: &[&str] = &[
    "LBL_MUSIC",
    "SLI_MUSIC",
    "LBL_VO",
    "SLI_VO",
    "LBL_FX",
    "SLI_FX",
    "LBL_MOVIE",
    "SLI_MOVIE",
];

/// The camera page's buttons, stacked where its layout's sliders were.
const CAMERA_BUTTONS: &[&str] = &[
    "BTN_DEFAULTCAM",
    "BTN_MELEE",
    "BTN_GUN",
    "BTN_RETICLE",
    "BTN_GLIDE",
    "BTN_FOLLOW",
    "BTN_SWAY",
    "BTN_FADE",
    "BTN_VIGNETTE",
];

/// How wide the menus are drawn (`MenuWidth`).
const MENU_WIDTHS: &[(&str, &str)] = &[
    ("fill", strings::MENU_WIDTH_FILL),
    ("16x9", strings::MENU_WIDTH_16X9),
    ("4x3", strings::MENU_WIDTH_4X3),
];

/// How the reticle on the enemy locked onto is drawn
/// (`draw::LOCK_RETICLE_STYLE`): Dot while unset.
const LOCK_RETICLE_STYLES: &[(&str, &str)] = &[
    ("vanilla", strings::ENEMY_RETICLE_VANILLA),
    ("glow", strings::ENEMY_RETICLE_GLOW),
    ("dot", strings::ENEMY_RETICLE_DOT),
];

/// How the interaction reticle round a target that is not hostile is drawn
/// (`draw::INTERACT_RETICLE_STYLE`). An unset setting shows the first.
const INTERACT_RETICLE_STYLES: &[(&str, &str)] = &[
    ("vanilla", strings::INTERACT_RETICLE_VANILLA),
    ("glow", strings::INTERACT_RETICLE_GLOW),
    ("dot", strings::INTERACT_RETICLE_DOT),
];

/// How the interaction reticle round a hostile target is drawn
/// (`draw::ENEMY_RETICLE_STYLE`). An unset setting shows the first.
const ENEMY_RETICLE_STYLES: &[(&str, &str)] = &[
    ("vanilla", strings::ENEMY_RETICLE_VANILLA),
    ("glow", strings::ENEMY_RETICLE_GLOW),
    ("dot", strings::ENEMY_RETICLE_DOT),
];

/// Which of each font's sheets the text is read from (`SmallFonts`).
const TEXT_SIZES: &[(&str, &str)] = &[
    ("auto", strings::TEXT_SIZE_AUTO),
    ("small", strings::TEXT_SIZE_SMALL),
    ("large", strings::TEXT_SIZE_LARGE),
];

/// The setting of the frame rate limit (`game::display`): frames a second,
/// 0 for none. KOTOR 2 has no such limit, so it is on the Interface page.
pub const FRAME_LIMIT: &str = "display.frame_limit";

/// The frame rate limit a setting holds, as the game reads it: a number of
/// frames a second, none for 0 or anything that is not a number.
pub fn frame_limit(value: &str) -> Option<u32> {
    value.trim().parse().ok().filter(|fps| *fps > 0)
}

/// How a page changes its layout.
enum Reshape {
    /// Copies of a button (`style`) stacked under a control (`after`).
    Stack((&'static str, &'static str), &'static [&'static str]),
    /// A control moved under another.
    Under(&'static str, &'static str),
    /// A control drawn as another is.
    Like(&'static str, &'static str),
    /// Controls moved together so the first starts where another does.
    Raise(&'static [&'static str], &'static str),
    /// Controls moved down by one control's height (`like`) and the gap.
    Lower(&'static [&'static str], &'static str),
    /// Controls made as tall as another (`like`).
    Tall(&'static [&'static str], &'static str),
    /// Every focus link cleared: the focus moves to the nearest control in
    /// the direction pressed.
    Unlinked,
    /// A copy of a control, one button's pitch below it (`copy_below`).
    Below(&'static str, &'static str),
    /// Controls two to a row (left, right) between two controls (after,
    /// before), the rows sharing the room between them (`pairs_between`).
    Pairs(
        &'static [(&'static str, &'static str)],
        (&'static str, &'static str),
    ),
    /// A control made taller or shorter so that its foot stands the gap
    /// over another's top (`reach_to`).
    Reach(&'static str, &'static str),
    /// Controls moved together to the foot of a box (the box, and its
    /// first control, whose room over it they keep under them: `to_foot`).
    Foot(&'static [&'static str], (&'static str, &'static str)),
}

/// Each page's changes to its layout. The camera page has nine buttons
/// where its layout's sliders stand (the sliders are hidden). The default
/// camera's page has the "Always Face Forward" button above its sliders
/// and its preset under them. The melee and guns cameras' pages have the
/// "Use Default Camera Settings" button above their sliders and their
/// preset under them. The gameplay page's ways to the camera page and to
/// the sabers' page are framed buttons, as Mouse and Keyboard is, not check
/// boxes. Its Invert camera box is hidden (Mouse and Keyboard's Settings tab
/// has it), and its Controller button stands outside the box,
/// under Mouse and Keyboard.
const RESHAPED: [(&str, Reshape); 40] = [
    ("options", Reshape::Below("BTN_SOUND", INTERFACE_BUTTON)),
    (
        "options_sound_advanced",
        Reshape::Like("CB_FORCESOFTWARE", "BTN_EAX"),
    ),
    ("options_sound_advanced", Reshape::Unlinked),
    (
        "options_camera",
        Reshape::Stack(("BTN_ADVANCED", "SLI_MOVIE"), CAMERA_BUTTONS),
    ),
    (
        "options_camera",
        Reshape::Raise(CAMERA_BUTTONS, "LBL_MUSIC"),
    ),
    ("options_camera", Reshape::Unlinked),
    (
        "options_camera_default",
        Reshape::Stack(("BTN_ADVANCED", "SLI_MOVIE"), &["BTN_SAME"]),
    ),
    (
        "options_camera_default",
        Reshape::Raise(&["BTN_SAME"], "LBL_MUSIC"),
    ),
    (
        "options_camera_default",
        Reshape::Lower(CAMERA_SLIDER_TAGS, "BTN_ADVANCED"),
    ),
    (
        "options_camera_default",
        Reshape::Under("BTN_ADVANCED", "SLI_MOVIE"),
    ),
    ("options_camera_default", Reshape::Unlinked),
    (
        "options_camera_melee",
        Reshape::Stack(("BTN_ADVANCED", "SLI_MOVIE"), &["BTN_SAME"]),
    ),
    (
        "options_camera_melee",
        Reshape::Raise(&["BTN_SAME"], "LBL_MUSIC"),
    ),
    (
        "options_camera_melee",
        Reshape::Lower(CAMERA_SLIDER_TAGS, "BTN_ADVANCED"),
    ),
    (
        "options_camera_melee",
        Reshape::Under("BTN_ADVANCED", "SLI_MOVIE"),
    ),
    ("options_camera_melee", Reshape::Unlinked),
    (
        "options_camera_guns",
        Reshape::Stack(("BTN_ADVANCED", "SLI_MOVIE"), &["BTN_SAME"]),
    ),
    (
        "options_camera_guns",
        Reshape::Raise(&["BTN_SAME"], "LBL_MUSIC"),
    ),
    (
        "options_camera_guns",
        Reshape::Lower(CAMERA_SLIDER_TAGS, "BTN_ADVANCED"),
    ),
    (
        "options_camera_guns",
        Reshape::Under("BTN_ADVANCED", "SLI_MOVIE"),
    ),
    ("options_camera_guns", Reshape::Unlinked),
    (
        "options_gameplay",
        Reshape::Like("CB_REVERSE_INGAME", "BTN_MOUSE"),
    ),
    ("options_gameplay", Reshape::Like("CB_REVERSE", "BTN_MOUSE")),
    // The rows under the hidden Invert camera move up into its place, and
    // all of them into the Controller button's.
    (
        "options_gameplay",
        Reshape::Raise(GAMEPLAY_UNDER_INVERT, "CB_INVERTCAM"),
    ),
    (
        "options_gameplay",
        Reshape::Raise(GAMEPLAY_ROWS, "BTN_DIFFICULTY"),
    ),
    // The Controller button is framed as Mouse and Keyboard is.
    (
        "options_gameplay",
        Reshape::Like("BTN_DIFFICULTY", "BTN_MOUSE"),
    ),
    (
        "options_gameplay",
        Reshape::Tall(&["BTN_DIFFICULTY"], "BTN_MOUSE"),
    ),
    // Mouse and Keyboard is the layout's Mouse Settings button, where the
    // layout has it. The Controller button takes the place of the layout's
    // Key Mapping button under it, as wide as it. That button is hidden,
    // since Mouse and Keyboard has the key mapping.
    (
        "options_gameplay",
        Reshape::Under("BTN_DIFFICULTY", "BTN_MOUSE"),
    ),
    (
        "options_gameplay",
        Reshape::Raise(&["BTN_DIFFICULTY"], "BTN_KEYMAP"),
    ),
    ("options_gameplay", Reshape::Unlinked),
    // In the box, from its top: Look Speed, ADS Look Speed, Look Curve
    // and Stick Dead Zone; at its foot Hold Time, the controller type and
    // the input devices;
    // and the check boxes two to a row between them. The box reaches down
    // to Aim Assist Tuning, which alone stays under it.
    (
        "options_controller",
        Reshape::Stack(("BTN_RESOLUTION", "SLI_GAMMA"), &["BTN_ADS"]),
    ),
    (
        "options_controller",
        Reshape::Stack(("BTN_RESOLUTION", "BTN_ADS"), &["BTN_CURVE"]),
    ),
    (
        "options_controller",
        Reshape::Under("BTN_RESOLUTION", "BTN_CURVE"),
    ),
    (
        "options_controller",
        Reshape::Stack(("BTN_RESOLUTION", "BTN_RESOLUTION"), CONTROLLER_ROWS),
    ),
    (
        "options_controller",
        Reshape::Tall(CONTROLLER_BOXES, "BTN_RESOLUTION"),
    ),
    (
        "options_controller",
        Reshape::Stack(("CB_FORCESPEED", "CB_FORCESPEED"), CONTROLLER_CROUCH),
    ),
    (
        "options_controller",
        Reshape::Reach("LBL_BAR4", "BTN_ADVANCED"),
    ),
    (
        "options_controller",
        Reshape::Foot(CONTROLLER_FOOT, ("LBL_BAR4", "LBL_GAMMA")),
    ),
    (
        "options_controller",
        Reshape::Pairs(CONTROLLER_PAIRS, ("BTN_RESOLUTION", "BTN_HOLD")),
    ),
    ("options_controller", Reshape::Unlinked),
];

/// The gameplay page's rows under its hidden Invert camera box.
const GAMEPLAY_UNDER_INVERT: &[&str] = &[
    "CB_AUTOSAVE",
    "CB_REVERSE_INGAME",
    "CB_REVERSE",
    "CB_DISABLEMOVE",
];
/// The gameplay page's rows left in its box, from the top.
const GAMEPLAY_ROWS: &[&str] = &[
    "CB_LEVELUP",
    "CB_AUTOSAVE",
    "CB_REVERSE_INGAME",
    "CB_REVERSE",
    "CB_DISABLEMOVE",
];

/// The controller page's check boxes of the layout's, made as tall as a
/// button and set two to a row under Stick Dead Zone (`CONTROLLER_PAIRS`).
const CONTROLLER_BOXES: &[&str] = &["CB_SHADOWS", "CB_GRASS", "CB_FORCESPEED"];
/// The controller page's own check box, "Toggle crouch", a copy of the
/// layout's under Aim Assist.
const CONTROLLER_CROUCH: &[&str] = &["CB_CROUCH"];
/// The controller type and the input devices side by side on one row of the
/// Settings tab, half the row each (`pair_device_row`), rather than a row
/// each. Off puts them back on a row each, the type with its arrows.
pub const DEVICE_ROW_PAIRED: bool = false;
/// The controller page's last rows: Hold Time, the controller type, then
/// the input devices.
const CONTROLLER_ROWS: &[&str] = &["BTN_HOLD", PAD_TYPE_BUTTON, "BTN_INPUT"];
/// The rows at the controller page's box's foot: all of `CONTROLLER_ROWS`,
/// or with the input devices paired beside the type, its two rows.
const CONTROLLER_FOOT: &[&str] = if DEVICE_ROW_PAIRED {
    &["BTN_HOLD", PAD_TYPE_BUTTON]
} else {
    CONTROLLER_ROWS
};
/// The controller page's check boxes two to a row, left and right: Toggle
/// crouch and Invert look, then Vibration and Aim assist.
pub const CONTROLLER_PAIRS: &[(&str, &str)] =
    &[("CB_CROUCH", "CB_SHADOWS"), ("CB_GRASS", "CB_FORCESPEED")];

/// The input devices set beside the controller type, on its row
/// (`DEVICE_ROW_PAIRED`): the type the row's left half, the devices its
/// right, `RESHAPE_GAP` apart, as the check boxes' two columns are. Up
/// and Down go from either to Hold Time over them and to Aim Assist
/// Tuning under the box, Left and Right between them; Hold Time's Down
/// and Aim Assist Tuning's Up go to the type, and the last check boxes' Down to
/// Hold Time. Nothing without them.
fn pair_device_row(gui: &mut fmt_odyssey::gui::Gui) {
    let Some(row) = gui.find(PAD_TYPE_BUTTON).map(|control| control.extent) else {
        return;
    };
    let id = |gui: &fmt_odyssey::gui::Gui, tag: &str| gui.find(tag).map(|control| control.id);
    let (Some(kind), Some(input), Some(hold), Some(below)) = (
        id(gui, PAD_TYPE_BUTTON),
        id(gui, "BTN_INPUT"),
        id(gui, "BTN_HOLD"),
        id(gui, "BTN_ADVANCED"),
    ) else {
        return;
    };
    let half = (row.width - RESHAPE_GAP) / 2;
    let link = |up, down, left, right| {
        Some(fmt_odyssey::gui::MoveTo {
            up,
            down,
            left,
            right,
        })
    };
    for control in &mut gui.controls {
        match control.tag.as_str() {
            PAD_TYPE_BUTTON => {
                control.extent.width = half;
                control.moveto = link(hold, below, -1, input);
            }
            "BTN_INPUT" => {
                control.extent = row;
                control.extent.left = row.left + half + RESHAPE_GAP;
                control.extent.width = row.width - half - RESHAPE_GAP;
                control.moveto = link(hold, below, kind, -1);
            }
            "BTN_HOLD" => {
                let up = control.moveto.as_ref().map_or(-1, |to| to.up);
                control.moveto = link(up, kind, -1, -1);
            }
            "BTN_ADVANCED" => control.moveto = link(kind, -1, -1, -1),
            // The last check boxes' Down goes to Hold Time, which the
            // half-row type under it would otherwise be nearer than.
            tag if (CONTROLLER_PAIRS.last())
                .is_some_and(|(left, right)| [*left, *right].contains(&tag)) =>
            {
                if let Some(to) = control.moveto.as_mut() {
                    to.down = hold;
                }
            }
            _ => {}
        }
    }
}

/// The controller page's check boxes linked across their rows: Left and
/// Right go between the two of a row, which the nearest control that way
/// would not (a button's middle above or below may be nearer). Up and Down
/// go to the nearest, but for the rows over and under the check boxes
/// (`above`, `below`): their Down and Up go to the left check box of the
/// nearest row, where the next button's middle is nearer.
fn link_pairs(gui: &mut fmt_odyssey::gui::Gui, (above, below): (&str, &str)) {
    let ends = (CONTROLLER_PAIRS.first(), CONTROLLER_PAIRS.last());
    let (Some((first, _)), Some((last, _))) = ends else {
        return;
    };
    let id =
        |gui: &fmt_odyssey::gui::Gui, tag: &str| gui.find(tag).map_or(-1, |control| control.id);
    let (first, last) = (id(gui, first), id(gui, last));
    for control in &mut gui.controls {
        let (up, down) = if control.tag == above {
            (-1, first)
        } else if control.tag == below {
            (last, -1)
        } else {
            continue;
        };
        control.moveto = Some(fmt_odyssey::gui::MoveTo {
            up,
            down,
            left: -1,
            right: -1,
        });
    }
    for (left, right) in CONTROLLER_PAIRS {
        let (Some(left_id), Some(right_id)) = (
            gui.find(left).map(|control| control.id),
            gui.find(right).map(|control| control.id),
        ) else {
            continue;
        };
        for control in &mut gui.controls {
            let across = if control.tag == *left {
                (-1, right_id)
            } else if control.tag == *right {
                (left_id, -1)
            } else {
                continue;
            };
            control.moveto = Some(fmt_odyssey::gui::MoveTo {
                up: -1,
                down: -1,
                left: across.0,
                right: across.1,
            });
        }
    }
}

/// The room a check box's words `wide` need in its column, set right of
/// its mark (`paint::after_mark`) for a row `tall` high: they end inside
/// the column, so they stay the gap between the columns clear of the
/// next column's mark.
fn column_need(wide: f32, tall: f32) -> f32 {
    crate::paint::after_mark(tall) + wide
}

/// The controller page's check boxes laid out two to a row for the words
/// as drawn (`fit_drawn`): each row as wide as before, the gap between
/// its columns kept. Halves where every word fits in its half. Else the
/// left column is as wide as its longest words need, if the right
/// column's still fit in the rest, and failing both the row is shared by
/// what each column needs. Both rows split alike, so the marks line up.
fn split_pairs(
    spec: &Spec,
    gui: &mut fmt_odyssey::gui::Gui,
    textures: &mut dyn Textures,
    source: Source,
) {
    let Some(&(first_left, first_right)) = CONTROLLER_PAIRS.first() else {
        return;
    };
    let (Some(left), Some(right)) = (
        gui.find(first_left).map(|control| control.extent),
        gui.find(first_right).map(|control| control.extent),
    ) else {
        return;
    };
    let (start, end) = (left.left, right.left + right.width);
    let gap = right.left - (left.left + left.width);
    let room = (end - start - gap) as f32;
    // The room each column's longest words need.
    let mut needs = [0.0_f32; 2];
    for (left, right) in CONTROLLER_PAIRS {
        for (column, tag) in [(0, left), (1, right)] {
            let Some(control) = gui.find(tag) else {
                continue;
            };
            let label = spec.roles.iter().find_map(|(at, role)| match role {
                ToggleAs(_, label) if at == tag => Some(*label),
                _ => None,
            });
            let font = control.text.as_ref().map(|text| text.font.clone());
            let (Some(label), Some(font)) = (label, font) else {
                continue;
            };
            let Some((_, font)) = textures.font(source, &font) else {
                continue;
            };
            let need = column_need(
                font.measure(&strings::bytes(label)),
                control.extent.height as f32,
            );
            needs[column] = needs[column].max(need);
        }
    }
    let half = room / 2.0;
    let wide = if needs[0] <= half && needs[1] <= half {
        (end - start - gap) / 2
    } else if needs[0] + needs[1] <= room {
        // Just as wide as the left column's words need, or as narrow as
        // the right column's leave it.
        let wide = if needs[0] > half {
            needs[0].ceil()
        } else {
            (room - needs[1]).floor()
        };
        wide as i32
    } else {
        let share = needs[0] / (needs[0] + needs[1]).max(1.0);
        (room * share).round() as i32
    };
    for (left, right) in CONTROLLER_PAIRS {
        for control in &mut gui.controls {
            if control.tag == *left {
                control.extent.left = start;
                control.extent.width = wide;
            } else if control.tag == *right {
                control.extent.left = start + wide + gap;
                control.extent.width = end - (start + wide + gap);
            }
        }
    }
}

/// The controller page's line at the foot of its help's box
/// (`strings::TAKES_EFFECT_NOW`), faded as secondary words are.
pub const HELP_NOTE: &str = "LBL_HELP_NOTE";
/// The controller page's help's frame, drawn whole behind the help, which
/// stops short of the line at its foot (`help_note`).
pub const HELP_FRAME: &str = "LBL_HELP_FRAME";

/// The controller page's help's box with a fixed line at its foot: the
/// box's frame is a label of its own as the box was, and the help's words
/// end above the line, so that a long help scrolls and never runs into it.
/// The line is a copy of Look Speed's words, as wide as the help's words,
/// with room for two lines of Look Speed's height where a narrow box wraps
/// it, set at the foot and left aligned as the help is. Nothing
/// without the help's box and Look Speed's words.
fn help_note(gui: &mut fmt_odyssey::gui::Gui) {
    use fmt_odyssey::gui::{Kind, align};
    let (Some(desc), Some(words)) = (gui.find("LB_DESC").cloned(), gui.find("LBL_GAMMA").cloned())
    else {
        return;
    };
    let Some(at) = gui
        .controls
        .iter()
        .position(|control| control.tag == "LB_DESC")
    else {
        return;
    };
    let edge = desc.border.as_ref().map_or(0, |border| border.dimension);
    let id = crate::screens::next_id(gui);
    let frame = fmt_odyssey::gui::Control {
        kind: Kind::Label,
        id,
        tag: HELP_FRAME.into(),
        text: None,
        moveto: None,
        hilight: None,
        proto: None,
        scrollbar: None,
        ..desc.clone()
    };
    let mut note = fmt_odyssey::gui::Control {
        id: id + 1,
        tag: HELP_NOTE.into(),
        moveto: None,
        ..words
    };
    // Room for two lines, where a narrow box wraps the line.
    let tall = 2 * note.extent.height;
    note.extent = fmt_odyssey::gui::Rect {
        left: desc.extent.left + edge,
        top: desc.extent.top + desc.extent.height - edge - tall,
        width: desc.extent.width - 2 * edge,
        height: tall,
    };
    if let Some(text) = note.text.as_mut() {
        text.alignment = align::LEFT | align::BOTTOM;
    }
    // The help keeps its frame's room at its edges, drawing none.
    let help = &mut gui.controls[at];
    help.extent.height -= tall + RESHAPE_GAP;
    if let Some(border) = help.border.as_mut() {
        border.corner.clear();
        border.edge.clear();
        border.fill.clear();
    }
    gui.controls.insert(at, frame);
    gui.controls.push(note);
}

/// The main options page's button to the Interface page, which kjk adds
/// under Sound, during play as well (`options_in_game`).
pub const INTERFACE_BUTTON: &str = "BTN_INTERFACE";

/// The gap between a moved or added control and the one above it (pixels).
const RESHAPE_GAP: i32 = 5;

const PAGES: [Spec; 17] = [
    Spec {
        name: "options",
        layout: "optionsmain",
        roles: &[
            ("BTN_GAMEPLAY", Open("options_gameplay")),
            ("BTN_FEEDBACK", Open("options_feedback")),
            ("BTN_GRAPHICS", Open("options_graphics")),
            ("BTN_SOUND", Open("options_sound")),
            (
                INTERFACE_BUTTON,
                OpenAs("options_interface", strings::INTERFACE),
            ),
            ("BTN_AUTOPAUSE", Sandbox(strings::DEBUG)),
            ("BTN_BACK", Back),
        ],
        first: "BTN_GAMEPLAY",
        help: &[],
    },
    Spec {
        name: "options_gameplay",
        layout: "optgameplay",
        roles: &[
            // The mouse's Invert look is on Mouse and Keyboard's Settings tab.
            ("CB_INVERTCAM", Hidden),
            // KOTOR's level-up box, unused: the Combat Mode page.
            (
                "CB_LEVELUP",
                OpenAs(
                    crate::screens::combat_options::NAME,
                    strings::COMBAT_OPTIONS,
                ),
            ),
            ("CB_AUTOSAVE", Toggle("game.autosave")),
            // KOTOR 2's reverse box, unused: the sabers' page.
            ("CB_REVERSE", OpenAs("options_sabers", strings::SABERS)),
            // KOTOR 2's movement box, unused: Collision.
            ("CB_DISABLEMOVE", Stepped(COLLISION, COLLISIONS)),
            // TSL's second reverse box, unused: the camera's page.
            (
                "CB_REVERSE_INGAME",
                OpenAs("options_camera", strings::CAMERA),
            ),
            (
                "BTN_DIFFICULTY",
                OpenAs(super::pad_menu::LAYOUT, strings::CONTROLLER),
            ),
            ("BTN_DIFFLEFT", Hidden),
            ("BTN_DIFFRIGHT", Hidden),
            // One button opens Mouse and Keyboard: the layout's Mouse
            // Settings button. Its Key Mapping button is unused.
            ("BTN_MOUSE", OpenAs(key_mapping::NAME, strings::KEYS_TITLE)),
            ("BTN_KEYMAP", Hidden),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "CB_AUTOSAVE",
        help: &[
            ("CB_AUTOSAVE", Ours(strings::AUTOSAVE_HELP)),
            ("CB_DISABLEMOVE", Ours(strings::COLLISION_HELP)),
            ("CB_LEVELUP", Ours(strings::COMBAT_OPTIONS_HELP)),
            ("CB_REVERSE", Ours(strings::SABERS_HELP)),
            ("BTN_DIFFICULTY", Ours(strings::CONTROLLER_HELP)),
            ("CB_REVERSE_INGAME", Ours(strings::CAMERA_HELP)),
            ("BTN_MOUSE", Ours(strings::KEYS_HELP)),
        ],
    },
    // On the graphics page's layout: Look Speed, ADS Look Speed, Look
    // Curve, Stick Dead Zone, the check boxes two to a row, Hold Time, the
    // controller type and the input devices in the box, and Aim Assist
    // Tuning under it (`RESHAPED`).
    Spec {
        name: "options_controller",
        layout: "optgraphics",
        roles: &[
            ("LBL_TITLE", Text(super::pad_menu::TITLE)),
            ("SLI_GAMMA", Slider("pad.sensitivity")),
            ("LBL_GAMMA", Text(strings::LOOK_SPEED)),
            ("BTN_ADS", Dial(ADS_SENSITIVITY, ADS_SPEEDS, "1")),
            ("BTN_HOLD", Dial(HOLD_TIME, HOLD_TIMES, "200")),
            ("BTN_RESOLUTION", Dial("pad.deadzone", DEAD_ZONES, "0.13")),
            ("BTN_CURVE", Cycle(LOOK_CURVE, LOOK_CURVES)),
            ("BTN_INPUT", Cycle(INPUT_DEVICES, INPUT_DEVICE_CHOICES)),
            ("CB_SHADOWS", ToggleAs("pad.invert", strings::INVERT_LOOK)),
            ("CB_GRASS", ToggleAs("pad.rumble", strings::VIBRATION)),
            ("CB_FORCESPEED", ToggleAs(AIM_ASSIST, strings::AIM_ASSIST)),
            ("CB_CROUCH", ToggleAs(CROUCH_TOGGLE, strings::TOGGLE_CROUCH)),
            (
                PAD_TYPE_BUTTON,
                Dial(PAD_TYPE, &PAD_TYPE_CHOICES, PAD_TYPE_AUTO),
            ),
            (
                "BTN_ADVANCED",
                OpenAs("options_aim_assist", strings::AIM_ASSIST_TUNING),
            ),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "SLI_GAMMA",
        help: &[
            ("SLI_GAMMA", Ours(strings::LOOK_SPEED_HELP)),
            ("BTN_ADS", Ours(strings::ADS_LOOK_SPEED_HELP)),
            ("BTN_HOLD", Ours(strings::HOLD_TIME_HELP)),
            ("BTN_RESOLUTION", Ours(strings::DEAD_ZONE_HELP)),
            ("BTN_CURVE", Ours(strings::LOOK_CURVE_HELP)),
            ("BTN_INPUT", Ours(strings::INPUT_DEVICES_HELP)),
            ("CB_SHADOWS", Told(42453)),
            ("CB_GRASS", Told(42290)),
            ("CB_FORCESPEED", Ours(strings::AIM_ASSIST_HELP)),
            ("CB_CROUCH", Ours(strings::TOGGLE_CROUCH_HELP)),
            (PAD_TYPE_BUTTON, Ours(strings::PAD_TYPE_HELP)),
            ("BTN_ADVANCED", Ours(strings::AIM_ASSIST_TUNING_HELP)),
        ],
    },
    // Ours, a list on the feedback page's layout, opened from the
    // controller's page: aim assist's tuning, for testing it in play
    // (`AIM_ASSIST_TUNING`).
    Spec {
        name: "options_aim_assist",
        layout: "optfeedback",
        roles: &[
            ("LBL_TITLE", Text(strings::AIM_ASSIST_TUNING)),
            ("LB_OPTIONS", List(&AIM_ASSIST_TUNING)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "LB_OPTIONS",
        help: &[],
    },
    // Ours, lists on the feedback page's layout as well, opened from the
    // Aim Assist Tuning page: each tier's tuning (`AIM_HIP`, `AIM_ADS`).
    Spec {
        name: "options_aim_hip",
        layout: "optfeedback",
        roles: &[
            ("LBL_TITLE", Text(strings::AIM_HIP_PAGE)),
            ("LB_OPTIONS", List(&AIM_HIP)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "LB_OPTIONS",
        help: &[],
    },
    Spec {
        name: "options_aim_ads",
        layout: "optfeedback",
        roles: &[
            ("LBL_TITLE", Text(strings::AIM_ADS_PAGE)),
            ("LB_OPTIONS", List(&AIM_ADS)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "LB_OPTIONS",
        help: &[],
    },
    // Ours, a list on the feedback page's layout: how the menus are drawn,
    // and kjk's own changes to KOTOR 2's interface (`INTERFACE`).
    Spec {
        name: "options_interface",
        layout: "optfeedback",
        roles: &[
            ("LBL_TITLE", Text(strings::INTERFACE)),
            ("LB_OPTIONS", List(&INTERFACE)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "LB_OPTIONS",
        help: &[],
    },
    // Ours, a list on the feedback page's layout as well, opened from the
    // camera page: the effects drawn over the screen as the player's health
    // changes (`HEALTH_FX`).
    Spec {
        name: "options_health_fx",
        layout: "optfeedback",
        roles: &[
            ("LBL_TITLE", Text(strings::HEALTH_EFFECTS)),
            ("LB_OPTIONS", List(&HEALTH_FX)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "LB_OPTIONS",
        help: &[],
    },
    // Ours, a list on the feedback page's layout as well, opened from the
    // camera page: which reticles show (`RETICLES`).
    Spec {
        name: "options_reticle",
        layout: "optfeedback",
        roles: &[
            ("LBL_TITLE", Text(strings::RETICLE)),
            ("LB_OPTIONS", List(&RETICLES)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "LB_OPTIONS",
        help: &[],
    },
    // Ours, a list on the feedback page's layout as well: the saber rules a
    // session plays by, the duel options and the hilts (`SABERS`).
    Spec {
        name: "options_sabers",
        layout: "optfeedback",
        roles: &[
            ("LBL_TITLE", Text(strings::SABER_OPTIONS)),
            ("LB_OPTIONS", List(&SABERS)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "LB_OPTIONS",
        help: &[],
    },
    Spec {
        name: "options_sound",
        layout: "optsound",
        roles: &[
            ("SLI_MUSIC", Slider("sound.music")),
            ("SLI_VO", Slider("sound.voice")),
            ("SLI_FX", Slider("sound.effects")),
            ("SLI_MOVIE", Slider("sound.movie")),
            ("BTN_ADVANCED", Open("options_sound_advanced")),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "SLI_MUSIC",
        help: &[
            ("SLI_MUSIC", Told(42311)),
            ("SLI_VO", Told(42312)),
            ("SLI_FX", Told(42313)),
            ("SLI_MOVIE", Told(47921)),
        ],
    },
    // The games' own page. Its echo was the sound card's (EAX), and ours
    // takes the same row. Its check box chose software mixing, which kjk
    // always does, and the headphones' row stands in its place.
    Spec {
        name: "options_sound_advanced",
        layout: "optsoundadv",
        roles: &[
            ("CB_FORCESOFTWARE", Dial(HEADPHONES, HEADPHONE_MODES, "off")),
            ("BTN_EAX", Dial(ROOM_ECHO, ROOM_ECHOES, "low")),
            ("BTN_EAXLEFT", Hidden),
            ("BTN_EAXRIGHT", Hidden),
            ("BTN_CANCEL", Hidden),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "BTN_EAX",
        help: &[
            ("BTN_EAX", Ours(strings::ROOM_ECHO_HELP)),
            ("CB_FORCESOFTWARE", Ours(strings::HEADPHONES_HELP)),
        ],
    },
    // Ours, on the sound page's layout: the ways to the default, melee and
    // guns cameras' pages, how closely the camera follows, whether it sways
    // after a turn, whether the body
    // fades near it, the way to the Reticle Settings page, and the way to
    // the Health Screen Effects page. The layout's sliders are hidden
    // here.
    Spec {
        name: "options_camera",
        layout: "optsound",
        roles: &[
            ("LBL_TITLE", Text(strings::CAMERA_OPTIONS)),
            ("LBL_MUSIC", Hidden),
            ("SLI_MUSIC", Hidden),
            ("LBL_VO", Hidden),
            ("SLI_VO", Hidden),
            ("LBL_FX", Hidden),
            ("SLI_FX", Hidden),
            ("LBL_MOVIE", Hidden),
            ("SLI_MOVIE", Hidden),
            ("BTN_ADVANCED", Hidden),
            (
                "BTN_DEFAULTCAM",
                OpenAs("options_camera_default", strings::DEFAULT_CAMERA),
            ),
            (
                "BTN_MELEE",
                OpenAs("options_camera_melee", strings::MELEE_CAMERA),
            ),
            (
                "BTN_GUN",
                OpenAs("options_camera_guns", strings::GUN_CAMERA),
            ),
            ("BTN_GLIDE", Cycle("camera.glide", CAMERA_GLIDE)),
            ("BTN_FOLLOW", Cycle("camera.tracking", CAMERA_FOLLOW)),
            ("BTN_SWAY", Cycle("camera.sway", CAMERA_SWAY)),
            ("BTN_FADE", Cycle("camera.body_fade", ON_OFF)),
            ("BTN_RETICLE", OpenAs("options_reticle", strings::RETICLE)),
            (
                "BTN_VIGNETTE",
                OpenAs("options_health_fx", strings::HEALTH_EFFECTS),
            ),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "BTN_DEFAULTCAM",
        help: &[
            ("BTN_DEFAULTCAM", Ours(strings::DEFAULT_CAMERA_HELP)),
            ("BTN_MELEE", Ours(strings::MELEE_CAMERA_HELP)),
            ("BTN_GUN", Ours(strings::GUN_CAMERA_HELP)),
            ("BTN_GLIDE", Ours(strings::CAMERA_GLIDE_HELP)),
            ("BTN_FOLLOW", Ours(strings::CAMERA_FOLLOW_HELP)),
            ("BTN_SWAY", Ours(strings::CAMERA_SWAY_HELP)),
            ("BTN_FADE", Ours(strings::BODY_FADE_HELP)),
            ("BTN_RETICLE", Ours(strings::RETICLE_HELP)),
            ("BTN_VIGNETTE", Ours(strings::HEALTH_EFFECTS_HELP)),
        ],
    },
    // Ours, the same layout: the default camera, while the weapons are
    // put away, with its four sliders and its preset.
    Spec {
        name: "options_camera_default",
        layout: "optsound",
        roles: &[
            ("LBL_TITLE", Text(strings::DEFAULT_CAMERA_OPTIONS)),
            ("BTN_SAME", Cycle(FACE_FORWARD, FACE_FORWARD_CHOICES)),
            ("LBL_MUSIC", Text(strings::CAMERA_DISTANCE)),
            ("SLI_MUSIC", Slider("camera.range")),
            ("LBL_VO", Text(strings::CAMERA_HEIGHT)),
            ("SLI_VO", Slider("camera.height")),
            ("LBL_FX", Text(strings::CAMERA_SHOULDER)),
            ("SLI_FX", Slider("camera.shoulder")),
            ("LBL_MOVIE", Text(strings::CAMERA_FOV)),
            ("SLI_MOVIE", Slider("camera.fov")),
            ("BTN_ADVANCED", Cycle("camera.preset", CAMERA_PRESETS)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "BTN_SAME",
        help: &[
            ("BTN_SAME", Ours(strings::FACE_FORWARD_HELP)),
            ("SLI_MUSIC", Ours(strings::CAMERA_DISTANCE_HELP)),
            ("SLI_VO", Ours(strings::CAMERA_HEIGHT_HELP)),
            ("SLI_FX", Ours(strings::CAMERA_SHOULDER_HELP)),
            ("SLI_MOVIE", Ours(strings::CAMERA_FOV_HELP)),
            ("BTN_ADVANCED", Ours(strings::CAMERA_PRESET_HELP)),
        ],
    },
    // Ours, the same layout: the melee camera, while a lightsaber, a
    // vibroblade, a stun baton or the fists are readied. Its sliders and
    // preset are grayed while it uses the default camera's settings.
    Spec {
        name: "options_camera_melee",
        layout: "optsound",
        roles: &[
            ("LBL_TITLE", Text(strings::MELEE_CAMERA_OPTIONS)),
            ("BTN_SAME", Cycle(MELEE_SAME, USE_DEFAULT)),
            (
                "LBL_MUSIC",
                Unless(MELEE_SAME, true, &Text(strings::CAMERA_DISTANCE)),
            ),
            (
                "SLI_MUSIC",
                Unless(MELEE_SAME, true, &Slider("camera.melee.range")),
            ),
            (
                "LBL_VO",
                Unless(MELEE_SAME, true, &Text(strings::CAMERA_HEIGHT)),
            ),
            (
                "SLI_VO",
                Unless(MELEE_SAME, true, &Slider("camera.melee.height")),
            ),
            (
                "LBL_FX",
                Unless(MELEE_SAME, true, &Text(strings::CAMERA_SHOULDER)),
            ),
            (
                "SLI_FX",
                Unless(MELEE_SAME, true, &Slider("camera.melee.shoulder")),
            ),
            (
                "LBL_MOVIE",
                Unless(MELEE_SAME, true, &Text(strings::CAMERA_FOV)),
            ),
            (
                "SLI_MOVIE",
                Unless(MELEE_SAME, true, &Slider("camera.melee.fov")),
            ),
            (
                "BTN_ADVANCED",
                Unless(MELEE_SAME, true, &Cycle("camera.melee", CAMERA_PRESETS)),
            ),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "BTN_SAME",
        help: &[
            ("BTN_SAME", Ours(strings::USE_DEFAULT_CAMERA_HELP)),
            ("SLI_MUSIC", Ours(strings::CAMERA_DISTANCE_HELP)),
            ("SLI_VO", Ours(strings::CAMERA_HEIGHT_HELP)),
            ("SLI_FX", Ours(strings::CAMERA_SHOULDER_HELP)),
            ("SLI_MOVIE", Ours(strings::CAMERA_FOV_HELP)),
            ("BTN_ADVANCED", Ours(strings::CAMERA_PRESET_HELP)),
        ],
    },
    // Ours, the same layout: the guns' camera, while a blaster is readied.
    // Its sliders and preset are grayed while it uses the default camera's
    // settings.
    Spec {
        name: "options_camera_guns",
        layout: "optsound",
        roles: &[
            ("LBL_TITLE", Text(strings::GUN_CAMERA_OPTIONS)),
            ("BTN_SAME", Cycle(GUN_SAME, USE_DEFAULT_OFF)),
            (
                "LBL_MUSIC",
                Unless(GUN_SAME, false, &Text(strings::CAMERA_DISTANCE)),
            ),
            (
                "SLI_MUSIC",
                Unless(GUN_SAME, false, &Slider("camera.gun.range")),
            ),
            (
                "LBL_VO",
                Unless(GUN_SAME, false, &Text(strings::CAMERA_HEIGHT)),
            ),
            (
                "SLI_VO",
                Unless(GUN_SAME, false, &Slider("camera.gun.height")),
            ),
            (
                "LBL_FX",
                Unless(GUN_SAME, false, &Text(strings::CAMERA_SHOULDER)),
            ),
            (
                "SLI_FX",
                Unless(GUN_SAME, false, &Slider("camera.gun.shoulder")),
            ),
            (
                "LBL_MOVIE",
                Unless(GUN_SAME, false, &Text(strings::CAMERA_FOV)),
            ),
            (
                "SLI_MOVIE",
                Unless(GUN_SAME, false, &Slider("camera.gun.fov")),
            ),
            (
                "BTN_ADVANCED",
                Unless(GUN_SAME, false, &Cycle("camera.gun", CAMERA_PRESETS)),
            ),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "BTN_SAME",
        help: &[
            ("BTN_SAME", Ours(strings::USE_DEFAULT_CAMERA_HELP)),
            ("SLI_MUSIC", Ours(strings::CAMERA_DISTANCE_HELP)),
            ("SLI_VO", Ours(strings::CAMERA_HEIGHT_HELP)),
            ("SLI_FX", Ours(strings::CAMERA_SHOULDER_HELP)),
            ("SLI_MOVIE", Ours(strings::CAMERA_FOV_HELP)),
            ("BTN_ADVANCED", Ours(strings::CAMERA_PRESET_HELP)),
        ],
    },
    // KOTOR 2's feedback options, a check box for each in its list. The
    // description box tells the row last pointed at, and Default puts back
    // KOTOR 2's defaults.
    Spec {
        name: feedback::PAGE,
        layout: "optfeedback",
        roles: &[
            ("LB_OPTIONS", List(&FEEDBACK)),
            ("BTN_DEFAULT", Defaults),
            ("BTN_BACK", Back),
        ],
        first: "LB_OPTIONS",
        help: &[],
    },
];

/// The Interface page's rows: the menu width, whether pictures keep their
/// shape, the text size, the text scale, the notifications in the corner,
/// and the target block at the top centre. Each one is off or at KOTOR 2's
/// value while its setting is unset.
const INTERFACE: [Line; 6] = [
    stepped(
        strings::MENU_WIDTH,
        strings::MENU_WIDTH_HELP,
        MenuWidth::SETTING,
        Values::Named(MENU_WIDTHS),
    ),
    ticked_by(
        IMAGE_ASPECT,
        strings::IMAGE_ASPECT,
        strings::IMAGE_ASPECT_HELP,
    ),
    stepped(
        strings::TEXT_SIZE,
        strings::TEXT_SIZE_HELP,
        SmallFonts::SETTING,
        Values::Named(TEXT_SIZES),
    ),
    stepped(
        strings::TEXT_SCALE,
        strings::TEXT_SCALE_HELP,
        TextScale::SETTING,
        Values::Percents(&TextScale::PERCENTS, TextScale::DEFAULT),
    ),
    ticked_by(
        CORNER_NOTICES,
        strings::CORNER_NOTICES,
        strings::CORNER_NOTICES_HELP,
    ),
    ticked_by(TARGET_TOP, strings::TARGET_TOP, strings::TARGET_TOP_HELP),
];

/// The setting that turns aim assist on or off (`game::aim_assist`). It is
/// on while unset.
pub const AIM_ASSIST: &str = "pad.aim_assist";

/// The setting of the controller page's "Toggle crouch": `true` when the
/// pad's Crouch chord toggles crouching (`game::pad::PadFeel::crouch_toggle`),
/// `false` (the default) when it crouches while held.
pub const CROUCH_TOGGLE: &str = "pad.toggle_crouch";
/// Aim assist's tuning settings (`game::aim_assist::AimAssistTune`).
/// The setting of aim assist's preset (`game::aim_assist::PRESET`).
pub const AIM_PRESET: &str = "aim_assist.preset";
pub const AIM_HIP_RANGE: &str = "aim_assist.hip_range";
pub const AIM_ADS_RANGE: &str = "aim_assist.ads_range";
pub const AIM_INNER_CONE: &str = "aim_assist.inner_cone";
/// The hip's outer cone, friction and rotational assist, then the sights'. The
/// inner cone is the sights' alone (their snap's). Rotational assist keeps
/// its settings' first names (magnetism), so saved values still read.
pub const AIM_OUTER_CONE: &str = "aim_assist.outer_cone";
pub const AIM_HIP_FRICTION: &str = "aim_assist.hip_friction";
pub const AIM_HIP_ROTATIONAL: &str = "aim_assist.hip_magnetism";
pub const AIM_ADS_OUTER_CONE: &str = "aim_assist.ads_outer_cone";
pub const AIM_FRICTION: &str = "aim_assist.friction";
pub const AIM_ROTATIONAL: &str = "aim_assist.magnetism";
pub const AIM_SNAP: &str = "aim_assist.snap";
/// The farthest an enemy can be for the aim down sights snap
/// (`game::aim_assist::SNAP_RANGE`, metres). 30 is the default.
pub const AIM_SNAP_RANGE: &str = "aim_assist.snap_range";
/// How hard the aim down sights snap draws the view onto an enemy
/// (`game::aim_assist::SNAP_STRENGTH`, 0 to 1). 0 (off) is the default, and 1
/// puts the view on the enemy at once.
pub const AIM_SNAP_STRENGTH: &str = "aim_assist.snap_strength";
pub const AIM_HEAD_BIAS: &str = "aim_assist.head_bias";
pub const AIM_DEBUG: &str = "aim_assist.debug";
/// What aim assist helps (`game::aim_assist::APPLIES`): any mix of a blaster,
/// a held Force power and a melee weapon. `all` (all three) is the
/// default; `AIM_APPLIES_TO` lists every choice.
pub const AIM_APPLIES: &str = "aim_assist.applies";
/// The tier a held Force power is helped at (`game::aim_assist::FORCE_LEVEL`):
/// `hip` (the default) or `ads`.
pub const AIM_FORCE_LEVEL: &str = "aim_assist.force_level";

/// The choices of "Aim assist applies to". All (a blaster, the Force and
/// melee) is the default.
const AIM_APPLIES_TO: &[(&str, &str)] = &[
    ("all", strings::AIM_APPLIES_ALL),
    ("both", strings::AIM_APPLIES_BOTH),
    ("blaster_melee", strings::AIM_APPLIES_BLASTER_MELEE),
    ("force_melee", strings::AIM_APPLIES_FORCE_MELEE),
    ("blaster", strings::AIM_APPLIES_BLASTER),
    ("force", strings::AIM_APPLIES_FORCE),
    ("melee", strings::AIM_APPLIES_MELEE),
];

/// The tiers of "Force Aim Assist Level". Hipfire is the default and comes
/// first.
const AIM_FORCE_LEVELS: &[(&str, &str)] = &[
    ("hip", strings::AIM_FORCE_LEVEL_HIP),
    ("ads", strings::AIM_FORCE_LEVEL_ADS),
];

/// The hipfire ranges offered (metres). 10 is the default.
const AIM_HIP_RANGES: &[(&str, &str)] = &[
    ("5", "5 meters"),
    ("8", "8 meters"),
    ("10", "10 meters"),
    ("12", "12 meters"),
    ("15", "15 meters"),
    ("20", "20 meters"),
];

/// The aim down sights ranges offered (metres). 50 is the default.
const AIM_ADS_RANGES: &[(&str, &str)] = &[
    ("15", "15 meters"),
    ("20", "20 meters"),
    ("25", "25 meters"),
    ("30", "30 meters"),
    ("40", "40 meters"),
    ("50", "50 meters"),
];

/// The inner cones offered (degrees). 4 is the default.
const AIM_INNER_CONES: &[(&str, &str)] = &[
    ("1", "1 degree"),
    ("2", "2 degrees"),
    ("3", "3 degrees"),
    ("4", "4 degrees"),
    ("5", "5 degrees"),
    ("6", "6 degrees"),
];

/// The outer cones offered (degrees). 12 is the hip's default and 8 the
/// sights'.
const AIM_OUTER_CONES: &[(&str, &str)] = &[
    ("5", "5 degrees"),
    ("6", "6 degrees"),
    ("7", "7 degrees"),
    ("8", "8 degrees"),
    ("10", "10 degrees"),
    ("12", "12 degrees"),
    ("15", "15 degrees"),
    ("20", "20 degrees"),
];

/// The friction offered: the stick's speed over an enemy, as a share of
/// its usual speed. 60% is the sights' default and 75% the hip's, and 100%
/// is no friction.
const AIM_FRICTIONS: &[(&str, &str)] = &[
    ("0.4", "40%"),
    ("0.5", "50%"),
    ("0.6", "60%"),
    ("0.65", "65%"),
    ("0.7", "70%"),
    ("0.75", "75%"),
    ("0.85", "85%"),
    ("1", strings::OFF),
];

/// The rotational assist offered. 35% is the sights' default and 20% the hip's.
const AIM_ROTATIONALS: &[(&str, &str)] = &[
    ("0", strings::OFF),
    ("0.15", "15%"),
    ("0.2", "20%"),
    ("0.25", "25%"),
    ("0.35", "35%"),
    ("0.5", "50%"),
    ("0.75", "75%"),
    ("1", "100%"),
];

/// The aim down sights snap ranges offered (metres). 30 is the default.
const AIM_SNAP_RANGES: &[(&str, &str)] = &[
    ("10", "10 meters"),
    ("15", "15 meters"),
    ("20", "20 meters"),
    ("25", "25 meters"),
    ("30", "30 meters"),
    ("40", "40 meters"),
    ("50", "50 meters"),
];

/// The strengths of the aim down sights snap offered, as the share of the
/// way to the enemy it closes. Off is the default, and 100% puts the view on
/// the enemy at once.
const AIM_SNAP_STRENGTHS: &[(&str, &str)] = &[
    ("0", strings::OFF),
    ("0.1", "10%"),
    ("0.2", "20%"),
    ("0.3", "30%"),
    ("0.4", "40%"),
    ("0.5", "50%"),
    ("0.6", "60%"),
    ("0.7", "70%"),
    ("0.8", "80%"),
    ("0.9", "90%"),
    ("0.95", "95%"),
    ("0.99", "99%"),
    ("1", strings::AIM_SNAP_INSTANT),
];

/// The lengths of the aim down sights snap offered (seconds). 0.25 is the
/// default.
const AIM_SNAPS: &[(&str, &str)] = &[
    ("0", strings::OFF),
    ("0.15", "0.15 seconds"),
    ("0.2", "0.20 seconds"),
    ("0.25", "0.25 seconds"),
];

/// The aim points offered, from the chest (0) to the head (1). The chest is
/// the default.
const AIM_HEAD_BIASES: &[(&str, &str)] = &[
    ("0", "Chest"),
    ("0.25", "Upper chest"),
    ("0.5", "Neck"),
    ("0.75", "Chin"),
    ("1", "Head"),
];

/// The Aim Assist Tuning page's rows, which the controller page's Aim
/// Assist Tuning button opens: the preset, what it applies to, the Force's
/// tier, the ranges, the cones, friction, rotational assist,
/// the snap's strength, its length and its range, the aim point and the debug drawing.
/// Aim assist's presets. Default is the default; Custom is what the tuning
/// reads as when it matches none, and choosing it changes nothing.
const AIM_PRESETS: &[(&str, &str)] = &[
    ("default", strings::AIM_PRESET_DEFAULT),
    ("cod", strings::AIM_PRESET_COD),
    ("high", strings::AIM_PRESET_HIGH),
    ("low", strings::AIM_PRESET_LOW),
    ("sensitivity", strings::AIM_PRESET_SENSITIVITY),
    ("custom", strings::AIM_PRESET_CUSTOM),
];

/// The Aim Assist Tuning page's rows. Its Hip Fire and Aim Down Sights rows
/// open each tier's own page (`AIM_HIP`, `AIM_ADS`).
const AIM_ASSIST_TUNING: [Line; 7] = [
    stepped_with_arrows(
        strings::AIM_PRESET,
        strings::AIM_PRESET_HELP,
        AIM_PRESET,
        Values::Choice(AIM_PRESETS, "default"),
    ),
    stepped_with_arrows(
        strings::AIM_APPLIES,
        strings::AIM_APPLIES_HELP,
        AIM_APPLIES,
        Values::Choice(AIM_APPLIES_TO, "all"),
    ),
    stepped_with_arrows(
        strings::AIM_FORCE_LEVEL,
        strings::AIM_FORCE_LEVEL_HELP,
        AIM_FORCE_LEVEL,
        Values::Choice(AIM_FORCE_LEVELS, "hip"),
    ),
    stepped_with_arrows(
        strings::AIM_POINT,
        strings::AIM_POINT_HELP,
        AIM_HEAD_BIAS,
        Values::Choice(AIM_HEAD_BIASES, "0"),
    ),
    Line {
        name: Ours(strings::AIM_HIP_PAGE),
        help: Ours(strings::AIM_HIP_PAGE_HELP),
        kind: LineKind::Open("options_aim_hip"),
    },
    Line {
        name: Ours(strings::AIM_ADS_PAGE),
        help: Ours(strings::AIM_ADS_PAGE_HELP),
        kind: LineKind::Open("options_aim_ads"),
    },
    ticked_by(AIM_DEBUG, strings::AIM_DEBUG, strings::AIM_DEBUG_HELP),
];

/// The Hip Fire page's rows: the hip's range, outer cone, friction and
/// rotational assist.
const AIM_HIP: [Line; 4] = [
    stepped_with_arrows(
        strings::AIM_HIP_RANGE,
        strings::AIM_HIP_RANGE_HELP,
        AIM_HIP_RANGE,
        Values::Choice(AIM_HIP_RANGES, "10"),
    ),
    stepped_with_arrows(
        strings::AIM_OUTER_CONE,
        strings::AIM_OUTER_CONE_HELP,
        AIM_OUTER_CONE,
        Values::Choice(AIM_OUTER_CONES, "12"),
    ),
    stepped_with_arrows(
        strings::AIM_FRICTION,
        strings::AIM_HIP_FRICTION_HELP,
        AIM_HIP_FRICTION,
        Values::Choice(AIM_FRICTIONS, "0.75"),
    ),
    stepped_with_arrows(
        strings::AIM_ROTATIONAL,
        strings::AIM_HIP_ROTATIONAL_HELP,
        AIM_HIP_ROTATIONAL,
        Values::Choice(AIM_ROTATIONALS, "0.2"),
    ),
];

/// The Aim Down Sights page's rows: the sights' range, cones, friction and
/// rotational assist, then their snap.
const AIM_ADS: [Line; 8] = [
    stepped_with_arrows(
        strings::AIM_ADS_RANGE,
        strings::AIM_ADS_RANGE_HELP,
        AIM_ADS_RANGE,
        Values::Choice(AIM_ADS_RANGES, "50"),
    ),
    stepped_with_arrows(
        strings::AIM_INNER_CONE,
        strings::AIM_INNER_CONE_HELP,
        AIM_INNER_CONE,
        Values::Choice(AIM_INNER_CONES, "4"),
    ),
    stepped_with_arrows(
        strings::AIM_OUTER_CONE,
        strings::AIM_ADS_OUTER_CONE_HELP,
        AIM_ADS_OUTER_CONE,
        Values::Choice(AIM_OUTER_CONES, "8"),
    ),
    stepped_with_arrows(
        strings::AIM_FRICTION,
        strings::AIM_FRICTION_HELP,
        AIM_FRICTION,
        Values::Choice(AIM_FRICTIONS, "0.6"),
    ),
    stepped_with_arrows(
        strings::AIM_ROTATIONAL,
        strings::AIM_ROTATIONAL_HELP,
        AIM_ROTATIONAL,
        Values::Choice(AIM_ROTATIONALS, "0.35"),
    ),
    stepped_with_arrows(
        strings::AIM_SNAP_STRENGTH,
        strings::AIM_SNAP_STRENGTH_HELP,
        AIM_SNAP_STRENGTH,
        Values::Choice(AIM_SNAP_STRENGTHS, "0"),
    ),
    stepped_with_arrows(
        strings::AIM_SNAP,
        strings::AIM_SNAP_HELP,
        AIM_SNAP,
        Values::Choice(AIM_SNAPS, "0.25"),
    ),
    stepped_with_arrows(
        strings::AIM_SNAP_RANGE,
        strings::AIM_SNAP_RANGE_HELP,
        AIM_SNAP_RANGE,
        Values::Choice(AIM_SNAP_RANGES, "30"),
    ),
];

/// The Health Screen Effects page's rows, which the camera page's Health
/// Screen Effects button opens: the low health vignette, the medpac and
/// stim effect and the Force Heal effect, all on while unset.
const HEALTH_FX: [Line; 3] = [
    ticked_on_by(
        crate::draw::LOW_HEALTH_VIGNETTE,
        strings::LOW_HEALTH_VIGNETTE,
        strings::LOW_HEALTH_VIGNETTE_HELP,
    ),
    ticked_on_by(
        crate::draw::STIM_EFFECT,
        strings::STIM_EFFECT,
        strings::STIM_EFFECT_HELP,
    ),
    ticked_on_by(
        crate::draw::FORCE_VIGNETTE,
        strings::FORCE_VIGNETTE,
        strings::FORCE_VIGNETTE_HELP,
    ),
];

/// The Reticle Settings page's rows, which the camera page's Reticle
/// Settings button opens. The first row is Interaction Stepping (on while
/// unset). Next come the interaction reticle round a target that is not
/// hostile (on while unset), how it is drawn (`INTERACT_RETICLE_STYLES`,
/// Vanilla while unset). Then come the interaction reticle round a hostile target (off while unset), how it is
/// drawn (`ENEMY_RETICLE_STYLES`, Vanilla while unset), how the one locked
/// onto is drawn (`LOCK_RETICLE_STYLES`, Dot while unset). The off-screen arrow
/// shows with each reticle, needing no row of its own. The
/// last rows say whether the crosshair shows with the weapons away, a melee
/// weapon, a blaster, a blaster aimed down its sights, a Force power under
/// way and a grenade (`draw::RETICLES`, whose defaults these rows show
/// while unset).
const RETICLES: [Line; 13] = [
    ticked_on_by(
        INTERACTION_STEPPING,
        strings::INTERACTION_STEPPING,
        strings::INTERACTION_STEPPING_HELP,
    ),
    ticked_on_by(
        INTERACT_RETICLE,
        strings::INTERACT_RETICLE,
        strings::INTERACT_RETICLE_HELP,
    ),
    stepped(
        strings::INTERACT_RETICLE_STYLE,
        strings::INTERACT_RETICLE_STYLE_HELP,
        INTERACT_RETICLE_STYLE,
        Values::Named(INTERACT_RETICLE_STYLES),
    ),
    ticked_by(
        ENEMY_RETICLE,
        strings::ENEMY_RETICLE,
        strings::ENEMY_RETICLE_HELP,
    ),
    stepped(
        strings::ENEMY_RETICLE_STYLE,
        strings::ENEMY_RETICLE_STYLE_HELP,
        ENEMY_RETICLE_STYLE,
        Values::Named(ENEMY_RETICLE_STYLES),
    ),
    stepped(
        strings::LOCK_RETICLE_STYLE,
        strings::LOCK_RETICLE_STYLE_HELP,
        LOCK_RETICLE_STYLE,
        Values::Choice(LOCK_RETICLE_STYLES, "dot"),
    ),
    ticked_by(
        RETICLE_AWAY,
        strings::RETICLE_AWAY,
        strings::RETICLE_AWAY_HELP,
    ),
    ticked_by(
        RETICLE_MELEE,
        strings::RETICLE_MELEE,
        strings::RETICLE_MELEE_HELP,
    ),
    ticked_on_by(
        RETICLE_BLASTER,
        strings::RETICLE_BLASTER,
        strings::RETICLE_BLASTER_HELP,
    ),
    ticked_on_by(
        RETICLE_BLASTER_ADS,
        strings::RETICLE_BLASTER_ADS,
        strings::RETICLE_BLASTER_ADS_HELP,
    ),
    ticked_by(
        RETICLE_FORCE,
        strings::RETICLE_FORCE,
        strings::RETICLE_FORCE_HELP,
    ),
    ticked_on_by(
        RETICLE_GRENADE,
        strings::RETICLE_GRENADE,
        strings::RETICLE_GRENADE_HELP,
    ),
    ticked_on_by(
        RETICLE_FIRST_PERSON,
        strings::RETICLE_FIRST_PERSON,
        strings::RETICLE_FIRST_PERSON_HELP,
    ),
];

/// The key of Sharpening (`game::sharpen`): the strength from 0 to 1, 0.35
/// while unset.
pub const SHARPENING: &str = "display.sharpening";

/// The key of "Join nearby conversations" (`game::dialogue_view`): `true`
/// or `false`, true while unset.
pub const JOIN_TALKS: &str = "game.join_talks";

/// The key of the lobby's Cheats row: who may use the console's commands
/// that change the game in co-op (`sim::cheats::Rule`), and its default.
pub const CHEATS: &str = "game.cheats";
pub const CHEATS_DEFAULT: &str = "host";

/// The Cheats row's values, as the settings file names them.
pub const CHEAT_RULES: &[(&str, &str)] = &[
    ("off", strings::CHEATS_OFF),
    ("host", strings::CHEATS_HOST),
    ("all", strings::CHEATS_ALL),
];

/// The key of the host's "Show chosen replies" (`game::lobby_host`): `true`
/// or `false`, true while unset.
pub const SHOW_REPLIES: &str = "game.show_replies";

/// The key of "Aim down the sights" (`game::fp_hands::sights_on`): `true`
/// or `false`, true while unset.
pub const AIM_SIGHTS: &str = "game.aim_sights";

/// The persisted setting key for first-person single-pistol grip
/// (`game::fp_hands::pistol_grip`): `two` or `one`, one while unset.
/// Toggled in play via the Saber style / pistol grip key (`game::grip_view`).
pub const PISTOL_GRIP: &str = "game.pistol_hip_hands";

/// The key of "Automatic low ready" (`game::fp_hands::low_ready_after_ms`):
/// how many seconds a player's own gun waits, out of a fight, before it goes
/// to the low ready by itself, or `off` (`LOW_READY_TIMES`). It is 4 while
/// unset.
pub const LOW_READY_AUTO: &str = "game.low_ready_after";
/// The values of that row, in the order the row steps through them.
pub const LOW_READY_TIMES: &[(&str, &str)] = &[
    ("4", strings::LOW_READY_4),
    ("6", strings::LOW_READY_6),
    ("8", strings::LOW_READY_8),
    ("10", strings::LOW_READY_10),
    ("off", strings::LOW_READY_OFF),
];

/// The combat page's rows: the saber rules a session played here plays by,
/// the three duel options, the hilts KOTOR's single- and double-bladed
/// lightsabers are drawn with, whether characters use Movie Duels' stances,
/// the damage the party and the enemies take, whether the player joins
/// nearby conversations in co-op, how often lightsaber kills dismember,
/// whether heavy dismemberments freeze the action for a moment, whether
/// perfect blocks and dismemberments shake the camera, whether Aim raises a
/// gun to the eye in first person, and how long a gun waits before it goes to
/// the low ready by itself. Each one is off or at its first value while its
/// setting is unset, the damage rows at 100%. Joining nearby conversations,
/// the stances, the dismemberment hit-stop, the camera shake and aiming down
/// the sights are on. All fifteen are kjk's own. KOTOR 2 has no such options. The rows with choices of Movie
/// Duels' own are greyed or offer fewer values without it installed
/// (`JA_OWN`). The combat rules' row is greyed while a session runs
/// (`FIXED_IN_SESSION`). Targeted blocks are switched off, so the page has
/// no row for them (`Settings::targeted_blocks`).
const DISMEMBERMENT_VALUES: &[(&str, &str)] = &[
    ("full", strings::DISMEMBERMENT_FULL),
    ("classic", strings::DISMEMBERMENT_CLASSIC),
    ("off", strings::DISMEMBERMENT_OFF),
];

const SABERS: [Line; 15] = [
    stepped(
        strings::SABER_RULES,
        strings::SABER_RULES_HELP,
        SABER_RULES_KEY,
        Values::Named(SABER_RULES),
    ),
    ticked_by(
        "game.duel_bars",
        strings::DUEL_BARS,
        strings::DUEL_BARS_HELP,
    ),
    ticked_by(
        "game.duel_warning",
        strings::DUEL_WARNING,
        strings::DUEL_WARNING_HELP,
    ),
    ticked_by(
        "game.duel_slow_motion",
        strings::DUEL_SLOW_MOTION,
        strings::DUEL_SLOW_MOTION_HELP,
    ),
    stepped(
        strings::HILT,
        strings::HILT_HELP,
        "saber.hilt.single",
        Values::Named(HILTS),
    ),
    stepped(
        strings::STAFF,
        strings::STAFF_HELP,
        "saber.hilt.double",
        Values::Named(STAFFS),
    ),
    ticked_on_by(
        "game.stance_sets",
        strings::STANCE_SETS,
        strings::STANCE_SETS_HELP,
    ),
    stepped_with_arrows(
        strings::DAMAGE_PARTY,
        strings::DAMAGE_PARTY_HELP,
        DAMAGE_PARTY,
        Values::Percents(&DAMAGE_PERCENTS, DAMAGE_NORMAL),
    ),
    stepped_with_arrows(
        strings::DAMAGE_ENEMIES,
        strings::DAMAGE_ENEMIES_HELP,
        DAMAGE_ENEMIES,
        Values::Percents(&DAMAGE_PERCENTS, DAMAGE_NORMAL),
    ),
    ticked_on_by(JOIN_TALKS, strings::JOIN_TALKS, strings::JOIN_TALKS_HELP),
    stepped(
        strings::DISMEMBERMENT,
        strings::DISMEMBERMENT_HELP,
        "game.dismemberment",
        Values::Named(DISMEMBERMENT_VALUES),
    ),
    ticked_on_by(
        "game.dismember_hitstop",
        strings::DISMEMBER_HITSTOP,
        strings::DISMEMBER_HITSTOP_HELP,
    ),
    ticked_on_by(
        "game.camera_shake",
        strings::CAMERA_SHAKE,
        strings::CAMERA_SHAKE_HELP,
    ),
    ticked_on_by(AIM_SIGHTS, strings::AIM_SIGHTS, strings::AIM_SIGHTS_HELP),
    stepped(
        strings::LOW_READY_AUTO,
        strings::LOW_READY_AUTO_HELP,
        LOW_READY_AUTO,
        Values::Named(LOW_READY_TIMES),
    ),
];

/// A stepped row of kjk's own, with its name and its help.
const fn stepped(
    name: &'static str,
    help: &'static str,
    key: &'static str,
    values: Values,
) -> Line {
    Line {
        name: Ours(name),
        help: Ours(help),
        kind: LineKind::Step(key, values, Arrows::None),
    }
}

/// The same, with minus and plus arrows at its ends.
const fn stepped_with_arrows(
    name: &'static str,
    help: &'static str,
    key: &'static str,
    values: Values,
) -> Line {
    Line {
        kind: LineKind::Step(key, values, Arrows::Shown),
        ..stepped(name, help, key, values)
    }
}

/// A check box row of kjk's own, with its name and its help. It is off
/// while its setting is unset (`draw::kjk_option`).
const fn ticked_by(key: &'static str, name: &'static str, help: &'static str) -> Line {
    checkbox(key, name, help, false)
}

/// The same, on while its setting is unset.
const fn ticked_on_by(key: &'static str, name: &'static str, help: &'static str) -> Line {
    checkbox(key, name, help, true)
}

const fn checkbox(
    key: &'static str,
    name: &'static str,
    help: &'static str,
    default: bool,
) -> Line {
    Line {
        name: Ours(name),
        help: Ours(help),
        kind: LineKind::Check {
            key,
            default,
            live: true,
        },
    }
}

/// The Feedback page's rows: KOTOR 2's eight check boxes in its order
/// (`feedback::CHOICES`), each with KOTOR 2's words, help and default.
const FEEDBACK: [Line; feedback::CHOICES.len()] = {
    let mut rows = [feedback_row(&feedback::CHOICES[0]); feedback::CHOICES.len()];
    let mut at = 1;
    while at < rows.len() {
        rows[at] = feedback_row(&feedback::CHOICES[at]);
        at += 1;
    }
    rows
};

const fn feedback_row(choice: &Choice) -> Line {
    Line {
        name: Told(choice.name),
        help: Told(choice.help),
        kind: LineKind::Check {
            key: choice.key,
            default: choice.default,
            live: choice.live,
        },
    }
}

/// A list page with one row of each kind, for the probes
/// (`probes::menus::option_list_rows`). No menu opens it, because no page
/// of the game has an open row or a stepped row named by KOTOR 2's talk
/// table yet. Its rows are KOTOR 2's "Tutorial Popups" check box, a
/// stepped row under KOTOR 2's "Mini Map" words, and a row that opens the
/// sound page.
const SAMPLE: Spec = Spec {
    name: "options_list_sample",
    layout: "optfeedback",
    roles: &[
        (
            "LB_OPTIONS",
            List(&[
                feedback_row(&feedback::CHOICES[1]),
                Line {
                    name: Told(feedback::CHOICES[3].name),
                    help: Told(feedback::CHOICES[3].help),
                    kind: LineKind::Step(
                        SmallFonts::SETTING,
                        Values::Named(TEXT_SIZES),
                        Arrows::None,
                    ),
                },
                Line {
                    name: Ours(strings::CAMERA),
                    help: Ours(strings::CAMERA_HELP),
                    kind: LineKind::Open("options_sound"),
                },
            ]),
        ),
        ("BTN_BACK", Back),
    ],
    first: "LB_OPTIONS",
    help: &[],
};

/// The probes' list page (`SAMPLE`).
pub fn sample_list(vm: &ViewModel) -> Box<dyn Screen> {
    opened(&SAMPLE, vm)
}

/// The page named `name`, its settings as `vm` has them now.
/// Each setting a page's list rows step through, for checks against the
/// game's own settings: its key, the values the row offers, and the value
/// it shows while the setting is unset (none for a check box). A page
/// with no list gives none.
pub fn page_rows(name: &str) -> Vec<(&'static str, Vec<&'static str>, Option<&'static str>)> {
    let Some(spec) = PAGES.iter().find(|spec| spec.name == name) else {
        return Vec::new();
    };
    spec.roles
        .iter()
        .filter_map(|(_, role)| match role {
            Role::List(lines) => Some(*lines),
            _ => None,
        })
        .flatten()
        .filter_map(|line| match line.kind {
            LineKind::Check { key, .. } => Some((key, vec!["true", "false"], None)),
            LineKind::Step(key, values, _) => Some(match values {
                Values::Named(choices) => {
                    (key, choices.iter().map(|(value, _)| *value).collect(), None)
                }
                Values::Choice(choices, unset) => (
                    key,
                    choices.iter().map(|(value, _)| *value).collect(),
                    Some(unset),
                ),
                Values::Percents(values, unset) => (key, values.to_vec(), Some(unset)),
                _ => (key, Vec::new(), None),
            }),
            LineKind::Open(_) => None,
        })
        .collect()
}

pub fn page(name: &str, vm: &ViewModel) -> Option<Box<dyn Screen>> {
    let spec = PAGES.iter().find(|page| page.name == name)?;
    Some(opened(spec, vm))
}

/// The page `spec` describes, its settings as `vm` has them now.
fn opened(spec: &'static Spec, _vm: &ViewModel) -> Box<dyn Screen> {
    Box::new(Page {
        spec,
        focus: None,
        row: 0,
        part: 0,
    })
}

/// Whether `line` is currently greyed/disabled and cannot be changed.
fn row_greyed(vm: &ViewModel, line: &Line) -> bool {
    match line.kind {
        LineKind::Open(_) => false,
        LineKind::Check { live: false, .. } => true,
        _ => {
            line.kind.key().is_some_and(|key| without_ja(vm, key))
                || line.kind.needs_movie_duels(vm)
                || line.kind.fixed(vm)
        }
    }
}

impl Page {
    /// What the control `tag` does. A role grayed by a setting
    /// (`Unless`) is the role it grays (`gated` says when it is grayed).
    fn role(&self, tag: &str) -> Option<Role> {
        self.spec
            .roles
            .iter()
            .find(|(control, _)| *control == tag)
            .map(|(_, role)| match role {
                Unless(_, _, role) => **role,
                role => *role,
            })
    }

    /// Whether the control `tag` is grayed by its setting (`Unless`).
    fn gated(&self, tag: &str, vm: &ViewModel) -> bool {
        self.spec.roles.iter().any(|(control, role)| {
            *control == tag && matches!(role, Unless(key, default, _) if set_or(vm, key, *default))
        })
    }

    /// The page's list of option rows, if it has one: its tag and its rows.
    fn list(&self) -> Option<(&'static str, &'static [Line])> {
        self.spec.roles.iter().find_map(|(tag, role)| match role {
            List(lines) => Some((*tag, *lines)),
            _ => None,
        })
    }

    /// The description box's words for the focused control. On a page with
    /// a list of option rows, they are the help of the row last pointed at,
    /// whatever has the focus, as KOTOR 2 sets them only when the pointer
    /// or the cursor comes to a row. A row with choices of Movie Duels' own
    /// first says that they need it, while it is not installed. The saber
    /// rules' row first says that they are chosen before a game starts,
    /// while a session runs.
    fn help(&self, vm: &ViewModel) -> ControlState {
        if let Some(line) = self.list().and_then(|(_, lines)| lines.get(self.row)) {
            // The hilts keep KOTOR's and JA's own: only Movie Duels' need it.
            let needs = (line.kind.key())
                .filter(|key| without_ja(vm, key))
                .map(|_| "Requires Jedi Academy. Classic KOTOR combat does not use this option.")
                .or_else(|| {
                    (line.kind.key())
                        .filter(|key| without_movie_duels(vm, key))
                        .map(|key| match key.starts_with("saber.hilt.") {
                            _ if vm.movie_duels_incomplete => strings::MOVIE_DUELS_INCOMPLETE,
                            true => strings::MOVIE_DUELS_HILTS,
                            false => strings::NEEDS_MOVIE_DUELS,
                        })
                });
            let needs = (line.kind.key())
                .and_then(|key| session_note(vm, key))
                .or(needs);
            return line.help.state_after(needs, vm);
        }
        let focus = self.focus.as_deref();
        self.spec
            .help
            .iter()
            .find(|(tag, _)| Some(*tag) == focus)
            .map_or(ControlState::default(), |(_, help)| help.state(vm))
    }

    /// The row `index` of the list `list` activated, or stepped `back` by
    /// the Left key. A check box turns over, a stepped row goes to its next
    /// or its last value and wraps, and an open row opens its page. A
    /// greyed row does nothing, and Left does nothing but on a stepped row.
    /// A stepped row passes the values that are not offered (`offered`).
    /// Returns whether the row did something.
    fn act(
        &self,
        list: &str,
        index: usize,
        back: bool,
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) -> bool {
        let Some(List(lines)) = self.role(list) else {
            return false;
        };
        let Some(line) = lines.get(index) else {
            return false;
        };
        if row_greyed(vm, line) {
            return false;
        }
        match line.kind {
            LineKind::Check {
                key,
                default,
                live: true,
            } if !back => {
                let now = set_or(vm, key, default);
                out.push(Intent::Setting(key.into(), (!now).to_string()));
            }
            LineKind::Step(key, values, _) => {
                let Some(next) = values.stepped(vm, key, back) else {
                    return false;
                };
                out.push(Intent::Setting(key.into(), values.value(next).into()));
            }
            LineKind::Open(screen) if !back => out.push(Intent::Open(screen)),
            _ => return false,
        }
        true
    }

    /// The row last pointed at activated or stepped by a key (`act`). A
    /// click is heard when the row did something, as a pointer's click on
    /// the row is heard.
    fn act_heard(&self, list: &str, back: bool, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let mut raised = Vec::new();
        let acted = self.act(list, self.row, back, vm, &mut raised);
        if acted {
            out.push(Intent::Sound(GuiSound::Clicked));
            out.append(&mut raised);
        }
        acted
    }
}

impl Help {
    /// These words as a control's state. Words of ours name an action in
    /// braces where they mean its key (`key_mapping::with_bindings`).
    fn state(self, vm: &ViewModel) -> ControlState {
        self.state_after(None, vm)
    }

    /// The same, with `first` in a paragraph of its own before words of
    /// ours.
    fn state_after(self, first: Option<&str>, vm: &ViewModel) -> ControlState {
        let first = first.map_or(String::new(), |first| format!("{first}\n\n"));
        match self {
            Told(strref) => ControlState {
                strref: Some(strref),
                skin_strref: true,
                ..ControlState::default()
            },
            Ours(words) => ControlState {
                text: Some(strings::bytes(&format!(
                    "{first}{}",
                    key_mapping::with_bindings(words, vm)
                ))),
                ..ControlState::default()
            },
        }
    }
}

/// A slider's setting as the game reads it (`Settings::fraction`): a
/// value that is no number, or NaN, at the slider's default (halfway for
/// Look Speed, full for a sound, else 0), and the rest kept between its ends. A
/// slider stepped from a NaN would stay NaN, and one past its end would
/// draw its thumb outside the bar.
fn number(vm: &ViewModel, key: &str) -> f32 {
    let default = match key {
        "pad.sensitivity" => 0.5,
        _ if key.starts_with("sound.") => 1.0,
        _ => 0.0,
    };
    vm.settings
        .get(key)
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|value| !value.is_nan())
        .unwrap_or(default)
        .clamp(0.0, 1.0)
}

/// Whether the check box of `key` is ticked, as the game reads the setting:
/// Vibration and Aim Assist are on unless set to `false` (a hand-edited
/// `True` or `1` too, or none), the rest only when set to `true`. Ticked
/// only at `true`, those two showed off while the pad still shook and aim
/// assist still helped.
fn on(vm: &ViewModel, key: &str) -> bool {
    let unless_false = ["pad.rumble", AIM_ASSIST].contains(&key);
    match vm.settings.get(key) {
        Some(value) if unless_false => value != "false",
        Some(value) => value == "true",
        None => unless_false,
    }
}

/// Whether the setting `key` is on. `true` and `false` say so. Any other
/// value, or none, gives `default`. A value a running session keeps is the
/// session's (`kept_by_session`).
pub(crate) fn set_or(vm: &ViewModel, key: &str, default: bool) -> bool {
    let value = kept_by_session(vm, key).or_else(|| vm.settings.get(key).map(String::as_str));
    match value {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

/// A list's rows as it shows them. A check box row has its words and its
/// box, ticked while its option is on. It is greyed, and shows its default,
/// while kjk does not do the option. A stepped row has its name and its
/// chosen value, and an open row its words. Neither has a box. A row that
/// does nothing without Movie Duels installed is greyed too
/// (`LineKind::needs_movie_duels`): its box is empty, or it shows the one
/// value offered.
fn list_rows(vm: &ViewModel, lines: &[Line]) -> ListView {
    let named = |name: Help, value: Option<String>| match (name, value) {
        (Told(strref), value) => Row {
            told: Some(strref),
            value: value.map(|value| strings::bytes(&value)),
            ..Row::default()
        },
        (Ours(name), Some(value)) => Row {
            text: strings::option(name, &value),
            ..Row::default()
        },
        (Ours(name), None) => Row {
            text: strings::bytes(name),
            ..Row::default()
        },
    };
    let row = |line: &Line| match line.kind {
        LineKind::Check { .. } if line.kind.needs_movie_duels(vm) => Row {
            look: Look {
                greyed: true,
                ..Look::default()
            },
            ..named(line.name, None)
        },
        LineKind::Check { key, default, live } => Row {
            checked: if live {
                set_or(vm, key, default)
            } else {
                default
            },
            look: Look {
                greyed: row_greyed(vm, line),
                ..Look::default()
            },
            ..named(line.name, None)
        },
        LineKind::Step(key, values, arrows) => Row {
            look: Look {
                unmarked: true,
                greyed: row_greyed(vm, line),
                ..Look::default()
            },
            arrows: arrows == Arrows::Shown,
            ..named(line.name, Some(values.shown(vm, key)))
        },
        LineKind::Open(_) => Row {
            look: Look {
                unmarked: true,
                ..Look::default()
            },
            ..named(line.name, None)
        },
    };
    ListView {
        rows: lines.iter().map(row).collect(),
        ..ListView::default()
    }
}

/// The rows of list `tag` made as tall as the layout's row times the text
/// size, as KOTOR 2 makes an options list's rows (`Page::fit_read`).
pub(crate) fn fit_rows(gui: &mut fmt_odyssey::gui::Gui, textures: &mut dyn Textures, tag: &str) {
    // The sizing's text counts layout pixels to a font pixel, and its
    // pixel counts layout pixels to a physical pixel. So the text size is
    // the one divided by the other.
    let sizing = textures.sizing();
    let size = sizing.text / sizing.pixel.max(f32::EPSILON);
    if let Some(proto) = gui
        .controls
        .iter_mut()
        .find(|control| control.tag == tag)
        .and_then(|list| list.proto.as_deref_mut())
    {
        proto.extent.height = (proto.extent.height as f32 * size) as i32;
    }
}

/// Where `key`'s value is among `choices` (the first when it is none of
/// them, or when Movie Duels' absence holds it back: what is played then).
/// A value a running session keeps is the session's (`kept_by_session`).
fn chosen(vm: &ViewModel, key: &str, choices: &[(&str, &str)]) -> usize {
    kept_by_session(vm, key)
        .or_else(|| {
            vm.settings
                .get(key)
                .map(String::as_str)
                .filter(|value| movie_duels_offers(vm, key, value))
        })
        .and_then(|value| choices.iter().position(|(choice, _)| *choice == value))
        .unwrap_or(0)
}

/// Where a `Dial`'s value is among `choices`: `default`'s place when it is
/// none of them. A number that is none of them (`0.50` for `0.5`, a hand
/// edit's `212`) is at the choice nearest it, as the game reads the number
/// itself (`game::settings::Settings::pad`), so the row shows what plays.
fn dialled(vm: &ViewModel, key: &str, choices: &[(&str, &str)], default: &str) -> usize {
    let at = |wanted: &str| choices.iter().position(|(choice, _)| *choice == wanted);
    let near = |wanted: &str| {
        let wanted = wanted.parse::<f32>().ok().filter(|n| n.is_finite())?;
        (choices.iter().enumerate())
            .filter_map(|(index, (choice, _))| {
                Some((index, (choice.parse::<f32>().ok()? - wanted).abs()))
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(index, _)| index)
    };
    vm.settings
        .get(key)
        .and_then(|value| at(value).or_else(|| near(value)))
        .or_else(|| at(default))
        .unwrap_or(0)
}

impl Page {
    /// The control `tag`'s look and value, as its role says.
    fn role_state(&self, tag: &str, vm: &ViewModel) -> ControlState {
        match self.role(tag) {
            // The controller menu's Settings tab says Back, as its other
            // tabs do (the graphics page's layout says Close).
            Some(Back) if self.spec.name == super::pad_menu::SETTINGS => ControlState {
                text: Some(strings::bytes(strings::BACK)),
                ..ControlState::default()
            },
            Some(Toggle(key)) => ControlState {
                selected: on(vm, key),
                ..ControlState::default()
            },
            Some(ToggleAs(key, label)) => ControlState {
                selected: on(vm, key),
                text: Some(strings::bytes(label)),
                ..ControlState::default()
            },
            Some(Stepped(key, choices)) => {
                let at = chosen(vm, key, choices);
                ControlState {
                    selected: at != 0,
                    text: Some(strings::bytes(choices[at].1)),
                    ..ControlState::default()
                }
            }
            Some(Slider(key)) => ControlState {
                value: Some(number(vm, key)),
                ..ControlState::default()
            },
            Some(OpenAs(_, label) | Text(label) | Sandbox(label)) => ControlState {
                text: Some(strings::bytes(label)),
                ..ControlState::default()
            },
            // Beside the controller type, in shorter words (`DEVICE_ROW_PAIRED`).
            Some(Cycle(INPUT_DEVICES, _)) if DEVICE_ROW_PAIRED => paired(input_paired(vm)),
            Some(Cycle(key, choices)) => ControlState {
                text: Some(strings::bytes(choices[chosen(vm, key, choices)].1)),
                ..ControlState::default()
            },
            // Beside the input devices, in shorter words and without arrows:
            // Left and Right go between the two (`pair_device_row`).
            Some(Dial(PAD_TYPE, ..)) if DEVICE_ROW_PAIRED => paired(pad_type_paired(vm)),
            // Automatic names the pad in use.
            Some(Dial(PAD_TYPE, ..)) => ControlState {
                text: Some(strings::bytes(&pad_type_words(vm))),
                shorter: pad_type_shorter(vm),
                arrows: true,
                ..ControlState::default()
            },
            Some(Dial(key, choices, default)) => ControlState {
                text: Some(strings::bytes(
                    choices[dialled(vm, key, choices, default)].1,
                )),
                arrows: true,
                ..ControlState::default()
            },
            Some(List(lines)) => ControlState {
                list: Some(list_rows(vm, lines)),
                ..ControlState::default()
            },
            Some(Hidden) => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    /// The `Dial` `tag` stepped down (`back`) or up, stopping at its ends.
    fn dial(&self, tag: &str, back: bool, vm: &ViewModel, out: &mut Vec<Intent>) {
        let Some(Dial(key, choices, default)) = self.role(tag) else {
            return;
        };
        if self.gated(tag, vm) {
            return;
        }
        let at = dialled(vm, key, choices, default);
        let next = if back {
            at.saturating_sub(1)
        } else {
            (at + 1).min(choices.len() - 1)
        };
        if next != at {
            out.push(Intent::Setting(key.into(), choices[next].0.into()));
        }
    }

    /// The control `tag` pressed, as its role says.
    fn press_role(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        match self.role(tag) {
            Some(Toggle(key) | ToggleAs(key, _)) => {
                out.push(Intent::Setting(key.into(), (!on(vm, key)).to_string()));
            }
            Some(Stepped(key, choices)) => {
                // The next value offered (`offered`), wrapping.
                let at = chosen(vm, key, choices);
                let next = (1..choices.len())
                    .map(|steps| (at + steps) % choices.len())
                    .find(|&next| offered(vm, key, choices[next].0))
                    .unwrap_or(at);
                out.push(Intent::Setting(key.into(), choices[next].0.into()));
            }
            Some(Cycle(key, choices)) => {
                let mut next = chosen(vm, key, choices);
                for _ in 0..choices.len() {
                    next = (next + 1) % choices.len();
                    if offered(vm, key, choices[next].0) {
                        break;
                    }
                }
                out.push(Intent::Setting(key.into(), choices[next].0.into()));
            }
            Some(Dial(key, choices, default)) => {
                let next = (dialled(vm, key, choices, default) + 1) % choices.len();
                out.push(Intent::Setting(key.into(), choices[next].0.into()));
            }
            Some(Open(screen) | OpenAs(screen, _)) => {
                // The controller menu notes the bindings it opens with, so
                // that it knows whether they changed (`pad_unsaved`).
                if screen == super::pad_menu::LAYOUT {
                    out.push(super::pad_unsaved::snapshot());
                }
                // The controller menu and Mouse and Keyboard open on the
                // tab last open.
                // The controller menu says once which actions an update
                // left without a button (`pad_menu::UNBOUND_NOTICE`).
                let controller = screen == super::pad_menu::LAYOUT;
                let screen = match screen {
                    super::pad_menu::LAYOUT => super::pad_menu::remembered(vm),
                    key_mapping::NAME => key_mapping::remembered(vm),
                    other => other,
                };
                if controller {
                    out.extend(super::pad_menu::open_with_notice(screen, vm));
                } else {
                    out.push(Intent::Open(screen));
                }
            }
            Some(Sandbox(_)) => out.extend([
                Intent::CloseAll,
                Intent::Session(crate::intent::SessionIntent::Sandbox),
            ]),
            Some(Back) => self.back(out),
            Some(Defaults) => out.push(Intent::Setting("reset".into(), self.spec.name.into())),
            _ => {}
        }
    }
}

impl Screen for Page {
    fn still(&self) -> bool {
        true
    }

    /// Its OK or Close, which keeps what changed.
    fn accept(&self) -> Option<&str> {
        // The controller menu's Settings tab hints only B's Back, as its
        // other two tabs do; Menu still goes back (`Stack`'s Accept with no
        // button).
        if self.spec.name == super::pad_menu::SETTINGS {
            return None;
        }
        self.spec
            .roles
            .iter()
            .find(|(_, role)| matches!(role, Back))
            .map(|(tag, _)| *tag)
    }

    fn id(&self) -> ScreenId {
        ScreenId(self.spec.name)
    }

    fn layout(&self) -> &str {
        self.spec.layout
    }

    fn focused(&mut self, tag: &str, _vm: &ViewModel) {
        self.focus = Some(tag.to_string());
    }

    /// Back closes the page. The controller menu asks nothing as it is
    /// left: every edit of its bindings is in use already.
    fn back(&mut self, out: &mut Vec<Intent>) {
        out.push(Intent::Close);
    }

    /// The controller's tabs are the bumpers' (`pad_menu::passes`).
    fn passed_by(&self, tag: &str, vm: &ViewModel) -> bool {
        self.spec.name == super::pad_menu::SETTINGS && super::pad_menu::passes(tag, vm)
    }

    /// The controller's page is the Settings tab of the controller menu
    /// (`pad_menu`): the bumpers step its tabs.
    fn tabs(&self) -> Vec<&'static str> {
        if self.spec.name == super::pad_menu::SETTINGS {
            super::pad_menu::tags()
        } else {
            Vec::new()
        }
    }

    fn shape(&self, gui: &mut fmt_odyssey::gui::Gui) {
        if self.spec.name == super::pad_menu::SETTINGS {
            super::pad_menu::add(gui, "BTN_BACK");
        }
        for (_, reshape) in RESHAPED.iter().filter(|(page, _)| *page == self.spec.name) {
            match reshape {
                Reshape::Stack(at, tags) => {
                    crate::screens::stack_under(gui, *at, tags, RESHAPE_GAP)
                }
                Reshape::Under(tag, after) => {
                    crate::screens::move_under(gui, (tag, after), RESHAPE_GAP)
                }
                Reshape::Like(tag, like) => crate::screens::look_like(gui, (tag, like)),
                Reshape::Raise(tags, to) => crate::screens::raise_to(gui, tags, to),
                Reshape::Lower(tags, like) => {
                    crate::screens::lower_by(gui, tags, like, RESHAPE_GAP)
                }
                Reshape::Tall(tags, like) => crate::screens::as_tall(gui, tags, like),
                Reshape::Unlinked => crate::screens::unlink(gui),
                Reshape::Below(from, tag) => crate::screens::copy_below(gui, from, tag),
                Reshape::Pairs(pairs, between) => {
                    crate::screens::pairs_between(gui, pairs, *between, RESHAPE_GAP)
                }
                Reshape::Foot(tags, within) => crate::screens::to_foot(gui, tags, *within),
                Reshape::Reach(tag, to) => crate::screens::reach_to(gui, (tag, to), RESHAPE_GAP),
            }
        }
        if self.spec.name == super::pad_menu::SETTINGS {
            help_note(gui);
            link_pairs(gui, ("BTN_RESOLUTION", "BTN_HOLD"));
            if DEVICE_ROW_PAIRED {
                pair_device_row(gui);
            }
            super::pad_menu::link(gui);
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        if control.tag == "LB_DESC" {
            // A long help scrolls by whole lines: none is cut through at
            // the box's foot, over the controller page's line there
            // (`help_note`).
            let mut help = self.help(vm);
            if help.list.is_none()
                && let Some(text) = help.text.clone()
            {
                help.list = Some(crate::paint::ListView {
                    rows: vec![crate::paint::Row {
                        text,
                        ..crate::paint::Row::default()
                    }],
                    fit: true,
                    whole_lines: true,
                    ..crate::paint::ListView::default()
                });
            }
            return help;
        }
        if control.tag == HELP_NOTE {
            return ControlState {
                text: Some(strings::bytes(strings::TAKES_EFFECT_NOW)),
                look: Look {
                    faded: true,
                    ..Look::default()
                },
                ..ControlState::default()
            };
        }
        if control.tag == HELP_FRAME {
            return ControlState::default();
        }
        if self.spec.name == super::pad_menu::SETTINGS
            && let Some(tab) = super::pad_menu::state(&control.tag, self.spec.name)
        {
            return tab;
        }
        let mut state = self.role_state(&control.tag, vm);
        state.disabled |= self.gated(&control.tag, vm);
        // The check boxes two to a row have their words right of the mark.
        state.look.after_mark |= self.spec.name == super::pad_menu::SETTINGS
            && (CONTROLLER_PAIRS.iter())
                .any(|(left, right)| [*left, *right].contains(&control.tag.as_str()));
        state
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if self.spec.name == super::pad_menu::SETTINGS
            && super::pad_menu::press(tag, self.spec.name, out)
        {
            return;
        }
        if self.gated(tag, vm) {
            return;
        }
        self.press_role(tag, vm, out);
    }

    /// A list's row activated (a click, Enter or the pad's A). A check box
    /// row turns its option on or off, a stepped row steps on (back from
    /// its minus arrow), and an open row opens its page. A greyed row does
    /// nothing.
    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        let back = self.part == crate::paint::ROW_MINUS;
        self.act(list, index, back, vm, out);
    }

    /// The pointer came to part `part` of a row with arrows: its minus
    /// arrow, its plus arrow or the rest (`paint::arrow_at`).
    fn select_cell(&mut self, list: &str, _index: usize, part: usize, _vm: &ViewModel) {
        if self.list().is_some_and(|(tag, _)| tag == list) {
            self.part = part;
        }
    }

    /// A click on a `Dial`'s minus or plus arrow steps it down or up.
    fn arrow(&mut self, tag: &str, back: bool, vm: &ViewModel, out: &mut Vec<Intent>) {
        self.dial(tag, back, vm, out);
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if self.list().is_some_and(|(tag, _)| tag == list) {
            ListMode::Instant
        } else {
            ListMode::Select
        }
    }

    /// On a page with a list of option rows, the keyboard's X key activates
    /// the row last pointed at, wherever the focus is, as KOTOR 2's
    /// Feedback page turns a check box on or off with it.
    fn raw(&mut self, key: &str, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let Some((list, _)) = self.list().filter(|_| key == "KeyX") else {
            return false;
        };
        self.act_heard(list, false, vm, out);
        true
    }

    /// Left and Right, on the keyboard and the pad, step the list's cursor
    /// row back and on while the list has the focus and the row is a
    /// stepped one. On any other row the keys move the focus as on every
    /// page.
    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let back = match key {
            Key::Left => true,
            Key::Right => false,
            _ => return false,
        };
        // A focused `Dial` steps down or up, stopping at its ends; but the
        // controller type paired with the input devices, which Left and
        // Right go between (`pair_device_row`).
        if let Some(tag) = self.focus.clone()
            && matches!(self.role(&tag), Some(Dial(..)))
            && !(DEVICE_ROW_PAIRED
                && tag == PAD_TYPE_BUTTON
                && self.spec.name == super::pad_menu::SETTINGS)
        {
            self.dial(&tag, back, vm, out);
            return true;
        }
        let Some((list, lines)) = self
            .list()
            .filter(|(tag, _)| self.focus.as_deref() == Some(*tag))
        else {
            return false;
        };
        let stepped = lines
            .get(self.row)
            .is_some_and(|line| matches!(line.kind, LineKind::Step(..)));
        stepped && self.act_heard(list, back, vm, out)
    }

    /// On a page with a list of option rows, the right stick scrolls the
    /// help, as on KOTOR 2's Feedback page, even when the list itself
    /// overflows.
    fn scrolls(&self) -> Option<&str> {
        self.list().map(|_| "LB_DESC")
    }

    /// The pointer or the cursor came to a row: the description box tells
    /// it from now on.
    fn select(&mut self, list: &str, index: usize, _vm: &ViewModel) {
        if self.list().is_some_and(|(tag, _)| tag == list) {
            self.row = index;
        }
    }

    /// The controller page's check boxes split between their two columns
    /// for the words' size as drawn (`split_pairs`).
    fn fit_drawn(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn Textures,
        source: Source,
    ) {
        if self.spec.name == super::pad_menu::SETTINGS {
            split_pairs(self.spec, gui, textures, source);
        }
    }

    /// KOTOR 2 makes a list's row as tall as the layout's row times its
    /// text size: 1.5 times at 2560 pixels wide. kjk's text scale is part
    /// of that text size (`draw::Sizing`).
    fn fit_read(
        &mut self,
        gui: &mut fmt_odyssey::gui::Gui,
        textures: &mut dyn Textures,
        _: Source,
    ) {
        if let Some((tag, _)) = self.list() {
            fit_rows(gui, textures, tag);
        }
    }

    fn slide(&mut self, tag: &str, value: f32, out: &mut Vec<Intent>) {
        if let Some(Slider(key)) = self.role(tag) {
            out.push(Intent::Setting(key.into(), format!("{value:.2}")));
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some(self.spec.first)
    }
}
