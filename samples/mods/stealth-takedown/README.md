# Stealth Takedowns (`samples/mods/stealth-takedown`)

This mod for KOTOR 2 lets a character in stealth surprise an enemy from behind. Its rules are
written in Rust and run as a WASM module. A second module decides when the prompt is on the
screen.

**What the player sees**

- The player turns on the stealth unit and walks up behind an enemy. Within 2 metres the prompt
  "[Shift+E] Choke Out   [Shift+F] Assassinate" is on the screen.
- `Shift+E` chokes the enemy. After 1.1 seconds the enemy is unconscious for a minute. Damage wakes
  the enemy up. A bag with the goods that the enemy carried stands beside it. Other enemies hear
  the choke hold only within 2 metres.
- `Shift+F` kills the enemy. Other enemies within 5 metres hear it and come to look.
- The player stays in stealth, and nobody else raises an alarm.
- When somebody hurts the player or the enemy during the move, the move ends and the enemy is free.
- The keys do nothing against an enemy who has noticed the player, a droid, an animal, or a
  character that the story needs.

It works in real-time combat and in Classic combat. The player can choose other keys in the
options. The text of the prompt is in `ui/mipc28x6.toml`, so change it there too.

**What the mod shows**

- `kjk_on_action` in `wasm/src/lib.rs` runs when the player presses a key. It looks for a target
  with `interact::near`, `interact::state_of`, `interact::has_noticed` and `faction::regard`. Then
  it asks for a move of both characters with `interact::begin`.
- The attacker gets the component `takedown`. `[wasm.actors]` in `mod.toml` names it, so
  `kjk_actor_tick` runs for this character in every tick. After 1.1 seconds it calls
  `interact::set_unconscious` or `interact::deal_blow`, and `interact::make_noise`. When the move is
  over it removes the component, and then the function does not run any more.
- The component is a part of the save, so a loaded game goes on in the middle of a takedown.
- The game sends `actor.held`, `actor.released`, `actor.unconscious` and `character.died`. Another
  mod can listen to them, for example a mod with bounties.
- `view_wasm/src/lib.rs` reads the characters near the player and writes the key
  `mod:stealth-takedown:is_ready`. The layout in `ui/` shows the prompt while the key is true. In
  co-op it runs on the computer of each player.
- `records/moves.rec.toml` has the two animations of the move. They are text, so a change needs no
  other program. `docs/modding-sdk/animations.md` is the guide for them.

The guide is in `docs/modding-sdk/interactions.md`. Build the modules with
`kjk mod build samples/mods/stealth-takedown`, and add the folder to a profile.
