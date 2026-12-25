//! What a screen draws: textured quads in the layout's own pixels (top
//! left origin), drawn in list order over each other. The same list goes
//! to the GPU in the game and to `raster` for headless pictures.

use std::sync::Arc;

use asset_odyssey::font::Font;

use crate::skin::Source;

/// A texture the drawer knows by number; 0 is plain white.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TextureId(pub u32);

impl TextureId {
    pub const WHITE: TextureId = TextureId(0);
    /// The first of the 3D views' ids (`Textures::scene`).
    pub const SCENES: u32 = 1 << 31;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    /// Left, top, width, height in layout pixels.
    pub rect: [f32; 4],
    /// u0, v0, u1, v1 on the upright texture; u0 > u1 mirrors.
    pub uv: [f32; 4],
    /// Quarter turns of the texture, clockwise, before `uv` is read.
    pub turns: u8,
    pub texture: TextureId,
    /// Multiplies the texture; alpha blends.
    pub color: [f32; 4],
    /// Adds instead of blending (the texture's TXI says `additive`).
    pub additive: bool,
    /// Left, top, width, height outside which nothing of the quad shows,
    /// before it turns by `spin`.
    pub clip: Option<[f32; 4]>,
    /// How far the quad, clipped, turns about its rect's centre: radians,
    /// clockwise on the screen.
    pub spin: f32,
    /// Drawn in shades of grey: each pixel's colour, after the tint, is
    /// replaced by its luminance. A disabled control is drawn this way.
    pub grey: bool,
}

/// A pixel's luminance (Rec. 601), which a grey quad (`Quad::grey`) shows
/// in place of its colour. The game's shader (`ui.wesl`) uses the same
/// weights.
pub const LUMINANCE: [f32; 3] = [0.299, 0.587, 0.114];

impl Quad {
    pub fn solid(rect: [f32; 4], color: [f32; 4]) -> Quad {
        Quad {
            rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            turns: 0,
            texture: TextureId::WHITE,
            color,
            additive: false,
            clip: None,
            spin: 0.0,
            grey: false,
        }
    }

    pub fn image(rect: [f32; 4], texture: TextureId, color: [f32; 4]) -> Quad {
        Quad {
            texture,
            ..Quad::solid(rect, color)
        }
    }
}

/// `point` turned `angle` radians clockwise on the screen (y down) about
/// `centre`; unturned exactly at 0.
pub fn turn(point: [f32; 2], centre: [f32; 2], angle: f32) -> [f32; 2] {
    if angle == 0.0 {
        return point;
    }
    let (sin, cos) = angle.sin_cos();
    let [x, y] = [point[0] - centre[0], point[1] - centre[1]];
    [centre[0] + x * cos - y * sin, centre[1] + x * sin + y * cos]
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DrawList {
    /// The layout's own size (800 × 600 for KOTOR 2's screens).
    pub size: (f32, f32),
    /// Stretched to fill the window (`fill`) rather than drawn at its own
    /// size (`fit`): a frame already of the window's shape, sized to its
    /// height (the conversation's, a bark's).
    pub fill: bool,
    /// Drawn against the window's left edge rather than centred across it
    /// (a layout file's `dock = "left"`, `layout_files::Dock`).
    pub left: bool,
    /// Centred on this share of the window's width and of its height
    /// rather than on its middle. A popup over a docked screen is centred
    /// so on that screen's glass.
    pub centre: Option<[f32; 2]>,
    pub quads: Vec<Quad>,
    /// The textures whose quads reach the window's sides past the layout's
    /// (`ControlState::wide`): their height the layout's, their width the
    /// window's.
    pub wide: Vec<TextureId>,
    /// The 3D views whose image keeps a size other than their quad's
    /// (`ControlState::scene_size`), and that size in layout pixels.
    pub sized: Vec<(TextureId, [f32; 2])>,
    /// The 3D views whose figure is turned (`ControlState::scene_turn`), and
    /// by how much in radians.
    pub turns: Vec<(TextureId, f32)>,
    /// Each control painted, in paint order: what a control tree of the
    /// screen is made from (`kjk gui screen`).
    pub marks: Vec<Mark>,
    /// The menu drawn inside a datapad's screen, when the layout has a
    /// datapad (`components::datapad`).
    pub glass: Option<Glass>,
}

/// The menu inside a datapad's screen, which powers on and off like an old
/// tube as the datapad moves (`crate::motion`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    /// The menu's quads in the layer, from the first to the one past the
    /// last. They are the quads drawn between the screen's glass and its
    /// front.
    pub quads: (usize, usize),
    /// The screen's left, top, width and height in layout pixels.
    pub rect: [f32; 4],
    /// The radius of the screen's rounded corners, in layout pixels.
    pub radius: f32,
    /// The colour of the menu's words, which the tube's dot and line glow
    /// in.
    pub glow: [f32; 3],
}

