// Which pixels a strand of hair covers. The prepass (`odyssey_prepass.wesl`)
// and the main pass (`odyssey.wesl`) both ask here, because the main pass draws
// only where the prepass's depth lies. A pixel that one of them keeps and the
// other leaves out shows what is behind the hair, or a hole.
//
// With MSAA the texture's alpha becomes the share of a pixel's samples
// (`hair_samples`). A view that blends its frames has one sample a pixel. It
// moves its image under the pixel a little each frame, and the alpha the hair
// is cut at moves with it, so that the frames together show a soft edge
// (`hair_kept`). A view with neither cuts the hair at one alpha, as every other
// punch-through surface is cut.

import bevy_pbr::render::mesh_view_bindings::view;

// Alpha at or under this covers nothing, and at or over the second number
// covers its whole pixel.
const HAIR_CLEAR: f32 = 0.06;
const HAIR_SOLID: f32 = 0.88;
// Where the hair is cut in a view that does not blend its frames
// (`material::PUNCH_THROUGH_CUT`, the same number).
const HAIR_CUT: f32 = 0.35;
// How far the cut moves to each side in a view that does.
const HAIR_CUT_MOVES: f32 = 0.22;

// The hair's alpha at a place where a pixel is `dx` and `dy` wide on a texture
// of `size` texels. The texture's smaller levels hold thin strands as a weak
// alpha, which a cut would drop. So the alpha grows with the level, and hair
// keeps its thickness as it goes away. `kept` is the w of the material's `glow`.
// It is under 0 where the texture's own levels keep the coverage of the first
// one (`material::COVERAGE_KEPT`), and the alpha is right as it is.
fn hair_alpha(alpha: f32, kept: f32, size: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> f32 {
    if kept < -0.5 {
        return alpha;
    }
    let texels = max(length(dx * size), length(dy * size));
    return min(alpha * (1.0 + 0.25 * max(log2(max(texels, 1.0)), 0.0)), 1.0);
}

// The share of a pixel's samples that alpha covers. Close up, a strand's edge
// is wider than a pixel, so it is drawn sharper there. `spread` is how much
// the alpha changes over a pixel.
fn hair_samples(alpha: f32, spread: f32) -> f32 {
    let width = clamp(spread * 1.5, 0.22, HAIR_SOLID - HAIR_CLEAR);
    let least = mix(HAIR_CUT - 0.5 * width, HAIR_CLEAR, smoothstep(0.3, 0.8, width));
    return clamp((alpha - least) / width, 0.0, 1.0);
}

// Whether a view with one sample a pixel draws the hair here.
fn hair_kept(alpha: f32) -> bool {
    // Every view that blends its frames reads its textures sharper by 1 mip or
    // more (`temporal::Scale::mip_bias`). No other view does.
    if view.mip_bias > -0.5 {
        return alpha > HAIR_CUT;
    }
    // The image's move this frame, in pixels, picks this frame's cut.
    let moved = view.clip_from_view[2].xy * view.main_pass_viewport.zw;
    let turn = fract(dot(moved, vec2<f32>(0.7549, 0.5698)) * 3.7);
    return alpha > HAIR_CUT + HAIR_CUT_MOVES * (turn * 2.0 - 1.0);
}
