# Progress — `950cor` (Ebon Hawk - Interior)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 5 |
| Active choreography assigned | 4 |
| `do_not_touch` | 1 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 950cor (5 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_jedimaster3` | Master Kavar | `meditate` | subdued | Meditates quietly in the Ebon Hawk's cabin. |
| `c02_jedimaster1` | Master Vash | `meditate` | focused | Meditates in deep contemplation aboard the ship. |
| `c03_jedimaster2` | Master Vrook | `meditate` | subdued | Meditates quietly in the ship's cabin. |
| `c04_jedimaster4` | Master Zez-Kai Ell | `meditate` | focused | Meditates in the Ebon Hawk's interior. |

## Flagged for Neon

- Atris is [LOCK:SCRIPTED] and runs a faction-change routine, so she stays `do_not_touch`.
- No pairs were formed. The closest pair of Masters, Kavar and Vash, stands 3.9 m apart,
  which is beyond the 3.5 m pair radius, and every Master faces away from its neighbours.
- The four Jedi Masters meditate with alternating subdued and focused tones, which keeps
  every five-metre neighbourhood free of shared tones.
