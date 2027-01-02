//! The loot window's side of the game (render side only: it reads the
//! presented snapshots and the module's facts):
//!
//! - the container this player holds open (its seat's bit among the
//!   container's tenants) is shown with what it holds as the snapshot's
//!   goods have it (`State::loot`: its template's items and what scripts
//!   gave it), each item by its name and icon, alike stackable items one
//!   stack as KOTOR's containers merge them (`stacks`); an item asked for
//!   shows faded until the snapshot has it taken or the host says why
//!   not;
//! - the window opens when the player holds a container open (using it,
//!   E) and closes when it no longer does (closed, out of reach, down);
//!   one this player just closed does not open again while the snapshot
//!   still has it open (a joined player's lags by a round trip), for at
//!   most `CLOSING_FRAMES`;
//! - in its give mode the party's items but the plot ones are listed
//!   (`LootView::give`), one given faded until the party no longer has it;
//! - the screens' game intents become the sim's actions, sent to the host
//!   (`Outgoing`), as every player's are;
//! - what the host says of them, and what scripts say to the player
//!   (`sim::notice::Notice`), is put in words for the feedback log.

use bevy::prelude::*;
use sim::action::Action;
use sim::module::ObjectKind;
use sim::notice::Notice;
use ui::intent::{GameAction, Intent};
use ui::skin::Source;
use ui::vm::{LootRow, LootView};

use crate::net_join::Joined;
use crate::sim_host::{OwnSeat, PresentedSnapshot, SceneSwap};
use crate::ui_view::{Ui, UiIntents};
use crate::vehicle_use::VehicleUse;

/// The player's actions waiting to go to the host.
#[derive(Resource, Default)]
pub struct Outgoing(pub Vec<Action>);

/// What the host told this player, waiting for the feedback log.
#[derive(Resource, Default)]
pub struct Told(pub Vec<String>);

/// The items this player asked for and has not seen taken yet, by
/// container, each with the stack it is to keep when only part of it was
/// asked for (`Asked`).
#[derive(Resource, Default)]
struct Pending(Vec<(u32, Asked)>);

/// The party's items this player put in a container and has not seen
/// leave the party yet (or, put in part, its stack shrink).
#[derive(Resource, Default)]
struct Given(Vec<Asked>);

/// An item asked for, and the stack it keeps where it stays when only part
/// of it was asked for: waited for until it is gone from there, or holds no
/// more than that.
#[derive(Clone, Copy, PartialEq)]
struct Asked {
    item: u32,
    keeps: Option<u16>,
}

impl Asked {
    /// Whether the host has not yet done what was asked, by what `there`
    /// holds now.
    fn waiting(&self, there: &[(u32, &sim::inventory::Item)]) -> bool {
        there
            .iter()
            .find(|(id, _)| *id == self.item)
            .is_some_and(|(_, held)| self.keeps.is_none_or(|keeps| held.stack > keeps))
    }
}

/// The containers this player closed, not yet closed in the snapshot,
/// with the frames each is still waited for.
#[derive(Resource, Default)]
struct Closing(Vec<(u32, u32)>);

/// How long a close is waited for before the snapshot is believed again.
const CLOSING_FRAMES: u32 = 120;

pub struct LootPlugin;

pub(crate) fn uninstall(world: &mut World) {
    if let Some(mut r) = world.get_resource_mut::<Outgoing>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Told>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Pending>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Given>() {
        r.0.clear();
    }
    if let Some(mut r) = world.get_resource_mut::<Closing>() {
        r.0.clear();
    }
}

impl Plugin for LootPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Outgoing>()
            .init_resource::<Told>()
            .init_resource::<Pending>()
            .init_resource::<Given>()
            .init_resource::<Closing>()
            .add_systems(
                Update,
                (
                    // Before the pages list the items, which a module entered
                    // may have templates of its own for.
                    show.before(crate::character::Viewed)
                        .before(crate::ui_view::Stepped),
                    send.after(crate::ui_view::HudEventsDispatched),
                    park_pointer.after(crate::ui_view::Stepped),
                ),
            );
    }
}

/// The sim's workbench for a screen's.
fn workbench(bench: ui::intent::BenchDesc) -> sim::action::Workbench {
    sim::action::Workbench {
        list: bench.list,
        lab: bench.lab,
        maker: bench.maker,
    }
}

