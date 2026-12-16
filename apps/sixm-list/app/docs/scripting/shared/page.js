import Link from "next/link";
import Code from "../../Code";
import { ApiGroup, Jump, Table, Note } from "../../Api";
import { shared } from "../reference";

export const metadata = { title: "Shared API" };

export default function Shared() {
  const [globals, ...rest] = shared;
  return (
    <>
      <div className="eyebrow">Scripting reference</div>
      <h1>Shared API</h1>
      <p className="lead">
        These work in both server and client scripts. Where a call behaves
        differently on each side, the entry says how.
      </p>
      <Jump
        groups={[
          ...shared,
          { id: "command-callbacks", title: "Command callbacks" },
        ]}
      />
      <ApiGroup group={globals} kind="value" />
      {rest.map((group) => (
        <ApiGroup group={group} key={group.id} />
      ))}

      <h2 id="command-callbacks">Command callbacks</h2>
      <p>
        A command handler is called as <code>fn(source, args, raw)</code>.
      </p>
      <Table
        head={["Argument", "Meaning"]}
        rows={[
          [
            <code key="a">source</code>,
            "On the server, the player who typed it, or 0 for the console. In the game, your own ID, or 0 before you have one.",
          ],
          [
            <code key="a">args</code>,
            "A list of the words after the command, split on whitespace and numbered from 1.",
          ],
          [
            <code key="a">raw</code>,
            "The whole line without its slash, trimmed.",
          ],
        ]}
      />
      <Code>{`register_command("give", function(source, args)
    local target = tonumber(args[1])
    local amount = tonumber(args[2]) or 1
    if not target or not player(target) then
        notice(source, "Usage: /give <player> [amount]")
        return
    end
    notice(target, "You received " .. amount)
end, { help = "Give an item", restricted = true })`}</Code>
      <p>
        If two resources register the same name, the first match wins.
        Restricted commands are refused by the server for anyone who isn’t an
        admin, so a client script can’t bypass them.
      </p>

      <Note>
        Prefix custom event names with your resource name, such as{" "}
        <code>race:start</code>, so they can’t collide with another resource.
        Arguments that cross the network follow the{" "}
        <Link href="/docs/scripting/networking">networking rules</Link>.
      </Note>
    </>
  );
}
