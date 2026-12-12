# Progress — `152har` (Harbinger - Crew Quarters)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 5 |
| Active choreography assigned | 0 |
| `do_not_touch` | 5 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 152har (5 assignments, 0 warnings)` |

### Active assignments

No active assignments. This module is the post-combat debris of the crew quarters: broken and
deactivated droids around a Republic soldier corpse. Everyone is left to the engine.

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c00_drdprot | Protocol Droid (Broken) | `do_not_touch` | — | Non-humanoid broken protocol droid. |
| c01_drdastro | Utility Droid (Broken) | `do_not_touch` | — | Deactivated droid lying by the Republic soldier corpse. |
| c02_drdastro | Utility Droid (Broken) | `do_not_touch` | — | Deactivated droid next to the corpse datadpad. |
| c03_drdastro | Utility Droid (Broken) | `do_not_touch` | — | Deactivated droid near the soldier's body. |
| c04_g_assassindrd01 | Damaged Medical Droid | `do_not_touch` | — | Scripted combat droid; its animation owns it. |

## Flagged for Neon

- The three utility droids are tagged eligible but are deactivated corpses of the boarding
  fight; they stay `do_not_touch` rather than gain an idle fidget.
- One Republic soldier corpse (`p058_rsldcrps`) anchors the scene; the eligible droids around
  it were left dormant for the same reason.
