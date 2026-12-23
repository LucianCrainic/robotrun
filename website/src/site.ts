// What the pages share. The version and the logo come from the app itself.
import cargo from "../../Cargo.toml?raw";
import { LOGO_PATH } from "../../crates/robotrun-desktop/ui/src/logo";

export const VERSION = cargo.match(/^version = "(.+)"$/m)![1];
export const REPO = "https://github.com/LucianCrainic/robotrun";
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
