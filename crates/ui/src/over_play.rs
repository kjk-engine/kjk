//! Everything drawn over play besides the screens of the stack: KOTOR's HUD
//! (`crate::hud_layer`), the words floating over creatures, the area
//! transition panel, the arena's line and panel, a terminal's camera feed,
//! barks, the status summaries, the conversation, the host's request card
//! and photo mode's corner lines. The game draws them each frame from the
//! view model, and the catalogue draws them from a capture of play
//! (docs/UI-CATALOGUE.md, "UI catalogue"), both through `OverPlay::compose`.
//! `OverPlay` keeps their layouts as read.

use std::collections::BTreeMap;
use std::sync::Arc;

use fmt_odyssey::gui::Gui;

use crate::assets::{GuiAssets, Surface};
use crate::draw::{DrawList, Textures, fit};
use crate::hud_layer::{Frame, Hud, sized};
use crate::screens::{
    arena_line, arena_panel, bark, dialog, floaty, photo, status_summary, transition,
};
use crate::skin::Source;

/// The layouts drawn over play, once read (none: it does not read).
#[derive(Default)]
pub struct OverPlay {
    pub hud: Hud,
    bark: Option<Option<bark::Bubble>>,
    dialog: Option<Option<dialog::Dialog>>,
    summary: Option<Option<(Gui, Source)>>,
    transition: Option<Option<transition::Panel>>,
    /// The scroll bar of KOTOR 2's Messages page, which the console's log
    /// scrolls with, once read (`OverPlay::console`).
    console_bar: Option<Option<fmt_odyssey::gui::Control>>,
    /// Whether kjk's overrides of the layouts were on when they were read.
    overrides: Option<bool>,
    /// Asset layout generation when these layouts were read (`GuiAssets::layout_generation`).
    layout_generation: Option<u64>,
    /// Standalone replacement layouts keyed by [`Surface`] (`ui/hud.toml`,
    /// `ui/dialog.toml`, …), cached as `Arc<Gui>` so rendering and hit-testing
    /// never deep-clone the control tree.
    custom_surfaces: BTreeMap<Surface, Option<Arc<Gui>>>,
    /// Cached base [`DrawList`] for standalone custom surfaces, keyed by all
    /// inputs that affect rendering (window, scale, text scale, game,
    /// `layout_generation`, `bus.revision()`, palette, and mark mode).
    custom_cache: BTreeMap<Surface, (CustomCacheKey, DrawList)>,
}

#[derive(Debug, Clone, PartialEq)]
struct CustomCacheKey {
    window: (f32, f32),
    scale_factor: f32,
    text_size: f32,
    game: vfs::Game,
    layout_generation: u64,
    bus_revision: u64,
    brush: crate::paint::Brush,
    palette: crate::paint::Palette,
}

/// What a pointer hover or click hit on the active conversation overlay
/// (stock dialog list or replacement `ui/dialog.toml` surface).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogHit {
    Reply(u8),
    Skip,
    Leave,
    PageNext,
    PagePrev,
    ModInput { mod_id: String, input_id: String },
}

/// The status summaries' layer and their OK as drawn (window pixels: left,
/// top, width, height), while one waits for it (`OverPlay::summaries`).
struct Summaries {
    pub list: DrawList,
    pub ok: Option<[f32; 4]>,
}

/// The name of the layers the HUD draws, which the datapad fades in as
/// it leaves for play.
pub const HUD_LAYER: &str = "hud";

/// How far below the top-centre target block the area name stands, in
/// layout pixels of the HUD.
const UNDER_BLOCK: i32 = 4;

/// The palette of the conversation screen, with the colours of the active mods.
fn conversation_palette(frame: &Frame<'_>) -> crate::paint::Palette {
    let engine = frame.assets.tokens().tsl_engine;
    dialog::palette(Some(frame.assets.game), frame.brush.palette, engine)
}

/// `window` (logical pixels) in the display's physical pixels, and the
/// text size there. The text size is Aspyr's for the window times the
/// player's text scale (`crate::draw::Sizing::text_size`), read from the
/// sizing the stack's step left.
fn physical_window(frame: &Frame<'_>, window: (f32, f32)) -> ((i32, i32), f32) {
    let wide = (window.0 * frame.scale_factor, window.1 * frame.scale_factor);
    (
        (wide.0.round() as i32, wide.1.round() as i32),
        frame.assets.sizing().text_size(wide),
    )
}

impl OverPlay {
    /// The layouts read again once kjk's overrides of them are switched on
    /// or off, or when the active mod profile / tokens reload.
    fn follow_overrides(&mut self, assets: &GuiAssets) {
        let overrides_changed =
            self.overrides.replace(assets.overrides()) != Some(assets.overrides());
        let gen_changed = self.layout_generation.replace(assets.layout_generation())
            != Some(assets.layout_generation());
        if overrides_changed || gen_changed {
            self.bark = None;
            self.dialog = None;
            self.summary = None;
            self.transition = None;
            self.console_bar = None;
            self.custom_surfaces.clear();
            self.custom_cache.clear();
        }
    }