/// A control as the painter drew it.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub tag: String,
    pub id: i32,
    pub kind: fmt_odyssey::gui::Kind,
    /// The kjk component it is drawn as (`crate::components`), by name.
    pub component: Option<String>,
    /// Left, top, width, height in layout pixels.
    pub rect: [f32; 4],
    pub focused: bool,
    pub disabled: bool,
    /// The talk-table entry its words come from, when they come from one.
    pub strref: Option<u32>,
    /// Its words, one entry for each block set: a list has one for each
    /// row's.
    pub words: Vec<Words>,
}

impl Mark {
    /// The mark of a drawing of kjk's own that no layout holds, such as the
    /// reticle: `tag`, the id -1, `kind` and the rect about `quads`. None
    /// when nothing was drawn.
    pub fn drawn(tag: &str, kind: fmt_odyssey::gui::Kind, quads: &[Quad]) -> Option<Mark> {
        let [left, top, right, bottom] = (quads.iter()).map(|quad| quad.rect).fold(
            [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            |[left, top, right, bottom], [x, y, w, h]| {
                [left.min(x), top.min(y), right.max(x + w), bottom.max(y + h)]
            },
        );
        (!quads.is_empty()).then(|| Mark {
            tag: tag.to_string(),
            id: -1,
            kind,
            component: None,
            rect: [left, top, right - left, bottom - top],
            focused: false,
            disabled: false,
            strref: None,
            words: Vec::new(),
        })
    }
}

/// Words as the painter set them.
#[derive(Debug, Clone, PartialEq)]
pub struct Words {
    pub bytes: Vec<u8>,
    /// The font's name, and the font at the size drawn.
    pub font_name: String,
    pub font: Arc<Font>,
    pub texture: TextureId,
    /// The box the words were set in, in layout pixels.
    pub rect: [f32; 4],
    pub color: [f32; 4],
}

impl DrawList {
    /// Where it sits in a window of `window` pixels (`fit` or `fill`).
    pub fn placed(&self, window: (f32, f32)) -> (f32, [f32; 2]) {
        if self.fill {
            fill(window, self.size)
        } else {
            fit_placed(window, self.size, self.left, self.centre)
        }
    }
}

/// The window height up to which a layout pixel is a window pixel
/// (`scale`).
pub const UI_HEIGHT: f32 = 720.0;

/// How many window pixels a layout pixel takes in a window of `window`
/// pixels: one, as KOTOR draws its screens, up to `UI_HEIGHT`; above it in
/// proportion to the height, so the screens look the same size at any
/// resolution and any desktop scaling.
pub fn scale(window: (f32, f32)) -> f32 {
    (window.1 / UI_HEIGHT).max(1.0)
}

/// The widest shape the text size and the font sheets are picked for. A
/// window wider than 16:9 picks them as a 16:9 window of its height would.
const SIZED_SHAPE: f32 = 16.0 / 9.0;

/// The width that picks the text size and the font sheets in a window of
/// `window` pixels. It is the window's width, but no more than that of a
/// 16:9 window of the same height.
///
/// Aspyr's KOTOR 2 reads the window's width alone, so a 21:9 window of
/// 3440 × 1440 draws its text twice its size, where a 16:9 window of 2560 ×
/// 1440 draws it 1.5 times its size. The menus are no wider in the 21:9
/// window (`MenuWidth::UpTo16x9`), so the larger text cramped them. kjk
/// sizes the text by this width instead, so that the screens look the same
/// in every window from 4:3 to 32:9 of one height. This is a deliberate
/// change from KOTOR 2. A window of 16:9 or narrower is unchanged.
pub(crate) fn sized_width(window: (f32, f32)) -> f32 {
    window.0.min(window.1 * SIZED_SHAPE)
}

/// How many times its font's size Aspyr's KOTOR 2 draws text in a window
/// of `window` physical pixels, read at the window's `sized_width`. The
/// text is drawn at its own size up to 2045 pixels wide. From there on it
/// grows by half its size for each further 1024 pixels of width: 1.5 times
/// at 2560 pixels wide, 2 times at 3840.
///
/// Only this module and its probes read it. Everything else reads the text
/// size from a `Sizing`, which multiplies it by the player's text scale
/// (`TextScale`).
pub fn text_size(window: (f32, f32)) -> f32 {
    let width = sized_width(window);
    if width > 1022.0 {
        1.0 + 0.5 * ((width - 1022.0) / 1024.0).floor()
    } else {
        1.0
    }
}

/// KOTOR 2's "Use Small Fonts" option, which only its ini file sets (in
/// "Game Options"), as the settings file alone sets it here. It picks
/// between each font's two sheets: the "a" sheet, made for small windows,
/// and the "b" sheet, made for large ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SmallFonts {
    /// The ini's 0: the "b" sheets in a window wider than 1279 pixels,
    /// else the "a" sheets.
    #[default]
    Auto,
    /// The ini's 1: the "a" sheets in any window.
    Small,
    /// The ini's 2: the "b" sheets in any window.
    Large,
}

