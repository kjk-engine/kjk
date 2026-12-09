//! Words of ours on KOTOR's screens (in the game's code page), where a
//! layout's own text says something else. One table, so it can be
//! translated.

/// What a build with DLSS adds to the main menu's build line (NVIDIA's
/// DLSS licence: the SDK credited where the game names itself).
pub const DLSS_CREDIT: &str = "with NVIDIA DLSS";
/// The credits' last block in a build with DLSS.
pub const DLSS_CREDITS: &str =
    "NVIDIA DLSS\n\nNVIDIA, RTX and DLSS are trademarks of NVIDIA Corporation.";

pub const SOLO: &str = "Solo";
pub const HOST: &str = "Host";
pub const JOIN: &str = "Join";
pub const OPTIONS: &str = "Options";
pub const EXIT: &str = "Exit";
pub const JOIN_ADDRESS: &str = "Enter the host's IP address or a Steam friend's name.";
pub const JOIN_NAME: &str = "Your name";
pub const DEFAULT_NAME: &str = "Player";
pub const OK: &str = "OK";
pub const QUIT_TO_MENU: &str = "Quit to the main menu";
pub const QUIT_TO_DESKTOP: &str = "Quit to the desktop";
pub const BREAK: &str = "Pause";
pub const RESUME: &str = "Resume";
pub const INVERT_CAMERA: &str = "Invert camera";
/// The main menu options' way into the combat sandbox.
pub const DEBUG: &str = "Debug";
pub const CONTROLLER: &str = "Controller";
pub const CONTROLLER_OPTIONS: &str = "Controller Options";
pub const PRESS_KEY: &str = "Press a key or mouse button. Press Escape to cancel.";
pub const NOW_ON: &str = "Now:";
pub const UNBOUND: &str = "-";
pub const KEYS_TITLE: &str = "Keyboard and Mouse";
pub const PAD_TITLE: &str = "Controller";
pub const LOOK_SPEED: &str = "Look Speed";
pub const INVERT_LOOK: &str = "Invert look";
pub const VIBRATION: &str = "Vibration";
pub const DEAD_ZONE_SMALL: &str = "Stick Dead Zone: Small";
pub const DEAD_ZONE_MEDIUM: &str = "Stick Dead Zone: Medium";
pub const DEAD_ZONE_LARGE: &str = "Stick Dead Zone: Large";
pub const CAMERA: &str = "Camera";
pub const CAMERA_OPTIONS: &str = "Camera Options";
pub const CAMERA_DISTANCE: &str = "Distance";
pub const CAMERA_HEIGHT: &str = "Height";
pub const CAMERA_SHOULDER: &str = "Shoulder: Left - Right";
pub const CAMERA_FOV: &str = "Field of View";
pub const CAMERA_JA: &str = "Camera: Jedi Academy";
pub const CAMERA_SHOULDER_PRESET: &str = "Camera: Over the Shoulder";
pub const CAMERA_KOTOR: &str = "Camera: KOTOR";
pub const CAMERA_CLOSE: &str = "Camera: Close";
pub const CAMERA_CUSTOM: &str = "Camera: Custom";
pub const CAMERA_LAG_JA: &str = "Camera Follow: Loose";
pub const CAMERA_LAG_TIGHT: &str = "Camera Follow: Tight";
pub const CAMERA_LAG_OFF: &str = "Camera Follow: Locked";
pub const CAMERA_HELP: &str = "Camera distance, height, shoulder side and FOV. Hold {orbit} to look around your character. Press {zoom_in} to zoom in and {zoom_out} to zoom out.";
pub const CAMERA_DISTANCE_HELP: &str = "The camera's distance to your character.";
pub const CAMERA_HEIGHT_HELP: &str = "The camera's height.";
pub const CAMERA_SHOULDER_HELP: &str =
    "Moves the camera to the left or right of your character. Press {swap_shoulder} to swap sides.";
pub const CAMERA_FOV_HELP: &str = "The camera's viewing angle.";
pub const CAMERA_FOLLOW_HELP: &str =
    "Camera smoothing. Loose lags slightly behind your character. Locked has no lag.";
pub const BODY_FADE_HELP: &str = "Fades your character when a wall pushes the camera up close.";
pub const CAMERA_PRESET_HELP: &str =
    "Camera presets. Changing a slider switches the preset to Custom.";
