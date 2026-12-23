import { defineCollection } from "astro:content";
import { glob } from "astro/loaders";
import { z } from "astro/zod";

export const collections = {
  docs: defineCollection({
    loader: glob({ pattern: "*.mdx", base: "./src/content/docs" }),
    schema: z.object({ description: z.string() }),
  }),
  // The configuration reference is the repository's own docs/configuration.md.
  reference: defineCollection({ loader: glob({ pattern: "configuration.md", base: "../docs" }) }),
};
