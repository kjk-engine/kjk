// The conversation runs this script on its last line. It opens the shop, and
// the player sees the goods when the conversation is over.
void main()
{
    // The first visit makes the shop. Every later visit opens the same one, so
    // an item that the player bought stays sold.
    object oShop = GetObjectByTag("{{BASE}}_shop");
    if (!GetIsObjectValid(oShop)) {
        oShop = CreateObject(OBJECT_TYPE_STORE, "{{BASE}}_shop", GetLocation(OBJECT_SELF));
    }
    OpenStore(oShop, GetPCSpeaker());
}
