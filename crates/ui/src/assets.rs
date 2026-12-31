//! What screens draw with, read from an install: layouts, textures (as
//! upright RGBA), bitmap fonts and the talk table. The same assets feed
//! `kjk gui`'s pictures, the sweep and the game's screens.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::draw::{Sizing, TextureId, Textures};
use crate::raster::Pixels;
use crate::skin::{self, Source};
use crate::vm::{ItemKind, SceneView, UpgradeKind};
use asset_odyssey::font::Font;
use fmt_odyssey::CodePage;
use fmt_odyssey::ResType;
use fmt_odyssey::gui::Gui;

use crate::{layout_files, screen_files};
use fmt_odyssey::texture::{Texture, texture_txi};
use fmt_odyssey::tlk::Tlk;
use fmt_odyssey::twoda::TwoDa;
use fmt_odyssey::txi::Txi;
use vfs::resolver::{Location, ResolveError, Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

type ParsedModLayer = (String, String, layout_files::File);
type ResolvedModLayoutLayers = (Vec<ParsedModLayer>, Vec<ParsedModLayer>, Option<String>);

/// Built-in UI surfaces that a mod may replace via `[mod].replaces` in
/// `mod.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Surface {
    /// Play HUD (`replaces = ["ui.hud"]`, layout `ui/hud.toml`).
    Hud,
    /// Cinematic conversation overlay (`replaces = ["ui.dialog"]`, layout `ui/dialog.toml`).
    Dialog,
    /// The lines about the vehicle that the player sits in (`replaces = ["ui.vehicle_hud"]`,
    /// layout `ui/vehicle_hud.toml`).
    VehicleHud,
    /// What mods add to the display of a vehicle (`crate::vehicle_lines`). No mod can replace it,
    /// so it is not in [`Self::ALL`].
    VehicleLines,
}

impl Surface {
    /// Every replaceable built-in surface.
    pub const ALL: [Surface; 3] = [Surface::Hud, Surface::Dialog, Surface::VehicleHud];

    /// Parses a manifest `replaces` identifier (`"ui.hud"`, `"ui.dialog"`,
    /// `"ui.vehicle_hud"`).
    pub fn parse(raw: &str) -> Option<Surface> {
        Surface::ALL.into_iter().find(|own| own.as_str() == raw)
    }

    /// Canonical manifest identifier for this surface.
    pub const fn as_str(self) -> &'static str {
        match self {
            Surface::Hud => "ui.hud",
            Surface::Dialog => "ui.dialog",
            Surface::VehicleHud => "ui.vehicle_hud",
            Surface::VehicleLines => "ui.vehicle_lines",
        }
    }

    /// Standalone mod layout stem (`ui/<layout_name>.toml`).
    pub const fn layout_name(self) -> &'static str {
        match self {
            Surface::Hud => "hud",
            Surface::Dialog => "dialog",
            Surface::VehicleHud => "vehicle_hud",
            Surface::VehicleLines => crate::vehicle_lines::LAYOUT,
        }
    }

    /// Resolves a standalone layout stem (`"hud"`, `"dialog"`, `"vehicle_hud"`)
    /// back to its [`Surface`], if any.
    pub fn from_layout_name(name: &str) -> Option<Surface> {
        (Surface::ALL.into_iter()).find(|own| name.eq_ignore_ascii_case(own.layout_name()))
    }
}

/// The textures each module has of its own, by these prefixes and its
/// (or its area's) name: its loading screen and its map. Let go when
/// another module is entered.
const MODULE_ART: [&str; 2] = ["load_", "lbl_map"];

/// The "Damage" heading of a weapon's base damage in both games' talk
/// tables, "Physical" for `baseitems.2da`'s `damageflags` bits 0 to 2
/// (Bludgeoning, Piercing, Slashing), and the first strref before the
/// remaining damage types (Universal at `38553`, Acid/Unstoppable at
/// `38554`, ..., Energy at `38562`, matching `iprp_damagetype.2da` rows
/// 3 to 12).
const DAMAGE: u32 = 31385;
const DAMAGE_PHYSICAL: u32 = 38552;
const DAMAGE_TYPE_BASE: u32 = 38550;
const PHYSICAL_DAMAGE_BITS: u32 = 0b111;
const KNOWN_DAMAGE_BITS: u32 = 13;
/// The heading of a weapon's critical threat in its description, "Critical
/// Threat" in both games' talk tables.
const CRITICAL_THREAT: u32 = 38571;
/// The `itempropdef.2da` rows of Keen and Massive Criticals, the same in
/// both games.
const KEEN: u32 = 28;
const MASSIVE_CRITICALS: u32 = 49;

/// The headings of an item's requirements in both games' talk tables:
/// "Feats Required" in both games, and KOTOR 2's "Attributes Required",
/// "Gender Required", "Race Required" and "Useable By".
const FEATS_REQUIRED: u32 = 38536;
const ATTRIBUTES_REQUIRED: u32 = 117597;
const GENDER_REQUIRED: u32 = 47995;
const RACE_REQUIRED: u32 = 48013;
const USEABLE_BY: u32 = 48026;
/// KOTOR 2's "Minimum Strength", the first of six lines that go on to
/// "Minimum Charisma" in the order of the abilities' numbers.
const MINIMUM_ABILITY: u32 = 117591;
/// The `itempropdef.2da` rows of the use limitations an item's
/// requirements list: a feat (both games), and KOTOR 2's gender, race,
/// companion and attribute. Its stats leave these out.
const USE_LIMITATION_FEAT: usize = 57;
const USE_LIMITATION_GENDER: usize = 60;
const USE_LIMITATION_SUBRACE: usize = 61;
const USE_LIMITATION_PC: usize = 62;
const USE_LIMITATION_ATTRIBUTE: usize = 69;
/// The `iprp_costtable.2da` row of KOTOR 2's attribute minimums
/// (`iprp_attribcost.2da`), which the games read whatever the property's
/// own cost table.
const ATTRIBUTE_COSTS: usize = 26;
/// The `feat.2da` rows of the armour proficiencies (`rules::rows::feats`).
/// An armour's base item needs every one up to its own, and its
/// requirements name only the highest.
const ARMOUR_HEAVY: usize = 4;
const ARMOUR_LIGHT: usize = 5;
const ARMOUR_MEDIUM: usize = 6;
/// The `baseitems.2da` `itemtype`s whose descriptions list no requirements:
/// grenades (6), lightsaber crystals (46) and KOTOR 2's rockets (49).
const NO_REQUIREMENTS: [i64; 3] = [6, 46, 49];

/// A loaded texture.
pub struct Loaded {
    pub pixels: Pixels,
    pub additive: bool,
}

/// How an item shows: its name and its icon's texture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemLook {
    pub name: Vec<u8>,
    /// Its UTI's `Tag`, lowercase (what scripts find it by).
    pub tag: String,
    pub icon: String,
    /// Its value (`Cost`) and what it is (`DescIdentified`).
    pub cost: u32,
    pub description: Vec<u8>,
    /// What a character needs to use it, under a heading each
    /// (`requirements`), which its description lists before its stats.
    pub requirements: Vec<Requirements>,
    /// The requirements of an item whose own description lists none
    /// (`NO_REQUIREMENTS`), such as a lightsaber crystal's. The lightsaber
    /// it is fitted to lists them (`ItemLook::requirements_when_fitted`).
    /// Empty for every other item.
    pub unlisted_requirements: Vec<Requirements>,
    /// What it does, a line each (`stats`): its base damage or defence,
    /// then its properties, each in force or not by its upgrade
    /// (`ItemLook::in_force`).
    pub stats: Vec<Stat>,
    /// A weapon's critical threat, shown after its damage (`Critical`).
    pub critical: Option<Critical>,
    /// Its Keen and Massive Criticals properties, which change the critical
    /// threat of the weapon they are on or fitted to.
    pub edges: Vec<Edge>,
    /// The upgrades its template comes with fitted (`upgrade.2da` rows as
    /// bits; KOTOR's `Upgrades`).
    pub upgrades: u32,
    /// The `INVENTORY_SLOT_*` bits it may be worn in (its base item's
    /// `equipableslots`).
    pub slots: u32,
    pub kind: ItemKind,
    /// The `spells.2da` row its first Cast Spell property casts (what the
    /// HUD's item slots are by).
    pub casts: Option<u16>,
    /// What an upgrade bench takes it as, if it takes it.
    pub upgrade: Option<UpgradeKind>,
    /// Its base item (`baseitems.2da` row) and plot flag.
    pub base_item: u16,
    pub plot: bool,
}

/// A line of an item's stats, and the `upgrade.2da` row it comes with:
/// none, always in force; else only with that upgrade fitted (KOTOR's
/// lightsabers and upgradable gear list every crystal's and part's).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stat {
    pub upgrade: Option<u8>,
    pub line: Vec<u8>,
}

/// One heading of an item's requirements, such as "Feats Required", and a
/// line for each thing it requires. A line that comes from a property with
/// an `upgrade.2da` row counts only while that upgrade is fitted, as a
/// stat does.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Requirements {
    pub heading: Vec<u8>,
    pub lines: Vec<Stat>,
}

impl Requirements {
    /// The heading as both games write it with the upgrades `fitted`
    /// (bits): the heading and a colon on a line of their own, a line for
    /// each requirement in force, then an empty line. With no requirement
    /// in force it writes nothing.
    pub fn written(&self, fitted: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let lines = self
            .lines
            .iter()
            .filter(|line| line.upgrade.is_none_or(|row| fitted_row(fitted, row)));
        for line in lines {
            if out.is_empty() {
                out.extend_from_slice(&self.heading);
                out.extend_from_slice(b":\n");
            }
            out.extend_from_slice(&line.line);
            out.push(b'\n');
        }
        if !out.is_empty() {
            out.push(b'\n');
        }
        out
    }
}

/// An item's requirements `own` with those of the upgrades fitted to it
/// (`fitted`, KOTOR 2's upgrade items) added under the same headings. A
/// line already listed is not repeated, and the headings keep the games'
/// order (`order`, the headings as written). An upgrade's line that comes
/// with an `upgrade.2da` row of its own is left out, because a fitted
/// upgrade item has no upgrades fitted to it.
pub fn with_fitted_requirements<'a>(
    own: &[Requirements],
    fitted: impl IntoIterator<Item = &'a Requirements>,
    order: &[Vec<u8>],
) -> Vec<Requirements> {
    let mut out = own.to_vec();
    for section in fitted {
        let lines = section.lines.iter().filter(|line| line.upgrade.is_none());
        let at = match out.iter().position(|mine| mine.heading == section.heading) {
            Some(at) => at,
            None => {
                out.push(Requirements {
                    heading: section.heading.clone(),
                    lines: Vec::new(),
                });
                out.len() - 1
            }
        };
        for line in lines {
            if !out[at].lines.iter().any(|mine| mine.line == line.line) {
                out[at].lines.push(line.clone());
            }
        }
    }
    out.retain(|section| !section.lines.is_empty());
    let rank = |heading: &[u8]| {
        order
            .iter()
            .position(|known| known == heading)
            .unwrap_or(order.len())
    };
    out.sort_by_key(|section| rank(&section.heading));
    out
}

/// The `upgrade.2da` row an item property comes with (its `UpgradeType`),
/// if any.
fn upgrade_of(property: &fmt_odyssey::gff::GffStruct) -> Option<u8> {
    property
        .int("UpgradeType")
        .filter(|row| (0..64).contains(row))
        .map(|row| row as u8)
}

/// A feat's name as an item's requirements write it. Both games put " - "
/// in place of the first colon of a name such as "Armor Proficiency:
/// Heavy". They keep the space after the colon, so two spaces follow the
/// dash ("Armor Proficiency -  Heavy").
fn requirement_name(name: Vec<u8>) -> Vec<u8> {
    let Some(colon) = name.iter().position(|&byte| byte == b':') else {
        return name;
    };
    let mut out = name[..colon].to_vec();
    out.extend_from_slice(b" - ");
    out.extend_from_slice(&name[colon + 1..]);
    out
}

/// A weapon's critical threat as both games' item descriptions write it:
/// the heading "Critical Threat:" on its own line, then the lowest natural
/// roll that threatens a critical hit, "-20", and the multiplier
/// ("19-20,x2"). The damage that Massive Criticals adds to a critical hit
/// follows as "+min-max".
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Critical {
    pub heading: Vec<u8>,
    /// The base item's `critthreat`: how many of the highest rolls threaten.
    pub threat: i64,
    pub multiplier: i64,
}

/// A Keen property (`massive` none) or a Massive Criticals property (the
/// least and most damage it adds), and the `upgrade.2da` row it comes with.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Edge {
    pub upgrade: Option<u8>,
    pub massive: Option<(i64, i64)>,
}

impl Critical {
    /// The critical threat's text with `edges` in force. A Keen property
    /// multiplies the threat (`rules::items::properties::KEEN`), and the
    /// Massive Criticals properties' damage adds up.
    pub fn line<'a>(&self, edges: impl IntoIterator<Item = &'a Edge>) -> Vec<u8> {
        let (mut keen, mut low, mut high) = (false, 0, 0);
        for edge in edges {
            match edge.massive {
                None => keen = true,
                Some((min, max)) => {
                    low += min;
                    high += max;
                }
            }
        }
        let threat = if keen {
            self.threat * i64::from(rules::items::properties::KEEN)
        } else {
            self.threat
        };
        let mut line = self.heading.clone();
        line.extend_from_slice(b":\n");
        line.extend(format!("{}-20,x{}", 21 - threat, self.multiplier).into_bytes());
        if low != 0 || high != 0 {
            line.extend(format!(" +{low}-{high}").into_bytes());
        }
        line
    }
}

/// Whether the `upgrade.2da` row `row` is among the bits `fitted`.
pub fn fitted_row(fitted: u32, row: u8) -> bool {
    fitted
        .checked_shr(u32::from(row))
        .is_some_and(|bits| bits & 1 == 1)
}

impl ItemLook {
    /// What a character needs to use the item this upgrade is fitted to,
    /// listed or not in the upgrade's own description.
    pub fn requirements_when_fitted(&self) -> &[Requirements] {
        match self.requirements.is_empty() {
            true => &self.unlisted_requirements,
            false => &self.requirements,
        }
    }

    /// Its stats in force with the upgrades `fitted` (bits, as
    /// `sim::inventory::Item::upgrades`) besides its template's own, as
    /// `session::items` has them (`sim::inventory::has_upgrade`).
    pub fn in_force(&self, fitted: u32) -> impl Iterator<Item = &[u8]> {
        let fitted = fitted | self.upgrades;
        let has = move |row: u8| fitted_row(fitted, row);
        self.stats
            .iter()
            .filter(move |stat| stat.upgrade.is_none_or(has))
            .map(|stat| stat.line.as_slice())
    }
}

