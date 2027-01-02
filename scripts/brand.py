#!/usr/bin/env python3
"""RobotRun's logo: a pixel-art robot head, drawn on a grid below.

Edit GRID, then run `python3 scripts/brand.py` to rewrite every file
drawn from it:

  docs/brand/robotrun-mark.svg                    the head alone (teal, no background)
  docs/brand/robotrun-icon.svg                    the app icon: the head on a dark tile
  docs/brand/readme-banner.svg                    the README banner (between its mark markers)
  crates/robotrun-desktop/ui/public/robotrun.svg  the UI's favicon
  crates/robotrun-desktop/ui/src/logo.ts          the path the UI draws in its brand mark

A development build has its own icon, so an installed dev build is told
apart from a release at a glance: the head in amber, over a pixel "DEV".

  docs/brand/robotrun-icon-dev.svg                    the development app icon
  crates/robotrun-desktop/ui/public/robotrun-dev.svg  the development favicon

With `--icons` it also renders the desktop app's bitmap icons from
robotrun-icon.svg and robotrun-icon-dev.svg (needs rsvg-convert; the .icns
needs macOS's iconutil, and the .ico the desktop app's `pnpm install`):

  crates/robotrun-desktop/icons/       32x32, 128x128, 128x128@2x, icon.png, icon.icns, icon.ico
  crates/robotrun-desktop/icons/dev/   the same for development builds

Each size is rendered from the SVG rather than scaled down from a large
PNG, so the pixel edges stay sharp.
"""
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

# '#' is a pixel. 14 × 10: an antenna, a head with rounded corners, two eyes.
GRID = """
......##......
......##......
.############.
##############
###..####..###
###..####..###
##############
##############
.############.
.############.
"""

# A development build's label, 3 × 5 letters a pixel apart.
DEV = """
##..###.#.#
#.#.#...#.#
#.#.##..#.#
#.#.#...#.#
##..###..#.
"""

TEAL = "#0af7da"
AMBER = "#ffb547"
TILE = "#0e151b"
ROOT = Path(__file__).resolve().parents[1]


def rows(grid=GRID):
    return [row for row in grid.strip("\n").split("\n")]


def path(unit=1, x0=0, y0=0, grid=GRID):
    """One subpath per horizontal run of pixels, in whole units."""
    parts = []
    for y, row in enumerate(rows(grid)):
        x = 0
        while x < len(row):
            if row[x] != "#":
                x += 1
                continue
            start = x
            while x < len(row) and row[x] == "#":
                x += 1
            w = (x - start) * unit
            parts.append(f"M{x0 + start * unit} {y0 + y * unit}h{w}v{unit}h-{w}z")
    return "".join(parts)


WIDTH, HEIGHT = len(rows()[0]), len(rows())


def mark():
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH * 16}" height="{HEIGHT * 16}" '
        f'viewBox="0 0 {WIDTH} {HEIGHT}" shape-rendering="crispEdges" role="img" aria-label="RobotRun">\n'
        f'  <path fill="{TEAL}" d="{path()}"/>\n</svg>\n'
    )


def icon():
    # Apple's icon grid: an 824 px tile inset 100 px in a 1024 px canvas.
    unit = 40
    x0 = 512 - WIDTH * unit // 2
    y0 = 512 - HEIGHT * unit // 2
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024" '
        'shape-rendering="crispEdges" role="img" aria-label="RobotRun">\n'
        f'  <rect x="100" y="100" width="824" height="824" rx="185" fill="{TILE}" shape-rendering="geometricPrecision"/>\n'
        f'  <path fill="{TEAL}" d="{path(unit, x0, y0)}"/>\n</svg>\n'
    )


def dev_icon():
    # The head raised to make room for "DEV" under it; both centred on the tile.
    unit, label_unit, gap = 40, 24, 64
    label_w, label_h = len(rows(DEV)[0]) * label_unit, len(rows(DEV)) * label_unit
    top = 512 - (HEIGHT * unit + gap + label_h) // 2
    x0 = 512 - WIDTH * unit // 2
    label_y = top + HEIGHT * unit + gap
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024" '
        'shape-rendering="crispEdges" role="img" aria-label="RobotRun development build">\n'
        f'  <rect x="100" y="100" width="824" height="824" rx="185" fill="{TILE}" shape-rendering="geometricPrecision"/>\n'
        f'  <path fill="{AMBER}" d="{path(unit, x0, top)}"/>\n'
        f'  <path fill="{AMBER}" d="{path(label_unit, 512 - label_w // 2, label_y, DEV)}"/>\n</svg>\n'
    )


