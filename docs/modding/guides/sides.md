# Which side does what?

In [hello](../../../examples/hello) the command handler runs once on the server per command. Source 0 is the console; return before trying to find a player. A client menu selection instead runs locally. Open it on one screen: nobody else should see the greeting.

Server and client variables are separate. A local event does not cross the network. If you add a network request, use the sender supplied to the server callback, not an ID in the message. Check the action, zone, permission, timing and target again. Never run text from a button as a command.

Read the [reference](../reference.md) for the difference between on and net.on. Client scripts are public: keep secrets out of them.
