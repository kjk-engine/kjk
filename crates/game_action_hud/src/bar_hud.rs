//! Real-time action bar HUD rendering helpers and slot view-model builder.
//!
//! Shared slot icons, names, descriptions, and status helpers for `bar_view`,
//! `bar_setup_view`, and `wheel_view`.

use bevy::prelude::*;
use kjk_game::hud_api::{
    ActiveRules, BAR, BarUse, HudShown, KeyAction as Action, OwnSeat, PresentedSnapshot, Prompts,
    SceneSwap, Ui, UiStepped, body_sheet, described_row, hud_installed, item_icon,
};
use sim::combat::{force, items};
use sim::traps::LaidKit;

use crate::bar_view::{Means, lit, payable, usable, with_bar};
use crate::pick_view::{Kind, LabelOn, Picking, chosen, counted, item_name, kinds, table_name};

/// Populates the real-time 10-slot action bar on `ui.vm.hud` and updates the
/// `feats_lit` dump fact after `hud::show` builds the base HUD view-model.
pub struct BarHudPlugin;

impl Plugin for BarHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            show_bar
                .run_if(hud_installed)
                .after(HudShown)
                .before(console::ConsoleQueue)
                .before(UiStepped),
        );
    }
}

/// What the label says (`pick_view::Picking::label`).
type Label = (LabelOn, Vec<u8>, f32);

/// The bar slots the HUD shows, and the label over one of them: the slot,
/// the words and their opacity (`HudView::bar_label`).
type BarShown = (Vec<ui::vm::BarSlot>, Option<(usize, Vec<u8>, f32)>);

/// The item that each kind's bar slot uses now, by `Shelf`
/// (`pick_view::chosen`). A kind the character has none left of has none.
pub type Chosen = [Option<Kind>; items::Shelf::ALL.len()];

/// How a bar slot stands this frame, apart from its icon and its key.
#[derive(Debug, Clone, Copy, Default)]
struct SlotNow {
    /// The character can use what the slot contains now and has the Force
    /// points to start it (`bar_view::usable`, `bar_view::payable`).
    ready: bool,
    /// What the slot contains is on (`bar_view::lit`).
    on: bool,
}

/// An item template of each kind, by `Shelf`, whose icon a kind's slot
/// shows while the character has none of that kind left. Each list is tried
/// in order, because the two games name their energy shields differently.
pub const SHELF_ICONS: [&[&str]; items::Shelf::ALL.len()] = [
    &["g_i_medeqpmnt01"],
    &["g_i_adrnaline001"],
    &["g_i_frarmbnds01", "a_shield_01"],
    &["g_w_fraggren01"],
    &["w_rocket_01", "w_dart_01", "g_w_fraggren01"],
];
/// The item template whose icon the mine slot shows when the party has
/// no kit to lay (`sim::traps::laid_kit`), a mine kit that both games have.
pub const MINE_ICON: &str = "g_i_trapkit001";
/// The HUD's own stealth toggle picture (`TB_STEALTH`), which the stealth
/// mode slot shows.
const STEALTH_ICON: &str = "i_mistealth";

/// The kit the character whose own sheet is `sheet` lays next, as the lay
/// picks it (`sim::next_mine_kit`), under the session's rule book.
pub fn laid_kit(
    snapshot: &sim::Snapshot,
    level: &sim::Level,
    sheets: (&sim::combat::Sheet, &sim::combat::Fighter),
    active: Option<&ActiveRules>,
) -> Option<sim::traps::LaidKit> {
    let book = active.map_or(&rules::DEFAULTS, |active| &*active.0);
    sim::next_mine_kit(&snapshot.goods, level, sheets, snapshot.time_ms, book)
}

/// What the party has that the bar's slots show: the item each kind's
/// slot uses now (`chosen`), the kit the next mine lay sets (`mine`), and
/// the devices the party has (`devices`, `bar_view::Means::devices`).
#[derive(Clone, Copy)]
pub struct Stock<'a> {
    pub chosen: &'a Chosen,
    pub mine: Option<&'a LaidKit>,
    pub devices: &'a [sim::inventory::Device],
}

