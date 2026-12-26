//! Words of ours on KOTOR's screens (in the game's code page), where a
//! layout's own text says something else. One table, so it can be
//! translated.

/// What a build with DLSS adds to the main menu's build line (NVIDIA's
/// DLSS licence: the SDK credited where the game names itself).
pub const DLSS_CREDIT: &str = "with NVIDIA DLSS";
/// The credits' last block in a build with DLSS.
pub const DLSS_CREDITS: &str =
    "NVIDIA DLSS\n\nNVIDIA, RTX and DLSS are trademarks of NVIDIA Corporation.";

pub const SANDBOX: &str = "Sandbox";
pub const SOLO: &str = "Solo";
pub const HOST: &str = "Host";
pub const JOIN: &str = "Join";
pub const OPTIONS: &str = "Options";
pub const EXIT: &str = "Exit";
pub const JOIN_ADDRESS: &str = "Enter a join code, IP address, or Steam friend's name.";
pub const JOIN_NAME: &str = "Your name";
pub const DEFAULT_NAME: &str = "Player";
pub const OK: &str = "OK";
pub const QUIT_TO_MENU: &str = "Quit to the main menu";
pub const QUIT_TO_DESKTOP: &str = "Quit to the desktop";
pub const BREAK: &str = "Pause";
pub const RESUME: &str = "Resume";
pub const INVERT_CAMERA: &str = "Invert camera";
pub const CONTROLLER: &str = "Controller";
pub const CONTROLLER_SETTINGS: &str = "Controller Settings";
pub const CONTROLLER_OPTIONS: &str = "Controller Options";
pub const PRESS_KEY: &str =
    "Press a key or mouse button. Press Escape to cancel, or Backspace to unbind it.";
pub const NOW_ON: &str = "Now:";
pub const UNBOUND: &str = "-";
pub const KEYS_TITLE: &str = "Keyboard and Mouse";
pub const PAD_TITLE: &str = "Controller";
pub const LOOK_SPEED: &str = "Look Speed";
pub const INVERT_LOOK: &str = "Invert look";
pub const VIBRATION: &str = "Vibration";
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
pub const CAMERA_FOLLOW_HELP: &str = "How closely the camera follows your character as it moves. Loose trails slightly behind, Tight less, and Locked not at all.\n\nWhile Camera Sway is on, this option also sets how far the camera trails behind a turn. While Camera Sway is off, the camera turns at once in every mode and stops where you stop.\n\nDefault: Tight.";
pub const CAMERA_SWAY_ON: &str = "Camera Sway: On";
pub const CAMERA_SWAY_OFF: &str = "Camera Sway: Off";
pub const CAMERA_SWAY_HELP: &str = "When on, the camera sways. It trails behind a turn, then swings round to catch up after you stop turning. Camera Follow sets how far it trails. Loose trails the most, Tight less, and Locked not at all.\n\nWhen off, the camera turns with you at once and stops where you stop. When a wall has pushed the camera in close, the camera also eases back out instead of jumping back.\n\nWhile you are locked on to an enemy, the camera always eases back out from a wall, whether this option is on or off.\n\nDefault: Off.";
pub const BODY_FADE_HELP: &str = "Fades your character when a wall pushes the camera up close.";
pub const HEALTH_EFFECTS: &str = "Health Screen Effects";
pub const HEALTH_EFFECTS_HELP: &str = "Choose the effects drawn over the screen as your health changes: the red vignette at low health, the cyan surge when a medpac heals you or a stim takes effect, and the calm glow when a Force Heal lands on you.";
pub const LOW_HEALTH_VIGNETTE: &str = "Low Health Vignette";
pub const STIM_EFFECT: &str = "Medpac and Stim Effect";
pub const STIM_EFFECT_HELP: &str = "When on, a brief cyan surge washes in from the edges of the screen the moment a medpac heals you or a stim takes effect: the edges tint cyan and pulse twice like a heartbeat, the outer edges of the view split into red and cyan and bend for an instant, the colours turn cooler and crisper, and the view widens a little, then everything settles back. It lasts half a second and stops at once if you take damage. Nothing of it covers the middle of the screen, so your aim is never hidden. While it shows, the low health vignette clears.\n\nWhen off, nothing is drawn when a medpac or a stim lands.\n\nDefault: On.";
pub const FORCE_VIGNETTE: &str = "Force Vignette";
pub const FORCE_VIGNETTE_HELP: &str = "When on, a soft cyan-blue glow swells in from the edges of the screen and slowly fades when a Force Heal lands on you, whether you cast it or a companion did. It is calmer than the medpac's surge: one slow swell over a second, with no colour split, no bending of the view and no change to its width. Small cyan-white sparkles twinkle round the edges of the screen while it shows. It stops at once if you take damage, and nothing of it covers the middle of the screen. While it shows, the low health vignette clears.\n\nThe same glow, without the sparkles, shows when you cast a Force power on yourself, such as Force Speed, Force Aura, Resist Force, Force Valor, Energy Resistance, Fury or Force Sight. Powers you use on others, such as Force Drain, do not show it.\n\nWhen off, nothing is drawn for either of these.\n\nDefault: On.";
pub const LOW_HEALTH_VIGNETTE_HELP: &str = "When on, a red vignette creeps in from the edges of the screen while your health is at a quarter or less, and creeps back out when it rises above a quarter.\n\nWhen off, no vignette is shown at low health.\n\nDefault: On.";
pub const CAMERA_PRESET_HELP: &str =
    "Camera presets. Changing a slider switches the preset to Custom.";
