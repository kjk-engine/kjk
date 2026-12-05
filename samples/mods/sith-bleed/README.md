# Sith Bleed

Sith Bleed is a sample mod for KOTOR 2. It adds one dark side Force power, Force Bleed. It is built only with what a Tier-1 mod has: a `mod.toml` manifest, record patches, a rule file and override files. It shows how far a mod gets with these today. `GAPS.md` lists what does not work yet and why.

## Force Bleed

Dark Side Power

The Force tears open the target's wounds. A target that fails a Fortitude save bleeds for 12 seconds. A bleeding target takes 4 points of damage every second, and every lightsaber hit on it deals 10% more damage.

Force Bleed uses 25 Force points. A Jedi or Sith of level 6 or higher who knows Force Wound may pick it at level-up.

In this version the game shows Force Wound's name and description for Force Bleed, because a Tier-1 mod cannot add text to the game. Lightsaber hits on a bleeding target deal no extra damage yet. `GAPS.md` explains both.

## What the mod contains

| File | What it does |
|---|---|
| `mod.toml` | The manifest. The mod's id is `sith-bleed` and it is for KOTOR 2 (`tsl`). |
| `records/spells.rec.toml` | Three new table rows, each labelled `SITH_BLEED`. The `spells.2da` row is the power. Its columns are copied from Force Wound. The `poison.2da` row is the bleeding: 4 damage every second for 12 seconds. The `effecticon.2da` row is the icon a bleeding target shows. It reuses Force Plague's picture. |
| `override/sith_bleed.nss` | The power's impact script. The target makes a Fortitude save. If the save fails, the script applies the poison row and the icon. |
| `rules/balance.toml` | Empty. A rule file can only change rules the engine already has, so the power's numbers cannot live here. |
| `GAPS.md` | What does not work yet, where the engine decides it, and which later change fixes it. |

## Trying it

Check the mod:

```sh
kjk mod check samples/mods/sith-bleed --strict
```

Load it with a profile. This profile puts the mod over the KOTOR 2 install:

```toml
name = "sith-bleed"
game = "tsl"

[[layers]]
name = "base"
kind = "install"

[[layers]]
name = "sith-bleed"
kind = "mod_folder"
path = "samples/mods/sith-bleed"
```

The probe group `kjk sim probes --only "sith bleed"` loads the mod over the clean install and checks each part of the power.

## Compiling the script

The mod keeps only the script's source. kjk does not compile a mod's scripts when it loads the mod, and it has no command that compiles one script yet. Before the mod is used in the game, `sith_bleed.nss` must be compiled into `sith_bleed.ncs` in the same folder. The probe group compiles it with kjk's compiler into a temporary copy of the mod.

The script names two row numbers: 13 for the poison row and 114 for the icon row. These are the numbers the rows get on a KOTOR 2 install with no other mod. Another mod that adds rows to `poison.2da` or `effecticon.2da` before this one moves them, and the script then applies the wrong rows.
