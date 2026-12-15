import Link from "next/link";
import Code from "../../Code";
import { Jump } from "../../Api";

export const metadata = { title: "Examples" };

const recipes = [
  {
    id: "count",
    title: "Count players",
    text: "/howmany counts everyone on the server, not just nearby players. It answers the console too.",
    files: [
      ["resource.toml", `server_scripts = ["server.luau"]`],
      [
        "server.luau",
        `register_command("howmany", function(id)
    local line = "Connected: " .. #players()
    if id == 0 then print(line) else notice(id, line) end
end, { help = "Count connected players" })`,
      ],
    ],
  },
  {
    id: "menu",
    title: "A two-choice menu",
    text: "/pickcolour opens a panel. Use up and down, then accept or back. The choice is local and temporary.",
    files: [
      ["resource.toml", `client_scripts = ["client.luau"]`],
      [
        "client.luau",
        `local open, choice = false, 1
local labels = { "Blue", "Green" }

local function close()
    open = false
    input.capture(false)
    ui.hide("left")
end

local function draw()
    local rows = { { band = "title", spans = {{0, "Choose a colour"}} } }
    for i, label in ipairs(labels) do
        table.insert(rows, {
            band = if choice == i then "selected" else "plain",
            spans = {{0, label}},
        })
    end
    if not ui.show("left", 24, rows) then close() end
end

register_command("pickcolour", function()
    if open then close() return end
    open = true
    input.capture(true)
    draw()
end)

on("tick", function()
    if not open then return end
    if input.action_pressed("back") then
        close()
    elseif input.action_pressed("accept") then
        ui.notify("Selected: " .. labels[choice])
        close()
    elseif input.action_pressed("up") or input.action_pressed("down") then
        choice = 3 - choice
        draw()
    end
end)

on("resource_stopping", close)`,
      ],
    ],
  },
  {
    id: "blips",
    title: "Nearby player markers",
    text: "Player markers are a group toggle for nearby players; for marks at chosen places, use map.marks. Only the folder named playerblips gets this call, so try this in a separate test resources directory instead of the bundled resource. Type /markers twice with another player nearby.",
    files: [
      ["resource.toml", `client_scripts = ["client.luau"]`],
      [
        "client.luau",
        `local enabled = false

register_command("markers", function()
    if not playerblips or not playerblips.enable
        or not playerblips.enable(not enabled) then
        ui.notify("Player markers unavailable")
        return
    end
    enabled = not enabled
    ui.notify(if enabled then "Markers on" else "Markers off")
end)

on("resource_stopping", function()
    if enabled then playerblips.enable(false) end
end)`,
      ],
    ],
  },
  {
    id: "preference",
    title: "Save a preference",
    text: "/compact toggles a saved preference per player. Restart the resource and run it again: you get the opposite answer, because the value survived.",
    files: [
      ["resource.toml", `server_scripts = ["server.luau"]`],
      [
        "server.luau",
        `register_command("compact", function(id)
    local p = player(id)
    if not p then return end
    local key = "compact:" .. p.key
    local value = not store.get(key)
    local ok = pcall(store.set, key, value)
    if not ok then notice(id, "Could not save") return end
    notice(id, if value then "Compact saved" else "Full saved")
end)`,
      ],
    ],
  },
  {
    id: "car",
    title: "One car per player",
    text: "/loaner replaces only the car this resource gave you before, with ten seconds between attempts. If the new car fails, the old one is already gone.",
    files: [
      ["resource.toml", `server_scripts = ["server.luau"]`],
      [
        "server.luau",
        `local cars, nextTry = {}, {}

local function clear(id)
    if cars[id] then remove_object(cars[id]) end
    cars[id] = nil
end

register_command("loaner", function(id)
    local p = player(id)
    if not p or not p.pos then return end
    if now() < (nextTry[id] or 0) then
        notice(id, "Please wait before replacing your car")
        return
    end
    nextTry[id] = now() + 10
    clear(id)
    cars[id] = spawn_car(id, "3d45e1e69ec09232")
    if not cars[id] then notice(id, "No car available") end
end)

on("player_left", function(p)
    clear(p.id)
    nextTry[p.id] = nil
end)

on("resource_stopping", function()
    for _, obj in pairs(cars) do remove_object(obj) end
end)`,
      ],
    ],
  },
  {
    id: "welcome",
    title: "Welcome on join",
    text: "Only the new arrival gets the notice. Players already connected aren’t greeted again when the resource restarts.",
    files: [
      ["resource.toml", `server_scripts = ["server.luau"]`],
      [
        "server.luau",
        `on("player_joined", function(p)
    notice(p.id, "Welcome! Open chat to say hello.")
end)`,
      ],
    ],
  },
  {
    id: "page",
    title: "A page with two buttons",
    text: "/buttons opens a small web page. Count changes a local number; Close or Escape gives control back. If the page stops responding, press Ctrl + Shift + F8.",
    files: [
      [
        "resource.toml",
        `client_scripts = ["client.luau"]
ui_page = "index.html"
files = ["main.js"]`,
      ],
      [
        "client.luau",
        `local n = 0

register_command("buttons", function()
    if not IsNuiReady() then ui.notify("Page not ready") return end
    if not SetNuiFocus(true, true) then return end
    if not SendNUIMessage({ open = true }) then SetNuiFocus(false, false) end
end)

RegisterNUICallback("count", function(_, reply)
    n += 1
    reply({ count = n })
end)

RegisterNUICallback("close", function(_, reply)
    SetNuiFocus(false, false)
    reply({ ok = true })
end)`,
      ],
      [
        "index.html",
        `<!doctype html>
<meta charset="utf-8">
<title>Counter</title>
<main hidden>
  <button id="count">Count</button>
  <button id="close">Close</button>
</main>
<script src="main.js"></script>`,
      ],
      [
        "main.js",
        `const panel = document.querySelector("main");
const count = document.querySelector("#count");

async function post(name) {
  const r = await fetch("/" + name, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  });
  if (!r.ok) throw Error("No reply");
  return r.json();
}

window.addEventListener("message", (e) => {
  if (e.data?.open) panel.hidden = false;
});

count.onclick = async () => {
  try { count.textContent = "Count: " + (await post("count")).count; }
  catch { count.textContent = "Try again"; }
};

async function dismiss() {
  try { if ((await post("close")).ok) panel.hidden = true; }
  catch { count.textContent = "Use Ctrl+Shift+F8"; }
}

document.querySelector("#close").onclick = dismiss;
window.addEventListener("keydown", (e) => {
  if (!panel.hidden && e.key === "Escape") dismiss();
});`,
      ],
    ],
  },
  {
    id: "admin",
    title: "Admin-only announcement",
    text: "A player who isn’t an admin is refused /breaksoon. An admin, or the console typing breaksoon without the slash, sends one fixed line to everyone. Only the server enforces this.",
    files: [
      ["resource.toml", `server_scripts = ["server.luau"]`],
      [
        "server.luau",
        `register_command("breaksoon", function()
    for _, p in ipairs(players()) do
        notice(p.id, "Short break in five minutes.")
    end
end, { restricted = true, help = "Announce a break" })`,
      ],
    ],
  },
];

export default function Examples() {
  return (
    <>
      <div className="eyebrow">Scripting guide</div>
      <h1>Examples</h1>
      <p className="lead">
        Eight complete resources. Each goes in a new folder in the server’s{" "}
        <code>resources</code> directory. In the server console run{" "}
        <code>refresh</code>, then <code>start folder-name</code>, and{" "}
        <code>restart folder-name</code> after each edit. Type the slash
        commands in chat.
      </p>
      <Jump groups={recipes} />
      {recipes.map((r, i) => (
        <section key={r.id} className="recipe">
          <h2 id={r.id}>
            <span className="num">{String(i + 1).padStart(2, "0")}</span>
            {r.title}
          </h2>
          <p>{r.text}</p>
          {r.files.map(([name, code]) => (
            <div className="file" key={name}>
              <div className="fileName">{name}</div>
              <Code>{code}</Code>
            </div>
          ))}
        </section>
      ))}
      <p>
        The bundled resources that ship with the server, such as chat and car,
        are larger examples worth reading. The model hash used above comes from
        the car resource’s list. For limits and every call, see the{" "}
        <Link href="/docs/scripting">scripting overview</Link>.
      </p>
    </>
  );
}
