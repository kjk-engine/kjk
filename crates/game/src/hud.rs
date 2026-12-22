//! The fight's HUD in `kjk play` (render side only: it reads the
//! presented snapshots and `sim_host::SelectedPower`), laid out in KOTOR's
//! 640 × 480 GUI space at the bottom left:
//!
//! - the player's hit points (green, turning red as they fall) and its
//!   second bar (blue for FP, gold for stamina), the energy shield's points
//!   left (cyan) while one is up; over them, while the Advanced rules are
//!   played and it holds a saber, its Stamina bar (`duel_view::bars`);
//! - the KOTOR icon (`spells.2da` `iconresref`; pull shows push's) of the
//!   power the action bar or a script used last, for a character that
//!   knows powers;
//! - the four kinds of items it carries, as slots coloured by kind (grenade
//!   orange, healing green, shield cyan, stim yellow), a pip a use left (at
//!   most eight).
//!
//! It is drawn over the scene by the camera that composites the screens
//! (`ui_view`), before them, so the frame pays for one overlay camera, not
//! two; without screens, by a camera of its own, as the loading screen is
//! (`lifecycle_view`), so it needs no UI plugin and shows in headless
//! captures. Where KOTOR's own HUD is drawn (`ui_view::KotorHud`) this one
//! stands down; it fills that one's view-model (`HudView`): the bars, the
//! portrait made in creation, the action bar of the character played
//! (`bar_view`), the Stamina bar, and the minimap (the area's picture, where the
//! player stands on it and which way it faces).

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::texture::TextureIr;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{OrthographicProjection, Projection, ScalingMode};
use bevy::prelude::*;
use sim::combat::force;
use sim::combat::items::{self, KINDS, Use};
use vfs::{Discovery, Game};

use crate::lifecycle_view::gui_quad;
use crate::pad::Prompts;
use crate::settings::Action;
use crate::sim_host::{OwnSeat, PresentedSnapshot, SelectedPower};
use crate::view_material::ViewMaterial;

/// The overlay camera's layer, shared with the conversation screen
/// (`dialogue_view`).
const LAYER: usize = 8;
/// The fight HUD's own parts, which the same camera draws unless KOTOR's
/// HUD stands in for them.
const PARTS: usize = 10;
/// The bars (left, top, width, height): hit points, the second bar, the
/// shield.
const HP: [f32; 4] = [16.0, 438.0, 150.0, 9.0];
const BAR: [f32; 4] = [16.0, 450.0, 150.0, 6.0];
const SHIELD: [f32; 4] = [16.0, 459.0, 150.0, 3.0];
/// The Stamina bar over them.
const DUEL: [f32; 4] = [16.0, 431.0, 150.0, 3.0];
/// The power icon, and the first item slot (the rest follow to its right).
const POWER: [f32; 4] = [174.0, 430.0, 32.0, 32.0];
const SLOT: [f32; 4] = [214.0, 432.0, 20.0, 20.0];
const PIPS: usize = 8;

/// Each power row's icon, by `Command::force`, and the conversation's talk
/// table and install (`dialogue_view`). Pull's icon is Push's.
pub struct HudSetup {
    icons: BTreeMap<u16, TextureIr>,
    dialogue: crate::dialogue_view::Setup,
}

/// The icons of every `spells.2da` row that the action bar and the power
/// wheel can show, read from `game`'s install. These are each row the sim
/// maps to a power, and each row a menu of the game offers (its
/// `forcehostile` or `forcefriendly` cell, `script::Menu`). A mod's row that
/// a mod gave a shape counts as a row the sim maps. A row whose
/// icon does not read has none. The icons are read through `installer`
/// (the stage's, open already), else through one opened here.
pub fn load(
    discovery: &Discovery,
    game: Game,
    installer: Option<Arc<crate::lifecycle::Installer>>,
) -> HudSetup {
    let mut icons = BTreeMap::new();
    let dialogue = crate::dialogue_view::load(discovery, game, installer);
    let resolver = dialogue.base();
    let table = resolver.and_then(|resolver| resolver.two_da("spells"));
    if let (Some(resolver), Some(table)) = (resolver, &table) {
        let shapes = session::mod_power_shapes(&crate::modules::ResolverSource(resolver));
        for at in 0..table.cells.len() {
            let Ok(row) = u16::try_from(at) else {
                break;
            };
            let offered = ["forcehostile", "forcefriendly"]
                .iter()
                .any(|column| table.text(at, column).is_some());
            if row == force::PULL || (shapes.of_row(row).is_none() && !offered) {
                continue;
            }
            let icon = table
                .resref(at, "iconresref")
                .and_then(|name| crate::viewer::texture(resolver, &name));
            if let Some(icon) = icon {
                icons.insert(row, icon);
            }
        }
    }
    if let Some(push) = icons.get(&force::data_row(force::PULL)).cloned() {
        icons.insert(force::PULL, push);
    }
    HudSetup { icons, dialogue }
}

