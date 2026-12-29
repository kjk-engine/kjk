//! Single source of truth for the Classic KOTOR action bar and 3-column
//! hostile target menu (`Part 4.2`).
//!
//! Built once per frame from the live `Snapshot`, the active mod's
//! `[client].hud_slots` layout, and the active character's known powers,
//! feats, consumables, mines, and forms. Every entry names the exact power
//! row, feat row, or inventory `item_id` it uses.
//!
//! - The engine's HUD (`hud.rs`, `target_view.rs`) draws directly from this model.
//! - The UI data bus keys (`target_slot0..2`, `action_slot0..5`, `soft_lock_col`)
//!   are published from this model.
//! - Mouse clicks (`ui_view.rs`) and gamepad navigation (`pad.rs`) both move
//!   through and confirm entries in this model with the exact same handler and
//!   typed `combat_rtwp_types::ClassicAction` payloads.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::*;
use combat_rtwp_types::{ClassicAction, UseConsumable, UseFeat, UsePower};
pub use kjk_game::hud_api::KotorHudLayouts;
use kjk_game::hud_api::{LoadedProfile, known_forms};
use mod_abi::NO_ID;
use mod_abi::sim_v7::consumable_kind;
use record::HudSlotKind;
use sim::combat::bar::FeatLine;
use sim::combat::{Fighter, Sheet, force, forms, items};
use sim::inventory::PARTY;
use sim::{EntityState, Level, SimId, Snapshot};
use ui::bus::{BusValue, UiDataBus, UiEventKind};
use ui::draw::Textures;
use ui::skin::Source;
use ui::vm::{BarSlot, TargetAction};

pub const MENU_USED: &str = "menu_used";
const TARGET_SLOT_KEYS: [&str; 3] = ["target_slot0", "target_slot1", "target_slot2"];
const ACTION_SLOT_KEYS: [&str; 6] = [
    "action_slot0",
    "action_slot1",
    "action_slot2",
    "action_slot3",
    "action_slot4",
    "action_slot5",
];

/// One real carried item, mine, known self Force power, or known TSL Form
/// inside a Classic KOTOR personal action bar slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HudBarEntry {
    pub icon: String,
    pub count: Option<u32>,
    pub dim: bool,
    pub action: HudBarAction,
}

/// What confirming a [`HudBarEntry`] invokes. Every variant names its exact
/// row or inventory item id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudBarAction {
    /// Self/friendly Force power or TSL Form (`spells.2da` row).
    Power(u16),
    /// Exact consumable item (`consumable_kind::*`, inventory `item_id`, `spells.2da` row).
    Consumable {
        kind: u8,
        item_id: u32,
        spell_row: u16,
    },
    /// Exact mine trap kit (`item_id`, `traps.2da` row).
    Mine { item_id: u32, trap_row: u8 },
    /// An item the party carries and uses on its user, whose row no item kind
    /// takes, such as K1's Sonic Emitter (`sim::inventory::device_row`). The
    /// original games list such an item in the personal action menu.
    /// Confirming it uses the item as the inventory's Use button does
    /// (`KotorHudModel::bar_device_use`).
    Device { item_id: u32, spell_row: u16 },
}

/// One live option inside a hostile target's 3-column Classic KOTOR combat menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HudTargetEntry {
    pub icon: String,
    pub label: Vec<u8>,
    pub action: HudTargetAction,
    /// For a grenade, how many of this exact item the party carries.
    pub count: Option<u16>,
}

/// What confirming a [`HudTargetEntry`] invokes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudTargetAction {
    Attack,
    Feat(u16),
    Power(u16),
    Grenade {
        item_id: u32,
        spell_row: u16,
    },
    /// Non-combat engine choice on a bashable door/placeable (e.g. Security or
    /// TSL Lock Mine), carrying its index in `target_view`'s `menu` list.
    EngineChoice(usize),
}

/// One carried consumable or mine gathered from the live snapshot with its exact
/// `item_id`, `spells.2da` / `traps.2da` row, stack/charge count, and optional template.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ExactItem {
    item_id: u32,
    kind: u8,
    shelf: Option<items::Shelf>,
    row: u16,
    trap_row: Option<u8>,
    count: u32,
    template: Option<String>,
    /// The item is a device (`HudBarAction::Device`).
    device: bool,
}

/// Unified Classic KOTOR HUD action bar and target menu model.
#[derive(Resource, Clone, Debug, Default)]
pub struct KotorHudModel {
    pub active: bool,
    pub target_active: bool,
    pub target_entity: u32,
    pub layout: Vec<HudSlotKind>,
    pub bar_slots: Vec<Vec<HudBarEntry>>,
    pub bar_indices: Vec<usize>,
    pub target_cols: [Vec<HudTargetEntry>; 3],
    pub target_indices: [usize; 3],
    /// Currently selected target column for gamepad navigation (`0..3`).
    pub selected_target_col: usize,
    /// Currently selected personal action bar slot for `LB` gamepad navigation.
    pub selected_bar_slot: usize,
    /// True while the gamepad modifier (`LB`) is held so the personal action
    /// bar shows which slot is highlighted for D-pad navigation and confirm.
    pub bar_nav_active: bool,
    /// What the keyboard last chose on, so that its choice stays lit: a key
    /// has no `LB` to hold while it does. None once a pad or the mouse chooses.
    pub by_keys: Option<ByKeys>,
}

