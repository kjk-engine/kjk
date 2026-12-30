//! A layout drawn as KOTOR draws it:
//!
//! - a border is a fill stretched inside `DIMENSION`, four edges (the
//!   texture's top facing out: left and right turned a quarter, the bottom
//!   mirrored) and four corners (drawn as the top left, mirrored for the
//!   others), all tinted by the border's colour when the layout gives one
//!   (white else); a picture the screen puts in the fill's place is not;
//! - a focused control draws its `HILIGHT` border when that has textures,
//!   and its text in the palette's highlight colour, pulsing when there is
//!   no highlight border to show the focus;
//! - a glyph is read half a texel inside its cell, so its neighbours on
//!   the sheet never bleed in;
//! - text wraps on spaces (a word too long for a line breaks, after a
//!   hyphen where it has one), lines past
//!   the box are dropped, and `ALIGNMENT` is a bit field: 1, 2, 4 left,
//!   centre, right; 8, 16, 32 top, middle, bottom; lines start on whole
//!   pixels;
//! - a list box draws its prototype row once per item that fits, from the
//!   prototype's own place down by its height and the list's padding (or,
//!   fitting, each row as tall as its text wrapped, cut at the list; a
//!   strref and no rows is one such row); an
//!   image-button row keeps a square at its left for a frame, an icon and
//!   a stack's count (KOTOR's: at the square's foot, right); a chain row
//!   is KOTOR's feat flow (`flow_cells`): up to three feats' squares
//!   joined by arrows; the scroll bar shows its frame between its two
//!   arrows, which pulse, and a thumb in the frame sized to what shows;
//! - a progress bar's fill grows from the left (from the bottom when the
//!   layout says not from the left), tinted as a border's fill is.
//!
//! A layout's own textures, fonts and words are read from where the
//! layout came from (`source`), and its colours recoloured with its art;
//! what the screen puts in (pictures, icons, words) from the campaign.
//!
//! Anything that does not resolve (a texture, a font) is a refusal, and
//! the rest of the control is drawn.

use fmt_odyssey::gui::align;
use fmt_odyssey::gui::{Border, Control, Gui, Kind};

use std::sync::Arc;

use asset_odyssey::font::Font;

use crate::draw::{DrawList, Mark, Quad, Sizing, TextureId, Textures, Words, sized};
use crate::skin::{self, Source};

/// The space between a KOTOR 2 row's icon square and its name.
const ROW_GAP: i32 = 4;
/// Soft beveled highlight overlay alpha and border/text blend toward
/// highlight for hovered unselected rows of click-to-select lists.
const HOVER_GLOW_ALPHA: f32 = 0.35;
const HOVER_MIX: f32 = 0.35;

/// A control's value (`ControlState::values`) for how lit it is just
/// after a press, 1 to 0: a pager's arrow and trigger picture as a step
/// lands (`section_filter::Pressed`). It is drawn mixed that far toward
/// its light (`press_light`) and up to `PRESS_POP` larger about its middle.
pub const PRESSED: &str = "pressed";
/// How much larger a control is drawn at the height of a press.
const PRESS_POP: f32 = 0.1;

/// `rect` grown about its middle by `PRESS_POP` times `pressed`.
pub fn popped([left, top, width, height]: [f32; 4], pressed: f32) -> [f32; 4] {
    let grow = PRESS_POP * pressed.clamp(0.0, 1.0);
    let [wide, tall] = [width * grow, height * grow];
    [
        left - wide / 2.0,
        top - tall / 2.0,
        width + wide,
        height + tall,
    ]
}

/// `from` moved toward `to` by `share`, 0 to 1.
pub fn mix(from: [f32; 3], to: [f32; 3], share: f32) -> [f32; 3] {
    [
        from[0] + (to[0] - from[0]) * share,
        from[1] + (to[1] - from[1]) * share,
        from[2] + (to[2] - from[2]) * share,
    ]
}
/// The font both games draw numbers over the world and on squares with.
pub const NUMBER_FONT: &str = "fnt_d16x16";
/// The opacity a dimmed list row (`Row::dimmed`) or a dimmed control
/// (`ControlState::dimmed`) is drawn at. A dimmed control is also drawn in
/// grey (`dim`), and a dimmed row is not.
const DIMMED: f32 = 0.45;
/// The opacity a faded control (`Look::faded`) is drawn at. K1 draws an
/// empty column of its target menu at half opacity.
const FADED: f32 = 0.5;

/// Draws `quads` in the disabled look. They are faded to the opacity
/// `DIMMED` and drawn in shades of grey. The HUD's action bar, the power
/// wheel and the action bar setup page all dim through here.
pub fn dim(quads: &mut [Quad]) {
    for quad in quads {
        quad.color[3] *= DIMMED;
        quad.grey = true;
    }
}

/// A stack's count on its item's square (both games' item entries, in
/// the screens' base colour): its font, and its box at the square's
/// bottom right, two digits centred in the narrow one, more right in the
/// wide one (as KOTOR 2 places them on its 36-pixel square).
const COUNT_FONT: &str = NUMBER_FONT;
const COUNT_BOX: (f32, f32, f32) = (21.0, 55.0, 19.0);
/// KOTOR 2's feat flow (its engine's numbers): a row's width and height,
/// a feat's square (2 down), its icon's share of it, the arrows' size, and
/// its art.
pub const FLOW_HEIGHT: i32 = 44;
const FLOW_WIDTH: f32 = 262.0;
const FLOW_CELL: f32 = 40.0;
const FLOW_ICON: f32 = 0.8;
/// The pad's hints along a screen's bottom (layout pixels): the strip's
/// height, a button's, the room after the last hint, between a hint's
/// buttons and words, and between hints; their font.
const HINT_BAR: f32 = 22.0;
/// The bar under a row's selected tab (`Look::tab`): its height, and how
/// far in from each end of the tab it stops, in layout pixels.
const TAB_BAR: f32 = 2.0;
const TAB_BAR_INSET: f32 = 10.0;
const HINT_ICON: f32 = 17.0;
const HINT_END: f32 = 14.0;
const HINT_GAP: f32 = 4.0;
const HINT_SPACE: f32 = 14.0;
const HINT_FONT: &str = "dialogfont16x16";
/// The room round a tooltip's words (layout pixels).
const TIP_PAD: f32 = 4.0;

/// A pad's hint: the buttons to press (their names in the settings,
/// `South`, `LeftTrigger`) and what they do, and shorter words for it,
/// longest first, where the bar's hints do not fit (`Painter::hint_bar`).
#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    pub buttons: Vec<&'static str>,
    /// The mouse's or the keyboard's input where no pad's button stands
    /// (`Screen::mouse_hints`): textures made in the pad's buttons' look
    /// (`icons::INPUT_PREFIX`), drawn as the buttons are.
    pub inputs: Vec<&'static str>,
    pub words: Vec<u8>,
    pub shorter: Vec<Vec<u8>>,
    /// How far a hold of its button has gone, 0 to 1, while it is held
    /// (`Screen::held`): a ring round the button's picture fills as it
    /// goes.
    pub progress: Option<f32>,
}

impl Hint {
    /// Its words at `level`: its own at 0, then each of `shorter` in turn,
    /// the shortest past the last.
    fn words_at(&self, level: usize) -> &[u8] {
        match level.checked_sub(1) {
            None => &self.words,
            Some(at) => self
                .shorter
                .get(at)
                .or(self.shorter.last())
                .unwrap_or(&self.words),
        }
    }
}

/// A row's badge's height, of the row's, and the room kept at its right
/// end (layout pixels) after a badge or a value.
const BADGE: f32 = 0.95;
/// A row's mark's height, of the row's (`Row::mark`).
const MARK: f32 = 0.45;
const ROW_END: f32 = 8.0;
/// The outline of the chosen feat, in layout pixels.
const FLOW_OUTLINE: f32 = 2.0;
const FLOW_ARROW: f32 = 32.0;
/// The frames KOTOR 2 draws round an item row's icon (its equip screen's
/// `UIBIT_EQP_ITM1` to `3`, in `swpc_tex_gui.erf`), tinted as the row's
/// border is: a dark fill with a white rim, its top and bottom edges bowed.
/// The first is for a single item; the second, for a stack of up to two
/// digits, has a dark box at its bottom right for the count; the third, for
/// three digits, has a wider box.
const ITEM_FRAME: &str = "uibit_eqp_itm1";
const ITEM_FRAME_COUNT: &str = "uibit_eqp_itm2";
const ITEM_FRAME_WIDE: &str = "uibit_eqp_itm3";
/// The count's box in the second and third frames, in their 64-pixel art:
/// left edge (second, third), top, right and bottom.
const ITEM_FRAME_BOX: ((f32, f32), f32, f32, f32) = ((32.0, 16.0), 32.0, 58.0, 59.0);
const FLOW_BACK: &str = "uibit_abi_back";
const FLOW_ARROW_IMAGE: &str = "uibit_abi_arrow";
/// Both games' red (`CGuiInGame::COLOR_RED`): a feat that may not be
/// taken (KOTOR 2's feat flow), an item the member may not wear (the equip
/// list's `CSWGuiInGameItemEntry::SetCanUse`), a number items and effects
/// lower (`bonus_colour`).
pub fn red() -> [f32; 3] {
    crate::tokens::UiTokens::embedded().refused
}
/// KOTOR 2's `CGuiInGame::COLOR_NEW_BONUS` and `COLOR_NEW_TEXT`.
const NEW_BONUS: [f32; 3] = [0.95, 0.66, 0.3];
const NEW_TEXT: [f32; 3] = [0.1, 0.7, 0.55];

/// The accent colour: KOTOR 2's gold for a raised number (`NEW_BONUS`). It
/// sets a control apart from the plain ones beside it, such as the key
/// mapping's Presets row, and marks what a controller preset changes.
pub fn accent() -> [f32; 3] {
    NEW_BONUS
}

/// The colour KOTOR 2's character screens give a number that items and
/// effects move by `bonus` (`CSWGuiInGameCharacter::SetLabelBonusPenaltyColour`,
/// and the skills page's bonus). A raised number is gold, a lowered one
/// red, and an unmoved one the screens' plain green.
pub fn bonus_colour(bonus: i32) -> [f32; 3] {
    match bonus {
        1.. => NEW_BONUS,
        0 => NEW_TEXT,
        _ => red(),
    }
}

/// The UI catalogue's own colours in the game, which stand around the
/// screens (`data/ui/tokens.json`, `catalogue`): those of its bar and
/// notices, its device frame, its stripes backdrop and its outline view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Catalogue {
    /// The name of a fact, such as "Story".
    pub label: [f32; 3],
    /// A fact's value.
    pub value: [f32; 3],
    /// A key's name.
    pub key: [f32; 3],
    /// The bar's plate.
    pub plate: [f32; 3],
    /// The lines between the bar's facts.
    pub divider: [f32; 3],
    pub device: Device,
    /// The two greys of the stripes backdrop, dark then light.
    pub stripes: [[f32; 3]; 2],
    pub outline: Outline,
}

/// The colours of the device drawn around the screen (`device_frame`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Device {
    pub body: [f32; 3],
    /// A solid part, such as a stand.
    pub solid: [f32; 3],
    /// A stick, a button or a trackpad.
    pub control: [f32; 3],
    /// The lines around every part.
    pub line: [f32; 3],
}

/// The colours of the catalogue's outline view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    /// The frames of each open screen, from the bottom one up.
    pub screens: [[f32; 3]; 4],
    /// The focused control's frame.
    pub focus: [f32; 3],
    /// The plate behind a control's tag.
    pub tag_plate: [f32; 3],
}

/// A colour of three components with an alpha of 1.
pub const fn opaque([red, green, blue]: [f32; 3]) -> [f32; 4] {
    [red, green, blue, 1.0]
}

/// The UI catalogue's colours (`Catalogue`), read at runtime from `UiTokens`.
pub fn catalogue() -> Catalogue {
    crate::tokens::UiTokens::embedded().catalogue
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub base: [f32; 3],
    pub hilight: [f32; 3],
    pub disabled: [f32; 3],
    /// The dark fill behind a panel's words: KOTOR 1's navy, KOTOR 2's
    /// near-black teal.
    pub panel: [f32; 3],
}

impl Palette {
    /// Embedded KOTOR 1 default palette.
    pub fn k1() -> Palette {
        crate::tokens::UiTokens::embedded().k1
    }

    /// Embedded KOTOR 2 default palette.
    pub fn tsl() -> Palette {
        crate::tokens::UiTokens::embedded().tsl
    }

    /// The colours of `game`'s own screens (from embedded defaults).
    pub fn of(game: vfs::Game) -> Palette {
        crate::tokens::UiTokens::embedded().palette_of(game)
    }

    /// The colours of `game`'s own screens from an active runtime `UiTokens`.
    pub fn of_tokens(tokens: &crate::tokens::UiTokens, game: vfs::Game) -> Palette {
        tokens.palette_of(game)
    }
}

/// Words right after a row's own, with pictures at their `BUTTON_MARK`s, in a
/// colour of their own (`Row::beside`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Beside {
    pub words: Vec<u8>,
    pub buttons: Vec<String>,
    pub tint: Option<[f32; 3]>,
}

/// One list row.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub text: Vec<u8>,
    /// In turn in place of `text` where it runs past the row (as
    /// `ControlState::shorter`).
    pub shorter: Vec<Vec<u8>>,
    /// An entry of KOTOR 2's talk table, read in place of `text` (an
    /// options row's words).
    pub told: Option<u32>,
    /// A check box row's box is ticked (KOTOR 2's options lists).
    pub checked: bool,
    /// Non-interactive section header: rendered as a dimmed/accented label,
    /// with no checkbox, no arrows, and no hover/focus selection highlight.
    pub section: bool,
    pub icon: Option<String>,
    /// An image at the row's right end, as tall as the row and as wide as
    /// its own shape (a pad's buttons, `icons`).
    pub badge: Option<String>,
    /// How lit it is just after its button is pressed, 1 to 0 (`press_light`).
    pub badge_lit: f32,
    /// Words at the row's right end, the row's text at its left (a key's
    /// name beside its action).
    pub value: Option<Vec<u8>>,
    pub frame: Option<String>,
    pub count: Option<u32>,
    /// How its usual look is changed. A dimmed row is drawn faded, as one
    /// waiting on the host.
    pub look: Look,
    /// KOTOR 2's minus and plus arrows at the row's two ends, as its stepped
    /// options have them: an options row that steps a value down and up
    /// (`arrow_at`).
    pub arrows: bool,
    /// A chain's feats, left to right (KOTOR's feat flow), in place of the
    /// rest.
    pub cells: Vec<Cell>,
    /// Images drawn inside the row's words (a pad's buttons), in order: one
    /// at each `BUTTON_MARK` byte of `text`, which leaves room for it.
    pub buttons: Vec<String>,
    /// A line under its words, as wide as they are (a heading's).
    pub underline: bool,
    /// A thin rule under the row, as wide as the row, in the colour of the
    /// interface's lines (a section's heading in a list of bindings).
    pub rule: bool,
    /// Its words at the left, `LEFT_ROW_INDENT` in, though its list centres
    /// its rows (a message box's points).
    pub left: bool,
    /// A colour for its words in place of the list's, while the row is
    /// neither focused nor chosen (the key mapping's Presets row).
    pub tint: Option<[f32; 3]>,
    /// A small picture inside the row at its left end (a bookmarked save's
    /// bookmark), over the row's frame. The row's words stay where they
    /// would be without it.
    pub mark: Option<String>,
    /// Words between the row's own and what it shows at its right end
    /// (`value`, `badge`), against that, in turn the longest that fits
    /// the room between them, or none: they never cut or move either (a
    /// binding's "Guns" one, "(Guns: LT)"). In `aside_tint`'s
    /// colour, and in the accent's gold, pictures too, with `aside_marked`
    /// (a change not yet saved): never underlined, as an underline marks
    /// the focus alone.
    pub aside: Vec<Vec<u8>>,
    /// The pictures at the `BUTTON_MARK`s of `aside`'s words, in order: a
    /// pad's buttons ("(Guns: also [RS])"), each form of the words
    /// taking them from the first.
    pub aside_buttons: Vec<String>,
    pub aside_tint: Option<[f32; 3]>,
    pub aside_marked: bool,
    /// Words right after the row's own ("(Default: LT)" after an action), where
    /// there is room for them left of the rest.
    pub beside: Option<Beside>,
    /// A colour for `value` in place of the row's (`tint`), while the row
    /// is neither focused nor chosen.
    pub value_tint: Option<[f32; 3]>,
    /// A binding's buttons at the row's right end in place of `value` and
    /// `badge`, which still name the first (the controller's Bindings
    /// list), in words joined with commas, unframed, the one the cursor is
    /// on in the focus colour and underlined. Left and Right step between
    /// them as between a chain's cells (`ListView::cell`).
    pub boxes: Vec<BindBox>,
    /// Its boxes all shown, though they run into its words: the row the
    /// cursor is on. Another shows its first and "+2" where they would.
    pub boxes_open: bool,
    /// Its buttons are the list's (`boxes`), even with none: they stand
    /// for the row's badge and value, which are not drawn.
    pub commas: bool,
}

/// A box of a binding's button in a row (`Row::boxes`): the words that say
/// how it is pressed (`Hold`) and the button's picture, as `value` and
/// `badge` show them, or words alone (the `+` that adds one).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BindBox {
    pub words: Option<Vec<u8>>,
    pub badge: Option<String>,
    /// Its words and outline in this colour (the "Guns" ones' gun
    /// colour, an edit's gold) in place of the row's.
    pub tint: Option<[f32; 3]>,
    /// Drawn faded: a button the "Guns" view has from Any weapon.
    pub faded: bool,
    /// The cursor is on it.
    pub chosen: bool,
    /// It adds a button (the `+`, "+ Add"): no comma before it.
    pub adds: bool,
}

/// A binding's button's height, of its row's, and its picture's, of that.
const BOX_TALL: f32 = 0.86;
const BOX_BADGE: f32 = 0.92;

/// What goes between two buttons of a row drawn with commas
/// (`Row::boxes`).
const COMMA_GAP: &[u8] = b", ";
/// How far "+ Add" stands from a Commas row's last button, in comma gaps
/// (`COMMA_GAP`), so that it reads apart from the bindings.
pub const ADD_APART: f32 = 1.75;
/// The line under the Commas row's button the cursor is on
/// (`Painter::comma_words`), the only underline, and how far under its
/// picture (layout pixels).
const COMMA_LINE_CHOSEN: f32 = 2.5;
const COMMA_LINE_GAP: f32 = 1.0;

/// The colour of a Commas row's words for `shown` (`Painter::comma_words`):
/// "+ Add" in the dim colour (`Palette::disabled`) but where the cursor is
/// on it (`chosen`), and then in the focus colour, underlined as a chosen
/// button is; another its own colour, the focus colour chosen, or the
/// row's (`row`).
pub fn comma_tint(
    shown: &BindBox,
    chosen: bool,
    row: Option<[f32; 3]>,
    palette: Palette,
) -> Option<[f32; 3]> {
    match (shown.adds, chosen) {
        (true, false) => Some(palette.disabled),
        (true, true) => Some(palette.hilight),
        (false, true) => shown.tint.or(Some(palette.hilight)),
        (false, false) => shown.tint.or(row),
    }
}

/// How far past the end of a row's right column (`ROW_END` in) the picture
/// `name`, `tall` high, reaches, so that the buttons of a list are centred on
/// one column by their last one: a bumper or a trigger, the widest, ends where
/// the column does, and a face button or the D-pad half their difference
/// before it (less than nothing). 0 for a picture of no pad's.
fn column_hang(textures: &mut dyn Textures, source: Source, name: &str, tall: f32) -> f32 {
    let Some((pad, chord)) = name.rsplit_once('_') else {
        return 0.0;
    };
    let mut wide = |button: &str| {
        let id = textures.texture(source, &format!("{pad}_{button}"))?;
        let (iw, ih) = textures.size(id);
        Some(tall * iw as f32 / ih.max(1) as f32)
    };
    let last = chord.rsplit('+').next().unwrap_or(chord);
    (wide(last).zip(wide("righttrigger"))).map_or(0.0, |(own, widest)| (own - widest) / 2.0)
}

