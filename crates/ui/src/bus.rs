//! UI data bus for declarative layout bindings.
//!
//! `UiDataBus` lives directly on `ViewModel` (`#[serde(default, skip_serializing_if = "UiDataBus::is_empty")]`),
//! keeping all existing UI captures untouched while allowing both built-in
//! `core.*` keys and mod-scoped `mod:<mod_id>:<key>` keys to drive layout
//! controls declaratively via `bind_text`, `bind_progress`, `bind_visible`, and
//! `bind_color`.

use std::collections::BTreeMap;

use fmt_odyssey::gui::{Control, Gui, Kind};
use serde::{Deserialize, Serialize};

use crate::paint::ControlState;
use crate::vm::{HudView, TargetView};

/// Maximum distinct bus keys a single mod may hold at once.
pub const MAX_MOD_BUS_KEYS: usize = 64;

/// Maximum UTF-8 byte length of a mod-authored text value.
pub const MAX_MOD_BUS_TEXT_BYTES: usize = 128;

/// Maximum UTF-8 byte length of a mod identifier (matches `record::MOST_MOD_ID_BYTES`).
pub const MAX_MOD_ID_BYTES: usize = 64;

/// One typed value stored in [`UiDataBus`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BusValue {
    Bool(bool),
    Int(i64),
    Float(f32),
    Ratio(f32, f32),
    Text(String),
    Color([f32; 3]),
}

impl BusValue {
    /// Truthiness for `bind_visible`.
    pub fn as_bool(&self) -> bool {
        match self {
            BusValue::Bool(v) => *v,
            BusValue::Int(v) => *v != 0,
            BusValue::Float(v) => v.is_finite() && *v != 0.0,
            BusValue::Ratio(cur, max) => {
                cur.is_finite() && max.is_finite() && *cur > 0.0 && *max > 0.0
            }
            BusValue::Text(s) => !s.is_empty(),
            BusValue::Color(_) => true,
        }
    }

