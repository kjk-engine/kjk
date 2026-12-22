//! The area's map as this player sees it (`docs/UI.md`, "The map"): the
//! HUD's minimap and the map page's view-models, from the area's map (its
//! ARE's, `asset_odyssey::map::AreaMap`) and the snapshot.

use asset_odyssey::map::AreaMap;
use sim::module::{ModuleData, ObjectKind};
use sim::{EntityState, Kind, Seat, Snapshot};
use ui::assets::GuiAssets;
use ui::draw::Textures;
use ui::vm::{FogView, MapNoteView, MapView, MinimapView};

/// The area's picture (`lbl_map<area>`), when the campaign's install has
/// it.
fn picture(assets: &mut GuiAssets, module: &ModuleData, sandbox: bool) -> Option<String> {
    let game = artwork_game(module, sandbox);
    let name = format!("lbl_map{}", module.area);
    let picture = if game == module.game {
        name
    } else {
        let owner = vfs::Game::from_key(game)?;
        // Quick starts and save reloads may bypass the destination picker.
        if owner == vfs::Game::Kotor1 && !assets.has_preview_source(owner) {
            let install = crate::installs::open(&crate::discover(), owner).ok()?;
            assets.set_preview_source(owner, install.base().ok()?.clone());
        }
        ui::assets::preview(owner, &name)
    };
    assets.texture(ui::skin::Source::Campaign, &picture)?;
    Some(picture)
}

/// Sandbox may play this map with the other campaign's rules.
fn artwork_game(module: &ModuleData, sandbox: bool) -> &str {
    if sandbox && let Some(destination) = ui::sandbox::destination_for_module(&module.name, None) {
        return destination.game.key();
    }
    &module.game
}

/// The share of a map picture's width its map takes: KOTOR 1's the left
/// 440 of their 512 columns (its map page's 440 wide), KOTOR 2's all.
fn used_width(game: &str) -> f32 {
    if game == "k1" { 440.0 / 512.0 } else { 1.0 }
}

/// Where `entity` stands on the map.
fn place(map: &AreaMap, entity: &EntityState) -> [f32; 2] {
    map.point([entity.position[0], entity.position[1]])
}

/// How far `body`'s arrow turns from pointing up: the way it looks.
fn spin(map: &AreaMap, body: &EntityState) -> f32 {
    let yaw = body.player.as_ref().map_or(0.0, |player| player.view[1]);
    map.arrow(yaw.to_radians())
}

/// What the party has explored of `module`'s map in `snapshot`, where the
/// module keeps that (`sim::fog`).
fn fog(module: &ModuleData, snapshot: &Snapshot) -> Option<FogView> {
    let cells = module.map?.cells.map(usize::from);
    let grid = sim::fog::of(&snapshot.explored, &module.name)
        .filter(|grid| grid.cells.map(usize::from) == cells);
    let [columns, rows] = cells;
    Some(FogView {
        cells,
        explored: (0..rows)
            .flat_map(|row| (0..columns).map(move |column| (column, row)))
            .map(|(column, row)| grid.is_some_and(|grid| grid.explored(column, row)))
            .collect(),
    })
}

/// Whether picture point `at` (fractions of the map's part) lies in a cell
/// the party explored; everywhere where no grid is kept.
fn seen(fog: Option<&FogView>, at: [f32; 2]) -> bool {
    let Some(fog) = fog else {
        return true;
    };
    let [columns, rows] = fog.cells;
    let cell = |at: f32, count: usize| {
        let cell = (at * count as f32).floor();
        (0.0..count as f32).contains(&cell).then_some(cell as usize)
    };
    match (cell(at[0], columns), cell(at[1], rows)) {
        (Some(column), Some(row)) => fog.explored.get(row * columns + column) == Some(&true),
        _ => false,
    }
}