/// The hands' `INVENTORY_SLOT_*` bits; a creature's own.
const HANDS: u32 = asset_odyssey::item::HAND_SLOTS;
const CREATURE: u32 = asset_odyssey::item::CREATURE_SLOTS;

/// The install the screens' layouts and art come from (`skin`).
struct Skin {
    game: Game,
    resolver: Resolver,
    tlk: Option<Arc<Tlk>>,
    /// The code page its talk table is written in.
    code_page: CodePage,
}

/// One font sheet of an install (`GuiAssets::font_sheets`).
#[derive(Debug, Clone, PartialEq)]
pub struct FontSheet {
    pub file: String,
    /// A glyph's height on the sheet, in its pixels.
    pub height: f32,
    /// How many glyphs have a size.
    pub glyphs: usize,
    /// Why it draws nothing, if it draws nothing.
    pub draws: Result<(), String>,
}

pub struct GuiAssets {
    pub game: Game,
    /// What the datapad keeps of its body while the options pages are open
    /// during play (`components::datapad::Cache`).
    datapad: crate::components::datapad::Cache,
    skin: Option<Skin>,
    /// The install's files, its resolver without a module, and the module
    /// whose own files count too.
    index: Arc<DirIndex>,
    base: Resolver,
    module: Option<String>,
    /// The files of the modules that the player may enter next
    /// (`expect_modules`).
    next: BTreeMap<String, JoinHandle<Result<Resolver, ResolveError>>>,
    /// Items looked up so far, by template.
    items: BTreeMap<String, Option<ItemLook>>,
    /// What fills an item's name and description in (`fill_items`), and
    /// the key it was set with.
    item_words: Option<(String, ItemWords)>,
    /// A number no other assets of this process have had, given anew when
    /// what an item reads as may have changed (`item_stamp`).
    item_stamp: u64,
    /// The module whose own archives hold each item template the shared
    /// data lacks (`Resolver::module_owners`), listed at the first ask.
    item_owners: Option<BTreeMap<String, String>>,
    /// The module whose own archives hold each creature template the shared
    /// data lacks (`Resolver::module_owners`), listed at the first ask.
    creature_owners: Option<BTreeMap<String, String>>,
    /// Templates' names looked up so far, by resref and type.
    template_names: BTreeMap<(String, ResType), Option<Vec<u8>>>,
    /// Placeable templates looked up so far: whether their appearance's
    /// `placeables.2da` row is searched (`UseSearch`, `searched`).
    searched: BTreeMap<String, bool>,
    /// Creatures' `portraits.2da` rows looked up so far, by template.
    portraits: BTreeMap<String, Option<usize>>,
    /// The 3D views screens asked for, by id from `TextureId::SCENES`.
    scenes: Vec<SceneView>,
    /// 2DAs read so far, by name.
    tables: asset_odyssey::tables::Tables,
    resolver: Resolver,
    tlk: Option<Arc<Tlk>>,
    /// The code page the campaign's talk table is written in.
    code_page: CodePage,
    /// By id less one (0 is white); `None` once released.
    loaded: Vec<Option<Loaded>>,
    /// How many times a module's own art was released (`enter_module`).
    released: u32,
    names: BTreeMap<(Source, &'static str, bool, String), Option<TextureId>>,
    fonts: BTreeMap<FontKey, Option<LoadedFont>>,
    /// Fonts at the sizing's text size when it is not 1, by the size's
    /// bits. The unscaled ones are `fonts`.
    scaled_fonts: BTreeMap<(FontKey, u32), Option<LoadedFont>>,
    /// What `font_fault` found, by the source, the font and the sheets'
    /// letter.
    font_faults: std::sync::Mutex<BTreeMap<FontFaultKey, Option<String>>>,
    /// How large text and borders are drawn now (`Textures::set_sizing`).
    sizing: Sizing,
    /// Whether kjk's overrides of KOTOR's layouts are applied
    /// (`layout_files`).
    overrides: bool,
    /// Active runtime UI design tokens, layered from enabled mods'
    /// `ui/tokens.json` over embedded defaults.
    tokens: Arc<crate::tokens::UiTokens>,
    /// Last-mod-wins token conflict diagnostics collected when layering tokens.
    token_diagnostics: Vec<crate::tokens::TokenDiagnostic>,
    /// Active profile digest used to detect profile switches within the same
    /// campaign (`set_profile`).
    profile_digest: Option<[u8; 32]>,
    /// Overlay paths and file content stamps for `self.base` and `self.skin`.
    base_overlay_stamp: OverlayStamp,
    skin_overlay_stamp: Option<OverlayStamp>,
    /// Monotonically incremented whenever active tokens/profile/overlays change
    /// so cached screens and HUD layouts rebuild cleanly.
    layout_generation: u64,
    /// Layout field conflicts recorded while layering VFS mod `ui/*.toml`.
    layout_conflicts: std::sync::Mutex<Vec<layout_files::LayoutConflict>>,
    /// Isolated layout errors recorded while layering VFS mod `ui/*.toml`.
    layout_errors: std::sync::Mutex<Vec<layout_files::LayoutError>>,
    /// Errors reported while loading mod `ui/tokens.json` overlays.
    token_errors: Vec<String>,
    /// Warnings reported while validating mod tokens (for example missing fonts).
    token_warnings: Vec<String>,
    /// The saves' folder, which each save's screenshot is read from
    /// (`SHOT_PREFIX`). The game sets it.
    shots: Option<std::path::PathBuf>,
    /// Pictures the game gives by name, drawn as they are: the screenshot
    /// taken as the screens opened in play (`put_picture`).
    pictures: BTreeMap<String, crate::icons::Drawn>,
    /// Deduplication set so every mod UI error or conflict is logged once per load.
    logged_warnings: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// Built-in UI surfaces replaced by enabled mods (for example `ui.hud`,
    /// `ui.dialog`), mapping each replaced [`Surface`] to the mod IDs in load
    /// order.
    replaced_surfaces: BTreeMap<Surface, Vec<String>>,
    /// Built-in UI layers (tokens and per-game layout patches) supplied by
    /// compiled-in combat modes rather than a profile's file overlay.
    builtin_ui_layers: Vec<BuiltinUiLayer>,
    /// Whether runtime tokens were modified by a VFS mod overlay or explicit
    /// `set_tokens` call (distinct from `builtin_ui_layers`).
    has_mod_tokens: bool,
}

/// Built-in UI data (tokens and per-game layout patches) provided by a
/// compiled-in combat mode without a profile overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinUiLayer {
    /// Mode identifier owning this UI layer.
    pub mod_id: String,
    /// Optional partial `tokens.json` override applied before VFS mod overlays.
    pub tokens_json: Option<&'static str>,
    /// Layout patches `(layout_name_lowercase, k1_toml, tsl_toml)` applied
    /// before VFS mod `ui/<name>.toml` overlays.
    pub layout_patches: Vec<(&'static str, &'static str, &'static str)>,
}

type LoadedFont = (TextureId, Arc<Font>);
/// Snapshot of overlay names, file paths, sizes, mtimes, and UI file content
/// hashes so `GuiAssets::set_profile` detects path changes and on-disk edits
/// even when overlay names and `profile_digest` stay identical.
type OverlayStamp = Vec<(String, Vec<(std::path::PathBuf, u64, Option<u128>, u64)>)>;

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn overlay_stamp(resolver: &Resolver) -> OverlayStamp {
    resolver
        .overlay_dirs
        .iter()
        .map(|(name, index)| {
            let files = index
                .iter_with_meta()
                .map(|(rel, path, size, modified)| {
                    let content_hash = if rel.starts_with("ui/") {
                        std::fs::read(path).map_or(0, |bytes| hash_bytes(&bytes))
                    } else {
                        0
                    };
                    (path.to_path_buf(), size, modified, content_hash)
                })
                .collect();
            (name.clone(), files)
        })
        .collect()
}
/// A font as `font_fault` checks it: where from, the game owning that side,
/// its name and the sheets' letter.
type FontFaultKey = (Source, &'static str, String, Option<char>);

/// A font as asked for: where it is read, the game that side's art comes
/// from, whether it is recoloured, its name as written (lower case,
/// `font_alias`ed), and the letter put after it (`font_file`).
type FontKey = (Source, &'static str, bool, String, Option<char>);

/// The console's font, whose name KOTOR 2 reads as written whatever the
/// window (`font_file`).
const CONSOLE_FONT: &str = "fnt_console";

/// The font sheet KOTOR 2 reads for the font `name` (lower case). It puts
/// `suffix` after the name, "a" or "b" (`SmallFonts::suffix`), and reads
/// that sheet if it `exists`. Otherwise, and always for the console's font,
/// it reads the name as written. KOTOR 2's own data has "b" sheets for
/// most fonts and almost no "a" sheets.
pub fn font_file(name: &str, suffix: Option<char>, exists: impl Fn(&str) -> bool) -> String {
    suffix
        .filter(|_| name != CONSOLE_FONT)
        .map(|letter| format!("{name}{letter}"))
        .filter(|file| exists(file))
        .unwrap_or_else(|| name.to_string())
}

/// What turns an item's name or description, as the game's bytes, into
/// the words the screens show. The game fills the player's tokens in them,
/// as it fills a line of dialogue: TSL's "<FullName>'s Starport Visa" shows
/// the player's name.
pub type ItemWords = Arc<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

/// The code page `talk` is written in; Western without a talk table.
fn code_page(talk: Option<&Tlk>) -> CodePage {
    talk.map_or(CodePage::Western, CodePage::of)
}

/// A font name some layouts use for another (both references alias it).
fn font_alias(name: &str) -> &str {
    if name == crate::paint::NUMBER_FONT {
        "fnt_d16x16b"
    } else {
        name
    }
}

/// The next `GuiAssets::item_stamp`. Each is given once in a process, so
/// new assets put in the place of others never have a number of theirs.
fn next_item_stamp() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl GuiAssets {
    pub fn open(discovery: &Discovery, game: Game) -> Result<GuiAssets, String> {
        let install = discovery.get(game).ok_or(format!(
            "{}: not found (set {})",
            game.key(),
            game.env_var()
        ))?;
        let index = DirIndex::of_install(install).map_err(|error| error.to_string())?;
        let base = Resolver::base(game, &index, TextureQuality::High)
            .map_err(|error| error.to_string())?;
        Ok(GuiAssets::with(game, Arc::new(index), base))
    }

    /// The assets of an install already open: its files and its resolver
    /// without a module (whose talk table they share).
    pub fn with(game: Game, index: Arc<DirIndex>, base: Resolver) -> GuiAssets {
        let tlk = base.talk.get();
        let code_page = code_page(tlk.as_deref());
        let base_overlay_stamp = overlay_stamp(&base);
        let mut assets = GuiAssets {
            game,
            skin: None,
            index,
            module: None,
            next: BTreeMap::new(),
            items: BTreeMap::new(),
            item_words: None,
            item_stamp: next_item_stamp(),
            item_owners: None,
            creature_owners: None,
            template_names: BTreeMap::new(),
            searched: BTreeMap::new(),
            portraits: BTreeMap::new(),
            scenes: Vec::new(),
            tables: asset_odyssey::tables::Tables::default(),
            resolver: base.clone(),
            tlk,
            code_page,
            base,
            loaded: Vec::new(),
            released: 0,
            names: BTreeMap::new(),
            fonts: BTreeMap::new(),
            scaled_fonts: BTreeMap::new(),
            font_faults: Default::default(),
            sizing: Sizing::default(),
            overrides: false,
            datapad: crate::components::datapad::Cache::default(),
            tokens: Arc::clone(crate::tokens::UiTokens::embedded()),
            token_diagnostics: Vec::new(),
            profile_digest: None,
            base_overlay_stamp,
            skin_overlay_stamp: None,
            layout_generation: 0,
            layout_conflicts: Default::default(),
            layout_errors: Default::default(),
            token_errors: Vec::new(),
            token_warnings: Vec::new(),
            shots: None,
            pictures: BTreeMap::new(),
            logged_warnings: Default::default(),
            replaced_surfaces: BTreeMap::new(),
            builtin_ui_layers: Vec::new(),
            has_mod_tokens: false,
        };
        assets.load_mod_tokens();
        assets
    }

    /// Logs `message` at warning level once per asset/profile load.
    pub(crate) fn warn_once(&self, message: &str) {
        let mut seen = self
            .logged_warnings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if seen.insert(message.to_string()) {
            tracing::warn!(target: "ui", "{message}");
        }
    }

    /// Loads mod `ui/tokens.json` overlays, logs every parse error and token
    /// conflict once, and validates every mod font token against the active
    /// resolver so a missing mod font falls back to the default font instead
    /// of blocking Options or `kjk:` screens from opening.
    fn load_mod_tokens(&mut self) {
        let overlay_resolver = if !self.base.overlay_dirs.is_empty() {
            &self.base
        } else if let Some(skin) = &self.skin {
            &skin.resolver
        } else {
            &self.base
        };
        let builtin_tokens: Vec<(&str, &str)> = self
            .builtin_ui_layers
            .iter()
            .filter_map(|layer| Some((layer.mod_id.as_str(), layer.tokens_json?)))
            .collect();
        let crate::tokens::LayeredTokens {
            tokens,
            owners,
            diagnostics,
            errors,
            from_vfs,
        } = crate::tokens::UiTokens::layer_from_vfs_with_builtins(
            overlay_resolver,
            &builtin_tokens,
        );
        for err in &errors {
            self.warn_once(&format!("mod UI tokens error: {err}"));
        }
        for diag in &diagnostics {
            self.warn_once(&format!(
                "mod UI token conflict on `{}`: {}/ui/tokens.json overrides {}/ui/tokens.json",
                diag.token, diag.winner_mod, diag.earlier_mod
            ));
        }

        let embedded = crate::tokens::UiTokens::embedded();
        let default_font = embedded
            .fonts
            .get("font.body")
            .map(String::as_str)
            .unwrap_or("dialogfont16x16");
        let mut updated: Option<crate::tokens::UiTokens> = None;
        let mut token_warnings = Vec::new();
        for (token_key, mod_id) in &owners {
            if !token_key.starts_with("font.") {
                continue;
            }
            let Some(font_name) = tokens.fonts.get(token_key) else {
                continue;
            };
            if let Some(why) = self.font_fault(Source::Skin, font_name) {
                let fallback = embedded
                    .fonts
                    .get(token_key)
                    .map(String::as_str)
                    .unwrap_or(default_font);
                let merged = updated.get_or_insert_with(|| tokens.as_ref().clone());
                merged.fonts.insert(token_key.clone(), fallback.to_string());
                match embedded.font_sizes.get(token_key).copied() {
                    Some(size) => {
                        merged.font_sizes.insert(token_key.clone(), size);
                    }
                    None => {
                        merged.font_sizes.remove(token_key);
                    }
                }
                let msg = format!(
                    "{mod_id}/ui/tokens.json: font token `{token_key}` names `{font_name}` ({why}); falling back to `{fallback}`"
                );
                self.warn_once(&msg);
                token_warnings.push(msg);
            }
        }

        self.tokens = match updated {
            Some(fixed) => Arc::new(fixed),
            None => tokens,
        };
        self.has_mod_tokens = from_vfs;
        self.token_diagnostics = diagnostics;
        self.token_errors = errors;
        self.token_warnings = token_warnings;
    }

    /// Installs built-in UI layers (tokens and per-game layout patches) from
    /// compiled-in combat modes. Rebuilds tokens and bumps `layout_generation`
    /// when the layer list changes.
    pub fn set_builtin_ui_layers(&mut self, layers: Vec<BuiltinUiLayer>) -> bool {
        if self.builtin_ui_layers == layers {
            return false;
        }
        self.builtin_ui_layers = layers;
        self.load_mod_tokens();
        self.layout_generation = self.layout_generation.wrapping_add(1);
        true
    }

    /// Active runtime UI design tokens for this asset store.
    pub fn tokens(&self) -> &crate::tokens::UiTokens {
        &self.tokens
    }

    /// Replaces the active runtime UI tokens and bumps `layout_generation`.
    pub fn set_tokens(&mut self, tokens: Arc<crate::tokens::UiTokens>) {
        self.has_mod_tokens = !Arc::ptr_eq(&tokens, crate::tokens::UiTokens::embedded());
        self.tokens = tokens;
        self.layout_generation = self.layout_generation.wrapping_add(1);
    }

    /// Active token override conflict diagnostics.
    pub fn token_diagnostics(&self) -> &[crate::tokens::TokenDiagnostic] {
        &self.token_diagnostics
    }

    /// Errors encountered while reading or parsing mod `ui/tokens.json` overlays.
    pub fn token_errors(&self) -> &[String] {
        &self.token_errors
    }

    /// Warnings emitted while validating mod UI tokens (such as missing mod fonts).
    pub fn token_warnings(&self) -> &[String] {
        &self.token_warnings
    }

    /// Monotonic generation bumped on profile or token reloads.
    pub fn layout_generation(&self) -> u64 {
        self.layout_generation
    }

    /// Whether an active mod declares `replaces` for `surface`.
    pub fn replaces(&self, surface: Surface) -> bool {
        self.replaced_surfaces
            .get(&surface)
            .is_some_and(|list| !list.is_empty())
    }

    /// Sets the list of active mods declaring `replaces` for `surface` in load
    /// order, recording a layout conflict when more than one mod replaces the
    /// same surface.
    pub fn set_surface_replacers(&mut self, surface: Surface, replacers: &[String]) {
        let was = self.replaces(surface);
        let now = !replacers.is_empty();
        if now {
            self.replaced_surfaces.insert(surface, replacers.to_vec());
        } else {
            self.replaced_surfaces.remove(&surface);
        }
        if was != now {
            self.layout_generation = self.layout_generation.wrapping_add(1);
        }
        if let Some((winner, earlier)) = replacers.split_last() {
            for prev in earlier {
                if prev != winner {
                    self.record_layout_conflict(layout_files::LayoutConflict {
                        layout: surface.layout_name().to_string(),
                        tag: "*".to_string(),
                        field: "replaces".to_string(),
                        earlier_mod: prev.clone(),
                        winner_mod: winner.clone(),
                    });
                }
            }
        }
    }

    /// Whether an active mod declares `replaces = ["ui.hud"]`.
    pub fn replaces_hud(&self) -> bool {
        self.replaces(Surface::Hud)
    }

    /// Sets whether an active mod replaces the stock HUD with `ui/hud.toml`.
    pub fn set_replaces_hud(&mut self, replaces: bool) {
        if replaces {
            if !self.replaces(Surface::Hud) {
                self.replaced_surfaces
                    .insert(Surface::Hud, vec!["<hud>".to_string()]);
                self.layout_generation = self.layout_generation.wrapping_add(1);
            }
        } else if self.replaced_surfaces.remove(&Surface::Hud).is_some() {
            self.layout_generation = self.layout_generation.wrapping_add(1);
        }
    }

    /// Sets the list of active mods declaring `replaces = ["ui.hud"]` in load
    /// order. Enables replacement HUD mode when non-empty and records a layout
    /// conflict when more than one mod replaces the HUD.
    pub fn set_hud_replacers(&mut self, replacers: &[String]) {
        self.set_surface_replacers(Surface::Hud, replacers);
    }

    /// Active profile digest, if set via [`Self::set_profile`].
    pub fn profile_digest(&self) -> Option<[u8; 32]> {
        self.profile_digest
    }

    /// True when any sim or client-only profile state (overlays, custom tokens,
    /// replaced surfaces, or a profile digest) is currently mounted on this asset
    /// store.
    pub fn has_active_profile(&self) -> bool {
        self.profile_digest.is_some()
            || !self.base.overlay_dirs.is_empty()
            || self
                .skin
                .as_ref()
                .is_some_and(|skin| !skin.resolver.overlay_dirs.is_empty())
            || !self.replaced_surfaces.is_empty()
            || self.has_mod_tokens
    }

    /// Snapshot of field-level mod layout conflicts encountered so far.
    pub fn layout_conflicts(&self) -> Vec<layout_files::LayoutConflict> {
        self.layout_conflicts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Snapshot of isolated mod layout errors encountered so far.
    pub fn layout_errors(&self) -> Vec<layout_files::LayoutError> {
        self.layout_errors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The screens moved to `game`'s layouts and art (`skin`), read with
    /// its resolver without a module (and its talk table).
    pub fn with_skin(mut self, game: Game, base: Resolver) -> GuiAssets {
        let skin_resolver = base;
        self.skin_overlay_stamp = Some(overlay_stamp(&skin_resolver));
        self.skin = Some(Skin {
            game,
            code_page: code_page(skin_resolver.talk.get().as_deref()),
            tlk: skin_resolver.talk.get(),
            resolver: skin_resolver,
        });
        if let Ok(mut f) = self.font_faults.lock() {
            f.clear();
        }
        self.load_mod_tokens();
        self
    }

    /// Explicit profile reload entry point: updates campaign and
    /// skin resolvers, rebuilds runtime `UiTokens`, drops cached textures and
    /// tables, and bumps `layout_generation` whenever the active profile digest
    /// or campaign game changes. Returns `true` when anything changed.
    pub fn set_profile(
        &mut self,
        game: Game,
        index: Arc<DirIndex>,
        base: Resolver,
        skin_base: Option<Resolver>,
        profile_digest: Option<[u8; 32]>,
    ) -> bool {
        let new_base_stamp = overlay_stamp(&base);
        let new_skin_stamp = skin_base.as_ref().map(overlay_stamp);
        let skin_unchanged = match (&new_skin_stamp, &self.skin_overlay_stamp) {
            (Some(new_s), Some(old_s)) => new_s == old_s,
            (None, _) => true,
            (Some(_), None) => false,
        };
        if game == self.game
            && profile_digest == self.profile_digest
            && new_base_stamp == self.base_overlay_stamp
            && skin_unchanged
        {
            return false;
        }
        self.game = game;
        self.profile_digest = profile_digest;
        self.base_overlay_stamp = new_base_stamp;
        self.index = index;
        self.tlk = base.talk.get();
        self.code_page = code_page(self.tlk.as_deref());
        self.resolver = base.clone();
        self.base = base;
        self.next.clear();
        if let Some(skin_resolver) = skin_base {
            self.skin_overlay_stamp = new_skin_stamp;
            let skin_game = self
                .skin
                .as_ref()
                .map_or(Game::Kotor2, |existing| existing.game);
            self.skin = Some(Skin {
                game: skin_game,
                code_page: code_page(skin_resolver.talk.get().as_deref()),
                tlk: skin_resolver.talk.get(),
                resolver: skin_resolver,
            });
        }
        self.module = None;
        self.items.clear();
        self.item_stamp = next_item_stamp();
        self.item_owners = None;
        self.creature_owners = None;
        self.template_names.clear();
        self.searched.clear();
        self.portraits.clear();
        self.names.clear();
        self.fonts.clear();
        self.scaled_fonts.clear();
        for slot in &mut self.loaded {
            *slot = None;
        }
        self.released = self.released.wrapping_add(1);
        if let Ok(mut f) = self.font_faults.lock() {
            f.clear();
        }
        if let Ok(mut c) = self.layout_conflicts.lock() {
            c.clear();
        }
        if let Ok(mut e) = self.layout_errors.lock() {
            e.clear();
        }
        if let Ok(mut w) = self.logged_warnings.lock() {
            w.clear();
        }
        self.tables = asset_odyssey::tables::Tables::default();
        self.load_mod_tokens();
        self.layout_generation = self.layout_generation.wrapping_add(1);
        true
    }

    /// The campaign the screens read moved to `game`'s install (its files
    /// and its resolver without a module): its tables, talk table, items
    /// and art from now on (the menu's New Game of TSL, a TSL session); the
    /// skin stays. Nothing changes when it is the campaign already.
    pub fn set_campaign(&mut self, game: Game, index: Arc<DirIndex>, base: Resolver) {
        if game == self.game {
            return;
        }
        self.game = game;
        self.index = index;
        self.tlk = base.talk.get();
        self.code_page = code_page(self.tlk.as_deref());
        self.resolver = base.clone();
        self.base = base;
        self.next.clear();
        self.module = None;
        self.items.clear();
        self.item_stamp = next_item_stamp();
        self.item_owners = None;
        self.creature_owners = None;
        self.template_names.clear();
        self.searched.clear();
        self.portraits.clear();
        self.tables = asset_odyssey::tables::Tables::default();
        if !self.builtin_ui_layers.is_empty() {
            self.layout_generation = self.layout_generation.wrapping_add(1);
        }
        // Art and fonts stay cached by the game they come from and whether
        // they are recoloured, so switching between KOTOR 1 and KOTOR 2 on
        // the main menu reads nothing from disk and uploads nothing again.
    }

    /// The game key that owns textures read from `side`.
    fn owner_key(&self, side: Source) -> &'static str {
        match side {
            Source::Skin => self.skin_game().key(),
            Source::Campaign => self.game.key(),
        }
    }

    /// The font `name` as asked for from `source` now.
    /// Where a font is read. A KOTOR 2 layout's fonts come from KOTOR 2,
    /// unless the two installs write different code pages: a Russian KOTOR
    /// 1 drawn with an English KOTOR 2's fonts would show its Cyrillic
    /// letters as accented Latin ones. Then the campaign's fonts draw every
    /// screen, as its text is most of what the screens show.
    fn font_side(&self, source: Source) -> Source {
        match &self.skin {
            Some(skin) if skin.code_page != self.code_page => Source::Campaign,
            _ => self.side(source),
        }
    }

    fn font_key(&self, source: Source, name: &str) -> FontKey {
        let side = self.font_side(source);
        (
            side,
            self.owner_key(side),
            self.recoloured(side),
            font_alias(&name.to_ascii_lowercase()).to_string(),
            self.sizing.suffix,
        )
    }

    /// A font at its own size, read once: the sheet KOTOR 2 reads for its
    /// name (`font_file`).
    fn own_font(&mut self, source: Source, name: &str) -> Option<LoadedFont> {
        let key = self.font_key(source, name);
        if let Some(known) = self.fonts.get(&key) {
            return known.clone();
        }
        // A font the campaign lacks is read from the layout's own install.
        let own = self.side(source);
        let font = self
            .read_font(key.0, &key.3, key.4)
            .or_else(|| (own != key.0).then(|| self.read_font(own, &key.3, key.4))?);
        self.fonts.insert(key, font.clone());
        font
    }

    fn read_font_sheet(&self, source: Source, file: &str) -> Option<(Loaded, Font)> {
        let (loaded, txi) = self.decode(source, file, true)?;
        let font = Font::from_txi(file, &txi, loaded.pixels.width, loaded.pixels.height).ok()?;
        Some((loaded, font))
    }

    fn read_font(
        &mut self,
        source: Source,
        name: &str,
        suffix: Option<char>,
    ) -> Option<LoadedFont> {
        let exists = |file: &str| {
            self.resolver_of(source)
                .find_any(file, &[ResType::TPC, ResType::TGA])
                .is_some()
        };
        let file = font_file(name, suffix, exists);
        let (mut loaded, mut font) = self.read_font_sheet(source, &file)?;
        // TSL's unsuffixed `dialogfont10x10` (256 × 128) has no `"a"` sheet
        // and draws the same placeholder box for every byte 0x80..=0xFF. When
        // Small Fonts or a narrow window picks such a sheet, fall back to its
        // `"b"` sheet so Russian and Western names keep their letters.
        if name != CONSOLE_FONT && !has_upper_glyphs(&font, &loaded.pixels) {
            let large = format!("{name}b");
            if file != large
                && exists(&large)
                && let Some((fallback_loaded, fallback_font)) = self.read_font_sheet(source, &large)
                && has_upper_glyphs(&fallback_font, &fallback_loaded.pixels)
            {
                loaded = fallback_loaded;
                font = fallback_font;
            }
        }
        self.loaded.push(Some(loaded));
        let id = TextureId(self.loaded.len() as u32);
        Some((id, Arc::new(font)))
    }

    /// Why the font `name`, as a layout writes it, draws nothing when read
    /// from `source` at the sheets the sizing reads (`font_file`), or `None`
    /// when it draws.
    pub fn font_fault(&self, source: Source, name: &str) -> Option<String> {
        let side = self.font_side(source);
        let key = (
            side,
            self.owner_key(side),
            name.to_ascii_lowercase(),
            self.sizing.suffix,
        );
        let mut known =
            (self.font_faults.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(fault) = known.get(&key) {
            return fault.clone();
        }
        let fault = self.find_font_fault(source, name);
        known.insert(key, fault.clone());
        fault
    }

    fn find_font_fault(&self, source: Source, name: &str) -> Option<String> {
        let name = font_alias(&name.to_ascii_lowercase()).to_string();
        // A font the campaign lacks is read from the layout's own install,
        // as `own_font` reads it.
        let (side, own) = (self.font_side(source), self.side(source));
        let sheet_of = |side: Source| {
            let resolver = self.resolver_of(side);
            let exists = |file: &str| {
                resolver
                    .find_any(file, &[ResType::TPC, ResType::TGA])
                    .is_some()
            };
            let file = font_file(&name, self.sizing.suffix, exists);
            let sheet = self.font_sheet(side, &file);
            (file, sheet)
        };
        let (mut file, mut sheet) = sheet_of(side);
        if sheet.draws.is_err() && own != side {
            (file, sheet) = sheet_of(own);
        }
        match sheet.draws {
            Ok(()) => None,
            Err(why) if file == name => Some(format!("font {name}: {why}")),
            Err(why) => Some(format!("font {name} (its sheet {file}): {why}")),
        }
    }

    /// The font sheet `file` of `source`: its size, and whether it draws.
    pub fn font_sheet(&self, source: Source, file: &str) -> FontSheet {
        let mut sheet = FontSheet {
            file: file.to_string(),
            height: 0.0,
            glyphs: 0,
            draws: Ok(()),
        };
        let Some((texture, txi, _)) = self.read(source, file) else {
            sheet.draws = Err("no such texture".into());
            return sheet;
        };
        let (width, height) = (texture.width() as u32, texture.height() as u32);
        let font = match Font::from_txi(file, &txi, width, height) {
            Ok(font) => font,
            Err(error) => {
                sheet.draws = Err(format!("its glyph table is not read ({error:?})"));
                return sheet;
            }
        };
        sheet.height = font.height;
        sheet.glyphs = (font.glyphs.iter())
            .filter(|glyph| glyph.width > 0.0 && glyph.height > 0.0)
            .count();
        let inked = texture
            .rgba(0, 0)
            .is_some_and(|rgba| rgba.as_chunks::<4>().0.iter().any(|texel| texel[3] > 8));
        sheet.draws = if sheet.glyphs == 0 {
            Err("its glyphs have no size".into())
        } else if !inked {
            Err("its sheet is clear, so every glyph is invisible".into())
        } else {
            Ok(())
        };
        sheet
    }

    /// Every font sheet of `source`'s install: the textures with a glyph
    /// table whose names are a font's (`dialogfont`, `fnt_`, `font` in the
    /// name).
    pub fn font_sheets(&self, source: Source) -> Vec<FontSheet> {
        let side = self.font_side(source);
        let resolver = self.resolver_of(side);
        let mut files: Vec<String> = [ResType::TPC, ResType::TGA]
            .into_iter()
            .flat_map(|restype| resolver.names(restype))
            .map(|name| name.to_ascii_lowercase())
            .filter(|name| name.starts_with("fnt_") || name.contains("font"))
            .collect();
        files.sort();
        files.dedup();
        files
            .iter()
            .map(|file| self.font_sheet(side, file))
            .filter(|sheet| {
                !sheet
                    .draws
                    .as_ref()
                    .is_err_and(|why| why.contains("glyph table"))
            })
            .collect()
    }

    /// The game the screens' layouts and art come from.
    fn skin_game(&self) -> Game {
        self.skin.as_ref().map_or(self.game, |skin| skin.game)
    }

    /// The skin when there is one, else the campaign.
    fn side(&self, source: Source) -> Source {
        if self.skin.is_some() {
            source
        } else {
            Source::Campaign
        }
    }

    fn resolver_of(&self, source: Source) -> &Resolver {
        match (source, &self.skin) {
            (Source::Skin, Some(skin)) => &skin.resolver,
            _ => &self.resolver,
        }
    }

    /// The layout a screen named `name` draws: the skin's in its place, but
    /// for one of the campaign's own world (`skin::own`), which a KOTOR 2
    /// campaign names as KOTOR 2 does (`skin::moved`).
    pub fn screen_layout(&self, name: &str) -> Result<(Gui, Source), String> {
        self.placed_screen_layout(name)
            .map(|(gui, source, _)| (gui, source))
    }

    /// `screen_layout`, with where a standalone layout is placed in the
    /// window when its file says (`layout_files::Dock`).
    pub fn placed_screen_layout(
        &self,
        name: &str,
    ) -> Result<(Gui, Source, Option<layout_files::Dock>), String> {
        if let Some(id) = name.strip_prefix(screen_files::PREFIX) {
            let gui = self.mod_screen_layout(id)?;
            return Ok((gui, Source::Skin, None));
        }
        if let Some(read) = layout_files::standalone_text(name) {
            let (gui, dock) = self.standalone_layout(read?)?;
            return Ok((gui, Source::Skin, dock));
        }
        if skin::own(name) {
            let mut gui = GuiAssets::layout(self, &self.own_layout_name(name))?;
            self.override_layout(name, &mut gui)?;
            return Ok((gui, Source::Campaign, None));
        }
        let mut gui = self.skin_layout(name)?;
        self.override_layout(name, &mut gui)?;
        Ok((gui, Source::Skin, None))
    }

    /// The screens of the mods (`ui/screens/<name>.toml`), in the order of
    /// the mods. A file with a fault is left out, and `layout_errors` tells
    /// of it.
    pub fn mod_screens(&self) -> Vec<screen_files::ScreenFile> {
        let mut found = Vec::new();
        for layer in &self.base.mod_layers {
            let mut names: Vec<String> = (layer.files().iter())
                .filter_map(|(path, _, _)| screen_files::name_of_file(path))
                .map(str::to_string)
                .collect();
            names.sort();
            for name in names {
                let read = self.read_mod_screen(layer, &name);
                match read {
                    Ok(screen) => found.push(screen),
                    Err(message) => self.record_layout_error(layout_files::LayoutError {
                        mod_id: layer.name().to_string(),
                        file: format!("{}/{}{name}.toml", layer.name(), screen_files::FOLDER),
                        control: None,
                        message,
                    }),
                }
            }
        }
        found
    }

    fn read_mod_screen(
        &self,
        layer: &vfs::mod_layer::ModLayer,
        name: &str,
    ) -> Result<screen_files::ScreenFile, String> {
        let owner = layer.name();
        let file = format!("{}{name}.toml", screen_files::FOLDER);
        let label = format!("{owner}/{file}");
        let (entry, _) = (layer.get(&file)).ok_or_else(|| format!("{label}: no such file"))?;
        let bytes = entry.read().map_err(|why| format!("{label}: {why}"))?;
        let text = String::from_utf8(bytes).map_err(|why| format!("{label}: {why}"))?;
        let tokens = self.tokens.as_layout_tokens();
        screen_files::parse((owner, name), &label, &text, &tokens)
    }

    /// The layout of the screen `id` of a mod, such as `my-mod:market`.
    fn mod_screen_layout(&self, id: &str) -> Result<Gui, String> {
        let (owner, name) = id.split_once(':').ok_or("the screen has no mod")?;
        let mut layers = self.base.mod_layers.iter();
        let layer = (layers.find(|layer| layer.name() == owner))
            .ok_or_else(|| format!("the mod {owner:?} is not on"))?;
        let screen = self.read_mod_screen(layer, name)?;
        let label = format!("{owner}/{}{name}.toml", screen_files::FOLDER);
        let tokens = self.tokens.as_layout_tokens();
        let gui = layout_files::standalone_gui(&label, &screen.layout, &tokens, &mut |part| {
            self.skin_layout(part)
        })?;
        self.check_fonts(&label, &gui, &tokens, None)?;
        Ok(gui)
    }

    /// Whether kjk's overrides of KOTOR's layouts are applied from now on.
    /// Whether that changed anything.
    pub fn set_overrides(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.overrides, on) != on
    }

    /// Whether kjk's overrides of KOTOR's layouts are applied.
    pub fn overrides(&self) -> bool {
        self.overrides
    }

    /// Collects all enabled mod `ui/<name>.toml` layers from the active
    /// resolver's virtual overlay directories in ascending precedence.
    fn mod_layout_layers(&self, name: &str) -> Vec<(String, std::path::PathBuf)> {
        let rel = format!("ui/{}.toml", name.to_ascii_lowercase());
        let mut out = Vec::new();
        let overlays = if !self.base.overlay_dirs.is_empty() {
            &self.base.overlay_dirs
        } else if let Some(skin) = &self.skin {
            &skin.resolver.overlay_dirs
        } else {
            return out;
        };
        for (mod_id, index) in overlays {
            if let Some(path) = index.get(&rel) {
                out.push((mod_id.clone(), path.to_path_buf()));
            }
        }
        out
    }

    /// Single load-time resolver that parses every enabled mod's
    /// `ui/<name>.toml` once and partitions them by parsed file kind
    /// (`File::Standalone` surface replacements vs. `File::Override` stock
    /// layout overlays). Both [`Self::mod_standalone_layout`] and
    /// [`Self::override_layout`] consume this classification so standalone
    /// replacements never produce spurious override errors and override mods
    /// never shadow standalone replacements.
    fn resolve_mod_layout_layers(
        &self,
        name: &str,
        tokens: &layout_files::Tokens,
    ) -> ResolvedModLayoutLayers {
        let layout_key = name.to_ascii_lowercase();
        let layers = self.mod_layout_layers(name);
        let mut standalone = Vec::new();
        let mut overrides = Vec::new();
        let mut last_error = None;
        for builtin in &self.builtin_ui_layers {
            for &(patch_layout, k1_toml, tsl_toml) in &builtin.layout_patches {
                if !patch_layout.eq_ignore_ascii_case(&layout_key) {
                    continue;
                }
                let text = if self.game == Game::Kotor1 {
                    k1_toml
                } else {
                    tsl_toml
                };
                let label = format!("{}/ui/{layout_key}.toml", builtin.mod_id);
                match layout_files::parse(&label, text, tokens) {
                    Ok(file @ layout_files::File::Standalone { .. }) => {
                        standalone.push((builtin.mod_id.clone(), label, file));
                        last_error = None;
                    }
                    Ok(file @ layout_files::File::Override { .. }) => {
                        overrides.push((builtin.mod_id.clone(), label, file));
                    }
                    Err(message) => {
                        self.record_layout_error(layout_files::LayoutError {
                            mod_id: builtin.mod_id.clone(),
                            file: label,
                            control: None,
                            message: message.clone(),
                        });
                        last_error = Some(message);
                    }
                }
            }
        }
        for (mod_id, path) in layers {
            if self.builtin_ui_layers.iter().any(|builtin| {
                builtin.mod_id.eq_ignore_ascii_case(&mod_id)
                    && builtin
                        .layout_patches
                        .iter()
                        .any(|(patch_layout, _, _)| patch_layout.eq_ignore_ascii_case(&layout_key))
            }) {
                continue;
            }
            let label = format!("{mod_id}/ui/{layout_key}.toml");
            match std::fs::read_to_string(&path)
                .map_err(|err| format!("{label}: {err}"))
                .and_then(|text| layout_files::parse(&label, &text, tokens))
            {
                Ok(file @ layout_files::File::Standalone { .. }) => {
                    standalone.push((mod_id, label, file));
                    last_error = None;
                }
                Ok(file @ layout_files::File::Override { .. }) => {
                    overrides.push((mod_id, label, file));
                }
                Err(message) => {
                    self.record_layout_error(layout_files::LayoutError {
                        mod_id,
                        file: label,
                        control: None,
                        message: message.clone(),
                    });
                    last_error = Some(message);
                }
            }
        }
        (standalone, overrides, last_error)
    }

    /// Loads a standalone mod layout `ui/<name>.toml` (for example `ui/hud.toml`
    /// when a mod declares `replaces = ["ui.hud"]`), returning `None` if no
    /// enabled mod provides a standalone layout for `name`. Any read, parse, or
    /// build failure is recorded in [`Self::layout_errors`] and logged once
    /// with the mod ID and file.
    pub fn mod_standalone_layout(&self, name: &str) -> Result<Option<Gui>, String> {
        let tokens = self.tokens.as_layout_tokens();
        let (standalone, _overrides, last_error) = self.resolve_mod_layout_layers(name, &tokens);
        let Some((mod_id, label, file)) = standalone.last() else {
            return match last_error {
                Some(message) => Err(message),
                None => Ok(None),
            };
        };
        let layout_key = name.to_ascii_lowercase();
        for (earlier_mod, _, _) in &standalone[..standalone.len() - 1] {
            if earlier_mod != mod_id {
                self.record_layout_conflict(layout_files::LayoutConflict {
                    layout: layout_key.clone(),
                    tag: "*".to_string(),
                    field: "standalone".to_string(),
                    earlier_mod: earlier_mod.clone(),
                    winner_mod: mod_id.clone(),
                });
            }
        }
        if let Some(surface) = Surface::from_layout_name(name)
            && !self
                .replaced_surfaces
                .get(&surface)
                .is_some_and(|mods| mods.iter().any(|m| m == mod_id))
        {
            self.warn_once(&format!(
                "mod `{mod_id}` provides standalone `{label}` without declaring `replaces = [\"{}\"]` in mod.toml",
                surface.as_str()
            ));
        }
        match layout_files::standalone_gui(label, file, &tokens, &mut |part| self.skin_layout(part))
        {
            Ok(gui) => Ok(Some(gui)),
            Err(message) => {
                self.record_layout_error(layout_files::LayoutError {
                    mod_id: mod_id.clone(),
                    file: label.clone(),
                    control: None,
                    message: message.clone(),
                });
                Err(message)
            }
        }
    }

    pub(crate) fn record_layout_conflict(&self, conflict: layout_files::LayoutConflict) {
        self.warn_once(&format!(
            "mod UI layout conflict on `{}` control `{}` field `{}`: {}/ui/{}.toml overrides {}/ui/{}.toml",
            conflict.layout,
            conflict.tag,
            conflict.field,
            conflict.winner_mod,
            conflict.layout,
            conflict.earlier_mod,
            conflict.layout
        ));
        if let Ok(mut list) = self.layout_conflicts.lock()
            && !list.contains(&conflict)
        {
            list.push(conflict);
        }
    }

    pub(crate) fn record_layout_error(&self, error: layout_files::LayoutError) {
        self.warn_once(&format!(
            "mod `{}` UI layout `{}` error: {}",
            error.mod_id, error.file, error.message
        ));
        if let Ok(mut list) = self.layout_errors.lock()
            && !list.contains(&error)
        {
            list.push(error);
        }
    }

    /// `gui`, KOTOR's layout `name`, with kjk's first-party override (when
    /// `self.overrides` is on) and any enabled mod `ui/<name>.toml` layers
    /// applied unconditionally.
    fn override_layout(&self, name: &str, gui: &mut Gui) -> Result<(), String> {
        let tokens = self.tokens.as_layout_tokens();
        if self.overrides {
            let path = layout_files::override_path(name);
            let label = format!("{name}.toml");
            let file = if path.is_file() {
                Some(layout_files::read(&path, &tokens)?)
            } else if let Some(src) = layout_files::embedded_layout(name) {
                Some(layout_files::parse(&label, src, &tokens)?)
            } else {
                None
            };
            if let Some(file) = file {
                layout_files::apply_override(gui, name, &label, &file, &tokens, &mut |part| {
                    self.skin_layout(part)
                })?;
                if let layout_files::File::Override { controls, .. } = &file {
                    let written: Vec<&str> =
                        controls.iter().map(|spec| spec.tag.as_str()).collect();
                    self.check_fonts(&label, gui, &tokens, Some(&written))?;
                }
            }
        }
        self.apply_mod_overrides(name, gui, &tokens);
        Ok(())
    }

    /// Applies the override layers `ui/<name>.toml` of the enabled mods to `gui`. They apply
    /// regardless of `ui.layout_overrides`, with per-layer error isolation and field-level
    /// conflict diagnostics. Standalone surface replacements (`layout = "..."`) are skipped
    /// cleanly by the shared resolver.
    fn apply_mod_overrides(&self, name: &str, gui: &mut Gui, tokens: &layout_files::Tokens) {
        let (_standalone, overrides, _last_error) = self.resolve_mod_layout_layers(name, tokens);
        if !overrides.is_empty() {
            let refs: Vec<(&str, &str, &layout_files::File)> = overrides
                .iter()
                .map(|(id, label, file)| (id.as_str(), label.as_str(), file))
                .collect();
            let (conflicts, errors) =
                layout_files::apply_parsed_mod_layers(gui, name, &refs, tokens, &mut |part| {
                    self.skin_layout(part)
                });
            for conflict in conflicts {
                self.record_layout_conflict(conflict);
            }
            for error in errors {
                self.record_layout_error(error);
            }
        }
    }

    /// The parts of the game's display of a vehicle, as the mods have changed them.
    pub fn vehicle_lines(&self) -> Result<crate::vehicle_lines::VehicleLines, String> {
        use crate::vehicle_lines::{LAYOUT, TEXT, VehicleLines};
        let tokens = self.tokens.as_layout_tokens();
        let file = layout_files::parse(LAYOUT, TEXT, &tokens)?;
        let own = layout_files::standalone_gui(LAYOUT, &file, &tokens, &mut |part| {
            self.skin_layout(part)
        })?;
        let mut gui = own.clone();
        self.apply_mod_overrides(LAYOUT, &mut gui, &tokens);
        Ok(VehicleLines::of(&own, gui))
    }

    /// Every font that the design tokens and `gui`'s controls name draws
    /// something, or the first that draws nothing, as an error naming the
    /// layout file `label`. Only the controls tagged in `written` are
    /// checked, where it is given: those an override writes.
    fn check_fonts(
        &self,
        label: &str,
        gui: &Gui,
        tokens: &layout_files::Tokens,
        written: Option<&[&str]>,
    ) -> Result<(), String> {
        let source = Source::Skin;
        for (token, font) in tokens.fonts() {
            if let Some(why) = self.font_fault(source, font) {
                return Err(format!("tokens.json: {token}: {why}"));
            }
        }
        let checked = |control: &&fmt_odyssey::gui::Control| {
            written.is_none_or(|tags| {
                tags.iter()
                    .any(|tag| tag.eq_ignore_ascii_case(&control.tag))
            })
        };
        for control in gui.walk().filter(checked) {
            let Some(text) = control.text.as_ref().filter(|text| !text.font.is_empty()) else {
                continue;
            };
            if let Some(why) = self.font_fault(source, &text.font) {
                return Err(format!("{label}: control {}: {why}", control.tag));
            }
        }
        Ok(())
    }

    /// The layout of the standalone file `label` of text `text`
    /// (`layout_files::standalone_text`), built from KOTOR 2's parts, and
    /// where the file places it in the window.
    fn standalone_layout(
        &self,
        (label, text): (String, String),
    ) -> Result<(Gui, Option<layout_files::Dock>), String> {
        let tokens = self.tokens.as_layout_tokens();
        let file = layout_files::parse(&label, &text, &tokens)?;
        let gui = layout_files::standalone_gui(&label, &file, &tokens, &mut |part| {
            self.skin_layout(part)
        })?;
        self.check_fonts(&label, &gui, &tokens, None)?;
        let dock = match &file {
            layout_files::File::Standalone { root, .. } => root.dock,
            layout_files::File::Override { .. } => None,
        };
        Ok((gui, dock))
    }

    /// The name the campaign's own layout for `name` has: in KOTOR 2 prefer
    /// its `_p` layout (`skin::moved`) first so a stray bare layout cannot
    /// hide KOTOR 2's own (e.g. `galaxymap_p.gui` with M4-78); otherwise `name`
    /// where the campaign has one, else `skin::moved`.
    fn own_layout_name(&self, name: &str) -> String {
        if self.game == Game::Kotor2 {
            let moved = skin::moved(name);
            if self.resolver.find(&moved, ResType::GUI).is_some() {
                return moved;
            }
        }
        if self.resolver.find(name, ResType::GUI).is_some() {
            name.to_string()
        } else {
            skin::moved(name)
        }
    }

    fn skin_layout(&self, name: &str) -> Result<Gui, String> {
        let skin = self
            .skin
            .as_ref()
            .ok_or("the screens need KOTOR 2's layouts")?;
        let moved = skin::moved(name);
        read_layout(&skin.resolver, &moved).map_err(|error| format!("{name}: {error}"))
    }

    /// The game's own copy of the layout `screen_layout` draws for `name`.
    /// A mod's copy in an override folder hides it, and this reads the
    /// lowest copy instead: the one the game ships.
    pub fn stock_screen_layout(&self, name: &str) -> Result<Gui, String> {
        let (resolver, file) = if skin::own(name) {
            (&self.resolver, self.own_layout_name(name))
        } else {
            let skin = self
                .skin
                .as_ref()
                .ok_or("the screens need KOTOR 2's layouts")?;
            (&skin.resolver, skin::moved(name))
        };
        let found = resolver
            .find(&file, ResType::GUI)
            .ok_or(format!("{file}.gui: not found"))?;
        let lowest = found
            .shadowed
            .last()
            .map_or(found.location, |(_, location)| *location);
        parse_layout(&file, lowest)
    }

    /// The campaign's files with `module`'s archives over them.
    pub fn module_resolver(&self, module: &str) -> Option<Resolver> {
        self.base.with_module(&self.index, module).ok()
    }

    /// The files item `template` is read from: those of the module whose
    /// own it is (`fmt_odyssey::module_of`: Calo Nord's journal reads as
    /// his module's datapad wherever it is carried), else the campaign's
    /// as they stand.
    pub fn item_resolver(&self, template: &str) -> Resolver {
        fmt_odyssey::module_of(template)
            .and_then(|module| self.module_resolver(module))
            .unwrap_or_else(|| self.resolver.clone())
    }

    /// The module whose own templates (a container's name) are read too;
    /// nothing changes when it is the one already entered.
    pub fn enter_module(&mut self, module: &str) {
        if self.module.as_deref() == Some(module) {
            return;
        }
        let expected = self.next.remove(module).and_then(|read| read.join().ok());
        match expected.unwrap_or_else(|| self.base.with_module(&self.index, module)) {
            Ok(resolver) => {
                self.resolver = resolver;
                self.module = Some(module.to_string());
                self.item_stamp = next_item_stamp();
                self.template_names.clear();
                self.searched.clear();
                self.portraits.clear();
                self.release_module_art();
            }
            Err(error) => self.module = Some(format!("{module}: {error}")),
        }
    }

    /// `modules` are all that the player may enter next without a loading
    /// screen. Another thread reads their files, so that `enter_module` does
    /// not take several milliseconds then.
    pub fn expect_modules(&mut self, modules: &[&str]) {
        self.next
            .retain(|module, _| modules.contains(&module.as_str()));
        for &module in modules {
            if self.next.contains_key(module) || self.module.as_deref() == Some(module) {
                continue;
            }
            let (base, index) = (self.base.clone(), self.index.clone());
            let name = module.to_string();
            let read = std::thread::spawn(move || base.with_module(&index, &name));
            self.next.insert(module.to_string(), read);
        }
    }

    /// Leaves the currently entered module, returning the resolver to the
    /// campaign's base archives and releasing module-only caches and art.
    pub fn leave_module(&mut self) {
        self.resolver = self.base.clone();
        self.module = None;
        self.items.clear();
        self.item_stamp = next_item_stamp();
        self.item_owners = None;
        self.creature_owners = None;
        self.template_names.clear();
        self.searched.clear();
        self.portraits.clear();
        self.release_module_art();
        self.release_datapad();
    }

    /// A 2DA of the campaign, read once.
    pub fn table(&mut self, table: &str) -> Option<Arc<TwoDa>> {
        let resolver = &self.resolver;
        self.tables.get_with(table, |name| {
            resolver.find(name, ResType::TWO_DA)?.location.read().ok()
        })
    }

    /// The campaign's 2DA `table` as stored, not cached, or why it does not
    /// read; `None` when no layer has it. A mod's own table is read this
    /// way, so that a damaged one can say what is wrong with it.
    pub fn table_bytes(&self, table: &str) -> Option<Result<Vec<u8>, String>> {
        let found = self.resolver.find(table, ResType::TWO_DA)?;
        Some(found.location.read().map_err(|error| error.to_string()))
    }

    /// The text of `strref` in the campaign's `dialog.tlk`, as the game's
    /// bytes.
    pub fn campaign_text(&self, strref: u32) -> Option<Vec<u8>> {
        self.tlk.as_ref()?.text(strref).map(<[u8]>::to_vec)
    }

    /// The modules' art (`MODULE_ART`) let go: its ids name nothing from
    /// now on, and asked for again (the module entered's) it is read anew.
    /// A module's or area's name has a digit in it, which keeps the art
    /// every module shares (`lbl_mapcircle`).
    fn release_module_art(&mut self) {
        let loaded = &mut self.loaded;
        self.names.retain(|(_, _, _, name), id| {
            let art = MODULE_ART.iter().any(|prefix| {
                name.strip_prefix(prefix)
                    .is_some_and(|of| of.bytes().any(|byte| byte.is_ascii_digit()))
            });
            if art && let Some(slot) = id.and_then(|id| loaded.get_mut(id.0 as usize - 1)) {
                *slot = None;
            }
            !art
        });
        self.released += 1;
    }

    /// Makes the datapad's body for a window `high` physical pixels high
    /// ahead of its first frame (`components::datapad::prepare`).
    pub fn prepare_datapad(&self, high: u32) {
        self.datapad.prepare(self.recoloured(Source::Skin), high);
    }

    /// The saves' folder, which each save's screenshot is read from
    /// (`SHOT_PREFIX`).
    pub fn set_shots_folder(&mut self, folder: Option<std::path::PathBuf>) {
        self.shots = folder;
    }

    /// Whether the saves' folder is set (`set_shots_folder`).
    pub fn has_shots_folder(&self) -> bool {
        self.shots.is_some()
    }

    /// The picture `name` (under `SHOT_PREFIX`), `width` by `height` RGBA
    /// pixels, drawn as it is. The pictures given before it are let go, so
    /// a new picture needs a new name.
    pub fn put_picture(&mut self, name: String, width: u32, height: u32, rgba: Vec<u8>) {
        self.release_made(is_picture);
        self.pictures.clear();
        self.pictures.insert(name, (width, height, rgba));
    }

    /// The saves' screenshots read so far let go. Each is a few hundred
    /// kilobytes. The game lets them go once no save screen is open. The
    /// picture the game gave stays (`put_picture`).
    pub fn release_shots(&mut self) {
        self.release_made(is_save_shot);
    }

    /// The screenshot or picture `name` (`SHOT_PREFIX`): one the game gave
    /// (`put_picture`), or a save's, read from `screen.png` in the save's
    /// folder. A save's screenshot is named for the save's id and the time
    /// it was saved, `kjkshot/<id>/<saved>`, so that a save written over
    /// gets its new screenshot.
    fn shot(&self, name: &str) -> Option<crate::icons::Drawn> {
        if let Some(picture) = self.pictures.get(name) {
            return Some(picture.clone());
        }
        let (id, _) = name.strip_prefix(SHOT_PREFIX)?.split_once('/')?;
        if id.is_empty() || id.starts_with('.') || id.contains(['/', '\\', ':']) {
            return None;
        }
        let bytes = std::fs::read(self.shots.as_ref()?.join(id).join(SHOT_FILE)).ok()?;
        let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
        let rgba = image.into_rgba8();
        Some((rgba.width(), rgba.height(), rgba.into_raw()))
    }

    /// The datapad's bodies let go. Each is a few megabytes, made for one
    /// window height, and the game draws none once the options pages close.
    pub fn release_datapad(&mut self) {
        self.release_made(is_datapad_sized);
        self.datapad.release();
    }

    /// The datapad's bodies made so far let go, as `release_datapad` does,
    /// with the render they are made from kept.
    /// Whether the texture `id` is drawn at its own size and never smaller,
    /// so it needs no mipmaps: the datapad's body, made for the window's
    /// height.
    pub fn drawn_at_own_size(&self, id: TextureId) -> bool {
        (self.names.iter()).any(|((.., name), known)| *known == Some(id) && is_datapad_body(name))
    }

    fn release_datapad_bodies(&mut self) {
        self.release_made(is_datapad_body);
    }

    /// The made textures `named` picks let go.
    fn release_made(&mut self, named: fn(&str) -> bool) {
        let loaded = &mut self.loaded;
        self.names.retain(|(_, _, _, name), id| {
            let made = named(name);
            if made && let Some(slot) = id.and_then(|id| loaded.get_mut(id.0 as usize - 1)) {
                *slot = None;
            }
            !made
        });
        self.released += 1;
    }

    /// Changes each time textures were let go: a view holding copies of
    /// them drops those whose `pixels` are gone.
    pub fn released(&self) -> u32 {
        self.released
    }

    /// How many rows a 2DA has (none: 0).
    pub fn rows(&mut self, table: &str) -> usize {
        self.table(table).map_or(0, |twoda| twoda.cells.len())
    }

    /// A 2DA's cell (`****` and blanks are none), lowercased and trimmed.
    pub fn cell(&mut self, table: &str, row: usize, column: &str) -> Option<String> {
        self.cell_as_written(table, row, column)
            .map(|value| value.to_ascii_lowercase())
    }

    /// A 2DA's cell as written, trimmed (a layout's tag it names).
    pub fn cell_as_written(&mut self, table: &str, row: usize, column: &str) -> Option<String> {
        self.table(table)?.text(row, column)
    }

    /// A 2DA cell that is a strref, as its text.
    pub fn cell_text(&mut self, table: &str, row: usize, column: &str) -> Option<Vec<u8>> {
        let strref = u32::try_from(self.table(table)?.int(row, column)?).ok()?;
        self.text(Source::Campaign, strref)
    }

    /// A 2DA cell that is a strref, as its text, or the cell as written
    /// where it is no number (`strref_or_words`). No talk table has the
    /// words of a mod's own row (a new planet's name on the galaxy map), so
    /// a mod writes them into the cell itself.
    pub fn cell_text_or_written(
        &mut self,
        table: &str,
        row: usize,
        column: &str,
    ) -> Option<Vec<u8>> {
        let cell = self.table(table)?.text(row, column)?;
        match strref_or_words(&cell) {
            Ok(strref) => self.text(Source::Campaign, strref?),
            Err(words) => Some(words.as_bytes().to_vec()),
        }
    }

    /// Every layout's name, after precedence.
    pub fn layouts(&self) -> Vec<String> {
        let gui = ResType::GUI;
        self.resolver
            .all()
            .keys()
            .filter(|(_, kind)| *kind == gui)
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The campaign's layout `name`.
    pub fn layout(&self, name: &str) -> Result<Gui, String> {
        read_layout(&self.resolver, name)
    }

    /// How the item with template `template` shows (read where
    /// `item_resolver` says): its UTI's name (its strref's text, else its
    /// own), and its icon: `i`, its base item's class, `_`, its variation
    /// in three digits (`ModelVariation`, else `TextureVar`, else 1).
    pub fn item(&mut self, template: &str) -> Option<ItemLook> {
        self.item_ref(template).cloned()
    }

    /// Items' names and descriptions filled by `words` from now on. Every
    /// item is read again, unless `key` is the key set last. The key names
    /// what `words` fills the tokens with (the player's name and gender,
    /// the scripts' custom tokens). Whether it changed anything.
    pub fn fill_items(&mut self, key: String, words: ItemWords) -> bool {
        if self.item_words.as_ref().is_some_and(|(was, _)| *was == key) {
            return false;
        }
        self.item_words = Some((key, words));
        self.items.clear();
        self.item_stamp = next_item_stamp();
        true
    }

    /// A number that changes when an item's name, description, icon or
    /// requirements may read differently: the player's name, gender or the
    /// custom tokens changed (`fill_items`), a module was entered or left,
    /// or the campaign or the profile changed. Two reads of the same number
    /// are of the same items, so a list made from them still holds. Other
    /// assets have other numbers.
    pub fn item_stamp(&self) -> u64 {
        self.item_stamp
    }

    /// The same, borrowed.
    pub fn item_ref(&mut self, template: &str) -> Option<&ItemLook> {
        if !self.items.contains_key(template) {
            let look = self.look(template);
            self.items.insert(template.to_string(), look);
        }
        self.items.get(template)?.as_ref()
    }

    /// A template's name (`LocName`, its strref's text else its own; a
    /// creature's first and last names), by its resource type (`utp`,
    /// `utc`…).
    pub fn template_name(&mut self, resref: &str, kind: ResType) -> Option<Vec<u8>> {
        let key = (resref.to_string(), kind);
        if let Some(known) = self.template_names.get(&key) {
            return known.clone();
        }
        let name = self.read_name(resref, kind);
        self.template_names.insert(key, name.clone());
        name
    }

    /// Whether placeable `template` is searched rather than opened: its
    /// UTP's `Appearance` row of `placeables.2da` has `UseSearch` set (a
    /// pile of rubble, a body). KOTOR 2 names an empty one "Nothing" where
    /// it names another "Empty"; K1's table has no such column.
    pub fn searched(&mut self, template: &str) -> bool {
        if let Some(known) = self.searched.get(template) {
            return *known;
        }
        let row = self
            .gff(template, ResType::UTP)
            .and_then(|gff| gff.root.uint("Appearance"))
            .and_then(|row| usize::try_from(row).ok());
        let searched = row
            .and_then(|row| self.cell("placeables", row, "usesearch"))
            .is_some_and(|value| value.trim() == "1");
        self.searched.insert(template.to_string(), searched);
        searched
    }

    /// The campaign's talk table, when it reads.
    pub fn talk(&self) -> Option<&Tlk> {
        self.tlk.as_deref()
    }

    /// The game's Windows executable in its install, which holds the game's
    /// mouse cursors (`fmt_odyssey::exe_cursor`). None for an install that
    /// has none, such as a port to macOS or Linux, and for Jedi Academy.
    pub fn executable(&self) -> Option<&std::path::Path> {
        let name = match self.game {
            Game::Kotor1 => "swkotor.exe",
            Game::Kotor2 => "swkotor2.exe",
            Game::JediAcademy => return None,
        };
        self.index.get(name)
    }

    /// The campaign's files (its module's own first, once one is set).
    pub fn resolver(&self) -> &Resolver {
        &self.resolver
    }

    /// The 3D view `id` names, if it names one.
    pub fn scene_of(&self, id: TextureId) -> Option<&SceneView> {
        self.scenes
            .get(usize::try_from(id.0.checked_sub(TextureId::SCENES)?).ok()?)
    }

    /// A creature template's portrait at dark step `step`
    /// (`portrait`), by its `PortraitId`.
    pub fn portrait_of(&mut self, template: &str, step: u8) -> Option<String> {
        let row = match self.portraits.get(template) {
            Some(known) => *known,
            None => {
                let row = self
                    .utc(template)
                    .and_then(|utc| usize::try_from(utc.root.int("PortraitId")?).ok());
                self.portraits.insert(template.to_string(), row);
                row
            }
        };
        self.portrait(row?, step)
    }

    /// A creature's portrait at dark step `step`. `row` is the
    /// `portraits.2da` row the creature's facts name (the sim's
    /// `ObjectData::portrait`), read from the template it was made from,
    /// which may be another module's. When the facts name none, the
    /// portrait is that of `template` (`portrait_of`), read from the files
    /// of the module entered.
    pub fn creature_portrait(
        &mut self,
        template: &str,
        row: Option<u16>,
        step: u8,
    ) -> Option<String> {
        match row {
            Some(row) => self.portrait(usize::from(row), step),
            None => self.portrait_of(template, step),
        }
    }

    /// `portraits.2da` row `row`'s portrait at dark step `step`
    /// (`creature::portrait_at`). If the dark step's texture is missing
    /// from the install while the base portrait exists, falls back to the
    /// base portrait.
    pub fn portrait(&mut self, row: usize, step: u8) -> Option<String> {
        let portraits = self.table("portraits")?;
        let chosen = asset_odyssey::creature::portrait_at(&portraits, row, step)?;
        if step > 0
            && self
                .resolver
                .find_any(&chosen, &[ResType::TPC, ResType::TGA])
                .is_none()
            && let Some(base) = asset_odyssey::creature::portrait_at(&portraits, row, 0)
            && self
                .resolver
                .find_any(&base, &[ResType::TPC, ResType::TGA])
                .is_some()
        {
            return Some(base);
        }
        Some(chosen)
    }

    /// The `appearance.2da` row of creature template `template`.
    pub fn appearance_of(&mut self, template: &str) -> Option<u16> {
        let utc = self.utc(template)?;
        u16::try_from(utc.root.int("Appearance_Type")?).ok()
    }

    /// The armour creature template `template` starts with on its body
    /// (`creature::template_armour`).
    pub fn armour_of(&mut self, template: &str) -> Option<String> {
        asset_odyssey::creature::template_armour(&self.utc(template)?)
    }

    /// A GFF resource, read and parsed.
    fn gff(&self, resref: &str, kind: ResType) -> Option<fmt_odyssey::gff::Gff> {
        let bytes = self.resolver.find(resref, kind)?.location.read().ok()?;
        fmt_odyssey::gff::Gff::parse(&bytes).ok()
    }

    /// A localized string's words: its strref's text, else its own.
    fn localized(&self, value: Option<&fmt_odyssey::gff::GffValue>) -> Option<Vec<u8>> {
        match value {
            Some(fmt_odyssey::gff::GffValue::LocString(text)) => (text.strref != u32::MAX)
                .then(|| self.text(Source::Campaign, text.strref))
                .flatten()
                .or_else(|| text.strings.first().map(|(_, words)| words.clone())),
            _ => None,
        }
    }

    fn read_name(&mut self, resref: &str, kind: ResType) -> Option<Vec<u8>> {
        let gff = if kind == ResType::UTC {
            self.utc(resref)?
        } else {
            self.gff(resref, kind)?
        };
        if let Some(mut first) = self.localized(gff.root.get("FirstName")) {
            if let Some(last) = self
                .localized(gff.root.get("LastName"))
                .filter(|last| !last.is_empty())
            {
                first.push(b' ');
                first.extend(last);
            }
            return Some(first);
        }
        self.localized(gff.root.get("LocName").or(gff.root.get("Name")))
    }

    /// Creature template `template`'s UTC: the module entered's or the shared
    /// data's, else the one of the module whose own archives hold its resref.
    /// KOTOR keeps a companion whole in its party table, so one made from a
    /// module's own template (dark side Bastila's `p_bastilla00N` from the
    /// Temple Summit, on the Star Forge) keeps its portrait, appearance,
    /// armour and name in every other module.
    fn utc(&mut self, template: &str) -> Option<fmt_odyssey::gff::Gff> {
        if let Some(utc) = self.gff(template, ResType::UTC) {
            return Some(utc);
        }
        let (base, index) = (&self.base, &self.index);
        let owners = self
            .creature_owners
            .get_or_insert_with(|| base.module_owners(index, ResType::UTC));
        let module = owners.get(&template.to_ascii_lowercase())?;
        let bytes = self
            .base
            .with_module(index, module)
            .ok()?
            .read(template, ResType::UTC)?;
        fmt_odyssey::gff::Gff::parse(&bytes).ok()
    }

    /// Item template `template`'s UTI: a module's own template's from that
    /// module (`item_resolver`), else the module entered's or the shared
    /// data's, else the one of the module whose own archives hold its
    /// resref. KOTOR keeps a carried item whole in its save, so a story
    /// item made in one module (Tatooine's star map datapad) shows as
    /// itself in every other.
    fn uti(&mut self, template: &str) -> Option<fmt_odyssey::gff::Gff> {
        let resref = fmt_odyssey::resref_of(template);
        if fmt_odyssey::module_of(template).is_some() {
            let bytes = self
                .item_resolver(template)
                .find(resref, ResType::UTI)
                .and_then(|found| found.location.read().ok());
            if let Some(uti) = bytes.and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok()) {
                return Some(uti);
            }
        }
        if let Some(uti) = self.gff(resref, ResType::UTI) {
            return Some(uti);
        }
        let (base, index) = (&self.base, &self.index);
        let owners = self
            .item_owners
            .get_or_insert_with(|| base.module_owners(index, ResType::UTI));
        let module = owners.get(&resref.to_ascii_lowercase())?;
        let bytes = self
            .base
            .with_module(index, module)
            .ok()?
            .read(resref, ResType::UTI)?;
        fmt_odyssey::gff::Gff::parse(&bytes).ok()
    }

    fn look(&mut self, template: &str) -> Option<ItemLook> {
        use asset_odyssey::item::{self, item_type, property};
        let resref = fmt_odyssey::resref_of(template);
        let uti = self.uti(template)?;
        let root = &uti.root;
        // TSL's item names carry sort keys in braces its screens leave out.
        // The player's tokens are filled in (`fill_items`).
        let words = |text: Vec<u8>| match &self.item_words {
            Some((_, words)) => words(&text),
            None => text,
        };
        let name = self
            .localized(root.get("LocalizedName"))
            .map(|name| words(fmt_odyssey::tlk::unbraced(&name)))
            .unwrap_or_else(|| resref.as_bytes().to_vec());
        let description = self
            .localized(root.get("DescIdentified"))
            .map_or(Vec::new(), words);
        let base = root
            .int("BaseItem")
            .and_then(|row| usize::try_from(row).ok());
        let base_items = self.table("baseitems");
        let at = base_items.as_deref().zip(base);
        let class = at
            .and_then(|(table, row)| table.resref(row, "itemclass"))
            .unwrap_or_else(String::new);
        let slots = at
            .and_then(|(table, row)| table.hex(row, "equipableslots"))
            .unwrap_or(0);
        let item_type = at.and_then(|(table, row)| table.int(row, "itemtype"));
        let weapon_type = at.and_then(|(table, row)| table.int(row, "weapontype"));
        let worn_on_body = slots & item::BODY_SLOT != 0;
        let variation = |label| root.int(label).unwrap_or(0);
        let icon = item::icon_name(
            &class,
            worn_on_body,
            variation("ModelVariation"),
            variation("TextureVar"),
        );
        let properties = root.list("PropertiesList");
        let itempropdef = self.table("itempropdef");
        let row_of = |label| {
            itempropdef
                .as_deref()
                .and_then(|table| item::property_row(table, label))
        };
        let named = |label| {
            let row = row_of(label);
            properties
                .iter()
                .filter(move |property| row.is_some() && property.int("PropertyName") == row)
        };
        let casts = named(property::CAST_SPELL).find_map(|property| property.uint("Subtype"));
        // The property names an install row (`rules::rows`).
        let casts = casts
            .and_then(|row| self.canonical_row("spells", row as usize))
            .and_then(|row| u16::try_from(row).ok());
        let is = |range: std::ops::RangeInclusive<i64>| {
            item_type.is_some_and(|kind| range.contains(&kind))
        };
        // A bench takes a hand's weapon (a lightsaber or ranged by its base
        // item's typed columns, else melee) or body armour.
        let upgrade = if slots & CREATURE != 0 {
            None
        } else if slots & HANDS != 0 {
            Some(if is(item_type::LIGHTSABER) {
                UpgradeKind::Lightsaber
            } else if weapon_type == Some(item::RANGED_WEAPON_TYPE) {
                UpgradeKind::Ranged
            } else {
                UpgradeKind::Melee
            })
        } else if slots == item::BODY_SLOT && is(item_type::ARMOUR) {
            Some(UpgradeKind::Armour)
        } else {
            None
        };
        let kind = if item_type == Some(item_type::DATAPAD) {
            ItemKind::Datapad
        } else if slots & HANDS != 0 {
            ItemKind::Weapon
        } else if slots != 0 {
            ItemKind::Armour
        } else if casts.is_some() || named(property::TRAP).next().is_some() {
            ItemKind::Useable
        } else if root.int("Plot").is_some_and(|plot| plot != 0) {
            ItemKind::Quest
        } else {
            ItemKind::Misc
        };
        let (requirements, unlisted_requirements) =
            if item_type.is_some_and(|kind| NO_REQUIREMENTS.contains(&kind)) {
                (Vec::new(), self.requirements(base, properties))
            } else {
                (self.requirements(base, properties), Vec::new())
            };
        let stats = self.stats(base, properties);
        let critical = base.and_then(|row| self.critical(row));
        let edges = self.edges(properties);
        Some(ItemLook {
            name,
            tag: root.resref("Tag").unwrap_or_else(String::new),
            icon,
            cost: root.uint("Cost").unwrap_or(0),
            description,
            requirements,
            unlisted_requirements,
            stats,
            critical,
            edges,
            upgrades: root.uint("Upgrades").unwrap_or(0),
            slots,
            kind,
            casts,
            upgrade,
            base_item: base.and_then(|row| u16::try_from(row).ok()).unwrap_or(0),
            plot: root.int("Plot").is_some_and(|plot| plot != 0),
        })
    }

    /// The headings of an item's requirements as this game writes them, in
    /// the order its descriptions list them (`with_fitted_requirements`).
    pub fn requirement_headings(&mut self) -> Vec<Vec<u8>> {
        [
            ATTRIBUTES_REQUIRED,
            FEATS_REQUIRED,
            GENDER_REQUIRED,
            RACE_REQUIRED,
            USEABLE_BY,
        ]
        .into_iter()
        .filter_map(|heading| self.text(Source::Campaign, heading))
        .collect()
    }

    /// The `itempropdef.2da` rows this game's item descriptions list among
    /// the requirements, not the stats: KOTOR 1's feat limitation, and in
    /// KOTOR 2 its attribute, gender, race and companion limitations too.
    fn requirement_properties(&self) -> &'static [usize] {
        match self.game {
            Game::Kotor2 => &[
                USE_LIMITATION_ATTRIBUTE,
                USE_LIMITATION_FEAT,
                USE_LIMITATION_GENDER,
                USE_LIMITATION_SUBRACE,
                USE_LIMITATION_PC,
            ],
            _ => &[USE_LIMITATION_FEAT],
        }
    }

    /// What a character needs to use an item of base item `base` with
    /// `properties`, under a heading each, as both games list it before
    /// the item's stats.
    ///
    /// "Feats Required" names the feats the base item requires
    /// (`baseitems.2da` `reqfeat0` to `reqfeat4`) and then those of the
    /// item's feat limitations. An armour names only the highest armour
    /// proficiency its base item requires. KOTOR 2 lists the attribute
    /// minimums first ("Minimum Strength: 14"), and the gender, race and
    /// companion limitations after the feats. A companion limitation of row
    /// 0 names the player.
    fn requirements(
        &mut self,
        base: Option<usize>,
        properties: &[fmt_odyssey::gff::GffStruct],
    ) -> Vec<Requirements> {
        let of = |row: usize| {
            properties.iter().filter(move |property| {
                property.uint("PropertyName").map(|at| at as usize) == Some(row)
            })
        };
        let line = |upgrade, line| Stat { upgrade, line };
        let mut sections = Vec::new();
        let tsl = self.game == Game::Kotor2;
        if tsl {
            let costs = self.cell("iprp_costtable", ATTRIBUTE_COSTS, "name");
            let mut lines = Vec::new();
            for property in of(USE_LIMITATION_ATTRIBUTE) {
                let ability = property.uint("Subtype").filter(|ability| *ability < 6);
                let least = costs.as_deref().and_then(|table| {
                    self.cell(table, property.uint("CostValue")? as usize, "value")
                });
                let Some((mut text, least)) = ability
                    .and_then(|ability| self.text(Source::Campaign, MINIMUM_ABILITY + ability))
                    .zip(least)
                else {
                    continue;
                };
                text.extend_from_slice(b": ");
                text.extend(least.into_bytes());
                lines.push(line(upgrade_of(property), text));
            }
            sections.push((ATTRIBUTES_REQUIRED, lines));
        }
        let required: Vec<usize> = match base {
            Some(row) => (0..5)
                .filter_map(|at| {
                    self.cell("baseitems", row, &format!("reqfeat{at}"))?
                        .parse()
                        .ok()
                })
                .collect(),
            None => Vec::new(),
        };
        let proficiencies = [ARMOUR_HEAVY, ARMOUR_MEDIUM, ARMOUR_LIGHT];
        let armour = proficiencies
            .into_iter()
            .find(|feat| required.contains(feat))
            .unwrap_or(ARMOUR_LIGHT);
        let mut feats: Vec<(Option<u8>, usize)> = required
            .into_iter()
            .filter(|feat| *feat != 0 && (!proficiencies.contains(feat) || *feat == armour))
            .map(|feat| (None, feat))
            .collect();
        for property in of(USE_LIMITATION_FEAT) {
            // The subtype is an install row of `feat.2da`.
            let feat = property.uint("Subtype").filter(|feat| *feat != 0);
            if let Some(feat) = feat.and_then(|feat| self.canonical_row("feat", feat as usize)) {
                feats.push((upgrade_of(property), feat));
            }
        }
        let lines = feats
            .into_iter()
            .filter_map(|(upgrade, feat)| {
                let name = self.cell_text("feat", feat, "name")?;
                Some(line(upgrade, requirement_name(name)))
            })
            .collect();
        sections.push((FEATS_REQUIRED, lines));
        if tsl {
            for (row, table, heading) in [
                (USE_LIMITATION_GENDER, "gender", GENDER_REQUIRED),
                (USE_LIMITATION_SUBRACE, "subrace", RACE_REQUIRED),
                (USE_LIMITATION_PC, "iprp_pc", USEABLE_BY),
            ] {
                let mut lines = Vec::new();
                for property in of(row) {
                    let subtype = property.uint("Subtype").unwrap_or(0) as usize;
                    let name = if row == USE_LIMITATION_PC && subtype == 0 {
                        Some(self.player_name())
                    } else {
                        self.cell_text(table, subtype, "name")
                    };
                    lines.extend(name.map(|name| line(upgrade_of(property), name)));
                }
                sections.push((heading, lines));
            }
        }
        sections
            .into_iter()
            .filter(|(_, lines)| !lines.is_empty())
            .map(|(heading, lines)| Requirements {
                heading: self.text(Source::Campaign, heading).unwrap_or(Vec::new()),
                lines,
            })
            .collect()
    }

    /// The player's name, as the items' words fill it in (`fill_items`);
    /// the game's own token for it until they are set.
    fn player_name(&self) -> Vec<u8> {
        const TOKEN: &[u8] = b"<FullName>";
        match &self.item_words {
            Some((_, words)) => words(TOKEN),
            None => TOKEN.to_vec(),
        }
    }

    /// An item's stats, a line each: a weapon's damage (with its base
    /// damage type from `baseitems.2da`'s `damageflags`) and an armour's
    /// defence (base item `base`'s `numdice`/`dietoroll`, `baseac`), then
    /// each of `properties` as the games' tables name it: its
    /// `itempropdef.2da` name, its subtype's, its cost's and its
    /// parameter's (e.g. "Damage Bonus: Energy 1d6"), each with the
    /// `upgrade.2da` row it comes with (`Stat::upgrade`). The use
    /// limitations its requirements list (`requirement_properties`) are
    /// not stats.
    fn stats(
        &mut self,
        base: Option<usize>,
        properties: &[fmt_odyssey::gff::GffStruct],
    ) -> Vec<Stat> {
        let mut lines = Vec::new();
        let always = |line: Vec<u8>| Stat {
            upgrade: None,
            line,
        };
        if let Some(row) = base {
            let int =
                |this: &mut Self, column| this.cell("baseitems", row, column)?.parse::<i64>().ok();
            if let (Some(dice), Some(sides)) = (int(self, "numdice"), int(self, "dietoroll"))
                && dice > 0
                && sides > 0
            {
                lines.push(always(self.weapon_damage_line(row, dice, sides)));
            }
            if let Some(ac) = int(self, "baseac").filter(|ac| *ac > 0) {
                lines.push(always(format!("Defense: +{ac}").into_bytes()));
            }
        }
        let requirements = self.requirement_properties();
        for property in properties {
            let Some(row) = property.uint("PropertyName").map(|row| row as usize) else {
                continue;
            };
            if requirements.contains(&row) {
                continue;
            }
            let Some(mut line) = self.cell_text("itempropdef", row, "name") else {
                continue;
            };
            let mut parts = Vec::new();
            if let (Some(table), Some(subtype)) = (
                self.cell("itempropdef", row, "subtyperesref"),
                property.uint("Subtype"),
            ) {
                // A subtype of `spells` or `feat` is an install row.
                let row = self.canonical_row(&table, subtype as usize);
                parts.extend(row.and_then(|row| self.named_row(&table, row)));
            }
            if let (Some(table), Some(value)) = (
                property
                    .uint("CostTable")
                    .and_then(|at| self.cell("iprp_costtable", at as usize, "name")),
                property.uint("CostValue"),
            ) && value > 0
            {
                parts.extend(self.named_row(&table, value as usize));
            }
            if let (Some(table), Some(value)) = (
                property
                    .uint("Param1")
                    .filter(|at| *at != 255)
                    .and_then(|at| self.cell("iprp_paramtable", at as usize, "tableresref")),
                property.uint("Param1Value"),
            ) {
                parts.extend(self.named_row(&table, value as usize));
            }
            // Some names end in their own colon ("Blaster Bolt Deflection:
            // Increase"): the value follows them after a space.
            let named = line.contains(&b':');
            for (at, part) in parts.into_iter().enumerate() {
                line.extend_from_slice(if at == 0 && !named { b": " } else { b" " });
                line.extend(part);
            }
            lines.push(Stat {
                upgrade: upgrade_of(property),
                line,
            });
        }
        lines
    }

    /// A weapon's base damage stat line as both games write it:
    /// `"Damage: "` (localized), each base damage type from
    /// `baseitems.2da`'s `damageflags` followed by `", "` (physical bits
    /// 0 to 2 as "Physical", bits 3 to 12 by strrefs `38553` to `38562`,
    /// any higher mod bits via `iprp_damagetype.2da`), then `"{min}-{max}"`.
    fn weapon_damage_line(&mut self, base_row: usize, dice: i64, sides: i64) -> Vec<u8> {
        let flags = self
            .table("baseitems")
            .and_then(|table| table.int(base_row, "damageflags"))
            .and_then(|flags| u32::try_from(flags).ok())
            .unwrap_or(0);
        let mut extras: [Option<Vec<u8>>; (u32::BITS - KNOWN_DAMAGE_BITS) as usize] =
            Default::default();
        if flags >> KNOWN_DAMAGE_BITS != 0 {
            for (bit, slot) in (KNOWN_DAMAGE_BITS..u32::BITS).zip(extras.iter_mut()) {
                if flags & (1u32 << bit) != 0 {
                    *slot = self.named_row("iprp_damagetype", bit as usize);
                }
            }
        }
        let strref = |id| self.text(Source::Campaign, id);
        format_weapon_damage(flags, dice, sides, strref, |bit| {
            extras
                .get_mut(bit - KNOWN_DAMAGE_BITS as usize)
                .and_then(Option::take)
        })
    }

    /// The critical threat of a weapon of base item `base`: its
    /// `critthreat` and `crithitmult`, and the heading the description
    /// shows them under. Only a base item with damage dice is a weapon.
    fn critical(&mut self, base: usize) -> Option<Critical> {
        let int =
            |this: &mut Self, column| this.cell("baseitems", base, column)?.parse::<i64>().ok();
        let dice = int(self, "numdice").unwrap_or(0);
        let sides = int(self, "dietoroll").unwrap_or(0);
        if dice <= 0 || sides <= 0 {
            return None;
        }
        Some(Critical {
            heading: self.text(Source::Campaign, CRITICAL_THREAT)?,
            threat: int(self, "critthreat").unwrap_or(1).max(1),
            multiplier: int(self, "crithitmult").unwrap_or(1).max(1),
        })
    }

    /// The Keen and Massive Criticals properties among `properties`, each
    /// with the `upgrade.2da` row it comes with. A Massive Criticals
    /// property adds its `iprp_damagecost.2da` row's damage: its dice, else
    /// its label's flat amount.
    fn edges(&mut self, properties: &[fmt_odyssey::gff::GffStruct]) -> Vec<Edge> {
        let mut edges = Vec::new();
        for property in properties {
            let upgrade = upgrade_of(property);
            let massive = match property.uint("PropertyName") {
                Some(KEEN) => None,
                Some(MASSIVE_CRITICALS) => {
                    let row = property.uint("CostValue").unwrap_or(0) as usize;
                    let mut int = |column| {
                        self.cell("iprp_damagecost", row, column)?
                            .parse::<i64>()
                            .ok()
                    };
                    let (dice, die) = (int("numdice").unwrap_or(0), int("die").unwrap_or(0));
                    Some(if dice > 0 && die > 0 {
                        (dice, dice * die)
                    } else {
                        let flat = int("label").unwrap_or(0);
                        (flat, flat)
                    })
                }
                _ => continue,
            };
            edges.push(Edge { upgrade, massive });
        }
        edges
    }

    /// Install row `row` of `table` as the row the resolver serves it at:
    /// `spells.2da` and `feat.2da` may be served in canonical order
    /// (`vfs::rows`), with each row's install number in
    /// `rules::rows::INSTALL_COLUMN`. Any other table's row is its own.
    /// None for a row with no canonical number.
    fn canonical_row(&mut self, table: &str, row: usize) -> Option<usize> {
        let ordered = rules::rows::Table::ALL
            .iter()
            .any(|ordered| ordered.name().eq_ignore_ascii_case(table));
        let parsed = self.table(&table.to_ascii_lowercase()).filter(|_| ordered);
        let Some(parsed) =
            parsed.filter(|parsed| parsed.column(rules::rows::INSTALL_COLUMN).is_some())
        else {
            return Some(row);
        };
        let install = i64::try_from(row).ok()?;
        (0..parsed.cells.len())
            .find(|&number| parsed.int(number, rules::rows::INSTALL_COLUMN) == Some(install))
    }

    /// Row `row` of `table` by its `name` strref's text, else its label.
    fn named_row(&mut self, table: &str, row: usize) -> Option<Vec<u8>> {
        self.cell_text(table, row, "name").or_else(|| {
            self.cell_as_written(table, row, "label")
                .map(|label| label.replace('_', " ").into_bytes())
        })
    }

    pub fn pixels(&self, id: TextureId) -> Option<&Pixels> {
        let index = (id.0 as usize).checked_sub(1)?;
        self.loaded
            .get(index)?
            .as_ref()
            .map(|loaded| &loaded.pixels)
    }

    /// The texture `name` from `source`, its TXI, and whether it is a mod's
    /// (`Resolved::is_mod`).
    ///
    /// A TGA with no TXI of its own takes the TXI of the TPC of the same
    /// name beneath it (`texture_txi`). Aspyr's KOTOR 2 ships such TGAs in
    /// its override folder (`dialogfont16x16b`, the "b" sheet of the
    /// screens' usual font) over its texture pack's TPCs, which hold the
    /// font's glyph table and are the same size.
    fn read(&self, source: Source, name: &str) -> Option<(Texture, Txi, bool)> {
        let resolver = self.resolver_of(source);
        let (_, found) = resolver.find_any(name, &[ResType::TPC, ResType::TGA])?;
        let modded = found.is_mod();
        let texture = resolver.texture(name)?;
        let txi = texture_txi(Some(&texture), |restype| resolver.read(name, restype))
            .unwrap_or_else(Txi::default);
        Some((texture, txi, modded))
    }

    /// A mod's own picture for the datapad's made texture `name`, from the
    /// override folder: a texture of the same name, or for a body of one
    /// window height, the mod's render of the body (`datapad::MOD_BODY`).
    fn datapad_mod(&self, source: Source, name: &str) -> Option<crate::icons::Drawn> {
        use crate::components::datapad::{BODY_NAME, MOD_BODY, PREFIX, body_from};
        let made = name.strip_prefix(PREFIX)?;
        let body_high = made
            .strip_prefix(BODY_NAME)
            .and_then(|high| high.parse::<u32>().ok())
            .filter(|high| (16..=8640).contains(high));
        let file = if body_high.is_some() { MOD_BODY } else { name };
        let (texture, _, modded) = self.read(source, file)?;
        if !modded {
            return None;
        }
        let (width, height) = (texture.width() as u32, texture.height() as u32);
        let rgba = texture.rgba(0, 0)?;
        Some(match body_high {
            Some(high) => body_from(width, height, rgba, high),
            None => (width, height, rgba),
        })
    }

    /// `name` read from `source`; a font's sheet is a shape (`Pixels`).
    fn decode(&self, source: Source, name: &str, font: bool) -> Option<(Loaded, Txi)> {
        // A pad's buttons and the headgear eye are drawn here, not read
        // (`icons::MADE`). A mod's own picture of the datapad wins over
        // kjk's.
        let recoloured = self.recoloured(Source::Skin);
        let drawn = self
            .shot(name)
            .or_else(|| self.datapad_mod(source, name))
            .or_else(|| self.datapad.made(name, recoloured))
            .or_else(|| crate::icons::made(name, recoloured));
        if let Some((width, height, rgba)) = drawn {
            return Some((
                Loaded {
                    pixels: Pixels {
                        width,
                        height,
                        shape: false,
                        rgba,
                    },
                    additive: false,
                },
                Txi::default(),
            ));
        }
        let (texture, txi, modded) = self.read(source, name)?;
        let mut rgba = texture.rgba(0, 0)?;
        // A mod's art keeps the colours its maker gave it: KOTOR 2's own
        // art alone is recoloured to KOTOR 1's blue.
        if self.recoloured(source) && !modded {
            skin::recolour_pixels(&mut rgba);
        }
        let additive = txi
            .get("blending")
            .and_then(|values| values.first())
            .is_some_and(|mode| mode.eq_ignore_ascii_case("additive"));
        Some((
            Loaded {
                pixels: Pixels {
                    width: texture.width() as u32,
                    height: texture.height() as u32,
                    shape: font || crate::raster::is_shape(&rgba),
                    rgba,
                },
                additive,
            },
            txi,
        ))
    }

    /// `name` read from `source`; a font's sheet is a shape (`Pixels`).
    fn load(&mut self, source: Source, name: &str, font: bool) -> Option<(TextureId, Txi)> {
        let (loaded, txi) = self.decode(source, name, font)?;
        self.loaded.push(Some(loaded));
        Some((TextureId(self.loaded.len() as u32), txi))
    }
}

/// The start of the names of the saves' screenshots and of the pictures
/// the game gives (`GuiAssets::put_picture`).
pub const SHOT_PREFIX: &str = "kjkshot/";
/// The start of the names of the pictures the game gives.
pub const PICTURE_PREFIX: &str = "kjkshot/now/";
/// A save's screenshot, in its folder.
pub const SHOT_FILE: &str = "screen.png";

/// Whether the texture `name` is a save's screenshot, read from its folder.
fn is_save_shot(name: &str) -> bool {
    name.starts_with(SHOT_PREFIX) && !name.starts_with(PICTURE_PREFIX)
}

/// Whether the texture `name` is a picture the game gave.
fn is_picture(name: &str) -> bool {
    name.starts_with(PICTURE_PREFIX)
}

/// Whether the texture `name` is a body of the datapad, made for one
/// window height (`components::datapad`).
fn is_datapad_body(name: &str) -> bool {
    name.strip_prefix(crate::components::datapad::PREFIX)
        .is_some_and(|name| name.starts_with(crate::components::datapad::BODY_NAME))
}

/// Whether the texture `name` is one the datapad makes for one window
/// height: a body or the screen's scan lines (`components::datapad`).
fn is_datapad_sized(name: &str) -> bool {
    is_datapad_body(name)
        || name
            .strip_prefix(crate::components::datapad::PREFIX)
            .is_some_and(|name| name.starts_with(crate::components::datapad::LINES))
}

/// Whether `font`'s upper-byte glyphs (`0xC0..=0xFF`, used for Cyrillic and
/// Western accented letters) hold distinct shapes rather than a repeated
/// missing-glyph placeholder box.
fn has_upper_glyphs(font: &Font, pixels: &Pixels) -> bool {
    if font.glyphs.len() <= 0xC0 || pixels.width == 0 || pixels.height == 0 {
        return false;
    }
    let alpha_shaped = pixels.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 240);
    let (w, h) = (pixels.width as usize, pixels.height as usize);
    let mut seen = std::collections::BTreeSet::new();
    for glyph in &font.glyphs[0xC0..font.glyphs.len().min(256)] {
        let x0 = ((glyph.uv[0].min(glyph.uv[2]) * w as f32).round() as isize).clamp(0, w as isize)
            as usize;
        let x1 = ((glyph.uv[0].max(glyph.uv[2]) * w as f32).round() as isize).clamp(0, w as isize)
            as usize;
        let y0 = ((glyph.uv[1].min(glyph.uv[3]) * h as f32).round() as isize).clamp(0, h as isize)
            as usize;
        let y1 = ((glyph.uv[1].max(glyph.uv[3]) * h as f32).round() as isize).clamp(0, h as isize)
            as usize;
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let mut bits = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            for x in x0..x1 {
                let p = &pixels.rgba[(y * w + x) * 4..];
                let lit = if alpha_shaped {
                    p[3] > 128
                } else {
                    p[0].max(p[1]).max(p[2]) > 128
                };
                bits.push(u8::from(lit));
            }
        }
        seen.insert((x1 - x0, y1 - y0, bits));
        if seen.len() >= 16 {
            return true;
        }
    }
    false
}

/// What screens draw from: textures, fonts, text, and layouts by name.
pub trait Assets: Textures {
    /// The layout a screen named `name` draws, and where it was read.
    fn layout(&mut self, name: &str) -> Result<(Gui, Source), String>;
    /// The layout `name` as `source` has it (one drawn under a screen's).
    fn layout_in(&mut self, name: &str, source: Source) -> Result<Gui, String>;
    /// Whether kjk's overrides of KOTOR's layouts apply from now on
    /// (`layout_files`). Whether that changed anything.
    fn set_overrides(&mut self, _on: bool) -> bool {
        false
    }
    /// Whether the layout `name` read from `source` (`layout`) is a mod's
    /// (`Resolved::is_mod`), which the stack stretches plainly as KOTOR 2
    /// does, its pictures not kept in shape (`screen::stretch`).
    fn layout_is_mod(&self, _name: &str, _source: Source) -> bool {
        false
    }
    /// `layout`, with where the layout is placed in the window when a
    /// standalone layout's file says (`layout_files::Dock`). The game's
    /// assets read both in one parse. Others read the place from the file
    /// on its own.
    fn placed_layout(
        &mut self,
        name: &str,
    ) -> Result<(Gui, Source, Option<layout_files::Dock>), String> {
        let (gui, source) = self.layout(name)?;
        let dock = layout_files::standalone_text(name)
            .and_then(Result::ok)
            .and_then(|(label, text)| {
                let tokens = layout_files::Tokens::read().ok()?;
                match layout_files::parse(&label, &text, &tokens).ok()? {
                    layout_files::File::Standalone { root, .. } => root.dock,
                    layout_files::File::Override { .. } => None,
                }
            });
        Ok((gui, source, dock))
    }
}

impl Assets for GuiAssets {
    fn layout(&mut self, name: &str) -> Result<(Gui, Source), String> {
        self.screen_layout(name)
    }

