# Force power and feat mods

kjk plays the game in your game folder, together with the mods of the
active profile. A mod that adds Force powers or feats works the same way it
works in the original game, as far as kjk carries out what the mod's scripts
ask for.

## Installing a mod

Open **Mods** in the kjk launcher and click **Add**. Choose the mod's `.zip`,
`.7z` or `.kjkmod` file, or its folder. The command `kjk mod add <file or
folder>` does the same. kjk cannot read a `.rar` file. Unpack such a file with
another program, and then add the unpacked folder.

kjk copies the mod into its library and adds it to the active profile. A mod
for TSLPatcher or HoloPatcher needs no other program. kjk follows the mod's
instructions by itself when it loads the profile, and it never changes the
game folder. When the makers of your mods name an order, put the mods into
that order in the list.

A mod that HoloPatcher or TSLPatcher already installed into the game folder
also works. kjk reads the game folder with the changes that the patcher made.

Do not copy the files of a power mod into the game folder by hand. Most power
mods have their scripts as source code. The patcher, or kjk in its place,
compiles those scripts with the row numbers of the mod's powers. Without that
step the mod's powers can be learned and shown, but casting them does nothing.

## What kjk reads from a mod

- The rows the mod added to the powers table and the feats table, with
  their names, descriptions, icons, costs, levels and prerequisites.
- The mod's scripts, as the patcher compiled them, and its talk table lines.
- The mod's icons, models, visual effects and sounds.
- Creature templates the mod changed, such as a companion who now knows a
  new power.
- Files the mod put in the Override folder and modules it put in the
  Modules folder. A module that a mod has as a `.mod` file is read in
  place of the game's own module files.
- Every conversation and script in the Override folder, in every module.
  A mod's script may start a conversation by a name it puts together as
  it runs. For example, Expanded Jedi Training starts its training
  conversation as "train" followed by "_form", "_spell" or "_feat".

A power or feat that a mod adds at a place in the table where the game
already has one keeps working. kjk finds the powers and feats its own rules
know by their names in the table, not by their place in it.

## New powers that act as the game's own

A mod made for kjk can add a power that kjk casts as one of the game's own
powers. For example, the sample mod Storm Bolt adds a power that kjk casts
as Force Lightning. Storm Bolt deals the same damage as Force Lightning,
but it uses 15 Force points instead of 20. Enemies who know Storm Bolt use
it as they use Force Lightning.

Such a mod lists its powers in a `powers` folder, as
`docs/modding-sdk/tier1-spec.md` describes. A mod cannot change how kjk
casts the game's own powers. When two mods make the same power act as
different game powers, the mod loaded last decides.

## New lightsaber styles

A mod made for kjk can add a lightsaber style. A mod's style is a variant
of one of the five styles the game has: the fast, medium, strong, dual and
staff styles. The mod sets three numbers for its style, each as a part of
the base style's number. The first is the damage of each blow. The second
is the time each swing takes. The third is the block points each block of
a blade blow spends. Blocks of blaster bolts and of beasts' attacks
spend the base style's block points. Each number may be from half to twice the base style's. For
example, the sample mod Form Zero adds a variant of the medium style that
deals 90% of its damage, takes 110% of its time for each swing, and spends
80% of its block points on each block.

The mod also names the characters who fight in its style: the player's
character, creatures by their template, or creatures by their tag. Such a
character fights in the style while it holds any melee blade in the base
style. That includes lightsabers, vibroblades, swords, and quarterstaffs.
A style that does not name the player's character never applies to it.

A mod's style needs the Advanced combat rules and Movie Duels, because the
style stands in a copy of one of Movie Duels' stance sets. Without Movie
Duels no character fights in a mod's style. A mod cannot give its style
moves or animations of its own. When two mods add a style with the same
name, the mod loaded last decides.

Such a mod lists its styles in a `styles` folder, as
`docs/modding-sdk/tier1-spec.md` describes.

## Scripts, text and numbers in a mod made for kjk

A mod made for kjk can have its scripts as source code. kjk compiles every
`.nss` file in the mod's folder and in its `override` folder when it loads
the mod, so the mod needs no compiled `.ncs` files. When a script does not
compile, kjk does not load the mod and names the file and the line.

A script can name a row that a mod adds to a table by the row's label. For
example, `ROW_POISON_SITH_BLEED` is the number of the row `SITH_BLEED` in
`poison.2da`. kjk writes in the number the row has after every mod's rows
are added, so a second mod that adds rows to the same table does not break
the script.

A mod can add its own text to the game. It lists the lines in a `text`
folder, and its table rows name them:

```toml
# text/strings.toml
[lines]
name = "Force Bleed"

# records/spells.rec.toml
record = "tsl:2da/spells/SITH_BLEED"
[fields]
name = "@sith-bleed.name"
```

A mod can also keep numbers of its own in its rule files, under its own
name:

```toml
# rules/balance.toml
[mods.sith-bleed]
saber_bonus = 10
```

The sample mod Sith Bleed in `samples/mods/sith-bleed` uses all three.
`docs/modding-sdk/tier1-spec.md` describes the rules.

## Code in a mod made for kjk

A mod made for kjk can bring code that runs inside the game's rules. The
code is a WebAssembly module, built from Rust or another language that
compiles to WebAssembly. It can change the damage of a hit, deal damage
over time from a lasting effect, add to what a Force power does, bid for
the power an enemy casts, and change the numbers of a lightsaber move.
`docs/WASM.md` describes what a module may do, and
`docs/modding-sdk/tier3-spec.md` describes how a mod declares it.