/// The sim's action for a screen's; none for a side deck of a card the
/// sim does not know.
pub(crate) fn action(game: GameAction) -> Option<Action> {
    Some(match game {
        GameAction::Open(container) => Action::Open(container),
        GameAction::Close(container) => Action::Close(container),
        GameAction::Take {
            container,
            item,
            count,
        } => Action::Take {
            container,
            item,
            count,
        },
        GameAction::TakeAll(container) => Action::TakeAll(container),
        GameAction::Put {
            container,
            item,
            count,
        } => Action::Put {
            container,
            item,
            count,
        },
        GameAction::Buy { store, item } => Action::Buy { store, item },
        GameAction::Sell { store, item } => Action::Sell { store, item },
        GameAction::Leave(store) => Action::Leave(store),
        GameAction::Equip { who, item, slot } => Action::EquipOn { who, item, slot },
        GameAction::Unequip { who, slot } => Action::UnequipFrom { who, slot },
        GameAction::SwitchWeapons { who } => Action::SwitchWeaponsOn { who },
        GameAction::AiStyle { who, style } => Action::AiStyle {
            who: sim::SimId(who),
            style,
        },
        GameAction::UseItem { who, item } => Action::UseItem {
            who,
            item,
            target: who,
        },
        GameAction::Assemble { item, changes } => Action::Assemble {
            item,
            changes: changes
                .into_iter()
                .map(|change| match change {
                    ui::intent::Fitting::In { upgrade, replace } => {
                        sim::action::Fitting::In { upgrade, replace }
                    }
                    ui::intent::Fitting::Out(row) => sim::action::Fitting::Out(row),
                })
                .collect(),
        },
        GameAction::Breakdown { bench, item } => Action::Breakdown {
            bench: workbench(bench),
            item,
        },
        GameAction::Create { bench, row } => Action::Create {
            bench: workbench(bench),
            row,
        },
        // The feats and powers the screen does not offer, the host picks.
        GameAction::LevelUp {
            who,
            class,
            ability,
            skills,
            feats,
            powers,
        } => Action::LevelUpOn {
            who,
            choices: sim::levels::Choices {
                class,
                ability,
                skills,
                feats,
                powers,
            },
        },
        GameAction::ChooseParty(picks) => Action::ChooseParty(picks),
        GameAction::ShowParty => Action::ShowParty,
        GameAction::ScreenOpened => Action::ScreenOpened,
        GameAction::ScreenClosed => Action::ScreenClosed,
        GameAction::SubScreen(page) => Action::SubScreen(page),
        GameAction::ReturnToShip => Action::ReturnToShip,
        GameAction::Travel(planet) => Action::Travel(planet),
        GameAction::TravelTo(site) => Action::TravelTo(sim::InternId::of(&site)),
        GameAction::Break => Action::Break,
        GameAction::Resume => Action::Resume,
        GameAction::Pazaak(played) => Action::Pazaak(crate::pazaak_view::move_of(played)?),
        GameAction::StopWatching => Action::Watch { player: u32::MAX },
        GameAction::Bar { who, edit } => Action::Bar {
            who,
            edit: bar_edit_of(edit)?,
        },
        GameAction::Screen(act) => crate::mod_screens::used(act),
        GameAction::Vehicle(act) => vehicle_order(act),
        // `send` resolves it with `ActiveModInputs`, or gives it to the view mods.
        GameAction::ModInput { .. } | GameAction::ViewEvent { .. } => return None,
    })
}

/// The sim's order for one from the screen for a vehicle.
fn vehicle_order(act: ui::intent::VehicleAct) -> Action {
    use sim::action::{CraftOrder, WingOrder};
    use ui::intent::{SquadOrder, VehicleAct};
    Action::OrderCraft(match act {
        VehicleAct::Squad { ship, order } => {
            let order = match order {
                SquadOrder::Attack => WingOrder::Attack,
                SquadOrder::Free => WingOrder::Free,
                SquadOrder::Follow => WingOrder::Follow,
                SquadOrder::Hold => WingOrder::Hold,
            };
            match ship {
                Some(ship) => CraftOrder::Ship {
                    ship: sim::SimId(ship),
                    order,
                },
                None => return Action::OrderWing(order),
            }
        }
        VehicleAct::Crew { who, seat } => CraftOrder::Crew {
            who: sim::SimId(who),
            seat: seat.map(sim::InternId),
        },
        VehicleAct::Part { place, part } => CraftOrder::Part {
            hardpoint: sim::InternId(place),
            part: part.map(sim::InternId),
        },
    })
}

/// Translates a bar setup screen edit into a sim action.
fn bar_edit_of(edit: ui::intent::BarEdit) -> Option<sim::action::BarEdit> {
    use sim::combat::bar::{Content, FeatLine};
    use sim::combat::items::Shelf;
    use ui::intent::{BarContent, BarEdit};
    let content_of = |content: BarContent| -> Option<Content> {
        Some(match content {
            BarContent::Power(row) => Content::Power(row),
            BarContent::Item(at) => Content::Item(*Shelf::ALL.get(usize::from(at))?),
            BarContent::Mine => Content::Mine,
            BarContent::Feat(at) => Content::Feat(*FeatLine::ALL.get(usize::from(at))?),
            BarContent::Stealth => Content::Stealth,
            BarContent::Device(row) => Content::Device(row),
        })
    };
    Some(match edit {
        BarEdit::Put { slot, content } => sim::action::BarEdit::Put {
            slot,
            content: content_of(content)?,
        },
        BarEdit::Clear { slot } => sim::action::BarEdit::Clear { slot },
        BarEdit::Hide { row, hide } => sim::action::BarEdit::Hide { row, hide },
    })
}

/// Resolves a UI `on_press = "<sim_mod_id>:<input_id>"` intent against the
/// active profile's declared sim mod inputs (Phase 3.3a). The actions to
/// send follow the input's pause policy while the party is `paused`
/// (`session::mod_hooks::mod_input_actions`).
pub fn resolve_mod_input_actions(
    mod_inputs: &session::mod_hooks::ModInputs,
    mod_id: &str,
    input_id: &str,
    paused: bool,
) -> Vec<Action> {
    let Some(resolved) = mod_inputs.resolve_action(mod_id, input_id) else {
        warn!(
            target: "mods",
            mod_id,
            input_id,
            "ignoring undeclared UI on_press mod input"
        );
        return Vec::new();
    };
    session::mod_hooks::mod_input_actions(resolved, Vec::new(), paused)
}