/// The minimap, where the area has a map and the campaign's install its
/// picture: `body`'s place on the picture (fractions of the whole
/// texture), the arrow's turn for its view, and what the party explored.
pub(crate) fn minimap(
    assets: &mut GuiAssets,
    map: Option<&AreaMap>,
    module: &ModuleData,
    snapshot: &Snapshot,
    body: &EntityState,
    sandbox: bool,
) -> Option<MinimapView> {
    // A jammed map (TSL's `DisableMap`) hides the minimap.
    let map = map.filter(|_| !snapshot.screens.map_disabled)?;
    let [across, down] = place(map, body);
    let used = used_width(artwork_game(module, sandbox));
    Some(MinimapView {
        picture: picture(assets, module, sandbox)?,
        at: [across * used, down],
        spin: spin(map, body),
        used,
        fog: fog(module, snapshot),
    })
}

/// The map page for `seat`: the area's name, its picture where it has a
/// map, the seat's body with its arrow, the rest of the party, and the
/// notes the area's waypoints show (as placed, or as scripts pinned them)
/// where the party explored, as KOTOR shows them.
pub(crate) fn page(
    assets: &mut GuiAssets,
    map: Option<&AreaMap>,
    level: &sim::Level,
    snapshot: &Snapshot,
    seat: Seat,
    sandbox: bool,
) -> Option<MapView> {
    let module = level.module()?;
    let area = assets
        .template_name(&module.area, fmt_odyssey::ResType::ARE)
        .unwrap_or_else(|| module.area.as_bytes().to_vec());
    let transit = &snapshot.screens.transit;
    let (return_button, return_hidden) = (return_button(transit), return_hidden(transit));
    let (return_query, return_refused) = (transit.query, transit.refused);
    // A jammed map (TSL's `DisableMap`) shows static in place of the
    // picture [verify: whether KOTOR draws the markers over it].
    if snapshot.screens.map_disabled {
        let picture = assets
            .texture(ui::skin::Source::Campaign, STATIC)
            .map(|_| STATIC.to_string());
        return Some(MapView {
            area,
            picture,
            used: 1.0,
            return_button,
            return_hidden,
            return_query,
            return_refused,
            ..MapView::default()
        });
    }
    let Some(map) = map else {
        return Some(MapView {
            area,
            return_button,
            return_hidden,
            return_query,
            return_refused,
            ..MapView::default()
        });
    };
    let body = snapshot.body(seat);
    let instances = sim::Instances::in_snapshot(level, snapshot);
    let fog = fog(module, snapshot);
    let notes = snapshot
        .entities
        .iter()
        .filter(|entity| matches!(entity.kind, Kind::Object(ObjectKind::Waypoint, _)))
        .filter_map(|entity| {
            let note = entity.object?.map_note(instances.of_entity(entity)?)?;
            let at = place(map, entity);
            seen(fog.as_ref(), at).then_some(())?;
            Some(MapNoteView {
                at,
                text: fmt_odyssey::code_page_bytes(&note.text),
            })
        })
        .collect();
    Some(MapView {
        area,
        picture: picture(assets, module, sandbox),
        used: used_width(artwork_game(module, sandbox)),
        player: body.map(|body| (place(map, body), spin(map, body))),
        party: snapshot
            .entities
            .iter()
            .filter(|entity| {
                snapshot.in_party(entity) && body.is_none_or(|body| body.id != entity.id)
            })
            .map(|entity| place(map, entity))
            .collect(),
        notes,
        fog,
        return_button,
        return_hidden,
        return_query,
        return_refused,
    })
}

/// What the map page shows of a jammed map (TSL's skin's).
const STATIC: &str = "lbl_static";

/// The map page's return button's label, as `SetReturnStrref` (run by
/// `k_sup_guiopen` as the screen opened) left it, whether the return is
/// refused or not ("Transit Disabled" is a label too); none where none was
/// set.
fn return_button(transit: &sim::Transit) -> Option<u32> {
    (transit.label != 0).then_some(transit.label)
}

/// Whether a script turned the return button off: `SetReturnStrref` with
/// `bShow` false (its label set). Where no script set it, it shows greyed.
fn return_hidden(transit: &sim::Transit) -> bool {
    transit.label != 0 && !transit.show
}
