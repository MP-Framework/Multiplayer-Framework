import Link from "next/link";
import Code from "../../Code";
import { Jump, Table, Note } from "../../Api";

export const metadata = { title: "HUD and menus" };

const groups = [
  { id: "panels", title: "Text panels" },
  { id: "rows", title: "Row format" },
  { id: "notices", title: "Notices" },
  { id: "f3", title: "Pages in the F3 menu" },
  { id: "builder", title: "The menu builder" },
];

export default function Hud() {
  return (
    <>
      <div className="eyebrow">Scripting guide</div>
      <h1>HUD and menus</h1>
      <p className="lead">
        Show information without writing any HTML. Text panels and notices are
        drawn by the game itself, and the F3 menu can list your resource’s
        actions next to the built-in ones. For full layouts with images and
        animation, use a <Link href="/docs/scripting/web-pages">web page</Link>.
      </p>
      <Jump groups={groups} />

      <h2 id="panels">Text panels</h2>
      <p>
        <code>ui.show(surface, columns, rows)</code> draws a panel of text rows
        on one of two surfaces. Call it again with new rows to update it, and{" "}
        <code>ui.hide(surface)</code> to remove it.
      </p>
      <Table
        head={["Surface", "Where", "Use it for"]}
        rows={[
          [
            <>
              <code>left</code> or <code>menu</code>
            </>,
            "Left side of the screen",
            "Menus and choices",
          ],
          [
            <>
              <code>hud</code> or <code>right</code>
            </>,
            "Top right",
            "Scores, timers and status",
          ],
        ]}
      />
      <p>
        Width is in columns, from 4 to 120. Each surface shows one panel at a
        time. If another resource’s panel is on top, yours waits underneath and
        appears when that one closes; <code>ui.show</code> returns false until
        then. The top-right surface is also unavailable while the F9 console is
        open. <code>ui.hide</code> only removes a panel you own.
      </p>
      <Code>{`local score, started = 0, now()

local function draw()
    local seconds = math.floor(now() - started)
    ui.show("hud", 22, {
        { band = "head", spans = {{0, "RACE"}, {14, "LAP 2/3", "accent"}} },
        { spans = {{0, "Time"}, {14, string.format("%d:%02d", seconds // 60, seconds % 60), "value"}} },
        { spans = {{0, "Score"}, {14, tostring(score), "good"}} },
    })
end

draw()
set_interval(250, draw) -- four updates a second is plenty

on("resource_stopping", function() ui.hide("hud") end)`}</Code>

      <h2 id="rows">Row format</h2>
      <p>
        <code>rows</code> is a list of up to 40 rows. Each row has an optional{" "}
        <code>band</code> and a list of <code>spans</code>. A span is{" "}
        <code>{`{column, text, colour?}`}</code>.
      </p>
      <Table
        head={["Part", "Values"]}
        rows={[
          [
            "band",
            <>
              <code>plain</code> (default), <code>title</code>,{" "}
              <code>selected</code>, <code>rule</code>, <code>head</code>
            </>,
          ],
          ["Spans per row", "The first 32"],
          ["column", "0–200, counted in characters from the left"],
          [
            "text",
            "Up to 200 characters. Prefer ASCII: the fallback renderer can’t draw everything.",
          ],
          [
            "colour",
            <>
              <code>text</code>, <code>heading</code>, <code>dim</code>,{" "}
              <code>value</code>, <code>good</code>, <code>warn</code>,{" "}
              <code>accent</code>, <code>red</code>, or{" "}
              <code>{`{r, g, b}`}</code> with each channel 0–255
            </>,
          ],
        ]}
      />
      <Code>{`ui.show("left", 28, {
    { band = "title", spans = {{0, "Garage"}} },
    { band = "selected", spans = {{0, "> Sports car"}, {20, "$900", "value"}} },
    { spans = {{0, "  Van"}, {20, "$400", "value"}} },
    { band = "rule" },
    { spans = {{0, "Custom colour", {255, 128, 0}}} },
})`}</Code>
      <p>
        For a complete keyboard-driven menu built from panels, see the{" "}
        <Link href="/docs/scripting/examples#menu">
          two-choice menu example
        </Link>
        .
      </p>

      <h2 id="notices">Notices</h2>
      <p>
        <code>ui.notify(text, ms?)</code> shows a short notice in the game. It
        keeps the first 300 characters and lasts 500–15000 ms, 4 seconds by
        default. On the server, <code>notice(id, text)</code> sends a notice to
        one player.
      </p>

      <h2 id="f3">Pages in the F3 menu</h2>
      <p>
        Each client resource can publish one page in the F3 menu. Its title
        appears as a row of the main menu, after the built-in vehicle and
        character pages. When a player picks one of your rows, the menu closes
        and your resource receives a local <code>menu_select</code> event with
        the row’s ID.
      </p>
      <Code>{`local function publish(enabled)
    if type(ui.page) ~= "function" then return end -- older clients
    ui.page({ title = "Trips", rows = {
        { id = "toggle", label = "Join trips", state = enabled },
        { id = "list", label = "Open trips", number = 3 },
        { id = "end", label = "End trip", admin = true },
    }})
end

on("menu_select", function(id)
    if id == "toggle" then net.emit("trips:toggle") end
    -- Handle each known ID. Never run the ID as a command.
end)

on("resource_started", function() publish(false) end)
net.on("trips:state", function(enabled) publish(enabled == true) end)`}</Code>
      <Table
        head={["Field", "Rules"]}
        rows={[
          [
            "title",
            "Non-blank UTF-8 without control characters, up to 48 bytes",
          ],
          ["rows", "A list of 1–100 rows"],
          [
            "id",
            "Unique, case-sensitive, 1–48 ASCII letters, digits, underscores or hyphens",
          ],
          ["label", "Non-blank, up to 80 bytes"],
          [
            "state",
            "Optional boolean, shown as On or Off at the end of the row",
          ],
          [
            "number",
            "Optional whole number from -1000000 to 1000000, shown at the end of the row",
          ],
          ["admin", "Optional boolean. Only admins see the row"],
        ]}
      />
      <p>
        <code>ui.page(table)</code> replaces the whole page and returns true, or
        false for invalid data. <code>ui.page(nil)</code> withdraws it, and
        stopping the resource removes it. Up to 64 resources can publish a page.
      </p>
      <Note tone="warn">
        <strong>A menu row is not a permission.</strong> Admin rows are hidden
        from other players, but anyone can send any event. On the server, check
        the sender, their role, the target, the rate and the current state for
        every request. Publish the confirmed state, not what you hope happened.
      </Note>
      <p>
        The menu takes a snapshot when it opens, so players reopen it to see new
        values. A stale choice may be discarded, so don’t rely on delivery.
        Changing a page’s title, row order, labels, IDs or admin flags
        invalidates earlier selections; updating only state or number does not.
        Keep one stable ID per action and never reuse it for a different target.
        Keep a slash command for every action too, for players on older clients.
      </p>

      <h2 id="builder">The menu builder</h2>
      <p>
        For a richer menu with toggles, sliders and text fields, the{" "}
        <code>examples/nui_mod_menu</code> resource includes a builder. You
        describe pages and rows in a Luau table; it draws them on a ready-made
        web page and validates every selection before your handler runs. No HTML
        or JavaScript is needed.
      </p>
      <Code>{`-- resource.toml
client_scripts = ["menu.luau", "client.luau"]
ui_page = "ui/index.html"
files = ["ui/index.html", "ui/menu.css", "ui/menu.js"]`}</Code>
      <Code>{`-- client.luau
local prefs = SixMModMenu.new({
    title = "Preferences",
    pages = {
        main = {
            title = "Player preferences",
            items = {
                { id = "tips", kind = "toggle", label = "Show tips", value = true,
                  onSelect = function(on) return true, on and "Tips on" or "Tips off" end },
                { id = "scale", kind = "slider", label = "HUD scale",
                  min = 75, max = 125, step = 5, value = 100,
                  onSelect = function(v) return true, "Scale " .. v .. "%" end },
                { id = "help", kind = "submenu", label = "Help", page = "help" },
            },
        },
        help = {
            title = "Help",
            items = {
                { id = "chat", kind = "button", label = "Show chat key",
                  onSelect = function() return true, "Press T to chat" end },
            },
        },
    },
})
register_command("prefs", prefs.toggle, { help = "Open preferences" })`}</Code>
      <Table
        head={["Row kind", "Fields", "Handler receives"]}
        rows={[
          [
            <code key="k">button</code>,
            "label, optional detail and actionLabel",
            "nothing",
          ],
          [<code key="k">toggle</code>, "value (boolean)", "the new boolean"],
          [
            <code key="k">choice</code>,
            <>
              value and options, a list of <code key="c">{`{id, label}`}</code>
            </>,
            "the chosen option ID",
          ],
          [
            <code key="k">slider</code>,
            "min, max, step, value",
            "the number; left and right adjust it",
          ],
          [
            <code key="k">text</code>,
            "value, maxLength (1–160), optional placeholder",
            "the string",
          ],
          [
            <code key="k">submenu</code>,
            <>page, the key of another page; optional actionLabel</>,
            "—",
          ],
          [
            <code key="k">section</code>,
            "label; a heading with no action",
            "—",
          ],
          [
            <code key="k">info</code>,
            "label, optional detail and a short value; read only",
            "—",
          ],
        ]}
      />
      <p>
        Handlers return <code>true, "status"</code> or{" "}
        <code>false, "reason"</code>. The object returned by <code>new</code>{" "}
        has <code>open</code>, <code>close</code>, <code>toggle</code> and{" "}
        <code>refresh</code>. Rows can be <code>disabled</code>, and a menu’s
        optional <code>onBack</code> function runs when the player backs out of
        the first page; return true from it to keep the menu open. On a
        controller, the D-pad or left stick moves, A activates, B goes back and
        X closes. Values only live for the session unless your handler saves
        them, and the server still has to check anything that matters.
      </p>
    </>
  );
}
