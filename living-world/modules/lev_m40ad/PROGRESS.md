# Progress — `lev_m40ad` (Leviathan - Bridge)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 12 |
| Active choreography assigned | 5 |
| `do_not_touch` | 7 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK lev_m40ad (12 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c07_g_sithtroop02 | Sith Elite Trooper | guard_watch | tense | An armed Sith elite trooper stands guard on a deck of the Leviathan under combat conditions. |
| c08_g_sithtroop02 | Sith Elite Trooper | guard_watch | focused | An armed Sith elite trooper keeps watch on the deck during the boarding. |
| c09_g_sithtroop02 | Sith Elite Trooper | guard_watch | tense | An armed Sith elite trooper stands guard in a corridor of the Leviathan. |
| c10_g_sithtroop02 | Sith Elite Trooper | guard_watch | subdued | An armed Sith elite trooper holds a quiet post on the deck. |
| c11_g_sithtroop02 | Sith Elite Trooper | guard_watch | focused | An armed Sith elite trooper keeps watch near the ship's zone controller. |

## Flagged for Neon

- Admiral Karath, the two Saul guards, and the two Dark Jedi are scripted (the boarding scene), so they stay do_not_touch.
- The zone controllers sit 4.2 m and 4.4 m from the troopers, outside the 2.5 m range for work_console, so no prop presets were used.