The mod names its module and the hook functions it offers in a `[wasm]`
section of its `mod.toml`:

```toml
[capabilities]
wasm = true

[wasm]
module = "sith_bleed.wasm"
rules = ["saber_bonus"]
rows = ["spells.SITH_BLEED"]

[wasm.hooks]
kjk_on_damage = 0
kjk_component_tick = 0
```

`rules` names numbers from the mod's rule files, and `rows` names rows of
the merged tables by their labels. kjk passes these numbers to the module
once, when it loads the module. `kjk mod build <folder>` builds the module
from the Rust crate in the mod's `wasm` folder. `kjk mod check <folder>`
checks that the module is valid and exports every hook function the
section lists.

The game runs the code the same way on every computer, so co-op peers and
replays agree. A module that misbehaves is stopped, and the game goes on
as if its hook had not run. Release builds of kjk run such mods. A build
made without the cargo feature `wasm-mods` refuses a profile with such a
mod and says so.

The sample mod Sith Bleed adds its lightsaber bonus with such a module.

## Mod keys and mod actions

A mod can declare keys in `[inputs.<id>]` in its `mod.toml`, together with
`capabilities.inputs = true`:

```toml
[capabilities]
inputs = true

[inputs.cast_bleed]
name = "Cast Force Bleed"
default_key = "KeyO"
kind = "cast"
power = "SITH_BLEED"
```

Each key has a player-facing `name`, an optional `default_key` (such as
`"KeyO"` or `"Shift+KeyB"`), and one of three kinds:

- `held`: allocates a bit in `Command::extra` (bits 16 to 63, up to 48 held
  inputs across all mods in a profile). The mod's lightsaber-move and
  action hooks read only their own mod's bits, shifted down to bit 0.
- `cast`: casts the power whose `spells.2da` label is named by `power`,
  using the same path as an action bar slot.
- `action`: sends `Action::Mod` with an integer `tag`. A WASM mod handles
  it in `kjk_on_action`.

An `action` key can say what happens when the player presses it while the
game is paused. A mod with `engine_api = "0.3"` sets `pause_policy` to one
of three values:

- `"buffer"` is the default. The host keeps the action and runs it when the
  game resumes.
- `"run_zero_dt"` runs the action at once, in a step in which no time
  passes. The game stays paused after that step.
- `"resume"` ends the pause and runs the action in the next step. Any
  player can end any pause.

Older mods write `during_pause = true` instead, which means the same as
`pause_policy = "run_zero_dt"`. A key cannot set both.

`default_gamepad` names a controller button (`"RT"`, `"LB+A"`, `"X:Hold"` for a
hold), or up to three with commas between them (`"RT, A"`). With
`default_gamepad_guns`, named alike, the key has those buttons too while a gun is
in hand, and whatever else is on them then gives way:

```toml
[inputs.fire]
name = "Fire cannons"
default_gamepad = "RT, A"
default_gamepad_guns = "LB+RB"
kind = "held"
```

In a combat mode this needs `guns = true` in `[controls]` (below).

An input on a hold begins once its button has been down for the player's Hold
Time. A `held` one then stays on until the button is let go. A tap of the button
does what the game, or another input of the mod, has on its click.
`[controls.gamepad]`, `[controls.gamepad_guns]` and the presets' take several
buttons the same way, and the presets' name the mod's own keys too.

Bindings are stored in `settings.json` as `modkey.<mod>.<input>` and appear
in the Controls screen under each mod's name.

### A set of controls of its own (`[controls]`)

A mod with `engine_api = "0.5"` can give its keys a page of their own on
the controller menu, for a mode with controls unlike walking and fighting,
such as flying a starship. It names the set and the game's own controls
the set does not use:

```toml
[controls]
set = "Starship"        # The set's name on the menu, 1 to 24 characters
leaves_out = "all"      # Or a list such as ["jump", "block"], or [] for none
```

The controller menu's Layout and Bindings tabs show one set of controls at
a time. A switch at the right end of their title bar picks it: Jedi
Academy's (which Advanced shares), Classic's, and each mod's own. It is a
dropdown, which the right stick's click opens too. It starts on the set of
the combat mode in force and changes only what the menu shows, never the
combat mode.

A set shows the mod's own keys and the game's own controls but those in
`leaves_out`, by their settings names (`jump`, `crouch`, `block`, `kick`,
`lock_on`, `alt_attack`, `wheel` and the rest, as `settings.json` stores them
under `pad.`). Leaving out the power wheel (`wheel`) leaves out what works only
in it. A name the game does not know leaves nothing out, and the log warns of it.
The game's own controls on a combat mode's page have bindings and presets
of that mode's own. On any other mod's page they are the ones in use, and
a change there is a change of those. A combat mode
(`[sim]`) with a `[controls]` section takes its set's name from it. A
`[controls]` section needs at least one `[inputs.<id>]` key, and a mod
below `"0.5"` that has one fails validation.

**Build on the game's controls, or start from scratch.** `leaves_out = []`
builds on all of them, and a list on all but those it names.
`leaves_out = "all"` starts from scratch: `kjk mod check` asks which, where
`leaves_out` is missing. What a combat mode leaves out does nothing in play
while the mode is on, on the controller, the keyboard and the mouse, and works
again as it turns off. From scratch that is everything, walking too, so that a
starship's buttons and sticks are its own, but for:

- any of the game's controls that the mode gives a button or a key itself
  (`[controls.gamepad]` and `[controls.keys]`, below): `map = "LB+Y"` has the map
  back;
