# Progress — `stunt_56a` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 12 |
| Active choreography assigned | 10 |
| `do_not_touch` | 2 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_56a (12 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_dodonna` | Dodonna | `guard_watch` | tense | Admiral Dodonna commands the Republic fleet with a tense overseer's watch. |
| `c01_vandar` | Vandar | `guard_watch` | lively | Vandar reports the battle's outcome to Dodonna with an energetic watch. |
| `c02_repoff1` | Republic Officer1 | `guard_watch` | focused | Stands a focused watch at his station on the bridge. |
| `c03_repoff2` | Republic Officer2 | `guard_watch` | tense | Keeps a tense watch during the battle. |
| `c04_repoff3` | Republic Officer3 | `guard_watch` | focused | Stands a focused watch near Admiral Dodonna. |
| `c05_repoff4` | Republic Officer4 | `guard_watch` | subdued | Keeps a subdued, quiet watch at his post. |
| `c06_jedicounf` | Jedi | `casual_idle_variety` | focused | The Jedi observes the battle with a focused, contemplative idle. |
| `c07_republicofficer01` | Republic Officer01 | `pair_conversation` | casual | Faces Republic Officer02 and carries on a casual conversation. |
| `c08_republicofficer02` | Republic Officer02 | `pair_conversation` | casual | Faces Republic Officer01 and carries on a casual conversation. |
| `c09_republicofficer03` | Republic Officer03 | `inspect_prop` | focused | Examines the Endar Spire screen from his post at the back of the bridge. |

## Flagged for Neon

- This is a battle-bridge stunt module. Vandar (`c01`) uses the Yoda body model and the name
  of a Jedi Master, but his dialogue is a Republic officer's battle report, so he is treated
  as a Republic officer with `guard_watch`; confidence is lower for that ambiguity.
- The six `guard_watch` NPCs form one compact cluster (all within 5 m), so their tones are
  spread across tense, focused, lively and subdued with no more than two sharing a tone.
- Republic Officer01 and Republic Officer02 face each other at 1.68 m and form the module's
  single `pair_conversation` pair.