/// System set containing the HUD update system (`show`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct HudShown;

/// Run condition that is true once a session's HUD resource is installed.
pub fn hud_installed(hud: Option<Res<Hud>>) -> bool {
    hud.is_some()
}

/// Its systems; a session comes in with `install`.
/// The HUD's plugin, which draws the HUD's parts with the material `M`.
pub struct HudPlugin<M>(std::marker::PhantomData<fn() -> M>);

impl<M> Default for HudPlugin<M> {
    fn default() -> Self {
        HudPlugin(std::marker::PhantomData)
    }
}

/// A session's HUD, put into `app`: it is built on the next frame.
pub fn install(app: &mut World, setup: HudSetup) {
    let HudSetup { icons, dialogue } = setup;
    app.insert_resource(Pending(Some(icons)));
    crate::dialogue_view::install(app, dialogue);
}

/// Removes the session HUD, its spawned quads, and its sub-view state.
pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<Pending>();
    if let Some(hud) = world.remove_resource::<Hud>() {
        if hud.own {
            if let Ok(entity) = world.get_entity_mut(hud.camera) {
                entity.despawn();
            }
        } else if let Ok(mut entity) = world.get_entity_mut(hud.camera)
            && let Some(mut layers) = entity.get_mut::<RenderLayers>()
        {
            *layers = RenderLayers::none();
        }
    }
    let parts: Vec<Entity> = world
        .query_filtered::<Entity, With<HudPart>>()
        .iter(world)
        .collect();
    for entity in parts {
        if let Ok(entity) = world.get_entity_mut(entity) {
            entity.despawn();
        }
    }
    crate::dialogue_view::uninstall(world);
    crate::progress::uninstall(world);
    crate::net_graph::uninstall(world);
}

impl<M: ViewMaterial> Plugin for HudPlugin<M> {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::dialogue_view::DialogueViewPlugin,
            crate::net_graph::NetGraphPlugin,
            crate::scripted_input::ScriptedInputPlugin,
        ));
        app.init_resource::<crate::progress::Told>()
            .init_resource::<crate::progress::Seen>()
            .add_systems(PreUpdate, spawn::<M>.run_if(resource_exists::<Pending>))
            .add_systems(
                Update,
                (
                    follow,
                    show::<M>
                        .in_set(HudShown)
                        .after(crate::combat_modes::ModesPublished)
                        .before(console::ConsoleQueue),
                    crate::progress::marks.after(show::<M>),
                )
                    .run_if(resource_exists::<Hud>)
                    .before(crate::ui_view::Stepped),
            );
    }
}

#[derive(Component)]
struct HudPart;

#[derive(Resource)]
struct Pending(Option<BTreeMap<u16, TextureIr>>);

/// The HUD's parts.
#[derive(Resource)]
pub struct Hud {
    /// Its camera, drawing into what the scene's camera draws into: the
    /// screens' (`ui_view::UiCamera`), else its own (`own`).
    camera: Entity,
    own: bool,
    hp: Part,
    bar: Part,
    shield: Part,
    /// The Stamina bar's shade and bar.
    duel: (Part, Part),
    power: Entity,
    /// Each power row's material (its icon).
    /// The icons' materials, of the material the plugin was given.
    icons: BTreeMap<u16, UntypedHandle>,
    slots: [Part; KINDS],
    pips: [[Part; PIPS]; KINDS],
    droid_kit: Kit,
}

/// A quad, and its own material (its tint changes).
#[derive(Clone, Copy)]
struct Part {
    entity: Entity,
    /// Its material, of the material the plugin was given.
    material: bevy::asset::UntypedAssetId,
}

/// The view an overlay camera that draws the HUD looks through: KOTOR's
/// 480 points high, from in front of its quads.
pub(crate) fn overlay_view() -> impl Bundle {
    (
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 480.0,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(0.0, 0.0, 100.0),
    )
}

/// A camera of the HUD's own, for a run without screens.
fn own_camera(commands: &mut Commands) -> Entity {
    commands
        .spawn((
            crate::reshade::overlay_camera(),
            crate::scene::over_world(11),
            overlay_view(),
            crate::scene::encoded_view(),
            RenderLayers::layer(LAYER).with(PARTS),
            crate::lifecycle_view::OverlayCamera,
        ))
        .id()
}

