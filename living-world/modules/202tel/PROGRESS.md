# Progress — `202tel` (Citadel Station - Entertainment)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 18 |
| Active choreography assigned | 9 |
| `do_not_touch` | 9 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 202tel (18 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c11_guard_standing` | TSF Officer{Standing Female} | `guard_watch` | tense | Keeps watch at her reception post and worries about the fuel shortage from Peragus. |
| `c01_202_tsf2` | TSF Officer{2} | `guard_watch` | subdued | Stands armed watch at her reception post and laments that the TSF cannot handle the station alone. |
| `c03_202_gren` | Lieutenant Grenn | `guard_watch` | focused | Stands watch over the reception hall as the Republic officer directing station administration. |
| `c04_202_tsf1` | TSF Officer{1} | `guard_watch` | tense | Stands armed watch at his reception post and frets that the Republic ship never arrived. |
| `c02_202_rep_off` | Republic Officer | `guard_watch` | casual | Stands watch alone in the lower-level corridor of the entertainment module. |
| `c05_dendis` | Dendis Dobo | `merchant_attend` | casual | Attends his market stall and offers to buy or sell goods to anyone who stops by. |
| `c06_samhan` | Samhan Dobo | `merchant_attend` | tense | Attends his delivery desk after his detention and bristles at the setback to his operation. |
| `c13_merc01` | Mercenary{Rifle} | `guard_watch` | tense | Stands watch beside the frightened Sullustan he helps intimidate. |
| `c14_merc01` | Mercenary{Blasters} | `guard_watch` | tense | Stands watch beside his partner over the same frightened Sullustan. |

The nine `do_not_touch` NPCs are the scripted Telosian citizens (c07, c17, c16, c15), the
scripted TSF officers (c10, c09, c08), the scripted Sullustan (c12), and the non-humanoid
TSF protocol droid (c00).

## Flagged for Neon

- Samhan Dobo's dialogue says "with me in this cage", so he may be standing inside a force
  cage. `merchant_attend` still fits his delivery desk, but the cage context is worth a look.
- The two mercenaries deliberately share `guard_watch` with a `tense` tone because they stand
  watch together over the Sullustan they intimidate. Two NPCs share the preset and tone, which
  is below the crowd-uniformity threshold of four.
- The Republic officer c02_202_rep_off has no dialogue samples, so `guard_watch` is a judgment
  call from his template and uniform. Confidence is set to 0.65.
- No pairs were formed. The three reception officers all face away from each other, and the two
  mercenaries face the Sullustan rather than each other, so no facing pair qualified.
