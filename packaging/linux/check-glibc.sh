#!/usr/bin/env bash
# Fail when the binaries in an AppImage or an unpacked app directory need a
# newer glibc (or libstdc++, when it does not bundle its own) than the oldest
# Linux we support.
#
#   packaging/linux/check-glibc.sh RobotRun.AppImage|DIR
#
# The defaults are RHEL 9's: glibc 2.34 and GCC 11's libstdc++ (GLIBCXX_3.4.29).
# Override with MAX_GLIBC / MAX_GLIBCXX. Needs objdump (binutils).
set -euo pipefail

max_glibc=${MAX_GLIBC:-2.34}
max_glibcxx=${MAX_GLIBCXX:-3.4.29}
input=$(realpath "${1:?usage: $0 <AppImage|DIR>}")

if [ -d "$input" ]; then
    root=$input
else
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    (cd "$work" && "$input" --appimage-extract >/dev/null)
    root=$work/squashfs-root
fi

# "<version> <file>" for each symbol version an ELF file needs from `family`.
needs() {
    local family=$1 file
    while IFS= read -r -d '' file; do
        [ "$(head -c 4 "$file" | od -An -c | tr -d ' ')" = '177ELF' ] || continue
        objdump -T "$file" 2>/dev/null |
            grep -o "(${family}_[0-9][0-9.]*)" |
            tr -d '()' | sed "s/^${family}_//" | sort -uV |
            sed "s|\$| ${file#"$root"/}|" || true # files needing nothing from `family`
    done < <(find "$root" -type f -print0)
}

# Fails when the newest version in "<version> <file>" lines on stdin is above `max`.
check() {
    local family=$1 max=$2 newest
    newest=$(sort -V | tail -n 1)
    if [ -z "$newest" ]; then
        echo "$family: no versioned symbols"
        return 0
    fi
    if [ "$(printf '%s\n%s\n' "${newest%% *}" "$max" | sort -V | tail -n 1)" != "$max" ]; then
        echo "::error::${newest#* } needs ${family}_${newest%% *}; the ceiling is ${family}_$max" >&2
        return 1
    fi
    echo "$family: newest needed ${newest%% *} (${newest#* }) <= $max"
}

status=0
needs GLIBC | check GLIBC "$max_glibc" || status=1
if [ -n "$(find "$root" -name 'libstdc++.so.6*' -print -quit)" ]; then
    echo "GLIBCXX: libstdc++ is bundled"
else
    needs GLIBCXX | check GLIBCXX "$max_glibcxx" || status=1
fi
exit $status
