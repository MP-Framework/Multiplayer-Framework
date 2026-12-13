# First resource in ten minutes

Use a fresh local test folder with the default resources directory. Keep the stock chat and peds resources for slash commands and F3. See [hosting](../../../apps/sixm-server/HOSTING.md).

1. From that working folder, run `sixm-server init` if it has not been set up. Then run `sixm-server new workshop`. It creates a manifest and two blank scripts in resources/workshop. It never updates an existing folder. The names voice and weapons need extra setup and are reserved, even with different capitalization. Use a trusted working folder, not a link or a directory shared with untrusted writers.
2. Copy the contents of [hello](../../../examples/hello) into that fresh workshop folder. Read resource.toml: one script runs on the server and one on each client.
3. Start `sixm-server` for local testing. Type `demohello` at its console. Look for "Hello from the server". Join in free roam; type `/demohello` and open F3 > Greeting > Say hello here.
4. Change the notice in server.luau, save and type `restart workshop` at the server console. Repeat the slash command. Do not install hello twice: it registers the same command.

Next: [sides](sides.md), [saving](saving.md), [menus](menus.md), [jobs](jobs.md), [mistakes](mistakes.md).
