//! The screen for the vehicle that the player's character sits in. It has three pages.
//!
//! - Crew shows the seats and who sits in them. The player tells a companion to take a seat or
//!   to get out.
//! - Squad shows the ships that fly with the own one. The player gives an order to one of them
//!   or to all of them.
//! - Parts shows the places for parts. A workshop changes them for credits.
//!
//! The three pages share one layout of kjk's own (`data/ui/layouts/vehicle.toml`), because each
//! of them is a list, a text about the chosen row and a few buttons. The game fills the view
//! model (`vm::VehicleView`) and carries out the orders (`intent::VehicleAct`).

use fmt_odyssey::gui::Control;

use crate::intent::{GameAction, Intent, SquadOrder, VehicleAct};
use crate::paint::{Column, ControlState, Field, ListView, Look, Row, Side};
use crate::screen::{Screen, ScreenId};
use crate::screens::pages::description;
use crate::screens::tab::{hidden, text};
use crate::strings;
use crate::vm::{PartChoiceView, PartPlaceView, VehicleCompanionView, VehicleView, ViewModel};

/// The name that opens the screen.
pub const NAME: &str = "vehicle";

const ROWS: &str = "LB_ROWS";
const ABOUT: &str = "LB_DESC";
/// The button that goes through the companions, or through the parts for a place.
const CHOICE: &str = "BTN_CHOICE";
const TABS: [&str; 3] = ["BTN_TAB0", "BTN_TAB1", "BTN_TAB2"];
const ACTS: [&str; 4] = ["BTN_ACT0", "BTN_ACT1", "BTN_ACT2", "BTN_ACT3"];
/// The orders in the order of `strings::SQUAD_ORDERS`.
const ORDERS: [SquadOrder; 4] = [
    SquadOrder::Attack,
    SquadOrder::Free,
    SquadOrder::Follow,
    SquadOrder::Hold,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Crew,
    Squad,
    Parts,
}

const PAGES: [Page; 3] = [Page::Crew, Page::Squad, Page::Parts];

#[derive(Default)]
pub struct Vehicle {
    page: Page,
    /// The chosen row of the page.
    row: usize,
    /// The chosen companion or part, counted on without an end. The number of choices can
    /// change while the screen is open.
    choice: usize,
    /// The list shows other rows than before.
    anew: bool,
}

/// What one of the buttons under the list does now.
struct Act {
    words: &'static str,
    /// `None` when the button cannot be pressed.
    does: Option<VehicleAct>,
}

fn field(words: impl Into<Vec<u8>>) -> Field {
    Field {
        text: words.into(),
        ..Field::default()
    }
}

fn row(fields: Vec<Field>, dimmed: bool) -> Row {
    Row {
        fields,
        look: Look {
            dimmed,
            ..Look::default()
        },
        ..Row::default()
    }
}

fn columns(shares: &[(f32, Side)]) -> Vec<Column> {
    let column = |&(share, side): &(f32, Side)| Column { share, side };
    shares.iter().map(column).collect()
}

/// The words of several sentences, with a space between them.
fn sentences(parts: &[Vec<u8>]) -> Vec<u8> {
    let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    let parts: Vec<&[u8]> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(&b' ')
}

