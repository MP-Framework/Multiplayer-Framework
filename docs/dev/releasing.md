# MP Framework releases

## Build and sign

1. Fetch tags and run `python3 tools/release_ci.py plan` on tested main. With no published releases, the first build uses the next free protocol tag. Raise both build constants and the helper version when changing the helper.
2. Set the source and asset URLs in [host-source.json](../../apps/sixm-launcher/host-source.json) to the intended tag. Run the [release workflow](../../.github/workflows/release.yml) on the reviewed revision. It produces unsigned Windows and Linux artifacts without access to signing keys or publication rights.
3. Verify the workflow revision and both artifact digests. Download the two artifacts into separate `windows-packages` and `linux-server` subdirectories. Review the helper hash against the Windows output and record it in [host.sha256](../../apps/sixm-launcher/host.sha256). The pin must match the exact helper embedded in both launcher and client. Keep the original artifacts for this release.
4. With no existing `release-out` directory, run `python3 tools/release_ci.py stage "$TAG" "$ARTIFACTS" "$KEY_PATH"` from the repository root. Use an existing private signing key outside the checkout. The command checks the trusted key, signs the manifest, verifies its signature and checks the archives. Discard incomplete output if this fails.
5. Review the [download guide](../../.github/release-download.md) and [release notes](../../.github/release-notes.md). Publish only verified files from `release-out` against the reviewed source. Test a fresh install and a second launch, then check the website links. Never publish a client signed with an untrusted key.

## Keep the version numbers distinct

- Compare `BUILD` in [the client updater](../../mods/sixm/src/update.rs) and [larp-net](../../crates/larp-net/src/lib.rs). [net.rs](../../mods/sixm/src/net.rs) has a `server_and_mod_ship_the_same_build` test. The number in an update manifest must exceed the installed build to trigger an upgrade.
- Check [protocol compatibility](network.md) independently. A new release number need not mean a new wire format. Neither the Cargo package version nor the ZIP filename is an updater build number.
- The [release profile](../../Cargo.toml) strips symbols and disables debug information. Remap build paths and check final artifacts for local paths before distribution.

## Verify the package you intend to ship

**Launcher.** [build_launcher.ps1](../../tools/build_launcher.ps1) uses a supplied `-HostDll` or the cached/downloaded host, checks it against [host.sha256](../../apps/sixm-launcher/host.sha256), then builds `sixm-launcher` with a locked release build. It invokes Python to scrub diagnostic paths and runs `--verify-host-package` on the result. `-Offline` requires a supplied or cached pinned host and locally available dependencies. A locally rebuilt DLL is not interchangeable just because its name matches.

[Launcher packaging](../../apps/sixm-launcher/package.ps1) verifies the embedded host again before making `dist/SixM-Windows-Launcher.zip` with the executable, two batch files and README. It refuses to overwrite an existing archive.

**Mod ZIP.** [package_mod.ps1](../../tools/package_mod.ps1) takes `-ClientDll` and `-HostDll`. It checks the host pin, version marker, client size and exact embedded bytes. Increment SIXM_HELPER_VERSION for each changed host. Finalize the helper first, update host.sha256 and host-source.json, then set SIXM_HOST_DLL to that absolute file before build_nui.ps1. Use that same file for both packages. Recheck after scrubbing, before signing. Review the actual client build separately. The script refuses to overwrite `dist/sixm-mod-p11.zip`. Check the archive for `sixm.dll`, `sixm_host.dll`, `README.txt`, `LICENSE.txt`, `RNNOISE-LICENSE.txt` and `host-source.json`.

**Helper update.** For a changed helper, make and pin the first release manually. Keep the same absolute SIXM_HOST_DLL set for the client build, launcher build and signing example. After any scrubbing, run the [embedded-host check](../../tools/verify_client_host.py) against the final client, the finalized helper and the checked-in pin before signing. The signer rechecks the embedded image and adds its host_sha256 to the signed manifest. Older manifests are still readable. A launcher older than the installed helper must verify the signed receipt against the helper itself, independently of any server build pin. Missing proof or equal-version conflicts require the current launcher, not a downgrade. The helper is checked only on cold start. A client hot reload cannot activate a new helper.

**Client self-update.** The [signing example](../../crates/larp-net/examples/sign-update.rs) produces `update.json` with `build` and the SHA-256 of the final `sixm.dll`, plus `update.sig` over those exact JSON bytes. Changing the DLL or reformatting the JSON invalidates the pair. The signing example can create a new identity if missing; that does not establish trust with existing clients. Never include private signing material in a package.

**Server self-update.** A server's console `restart` takes the server program named for its system from the latest release: `sixm-server.exe`, `sixm-server-linux-x86_64`, `sixm-server-linux-aarch64` ([restart.rs](../../apps/sixm-server/src/restart.rs)). It needs `update.json` signed and of a higher build. It then checks the program's SHA-256 against the manifest's `"servers": {"<file name>": "<sha256>"}`. A release without that map, or without the program in it, has no server update (`SHA256SUMS.txt` is not signed, so it is not used). Pass the server programs to the signing example after the out folder to add them to the map: older games ignore the field. Build Linux programs for glibc 2.36 or older (Debian bookworm, the Docker image's base), or the image's entrypoint won't pick them.

**Bundled resources.** A newer server updates the default resources it ships, replacing only versions some build shipped ([bundled.rs](../../apps/sixm-server/src/bundled.rs)). Folders written after this feature carry their own record; for older ones it uses [shipped-resources.txt](../../apps/sixm-server/shipped-resources.txt). Run `python tools/shipped_resources.py` after changing a bundled resource: the server's tests fail while the list lacks a bundled file's current version.

Review the three update assets together. The [update reader](../../crates/larp-net/src/update.rs) checks the signature, requires a newer build and verifies the DLL digest. It bounds text reads at 4 KiB and DLL reads at 64 MiB. The ZIP is not the self-update payload.
The release must serve `sixm.dll` with byte ranges (GitHub does): a download that was cut off asks for the rest only.
A game keeps a finished download in its data folder and checks signature and digest again before each use. When a
release is withdrawn (an older one is the latest again), a game drops the copy it already fetched at its next start,
if it can reach the release then. For the standalone server, use the [hosting guide](../../apps/sixm-server/HOSTING.md).
