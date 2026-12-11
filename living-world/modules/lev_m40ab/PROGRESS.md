# Progress — `lev_m40ab` (Leviathan - Command Deck)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 31 |
| Active choreography assigned | 3 |
| `do_not_touch` | 28 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK lev_m40ab (31 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c28_g_darkjedi03` | Dark Jedi Master | `guard_watch` | focused | The Dark Jedi Master keeps a focused watch on the command deck beside a zone controller. |
| `c29_g_darkjedi03` | Dark Jedi Master | `guard_watch` | tense | The Dark Jedi Master stands a tense, lone watch on the command deck, alert to boarders. |
| `c30_g_darkjedi03` | Dark Jedi Master | `guard_watch` | tense | The Dark Jedi Master stands an alert watch on the command deck near the footlockers. |

## Flagged for Neon

- The three Dark Jedi Masters are Sith warriors posted as enforcers on the command deck,
  so they get `guard_watch` rather than `meditate`. They are Jedi, but they are armed and
  standing posted watches on an active warship, which reads as enforcers rather than
  contemplative monks. Each stands 7 to 16 metres from the others, so the three watches are
  isolated and no tone uniformity applies.
- The rest of the module is droids, scripted Sith guards, and scripted troopers, all left
  `do_not_touch` to the engine.
