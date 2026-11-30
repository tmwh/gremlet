import { defineConfig } from "@lingui/conf";

export default defineConfig({
  locales: ["en"],
  sourceLocale: "en",
  catalogs: [
    {
      path: "<rootDir>/src/locales/{locale}/messages",
      include: ["<rootDir>/src", "<rootDir>/../../packages/ui/src"],
      exclude: ["**/routeTree.gen.ts"],
    },
  ],
});
