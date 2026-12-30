//! What the screen for a vehicle shows (`ui::screens::vehicle`), and the key that opens it.
//!
//! [`show`] opens the screen when the player presses [`SCREEN_KEY`] in a seat of a vehicle. It
//! closes the screen when the player presses the key again or the character leaves the seat. The
//! key does nothing while another screen is open above it. While the screen is open it fills
//! `ViewModel::vehicle` in every frame from the newest snapshot. The orders of the player go
//! through `loot::action` to the simulation, which decides about them.

use bevy::prelude::*;
use sim::craft::{CraftState, Order};
use sim::{Instances, InternId, Kind, Level, PartInstanceId, Seat, SimId, Snapshot};
use ui::screen::ScreenId;
use ui::vm::{
    PartChoiceView, PartPlaceView, SquadShipView, VehicleCompanionView, VehicleSeatView,
    VehicleView,
};
use vehicle_api::{
    HardpointDef, Misfit, PartDef, PartNames, PowerLack, ShownText, Stat, VehicleCatalog,
    VehicleDef,
};
use vfs::resolver::Resolver;

use crate::leader_view::{Busy, busy};
use crate::net_join::Joined;
use crate::pad::Actions;
use crate::photo_mode::{PhotoMode, off as photo_mode_off};
use crate::profile::ActiveRules;
use crate::settings::Action as Key;
use crate::sim_host::{OwnSeat, OwnView, PresentedSnapshot, SceneSwap};
use crate::target_view::name_of;
use crate::ui_view::Ui;
use crate::vehicle_use::{Seated, VehicleUse, text_of};

/// The key that opens the screen and closes it again. A player who only watches follows the next
/// character with it. While the game asks the player something, the same key can refuse it
/// (`Key::EndCall`).
pub const SCREEN_KEY: Key = Key::Follow;

/// The area as the player's game knows it.
pub struct Around<'a> {
    /// The cell of the vehicle.
    pub snapshot: &'a Snapshot,
    /// The other cells with their levels, such as the inside of the ship.
    pub others: &'a [(&'a Level, &'a Snapshot)],
    pub level: &'a Level,
    pub resolver: Option<&'a Resolver>,
    /// What a workshop pays for an old part, as a share of its price.
    pub trade_in: f32,
    /// How fast a vehicle can be at a workshop on the ground.
    pub stands_m_s: f32,
}

impl Around<'_> {
    fn catalog(&self) -> &VehicleCatalog {
        self.level.vehicles()
    }

    fn craft(&self, id: SimId) -> Option<&CraftState> {
        let mut crafts = self.snapshot.crafts.iter();
        crafts.find(|(own, _)| *own == id).map(|(_, craft)| craft)
    }

    fn vehicle(&self, craft: &CraftState) -> Option<&VehicleDef> {
        self.catalog().vehicle(craft.body.as_ref()?.class)
    }

    /// The name of the vehicle `craft`.
    fn name(&self, craft: &CraftState) -> Option<String> {
        let vehicle = self.vehicle(craft)?;
        let name = text_of(&vehicle.record.name, self.resolver);
        Some(name.unwrap_or_else(|| vehicle.name.clone()))
    }

    /// The name of the character `who` in the cell with this level and this snapshot. Somebody
    /// without a name can still take a seat, so the player reads another word for that character.
    fn person(&self, (level, snapshot): (&Level, &Snapshot), who: SimId) -> String {
        let entity = snapshot.get(who);
        let persona = entity.and_then(|entity| match entity.kind {
            Kind::Avatar(seat) => sim::persona::of(&snapshot.personas, seat),
            _ => None,
        });
        let persona = persona.map(|persona| persona.name.clone());
        let known = || Some(name_of(entity?, &Instances::in_snapshot(level, snapshot)));
        (persona.filter(|name| !name.is_empty()))
            .or_else(|| known().filter(|name| !name.is_empty()))
            .unwrap_or_else(|| "Somebody".into())
    }

    /// What the record calls a seat or a hardpoint. One without a name of its own is called as
    /// its key says it, so that `gun_left` is "Gun left".
    fn place(&self, name: Option<&ShownText>, key: &str) -> Vec<u8> {
        let own = name.and_then(|name| text_of(name, self.resolver));
        words(&own.unwrap_or_else(|| sentence(&key.replace('_', " "))))
    }
}

