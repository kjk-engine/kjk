# Progress — `tar_m02ab` (Taris - Upper City North)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 29 |
| Active choreography assigned | 3 |
| `do_not_touch` | 26 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m02ab (29 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c08_janice021 | Janice Nall | merchant_attend | casual | Janice Nall attends her droid and droid supply shop and greets customers. |
| c04_sithguard | Sith Guard | guard_watch | focused | An armed Sith Guard mans the post checking authorization for travel down to the Lower City. |
| c16_storet3m4 | T3-M4 | casual_idle_variety | focused | The T3-M4 droid stands quietly in Janice's droid shop between customers. |

## Flagged for Neon

- T3-M4 is a droid, but the scene dump marks his bipedal rig as humanoid, so the engine treats him as eligible for presets. He was given the safe idle default. The plasteel cylinders beside him are plain supply props, so inspect_prop was considered but not chosen because the droid has no clear inspection role.
- Janice Nall is 4.4 m from T3-M4, outside the 3.5 m pair range, so no conversation pair was formed between the shopkeeper and the droid.
- The Sith patrol, the Taris citizens, the three drunk men, the protocol droids, the incomplete droids, T3-H8, and Gorton Colu are all locked by scripts or are crowd listeners, so they stay do_not_touch.