/// Boxes as `box_places` places them: the box each shows, and its rectangle.
pub type BoxPlaces = Vec<(Option<usize>, [f32; 4])>;

/// Where `row`'s boxes (`Row::boxes`) are drawn in `proto`, the row as
/// placed, by the box each shows, from the left: all of them, or where
/// they would run into the row's words and it is not `boxes_open`, the
/// first and a box "+2" that stands for the rest (`None`). How far in
/// from the row's right end they reach goes with them.
pub fn box_places(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    row: &Row,
) -> (BoxPlaces, f32) {
    let row = fitted_row(textures, source, proto, row);
    box_places_of(textures, source, proto, &row)
}

/// `row` with the first of its wordings (`Row::shorter`) that leaves room for
/// what it shows at its right end, and for some of its words beside that
/// (`Row::aside`) where any wording does: its last where none has room. As it
/// is where it has one wording, or nothing at its right end.
pub fn fitted_row<'a>(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    row: &'a Row,
) -> std::borrow::Cow<'a, Row> {
    use std::borrow::Cow;
    if row.shorter.is_empty() || (row.value.is_none() && row.boxes.is_empty()) {
        return Cow::Borrowed(row);
    }
    let Some(font) = proto_font(textures, source, proto) else {
        return Cow::Borrowed(row);
    };
    let [l, _, w, _] = rect_of(proto);
    let reach = if row.boxes.is_empty() {
        value_span(textures, source, proto, row).map_or(0.0, |[left, _]| l + w - left)
    } else {
        let open = Row {
            boxes_open: true,
            ..row.clone()
        };
        box_places_of(textures, source, proto, &open).1
    };
    let beside = (row.aside.iter())
        .map(|words| font.measure(words) + ASIDE_GAP)
        .reduce(f32::min)
        .unwrap_or(0.0);
    let room = w - reach - ASIDE_GAP;
    let forms = || std::iter::once(&row.text).chain(&row.shorter);
    let text = forms()
        .find(|words| font.measure(words) <= room - beside)
        .or_else(|| forms().find(|words| font.measure(words) <= room))
        .or(row.shorter.last())
        .unwrap_or(&row.text);
    Cow::Owned(Row {
        text: text.clone(),
        shorter: Vec::new(),
        ..row.clone()
    })
}

/// `box_places` of a row in the wording it is shown in.
fn box_places_of(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    row: &Row,
) -> (BoxPlaces, f32) {
    if row.boxes.is_empty() {
        return (Vec::new(), 0.0);
    }
    let [l, t, w, h] = rect_of(proto);
    let font = (proto.text.as_ref()).and_then(|text| {
        font_at(
            textures,
            source,
            &text.font,
            proto.own.text_size.unwrap_or(1.0),
        )
    });
    let measure = |words: &[u8]| font.as_ref().map_or(0.0, |(_, font)| font.measure(words));
    let tall = h * BOX_TALL;
    // A comma and a space between two.
    let gap = measure(COMMA_GAP);
    let mut wide = |shown: &BindBox| {
        let pictured = (shown.badge.as_deref())
            .and_then(|badge| textures.texture(Source::Campaign, badge))
            .map_or(0.0, |id| {
                let (iw, ih) = textures.size(id);
                tall * BOX_BADGE * iw as f32 / ih.max(1) as f32
            });
        let words = shown.words.as_deref().map_or(0.0, measure);
        let between = if words > 0.0 && pictured > 0.0 {
            INLINE_GAP
        } else {
            0.0
        };
        (words + between + pictured).ceil()
    };
    let widths: Vec<f32> = row.boxes.iter().map(&mut wide).collect();
    let total =
        |widths: &[f32]| widths.iter().sum::<f32>() + gap * (widths.len().max(1) - 1) as f32;
    let room = w - ROW_END - measure(&row.text) - ASIDE_GAP;
    let shown: Vec<(Option<usize>, f32)> =
        if row.boxes_open || total(&widths) <= room || row.boxes.len() < 2 {
            widths
                .iter()
                .enumerate()
                .map(|(at, wide)| (Some(at), *wide))
                .collect()
        } else {
            let more = BindBox {
                words: Some(format!("+{}", row.boxes.len() - 1).into_bytes()),
                ..BindBox::default()
            };
            vec![(Some(0), widths[0]), (None, wide(&more))]
        };
    // "+ Add" of a row drawn with commas stands further off its buttons
    // (`ADD_APART`), and with no comma before it.
    let apart = |at: Option<usize>| match at.and_then(|at| row.boxes.get(at)) {
        Some(shown) if shown.adds => gap * (ADD_APART - 1.0),
        _ => 0.0,
    };
    let reach = total(&shown.iter().map(|(_, wide)| *wide).collect::<Vec<_>>())
        + shown.iter().map(|(at, _)| apart(*at)).sum::<f32>();
    // By its last button's picture, where that ends the row.
    let hang = (shown.last())
        .and_then(|(at, _)| row.boxes.get((*at)?))
        .and_then(|last| last.badge.as_deref())
        .map_or(0.0, |badge| {
            column_hang(textures, Source::Campaign, badge, tall * BOX_BADGE)
        });
    let mut x = l + w - ROW_END + hang - reach;
    let top = t + (h - tall) / 2.0;
    let places = (shown.into_iter())
        .map(|(at, wide)| {
            x += apart(at);
            let place = (at, [x, top, wide, tall]);
            x += wide + gap;
            place
        })
        .collect();
    (places, reach + ROW_END - hang)
}

/// Whether `x` is on `row`'s words beside its boxes (`Row::aside`, "(Guns:
/// also Y)"): between the row's own words and its first box, while
/// it has both.
pub fn on_aside(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    row: &Row,
    x: f32,
) -> bool {
    let row = &*fitted_row(textures, source, proto, row);
    // A row with no boxes, its value at its right end (the gun switch's
    // "Any weapon |" beside "Guns"): between its own words and its
    // value.
    if !row.aside.is_empty()
        && row.boxes.is_empty()
        && !row.commas
        && let Some([value, _]) = value_span(textures, source, proto, row)
    {
        if !aside_shown(textures, source, proto, row) {
            return false;
        }
        let [l, ..] = rect_of(proto);
        // Its own words with their pictures (the picker's heading).
        let words = row_wide(textures, source, proto, &row.text, &row.buttons)
            .or_else(|| proto_font(textures, source, proto).map(|font| font.measure(&row.text)))
            .unwrap_or(0.0);
        return x > l + words + ASIDE_GAP / 2.0 && x < value - ASIDE_GAP / 2.0;
    }
    if row.aside.is_empty() || row.boxes.is_empty() {
        return false;
    }
    let (places, _) = box_places(textures, source, proto, row);
    let Some((_, [first, ..])) = places.first() else {
        return false;
    };
    let [l, ..] = rect_of(proto);
    let font = (proto.text.as_ref()).and_then(|text| {
        font_at(
            textures,
            source,
            &text.font,
            proto.own.text_size.unwrap_or(1.0),
        )
    });
    let words = font
        .as_ref()
        .map_or(0.0, |(_, font)| font.measure(&row.text));
    x > l + words + ASIDE_GAP / 2.0 && x < first - ASIDE_GAP / 2.0
}

/// The font a list row's words are drawn in.
fn proto_font(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
) -> Option<std::sync::Arc<Font>> {
    let text = proto.text.as_ref()?;
    font_at(
        textures,
        source,
        &text.font,
        proto.own.text_size.unwrap_or(1.0),
    )
    .map(|(_, font)| font)
}

/// Where the value of a row with no boxes stands across (`Row::value`, its
/// words right-aligned left of its badge): its left and right. None for a
/// row with none.
fn value_span(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    row: &Row,
) -> Option<[f32; 2]> {
    let value = row.value.as_ref()?;
    let [l, _, w, h] = rect_of(proto);
    let badged = (row.badge.as_ref())
        .and_then(|badge| textures.texture(Source::Campaign, badge))
        .map_or(0.0, |id| {
            let (width, height) = textures.size(id);
            h * BADGE * width as f32 / height.max(1) as f32 + ROW_END
        });
    let right = l + w - ROW_END - badged;
    let wide = proto_font(textures, source, proto).map_or(0.0, |font| font.measure(value));
    Some([right - wide, right])
}

/// Whether a row with no boxes shows any of its words beside its value
/// (`Row::aside`), as `Painter::aside` finds room for them: the longest
/// form that fits between its own words and its value.
fn aside_shown(textures: &mut dyn Textures, source: Source, proto: &Control, row: &Row) -> bool {
    let Some(font) = proto_font(textures, source, proto) else {
        return false;
    };
    let Some([value, _]) = value_span(textures, source, proto, row) else {
        return false;
    };
    let rect = rect_of(proto);
    let [inside, ..] =
        (proto.border.as_ref()).map_or(rect, |border| inner(rect, dimension(&*textures, border)));
    let start = if row.text.is_empty() {
        inside
    } else {
        // With their pictures (the picker's heading).
        let words = row_wide(textures, source, proto, &row.text, &row.buttons);
        inside + words.unwrap_or_else(|| font.measure(&row.text)) + ASIDE_GAP
    };
    aside_fits(&row.aside, value - ASIDE_GAP - start, |words| {
        font.measure(words)
    })
    .is_some()
}

/// Whether `x` is on the value words of `row`, a row with no boxes
/// (`Row::value`): "Guns" on the gun switch. Only where the row shows
/// words beside it too (`Row::aside`, the switch's "Any weapon |"):
/// "Guns" alone is the whole switch, and a click on it is the row's.
pub fn on_value(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    row: &Row,
    x: f32,
) -> bool {
    if !row.boxes.is_empty() || row.commas || !aside_shown(textures, source, proto, row) {
        return false;
    }
    value_span(textures, source, proto, row)
        .is_some_and(|[left, right]| x > left - ASIDE_GAP / 2.0 && x < right + ROW_END / 2.0)
}

/// The box of `row`'s under `x` (`box_places`), by its place among them;
/// left of them the first, and between two the one before.
pub fn box_at(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    row: &Row,
    x: f32,
) -> usize {
    let (places, _) = box_places(textures, source, proto, row);
    (places.iter())
        .rev()
        .find(|(_, [left, ..])| x >= *left)
        .and_then(|(at, _)| *at)
        .unwrap_or(0)
}

/// The frame of a bar of words over play (`Painter::bar`): KOTOR's own of its
/// Cancel Combat button.
const BAR_CORNER: &str = "uibit_brdr_16bct";
const BAR_EDGE: &str = "uibit_brdr_16bet";
/// The room its rounded ends take, of its height.
const BAR_END: f32 = 0.2;

/// How tall a bar for words `tall` stands: an even number of pixels, as its
/// frame's halves meet at its middle.
fn bar_tall(tall: f32) -> f32 {
    (tall / 2.0).ceil() * 2.0
}

/// The follow line's words (`Painter::follow_prompt`), and the room
/// between its three parts (layout pixels, at a 600-high window).
const FOLLOWING: &[u8] = b"Following: ";
const FOLLOW_APART: f32 = 18.0;
/// The light of a button just pressed, a pager's side's (`PRESSED`) and the
/// follow line's (`FollowSide::pressed`), and of the heading a jump lands on:
/// the interface's own colour (`base`) most of the way to white, as the
/// highlight is where the cursor is and gold a change not saved. Over a
/// button's picture shows its light one (`icons::lit_texture`), easing back.
pub fn press_light(base: [f32; 3]) -> [f32; 3] {
    mix(base, [1.0; 3], 0.72)
}

/// How far in from its list's left a row set to the left starts (layout
/// pixels).
const LEFT_ROW_INDENT: i32 = 24;

/// The byte of a row's words where its next image of `Row::buttons` goes.
pub const BUTTON_MARK: u8 = 0x01;
/// An image inside a row's words: its height, of the row's, and the room
/// beside it on each side (layout pixels).
const INLINE_TALL: f32 = 1.0;
const INLINE_GAP: f32 = 4.0;

/// The room after an image among a row's words (`Row::buttons`,
/// `Row::aside_buttons`) before `next`, the words that follow it:
/// `INLINE_GAP`, but none before a closing bracket or a mark that closes
/// up to the word before it, so "(Guns: [LT])" closes up as "(Guns:
/// LT)" does. Every painter of words with pictures keeps to it.
pub fn gap_after(next: &[u8]) -> f32 {
    match next.first() {
        Some(b')' | b']' | b',' | b'.' | b';' | b':' | b'!' | b'?') => 0.0,
        _ => INLINE_GAP,
    }
}

/// Where words after a picture in a row's aside start, and the words
/// drawn: words drawn leave out the spaces they start with, so those
/// spaces' width (by `measure`) is where they start, from where the words
/// stand in the measure. Without it "(Guns: [LT] is Aim)" read "[LT]is
/// Aim" at 800x600.
pub fn part_drawn<'a>(part: &'a [u8], measure: &dyn Fn(&[u8]) -> f32) -> (f32, &'a [u8]) {
    let lead = part.iter().take_while(|byte| **byte == b' ').count();
    (measure(&part[..lead]), &part[lead..])
}

/// The room before an image among a row's words after `before`, the words
/// that come before it: `INLINE_GAP`, but none after an opening bracket,
/// so "([RS] is Pistol grip)" opens up to its picture as "(RS is Pistol
/// grip)" does, as `gap_after` closes it.
pub fn gap_before(before: &[u8]) -> f32 {
    match before.last() {
        Some(b'(' | b'[') => 0.0,
        _ => INLINE_GAP,
    }
}

/// How many spaces stand for an image `wide` across in a row's words
/// (`Row::buttons`), `space` the width of one, after `before` and before
/// `next`, the words each side of it: its width and its room each side
/// (`gap_before`, `gap_after`).
fn inline_room(wide: f32, space: f32, (before, next): (&[u8], &[u8])) -> usize {
    ((wide + gap_before(before) + gap_after(next)) / space).ceil() as usize
}

/// A row's underline: how far down the row it lies, of the row's height,
/// and how thick it is (layout pixels).
const UNDERLINE_AT: f32 = 0.8;
const UNDERLINE_THICK: f32 = 1.5;
/// How far under words that wrap their underline lies, of a line.
const UNDERLINE_GAP: f32 = 0.25;
/// A row's rule: how far down the row it lies, of the row's height. It is
/// as thick as an underline.
const RULE_AT: f32 = 0.9;

/// The parts of a row with arrows that a pointer can be on
/// (`arrow_at`): its minus arrow and its plus arrow. Anywhere else on the
/// row is part 0.
pub const ROW_MINUS: usize = 1;
pub const ROW_PLUS: usize = 2;

/// An arrow's side as a share of its row's height: KOTOR 2's 28 pixel
/// arrows beside its 36 pixel stepped options.
const ARROW: f32 = 28.0 / 36.0;

/// Where a row's minus and plus arrows are drawn: squares at its left and
/// right ends, centred on its height.
fn arrow_rects(row: &Control) -> [[f32; 4]; 2] {
    let [l, t, w, h] = rect_of(row);
    let side = h * ARROW;
    let top = t + (h - side) / 2.0;
    [[l, top, side, side], [l + w - side, top, side, side]]
}

/// How far from its row's left a check box's words start when they are
/// set right of its mark (`Look::after_mark`), for a row `tall` high: the
/// mark's width (`Painter::check_mark`, three quarters of half the row)
/// and half that again, clear of it.
pub fn after_mark(tall: f32) -> f32 {
    tall / 2.0 * 0.75 * 1.5
}

/// A framed button's arrow as a share of its height, and how far in from
/// its ends the arrows stand: inside the frame, clear of its edge.
const BUTTON_ARROW: f32 = 0.6;
const BUTTON_ARROW_IN: f32 = 0.25;

/// Where a button's minus and plus arrows are drawn (`ControlState::arrows`):
/// squares inside its frame at its left and right ends, centred on its
/// height.
fn button_arrow_rects(button: &Control) -> [[f32; 4]; 2] {
    let [l, t, w, h] = rect_of(button);
    let side = h * BUTTON_ARROW;
    let (top, inset) = (t + (h - side) / 2.0, h * BUTTON_ARROW_IN);
    [
        [l + inset, top, side, side],
        [l + w - inset - side, top, side, side],
    ]
}

/// The part of a button with arrows under `x` (layout pixels): `ROW_MINUS`
/// from its left end to past its minus arrow, `ROW_PLUS` likewise at its
/// right, or 0 for the rest of the button.
pub fn button_arrow_at(button: &Control, x: f32) -> usize {
    let [minus, plus] = button_arrow_rects(button);
    if x <= minus[0] + minus[2] {
        ROW_MINUS
    } else if x >= plus[0] {
        ROW_PLUS
    } else {
        0
    }
}

/// The part of a row with arrows under `x` (layout pixels): `ROW_MINUS`,
/// `ROW_PLUS`, or 0 for the rest of the row.
pub fn arrow_at(proto: &Control, x: f32) -> usize {
    let [minus, plus] = arrow_rects(proto);
    let inside = |rect: [f32; 4]| x >= rect[0] && x <= rect[0] + rect[2];
    if inside(minus) {
        ROW_MINUS
    } else if inside(plus) {
        ROW_PLUS
    } else {
        0
    }
}

/// A feat in a chain row: its icon and where the character stands with it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cell {
    pub icon: Option<String>,
    pub look: CellLook,
}

/// KOTOR's feat flow's states: had (or granted), picked now, open to pick,
/// not open (the arrow to it hidden).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CellLook {
    Known,
    Picked,
    Open,
    #[default]
    Closed,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListView {
    pub rows: Vec<Row>,
    /// The first row shown.
    pub first: usize,
    pub selected: Option<usize>,
    pub focused: Option<usize>,
    /// The selected row's chosen cell (a chain row's).
    pub cell: usize,
    /// The chain cell the pointer or the cursor rests on, by row and cell:
    /// read, not chosen.
    pub hover: Option<(usize, usize)>,
    /// Each row as tall as its text wrapped (a message, a description),
    /// at least the prototype's height.
    pub fit: bool,
    /// Fitted rows that are still chosen (a conversation's replies); a
    /// fitted list is otherwise read.
    pub pick: bool,
    /// The rows rise through the list at so many layout pixels a second,
    /// from below it until the last has gone (the credits): the stack
    /// keeps the time and the screen hears when they have gone
    /// (`Screen::rolled`).
    pub roll: Option<f32>,
    /// How far the rows are drawn up from their place (layout pixels).
    pub offset: i32,
    /// The list shows its last rows (a log), until the player scrolls it.
    pub follow: bool,
    /// Read rows (`fit`) take this many layout pixels more width, the room
    /// of the list's scroll bar, while their words fit without scrolling
    /// at that width.
    pub bar_room: i32,
    /// Layout pixels kept clear under read rows, at the list's foot. The
    /// rows are cut there and scroll in the height above it.
    pub foot: i32,
    /// Read rows show whole lines only: a line that would be cut at the
    /// list's foot is left for the next scroll, so no letter is cut
    /// through.
    pub whole_lines: bool,
    /// Rows to pick show their scroll bar only while they do not all fit,
    /// as words to read do: a question box's few answers have none.
    pub bar_while_scrolls: bool,
    /// A dropdown's box (`section_filter::box_state`): the focus lights its
    /// frame and words, as a button's, with no bar behind its one row, which
    /// covered the frame.
    pub boxed: bool,
}

impl ListView {
    /// Whether the list shows words to read, each row as tall as its
    /// lines, rather than rows to pick or the credits' roll.
    pub fn reads(&self) -> bool {
        self.fit && !self.pick && self.roll.is_none()
    }
}

