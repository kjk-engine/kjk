//! What a mesh's surface is (opaque, cut out, blended, glowing, water...),
//! decided from its model and its textures. The main material draws each
//! kind its own way. The views and the passes decide by it as well.

use asset_odyssey::texture::{Blending, TextureFacts};
use bevy::math::Vec4;

/// How a surface is drawn. A new one goes in `Surface::ALL` too, so the
/// pipeline warm-up (`warmup`) compiles it before play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Surface {
    /// No alpha: replaces what is behind.
    #[default]
    Opaque,
    /// Opaque pass, blended by the texture's alpha; alpha 0 is discarded
    /// (reone) so it does not hide what is drawn later.
    OpaqueAlpha,
    /// An env-mapped texture's alpha is the env map's mask, not coverage:
    /// opaque, with the env map added where alpha is low.
    OpaqueEnvMasked,
    /// A punch-through texture (TXI `blending punchthrough`): opaque, not
    /// blended, with its texels of alpha 0.35 or less left out
    /// (`PUNCH_THROUGH_CUT`). KOTOR's executable blends nothing for a
    /// punch-through texture and draws it with the alpha test "greater than
    /// 0.35", so its texels are either solid or gone.
    Cutout,
    /// Transparent pass, alpha-blended, no depth writes.
    Blend,
    /// Transparent pass, `src × src alpha + dst` (the executable's blend
    /// table for a TXI `blending additive`: `GL_SRC_ALPHA, GL_ONE`), no
    /// depth writes.
    Additive,
    /// Transparent pass, `src + dst` (Quake 3 `blendFunc GL_ONE GL_ONE`,
    /// JA's saber glow and core), unlit, no depth writes.
    AddOne,
    /// Transparent pass, alpha-blended by the texture's alpha times the
    /// vertex alpha and tinted by the vertex colour (Quake 3 `blendFunc
    /// GL_SRC_ALPHA GL_ONE_MINUS_SRC_ALPHA` with `rgbGen vertex`, which
    /// brings `alphaGen vertex`: JA's sprites that fade by alpha), unlit,
    /// no depth writes.
    BlendVertex,
    /// Transparent pass, `src × src alpha + dst`: KOTOR's `lighten`
    /// particles, white flipbooks whose shape is their alpha, tinted and
    /// faded by the vertex colour and alpha; unlit, no depth writes. (A
    /// max blend left the character sheet's red fog far darker than the
    /// game's.)
    Lighten,
    /// Transparent pass, `src × dst + dst × src` (Quake 3 `blendFunc
    /// GL_DST_COLOR GL_SRC_COLOR`: JA's saber burn marks), unlit, no depth
    /// writes: twice the texture times what is behind, on the encoded
    /// values as the game's framebuffer had them.
    Modulate,
}

impl Surface {
    pub const ALL: [Surface; 10] = [
        Surface::Opaque,
        Surface::OpaqueAlpha,
        Surface::OpaqueEnvMasked,
        Surface::Cutout,
        Surface::Blend,
        Surface::Additive,
        Surface::AddOne,
        Surface::BlendVertex,
        Surface::Lighten,
        Surface::Modulate,
    ];

    /// Whether its texture's alpha cuts holes in it (a grate, a railing,
    /// foliage, alpha-cut hair): one of the opaque pass's surfaces drawn
    /// through its alpha.
    pub fn is_cut(self) -> bool {
        matches!(self, Surface::Cutout | Surface::OpaqueAlpha)
    }

    /// Whether it is one of the opaque pass's surfaces, which write depth,
    /// whether or not they blend by their alpha.
    pub fn is_opaque(self) -> bool {
        matches!(
            self,
            Surface::Opaque | Surface::OpaqueAlpha | Surface::OpaqueEnvMasked | Surface::Cutout
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Surface::Opaque => "opaque",
            Surface::OpaqueAlpha => "opaque_alpha",
            Surface::OpaqueEnvMasked => "opaque_envmap_masked",
            Surface::Cutout => "cutout",
            Surface::Blend => "blend",
            Surface::Additive => "additive",
            Surface::AddOne => "add_one",
            Surface::BlendVertex => "blend_vertex",
            Surface::Lighten => "lighten",
            Surface::Modulate => "modulate",
        }
    }