pub const GUN_CAMERA_SHOULDER: &str = "Guns: Over the Shoulder";
pub const GUN_CAMERA_CLOSE: &str = "Guns: Close";
pub const GUN_CAMERA_KOTOR: &str = "Guns: KOTOR";
pub const GUN_CAMERA_SAME: &str = "Guns: Default Camera";
pub const GUN_CAMERA_JA: &str = "Guns: Jedi Academy";
pub const GUN_CAMERA_CUSTOM: &str = "Guns: Custom";
pub const GUN_CAMERA: &str = "Guns Camera";
pub const GUN_CAMERA_OPTIONS: &str = "Guns Camera Options";
pub const GUN_CAMERA_HELP: &str = "The camera while a ranged weapon is ready.";
pub const BODY_FADE_ON: &str = "Body Fade Up Close: On";
pub const BODY_FADE_OFF: &str = "Body Fade Up Close: Off";
pub const ANTI_ALIASING: &str = "Anti-Aliasing";
pub const ANTI_ALIASING_OFF: &str = "Off";
pub const ANTI_ALIASING_2X: &str = "2x";
pub const ANTI_ALIASING_4X: &str = "4x";
pub const ANTI_ALIASING_TAA: &str = "TAA";
pub const ANTI_ALIASING_TAA_QUALITY: &str = "TAA Quality";
pub const ANTI_ALIASING_TAA_BALANCED: &str = "TAA Balanced";
pub const ANTI_ALIASING_TAA_PERFORMANCE: &str = "TAA Performance";
pub const ANTI_ALIASING_TAA_ULTRA_PERFORMANCE: &str = "TAA Ultra Performance";
pub const ANTI_ALIASING_DLAA: &str = "DLAA";
pub const ANTI_ALIASING_DLSS_QUALITY: &str = "DLSS Quality";
pub const ANTI_ALIASING_DLSS_BALANCED: &str = "DLSS Balanced";
pub const ANTI_ALIASING_DLSS_PERFORMANCE: &str = "DLSS Performance";
pub const ANTI_ALIASING_DLSS_ULTRA_PERFORMANCE: &str = "DLSS Ultra Performance";
pub const ANTI_ALIASING_FSR_NATIVE: &str = "FSR Native";
pub const ANTI_ALIASING_FSR_QUALITY: &str = "FSR Quality";
pub const ANTI_ALIASING_FSR_BALANCED: &str = "FSR Balanced";
pub const ANTI_ALIASING_FSR_PERFORMANCE: &str = "FSR Performance";
pub const ANTI_ALIASING_FSR_ULTRA_PERFORMANCE: &str = "FSR Ultra Performance";
/// kjk's combat page, which KOTOR 2's options do not have. These are the
/// gameplay page's button that opens it, its title, the names of its rows
/// and the words of their values. A stepped row shows its name and its
/// value ("Combat rules: Jedi Academy", "Damage taken by party: 400%").
pub const SABERS: &str = "Combat";
/// The Combat Mode options page (`screens::combat_options`), opened from the
/// gameplay page.
pub const COMBAT_OPTIONS: &str = "Combat Mode";
pub const COMBAT_OPTIONS_HELP: &str = "Choose how fights play: Jedi Academy's real-time combat, the Advanced rules, or a mod's combat mode such as Classic KOTOR. This page also holds the controls preset, click-to-move, the co-op unpause rule and the options of each mod.";
pub const COMBAT_MODE: &str = "Combat Mode";
pub const COMBAT_MODE_HELP: &str = "Jedi Academy and Advanced play fights in real time. A mod's mode, such as Classic KOTOR, replaces the game's combat with its own. The game switches modes at once, also during a fight. Every character keeps their health, Force points, effects, items and targets. Jedi Academy and Advanced need Jedi Academy's files. While a game runs, only the saber rules it started with are offered beside the mod modes. Press {switch_combat_mode} during play to switch between the two.";
pub const CONTROLS_PRESET: &str = "Controls Preset";
pub const CONTROLS_PRESET_HELP: &str = "This option works while a mod's combat mode is on. With Classic KOTOR, the keys that step left and right (A and D by default) turn the camera around the character instead. With Modern WASD + RMB, those keys step sideways as usual. In both presets the mouse wheel zooms the camera in and out. While a mod shows the mouse cursor, holding the right mouse button and moving the mouse turns the camera.";
pub const CONTROLS_CLASSIC: &str = "Classic KOTOR";
pub const CONTROLS_MODERN: &str = "Modern WASD + RMB";
pub const CLICK_TO_MOVE: &str = "Click-to-Move";
pub const CLICK_TO_MOVE_HELP: &str = "When this option is on, a left click on the ground is meant to walk the party leader to that spot while a mod's combat mode is on. Click-to-Move does not work yet, so for now a left click on the ground does not move the party leader.";
pub const COOP_UNPAUSE: &str = "Co-op Unpause Mode";
pub const COOP_UNPAUSE_HELP: &str = "This option chooses who may unpause a co-op game. With Caller or Host, the player who paused the game or the host can unpause it. With Ready Vote, the game is meant to unpause once every player has pressed Ready. Ready Vote does not work yet, so for now the game unpauses the same way as with Caller or Host.";
pub const UNPAUSE_CALLER_OR_HOST: &str = "Caller or Host";
pub const UNPAUSE_READY_VOTE: &str = "Ready Vote";
pub const SABER_OPTIONS: &str = "Combat Options";
pub const DAMAGE_PARTY: &str = "Damage taken by party";
pub const DAMAGE_ENEMIES: &str = "Damage taken by enemies";
pub const SABER_RULES: &str = "Combat rules";
pub const SABER_RULES_JA: &str = "Jedi Academy";
pub const SABER_RULES_ADVANCED: &str = "Advanced";
pub const STANCE_SETS: &str = "Movie Duels stances";
pub const DUEL_BARS: &str = "Overhead Stamina bars";
pub const DUEL_WARNING: &str = "Unblockable warning";
pub const DUEL_SLOW_MOTION: &str = "Perfect block slow motion";
pub const HILT: &str = "Hilt";
pub const STAFF: &str = "Double-bladed hilt";
pub const HILT_KOTOR: &str = "KOTOR";
pub const HILT_JA: &str = "Jedi Academy";
pub const HILT_LUKE: &str = "Luke (ROTJ)";
pub const HILT_OBI_WAN: &str = "Obi-Wan (ANH)";
pub const HILT_VADER: &str = "Vader";
pub const HILT_AHSOKA: &str = "Ahsoka";
pub const HILT_DOOKU: &str = "Dooku";
pub const HILT_DARKSABER: &str = "Darksaber";
pub const STAFF_BASTILA: &str = "Bastila";
pub const STAFF_MAUL: &str = "Maul";
pub const STAFF_INQUISITOR: &str = "Inquisitor";
pub const STAFF_CAL: &str = "Cal Kestis";
/// The character page's Stance (`pages::Character`), which KOTOR 2's page
/// does not have: its name, what it shows while no stance is picked, and
/// its tips.
pub const STANCE: &str = "Stance";
pub const STANCE_OWN: &str = "Default";
pub const STANCE_HELP: &str =
    "This character's lightsaber stance. It sets how the character stands, walks and blocks.";
pub const STANCE_NEEDS: &str =
    "Stances come from Movie Duels. Turn on the Movie Duels stances setting to use them.";
/// The options pages' descriptions where a setting is ours, not KOTOR 2's
/// (whose own come from its talk table).
pub const INVERT_CAMERA_HELP: &str = "Inverts vertical mouse look.";
pub const AUTOSAVE_HELP: &str = "Saves the game automatically when you enter a new area.";
/// The console's own title (`screens::console`).
pub const CONSOLE_TITLE: &str = "CONSOLE";
pub const CHEATS: &str = "Cheats";
pub const CHEATS_OFF: &str = "Off";
pub const CHEATS_HOST: &str = "Host only";
pub const CHEATS_ALL: &str = "All players";
pub const CHEATS_HELP: &str = "Who can use cheat commands in the console: Off (no one), Host only, or All players. Players can only edit their own character and unclaimed companions.";
/// A save made after a console command changed the game, on the save
/// screens.
pub const CHEATS_USED: &str = "Cheats used";
pub const COLLISION_RESTRICTED: &str = "Collision: Restricted";
pub const COLLISION_LIMITED: &str = "Collision: Limited";
pub const COLLISION_HELP: &str = "Restricted: Characters collide with the world as in the original game. A jump cannot land on furniture or containers.\n\nLimited: A jump can land on tables, crates, containers and other objects.\n\nA change applies when you next start or load a game. In co-op, the host's collision applies.";
pub const CONTROLLER_HELP: &str = "Controller settings.";
pub const LOOK_SPEED_HELP: &str = "How fast the right stick looks around.";
pub const DEAD_ZONE_HELP: &str = "How far a stick must move before it registers.\n\nA worn stick that drifts on its own needs a larger dead zone.";
pub const GRAPHICS: &str = "Graphics";
pub const GAMMA: &str = "Gamma";
pub const GAMMA_HELP: &str =
    "Adjusts overall display brightness from 50% to 150%. 100% is the default.";
