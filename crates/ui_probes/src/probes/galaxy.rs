//! The galaxy map and the game's end over layouts holding KOTOR's tags, on
//! hand-written view-models.

use fmt_odyssey::gui::{Control, Rect};

use super::chargen::presses;
use super::clicks::hover;
use super::menus::{keys, root};
use super::paint::{Fake, button};
use super::vm_screens::{disabled, label, list, opened, words};
use super::{Check, check, expect};
use crate::input::{Key, UiInput};
use crate::intent::{GameAction, Intent, SessionIntent};
use crate::vm::{GalaxyView, MapSite, PlanetView, SceneView, ViewModel};

const TARIS: u8 = 1;
const DANTOOINE: u8 = 3;
const SLEHEYRON: u8 = 5;
/// A mod's planet buttons (Echoes of the Republic's): tags with no
/// `LBL_Planet_` start, one of a planet available, one not.
const MOD_SHOWN: &str = "gui_slehe_1";
const MOD_HIDDEN: &str = "lbl_imana";

fn layouts(assets: &mut Fake) {
    let mut controls: Vec<Control> = [
        "LBL_Planet_Taris",
        "LBL_Planet_Dantooine",
        "LBL_Planet_Korriban",
        MOD_SHOWN,
        MOD_HIDDEN,
        "BTN_ACCEPT",
        "BTN_BACK",
    ]
    .iter()
    .enumerate()
    .map(|(at, tag)| {
        let mut control = button(tag, [400, 10 + at as i32 * 30, 24, 24], b"");
        if *tag == MOD_SHOWN {
            // Mod planet button whose layout hilight names another planet's art
            // (Echoes of the Republic's `GUI_slehe_1` -> `gal_malachorv_2`).
            control.border = Some(fmt_odyssey::gui::Border {
                fill: "gal_malachorv_2".into(),
                ..fmt_odyssey::gui::Border::default()
            });
            control.hilight = Some(fmt_odyssey::gui::Border {
                fill: "gal_malachorv_2".into(),
                ..fmt_odyssey::gui::Border::default()
            });
        }
        control
    })
    .collect();
    controls.extend(
        [
            "LBL_PLANETNAME",
            "LBL_DESC",
            "3D_PlanetModel",
            "3D_PlanetDisplay",
        ]
        .iter()
        .enumerate()
        .map(|(at, tag)| label(tag, 200 + at as i32 * 20)),
    );
    assets.layouts.insert("galaxymap", root(640, 480, controls));
    assets
        .layouts
        .insert("credits", root(640, 480, vec![list("LB_CREDITS", 40)]));
}

fn planet(row: u8, tag: &str, name: &str, selectable: bool) -> PlanetView {
    PlanetView {
        row,
        site: None,
        tag: tag.into(),
        name: name.as_bytes().to_vec(),
        description: format!("{name}'s words").into_bytes(),
        model: Some(format!("planet_{row:02}")),
        icon: Some(format!("gal_{}_2", name.to_ascii_lowercase())),
        selectable,
    }
}

fn galaxy_vm(host: bool) -> ViewModel {
    ViewModel {
        galaxy: Some(GalaxyView {
            planets: vec![
                planet(TARIS, "LBL_Planet_Taris", "Taris", false),
                planet(DANTOOINE, "LBL_Planet_Dantooine", "Dantooine", true),
                planet(SLEHEYRON, "GUI_slehe_1", "Sleheyron", true),
            ],
            buttons: [
                "LBL_Planet_Taris",
                "LBL_Planet_Dantooine",
                "LBL_Planet_Korriban",
                "GUI_slehe_1",
                "lbl_imana",
            ]
            .map(String::from)
            .to_vec(),
            current: Some(DANTOOINE),
            host,
        }),
        ..ViewModel::default()
    }
}

fn travels(intents: &[Intent]) -> Vec<u8> {
    intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::Game(GameAction::Travel(planet)) => Some(*planet),
            _ => None,
        })
        .collect()
}

