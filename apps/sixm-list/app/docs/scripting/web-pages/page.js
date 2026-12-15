import Link from "next/link";
import Code from "../../Code";
import { ApiGroup, Jump, Table, Note } from "../../Api";
import { pages } from "../reference";

export const metadata = { title: "Web pages" };

const groups = [
  { id: "setup", title: "Add a page" },
  ...pages,
  { id: "browser", title: "In the browser" },
  { id: "focus", title: "Focus and recovery" },
  { id: "controller", title: "Controllers" },
  { id: "limits", title: "Limits" },
];

export default function WebPages() {
  return (
    <>
      <div className="eyebrow">Scripting guide</div>
      <h1>Web pages</h1>
      <p className="lead">
        A client resource can show a transparent HTML, CSS and JavaScript page
        over the game: a shop, a scoreboard, a phone, a full menu. The page
        talks to your client script, and your client script talks to the server.
      </p>
      <Jump groups={groups} />

      <h2 id="setup">Add a page</h2>
      <p>
        Point <code>ui_page</code> at the HTML entry and list every asset it
        loads. Build npm projects into static files first, and bundle libraries
        locally: remote pages and CDN links aren’t loaded. No extra port or web
        server is needed.
      </p>
      <Code>{`client_scripts = ["client.luau"]
ui_page = "ui/index.html"
files = ["ui/index.html", "ui/main.css", "ui/main.js"]`}</Code>
      <p>Then open it from your client script and handle what it sends back.</p>
      <Code>{`RegisterNUICallback("save", function(data, cb)
    if type(data) ~= "table" or type(data.name) ~= "string" then
        cb({ ok = false, error = "Expected a name" })
        return
    end
    net.emit("profile:name", data.name) -- the server checks it again
    cb({ ok = true })
    SetNuiFocus(false, false)
end)

register_command("profile", function()
    if not IsNuiReady() then
        ui.notify("The page is still loading")
        return
    end
    SetNuiFocusKeepInput(false)
    SetNuiFocus(true, true)
    SendNUIMessage({ action = "open" })
end)`}</Code>

      {pages.map((group) => (
        <ApiGroup group={group} key={group.id} />
      ))}

      <h2 id="browser">In the browser</h2>
      <p>
        Messages from <code>SendNUIMessage</code> arrive as ordinary{" "}
        <code>message</code> events. Callbacks are a <code>POST</code> to{" "}
        <code>/name</code> with a JSON body, and the reply is the value your
        Luau handler passed to <code>cb</code>.
      </p>
      <Code>{`window.addEventListener("message", ({ data }) => {
  if (data?.action === "open") openPanel();
});

async function post(name, body = {}) {
  const response = await fetch("/" + name, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.ok) throw new Error("No reply");
  return response.json();
}

const result = await post("save", { name: "Rivera" });`}</Code>
      <p>
        Keep the page background transparent so the game shows through. A page
        can draw a HUD without ever taking focus: hide your panels when a close
        message arrives instead of unloading the page.
      </p>
      <p>
        A page loads the first time you send it a message and may unload when
        idle; <code>nui_ready</code> tells you it is back, so send its state
        again. <code>SetNuiPersistent(true)</code> keeps it loaded,{" "}
        <code>SetNuiVisible</code> hides it without unloading, and{" "}
        <code>SetNuiRect</code> puts it in one part of the window, such as a
        small panel in a corner.
      </p>

      <h2 id="focus">Focus and recovery</h2>
      <p>
        <code>SetNuiFocus(true, true)</code> gives the page the keyboard and
        cursor, and blocks the game’s controls while it has them. Always release
        focus with <code>SetNuiFocus(false, false)</code> when the page closes,
        including when the player presses Escape.
      </p>
      <Table
        head={["If", "Then"]}
        rows={[
          [
            "The F9 console or a built-in menu opens",
            "It takes priority over your page while it is open.",
          ],
          [
            "A page keeps the mouse or keyboard",
            <>
              Type <code key="c">nui release</code> in the F9 console, or press{" "}
              <kbd key="a">Ctrl</kbd> + <kbd key="b">Shift</kbd> +{" "}
              <kbd key="c">F8</kbd>.
            </>,
          ],
          [
            "A page doesn’t appear",
            <>
              F9 <code key="c">nui status</code> lists loaded pages, focus and
              the last error.
            </>,
          ],
          [
            "The resource stops or the player disconnects",
            "The page is removed.",
          ],
        ]}
      />
      <p>
        Pages need the browser helper, which is part of the PC client. If it
        can’t start, the game keeps running without pages, so keep a command or
        panel fallback for anything essential.
      </p>

      <h2 id="controller">Controllers</h2>
      <p>
        While your page is ready, in the foreground and holds the keyboard,
        controller input arrives as messages:
      </p>
      <Code>{`window.addEventListener("message", ({ data }) => {
  if (data?.type !== "sixm-controller") return;
  // data.action: up, down, left, right, accept (A), back (B),
  // secondary (X) or tertiary (Y)
});`}</Code>
      <p>
        Directions come from the D-pad or left stick. Controller input never
        grants focus or network privileges by itself. For modal menus, don’t set
        keep-input.
      </p>

      <h2 id="limits">Limits</h2>
      <Table
        head={["Limit", "Value"]}
        rows={[
          ["Message and reply size", "32 KiB of JSON"],
          ["JSON depth and size", "32 levels, 8192 values"],
          ["Messages waiting for a page that is still loading", "16"],
          ["Callback names per resource", "128"],
          ["Callback reply deadline", "15 seconds"],
          ["Page assets", "512 files, inside the 6 MiB resource bundle"],
        ]}
      />
      <p>Invalid messages can raise an error before they are sent.</p>

      <Note tone="warn">
        <strong>Treat callback data as untrusted.</strong> Anyone can call your
        page’s callbacks with any data. A callback is not permission to change
        anything on the server: send a request and let the server check it. See{" "}
        <Link href="/docs/scripting/networking">Networking and security</Link>.
      </Note>
      <p>
        A complete two-button page is in{" "}
        <Link href="/docs/scripting/examples#page">Examples</Link>.
      </p>
    </>
  );
}