pub const GRAPHICS_PRESET: &str = "Graphics Preset";
pub const GRAPHICS_PRESET_HELP: &str = "Applies a curated bundle of lighting, shadow, material, and post-processing settings. Changing any bundled setting switches the preset to Custom.\n\nMedium, High and Ultra set anti-aliasing to TAA, unless it is already set to TAA, FSR, DLAA or DLSS. Ultra uses ray tracing only on a graphics card that supports it.";
pub const PRESET_CLASSIC: &str = "Classic";
pub const PRESET_LOW: &str = "Low";
pub const PRESET_MEDIUM: &str = "Medium";
pub const PRESET_HIGH: &str = "High";
pub const PRESET_ULTRA: &str = "Ultra";
pub const PRESET_CUSTOM: &str = "Custom";
pub const ANTI_ALIASING_HELP: &str = "Smooths jagged edges.\n\nFSR is an upscaler made by AMD that works on every graphics card.\n\nQuality, Balanced, Performance and Ultra Performance draw the game smaller and enlarge it to fit the screen. The game runs faster, and looks softer.";
pub const ANTI_ALIASING_AO_ACTIVE_NOTE: &str = "Ambient Occlusion is active with this Anti-Aliasing mode. On slower graphics cards, set Ambient Occlusion to Off if upscaling does not improve frame rate.";
pub const V_SYNC: &str = "V-Sync";
pub const V_SYNC_HELP: &str =
    "Synchronizes frames with your display refresh rate to prevent tearing.";
pub const SHADOWS: &str = "Shadows";
pub const SHADOWS_OFF: &str = "Off";
pub const SHADOWS_LOW: &str = "Low";
pub const SHADOWS_HIGH: &str = "High";
pub const SHADOWS_ULTRA: &str = "Ultra (RT)";
pub const SHADOWS_HELP: &str = "Shadows cast by characters and objects.\n\nLow draws only the nearest characters' shadows, with hard edges.\n\nUltra (RT) shows the full shape of every character and object in its shadow. Ultra needs a graphics card with ray tracing, and TAA or DLSS anti-aliasing. With other anti-aliasing, Ultra looks the same as High.";
pub const DAMAGE_PARTY_HELP: &str = "The damage you, your companions and other players take, as a percentage of the normal damage.\n\nA change applies when you next start or load a game. In co-op, the host's setting applies.";
pub const DAMAGE_ENEMIES_HELP: &str = "The damage enemies and other characters outside your party take, as a percentage of the normal damage.\n\nA change applies when you next start or load a game. In co-op, the host's setting applies.";
/// The combat page's descriptions. `{block}` and `{attack}` are the keys
/// of the block and attack actions.
pub const SABERS_HELP: &str =
    "Combat rules, Stamina bars, lightsaber hilts and damage multipliers.";
pub const SABER_RULES_HELP: &str = "Jedi Academy: Lightsabers block attacks and blaster bolts automatically.\n\nAdvanced: Hold {block} to block with a melee weapon, such as a lightsaber, a sword, a vibroblade or a staff. A blaster, a stun baton and bare fists cannot block. While blocking, press {attack} just before an attack lands for a perfect block. Every character has Stamina. Blocking, attacking and special moves use it.\n\nA game keeps the combat rules it started with. In co-op, the host's combat rules apply.";
pub const DUEL_BARS_HELP: &str = "Shows a health bar above each enemy that is fighting you or your party, or that you have targeted, with a Stamina bar below it for enemies that use Stamina. Companions and characters who are not fighting never show bars. You always see your own Stamina bar next to your portrait, whether or not this option is on. Advanced rules only.";
pub const DUEL_WARNING_HELP: &str =
    "Highlights attacks that only a perfect block can stop in red. Advanced rules only.";
pub const DUEL_SLOW_MOTION_HELP: &str =
    "Slows time briefly after your perfect block. Advanced rules only, and not in co-op.";
/// What the sabers' page says of the saber rules while a game runs.
pub const SABER_RULES_FIXED: &str =
    "The combat rules are chosen before a game starts. Change them from the main menu.";
pub const STANCE_SETS_FIXED: &str =
    "The stances are chosen before a game starts. Change them from the main menu.";
/// What the sabers' page says of Movie Duels' choices without it.
pub const NEEDS_MOVIE_DUELS: &str = "Needs Movie Duels installed beside Jedi Academy.";
pub const MOVIE_DUELS_HILTS: &str =
    "Movie Duels' hilts need Movie Duels installed beside Jedi Academy.";
/// What it says of them when Movie Duels' archives are there but its
/// stances or hilts are not in them.
pub const MOVIE_DUELS_INCOMPLETE: &str =
    "Movie Duels is missing some of its files. Reinstall Movie Duels to use its stances and hilts.";
pub const STANCE_SETS_HELP: &str = "Characters use Movie Duels stances and guards. In co-op, every player needs Movie Duels when this is on.";
pub const HILT_HELP: &str = "The hilt model for single-bladed lightsabers.";
pub const STAFF_HELP: &str = "The hilt model for double-bladed lightsabers.";
pub const LIGHTING: &str = "Lighting";
pub const LIGHTING_CLASSIC: &str = "Classic";
pub const LIGHTING_ENHANCED: &str = "Enhanced";
pub const LIGHTING_HELP: &str = "Classic uses the original game's lighting.\n\nEnhanced adds linear HDR lighting, bloom, tonemapping, and glow to lightsabers, blaster bolts and muzzle flashes.";
pub const LIGHTING_BAKED: &str = "Enhanced Lightmaps";
/// The Lighting help where Enhanced Lightmaps is offered: a lighting
/// download is installed for the game being played.
pub const LIGHTING_BAKED_HELP: &str = "Classic uses the original game's lighting.\n\nEnhanced adds glow to lightsabers, blaster bolts and muzzle flashes.\n\nEnhanced Lightmaps adds kjk's new lightmaps, made from each room's own lamps, to Enhanced lighting. It needs the lighting download for this game.