/// Where the keyboard chooses (`KotorHudModel::by_keys`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByKeys {
    TargetMenu,
    ActionBar,
}

impl KotorHudModel {
    /// Default slot layout for K1 (4 slots) or TSL (6 slots) when no manifest
    /// override is supplied.
    pub fn default_layout(tsl: bool) -> Vec<HudSlotKind> {
        KotorHudLayouts::default_layout(tsl)
    }

    /// Resolves the active HUD mod's `[client].hud_slots` from `profile`,
    /// falling back to [`Self::default_layout`] when empty or unavailable.
    pub fn layout_from_profile(
        profile: Option<&LoadedProfile>,
        hud_mod: Option<&str>,
        tsl: bool,
    ) -> Vec<HudSlotKind> {
        if let (Some(loaded), Some(mod_id)) = (profile, hud_mod)
            && let Some(solved) = loaded
                .solved_mods
                .iter()
                .find(|m| m.manifest.id.eq_ignore_ascii_case(mod_id))
            && !solved.manifest.client_hud_slots.is_empty()
        {
            return solved.manifest.client_hud_slots.clone();
        }
        Self::default_layout(tsl)
    }

    /// Steps action bar `slot` by `delta` entries. Returns `true` when the
    /// slot actually changed (requires at least 2 entries).
    pub fn cycle_bar(&mut self, slot: usize, delta: i32) -> bool {
        let len = self.bar_slots.get(slot).map_or(0, Vec::len);
        if len <= 1 {
            return false;
        }
        if slot >= self.bar_indices.len() {
            self.bar_indices.resize(slot + 1, 0);
        }
        let cur = self.bar_indices[slot] % len;
        self.bar_indices[slot] = (cur as i32 + delta).rem_euclid(len as i32) as usize;
        true
    }

    /// Currently selected entry of action bar `slot`.
    pub fn selected_bar(&self, slot: usize) -> Option<&HudBarEntry> {
        let entries = self.bar_slots.get(slot)?;
        if entries.is_empty() {
            return None;
        }
        let idx = self.bar_indices.get(slot).copied().unwrap_or(0) % entries.len();
        entries.get(idx)
    }

    /// Steps target column `col` (`0..3`) by `delta` entries. Returns `true`
    /// when the column actually changed (requires at least 2 entries).
    pub fn cycle_target(&mut self, col: usize, delta: i32) -> bool {
        let len = self.target_cols.get(col).map_or(0, Vec::len);
        if len <= 1 {
            return false;
        }
        let cur = self.target_indices[col] % len;
        self.target_indices[col] = (cur as i32 + delta).rem_euclid(len as i32) as usize;
        true
    }

    /// Moves gamepad target column selection left/right across the populated
    /// target columns (all `0..3` when hostile, or the active columns).
    pub fn select_target_col(&mut self, delta: i32) {
        let count = self
            .target_cols
            .iter()
            .rposition(|c| !c.is_empty())
            .map_or(3, |last| (last + 1).clamp(1, 3));
        self.selected_target_col =
            (self.selected_target_col as i32 + delta).rem_euclid(count as i32) as usize;
    }

    /// Currently selected entry of target column `col` (`0..3`).
    pub fn selected_target(&self, col: usize) -> Option<&HudTargetEntry> {
        let entries = self.target_cols.get(col)?;
        if entries.is_empty() {
            return None;
        }
        entries.get(self.target_indices[col] % entries.len())
    }

    /// Returns the `target_view` `menu` index if `col`'s currently selected
    /// entry is a non-combat [`HudTargetAction::EngineChoice`] (such as
    /// Security or Lock Mine on a bashable door/placeable).
    pub fn selected_engine_choice(&self, col: usize) -> Option<usize> {
        if !self.target_active {
            return None;
        }
        match self.selected_target(col)?.action {
            HudTargetAction::EngineChoice(menu_idx) => Some(menu_idx),
            _ => None,
        }
    }

    /// Produces the `(input_name, payload)` for confirming action bar `slot`
    /// using [`ClassicAction`]. A device and a Form are not used through the
    /// combat mode, so their entries produce nothing here
    /// (`Self::bar_device_use`, `Self::bar_form_use`).
    pub fn confirm_bar_slot(
        &self,
        slot: usize,
        own_entity: u32,
    ) -> Option<(&'static str, Vec<u8>)> {
        if !self.active {
            return None;
        }
        let entry = self.selected_bar(slot)?;
        let action = match entry.action {
            HudBarAction::Device { .. } => return None,
            HudBarAction::Power(row) if forms::ALL.contains(&row) => return None,
            HudBarAction::Power(row) => ClassicAction::UsePower(UsePower {
                row,
                target: own_entity,
                point: [0.0; 3],
                actor: NO_ID,
            }),
            HudBarAction::Consumable { kind, item_id, .. } => {
                let target = if kind == consumable_kind::GRENADE {
                    if !self.target_active || self.target_entity == NO_ID {
                        return None;
                    }
                    self.target_entity
                } else {
                    own_entity
                };
                ClassicAction::UseConsumable(UseConsumable {
                    kind,
                    flags: 0,
                    target,
                    item_id,
                    actor: NO_ID,
                })
            }
            HudBarAction::Mine { item_id, .. } => ClassicAction::UseConsumable(UseConsumable {
                kind: consumable_kind::MINE,
                flags: 0,
                target: own_entity,
                item_id,
                actor: NO_ID,
            }),
        };
        Some((action.input_name(), action.encode_payload()))
    }

