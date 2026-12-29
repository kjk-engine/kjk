//! KOTOR's HUD (`mipc28x6`, KOTOR 2's `mipc28x6_p` with the skin), drawn
//! under the screens in play and not a screen: nothing on it takes the
//! focus. It is placed as KOTOR 2 places it on any window (`place`): the
//! layout is stretched to the window, and then each control is narrowed
//! towards the window's side it stands on, so that it keeps its shape.
//!
//! It shows the player's portrait, vitality and Force bars (the Force bar
//! only for a character with Force points), the action slots (a slot's
//! frame, the action's icon and uses left in the square inside it), the
//! menu buttons, the level-up mark over each portrait whose member may take
//! a level (`MemberView::may_level`), and the status icons (journal, credits, experience,
//! items received and lost, alignment shifts) a moment after a status
//! summary told them (`HudView::lit`).
//! The companions show beside the portrait, each its portrait and bars;
//! a click on one makes it lead (`portrait_at`).
//! The target block (its name, a creature's vitality, up to three
//! actions) floats over the target while there is one, as KOTOR 2 moves it
//! each frame (`floated`), and the chosen action is spelt out where KOTOR
//! 2's layout puts its action words. With kjk's Interface option "Target
//! block at the top centre", the block stands at the top centre instead,
//! its action spelt out beneath it (`to_top`, `docs/UI.md`). A reticle is
//! drawn round the target, centred on it: KOTOR 1's ring or KOTOR 2's
//! square with a gap in each side (`interaction_reticle`). There is also
//! a crosshair dot at the middle in play; a downed party member's block
//! offers Revive, and while one is revived (I30 P11) its bar is how far
//! along, "Reviving" beneath (the downed player's own block too, its
//! reviver named).
//! While the Advanced rules are played (`docs/SABER-RULES.md` section 12),
//! the player's Stamina stands left of its portrait's vitality bar as a
//! thin copy of it, KOTOR 2's framed bar art upright and as tall
//! (`duel_bars`).
//! In co-op each player's portrait carries an icon for what it is in
//! (R10: talking, trading, pazaak, asking the host in; `busy`).
//! Each portrait shows its effects' icons where KOTOR stacks its arrows
//! (`effect_icons`): the good ones down its left, the bad up its right,
//! each overlapping the one before; a debilitated member's portrait its
//! overlay instead (`LBL_DEBILATATED<n>`).
//! The stealth toggle shows, lit, while the character is in stealth mode.
//! The minimap shows the area's picture where it has one, the player's
//! place at its middle, the arrow turned the player's way. The combat
//! queue and messages and pause are hidden: none has its data yet. The
//! solo mode button shows, lit, beside the portrait while the party
//! is in solo mode, and a click on it ends solo mode (`SOLO`).
//! KOTOR 2's six action slots show the action bar (`HudView::bar`): all six
//! while the keyboard is in use, and the first four while a controller is
//! in use. The bar has ten slots. The four after the sixth are copies of
//! the sixth (`bar_extra`), and the keyboard's bar shows them up to the
//! last one that holds something. A slot the character cannot use now has its icon dimmed. A slot
//! whose key is held, or whose stealth mode or feat attack is on, is lit.
//! An empty slot shows its frame and its key only. KOTOR 2's weapon swap
//! button is hidden. The swap key still swaps the player's weapon sets. A
//! break's or ready check's banner is its own layer (`banner`), in the combat
//! message's place. KOTOR 2's feedback option "Hide Quick Menu Buttons"
//! hides the eight menu buttons and their backing (`MENU_BUTTONS`).
//! A character who knows a lightsaber Form or a Force Form has KOTOR 2's
//! Form slot at the right end of the action bar, inside its frame: the icon
//! of the Form in use and the next-Form key (`FORM`, `HudView::form`).
//! A character whose weapon has a choice of feat attacks has a feat slot
//! after it, drawn the same way: the icon of the feat attack in use and the
//! next-feat key (`FEAT`, `HudView::feat`).

use fmt_odyssey::gui::{Control, Gui, Rect, align};

use crate::draw::{DrawList, Quad, TextureId, Textures};
use crate::paint::{ControlState, Look, Painter, rect_of};
use crate::screen::{is_picture, stretched};
use crate::screens::tab::hidden;
use crate::skin::Source;
use crate::vm::{
    Bar, BarSlot, BlockReticleView, Busy, HudView, KeyLabel, MemberView, MinimapView, ReticleStyle,
    Swing, TargetArrow, TargetReticle, TargetView, ViewModel,
};
// The side of an enemy that a swing comes from or that the crosshair is on.
use crate::vm::Side as EnemySide;

pub const LAYOUT: &str = "mipc28x6";

/// The tags left out, by prefix.
const HIDDEN: [&str; 12] = [
    "LBL_CMBT",
    "LBL_COMBATBG",
    "LBL_QUEUE",
    "BTN_CLEAR",
    "LBL_MAP",
    "BTN_MINIMAP",
    "LBL_ARROW",
    "LBL_DISABLE",
    "LBL_LEVELUP",
    "TB_",
    "BTN_ACTIONUP",
    "BTN_ACTIONDOWN",
];

/// The tags the HUD shows again, by prefix, while a switchable combat mode
/// is active (`classic`). These are KOTOR's combat message and queue, its
/// action queue arrows, its pause, stealth and solo buttons, and KOTOR 2's
/// weapon swap button. Outside such a mode the HUD hides them as it always
/// has (`HIDDEN`). Portrait buff/debuff anchors (`LBL_CMBTEFCTRED`,
/// `LBL_CMBTEFCTINC`) stay hidden layout anchors because `effects` draws them
/// only when an active effect exists.
const CLASSIC_SHOWN: [&str; 15] = [
    "LBL_CMBTMSGBG",
    "LBL_CMBTMODEMSG",
    "LBL_CMBTMSG",
    "LBL_COMBATBG",
    "LBL_QUEUE",
    "BTN_CLEARALL",
    "BTN_CLEARONE",
    "BTN_ACTIONUP",
    "BTN_ACTIONDOWN",
    "BTN_PAUSE",
    "LBL_PAUSED",
    "TB_PAUSE",
    "TB_STEALTH",
    "TB_SOLO",
    SWAP,
];

/// KOTOR's bottom-center combat action queue controls. Shown in a switchable
/// combat mode only while in combat or when at least one action is queued
/// (`ShowActionQueue` semantics).
const CLASSIC_COMBAT_QUEUE: [&str; 4] =
    ["LBL_COMBATBG", "LBL_QUEUE", "BTN_CLEARALL", "BTN_CLEARONE"];

/// Whether KOTOR's bottom-center combat action queue should be visible while
/// a mode provides KOTOR's HUD. The HUD provider says so with its own
/// `in_combat` key (`crate::bus::MODE_IN_COMBAT_KEY`). Until it sets that
/// key, the queue shows while the party is in combat (`core.combat`).
pub fn classic_combat_shown(vm: &ViewModel) -> bool {
    (vm.bus.get(crate::bus::MODE_IN_COMBAT_KEY))
        .or_else(|| vm.bus.get("core.combat"))
        .is_some_and(crate::bus::BusValue::as_bool)
}

/// The top of KOTOR's combat queue in `gui` (as placed, `place`), while it
/// shows.
pub fn queue_top(gui: &Gui, vm: &ViewModel) -> Option<i32> {
    (gui.controls.iter())
        .filter(|control| {
            (CLASSIC_COMBAT_QUEUE.iter()).any(|prefix| control.tag.starts_with(prefix))
                && !state(control, vm).hidden
        })
        .map(|control| control.extent.top)
        .min()
}

/// The combat message and its backing. In a switchable combat mode they show
/// while the game is paused, as KOTOR's pause banner does, or whenever a mod
/// binds them.
const CLASSIC_BANNER: [&str; 4] = [
    "LBL_CMBTMSGBG",
    "LBL_CMBTMODEMSG",
    "LBL_CMBTMSG",
    "LBL_PAUSED",
];

/// Whether an active mode provides KOTOR's HUD, such as a mod's Classic
/// KOTOR mode (`crate::bus::MODE_KOTOR_HUD_KEY`). The HUD then shows KOTOR's
/// own combat controls (`CLASSIC_SHOWN`), and the solo button stays where
/// the layout puts it.
pub fn classic(vm: &ViewModel) -> bool {
    (vm.bus.get(crate::bus::MODE_KOTOR_HUD_KEY)).is_some_and(crate::bus::BusValue::as_bool)
}

/// Whether the HUD shows `control` although `HIDDEN` names it: the layout
/// says `unhide = true` (while its `when_mode_active` condition holds), or a
/// switchable combat mode is active and the tag is one of `CLASSIC_SHOWN`.
fn unhidden(control: &Control, vm: &ViewModel, classic: bool) -> bool {
    (control.own.unhide && vm.bus.mode_condition(control))
        || classic && (CLASSIC_SHOWN.iter()).any(|prefix| control.tag.starts_with(prefix))
}

/// The eight menu buttons in the top right corner and their backing, which
/// KOTOR 2's feedback option "Hide Quick Menu Buttons" hides.
const MENU_BUTTONS: [&str; 9] = [
    "BTN_EQU",
    "BTN_INV",
    "BTN_CHAR",
    "BTN_ABI",
    "BTN_MSG",
    "BTN_JOU",
    "BTN_MAP",
    "BTN_OPT",
    "LBL_MENUBG",
];

/// The target block's controls, by prefix (in the layout's top left), and
/// the chosen action's words.
const BLOCK: [&str; 4] = ["LBL_NAME", "LBL_HEALTHBG", "PB_HEALTH", "BTN_TARGET"];
/// How far below the window's top the block stands at the top centre
/// (`to_top`), and its words below it (layout pixels).
const BLOCK_TOP: i32 = 4;
const WORDS_GAP: i32 = 1;
/// How far KOTOR 2 keeps the floating block from its menu point, and the
/// menu point from the top and bottom of the area the block floats in
/// (`floated`), in physical pixels.
const FLOAT_GAP: f32 = 32.0;
/// The HUD controls that bound the area the floating block stays in: the
/// left of the first, the bottom of the second and the top of the third.
const FLOAT_AREA: [&str; 3] = ["LBL_ARROW_MARGIN", "LBL_MENUBG", "TB_PAUSE"];

/// A foe's name, its backing and its vitality bar (KOTOR's red).
pub const HOSTILE: [f32; 3] = [0.86, 0.16, 0.12];

/// A portrait's vitality bar as both games' executables colour it, over
/// the layout's red: their own red, green while a poison runs.
const VITALITY: [f32; 3] = [0.74, 0.11, 0.0];
const POISONED: [f32; 3] = [0.28, 0.92, 0.11];
/// The target's vitality bar while a poison runs in it (both games' art).
const POISON_BAR: &str = "poison_bar";

/// A portrait's vitality bar at `hp`.
fn vitality((hp, poisoned): ((i32, i32), bool)) -> ControlState {
    ControlState {
        value: Some(share(hp)),
        bar: (None, Some(if poisoned { POISONED } else { VITALITY })),
        ..ControlState::default()
    }
}

/// Whether the control tagged `tag` belongs to the target block.
pub fn in_block(tag: &str) -> bool {
    BLOCK.iter().any(|prefix| tag.starts_with(prefix)) || tag.starts_with("LBL_TARGET")
}

/// The level-up mark over each portrait of a member who may take a level:
/// the campaign's arrow (KOTOR's yellow, not the skin's recolouring),
/// pulsing, over KOTOR's backing that darkens the portrait (half-clear
/// black), which KOTOR 2's layout lacks (`backed`).
const LEVEL_UP_ARROW: &str = "lbl_levelup";
/// The marks' and backings' tags but their party slot.
const MARKS: &str = "LBL_LEVELUP";
const BACKINGS: &str = "LBL_LVLUPBG";

/// The arrow, shown while its member may take a level.
pub fn level_up_mark(on: bool) -> ControlState {
    if on {
        ControlState {
            fill: Some(LEVEL_UP_ARROW.into()),
            look: Look {
                pulsing: true,
                ..Look::default()
            },
            ..ControlState::default()
        }
    } else {
        hidden()
    }
}

/// A level-up control: the member's place in the party, and whether it is
/// the arrow (else its backing).
fn level_up_control(tag: &str) -> Option<(usize, bool)> {
    let (slot, arrow) = match (tag.strip_prefix(MARKS), tag.strip_prefix(BACKINGS)) {
        (Some(slot), _) => (slot, true),
        (_, Some(slot)) => (slot, false),
        _ => return None,
    };
    let place = slot.parse::<usize>().ok()?;
    (1..=3).contains(&place).then_some((place - 1, arrow))
}

/// The status icons, each shown while lit (`HudView::lit`).
pub const STATUS: [&str; 8] = [
    "LBL_JOURNAL",
    "LBL_CASH",
    "LBL_PLOTXP",
    "LBL_ITEMRCVD",
    "LBL_ITEMLOST",
    "LBL_LIGHTSHIFT",
    "LBL_DARKSHIFT",
    "LBL_STEALTHXP",
];

/// `gui` (a mod's HUD) without the controls whose tags `stock` (the
/// game's own HUD) does not have. KOTOR 2 makes only the HUD controls it
/// knows by tag, so a mod removes one by renaming its tag. UI Redesign
/// writes `*LBL_CMBTMODEMSG`, and KOTOR 2 never shows that combat message.
pub fn known(gui: &mut Gui, stock: &Gui) {
    fn keep(controls: &mut Vec<Control>, stock: &Gui) {
        controls.retain(|control| stock.find(&control.tag).is_some());
        for control in controls {
            keep(&mut control.children, stock);
        }
    }
    keep(&mut gui.controls, stock);
}

/// `gui` (the skin's HUD) with the backing `campaign`'s HUD keeps under
/// each level-up mark (`LBL_LVLUPBG<n>` under `LBL_LEVELUP<n>`) where it
/// has the mark but not the backing: the mark's place, filled with the
/// campaign backing's art. KOTOR draws the backing, KOTOR 2's layout has
/// none (reone's HUD shows it in K1 only).
pub fn backed(gui: &mut Gui, campaign: &Gui) {
    for kept in &campaign.controls {
        let Some(slot) = kept.tag.strip_prefix(BACKINGS) else {
            continue;
        };
        let mark = format!("{MARKS}{slot}");
        let Some(at) = gui.controls.iter().position(|c| c.tag == mark) else {
            continue;
        };
        if gui.find(&kept.tag).is_some() {
            continue;
        }
        let mark = &gui.controls[at];
        let backing = Control {
            tag: kept.tag.clone(),
            border: mark
                .border
                .clone()
                .zip(kept.border.as_ref())
                .map(|(border, art)| fmt_odyssey::gui::Border {
                    fill: art.fill.clone(),
                    color: None,
                    ..border
                }),
            ..mark.clone()
        };
        gui.controls.insert(at, backing);
    }
}

/// How far the target block reaches from the layout's top left, where it
/// stands: its controls' extents together, right and down (layout
/// pixels; KOTOR 2's, 200 by 95).
fn block_reach(gui: &Gui) -> (i32, i32) {
    gui.controls
        .iter()
        .filter(|control| in_block(&control.tag))
        .map(|control| control.extent)
        .fold((0, 0), |(right, bottom), extent| {
            (
                right.max(extent.left + extent.width),
                bottom.max(extent.top + extent.height),
            )
        })
}

/// The HUD controls KOTOR 2 narrows about the window's middle, by prefix:
/// the combat queue, its backings and its clear buttons, and the action
/// description and its backing. It narrows every other control towards a
/// side of the window (`Narrowing::side`).
const MIDDLE: [&str; 4] = ["LBL_QUEUE", "LBL_COMBATBG", "BTN_CLEAR", "LBL_ACTIONDESC"];

/// The band across the middle of the window's lower half, in shares of the
/// window's width, where KOTOR 2 narrows an edge about the window's middle
/// instead of towards a side.
const MIDDLE_BAND: [f32; 2] = [0.4375, 0.5625];

/// The point KOTOR 2 narrows an edge of a HUD control towards.
#[derive(Clone, Copy)]
enum Side {
    Left,
    Middle,
    Right,
}

/// How KOTOR 2's executable narrows the HUD's controls after it has
/// stretched the layout to a frame `frame` big (`place`).
struct Narrowing {
    frame: (f32, f32),
    /// The layout's shape (4:3) over the frame's: 1 in a 4:3 window, 0.75
    /// at 16:9, more than 1 in a window narrower than 4:3. It is also the
    /// stretch down over the stretch across.
    by: f32,
}

impl Narrowing {
    /// The side an edge at `x` is narrowed towards. `y` is the height of the
    /// control's end that the edge belongs to: its top for its left edge,
    /// its bottom for its right edge. `middle` says the control is one KOTOR
    /// 2 always narrows about the middle (`MIDDLE`).
    fn side(&self, x: f32, y: f32, middle: bool) -> Side {
        let (wide, tall) = self.frame;
        let banded = y >= tall / 2.0 && (MIDDLE_BAND[0]..=MIDDLE_BAND[1]).contains(&(x / wide));
        if middle || banded {
            Side::Middle
        } else if x < wide / 2.0 {
            Side::Left
        } else {
            Side::Right
        }
    }

    /// Where an edge at `x` goes when it is narrowed towards `side`.
    fn towards(&self, x: f32, side: Side) -> f32 {
        let wide = self.frame.0;
        match side {
            Side::Left => x * self.by,
            Side::Middle => wide / 2.0 + (x - wide / 2.0) * self.by,
            Side::Right => wide - (wide - x) * self.by,
        }
    }

    /// `rect`, already stretched, with its left and right edges moved as
    /// KOTOR 2 moves them. Its top and height stay as the stretch left them.
    fn narrowed(&self, rect: &mut Rect, middle: bool) {
        let edge = |x: i32, y: i32| {
            let (x, y) = (x as f32, y as f32);
            self.towards(x, self.side(x, y, middle)).round() as i32
        };
        let left = edge(rect.left, rect.top);
        let right = edge(rect.left + rect.width, rect.top + rect.height);
        rect.left = left;
        rect.width = right - left;
    }

    /// `placed` (a picture narrowed by `narrowed` from `stretched`) made
    /// `width` wide, so that it keeps its shape. KOTOR 2's narrowing already
    /// keeps the shape of a picture whose two edges go towards the same
    /// point, but it widens one whose edges go different ways, such as one
    /// that spans the window's middle. The picture stays pinned where its
    /// centre is narrowed towards: its left edge stays put on the left, its
    /// right edge on the right, and its centre in the middle.
    fn in_shape(&self, placed: &mut Rect, stretched: Rect, width: f32, middle: bool) {
        let centre = (
            stretched.left as f32 + stretched.width as f32 / 2.0,
            stretched.top as f32 + stretched.height as f32 / 2.0,
        );
        let width = width.round() as i32;
        placed.left = match self.side(centre.0, centre.1, middle) {
            Side::Left => placed.left,
            Side::Right => placed.left + placed.width - width,
            Side::Middle => {
                (self.towards(centre.0, Side::Middle) - width as f32 / 2.0).round() as i32
            }
        };
        placed.width = width;
    }
}

/// `control`, with its list's rows and its scrollbar, moved by `dx` across
/// and `dy` down.
fn shift_all(control: &mut Control, (dx, dy): (i32, i32)) {
    control.extent.left += dx;
    control.extent.top += dy;
    for inner in control
        .proto
        .as_deref_mut()
        .into_iter()
        .chain(control.scrollbar.as_deref_mut())
    {
        shift_all(inner, (dx, dy));
    }
}