/// The host's map: Korriban (not available) hidden, Taris greyed and not
/// chosen when pressed, Dantooine (the current planet) chosen with its name,
/// words and model; Accept travels there and closes. A guest's has no
/// Accept. Each button shows its row's icon, and a mod's button tag that
/// `planetary.2da` names is hidden or shown as the planet is.
fn galaxy_map() -> Check {
    let mut assets = Fake::new();
    layouts(&mut assets);
    let vm = galaxy_vm(true);
    let mut map = opened("galaxymap", &mut assets, &vm);
    let shown = (
        map.hidden("LBL_Planet_Korriban", &vm),
        disabled(&map, &vm, "LBL_Planet_Taris"),
        map.state_of("LBL_Planet_Dantooine", &vm)
            .is_some_and(|state| state.selected),
        map.focused().map(str::to_string),
        map.state_of("3D_PlanetDisplay", &vm)
            .and_then(|state| state.scene),
    );
    let modded = (
        map.hidden(MOD_HIDDEN, &vm),
        map.state_of(MOD_SHOWN, &vm).and_then(|state| state.fill),
        map.state_of("LBL_Planet_Dantooine", &vm)
            .and_then(|state| state.fill),
    );
    // The pointer over the mod's planet button, whose layout names another
    // planet's art (Echoes of the Republic's `GUI_slehe_1` names
    // `gal_malachorv_2`). The hovered button is drawn as focused, with the
    // planet's own icon in place of the layout's art.
    let mut pointed = opened("galaxymap", &mut assets, &vm);
    let frame = pointed.step(&mut assets, &vm, &hover(412.0, 112.0));
    let drawn: Vec<String> = (frame.layers.iter())
        .flat_map(|layer| &layer.quads)
        .filter_map(|quad| assets.named(quad.texture))
        .collect();
    let hovered = (
        pointed.hovered().map(str::to_string),
        drawn.iter().any(|name| name == "gal_sleheyron_2"),
        drawn.iter().any(|name| name == "gal_malachorv_2"),
    );
    presses(&mut map, &mut assets, &vm, &["LBL_Planet_Taris"]);
    let chosen = (
        words(&map, &vm, "LBL_PLANETNAME"),
        words(&map, &vm, "LBL_DESC"),
        map.state_of("3D_PlanetModel", &vm)
            .and_then(|state| state.scene),
    );
    let current_disabled = disabled(&map, &vm, "BTN_ACCEPT");
    let blocked_current = presses(&mut map, &mut assets, &vm, &["BTN_ACCEPT"]);
    let still_open = map.is_open();
    presses(&mut map, &mut assets, &vm, &[MOD_SHOWN]);
    let accepted = presses(&mut map, &mut assets, &vm, &["BTN_ACCEPT"]);
    let closed = !map.is_open();
    let guest = galaxy_vm(false);
    let mut theirs = opened("galaxymap", &mut assets, &guest);
    let no_accept = theirs.hidden("BTN_ACCEPT", &guest);
    let back = presses(&mut theirs, &mut assets, &guest, &["BTN_BACK"]);
    check("galaxy_map", {
        expect(
            &format!(
                "Korriban hidden, Taris greyed, Dantooine chosen and focused, the galaxy behind: {shown:?}"
            ),
            shown
                == (
                    true,
                    true,
                    true,
                    Some("LBL_Planet_Dantooine".into()),
                    Some(SceneView::Model("galaxy".into())),
                ),
        )
        .and_then(|()| {
            expect(
                &format!("the mod's Manaan hidden, each button's icon shown: {modded:?}"),
                modded
                    == (
                        true,
                        Some("gal_sleheyron_2".into()),
                        Some("gal_dantooine_2".into()),
                    ),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "the pointer on the mod's planet draws its icon, never the layout's art \
                     (hovered, icon drawn, layout art drawn): {hovered:?}"
                ),
                hovered == (Some(MOD_SHOWN.into()), true, false),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Dantooine's name, words and model: {chosen:?}"),
                chosen
                    == (
                        "Dantooine".into(),
                        "Dantooine's words".into(),
                        Some(SceneView::Model("planet_03".into())),
                    ),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "Accept disabled on current Dantooine ({current_disabled}, {still_open}, {blocked_current:?}); \
                     Sleheyron Accept travels and closes: {accepted:?}"
                ),
                current_disabled
                    && still_open
                    && travels(&blocked_current).is_empty()
                    && travels(&accepted) == [SLEHEYRON]
                    && closed,
            )
        })
        .and_then(|()| {
            expect(
                &format!("a guest's map has no Accept, its Back closes: {back:?}"),
                no_accept && travels(&back).is_empty() && !theirs.is_open(),
            )
        })
        .map(|()| "planets shown, chosen, travelled to by the host".into())
    })
}