impl Stock<'_> {
    /// The template of the device that casts `spells.2da` row `row`.
    fn device(&self, row: u16) -> Option<&str> {
        let device = self.devices.iter().find(|device| device.row == row)?;
        Some(device.template.as_str())
    }
}

/// The icon of what a bar slot contains.
pub fn bar_icon(
    assets: &mut ui::assets::GuiAssets,
    content: sim::combat::bar::Content,
    sheet: &sim::combat::Sheet,
    stock: Stock,
) -> Option<String> {
    use sim::combat::bar::Content;
    let Stock { chosen, mine, .. } = stock;
    match content {
        Content::Power(row) => {
            assets.cell("spells", usize::from(force::data_row(row)), "iconresref")
        }
        Content::Item(shelf) => {
            let template = chosen[shelf as usize]
                .as_ref()
                .and_then(|kind| kind.template.as_deref());
            let stock = SHELF_ICONS[shelf as usize].iter().copied();
            item_icon(assets, template.into_iter().chain(stock))
        }
        Content::Mine => item_icon(
            assets,
            mine.map(|kit| kit.template.as_str())
                .into_iter()
                .chain([MINE_ICON]),
        ),
        Content::Feat(line) => {
            let row = line.known(sheet).or(line.rows().first().copied())?;
            assets.cell("feat", usize::from(row), "icon")
        }
        Content::Stealth => Some(STEALTH_ICON.into()),
        Content::Device(row) => item_icon(assets, stock.device(row)),
    }
}

/// The name of Pull, which has no `spells.2da` row of its own to name it.
pub const PULL_NAME: &[u8] = b"Force Pull";

/// The name the power wheel and the bar setup screen show for `content`.
pub fn bar_name(
    ui: &mut Ui,
    content: sim::combat::bar::Content,
    sheet: &sim::combat::Sheet,
    stock: Stock,
) -> Vec<u8> {
    use sim::combat::bar::Content;
    let Stock { chosen, mine, .. } = stock;
    let name = match content {
        Content::Power(force::PULL) => Some(PULL_NAME.to_vec()),
        Content::Power(row) => table_name(ui, "spells", usize::from(row)).or_else(|| {
            force::companion_feat_of(row).and_then(|feat| table_name(ui, "feat", usize::from(feat)))
        }),
        Content::Item(shelf) => chosen[shelf as usize]
            .as_ref()
            .and_then(|kind| item_name(ui, kind)),
        Content::Mine => ui.assets.as_mut().and_then(|assets| {
            let template = mine.map_or(MINE_ICON, |kit| kit.template.as_str());
            Some(assets.item_ref(template)?.name.clone())
        }),
        Content::Feat(line) => line
            .known(sheet)
            .or(line.rows().first().copied())
            .and_then(|row| table_name(ui, "feat", usize::from(row))),
        Content::Stealth => table_name(ui, "skills", sim::combat::sheet::skills::STEALTH),
        Content::Device(row) => stock
            .device(row)
            .zip(ui.assets.as_mut())
            .and_then(|(template, assets)| Some(assets.item_ref(template)?.name.clone())),
    };
    name.unwrap_or(Vec::new())
}

/// What the power wheel and the bar setup screen show of `content` for the
/// character `means` describes.
pub fn bar_entry(
    ui: &mut Ui,
    content: sim::combat::bar::Content,
    means: &Means,
    stock: Stock,
) -> ui::vm::WheelEntry {
    use sim::combat::bar::Content;
    let sheet = &means.sheet;
    let Stock { chosen, mine, .. } = stock;
    let icon = ui
        .assets
        .as_mut()
        .and_then(|assets| bar_icon(assets, content, sheet, stock));
    let count = match content {
        Content::Item(shelf) => chosen[shelf as usize].as_ref().map(|kind| kind.left),
        Content::Mine => Some(mine.map_or(0, |kit| kit.left)),
        _ => None,
    };
    ui::vm::WheelEntry {
        icon: icon.unwrap_or(String::new()),
        name: bar_name(ui, content, sheet, stock),
        count,
        dim: !usable(content, means) || !payable(content, means),
        lit: lit(content, sheet, means.fighter),
        ..ui::vm::WheelEntry::default()
    }
}

