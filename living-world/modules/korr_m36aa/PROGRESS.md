# Progress — `korr_m36aa` (Korriban - Valley of the Dark Lords)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 14 |
| Active choreography assigned | 3 |
| `do_not_touch` | 11 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK korr_m36aa (14 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c12_kor36_sithguard` | Sith Patrol | `guard_watch` | focused | The armed Sith Patrol guards the Valley of the Dark Lords and points travelers toward the tombs. |
| `c10_kor36_sithguard1` | Sith Guard | `guard_watch` | tense | A Sith Guard watches the valley path and warns visitors about the tuk'ata pack beasts. |
| `c11_kor36_sithguard1` | Sith Guard | `guard_watch` | casual | A second Sith Guard stands his post near the valley and repeats the tomb directions. |

## Flagged for Neon

- Nothing to flag. The three guards all share the same tomb-direction and tuk'ata dialogue, so
  their tones were varied to keep the cluster readable. The remaining 11 NPCs are archaeologists,
  students, and the duel participant locked by script routines and left to the engine.
