This is **kjk 0.26.0-rc.1**, the first test build of kjk 0.26.0. It follows v0.25.0.

These are the largest changes:

- Classic KOTOR combat, in real time with pause, is now part of the game. The player can switch between it and real-time combat at any moment.
- Saves of the original KOTOR and KOTOR 2 can be imported into kjk with the save editor.
- A camera overhaul, with a camera for each kind of weapon, a lock-on and new reticle settings. (@Mohow123)
- Aim assist and new vibration for controllers. (@Mohow123)
- First-person arms that handle guns, grenades, blades and Force powers, and aiming down a gun's sights. (@Talilard1)
- Lightsaber dismemberment that cuts along the path of the blade.
- Changes to lightsaber duels under the Jedi Academy rules and the Advanced rules.
- Save screens in the style of KOTOR 2, with saves grouped by character, screenshots, bookmarks and renaming. (@Talilard1)
- Join codes for co-op. The host no longer needs to forward a port.
- Faster frames on Macs, and ray tracing on Macs whose graphics card supports ray queries. (@Superd22)
- Many fixes to conversations, animations, lighting, menus, mods and KOTOR 2's rules.

Every player in a co-op game needs `kjk v0.26.0-rc.1`. The network protocol and the game's simulation changed since v0.25.0, so this build cannot play together with v0.25.0. Saves from v0.25.0 load in this build and are converted automatically.

## Classic KOTOR combat

- kjk now has Classic KOTOR combat. It plays fights as KOTOR and KOTOR 2 do, in real time with pause. It uses KOTOR's own HUD and controls, and the original games' rules for combat, Force powers and targeting.
- Classic KOTOR combat is part of every release package. The player does not need to install a mod for it.
- To turn it on, open Options, go to the Gameplay page, open Combat Mode, and choose "Classic KOTOR (RTwP)".
- The player can also press F7 during play, even in the middle of a fight. F7 switches between Classic KOTOR and real-time combat. Every character keeps their health, Force points, effects, items and targets through the switch.
- The game saves the choice. The next load or new game starts in the mode the player used last.
- In Classic KOTOR, Space or the right bumper pauses and resumes the game.
- On a gamepad in Classic KOTOR, LT and RT step to the previous and the next combat target. B cancels the first action in the queue.
- With Jedi Academy installed, a new player starts in real-time combat with Jedi Academy's saber rules. Without Jedi Academy, the two real-time choices, Jedi Academy and Advanced, are greyed out, and the game starts in Classic KOTOR.
- The Combat Mode page has three rows for the controls of Classic KOTOR. They also work in combat modes from mods.
- Controls Preset chooses between the Classic KOTOR controls and Modern WASD + RMB. With the Classic KOTOR controls, W and S move forward and back, A and D turn the camera left and right, Z and C strafe, and Q and E step through hostile targets. With Modern WASD + RMB, W, A, S and D move and strafe as usual.
- With Click-to-Move on, a left click on walkable ground walks the party leader to that spot.
- With Clear Target on Ground Click on, a left click on empty ground clears the selected target. With it off, the target stays selected, as in the original game.
- The Combat Mode page also has Classic KOTOR's own options. Nine of them choose when the game pauses by itself.
- By default, the game pauses when the party leader first sees an enemy, when a party member falls, when the cursor first points at a hostile mine that the party has found, and when the player changes targets in combat.
- The other five pauses are off by default. They pause the game at the end of each of the party leader's 3-second rounds, when a party member's target is defeated, when a party member's hit deals no damage, when a party member drops to 25% of their vitality or less, and when the player scrolls the target menu or the action bar.
- With Keep Attacking on, a party member who has nothing queued attacks their living target again in the next round. It is on by default.
- With Free Item Each Round on, each character can use one item from the inventory once per round without losing an attack. It is on by default.
- Combat Log Detail chooses whether the combat log also lists the attacks that miss. Full lists them, and it is the default. Brief lists only the hits, the deflected blaster bolts and the saving throws.
- With "Show Dodged, Parried, Immune and Deflected" on, these words float over the target of an attack that it dodges, parries, is immune to or deflects. The original games show none of these words, so the option is off by default.
- "Stun Save Difficulty of Critical Strike and Sniper Shot" sets how hard the Fortitude save against the stun of these two feats is. The difficulty is this number plus the attacker's level and ability modifier. The modifier is Strength for Critical Strike and Intelligence for Sniper Shot. The default, 0, matches the combat logs of the original games. The other choice, 10, matches the tabletop d20 rules.
- A companion's character page has a new AI button. It sets how the companion fights while no player controls them. The choices are Default Attack, Grenadier, Jedi Support, Ranged and Stationary. KOTOR 1 has no Stationary style, so a companion set to Stationary fights as Default Attack in KOTOR 1.
- In co-op, only the host can switch the combat mode. A switch during a conversation, a minigame, a Pazaak game or an area load waits until it ends.

## Importing saves from the original KOTOR and KOTOR 2