/// How a control's or a list row's usual look is changed. Any of these may
/// be set together.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Look {
    /// Its border, or the picture in its place, at the pulsing alpha
    /// (`Painter::pulsing`): KOTOR's pulsing borders.
    pub pulsing: bool,
    /// Its text and border in red whether chosen or not: an item the member
    /// may not wear.
    pub refused: bool,
    /// Its text and border in the disabled colour while it still takes a
    /// press, or is still pointed at and described: K1's map page's return
    /// button, where a press says why it is refused, and an option that
    /// kjk does not do yet.
    pub greyed: bool,
    /// A check box drawn with its words alone, without its mark: an options
    /// row that steps a choice or opens a page.
    pub unmarked: bool,
    /// Everything the control draws is in the disabled look (`dim`): faded
    /// to the opacity `DIMMED` and in shades of grey. The HUD dims an action
    /// bar slot that the character cannot use now.
    pub dimmed: bool,
    /// Everything the control draws is at the opacity `FADED`, in its own
    /// colours. K1 draws an empty column of its target menu so.
    pub faded: bool,
    /// Its border and its highlight are the campaign's own art, drawn in the
    /// art's own colours, where the skin's art would be recoloured. In K1
    /// the target menu's columns then have K1's frames, whose highlight
    /// edge is K1's yellow.
    pub own_art: bool,
    /// Chosen (`ControlState::selected`) without the focus, it keeps its
    /// plain border and shows the choice by its words in the highlight
    /// colour alone. The graphics menu's open tab looks so, so that only
    /// the control with the focus has the highlight frame.
    pub chosen_words: bool,
    /// A tab of a row of tabs inside a page. The selected one, while it
    /// does not have the focus, shows a thin bar under its words in the
    /// highlight colour, so it does not rest on its colour alone.
    pub tab: bool,
    /// A check box's words set in the row right of its mark, half the
    /// mark's width clear of it (`after_mark`), rather than across the
    /// whole row: the controller page's check boxes, two to a row.
    pub after_mark: bool,
    /// Its words use the control's whole height, so a second line can run
    /// over the top and bottom edges of its frame. Inside the frame there
    /// is room for one line only. KOTOR 2's save rows show a save's name
    /// and, on a line under it, when the save was made, and the two lines
    /// are taller than the inside of the row's frame.
    pub over_frame: bool,
    /// Its frame shows, across its middle, the brighter band a frame this
    /// many layout pixels tall has where its top and bottom halves overlap
    /// (a dropdown's box, one row tall, with corners taller than half of
    /// it): a box taller than that, the controller menu's switch of sets
    /// of controls as tall as the title bar, so reads as the dropdowns'
    /// boxes do. None where 0.
    pub band_of: f32,
    /// Its words on one line: the first of its shorter words
    /// (`ControlState::shorter`) that fits on one, rather than its own
    /// wrapped onto two where the box is just tall enough for them (the
    /// controller menu's buttons, where two lines touch the frame).
    pub one_line: bool,
    /// Its words, where too wide for its box, show their end, their first
    /// letters left out: an edit box's, so that the caret at the end of a
    /// long line typed stays in sight. Room for the blinking caret is kept
    /// at its end, so that the line stays still as the caret blinks.
    pub tail: bool,
    /// Its words underlined and dim, as a dropdown's heading ("Built-in"):
    /// a dropdown's box while its list is open names what the list is.
    pub underlined: bool,
    /// Everything the control draws at this share of its opacity, in its
    /// own colours (`None`: its own). The controller HUD draws its action slots
    /// so (`hud::slot_opacity`).
    pub opacity: Option<f32>,
    /// Its frame left out and a plain shape of one colour in its place,
    /// drawn under its words (`Backed`): a dropdown's box while its list
    /// is open, which with the list reads as one piece.
    pub backed: Option<Backed>,
}

/// A control's plain shape in place of its frame (`Look::backed`): one
/// colour, its top or bottom corners rounded by `round` layout pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Backed {
    pub colour: [f32; 3],
    pub round: f32,
    pub top: bool,
    pub bottom: bool,
}

/// `rect` in `backed`'s colour, its corners rounded where it asks: whole
/// pixel rows, each as wide as the circle is there.
pub fn backed_quads(rect: [f32; 4], backed: Backed) -> Vec<Quad> {
    let [l, t, w, h] = rect;
    let colour = [backed.colour[0], backed.colour[1], backed.colour[2], 1.0];
    let round = backed.round.min(w / 2.0).min(h / 2.0).max(0.0);
    let [top, bottom] = [backed.top, backed.bottom].map(|on| if on { round } else { 0.0 });
    let mut out = vec![Quad::solid([l, t + top, w, h - top - bottom], colour)];
    let rows = round.ceil() as usize;
    for row in 0..rows {
        let from_edge = row as f32;
        let tall = (round - from_edge).min(1.0);
        let dy = round - from_edge - tall / 2.0;
        let inset = round - (round * round - dy * dy).max(0.0).sqrt();
        if backed.top {
            out.push(Quad::solid(
                [l + inset, t + from_edge, w - 2.0 * inset, tall],
                colour,
            ));
        }
        if backed.bottom {
            out.push(Quad::solid(
                [l + inset, t + h - from_edge - tall, w - 2.0 * inset, tall],
                colour,
            ));
        }
    }
    out
}

/// What a screen says of a control this frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ControlState {
    pub hidden: bool,
    /// A colour washed over its whole box after its frame and fill, under
    /// its words and rows (the controller's lists in the "Guns" view,
    /// `key_mapping::gun_wash`).
    pub wash: Option<[f32; 4]>,
    pub disabled: bool,
    pub focused: bool,
    pub selected: bool,
    pub hovered: bool,
    /// In place of the layout's text.
    pub text: Option<Vec<u8>>,
    /// In turn in place of `text` where it wraps past the control's box:
    /// the first that fits, else the last.
    pub shorter: Vec<Vec<u8>>,
    /// In place of the layout's text, a talk-table entry's.
    pub strref: Option<u32>,
    /// `strref` is KOTOR 2's (the skin's talk table), not the campaign's.
    pub skin_strref: bool,
    /// What the entry's tokens (`<CUSTOM0>`, by name without the brackets)
    /// read as.
    pub tokens: Vec<(&'static str, Vec<u8>)>,
    /// In place of the border's fill (a portrait, an icon, a map).
    pub fill: Option<String>,
    /// A progress bar's or slider's share, 0 to 1.
    pub value: Option<f32>,
    /// KOTOR 2's minus and plus arrows at the control's ends, as a stepped
    /// list row has them (`arrow_rects`); a click on one steps back or on
    /// (`Screen::arrow`).
    pub arrows: bool,
    pub list: Option<ListView>,
    /// A 3D view over the control's fill (the game renders it).
    pub scene: Option<crate::vm::SceneView>,
    /// The 3D view reaches the window's sides past the layout's, at the
    /// layout's scale (the main menu's smoke and mist across a wide window).
    pub wide: bool,
    /// The size in layout pixels that the 3D view's image is made for, when
    /// the control is drawn at another size (a growing class tile,
    /// `Screen::grown`). The stack sets it. The image keeps this size, so
    /// the view's scene is not read again while the control grows. The
    /// image is shown scaled to the control's height and cut to its width,
    /// which is what the same lens sees through a view of the control's
    /// shape.
    pub scene_size: Option<[f32; 2]>,
    /// How far the 3D view's figure is turned about its upright axis, in
    /// radians, counterclockwise seen from above. The game turns the figure
    /// alone, not its stage (`DrawList::turns`).
    pub scene_turn: Option<f32>,
    /// A colour in place of the layout's: its text's, its border's, a
    /// bar's fill.
    pub tint: Option<[f32; 3]>,
    /// A progress bar's art in place of the layout's, and the colour it is
    /// drawn in in place of the layout's bar colour (KOTOR's own vitality
    /// red and poisoned green): the art kept, unlike `tint`.
    pub bar: (Option<String>, Option<[f32; 3]>),
    /// A colour the control shows as what it holds, apart from its frame
    /// and its words: a swatch's (`crate::components`). It is the colour
    /// itself, never recoloured for KOTOR 1.
    pub shown_colour: Option<[f32; 3]>,
    /// Numbers for the control's component by name, such as where a slider's
    /// fill starts (`value_named`). Each component lists the names it reads
    /// (`Component::values`), so a new component needs no new field here.
    pub values: Vec<(&'static str, f32)>,
    /// The stack sets it on an edit box that holds no words, so that the
    /// layout's hint shows (`Own::hint`).
    pub empty: bool,
    /// How its usual look is changed.
    pub look: Look,
    /// How far its picture (`fill`) is turned about its middle, in radians
    /// clockwise.
    pub spin: f32,
}

impl ControlState {
    /// The number the screen gives the control's component as `name`
    /// (`values`).
    pub fn value_named(&self, name: &str) -> Option<f32> {
        (self.values.iter())
            .find(|(known, _)| *known == name)
            .map(|(_, value)| *value)
    }
}

/// Whether a control shows words: the screen's, a strref's, or the
/// layout's own. KOTOR 2 draws a toggle with words as a check box, its mark
/// at the left of the words (`Painter::check_mark`), and one without words
/// as a button whose picture fills it.
fn worded(text: &fmt_odyssey::gui::Text, state: &ControlState) -> bool {
    state.text.as_ref().is_some_and(|words| !words.is_empty())
        || state.strref.is_some()
        || text.strref.is_some()
        || !text.text.is_empty()
}

/// A state's talk-table entry, its tokens filled in.
fn told(textures: &dyn Textures, state: &ControlState) -> Option<Vec<u8>> {
    let source = if state.skin_strref {
        Source::Skin
    } else {
        Source::Campaign
    };
    let words = textures.text(source, state.strref?)?;
    Some(fill_tokens(words, &state.tokens))
}

/// A list's words without rows (its text or its strref's), as one row
/// fitted to them. The painter draws such a list this way, and the stack
/// scrolls it by lines the same way.
pub(crate) fn words_view(textures: &dyn Textures, state: &ControlState) -> Option<ListView> {
    let words = state.text.clone().or_else(|| told(textures, state))?;
    Some(ListView {
        rows: vec![Row {
            text: words,
            ..Row::default()
        }],
        fit: true,
        ..ListView::default()
    })
}

/// The prototype that the read rows of `view` (`ListView::fit`) are drawn
/// with in `list`, and the height they are shown in. The rows take the
/// view's `bar_room` more width while all of them fit in that height at
/// that width, and the view's `foot` is left out of the height.
pub fn read_proto(
    textures: &mut dyn Textures,
    source: Source,
    list: &Control,
    proto: &Control,
    view: &ListView,
) -> (Control, i32) {
    let room = list.extent.top + list.extent.height - proto.extent.top - view.foot;
    let mut wide = proto.clone();
    if view.bar_room > 0 {
        wide.extent.width += view.bar_room;
        let total: i32 = (view.rows.iter())
            .map(|row| row_tall(textures, source, &wide, row) + list.padding)
            .sum();
        if total - list.padding <= room {
            return (wide, room);
        }
    }
    (proto.clone(), room)
}

/// What every painter of one frame paints with besides its textures and
/// its layout's source: the palette, a pulsing border's alpha this frame
/// (`Stack::pulsing`), and whether each control leaves a mark for a
/// control tree (`DrawList::marks`). Painters are handed out by
/// `Brush::painter`, so none forgets the marks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    pub palette: Palette,
    pulsing: f32,
    marked: bool,
}

impl Brush {
    pub fn new(palette: Palette, pulsing: f32, marked: bool) -> Brush {
        Brush {
            palette,
            pulsing,
            marked,
        }
    }

    pub fn pulsing(self) -> f32 {
        self.pulsing
    }

    /// Each control drawn leaves a mark for a control tree.
    pub fn marks(self) -> bool {
        self.marked
    }

    /// The same brush with what pulses at full alpha, for a list kept over
    /// frames that is dimmed by each frame's pulse (`Painter::pulses`).
    pub fn steady(self) -> Brush {
        Brush {
            pulsing: 1.0,
            ..self
        }
    }

    pub fn painter<'a>(self, textures: &'a mut dyn Textures, source: Source) -> Painter<'a> {
        let mut painter = Painter::new(textures, self.palette);
        painter.source = source;
        painter.pulsing = self.pulsing;
        painter.marked = self.marked;
        painter
    }
}

pub struct Painter<'a> {
    pub textures: &'a mut dyn Textures,
    pub palette: Palette,
    /// Where the layout being painted came from.
    pub source: Source,
    /// The focus's alpha, 0.2 to 1 and back.
    pub pulse: f32,
    /// A pulsing border's alpha, 1 to 0.4 and back (`Stack::pulsing`).
    pub pulsing: f32,
    /// The quads it painted at the pulsing alpha, as ranges of the draw
    /// list's quads. A caller that keeps the list paints with `pulsing` at
    /// 1 and multiplies these quads' alpha by the pulse of each frame.
    pub pulses: Vec<std::ops::Range<usize>>,
    pub refusals: Vec<String>,
    /// Each control painted leaves a mark (`DrawList::marks`). Only the
    /// headless renders want them.
    marked: bool,
    /// The mark of the control being painted, which the words it sets are
    /// added to.
    marking: Option<usize>,
    /// Optional UI data bus for bus-aware components (`radial_wheel`).
    pub bus: Option<&'a crate::bus::UiDataBus>,
    /// Whether it paints a menu that fills its frame, rather than a popup
    /// or the HUD. A menu's lists of words to read, such as an item's
    /// description, show their scroll bars at all times, as KOTOR 2's
    /// menus do (`Painter::list`).
    pub menu: bool,
}

/// A texture name that means "none".
pub(crate) fn none(name: &str) -> bool {
    name.is_empty() || name == "0"
}

pub(crate) fn rgba(rgb: [f32; 3], alpha: f32) -> [f32; 4] {
    [rgb[0], rgb[1], rgb[2], alpha]
}

/// A control's extent: left, top, width, height.
pub fn rect_of(control: &Control) -> [f32; 4] {
    let extent = control.extent;
    [
        extent.left as f32,
        extent.top as f32,
        extent.width as f32,
        extent.height as f32,
    ]
}

/// The border, when it has something to draw.
pub(crate) fn textured(border: &Option<Border>) -> Option<&Border> {
    border.as_ref().filter(|border| has_textures(border))
}

fn has_textures(border: &Border) -> bool {
    !(none(&border.corner) && none(&border.edge) && none(&border.fill))
}

/// How tall a list's fixed rows are: a chain row KOTOR's feat flow's
/// height, any other its prototype's.
pub fn proto_height(proto: &Control, view: Option<&ListView>) -> i32 {
    match view {
        Some(view) if view.rows.iter().any(|row| !row.cells.is_empty()) => FLOW_HEIGHT,
        _ => proto.extent.height,
    }
}

/// How many prototype rows fit inside a list box's inset room so the last
/// visible row is not clipped below the list.
pub fn rows_that_fit(list: &Control, view: Option<&ListView>) -> usize {
    let Some(proto) = &list.proto else {
        return 0;
    };
    let height = proto_height(proto, view);
    let step = height + list.padding;
    if step <= 0 {
        return 0;
    }
    let inset = (proto.extent.top - list.extent.top).max(0);
    let symmetric = list.extent.height - 2 * inset;
    let room = if symmetric >= height {
        symmetric
    } else {
        list.extent.top + list.extent.height - proto.extent.top
    };
    if room < height {
        return 0;
    }
    ((room + list.padding) / step).max(0) as usize
}