fn spawn<M: ViewMaterial>(
    mut commands: Commands,
    mut pending: ResMut<Pending>,
    screens: Query<Entity, With<crate::ui_view::UiCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<M>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(icons) = pending.0.take() else {
        return;
    };
    let (camera, own) = match screens.iter().next() {
        Some(screens) => (screens, false),
        None => (own_camera(&mut commands), true),
    };
    let quad = meshes.add(Rectangle::new(1.0, 1.0));
    let mut part = |rect: [f32; 4], depth: f32, tint: Vec4| {
        let material = materials.add(M::overlay(tint, None));
        let entity = commands
            .spawn((
                HudPart,
                Mesh3d(quad.clone()),
                MeshMaterial3d(material.clone()),
                gui_quad(rect, depth),
                RenderLayers::layer(PARTS),
                // Hidden until it has something to show (the bars' shades
                // are shown at once).
                if depth == 0.0 {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                },
            ))
            .id();
        Part {
            entity,
            material: material.id().untyped(),
        }
    };
    let shade = Vec4::new(0.0, 0.0, 0.0, 0.55);
    for back in [HP, BAR] {
        part(back, 0.0, shade);
    }
    let hp = part(HP, 1.0, Vec4::ONE);
    let bar = part(BAR, 1.0, Vec4::ONE);
    let shield = part(SHIELD, 1.0, Vec4::new(0.3, 0.9, 1.0, 0.9));
    // Shown only under the Advanced rules: its shade hidden until then too.
    let duel = (part(DUEL, 0.5, shade), part(DUEL, 1.0, Vec4::ONE));
    let slot = |at: usize| {
        let [left, top, width, height] = SLOT;
        [left + at as f32 * (width + 6.0), top, width, height]
    };
    let slots = std::array::from_fn(|at| part(slot(at), 1.0, Vec4::ONE));
    let pips = std::array::from_fn(|at| {
        let [left, top, width, height] = slot(at);
        std::array::from_fn(|pip| {
            let size = width / PIPS as f32;
            part(
                [
                    left + pip as f32 * size,
                    top + height + 2.0,
                    size - 0.5,
                    3.0,
                ],
                1.0,
                Vec4::new(1.0, 1.0, 1.0, 0.9),
            )
        })
    });
    // Icons are stored bottom row first (TPC): turned over.
    let mut place = gui_quad(POWER, 1.0);
    place.scale.y = -place.scale.y;
    let icons: BTreeMap<u16, Handle<M>> = icons
        .iter()
        .map(|(row, icon)| {
            let image = images.add(crate::scene::image(icon));
            (*row, materials.add(M::overlay(Vec4::ONE, Some(image))))
        })
        .collect();
    let first = icons
        .values()
        .next()
        .cloned()
        .unwrap_or_else(|| materials.add(M::overlay(Vec4::ZERO, None)));
    let power = commands
        .spawn((
            HudPart,
            Mesh3d(quad.clone()),
            MeshMaterial3d(first),
            place,
            RenderLayers::layer(PARTS),
            Visibility::Hidden,
        ))
        .id();
    commands.insert_resource(Hud {
        camera,
        own,
        hp,
        bar,
        shield,
        duel,
        power,
        icons: icons
            .into_iter()
            .map(|(row, icon)| (row, icon.untyped()))
            .collect(),
        slots,
        pips,
        droid_kit: Kit::default(),
    });
    commands.remove_resource::<Pending>();
}

/// The icon of the first of `templates` that names an item.
pub fn item_icon<'a>(
    assets: &mut ui::assets::GuiAssets,
    templates: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    templates
        .into_iter()
        .find_map(|template| Some(assets.item_ref(template)?.icon.clone()))
}

/// KOTOR 2's Form slot for `sheet` (`ui::screens::hud::FORM`): none for a
/// character who knows no Form. Otherwise it holds the `spells.2da` icon of
/// the Form in use (none while no Form is in use) and the next-Form key
/// (`form_view`). The icon is dimmed while the Form does nothing, as a
/// lightsaber Form does without a lightsaber in the right hand.
fn form_slot(
    ui: &mut crate::ui_view::Ui,
    sheet: &sim::combat::Sheet,
    key: ui::vm::KeyLabel,
) -> Option<ui::vm::BarSlot> {
    use sim::combat::forms;
    crate::form_view::known(sheet).next()?;
    let icon = (sheet.form != 0)
        .then(|| {
            ui.assets
                .as_mut()?
                .cell("spells", usize::from(sheet.form), "iconresref")
        })
        .flatten();
    Some(ui::vm::BarSlot {
        icon,
        key,
        dim: forms::active(sheet) == 0,
        ..ui::vm::BarSlot::default()
    })
}