A change to or from Enhanced Lightmaps applies when you next start or load a game, or when you enter a new area.";
pub const TONEMAP: &str = "Tonemapper";
pub const TONEMAP_AGX: &str = "AgX";
pub const TONEMAP_AGX_PUNCHY: &str = "AgX Punchy";
pub const TONEMAP_ACES: &str = "ACES";
pub const TONEMAP_ROLLOFF: &str = "Classic Roll-Off";
pub const TONEMAP_OFF: &str = "Original (Off)";
pub const TONEMAP_HELP: &str = "Tone curve used under Enhanced lighting.\n\nOriginal (Off) keeps the original game's un-tonemapped color curve while keeping all Enhanced graphical effects enabled.\n\nClassic Roll-Off matches the original curve up to 90% brightness and softly rolls off bright HDR highlights.";
pub const BLOOM: &str = "Bloom Strength";
pub const BLOOM_OFF: &str = "Off";
pub const BLOOM_HELP: &str = "Intensity of linear HDR bloom around bright lights, lasers, and sabers under Enhanced lighting.";
pub const EXPOSURE_BIAS: &str = "Exposure Bias";
pub const EXPOSURE_BIAS_HELP: &str =
    "Adjusts scene exposure under Enhanced lighting in EV stops (-1.0 EV to +1.0 EV).";
pub const PBR: &str = "PBR & Normal Maps";
pub const PBR_HELP: &str =
    "Enables physically-based specular response and normal mapping under Enhanced lighting.";
pub const PBR_SPECULAR: &str = "PBR Specular";
pub const PBR_SPECULAR_HELP: &str = "Scales specular reflection intensity on PBR materials.";
pub const CONTACT_SHADOWS: &str = "Contact Shadows";
pub const CONTACT_SHADOWS_HELP: &str = "Adds fine screen-space contact shadowing where geometry meets surfaces under Enhanced lighting.";
pub const EFFECTS: &str = "Effects Quality";
pub const EFFECTS_LOW: &str = "Low";
pub const EFFECTS_HIGH: &str = "High";
pub const EFFECTS_HELP: &str = "Low draws smoke and mist at half resolution on Classic lighting or MSAA, which raises the frame rate on slower graphics cards.\n\nUnder Enhanced lighting with TAA, FSR, DLAA, DLSS or AA Off, particles already composite at full resolution with soft depth blending.";
pub const AMBIENT_OCCLUSION: &str = "Ambient Occlusion";
pub const AMBIENT_OCCLUSION_OFF: &str = "Off";
pub const AMBIENT_OCCLUSION_LOW: &str = "Low";
pub const AMBIENT_OCCLUSION_MEDIUM: &str = "Medium";
pub const AMBIENT_OCCLUSION_HIGH: &str = "High";
pub const AMBIENT_OCCLUSION_HELP: &str = "Adds soft shade in corners, and where characters and objects stand close to each other, to walls or to the floor.\n\nAmbient Occlusion needs Enhanced lighting, and anti-aliasing set to TAA, FSR, DLAA or DLSS.";
pub const AO_STRENGTH: &str = "AO Strength";
pub const AO_STRENGTH_HELP: &str = "Scales the darkening intensity of Ambient Occlusion. It has an effect only while Ambient Occlusion is on.";
pub const RT_DIRECT: &str = "RT Direct Lighting";
pub const RT_DIRECT_OFF: &str = "Off";
pub const RT_DIRECT_AUTO: &str = "Auto (Unbaked)";
pub const RT_DIRECT_ALL: &str = "All Areas";
pub const RT_DIRECT_HELP: &str = "Ray-traced direct lighting (ReSTIR DI).\n\nNeeds a graphics card that supports ray tracing, Enhanced lighting, Shadows set to Ultra, and anti-aliasing set to TAA, FSR, DLAA or DLSS.";
pub const RT_GI: &str = "RT Global Illumination";
pub const RT_GI_HELP: &str = "Ray-traced dynamic bounce global illumination (DDGI).\n\nNeeds a graphics card that supports ray tracing, Enhanced lighting, Shadows set to Ultra, and anti-aliasing set to TAA, FSR, DLAA or DLSS.";
pub const RT_GI_STRENGTH: &str = "RT GI Strength";
pub const RT_GI_STRENGTH_HELP: &str = "Scales the intensity of ray-traced bounce lighting. It has an effect only while RT Global Illumination is on and can run.";
pub const RT_REFLECTIONS: &str = "RT Reflections";
pub const RT_REFLECTIONS_HELP: &str = "Traces a ray for a reflection where Screen-Space Reflections find nothing.\n\nNeeds a graphics card that supports ray tracing, Enhanced lighting, Shadows set to Ultra, anti-aliasing set to TAA, FSR, DLAA or DLSS, and Screen-Space Reflections turned on.";
pub const MODERN_WATER: &str = "Modern Water";
pub const WATER_CLASSIC: &str = "Classic";
pub const WATER_ENHANCED: &str = "Enhanced";
pub const MODERN_WATER_HELP: &str = "Enhanced renders animated water ripples, Fresnel reflections, and depth tinting under Enhanced lighting.";
pub const SSR: &str = "Screen-Space Reflections";
pub const SSR_OFF: &str = "Off";
pub const SSR_HALF: &str = "Half-Res";
pub const SSR_FULL: &str = "Full-Res";
pub const SSR_HELP: &str = "Screen-space reflections on glossy floors and water.\n\nNeeds Enhanced lighting, and anti-aliasing set to Off, TAA, FSR, DLAA or DLSS. Anti-aliasing at 2x or 4x turns Screen-Space Reflections off.";
pub const SSR_STRENGTH: &str = "SSR Intensity";
pub const SSR_STRENGTH_HELP: &str = "Scales the brightness of Screen-Space Reflections. It has an effect only while Screen-Space Reflections are on and can run.";
pub const VOLUMETRICS: &str = "Volumetrics";
pub const VOLUMETRICS_OFF: &str = "Off";
pub const VOLUMETRICS_LOW: &str = "Low";
pub const VOLUMETRICS_HIGH: &str = "High";
pub const VOLUMETRICS_HELP: &str = "Volumetric light shafts and fog scattering.\n\nNeeds Enhanced lighting, and anti-aliasing set to Off, TAA, FSR, DLAA or DLSS. Anti-aliasing at 2x or 4x turns Volumetrics off.";
pub const VOLUMETRICS_STRENGTH: &str = "Volumetric Strength";
pub const VOLUMETRICS_STRENGTH_HELP: &str = "Scales the intensity of volumetric light shafts. It has an effect only while Volumetrics are on and can run.";
pub const SOFT_PARTICLES: &str = "Soft Particles";
pub const SOFT_PARTICLES_HELP: &str = "Fades particles smoothly where they intersect solid geometry under Enhanced lighting. Depth fading requires anti-aliasing set to Off, TAA, FSR, DLAA or DLSS.";
pub const GRASS: &str = "Grass";
pub const GRASS_HELP: &str = "Draws grass tufts in outdoor areas.";
pub const ANISOTROPY: &str = "Anisotropic Filtering";
pub const ANISOTROPY_OFF: &str = "Off";
pub const ANISOTROPY_2X: &str = "2x";
pub const ANISOTROPY_4X: &str = "4x";
pub const ANISOTROPY_8X: &str = "8x";
pub const ANISOTROPY_16X: &str = "16x";
pub const ANISOTROPY_HELP: &str = "Keeps floors and walls sharp when the camera sees them at a shallow angle. Higher values are sharper. Lower values can raise the frame rate on slower graphics cards.

