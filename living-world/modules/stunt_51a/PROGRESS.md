# Progress — `stunt_51a` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

The area resref is `stunt_endbridge`, so this is a staged version of the Endar Spire bridge.
Dodonna carries battle dialogue about the Sith fleet turning the tide, and a character named
"Vandar" stands on a Yoda rig.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 9 |
| Active choreography assigned | 7 |
| `do_not_touch` | 2 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_51a (9 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_dodonna` | Dodonna | `guard_watch` | `tense` | Admiral Dodonna keeps a tense watch over the bridge as the Sith fleet turns the tide of the battle. |
| `c01_yoda` | Vandar | `meditate` | `subdued` | The Jedi master Vandar holds a calm, contemplative presence on the bridge. |
| `c02_repoff1` | Republic Officer | `casual_idle_variety` | `focused` | A Republic officer stands attentive and focused at his station. |
| `c03_repoff2` | Republic Officer | `casual_idle_variety` | `tense` | A Republic officer stands a tense, alert watch during the battle. |
| `c05_repoff_extras` | Republic Officer | `work_console` | `focused` | A Republic officer works the Endar Spire battle screen two meters away. |
| `c06_repoff_extras2` | Republic Officer | `work_console` | `tense` | A Republic officer works the Endar Spire battle screen, alert to the turning battle. |
| `c07_repoff_comp` | Republic Officer | `casual_idle_variety` | `subdued` | A Republic officer stands a quiet, subdued watch on the bridge. |

The two `LOCK:SCRIPTED` soldiers (`c04_wc01`, `c08_wc02`) run MoveToObject scripts and stay
with the engine. No two NPCs face each other anywhere in the module, so no pairs were formed;
the idle officers each take a distinct tone.

## Flagged for Neon

- Dodonna is a commander, not a posted guard, but `guard_watch` is the closest preset for a
  commanding figure watching a battle. His battle screen sits 2.6 m away, just past the 2.5 m
  limit for `work_console`, so he could not work the console. If Neon prefers, he could take
  `inspect_prop` on the battle screen instead.
- Vandar stands on a Yoda rig and reads as a Jedi master, so he gets `meditate`. The brief
  ties that preset to a quiet setting, and this bridge is an active battle bridge, so it is a
  deliberate characterful choice; a visual check would confirm it.
- "Vandar" and Dodonna stand one meter apart but face away from each other, and Vandar carries
  no dialogue, so they were not paired. If Neon intends them to converse, they could become a
  `pair_conversation`.