- The save editor can now turn a save of the original KOTOR or KOTOR 2 into a kjk save, so a player can go on in kjk from where they are. The original save is only read, and it never changes.
- Press "Import a KOTOR save…" at the top of the save editor's list of kjk saves. The window lists the KOTOR and KOTOR 2 saves that the editor finds on the computer, newest first, with each save's picture, name, game, area and time played. A save can also be chosen by its folder or as a .zip file.
- The editor finds the saves of the Steam, GOG and CD versions on Windows, of the Aspyr versions on macOS, and of the Steam and native versions on Linux and the Steam Deck. It also finds KOTOR 2 saves in Steam Cloud's folder.
- The Check button reads the whole save and shows a report in four groups. The groups list what comes over as it was, what comes over with a difference, what does not come over, and the mods. The report names companions, areas and items as the game does, for example "Endar Spire - Command Module". A line that starts with "!" is a warning.
- The import brings over the player's character and companions with their classes, levels, XP, skills, feats, Force powers, equipment and looks. It also brings over the party, the credits, the items, the journal, the story's progress, and the explored maps. For each area the party has visited, it brings over the opened doors, the defeated enemies, the emptied containers, the stock of each store and the objects that scripts made.
- Scripted events that were still waiting, effects that were still running, items on the floor, the Pazaak side deck, the swoop race records, the logs, and the game's date and time do not come over. The report lists each of these for the save. A timed event, such as a wave of reinforcements, may therefore not happen. To avoid this, save in a quiet place in the original game before the import.
- In kjk every companion has the same XP as the player's character. In the original game a companion has about 80% of it. An imported companion therefore has about 25% more XP, and may be able to level up soon after the import.
- Before the editor writes the new save, it rebuilds the game from it and checks it four ways. It checks that the game loads and plays. It checks that the game keeps everything that the report says came over. It checks that the party, credits, items, journal and global variables match the original save. It checks that the party stands where the original save left it. If a check fails, nothing is written, and the report can be copied for a bug report.
- The new save has the original save's name with "(from KOTOR)" or "(from KOTOR 2)" after it. The editor opens it after the import, and it loads in kjk like any other save.
- The import knows four common mods. They are TSLRCM, the M4-78 Enhancement Project, the KOTOR 1 Community Patch and KOTOR 1 Restoration. When the game that made the save had one of them and kjk's install does not, the report names the mod and says what is left out. When the party stands in an area that only a mod adds, such as M4-78, the import is refused until kjk's install has the mod.
- A KOTOR 2 save from a game without mods can be imported into kjk with TSLRCM. The report warns first, because TSLRCM's own readme says that such saves do not work with it.
- The import also runs from the command line, without a window. The command is `kjk-save-editor --import "<save folder or .zip>" [--saves <folder>] [--check] [--report <file>]`. With `--check`, it builds and checks the new save, prints the report and writes nothing.
- We checked the import with 528 saves that players have shared over the years, from both games, with and without mods. 519 of them import, and their checks pass. The other 9 stand in M4-78's areas, and the import refuses them because kjk's install did not have the M4-78 Enhancement Project.

## Camera (@Mohow123)

- The defaults are the camera overhaul's (#942) with Always Face Forward kept on as in v0.25.0: Camera Glide Steady, Camera Sway off, Camera Follow Tight, Always Face Forward on, and Interaction Stepping on. v0.25.0's camera options (Camera Glide On, Camera Sway on, Camera Follow Loose) remain selectable. Older settings files migrate once on the first start, dropping only values that still matched their old defaults (`camera.revision = 2`).
- The Camera options page now sets three separate cameras. The Default Camera is used while the character's weapons are put away. The Melee Camera is used while a lightsaber, a vibroblade, a stun baton or the fists are ready. The Guns Camera is used while a blaster is ready.
- Each camera has its own distance, height, shoulder and field of view sliders, and its own preset. The Melee Camera and the Guns Camera each have a "Use Default Camera Settings" button. By default, the Melee Camera uses the Default Camera's settings. The Guns Camera keeps its own Over the Shoulder settings, as before.
- Camera Glide has three choices. Steady is the default: when the character readies a weapon, the camera glides to that weapon's camera over 0.5 seconds, and when the character puts the weapon away, it glides back over the length of a single-bladed lightsaber's put-away animation. A swap between a melee weapon and a blaster glides straight from one camera to the other.
- On is v0.25.0's glide: when the character readies a weapon whose camera has its own settings, such as a blaster, the camera glides to that camera over 0.3 seconds, and when the character puts the weapon away, it glides back over 1.2 seconds.
- With Camera Glide Off, the camera jumps to the new view at once.
- The Default Camera page has a new button, Always Face Forward. It is on by default, and the character always turns to face where the camera looks, as in v0.25.0. With it off and the weapons put away, the character turns and runs the way the movement keys point from the camera's view, as in the original KOTOR. While the character stands still, the mouse or the right stick turns the camera around the character.
- A new option, Camera Sway, sets whether the camera sways after a turn. It is off by default, so the camera turns with the view at once and stops where the view stops. With Camera Sway on, the camera sways as in v0.25.0.
- Camera Follow sets how closely the camera trails the character. Loose trails slightly behind, Tight trails less, and Locked does not trail at all. Tight is the default. While Camera Sway is off, Camera Follow only sets how the camera trails the character's movement, not its turns.
- With Camera Glide on Steady, a grenade readied while a weapon is drawn keeps the camera on that weapon's camera through the throw. A grenade readied with the weapons put away takes the Melee Camera.
- With Camera Glide on Steady, using a medpac, a stim or an energy shield does not move the camera. Picking a lock or setting, disarming or recovering a mine with a weapon drawn keeps that weapon's camera. With Camera Glide On, picking a lock moves the camera back to the default camera, as in v0.25.0.
- In a conversation, a party member now puts away a weapon that is still out from a fight in the last 8 seconds. The conversation's camera then shows the character in the talking pose instead of with a blaster raised.
- With Camera Sway off (the default), or while the camera is locked on, the camera no longer jumps toward the character and back for a single frame next to a wall or a table. With Camera Sway on, the camera moves back out at once, as in v0.25.0.

## Lock-on (@Mohow123)