    /// Loads and caches the standalone replacement layout for `surface`.
    fn custom_surface(&mut self, assets: &GuiAssets, surface: Surface) -> Option<Arc<Gui>> {
        let read = || match surface {
            Surface::VehicleLines => assets.vehicle_lines().map(|lines| lines.added),
            _ => (assets.mod_standalone_layout(surface.layout_name())).map(|gui| gui.map(Arc::new)),
        };
        self.custom_surfaces
            .entry(surface)
            .or_insert_with(|| match read() {
                Ok(gui) => gui,
                Err(why) => {
                    assets.warn_once(&format!(
                        "replacement {} layout failed ({why}); falling back to stock",
                        surface.as_str()
                    ));
                    None
                }
            })
            .clone()
    }

    /// The layout `gui` of a mod in the place of `surface`, with the values of the UI data
    /// bus and the colours of `palette`.
    fn replacement(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
        (surface, gui, palette): (Surface, &Gui, crate::paint::Palette),
    ) -> Option<DrawList> {
        let (_, text_size) = physical_window(frame, window);
        let key = CustomCacheKey {
            window,
            scale_factor: frame.scale_factor,
            text_size,
            game: frame.assets.game,
            layout_generation: frame.assets.layout_generation(),
            bus_revision: frame.vm.bus.revision(),
            brush: frame.brush.steady(),
            palette,
        };
        if let Some((cached_key, cached_list)) = self.custom_cache.get(&surface)
            && cached_key == &key
        {
            return Some(cached_list.clone());
        }
        let (width, height) = gui.frame();
        let scale = fit(window, (width as f32, height as f32)).0;
        let vm = frame.vm;
        let brush = frame.brush.steady();
        let scale_factor = frame.scale_factor;
        let list = sized(frame.assets, (window, scale_factor), scale, |assets, _| {
            let mut list = DrawList::default();
            let mut painter = brush.painter(assets, Source::Skin);
            painter.palette = palette;
            painter.bus = Some(&vm.bus);
            painter.layout(
                gui,
                &|control| {
                    let mut st = crate::paint::ControlState::default();
                    vm.bus.apply_bindings(control, &mut st);
                    st
                },
                &mut list,
            );
            Some(list)
        })?;
        self.custom_cache.insert(surface, (key, list.clone()));
        Some(list)
    }

    /// The layout `surface` of mods for the display of the vehicle, while the player sits in one. The game
    /// draws it together with its own lines about the vehicle, or in their place when the mod
    /// says so (`replaces_vehicle_hud`). There is none without such a mod, or when its layout
    /// cannot be read.
    fn vehicle_layout(
        &mut self,
        (assets, surface): (&GuiAssets, Surface),
        vm: &crate::vm::ViewModel,
    ) -> Option<Arc<Gui>> {
        let seated = vm.bus.get("core.vehicle.seated");
        if !seated.is_some_and(crate::bus::BusValue::as_bool) {
            return None;
        }
        self.custom_surface(assets, surface)
    }

    /// Whether a mod's layout stands in the place of the lines about the vehicle. A layout
    /// that could not be read does not.
    pub fn replaces_vehicle_hud(&self, assets: &GuiAssets) -> bool {
        let read = self.custom_surfaces.get(&Surface::VehicleHud);
        assets.replaces(Surface::VehicleHud) && !matches!(read, Some(None))
    }

    /// Page size for dialogue pagination: returns the configured `slots` of
    /// any `radial_wheel` in the active replacement dialog layout, falling back
    /// to [`crate::bus::DEFAULT_DIALOG_PAGE_SIZE`] (6).
    pub fn dialog_page_size(&mut self, assets: &GuiAssets) -> usize {
        self.follow_overrides(assets);
        if assets.replaces(Surface::Dialog)
            && let Some(gui) = self.custom_surface(assets, Surface::Dialog)
            && let Some(slots) = crate::components::radial_wheel::slots_of(&gui)
        {
            return slots;
        }
        crate::bus::DEFAULT_DIALOG_PAGE_SIZE
    }

    /// The conversation screen placed for what it shows now, in a window
    /// of `window` pixels, while there is a conversation and its layout
    /// reads.
    pub fn dialog_placed(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
    ) -> Option<dialog::Placed> {
        self.follow_overrides(frame.assets);
        let view = frame.vm.dialog.as_ref()?;
        let assets = &mut *frame.assets;
        let read = self
            .dialog
            .get_or_insert_with(|| dialog::Dialog::read(assets))
            .as_ref()?;
        read.place(assets, view, window)
    }