- what a player cannot do without: the menu button, turning the camera, Switch
  combat mode, leaving a conversation, a co-op session's answers, whom a watcher
  follows, and the bug report, screenshot and console keys.

A mod that moves characters itself (`kjk_move_tick`) still gets the movement keys
and the left stick there (`forward` and `right`), to steer by. Without that hook
nobody walks.

A minigame, such as a swoop race or a turret, has all of the game's own controls
whatever the mode leaves out. The mode leaves them out again when the minigame
ends.

A combat mode says whether its buttons can do something else while a gun is
in hand:

```toml
[controls]
set = "Starship"
guns = false            # Or true
```

With `true`, the controller menu has its "Any weapon | Guns" switch for the
mode, and the game's own bindings for guns act in it (Aim on LT), but for those
the mode gives other buttons in `[controls.gamepad_guns]`, or `"none"`:

```toml
[controls.gamepad_guns]
aim = "LB+RB"          # With a gun in hand, whatever is there without one
saber_style = "none"
```

A preset may have a `gamepad_guns` table of its own beside `gamepad`. With `false`
every button does the same with any weapon, and nothing on the mode's page is
about guns; Aim then has no button until the mode gives it one. Without `guns`
the mode has the game's own bindings for guns, and `kjk mod check` asks which
you want. A mode with `leaves_out = "all"` has none, and need not say.

A combat mode can give the game's own controls other buttons and keys by
default, on its own page alone:

```toml
[controls.gamepad]
map = "LB+Y"            # A click; "LB+Y:Hold" is a hold
view = "none"           # No button

[controls.keys]
map = "KeyB"
```

Each is a control's settings name with a button or key as `default_gamepad`
and `default_key` name them. They are the mode's Default preset: what the
player binds goes over them, and Default puts them back. The mode must have
`switchable = true` in `[sim]`; any other mod that has either table fails
validation, as its own keys have `default_gamepad` and `default_key`. The log
warns of a name or a button the game does not know, and leaves it out. The
game does not look for clashes: a mode that puts Map on a button another
control has should move that control too, or leave it out.

A combat mode can call the game's own controls what they are in it, everywhere the
controller menu and Keyboard and Mouse name them:

```toml
[controls.names]
map = "Star chart"      # 1 to 32 characters; 20 or fewer is best
any_weapon = "Pilot"    # The two sides of the "Any weapon | Guns" switch,
guns = "Turret"         # 1 to 12 characters each, spaces too
```

`any_weapon` and `guns` rename the switch and every line about guns
("Turret: Aim"). What they stand for stays the same: the second acts while a gun
is in hand.

The mode's Default preset is named after its set ("Starship Default"). Say what
it is like with `about` in `[controls]`, as a preset's below; without it, the
menu says "The default controls for this mode.":

```toml
[controls]
set = "Starship"
about = "Fire with {rt}, and boost with {lt}."
```

A combat mode can have built-in controller presets besides Default, as Jedi
Academy has LT Block. The menu lists them under "Built-in":

```toml
[[controls.presets]]
name = "Left-handed"                    # 1 to 24 characters
about = "Attacks are on the left side." # 1 to 60 characters
gamepad = { fire = "LT", map = "LB+RT:Hold" }
```

A description always has one line, so that the drawing of the controller and
its words get the rest of the page. How much fits depends on the window's size,
so `about` may be a list of up to 4 wordings, the longest first: the menu shows
the first that fits. Where even the last does not, it is cut short ("..."). Each may have 120 characters, and the last
60. Name a button in braces, and it reads as the player's own controller has
it (`{rt}` is RT, or R2 on a PlayStation controller):

```toml
about = [
    "Attack with {lt} and {lb}, and brake with {rt}. For left-handed players.",
    "Attack with {lt} and {lb}.",
]
```

`gamepad` has what the preset binds otherwise than Default: the game's own
controls by their settings names and the mod's `[inputs.<id>]` by theirs. Where an
input has the ID of one of the game's controls, as `[inputs.jump]` has, `jump` is the
game's and `"inputs.jump"` is the mod's. An ID with a dot goes in quotes. The table
replaces nothing else, so a preset that puts one control on another's button
should move that one too.

### Presets for the game's own modes

A mod can add a controller preset to a mode it does not have itself, such as
Jedi Academy or Classic, so that players can use each other's controls. The
easy way is the **Share** button on a saved preset's page of the controller
menu (Options → Gameplay → Controller → Layout). It writes the preset as a
`.kjkmod` file in the `shared-controls` folder beside the settings and opens
that folder. Another player adds the file under **Mods** in the launcher
("Installing a mod", above). The preset is then in the menu's list under
"From mods", in the mode it was saved in.

A preset saved in the combat mode of a mod needs that mod. Share writes the
mod's ID into `[requires]`. When a player adds the preset without that mod, the
launcher says which mod is missing. The game leaves out the preset and loads the
player's other mods.

By hand it is a `mod.toml` with nothing but the presets, each with the `mode` it
is for:

```toml
[mod]
id = "zeds-controls"
name = "Zed's Controls"
version = "1.0.0"
game = "both"             # KOTOR and KOTOR 2: only a mod of presets alone may
engine_api = "0.5"

[[controls.presets]]
name = "Zed's Controls"
mode = "jedi_academy"     # Or "classic", or the ID of a mod's combat mode
about = "Jump on the left stick."
gamepad = { jump = "LS", stealth = "A" }
gamepad_guns = { swap_shoulder = "LB+RS" }
```

