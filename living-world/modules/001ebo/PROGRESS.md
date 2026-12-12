# Progress — `001ebo` (Ebon Hawk - Interior)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 2 |
| Active choreography assigned | 1 |
| `do_not_touch` | 1 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 001ebo (2 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_hk50` | HK Protocol Droid | `inspect_prop` | focused | The HK-50 protocol droid stands beside a steam vent in the ship's crew quarters and periodically inspects it. |

## Flagged for Neon

- The HK Protocol Droid is a droid, but the scene dump records it with a humanoid rig, so it earned a prop preset (`inspect_prop` on the nearby steam vent) instead of staying `do_not_touch`.
- 3C-FD is [LOCK:SCRIPTED] (the repairable droid companion) and stays `do_not_touch`, left to the engine's scripted routines.
