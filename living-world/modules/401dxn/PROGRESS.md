# Progress — `401dxn` (Dxun - Jungle Landing)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 30 |
| Active choreography assigned | 3 |
| `do_not_touch` | 27 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 401dxn (30 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c22_dezanti` | Dezanti Zhug | `casual_idle_variety` | casual | Dezanti Zhug, the Duros, stands easy in the jungle landing and talks about the chase and the battle above. |
| `c23_duros_bh` | Duros Bounty Hunter | `casual_idle_variety` | focused | The Duros bounty hunter stands ready with a focused posture in the jungle landing. |
| `c24_duros_bh` | Duros Bounty Hunter | `casual_idle_variety` | tense | The Duros bounty hunter keeps a tense, watchful posture in the hostile jungle landing. |

## Flagged for Neon

- This module is almost entirely non-humanoid, as the brief predicted. The fifteen Cannoks,
  the three scene Cannoks, the five Maalraas, the three Remote Droids, and the Young Boma are
  all [NON-HUMANOID] and stay `do_not_touch`. Only the three Duros are eligible.
- The three Duros (Dezanti Zhug and the two Duros Bounty Hunters) are armed, but they are not
  posted guards or soldiers, so they earn `casual_idle_variety` with varied tones rather than
  `guard_watch`. If the bounty hunters read as posted enforcers in play, move them to
  `guard_watch`.
- No pairs or trios were formed. The three Duros stand more than five meters apart, so each
  is on its own in the jungle landing.