/// `gui` (the HUD's layout) placed for a window of `window` pixels, in a
/// frame that is the window at kjk's scale (`fitted`).
///
/// This is KOTOR 2's placement. KOTOR 2's executable first stretches the
/// HUD's 800 × 600 layout to the window, as it does every screen: each
/// control's left and width are multiplied by the window's width over 800,
/// and its top and height by the window's height over 600. Aspyr's version
/// then narrows each control on a window of any other shape than 4:3. It
/// moves the control's left and right edges, each on its own, by the
/// window's shape over 4:3 (0.75 at 16:9) towards a point. An edge in the
/// window's left half goes towards the left side, and one in its right half
/// towards the right side. An edge whose end lies in the window's lower half
/// and within the middle eighth of its width (`MIDDLE_BAND`) goes towards
/// the window's middle, and so do both edges of the combat queue and the
/// action description (`MIDDLE`). The heights are left as stretched. A
/// control in one half of the window therefore keeps its shape, at the
/// window's height over 600 times its size in the layout, and stays as far
/// from its side of the window, in the same measure. At 4:3 nothing moves.
///
/// With `pictures` (the game's own layout, with the Interface option
/// "Maintain image aspect ratio" on), each picture (`screen::is_picture`)
/// also keeps its shape where KOTOR 2's narrowing would widen it
/// (`Narrowing::in_shape`). That is kjk's deliberate change, the same one
/// the menus make. A mod's layout is placed as KOTOR 2 places it, with no
/// picture kept in shape.
///
/// kjk's Interface option "Menu width" does not narrow the HUD: the HUD
/// always spans the window, as KOTOR 2's does.
///
/// The target block is left in the layout's top left, stretched and
/// narrowed as the rest, because KOTOR 2 moves it over the target each
/// frame (`floated`). kjk's own placement at the top centre is `to_top`.
///
/// Returns how much the layout was stretched down: the frame's height over
/// the layout's. Every piece in one half of the window is that many times
/// its size in the layout.
pub fn place(gui: &mut Gui, window: (f32, f32), pictures: bool) -> f32 {
    let (width, height) = gui.frame();
    let (wide, tall) = fitted(gui, window);
    let by = (wide as f32 / width as f32, tall as f32 / height as f32);
    let narrowing = Narrowing {
        frame: (wide as f32, tall as f32),
        by: by.1 / by.0,
    };
    /// `pictures` is false inside a list's rows and scrollbar, which are
    /// never pictures.
    fn walk(control: &mut Control, by: (f32, f32), narrowing: &Narrowing, pictures: bool) {
        let read = control.extent;
        let middle = MIDDLE.iter().any(|prefix| control.tag.starts_with(prefix));
        stretched(&mut control.extent, by);
        let stretched = control.extent;
        narrowing.narrowed(&mut control.extent, middle);
        if pictures && is_picture(control, read) {
            let width = read.width as f32 * by.1;
            narrowing.in_shape(&mut control.extent, stretched, width, middle);
        }
        for inner in &mut control.children {
            walk(inner, by, narrowing, pictures);
        }
        for inner in control
            .proto
            .as_deref_mut()
            .into_iter()
            .chain(control.scrollbar.as_deref_mut())
        {
            walk(inner, by, narrowing, false);
        }
    }
    for control in &mut gui.controls {
        walk(control, by, &narrowing, pictures);
    }
    gui.extent.left = 0;
    gui.extent.top = 0;
    gui.extent.width = wide;
    gui.extent.height = tall;
    by.1
}

/// `gui` (placed by `place`) with kjk's own placement of the target block,
/// the Interface option "Target block at the top centre": the block stands
/// 4 pixels under the frame's top, centred across, and the chosen action's
/// words stand a pixel under it, centred too.
pub fn to_top(gui: &mut Gui) {
    let centre = gui.extent.width / 2;
    let (block_width, block_bottom) = block_reach(gui);
    for control in &mut gui.controls {
        let tag = control.tag.as_str();
        if in_block(tag) {
            shift_all(control, (centre - block_width / 2, BLOCK_TOP));
        } else if tag.starts_with("LBL_ACTIONDESC") {
            let extent = control.extent;
            shift_all(
                control,
                (
                    centre - extent.width / 2 - extent.left,
                    BLOCK_TOP + block_bottom + WORDS_GAP - extent.top,
                ),
            );
        }
    }
}

/// The area the floating target block stays in, in `gui` (placed by
/// `place`): from the left of the arrow's margin to as far in from the
/// frame's right, and from the bottom of the menu buttons' backing down to
/// the top of the pause button (`FLOAT_AREA`). A layout without one of them
/// gives the frame's edge in its place.
fn float_area(gui: &Gui) -> Rect {
    let find = |tag: &str| gui.find(tag).map(|control| control.extent);
    let left = find(FLOAT_AREA[0]).map_or(0, |margin| margin.left);
    let top = find(FLOAT_AREA[1]).map_or(0, |menu| menu.top + menu.height);
    let bottom = find(FLOAT_AREA[2]).map_or(gui.extent.height, |pause| pause.top);
    Rect {
        left,
        top,
        width: gui.extent.width - 2 * left,
        height: bottom - top,
    }
}

/// How tall the name `name` stands in `gui`'s name bar (`LBL_NAME`), in
/// layout pixels. The name is wrapped to the bar's width in the bar's font,
/// as it is drawn, and each line is one line of that font tall. `None`
/// without the bar or its font.
pub fn name_height(
    textures: &mut dyn Textures,
    source: Source,
    gui: &Gui,
    name: &[u8],
) -> Option<i32> {
    let control = gui.find("LBL_NAME")?;
    let words = control.text.as_ref()?;
    let size = control.own.text_size.unwrap_or(1.0);
    let (_, font) = crate::paint::font_at(textures, source, &words.font, size)?;
    let lines = crate::paint::wrap(&font, name, control.extent.width as f32).len();
    Some((lines as f32 * font.line_height()).ceil() as i32)
}

/// `gui`'s target block with its name bar `height` layout pixels tall, as
/// K1 sizes the bar to its name every frame. The name (`LBL_NAME`) keeps its
/// top and gets the new height, and its backing (`LBL_NAMEBG`) takes the
/// name's place and size. The vitality bar, its backing and the three
/// action columns move up or down with the name's bottom. Each of them
/// keeps the gap under the name that the layout has, which K1 also reads
/// from its layout.
pub fn fit_name(gui: &mut Gui, height: i32) {
    let Some(mut name) = gui.find("LBL_NAME").map(|control| control.extent) else {
        return;
    };
    let moved = height - name.height;
    name.height = height;
    let below = |tag: &str| {
        ["LBL_HEALTHBG", "PB_HEALTH", "BTN_TARGET", "LBL_TARGET"]
            .iter()
            .any(|prefix| tag.starts_with(prefix))
    };
    for control in &mut gui.controls {
        if control.tag == "LBL_NAME" || control.tag == "LBL_NAMEBG" {
            control.extent = name;
        } else if below(&control.tag) {
            control.extent.top += moved;
        }
    }
}

/// The block's height as KOTOR 2 takes it: down to the bottom of the first
/// action's button while the target offers actions, else down to the bottom
/// of the vitality bar.
fn block_height(gui: &Gui, actions: bool) -> i32 {
    let bottom = |tag: &str| {
        gui.find(tag)
            .map(|control| control.extent.top + control.extent.height)
    };
    let shown = if actions { "BTN_TARGET0" } else { "PB_HEALTH" };
    bottom(shown).unwrap_or_else(|| block_reach(gui).1)
}

/// Where KOTOR 2 puts the floating target block's top left, for a block
/// `size` big, a menu point `point` (frame pixels, and whether it is behind
/// the camera), the area `area` it stays in and the frame's size `frame`.
/// `gap` is `FLOAT_GAP` in frame pixels.
///
/// For a point in front of the camera, the block is centred across on the
/// point, and its bottom stands `gap` above it. A block that would cross the
/// area's left or right side stands against that side instead. A point less
/// than `gap` under the area's top puts the block at the area's top, and a
/// point less than `gap` over the area's bottom puts the block's bottom
/// `gap` over the area's bottom.
///
/// For a point behind the camera, whose place on the screen comes out
/// mirrored, the block stands against the area's right side when the point
/// is in the frame's left half, else against its left side. A point less
/// than `gap` under the area's top puts the block's bottom `gap` over the
/// area's bottom, and a point less than `gap` over the area's bottom puts
/// the block at the area's top. Between them, a point in the frame's upper
/// half puts the block's bottom as far over the frame's bottom as the point
/// stands `gap` under the frame's top, and a point in its lower half puts
/// the block's bottom `gap` over the point.
///
/// Last, the block is kept inside the area.
pub fn float_at(
    size: (i32, i32),
    (point, behind): ([f32; 2], bool),
    area: Rect,
    frame: (i32, i32),
    gap: f32,
) -> (i32, i32) {
    let (width, height) = size;
    let [x, y] = point;
    let (near_top, near_bottom) = (
        y < (area.top as f32 + gap),
        y > ((area.top + area.height) as f32 - gap),
    );
    let low = area.top + area.height - gap as i32 - height;
    let (left, top) = if behind {
        let left = if x < (frame.0 / 2) as f32 {
            area.left + area.width - width
        } else {
            area.left
        };
        let top = if near_top {
            low
        } else if near_bottom {
            area.top
        } else if y < (frame.1 / 2) as f32 {
            frame.1 - (y + gap + height as f32) as i32
        } else {
            (y - gap - height as f32) as i32
        };
        (left, top)
    } else {
        let half = (width / 2) as f32;
        let left = if x - half < area.left as f32 {
            area.left
        } else if x + half > (area.left + area.width) as f32 {
            area.left + area.width - width
        } else if near_top || near_bottom {
            (x - half) as i32
        } else {
            x as i32 - width / 2
        };
        let top = if near_top {
            area.top
        } else if near_bottom {
            low
        } else {
            (y - gap - height as f32) as i32
        };
        (left, top)
    };
    let left = left.min(area.left + area.width - width).max(area.left);
    let top = top.min(area.top + area.height - height).max(area.top);
    (left, top)
}

/// How far inside the HUD's arrow area (`LBL_ARROW_MARGIN`) KOTOR 1 keeps a
/// reticle, in layout pixels. A target reticle whose point is closer than
/// this to a side of the area becomes an arrow at that side. The hover
/// brackets hide there instead.
pub const ARROW_MARGIN: i32 = 32;
/// The width and height of KOTOR 1's target arrow, in layout pixels.
pub const ARROW_SIZE: i32 = 32;

/// The side of the arrow area that an arrow stands at, which is also the
/// way it points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    /// How far the arrow is turned, in radians clockwise. The arrow's
    /// texture points left, so an arrow at the left side is not turned.
    pub fn spin(self) -> f32 {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            Edge::Left => 0.0,
            Edge::Right => PI,
            Edge::Top => FRAC_PI_2,
            Edge::Bottom => -FRAC_PI_2,
        }
    }
}

/// What KOTOR 1 draws for a reticle point (`indicator`). Each place is the
/// top left corner, in frame pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indicator {
    /// The reticle itself, centred on its point.
    Reticle { left: i32, top: i32 },
    /// The arrow, `ARROW_SIZE` wide and tall, at the side `to` of the area.
    Arrow { left: i32, top: i32, to: Edge },
}

/// What KOTOR 1 draws for a reticle `size` pixels wide whose point is at
/// `point` (frame pixels), inside the arrow area `area`, in a frame `frame`
/// big. `behind` says that the point is the mirror image of a point behind
/// the camera, as a projection of such a point comes out.
///
/// In this description the inner area is the arrow area less
/// `ARROW_MARGIN` pixels on each side. The right and bottom sides of the
/// inner area are also where the arrow's top left stands at those sides.
///
/// A point in front of the camera and inside the inner area gets the
/// reticle, centred on the point. A point left of the inner area gets an
/// arrow at the area's left side, and a point right of it an arrow at the
/// inner area's right side. Such an arrow stands at the area's top when the
/// point is above the inner area, and at the inner area's bottom when the
/// point is below it. Otherwise the arrow is centred on the point's height.
/// A point above or below the inner area, but not left or right of it,
/// gets an arrow at the area's top or the inner area's bottom, centred
/// across on the point.
///
/// A point behind the camera always gets an arrow at a side. The arrow
/// stands at the right side when the point is in the frame's left half, and
/// at the left side otherwise. A point above the inner area puts it at the
/// inner area's bottom, and a point below the inner area puts it at the
/// area's top. Between them, a point in the frame's lower half centres the
/// arrow on the point's height. A point in the frame's upper half puts the
/// arrow as far over the frame's bottom as the point stands under the
/// frame's top.
pub fn indicator(
    point: [f32; 2],
    behind: bool,
    area: Rect,
    frame: (i32, i32),
    size: i32,
) -> Indicator {
    let [x, y] = point;
    let half_arrow = (ARROW_SIZE / 2) as f32;
    let (left_side, top_side) = (area.left, area.top);
    let right_side = area.left + area.width - ARROW_MARGIN;
    let bottom_side = area.top + area.height - ARROW_MARGIN;
    let above = y < (top_side + ARROW_MARGIN) as f32;
    let below = y > bottom_side as f32;
    let at_side = |left: i32, to: Edge| {
        let top = if above {
            top_side
        } else if below {
            bottom_side
        } else {
            (y - half_arrow) as i32
        };
        Indicator::Arrow { left, top, to }
    };
    if behind {
        let (left, to) = if x < (frame.0 / 2) as f32 {
            (right_side, Edge::Right)
        } else {
            (left_side, Edge::Left)
        };
        let top = if above {
            bottom_side
        } else if below {
            top_side
        } else if y < (frame.1 / 2) as f32 {
            frame.1 - (y + half_arrow) as i32
        } else {
            (y - half_arrow) as i32
        };
        return Indicator::Arrow { left, top, to };
    }
    if x < (left_side + ARROW_MARGIN) as f32 {
        at_side(left_side, Edge::Left)
    } else if x > right_side as f32 {
        at_side(right_side, Edge::Right)
    } else if above || below {
        Indicator::Arrow {
            left: (x - half_arrow) as i32,
            top: if above { top_side } else { bottom_side },
            to: if above { Edge::Top } else { Edge::Bottom },
        }
    } else {
        let half = (size / 2) as f32;
        Indicator::Reticle {
            left: (x - half) as i32,
            top: (y - half) as i32,
        }
    }
}

/// The HUD's arrow area (`LBL_ARROW_MARGIN`) in `gui`, in frame pixels.
/// Without one, the whole frame.
pub fn arrow_area(gui: &Gui) -> Rect {
    let (width, height) = gui.frame();
    gui.find(FLOAT_AREA[0]).map_or(
        Rect {
            left: 0,
            top: 0,
            width,
            height,
        },
        |margin| Rect {
            left: margin.extent.left + gui.extent.left,
            top: margin.extent.top + gui.extent.top,
            ..margin.extent
        },
    )
}

/// How long KOTOR 2's floating block keeps its place after the pointer
/// leaves it (seconds).
pub const FLOAT_LINGER: f32 = 0.5;

/// What the floating target block keeps from frame to frame, as KOTOR 2's
/// does: where it was last placed (its left, top and height in frame
/// pixels), whether the pointer is over it, and how many seconds it still
/// keeps its place after the pointer left it.
///
/// While the pointer is over the block, and for `FLOAT_LINGER` seconds
/// after it leaves, the block does not follow its target. Its bottom stays
/// where it was, so only its top moves when its height changes. The pointer
/// is over the block when it is over the target's name, its vitality bar, or
/// one of its action buttons.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FloatHold {
    pub placed: Option<(i32, i32, i32)>,
    pub over: bool,
    pub linger: f32,
}

impl FloatHold {
    /// `seconds` gone by: the time the block lingers runs down.
    pub fn tick(&mut self, seconds: f32) {
        self.linger = (self.linger - seconds).max(0.0);
    }

    /// The pointer at `pointer` (frame pixels; `None` without a free
    /// pointer) over `block`, the HUD as last floated for its target
    /// (`None` while there is no target, and so no block). A pointer that
    /// leaves the block starts its linger.
    pub fn point(&mut self, block: Option<(&Gui, &TargetView)>, pointer: Option<[f32; 2]>) {
        let over = block
            .zip(pointer)
            .is_some_and(|((gui, target), at)| over_block(gui, target, at));
        if self.over && !over {
            self.linger = FLOAT_LINGER;
        }
        self.over = over;
    }

    fn holds(&self) -> bool {
        self.over || self.linger > 0.0
    }
}

/// Whether `point` (frame pixels) is over `gui`'s floated block for
/// `target`: over the name, the vitality bar while it shows, or an action
/// button that shows.
fn over_block(gui: &Gui, target: &TargetView, point: [f32; 2]) -> bool {
    let acting = !target.busy;
    let shows = |tag: &str| match tag {
        "LBL_NAME" => true,
        "PB_HEALTH" => target.progress.is_some() || target.hp.is_some(),
        _ => ["BTN_TARGET", "BTN_TARGETUP", "BTN_TARGETDOWN"]
            .iter()
            .find_map(|prefix| tag.strip_prefix(prefix)?.parse::<usize>().ok())
            .is_some_and(|n| acting && (n < target.actions.len() || target.hostile && n < 3)),
    };
    gui.controls
        .iter()
        .any(|control| shows(&control.tag) && within(rect_of(control), point))
}

/// `gui` (placed by `place`) with the target block floated over `target`'s
/// menu point, as KOTOR 2's executable moves it each frame (`float_at`).
/// `pixel` is a physical pixel in frame pixels. With no menu point known
/// the block stands at the area's top left, where KOTOR 2's starts. While
/// `hold` holds the block (`FloatHold`), it keeps its bottom where it was
/// last placed.
pub fn floated(gui: &mut Gui, target: &TargetView, pixel: f32, hold: &mut FloatHold) {
    let area = float_area(gui);
    let size = (
        block_reach(gui).0,
        block_height(gui, !target.actions.is_empty() && !target.busy),
    );
    let frame = (gui.extent.width, gui.extent.height);
    let (left, top) = match (hold.placed.filter(|_| hold.holds()), target.point) {
        (Some((left, top, height)), _) => (left, top + height - size.1),
        (None, Some(point)) => {
            let at = [point.at[0] * frame.0 as f32, point.at[1] * frame.1 as f32];
            float_at(size, (at, point.behind), area, frame, FLOAT_GAP * pixel)
        }
        (None, None) => (area.left, area.top),
    };
    hold.placed = Some((left, top, size.1));
    shift_block(gui, (left, top));
}

/// Shifts every control in the target block (`in_block`) by `(left, top)` in
/// frame pixels so hit-testing matches where [`floated`] placed the block.
pub fn shift_block(gui: &mut Gui, (left, top): (i32, i32)) {
    for control in &mut gui.controls {
        if in_block(&control.tag) {
            shift_all(control, (left, top));
        }
    }
}

/// Where the target block ends in `gui` (placed by `place`): the bottom
/// of its words, else of the block itself (layout pixels).
pub fn block_bottom(gui: &Gui) -> i32 {
    gui.controls
        .iter()
        .filter(|control| in_block(&control.tag) || control.tag.starts_with("LBL_ACTIONDESC"))
        .map(|control| control.extent.top + control.extent.height)
        .max()
        .unwrap_or(0)
}

/// `gui`'s frame for a window of `window` pixels, drawn at the window's
/// scale (`draw::fit`): the window in layout pixels, or, in a window too
/// small for the layout at that scale, the window's shape (`shaped`).
pub fn fitted(gui: &Gui, window: (f32, f32)) -> (i32, i32) {
    let (width, height) = gui.frame();
    let scale = crate::draw::scale(window);
    let (wide, tall) = (window.0 / scale, window.1 / scale);
    if wide < width as f32 || tall < height as f32 {
        return shaped(gui, window);
    }
    (wide.floor() as i32, tall.floor() as i32)
}

/// `gui`'s frame for a window of `window` pixels, stretched to fill it
/// (`draw::fill`): the window's shape, the layout's height or width kept,
/// whichever fits.
pub fn shaped(gui: &Gui, window: (f32, f32)) -> (i32, i32) {
    let (width, height) = gui.frame();
    let aspect = window.0 / window.1.max(1.0);
    if aspect >= width as f32 / height as f32 {
        ((height as f32 * aspect).round() as i32, height)
    } else {
        (width, (width as f32 / aspect).round() as i32)
    }
}

/// The radius of the crosshair's dot while no weapon is readied, in pixels
/// at a 1080-high layout.
pub const DOT_RADIUS: f32 = 3.0;
/// The radius of the dot at the middle of a blaster's crosshair, in pixels
/// at a 1080-high layout.
const RETICLE_DOT_RADIUS: f32 = 1.0;

/// The crosshair while no weapon is readied: a round dot at the middle of
/// `gui` (placed by `place`), in the interface colour `tint` over a dark
/// edge (`dot`). `pixel` is one of the display's physical pixels in layout
/// pixels (`draw::Sizing::pixel`).
pub fn crosshair(gui: &Gui, pixel: f32, tint: [f32; 3]) -> Vec<Quad> {
    dot(gui.frame(), DOT_RADIUS, pixel, tint)
}

/// The smallest and the largest side of the interaction reticle, in pixels
/// at a 1080-high layout, so at any resolution the same share of the
/// screen's height. A target far away keeps a reticle large enough to
/// see, and one close by does not cover the screen.
pub const INTERACTION_RETICLE: (f32, f32) = (20.0, 120.0);

/// The interaction reticle's side as a share of the target's width as it
/// looks on the screen.
pub const INTERACTION_RETICLE_SHARE: f32 = 0.5;

/// The texture of the reticle drawn round the target in `game`, from the
/// campaign's own interface textures. Both games name the same four. The
/// ones ending in 2 are a whole ring, which KOTOR 1 draws round a target.
/// The others are four corner pieces that make a square with a gap in each
/// side, which KOTOR 2 draws. Any target but a hostile one takes the one in
/// the interface colour. A hostile target has a reticle only while the
/// Reticle option "Reticle on enemies" is on
/// (`draw::ENEMY_RETICLE`), and takes the games' own combat reticle in both:
/// four red arrows on the diagonals, pointing in (`combatreticle`; owner,
/// 2026-12-03).
pub fn interaction_reticle_texture(game: vfs::Game, hostile: bool) -> &'static str {
    match (game, hostile) {
        (vfs::Game::Kotor1, false) => "friendlyreticle2",
        (_, true) => "combatreticle",
        (_, false) => "friendlyreticle",
    }
}