impl Vehicle {
    /// The companion that the button for the choice names.
    fn companion<'v>(&self, view: &'v VehicleView) -> Option<&'v VehicleCompanionView> {
        let count = view.companions.len();
        view.companions.get(self.choice.checked_rem(count)?)
    }

    fn place<'v>(&self, view: &'v VehicleView) -> Option<&'v PartPlaceView> {
        view.places.get(self.row)
    }

    /// The part that the button for the choice names.
    fn part<'v>(&self, view: &'v VehicleView) -> Option<&'v PartChoiceView> {
        let choices = &self.place(view)?.choices;
        choices.get(self.choice.checked_rem(choices.len())?)
    }

    fn list(&self, view: &VehicleView) -> ListView {
        let (rows, columns): (Vec<Row>, _) = match self.page {
            Page::Crew => {
                let seats = view.seats.iter().map(|seat| {
                    let who = match (seat.taken_by.is_empty(), seat.locked, seat.crew) {
                        (false, ..) => seat.taken_by.clone(),
                        (true, true, _) => strings::bytes(strings::SEAT_LOCKED),
                        (true, false, true) => strings::bytes(strings::SEAT_CREW),
                        (true, false, false) => strings::bytes(strings::SEAT_FREE),
                    };
                    row(vec![field(seat.name.clone()), field(who)], false)
                });
                let shares = [(1.0, Side::Left), (1.0, Side::Left)];
                (seats.collect(), columns(&shares))
            }
            Page::Squad => {
                let ships = view.squad.iter().map(|ship| {
                    let fields = vec![
                        field(ship.name.clone()),
                        field(format!("{}%", ship.hull)),
                        field(format!("{} m", ship.far_m)),
                        field(ship.does.clone()),
                    ];
                    row(fields, false)
                });
                let all = row(vec![field(strings::SQUAD_ALL)], false);
                let all = (!view.squad.is_empty()).then_some(all);
                let shares = [
                    (4.0, Side::Left),
                    (1.0, Side::Right),
                    (1.6, Side::Right),
                    (4.0, Side::Left),
                ];
                (all.into_iter().chain(ships).collect(), columns(&shares))
            }
            Page::Parts => {
                let places = view.places.iter().map(|place| {
                    let is_empty = place.part.is_empty();
                    let (part, left) = match is_empty {
                        true => (strings::bytes(strings::PART_NONE), Vec::new()),
                        false => (
                            place.part.clone(),
                            format!("{}%", place.condition).into_bytes(),
                        ),
                    };
                    let fields = vec![field(place.name.clone()), field(part), field(left)];
                    row(fields, is_empty)
                });
                let shares = [(4.0, Side::Left), (5.0, Side::Left), (1.0, Side::Right)];
                (places.collect(), columns(&shares))
            }
        };
        ListView {
            selected: (self.row < rows.len()).then_some(self.row),
            rows,
            columns,
            ..ListView::default()
        }
    }

    /// The words of the button for the choice. `None` hides the button.
    fn choice(&self, view: &VehicleView) -> Option<ControlState> {
        let (name, count) = match self.page {
            Page::Crew => (
                self.companion(view).map(|who| who.name.clone()),
                view.companions.len(),
            ),
            Page::Squad => return None,
            Page::Parts => {
                let place = self.place(view)?;
                let part = self.part(view).map(|part| part.name.clone());
                let none = || strings::bytes(strings::PART_NO_CHOICE);
                (Some(part.unwrap_or_else(none)), place.choices.len())
            }
        };
        Some(ControlState {
            text: Some(name?),
            arrows: count > 1,
            disabled: count == 0,
            ..ControlState::default()
        })
    }

    /// What the button `nth` under the list does. `None` hides the button.
    fn act(&self, view: &VehicleView, nth: usize) -> Option<Act> {
        match self.page {
            Page::Crew => {
                let who = self.companion(view)?;
                let seat = view.seats.get(self.row);
                match nth {
                    0 => {
                        let seat = seat
                            .filter(|seat| seat.taken_by.is_empty() && !seat.pilot && !seat.locked);
                        Some(Act {
                            words: strings::SEAT_TAKE,
                            does: seat.map(|seat| VehicleAct::Crew {
                                who: who.id,
                                seat: Some(seat.id),
                            }),
                        })
                    }
                    1 => Some(Act {
                        words: strings::SEAT_LEAVE,
                        does: who.seat.map(|_| VehicleAct::Crew {
                            who: who.id,
                            seat: None,
                        }),
                    }),
                    _ => None,
                }
            }
            Page::Squad => {
                let ship = match self.row.checked_sub(1) {
                    Some(nth) => Some(view.squad.get(nth)?.id),
                    None => None,
                };
                let order = *ORDERS.get(nth).filter(|_| !view.squad.is_empty())?;
                Some(Act {
                    words: strings::SQUAD_ORDERS[nth],
                    does: view.leads.then_some(VehicleAct::Squad { ship, order }),
                })
            }
            Page::Parts => {
                let place = self.place(view)?;
                let part = |part: Option<u64>| VehicleAct::Part {
                    place: place.id,
                    part,
                };
                let is_open = view.workshop && view.commands;
                match nth {
                    0 => {
                        let new = self.part(view).filter(|new| {
                            is_open && new.refused.is_empty() && new.price <= view.credits
                        });
                        Some(Act {
                            words: strings::PART_FIT,
                            does: new.map(|new| part(Some(new.id))),
                        })
                    }
                    1 => Some(Act {
                        words: strings::PART_REMOVE,
                        does: place.worth.filter(|_| is_open).map(|_| part(None)),
                    }),
                    _ => None,
                }
            }
        }
    }

    /// What the player reads about the chosen row.
    fn about(&self, view: &VehicleView) -> Vec<u8> {
        let own = |words: &str| strings::bytes(words);
        match self.page {
            Page::Crew => {
                let is_pilot = view.seats.get(self.row).is_some_and(|seat| seat.pilot);
                own(match (view.companions.is_empty(), is_pilot) {
                    (true, _) => strings::SEAT_NOBODY,
                    (false, true) => strings::SEAT_PILOT_HELP,
                    (false, false) => strings::SEAT_HELP,
                })
            }
            Page::Squad => own(match (view.squad.is_empty(), view.leads) {
                (true, _) => strings::SQUAD_NONE,
                (false, true) => strings::SQUAD_HELP,
                (false, false) => strings::SQUAD_NOT_PILOT,
            }),
            Page::Parts => {
                let place = self.place(view);
                let new = self.part(view).map(|new| {
                    let mut words = new.name.clone();
                    if new.refused.is_empty() {
                        words.extend(own(&match new.price {
                            price if price < 0 => {
                                format!(": The workshop pays you {} credits.", -price)
                            }
                            price => format!(": This part costs {price} credits."),
                        }));
                    } else {
                        words.extend(b": ");
                        words.extend(&new.refused);
                    }
                    words
                });
                let chances = self.part(view).filter(|new| new.rolls > 0).map(|new| {
                    let mut words = own(&match new.rolls {
                        1 => "Each of these parts changes 1 number by chance: ".to_string(),
                        rolls => format!("Each of these parts changes {rolls} numbers by chance: "),
                    });
                    words.extend(&new.chances);
                    words.push(b'.');
                    words
                });
                let changes = place
                    .filter(|place| !place.changes.is_empty())
                    .map(|place| {
                        let mut words = place.part.clone();
                        words.extend(own(strings::PART_CHANGES));
                        words.extend(&place.changes);
                        words.push(b'.');
                        words
                    });
                let old = match place.map(|place| (place.part.is_empty(), place.worth)) {
                    Some((false, Some(worth))) => own(&format!(
                        "The workshop pays {worth} credits when it takes the old part out."
                    )),
                    Some((false, None)) => own(strings::PART_NEEDED),
                    _ => Vec::new(),
                };
                // The vehicle can have such parts, but the player has to know it.
                let power = match self.part(view) {
                    Some(new) if new.refused.is_empty() => new.power.clone(),
                    _ => view.power.clone(),
                };
                let has = own(&format!("You have {} credits.", view.credits));
                let closed = match (view.commands, view.workshop) {
                    (false, _) => own(strings::PART_NO_COMMAND),
                    (true, false) => own(strings::PART_NO_WORKSHOP),
                    (true, true) => Vec::new(),
                };
                sentences(&[
                    changes.unwrap_or_else(Vec::new),
                    new.unwrap_or_else(Vec::new),
                    chances.unwrap_or_else(Vec::new),
                    power,
                    old,
                    has,
                    closed,
                ])
            }
        }
    }

    fn turn_to(&mut self, page: Page) {
        if self.page != page {
            *self = Self {
                page,
                anew: true,
                ..Self::default()
            };
        }
    }

    fn step(&mut self, back: bool, view: &VehicleView) {
        let count = match self.page {
            Page::Crew => view.companions.len(),
            Page::Squad => 0,
            Page::Parts => self.place(view).map_or(0, |place| place.choices.len()),
        };
        if count > 0 {
            let step = if back { count - 1 } else { 1 };
            self.choice = (self.choice % count + step) % count;
        }
    }
}

