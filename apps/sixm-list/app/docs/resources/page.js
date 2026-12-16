import Link from "next/link";
import Code from "../Code";
export const metadata = { title: "Your first resource" };
export default function Resources() {
  return (
    <>
      <div className="eyebrow">Scripting guide</div>
      <h1>Your first resource</h1>
      <p>
        A resource is a folder of scripts and settings. This one adds a chat
        command that displays a four-second notification to the player who runs
        it.
      </p>
      <h2>1. Create the manifest</h2>
      <p>
        Start with a <Link href="/docs/hosting">local server</Link>. Make a
        folder named <code>resources/hello</code> beside the server executable.
        Save the following as <code>resource.toml</code> inside that folder.
      </p>
      <Code>{`description = "A welcome message"
version = "1.0"
server_scripts = ["server.luau"]
client_scripts = ["client.luau"]`}</Code>
      <h2>2. Register a command</h2>
      <p>
        Create <code>server.luau</code> in the same folder. The server sends the
        message only to the player who typed the command.
      </p>
      <Code>{`register_command("hello", function(source, args)
  net.emit(source, "hello:welcome", "Welcome to MP Framework!")
end, { help = "Show a welcome message" })`}</Code>
      <h2>3. Display the message</h2>
      <p>
        Save this listener as <code>client.luau</code>. Every joining player
        receives this script, so keep private data on the server.
      </p>
      <Code>{`net.on("hello:welcome", function(message)
  ui.notify(message, 4000)
end)`}</Code>
      <h2>4. Try it out</h2>
      <p>Run these two commands separately in the server console.</p>
      <Code>refresh</Code>
      <Code>start hello</Code>
      <p>
        Join and type <code>/hello</code> in chat. Change the message, then run{" "}
        <code>restart hello</code> in the server console to send the updated
        scripts to connected players.
      </p>
      <h2>5. Keep going</h2>
      <p>
        Add a counter that survives restarts with{" "}
        <Link href="/docs/scripting/server#store">saved data</Link>, greet
        players with the{" "}
        <Link href="/docs/scripting/events">player_joined event</Link>, or copy
        one of the <Link href="/docs/scripting/examples">eight examples</Link>.
        The <Link href="/docs/scripting">scripting overview</Link> explains how
        resources, sides and limits fit together.
      </p>
    </>
  );
}