/// `text` as the game's bytes. A record of a mod can have any letter in it.
pub(crate) fn words(text: &str) -> Vec<u8> {
    fmt_odyssey::written_bytes(text)
}

/// `text` with a capital letter at its start.
fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next();
    first
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(letters)
        .collect()
}

/// Whether a workshop works on the craft `own` now. `stands_m_s` is how fast it can be at a
/// workshop on the ground.
pub fn is_at_workshop((snapshot, level): (&Snapshot, &Level), own: SimId, stands_m_s: f32) -> bool {
    let crafts = || {
        snapshot
            .crafts
            .iter()
            .filter_map(|(id, craft)| Some((*id, craft.body.as_ref()?, craft.systems.as_ref())))
    };
    let stands = (!level.is_open_space()).then_some(stands_m_s);
    crafts()
        .find(|(id, ..)| *id == own)
        .is_some_and(|(_, body, _)| {
            let workshop = (level.vehicles()).workshop((own, body), crafts(), stands);
            workshop.is_some()
        })
}

/// What the screen shows to the player `seat`, who sits in `seated`.
pub fn view(around: &Around<'_>, seat: Seat, seated: &Seated) -> Option<VehicleView> {
    let craft = around.craft(seated.vehicle)?;
    let vehicle = around.vehicle(craft)?;
    let cell = (around.snapshot, around.level);
    let workshop = is_at_workshop(cell, seated.vehicle, around.stands_m_s);
    Some(VehicleView {
        name: words(&around.name(craft)?),
        seats: seats(around, vehicle, craft),
        companions: companions(around, vehicle, craft, seat),
        squad: squad(around, seated.vehicle),
        leads: seated.commands,
        places: (vehicle.hardpoints.iter())
            .filter(|place| {
                let mut systems = craft.systems.iter();
                systems.any(|systems| vehicle.has_place(systems, place))
            })
            .filter_map(|place| part_place(around, (vehicle, craft), place))
            .collect(),
        credits: around.snapshot.goods.credits(seat),
        workshop,
        // The simulation changes no parts for somebody who controls the vehicle from a distance.
        commands: (vehicle.seats.get(usize::from(seated.seat)))
            .is_some_and(|seat| seat.commands() && !seat.is_remote()),
        power: (craft.systems.as_ref()).map_or_else(Vec::new, |systems| {
            let parts = around.catalog().part_names(vehicle, systems);
            power(around, vehicle, &parts, "use")
        }),
    })
}

/// What the reactor of `vehicle` cannot do with `parts`, as sentences. There is nothing to read
/// when it makes enough power. `they` is what the parts do, such as `use`.
fn power(around: &Around<'_>, vehicle: &VehicleDef, parts: &PartNames, they: &str) -> Vec<u8> {
    let catalog = around.catalog();
    let Some(PowerLack { draw, output, dark }) = catalog.lack_of_power(vehicle, parts) else {
        return Vec::new();
    };
    let mut said = words(&format!(
        "The parts {they} {draw} units of power, and the reactor makes {output}. With equal shares there is no power for "
    ));
    for (nth, part) in (dark.iter().filter_map(|part| catalog.part(*part))).enumerate() {
        if nth > 0 {
            said.extend(words(", "));
        }
        said.extend(part_name(around, part));
    }
    said.push(b'.');
    said
}

/// What the player reads for a part.
fn part_name(around: &Around<'_>, part: &PartDef) -> Vec<u8> {
    let own = text_of(&part.record.name, around.resolver);
    words(&own.unwrap_or_else(|| part.name.clone()))
}

