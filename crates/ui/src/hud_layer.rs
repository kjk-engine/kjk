//! KOTOR's HUD and the power wheel over play, drawn from the view model
//! alone. The game draws them each frame, and the catalogue draws them from
//! a story (docs/UI-CATALOGUE.md, "UI catalogue"). `Hud` keeps the HUD's layout as
//! read and placed, and the part of the HUD that seldom changes, so that a
//! frame of play draws only what moved. A new `Hud` draws what one kept
//! over many frames draws. `crate::over_play` draws it with the rest of
//! what stands over play.

use std::sync::Arc;

use fmt_odyssey::gui::{Gui, Kind};

use crate::assets::GuiAssets;
use crate::draw::{DrawList, Mark, Quad, Sizing, Textures, fit};
use crate::screens::hud;
use crate::skin::Source;
use crate::vm::ViewModel;

/// What one frame of the HUD is drawn with besides the HUD's own layout.
pub struct Frame<'a> {
    pub assets: &'a mut GuiAssets,
    pub vm: &'a ViewModel,
    /// The palette, the pulse and the marks of the stack's painters
    /// (`crate::screen::Stack::brush`).
    pub brush: crate::paint::Brush,
    /// The display's physical pixels to each of the window's logical
    /// pixels.
    pub scale_factor: f32,
    /// How many times the game's settings changed in `vm.settings`. The
    /// HUD reads settings such as "Hide Quick Menu Buttons" and the Text
    /// size, so any change of a setting draws it again.
    pub settings: u32,
}

impl Frame<'_> {
    /// A painter of the frame's brush for a layout read from `source`.
    pub fn painter(&mut self, source: Source) -> crate::paint::Painter<'_> {
        self.brush.painter(self.assets, source)
    }
}

/// KOTOR's HUD layout, once read, and the HUD as last drawn.
#[derive(Default)]
pub struct Hud {
    /// KOTOR's HUD layout, once read (none: it does not read), where it was
    /// read from, and whether it is the game's own rather than a mod's.
    layout: Option<Option<(Gui, Source, bool)>>,
    /// Whether kjk's overrides of the layouts were on when it was read.
    overrides: bool,
    /// Asset layout generation when the HUD layout was read (`GuiAssets::layout_generation`).
    layout_generation: u64,
    /// The layout as last placed, with what it was placed from (`Hud::gui`).
    placed: Option<(Placed, PlacedHud)>,
    /// The HUD as last drawn, and its banner, with what they were drawn
    /// from (`Hud::layer`).
    drawn: [Option<(Drawn, Kept)>; 2],
    /// What the floating target block keeps from frame to frame.
    pub float: hud::FloatHold,
}

/// The HUD's layer of one frame, and where the floating target block's
/// quads start in it (`Hud::layer`).
pub struct Layer {
    pub list: DrawList,
    pub block_at: Option<usize>,
}

/// KOTOR's HUD layout placed for a window (`Hud::gui`).
#[derive(Clone)]
pub struct PlacedHud {
    pub gui: Arc<Gui>,
    /// Where the layout was read from.
    pub source: Source,
    /// How much the layout was stretched down (`hud::place`).
    pub stretch: f32,
    /// How many window pixels a pixel of the layout's frame takes
    /// (`hud::place` fits the frame to the window at kjk's scale).
    pub scale: f32,
}

impl PlacedHud {
    /// `draw` with the sizes of text and borders of the HUD as placed
    /// (`sized`), for a window of `window` pixels.
    fn sized<T>(
        &self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
        draw: impl FnOnce(&mut GuiAssets, Sizing) -> Option<T>,
    ) -> Option<T> {
        sized(frame.assets, (window, frame.scale_factor), self.scale, draw)
    }
}

/// What a click on the HUD is on.
pub enum Click {
    /// A companion's pazaak icon (`hud::watch_at`), by its body.
    Watch(u32),
    /// A companion's portrait (`hud::portrait_at`), by its body.
    Portrait(u32),
    /// The minimap (`hud::minimap_at`): the map page.
    Map,
    /// The solo mode button (`hud::solo_at`): the end of solo mode.
    Solo,
    /// A mod button with `on_press = "<sim_mod_id>:<input_id>"` on the HUD.
    ModInput { mod_id: String, input_id: String },
}