/// The reticle round the target in a layout `frame` (width, height) big:
/// `texture` as a square centred on the target's middle (`reticle.at`).
/// Its side is half the target's width as it looks on the screen
/// (`reticle.tall`, `INTERACTION_RETICLE_SHARE`), kept between the two
/// sides of `INTERACTION_RETICLE`. Both are shares of the layout's height,
/// so the reticle looks the same size at 720p, 4K or an ultrawide screen.
/// It is drawn adding when the texture's TXI asks for it (`additive`), as
/// the games' reticles do.
pub fn interaction_reticle(
    frame: (i32, i32),
    reticle: TargetReticle,
    texture: TextureId,
    additive: bool,
) -> Quad {
    let (width, height) = (frame.0 as f32, frame.1 as f32);
    let scale = height / 1080.0;
    let (least, most) = INTERACTION_RETICLE;
    let side =
        (INTERACTION_RETICLE_SHARE * reticle.tall * height).clamp(least * scale, most * scale);
    let [x, y] = [reticle.at[0] * width, reticle.at[1] * height];
    Quad {
        additive,
        ..Quad::image(
            [x - side / 2.0, y - side / 2.0, side, side],
            texture,
            [1.0; 4],
        )
    }
}

/// The side of the square the off-screen arrow's chevron texture is drawn
/// in, in pixels at a 1080-high layout (`offscreen_arrow`). The chevron
/// itself fills about three quarters of its height
/// (`icons::chevron_icon`).
pub const OFFSCREEN_ARROW_SIDE: f32 = 36.0;

/// How far the off-screen arrow's tip stays in from the left or right edge
/// of the screen, in pixels at a 1080-high layout. The arrow never touches
/// the edge.
pub const OFFSCREEN_ARROW_MARGIN: f32 = 40.0;

/// How far up or down from the middle of the screen the off-screen arrow
/// may move, as a share of half the layout's height. A target far above or
/// below the view keeps the arrow at this height, pointing toward it. At
/// half the way, the arrow stays clear of the HUD in the corners: the
/// minimap, the menu buttons, the action bar and the portraits.
pub const OFFSCREEN_ARROW_RISE: f32 = 0.5;

/// The colour the interaction reticle is drawn with most strongly: its
/// brightest and most opaque texel in `pixels`, from 0 to 1. The off-screen
/// arrow is tinted with it, so it has the reticle's own colour and opacity
/// (`offscreen_arrow`).
pub fn reticle_ink(pixels: &crate::raster::Pixels) -> Option<[f32; 4]> {
    let (_, p) = pixels
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .map(|(at, p)| {
            let bright = u32::from(p[0].max(p[1]).max(p[2]));
            ((bright * u32::from(p[3]), std::cmp::Reverse(at)), p)
        })
        .filter(|((strength, _), _)| *strength > 0)
        .max_by_key(|(key, _)| *key)?;
    Some(p.map(|c| f32::from(c) / 255.0))
}

/// The off-screen arrow in a layout `frame` (width, height) big: the
/// chevron texture (">", `icons::chevron_icon`) near the left or right edge
/// of the screen, on the side the target is on. It always points straight
/// out from the middle of the screen through itself, toward the edge, as
/// along a line from the middle. Where it stands on the edge follows the
/// way to the target (`arrow.toward`): it moves up or down with it, never
/// further than `OFFSCREEN_ARROW_RISE` from the middle, and its tip stays
/// `OFFSCREEN_ARROW_MARGIN` in from the edge. It is tinted with the
/// interaction reticle's colour (`ink`, from `reticle_ink`) and adds when
/// the reticle does. So the arrow has the reticle's blue on a target that
/// is not hostile, and the combat reticle's red on an enemy. The chevron is
/// drawn smooth, from a texture far larger than it shows.
pub fn offscreen_arrow(
    frame: (i32, i32),
    arrow: TargetArrow,
    texture: TextureId,
    ink: [f32; 4],
    additive: bool,
) -> Quad {
    let (width, height) = (frame.0 as f32, frame.1 as f32);
    let scale = height / 1080.0;
    let [mut x, mut y] = arrow.toward;
    let length = (x * x + y * y).sqrt();
    if length < 1e-6 {
        (x, y) = (1.0, 0.0);
    } else {
        (x, y) = (x / length, y / length);
    }
    let side = if x < 0.0 { -1.0 } else { 1.0 };
    let reach = width / 2.0 - OFFSCREEN_ARROW_MARGIN * scale;
    let rise = OFFSCREEN_ARROW_RISE * height / 2.0;
    let up = if x.abs() > 1e-6 {
        (y / x.abs() * reach).clamp(-rise, rise)
    } else {
        rise * y.signum()
    };
    let tip = [width / 2.0 + side * reach, height / 2.0 + up];
    // The arrow points straight out from the middle of the screen through
    // its tip, toward the edge, as along a line drawn from the middle. The
    // way to the target only chooses where on the edge it stands.
    let (out_x, out_y) = (tip[0] - width / 2.0, tip[1] - height / 2.0);
    let out = (out_x * out_x + out_y * out_y).sqrt().max(1e-6);
    let (x, y) = (out_x / out, out_y / out);
    let angle = y.atan2(x);
    let square = OFFSCREEN_ARROW_SIDE * scale;
    // The square's middle lies behind the tip, the way the arrow points.
    let behind = (crate::icons::CHEVRON_TIP - 0.5) * square;
    let middle = [tip[0] - behind * x, tip[1] - behind * y];
    Quad {
        additive,
        spin: angle,
        ..Quad::image(
            [
                middle[0] - square / 2.0,
                middle[1] - square / 2.0,
                square,
                square,
            ],
            texture,
            ink,
        )
    }
}

/// How far the off-screen arrow keeps from a piece of the HUD, in pixels at
/// a 1080-high layout (`arrow_clear_of`).
pub const OFFSCREEN_ARROW_GAP: f32 = 8.0;

/// The places on the screen that the HUD's `quads` cover, which the
/// off-screen arrow treats as part of the screen's edge
/// (`arrow_clear_of`): the box round each quad that shows (one turned is
/// boxed with its corners turned too), cut to its clip. Quads that cover
/// half the layout's width or height or more, such as a tint over the whole
/// screen, are left out, since they are not pieces of the HUD's edge.
pub fn hud_edges(quads: &[Quad], frame: (i32, i32)) -> Vec<[f32; 4]> {
    let (width, height) = (frame.0 as f32, frame.1 as f32);
    quads
        .iter()
        .filter(|quad| quad.color[3] > 0.02 && quad.rect[2] > 0.0 && quad.rect[3] > 0.0)
        .filter_map(|quad| {
            let [left, top, w, h] = quad.rect;
            let [mut left, mut top, mut right, mut bottom] = if quad.spin == 0.0 {
                [left, top, left + w, top + h]
            } else {
                let middle = [left + w / 2.0, top + h / 2.0];
                let half = (w * w + h * h).sqrt() / 2.0;
                [
                    middle[0] - half,
                    middle[1] - half,
                    middle[0] + half,
                    middle[1] + half,
                ]
            };
            if let Some([cx, cy, cw, ch]) = quad.clip {
                left = left.max(cx);
                top = top.max(cy);
                right = right.min(cx + cw);
                bottom = bottom.min(cy + ch);
            }
            let (w, h) = (right - left, bottom - top);
            (w > 0.0 && h > 0.0 && w < width / 2.0 && h < height / 2.0).then_some([left, top, w, h])
        })
        .collect()
}

/// The off-screen arrow `arrow` (`offscreen_arrow`) moved off the HUD's
/// pieces (`edges`, from `hud_edges`), in a layout `frame` big. A piece of
/// the HUD counts as part of the screen's edge. The arrow keeps
/// `OFFSCREEN_ARROW_GAP` from it, the way the arrow keeps its margin from
/// the screen's own edge. Where its square would touch a piece, the arrow
/// moves in from the side past the piece, or toward the middle of the
/// screen past it, whichever is the shorter move, and again for any piece
/// it then touches. It then points straight out from the middle of the
/// screen from where it stands.
pub fn arrow_clear_of(arrow: Quad, edges: &[[f32; 4]], frame: (i32, i32)) -> Quad {
    let (width, height) = (frame.0 as f32, frame.1 as f32);
    let gap = OFFSCREEN_ARROW_GAP * height / 1080.0;
    let [mut left, mut top, side, _] = arrow.rect;
    let right_side = left + side / 2.0 > width / 2.0;
    for _ in 0..16 {
        let touched = edges.iter().copied().find(|&[x, y, w, h]| {
            left < x + w + gap && left + side > x - gap && top < y + h + gap && top + side > y - gap
        });
        let Some([x, y, w, h]) = touched else {
            break;
        };
        // In from the side, past the piece.
        let across = if right_side {
            x - gap - side - left
        } else {
            x + w + gap - left
        };
        // Toward the middle, past the piece.
        let upper = top + side / 2.0 < height / 2.0;
        let down = if upper {
            y + h + gap - top
        } else {
            y - gap - side - top
        };
        if across.abs() <= down.abs() {
            left += across;
        } else {
            top += down;
        }
    }
    // Where it stands now, it points straight out from the middle of the
    // screen again, as `offscreen_arrow` turns it.
    let (out_x, out_y) = (
        left + side / 2.0 - width / 2.0,
        top + side / 2.0 - height / 2.0,
    );
    Quad {
        rect: [left, top, side, side],
        spin: out_y.atan2(out_x),
        ..arrow
    }
}

/// How far out the thin white glow of the enemy reticle's Dot style
/// reaches past the dot, in pixels at a 1080-high layout
/// (`styled_reticle`).
pub const RETICLE_GLOW_REACH: f32 = 2.0;

/// The colour of that glow: white, mostly see-through.
const RETICLE_GLOW: [f32; 4] = [1.0, 1.0, 1.0, 0.45];

/// How much wider the Dot style's ring grows at the height of its pulse,
/// as a share of the dot's edge (`TargetReticle::pulse`): its hole then lies
/// well clear of the dot, a ripple going out.
pub const PULSE_SWELL: f32 = 1.2;

/// How much of its opacity the ring loses at the height of its pulse.
const PULSE_FADE: f32 = 0.35;

/// The reticle round a hostile target in the style `reticle.style` asks for
/// (`vm::ReticleStyle`), in a layout `frame` (width, height) big. `pixel` is
/// one of the display's physical pixels in layout pixels, and `tint` the
/// interface colour.
///
/// - Vanilla is the games' combat reticle alone (`interaction_reticle`).
/// - Glow has no reticle: the game paints a red glow round the enemy's
///   outline in its place (`game_effects::target_glow`) and gives no reticle.
///   One given anyway is drawn as Vanilla.
/// - Dot, from `smooth` (the disc and ring textures, `icons::DISC` and
///   `icons::RING`), is a smooth dot of `DOT_RADIUS` in the interface colour
///   with a dark edge and a thin white ring round it. Without them it falls
///   back to the crosshair's stepped one:
/// - Dot is the crosshair's dot (`dot_at`: `DOT_RADIUS`, the interface
///   colour, its dark edge) centred on `reticle.at`, which the game puts on
///   the target's chest. A thin white ring `RETICLE_GLOW_REACH` wide lies
///   round the dot's dark edge. Nothing is drawn round the enemy itself.
pub fn styled_reticle(
    frame: (i32, i32),
    reticle: TargetReticle,
    (texture, additive): (TextureId, bool),
    smooth: Option<(TextureId, TextureId)>,
    pixel: f32,
    tint: [f32; 3],
) -> Vec<Quad> {
    // The Dot on a target that is not an enemy is white; on an enemy looked
    // at without the lock it is in the HUD's enemy red, as the target glow
    // is; the lock's keeps the interface colour.
    let tint = if reticle.style != ReticleStyle::Dot || reticle.locked {
        tint
    } else if reticle.friendly {
        [1.0; 3]
    } else {
        HOSTILE
    };
    let shown = 1.0 - reticle.faded.clamp(0.0, 1.0);
    let mut quads = styled_quads(frame, reticle, (texture, additive), smooth, pixel, tint);
    // Faded in or out (`TargetReticle::faded`): its opacity, and the light
    // it adds for an added texture.
    if shown < 1.0 {
        for quad in &mut quads {
            quad.color[3] *= shown;
            if quad.additive {
                for channel in &mut quad.color[..3] {
                    *channel *= shown;
                }
            }
        }
    }
    quads
}

/// The quads of `styled_reticle`, drawn in full.
fn styled_quads(
    frame: (i32, i32),
    reticle: TargetReticle,
    (texture, additive): (TextureId, bool),
    smooth: Option<(TextureId, TextureId)>,
    pixel: f32,
    tint: [f32; 3],
) -> Vec<Quad> {
    let height = frame.1 as f32;
    let scale = height / 1080.0;
    match reticle.style {
        // The game draws the Glow style as a glow round the enemy instead
        // (`game_effects::target_glow`), so this only meets it by mistake.
        ReticleStyle::Vanilla | ReticleStyle::Glow => {
            vec![interaction_reticle(frame, reticle, texture, additive)]
        }
        ReticleStyle::Dot => {
            let middle = [reticle.at[0] * frame.0 as f32, reticle.at[1] * height];
            // Drawn from the smooth disc and ring (`icons::DISC`, `icons::RING`):
            // the ring, the dark edge, then the dot, each a square round the
            // middle, with soft edges at any size.
            if let Some((disc, ring_texture)) = smooth {
                let core = DOT_RADIUS * scale;
                let edge = (DOT_RADIUS + 1.0) * scale;
                // Just after the lock goes to another enemy the ring swells out
                // and eases back in (`TargetReticle::pulse`), its hole with it,
                // fading a little as it goes out.
                let pulse = reticle.pulse.clamp(0.0, 1.0);
                let outer = edge * (1.0 + PULSE_SWELL * pulse) + RETICLE_GLOW_REACH * scale;
                let mut glow = RETICLE_GLOW;
                glow[3] *= 1.0 - PULSE_FADE * pulse;
                let square = |radius: f32, texture, color| {
                    Quad::image(
                        [
                            middle[0] - radius,
                            middle[1] - radius,
                            radius * 2.0,
                            radius * 2.0,
                        ],
                        texture,
                        color,
                    )
                };
                return vec![
                    square(outer, ring_texture, glow),
                    square(edge, disc, RETICLE_EDGE),
                    square(core, disc, tinted(tint)),
                ];
            }
            let whole = |layout: f32| (layout * scale / pixel).round().max(1.0);
            // The dot's outer edge (`dot_at`), and the glow's ring round it.
            let edge = whole(DOT_RADIUS) + whole(1.0);
            let mut quads = ring(
                middle,
                (edge, edge + whole(RETICLE_GLOW_REACH)),
                pixel,
                RETICLE_GLOW,
            );
            quads.extend(dot_at(middle, height, DOT_RADIUS, pixel, tint));
            quads
        }
    }
}

/// A ring around `middle` in `color`, from `inner` to `outer` physical
/// pixels out (whole numbers). `pixel` is one physical pixel in layout
/// pixels. It is built from rows one physical pixel high, as `disc` builds
/// a circle. A row that crosses the hole is two pieces, one each side of
/// it, so the ring covers nothing inside `inner`.
fn ring(middle: [f32; 2], (inner, outer): (f32, f32), pixel: f32, color: [f32; 4]) -> Vec<Quad> {
    let half_of = |radius: f32, y: f32| (radius * radius - y * y).max(0.0).sqrt().round();
    (0..(2.0 * outer) as usize)
        .flat_map(|row| {
            let y = row as f32 + 0.5 - outer;
            let top = middle[1] + (y - 0.5) * pixel;
            let out = half_of(outer, y);
            let hole = if y.abs() < inner {
                half_of(inner, y)
            } else {
                0.0
            };
            let piece = |from: f32, to: f32| {
                Quad::solid(
                    [middle[0] + from * pixel, top, (to - from) * pixel, pixel],
                    color,
                )
            };
            if hole <= 0.0 {
                vec![piece(-out, out)]
            } else {
                vec![piece(-out, -hole), piece(hole, out)]
            }
        })
        .filter(|quad| quad.rect[2] > 0.0)
        .collect()
}

/// A filled circle around `middle` in `color`, `radius` physical pixels in
/// radius (a whole number). `pixel` is one physical pixel in layout pixels.
/// The circle is built from rows one physical pixel high. Each row is a
/// whole number of physical pixels wide and is centred on `middle`, so the
/// circle is the same on its left and right, and on its top and bottom.
/// The rows do not overlap, so a see-through colour stays even.
fn disc(middle: [f32; 2], radius: f32, pixel: f32, color: [f32; 4]) -> Vec<Quad> {
    (0..(2.0 * radius) as usize)
        .map(|row| {
            let y = row as f32 + 0.5 - radius;
            let half = (radius * radius - y * y).sqrt().round();
            Quad::solid(
                [
                    middle[0] - half * pixel,
                    middle[1] + (y - 0.5) * pixel,
                    2.0 * half * pixel,
                    pixel,
                ],
                color,
            )
        })
        .collect()
}

/// A round dot at the middle of a layout `frame` (width, height) big. Its
/// radius is `radius` pixels at a 1080-high layout, rounded to a whole
/// number of the display's physical pixels and never under one. `pixel` is
/// one physical pixel in layout pixels. The dot is drawn in the interface
/// colour `tint`, over a dark edge that is wider all round by one pixel of
/// a 1080-high layout, also rounded to whole physical pixels. The edge's
/// quads come first.
pub fn dot(frame: (i32, i32), radius: f32, pixel: f32, tint: [f32; 3]) -> Vec<Quad> {
    let (width, height) = frame;
    let middle = [width as f32 / 2.0, height as f32 / 2.0];
    dot_at(middle, height as f32, radius, pixel, tint)
}

/// The round dot of `dot`, centred on `middle` in a layout `tall` pixels
/// high.
pub fn dot_at(middle: [f32; 2], tall: f32, radius: f32, pixel: f32, tint: [f32; 3]) -> Vec<Quad> {
    let scale = tall / 1080.0;
    let whole = |layout: f32| (layout * scale / pixel).round().max(1.0);
    let core = whole(radius);
    let mut quads = disc(middle, core + whole(1.0), pixel, RETICLE_EDGE);
    quads.extend(disc(middle, core, pixel, tinted(tint)));
    quads
}

/// The shape of a blaster's crosshair: it tells the kind of gun apart, and
/// its gap is the spread the next shot may stray by (`gap_px`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Family {
    /// A dot and four bars: pistols and rifles.
    Cross,
    /// A dot and three bars, two up and one down: repeaters.
    Prongs,
    /// A dot and two arcs, left and right: bowcasters.
    Brackets,
    /// A dot and four long thin bars: disruptors.
    Lines,
    /// A dot and a ring broken in four: ion weapons.
    Ring,
    /// A dot and a ring of eight dashes: sonic weapons.
    Dashes,
}

/// The smallest gap at a 1080-high layout (pixels): the bars stay clear of
/// the dot when the spread is none.
pub const MIN_GAP: f32 = 4.0;

/// The gap a spread of `cone_deg` makes on a layout `layout_height` high,
/// seen through a vertical field of view of `vfov_deg`: where a shot that
/// strays the whole spread lands on the screen, never under `MIN_GAP`.
pub fn gap_px(cone_deg: f32, vfov_deg: f32, layout_height: f32) -> f32 {
    let half = layout_height / 2.0;
    let gap = cone_deg.to_radians().tan() / (vfov_deg / 2.0).to_radians().tan() * half;
    gap.max(MIN_GAP * layout_height / 1080.0)
}

/// The aim arc of targeted blocks: white, a touch see-through.
pub const RETICLE_LIGHT: [f32; 4] = [1.0, 1.0, 1.0, 0.9];
/// The colour of a crosshair's strokes and dot: the interface colour `tint`
/// (`skin::interface_colour`, blue in KOTOR 1 and green in KOTOR 2), solid.
fn tinted([red, green, blue]: [f32; 3]) -> [f32; 4] {
    [red, green, blue, 1.0]
}
/// The dark edge under each of its strokes, so it reads on bright ground.
const RETICLE_EDGE: [f32; 4] = [0.0, 0.0, 0.0, 0.5];

/// A stroke `width` wide from `from` to `to` pixels out of `middle`, turned
/// `angle` radians clockwise from straight up, in `color`, over its dark
/// edge one pixel (`scale`) wider all round: the edge first.
pub fn stroke(
    middle: [f32; 2],
    (from, to): (f32, f32),
    angle: f32,
    (width, scale): (f32, f32),
    color: [f32; 4],
) -> [Quad; 2] {
    let (sin, cos) = angle.sin_cos();
    let reach = (from + to) / 2.0;
    let centre = [middle[0] + sin * reach, middle[1] - cos * reach];
    let bar = |width: f32, length: f32, color| Quad {
        spin: angle,
        ..Quad::solid(
            [
                centre[0] - width / 2.0,
                centre[1] - length / 2.0,
                width,
                length,
            ],
            color,
        )
    };
    let length = to - from;
    let edge = [
        RETICLE_EDGE[0],
        RETICLE_EDGE[1],
        RETICLE_EDGE[2],
        RETICLE_EDGE[3] * color[3],
    ];
    [
        bar(width + 2.0 * scale, length + 2.0 * scale, edge),
        bar(width, length, color),
    ]
}