    /// The use of the device that action bar `slot` shows, by the character
    /// `own_entity`, on itself. It is the same action the inventory's Use
    /// button sends, so the device does what it does from the inventory, and
    /// the host refuses it where it refuses the inventory's use. None when the
    /// slot shows no device or no character is controlled.
    pub fn bar_device_use(&self, slot: usize, own_entity: u32) -> Option<sim::action::Action> {
        if !self.active || own_entity == NO_ID {
            return None;
        }
        let HudBarAction::Device { item_id, .. } = self.selected_bar(slot)?.action else {
            return None;
        };
        Some(sim::action::Action::UseItem {
            who: own_entity,
            item: item_id,
            target: own_entity,
        })
    }

    /// The change to the Form that action bar `slot` shows. It is the same
    /// action the Next Form key sends. A Form is a row of `spells.2da` like a
    /// Force power, but the character does not cast it, so a queued cast of it
    /// does nothing. None when the slot shows no Form.
    pub fn bar_form_use(&self, slot: usize) -> Option<sim::action::Action> {
        if !self.active {
            return None;
        }
        match self.selected_bar(slot)?.action {
            HudBarAction::Power(row) if forms::ALL.contains(&row) => {
                Some(sim::action::Action::Form(row))
            }
            _ => None,
        }
    }

    /// Confirms action bar `slot`. A Classic action goes to `send`
    /// (`Self::confirm_bar_slot`), and a device's use and a change of Form go
    /// to `act` (`Self::bar_device_use`, `Self::bar_form_use`).
    fn confirm_bar(
        &self,
        slot: usize,
        own_entity: u32,
        send: &mut impl FnMut(&str, Vec<u8>),
        act: &mut impl FnMut(sim::action::Action),
    ) {
        if let Some((name, payload)) = self.confirm_bar_slot(slot, own_entity) {
            send(name, payload);
        } else if let Some(action) =
            (self.bar_device_use(slot, own_entity)).or_else(|| self.bar_form_use(slot))
        {
            act(action);
        }
    }

    /// Produces the `(input_name, payload)` for confirming target column `col`
    /// using [`ClassicAction`].
    pub fn confirm_target_col(&self, col: usize) -> Option<(&'static str, Vec<u8>)> {
        if !self.target_active || self.target_entity == NO_ID {
            return None;
        }
        let entry = self.selected_target(col)?;
        let target = self.target_entity;
        let action = match entry.action {
            HudTargetAction::Attack => ClassicAction::attack(target),
            HudTargetAction::Feat(row) => ClassicAction::UseFeat(UseFeat {
                row,
                target,
                actor: NO_ID,
            }),
            HudTargetAction::Power(row) => ClassicAction::UsePower(UsePower {
                row,
                target,
                point: [0.0; 3],
                actor: NO_ID,
            }),
            HudTargetAction::Grenade { item_id, .. } => {
                ClassicAction::UseConsumable(UseConsumable {
                    kind: consumable_kind::GRENADE,
                    flags: 0,
                    target,
                    item_id,
                    actor: NO_ID,
                })
            }
            HudTargetAction::EngineChoice(_) => return None,
        };
        Some((action.input_name(), action.encode_payload()))
    }

    /// Unified mouse / HUD UI event handler (`ui_view.rs`). Returns `true`
    /// when the event belonged to the Classic HUD bar or target menu. Classic
    /// actions go to `send`, and a device's use goes to `act`.
    pub fn handle_ui_event(
        &mut self,
        kind: UiEventKind,
        input_id: &str,
        arg: i32,
        own_entity: u32,
        mut send: impl FnMut(&str, Vec<u8>),
        mut act: impl FnMut(sim::action::Action),
    ) -> bool {
        if self.active {
            match (kind, input_id) {
                (UiEventKind::RightClick | UiEventKind::WheelDown, "rtwp_action_slot")
                | (UiEventKind::Click, "rtwp_action_down") => {
                    if let Ok(slot) = usize::try_from(arg)
                        && self.cycle_bar(slot, 1)
                    {
                        send(MENU_USED, Vec::new());
                    }
                    return true;
                }
                (UiEventKind::WheelUp, "rtwp_action_slot")
                | (UiEventKind::Click, "rtwp_action_up") => {
                    if let Ok(slot) = usize::try_from(arg)
                        && self.cycle_bar(slot, -1)
                    {
                        send(MENU_USED, Vec::new());
                    }
                    return true;
                }
                (UiEventKind::Click, "rtwp_action_slot") => {
                    if let Ok(slot) = usize::try_from(arg) {
                        self.confirm_bar(slot, own_entity, &mut send, &mut act);
                    }
                    return true;
                }
                (UiEventKind::Click, "rtwp_queue_cancel") => {
                    if let Ok(slot) = u8::try_from(arg) {
                        let action = ClassicAction::QueueCancel { slot, actor: NO_ID };
                        send(action.input_name(), action.encode_payload());
                    }
                    return true;
                }
                _ => {}
            }
        }

        if self.target_active {
            match (kind, input_id) {
                (UiEventKind::RightClick | UiEventKind::WheelDown, "rtwp_target_slot")
                | (UiEventKind::Click, "rtwp_target_down") => {
                    if let Ok(col) = usize::try_from(arg)
                        && self.cycle_target(col, 1)
                    {
                        send(MENU_USED, Vec::new());
                    }
                    return true;
                }
                (UiEventKind::WheelUp, "rtwp_target_slot")
                | (UiEventKind::Click, "rtwp_target_up") => {
                    if let Ok(col) = usize::try_from(arg)
                        && self.cycle_target(col, -1)
                    {
                        send(MENU_USED, Vec::new());
                    }
                    return true;
                }
                (UiEventKind::Click, "rtwp_target_slot") => {
                    if let Ok(col) = usize::try_from(arg) {
                        if col < 3 {
                            self.selected_target_col = col;
                        }
                        if let Some((name, payload)) = self.confirm_target_col(col) {
                            send(name, payload);
                        }
                    }
                    return true;
                }
                _ => {}
            }
        }

        false
    }

