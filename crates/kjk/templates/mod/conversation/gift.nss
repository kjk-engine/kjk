// The conversation runs this script on the line with the gift. It adds
// 100 credits to the party, and it notes on the character that he made the gift.
void main()
{
    GiveGoldToCreature(GetPCSpeaker(), 100);
    // Number 10 of a character's notes means "has talked to the player" in
    // the game's own scripts too.
    SetLocalBoolean(OBJECT_SELF, 10, TRUE);
}