    /// The words floating over creatures for a window of `window` pixels,
    /// while there are any (`crate::screens::floaty`).
    pub fn floaty(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        self.follow_overrides(frame.assets);
        let vm = frame.vm;
        if vm.floaties.is_empty() && vm.overhead.is_empty() && vm.world_markers.is_empty() {
            return None;
        }
        let marked = frame.brush.marks();
        let mut painter = frame.painter(Source::Campaign);
        // The Stamina bar wears the HUD's portrait bar art, in its layout's
        // source.
        let art = self.hud.layout().and_then(|(gui, source, _)| {
            use crate::screens::hud::BarArt;
            painter.source = *source;
            Some(floaty::OverheadArt {
                upper: BarArt::vitality(gui, &mut painter)?,
            })
        });
        let mut out = match art {
            Some(art) => floaty::bars(&vm.overhead, art, window, marked),
            None => DrawList {
                size: window,
                ..DrawList::default()
            },
        };
        let words = floaty::draw(&mut painter, &vm.floaties, window);
        out.quads.extend(words.quads);
        if !vm.world_markers.is_empty() {
            let markers = floaty::markers(&vm.world_markers, window);
            out.quads.extend(markers.quads);
        }
        Some(out)
    }

    /// The combat arena's panel of keys for a window of `window` pixels, in
    /// the arena: in the HUD's frame, under its minimap.
    fn arena_panel(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        let panel = frame.vm.arena_panel.clone()?;
        let hud = self.hud.gui(frame.assets, frame.vm, window)?.gui;
        let (wide, tall) = hud.frame();
        let at = hud.find(arena_panel::UNDER).map_or([8.0, 132.0], |map| {
            let extent = &map.extent;
            [extent.left as f32, (extent.top + extent.height) as f32]
        });
        let mut painter = frame.painter(Source::Campaign);
        Some(arena_panel::draw(
            &mut painter,
            &panel,
            (wide as f32, tall as f32),
            at,
        ))
    }

    /// The floors stage's line for a window of `window` pixels.
    fn arena_line(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        let words = frame.vm.arena.as_ref()?;
        let mut painter = frame.painter(Source::Campaign);
        Some(arena_line::line(&mut painter, words, window))
    }