impl<'a> Painter<'a> {
    pub fn new(textures: &'a mut dyn Textures, palette: Palette) -> Painter<'a> {
        Painter {
            textures,
            palette,
            source: Source::Campaign,
            pulse: 1.0,
            pulsing: 1.0,
            pulses: Vec::new(),
            refusals: Vec::new(),
            marked: false,
            marking: None,
            bus: None,
            menu: false,
        }
    }

    /// The part of `control` inside its frame, where its words go.
    pub(crate) fn inside_frame(&self, control: &Control) -> [f32; 4] {
        let rect = rect_of(control);
        control
            .border
            .as_ref()
            .map_or(rect, |border| inner(rect, self.dimension(border)))
    }

    /// `border`'s dimension in layout pixels (`dimension`), at the
    /// textures' sizing.
    fn dimension(&self, border: &Border) -> f32 {
        dimension(&*self.textures, border)
    }

    fn refuse(&mut self, why: String) {
        if !self.refusals.contains(&why) {
            self.refusals.push(why);
        }
    }

    fn texture(&mut self, source: Source, name: &str) -> Option<TextureId> {
        if none(name) {
            return None;
        }
        let found = self.textures.texture(source, name);
        if found.is_none() {
            self.refuse(format!("texture {name}"));
        }
        found
    }

    /// A layout colour as drawn: white when unset, recoloured with its art, and
    /// in the colours of the active mods.
    pub(crate) fn color(&self, color: Option<[f32; 3]>) -> [f32; 3] {
        let color = color.unwrap_or([1.0; 3]);
        if self.textures.recoloured(self.source) {
            skin::recolour_layout_with(self.textures.tokens(), color)
        } else {
            skin::mod_colour(self.textures.tokens(), color)
        }
    }

    /// The colour of the interface's lines and text for the layout being
    /// drawn (`skin::interface_colour_with`).
    pub fn interface_colour(&self) -> [f32; 3] {
        skin::interface_colour_with(
            self.textures.tokens(),
            self.textures.recoloured(self.source),
        )
    }

    /// `name` (read from `source`) stretched over `rect`.
    pub(crate) fn image(
        &mut self,
        source: Source,
        name: &str,
        rect: [f32; 4],
        color: [f32; 4],
        out: &mut DrawList,
    ) {
        if let Some(id) = self.texture(source, name) {
            out.quads.push(Quad {
                additive: self.textures.additive(id),
                ..Quad::image(rect, id, color)
            });
        }
    }

    /// A border over `rect`: fill, edges, corners; `tint` colours the
    /// edges and corners.
    pub fn border(&mut self, border: &Border, rect: [f32; 4], tint: [f32; 4], out: &mut DrawList) {
        self.frame(border, None, rect, tint, out);
    }

    /// The band across the middle of the frame `border` at `rect` that a
    /// frame `of` tall has where its halves overlap (`Look::band_of`): the
    /// last rows of its top corners and edge drawn once more there.
    fn band(
        &mut self,
        border: &Border,
        rect: [f32; 4],
        of: f32,
        tint: [f32; 4],
        out: &mut DrawList,
    ) {
        let [l, t, w, h] = rect;
        let d = self.dimension(border);
        let band = (2.0 * d - of).min(d);
        if d <= 0.0 || band <= 0.0 || w < 2.0 * d {
            return;
        }
        let (top, k) = (t + (h - band) / 2.0, band / d);
        if let Some(edge) = self.texture(self.source, &border.edge) {
            out.quads.push(Quad {
                uv: [0.0, 1.0 - k, 1.0, 1.0],
                ..Quad::image([l + d, top, w - 2.0 * d, band], edge, tint)
            });
        }
        if let Some(corner) = self.texture(self.source, &border.corner) {
            for (x, uv) in [
                (l, [0.0, 1.0 - k, 1.0, 1.0]),
                (l + w - d, [1.0, 1.0 - k, 0.0, 1.0]),
            ] {
                out.quads.push(Quad {
                    uv,
                    ..Quad::image([x, top, d, band], corner, tint)
                });
            }
        }
    }

    fn frame(
        &mut self,
        border: &Border,
        fill: Option<&str>,
        rect: [f32; 4],
        tint: [f32; 4],
        out: &mut DrawList,
    ) {
        let [l, t, w, h] = rect;
        // A border without edges or corners is its fill alone, whatever
        // its dimension (KOTOR 2's minus arrows: 32 on a 28 button).
        let d = if border.edge.is_empty() && border.corner.is_empty() {
            0.0
        } else {
            self.dimension(border)
        };
        // The corners' height: the border's dimension, but where a frame is
        // too short for its sides' edges to be a corner long (the game's
        // title bar, 34 high with corners of 16), the top and bottom corners
        // meet at its middle, with no edge between them. An edge two pixels
        // long drew dark: a crack across the frame's ends.
        let dv = if d > 0.0 && h - 2.0 * d > 0.0 && h - 2.0 * d < d {
            h / 2.0
        } else {
            d
        };
        let (source, fill, fill_tint) = match fill {
            Some(picture) => (Source::Campaign, picture, [1.0, 1.0, 1.0, tint[3]]),
            None if border.color.is_some() => (self.source, border.fill.as_str(), tint),
            None => (self.source, border.fill.as_str(), [1.0, 1.0, 1.0, tint[3]]),
        };
        if let Some(id) = self.texture(source, fill) {
            let inner = [l + d, t + d, w - 2.0 * d, h - 2.0 * d];
            if inner[2] > 0.0 && inner[3] > 0.0 {
                out.quads.push(Quad {
                    additive: self.textures.additive(id),
                    ..Quad::image(inner, id, fill_tint)
                });
            }
        }
        if d <= 0.0 {
            return;
        }
        if let Some(edge) = self.texture(self.source, &border.edge) {
            let plain = Quad::image([0.0; 4], edge, tint);
            if h - 2.0 * d > 0.0 && dv == d {
                out.quads.push(Quad {
                    rect: [l, t + d, d, h - 2.0 * d],
                    turns: 3,
                    ..plain
                });
                out.quads.push(Quad {
                    rect: [l + w - d, t + d, d, h - 2.0 * d],
                    turns: 1,
                    ..plain
                });
            }
            if w - 2.0 * d > 0.0 {
                out.quads.push(Quad {
                    rect: [l + d, t, w - 2.0 * d, d],
                    ..plain
                });
                out.quads.push(Quad {
                    rect: [l + d, t + h - d, w - 2.0 * d, d],
                    uv: [0.0, 1.0, 1.0, 0.0],
                    ..plain
                });
            }
        }
        if let Some(corner) = self.texture(self.source, &border.corner) {
            let plain = Quad::image([0.0; 4], corner, tint);
            for (x, y, uv) in [
                (l, t, [0.0, 0.0, 1.0, 1.0]),
                (l + w - d, t, [1.0, 0.0, 0.0, 1.0]),
                (l, t + h - dv, [0.0, 1.0, 1.0, 0.0]),
                (l + w - d, t + h - dv, [1.0, 1.0, 0.0, 0.0]),
            ] {
                out.quads.push(Quad {
                    rect: [x, y, d, dv],
                    uv,
                    ..plain
                });
            }
        }
    }

    /// The image `name` as large as fits `area` with its own shape,
    /// centred across it at its top (a pad's buttons over an action slot).
    pub fn badge(&mut self, name: &str, area: [f32; 4], out: &mut DrawList) {
        self.image_in(name, area, true, out);
    }

    /// The image `name`'s width over its height (`None` when there is no
    /// such image): how wide `badge` draws it at a height.
    pub fn badge_aspect(&mut self, name: &str) -> Option<f32> {
        let id = self.texture(Source::Campaign, name)?;
        let (wide, tall) = self.textures.size(id);
        Some(wide as f32 / tall.max(1) as f32)
    }

    /// The image `name` as large as fits `area` with its own shape, at its
    /// top left (a prompt's key before its words). Returns how wide it was
    /// drawn (0 when there is no such image).
    pub fn badge_left(&mut self, name: &str, area: [f32; 4], out: &mut DrawList) -> f32 {
        self.image_in(name, area, false, out)
    }

    fn image_in(&mut self, name: &str, area: [f32; 4], centred: bool, out: &mut DrawList) -> f32 {
        let Some(id) = self.texture(Source::Campaign, name) else {
            return 0.0;
        };
        let [x, y, w, h] = area;
        let (iw, ih) = self.textures.size(id);
        let scale = (w / iw.max(1) as f32).min(h / ih.max(1) as f32);
        let (wide, tall) = (iw as f32 * scale, ih as f32 * scale);
        let left = if centred { x + (w - wide) / 2.0 } else { x };
        out.quads
            .push(Quad::image([left, y, wide, tall], id, [1.0; 4]));
        wide
    }

    /// The pad's `hints` along the bottom of a frame `w` × `h` wide (the
    /// strip reaching `reach` past its sides, as the screens' veil does),
    /// right to left from its right: each hint's buttons as `kind`'s pad
    /// draws them (`icons`), or its mouse's or keyboard's input drawn in
    /// the same look (`Hint::inputs`), then its words in the layout's
    /// buttons' colour (`tint`), as console games show them.
    pub fn hint_bar(
        &mut self,
        (kind, tint): (&str, Option<[f32; 3]>),
        (hints, note): (&[Hint], Option<(&[u8], f32)>),
        (w, h): (f32, f32),
        reach: f32,
        out: &mut DrawList,
    ) {
        if hints.is_empty() && note.is_none() {
            return;
        }
        let top = h - HINT_BAR;
        out.quads.push(Quad::solid(
            [-reach, top, w + 2.0 * reach, HINT_BAR],
            [0.0, 0.0, 0.0, 0.8],
        ));
        let font = self
            .textures
            .font(self.source, HINT_FONT)
            .map(|(_, font)| font);
        let color = rgba(
            tint.map_or(self.palette.base, |tint| self.color(Some(tint))),
            1.0,
        );
        let measure = |words: &[u8]| font.as_ref().map_or(0.0, |font| font.measure(words)).ceil();
        // The buttons' pictures, each with its width.
        let mut pictures = Vec::new();
        for hint in hints {
            let mut those = Vec::new();
            let pads = (hint.buttons.iter()).map(|button| crate::icons::pad_texture(kind, button));
            let inputs = hint.inputs.iter().map(|input| input.to_string());
            for name in pads.chain(inputs).collect::<Vec<_>>() {
                let Some(id) = self.texture(Source::Campaign, &name) else {
                    continue;
                };
                let (iw, ih) = self.textures.size(id);
                those.push((id, HINT_ICON * iw as f32 / ih.max(1) as f32));
            }
            pictures.push(those);
        }
        // Every hint in its own words where they all fit the frame's
        // width, else all at once in their shorter words, a step at a
        // time (`Hint::shorter`), the shortest where nothing fits.
        let levels = hints
            .iter()
            .map(|hint| hint.shorter.len())
            .max()
            .unwrap_or(0);
        let wide_at = |level: usize| {
            hints
                .iter()
                .zip(&pictures)
                .map(|(hint, those)| {
                    measure(hint.words_at(level))
                        + HINT_GAP
                        + those.iter().map(|(_, wide)| wide + 2.0).sum::<f32>()
                        + HINT_SPACE
                })
                .sum::<f32>()
                - HINT_SPACE
        };
        // A note at the left end (`Screen::hint_note`) keeps its room: the
        // hints shorten first.
        let noted = note.map_or(0.0, |(words, _)| measure(words) + HINT_SPACE);
        if let Some((words, alpha)) = note {
            let rect = [HINT_END, top, measure(words) + 1.0, HINT_BAR];
            let faded = [
                color[0],
                color[1],
                color[2],
                color[3] * alpha.clamp(0.0, 1.0),
            ];
            self.text(
                HINT_FONT,
                words,
                rect,
                align::LEFT | align::MIDDLE,
                faded,
                out,
            );
        }
        let level = (0..=levels)
            .find(|level| wide_at(*level) + noted <= w - 2.0 * HINT_END)
            .unwrap_or(levels);
        let mut x = w - HINT_END;
        for (hint, those) in hints.iter().zip(&pictures).rev() {
            let words = hint.words_at(level);
            let width = measure(words);
            // Where even the shortest words leave no room (a narrow window),
            // the hints at the left that would run off the bar, or into the
            // note while it shows, are left out whole, never cut.
            let whole = width + HINT_GAP + those.iter().map(|(_, wide)| wide + 2.0).sum::<f32>();
            if x - whole < HINT_END + noted {
                break;
            }
            x -= width;
            let rect = [x, top, width + 1.0, HINT_BAR];
            self.text(
                HINT_FONT,
                words,
                rect,
                align::LEFT | align::MIDDLE,
                color,
                out,
            );
            x -= HINT_GAP;
            for (id, wide) in those.iter().rev() {
                x -= wide;
                let rect = [x, top + (HINT_BAR - HINT_ICON) / 2.0, *wide, HINT_ICON];
                out.quads.push(Quad::image(rect, *id, [1.0; 4]));
                if let Some(progress) = hint.progress {
                    ring(rect, progress, color, out);
                }
                x -= 2.0;
            }
            x -= HINT_SPACE;
        }
    }

    /// A bar of words over play at `rect` (`bar_tall` tall), in the frame of
    /// KOTOR's own Cancel Combat button (`BTN_CLEARALL`) and in the interface's
    /// colour.
    fn bar(&mut self, rect: [f32; 4], out: &mut DrawList) {
        let [l, t, w, h] = rect;
        let (d, tint) = (h / 2.0, rgba(self.palette.base, 1.0));
        let (Some(edge), Some(corner)) = (
            self.texture(self.source, BAR_EDGE),
            self.texture(self.source, BAR_CORNER),
        ) else {
            out.quads.push(Quad::solid(rect, [0.0, 0.0, 0.0, 0.6]));
            return;
        };
        let (inner, right, low) = (w - 2.0 * d, l + w - d, t + d);
        for (id, at, uv) in [
            (edge, [l + d, t, inner, d], [0.0, 0.0, 1.0, 1.0]),
            (edge, [l + d, low, inner, d], [0.0, 1.0, 1.0, 0.0]),
            (corner, [l, t, d, d], [0.0, 0.0, 1.0, 1.0]),
            (corner, [right, t, d, d], [1.0, 0.0, 0.0, 1.0]),
            (corner, [l, low, d, d], [0.0, 1.0, 1.0, 0.0]),
            (corner, [right, low, d, d], [1.0, 1.0, 0.0, 0.0]),
        ] {
            out.quads.push(Quad {
                uv,
                ..Quad::image(at, id, tint)
            });
        }
    }

    /// A long hold under way in play (`vm::LongHoldView`), centred across
    /// at `centre` in a frame `scale` times the hint bar's size: the
    /// chord's buttons as `kind`'s pad draws them, a ring round the last
    /// (the button held) filled as far as `progress`, as the hint bar's
    /// ring of a hold of Y (`ring`), and the action's `words` after them,
    /// on a bar (`bar`).
    pub fn long_hold(
        &mut self,
        (kind, buttons): (&str, &[String]),
        (words, progress): (&[u8], f32),
        (centre, scale): ([f32; 2], f32),
        out: &mut DrawList,
    ) {
        let Some((_, font)) = self.font_at(HINT_FONT, scale) else {
            return;
        };
        let color = rgba(self.palette.base, 1.0);
        let icon = HINT_ICON * scale;
        let mut pictures = Vec::new();
        for button in buttons {
            let name = crate::icons::pad_texture(kind, button);
            if let Some(id) = self.texture(Source::Campaign, &name) {
                let (iw, ih) = self.textures.size(id);
                pictures.push((id, icon * iw as f32 / ih.max(1) as f32));
            }
        }
        let gap = HINT_GAP * scale;
        let wide = font.measure(words).ceil();
        // Room for the ring round the last picture, on each side.
        let reach = (RING_OUT + RING_WIDTH) * scale + 2.0;
        let shown: f32 = pictures.iter().map(|(_, wide)| wide + gap).sum::<f32>() + reach + wide;
        let tall = bar_tall(icon.max(font.line_height().ceil()) + 2.0 * reach);
        // In from the frame's rounded ends (`bar`).
        let inset = reach + gap + tall * BAR_END;
        let plate = [
            centre[0] - shown / 2.0 - inset,
            centre[1] - tall / 2.0,
            shown + 2.0 * inset,
            tall,
        ];
        self.bar(plate, out);
        let mut x = plate[0] + inset;
        let last = pictures.len().saturating_sub(1);
        for (at, (id, wide)) in pictures.iter().enumerate() {
            let rect = [x, centre[1] - icon / 2.0, *wide, icon];
            out.quads.push(Quad::image(rect, *id, [1.0; 4]));
            if at == last {
                ring(rect, progress, color, out);
                x += reach;
            }
            x += wide + gap;
        }
        let tall_words = font.line_height().ceil();
        self.text_sized(
            (HINT_FONT, scale),
            words,
            [x, centre[1] - tall_words / 2.0, wide + 1.0, tall_words],
            align::LEFT | align::MIDDLE,
            color,
            out,
        );
    }

    /// A watching seat's follow line (`vm::FollowPromptView`), centred on
    /// `centre` on a bar (`bar`): each side's buttons (pictures of the pad's
    /// `kind`) or key, and between them "Following: <name>". A side with
    /// nothing bound is left out. A side just pressed is drawn larger and
    /// lit, its pictures and its words light (`press_light`), easing back (`FollowSide::pressed`),
    /// as a pager's side is.
    pub fn follow_prompt(
        &mut self,
        (kind, view): (&str, &crate::vm::FollowPromptView),
        (centre, scale): ([f32; 2], f32),
        out: &mut DrawList,
    ) {
        enum Piece {
            /// With the picture it shows just pressed (`icons::lit_texture`).
            Picture(
                crate::draw::TextureId,
                Option<crate::draw::TextureId>,
                f32,
                f32,
            ),
            Words(Vec<u8>, f32, f32),
        }
        let Some((_, font)) = self.font_at(HINT_FONT, scale) else {
            return;
        };
        let icon = HINT_ICON * scale;
        let gap = HINT_GAP * scale;
        let apart = FOLLOW_APART * scale;
        let measure = |words: &[u8]| font.measure(words).ceil();
        let side = |painter: &mut Self, at: usize| -> Vec<Piece> {
            let shown = &view.sides[at];
            let pressed = shown.pressed.clamp(0.0, 1.0);
            let mut bound: Vec<Piece> = Vec::new();
            for button in &shown.buttons {
                let name = crate::icons::pad_texture(kind, button);
                if let Some(id) = painter.texture(Source::Campaign, &name) {
                    let (iw, ih) = painter.textures.size(id);
                    let lit = (crate::icons::lit_texture(&name).filter(|_| pressed > 0.0))
                        .and_then(|name| painter.texture(Source::Campaign, &name));
                    bound.push(Piece::Picture(
                        id,
                        lit,
                        icon * iw as f32 / ih.max(1) as f32,
                        pressed,
                    ));
                }
            }
            // A hold says so after its pictures, as the HUD's other prompts do.
            if !bound.is_empty() && shown.held {
                let held = crate::strings::bytes(crate::screens::key_mapping::HELD_WORD);
                let wide = measure(&held);
                bound.push(Piece::Words(held, wide, pressed));
            }
            if bound.is_empty() && !shown.key.is_empty() {
                bound.push(Piece::Words(
                    shown.key.clone(),
                    measure(&shown.key),
                    pressed,
                ));
            }
            bound
        };
        let previous = side(self, 0);
        let next = side(self, 1);
        let mut following = FOLLOWING.to_vec();
        following.extend_from_slice(&view.name);
        let middle = Piece::Words(following.clone(), measure(&following), 0.0);
        let wide = |pieces: &[Piece]| {
            let sum: f32 = (pieces.iter())
                .map(|piece| match piece {
                    Piece::Picture(_, _, wide, _) | Piece::Words(_, wide, _) => *wide,
                })
                .sum();
            sum + gap * pieces.len().saturating_sub(1) as f32
        };
        let groups: Vec<Vec<Piece>> = [previous, vec![middle], next]
            .into_iter()
            .filter(|pieces| !pieces.is_empty())
            .collect();
        let shown: f32 = groups.iter().map(|pieces| wide(pieces)).sum::<f32>()
            + apart * groups.len().saturating_sub(1) as f32;
        let tall = bar_tall(icon.max(font.line_height().ceil()) + 2.0 * gap);
        let inset = 2.0 * gap + tall * BAR_END;
        let plate = [
            centre[0] - shown / 2.0 - inset,
            centre[1] - tall / 2.0,
            shown + 2.0 * inset,
            tall,
        ];
        self.bar(plate, out);
        let base = self.palette.base;
        let light = press_light(base);
        let tall_words = font.line_height().ceil();
        let mut x = plate[0] + inset;
        for pieces in &groups {
            for piece in pieces {
                match piece {
                    Piece::Picture(id, lit, wide, pressed) => {
                        let rect = popped([x, centre[1] - icon / 2.0, *wide, icon], *pressed);
                        out.quads.push(Quad::image(rect, *id, [1.0; 4]));
                        if let Some(lit) = lit {
                            let colour = rgba(light, *pressed);
                            out.quads.push(Quad::image(rect, *lit, colour));
                        }
                        x += wide + gap;
                    }
                    Piece::Words(words, wide, pressed) => {
                        self.text_sized(
                            (HINT_FONT, scale),
                            words,
                            [x, centre[1] - tall_words / 2.0, wide + 1.0, tall_words],
                            align::LEFT | align::MIDDLE,
                            rgba(mix(base, light, *pressed), 1.0),
                            out,
                        );
                        x += wide + gap;
                    }
                }
            }
            x += apart - gap;
        }
    }

    /// A pointer's tip: `words` on a dark box with a rim in the layout's
    /// colour, its lower left corner at `at`.
    pub fn tooltip(&mut self, words: &[u8], at: [f32; 2], out: &mut DrawList) {
        let Some((_, font)) = self.textures.font(self.source, HINT_FONT) else {
            return;
        };
        let (wide, tall) = (font.measure(words).ceil(), font.line_height().ceil());
        let (pad, rim) = (TIP_PAD, 1.0);
        let rect = [
            at[0],
            at[1] - tall - 2.0 * pad,
            wide + 2.0 * pad,
            tall + 2.0 * pad,
        ];
        let [l, t, w, h] = rect;
        let color = rgba(self.palette.base, 1.0);
        out.quads.push(Quad::solid(rect, color));
        out.quads.push(Quad::solid(
            [l + rim, t + rim, w - 2.0 * rim, h - 2.0 * rim],
            [0.0, 0.0, 0.0, 0.85],
        ));
        let inner = [l + pad, t + pad, wide + 1.0, tall];
        self.text(
            HINT_FONT,
            words,
            inner,
            align::LEFT | align::MIDDLE,
            color,
            out,
        );
    }

    /// A tip as `tooltip` draws it, over `at` (its bottom left), its words
    /// wrapped to lines no wider than `widest`, and moved left or down as
    /// far as it must be to stay inside `within` (a layout's extent).
    pub fn tooltip_within(
        &mut self,
        words: &[u8],
        at: [f32; 2],
        widest: f32,
        within: [f32; 4],
        out: &mut DrawList,
    ) {
        let Some((_, font)) = self.textures.font(self.source, HINT_FONT) else {
            return;
        };
        let (pad, rim) = (TIP_PAD, 1.0);
        let [left, top, width, _] = within;
        let lines = wrap(&font, words, widest.min(width - 2.0 * pad).max(1.0));
        let wide = (lines.iter().map(|line| font.measure(line)))
            .fold(0.0, f32::max)
            .ceil();
        let pitch = font.line_height().ceil();
        let tall = pitch * lines.len() as f32;
        let (w, h) = (wide + 2.0 * pad, tall + 2.0 * pad);
        let l = at[0].min(left + width - w).max(left);
        let t = (at[1] - h).max(top);
        let color = rgba(self.palette.base, 1.0);
        out.quads.push(Quad::solid([l, t, w, h], color));
        out.quads.push(Quad::solid(
            [l + rim, t + rim, w - 2.0 * rim, h - 2.0 * rim],
            [0.0, 0.0, 0.0, 0.85],
        ));
        // A pixel wider than the widest line, so the lines break as here.
        let inner = [l + pad, t + pad, wide + 1.0, tall];
        self.text(
            HINT_FONT,
            words,
            inner,
            align::LEFT | align::TOP,
            color,
            out,
        );
    }

    /// What it paints next is `tag`, a control of kjk's own that no
    /// layout holds, of `kind` at `rect`: its mark, when it leaves marks,
    /// takes the words set until `close_own`, which is given what this
    /// returns.
    pub fn own(
        &mut self,
        tag: &str,
        kind: Kind,
        rect: [f32; 4],
        out: &mut DrawList,
    ) -> Option<usize> {
        let outer = self.marking;
        if self.marked {
            self.marking = Some(out.marks.len());
            out.marks.push(Mark {
                tag: tag.to_string(),
                id: -1,
                kind,
                component: None,
                rect,
                focused: false,
                disabled: false,
                strref: None,
                words: Vec::new(),
            });
        }
        outer
    }

    /// The control `own` opened closed.
    pub fn close_own(&mut self, outer: Option<usize>) {
        self.marking = outer;
    }

    pub fn text(
        &mut self,
        font: &str,
        bytes: &[u8],
        rect: [f32; 4],
        alignment: i32,
        color: [f32; 4],
        out: &mut DrawList,
    ) {
        self.text_sized((font, 1.0), bytes, rect, alignment, color, out);
    }

    /// The font `name` at `size` times its own size (`font_at`).
    pub fn font_at(&mut self, name: &str, size: f32) -> Option<(TextureId, Arc<Font>)> {
        font_at(&mut *self.textures, self.source, name, size)
    }

    /// `bytes` in `font` at a size (`font_at`) inside `rect`, wrapped,
    /// aligned and cut at the box (at least one line shows).
    pub fn text_sized(
        &mut self,
        (font, size): (&str, f32),
        bytes: &[u8],
        rect: [f32; 4],
        alignment: i32,
        color: [f32; 4],
        out: &mut DrawList,
    ) {
        if bytes.is_empty() {
            return;
        }
        let font_name = font;
        let Some((id, font)) = self.font_at(font, size) else {
            self.refuse(format!("font {font}"));
            return;
        };
        if let Some(mark) = self.marking.and_then(|at| out.marks.get_mut(at)) {
            mark.words.push(Words {
                bytes: bytes.to_vec(),
                font_name: font_name.to_string(),
                font: font.clone(),
                texture: id,
                rect,
                color,
            });
        }
        let [l, t, w, h] = rect;
        let (tw, th) = self.textures.size(id);
        let (du, dv) = (0.5 / tw.max(1) as f32, 0.5 / th.max(1) as f32);
        let pitch = font.line_height().max(1.0);
        let mut lines = wrap(&font, bytes, w);
        let fit = ((h / pitch).floor() as usize).max(1);
        lines.truncate(fit);
        let n = lines.len() as f32;
        let top = match alignment & align::DOWN {
            align::MIDDLE => t + h / 2.0 - n * pitch / 2.0,
            align::BOTTOM => t + h - n * pitch,
            _ => t,
        };
        let clip = [l, t, w, h.max(pitch)];
        // On whole physical pixels of the display, as KOTOR 2 draws its
        // text at the display's own resolution.
        let grain = self.textures.sizing().pixel;
        let snap = |at: f32| (at / grain).round() * grain;
        for (row, line) in lines.iter().enumerate() {
            let width = font.measure(line);
            let mut x = snap(match alignment & align::ACROSS {
                align::CENTRE => l + (w - width) / 2.0,
                align::RIGHT => l + w - width,
                _ => l,
            });
            let y = snap(top + row as f32 * pitch);
            for &byte in line {
                if let Some(glyph) = font.glyph(byte)
                    && glyph.width > 0.0
                {
                    let [u0, v0, u1, v1] = glyph.uv;
                    out.quads.push(Quad {
                        uv: [u0 + du, v0 + dv, u1 - du, v1 - dv],
                        clip: Some(clip),
                        ..Quad::image([x, y, glyph.width, glyph.height], id, color)
                    });
                }
                x += font.advance(byte);
            }
        }
    }

    /// The words a control shows (`words`), the shorter ones in turn
    /// (`ControlState::shorter`) where they wrap past its box. With shorter
    /// words to offer, a word wider than the box is cut to fit, ending in a
    /// full stop ("Cander."), rather than broken across two lines.
    pub fn shown_words(&mut self, control: &Control, state: &ControlState) -> Vec<u8> {
        let words = self.words(control, state);
        let (Some(text), false) = (&control.text, state.shorter.is_empty()) else {
            return words;
        };
        let size = control.own.text_size.unwrap_or(1.0);
        let Some((_, font)) = self.font_at(&text.font, size) else {
            return words;
        };
        // The box the words are drawn in: inside the control's frame, and
        // between its arrows where it has them.
        let [_, _, width, height] = self.inside_frame(control);
        let width = if state.arrows {
            let [_, _, whole, tall] = rect_of(control);
            width.min(whole - 2.0 * tall * (BUTTON_ARROW_IN + BUTTON_ARROW))
        } else {
            width
        };
        let lines = if state.look.one_line {
            1
        } else {
            ((height / font.line_height().max(1.0)).floor() as usize).max(1)
        };
        let fits = |words: &[u8]| wrap(&font, words, width).len() <= lines;
        std::iter::once(words)
            .chain(state.shorter.iter().cloned())
            .map(|words| cut_words(&font, &words, width))
            .reduce(|chosen, next| if fits(&chosen) { chosen } else { next })
            .unwrap_or(Vec::new())
    }

    /// The state's talk-table entry, its tokens filled in.
    fn told(&self, state: &ControlState) -> Option<Vec<u8>> {
        told(&*self.textures, state)
    }

    /// The words a control shows: the screen's, else its strref's, else
    /// the layout's own.
    pub(crate) fn words(&self, control: &Control, state: &ControlState) -> Vec<u8> {
        if let Some(text) = &state.text {
            return text.clone();
        }
        if let Some(words) = self.told(state) {
            return words;
        }
        let Some(text) = &control.text else {
            return Vec::new();
        };
        text.strref
            .and_then(|strref| self.textures.text(self.source, strref))
            .unwrap_or_else(|| text.text.clone())
    }

    fn text_color(
        &self,
        control: &Control,
        state: &ControlState,
        base: Option<[f32; 3]>,
    ) -> [f32; 4] {
        if state.disabled || state.look.greyed {
            return rgba(self.palette.disabled, 1.0);
        }
        let chosen = state.selected && control.kind != Kind::CheckBox;
        if state.focused || chosen {
            // A control with highlight art or drawn by a component shows its
            // focus steadily, so its words do not pulse, unless the layout
            // says otherwise (`Own::pulse`).
            let steady =
                control.hilight.as_ref().is_some_and(has_textures) || control.component.is_some();
            let pulses = control.own.pulse.unwrap_or(!steady);
            let alpha = if state.focused && pulses {
                self.pulse
            } else {
                1.0
            };
            let color = if state.look.refused {
                self.color(Some(self.textures.tokens().refused))
            } else {
                self.palette.hilight
            };
            return rgba(color, alpha);
        }
        if state.look.refused {
            return rgba(self.color(Some(self.textures.tokens().refused)), 1.0);
        }
        let color = match state.tint {
            Some(tint) => self.tint(tint),
            None => self.color(base),
        };
        let color = if state.hovered {
            mix(color, self.palette.hilight, HOVER_MIX)
        } else {
            color
        };
        rgba(color, 1.0)
    }

    /// A text tint as drawn. A tint that is one of KOTOR 2's interface
    /// colours (the character screen's plain green, `bonus_colour`) is
    /// recoloured with the art, as a layout colour is. Any other tint, such
    /// as a bonus's gold or a penalty's red, is drawn as it is.
    fn tint(&self, tint: [f32; 3]) -> [f32; 3] {
        if self.textures.recoloured(self.source) {
            skin::recolour_palette_with(self.textures.tokens(), tint).unwrap_or(tint)
        } else {
            skin::mod_colour(self.textures.tokens(), tint)
        }
    }

    /// One control as `state` says, without its children.
    pub fn control(&mut self, control: &Control, state: &ControlState, out: &mut DrawList) {
        if state.hidden {
            return;
        }
        let rect = rect_of(control);
        let from = out.quads.len();
        if let Some(backed) = state.look.backed {
            out.quads.extend(backed_quads(rect, backed));
        }
        // Lit and a little larger just after a press (`PRESSED`).
        let pressed = state.value_named(PRESSED).unwrap_or(0.0).clamp(0.0, 1.0);
        // A button's picture (a trigger's) then shows its light one over its own.
        let light = press_light(self.palette.base);
        let lit =
            (state.fill.as_deref().filter(|_| pressed > 0.0)).and_then(crate::icons::lit_texture);
        let outer = self.marking;
        if self.marked {
            self.marking = Some(out.marks.len());
            out.marks.push(Mark {
                tag: control.tag.clone(),
                id: control.id,
                kind: control.kind,
                component: (control.component.as_deref()).map(|placed| placed.name.clone()),
                rect,
                focused: state.focused,
                disabled: state.disabled || state.look.greyed,
                strref: match (&state.text, state.strref, &control.text) {
                    (Some(_), _, _) => None,
                    (None, Some(strref), _) => Some(strref),
                    (None, None, text) => text.as_ref().and_then(|text| text.strref),
                },
                words: Vec::new(),
            });
        }
        let border = if control.kind == Kind::CheckBox {
            match (state.selected, state.focused) {
                (true, true) => textured(&control.hilight_selected).or(textured(&control.selected)),
                (true, false) => textured(&control.selected),
                (false, true) => textured(&control.hilight),
                (false, false) => None,
            }
            .or(control.border.as_ref())
        } else {
            (state.focused || (state.selected && !state.look.chosen_words))
                .then(|| textured(&control.hilight))
                .flatten()
                .or(control.border.as_ref())
        };
        let alpha = if state.look.pulsing {
            self.pulsing
        } else {
            1.0
        };
        let can_hover = !state.disabled
            && !state.look.greyed
            && !state.look.refused
            && !state.focused
            && !state.selected
            && state.hovered;
        // The quads drawn at that alpha start here, when any is.
        let mut pulses = state.look.pulsing.then_some(out.quads.len());
        let marked = !(control.kind == Kind::CheckBox && state.look.unmarked);
        let whole = crate::components::draws_whole(control, state);
        let skin = self.source;
        let own_art = state.look.own_art && self.textures.recoloured(skin);
        if own_art {
            self.source = Source::Campaign;
        }
        if let Some(border) = border.filter(|_| marked && !whole && state.look.backed.is_none()) {
            let mut tint = if own_art {
                [1.0; 3]
            } else if state.disabled || (state.look.greyed && !state.focused) {
                self.palette.disabled
            } else if state.look.refused {
                self.color(Some(self.textures.tokens().refused))
            } else if (state.list.as_ref()).is_some_and(|list| list.boxed && list.focused.is_some())
            {
                self.palette.hilight
            } else {
                state.tint.unwrap_or_else(|| self.color(border.color))
            };
            if can_hover && !state.disabled && !state.look.greyed && !state.look.refused {
                tint = mix(tint, self.palette.hilight, HOVER_MIX);
            }
            tint = mix(tint, light, pressed);
            let mut border = border.clone();
            // A list box's frame leaves its scroll bar outside it while the
            // bar shows.
            let rect = if control.kind == Kind::ListBox && self.bar_shows(control, state) {
                self.list_frame(control, rect)
            } else {
                rect
            };
            let (rect, tint) = match &control.text {
                // KOTOR 2's mark is white art in its row's words' colour.
                // A toggle with no words (the HUD's weapon swap, solo and
                // stealth buttons) is a picture over its whole box.
                Some(text) if control.kind == Kind::CheckBox && worded(text, state) => {
                    border.color.get_or_insert([1.0; 3]);
                    let color = self.text_color(control, state, text.color);
                    pulses = None;
                    (self.check_mark(&border, rect), color)
                }
                _ => (popped(rect, pressed), rgba(tint, alpha)),
            };
            self.frame(&border, state.fill.as_deref(), rect, tint, out);
            if let Some(lit) = lit {
                // In the light's colour, as a border's own fill is.
                border.fill = lit;
                border.color.get_or_insert(light);
                self.frame(&border, None, rect, rgba(light, alpha * pressed), out);
            }
            if state.look.band_of > 0.0 {
                self.band(&border, rect, state.look.band_of, tint, out);
            }
        } else if let Some(fill) = &state.fill {
            let first = out.quads.len();
            let rect = popped(rect, pressed);
            self.image(Source::Campaign, fill, rect, rgba([1.0; 3], alpha), out);
            if let Some(lit) = &lit {
                let colour = rgba(light, alpha * pressed);
                self.image(Source::Campaign, lit, rect, colour, out);
            }
            for quad in &mut out.quads[first..] {
                quad.spin = state.spin;
            }
        }
        if let Some(wash) = state.wash {
            out.quads.push(Quad::solid(rect, wash));
        }
        if state.look.tab && state.selected && !state.focused {
            let [left, top, width, height] = rect;
            let inset = (width * 0.1).min(TAB_BAR_INSET);
            out.quads.push(Quad::solid(
                [
                    left + inset,
                    top + height - 2.0 * TAB_BAR,
                    width - 2.0 * inset,
                    TAB_BAR,
                ],
                rgba(self.palette.hilight, 1.0),
            ));
        }
        if can_hover
            && !whole
            && !matches!(control.kind, Kind::ListBox | Kind::CheckBox)
            && let Some(hilight) = textured(&control.hilight)
        {
            let mut glow = hilight.clone();
            if !glow.edge.is_empty() || !glow.corner.is_empty() {
                glow.fill.clear();
            }
            let color = hilight
                .color
                .map_or(self.palette.hilight, |color| self.color(Some(color)));
            self.border(&glow, rect, rgba(color, HOVER_GLOW_ALPHA * alpha), out);
        }
        self.source = skin;
        if let Some(first) = pulses.take().filter(|first| out.quads.len() > *first) {
            self.pulses.push(first..out.quads.len());
        }
        if let Some(texture) = state
            .scene
            .as_ref()
            .and_then(|view| self.textures.scene(view))
        {
            let uv = match state.scene_size {
                Some(size) => {
                    out.sized.push((texture, size));
                    // The share of the image's width that the control's
                    // shape shows at the control's height, about its middle.
                    let shown = (rect[2] * size[1] / (rect[3] * size[0]).max(1.0)).min(1.0);
                    let left = (1.0 - shown) / 2.0;
                    [left, 0.0, left + shown, 1.0]
                }
                None => [0.0, 0.0, 1.0, 1.0],
            };
            out.quads.push(Quad {
                texture,
                uv,
                ..Quad::solid(rect, [1.0; 4])
            });
            if state.wide {
                out.wide.push(texture);
            }
            if let Some(turn) = state.scene_turn {
                out.turns.push((texture, turn));
            }
        }
        match control.kind {
            Kind::ListBox => self.list(control, state, out),
            Kind::Progress => self.progress(control, state, out),
            Kind::Slider if !whole => self.thumb(control, state, out),
            _ => {}
        }
        let bus = self.bus;
        crate::components::paint_with_bus(control, state, bus, self, out);
        if state.arrows {
            // As a stepped row's: KOTOR 2's arrow colour, lit and greyed as
            // the control.
            let tint = if state.focused || state.hovered || state.look.greyed {
                self.text_color(control, state, None)
            } else {
                rgba(self.interface_colour(), 1.0)
            };
            let arrows = [
                self.textures.tokens().texture("arrow-minus").to_string(),
                self.textures.tokens().texture("arrow-plus").to_string(),
            ];
            for (name, rect) in arrows.iter().zip(button_arrow_rects(control)) {
                self.image(self.source, name, rect, tint, out);
            }
        }
        if control.kind != Kind::ListBox
            && let Some(text) = &control.text
        {
            let words = self.shown_words(control, state);
            let color = self.text_color(control, state, text.color);
            let font = text.font.clone();
            let size = control.own.text_size.unwrap_or(1.0);
            let inner = self.inside_frame(control);
            // Across, the words keep inside the frame. Down, they may run
            // over it (`Look::over_frame`).
            let inner = if state.look.over_frame {
                [inner[0], rect[1], inner[2], rect[3]]
            } else {
                inner
            };
            // A check box's words right of its mark (`Look::after_mark`).
            let inner = if state.look.after_mark && control.kind == Kind::CheckBox {
                let clear = after_mark(rect[3]).min(inner[2]);
                [inner[0] + clear, inner[1], inner[2] - clear, inner[3]]
            } else {
                inner
            };
            if let Some(hint) = control.own.hint.as_ref().filter(|_| state.empty) {
                self.hint(control, (&font, size), hint, inner, out);
            }
            // An edit box's line too long for it, from the letters that fit
            // at its end (`Look::tail`).
            let words = match self.font_at(&font, size) {
                Some((_, drawn)) if state.look.tail => {
                    // Room kept for the blinking caret while it is off, so
                    // that the line stays still as it blinks.
                    let caret = if words.ends_with(b"_") {
                        0.0
                    } else {
                        drawn.measure(b"_")
                    };
                    let cut = (0..words.len())
                        .find(|at| drawn.measure(&words[*at..]) + caret <= inner[2])
                        .unwrap_or(words.len());
                    words[cut..].to_vec()
                }
                _ => words,
            };
            // The caret's room left empty at the line's end while it is off.
            let inner = match self.font_at(&font, size) {
                Some((_, drawn)) if state.look.tail && !words.ends_with(b"_") => {
                    let caret = drawn.measure(b"_").min(inner[2]);
                    [inner[0], inner[1], inner[2] - caret, inner[3]]
                }
                _ => inner,
            };
            self.text_sized((&font, size), &words, inner, text.alignment, color, out);
            if state.look.underlined
                && let Some((_, drawn)) = self.font_at(&font, size)
            {
                let wide = drawn.measure(&words).min(inner[2]).ceil();
                let left = self.line_start(control, wide);
                let [_, t, _, h] = rect;
                out.quads.push(Quad::solid(
                    [left, t + h * UNDERLINE_AT, wide, UNDERLINE_THICK],
                    color,
                ));
            }
        }
        if state.look.dimmed {
            dim(&mut out.quads[from..]);
        }
        if state.look.faded {
            for quad in &mut out.quads[from..] {
                quad.color[3] *= FADED;
            }
        }
        if let Some(opacity) = state.look.opacity {
            for quad in &mut out.quads[from..] {
                quad.color[3] *= opacity;
            }
        }
        self.marking = outer;
    }

    /// An empty edit box's hint (`Own::hint`), in its hint colour or else
    /// the disabled colour, after the room of the caret and a space, so the
    /// caret blinks before the hint and the hint stays still.
    fn hint(
        &mut self,
        control: &Control,
        (font, size): (&str, f32),
        hint: &[u8],
        inner: [f32; 4],
        out: &mut DrawList,
    ) {
        let caret = self
            .font_at(font, size)
            .map_or(0.0, |(_, font)| font.measure(b"_ "));
        let [l, t, w, h] = inner;
        let color = match control.own.hint_color {
            Some(color) => self.color(Some(color)),
            None => self.palette.disabled,
        };
        let alignment = control.text.as_ref().map_or(0, |text| text.alignment);
        let rect = [l + caret, t, (w - caret).max(0.0), h];
        self.text_sized((font, size), hint, rect, alignment, rgba(color, 1.0), out);
    }

    /// Where a check box's mark goes in its row `rect`: at the row's left,
    /// centred down it, half the row tall and three quarters as wide as
    /// tall, the words across the row. KOTOR 2 at 1280 × 1024 draws
    /// `uibit_checkbxon` (a 32 × 18 pill on 32 × 32) 24 × 19 pixels in a
    /// 64-pixel row, nearly round; stretched over the row it is a wide
    /// ring. A mark with edges keeps the row.
    fn check_mark(&self, border: &Border, rect: [f32; 4]) -> [f32; 4] {
        let [l, t, w, h] = rect;
        if border.dimension > 0 && !border.edge.is_empty() {
            return rect;
        }
        let tall = h / 2.0;
        [l, t + (h - tall) / 2.0, (tall * 0.75).min(w), tall]
    }

    /// A slider's thumb, as thick as the slider, along it by its value: a
    /// wide slider's runs left to right, a tall one's (the character page's
    /// alignment) bottom to top, its image kept to its own shape.
    fn thumb(&mut self, control: &Control, state: &ControlState, out: &mut DrawList) {
        let Some(name) = control.thumb.as_ref().map(|thumb| thumb.image.clone()) else {
            return;
        };
        let Some(id) = self.texture(self.source, &name) else {
            return;
        };
        let [l, t, w, h] = rect_of(control);
        let (tw, th) = self.textures.size(id);
        let (tw, th) = (tw.max(1) as f32, th.max(1) as f32);
        let value = state.value.unwrap_or(0.0).clamp(0.0, 1.0);
        let rect = if h > w {
            let height = (w * th / tw).min(h);
            [l, t + (h - height) * (1.0 - value), w, height]
        } else {
            let width = (h * tw / th).min(w);
            [l + (w - width) * value, t, width, h]
        };
        out.quads.push(Quad::image(rect, id, [1.0; 4]));
    }

    fn progress(&mut self, control: &Control, state: &ControlState, out: &mut DrawList) {
        let share = state
            .value
            .or(control
                .value
                .map(|(current, maximum)| current as f32 / maximum.max(1) as f32))
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        if share <= 0.0 {
            return;
        }
        let [l, t, w, h] = rect_of(control);
        let rect = if control.start_from_left == Some(false) {
            [l, t + h * (1.0 - share), w, h * share]
        } else {
            [l, t, w * share, h]
        };
        if let Some(bar) = control.progress.as_ref() {
            let fill = state.bar.0.clone().unwrap_or_else(|| bar.fill.clone());
            let color = state.bar.1.unwrap_or_else(|| self.color(bar.color));
            match state.tint {
                // Its art is coloured already: a tint over it only darkens it.
                Some(tint) => out.quads.push(Quad::solid(rect, rgba(tint, 1.0))),
                None => self.image(self.source, &fill, rect, rgba(color, 1.0), out),
            }
        } else if let Some(color) = state.tint.or(state.bar.1).or(control.color) {
            out.quads.push(Quad::solid(rect, rgba(color, 1.0)));
        }
    }

    fn list(&mut self, list: &Control, state: &ControlState, out: &mut DrawList) {
        let told = state
            .list
            .is_none()
            .then(|| words_view(&*self.textures, state))
            .flatten();
        let (Some(proto), Some(view)) =
            (list.proto.as_deref(), state.list.as_ref().or(told.as_ref()))
        else {
            return;
        };
        let read = view
            .reads()
            .then(|| read_proto(&mut *self.textures, self.source, list, proto, view));
        let (proto, room) = match &read {
            Some((proto, room)) => (proto, *room),
            None => (
                proto,
                list.extent.top + list.extent.height - proto.extent.top,
            ),
        };
        let height = proto_height(proto, Some(view));
        let [left, top, width, tall] = rect_of(list);
        let mut clip = [left, top, width, tall - view.foot as f32];
        if view.whole_lines
            && view.reads()
            && let Some(font) = proto.text.as_ref().map(|words| words.font.clone())
            && let Some((_, font)) = font_at(
                &mut *self.textures,
                self.source,
                &font,
                proto.own.text_size.unwrap_or(1.0),
            )
        {
            let line = font.line_height();
            let rect = rect_of(proto);
            let inside = (proto.border.as_ref()).map_or(rect, |border| {
                inner(rect, dimension(&*self.textures, border))
            });
            let first_line = inside[1] - view.offset as f32;
            let lines = ((top + clip[3] - first_line) / line + 0.01).floor();
            // Where the first line left out starts, on the whole physical
            // pixel its letters are drawn on (`words`), so none of them
            // shows above the cut.
            let grain = self.textures.sizing().pixel;
            let cut = ((first_line + lines * line) / grain).round() * grain;
            clip[3] = (cut - top).clamp(0.0, clip[3]);
        }
        let mut top = -view.offset;
        let mut first = view.first;
        let mut each = |row: &Row| {
            if view.fit {
                row_tall(&mut *self.textures, self.source, proto, row)
            } else {
                height
            }
        };
        if view.follow {
            let mut used = 0;
            first = view.rows.len();
            while first > 0 {
                let step = each(&view.rows[first - 1]) + list.padding;
                if used + step > room {
                    break;
                }
                used += step;
                first -= 1;
            }
        }
        let shown = match (view.fit, view.roll) {
            // Rising rows are cut where they leave the list.
            (true, Some(_)) => view.rows.len(),
            // Read words, scrolled by lines (`offset` into the first): from
            // the first, every row that starts inside the list, cut at its
            // foot.
            (true, None) if !view.pick => {
                let mut above = -view.offset;
                let starting = view.rows[first.min(view.rows.len())..]
                    .iter()
                    .take_while(|row| {
                        let starts = above < room;
                        above += each(row) + list.padding;
                        starts
                    })
                    .count();
                starting.max(1)
            }
            // From the first, the rows whole in the list (at least that one).
            (true, None) => {
                let mut used = 0;
                let whole = view.rows[first.min(view.rows.len())..]
                    .iter()
                    .take_while(|row| {
                        used += each(row) + list.padding;
                        used - list.padding <= room
                    })
                    .count();
                whole.max(1)
            }
            (false, _) => rows_that_fit(list, Some(view)),
        };
        for index in (first..view.rows.len()).take(shown) {
            let row = &view.rows[index];
            // A mod's name in the wording there is room for.
            let named =
                (!view.boxed).then(|| fitted_row(&mut *self.textures, self.source, proto, row));
            let row = named.as_deref().unwrap_or(row);
            let mut placed = proto.clone();
            placed.extent.top += top;
            placed.extent.height = if view.fit {
                row_tall(&mut *self.textures, self.source, proto, row)
            } else {
                height
            };
            if view.boxed {
                placed.hilight = None;
                placed.selected = None;
                placed.hilight_selected = None;
            }
            top += placed.extent.height + list.padding;
            let is_focused = view.focused == Some(index);
            let is_selected = proto.kind != Kind::CheckBox && view.selected == Some(index);
            let is_hovered = row.cells.is_empty()
                && !is_focused
                && !is_selected
                && view.hover.is_some_and(|(hovered, _)| hovered == index);
            let row_state = ControlState {
                focused: !row.section && is_focused,
                disabled: state.disabled,
                selected: if row.section {
                    false
                } else if proto.kind == Kind::CheckBox {
                    row.checked
                } else {
                    row.checked || is_selected
                },
                hovered: !row.section && is_hovered,
                look: Look {
                    greyed: row.look.greyed || row.section,
                    unmarked: row.look.unmarked || row.section,
                    dimmed: false,
                    ..row.look
                },
                text: row.told.is_none().then(|| row.text.clone()),
                shorter: row.shorter.clone(),
                tint: row.tint,
                strref: row.told,
                skin_strref: row.told.is_some(),
                ..ControlState::default()
            };
            let start = out.quads.len();
            if row.cells.is_empty() {
                self.row(&placed, row, &row_state, out);
                if row.arrows && !row.section {
                    // KOTOR 2's own arrow colour, lit and greyed as the row.
                    let tint = if row_state.focused || row.look.greyed {
                        self.text_color(&placed, &row_state, None)
                    } else {
                        rgba(self.interface_colour(), 1.0)
                    };
                    let arrows = [
                        self.textures.tokens().texture("arrow-minus").to_string(),
                        self.textures.tokens().texture("arrow-plus").to_string(),
                    ];
                    for (name, rect) in arrows.iter().zip(arrow_rects(&placed)) {
                        self.image(self.source, name, rect, tint, out);
                    }
                }
            } else {
                let chosen = (view.selected == Some(index)).then_some(view.cell);
                let hover = view
                    .hover
                    .filter(|(at, _)| *at == index)
                    .map(|(_, cell)| cell);
                self.flow(&placed, &row.cells, (chosen, hover), out);
            }
            for quad in &mut out.quads[start..] {
                quad.clip = Some(quad.clip.map_or(clip, |inner| intersect(inner, clip)));
                // A dimmed row is only faded. The grey of `dim` is for
                // disabled icons alone.
                if row.look.dimmed {
                    quad.color[3] *= DIMMED;
                }
            }
        }
        if view.roll.is_none()
            && let Some(bar) = list.scrollbar.as_deref()
        {
            if view.reads() {
                // Read words: the bar measures them in layout pixels.
                let heights: Vec<i32> = view
                    .rows
                    .iter()
                    .map(|row| {
                        row_tall(&mut *self.textures, self.source, proto, row) + list.padding
                    })
                    .collect();
                let total = (heights.iter().sum::<i32>() - list.padding).max(0);
                let above: i32 = heights.iter().take(first).sum::<i32>() + view.offset;
                let last = (total - room).max(0);
                // Words to read in a menu show their bar at all times, as
                // KOTOR 2's descriptions do. Elsewhere, such as in a popup,
                // they show it only while they do not fit, and so do words
                // that take the bar's room while they fit (`bar_room`).
                let always = self.menu && view.bar_room == 0;
                self.scrollbar(
                    bar,
                    (
                        total as usize,
                        room.max(0) as usize,
                        above.clamp(0, last) as usize,
                    ),
                    always,
                    out,
                );
            } else {
                // Rows to pick show their bar at all times, or only while
                // they scroll (`ListView::bar_while_scrolls`).
                let always = !view.bar_while_scrolls;
                self.scrollbar(bar, (view.rows.len(), shown, view.first), always, out);
            }
        }
    }

    /// A list's row: a KOTOR 1 item row (`ProtoItem`) its frame and icon
    /// at its left; a KOTOR 2 row with an icon the icon in a square of the
    /// row's own border, beside it; any other the prototype.
    fn row(&mut self, proto: &Control, row: &Row, state: &ControlState, out: &mut DrawList) {
        // A row set to the left takes its words there, a little in, whatever
        // its list's alignment.
        let mut leftward;
        let proto = if row.left {
            leftward = self::leftward(proto);
            if let Some(text) = leftward.text.as_mut() {
                text.alignment = (text.alignment & align::DOWN) | align::LEFT;
            }
            &leftward
        } else {
            proto
        };
        if row.buttons.is_empty() {
            self.row_body(proto, row, state, out);
        } else {
            // A heading's underline has room under its pictures (`row_tall`).
            let mut within = proto.clone();
            if row.section && row.underline {
                let gap = heading_gap(&mut *self.textures, self.source, proto);
                within.extent.top += gap;
                within.extent.height -= 2 * gap;
            }
            self.row_with_buttons(&within, row, state, out);
        }
        if let Some(mark) = &row.mark {
            self.mark(proto, mark, state, out);
        }
        if row.underline
            && let Some(font) = proto.text.as_ref().map(|text| text.font.clone())
            && let Some((_, font)) = self.font_at(&font, proto.own.text_size.unwrap_or(1.0))
        {
            // No wider than the row. A row a line tall has it at
            // `UNDERLINE_AT` of its height. Words that wrap fill their row
            // (a fitted list's, `row_height`) to its foot, so it lies under
            // the row there, clear of their last line; a heading's at the
            // row's foot, `UNDERLINE_GAP` of a line under them (`row_tall`).
            let [_, t, _, h] = rect_of(proto);
            let [_, _, room, _] = self.inside_frame(proto);
            let measured = if row.buttons.is_empty() {
                font.measure(&row.text)
            } else {
                let mut within = proto.clone();
                if row.section {
                    let gap = heading_gap(&mut *self.textures, self.source, proto);
                    within.extent.height -= 2 * gap;
                }
                row_wide(
                    &mut *self.textures,
                    self.source,
                    &within,
                    &row.text,
                    &row.buttons,
                )
                .unwrap_or(0.0)
            };
            let wide = measured.min(room).ceil();
            let wrapped = measured > room && h >= 2.0 * font.line_height();
            let at = if row.section && (wrapped || !row.buttons.is_empty()) {
                // The row is taller by the gap above and below its words
                // (`row_tall`): its foot is the gap under them.
                t + h
            } else if wrapped {
                t + h + 1.0
            } else {
                t + h * UNDERLINE_AT
            };
            let left = self.line_start(proto, wide);
            let color = self.text_color(
                proto,
                state,
                proto.text.as_ref().and_then(|text| text.color),
            );
            out.quads
                .push(Quad::solid([left, at, wide, UNDERLINE_THICK], color));
        }
        if row.rule {
            let [l, t, w, h] = rect_of(proto);
            out.quads.push(Quad::solid(
                [l, t + h * RULE_AT, w, UNDERLINE_THICK],
                rgba(self.interface_colour(), 1.0),
            ));
        }
        // How far in from the row's right end the badge reaches, or its
        // boxes (`Row::boxes`).
        let mut badged = self.boxes(proto, row, state, out);
        // Boxes of buttons stand for the row's own badge and value, which
        // name its first (`Row::boxes`).
        let boxed = row.commas || row.boxes.iter().any(|shown| shown.badge.is_some());
        if !boxed
            && let Some(badge) = &row.badge
            && let Some(id) = self.texture(Source::Campaign, badge)
        {
            let [l, t, w, h] = rect_of(proto);
            let (width, height) = self.textures.size(id);
            let tall = h * BADGE;
            let wide = tall * width as f32 / height.max(1) as f32;
            let rect = [l + w - wide - ROW_END, t + (h - tall) / 2.0, wide, tall];
            let rect = popped(rect, row.badge_lit);
            out.quads.push(Quad::image(rect, id, [1.0; 4]));
            if row.badge_lit > 0.0
                && let Some(lit) = crate::icons::lit_texture(badge)
            {
                let light = rgba(press_light(self.palette.base), row.badge_lit);
                self.image(Source::Campaign, &lit, rect, light, out);
            }
            badged = wide + ROW_END;
        }
        if !boxed && let Some(value) = &row.value {
            // The row's own words and colours, at its other end, unframed.
            // With a badge too, the words end just left of the badge.
            let mut right = proto.clone();
            right.border = None;
            right.hilight = None;
            right.selected = None;
            right.hilight_selected = None;
            right.extent.width -= (ROW_END + badged) as i32;
            if let Some(text) = right.text.as_mut() {
                text.alignment = (text.alignment & align::DOWN) | align::RIGHT;
            }
            let words = ControlState {
                text: Some(value.clone()),
                tint: row.value_tint.or(state.tint),
                ..state.clone()
            };
            self.control(&right, &words, out);
        }
        if !row.aside.is_empty() || row.beside.is_some() {
            self.aside(proto, row, state, badged, out);
        }
    }

    /// A row's buttons (`Row::boxes`) at its right end, as `box_places`
    /// places them, in words joined with commas (`comma_words`), and how
    /// far in from that end they reach.
    fn boxes(
        &mut self,
        proto: &Control,
        row: &Row,
        state: &ControlState,
        out: &mut DrawList,
    ) -> f32 {
        let (places, reach) = box_places(&mut *self.textures, self.source, proto, row);
        self.comma_words(proto, row, state, &places, out);
        reach
    }

    /// A row's buttons joined with commas (`Row::boxes`), at the places
    /// `box_places` gives them: each its picture (`BindBox::badge`), with
    /// any words before it ("(hold)"), or its words alone ("+ Add", "+2").
    /// The one the cursor is on, while its row is the one chosen, is
    /// underlined, thick, in its colour or the accent's, and its words in
    /// the focus colour. A button with a colour of its own (a gun's, or an
    /// edit's gold) has its picture tinted in it, and no line: the
    /// underline marks the focus alone. One from Any weapon is faded, as
    /// boxes have them.
    fn comma_words(
        &mut self,
        proto: &Control,
        row: &Row,
        state: &ControlState,
        places: &BoxPlaces,
        out: &mut DrawList,
    ) {
        let lit = state.focused || state.selected;
        let more = BindBox {
            words: Some(format!("+{}", row.boxes.len().saturating_sub(1)).into_bytes()),
            ..BindBox::default()
        };
        let words_at = |left: f32, wide: f32| {
            let mut placed = proto.clone();
            placed.border = None;
            placed.hilight = None;
            placed.selected = None;
            placed.hilight_selected = None;
            placed.extent.left = left.floor() as i32;
            placed.extent.width = wide.ceil() as i32 + 2;
            if let Some(text) = placed.text.as_mut() {
                text.alignment = (text.alignment & align::DOWN) | align::LEFT;
            }
            placed
        };
        for (place, (at, rect)) in places.iter().enumerate() {
            let shown = at.and_then(|at| row.boxes.get(at)).unwrap_or(&more);
            let start = out.quads.len();
            let chosen = shown.chosen && lit;
            let [x, y, w, h] = *rect;
            let pictured = (shown.badge.as_deref())
                .and_then(|badge| self.texture(Source::Campaign, badge))
                .map(|id| {
                    let (iw, ih) = self.textures.size(id);
                    let tall = h * BOX_BADGE;
                    (id, tall * iw as f32 / ih.max(1) as f32, tall)
                });
            // Its words before its picture ("(hold) [B]"), so that the pictures of
            // a list stand in one column (`column_hang`).
            let mut bottom = y + h;
            let mut across = w;
            if let Some((id, wide, tall)) = pictured {
                let left = x + w - wide;
                across = w - wide - INLINE_GAP;
                let top = y + (h - tall) / 2.0;
                // Tinted as its words are (a gun's, an edit's gold), as the
                // underline marks the focus alone.
                let colour = shown.tint.map_or([1.0; 4], |tint| rgba(tint, 1.0));
                out.quads
                    .push(Quad::image([left, top, wide, tall], id, colour));
                bottom = top + tall;
            }
            if let Some(words) = &shown.words {
                let words = ControlState {
                    text: Some(words.clone()),
                    tint: comma_tint(shown, chosen, state.tint, self.palette),
                    focused: false,
                    selected: false,
                    ..state.clone()
                };
                self.control(&words_at(x, across), &words, out);
            }
            // Only the button the cursor is on is underlined.
            if chosen {
                let (colour, thick) = (shown.tint.unwrap_or_else(accent), COMMA_LINE_CHOSEN);
                out.quads.push(Quad::solid(
                    [x, bottom + COMMA_LINE_GAP, w, thick],
                    rgba(colour, 1.0),
                ));
            }
            if shown.faded {
                for quad in &mut out.quads[start..] {
                    quad.color[3] *= DIMMED;
                }
            }
            // A comma after it where another button follows.
            let next = places
                .get(place + 1)
                .map(|(at, _)| at.and_then(|at| row.boxes.get(at)));
            if let Some(Some(next)) = next
                && !next.adds
                && at.is_some()
            {
                let comma = ControlState {
                    text: Some(b",".to_vec()),
                    tint: state.tint,
                    focused: false,
                    selected: false,
                    ..state.clone()
                };
                let start = out.quads.len();
                self.control(&words_at(x + w, w), &comma, out);
                if shown.faded {
                    for quad in &mut out.quads[start..] {
                        quad.color[3] *= DIMMED;
                    }
                }
            }
        }
    }

    /// A row's words beside what it shows at its right end (`Row::aside`):
    /// the longest of them that fits between its own words and that, right
    /// against that, or none. In what room is left, the words right after its
    /// own (`Row::beside`).
    fn aside(
        &mut self,
        proto: &Control,
        row: &Row,
        state: &ControlState,
        badged: f32,
        out: &mut DrawList,
    ) {
        let Some(font) = proto.text.as_ref().map(|text| text.font.clone()) else {
            return;
        };
        let Some((_, font)) = self.font_at(&font, proto.own.text_size.unwrap_or(1.0)) else {
            return;
        };
        let [l, _, w, h] = rect_of(proto);
        let [inside, _, _, _] = self.inside_frame(proto);
        let boxed = row.commas || row.boxes.iter().any(|shown| shown.badge.is_some());
        let value = (row.value.as_ref())
            .filter(|_| !boxed)
            .map_or(0.0, |value| font.measure(value));
        // With nothing at the row's right end (an action with a button for guns
        // alone, "(Guns: LT)"), its last picture or word ends where the other
        // rows' do, and its closing bracket hangs past that.
        let shows = badged > 0.0 || value > 0.0;
        let closed = row.aside.iter().all(|words| words.ends_with(b")"));
        let end = l + w - ROW_END - badged - value
            + if shows {
                -ASIDE_GAP
            } else if closed {
                // In line with the other rows' buttons (`column_hang`), where a
                // picture is last.
                let pictured =
                    (row.aside.iter()).all(|words| words.ends_with(&[BUTTON_MARK, b')']));
                let hang = (row.aside_buttons.last())
                    .filter(|_| pictured)
                    .map_or(0.0, |name| {
                        let tall = h * BOX_TALL * BOX_BADGE;
                        column_hang(&mut *self.textures, Source::Campaign, name, tall)
                    });
                font.measure(b")") + gap_after(b")") + hang
            } else {
                0.0
            };
        let start = if row.text.is_empty() {
            inside
        } else {
            // With their pictures (the picker's heading), or the words beside
            // them would run into them.
            let words = row_wide(
                &mut *self.textures,
                self.source,
                proto,
                &row.text,
                &row.buttons,
            );
            inside + words.unwrap_or_else(|| font.measure(&row.text)) + ASIDE_GAP
        };
        // A change not yet saved is gold, words and pictures, and never
        // underlined: an underline marks the focus alone.
        let (tint, pictures) = if row.aside_marked {
            (Some(accent()), accent())
        } else {
            (row.aside_tint.or(state.tint), [1.0; 3])
        };
        let shown = ControlState {
            tint,
            ..state.clone()
        };
        let pictures = rgba(pictures, if row.look.faded { FADED } else { 1.0 });
        let words = (row.aside.as_slice(), row.aside_buttons.as_slice());
        let left = self.words_in(
            (proto, &shown, &font),
            words,
            ([start, end], false),
            pictures,
            out,
        );
        if let Some(beside) = &row.beside {
            let end = left.map_or(end, |left| left - ASIDE_GAP);
            let shown = ControlState {
                tint: beside.tint.or(state.tint),
                ..state.clone()
            };
            let words = (std::slice::from_ref(&beside.words), &beside.buttons[..]);
            self.words_in(
                (proto, &shown, &font),
                words,
                ([start, end], true),
                [1.0; 4],
                out,
            );
        }
    }

    /// The first of `forms` that fits from `start` to `end`, at the left of that
    /// room or at its right, a picture of `buttons` at each `BUTTON_MARK`; and
    /// where it starts, or None where none fits.
    fn words_in(
        &mut self,
        (proto, state, font): (&Control, &ControlState, &Font),
        (forms, buttons): (&[Vec<u8>], &[String]),
        ([start, end], left): ([f32; 2], bool),
        picture_colour: [f32; 4],
        out: &mut DrawList,
    ) -> Option<f32> {
        let [_, t, _, h] = rect_of(proto);
        // Its pictures, each as wide as it is drawn
        // as tall as the pictures of the row's own buttons (`BOX_TALL`,
        // `BOX_BADGE`), with a gap before it and one after it unless a
        // closing bracket follows (`gap_after`).
        let tall = h * BOX_TALL * BOX_BADGE;
        let pictures: Vec<(TextureId, f32)> = (buttons.iter())
            .filter_map(|name| {
                let id = self.texture(Source::Campaign, name)?;
                let (iw, ih) = self.textures.size(id);
                Some((id, tall * iw as f32 / ih.max(1) as f32))
            })
            .collect();
        // Each part with the part before it (empty for the first).
        fn parts(words: &[u8]) -> Vec<(usize, &[u8], &[u8])> {
            let parts: Vec<&[u8]> = words.split(|byte| *byte == BUTTON_MARK).collect();
            (0..parts.len())
                .map(|at| {
                    (
                        at,
                        at.checked_sub(1).map_or(&b""[..], |was| parts[was]),
                        parts[at],
                    )
                })
                .collect()
        }
        let measure = |words: &[u8]| {
            (parts(words).into_iter())
                .map(|(at, before, part)| {
                    let picture = at
                        .checked_sub(1)
                        .and_then(|at| pictures.get(at))
                        .map_or(0.0, |(_, wide)| wide + gap_before(before) + gap_after(part));
                    picture + font.measure(part)
                })
                .sum::<f32>()
        };
        let words = aside_fits(forms, end - start, measure)?;
        let wide = measure(words);
        let from = if left { start } else { end - wide };
        let mut x = from;
        for (at, before, part) in parts(words) {
            if let Some((id, across)) = at.checked_sub(1).and_then(|at| pictures.get(at)) {
                x += gap_before(before);
                out.quads.push(Quad::image(
                    [x, t + (h - tall) / 2.0, *across, tall],
                    *id,
                    picture_colour,
                ));
                x += across + gap_after(part);
            }
            if part.is_empty() {
                continue;
            }
            let part_wide = font.measure(part);
            let mut placed = proto.clone();
            placed.border = None;
            // As steady as the row's own words on its focused bar.
            placed.own.pulse = Some(proto.own.pulse.unwrap_or(false));
            placed.hilight = None;
            placed.selected = None;
            placed.hilight_selected = None;
            let (lead_wide, drawn) = part_drawn(part, &|words| font.measure(words));
            placed.extent.left = (x + lead_wide).floor() as i32;
            placed.extent.width = (part_wide - lead_wide).ceil() as i32 + 2;
            if let Some(text) = placed.text.as_mut() {
                text.alignment = (text.alignment & align::DOWN) | align::LEFT;
            }
            let shown = ControlState {
                text: Some(drawn.to_vec()),
                ..state.clone()
            };
            self.control(&placed, &shown, out);
            x += part_wide;
        }
        Some(from)
    }

    /// Where a line `wide` across starts in `proto`'s words, as they are
    /// aligned across it: at its left, centred or at its right.
    fn line_start(&self, proto: &Control, wide: f32) -> f32 {
        let [left, _, room, _] = self.inside_frame(proto);
        let across = proto
            .text
            .as_ref()
            .map_or(align::LEFT, |text| text.alignment & align::ACROSS);
        if across & align::CENTRE != 0 {
            left + (room - wide) / 2.0
        } else if across & align::RIGHT != 0 {
            left + room - wide
        } else {
            left
        }
    }

    /// A row whose words hold images (`Row::buttons`): its words drawn with
    /// spaces as wide as each image at its `BUTTON_MARK`, and the images in
    /// those spaces. The words are taken to be on one line.
    fn row_with_buttons(
        &mut self,
        proto: &Control,
        row: &Row,
        state: &ControlState,
        out: &mut DrawList,
    ) {
        let [_, t, _, h] = rect_of(proto);
        let tall = h * INLINE_TALL;
        let font = proto.text.as_ref().map(|text| text.font.clone());
        let size = proto.own.text_size.unwrap_or(1.0);
        let measured = font.and_then(|font| self.font_at(&font, size));
        let left = self.inside_frame(proto)[0];
        let mut words = Vec::new();
        let mut placed = Vec::new();
        let mut buttons = row.buttons.iter();
        for (index, part) in row.text.split(|byte| *byte == BUTTON_MARK).enumerate() {
            if index > 0
                && let Some(name) = buttons.next()
                && let Some(id) = self.texture(Source::Campaign, name)
                && let Some((_, font)) = measured.as_ref()
            {
                // The image's own room spaces it from the words, in place of
                // a space each side of it in the words.
                if words.last() == Some(&b' ') {
                    words.pop();
                }
                let (iw, ih) = self.textures.size(id);
                let wide = tall * iw as f32 / ih.max(1) as f32;
                let mut x = left + font.measure(&words) + gap_before(&words);
                let space = font.measure(b" ").max(1.0);
                let room = inline_room(wide, space, (&words, part));
                words.extend(std::iter::repeat_n(b' ', room));
                // Closed up to a bracket or stop after it (`gap_after`):
                // at the end of its room, what the spaces leave over before
                // it instead.
                if gap_after(part) == 0.0 {
                    x = left + font.measure(&words) - wide;
                }
                placed.push(([x, t + (h - tall) / 2.0, wide, tall], id));
            }
            let part = match part.first() {
                Some(b' ') if index > 0 => &part[1..],
                _ => part,
            };
            words.extend_from_slice(part);
        }
        // Centred or right-aligned words start further in, and so do their
        // images.
        if let Some((_, font)) = measured.as_ref() {
            let offset = self.line_start(proto, font.measure(&words)) - left;
            for (rect, _) in &mut placed {
                rect[0] += offset;
            }
        }
        // Words drawn leave out the spaces they start with, so words that
        // start with an image start that much further in instead.
        let leading = words.iter().take_while(|byte| **byte == b' ').count();
        let mut shifted = proto.clone();
        if leading > 0
            && let Some((_, font)) = measured.as_ref()
        {
            let room = font.measure(&words[..leading]).round() as i32;
            shifted.extent.left += room;
            shifted.extent.width -= room;
            words.drain(..leading);
        }
        let spaced = ControlState {
            text: Some(words),
            ..state.clone()
        };
        self.row_body(&shifted, row, &spaced, out);
        for (rect, id) in placed {
            out.quads.push(Quad::image(rect, id, [1.0; 4]));
        }
    }

    /// A row's mark (`Row::mark`) inside its left end, over the row drawn
    /// whole. The mark is in the interface's colour, as KOTOR 2's own row
    /// arrows are. While the row is lit, greyed or refused, the mark is in
    /// the colour of the row's words instead.
    fn mark(&mut self, proto: &Control, mark: &str, state: &ControlState, out: &mut DrawList) {
        let [l, t, _, h] = rect_of(proto);
        let side = h * MARK;
        let lit = state.focused || state.selected;
        let tint = if lit || state.disabled || state.look.greyed || state.look.refused {
            self.text_color(proto, state, None)
        } else {
            rgba(self.interface_colour(), 1.0)
        };
        let rect = [l + (h - side) / 2.0, t + (h - side) / 2.0, side, side];
        self.image(self.source, mark, rect, tint, out);
    }

    fn row_body(&mut self, proto: &Control, row: &Row, state: &ControlState, out: &mut DrawList) {
        let item = proto.kind == Kind::ProtoItem;
        if !item && row.icon.is_none() && row.frame.is_none() {
            self.control(proto, state, out);
            return;
        }
        let [l, t, w, h] = rect_of(proto);
        let mut gap = 0;
        // An icon stands in KOTOR 2's own frame where the art has it, else
        // in a square drawn as the row's border. A stack's frame has a box
        // for its count.
        let stack = row.count.filter(|count| *count > 1);
        let frame_art = match stack {
            None => ITEM_FRAME,
            Some(count) if count < 100 => ITEM_FRAME_COUNT,
            Some(_) => ITEM_FRAME_WIDE,
        };
        let shaped =
            !item && row.icon.is_some() && self.textures.texture(self.source, frame_art).is_some();
        if !item {
            if !shaped {
                let mut square = proto.clone();
                square.extent.width = h as i32;
                let blank = ControlState {
                    text: Some(Vec::new()),
                    ..state.clone()
                };
                self.control(&square, &blank, out);
            }
            gap = ROW_GAP;
        }
        let lit = proto.hilight.as_ref().filter(|border| has_textures(border));
        let tint = if state.look.refused {
            self.color(Some(self.textures.tokens().refused))
        } else if state.focused || state.selected {
            lit.or(proto.border.as_ref())
                .map_or(self.palette.hilight, |border| self.color(border.color))
        } else {
            let base = self.color(proto.border.as_ref().and_then(|border| border.color));
            if state.hovered && !state.disabled && !state.look.greyed {
                mix(base, self.palette.hilight, HOVER_MIX)
            } else {
                base
            }
        };
        if shaped {
            self.image(self.source, frame_art, [l, t, h, h], rgba(tint, 1.0), out);
        }
        if let Some(frame) = &row.frame {
            self.image(Source::Campaign, frame, [l, t, h, h], rgba(tint, 1.0), out);
        }
        if let Some(icon) = &row.icon {
            self.image(Source::Campaign, icon, [l, t, h, h], [1.0; 4], out);
        }
        if let Some(count) = stack {
            let digits = count.to_string().into_bytes();
            let (narrow, wide, tall) = COUNT_BOX;
            let (width, alignment) = if digits.len() < 3 {
                (narrow, 34)
            } else {
                (wide, 36)
            };
            // In KOTOR 2's frame, centred in the frame's own count box.
            let (place, alignment) = if shaped {
                let ((two, three), top, right, bottom) = ITEM_FRAME_BOX;
                let left = if digits.len() < 3 { two } else { three };
                let at = |pixel: f32| pixel / 64.0 * h;
                (
                    [
                        l + at(left),
                        t + at(top),
                        at(right - left),
                        at(bottom - top),
                    ],
                    align::CENTRE | align::MIDDLE,
                )
            } else {
                ([l + h - width, t + h - tall, width, tall], alignment)
            };
            let color = rgba(self.palette.base, 1.0);
            self.text(COUNT_FONT, &digits, place, alignment, color, out);
        }
        let mut rest = proto.clone();
        rest.kind = Kind::Button;
        rest.extent.left += h as i32 + gap;
        rest.extent.width = (w - h) as i32 - gap;
        self.control(&rest, state, out);
    }

    /// A chain row as KOTOR 2's feat flow draws it: each feat's back tinted
    /// by its look (the one under the pointer pulsing, the chosen one
    /// outlined), its icon over it (faint until had or picked), an arrow
    /// before each but the first (none before one not open).
    fn flow(
        &mut self,
        proto: &Control,
        cells: &[Cell],
        (chosen, hover): (Option<usize>, Option<usize>),
        out: &mut DrawList,
    ) {
        let [l, t, ..] = rect_of(proto);
        let squares = flow_cells(l, t);
        let arrows = flow_arrows(l, t);
        for (at, cell) in cells.iter().enumerate().take(squares.len()) {
            let recoloured = self.textures.recoloured(self.source);
            let pal = if recoloured {
                self.textures.tokens().k1
            } else {
                self.textures.tokens().tsl_engine
            };
            let refused = self.textures.tokens().refused;
            let color = match cell.look {
                CellLook::Known => pal.base,
                CellLook::Picked => pal.hilight,
                CellLook::Open => pal.disabled,
                CellLook::Closed => self.color(Some(refused)),
            };
            let alpha = if hover == Some(at) { self.pulse } else { 1.0 };
            let square = squares[at];
            let back = rgba(color, alpha);
            self.image(self.source, FLOW_BACK, square, back, out);
            if let Some(icon) = &cell.icon {
                let side = square[2] * FLOW_ICON;
                let inset = (square[2] - side) / 2.0;
                let faint = matches!(cell.look, CellLook::Open | CellLook::Closed);
                let alpha = if faint { 0.25 } else { 1.0 };
                let rect = [square[0] + inset, square[1] + inset, side, side];
                self.image(Source::Campaign, icon, rect, [1.0, 1.0, 1.0, alpha], out);
            }
            if at > 0 && cell.look != CellLook::Closed {
                self.image(self.source, FLOW_ARROW_IMAGE, arrows[at - 1], [1.0; 4], out);
            }
            if chosen == Some(at) {
                let color = rgba(self.palette.hilight, 1.0);
                let [x, y, w, h] = square;
                let edge = FLOW_OUTLINE;
                for side in [
                    [x, y, w, edge],
                    [x, y + h - edge, w, edge],
                    [x, y, edge, h],
                    [x + w - edge, y, edge, h],
                ] {
                    out.quads.push(Quad::solid(side, color));
                }
            }
        }
    }

    /// Where the list box `list`, whose box is `rect`, draws its frame: its
    /// whole box, less the place of a scroll bar that stands inside the box
    /// at its right or at its left, and 1 more (`BAR_GAP`). The bar then
    /// stands outside the frame, as KOTOR 2 draws it. The frame leaves that
    /// room only while the bar shows (`Painter::bar_shows`).
    fn list_frame(&self, list: &Control, rect: [f32; 4]) -> [f32; 4] {
        let Some(bar) = list.scrollbar.as_deref() else {
            return rect;
        };
        let [l, t, w, h] = rect;
        let [left, _, wide, _] = rect_of(bar);
        let inside = left >= l - 0.5 && left + wide <= l + w + 0.5;
        if !inside || wide <= 0.0 || wide >= w / 2.0 {
            return rect;
        }
        if left + wide / 2.0 > l + w / 2.0 {
            [l, t, (left - BAR_GAP - l).max(0.0), h]
        } else {
            let start = left + wide + BAR_GAP;
            [start, t, (l + w - start).max(0.0), h]
        }
    }

    /// Whether the list box `list` shows its scroll bar in `state`, as
    /// `Painter::list` draws it. A list of rows to pick shows its bar at all
    /// times while it shows a row, and so does a list of words to read in a
    /// menu while it has words (`Painter::menu`). Any other list of words
    /// to read shows its bar only while its words do not fit in its height.
    /// Rising rows show no bar.
    fn bar_shows(&mut self, list: &Control, state: &ControlState) -> bool {
        if list.scrollbar.is_none() {
            return false;
        }
        let told = state
            .list
            .is_none()
            .then(|| words_view(&*self.textures, state))
            .flatten();
        let (Some(proto), Some(view)) =
            (list.proto.as_deref(), state.list.as_ref().or(told.as_ref()))
        else {
            return false;
        };
        if view.roll.is_some() || view.rows.is_empty() {
            return false;
        }
        if !view.reads() {
            return view.fit || rows_that_fit(list, Some(view)) > 0;
        }
        let (proto, room) = read_proto(&mut *self.textures, self.source, list, proto, view);
        let total: i32 = (view.rows.iter())
            .map(|row| {
                row_height(&mut *self.textures, self.source, &proto, true, &row.text) + list.padding
            })
            .sum();
        let total = total - list.padding;
        room > 0 && total > 0 && (total > room || (self.menu && view.bar_room == 0))
    }

    /// A list's scroll bar `bar` for `count` rows, `shown` of them in view
    /// from `first`, as KOTOR 2 draws it (`bar_parts`). The bar's frame
    /// (`BORDER`) stands between its arrows. The thumb stands inside the
    /// frame, as long as the share of the rows that shows, and it fills the
    /// whole track while every row shows. Both arrows show whenever the bar
    /// does, whether or not the list can scroll that way, and they pulse at
    /// the pulsing alpha (`pulsing`).
    ///
    /// With `always`, the bar shows also while every row shows, as a list of
    /// rows to pick shows it in KOTOR 2 (the save list). Without it, the bar
    /// shows only while some rows do not show, as a list of words to read
    /// (a description, a popup's message) shows it. A list with no rows, or
    /// that shows no row, has no bar.
    pub fn scrollbar(
        &mut self,
        bar: &Control,
        (count, shown, first): (usize, usize, usize),
        always: bool,
        out: &mut DrawList,
    ) {
        if count == 0 || shown == 0 || (!always && count <= shown) {
            return;
        }
        let parts = bar_parts(&mut *self.textures, self.source, bar);
        if let Some(border) = textured(&bar.border) {
            let tint = rgba(self.color(border.color), 1.0);
            self.frame(border, None, parts.frame, tint, out);
        }
        if let Some(thumb) = bar.thumb.as_ref().map(|image| image.image.clone()) {
            let [left, top, width, track] = parts.track;
            let size = track * (shown as f32 / count as f32).min(1.0);
            let at = if count > shown {
                (track - size) * first.min(count - shown) as f32 / (count - shown) as f32
            } else {
                0.0
            };
            self.image(
                self.source,
                &thumb,
                [left, top + at, width, size],
                [1.0; 4],
                out,
            );
        }
        if let Some(arrow) = bar.dir.as_ref().map(|image| image.image.clone()) {
            let [l, t, w, h] = parts.bar;
            let tall = parts.arrow;
            let color = [1.0, 1.0, 1.0, self.pulsing];
            let from = out.quads.len();
            self.image(self.source, &arrow, [l, t, w, tall], color, out);
            // The lower arrow is the same picture upside down.
            if let Some(id) = self.texture(self.source, &arrow) {
                out.quads.push(Quad {
                    uv: [0.0, 1.0, 1.0, 0.0],
                    additive: self.textures.additive(id),
                    ..Quad::image([l, t + h - tall, w, tall], id, color)
                });
            }
            if out.quads.len() > from {
                self.pulses.push(from..out.quads.len());
            }
        }
    }

    /// Every control of `gui`, each as `states` says, parents before
    /// their children, later siblings over earlier ones, placed from the
    /// root's top left in its frame; the root's own border (a backdrop)
    /// first, as a panel tagged as the layout is.
    pub fn layout(
        &mut self,
        gui: &Gui,
        states: &dyn Fn(&Control) -> ControlState,
        out: &mut DrawList,
    ) {
        let (width, height) = gui.frame();
        out.size = (width as f32, height as f32);
        let start = out.quads.len();
        let marked = out.marks.len();
        let root = Control {
            kind: Kind::Panel,
            id: -1,
            tag: gui.tag.clone(),
            extent: fmt_odyssey::gui::Rect {
                left: 0,
                top: 0,
                ..gui.extent
            },
            border: gui.border.clone(),
            ..Control::default()
        };
        self.control(&root, &states(&root), out);
        for control in gui.walk() {
            let state = states(control);
            self.control(control, &state, out);
        }
        let (x, y) = (gui.extent.left as f32, gui.extent.top as f32);
        for quad in &mut out.quads[start..] {
            quad.rect[0] += x;
            quad.rect[1] += y;
            if let Some(clip) = &mut quad.clip {
                clip[0] += x;
                clip[1] += y;
            }
        }
        if let Some(glass) = out.glass.as_mut().filter(|glass| glass.quads.0 >= start) {
            glass.rect[0] += x;
            glass.rect[1] += y;
        }
        for mark in &mut out.marks[marked..] {
            mark.rect[0] += x;
            mark.rect[1] += y;
            for words in &mut mark.words {
                words.rect[0] += x;
                words.rect[1] += y;
            }
        }
    }
}

/// A feat flow row's squares from its top left: at its left, middle and
/// right, each 40 square, 2 below its top.
pub fn flow_cells(l: f32, t: f32) -> [[f32; 4]; 3] {
    let step = ((FLOW_WIDTH - FLOW_HEIGHT as f32) / 2.0).floor();
    [0.0, step, 2.0 * step].map(|x| [l + x, t + 2.0, FLOW_CELL, FLOW_CELL])
}

/// Its two arrows: centred in the gaps between the squares, as KOTOR 2
/// rounds them, and on the row's middle.
fn flow_arrows(l: f32, t: f32) -> [[f32; 4]; 2] {
    let (w, h) = (FLOW_WIDTH, FLOW_HEIGHT as f32);
    let half = FLOW_ARROW / 2.0;
    let top = t + (h - FLOW_ARROW) / 2.0;
    [((h + w) / 4.0).floor(), ((3.0 * w - h) / 4.0).floor()]
        .map(|x| [l + x - half, top, FLOW_ARROW, FLOW_ARROW])
}

/// The chain cell under `x` in a row of `cells` at the prototype's place:
/// the square it is over, else the first (KOTOR's hit check).
pub fn flow_cell_at(proto: &Control, x: f32, cells: usize) -> usize {
    let [l, t, ..] = rect_of(proto);
    flow_cells(l, t)
        .iter()
        .take(cells)
        .position(|square| x >= square[0] && x <= square[0] + square[2])
        .unwrap_or(0)
}

/// How much of the width its layout gives it a scroll bar is drawn at,
/// about its middle. Four fifths matches KOTOR 2's thin bar on screen.
const BAR_WIDTH: f32 = 0.8;
/// The room between a list box's frame and its scroll bar's place, in
/// layout pixels (`Painter::list_frame`).
const BAR_GAP: f32 = 1.0;

/// Where a list's scroll bar draws its parts, in layout pixels, as KOTOR
/// 2 draws them (`bar_parts`).
pub(crate) struct BarParts {
    /// The bar as drawn, four fifths as wide as its place (`BAR_WIDTH`).
    pub bar: [f32; 4],
    /// How tall each arrow is. An arrow is as wide as the bar.
    pub arrow: f32,
    /// The bar's frame, between its arrows.
    pub frame: [f32; 4],
    /// The thumb's track, inside the frame.
    pub track: [f32; 4],
}

/// Where the scroll bar `bar`, read from `source`, draws its parts. The
/// bar is drawn four fifths as wide as its place, about the place's middle
/// (`BAR_WIDTH`). Its arrows stand at its top and at its foot, each as wide
/// as the bar is drawn. An arrow is as tall as its picture's own shape
/// gives at that width, or as tall as the bar's place is wide when the bar
/// has no arrow picture. The frame stands between the arrows. The thumb's
/// track is inside the frame, in from its edges by the frame's dimension,
/// or by 2 when the bar has no frame.
pub(crate) fn bar_parts(textures: &mut dyn Textures, source: Source, bar: &Control) -> BarParts {
    let [l, t, w, h] = rect_of(bar);
    let wide = w * BAR_WIDTH;
    let left = l + (w - wide) / 2.0;
    let arrow = (bar.dir.as_ref())
        .filter(|dir| !none(&dir.image))
        .and_then(|dir| textures.texture(source, &dir.image))
        .map(|id| textures.size(id))
        .filter(|(across, tall)| *across > 0 && *tall > 0)
        .map_or(w, |(across, tall)| wide * tall as f32 / across as f32)
        .min((h / 2.0).max(0.0));
    let inset = textured(&bar.border).map_or(2.0, |border| {
        if border.edge.is_empty() && border.corner.is_empty() {
            0.0
        } else {
            dimension(&*textures, border)
        }
    });
    let frame = [left, t + arrow, wide, (h - 2.0 * arrow).max(0.0)];
    let track = [
        left + inset,
        frame[1] + inset,
        (wide - 2.0 * inset).max(0.0),
        (frame[3] - 2.0 * inset).max(0.0),
    ];
    BarParts {
        bar: [left, t, wide, h],
        arrow,
        frame,
        track,
    }
}

/// A list's scrollbar `bar`, read from `source`, for `count` rows, `shown`
/// of them in view: where its thumb's track begins, how long it is, and
/// the thumb's length, in layout pixels (`bar_parts`). The thumb fills the
/// track while every row shows.
pub(crate) fn thumb_track(
    textures: &mut dyn Textures,
    source: Source,
    bar: &Control,
    count: usize,
    shown: usize,
) -> (f32, f32, f32) {
    let track = bar_parts(textures, source, bar).track;
    let share = (shown as f32 / count.max(1) as f32).min(1.0);
    (track[1], track[3], track[3] * share)
}

/// Where a bordered control's text goes, as KOTOR 2's executable places
/// it: `rect` less the border's dimension `dim` (layout pixels) on each
/// side, along each axis that has room for it (more than half a dimension
/// left), else the whole axis.
fn inner(rect: [f32; 4], dim: f32) -> [f32; 4] {
    let axis = |start: f32, size: f32| {
        let rest = size - 2.0 * dim;
        if rest > 0.0 && rest >= dim / 2.0 {
            (start + dim, rest)
        } else {
            (start, size)
        }
    };
    let ((left, width), (top, height)) = (axis(rect[0], rect[2]), axis(rect[1], rect[3]));
    [left, top, width, height]
}

/// The part of rectangle `a` that is also in rectangle `b` (left, top,
/// width, height). It is empty when they do not overlap.
pub(crate) fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let left = a[0].max(b[0]);
    let top = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    [left, top, (right - left).max(0.0), (bottom - top).max(0.0)]
}