impl SmallFonts {
    /// The setting that holds it: `auto`, `small` or `large`.
    pub const SETTING: &'static str = "display.small_fonts";

    /// The option a setting's value names; `Auto` for any other value.
    pub fn named(value: &str) -> SmallFonts {
        match value {
            "small" => SmallFonts::Small,
            "large" => SmallFonts::Large,
            _ => SmallFonts::Auto,
        }
    }

    /// The letter KOTOR 2 puts after a layout's font name in a window
    /// `width` physical pixels wide.
    pub fn suffix(self, width: f32) -> char {
        match self {
            SmallFonts::Small => 'a',
            SmallFonts::Large => 'b',
            SmallFonts::Auto if width > 1279.0 => 'b',
            SmallFonts::Auto => 'a',
        }
    }
}

/// kjk's Interface option "Text scale". KOTOR 2 has no such option: it draws
/// its text at one size for a window (`text_size`). The option multiplies
/// that size everywhere kjk draws interface text. A `Sizing` carries the
/// multiplier, so nothing draws or measures text without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextScale;

impl TextScale {
    /// The setting that holds it: a percentage from `PERCENTS`.
    pub const SETTING: &'static str = "display.text_scale";

    /// The setting's values. They are the percentages 80 to 150 in steps
    /// of 10.
    pub const PERCENTS: [&'static str; 8] = ["80", "90", "100", "110", "120", "130", "140", "150"];

    /// The value of a new settings file. It is KOTOR 2's own size.
    pub const DEFAULT: &'static str = "100";

    /// How many times KOTOR 2's size the text is drawn for a setting's
    /// value. Any value that is not one of `PERCENTS` gives 1, which is
    /// KOTOR 2's own size.
    pub fn named(value: &str) -> f32 {
        Self::PERCENTS
            .contains(&value)
            .then(|| value.parse::<f32>().ok())
            .flatten()
            .map_or(1.0, |percent| percent / 100.0)
    }

    /// The text scale `settings` hold (`named`). It is 1 while unset.
    pub fn of(settings: &std::collections::BTreeMap<String, String>) -> f32 {
        settings
            .get(Self::SETTING)
            .map_or(1.0, |value| Self::named(value))
    }
}

/// How large text and borders are drawn, and which font sheets are read.
/// The textures hold one such value (`Textures::sizing`). The fonts, the
/// painter and everything that measures words or borders read that one
/// value, so that what is measured is what is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sizing {
    /// The size fonts are drawn at, in layout pixels to a font pixel. The
    /// player's text scale is already multiplied into it.
    pub text: f32,
    /// One of the display's physical pixels in layout pixels. KOTOR 2 draws
    /// a border's corners and edges at its DIMENSION in physical pixels,
    /// however far the control itself is stretched. A bigger window makes a
    /// button bigger but its corners no rounder. Text is placed on whole
    /// physical pixels.
    pub pixel: f32,
    /// The letter KOTOR 2 puts after fonts' names (`SmallFonts::suffix`),
    /// where a sheet of that name exists. `None` reads every font by the
    /// name as written.
    pub suffix: Option<char>,
    /// The player's text scale (`TextScale`), which `text` already holds.
    /// It is kept here so that every sizing made from this one (`at`,
    /// `outside`) and every text size read from it (`text_size`) has the
    /// same scale.
    pub scale: f32,
}

