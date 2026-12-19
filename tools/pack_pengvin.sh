#!/usr/bin/env bash
# Packs libsixm.so as a PengVIn mod folder (mpframework/: mod.toml, the .so, README.md)
# into <out>/mp-framework-pengvin-linux-x64.tar.gz, with its sha256 beside it.
set -euo pipefail
so="${1:?usage: pack_pengvin.sh <libsixm.so> <out dir>}"
out="${2:?usage: pack_pengvin.sh <libsixm.so> <out dir>}"
here="$(cd "$(dirname "$0")/.." && pwd)"
rm -rf "$out/mpframework" && mkdir -p "$out/mpframework"
cp "$here/mods/sixm/pengvin/mod.toml" "$out/mpframework/"
cp "$so" "$out/mpframework/libsixm.so"
strip --strip-unneeded "$out/mpframework/libsixm.so" 2>/dev/null || true
cp "$here/docs/players/linux-pengvin.md" "$out/mpframework/README.md"
tar -C "$out" --owner=0 --group=0 --numeric-owner -czf "$out/mp-framework-pengvin-linux-x64.tar.gz" mpframework
(cd "$out" && sha256sum mp-framework-pengvin-linux-x64.tar.gz > pengvin.sha256)
cat "$out/pengvin.sha256"