`jedi_academy` is Advanced's too, which has the same controls. `classic` takes
the names of Classic's own controls beside the game's (`queue_clear`,
`target_use`, `bar_use`). What the preset does not name is as in the mode's
Default. `modifier` is the button of the chord modifier; Share writes it
where the player moved it, with every chord on the new button.

A preset for the combat mode of a mod should also require that mod:

```toml
[requires]
mods = ["zed.duels"]      # The same ID as in `mode`
```

Adding the mod changes no one's buttons: the player picks the preset. A player
who uses it and then takes the mod out keeps the buttons, as Custom bindings. It
counts as graphics and sound only, so saves and co-op do not need it. `kjk mod
check` warns of a control, a button or a mode the game does not know, and of two
controls the preset puts on one button. It also warns when a preset is for the
combat mode of a mod that `[requires]` does not name.

The name may have 32 characters. `game = "both"` puts the mod in either game's
profile; it is refused in a mod with anything but such presets.

A mod with a set of controls of its own may have such presets too, beside its
own mode's, which have no `mode`.

### Lines on the Layout tab

Any mod with `[controls]` can add lines to the buttons on the Layout tab, for
what it does with one that no binding says:

```toml
[[controls.notes]]
on = "RT"               # A button, or "LB+RT" for it with the chord modifier
text = "Hold: Charge"   # 1 to 32 characters

[[controls.notes]]
on = "boost"            # Or a control: its line follows the button it is on
text = "Twice: Dash"
```

**The goal: text at 100% size in every resolution.** The Layout tab writes every
control's name around a drawing of the controller, all at one size, so one long
name can make every word on the page smaller. Keep each name to 20 characters or
fewer, and say what the control does without what the page already says: "Boost",
not "Activate the starship's boost". A small window has less room yet, so give a
name shorter wordings for it.

**Shorter names for smaller windows.** Any name can be a list of up to 4
wordings, each shorter than the one before:

```toml
[controls]
set = ["Starship", "Ship"]

[controls.names]
map = ["Star chart", "Chart"]
any_weapon = ["Pilot combat", "Pilot"]
guns = ["Turret mount", "Turret"]

[inputs.shield]
name = ["Raise shields", "Shields"]
```

This works for `set`, everything in `[controls.names]`, the `name` of a control,
a preset and a section, and the `text` of a note. A mod needs `[controls]` for
it. You do not say which window gets which: each place shows the longest wording
it has room for, and the Layout tab takes shorter ones before it makes its words
smaller than 100%. What has one wording is made smaller, or cut short ("..."),
where it has no room. The menu names the Default preset after the set in the same
way ("Starship Default", "Ship Default").

Look at the controller menu at 1280x720 and in your smallest window, such as
800x600. `kjk mod check` warns of a control whose shortest name is longer than 20
characters; the game still takes it.

Any mod with `[controls]` can list its controls in sections, on the Bindings
tab, in the Layout tab's picker and on Keyboard and Mouse's page:

```toml
[[controls.sections]]
name = "Flight"                    # The heading, 1 to 24 characters
controls = ["boost", "brake", "map"] # In the order listed

[[controls.sections]]
name = "Camera"                    # One of the game's own sections
controls = ["look_back"]
```

`controls` names the mod's `[inputs.<id>]` and the game's own controls, which
move there from their own section. A name the game has already (Movement,
Combat, Weapons, Power wheel, Action bar, Interaction, Party, Camera, Menus,
Game, Co-op) puts them at the top of that section. Any other name makes a new
section, before the game's. Inputs that no section names stay under the
mod's name. Classic KOTOR's sections are made the same way.

A control with `LB` in its `default_gamepad` is on the chord modifier, and
follows it when the player puts it on another button.

`on` may name one of the game's own controls or one of the mod's
`[inputs.<id>]`. `leaves_out` leaves a control out of Keyboard and Mouse's page
for the set too.

## Replacing combat (`[sim]`)

A mod with `engine_api = "0.3"` can take over parts of the simulation. It
sets `sim_replace = true` under `[capabilities]` and lists what it replaces
in a `[sim]` table:

```toml
[capabilities]
sim_replace = true

[sim]
replaces = ["combat.action", "decide.combat_ai"]
locomotion_mode = "ground_nav"
switchable = true
mode_title = "Tactical combat"
```

- `replaces` lists one or both of two parts of the game.
  `"combat.action"` turns off the game's own blaster fire, lightsaber
  swings, strikes, grapples and blaster bolts. `"decide.combat_ai"` stops
  the game's AI from picking targets and chasing them in combat. The rest
  of the AI, such as walking and talking, still runs.
- `locomotion_mode` is `"ja_default"` (the default) or `"ground_nav"`. In
  `"ground_nav"`, characters cannot jump, and the attack, block, kick, grab
  and feat buttons do nothing.
- `switchable` is `false` by default. A switchable mod starts turned off.
  The first player can turn it on and off during play, also while the game
  is paused. Turning it on or off keeps every character's health, Force
  points, items and place. When the mod replaces `"combat.action"`,
  turning it on or off also removes every blaster bolt in flight and stops
  every swing, grapple and lightsaber throw. That way the game's combat
  never finishes an attack that the mod's combat started, and the other
  way round.
- `mode_title` is an optional name for the mode.

Two mods cannot replace the same part at once. When two mods in a profile
replace the same part, the game pauses the mod that loads later, and every
mod that requires it. The game starts with the other mods. The game pauses
neither mod when both are switchable. Turning one on then turns the other
off. `kjk mod check` reports the same conflicts.