/// The screens' game intents, to the host; a take is pending until seen.
fn send(
    (presented, mod_inputs): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<crate::settings::ActiveModInputs>>,
    ),
    mut intents: ResMut<UiIntents>,
    mut outgoing: ResMut<Outgoing>,
    mut pending: ResMut<Pending>,
    (mut closing, mut leaving): (ResMut<Closing>, ResMut<crate::merchant::Leaving>),
    mut given: ResMut<Given>,
    (mut mod_screens, mut hud_events): (
        ResMut<crate::mod_screens::ModScreens>,
        ResMut<crate::view_mods::HudEvents>,
    ),
) {
    let paused = presented
        .as_ref()
        .is_some_and(|p| p.0.current().paused_by.is_some());
    // The stack an item asked for in part keeps: what it holds now, less
    // what was asked.
    let asked = |item: u32, count: Option<u16>| Asked {
        item,
        keeps: count.map(|count| {
            let held = presented.as_ref().and_then(|presented| {
                (presented.0.current().goods.items.iter())
                    .find(|(id, _)| *id == item)
                    .map(|(_, held)| held.stack)
            });
            held.unwrap_or(count).saturating_sub(count)
        }),
    };
    intents.0.retain(|intent| match intent {
        // A screen that belongs to the input opens instead (`open_input`).
        Intent::Game(GameAction::ModInput { mod_id, input_id })
            if mod_screens.open_with(mod_id, input_id) =>
        {
            false
        }
        Intent::Game(GameAction::ViewEvent { input_id, arg }) => {
            hud_events.push_view(ui::bus::UiEventKind::Click, input_id.clone(), *arg);
            false
        }
        Intent::Game(GameAction::ModInput { mod_id, input_id }) => {
            if let Some(inputs) = mod_inputs.as_deref() {
                outgoing.0.extend(resolve_mod_input_actions(
                    &inputs.0, mod_id, input_id, paused,
                ));
            } else {
                warn!(
                    target: "mods",
                    mod_id,
                    input_id,
                    "ignoring UI on_press mod input (no active mod inputs)"
                );
            }
            false
        }
        Intent::Game(game) => {
            let Some(action) = action(game.clone()) else {
                return false;
            };
            match action {
                Action::Take {
                    container,
                    item,
                    count,
                } => pending.0.push((container, asked(item, count))),
                Action::Put { item, count, .. } => given.0.push(asked(item, count)),
                Action::Close(container) => closing.0.push((container, CLOSING_FRAMES)),
                Action::Leave(store) => {
                    leaving.0 = Some((store, crate::merchant::LEAVING_FRAMES));
                }
                _ => {}
            }
            outgoing.0.push(action);
            false
        }
        _ => true,
    });
}