pub const DEFAULT_CAMERA: &str = "Default Camera";
pub const DEFAULT_CAMERA_OPTIONS: &str = "Default Camera Options";
pub const DEFAULT_CAMERA_HELP: &str = "The camera while your weapons are put away. The melee and guns cameras can use these settings too.";
pub const MELEE_CAMERA: &str = "Melee Camera";
pub const MELEE_CAMERA_OPTIONS: &str = "Melee Camera Options";
pub const MELEE_CAMERA_HELP: &str = "The camera while a lightsaber, vibroblade, stun baton or your fists are ready. The camera moves to it when you ready one, and back to the default camera when you put it away. It glides there while Camera Glide is On or Steady, and jumps there while Camera Glide is Off.";
pub const GUN_CAMERA: &str = "Guns Camera";
pub const GUN_CAMERA_OPTIONS: &str = "Guns Camera Options";
pub const GUN_CAMERA_HELP: &str = "The camera while a blaster is ready. The camera moves to it when you ready one, and back to the default camera when you put it away. It glides there while Camera Glide is On or Steady, and jumps there while Camera Glide is Off.";
pub const USE_DEFAULT_CAMERA_ON: &str = "Use Default Camera Settings: On";
pub const USE_DEFAULT_CAMERA_OFF: &str = "Use Default Camera Settings: Off";
pub const USE_DEFAULT_CAMERA_HELP: &str = "When this is on, this camera uses the Default Camera's settings, and the settings below are grayed out. When it is off, this camera uses the settings below.";
pub const CAMERA_GLIDE_ON: &str = "Camera Glide: On";
pub const CAMERA_GLIDE_STEADY: &str = "Camera Glide: Steady";
pub const CAMERA_GLIDE_OFF: &str = "Camera Glide: Off";
pub const CAMERA_GLIDE_HELP: &str = "How the camera moves between the Default, Melee and Guns cameras as you draw, swap and put away weapons.\n\nON: The camera glides to a weapon's camera in 0.3 seconds when you ready the weapon. It glides back to the Default Camera in 1.2 seconds when you put the weapon away. It also glides back while your character puts the weapon away for a moment, to throw a grenade, to open a lock with Security, or to set, disarm or recover a mine. This is the camera of version 0.25.\n\nSTEADY: The camera glides to a weapon's camera in half a second. When you put the weapon away, the camera glides back for as long as a single-bladed lightsaber takes to be put away. A swap between a melee weapon and a blaster glides straight from one camera to the other. The camera keeps the weapon's camera while you throw a grenade, open a lock with Security, or set, disarm or recover a mine.\n\nOFF: The camera jumps to the new camera at once.\n\nDefault: Steady.";
pub const FACE_FORWARD_ON: &str = "Always Face Forward: On";
pub const FACE_FORWARD_OFF: &str = "Always Face Forward: Off";
pub const FACE_FORWARD_HELP: &str = "When this is on, your character always turns to face where the camera looks.\n\nWhen it is off and your weapons are put away, your character faces the direction they are moving. This emulates the original KOTOR movement.\n\nWhile you are locked on to an enemy, your character always faces where the camera looks, whatever this option says.\n\nDefault: On.";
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
pub const COMBAT_OPTIONS_HELP: &str = "Choose how fights play. Jedi Academy and Advanced are real-time combat. Classic KOTOR is the original games' combat, in real time with pause. A mod can add more combat modes. This page also has the controls preset, click-to-move and the options of each mod.";
pub const COMBAT_MODE: &str = "Combat Mode";
pub const COMBAT_MODE_HELP: &str = "Jedi Academy and Advanced play fights in real time. Classic KOTOR (RTwP) plays fights as the original games do, in real time with pause, with KOTOR's own HUD, controls and rules. In Classic KOTOR, Space or the right bumper pauses and resumes the game. A mod can add more combat modes. The game switches modes at once, also during a fight. Every character keeps their health, Force points, effects, items and targets. Jedi Academy and Advanced need Jedi Academy's files. While a game runs, only the saber rules it started with are offered beside the other modes. Press {switch_combat_mode} during play to switch between Classic KOTOR and real-time combat.";
pub const CONTROLS_PRESET: &str = "Controls Preset";
pub const CONTROLS_PRESET_HELP: &str = "This option works in Classic KOTOR combat and in combat modes from mods. With the Classic KOTOR preset, W and S move forward and back, A and D pan the camera left and right, Z and C strafe left and right, Q and E cycle hostile targets, and holding both mouse buttons moves forward. With Modern WASD + RMB, W, A, S and D move and strafe as usual. In both presets the mouse wheel zooms the camera in and out. While the mouse cursor is shown, holding the right mouse button orbits the camera.";
pub const CONTROLS_CLASSIC: &str = "Classic KOTOR";
pub const CONTROLS_MODERN: &str = "Modern WASD + RMB";
pub const CLICK_TO_MOVE: &str = "Click-to-Move";
pub const CLICK_TO_MOVE_HELP: &str = "When this option is on, a left click on walkable ground walks the party leader to that spot. It works in Classic KOTOR combat and in combat modes from mods.";
pub const CLEAR_TARGET_ON_GROUND: &str = "Clear Target on Ground Click";
pub const CLEAR_TARGET_ON_GROUND_HELP: &str = "When this option is on, a left click on empty ground clears the selected target. It works in Classic KOTOR combat and in combat modes from mods. When it is off, as in the original game, the target stays selected.";
pub const HOVER_HOLD: &str = "Steady Hover";
pub const HOVER_HOLD_HELP: &str = "When this option is on, the object under the cursor stays highlighted while the cursor is still over it, even when another object stands closer along the same line. This keeps the highlight from jumping between characters who stand close together. The original game has no such rule.";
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
pub const DISMEMBERMENT: &str = "Lightsaber dismemberment";
pub const DISMEMBERMENT_OFF: &str = "Off";
pub const DISMEMBERMENT_CLASSIC: &str = "Classic";
pub const DISMEMBERMENT_FULL: &str = "Full";
pub const DISMEMBER_HITSTOP: &str = "Dismemberment hit-stop";
pub const CAMERA_SHAKE: &str = "Combat camera shake";
pub const AIM_SIGHTS: &str = "Aim down the sights";
pub const LOW_READY_AUTO: &str = "Automatic low ready";
pub const LOW_READY_AUTO_HELP: &str = "Out of a fight, your gun goes to the low ready by itself after the time that this row sets. The time can be 4, 6, 8 or 10 seconds. The wait starts again each time you fire, hold Aim, charge a shot, deal or take a blow, or tap the low ready or holster key to raise the gun. Your gun stays up while a fight is near you and while you have a target locked. With Off, your gun goes to the low ready only when you tap the low ready or holster key. This option never lowers a lightsaber or any other melee weapon. Select this row to change to the next choice.";
pub const LOW_READY_4: &str = "4 seconds";
pub const LOW_READY_6: &str = "6 seconds";
pub const LOW_READY_8: &str = "8 seconds";
pub const LOW_READY_10: &str = "10 seconds";
pub const LOW_READY_OFF: &str = "Off";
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
/// The character page's AI Style (`pages::Character`), which KOTOR 2's page
/// does not have: its name, the name of each style, and its tip.
pub const AI_STYLE: &str = "AI";
pub const AI_STYLE_DEFAULT: &str = "Default Attack";
pub const AI_STYLE_GRENADIER: &str = "Grenadier";
pub const AI_STYLE_JEDI_SUPPORT: &str = "Jedi Support";
pub const AI_STYLE_RANGED: &str = "Ranged";
pub const AI_STYLE_STATIONARY: &str = "Stationary";
pub const AI_STYLE_HELP: &str = "How this companion fights while no player controls it. With Default Attack, the companion fights as its own scripts choose. A Grenadier prefers to throw grenades. A companion in Jedi Support prefers Force powers that heal and protect the party. A Ranged companion prefers to keep its distance and shoot. A Stationary companion stays where it stands and fights from there. KOTOR 1 does not know Stationary, so in KOTOR 1 it fights as Default Attack.";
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
/// The save screens' time played, before its hours and minutes.
pub const TIME_PLAYED: &str = "Time:";
pub const COLLISION_RESTRICTED: &str = "Collision: Restricted";
pub const COLLISION_LIMITED: &str = "Collision: Limited";
pub const COLLISION_HELP: &str = "Restricted: Characters collide with the world as in the original game. A jump cannot land on furniture or containers.\n\nLimited: A jump can land on tables, crates, containers and other objects.\n\nA change applies when you next start or load a game. In co-op, the host's collision applies.";
pub const CONTROLLER_HELP: &str = "Controller settings.";
pub const LOOK_SPEED_HELP: &str = "How fast the right stick looks around.";
pub const ADS_LOOK_SPEED: &str = "ADS Look Speed";
pub const LOOK_CURVE_NONLINEAR: &str = "Look Curve: Non-linear";
pub const LOOK_CURVE_LINEAR: &str = "Look Curve: Linear";
pub const LOOK_CURVE_EXPONENTIAL: &str = "Look Curve: Exponential";
pub const INPUT_DEVICES_AUTO: &str = "Input Device: Automatic";
pub const INPUT_DEVICES_PAD: &str = "Input Device: Controller Only";
pub const INPUT_DEVICES_KEYS: &str = "Input Device: Keyboard and Mouse Only";
pub const INPUT_DEVICES_HELP: &str = "This setting chooses which devices the game listens to.\n\nAutomatic: The keyboard, the mouse and every controller all work, and the button prompts follow the device you used last. Automatic is the default.\n\nController Only: The game ignores the keyboard and the mouse while a controller is connected. Choose this when Steam Input makes one controller press reach the game twice, once as a controller button and once as a key or a mouse click. Text typed into a text box still arrives, so Steam's on-screen keyboard works. With no controller connected, the keyboard and the mouse work again.\n\nKeyboard and Mouse Only: The game ignores every controller.";
pub const LOOK_CURVE_HELP: &str = "How the right stick's push becomes the speed the view turns at.\n\nNon-linear: A small push turns the view slowly, for fine aim, and the speed quickens toward the stick's edge. The default.\n\nLinear: The speed grows evenly with the push, from the middle to the edge.\n\nExponential: Finer still near the middle; the speed stays low until the stick nears its edge.";
pub const ADS_LOOK_SPEED_HELP: &str = "How fast the right stick looks around while you aim a blaster down its sights, relative to the screen's zoom: 0% to 150%.\n\nAt 100% the sensitivity decrease is proportional to the amount of zoom, so it moves at the same relative speed. Above 100% it moves faster than that, and below 100% slower.\n\nDefault: 100%.";
pub const AIM_ASSIST: &str = "Aim Assist";
pub const AIM_ASSIST_HELP: &str = "Aim assist only applies to a controller. It never helps the mouse, and it only works while the character holds a blaster, or while it uses a held Force power such as Force Lightning or Drain Life, which it helps as it helps a blaster aimed down its sights. Aim Assist Tuning's \"Aim assist applies to\" can limit it to the blaster or to the Force.\n\nWhile the reticle is over or near an enemy, the right stick turns the view more slowly. While you push a stick, the view follows an enemy that moves and is drawn gently toward it. When you raise the blaster to aim down its sights, the view is drawn onto an enemy close to the reticle. Pushing the right stick hard away from the enemy turns all of this off for that push.\n\nAim assist only helps with an enemy you can see.";
pub const AIM_ASSIST_TUNING: &str = "Aim Assist Tuning";
pub const TOGGLE_CROUCH: &str = "Toggle crouch";
pub const TOGGLE_CROUCH_HELP: &str = "ON: The controller's Crouch button (B by default) crouches when pressed and stands when pressed again. A jump also stands the character up. Pressed while running, it rolls, as a tap of the button does when this is off.\n\nOFF: The character crouches only while the button is held, the default.\n\nOn the keyboard both are always there: Crouch (hold) on the left Ctrl and Crouch (toggle) on C.";
pub const AIM_APPLIES: &str = "Aim assist applies to";
pub const AIM_APPLIES_ALL: &str = "All";
pub const AIM_APPLIES_BOTH: &str = "Blaster + Force";
pub const AIM_APPLIES_BLASTER_MELEE: &str = "Blaster + Melee";
pub const AIM_APPLIES_FORCE_MELEE: &str = "Force + Melee";
pub const AIM_APPLIES_BLASTER: &str = "Blaster";
pub const AIM_APPLIES_FORCE: &str = "Force";
pub const AIM_APPLIES_MELEE: &str = "Melee";
pub const AIM_APPLIES_HELP: &str = "What aim assist helps you aim. Choose any mix of these three, or All.

