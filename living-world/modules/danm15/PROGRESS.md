# Progress — `danm15` (Dantooine - Ruins)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 5 |
| Active choreography assigned | 0 |
| `do_not_touch` | 5 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK danm15 (5 assignments, 0 warnings)` |

### Active assignments

No active assignments were made in this module.

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| — | — | — | — | — |

Every NPC is left to the engine. The four guardian droids are locked scripted or
non-humanoid. Nemo is a corpse lying beside his own remains, so he stays
`do_not_touch`; a body needs no idle behaviour.

## Flagged for Neon

- Nemo (`c03_dan15_corpse`) is flagged eligible by the tooling, but he is a corpse next
  to the placeable `p037_dan13_nemobody` (Nemo's remains, 0.39 m away). We left him
  `do_not_touch` on purpose. If Neon wants the corpse to interact with the remains
  prop, `inspect_prop` with that target would be the option to review.
