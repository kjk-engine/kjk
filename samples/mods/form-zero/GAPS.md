# What Form Zero could not do before the style file

This file lists what failed when Form Zero was first tried with only the mod files that worked before the style file existed: rule files, record patches and override files. It also says where the engine decides each part. The style file (`styles/*.toml`) now closes the first three gaps. The others are still open.

## Gaps

### A mod could not give a character a new stance set (closed)

The table that gives each character a stance set is `data/duel_stances.toml`. kjk compiles it into the binary (`crates/game/src/stance_sets.rs`, `include_str!`), so no mod layer can replace it. The stance sets themselves come from Movie Duels' skeletons in Jedi Academy's folders, not from the KOTOR profile, so a KOTOR mod layer cannot add a set either.

The style file closes this gap. Each mod style receives a copy of the stance set its `skeleton` names, under its own name (`_humanoid_kotor+form_zero`). The copy is added after the sets that exist, so no set changes its number. The style's `who` row comes before the table's own rows. `ModStyles::bind` (`combat::saber::styles`) does this when the level is built. A set the sets already have is not added a second time, so binding the same styles twice gives the same sets.

### A mod could not change one style's numbers without changing them for everyone (closed)

The numbers of each style are arrays in the rule files (`data/rules/saber_moves.toml`, `sabers.toml` and `duel.toml`), indexed by the five base styles. A mod's rule file may change those numbers, but each change applies to every character who fights in that base style. A rule file cannot name a character or a stance set.

The style file closes this gap for three numbers. The damage of a blow, the time of a swing and the block points of a block are scaled for a character who stands in the style's set and fights in its base style. `hooks::MoveSite` applies them at three sites: `motion::saber` (the swing's time), `world::sabers` (the blow's damage) and the exchange of two blades (the cost of a block of a lightsaber blow, `duel::exchange::resolve_with_rules`).

### The style was not part of the level's digest (closed)

A mod's rule files and records are part of the level's digest, but nothing described a style. The style table is now part of the level's script library, whose digest is part of the level's digest (`script::Library::with_styles`). Co-op peers whose styles differ do not join.

### A sixth style is not possible (open)

`combat::saber::Style` is a closed list of five styles, and the snapshot stores a style's number. A sixth style with its own moves would change snapshot bytes. A mod style is therefore always a variant of one of the five. True new styles are not part of Phase 2B.

### A style cannot name its own sequences (open)

`data/duel_stances.toml` can build a set from sequences named outright or by suffix. A style file refuses the key `sequences`, because a style's set is always a copy of its skeleton's set. A set made from a mod's own sequences would need the mod to name animations in Movie Duels' files, which a KOTOR mod layer does not reach.

### Other numbers of a style (open)

A style scales only damage, swing time and block cost. The block cost applies only to blocks of lightsaber blows. A block of a blaster bolt or of a beast's attack spends the base style's block points. The style's speed in the Advanced rules' table (`rules::duel::speed::STYLES`), its reach, its defence and the moves it chains are still the base style's.

### Without Movie Duels a style changes nothing (open)

A character has a stance set only where Movie Duels' skeletons are installed, and only under the Advanced combat rules. On any other machine no character stands in the style's set, so the style takes effect for no one. `kjk mod check` warns about a skeleton that names no Movie Duels skeleton only when Movie Duels is installed.
