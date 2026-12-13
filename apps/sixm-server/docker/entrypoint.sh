#!/bin/sh
# The first start writes server.toml, admins.txt and the default resources;
# later starts keep what is there.
#
# `restart` in the console may have downloaded a newer build into
# $SIXM_UPDATE_DIR (in the data volume) and exited for the restart policy to
# start the container again. The image's program says which to run: that
# one only if it is newer than the image's, runs, and hasn't failed to
# start before; else its own.
set -e
cd /data
own=/usr/local/bin/sixm-server
bin=$("$own" pick-binary) || bin=$own
[ -x "$bin" ] || bin=$own
if [ "$bin" != "$own" ] && ! "$bin" init >/dev/null; then
    echo "the downloaded build's init failed: running the image's own build" >&2
    echo init > "$SIXM_UPDATE_DIR/failed" || true
    bin=$own
fi
if [ "$bin" = "$own" ]; then
    "$own" init >/dev/null
fi
exec "$bin" "$@"