/// `border`'s dimension in layout pixels. KOTOR 2 draws a border's corners
/// and edges at its DIMENSION in physical pixels, and the textures' sizing
/// says how many layout pixels a physical pixel is (`Sizing::pixel`).
fn dimension(textures: &dyn Textures, border: &Border) -> f32 {
    border.dimension.max(0) as f32 * textures.sizing().pixel
}

/// How wide the words of a row with images (`Row::buttons`) are on their
/// one line, as `Painter::row_with_buttons` draws them: each image has the
/// room of the spaces drawn in its place. None when the row's font is not
/// there to measure with.
pub fn row_wide(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    text: &[u8],
    buttons: &[String],
) -> Option<f32> {
    let font = proto.text.as_ref().map(|words| words.font.clone())?;
    let size = proto.own.text_size.unwrap_or(1.0);
    let (_, font) = font_at(textures, source, &font, size)?;
    let tall = proto.extent.height as f32 * INLINE_TALL;
    let space = font.measure(b" ").max(1.0);
    let mut words: Vec<u8> = Vec::new();
    let mut buttons = buttons.iter();
    for (index, part) in text.split(|byte| *byte == BUTTON_MARK).enumerate() {
        if index > 0
            && let Some(name) = buttons.next()
            && let Some(id) = textures.texture(Source::Campaign, name)
        {
            if words.last() == Some(&b' ') {
                words.pop();
            }
            let (iw, ih) = textures.size(id);
            let wide = tall * iw as f32 / ih.max(1) as f32;
            let room = inline_room(wide, space, (&words, part));
            words.extend(std::iter::repeat_n(b' ', room));
        }
        let part = match part.first() {
            Some(b' ') if index > 0 => &part[1..],
            _ => part,
        };
        words.extend_from_slice(part);
    }
    Some(font.measure(&words))
}