/// An arc `radius` out of `middle`, from `start` to `end` degrees clockwise
/// from straight up, as `pieces` short strokes along it in `color`. Each
/// piece is its dark edge and its stroke, in that order (`stroke`).
fn arc(
    middle: [f32; 2],
    radius: f32,
    (start, end): (f32, f32),
    pieces: usize,
    (width, scale): (f32, f32),
    color: [f32; 4],
) -> Vec<[Quad; 2]> {
    let span = (end - start) / pieces as f32;
    (0..pieces)
        .map(|piece| {
            let at = (start + span * (piece as f32 + 0.5)).to_radians();
            let long = radius * span.to_radians();
            // Along the circle: a radial stroke turned a quarter, its middle
            // on the circle.
            let (sin, cos) = at.sin_cos();
            let on = [middle[0] + sin * radius, middle[1] - cos * radius];
            let turned = at + std::f32::consts::FRAC_PI_2;
            stroke(on, (-long / 2.0, long / 2.0), turned, (width, scale), color)
        })
        .collect()
}

/// A blaster's crosshair of `family` at the middle of a layout `frame`
/// (width, height) big, its gap `gap` layout pixels from the middle. Its
/// strokes come first, each over its dark edge and two pixels wide at a
/// 1080-high layout. Its round dot comes last (`dot`). The strokes and the
/// dot are drawn in the interface colour `tint`.
/// `pixel` is one of the display's physical pixels in layout pixels.
pub fn reticle(
    frame: (i32, i32),
    family: Family,
    gap: f32,
    pixel: f32,
    tint: [f32; 3],
) -> Vec<Quad> {
    let (width, height) = frame;
    let middle = [width as f32 / 2.0, height as f32 / 2.0];
    let scale = height as f32 / 1080.0;
    let thick = (2.0 * scale, scale);
    let gap = gap.max(MIN_GAP * scale);
    let light = tinted(tint);
    let bars = |angles: &[f32], long: f32| -> Vec<Quad> {
        angles
            .iter()
            .flat_map(|angle| {
                stroke(
                    middle,
                    (gap, gap + long * scale),
                    angle.to_radians(),
                    thick,
                    light,
                )
            })
            .collect()
    };
    let arcs = |centres: &[f32], span: f32, pieces: usize| -> Vec<Quad> {
        centres
            .iter()
            .flat_map(|at| {
                arc(
                    middle,
                    gap,
                    (at - span / 2.0, at + span / 2.0),
                    pieces,
                    thick,
                    light,
                )
                .into_iter()
                .flatten()
            })
            .collect()
    };
    let mut quads = match family {
        Family::Cross => bars(&[0.0, 90.0, 180.0, 270.0], 6.0),
        Family::Prongs => bars(&[-60.0, 60.0, 180.0], 6.0),
        Family::Brackets => arcs(&[90.0, 270.0], 80.0, 3),
        Family::Lines => bars(&[0.0, 90.0, 180.0, 270.0], 14.0),
        Family::Ring => arcs(&[45.0, 135.0, 225.0, 315.0], 60.0, 3),
        Family::Dashes => arcs(
            &[0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0],
            20.0,
            1,
        ),
    };
    quads.extend(dot(frame, RETICLE_DOT_RADIUS, pixel, tint));
    quads
}

/// The aim arc of targeted blocks while the last camera turn points at no
/// side: the crosshair's white, dimmed.
pub const BLOCK_MARK_UNLIT: [f32; 4] = [1.0, 1.0, 1.0, 0.35];
/// The swing arc of targeted blocks: the HUD's red for a foe while the last
/// camera turn points toward another side, and its green once it points
/// toward the swing's side.
pub const BLOCK_MARK_WARNING: [f32; 4] = [HOSTILE[0], HOSTILE[1], HOSTILE[2], 1.0];
pub const BLOCK_MARK_CONFIRM: [f32; 4] = [POISONED[0], POISONED[1], POISONED[2], 1.0];

/// The radius of the circle of the arcs of targeted blocks, in pixels at a
/// 1080-high layout.
const BLOCK_ARC_RADIUS: f32 = 27.0;
/// How long the aim arc is (degrees).
const AIM_ARC_DEG: f32 = 40.0;
/// The longest straight piece an arc is built from (degrees).
const ARC_PIECE_DEG: f32 = 5.0;

/// The part of the circle that the swing arc of `side` covers, in degrees
/// clockwise from straight up. These are the angles that the block rule
/// gives each side (`sim::combat::saber::duel::aim::aim_side`). Above is the
/// top quarter, right the quarter from 45 to 135 degrees, and left the
/// quarter from 225 to 315 degrees. The bottom quarter belongs to no side.
fn swing_arc(side: EnemySide) -> (f32, f32) {
    match side {
        EnemySide::Above => (-45.0, 45.0),
        EnemySide::Right => (45.0, 135.0),
        EnemySide::Left => (225.0, 315.0),
    }
}

/// How much thicker the arcs of targeted blocks are drawn while the perfect
/// block mark is on, in pixels at a 1080-high layout.
const MARKED_THICKER: f32 = 1.0;
/// How thick the ring of the perfect block mark is, in pixels at a
/// 1080-high layout.
const RING_THICK: f32 = 2.0;

/// One arc on the circle of the arcs of targeted blocks, around the middle
/// of a layout `frame` big. It runs from `start` to `end` degrees clockwise
/// from straight up and is `thick` pixels thick at a 1080-high layout. The
/// dark edges of its pieces come first and its strokes after them, so that
/// the edge of one piece does not darken the end of the piece before it.
fn circle_arc(
    frame: (i32, i32),
    (start, end): (f32, f32),
    thick: f32,
    color: [f32; 4],
) -> Vec<Quad> {
    let (width, height) = frame;
    let middle = [width as f32 / 2.0, height as f32 / 2.0];
    let scale = height as f32 / 1080.0;
    let pieces = ((end - start) / ARC_PIECE_DEG).ceil() as usize;
    let drawn = arc(
        middle,
        BLOCK_ARC_RADIUS * scale,
        (start, end),
        pieces,
        (thick * scale, scale),
        color,
    );
    let (edges, strokes): (Vec<Quad>, Vec<Quad>) = drawn
        .into_iter()
        .map(|[edge, stroke]| (edge, stroke))
        .unzip();
    edges.into_iter().chain(strokes).collect()
}

/// The perfect block mark when no arcs of targeted blocks show it: a green
/// ring 2 pixels thick (at a 1080-high layout) on the circle of the arcs,
/// 27 pixels around the middle of a layout `frame` big.
pub fn perfect_ring(frame: (i32, i32)) -> Vec<Quad> {
    circle_arc(frame, (0.0, 360.0), RING_THICK, BLOCK_MARK_CONFIRM)
}

/// The arcs of targeted blocks on a circle 27 pixels (at a 1080-high
/// layout) around the middle of a layout `frame` big. Each arc is drawn
/// over its dark edge.
///
/// The swing arc is 2 pixels thick and covers the swing's side. It is red,
/// and green while the side of the last camera turn is the swing's side. A
/// swing with no side draws all three swing arcs in green. No swing arc is
/// drawn before a swing starts. While the body cannot guard
/// (`BlockReticleView::unguarded`), every swing arc is drawn dim, with no
/// red or green verdict.
///
/// The aim arc is 3 pixels thick and 40 degrees long, centred on the
/// direction of the last camera turn. It is white, and dim while that turn
/// points at no side. It is drawn after the swing arc, so it lies on top.
/// No aim arc is drawn before the camera turns.
///
/// While the perfect block mark is on, every arc is one pixel thicker.
/// Each swing arc keeps its own colour, so that a new swing from a side
/// that the aim does not cover still shows red. The aim arc turns green.
/// When the mark is on and no aim arc is drawn, the mark's ring
/// (`perfect_ring`) is drawn first, and the swing arcs over it.
pub fn block_arcs(frame: (i32, i32), view: BlockReticleView) -> Vec<Quad> {
    let thicker = if view.marked { MARKED_THICKER } else { 0.0 };
    let along = |span: (f32, f32), thick: f32, color: [f32; 4]| {
        circle_arc(frame, span, thick + thicker, color)
    };
    let swings: Vec<(EnemySide, [f32; 4])> = match view.swing {
        None => Vec::new(),
        Some(Swing::Any) => [EnemySide::Above, EnemySide::Right, EnemySide::Left]
            .into_iter()
            .map(|side| (side, BLOCK_MARK_CONFIRM))
            .collect(),
        Some(Swing::Side(side)) if view.turned == Some(side) => {
            vec![(side, BLOCK_MARK_CONFIRM)]
        }
        Some(Swing::Side(side)) => vec![(side, BLOCK_MARK_WARNING)],
    };
    // While the body cannot guard, the swing arcs show the side but no
    // verdict.
    let swings = swings
        .into_iter()
        .map(|(side, color)| match view.unguarded {
            true => (side, BLOCK_MARK_UNLIT),
            false => (side, color),
        });
    let mut quads = match (view.marked, view.aim) {
        (true, None) => perfect_ring(frame),
        _ => Vec::new(),
    };
    quads.extend(swings.flat_map(|(side, color)| along(swing_arc(side), 2.0, color)));
    if let Some(at) = view.aim {
        let color = match (view.marked, view.turned) {
            (true, _) => BLOCK_MARK_CONFIRM,
            (false, Some(_)) => RETICLE_LIGHT,
            (false, None) => BLOCK_MARK_UNLIT,
        };
        let half = AIM_ARC_DEG / 2.0;
        quads.extend(along((at - half, at + half), 3.0, color));
    }
    quads
}

/// What a blaster shot the main character landed did, as the mark flashed about
/// the crosshair shows it: the colour tells a hit from a strong one, a
/// kill adds red ticks, a bolt a blade turned a grey mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum HitMark {
    Turned,
    Hit,
    Strong,
    Kill { strong: bool },
}

/// How long a mark shows (ms), and how much of that it fades over.
pub const MARK_SHOWN_MS: f32 = 140.0;
const MARK_FADE_MS: f32 = 80.0;

/// The mark of `mark` `age_ms` after it came, about a crosshair whose gap
/// is `gap` at the middle of a layout `frame` big: four strokes on the
/// diagonals outside the gap, growing a little and fading; none once
/// `MARK_SHOWN_MS` has passed.
pub fn hitmarker(frame: (i32, i32), mark: HitMark, gap: f32, age_ms: f32) -> Vec<Quad> {
    if !(0.0..=MARK_SHOWN_MS).contains(&age_ms) {
        return Vec::new();
    }
    let (width, height) = frame;
    let middle = [width as f32 / 2.0, height as f32 / 2.0];
    let scale = height as f32 / 1080.0;
    let grown = 1.0 + 0.15 * age_ms / MARK_SHOWN_MS;
    let alpha = ((MARK_SHOWN_MS - age_ms) / MARK_FADE_MS).min(1.0);
    let tint = |[r, g, b]: [f32; 3]| [r, g, b, alpha];
    let (color, long) = match mark {
        HitMark::Turned => (MARK_GREY, 4.0),
        HitMark::Hit | HitMark::Kill { strong: false } => (MARK_WHITE, 8.0),
        HitMark::Strong | HitMark::Kill { strong: true } => (MARK_GOLD, 8.0),
    };
    let diagonals = [45.0f32, 135.0, 225.0, 315.0];
    let ring = |(from, to): (f32, f32), color: [f32; 3]| -> Vec<Quad> {
        diagonals
            .iter()
            .flat_map(|angle| {
                stroke(
                    middle,
                    ((gap + from * scale) * grown, (gap + to * scale) * grown),
                    angle.to_radians(),
                    (2.0 * scale, scale),
                    tint(color),
                )
            })
            .collect()
    };
    let mut quads = ring((6.0, 6.0 + long), color);
    if matches!(mark, HitMark::Kill { .. }) {
        quads.extend(ring((18.0, 24.0), MARK_RED));
    }
    quads
}

/// The marks' colours: a hit, a strong hit, a kill's ticks, a turned bolt.
const MARK_WHITE: [f32; 3] = [1.0, 1.0, 1.0];
const MARK_GOLD: [f32; 3] = [0.95, 0.72, 0.2];
const MARK_RED: [f32; 3] = [0.85, 0.15, 0.1];
const MARK_GREY: [f32; 3] = [0.6, 0.6, 0.6];

/// The minimap's quads: the view's black, the area's picture over it and
/// black over what is unexplored, under the layout; the arrow over it.
#[derive(Debug, Clone, PartialEq)]
pub struct Minimap {
    /// Black over the whole view, so none of the world shows where the
    /// picture ends inside it (KOTOR's pictures are black round the plan).
    pub backing: Quad,
    pub picture: Quad,
    pub fog: Vec<Quad>,
    pub arrow: Option<Quad>,
}

impl Minimap {
    /// What goes under the layout, in order.
    pub fn under(&self) -> impl Iterator<Item = Quad> + '_ {
        [self.backing, self.picture]
            .into_iter()
            .chain(self.fog.iter().copied())
    }
}

/// The minimap of `view` in `gui` (placed by `place`, which stretched it
/// down by `stretch`; its own art read from `source`): the area's picture
/// at its own size times `stretch`, so that the minimap's view shows as
/// much of the area in any window as in KOTOR 2's 800 × 600 layout. The
/// picture is moved so the
/// player's place is at `LBL_MAPVIEW`'s centre and clipped to it, and
/// `LBL_ARROW`'s texture at its size at the centre, turned; the cells the
/// party has not explored dark over the picture's used part (`map::fog`; its
/// `MinimapView::used` share of its width). `None` without
/// the view or the picture. KOTOR's `LBL_MAP` (the picture's holder) and
/// `LBL_ARROW` themselves stay hidden.
pub fn minimap(
    gui: &Gui,
    view: &MinimapView,
    stretch: f32,
    textures: &mut dyn Textures,
    source: Source,
) -> Option<Minimap> {
    let window = rect_of(gui.find("LBL_MAPVIEW")?);
    let centre = [window[0] + window[2] / 2.0, window[1] + window[3] / 2.0];
    // A texture as a quad, and its size.
    let mut image = |source: Source, name: &str| {
        let id = textures.texture(source, name)?;
        let (width, height) = textures.size(id);
        let quad = Quad {
            additive: textures.additive(id),
            ..Quad::image([0.0; 4], id, [1.0; 4])
        };
        Some((quad, [width as f32, height as f32]))
    };
    let (picture, [width, height]) = image(Source::Campaign, &view.picture)?;
    let (width, height) = (width * stretch, height * stretch);
    let [across, down] = view.at;
    let picture = Quad {
        rect: [
            centre[0] - across * width,
            centre[1] - down * height,
            width,
            height,
        ],
        clip: Some(window),
        ..picture
    };
    let arrow = gui.find("LBL_ARROW").and_then(|control| {
        let [_, _, width, height] = rect_of(control);
        let (arrow, _) = image(source, &control.border.as_ref()?.fill)?;
        Some(Quad {
            rect: [
                centre[0] - width / 2.0,
                centre[1] - height / 2.0,
                width,
                height,
            ],
            spin: view.spin,
            ..arrow
        })
    });
    let used = [picture.rect[0], picture.rect[1], width * view.used, height];
    Some(Minimap {
        backing: Quad::solid(window, [0.0, 0.0, 0.0, 1.0]),
        picture,
        fog: view.fog.as_ref().map_or(Vec::new(), |cells| {
            crate::screens::map::fog(cells, used, window, textures)
        }),
        arrow,
    })
}

/// How the target block shows `tag`, when it is one of the block's. `pad`
/// is true while the player plays with a gamepad.
fn target_state(
    tag: &str,
    target: Option<&TargetView>,
    classic: bool,
    pad: bool,
) -> Option<ControlState> {
    if !in_block(tag) && !tag.starts_with("LBL_ACTIONDESC") {
        return None;
    }
    // No target has more than three actions: the slots' arrows stay hidden.
    if tag.starts_with("BTN_TARGETUP") || tag.starts_with("BTN_TARGETDOWN") {
        return Some(hidden());
    }
    // In Classic KOTOR mode, there is no stray floating action-description bar
    // above the bottom-left utility bar (action names appear in the floating
    // target block's nameplate on hover instead).
    if classic && (tag == "LBL_ACTIONDESC" || tag == "LBL_ACTIONDESCBG") {
        return Some(hidden());
    }
    let Some(target) = target else {
        return Some(hidden());
    };
    // A column is highlighted while the pointer is over it, as in KOTOR.
    // With a mouse no column stays highlighted. A player who chooses a column
    // with a gamepad or the keyboard sees the chosen one stay highlighted.
    let chosen = |n: usize| (pad || target.by_keys || !classic) && n == target.selected;
    // A revive under way: its bar in the vitality's, "Reviving" beneath.
    let words = match target.progress {
        Some(_) => Some(crate::strings::bytes(crate::strings::REVIVING)),
        None => target
            .actions
            .get(target.selected)
            .filter(|_| !target.busy)
            .map(|action| action.label.clone()),
    };
    let bar = target.progress.or(target.hp.map(share));
    let tint = (target.hostile && target.progress.is_none()).then_some(HOSTILE);
    let poisoned = target.poisoned && target.progress.is_none() && target.hp.is_some();
    let slot = |prefix: &str| tag.strip_prefix(prefix)?.parse::<usize>().ok();
    Some(match tag {
        "LBL_NAME" => ControlState {
            text: Some(target.name.clone()),
            tint,
            ..ControlState::default()
        },
        "LBL_NAMEBG" => ControlState {
            tint,
            ..ControlState::default()
        },
        "PB_HEALTH" if poisoned => ControlState {
            value: bar,
            bar: (Some(POISON_BAR.into()), None),
            ..ControlState::default()
        },
        "LBL_HEALTHBG" | "PB_HEALTH" => match bar {
            Some(bar) => ControlState {
                value: (tag == "PB_HEALTH").then_some(bar),
                tint,
                ..ControlState::default()
            },
            None => hidden(),
        },
        "LBL_ACTIONDESC" => match words {
            Some(words) => ControlState {
                text: Some(words),
                ..ControlState::default()
            },
            None => hidden(),
        },
        "LBL_ACTIONDESCBG" if words.is_none() => hidden(),
        _ => {
            // In the Classic mode a hostile always has three columns. An
            // empty one has no icon, and its frame is drawn at half opacity,
            // as K1 draws it. Keep the HUD skin's recoloured palette so the
            // target capsules match the rest of K1's HUD instead of clashing
            // in raw un-recoloured royal blue.
            let action = |n: usize| target.actions.get(n).filter(|_| !target.busy);
            if let Some(n) = slot("BTN_TARGET") {
                match action(n) {
                    Some(action) => ControlState {
                        selected: chosen(n),
                        look: Look {
                            faded: action.icon.is_empty(),
                            ..Look::default()
                        },
                        ..ControlState::default()
                    },
                    None => hidden(),
                }
            } else if let Some(n) = slot("LBL_TARGET") {
                match action(n).filter(|action| !action.icon.is_empty()) {
                    Some(action) => ControlState {
                        fill: Some(action.icon.clone()),
                        text: Some(
                            action
                                .count
                                .map_or_else(Vec::new, |count| count.to_string().into_bytes()),
                        ),
                        ..ControlState::default()
                    },
                    None => hidden(),
                }
            } else {
                ControlState::default()
            }
        }
    })
}

fn share((current, most): (i32, i32)) -> f32 {
    current as f32 / most.max(1) as f32
}

/// A companion's controls, by prefix: its frame, portrait, button, bars.
const COMPANION: [&str; 5] = ["LBL_BACK", "LBL_CHAR", "BTN_CHAR", "PB_VIT", "PB_FORCE"];

/// A companion's control: its place in the party (the HUD's second and
/// third portraits are its first and second companions) and its prefix.
fn companion(tag: &str) -> Option<(usize, &'static str)> {
    COMPANION.iter().find_map(|prefix| {
        let place = tag.strip_prefix(prefix)?.parse::<usize>().ok()?;
        (2..=3).contains(&place).then_some((place - 1, *prefix))
    })
}

/// Whether `point` (layout pixels of `gui`, placed by `place`) is on the
/// active party leader's own portrait (`BTN_CHAR1`, `LBL_CHAR1`, or
/// `LBL_LEVELUP1`). In KOTOR clicking your own portrait opens the Character
/// screen (where Level Up is also accessed).
pub fn leader_portrait_at(gui: &Gui, vm: &ViewModel, point: [f32; 2]) -> bool {
    !vm.party.is_empty()
        && ["BTN_CHAR1", "LBL_CHAR1", "LBL_LEVELUP1"]
            .iter()
            .any(|tag| {
                gui.find(tag)
                    .is_some_and(|control| within(rect_of(control), point))
            })
}

/// The companion (its body, `MemberView::id`) whose portrait is at
/// `point` (layout pixels of `gui`, placed by `place`): the second or
/// third portrait, when shown (KOTOR's click there makes that one lead).
pub fn portrait_at(gui: &Gui, vm: &ViewModel, [x, y]: [f32; 2]) -> Option<u32> {
    (1..=2usize)
        .find(|&place| {
            vm.party.get(place).is_some()
                && ["BTN_CHAR", "LBL_CHAR"].iter().any(|prefix| {
                    gui.find(&format!("{prefix}{}", place + 1))
                        .is_some_and(|control| within(rect_of(control), [x, y]))
                })
        })
        .and_then(|place| Some(vm.party.get(place)?.id))
}