/// The open container as the screens show it, and the window opened or
/// closed to match.
fn show(
    presented: Option<Res<PresentedSnapshot>>,
    own: Option<Res<OwnSeat>>,
    (swap, joined): (Option<Res<SceneSwap>>, Option<Res<Joined>>),
    mut ui: ResMut<Ui>,
    (mut pending, mut closing, mut given): (ResMut<Pending>, ResMut<Closing>, ResMut<Given>),
    (mut told, console_log, used): (
        ResMut<Told>,
        Option<ResMut<crate::console_view::ConsoleLog>>,
        Option<ResMut<VehicleUse>>,
    ),
    mut facts: ResMut<console::DumpFacts>,
) {
    let ui = &mut *ui;
    if let Some(mut console_log) = console_log {
        console_log.echo(&told.0);
    }
    // A level refused is told in a message over the screen open, so the
    // player sees why the level-up screen closed without the level.
    if let Some(refused) = told.0.iter().find(|text| text.starts_with(LEVEL_REFUSED)) {
        ui.vm.session.error = Some(refused.clone());
        ui.stack.open("message", &ui.vm);
    }
    if let Some(mut used) = used.filter(|_| !told.0.is_empty()) {
        let sits = used.seated.is_some();
        used.says.hear(&told.0, sits);
    }
    ui.vm.feedback.append(&mut told.0);
    let (Some(presented), Some(own), Some(swap)) = (presented, own, swap) else {
        return;
    };
    // Open space and the rooms of ships have no module. The items and the
    // credits of a player who is there are shown all the same.
    if let (Some(assets), Some(module)) = (ui.assets.as_mut(), swap.level.module()) {
        assets.enter_module(&module.name);
        if let Some(joined) = joined {
            assets.expect_modules(&joined.cells.next_modules());
        }
    }
    let bit = sim::party::bit(own.0);
    let snapshot = presented.0.current();
    let objects = sim::Instances::in_snapshot(&swap.level, snapshot);
    let avatar = snapshot.body(own.0);
    let (me, me_id) = (
        avatar.map(|entity| entity.position),
        avatar.map(|entity| entity.id.0),
    );
    let nearest = me.and_then(|me| {
        snapshot
            .entities
            .iter()
            .filter_map(|entity| match (entity.kind, entity.object) {
                (sim::Kind::Object(ObjectKind::Placeable, index), Some(object))
                    if objects.get(index).is_some_and(|data| data.container) =>
                {
                    let at = entity.position;
                    let distance = ((at[0] - me[0]).powi(2) + (at[1] - me[1]).powi(2)).sqrt();
                    Some((distance, index, object))
                }
                _ => None,
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    });
    // What a character wears: (slot, template) pairs.
    let worn_by = |who: u32| {
        snapshot
            .goods
            .items
            .iter()
            .filter(|(_, item)| item.holder == who)
            .map(|(_, item)| serde_json::json!([item.slot, item.template]))
            .collect::<Vec<_>>()
    };
    if facts.wanted() {
        facts.0.insert(
            "loot".into(),
            serde_json::json!({
                "nearest_container": nearest.map(|(distance, index, object)| serde_json::json!({
                    "index": index,
                    "distance_m": distance,
                    "open": object.state,
                    "tenants": object.tenants,
                })),
                "party": snapshot
                    .goods
                    .carried(snapshot.goods.pack_of(me_id.unwrap_or(0)))
                    .map(|(_, item)| item.template.clone())
                    .collect::<Vec<_>>(),
                "worn": me_id.map(worn_by),
                // The party's characters: level, who drives them, what they wear.
                "members": snapshot
                    .entities
                    .iter()
                    .filter(|entity| snapshot.in_party(entity))
                    .map(|entity| serde_json::json!({
                        "id": entity.id.0,
                        "level": crate::cast::sheet(entity, &objects).level,
                        "driver": entity.fighter.and_then(|fighter| fighter.mind.driver).map(|seat| seat.0),
                        "worn": worn_by(entity.id.0),
                    }))
                    .collect::<Vec<_>>(),
                "gold": snapshot.goods.credits(own.0),
                "feedback": ui.vm.feedback.iter().rev().take(5).collect::<Vec<_>>(),
            }),
        );
    }
    let open = presented.0.current().entities.iter().find_map(|entity| {
        let (sim::Kind::Object(ObjectKind::Placeable, index), Some(object)) =
            (entity.kind, entity.object)
        else {
            return None;
        };
        let held = objects.get(index)?.container && object.tenants & bit != 0;
        held.then(|| {
            (
                index,
                snapshot.goods.carried(entity.id.0).collect::<Vec<_>>(),
            )
        })
    });
    // A close waited for ends when the snapshot has it, or in time.
    closing.0.retain_mut(|(container, frames)| {
        *frames = frames.saturating_sub(1);
        *frames > 0 && open.as_ref().is_some_and(|(index, ..)| index == container)
    });
    let open = open.filter(|(index, ..)| !closing.0.iter().any(|(closed, _)| closed == index));
    pending.0.retain(|(container, asked)| match &open {
        Some((index, items)) => container == index && asked.waiting(items),
        None => false,
    });
    // Remains are named as their bag's row (`sim::remains`), others as
    // their template, both as names are shown (`shown_name`).
    let title = open.as_ref().and_then(|(index, ..)| {
        let facts = objects.get(*index)?;
        let name = match sim::remains::bag_row(&facts.template) {
            Some(_) => facts.name.clone(),
            None => fmt_odyssey::code_page(
                &ui.assets
                    .as_mut()?
                    .template_name(&facts.template, fmt_odyssey::ResType::UTP)?,
            ),
        };
        Some(crate::dialogue_view::shown_name(
            &name,
            crate::dialogue_view::Fill::party(snapshot),
        ))
    });
    let catalog = swap.level.scripts().map(|library| library.items());
    let most = |template: &str| {
        catalog
            .and_then(|catalog| snapshot.goods.facts(catalog, template))
            .map_or(1, |facts| facts.stacking)
    };
    // What the party may give (KOTOR's give mode lists the party's items but
    // its plot ones); one given waits until the party no longer has it.
    let carried: Vec<_> = snapshot
        .goods
        .carried(snapshot.goods.pack_of(me_id.unwrap_or(0)))
        .filter(|(_, item)| !item.plot)
        .collect();
    given.0.retain(|asked| asked.waiting(&carried));
    let assets = &mut ui.assets;
    let mut rows = |items: &[(u32, &sim::inventory::Item)], asked: &dyn Fn(u32) -> bool| {
        stacks(items, most)
            .into_iter()
            .map(|(template, items, stacks, count)| {
                let look = assets.as_mut().and_then(|assets| assets.item(template));
                LootRow {
                    pending: items.iter().any(|item| asked(*item)),
                    items,
                    stacks,
                    count,
                    name: look
                        .as_ref()
                        .map_or_else(|| template.as_bytes().to_vec(), |look| look.name.clone()),
                    icon: look.map(|look| look.icon),
                }
            })
            .collect::<Vec<_>>()
    };
    let loot = open.map(|(index, items)| LootView {
        container: index,
        title: title.unwrap_or_else(|| ui::strings::bytes(ui::strings::CONTAINER)),
        rows: rows(&items, &|item| {
            pending
                .0
                .iter()
                .any(|(container, asked)| *container == index && asked.item == item)
        }),
        give: rows(&carried, &|item| {
            given.0.iter().any(|asked| asked.item == item)
        }),
    });
    ui.vm.loot = loot;
    ui.stack.sync("container", ui.vm.loot.is_some(), &ui.vm);
    // kjk's number box asks about the container's stacks: it goes with it.
    if ui.vm.loot.is_none() {
        ui.stack.close(ui::screens::container::HOW_MANY);
    }
}

/// What the container screen remembers of the pointer, as K1's does
/// (`park_pointer`).
#[derive(Default)]
pub(crate) struct Parked {
    /// Whether the container screen was open on the last frame.
    open: bool,
    /// Where the pointer was when the screen opened, in logical window
    /// pixels. `None` when the pointer was outside the window.
    back: Option<Vec2>,
    /// Whether the pointer still waits to move to the item list. The list
    /// has its place only once the screen has been laid out.
    to_list: bool,
}

/// What the container screen sees of the pointer on one frame (`Parked::step`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct PointerFrame {
    /// Whether the Classic mode is on, so the player has a free pointer.
    free: bool,
    /// Whether the container screen is open.
    open: bool,
    /// Whether the container screen is the top screen.
    on_top: bool,
    /// Where the pointer is, in logical window pixels.
    pointer: Option<Vec2>,
    /// The middle of the screen's item list, once the screen is laid out.
    list: Option<Vec2>,
}

impl Parked {
    /// Where the pointer moves on `frame`, if it moves.
    ///
    /// In the Classic mode the pointer moves to the middle of the item list
    /// once the screen opens and is laid out. It moves back to where it was
    /// when the screen closes. In the real-time mode the player has no free
    /// pointer, so the pointer never moves.
    fn step(&mut self, frame: PointerFrame) -> Option<Vec2> {
        let opened = frame.open && !self.open;
        let closed = !frame.open && self.open;
        self.open = frame.open;
        if !frame.free {
            self.back = None;
            self.to_list = false;
            return None;
        }
        if opened {
            self.back = frame.pointer;
            self.to_list = true;
        }
        if closed {
            self.to_list = false;
            return self.back.take();
        }
        let list = frame
            .list
            .filter(|_| frame.open && frame.on_top && self.to_list);
        if list.is_some() {
            self.to_list = false;
        }
        list
    }
}

/// K1's container screen moves the pointer to the middle of its item list
/// when it opens, and puts the pointer back where it was when it closes.
/// It does so only while an active mode provides a free mouse pointer
/// (`cursor.free`), as the Classic mode does (`Parked::step`).
pub(crate) fn park_pointer(
    ui: Option<Res<Ui>>,
    modes: Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
    mode_gen: Option<Res<crate::combat_modes::ModeGeneration>>,
    mut windows: Query<&mut Window, With<bevy::window::PrimaryWindow>>,
    mut parked: Local<Parked>,
) {
    let Ok(mut window) = windows.single_mut() else {
        return;
    };
    if mode_gen
        .as_deref()
        .is_some_and(|g| g.scene_changed || g.mode_changed)
    {
        if let Some(back) = parked.back.take() {
            window.set_cursor_position(Some(back));
        }
        *parked = Parked::default();
        return;
    }
    let Some(ui) = ui else {
        return;
    };
    let size = (window.width(), window.height());
    let open = ui.vm.loot.is_some();
    let on_top = ui.stack.top().is_some_and(|screen| screen.0 == "container");
    let frame = PointerFrame {
        free: modes.is_some_and(|modes| modes.has(sim::hooks::ModeCaps::FREE_CURSOR)),
        open,
        on_top,
        pointer: window.cursor_position(),
        list: (open && on_top)
            .then(|| ui.stack.middle_of("LB_ITEMS", size))
            .flatten()
            .map(|[x, y]| Vec2::new(x, y)),
    };
    if let Some(to) = parked.step(frame) {
        window.set_cursor_position(Some(to));
    }
}

/// What a dump tells about the items of the first player, who is in the area
/// `level` at the moment `snapshot`.
#[cfg(feature = "probes")]
pub fn dumped(level: sim::Level, snapshot: sim::Snapshot) -> Result<serde_json::Value, String> {
    use bevy::ecs::system::RunSystemOnce;
    let presented = sim::Presented::shared(std::sync::Arc::new(snapshot));
    let mut world = World::new();
    world.insert_resource(PresentedSnapshot(presented, Vec::new()));
    world.insert_resource(OwnSeat(sim::Seat(0)));
    world.insert_resource(Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel::default(),
        true,
    ));
    world.insert_resource(SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level,
        scene: true,
        resolver: None,
        step: None,
    });
    world.init_resource::<Told>();
    world.init_resource::<Pending>();
    world.init_resource::<Given>();
    world.init_resource::<Closing>();
    world.init_resource::<console::DumpFacts>();
    (world.run_system_once(show)).map_err(|why| why.to_string())?;
    let mut facts = world.resource_mut::<console::DumpFacts>();
    (facts.0.remove("loot")).ok_or_else(|| "the dump says nothing about items".to_string())
}