/// The feat slot for `sheet` (`ui::screens::hud::FEAT`), drawn as the Form
/// slot is. There is none while the weapon in hand has no choice of feat
/// attacks (`Picks::shown`), or while a double-bladed lightsaber has one
/// blade lit, as the next-feat key then does nothing (`feat_view`).
/// Otherwise it holds the `feat.2da` icon of the feat attack in use (none
/// while it uses none) and the next-feat key. With a blaster in hand it also
/// shows the key that fires the feat attack (`fire`), because a controller
/// player otherwise has no sign of which buttons do it.
fn feat_slot(
    ui: &mut crate::ui_view::Ui,
    sheet: &sim::combat::Sheet,
    fighter: &sim::combat::Fighter,
    (key, fire): (ui::vm::KeyLabel, ui::vm::KeyLabel),
) -> Option<ui::vm::BarSlot> {
    use sim::combat::picks::{Picks, Shown};
    use sim::combat::saber::{Held, Kit};
    if fighter.saber.second_off {
        return None;
    }
    let icon = match Picks::shown(sheet, fighter.hand)? {
        Shown::Feat(row) => {
            (ui.assets.as_mut()).and_then(|assets| assets.cell("feat", usize::from(row), "icon"))
        }
        Shown::Nothing => None,
    };
    let blaster = matches!(Kit::of(sheet).held(fighter.hand), Held::Blaster(_));
    Some(ui::vm::BarSlot {
        icon,
        key,
        fire: blaster.then_some(fire),
        ..ui::vm::BarSlot::default()
    })
}

/// A companion played: its template, and the `portraits.2da` row its facts
/// name (`ObjectData::portrait`).
type Played<'a> = (&'a str, Option<u16>);

/// What KOTOR's HUD shows: the bars (Force only for a Force user), the
/// portrait of the character played and the action bar (`bar_view`). The
/// portrait is the player's persona's, or, while a companion leads or is
/// driven, the one its facts name (`played`).
fn kotor_view(
    ui: &mut crate::ui_view::Ui,
    sheet: &sim::combat::Sheet,
    fighter: &sim::combat::Fighter,
    (persona, made, played): (
        Option<&sim::persona::Persona>,
        Option<&crate::character::Made>,
        Option<Played<'_>>,
    ),
) -> ui::vm::HudView {
    let mut portrait = made.and_then(|made| made.0.as_ref().map(|made| made.portrait.clone()));
    if let Some(assets) = ui.assets.as_mut() {
        // The portrait darkens with the character's alignment
        // (`alignment_look`).
        let step = crate::alignment_look::in_game(assets.game, sheet.good_evil).step;
        if let Some((template, row)) = played {
            portrait = assets.creature_portrait(template, row, step);
        } else if let Some(persona) = persona {
            portrait = assets
                .portrait(usize::from(persona.portrait), step)
                .or(portrait);
        }
    }
    ui::vm::HudView {
        hp: (fighter.whole_hp(), i32::from(sheet.max_hp)),
        fp: if sheet.max_fp > 0 {
            (fighter.fp / 100, i32::from(sheet.pool()))
        } else {
            (0, 0)
        },
        portrait,
        bar: Vec::new(),
        bar_label: None,
        stealth: fighter.covert.stealth,
        poisoned: fighter.pack.poison.is_some(),
        ..ui::vm::HudView::default()
    }
}

/// The item templates whose icons stand for a droid's kit: the ion
/// grenade (the shock bolt), the sonic grenade (the Sonic Blast) and a
/// medpac (the stim dart).
const REMOTE_ICONS: [&str; 3] = ["g_w_iongren01", "g_w_sonicgren01", "g_i_medeqpmnt01"];
/// Each button's name, over its slot as it fires; and what the stim dart
/// says pressed with no one to treat (no one down or hurt in reach).
const REMOTE_NAMES: [&[u8]; 3] = [b"Shock Bolt", b"Sonic Blast", b"Stim Dart"];
const NO_ONE_HURT: &[u8] = b"No one hurt";
/// How long after a dart is asked for the HUD waits to see it fire before
/// it says no one was hurt (seconds): a round trip and more.
const DART_WAIT: f32 = 0.5;