/// Whether `point` (layout pixels of `gui`, placed by `place`) is on the
/// minimap, when it shows: KOTOR's click there (`BTN_MINIMAP`) opens the
/// map page.
pub fn minimap_at(gui: &Gui, vm: &ViewModel, point: [f32; 2]) -> bool {
    vm.hud.as_ref().is_some_and(|hud| hud.minimap.is_some())
        && gui
            .find("LBL_MAPBORDER")
            .is_some_and(|control| within(rect_of(control), point))
}

/// KOTOR's solo mode button. The HUD shows it, lit, only while the
/// party is in solo mode, beside the portrait (`solo_beside_portrait`).
/// A click on it ends solo mode (`solo_at`).
pub const SOLO: &str = "TB_SOLO";

/// The solo mode button's size, as a part of the portrait's height.
const SOLO_SIZE: f32 = 0.5;

/// `gui` (placed by `place`) with the solo mode button (`SOLO`) moved
/// beside the portrait. The button is square, `SOLO_SIZE` of the
/// portrait's height. It stands just left of the vitality bar, and its
/// bottom is level with the portrait's bottom. The vitality bar's control
/// (`PB_VIT1`) is twice as wide as the bar it draws, and the bar is drawn
/// in its right half, so the button's right edge is a quarter of the way
/// into the control.
pub fn solo_beside_portrait(gui: &mut Gui) {
    let extent = |tag: &str| gui.find(tag).map(|control| control.extent);
    let (Some(portrait), Some(bar)) = (extent("LBL_CHAR1"), extent("PB_VIT1")) else {
        return;
    };
    let size = (portrait.height as f32 * SOLO_SIZE).round() as i32;
    let right = bar.left + bar.width / 4;
    let bottom = portrait.top + portrait.height;
    if let Some(solo) = (gui.controls.iter_mut()).find(|control| control.tag == SOLO) {
        solo.extent = Rect {
            left: right - size,
            top: bottom - size,
            width: size,
            height: size,
        };
    }
}

/// Whether `point` (layout pixels of `gui`, placed by `place`) is on the
/// solo mode button, which shows only while the party is in solo mode.
pub fn solo_at(gui: &Gui, vm: &ViewModel, point: [f32; 2]) -> bool {
    vm.hud.as_ref().is_some_and(|hud| hud.solo || classic(vm))
        && gui
            .find(SOLO)
            .is_some_and(|control| within(rect_of(control), point))
}

/// The screen that a click on the HUD control `tag` opens: a menu button's
/// screen, the character sheet for the leader's portrait, or the map for
/// the minimap. `None` for any other control.
fn opens(tag: &str) -> Option<&'static str> {
    match tag {
        "BTN_CHAR1" | "LBL_CHAR1" | "LBL_LEVELUP1" => Some("character"),
        "LBL_MAPBORDER" => Some("map"),
        _ => (crate::screens::tabs::TABS.iter())
            .find(|(button, _, _)| *button == tag)
            .map(|(_, _, screen)| *screen),
    }
}

/// Whether the HUD control `tag` opens a screen that a game built on kjk
/// leaves out (`ViewModel::shut`). The options button does not count. With
/// kjk's menu left out, a click on it asks for the game's own menu, so it
/// stays shown and lights up.
pub fn opens_shut(tag: &str, vm: &ViewModel) -> bool {
    opens(tag).is_some_and(|screen| screen != "options_in_game" && vm.shut(screen))
}

/// Which top-right quick-menu button (`MENU_BUTTONS`) `point` lies on,
/// returning the screen name from [`crate::screens::tabs::TABS`]. Returns
/// `None` when "Hide Quick Menu Buttons" is enabled. A button for a screen
/// that a game built on kjk leaves out is hidden (`state`), so it is not
/// found here either (`opens_shut`).
pub fn menu_button_at(gui: &Gui, vm: &ViewModel, point: [f32; 2]) -> Option<&'static str> {
    if crate::feedback::on(&vm.settings, crate::feedback::HIDE_MENU_BUTTONS) {
        return None;
    }
    crate::screens::tabs::TABS
        .iter()
        .filter(|&&(tag, _, _)| !opens_shut(tag, vm))
        .find_map(|&(tag, _, screen)| {
            gui.find(tag)
                .is_some_and(|control| within(rect_of(control), point))
                .then_some(screen)
        })
}

/// Which non-hostile target action button (`BTN_TARGET0..2`) `point` lies on
/// (for doors, containers, Security, NPCs, mines, and revives). Returns
/// `None` when there is no target, the target is busy, or the target is
/// hostile (hostile combat columns go through the combat mod's `on_press`).
pub fn target_action_at(gui: &Gui, vm: &ViewModel, point: [f32; 2]) -> Option<usize> {
    let target = vm.target.as_ref()?;
    if target.busy || target.classic_columns || (target.hostile && !classic(vm)) {
        return None;
    }
    (0..target.actions.len()).find(|&n| {
        gui.find(&format!("BTN_TARGET{n}"))
            .is_some_and(|control| within(rect_of(control), point))
    })
}

/// Which built-in classic KOTOR HUD button (`TB_PAUSE`, `TB_STEALTH`, or
/// `BTN_SWAPWEAPONS`) `point` lies on while a switchable combat mode is
/// active (`classic`). Used as a fallback when a layout patch does not
/// declare its own `on_press` binding for the control.
pub fn classic_button_at(
    gui: &Gui,
    vm: &ViewModel,
    point: [f32; 2],
) -> Option<crate::bus::HudAction> {
    if !classic(vm) {
        return None;
    }
    let hit = |tag: &str| {
        gui.find(tag)
            .is_some_and(|control| within(rect_of(control), point))
    };
    if hit("TB_PAUSE") {
        Some(crate::bus::HudAction::Pause)
    } else if hit("TB_STEALTH")
        && vm
            .hud
            .as_ref()
            .is_some_and(|hud| hud.stealth || hud.can_stealth)
    {
        Some(crate::bus::HudAction::Stealth)
    } else if hit(SWAP) {
        Some(crate::bus::HudAction::SwapWeapons)
    } else {
        None
    }
}

/// Whether `control` is an interactive HUD button/toggle that should show
/// KOTOR's hover highlight when the free pointer rests over it.
fn is_interactive_hud_control(control: &Control) -> bool {
    let tag = control.tag.as_str();
    if control.own.on_press.is_some()
        || control.own.on_right_click.is_some()
        || control.own.on_wheel_up.is_some()
        || control.own.on_wheel_down.is_some()
    {
        return true;
    }
    matches!(
        tag,
        "BTN_EQU"
            | "BTN_INV"
            | "BTN_CHAR"
            | "BTN_ABI"
            | "BTN_MSG"
            | "BTN_JOU"
            | "BTN_MAP"
            | "BTN_OPT"
            | "TB_PAUSE"
            | "TB_SOLO"
            | "TB_STEALTH"
            | "BTN_SWAPWEAPONS"
            | "BTN_CLEARALL"
            | "BTN_CLEARONE"
            | "BTN_CHAR1"
            | "LBL_CHAR1"
            | "LBL_LEVELUP1"
            | "BTN_CHAR2"
            | "BTN_CHAR3"
            | "LBL_MAPBORDER"
    ) || tag.starts_with("BTN_ACTION")
        || tag.starts_with("BTN_TARGET")
        || tag.starts_with("LBL_QUEUE")
}

/// Tag of the topmost visible, enabled interactive HUD control under `point`
/// (in `gui`'s layout frame pixels), for hover highlighting.
pub fn hover_tag_at(gui: &Gui, vm: &ViewModel, point: [f32; 2]) -> Option<String> {
    let local = [
        point[0] - gui.extent.left as f32,
        point[1] - gui.extent.top as f32,
    ];
    let (frame_w, frame_h) = gui.frame();
    if point[0] < 0.0 || point[1] < 0.0 || point[0] > frame_w as f32 || point[1] > frame_h as f32 {
        return None;
    }
    fn walk(
        controls: &[Control],
        vm: &ViewModel,
        local: [f32; 2],
        target_block_only: bool,
    ) -> Option<String> {
        for control in controls.iter().rev() {
            let mut st = state(control, vm);
            vm.bus.apply_bindings(control, &mut st);
            if st.hidden {
                continue;
            }
            if let Some(hit) = walk(&control.children, vm, local, target_block_only) {
                return Some(hit);
            }
            if target_block_only != in_block(&control.tag) {
                continue;
            }
            // The minimap and the leader's portrait stay shown when the
            // screen they open is left out, but they no longer light up.
            if opens_shut(&control.tag, vm) {
                continue;
            }
            if st.disabled || st.look.greyed || !is_interactive_hud_control(control) {
                continue;
            }
            if within(rect_of(control), local) {
                return Some(control.tag.clone());
            }
        }
        None
    }
    // The floating target block renders on top of corner HUD panels (such as
    // the minimap), so check its interactive controls before background HUD.
    walk(&gui.controls, vm, local, true).or_else(|| walk(&gui.controls, vm, local, false))
}

/// Whether `point` (in `gui`'s layout frame pixels) falls inside any visible,
/// non-pass-through HUD control (panels, labels, health bars, buttons), so
/// clicks on non-interactive HUD chrome like `LBL_NAME` or `PB_HEALTH` never
/// leak through to the 3D world (`CClientExoAppInternal::HandleMouseClickInWorld`).
pub fn any_blocking_at(gui: &Gui, vm: &ViewModel, point: [f32; 2]) -> bool {
    let local = [
        point[0] - gui.extent.left as f32,
        point[1] - gui.extent.top as f32,
    ];
    let (frame_w, frame_h) = gui.frame();
    if point[0] < 0.0 || point[1] < 0.0 || point[0] > frame_w as f32 || point[1] > frame_h as f32 {
        return false;
    }
    let max_w = frame_w as f32 * 0.75;
    let max_h = frame_h as f32 * 0.75;
    fn walk(controls: &[Control], vm: &ViewModel, local: [f32; 2], max_w: f32, max_h: f32) -> bool {
        for control in controls.iter().rev() {
            let mut st = state(control, vm);
            vm.bus.apply_bindings(control, &mut st);
            if st.hidden {
                continue;
            }
            if walk(&control.children, vm, local, max_w, max_h) {
                return true;
            }
            // The reticles, the edge arrow and the arrow area are plain
            // labels in KOTOR, and a label never takes the pointer. A click
            // on a reticle reaches the creature under it.
            let tag = control.tag.as_str();
            if tag == "LBL_RTWP_RETICLE"
                || tag == "LBL_RTWP_TARGET_RETICLE"
                || tag == "LBL_ARROW_MARGIN"
                || tag == "LBL_ARROW"
                || tag == "LBL_MOUSESCROLL"
            {
                continue;
            }
            let rect = rect_of(control);
            if rect[2] <= 0.0 || rect[3] <= 0.0 || (rect[2] > max_w && rect[3] > max_h) {
                continue;
            }
            if within(rect, local) {
                return true;
            }
        }
        false
    }
    walk(&gui.controls, vm, local, max_w, max_h)
}

/// Centre point (in `gui`'s layout frame pixels) of the visible HUD control
/// matching `tag` (case-insensitive), for scripted cursor placement (`ui cursor
/// hud TAG`).
pub fn control_centre(gui: &Gui, vm: &ViewModel, tag: &str) -> Option<[f32; 2]> {
    fn walk(controls: &[Control], vm: &ViewModel, tag: &str) -> Option<[f32; 2]> {
        for control in controls {
            let mut st = state(control, vm);
            vm.bus.apply_bindings(control, &mut st);
            if st.hidden {
                continue;
            }
            if control.tag.eq_ignore_ascii_case(tag) {
                let [left, top, width, height] = rect_of(control);
                return Some([left + width * 0.5, top + height * 0.5]);
            }
            if let Some(found) = walk(&control.children, vm, tag) {
                return Some(found);
            }
        }
        None
    }
    let local = walk(&gui.controls, vm, tag)?;
    Some([
        local[0] + gui.extent.left as f32,
        local[1] + gui.extent.top as f32,
    ])
}

/// KOTOR 2's weapon swap button. The HUD hides it, and the feat slot
/// (`FEAT`) stands on the action bar instead.
pub const SWAP: &str = "BTN_SWAPWEAPONS";

/// Whether `point` is inside `rect` (left, top, width, height).
fn within([left, top, width, height]: [f32; 4], [x, y]: [f32; 2]) -> bool {
    (left..left + width).contains(&x) && (top..top + height).contains(&y)
}

/// How the HUD shows a companion's `prefix` control.
fn companion_state(member: Option<&MemberView>, prefix: &str) -> ControlState {
    let Some(member) = member else {
        return hidden();
    };
    match prefix {
        "LBL_CHAR" => ControlState {
            fill: Some(member.portrait.clone().unwrap_or(String::new())),
            ..ControlState::default()
        },
        "PB_VIT" => vitality((member.hp, member.poisoned)),
        "PB_FORCE" if member.fp.1 > 0 => ControlState {
            value: Some(share(member.fp)),
            ..ControlState::default()
        },
        "PB_FORCE" => hidden(),
        _ => ControlState::default(),
    }
}

/// The icon a busy player's portrait carries (R10): the games' own art
/// (KOTOR 2's, as the skin's: the survey's Q6).
fn icon(busy: Busy) -> &'static str {
    match busy {
        Busy::Talking => "gui_mp_talkd",
        Busy::Shopping => "lbl_icredits",
        Busy::Pazaak => "pcards_pos_x",
        Busy::Asking => "lbl_iquest",
    }
}

/// A busy icon's side, half its portrait's width.
const ICON: f32 = 0.5;
/// The font of the exclamation over a request's icon.
const EXCLAIM_FONT: &str = "fnt_d16x16";

/// A busy icon where it stands: its portrait's top right, its art, and
/// whether an exclamation goes over it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BusyMark {
    pub rect: [f32; 4],
    pub icon: &'static str,
    pub exclaim: bool,
}

/// Each busy portrait's party place (0 the player's own), what it is in,
/// and where its icon stands: its portrait's top right.
fn placed_marks(gui: &Gui, vm: &ViewModel) -> Vec<(usize, Busy, [f32; 4])> {
    let own = vm.hud.as_ref().and_then(|hud| hud.busy);
    let companions = (1..=2).map(|place| vm.party.get(place).and_then(|member| member.busy));
    (0..)
        .zip(std::iter::once(own).chain(companions))
        .filter_map(|(place, busy)| {
            let portrait = gui.find(&format!("LBL_CHAR{}", place + 1))?;
            let [left, top, width, _] = rect_of(portrait);
            let side = (width * ICON).round();
            Some((place, busy?, [left + width - side, top, side, side]))
        })
        .collect()
}

/// The busy icons over `gui`'s portraits (placed by `place`): the
/// player's own (`HudView::busy`, `LBL_CHAR1`) and its companions'
/// (`MemberView::busy`, `LBL_CHAR2` and `3`), each at its portrait's top
/// right. On the host's screen (a request card up) a guest asking it in
/// has an exclamation over the icon, as text: the games have no such art.
pub fn busy_marks(gui: &Gui, vm: &ViewModel) -> Vec<BusyMark> {
    placed_marks(gui, vm)
        .into_iter()
        .map(|(_, busy, rect)| BusyMark {
            rect,
            icon: icon(busy),
            exclaim: busy == Busy::Asking && vm.requests.is_some(),
        })
        .collect()
}

/// The companion (its body, `MemberView::id`) whose pazaak icon is at `at`
/// (layout pixels): a click on it watches that player's match (R9a).
pub fn watch_at(gui: &Gui, vm: &ViewModel, [x, y]: [f32; 2]) -> Option<u32> {
    placed_marks(gui, vm)
        .into_iter()
        .find(|&(place, busy, rect)| place > 0 && busy == Busy::Pazaak && within(rect, [x, y]))
        .and_then(|(place, ..)| Some(vm.party.get(place)?.id))
}

/// The effect arrows' labels but their party slot: the good's (KOTOR's
/// `LBL_CMBTEFCTINC<n>`, an arrow up) and the bad's (`…RED<n>`, down), the
/// places their icons stack.
const GOOD_ARROW: &str = "LBL_CMBTEFCTINC";
const BAD_ARROW: &str = "LBL_CMBTEFCTRED";
/// A member's debilitated overlay but its party slot.
const DEBILITATED: &str = "LBL_DEBILATATED";

/// The most icons a companion's portrait and the leader's show (KOTOR's
/// most arrows, `CSWGuiMainInterfaceChar::DrawStack`).
const MOST: [usize; 2] = [5, 9];
/// An icon's side, in its arrow label's widths: small and compact, about
/// KOTOR's arrow (a remaster liberty: KOTOR draws arrows; its icons are on
/// the character sheet).
const ICON_SIDE: f32 = 0.8;
/// How much of each icon the next one leaves showing, in icon sides, while
/// the stack fits the portrait; a longer stack closes up to fit.
const ICON_REVEAL: f32 = 0.65;
/// The solid black square each icon sits on, its edge beyond the icon
/// (layout pixels): every icon a square however much of its picture is
/// clear (an item's, such as an energy shield's), each parted from the one
/// beneath.
const ICON_EDGE: f32 = 1.0;
const ICON_BACKING: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// One running effect's icon where it stacks: its picture, its place, and
/// the portrait it is clipped to.
#[derive(Debug, Clone, PartialEq)]
pub struct StackedIcon {
    pub icon: String,
    pub rect: [f32; 4],
    pub clip: [f32; 4],
}

/// Every portrait's effect icons (`MemberView::effects`), stacked where
/// KOTOR's `CSWGuiMainInterface::UpdatePortraits` and `DrawEffects` stack
/// its arrows: none on a debilitated member; else its good ones (capped,
/// `MOST`) about its `LBL_CMBTEFCTINC<n>`, each the next one down, and its
/// bad ones about `LBL_CMBTEFCTRED<n>`, each the next one up; the good
/// flush with their label's left, the bad with its right. Each shows
/// `ICON_REVEAL` of the one before, less when that would leave the
/// portrait, and the stack stays within it. The latest to take hold lies
/// on top.
pub fn effect_icons(gui: &Gui, vm: &ViewModel) -> Vec<StackedIcon> {
    if vm.hud.is_none() {
        return Vec::new();
    }
    let mut icons = Vec::new();
    for (place, member) in vm.party.iter().enumerate().take(3) {
        if member.debilitated {
            continue;
        }
        let slot = place + 1;
        let leader = usize::from(place == 0);
        let Some(portrait) = gui.find(&format!("LBL_CHAR{slot}")) else {
            continue;
        };
        let clip = rect_of(portrait);
        for (prefix, good) in [(GOOD_ARROW, true), (BAD_ARROW, false)] {
            let Some(label) = gui.find(&format!("{prefix}{slot}")) else {
                continue;
            };
            let kind: Vec<&str> = member
                .effects
                .iter()
                .filter(|effect| effect.good == good)
                .map(|effect| effect.icon.as_str())
                .take(MOST[leader])
                .collect();
            let Some(last) = kind.len().checked_sub(1) else {
                continue;
            };
            let [left, top, width, height] = rect_of(label);
            let side = (width * ICON_SIDE).round();
            let left = if good { left } else { left + width - side };
            let room = (clip[3] - side).max(0.0);
            let step = if last == 0 {
                0.0
            } else {
                (side * ICON_REVEAL).min(room / last as f32).floor()
            };
            let span = step * last as f32;
            let highest = top + (height - side - span) / 2.0;
            let highest = highest.clamp(clip[1], clip[1] + room - span);
            let (first, by) = if good {
                (highest, step)
            } else {
                (highest + span, -step)
            };
            icons.extend(kind.into_iter().enumerate().map(|(nth, icon)| StackedIcon {
                icon: icon.to_owned(),
                rect: [left, first + by * nth as f32, side, side],
                clip,
            }));
        }
    }
    icons
}

/// The effect icons drawn (`effect_icons`), each on its black square.
pub fn effects(gui: &Gui, vm: &ViewModel, painter: &mut Painter, out: &mut DrawList) {
    for stacked in effect_icons(gui, vm) {
        let Some(id) = painter.textures.texture(painter.source, &stacked.icon) else {
            continue;
        };
        let [left, top, width, height] = stacked.rect;
        let backing = [
            left - ICON_EDGE,
            top - ICON_EDGE,
            width + 2.0 * ICON_EDGE,
            height + 2.0 * ICON_EDGE,
        ];
        out.quads.push(Quad {
            clip: Some(stacked.clip),
            ..Quad::solid(backing, ICON_BACKING)
        });
        out.quads.push(Quad {
            additive: painter.textures.additive(id),
            clip: Some(stacked.clip),
            ..Quad::image(stacked.rect, id, [1.0; 4])
        });
    }
}