A change applies when the next area loads.";
pub const CLOTH: &str = "Cloth Physics";
pub const CLOTH_OFF: &str = "Off";
pub const CLOTH_LOW: &str = "Low";
pub const CLOTH_MEDIUM: &str = "Medium";
pub const CLOTH_HIGH: &str = "High";
pub const CLOTH_HELP: &str = "Sets which characters' robes and capes swing and fly with physics. Physics also keeps a character's legs inside their robe.

Off: robes and capes move as in the original game.
Low: only your own character's robe or cape moves with physics. In co-op, each player's character does.
Medium: your own character, and characters within 12 metres of the camera, move with physics. Characters from 12 to 25 metres away move with physics at half the rate. Characters farther away or out of view move as in the original game.
High: every character moves with physics. This costs the most on the processor.";
pub const OVERLAY_KEY: &str = "External Overlay Key";
pub const OVERLAY_OFF: &str = "Off";
pub const OVERLAY_INSERT: &str = "Insert";
pub const OVERLAY_HOME: &str = "Home";
pub const OVERLAY_F11: &str = "F11";
pub const OVERLAY_KEY_HELP: &str =
    "Key that manually releases the cursor for external overlays such as OptiScaler.";
/// The graphics menu's tabs, its rows of kjk's own, and its buttons.
pub const TAB_DISPLAY: &str = "Display";
pub const TAB_QUALITY: &str = "Quality";
pub const TAB_LIGHTING: &str = "Lighting and Effects";
pub const WINDOW_MODE: &str = "Window Mode";
pub const WINDOW_MODE_HELP: &str = "Windowed, borderless or exclusive full screen. In exclusive full screen, the game alone drives the screen. Choose the mode and the resolution, then press Apply.";
pub const WINDOWED: &str = "Windowed";
pub const BORDERLESS: &str = "Borderless";
pub const FULL_SCREEN: &str = "Exclusive";
pub const RESOLUTION: &str = "Resolution";
pub const RESOLUTION_HELP: &str = "The size of the picture, in pixels. A borderless window always has the screen's own size. Choose the mode and the resolution, then press Apply.";
pub const UPSCALING: &str = "Upscaling Quality";
pub const UPSCALING_HELP: &str = "Native draws the game at the screen's own size.\n\nQuality, Balanced, Performance and Ultra Performance draw the game smaller and enlarge it to fit the screen. The game runs faster, and looks softer. Quality draws it the largest and Ultra Performance the smallest.\n\nFSR is an upscaler made by AMD that works on every graphics card.";
pub const UPSCALING_NATIVE: &str = "Native";
pub const UPSCALING_QUALITY: &str = "Quality";
pub const UPSCALING_BALANCED: &str = "Balanced";
pub const UPSCALING_PERFORMANCE: &str = "Performance";
pub const UPSCALING_ULTRA_PERFORMANCE: &str = "Ultra Performance";
pub const ANTI_ALIASING_DLSS: &str = "DLSS";
pub const ANTI_ALIASING_FSR: &str = "FSR";
/// The Anti-Aliasing row's value for FSR after FSR failed in this run.
pub const ANTI_ALIASING_FSR_FAILED: &str = "FSR (failed)";
pub const ON: &str = "On";
pub const OFF: &str = "Off";
pub const DEFAULTS: &str = "Defaults";
pub const APPLY: &str = "Apply";
/// The button that shows the graphics menu on a page of its own, and the
/// one that brings back the datapad over the game.
pub const FULLSCREEN: &str = "Fullscreen";
pub const VIEW_IN_GAME: &str = "View in Game";
/// The graphics menu's datapad buttons that go back to the options page,
/// and that close every menu for play.
pub const BACK_TO_MENU: &str = "Back to Menu";
pub const QUIT: &str = "Quit";
/// After the name of a row that cannot be changed now.
pub const LOCKED: &str = "(locked)";
/// Why a row of the graphics menu cannot be changed now.
pub const NEEDS_ENHANCED: &str = "Needs Enhanced lighting.";
pub const NEEDS_TEMPORAL: &str = "Needs TAA, FSR, DLAA or DLSS anti-aliasing.";
pub const NEEDS_UPSCALER: &str = "Needs TAA, FSR or DLSS anti-aliasing.";
pub const NEEDS_AO_RUN: &str = "Needs Enhanced lighting, and TAA, FSR, DLAA or DLSS anti-aliasing.";
pub const NEEDS_AO_ON: &str = "Needs Ambient Occlusion turned on.";
pub const NEEDS_PBR_ON: &str = "Needs PBR & Normal Maps turned on.";
pub const NEEDS_SCREEN_SPACE: &str =
    "Needs Enhanced lighting, and anti-aliasing set to Off, TAA, FSR, DLAA or DLSS.";
pub const NEEDS_SSR_ON: &str = "Needs Screen-Space Reflections turned on.";
pub const NEEDS_VOLUMETRICS_ON: &str = "Needs Volumetrics turned on.";
pub const NEEDS_RAYS: &str =
    "Needs Enhanced lighting, Ultra (RT) shadows, and TAA, FSR, DLAA or DLSS anti-aliasing.";
