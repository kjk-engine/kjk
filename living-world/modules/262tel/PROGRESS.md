# Progress — `262tel` (Telos - Secret Academy)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 7 |
| Active choreography assigned | 6 |
| `do_not_touch` | 1 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 262tel (7 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_sister5` | Handmaiden Sister 5 | `guard_watch` | focused | Sister 5 stands watch over the academy halls as a disciplined sentinel. |
| `c01_atris` | Atris | `meditate` | subdued | Atris, the Jedi Master of the academy, meditates in the quiet contemplative halls. |
| `c02_sister1` | Handmaiden Sister 1 | `guard_watch` | tense | Sister 1 keeps watch near the entrance, tense at the Exile's return. |
| `c03_sister2` | Handmaiden Sister 2 | `guard_watch` | subdued | Sister 2 stands watch in the chamber with a calm, watchful stance. |
| `c05_sister3` | Handmaiden Sister 3 | `pair_conversation` | subdued | Sister 3 speaks quietly with Sister 4, the two sisters facing each other. |
| `c06_sister4` | Handmaiden Sister 4 | `pair_conversation` | subdued | Sister 4 answers Sister 3 in a quiet exchange between the facing sisters. |

## Flagged for Neon

- The neutral Handmaiden (`c04_handmaiden`) is `[LOCK:SCRIPTED]` and stays `do_not_touch`; the engine drives its movement and faction change.
- Handmaiden Sisters 3 and 4 are listed as different factions but face each other at 1.6 m and share the same dialogue, so the validator accepts them as a `pair_conversation`. Worth a second look if the pair reads oddly in game.
- The three remaining sisters are armed sentinels in separate rooms, so each gets `guard_watch` with a distinct tone to avoid a crowd-uniformity warning.