Only the host's player can turn a switchable mode on or off. The host's
player can do it while the game is paused. The switch then happens in a
step in which no time passes, and the game stays paused.

`docs/WASM.md`, section "Engine API 0.3", describes the hooks such a mod's
module offers, the commands it may send, and the commands that may run
while the game is paused.

## Character animation (`[presentation]`)

A mod with `engine_api = "0.3"` can choose how the game animates
characters:

```toml
[presentation]
anim_driver = "odyssey_native"
```

- `"ja_hybrid"` is the default. The game draws each character on Jedi
  Academy's skeleton, with KOTOR's walk and run and the scripts'
  animations on top.
- `"odyssey_native"` plays KOTOR's own animations on KOTOR's own models,
  such as `s_male02` and `s_female02`. This driver needs no Jedi Academy
  files. A profile with such a mod starts without Jedi Academy installed,
  and the game then uses stand-in lightsaber blades and no Jedi Academy
  effects.

When the driver changes during play, each character's pose fades from the
old animation to the new one over 0.15 seconds. Characters that stand
still fade as well as characters that move.

## Mod settings (`[settings.<key>]`)

A mod can declare settings that the player changes in the game's Options:

```toml
[settings.bleed_ticks]
kind = "int"
default = 3
label = "Bleed ticks"
description = "How many times Force Bleed hurts its target."
sim_relevant = true
```

- `kind` is `"bool"`, `"int"`, `"float"`, `"string"` or `"choice"`. A
  `"choice"` setting lists its values in `choices`, at most 64 of them.
- `default` is the value the setting has until the player changes it. A
  string default or a choice may be at most 256 bytes long.
- `label` is the setting's name in Options, and `description` is the help
  text under it. The older names `type`, `name` and `help` mean the same
  as `kind`, `label` and `description`.
- `sim_relevant = true` marks a setting that changes the simulation. Its
  default is part of the profile's digest, so two co-op players whose
  copies of the mod have different defaults cannot play together. A
  setting without it changes only what the player sees.

A mod may declare at most 64 settings. Each mod with settings gets a
heading and one row per setting on the Combat Mode page of Options. The
player's choice is stored in the player's settings as
`modset.<mod id>.<key>`. A sim module reads a setting with the import
`read_mod_setting` (`docs/WASM.md`).

## Co-op pauses

In a co-op game, any player can pause the game, and any player can resume
any pause.

While the game is paused, any player can still change equipment, swap
weapon sets and set a companion's AI style. The host's player can also
change the party leader, turn solo mode on or off, and turn a switchable
`[sim]` mode on or off. These changes happen in steps in which no time
passes.

## Mod components (`[components.<id>]`)

A mod that declares `components = true` under `[capabilities]` can attach
per-entity byte payloads in `mod.toml`:

```toml
[components.bleed]
size = 8
sync = "all_peers"
```

Each component sets either `size = N` (fixed width, 1 to 64 bytes) or `max = N`
(variable width, 1 to 512 bytes), and `sync = "all_peers"` or `"authority_only"`.

- `all_peers` components are included in the snapshot, sent to co-op clients via
  delta compression, restored on client rewind, and covered by each section's
  8-byte BLAKE3 digest so desync reports name the mod, component, cell, and tick.
- `authority_only` components stay on the host: they are saved and replayed,
  never sent over the network, omitted from `Parts::hash`, and hidden from
  client-predicted hooks (`SaberMove`).
- A mod's hooks see only that mod's own components. Damage hooks read attacker
  and target rows and can write target rows; `kjk_component_tick` runs once per
  step on the host over the mod's non-empty tables in `SimId` order.
- Rows move with entities into and out of module stashes and companion stashes,
  and are deleted when an entity is removed. Loading a save in a profile that
  lacks or resized a component logs a warning naming the mod and clears that
  section so play continues.

### Places in component rows

Each area that is loaded at the same time as others measures from its own
origin. A place that a mod stores in a row has to move when the character
walks into another area, and when the game moves the origin of an area in
space. A mod therefore says where its rows store places:

```toml
[components.beacon]
size = 24
sync = "authority_only"
places = [8]
```

- `places` lists the bytes of a row at which a place begins. A place is three
  little-endian `f32` in metres, so it takes 12 bytes.
- `places = []` says that the rows store no place.
- A mod without `places` works as before. The game refuses to move the origin
  of an area while the area has rows of such a component.
- A component with `lifetime = "game"` belongs to no area, so it can store no
  place.
- The game does not know what a mod keeps in its key-value store. A mod must
  not keep places there when its characters can go into space.

### Component bandwidth limits and design advice

Profile mount and `kjk mod check` enforce per-character byte limits:

- At most 32 bytes per character of `all_peers` components for one mod.
- At most 96 bytes per character of `all_peers` components across all mods in a profile.
- At most 512 bytes per character of `authority_only` components across a profile.

Store **end timestamps** (`start_ms`, `end_ms`), not per-tick countdowns or
counters, in `all_peers` components. Unchanged component bytes compress to a
single `BLOB_SAME` flag bit on the wire. In 3-player LAN measurements
(`docs/NET.md`), Sith Bleed's 8-byte timestamp component on 20 bleeding
characters adds only **0.03 KB/s** per client (100% single-datagram frames).
A 32-byte component on 160 characters changing once per second adds **11.2 KB/s**,
whereas mutating all 32 bytes every tick adds **366.8 KB/s** (7.10 fragments per
frame) and triggers the host's per-frame component budget warning (1,024 bytes).