impl Default for Sizing {
    /// A layout pixel is a font pixel and a physical pixel, fonts are read
    /// by their names as written, and the text scale is 1.
    fn default() -> Sizing {
        Sizing {
            text: 1.0,
            pixel: 1.0,
            suffix: None,
            scale: 1.0,
        }
    }
}

impl Sizing {
    /// KOTOR 2's sizes of text and borders for a layout drawn `scale`
    /// window pixels to each of its own pixels, in a window of `window`
    /// logical pixels whose display has `factor` physical pixels to each
    /// (`UiInput::scale_factor`), with "Use Small Fonts" set to `small` and
    /// kjk's text scale set to `text_scale` times (`TextScale`).
    ///
    /// Aspyr's KOTOR 2 runs at the display's physical resolution, so each
    /// size rule it has counts physical pixels. A font pixel is `text_size`
    /// physical pixels wide, `text_size` reading the window's physical
    /// width. A border's corners and edges are its DIMENSION in physical
    /// pixels. The font sheets are picked by the window's physical width.
    /// Past 16:9 both read the width of a 16:9 window of the same height
    /// (`sized_width`, a deliberate change from KOTOR 2).
    /// On a Retina Mac, with 2 physical pixels to each logical one, text
    /// and borders are half as many logical pixels as on a display with 1.
    pub fn physical(
        window: (f32, f32),
        factor: f32,
        scale: f32,
        small: SmallFonts,
        text_scale: f32,
    ) -> Sizing {
        Sizing {
            suffix: Some(small.suffix(sized_width((window.0 * factor, window.1 * factor)))),
            scale: text_scale,
            ..Sizing::default()
        }
        .at(window, factor, scale)
    }

    /// How many times its font's size text is drawn in a window of
    /// `physical` physical pixels. It is Aspyr's size for the window
    /// (`text_size`) times the player's text scale. The boxes that KOTOR 2
    /// sizes from its text size read this one.
    pub fn text_size(self, physical: (f32, f32)) -> f32 {
        text_size(physical) * self.scale
    }

    /// This sizing with the font letter and the text scale of `stepped`.
    /// The stack leaves it for what is drawn outside the stack after its
    /// step. Those layers then read the same font sheets and draw their
    /// text at the same scale as the stack's screens.
    pub fn outside(self, stepped: Sizing) -> Sizing {
        Sizing {
            text: self.text / self.scale * stepped.scale,
            suffix: stepped.suffix,
            scale: stepped.scale,
            ..self
        }
    }

    /// The same font sheets with the text and the physical pixel of a
    /// layout drawn `scale` window pixels to each of its own pixels
    /// (`physical`). The layers drawn outside the stack use it, each at its
    /// own scale, with the font letter and the text scale the stack set.
    pub fn at(self, window: (f32, f32), factor: f32, scale: f32) -> Sizing {
        let per_layout_pixel = factor.max(f32::EPSILON) * scale.max(f32::EPSILON);
        let wide = (window.0 * factor, window.1 * factor);
        Sizing {
            text: self.text_size(wide) / per_layout_pixel,
            pixel: 1.0 / per_layout_pixel,
            ..self
        }
    }
}

/// Runs `run` with `sizing` as the textures' sizing, and puts the sizing
/// they had before back afterwards.
pub fn sized<T: Textures + ?Sized, R>(
    textures: &mut T,
    sizing: Sizing,
    run: impl FnOnce(&mut T) -> R,
) -> R {
    let before = textures.sizing();
    textures.set_sizing(sizing);
    let result = run(textures);
    textures.set_sizing(before);
    result
}

/// How wide the stack draws a full-screen menu, kjk's Interface option.
/// KOTOR 2's options have no such setting: it always stretches its menus
/// to the window (`Fill`), which an unset setting gives. kjk's settings
/// file starts at `UpTo16x9` (`settings::DEFAULTS` in the game).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuWidth {
    /// `fill`: KOTOR 2's stretch, to the window's edges.
    #[default]
    Fill,
    /// `16x9`: the same stretch in a window up to 16:9. A wider window
    /// gets the menu as wide as a 16:9 one of its height, centred, with
    /// black bars at its sides.
    UpTo16x9,
    /// `4x3`: the layout's own shape, scaled evenly and centred (`fit`),
    /// with black bars round it.
    Kept,
}

impl MenuWidth {
    /// The setting that holds it: `fill`, `16x9` or `4x3`.
    pub const SETTING: &'static str = "display.menu_width";

