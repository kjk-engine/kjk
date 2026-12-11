# Progress — `manm26aa` (Manaan - Ahto West)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 29 |
| Active choreography assigned | 11 |
| `do_not_touch` | 18 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm26aa (29 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c02_man26_gonto` | Gonto Yas | `inspect_prop` | focused | Gonto Yas studies the Pazaak Cards on his table, the props of the Pazaak Masters tournament he talks about. |
| `c10_man26_selbar` | Selkath Bartender | `casual_idle_variety` | casual | The Selkath Bartender tends his shop in the bar area, greeting customers in a casual merchant manner. |
| `c11_man26_selward` | Selkath Warden | `casual_idle_variety` | focused | The Selkath Warden keeps his post at the prison where Sunry's trial is held. |
| `c12_man26_sunry` | Sunry | `casual_idle_variety` | tense | Sunry waits in his cage for the murder trial and watches visitors with a tense, wary air. |
| `c13_man26_seljud5` | Judge Duula | `casual_idle_variety` | focused | Judge Duula presides over the trial from his seat, listening to the diplomats with focus. |
| `c14_man26_seljud2` | Judge Jhosa | `casual_idle_variety` | subdued | Judge Jhosa sits subdued and formal while the trial proceeds. |
| `c15_man26_seljud4` | Judge Kota | `casual_idle_variety` | subdued | Judge Kota presides quietly from the bench during the proceedings. |
| `c16_man26_seljud3` | Judge Naleshekan | `casual_idle_variety` | focused | Judge Naleshekan listens to the case with a focused, attentive air. |
| `c17_man26_seljud1` | Judge Shelkar | `casual_idle_variety` | casual | Judge Shelkar sits in a casual, relaxed manner at the trial, ready to answer the Arbiter's questions. |
| `c19_man26_repac` | Republic Diplomat | `casual_idle_variety` | focused | The Republic Diplomat presents the Republic's case to the Selkath court with a focused, measured manner. |
| `c20_man26_sithac` | Sith Diplomat | `casual_idle_variety` | tense | The Sith Diplomat argues the Republic's guilt in the trial with a tense, accusatory manner. |

## Flagged for Neon

- The five Selkath judges, the Selkath Bartender, and the Selkath Warden are non-humanoid, so
  they were given only `casual_idle_variety` under the prominent stationary non-humanoid
  exception (the judges organize the trial, the bartender keeps a shop, the warden keeps the
  prison post).
- Shaelas, another non-humanoid Selkath in the bar area, was left `do_not_touch` because he
  is neither a shopkeeper nor an organizer; he is a worried father asking about his missing
  daughter.
- The Republic Diplomat and the Sith Diplomat stand 4.8 m apart, too far for a
  `pair_conversation`, so both keep `casual_idle_variety` with contrasting tones.
