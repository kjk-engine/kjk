# Progress — `650dan` (Dantooine - Rebuilt Jedi Enclave)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 3 |
| Active choreography assigned | 3 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 650dan (3 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_vrook` | Master Vrook | `meditate` | focused | Sits in deep contemplation in the rebuilt enclave, listening through the Force. |
| `c01_zezkaiell` | Master Zez-Kai Ell | `meditate` | subdued | Meditates quietly in the contemplative enclave, feeling the visitor's arrival. |
| `c02_kavar` | Master Kavar | `meditate` | casual | Rests in calm meditation in the enclave, at ease while the Force carries word of the player. |

Every NPC in this module is active. The three Jedi Masters each meditate with a distinct tone,
which suits the quiet, contemplative rebuilt enclave.

## Flagged for Neon

- All three masters share the same dialogue sample, and its first line reads "[This master is
  dead... drained of life. His body is worse than lifeless, it's like an absence in the Force.]"
  That line sits next to the invisible `Jedi Master{Talk Trigger}` placeable and sounds like an
  examination string for a dead master, but the other two lines are living Force-sensing
  dialogue. I treated the masters as alive and gave them `meditate`; the dead-master line is
  worth a look.
- No trio huddle was formed. Master Zez-Kai Ell stands 4.78 m from Master Kavar, outside the
  3.5 m trio radius, and all three masters face away from each other.
