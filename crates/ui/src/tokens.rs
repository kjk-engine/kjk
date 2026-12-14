//! Runtime UI design tokens parsed from `data/ui/tokens.json` and layered
//! with enabled mod overrides (`ui/tokens.json`) through the active VFS
//! resolver.
//!
//! Tokens are stored on `GuiAssets` (`assets.tokens()`) and passed through
//! `Textures::tokens()`, never mutated in a process-wide global, so parallel
//! tests in `approved_tests` remain race-free.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use fmt_odyssey::gui::Border;

use crate::paint::{Catalogue, Device, Outline, Palette};
use crate::token_types::{self, Token};

/// Embedded first-party `data/ui/tokens.json` compiled into the binary.
pub const EMBEDDED_TOKENS_JSON: &str = include_str!("../../../data/ui/tokens.json");

/// A nine-slice border (`com.kjk.nineSlice`): the texture of its corners,
/// the texture of its edges, and how wide their art is, in layout pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NineSlice {
    pub corner: String,
    pub edge: String,
    pub width: i32,
}

impl NineSlice {
    /// A KOTOR border drawn with these corners and edges, and nothing else set.
    pub fn border(&self) -> Border {
        Border {
            corner: self.corner.clone(),
            edge: self.edge.clone(),
            dimension: self.width,
            ..Border::default()
        }
    }
}

/// Diagnostic emitted when two mods override the same UI token leaf key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenDiagnostic {
    pub token: String,
    pub earlier_mod: String,
    pub winner_mod: String,
}

/// Result of layering built-in mode tokens and VFS mod `ui/tokens.json` files
/// over the embedded default tokens.
#[derive(Debug, Clone)]
pub struct LayeredTokens {
    pub tokens: Arc<UiTokens>,
    pub owners: BTreeMap<String, String>,
    pub diagnostics: Vec<TokenDiagnostic>,
    pub errors: Vec<String>,
    /// True only when at least one VFS mod overlay applied tokens.
    pub from_vfs: bool,
}

/// Runtime UI design tokens owned by `GuiAssets` (defaulting to
/// [`UiTokens::embedded`]).
#[derive(Debug, Clone, PartialEq)]
pub struct UiTokens {
    pub k1: Palette,
    pub tsl: Palette,
    pub tsl_layout: Palette,
    pub tsl_engine: Palette,
    pub refused: [f32; 3],
    pub datapad_glass: [f32; 4],
    pub datapad_tint_k1: [f32; 4],
    pub datapad_tint_tsl: [f32; 4],
    pub catalogue: Catalogue,
    pub colours: BTreeMap<String, [f32; 3]>,
    pub colour_alphas: BTreeMap<String, f32>,
    pub fonts: BTreeMap<String, String>,
    pub font_sizes: BTreeMap<String, f32>,
    pub textures: BTreeMap<String, String>,
    pub borders: BTreeMap<String, NineSlice>,
    pub sounds: BTreeMap<String, String>,
    /// Generic numeric UI tokens (for example `dialog.letterbox`, `number.*`,
    /// or custom mod numeric tokens parsed once at profile mount).
    pub numbers: BTreeMap<String, f32>,
    /// Cached fast-path scale/opacity (`0.0..=1.0`) of the stock dialogue
    /// screen's top and bottom letterbox bars (`numbers["dialog.letterbox"]`;
    /// default `1.0`).
    pub dialog_letterbox: f32,
}

impl Default for UiTokens {
    fn default() -> Self {
        Self::embedded().as_ref().clone()
    }
}