- A new Lock-On key locks the camera onto the enemy nearest the middle of the screen. It is on the middle mouse button and on the right stick's click. Pressing it again lets go.
- While the camera is locked on, it follows the enemy, and the mouse and the right stick do not turn the view. The camera stays behind the character's back. It turns toward the enemy by half the angle between the character's back and the enemy, and never by more than 15 degrees.
- The locked camera stands further back and lower. It pulls back only as far as it must to keep the enemy on the screen, and at most to 1.6 times its usual distance.
- While the camera is locked on, the character always faces the enemy squarely.
- Swap to previous interaction and Swap to next interaction move the lock to the enemy on the left or on the right. A flick of the right stick moves it to the enemy in that direction on the screen. The mouse wheel does not move the lock.
- A creature that is 2.6 meters tall or taller has four lock points, at its head, its torso and each leg.
- When the locked enemy dies, the lock moves to the nearest other enemy. The lock lets go when the enemy is more than 30 meters away, out of sight for 1.5 seconds, or in a conversation or a movie.
- A character with a blaster in hand cannot lock on.

## Reticles and targets (@Mohow123)

- The Camera page has a new Reticle Settings page. It sets which crosshair shows in each situation. The situations are weapons put away, a melee weapon ready, a blaster fired from the hip, a blaster aimed down its sights, a Force power in use, and a grenade ready.
- By default, no crosshair shows while the weapons are put away or while a melee weapon is ready. v0.25.0 always showed the crosshair. Turning on "Reticle when weapons are away" brings it back.
- With First Person Reticle on, the crosshair always shows in the first-person view, whatever the character has in hand. It is on by default.
- The game can mark the current target in three styles. Vanilla is the original game's reticle. Glow Outline draws a thin glow around the target's outline. Dot draws a dot on the target.
- Doors, containers, corpses and characters to talk to have one style. Enemies have a second style, and the enemy the camera is locked onto has a third. The first two styles are Vanilla by default, and the lock-on style is Dot by default.
- Enemies are not marked by default, unless the camera is locked onto them. The option "Reticle on enemies" turns their mark on.
- A marked target that is off the screen has a small arrow at the side of the screen that points to it.
- Swap to previous interaction and Swap to next interaction are on the comma and the period, and on the D-pad's left and right on a controller. These keys first step through the target's own actions, then on to the next object within 10 meters that the character can use, in any direction. While an enemy is within reach, they step only between enemies.
- The mouse wheel steps through the target's own actions, as in v0.25.0. It never moves to another object or to another enemy.
- Interaction Stepping, on the Reticle Settings page, is on by default. Turning it off makes these keys only step through the target's own actions, as in v0.25.0.
- With Interaction Stepping on, the camera turns quickly onto an object off the screen that these keys step to, while the player stands still. The camera never turns onto an enemy this way.

## Health screen effects (@Mohow123)

- The last button of the Camera page opens a new Health Screen Effects page with three effects. Each one is on by default. None of them covers the middle of the screen, and Photo Mode leaves them all out.
- Low Health Vignette draws a red vignette from the edges of the screen while the player's health is at a quarter or less.
- Medpac and Stim Effect draws a short cyan surge from the edges of the screen when a medpac heals the player or the player's stim takes effect. It lasts half a second, and damage breaks it off.
- Force Vignette draws a calm blue glow with small sparkles when a Force Heal heals the player. The heal can come from the player or from a companion. The same glow without sparkles shows when the player casts a Force power on themselves, such as Force Speed or Force Aura.
- A medpac, a stim or an antidote now takes effect 0.64 seconds into its use, at the moment the injector touches the thigh. Before, it took effect at the end of the animation. The injection's sound and the screen effect play at that moment.

## Steam Deck

- On a Steam Deck in Game Mode, the controller works again. In v0.25.0, the game saw no controller there when Steam started it.

## Controllers (@Mohow123)

- Aim assist is new. It helps a player who aims with the right stick, and it never helps a player who aims with the mouse. It slows the view near an enemy and follows an enemy that moves. Both effects are stronger the nearer the reticle is to the enemy.
- By default, aim assist helps with a blaster from the hip and down its sights, with a held Force power such as Force Lightning or Drain Life, and with a melee weapon drawn for a fight. The "Aim assist applies to" option can limit it to any mix of these three.
- The Aim Assist Tuning page offers five presets. They are Default, COD, High, Low and Just Sensitivity. Its Hip Fire page and its Aim Down Sights page set each value by hand.
- Down the sights, aim assist can also draw the view onto an enemy as the sights come up. This snap is off in the Default preset. The COD preset uses a firm snap, and it does nothing from the hip.
- Look Speed is retuned. At the middle of the slider, the camera turns 177 degrees a second with the stick at its edge. Holding the stick at its edge for 0.45 seconds adds 20% more speed.
- A new option, ADS Look Speed, sets how fast the camera turns while a blaster is aimed down its sights. It goes from 0% to 150%, and the default is 100%. At 100%, the view moves across the screen at the same rate down the sights as from the hip.
- A new option, Look Curve, sets how the stick's push becomes the camera's speed. The choices are Non-linear, Linear and Exponential. Non-linear is the default. It turns the view slowly for a small push and faster toward the stick's edge.
- Stick Dead Zone is now set from 0% to 100% in steps of 1%. The default is 13%. Before, it had three settings, Small, Medium and Large.
- A new option, Toggle crouch, makes the controller's Crouch button switch crouching on and off. It is off by default. With it off, the character crouches only while the button is held down.
- With Vibration on, the controller now shakes in its own way for each action. The actions are hits taken, perfect blocks, melee blows that meet an enemy, blows the player blocks, deflected blaster bolts, blaster shots, Force powers, a thrown lightsaber, injections, using a door or a container, and the player's energy shield. Before, the controller shook at one strength when the player was hit or hit something.
- The controller shakes only for the character the player controls. Shakes that overlap do not build up.
- Controller Settings now has its own button on the Gameplay page, between Mouse Settings and Key Mapping. The mouse's Invert camera option moved to the Mouse Settings page, where it is now called Invert look.

