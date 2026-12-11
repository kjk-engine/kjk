# Progress — `kas_m22ab` (Kashyyyk - The Great Walkway)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 27 |
| Active choreography assigned | 5 |
| `do_not_touch` | 22 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 1 |
| Validator result | `OK kas_m22ab (27 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c07_kas22_czguard_01` | Czerka Guard | `trio_huddle` | tense | Reciprocal member of the patrol huddle with Captain Dehno and the second guard. |
| `c06_kas22_czguard_02` | Czerka Guard | `trio_huddle` | tense | Reciprocal member; stands 2.8 m from Dehno and 3.3 m from his fellow guard. |
| `c08_kas22_dehno_01` | Patrol Captain Dehno | `trio_huddle` | tense | Leads the huddle; the patrol cannot afford the incident with the fallen Wookiee. |
| `c05_kas22_wookg1_01` | Wookiee Guard | `guard_watch` | focused | Delivers Chieftain Freyyr's travel orders at the walkway post. |
| `c04_kas22_wookg2_01` | Wookiee Guard | `guard_watch` | tense | Barks at outsiders to stop at the boundary of Chuundar's domain. |

This is the first `trio_huddle` in the batch. The three Czerka stand within 2.7–3.3 m of
each other around a fallen Wookiee, each worried how the killing looks on their record. The
other 22 NPCs are turrets, damaged droids, kinrath, Mykal clones, and Dark Jedi locked by
script, so they stay `do_not_touch`.

## Flagged for Neon

- The trio huddle is the first of its kind in the batch. Captain Dehno and the guards are
  not all mutually facing (Dehno faces one guard, the other guard faces away), so Neon
  should confirm the huddle reads as a patrol cluster rather than three frozen figures.
