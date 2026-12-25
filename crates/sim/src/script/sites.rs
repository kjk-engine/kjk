//! The sites of the star systems on the galaxy map.
//!
//! The planets of the two games are rows of `planetary.2da`, and their scripts say
//! which of them the map offers. A mod can add a site to a planet of its own
//! (`space_api::records::SiteRecord`) and let the map offer it without a script.
//! The map shows such a site beside the planets of the table. When the host goes
//! there, the area of the site is loaded as `StartNewModule` loads one, or the
//! script of the site runs.

use sim_core::InternId;
use space_api::SiteDef;
use space_api::records::MapEntryRecord;

use super::state::global;
use super::{NewModule, Pending, State, Step, View};
use crate::notice::{Notice, Screen};

/// Whether the global variable `name` is true, or a number other than 0.
fn is_set(state: &State, name: &str) -> bool {
    global(&state.booleans, name).copied().unwrap_or(false)
        || global(&state.numbers, name).is_some_and(|number| *number != 0)
}

/// The sites that the map offers now. The area that the party is in is not among
/// them.
fn open<'v>(
    view: &'v View,
    state: &'v State,
) -> impl Iterator<Item = (&'v SiteDef, &'v MapEntryRecord)> {
    let here = &view.module.name;
    (view.universe.on_galaxy_map())
        .filter(move |(site, _)| !site.record.module.eq_ignore_ascii_case(here))
        .filter(|(_, entry)| {
            let needs = entry.needs_global.as_deref();
            needs.is_none_or(|name| is_set(state, name))
        })
}

/// The numbers of the sites that the map offers now.
pub(super) fn offered(view: &View, state: &State) -> Vec<InternId> {
    open(view, state).map(|(site, _)| site.id).collect()
}

/// Takes the party to the site that the host chose on the map. A site that the map
/// does not offer is left alone, and so is one that is chosen while the party
/// already leaves the area.
pub(super) fn travel(step: &mut Step) {
    for &(player, chosen) in step.view.trips {
        if step.out.new_module.is_some() {
            return;
        }
        let found = open(step.view, step.state).find(|(site, _)| site.id == chosen);
        let Some((site, entry)) = found else {
            continue;
        };
        // `GetSelectedPlanet` answers with a row of `planetary.2da`, and a site has
        // none.
        let script = entry.script.clone();
        let movies = entry.movies.clone();
        let (module, waypoint) = (&site.record.module, &site.record.waypoint);
        let to = NewModule {
            by: player,
            module: module.to_ascii_lowercase(),
            tag: waypoint.clone().unwrap_or_else(String::new),
        };
        step.state.galaxy.selected = None;
        if let Some(script) = script {
            let script = script.to_ascii_lowercase();
            step.state.pending.push_back(Pending::new(&script, player));
            continue;
        }
        for movie in &movies {
            let movie = Notice::Show(Screen::movie(movie));
            step.out.notices.push((None, movie));
        }
        step.out.new_module = Some(to);
    }
}