## Key bindings (@Mohow123)

- Swap camera shoulder moved from the middle mouse button to Caps Lock. The middle mouse button is now Lock-On.
- On a controller, Look around (hold) moved from the right stick's click to LB with the D-pad's left. On the keyboard, it stays on the left Alt key.
- On a controller, Saber style now uses the same pair, LB with the D-pad's left. When the player holds the pair down, it works as Look around (hold). When the player taps the pair, the saber style changes. On the keyboard, Saber style stays on L.
- On a controller, Kick is on LB with the D-pad's right.
- Crouch is split in two on the keyboard. Crouch (hold), on the left Ctrl key, crouches while the key is held down. Crouch (toggle), on C, crouches until the player presses it again. A jump, a press of Crouch (hold), a menu screen or a conversation also stands the character up.
- When the player presses Crouch (toggle) while running, the character rolls once, as with a tap of Crouch (hold).
- The game no longer has play keys that cannot be changed. Before, the left Ctrl key always crouched and the right Shift key always walked, whatever the bindings said.
- In the key capture, Backspace or Delete unbinds the action.
- "Draw or holster weapon" is now called "Low ready or holster weapon". "Saber style" is now called "Saber style or pistol grip". A new key, "Free look (hold)", has no binding until the player sets one. (@Talilard1)
- Settings from v0.25.0 switch to the new default keys and buttons. A key or a button that the player chose stays as it was.

## First-person view and guns (@Talilard1)

- In the first-person view, the character's own arms now raise and animate guns, grenades, single blades and the hand used for Force powers.
- A gun is shown in one of four poses. They are ready, ready at a run, at ease, and at ease at a run.
- When the player holds Aim, the character raises a rifle, a repeating blaster or a pistol to the eye, and the player looks along its sights. The Heavy Repeating Blaster is never raised to the eye. It is pulled in toward the middle of the screen instead.
- A new Combat option, "Aim down the sights", turns the raise to the eye off. It is on by default. With it off, Aim pulls the gun a little closer to the middle of the screen.
- A shot fired with the gun raised to the eye now leaves along the line through the middle of the screen, so the bolt flies along the sights.
- Each shot makes the gun kick back. The kick depends on the gun's class and on the kind of shot. The classes are pistols, rifles and heavy repeaters. The kinds of shot are a plain shot, Power Blast, Rapid Shot and Sniper Shot. The gun also sways a little with each step.
- The "Saber style or pistol grip" key switches a single pistol between a two-handed and a one-handed grip while the pistol is out. The game remembers the grip. Two hands is the default.
- A pair of pistols is shown one in each hand. When the player aims, the two guns rise to just under the eyes, one on each side of the crosshair.
- A stun baton or a plasma torch stands upright at the lower right of the screen.
- A grenade must now be primed before it is thrown. Holding Attack primes it in half a second, and the grenade then glows yellow. If the player lets go of Attack before then, nothing is thrown, and the grenade stays in the hand. The charge of the throw counts from the moment the grenade is primed.
- A single blade in a stance, a block or a parry is brought into view at the bottom of the screen. While the player keeps blocking, the blade stays in one steady pose.
- A hand held out for a Force power lets go of the lightsaber's hilt, so the hand shows.
- The character's own armour, robe, shoulders and hood near the eye are no longer drawn in the first-person view. The weapons and the shadow stay whole, and other players still see the whole body.
- In the first-person view, Look around (hold) turns the head alone. The new key "Free look (hold)" does the same.
- On a slope, the first-person eye stays within 2 centimeters of its height on level ground.
- The "Low ready or holster weapon" key now works by a tap or by a hold. A tap lowers the weapon to the low ready, and a second tap raises it again. Holding the key for 0.4 seconds puts the weapon away. With the weapon put away, a press draws it in the low ready.
- In the low ready, a gun points low in front of the body. A lightsaber stays in the hand with its blade off. Aiming, an attack, a block or a feat attack ends the low ready.
- A new Combat option, "Automatic low ready", lowers the player's gun by itself out of a fight. The wait can be 4, 6, 8 or 10 seconds, or the option can be Off. The default is 4 seconds. It never lowers a lightsaber or any other melee weapon.
- In third person, a character out of a fight keeps a gun at the low ready. In a fight, the character keeps Jedi Academy's ready pose, with the other hand on the gun.
- In third person, a pair of pistols points straight ahead, one in front of each shoulder, so the arms never cross. A rifle's trigger elbow points down.
- While aiming, every blaster carbine now sits at the cheek like the blaster rifle. Before, a character who aimed a carbine lifted it above the head. The ion rifle and the sonic rifle now sit 2 to 3.5 centimeters lower. (@Superd22)
- With one gun in hand, the torso returns to the ready stance after a raise. Before, it stayed in the raise animation.
- A character with a gun out no longer plays Jedi Academy's standing idles. Those idles lowered the gun, so it looked as if it was put away and drawn again every few seconds.
- A body no longer flickers to the first frame of its next animation for one frame.

## Lightsaber dismemberment

