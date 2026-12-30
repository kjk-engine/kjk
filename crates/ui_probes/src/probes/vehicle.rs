//! The screen for a vehicle (`screens::vehicle`): its three pages, what the buttons order, and
//! which of them can be pressed.

use fmt_odyssey::gui::Control;

use super::chargen::presses;
use super::menus::{keys, root};
use super::paint::{Fake, button};
use super::vm_screens::{disabled, label, list, opened, words};
use super::{Check, check, expect};
use crate::input::UiInput;
use crate::intent::{GameAction, Intent, SquadOrder, VehicleAct};
use crate::screen::Stack;
use crate::vm::{
    PartChoiceView, PartPlaceView, SquadShipView, VehicleCompanionView, VehicleSeatView,
    VehicleView, ViewModel,
};

const COPILOT: u64 = 11;
const GUNNER: u64 = 12;
const MISSION: u32 = 21;
const ZAALBAR: u32 = 22;
const ESCORT: u32 = 31;
const TURRET: u64 = 41;
const REACTOR: u64 = 42;
const ION: u64 = 51;
const HEAVY: u64 = 52;

fn vehicle() -> VehicleView {
    let own = |words: &str| words.as_bytes().to_vec();
    let seat = |id: u64, name: &str, taken_by: &str| VehicleSeatView {
        id,
        name: own(name),
        taken_by: own(taken_by),
        pilot: id == 10,
        ..VehicleSeatView::default()
    };
    let companion = |id: u32, name: &str, seat| VehicleCompanionView {
        id,
        name: own(name),
        seat,
    };
    let part = |id: u64, name: &str, price: i32, refused: &str| PartChoiceView {
        id,
        name: own(name),
        price,
        refused: own(refused),
        ..PartChoiceView::default()
    };
    VehicleView {
        name: own("Freighter"),
        seats: vec![
            seat(10, "Pilot", "Player"),
            seat(COPILOT, "Copilot", "Mission"),
            seat(GUNNER, "Gunner", ""),
        ],
        companions: vec![
            companion(MISSION, "Mission", Some(COPILOT)),
            companion(ZAALBAR, "Zaalbar", None),
        ],
        squad: vec![SquadShipView {
            id: ESCORT,
            name: own("Courier"),
            hull: 90,
            far_m: 200,
            does: own("Follows you"),
        }],
        leads: true,
        places: vec![
            PartPlaceView {
                id: TURRET,
                name: own("Turret"),
                part: own("Laser"),
                condition: 100,
                worth: Some(500),
                changes: own("top speed +6%, mass -3%"),
                choices: vec![
                    PartChoiceView {
                        rolls: 2,
                        chances: own("yaw rate 5% to 20%, mass -5% to 0%"),
                        power: own("There is no power for the Beam."),
                        ..part(ION, "Ion cannon", 1_500, "")
                    },
                    part(HEAVY, "Heavy cannon", 9_000, ""),
                    part(53, "Beam", 100, "It is too heavy."),
                ],
            },
            PartPlaceView {
                id: REACTOR,
                name: own("Reactor"),
                part: own("Reactor"),
                condition: 100,
                worth: None,
                changes: Vec::new(),
                choices: Vec::new(),
            },
        ],
        credits: 2_000,
        workshop: true,
        commands: true,
        power: own("There is no power for the Laser."),
    }
}

/// The screen over a layout with the tags of its own one.
struct Desk {
    assets: Fake,
    vm: ViewModel,
    stack: Stack,
}

impl Desk {
    fn open(view: VehicleView) -> Self {
        let mut assets = Fake::new();
        let mut controls: Vec<Control> = [
            "BTN_TAB0",
            "BTN_TAB1",
            "BTN_TAB2",
            "BTN_CHOICE",
            "BTN_ACT0",
            "BTN_ACT1",
            "BTN_ACT2",
            "BTN_ACT3",
            "BTN_BACK",
        ]
        .iter()
        .enumerate()
        .map(|(at, tag)| button(tag, [400, 10 + at as i32 * 24, 100, 20], b""))
        .collect();
        controls.extend([
            label("LBL_TITLE", 0),
            list("LB_ROWS", 0),
            list("LB_DESC", 200),
        ]);
        assets
            .layouts
            .insert("kjk:vehicle", root(640, 480, controls));
        assets.layouts.insert("top", root(640, 480, Vec::new()));
        let vm = ViewModel {
            vehicle: Some(view),
            ..ViewModel::default()
        };
        let stack = opened("vehicle", &mut assets, &vm);
        Self { assets, vm, stack }
    }