/// What the droid's HUD last saw of its kit: the buttons' ready times, the
/// slot it last named (its words, since when, seconds), and a stim dart
/// asked for (since when, its ready time then).
#[derive(Default)]
struct Kit {
    ready: Option<[u64; 3]>,
    named: Option<(usize, &'static [u8], f32)>,
    asked: Option<(f32, u64)>,
}

impl Kit {
    /// Notes what `remote` did since the last frame at `now` (seconds,
    /// the sim at `sim_ms`), the stim dart's key (action bar slot 1)
    /// pressed or not; the label over a slot, faded.
    fn note(
        &mut self,
        remote: &sim::remote::Remote,
        (now, sim_ms): (f32, u64),
        asked: bool,
    ) -> Option<(usize, Vec<u8>, f32)> {
        use sim::remote::KIT_DART;
        let before = self.ready.replace(remote.ready_ms);
        for kit in 0..3 {
            if before.is_some_and(|before| remote.ready_ms[kit] > before[kit]) {
                self.named = Some((kit, REMOTE_NAMES[kit], now));
            }
        }
        if asked && remote.ready_ms[KIT_DART] <= sim_ms {
            self.asked = Some((now, remote.ready_ms[KIT_DART]));
        }
        if let Some((since, ready)) = self.asked {
            if remote.ready_ms[KIT_DART] != ready {
                self.asked = None;
            } else if now - since > DART_WAIT {
                self.asked = None;
                self.named = Some((KIT_DART, NO_ONE_HURT, now));
            }
        }
        let (kit, words, since) = self.named?;
        let alpha = ((KIT_SHOWN - (now - since)) / KIT_FADE).clamp(0.0, 1.0);
        (alpha > 0.0).then(|| (kit, words.to_vec(), alpha))
    }
}

/// KOTOR's HUD for a seat flying a remote droid: its three buttons, each
/// with the seconds left before it is ready (none when it is), and the
/// name of the one last fired over it (`Kit`).
fn remote_view(
    ui: &mut crate::ui_view::Ui,
    remote: &sim::remote::Remote,
    now_ms: u64,
    prompts: &Prompts,
    label: Option<(usize, Vec<u8>, f32)>,
) -> ui::vm::HudView {
    let keys = [
        prompts.label(Action::Attack),
        prompts.label(Action::AltAttack),
        prompts
            .bound_label(crate::settings::BAR[0])
            .unwrap_or(ui::vm::KeyLabel::default()),
    ];
    let bar = REMOTE_ICONS
        .iter()
        .zip(remote.ready_ms)
        .zip(keys)
        .map(|((&template, ready), key)| {
            let left = ready.saturating_sub(now_ms);
            ui::vm::BarSlot {
                icon: ui
                    .assets
                    .as_mut()
                    .and_then(|assets| item_icon(assets, [template])),
                count: (left > 0).then(|| left.div_ceil(1000) as u32),
                key,
                ..ui::vm::BarSlot::default()
            }
        })
        .collect();
    ui::vm::HudView {
        bar,
        bar_label: label,
        ..ui::vm::HudView::default()
    }
}

/// Which of the bars under the character's health the HUD draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gauges {
    /// The older second bar: Force points for a Force user, and stamina
    /// for any other character under Jedi Academy's rules.
    pub second: bool,
    /// The Stamina bar of the Advanced rules.
    pub stamina: bool,
}

/// The bars the HUD draws for `sheet`'s character under `rules`. Under Jedi
/// Academy's rules the second bar is always drawn. Under the Advanced rules
/// every character has Stamina, whatever they hold in their hands, and the
/// second bar is drawn only for a Force user, as Force points.
pub fn gauges(rules: sim::combat::saber::SaberRules, sheet: &sim::combat::Sheet) -> Gauges {
    let advanced = rules.block_points();
    Gauges {
        second: !advanced || sheet.max_fp > 0,
        stamina: advanced,
    }
}

/// What `seat`'s player is in, for its portrait's icon (R10): only in a
/// session of more than one seat (one player's HUD stays as it was).
pub(crate) fn busy(snapshot: &sim::Snapshot, seat: sim::Seat) -> Option<ui::vm::Busy> {
    use sim::Busy;
    let busy = snapshot.busy(seat).filter(|_| snapshot.seats() > 1)?;
    Some(match busy {
        Busy::Talking => ui::vm::Busy::Talking,
        Busy::Shopping => ui::vm::Busy::Shopping,
        Busy::Pazaak => ui::vm::Busy::Pazaak,
        Busy::Asking => ui::vm::Busy::Asking,
    })
}

/// An item kind's colour.
fn colour(kind: Use) -> Vec4 {
    match kind {
        Use::Grenade | Use::Launcher => Vec4::new(1.0, 0.55, 0.1, 0.95),
        Use::Heal { .. } | Use::Antidote | Use::Squad { .. } => Vec4::new(0.3, 0.9, 0.35, 0.95),
        Use::Shield { .. } | Use::Activated => Vec4::new(0.3, 0.9, 1.0, 0.95),
        Use::Stim(_) => Vec4::new(1.0, 0.9, 0.2, 0.95),
    }
}

/// A bar's quad filled `done` (0 to 1) from the left.
fn filled(rect: [f32; 4], done: f32) -> Transform {
    let [left, top, width, height] = rect;
    gui_quad(
        [left, top, (width * done.clamp(0.0, 1.0)).max(0.01), height],
        1.0,
    )
}

