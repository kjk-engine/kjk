# Progress — `tar_m05ab` (Taris - Upper Sewers)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 14 |
| Active choreography assigned | 2 |
| `do_not_touch` | 12 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m05ab (14 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c06_tar05_vulkar` | Vulkar Guard | `guard_watch` | tense | An armed enforcer keeps a tense watch over his post in the Upper Sewers. |
| `c07_tar05_vulkar` | Vulkar Guard | `guard_watch` | focused | An armed enforcer keeps a focused watch beside his fellow guard. |

## Flagged for Neon

- The two Vulkar Guards stand 2.58 m apart but both face the same direction (90°), so they
  are not a facing pair and each gets an individual `guard_watch` with a different tone.
- Every other NPC in the module is either non-humanoid (Rakghouls, Gamorreans, the Rancor)
  or script-locked (Gamorrean raiders, the malfunctioning droid), so they stay
  `do_not_touch`.