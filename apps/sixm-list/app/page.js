import Link from "next/link";
import {
  ArrowRight,
  BookOpen,
  Car,
  Compass,
  Gamepad2,
  Lock,
  MessageSquare,
  Mic,
  Plus,
  RefreshCw,
  Server,
  Terminal,
  Flag,
  Check,
} from "lucide-react";
import Terrain from "./Terrain";
import Download from "./docs/Download";
import { LiveProvider, LiveStats, LiveServers } from "./Live";
import "./home.css";

const features = [
  [
    Mic,
    "Proximity voice",
    "On voice servers, hold N to talk to the people around you. Whisper, talk or shout to change who hears.",
  ],
  [
    MessageSquare,
    "Chat your way",
    "Talk to everyone, only to players nearby, or whisper to one person.",
  ],
  [
    Car,
    "Vehicles and characters",
    "Press F3 to pick a car or a character. Other players see your outfit too.",
  ],
  [
    Flag,
    "Race your friends",
    "Type /race, line up on the grid and go on the countdown. Checkpoints, a live leaderboard and the finish order come with the server.",
  ],
  [
    Compass,
    "In-game browser",
    "Press F8 to search servers, filter by mode and join without leaving the game.",
  ],
  [
    Gamepad2,
    "Controller ready",
    "The browser, menus and chat work on a controller, and every shortcut can be rebound.",
  ],
  [
    Lock,
    "Private or public",
    "Keep a session at home, invite friends with a code, or list it for everyone.",
  ],
  [
    RefreshCw,
    "Always current",
    "Install once. The client keeps itself up to date from then on.",
  ],
];

const creator = [
  "Restart a resource and every player gets the new version at once",
  "Text panels, F3 menu pages and full HTML interfaces",
  "Saved data, cars, zones and control over every hit",
  "Many existing Lua resources run as they are",
];

const steps = [
  [
    "Download the server",
    "Extract it into a folder of its own. The host doesn’t need the game installed.",
  ],
  [
    "Run start.bat",
    "Choose Home, give your server a name and test it on your own network.",
  ],
  [
    "Choose who can join",
    <>
      Type <code key="a">who friends</code> and <code key="b">invite</code> to
      share a private code, or <code key="c">who everyone</code> to list it
      here.
    </>,
  ],
];

const questions = [
  [
    "Is MP Framework free?",
    "Yes. MP Framework is free and open source, for players and hosts alike.",
  ],
  [
    "Can I play with just my friends?",
    "Yes. Choose Friends when starting your server, then type invite in its console. Share the resulting command privately. Anyone with the code or address can connect.",
  ],
  [
    "Do I need a separate computer to host?",
    "You can run a server on the same machine you play on. Keep its console open while your friends are connected.",
  ],
  [
    "Can I change how my server plays?",
    "Yes. Resources are small scripts that control features such as chat, rules and menus. The server sends client scripts to players when they join.",
  ],
  [
    "Can I use a controller?",
    "Yes. The browser, menus and chat all work on a controller. Type /rebinds in chat to change any shortcut on keyboard or controller.",
  ],
  [
    "What does a server learn about me?",
    "Your chosen name, a public identity key, your network address and your gameplay, such as position and vehicle. Chat and voice pass through the server, so only join hosts you trust.",
  ],
];

// A small Luau highlighter, run at build time.
const KEYWORDS = new Set(
  "local function end if then else elseif return for in do not and or nil true false while".split(
    " ",
  ),
);
function highlight(src) {
  const parts = [];
  const re =
    /(--[^\n]*)|("(?:[^"\\]|\\.)*")|(\b\d+(?:\.\d+)?\b)|(\b[A-Za-z_][\w.]*\b)/g;
  let last = 0;
  for (const m of src.matchAll(re)) {
    if (m.index > last) parts.push(src.slice(last, m.index));
    const [text, comment, string, number, word] = m;
    const cls = comment
      ? "c"
      : string
        ? "s"
        : number
          ? "n"
          : KEYWORDS.has(word)
            ? "k"
            : /^(on|net\.on|net\.emit|register_command|notice|players|ui\.notify|store\.get|store\.set|pcall|voice\.set_mode|string\.lower|string\.format)$/.test(
                  word,
                )
              ? "f"
              : null;
    parts.push(
      cls ? (
        <span className={cls} key={m.index}>
          {text}
        </span>
      ) : (
        text
      ),
    );
    last = m.index + text.length;
  }
  parts.push(src.slice(last));
  return parts;
}

