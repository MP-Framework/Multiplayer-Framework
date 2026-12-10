# INVENTORY

| hash | name | signature | status | notes |
|---|---|---|---|---|
| C1A5C0029BF076F3 | _INVENTORY_CREATE_ITEM_COLLECTION_WITH_FILTER | int _INVENTORY_CREATE_ITEM_COLLECTION_WITH_FILTER(int p0, Any p1, Any p2) | db | title+0x3e89d00 |
| 9BD7612F1564857B |  | slots `i` -> `q` |  | title+0x3e89d60 |
| 7AD89F2F8CBCEE1D | _INVENTORY_EQUIP_ITEM_WITH_GUID | int _INVENTORY_EQUIP_ITEM_WITH_GUID(int inventory, Any guid, bool equip, int p3) | untested | IDA 2026-12-08 (worker title+0x3EABAB0): args are inventory id, item guid pointer, equip (bool), int reason. It only equips or unequips an item the inventory already holds, and does nothing if the item is already in that state. Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x3E89DC0. Slots i q i i. The likeliest native to put a player's look on a ped: the item's guid (from INVENTORY_GET_GUID_FROM_ITEMID) by pointer. |
| 1CBF7518D855D957 |  | slots `i i q` -> `q` |  | title+0x3e89e30 |
| AAD84E6D43647EEB |  | slots `i i` -> `v` |  | title+0x3e89e90 |
| 8494376A48A2BF5C |  | slots `i i` -> `q` |  | title+0x3e89f00 |
| B16211843394CBCF |  | slots `i i q` -> `q` |  | title+0x3e89f60 |
| 3F096D50335764C0 |  | slots `i` -> `q` |  | title+0x3e89fc0 |
| 1D700EA3D8997483 |  | slots `i` -> `q` |  | title+0x3e8a020 |
| 3A4F8A203A40DC55 |  | slots `i q` -> `-` |  | title+0x3e8a080 |
| 60C53ABAFCC11B47 | INVENTORY_GET_CHILDREN_IN_SLOT_COUNT | int INVENTORY_GET_CHILDREN_IN_SLOT_COUNT(int p0, Any p1, int p2) | db | title+0x3e8a0d0 |
| 4DA0A53541FEDA8E | _INVENTORY_GET_INVENTORY_ITEM_EQUIPPED_IN_SLOT | bool _INVENTORY_GET_INVENTORY_ITEM_EQUIPPED_IN_SLOT(int inventory, Any p1, int slot, int p3, Any out) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x3E8A130. Slots i q i i q; the slot is likely a clothing category hash (as the item's +64). |
| 8F1FD60C134D4A0C |  | slots `i` -> `q` |  | title+0x3e8a1a0 |
| E7A37576779202C1 | INVENTORY_GET_GUID_FROM_ITEMID | bool INVENTORY_GET_GUID_FROM_ITEMID(int inventory, Any p1, int item, int p3, Any out) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x3E8A200. Slots i q i i q: an item hash to the item's guid. |
| 406BB357E4B54984 |  | slots `v` -> `q` |  | title+0x3e8a270 |
| 5C09919CEC2DCB5D | _INVENTORY_GET_INVENTORY_ID_FROM_PED | int _INVENTORY_GET_INVENTORY_ID_FROM_PED(Ped ped) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x3E8A2D0. The ped's inventory id, used by the other INVENTORY natives. In memory a look is this inventory: title+0x50AB0D0(ped handle) gives the inventory object, its item set for the character is *(inv + 112 + 8*slot) (slot = BYTE4 of *(title+0xA945280), 4 for the save's player); set +8 the item pointers, +16 u16 count; item +64 u32 category hash, +56 -> +8 u32 item hash, +68 bit 0 equipped. That read path was checked live (63 items, 9 equipped); tools/natives/probe_items.py reads it. Live 2026-12-08: 0xC0000003 for the save's player. |
| E4281958371DFEEC |  | slots `v` -> `q` |  | title+0x3e8a330 |
| 370F26D5ED02CF31 |  | slots `i i` -> `q` |  | title+0x3e8a390 |
| D4C7C4BB3265B7A0 | _INVENTORY_GET_INVENTORY_ITEM_CHILD | bool _INVENTORY_GET_INVENTORY_ITEM_CHILD(int p0, Any p1, int p2, Any p3) | db | title+0x3e8a3f0 |
| 966C9177B27F5C85 |  | slots `i` -> `q` |  | title+0x3e8a450 |
| 3B546F7668FF1710 | INVENTORY_GET_INVENTORY_ITEM | bool INVENTORY_GET_INVENTORY_ITEM(int inventory, Any p1, Any p2) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x3E8A4B0. Slots i q q (the database lists a fourth that is not read). Called by the scripts at load. |
| E31904351FEC1B2A |  | slots `i` -> `q` |  | title+0x3e8a510 |
| BEE0057C21BA7283 |  | slots `i i i` -> `q` |  | title+0x3e8a570 |
| 4FC0409EFDA5E4E0 | _INVENTORY_GET_FULL_INVENTORY_ITEM_DATA | Any _INVENTORY_GET_FULL_INVENTORY_ITEM_DATA(int p0, Any p1) | db | title+0x3e8a5d0 |
| 2C0326487D05DB3C | _INVENTORY_GET_ITEM_FROM_COLLECTION_INDEX | bool _INVENTORY_GET_ITEM_FROM_COLLECTION_INDEX(int p0, int p1, Any p2) | db | title+0x3e8a640 |
| 0AAC99DD4E228B5E |  | slots `i q` -> `q` |  | title+0x3e8a6a0 |
| F130826A5222E183 | _GET_ITEM_ROLE_MAX_LEVEL_COUNT | Any _GET_ITEM_ROLE_MAX_LEVEL_COUNT(int p0, int p1, int p2) | db | title+0x3e8a700 |
| FDC7DDEE3681F2DC | _INVENTORY_GET_INVENTORY_ITEM_COUNT_WITH_GUID | Any _INVENTORY_GET_INVENTORY_ITEM_COUNT_WITH_GUID(int p0, Any p1, bool p2) | db | title+0x3e8a760 |
| 0328E842CB0780BF |  | slots `i i i q` -> `q` |  | title+0x3e8a7c0 |
| 0368842118780FA2 | _INVENTORY_GET_INVENTORY_ITEM_COUNT_WITH_ITEMID | Any _INVENTORY_GET_INVENTORY_ITEM_COUNT_WITH_ITEMID(int p0, int p1, bool p2) | db | title+0x3e8a820 |
| CB42F8FF25FC62F2 |  | slots `i` -> `q` |  | title+0x3e8a880 |
| 5CC9FBE1A2B8EE20 |  | slots `i` -> `q` |  | title+0x3e8a8e0 |
| 816B3FF0E9A2B799 |  | slots `i q i` -> `q` |  | title+0x3e8a940 |
| D3DDBD29249CD056 |  | slots `i q` -> `-` |  | title+0x3e8a9a0 |
| E041D5177BD5F2F5 |  | slots `i i` -> `q` |  | title+0x3e8a9f0 |
| 223487AAD381956F |  | slots `i i i` -> `q` |  | title+0x3e8aa50 |
| 0B88DA9E042A8057 |  | slots `i i i q v` -> `q` |  | title+0x3e8aab0 |
| 59AA21A0E6CDE74E |  | slots `i` -> `q` |  | title+0x3e8ab20 |
| 5D62B2105F6B4819 |  | slots `-` -> `q` |  | title+0x3e8ab80 |
| 4C1CEDAD1A068D83 |  | slots `i` -> `q` |  | title+0x3e8abd0 |
| B565F6212F904127 |  | slots `i` -> `q` |  | title+0x3e8ac30 |
| DD3CEDB4D0457EDD |  | slots `i` -> `q` |  | title+0x3e8ac90 |
| DFD713058BEEB473 |  | slots `i` -> `q` |  | title+0x3e8acf0 |
| DF7F8024FCA558F1 |  | slots `i q` -> `q` |  | title+0x3e8ad50 |
| E34EDF9C15A49831 |  | slots `q q` -> `q` |  | title+0x3e8adb0 |
| 54BBBDF3456E23C5 |  | slots `i` -> `-` |  | title+0x3e8aed0 |
| EEE1A7927BDBDDFD |  | slots `i q i i q i` -> `q` |  | title+0x3e8af20 |
| 6B17F62D4AAF7658 |  | slots `i q` -> `q` |  | title+0x3e8afa0 |
| E6BD179ABD5D0CC5 | _INVENTORY_RELEASE_ITEM_COLLECTION | bool _INVENTORY_RELEASE_ITEM_COLLECTION(int p0) | db | title+0x3e8b060 |
| BDAD82FDFA0F51C5 |  | slots `i` -> `-` |  | title+0x3e8b0c0 |
| BA84388F35C64927 |  | slots `i q` -> `q` |  | title+0x3e8b110 |
| CF585BE8C3E5AD49 |  | slots `i i q` -> `q` |  | title+0x3e8b1d0 |
| B48FBC6D23CF4507 |  | slots `i i q` -> `q` |  | title+0x3e8b290 |
| DBEAF62AAB3C57DD |  | slots `i q` -> `q` |  | title+0x3e8b350 |
| 7974A009B6EC32E0 |  | slots `q q` -> `-` |  | title+0x3e8b410 |
| C18C6FA3D796192A |  | slots `i q` -> `q` |  | title+0x3e8b4d0 |
| E4325CEB0D8AC296 | _INVENTORY_SWAP_INVENTORY_ITEM | int _INVENTORY_SWAP_INVENTORY_ITEM(int p0, Any p1) | db | title+0x3e8b590 |
| 7145869C1D7EF209 |  | slots `i i q q q i q` -> `q` |  | title+0x3e8b650 |
| 516AB3462C14431D |  | slots `i i i q` -> `q` |  | title+0x3e8b6d0 |
| 3804B0766C7C3C45 |  | slots `i i i q` -> `q` |  | title+0x3e8b730 |
| 14CF9C31606769B5 |  | slots `i q` -> `q` |  | title+0x3e8b790 |
| 439300A7595560A9 | _INVENTORY_USE_MISSION_INVENTORY | bool _INVENTORY_USE_MISSION_INVENTORY(bool p0, Any p1, Any p2) | db | title+0x3e8b850 |
| 57630A15EAAA0AC4 |  | slots `i q` -> `q` |  | title+0x3e8b8b0 |
| DB7F6CAE1493F80E |  | slots `i q` -> `q` |  | title+0x3e8b970 |
| 8AE0D845F1506E70 |  | slots `v` -> `q` |  | title+0x3e8b9d0 |
| 89DB83537C66BE27 |  | slots `v v i i i i i v i` -> `q` |  | title+0x3e8ba30 |
| A827E8BD9BAD4E2C | _GET_DEFAULT_ITEM_SLOT_INFO | int _GET_DEFAULT_ITEM_SLOT_INFO(int p0, int p1, int p2) | db | title+0x3e8d4c0 |
| 90507B02466E01E9 | _INVENTORY_GET_INVENTORY_ITEM_FIT_SLOT | bool _INVENTORY_GET_INVENTORY_ITEM_FIT_SLOT(int p0, Any p1, int p2) | db | title+0x3e8d820 |
| 6F84BBD7653AC349 | _INVENTORY_GET_INVENTORY_ITEM_COMPATIBLE_SLOTS | bool _INVENTORY_GET_INVENTORY_ITEM_COMPATIBLE_SLOTS(int p0, Any p1, int p2) | db | title+0x3e8d8e0 |
| 1D895AB517F1AF41 | _GET_ITEM_SLOT_MAX_COUNT | int _GET_ITEM_SLOT_MAX_COUNT(int p0, int p1, int p2) | db | title+0x3e8d940 |
| CAF09BEC02BE2E2B | _SET_ITEM_PROMPT_INFO_REQUEST | void _SET_ITEM_PROMPT_INFO_REQUEST(Entity p0, Any p1) | db | title+0x3e909e0 |
| 3C5C1656AED113D2 |  | slots `q q i` -> `-` |  | title+0x3e90a40 |
| BBBABB267446647A |  | slots `v i` -> `q` |  | title+0x3e90ac0 |
| CB698BE5499AABE9 |  | slots `i` -> `-` |  | title+0x3e90b20 |