    fn placed_layout(
        &mut self,
        name: &str,
    ) -> Result<(Gui, Source, Option<layout_files::Dock>), String> {
        self.placed_screen_layout(name)
    }

    /// The skin reads `name` by its KOTOR 2 name alone; the campaign reads
    /// it as named, else by its KOTOR 2 name (`screen_layout`).
    fn layout_is_mod(&self, name: &str, source: Source) -> bool {
        let resolver = self.resolver_of(source);
        let moved = skin::moved(name);
        let found = match source {
            Source::Skin => resolver.find(&moved, ResType::GUI),
            Source::Campaign => resolver
                .find(name, ResType::GUI)
                .or_else(|| resolver.find(&moved, ResType::GUI)),
        };
        found.is_some_and(|found| found.is_mod())
    }

    fn layout_in(&mut self, name: &str, source: Source) -> Result<Gui, String> {
        let mut gui = match source {
            Source::Skin => self.skin_layout(name)?,
            Source::Campaign => GuiAssets::layout(self, name)?,
        };
        self.override_layout(name, &mut gui)?;
        Ok(gui)
    }

    fn set_overrides(&mut self, on: bool) -> bool {
        GuiAssets::set_overrides(self, on)
    }
}

impl Textures for GuiAssets {
    fn tokens(&self) -> &crate::tokens::UiTokens {
        &self.tokens
    }