    /// The bark bubble's bottom in physical pixels for a window of `window`
    /// pixels, while a bark shows and its layout reads (`OverPlay::bark`).
    fn bark_bottom(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<i32> {
        let said = frame.vm.bark.as_ref()?;
        let assets = &mut *frame.assets;
        let bubble = self
            .bark
            .get_or_insert_with(|| bark::Bubble::read(assets))
            .as_ref()?;
        let gui = bark::place(&bubble.gui, assets, bubble.source, said, window)?;
        let (width, height) = gui.frame();
        let (scale, [_, top]) = crate::draw::fill(window, (width as f32, height as f32));
        let bottom = gui
            .controls
            .iter()
            .map(|control| control.extent.top + control.extent.height)
            .max()?;
        Some(((top + bottom as f32 * scale) * frame.scale_factor).round() as i32)
    }

    /// The bottom of the target block and its action's words in physical
    /// pixels for a window of `window` pixels, plus a small gap, while the
    /// Interface option "Target block at the top centre" is on. The area
    /// name stands under it there, so the two never cover each other.
    fn top_block_bottom(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<i32> {
        if !crate::hud_layer::target_top(frame.vm) {
            return None;
        }
        let hud = self.hud.gui(frame.assets, frame.vm, window)?.gui;
        let (width, height) = hud.frame();
        let (scale, [_, top]) = crate::draw::fill(window, (width as f32, height as f32));
        let bottom = crate::screens::hud::block_bottom(&hud) + UNDER_BLOCK;
        Some(((top + bottom as f32 * scale) * frame.scale_factor).round() as i32)
    }

    /// The area transition panel for a window of `window` pixels, where
    /// KOTOR 2 puts it, while the main character faces a door or exit that
    /// leads out and the layout reads (`crate::screens::transition`). It is
    /// placed in the window's physical pixels, as KOTOR 2 places it, and
    /// greyed while a member of the party is down.
    fn transition(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        let words = frame.vm.transition.clone()?;
        let healthy = transition::healthy(frame.vm.party.iter().map(|member| member.hp));
        let (physical, text) = physical_window(frame, window);
        let under = self
            .bark_bottom(frame, window)
            .max(self.top_block_bottom(frame, window));
        let per_pixel = 1.0 / frame.scale_factor.max(f32::EPSILON);
        let brush = frame.brush;
        let read = &mut self.transition;
        sized(
            frame.assets,
            (window, frame.scale_factor),
            per_pixel,
            |assets, _| {
                let panel = read
                    .get_or_insert_with(|| transition::Panel::read(assets))
                    .as_ref()?;
                let mut gui = transition::place(&panel.gui, physical, text, under);
                transition::shown(&mut gui, healthy);
                let mut out = DrawList::default();
                let mut painter = brush.painter(assets, panel.source);
                painter.layout(
                    &gui,
                    &|control| transition::state(control, &words, panel.words, healthy),
                    &mut out,
                );
                Some(out)
            },
        )
    }

    /// The status summaries for a window of `window` pixels, centred in it
    /// as KOTOR 2 centres its summary, while there are any and the layout
    /// reads (`crate::screens::status_summary`). They are placed in the
    /// window's physical pixels, as KOTOR 2 places them. With `corner` (the
    /// Interface option "Notifications in the corner", and always in a
    /// headless run) they stand at the window's right side instead, under
    /// the HUD's menu buttons and as wide as them (`OverPlay::corner`).
    fn summaries(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
        corner: bool,
    ) -> Option<Summaries> {
        if frame.vm.summaries.is_empty() {
            return None;
        }
        let corner = corner.then(|| self.corner(frame, window)).flatten();
        let (physical, text) = physical_window(frame, window);
        let per_pixel = 1.0 / frame.scale_factor.max(f32::EPSILON);
        let (vm, brush) = (frame.vm, frame.brush);
        let read = &mut self.summary;
        sized(
            frame.assets,
            (window, frame.scale_factor),
            per_pixel,
            |assets, _| {
                let (gui, source) = read
                    .get_or_insert_with(|| assets.screen_layout(status_summary::LAYOUT).ok())
                    .as_ref()?;
                let mut painter = brush.painter(assets, Source::Campaign);
                let (out, ok) = status_summary::draw(
                    &mut painter,
                    gui,
                    *source,
                    &vm.summaries,
                    (physical, text),
                    corner,
                );
                Some(Summaries {
                    list: out,
                    ok: ok.map(|rect| rect.map(|value| value * per_pixel)),
                })
            },
        )
    }

    /// Where the notifications in the corner stand, in physical pixels
    /// (`OverPlay::summaries`), when the HUD's layout reads. They start 12
    /// window pixels under the backing of the HUD's menu buttons in the top
    /// right corner, as wide as the backing and lined up with its right
    /// edge. With the Feedback option "Hide Quick Menu Buttons" on, or a
    /// layout without the backing, they start 12 pixels under the window's
    /// top and are as wide as their words.
    fn corner(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
    ) -> Option<status_summary::Corner> {
        let factor = frame.scale_factor;
        let hidden = crate::feedback::on(&frame.vm.settings, crate::feedback::HIDE_MENU_BUTTONS);
        let Some(placed) = self.hud.gui(frame.assets, frame.vm, window) else {
            // Fallback anchor geometry when stock `mipc28x6` is absent or replaced.
            return Some(status_summary::Corner {
                top: 12.0 * factor,
                under: None,
            });
        };
        let hud = placed.gui;
        let (width, height) = hud.frame();
        let (scale, [left, top]) = fit(window, (width as f32, height as f32));
        let backing = hud
            .find("LBL_MENUBG")
            .filter(|_| !hidden)
            .map(|backing| backing.extent);
        let below = backing.map_or(0.0, |backing| (backing.top + backing.height) as f32);
        let under = backing.map(|backing| {
            let right = left + (backing.left + backing.width) as f32 * scale;
            (right * factor, backing.width as f32 * scale * factor)
        });
        Some(status_summary::Corner {
            top: (top + below * scale + 12.0) * factor,
            under,
        })
    }

    /// The bark bubble for a window of `window` pixels, while there is a
    /// bark and its layout reads (`crate::screens::bark`).
    fn bark(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        let said = frame.vm.bark.as_ref()?;
        let brush = frame.brush;
        let assets = &mut *frame.assets;
        let bubble = self
            .bark
            .get_or_insert_with(|| bark::Bubble::read(assets))
            .as_ref()?;
        let gui = bark::place(&bubble.gui, assets, bubble.source, said, window)?;
        let mut out = DrawList {
            fill: true,
            ..DrawList::default()
        };
        let mut painter = brush.painter(assets, bubble.source);
        painter.layout(
            &gui,
            &|control| bark::state(control, said, bubble.words),
            &mut out,
        );
        Some(out)
    }

    /// The conversation screen for a window of `window` pixels, while the
    /// main character is in a cinematic conversation
    /// (`crate::screens::dialog`). Uses a replacement `ui/dialog.toml` when
    /// an active mod declares `replaces = ["ui.dialog"]`.
    fn dialog(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        let view = frame.vm.dialog.as_ref()?;
        if frame.assets.replaces(Surface::Dialog)
            && let Some(gui) = self.custom_surface(frame.assets, Surface::Dialog)
        {
            let palette = conversation_palette(frame);
            return self.replacement(frame, window, (Surface::Dialog, &gui, palette));
        }
        let placed = self.dialog_placed(frame, window)?;
        let source = self.dialog.as_ref()?.as_ref()?.source;
        let mut out = DrawList {
            fill: true,
            ..DrawList::default()
        };
        let palette = conversation_palette(frame);
        let mut painter = frame.painter(source);
        painter.palette = palette;
        placed.draw(view, source, &mut painter, &mut out);
        Some(out)
    }

    /// Resolves a pointer position on the active conversation overlay (either a
    /// replacement `ui/dialog.toml` surface or the stock dialog screen).
    /// Never hit-tests hidden stock rows while a replacement dialog is active.
    pub fn dialog_hit_at(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
        point: [f32; 2],
    ) -> Option<DialogHit> {
        self.follow_overrides(frame.assets);
        let _view = frame.vm.dialog.as_ref()?;
        if frame.assets.replaces(Surface::Dialog)
            && let Some(gui) = self.custom_surface(frame.assets, Surface::Dialog)
        {
            let at = crate::hud_layer::in_frame(&gui, window, point);
            return crate::hud_layer::hit_test_gui(&gui, &frame.vm.bus, at)
                .and_then(dialog_hit_from);
        }
        let placed = self.dialog_placed(frame, window)?;
        if let Some(nth) = placed.row_at(window, point) {
            return Some(DialogHit::Reply(nth));
        }
        if placed.leave_at(window, point) {
            return Some(DialogHit::Leave);
        }
        None
    }

    /// The host's request card for a window of `window` pixels while a
    /// guest asks it in (`crate::screens::dialog::Dialog::card`), whether the
    /// host talks (under its top bar) or walks.
    /// The console, while it is open, in KOTOR 2's colours whichever game is
    /// played (`crate::screens::console`). It is drawn over everything, so
    /// the game draws it after `compose`, in play and out of it.
    pub fn console(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        self.follow_overrides(frame.assets);
        let view = frame.vm.console.as_ref()?;
        let assets = &mut *frame.assets;
        let bar = self.console_bar.get_or_insert_with(|| {
            let (gui, _) = assets.screen_layout("messages").ok()?;
            gui.find("LB_MESSAGES")?.scrollbar.as_deref().cloned()
        });
        let mut brush = frame.brush;
        brush.palette = assets.tokens().tsl;
        let mut painter = brush.painter(assets, Source::Campaign);
        Some(crate::screens::console::draw(
            &mut painter,
            view,
            window,
            bar.as_ref(),
        ))
    }

    fn card(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        let dialog_replaced = frame.assets.replaces(crate::assets::Surface::Dialog);
        let talking = (!dialog_replaced)
            .then(|| self.dialog_placed(frame, window))
            .flatten();
        let requests = frame.vm.requests.as_ref()?;
        let brush = frame.brush;
        let assets = &mut *frame.assets;
        let read = self
            .dialog
            .get_or_insert_with(|| dialog::Dialog::read(assets))
            .as_ref()?;
        let card = read.card(assets, requests, window, talking.as_ref())?;
        let mut out = DrawList::default();
        let mut painter = brush.painter(assets, Source::Campaign);
        card.draw(read.source, &mut painter, &mut out);
        Some(out)
    }

    /// Resolves a free-pointer click on the active HUD (custom replacement HUD
    /// when `assets.replaces_hud()` is active and loads cleanly, otherwise the
    /// stock HUD).
    pub fn click(
        &mut self,
        assets: &mut GuiAssets,
        vm: &crate::vm::ViewModel,
        window: (f32, f32),
        point: [f32; 2],
    ) -> Option<crate::hud_layer::Click> {
        self.event(assets, vm, window, point, crate::bus::UiEventKind::Click)
    }

    /// Resolves a free-pointer click, right click or wheel turn (`kind`) on
    /// the active HUD, as [`OverPlay::click`] does for a click.
    pub fn event(
        &mut self,
        assets: &mut GuiAssets,
        vm: &crate::vm::ViewModel,
        window: (f32, f32),
        point: [f32; 2],
        kind: crate::bus::UiEventKind,
    ) -> Option<crate::hud_layer::Click> {
        self.follow_overrides(assets);
        for surface in [Surface::VehicleLines, Surface::VehicleHud] {
            if let Some(gui) = self.vehicle_layout((assets, surface), vm) {
                let at = crate::hud_layer::in_frame(&gui, window, point);
                if let Some(click) = crate::hud_layer::event_at(&gui, vm, at, kind) {
                    return Some(click);
                }
            }
        }
        if assets.replaces_hud()
            && let Some(gui) = self.custom_surface(assets, Surface::Hud)
        {
            let at = crate::hud_layer::in_frame(&gui, window, point);
            return crate::hud_layer::event_at(&gui, vm, at, kind);
        }
        self.hud.event(assets, vm, window, point, kind)
    }

    /// Whether the active HUD takes a pointer event at `point` (window
    /// pixels), so that a click there does not reach the world.
    pub fn captures(
        &mut self,
        assets: &mut GuiAssets,
        vm: &crate::vm::ViewModel,
        window: (f32, f32),
        point: [f32; 2],
    ) -> bool {
        use crate::bus::UiEventKind;
        let interactive = [
            UiEventKind::Click,
            UiEventKind::RightClick,
            UiEventKind::WheelUp,
            UiEventKind::WheelDown,
        ]
        .into_iter()
        .any(|kind| self.event(assets, vm, window, point, kind).is_some());
        interactive
            || (!assets.replaces_hud() && self.hud.blocks_pointer(assets, vm, window, point))
    }

    /// Everything drawn over play and the screens of the stack, `screens`,
    /// in a window of `window` pixels, under to over: the HUD, the layers
    /// of `UNDER`, the screens, and the layers of `OVER`. Each layer says
    /// when it shows (`Shows`).
    ///
    /// The HUD and what stands with it give way to a conversation, to a
    /// minigame's own HUD and to a fade, as KOTOR's do. So do the status
    /// summaries. A bark gives way to a conversation only. The Hide
    /// interface key hides the HUD, the words floating over creatures, the
    /// transition panel, the arena's line and panel, and barks. The power
    /// wheel still shows while its key is held, so that whoever holds it
    /// sees what they choose. Photo mode hides all of that and the
    /// rest besides the wheel, the screens and its own lines.
    pub fn compose(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
        state: PlayState<'_>,
        screens: Vec<Shown>,
    ) -> Composed {
        self.follow_overrides(frame.assets);
        use crate::screens::hud::LAYOUT as HUD;
        let hud_replaced = frame.assets.replaces_hud();
        let (hud, hud_layout_name) = if hud_replaced {
            if let (Some(gui), Some(_)) = (
                self.custom_surface(frame.assets, Surface::Hud),
                frame.vm.hud.as_ref(),
            ) {
                let (width, height) = gui.frame();
                let scale = fit(window, (width as f32, height as f32)).0;
                let (_, text_size) = physical_window(frame, window);
                let key = CustomCacheKey {
                    window,
                    scale_factor: frame.scale_factor,
                    text_size,
                    game: frame.assets.game,
                    layout_generation: frame.assets.layout_generation(),
                    bus_revision: frame.vm.bus.revision(),
                    brush: frame.brush.steady(),
                    palette: frame.brush.palette,
                };
                let base_list = if let Some((cached_key, cached_list)) =
                    self.custom_cache.get(&Surface::Hud)
                    && cached_key == &key
                {
                    Some(cached_list.clone())
                } else {
                    let vm = frame.vm;
                    let brush = frame.brush.steady();
                    let scale_factor = frame.scale_factor;
                    let built = sized(frame.assets, (window, scale_factor), scale, |assets, _| {
                        let mut list = DrawList::default();
                        let mut painter = brush.painter(assets, Source::Skin);
                        painter.bus = Some(&vm.bus);
                        painter.layout(
                            &gui,
                            &|control| {
                                let mut st = crate::paint::ControlState::default();
                                vm.bus.apply_bindings(control, &mut st);
                                st
                            },
                            &mut list,
                        );
                        Some(list)
                    });
                    if let Some(ref list) = built {
                        self.custom_cache.insert(Surface::Hud, (key, list.clone()));
                    }
                    built
                };
                let vm = frame.vm;
                let brush = frame.brush;
                let scale_factor = frame.scale_factor;
                let layer = base_list.and_then(|mut list| {
                    sized(frame.assets, (window, scale_factor), scale, |assets, _| {
                        crate::hud_layer::append_combat_markers(
                            &crate::hud_layer::CombatMarkers {
                                frame_at: (width, height),
                                vm,
                                assets,
                                source: Source::Skin,
                                window,
                                scale_factor,
                                marked: brush.marks(),
                                include_dot: true,
                                banner: false,
                            },
                            &mut list,
                        );
                        Some(crate::hud_layer::Layer {
                            list,
                            block_at: None,
                        })
                    })
                });
                (layer, "hud")
            } else {
                let fresh;
                let block = match &state.floating {
                    Some(placed) => placed.block,
                    None => {
                        fresh = self.hud.target_overlay(frame, window, None).0;
                        fresh.as_ref()
                    }
                };
                (self.hud.layer(frame, window, false, block), HUD)
            }
        } else {
            let fresh;
            let block = match &state.floating {
                Some(placed) => placed.block,
                None => {
                    fresh = self.hud.target_overlay(frame, window, None).0;
                    fresh.as_ref()
                }
            };
            (self.hud.layer(frame, window, false, block), HUD)
        };
        let covered = state.talking || state.minigame || state.faded;
        let shows = Shows {
            hud: hud.is_some() && !covered,
            hidden: state.hidden || state.seated || state.photo.is_some(),
            display: !state.hidden && state.photo.is_none(),
            in_play: state.photo.is_none(),
            talking: state.talking,
            covered,
        };
        let mut composed = Composed {
            hud: hud.is_some(),
            block_at: hud.as_ref().and_then(|hud| hud.block_at),
            hud_shown: shows.hud && !shows.hidden,
            ..Composed::default()
        };
        let mut layers = Vec::new();
        if composed.hud_shown {
            layers.push((
                LayerRole::Hud,
                HUD_LAYER,
                hud_layout_name,
                hud.map(|hud| hud.list),
            ));
        }
        let mut drawing = Drawing {
            over: self,
            frame,
            window,
            state: &state,
            ok: None,
        };
        let mut drawn = |layers: &mut Vec<_>, list: &[Layer]| {
            for layer in list.iter().filter(|layer| (layer.shows)(&shows)) {
                layers.push((
                    layer.role,
                    layer.screen,
                    layer.layout,
                    (layer.draw)(&mut drawing),
                ));
            }
        };
        drawn(&mut layers, UNDER);
        let mut over = Vec::new();
        drawn(&mut over, OVER);
        composed.ok = drawing.ok;
        composed.layers = named(layers);
        composed.layers.extend(screens);
        composed.layers.extend(named(over));
        composed
    }
}

/// What a frame shows of the layers over play (`OverPlay::compose`).
struct Shows {
    /// KOTOR's HUD was drawn, and no conversation, minigame or fade covers
    /// it.
    hud: bool,
    /// The Hide interface key, the seat of a vehicle or photo mode hides the
    /// interface.
    hidden: bool,
    /// The display of the vehicle that the player sits in shows. Only the Hide
    /// interface key and photo mode hide it.
    display: bool,
    /// Photo mode is off.
    in_play: bool,
    /// The main character is in a cinematic conversation.
    talking: bool,
    /// A conversation, a minigame or a fade covers the view.
    covered: bool,
}

/// What a layer is drawn with (`Layer::draw`).
struct Drawing<'a, 'f, 's> {
    over: &'a mut OverPlay,
    frame: &'a mut Frame<'f>,
    window: (f32, f32),
    state: &'a PlayState<'s>,
    /// The OK of a status summary that waits for it, as drawn
    /// (`Composed::ok`).
    ok: Option<[f32; 4]>,
}

/// Semantic role of each layer in a composed UI frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LayerRole {
    Hud,
    Floaty,
    Under,
    #[default]
    Screen,
    Over,
    Console,
}