def favicon(color=TEAL):
    # A 16 px grid, so the head lands on whole pixels at 16, 32 and 48 px.
    x0 = (16 - WIDTH) // 2
    y0 = (16 - HEIGHT) // 2
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" shape-rendering="crispEdges">\n'
        f'  <rect width="16" height="16" rx="3" fill="{TILE}" shape-rendering="geometricPrecision"/>\n'
        f'  <path fill="{color}" d="{path(1, x0, y0)}"/>\n</svg>\n'
    )


def banner(text):
    # The head in the banner's 248 px square (inside its corner brackets), 14 px a pixel.
    unit = 14
    x0 = 50 + (248 - WIDTH * unit) // 2
    y0 = 44 + (248 - HEIGHT * unit) // 2
    block = (
        "<!-- mark:start (scripts/brand.py) -->\n"
        f'    <path fill="{TEAL}" shape-rendering="crispEdges" d="{path(unit, x0, y0)}"/>\n'
        "    <!-- mark:end -->"
    )
    new, count = re.subn(r"<!-- mark:start.*?<!-- mark:end -->", block, text, flags=re.S)
    if count != 1:
        raise SystemExit("readme-banner.svg has no mark:start/mark:end markers")
    return new


def logo_ts():
    return (
        "// Generated by scripts/brand.py from its pixel grid: edit the grid there.\n"
        f"export const LOGO_WIDTH = {WIDTH};\n"
        f"export const LOGO_HEIGHT = {HEIGHT};\n"
        f'export const LOGO_PATH = "{path()}";\n'
    )


def icons():
    desktop = ROOT / "crates/robotrun-desktop/icons"
    render_icons(ROOT / "docs/brand/robotrun-icon.svg", desktop)
    (desktop / "dev").mkdir(exist_ok=True)
    render_icons(ROOT / "docs/brand/robotrun-icon-dev.svg", desktop / "dev")


def render_icons(svg, desktop):

    def render(size, out):
        subprocess.run(["rsvg-convert", "-w", str(size), "-h", str(size), str(svg), "-o", str(out)], check=True)

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        iconset = tmp / "robotrun.iconset"
        iconset.mkdir()
        for size in (16, 32, 128, 256, 512):
            render(size, iconset / f"icon_{size}x{size}.png")
            render(size * 2, iconset / f"icon_{size}x{size}@2x.png")
        subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(tmp / "icon.icns")], check=True)
        shutil.copy(tmp / "icon.icns", desktop / "icon.icns")
        # Windows: Tauri's own tool knows which sizes an .ico needs, and how.
        render(1024, tmp / "icon.png")
        tauri = ["pnpm", "tauri", "icon", str(tmp / "icon.png"), "-o", str(tmp / "tauri")]
        subprocess.run(tauri, cwd=ROOT / "crates/robotrun-desktop", check=True)
        shutil.copy(tmp / "tauri/icon.ico", desktop / "icon.ico")
    for size, name in ((32, "32x32.png"), (128, "128x128.png"), (256, "128x128@2x.png"), (512, "icon.png")):
        render(size, desktop / name)
    print(f"wrote the desktop icons in {desktop.relative_to(ROOT)}")


def main():
    out = {
        "docs/brand/robotrun-mark.svg": mark(),
        "docs/brand/robotrun-icon.svg": icon(),
        "docs/brand/robotrun-icon-dev.svg": dev_icon(),
        "crates/robotrun-desktop/ui/public/robotrun.svg": favicon(),
        "crates/robotrun-desktop/ui/public/robotrun-dev.svg": favicon(AMBER),
        "crates/robotrun-desktop/ui/src/logo.ts": logo_ts(),
    }
    banner_path = ROOT / "docs/brand/readme-banner.svg"
    out["docs/brand/readme-banner.svg"] = banner(banner_path.read_text())
    for name, text in out.items():
        (ROOT / name).write_text(text)
        print(f"wrote {name}")
    if "--icons" in sys.argv[1:]:
        icons()


if __name__ == "__main__":
    main()
