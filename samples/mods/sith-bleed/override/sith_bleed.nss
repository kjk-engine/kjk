// Force Bleed, the impact script of the spells.2da row SITH_BLEED.
//
// The target makes a Fortitude save against the caster. A target that fails
// the save bleeds for 12 seconds. The bleeding is the poison.2da row
// SITH_BLEED, which deals 4 damage every second for 12 seconds. The
// effecticon.2da row SITH_BLEED shows on the target for the same 12 seconds.
//
// A Tier-1 mod cannot tell its script the number that a record row gets when
// the rows are merged. The two numbers below are the numbers the merge gives
// on a KOTOR 2 install with no other mod: poison.2da has 13 rows of its own
// and effecticon.2da has 114.

int SITH_BLEED_POISON = 13;
int SITH_BLEED_ICON = 114;
float SITH_BLEED_SECONDS = 12.0;

void main()
{
    object oTarget = GetSpellTargetObject();
    SignalEvent(oTarget, EventSpellCastAt(OBJECT_SELF, GetSpellId(), TRUE));

    // The save's difficulty is 10, plus half the caster's level, plus the
    // caster's Wisdom modifier.
    int nDC = 10 + GetHitDice(OBJECT_SELF) / 2 + GetAbilityModifier(ABILITY_WISDOM, OBJECT_SELF);
    if (FortitudeSave(oTarget, nDC, SAVING_THROW_TYPE_NONE, OBJECT_SELF) != 0)
    {
        return;
    }

    ApplyEffectToObject(DURATION_TYPE_INSTANT, EffectVisualEffect(VFX_PRO_DRAIN), oTarget);
    ApplyEffectToObject(DURATION_TYPE_PERMANENT, EffectPoison(SITH_BLEED_POISON), oTarget);
    effect eBleeding = SetEffectIcon(EffectVisualEffect(VFX_PRO_AFFLICT), SITH_BLEED_ICON);
    ApplyEffectToObject(DURATION_TYPE_TEMPORARY, eBleeding, oTarget, SITH_BLEED_SECONDS);
}
