# Progress — `tar_m10ab` (Taris - Black Vulkar Base)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 30 |
| Active choreography assigned | 3 |
| `do_not_touch` | 27 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m10ab (30 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c18_vulkarmech03` | Vulkar Mechanic | `pair_conversation` | `lively` | Faces another mechanic 1.9 m away and trades Pazaak banter. |
| `c29_vulkarmech04` | Vulkar Mechanic | `pair_conversation` | `lively` | Faces the first mechanic and joins the shop talk. |
| `c28_vulkarmech00` | Vulkar Mechanic | `casual_idle_variety` | `casual` | Background crew standing by in the base. |

## Flagged for Neon

- The `c18`/`c29` pair face each other at 1.9 m, yet their sample lines address the player as
  the new lab tech. The pair idle reads as two mechanics chatting, which matches their facing.
  If the scene wants them to greet the player separately, individual idles may be better.
- The third mechanic (`c28`) is silent with no conversation and no nearby props, standing near
  a scripted guard. He is treated as background crew on a casual idle. If he should be working
  a machine, a `tinker_repair` beat would need a machine prop within reach.
- The Vulkar guards, gang members, lab techs, the scripted mechanics, the lab guard, the
  rusted droid, and the defense turrets are locked by scripts or non-humanoid, so they stay
  `do_not_touch`.