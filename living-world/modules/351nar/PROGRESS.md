# Progress — `351nar` (Nar Shaddaa - Goto's Yacht)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 56 |
| Active choreography assigned | 15 |
| `do_not_touch` | 41 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 351nar (56 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_g0t0droids` | Sentry Droid Mark I{2} | `guard_watch` | tense | The Sentry Droid Mark I stands on watch in defense mode, guarding the yacht's entry hall. |
| `c01_g0t0droids` | Sentry Droid Mark I{1} | `guard_watch` | tense | The Sentry Droid Mark I keeps watch in defense mode beside the other sentry droid. |
| `c54_g0t0droid` | Damaged Utility Droid{Goto} | `injured_or_exhausted` | subdued | The badly damaged utility droid sits inert and waits for a reset program to be recovered. |
| `c20_g0t0droid` | Goto Guard Droid{Flamer} | `guard_watch` | focused | The Goto guard droid stands on watch in defense mode, attending to the corridor. |
| `c21_g0t0droid` | Goto Guard Droid{Shielded} | `guard_watch` | tense | The shielded Goto guard droid keeps a tense, ready watch over the yacht's interior. |
| `c22_g0t0droid` | Goto Guard Droid{Normal} | `guard_watch` | focused | The Goto guard droid stands on watch in defense mode with a focused posture. |
| `c17_g0t0droid` | Goto Guard Droid{Shielded} | `guard_watch` | focused | The shielded Goto guard droid keeps focused watch near the command console. |
| `c18_g0t0droid` | Goto Guard Droid{Flamer} | `guard_watch` | focused | The Goto guard droid stands on watch with a focused posture near the command console. |
| `c12_g0t0droid` | Goto Guard Droid{Flamer} | `guard_watch` | tense | The Goto guard droid keeps a tense, ready watch in defense mode. |
| `c14_g0t0droid` | Goto Guard Droid{Shielded} | `guard_watch` | focused | The shielded Goto guard droid stands on watch with a focused posture in the hallway. |
| `c15_g0t0droid` | Goto Guard Droid{Flamer} | `guard_watch` | focused | The Goto guard droid stands alone on watch in defense mode, attending to the room. |
| `c16_g0t0droid` | Goto Guard Droid{Shielded} | `guard_watch` | tense | The shielded Goto guard droid keeps a tense watch on its own in the yacht's interior. |
| `c13_g0t0droid` | Goto Guard Droid{Flamer} | `guard_watch` | focused | The Goto guard droid stands on watch with a focused posture near the maintenance droid. |
| `c43_g0t0droid` | Damaged Utility Droid{Goto} | `injured_or_exhausted` | subdued | The badly damaged utility droid sits inert and waits for its access codes to be recovered. |
| `c27_g0t0kevin` | Utility Droid{Goto} | `casual_idle_variety` | casual | The utility droid beeps and idles near the plasteel cylinder in a calm, working manner. |

## Flagged for Neon

- Every active NPC in this module is a droid. The brief warns that Goto's Yacht may end with
  few or zero active NPCs, but the decision sheet tags the Sentry Droid Mark I, the Goto Guard
  Droids, and the two damaged utility droids as [ELIGIBLE], so their rigs pass the humanoid
  check. They earn `guard_watch` or `injured_or_exhausted` rather than `do_not_touch`. If the
  rig check reads too loosely for these droids, drop them to `do_not_touch`.
- The two damaged utility droids (`c54_g0t0droid`, `c43_g0t0droid`) earn
  `injured_or_exhausted` because their dialogue says the droid "appears badly damaged" and it
  waits for a reset program or access codes.
- The utility droid (`c27_g0t0kevin`) earns `casual_idle_variety`. The plasteel cylinder
  beside it is 4.3 meters away, past the 3.5 meter `inspect_prop` reach.
- No pairs or trios were formed. No two eligible NPCs stand within 3.5 meters of each other.
  The closest eligible pair, `c12_g0t0droid` and `c14_g0t0droid`, are 4.9 meters apart.
- The 41 `do_not_touch` NPCs are the heavy guardian droids, defense turrets, maintenance
  droids, fire suppression units, the starboard and central commanders (all [NON-HUMANOID]),
  Goto's arrival hologram ([LOCK:HOLOGRAM]), and the five floating mines ([LOCK:SCRIPTED]).
