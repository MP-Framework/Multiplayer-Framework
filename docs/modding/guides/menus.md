# Add a menu row

Open [hello/client.luau](../../../examples/hello/client.luau). The resource publishes a whole page on startup. Change the row label, leave its ID alone and restart the resource. Reopen F3 to see it.

A row sends menu_select to this client resource. Only the known ID produces a local notification. A missing page function does not stop the server command. Stop the resource and check that the entry disappears.

For limits, stable IDs and admin rows, see [menu pages](../menu-pages.md). A hidden row is not a permission check.