    fn scene(&mut self, view: &SceneView) -> Option<TextureId> {
        let at = match self.scenes.iter().position(|known| known == view) {
            Some(at) => at,
            None => {
                self.scenes.push(view.clone());
                self.scenes.len() - 1
            }
        };
        Some(TextureId(TextureId::SCENES + u32::try_from(at).ok()?))
    }

    fn text(&self, source: Source, strref: u32) -> Option<Vec<u8>> {
        let tlk = match (source, &self.skin) {
            (Source::Skin, Some(skin)) => skin.tlk.as_ref(),
            _ => self.tlk.as_ref(),
        };
        tlk?.text(strref).map(<[u8]>::to_vec)
    }

    fn texture(&mut self, source: Source, name: &str) -> Option<TextureId> {
        let side = self.side(source);
        let key = (
            side,
            self.owner_key(side),
            self.recoloured(side),
            name.to_ascii_lowercase(),
        );
        if let Some(known) = self.names.get(&key) {
            return *known;
        }
        // One body of the datapad is kept, that of the window's height now.
        if is_datapad_body(&key.3) {
            self.release_datapad_bodies();
        }
        let id = self.load(key.0, &key.3, false).map(|(id, _)| id);
        self.names.insert(key, id);
        id
    }

    fn size(&self, id: TextureId) -> (u32, u32) {
        self.pixels(id)
            .map_or((1, 1), |pixels| (pixels.width, pixels.height))
    }