/// Hands the HUD to the screens' camera once there is one; keeps a camera
/// of its own drawing into the scene camera's target (an image when
/// headless): copied from each scene camera once.
fn follow(
    mut commands: Commands,
    hud: Option<ResMut<Hud>>,
    screens: Query<Entity, With<crate::ui_view::UiCamera>>,
    scene: Query<(Entity, Option<&bevy::camera::RenderTarget>), crate::lifecycle_view::SceneCamera>,
    mut copied: Local<Option<Entity>>,
) {
    let Some(mut hud) = hud else {
        return;
    };
    if hud.own
        && let Some(screens) = screens.iter().next()
    {
        commands.entity(hud.camera).despawn();
        hud.camera = screens;
        hud.own = false;
    }
    let Some((camera, target)) = scene.iter().next().filter(|_| hud.own) else {
        return;
    };
    if *copied != Some(camera) {
        *copied = Some(camera);
        if let Some(target) = target {
            commands.entity(hud.camera).insert(target.clone());
        }
    }
}

/// KOTOR's HUD's side: its view-model, the portrait made, whether it is
/// drawn, the item picker, the clock, the bar slot in use, the layers
/// cameras draw (this HUD's parts stand down), the scene (its area's map).
type KotorSide<'w, 's> = (
    Option<ResMut<'w, crate::ui_view::Ui>>,
    Option<Res<'w, crate::character::Made>>,
    Option<Res<'w, crate::ui_view::KotorHud>>,
    (
        Res<'w, Time<Real>>,
        Option<Res<'w, crate::hud_api::ActionDuelBar>>,
    ),
    Query<'w, 's, &'static mut RenderLayers>,
    crate::scene::PrimaryScene<'w>,
);

/// How long a droid kit's name shows over its slot, and the fade at its
/// end (seconds).
const KIT_SHOWN: f32 = 2.0;
const KIT_FADE: f32 = 0.5;

/// What `show_parts` changes of the HUD's materials, which are of the
/// material the plugin was given. Only this is generic, so that the HUD's
/// long system is compiled once, whatever the material.
trait HudLook {
    /// Gives the part `entity` the icon `icon`, if it has another.
    fn set_icon(&mut self, entity: Entity, icon: &UntypedHandle);
    /// Tints `material`, if its tint is another.
    fn set_tint(&mut self, material: bevy::asset::UntypedAssetId, tint: Vec4);
}

struct Look<'a, 'r, 'w, 's, M: ViewMaterial> {
    materials: &'a mut ResMut<'r, Assets<M>>,
    icon: &'a mut Query<'w, 's, &'static mut MeshMaterial3d<M>>,
}

impl<M: ViewMaterial> HudLook for Look<'_, '_, '_, '_, M> {
    fn set_icon(&mut self, entity: Entity, icon: &UntypedHandle) {
        let icon = icon.clone().typed::<M>();
        if let Ok(mut handle) = self.icon.get_mut(entity)
            && handle.0 != icon
        {
            handle.0 = icon;
        }
    }