Blaster: A blaster, from the hip and down its sights.

Force: A held Force power such as Force Lightning or Drain Life, whatever is in hand. It is helped as a blaster fired from the hip is, or as one aimed down its sights if Force Aim Assist Level below is set to ADS.

Melee: A lightsaber, a sword, a vibroblade, a stun baton or the fists, while drawn for a fight. It is helped as a blaster fired from the hip is, with the same range and no snap.

What the choice leaves out gets no help. The Preset above does not change it.

Default: All.";
pub const AIM_FORCE_LEVEL: &str = "Force Aim Assist Level";
pub const AIM_FORCE_LEVEL_ADS: &str = "ADS";
pub const AIM_FORCE_LEVEL_HIP: &str = "Hipfire";
pub const AIM_FORCE_LEVEL_HELP: &str =
    "How strongly aim assist helps a held Force power such as Force Lightning or Drain Life.

Hipfire: As a blaster fired from the hip is, with the hipfire range and no snap. It keeps you on a target you are channelling into without pulling the camera as the power starts.

ADS: As a blaster aimed down its sights is, with the ADS range and a snap toward an enemy near the reticle as the power starts.

It only matters while Aim assist applies to includes the Force.

Default: Hipfire.";
pub const AIM_PRESET: &str = "Preset";
pub const AIM_PRESET_DEFAULT: &str = "Default";
pub const AIM_PRESET_COD: &str = "COD";
pub const AIM_PRESET_HIGH: &str = "High";
pub const AIM_PRESET_LOW: &str = "Low";
pub const AIM_PRESET_SENSITIVITY: &str = "Just Sensitivity";
pub const AIM_PRESET_CUSTOM: &str = "Custom";
pub const AIM_PRESET_HELP: &str = "Sets every value of the Hip Fire and Aim Down Sights pages at once.\n\nDefault: The usual help: the view slows near an enemy and follows one that moves, more the nearer the reticle is to it, and less from the hip than down the sights. The view does not snap as you raise the sights.\n\nCOD: As in Call of Duty: no help at all from the hip, Default's slowing and following down the sights, and a firm snap onto an enemy near the reticle as you raise the sights.\n\nHigh: Stronger help, further away and in a wider area round the reticle, and a gentle snap toward an enemy as you raise the sights.\n\nLow: Weaker help, nearer and in a narrower area.\n\nJust Sensitivity: The view only turns more slowly while the reticle is close to an enemy. It is never drawn or pulled toward one.\n\nChanging any of those values shows Custom.";
pub const AIM_ASSIST_TUNING_HELP: &str = "Adjusts what aim assist helps (a blaster, a held Force power, a melee weapon), how far away it helps and how strongly it helps, from the hip and down the sights. Each change takes effect at once, during play.";
pub const AIM_HIP_PAGE: &str = "Hip Fire";
pub const AIM_HIP_PAGE_HELP: &str = "How aim assist helps with a gun fired from the hip, a melee weapon, or a held Force power while Force Aim Assist Level is Hip: its range, its outer cone, its friction and its rotational assist.";
pub const AIM_ADS_PAGE: &str = "Aim Down Sights";
pub const AIM_ADS_PAGE_HELP: &str = "How aim assist helps with a gun raised to aim down its sights, or a held Force power while Force Aim Assist Level is ADS: its range, its cones, its friction, its rotational assist and the snap as you raise the sights.";
pub const AIM_HIP_RANGE: &str = "Range";
pub const AIM_HIP_RANGE_HELP: &str = "The farthest an enemy can be for aim assist to help while the gun is fired from the hip, or a melee weapon is used. The default is 10 meters.";
pub const AIM_ADS_RANGE: &str = "Range";
pub const AIM_ADS_RANGE_HELP: &str = "The farthest an enemy can be for aim assist to help while the gun is raised to aim down its sights. The default is 50 meters.";
pub const AIM_INNER_CONE: &str = "Inner cone";
pub const AIM_INNER_CONE_HELP: &str = "How far from the reticle an enemy can be for the aim down sights snap to draw the view onto it. The default is 4 degrees.";
pub const AIM_OUTER_CONE: &str = "Outer cone";
pub const AIM_OUTER_CONE_HELP: &str = "How far from the reticle aim assist looks for an enemy while you fire from the hip. Friction and rotational assist work anywhere inside this cone. The default is 12 degrees.";
pub const AIM_ADS_OUTER_CONE_HELP: &str = "How far from the reticle aim assist looks for an enemy while you aim down the sights. Friction and rotational assist work anywhere inside this cone. The sights zoom in, so the same cone covers more of the screen than from the hip: the default, 8 degrees, covers about as much of the screen as the hip's 12. The default is 8 degrees.";
pub const AIM_FRICTION: &str = "Friction";
pub const AIM_FRICTION_HELP: &str = "How fast the right stick turns the view with the reticle on an enemy, as a share of its usual speed, while you aim down the sights. The view slows more the nearer the reticle is to the enemy, from the edge of the outer cone in. A lower value slows the view more. 100% turns friction off. The default is 60%.";
pub const AIM_HIP_FRICTION_HELP: &str = "How fast the right stick turns the view with the reticle on an enemy, as a share of its usual speed, while you fire from the hip. The view slows more the nearer the reticle is to the enemy, from the edge of the outer cone in. A lower value slows the view more. 100% turns friction off. The default is 75%.";
pub const AIM_ROTATIONAL: &str = "Rotational assist";
pub const AIM_ROTATIONAL_HELP: &str = "How strongly the view follows an enemy that moves across the screen, and how strongly the view is drawn toward that enemy, while you aim down the sights. Rotational assist only works while you push a stick, and it follows an enemy more strongly the nearer the reticle is to it. The default is 35%.";
pub const AIM_HIP_ROTATIONAL_HELP: &str = "How strongly the view follows an enemy that moves across the screen, and how strongly the view is drawn toward that enemy, while you fire from the hip. Rotational assist only works while you push a stick, and it follows an enemy more strongly the nearer the reticle is to it. The default is 20%.";
pub const AIM_SNAP: &str = "Aim down sights snap";
pub const AIM_SNAP_HELP: &str = "How long the view is drawn toward an enemy inside the inner cone after the player raises the gun to aim down its sights. It only works when Snap strength is above Off. It only draws the view onto an enemy within the snap range below. The default is 0.25 seconds.";
pub const AIM_SNAP_STRENGTH: &str = "Snap strength";
pub const AIM_SNAP_STRENGTH_HELP: &str = "How hard the aim down sights snap draws the view onto an enemy, as how much of the way to the enemy it turns the view over the whole snap. A lower value is a gentler pull. 100% puts the view on the enemy at once. Off turns the snap off. The snap only moves the view while a stick is pushed. The default is Off.";
pub const AIM_SNAP_INSTANT: &str = "100% (instant)";
pub const AIM_SNAP_RANGE: &str = "Snap range";
pub const AIM_SNAP_RANGE_HELP: &str = "The farthest an enemy can be for the aim down sights snap to draw the view onto it. Friction and rotational assist still help out to the aim down sights range. The default is 30 meters.";
pub const AIM_POINT: &str = "Aim point";
pub const AIM_POINT_HELP: &str = "Where on an enemy aim assist aims, from the chest to the head. The default is the chest. When the reticle is already on the enemy's head, aim assist aims at the head.";
pub const AIM_DEBUG: &str = "Show aim assist debug";
pub const AIM_DEBUG_HELP: &str = "Draws what aim assist works with, for testing. The inner cone is yellow and the outer cone is blue. The line of sight to the enemy aim assist helps with is green, and the enemy's body is red.";
pub const DEAD_ZONE_HELP: &str = "How far a stick must move before it registers, as a share of its travel from its middle: 0% to 100%. At 100% the stick does not move the view or the character at all.\n\nA worn stick that drifts on its own needs a larger dead zone. 0% takes every movement of the stick, however small: the view may drift, or your character creep, if a stick does not rest exactly in its middle.\n\nDefault: 13%.";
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
pub const DISMEMBERMENT_HELP: &str = "Controls how often killing slashes slice enemies along the blade's swing plane. Off disables dismemberment; Classic cuts on heavy kills and about one in three ordinary kills; Full cuts on every fast slashing kill.";
pub const DISMEMBER_HITSTOP_HELP: &str = "Adds a brief impact freeze on heavy dismemberments, decapitations, multi-kills and the final kill of a fight. Solo play only.";
pub const CAMERA_SHAKE_HELP: &str =
    "Adds brief camera impact shakes on perfect blocks and lightsaber dismemberments.";