    /// Moves gamepad personal action bar selection left/right across the bar
    /// slots (`0..bar_slots.len()`), wrapping cleanly at both ends.
    pub fn select_bar_slot(&mut self, delta: i32) {
        let len = self.bar_slots.len();
        if len == 0 {
            self.selected_bar_slot = 0;
            return;
        }
        let cur = self.selected_bar_slot.min(len - 1);
        self.selected_bar_slot = (cur as i32 + delta).rem_euclid(len as i32) as usize;
    }

    /// Unified gamepad personal action bar navigation handler (`LB` held).
    ///
    /// `LB` + D-pad Left/Right moves across the personal action bar slots
    /// (Medpacs, Stims, Shields, Self Force Powers, Mines, TSL Forms).
    /// `LB` + D-pad Up/Down cycles the highlighted slot's entries (sending
    /// `menu_used` once when the entry actually changes). `LB` + A (`confirm`)
    /// uses or queues the highlighted slot through [`Self::confirm_bar_slot`],
    /// or uses its device or takes its Form (`act`, `Self::confirm_bar`).
    #[allow(clippy::too_many_arguments)]
    pub fn handle_bar_gamepad_nav(
        &mut self,
        left: bool,
        right: bool,
        up: bool,
        down: bool,
        confirm: bool,
        own_entity: u32,
        mut send: impl FnMut(&str, Vec<u8>),
        mut act: impl FnMut(sim::action::Action),
    ) {
        if !self.active || self.bar_slots.is_empty() {
            return;
        }
        if left {
            self.select_bar_slot(-1);
        } else if right {
            self.select_bar_slot(1);
        }
        let slot = self.selected_bar_slot.min(self.bar_slots.len() - 1);
        self.selected_bar_slot = slot;
        if (up && self.cycle_bar(slot, -1)) || (down && self.cycle_bar(slot, 1)) {
            send(MENU_USED, Vec::new());
        }
        if confirm {
            self.confirm_bar(slot, own_entity, &mut send, &mut act);
        }
    }

    /// The action bar's slot of the medpacs, where it has one.
    pub fn medpac_slot(&self) -> Option<usize> {
        (self.layout.iter()).position(|slot| *slot == HudSlotKind::Medpacs)
    }

    /// Uses the selected entry of action bar slot `slot` at once, as its number
    /// key does in the original games.
    pub fn use_bar_slot(
        &self,
        slot: usize,
        own_entity: u32,
        mut send: impl FnMut(&str, Vec<u8>),
        mut act: impl FnMut(sim::action::Action),
    ) {
        if self.active {
            self.confirm_bar(slot, own_entity, &mut send, &mut act);
        }
    }

    /// Unified gamepad HUD navigation handler (`pad.rs`, Part 4.4).
    ///
    /// D-pad Left/Right moves across the 3 target columns. D-pad Up/Down
    /// cycles the selected column's entries (sending `menu_used` once when the
    /// entry actually changes). `confirm` (A / R) queues the selected entry
    /// through the exact same [`Self::confirm_target_col`] function as mouse
    /// clicks.
    pub fn handle_gamepad_nav(
        &mut self,
        left: bool,
        right: bool,
        up: bool,
        down: bool,
        confirm: bool,
        mut send: impl FnMut(&str, Vec<u8>),
    ) {
        if !self.target_active {
            return;
        }
        if left {
            self.select_target_col(-1);
        } else if right {
            self.select_target_col(1);
        }
        let col = self.selected_target_col.min(2);
        if (up && self.cycle_target(col, -1)) || (down && self.cycle_target(col, 1)) {
            send(MENU_USED, Vec::new());
        }
        if confirm && let Some((name, payload)) = self.confirm_target_col(col) {
            send(name, payload);
        }
    }

    /// Publishes the current selected icons and gamepad column from this one
    /// model onto the UI data bus for `hud_mod`, so the view layer and HUD
    /// controls always agree with the model.
    pub fn publish_to_bus(&self, bus: &mut UiDataBus, hud_mod: &str) {
        for (col, key) in TARGET_SLOT_KEYS.iter().enumerate() {
            let icon = if self.target_active {
                self.selected_target(col)
                    .map(|e| e.icon.clone())
                    .filter(|s| !s.is_empty())
            } else {
                None
            };
            bus.set_mod(hud_mod, key, BusValue::Icon(icon));
        }
        let col = self.selected_target_col.min(2);
        bus.set_mod(
            hud_mod,
            "soft_lock_col",
            BusValue::Text(["0", "1", "2"][col].to_string()),
        );
        for (slot, key) in ACTION_SLOT_KEYS.iter().enumerate() {
            let icon = if self.active && slot < self.bar_slots.len() {
                self.selected_bar(slot)
                    .map(|e| e.icon.clone())
                    .filter(|s| !s.is_empty())
            } else {
                None
            };
            bus.set_mod(hud_mod, key, BusValue::Icon(icon));
        }
    }

