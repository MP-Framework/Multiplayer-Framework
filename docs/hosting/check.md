# Checking a host

From your usual local server folder run `sixm-server check`. Put launch
options first, for example `sixm-server --config staging.toml check`.
No setup wizard runs. Missing default settings use flags and defaults;
a missing explicitly requested file is an error. Fix **broken** items
first. **Look at this** includes unknowns, not just failures.

Type `check` alone in the server window for the actual UDP port and the
last automatic router result. A different port can explain a stale
forwarding rule. A mapping does not prove an outside join. The check
recognises direct and strict reports when visible in the usual status;
a mapping or public override may hide that information. No new probe
runs against the network. The clock check catches implausible years only.

Before startup, the check briefly binds the numeric UDP endpoint and
releases it without sending anything. It skips names and automatic ports.
Success cannot reserve the port or prove friends can join.

Both commands read Windows Firewall through local Windows PowerShell
without elevation or edits. They report active profiles' firewall state
and look for an exact program path across all rules, even disabled,
outbound or blocking ones. An entry does not mean permission; no match
does not rule out a port rule or a different spelling of the same path.
If unavailable, check inbound UDP manually on the active network.

The disk check reads settings and bundled resource files only (local
relative paths, UTF-8, up to 128 KiB each; no links or parent paths).
Use a trusted local folder. It skips custom extras and ignores line-ending
differences. Changed files might be newer or customised; compare with
[clean defaults](updates.md) before replacing anything. The running
check reads disk settings for syntax and types, not for live values;
it compares the resource directory selected at launch.

Only the check lines are redacted. Normal server messages can appear
between them. Do not share the whole console.