pub const AIM_SIGHTS_HELP: &str = "This option applies to the first-person view. When it is ticked, holding Aim raises a rifle, a repeating blaster or a pistol to your character's eye, and you look along its sights. A heavy repeating blaster is never raised to the eye. When it is not ticked, holding Aim pulls the gun a little closer to the middle of the screen instead.\n\nAim always slows your character to a walk and steadies the shot, whatever this option says.";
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
pub const DARK_ROOM_LIGHT: &str = "Dark Room Light";
pub const DARK_ROOM_LIGHT_HELP: &str =
    "Adds extra light to dark and unlit rooms under Enhanced lighting.";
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
pub const VOLUMETRICS_ULTRA: &str = "Ultra (RT)";
pub const VOLUMETRICS_HELP: &str = "Volumetric light shafts and fog scattering. Low draws the light of fewer lamps in the air than High.\n\nA remaster can give an area a fog grid, which lights the air with every lamp of the area. There, Low draws a coarser fog with no beams, and High draws the beams of the sun and of chosen lamps blocked by walls. Ultra (RT) is offered only in such an area, on a card that traces rays. It uses ray tracing so that walls and characters block the light of every lamp in the fog. Ultra needs Shadows at Ultra, and otherwise draws as High.\n\nNeeds Enhanced lighting, and anti-aliasing set to Off, TAA, FSR, DLAA or DLSS. Anti-aliasing at 2x or 4x turns Volumetrics off.";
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
pub const RETICLE: &str = "Reticle Settings";
pub const RETICLE_HELP: &str = "Choose which reticles are visible and how they look, and whether Swap to previous and next interaction can step to other objects.\n\nThe interaction reticle marks the door, container, corpse or character that is your target, and can also mark enemies. It can be the original game's reticle or a glow around the target's outline, and the enemy you are locked on to has a style of its own. A target with a reticle that is off the screen has a small arrow at the side of the screen pointing to it.\n\nThe crosshair can be shown or hidden with your weapons away, with a melee weapon, with a blaster, aiming down a blaster's sights, while using a Force power, and with a grenade. Medpacs, stims and energy shields keep the crosshair of whatever you were holding when you used them. While you are locked on to an enemy, the crosshair is hidden.";
pub const RETICLE_AWAY: &str = "Reticle when weapons are away";
pub const RETICLE_AWAY_HELP: &str = "When on, the reticle is visible while your weapons are put away.\n\nWhen off, no reticle is visible while your weapons are put away.\n\nDefault: Off.";
pub const RETICLE_MELEE: &str = "Reticle using melee";
pub const RETICLE_MELEE_HELP: &str = "When on, the reticle is visible while a lightsaber or another melee weapon is readied.\n\nWhen off, no reticle is visible while a lightsaber or another melee weapon is readied.\n\nDefault: Off.";
pub const RETICLE_BLASTER: &str = "Reticle using blaster hipfire";
pub const RETICLE_BLASTER_HELP: &str = "When on, the blaster's reticle is visible while a blaster is readied and not aimed down its sights.\n\nWhen off, no reticle is visible while a blaster is readied and not aimed down its sights.\n\nDefault: On.";
pub const RETICLE_BLASTER_ADS: &str = "Reticle using blaster ADS";
pub const RETICLE_BLASTER_ADS_HELP: &str = "When on, the blaster's reticle is visible while you aim down the sights (ADS) of a blaster.\n\nWhen off, no reticle is visible while you aim down a blaster's sights.\n\nDefault: On.";
pub const RETICLE_FORCE: &str = "Reticle using Force powers";
pub const RETICLE_FORCE_HELP: &str = "When on, the reticle is visible while you use a Force power with a melee weapon or a blaster readied.\n\nWhen off, no reticle is visible while you use a Force power with a melee weapon or a blaster readied.\n\nWith your weapons away, a Force power follows \"Reticle when weapons are away\" instead.\n\nDefault: Off.";
pub const RETICLE_GRENADE: &str = "Reticle using grenades";
pub const RETICLE_GRENADE_HELP: &str = "When on, the reticle is visible while a grenade is readied, to aim the throw.\n\nWhen off, no reticle is visible while a grenade is readied.\n\nDefault: On.";
pub const RETICLE_FIRST_PERSON: &str = "First Person Reticle";
pub const RETICLE_FIRST_PERSON_HELP: &str = "When on, the crosshair is visible in first person whatever you hold: with your weapons away, a melee weapon, a blaster from the hip or down its sights, a Force power or a grenade. It changes only those crosshair options above; the reticles on non-enemies, on enemies and on the enemy you are locked on to keep their own settings. Third person always follows the options above.\n\nWhen off, first person uses the same crosshair settings as third person.\n\nDefault: On.";
pub const INTERACT_RETICLE: &str = "Interaction reticle on non-enemies";
pub const INTERACT_RETICLE_HELP: &str = "ON: The door, container, corpse or character you can talk to that is your target is marked, as \"Non-enemy reticle style\" says: the original game's reticle, a glow around its outline, or a white dot.\n\nOFF: A door, a container, a corpse or a character you can talk to is not marked. The target's name and actions still show.\n\nDefault: On.";
pub const ENEMY_RETICLE: &str = "Reticle on enemies";
pub const INTERACTION_STEPPING: &str = "Interaction Stepping";
pub const INTERACTION_STEPPING_HELP: &str = "ON: The Swap to previous and next interaction keys move through your target's actions and then on to the next object within reach, in any direction. With no target, they pick the object nearest to where you are looking. When you stand still, the camera turns quickly to an object that is off the screen. It does not turn while you move, and it never turns to an enemy. Moving, or turning the camera yourself, stops the turn. While an enemy is within reach, only enemies can be stepped to.\n\nOFF: The Swap to previous and next interaction keys only move through your target's actions, such as Open and Security on a door. They never move to another object.\n\nWhile you are locked on to an enemy, these keys step between enemies instead, whether this option is on or off.\n\nThe mouse wheel also moves through your target's actions. It never moves to another object or to another enemy, whether this option is on or off.\n\nDefault: On.";
pub const INTERACT_RETICLE_STYLE: &str = "Non-enemy reticle style";
pub const INTERACT_RETICLE_STYLE_HELP: &str = "Vanilla: The door, container, corpse or character you can talk to that you are looking at has the original game's reticle around it.\n\nGlow Outline: The reticle is replaced by a thin glow around the outline of the door, container, corpse or character, in the colour of the menus.\n\nDot: A white dot the size of the crosshair's is drawn on the target, on a character's chest and on the middle of a door, container or corpse, with a thin white glow around the dot.\n\nThis option does nothing while \"Interaction reticle on non-enemies\" is off.\n\nDefault: Vanilla.";
pub const INTERACT_RETICLE_VANILLA: &str = "Vanilla";
pub const INTERACT_RETICLE_GLOW: &str = "Glow Outline";
pub const INTERACT_RETICLE_DOT: &str = "Dot";
pub const ENEMY_RETICLE_HELP: &str = "ON: A hostile target is marked, as \"Enemy reticle style\" says: the red combat reticle, a red glow around its outline, or a dot on its chest.\n\nOFF: Only a door, a container, a corpse or a character you can talk to is marked. A hostile target is not, unless you are locked on to it.\n\nDefault: Off.";
pub const ENEMY_RETICLE_STYLE: &str = "Enemy reticle style";
pub const ENEMY_RETICLE_STYLE_HELP: &str = "Vanilla: The red combat reticle, four arrows pointing in, is drawn around a hostile target.\n\nGlow Outline: The combat reticle is replaced by a thin red glow around the hostile target's outline.\n\nDot: A red dot, the size of the crosshair's dot, is drawn on the hostile target's chest. A thin white glow surrounds the dot. The glow is only around the dot, not around the enemy.\n\nThis style is used for an enemy you look at while \"Reticle on enemies\" is on. The enemy you are locked on to takes \"Lock-on reticle style\" instead.\n\nDefault: Vanilla.";
pub const LOCK_RETICLE_STYLE: &str = "Lock-on reticle style";
pub const LOCK_RETICLE_STYLE_HELP: &str = "How the enemy you are locked on to is marked.\n\nVanilla: The red combat reticle, four arrows pointing in, is drawn around the enemy.\n\nGlow Outline: A thin red glow is drawn around the enemy's outline.\n\nDot: A dot like the crosshair's dot, in the colour of the menus, is drawn on the enemy's chest, with a thin white glow around the dot. When the lock goes to another enemy, the glow briefly swells out and settles back.\n\nDefault: Dot.";
pub const ENEMY_RETICLE_VANILLA: &str = "Vanilla";
pub const ENEMY_RETICLE_GLOW: &str = "Glow Outline";
pub const ENEMY_RETICLE_DOT: &str = "Dot";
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
pub const FRAME_GEN: &str = "Frame Generation";
pub const FRAME_GEN_OFF: &str = "Off";
pub const FRAME_GEN_FSR3: &str = "FSR 3.1";
pub const LOW_LATENCY: &str = "Low Latency Mode";
pub const LOW_LATENCY_OFF: &str = "Off";
pub const LOW_LATENCY_ON: &str = "On";
pub const LOW_LATENCY_BOOST: &str = "On + Boost";
pub const LOW_LATENCY_HELP: &str = "Low latency mode makes the game wait to read your input until the graphics card is nearly ready to draw the next frame. Your actions then show up on screen sooner. It helps most when the graphics card limits the frame rate, and when frame generation is on. It can lower the frame rate by a few percent. On + Boost also keeps an NVIDIA graphics card's clock speed high while the game waits, which lowers the delay a little more but uses more power.";
pub const FRAME_GEN_HELP: &str = "Generates intermediate frames between rendered ones to raise the frame rate. Frame generation works best when the game runs at 60 frames per second or more without it. It adds about one frame of input delay.";
pub const NEEDS_SINGLE_SAMPLE_AA: &str =
    "Needs Off, TAA, FSR, DLAA or DLSS anti-aliasing (not 2x or 4x).";
