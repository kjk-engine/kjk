//! Switching between the game's combat and a mod's switchable combat mode
//! during play (PR 5.3).
//!
//! The Options page's Combat Mode row and the Switch Combat Mode key both
//! end in `sim::action::Action::SetModMode` actions, which the first seat
//! sends (PR 5.1). The simulation turns a switchable `[sim]` mod on or off
//! between two steps, in a solo game and in co-op alike. Every character
//! keeps their health, Force points, effects, items and targets.

use std::collections::BTreeMap;

use sim::action::Action;
use sim::hooks::{
    ModCombatLogEntry, ModFloatingFeedbackEntry, ModSettingDefault, NO_ID, SimModeSpec,
    SimSettingValue, combat_log_category, feedback_kind,
};

/// Edge-generating stealth toggle latch triggered by clicking the HUD's
/// `TB_STEALTH` button (`@hud:stealth`). Integrates cleanly with held
/// `Action::Stealth` keyboard/pad input so each HUD click emits a single
/// rising edge on `sim::buttons::STEALTH` (`sim::world::covert`), even while
/// the Stealth key is currently held.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StealthToggleLatch {
    pending: bool,
    prev_sent: bool,
}

impl StealthToggleLatch {
    /// Queues a stealth toggle edge for the next simulation tick.
    pub fn request_toggle(&mut self) {
        self.pending = true;
    }

    /// Whether a HUD stealth toggle click is waiting to emit.
    pub fn is_pending(&self) -> bool {
        self.pending
    }

    /// Computes the effective `sim::buttons::STEALTH` bit for the next
    /// simulation tick's `Command`, combining `key_held` with any pending HUD
    /// toggle click.
    pub fn next_bit(&mut self, key_held: bool) -> bool {
        if self.pending {
            if self.prev_sent {
                // Emit one zero tick first so the next tick produces a clean 0 -> 1 edge.
                self.prev_sent = false;
                false
            } else {
                self.pending = false;
                self.prev_sent = true;
                true
            }
        } else {
            self.prev_sent = key_held;
            key_held
        }
    }

