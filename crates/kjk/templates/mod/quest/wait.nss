// Whether the player accepted the quest and has not finished it.
int StartingConditional()
{
    int nEntry = GetJournalEntry("{{BASE}}");
    return nEntry >= 10 && nEntry < 90;
}