impl Screen for Vehicle {
    fn id(&self) -> ScreenId {
        ScreenId(NAME)
    }

    fn layout(&self) -> &str {
        "kjk:vehicle"
    }

    fn tabs(&self) -> Vec<&'static str> {
        TABS.to_vec()
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let tag = control.tag.as_str();
        let view = vm.vehicle.as_ref();
        if let Some(nth) = TABS.iter().position(|tab| *tab == tag) {
            return ControlState {
                selected: self.page == PAGES[nth],
                look: Look {
                    tab: true,
                    ..Look::default()
                },
                ..text(strings::VEHICLE_PAGES[nth])
            };
        }
        if let Some(nth) = ACTS.iter().position(|act| *act == tag) {
            let act = view.and_then(|view| self.act(view, nth));
            return act.map_or_else(hidden, |act| ControlState {
                disabled: act.does.is_none(),
                ..text(act.words)
            });
        }
        match (tag, view) {
            ("LBL_TITLE", Some(view)) => ControlState {
                text: Some(view.name.clone()),
                ..ControlState::default()
            },
            ("LBL_TITLE", None) => text(strings::VEHICLE),
            (ROWS, Some(view)) => ControlState {
                list: Some(self.list(view)),
                ..ControlState::default()
            },
            (ROWS, None) => ControlState {
                list: Some(ListView::default()),
                ..ControlState::default()
            },
            (ABOUT, Some(view)) => description(&self.about(view)),
            (ABOUT, None) => description(&strings::bytes(strings::VEHICLE_NONE)),
            (CHOICE, view) => {
                let choice = view.and_then(|view| self.choice(view));
                choice.unwrap_or_else(hidden)
            }
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if tag == "BTN_BACK" {
            out.push(Intent::Close);
        } else if let Some(nth) = TABS.iter().position(|tab| *tab == tag) {
            self.turn_to(PAGES[nth]);
        } else if let Some(view) = &vm.vehicle {
            let nth = ACTS.iter().position(|act| *act == tag);
            let does = nth.and_then(|nth| self.act(view, nth)?.does);
            if tag == CHOICE {
                self.step(false, view);
            } else if let Some(does) = does {
                out.push(Intent::Game(GameAction::Vehicle(does)));
            }
        }
    }

