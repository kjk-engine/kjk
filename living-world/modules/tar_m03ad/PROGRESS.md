# Progress — `tar_m03ad` (Taris - Lower City Apartments)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 7 |
| Active choreography assigned | 1 |
| `do_not_touch` | 6 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m03ad (7 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_matrik031` | Matrik | `casual_idle_variety` | tense | Matrik the nervous resident keeps watch over his private apartment and fears trouble with the Sith. |

## Flagged for Neon

- Matrik guards his private apartment and asks visitors to leave, but he is an unarmed
  resident rather than a posted guard, so he got the safe idle with a tense tone instead of
  `guard_watch`.
- The Vulkar Gang Boss and Enforcer stand face to face at 2.8 m, but both are locked by
  script routines, so no pair could be formed around them. The remaining NPCs are script-locked
  Black Vulkars and a non-humanoid sentry droid, all left to the engine.