    /// Rebuilds the Classic personal action bar from `snapshot` and `layout`,
    /// returning the `BarSlot` view models for the engine HUD.
    pub fn rebuild_bar(
        &mut self,
        assets: Option<&mut ui::assets::GuiAssets>,
        snapshot: &Snapshot,
        (body, sheet, fighter): (SimId, &Sheet, &Fighter),
        library: Option<&Arc<sim::script::Library>>,
        layout: &[HudSlotKind],
    ) -> Vec<BarSlot> {
        let mut assets = assets;
        let items = gather_exact_items(snapshot, body, sheet, fighter, library);
        let shapes = force::Shapes::of(library.map(Arc::as_ref));

        let mut slots: Vec<Vec<HudBarEntry>> = vec![Vec::new(); layout.len()];
        for (slot_idx, &slot_kind) in layout.iter().enumerate() {
            match slot_kind {
                HudSlotKind::ForcePowers => {
                    let mut rows: Vec<u16> = sheet.powers.rows().collect();
                    rows.sort_unstable();
                    for row in rows {
                        if forms::ALL.contains(&row) {
                            continue;
                        }
                        let own_side = shapes
                            .of_row(row)
                            .map(|(p, _)| force::on_own_side(p))
                            .unwrap_or_else(|| {
                                assets
                                    .as_deref_mut()
                                    .and_then(|a| {
                                        a.cell("spells", usize::from(row), "hostilesetting")
                                    })
                                    .is_some_and(|v| v.trim() == "0")
                            });
                        if !own_side {
                            continue;
                        }
                        let spell_row = force::data_row(row);
                        let icon = match assets.as_deref_mut() {
                            Some(a) => {
                                let Some(icon) =
                                    a.cell("spells", usize::from(spell_row), "iconresref")
                                else {
                                    continue;
                                };
                                if icon.is_empty() {
                                    continue;
                                }
                                icon
                            }
                            None => format!("spell_{spell_row}"),
                        };
                        slots[slot_idx].push(HudBarEntry {
                            icon,
                            count: None,
                            dim: fighter.fp < 100,
                            action: HudBarAction::Power(row),
                        });
                    }
                }
                HudSlotKind::Medpacs => {
                    push_consumables(
                        &mut slots[slot_idx],
                        &items,
                        &[items::Shelf::Medpac],
                        assets.as_deref_mut(),
                    );
                }
                HudSlotKind::Stims => {
                    push_consumables(
                        &mut slots[slot_idx],
                        &items,
                        &[items::Shelf::Stim],
                        assets.as_deref_mut(),
                    );
                }
                HudSlotKind::Shields => {
                    push_consumables(
                        &mut slots[slot_idx],
                        &items,
                        &[items::Shelf::Shield],
                        assets.as_deref_mut(),
                    );
                }
                HudSlotKind::StimsAndShields => {
                    push_consumables(
                        &mut slots[slot_idx],
                        &items,
                        &[items::Shelf::Stim, items::Shelf::Shield],
                        assets.as_deref_mut(),
                    );
                }
                HudSlotKind::Grenades => {
                    push_consumables(
                        &mut slots[slot_idx],
                        &items,
                        &[items::Shelf::Grenade],
                        assets.as_deref_mut(),
                    );
                }
                HudSlotKind::Mines => {
                    push_mines(&mut slots[slot_idx], &items, assets.as_deref_mut());
                }
                HudSlotKind::GrenadesAndMines => {
                    push_consumables(
                        &mut slots[slot_idx],
                        &items,
                        &[items::Shelf::Grenade],
                        assets.as_deref_mut(),
                    );
                    push_mines(&mut slots[slot_idx], &items, assets.as_deref_mut());
                }
                HudSlotKind::Forms => {
                    for row in known_forms(sheet) {
                        let icon = match assets.as_deref_mut() {
                            Some(a) => {
                                let Some(icon) = a.cell("spells", usize::from(row), "iconresref")
                                else {
                                    continue;
                                };
                                if icon.is_empty() {
                                    continue;
                                }
                                icon
                            }
                            None => format!("form_{row}"),
                        };
                        slots[slot_idx].push(HudBarEntry {
                            icon,
                            count: None,
                            dim: false,
                            action: HudBarAction::Power(row),
                        });
                    }
                }
            }
        }

        self.layout = layout.to_vec();
        if self.bar_indices.len() != slots.len() {
            self.bar_indices.resize(slots.len(), 0);
        }
        for (i, list) in slots.iter().enumerate() {
            if list.is_empty() {
                self.bar_indices[i] = 0;
            } else {
                self.bar_indices[i] %= list.len();
            }
        }
        self.bar_slots = slots;
        if !self.bar_slots.is_empty() {
            self.selected_bar_slot %= self.bar_slots.len();
        } else {
            self.selected_bar_slot = 0;
        }
        self.active = true;

        (0..self.bar_slots.len())
            .map(|i| {
                let kinds = self.bar_slots[i].len().min(usize::from(u8::MAX)) as u8;
                let lit = self.bar_nav_active && i == self.selected_bar_slot;
                match self.selected_bar(i) {
                    Some(entry) => BarSlot {
                        icon: Some(entry.icon.clone()),
                        count: entry.count,
                        dim: entry.dim,
                        lit,
                        kinds,
                        ..BarSlot::default()
                    },
                    None => BarSlot {
                        lit,
                        kinds: 0,
                        ..BarSlot::default()
                    },
                }
            })
            .collect()
    }

