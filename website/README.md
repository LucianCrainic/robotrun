# RobotRun's website

The landing page, documentation, FAQ and philosophy, as a static site built with
[Astro](https://astro.build). You need Node 22 or later and [pnpm](https://pnpm.io/installation).

```sh
cd website
pnpm install
pnpm dev      # http://localhost:4321/robotrun/
pnpm build    # type-check, then write dist/
```

## Where things are

| Path | What it holds |
| --- | --- |
| `src/pages/` | The landing page, FAQ and philosophy |
| `src/content/docs/` | The documentation pages. Their order is in `src/site.ts` |
| `src/components/` | The first screen (`Hero.astro`), the monitor's film, the terminal session and the other parts |
| `src/assets/shots/`, `public/media/`, `src/data/` | Recordings of the real apps |
| `src/assets/logos/` | Logos of the editors and terminals on the first screen, from [Devicon](https://devicon.dev) (VS Code, IntelliJ IDEA) and [Simple Icons](https://simpleicons.org) (the others, Robot Framework and GitHub) |
| `capture/` | The scripts that make those recordings |

Some of the site is read from the rest of the repository, so it has one source:
the version of each app (its newest `gui-v` or `tui-v` tag), the colors (`crates/robotrun-desktop/ui/src/theme.css`),
the logo (`ui/src/logo.ts`) and the configuration reference (`docs/configuration.md`).

By hand, when they change: the feature table and its keys (`src/pages/index.astro`),
the shortcuts in the docs, and the systems each release is tested on
(`src/components/Testers.astro`, from `packaging/verify/`).

## Record the apps again

Do this when a release changes how the apps look. It needs Chrome, ffmpeg, Python
with `pyte`, and `pnpm install` in both `crates/robotrun-desktop` and here.
Record a release build, so that no `DEV` badge shows.

```sh
(cd crates/robotrun-desktop && pnpm build)
ROBOTRUN_CHANNEL=release cargo build --release -p robotrun -p robotrun-desktop \
  --no-default-features --features robotrun-desktop/web --bin robotrun --bin robotrun-web

# A made-up web shop with a virtual environment, one copy for each recording,
# in home directories of their own.
for app in gui tui; do
  python3 website/capture/make_suite.py /tmp/capture-$app/webshop
  python3 -m venv /tmp/capture-$app/webshop/.venv
  /tmp/capture-$app/webshop/.venv/bin/pip install robotframework
done

node website/capture/gui.mjs target/release/robotrun-web /tmp/capture-gui/webshop /tmp/capture-gui /tmp/recordings
python3 website/capture/tui.py target/release/robotrun /tmp/capture-tui/webshop /tmp/capture-tui /tmp/recordings
```

Then copy the `.webp` files to `src/assets/shots/`, the `.mp4` files to
`public/media/` and the `.json` files to `src/data/`. Look at every picture
before you commit it: a screen can show a path or a name of your machine.

## Publish

The `website` workflow builds the site for every change that touches it. A release of
either app publishes it from `develop`, with the new version. To publish at another
time, start it by hand on `develop` (**Actions → Website → Run workflow**).
It deploys to GitHub Pages, which must first be turned on once:
**Settings → Pages → Source: GitHub Actions**.