/// The player's vitality and Force bars, whose art the duel bars wear.
const VITALITY_BAR: &str = "PB_VIT1";
const FORCE_BAR: &str = "PB_FORCE1";
/// Where KOTOR 2's portrait bars stand in their art (`uibit_bar_vp_p` and
/// `uibit_bar_fp_p`, 64 × 128): u0, v0, u1, v1 round the frame, opaque,
/// round an inside a third opaque, its corners sloped on the side away
/// from the portrait (the vitality bar's left, the Force bar's right). The
/// rest of each texture is clear.
const VITALITY_UV: [f32; 4] = [29.0 / 64.0, 2.0 / 128.0, 49.0 / 64.0, 126.0 / 128.0];
const FORCE_UV: [f32; 4] = [15.0 / 64.0, 2.0 / 128.0, 35.0 / 64.0, 126.0 / 128.0];
/// A duel bar beside the portrait: its width (layout pixels; the vitality
/// bar's is 12) and the gap between bars.
const DUEL_WIDE: f32 = 7.0;
const DUEL_GAP: f32 = 2.0;

/// The art a duel bar is drawn with, as one of the HUD's portrait bars is:
/// its texture, where the bar stands in it (`VITALITY_UV`, `FORCE_UV`),
/// and its backing's colour (the layout's border colour, as recoloured
/// with the skin).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarArt {
    pub texture: TextureId,
    pub uv: [f32; 4],
    pub back: [f32; 3],
}

impl BarArt {
    /// The vitality bar's art in `gui` (the HUD's layout), drawn by
    /// `painter` (its source the layout's): sloped at its left.
    pub fn vitality(gui: &Gui, painter: &mut Painter) -> Option<BarArt> {
        BarArt::of(gui, painter, VITALITY_BAR, VITALITY_UV)
    }

    /// The Force bar's art, the vitality bar's mirror: sloped at its right.
    pub fn force(gui: &Gui, painter: &mut Painter) -> Option<BarArt> {
        BarArt::of(gui, painter, FORCE_BAR, FORCE_UV)
    }

    fn of(gui: &Gui, painter: &mut Painter, tag: &str, uv: [f32; 4]) -> Option<BarArt> {
        let bar = gui.find(tag)?;
        let fill = &bar.progress.as_ref()?.fill;
        let texture = painter.textures.texture(painter.source, fill)?;
        let back = painter.color(bar.border.as_ref().and_then(|border| border.color));
        Some(BarArt { texture, uv, back })
    }
}

/// How a duel bar stands: upright, filling up from its bottom (beside a
/// portrait, as KOTOR 2's own bars), or lying, filling rightward (over a
/// head; the art turned a quarter clockwise, so the vitality bar's sloped
/// side is up and the Force bar's down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stand {
    Upright,
    Lying,
}

/// `bar` drawn over `rect` as KOTOR 2 draws a portrait's bar: its art
/// tinted with the backing's colour over the whole bar, then tinted the
/// bar's colour over its share, cut (not squeezed) so the frame keeps its
/// shape; `alpha` fades both.
pub fn meter(art: BarArt, bar: &Bar, rect: [f32; 4], stand: Stand, alpha: f32) -> Vec<Quad> {
    let turns = match stand {
        Stand::Upright => 0,
        Stand::Lying => 1,
    };
    let [u0, v0, u1, v1] = art.uv;
    let [r, g, b] = art.back;
    let mut quads = vec![Quad {
        uv: art.uv,
        turns,
        ..Quad::image(rect, art.texture, [r, g, b, alpha])
    }];
    let share = bar.share.clamp(0.0, 1.0);
    let mut color = bar.color;
    color[3] *= alpha;
    if color[3] > 0.0 && share > 0.0 {
        let [left, top, width, height] = rect;
        // Either way the bar fills from the art's bottom end.
        let filled = match stand {
            Stand::Upright => [left, top + height * (1.0 - share), width, height * share],
            Stand::Lying => [left, top, width * share, height],
        };
        quads.push(Quad {
            uv: [u0, v1 - (v1 - v0) * share, u1, v1],
            turns,
            ..Quad::image(filled, art.texture, color)
        });
    }
    quads
}

/// The player's Stamina bar (`HudView::duel`) as a thin copy of KOTOR 2's
/// portrait bars, upright left of its vitality bar and as tall, level with
/// it. `gui` is the HUD's layout as placed (`place`, which stretched it
/// down by `stretch`). The bar's width and the gap between it and the
/// vitality bar are stretched as much, so that it keeps its shape beside
/// the vitality bar. The bar is kjk's own: KOTOR 2's HUD has none.
pub fn duel_bars(gui: &Gui, vm: &ViewModel, art: BarArt, stretch: f32, out: &mut DrawList) {
    let (Some(bars), Some(vitality)) = (
        vm.hud.as_ref().and_then(|hud| hud.duel.as_ref()),
        gui.find(VITALITY_BAR),
    ) else {
        return;
    };
    // The vitality bar's frame within its control, as its art places it.
    let [left, top, width, height] = rect_of(vitality);
    let [u0, v0, _, v1] = VITALITY_UV;
    let (frame_left, frame_top) = (left + width * u0, top + height * v0);
    let tall = height * (v1 - v0);
    let x = frame_left - (DUEL_GAP + DUEL_WIDE) * stretch;
    let rect = [x, frame_top, DUEL_WIDE * stretch, tall];
    out.quads
        .extend(meter(art, &bars.points, rect, Stand::Upright, 1.0));
}

/// The busy icons drawn (`busy_marks`).
pub fn busy(gui: &Gui, vm: &ViewModel, painter: &mut Painter, out: &mut DrawList) {
    for mark in busy_marks(gui, vm) {
        if let Some(id) = painter.textures.texture(painter.source, mark.icon) {
            out.quads.push(Quad {
                additive: painter.textures.additive(id),
                ..Quad::image(mark.rect, id, [1.0; 4])
            });
        }
        if mark.exclaim {
            let [r, g, b] = painter.palette.hilight;
            let centred = align::CENTRE | align::MIDDLE;
            painter.text(EXCLAIM_FONT, b"!", mark.rect, centred, [r, g, b, 1.0], out);
        }
    }
}

/// Where each companion portrait played by another player names that
/// player, and the name: the portrait's bottom left, "P2" for the second
/// seat's player, as co-op games name their players.
pub fn player_marks(gui: &Gui, vm: &ViewModel) -> Vec<([f32; 4], Vec<u8>)> {
    (1..=2usize)
        .filter_map(|place| {
            let seat = vm.party.get(place)?.played_by?;
            let portrait = gui.find(&format!("LBL_CHAR{}", place + 1))?;
            let [left, top, width, height] = rect_of(portrait);
            let tall = BADGE_TALL.min(height);
            let rect = [left + 2.0, top + height - tall, width - 2.0, tall];
            Some((rect, format!("P{}", u16::from(seat) + 1).into_bytes()))
        })
        .collect()
}

/// The players' names over their portraits drawn (`player_marks`).
pub fn players(gui: &Gui, vm: &ViewModel, painter: &mut Painter, out: &mut DrawList) {
    let color = painter.palette.hilight;
    for (rect, name) in player_marks(gui, vm) {
        ringed(
            painter,
            &name,
            rect,
            align::LEFT | align::MIDDLE,
            color,
            out,
        );
    }
}

/// A pad's buttons' height over an action slot (layout pixels).
pub(crate) const BADGE_TALL: f32 = 14.0;

/// Writes `words` small (`EXCLAIM_FONT`) in `color`, ringed in black so
/// they read over any icon. They are placed in `rect` by `place`.
pub(crate) fn ringed(
    painter: &mut Painter,
    words: &[u8],
    rect: [f32; 4],
    place: i32,
    color: [f32; 3],
    out: &mut DrawList,
) {
    let [x, y, w, h] = rect;
    for [dx, dy] in [[-1.0, 0.0], [1.0, 0.0], [0.0, -1.0], [0.0, 1.0]] {
        let moved = [x + dx, y + dy, w, h];
        painter.text(EXCLAIM_FONT, words, moved, place, [0.0, 0.0, 0.0, 1.0], out);
    }
    let [r, g, b] = color;
    painter.text(EXCLAIM_FONT, words, rect, place, [r, g, b, 1.0], out);
}

/// Each action slot's key at the top of its button and the uses left at
/// its bottom right, small and ringed in black (the layout's own count
/// shares the icon's corner with the key, so it is drawn here instead).
pub fn action_keys(gui: &Gui, vm: &ViewModel, painter: &mut Painter, out: &mut DrawList) {
    let Some(hud) = vm.hud.as_ref() else {
        return;
    };
    if classic(vm) {
        if hud.classic_bar.is_empty() {
            return;
        }
        let frames = hud
            .classic_bar
            .iter()
            .enumerate()
            .filter_map(|(nth, slot)| {
                let button = gui.find(&format!("BTN_ACTION{nth}"))?;
                Some((slot, rect_of(button)))
            });
        slot_marks(frames, painter, out);
        return;
    }
    let slots = (hud.bar.iter().enumerate())
        .filter(|(_, slot)| !slot.unreached)
        .map(|(nth, slot)| (nth.to_string(), slot));
    let extra =
        (EXTRA.iter().zip(hud.extra())).filter_map(|(tag, slot)| Some((tag.to_string(), slot?)));
    let controls = slots.chain(extra).filter_map(|(nth, slot)| {
        let button = gui.find(&format!("BTN_ACTION{nth}"))?;
        let icon = gui.find(&format!("LBL_ACTION{nth}"))?;
        Some((slot, [button, icon]))
    });
    let controls: Vec<_> = controls.collect();
    slot_stacks(
        controls.iter().map(|(slot, drawn)| {
            let [button, icon] = drawn.map(|control| (control, state(control, vm)));
            (*slot, [button, icon])
        }),
        painter,
        out,
    );
    // On a controller each of a set's slots its face button alone, without the
    // set's chord, which the action bar setup page says (`HudBadges::SetTag`).
    let heads = if HUD_BADGES == HudBadges::SetTag && vm.pad_playing {
        crate::screens::action_bar::heads_of(&hud.bar)
    } else {
        [None, None]
    };
    let marked: Vec<(Option<usize>, BarSlot, [f32; 4])> = controls
        .iter()
        .map(|(slot, [button, _])| {
            let mut shown = (*slot).clone();
            let at = (hud.bar.iter()).position(|own| std::ptr::eq(own, *slot));
            let headed =
                at.is_some_and(|at| heads.get(at / CROSS_SLOTS).is_some_and(Option::is_some));
            if headed
                && let Some((_, face)) =
                    (shown.key.badge.as_deref()).and_then(crate::screens::action_bar::split_badge)
            {
                shown.key.badge = Some(face);
            }
            // Slots 9 and 10 have their whole chord over them instead
            // (`extra_tags`).
            if over_slot(at, vm.pad_playing) && shown.key.badge.is_some() {
                shown.key = KeyLabel::default();
            }
            (at, shown, rect_of(button))
        })
        .collect();
    let over: Vec<(String, [f32; 4])> = controls
        .iter()
        .filter_map(|(slot, [button, _])| {
            let at = (hud.bar.iter()).position(|own| std::ptr::eq(own, *slot));
            let badge = slot.key.badge.clone()?;
            over_slot(at, vm.pad_playing).then(|| (badge, rect_of(button)))
        })
        .collect();
    // The set whose buttons fire slots now, lit (`HUD_CHORD_LIT`): a soft
    // glow behind each of its face buttons, drawn before them.
    let lit = if HUD_CHORD_LIT && HUD_BADGES == HudBadges::SetTag && vm.pad_playing {
        Some(hud.set_lit)
    } else {
        None
    };
    // Each slot's face button as its set is lit (`lit_look`); the rest of
    // the slot as ever.
    // The small set's slots show no buttons (`SMALL_SET_GLYPHS`): each
    // set's fade out as it shrinks and in as it grows, with the swap.
    let fading = !SMALL_SET_GLYPHS && HUD_BADGES == HudBadges::SetTag && vm.pad_playing;
    let modifier = modifier_name(vm);
    let swap = hud.set_swap.clamp(0.0, 1.0);
    let looked = marked.iter().map(|(at, slot, rect)| {
        let badge = at.and_then(|at| hud.bar.get(at)?.key.badge.as_deref());
        let look = lit
            .zip(*at)
            .and_then(|(lit, at)| slot_lit(at, badge, lit, &modifier))
            .map_or(UNLIT, lit_look);
        let shown = at.map_or(1.0, |at| glyphs_shown(at, &heads, swap, fading));
        (slot, *rect, look, shown)
    });
    slot_marks_looked(looked, painter, out);
    // A tag of slot 9 or 10 lights with the chord modifier only where its
    // chord is on it: one on a button alone, or on another, stays at rest,
    // whatever the main set's slots are bound to.
    let tag_look = |badge: &str| {
        lit.map_or(UNLIT, |lit| {
            lit_look(extra_tag_lit(badge, lit[0], &modifier))
        })
    };
    // Only the slots shown: the second set's, left out while Second set is
    // unbound, keep their places, where slots 9 and 10 then stand.
    let shown: Vec<bool> = (0..2 * CROSS_SLOTS)
        .map(|at| hud.bar.get(at).is_some_and(|slot| !slot.unreached))
        .collect();
    extra_tags(gui, (&over, &shown), &tag_look, painter, out);
    action_label(gui, vm, painter, out);
}

/// How the HUD's action slots name their buttons on a controller.
/// Only the one `HUD_BADGES` names is made.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HudBadges {
    /// Each slot its whole chord ("LB + Y").
    PerSlot,
    /// Each slot its face button alone. The buttons a set's slots share, LB
    /// by slots 1 to 4 and LB + RB by 5 to 8 as bound, are over it on the
    /// action bar setup page alone.
    SetTag,
}

/// The look chosen: `SetTag`. `PerSlot`, the HUD as it was, is kept to
/// switch back to.
pub(crate) const HUD_BADGES: HudBadges = HudBadges::SetTag;

/// How tall slots 9 and 10's chords are over them (`extra_tags`), and the
/// room under each (layout pixels).
const SET_TAG_LEAST: f32 = 14.0;
const SET_TAG_GAP: f32 = 2.0;

/// Whether action slot `at` (from 0) has its whole chord over it rather
/// than in it (`extra_tags`): slots 9 and 10 on a controller, which belong
/// to no set.
fn over_slot(at: Option<usize>, pad: bool) -> bool {
    HUD_BADGES == HudBadges::SetTag && pad && at.is_some_and(|at| at >= 2 * CROSS_SLOTS)
}

/// Draws each of slots 9 and 10's chords (`over_slot`) over its slot, as
/// tall as `SET_TAG_LEAST`, so the two
/// buttons can be read, with `look`. Each is centred over its slot and may
/// reach past its sides. One that would cover a slot of the sets moves
/// right of it (`shown`, by slot: a slot left out is none). One that would
/// touch one drawn before it stands a row
/// higher, still over its slot, so they never overlap; past `EXTRA_ROWS`
/// rows it moves right of the last instead.
fn extra_tags(
    gui: &Gui,
    (tags, shown): (&[(String, [f32; 4])], &[bool]),
    look: &dyn Fn(&str) -> [f32; 2],
    painter: &mut Painter,
    out: &mut DrawList,
) {
    let sets: Vec<[f32; 4]> = (0..2 * CROSS_SLOTS)
        .filter(|at| shown.get(*at).copied().unwrap_or(true))
        .filter_map(|at| gui.find(&format!("BTN_ACTION{at}")))
        .filter(|button| button.extent.width > 0)
        .map(rect_of)
        .collect();
    let crosses = |[x, y, w, h]: [f32; 4], [l, t, wide, tall]: [f32; 4]| {
        x < l + wide && l < x + w && y < t + tall && t < y + h
    };
    let tall = SET_TAG_LEAST;
    // Where a tag `wide` wide stands in `row` over a slot whose middle is
    // `middle` and whose top is `top`: moved right of any set's slot it
    // would cover.
    let placed_at = |middle: f32, top: f32, wide: f32, row: usize| {
        let top = top - (SET_TAG_GAP + tall) * (row + 1) as f32;
        let mut left = middle - wide / 2.0;
        while let Some(right) = (sets.iter())
            .filter(|slot| crosses([left, top, wide, tall], **slot))
            .map(|[l, _, w, _]| l + w)
            .reduce(f32::max)
        {
            left = right + SET_TAG_GAP;
        }
        [left, top, wide, tall]
    };
    let apart = |[l, t, w, h]: [f32; 4]| {
        [
            l - SET_TAG_GAP,
            t - SET_TAG_GAP,
            w + 2.0 * SET_TAG_GAP,
            h + 2.0 * SET_TAG_GAP,
        ]
    };
    let mut drawn: Vec<[f32; 4]> = Vec::new();
    for &(ref badge, [x, y, w, _]) in tags {
        let wide = (painter.badge_aspect(badge)).map_or(w, |aspect| aspect * tall);
        let middle = x + w / 2.0;
        let free = (0..EXTRA_ROWS)
            .map(|row| placed_at(middle, y, wide, row))
            .find(|area| !drawn.iter().any(|other| crosses(apart(*area), *other)));
        let area = free.unwrap_or_else(|| {
            let [left, top, ..] = placed_at(middle, y, wide, 0);
            let after = (drawn.iter())
                .map(|[l, _, w, _]| l + w)
                .fold(left, f32::max);
            [after + SET_TAG_GAP, top, wide, tall]
        });
        drawn.push(area);
        badge_looked(painter, badge, area, look(badge), out);
    }
}

/// How lit a tag of slot 9 or 10 (`extra_tags`) is, its chord's picture
/// `badge` and the chord modifier held `lit` that much: as lit where its
/// chord is on the chord modifier (`on_modifier`), else at rest, as the
/// modifier plays no part in it (a button alone, or another modifier).
/// So with the main set's slots bound apart too.
pub fn extra_tag_lit(badge: &str, lit: f32, modifier: &str) -> f32 {
    if on_modifier(badge, modifier) {
        lit
    } else {
        0.0
    }
}

/// The chord modifier as a chord's picture names it (`modifier_name`):
/// "lb" on LB, else its button's settings name, "lefttrigger2" for LT.
pub fn modifier_name(vm: &ViewModel) -> String {
    let key = (vm.pad_keys.iter())
        .find(|row| row.action == crate::screens::key_mapping::PAD_MODIFIER)
        .map_or(crate::screens::key_mapping::PAD_SHIFT, |row| {
            row.key.as_str()
        });
    if key == crate::screens::key_mapping::PAD_SHIFT {
        "lb".to_string()
    } else {
        key.to_ascii_lowercase()
    }
}

/// Whether a chord's picture `badge` (`kjkpad_xbox_lb+south`) is of a
/// chord on the chord `modifier` (`modifier_name`: LB, or the button it
/// was moved to, "kjkpad_xbox_lefttrigger2+south").
pub(crate) fn on_modifier(badge: &str, modifier: &str) -> bool {
    (crate::screens::action_bar::split_badge(badge))
        .and_then(|(head, _)| head.rsplit_once('_').map(|(_, chord)| chord == modifier))
        .unwrap_or(false)
}

/// How lit slot `at` (from 0) is, its chord's picture `badge` and the sets
/// `lit` that much (`HudView::set_lit`): a slot of the main set with the
/// chord modifier held only where its own chord is on it (one bound
/// apart, with no tag, on another button or alone stays at rest), a slot
/// of the second set with Second set held, and none of slots 9 and 10,
/// which their tags light (`extra_tag_lit`).
pub fn slot_lit(at: usize, badge: Option<&str>, lit: [f32; 2], modifier: &str) -> Option<f32> {
    match at / CROSS_SLOTS {
        0 => Some(if badge.is_some_and(|badge| on_modifier(badge, modifier)) {
            lit[0]
        } else {
            0.0
        }),
        1 => Some(lit[1]),
        _ => None,
    }
}

/// How much of slot `at`'s buttons (from 0) the HUD shows on a controller
/// (`SMALL_SET_GLYPHS`, `fading`), the sets `swap` through their swap and
/// `heads` their tags: a set's fade as it shrinks and grow back as it
/// grows, only where the set has its tag; one whose slots are bound apart
/// has none and keeps its slots' whole chords, small or not.
pub fn glyphs_shown(at: usize, heads: &[Option<String>; 2], swap: f32, fading: bool) -> f32 {
    match at / CROSS_SLOTS {
        0 if fading && heads[0].is_some() => 1.0 - swap,
        1 if fading && heads[1].is_some() => swap,
        _ => 1.0,
    }
}

/// How many rows the tags of slots 9 and 10 may stand in over their slots
/// (`extra_tags`) before one moves aside instead.
const EXTRA_ROWS: usize = 2;

/// A trial: the HUD marks the set whose buttons fire slots now, the main
/// set while the chord modifier is held and the second set while Second
/// set is (`HudView::set_lit`). At rest each set's face buttons
/// are drawn a little faint (`LIT_REST`); the set held rises to full and
/// a little larger (`LIT_SCALE`), centred where they stand, and the slots'
/// own pictures and frames with them (`slot_opacity`). False draws them all as
/// ever.
pub(crate) const HUD_CHORD_LIT: bool = true;

/// How long the lit set takes to light up or go out (ms,
/// `HudView::set_lit`).
pub const SET_LIT_MS: f32 = 80.0;

/// Whether the HUD's small set (slots 5 to 8 at rest, 1 to 4 swapped)
/// shows its slots' buttons on a controller. False: only its chord tag
/// tells how to reach it, and its slots show neither their face buttons
/// nor the buttons that fire an item (a medpac's, a mine's), which want
/// the chord too. Each set's fade with the swap's progress
/// (`HudView::set_swap`), so a swap turned back part way turns them back.
/// True shows them on both sets, as before.
pub(crate) const SMALL_SET_GLYPHS: bool = false;