/// The width a row's words have inside the prototype's border. A row set
/// to the left (`Row::left`) starts a little in, and has that much less.
pub fn row_room(textures: &dyn Textures, proto: &Control, left: bool) -> f32 {
    let rect = rect_of(proto);
    let [_, _, width, _] = proto
        .border
        .as_ref()
        .map_or(rect, |border| inner(rect, dimension(textures, border)));
    width - if left { LEFT_ROW_INDENT as f32 } else { 0.0 }
}

/// `proto` as a row set to the left (`Row::left`) is drawn: a little in, and
/// that much narrower, which its words wrap by.
pub fn leftward(proto: &Control) -> Control {
    let mut leftward = proto.clone();
    leftward.extent.left += LEFT_ROW_INDENT;
    leftward.extent.width -= LEFT_ROW_INDENT;
    leftward
}

/// A fitted list's row `row` as tall as it is drawn: as its words (`row_height`),
/// and a heading underlined whose words wrap or have pictures (`question`)
/// `UNDERLINE_GAP` of a line taller above and below them, so that its
/// underline lies that far under its last line and as far over the next
/// row.
pub fn row_tall(textures: &mut dyn Textures, source: Source, proto: &Control, row: &Row) -> i32 {
    let height = if row.left {
        row_height(textures, source, &leftward(proto), true, &row.text)
    } else {
        row_height(textures, source, proto, true, &row.text)
    };
    if !(row.section && row.underline) {
        return height;
    }
    let line = font_of(textures, source, proto).map_or(0.0, |font| font.line_height());
    if height < (2.0 * line) as i32 && row.buttons.is_empty() {
        return height;
    }
    height + 2 * heading_gap(textures, source, proto)
}

