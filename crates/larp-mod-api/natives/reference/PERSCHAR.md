# PERSCHAR

| hash | name | signature | status | notes |
|---|---|---|---|---|
| 9A7C26AEB0891C98 | _CREATE_PERSISTENT_CHARACTER | Entity _CREATE_PERSISTENT_CHARACTER(uint32_t character) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x4BC9120. Takes a 32-bit character id and returns a 16-byte persistent-character handle (two slots), not a ped: spawn it with _FORCE_SPAWN_PERSCHAR. Maybe how the story makes the other protagonist. |
| B02B860C01D73770 |  | slots `i` -> `q` |  | title+0x4bc9180 |
| 4ED9C8D299271553 |  | slots `i i` -> `-` |  | title+0x4bc91e0 |
| DD8467BEF78551EA |  | slots `i i` -> `-` |  | title+0x4bc9230 |
| B2A0083F03883A4B | _DELETE_PERSCHAR | void _DELETE_PERSCHAR(Entity p0) | db | title+0x4bc92d0 |
| 093C2D7884DFB077 | _FORCE_DESPAWN_PERSCHAR | void _FORCE_DESPAWN_PERSCHAR(Vector3 p0) | db | title+0x4bc9dc0 |
| 8132D53686975CF3 |  | slots `q q i` -> `-` |  | title+0x4bc9e20 |
| CE9DC6B2D62696E0 |  | slots `q q` -> `q` |  | title+0x4bc9ea0 |
| 4E2FDF60E29312C1 |  | slots `q q` -> `-` |  | title+0x4bc9f20 |
| 88668B8DF3523C56 | _FORCE_SPAWN_PERSCHAR | Ped _FORCE_SPAWN_PERSCHAR(Entity perschar) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x4BCA310. Takes the 16-byte handle from _CREATE_PERSISTENT_CHARACTER (not a vector, as the database has it) and returns the character's ped (guid). |
| FC813BA1F986431C |  | slots `i` -> `-` |  | title+0x4bca380 |
| 2242CB248FB41555 |  | slots `q q` -> `q` |  | title+0x4bca3d0 |
| C2AFEF69CD5E1C47 | _GET_PERSCHAR_INDEX_FROM_PED_INDEX | Ped _GET_PERSCHAR_INDEX_FROM_PED_INDEX(Entity p0) | db | title+0x4bcdd80 |
| E14D40F7F7B2B95D |  | slots `v` -> `q` |  | title+0x4bcde10 |
| 48DD2B067C5F1F11 |  | slots `v` -> `f` |  | title+0x4bcde70 |
| 3879AA499D7513C7 |  | slots `i` -> `q` |  | title+0x4bcdee0 |
| 39FE8C2E5FF208F9 | _GET_PERSCHAR_MODEL_NAME | Any _GET_PERSCHAR_MODEL_NAME(int p0) | db | title+0x4bcdf30 |
| 45651669594B90BA |  | slots `i` -> `q` |  | title+0x4bcdf80 |
| 8213FCAC2369AA2B | _GET_PERSCHAR_OUTFIT | int _GET_PERSCHAR_OUTFIT(uint32_t character) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x4BCDFE0. The character's outfit (a preset of its model). |
| 9351E011CE38F58E | _GET_PERSCHAR_PED_INDEX | Ped _GET_PERSCHAR_PED_INDEX(Entity p0) | db | title+0x4bce040 |
| 637CD35DA1190333 |  | slots `v` -> `v` |  | title+0x4bce0b0 |
| 71BFC8A6314BF498 |  | slots `i` -> `q` |  | title+0x4bce120 |
| 383FE10E9DA2DA5C |  | slots `i` -> `q` |  | title+0x4bce180 |
| 082EBA7007218EAB |  | slots `v` -> `v` |  | title+0x4bce1e0 |
| DECA532CA1D5FD7E |  | slots `i` -> `-` |  | title+0x4bce250 |
| EC17EE9CC45CD0F3 |  | slots `v q i` -> `q` |  | title+0x4bce2a0 |
| EF631C3EEEA7FB66 |  | slots `v f` -> `v` |  | title+0x4bce310 |
| 23E1FA79050558B9 |  | slots `-` -> `v` |  | title+0x4bce380 |
| 3F087225A764EE54 |  | slots `i i` -> `v` |  | title+0x4bce3e0 |
| 59F8BD2814674C73 | _IS_PERSISTENT_CHARACTER_DEAD | bool _IS_PERSISTENT_CHARACTER_DEAD(Entity p0) | db | title+0x4bd1e10 |
| CD0642905E055F22 |  | slots `i` -> `q` |  | title+0x4bd1e70 |
| 16DF3E8BC4D96160 |  | slots `i` -> `q` |  | title+0x4bd1ed0 |
| 39740738427EBD93 |  | slots `v` -> `q` |  | title+0x4bd1f30 |
| 6ECCAA0C7FF20C03 | _IS_PERSISTENT_CHARACTER_VALID | bool _IS_PERSISTENT_CHARACTER_VALID(Entity p0) | db | title+0x4bd1f90 |
| 6261B91049114534 |  | slots `q q i` -> `q` |  | title+0x4bd1ff0 |
| 65E43BCA5614451F |  | slots `q q` -> `q` |  | title+0x4bd2070 |
| 3A69476C51AFF0C9 |  | slots `i` -> `q` |  | title+0x4bd20f0 |
| 6D32BF9374BBD8C5 | _RESET_PERSCHAR_SCHEDULE | void _RESET_PERSCHAR_SCHEDULE(int p0) | db | title+0x4bd53c0 |
| 76C62781469099DD |  | slots `q q` -> `-` |  | title+0x4bd5410 |
| FE4BBB412D32DD2E |  | slots `-` -> `-` |  | title+0x4bd5480 |
| 8023FCE99CE32D28 | _RETASK_PERSISTENT_CHARACTER | void _RETASK_PERSISTENT_CHARACTER(Entity p0) | db | title+0x4bd55b0 |
| 645D354421E46E97 |  | slots `q q` -> `-` |  | title+0x4bd5610 |
| 687EADEAB6573D32 | _REVIVE_PERSCHAR | bool _REVIVE_PERSCHAR(Entity p0) | db | title+0x4bd56f0 |
| 0A7E1E76CA3769B7 |  | slots `i` -> `-` |  | title+0x4bd5750 |
| B715BE854CEFEE53 |  | slots `i` -> `-` |  | title+0x4bd57a0 |
| 78C7A7C05A6882F3 |  | slots `q q i` -> `-` |  | title+0x4bd57f0 |
| 12E2F421D207632D | _SET_PERSCHAR_OUTFIT | void _SET_PERSCHAR_OUTFIT(uint32_t character, int outfit) | untested | Not live-tested: IDA only (argument slots from tools/natives/sigs.py). title+0x4BDAE40. Outfits are per-model presets: title+0xDDDF80(ped, outfit) checks that one exists for the ped's model. |
| 4B39FA852F2923A8 |  | slots `i` -> `-` |  | title+0x4bdae90 |
| A21A9B863500F9D0 |  | slots `v` -> `-` |  | title+0x4bdaee0 |
| 15D53BB6A6385290 |  | slots `v v` -> `-` |  | title+0x4bdaf40 |
| 513A2986E7829A0C | _SET_PERSCHAR_SCHEDULE | void _SET_PERSCHAR_SCHEDULE(int p0, int p1) | db | title+0x4bdafb0 |
| 6878AF0098D7DBAE |  | slots `i i` -> `-` |  | title+0x4bdb000 |
| B8BE88D853EF6F30 |  | slots `i q` -> `-` |  | title+0x4bdb050 |
| F390851D9963DA7B |  | slots `v q q` -> `-` |  | title+0x4bdb0a0 |
| 59791CA11BEAE9E6 |  | slots `q q i i` -> `-` |  | title+0x4bdb120 |