fn seats(around: &Around<'_>, vehicle: &VehicleDef, craft: &CraftState) -> Vec<VehicleSeatView> {
    let states = craft.seats.iter().flat_map(|seats| &seats.0);
    let cell = (around.level, around.snapshot);
    (vehicle.seats.iter().zip(states).enumerate())
        .map(|(nth, (seat, state))| {
            let who = (state.occupant).map(|who| around.person(cell, who));
            VehicleSeatView {
                id: InternId::of(&seat.name).0,
                name: around.place(seat.record.name.as_ref(), &seat.name),
                taken_by: who.as_deref().map_or_else(Vec::new, words),
                crew: seat.crew(state).is_some(),
                pilot: vehicle.pilot_seat() == Some(nth),
                locked: seat.is_locked(state),
            }
        })
        .collect()
}

/// The companions whom the player `seat` commands. Only the first player does that.
fn companions(
    around: &Around<'_>,
    vehicle: &VehicleDef,
    craft: &CraftState,
    seat: Seat,
) -> Vec<VehicleCompanionView> {
    if seat != Seat(0) {
        return Vec::new();
    }
    let seats = craft.seats.iter().flat_map(|seats| &seats.0);
    let seats: Vec<_> = (vehicle.seats.iter().zip(seats)).collect();
    let own = (around.level, around.snapshot);
    let cells = std::iter::once(own).chain(around.others.iter().copied());
    let mut found: Vec<VehicleCompanionView> = Vec::new();
    for (level, snapshot) in cells {
        for entity in &snapshot.entities {
            let is_known = found.iter().any(|known| known.id == entity.id.0);
            if is_known || !snapshot.follows(entity, seat) {
                continue;
            }
            let own = (seats.iter()).find(|(_, state)| state.occupant == Some(entity.id));
            found.push(VehicleCompanionView {
                id: entity.id.0,
                name: words(&around.person((level, snapshot), entity.id)),
                seat: own.map(|(seat, _)| InternId::of(&seat.name).0),
            });
        }
    }
    found.sort_by_key(|companion| companion.id);
    found
}

/// The ships of the squad that the vehicle `leader` leads, by their places in the formation.
fn squad(around: &Around<'_>, leader: SimId) -> Vec<SquadShipView> {
    let place = |craft: &CraftState| Some(craft.body.as_ref()?.body.pos);
    let own = around.craft(leader).and_then(place);
    let mut ships: Vec<(u8, SquadShipView)> = (around.snapshot.crafts.iter())
        .filter_map(|(id, craft)| {
            let pilot = craft.pilot?;
            let wing = pilot.wing.filter(|wing| wing.leader == leader)?;
            let whole = around.vehicle(craft)?.record.hull_points.max(1);
            let hull = craft.systems.as_ref().map_or(whole, |systems| systems.hull);
            let way = place(craft)?.minus(own?);
            let does = match pilot.order {
                Order::Free => "Attacks freely".into(),
                Order::Follow => "Follows you".into(),
                Order::Hold(_) => "Stays there".into(),
                Order::Go(_) => "Flies to its goal".into(),
                Order::Attack(target) => {
                    let name = around.craft(target).and_then(|craft| around.name(craft));
                    let name = name.map(|name| format!("Attacks the {name}"));
                    name.unwrap_or_else(|| "Attacks your target".into())
                }
            };
            let ship = SquadShipView {
                id: id.0,
                name: words(&around.name(craft)?),
                hull: (i64::from(hull.clamp(0, whole)) * 100 / i64::from(whole)) as u8,
                far_m: Vec3::from_array(way).length() as u32,
                does: words(&does),
            };
            Some((wing.slot, ship))
        })
        .collect();
    ships.sort_by_key(|(slot, ship)| (*slot, ship.id));
    ships.into_iter().map(|(_, ship)| ship).collect()
}

