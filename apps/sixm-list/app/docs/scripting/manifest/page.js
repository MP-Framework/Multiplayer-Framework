import Link from "next/link";
import Code from "../../Code";
import { Table, Note } from "../../Api";

export const metadata = { title: "Resource manifest" };

export default function Manifest() {
  return (
    <>
      <div className="eyebrow">Scripting reference</div>
      <h1>Resource manifest</h1>
      <p className="lead">
        Every resource folder has a <code>resource.toml</code> file that says
        what to load and what to send to players. It accepts only the keys on
        this page.
      </p>

      <h2>A complete example</h2>
      <Code>{`description = "Race timer with a scoreboard page"
version = "1.2"
autostart = true

server_scripts = ["shared/util.luau", "server.luau"]
client_scripts = ["shared/util.luau", "client.luau"]

ui_page = "ui/index.html"
files = ["ui/index.html", "ui/app.css", "ui/app.js", "data/tracks.json"]`}</Code>

      <h2>Keys</h2>
      <Table
        head={["Key", "Type", "What it does"]}
        rows={[
          [
            <code key="k">description</code>,
            "string",
            "Shown in the server console’s resources list. Default empty.",
          ],
          [
            <code key="k">version</code>,
            "string",
            "Shown alongside it. Display only. Default empty.",
          ],
          [
            <code key="k">server_scripts</code>,
            "list",
            "Scripts that run only on the server, in list order.",
          ],
          [
            <code key="k">client_scripts</code>,
            "list",
            "Scripts sent to every player and run in their game, in list order.",
          ],
          [
            <code key="k">files</code>,
            "list",
            <>
              Extra files sent to players. Without a page, text you can read
              with <code key="c">files.read</code>. With a page, they become the
              page’s assets. Files alone don’t start a client script.
            </>,
          ],
          [
            <code key="k">ui_page</code>,
            "string",
            <>
              The HTML entry of an optional{" "}
              <Link key="l" href="/docs/scripting/web-pages">
                web page
              </Link>
              . It is packed automatically.
            </>,
          ],
          [
            <code key="k">autostart</code>,
            "boolean",
            <>
              Start with the server. Default true. With false, start it from the
              console.
            </>,
          ],
          [
            <code key="k">[voice]</code>,
            "table",
            <>
              Only for the folder named <code key="c">voice</code>, which also
              needs a client script. See below.
            </>,
          ],
        ]}
      />
      <p>
        Lists default to empty. Paths are relative to the resource folder and
        can’t step outside it with <code>..</code>.
      </p>

      <h2>Folder names</h2>
      <p>
        The folder name is the resource name. Use 1–48 ASCII letters, digits,
        hyphens or underscores. Some bundled behaviour is tied to exact folder
        names, such as <code>voice</code>, <code>playerblips</code>,{" "}
        <code>roster</code>, <code>car-tools</code>, <code>weapons</code> and{" "}
        <code>moderation</code>. Don’t reuse those for your own resources unless
        you are replacing the bundled one.
      </p>

      <h2>Files sent to players</h2>
      <p>
        Client scripts, files and page assets are bundled, cached by hash and
        sent on join. Only package what any player may see.
      </p>
      <Table
        head={["Rule", "Limit"]}
        rows={[
          [
            "Whole bundle, including paths and encoded assets",
            "6 MiB per resource, not per file",
          ],
          ["Page assets, including the entry", "512 distinct files"],
          ["Path length", "240 bytes"],
          [
            "Path characters",
            "ASCII letters, digits, dots, underscores and hyphens, separated by /",
          ],
          [
            "Path segments",
            "No leading or trailing dots, no device names, no paths that differ only by case",
          ],
          ["Text scripts", "UTF-8"],
        ]}
      />
      <p>
        Bundles bigger than 768 KiB stream separately, and binary assets cost
        more to send than text. Names that begin with a dot are kept for the
        loader’s own use.
      </p>

      <h2>Voice settings</h2>
      <p>
        The bundled voice resource reads three talking distances, in metres.
      </p>
      <Code>{`[voice]
whisper_m = 3.0
normal_m = 12.0
shout_m = 30.0`}</Code>
      <p>
        All three are required, each from 1 to 120, and each at least as far as
        the one before.
      </p>

      <Note>
        A folder with no <code>resource.toml</code> but an{" "}
        <code>fxmanifest.lua</code> or <code>__resource.lua</code> loads through
        the{" "}
        <Link href="/docs/scripting/compatibility">
          Lua compatibility layer
        </Link>
        . If both exist, <code>resource.toml</code> wins.
      </Note>
    </>
  );
}
