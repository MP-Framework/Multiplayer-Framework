#!/usr/bin/env bash
# Checks a built libsixm.so before it goes to PengVIn players: it exports
# pengvin_mod_entry, and every symbol it needs comes from the system's C
# library or loader (PengVIn dlopens it RTLD_NOW: anything else fails the load).
# Only strong references (nm type U) must resolve. Weak ones (w) are left null when
# missing, and their users check for that first: Rust's std (pidfd_*, posix_spawn_*),
# aws-lc's OPENSSL_memory_* hooks and sdallocx.
set -euo pipefail
so="${1:?usage: check_pengvin_so.sh <libsixm.so>}"
nm -D --defined-only "$so" | grep -qw pengvin_mod_entry || { echo "pengvin_mod_entry is not exported"; exit 1; }
bad=$(nm -D --undefined-only "$so" | awk '$(NF-1) == "U" {print $NF}' | grep -vE '@(GLIBC|GCC|CXXABI|GLIBCXX)_[0-9.]+$|^__gmon_start__$|^_ITM_|^__cxa_finalize' || true)
if [ -n "$bad" ]; then echo "needs symbols no Linux system gives:"; echo "$bad"; exit 1; fi
needed=$(readelf -d "$so" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p')
echo "needs: $(echo $needed)"
for lib in $needed; do
  case "$lib" in libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|libgcc_s.so.*|ld-linux-x86-64.so.*|libstdc++.so.*) ;;
    *) echo "needs $lib, which a player may not have"; exit 1 ;;
  esac
done
echo "ok: $(basename "$so") exports pengvin_mod_entry and needs only system libraries"
