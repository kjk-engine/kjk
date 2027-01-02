# Free Flight for KOTOR 2 (`samples/mods/free-flight-tsl`)

With this mod the player can fly the Ebon Hawk from planet to planet in the campaign of KOTOR 2. The
mod is a single file. It has the line `flight = true`, and kjk has everything else already. KOTOR
has the same mod in `samples/mods/free-flight-k1`. There are two of them because a mod belongs to
one game.

**How to turn it on**

1. Open **Mods** in the kjk launcher and click **Add**.
2. Choose the folder `samples/mods/free-flight-tsl`. kjk copies the mod into its library and adds it
   to the active profile.
3. Start a new game, or load a save. A save from before the mod works too.

The command `kjk mod add samples/mods/free-flight-tsl` does the same as the first two steps.

A game that was saved in space loads only while the mod is on. Before you remove the mod, land in
an area and save there.

**What the player can do**

- The party has the Ebon Hawk after Peragus, as in KOTOR 2. It is docked where the story has it, for
  example at the docks of Citadel Station.
- Go aboard, walk to the cockpit and press the use key at the pilot's seat.
- The keys "Swap to previous interaction" and "Swap to next interaction" choose where the ship goes.
  The key "Switch party leader" sets out. A docked ship has one choice, which is to take off.
- In space the player can choose the landing places of the nearest planet, the other places in the
  same star system, and the nearest other star systems. The ship flies fast to a place in the same
  star system, and it jumps to another star system. It cannot begin a jump close to a planet, so fly
  away from the planet first.
- The story goes on in the area where the ship lands.
- Leave the seat with the use key and walk about in the ship while it flies.
- The galaxy map still works as before.

The game makes an autosave after a launch, after the arrival in another star system or at another
planet, after docking and after a landing. The option "Autosave" turns these off together with the
autosaves in areas.

`docs/STAR-SYSTEMS.md` describes the flights in the section "Flights in a campaign", and
`docs/VEHICLES.md` has all keys of a ship. `samples/trials/README.md` has a trial of this
mod that runs without a window.