/// What KOTOR's HUD layout is placed from (`Hud::gui`), besides the layout
/// itself.
#[derive(PartialEq)]
struct Placed {
    window: (f32, f32),
    /// Whether the HUD's pictures keep their shape (`Hud::pictures`).
    pictures: bool,
    /// The Interface option "Target block at the top centre" is on.
    target_top: bool,
    /// The player plays with a controller, so the action slots stand in a
    /// cross (`hud::bar_cross`).
    cross: bool,
    /// How many action slots the HUD shows. The frame round the row is as
    /// wide as they are (`hud::bar_extra`).
    slots: usize,
    /// Which of the Form slot and the feat slot the HUD shows, inside the
    /// frame after the slots (`hud::EXTRA`).
    extras: [bool; 2],
    /// How many party portraits the HUD shows (`hud::portraits_extra`).
    portraits: usize,
}

/// KOTOR's HUD as kept between frames (`Hud::kept`): all of it but what
/// changes on most frames, which `Hud::layer` adds to a copy each frame.
struct Kept {
    /// The HUD without its minimap and its duel bars, with what pulses at
    /// full alpha.
    out: DrawList,
    /// Which of `out`'s quads pulse (`crate::paint::Painter::pulses`).
    pulses: Vec<std::ops::Range<usize>>,
    /// Where in `out`'s quads the minimap's arrow goes (its picture goes
    /// before them all), and where the duel bars go.
    arrow_at: usize,
    duel_at: usize,
}

/// The parts of the HUD drawn afresh each frame (`Hud::moving`).
#[derive(Default)]
struct Moving {
    /// The minimap's picture, under the layout, and its arrow, over it.
    under: Vec<Quad>,
    arrow: Option<Quad>,
    duel: Vec<Quad>,
    badges: Vec<Quad>,
}

/// All the kept part of KOTOR's HUD is drawn from (`Hud::layer`): the
/// view-model's parts it reads, the window, the palette, the campaign and
/// how often the module's art was let go. The same again, it draws the same.
#[derive(PartialEq)]
struct Drawn {
    window: (f32, f32),
    scale_factor: f32,
    /// Whether the HUD's pictures keep their shape (`Hud::pictures`).
    pictures: bool,
    /// The HUD's view without what `Hud::moving` draws: the main
    /// character's place and turn on the minimap, and how full the duel
    /// bars are.
    hud: Option<crate::vm::HudView>,
    party: Vec<crate::vm::MemberView>,
    /// The target as the HUD drawn under the floating block shows it: its
    /// menu point left out, as the block is drawn afresh each frame
    /// (`Hud::target_block`).
    target: Option<crate::vm::TargetView>,
    /// The Interface option "Target block at the top centre" is on.
    target_top: bool,
    /// How many times the settings had changed (`Frame::settings`).
    settings: u32,
    calls: crate::vm::CallsView,
    requests: Option<crate::vm::RequestsView>,
    crosshair: bool,
    /// The frame's brush with what pulses at full alpha (`Kept::pulses`).
    brush: crate::paint::Brush,
    game: vfs::Game,
    released: u32,
    layout_generation: u64,
    /// `Some(vm.bus.revision())` when the HUD layout has at least one `bind_*`
    /// control; `None` for vanilla/unbound HUDs so unrelated bus updates never
    /// invalidate the HUD cache.
    bus_revision: Option<u64>,
}

/// `draw` with KOTOR 2's sizes of text and borders, in the display's
/// physical pixels (`crate::draw::Sizing::at`), for a layer drawn `scale`
/// window pixels to each of its own pixels in a window of `window` pixels,
/// on a display of `scale_factor` physical pixels to each logical one. The
/// textures hold that sizing while `draw` runs, with the font letter the
/// stack set, and `draw` is given it too. The fonts, the painter's borders
/// and a list's rows all read it. The sizing the textures had before is put
/// back afterwards.
pub fn sized<T>(
    assets: &mut GuiAssets,
    (window, scale_factor): ((f32, f32), f32),
    scale: f32,
    draw: impl FnOnce(&mut GuiAssets, Sizing) -> Option<T>,
) -> Option<T> {
    let before = assets.sizing();
    let sizing = before.at(window, scale_factor, scale);
    assets.set_sizing(sizing);
    let drawn = draw(assets, sizing);
    assets.set_sizing(before);
    drawn
}

/// `point` (window pixels) in the pixels of `gui`'s frame, fitted to a
/// window of `window` pixels as `hud::place` fits the HUD.
pub(crate) fn in_frame(gui: &Gui, window: (f32, f32), point: [f32; 2]) -> [f32; 2] {
    let (width, height) = gui.frame();
    let (scale, [left, top]) = fit(window, (width as f32, height as f32));
    [(point[0] - left) / scale, (point[1] - top) / scale]
}

