import Link from "next/link";
import Code from "../../Code";
import { Jump, Table, Note } from "../../Api";

export const metadata = { title: "Networking and security" };

const groups = [
  { id: "directions", title: "Sending events" },
  { id: "values", title: "What you can send" },
  { id: "rates", title: "Rate limits" },
  { id: "trust", title: "Trust" },
  { id: "pattern", title: "A safe request" },
  { id: "checklist", title: "Checklist" },
];

export default function Networking() {
  return (
    <>
      <div className="eyebrow">Scripting guide</div>
      <h1>Networking and security</h1>
      <p className="lead">
        Client and server scripts talk through named events. The server is the
        only side you can trust, so the shape of every feature is the same: the
        game asks, the server checks and decides, and the server tells the game
        what happened.
      </p>
      <Jump groups={groups} />

      <h2 id="directions">Sending events</h2>
      <Table
        head={["From", "Send", "Receive"]}
        rows={[
          [
            "Game to server",
            <code key="s">net.emit(name, ...)</code>,
            <code key="r">net.on(name, function(sender, ...) end)</code>,
          ],
          [
            "Server to one player",
            <code key="s">net.emit(id, name, ...)</code>,
            <code key="r">net.on(name, function(...) end)</code>,
          ],
          [
            "Server to everyone",
            <code key="s">net.emit(-1, name, ...)</code>,
            <code key="r">net.on(name, function(...) end)</code>,
          ],
          [
            "Within one side",
            <code key="s">emit(name, ...)</code>,
            <code key="r">on(name, function(...) end)</code>,
          ],
        ]}
      />
      <p>
        Only names someone registered with <code>net.on</code> are delivered.
        There are no receipts: if you need to know something arrived, send a
        reply event. Prefix names with your resource name, like{" "}
        <code>shop:buy</code>.
      </p>

      <h2 id="values">What you can send</h2>
      <p>
        Arguments travel as JSON. Send small values: strings, finite numbers,
        booleans, lists and tables with string keys. Gaps in a list (nil holes)
        can disappear, and functions can’t be sent. One message, including its
        name, must fit in 1 MiB.
      </p>

      <h2 id="rates">Rate limits</h2>
      <p>
        Each player may send a burst of 60 events or commands, refilled at one
        every 50 ms (20 a second). Anything above that is dropped. Don’t send an
        event every frame: send changes, or batch them on a timer.
      </p>
      <Code>{`-- Report position four times a second, not every frame.
set_interval(250, function()
    local p = me() and player(me().id)
    if p and p.pos then net.emit("race:pos", p.pos.x, p.pos.y, p.pos.z) end
end)`}</Code>

      <h2 id="trust">Trust</h2>
      <p>
        A player can change their own game. They can send any event, with any
        arguments, as often as the rate limit allows, and they can read every
        client script and page you ship.
      </p>
      <ul>
        <li>
          <strong>Use the sender the server gives you.</strong> The first
          argument of a server <code>net.on</code> handler is the real sender.
          Never trust a player ID inside the arguments.
        </li>
        <li>
          <strong>Check types and ranges.</strong> Anything can arrive: a string
          where you expected a number, a negative amount, a 10,000-character
          name.
        </li>
        <li>
          <strong>Check permissions on the server.</strong> Use{" "}
          <code>is_admin</code> or <code>restricted = true</code>. Hidden
          buttons and admin rows are only cosmetic.
        </li>
        <li>
          <strong>Check the current state.</strong> Is the player close enough,
          alive, in the right zone, not on cooldown? Don’t take the game’s word
          for it when the server knows.
        </li>
        <li>
          <strong>Keep secrets on the server.</strong> No passwords, keys or
          answers in client scripts or page files. Never send a player’s{" "}
          <code>key</code> to anyone else.
        </li>
        <li>
          <strong>Never run text from players.</strong> Don’t pass it to{" "}
          <code>execute</code>.
        </li>
      </ul>

      <h2 id="pattern">A safe request</h2>
      <p>
        The game asks to buy something; the server checks everything before it
        acts.
      </p>
      <Code>{`-- client.luau
register_command("buy", function(_, args)
    net.emit("shop:buy", args[1])
end)
net.on("shop:result", function(ok, text) ui.notify(text) end)`}</Code>
      <Code>{`-- server.luau
local ITEMS = {
    loaner = { price = 400, model = "3d45e1e69ec09232" },
}
local nextBuy = {}

net.on("shop:buy", function(sender, item)
    local entry = type(item) == "string" and ITEMS[item]
    if not entry then
        return net.emit(sender, "shop:result", false, "Unknown item")
    end
    if now() < (nextBuy[sender] or 0) then
        return net.emit(sender, "shop:result", false, "Please wait")
    end
    local p = player(sender)
    if not p or not p.pos or p.zone ~= 0 then
        return net.emit(sender, "shop:result", false, "Not available here")
    end
    local wallet = "cash:" .. p.key
    local cash = store.get(wallet) or 1000
    if cash < entry.price then
        return net.emit(sender, "shop:result", false, "Not enough cash")
    end
    nextBuy[sender] = now() + 5
    if not spawn_car(sender, entry.model) then
        return net.emit(sender, "shop:result", false, "No space for a car")
    end
    pcall(store.set, wallet, cash - entry.price)
    net.emit(sender, "shop:result", true, "Bought a " .. item)
end)

on("player_left", function(p) nextBuy[p.id] = nil end)`}</Code>
      <p>
        Add more items with model hashes from the bundled car resource’s list.
        Note the order: validate, rate-limit, check state, act, then save and
        reply.
      </p>

      <h2 id="checklist">Checklist before you publish</h2>
      <ul>
        <li>Start it and read the server console and F9 for errors.</li>
        <li>Join with a second player. Some problems only appear with two.</li>
        <li>
          <code>restart</code> it while people are connected. Panels, pages,
          input claims and cars shouldn’t stay behind.
        </li>
        <li>
          Send your own events with bad values and check the server refuses
          them.
        </li>
        <li>Check nothing secret is in a client script or page file.</li>
      </ul>
      <Note>
        For the exact numbers behind every limit, see the{" "}
        <Link href="/docs/scripting">limits table</Link>.
      </Note>
    </>
  );
}
