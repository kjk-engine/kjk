# Sith Bleed

Sith Bleed is a sample mod for KOTOR 2. It adds one dark side Force power, Force Bleed. It is built only with what a Tier-1 mod has: a `mod.toml` manifest, record patches, text lines, a rule file and override files. It shows how far a mod gets with these today. `GAPS.md` lists what does not work yet and why.

## Force Bleed

Dark Side Power

The Force tears open the target's wounds. A target that fails a Fortitude save bleeds for 12 seconds. A bleeding target takes 4 points of damage every second, and every lightsaber hit on it deals 10% more damage.

Force Bleed uses 25 Force points. A Jedi or Sith of level 6 or higher who knows Force Wound may pick it at level-up.

The mod meets the gate of Phase 2A.2. Every check of the probe group `sith bleed` passes. The 10% lightsaber bonus comes from a damage hook, and an enemy who knows the power waits until the target has stopped bleeding before it casts the power again. The hooks are native Rust in the probes, because kjk cannot load a mod's code yet. `GAPS.md` lists the limits that remain.

## What the mod contains

| File | What it does |
|---|---|
| `mod.toml` | The manifest. The mod's id is `sith-bleed` and it is for KOTOR 2 (`tsl`). |
| `records/spells.rec.toml` | Three new table rows, each labelled `SITH_BLEED`. The `spells.2da` row is the power. Its columns are copied from Force Wound. The `poison.2da` row is the bleeding: 4 damage every second for 12 seconds. The `effecticon.2da` row is the icon a bleeding target shows. It reuses Force Plague's picture. |
| `text/strings.toml` | The power's name and description. The `spells.2da` row names them with the text keys `@sith-bleed.name` and `@sith-bleed.description`. |
| `override/sith_bleed.nss` | The power's impact script. The target makes a Fortitude save. If the save fails, the script applies the poison row and the icon. kjk compiles it when it loads the mod. |
| `rules/balance.toml` | The mod's own number `saber_bonus`, the lightsaber bonus in percent. The rule book keeps it as `mods.sith-bleed.saber_bonus`. |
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

The mod keeps only the script's source. kjk compiles `sith_bleed.nss` when it loads the profile, so the mod needs no `sith_bleed.ncs`. A script that does not compile stops the load, and the error names the file and the line. `kjk mod check` compiles the script too when it finds a KOTOR 2 install.

The script names the mod's rows as `ROW_POISON_SITH_BLEED` and `ROW_EFFECTICON_SITH_BLEED`. The compiler writes in the numbers the rows have in the merged tables. On a KOTOR 2 install with no other mod these are 13 and 114. Another mod that adds rows to `poison.2da` or `effecticon.2da` before this one moves the rows, and the script still applies the right ones.
