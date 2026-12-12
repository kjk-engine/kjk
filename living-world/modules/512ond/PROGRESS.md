# Progress — `512ond` (Iziz - Western Square)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 26 |
| Active choreography assigned | 12 |
| `do_not_touch` | 14 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 512ond (26 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_can_bouncer` | Cantina Bouncer | `guard_watch` | `tense` | The cantina bouncer is a posted enforcer at the door, and he keeps watch because there have been many problems lately. |
| `c11_th_lead` | Rodian Mercenary | `guard_watch` | `tense` | The Rodian mercenary leads Dhagon Ghent's crew, and he keeps watch over the square where his thugs loiter. |
| `c03_thug_melee` | Thug{Hostile} | `casual_idle_variety` | `casual` | A thug of Dhagon Ghent loiters casually around the square where his boss works. |
| `c04_thug_melee` | Thug{Hostile} | `casual_idle_variety` | `subdued` | A thug of Dhagon Ghent loiters quietly around the square where his boss works. |
| `c05_thug_melee` | Thug{Hostile} | `casual_idle_variety` | `lively` | A thug of Dhagon Ghent loiters and trades chatter around the square where his boss works. |
| `c06_thug_gun` | Thug{Hostile} | `casual_idle_variety` | `casual` | An armed thug of Dhagon Ghent loiters casually around the square where his boss works. |
| `c07_thug_gun` | Thug{Hostile} | `casual_idle_variety` | `focused` | An armed thug of Dhagon Ghent loiters with a focused air around the square where his boss works. |
| `c08_thug_gun` | Thug{Hostile} | `casual_idle_variety` | `subdued` | An armed thug of Dhagon Ghent loiters quietly around the square where his boss works. |
| `c09_thug_grenade` | Thug Grenadier{Hostile} | `casual_idle_variety` | `casual` | A thug grenadier of Dhagon Ghent loiters casually around the square where his boss works. |
| `c10_thug_grenade` | Thug Grenadier{Hostile} | `casual_idle_variety` | `lively` | A thug grenadier of Dhagon Ghent loiters and trades chatter around the square where his boss works. |
| `c24_kavar` | Master Kavar | `meditate` | `subdued` | Master Kavar is a Jedi Master, and he meditates in the quiet, secluded part of the square. |
| `c25_talia` | Queen Talia | `casual_idle_variety` | `casual` | Queen Talia stands as a calm, regal figure in the secluded part of the square. |

## Flagged for Neon

- Master Kavar (`c24_kavar`) is a Jedi Master with no dialogue. I gave him `meditate` with a
  subdued tone, reasoning that he is a Jedi standing alone in the quiet, secluded room
  `512ondi` far from the main square. If the engine treats that room as a busy spot rather
  than a contemplative one, Neon may prefer `casual_idle_variety`.
- Queen Talia (`c25_talia`) has no dialogue, so her role is inferred from her name and the
  `n_talia` body. I gave her `casual_idle_variety` with a casual tone as a calm, regal figure.
  Neon should confirm what she actually does in this scene.
- Kavar and Talia stand about 9 m apart, which is beyond the 3.5 m pair limit, so they stay
  two separate figures rather than a `pair_conversation`.
- The eight rank-and-file thugs are loiterers rather than posted enforcers, so they received
  `casual_idle_variety` with varied tones. The cantina bouncer and the Rodian mercenary leader
  are posted enforcers and received `guard_watch`.
- Fourteen NPCs stay `do_not_touch`: one `[NON-HUMANOID]` droid (`c02_128`) and thirteen
  `[LOCK:SCRIPTED]` figures (the Dhagon thug, four Beast-rider thugs, three plain thugs, two
  commoners, two salvagers, and two more thugs).