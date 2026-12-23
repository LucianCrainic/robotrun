import mdx from "@astrojs/mdx";
import { defineConfig } from "astro/config";

export default defineConfig({
  site: "https://luciancrainic.github.io",
  base: "/robotrun/",
  trailingSlash: "always",
  integrations: [mdx()],
  markdown: {
    shikiConfig: { themes: { light: "github-light-high-contrast", dark: "github-dark-high-contrast" }, defaultColor: false },
  },
  // The app's theme, logo and version are read from the rest of the repository.
  vite: { server: { fs: { allow: [".."] } } },
});