pub const NEEDS_RT_GI_ON: &str = "Needs RT Global Illumination turned on.";
pub const EFFECTS_FULL_SIZE: &str = "Has no effect with Enhanced lighting and anti-aliasing set to Off, TAA, FSR, DLAA or DLSS. Effects are then always drawn at full size.";
/// What the graphics menu says of what the area being played has.
pub const NO_WATER: &str = "There is no water in this area. Changes show in areas with water.";
pub const NO_GRASS: &str = "There is no grass in this area. Changes show in areas with grass.";
pub const VOLUMETRICS_SHOWN: &str = "Changes show where light falls through fog, smoke or dust.";
pub const EFFECTS_SHOWN: &str = "Changes show on smoke, mist, sparks and other particle effects.";
pub const SOFT_PARTICLES_SHOWN: &str =
    "Changes show where smoke, sparks and flames meet walls, floors and characters.";
/// What the graphics menu says of a setting judged by eye, opened from the
/// main menu.
pub const SEEN_IN_PLAY: &str = "Open this menu during play to see changes as you make them.";
/// The box that asks whether to keep a graphics change that slowed the
/// game down, its buttons, and the graphics menu's note once the change
/// went back.
pub const KEEP_SETTINGS_ASK: &str = "Keep these settings? The game has run at less than half its frame rate since the last change. Without an answer, the settings go back to how they were in 15 seconds.";
pub const KEEP: &str = "Keep";
pub const UNDO: &str = "Undo";
pub const GRAPHICS_REVERTED: &str =
    "The last change went back, because the game ran at less than half its frame rate with it.";
/// The box that asks whether to keep a new window mode or resolution, and
/// the graphics menu's note once it went back.
pub const KEEP_DISPLAY_ASK: &str = "Keep these display settings? Without an answer, the window goes back to how it was in 15 seconds.";
pub const DISPLAY_REVERTED: &str =
    "The last window mode or resolution went back, because it was not kept.";
/// kjk's Interface page, which KOTOR 2's options do not have. These are
/// its title, the names of its stepped rows and the words of their values,
/// the names of its check boxes, and its descriptions.
pub const INTERFACE: &str = "Interface";
pub const MENU_WIDTH: &str = "Menu width";
pub const MENU_WIDTH_FILL: &str = "Fill the screen";
pub const MENU_WIDTH_16X9: &str = "Up to 16:9";
pub const MENU_WIDTH_4X3: &str = "4:3";
pub const IMAGE_ASPECT: &str = "Maintain image aspect ratio";
pub const TEXT_SIZE: &str = "Text size";
pub const TEXT_SIZE_AUTO: &str = "Auto";
pub const TEXT_SIZE_SMALL: &str = "Small";
pub const TEXT_SIZE_LARGE: &str = "Large";
pub const TEXT_SCALE: &str = "Text scale";
pub const TEXT_SCALE_HELP: &str = "How large the text of the menus, the HUD, the notifications and the conversations is drawn. 100% is the original game's size. The scale goes from 80% to 150% in steps of 10%.";
pub const MENU_WIDTH_HELP: &str = "How wide the menus are drawn. Fill the screen stretches them to the window's edges, as the original game does. Up to 16:9 stretches them no wider than a 16:9 screen and adds black bars beyond it. 4:3 keeps their original shape.";
pub const IMAGE_ASPECT_HELP: &str = "Icons, portraits, logos and character views keep their original shape when the menus are stretched to fill the screen. Turn this off to stretch them as the original game does.";
pub const TEXT_SIZE_HELP: &str = "Auto picks the larger text in windows 1280 pixels wide or more, as the original game does. Small and Large always use one size.";
pub const CORNER_NOTICES: &str = "Notifications in the corner";
pub const CORNER_NOTICES_HELP: &str = "ON: Notifications such as \"Game saved\", experience gained and a journal entry added slide in at the top right of the screen, under the menu buttons. A datapad you pick up gets a notification of its own there, with the key that reads it.\n\nOFF: Notifications show in the middle of the screen, as in the original game. The status summary of experience, credits and journal entries pauses the game until you press its OK button.";
pub const TARGET_TOP: &str = "Target block at the top centre";
pub const TARGET_TOP_HELP: &str = "ON: The target's name, health bar and actions stay at the top centre of the screen, and the chosen action is named under them.\n\nOFF: The target's name, health bar and actions float above the target, as in the original game.";
pub const JOIN_TALKS: &str = "Join nearby conversations";
pub const JOIN_TALKS_HELP: &str = "ON: In co-op, when the main character's player starts a conversation, you join it if you stand within 10 meters and can see it. You do not join while you fight, talk, trade, play pazaak, loot a container or have a menu open. You can press Leave to step out of it.\n\nOFF: You join a conversation only by walking up to someone in it.";
pub const SHOW_REPLIES: &str = "Show chosen replies";
pub const SHOW_REPLIES_ON: &str = "Show chosen replies: On";
pub const SHOW_REPLIES_OFF: &str = "Show chosen replies: Off";
pub const SHOW_REPLIES_HELP: &str = "On: When more than one player is in a conversation, the reply a player chooses is shown to everyone in it for a few seconds before the conversation goes on. Any player can skip it.\n\nOff: A reply runs as soon as it is chosen.";
pub const FRAME_LIMIT: &str = "Frame Rate Limit";
pub const FRAME_LIMIT_OFF: &str = "Off";
pub const SHARPENING: &str = "Sharpening";
pub const SHARPENING_OFF: &str = "Off";
pub const SHARPENING_LOW: &str = "Low";
pub const SHARPENING_MEDIUM: &str = "Medium";
pub const SHARPENING_HIGH: &str = "High";
pub const SHARPENING_HELP: &str = "Sharpens the picture when TAA, FSR, DLAA or DLSS anti-aliasing is on. Sharpening has no effect with other anti-aliasing.";
pub const FRAME_LIMIT_HELP: &str = "Limits the frames per second the game draws. A lower limit keeps the graphics card cooler and quieter. With V-Sync off, Off still stops at 240.";
pub const TAKE_ALL: &str = "Take all (A)";
/// The same while a pad plays: its hint bar names its button.
pub const TAKE_ALL_PAD: &str = "Take all";
pub const CONTAINER: &str = "Container";
/// The words beside the journal key in a picked-up datapad's box.
pub const READ_DATAPAD: &str = "Read datapad";
pub const CLOSE: &str = "Close";
pub const BACK: &str = "Back";
pub const START: &str = "Start";
pub const SEATS: &str = "Seats:";
pub const NEW_GAME: &str = "New game";
pub const CAMPAIGN: &str = "Select game";
pub const KOTOR: &str = "KOTOR";
pub const SITH_LORDS: &str = "The Sith Lords";
pub const KOTOR_1: &str = "KOTOR 1";
pub const KOTOR_2: &str = "KOTOR 2";
pub const SOLO_TITLE: &str = "Play alone";
pub const HOST_TITLE: &str = "Host a game";
pub const PORT_HINT: &str = "Port: type to change";
pub const CANCEL: &str = "Cancel";
pub const SELECT: &str = "Select";
pub const TABS: &str = "Tabs";
pub const MENU: &str = "Menu";
pub const FALLEN: &str = "You have fallen.";
pub const REVIVING: &str = "Reviving";
pub const PARTY_FALLEN: &str = "Your party has fallen.";
pub const WAIT_FOR_HOST: &str = "Your party has fallen. Waiting for the host.";
pub const SAVE_TITLE: &str = "Save the game";
pub const LOAD_TITLE: &str = "Load a game";
pub const NEW_SAVE: &str = "New save";
pub const SAVE: &str = "Save";
pub const LOAD: &str = "Load";
pub const RESTORE: &str = "Restore";
pub const DELETE: &str = "Delete";
pub const NO_SAVES: &str = "No saved games";
/// The loading screen's hint line while a new area waits for its shaders to
/// compile for more than a second.
pub const PREPARING_SHADERS: &str = "Preparing shaders. This takes longer the first time.";
/// Why the host's answer to a join request waits: a ready check is up, the
/// host is down, the party fights, or the host's own conversation is locked.
pub const ANSWER_AFTER_READY: &str = "Answer after the ready check";
pub const ANSWER_WHEN_UP: &str = "Answer once you stand";
pub const ANSWER_AFTER_COMBAT: &str = "Answer after the fight";
pub const ANSWER_AFTER_TALK: &str = "Answer once your conversation ends";
/// A reply that says nothing (xoreos's reading).
pub const CONTINUE: &str = "[CONTINUE]";

