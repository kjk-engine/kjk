// Whether the quest is finished. The conversation asks this first.
int StartingConditional()
{
    return GetJournalEntry("{{BASE}}") >= 90;
}