/// The game's description of `content`, for the bar setup screen.
pub fn bar_description(
    ui: &mut Ui,
    content: sim::combat::bar::Content,
    sheet: &sim::combat::Sheet,
    stock: Stock,
) -> Vec<u8> {
    let chosen = stock.chosen;
    use sim::combat::bar::Content;
    let Some(assets) = ui.assets.as_mut() else {
        return Vec::new();
    };
    let told = match content {
        Content::Power(row) => {
            let spell_row = usize::from(force::data_row(row));
            let has_desc = assets.cell_text("spells", spell_row, "spelldesc").is_some();
            Some(if has_desc {
                described_row(assets, "spells", spell_row, "spelldesc")
            } else if let Some(feat) = force::companion_feat_of(row) {
                described_row(assets, "feat", usize::from(feat), "description")
            } else {
                described_row(assets, "spells", spell_row, "spelldesc")
            })
        }
        Content::Feat(line) => line
            .known(sheet)
            .or(line.rows().first().copied())
            .map(|row| described_row(assets, "feat", usize::from(row), "description"))
            .map(|mut told| {
                told.extend(style_switch(line));
                told
            }),
        Content::Item(shelf) => chosen[shelf as usize]
            .as_ref()
            .and_then(|kind| kind.template.as_ref())
            .and_then(|template| Some(assets.item_ref(template)?.description.clone())),
        Content::Device(row) => stock
            .device(row)
            .and_then(|template| Some(assets.item_ref(template)?.description.clone())),
        Content::Mine | Content::Stealth => None,
    };
    told.unwrap_or(Vec::new())
}

fn style_switch(line: sim::combat::bar::FeatLine) -> Vec<u8> {
    use sim::combat::saber::Style;
    let style = match sim::combat::picks::style_of(line) {
        Some(Style::Fast) => "fast",
        Some(Style::Medium) => "medium",
        Some(Style::Strong) => "strong",
        _ => return Vec::new(),
    };
    fmt_odyssey::code_page_bytes(&format!(
        "\n\nWith a single sword, vibroblade or lightsaber in hand, selecting this feat switches to the {style} saber style."
    ))
}

/// How many different items of each kind the character has, by `Shelf`.
pub type Counts = [u8; items::Shelf::ALL.len()];

/// The item that each kind's bar slot uses now for the party member `body`.
pub fn chosen_items(
    snapshot: &sim::Snapshot,
    (body, sheet, fighter): (sim::SimId, &sim::combat::Sheet, &sim::combat::Fighter),
    library: Option<&std::sync::Arc<sim::script::Library>>,
    picking: Option<&Picking>,
) -> (Chosen, Counts) {
    let kinds = kinds(snapshot, body, sheet, fighter, library);
    let chosen = items::Shelf::ALL.map(|shelf| {
        let pending = picking.and_then(|picking| picking.pending(shelf));
        let now_ms = snapshot.time_ms;
        let on = chosen(&kinds, sheet, fighter, shelf, pending, now_ms);
        on.and_then(|at| kinds[shelf as usize].get(at).cloned())
    });
    let counts = kinds
        .each_ref()
        .map(|list| list.len().min(usize::from(u8::MAX)) as u8);
    (chosen, counts)
}

fn slots_now(means: &Means) -> [SlotNow; sim::combat::bar::SLOTS] {
    means.sheet.bar.slots().map(|content| {
        content.map_or(SlotNow::default(), |content| SlotNow {
            ready: usable(content, means) && payable(content, means),
            on: lit(content, &means.sheet, means.fighter),
        })
    })
}

/// The bar of the character `means` describes, as the bar setup screen shows it.
pub fn setup_slots(
    ui: &mut Ui,
    means: &Means,
    items: (Stock, &Counts),
    keys: Vec<ui::vm::KeyLabel>,
) -> Vec<ui::vm::BarSlot> {
    let now = slots_now(means);
    bar_view(ui, &means.sheet, items, &now, keys, (None, None), None).0
}

