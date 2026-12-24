# Bounty Prices (`samples/mods/bounty-prices`)

This mod offers a service to other mods. It is written in Rust and runs as a WASM module. The
Bounty Board (`samples/mods/bounty-board`), which is a script, asks it what a bounty is worth.

- The mod provides the interface `kjk.bounty_prices@1`. It has one method, `price`. The question
  is the usual reward as text, for example `650`. The answer is the price as text.
- Every claimed bounty lowers the price of the next one by 5 percent, down to half of the usual
  reward. The mod hears the event `bounty.claimed`, which the Bounty Board sends.
- The price rises by 5 percent when the player enters another area. The mod hears the engine's
  own event `module.entered`.
- The mod keeps the number of claimed bounties in the save, with the capability `kjk.store@1`.

Build the module with `kjk mod build samples/mods/bounty-prices`. Then put both mods into one
profile. Without this mod the Bounty Board pays the usual reward.