    // Set only when changed, so an unchanged material is not marked
    // changed.
    fn set_tint(&mut self, material: bevy::asset::UntypedAssetId, tint: Vec4) {
        let material = material.typed::<M>();
        if self
            .materials
            .get(material)
            .is_some_and(|material| material.tint() != tint)
            && let Some(mut material) = self.materials.get_mut(material)
        {
            material.set_tint(tint);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn show<M: ViewMaterial>(
    hud: Option<ResMut<Hud>>,
    presented: Res<PresentedSnapshot>,
    own: Option<Res<OwnSeat>>,
    selected: Option<Res<SelectedPower>>,
    swap: Option<Res<crate::sim_host::SceneSwap>>,
    prompts: Prompts,
    mut materials: ResMut<Assets<M>>,
    parts: Query<(&mut Transform, &mut Visibility)>,
    mut icon: Query<&'static mut MeshMaterial3d<M>>,
    mut facts: ResMut<console::DumpFacts>,
    side: KotorSide,
) {
    let mut look = Look {
        materials: &mut materials,
        icon: &mut icon,
    };
    show_parts(
        (hud, presented, own, selected, swap),
        prompts,
        &mut look,
        parts,
        &mut facts,
        side,
    );
}

/// The HUD's parts for the frame (`show`), with its materials through
/// `look`.
#[allow(clippy::type_complexity)]
fn show_parts(
    (hud, presented, own, selected, swap): (
        Option<ResMut<Hud>>,
        Res<PresentedSnapshot>,
        Option<Res<OwnSeat>>,
        Option<Res<SelectedPower>>,
        Option<Res<crate::sim_host::SceneSwap>>,
    ),
    prompts: Prompts,
    look: &mut dyn HudLook,
    mut parts: Query<(&mut Transform, &mut Visibility)>,
    facts: &mut console::DumpFacts,
    (mut ui, made, kotor, (real, action_duel), mut cameras, scene): KotorSide,
) {
    let (Some(mut hud), Some(own)) = (hud, own) else {
        return;
    };
    let snapshot = presented.0.current();
    let Some((entity, sheet)) = swap
        .as_ref()
        .and_then(|swap| crate::cast::body_sheet(snapshot, own.0, &swap.level))
    else {
        // No body: a seat flying a droid has its kit's three buttons.
        if let Some(ui) = ui.as_deref_mut() {
            let now = real.elapsed_secs();
            let asked = prompts.pressed(crate::settings::BAR[0]);
            ui.vm.hud = snapshot
                .remote(own.0)
                .filter(|remote| !remote.hidden)
                .map(|remote| {
                    let label = hud.droid_kit.note(remote, (now, snapshot.time_ms), asked);
                    remote_view(ui, remote, snapshot.time_ms, &prompts, label)
                });
            if !facts.wanted() {
                return;
            }
            let kit = ui.vm.hud.as_ref().map(|hud| {
                serde_json::json!({
                    "icons": hud.bar.iter().map(|slot| slot.icon.clone().unwrap_or(String::new())).collect::<Vec<_>>(),
                    "label": hud.bar_label.as_ref()
                        .map(|(at, words, _)| (at, String::from_utf8_lossy(words).into_owned())),
                })
            });
            facts
                .0
                .insert("hud".into(), serde_json::json!({ "remote": kit }));
        }
        return;
    };
    let Some(fighter) = entity.fighter.as_ref() else {
        return;
    };
    // The power used last, among those its sheet knows.
    let library = swap.as_ref().and_then(|swap| swap.level.scripts().cloned());
    let choices = force::choices(&force::known_powers(&sheet), library.as_deref());
    let power = selected
        .map(|selected| selected.0)
        .filter(|row| choices.contains(row))
        .or_else(|| choices.first().copied());
    let material = power.and_then(|row| hud.icons.get(&row));
    // Set only when changed, so an unchanged part is not marked changed.
    if let Ok((_, mut visibility)) = parts.get_mut(hud.power) {
        visibility.set_if_neq(if material.is_some() {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
    if let Some(material) = material {
        look.set_icon(hud.power, material);
    }
    let mut set = |part: Part, place: Option<Transform>, tint: Option<Vec4>, shown: bool| {
        if let Ok((mut transform, mut visibility)) = parts.get_mut(part.entity) {
            if let Some(place) = place {
                transform.set_if_neq(place);
            }
            visibility.set_if_neq(if shown {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
        if let Some(tint) = tint {
            look.set_tint(part.material, tint);
        }
    };
    // The bars count the most as effects and worn items leave it, as the
    // sim holds the points to it (Master Valor's Constitution raises both).
    let most = sim::combat::effects::sheet_now(sheet, fighter, snapshot.time_ms);
    let health = fighter.hp as f32 / (f32::from(most.max_hp) * 100.0);
    set(
        hud.hp,
        Some(filled(HP, health)),
        Some(Vec4::new(1.0 - health, 0.25 + 0.65 * health, 0.2, 0.95)),
        true,
    );
    let pool = f32::from(most.pool()) * 100.0;
    let gauges = gauges(snapshot.saber_rules, &sheet);
    let bar = if sheet.max_fp > 0 {
        Vec4::new(0.25, 0.45, 1.0, 0.95)
    } else {
        Vec4::new(0.95, 0.75, 0.2, 0.95)
    };
    set(
        hud.bar,
        Some(filled(BAR, fighter.fp as f32 / pool)),
        Some(bar),
        gauges.second,
    );
    let shield = fighter
        .pack
        .shield
        .and_then(|shield| match items::use_of(shield.row) {
            Some(Use::Shield { points, .. }) => {
                Some(f32::from(shield.left) / f32::from(points.max(1)))
            }
            _ => None,
        });
    set(
        hud.shield,
        shield.map(|left| filled(SHIELD, left)),
        None,
        shield.is_some(),
    );
    let duel = gauges
        .stamina
        .then(|| action_duel.as_ref().and_then(|bar| bar.0.clone()))
        .flatten();
    let row = duel.as_ref().map(|duel| duel.points);
    let (shade, part) = hud.duel;
    set(shade, None, None, row.is_some());
    set(
        part,
        row.map(|row| filled(DUEL, row.share)),
        row.map(|row| Vec4::from_array(row.color)),
        row.is_some(),
    );
    // The items: a slot by kind, a pip a use left.
    let mut carried = Vec::new();
    for (at, item) in sheet.items.iter().enumerate() {
        let kind = item.map(|item| (item, item.kind()));
        let left = kind.map_or(0, |(item, _)| {
            item.count.saturating_sub(fighter.pack.used[at])
        });
        set(
            hud.slots[at],
            None,
            kind.map(|(_, kind)| colour(kind)),
            kind.is_some(),
        );
        for (pip, part) in hud.pips[at].iter().enumerate() {
            set(*part, None, None, kind.is_some() && pip < usize::from(left));
        }
        if let Some((item, _)) = kind {
            carried.push(serde_json::json!({"row": item.row, "left": left}));
        }
    }
    if let Ok(mut layers) = cameras.get_mut(hud.camera) {
        let drawn = if kotor.is_some_and(|kotor| kotor.0) {
            RenderLayers::layer(LAYER)
        } else {
            RenderLayers::layer(LAYER).with(PARTS)
        };
        if *layers != drawn {
            *layers = drawn;
        }
    }
    if let Some(ui) = ui.as_deref_mut() {
        let map = scene.get().and_then(|scene| scene.map.as_ref());
        // KOTOR 2's feedback option "Mini Map" off hides the minimap.
        let minimap_on = ui::feedback::on(&ui.vm.settings, ui::feedback::MINIMAP);
        let sandbox = ui.sandbox_scope.is_some();
        let minimap = swap
            .as_ref()
            .filter(|_| minimap_on)
            .and_then(|swap| swap.level.module())
            .zip(ui.assets.as_mut())
            .and_then(|(module, assets)| {
                crate::map_view::minimap(assets, map, module, snapshot, entity, sandbox)
            });
        if facts.wanted() {
            facts.0.insert(
                "minimap".into(),
                minimap.as_ref().map_or(serde_json::Value::Null, |view| {
                    serde_json::json!({"picture": view.picture, "at": view.at, "spin": view.spin})
                }),
            );
        }
        // A companion played: the portrait its facts name, else its
        // template's.
        let played = swap
            .as_ref()
            .filter(|_| entity.kind != sim::Kind::Avatar(own.0))
            .and_then(|swap| {
                let instances = sim::Instances::in_snapshot(&swap.level, snapshot);
                let facts = instances.of_entity(entity)?;
                Some((facts.template.clone(), facts.portrait))
            });
        let form = form_slot(ui, &sheet, prompts.label(Action::Form));
        let feat = feat_slot(
            ui,
            &sheet,
            fighter,
            (
                prompts.label(Action::NextFeat),
                prompts.label(Action::DuelAltAttack),
            ),
        );
        let classic_bar = Vec::new();
        let game = if swap
            .as_ref()
            .and_then(|swap| swap.level.module())
            .is_some_and(|module| module.game == "tsl")
        {
            sim::combat::passive::Game::Tsl
        } else {
            sim::combat::passive::Game::K1
        };
        let can_stealth =
            fighter.covert.stealth || sim::combat::passive::can_enter_stealth(&sheet, game);
        ui.vm.hud = Some(ui::vm::HudView {
            minimap,
            form,
            feat,
            classic_bar,
            can_stealth,
            busy: busy(snapshot, own.0),
            solo: snapshot.solo,
            duel: duel.clone(),
            ..kotor_view(
                ui,
                &most,
                fighter,
                (
                    sim::persona::of(&snapshot.personas, own.0),
                    made.as_deref(),
                    played
                        .as_ref()
                        .map(|(template, row)| (template.as_str(), *row)),
                ),
            )
        });
        let saber_info = fighter.saber.queued.or(fighter.saber.style).map(|style| {
            let spec = style.spec();
            let meta = swap.as_ref().and_then(|s| {
                let unlocks = s.level.style_unlocks();
                let mask = unlocks.unlock_mask_for(&sheet.feats);
                unlocks.hud_meta_for(style, mask)
            });
            let name = meta.and_then(|(name, _)| name).unwrap_or(spec.display_name);
            let color = meta.and_then(|(_, color)| color).unwrap_or(spec.hud_color);
            (style as u8, name, color)
        });
        ui.vm.bus.populate_saber(saber_info, fighter.saber.on);
    }
    if facts.wanted() {
        facts.0.insert(
            "hud".into(),
            serde_json::json!({
                "hp": health, "bar": fighter.fp as f32 / pool,
                "power": power, "powers": choices, "shield": shield, "items": carried,
                "icons": hud.icons.len(),
                "solo": snapshot.solo,
                "form": sheet.form,
                "saber_style": fighter.saber.style.map(|style| format!("{style:?}")),
                "feats_lit": Vec::<String>::new(),
                "duel": duel.as_ref().map(|duel| serde_json::json!({
                    "points": duel.points.share,
                })),
                "busy": (0..snapshot.seats())
                    .map(|seat| busy(snapshot, sim::Seat(seat)).map(|busy| format!("{busy:?}")))
                    .collect::<Vec<_>>(),
            }),
        );
    }
}
