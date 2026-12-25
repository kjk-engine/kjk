# The template `system`

The template `system` makes a mod with code that runs once a second in the whole game. The party owns three shops. They earn credits, also while the party is somewhere else. The party gets the credits when it enters an area.

## The files

| File | What it does |
| --- | --- |
| `wasm/src/lib.rs` | The code, in Rust. |
| `wasm/Cargo.toml`, `wasm/Cargo.lock`, `wasm/rust-toolchain.toml`, `wasm/.cargo/config.toml` | How Rust builds the code. |
| `wasm/mod_abi/src/lib.rs`, `wasm/mod_abi/Cargo.toml` | kjk's library for such code. This copy belongs to the version of kjk that made the mod. Code that was built with it works in later versions too. |
| `system.wasm` | The built code, which the game runs. |
| `mod.toml` | How often the game runs the code (`[wasm.system]`), the table in the save (`[tables.shops]`) and the events that the code hears (`[events.subscribe]`). |

`system.wasm` came with the template, and it does the same as the code in `wasm`. So the mod works at once, even on a computer without Rust. Keep `system.wasm` in the folder and in git, because players run this file and not the source code.

## Change the code

1. Install Rust from https://rustup.rs, and run `rustup target add wasm32-unknown-unknown`.
2. Change `wasm/src/lib.rs`. What each shop earns is a good start.
3. Run `kjk mod build .`. It builds the code, checks it and replaces `system.wasm`.

These are more ideas:

- Let the shops earn more when the party has finished a quest. The function `world::quest` reads the stage of a quest. It needs `kjk.world@1` under `[requires]` in `mod.toml`.
- Change the prices of merchants with the function `kjk_price_quote`.
- Work that is too long for one call can go on in the next one with `work.go_on(...)`.

`docs/modding-sdk/campaign.md` in kjk's source code describes tables, trades and the clock. `samples/mods/dynamic-economy` in kjk's source code is a larger mod of this kind.

## See the result

`kjk mod check .` also runs the code for a short time, and warns when it needs too much time or fails. To see the shops at work, start the game with a profile that has the mod and play for a minute. Then enter another area, or type `skiptime 60` in the console to let one hour pass. The console command `mods costs` shows what the code costs.
