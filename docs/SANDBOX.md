# Sandbox sessions

Select **KOTOR 1** or **KOTOR 2** on the main menu, then choose **Solo** and open **Sandbox**.
Both modes offer the same pool of installed maps. Your mode determines the
character creator, class progression, combat rules, and item catalog.
KJK's creator sets the appearance, starting class and build. The player arrives
at level 1 with the selected game's available items in inventory and enough XP to
reach the level cap for the selected game. The Star Forge Viewing Platform is a
normal Sandbox destination. Use the console command `sandbox` or the launch
argument `--stage sandbox` to start there without the picker.

In KotOR 1, use the nearby terminal to select Guardian, Sentinel, Consular or None. In KotOR II, choose one of the prestige classes for your starting Jedi class, or None. Use the terminal to adjust
alignment by one or ten points, undo one level, or return to level 1. The alignment rows show the current score and their help shows the
dark and light limits. To change or clear the Jedi class after taking Jedi levels, first undo those
levels. Level undo restores the recorded build and unspent skill
points. XP, inventory and current alignment are kept. The nearby workbench
opens KJK's equipment upgrade screen.

## Session boundary

A Sandbox starts a fresh world. Its module keeps scenery and navigation,
but excludes campaign creatures, triggers and encounters. Remaining objects
have no campaign scripts, conversations or travel links; module and area
scripts are absent. Doors are unlocked and keep their original opening state on arrival.

Choose **Change Map** at the Sandbox computer, select a map and module, and
confirm. You arrive at that destination's Sandbox entry with your current
character, level, alignment, equipment and inventory. The destination has its
own terminal and workbench. You can move between maps from either game
while keeping your current rules and character. Maps keep their native
scenery and minimap. Return to the main menu to switch gameplay modes.


The active session owns its save scope. Background save requests keep the
scope they started with, and returning to the menu restores the Story listing.

## Save boundary

Story retains its existing save root: `KJK_SAVES`, or `saves` under `KJK_HOME`
(the normal platform folder when those overrides are absent). Sandbox uses `sandbox/k1` for KotOR 1 and `sandbox/tsl` for KotOR II beneath that root. The central game save-folder service routes
listing, loading, deletion, named/quick/auto saves and last-played notes through
that scope. Identical slot names in the two scopes refer to different files.
The save includes level history for new Sandbox characters. Earlier saves open without that history.

After choosing a destination, **Pick a Character** lists same-game characters
from manual KJK Story and Sandbox saves, with a portrait beside each name.
Select a save and choose **Use Character** to
copy its player into that destination with fresh Sandbox gear and XP. Inventory
is not imported from the selected save. The source
save stays intact. Sandbox level-undo history carries over if the source has it.
Select a Sandbox save and choose **Delete** to remove it after confirmation.
Story saves can be deleted from the regular save menu.
To resume a complete Sandbox save, use the in-game **Load** screen.

## Destinations and verification

The destination screen groups installed walking modules from both games by map and previews the
selected area's minimap. Both lists show six rows in the standard layout and scroll for the remaining entries. Taris Arena uses the cantina's arena arrival, and the
Dune Sea starts at the Anchorhead gate. The catalog excludes minigames and the
Rakata Mind Prison. Optional modules appear when they are installed. Shared maps carry the game name in parentheses. Sandbox runs in single-player, with items granted
directly to inventory.

`cargo build --locked -p launcher` builds KJK. Run the GUI probes with
`cargo run --locked -p launcher --features probes -- gui probes`. Runtime checks use disposable
`KJK_HOME`, `KJK_SAVES` and `KJK_SETTINGS` paths. Game installs remain read-only.

Run `cargo test --locked -p approved_tests --test approved sandbox_` for the
terminal, picker, placement, save, flight and replay checks.

## Spawn NPCs

Press **F8** (**LB + RB** on a controller) in Sandbox to toggle the browser. The **Sandbox Spawn Menu** binding can be changed in Options. Choose an NPC from the alphabetical list, then choose a
combat variant and appearance using the arrows beside the preview. The picker
remembers your selections when you close and reopen it. The NPC roster
remembers its scroll position separately. Use the A-Z buttons to the left of the list to jump to
the first name under a letter. A group combines
native templates that share a name and weapon types. Matching
combat builds share one variant. Appearances come from the group's native
templates and are available across its variants. The spawned NPC keeps the
combat build and weapon loadout you selected. Set faction, AI, and targeting
before pressing Spawn. NPCs land at the crosshair's floor hit. A wall, an empty ray or an occupied spot blocks placement. On a slope the actor can settle vertically at the same horizontal point. The
AI and Target Player toggles also update NPCs already spawned. With AI on and
Target Player off, hostile and friendly NPCs can fight each other without
choosing the party as a target. Red previews are hostile and blue previews are friendly.
The world keeps running and movement bindings still work while the picker is
open. Toggle it closed to return to mouse look.


**Clear All NPCs**, under **Target Player**, opens a confirmation over the picker.
Choose **Yes** to remove every Sandbox-spawned NPC on the current map, or **No**
to return to the picker.

## God Mode

The **God Mode** and **Spawn Menu** buttons sit together beside the minimap.
Change **Sandbox God Mode** (default **F6**) or **Sandbox Spawn Menu**
(default **F8**) in Keymap. Both buttons show the current bindings.

## Tool Blaster

New Sandbox characters start with the Tool Blaster equipped. Select an NPC,
combat variant, look and spawn settings in the NPC picker. Choose
**Copy to Tool Blaster** to equip the Tool Blaster and save that setup to it.
Close the picker, aim, and fire. Each trigger press places one copy at the crosshair's
ground position. The Tool Blaster needs no proficiency and deals zero damage.
Copy again to change what it places.


## Noclip

Bind **Noclip** in the Keymap or enter `noclip` in the developer console to
toggle character flight.
Use the movement keys, Jump to rise, and Crouch to descend. Hold Shift to fly faster and Ctrl to fly at walk speed. Turning noclip off restores gravity and carries forward momentum. Noclip is available in Sandbox.

## Customize NPCs

Open the NPC picker and switch directly to **Customize NPCs**. The editor starts
with 100 HP, 0 FP, and an empty feat list.
Use the arrows to adjust HP and FP. Select a named feat and press **Add Feat**
to add it, or select a feat in **NPC Feats** and press **Remove Feat**. An empty
list restores the target's native feats. The **Feats** button switches the
editor to Force Powers. **Hostility** cycles through Keep Current, Friendly,
and Hostile.
Choose **Single/Two-Hands** for any weapon or **NPC Default**
to restore the target's native weapons. Switch to **Dual Wield** to choose a
compatible **Main Hand** and **Off Hand**. Selecting a lightsaber shows color arrows for that hand. Press **Copy to Tool Blaster**, then shoot a living NPC previously
spawned in Sandbox to apply the loadout in place. To switch back to spawning,
copy an NPC from the **NPCs** tab.

In **Customize NPCs**, press **Delete NPC** above **Copy to Tool Blaster**
to equip and arm the Tool Blaster in delete mode. Shoot a living NPC spawned
through the Sandbox tools to remove it. Copy a spawn or customization setup
to switch the Tool Blaster back to that action.
