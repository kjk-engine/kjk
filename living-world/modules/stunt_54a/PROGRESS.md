# Progress — `stunt_54a` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 5 |
| Active choreography assigned | 5 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_54a (5 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_yoda` | Vandar | `casual_idle_variety` | subdued | Vandar is a Jedi master who stands gravely among the command staff as the Republic battle is lost. |
| `c01_dodonna` | Dodonna | `guard_watch` | tense | Admiral Dodonna keeps a tense watch at the battle screen, following the falling Republic line. |
| `c02_repoff1` | Republic Officer1 | `guard_watch` | focused | This Republic officer keeps a focused watch as the battle unfolds on the display. |
| `c03_repoff` | Republic Officer | `guard_watch` | focused | The other Republic officer stands a focused watch over the command center. |
| `c04_repsold1` | Republic Soldier1 | `guard_watch` | tense | The Republic soldier stands a tense watch at his post during the battle. |

## Flagged for Neon

- This module is a Republic command centre where the staff watch the battle on the Battle
  Screen and Endar Spire Screen. The four military characters (Dodonna, two officers, one
  soldier) are posted and monitoring, so they get `guard_watch` with two distinct tones
  (tense and focused) spread across the cluster.
- Vandar (`c00_yoda`) carries the Yoda body and gives the grave counsel "there is no escape
  for us now", but the command centre is not a quiet contemplative setting, so he gets
  `casual_idle_variety` with a subdued tone rather than `meditate`. Neon may prefer
  `meditate` if the scene reads as contemplative.
- The character name "Vandar" comes from the scene dump's name field even though the tag is
  "Yoda"; we kept the dump's name.