    /// Normalised `[0.0, 1.0]` share for `bind_progress`.
    pub fn as_ratio(&self) -> Option<f32> {
        match self {
            BusValue::Ratio(cur, max) => {
                if !cur.is_finite() || !max.is_finite() || *max <= 0.0 {
                    Some(0.0)
                } else {
                    Some((*cur / *max).clamp(0.0, 1.0))
                }
            }
            BusValue::Float(v) => {
                if v.is_finite() {
                    Some(v.clamp(0.0, 1.0))
                } else {
                    Some(0.0)
                }
            }
            BusValue::Int(v) => Some((*v as f32).clamp(0.0, 1.0)),
            BusValue::Bool(v) => Some(if *v { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    /// Formatted string for `bind_text`.
    pub fn as_text(&self) -> String {
        match self {
            BusValue::Text(s) => s.clone(),
            BusValue::Int(v) => v.to_string(),
            BusValue::Float(v) => format!("{v:.1}"),
            BusValue::Ratio(cur, max) => format!("{cur:.0}/{max:.0}"),
            BusValue::Bool(v) => {
                if *v {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            BusValue::Color([r, g, b]) => format!(
                "#{:02x}{:02x}{:02x}",
                (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                (b.clamp(0.0, 1.0) * 255.0).round() as u8,
            ),
        }
    }

    /// RGB colour triple for `bind_color`.
    pub fn as_color(&self) -> Option<[f32; 3]> {
        match self {
            BusValue::Color(rgb) => Some(*rgb),
            _ => None,
        }
    }
}

/// Key-value bus attached to [`crate::vm::ViewModel`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiDataBus {
    values: BTreeMap<String, BusValue>,
    #[serde(skip)]
    revision: u64,
}

impl UiDataBus {
    /// True when no keys are stored (used by `serde(skip_serializing_if)` so
    /// existing captures serialize identically).
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Monotonic revision bumped only when a key's value actually changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Reads a key from the bus. Mod-scoped keys (`mod:<mod_id>:<key>`)
    /// match the mod identifier case-insensitively.
    pub fn get(&self, key: &str) -> Option<&BusValue> {
        if let Some(val) = self.values.get(key) {
            return Some(val);
        }
        let rest = key.strip_prefix("mod:")?;
        let (mod_id, local) = rest.split_once(':')?;
        if !mod_id.bytes().any(|b| b.is_ascii_uppercase()) {
            return None;
        }
        let normalized = format!("mod:{}:{local}", mod_id.to_ascii_lowercase());
        self.values.get(&normalized)
    }

    /// All stored key-value pairs.
    pub fn values(&self) -> &BTreeMap<String, BusValue> {
        &self.values
    }

    fn set_core_ref(&mut self, key: &str, value: BusValue) {
        if self.values.get(key) != Some(&value) {
            self.values.insert(key.to_string(), value);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn set_core_str(&mut self, key: &str, value: &str) {
        if let Some(BusValue::Text(existing)) = self.values.get(key)
            && existing == value
        {
            return;
        }
        self.values
            .insert(key.to_string(), BusValue::Text(value.to_string()));
        self.revision = self.revision.wrapping_add(1);
    }

    fn set_internal(&mut self, key: String, value: BusValue) {
        if self.values.get(&key) != Some(&value) {
            self.values.insert(key, value);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn remove_internal(&mut self, key: &str) {
        if self.values.remove(key).is_some() {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Sets a read-only core key (`core.<name>`). Zero-allocation when the
    /// key already exists with the same value.
    pub fn set_core(&mut self, key: &str, value: BusValue) {
        if key.starts_with("core.") {
            self.set_core_ref(key, value);
        } else {
            let full = format!("core.{key}");
            self.set_internal(full, value);
        }
    }

    /// Populates the standard `core.*` HUD keys from the current view model state.
    pub fn populate_core(
        &mut self,
        hud: Option<&HudView>,
        target: Option<&TargetView>,
        combat: bool,
        paused: bool,
    ) {
        if let Some(hud) = hud {
            self.set_core("core.hp", BusValue::Int(i64::from(hud.hp.0)));
            self.set_core("core.max_hp", BusValue::Int(i64::from(hud.hp.1)));
            self.set_core("core.fp", BusValue::Int(i64::from(hud.fp.0)));
            self.set_core("core.max_fp", BusValue::Int(i64::from(hud.fp.1)));
            self.set_core(
                "core.hp_ratio",
                BusValue::Ratio(hud.hp.0 as f32, hud.hp.1.max(1) as f32),
            );
            self.set_core(
                "core.fp_ratio",
                BusValue::Ratio(hud.fp.0 as f32, hud.fp.1.max(1) as f32),
            );
        } else {
            for key in [
                "core.hp",
                "core.max_hp",
                "core.fp",
                "core.max_fp",
                "core.hp_ratio",
                "core.fp_ratio",
            ] {
                self.remove_internal(key);
            }
        }

        if let Some(target) = target {
            let name = String::from_utf8_lossy(&target.name).into_owned();
            self.set_core("core.target.name", BusValue::Text(name));
            if let Some((cur, max)) = target.hp {
                self.set_core(
                    "core.target.hp_ratio",
                    BusValue::Ratio(cur as f32, max.max(1) as f32),
                );
            } else {
                self.remove_internal("core.target.hp_ratio");
            }
        } else {
            self.remove_internal("core.target.name");
            self.remove_internal("core.target.hp_ratio");
        }

        self.set_core("core.combat", BusValue::Bool(combat));
        self.set_core("core.paused", BusValue::Bool(paused));
    }

    /// Populates `core.saber.*` keys from the local player's active saber state.
    pub fn populate_saber(&mut self, style: Option<(u8, &str, [f32; 3])>, lit: bool) {
        self.set_core_ref("core.saber.lit", BusValue::Bool(lit));
        if let Some((code, name, [r, g, b])) = style {
            self.set_core_ref("core.saber.style", BusValue::Int(i64::from(code)));
            self.set_core_str("core.saber.style_name", name);
            self.set_core_ref("core.saber.style_color", BusValue::Color([r, g, b]));
        } else {
            self.set_core_ref("core.saber.style", BusValue::Int(0));
            self.set_core_str("core.saber.style_name", "");
            self.remove_internal("core.saber.style_color");
        }
    }

    /// Populates `core.dialog.*` keys from the active conversation view using
    /// the default page size ([`DEFAULT_DIALOG_PAGE_SIZE`]).
    pub fn populate_dialog(&mut self, dialog: Option<&crate::vm::DialogView>) {
        self.populate_dialog_with_page_size(dialog, DEFAULT_DIALOG_PAGE_SIZE);
    }

    /// Populates `core.dialog.*` keys from the active conversation view,
    /// exposing up to [`MAX_DIALOG_REPLIES`] (30) replies plus speaker, tags,
    /// focus, `page_size`, co-op peer marks, host-only flags, and leave
    /// availability.
    ///
    /// Zero-allocation on steady frames outside dialogue; removes stale
    /// `core.dialog.reply.*` entries when dialogue ends or the reply count
    /// shrinks.
    pub fn populate_dialog_with_page_size(
        &mut self,
        dialog: Option<&crate::vm::DialogView>,
        page_size: usize,
    ) {
        use std::fmt::Write as _;

        let page_size = page_size.clamp(1, MAX_DIALOG_REPLIES);
        let was_active = self.values.get("core.dialog.active") == Some(&BusValue::Bool(true));
        let prev_count = match self.values.get("core.dialog.reply_count") {
            Some(BusValue::Int(n)) if *n > 0 => (*n as usize).min(MAX_DIALOG_REPLIES),
            _ => 0,
        };
        let Some(dlg) = dialog else {
            if !was_active && prev_count == 0 {
                return;
            }
            self.set_core_ref("core.dialog.active", BusValue::Bool(false));
            self.set_core_ref("core.dialog.answering", BusValue::Bool(false));
            self.set_core_ref("core.dialog.reply_count", BusValue::Int(0));
            self.set_core_ref("core.dialog.focus", BusValue::Int(0));
            self.set_core_ref("core.dialog.page", BusValue::Int(0));
            self.set_core_ref("core.dialog.page_size", BusValue::Int(page_size as i64));
            self.set_core_ref("core.dialog.can_leave", BusValue::Bool(false));
            self.set_core_ref("core.dialog.leave_locked", BusValue::Bool(false));
            self.set_core_str("core.dialog.line", "");
            self.set_core_str("core.dialog.speaker", "");
            self.set_core_str("core.dialog.leave_key", "");
            let mut key = String::with_capacity(36);
            for i in 0..prev_count {
                for suffix in [
                    "visible",
                    "text",
                    "raw",
                    "tag",
                    "host_only",
                    "marks",
                    "focused",
                ] {
                    key.clear();
                    let _ = write!(key, "core.dialog.reply.{i}.{suffix}");
                    self.remove_internal(&key);
                }
            }
            return;
        };

        let count = dlg.replies.len().min(MAX_DIALOG_REPLIES);
        let line_str = fmt_odyssey::code_page(&dlg.said);
        let speaker_str = dlg.speaker.as_deref().unwrap_or("");
        let leave_key_str = fmt_odyssey::code_page(&dlg.leave_key);

        self.set_core_ref("core.dialog.active", BusValue::Bool(true));
        self.set_core_str("core.dialog.line", &line_str);
        self.set_core_str("core.dialog.speaker", speaker_str);
        self.set_core_ref("core.dialog.answering", BusValue::Bool(count > 0));
        self.set_core_ref("core.dialog.reply_count", BusValue::Int(count as i64));
        self.set_core_ref("core.dialog.focus", BusValue::Int(i64::from(dlg.focus)));
        self.set_core_ref(
            "core.dialog.page",
            BusValue::Int((usize::from(dlg.focus) / page_size) as i64),
        );
        self.set_core_ref("core.dialog.page_size", BusValue::Int(page_size as i64));
        self.set_core_ref("core.dialog.can_leave", BusValue::Bool(dlg.leave.is_some()));
        self.set_core_ref(
            "core.dialog.leave_locked",
            BusValue::Bool(dlg.leave == Some(false)),
        );
        self.set_core_str("core.dialog.leave_key", &leave_key_str);

        let mut key = String::with_capacity(36);
        for i in 0..count {
            let raw = fmt_odyssey::code_page(&dlg.replies[i]);
            let (tag, body) = match (dlg.reply_tags.get(i), dlg.reply_bodies.get(i)) {
                (Some(t), Some(b)) => (t.as_deref().unwrap_or(""), b.as_str()),
                _ => ("", ""),
            };
            let parsed_fallback =
                if dlg.reply_tags.get(i).is_some() && dlg.reply_bodies.get(i).is_some() {
                    None
                } else {
                    let stripped = strip_reply_number(&raw);
                    let (t, b) = crate::vm::parse_reply_tag(stripped);
                    Some((t.unwrap_or_else(String::new), b))
                };
            let (tag, body) = match &parsed_fallback {
                Some((t, b)) => (t.as_str(), b.as_str()),
                None => (tag, body),
            };
            let host_only = dlg.host_only.get(i).copied().unwrap_or(false);
            let mark = dlg
                .marks
                .as_ref()
                .and_then(|ms| ms.iter().find(|(nth, _)| usize::from(*nth) == i))
                .map(|(_, bytes)| fmt_odyssey::code_page(bytes));
            let mark_str = mark.as_deref().unwrap_or("");

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.visible");
            self.set_core_ref(&key, BusValue::Bool(true));

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.text");
            self.set_core_str(&key, body);

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.raw");
            self.set_core_str(&key, &raw);

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.tag");
            self.set_core_str(&key, tag);

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.host_only");
            self.set_core_ref(&key, BusValue::Bool(host_only));

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.marks");
            self.set_core_str(&key, mark_str);

            key.clear();
            let _ = write!(key, "core.dialog.reply.{i}.focused");
            self.set_core_ref(&key, BusValue::Bool(usize::from(dlg.focus) == i));
        }

        for i in count..prev_count {
            for suffix in [
                "visible",
                "text",
                "raw",
                "tag",
                "host_only",
                "marks",
                "focused",
            ] {
                key.clear();
                let _ = write!(key, "core.dialog.reply.{i}.{suffix}");
                self.remove_internal(&key);
            }
        }
    }

    /// Sets a mod-namespaced key under `"mod:<mod_id>:<key>"`.
    ///
    /// Enforces namespace isolation, lowercased mod ID matching, the 64-key
    /// per-mod cap, and the 128-byte text length cap. Returns `false` if
    /// the mod ID or key is invalid or the mod has already reached
    /// [`MAX_MOD_BUS_KEYS`] distinct keys.
    pub fn set_mod(&mut self, mod_id: &str, key: &str, value: BusValue) -> bool {
        let Some(mod_id) = normalize_mod_id(mod_id) else {
            return false;
        };
        if !valid_key(key) {
            return false;
        }
        let prefix = format!("mod:{mod_id}:");
        let full = format!("{prefix}{key}");
        if !self.values.contains_key(&full) {
            let existing = self
                .values
                .keys()
                .filter(|k| k.starts_with(&prefix))
                .count();
            if existing >= MAX_MOD_BUS_KEYS {
                return false;
            }
        }
        let clamped = clamp_value(value);
        self.set_internal(full, clamped);
        true
    }

    /// Removes one mod-namespaced key.
    pub fn remove_mod(&mut self, mod_id: &str, key: &str) {
        let Some(mod_id) = normalize_mod_id(mod_id) else {
            return;
        };
        if !valid_key(key) {
            return;
        }
        let full = format!("mod:{mod_id}:{key}");
        self.remove_internal(&full);
    }

    /// Clears every key owned by `mod_id` (e.g. on profile change or disable).
    pub fn clear_mod(&mut self, mod_id: &str) {
        let Some(mod_id) = normalize_mod_id(mod_id) else {
            return;
        };
        let prefix = format!("mod:{mod_id}:");
        let before = self.values.len();
        self.values.retain(|k, _| !k.starts_with(&prefix));
        if self.values.len() != before {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Clears all `mod:*` keys while preserving `core.*` keys.
    pub fn clear_all_mods(&mut self) {
        let before = self.values.len();
        self.values.retain(|k, _| !k.starts_with("mod:"));
        if self.values.len() != before {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Applies any declarative `bind_*` fields from `control.own` onto `state`.
    pub fn apply_bindings(&self, control: &Control, state: &mut ControlState) {
        let own = &control.own;
        if let Some(key) = own.bind_visible.as_deref() {
            let (negated, lookup) = match key.strip_prefix('!') {
                Some(rest) => (true, rest),
                None => (false, key),
            };
            let visible = self.get(lookup).is_some_and(BusValue::as_bool);
            let show = if negated { !visible } else { visible };
            if !show {
                state.hidden = true;
            }
        }
        if let Some(key) = own.bind_text.as_deref()
            && let Some(val) = self.get(key)
        {
            state.text = Some(crate::strings::bytes(&val.as_text()));
            state.strref = None;
        }
        if let Some(key) = own.bind_progress.as_deref()
            && let Some(val) = self.get(key)
            && let Some(ratio) = val.as_ratio()
        {
            state.value = Some(ratio);
        }
        if let Some(key) = own.bind_color.as_deref()
            && let Some(val) = self.get(key)
            && let Some(rgb) = val.as_color()
        {
            state.tint = Some(rgb);
            if control.kind == Kind::Progress {
                state.bar.1 = Some(rgb);
            }
        }
    }
}

/// True when `control` (or any descendant) uses at least one declarative `bind_*` field.
pub fn control_has_bindings(control: &Control) -> bool {
    let own = &control.own;
    if own.bind_text.is_some()
        || own.bind_progress.is_some()
        || own.bind_visible.is_some()
        || own.bind_color.is_some()
    {
        return true;
    }
    control.children.iter().any(control_has_bindings)
}

/// True when any control in `gui` uses a declarative `bind_*` field.
pub fn gui_has_bindings(gui: &Gui) -> bool {
    gui.controls.iter().any(control_has_bindings)
}

/// Validates and lowercases a mod identifier using the same rule as
/// `record::validate_mod_id`: non-empty, at most [`MAX_MOD_ID_BYTES`] bytes,
/// ASCII `[a-z0-9._-]`, and not starting or ending with `.` or `-`.
pub fn normalize_mod_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty() || id.len() > MAX_MOD_ID_BYTES {
        return None;
    }
    if id.starts_with('.') || id.ends_with('.') || id.starts_with('-') || id.ends_with('-') {
        return None;
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    {
        return None;
    }
    Some(id)
}

/// True when `raw` is accepted by [`normalize_mod_id`].
pub fn is_valid_mod_id(raw: &str) -> bool {
    normalize_mod_id(raw).is_some()
}

/// Maximum number of dialogue replies published on `core.dialog.reply.<i>.*`
/// (matching `sim::script::dialogue::REPLIES_MAX = 30`).
pub const MAX_DIALOG_REPLIES: usize = 30;

/// Stock fallback page size for dialogue pagination when the active layout
/// does not declare a custom slot count.
pub const DEFAULT_DIALOG_PAGE_SIZE: usize = 6;

/// Typed built-in `@dialog:*` action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogAction {
    Reply(u8),
    Skip,
    Leave,
    PageNext,
    PagePrev,
}

/// Typed `on_press` / `Component::hit_test` UI action shared across `OverPlay`
/// surfaces and declarative components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Dialog(DialogAction),
    ModInput { mod_id: String, input_id: String },
}

/// Parses an `on_press` or component hit-test action string into a typed
/// [`UiAction`] (`@dialog:*` built-in or `<mod_id>:<input_id>` mod action).
pub fn parse_ui_action(spec: &str) -> Option<UiAction> {
    if let Some(canonical) = parse_builtin_action(spec) {
        let action = match canonical.as_str() {
            "@dialog:skip" => DialogAction::Skip,
            "@dialog:leave" => DialogAction::Leave,
            "@dialog:page_next" => DialogAction::PageNext,
            "@dialog:page_prev" => DialogAction::PagePrev,
            other => {
                let idx: u8 = other.strip_prefix("@dialog:reply:")?.parse().ok()?;
                DialogAction::Reply(idx)
            }
        };
        return Some(UiAction::Dialog(action));
    }
    let (mod_id, input_id) = parse_mod_input(spec)?;
    Some(UiAction::ModInput { mod_id, input_id })
}

fn strip_reply_number(raw: &str) -> &str {
    let trimmed = raw.trim_start();
    if let Some(dot) = trimmed.find(". ") {
        let prefix = &trimmed[..dot];
        if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_digit()) {
            return trimmed[dot + 2..].trim_start();
        }
    }
    trimmed
}

/// Validates and canonicalizes a reserved built-in `on_press` action starting
/// with `@` (`@dialog:reply:0`..`@dialog:reply:29`, `@dialog:skip`,
/// `@dialog:leave`, `@dialog:page_next`, `@dialog:page_prev`). Because mod IDs
/// only allow `[a-z0-9._-]`, `@` actions can never collide with mod inputs.
pub fn parse_builtin_action(spec: &str) -> Option<String> {
    let normalized = spec.trim().to_ascii_lowercase();
    let rest = normalized.strip_prefix('@')?;
    match rest {
        "dialog:skip" | "dialog:leave" | "dialog:page_next" | "dialog:page_prev" => {
            Some(normalized)
        }
        _ => {
            let idx_str = rest.strip_prefix("dialog:reply:")?;
            let idx: usize = idx_str.parse().ok()?;
            (idx < MAX_DIALOG_REPLIES).then(|| format!("@dialog:reply:{idx}"))
        }
    }
}

/// Parses and lowercases an `on_press` declared action input specification
/// (`"<sim_mod_id>:<input_id>"`).
pub fn parse_mod_input(spec: &str) -> Option<(String, String)> {
    let (raw_mod, raw_input) = spec.split_once(':')?;
    let mod_id = normalize_mod_id(raw_mod)?;
    let input_id = normalize_mod_id(raw_input)?;
    Some((mod_id, input_id))
}

fn valid_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

fn truncate_utf8(mut s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    s
}

fn clamp_value(value: BusValue) -> BusValue {
    match value {
        BusValue::Text(s) => BusValue::Text(truncate_utf8(s, MAX_MOD_BUS_TEXT_BYTES)),
        BusValue::Color([r, g, b]) => BusValue::Color([
            if r.is_finite() {
                r.clamp(0.0, 1.0)
            } else {
                0.0
            },
            if g.is_finite() {
                g.clamp(0.0, 1.0)
            } else {
                0.0
            },
            if b.is_finite() {
                b.clamp(0.0, 1.0)
            } else {
                0.0
            },
        ]),
        other => other,
    }
}
