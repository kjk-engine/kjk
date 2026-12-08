# Form Zero

Form Zero is a sample mod for KOTOR 2. It adds one lightsaber style, Form Zero, for the player's character and for every enemy whose tag contains "sith". The mod has no script and no records.

## Form Zero

Form Zero is a variant of the medium style. A character fighting in Form Zero deals 90% of the medium style's damage with each blow. Each swing takes 110% of the medium style's time. Each block spends 80% of the block points that the medium style's block spends.

A character fights in Form Zero while two things are true. The character fights in the medium style, and the character stands in Form Zero's stance set. The player's character and every creature whose tag contains "sith" start in that set.

The style needs the Advanced combat rules and Movie Duels' skeletons, because a stance set is a copy of a Movie Duels skeleton's animations. Form Zero's set is a copy of `_humanoid_kotor`, the skeleton of Movie Duels' KOTOR Jedi and Sith. On a machine without Movie Duels no character has a stance set, and the style changes nothing.

## What the mod contains

| File | What it does |
|---|---|
| `mod.toml` | The manifest. The mod's id is `form-zero` and it is for KOTOR 2 (`tsl`). It sets `styles = true`, because the mod has a `styles` folder. |
| `styles/form-zero.toml` | The style file. It declares the style `form_zero`. |
| `GAPS.md` | What the mod could not do with the mod files that worked before the style file existed. |

## The style file

A file in a mod's `styles` folder lists `[[style]]` entries:

```toml
[[style]]
id = "form_zero"
base = "medium"
skeleton = "_humanoid_kotor"
damage_permille = 900
swing_time_permille = 1100
block_cost_permille = 800
who = { player = true, tags = ["*sith*"] }
```

`docs/MODS.md` describes each key. Each multiplier is in thousandths of the base style's number and may be from 500 to 2000.

## Trying it

Check the mod:

```sh
kjk mod check samples/mods/form-zero --strict
```

Load it with a profile. This profile puts the mod over the KOTOR 2 install:

```toml
name = "form-zero"
game = "tsl"

[[layers]]
name = "base"
kind = "install"

[[layers]]
name = "form-zero"
kind = "mod_folder"
path = "samples/mods/form-zero"
```

The probe group `kjk sim probes --only "saber styles"` measures the style's damage, swing time and block cost in duels of made-up fighters. It also loads the mod over the clean install, saves and loads a game with it, and gives `kjk mod check` a set of bad style files.