- Lightsabers now cut through a body along the path of the blade. This works on humanoids, robed characters, droids, beasts and turrets in both games. Before, a cut could only take a limb off at a joint.
- A lightsaber's cut glows like molten slag, white-gold and orange at first. Molten streaks run a few centimetres over the edge of the cut, and a thin ring of charred black surrounds it. The glow stays bright for about 3 seconds. It then cools through glowing embers to charred black over 18 seconds.
- A fresh stump lights the area around it with a warm orange light for 12 seconds. At most four stumps light their surroundings at the same time.
- Vibroblades and swords cut cleanly, with raw red flesh or bare steel and a sound of their own. Their cuts do not glow.
- A vibroblade can only cut off an arm, a leg or the head, never the torso. A vibroblade kill cuts in 25% of cases under Full and in 16% under Classic. Some hits add 15% to that chance, such as a hit that kills several enemies at once.
- Both parts of a cut body fall as separate ragdolls. Severed hands and dropped weapons rest on the floor.
- A lightsaber swing that is sure to kill an unshielded enemy now kills as the blade crosses the enemy's middle. Before, the kill came as the blade left the body.
- A cut starts with a white-hot flash and a short horizontal streak of light. It throws four kinds of sparks in the direction of the swing. Some sparks bounce on the floor and stay there as small glowing embers. A droid's stump sparks now and then.
- In co-op, every player sees the same cut.
- The Combat options page has three new rows. Lightsaber dismemberment can be Off, Classic or Full, and Full is the default. Under Classic, a lightsaber cuts on heavy kills and on about one in three ordinary kills. Under Full, it cuts on every fast slashing kill.
- Dismemberment hit-stop freezes the game for a moment on heavy cuts, beheadings, kills of several enemies at once, and the last kill of a fight. It works only when the game is played alone. It is on by default.
- Combat camera shake adds brief camera shakes on perfect blocks and lightsaber cuts. It is on by default.

## Lightsaber combat

- Under the Jedi Academy rules, two blades that meet in the air now always clash. KOTOR's chance to miss no longer decides whether they clash.
- Under the Jedi Academy rules, passive blocks cover a narrower arc. At Defense levels 1, 2 and 3, a character now blocks within 36.9, 60.0 and 78.5 degrees to each side. Before, the arcs were 49.5, 69.5 and 87.1 degrees.
- Under the Jedi Academy rules, the strong style can now break a weaker passive block on the first hit.
- Under both rules, the strong style deals 20% more damage.
- Under the Advanced rules, blocking a swing of the strong style drains 1.5 times the normal Stamina.
- Under the Advanced rules, a swing of the strong style can crush a block that is not a perfect block. The chance grows with the attacker's chance to hit, up to 45%. Against a tired blocker, the chance is 20% higher. A crushed block lets the blow through, staggers the defender and drains 10 Stamina. A perfect block is never crushed.
- Under the Advanced rules, an enemy no longer blocks a body cut in the middle of its own swing. Two blades that meet still clash.
- Under the Advanced rules, an enemy no longer blocks blows from behind or from the flank by luck. An enemy now blocks only within about 63 degrees to each side of its front. Players keep their arc of about 72.5 degrees.
- Under both rules, an angled swing from the side can now wrap around an enemy's guard. A swing from straight in front can still be blocked. An attacker who stands behind the defender is never blocked.
- Under both rules, enemies turn more slowly while they swing and while they recover. They turn 150 degrees a second while they swing and 120 degrees a second while they recover. They still turn 330 degrees a second while they are ready or hunting.
- Under the Advanced rules, an enemy who just parried a swing from one side needs more time to guard against a swing from the other side. Within 900 milliseconds of the parry, the extra time is 150 milliseconds for ordinary enemies, 100 for skilled enemies and 50 for bosses.
- A lightsaber blade now starts at the mouth of the hilt's emitter. Before, the glow wrapped around the metal end of KOTOR's hilts and outlined them. The white core no longer narrows where it leaves the emitter, on KOTOR and Jedi Academy hilts alike.
- With 2x or 4x anti-aliasing, the blade's glow no longer spreads over the edge of the hilt.
- A bare-handed finisher or a kick charge thrown while standing now faces the way the character faces. Before, it snapped to one fixed direction. The character's head now looks forward into the strike instead of twisting over the shoulder.

## Combat and Force powers

- Aimed and channelled Force powers cast from the power wheel now work reliably. A power now aims at the enemy under the crosshair. The grip powers, such as Force Choke and Force Kill, keep their grip for the whole channel. Force Lightning and the drain powers run through their first burst. Before, these powers ended after one step of the game.
- While the power wheel is open, a lock-on keeps following its enemy.
- In KOTOR 2, Burst of Speed, Knight Speed and Master Speed now last 10, 15 and 20 seconds on both the caster and the Force Chain partner. Before, the partner kept the speed for 36 seconds.
- In KOTOR 2, a character with Force Camouflage, Improved Force Camouflage or Master Force Camouflage can enter Stealth Mode without a stealth belt, even with no ranks in Stealth. Stealth then shows on the power wheel. Improved Force Camouflage adds 4 to Stealth, and Master Force Camouflage adds 8.
- In KOTOR 2, a new player character now starts with the War Veteran feat and its 25 extra Vitality. Adding or removing War Veteran in the save editor raises or lowers the character's maximum Vitality by 25.
- An enemy or a neutral creature now uses a medpac, or another power or item that acts only on itself, even when it has no fight target. Before, a creature whose first choice was a medpac never healed and never attacked. Companions do not change.
- A character who steps aside from a wall no longer turns back along the wall at the next corner of their path.
- In KOTOR 2, the power wheel's mine entry now counts KOTOR 2's own mine kits, such as the Sonic mines and the Strong and Devastating mines. Before, it showed "Minor Flash Mine" with a count of 0, and pressing it laid nothing. (@Superd22)
- The mine button now lays the deadliest kit that the character can set. A character can set a kit when a roll of 20, plus their Demolitions total, plus 2 for 5 or more ranks in Demolitions, reaches the kit's difficulty. If the character can set none of their kits, the button tries the deadliest one, as before. (@Superd22)
- The party now sees a mine whose faction is the party's own or friendly to the party, as in the original games. (@Superd22)
- A character with Demolitions is offered Disarm only on a mine that is hostile to the party. Recover is still offered on every mine the party sees. (@Superd22)
- A shield bubble on the player's character, such as the one of Breath Control in KOTOR 2 or of an energy shield, no longer covers the whole screen when the camera is close. The camera can now go inside the bubble. Over the last 0.5 meters before the camera reaches it, the outside of the bubble fades out and its inside fades in. Inside, the far wall of the bubble tints the room behind the character blue, but never the character. (@Superd22)

