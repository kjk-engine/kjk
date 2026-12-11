# Progress — `tar_m02af` (Taris - Hideout)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 1 |
| Active choreography assigned | 1 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m02af (1 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_carth` | Carth | `guard_watch` | focused | Carth stands watch at the hideout with a soldier's focused guard while the others wait inside. |

## Flagged for Neon

- Carth's military style cot stands 3.8 m away, beyond both the 2.5 m limit for `sit_relax`
  and the 3.5 m limit for `inspect_prop`, so he keeps `guard_watch` as the posted soldier he
  is in this scene.