## KOTOR II's powers and feats in a modded KOTOR

kjk adds KOTOR II's Force powers and feats to KOTOR when both games are
installed. A KOTOR game with power or feat mods still gets them. They
come after the mods' own rows.

A power or feat is not added when a mod already brings one of the same
name. For example, K2 Force Powers for K1 brings its own Master Heal and
Force Scream, so KOTOR II's are not added a second time. Each power then
appears once at level-up, as the mod made it.

## Mods we have tried

- High-Level Force Powers 2.0 and 2.1 for KOTOR II. All 22 of its powers
  can be learned at level-up and cast with the mod's own scripts. Its
  clone, poison, Force shield, Force Pull leap, and Omniscience blaster
  deflection work.
- Powers of the Triumvirate for KOTOR II, installed on Windows with the
  mod's own installer. Its three powers can be learned at level 24 by the
  Sith prestige classes. Hunger makes an aura around the caster. Every 6
  seconds the aura takes hit points and Force points from human enemies within
  6 meters and gives them to the caster, and it ends when Hunger's 60 seconds
  are over. Hunger also slows the caster and shows its icon. Pain heals the
  caster by the share of hit points it is missing, more for a dark-sided
  caster, and raises its Will saves for 18 seconds with Pain's icon.
  Betrayal turns an enemy to the caster's side for about 30 seconds when a
  second enemy is near, then leaves it in fear for a moment. The Nihilus
  Has Hunger option was not tried.
- K2 Force Powers for K1 and Bastila Has TSL Battle Meditation for KOTOR.
  Their powers can be learned, and Bastila knows Battle Meditation. Their
  scripts were not tried compiled, because we only installed them without
  the installer's script compiler.

## What does not work

- Changes to the game's executable. kjk does not run the game's
  executable, so a mod or patch that edits it has no effect.
- Two mods that replace the same script. The mod installed last wins, as
  in the original game, and the other mod's change is lost.
- Scripts compiled by the Python package of HoloPatcher (version 1.5.3
  from PyPI) on a Mac or on Linux. That version compiles a mod's scripts
  with a compiler of its own, and the compiled scripts pass the values for
  each game routine in the wrong order. kjk stops such a script at its
  first routine call, so the mod's powers do nothing. The powers are still
  learned and shown. Install the mod on Windows instead, where the patcher
  uses the compiler that comes with the mod, and copy the patched game
  folder over.