/// A layer drawn over play: its role, the module that draws it, the layout it
/// draws (empty for a layer drawn without one), when it shows, and what it draws.
struct Layer {
    role: LayerRole,
    screen: &'static str,
    layout: &'static str,
    shows: fn(&Shows) -> bool,
    draw: fn(&mut Drawing<'_, '_, '_>) -> Option<DrawList>,
}

/// What mods draw about the vehicle that the player sits in (`OverPlay::vehicle_layout`).
fn vehicle_surface(drawing: &mut Drawing<'_, '_, '_>, surface: Surface) -> Option<DrawList> {
    let (assets, vm) = (&*drawing.frame.assets, drawing.frame.vm);
    let gui = drawing.over.vehicle_layout((assets, surface), vm)?;
    let palette = drawing.frame.brush.palette;
    let own = (surface, &*gui, palette);
    drawing.over.replacement(drawing.frame, drawing.window, own)
}

/// The layers between KOTOR's HUD and the screens of the stack, under to
/// over.
const UNDER: &[Layer] = &[
    Layer {
        role: LayerRole::Under,
        screen: HUD_LAYER,
        layout: "vehicle_hud",
        shows: |shows| shows.hud && shows.display,
        draw: |drawing| vehicle_surface(drawing, Surface::VehicleHud),
    },
    Layer {
        role: LayerRole::Under,
        screen: HUD_LAYER,
        layout: crate::vehicle_lines::LAYOUT,
        shows: |shows| shows.hud && shows.display,
        draw: |drawing| vehicle_surface(drawing, Surface::VehicleLines),
    },
    Layer {
        role: LayerRole::Floaty,
        screen: "floaty",
        layout: "",
        shows: |shows| shows.hud && !shows.hidden,
        draw: |drawing| match &drawing.state.floating {
            Some(placed) => placed.words.cloned(),
            None => drawing.over.floaty(drawing.frame, drawing.window),
        },
    },
    Layer {
        role: LayerRole::Under,
        screen: "transition",
        layout: transition::LAYOUT,
        shows: |shows| shows.hud && !shows.hidden,
        draw: |drawing| drawing.over.transition(drawing.frame, drawing.window),
    },
    Layer {
        role: LayerRole::Under,
        screen: "wheel",
        layout: crate::screens::hud::LAYOUT,
        shows: |shows| shows.hud,
        draw: |drawing| drawing.over.hud.wheel(drawing.frame, drawing.window),
    },
    Layer {
        role: LayerRole::Under,
        screen: "arena_line",
        layout: "",
        shows: |shows| shows.hud && !shows.hidden,
        draw: |drawing| drawing.over.arena_line(drawing.frame, drawing.window),
    },
    Layer {
        role: LayerRole::Under,
        screen: "arena_panel",
        layout: "",
        shows: |shows| shows.hud && !shows.hidden,
        draw: |drawing| drawing.over.arena_panel(drawing.frame, drawing.window),
    },
    Layer {
        role: LayerRole::Under,
        screen: "feed",
        layout: "",
        shows: |shows| shows.in_play,
        draw: |drawing| {
            (drawing.frame.vm.camera_feed)
                .then(|| crate::screens::feed::draw(drawing.window, drawing.state.clock))
        },
    },
    Layer {
        role: LayerRole::Under,
        screen: "bark",
        layout: bark::LAYOUT,
        shows: |shows| !shows.talking && !shows.hidden,
        draw: |drawing| drawing.over.bark(drawing.frame, drawing.window),
    },
    Layer {
        role: LayerRole::Under,
        screen: "status_summary",
        layout: status_summary::LAYOUT,
        shows: |shows| shows.in_play && !shows.covered,
        draw: |drawing| {
            let corner = drawing.state.corner;
            let summaries = (drawing.over).summaries(drawing.frame, drawing.window, corner)?;
            drawing.ok = summaries.ok;
            Some(summaries.list)
        },
    },
    Layer {
        role: LayerRole::Under,
        screen: "dialog",
        layout: dialog::LAYOUT,
        shows: |shows| shows.in_play,
        draw: |drawing| drawing.over.dialog(drawing.frame, drawing.window),
    },
    Layer {
        role: LayerRole::Under,
        screen: "dialog",
        layout: dialog::LAYOUT,
        shows: |shows| shows.in_play,
        draw: |drawing| drawing.over.card(drawing.frame, drawing.window),
    },
];

/// The layers over the screens of the stack, under to over: the banner of
/// a break or a ready check, and photo mode's corner lines.
const OVER: &[Layer] = &[
    Layer {
        role: LayerRole::Over,
        screen: HUD_LAYER,
        layout: crate::screens::hud::LAYOUT,
        shows: |shows| shows.in_play,
        draw: |drawing| {
            let banner = (drawing.over.hud).layer(drawing.frame, drawing.window, true, None);
            banner.map(|layer| layer.list)
        },
    },
    Layer {
        role: LayerRole::Over,
        screen: "photo",
        layout: "",
        shows: |_| true,
        draw: |drawing| {
            let lines = drawing.state.photo?;
            let mut painter = drawing.frame.painter(Source::Campaign);
            photo::draw(&mut painter, lines, drawing.window)
        },
    },
];

/// The layers drawn, each named by its role, module and layout.
fn named(layers: Vec<(LayerRole, &'static str, &'static str, Option<DrawList>)>) -> Vec<Shown> {
    layers
        .into_iter()
        .filter_map(|(role, screen, layout, list)| {
            Some(Shown {
                role,
                screen: screen.to_string(),
                layout: layout.to_string(),
                list: list?,
            })
        })
        .collect()
}

/// How play stands in a frame, which decides what `OverPlay::compose`
/// hides.
#[derive(Default)]
pub struct PlayState<'a> {
    /// The main character is in a cinematic conversation.
    pub talking: bool,
    /// A minigame shows, with its own HUD.
    pub minigame: bool,
    /// A fade covers the view, as the black between a cutscene's
    /// conversations does.
    pub faded: bool,
    /// The Hide interface key hid the interface.
    pub hidden: bool,
    /// The player sits in a vehicle. The HUD hides then, because nothing on
    /// it can be used. The vehicle has a display of its own.
    pub seated: bool,
    /// Photo mode's corner lines, while photo mode is on.
    pub photo: Option<&'a photo::Lines>,
    /// The status summaries stand in the window's corner
    /// (`OverPlay::summaries`).
    pub corner: bool,
    /// The stack's clock, which a terminal's camera feed rolls with
    /// (`crate::screens::feed`).
    pub clock: f32,
    /// The floating target block and floating words as the game last
    /// placed them. The game places them again once the camera has moved.
    /// Without them, as in a still frame of the catalogue, they are drawn
    /// afresh.
    pub floating: Option<Floating<'a>>,
}

