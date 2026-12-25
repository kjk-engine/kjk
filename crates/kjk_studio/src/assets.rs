//! Asset browser panel, thumbnail renderer, and placement actions.

#![allow(clippy::too_many_arguments)]
use bevy::prelude::*;
use bevy_egui::egui;
use fmt_odyssey::ResType;
use kjk_game::scene::FlyCamera;
use studio_core::{CollisionBox, Edit, Kind, Prop, Target};

use crate::details::place_at;
use crate::state::{self, EditorState};
use crate::thumbs::{self, AssetKind};
use crate::ui::{Asset, LIGHT_SHAPES, SHAPES, THUMBNAIL_BUDGET_MS, TILE, Tab, UiState};

/// Up to a frame's budget of the thumbnails the picker asked for, from the
/// store or drawn.
pub(crate) fn make_thumbnails(mut state: ResMut<EditorState>, mut ui: ResMut<UiState>) {
    let started = std::time::Instant::now();
    let state = &mut *state;
    let ui = &mut *ui;
    while started.elapsed().as_secs_f64() * 1000.0 < THUMBNAIL_BUDGET_MS {
        let Some((kind, name)) = ui.thumbnails.next_wanted() else {
            break;
        };
        let picture = thumbnail(state, ui.store.as_ref(), kind, &name);
        ui.thumbnails.made.insert((kind, name), picture);
    }
}

/// One asset's thumbnail: the store's, else drawn and kept there.
fn thumbnail(
    state: &mut EditorState,
    store: Option<&store::Store>,
    kind: AssetKind,
    name: &str,
) -> Option<thumbs::Picture> {
    let resolver = &state.setup.resolver;
    let source = match kind {
        AssetKind::Placeable => resolver.read(name, fmt_odyssey::ResType::UTP)?,
        AssetKind::Creature => resolver.read(name, fmt_odyssey::ResType::UTC)?,
        AssetKind::Door => resolver.read(name, fmt_odyssey::ResType::UTD)?,
        AssetKind::Prop => {
            let stack = state.setup.ja.as_ref()?;
            let path = fmt_ja::game_path(name);
            let base = stack.base();
            let found = base.get(path.as_str())?;
            stack.read(&path, found.source).ok()?
        }
        AssetKind::KotorProp | AssetKind::Room => resolver.read(name, fmt_odyssey::ResType::MDL)?,
        AssetKind::Lamp => {
            let (model, _) = crate::lamps::LampAsset::of_key(name);
            resolver.read(&model, fmt_odyssey::ResType::MDL)?
        }
    };
    let key = thumbs::key(state.setup.game.key(), kind, name, &source);
    if let Some(bytes) = store.and_then(|store| store.get(thumbs::STORE_KIND, &key))
        && bytes.len() == thumbs::SIDE * thumbs::SIDE * 4
    {
        return Some(bytes);
    }
    let picture = match kind {
        AssetKind::Placeable => {
            let model = thumbs::placeable_model(resolver, name)?;
            let ir = kjk_game::viewer::model(resolver, &model).ok()??;
            thumbs::of_models(resolver, &[kjk_game::viewer::Placed::at(ir, [0.0; 3])])
        }
        AssetKind::Door => {
            let model = thumbs::door_model(resolver, name)?;
            let ir = kjk_game::viewer::model(resolver, &model).ok()??;
            thumbs::of_models(resolver, &[kjk_game::viewer::Placed::at(ir, [0.0; 3])])
        }
        AssetKind::Creature => {
            let look =
                asset_odyssey::creature::resolve(&kjk_game::viewer::ResolverSource(resolver), name)
                    .ok()?;
            let mut models = Vec::new();
            if let Ok(Some(body)) = kjk_game::viewer::model(resolver, &look.body) {
                models.push(kjk_game::viewer::Placed::at(body, [0.0; 3]));
            }
            if models.is_empty() {
                return None;
            }
            thumbs::of_models(resolver, &models)
        }
        AssetKind::Prop => {
            // Finding 53: reuse already-loaded scene props or render from a
            // temporary model so browsing thumbnails never grows RAM unboundedly.
            if let Some(Ok(model)) = state.prop_models.get(name) {
                thumbs::of_prop(model)
            } else {
                let files = kjk_game::viewer_ja::Files::base(state.setup.ja.as_ref()?);
                let model = kjk_game::project_props::read(&files, name).ok()?;
                thumbs::of_prop(&model)
            }
        }
        // As it is placed: at rest, as one node (`project_props::kotor_model`).
        AssetKind::KotorProp => {
            let key = format!("kotor:{name}");
            if let Some(Ok(model)) = state.prop_models.get(&key) {
                thumbs::of_prop(model)
            } else {
                let model = kjk_game::project_props::kotor_model(resolver, name).ok()?;
                thumbs::of_prop(&model)
            }
        }
        AssetKind::Room => {
            let ir = kjk_game::viewer::model(resolver, name).ok()??;
            thumbs::of_room(resolver, &kjk_game::viewer::Placed::at(ir, [0.0; 3]))
        }
        AssetKind::Lamp => {
            let (model, mesh) = crate::lamps::LampAsset::of_key(name);
            let lamp = studio_core::area::new_lamp("", &model, &mesh, [0.0; 3]);
            let ir = kjk_game::lamps::model(resolver, &lamp).ok()?;
            thumbs::of_models(resolver, &[kjk_game::viewer::Placed::at(ir, [0.0; 3])])
        }
    }?;
    if let Some(store) = store {
        let _ = store.put(thumbs::STORE_KIND, &key, &picture);
    }
    Some(picture)
}

