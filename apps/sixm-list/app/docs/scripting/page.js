import Link from "next/link";
import Code from "../Code";
import { Table, Note } from "../Api";

export const metadata = { title: "Scripting" };

const map = [
  [
    "/docs/resources",
    "Your first resource",
    "A chat command, a saved counter and a notice, in ten minutes.",
  ],
  [
    "/docs/scripting/manifest",
    "Resource manifest",
    "Every resource.toml key, file rules and size limits.",
  ],
  [
    "/docs/scripting/shared",
    "Shared API",
    "Events, commands, timers and JSON on both sides.",
  ],
  [
    "/docs/scripting/server",
    "Server API",
    "Players, messages, saved data, cars and zones.",
  ],
  [
    "/docs/scripting/client",
    "Game API",
    "The local player, movement, appearance and the screen.",
  ],
  [
    "/docs/scripting/input",
    "Input",
    "Keys, rebindable actions, controllers and typed text.",
  ],
  [
    "/docs/scripting/hud",
    "HUD and menus",
    "Text panels, notices, F3 pages and the menu builder.",
  ],
  [
    "/docs/scripting/web-pages",
    "Web pages",
    "HTML, CSS and JavaScript interfaces over the game.",
  ],
  [
    "/docs/scripting/events",
    "Events",
    "Lifecycle, players, frames, hits and bundled resources.",
  ],
  [
    "/docs/scripting/networking",
    "Networking and security",
    "Sending data safely and what never to trust.",
  ],
  [
    "/docs/scripting/examples",
    "Examples",
    "Eight complete resources to copy and change.",
  ],
  [
    "/docs/scripting/compatibility",
    "Lua compatibility",
    "Run and port existing Lua resources.",
  ],
];

