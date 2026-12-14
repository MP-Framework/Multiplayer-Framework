# Third-party notices

SixM's workspace specifies GPL-3.0-or-later. Read the [project licence](../../LICENSE).

- The native catalogue incorporates GTAVI-Native-Database material. See its [MIT licence](../../crates/larp-mod-api/natives/LICENSE) and the [generated reference](../../crates/larp-mod-api/natives/reference/README.md).
- Browser UI ships jQuery 3.6.0 with its MIT notice in the [bundled source](../../crates/sixm-nui-host/src/jquery-3.6.0.min.js).
- Some of SixM is ported from [GotTwoApples](https://github.com/TideOPL/GotTwoApples) by TideOPL (GPL-3.0-or-later): among it the Docker files, the server list's limits, how the interface finds the presents and the command queue of a game already running, the brightness it draws at on HDR back buffers, and keeping key messages from the game's window procedure while SixM holds the input. Such code names its source in its file's header, including the [Dockerfile](../../apps/sixm-server/docker/Dockerfile), [overlay crate](../../crates/sixm-egui) and [game input module](../../mods/sixm/src/game_input.rs). Preserve those notices when distributing changes.
- The [overlay crate](../../crates/sixm-egui) uses egui; its dependency and font licences are separate from SixM's licence.

### Embedded server storage
rusqlite 0.43.0 and libsqlite3-sys 0.40.0 (MIT); SQLite 3.54.1 (public domain).
hashlink 0.12.3, fallible-iterator and fallible-streaming-iterator (MIT or Apache-2.0).
Include the dependency notices in binary distributions.