/// The opacity of the frames of the HUD's small set of action slots on a
/// controller, of the large set's (1.0: as bright as the large set's,
/// which turns this off). Only the frames: the slots' pictures keep their
/// own. Through the swap each set's frames go from one to the other with
/// its progress (`HudView::set_swap`), so a swap turned back part way
/// turns them back. Slots 9 and 10, always small and never swapped,
/// are always this dim.
pub const SMALL_SET_RIM: f32 = 0.45;

/// The opacity `SMALL_SET_RIM` gives the frame of action slot `slot`
/// (from 0) on a controller, the sets `swap` of the way through their
/// swap; `None` where it keeps its own (the keys, or `SMALL_SET_RIM` at
/// 1.0).
pub(crate) fn small_set_rim(slot: usize, swap: f32, pad: bool) -> Option<f32> {
    let swap = swap.clamp(0.0, 1.0);
    let small = match slot / CROSS_SLOTS {
        0 => swap,
        1 => 1.0 - swap,
        // Slots 9 and 10 are always small, and never swap.
        _ => 1.0,
    };
    let rim = 1.0 - (1.0 - SMALL_SET_RIM) * small;
    (pad && rim < 1.0).then_some(rim)
}

/// A set's tag and face buttons at rest: their opacity (`HUD_CHORD_LIT`).
pub(crate) const LIT_REST: f32 = 0.7;
/// How much larger a lit set's tag and face buttons are drawn, fully lit.
pub(crate) const LIT_SCALE: f32 = 1.08;

/// How opaque slot `at`'s frame and its picture are (from 0): on a controller a
/// set at rest is as faint as its buttons (`LIT_REST`), and comes up with them
/// as its chord is held (`slot_lit`), so that a slot lights as one. One in use
/// (`BarSlot::lit`: a readied grenade, the feat attack on) stays whole. The small
/// set's frames are fainter already (`small_set_rim`) and are not made more so.
/// `None` where both are whole: the keys', and a remote droid's row.
pub fn slot_opacity(at: usize, hud: &HudView, vm: &ViewModel) -> [Option<f32>; 2] {
    let pad = vm.pad_playing && !hud.row;
    let rim = small_set_rim(at, hud.set_swap, pad);
    let slot = hud
        .bar
        .get(at)
        .filter(|slot| pad && HUD_CHORD_LIT && !slot.lit);
    let rest = slot
        .and_then(|slot| {
            slot_lit(
                at,
                slot.key.badge.as_deref(),
                hud.set_lit,
                &modifier_name(vm),
            )
        })
        .map(|amount| lit_look(amount)[0]);
    let frame = match (rim, rest) {
        (Some(rim), Some(rest)) => Some(rim.min(rest)),
        (rim, rest) => rim.or(rest),
    };
    [frame, rest]
}

/// A button picture's look: its opacity and its scale round its middle.
const UNLIT: [f32; 2] = [1.0, 1.0];

/// The look of a set's tag and face buttons `amount` lit (0 at rest, 1
/// held): from `LIT_REST` opaque at their size to whole and `LIT_SCALE`.
fn lit_look(amount: f32) -> [f32; 2] {
    let amount = amount.clamp(0.0, 1.0);
    [
        LIT_REST + (1.0 - LIT_REST) * amount,
        1.0 + (LIT_SCALE - 1.0) * amount,
    ]
}

/// The button picture `name` as `Painter::badge` draws it in `area`, with
/// `look` (opacity and scale round the area's middle).
fn badge_looked(
    painter: &mut Painter,
    name: &str,
    [x, y, w, h]: [f32; 4],
    [alpha, scale]: [f32; 2],
    out: &mut DrawList,
) {
    if [alpha, scale] == UNLIT {
        painter.badge(name, [x, y, w, h], out);
        return;
    }
    let [wide, tall] = [w * scale, h * scale];
    let area = [x + (w - wide) / 2.0, y + (h - tall) / 2.0, wide, tall];
    let mut drawn = DrawList::default();
    painter.badge(name, area, &mut drawn);
    for mut quad in drawn.quads {
        quad.color[3] *= alpha;
        out.quads.push(quad);
    }
}

/// How many action slots a controller uses. They stand in a cross.
pub(crate) const CROSS_SLOTS: usize = 4;

/// Where the first four action slots stand while a controller plays. They
/// stand in a cross, as the controller's four face buttons do. Slot 1 (A) is
/// at the bottom, slot 2 (B) at the right, slot 3 (X) at the left and slot 4
/// (Y) at the top. Each slot is `wide` by `tall` and `gap` from the next.
/// Returns each slot's left and top, measured from the cross's top left
/// corner, and the cross's width and height.
pub(crate) fn cross([wide, tall]: [i32; 2], gap: i32) -> ([[i32; 2]; CROSS_SLOTS], [i32; 2]) {
    let (across, down) = (wide + gap, tall + gap);
    let places = [
        [across, down],
        [2 * across, down / 2],
        [0, down / 2],
        [across, 0],
    ];
    (places, [2 * across + wide, down + tall])
}

/// How long the controller's two sets of action slots take to swap places
/// and sizes, either way (ms): slots 1 to 4, the main set, and slots 5 to
/// 8, the second set, which the second set's chord (LB with RB held)
/// uses. One line to tune.
pub const SET_SWAP_MS: f32 = 220.0;

/// The second set's size at rest, as a share of the main set's.
pub const SMALL_SET: f32 = 0.55;
/// How far past its place at rest a set swings to the right through the swap, as
/// a share of the main set's width: room that what stands after them keeps.
const SWAP_REACH: f32 = 0.02;

/// How far the sets' orbit bends off the straight line between their
/// places, as a share of half that line: the set going over it, and the
/// set going under it (less, so that it stays clear of the window's
/// bottom edge).
const ORBIT_OVER: f32 = 0.35;
const ORBIT_UNDER: f32 = 0.12;

/// `share` (0 to 1) of a swap eased in and out (cubic): slow from rest,
/// fast through the middle, slow into place. A swap turned back part way
/// eases back through the same curve from where it stands.
pub fn eased(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    if share < 0.5 {
        4.0 * share * share * share
    } else {
        1.0 - (-2.0 * share + 2.0).powi(3) / 2.0
    }
}

/// The point `swap` (0 to 1) of the way from `from` to `to` on an orbit
/// about their midpoint: a half turn, bent flat (`ORBIT_OVER`,
/// `ORBIT_UNDER`), so that two sets going opposite ways pass round each
/// other.
fn orbit(from: [f32; 2], to: [f32; 2], swap: f32) -> [f32; 2] {
    let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    let out = [from[0] - middle[0], from[1] - middle[1]];
    let turn = std::f32::consts::PI * swap;
    // Square to `out`, turned toward the top of the screen for a set
    // going right.
    let square = [-out[1], out[0]];
    let bend = if square[1] < 0.0 {
        ORBIT_OVER
    } else {
        ORBIT_UNDER
    };
    [
        middle[0] + out[0] * turn.cos() + square[0] * turn.sin() * bend,
        middle[1] + out[1] * turn.cos() + square[1] * turn.sin() * bend,
    ]
}

/// Where each of a controller's `slots` action slots stands (left, top,
/// width, height), measured from the main set's top left corner, with
/// the two sets `swap` of the way through their swap (eased, 0 at rest,
/// 1 swapped): slots 1 to 4 in a cross (`cross`) of slots `wide` by `tall`
/// `gap` apart, slots 5 to 8 in a cross `SMALL_SET` the size at its
/// bottom right, its bottom edge on the main set's, and slots 9 and 10,
/// where a controller reaches them, as small as the second set and after
/// it, or after the main set where the second set is left out (`second`
/// false: Second set unbound). Swapping, the two crosses go round each other on an orbit
/// (`orbit`) and change sizes, so that swapped the second set stands
/// whole where the main set was and the main set small in its place.
/// Also the width the slots take at rest.
pub fn two_sets(
    [wide, tall]: [i32; 2],
    gap: i32,
    swap: f32,
    (slots, second): (usize, bool),
) -> (Vec<[f32; 4]>, f32) {
    let (places, [cross_wide, cross_tall]) = cross([wide, tall], gap);
    let [wide, tall, gap] = [wide, tall, gap].map(|side| side as f32);
    let [cross_wide, cross_tall] = [cross_wide, cross_tall].map(|side| side as f32);
    let small = SMALL_SET;
    let main_box = [0.0, 0.0, cross_wide, cross_tall];
    let small_box = [
        cross_wide + gap,
        cross_tall * (1.0 - small),
        cross_wide * small,
        cross_tall * small,
    ];
    let centre = |[left, top, wide, tall]: [f32; 4]| [left + wide / 2.0, top + tall / 2.0];
    let set = |from: [f32; 4], to: [f32; 4], scale_from: f32, scale_to: f32| {
        let [x, y] = orbit(centre(from), centre(to), swap);
        let scale = scale_from + (scale_to - scale_from) * swap;
        places.map(|[left, top]| {
            [
                x + (left as f32 - cross_wide / 2.0) * scale,
                y + (top as f32 - cross_tall / 2.0) * scale,
                wide * scale,
                tall * scale,
            ]
        })
    };
    let mut rects: Vec<[f32; 4]> = set(main_box, small_box, 1.0, small).to_vec();
    rects.extend(set(small_box, main_box, small, 1.0));
    let after = if second {
        small_box[0] + small_box[2] + cross_wide * SWAP_REACH
    } else {
        main_box[2]
    };
    let mut right = after;
    for nth in 8..slots.max(8) {
        let left = after + gap + (nth - 8) as f32 * (wide + gap) * small;
        rects.push([left, cross_tall - tall * small, wide * small, tall * small]);
        right = left + wide * small;
    }
    rects.truncate(slots);
    (rects, right)
}

/// How many action slots the HUD's layout has. KOTOR 2's layout has six.
const LAYOUT_SLOTS: usize = 6;

/// How many action slots the bar has (`sim::combat::bar::SLOTS`).
const BAR_SLOTS: usize = 10;

/// `gui` with the action slots the layout does not have. KOTOR 2's layout
/// has six action slots, and the bar has ten. Each slot after the sixth is
/// a copy of the sixth slot's frame and icon, and stands one slot's step
/// to the right of the slot before it. A slot's step is how far the second
/// slot stands from the first. The HUD draws a slot only while the view
/// lists it (`state`). The Form slot and the feat slot (`EXTRA`) are copies
/// too. They stand after the last of the `shown` slots, in that order, and
/// `extras` tells which of them the HUD draws. The frame round the row
/// (`BAR_FRAME`) is one step wider for each slot after the sixth that the
/// HUD draws, so it stands round every one of them.
pub fn bar_extra(gui: &mut Gui, shown: usize, extras: [bool; EXTRA.len()]) {
    let left = |nth: usize| {
        gui.find(&format!("BTN_ACTION{nth}"))
            .map(|slot| slot.extent.left)
    };
    let (Some(first), Some(second)) = (left(0), left(1)) else {
        return;
    };
    let step = second - first;
    let last = LAYOUT_SLOTS - 1;
    let row = shown.clamp(LAYOUT_SLOTS, BAR_SLOTS);
    // Each extra slot stands one step after the last slot drawn before it.
    let places: Vec<usize> = (0..EXTRA.len())
        .map(|nth| row + extras[..nth].iter().filter(|drawn| **drawn).count())
        .collect();
    for prefix in ["BTN_ACTION", "LBL_ACTION"] {
        let Some(at) =
            (gui.controls.iter()).position(|control| control.tag == format!("{prefix}{last}"))
        else {
            continue;
        };
        let copy = |tag: String, nth: usize| {
            let mut copy = gui.controls[at].clone();
            copy.tag = tag;
            shift_all(&mut copy, (step * (nth - last) as i32, 0));
            copy
        };
        let mut copies: Vec<Control> = (LAYOUT_SLOTS..BAR_SLOTS)
            .map(|nth| copy(format!("{prefix}{nth}"), nth))
            .collect();
        copies.extend(
            (EXTRA.iter().zip(&places)).map(|(tag, nth)| copy(format!("{prefix}{tag}"), *nth)),
        );
        gui.controls.splice(at + 1..at + 1, copies);
    }
    let more = row - LAYOUT_SLOTS + extras.iter().filter(|drawn| **drawn).count();
    if let Some(frame) = (gui.controls.iter_mut()).find(|control| control.tag == BAR_FRAME) {
        frame.extent.width += step * more as i32;
    }
}

/// The tag ending of KOTOR 2's Form slot (`BTN_ACTIONFORM` and
/// `LBL_ACTIONFORM`), which `bar_extra` makes from the sixth slot's frame
/// and icon. It shows the Form in use (`HudView::form`).
pub const FORM: &str = "FORM";

/// The tag ending of the feat slot (`BTN_ACTIONFEAT` and `LBL_ACTIONFEAT`),
/// made as the Form slot is. It shows the feat attack in use
/// (`HudView::feat`).
pub const FEAT: &str = "FEAT";

/// The slots after the action bar's own, in the order they stand: the Form
/// slot, then the feat slot (`HudView::extra`).
pub const EXTRA: [&str; 2] = [FORM, FEAT];

/// The extra slot (`EXTRA`) that `tag` is a frame or an icon of, by its
/// place in `EXTRA`, and whether it is the icon.
fn extra_of(tag: &str) -> Option<(usize, bool)> {
    ["BTN_ACTION", "LBL_ACTION"]
        .iter()
        .enumerate()
        .find_map(|(icon, prefix)| {
            let ending = tag.strip_prefix(prefix)?;
            let nth = EXTRA.iter().position(|extra| *extra == ending)?;
            Some((nth, icon == 1))
        })
}

/// The frame round the row of action slots.
const BAR_FRAME: &str = "LBL_MOULDING3";

/// `gui` (placed by `place`) with the action slots a controller reaches in
/// two sets (`two_sets`), for a player who plays with a controller: the
/// first four in a cross, as the face buttons stand, and slots 5 to 8 in a
/// smaller cross at its bottom right, `swap` (eased, 0 to 1) of the way
/// through swapping the two; `slots` slots in all (`HudView::bar`). The
/// main cross keeps the row's left edge and its bottom edge, so it stays
/// in the window's bottom left corner. Two slots of a cross are as far
/// apart as two slots of the row are. The Form and feat slots stand right
/// of it all, level with the main cross's middle row. The frame round the
/// row is drawn only round a row (`state` hides it while a controller
/// plays). `second` is false where the second set is left out (Second set
/// unbound): slots 9 and 10 then stand after the main set.
pub fn bar_cross(gui: &mut Gui, swap: f32, (slots, second_set): (usize, bool)) {
    let extent = |nth: usize| {
        gui.find(&format!("BTN_ACTION{nth}"))
            .map(|slot| slot.extent)
    };
    let (Some(first), Some(second)) = (extent(0), extent(1)) else {
        return;
    };
    let gap = (second.left - first.left - first.width).max(0);
    let (places, [_, tall]) = cross([first.width, first.height], gap);
    let (rects, right) = two_sets([first.width, first.height], gap, swap, (slots, second_set));
    let top = first.top + first.height - tall;
    let at = |[left, top_at, wide, high]: [f32; 4]| Rect {
        left: first.left + left.round() as i32,
        top: top + top_at.round() as i32,
        width: wide.round() as i32,
        height: high.round() as i32,
    };
    // The Form slot stands right of the slots, level with the main
    // cross's middle row. The feat slot moves with it, so it keeps its
    // place beside the Form slot.
    let form = (gui.find(&format!("BTN_ACTION{FORM}")))
        .map(|slot| slot.extent)
        .map(|from| {
            (
                first.left + right.round() as i32 + gap - from.left,
                top + places[1][1] - from.top,
            )
        });
    // Each slot's frame as the layout has it, which its icon stands in,
    // and how thick the frame's edge is (layout pixels).
    let frames: Vec<Rect> = (0..rects.len())
        .map(|nth| extent(nth).unwrap_or(first))
        .collect();
    let edges: Vec<f32> = (0..rects.len())
        .map(|nth| {
            (gui.find(&format!("BTN_ACTION{nth}")))
                .and_then(|slot| slot.border.as_ref())
                .map_or(0.0, |border| border.dimension.max(0) as f32)
        })
        .collect();
    for control in &mut gui.controls {
        if let Some(by) = form.filter(|_| extra_of(&control.tag).is_some()) {
            shift_all(control, by);
            continue;
        }
        let slot = ["BTN_ACTION", "LBL_ACTION"]
            .iter()
            .find_map(|prefix| control.tag.strip_prefix(prefix)?.parse::<usize>().ok());
        let Some((rect, frame)) = slot.and_then(|slot| Some((*rects.get(slot)?, frames[slot])))
        else {
            continue;
        };
        let to = at(rect);
        // The icon keeps its place and its share of the frame.
        let scale = to.width as f32 / frame.width.max(1) as f32;
        let from = control.extent;
        let moved = Rect {
            left: to.left + ((from.left - frame.left) as f32 * scale).round() as i32,
            top: to.top + ((from.top - frame.top) as f32 * scale).round() as i32,
            width: (from.width as f32 * scale).round() as i32,
            height: (from.height as f32 * scale).round() as i32,
        };
        // A small slot's picture fits inside its frame's edge, which keeps
        // its thickness as the slot shrinks (`fit_inside`).
        let moved = if control.tag.starts_with("LBL_ACTION") {
            let shrunk = ((1.0 - scale) / (1.0 - SMALL_SET)).clamp(0.0, 1.0);
            let edge = slot.map_or(0.0, |slot| edges[slot]).max(SMALL_ART_MARGIN) * shrunk;
            fit_inside(moved, to, edge)
        } else {
            moved
        };
        shift_all(control, (moved.left - from.left, moved.top - from.top));
        control.extent.width = moved.width;
        control.extent.height = moved.height;
    }
}

/// How far a small slot's picture stands inside its frame at the least
/// (layout pixels, `fit_inside`): clear of the frame's edge, which keeps
/// its thickness as the slot shrinks. Art drawn to its picture's sides (Force
/// Pull's arrow) would otherwise touch or cross the edge.
pub(crate) const SMALL_ART_MARGIN: f32 = 3.0;

/// `icon` scaled about its middle, keeping its shape, so it stands inside
/// `frame` at least `edge` from each side: a small slot's picture, whose
/// frame's edge keeps its thickness as the slot shrinks, so the picture
/// would reach over the edge. One already inside is kept as it is.
pub fn fit_inside(icon: Rect, frame: Rect, edge: f32) -> Rect {
    let room = [
        frame.width as f32 - 2.0 * edge,
        frame.height as f32 - 2.0 * edge,
    ];
    let [wide, tall] = [icon.width.max(1) as f32, icon.height.max(1) as f32];
    let left = (icon.left - frame.left) as f32;
    let top = (icon.top - frame.top) as f32;
    let inside = left >= edge
        && top >= edge
        && left + wide <= frame.width as f32 - edge
        && top + tall <= frame.height as f32 - edge;
    if inside || edge <= 0.0 {
        return icon;
    }
    let scale = (room[0] / wide).min(room[1] / tall).clamp(0.0, 1.0);
    let [to_wide, to_tall] = [wide * scale, tall * scale];
    // Centred in the frame across, and kept where it stood down unless that
    // reaches over the edge.
    let middle = [left + wide / 2.0, top + tall / 2.0];
    let across =
        (middle[0] - to_wide / 2.0).clamp(edge, (frame.width as f32 - edge - to_wide).max(edge));
    let down =
        (middle[1] - to_tall / 2.0).clamp(edge, (frame.height as f32 - edge - to_tall).max(edge));
    Rect {
        left: frame.left + across.round() as i32,
        top: frame.top + down.round() as i32,
        width: to_wide.round() as i32,
        height: to_tall.round() as i32,
    }
}
/// Draws the frames stacked behind each slot whose kind of item has two or
/// more different items carried (`BarSlot::kinds`), as the power wheel
/// stacks them behind its entry (`wheel::stacked`). The frames stand out
/// above the slot. The slot's own frame and icon are then drawn again over
/// them, each control with how it is drawn. The HUD and the action bar
/// setup screen both mark their shared slots so.
pub(crate) fn slot_stacks<'a>(
    slots: impl IntoIterator<Item = (&'a BarSlot, [(&'a Control, ControlState); 2])>,
    painter: &mut Painter,
    out: &mut DrawList,
) {
    for (slot, [(frame, framed), (icon, iconed)]) in slots {
        if slot.kinds < 2 {
            continue;
        }
        let marks = (slot.kinds, slot.dim);
        let place = (rect_of(frame), [0.0, -1.0]);
        crate::screens::wheel::stacked(frame, marks, place, painter, out);
        painter.control(frame, &framed, out);
        painter.control(icon, &iconed, out);
    }
}

/// Draws each action slot's key at the top of its frame and the uses left
/// at the frame's bottom right, small and ringed in black. Each slot comes
/// with its frame's rectangle. A controller's buttons are drawn after every
/// slot's words. The HUD and the action bar setup screen both draw their
/// slots' marks so.
pub(crate) fn slot_marks<'a>(
    slots: impl IntoIterator<Item = (&'a BarSlot, [f32; 4])>,
    painter: &mut Painter,
    out: &mut DrawList,
) {
    slot_marks_looked(
        slots
            .into_iter()
            .map(|(slot, rect)| (slot, rect, UNLIT, 1.0)),
        painter,
        out,
    );
}