/// What the display of a vehicle says after the host told the player `notice`. `used` is what the
/// player does with vehicles, and it comes back with the words.
#[cfg(feature = "probes")]
pub(crate) fn told_in(used: VehicleUse, notice: &Notice) -> Result<VehicleUse, String> {
    use bevy::ecs::system::RunSystemOnce;
    let mut world = World::new();
    world.insert_resource(Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel::default(),
        true,
    ));
    world.insert_resource(used);
    world.insert_resource(Told(vec![words(notice, None)]));
    world.init_resource::<Pending>();
    world.init_resource::<Given>();
    world.init_resource::<Closing>();
    world.init_resource::<console::DumpFacts>();
    (world.run_system_once(show)).map_err(|why| why.to_string())?;
    let used = world.remove_resource::<VehicleUse>();
    used.ok_or_else(|| "the display is gone".to_string())
}

/// Finding 5 of the real-time regression review. The container screen moves
/// the pointer only in the Classic mode.
///
/// In the Classic mode the pointer moves to the middle of the item list when
/// the screen opens, and back to where it was when the screen closes. In the
/// real-time mode the pointer never moves.
#[cfg(feature = "probes")]
pub fn pointer_probes() -> sim::probe::Checks {
    let (pointer, list) = (Vec2::new(10.0, 20.0), Vec2::new(300.0, 200.0));
    let moves = |free: bool| {
        let mut parked = Parked::default();
        [
            (false, false),
            (true, false),
            (true, true),
            (true, true),
            (false, false),
        ]
        .map(|(open, on_top)| {
            parked.step(PointerFrame {
                free,
                open,
                on_top,
                pointer: Some(pointer),
                list: on_top.then_some(list),
            })
        })
    };
    let (classic, real_time) = (moves(true), moves(false));
    vec![
        (
            "the Classic container screen moves the pointer to its list and back",
            sim::probe::check(
                classic == [None, None, Some(list), None, Some(pointer)],
                format!("moves {classic:?}"),
            ),
        ),
        (
            "the real-time container screen never moves the pointer",
            sim::probe::check(real_time == [None; 5], format!("moves {real_time:?}")),
        ),
    ]
}