/// Unified reverse-draw-order hit-test over `gui` (children over parents, later
/// siblings over earlier). Skips hidden controls (including their descendants),
/// disabled controls, and points outside the root frame or any clipping
/// ancestor, and evaluates both [`crate::components::hit_test`] and declarative
/// `on_press` actions into a typed [`crate::bus::UiAction`].
pub(crate) fn hit_test_gui(
    gui: &Gui,
    bus: &crate::bus::UiDataBus,
    point: [f32; 2],
) -> Option<crate::bus::UiAction> {
    let local = [
        point[0] - gui.extent.left as f32,
        point[1] - gui.extent.top as f32,
    ];
    let (frame_w, frame_h) = gui.frame();
    if point[0] < 0.0 || point[1] < 0.0 || point[0] > frame_w as f32 || point[1] > frame_h as f32 {
        return None;
    }
    hit_test_controls(&gui.controls, bus, local)
}

fn hit_test_controls(
    controls: &[fmt_odyssey::gui::Control],
    bus: &crate::bus::UiDataBus,
    local: [f32; 2],
) -> Option<crate::bus::UiAction> {
    for control in controls.iter().rev() {
        let mut st = crate::paint::ControlState::default();
        bus.apply_bindings(control, &mut st);
        if st.hidden {
            continue;
        }
        if let Some(hit) = hit_test_controls(&control.children, bus, local) {
            return Some(hit);
        }
        if st.disabled {
            continue;
        }
        if let Some(action) = crate::components::hit_test(control, bus, local)
            && let Some(parsed) = crate::bus::parse_ui_action(&action)
        {
            return Some(parsed);
        }
        let [left, top, width, height] = crate::paint::rect_of(control);
        let inside = width > 0.0
            && height > 0.0
            && (left..=left + width).contains(&local[0])
            && (top..=top + height).contains(&local[1]);
        if inside
            && let Some(spec) = control.own.on_press.as_deref()
            && let Some(parsed) = crate::bus::parse_ui_action(spec)
        {
            return Some(parsed);
        }
    }
    None
}

/// Topmost visible, enabled control or component in `gui` carrying a mod
/// `<mod_id>:<input_id>` action at `point` (in `gui`'s frame coordinates).
pub(crate) fn mod_input_at(gui: &Gui, vm: &ViewModel, point: [f32; 2]) -> Option<(String, String)> {
    match hit_test_gui(gui, &vm.bus, point)? {
        crate::bus::UiAction::ModInput { mod_id, input_id } => Some((mod_id, input_id)),
        crate::bus::UiAction::Dialog(_) => None,
    }
}

/// Inputs for drawing combat markers into a HUD draw list.
pub(crate) struct CombatMarkers<'a> {
    pub frame_at: (i32, i32),
    pub vm: &'a ViewModel,
    pub assets: &'a GuiAssets,
    pub source: Source,
    pub window: (f32, f32),
    pub scale_factor: f32,
    pub marked: bool,
    pub include_dot: bool,
    pub banner: bool,
}

/// Draws the combat markers (optional crosshair dot, blaster reticle, hit
/// marker, block arcs, and perfect-block ring) into `out` in `frame_at`'s
/// layout coordinates. Shared by both the stock HUD and replacement mod HUDs.
pub(crate) fn append_combat_markers(markers: &CombatMarkers<'_>, out: &mut DrawList) {
    let CombatMarkers {
        frame_at,
        vm,
        assets,
        source,
        window,
        scale_factor,
        marked,
        include_dot,
        banner,
    } = *markers;
    let recoloured = crate::draw::Textures::recoloured(assets, source);
    let tint = crate::skin::interface_colour_with(assets.tokens(), recoloured);
    let scale = fit(window, (frame_at.0 as f32, frame_at.1 as f32)).0;
    let pixel = 1.0 / (scale * scale_factor).max(f32::EPSILON);

    let drawn = |tag: &str, quads: Vec<Quad>, out: &mut DrawList| {
        if marked {
            out.marks.extend(Mark::drawn(tag, Kind::Label, &quads));
        }
        out.quads.extend(quads);
    };

    if include_dot && !banner && dot_shown(vm) {
        out.quads
            .extend(hud::dot(frame_at, hud::DOT_RADIUS, pixel, tint));
    }

    let crosshair = vm.crosshair && !banner;
    if crosshair {
        use hud::{MIN_GAP, block_arcs, gap_px, hitmarker, reticle};
        let height = frame_at.1 as f32;
        let gap = vm.reticle.map_or(MIN_GAP * height / 1080.0, |shown| {
            gap_px(shown.cone, shown.fov, height)
        });
        // While the main character blocks with targeted blocks on, the arcs of
        // targeted blocks take the crosshair's place.
        if let (Some(shown), None) = (vm.reticle, vm.block_reticle) {
            let quads = reticle(frame_at, shown.family, gap, pixel, tint);
            drawn("RETICLE", quads, out);
        }
        // A landed shot's mark about it.
        if let Some((mark, age_ms)) = vm.hitmark {
            drawn("HIT_MARKER", hitmarker(frame_at, mark, gap, age_ms), out);
        }
        if let Some(view) = vm.block_reticle {
            drawn("BLOCK_ARCS", block_arcs(frame_at, view), out);
        }
    }
    // The perfect block mark, as a ring wherever no arcs show it: also
    // while the crosshair is down, as it is under a side camera.
    let arcs = crosshair && vm.block_reticle.is_some();
    if vm.perfect_mark && !arcs && !banner {
        drawn("PERFECT_BLOCK", hud::perfect_ring(frame_at), out);
    }
}

