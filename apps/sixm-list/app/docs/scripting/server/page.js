import Link from "next/link";
import Code from "../../Code";
import { ApiGroup, Jump, Table } from "../../Api";
import { server } from "../reference";

export const metadata = { title: "Server API" };

export default function Server() {
  return (
    <>
      <div className="eyebrow">Scripting reference</div>
      <h1>Server API</h1>
      <p className="lead">
        Server scripts run once, on the host, and are the only place decisions
        can be trusted. They see every player, keep saved data and own the cars
        they spawn.
      </p>
      <Jump
        groups={[{ id: "player-record", title: "Player record" }, ...server]}
      />

      <h2 id="player-record">Player record</h2>
      <Table
        head={["Field", "Type", "Meaning"]}
        rows={[
          [
            <code key="f">id</code>,
            "number",
            "The player’s ID for this session. Unsigned 32-bit.",
          ],
          [<code key="f">name</code>, "string", "Their display name."],
          [
            <code key="f">key</code>,
            "string",
            "A stable identity across sessions. Use it to save data per player, and keep it private.",
          ],
          [
            <code key="f">zone</code>,
            "number",
            "The zone they are in. 0 is the shared world.",
          ],
          [
            <code key="f">pos</code>,
            "{x, y, z} or nil",
            "Their last known position, once known.",
          ],
          [
            <code key="f">car</code>,
            "{object, driver}, false or nil",
            "The shared car their game says they are in, with driver true while they drive it; false for none. nil in player_joined and player_left.",
          ],
        ]}
      />
      <Code>{`register_command("whereami", function(source)
    local p = player(source)
    if not p or not p.pos then return end
    notice(source, string.format("Zone %d at %.0f, %.0f", p.zone, p.pos.x, p.pos.y))
end)`}</Code>

      {server.map((group) => (
        <ApiGroup group={group} key={group.id} />
      ))}

      <h2>Saving per player</h2>
      <p>
        Combine the player’s <code>key</code> with <code>store</code> to
        remember things between visits.
      </p>
      <Code>{`on("player_joined", function(p)
    local key = "visits:" .. p.key
    local visits = (store.get(key) or 0) + 1
    pcall(store.set, key, visits)
    notice(p.id, "Welcome back! Visit number " .. visits)
end)`}</Code>
      <p>
        See <Link href="/docs/scripting/examples">Examples</Link> for a full car
        rental and an admin-only announcement.
      </p>
    </>
  );
}
