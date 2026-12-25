// Takes one medpac from the player, and adds 200 credits and 100 experience
// points.
void main()
{
    object oPlayer = GetPCSpeaker();
    object oMedpac = GetItemPossessedBy(oPlayer, "g_i_medeqpmnt01");
    int nCount = GetItemStackSize(oMedpac);
    if (nCount > 1)
    {
        SetItemStackSize(oMedpac, nCount - 1);
    }
    else
    {
        DestroyObject(oMedpac);
    }
    GiveGoldToCreature(oPlayer, 200);
    GiveXPToCreature(oPlayer, 100);
}
