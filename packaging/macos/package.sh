#!/bin/sh
# Builds RobotRun.app from a robotrun-gui binary, then a .dmg and a .tar.gz of it.
#
#   packaging/macos/package.sh <robotrun-gui binary> <version> <output dir>
#
# Signing is optional and driven by the environment:
#   MACOS_SIGNING_IDENTITY   "Developer ID Application: ..." in the keychain; ad-hoc when unset
#   APPLE_ID, APPLE_TEAM_ID, APPLE_APP_PASSWORD
#                            notarize and staple when all three are set (needs the identity)
set -eu

[ $# -eq 3 ] || { echo "usage: $0 <binary> <version> <output dir>" >&2; exit 2; }
binary=$1
version=$2
out=$3
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

app=$work/RobotRun.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/robotrun-gui"
chmod 755 "$app/Contents/MacOS/robotrun-gui"
cp "$root/packaging/icons/robotrun.icns" "$app/Contents/Resources/robotrun.icns"
sed "s/@VERSION@/$version/g" "$root/packaging/macos/Info.plist" >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null

identity=${MACOS_SIGNING_IDENTITY:-}
if [ -n "$identity" ]; then
    codesign --force --options runtime --timestamp --sign "$identity" "$app"
else
    echo "MACOS_SIGNING_IDENTITY is unset: signing ad-hoc (Gatekeeper will warn on downloaded copies)"
    codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

mkdir -p "$out"
stage=$work/dmg
mkdir -p "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
dmg=$out/RobotRun-$version-macos-universal.dmg
rm -f "$dmg"
hdiutil create -volname "RobotRun $version" -srcfolder "$stage" -fs HFS+ -format UDZO "$dmg"

if [ -n "$identity" ]; then
    codesign --force --timestamp --sign "$identity" "$dmg"
    if [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ] && [ -n "${APPLE_APP_PASSWORD:-}" ]; then
        xcrun notarytool submit "$dmg" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" \
            --password "$APPLE_APP_PASSWORD" --wait
        xcrun stapler staple "$dmg"
        # Notarizing the image registered the app's signature too.
        xcrun stapler staple "$app"
    fi
fi

tar -C "$work" -czf "$out/robotrun-gui-macos-universal.tar.gz" RobotRun.app
echo "Wrote $dmg and $out/robotrun-gui-macos-universal.tar.gz"