/// Places `asset` at `at`.
pub(crate) fn place(state: &mut EditorState, asset: &Asset, at: [f32; 3], snapping: bool) {
    match asset {
        Asset::Template(AssetKind::Room, model) => {
            if let Err(why) = state::add_room(state, model, at) {
                state.say(why);
            } else if snapping && let Some(Target::Room(added)) = state.editor.selected {
                state::snap_to_seam(state, added, true);
            }
        }
        Asset::Template(
            kind @ (AssetKind::Placeable | AssetKind::Creature | AssetKind::Door),
            name,
        ) => {
            let kind = match kind {
                AssetKind::Placeable => Kind::Placeable,
                AssetKind::Door => Kind::Door,
                _ => Kind::Creature,
            };
            if let Err(why) = state::add_object(state, kind, name, at) {
                state.say(why);
            }
        }
        Asset::Object(kind, name) => {
            if let Err(why) = state::add_object(state, *kind, name, at) {
                state.say(why);
            }
        }
        Asset::Template(AssetKind::Prop, model) => {
            let name = state
                .editor
                .project
                .fresh_entry_name(studio_core::EntryKind::Prop, "prop");
            state.apply(Edit::AddProp(Prop {
                name,
                source: studio_core::Source::Ja,
                model: model.clone(),
                position: at,
                yaw: 0.0,
                scale: 1.0,
                solid: true,
                bounds: None,
            }));
        }
        Asset::Template(AssetKind::KotorProp, model) => {
            if let Err(why) = state::add_kotor_prop(state, model, at, 1.0) {
                state.say(why);
            }
        }
        Asset::Panel => state.pending_match = Some(state::PanelMatch::New(at)),
        Asset::Light(shape) => {
            if let Some(light) = state::light_shape(shape, at) {
                state.apply(Edit::AddLight(light));
            }
        }
        Asset::Effect(path) => {
            if let Err(why) = state::add_effect(state, path, at) {
                state.say(why);
            }
        }
        Asset::Template(AssetKind::Lamp, key) => {
            let (model, mesh) = crate::lamps::LampAsset::of_key(key);
            let lamp = studio_core::area::new_lamp("", &model, &mesh, at);
            if let Err(why) = state::add_lamp(state, lamp) {
                state.say(why);
            }
        }
        Asset::Shape(at_shape) => {
            let (stem, size, role) = SHAPES[*at_shape];
            let name = state.editor.project.fresh_entry_name(
                studio_core::EntryKind::Box,
                &stem.to_ascii_lowercase().replace(' ', "-"),
            );
            state.apply(Edit::AddBox(CollisionBox {
                name,
                centre: [at[0], at[1], at[2] + size[2] * 0.5],
                size,
                yaw: 0.0,
                role,
            }));
        }
    }
}

