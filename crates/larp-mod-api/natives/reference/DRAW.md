# DRAW

| hash | name | signature | status | notes |
|---|---|---|---|---|
| C55C0C33D58CEC75 | DRAW_RECT_RT | void DRAW_RECT_RT(int renderTargetSlot, float x, float y, float width, float height, float heading, int r, int g, int b, int a) | db | title+0x3c07a00 |
| 9F47B86CD5A28148 | DRAW_SPRITE_UV | void DRAW_SPRITE_UV(uint64_t txdHash, uint32_t textureHash, float x, float y, float width, float height, float heading, int r, int g, int b, int a, float u1, float v1, float u2, float v2) | db | title+0x3c07b10 |
| 7EA9CE4910A25596 | DRAW_SPRITE_ALPHA_MODE_UV | void DRAW_SPRITE_ALPHA_MODE_UV(uint64_t textureHash, uint64_t txdHash, float x, float y, float width, float height, float heading, int r, int g, int b, int a, int alphaScaleMode, float u1, float v1, float u2, float v2) | db | title+0x3c07c20 |
| 8D4DB9B0A2CE7065 | DRAW_SPRITE_HASH64_UV | void DRAW_SPRITE_HASH64_UV(uint64_t textureHash, uint64_t txdHash, float x, float y, float width, float height, float heading, int r, int g, int b, int a, float u1, float v1, float u2, float v2) | db | title+0x3c07d40 |
| B7AE79EB148BBA50 | GET_SCREEN_RESOLUTION | void GET_SCREEN_RESOLUTION(int* width, int* height) | db | title+0x3c08a60 |
| 2FAA28C16C830F1C |  | slots `v` -> `q` |  | title+0x3c08ab0 |
| 19ABD85B91CEBB7D |  | slots `i q i q` -> `q` |  | title+0x3c08b10 |
| 01A9E2B2E1441547 |  | slots `i` -> `v` |  | title+0x3c08b70 |
| 14530F74F9DD2614 |  | slots `-` -> `q` |  | title+0x3c08bd0 |
| 80A59E1951907606 |  | slots `v` -> `q` |  | title+0x3c08c20 |
| FB43FED3F2BB8213 |  | slots `q` -> `-` |  | title+0x3c08c80 |
| 0435B9DE747F9CE2 |  | slots `i` -> `q` |  | title+0x3c08cd0 |
| B996FBF1B9CC5802 |  | slots `i` -> `q` |  | title+0x3c08d30 |
| CACA84DF879BF2D4 |  | slots `i` -> `f` |  | title+0x3c08d90 |
| B40DF5812D83D419 |  | slots `v` -> `q` |  | title+0x3c08df0 |
| 69BBC28AFCC0AD86 |  | slots `v i i` -> `q` |  | title+0x3c08e50 |
| F9F0FE6C20641BA6 | GET_ASPECT_RATIO | float GET_ASPECT_RATIO() | db | title+0x3c0c510 |
| 3374F13934AF2850 | GET_SCREEN_COORD_FROM_WORLD_COORD | bool GET_SCREEN_COORD_FROM_WORLD_COORD(Vector3 worldPos, float* screenX, float* screenY) | db | title+0x3c0c570 |
| 57CF6D095691C719 |  | slots `q` -> `q` |  | title+0x3c0c5e0 |
| A465BA109B2A16B7 |  | slots `i i` -> `q` |  | title+0x3c0c640 |
| A1522E40CA1C2973 |  | slots `-` -> `f` |  | title+0x3c0c6a0 |
| 8F3A432BAA08CFCE |  | slots `q` -> `q` |  | title+0x3c0c700 |
| 6D8EA72D59D06D57 |  | slots `i i q` -> `q` |  | title+0x3c0c760 |
| 42128CC45D5AE796 | IS_TEXTURE_IN_DICT | bool IS_TEXTURE_IN_DICT(uint64_t txdHash, uint32_t textureHash) | db | title+0x3c0f1a0 |
| E374C7EB303387C6 | SET_SCRIPT_GFX_DRAW_ORDER | void SET_SCRIPT_GFX_DRAW_ORDER(int order) | db | title+0x3c15f20 |
| A639BE0BAF3CDDB1 |  | slots `q` -> `-` |  | title+0x3c15f70 |
| 4216A58F72734BD2 |  | slots `f` -> `-` |  | title+0x3c16020 |
| BA025254EF860BBA |  | slots `i i i` -> `-` |  | title+0x3c16070 |
| E2BC8358B4D4E576 |  | slots `f` -> `-` |  | title+0x3c160d0 |
| 4B19141A09177B76 |  | slots `q q i` -> `-` |  | title+0x3c16120 |
| 444E2D56C3138C38 |  | slots `q q i` -> `-` |  | title+0x3c161a0 |
| E6A2A7B65BB06E72 |  | slots `v i i i i i i i i i i` -> `-` |  | title+0x3c16220 |
| F109D710F4ED27E7 |  | slots `v i i` -> `-` |  | title+0x3c162d0 |
| 36F111084DF563F4 |  | slots `i i i i` -> `-` |  | title+0x3c16330 |
| E2FA57BA011ABD92 |  | slots `i` -> `-` |  | title+0x3c16390 |
| A88D9297C4D9358E |  | slots `i i` -> `-` |  | title+0x3c163e0 |
| 1D7FBA4C5BE761AA |  | slots `i i i` -> `-` |  | title+0x3c16430 |
| 8B744E64C8395EDC |  | slots `i i` -> `-` |  | title+0x3c16490 |
| C9A1158E603136A2 |  | slots `i` -> `-` |  | title+0x3c164e0 |
| DF6B189FEBC2F881 |  | slots `i` -> `-` |  | title+0x3c16530 |
| 883D2D2F45FE9C4D | DOES_STREAMED_TXD_EXIST | bool DOES_STREAMED_TXD_EXIST(uint64_t txdHash) | db | title+0x44bdb80 |
| CF71285B5BAF0D63 |  | slots `i` -> `q` |  | title+0x44bdbe0 |
| 8BA6C1B45C849525 |  | slots `i` -> `q` |  | title+0x44bdc40 |
| D1ACB47F05307118 |  | slots `q` -> `q` |  | title+0x44bdca0 |
| ED711D804A7D349C |  | slots `v i` -> `-` |  | title+0x44bdd00 |
| 105C32C8D8DF39C0 |  | slots `-` -> `-` |  | title+0x44bdd60 |
| BFB78EEC4A400596 |  | slots `v i` -> `-` |  | title+0x44bdda0 |
| 6F9534D741E19A55 |  | slots `v i v` -> `-` |  | title+0x44bde00 |
| B9045DB19E7155F4 |  | slots `i q i i v` -> `-` |  | title+0x44bde70 |
| 926CFE74D7BCB3C4 |  | slots `i i i i v` -> `-` |  | title+0x44bdee0 |
| 55339FB1850FFF68 |  | slots `i i i i v` -> `-` |  | title+0x44bdf50 |
| E16D7CEF323886E4 |  | slots `i i i i v` -> `-` |  | title+0x44bdfc0 |
| 17CA47EA4F65C03E |  | slots `i i i i v` -> `-` |  | title+0x44be030 |
| D4675837367FB7A5 |  | slots `i i i i v` -> `-` |  | title+0x44be0a0 |
| 7615D0A185F4B2AC |  | slots `v q` -> `-` |  | title+0x44be110 |
| AE525813EE9C9927 |  | slots `v q` -> `-` |  | title+0x44be170 |
| 6BE8C71E50E68923 |  | slots `v q` -> `-` |  | title+0x44be1d0 |
| EDAA64445FAD9F75 |  | slots `v q` -> `-` |  | title+0x44be230 |
| 7AE4A5CBB10B55CC |  | slots `v` -> `q` |  | title+0x44be290 |
| 424322D68CD4480D |  | slots `v i` -> `q` |  | title+0x44be2f0 |
| 17B3E5EBDB922FB6 |  | slots `i ? v ? i q i ? i v i` -> `-` |  | title+0x44be350 |
| 710EF4BD4C637E9D | GET_HUD_SCREEN_POSITION_FROM_WORLD_POSITION | int GET_HUD_SCREEN_POSITION_FROM_WORLD_POSITION(Vector3 worldPos, float* screenX, float* screenY) | db | title+0x44be7a0 |
| 083361F73537FD2C |  | slots `v` -> `q` |  | title+0x44be810 |
| 3822B391DCEA772F |  | slots `v v i` -> `q` |  | title+0x44be870 |
| EAF6001B418DA6E2 | HAS_STREAMED_TXD_LOADED | bool HAS_STREAMED_TXD_LOADED(uint64_t txdHash) | db | title+0x44bfb00 |
| CBEFB608075B7A5B |  | slots `q` -> `q` |  | title+0x44bfb60 |
| D508CB8181F36F94 |  | slots `q q i i i i` -> `-` |  | title+0x44bfbc0 |
| 3D12B03B73A11760 |  | slots `q i i i i` -> `-` |  | title+0x44bfd00 |
| 089D534D7DCD0C82 | SET_STREAMED_TXD_AS_NO_LONGER_NEEDED | void SET_STREAMED_TXD_AS_NO_LONGER_NEEDED(uint64_t txdHash) | db | title+0x44c1220 |
| 22A0B8AD97FCFB23 |  | slots `q` -> `-` |  | title+0x44c1270 |
| AD4B41008393E020 |  | slots `i` -> `-` |  | title+0x44c12c0 |
| 99E3B31A96BBCDB7 |  | slots `v q i` -> `-` |  | title+0x44c1310 |
| 4B9BA7B224E42F80 | REQUEST_STREAMED_TXD | void REQUEST_STREAMED_TXD(uint64_t txdHash, bool p1) | db | title+0x44c2420 |
| 12066AC5987D965F |  | slots `v i i` -> `q` |  | title+0x44c2470 |
| BD5AB7AE2F0DABE6 |  | slots `q q i` -> `q` |  | title+0x44c24e0 |
| 753BCCE42C0D4080 |  | slots `-` -> `-` |  | title+0x44c2540 |
| A880E58B7A250B3F |  | slots `-` -> `-` |  | title+0x44c2580 |
| D72A98A81AAF321E | SET_TEXT_RENDER_ID | void SET_TEXT_RENDER_ID(int renderId) | db | title+0x44c3f40 |
| B4FE99E6417FB9C0 |  | slots `i i` -> `q` |  | title+0x44c3f90 |
| EA9D86AA43C6E811 |  | slots `v i` -> `-` |  | title+0x44c3ff0 |
| F863094301664992 | DISABLE_CONTROL_ACTION | void DISABLE_CONTROL_ACTION(int control, int action, bool disableRelatedActions) | untested | `action` is a 32-bit INPUT_* hash, like game_prompt's INPUT_AIM 0xF84FA74F, not a small index. Takes effect for one frame: call it every frame. Used by input.block with control 0. Not called in the game yet: whether control 0 and each hash take effect is unchecked. |
| EF835089D65467A5 | DISABLE_ALL_CONTROL_ACTIONS | void DISABLE_ALL_CONTROL_ACTIONS(int control) | db | title+0x4bc9550 |
| 1A5345CF00FBC741 |  | slots `i i` -> `-` |  | title+0x4bc95a0 |
| D23837F020F51507 |  | slots `q q` -> `-` |  | title+0x4bc95f0 |
| E224B6D0A7FBE8EF | IS_CONTROL_JUST_PRESSED | bool IS_CONTROL_JUST_PRESSED(int control, int action) | db | title+0x4bcf540 |
| 6A8DA5B50C5DE432 | IS_CONTROL_PRESSED | bool IS_CONTROL_PRESSED(int control, int action) | db | title+0x4bcf600 |