fn bar_view(
    ui: &mut Ui,
    sheet: &sim::combat::Sheet,
    (stock, counts): (Stock, &Counts),
    now: &[SlotNow; sim::combat::bar::SLOTS],
    keys: Vec<ui::vm::KeyLabel>,
    (held, held_shelf): (Option<usize>, Option<items::Shelf>),
    label: Option<Label>,
) -> BarShown {
    use sim::combat::bar::Content;
    let Stock { chosen, mine, .. } = stock;
    let contents = sheet.bar.slots();
    let slots = keys
        .into_iter()
        .enumerate()
        .map(|(at, key)| {
            let content = contents[at];
            let icon = content
                .zip(ui.assets.as_mut())
                .and_then(|(content, assets)| bar_icon(assets, content, sheet, stock));
            let shelf = match content {
                Some(Content::Item(shelf)) => Some(shelf as usize),
                _ => None,
            };
            let count = match content {
                Some(Content::Mine) => Some(mine.map_or(0, |kit| kit.left)),
                _ => shelf.map(|at| chosen[at].as_ref().map_or(0, |kind| kind.left)),
            };
            let pressed = held == Some(at)
                || held_shelf.is_some_and(|shelf| content == Some(Content::Item(shelf)));
            ui::vm::BarSlot {
                icon,
                count,
                key,
                dim: content.is_some() && !now[at].ready,
                lit: pressed || now[at].on,
                kinds: shelf.map_or(0, |at| counts[at]),
                fire: None,
                unreached: false,
            }
        })
        .collect::<Vec<_>>();
    let shown = &contents[..slots.len()];
    let label = label.and_then(|(on, words, alpha)| {
        let (at, words) = match on {
            LabelOn::Item(shelf, row) => (
                shown
                    .iter()
                    .position(|content| *content == Some(Content::Item(shelf))),
                counted(words, row, chosen[shelf as usize].as_ref()),
            ),
            LabelOn::Feat => {
                let feat = |at: &usize| matches!(shown[*at], Some(Content::Feat(_)));
                let mut feats = (0..shown.len()).filter(feat);
                let at = feats
                    .clone()
                    .find(|at| now[*at].on)
                    .or_else(|| feats.next());
                (at, words)
            }
        };
        Some((at?, words, alpha))
    });
    (slots, label)
}

/// The second set of a controller's slots (5 to 8), from 0.
const SECOND: std::ops::Range<usize> = 4..8;

/// Whether the second set holds nothing: a controller's HUD then leaves it
/// out. With one slot filled its empty ones keep their frames, as the main
/// set's do. The action bar setup page shows it always.
pub(crate) fn second_bare<T>(slots: &[Option<T>]) -> bool {
    slots[SECOND].iter().all(Option::is_none)
}

