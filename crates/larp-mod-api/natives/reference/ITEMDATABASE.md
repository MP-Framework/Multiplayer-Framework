# ITEMDATABASE

| hash | name | signature | status | notes |
|---|---|---|---|---|
| A88BD51A7A9006D3 | _ITEMDATABASE_CAN_EQUIP_ITEM_ON_CATEGORY | bool _ITEMDATABASE_CAN_EQUIP_ITEM_ON_CATEGORY(int p0, int item, int category, int p3) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x3E8C930. Slots i i i i: whether an item goes in a clothing category (1472235420 is the whole-outfit slot). |
| 65186BF78E105866 | _ITEMDATABASE_CREATE_ITEM_COLLECTION | int _ITEMDATABASE_CREATE_ITEM_COLLECTION(Any p0, Any p1, Any p2, Any p3, Any p4, Any p5, Any p6, bool p7, Any p8, int p9, int p10) | db | title+0x3e8c990 |
| 3B4847F6025E2FB2 |  | slots `i v q i` -> `q` |  | title+0x3e8ca20 |
| A52A97A900A04A9F | _ITEMDATABASE_DOES_ITEM_HAVE_TAG | bool _ITEMDATABASE_DOES_ITEM_HAVE_TAG(int p0, int p1, int p2) | db | title+0x3e8ca90 |
| D60FBEFE15804600 |  | slots `i i i` -> `q` |  | title+0x3e8caf0 |
| 0307BB72CAD44418 |  | slots `i q i` -> `q` |  | title+0x3e8cb50 |
| 229BB694EDE2DFFA | _ITEMDATABASE_FILLOUT_AWARD_ITEM_INFO | bool _ITEMDATABASE_FILLOUT_AWARD_ITEM_INFO(int p0, int p1, Any p2, int p3) | db | title+0x3e8cbb0 |
| 35D6BF6472FD66B7 | _ITEMDATABASE_FILLOUT_AWARD_UNLOCK_FLAG | bool _ITEMDATABASE_FILLOUT_AWARD_UNLOCK_FLAG(int p0, int p1, Any p2, int p3) | db | title+0x3e8cc10 |
| C8D72D9C8B3C4EF6 | _ITEMDATABASE_FILLOUT_BUNDLE_UI_DATA | Any _ITEMDATABASE_FILLOUT_BUNDLE_UI_DATA(int p0, Any p1, int p2) | db | title+0x3e8cc70 |
| 8985F65D4AD1DF09 | _ITEMDATABASE_FILLOUT_BUY_AWARD_ACQUIRE_COSTS | bool _ITEMDATABASE_FILLOUT_BUY_AWARD_ACQUIRE_COSTS(int p0, Any p1, int p2) | db | title+0x3e8ccd0 |
| 3ACEE1955E2D7A53 |  | slots `i q i` -> `q` |  | title+0x3e8cd30 |
| 319E2840072F6107 | _ITEMDATABASE_FILLOUT_BUY_AWARD_UI_DATA | bool _ITEMDATABASE_FILLOUT_BUY_AWARD_UI_DATA(int p0, Any p1, int p2) | db | title+0x3e8cd90 |
| D802E54030D2C9F2 | ITEMDATABASE_FILLOUT_ITEM_EFFECT_ID_INFO | bool ITEMDATABASE_FILLOUT_ITEM_EFFECT_ID_INFO(int p0, Any p1, int p2) | db | title+0x3e8cdf0 |
| 82CBE33BD59EF411 | ITEMDATABASE_FILLOUT_ITEM_BY_NAME | bool ITEMDATABASE_FILLOUT_ITEM_BY_NAME(int p0, Any p1, int p2) | db | title+0x3e8ce50 |
| 23AA44196C86419F | _ITEMDATABASE_FILLOUT_ITEM_EFFECT_IDS | bool _ITEMDATABASE_FILLOUT_ITEM_EFFECT_IDS(int p0, Any p1, int p2) | db | title+0x3e8ceb0 |
| 4023EC4D016F5443 | ITEMDATABASE_FILLOUT_ITEM_INFO | bool ITEMDATABASE_FILLOUT_ITEM_INFO(int p0, Any p1, int p2) | db | title+0x3e8cf10 |
| 2398539F4790833D | _ITEMDATABASE_FILLOUT_UI_DATA | Any _ITEMDATABASE_FILLOUT_UI_DATA(int p0, Any p1, int p2) | db | title+0x3e8cf70 |
| 985DA88A988D57C3 | _ITEMDATABASE_GET_ACQUIRE_COST | bool _ITEMDATABASE_GET_ACQUIRE_COST(int p0, int p1, Any p2, int p3, int p4) | db | title+0x3e8cfd0 |
| 6D2FBEBBFE02252C | _ITEMDATABASE_GET_ACQUIRE_COSTS_COUNT | Any _ITEMDATABASE_GET_ACQUIRE_COSTS_COUNT(int p0, int p1) | db | title+0x3e8d040 |
| 86A6E89EC0556D75 | _ITEMDATABASE_GET_AWARD_ITEM_COUNT | Any _ITEMDATABASE_GET_AWARD_ITEM_COUNT(int p0, int p1) | db | title+0x3e8d0a0 |
| 8F4C0D000EAB7E44 |  | slots `i i i` -> `q` |  | title+0x3e8d100 |
| CBAAABFE40F0766F |  | slots `i i` -> `q` |  | title+0x3e8d160 |
| 47B8464CA68E127D |  | slots `i q i` -> `q` |  | title+0x3e8d1c0 |
| 5C7B18AA17E2FC87 | _ITEMDATABASE_GET_AWARD_COST_MODIFIERS | bool _ITEMDATABASE_GET_AWARD_COST_MODIFIERS(int p0, Any p1, int p2) | db | title+0x3e8d220 |
| 386C7DC8B7DD631F | _ITEMDATABASE_GET_AWARD_UNLOCK_FLAG_COUNT | Any _ITEMDATABASE_GET_AWARD_UNLOCK_FLAG_COUNT(int p0, int p1) | db | title+0x3e8d280 |
| 40078091C5F49985 | _ITEMDATABASE_GET_BUNDLE_ACQUIRE_COST | bool _ITEMDATABASE_GET_BUNDLE_ACQUIRE_COST(int p0, int p1, Any p2, int p3) | db | title+0x3e8d2e0 |
| 96D4162485CA58D5 | _ITEMDATABASE_GET_BUNDLE_ACQUIRE_COSTS_COUNT | Any _ITEMDATABASE_GET_BUNDLE_ACQUIRE_COSTS_COUNT(int p0, int p1) | db | title+0x3e8d340 |
| CD3C022E858E82B5 |  | slots `i q i` -> `q` |  | title+0x3e8d3a0 |
| A3D6688E35566E81 |  | slots `i i q i` -> `q` |  | title+0x3e8d400 |
| 3FBA615FA8BDD24A |  | slots `i q i` -> `q` |  | title+0x3e8d460 |
| 403064B9D68F2E29 | _ITEMDATABASE_GET_FITS_SLOT_COUNT | Any _ITEMDATABASE_GET_FITS_SLOT_COUNT(int p0, int p1) | db | title+0x3e8d520 |
| 9312AD9E88DEF3EB | _ITEMDATABASE_GET_FITS_SLOT_INFO | bool _ITEMDATABASE_GET_FITS_SLOT_INFO(int p0, int p1, Any p2, int p3) | db | title+0x3e8d580 |
| A86288EFBB6EAF97 | _ITEMDATABASE_GET_HAS_SLOT_COUNT | Any _ITEMDATABASE_GET_HAS_SLOT_COUNT(int p0, int p1) | db | title+0x3e8d5e0 |
| 817C893075642F24 | _ITEMDATABASE_GET_HAS_SLOT_INFO | bool _ITEMDATABASE_GET_HAS_SLOT_INFO(int p0, int p1, Any p2, int p3) | db | title+0x3e8d640 |
| CEE738C70BBAD317 | _ITEMDATABASE_GET_ITEM_PATHSET | int _ITEMDATABASE_GET_ITEM_PATHSET(int p0, int p1, int p2) | db | title+0x3e8d6a0 |
| FEFEA206CCCD96A4 | _ITEMDATABASE_GET_BUNDLE_ITEM_COUNT | int _ITEMDATABASE_GET_BUNDLE_ITEM_COUNT(int p0, Any p1, int p2) | db | title+0x3e8d700 |
| B49974A8A2B75881 | _ITEMDATABASE_GET_BUNDLE_ITEM_INFO | bool _ITEMDATABASE_GET_BUNDLE_ITEM_INFO(int p0, Any p1, Any p2, int p3) | db | title+0x3e8d760 |
| F494897576E5BA69 | _ITEMDATABASE_GET_BUNDLE_ID | int _ITEMDATABASE_GET_BUNDLE_ID(int p0, int p1) | db | title+0x3e8d7c0 |
| 8DF3D1BE78AF0965 | _ITEMDATABASE_GET_COMPONENT_ITEM | bool _ITEMDATABASE_GET_COMPONENT_ITEM(int p0, int p1, Any p2) | db | title+0x3e8d880 |
| 8654F3B7B14C8554 | _ITEMDATABASE_GET_ITEM_PRICE_MODIFIERS | bool _ITEMDATABASE_GET_ITEM_PRICE_MODIFIERS(int p0, Any p1, int p2) | db | title+0x3e8d9a0 |
| 5A40EA054C33F259 |  | slots `i i i` -> `v` |  | title+0x3e8da00 |
| D69755B93B2427DE |  | slots `i i q i i i` -> `q` |  | title+0x3e8da70 |
| F84A314BE7F31CCE |  | slots `i q i` -> `q` |  | title+0x3e8dae0 |
| F1F90ECDD790EABF |  | slots `i i q i` -> `q` |  | title+0x3e8db40 |
| 007D089A5F4A8CBA |  | slots `i i` -> `q` |  | title+0x3e8dba0 |
| 8BFBFDE2CEE11699 |  | slots `i q i` -> `q` |  | title+0x3e8dc00 |
| A5E78ACDE0708B78 |  | slots `i q i` -> `q` |  | title+0x3e8dc60 |
| D6970931B37304B3 |  | slots `i q i` -> `v` |  | title+0x3e8dcc0 |
| FFE079C8E451C6C2 |  | slots `i q i` -> `q` |  | title+0x3e8dd30 |
| 0EDEAC7A7A8ED961 |  | slots `i i` -> `q` |  | title+0x3e8dd90 |
| 3E2BAA92DAD86190 |  | slots `i i` -> `q` |  | title+0x3e8ddf0 |
| B3F7481910DAB0E5 | _ITEMDATABASE_GET_PRIORITY_ACCESS_AWARD | bool _ITEMDATABASE_GET_PRIORITY_ACCESS_AWARD(int p0, int p1) | db | title+0x3e8de50 |
| 916359D1BCF77ED5 | _ITEMDATABASE_IS_BUNDLE_VALID | bool _ITEMDATABASE_IS_BUNDLE_VALID(int p0, int p1) | db | title+0x3e8deb0 |
| C05BDDEBB318ACDF | ITEMDATABASE_IS_BUYABLE_AWARD_VALID | bool ITEMDATABASE_IS_BUYABLE_AWARD_VALID(int p0, int p1) | db | title+0x3e8df10 |
| 5F9C66A1CC80771C | _ITEMDATABASE_IS_INTRINSIC_ITEM | bool _ITEMDATABASE_IS_INTRINSIC_ITEM(int p0, int p1) | db | title+0x3e8df70 |
| 5244C93E0454924A |  | slots `i` -> `q` |  | title+0x3e8dfd0 |
| 77CCC02E92A2AE4E | _ITEMDATABASE_IS_KEY_VALID | bool _ITEMDATABASE_IS_KEY_VALID(int p0, int p1) | db | title+0x3e8e030 |
| D790C2F4B1F419C5 |  | slots `i i i i i` -> `q` |  | title+0x3e8e090 |
| 76EFB79531395BE1 | _ITEMDATABASE_LOCALIZATION_GET_NUM_LABEL_TYPES | Any _ITEMDATABASE_LOCALIZATION_GET_NUM_LABEL_TYPES(int p0, int p1) | db | title+0x3e8e100 |
| 5EC11515B677A27D | _ITEMDATABASE_LOCALIZATION_GET_NUM_VALUES | Any _ITEMDATABASE_LOCALIZATION_GET_NUM_VALUES(int p0, int p1, int p2) | db | title+0x3e8e160 |
| 2FF8C2B53540A2BE | _ITEMDATABASE_LOCALIZATION_GET_TYPE | int _ITEMDATABASE_LOCALIZATION_GET_TYPE(int p0, int p1, int p2) | db | title+0x3e8e1c0 |
| 23129158651A9EF0 | _ITEMDATABASE_LOCALIZATION_GET_VALUE | int _ITEMDATABASE_LOCALIZATION_GET_VALUE(int p0, int p1, int p2, int p3) | db | title+0x3e8e220 |
| 056CC52134484912 | _ITEMDATABASE_RELEASE_ITEM_COLLECTION | bool _ITEMDATABASE_RELEASE_ITEM_COLLECTION(int p0) | db | title+0x3e8e280 |
| EC2A81094EF254A1 |  | slots `v v v v v v q i i` -> `q` |  | title+0x3e8e2e0 |
| 1CCE7A09C5E0E660 |  | slots `v v f f v v v q i i` -> `q` |  | title+0x3e8e3b0 |
| 2021112D62335EEF |  | slots `v v v v v v i i` -> `q` |  | title+0x3e8e470 |
| 9E8C7CE1C021404F |  | slots `f` -> `f` |  | title+0x3e8e530 |
| 955C8F255C4B8419 |  | slots `f` -> `f` |  | title+0x3e8e580 |
| 9D19D207FE70CF28 |  | slots `q q q` -> `q` |  | title+0x3e8e5d0 |
| C64DB284D4D105EB |  | slots `i` -> `q` |  | title+0x3e8e650 |
| D6D2DC0371BFC197 |  | slots `i i i` -> `q` |  | title+0x3e8e6b0 |
