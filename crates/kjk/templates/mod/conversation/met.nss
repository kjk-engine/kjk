// The conversation asks this script whether the line for an old friend may be
// the first one. The answer is yes when the character gave the gift before.
int StartingConditional()
{
    return GetLocalBoolean(OBJECT_SELF, 10);
}