/// Whether the Interface option "Target block at the top centre" is on. Off,
/// the block floats over the target as KOTOR 2's does (`Hud::target_block`).
pub fn target_top(vm: &ViewModel) -> bool {
    crate::draw::kjk_option(&vm.settings, crate::draw::TARGET_TOP)
}

/// Whether the HUD draws its crosshair dot (`hud::crosshair`). A blaster
/// draws its own crosshair instead. The Reticle page hides it for what the
/// character uses (`ViewModel::dot_hidden`, `ViewModel::melee_out`). While
/// the main character blocks with targeted blocks on, the arcs of targeted
/// blocks take the dot's place. The HUD's redraw key (`Drawn::crosshair`)
/// holds this value, so the HUD is drawn again when it changes.
pub fn dot_shown(vm: &ViewModel) -> bool {
    vm.crosshair
        && !vm.dot_hidden
        && vm.reticle.is_none()
        && vm.block_reticle.is_none()
        && !vm.melee_out
}

impl Hud {
    /// KOTOR's HUD layout as read, where it was read from, and whether it
    /// is the game's own, once `Hud::gui` has read it and when it reads.
    pub fn layout(&self) -> Option<&(Gui, Source, bool)> {
        self.layout.as_ref()?.as_ref()
    }

    /// Whether the HUD's pictures keep their shape (`hud::place`): the HUD
    /// is the game's own layout, not a mod's, and "Maintain image aspect
    /// ratio" is on. False while the HUD has not been read.
    fn pictures(&self, vm: &ViewModel) -> bool {
        let own = matches!(self.layout, Some(Some((_, _, true))));
        own && crate::draw::image_aspect(&vm.settings)
    }

    /// KOTOR's HUD layout placed for a window of `window` pixels, when it
    /// reads. The placed layout is kept and shared until the window, the
    /// pictures' shape (`Hud::pictures`) or the target block's place
    /// (`target_top`) changes. A caller that changes the layout clones it
    /// first.
    pub fn gui(
        &mut self,
        assets: &mut GuiAssets,
        vm: &ViewModel,
        window: (f32, f32),
    ) -> Option<PlacedHud> {
        use hud::{LAYOUT, backed, known, place};
        if self.overrides != assets.overrides()
            || self.layout_generation != assets.layout_generation()
        {
            self.layout = None;
        }
        if self.layout.is_none() {
            self.overrides = assets.overrides();
            self.layout_generation = assets.layout_generation();
            let read = assets.screen_layout(LAYOUT).ok().map(|(mut gui, source)| {
                let own = !crate::assets::Assets::layout_is_mod(assets, LAYOUT, source);
                if !own && let Ok(stock) = assets.stock_screen_layout(LAYOUT) {
                    known(&mut gui, &stock);
                }
                if let Ok(campaign) = assets.layout(LAYOUT) {
                    backed(&mut gui, &campaign);
                }
                (gui, source, own)
            });
            self.layout = Some(read);
            // A layout placed before this one was read is another layout's.
            self.placed = None;
        }
        let from = Placed {
            window,
            pictures: self.pictures(vm),
            target_top: target_top(vm),
            cross: vm.pad_playing,
            slots: vm.hud.as_ref().map_or(0, |hud| hud.bar.len()),
            extras: (vm.hud.as_ref())
                .map_or([false; 2], |hud| hud.extra().map(|slot| slot.is_some())),
            portraits: vm.party.len().clamp(3, 6),
        };
        let (layout, source, _) = self.layout()?;
        if let Some((last, placed)) = &self.placed
            && *last == from
        {
            return Some(placed.clone());
        }
        let (mut gui, source) = (layout.clone(), *source);
        let stretch = place(&mut gui, window, from.pictures);
        if from.target_top {
            hud::to_top(&mut gui);
        }
        hud::bar_extra(&mut gui, from.slots, from.extras);
        hud::portraits_extra(&mut gui, from.portraits);
        hud::solo_beside_portrait(&mut gui);
        if from.cross {
            hud::bar_cross(&mut gui);
        }
        let (width, height) = gui.frame();
        let placed = PlacedHud {
            gui: Arc::new(gui),
            source,
            stretch,
            scale: fit(window, (width as f32, height as f32)).0,
        };
        self.placed = Some((from, placed.clone()));
        Some(placed)
    }

