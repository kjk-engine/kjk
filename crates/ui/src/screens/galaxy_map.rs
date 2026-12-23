//! The galaxy map (`galaxymap`), which a script shows (`ShowGalaxyMap`) on
//! the planet the party is at: the planets the scripts made available on
//! their buttons (`planetary.2da`'s `guitag`), those not selectable greyed,
//! the rest hidden, over the galaxy (`galaxy.mdl`). Each button shows its
//! row's `icon` in place of the layout's picture, as KOTOR 2 does, so a
//! mod's planet looks as the mod's table says. A planet pressed is
//! chosen; the chosen one's name, description and turning model show, and
//! it is lit. Accept travels there (`GameAction::Travel`) when it is
//! selectable; Back closes the map. Every player sees the map; only the
//! host's Accept travels (I30 P6), a guest's is hidden.
//!
//! A mod can put a site of its star systems on the map (`MapSite`). The layout has
//! no button for it, so the map copies a planet's button to the place that the
//! mod names. The rest is the same as for a planet.
//!
//! A KOTOR 1 campaign keeps KOTOR 1's own layout: KOTOR 2's holds KOTOR 2's
//! planets (`skin::OWN`).

use fmt_odyssey::gui::{Control, Gui, Rect};

use crate::intent::{GameAction, Intent};
use crate::paint::ControlState;
use crate::screen::{Screen, ScreenId};
use crate::screens::tab::{disabled, hidden};
use crate::vm::{GalaxyView, MapSite, PlanetView, SceneView, ViewModel};

/// Where the map can go.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Goal {
    /// A row of `planetary.2da`.
    Planet(u8),
    /// The id of a site's record.
    Site(String),
}

impl Goal {
    fn of(planet: &PlanetView) -> Goal {
        match &planet.site {
            Some(site) => Goal::Site(site.id.clone()),
            None => Goal::Planet(planet.row),
        }
    }
}

pub struct GalaxyMap {
    /// What is chosen, if anything yet.
    chosen: Option<Goal>,
    /// The buttons that the map makes, by tag, each for a site.
    made: Vec<(String, MapSite)>,
    /// Where the focus starts: the planet the map opened on, when it may be
    /// chosen.
    focus: Option<String>,
}

const NAME: &str = "LBL_PLANETNAME";
const DESCRIPTION: &str = "LBL_DESC";
const MODEL: &str = "3D_PlanetModel";
/// The view behind the planets, which shows the galaxy.
const DISPLAY: &str = "3D_PlanetDisplay";
const GALAXY: &str = "galaxy";
const ACCEPT: &str = "BTN_ACCEPT";
const BACK: &str = "BTN_BACK";
/// The layout's planet buttons start so (`LBL_Planet_Taris`, `LBL_Live01`).
const PLANETS: [&str; 2] = ["LBL_Planet_", "LBL_Live"];

/// The control is a planet's button: a tag `planetary.2da` names, or one
/// of the layout's own planet tags.
fn is_planet(galaxy: &GalaxyView, tag: &str) -> bool {
    PLANETS.iter().any(|prefix| tag.starts_with(prefix))
        || galaxy
            .buttons
            .iter()
            .any(|button| button.eq_ignore_ascii_case(tag))
}

fn planet<'v>(galaxy: &'v GalaxyView, tag: &str) -> Option<&'v PlanetView> {
    galaxy
        .planets
        .iter()
        .find(|planet| planet.tag.eq_ignore_ascii_case(tag))
}

/// Where the party is, if the script knew it.
fn current(galaxy: &GalaxyView) -> Option<Goal> {
    galaxy.current.map(Goal::Planet)
}

/// A copy of the button `like` for the site `site`, with its middle where the site
/// is on the map `map`. All of the button stays on the map.
fn button(like: &Control, map: Rect, tag: &str, site: &MapSite, id: i32) -> Control {
    let (width, height) = (like.extent.width, like.extent.height);
    let place = |from: i32, long: i32, own: i32, at: f32| {
        let middle = from as f32 + long as f32 * at;
        let last = from + (long - own).max(0);
        ((middle - own as f32 / 2.0).round() as i32).clamp(from, last)
    };
    Control {
        id,
        tag: tag.into(),
        extent: Rect {
            left: place(map.left, map.width, width, site.at[0]),
            top: place(map.top, map.height, height, site.at[1]),
            width,
            height,
        },
        moveto: None,
        ..like.clone()
    }
}