/// A place for a part. There is nothing to show for a dock port and other places that no part
/// fits into.
fn part_place(
    around: &Around<'_>,
    (vehicle, craft): (&VehicleDef, &CraftState),
    place: &HardpointDef,
) -> Option<PartPlaceView> {
    let catalog = around.catalog();
    let systems = craft.systems.as_ref()?;
    let own = systems.parts.iter().find(|own| own.hardpoint == place.id);
    let part = own.and_then(|own| catalog.part(own.part));
    let name = |part: &PartDef| part_name(around, part);
    let price = |part: Option<InternId>| catalog.price(systems, (place.id, part), around.trade_in);
    let with = |part: Option<InternId>| catalog.with_part(vehicle, systems, (place.id, part));
    let choices: Vec<PartChoiceView> = (catalog.parts_for(place).into_iter())
        .filter(|new| own.is_none_or(|own| own.part != new.id))
        .map(|new| {
            let (rolls, chances) = chances(new);
            let (refused, power) = match with(Some(new.id)) {
                Ok(parts) => (Vec::new(), power(around, vehicle, &parts, "then use")),
                Err(says) => (why(&says), Vec::new()),
            };
            PartChoiceView {
                id: new.id.0,
                name: name(new),
                price: price(Some(new.id)),
                refused,
                rolls,
                chances,
                power,
            }
        })
        .collect();
    if choices.is_empty() && own.is_none() {
        return None;
    }
    Some(PartPlaceView {
        id: place.id.0,
        name: words(&place_name(vehicle, place, around.resolver)),
        part: part.map_or_else(Vec::new, name),
        condition: own.map_or(0, |own| (own.integrity / 10) as u8),
        changes: (own.zip(part)).map_or_else(Vec::new, |(own, part)| changes(part, own.instance)),
        worth: own.filter(|_| with(None).is_ok()).map(|_| -price(None)),
        choices,
    })
}

/// What the record calls a hardpoint. A place on a part comes after the hardpoint of this part, as
/// in "Top turret, left".
pub fn place_name(
    vehicle: &VehicleDef,
    place: &HardpointDef,
    resolver: Option<&Resolver>,
) -> String {
    let own = (place.record.name.as_ref()).and_then(|name| text_of(name, resolver));
    let Some(on) = &place.on else {
        return own.unwrap_or_else(|| sentence(&place.name.replace('_', " ")));
    };
    let mut hardpoints = vehicle.hardpoints.iter();
    let below = hardpoints.find(|below| below.id == on.hardpoint);
    let below = below.map_or_else(String::new, |below| place_name(vehicle, below, resolver));
    let own = own.unwrap_or_else(|| on.own.replace('_', " "));
    format!("{below}, {own}")
}

/// What the player reads for a number of a vehicle that a part changes.
const fn number(stat: Stat) -> &'static str {
    match stat {
        Stat::Mass => "mass",
        Stat::Accel => "acceleration",
        Stat::Brake => "brakes",
        Stat::LeftAccel => "thrust to the left",
        Stat::RightAccel => "thrust to the right",
        Stat::UpAccel => "thrust up",
        Stat::DownAccel => "thrust down",
        Stat::Pitch => "pitch rate",
        Stat::Yaw => "yaw rate",
        Stat::Roll => "roll rate",
        Stat::TopSpeed => "top speed",
        Stat::BoostSpeed => "boost speed",
        Stat::Shield => "shield points",
        Stat::ShieldRecharge => "shield recharge",
        Stat::Sensors => "sensor range",
        Stat::Signature => "distance at which others find it",
        Stat::JumpTime => "charging time of the jump drive",
        Stat::Thrust => "thrust in all directions",
        Stat::Turn => "all turn rates",
        Stat::Spread => "spread of the guns",
    }
}

/// Thousandths as percent, with a digit after the point only when it is needed.
fn percent(thousandths: i16) -> String {
    let (whole, rest) = (thousandths.abs() / 10, thousandths.abs() % 10);
    let sign = if thousandths < 0 { "-" } else { "" };
    match rest {
        0 => format!("{sign}{whole}%"),
        rest => format!("{sign}{whole}.{rest}%"),
    }
}

/// What the one part `own` changes by chance.
fn changes(part: &PartDef, own: PartInstanceId) -> Vec<u8> {
    let each = part.rolls(own).map(|(stat, by)| {
        let plus = if by > 0 { "+" } else { "" };
        format!("{} {plus}{}", number(stat), percent(by))
    });
    words(&each.collect::<Vec<_>>().join(", "))
}