/// A container's items (by id) as KOTOR's container lists them: an item
/// joins the first stack before it of its template with room (as many as
/// `most` of its template, `baseitems.2da`'s `stacking`), else is a stack
/// of its own; each stack's template, items, how many each item is, and
/// count.
fn stacks<'a>(
    items: &[(u32, &'a sim::inventory::Item)],
    most: impl Fn(&str) -> u16,
) -> Vec<(&'a str, Vec<u32>, Vec<u16>, u32)> {
    let mut stacks: Vec<(&str, Vec<u32>, Vec<u16>, u32)> = Vec::new();
    for &(id, held) in items {
        let (template, stack) = (held.template.as_str(), held.stack.max(1));
        let count = u32::from(stack);
        let room = u32::from(most(template));
        match stacks
            .iter_mut()
            .find(|(of, _, _, had)| room > 1 && *of == template && had + count <= room)
        {
            Some((_, ids, each, had)) => {
                ids.push(id);
                each.push(stack);
                *had += count;
            }
            None => stacks.push((template, vec![id], vec![stack], count)),
        }
    }
    stacks
}

/// The items that somebody has now and did not have before, each with its name and how many there
/// are. Both lists have the template of each item and how many of it there are.
pub fn new_items(ui: &mut Ui, before: &[(String, u32)], now: &[(String, u32)]) -> Vec<String> {
    let mut found: Vec<(&str, u32)> = Vec::new();
    for (template, count) in now {
        match found.iter_mut().find(|(own, _)| own == template) {
            Some((_, all)) => *all += count,
            None => found.push((template, *count)),
        }
    }
    for (template, count) in before {
        if let Some((_, all)) = found.iter_mut().find(|(own, _)| own == template) {
            *all = all.saturating_sub(*count);
        }
    }
    let found = found.into_iter().filter(|(_, count)| *count > 0);
    let named = found.map(|(template, count)| {
        let look = (ui.assets.as_mut()).and_then(|assets| assets.item(template));
        let name = look.map_or_else(
            || template.to_string(),
            |look| fmt_odyssey::code_page(&look.name).to_string(),
        );
        match count {
            1 => name,
            _ => format!("{count} x {name}"),
        }
    });
    named.collect()
}

/// "Experience Points Gained: ", "… Lost: ".
const GAINED: u32 = 1536;
const LOST: u32 = 1537;

/// A notice in words, its item by name and the game's own lines when the
/// assets know them.
pub fn words(notice: &Notice, ui: Option<&mut Ui>) -> String {
    use sim::locks::lines;
    use ui::draw::Textures;
    let line = |ui: &Option<&mut Ui>, strref: u32, otherwise: &str| {
        ui.as_ref()
            .and_then(|ui| ui.assets.as_ref()?.text(Source::Campaign, strref))
            .map_or_else(
                || otherwise.to_string(),
                |text| {
                    fmt_odyssey::code_page(&fmt_odyssey::tlk::unbraced(&text))
                        .trim_ascii_end()
                        .to_string()
                },
            )
    };
    match notice {
        Notice::Line(strref) => line(&ui, *strref, &format!("(line {strref})")),
        Notice::Count {
            line: strref,
            count,
        } => line(&ui, *strref, "<CUSTOM0>").replace("<CUSTOM0>", &count.to_string()),
        Notice::Check {
            skill,
            roll,
            total,
            dc,
            success,
        } => {
            let outcome = match (success, 20 + total >= i16::from(*dc)) {
                (true, _) => line(&ui, lines::SUCCESS, "success"),
                (false, true) => line(&ui, lines::FAILURE, "failure"),
                (false, false) => line(&ui, lines::NOT_POSSIBLE, "success not possible"),
            };
            let custom = [
                String::new(),
                line(&ui, *skill, "Skill"),
                outcome,
                roll.map_or_else(|| line(&ui, lines::TAKE_20, "Take 20"), |_| String::new()),
                roll.unwrap_or(20).to_string(),
                format!(" {} {}", if *total < 0 { '-' } else { '+' }, total.abs()),
                dc.to_string(),
            ];
            let mut text = line(
                &ui,
                lines::CHECK,
                "<CUSTOM0> <CUSTOM1>. <CUSTOM2>! <CUSTOM3> (roll <CUSTOM4><CUSTOM5>) vs. DC <CUSTOM6>",
            );
            for (at, value) in custom.iter().enumerate() {
                text = text.replace(&format!("<CUSTOM{at}>"), value);
            }
            text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
        }
        Notice::Save {
            save,
            roll,
            total,
            dc,
            success,
        } => {
            let outcome = match success {
                true => line(&ui, lines::SUCCESS, "success"),
                false => line(&ui, lines::FAILURE, "failure"),
            };
            let custom = [
                String::new(),
                line(&ui, *save, "Save"),
                String::new(),
                outcome,
                roll.to_string(),
                if *total < 0 { "-" } else { "+" }.to_string(),
                total.abs().to_string(),
                format!("= {}", i16::from(*roll) + total),
                dc.to_string(),
            ];
            let mut text = line(
                &ui,
                lines::SAVE,
                "<CUSTOM0> <CUSTOM1> <CUSTOM2>: <CUSTOM3> (roll <CUSTOM4> <CUSTOM5> <CUSTOM6> <CUSTOM7>) vs. DC <CUSTOM8>",
            );
            for (at, value) in custom.iter().enumerate() {
                text = text.replace(&format!("<CUSTOM{at}>"), value);
            }
            // With no name and no kind of save, the line's colon follows the save's name.
            (text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")).replace(" :", ":")
        }
        Notice::Blast {
            sum,
            demolitions,
            strength,
            dc,
            success,
        } => {
            let outcome = match success {
                true => line(&ui, lines::BLAST_SUCCEEDED, "Succeeded"),
                false => line(&ui, lines::BLAST_FAILED, "Failed"),
            };
            let custom = [
                String::new(),
                outcome,
                sum.to_string(),
                "20".into(),
                demolitions.to_string(),
                strength.to_string(),
                dc.to_string(),
            ];
            let mut text = line(
                &ui,
                lines::BLAST,
                "Attempt to blast lock <CUSTOM1>: <CUSTOM2> ( <CUSTOM3> + <CUSTOM4>/2 + mine strength(<CUSTOM5>)) VS Lock DC of <CUSTOM6>",
            );
            for (at, value) in custom.iter().enumerate() {
                text = text.replace(&format!("<CUSTOM{at}>"), value);
            }
            text
        }
        Notice::TrapSeen { name } => line(
            &ui,
            lines::MINE_SEEN,
            "This mine appears to be a: <CUSTOM0>",
        )
        .replace("<CUSTOM0>", &line(&ui, *name, "mine")),
        Notice::Gone { item, by } => {
            let name = ui
                .and_then(|ui| ui.assets.as_mut()?.item(item))
                .map_or_else(|| item.clone(), |look| fmt_odyssey::code_page(&look.name));
            match by {
                Some(seat) => format!("{name}: taken by player {}", seat.0 + 1),
                None => format!("{name}: already taken"),
            }
        }
        Notice::NotOpen => "That is not open.".into(),
        Notice::OutOfReach => "That is out of reach.".into(),
        Notice::Empty => "Nothing is left in it.".into(),
        Notice::NoTrade => "You are not trading with that store.".into(),
        Notice::NotForSale => "That is not for sale.".into(),
        Notice::CannotAfford => "You cannot afford that.".into(),
        Notice::CannotEquip => "That cannot be equipped there.".into(),
        Notice::NotYours { by: Some(seat) } => {
            format!("Player {} plays that character.", seat.0 + 1)
        }
        Notice::NotYours { by: None } => {
            "Only the main character's player equips companions nobody plays.".into()
        }
        Notice::Said(words) => words.clone(),
        Notice::LevelRefused(why) => level_refused(*why, ui),
        // The game's own lines (K1's and TSL's talk tables share them).
        Notice::Experience(xp) => {
            let gained = if *xp >= 0 { GAINED } else { LOST };
            format!("{}{}", line(&ui, gained, "Experience: "), xp.abs())
        }
        // KOTOR refuses a move with enemies nearby [verify its own line in
        // K1's dialog.tlk, then send it as a `Notice::Line`].
        Notice::InCombat => "You cannot do that with enemies nearby.".into(),
        Notice::CannotForce => {
            "Only the main character's player can go now, after 5 seconds.".into()
        }
        Notice::CannotRevive => "That one cannot be revived now.".into(),
        Notice::CannotUse => "That cannot be used now.".into(),
        Notice::CannotTravel(why) => cannot_travel(*why).into(),
        Notice::NotAMember => {
            "Only members of a certain faction with a high enough rank can do that.".into()
        }
        Notice::PortShut => {
            "This port is shut. It opens only while the story of the game is at this station.".into()
        }
        Notice::PortLocked => "This port is shut, so nobody can get through it.".into(),
        Notice::StaysAboard => {
            "Nobody can leave the ship while it is landing or taking off.".into()
        }
        Notice::NoWorkshop => {
            "The parts of a vehicle can only be changed at a workshop. It has to be docked at a station with a workshop, or stand beside a workshop on the ground."
                .into()
        }
        Notice::CannotWait => "You cannot skip time now.".into(),
        Notice::WantsToWait { by, seconds } => format!(
            "Player {} wants to move the clock forward by {} minutes. Enter \"skiptime {}\" in the console to agree.",
            by.0 + 1,
            seconds.div_ceil(60),
            seconds.div_ceil(60),
        ),
        Notice::CannotUpgrade => "That upgrade does not fit there.".into(),
        // Screens open and sounds play; they are not words
        // (`script_screens`, `ambience`).
        Notice::Show(screen) => format!("{screen:?}"),
        // The host saves (`sim_host::autosave`).
        Notice::AutoSave | Notice::MusicVolume(_) => String::new(),
        Notice::Sound(sound) => format!("[{}]", sound.resref()),
        // Seen and heard, not words (`made::exploded`).
        Notice::Explosion(explosion) => format!("[mine of row {} exploded]", explosion.row),
        Notice::Cheat(outcome) => cheat_words(*outcome).into(),
        Notice::Mod(m) => format!("[mod {} notice {}]", m.mod_index, m.tag),
    }
}

/// Why a console command that changes the game was refused, as the player
/// reads it. The simulation sends no notice for an order carried out
/// (`Outcome::Done`): the console has already printed what the command
/// does.
const CHEAT_WORDS: [(sim::cheats::Outcome, &str); 9] = {
    use sim::cheats::Outcome;
    [
        (Outcome::Off, "Cheats are disabled in this game."),
        (
            Outcome::HostOnly,
            "Only the host can use cheats in this game.",
        ),
        (
            Outcome::NotYours,
            "That character belongs to another player.",
        ),
        (Outcome::Unknown, "Target, item, or script not found."),
        (Outcome::Protected, "That character cannot be killed."),
        (
            Outcome::ArenaOnly,
            "Only available on Debug Mode and combat test maps.",
        ),
        (
            Outcome::NoRoom,
            "There is no room for the vehicle here. Go to a more open place.",
        ),
        (
            Outcome::WrongPlace,
            "That vehicle cannot move here. Ships fly only in space, and ground vehicles need ground.",
        ),
        (
            Outcome::WrongVehicle,
            "Sit in the vehicle that these parts are for, and try again.",
        ),
    ]
};

fn cheat_words(outcome: sim::cheats::Outcome) -> &'static str {
    CHEAT_WORDS
        .iter()
        .find(|(each, _)| *each == outcome)
        .map_or("", |(_, words)| words)
}

/// The cheat order's outcome that `text` tells of, if it tells of one
/// (`console_view::ConsoleLog::echo`).
pub(crate) fn cheat_outcome(text: &str) -> Option<sim::cheats::Outcome> {
    CHEAT_WORDS
        .iter()
        .find(|(_, words)| *words == text)
        .map(|(outcome, _)| *outcome)
}

/// How a refused level's words begin: the game shows them in a message box
/// over the level-up and character screens (`show`).
pub const LEVEL_REFUSED: &str = "The level could not be taken.";

const ABILITIES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];

