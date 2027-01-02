# Garage (`samples/mods/garage`)

This mod adds a garage that sells parts for speeders and ships. It has only records, a screen and one
script, so nothing has to be built.

**What the player sees**

- The player sits in a vehicle that stands still and presses Shift+K. The screen "Garage" opens. It
  has six rows. Each row shows a part, the place in the vehicle that it goes to, and its price in
  credits. The word "fitted" stands behind a part that the vehicle has already.
- The player chooses a row and presses "Buy and fit". The credits are gone, and the part is in the
  vehicle.
- A player with too few credits reads "You have too few credits.".
- An engine for a ship does not fit a speeder bike. The player then gets the credits back.

| Part | What it does | Price |
|---|---|---|
| Racing engine | The ship speeds up 10% faster, and its top speed is 8% higher. Each of the two engines does this by itself. | 4,800 |
| Strong shield generator | The shield has 450 points on each side. The usual one has 300. | 3,500 |
| Quick laser cannon | It fires every 150 ms and gets hot sooner. The usual one fires every 200 ms. | 2,400 |
| Street booster | A speeder bike speeds up 15% faster, and its top speed is 6 m/s higher. | 1,200 |

**What the mod shows**

- `records/parts.rec.toml` has the four parts. They are records of the kind `part`, which is the kind
  that all vehicles use. So they also fit the vehicles of other mods.
- `ui/screens/garage.toml` is the screen. Its list is a `list_table`, and the script fills it.
- `scripts/garage.rhai` does the rest. It takes the credits with `request_trade` and waits for
  `trade.accepted`. Then it puts the part onto the hardpoint with `refit_craft_part`. When the game
  answers with `change.refused`, it pays the credits back.
- The script keeps each order with `kv_set`, so an order is not lost when the player saves the game
  between two steps.

The screens are described in `docs/modding-sdk/screens.md`, the trades in
`docs/modding-sdk/campaign.md`, and the functions for vehicles in
`docs/modding-sdk/tier2-spec.md`, section "Vehicles".

To try the mod, add it to a profile and start the space stage of the game. There the player sits in a
courier. Give the party some credits with the console command `givecredits 10000`.
