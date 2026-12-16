import Code from "../../Code";
import { ApiGroup, Jump, Table, Note } from "../../Api";
import { events, bundled } from "../reference";

export const metadata = { title: "Events" };

export default function Events() {
  const groups = [
    ...events,
    { id: "impact-details", title: "Hit details" },
    { id: "bundled", title: "Bundled resource events" },
  ];
  return (
    <>
      <div className="eyebrow">Scripting reference</div>
      <h1>Events</h1>
      <p className="lead">
        Scripts react to what happens through events. Host events come from
        MP Framework itself. Bundled resources add their own network events, which
        you can listen to or send.
      </p>
      <Jump groups={groups} />
      {events.map((group) => (
        <ApiGroup group={group} key={group.id} kind="event" />
      ))}

      <h2 id="impact-details">Hit details</h2>
      <p>
        <code>impact</code> receives the attacking player’s ID and a{" "}
        <code>hit</code> table. <code>hit.target</code> is{" "}
        <code>{`{player = id}`}</code> or <code>{`{object = obj}`}</code>.
      </p>
      <Table
        head={["Field", "Meaning"]}
        rows={[
          [
            <code key="f">kind</code>,
            "melee, push, vehicle, explosion, bullet or other",
          ],
          [<code key="f">damage</code>, "The damage amount"],
          [
            <code key="f">weapon</code>,
            "The weapon’s numeric hash, or 0. Large hashes may lose precision.",
          ],
          [<code key="f">bone</code>, "The bone hit, or -1 when unknown"],
          [<code key="f">at</code>, "Where it hit, as a list of three numbers"],
          [
            <code key="f">impulse</code>,
            "The push it applies, as a list of three numbers",
          ],
          [<code key="f">ragdoll</code>, "Whether it knocks the target over"],
        ]}
      />
      <p>
        Before your handler runs, the server rejects hits from too far away: 12
        m for melee and push, 40 m for vehicles, 60 m for explosions and 300 m
        for bullets and anything else.
      </p>
      <Code>{`-- A safe zone: no hits on players near the spawn point.
local SPAWN, RADIUS = { x = 0, y = 0 }, 50

on("impact", function(from, hit)
    local id = hit.target.player
    if not id then return end
    local p = player(id)
    if p and p.pos then
        local dx, dy = p.pos.x - SPAWN.x, p.pos.y - SPAWN.y
        if dx * dx + dy * dy < RADIUS * RADIUS then
            return false
        end
    end
end)`}</Code>

      <h2 id="bundled">Bundled resource events</h2>
      <p>
        These belong to the resources that ship with the server. They are
        conventions, not extra functions, and only work while that resource
        runs. On the server, <code>src</code> is the sending player, supplied
        for you. Handlers return nothing.
      </p>
      {bundled.map((group) => (
        <ApiGroup group={group} key={group.id} kind="event" heading="h3" />
      ))}
      <Note>
        To post a chat line from your own resource, send <code>chat:add</code>{" "}
        from the server:{" "}
        <code>{`net.emit(-1, "chat:add", { kind = "server", text = "Race starts in 60 seconds" })`}</code>
      </Note>
    </>
  );
}