## Conversations and cutscenes

**Both games**

- Voice lines now pause while a menu pauses the game, and they go on when the menu closes. This covers the tutorial lines in KOTOR 2's prologue and the short lines that characters say during play. (@Talilard1)
- When a character starts one of these short lines, any other such line stops, so only the newest line plays. Starting a conversation stops all of them. (@Talilard1)
- Skipping a line in a conversation now stops its voice at once. A line that cannot be skipped yet, such as one in a cutscene that waits for its camera, keeps its voice and plays out. (@Talilard1)
- Characters with 17 different body models play their talking animations in conversations again. They include Atton, Kreia, Bao-Dur, the Disciple, the Handmaiden, Mira, Darth Sion, Carth, Zaalbar and male Twi'leks. Before, they stood in their idle pose while they talked.
- In conversations, the animation of using a computer now plays once, and the choke animation now loops.
- When two characters other than the player start a conversation by script, a line that names no listener is now said to the other character of the two. Before, such a line was said to the player, and the camera filmed the player.

**KOTOR**

- On Korriban, the golden sun of the last Star Map no longer stays lit after the map closes. (@Superd22)
- An object's looping animation now starts at its first frame when the object changes its look, or when an area loads. Before, it joined the loop at a random point. (@Superd22)

**KOTOR 2**

- In Nar Shaddaa's Refugee Sector, the scene where Mira asks a refugee about the player now films the refugee's first line over Mira's shoulder. Before, the camera filmed the line over the player's shoulder, and Mira and the refugee were small figures in the distance.
- On Nar Shaddaa, Lupo's first two lines to Bik are no longer said to the player. Lupo no longer turns to face the player on them.
- HK-50's scene on Peragus now starts at once when the player comes back from the mining tunnels. Before, it could start up to 10 seconds late.
- A script that starts a conversation now first cancels the character's queued walk, jump or wait, as the original game does. About 16 scripts of KOTOR 2 queue such an action just before a conversation. Examples are Visas on the Ravager, Kreia on Peragus and Sion on Korriban.
- During the defence of Khoonda on Dantooine, the militia's mines now show, and they are no longer shown in red. Laying a mine from a stack of mine kits now counts toward the quest, so the next conversation starts once a side has 10 mines. (@Superd22)
- After loading a save during play, the level-up screen now shows the prestige class chosen after the load. Before, it kept the class chosen before the load until the game was restarted. (@Superd22)

## Characters and animations

- In KOTOR 2, Akkere, the droid vendor outside Khoonda, stands with his arms down again. This was a bug in v0.25.0. A check of every body found 178 KOTOR 2 bodies and 46 KOTOR 1 bodies with the same fault. Most of them had small turns of fingers, thumbs or brows. The larger faults were in Akkere's and the one-handed Kreia's collarbones, the Sith apprentices' upper arms, a Wookiee cutscene model's upper arm and the Rakatan hologram's feet. (@Superd22)
- Talking heads with turned teeth, such as the hologram of the Peragus mine administrator, play all of their animations again, and their teeth stay in place. Character creation, the character sheet and the main menu figure keep the teeth in place too. (@Superd22)
- In KOTOR, the protocol droids that walk the streets of Taris's Upper City now move their arms and legs as they walk. In v0.25.0, their right arm twisted through the torso.

## Saves (@Talilard1)

- The save screens now show the saves of one character at a time, as KOTOR 2's load screen does. Switch Characters shows the next character's saves. A screen opens on the saves of the character being played. On the main menu, it opens on the character of the latest save.
- The saves of two characters with the same name are kept apart. Saves from before this build are grouped by the choices made in character creation. Saves that recorded no character at all are listed together as "Old Save Game".
- The character's name now shows above the save's picture.
- A right click on a save bookmarks it, and a right click on a bookmarked save takes the bookmark away. A bookmarked save shows a small bookmark at the left end of its row. A save written over a bookmarked save keeps the bookmark.
- A middle click on a save opens a Rename box with the save's name in it.
- A Ctrl+click on a save turns on select mode and picks that save. Ctrl+A picks every save that is not bookmarked. Delete then asks once and deletes all of the picked saves. Cancel or Escape leaves select mode.
- While a player hosts a co-op game, the host's save screen has bookmarks and renaming but no select mode.
- With a gamepad, A loads or saves, X bookmarks, Y turns on select mode, and View renames. Before, X loaded the save as A does. LB and RB switch between characters.
- While no gamepad is in use, the foot of the save screens shows the mouse and key controls as icons.
- A save now shows its details as KOTOR 2's saves do. The planet's name stands over the save's picture, and the area's name stands under it. Under the area stands the time played, for example "Time: 1H 43M". Each save's row shows the time and the day it was saved. Three boxes under the picture show the portraits of the party.
- A save now keeps a screenshot of the game, taken as the menu opens. The save screens show it in place of the area's loading picture. The screenshot is 480 pixels wide. A quick save waits for a screenshot of its own. Autosaves keep no screenshot.
- Saves from before this build show when they were saved in place of the time played. They show three empty portrait boxes and the area's loading picture.
- A new save and an autosave are now named after the planet alone, because the area shows under the picture.
- The main menu's screen for a game alone is now called Single Player.
- The save editor's Quests page now has a note above the quest list. It says that changing a journal entry only changes what the journal shows. The story, its cutscenes and its conversations depend on the flags under Flags (advanced). (@Superd22)