/// An option's name and its chosen value as a list's row shows them:
/// "Menu width: Up to 16:9".
pub fn option(name: &str, value: &str) -> Vec<u8> {
    bytes(&format!("{name}: {value}"))
}

/// A percentage as an option's row shows it: "100%".
pub fn percent(value: &str) -> String {
    format!("{value}%")
}

/// A frame rate as an option's row shows it: "60 FPS".
pub fn fps(value: &str) -> String {
    format!("{value} FPS")
}

/// An FSR choice as the anti-aliasing row shows it after FSR failed in
/// this run: "FSR Quality (failed, using TAA Quality)".
pub fn fsr_failed_choice(choice: &str, fallback: &str) -> String {
    format!("{choice} (failed, using {fallback})")
}

/// The graphics menu's description of the anti-aliasing rows after FSR
/// failed in this run: what draws instead, and how to try FSR again.
pub fn fsr_failed_help(choice: &str, fallback: &str) -> String {
    format!(
        "{choice} failed, so the game draws with {fallback} instead. To try FSR again, choose another method and then FSR."
    )
}

/// What the game tells the player when FSR fails. `at_start` is true when
/// FSR failed before it drew a frame, and false when it worked at first and
/// then stopped.
pub fn fsr_failed_notice(at_start: bool, fallback: &str) -> String {
    if at_start {
        format!("FSR could not start on this graphics card, so the game uses {fallback} instead.")
    } else {
        format!("FSR stopped working on this graphics card, so the game uses {fallback} instead.")
    }
}

/// The co-op lobby's words (`screens::lobby`).
pub const LOBBY_TITLE: &str = "Co-op Lobby";
pub const LOBBY_PLAYERS: &str = "Players";
pub const LOBBY_GAME: &str = "Game";
pub const LOBBY_COMPANIONS: &str = "Companions";
pub const LOBBY_HOST: &str = "Host";
pub const LOBBY_CHOOSING: &str = "Choosing";
pub const LOBBY_READY: &str = "Ready";
pub const LOBBY_CONNECTING: &str = "Connecting";
pub const LOBBY_OPEN: &str = "Open";
pub const LOBBY_WAITING: &str = "Waiting for a player";
pub const LOBBY_DROID: &str = "Remote droid";
pub const LOBBY_SAVE: &str = "Save";
pub const LOBBY_AREA: &str = "Area";
pub const LOBBY_GAME_ROW: &str = "Game";
pub const LOBBY_SAVED: &str = "Saved";
pub const LOBBY_PARTY: &str = "Party";
pub const LOBBY_CHOOSING_SAVE: &str = "The host is choosing a save.";
pub const LOBBY_FREE: &str = "Free";
pub const LOBBY_WITH_PARTY: &str = "With the party";
pub const LOBBY_LEAVE: &str = "Leave";
pub const LOBBY_INVITE: &str = "Invite Friends";
pub const LOBBY_CHANGE_SAVE: &str = "Change Save";
pub const LOBBY_START: &str = "Start Game";
pub const LOBBY_LOADING_HOST: &str = "The host is loading the game.";
pub const LOBBY_CLOSED: &str = "The host closed the lobby.";
pub const LOBBY_SETTINGS_GUEST: &str =
    "The host controls combat rules, collision, shown replies, and cheat permissions.";
pub const LOBBY_OTHER_GAME: &str =
    "Choose a save of the same game. To host the other game, leave the lobby and host again.";
/// The word before a character's level in a lobby slot ("Soldier, level 4").
pub const LOBBY_LEVEL: &str = "level";
pub const GAME_KOTOR: &str = "Knights of the Old Republic";
pub const GAME_KOTOR2: &str = "Knights of the Old Republic II";

/// The lobby's address line: "Friends join at 192.168.1.20 : 7777".
pub fn lobby_address(address: &str) -> String {
    format!("Friends join at {address}")
}

/// The lobby's description of a companion the story has taken away.
pub fn lobby_unavailable(name: &str) -> String {
    format!("{name} is not available in this part of the story.")
}