    /// The orders that a press of `tag` gives.
    fn press(&mut self, tag: &str) -> Vec<VehicleAct> {
        let intents = presses(&mut self.stack, &mut self.assets, &self.vm, &[tag]);
        let acts = intents.into_iter().filter_map(|intent| match intent {
            Intent::Game(GameAction::Vehicle(act)) => Some(act),
            _ => None,
        });
        acts.collect()
    }

    /// A click on the row `nth` of the list. The layout is in the middle of a window of 800 by
    /// 600, and each row is 20 tall.
    fn choose(&mut self, nth: u8) {
        let click = UiInput {
            pointer: Some([80.0 + 50.0, 60.0 + 20.0 * (f32::from(nth) + 0.5)]),
            moved: true,
            click: true,
            ..keys(&[])
        };
        self.stack.step(&mut self.assets, &self.vm, &click);
    }

    fn says(&self, tag: &str) -> String {
        words(&self.stack, &self.vm, tag)
    }

    /// The text beside the list. It is a list too, with one row for each paragraph.
    fn about(&self) -> String {
        let text = self.stack.state_of("LB_DESC", &self.vm);
        let rows = text
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| list.rows);
        let rows = rows.iter().map(|row| String::from_utf8_lossy(&row.text));
        rows.collect()
    }

    /// Whether each of the four buttons can be pressed.
    fn open_acts(&self) -> [bool; 4] {
        ["BTN_ACT0", "BTN_ACT1", "BTN_ACT2", "BTN_ACT3"]
            .map(|tag| !disabled(&self.stack, &self.vm, tag))
    }
}

fn crew() -> Result<String, String> {
    let mut desk = Desk::open(vehicle());
    let title = desk.says("LBL_TITLE");
    // The pilot's seat is chosen first, and Mission sits in the second one.
    let at_pilot = (desk.says("BTN_CHOICE"), desk.open_acts());
    desk.choose(2);
    let gets_up = desk.press("BTN_ACT1");
    let changes = desk.press("BTN_ACT0");
    desk.press("BTN_CHOICE");
    let next = desk.says("BTN_CHOICE");
    let sits = desk.press("BTN_ACT0");
    let stands = desk.press("BTN_ACT1");
    let order = |who: u32, seat: Option<u64>| vec![VehicleAct::Crew { who, seat }];
    let told = format!(
        "{title}: {at_pilot:?}, {gets_up:?}, {changes:?}, then {next}: {sits:?}, {stands:?}"
    );
    let is_right = title == "Freighter"
        && at_pilot.0 == "Mission"
        && at_pilot.1[..2] == [false, true]
        && gets_up == order(MISSION, None)
        && changes == order(MISSION, Some(GUNNER))
        && next == "Zaalbar"
        && sits == order(ZAALBAR, Some(GUNNER))
        && stands.is_empty();
    expect(&told, is_right).map(|()| told)
}

fn squad() -> Result<String, String> {
    let mut desk = Desk::open(vehicle());
    desk.press("BTN_TAB1");
    let all = desk.press("BTN_ACT0");
    desk.choose(1);
    let one: Vec<VehicleAct> = ["BTN_ACT1", "BTN_ACT2", "BTN_ACT3"]
        .iter()
        .flat_map(|tag| desk.press(tag))
        .collect();
    let mut guest = Desk::open(VehicleView {
        leads: false,
        ..vehicle()
    });
    guest.press("BTN_TAB1");
    let refused = guest.press("BTN_ACT0");
    let order = |ship: Option<u32>, order: SquadOrder| VehicleAct::Squad { ship, order };
    let own = Some(ESCORT);
    let wanted = [
        order(own, SquadOrder::Free),
        order(own, SquadOrder::Follow),
        order(own, SquadOrder::Hold),
    ];
    let told = format!("all: {all:?}, one ship: {one:?}, who is no pilot: {refused:?}");
    let is_right = all == [order(None, SquadOrder::Attack)] && one == wanted && refused.is_empty();
    expect(&told, is_right).map(|()| told)
}