pub const NEEDS_FRAME_GEN_SUPPORT: &str = "Not supported on this graphics card or build.";
pub const FRAME_LIMIT_HELP: &str = "Limits the frames per second the game displays. When Frame Generation is on, this limit caps total displayed frames, so the game renders half as many real frames. A lower limit keeps the graphics card cooler and quieter. With V-Sync off, Off still stops at 240.";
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
pub const SOLO_TITLE: &str = "Single Player";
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
/// The save screens' characters, bookmarks and select mode
/// (`screens::save_groups`).
pub const SWITCH_CHARACTERS: &str = "Switch Characters";
pub const CHARACTERS: &str = "Characters";
pub const OLD_SAVES: &str = "Old Save Game";
pub const BOOKMARK: &str = "Bookmark";
pub const REMOVE_BOOKMARK: &str = "Remove Bookmark";
pub const UNBOOKMARK: &str = "Unbookmark";
pub const SELECT_ALL: &str = "Select All";
/// The pad's hint for Y on the save screens, apart from A's "Select".
pub const SELECT_SAVES: &str = "Select Saves";
pub const ALL: &str = "All";
pub const RENAME: &str = "Rename";
/// The pad's keyboard's keys (`keyboard`).
pub const CAPS: &str = "Caps";
pub const SPACE: &str = "Space";
pub const DONE: &str = "Done";
pub const DELETE_ONE_SAVE: &str = "Delete the selected saved game?";
/// `{count}` is how many.
pub const DELETE_SAVES: &str = "Delete the {count} selected saved games?";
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