impl GalaxyMap {
    pub fn new(vm: &ViewModel) -> Option<GalaxyMap> {
        let galaxy = vm.galaxy.as_ref()?;
        let focus = galaxy
            .planets
            .iter()
            .find(|planet| Some(Goal::of(planet)) == current(galaxy) && planet.selectable)
            .map(|planet| planet.tag.clone());
        Some(GalaxyMap {
            chosen: current(galaxy),
            made: (galaxy.planets.iter())
                .filter_map(|planet| Some((planet.tag.clone(), planet.site.clone()?)))
                .collect(),
            focus,
        })
    }

    fn chosen<'v>(&self, galaxy: &'v GalaxyView) -> Option<&'v PlanetView> {
        galaxy
            .planets
            .iter()
            .find(|planet| Some(Goal::of(planet)) == self.chosen)
    }

    /// The host may travel to the chosen planet (never the planet already occupied).
    fn travels(&self, galaxy: &GalaxyView) -> bool {
        galaxy.host
            && self.chosen != current(galaxy)
            && self.chosen(galaxy).is_some_and(|planet| planet.selectable)
    }
}

impl Screen for GalaxyMap {
    fn id(&self) -> ScreenId {
        ScreenId("galaxymap")
    }

    fn layout(&self) -> &str {
        "galaxymap"
    }

    /// Makes the buttons of the sites. They come right after the planet's button
    /// that they are copies of, so that they are drawn over the map too.
    fn shape(&self, gui: &mut Gui) {
        let Some(map) = gui.find(DISPLAY).map(|map| map.extent) else {
            return;
        };
        let like = (gui.controls.iter()).position(|control| control.tag.starts_with(PLANETS[0]));
        let Some(like) = like else {
            return;
        };
        let last = gui.controls.iter().map(|control| control.id).max();
        let first = last.unwrap_or(0) + 1;
        for (nth, (tag, site)) in self.made.iter().enumerate() {
            if gui.find(tag).is_some() {
                continue;
            }
            let made = button(&gui.controls[like], map, tag, site, first + nth as i32);
            gui.controls.insert(like + 1, made);
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let Some(galaxy) = vm.galaxy.as_ref() else {
            return ControlState::default();
        };
        let chosen = self.chosen(galaxy);
        let said = |words: Option<&Vec<u8>>| ControlState {
            text: Some(words.cloned().unwrap_or(Vec::new())),
            ..ControlState::default()
        };
        match control.tag.as_str() {
            NAME => said(chosen.map(|planet| &planet.name)),
            DESCRIPTION => said(chosen.map(|planet| &planet.description)),
            MODEL => match chosen.and_then(|planet| planet.model.clone()) {
                Some(model) => ControlState {
                    scene: Some(SceneView::Model(model)),
                    text: Some(Vec::new()),
                    ..ControlState::default()
                },
                None => hidden(),
            },
            ACCEPT if !galaxy.host => hidden(),
            ACCEPT if !self.travels(galaxy) => disabled(),
            tag if is_planet(galaxy, tag) => match planet(galaxy, tag) {
                Some(planet) => ControlState {
                    selected: Some(Goal::of(planet)) == self.chosen,
                    disabled: !planet.selectable,
                    fill: planet.icon.clone(),
                    ..ControlState::default()
                },
                None => hidden(),
            },
            DISPLAY => ControlState {
                scene: Some(SceneView::Model(GALAXY.into())),
                text: Some(Vec::new()),
                ..ControlState::default()
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        let Some(galaxy) = vm.galaxy.as_ref() else {
            return;
        };
        match tag {
            ACCEPT if self.travels(galaxy) => {
                if let Some(goal) = self.chosen.clone() {
                    out.push(Intent::Game(match goal {
                        Goal::Planet(row) => GameAction::Travel(row),
                        Goal::Site(id) => GameAction::TravelTo(id),
                    }));
                }
                out.push(Intent::Close);
            }
            BACK => out.push(Intent::Close),
            tag => {
                if let Some(planet) = planet(galaxy, tag).filter(|planet| planet.selectable) {
                    self.chosen = Some(Goal::of(planet));
                }
            }
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some(self.focus.as_deref().unwrap_or(BACK))
    }
}