    /// Resets latch state (e.g. on a fresh session install).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Decodes a 38-byte `MOD_NOTICE_TAG_COMBAT_LOG` (`0xFF01`) notice payload into
/// a [`ModCombatLogEntry`].
pub fn decode_mod_combat_log_notice(
    mod_index: u16,
    at_ms: u64,
    payload: &[u8],
) -> Option<ModCombatLogEntry> {
    if payload.len() < 38 {
        return None;
    }
    let category = u16::from_le_bytes(payload[0..2].try_into().ok()?);
    let actor = u32::from_le_bytes(payload[2..6].try_into().ok()?);
    let target = u32::from_le_bytes(payload[6..10].try_into().ok()?);
    let strref_or_key = u32::from_le_bytes(payload[10..14].try_into().ok()?);
    let mut args = [0i32; 6];
    for (i, slot) in args.iter_mut().enumerate() {
        let start = 14 + i * 4;
        *slot = i32::from_le_bytes(payload[start..start + 4].try_into().ok()?);
    }
    Some(ModCombatLogEntry {
        mod_index,
        at_ms,
        category,
        actor,
        target,
        strref_or_key,
        args,
    })
}

/// Formats one ABI v7 [`ModCombatLogEntry`] into a human-readable line for
/// Messages -> Combat Log.
pub fn format_mod_combat_log(
    entry: &ModCombatLogEntry,
    name: &dyn Fn(sim::SimId) -> String,
    tlk: &dyn Fn(u32) -> Option<String>,
) -> String {
    let who = |id: u32, fallback: &str| {
        if id == NO_ID {
            fallback.to_string()
        } else {
            name(sim::SimId(id))
        }
    };
    let actor = who(entry.actor, "Someone");
    let target = who(entry.target, "someone");
    let resolved_tlk = (entry.strref_or_key != 0)
        .then(|| tlk(entry.strref_or_key))
        .flatten()
        .filter(|s| !s.trim().is_empty());

    match entry.category {
        combat_log_category::ATTACK => {
            let [d20, bonus, dc, hit, damage, ..] = entry.args;
            if d20 > 0 || dc > 0 {
                let total = d20.saturating_add(bonus);
                let verdict = if hit != 0 { "Hit" } else { "Miss" };
                if hit != 0 && damage > 0 {
                    format!(
                        "{actor} attacks {target}: {verdict} ({d20} {bonus:+} = {total} vs Defense {dc}) - {damage} damage"
                    )
                } else {
                    format!(
                        "{actor} attacks {target}: {verdict} ({d20} {bonus:+} = {total} vs Defense {dc})"
                    )
                }
            } else if let Some(text) = resolved_tlk {
                format!("{actor} -> {target}: {text}")
            } else {
                format!("{actor} attacks {target}")
            }
        }
        combat_log_category::DAMAGE => {
            let [damage, crit, ..] = entry.args;
            if crit != 0 {
                format!("{actor} scored a critical hit on {target}: {damage} damage")
            } else {
                format!("{actor} dealt {damage} damage to {target}")
            }
        }
        combat_log_category::SAVE => {
            let [d20, bonus, dc, saved, ..] = entry.args;
            let verdict = if saved != 0 { "Saved" } else { "Failed" };
            if d20 > 0 || dc > 0 {
                let total = d20.saturating_add(bonus);
                format!("{target} saving throw: {verdict} ({d20} {bonus:+} = {total} vs DC {dc})")
            } else {
                format!("{target} saving throw: {verdict}")
            }
        }
        combat_log_category::DEFLECT => {
            let [_, _, reflected, ..] = entry.args;
            if reflected != 0 {
                format!("{target} reflected {actor}'s blaster bolt")
            } else {
                format!("{target} deflected {actor}'s blaster bolt")
            }
        }
        combat_log_category::SHIELD => {
            let [absorbed, remaining, ..] = entry.args;
            format!("{target}'s energy shield absorbed {absorbed} damage ({remaining} remaining)")
        }
        combat_log_category::STATUS => {
            if let Some(text) = resolved_tlk {
                format!("{target}: {text}")
            } else {
                format!("{target} status effect ({})", entry.strref_or_key)
            }
        }
        _ => {
            if let Some(text) = resolved_tlk {
                text
            } else if entry.actor != NO_ID && entry.target != NO_ID {
                format!("{actor} -> {target} (event {})", entry.strref_or_key)
            } else {
                format!("Combat event {}", entry.strref_or_key)
            }
        }
    }
}

/// Decodes a 14-byte `MOD_NOTICE_TAG_FLOATING_FEEDBACK` (`0xFF02`) notice
/// payload into a [`ModFloatingFeedbackEntry`].
pub fn decode_mod_floating_feedback_notice(
    mod_index: u16,
    at_ms: u64,
    payload: &[u8],
) -> Option<ModFloatingFeedbackEntry> {
    if payload.len() < 14 {
        return None;
    }
    let entity = u32::from_le_bytes(payload[0..4].try_into().ok()?);
    let feedback_kind = u16::from_le_bytes(payload[4..6].try_into().ok()?);
    let value = i32::from_le_bytes(payload[6..10].try_into().ok()?);
    let strref_or_key = u32::from_le_bytes(payload[10..14].try_into().ok()?);
    Some(ModFloatingFeedbackEntry {
        mod_index,
        at_ms,
        entity,
        feedback_kind,
        value,
        strref_or_key,
    })
}

/// Floating feedback colors matching `floaty_view`.
pub const MOD_FEEDBACK_TEXT_COLOR: [f32; 3] = [1.0, 1.0, 1.0];
pub const MOD_FEEDBACK_DAMAGE_COLOR: [f32; 3] = [0.74, 0.11, 0.0];
pub const MOD_FEEDBACK_CRIT_COLOR: [f32; 3] = [1.0, 0.78, 0.15];
pub const MOD_FEEDBACK_DEFLECT_COLOR: [f32; 3] = [0.55, 0.82, 1.0];

/// The `dialog.tlk` string that K1 floats over the target of the player's
/// missed melee attack. It reads "miss" in the English install.
pub const MISS_STRREF: u32 = 1373;

/// Formats one ABI v7 [`ModFloatingFeedbackEntry`] into floating text bytes and
/// RGB color for `floaty_view`.
pub fn format_mod_floating_feedback(
    entry: &ModFloatingFeedbackEntry,
    tlk: &dyn Fn(u32) -> Option<Vec<u8>>,
) -> Option<(Vec<u8>, [f32; 3])> {
    match entry.feedback_kind {
        feedback_kind::STRREF => {
            if entry.strref_or_key != 0 {
                let words = tlk(entry.strref_or_key).unwrap_or_else(|| b"BAD STRREF".to_vec());
                Some((words, MOD_FEEDBACK_TEXT_COLOR))
            } else if entry.value != 0 {
                Some((
                    entry.value.to_string().into_bytes(),
                    MOD_FEEDBACK_DAMAGE_COLOR,
                ))
            } else {
                None
            }
        }
        feedback_kind::MISS => {
            let words = tlk(MISS_STRREF).unwrap_or_else(|| b"miss".to_vec());
            Some((words, MOD_FEEDBACK_TEXT_COLOR))
        }
        feedback_kind::DODGED => Some((b"Dodged".to_vec(), MOD_FEEDBACK_TEXT_COLOR)),
        feedback_kind::PARRY => Some((b"Parried".to_vec(), MOD_FEEDBACK_TEXT_COLOR)),
        feedback_kind::DEFLECT => Some((b"Deflected".to_vec(), MOD_FEEDBACK_DEFLECT_COLOR)),
        feedback_kind::CRIT => {
            let text = if entry.value > 0 {
                format!("Critical Hit! {}", entry.value).into_bytes()
            } else {
                b"Critical Hit!".to_vec()
            };
            Some((text, MOD_FEEDBACK_CRIT_COLOR))
        }
        feedback_kind::IMMUNITY => Some((b"Immune".to_vec(), MOD_FEEDBACK_TEXT_COLOR)),
        feedback_kind::SAVED => Some((b"Saved".to_vec(), MOD_FEEDBACK_TEXT_COLOR)),
        feedback_kind::RESISTED => Some((b"Resisted".to_vec(), MOD_FEEDBACK_TEXT_COLOR)),
        _ => (entry.value != 0).then(|| {
            (
                entry.value.to_string().into_bytes(),
                MOD_FEEDBACK_TEXT_COLOR,
            )
        }),
    }
}

/// Settings key prefix used by the Combat Options page (`modset.<mod_id>.<key>`).
pub const MOD_SETTING_PREFIX: &str = "modset.";

/// Builds the persisted settings key for one `[settings.<key>]` entry.
pub fn mod_setting_key(mod_id: &str, key: &str) -> String {
    format!("{MOD_SETTING_PREFIX}{}.{key}", mod_id.to_ascii_lowercase())
}

/// Extracts only the `modset.*` entries from a UI/persisted settings map so
/// callers can cheaply detect changes to mod settings.
pub fn filter_mod_settings(values: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    values
        .iter()
        .filter(|(k, _)| k.starts_with(MOD_SETTING_PREFIX))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Parses a persisted/UI string setting value according to `spec`'s declared
/// kind and choices. Returns `None` if `raw` is not valid for that kind.
pub fn parse_ui_mod_setting(raw: &str, spec: &ModSettingDefault) -> Option<SimSettingValue> {
    let trimmed = raw.trim();
    match &spec.default {
        SimSettingValue::Bool(_) => match trimmed {
            "true" | "1" => Some(SimSettingValue::Bool(true)),
            "false" | "0" => Some(SimSettingValue::Bool(false)),
            _ => None,
        },
        SimSettingValue::Int(_) => trimmed.parse::<i32>().ok().map(SimSettingValue::Int),
        SimSettingValue::Float(_) => trimmed
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .map(SimSettingValue::float),
        SimSettingValue::String(_) => {
            if raw.len() > record::MAX_SETTING_TEXT_BYTES {
                return None;
            }
            Some(SimSettingValue::String(raw.to_string()))
        }
        SimSettingValue::Choice { .. } => {
            let index = spec.choices.iter().position(|c| c == trimmed)?;
            Some(SimSettingValue::Choice {
                index: index as i32,
                value: spec.choices[index].clone(),
            })
        }
    }
}

/// Synchronizes persisted/Options `modset.<mod_id>.<key>` strings into
/// `SimWorld::mod_settings_mut()` (`sim::ModSettings`). Missing or invalid
/// entries fall back to each spec's manifest default so clearing a setting
/// restores its default cleanly. Returns the number of entries that changed.
pub fn apply_ui_mod_settings(
    values: &BTreeMap<String, String>,
    defaults: &[ModSettingDefault],
    target: &mut sim::ModSettings,
) -> usize {
    let mut changed = 0usize;
    for spec in defaults {
        let ui_key = mod_setting_key(&spec.mod_id, &spec.key);
        let next = values
            .get(&ui_key)
            .and_then(|raw| parse_ui_mod_setting(raw, spec))
            .unwrap_or_else(|| spec.default.clone());
        if target.get(spec.mod_index, &spec.key) != Some(&next) {
            target.set(spec.mod_index, &spec.key, next);
            changed += 1;
        }
    }
    changed
}

/// Whether the switchable `[sim]` mod at `mod_index` is turned on.
/// `active` is `Snapshot::active_sim_modes`. A mod that is not switchable
/// never counts, because a view mod reads `MODE_ACTIVE` only for a mode the
/// player can turn on and off.
pub fn mode_active(mod_index: u16, specs: &[SimModeSpec], active: &[u16]) -> bool {
    active.contains(&mod_index)
        && (specs.iter()).any(|spec| spec.mod_index == mod_index && spec.switchable)
}

/// Whether any switchable `[sim]` mod is turned on.
pub fn any_mode_active(specs: &[SimModeSpec], active: &[u16]) -> bool {
    (active.iter()).any(|&mod_index| mode_active(mod_index, specs, active))
}

/// The switchable modes, by `mod_index`, in load order.
pub fn switchable(specs: &[SimModeSpec]) -> impl Iterator<Item = u16> + '_ {
    (specs.iter())
        .filter(|spec| spec.switchable)
        .map(|spec| spec.mod_index)
}

/// The actions that leave `target` as the only switchable mode turned on,
/// or none turned on when `target` is `None`. A `target` that is not a
/// switchable mode turns every mode off. Nothing is sent for a mode that is
/// already as wanted.
pub fn set_mode_actions(target: Option<u16>, specs: &[SimModeSpec], active: &[u16]) -> Vec<Action> {
    let target = target.filter(|index| switchable(specs).any(|known| known == *index));
    let mut actions: Vec<Action> = (active.iter())
        .filter(|&&on| Some(on) != target && mode_active(on, specs, active))
        .map(|&mod_index| Action::SetModMode {
            mod_index,
            active: false,
        })
        .collect();
    if let Some(mod_index) = target.filter(|index| !active.contains(index)) {
        actions.push(Action::SetModMode {
            mod_index,
            active: true,
        });
    }
    actions
}

/// The actions of the Switch Combat Mode key. While a switchable mode is
/// on, the key turns every mode off, back to the game's own combat. While
/// none is on, it turns on `preferred` (the Combat Mode option's mod), or
/// the first switchable mode when the option names none.
pub fn switch_mode_actions(
    preferred: Option<u16>,
    specs: &[SimModeSpec],
    active: &[u16],
) -> Vec<Action> {
    if any_mode_active(specs, active) {
        return set_mode_actions(None, specs, active);
    }
    let preferred = preferred.filter(|index| switchable(specs).any(|known| known == *index));
    set_mode_actions(
        preferred.or_else(|| switchable(specs).next()),
        specs,
        active,
    )
}
