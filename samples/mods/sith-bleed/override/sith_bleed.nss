// Force Bleed, the impact script of the spells.2da row SITH_BLEED.
//
// The target makes a Fortitude save against the caster. A target that fails
// the save bleeds for 12 seconds. The bleeding is the poison.2da row
// SITH_BLEED, which deals 4 damage every second for 12 seconds. The
// effecticon.2da row SITH_BLEED shows on the target for the same 12 seconds.
//
// kjk compiles this script when it loads the mod. The compiler replaces
// ROW_POISON_SITH_BLEED and ROW_EFFECTICON_SITH_BLEED with the numbers the
// two rows get when the mods' rows are merged into the game's tables.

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
    ApplyEffectToObject(DURATION_TYPE_PERMANENT, EffectPoison(ROW_POISON_SITH_BLEED), oTarget);
    effect eBleeding = SetEffectIcon(EffectVisualEffect(VFX_PRO_AFFLICT), ROW_EFFECTICON_SITH_BLEED);
    ApplyEffectToObject(DURATION_TYPE_TEMPORARY, eBleeding, oTarget, SITH_BLEED_SECONDS);
}