/// What a new part of this kind can change by chance.
fn chances(part: &PartDef) -> (usize, Vec<u8>) {
    let (rolls, numbers) = part.chances();
    let each = numbers.iter().map(|(stat, [low, high])| {
        format!("{} {} to {}", number(*stat), percent(*low), percent(*high))
    });
    (rolls, words(&each.collect::<Vec<_>>().join(", ")))
}

/// The first reason why a vehicle cannot have a part, as a sentence.
fn why(says: &[Misfit]) -> Vec<u8> {
    says.first().map_or_else(Vec::new, |first| {
        words(&format!("{}.", sentence(&first.says.replace('`', ""))))
    })
}

/// Whether the screen is open after this frame. `pressed` says that the key was pressed and that no
/// screen is open above this one. `can_open` says that the player sits in a vehicle and that
/// nothing else has the keys.
pub(crate) const fn stays_open(is_open: bool, pressed: bool, can_open: bool) -> bool {
    if is_open {
        !pressed
    } else {
        pressed && can_open
    }
}

/// Opens the screen, fills it, and closes it.
pub(crate) fn show(
    (presented, seat): (Res<PresentedSnapshot>, Res<OwnSeat>),
    (own, joined): (Option<Res<OwnView>>, Option<Res<Joined>>),
    (swap, used, book): (Res<SceneSwap>, Res<VehicleUse>, Option<Res<ActiveRules>>),
    (actions, photo): (Option<Res<Actions>>, Option<Res<PhotoMode>>),
    taken: ParamSet<(Busy, Option<ResMut<Ui>>)>,
) {
    let mut taken = taken;
    let is_busy = busy(taken.p0()) || !photo_mode_off(photo);
    let Some(mut ui) = taken.p1() else { return };
    let ui = ui.bypass_change_detection();
    let is_open = ui
        .stack
        .screens()
        .any(|open| open.0 == ui::screens::vehicle::NAME);
    let snapshot = presented.0.current();
    let refuses = |actions: &Actions| {
        actions.pressed(Key::EndCall) && crate::party_calls::waits_for_answer(snapshot, seat.0)
    };
    // The keys belong to the screen on top. The console is above all of them.
    let is_top = ui.stack.top() == Some(ScreenId(ui::screens::vehicle::NAME));
    let has_keys = !is_open || is_top && ui.vm.console.is_none();
    let pressed = has_keys
        && actions.is_some_and(|actions| actions.pressed(SCREEN_KEY) && !refuses(&actions));
    let stays = stays_open(is_open, pressed, !is_busy && used.seated.is_some());
    let opens = stays && !is_open;
    if !stays {
        if is_open {
            ui.stack.close(ui::screens::vehicle::NAME);
        }
        ui.vm.vehicle = None;
        return;
    }
    let rules = book.as_ref().map(|book| &book.0.vehicles.workshop);
    let trade_in = rules.map(|rules| rules.trade_in);
    let stands_m_s = rules.map(|rules| rules.stands_m_s);
    let others: Vec<(&Level, &Snapshot)> = match (own.as_deref(), joined.as_deref()) {
        (Some(own), Some(joined)) => (own.others.iter())
            .filter_map(|other| Some((joined.cells.level(other.cell)?, other.shown.current())))
            .collect(),
        _ => Vec::new(),
    };
    let around = Around {
        snapshot,
        others: &others,
        level: &swap.level,
        resolver: swap.resolver.as_deref(),
        trade_in: trade_in.unwrap_or(rules::vehicles::workshop::TRADE_IN),
        stands_m_s: stands_m_s.unwrap_or(rules::vehicles::workshop::STANDS_M_S),
    };
    ui.vm.vehicle = (used.seated.as_ref()).and_then(|seated| view(&around, seat.0, seated));
    match (&ui.vm.vehicle, opens) {
        (Some(_), true) => {
            ui.stack.open(ui::screens::vehicle::NAME, &ui.vm);
        }
        (None, _) => ui.stack.close(ui::screens::vehicle::NAME),
        (Some(_), false) => {}
    }
}