/// The font a row of `proto` is drawn in.
fn font_of(textures: &mut dyn Textures, source: Source, proto: &Control) -> Option<Arc<Font>> {
    let font = proto.text.as_ref().map(|words| words.font.clone())?;
    let size = proto.own.text_size.unwrap_or(1.0);
    font_at(textures, source, &font, size).map(|(_, font)| font)
}

/// The room over a heading's words and between them and its underline, where
/// they wrap or have pictures (`row_tall`).
fn heading_gap(textures: &mut dyn Textures, source: Source, proto: &Control) -> i32 {
    let line = font_of(textures, source, proto).map_or(0.0, |font| font.line_height());
    (line * UNDERLINE_GAP).round() as i32
}

/// How tall a list's row is: its prototype's height, and in a fitted list
/// at least its words wrapped within the prototype's border, as they are
/// drawn (`inner`), and that border (as drawn and as the pointer finds
/// rows).
pub fn row_height(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    fit: bool,
    text: &[u8],
) -> i32 {
    let height = proto.extent.height;
    let font = proto.text.as_ref().map(|words| words.font.clone());
    let size = proto.own.text_size.unwrap_or(1.0);
    let Some((_, font)) = font
        .filter(|_| fit)
        .and_then(|font| font_at(textures, source, &font, size))
    else {
        return height;
    };
    let rect = rect_of(proto);
    let [_, _, width, inner_height] = proto
        .border
        .as_ref()
        .map_or(rect, |border| inner(rect, dimension(&*textures, border)));
    let lines = wrap(&font, text, width).len();
    let frame = rect[3] - inner_height;
    height.max((lines as f32 * font.line_height() + frame).ceil() as i32)
}

