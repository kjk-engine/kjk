// The micro-shadow of a pixel's cracks, and the open sky it sees. Every surface
// but a rock wall sees all of the sky. It is split out of the main surface
// shader, `odyssey.wesl`, which imports it.

// The open sky a rock wall's pixel sees (`wall_surface`): x the share of
// the sky over its small cracks and hollows, y the occlusion its diffuse
// light is multiplied by (`PbrProps::cavity`), z how much of what it
// mirrors it can see. All 1 on every other surface.
var<private> surface_open = vec3<f32>(1.0);
// How much of a direct light at `ndotl` reaches into the pixel's cracks
// (micro-shadowing, Chan 2018, "Material Advances in Call of Duty: WWII"):
// the occlusion is read as a cone of open sky, and light from outside the
// cone is shadowed. Returned over the pixel's diffuse occlusion, which
// multiplies all its light later, so a crack facing a light is lit by it
// as the cone allows rather than darkened as if the light were sky. 1 on
// every surface but a rock wall.
fn micro_shadow(ndotl: f32) -> f32 {
    if surface_open.x >= 0.999 && surface_open.y >= 0.999 {
        return 1.0;
    }
    let aperture = inverseSqrt(1.0 - min(surface_open.x, 0.9999));
    let lit = clamp(ndotl * aperture, 0.0, 1.0);
    return lit * lit / max(surface_open.y, 0.1);
}