    fn arrow(&mut self, tag: &str, back: bool, vm: &ViewModel, _: &mut Vec<Intent>) {
        if let Some(view) = vm.vehicle.as_ref().filter(|_| tag == CHOICE) {
            self.step(back, view);
        }
    }

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, _: &mut Vec<Intent>) {
        self.select(list, index, vm);
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if list == ROWS && self.row != index {
            self.row = index;
            // Another place has other parts. A companion stays chosen.
            if self.page == Page::Parts {
                self.choice = 0;
            }
        }
    }

    fn lists_anew(&mut self) -> bool {
        std::mem::take(&mut self.anew)
    }

    fn first_focus(&self) -> Option<&str> {
        Some(ROWS)
    }

    fn shows_cursor(&self, list: &str) -> bool {
        list == ROWS
    }
}

/// What the story stage shows: a freighter that is docked at a station, with two companions and
/// a squad of two ships.
pub(super) fn stand_in(
    _: &mut dyn crate::catalogue::Source,
    vm: &mut ViewModel,
) -> Result<(), String> {
    use crate::vm::{SquadShipView, VehicleSeatView};
    let own = |words: &str| strings::bytes(words);
    let seats = [
        ("Pilot's seat", "Player", false),
        ("Copilot's seat", "Mission Vao", false),
        ("Top turret", "", true),
        ("Bottom turret", "", true),
        ("Engineer's seat", "", false),
    ];
    let seats = seats.iter().enumerate().map(|(nth, (name, who, crew))| {
        let is_pilot = nth == 0;
        VehicleSeatView {
            id: nth as u64,
            name: own(name),
            taken_by: own(who),
            crew: *crew,
            pilot: is_pilot,
            locked: false,
        }
    });
    let companion = |id: u32, name: &str, seat| VehicleCompanionView {
        id,
        name: own(name),
        seat,
    };
    let ship = |id: u32, hull, far_m, does: &str| SquadShipView {
        id,
        name: own("Courier"),
        hull,
        far_m,
        does: own(does),
    };
    let choice = |id: u64, name: &str, price, refused: &str| PartChoiceView {
        id,
        name: own(name),
        price,
        refused: own(refused),
        ..PartChoiceView::default()
    };
    let places = vec![
        PartPlaceView {
            id: 1,
            name: own("Top turret"),
            part: own("Twin laser turret"),
            condition: 80,
            worth: Some(1_600),
            changes: own("mass -8%, yaw rate +5%"),
            choices: vec![
                PartChoiceView {
                    rolls: 2,
                    chances: own("mass -10% to 0%, yaw rate 5% to 10%, sensor range 5% to 15%"),
                    ..choice(1, "Heavy laser turret", 5_400, "")
                },
                PartChoiceView {
                    power: own(
                        "The parts then use 26 units of power, and the reactor makes 24. With equal shares there is no power for the Tractor beam.",
                    ),
                    ..choice(2, "Light ion cannon", 400, "")
                },
                choice(3, "Tractor beam", 900, "The vehicle gets too heavy."),
            ],
        },
        PartPlaceView {
            id: 2,
            name: own("Reactor"),
            part: own("Large reactor"),
            condition: 100,
            worth: None,
            changes: Vec::new(),
            choices: vec![choice(4, "Small reactor", -1_000, "")],
        },
        PartPlaceView {
            id: 3,
            name: own("Missile launcher"),
            choices: vec![choice(5, "Missile launcher", 3_500, "")],
            ..PartPlaceView::default()
        },
    ];
    vm.vehicle = Some(VehicleView {
        name: own("Freighter"),
        seats: seats.collect(),
        companions: vec![
            companion(1, "Mission Vao", Some(1)),
            companion(2, "Zaalbar", None),
        ],
        squad: vec![
            ship(3, 100, 160, "Follows you"),
            ship(4, 62, 1_240, "Attacks the Raider"),
        ],
        leads: true,
        places,
        credits: 4_000,
        workshop: true,
        commands: true,
        power: Vec::new(),
    });
    Ok(())
}
