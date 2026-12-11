# Progress — `manm28ac` (Manaan - Kolto Control)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 9 |
| Active choreography assigned | 2 |
| `do_not_touch` | 7 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm28ac (9 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_man28_sur3` | Kono Nolan | `pair_conversation` | `casual` | A survivor settled together with Sami in the control room, comparing notes on the player. |
| `c01_man28_sur4` | Sami | `pair_conversation` | `casual` | The survivor stands with Kono Nolan as the pair settles into the control room. |

## Flagged for Neon

- Sami stands 2.9 m from the useable computer panel the two survivors used to watch the
  player on the cameras. An `inspect_prop` panel-watching beat may suit Sami better than the
  pair, so Neon may want to split them.
- The survivors' pair is placed facing away from each other. The director tracks partner
  gaze, so the pair idle should orient them into the exchange.
- The seven insane Selkath are non-humanoid and stay `do_not_touch`.