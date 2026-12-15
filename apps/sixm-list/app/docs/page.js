import Link from "next/link";
import Download from "./Download";
import Code from "./Code";
export const metadata = { title: "Getting started" };
export default function Guide() {
  return (
    <>
      <h1>Getting started</h1>
      <p>
        To play MP Framework, you’ll need the game installed on your PC and a
        compatible runner with native mods enabled. The client package contains
        the two multiplayer files.
      </p>
      <Download />
      <h2>1. Install the client</h2>
      <p>
        Close the game and runner. Extract the archive and put both DLL files
        directly inside the runner’s mods folder, usually <code>bin/mods</code>.
        Keep only one active copy of each file. Move older versions outside the
        folders the runner scans.
      </p>
      <h2>2. Open the browser</h2>
      <p>
        Launch the game with mods enabled. Press <kbd>F8</kbd> for the in-game
        server browser and <kbd>F9</kbd> for the console. Some launcher profiles
        use <kbd>Home</kbd> and <kbd>F8</kbd> instead.
      </p>
      <p>
        From the <Link href="/servers">web directory</Link>, select a server
        name to check the roster. If you’ve registered join links, choose{" "}
        <strong>Join</strong>. Otherwise use the copy icon beside Join and paste
        the command into the game console.
      </p>
      <h2>3. Meet your friends</h2>
      <p>
        Pick the same server and mode as your friends. Save your progress before
        switching modes. Once connected, press <kbd>T</kbd> and enter{" "}
        <code>/players</code> to check the roster on servers with chat enabled.
      </p>
      <h2>Joining by invitation</h2>
      <p>
        Open the game console and enter the line your host sent. Replace the
        placeholder below with the actual code.
      </p>
      <Code>connect &lt;invite-code&gt;</Code>
      <h2>Optional one-click joining</h2>
      <p>
        If you also have the server tools, open a terminal in their folder and
        run this once for your user account. Keep the game running when you
        choose Join.
      </p>
      <Code>{String.raw`.\sixm-server.exe links install`}</Code>
      <Link href="/docs/troubleshooting">
        Trouble connecting? Check the troubleshooting guide →
      </Link>
    </>
  );
}
