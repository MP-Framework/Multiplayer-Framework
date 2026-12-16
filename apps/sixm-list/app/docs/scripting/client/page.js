import Link from "next/link";
import Code from "../../Code";
import { ApiGroup, Jump, Note } from "../../Api";
import { client } from "../reference";

export const metadata = { title: "Game API" };

export default function Client() {
  return (
    <>
      <div className="eyebrow">Scripting reference</div>
      <h1>Game API</h1>
      <p className="lead">
        Client scripts run in every player’s game. They draw, listen to input
        and ask for things to happen locally. Anything they decide can be faked
        by the player, so ask the server for anything that matters.
      </p>
      <Jump groups={client} />
      {client.map((group) => (
        <ApiGroup group={group} key={group.id} />
      ))}

      <h2>Waypoint teleport</h2>
      <p>
        A small resource that moves you to your map waypoint with a command.
      </p>
      <Code>{`register_command("tpwp", function()
    if teleport.busy() then return end
    local x, y, z = waypoint()
    if not x then
        ui.notify("Set a waypoint on the map first")
        return
    end
    teleport.to(x, y, z, true) -- find the ground from above
end, { help = "Teleport to your waypoint" })`}</Code>

      <Note>
        Calls tied to one bundled resource may be missing on older clients or in
        other folders. Check before use, for example{" "}
        <code>{`if playerblips and playerblips.enable then ... end`}</code>.
        Continue with <Link href="/docs/scripting/input">Input</Link> and{" "}
        <Link href="/docs/scripting/hud">HUD and menus</Link>.
      </Note>
    </>
  );
}