#[allow(clippy::too_many_arguments)]
fn show_bar(
    presented: Option<Res<PresentedSnapshot>>,
    own: Option<Res<OwnSeat>>,
    swap: Option<Res<SceneSwap>>,
    active_rules: Option<Res<ActiveRules>>,
    prompts: Prompts,
    picking: Option<Res<Picking>>,
    bar_use: Option<Res<BarUse>>,
    real: Res<Time<Real>>,
    mut ui: Option<ResMut<Ui>>,
    mut facts: ResMut<console::DumpFacts>,
    (mut set_swap, mut set_lit): (Local<f32>, Local<[f32; 2]>),
) {
    // The two sets of a controller's slots swap while Second set is
    // held (`ui::screens::hud::two_sets`), at their own pace: play
    // never waits for it, and a swap turned back part way goes back
    // from where it stands.
    let swapping = prompts.pad() && prompts.held(Action::SecondSet);
    let pace = real.delta_secs() * 1000.0 / ui::screens::hud::SET_SWAP_MS;
    *set_swap = if swapping {
        (*set_swap + pace).min(1.0)
    } else {
        (*set_swap - pace).max(0.0)
    };
    // The set whose buttons fire slots now lit (`HudView::set_lit`):
    // the second set while Second set is held, else the main set while
    // the chord modifier is, each fading in and out quickly.
    let lit_pace = real.delta_secs() * 1000.0 / ui::screens::hud::SET_LIT_MS;
    let lit_now = [
        prompts.pad() && prompts.modifier_held() && !swapping,
        swapping,
    ];
    for (lit, on) in set_lit.iter_mut().zip(lit_now) {
        *lit = if on {
            (*lit + lit_pace).min(1.0)
        } else {
            (*lit - lit_pace).max(0.0)
        };
    }
    let want_bar = ui
        .as_deref()
        .is_some_and(|u| u.vm.hud.is_some() && !ui::screens::hud::classic(&u.vm));
    let want_facts = facts.wanted();
    if !want_bar && !want_facts {
        return;
    }
    let (Some(presented), Some(own), Some(swap)) = (presented, own, swap) else {
        return;
    };
    let snapshot = presented.0.current();
    let Some((entity, sheet)) = body_sheet(snapshot, own.0, &swap.level) else {
        return;
    };
    let Some(fighter) = entity.fighter.as_ref() else {
        return;
    };
    if want_bar && let Some(ui) = ui.as_deref_mut() {
        let library = swap.level.scripts();
        let (chosen, counts) = chosen_items(
            snapshot,
            (entity.id, &sheet, fighter),
            library,
            picking.as_deref(),
        );
        let mine = laid_kit(
            snapshot,
            &swap.level,
            (&sheet, fighter),
            active_rules.as_deref(),
        );
        let (now, devices) = with_bar(snapshot, own.0, &swap.level, |means, _| {
            (slots_now(means), means.devices.clone())
        })
        .unwrap_or(([SlotNow::default(); sim::combat::bar::SLOTS], Vec::new()));
        let stock = Stock {
            chosen: &chosen,
            mine: mine.as_ref(),
            devices: &devices,
        };
        // The keyboard's bar shows its first six slots, and the slots after
        // them up to the last one that holds something (`Bar::shown`). A
        // controller's, the slots up to the last its bindings reach (eight by
        // default), those it does not reach left out (`BarSlot::unreached`).
        // A combat mode without the bar has none, on the keyboard either.
        let vm = &ui.vm;
        let stopped = (vm.pad_sets.iter())
            .find(|set| set.id == vm.pad_set)
            .is_some_and(|set| {
                set.stops
                    .iter()
                    .filter(|stop| stop.starts_with("bar_"))
                    .count()
                    >= BAR.len()
            });
        let shown = if stopped {
            0
        } else if prompts.pad() {
            (BAR.iter())
                .rposition(|key| prompts.reaches(*key))
                .map_or(0, |last| last + 1)
        } else {
            sheet.bar.shown()
        };
        let keys = BAR[..shown]
            .iter()
            .map(|key| {
                prompts
                    .bound_label(*key)
                    .unwrap_or(ui::vm::KeyLabel::default())
            })
            .collect();
        let (mut bar, bar_label) = bar_view(
            ui,
            &sheet,
            (stock, &counts),
            &now,
            keys,
            (
                bar_use.as_ref().and_then(|bar_use| bar_use.held),
                picking.as_ref().and_then(|picking| picking.held_shelf()),
            ),
            picking
                .as_ref()
                .and_then(|picking| picking.label(real.elapsed_secs())),
        );
        let bare = prompts.pad() && second_bare(sheet.bar.slots());
        for (at, (slot, key)) in bar.iter_mut().zip(BAR).enumerate() {
            slot.unreached = !prompts.reaches(key) || (bare && SECOND.contains(&at));
        }
        if let Some(hud_view) = ui.vm.hud.as_mut() {
            hud_view.bar = bar;
            hud_view.bar_label = bar_label;
            // Left out, it does not swap with the main set.
            let swap = if bare { 0.0 } else { *set_swap };
            hud_view.set_swap = ui::screens::hud::eased(swap);
            hud_view.set_lit = *set_lit;
        }
    }
    if want_facts && let Some(hud_fact) = facts.0.get_mut("hud").and_then(|v| v.as_object_mut()) {
        let feats_lit: Vec<String> = sheet
            .bar
            .slots()
            .iter()
            .flatten()
            .filter_map(|content| match content {
                sim::combat::bar::Content::Feat(line) if lit(*content, &sheet, fighter) => {
                    Some(format!("{line:?}"))
                }
                _ => None,
            })
            .collect();
        hud_fact.insert("feats_lit".into(), serde_json::json!(feats_lit));
    }
}