    /// What the click at `point` (window pixels) on the HUD is on, if
    /// anything.
    pub fn click(
        &mut self,
        assets: &mut GuiAssets,
        vm: &ViewModel,
        window: (f32, f32),
        point: [f32; 2],
    ) -> Option<Click> {
        let gui = self.gui(assets, vm, window)?.gui;
        let at = in_frame(&gui, window, point);
        hud::watch_at(&gui, vm, at)
            .map(Click::Watch)
            .or_else(|| hud::portrait_at(&gui, vm, at).map(Click::Portrait))
            .or_else(|| hud::minimap_at(&gui, vm, at).then_some(Click::Map))
            .or_else(|| hud::solo_at(&gui, vm, at).then_some(Click::Solo))
            .or_else(|| {
                mod_input_at(&gui, vm, at)
                    .map(|(mod_id, input_id)| Click::ModInput { mod_id, input_id })
            })
    }

    /// The floating target block for a window of `window` pixels, drawn
    /// afresh each frame over the HUD as KOTOR 2 moves it (`hud::floated`),
    /// while there is a target and the block is not at the top centre. The
    /// HUD under it leaves the block out. `pointer` is the free pointer
    /// (window pixels). The game calls this once a frame, which
    /// `hud::FloatHold` counts on.
    pub fn target_block(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
        pointer: Option<[f32; 2]>,
    ) -> Option<DrawList> {
        if target_top(frame.vm) {
            return None;
        }
        let Some(target) = frame.vm.target.clone() else {
            self.float.point(None, pointer);
            return None;
        };
        let placed = self.gui(frame.assets, frame.vm, window)?;
        // Its own copy: the block is moved in it and the rest is dropped.
        let mut gui = Gui::clone(&placed.gui);
        let (vm, brush, source) = (frame.vm, frame.brush, placed.source);
        let float = &mut self.float;
        placed.sized(frame, window, |assets, sizing| {
            hud::floated(&mut gui, &target, sizing.pixel, float);
            let pointer = pointer.map(|point| in_frame(&gui, window, point));
            float.point(Some((&gui, &target)), pointer);
            gui.controls.retain(|control| hud::in_block(&control.tag));
            let mut out = DrawList::default();
            let mut painter = brush.painter(assets, source);
            painter.bus = Some(&vm.bus);
            painter.layout(&gui, &|control| hud::state(control, vm), &mut out);
            hud::target_cycle(&gui, vm, &mut painter, &mut out);
            Some(out)
        })
    }