pub(crate) fn assets(
    root: &mut egui::Ui,
    state: &mut EditorState,
    ui_state: &mut UiState,
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    let ctx = root.ctx().clone();
    let ctx = &ctx;
    egui::Panel::bottom("assets")
        .resizable(true)
        .default_size(TILE + 90.0)
        .show(root, |ui| {
            // The panel's width before anything is laid out in it: a row
            // wider than the panel would widen what is left of it.
            let width = ui.available_width();
            let new_map = state.editor.project.map.is_some();
            if !new_map && ui_state.tab == Tab::Rooms {
                ui_state.tab = Tab::Placeables;
            }
            ui.horizontal_wrapped(|ui| {
                // Only a new map places rooms.
                let rooms = new_map.then_some((Tab::Rooms, "Rooms"));
                for (tab, label) in rooms.into_iter().chain([
                    (Tab::Placeables, "Placeables"),
                    (Tab::Creatures, "Creatures"),
                    (Tab::Doors, "Doors"),
                    (Tab::Props, "Jedi Academy props"),
                    (Tab::KotorProps, "KOTOR props"),
                    (Tab::Shapes, "Collision shapes"),
                    (Tab::Waypoints, "Waypoints"),
                    (Tab::Triggers, "Triggers"),
                    (Tab::Sounds, "Sounds"),
                    (Tab::Stores, "Stores"),
                    (Tab::Encounters, "Encounters"),
                    (Tab::Lights, "Lights"),
                    (Tab::Lamps, "Lamps"),
                    (Tab::Effects, "Jedi Academy effects"),
                ]) {
                    if ui.selectable_value(&mut ui_state.tab, tab, label).changed() {
                        ui_state.thumbnails.forget_wanted();
                    }
                }
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(&mut ui_state.asset_search)
                        .hint_text("Search assets")
                        .desired_width(220.0),
                );
                ui.checkbox(&mut ui_state.assets_elsewhere, "Other levels")
                    .on_hover_text(
                        "Include templates from other game levels. Placing one copies it and its \
                         referenced items, conversations, and scripts into this project.",
                    );
                ui.weak("Drag or double-click to place.")
                    .on_hover_text("A double-click places the asset in the middle of the view.");
                if ui_state.tab == Tab::Lamps
                    && let Some((looked, of)) = state.lamp_library.progress()
                {
                    ui.label(format!("Scanning models for lamps: {looked} / {of}"));
                }
            });
            let search = ui_state.asset_search.to_ascii_lowercase();
            // The lamps are found a few models a frame while their tab shows.
            if ui_state.tab == Tab::Lamps {
                let rooms = state.setup.rooms.iter().map(|room| room.model.clone());
                state.lamp_library.start(&state.setup.resolver, rooms);
                state
                    .lamp_library
                    .step(&state.setup.resolver, state.setup.game.key());
                if state.lamp_library.progress().is_some() {
                    ctx.request_repaint();
                }
            }
            // The items are made again only for another tab, another search
            // or more lamps found.
            let key = (
                ui_state.tab,
                search.clone(),
                state.lamp_library.found.len() * 2 + usize::from(ui_state.assets_elsewhere),
            );
            let kept = match &ui_state.asset_items {
                Some((had, items)) if *had == key => Some(items.clone()),
                _ => None,
            };
            let items = match kept {
                Some(items) => items,
                None => {
                    let items: Vec<(Asset, String)> = match ui_state.tab {
                        Tab::Placeables => state
                            .setup
                            .placeables
                            .iter()
                            .map(|name| {
                                (
                                    Asset::Template(AssetKind::Placeable, name.clone()),
                                    name.clone(),
                                )
                            })
                            .collect(),
                        Tab::Creatures => state
                            .setup
                            .creatures
                            .iter()
                            .map(|name| {
                                (
                                    Asset::Template(AssetKind::Creature, name.clone()),
                                    name.clone(),
                                )
                            })
                            .collect(),
                        Tab::Doors => state
                            .setup
                            .doors
                            .iter()
                            .map(|name| {
                                (Asset::Template(AssetKind::Door, name.clone()), name.clone())
                            })
                            .collect(),
                        Tab::Props => state
                            .setup
                            .models
                            .iter()
                            .map(|path| {
                                let shown = path
                                    .strip_prefix("models/map_objects/")
                                    .unwrap_or(path)
                                    .trim_end_matches(".md3")
                                    .to_string();
                                (Asset::Template(AssetKind::Prop, path.clone()), shown)
                            })
                            .collect(),
                        // A panel first, then the game's own models.
                        Tab::KotorProps => std::iter::once((Asset::Panel, "Panel".to_string()))
                            .chain(state::kotor_models(state).iter().map(|model| {
                                (
                                    Asset::Template(AssetKind::KotorProp, model.clone()),
                                    model.clone(),
                                )
                            }))
                            .collect(),
                        Tab::Waypoints
                        | Tab::Triggers
                        | Tab::Sounds
                        | Tab::Stores
                        | Tab::Encounters => {
                            let kind = match ui_state.tab {
                                Tab::Waypoints => Kind::Waypoint,
                                Tab::Triggers => Kind::Trigger,
                                Tab::Sounds => Kind::Sound,
                                Tab::Encounters => Kind::Encounter,
                                _ => Kind::Store,
                            };
                            state
                                .setup
                                .templates_of(kind)
                                .iter()
                                .map(|name| (Asset::Object(kind, name.clone()), name.clone()))
                                .collect()
                        }
                        Tab::Rooms => state
                            .setup
                            .rooms
                            .iter()
                            .map(|room| {
                                // A room cut from a Jedi Academy level shows
                                // its level and its name.
                                // A room cut in another project also
                                // shows that project.
                                let shown = room.ja.as_ref().map_or_else(
                                    || room.model.clone(),
                                    |ja| {
                                        let from = (room.ja_from.as_ref())
                                            .and_then(|folder| folder.file_name())
                                            .map_or(String::new(), |name| {
                                                format!(", project {}", name.to_string_lossy())
                                            });
                                        format!(
                                            "{} {} (Jedi Academy{from})",
                                            level_data::cut::file_stem(&ja.level),
                                            ja.room
                                        )
                                    },
                                );
                                (Asset::Template(AssetKind::Room, room.model.clone()), shown)
                            })
                            .collect(),
                        Tab::Lamps => (state.lamp_library.found.iter())
                            .map(|lamp| {
                                (Asset::Template(AssetKind::Lamp, lamp.key()), lamp.label())
                            })
                            .collect(),
                        Tab::Effects => state
                            .setup
                            .effects
                            .iter()
                            .map(|path| {
                                let shown = studio_core::area::effect_path(path);
                                (Asset::Effect(path.clone()), shown)
                            })
                            .collect(),
                        Tab::Lights => LIGHT_SHAPES
                            .iter()
                            .map(|(shape, label)| (Asset::Light(shape), label.to_string()))
                            .collect(),
                        Tab::Shapes => SHAPES
                            .iter()
                            .enumerate()
                            .map(|(at, (name, size, _))| {
                                (
                                    Asset::Shape(at),
                                    format!("{name} {}x{}x{} m", size[0], size[1], size[2]),
                                )
                            })
                            .collect(),
                    };
                    // The templates of the game's other levels, each with
                    // its level.
                    let mut items = items;
                    let others = match ui_state.tab {
                        Tab::Placeables => Some((Kind::Placeable, ResType::UTP)),
                        Tab::Creatures => Some((Kind::Creature, ResType::UTC)),
                        Tab::Doors => Some((Kind::Door, ResType::UTD)),
                        Tab::Waypoints => Some((Kind::Waypoint, ResType::UTW)),
                        Tab::Triggers => Some((Kind::Trigger, ResType::UTT)),
                        Tab::Sounds => Some((Kind::Sound, ResType::UTS)),
                        Tab::Stores => Some((Kind::Store, ResType::UTM)),
                        Tab::Encounters => Some((Kind::Encounter, ResType::UTE)),
                        _ => None,
                    };
                    if let (true, Some((kind, restype))) = (ui_state.assets_elsewhere, others) {
                        items.extend(state.elsewhere().names(restype).map(|(name, level)| {
                            (
                                Asset::Object(kind, name.to_string()),
                                format!("{name} ({level})"),
                            )
                        }));
                    }
                    let items: Vec<(Asset, String)> = items
                        .into_iter()
                        .filter(|(_, label)| {
                            search.is_empty() || label.to_ascii_lowercase().contains(&search)
                        })
                        .collect();
                    let items = std::sync::Arc::new(items);
                    ui_state.asset_items = Some((key, items.clone()));
                    items
                }
            };
            // A tile takes its width, its frame's margins and the space
            // after it.
            let stride = TILE
                + egui::Frame::group(ui.style()).total_margin().sum().x
                + ui.spacing().item_spacing.x;
            let per_row = ((width / stride).floor() as usize).max(1);
            let rows = items.len().div_ceil(per_row);
            let mut placed: Option<Asset> = None;
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(
                ui,
                TILE + 26.0,
                rows,
                |ui, range| {
                    for row in range {
                        ui.horizontal(|ui| {
                            for (asset, label) in items.iter().skip(row * per_row).take(per_row) {
                                let picked = ui_state.picked.as_ref() == Some(asset);
                                let tag = asset_tag(state, asset);
                                let response = tile(ui, ctx, ui_state, asset, label, picked, tag);
                                if response.drag_started() {
                                    ui_state.picked = Some(asset.clone());
                                    egui::DragAndDrop::set_payload(ctx, asset.clone());
                                }
                                if response.dragged() {
                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                }
                                if response.clicked() {
                                    ui_state.picked = Some(asset.clone());
                                }
                                if response.double_clicked() {
                                    placed = Some(asset.clone());
                                }
                                if let Asset::Object(Kind::Sound, name) = asset {
                                    response.context_menu(|ui| {
                                        let key = state::listen_key(name);
                                        if state.listening.is(&key) {
                                            if ui.button("Stop").clicked() {
                                                state.listening.stop();
                                                ui.close();
                                            }
                                        } else if ui.button("Preview sound").clicked() {
                                            if let Err(why) = state::listen_template(state, name) {
                                                state.say(why);
                                            }
                                            ui.close();
                                        }
                                    });
                                }
                            }
                        });
                    }
                },
            );
            if let Some(asset) = placed {
                ui_state.picked = Some(asset.clone());
                let at = place_at(state, cameras, None);
                place(state, &asset, at, ui_state.snapping);
            }
        });
}

