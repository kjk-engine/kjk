# Progress — `manm26ab` (Manaan - Ahto East)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 39 |
| Active choreography assigned | 5 |
| `do_not_touch` | 34 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm26ab (39 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c04_man26_merc2` | Mercenary | `casual_idle_variety` | focused | The mercenary has just hired on with the Sith and is busy getting ready to report to their embassy. |
| `c25_man26_yortal` | Yortal Ixlis | `casual_idle_variety` | casual | Yortal Ixlis attends his shop in Ahto East and welcomes visitors who come to buy. |
| `c34_man27_zeena` | Zeena | `casual_idle_variety` | lively | Zeena the swoop racer sizes up every spacer and cheers for anyone who wins races. |
| `c36_vek` | Vek | `casual_idle_variety` | tense | Vek the strained businessman watches the swoop races as a diversion and turns aside blustering threats. |
| `c37_man26_sithbuy` | Sith Soldier | `casual_idle_variety` | tense | The Sith soldier browses Yortal Ixlis's shop and grumbles about the price of swoop armor plating. |

## Flagged for Neon

- Yortal Ixlis is tagged [NON-HUMANOID] (an Ithorian), but he is the prominent stationary
  shopkeeper of Ahto East, so he was given `casual_idle_variety` under the brief's
  shopkeeper/organizer exception. Worth a second look in the vision pass.
- The Sith Soldier (c37) stands face to face with Yortal Ixlis at 3.9 m, but Yortal is
  non-humanoid and cannot take `pair_conversation`, so the customer was left on a plain idle.
- The Sith Negotiator stands 1.1 m from the mercenary and faces him, but he is locked by a
  script routine, so the mercenary could not be paired with him.