    /// Rebuilds the 3-column hostile target menu from `snapshot` for `me`
    /// targeting `target_entity`, returning the 3 `TargetAction` view models.
    pub fn rebuild_target_cols(
        &mut self,
        assets: Option<&mut ui::assets::GuiAssets>,
        snapshot: &Snapshot,
        level: &Level,
        me: &EntityState,
        sheet: Option<Sheet>,
        target_entity: u32,
    ) -> Vec<TargetAction> {
        let mut assets = assets;
        let mut cols: [Vec<HudTargetEntry>; 3] = std::array::from_fn(|_| Vec::new());

        // Column 0: Basic Attack + leader's known combat feats for their weapon.
        let attack_label = assets
            .as_deref()
            .and_then(|a| a.text(Source::Campaign, 375))
            .unwrap_or_else(|| b"Attack".to_vec());
        cols[0].push(HudTargetEntry {
            icon: "i_attack".into(),
            label: attack_label,
            action: HudTargetAction::Attack,
            count: None,
        });

        if let Some(sheet) = sheet {
            push_weapon_feats(&mut cols[0], &sheet, assets.as_deref_mut());

            // Column 1: Known offensive Force powers (`!force::on_own_side`).
            let library = level.scripts();
            let shapes = force::Shapes::of(library.map(Arc::as_ref));
            let mut rows: Vec<u16> = sheet.powers.rows().collect();
            rows.sort_unstable();
            for row in rows {
                if forms::ALL.contains(&row) {
                    continue;
                }
                let offensive = shapes
                    .of_row(row)
                    .map(|(p, _)| !force::on_own_side(p))
                    .unwrap_or_else(|| {
                        assets
                            .as_deref_mut()
                            .and_then(|a| a.cell("spells", usize::from(row), "hostilesetting"))
                            .is_some_and(|v| v.trim() == "1")
                    });
                if !offensive {
                    continue;
                }
                let spell_row = force::data_row(row);
                let (icon, label) = match assets.as_deref_mut() {
                    Some(a) => {
                        let Some(icon) = a.cell("spells", usize::from(spell_row), "iconresref")
                        else {
                            continue;
                        };
                        if icon.is_empty() {
                            continue;
                        }
                        let label = a
                            .cell_text("spells", usize::from(spell_row), "name")
                            .unwrap_or_else(Vec::new);
                        (icon, label)
                    }
                    None => (
                        format!("spell_{spell_row}"),
                        format!("Power {spell_row}").into_bytes(),
                    ),
                };
                cols[1].push(HudTargetEntry {
                    icon,
                    label,
                    action: HudTargetAction::Power(row),
                    count: None,
                });
            }

            // Column 2: Carried grenades with exact `item_id`.
            if let Some(fighter) = me.fighter.as_ref() {
                let items = gather_exact_items(snapshot, me.id, &sheet, fighter, library);
                for item in items
                    .iter()
                    .filter(|it| it.shelf == Some(items::Shelf::Grenade) && it.count > 0)
                {
                    let (icon, label) = match assets.as_deref_mut() {
                        Some(a) => {
                            let Some(icon) = item
                                .template
                                .as_deref()
                                .and_then(|t| Some(a.item_ref(t)?.icon.clone()))
                                .or_else(|| a.cell("spells", usize::from(item.row), "iconresref"))
                                .filter(|s| !s.is_empty())
                            else {
                                continue;
                            };
                            let label = item
                                .template
                                .as_deref()
                                .and_then(|t| Some(a.item_ref(t)?.name.clone()))
                                .unwrap_or_else(|| b"Grenade".to_vec());
                            (icon, label)
                        }
                        None => (
                            format!("grenade_{}", item.row),
                            format!("Grenade {}", item.item_id).into_bytes(),
                        ),
                    };
                    cols[2].push(HudTargetEntry {
                        icon,
                        label,
                        action: HudTargetAction::Grenade {
                            item_id: item.item_id,
                            spell_row: item.row,
                        },
                        count: Some(u16::try_from(item.count).unwrap_or(u16::MAX)),
                    });
                }
            }
        }

        for (i, list) in cols.iter().enumerate() {
            if list.is_empty() {
                self.target_indices[i] = 0;
            } else {
                self.target_indices[i] %= list.len();
            }
        }
        self.target_cols = cols;
        self.target_entity = target_entity;
        self.target_active = true;

        (0..3)
            .map(|col| match self.selected_target(col) {
                Some(entry) => TargetAction {
                    icon: entry.icon.clone(),
                    label: entry.label.clone(),
                    cycle: self.target_cols[col].len() > 1,
                    count: entry.count,
                },
                None => TargetAction::default(),
            })
            .collect()
    }

