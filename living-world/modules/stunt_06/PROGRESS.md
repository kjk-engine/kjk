# Progress — `stunt_06` (m40ad)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

The area resref is `stunt_levbridge`, so this is a staged version of the Leviathan bridge.
Darth Malak carries a `scene_06` conversation whose sample lines are a report about the fall
of Taris addressed to "Lord Malak".

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 13 |
| Active choreography assigned | 9 |
| `do_not_touch` | 4 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_06 (13 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_admrlsaulkar` | Admiral Saul Karath | `guard_watch` | `focused` | The Dark Lord's admiral stands a focused watch on the Leviathan bridge. |
| `c01_darthmalak` | Darth Malak | `meditate` | `subdued` | Darth Malak holds a still, contemplative presence at the head of the bridge between the lines of his scene. |
| `c02_sithcommoner01` | Sith Commoner01 | `casual_idle_variety` | `casual` | A Sith commoner stands easy and relaxed among the bridge crew. |
| `c03_sithcommoner02` | Sith Commoner02 | `casual_idle_variety` | `focused` | A Sith commoner stands attentive and focused at his post. |
| `c05_extra01` | Extra01 | `pair_conversation` | `casual` | Faces a fellow crewman half a meter away, and the two chat quietly on the bridge. |
| `c06_extra2` | extra2 | `casual_idle_variety` | `subdued` | A lone Sith crewman stands a quiet, subdued watch. |
| `c07_extra3` | extra3 | `casual_idle_variety` | `tense` | A Sith crewman stands a tense, alert watch among the crew. |
| `c08_extra3` | extra3 | `pair_conversation` | `casual` | Faces a fellow crewman and answers him in a quiet exchange. |
| `c09_sithcommoner03` | Sith Commoner03 | `casual_idle_variety` | `lively` | A Sith commoner stands lively and animated among the crew. |

The four `LOCK:SCRIPTED` waypoint characters (`c04_wc01`, `c10_wc02`, `c11_wc03`, `c12_sit`)
stay with the engine. The five idle crew each take a distinct tone so the cluster stays varied.

## Flagged for Neon

- Darth Malak is given `meditate`, matching his treatment in `sta_m45ab`. He is a Sith lord
  on a bridge rather than a Jedi in a quiet setting, so this is a deliberate characterful
  choice for the contemplative Dark Lord; a visual check would confirm the pose reads well.
- Darth Malak and Admiral Saul Karath stand 2.8 m apart but face away from each other, and
  Karath carries no conversation, so they were not paired. Malak's `scene_06` report is
  addressed to him from another party, not from Karath. If Neon intends the two to converse on
  the bridge, they could be turned into a `pair_conversation`.