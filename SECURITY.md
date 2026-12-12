# Security and crash reports

## Reporting a problem

- **A crash or bug:** open an issue with the bug report form. Crash reports the mod sends are already
  stripped to fixed words and numbers (no names, places, files or log text), see the README.
- **A security problem** (a way to run code on another player's PC, take over a server, read someone's
  files or traffic, or forge an update): please **don't post it in a public issue**. Use GitHub's
  "Report a vulnerability" button under the Security tab of this repository so only the maintainer sees it.
  If that button is not there, open an issue that says only "security report, please contact me" and
  nothing else, and wait for a reply.

## Before you post logs or crash files

Logs and crash dumps can contain your user name, folder paths, IP addresses and account names. Replace
them with `...` before pasting. Never post a server's invite code, a signing key (`*.key`), a token or a
password. If you do, treat it as leaked and replace it.

## Updates

Updates are signed. The mod installs a new `sixm.dll` only if it carries the release key's signature.
Hosts and launchers that pin their own files can turn automatic updates off: see `docs/UPDATES.md`.

## Supported versions

Only the latest release is supported. Players' mods update themselves; a server host updates by
downloading the newest `sixm-server` zip.