## Menus

- Each tab of the in-game menus now opens with a sensible control highlighted. For example, Equip opens on body armour, the Inventory and the Journal open on their lists, and Options opens on Save. (@Mohow123)
- The D-pad, the stick and the arrow keys no longer move onto the 8 tab icons at the top. LB and RB, and LT and RT, turn the pages, and the mouse can still click the icons. (@Mohow123)
- Switching tabs no longer lets a moment of the world's sound through. Sounds that the world makes while a menu is open play when the menu closes. (@Mohow123)
- The bumpers now play a click when they switch the menu's tabs. (@Talilard1)
- Menu sounds no longer go silent once a game is under way. They are heard alike in both ears, and a fight's sounds no longer cut a click short. (@Talilard1)
- On the character page, the player can turn the character by dragging over them with the mouse, with the right stick, or with the triggers. (@Mohow123)
- On the player's own character page, the Stance button now uses the whole row, so "Stance: KOTOR Jedi" shows in full. The Stance and AI tooltips now wrap and stay on the screen. (@Mohow123)
- In character creation, the name step now fills in a random name when it opens, as both games do. The stage's smoke now shows behind the character. (@Talilard1)
- On the party selection screen, a KOTOR 1 companion now stands on the character sheet's stage with the cloud of their alignment behind them, as a KOTOR 2 companion does. (@Talilard1)
- While a gamepad is in use, a keyboard appears under the Rename box, under the Save Game screen's name box and under character creation's name box. The D-pad moves between the keys, and A presses one. X deletes the last letter, and Y types a space. (@Talilard1)
- A list's scroll bar is now drawn as in KOTOR 2, in both games. KOTOR 1 draws it in its own colours. The bar is thin, has a frame between its two arrows, and stands outside the list's frame. (@Talilard1)
- Both arrows of a scroll bar show whenever the bar shows, and they pulse gently. Clicking an arrow scrolls one row or one line. Holding the mouse button on an arrow repeats the scroll after 0.35 seconds, every 0.12 seconds. (@Talilard1)
- A list of rows to pick, such as the save list, always shows its bar while it has rows. A menu's text, such as an item's description, always shows its bar too. A popup's message shows its bar only while its text does not fit. (@Talilard1)
- In KOTOR 2, item rows in the inventory, equip, store, container, upgrade and workbench lists are now shorter, closer to KOTOR 2's own. Each item's icon stands in KOTOR 2's item frame. KOTOR 1's item rows keep their height. (@Talilard1)
- On the equip page, the "None" row now shows KOTOR's slashed circle. Pointing at a slot, with the mouse or the gamepad's cursor, names the slot and lists only what that slot can equip. (@Talilard1)
- On the equip page with a gamepad, X on the slots switches weapons. In a slot's list, A now equips the item under the cursor. (@Talilard1)
- In the Journal, L2 and R2 step the sort through Time, Name and Planet. (@Talilard1)
- On KOTOR 2's workbench and lab station, a craftable item's skill line now shows both the character's rank and the rank the item needs, such as "Repair: 5 / 12". The item's description now starts with KOTOR 2's own line "Skill Required to Create", with the skill and the rank.
- A weapon's description now lists the requirements of every upgrade fitted to it. The upgrade bench shows the same list before Assemble is pressed. (@Superd22)
- When an upgrade's feat stops a character from equipping an item, the red refusal line now names the missing feat, such as "Feat Required: Weapon Focus: Melee Weapons". (@Superd22)

## Co-op

- A host's lobby now shows a join code of six letters and digits, such as K4P-9TX. Another player can type the code on the Join screen instead of an IP address.
- With a join code, the two computers connect directly. The host does not need to forward a port, and no server sits between them.
- A guest with mods that only change the game's look or sound, such as retextures, sound mods and interface mods, can now join a host who does not have those mods. Both players still need the same mods that change the game's content or rules, in the same order.
- In a duel or another game where players fight each other, the host refuses a guest who has such look-only mods by default.

## Graphics and performance