/// The floating target block and the floating words as last placed
/// (`PlayState::floating`).
pub struct Floating<'a> {
    pub block: Option<&'a DrawList>,
    pub words: Option<&'a DrawList>,
}

/// A frame as `OverPlay::compose` stacks it.
#[derive(Default)]
pub struct Composed {
    /// Its layers, bottom first.
    pub layers: Vec<Shown>,
    /// KOTOR's HUD was drawn, also while something covers or hides it.
    pub hud: bool,
    /// Where the floating target block's quads start in the HUD's layer
    /// (`crate::hud_layer::Layer::block_at`), while the HUD was drawn.
    pub block_at: Option<usize>,
    /// The HUD is shown. Its layer is then the first, and the floating
    /// words, when there are any, the second.
    pub hud_shown: bool,
    /// The OK of a status summary that waits for it, as drawn (window
    /// pixels: left, top, width, height).
    pub ok: Option<[f32; 4]>,
}

/// One layer of a frame: its semantic role, the module that drew it (a screen's,
/// or one drawn over play), the layout it drew (empty for a layer drawn without
/// one), and what it drew.
pub struct Shown {
    pub role: LayerRole,
    pub screen: String,
    pub layout: String,
    pub list: DrawList,
}

/// The conversation's answer to a click. A HUD event (`view:*` or `@hud:*`)
/// does nothing in a conversation.
fn dialog_hit_from(action: crate::bus::UiAction) -> Option<DialogHit> {
    use crate::bus::{DialogAction, UiAction};
    Some(match action {
        UiAction::Dialog(DialogAction::Reply(idx)) => DialogHit::Reply(idx),
        UiAction::Dialog(DialogAction::Skip) => DialogHit::Skip,
        UiAction::Dialog(DialogAction::Leave) => DialogHit::Leave,
        UiAction::Dialog(DialogAction::PageNext) => DialogHit::PageNext,
        UiAction::Dialog(DialogAction::PagePrev) => DialogHit::PagePrev,
        UiAction::ModInput { mod_id, input_id } => DialogHit::ModInput { mod_id, input_id },
        UiAction::View { .. } | UiAction::Hud(_) => return None,
    })
}
