# Progress — `stunt_50a` (Untitled)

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
| Validator result | `OK stunt_50a (5 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_dodonna` | Dodonna | `guard_watch` | tense | The Republic commander keeps a tense overseer's watch while directing the battle from the bridge. |
| `c01_yoda` | Vandar | `inspect_prop` | focused | The Jedi Vandar examines the battle screen with a focused, contemplative air. |
| `c02_repsold1` | Republic Soldier1 | `guard_watch` | focused | Stands a focused, steady watch on the bridge. |
| `c03_repsold2` | Republic Soldier2 | `guard_watch` | tense | Keeps a tense watch while defending the bridge during the battle. |
| `c04_repsold3` | Republic Soldier3 | `guard_watch` | focused | Stands a focused watch at his post on the bridge. |

## Flagged for Neon

- This is a battle-bridge stunt module. Dodonna is a commanding officer rather than a
  posted guard, so `guard_watch` is used as the closest overseer preset.
- Vandar (`c01`) uses the Yoda body model but is named Vandar, a Jedi Master. He gets
  `inspect_prop` against the Battle Screen 1 at 1.76 m as an observing Jedi; confidence is
  lower because a Jedi would more likely sense the battle than examine a screen.
- The three Republic soldiers share `guard_watch`, but their tones are varied so no two
  within 5 m of each other carry the same preset and tone.