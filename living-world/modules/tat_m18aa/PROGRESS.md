# Progress — `tat_m18aa` (Tatooine - Dune Sea)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 14 |
| Active choreography assigned | 4 |
| `do_not_touch` | 10 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tat_m18aa (14 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_tat18_10wife_01` | Marlena Venn | `casual_idle_variety` | subdued | A settler's wife whose husband is trapped in the Dune Sea keeps a subdued, worried idle. |
| `c11_tat18_tusken09` | Sand People Warrior | `guard_watch` | tense | An armed enforcer of the Dune Sea keeps a tense watch over the sands. |
| `c12_tat18_tusken09` | Sand People Warrior | `guard_watch` | focused | An armed enforcer of the Dune Sea keeps a focused watch over the sands. |
| `c13_tat18_tusken09` | Sand People Warrior | `guard_watch` | tense | An armed enforcer of the Dune Sea keeps a tense watch over the sands. |

## Flagged for Neon

- Marlena Venn's husband Tanis is trapped by the K-X12 battle droids, so her idle uses a
  subdued, worried tone even though her lines to the player are chatty. Confidence is lower
  because she is a plain settler with no role-specific preset.
- The three Sand People Warriors stand more than 5 m apart from each other, so no crowd
  uniformity applies, but their tones are still varied (tense, focused, tense). They are
  hostile warriors whose only line is a combat trigger, so `guard_watch` is used as the
  closest armed-enforcer preset.
- The Mining Team Captain, the miners, Tanis Venn and the four K-X12 battle droids are all
  script-locked, and the two Elite Warriors are script-locked, so they stay `do_not_touch`.