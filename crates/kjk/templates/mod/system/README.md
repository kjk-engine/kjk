# {{NAME}} (`{{ID}}`)

This mod is a small economy. The party owns three shops. They earn credits once a second, also
while the party is somewhere else. The party gets the credits when it enters an area.

- `mod.toml` names the module, the table in the save, and how often the module runs.
- `wasm/src/lib.rs` is the code. It is written in Rust.
- `wasm/mod_abi` is kjk's library for modules. This copy belongs to the version of kjk that made
  the mod. A module that was built with it also works in later versions.

You need Rust with the target `wasm32-unknown-unknown`.

```sh
rustup target add wasm32-unknown-unknown
```

Build the module and check the mod after each change. The check also runs the module for a short
time, and warns when it needs too much time or fails.

```sh
kjk mod build .
kjk mod check .
```

To try it, add the mod to a profile and play for a minute. Then enter another area, or type
`skiptime 60` in the console to let one hour pass. The console command `mods costs` shows what
the module costs.

A mod that you share needs the file `system.wasm`. Players do not need Rust.

## Other ideas

- Let the shops earn more when the party finished a quest. The function `world::quest` reads
  the stage of a quest. It needs `kjk.world@1` under `[requires]`.
- Change the prices of merchants with the function `kjk_price_quote`.
- Work that is too long for one call can go on in the next one with `work.go_on(...)`.

The page `docs/modding-sdk/tier3-spec.md` of kjk describes modules and systems. The page
`docs/modding-sdk/campaign.md` describes tables, trades and the clock. The sample
`samples/mods/dynamic-economy` is a larger mod of this kind.