/// A site that a mod puts on the map, on a layout that has no button for it. It
/// gets a button of the size of a planet's, with its middle where the mod says.
/// One in the corner stays on the map as a whole. The host chooses it and goes
/// there; the planets beside it work as before.
fn mods_site() -> Check {
    const HARBOUR: &str = "LBL_Planet_a.b:site/harbour";
    const CORNER: &str = "LBL_Planet_a.b:site/corner";
    let mut assets = Fake::new();
    layouts(&mut assets);
    let site = |tag: &str, id: &str, at: [f32; 2]| PlanetView {
        site: Some(MapSite { id: id.into(), at }),
        ..planet(0, tag, "Verge", true)
    };
    let mut vm = galaxy_vm(true);
    if let Some(galaxy) = vm.galaxy.as_mut() {
        galaxy.planets.extend([
            site(HARBOUR, "a.b:site/harbour", [0.25, 0.5]),
            site(CORNER, "a.b:site/corner", [1.0, 1.0]),
        ]);
    }
    let mut map = opened("galaxymap", &mut assets, &vm);
    let place = |tag: &str| Some((map.extent_of(tag)?, map.extent_of("3D_PlanetDisplay")?));
    let (harbour, corner) = (place(HARBOUR), place(CORNER));
    let right = |found: Option<(Rect, Rect)>, at: [f32; 2]| {
        found.is_some_and(|(button, whole)| {
            let left = whole.left as f32 + whole.width as f32 * at[0] - 12.0;
            let left = left.min((whole.left + whole.width - 24) as f32);
            (button.left as f32 - left).abs() <= 1.0 && button.width == 24
        })
    };
    let placed = right(harbour, [0.25, 0.5]) && right(corner, [1.0, 1.0]);
    presses(&mut map, &mut assets, &vm, &[HARBOUR]);
    let chosen = (
        words(&map, &vm, "LBL_PLANETNAME"),
        words(&map, &vm, "LBL_DESC"),
        map.state_of(HARBOUR, &vm)
            .is_some_and(|state| state.selected),
        map.state_of("LBL_Planet_Dantooine", &vm)
            .is_some_and(|state| state.selected),
    );
    let accepted = presses(&mut map, &mut assets, &vm, &["BTN_ACCEPT"]);
    let to_site = Intent::Game(GameAction::TravelTo("a.b:site/harbour".into()));
    check(
        "galaxy_map_site_of_a_mod",
        expect(
            &format!("the buttons are in their places: {harbour:?}, {corner:?}"),
            placed,
        )
        .and_then(|()| {
            expect(
                &format!("the site's name and words, lit in place of Dantooine: {chosen:?}"),
                chosen == ("Verge".into(), "Verge's words".into(), true, false),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Accept goes to the site and closes the map: {accepted:?}"),
                accepted.contains(&to_site) && travels(&accepted).is_empty() && !map.is_open(),
            )
        })
        .map(|()| "a site has a button of its own and the host goes there".into()),
    )
}

/// The credits rise; the main menu once the last has gone, asked once;
/// Back asks it at once.
fn credits() -> Check {
    let mut assets = Fake::new();
    layouts(&mut assets);
    let vm = ViewModel {
        credits: vec![b"- BIOWARE -".to_vec(), b"Producer\nNAME".to_vec()],
        ..ViewModel::default()
    };
    let to_menu = |intents: &[Intent]| {
        intents
            .iter()
            .filter(|intent| **intent == Intent::Session(SessionIntent::ToMenu))
            .count()
    };
    let second = UiInput {
        dt: 1.0,
        ..keys(&[])
    };
    let mut end = opened("credits", &mut assets, &vm);
    let at_first = to_menu(&end.step(&mut assets, &vm, &second).intents);
    let mut later = 0;
    for _ in 0..60 {
        later += to_menu(&end.step(&mut assets, &vm, &second).intents);
    }
    let risen = end
        .state_of("LB_CREDITS", &vm)
        .and_then(|state| state.list)
        .map(|list| (list.roll.is_some(), list.rows.len()));
    let mut skipped = opened("credits", &mut assets, &vm);
    let back = to_menu(&skipped.step(&mut assets, &vm, &keys(&[Key::Back])).intents);
    check(
        "credits",
        expect(
            &format!(
                "rows {risen:?}; the menu asked at first {at_first}, after a minute {later}, on Back {back}"
            ),
            risen == Some((true, 2)) && at_first == 0 && later == 1 && back == 1,
        )
        .map(|()| "the credits roll, then the main menu".into()),
    )
}

pub(super) fn all() -> Vec<Check> {
    vec![galaxy_map(), mods_site(), credits()]
}
