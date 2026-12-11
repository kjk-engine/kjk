# Progress — `manm26mg` (Manaan - Swoop Track)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 3 |
| Active choreography assigned | 3 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm26mg (3 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_repoff` | Republic Officer | `guard_watch` | `focused` | A Republic Officer stands a focused watch over the Swoop Track, keeping an eye on the racers and the post. |
| `c01_repoff` | Republic Officer | `guard_watch` | `tense` | A Republic Officer holds a tense guard post at the Swoop Track, alert to whatever runs past. |
| `c02_repoff` | Republic Officer | `guard_watch` | `casual` | A Republic Officer keeps a relaxed, casual watch at the Swoop Track post. |

All three officers are eligible and stand within three meters of one another, but none face
the others, so they read as posted officials watching outward rather than a huddle. Each
takes a distinct tone so the cluster stays varied.

## Flagged for Neon

- The three Republic Officers are unarmed. I read them as posted enforcers and gave them
  `guard_watch`. If they are really leisure officials rather than posted guards, `casual_idle_variety`
  would be the softer fit; a visual check would settle it.