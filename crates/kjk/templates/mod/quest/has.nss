// Whether the player has a medpac. The conversation shows the answer "Here it
// is." only then.
int StartingConditional()
{
    return GetIsObjectValid(GetItemPossessedBy(GetPCSpeaker(), "g_i_medeqpmnt01"));
}
