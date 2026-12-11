# Progress — `tat_m17ae` (Tatooine - Swoop Registration)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 8 |
| Active choreography assigned | 1 |
| `do_not_touch` | 7 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tat_m17ae (8 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c07_tat17_04race_01` | Track Coordinator | `merchant_attend` | lively | The Track Coordinator attends the swoop track post, greeting racers, organizing runs, and collecting the timing fee. |

## Flagged for Neon

- The Track Coordinator (`c07_tat17_04race_01`) is the only eligible NPC. He collects a
  20-credit timing fee for recreational runs and greets arriving swoop jockeys, so he gets
  `merchant_attend` with a lively tone to match his role organizing the track.
- The seven other NPCs are locked scripted: Motta the Hutt, Garm Totryl, Nico Senvi,
  Yuka Rill, Zoriis Bafka, Swoop Racer, and Swoop Groupie all run
  `ActionForceMoveToObject` and `ActionPlayAnimation` routines, so they stay
  `do_not_touch` and the filler handles them.