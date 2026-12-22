// One switch for each step that made the traced sand cheaper. A shader folder
// (`KJK_SHADER_DIR`) with only this file in it turns a step back to the way it
// was, so that both can be compared in one build.

// The main pass takes the point that the depth prepass found.
const FIND_ONCE: bool = true;
// The search reads the stored heights, in the ripples' own layer only.
const SHORT_SEARCH: bool = true;
// The normals and the ripples' shade read the stored heights.
const STORED_HEIGHTS: bool = true;
// The ripples' shadows and the sky over their troughs are one mean value each.
// Boot prints keep their own.
const SIMPLE_SHADE: bool = false;
// The suns' shadows and the sky over the troughs come from their maps.
const STORED_SHADE: bool = true;
// The grain reads the ripples' slopes from their map.
const STORED_SLOPES: bool = true;
// The raised swells' height and slope come from their map.
const STORED_RISE: bool = true;