/// What the game tells the player when FSR 3.1 frame generation fails.
pub fn frame_gen_failed_notice(at_start: bool) -> String {
    if at_start {
        "FSR 3.1 frame generation could not start on this graphics card, so the game uses normal presentation instead.".to_string()
    } else {
        "FSR 3.1 frame generation stopped working on this graphics card, so the game uses normal presentation instead.".to_string()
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
pub const COMPUTER_WAITING_HOST: &str = "Waiting for the host...";
pub const RECONNECTING_HOST: &str = "Connection to the host lost. Reconnecting...";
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
pub const LOBBY_COMBAT_CLASSIC_NO_JA: &str = "Classic KOTOR (No JA)";
pub const LOBBY_COMBAT_LOCKED_NO_JA: &str =
    "Classic KOTOR without Jedi Academy. Install Jedi Academy to host real-time combat.";
pub const LOBBY_COMBAT_LOCKED_JA_OFF: &str = "Classic KOTOR without Jedi Academy. Jedi Academy is off in this profile. Turn it on to host real-time combat.";
pub const LOBBY_COMBAT_CLASSIC_HELP: &str = "Classic KOTOR without Jedi Academy. Players without Jedi Academy can join. Press to switch to real-time and Classic combat (requires Jedi Academy).";
/// Shown on the host's Start button when real-time combat is selected and one
/// or more joined guests do not have Jedi Academy installed.
pub fn lobby_missing_ja(players: &str) -> String {
    format!(
        "{players} does not have Jedi Academy. Switch Combat Rules to Classic KOTOR (No JA) to start."
    )
}
/// Shown on the host's Start button when one or more guests have other mods
/// than the host in a session with Jedi Academy (`ja_assets`) or without it.
pub fn lobby_other_mods(players: &str, ja_assets: bool) -> String {
    let (here, other) = match ja_assets {
        true => ("in real-time combat", LOBBY_COMBAT_CLASSIC_NO_JA),
        false => ("in Classic KOTOR without Jedi Academy", "real-time combat"),
    };
    format!(
        "The mods of {players} differ from the host's mods {here}. Switch Combat Rules to {other} to start."
    )
}
/// The word before a character's level in a lobby slot ("Soldier, level 4").
pub const LOBBY_LEVEL: &str = "level";
pub const GAME_KOTOR: &str = "Knights of the Old Republic";
pub const GAME_KOTOR2: &str = "Knights of the Old Republic II";

/// The lobby's address line: "Join code: K4P-9TX (192.168.1.20:7777)" or
/// "Friends join at 192.168.1.20:7777".
pub fn lobby_address(address: &str, join_code: Option<&str>) -> String {
    match join_code {
        Some(code) => format!("Join code: {code} ({address})"),
        None => format!("Friends join at {address}"),
    }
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

/// The combat test character page's own words (`game::debug_terminal`).
/// The names of the attributes, skills, classes and alignment come from
/// the game's talk table and tables.
pub mod terminal {
    pub const TITLE: &str = "Edit Character";
    pub const MEMBER: &str = "Party Member";
    pub const MEMBER_HELP: &str = "The party member to edit.";
    /// A party member with no name (a player who made no character).
    pub const UNNAMED: &str = "Player";
    /// The class of a character the game made without one (the combat test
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

/// A guest at a computer asking the host to approve the reply it picked:
/// "Carth asks you to approve a choice: Security Terminal".
pub fn asks_computer(name: &[u8], terminal: &[u8]) -> Vec<u8> {
    [name, b" asks you to approve a choice: ", terminal].concat()
}

/// The keys that answer a request from a computer: "Y: approve   N: decline".
pub fn answers_computer(accept: &[u8], end: &[u8]) -> Vec<u8> {
    [accept, b": approve   ", end, b": decline"].concat()
}

/// The keys that answer a request (R5): "Y: accept   N: end".
pub fn answers(accept: &[u8], end: &[u8]) -> Vec<u8> {
    [accept, b": accept   ", end, b": end"].concat()
}

/// Sandbox screens and HUD. Native class names come from the active talk table.
pub mod sandbox {
    pub use super::{BACK, CANCEL, DELETE, terminal::NONE};
    pub const TOOL_SPAWN: &str = "Spawn NPC";
    pub const TOOL_CUSTOMIZE: &str = "Customize NPC";
    pub const FLIGHT_ON: &str = "Noclip: On";
    pub const FLIGHT_OFF: &str = "Noclip: Off";
    pub const GOD_FLIGHT: &[u8] = b"God Mode + Noclip";
    pub const REFILL: &str = "Refill Vitality and Force";
    pub const WORKBENCH: &str = "Workbench";

    pub const SEARCH_AREA: &str = "Search areas...";
    pub const SEARCH_POWER: &str = "Search Force powers...";
    pub const SEARCH_ABILITY: &str = "Search feats...";
    pub const SEARCH_WEAPON: &str = "Search weapons...";
    pub const SEARCH: &str = "Search NPCs...";
    use super::bytes;

    pub const ADD_FEAT: &str = "Add Feat";
    pub const ADD_POWER: &str = "Add Force Power";
    pub const AI_OFF: &str = "AI: Off";
    pub const AI_ON: &str = "AI: On";
    pub const CLEAR_ALL_NPCS: &str = "Remove All NPCs";
    pub const CONFIRM_CLEAR: &str = "Remove all spawned NPCs?";
    pub const CONTINUE: &str = "Continue";
    pub const COPY_TO_TOOL_BLASTER: &str = "Copy to Tool Blaster";
    pub const CREATE_CHARACTER: &str = "Create Character";
    pub const CUSTOMIZE_NPCS: &str = "Customize NPCs";
    pub const DEFAULT: &str = "Default";
    pub const DELETE_NPC: &str = "Remove NPC";
    pub const DUAL_WIELD: &str = "Dual Wield";
    pub const FEATS: &str = "Feats";
    pub const FORCE_POWERS: &str = "Force Powers";
    pub const FRIENDLY: &str = "Friendly";
    pub const HOSTILE: &str = "Hostile";
    pub const HOSTILITY_FRIENDLY: &str = "Faction: Friendly";
    pub const HOSTILITY_HOSTILE: &str = "Faction: Hostile";
    pub const HOSTILITY_KEEP_CURRENT: &str = "Faction: No change";
    pub const LOADING_NPC_CATALOGUE: &str = "Loading NPCs";
    pub const MAIN_HAND: &str = "Main Hand";
    pub const MAP: &str = "Location";
    pub const MODULE: &str = "Area";
    pub const NEW_CHARACTER: &str = "New Character";
    pub const NO: &str = "No";
    pub const NO_NPC_SELECTED: &str = "No NPC selected";
    pub const NO_NPC_TEMPLATES_AVAILABLE: &str = "No NPCs available";
    pub const NPCS: &str = "NPCs";
    pub const CREATURE_DEFAULT: &str = "No change";
    pub const CREATURE_FEATS: &str = "NPC Feats";
    pub const CREATURE_FORCE_POWERS: &str = "NPC Force Powers";
    pub const OFF_HAND: &str = "Off Hand";
    pub const PICK_A_CHARACTER: &str = "Select a Character";
    pub const REMOVE_FEAT: &str = "Remove Feat";
    pub const REMOVE_POWER: &str = "Remove Force Power";
    pub const SANDBOX_DESTINATION: &str = "Select an Area";
    pub const SELECT_FEAT: &str = "Select Feat";
    pub const SELECT_FORCE_POWER: &str = "Select Force Power";
    pub const SINGLE_TWO_HANDS: &str = "Single Weapon";
    pub const SPAWN: &str = "Spawn";
    pub const TARGET_PLAYER_OFF: &str = "Target Player: Off";
    pub const TARGET_PLAYER_ON: &str = "Target Player: On";
    pub const QUICK_START_TSL: &str = "Quick Start (Level 20 Jedi, Peragus)";
    pub const QUICK_START: &str = "Quick Start (Level 20 Jedi, Star Forge)";
    pub const RESUME: &str = "Resume Sandbox Save";
    pub const USE_CHARACTER: &str = "Use Character";
    pub const YES: &str = "Yes";

    pub const TOOL: &[u8] = b"Tool Blaster";
    pub const TOOL_DAMAGE: &[u8] = b"Damage: 0";
    pub const TOOL_DESCRIPTION: &[u8] =
        b"Copy an NPC from the Sandbox Menu, then fire to spawn it. Deals no damage.";
    pub fn delete_character(name: &str) -> String {
        format!("Delete the entire saved game {name}?")
    }
    pub fn hp(value: u16) -> String {
        if value == 0 {
            "Vitality: --".into()
        } else {
            format!("Vitality {value}")
        }
    }
    pub fn fp(value: u16) -> String {
        if value == u16::MAX {
            "Force: --".into()
        } else {
            format!("Force {value}")
        }
    }
    pub fn row(index: u16) -> String {
        format!("Row {index}")
    }
    pub fn health(level: u8, health: u16) -> String {
        format!("Level {level}  Vitality {health}")
    }
    pub fn feats(force: u16, feats: usize) -> String {
        format!("Force {force}    Feats {feats}")
    }
    pub fn variant(index: usize, count: usize) -> String {
        format!("Build {index}/{count}")
    }
    pub fn look(index: usize, count: usize) -> String {
        format!("Appearance {index}/{count}")
    }
    pub const COMPUTER: &str = "Sandbox Terminal";
    pub const ALIGNMENT: &str = "Alignment";
    pub const LEVELS: &str = "Character level";
    pub const LOG_OUT: &str = "Log out";
    pub const CHANGE_MAP: &str = "Change Area";
    pub const UNDO: &str = "Undo one level";
    pub const RESET: &str = "Reset to level 1";
    pub const RESET_QUESTION: &str = "Reset to level 1? Imported builds without level 1 history use class defaults. XP and equipment are kept.";
    pub const SPAWN_MENU: &[u8] = b"Sandbox Menu";
    pub const GOD_ON: &str = "God Mode: On";
    pub const GOD_OFF: &str = "God Mode: Off";

    pub fn class_label(game: vfs::Game) -> &'static str {
        if game == vfs::Game::Kotor2 {
            "Prestige class"
        } else {
            "Jedi class"
        }
    }

    pub fn class_status(game: vfs::Game, terminal: &crate::sandbox::Terminal) -> Vec<u8> {
        let mut message = bytes("Starting class: ");
        message.extend_from_slice(&terminal.starting);
        message.extend(bytes(&format!("\n{}: ", class_label(game))));
        message.extend_from_slice(terminal.second.as_deref().unwrap_or(NONE.as_bytes()));
        message.extend(bytes(
            "\nUndo all levels in the second class before changing or removing it.",
        ));
        message
    }

    pub fn alignment((current, maximum): (i32, u8)) -> Vec<u8> {
        bytes(&format!(
            "Current alignment: {current}\nDark side: 0. Light side: {maximum}."
        ))
    }

    pub fn level(current: u8) -> Vec<u8> {
        bytes(&format!(
            "Current level: {current}\nYou keep your XP when you undo levels."
        ))
    }
}