    fn additive(&self, id: TextureId) -> bool {
        let index = (id.0 as usize).wrapping_sub(1);
        self.loaded
            .get(index)
            .is_some_and(|loaded| loaded.as_ref().is_some_and(|loaded| loaded.additive))
    }

    fn font(&mut self, source: Source, name: &str) -> Option<(TextureId, Arc<Font>)> {
        let by = self.sizing.text;
        if by == 1.0 {
            return self.own_font(source, name);
        }
        let key = (self.font_key(source, name), by.to_bits());
        if let Some(known) = self.scaled_fonts.get(&key) {
            return known.clone();
        }
        let font = self
            .own_font(source, name)
            .map(|(id, font)| (id, Arc::new(font.scaled(by))));
        self.scaled_fonts.insert(key, font.clone());
        font
    }

    fn code_page(&self) -> CodePage {
        self.code_page
    }

    fn sizing(&self) -> Sizing {
        self.sizing
    }

    fn set_sizing(&mut self, sizing: Sizing) {
        self.sizing = sizing;
    }

    /// KOTOR 2's art over a KOTOR 1 campaign.
    fn recoloured(&self, source: Source) -> bool {
        self.side(source) == Source::Skin
            && self.skin_game() == Game::Kotor2
            && self.game == Game::Kotor1
    }
}

fn read_layout(resolver: &Resolver, name: &str) -> Result<Gui, String> {
    let found = resolver
        .find(name, ResType::GUI)
        .ok_or(format!("{name}.gui: not found"))?;
    parse_layout(name, found.location)
}

fn parse_layout(name: &str, location: &Location) -> Result<Gui, String> {
    let bytes = location.read().map_err(|error| error.to_string())?;
    Gui::parse(&bytes).map_err(|error| format!("{name}.gui: {error}"))
}

/// Formats a weapon's base damage line (`"Damage: Energy, 2-16"`) from
/// the localized `"Damage"` heading, `baseitems.2da`'s `damageflags` bits,
/// `dice` and `sides`, and lookups for campaign strrefs and custom
/// `iprp_damagetype.2da` rows (`bit >= 13`).
pub fn format_weapon_damage(
    flags: u32,
    dice: i64,
    sides: i64,
    mut strref: impl FnMut(u32) -> Option<Vec<u8>>,
    mut extra_type: impl FnMut(usize) -> Option<Vec<u8>>,
) -> Vec<u8> {
    let mut line = strref(DAMAGE)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| b"Damage".to_vec());
    line.extend_from_slice(b": ");
    if flags & PHYSICAL_DAMAGE_BITS != 0
        && let Some(name) = strref(DAMAGE_PHYSICAL).filter(|name| !name.is_empty())
    {
        line.extend(name);
        line.extend_from_slice(b", ");
    }
    for bit in 3..u32::BITS {
        if flags & (1u32 << bit) == 0 {
            continue;
        }
        let name = if bit < KNOWN_DAMAGE_BITS {
            strref(DAMAGE_TYPE_BASE + bit)
        } else {
            extra_type(bit as usize)
        };
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            line.extend(name);
            line.extend_from_slice(b", ");
        }
    }
    line.extend(format!("{}-{}", dice, dice * sides).into_bytes());
    line
}

/// What a 2DA cell that `GuiAssets::cell_text_or_written` reads holds. A
/// cell that is a whole number, and nothing else, is a strref: `Ok` with
/// the strref, or with none when the number is below 0 or too large. Any
/// other cell is words written into it, `Err` with the words. A cell such
/// as "3 Moons" used to be read as the strref 3, because only its leading
/// digits were read.
pub fn strref_or_words(cell: &str) -> Result<Option<u32>, &str> {
    let cell = cell.trim();
    match cell.parse::<i64>() {
        Ok(number) => Ok(u32::try_from(number).ok()),
        Err(_) => Err(cell),
    }
}