- On a Mac, every frame in every area takes less time to draw, because the processor no longer waits for the graphics card's command buffers. On a MacBook Pro with an M4 Max, a frame in the Taris cantina took 3.43 milliseconds instead of 3.72 seen from above, and 3.32 instead of 3.53 seen from the floor. (@Superd22)
- On a Mac whose graphics card supports ray queries, kjk now offers ray tracing. Shadows can be set to Ultra, with ray-traced shadows, direct light, reflections and global illumination. The Ultra preset turns them on on such a Mac. Their speed on a Mac has not been measured yet. (@Superd22)
- On a PC with an RTX 4080 and Vulkan, frames in the Taris cantina and on Nar Shaddaa's Refugee Landing Pad took 0.32 to 0.59 milliseconds less than before these changes. (@Superd22)
- An object is no longer drawn when every room it stands in is hidden. In one Peragus area, the game now skips about 85% of the objects it used to draw.
- Under Enhanced lighting, grass is now cut into squares of 16 meters. Each square is drawn only while the camera is within the grass distance of it. Distant grass keeps its thickness.
- At High effects with Enhanced lighting and TAA, a cloud of particles that covers more than 35% of the view is now drawn at half size.
- The game no longer closes with an error at Low effects with TAA.
- A glowing mesh in a room now lights the room from all of its pieces, up to 2,048 pieces and 2,048 lamps for each mesh. Before, only its 48 largest pieces and its 96 largest lamps cast light. For example, the 20 lamp posts on Nar Shaddaa's Refugee Landing Pad now light the pad. (@Superd22)
- Dxun's glowing plants, Dantooine's falling leaves and one plain Taris wall still glow, but they no longer light the area. Dxun's jungle therefore looks darker away from its real lamps. (@Superd22)
- The first load of an area now takes longer to build the area's list of lights, up to twice as long on a Mac. The game stores the list, so later loads of the same area are not slower. (@Superd22)
- Under Enhanced Lightmaps, a room's mesh that has no lightmap of its own now takes the baked light of the floor or the wall it lies on. (@Superd22)
- Screen-space reflections now follow the normal map or the bump map of a surface. Before, every surface reflected as if it were flat glass. (with @Superd22)
- Under TAA or DLSS, a rough surface now shows a blurred reflection. Before, a glossy surface reflected like a perfect mirror. (with @Superd22)
- Reflections at the High setting now take less work to draw. (with @Superd22)
- With ray-traced direct light and ray-traced global illumination on, rooms are now about as bright as under Enhanced Lightmaps. Before, the direct light was three to eight times dimmer in places such as Telos Citadel Station.
- Glowing billboards now light the floor under them in their own colour under ray-traced global illumination. The RT GI Strength slider now changes the picture between 25% and 75%.
- The film grain on lit walls in the Harbinger's corridors under ray-traced direct light is gone.
- In the Taris cantina, the room lights no longer flash and strobe on the walls and the floor. This was a bug in v0.25.0. The flickering corridor lights on the Harbinger still flicker.
- Curved stripes across floors with a low-resolution lightmap, such as in an apartment in Taris's Upper City, are gone.
- An area's lamp now lights a character, a prop, a door or an item with at most twice its own colour. Before, one very bright lamp on Nar Shaddaa's docks left hard white and almost black patches on Atton's and Mira's faces. The lighting of the rooms themselves does not change. (@Superd22)

## Mod compatibility

**Edge of Darkness (KOTOR 2)**

- Darth Tyrus and Titus now talk on the Ebon Hawk.
- In KOTOR 2, a script that asks for the current module's name now gets the name of the module's file, as in the original KOTOR 2. This fixes the conversations above. In KOTOR 2's own modules, the two names are usually the same.
- The workbench now offers all of the mod's DupliSaber hilts.
- A hilt can now turn a lightsaber into another kind, as in the original games. If the new lightsaber cannot stay in its hand, it goes to the inventory, for example a double-bladed lightsaber in the off hand. If the off-hand weapon no longer pairs with the new lightsaber in the main hand, the off-hand weapon goes to the inventory.

**Other mods**

- In KOTOR 2, a conversation reply whose condition script is missing or returns nothing now counts as false, and the reply's Not flag then applies, as in the original game. With a mod whose dark side check returns nothing, Kreia's final conversation no longer ends right after her death line.
- In KOTOR, a body mod for Juhani that has no camera point no longer makes the conversation camera aim above her face. For such a body, the camera now aims 0.1 meters above the top of the body model.
- In KOTOR 2's Peragus dormitories, the emergency blast door no longer looks see-through with a texture mod that adds an alpha channel to the door's texture. Surfaces with an environment map or a bump map now always stay solid.

## Modding

- Classic KOTOR combat is now part of the game and no longer a mod. A third-party code mod with a priority above 0 now runs its hooks before Classic KOTOR combat runs.
- A mod can now replace the HUD or the conversation screen with its own layout. A mod's own interface can show values that the game sends to it, and react to the player's presses.
- A mod can include code that runs only on the player's own computer and only changes the view. Such a mod can move the camera, draw markers in the world and lock onto targets.
- A mod's lightsaber style can require a feat before a character can use it.
- A mod can allow a lightsaber in one hand and a blaster in the other. The character then aims and fires the blaster while the lightsaber is in use.
- A mod can change how a character moves, and every player in co-op sees the same movement.
- New sample mods show these parts. They add a dialogue wheel, a HUD for Force Bleed, Desann's and Tavion's lightsaber styles, a target lock-on, a lightsaber and blaster stance, and a Mandalorian jetpack.
- A mod can be packed into one archive file with the .kjkmod extension. The game reads the archive without unpacking it. The commands `kjk mod keygen`, `kjk mod pack`, `kjk mod sign`, `kjk mod verify` and `kjk mod test` make keys, pack and sign archives, and check them.
- A mod can include small scripts in the Rhai language that react to the game's events. The sample mod Bounty Board shows how.
- Mods can send events to each other and call each other's services.
- Each mod can keep its own data in the world, and the game saves that data with the game. When the player removes a mod, the game makes a backup of the save before it takes that mod's data out.
- A mod with code can add its own controller bindings.
- A texture pack can now add a glow map, a height map and a paint coat to a texture. It could already add a normal map and a roughness and metalness map. The new maps are drawn under Enhanced lighting only. A texture with none of these maps is drawn exactly as before. (with @Superd22)
- A mod can include a look file for an area. A look file is a settings file for that one area. It can tune the texture maps of the area. It can also set the area's own distance fog, low ground fog, rain, puddles, wet surfaces, steam, far traffic in the sky and beams of lamp light. An area without a look file is drawn as before. (@Superd22)
- In an area whose look file has a fog grid, the Volumetrics option offers a new choice, Ultra (RT), on a graphics card that traces rays. Walls, ships and characters then cut the light of every lamp in the fog. (@Superd22)
- A look file can tune the area's exposure, bloom, volumetrics, reflections, ambient occlusion and ray-traced global illumination. These values apply only while the area is drawn. The player's own saved settings never change. (@Superd22)
- A mod or a profile that changes the walking rules now also changes how a creature with bare hands or a stun baton walks to a distant target.

Thanks to @Mohow123, @Superd22 and @Talilard1 for their work on this release.
