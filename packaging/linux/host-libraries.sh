# shellcheck shell=bash
# Sourced by the desktop app's AppRun (packaging/linux/appdir.sh adds it).
#
# WebKitGTK needs a libstdc++ and a FreeType that RHEL 9 is too old for, so the
# app carries both. They must not hide a newer host's: its Mesa needs its own
# libstdc++, and without Mesa WebKit cannot draw. So each is used only where
# the host's copy lacks what WebKitGTK needs.

# Whether the host's library $1 contains the string $2.
host_library_has() {
    local dir
    for dir in /usr/lib64 "/usr/lib/$(uname -m)-linux-gnu" /usr/lib; do
        if [ -e "$dir/$1" ]; then
            grep -qF "$2" "$dir/$1"
            return
        fi
    done
    return 1
}

fallback=$APPDIR/usr/lib/fallback
host_library_has libstdc++.so.6 GLIBCXX_3.4.30 ||
    export LD_LIBRARY_PATH="$fallback/libstdc++${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
host_library_has libfreetype.so.6 FT_Get_Color_Glyph_Paint ||
    export LD_LIBRARY_PATH="$fallback/freetype${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
unset fallback