    /// The option a setting's value names; `Fill` for any other value.
    pub fn named(value: &str) -> MenuWidth {
        match value {
            "16x9" => MenuWidth::UpTo16x9,
            "4x3" => MenuWidth::Kept,
            _ => MenuWidth::Fill,
        }
    }
}

/// How conversations and barks are shown, kjk's Interface option
/// "Conversation Style". It changes this player's own screen and nothing in
/// the world, so the players of one session may each choose their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConversationStyle {
    /// `original`: the original game's black bars, bark box and cameras.
    #[default]
    Original,
    /// `immersive`: subtitles and replies over the world
    /// (`screens::subtitles`), and a camera that moves without cuts.
    Immersive,
}

impl ConversationStyle {
    /// The setting that holds it: `original` or `immersive`.
    pub const SETTING: &'static str = "display.conversation_style";

    /// The setting's values.
    pub const VALUES: [&'static str; 2] = ["original", "immersive"];

    /// The option a setting's value names; `Original` for any other value.
    pub fn named(value: &str) -> ConversationStyle {
        match value {
            "immersive" => ConversationStyle::Immersive,
            _ => ConversationStyle::Original,
        }
    }
}

/// The setting of kjk's Interface option "Maintain image aspect ratio":
/// `true` keeps the pictures of the game's own menus in shape when they are
/// stretched, `false` stretches them as KOTOR 2 does (`screen::stretch`).
pub const IMAGE_ASPECT: &str = "display.image_aspect";

/// The setting of kjk's Interface option "Notifications in the corner":
/// `true` slides the status summaries in at the window's right side under
/// the minimap, as kjk used to show them, and shows a box of its own for a
/// datapad the party picks up. `false` centres them as KOTOR 2 does.
pub const CORNER_NOTICES: &str = "display.corner_notices";

/// The setting of kjk's Interface option "Target block at the top centre":
/// `true` pins the HUD's target block to the top of the window, as kjk used
/// to place it. `false` floats it over the target, as KOTOR 2 does.
pub const TARGET_TOP: &str = "display.target_top";

/// The settings of kjk's Reticle page (Interface, then Reticle): whether the
/// crosshair shows while the character has its weapons away, a melee
/// weapon readied, a blaster readied or aimed down its sights (the blaster's
/// own reticle), a Force
/// power under way, or a grenade readied. Each is `true` or `false`, and its
/// default while unset (`RETICLES`). A medpac, a stim or an energy shield
/// in use keeps the setting of what the character held when it was used.
pub const RETICLE_AWAY: &str = "display.reticle.away";
pub const RETICLE_MELEE: &str = "display.reticle.melee";
pub const RETICLE_BLASTER: &str = "display.reticle.blaster";
pub const RETICLE_BLASTER_ADS: &str = "display.reticle.blaster_ads";
pub const RETICLE_FORCE: &str = "display.reticle.force";
pub const RETICLE_GRENADE: &str = "display.reticle.grenade";

/// The Reticle page's "First Person Reticle": while the camera looks through
/// the character's own eyes (first person), the crosshair shows whatever is
/// in hand, whatever the options above say (`RETICLES`). On unless its
/// setting says `false`.
pub const RETICLE_FIRST_PERSON: &str = "display.reticle.first_person";

/// Whether "First Person Reticle" is on in `settings`: on unless set `false`.
pub fn reticle_first_person(settings: &std::collections::BTreeMap<String, String>) -> bool {
    settings.get(RETICLE_FIRST_PERSON).map(String::as_str) != Some("false")
}

/// The Reticle page's settings and their defaults, in the page's order: the
/// crosshair shows with a blaster, aimed or not, or a grenade, and not
/// otherwise.
pub const RETICLES: [(&str, bool); 6] = [
    (RETICLE_AWAY, false),
    (RETICLE_MELEE, false),
    (RETICLE_BLASTER, true),
    (RETICLE_BLASTER_ADS, true),
    (RETICLE_FORCE, false),
    (RETICLE_GRENADE, true),
];

/// Whether the Reticle option `key` is on in `settings`: `true` or `false`
/// as set, else its default (`RETICLES`).
pub fn reticle_on(settings: &std::collections::BTreeMap<String, String>, key: &str) -> bool {
    match settings.get(key).map(String::as_str) {
        Some("true") => true,
        Some("false") => false,
        _ => RETICLES.iter().any(|(reticle, on)| *reticle == key && *on),
    }
}

/// The setting of the camera page's "Low Health Vignette": `false` turns
/// off the red vignette round the screen's edges at a quarter of the
/// player's health or less (`game::low_health`). It is on unless the
/// setting says `false`.
pub const LOW_HEALTH_VIGNETTE: &str = "display.low_health_vignette";

/// Whether "Low Health Vignette" is on in `settings`: on unless its setting
/// says `false`.
pub fn low_health_vignette(settings: &std::collections::BTreeMap<String, String>) -> bool {
    settings.get(LOW_HEALTH_VIGNETTE).map(String::as_str) != Some("false")
}

/// The Health Screen Effects page's "Medpac and Stim Effect": a short cyan
/// surge over the screen's edges when a medpac heals the player or its stim
/// takes effect (`game::stim_fx`). On unless its setting says `false`.
pub const STIM_EFFECT: &str = "display.stim_effect";

/// Whether "Medpac and Stim Effect" is on in `settings`: on unless its
/// setting says `false`.
pub fn stim_effect(settings: &std::collections::BTreeMap<String, String>) -> bool {
    settings.get(STIM_EFFECT).map(String::as_str) != Some("false")
}

/// The Health Screen Effects page's "Force Vignette": a slow cyan-blue
/// swell at the screen's edges when a Force Heal lands on the player, or
/// when the player casts a Force power on itself (`game::stim_fx`). On
/// unless its setting says `false`. Its key keeps the name it had when the
/// toggle was "Force Heal Effect", so a choice saved then still holds.
pub const FORCE_VIGNETTE: &str = "display.force_heal_effect";

/// Whether "Force Vignette" is on in `settings`: on unless its setting
/// says `false`.
pub fn force_vignette(settings: &std::collections::BTreeMap<String, String>) -> bool {
    settings.get(FORCE_VIGNETTE).map(String::as_str) != Some("false")
}

/// The setting of kjk's Reticle option "Reticle on enemies":
/// `true` draws the reticle round a hostile target too, in the games' red
/// (`screens::hud::interaction_reticle_texture`). `false` draws it only
/// round what the player may use or talk to. It is off unless set.
pub const ENEMY_RETICLE: &str = "display.enemy_reticle";

/// The setting of kjk's Reticle option "Enemy reticle style": `vanilla`
/// (the games' combat reticle, also while unset), `glow` (Glow Outline: a thin red
/// glow round the enemy's outline in the reticle's place, `game_effects::target_glow`) or `dot` (the crosshair's dot on the enemy's chest,
/// with a thin white glow round the dot). It sets how the interaction
/// reticle round a hostile target is drawn, whether "Interaction reticle on
/// enemies" or lock-on shows it.
pub const ENEMY_RETICLE_STYLE: &str = "display.enemy_reticle_style";

/// The setting of kjk's Reticle option "Lock-on reticle style": how the
/// reticle on the enemy locked onto is drawn (`game::lock_on`): `vanilla`
/// (the combat reticle), `glow` (Glow Outline) or `dot` (also while unset),
/// as `ENEMY_RETICLE_STYLE` describes them.
pub const LOCK_RETICLE_STYLE: &str = "display.lock_reticle_style";

/// The lock-on reticle's style in `settings` (`LOCK_RETICLE_STYLE`): Dot
/// unless it says otherwise.
pub fn lock_reticle_style(
    settings: &std::collections::BTreeMap<String, String>,
) -> crate::vm::ReticleStyle {
    match settings.get(LOCK_RETICLE_STYLE).map(String::as_str) {
        Some("vanilla") => crate::vm::ReticleStyle::Vanilla,
        Some("glow") => crate::vm::ReticleStyle::Glow,
        _ => crate::vm::ReticleStyle::Dot,
    }
}

/// The enemy reticle's style in `settings` (`ENEMY_RETICLE_STYLE`).
pub fn enemy_reticle_style(
    settings: &std::collections::BTreeMap<String, String>,
) -> crate::vm::ReticleStyle {
    match settings.get(ENEMY_RETICLE_STYLE).map(String::as_str) {
        Some("glow") => crate::vm::ReticleStyle::Glow,
        Some("dot") => crate::vm::ReticleStyle::Dot,
        _ => crate::vm::ReticleStyle::Vanilla,
    }
}

/// The setting of kjk's Reticle option "Interaction reticle on
/// non-enemies": `false` takes the reticle away from every target that is
/// not hostile (a door, a container, a corpse, a character the player may
/// talk to). It is on unless the setting says `false`
/// (`interact_reticle`), as the reticle is the games' own.
pub const INTERACT_RETICLE: &str = "display.interact_reticle";

/// Whether "Interaction reticle on non-enemies" is on in `settings`: on
/// unless its setting says `false`.
pub fn interact_reticle(settings: &std::collections::BTreeMap<String, String>) -> bool {
    settings.get(INTERACT_RETICLE).map(String::as_str) != Some("false")
}

/// The setting of kjk's Reticle Settings option "Interaction Stepping".
/// `false` turns off stepping from the target to the other objects in
/// reach with Swap to previous and next interaction and the mouse wheel.
/// The keys then only move through the target's own interactions, as they
/// do on `main`. It is on unless the setting says `false`
/// (`interaction_stepping`).
pub const INTERACTION_STEPPING: &str = "display.interaction_stepping";

/// Whether "Interaction Stepping" is on in `settings`: on unless its
/// setting says `false`.
pub fn interaction_stepping(settings: &std::collections::BTreeMap<String, String>) -> bool {
    settings.get(INTERACTION_STEPPING).map(String::as_str) != Some("false")
}

/// The setting of kjk's Reticle option "Non-enemy reticle style": `vanilla`
/// (the games' own reticle, also while unset) or `glow` (a thin glow in the
/// interface colour round the outline of a target that is not hostile, in
/// the reticle's place, `game_effects::target_glow`).
pub const INTERACT_RETICLE_STYLE: &str = "display.interact_reticle_style";

/// Whether "Non-enemy reticle style" is Vanilla in `settings`: it is
/// unless its setting says `glow`.
pub fn vanilla_reticle(settings: &std::collections::BTreeMap<String, String>) -> bool {
    settings.get(INTERACT_RETICLE_STYLE).map(String::as_str) != Some("glow")
}

/// Whether "Non-enemy reticle style" is Dot in `settings`: a white dot on the
/// target in the reticle's place.
pub fn interact_dot(settings: &std::collections::BTreeMap<String, String>) -> bool {
    settings.get(INTERACT_RETICLE_STYLE).map(String::as_str) == Some("dot")
}

/// Whether kjk's own Interface option `key` is on in `settings`. Each one is
/// off unless its setting says `true`, so that an unset setting behaves as
/// KOTOR 2 does. kjk's settings file starts with all of them on but
/// `ENEMY_RETICLE` (`settings::DEFAULTS` in the
/// game), as it suits its real-time play. `INTERACT_RETICLE`
/// and `INTERACTION_STEPPING` are read the other way (`interact_reticle`,
/// `interaction_stepping`).
pub fn kjk_option(settings: &std::collections::BTreeMap<String, String>, key: &str) -> bool {
    settings.get(key).map(String::as_str) == Some("true")
}

/// Whether "Maintain image aspect ratio" is on in `settings`
/// (`kjk_option`). KOTOR 2 stretches its pictures, so it is off unless the
/// setting says `true`.
pub fn image_aspect(settings: &std::collections::BTreeMap<String, String>) -> bool {
    kjk_option(settings, IMAGE_ASPECT)
}

/// Where a layout of `size` sits in a window: enlarged by the window's
/// `scale`, or less so it still fits, centred on whole pixels. Returns the
/// scale and the layout's top left in window pixels.
pub fn fit(window: (f32, f32), size: (f32, f32)) -> (f32, [f32; 2]) {
    let (most, _) = fill(window, size);
    let scale = scale(window).min(most);
    let centred = |window: f32, size: f32| ((window - size * scale) / 2.0).floor();
    (
        scale,
        [centred(window.0, size.0), centred(window.1, size.1)],
    )
}

/// Where a layout of `size` sits in a window: as `fit` places it, but
/// against the window's left edge when `left` is set.
pub fn fit_at(window: (f32, f32), size: (f32, f32), left: bool) -> (f32, [f32; 2]) {
    fit_placed(window, size, left, None)
}

/// As `fit_at`, and centred on the shares `centre` of the window's width
/// and height when they are given, at the same scale.
pub fn fit_placed(
    window: (f32, f32),
    size: (f32, f32),
    left: bool,
    centre: Option<[f32; 2]>,
) -> (f32, [f32; 2]) {
    let (scale, [x, y]) = fit(window, size);
    match (left, centre) {
        (true, _) => (scale, [0.0, y]),
        (false, Some([across, down])) => (
            scale,
            [
                across * window.0 - size.0 * scale / 2.0,
                down * window.1 - size.1 * scale / 2.0,
            ],
        ),
        (false, None) => (scale, [x, y]),
    }
}

/// The quads that cover `rect` with its corners rounded to `radius`, in
/// `color`. The corners are cut in strips `step` high, which is a pixel of
/// the window. A rect with no area, or not a number, has none.
pub fn rounded(rect: [f32; 4], radius: f32, step: f32, color: [f32; 4]) -> Vec<Quad> {
    let [left, top, width, height] = rect;
    if !(width > 0.0 && height > 0.0) {
        return Vec::new();
    }
    let radius = radius.clamp(0.0, width.min(height) / 2.0);
    let step = step.max(0.01);
    let mut quads = vec![Quad::solid(
        [left, top + radius, width, height - 2.0 * radius],
        color,
    )];
    let mut down = 0.0;
    while down < radius {
        let tall = step.min(radius - down);
        let rise = radius - (down + tall / 2.0);
        let inset = radius - (radius * radius - rise * rise).max(0.0).sqrt();
        let across = [left + inset, width - 2.0 * inset];
        for y in [top + down, top + height - down - tall] {
            quads.push(Quad::solid([across[0], y, across[1], tall], color));
        }
        down += tall;
    }
    quads
}

/// Where a layout of `size` sits in a window stretched to fill it:
/// scaled uniformly to fit, larger or smaller, and centred.
pub fn fill(window: (f32, f32), size: (f32, f32)) -> (f32, [f32; 2]) {
    let scale = (window.0 / size.0.max(1.0)).min(window.1 / size.1.max(1.0));
    let offset = [
        (window.0 - size.0 * scale) / 2.0,
        (window.1 - size.1 * scale) / 2.0,
    ];
    (scale, offset)
}

/// A window point in the pixels of a layout of `size` placed at
/// `placed` (`fit`, `fill`); `None` outside the layout.
pub fn window_to_layout(
    placed: (f32, [f32; 2]),
    size: (f32, f32),
    point: [f32; 2],
) -> Option<[f32; 2]> {
    let (scale, [x, y]) = placed;
    let at = [(point[0] - x) / scale, (point[1] - y) / scale];
    let inside = (0.0..=size.0).contains(&at[0]) && (0.0..=size.1).contains(&at[1]);
    inside.then_some(at)
}

/// What painting needs of the textures: numbers for names, sizes, fonts,
/// each read from the install `source` says.
pub trait Textures {
    /// The texture of a resource name, loading it on first use; `None`
    /// when it does not resolve.
    fn texture(&mut self, source: Source, name: &str) -> Option<TextureId>;
    fn size(&self, id: TextureId) -> (u32, u32);
    /// Drawn adding (`blending additive` in its TXI).
    fn additive(&self, id: TextureId) -> bool;
    /// A font at the sizing's text size and from the sheet its letter
    /// names (`sizing`).
    fn font(&mut self, source: Source, name: &str) -> Option<(TextureId, Arc<Font>)>;
    /// The code page the campaign's text is written in, which typed
    /// letters are turned into.
    fn code_page(&self) -> fmt_odyssey::CodePage {
        fmt_odyssey::CodePage::Western
    }
    /// How large text and borders are drawn now, and which font sheets are
    /// read. It is `Sizing::default()` where it is not kept.
    fn sizing(&self) -> Sizing {
        Sizing::default()
    }
    /// Text and borders are drawn at `sizing` from now on (`sized` sets it
    /// for one piece of work and puts the earlier one back).
    fn set_sizing(&mut self, _sizing: Sizing) {}
    /// A talk-table entry's text.
    fn text(&self, source: Source, strref: u32) -> Option<Vec<u8>>;
    /// Whether what `source` reads is recoloured to the campaign's colours
    /// (its textures already are; a layout's colours are by the painter).
    fn recoloured(&self, _source: Source) -> bool {
        false
    }
    /// The texture a 3D view draws into (the game renders it); `None`
    /// where nothing renders them.
    fn scene(&mut self, _view: &crate::vm::SceneView) -> Option<TextureId> {
        None
    }
    /// Active runtime UI design tokens. Defaults to the embedded
    /// first-party tokens when the texture store does not own a profiled table.
    fn tokens(&self) -> &crate::tokens::UiTokens {
        crate::tokens::UiTokens::embedded()
    }
}
