# Progress — `kas_m24aa` (Kashyyyk - Upper Shadowlands)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 29 |
| Active choreography assigned | 4 |
| `do_not_touch` | 25 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK kas_m24aa (29 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c24_jolee` | Jolee | `meditate` | subdued | Jolee is a retired Jedi who has lived alone in the Shadowlands for years, and meditating in the quiet of his own home suits him. |
| `c01_kas24_pgener_01` | Guard | `guard_watch` | tense | The Czerka guard stands watch at his post beside the sonic device, wary of drawing the commander's anger. |
| `c19_kas24_pgener_01` | Guard | `guard_watch` | focused | This guard keeps a focused watch over the harvesting post, guarding the sonic device that holds off the tachs. |
| `c28_kas24_pgener_01` | Guard | `guard_watch` | casual | The guard keeps an easy watch at his post on the edge of the outpost, armed but unhurried. |

## Flagged for Neon

- Jolee (`c24_jolee`) could alternatively read as a host who attends to guests, since he
  invites the player to "pull up a stump". We chose `meditate` because he is a retired
  Jedi living alone in a quiet forest home, and the stump is not a placeable within range.
- The three Czerka guards all use `guard_watch` with deliberately different tones
  (tense, focused, casual). They stand 7 to 13 metres apart, so no crowd-uniformity risk.