/// The tag of an asset that another mod brings (`state::mod_tag`): a
/// template or a room's model the game reads from an override folder or
/// from a module's mod file.
fn asset_tag(state: &EditorState, asset: &Asset) -> Option<&'static str> {
    let (name, restype) = match asset {
        Asset::Template(AssetKind::Placeable, name) => (name, ResType::UTP),
        Asset::Template(AssetKind::Creature, name) => (name, ResType::UTC),
        Asset::Template(AssetKind::Door, name) => (name, ResType::UTD),
        Asset::Template(AssetKind::Room, name) => (name, ResType::MDL),
        Asset::Object(kind, name) => (name, state::kind_restype(*kind)),
        _ => return None,
    };
    state::mod_tag(state, name, restype)
}

/// One asset's tile: its thumbnail (or its kind while it is drawn) and its
/// name. `tag` says that another mod brings the asset (`asset_tag`).
fn tile(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    ui_state: &mut UiState,
    asset: &Asset,
    label: &str,
    picked: bool,
    tag: Option<&'static str>,
) -> egui::Response {
    let frame = egui::Frame::group(ui.style()).fill(if picked {
        ui.visuals().selection.bg_fill
    } else {
        ui.visuals().faint_bg_color
    });
    let shown = frame.show(ui, |ui| {
        ui.set_width(TILE);
        ui.vertical_centered(|ui| {
            let size = egui::vec2(TILE - 8.0, TILE - 8.0);
            match asset {
                Asset::Template(kind, name) => {
                    let key = (*kind, name.clone());
                    if !ui_state.textures.contains_key(&key)
                        && let Some(Some(picture)) = ui_state.thumbnails.get(*kind, name)
                    {
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [thumbs::SIDE, thumbs::SIDE],
                            picture,
                        );
                        let texture = ctx.load_texture(
                            format!("thumbnail {kind:?} {name}"),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        ui_state.textures.insert(key.clone(), texture);
                    }
                    match ui_state.textures.get(&key) {
                        Some(texture) => {
                            ui.add(
                                egui::Image::new((texture.id(), size)).sense(egui::Sense::hover()),
                            );
                        }
                        None => {
                            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                            ui.painter()
                                .rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
                            let what = match ui_state.thumbnails.made.get(&key) {
                                Some(None) => "No preview",
                                _ => "Loading…",
                            };
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                what,
                                egui::FontId::proportional(11.0),
                                ui.visuals().weak_text_color(),
                            );
                        }
                    }
                }
                Asset::Object(kind, name) => {
                    // The object's marker, as the view shows it.
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let icon = match kind {
                        Kind::Sound => crate::markers::Icon::Sound,
                        Kind::Waypoint if studio_core::git::is_post(name) => {
                            crate::markers::Icon::Post
                        }
                        Kind::Waypoint => crate::markers::Icon::Waypoint,
                        Kind::Trigger | Kind::Encounter => crate::markers::Icon::Alert,
                        Kind::Placeable => crate::markers::Icon::Square,
                        _ => crate::markers::Icon::Dot,
                    };
                    let [r, g, b, _] = state::kind_colour(*kind).1;
                    let icons = ui_state
                        .icons
                        .get_or_insert_with(|| crate::markers::Icons::new(ctx));
                    let shown = egui::Rect::from_center_size(rect.center(), rect.size() * 0.5);
                    icons.paint(ui.painter(), icon, shown, egui::Color32::from_rgb(r, g, b));
                }
                Asset::Effect(_) => {
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let icons = ui_state
                        .icons
                        .get_or_insert_with(|| crate::markers::Icons::new(ctx));
                    let shown = egui::Rect::from_center_size(rect.center(), rect.size() * 0.5);
                    let [r, g, b, _] = state::EFFECT_MARKER.1;
                    icons.paint(
                        ui.painter(),
                        crate::markers::Icon::Flame,
                        shown,
                        egui::Color32::from_rgb(r, g, b),
                    );
                }
                Asset::Light(_) => {
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let icons = ui_state
                        .icons
                        .get_or_insert_with(|| crate::markers::Icons::new(ctx));
                    let shown = egui::Rect::from_center_size(rect.center(), rect.size() * 0.5);
                    icons.paint(
                        ui.painter(),
                        crate::markers::Icon::Light,
                        shown,
                        egui::Color32::from_rgb(255, 230, 160),
                    );
                }
                Asset::Panel => {
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().rect_filled(
                        rect.shrink2(egui::vec2(14.0, 26.0)),
                        1.0,
                        egui::Color32::from_rgb(170, 160, 140),
                    );
                }
                Asset::Shape(_) => {
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().rect_filled(
                        rect.shrink(18.0),
                        2.0,
                        egui::Color32::from_rgba_unmultiplied(60, 230, 255, 150),
                    );
                }
            }
            ui.add(egui::Label::new(egui::RichText::new(label).small()).truncate());
        });
    });
    let id = egui::Id::new(("asset", format!("{asset:?}")));
    let response = ui.interact(shown.response.rect, id, egui::Sense::click_and_drag());
    let Some(tag) = tag else {
        return response.on_hover_text(label);
    };
    // The tag, in the tile's top left corner.
    let font = egui::FontId::proportional(10.0);
    let text = ui
        .painter()
        .layout_no_wrap(tag.to_string(), font, crate::theme::ON_INK);
    let corner = shown.response.rect.left_top() + egui::vec2(3.0, 3.0);
    let back = egui::Rect::from_min_size(corner, text.size() + egui::vec2(6.0, 2.0));
    ui.painter().rect_filled(back, 3.0, crate::theme::WARN);
    ui.painter()
        .galley(corner + egui::vec2(3.0, 1.0), text, crate::theme::ON_INK);
    let from = match tag {
        "override" => "From a mod (override folder).",
        _ => "From a mod (module file).",
    };
    response.on_hover_text(format!("{label}\n{from}"))
}