    /// Rebuilds the Classic target menu for a bashable door or attackable
    /// placeable: Column 0 holds Bash / Attack + the leader's weapon combat
    /// feats (queued through Classic combat just like creature attacks,
    /// working paused and unpaused), while subsequent columns hold any
    /// non-combat lock actions (Security, TSL Lock Mine) as `EngineChoice`s.
    pub fn rebuild_object_target_cols(
        &mut self,
        assets: Option<&mut ui::assets::GuiAssets>,
        sheet: Option<Sheet>,
        target_entity: u32,
        primary_label: Vec<u8>,
        extra_cols: [Vec<HudTargetEntry>; 2],
        hostile: bool,
    ) -> Vec<TargetAction> {
        let mut cols: [Vec<HudTargetEntry>; 3] = std::array::from_fn(|_| Vec::new());
        cols[0].push(HudTargetEntry {
            icon: "i_attack".into(),
            label: primary_label,
            action: HudTargetAction::Attack,
            count: None,
        });
        if let Some(sheet) = sheet {
            push_weapon_feats(&mut cols[0], &sheet, assets);
        }
        let mut next_col = 1usize;
        for extra in extra_cols {
            if !extra.is_empty() && next_col < 3 {
                cols[next_col] = extra;
                next_col += 1;
            }
        }
        for (i, list) in cols.iter().enumerate() {
            if list.is_empty() {
                self.target_indices[i] = 0;
            } else {
                self.target_indices[i] %= list.len();
            }
        }
        if self.target_entity != target_entity
            || cols.get(self.selected_target_col).is_none_or(Vec::is_empty)
        {
            self.selected_target_col = 0;
        }
        self.target_cols = cols;
        self.target_entity = target_entity;
        self.target_active = true;

        let shown_cols = if hostile { 3 } else { next_col };
        (0..shown_cols)
            .map(|col| match self.selected_target(col) {
                Some(entry) => TargetAction {
                    icon: entry.icon.clone(),
                    label: entry.label.clone(),
                    cycle: self.target_cols[col].len() > 1,
                    count: entry.count,
                },
                None => TargetAction::default(),
            })
            .collect()
    }
}

/// Appends the leader's known weapon-appropriate combat feats (melee or
/// ranged) into target column 0 (`Attack` / `Bash`).
fn push_weapon_feats(
    col0: &mut Vec<HudTargetEntry>,
    sheet: &Sheet,
    mut assets: Option<&mut ui::assets::GuiAssets>,
) {
    let ranged = sheet.main_weapon().delivery.ranged();
    let feat_lines: &[FeatLine] = if ranged {
        &[
            FeatLine::RapidShot,
            FeatLine::PowerBlast,
            FeatLine::SniperShot,
        ]
    } else {
        &[
            FeatLine::Flurry,
            FeatLine::PowerAttack,
            FeatLine::CriticalStrike,
            FeatLine::ShieldBreaker,
        ]
    };
    for &line in feat_lines {
        if let Some(row) = line.known(sheet) {
            let (icon, label) = match assets.as_deref_mut() {
                Some(a) => {
                    let Some(icon) = a.cell("feat", usize::from(row), "icon") else {
                        continue;
                    };
                    if icon.is_empty() {
                        continue;
                    }
                    let label = a
                        .cell_text("feat", usize::from(row), "name")
                        .unwrap_or_else(Vec::new);
                    (icon, label)
                }
                None => (format!("feat_{row}"), format!("Feat {row}").into_bytes()),
            };
            col0.push(HudTargetEntry {
                icon,
                label,
                action: HudTargetAction::Feat(row),
                count: None,
            });
        }
    }
}

/// Classifies a `combat::items::Use` into its `mod_abi::sim_v7::consumable_kind`.
pub fn consumable_kind_of(u: items::Use) -> u8 {
    match u {
        items::Use::Heal { droid: true, .. } | items::Use::Activated => consumable_kind::REPAIR_KIT,
        items::Use::Heal { droid: false, .. } | items::Use::Squad { .. } => consumable_kind::MEDPAC,
        items::Use::Antidote => consumable_kind::ANTIDOTE,
        items::Use::Stim(_) => consumable_kind::STIM,
        items::Use::Shield { .. } => consumable_kind::SHIELD,
        items::Use::Grenade | items::Use::Launcher => consumable_kind::GRENADE,
    }
}