    pub fn from_name(name: &str) -> Option<Surface> {
        Surface::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// A mesh's surface from its transparency hint and the facts of the
/// textures that loaded (diffuse and lightmap), as xoreos combines them,
/// but for alpha: the diffuse's alpha is coverage (and `alphamean` not 1),
/// whatever the lightmap's; a lightmap's own only when no diffuse loaded
/// (Manaan's `m26mg_01a`, as before). xoreos asks every texture for alpha, so a
/// lightmap (never with alpha) made a lightmapped mesh opaque; the game
/// cuts it out by its diffuse (High Quality Skyboxes II's Taris building
/// cards, `m02aa_10b`, lightmapped planes whose DXT5 hides a black field and
/// the author's mark). Decal only when every texture is one; additive when any texture says so, with
/// alpha or without, as KOTOR's executable reads a texture's TXI (xoreos
/// only without). KOTOR meshes always carry a hint. A hint above 1 makes a
/// mesh transparent when its texture has alpha, and so does a decal. A
/// skinned mesh (`skinned`) is not made transparent by its hint. A
/// character's skin is one closed mesh that a draw without depth shows
/// through itself (TSL's `pfhc06` carries 2 on its whole head, and its mouth
/// and nose showed through its face), so it blends with the depth kept
/// (`OpaqueAlpha`). Hint 1 does not either: TSL's heads carry it on the
/// whole face (`head_geo`, its hair 2), which drawn without depth showed its
/// mouth and eye sockets through it; as reone has it, the texture's alpha
/// decides (`OpaqueAlpha`), the depth kept. Deviation: an additive mesh without a hint is drawn in
/// the transparent pass too (xoreos draws it in the opaque pass, in object
/// order); the coverage report counts them. A bump-mapped texture's alpha
/// is its bump's mask, not coverage: opaque, as reone has it (xoreos ignores the bump map and
/// blends by it, so the Hutts and the rancor showed through); reone still
/// discards its alpha-0 texels, which would leave pinholes, so none are.
/// A punch-through diffuse with alpha is cut out (`Cutout`), as KOTOR's
/// executable draws it: the Wookiees' fur. Blended, its faint edges wrote
/// depth and hid the parts of the body drawn after them.
pub fn surface(
    (hint, skinned): (u32, bool),
    mesh_alpha: f32,
    (diffuse, loaded): (Option<&TextureFacts>, &[&TextureFacts]),
) -> Surface {
    surface_for_lighting((hint, skinned), mesh_alpha, (diffuse, loaded), true)
}

/// Like [`surface`], choosing water blending by lighting mode: under Classic,
/// `wateralpha >= 1.0` textures draw as blended water (matching `main`), while
/// under Enhanced they remain opaque so reflections and shore SDFs work.
pub fn surface_for_lighting(
    (hint, skinned): (u32, bool),
    mesh_alpha: f32,
    (diffuse, loaded): (Option<&TextureFacts>, &[&TextureFacts]),
    enhanced: bool,
) -> Surface {
    if loaded.is_empty() {
        return if mesh_alpha < 1.0 {
            Surface::Blend
        } else {
            Surface::Opaque
        };
    }
    let coverage = diffuse.or(loaded.first().copied());
    let alpha = coverage.is_some_and(|facts| facts.alpha && facts.alpha_mean != Some(1.0));
    let punch_through = coverage.is_some_and(|facts| facts.blending == Blending::PunchThrough);
    let decal = loaded.iter().all(|facts| facts.decal);
    let additive = loaded
        .iter()
        .any(|facts| facts.blending == Blending::Additive);
    let envmap = loaded.iter().any(|facts| facts.envmap.is_some());
    let bumpmap = loaded.iter().any(|facts| facts.bumpmap.is_some());
    let water = water_for_lighting(diffuse, enhanced).is_some();
    if additive {
        Surface::Additive
    } else if water
        || decal
        || mesh_alpha < 1.0
        || (hint > 1 && !skinned && alpha && !envmap && !bumpmap)
    {
        Surface::Blend
    } else if alpha && envmap {
        Surface::OpaqueEnvMasked
    } else if alpha && punch_through {
        Surface::Cutout
    } else if (hint > 1 && skinned) || (alpha && !bumpmap) {
        Surface::OpaqueAlpha
    } else {
        Surface::Opaque
    }
}

/// The colour that a garment is dyed with, as a screen shows it. The hero
/// characters' clothes are meshes whose names start with `of_`. Such a mesh
/// keeps its dye in the place where a model file has the diffuse colour, and
/// the dye multiplies the garment's picture (`docs/CLOTHES.md`). None for any
/// other mesh, whose diffuse colour weighs the light instead.
pub fn garment_tint(node: &str, diffuse: [f32; 3]) -> Option<[f32; 3]> {
    let start = node.get(..3)?;
    start.eq_ignore_ascii_case("of_").then_some(diffuse)
}

/// A mesh's self-illumination as the games light it. A mesh whose diffuse
/// texture's TXI says `decal 1` glows at full light, whatever the model
/// gives it. KOTOR 2's executable sets the emitted colour of such a mesh
/// to white when it sets up the mesh's material. So a decal is drawn at its
/// texture's own colours, in a dark place too (a mod's glowing blade
/// texture, `decal 1` with `envmaptexture`).
pub fn decal_glow(self_illum: [f32; 3], diffuse: Option<&TextureFacts>) -> [f32; 3] {
    if diffuse.is_some_and(|facts| facts.decal) {
        [1.0; 3]
    } else {
        self_illum
    }
}

/// A diffuse texture drawn as water (`OdysseyMaterial::water`): its TXI's
/// `wateralpha` below 1 and the bump map it names, when it also names an env map.
pub fn water(diffuse: Option<&TextureFacts>) -> Option<(f32, &str)> {
    let facts = diffuse.filter(|facts| facts.envmap.is_some())?;
    let alpha = facts.water_alpha.filter(|alpha| *alpha < 1.0)?;
    Some((alpha, facts.bumpmap.as_deref()?))
}

/// Like [`water`], accepting `wateralpha >= 1.0` under Classic lighting so
/// ocean/water surfaces (`LMA_ocean`, `LUN_water01..03`, `LUZ_water02`,
/// `TEL_water01`) keep their bump-map ripples exactly as on `main`.
pub fn water_for_lighting(diffuse: Option<&TextureFacts>, enhanced: bool) -> Option<(f32, &str)> {
    if enhanced {
        water(diffuse)
    } else {
        let facts = diffuse.filter(|facts| facts.envmap.is_some())?;
        facts.water_alpha.zip(facts.bumpmap.as_deref())
    }
}

/// Painted ocean/sea texture names that ship without `wateralpha` TXIs
/// (such as Lehon's `lun_sea01..02` and Manaan's `lma_sea01..06`, `lma_ocean2`),
/// excluding unrelated props/creatures (`lma_seat01`, `c_seabeast01`, `lun_waves`).
fn is_painted_sea_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some((_, rest)) = lower.split_once('_') else {
        return false;
    };
    rest.strip_prefix("sea")
        .is_some_and(|tail| tail.as_bytes().first().is_some_and(u8::is_ascii_digit))
        || rest
            .strip_prefix("ocean")
            .is_some_and(|tail| tail.is_empty() || tail.bytes().all(|b| b.is_ascii_digit()))
}

/// Opaque ocean/water surfaces (`wateralpha >= 1.0` with bump + envmap, e.g.
/// Lehon `lun_water01..03`, Manaan `lma_ocean`, or painted ocean meshes like
/// `lun_sea01` / `lma_ocean2` that sit above or replace them).
pub fn is_opaque_water(texture: Option<&str>, diffuse: Option<&TextureFacts>) -> bool {
    if diffuse.is_some_and(|facts| {
        facts.water_alpha.is_some_and(|alpha| alpha >= 1.0)
            && facts.envmap.is_some()
            && facts.bumpmap.is_some()
    }) {
        return true;
    }
    texture.is_some_and(is_painted_sea_name)
        && diffuse.is_none_or(|facts| {
            facts.blending == Blending::Default && !facts.decal && facts.water_alpha.is_none()
        })
}

/// Shoreline transition textures with static shallow water painted on top of
/// wet sand or spanning the waterline (Lehon's `lun_sand02` and Telos's
/// `tel_sand02`), shaded by `water_modern` on the turquoise water portion in
/// Enhanced mode so ocean swells reach the beach.
///
/// `tel_sand02` is only used on Telos's floating shallow-water bridge mesh
/// (`231teld` `Box12`), so it matches even if a texture mod replaces it
/// without an alpha channel.
pub fn is_shore_water(texture: Option<&str>, diffuse: Option<&TextureFacts>) -> bool {
    let Some(name) = texture else {
        return false;
    };
    let standard = |facts: &TextureFacts| {
        facts.blending == Blending::Default && !facts.decal && facts.water_alpha.is_none()
    };
    if name.eq_ignore_ascii_case("lun_sand02") {
        diffuse.is_some_and(|facts| facts.alpha && standard(facts))
    } else if name.eq_ignore_ascii_case("tel_sand02") {
        diffuse.is_none_or(standard)
    } else {
        false
    }
}

/// Legacy flat shoreline wave-sprite emitter textures (`lun_waves`,
/// `lma_waves*`, `lda_waves*`), suppressed in Enhanced Modern Water mode.
pub fn is_legacy_wave_emitter(texture: &str) -> bool {
    texture
        .to_ascii_lowercase()
        .split_once('_')
        .is_some_and(|(_, rest)| rest.starts_with("waves"))
}

/// Whether a mesh is drawn, given whether it is part of a room, whether it
/// names a diffuse texture and a lightmap, and whether each of them loaded.
/// A room's mesh that names neither (its diffuse is `NULL`) is drawn
/// untextured in its material's colours. KOTOR 2's executable draws such a
/// mesh on its flat path, because its trimesh draw never asks for a
/// texture. The Ebon Hawk's rooms lie over such a plane. With the plane left
/// out, the hyperspace sky showed blue through the seams of the floor (issue
/// 441). Such a mesh that casts shadows (`shadow`) is not drawn: it is a
/// shadow caster, not a surface. Each room of the Dantooine enclave has one,
/// a box around the room whose faces look in. Drawn, its lid hid the sky
/// above the council chamber's round opening, where the original game shows
/// the sky. The Ebon Hawk's plane casts no shadow. A mesh that names a
/// texture of which none loaded is not drawn, as xoreos loads textures. An
/// untextured mesh of a creature, a placeable or a door is not drawn either,
/// a kjk choice until the original is compared.
pub fn mesh_drawn(
    (room, shadow): (bool, bool),
    (texture_named, texture_loaded): (bool, bool),
    (lightmap_named, lightmap_loaded): (bool, bool),
) -> bool {
    let names_none = !texture_named && !lightmap_named;
    (room && !shadow && names_none) || texture_loaded || lightmap_loaded
}

/// A weapon's surface, as kjk draws it (`rules::weapons_in_hand::look::SOLID`):
/// a texture with alpha that no TXI gives a meaning to (no env map, bump
/// map, blending, decal or animation) is drawn solid. A kjk choice, not
/// KOTOR's: its executable blends such a mesh by its alpha over what is
/// behind it, and mods that leave out their TXIs (High Quality Blasters,
/// whose alpha is an env-map mask) showed the world through their guns
/// (issue 171). Any other surface, and every surface of a model that is not
/// a weapon (`weapon`), is `surface` unchanged.
pub fn weapon_surface(surface: Surface, loaded: &[&TextureFacts], weapon: bool) -> Surface {
    solid_if_untold(
        surface,
        loaded,
        rules::weapons_in_hand::look::SOLID && weapon,
    )
}

/// A creature's body or head (`worn`: its appearance asks for an env map,
/// `viewer::WornEnvMap`) drawn as kjk draws it (`rules::creatures::look::SOLID`):
/// a texture with alpha that no TXI gives a meaning to is drawn solid, in an
/// area with no env map for the alpha to mask. A kjk choice, not KOTOR's:
/// its executable sets no env map on such a creature and blends by the
/// alpha. Blended, the alpha (an env map's mask, mostly 0.85 to 1) kept the
/// motion proxy (`PROXY_SOLID`) from writing depth and motion there, and
/// under a temporal resolve the world behind showed through the creature
/// as it moved (Bastila's shoulders in the Taris Sith base). A mesh asking
/// to be transparent (`hint`, its transparency hint) keeps its surface, a
/// texture whose alpha is zero everywhere stays invisible, and so does any
/// other model.
pub fn worn_surface(surface: Surface, loaded: &[&TextureFacts], worn: bool, hint: u32) -> Surface {
    solid_if_untold(
        surface,
        loaded,
        rules::creatures::look::SOLID && worn && hint == 0,
    )
}

/// `surface` drawn solid when `solid` and it blends by a texture alpha that
/// no TXI gives a meaning to (no env map, bump map, blending, decal or
/// animation), unless every texel is completely transparent (`all_transparent`).
fn solid_if_untold(surface: Surface, loaded: &[&TextureFacts], solid: bool) -> Surface {
    let untold = |facts: &&TextureFacts| {
        !facts.all_transparent
            && facts.blending == Blending::Default
            && !facts.decal
            && facts.envmap.is_none()
            && facts.bumpmap.is_none()
            && facts.odd_blending.is_none()
            && facts.cycle.is_none()
    };
    if solid && surface == Surface::OpaqueAlpha && loaded.iter().all(untold) {
        Surface::Opaque
    } else {
        surface
    }
}

/// Whether `model` is a weapon's: every weapon model the games' items name
/// (`baseitems.2da` `defaultmodel`, a variation added) begins `w_`.
pub fn is_weapon_model(model: &str) -> bool {
    model
        .get(..2)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("w_"))
}

/// The alpha a punch-through texel must be above to be drawn. Both games'
/// executables draw a texture whose TXI says `blending punchthrough` with
/// the alpha test "greater than 0.35", and every other texture with
/// "greater than 0". The shaders keep the same number (`odyssey.wesl`,
/// `odyssey_prepass.wesl`). At a distance, where the GPU reads a smaller mip
/// level, the small holes of a cut-out (the gaps in Telos's tree crowns)
/// average to a faint alpha. Cut at 0, they showed the colours stored in the
/// holes as dark and blue blotches.
pub const PUNCH_THROUGH_CUT: f32 = 0.35;

/// What a surface changes in a material: the surface, the shader flags and
/// the fog, which only the opaque pass takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub surface: Surface,
    pub flags: u32,
    pub fog_color: Vec4,
    pub fog_range: Vec4,
}

/// A mesh's two looks: blended while its alpha is below 1 (`faded`) and
/// drawn with its opaque surface while it is 1 (`whole`). KOTOR's
/// executable blends a mesh only while its alpha is below 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Looks {
    pub faded: Look,
    pub whole: Look,
}
