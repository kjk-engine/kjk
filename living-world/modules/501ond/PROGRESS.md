# Progress — `501ond` (Onderon - Iziz Spaceport)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 18 |
| Active choreography assigned | 7 |
| `do_not_touch` | 11 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 501ond (18 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_margar` | Margar Abin | `merchant_attend` | lively | Attends his weapons stall and hawks a special sale to weak-looking travelers. |
| `c04_cp_guard` | Checkpoint Guard | `guard_watch` | subdued | Stands watch over the closed checkpoint, bored with the formality of the job. |
| `c05_ond_soldier` | Onderon Soldier | `guard_watch` | focused | Stands watch near the checkpoint while working the murder investigation. |
| `c15_ond_soldier` | Onderon Soldier | `guard_watch` | tense | Stands watch alone near the market district with the same investigation on his mind. |
| `c02_port_master` | Port Master | `merchant_attend` | subdued | Attends the spaceport's business post and laments how the blockade hurt everyone's profits. |
| `c16_talia` | Queen Talia | `pair_conversation` | tense | Confers with Master Kavar as they walk, heated that the Republic ship attacked first. |
| `c17_kavar` | Master Kavar | `pair_conversation` | tense | Walks beside Queen Talia and hears her account of the Republic attack. |

The 11 `do_not_touch` NPCs are the scripted dock worker (c00), the scripted beast rider
(c03), the three tame Bomans and the Cannok (c06, c07, c08, c14), and the five scripted Iziz
citizens (c09, c10, c11, c12, c13).

## Flagged for Neon

- Queen Talia and Master Kavar face the same direction (-79°) and walk side by side rather
  than facing each other. The pair still reads as two leaders conferring on the move, but the
  sheet lists them as facing away, so the pairing is a judgment call. Confidence is 0.75.
- Talia's first dialogue line is a cutscene stage direction ("Kavar and Talia are walking in
  the throne room. Fade in"), so this instance may be tied to a scripted walk. The pair is
  worth a look in motion.
- The two Onderon soldiers c05 and c15 share identical dialogue lines, which reads as
  duplicate filler talk in the original module. They stand far apart, so no crowd issue.
- The Port Master's `merchant_attend` is a judgment call. He is an armed administrator
  tending the spaceport's business post, so he attends a post rather than standing guard.
  Confidence is set to 0.7.
