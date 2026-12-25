# The template `records`

The template `records` makes a mod with changes to the game's tables. The example is a new dark side Force power. It looks and works like Force Shock, and it uses 10 Force points where Force Shock uses 20.

## The files

| File | What it does |
| --- | --- |
| `records/power.rec.toml` | The power's row in the game's table of powers. |
| `powers/power.toml` | How kjk casts the power. |
| `text/strings.toml` | The power's name and description. |

A record changes one row of a table or one file of the game, and it names only the fields that change. Other mods can change other fields of the same row. `kjk mod guide records 4` describes records for tables, items, characters, conversations and areas.

## What to change first

1. The name and the description in `text/strings.toml`.
2. The `level` in `powers/power.toml`. Level 2 is Force Lightning, and level 3 is Force Storm.
3. The number of Force points (`forcepoints`) in `records/power.rec.toml`.

The table of shapes in `kjk mod guide records 5` lists what each shape does. A shape has one effect, so a power with two effects needs a script.

## A power with two effects

An impact script is a script in the game's own language. The game runs it when the power is cast. kjk uses the shape and the script together, and the two ways to fight use them differently:

| | The shape alone | The shape and an impact script |
| --- | --- | --- |
| Jedi Academy combat | The shape finds the targets, shows the power and does the damage. | The shape finds the targets, shows the power, and pushes, lifts or holds them. The script does everything else: damage, healing and other effects. |
| Classic combat | kjk runs the script of the game's own power with the same shape and level. | Only the script runs. Nothing pushes, lifts or holds the target. |

So a script must do all of the damage and all of the healing, including the damage that the shape does without a script. Let the script stun an enemy that the shape pushes. The enemy then loses its turn in Classic combat too.

This example pushes the enemy, does 12 points of damage, stuns the enemy for 3 seconds, and heals the caster by 15 points. It needs four changes.

1. Write the script into the new file `override/my_mod_hit.nss`. A script's name has at most 16 characters, without `.nss`. kjk compiles the script when it loads the mod.

```nss
void main()
{
    // Every enemy that the power reached.
    object oEnemy = GetFirstObjectInShape(SHAPE_SPHERE, 5.0, GetSpellTargetLocation());
    while (GetIsObjectValid(oEnemy))
    {
        // The enemy learns who attacked it.
        SignalEvent(oEnemy, EventSpellCastAt(OBJECT_SELF, GetSpellId(), TRUE));
        ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectDamage(12, DAMAGE_TYPE_BLUDGEONING), oEnemy);
        ApplyEffectToObject(DURATION_TYPE_TEMPORARY, EffectStunned(), oEnemy, 3.0);
        ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectVisualEffect(VFX_IMP_FORCE_PUSH), oEnemy);
        oEnemy = GetNextObjectInShape(SHAPE_SPHERE, 5.0, GetSpellTargetLocation());
    }
    // The caster.
    ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectHeal(15), OBJECT_SELF);
    ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectVisualEffect(VFX_IMP_HEAL), OBJECT_SELF);
}
```

2. Name the script in `records/power.rec.toml`, in the table `[records.fields]`:

```toml
impactscript = "my_mod_hit"
```

3. Set the shape in `powers/power.toml` to `push`. Level 1 is Force Push, level 2 is Force Whirlwind, and level 3 is Force Wave.
4. Add `assets = true` under `[capabilities]` in `mod.toml`, because the mod now has a folder `override`.

For a power with a shape, `GetFirstObjectInShape` and `GetNextObjectInShape` go through the characters that the power reached. The radius in the script changes nothing. In Classic combat that is the target alone. `GetSpellTargetObject()` returns the target. It returns no valid object for level 3 of `push`, because that power has no single target.

## See the result

A Jedi or a Sith can pick the power at level-up. This command starts a test area with a character who knows the power, and casts it at an enemy. `MY_MOD` is the name of the power's row in `records/power.rec.toml`.

```sh
kjk mod try . --power MY_MOD
```
