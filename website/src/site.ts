// What the pages share. The versions and the logo come from the apps themselves.
import cargo from "../../Cargo.toml?raw";
import { LOGO_PATH } from "../../crates/robotrun-desktop/ui/src/logo";

export const REPO = "https://github.com/LucianCrainic/robotrun";

/** The repository's tags, newest version first (astro.config.mjs). */
declare const __TAGS__: string;

/** The newest stable release of an app. The two are released apart, so their tags
 * say it. A copy without tags has only the workspace version. */
function release(app: "gui" | "tui") {
  // A pre-release has a '-' after the version, which this skips, as install.sh does.
  const stable = __TAGS__.match(new RegExp(`^${app}-v([\\d.]+)$`, "m")) ?? cargo.match(/^version = "(.+)"$/m)!;
  return { version: stable[1], href: `${REPO}/releases/tag/${app}-v${stable[1]}` };
}
export const RELEASES = [
  { label: "GUI", name: "Desktop app", ...release("gui") },
  { label: "TUI", name: "Terminal app", ...release("tui") },
];
export const ISSUES = `${REPO}/issues`;
export const DISCUSSIONS = `${REPO}/discussions`;
const INSTALLER = "https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh";
export const INSTALL = {
  gui: `curl -fsSL ${INSTALLER} | sh -s -- --desktop`,
  tui: `curl -fsSL ${INSTALLER} | sh`,
};

/** A path of this site, under its base: `link("docs/")`. */
export const link = (path = "") => `${import.meta.env.BASE_URL}${path}`;

/** The logo's pixels, row by row. */
export const PIXELS = [...LOGO_PATH.matchAll(/M(\d+) (\d+)h(\d+)/g)].flatMap(([, x, y, width]) =>
  Array.from({ length: Number(width) }, (_, i) => ({ x: Number(x) + i, y: Number(y) })),
);

export const DOCS = [
  { id: "install", title: "Install" },
  { id: "first-run", title: "Your first run" },
  { id: "desktop", title: "Desktop app" },
  { id: "terminal", title: "Terminal app" },
  { id: "configuration", title: "Configuration" },
];