// Copied verbatim from the bundled god resource (sixm-server/resources/god/client.luau).
const sampleCode = `-- Does what the server's god script says, and answers once the game has
-- done it (a game too old for god mode has no \`god\`, and says so).
local waiting
net.on("god:set", function(want)
	local on = want == true
	if type(god) ~= "function" or type(god_state) ~= "function" then
		waiting = nil
		return net.emit("god:done", on, false)
	end
	god(on)
	waiting = on
end)
on("tick", function()
	if waiting ~= nil and god_state() == waiting then
		net.emit("god:done", waiting, true)
		waiting = nil
	end
end)
on("resource_started", function() net.emit("god:hello") end)`;

export default function Home() {
  return (
    <main className="home">
      <section className="splash">
        <Terrain />
        <div className="wrap">
          <div className="eyebrow">
            <b /> Community multiplayer
          </div>
          <h1>
            Multiplayer,
            <br />
            <span>your way.</span>
          </h1>
          <p>
            Join friends on community servers, host your own world, or build a
            new game mode with MP Framework.
          </p>
          <div className="actions">
            <Link className="action" href="/servers">
              <Compass />
              Browse servers
            </Link>
            <Link className="action outline" href="/docs">
              <BookOpen />
              Read the docs
            </Link>
          </div>
        </div>
      </section>

      <LiveProvider>
        <section className="wrap hStrip">
          <LiveStats />
        </section>

        <section className="wrap hSection">
          <div className="hHead">
            <div className="eyebrow">
              <b /> Play
            </div>
            <h2>Everything you need to play together</h2>
            <p>
              See each other, drive together, talk and team up. MP Framework adds
              the multiplayer and stays out of your way.
            </p>
          </div>
          <div className="hFeatures">
            {features.map(([Icon, title, text]) => (
              <div className="hFeature" key={title}>
                <Icon />
                <h3>{title}</h3>
                <p>{text}</p>
              </div>
            ))}
          </div>
        </section>

        <section className="wrap hSection">
          <div className="sectionHead">
            <div>
              <div className="eyebrow">
                <b /> Live now
              </div>
              <h2>Busiest servers</h2>
            </div>
            <Link href="/servers">
              Browse all servers <ArrowRight />
            </Link>
          </div>
          <LiveServers />
        </section>
      </LiveProvider>

      <section className="hBuild">
        <div className="wrap hSplit">
          <div>
            <div className="eyebrow">
              <b /> Create
            </div>
            <h2>Your server, your rules</h2>
            <p>
              Every server is made of resources: small scripts the server sends
              to its players. Write a few lines and you have a new command, a
              new menu or a whole new game mode. Nobody installs anything.
            </p>
            <ul className="hChecks">
              {creator.map((c) => (
                <li key={c}>
                  <Check /> {c}
                </li>
              ))}
            </ul>
            <div className="actions">
              <Link className="action" href="/docs/scripting">
                <Terminal />
                Start scripting
              </Link>
              <Link className="action outline" href="/docs/scripting/examples">
                See examples
              </Link>
            </div>
          </div>
          <div
            className="hCode"
            aria-label="Code from the bundled god mode resource"
          >
            <div className="hCodeBar">
              <span className="hFile">resources/god/client.luau</span>
              <span className="hShips">Included with the server</span>
            </div>
            <pre>{highlight(sampleCode)}</pre>
          </div>
        </div>
      </section>

      <section className="wrap hSection">
        <div className="hHead">
          <div className="eyebrow">
            <b /> Host
          </div>
          <h2>Your own server in three steps</h2>
          <p>
            Run it on the PC you play on or on a separate machine. It is free,
            and you decide who gets in.
          </p>
        </div>
        <ol className="hSteps">
          {steps.map(([title, text], i) => (
            <li key={title}>
              <span className="hNum">{i + 1}</span>
              <h3>{title}</h3>
              <p>{text}</p>
            </li>
          ))}
        </ol>
        <div className="actions hHostActions">
          <Download server />
          <Link className="action outline" href="/docs/hosting">
            <Server />
            Hosting guide
          </Link>
        </div>
      </section>

      <section className="wrap questions" id="faq">
        <div>
          <div className="eyebrow">
            <b /> FAQ
          </div>
          <h2>Common questions</h2>
          <Link href="/docs/troubleshooting">
            Troubleshoot a connection <ArrowRight />
          </Link>
        </div>
        <div>
          {questions.map(([q, a]) => (
            <details key={q}>
              <summary>
                {q}
                <Plus />
              </summary>
              <p>{a}</p>
            </details>
          ))}
        </div>
      </section>

      <section className="wrap hCta">
        <h2>
          Ready to <span>play?</span>
        </h2>
        <p>Download the client, press F8 in the game and pick a server.</p>
        <div className="actions">
          <Download />
          <Link className="action outline" href="/docs">
            <BookOpen />
            Setup guide
          </Link>
        </div>
      </section>
    </main>
  );
}