- kjk's own menu layouts and its design tokens: the files in
  `data/ui/layouts` and `data/ui/tokens.json`, such as the graphics menu's
  datapad. A mod cannot replace them yet, from the override folder or from
  a profile (https://github.com/kjk-engine/kjk/issues/1106). A mod can
  still replace the pictures of the datapad (`kjk_datapad_body` and the
  others) and the textures that KOTOR's own menus use.

## Console commands from a mod

Mods can register custom console commands in `kjkconsole.2da` (placed in
Override, a Steam Workshop mod, or a module archive). Each row defines one
command that runs a compiled script (`.ncs`).

| Column | Description |
|---|---|
| `label` | Command name (1–32 letters, digits, or `_`; case-insensitive). |
| `script` | Script resref to run (1–16 letters, digits, or `_`). |
| `args` | Comma-separated argument types: `int`, `text`, `item`, `creature`, `who`. Use `****` for no arguments. |
| `help` | `dialog.tlk` string reference for the help description. |
| `helptext` | Plain-text help description used when `help` is `****`. |

Argument types:

- `int`: an integer (at most 5 per command).
- `text`: the rest of the line (must be the last argument).
- `item` / `creature`: an item or creature template resref (validated against loaded game templates).
- `who`: optional party slot (`me` or a number starting at `1`; must be the last argument).

Each command can include at most one string argument (`text`, `item`, or
`creature`) and at most one `who` argument. Because both `text` and `who`
must be last, they cannot be combined in the same command.

The script runs with the specified `who` party member as the caller
(default: your character). In KOTOR II, the script reads `int` arguments
with `GetScriptParameter(1)`–`GetScriptParameter(5)` and the
`text`/`item`/`creature` argument with `GetScriptStringParameter()`. KOTOR
does not support script parameters, so mod commands for KOTOR only allow
`who`.

Example `kjkconsole.2da`:

```
2DA V2.0

    label      script      args          help   helptext
0   givekit    my_givekit  int,int,item  ****   "Gives the party credits and a number of an item."
```

Typing `givekit 500 2 g_w_lghtsbr01` passes `500` to
`GetScriptParameter(1)`, `2` to `GetScriptParameter(2)`, and
`"g_w_lghtsbr01"` to `GetScriptStringParameter()`.

TSLPatcher and HoloPatcher can append rows to an existing `kjkconsole.2da`
so multiple mods can add commands together.

All mod commands count as cheats: they follow the session's cheat rules
and permanently mark non-arena saves as **Cheats used**. In co-op, all
players already share the same mod load order, and the host's lobby
**Cheats** setting controls who can run them.

Invalid rows never crash or block startup. Rows with bad labels, bad
script resrefs, unsupported argument types/counts, built-in name conflicts,
or duplicate labels (first row wins) are skipped and logged to `kjk.log`.
Run `mods commands` in the console to list all active mod commands and any
skipped rows with reasons. Typing a skipped command's name also prints why
it was skipped.

A row whose script is missing is kept and prints `Script "..." not found.`
when run. Scripts follow standard limits (131,071 instructions max;
unimplemented routines return default empty values).

To run an ad-hoc script without adding a `kjkconsole.2da` row, use
`runscript RESREF [WHO] [PARAMETERS]` (up to 5 integers followed by an
optional trailing string after `WHO`). Note that kjk only preloads scripts
referenced by a module or listed in `kjkconsole.2da`, so standalone mod
scripts must appear in `kjkconsole.2da` to be loadable.

## Playing together

Co-op compares only simulation-affecting game data, records, scripts, rules,
mod inputs, components, and `[wasm]` modules between peers. Presentation-only
assets (such as retextures whose effective additive `.txi` flag matches stock,
audio, pure-LIP `lips/*.mod` archives, UI layouts, UI token overrides, and
`[view_wasm]` modules) do not alter the join fingerprint.

- Stacked module archives (`modules/*.mod` and `modules/*_dlg.erf`) are hashed
  across every overlay copy in load order, while `.rim` and `_s.rim` archives
  keep last-wins hashing because the resolver loads one copy. A `lips/*.mod`
  archive is hashed only when its resource table includes a simulation-affecting
  resource type.
- Texture `.txi` and `.tpc` files in `override/` and mod overlays are compared
  against the open install's stock layers. A recolour that keeps a stock
  `blending additive` flag stays `client-only`. A `.txi` or `.tpc` that adds or
  removes `blending additive` relative to stock is `sim-affecting` because
  room collision skips additive meshes.
- Mod talk-table lines (`text/*.toml`) are numbered for sim-affecting mods first
  in `sim_mod_index` order, followed by any text-only mod referenced by a sim
  mod's records, followed by remaining client-only mods. Adding or reordering a
  client-only text mod never shifts sim strrefs.
- Mod `streamwaves/` and `streamvoice/` folders are left out of the join digest,
  matching the base install and Steam Workshop items. Voice duration differences
  are caught at area entry by `Mismatch::Voices`.
- A guest with client-only mods (for example `samples/mods/sith-bleed-hud`,
  even when ordered before sim mods in the guest's profile) can join a co-op
  host that does not have those mods installed, as long as both peers agree on
  every sim-affecting mod in the same order.
- Duel and other player-against-player stages (`FriendlyFire::Full`) default to
  `allow_client_mods = false`. Co-op stages (`FriendlyFire::Off` and
  `FriendlyFire::Area`) default to `allow_client_mods = true`. A host can
  override the default with `kjk host --allow-client-mods=true` or
  `--allow-client-mods=false`. When `allow_client_mods` is `false`, the host
  refuses any guest that has active client-only mods (`Refusal::ClientMods`),
  the refused guest lists its own client-only mods in the error message, and
  the host does not mount its own `[view_wasm]` mods.
- `kjk mod check` prints whether each mod is `sim-affecting` or `client-only`
  and validates `[view_wasm]` modules (including `[view_wasm].notices`
  subscriptions), `ui/tokens.json`, and `ui/*.toml`. For TSLPatcher mods that
  use `namespaces.ini`, it inspects every named option folder and defaults to
  `sim-affecting` if parsing or walking fails. When no game install is found,
  `kjk mod check` stays conservative on `.txi` and `.tpc` files and prints a
  warning.
- A replay of a recording needs the same sim-affecting profile digest
  (`PRF2` tag) that the recording was made with. `kjk sim replay --profile <file>`
  replays a recording with a profile and stops before tick 1 if the sim digest
  differs.
- Local disk caches (area collision bakes, templates, and TSLPatcher outputs)
  remain keyed by the full content digest of every active layer, including
  `ModFolder`, materialized `TslPatch`, and `override/` layers.
- Merged `areas/*.toml` collision boxes and solid props and panels (including
  the collision meshes of solid Jedi Academy props as read from the player's
  Jedi Academy install) are hashed into the co-op simulation digest
  (`areas_sim`). Lights, lamps, sun, ambient effects, light kinds and baked
  lightmaps stay client-only.
- Merged `maps/*.toml` map recipes (excluding `ja_sky`), every Jedi Academy cut
  they reference in `ja/cuts/*.toml`, and the installed BLAKE3 digest of each
  referenced Jedi Academy `.bsp` level are hashed into the co-op simulation
  digest (`maps_sim`). Changing `ja_sky` leaves the simulation digest unchanged
  and updates only local caches.

## Level data, lighting and quests (`engine_api = "0.4"`)

A mod with `engine_api = "0.4"` can edit levels, lighting and quests through
files in its mod folder or packed `.kjkmod` archive:

- **`areas/<module>.toml`** (requires `capabilities.areas = true`): adds
  collision boxes, props, panels, ambient effects, lights, lamps and a sun to
  `<module>`, keyed by module name. Solid props, panels and boxes join the
  area's collision and navigation. Entries merge in load order by kind and
  name; `remove = ["<kind>:<name>"]` removes an earlier mod's entry.
- **`maps/<module>.toml`** (requires `capabilities.maps = true`, plus
  `ja_assets` when using Jedi Academy rooms or `ja_sky`): defines a new map as
  a recipe of stock KOTOR rooms and Jedi Academy cut rooms instead of copying
  game files into `modules/*.mod`. Source KOTOR rooms are read from the stock
  install alone, rooms build lazily on first access and are cached in kjk's
  store, and a later mod's map file replaces an earlier mod's whole map.
- **`ja/cuts/<level>.toml`** (requires `capabilities.ja_assets = true`):
  defines rooms cut from a Jedi Academy `.bsp` level and records that level's
  BLAKE3 digest. If the player's installed `.bsp` has a different digest, the
  game and `kjk mod check` refuse it with a message that names the level.
- **`lighting/kinds.toml`** (requires `capabilities.lighting = true`):
  overrides how glowing textures on rooms and placeables emit light, merged by
  texture and fixture.
- **`bakes/<module>/`** (requires `capabilities.lighting = true`): has baked
  lightmaps (`.klm`, `.png`, `.dir.png`) and the files that belong to them
  (`fill.txt`, `floor.txt`, `unlit.txt`, `stored.txt`, `placeables.txt`,
  `props.txt`, `probes-hybrid.txt`, `probes-hybrid.bin`, `fingerprint.txt`).
  Packed bakes are read directly from `.kjkmod` archives without unpacking to
  disk.
- **Co-op lobby sync and copied-room checks:** A packed Studio `.kjkmod`
  archive that changes the simulation and sets `redistributable = true` can be
  sent to joining players in the co-op lobby up to the 64 MiB per-archive sync
  limit. `kjk mod pack` warns when such an archive exceeds 64 MiB and suggests
  moving `bakes/` into a separate client-only mod so co-op players can sync the
  main mod. `kjk mod check`, `kjk mod pack` and the co-op host's sync catalog
  compare candidate room models, walkmeshes, and textures (inside
  `modules/*.mod` or as loose room files) against the stock game install and
  refuse any copied stock game file so commercial room files are never packed
  as redistributable or sent over the network. Without an install of the mod's
  game, `kjk mod check` lists this check as a skipped one, and `kjk mod pack`
  refuses `redistributable = true` for a mod that contains `modules/*.mod`. A
  co-op host refuses any archive containing room-file candidates that cannot
  be verified.
- **Lighting rules:** A mod's `[[light]]` and `[[lamp]]` entries add to the
  level's built-in lights from `data/lights/fittings.toml`. Setting
  `own_lights = true` turns off the built-in lights for that level first. Under
  Enhanced lighting, a level renders live when no mod has a bake for it and a
  mod adds lights or lamps or sets `own_lights = true`. Under Classic lighting,
  mod lights and lamps stay off. A level chooses its bake in this order:
  `--bake <folder>`, then the latest mod in load order that has
  `bakes/<module>/`, then the official lighting download.
- **Jedi Academy assets:** Any mod that declares `capabilities.ja_assets = true`
  requires Jedi Academy in every walking mode. When Jedi Academy is not
  installed, or when the profile turns it off, the game pauses such a mod and
  every mod that requires it. The game then starts in Classic combat and names
  the paused mods in the log. `kjk mod check --strict` skips Jedi Academy asset
  checks without failing when Jedi Academy is absent, and lists the skipped
  check in its summary.
- **Quests (`global.jrl`):** kjk keys the `Categories` list of `global.jrl` by
  `Tag` without case. A later mod adding a quest with the same tag replaces the
  earlier quest in place and records a conflict when it replaces another mod's
  quest. Inline quest text is encoded in Windows-1252.
- **Global flags and tools:** `--profile <file>` and `--bake <folder>` are
  global flags on `kjk` and reach the main menu, `--load`, `play`, `host`,
  `join`, `module`, `detail-bake`, `collision audit`, `try-script`,
  `try-conversation`, `sim replay` and `sim view`. Use
  `kjk mod new <id-or-dir> --template studio --game <k1|tsl>` to scaffold a Studio
  mod, and `cargo xtask publish-lights <mod folder>` to copy a mod's lighting
  work into `data/lights/`.

## Client-only UI and view mods

The file `ui/tokens.json` of a mod changes the colours of the menus.
`color.k1` has the colours of KOTOR's menus. KOTOR II has three groups:
`color.tsl-layout` for the game's own menus, `color.tsl` for the parts that
kjk adds, and `color.tsl-engine` for conversations and the list of feats and
Force powers. Each group has `base`, `hilight` and `disabled`, and `color.k1`
and `color.tsl` also have `panel`. The colours change words, borders, icons
and backgrounds. They do not change pictures with colours of their own, such
as the scroll bars and the empty places on the equipment screen. A `.png` file
with the picture's name in the mod's folder `textures` replaces one. The mod
that `kjk mod new --template ui` makes names these pictures in its README.

A mod can override UI tokens (`ui/tokens.json`), layer or replace UI layouts
(`ui/<layout>.toml`), bind controls to the runtime `UiDataBus` (`core.*` and
`mod:<mod_id>:<key>`), trigger declared sim mod action inputs (`on_press`), replace
the stock HUD (`replaces = ["ui.hud"]` with `ui/hud.toml`), and run a
client-side presentation WASM module (`capabilities.view_wasm = true`,
`[view_wasm]`). View mods subscribe to discrete sim notices by listing sim mod
IDs in `[view_wasm].notices` and receive them numbered from 0 in that list's
order. `samples/mods/sith-bleed-hud` shows a complete client-only companion mod
that paginates `sith-bleed:bleed` timestamps and updates a crimson HUD timer
bar, light pulse, directional particle burst, and spatial audio cue.

## Saves

A kjk save records the campaign's power and feat table labels alongside each character's known powers, feats, active Force form, action bar slots, item-use picks, worn gear bonuses, companions, and carried items. When you add, reorder, or remove a mod that changes powers or feats and load an earlier save, kjk matches each saved power and feat back to its new row by table label instead of letting your character's powers shift. Any power or feat whose mod was removed is cleared cleanly and logged in `kjk.log`. Saves written before this update have no label table attached and continue to load using their saved row numbers. When a save's level cannot be found on load, kjk names the missing mod from the save's mod list.
