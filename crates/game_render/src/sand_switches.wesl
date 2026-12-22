// One switch for each step that made the traced sand cheaper. A shader folder
// (`KJK_SHADER_DIR`) with only this file in it turns a step back to the way it
// was, so that both can be compared in one build.

// The main pass takes the point that the depth prepass found.
const FIND_ONCE: bool = true;
// The search reads the stored heights, in the ripples' own layer only.
const SHORT_SEARCH: bool = true;
// The normals and the ripples' shade read the stored heights.
const STORED_HEIGHTS: bool = true;
// The suns' shadows on the ripples and the sky over their troughs are mean
// values, and a low sun's shadows come from their map. Boot prints keep their
// own.
const STORED_SHADE: bool = true;
// The grain reads the ripples' slopes from their map.
const STORED_SLOPES: bool = true;
// The raised swells' height and slope come from their map.
const STORED_RISE: bool = true;
// The noises read their cells' random values from a map.
const STORED_NOISE: bool = true;