export default function Scripting() {
  return (
    <>
      <div className="eyebrow">Scripting</div>
      <h1>Build your own game modes</h1>
      <p className="lead">
        Scripts turn an MP Framework server into your own place: commands, rules,
        chat, menus, cars, saved progress, HUD panels and full web interfaces.
        They are packaged as resources, and every player gets them automatically
        on join. Nobody installs anything.
      </p>

      <div className="flow" aria-label="How a resource reaches players">
        <div>
          <b>server.luau</b>
          <span>Runs once, on the host. Holds the authority.</span>
        </div>
        <i aria-hidden="true">⇄</i>
        <div>
          <b>client.luau</b>
          <span>Runs in every player’s game. Draws and listens.</span>
        </div>
        <i aria-hidden="true">⇄</i>
        <div>
          <b>ui/index.html</b>
          <span>Optional web page over the game.</span>
        </div>
      </div>

      <h2>Resources</h2>
      <p>
        A resource is a folder inside the server’s <code>resources</code>{" "}
        directory with a{" "}
        <Link href="/docs/scripting/manifest">
          <code>resource.toml</code>
        </Link>{" "}
        manifest. The manifest lists server scripts, client scripts, extra files
        and an optional web page. Each resource runs in its own sandbox on each
        side, so one resource can’t read another’s variables or break it.
      </p>
      <Code>{`resources/
  hello/
    resource.toml
    server.luau     -- runs on the server
    client.luau     -- sent to every player
    store.json      -- created by store.set`}</Code>

      <h2>The two sides</h2>
      <Table
        head={["", "Server scripts", "Client scripts"]}
        rows={[
          ["Runs", "Once, on the host", "Once in every player’s game"],
          [
            "Sees",
            "Every connected player, in every zone",
            "You and the players in view",
          ],
          [
            "Can",
            "Kick, save data, spawn cars, move players between zones, cancel hits",
            "Draw panels and pages, read keys, teleport you, change your look",
          ],
          [
            "Talks with",
            <code key="s">net.emit(player, name, ...)</code>,
            <code key="c">net.emit(name, ...)</code>,
          ],
          ["Who can read it", "Only the host", "Every player who joins"],
        ]}
      />
      <p>
        Scripts listed for one side run in order in a single environment. A
        global defined in the first file is visible to the next, which is how a
        shared library file works.
      </p>

      <h2>Managing resources</h2>
      <p>
        Type these in the server console. They take effect for everyone at once.
      </p>
      <Table
        head={["Command", "What it does"]}
        rows={[
          [
            <code key="1">refresh</code>,
            "Looks for new or removed resource folders. Run it after adding one.",
          ],
          [
            <code key="2">start name</code>,
            "Starts a stopped resource. Says so if it is already running.",
          ],
          [
            <code key="3">ensure name</code>,
            "Starts it, or restarts it if it is already running.",
          ],
          [
            <code key="4">restart name</code>,
            "Loads the files again and sends the new client scripts to every player. Nobody needs to rejoin.",
          ],
          [
            <code key="5">stop name</code>,
            "Fires resource_stopping, then removes it from the server and every game.",
          ],
          [
            <code key="6">resources</code>,
            "Lists every resource, whether it runs, its version, its memory and whether players receive it.",
          ],
        ]}
      />
      <p>
        Resources start by themselves when the server starts, unless their
        manifest sets <code>autostart = false</code>. When a resource loads, its
        scripts run top to bottom, then <code>resource_started</code> fires.
        Before it stops or restarts, <code>resource_stopping</code> fires so it
        can release input, hide panels and remove its cars.
      </p>

      <h2>The language</h2>
      <p>
        Scripts are written in Luau, a fast, sandboxed dialect of Lua 5.1 with
        additions such as <code>+=</code>, <code>continue</code> and inline{" "}
        <code>if a then b else c</code> expressions. Files end in{" "}
        <code>.luau</code>.
      </p>
      <Table
        head={["Available", "Not available"]}
        rows={[
          [
            <>
              <code>string</code>, <code>table</code>, <code>math</code>,{" "}
              <code>utf8</code>, <code>bit32</code>, <code>buffer</code>,{" "}
              <code>coroutine</code>, <code>os</code> (time and date)
            </>,
            <>
              <code>require</code>, <code>load</code>, <code>loadstring</code>,{" "}
              <code>dofile</code>, <code>loadfile</code>, <code>getfenv</code>,{" "}
              <code>setfenv</code>, <code>debug</code>,{" "}
              <code>collectgarbage</code>, <code>gcinfo</code>
            </>,
          ],
        ]}
      />
      <p>
        There is no general file, process or web access. Scripts use the
        functions MP Framework provides, which are safe to run on anyone’s PC, and
        can’t call the game’s own functions directly.
      </p>

      <h2>Limits</h2>
      <Table
        head={["Limit", "Game", "Server"]}
        rows={[
          ["Memory per resource", "64 MiB", "256 MiB"],
          ["Time per call (nested calls share it)", "100 ms", "500 ms"],
          [
            "Events and commands per player",
            "60 at once, then 20 a second",
            "—",
          ],
          ["One network message", "1 MiB", "1 MiB"],
          ["Files a player downloads, per resource", "6 MiB", "—"],
          ["Saved data per resource", "—", "4 MiB"],
          ["Cars and objects per owner", "—", "16"],
        ]}
      />
      <p>
        A call that runs too long is stopped with an error. Use short handlers,
        timers and the <code>tick</code> event instead of waiting in a loop.
      </p>

      <Note>
        <strong>Two rules keep a server safe.</strong> Check everything on the
        server: a player can change their own game and send any event with any
        values. And never put secrets in client scripts, because every player
        gets a copy.{" "}
        <Link href="/docs/scripting/networking">
          Read more about networking and security
        </Link>
        .
      </Note>

      <h2>Debugging</h2>
      <Table
        head={["What you see", "What to do"]}
        rows={[
          [<>start fails</>, "The server console names the file and line."],
          [
            "Nothing happens in the game",
            <>
              Press <kbd key="k">F9</kbd>: client script errors and print lines
              appear there.
            </>,
          ],
          [
            "You changed a file and nothing changed",
            <>
              <code key="c">restart name</code> on the server.
            </>,
          ],
          [
            "A new folder isn’t found",
            <>
              Run <code key="c">refresh</code> first.
            </>,
          ],
          [
            "Keyboard or mouse stuck in a page",
            <>
              Type <code key="c">nui release</code> in the F9 console, or press{" "}
              <kbd key="k">Ctrl</kbd> + <kbd key="s">Shift</kbd> +{" "}
              <kbd key="f">F8</kbd>.
            </>,
          ],
        ]}
      />

      <h2>Not available yet</h2>
      <p>
        Scripts can’t yet change ammunition, change clothes or create
        characters and props. If your idea needs one of these, open an issue
        describing what your script needs.
      </p>

      <h2>Reference</h2>
      <div className="docCards">
        {map.map(([href, title, text]) => (
          <Link href={href} key={href}>
            <b>{title}</b>
            <span>{text}</span>
          </Link>
        ))}
      </div>
    </>
  );
}