impl UiTokens {
    /// Parses and caches the embedded first-party `data/ui/tokens.json` once.
    pub fn embedded() -> &'static Arc<UiTokens> {
        static EMBEDDED: OnceLock<Arc<UiTokens>> = OnceLock::new();
        EMBEDDED.get_or_init(|| {
            Arc::new(
                Self::parse(EMBEDDED_TOKENS_JSON)
                    .expect("embedded data/ui/tokens.json must be valid"),
            )
        })
    }

    /// Parses a full `tokens.json` document into [`UiTokens`].
    pub fn parse(text: &str) -> Result<UiTokens, String> {
        let json: serde_json::Value =
            serde_json::from_str(text).map_err(|err| format!("tokens.json: {err}"))?;
        let mut colours = BTreeMap::new();
        let mut colour_alphas = BTreeMap::new();
        walk_json(&json["color"], "color", &mut |name, value| {
            let (rgb, alpha) = read_colour_value_rgba(name, value)?;
            colours.insert(name.to_string(), rgb);
            if let Some(a) = alpha {
                colour_alphas.insert(name.to_string(), a);
            }
            Ok(())
        })?;
        let mut fonts = BTreeMap::new();
        let mut font_sizes = BTreeMap::new();
        walk_json(&json["font"], "font", &mut |name, value| {
            let font = value["$value"]
                .as_str()
                .ok_or_else(|| format!("tokens.json: {name}: `$value` must be a string"))?;
            fonts.insert(name.to_string(), font.to_string());
            let size = &value["$extensions"]["com.kjk.bitmapFont"]["size"];
            if !size.is_null() {
                let s = size
                    .as_f64()
                    .map(|v| v as f32)
                    .filter(|s| crate::layout_files::TEXT_SIZES.contains(s))
                    .ok_or_else(|| {
                        format!(
                            "tokens.json: {name}: font `size` must be between {} and {}",
                            crate::layout_files::TEXT_SIZES.start(),
                            crate::layout_files::TEXT_SIZES.end()
                        )
                    })?;
                font_sizes.insert(name.to_string(), s);
            }
            Ok(())
        })?;
        let mut textures = BTreeMap::new();
        let mut borders = BTreeMap::new();
        let mut sounds = BTreeMap::new();
        for (group, key, token) in
            token_types::all(&json).map_err(|e| format!("tokens.json: {e}"))?
        {
            match (group, token) {
                ("texture", Token::Texture(v)) => {
                    textures.insert(key, v);
                }
                (
                    "border",
                    Token::NineSlice {
                        corner,
                        edge,
                        width,
                    },
                ) => {
                    borders.insert(
                        key,
                        NineSlice {
                            corner,
                            edge,
                            width,
                        },
                    );
                }
                ("sound", Token::Sound(v)) => {
                    sounds.insert(key, v);
                }
                _ => {}
            }
        }
        let mut numbers = BTreeMap::new();
        if let Some(root_obj) = json.as_object() {
            for (group, child) in root_obj {
                if group.starts_with('$')
                    || matches!(
                        group.as_str(),
                        "color" | "font" | "texture" | "border" | "sound"
                    )
                {
                    continue;
                }
                walk_json(child, group, &mut |name, value| {
                    if let Some(num) = read_numeric_token(name, value, "tokens.json")? {
                        numbers.insert(name.to_string(), num);
                    }
                    Ok(())
                })?;
            }
        }
        let mut out = UiTokens {
            k1: Palette {
                base: [0.0; 3],
                hilight: [0.0; 3],
                disabled: [0.0; 3],
                panel: [0.0; 3],
            },
            tsl: Palette {
                base: [0.0; 3],
                hilight: [0.0; 3],
                disabled: [0.0; 3],
                panel: [0.0; 3],
            },
            tsl_layout: Palette {
                base: [0.0; 3],
                hilight: [0.0; 3],
                disabled: [0.0; 3],
                panel: [0.0; 3],
            },
            tsl_engine: Palette {
                base: [0.0; 3],
                hilight: [0.0; 3],
                disabled: [0.0; 3],
                panel: [0.0; 3],
            },
            refused: [0.0; 3],
            datapad_glass: [0.0, 0.0, 0.0, 1.0],
            datapad_tint_k1: [0.0, 0.0, 0.0, 1.0],
            datapad_tint_tsl: [0.0, 0.0, 0.0, 1.0],
            catalogue: Catalogue {
                label: [0.0; 3],
                value: [0.0; 3],
                key: [0.0; 3],
                plate: [0.0; 3],
                divider: [0.0; 3],
                device: Device {
                    body: [0.0; 3],
                    solid: [0.0; 3],
                    control: [0.0; 3],
                    line: [0.0; 3],
                },
                stripes: [[0.0; 3]; 2],
                outline: Outline {
                    screens: [[0.0; 3]; 4],
                    focus: [0.0; 3],
                    tag_plate: [0.0; 3],
                },
            },
            colours,
            colour_alphas,
            fonts,
            font_sizes,
            textures,
            borders,
            sounds,
            numbers,
            dialog_letterbox: 1.0,
        };
        out.rebuild_derived()?;
        Ok(out)
    }

    /// Merges a partial mod `ui/tokens.json` override into `self`, updating
    /// derived palettes/catalogue colours and reporting last-mod-wins conflicts.
    pub fn apply_override_json(
        &mut self,
        mod_id: &str,
        text: &str,
        owners: &mut BTreeMap<String, String>,
        diagnostics: &mut Vec<TokenDiagnostic>,
    ) -> Result<(), String> {
        let json: serde_json::Value =
            serde_json::from_str(text).map_err(|err| format!("{mod_id}/ui/tokens.json: {err}"))?;
        let obj = json
            .as_object()
            .ok_or_else(|| format!("{mod_id}/ui/tokens.json: root must be a JSON object"))?;

        let mut record_write = |token_key: String| {
            if let Some(earlier) = owners.insert(token_key.clone(), mod_id.to_string())
                && earlier != mod_id
            {
                diagnostics.push(TokenDiagnostic {
                    token: token_key,
                    earlier_mod: earlier,
                    winner_mod: mod_id.to_string(),
                });
            }
        };

        if let Some(color_val) = obj.get("color") {
            walk_json(color_val, "color", &mut |name, value| {
                let (rgb, alpha) = read_colour_value_rgba(name, value)?;
                self.colours.insert(name.to_string(), rgb);
                if let Some(a) = alpha {
                    self.colour_alphas.insert(name.to_string(), a);
                }
                record_write(name.to_string());
                Ok(())
            })?;
        }
        if let Some(font_val) = obj.get("font") {
            walk_json(font_val, "font", &mut |name, value| {
                let font = value["$value"].as_str().ok_or_else(|| {
                    format!("{mod_id}/ui/tokens.json: {name}: `$value` must be a string")
                })?;
                self.fonts.insert(name.to_string(), font.to_string());
                let size = &value["$extensions"]["com.kjk.bitmapFont"]["size"];
                if !size.is_null() {
                    let s = size
                        .as_f64()
                        .map(|v| v as f32)
                        .filter(|s| crate::layout_files::TEXT_SIZES.contains(s))
                        .ok_or_else(|| {
                            format!("{mod_id}/ui/tokens.json: {name}: invalid font `size`")
                        })?;
                    self.font_sizes.insert(name.to_string(), s);
                }
                record_write(name.to_string());
                Ok(())
            })?;
        }
        for (group, key, token) in
            token_types::all(&json).map_err(|err| format!("{mod_id}/ui/tokens.json: {err}"))?
        {
            match (group, token) {
                ("texture", Token::Texture(v)) => {
                    self.textures.insert(key.clone(), v);
                }
                (
                    "border",
                    Token::NineSlice {
                        corner,
                        edge,
                        width,
                    },
                ) => {
                    self.borders.insert(
                        key.clone(),
                        NineSlice {
                            corner,
                            edge,
                            width,
                        },
                    );
                }
                ("sound", Token::Sound(v)) => {
                    self.sounds.insert(key.clone(), v);
                }
                _ => {}
            }
            record_write(format!("{group}.{key}"));
        }
        let source = format!("{mod_id}/ui/tokens.json");
        for (group, child) in obj {
            if group.starts_with('$')
                || matches!(
                    group.as_str(),
                    "color" | "font" | "texture" | "border" | "sound"
                )
            {
                continue;
            }
            walk_json(child, group, &mut |name, value| {
                if let Some(num) = read_numeric_token(name, value, &source)? {
                    self.numbers.insert(name.to_string(), num);
                    record_write(name.to_string());
                }
                Ok(())
            })?;
        }
        self.rebuild_derived()
    }

    /// Layers every enabled mod's `ui/tokens.json` from `resolver.overlay_dirs`
    /// onto the embedded defaults in load order. Malformed mod files are
    /// isolated into `errors` without discarding earlier valid layers.
    pub fn layer_from_vfs(
        resolver: &vfs::resolver::Resolver,
    ) -> (Arc<UiTokens>, Vec<TokenDiagnostic>, Vec<String>) {
        let (tokens, _owners, diagnostics, errors) = Self::layer_from_vfs_with_owners(resolver);
        (tokens, diagnostics, errors)
    }

    /// Like [`Self::layer_from_vfs`], also returning the winning mod ID for
    /// every token leaf key overridden or added by an enabled mod.
    pub fn layer_from_vfs_with_owners(
        resolver: &vfs::resolver::Resolver,
    ) -> (
        Arc<UiTokens>,
        BTreeMap<String, String>,
        Vec<TokenDiagnostic>,
        Vec<String>,
    ) {
        let layered = Self::layer_from_vfs_with_builtins(resolver, &[]);
        (
            layered.tokens,
            layered.owners,
            layered.diagnostics,
            layered.errors,
        )
    }

    /// Layers built-in mode `tokens.json` overlays (such as Classic combat) and
    /// then enabled VFS mod `ui/tokens.json` overlays onto embedded defaults.
    ///
    /// Any VFS overlay whose mod id matches a built-in layer is skipped so
    /// transitional profiles do not duplicate or conflict with built-in tokens.
    pub fn layer_from_vfs_with_builtins(
        resolver: &vfs::resolver::Resolver,
        builtins: &[(&str, &str)],
    ) -> LayeredTokens {
        if resolver.overlay_dirs.is_empty() && builtins.is_empty() {
            return LayeredTokens {
                tokens: Arc::clone(Self::embedded()),
                owners: BTreeMap::new(),
                diagnostics: Vec::new(),
                errors: Vec::new(),
                from_vfs: false,
            };
        }
        let mut merged = Self::embedded().as_ref().clone();
        let mut owners = BTreeMap::new();
        let mut diagnostics = Vec::new();
        let mut errors = Vec::new();
        let mut any_applied = false;
        let mut from_vfs = false;

        for &(mod_name, text) in builtins {
            let mut candidate = merged.clone();
            let mut cand_owners = owners.clone();
            let mut cand_diags = Vec::new();
            match candidate.apply_override_json(mod_name, text, &mut cand_owners, &mut cand_diags) {
                Ok(()) => {
                    merged = candidate;
                    owners = cand_owners;
                    diagnostics.extend(cand_diags);
                    any_applied = true;
                }
                Err(err) => errors.push(err),
            }
        }

        for (mod_name, dir_index) in &resolver.overlay_dirs {
            if builtins
                .iter()
                .any(|(builtin_id, _)| builtin_id.eq_ignore_ascii_case(mod_name))
            {
                continue;
            }
            let Some(path) = dir_index.get("ui/tokens.json") else {
                continue;
            };
            let text = match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(err) => {
                    errors.push(format!("{mod_name}/ui/tokens.json: {err}"));
                    continue;
                }
            };
            let mut candidate = merged.clone();
            let mut cand_owners = owners.clone();
            let mut cand_diags = Vec::new();
            match candidate.apply_override_json(mod_name, &text, &mut cand_owners, &mut cand_diags)
            {
                Ok(()) => {
                    merged = candidate;
                    owners = cand_owners;
                    diagnostics.extend(cand_diags);
                    any_applied = true;
                    from_vfs = true;
                }
                Err(err) => errors.push(err),
            }
        }
        let tokens = if any_applied {
            Arc::new(merged)
        } else {
            Arc::clone(Self::embedded())
        };
        LayeredTokens {
            tokens,
            owners,
            diagnostics,
            errors,
            from_vfs,
        }
    }

    /// Palette for `game` from this token table.
    pub fn palette_of(&self, game: vfs::Game) -> Palette {
        match game {
            vfs::Game::Kotor2 => self.tsl,
            _ => self.k1,
        }
    }

    /// Looks up a texture token by key (for example `"arrow-minus"`), falling
    /// back to embedded defaults if missing.
    pub fn texture(&self, key: &str) -> &str {
        self.textures
            .get(key)
            .or_else(|| Self::embedded().textures.get(key))
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Looks up a nine-slice border token by key (for example `"rim"`).
    pub fn border(&self, key: &str) -> &NineSlice {
        self.borders
            .get(key)
            .or_else(|| Self::embedded().borders.get(key))
            .expect("embedded tokens.json defines standard borders")
    }

    /// Looks up a sound token by key (for example `"quest-new"`).
    pub fn sound(&self, key: &str) -> &str {
        self.sounds
            .get(key)
            .or_else(|| Self::embedded().sounds.get(key))
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Looks up a numeric token by dotted key (for example `"dialog.letterbox"`
    /// or `"hud.wheel_radius"`), returning `default` when absent.
    pub fn number(&self, key: &str, default: f32) -> f32 {
        self.numbers
            .get(key)
            .copied()
            .or_else(|| Self::embedded().numbers.get(key).copied())
            .unwrap_or(default)
    }

    /// Builds a [`crate::layout_files::Tokens`] view directly from these
    /// runtime tokens so mod layouts can reference custom mod color and font
    /// tokens defined in `ui/tokens.json`.
    pub fn as_layout_tokens(&self) -> crate::layout_files::Tokens {
        crate::layout_files::Tokens::from_parts(
            self.colours.clone(),
            self.fonts.clone(),
            self.font_sizes.clone(),
        )
    }

    fn rebuild_derived(&mut self) -> Result<(), String> {
        let col = |key: &str| -> Result<[f32; 3], String> {
            self.colours
                .get(key)
                .copied()
                .ok_or_else(|| format!("tokens.json missing required color `{key}`"))
        };
        let pal = |prefix: &str| -> Result<Palette, String> {
            Ok(Palette {
                base: col(&format!("color.{prefix}.base"))?,
                hilight: col(&format!("color.{prefix}.hilight"))?,
                disabled: col(&format!("color.{prefix}.disabled"))?,
                panel: col(&format!("color.{prefix}.panel"))?,
            })
        };
        self.k1 = pal("k1")?;
        self.tsl = pal("tsl")?;
        self.tsl_layout = pal("tsl-layout")?;
        self.tsl_engine = pal("tsl-engine")?;
        self.refused = col("color.refused")?;
        let rgba = |key: &str| -> Result<[f32; 4], String> {
            let [r, g, b] = col(key)?;
            let a = self.colour_alphas.get(key).copied().unwrap_or(1.0);
            Ok([r, g, b, a])
        };
        self.datapad_glass = rgba("color.datapad.glass")?;
        self.datapad_tint_k1 = rgba("color.datapad.tint-k1")?;
        self.datapad_tint_tsl = rgba("color.datapad.tint-tsl")?;
        self.catalogue = Catalogue {
            label: col("color.catalogue.label")?,
            value: col("color.catalogue.value")?,
            key: col("color.catalogue.key")?,
            plate: col("color.catalogue.plate")?,
            divider: col("color.catalogue.divider")?,
            device: Device {
                body: col("color.catalogue.device.body")?,
                solid: col("color.catalogue.device.solid")?,
                control: col("color.catalogue.device.control")?,
                line: col("color.catalogue.device.line")?,
            },
            stripes: [
                col("color.catalogue.stripes.dark")?,
                col("color.catalogue.stripes.light")?,
            ],
            outline: Outline {
                screens: [
                    col("color.catalogue.outline.screen-1")?,
                    col("color.catalogue.outline.screen-2")?,
                    col("color.catalogue.outline.screen-3")?,
                    col("color.catalogue.outline.screen-4")?,
                ],
                focus: col("color.catalogue.outline.focus")?,
                tag_plate: col("color.catalogue.outline.tag-plate")?,
            },
        };
        self.dialog_letterbox = self
            .numbers
            .get("dialog.letterbox")
            .copied()
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        Ok(())
    }
}

fn read_colour_value_rgba(
    name: &str,
    value: &serde_json::Value,
) -> Result<([f32; 3], Option<f32>), String> {
    if let Some(hex) = value["$value"].as_str().and_then(|s| s.strip_prefix('#')) {
        let bytes = (hex.len() == 6)
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten()
            .ok_or_else(|| format!("tokens.json: {name}: invalid hex colour #{hex}"))?;
        return Ok((
            [16, 8, 0].map(|shift| ((bytes >> shift) & 0xff) as f32 / 255.0),
            None,
        ));
    }
    let components = value["$value"]["components"]
        .as_array()
        .ok_or_else(|| format!("tokens.json: {name}: missing `$value.components`"))?;
    if components.len() != 3 {
        return Err(format!("tokens.json: {name}: colour needs 3 components"));
    }
    let mut rgb = [0.0f32; 3];
    for (slot, c) in rgb.iter_mut().zip(components) {
        let v = c
            .as_f64()
            .ok_or_else(|| format!("tokens.json: {name}: colour component must be a number"))?
            as f32;
        if !(0.0..=1.0).contains(&v) {
            return Err(format!(
                "tokens.json: {name}: colour component {v} out of 0..=1 range"
            ));
        }
        *slot = v;
    }
    let alpha = value["$value"]["alpha"]
        .as_f64()
        .map(|a| (a as f32).clamp(0.0, 1.0));
    Ok((rgb, alpha))
}

fn walk_json(
    value: &serde_json::Value,
    prefix: &str,
    visit: &mut impl FnMut(&str, &serde_json::Value) -> Result<(), String>,
) -> Result<(), String> {
    let Some(map) = value.as_object() else {
        return Ok(());
    };
    if map.contains_key("$value") {
        return visit(prefix, value);
    }
    for (key, child) in map {
        if key.starts_with('$') {
            continue;
        }
        walk_json(child, &format!("{prefix}.{key}"), visit)?;
    }
    Ok(())
}

/// Runtime accessors for standard texture tokens (embedded defaults; screens
/// with `GuiAssets` read from `assets.tokens()`).
pub mod texture {
    use super::UiTokens;

    pub fn arrow_minus() -> &'static str {
        UiTokens::embedded().texture("arrow-minus")
    }
    pub fn arrow_plus() -> &'static str {
        UiTokens::embedded().texture("arrow-plus")
    }
}