/// The font `name`, read from `source`, at `size` times its own size
/// (`Own::text_size`).
///
/// The size is rounded so that a line is a whole number of the display's
/// physical pixels, which keeps the glyphs' edges sharp. Above its own size
/// a font is read from its large sheet where the small one would be read
/// (`SmallFonts`), since a large sheet drawn smaller is sharper than a small
/// one drawn larger.
pub fn font_at(
    textures: &mut dyn Textures,
    source: Source,
    name: &str,
    size: f32,
) -> Option<(TextureId, Arc<Font>)> {
    if size == 1.0 {
        return textures.font(source, name);
    }
    let sizing = textures.sizing();
    let (_, own) = textures.font(source, name)?;
    let mut sheet = sizing;
    if size > 1.0 && sizing.suffix == Some('a') {
        let large = Sizing {
            suffix: Some('b'),
            ..sizing
        };
        if let Some((_, read)) = sized(textures, large, |textures| textures.font(source, name)) {
            sheet = Sizing {
                text: sizing.text * own.height / read.height.max(1.0),
                ..large
            };
        }
    }
    let pixels = (own.height * size / sizing.pixel.max(f32::EPSILON)).round();
    let exact = pixels * sizing.pixel / own.height.max(f32::EPSILON);
    let drawn = Sizing {
        text: sheet.text * exact,
        ..sheet
    };
    sized(textures, drawn, |textures| textures.font(source, name))
}

/// A talk-table entry's `words` with its `tokens` (`<CUSTOM0>`, by name)
/// filled in.
pub fn fill_tokens(mut words: Vec<u8>, tokens: &[(&'static str, Vec<u8>)]) -> Vec<u8> {
    for (token, value) in tokens {
        let token = format!("<{token}>");
        let mut from = 0;
        while let Some(at) = words[from..]
            .windows(token.len())
            .position(|window| window == token.as_bytes())
        {
            let at = from + at;
            words.splice(at..at + token.len(), value.iter().copied());
            from = at + value.len();
        }
    }
    words
}

/// `bytes` with each word wider than `width` cut to its first letters and
/// a full stop, as many as fit.
pub fn cut_words(font: &asset_odyssey::font::Font, bytes: &[u8], width: f32) -> Vec<u8> {
    let cut = |word: &[u8]| {
        if font.measure(word) <= width {
            return word.to_vec();
        }
        let mut kept = word.to_vec();
        while kept.len() > 1 && font.measure(&kept) + font.advance(b'.') > width {
            kept.pop();
        }
        kept.push(b'.');
        kept
    };
    let lines: Vec<Vec<u8>> = (bytes.split(|&byte| byte == b'\n'))
        .map(|line| {
            let words: Vec<Vec<u8>> = line.split(|&byte| byte == b' ').map(cut).collect();
            words.join(&b' ')
        })
        .collect();
    lines.join(&b'\n')
}

/// `bytes` broken into lines no wider than `width`: on new lines, on
/// spaces between words, and inside a word too long for a line.
pub fn wrap(font: &asset_odyssey::font::Font, bytes: &[u8], width: f32) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    for paragraph in bytes.split(|&byte| byte == b'\n') {
        let mut line: Vec<u8> = Vec::new();
        for word in paragraph.split(|&byte| byte == b' ') {
            let joined = if line.is_empty() {
                font.measure(word)
            } else {
                font.measure(&line) + font.advance(b' ') + font.measure(word)
            };
            if joined <= width {
                if !line.is_empty() {
                    line.push(b' ');
                }
                line.extend_from_slice(word);
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            for piece in word.split_inclusive(|&byte| byte == b'-') {
                if font.measure(&line) + font.measure(piece) <= width {
                    line.extend_from_slice(piece);
                    continue;
                }
                if !line.is_empty() && font.measure(piece) <= width {
                    lines.push(std::mem::take(&mut line));
                    line.extend_from_slice(piece);
                    continue;
                }
                for &byte in piece {
                    if !line.is_empty() && font.measure(&line) + font.advance(byte) > width {
                        lines.push(std::mem::take(&mut line));
                    }
                    line.push(byte);
                }
            }
        }
        lines.push(line);
    }
    lines
}

/// How many pieces a hold's ring is drawn in (`ring`).
const RING_PIECES: usize = 40;
/// A hold's ring's thickness, and how far out from the button's picture
/// it stands (layout pixels).
const RING_WIDTH: f32 = 2.0;
const RING_OUT: f32 = 2.0;

/// A ring round the button's picture at `rect` (a hint's), filled
/// clockwise from the top as far as `progress` (0 to 1) in `colour`, the
/// rest faint: how far a hold of the button has gone.
pub fn ring(rect: [f32; 4], progress: f32, colour: [f32; 4], out: &mut DrawList) {
    let [l, t, w, h] = rect;
    let centre = [l + w / 2.0, t + h / 2.0];
    let radius = w.max(h) / 2.0 + RING_OUT + RING_WIDTH / 2.0;
    let step = std::f32::consts::TAU / RING_PIECES as f32;
    // Each piece a little longer than its share, so that they meet.
    let long = radius * step + 0.75;
    let lit = (progress.clamp(0.0, 1.0) * RING_PIECES as f32).round() as usize;
    for piece in 0..RING_PIECES {
        let angle = (piece as f32 + 0.5) * step;
        // Clockwise from the top: the screen's y runs down.
        let [x, y] = [
            centre[0] + radius * angle.sin(),
            centre[1] - radius * angle.cos(),
        ];
        let tint = if piece < lit {
            colour
        } else {
            [colour[0], colour[1], colour[2], colour[3] * 0.25]
        };
        out.quads.push(Quad {
            spin: angle,
            ..Quad::solid(
                [x - long / 2.0, y - RING_WIDTH / 2.0, long, RING_WIDTH],
                tint,
            )
        });
    }
}

/// Layout pixels between a row's words beside its right end
/// (`Row::aside`) and what is on either side of them.
pub const ASIDE_GAP: f32 = 10.0;

/// The first of `forms` (longest first) that `measure` finds no wider than
/// `room`, or none.
pub fn aside_fits(
    forms: &[Vec<u8>],
    room: f32,
    measure: impl Fn(&[u8]) -> f32,
) -> Option<&Vec<u8>> {
    forms.iter().find(|words| measure(words) <= room)
}

/// The font of the rows of `proto`, and the room the image `badge` takes at a
/// row's right end with the gap by it.
fn aside_measures(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    badge: Option<&str>,
) -> Option<(Arc<Font>, f32)> {
    let font = proto.text.as_ref().map(|words| words.font.clone())?;
    let size = proto.own.text_size.unwrap_or(1.0);
    let (_, font) = font_at(textures, source, &font, size)?;
    let tall = proto.extent.height as f32 * BADGE;
    let badged = badge
        .and_then(|name| textures.texture(Source::Campaign, name))
        .map_or(0.0, |id| {
            let (width, height) = textures.size(id);
            tall * width as f32 / height.max(1) as f32 + ROW_END
        });
    Some((font, badged))
}

/// How far left of a row's right end the middle of `mark` stands, where
/// `mark` ends the words beside its value (`Row::aside`) and the row is as
/// wide as `aside_row_wide` makes it: the gun switch's divider ("Any
/// weapon |"), which the controller list's line puts in its middle.
pub fn aside_mark_from_right(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    (mark, value, badge): (&[u8], &[u8], Option<&str>),
) -> Option<f32> {
    let (font, badged) = aside_measures(textures, source, proto, badge)?;
    Some(ROW_END + badged + font.measure(value) + ASIDE_GAP + font.measure(mark) / 2.0)
}

/// How wide a row of `proto` must be to show `aside`, `value` and the
/// image `badge` at its right end (`Row::aside`), with no words of its
/// own: a switch's row. None when the row's font is not there to measure
/// with.
pub fn aside_row_wide(
    textures: &mut dyn Textures,
    source: Source,
    proto: &Control,
    (aside, value, badge): (&[u8], &[u8], Option<&str>),
) -> Option<f32> {
    let (font, badged) = aside_measures(textures, source, proto, badge)?;
    let asided = if aside.is_empty() {
        0.0
    } else {
        font.measure(aside) + ASIDE_GAP
    };
    Some(asided + font.measure(value) + badged + 2.0 * ROW_END)
}
