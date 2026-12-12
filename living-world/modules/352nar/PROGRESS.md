# Progress — `352nar` (Untitled)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 12 |
| Active choreography assigned | 11 |
| `do_not_touch` | 1 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 352nar (12 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_gand` | Gand | `guard_watch` | tense | The armed Gand stands tensely on watch while the Gand await Goto's pronouncement. |
| `c01_twinsun1` | Twin Suns 1 | `casual_idle_variety` | casual | Twin Suns 1 idles with a casual air during the corridor confrontation. |
| `c02_twinsun2` | Twin Suns 2 | `casual_idle_variety` | subdued | Twin Suns 2 idles with a subdued air beside her companion. |
| `c03_zhugbro` | Azanti Zhug | `casual_idle_variety` | tense | Azanti Zhug idles tensely, vowing to scour the galaxy for the Jedi. |
| `c04_hanharr` | Hanharr | `guard_watch` | tense | Hanharr stands tensely on watch, sensing something decayed about the Exile. |
| `c05_hk50` | HK-50 | `guard_watch` | focused | The HK-50 assassin droid watches with a focused stance, eager to serve Goto. |
| `c07_gand2` | Gand 2 | `guard_watch` | focused | The second Gand keeps a focused watch over the gathering. |
| `c08_gand2` | Gand 3 | `guard_watch` | subdued | The third Gand keeps a calm, subdued watch beside the other Gands. |
| `c09_g0t0temp` | G0-T0 (Temp) | `casual_idle_variety` | focused | G0-T0 proclaims that the Jedi who comes to Nar Shaddaa is not to be harmed. |
| `c10_hk50` | HK-50 | `guard_watch` | subdued | This HK-50 assassin droid keeps a subdued watch beside the other droids. |
| `c11_hk50` | HK-50 | `guard_watch` | lively | This HK-50 assassin droid watches with a lively, eager air. |

## Flagged for Neon

- This module is untitled and is a cutscene-style interlude with no placeables, so no prop-based
  presets (work console, tinker, sit, inspect) were available. Everything is guard watch or idle.
- The seven armed characters (three Gands, Hanharr, and three HK-50 assassin droids) all take
  `guard_watch` as posted enforcers. Their tones are spread across tense, focused, subdued, and
  lively so the two close clusters stay varied.
- The four unarmed characters (two Twin Suns, Azanti Zhug, and G0-T0's temporary body) take
  `casual_idle_variety` as scene characters with no business post, console, or seat.
- G0-T0's temporary body is a droid but carries the `[ELIGIBLE]` tag (a humanoid rig), so it is
  not held to the non-humanoid rule; it gets the safe idle default rather than a special preset.
- Gand 2 and Gand 3 have no dialogue but are armed enforcers, not corpses, so they stand watch.
- The locked G0-T0 (`c06_g0t0`, script-driven faction change) stays `do_not_touch`.