/// Runtime accessors for standard nine-slice border tokens.
pub mod border {
    use super::{NineSlice, UiTokens};

    pub fn rim() -> &'static NineSlice {
        UiTokens::embedded().border("rim")
    }
}

fn read_numeric_token(
    name: &str,
    value: &serde_json::Value,
    source: &str,
) -> Result<Option<f32>, String> {
    let raw = &value["$value"];
    let explicit_number = value["$type"].as_str() == Some("number");
    if raw.is_null() {
        return Ok(None);
    }
    if name == "dialog.letterbox" {
        let Some(num) = raw.as_f64() else {
            return Err(format!(
                "{source}: dialog.letterbox: `$value` must be a number in 0..=1"
            ));
        };
        if !num.is_finite() || !(0.0..=1.0).contains(&num) {
            return Err(format!(
                "{source}: dialog.letterbox: `$value` must be in 0..=1"
            ));
        }
        return Ok(Some(num as f32));
    }
    if let Some(num) = raw.as_f64() {
        if !num.is_finite() {
            return Err(format!(
                "{source}: {name}: `$value` must be a finite number"
            ));
        }
        return Ok(Some(num as f32));
    }
    if explicit_number {
        return Err(format!("{source}: {name}: `$value` must be a number"));
    }
    Ok(None)
}

/// Runtime accessors for standard UI sound tokens.
pub mod sound {
    use super::UiTokens;

    pub fn quest_new() -> &'static str {
        UiTokens::embedded().sound("quest-new")
    }
    pub fn quest_complete() -> &'static str {
        UiTokens::embedded().sound("quest-complete")
    }
    pub fn pazaak_draw() -> &'static str {
        UiTokens::embedded().sound("pazaak-draw")
    }
    pub fn pazaak_side() -> &'static str {
        UiTokens::embedded().sound("pazaak-side")
    }
    pub fn pazaak_turn() -> &'static str {
        UiTokens::embedded().sound("pazaak-turn")
    }
    pub fn pazaak_set_won() -> &'static str {
        UiTokens::embedded().sound("pazaak-set-won")
    }
    pub fn pazaak_set_lost() -> &'static str {
        UiTokens::embedded().sound("pazaak-set-lost")
    }
    pub fn pazaak_match_won() -> &'static str {
        UiTokens::embedded().sound("pazaak-match-won")
    }
    pub fn pazaak_match_lost() -> &'static str {
        UiTokens::embedded().sound("pazaak-match-lost")
    }
}