/// Why a level was refused, in words: `LEVEL_REFUSED`, then the reason,
/// each skill, feat, power and class by its name when the assets know it.
fn level_refused(why: sim::levels::Refusal, ui: Option<&mut Ui>) -> String {
    use sim::levels::{Refusal, Unpickable};
    let mut assets = ui.and_then(|ui| ui.assets.as_mut());
    let mut name = |table: &str, row: u16, column: &str| {
        assets
            .as_mut()
            .and_then(|assets| assets.cell_text(table, usize::from(row), column))
            .map_or_else(
                || format!("{table} row {row}"),
                |text| fmt_odyssey::code_page(&text).trim_ascii_end().to_string(),
            )
    };
    let unpickable = |why: Unpickable, needed: String| match why {
        Unpickable::NotTheClass => "The class does not offer it.".to_string(),
        Unpickable::Known => "The character knows it already.".to_string(),
        Unpickable::Needs(_) => format!("It needs {needed} first."),
        Unpickable::Level(level) => format!("It needs level {level}."),
        Unpickable::Bab(bab) => format!("It needs a base attack bonus of {bab}."),
        Unpickable::Ability(ability, least) => format!(
            "It needs {} of at least {least}.",
            ABILITIES.get(usize::from(ability)).unwrap_or(&"an ability")
        ),
    };
    let reason = match why {
        Refusal::Experience => "The party does not have enough experience for it.".to_string(),
        Refusal::Class(class) => format!(
            "The character cannot take a level as a {}.",
            name("classes", u16::from(class), "name")
        ),
        Refusal::Ability => {
            "Every fourth level raises one ability score by 1. The point must be spent at that level and at no other.".to_string()
        }
        Refusal::Feats(most) => format!("This level gives {most} feats, and more were picked."),
        Refusal::Powers(most) => format!("This level gives {most} powers, and more were picked."),
        Refusal::Ranks { skill, most } => format!(
            "{} can have at most {most} ranks at this level.",
            name("skills", u16::from(skill), "name")
        ),
        Refusal::SkillPoints { spent, had } => format!(
            "The skills picked cost {spent} skill points, but the character has {had} to spend."
        ),
        Refusal::Feat(feat, why) => {
            let needed = match why {
                Unpickable::Needs(need) => name("feat", need, "name"),
                _ => String::new(),
            };
            format!(
                "The feat {} cannot be picked. {}",
                name("feat", feat, "name"),
                unpickable(why, needed)
            )
        }
        Refusal::Power(power, why) => {
            let needed = match why {
                Unpickable::Needs(need) => name("spells", need, "name"),
                _ => String::new(),
            };
            format!(
                "The power {} cannot be picked. {}",
                name("spells", power, "name"),
                unpickable(why, needed)
            )
        }
    };
    format!("{LEVEL_REFUSED} {reason}")
}

/// Why a ship cannot fly to another place of the star systems.
fn cannot_travel(why: sim::travel::Refusal) -> &'static str {
    use sim::travel::Refusal;
    match why {
        Refusal::NoSuchPlace => "The ship cannot fly there, or it is there already.",
        Refusal::TooClose(_) => {
            "The ship is too close to a planet, a moon, a star or a station. Fly farther away first."
        }
        Refusal::TooFar(_) => {
            "The ship is too far away to land there. Fly to the planet or to the station first."
        }
        Refusal::NoWay => "No way leads there from here.",
        Refusal::NoDrive => "The ship has no hyperdrive that works.",
        Refusal::NotNow => "The ship cannot leave now.",
        Refusal::NoRoom => {
            "The ship cannot land, because the area has no free place for it. It waits for one. The pilot can stop the landing."
        }
        Refusal::NoArea => {
            "The ship cannot land, because the area cannot be loaded. The pilot has to stop the landing."
        }
    }
}