    /// The reticle round the target for a window of `window` pixels, in the
    /// HUD's frame as placed for the window (`hud::interaction_reticle`), while
    /// there is a target in sight that is not hostile, or a hostile one while
    /// the Reticle option "Reticle on enemies" is on or the player
    /// is locked on to it. It is the campaign's own reticle texture: a ring in
    /// KOTOR 1, a square with a gap in each side in KOTOR 2, red on a foe. A
    /// foe's is drawn in the style of the Reticle option "Enemy reticle style"
    /// (`hud::styled_reticle`). It shows whether the target block floats or
    /// stands at the top centre.
    pub fn target_reticle(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Vec<Quad> {
        use crate::draw::Textures;
        // The target's reticle, and the one of the enemy before fading out
        // where it last stood (`ViewModel::reticle_fading`), with or without
        // a target now.
        let drawn: Vec<(crate::vm::TargetReticle, bool)> = (frame.vm.target.as_ref())
            .and_then(|target| Some((target.reticle?, target.hostile)))
            .into_iter()
            .chain(frame.vm.reticle_fading.map(|reticle| (reticle, true)))
            .collect();
        if drawn.is_empty() {
            return Vec::new();
        }
        let Some(placed) = self.gui(frame.assets, frame.vm, window) else {
            return Vec::new();
        };
        let (brush, source) = (frame.brush, placed.source);
        let game = frame.assets.game;
        let textures: Vec<_> = drawn
            .iter()
            .filter_map(|(reticle, hostile)| {
                let name = hud::interaction_reticle_texture(game, *hostile);
                let texture = frame.assets.texture(Source::Campaign, name)?;
                Some((*reticle, texture, frame.assets.additive(texture)))
            })
            .collect();
        // The Dot style's smooth disc and ring.
        let smooth = frame
            .assets
            .texture(Source::Campaign, crate::icons::DISC)
            .zip(frame.assets.texture(Source::Campaign, crate::icons::RING));
        let gui_frame = placed.gui.frame();
        placed
            .sized(frame, window, |assets, sizing| {
                let tint = brush.painter(assets, source).interface_colour();
                Some(
                    textures
                        .iter()
                        .flat_map(|&(reticle, texture, additive)| {
                            hud::styled_reticle(
                                gui_frame,
                                reticle,
                                (texture, additive),
                                smooth,
                                sizing.pixel,
                                tint,
                            )
                        })
                        .collect(),
                )
            })
            .unwrap_or_else(Vec::new)
    }

    /// The small arrow near the side of the screen that points to the target
    /// while it is off the screen (`hud::offscreen_arrow`), for a window of
    /// `window` pixels, in the HUD's frame as placed for the window. The game
    /// fills `TargetView::arrow` only while the Reticle Settings page shows
    /// the arrow for this kind of target. The arrow is drawn in the UI's own
    /// colours, at the interaction reticle's opacity (`hud::reticle_ink`):
    /// the interface colour (`skin::interface_colour`) for a target that is
    /// not hostile, and the red of a hostile target's name and bar
    /// (`hud::HOSTILE`) for an enemy, as the target glow has them. The chevron
    /// is kjk's own smooth texture (`icons::chevron_icon`).
    /// The arrow never covers a piece of the HUD: each counts as part of
    /// the screen's edge (`hud::arrow_clear_of`), as the HUD was last drawn.
    pub fn target_arrow(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<Quad> {
        use crate::draw::Textures;
        let target = frame.vm.target.as_ref()?;
        let (arrow, hostile) = (target.arrow?, target.hostile);
        let placed = self.gui(frame.assets, frame.vm, window)?;
        let name = hud::interaction_reticle_texture(frame.assets.game, hostile);
        let reticle = frame.assets.texture(Source::Campaign, name)?;
        // The UI's own colours, as the target glow has them: the interface
        // colour on a target that is not hostile, the red of a hostile
        // target's name and bar on an enemy, at the reticle's opacity. Drawn
        // as the HUD is, not added, so it keeps that colour over any ground.
        let opacity = frame.assets.pixels(reticle).and_then(hud::reticle_ink)?[3];
        let [red, green, blue] = if hostile {
            hud::HOSTILE
        } else {
            crate::skin::interface_colour(frame.assets.game != vfs::Game::Kotor2)
        };
        let ink = [red, green, blue, opacity];
        let additive = false;
        let chevron = frame
            .assets
            .texture(Source::Campaign, crate::icons::CHEVRON)?;
        let frame_size = placed.gui.frame();
        let quad = hud::offscreen_arrow(frame_size, arrow, chevron, ink, additive);
        // The HUD as last drawn: its pieces count as the screen's edge.
        let edges = self.drawn[0].as_ref().map_or_else(Vec::new, |(_, kept)| {
            hud::hud_edges(&kept.out.quads, frame_size)
        });
        Some(hud::arrow_clear_of(quad, &edges, frame_size))
    }

    /// The interaction reticle, the off-screen arrow and the floating target
    /// block for a window of `window` pixels, drawn afresh each frame
    /// (`Hud::target_reticle`, `Hud::target_arrow` and `Hud::target_block`),
    /// plus whether the target block itself floated.
    pub fn target_overlay(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
        pointer: Option<[f32; 2]>,
    ) -> (Option<DrawList>, bool) {
        let mut under: Vec<Quad> = self.target_reticle(frame, window).into_iter().collect();
        under.extend(self.target_arrow(frame, window));
        let floats = self.target_block(frame, window, pointer);
        let floating = floats.is_some();
        // The reticle round the target and the arrow lie under the block.
        let combined = match (under.is_empty(), floats) {
            (false, Some(mut block)) => {
                block.quads.splice(0..0, under);
                Some(block)
            }
            (false, None) => Some(DrawList {
                quads: under,
                ..DrawList::default()
            }),
            (true, block) => block,
        };
        (combined, floating)
    }

    /// The power wheel for a window of `window` pixels, in the frame of the
    /// HUD's layout as placed for the window, while the wheel is open
    /// (`crate::screens::wheel`).
    pub fn wheel(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<DrawList> {
        let wheel = frame.vm.wheel.clone()?;
        let placed = self.gui(frame.assets, frame.vm, window)?;
        let brush = frame.brush;
        placed.sized(frame, window, |assets, sizing| {
            let mut painter = brush.painter(assets, placed.source);
            Some(crate::screens::wheel::draw(
                &placed.gui,
                &wheel,
                sizing.pixel,
                &mut painter,
            ))
        })
    }

    /// KOTOR's HUD for a window of `window` pixels, when the game is in
    /// play and its layout reads; with `banner`, only its banner (a break, a
    /// ready check: `hud::banner`), when there is one. `block` is the
    /// floating target block as last placed (`Hud::target_block`), which
    /// the HUD holds among its quads at `Layer::block_at`.
    pub fn layer(
        &mut self,
        frame: &mut Frame<'_>,
        window: (f32, f32),
        banner: bool,
        block: Option<&DrawList>,
    ) -> Option<Layer> {
        if banner {
            frame.vm.calls.banner.as_ref()?;
        } else {
            frame.vm.hud.as_ref()?;
        }
        let vm = frame.vm;
        let has_bindings = self
            .gui(frame.assets, vm, window)
            .is_some_and(|placed| crate::bus::gui_has_bindings(&placed.gui));
        let from = Drawn {
            window,
            scale_factor: frame.scale_factor,
            pictures: self.pictures(vm),
            hud: vm.hud.clone().map(|hud| crate::vm::HudView {
                minimap: hud.minimap.map(|minimap| crate::vm::MinimapView {
                    at: [0.0; 2],
                    spin: 0.0,
                    ..minimap
                }),
                duel: hud.duel.map(|_| crate::vm::DuelBars::default()),
                ..hud
            }),
            party: vm.party.clone(),
            target: vm.target.clone().map(|target| crate::vm::TargetView {
                point: None,
                reticle: None,
                arrow: None,
                ..target
            }),
            target_top: target_top(vm),
            settings: frame.settings,
            calls: vm.calls.clone(),
            requests: vm.requests.clone(),
            crosshair: dot_shown(vm),
            brush: frame.brush.steady(),
            game: frame.assets.game,
            released: frame.assets.released(),
            layout_generation: frame.assets.layout_generation(),
            bus_revision: has_bindings.then(|| vm.bus.revision()),
        };
        let at = usize::from(banner);
        if !matches!(&self.drawn[at], Some((last, _)) if *last == from) {
            let kept = self.kept(frame, window, banner)?;
            self.drawn[at] = Some((from, kept));
        }
        let moving = if banner {
            Moving::default()
        } else {
            self.moving(frame, window).unwrap_or(Moving::default())
        };
        let (_, kept) = self.drawn[at].as_ref()?;
        // The kept quads with this frame's among them, in the order one
        // drawing of the whole HUD gives.
        let (arrow_at, duel_at) = (kept.arrow_at, kept.duel_at);
        let arrows = usize::from(moving.arrow.is_some());
        let added = moving.under.len() + arrows + moving.duel.len() + moving.badges.len();
        let mut quads = Vec::with_capacity(kept.out.quads.len() + added);
        quads.extend_from_slice(&moving.under);
        quads.extend_from_slice(&kept.out.quads[..arrow_at]);
        quads.extend(moving.arrow);
        quads.extend_from_slice(&kept.out.quads[arrow_at..duel_at]);
        quads.extend_from_slice(&moving.duel);
        quads.extend_from_slice(&kept.out.quads[duel_at..]);
        quads.extend_from_slice(&moving.badges);
        // What pulses was drawn at full alpha: this frame's pulse dims it.
        for range in &kept.pulses {
            let mut moved = moving.under.len();
            if range.start >= arrow_at {
                moved += arrows;
            }
            if range.start >= duel_at {
                moved += moving.duel.len();
            }
            for quad in &mut quads[range.start + moved..range.end + moved] {
                quad.color[3] *= frame.brush.pulsing();
            }
        }
        let mut out = DrawList {
            size: kept.out.size,
            fill: kept.out.fill,
            left: kept.out.left,
            centre: None,
            quads,
            wide: kept.out.wide.clone(),
            sized: kept.out.sized.clone(),
            marks: kept.out.marks.clone(),
            glass: None,
        };
        let mut block_at = None;
        if !banner {
            // The floating target block as last placed. The game places it
            // again once the camera has moved, and finds it here.
            block_at = Some(out.quads.len());
            if let Some(block) = block {
                out.quads.extend(block.quads.iter().cloned());
                out.marks.extend(block.marks.iter().cloned());
            }
        }
        // A blaster's reticle over the HUD as kept: its gap changes as it
        // fires, the HUD under it seldom. Placed in the HUD's frame as placed
        // (`hud::place` fits it to the window).
        if let Some((gui, source, _)) = self.layout() {
            let frame_at = hud::fitted(gui, window);
            append_combat_markers(
                &CombatMarkers {
                    frame_at,
                    vm,
                    assets: frame.assets,
                    source: *source,
                    window,
                    scale_factor: frame.scale_factor,
                    marked: frame.brush.marks(),
                    include_dot: false,
                    banner,
                },
                &mut out,
            );
        }
        Some(Layer {
            list: out,
            block_at,
        })
    }

    /// The minimap and the duel bars for a window of `window` pixels, as
    /// this frame's view has them. They change on most frames of play, so
    /// `Hud::layer` draws them each frame and keeps the rest of the HUD.
    fn moving(&mut self, frame: &mut Frame<'_>, window: (f32, f32)) -> Option<Moving> {
        let shown = frame.vm.hud.as_ref()?;
        if shown.minimap.is_none() && shown.duel.is_none() && frame.vm.badges.is_empty() {
            return None;
        }
        let placed = self.gui(frame.assets, frame.vm, window)?;
        let (gui, source, stretch) = (&placed.gui, placed.source, placed.stretch);
        let (vm, brush) = (frame.vm, frame.brush);
        placed.sized(frame, window, |assets, _| {
            let shown = vm.hud.as_ref()?;
            // The minimap's picture under the layout (its border), the arrow over.
            let minimap = shown
                .minimap
                .as_ref()
                .and_then(|view| hud::minimap(gui, view, stretch, assets, source));
            let (mut duel, mut badges) = (DrawList::default(), DrawList::default());
            let mut painter = brush.painter(assets, source);
            if shown.duel.is_some()
                && let Some(art) = hud::BarArt::vitality(gui, &mut painter)
            {
                hud::duel_bars(gui, vm, art, stretch, &mut duel);
            }
            hud::badges(gui, vm, &mut painter, &mut badges);
            Some(Moving {
                under: minimap.iter().flat_map(hud::Minimap::under).collect(),
                arrow: minimap.and_then(|minimap| minimap.arrow),
                duel: duel.quads,
                badges: badges.quads,
            })
        })
    }

    /// The kept part of KOTOR's HUD drawn afresh (`Hud::layer`): all but
    /// its minimap and its duel bars (`Hud::moving`), with what pulses in it
    /// at full alpha. Its text and borders are KOTOR 2's size in the
    /// display's physical pixels (`sized`). Its pieces stand where KOTOR 2
    /// places them (`hud::place`). The target block is left out while it
    /// floats (`Hud::target_block`), and stands at the top centre with the
    /// Interface option "Target block at the top centre" on (`hud::to_top`).
    fn kept(&mut self, frame: &mut Frame<'_>, window: (f32, f32), banner: bool) -> Option<Kept> {
        let placed = self.gui(frame.assets, frame.vm, window)?;
        let (gui, source) = (&placed.gui, placed.source);
        let (vm, brush) = (frame.vm, frame.brush.steady());
        // The floating target block is drawn on its own (`Hud::target_block`).
        let floating = !target_top(vm);
        placed.sized(frame, window, |assets, sizing| {
            let mut out = DrawList::default();
            let mut painter = brush.painter(assets, source);
            painter.bus = Some(&vm.bus);
            painter.layout(
                gui,
                &|control| {
                    if banner {
                        hud::banner(control, vm)
                    } else if floating && hud::in_block(&control.tag) {
                        crate::paint::ControlState {
                            hidden: true,
                            ..crate::paint::ControlState::default()
                        }
                    } else {
                        let mut state = hud::state(control, vm);
                        vm.bus.apply_bindings(control, &mut state);
                        state
                    }
                },
                &mut out,
            );
            let arrow_at = out.quads.len();
            if !banner {
                hud::effects(gui, vm, &mut painter, &mut out);
                hud::busy(gui, vm, &mut painter, &mut out);
                hud::players(gui, vm, &mut painter, &mut out);
                hud::action_keys(gui, vm, &mut painter, &mut out);
                if !floating {
                    hud::target_cycle(gui, vm, &mut painter, &mut out);
                }
            }
            let duel_at = out.quads.len();
            if dot_shown(vm) {
                out.quads.extend(hud::crosshair(
                    gui,
                    sizing.pixel,
                    painter.interface_colour(),
                ));
            }
            let pulses = std::mem::take(&mut painter.pulses);
            Some(Kept {
                out,
                pulses,
                arrow_at,
                duel_at,
            })
        })
    }
}
