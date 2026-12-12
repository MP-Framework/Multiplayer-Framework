#!/bin/sh
# The first start writes server.toml, admins.txt and the default resources;
# later starts keep what is there.
set -e
cd /data
sixm-server init >/dev/null
exec sixm-server "$@"