/// The lobby's description of a companion another player plays.
pub fn lobby_swap(name: &str, player: &str) -> String {
    format!("{name} is played by {player}. Choose them to swap characters with {player}.")
}

/// The lobby's description of a companion a player plays, where choosing
/// them does nothing: the host's view, and a guest's own companion.
pub fn lobby_played(name: &str, player: &str) -> String {
    format!("{name} is played by {player}.")
}

/// The lobby's description of the story's character to a player who does
/// not play it.
pub fn lobby_hero(hero: &str, player: &str) -> String {
    format!(
        "{hero} is the main character, played by {player}. Choose them to swap characters with {player}. The main character's player answers the story's dialogue."
    )
}

/// The lobby's description of the story's character to its own player.
pub fn lobby_hero_own(hero: &str) -> String {
    format!("You play {hero}, the main character. You answer the story's dialogue.")
}

/// The lobby's description of a free companion, to a guest.
pub fn lobby_free(name: &str) -> String {
    format!("{name} is free. Choose them to play as {name}.")
}

/// The lobby's description of a free companion, to the host.
pub fn lobby_fill(name: &str) -> String {
    format!(
        "Choose {name} to add them to the party. The game controls a companion no player has chosen."
    )
}

/// `text` as the game's bytes.
pub fn bytes(text: &str) -> Vec<u8> {
    fmt_odyssey::code_page_bytes(text)
}

/// An object's name as the game's screens show it (the target label, a
/// speaker, a container, the message log): its bytes with what it holds in
/// braces out, the designers' notes ("Lift Controls{to 002EBO}"). Scripts'
/// `GetName` keeps them; only what is shown leaves them out.
pub fn name(text: &str) -> Vec<u8> {
    fmt_odyssey::tlk::unbraced(&bytes(text))
}

/// A conversation's reply as offered: `nth` (from 0) numbered from 1,
/// "1. …"; one that says nothing "[CONTINUE]".
pub fn reply(nth: usize, words: &[u8]) -> Vec<u8> {
    let words = if words.is_empty() {
        CONTINUE.as_bytes()
    } else {
        words
    };
    [format!("{}. ", nth + 1).as_bytes(), words].concat()
}

/// The row that leaves a conversation (R6), its key named: "Leave (L)".
pub fn leave(key: &[u8]) -> Vec<u8> {
    [b"Leave (", key, b")"].concat()
}

/// The Debug Mode character page's own words (`game::debug_terminal`).
/// The names of the attributes, skills, classes and alignment come from
/// the game's talk table and tables.
pub mod terminal {
    pub const TITLE: &str = "Edit Character";
    pub const MEMBER: &str = "Party Member";
    pub const MEMBER_HELP: &str = "The party member to edit.";
    /// A party member with no name (a player who made no character).
    pub const UNNAMED: &str = "Player";
    /// The class of a character the game made without one (the Debug Mode
    /// map's starting Jedi).
    pub const NO_CLASS: &str = "Custom";
    pub const CLASS_HELP: &str = "Changing the class rebuilds the character at the same level. The game chooses the feats, Force powers and skills for each level.";
    pub const LEVEL_HELP: &str = "The character's total level, both classes together. Changing it rebuilds the character in the same classes. The game chooses the feats, Force powers and skills for each level.";
    pub const SPECIALIZATION: &str = "Specialization";
    pub const SPECIALIZATION_HELP: &str = "A second class taken on top of the first, such as a Jedi class on a soldier or a prestige class on a Jedi. Changing it rebuilds the character.";
    pub const SPECIALIZATION_LEVEL: &str = "Specialization Level";
    pub const SPECIALIZATION_LEVEL_HELP: &str = "The levels in the second class. They are part of the total level, and the first class keeps the rest.";
    pub const FEATS: &str = "Feats";
    pub const POWERS: &str = "Force Powers";
    pub const NONE: &str = "None";
    pub const ALIGNMENT_HELP: &str = "0 is fully dark side. 100 is fully light side.";
    pub const RESTORE: &str = "Restore";
    /// The panel's row for the terminal.
    pub const PANEL: &str = "Edit character";

    /// "Ranges from 1 to 50."
    pub fn range(least: u8, most: u8) -> String {
        format!("Ranges from {least} to {most}.")
    }
}

/// The title over another player's pazaak table (R9a): "Watching Carth".
pub fn watching(name: &[u8]) -> Vec<u8> {
    [b"Watching ", name].concat()
}

/// What a pazaak player is doing before the table, as its watcher is told
/// (R9a): "Carth is placing a wager.", shorter "Placing a wager.".
pub fn wagering(name: &[u8]) -> Vec<u8> {
    [name, b" is placing a wager."].concat()
}
pub const WAGERING: &str = "Placing a wager.";

/// "Carth is choosing a side deck.", shorter "Choosing a side deck.".
pub fn choosing(name: &[u8]) -> Vec<u8> {
    [name, b" is choosing a side deck."].concat()
}
pub const CHOOSING: &str = "Choosing a side deck.";

/// Why a watched match is paused (R39): "Carth is away." (its player's
/// seat dropped), shorter "Away.".
pub fn away(name: &[u8]) -> Vec<u8> {
    [name, b" is away."].concat()
}
pub const AWAY: &str = "Away.";

/// "Carth is hurt." (its player hurt, still in a fight), shorter "Hurt.".
pub fn hurt(name: &[u8]) -> Vec<u8> {
    [name, b" is hurt."].concat()
}
pub const HURT: &str = "Hurt.";

/// A pazaak result as a watcher is told it (R9a): "Carth won the set.",
/// "Carth lost the match.", "The set is tied." (`won` none).
pub fn pazaak_result(name: &[u8], won: Option<bool>, whole: bool) -> Vec<u8> {
    let what: &[u8] = if whole { b"match" } else { b"set" };
    match won {
        Some(won) => {
            let did: &[u8] = if won { b" won the " } else { b" lost the " };
            [name, did, what, b"."].concat()
        }
        None => [b"The ", what, b" is tied."].concat(),
    }
}

/// A guest asking the host in (R5): "Carth asks you to join: Davik".
pub fn asks(name: &[u8], npc: &[u8]) -> Vec<u8> {
    [name, b" asks you to join: ", npc].concat()
}

/// The keys that answer a request (R5): "Y: accept   N: end".
pub fn answers(accept: &[u8], end: &[u8]) -> Vec<u8> {
    [accept, b": accept   ", end, b": end"].concat()
}
