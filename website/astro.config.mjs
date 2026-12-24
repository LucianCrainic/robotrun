import { execFileSync } from "node:child_process";
import mdx from "@astrojs/mdx";
import { defineConfig } from "astro/config";

const tags = execFileSync("git", ["tag", "--sort=-v:refname"], { encoding: "utf8" });

export default defineConfig({
  site: "https://luciancrainic.work",
  base: "/robotrun/",
  trailingSlash: "always",
  integrations: [mdx()],
  markdown: {
    shikiConfig: { themes: { light: "github-light-high-contrast", dark: "github-dark-high-contrast" }, defaultColor: false },
  },
  // The app's theme, logo and version are read from the rest of the repository.
  vite: { define: { __TAGS__: JSON.stringify(tags) }, server: { fs: { allow: [".."] } } },
});