/// Gathers every usable consumable and mine for `body` from `snapshot.goods`,
/// preserving each distinct item's exact `item_id` (grouping identical stacks
/// of the same `(row, template)` under the lowest `item_id`, ordered by
/// `(row, item_id)`). Falls back to `sheet.items` when no `library` goods exist.
fn gather_exact_items(
    snapshot: &Snapshot,
    body: SimId,
    sheet: &Sheet,
    fighter: &Fighter,
    library: Option<&Arc<sim::script::Library>>,
) -> Vec<ExactItem> {
    let mut out: Vec<ExactItem> = Vec::new();
    let mut seen_rows: Vec<u16> = Vec::new();

    if let Some(library) = library {
        let catalog = library.items();
        // Consumables grouped by (spell_row, template), each with its lowest
        // item id and its total count.
        let mut consumables: BTreeMap<(u16, String), ExactItem> = BTreeMap::new();
        // Mines grouped by (trap_row, template) -> (min_item_id, total_count).
        let mut mines: BTreeMap<(u8, String), (u32, u32)> = BTreeMap::new();

        for &(item_id, ref item) in &snapshot.goods.items {
            if item.holder != PARTY && item.holder != body.0 {
                continue;
            }
            let Some(facts) = snapshot.goods.facts(catalog, &item.template) else {
                continue;
            };
            if let Some(trap_row) = facts.trap {
                if item.slot.is_none() && item.stack > 0 {
                    mines
                        .entry((trap_row, item.template.clone()))
                        .and_modify(|(min_id, count)| {
                            *min_id = (*min_id).min(item_id);
                            *count = count.saturating_add(u32::from(item.stack));
                        })
                        .or_insert((item_id, u32::from(item.stack)));
                }
                continue;
            }
            if !facts.ready(item.slot.is_some()) || !facts.fits(sheet.race) {
                continue;
            }
            let uses = u32::from(item.uses(facts));
            if uses == 0 {
                continue;
            }
            // A carried item whose row no item kind takes is listed when it
            // is a device (`sim::inventory::device_row`), as the original
            // games list it in the personal action menu.
            let device = sim::inventory::device_row(facts, sheet.race, |row| library.item_row(row));
            let Some(row) = facts.combat_row().or(device) else {
                continue;
            };
            let device = device.is_some();
            let known_use = items::use_of(row);
            if known_use.is_none() {
                let row_use = library.item_row(row);
                if !row_use.scripted || !row_use.on_user {
                    continue;
                }
            }
            let use_kind = known_use.unwrap_or(items::Use::Activated);
            if use_kind == items::Use::Launcher
                && !sheet.gear.has(sim::combat::gear::traits::WRIST_LAUNCHER)
            {
                continue;
            }
            consumables
                .entry((row, item.template.clone()))
                .and_modify(|listed| {
                    listed.item_id = listed.item_id.min(item_id);
                    listed.count = listed.count.saturating_add(uses);
                })
                .or_insert_with(|| ExactItem {
                    item_id,
                    kind: consumable_kind_of(use_kind),
                    shelf: Some(use_kind.shelf()),
                    row,
                    trap_row: None,
                    count: uses,
                    template: Some(item.template.clone()),
                    device,
                });
        }

        seen_rows.extend(consumables.values().map(|listed| listed.row));
        out.extend(consumables.into_values());
        for ((trap_row, template), (item_id, count)) in mines {
            out.push(ExactItem {
                item_id,
                kind: consumable_kind::MINE,
                shelf: None,
                row: u16::from(trap_row),
                trap_row: Some(trap_row),
                count,
                template: Some(template),
                device: false,
            });
        }
    }

    // Fallback: carried `Sheet::items` rows not already covered by `goods.items`
    // (used in arena/box levels with no item catalog).
    for (slot, carried) in sheet.items.iter().enumerate() {
        let Some(carried) = carried else {
            continue;
        };
        if seen_rows.contains(&carried.row) {
            continue;
        }
        let use_kind = carried.kind();
        if use_kind == items::Use::Launcher
            && !sheet.gear.has(sim::combat::gear::traits::WRIST_LAUNCHER)
        {
            continue;
        }
        let left = u32::from(carried.count.saturating_sub(fighter.pack.used[slot]));
        if left == 0 {
            continue;
        }
        out.push(ExactItem {
            item_id: 0x8000_0000 | (slot as u32),
            kind: consumable_kind_of(use_kind),
            shelf: Some(use_kind.shelf()),
            row: carried.row,
            trap_row: None,
            count: left,
            template: None,
            device: false,
        });
    }

    out
}

fn push_consumables(
    slot: &mut Vec<HudBarEntry>,
    items: &[ExactItem],
    shelves: &[items::Shelf],
    mut assets: Option<&mut ui::assets::GuiAssets>,
) {
    for &shelf in shelves {
        for item in items
            .iter()
            .filter(|it| it.shelf == Some(shelf) && it.count > 0)
        {
            let icon = match assets.as_deref_mut() {
                Some(a) => {
                    let Some(icon) = item
                        .template
                        .as_deref()
                        .and_then(|t| Some(a.item_ref(t)?.icon.clone()))
                        .or_else(|| a.cell("spells", usize::from(item.row), "iconresref"))
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    icon
                }
                None => format!("item_{}", item.row),
            };
            // A device shows no count, as on the action bar.
            let (count, action) = if item.device {
                let action = HudBarAction::Device {
                    item_id: item.item_id,
                    spell_row: item.row,
                };
                (None, action)
            } else {
                let action = HudBarAction::Consumable {
                    kind: item.kind,
                    item_id: item.item_id,
                    spell_row: item.row,
                };
                (Some(item.count), action)
            };
            slot.push(HudBarEntry {
                icon,
                count,
                dim: false,
                action,
            });
        }
    }
}

fn push_mines(
    slot: &mut Vec<HudBarEntry>,
    items: &[ExactItem],
    mut assets: Option<&mut ui::assets::GuiAssets>,
) {
    for item in items
        .iter()
        .filter(|it| it.trap_row.is_some() && it.count > 0)
    {
        let Some(trap_row) = item.trap_row else {
            continue;
        };
        let icon = match assets.as_deref_mut() {
            Some(a) => {
                let Some(icon) = item
                    .template
                    .as_deref()
                    .and_then(|t| Some(a.item_ref(t)?.icon.clone()))
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                icon
            }
            None => format!("mine_{trap_row}"),
        };
        slot.push(HudBarEntry {
            icon,
            count: Some(item.count),
            dim: false,
            action: HudBarAction::Mine {
                item_id: item.item_id,
                trap_row,
            },
        });
    }
}