/// `slot_marks`, each slot's pad buttons at the top with its `look`
/// (`badge_looked`, `HUD_CHORD_LIT`), and its buttons, at the top and the
/// one that fires an item, `shown` that much (`SMALL_SET_GLYPHS`; none
/// at 0, and their words only past half); the rest as ever.
fn slot_marks_looked<'a>(
    slots: impl IntoIterator<Item = (&'a BarSlot, [f32; 4], [f32; 2], f32)>,
    painter: &mut Painter,
    out: &mut DrawList,
) {
    let palette = painter.palette;
    let mut badges = Vec::new();
    for (slot, [x, y, w, h], [alpha, scale], shown) in slots {
        let look = [alpha * shown, scale];
        match &slot.key {
            // A pad's buttons, as large as fit the slot's top.
            KeyLabel {
                badge: Some(badge), ..
            } => badges.push((badge, [x + 2.0, y + 2.0, w - 4.0, BADGE_TALL], look)),
            _ if shown < 0.5 => {}
            // A key left unbound in Key Mapping has no words, and nothing
            // is drawn for it.
            key => ringed(
                painter,
                &key.words,
                [x + 2.0, y + 2.0, w - 4.0, 18.0],
                align::CENTRE | align::TOP,
                palette.hilight,
                out,
            ),
        }
        if let Some(left) = slot.count {
            ringed(
                painter,
                left.to_string().as_bytes(),
                [x, y + h - 20.0, w - 4.0, 18.0],
                align::RIGHT | align::BOTTOM,
                palette.base,
                out,
            );
        }
        // The key that fires what the slot holds, at the slot's bottom.
        match &slot.fire {
            Some(KeyLabel {
                badge: Some(badge), ..
            }) => badges.push((
                badge,
                [x + 2.0, y + h - 2.0 - BADGE_TALL, w - 4.0, BADGE_TALL],
                [shown, 1.0],
            )),
            Some(_) if shown < 0.5 => {}
            Some(key) => ringed(
                painter,
                &key.words,
                [x + 2.0, y + h - 20.0, w - 4.0, 18.0],
                align::CENTRE | align::BOTTOM,
                palette.hilight,
                out,
            ),
            None => {}
        }
    }
    for (badge, area, look) in badges {
        if look[0] > 0.0 {
            badge_looked(painter, badge, area, look, out);
        }
    }
}

/// The gap between a target slot and the pad's buttons beside it (layout
/// pixels).
const CYCLE_GAP: f32 = 2.0;

/// The height of the pad's buttons beside the target slots (layout pixels).
/// They are drawn taller than an action slot's key: a bumper and a D-pad
/// arm drawn 14 pixels tall are too small to read beside the slots.
const CYCLE_TALL: f32 = 26.0;

/// The pad's buttons that move the target's chosen action
/// (`TargetView::cycle`), each with where it is drawn in `gui` (placed by
/// `place`, the block floated or not). The button that moves it back
/// stands left of the first slot. The button that moves it on stands
/// right of the last slot that shows an action. Both are level with the
/// slots' middle. There are none while the player walks to the target or
/// revives it, and none without a hint to show.
pub fn cycle_badges(gui: &Gui, target: &TargetView) -> Vec<(String, [f32; 4])> {
    let (Some([back, on]), false) = (target.cycle.as_ref(), target.busy) else {
        return Vec::new();
    };
    let last = target.actions.len().saturating_sub(1);
    let (Some(first), Some(end)) = (
        gui.find("BTN_TARGET0"),
        gui.find(&format!("BTN_TARGET{last}")),
    ) else {
        return Vec::new();
    };
    let ([x, y, _, h], [ex, _, ew, _]) = (rect_of(first), rect_of(end));
    let top = y + (h - CYCLE_TALL) / 2.0;
    let wide = CYCLE_TALL * 3.0;
    vec![
        (back.clone(), [x - CYCLE_GAP - wide, top, wide, CYCLE_TALL]),
        (on.clone(), [ex + ew + CYCLE_GAP, top, wide, CYCLE_TALL]),
    ]
}

/// The pad's buttons that use the target's actions at once
/// (`TargetView::direct`), each at the top of its slot in `gui`, as an action
/// slot has its own. None where the slot is empty, nor while the player walks
/// to the target or revives it.
pub fn direct_badges<'t>(gui: &Gui, target: &'t TargetView) -> Vec<(&'t str, [f32; 4])> {
    (target.direct.iter().enumerate())
        .filter(|_| !target.busy)
        .filter_map(|(n, badge)| {
            let badge = badge.as_deref()?;
            target
                .actions
                .get(n)
                .filter(|action| !action.icon.is_empty())?;
            let [x, y, w, _] = rect_of(gui.find(&format!("BTN_TARGET{n}"))?);
            Some((badge, [x + 2.0, y + 2.0, w - 4.0, BADGE_TALL]))
        })
        .collect()
}

/// Draws the target block's `cycle_badges`: the back button right-aligned
/// against the first slot, the on button left-aligned against the last.
pub fn target_cycle(gui: &Gui, vm: &ViewModel, painter: &mut Painter, out: &mut DrawList) {
    let Some(target) = vm.target.as_ref() else {
        return;
    };
    for (badge, area) in direct_badges(gui, target) {
        painter.badge(badge, area, out);
    }
    for (nth, (badge, area)) in cycle_badges(gui, target).into_iter().enumerate() {
        if nth == 0 {
            // Measured at its own shape first, then moved flush to the slot.
            let mut measure = DrawList::default();
            let wide = painter.badge_left(&badge, area, &mut measure);
            let [x, y, w, h] = area;
            painter.badge_left(&badge, [x + w - wide, y, wide, h], out);
        } else {
            painter.badge_left(&badge, area, out);
        }
    }
}

/// The label's padding round its words, and its gap over the slot (layout
/// pixels).
const LABEL_PAD: [f32; 2] = [10.0, 4.0];
const LABEL_GAP: f32 = 4.0;

/// What is being chosen over its action slot, fading (`HudView::bar_label`),
/// in the HUD's own look: the target's action words (`LBL_ACTIONDESC`: its
/// font and colour) in the frame round the action bar (`LBL_MOULDING3`, else
/// the words' own backing), sized to the words, at least the frame's corners
/// tall, and kept inside the layout (`label_spot`).
fn action_label(gui: &Gui, vm: &ViewModel, painter: &mut Painter, out: &mut DrawList) {
    let Some(hud) = vm.hud.as_ref() else {
        return;
    };
    let Some((nth, words, alpha)) = hud.bar_label.as_ref() else {
        return;
    };
    if gui.find(&format!("BTN_ACTION{nth}")).is_none() {
        return;
    }
    let over_slot = |size: [f32; 2]| label_spot(gui, (hud, vm.pad_playing && !hud.row), *nth, size);
    let from = out.quads.len();
    label(gui, words, &over_slot, painter, out);
    for quad in &mut out.quads[from..] {
        quad.color[3] *= alpha;
    }
}

/// Where the label (`action_label`) `wide` by `tall` over action slot
/// `nth` (from 0) stands: its top left corner, centred over the slot and
/// kept inside the layout. On the keyboard's row it stands just over the
/// slot. On a controller (`pad`, slots in crosses, `bar_cross`) the slots
/// over the slot in its cross would hide under it, so it stands over every
/// slot shown under it and their tags (`extra_tags`): over
/// the cross of whichever set the slot is in, as that set stands now,
/// large or small.
pub fn label_spot(
    gui: &Gui,
    (hud, pad): (&HudView, bool),
    nth: usize,
    [wide, tall]: [f32; 2],
) -> [f32; 2] {
    let rect = |tag: &str| gui.find(tag).map(rect_of).filter(|[_, _, w, _]| *w > 0.0);
    let Some([x, y, w, _]) = rect(&format!("BTN_ACTION{nth}")) else {
        return [LABEL_GAP, LABEL_GAP];
    };
    let right = gui.extent.width as f32;
    let left = (x + (w - wide) / 2.0).clamp(LABEL_GAP, (right - wide - LABEL_GAP).max(LABEL_GAP));
    if !pad {
        return [left, y - LABEL_GAP - tall];
    }
    // The room each slot's tag takes over it: slots 9 and 10's own, in as
    // many rows as they may stand in.
    let extra_tag = EXTRA_ROWS as f32 * (SET_TAG_LEAST + SET_TAG_GAP);
    let slots = (hud.bar.iter().enumerate())
        .filter(|(_, slot)| !slot.unreached)
        .filter_map(|(at, _)| {
            let room = if at < 2 * CROSS_SLOTS { 0.0 } else { extra_tag };
            Some((rect(&format!("BTN_ACTION{at}"))?, room))
        });
    let extras = (EXTRA.iter().zip(hud.extra()))
        .filter(|(_, slot)| slot.is_some())
        .filter_map(|(tag, _)| Some((rect(&format!("BTN_ACTION{tag}"))?, 0.0)));
    let under = slots
        .chain(extras)
        .filter(|([l, _, w, _], _)| *l < left + wide && left < l + w)
        .map(|([_, top, ..], room)| top - room)
        .fold(y, f32::min);
    [left, (under - LABEL_GAP - tall).max(0.0)]
}

/// Draws `words` in the HUD's own label look: the target's action words
/// (`LBL_ACTIONDESC`, its font and colour) in the frame round the action
/// bar (`LBL_MOULDING3`, else the words' own backing). The label is sized
/// to the words and is at least the frame's corners tall. `place` takes
/// the label's width and height and gives its top left corner. The
/// function returns the rectangle the label took, or none when the layout
/// lacks the controls or their font.
pub(crate) fn label(
    gui: &Gui,
    words: &[u8],
    place: &dyn Fn([f32; 2]) -> [f32; 2],
    painter: &mut Painter,
    out: &mut DrawList,
) -> Option<[f32; 4]> {
    let backing = gui
        .find("LBL_MOULDING3")
        .or_else(|| gui.find("LBL_ACTIONDESCBG"))?;
    let desc = gui.find("LBL_ACTIONDESC")?;
    let source = painter.source;
    let (width, line) = desc
        .text
        .as_ref()
        .and_then(|text| painter.textures.font(source, &text.font))
        .map(|(_, font)| (font.measure(words), font.line_height()))?;
    let corners = backing
        .border
        .as_ref()
        .map_or(0.0, |border| 2.0 * border.dimension as f32);
    let size = [
        (width + 2.0 * LABEL_PAD[0]).max(corners),
        (line + 2.0 * LABEL_PAD[1]).max(corners),
    ];
    let [left, top] = place(size);
    let rect = [left.round(), top.round(), size[0].round(), size[1].round()];
    let placed = |control: &Control| {
        let mut control = control.clone();
        control.extent.left = rect[0] as i32;
        control.extent.top = rect[1] as i32;
        control.extent.width = rect[2] as i32;
        control.extent.height = rect[3] as i32;
        control
    };
    painter.control(&placed(backing), &ControlState::default(), out);
    let state = ControlState {
        text: Some(words.to_vec()),
        ..ControlState::default()
    };
    painter.control(&placed(desc), &state, out);
    Some(rect)
}

/// Whether the HUD provider's view has words up in the top banner, such as
/// the reason that the Classic mode gives for a pause. The provider says so
/// with its own `banner` key.
fn mode_banner(vm: &ViewModel) -> bool {
    (vm.bus.hud_mod_value("banner")).is_some_and(crate::bus::BusValue::as_bool)
}

/// Whether KOTOR's combat message at the top middle shows the line of a
/// break or a ready check (`ViewModel::calls`), rather than a mod's banner.
///
/// KOTOR's pause panel has one label, and the game sets its words to the
/// reason for the pause. The top of the screen therefore shows one line at
/// a time. A mod's banner that says why the game paused replaces the plain
/// "Paused" of a game with one player. A line about the other players
/// replaces a mod's banner, because it says who paused the game and whom the
/// game waits for. A mod's banner replaces the "Paused" line only while the
/// mod's mode provides KOTOR's HUD (`classic`). In the real-time mode the
/// "Paused" line always shows.
pub fn calls_shown(vm: &ViewModel) -> bool {
    vm.calls.banner.is_some() && !(vm.calls.only_paused && classic(vm) && mode_banner(vm))
}

/// How the banner layer shows `control`: the line in KOTOR's combat message
/// (the top middle) on its backing; nothing else. A mod's banner can take
/// the line's place (`calls_shown`).
pub fn banner(control: &Control, vm: &ViewModel) -> ControlState {
    match (control.tag.as_str(), &vm.calls.banner) {
        (_, Some(_)) if !calls_shown(vm) => hidden(),
        ("LBL_CMBTMODEMSG", Some(line)) => crate::screens::tab::text(line),
        ("LBL_CMBTMSGBG", Some(_)) => ControlState::default(),
        _ => hidden(),
    }
}

/// A toggle of the layout's lit: KOTOR's stealth and solo mode.
fn lit() -> ControlState {
    ControlState {
        selected: true,
        ..ControlState::default()
    }
}

/// How the HUD shows `control`.
pub fn state(control: &Control, vm: &ViewModel) -> ControlState {
    let hud = vm.hud.clone().unwrap_or(HudView::default());
    let tag = control.tag.as_str();
    let hidden = hidden();
    let classic = classic(vm);
    let unhidden = unhidden(control, vm, classic);
    let shown = |on: bool| {
        if on {
            ControlState::default()
        } else {
            hidden.clone()
        }
    };
    if let Some((place, arrow)) = level_up_control(tag) {
        let on = vm.hud.is_some() && vm.party.get(place).is_some_and(|member| member.may_level);
        return if arrow { level_up_mark(on) } else { shown(on) };
    }
    // The icons are drawn by `effects`, the labels only their places.
    if !unhidden && (tag.starts_with(GOOD_ARROW) || tag.starts_with(BAD_ARROW)) {
        return hidden;
    }
    // The banner layer draws the line of a break or a ready check in this
    // label (`banner`). The HUD's own words then stay out of it.
    if tag == "LBL_CMBTMODEMSG" && calls_shown(vm) {
        return hidden;
    }
    if classic
        && CLASSIC_COMBAT_QUEUE
            .iter()
            .any(|prefix| tag.starts_with(prefix))
        && !classic_combat_shown(vm)
    {
        return hidden;
    }
    if classic
        && !(control.own.unhide && vm.bus.mode_condition(control))
        && CLASSIC_BANNER.iter().any(|prefix| tag.starts_with(prefix))
    {
        let bound = control.own.bind_visible.is_some()
            || control.own.bind_text.is_some()
            || control.own.bind_strref.is_some();
        let paused = (vm.bus.get("core.paused")).is_some_and(crate::bus::BusValue::as_bool);
        if mode_banner(vm) && matches!(tag, "LBL_PAUSED" | "LBL_CMBTMSG") {
            return hidden;
        }
        return shown(bound || paused);
    }
    if classic && (tag.starts_with("BTN_TARGETUP") || tag.starts_with("BTN_TARGETDOWN")) {
        let col = tag
            .strip_prefix("BTN_TARGETUP")
            .or_else(|| tag.strip_prefix("BTN_TARGETDOWN"))
            .and_then(|n| n.parse::<usize>().ok());
        let show = vm.target.as_ref().is_some_and(|target| {
            if !target.hostile || target.busy {
                return false;
            }
            match col.and_then(|c| target.actions.get(c)) {
                Some(action) => action.cycle,
                None => target.actions.is_empty(),
            }
        });
        return shown(show);
    }
    if let Some(slot) = tag.strip_prefix(DEBILITATED) {
        let place = slot
            .parse::<usize>()
            .ok()
            .and_then(|slot| slot.checked_sub(1));
        let member = place.and_then(|place| vm.party.get(place));
        return shown(vm.hud.is_some() && member.is_some_and(|member| member.debilitated));
    }
    if MENU_BUTTONS.contains(&tag)
        && crate::feedback::on(&vm.settings, crate::feedback::HIDE_MENU_BUTTONS)
    {
        return hidden;
    }
    // A menu button for a screen that a game built on kjk leaves out.
    if MENU_BUTTONS.contains(&tag) && opens_shut(tag, vm) {
        return hidden;
    }
    let paused = (vm.bus.get("core.paused")).is_some_and(crate::bus::BusValue::as_bool);
    match tag {
        "LBL_MAPBORDER" => return shown(hud.minimap.is_some()),
        "TB_PAUSE" if classic && paused => return lit(),
        "TB_STEALTH" if hud.stealth => return lit(),
        "TB_STEALTH" => return shown(classic && hud.can_stealth),
        SOLO if hud.solo => return lit(),
        _ => {}
    }
    if let Some(shown) = target_state(tag, vm.target.as_ref(), classic, vm.pad_playing) {
        return shown;
    }
    if let Some((place, prefix)) = companion(tag) {
        return companion_state(vm.party.get(place), prefix);
    }
    if STATUS.contains(&tag) {
        return shown(hud.lit.contains(&tag));
    }
    if !unhidden && (HIDDEN.iter().any(|prefix| tag.starts_with(prefix)) || tag == SWAP) {
        return hidden;
    }
    let slot = |prefix: &str| {
        tag.strip_prefix(prefix)
            .and_then(|slot| slot.parse::<usize>().ok())
    };
    // Nor with no slot in it, as in a combat mode without the bar.
    let bare = || {
        !classic
            && (vm.hud.as_ref()).is_some_and(|hud| {
                hud.bar.is_empty() && hud.extra().iter().all(|slot| slot.is_none())
            })
    };
    if tag == BAR_FRAME && (vm.pad_playing || bare()) {
        return hidden;
    }
    if classic && (tag.starts_with("BTN_ACTIONUP") || tag.starts_with("BTN_ACTIONDOWN")) {
        if !hud.classic_bar.is_empty() {
            let n = slot("BTN_ACTIONUP").or_else(|| slot("BTN_ACTIONDOWN"));
            let show = n
                .and_then(|i| hud.classic_bar.get(i))
                .is_some_and(|s| s.kinds > 1);
            return shown(show);
        }
        return ControlState::default();
    }
    if let Some((nth, label)) = extra_of(tag) {
        if classic {
            return hidden;
        }
        return match hud.extra()[nth] {
            Some(BarSlot {
                icon: Some(icon),
                dim,
                ..
            }) if label => ControlState {
                fill: Some(icon.clone()),
                text: Some(Vec::new()),
                look: Look {
                    dimmed: *dim,
                    ..Look::default()
                },
                ..ControlState::default()
            },
            Some(_) if !label => ControlState::default(),
            _ => hidden,
        };
    }
    if let Some(slot) = slot("BTN_ACTION") {
        if classic {
            // As in KOTOR, an empty slot's frame is drawn faded.
            return if !hud.classic_bar.is_empty() {
                match hud.classic_bar.get(slot) {
                    Some(BarSlot { lit, icon, .. }) => ControlState {
                        selected: *lit,
                        look: Look {
                            dimmed: icon.is_none(),
                            ..Look::default()
                        },
                        ..ControlState::default()
                    },
                    None => hidden,
                }
            } else {
                ControlState::default()
            };
        }
        return match hud.bar.get(slot).filter(|slot| !slot.unreached) {
            Some(BarSlot { lit, .. }) => ControlState {
                selected: *lit,
                look: Look {
                    opacity: slot_opacity(slot, &hud, vm)[0],
                    ..Look::default()
                },
                ..ControlState::default()
            },
            None => hidden,
        };
    }
    if let Some(slot) = slot("LBL_ACTION") {
        if classic {
            if !hud.classic_bar.is_empty() {
                return match hud.classic_bar.get(slot) {
                    Some(BarSlot {
                        icon: Some(icon),
                        dim,
                        ..
                    }) => ControlState {
                        fill: Some(icon.clone()),
                        text: Some(Vec::new()),
                        look: Look {
                            dimmed: *dim,
                            ..Look::default()
                        },
                        ..ControlState::default()
                    },
                    _ => hidden,
                };
            }
            return if control.own.bind_icon.is_some() {
                ControlState::default()
            } else {
                hidden
            };
        }
        return match hud.bar.get(slot).filter(|slot| !slot.unreached) {
            Some(BarSlot {
                icon: Some(icon),
                dim,
                ..
            }) => ControlState {
                fill: Some(icon.clone()),
                text: Some(Vec::new()),
                look: Look {
                    dimmed: *dim,
                    opacity: slot_opacity(slot, &hud, vm)[1],
                    ..Look::default()
                },
                ..ControlState::default()
            },
            _ => hidden,
        };
    }
    match tag {
        "PB_VIT1" => vitality((hud.hp, hud.poisoned)),
        "PB_FORCE1" if hud.fp.1 > 0 => ControlState {
            value: Some(share(hud.fp)),
            ..ControlState::default()
        },
        "PB_FORCE1" => hidden,
        "LBL_CHAR1" => ControlState {
            fill: Some(hud.portrait.unwrap_or(String::new())),
            ..ControlState::default()
        },
        _ => ControlState::default(),
    }
}
