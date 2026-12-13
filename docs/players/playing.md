# Playing together

[First join](getting-started.md) · [Commands](commands.md) · [Troubleshooting](troubleshooting.md)

## Find each other

Press **T** to chat. Enter sends; Esc cancels. **/** starts a command.
Up and Down recall sent lines; Page Up and Page Down scroll. Plain chat
goes to everyone. Use `/near hello` for people within 40 m in the same
zone or `/w #12 hello` for player 12. Whispers still pass through the server.

Press **Backtick** to toggle the player list or use `/roster`. Find your
friend's number. If `/players` shows them but the roster doesn't, compare
`/zone` and game mode. When you're both visible, try `/tp #12`. This puts
you **near** them, not in their car. Wait for a fresh position and for
them to be alive and on the ground. Use the number if names are ambiguous.
A name prefix must match just one visible peer. A recent old number can
follow the same player to a new number only while they are visible in
this connection. If alone in Story Mode, check the roster hint. To switch,
select a Free Roam server and confirm the mode change.
`/blips status` checks nearby player markers.

On a server in free roam, the pause menu and the map don't stop the game:
traffic, people and other players keep moving behind them, and you can
still be hit. Offline and in Story Mode they pause as before.

These controls assume the server runs the corresponding supplied resources.
A host can choose a different chat, for example, or no spawn menu at all.

## Your saves

Free roam keeps a save of its own, so playing online doesn't change your
story. Story Mode shows your own saves as always. The console command
`save` says which save free roam uses now. `save new` starts free roam
afresh the next time it loads, and `save own` starts it from a copy of
your story.

## Talk nearby

On a voice server, close menus, keep the game in focus and **hold N**
to speak. Release to stop. Voice and noise suppression default to on.
`/voice` opens the voice controls. The supplied
[distances](../../apps/sixm-server/resources/voice/resource.toml) are
8 m for `/voicerange whisper`, 30 m for `/voicerange normal` and 60 m
for `/voicerange shout`. Even a whisper is audible to others in range.

To talk through another microphone than Windows' default, choose it under
Settings, Voice chat, **Input device**. It's kept for every server.

On Windows, expand **Local audio tests and output (experimental)** in
Voice chat. Before joining, with voice enabled, hold **Hold to check
microphone locally** and speak. The bar shows raw input peaks, not the
boosted signal. Release to stop. Preview audio is not transmitted.

Choose **Find playback devices**, then select where to hear nearby players.
This choice lasts until the game exits. If playback fails, refresh and
reselect or choose Windows default. **Headphones** still sets the volume.
These optional controls have not yet been verified in game.

Use the roster's mute control or type `voice mute 12` in F9. Undo with
`voice unmute 12`. Mutes are for this session. `voice off` in F9 saves
a preference to stop voice altogether; `voice on` restores it.

## Cars, passengers and clothes

- **F3 → Vehicles**: choose a category and a vehicle. Or send `/car` in
  chat. The stock car script replaces your previous car on a successful
  new registration. Registration is not a guarantee the game has created
  it. Wait at least three seconds before requesting another. Use **Remove
  my vehicle** or `/dv` to remove it.
- To ride along, get out of your own vehicle, stand beside another
  player's vehicle and press **H** with a free passenger seat. If the
  climb-in stalls, press H again on the same vehicle after about half a
  second. The second press can put you straight into the seat.
- **F3 → Characters** offers character models. Choose **Be yourself again** or
  `/ped reset` to go back. The stock menu changes the model, not individual
  garments. SixM reads the clothing you wear and sends changes to other
  compatible clients. F9 `outfit` inspects yours; `outfit 12` inspects
  player 12's data. Neither changes your clothes.

## Controls

[Default SixM bindings](../../mods/sixm/src/keys.rs), not the game's
driving controls. On a controller, hold the indicated shoulder button
and press the D-pad direction. A dash means no default.

| Action ID | What it does | Keyboard | Controller |
|---|---|---|---|
| `menu` | Server browser | F8 | RB + Up |
| `console` | SixM console | F9 | — |
| `ride` | Passenger seat | H | RB + Right |
| `spawn` | Vehicles and character models | F3 | LB + Left |
| `chat` | Chat | T | LB + Right |
| `command_chat` | Start with a slash | / | — |
| `roster` | Player list | Backtick | RB + Down |
| `talk` | Hold to talk | N | — |
| `up` | Move up | Up | D-pad Up |
| `down` | Move down | Down | D-pad Down |
| `left` | Move left | Left | D-pad Left |
| `right` | Move right | Right | D-pad Right |
| `accept` | Select or confirm | Enter | A |
| `back` | Back or close | Esc | B |
| `secondary` | Second action, e.g. refresh | R | X |
| `tertiary` | Third action, e.g. confirm a mode switch in classic view | M | Y |
| `page_up` | Previous page or tab | Page Up | LB |
| `page_down` | Next page or tab | Page Down | RB |

On a fresh Neo launcher profile, use **Home** for the browser and **F8**
for the console. In the console, type a command such as `players` and
press Enter. Up/Down recall commands and Page Up/Down scroll. Esc closes.
**Ctrl+Shift+F8** opens the recovery console regardless of your binding.

## Change a binding

1. Use `/rebinds` in chat or `rebinds` in the console. In the graphical
   settings panel click a key, then press the new key; Esc cancels the
   choice. Pick a controller button or combination from the controller
   list. Changes save immediately. Read the note: a conflicting action
   can swap bindings or lose that binding.
2. **Unbind** removes a key. Browser, console, confirm and back must each
   retain at least one binding. Use **Reset all to defaults** then
   **Yes, reset** to restore the defaults.
3. Or type `bind` in the console to see current assignments and
   `bind chat U` to change one key. Use the action IDs above. The console
   rejects conflicts instead of swapping. Try `bind talk Mouse4` for a
   mouse side button. Only talk accepts the extra mouse and modifier keys.

Browser and console keyboard shortcuts must be F1–F12, Home, End, Insert
or Delete. Use non-typing keys for navigation, confirm, back and paging.
SixM stores the choices locally in `bindings.json`. Individual resource
interfaces can also have fixed shortcuts, like Backspace in the stock
spawn menu's keyboard fallback.
