# The template `code`

The template `code` makes a mod with code of its own. The code makes lightsabers deal 10% more damage.

## The files

| File | What it does |
| --- | --- |
| `wasm/src/lib.rs` | The code, in Rust. |
| `wasm/Cargo.toml`, `wasm/.cargo/config.toml` | How Rust builds the code. |
| `mod.wasm` | The built code, which the game runs. |
| `mod.toml` | Which functions of the code kjk calls (`[wasm.hooks]`). |

`mod.wasm` came with the template, and it does the same as the code in `wasm`. So the mod works at once, even on a computer without Rust. Keep `mod.wasm` in the folder and in git, because players run this file and not the source code.

## Change the code

1. Install Rust from https://rustup.rs, and run `rustup target add wasm32-unknown-unknown`.
2. Change `wasm/src/lib.rs`. The number `LIGHTSABER_PERCENT` is a good start.
3. Run `kjk mod build .`. It builds the code, checks it and replaces `mod.wasm`.

`kjk mod guide code` describes the folder of a mod with code and what the code is allowed to do. `kjk mod guide hooks` describes every function that kjk can call, with its data.

When a number in `rules` or a record can do the job, use the template `rules` or `records` instead. Such mods need no Rust, and they get along better with other mods.

## See the result

`kjk mod check .` runs the code in kjk's sandbox. `kjk mod try .` starts a fight with the mod.
