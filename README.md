<p align="center"><img src="docs/logo/banner.png" alt="kjk: KOTOR 1, KOTOR 2, in co-op with Jedi Academy combat"></p>

# kjk

<p align="center">
  <a href="https://kjkengine.com"><b>Download &amp; Website</b></a>
  &nbsp;·&nbsp;
  <a href="https://kjkengine.com/faq.html"><b>FAQ</b></a>
  &nbsp;·&nbsp;
  <a href="https://discord.gg/Htk4tTXCbA"><b>Discord</b></a>
  &nbsp;·&nbsp;
  <a href="https://kjkengine.com/support.html"><b>Support kjk</b></a>
</p>

An open-source Rust engine (Bevy, wgpu) that plays **KOTOR 1** and **KOTOR II** with native co-op, Classic KOTOR combat, and optional **Jedi Academy** real-time combat.

kjk reads data from game installs you already own. **No game files are included.**

## How to play

1. **Install the games:** Own and install **KOTOR 1** and/or **KOTOR II** (Steam and GOG installs are detected automatically).
2. **Download the launcher:** Get it for Windows, macOS, or Linux from [kjkengine.com](https://kjkengine.com) and unzip it.
3. **Press Play:** The launcher finds your games, downloads kjk, and keeps it updated.

You can also play without the launcher (by downloading the binary from the [Releases](https://github.com/kjk-engine/kjk/releases) page).

First-run warning (builds are unsigned):
- **Windows:** Click **More info** → **Run anyway**.
- **macOS:** Open **System Settings → Privacy & Security** and click **Open Anyway**.

### Optional extras

- **Jedi Academy (optional):** Needed for real-time Jedi Academy combat. Without it, kjk uses Classic KOTOR combat. With it installed, press **F7** to switch between them at any time.
- **Movie Duels (optional):** Adds extra lightsaber hilts and stances. Download Movie Duels (both Part 1 and Part 2), put them in your Jedi Academy `GameData` folder, and enable them under **Options → Gameplay → Sabers**.
- **DLSS:** Due to licensing issues, DLSS is not in prebuilt downloads. To use DLSS (NVIDIA RTX on Windows or Linux), build kjk from source with `--features dlss` (see [`docs/BUILD.md`](docs/BUILD.md#dlss)).

## Playing together

Co-op supports up to 3 players. The host keeps the save, and players control the main character and companions.

- **Host:** Choose **Host** on the main menu, start a new game or load a save, and share the join code shown in the lobby.
- **Join:** Choose **Join**, enter the join code, and type your name.
- **If a join code doesn't connect** (strict firewalls or NAT setups can block direct peer-to-peer connections): forward UDP port `29170` on the host's router and join by IP address, or connect through **Tailscale** or **Radmin VPN**.
- **In-game keys:** **Z** pauses, **Y** marks you ready to leave an area, and **N** cycles who you spectate. See [`docs/COOP.md`](docs/COOP.md) for details.

## Controls

Rebind any key or mouse button under **Options → Gameplay → Mouse and Keyboard**. See [`docs/COMBAT.md`](docs/COMBAT.md) for combat rules.

| Key | Action |
|---|---|
| `W A S D`, Mouse | Move, look |
| `Space` / `C` / `Ctrl` / `Shift` | Jump (or pause in Classic KOTOR) / crouch (toggle) or roll / crouch (hold) / walk |
| `Left click` | Attack (hold to charge and throw a readied grenade) |
| `Right click` | Alt attack / aim blaster / block (Advanced rules) / put away grenade |
| `Middle click` | Lock on to enemy |
| `R` | Saber throw, kata, or blaster feat attack |
| `G` | Kick |
| `E`, Mouse wheel | Use target, cycle interaction |
| `1–9`, `0` | Action bar slots |
| Hold `F` | Open power wheel |
| `L` | Saber style / pistol grip (also leaves conversation) |
| `T` | Next feat attack |
| `H` / `B` / `V` | Draw or holster / switch weapon set / next Form |
| `X` / `U` / `Q` | Stealth / Security / Solo mode |
| `I` `J` `M` `P` `K` | Inventory, Journal, Map, Party, Abilities |
| `Tab` | Switch party leader |
| `F1` / `F2` | First/third person / Photo mode |
| `F5` / `F9` | Quick save / quick load |
| `F7` | Switch combat mode (Real-Time / Classic KOTOR) |
| `Escape` | Menu |
| `Alt+Enter` | Borderless / windowed |
| `1–9` (in dialogue) | Pick dialogue reply |

### Action bar and power wheel

- **Action bar (`1–9`, `0`):** Holds up to 10 slots for Force powers, feat attacks, mines, stealth, medpacs, stims, shields, and grenades. On a controller, hold **LB** + **A / B / X / Y** for slots 1–4, and **LB** + **RB** + **A / B / X / Y** for slots 5–8. Slots 9 and 10 have no buttons until you bind them.
- **Power wheel (hold `F` / `RB`):** Opens a ring of your powers, items, and abilities. Point with the mouse or right stick and release to use. On a controller the D-pad (or LB / LT) steps through the entries, and **Y** moves to the next party member with their wheel open. Solo play slows to 25% speed while the wheel is open.
- **Item variants:** If you carry multiple items of the same type (such as different stims or grenades), hold the slot key and scroll the mouse wheel (or hold the slot chord + D-pad left/right on controller), or highlight the type on the power wheel and scroll its outer ring.
- **Grenades:** Selecting a grenade puts it in your hand. Hold **Left click** (**RT**) to charge and release to throw, or press **Right click** (**LT**) to put it away.
- **Editing the bar:** Open **Abilities (`K`) → Action bar** to drag icons onto slots, swap or clear slots, or right-click (**Y** on controller) powers to hide them from the wheel.

### Controllers and the Steam Deck

- **Plug and play:** Xbox, PlayStation, Switch Pro, and Steam Deck controls work alongside keyboard and mouse. Button prompts switch automatically.
- **Settings:** Under **Options → Gameplay → Controller**, pick a preset on the **Layout** tab, rebind buttons (tap or hold, up to three per action) on the **Bindings** tab, and adjust look speed, dead zone, invert, and vibration on the **Settings** tab.
- **Steam Deck:** Add kjk to Steam as a non-Steam game and launch it from **Game Mode** so Steam passes the Deck's controls as a gamepad.

![The controller layout (Real-Time Jedi Academy)](docs/controls/controller.svg)

![The Steam Deck layout (Real-Time Jedi Academy)](docs/controls/steam-deck.svg)

![The controller layout (Classic KOTOR)](docs/controls/controller-classic.svg)

![The Steam Deck layout (Classic KOTOR)](docs/controls/steam-deck-classic.svg)

## Status

- Both **KOTOR 1** and **KOTOR II** are playable end to end, from start to finish.
- **Mods are supported.** Check the [Discord](https://discord.gg/Htk4tTXCbA) for compatible mods and recommendations.
- Before reporting a bug, check [`KNOWN-ISSUES.md`](KNOWN-ISSUES.md).

## Development

Building from source requires Rust (the pinned toolchain installs automatically). See [`docs/BUILD.md`](docs/BUILD.md) for setup, and copy `.env.example` to `.env` if your games are installed outside Steam or GOG.

```bash
cargo run --release -p launcher            # build and open the main menu
kjk play --stage end_m01aa                 # load one module (--class jedi for the Force)
kjk host --stage end_m01aa                 # host co-op from the command line
kjk join K7P-4MX                           # join by code, IP address, or Steam name
kjk chain k1                               # run the campaign headless
```

| Path | Contents |
|---|---|
| `crates/` | Engine crates (`sim`, `collision`, `script_ncs`, `net`, `ui`, `game`, `launcher`, …) |
| `data/` | Engine data: rules, clip brushes, routes |
| `docs/` | Architecture and subsystem docs ([`docs/INDEX.md`](docs/INDEX.md)) |
| `ROADMAP.md` | Goals, decisions, and upcoming work |
| `QUIRKS.md` | Original game behavior preserved on purpose |
| `KNOWN-ISSUES.md` | Known bugs and unfinished features |

See [`CONTRIBUTING.md`](CONTRIBUTING.md) if you want to contribute.

## License

MIT ([`LICENSE`](LICENSE)). No game data is included; behavior references are credited in [`NOTICE`](NOTICE).

Star Wars, Knights of the Old Republic, and Jedi Academy are trademarks of their respective owners. kjk is not affiliated with or endorsed by them.