fn parts() -> Result<String, String> {
    let mut desk = Desk::open(vehicle());
    desk.press("BTN_TAB2");
    let mut seen = Vec::new();
    for _ in 0..4 {
        let acts = desk.open_acts();
        seen.push((desk.says("BTN_CHOICE"), acts[0]));
        desk.press("BTN_CHOICE");
    }
    let mut desk = Desk::open(vehicle());
    desk.press("BTN_TAB2");
    let about = desk.about();
    let fits = desk.press("BTN_ACT0");
    let out = desk.press("BTN_ACT1");
    desk.choose(1);
    let needed = (desk.says("BTN_CHOICE"), desk.open_acts());
    let at_reactor = desk.about();
    let mut away = Desk::open(VehicleView {
        workshop: false,
        ..vehicle()
    });
    away.press("BTN_TAB2");
    let closed = away.open_acts();
    let mut passenger = Desk::open(VehicleView {
        commands: false,
        ..vehicle()
    });
    passenger.press("BTN_TAB2");
    let forbidden = passenger.open_acts();
    let part = |part: Option<u64>| {
        vec![VehicleAct::Part {
            place: TURRET,
            part,
        }]
    };
    let told = format!(
        "the parts {seen:?}, the text {about:?}, fits {fits:?}, out {out:?}, a part that is needed {needed:?}, without a workshop {closed:?}, for a passenger {forbidden:?}"
    );
    let named = |name: &str, open| (name.to_string(), open);
    let is_right = seen
        == [
            named("Ion cannon", true),
            named("Heavy cannon", false),
            named("Beam", false),
            named("Ion cannon", true),
        ]
        && about
            .starts_with("Laser changes these numbers of the vehicle: top speed +6%, mass -3%. ")
        && about.contains(
            "Each of these parts changes 2 numbers by chance: yaw rate 5% to 20%, mass -5% to 0%.",
        )
        && about.contains("There is no power for the Beam.")
        && !about.contains("There is no power for the Laser.")
        && at_reactor.contains("There is no power for the Laser.")
        && fits == part(Some(ION))
        && out == part(None)
        && needed.1[..2] == [false; 2]
        && closed[..2] == [false; 2]
        && forbidden[..2] == [false; 2];
    expect(&told, is_right).map(|()| told)
}

/// The screen also opens without a vehicle, and nothing on it does anything then.
fn empty() -> Result<String, String> {
    let mut desk = Desk::open(VehicleView::default());
    desk.vm.vehicle = None;
    let mut acts = Vec::new();
    for tab in ["BTN_TAB0", "BTN_TAB1", "BTN_TAB2"] {
        desk.press(tab);
        for tag in ["BTN_ACT0", "BTN_ACT1", "BTN_CHOICE"] {
            acts.extend(desk.press(tag));
        }
    }
    let title = desk.says("LBL_TITLE");
    presses(&mut desk.stack, &mut desk.assets, &desk.vm, &["BTN_BACK"]);
    let is_shut = desk.stack.top().is_none_or(|top| top.0 != "vehicle");
    let told = format!("the title is {title}, orders {acts:?}, closed {is_shut}");
    expect(&told, title == "Vehicle" && acts.is_empty() && is_shut).map(|()| told)
}

pub(super) fn all() -> Vec<Check> {
    vec![
        check("vehicle_crew", crew()),
        check("vehicle_squad", squad()),
        check("vehicle_parts", parts()),
        check("vehicle_empty", empty()),
    ]
}
