# Progress — `end_m01aa` (Endar Spire - Command Module)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 26 |
| Active choreography assigned | 5 |
| `do_not_touch` | 21 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK end_m01aa (26 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_carth` | Carth | `guard_watch` | `tense` | Carth Onasi stands alert in the command module as Sith boarders press in. |
| `c02_end_darkjedi01` | Sith Apprentice | `pair_conversation` | `tense` | The Sith Apprentice and the Jedi face each other 1.6 m apart, both armed, in a standoff. |
| `c03_end_jedi01` | Jedi | `pair_conversation` | `tense` | The Jedi holds the 1.6 m armed standoff facing the Sith Apprentice. |
| `c22_end_gensith` | Sith Soldier | `guard_watch` | `tense` | This Sith soldier holds the captured command section armed. |
| `c23_end_gensith` | Sith Soldier | `guard_watch` | `tense` | The second Sith soldier holds the section near a footlocker and a fallen Republic soldier. |

## Flagged for Neon

- The `c02`/`c03` pair is a posed duel: two silent armed opponents facing each other. I used
  `pair_conversation` with a tense tone as the standoff idle. If the engine reads that as a
  friendly chat, Neon may want a dedicated duel or standoff beat instead.
- Carth is unarmed in this module (`armed=false`) yet gets `guard_watch` because he is a
  fighting companion. The engine may want to arm him or give him a different beat.
- The second Sith soldier (`c23`) stands 1.4 m from a useable footlocker. I kept it on
  `guard_watch` rather than `inspect_prop` so the boarding pair stays coherent.